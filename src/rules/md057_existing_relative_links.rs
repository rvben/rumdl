//!
//! Rule MD057: Existing relative links
//!
//! See [docs/md057.md](../../docs/md057.md) for full documentation, configuration, and examples.

use crate::lint_context::{LintContext, SourcePositions};
use crate::rule::{
    CrossFileScope, Fix, FixCapability, LintError, LintResult, LintWarning, Rule, RuleCategory, Severity,
};
use crate::utils::frontmatter_values;
use crate::utils::range_utils::byte_to_char_count;
use crate::workspace_index::{
    FileIndex, extract_cross_file_links, link_path_part, normalize_relative_path, url_decode,
};
use regex::Regex;
use std::cell::{LazyCell, RefCell};
use std::collections::{HashMap, HashSet};
use std::env;
use std::ffi::{OsStr, OsString};
use std::marker::PhantomData;
use std::ops::Range;
use std::path::{Component, Path, PathBuf};
use std::sync::LazyLock;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};
use unicode_normalization::UnicodeNormalization;

mod link_candidates;
mod link_resolver;
mod md057_config;
use crate::utils::mkdocs_config::resolve_docs_dir;
use crate::utils::obsidian_config::resolve_attachment_folder;
use crate::utils::project_root::project_root;
use link_candidates::CandidateKind;
pub(crate) use link_candidates::{contribute_link_targets, link_candidates};
#[cfg(test)]
use link_resolver::is_external_url;
pub use link_resolver::{DocumentLinks, LinkResolution, LinkResolver, TargetOrigin};
pub use md057_config::{AbsoluteLinksOption, MD057Config};

thread_local! {
    /// Which paths exist, as learned during the check running on this thread.
    /// A check runs start to finish on one thread and clears the map when it
    /// starts, so documents checked in parallel neither contend for one lock
    /// nor clear each other's answers.
    static FILE_EXISTENCE_CACHE: RefCell<HashMap<PathBuf, bool>> = RefCell::new(HashMap::new());
    // A single check observes each directory once, just as it observes each
    // target once above, and once more if it borrowed a listing that could be out
    // of date. No snapshot survives into another document check.
    static CHECK_DIRECTORY_LISTINGS: RefCell<Option<HashMap<PathBuf, CheckedListing>>> = const { RefCell::new(None) };
}

#[cfg(test)]
thread_local! {
    /// How many directories this thread has read.
    static LISTING_READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// A directory listing as one check uses it.
#[derive(Clone)]
struct CheckedListing {
    listing: Arc<DirectoryListing>,
    /// Whether a name missing from the listing is missing from the directory. Not
    /// so for a listing an earlier check read before the directory [`settled`].
    conclusive: bool,
}

struct DirectoryCheck {
    previous: Option<HashMap<PathBuf, CheckedListing>>,
    /// Keeps the guard on the thread whose view it restores.
    _not_send: PhantomData<*const ()>,
}

impl DirectoryCheck {
    fn begin() -> Self {
        Self {
            previous: CHECK_DIRECTORY_LISTINGS.with_borrow_mut(|cache| cache.replace(HashMap::new())),
            _not_send: PhantomData,
        }
    }
}

impl Drop for DirectoryCheck {
    fn drop(&mut self) {
        CHECK_DIRECTORY_LISTINGS.with_borrow_mut(|cache| *cache = self.previous.take());
    }
}

/// The shared map behind the directory cache. Each listing is an `Arc` so a
/// lookup clones the handle and releases the lock before reading the names.
type DirectoryListingCache = Arc<Mutex<HashMap<PathBuf, Arc<DirectoryListing>>>>;

/// Directory listings, keyed by directory. One listing answers for every link
/// naming an entry in that directory, and stands for as long as the
/// directory's modification time does.
static DIRECTORY_LISTING_CACHE: LazyLock<DirectoryListingCache> =
    LazyLock::new(|| Arc::new(Mutex::new(HashMap::new())));

/// Drops what one check learned about which paths exist, so the next check
/// asks the filesystem again.
///
/// The directory listings are not dropped. Each carries the modification time
/// it was read at and is read again once that time moves, which is a stat per
/// lookup rather than a read of the whole directory per file checked.
fn reset_file_existence_cache() {
    FILE_EXISTENCE_CACHE.with_borrow_mut(HashMap::clear);
}

/// Starts a fresh view of the filesystem for the next link resolutions on this
/// thread. Then they do not read what an earlier document learned. The view
/// lasts until the returned guard is dropped.
///
/// MD057 `check` calls it, and so must any other code that resolves the links of
/// a document. Without it, a directory can be read once per link into it. Guards
/// that overlap must be dropped in the reverse of the order they were made in.
#[must_use = "the view ends when the guard is dropped"]
pub fn begin_resolution_scope() -> impl Drop {
    reset_file_existence_cache();
    DirectoryCheck::begin()
}

/// The coarsest step in which a supported filesystem records modification
/// times: two seconds on FAT.
const COARSEST_TIMESTAMP_STEP: Duration = Duration::from_secs(2);

/// Whether a directory last modified at `modified` is certain to report another
/// time once it changes after `now`.
///
/// A filesystem records times in steps, so a change right after a read can leave
/// the directory with the time it had before. A time ahead of `now` comes from a
/// clock that disagrees with this one, and says nothing about the next change.
fn settled(modified: SystemTime, now: SystemTime) -> bool {
    now.duration_since(modified)
        .is_ok_and(|age| age > COARSEST_TIMESTAMP_STEP)
}

/// The entry names of one directory, in the spelling the filesystem stores,
/// together with the moment they were read at.
struct DirectoryListing {
    /// The directory's modification time when the read began, or `None` where
    /// the directory's metadata could not be read. A lookup keeps this listing
    /// only while the directory still reports this time.
    modified: Option<SystemTime>,
    /// Whether that time had [`settled`] when the read began. Until then, the
    /// directory can gain an entry and still report the same time.
    settled: bool,
    /// Whether the directory could be read in full. One that could not says
    /// nothing about how its entries are spelled.
    listed: bool,
    /// Every entry name, compared byte for byte.
    names: HashSet<OsString>,
    /// The composed form of each entry name holding a character outside ASCII.
    /// A macOS volume can store such a name decomposed while the link is typed
    /// composed, and the two spell the same name.
    composed: HashSet<String>,
}

impl DirectoryListing {
    /// A listing that says nothing about how the directory's entries are
    /// spelled, so every name under it is accepted.
    fn unlisted(modified: Option<SystemTime>) -> Self {
        Self {
            modified,
            // It accepts every name, so there is no missing one to look up again.
            settled: true,
            listed: false,
            names: HashSet::new(),
            composed: HashSet::new(),
        }
    }

    fn read(directory: &Path) -> Self {
        #[cfg(test)]
        LISTING_READS.set(LISTING_READS.get() + 1);
        // The time is taken before the entries are, so a change landing during
        // the read leaves this listing behind the directory's own time and the
        // next lookup reads again.
        let modified = std::fs::metadata(directory)
            .and_then(|metadata| metadata.modified())
            .ok();
        let settled = modified.is_some_and(|modified| settled(modified, SystemTime::now()));
        let mut names = HashSet::new();
        let mut composed = HashSet::new();
        let Ok(entries) = std::fs::read_dir(directory) else {
            return Self::unlisted(modified);
        };
        for entry in entries {
            let Ok(entry) = entry else {
                // A name the kernel could not return is missing from these
                // names, and a listing missing a name must not answer that the
                // name is absent.
                return Self::unlisted(modified);
            };
            let name = entry.file_name();
            if let Some(text) = name.to_str()
                && !text.is_ascii()
            {
                composed.insert(text.nfc().collect());
            }
            names.insert(name);
        }
        Self {
            modified,
            settled,
            listed: true,
            names,
            composed,
        }
    }

    /// Whether the directory holds an entry that spells `name`: either the
    /// spelling as written, or the same name in composed form on one side or
    /// the other. A name outside ASCII can compose to one inside it (the
    /// Kelvin sign composes to the letter K), so an ASCII name is looked up
    /// among the composed forms as well, and a composed form is looked up
    /// among the entries as written as well as among their composed forms.
    fn holds(&self, name: &OsStr) -> bool {
        if !self.listed {
            return true;
        }
        if self.names.contains(name) {
            return true;
        }
        let Some(text) = name.to_str() else {
            return false;
        };
        if text.is_ascii() {
            return self.composed.contains(text);
        }
        let composed: String = text.nfc().collect();
        self.composed.contains(composed.as_str()) || self.names.contains(OsStr::new(composed.as_str()))
    }
}

/// Whether `directory` holds an entry spelled `name`, for a name the filesystem
/// already says is there.
///
/// One listing answers for every link naming an entry in the directory. The first
/// lookup in a check stats the directory and keeps a stored listing only while its
/// recorded time is the one the directory reports, so a directory of many
/// documents linking to their siblings is read once rather than once per
/// document. Creating, deleting or renaming an entry moves that time on APFS, ext4
/// and NTFS, so a process that lints the same tree repeatedly sees the change at
/// its next lookup.
///
/// The time moves in steps, so an entry created right after the read can leave it
/// where it was. A name missing from a listing that could be out of date in this
/// way is looked up in a new one, at most once per directory in a check. Names
/// that are found cause no further read, so a directory of files written moments
/// ago is not read again for each document in it. A long-lived process holds one
/// listing per directory its links reach.
///
/// The read happens with no lock held, so one slow directory does not stop
/// other threads answering from the cache. Two threads reaching the same
/// directory both read it and store the same names.
fn directory_holds(directory: &Path, name: &OsStr) -> bool {
    let known =
        CHECK_DIRECTORY_LISTINGS.with_borrow(|cache| cache.as_ref().and_then(|cache| cache.get(directory).cloned()));
    let checked = known.unwrap_or_else(|| remember_for_check(directory, current_listing(directory)));
    checked.listing.holds(name)
        || (!checked.conclusive
            && remember_for_check(directory, read_listing(directory))
                .listing
                .holds(name))
}

fn remember_for_check(directory: &Path, checked: CheckedListing) -> CheckedListing {
    CHECK_DIRECTORY_LISTINGS.with_borrow_mut(|cache| {
        if let Some(cache) = cache {
            cache.insert(directory.to_path_buf(), checked.clone());
        }
    });
    checked
}

/// The stored listing of `directory` while its time stands, or a new one.
fn current_listing(directory: &Path) -> CheckedListing {
    // With no time to compare against, a stored listing cannot be told from one
    // the directory has outgrown.
    if let Ok(modified) = std::fs::metadata(directory).and_then(|metadata| metadata.modified())
        && let Ok(cache) = DIRECTORY_LISTING_CACHE.lock()
        && let Some(listing) = cache.get(directory)
        && listing.modified == Some(modified)
    {
        return CheckedListing {
            conclusive: listing.settled,
            listing: Arc::clone(listing),
        };
    }
    read_listing(directory)
}

/// Reads `directory` and stores the listing for later checks.
///
/// Two threads that raced on an unchanged directory store the same names. If the
/// directory changed between their reads, the slower thread can store the older
/// listing over the newer one. The next lookup then finds a time that no longer
/// matches, or a listing that has not settled, and reads again where it matters.
fn read_listing(directory: &Path) -> CheckedListing {
    let listing = Arc::new(DirectoryListing::read(directory));
    if listing.modified.is_some()
        && let Ok(mut cache) = DIRECTORY_LISTING_CACHE.lock()
    {
        cache.insert(directory.to_path_buf(), Arc::clone(&listing));
    }
    CheckedListing {
        listing,
        conclusive: true,
    }
}

// Check if a file exists with caching
fn file_exists_with_cache(path: &Path) -> bool {
    if let Some(exists) = FILE_EXISTENCE_CACHE.with_borrow(|cache| cache.get(path).copied()) {
        return exists;
    }
    let exists = path.exists();
    FILE_EXISTENCE_CACHE.with_borrow_mut(|cache| cache.insert(path.to_path_buf(), exists));
    exists
}

/// Whether every component of `path` below `anchor` is spelled the way the
/// filesystem stores it.
///
/// `anchor` is the directory the link resolves against, so everything above it
/// is the path to the project rather than anything the link author wrote and is
/// left alone. A `..` moves up without a listing check, and a directory that
/// cannot be listed is accepted, so the walk only ever rejects a spelling a
/// directory listing contradicts.
///
/// A `..` component moves the anchor up lexically, the way a URL resolver does,
/// so a link through a symlinked directory is judged by the path as written
/// rather than by the directory the symlink reaches.
fn has_exact_case_components(anchor: &Path, path: &Path) -> bool {
    let Ok(relative) = path.strip_prefix(anchor) else {
        return true;
    };
    let mut directory = if anchor.as_os_str().is_empty() {
        PathBuf::from(".")
    } else {
        anchor.to_path_buf()
    };
    for component in relative.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                // Only a named directory can be stepped out of by dropping it.
                // Above a root, or past a `..` already on the path, the step
                // has to be written out instead.
                if matches!(directory.components().next_back(), Some(Component::Normal(_))) {
                    directory.pop();
                } else {
                    directory.push("..");
                }
                // Dropping the only component of a relative path lands on the
                // directory the process runs in.
                if directory.as_os_str().is_empty() {
                    directory.push(".");
                }
            }
            Component::Normal(name) => {
                if !directory_holds(&directory, name) {
                    return false;
                }
                directory.push(name);
            }
            // A relative path holds neither, and a path that does is not one
            // this rule resolved against the anchor.
            Component::RootDir | Component::Prefix(_) => return true,
        }
    }
    true
}

/// Whether `path` exists with exactly the spelling it is written in.
///
/// A case-insensitive volume answers `exists` for a spelling it does not store,
/// so macOS and Windows accept a link that 404s on every web server and breaks
/// the moment the project is checked out on Linux. The filesystem's own answer
/// is the cheap negative: a path that is not there is not there whatever its
/// case. A path that is there is confirmed against the directory listings below
/// `anchor`, which compare the stored name, as a server does.
fn exists_exact_case(anchor: &Path, path: &Path) -> bool {
    file_exists_with_cache(path) && has_exact_case_components(anchor, path)
}

/// The file a link path resolves to, or `None` when nothing is there.
///
/// An extensionless link is tried against the markdown extensions in turn, so
/// `[Link](page)` resolves to `page.md`.
fn resolve_existing_target(anchor: &Path, path: &Path) -> Option<PathBuf> {
    // First, check exact path
    if exists_exact_case(anchor, path) {
        return Some(path.to_path_buf());
    }

    // If the path has no extension, try adding markdown extensions
    if path.extension().is_none() {
        for ext in MARKDOWN_EXTENSIONS {
            // MARKDOWN_EXTENSIONS includes the dot, e.g., ".md"
            let path_with_ext = path.with_extension(&ext[1..]);
            if exists_exact_case(anchor, &path_with_ext) {
                return Some(path_with_ext);
            }
        }
    }

    None
}

/// The markdown sources an `.html`/`.htm` link may be generated from, in
/// `MARKDOWN_EXTENSIONS` order; empty for any other link.
fn html_markdown_sources(path: &Path) -> impl Iterator<Item = PathBuf> + '_ {
    let source = path
        .extension()
        .and_then(|ext| ext.to_str())
        .filter(|ext| ext.eq_ignore_ascii_case("html") || ext.eq_ignore_ascii_case("htm"))
        .and(path.file_stem().and_then(|stem| stem.to_str()))
        .zip(path.parent());
    source.into_iter().flat_map(|(stem, parent)| {
        MARKDOWN_EXTENSIONS
            .iter()
            .map(move |md_ext| parent.join(format!("{stem}{md_ext}")))
    })
}

/// Regex to detect URLs with explicit schemes (should not be checked as relative links)
/// Matches: scheme:// or scheme: (per RFC 3986)
/// This covers http, https, ftp, file, smb, mailto, tel, data, macappstores, etc.
static PROTOCOL_DOMAIN_REGEX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^([a-zA-Z][a-zA-Z0-9+.-]*://|[a-zA-Z][a-zA-Z0-9+.-]*:|www\.)").unwrap());

// Current working directory
static CURRENT_DIR: LazyLock<PathBuf> = LazyLock::new(|| env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));

/// Supported markdown file extensions
const MARKDOWN_EXTENSIONS: &[&str] = &[
    ".md",
    ".markdown",
    ".mdx",
    ".mkd",
    ".mkdn",
    ".mdown",
    ".mdwn",
    ".qmd",
    ".rmd",
];

/// Where one document's relative destinations resolve from.
struct DocumentAnchor {
    /// The document as the filesystem sees it, symlinks resolved. Links are
    /// compared against it to find the ones that point back at their own
    /// document.
    self_path: Option<PathBuf>,
    /// The directory relative destinations are joined to: the explicit base
    /// when one is set, otherwise the directory holding `self_path`, so a
    /// symlinked document resolves from its target's directory.
    base_path: PathBuf,
    /// The directories a destination is also looked up in after `base_path`.
    search_paths: Vec<PathBuf>,
}

/// A document's anchor, worked out the first time a destination needs it.
/// Finding it canonicalizes the document's path, a filesystem call per
/// document, while most destinations never read it: an external URL, a
/// fragment and an ignored absolute path are all settled from the text.
type LazyAnchor<'a> = LazyCell<DocumentAnchor, Box<dyn FnOnce() -> DocumentAnchor + 'a>>;

#[cfg(test)]
thread_local! {
    /// How many anchors this thread has worked out, so a test can tell a
    /// check that never needed one from a check that resolved one.
    static ANCHOR_RESOLUTIONS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// A relative link that resolves to the file it is written in.
#[derive(Debug, PartialEq, Eq)]
enum SelfReferentialLink {
    /// The link addresses the whole file, so there is no shorter way to write
    /// the same destination.
    WholeFile,
    /// The link carries a fragment, which on its own reaches the same heading
    /// without leaving the page.
    Fragment(String),
}

#[cfg(feature = "blake3")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DependencyPathState {
    Missing,
    File,
    Directory,
    Other,
}

/// Rule MD057: Existing relative links should point to valid files or directories.
#[derive(Debug, Clone)]
pub struct MD057ExistingRelativeLinks {
    /// Base directory for resolving relative links. Behind an `Arc<Mutex<..>>`
    /// so it is shared across clones (the rule is cloned per config group and
    /// for inline-config overrides); the base is resolved from the file under
    /// check and consulted while validating that file's links.
    base_path: Arc<Mutex<Option<PathBuf>>>,
    /// Configuration for the rule
    config: MD057Config,
    /// `config.ignore_patterns`, compiled once; a pattern that does not
    /// compile is left out.
    ignore_patterns: Vec<Regex>,
}

impl Default for MD057ExistingRelativeLinks {
    fn default() -> Self {
        Self {
            base_path: Arc::new(Mutex::new(None)),
            config: MD057Config::default(),
            ignore_patterns: Vec::new(),
        }
    }
}

impl MD057ExistingRelativeLinks {
    /// Create a new instance with default settings
    pub fn new() -> Self {
        Self::default()
    }

    /// Set the base path for resolving relative links
    pub fn with_path<P: AsRef<Path>>(self, path: P) -> Self {
        let path = path.as_ref();
        let dir_path = if path.is_file() {
            path.parent().map(std::path::Path::to_path_buf)
        } else {
            Some(path.to_path_buf())
        };

        if let Ok(mut guard) = self.base_path.lock() {
            *guard = dir_path;
        }
        self
    }

    pub fn from_config_struct(config: MD057Config) -> Self {
        Self::build(config, false)
    }

    /// The shared constructor. `values_withheld` says whether a message about
    /// `ignore-patterns` may quote a pattern. See
    /// [`crate::rule_config_serde::compile_config_regex`].
    fn build(config: MD057Config, values_withheld: bool) -> Self {
        let ignore_patterns = config
            .ignore_patterns
            .iter()
            .filter_map(|pattern| {
                crate::rule_config_serde::compile_config_regex(pattern, "MD057", "ignore-patterns", values_withheld)
            })
            .collect();
        Self {
            base_path: Arc::new(Mutex::new(None)),
            config,
            ignore_patterns,
        }
    }

    /// Whether `ignore-patterns` exempts the candidate from validation.
    fn is_ignored(&self, candidate: &link_candidates::LinkCandidate<'_>) -> bool {
        if self.ignore_patterns.is_empty() {
            return false;
        }
        let destination = candidate.destination();
        self.ignore_patterns
            .iter()
            .any(|pattern| pattern.is_match(&destination))
    }

    /// Resolve a config-supplied path string (from `roots` or `search-paths`)
    /// against the project root: absolute strings are taken verbatim, relative
    /// strings are joined onto `project_root`.
    fn resolve_against_project_root(path_str: &str, project_root: &Path) -> PathBuf {
        if Path::new(path_str).is_absolute() {
            PathBuf::from(path_str)
        } else {
            project_root.join(path_str)
        }
    }

    /// Check if the URL is an absolute path (starts with /)
    /// These are typically routes for published documentation sites.
    #[inline]
    fn is_absolute_path(url: &str) -> bool {
        url.starts_with('/')
    }

    /// Strip query parameters and fragments from a URL for file existence checking.
    /// URLs like `path/to/image.png?raw=true` or `file.md#section` should check
    /// for `path/to/image.png` or `file.md` respectively.
    ///
    /// The suffix begins at the first delimiter, even if a fragment contains `?`.
    fn strip_query_and_fragment(url: &str) -> &str {
        url.split_once(['?', '#']).map_or(url, |(path, _)| path)
    }

    /// Resolve a relative link against a provided base path
    fn resolve_link_path_with_base(link: &str, base_path: &Path) -> PathBuf {
        base_path.join(link)
    }

    /// Compute additional search paths for fallback link resolution.
    ///
    /// Combines Obsidian attachment folder auto-detection (when flavor is Obsidian)
    /// with explicitly configured `search-paths`.
    fn compute_search_paths(
        &self,
        flavor: crate::config::MarkdownFlavor,
        source_file: Option<&Path>,
        base_path: &Path,
        project_root: &Path,
    ) -> Vec<PathBuf> {
        Self::search_paths_for(&self.config.search_paths, flavor, source_file, base_path, project_root)
    }

    /// The directories a relative destination is also looked up in, after the
    /// linking document's own directory: the Obsidian attachment folder, then
    /// each configured search path.
    fn search_paths_for(
        configured: &[String],
        flavor: crate::config::MarkdownFlavor,
        source_file: Option<&Path>,
        base_path: &Path,
        project_root: &Path,
    ) -> Vec<PathBuf> {
        let mut paths = Vec::new();

        // Auto-detect Obsidian attachment folder
        if flavor == crate::config::MarkdownFlavor::Obsidian
            && let Some(attachment_dir) = resolve_attachment_folder(source_file.unwrap_or(base_path), base_path)
            && attachment_dir != *base_path
        {
            paths.push(attachment_dir);
        }

        // Add explicitly configured search paths. Resolved relative to the
        // discovered project root so paths are stable regardless of which
        // subdirectory rumdl is invoked from.
        for search_path in configured {
            let resolved = Self::resolve_against_project_root(search_path, project_root);
            if resolved != *base_path && !paths.contains(&resolved) {
                paths.push(resolved);
            }
        }

        paths
    }

    /// The first additional search path holding a link target, as the file it
    /// resolves to there and where it was found.
    fn resolve_in_search_paths(
        decoded_path: &str,
        search_paths: &[PathBuf],
        policy: Option<&crate::lint_context::LinkTargetPolicy>,
    ) -> Option<(PathBuf, TargetOrigin)> {
        search_paths
            .iter()
            .find_map(|dir| Self::resolve_target(dir, &dir.join(decoded_path), policy))
    }

    /// The file a link target names, resolved against the directory the link is
    /// written relative to. That directory is the anchor for the spelling
    /// check: the components below it are the link author's, the ones above it
    /// belong to wherever the project happens to sit.
    ///
    /// The supplied document set comes first, then the disk. The result tells
    /// which of the two holds the target.
    fn resolve_target(
        anchor: &Path,
        path: &Path,
        policy: Option<&crate::lint_context::LinkTargetPolicy>,
    ) -> Option<(PathBuf, TargetOrigin)> {
        if let Some(supplied) = policy.and_then(|policy| policy.resolve_supplied(path)) {
            return Some((supplied, TargetOrigin::Supplied));
        }
        if policy.is_some_and(|policy| !policy.allow_disk_fallback()) {
            return None;
        }
        resolve_existing_target(anchor, path).map(|target| (target, TargetOrigin::Disk))
    }

    fn missing_relative_message(url: &str, policy: Option<&crate::lint_context::LinkTargetPolicy>) -> String {
        if policy.is_some_and(|policy| !policy.allow_disk_fallback()) {
            format!("Relative link '{url}' target not in the supplied document set")
        } else {
            format!("Relative link '{url}' does not exist")
        }
    }

    /// Return the shorter URL and its source range when known. Locate the
    /// destination only when the path can actually be shortened.
    fn compact_path_suggestion(
        &self,
        url: &str,
        base_path: &Path,
        content: &str,
        locate: impl FnOnce() -> Option<Range<usize>>,
    ) -> Option<(String, Option<Range<usize>>)> {
        if !self.config.compact_paths {
            return None;
        }

        let path = Self::strip_query_and_fragment(url);
        let suffix = &url[path.len()..];
        if path.contains('\\') {
            return None;
        }
        // Keep URL escapes in the replacement. Decoding can introduce spaces,
        // query delimiters or fragments that change how the document reads.
        let mut compact = compute_compact_path(base_path, path)?;
        if path.contains('%') {
            // An encoded separator or dot segment can change which component
            // a parent traversal removes. Both readings must agree.
            let target = |spelling: &str| normalize_relative_path(&base_path.join(url_decode(spelling)));
            if target(&compact) != target(path) {
                return None;
            }
        }
        if path.ends_with('/') {
            compact.push('/');
        }
        compact.push_str(suffix);
        // A relative path can require its leading dot to avoid a URL scheme.
        if Self::is_absolute_path(&compact) || link_resolver::is_external_url(&compact) {
            return None;
        }
        let range = locate();
        if let Some(range) = &range
            && !Self::preserves_destination_syntax(content, range, &compact)
        {
            return None;
        }
        Some((compact, range))
    }

    /// Keep a bare destination bare. A removed directory can contain the
    /// opening parenthesis that balances a later one. At the start of a
    /// continuation line the shortened path can also open a Markdown block.
    fn preserves_destination_syntax(content: &str, range: &Range<usize>, suggestion: &str) -> bool {
        use pulldown_cmark::{Event, Parser, Tag};

        let before = &content[..range.start];
        let (prefix, opener) = before.strip_suffix('<').map_or((before, ""), |prefix| (prefix, "<"));
        if !prefix.trim_end_matches([' ', '\t']).ends_with(['(', ':']) {
            // A title or even the closing ')' and following text can complete
            // a list marker. The whole line must still continue the paragraph.
            let tail = &content[range.end..];
            let rest = tail.split_once(['\r', '\n']).map_or(tail, |(line, _)| line);
            // A lazy continuation of a quote can break even on "2) caption".
            for start in ["x\n", "> x\n"] {
                let probe = format!("{start}{opener}{suggestion}{rest}");
                if !Parser::new(&probe).into_offset_iter().any(|(event, span)| {
                    matches!(event, Event::Start(Tag::Paragraph)) && span.start < start.len() && span.end > start.len()
                }) {
                    return false;
                }
            }
        }
        if opener.is_empty() && suggestion.contains(['<', '(', ')']) {
            let probe = format!("[x]({suggestion})");
            if !Parser::new(&probe).into_offset_iter().any(|(event, span)| {
                span == (0..probe.len())
                    && matches!(event, Event::Start(Tag::Link { dest_url, .. }) if dest_url.as_ref() == suggestion)
            }) {
                return false;
            }
        }
        true
    }

    /// Classify a relative link that points back at the file it is written in.
    ///
    /// Returns `None` when the option is off, when the file under check is
    /// unknown, or when the link addresses anything else. Fragment-only links
    /// never reach here: they are already the form this reports towards.
    ///
    /// The link is resolved against the file's own directory first and then
    /// against each search path, matching how the existence check resolves it:
    /// a link that MD057 accepts through a search path is recognized here as
    /// well, and one that already resolves next to the document is judged
    /// against that target alone.
    fn self_referential_link(
        &self,
        url: &str,
        base_path: &Path,
        search_paths: &[PathBuf],
        source_file: Option<&Path>,
        policy: Option<&crate::lint_context::LinkTargetPolicy>,
    ) -> Option<SelfReferentialLink> {
        if !self.config.self_referential_links {
            return None;
        }
        let source_file = source_file?;

        let path_part = Self::strip_query_and_fragment(url);
        if path_part.is_empty() {
            return None;
        }
        let suffix = &url[path_part.len()..];

        let decoded_path = url_decode(path_part);
        // First hit wins, as it does for the existence check: a target next to
        // the document is the one the link addresses, and a search path only
        // answers for a link that resolves nowhere else.
        let (resolved, _) = std::iter::once(base_path)
            .chain(search_paths.iter().map(PathBuf::as_path))
            .find_map(|dir| {
                Self::resolve_target(dir, &Self::resolve_link_path_with_base(&decoded_path, dir), policy)
            })?;
        if !Self::is_same_file(&resolved, source_file) {
            return None;
        }

        // A bare fragment reaches the same place. A query string does not
        // survive being detached from its path, and neither does an empty
        // fragment, so those are reported without a suggestion.
        match suffix.strip_prefix('#') {
            Some(fragment) if !fragment.is_empty() => Some(SelfReferentialLink::Fragment(suffix.to_string())),
            _ => Some(SelfReferentialLink::WholeFile),
        }
    }

    /// Reuse character checkpoints for diagnostics on long source lines. The
    /// scalar fallback preserves offsets inside CRLF and after a trailing LF,
    /// which the parser's content-only line table does not represent.
    fn diagnostic_position(ctx: &LintContext, positions: &mut SourcePositions<'_>, offset: usize) -> (usize, usize) {
        let line = ctx.line_number_at_offset(offset);
        if let Some(info) = ctx.line_info(line)
            && offset <= info.byte_offset + info.byte_len
        {
            (line, positions.column_on_line(line - 1, offset) + 1)
        } else {
            ctx.offset_to_line_col(offset)
        }
    }

    /// Whether this document has frontmatter the rule is configured to check.
    /// Gates the body-link early exits, which would otherwise skip a document
    /// whose only destinations sit in its frontmatter.
    fn checks_front_matter_of(&self, ctx: &crate::lint_context::LintContext) -> bool {
        self.config.check_frontmatter && ctx.front_matter_end_line() > 0
    }

    /// The warning text for an absolute destination, or `None` when the
    /// configured handling accepts it.
    fn absolute_link_message(
        &self,
        url: &str,
        anchor: &LazyAnchor<'_>,
        project_root: &Path,
        policy: Option<&crate::lint_context::LinkTargetPolicy>,
    ) -> Option<String> {
        match self.config.absolute_links {
            AbsoluteLinksOption::Ignore => None,
            AbsoluteLinksOption::Warn => Some(format!("Absolute link '{url}' cannot be validated locally")),
            AbsoluteLinksOption::RelativeToDocs => {
                Self::validate_absolute_link_via_docs_dir(url, &anchor.base_path, policy)
            }
            AbsoluteLinksOption::RelativeToRoots => {
                Self::validate_absolute_link_via_roots(url, &self.config.roots, project_root, policy)
            }
        }
    }

    /// Report on one link in the body.
    ///
    /// Destinations come from the parse, so a link whose text wraps onto
    /// another line is read the same as one written on a single line. Every
    /// report on a link points at its destination, which sits on the line
    /// the link ends on rather than the line it starts on.
    fn check_body_link(
        &self,
        ctx: &crate::lint_context::LintContext,
        destination: &crate::lint_context::BodyLinkDestination<'_>,
        anchor: &LazyAnchor<'_>,
        project_root: &Path,
        position: &mut dyn FnMut(usize) -> (usize, usize),
        warnings: &mut Vec<LintWarning>,
    ) {
        let url = destination.url;

        // Handle absolute paths based on config
        if Self::is_absolute_path(url) {
            if let Some(message) = self.absolute_link_message(url, anchor, project_root, ctx.link_target_policy()) {
                let (line, column) = position(destination.url_range.start);
                warnings.push(LintWarning {
                    rule_name: Some(self.name().to_string()),
                    line,
                    column,
                    end_line: line,
                    end_column: position(destination.url_range.end).1,
                    message,
                    severity: Severity::Warning,
                    fix: None,
                });
            }
            return;
        }

        // The compaction and the self-link check both read the destination
        // together with its fragment, because both rewrite the whole of it.
        let full_url = destination.full_url();

        // A link back into the current file. Reported instead of
        // the compaction below, whose shorter path would still
        // be a link the reader should not follow, and instead
        // of the existence check, which this target passes.
        if let Some(self_link) = self.self_referential_link(
            &full_url,
            &anchor.base_path,
            &anchor.search_paths,
            anchor.self_path.as_deref(),
            ctx.link_target_policy(),
        ) {
            let (line, column) = position(destination.url_range.start);
            warnings.push(LintWarning {
                rule_name: Some(self.name().to_string()),
                line,
                column,
                end_line: line,
                end_column: position(
                    destination
                        .fix_range
                        .as_ref()
                        .map_or(destination.url_range.end, |range| range.end),
                )
                .1,
                message: Self::self_referential_message(&full_url, &self_link),
                severity: Severity::Warning,
                fix: match &self_link {
                    SelfReferentialLink::Fragment(fragment) => destination
                        .fix_range
                        .clone()
                        .map(|range| Fix::new(range, fragment.clone())),
                    SelfReferentialLink::WholeFile => None,
                },
            });
            return;
        }

        if let Some((suggestion, _)) = self.compact_path_suggestion(&full_url, &anchor.base_path, ctx.content, || {
            destination.written_range()
        }) {
            let (line, column) = position(destination.url_range.start);
            warnings.push(LintWarning {
                rule_name: Some(self.name().to_string()),
                line,
                column,
                end_line: line,
                end_column: position(
                    destination
                        .fix_range
                        .as_ref()
                        .map_or(destination.url_range.end, |range| range.end),
                )
                .1,
                message: format!("Relative link '{full_url}' can be simplified to '{suggestion}'"),
                severity: Severity::Warning,
                fix: destination.fix_range.clone().map(|r| Fix::new(r, suggestion)),
            });
        }

        if Self::relative_target_exists(url, &anchor.base_path, &anchor.search_paths, ctx.link_target_policy()) {
            return;
        }

        // File doesn't exist and no source file found
        let (line, column) = position(destination.url_range.start);
        warnings.push(LintWarning {
            rule_name: Some(self.name().to_string()),
            line,
            column,
            end_line: line,
            end_column: position(destination.url_range.end).1,
            message: Self::missing_relative_message(url, ctx.link_target_policy()),
            severity: Severity::Error,
            fix: None,
        });
    }

    /// Report on one image in the body.
    fn check_image(
        &self,
        ctx: &crate::lint_context::LintContext,
        image: &link_candidates::ImageDestination<'_>,
        anchor: &LazyAnchor<'_>,
        project_root: &Path,
        position: &mut dyn FnMut(usize) -> (usize, usize),
        warnings: &mut Vec<LintWarning>,
    ) {
        let url = image.url;

        // Handle absolute paths based on config
        if Self::is_absolute_path(url) {
            if let Some(message) = self.absolute_link_message(url, anchor, project_root, ctx.link_target_policy()) {
                warnings.push(LintWarning {
                    rule_name: Some(self.name().to_string()),
                    line: image.line,
                    column: image.start_col + 1,
                    end_line: image.line,
                    end_column: image.start_col + 1 + url.chars().count(),
                    message,
                    severity: Severity::Warning,
                    fix: None,
                });
            }
            return;
        }

        // A reference image's path is written and compacted at its definition.
        if !image.is_reference
            && let Some((suggestion, range)) = self.compact_path_suggestion(url, &anchor.base_path, ctx.content, || {
                image.source.and_then(|source| ctx.image_destination_range(source))
            })
        {
            let (line, column, end_column) = if let Some(range) = &range {
                let (line, column) = position(range.start);
                (line, column, position(range.end).1)
            } else {
                (
                    image.line,
                    image.start_col + 1,
                    image.start_col + 1 + url.chars().count(),
                )
            };
            warnings.push(LintWarning {
                rule_name: Some(self.name().to_string()),
                line,
                column,
                end_line: line,
                end_column,
                message: format!("Relative link '{url}' can be simplified to '{suggestion}'"),
                severity: Severity::Warning,
                fix: range
                    .filter(|r| &ctx.content[r.clone()] == url)
                    .map(|r| Fix::new(r, suggestion)),
            });
        }

        if Self::relative_target_exists(url, &anchor.base_path, &anchor.search_paths, ctx.link_target_policy()) {
            return;
        }

        // File doesn't exist and no source file found
        // Images already have correct position from parser
        warnings.push(LintWarning {
            rule_name: Some(self.name().to_string()),
            line: image.line,
            column: image.start_col + 1,
            end_line: image.line,
            end_column: image.start_col + 1 + url.chars().count(),
            message: Self::missing_relative_message(url, ctx.link_target_policy()),
            severity: Severity::Error,
            fix: None,
        });
    }

    /// Report on one reference definition in the body, such as
    /// `[ref]: ./path.md`.
    fn check_reference(
        &self,
        ctx: &crate::lint_context::LintContext,
        definition: &crate::lint_context::BodyDefinition<'_>,
        anchor: &LazyAnchor<'_>,
        project_root: &Path,
        position: &mut dyn FnMut(usize) -> (usize, usize),
        warnings: &mut Vec<LintWarning>,
    ) {
        let url = definition.url;

        // Where this definition's destination sits, shared by every report
        // on it. Without a located destination a warning falls back to the
        // definition's label. Only a destination written verbatim is
        // rewritten: a fix derived from the decoded value would change
        // what an escape or a character reference spells.
        let url_range = definition.verbatim_range();
        let (line, col) = position(
            definition
                .destination
                .as_ref()
                .map_or(definition.start, |range| range.start),
        );
        let end_col = col + url.chars().count();

        // Handle absolute paths based on config
        if Self::is_absolute_path(url) {
            if let Some(message) = self.absolute_link_message(url, anchor, project_root, ctx.link_target_policy()) {
                warnings.push(LintWarning {
                    rule_name: Some(self.name().to_string()),
                    line,
                    column: col,
                    end_line: line,
                    end_column: end_col,
                    message,
                    severity: Severity::Warning,
                    fix: None,
                });
            }
            return;
        }

        // A definition whose destination is the file holding it.
        if let Some(self_link) = self.self_referential_link(
            url,
            &anchor.base_path,
            &anchor.search_paths,
            anchor.self_path.as_deref(),
            ctx.link_target_policy(),
        ) {
            warnings.push(LintWarning {
                rule_name: Some(self.name().to_string()),
                line,
                column: col,
                end_line: line,
                end_column: end_col,
                message: Self::self_referential_message(url, &self_link),
                severity: Severity::Warning,
                fix: match (&self_link, &url_range) {
                    (SelfReferentialLink::Fragment(fragment), Some(range)) => {
                        Some(Fix::new(range.clone(), fragment.clone()))
                    }
                    _ => None,
                },
            });
            return;
        }

        // Check for unnecessary path traversal (compact-paths)
        if let Some((suggestion, _)) =
            self.compact_path_suggestion(url, &anchor.base_path, ctx.content, || definition.destination.clone())
        {
            warnings.push(LintWarning {
                rule_name: Some(self.name().to_string()),
                line,
                column: col,
                end_line: line,
                end_column: end_col,
                message: format!("Relative link '{url}' can be simplified to '{suggestion}'"),
                severity: Severity::Warning,
                fix: url_range.clone().map(|r| Fix::new(r, suggestion)),
            });
        }

        if Self::relative_target_exists(url, &anchor.base_path, &anchor.search_paths, ctx.link_target_policy()) {
            return;
        }

        // File doesn't exist and no source file found
        warnings.push(LintWarning {
            rule_name: Some(self.name().to_string()),
            line,
            column: col,
            end_line: line,
            end_column: end_col,
            message: Self::missing_relative_message(url, ctx.link_target_policy()),
            severity: Severity::Error,
            fix: None,
        });
    }

    /// Report a frontmatter value that reads as a relative destination but
    /// points at nothing.
    ///
    /// Only existence is checked. The compact-path and self-referential
    /// suggestions stay out of frontmatter: both rewrite a destination, and a
    /// frontmatter value is only ever a guess at being one.
    fn check_front_matter_link(
        &self,
        ctx: &crate::lint_context::LintContext,
        url: &str,
        link: &frontmatter_values::FrontMatterLink,
        anchor: &LazyAnchor<'_>,
        project_root: &Path,
        warnings: &mut Vec<LintWarning>,
    ) {
        let line = ctx.lines[link.line - 1].content(ctx.content);
        let column = byte_to_char_count(line, link.range.start);
        let end_column = column + url.chars().count();

        if Self::is_absolute_path(url) {
            if let Some(message) = self.absolute_link_message(url, anchor, project_root, ctx.link_target_policy()) {
                warnings.push(LintWarning {
                    rule_name: Some(self.name().to_string()),
                    line: link.line,
                    column,
                    end_line: link.line,
                    end_column,
                    message,
                    severity: Severity::Warning,
                    fix: None,
                });
            }
            return;
        }

        if Self::relative_target_exists(url, &anchor.base_path, &anchor.search_paths, ctx.link_target_policy()) {
            return;
        }

        warnings.push(LintWarning {
            rule_name: Some(self.name().to_string()),
            line: link.line,
            column,
            end_line: link.line,
            end_column,
            message: Self::missing_relative_message(url, ctx.link_target_policy()),
            severity: Severity::Error,
            fix: None,
        });
    }

    /// Report an inline link written in an HTML comment that points at nothing.
    ///
    /// Only the existence and absolute-link policies apply. The compact-path
    /// and self-referential suggestions stay out: both offer a rewrite, and the
    /// text of a comment is never rewritten.
    fn check_comment_link(
        &self,
        ctx: &crate::lint_context::LintContext,
        destination: &crate::lint_context::BodyLinkDestination<'_>,
        anchor: &LazyAnchor<'_>,
        project_root: &Path,
        position: &mut dyn FnMut(usize) -> (usize, usize),
        warnings: &mut Vec<LintWarning>,
    ) {
        let url = destination.url;
        let (message, severity) = if Self::is_absolute_path(url) {
            match self.absolute_link_message(url, anchor, project_root, ctx.link_target_policy()) {
                Some(message) => (message, Severity::Warning),
                None => return,
            }
        } else if Self::relative_target_exists(url, &anchor.base_path, &anchor.search_paths, ctx.link_target_policy()) {
            return;
        } else {
            (
                Self::missing_relative_message(url, ctx.link_target_policy()),
                Severity::Error,
            )
        };
        let (line, column) = position(destination.url_range.start);
        warnings.push(LintWarning {
            rule_name: Some(self.name().to_string()),
            line,
            column,
            end_line: line,
            end_column: position(destination.url_range.end).1,
            message,
            severity,
            fix: None,
        });
    }

    /// Whether a relative destination resolves to something on disk.
    fn relative_target_exists(
        url: &str,
        base_path: &Path,
        search_paths: &[PathBuf],
        policy: Option<&crate::lint_context::LinkTargetPolicy>,
    ) -> bool {
        Self::resolve_relative(url, base_path, search_paths, policy).is_some()
    }

    /// The file or directory a relative destination resolves to, and where it
    /// was found.
    ///
    /// The destination is stripped of its query and fragment, percent-decoded,
    /// then resolved against `base_path`, with two fallbacks: an `.html`/`.htm`
    /// target resolves to the markdown source it is generated from, and any
    /// target resolves through the first of `search_paths` that holds it.
    fn resolve_relative(
        url: &str,
        base_path: &Path,
        search_paths: &[PathBuf],
        policy: Option<&crate::lint_context::LinkTargetPolicy>,
    ) -> Option<(PathBuf, TargetOrigin)> {
        let decoded_path = link_path_part(url);
        let resolved_path = Self::resolve_link_path_with_base(&decoded_path, base_path);

        // An extensionless link is also tried with each markdown extension.
        if let Some(target) = Self::resolve_target(base_path, &resolved_path, policy) {
            return Some(target);
        }

        if let Some(source) =
            html_markdown_sources(&resolved_path).find_map(|source| Self::resolve_target(base_path, &source, policy))
        {
            return Some(source);
        }

        Self::resolve_in_search_paths(&decoded_path, search_paths, policy)
    }

    /// The anchor of the document at `source_file`. The caller guarantees a
    /// source file or an explicit base, so a base path always exists.
    fn document_anchor(
        &self,
        flavor: crate::config::MarkdownFlavor,
        source_file: Option<&Path>,
        explicit_base: Option<PathBuf>,
        project_root: &Path,
    ) -> DocumentAnchor {
        #[cfg(test)]
        ANCHOR_RESOLUTIONS.with(|count| count.set(count.get() + 1));
        let self_path = source_file.map(|source_file| {
            crate::source_paths::canonicalize_source(source_file).unwrap_or_else(|_| source_file.to_path_buf())
        });
        let base_path = explicit_base.unwrap_or_else(|| {
            self_path
                .as_deref()
                .and_then(Path::parent)
                .map_or_else(|| CURRENT_DIR.clone(), Path::to_path_buf)
        });
        let search_paths = self.compute_search_paths(flavor, source_file, &base_path, project_root);
        DocumentAnchor {
            self_path,
            base_path,
            search_paths,
        }
    }

    /// Whether any enabled check can offer a fix. Broken links and absolute
    /// links are reported without one, so the answer rests on the two options
    /// that rewrite a destination.
    fn produces_fixes(&self) -> bool {
        self.config.compact_paths || self.config.self_referential_links
    }

    /// The warning text for a link that points at its own file.
    fn self_referential_message(url: &str, self_link: &SelfReferentialLink) -> String {
        match self_link {
            SelfReferentialLink::Fragment(fragment) => {
                format!("Relative link '{url}' points to the file it is in and can be simplified to '{fragment}'")
            }
            SelfReferentialLink::WholeFile => {
                format!("Relative link '{url}' points to the file it is in")
            }
        }
    }

    /// Whether two existing paths are the same file.
    ///
    /// Both sides are canonicalized, which settles symlinks and the platform's
    /// path representation; the lexical form is the fallback for a path the
    /// filesystem cannot answer for.
    fn is_same_file(resolved: &Path, source_file: &Path) -> bool {
        // Cheap reject before the syscall: a different name is a different file.
        if resolved.file_name() != source_file.file_name() {
            return false;
        }
        match (
            resolved.canonicalize(),
            crate::source_paths::canonicalize_source(source_file),
        ) {
            (Ok(link), Ok(source)) => link == source,
            _ => normalize_relative_path(resolved) == normalize_relative_path(source_file),
        }
    }

    /// Validate an absolute link against the MkDocs `docs_dir`.
    ///
    /// Returns `Some(warning_message)` if the link is broken, `None` if valid.
    /// Falls back to a generic warning if no mkdocs.yml is found.
    fn validate_absolute_link_via_docs_dir(
        url: &str,
        source_path: &Path,
        policy: Option<&crate::lint_context::LinkTargetPolicy>,
    ) -> Option<String> {
        let Some(resolution) = Self::resolve_absolute_via_docs_dir(url, source_path, policy) else {
            return Some(format!(
                "Absolute link '{url}' cannot be validated locally (no mkdocs.yml found)"
            ));
        };

        match resolution {
            Resolution::Found(..) => None,
            Resolution::DirectoryWithoutIndex { resolved } => Some(format!(
                "Absolute link '{url}' resolves to directory '{}' which has no index.md",
                resolved.display()
            )),
            Resolution::NotFound { resolved } => Some(format!(
                "Absolute link '{url}' resolves to '{}' which does not exist",
                resolved.display()
            )),
        }
    }

    /// Validate an absolute link by resolving it against each configured root and the project root.
    ///
    /// Configured `roots` are tried first (first match wins), then the project
    /// root is tried as an implicit fallback. The fallback supports links
    /// written as literal absolute paths from the project root (e.g.
    /// `/content/en/foo.md`) alongside links written relative to a configured
    /// root (e.g. `/foo.md` with `roots = ["content/en"]`). A warning is
    /// emitted only when no root — configured or implicit — contains the target.
    fn validate_absolute_link_via_roots(
        url: &str,
        roots: &[String],
        project_root: &Path,
        policy: Option<&crate::lint_context::LinkTargetPolicy>,
    ) -> Option<String> {
        if Self::resolve_absolute_via_roots(url, roots, project_root, policy).is_some() {
            return None;
        }

        let msg = if roots.is_empty() {
            format!("Absolute link '{url}' was not found under the project root")
        } else {
            format!("Absolute link '{url}' was not found under any configured root or the project root")
        };
        Some(msg)
    }

    /// Resolve an absolute link under the MkDocs `docs_dir` of the document at
    /// `source_path`, or `None` when no mkdocs.yml governs it.
    ///
    /// MkDocs mode: an extensionless directory link must have index.md, so
    /// `require_index_for_dirs = true` applies to every directory hit.
    fn resolve_absolute_via_docs_dir(
        url: &str,
        source_path: &Path,
        policy: Option<&crate::lint_context::LinkTargetPolicy>,
    ) -> Option<Resolution> {
        let docs_dir = resolve_docs_dir(source_path)?;
        let decoded = Self::prepare_absolute_url(url);
        Some(Self::resolve_under_root_with_opts(&docs_dir, &decoded, true, policy))
    }

    /// The target of an absolute link under the first configured root that
    /// holds it, then under the project root, and where it was found.
    ///
    /// Filesystem mode: an existing directory is a valid target, so
    /// `require_index_for_dirs = false` aligns with relative-link behavior. (#632)
    fn resolve_absolute_via_roots(
        url: &str,
        roots: &[String],
        project_root: &Path,
        policy: Option<&crate::lint_context::LinkTargetPolicy>,
    ) -> Option<(PathBuf, TargetOrigin)> {
        let decoded = Self::prepare_absolute_url(url);
        roots
            .iter()
            .map(|root| Self::resolve_against_project_root(root, project_root))
            .chain(std::iter::once(project_root.to_path_buf()))
            .find_map(
                |root| match Self::resolve_under_root_with_opts(&root, &decoded, false, policy) {
                    Resolution::Found(target, origin) => Some((target, origin)),
                    _ => None,
                },
            )
    }

    /// Decode an absolute-link URL into a filesystem-relative path. Strips the
    /// leading `/`, query/fragment suffix, and percent-encoding.
    fn prepare_absolute_url(url: &str) -> String {
        let relative_url = url.trim_start_matches('/');
        let file_path = Self::strip_query_and_fragment(relative_url);
        url_decode(file_path)
    }

    /// Try to resolve a decoded absolute-link path under a single root directory.
    ///
    /// `require_index_for_dirs` says what a link that lands on a directory means,
    /// and the two answers belong to two different worlds:
    ///
    /// - `true` (MkDocs / docs-dir mode): a URL is a route, and MkDocs serves
    ///   `/section` from `section/index.md`. A directory with no `index.md` is a
    ///   route that 404s, so it is reported.
    ///
    /// - `false` (roots / filesystem mode): a link names a path on disk, so an
    ///   existing directory is a valid target. That is what relative links already
    ///   do (they ask only whether the target is there), and the punctuation of
    ///   the link does not change it: `/adir`, `/adir/` and `/adir/#section` all
    ///   name the same directory, and no router is going to turn one of them into
    ///   `index.md`.
    ///
    /// Every path is resolved under `root_path`, which is therefore the anchor
    /// for the spelling check: a target is found only under the case the link
    /// writes it in.
    ///
    /// A run with a supplied document set consults it first, the way relative
    /// links do; a closed-world run never looks at disk.
    ///
    /// On disk, strategies apply in order:
    /// 1. A directory hit, answered by the mode as described above. Must be checked
    ///    before `resolve_existing_target`, because a directory is one of
    ///    the things a target can be.
    /// 2. Direct existence (with markdown-extension fallback for extensionless links).
    /// 3. `.html`/`.htm` links: look for a markdown source with the same stem.
    ///
    /// `Found` carries the file the link lands on: the section's `index.md` for
    /// a docs-dir route, the directory itself in filesystem mode.
    fn resolve_under_root_with_opts(
        root_path: &Path,
        decoded: &str,
        require_index_for_dirs: bool,
        policy: Option<&crate::lint_context::LinkTargetPolicy>,
    ) -> Resolution {
        let resolved = root_path.join(decoded);

        if let Some(policy) = policy {
            if let Some(resolution) = Self::resolve_supplied_under_root(&resolved, require_index_for_dirs, policy) {
                return resolution;
            }
            if !policy.allow_disk_fallback() {
                return Resolution::NotFound { resolved };
            }
        }

        if resolved.is_dir() && exists_exact_case(root_path, &resolved) {
            if !require_index_for_dirs {
                return Resolution::Found(resolved, TargetOrigin::Disk);
            }
            let index = resolved.join("index.md");
            return if exists_exact_case(root_path, &index) {
                Resolution::Found(index, TargetOrigin::Disk)
            } else {
                Resolution::DirectoryWithoutIndex { resolved }
            };
        }

        if let Some(target) = resolve_existing_target(root_path, &resolved) {
            return Resolution::Found(target, TargetOrigin::Disk);
        }

        // For .html/.htm links, accept a matching markdown source in the same
        // directory: supports doc sites that compile .md to .html.
        if let Some(source) = html_markdown_sources(&resolved).find(|source| exists_exact_case(root_path, source)) {
            return Resolution::Found(source, TargetOrigin::Disk);
        }

        Resolution::NotFound { resolved }
    }

    /// `resolve_under_root_with_opts` against the supplied document set.
    ///
    /// `None` leaves the answer to disk in an open-world run. A supplied
    /// directory without a supplied `index.md` is only reported in a closed
    /// world, where disk cannot supply one.
    fn resolve_supplied_under_root(
        resolved: &Path,
        require_index_for_dirs: bool,
        policy: &crate::lint_context::LinkTargetPolicy,
    ) -> Option<Resolution> {
        let Some(supplied) = policy.resolve_supplied(resolved) else {
            return html_markdown_sources(resolved)
                .find(|source| policy.contains(source))
                .map(|source| Resolution::Found(source, TargetOrigin::Supplied));
        };
        if policy.contains(&supplied) || !require_index_for_dirs {
            return Some(Resolution::Found(supplied, TargetOrigin::Supplied));
        }
        let index = supplied.join("index.md");
        if policy.contains(&index) {
            Some(Resolution::Found(index, TargetOrigin::Supplied))
        } else if policy.allow_disk_fallback() {
            None
        } else {
            Some(Resolution::DirectoryWithoutIndex {
                resolved: resolved.to_path_buf(),
            })
        }
    }
}

/// Cache invalidation for the on-disk lint cache, which only exists in builds
/// with a filesystem and the `blake3` hasher (native and WASI). The browser build
/// has neither, so nothing here can be reached from it.
#[cfg(feature = "blake3")]
impl MD057ExistingRelativeLinks {
    /// Fingerprint the filesystem facts that can change this file's MD057 verdict.
    ///
    /// The caller supplies path inputs from a content-matched workspace-index
    /// entry. Resolution stays here so cache validation follows the same config,
    /// project-root, search-path, and flavor rules as `check`.
    fn link_target_fingerprint(
        &self,
        source_file: &Path,
        flavor: crate::config::MarkdownFlavor,
        file_index: &FileIndex,
    ) -> String {
        let mut hasher = blake3::Hasher::new();
        hasher.update(b"rumdl-md057-dependencies-v1");
        if file_index.md057_link_targets.is_empty() {
            return hasher.finalize().to_hex().to_string();
        }

        let _resolution_scope = begin_resolution_scope();
        let explicit_base = self.base_path.lock().ok().and_then(|guard| guard.clone());
        let project_root = explicit_base.clone().unwrap_or_else(|| project_root().to_path_buf());
        // Only a relative destination needs the document's own location, so a
        // document whose targets are all absolute never touches the filesystem
        // to resolve it.
        let anchor = LazyCell::new(|| self.document_anchor(flavor, Some(source_file), explicit_base, &project_root));

        for dependency in &file_index.md057_link_targets {
            if let crate::workspace_index::LinkOrigin::FrontMatter { field } = &dependency.origin
                && !self.config.admits_frontmatter_field(field.as_deref())
            {
                continue;
            }

            // Comment destinations are tracked whether or not the option is on
            // in the configuration: an inline directive can enable it for this
            // one file, after the cache key was formed. A configuration-level
            // toggle is already covered by the config hash.
            let from_comment = matches!(dependency.origin, crate::workspace_index::LinkOrigin::HtmlComment);

            let url = dependency.target.as_str();
            if !link_candidates::names_file(url, flavor) {
                continue;
            }

            Self::hash_bytes(&mut hasher, url.as_bytes());
            if Self::is_absolute_path(url) {
                match self.config.absolute_links {
                    AbsoluteLinksOption::Ignore | AbsoluteLinksOption::Warn => {}
                    AbsoluteLinksOption::RelativeToDocs => {
                        hasher.update(b"docs");
                        if let Some(docs_dir) = resolve_docs_dir(source_file) {
                            Self::observe_absolute_resolution(&mut hasher, &docs_dir, url, true);
                        } else {
                            hasher.update(b"no-docs-dir");
                        }
                    }
                    AbsoluteLinksOption::RelativeToRoots => {
                        hasher.update(b"roots");
                        let decoded = Self::prepare_absolute_url(url);
                        let mut found = false;
                        for root in &self.config.roots {
                            let root_path = Self::resolve_against_project_root(root, &project_root);
                            if Self::observe_under_root(&mut hasher, &root_path, &decoded, false) {
                                found = true;
                                break;
                            }
                        }
                        if !found {
                            Self::observe_under_root(&mut hasher, &project_root, &decoded, false);
                        }
                    }
                }
            } else {
                hasher.update(b"relative");
                if self.config.self_referential_links
                    && !from_comment
                    && Self::observe_self_referential_resolution(
                        &mut hasher,
                        url,
                        &anchor.base_path,
                        &anchor.search_paths,
                        anchor.self_path.as_deref().unwrap_or(source_file),
                    )
                {
                    continue;
                }
                Self::observe_relative_resolution(&mut hasher, url, &anchor.base_path, &anchor.search_paths);
            }
        }

        hasher.finalize().to_hex().to_string()
    }

    fn hash_bytes(hasher: &mut blake3::Hasher, bytes: &[u8]) {
        hasher.update(&(bytes.len() as u64).to_le_bytes());
        hasher.update(bytes);
    }

    fn hash_path(hasher: &mut blake3::Hasher, path: &Path) {
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt;
            Self::hash_bytes(hasher, path.as_os_str().as_bytes());
        }
        #[cfg(windows)]
        {
            use std::os::windows::ffi::OsStrExt;
            let encoded: Vec<u8> = path.as_os_str().encode_wide().flat_map(u16::to_le_bytes).collect();
            Self::hash_bytes(hasher, &encoded);
        }
        #[cfg(not(any(unix, windows)))]
        Self::hash_bytes(hasher, path.to_string_lossy().as_bytes());
    }

    /// Record one path and what is there, judged the way the check judges it: a
    /// target the filesystem answers for under a spelling it does not store
    /// counts as missing, so renaming a file to the case its links use changes
    /// the fingerprint and the cached verdict is thrown away.
    fn observe_path(hasher: &mut blake3::Hasher, anchor: &Path, path: &Path) -> DependencyPathState {
        Self::hash_path(hasher, path);
        let state = if exists_exact_case(anchor, path) {
            match std::fs::metadata(path) {
                Ok(metadata) if metadata.is_file() => DependencyPathState::File,
                Ok(metadata) if metadata.is_dir() => DependencyPathState::Directory,
                Ok(_) => DependencyPathState::Other,
                Err(_) => DependencyPathState::Missing,
            }
        } else {
            DependencyPathState::Missing
        };
        hasher.update(&[match state {
            DependencyPathState::Missing => 0,
            DependencyPathState::File => 1,
            DependencyPathState::Directory => 2,
            DependencyPathState::Other => 3,
        }]);
        state
    }

    fn observe_existing_target(hasher: &mut blake3::Hasher, anchor: &Path, path: &Path) -> Option<PathBuf> {
        if Self::observe_path(hasher, anchor, path) != DependencyPathState::Missing {
            return Some(path.to_path_buf());
        }
        if path.extension().is_none() {
            for extension in MARKDOWN_EXTENSIONS {
                let candidate = path.with_extension(&extension[1..]);
                if Self::observe_path(hasher, anchor, &candidate) != DependencyPathState::Missing {
                    return Some(candidate);
                }
            }
        }
        None
    }

    fn observe_self_referential_resolution(
        hasher: &mut blake3::Hasher,
        url: &str,
        base_path: &Path,
        search_paths: &[PathBuf],
        source_file: &Path,
    ) -> bool {
        let decoded = url_decode(Self::strip_query_and_fragment(url));
        for directory in std::iter::once(base_path).chain(search_paths.iter().map(PathBuf::as_path)) {
            let candidate = Self::resolve_link_path_with_base(&decoded, directory);
            if let Some(resolved) = Self::observe_existing_target(hasher, directory, &candidate) {
                let canonical = resolved.canonicalize().unwrap_or(resolved);
                hasher.update(b"resolved-identity");
                Self::hash_path(hasher, &canonical);
                return Self::is_same_file(&canonical, source_file);
            }
        }
        false
    }

    fn observe_relative_resolution(hasher: &mut blake3::Hasher, url: &str, base_path: &Path, search_paths: &[PathBuf]) {
        let decoded = url_decode(Self::strip_query_and_fragment(url));
        let resolved = Self::resolve_link_path_with_base(&decoded, base_path);
        if Self::observe_existing_target(hasher, base_path, &resolved).is_some() {
            return;
        }

        if let Some(extension) = resolved.extension().and_then(|extension| extension.to_str())
            && (extension.eq_ignore_ascii_case("html") || extension.eq_ignore_ascii_case("htm"))
            && let (Some(stem), Some(parent)) = (resolved.file_stem().and_then(|stem| stem.to_str()), resolved.parent())
            && MARKDOWN_EXTENSIONS.iter().any(|extension| {
                Self::observe_path(hasher, base_path, &parent.join(format!("{stem}{extension}")))
                    != DependencyPathState::Missing
            })
        {
            return;
        }

        for search_path in search_paths {
            if Self::observe_existing_target(hasher, search_path, &search_path.join(&decoded)).is_some() {
                return;
            }
        }
    }

    fn observe_absolute_resolution(
        hasher: &mut blake3::Hasher,
        root: &Path,
        url: &str,
        require_index_for_dirs: bool,
    ) -> bool {
        let decoded = Self::prepare_absolute_url(url);
        Self::observe_under_root(hasher, root, &decoded, require_index_for_dirs)
    }

    /// Mirror of `resolve_under_root_with_opts` that records the filesystem facts
    /// the verdict rests on. Any change to the resolution order there has to land
    /// here too, or a cached verdict outlives the state that produced it.
    fn observe_under_root(
        hasher: &mut blake3::Hasher,
        root: &Path,
        decoded: &str,
        require_index_for_dirs: bool,
    ) -> bool {
        let resolved = root.join(decoded);
        let resolved_state = Self::observe_path(hasher, root, &resolved);

        if resolved_state == DependencyPathState::Directory {
            if !require_index_for_dirs {
                return true;
            }
            return Self::observe_path(hasher, root, &resolved.join("index.md")) != DependencyPathState::Missing;
        }

        if resolved_state != DependencyPathState::Missing {
            return true;
        }
        if resolved.extension().is_none()
            && MARKDOWN_EXTENSIONS.iter().any(|extension| {
                Self::observe_path(hasher, root, &resolved.with_extension(&extension[1..]))
                    != DependencyPathState::Missing
            })
        {
            return true;
        }

        if let Some(extension) = resolved.extension().and_then(|extension| extension.to_str())
            && (extension.eq_ignore_ascii_case("html") || extension.eq_ignore_ascii_case("htm"))
            && let (Some(stem), Some(parent)) = (resolved.file_stem().and_then(|stem| stem.to_str()), resolved.parent())
        {
            return MARKDOWN_EXTENSIONS.iter().any(|extension| {
                Self::observe_path(hasher, root, &parent.join(format!("{stem}{extension}")))
                    != DependencyPathState::Missing
            });
        }

        false
    }
}

/// Outcome of trying to resolve an absolute link under a single root directory.
/// Carries the resolved path on the failure variants so callers can build
/// specific error messages without recomputing it. A found target also carries
/// where it was found.
enum Resolution {
    Found(PathBuf, TargetOrigin),
    DirectoryWithoutIndex { resolved: PathBuf },
    NotFound { resolved: PathBuf },
}

impl Rule for MD057ExistingRelativeLinks {
    fn name(&self) -> &'static str {
        "MD057"
    }

    fn description(&self) -> &'static str {
        "Relative links should point to existing files"
    }

    fn category(&self) -> RuleCategory {
        RuleCategory::Link
    }

    fn skippable_by_category(&self) -> bool {
        // A frontmatter path is a link this rule resolves, and the document
        // holding it needs no link syntax anywhere else.
        !self.config.check_frontmatter
    }

    fn should_skip(&self, ctx: &crate::lint_context::LintContext) -> bool {
        ctx.content.is_empty() || (!ctx.likely_has_links_or_images() && !self.checks_front_matter_of(ctx))
    }

    fn check(&self, ctx: &crate::lint_context::LintContext) -> LintResult {
        let content = ctx.content;

        if content.is_empty() {
            return Ok(Vec::new());
        }

        // Early returns for performance. A document whose only destinations
        // sit in its frontmatter has no link syntax to find, so the body-link
        // shortcuts only apply when frontmatter is not being checked.
        let has_body_links = content.contains('[') && (content.contains("](") || content.contains("]:"));
        if !has_body_links && !self.checks_front_matter_of(ctx) {
            return Ok(Vec::new());
        }

        let _resolution_scope = begin_resolution_scope();

        let mut warnings = Vec::new();

        // Read the explicit base path (set via `with_path()` in tests) once; it
        // doubles as both the per-file base path and the project root override
        // for absolute-link resolution.
        let explicit_base = self.base_path.lock().ok().and_then(|g| g.clone());

        // Project root used for absolute-link resolution against configured
        // `roots` and as the implicit fallback root. The explicit base wins
        // when set; otherwise the discovered project root is used.
        let project_root: PathBuf = explicit_base.clone().unwrap_or_else(|| project_root().to_path_buf());

        // Without a source file or an explicit base there is no directory to
        // resolve relative links from, so nothing can be validated.
        let source_file = ctx.source_file();
        if explicit_base.is_none() && source_file.is_none() {
            return Ok(warnings);
        }
        // Each file resolves from its own directory, never from a base path
        // cached by an earlier check.
        let anchor: LazyAnchor<'_> = LazyCell::new(Box::new(|| {
            self.document_anchor(ctx.flavor, source_file, explicit_base, &project_root)
        }));

        let mut positions = SourcePositions::new(content, &ctx.lines);
        let mut position = |offset| Self::diagnostic_position(ctx, &mut positions, offset);

        for candidate in link_candidates(ctx) {
            if !self.config.admits(&candidate) || self.is_ignored(&candidate) {
                continue;
            }
            match candidate.kind {
                CandidateKind::Body(destination) => {
                    self.check_body_link(ctx, &destination, &anchor, &project_root, &mut position, &mut warnings);
                }
                CandidateKind::Image(image) => {
                    self.check_image(ctx, &image, &anchor, &project_root, &mut position, &mut warnings);
                }
                CandidateKind::Reference(definition) => {
                    self.check_reference(ctx, &definition, &anchor, &project_root, &mut position, &mut warnings);
                }
                CandidateKind::HtmlComment(link) => {
                    self.check_comment_link(
                        ctx,
                        &link.destination,
                        &anchor,
                        &project_root,
                        &mut position,
                        &mut warnings,
                    );
                }
                CandidateKind::FrontMatter(link) => {
                    self.check_front_matter_link(ctx, candidate.url, &link, &anchor, &project_root, &mut warnings);
                }
            }
        }

        Ok(warnings)
    }

    fn fix_capability(&self) -> FixCapability {
        if self.produces_fixes() {
            FixCapability::ConditionallyFixable
        } else {
            FixCapability::Unfixable
        }
    }

    fn fix(&self, ctx: &crate::lint_context::LintContext) -> Result<String, LintError> {
        if !self.produces_fixes() {
            return Ok(ctx.content.to_string());
        }

        let warnings = self.check(ctx)?;
        let warnings =
            crate::utils::fix_utils::filter_warnings_by_inline_config(warnings, ctx.inline_config(), self.name());
        let mut content = ctx.content.to_string();

        // Collect fixable warnings (compact-paths) sorted by byte offset descending
        let mut fixes: Vec<_> = warnings.iter().filter_map(|w| w.fix.as_ref()).collect();
        fixes.sort_by_key(|f| std::cmp::Reverse(f.range.start));

        // Applying fixes right-to-left lets each range stay valid against the
        // still-unshifted content to its left. A duplicate or overlapping fix
        // would otherwise be applied a second time against content already
        // rewritten by an earlier fix, corrupting it; skip any fix whose range
        // overlaps the one most recently applied.
        let mut last_applied_start: Option<usize> = None;
        for fix in fixes {
            if let Some(prev_start) = last_applied_start
                && fix.range.end > prev_start
            {
                continue;
            }
            if fix.range.end <= content.len() {
                content.replace_range(fix.range.clone(), &fix.replacement);
                last_applied_start = Some(fix.range.start);
            }
        }

        Ok(content)
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    crate::impl_rule_config_sections!(MD057Config);

    fn from_config(config: &crate::config::Config) -> Box<dyn Rule>
    where
        Self: Sized,
    {
        let rule_config = crate::rule_config_serde::load_rule_config::<MD057Config>(config);
        // The flavor is deliberately not captured here: Obsidian attachment-folder
        // detection reads `ctx.flavor`, which resolves per file, so a rule built
        // once for a workspace still honors a per-file flavor override.
        Box::new(Self::build(rule_config, config.withheld_rule_values.contains("MD057")))
    }

    #[cfg(feature = "blake3")]
    fn cache_dependency_fingerprint(
        &self,
        source_file: &Path,
        flavor: crate::config::MarkdownFlavor,
        file_index: Option<&FileIndex>,
    ) -> crate::rule::CacheDependency {
        match file_index {
            Some(file_index) => {
                crate::rule::CacheDependency::Fingerprint(self.link_target_fingerprint(source_file, flavor, file_index))
            }
            None => crate::rule::CacheDependency::Unavailable,
        }
    }

    fn cross_file_scope(&self) -> CrossFileScope {
        CrossFileScope::Workspace
    }

    fn contribute_to_index(&self, ctx: &crate::lint_context::LintContext, index: &mut FileIndex) {
        contribute_link_targets(ctx, index);

        // Use the shared utility for cross-file link extraction
        // This ensures consistent position tracking between CLI and LSP
        let links = extract_cross_file_links(ctx);
        for link in links.relative {
            index.add_cross_file_link(link);
        }
        // Root-relative links are not linted, but indexing them keeps the cached
        // index complete so the LSP can resolve them for find-references.
        for link in links.root_relative {
            index.add_root_relative_link(link);
        }
    }

    fn cross_file_check(
        &self,
        _file_path: &Path,
        _file_index: &FileIndex,
        _workspace_index: &crate::workspace_index::WorkspaceIndex,
    ) -> LintResult {
        // All link targets are already validated by check() on each per-file pass.
        // check() resolves relative links against the file's own directory, handles
        // configured search paths, and applies the absolute_links config.
        // Validating them here too would produce identical duplicate warnings for
        // every broken link. (#631)
        //
        // The cross_file_scope / contribute_to_index / workspace-index infrastructure
        // remains in place to support future cross-file analyses (e.g. heading-anchor
        // validation across files).
        Ok(Vec::new())
    }
}

/// Compute the shortest relative path from `from_dir` to `to_path`.
///
/// Both paths must be normalized (no `.` or `..` components).
/// Returns a relative `PathBuf` that navigates from `from_dir` to `to_path`.
fn shortest_relative_path(from_dir: &Path, to_path: &Path) -> PathBuf {
    let from_components: Vec<_> = from_dir.components().collect();
    let to_components: Vec<_> = to_path.components().collect();

    // The source is a filesystem path. A component of the destination can
    // name the same directory using URL escapes. Keep the written spelling
    // of the remaining components for the replacement.
    let common_len = from_components
        .iter()
        .zip(to_components.iter())
        .take_while(|(a, b)| {
            a == b
                || b.as_os_str()
                    .to_str()
                    .is_some_and(|s| s.contains('%') && a.as_os_str() == OsStr::new(&url_decode(s)))
        })
        .count();

    let mut result = PathBuf::new();

    // Go up for each remaining component in from_dir
    for _ in common_len..from_components.len() {
        result.push("..");
    }

    // Append remaining components from to_path
    for component in &to_components[common_len..] {
        result.push(component);
    }

    result
}

/// Check if a relative link path can be shortened.
///
/// Given the source directory and the raw link path, computes whether there's
/// a shorter equivalent path. Returns `Some(compact_path)` if the link can
/// be simplified, `None` if it's already optimal.
fn compute_compact_path(source_dir: &Path, raw_link_path: &str) -> Option<String> {
    let link_path = Path::new(raw_link_path);

    // Only check paths that contain traversal (../ or ./)
    let has_traversal = link_path
        .components()
        .any(|c| matches!(c, std::path::Component::ParentDir | std::path::Component::CurDir));

    if !has_traversal {
        return None;
    }

    // Resolve: source_dir + raw_link_path, then normalize
    let combined = source_dir.join(link_path);
    let normalized_target = normalize_relative_path(&combined);

    // Compute shortest path from source_dir back to the normalized target
    let normalized_source = normalize_relative_path(source_dir);
    let shortest = shortest_relative_path(&normalized_source, &normalized_target);

    // Compare against the raw link path — if it differs, the path can be compacted
    if shortest != link_path {
        let compact = shortest.to_string_lossy().to_string();
        // Avoid suggesting empty path
        if compact.is_empty() {
            return None;
        }
        // Markdown links always use forward slashes regardless of platform
        Some(compact.replace('\\', "/"))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workspace_index::{CrossFileLinkIndex, LinkOrigin};
    use std::fs::File;
    use std::io::Write;
    use tempfile::tempdir;

    #[test]
    fn test_strip_query_and_fragment() {
        // Test query parameter stripping
        assert_eq!(
            MD057ExistingRelativeLinks::strip_query_and_fragment("file.png?raw=true"),
            "file.png"
        );
        assert_eq!(
            MD057ExistingRelativeLinks::strip_query_and_fragment("file.png?raw=true&version=1"),
            "file.png"
        );
        assert_eq!(
            MD057ExistingRelativeLinks::strip_query_and_fragment("file.png?"),
            "file.png"
        );

        // Test fragment stripping
        assert_eq!(
            MD057ExistingRelativeLinks::strip_query_and_fragment("file.md#section"),
            "file.md"
        );
        assert_eq!(
            MD057ExistingRelativeLinks::strip_query_and_fragment("file.md#"),
            "file.md"
        );

        // Test both query and fragment (query comes first, per RFC 3986)
        assert_eq!(
            MD057ExistingRelativeLinks::strip_query_and_fragment("file.md?raw=true#section"),
            "file.md"
        );

        // Test no query or fragment
        assert_eq!(
            MD057ExistingRelativeLinks::strip_query_and_fragment("file.png"),
            "file.png"
        );

        // Test with path
        assert_eq!(
            MD057ExistingRelativeLinks::strip_query_and_fragment("path/to/image.png?raw=true"),
            "path/to/image.png"
        );
        assert_eq!(
            MD057ExistingRelativeLinks::strip_query_and_fragment("path/to/image.png?raw=true#anchor"),
            "path/to/image.png"
        );

        // Edge case: fragment before query (non-standard but possible)
        assert_eq!(
            MD057ExistingRelativeLinks::strip_query_and_fragment("file.md#section?query"),
            "file.md"
        );
    }

    #[test]
    fn test_url_decode() {
        // Simple space encoding
        assert_eq!(url_decode("penguin%20with%20space.jpg"), "penguin with space.jpg");

        // Path with encoded spaces
        assert_eq!(url_decode("assets/my%20file%20name.png"), "assets/my file name.png");

        // Multiple encoded characters
        assert_eq!(url_decode("hello%20world%21.md"), "hello world!.md");

        // Lowercase hex
        assert_eq!(url_decode("%2f%2e%2e"), "/..");

        // Uppercase hex
        assert_eq!(url_decode("%2F%2E%2E"), "/..");

        // Mixed case hex
        assert_eq!(url_decode("%2f%2E%2e"), "/..");

        // No encoding - return as-is
        assert_eq!(url_decode("normal-file.md"), "normal-file.md");

        // Incomplete percent encoding - leave as-is
        assert_eq!(url_decode("file%2.txt"), "file%2.txt");

        // Percent at end - leave as-is
        assert_eq!(url_decode("file%"), "file%");

        // Invalid hex digits - leave as-is
        assert_eq!(url_decode("file%GG.txt"), "file%GG.txt");

        // Plus sign (should NOT be decoded - that's form encoding, not URL encoding)
        assert_eq!(url_decode("file+name.txt"), "file+name.txt");

        // Empty string
        assert_eq!(url_decode(""), "");

        // UTF-8 multi-byte characters (é = C3 A9 in UTF-8)
        assert_eq!(url_decode("caf%C3%A9.md"), "café.md");

        // Multiple consecutive encoded characters
        assert_eq!(url_decode("%20%20%20"), "   ");

        // Encoded path separators
        assert_eq!(url_decode("path%2Fto%2Ffile.md"), "path/to/file.md");

        // Mixed encoded and non-encoded
        assert_eq!(url_decode("hello%20world/foo%20bar.md"), "hello world/foo bar.md");

        // Special characters that are commonly encoded
        assert_eq!(url_decode("file%5B1%5D.md"), "file[1].md");

        // Percent at position that looks like encoding but isn't valid
        assert_eq!(url_decode("100%pure.md"), "100%pure.md");
    }

    #[test]
    fn test_url_encoded_filenames() {
        // Create a temporary directory for test files
        let temp_dir = tempdir().unwrap();
        let base_path = temp_dir.path();

        // Create a file with spaces in the name
        let file_with_spaces = base_path.join("penguin with space.jpg");
        File::create(&file_with_spaces)
            .unwrap()
            .write_all(b"image data")
            .unwrap();

        // Create a subdirectory with spaces
        let subdir = base_path.join("my images");
        std::fs::create_dir(&subdir).unwrap();
        let nested_file = subdir.join("photo 1.png");
        File::create(&nested_file).unwrap().write_all(b"photo data").unwrap();

        // Test content with URL-encoded links
        let content = r#"
# Test Document with URL-Encoded Links

![Penguin](penguin%20with%20space.jpg)
![Photo](my%20images/photo%201.png)
![Missing](missing%20file.jpg)
"#;

        let rule = MD057ExistingRelativeLinks::new().with_path(base_path);

        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        // Should only have one warning for the missing file
        assert_eq!(
            result.len(),
            1,
            "Should only warn about missing%20file.jpg. Got: {result:?}"
        );
        assert!(
            result[0].message.contains("missing%20file.jpg"),
            "Warning should mention the URL-encoded filename"
        );
    }

    #[test]
    fn test_external_urls() {
        // Common web protocols
        assert!(is_external_url("https://example.com"));
        assert!(is_external_url("http://example.com"));
        assert!(is_external_url("ftp://example.com"));
        assert!(is_external_url("www.example.com"));
        assert!(is_external_url("example.com"));

        // Special URI schemes
        assert!(is_external_url("file:///path/to/file"));
        assert!(is_external_url("smb://server/share"));
        assert!(is_external_url("macappstores://apps.apple.com/"));
        assert!(is_external_url("mailto:user@example.com"));
        assert!(is_external_url("tel:+1234567890"));
        assert!(is_external_url("data:text/plain;base64,SGVsbG8="));
        assert!(is_external_url("javascript:void(0)"));
        assert!(is_external_url("ssh://git@github.com/repo"));
        assert!(is_external_url("git://github.com/repo.git"));

        // Email addresses without mailto: protocol
        // These are clearly not file links and should be skipped
        assert!(is_external_url("user@example.com"));
        assert!(is_external_url("steering@kubernetes.io"));
        assert!(is_external_url("john.doe+filter@company.co.uk"));
        assert!(is_external_url("user_name@sub.domain.com"));
        assert!(is_external_url("firstname.lastname+tag@really.long.domain.example.org"));

        // Template variables should be skipped (not checked as relative links)
        assert!(is_external_url("{{URL}}")); // Handlebars/Mustache
        assert!(is_external_url("{{#URL}}")); // Handlebars block helper
        assert!(is_external_url("{{> partial}}")); // Handlebars partial
        assert!(is_external_url("{{ variable }}")); // Mustache with spaces
        assert!(is_external_url("{{% include %}}")); // Jinja2/Hugo shortcode
        assert!(is_external_url("{{")); // Even partial matches (regex edge case)

        // Absolute paths are NOT external (handled separately via is_absolute_path)
        // By default they are ignored, but can be configured to warn
        assert!(!is_external_url("/api/v1/users"));
        assert!(!is_external_url("/blog/2024/release.html"));
        assert!(!is_external_url("/react/hooks/use-state.html"));
        assert!(!is_external_url("/pkg/runtime"));
        assert!(!is_external_url("/doc/go1compat"));
        assert!(!is_external_url("/index.html"));
        assert!(!is_external_url("/assets/logo.png"));

        // But is_absolute_path should detect them
        assert!(MD057ExistingRelativeLinks::is_absolute_path("/api/v1/users"));
        assert!(MD057ExistingRelativeLinks::is_absolute_path("/blog/2024/release.html"));
        assert!(MD057ExistingRelativeLinks::is_absolute_path("/index.html"));
        assert!(!MD057ExistingRelativeLinks::is_absolute_path("./relative.md"));
        assert!(!MD057ExistingRelativeLinks::is_absolute_path("relative.md"));

        // Framework path aliases should be skipped (resolved by build tools)
        // Tilde prefix (common in Vite, Nuxt, Astro for project root)
        assert!(is_external_url("~/assets/image.png"));
        assert!(is_external_url("~/components/Button.vue"));
        assert!(is_external_url("~assets/logo.svg")); // Nuxt style without /

        // @ prefix (common in Vue, webpack, Vite aliases)
        assert!(is_external_url("@/components/Header.vue"));
        assert!(is_external_url("@images/photo.jpg"));
        assert!(is_external_url("@assets/styles.css"));

        // Relative paths should NOT be external (should be validated)
        assert!(!is_external_url("./relative/path.md"));
        assert!(!is_external_url("relative/path.md"));
        assert!(!is_external_url("../parent/path.md"));
    }

    #[test]
    fn test_dot_com_only_skips_bare_domains() {
        // Bare domains ending in .com are treated as external (skipped).
        assert!(is_external_url("example.com"));
        assert!(is_external_url("sub.example.com"));

        // A relative path that merely ends in ".com" must NOT be skipped:
        // it contains a path separator, so it is a relative file reference
        // that should be validated, not assumed external.
        assert!(!is_external_url("../../vendor.com"));
        assert!(!is_external_url("./vendor.com"));
        assert!(!is_external_url("docs/vendor.com"));
    }

    #[test]
    fn test_framework_path_aliases() {
        // Create a temporary directory for test files
        let temp_dir = tempdir().unwrap();
        let base_path = temp_dir.path();

        // Test content with framework path aliases (should all be skipped)
        let content = r#"
# Framework Path Aliases

![Image 1](~/assets/penguin.jpg)
![Image 2](~assets/logo.svg)
![Image 3](@images/photo.jpg)
![Image 4](@/components/icon.svg)
[Link](@/pages/about.md)

This is a [real missing link](missing.md) that should be flagged.
"#;

        let rule = MD057ExistingRelativeLinks::new().with_path(base_path);

        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        // Should only have one warning for the real missing link
        assert_eq!(
            result.len(),
            1,
            "Should only warn about missing.md, not framework aliases. Got: {result:?}"
        );
        assert!(
            result[0].message.contains("missing.md"),
            "Warning should be for missing.md"
        );
    }

    #[test]
    fn test_url_decode_security_path_traversal() {
        // Ensure URL decoding doesn't enable path traversal attacks
        // The decoded path is still validated against the base path
        let temp_dir = tempdir().unwrap();
        let base_path = temp_dir.path();

        // Create a file in the temp directory
        let file_in_base = base_path.join("safe.md");
        File::create(&file_in_base).unwrap().write_all(b"# Safe").unwrap();

        // Test with encoded path traversal attempt
        // Use a path that definitely won't exist on any platform (not /etc/passwd which exists on Linux)
        // %2F = /, so ..%2F..%2Fnonexistent%2Ffile = ../../nonexistent/file
        // %252F = %2F (double encoded), so ..%252F..%252F = ..%2F..%2F (literal, won't decode to ..)
        let content = r#"
[Traversal attempt](..%2F..%2Fnonexistent_dir_12345%2Fmissing.md)
[Double encoded](..%252F..%252Fnonexistent%252Ffile.md)
[Safe link](safe.md)
"#;

        let rule = MD057ExistingRelativeLinks::new().with_path(base_path);

        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        // The traversal attempts should still be flagged as missing
        // (they don't exist relative to base_path after decoding)
        assert_eq!(
            result.len(),
            2,
            "Should have warnings for traversal attempts. Got: {result:?}"
        );
    }

    #[test]
    fn test_url_encoded_utf8_filenames() {
        // Test with actual UTF-8 encoded filenames
        let temp_dir = tempdir().unwrap();
        let base_path = temp_dir.path();

        // Create files with unicode names
        let cafe_file = base_path.join("café.md");
        File::create(&cafe_file).unwrap().write_all(b"# Cafe").unwrap();

        let content = r#"
[Café link](caf%C3%A9.md)
[Missing unicode](r%C3%A9sum%C3%A9.md)
"#;

        let rule = MD057ExistingRelativeLinks::new().with_path(base_path);

        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        // Should only warn about the missing file
        assert_eq!(
            result.len(),
            1,
            "Should only warn about missing résumé.md. Got: {result:?}"
        );
        assert!(
            result[0].message.contains("r%C3%A9sum%C3%A9.md"),
            "Warning should mention the URL-encoded filename"
        );
    }

    #[test]
    fn test_url_encoded_emoji_filenames() {
        // URL-encoded emoji paths should be correctly resolved
        // 👤 = U+1F464 = F0 9F 91 A4 in UTF-8
        let temp_dir = tempdir().unwrap();
        let base_path = temp_dir.path();

        // Create directory with emoji in name: 👤 Personal
        let emoji_dir = base_path.join("👤 Personal");
        std::fs::create_dir(&emoji_dir).unwrap();

        // Create file in that directory: TV Shows.md
        let file_path = emoji_dir.join("TV Shows.md");
        File::create(&file_path)
            .unwrap()
            .write_all(b"# TV Shows\n\nContent here.")
            .unwrap();

        // Test content with URL-encoded emoji link
        // %F0%9F%91%A4 = 👤, %20 = space
        let content = r#"
# Test Document

[TV Shows](./%F0%9F%91%A4%20Personal/TV%20Shows.md)
[Missing](./%F0%9F%91%A4%20Personal/Missing.md)
"#;

        let rule = MD057ExistingRelativeLinks::new().with_path(base_path);

        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        // Should only warn about the missing file, not the valid emoji path
        assert_eq!(result.len(), 1, "Should only warn about missing file. Got: {result:?}");
        assert!(
            result[0].message.contains("Missing.md"),
            "Warning should be for Missing.md, got: {}",
            result[0].message
        );
    }

    #[test]
    fn test_no_warnings_without_base_path() {
        let rule = MD057ExistingRelativeLinks::new();
        let content = "[Link](missing.md)";

        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(result.is_empty(), "Should have no warnings without base path");
    }

    #[test]
    fn test_existing_and_missing_links() {
        // Create a temporary directory for test files
        let temp_dir = tempdir().unwrap();
        let base_path = temp_dir.path();

        // Create an existing file
        let exists_path = base_path.join("exists.md");
        File::create(&exists_path).unwrap().write_all(b"# Test File").unwrap();

        // Verify the file exists
        assert!(exists_path.exists(), "exists.md should exist for this test");

        // Create test content with both existing and missing links
        let content = r#"
# Test Document

[Valid Link](exists.md)
[Invalid Link](missing.md)
[External Link](https://example.com)
[Media Link](image.jpg)
        "#;

        // Initialize rule with the base path (default: check all files including media)
        let rule = MD057ExistingRelativeLinks::new().with_path(base_path);

        // Test the rule
        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        // Should have two warnings: missing.md and image.jpg (both don't exist)
        assert_eq!(result.len(), 2);
        let messages: Vec<_> = result.iter().map(|w| w.message.as_str()).collect();
        assert!(messages.iter().any(|m| m.contains("missing.md")));
        assert!(messages.iter().any(|m| m.contains("image.jpg")));
    }

    #[test]
    fn test_angle_bracket_links() {
        // Create a temporary directory for test files
        let temp_dir = tempdir().unwrap();
        let base_path = temp_dir.path();

        // Create an existing file
        let exists_path = base_path.join("exists.md");
        File::create(&exists_path).unwrap().write_all(b"# Test File").unwrap();

        // Create test content with angle bracket links
        let content = r#"
# Test Document

[Valid Link](<exists.md>)
[Invalid Link](<missing.md>)
[External Link](<https://example.com>)
    "#;

        // Test with default settings
        let rule = MD057ExistingRelativeLinks::new().with_path(base_path);

        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        // Should have one warning for missing.md
        assert_eq!(result.len(), 1, "Should have exactly one warning");
        assert!(
            result[0].message.contains("missing.md"),
            "Warning should mention missing.md"
        );
    }

    #[test]
    fn test_angle_bracket_links_with_parens() {
        // Create a temporary directory for test files
        let temp_dir = tempdir().unwrap();
        let base_path = temp_dir.path();

        // Create directory structure with parentheses in path
        let app_dir = base_path.join("app");
        std::fs::create_dir(&app_dir).unwrap();
        let upload_dir = app_dir.join("(upload)");
        std::fs::create_dir(&upload_dir).unwrap();
        let page_file = upload_dir.join("page.tsx");
        File::create(&page_file)
            .unwrap()
            .write_all(b"export default function Page() {}")
            .unwrap();

        // Create test content with angle bracket links containing parentheses
        let content = r#"
# Test Document with Paths Containing Parens

[Upload Page](<app/(upload)/page.tsx>)
[Unix pipe](<https://en.wikipedia.org/wiki/Pipeline_(Unix)>)
[Missing](<app/(missing)/file.md>)
"#;

        let rule = MD057ExistingRelativeLinks::new().with_path(base_path);

        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        // Should only have one warning for the missing file
        assert_eq!(
            result.len(),
            1,
            "Should have exactly one warning for missing file. Got: {result:?}"
        );
        assert!(
            result[0].message.contains("app/(missing)/file.md"),
            "Warning should mention app/(missing)/file.md"
        );
    }

    #[test]
    fn test_balanced_parentheses_in_link_paths() {
        // Reproduces https://github.com/rvben/rumdl/issues/830:
        // links whose file path contains balanced parentheses used to be
        // truncated at the first ')' and reported as missing even when the
        // target exists on disk.
        let temp_dir = tempdir().unwrap();
        let base_path = temp_dir.path();

        // Existing file with parens in its name
        let paren_file = base_path.join("file(inner).md");
        File::create(&paren_file)
            .unwrap()
            .write_all(b"# file(inner).md\n")
            .unwrap();

        // Existing file inside a folder with parens in its name
        let folder = base_path.join("folder(inner)");
        std::fs::create_dir(&folder).unwrap();
        File::create(folder.join("file.md"))
            .unwrap()
            .write_all(b"# folder(inner)/file.md\n")
            .unwrap();

        let content = r#"
# Test cases

[File with parenthesis exists](file(inner).md)
[Folder with parenthesis exists](folder(inner)/file.md)
[Missing with parenthesis](missing(inner).md)
"#;

        let rule = MD057ExistingRelativeLinks::new().with_path(base_path);

        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        // The two existing targets must not warn, and the missing one must be
        // reported with its full, untruncated path.
        assert_eq!(
            result.len(),
            1,
            "Expected exactly one warning (the missing file). Got: {result:?}"
        );
        assert!(
            result[0].message.contains("missing(inner).md"),
            "Warning should name the full path `missing(inner).md`, got: {}",
            result[0].message
        );
    }

    #[test]
    fn test_all_file_types_checked() {
        // Create a temporary directory for test files
        let temp_dir = tempdir().unwrap();
        let base_path = temp_dir.path();

        // Create a test with various file types - all should be checked
        let content = r#"
[Image Link](image.jpg)
[Video Link](video.mp4)
[Markdown Link](document.md)
[PDF Link](file.pdf)
"#;

        let rule = MD057ExistingRelativeLinks::new().with_path(base_path);

        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        // Should warn about all missing files regardless of extension
        assert_eq!(result.len(), 4, "Should have warnings for all missing files");
    }

    #[test]
    fn test_code_span_detection() {
        let rule = MD057ExistingRelativeLinks::new();

        // Create a temporary directory for test files
        let temp_dir = tempdir().unwrap();
        let base_path = temp_dir.path();

        let rule = rule.with_path(base_path);

        // Test with document structure
        let content = "This is a [link](nonexistent.md) and `[not a link](not-checked.md)` in code.";

        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        // Should only find the real link, not the one in code
        assert_eq!(result.len(), 1, "Should only flag the real link");
        assert!(result[0].message.contains("nonexistent.md"));
    }

    #[test]
    fn test_inline_code_spans() {
        // Create a temporary directory for test files
        let temp_dir = tempdir().unwrap();
        let base_path = temp_dir.path();

        // Create test content with links in inline code spans
        let content = r#"
# Test Document

This is a normal link: [Link](missing.md)

This is a code span with a link: `[Link](another-missing.md)`

Some more text with `inline code [Link](yet-another-missing.md) embedded`.

    "#;

        // Initialize rule with the base path
        let rule = MD057ExistingRelativeLinks::new().with_path(base_path);

        // Test the rule
        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        // Should only have warning for the normal link, not for links in code spans
        assert_eq!(result.len(), 1, "Should have exactly one warning");
        assert!(
            result[0].message.contains("missing.md"),
            "Warning should be for missing.md"
        );
        assert!(
            !result.iter().any(|w| w.message.contains("another-missing.md")),
            "Should not warn about link in code span"
        );
        assert!(
            !result.iter().any(|w| w.message.contains("yet-another-missing.md")),
            "Should not warn about link in inline code"
        );
    }

    #[test]
    fn test_extensionless_link_resolution() {
        // Create a temporary directory for test files
        let temp_dir = tempdir().unwrap();
        let base_path = temp_dir.path();

        // Create a markdown file WITHOUT specifying .md extension in the link
        let page_path = base_path.join("page.md");
        File::create(&page_path).unwrap().write_all(b"# Page").unwrap();

        // Test content with extensionless link that should resolve to page.md
        let content = r#"
# Test Document

[Link without extension](page)
[Link with extension](page.md)
[Missing link](nonexistent)
"#;

        let rule = MD057ExistingRelativeLinks::new().with_path(base_path);

        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        // Should only have warning for nonexistent link
        // Both "page" and "page.md" should resolve to the same file
        assert_eq!(result.len(), 1, "Should only warn about nonexistent link");
        assert!(
            result[0].message.contains("nonexistent"),
            "Warning should be for 'nonexistent' not 'page'"
        );
    }

    // Cross-file validation tests
    #[test]
    fn test_cross_file_scope() {
        let rule = MD057ExistingRelativeLinks::new();
        assert_eq!(rule.cross_file_scope(), CrossFileScope::Workspace);
    }

    #[test]
    fn test_contribute_to_index_extracts_markdown_links() {
        let rule = MD057ExistingRelativeLinks::new();
        let content = r#"
# Document

[Link to docs](./docs/guide.md)
[Link with fragment](./other.md#section)
[External link](https://example.com)
[Image link](image.png)
[Media file](video.mp4)
"#;

        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let mut index = FileIndex::new();
        rule.contribute_to_index(&ctx, &mut index);

        // Should only index markdown file links
        assert_eq!(index.cross_file_links.len(), 2);

        // Check first link
        assert_eq!(index.cross_file_links[0].target_path, "./docs/guide.md");
        assert_eq!(index.cross_file_links[0].fragment, "");

        // Check second link (with fragment)
        assert_eq!(index.cross_file_links[1].target_path, "./other.md");
        assert_eq!(index.cross_file_links[1].fragment, "section");
    }

    #[test]
    fn test_contribute_to_index_skips_external_and_anchors() {
        let rule = MD057ExistingRelativeLinks::new();
        let content = r#"
# Document

[External](https://example.com)
[Another external](http://example.org)
[Fragment only](#section)
[FTP link](ftp://files.example.com)
[Mail link](mailto:test@example.com)
[WWW link](www.example.com)
"#;

        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let mut index = FileIndex::new();
        rule.contribute_to_index(&ctx, &mut index);

        // Should not index any of these
        assert_eq!(index.cross_file_links.len(), 0);
    }

    #[test]
    fn test_cross_file_check_valid_link() {
        use crate::workspace_index::WorkspaceIndex;

        let rule = MD057ExistingRelativeLinks::new();

        // Create a workspace index with the target file
        let mut workspace_index = WorkspaceIndex::new();
        workspace_index.insert_file(PathBuf::from("docs/guide.md"), FileIndex::new());

        // Create file index with a link to an existing file
        let mut file_index = FileIndex::new();
        file_index.add_cross_file_link(CrossFileLinkIndex {
            target_path: "guide.md".to_string(),
            fragment: "".to_string(),
            line: 5,
            column: 1,
            origin: LinkOrigin::Body,
        });

        // Run cross-file check from docs/index.md
        let warnings = rule
            .cross_file_check(Path::new("docs/index.md"), &file_index, &workspace_index)
            .unwrap();

        // Should have no warnings - file exists
        assert!(warnings.is_empty());
    }

    #[test]
    fn test_cross_file_check_missing_link() {
        // cross_file_check delegates all validation to check() to avoid duplicates.
        // It always returns empty — the per-file check() path is authoritative.
        use crate::workspace_index::WorkspaceIndex;

        let rule = MD057ExistingRelativeLinks::new();
        let workspace_index = WorkspaceIndex::new();

        let mut file_index = FileIndex::new();
        file_index.add_cross_file_link(CrossFileLinkIndex {
            target_path: "missing.md".to_string(),
            fragment: "".to_string(),
            line: 5,
            column: 1,
            origin: LinkOrigin::Body,
        });

        let warnings = rule
            .cross_file_check(Path::new("docs/index.md"), &file_index, &workspace_index)
            .unwrap();

        // cross_file_check defers to check(); it produces no warnings of its own.
        assert!(
            warnings.is_empty(),
            "cross_file_check must not duplicate check()'s per-file warnings. Got: {warnings:?}"
        );
    }

    #[test]
    fn test_cross_file_check_parent_path() {
        use crate::workspace_index::WorkspaceIndex;

        let rule = MD057ExistingRelativeLinks::new();

        // Create a workspace index with the target file at the root
        let mut workspace_index = WorkspaceIndex::new();
        workspace_index.insert_file(PathBuf::from("readme.md"), FileIndex::new());

        // Create file index with a parent path link
        let mut file_index = FileIndex::new();
        file_index.add_cross_file_link(CrossFileLinkIndex {
            target_path: "../readme.md".to_string(),
            fragment: "".to_string(),
            line: 5,
            column: 1,
            origin: LinkOrigin::Body,
        });

        // Run cross-file check from docs/guide.md
        let warnings = rule
            .cross_file_check(Path::new("docs/guide.md"), &file_index, &workspace_index)
            .unwrap();

        // Should have no warnings - file exists at normalized path
        assert!(warnings.is_empty());
    }

    #[test]
    fn test_cross_file_check_html_link_with_md_source() {
        // Test that .html links are accepted when corresponding .md source exists
        // This supports mdBook and similar doc generators that compile .md to .html
        use crate::workspace_index::WorkspaceIndex;

        let rule = MD057ExistingRelativeLinks::new();

        // Create a workspace index with the .md source file
        let mut workspace_index = WorkspaceIndex::new();
        workspace_index.insert_file(PathBuf::from("docs/guide.md"), FileIndex::new());

        // Create file index with an .html link (from another rule like MD051)
        let mut file_index = FileIndex::new();
        file_index.add_cross_file_link(CrossFileLinkIndex {
            target_path: "guide.html".to_string(),
            fragment: "section".to_string(),
            line: 10,
            column: 5,
            origin: LinkOrigin::Body,
        });

        // Run cross-file check from docs/index.md
        let warnings = rule
            .cross_file_check(Path::new("docs/index.md"), &file_index, &workspace_index)
            .unwrap();

        // Should have no warnings - .md source exists for the .html link
        assert!(
            warnings.is_empty(),
            "Expected no warnings for .html link with .md source, got: {warnings:?}"
        );
    }

    #[test]
    fn test_cross_file_check_html_link_without_source() {
        // cross_file_check delegates all validation to check() to avoid duplicates.
        // Verifying that .html links without a matching .md source are caught is
        // already covered by test_html_link_with_md_source (check() path).
        use crate::workspace_index::WorkspaceIndex;

        let rule = MD057ExistingRelativeLinks::new();
        let workspace_index = WorkspaceIndex::new();

        let mut file_index = FileIndex::new();
        file_index.add_cross_file_link(CrossFileLinkIndex {
            target_path: "missing.html".to_string(),
            fragment: "".to_string(),
            line: 10,
            column: 5,
            origin: LinkOrigin::Body,
        });

        let warnings = rule
            .cross_file_check(Path::new("docs/index.md"), &file_index, &workspace_index)
            .unwrap();

        // cross_file_check defers to check(); it produces no warnings of its own.
        assert!(
            warnings.is_empty(),
            "cross_file_check must not duplicate check()'s per-file warnings. Got: {warnings:?}"
        );
    }

    #[test]
    fn test_normalize_path_function() {
        // Test simple cases
        assert_eq!(
            normalize_relative_path(Path::new("docs/guide.md")),
            PathBuf::from("docs/guide.md")
        );

        // Test current directory removal
        assert_eq!(
            normalize_relative_path(Path::new("./docs/guide.md")),
            PathBuf::from("docs/guide.md")
        );

        // Test parent directory resolution
        assert_eq!(
            normalize_relative_path(Path::new("docs/sub/../guide.md")),
            PathBuf::from("docs/guide.md")
        );

        // Test multiple parent directories
        assert_eq!(
            normalize_relative_path(Path::new("a/b/c/../../d.md")),
            PathBuf::from("a/d.md")
        );
    }

    #[test]
    fn test_html_link_with_md_source() {
        // Links to .html files should pass if corresponding .md source exists
        let temp_dir = tempdir().unwrap();
        let base_path = temp_dir.path();

        // Create guide.md (source file)
        let md_file = base_path.join("guide.md");
        File::create(&md_file).unwrap().write_all(b"# Guide").unwrap();

        let content = r#"
[Read the guide](guide.html)
[Also here](getting-started.html)
"#;

        let rule = MD057ExistingRelativeLinks::new().with_path(base_path);
        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        // guide.html passes (guide.md exists), getting-started.html fails
        assert_eq!(
            result.len(),
            1,
            "Should only warn about missing source. Got: {result:?}"
        );
        assert!(result[0].message.contains("getting-started.html"));
    }

    #[test]
    fn test_htm_link_with_md_source() {
        // .htm extension should also check for markdown source
        let temp_dir = tempdir().unwrap();
        let base_path = temp_dir.path();

        let md_file = base_path.join("page.md");
        File::create(&md_file).unwrap().write_all(b"# Page").unwrap();

        let content = "[Page](page.htm)";

        let rule = MD057ExistingRelativeLinks::new().with_path(base_path);
        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        assert!(
            result.is_empty(),
            "Should not warn when .md source exists for .htm link"
        );
    }

    #[test]
    fn test_html_link_finds_various_markdown_extensions() {
        // Should find .mdx, .markdown, etc. as source files
        let temp_dir = tempdir().unwrap();
        let base_path = temp_dir.path();

        File::create(base_path.join("doc.md")).unwrap();
        File::create(base_path.join("tutorial.mdx")).unwrap();
        File::create(base_path.join("guide.markdown")).unwrap();

        let content = r#"
[Doc](doc.html)
[Tutorial](tutorial.html)
[Guide](guide.html)
"#;

        let rule = MD057ExistingRelativeLinks::new().with_path(base_path);
        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        assert!(
            result.is_empty(),
            "Should find all markdown variants as source files. Got: {result:?}"
        );
    }

    #[test]
    fn test_html_link_in_subdirectory() {
        // Should find markdown source in subdirectories
        let temp_dir = tempdir().unwrap();
        let base_path = temp_dir.path();

        let docs_dir = base_path.join("docs");
        std::fs::create_dir(&docs_dir).unwrap();
        File::create(docs_dir.join("guide.md"))
            .unwrap()
            .write_all(b"# Guide")
            .unwrap();

        let content = "[Guide](docs/guide.html)";

        let rule = MD057ExistingRelativeLinks::new().with_path(base_path);
        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        assert!(result.is_empty(), "Should find markdown source in subdirectory");
    }

    #[test]
    fn test_absolute_path_skipped_in_check() {
        // Test that absolute paths are skipped during link validation
        // This fixes the bug where /pkg/runtime was being flagged
        let temp_dir = tempdir().unwrap();
        let base_path = temp_dir.path();

        let content = r#"
# Test Document

[Go Runtime](/pkg/runtime)
[Go Runtime with Fragment](/pkg/runtime#section)
[API Docs](/api/v1/users)
[Blog Post](/blog/2024/release.html)
[React Hook](/react/hooks/use-state.html)
"#;

        let rule = MD057ExistingRelativeLinks::new().with_path(base_path);
        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        // Should have NO warnings - all absolute paths should be skipped
        assert!(
            result.is_empty(),
            "Absolute paths should be skipped. Got warnings: {result:?}"
        );
    }

    #[test]
    fn test_absolute_path_skipped_in_cross_file_check() {
        // Test that absolute paths are skipped in cross_file_check()
        use crate::workspace_index::WorkspaceIndex;

        let rule = MD057ExistingRelativeLinks::new();

        // Create an empty workspace index (no files exist)
        let workspace_index = WorkspaceIndex::new();

        // Create file index with absolute path links (should be skipped)
        let mut file_index = FileIndex::new();
        file_index.add_cross_file_link(CrossFileLinkIndex {
            target_path: "/pkg/runtime.md".to_string(),
            fragment: "".to_string(),
            line: 5,
            column: 1,
            origin: LinkOrigin::Body,
        });
        file_index.add_cross_file_link(CrossFileLinkIndex {
            target_path: "/api/v1/users.md".to_string(),
            fragment: "section".to_string(),
            line: 10,
            column: 1,
            origin: LinkOrigin::Body,
        });

        // Run cross-file check
        let warnings = rule
            .cross_file_check(Path::new("docs/index.md"), &file_index, &workspace_index)
            .unwrap();

        // Should have NO warnings - absolute paths should be skipped
        assert!(
            warnings.is_empty(),
            "Absolute paths should be skipped in cross_file_check. Got warnings: {warnings:?}"
        );
    }

    #[test]
    fn test_protocol_relative_url_not_skipped() {
        // Test that protocol-relative URLs (//example.com) are NOT skipped as absolute paths
        // They should still be caught by is_external_url() though
        let temp_dir = tempdir().unwrap();
        let base_path = temp_dir.path();

        let content = r#"
# Test Document

[External](//example.com/page)
[Another](//cdn.example.com/asset.js)
"#;

        let rule = MD057ExistingRelativeLinks::new().with_path(base_path);
        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        // Should have NO warnings - protocol-relative URLs are external and should be skipped
        assert!(
            result.is_empty(),
            "Protocol-relative URLs should be skipped. Got warnings: {result:?}"
        );
    }

    #[test]
    fn test_email_addresses_skipped() {
        // Test that email addresses without mailto: are skipped
        // These are clearly not file links (the @ symbol is definitive)
        let temp_dir = tempdir().unwrap();
        let base_path = temp_dir.path();

        let content = r#"
# Test Document

[Contact](user@example.com)
[Steering](steering@kubernetes.io)
[Support](john.doe+filter@company.co.uk)
[User](user_name@sub.domain.com)
"#;

        let rule = MD057ExistingRelativeLinks::new().with_path(base_path);
        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        // Should have NO warnings - email addresses are clearly not file links and should be skipped
        assert!(
            result.is_empty(),
            "Email addresses should be skipped. Got warnings: {result:?}"
        );
    }

    #[test]
    fn test_email_addresses_vs_file_paths() {
        // Test that email addresses (anything with @) are skipped
        // Note: File paths with @ are extremely rare, so we treat anything with @ as an email
        let temp_dir = tempdir().unwrap();
        let base_path = temp_dir.path();

        let content = r#"
# Test Document

[Email](user@example.com)  <!-- Should be skipped (email) -->
[Email2](steering@kubernetes.io)  <!-- Should be skipped (email) -->
[Email3](user@file.md)  <!-- Should be skipped (has @, treated as email) -->
"#;

        let rule = MD057ExistingRelativeLinks::new().with_path(base_path);
        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        // All should be skipped - anything with @ is treated as an email
        assert!(
            result.is_empty(),
            "All email addresses should be skipped. Got: {result:?}"
        );
    }

    #[test]
    fn test_diagnostic_position_accuracy() {
        // Test that diagnostics point to the URL, not the link text
        let temp_dir = tempdir().unwrap();
        let base_path = temp_dir.path();

        // Position markers:     0         1         2         3
        //                       0123456789012345678901234567890123456789
        let content = "prefix [text](missing.md) suffix";
        //             The URL "missing.md" starts at 0-indexed position 14
        //             which is 1-indexed column 15, and ends at 0-indexed 24 (1-indexed column 25)

        let rule = MD057ExistingRelativeLinks::new().with_path(base_path);
        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        assert_eq!(result.len(), 1, "Should have exactly one warning");
        assert_eq!(result[0].line, 1, "Should be on line 1");
        assert_eq!(result[0].column, 15, "Should point to start of URL 'missing.md'");
        assert_eq!(result[0].end_column, 25, "Should point past end of URL 'missing.md'");
    }

    #[test]
    fn test_diagnostic_position_non_ascii_link() {
        // Issue #670: columns are character offsets, not byte offsets. The CJK
        // prefix is multi-byte in UTF-8, so a byte offset over-counts the column.
        let temp_dir = tempdir().unwrap();
        let base_path = temp_dir.path();

        // Character columns: 1:你 2:好 3:你 4:好 5:[ 6:你 7:好 8:] 9:( 10:n ...
        // The URL "not-exist.md" (12 chars) starts at 1-indexed character column 10
        // and ends past character column 21, i.e. end_column 22.
        let content = "你好你好[你好](not-exist.md) bar";

        let rule = MD057ExistingRelativeLinks::new().with_path(base_path);
        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        assert_eq!(result.len(), 1, "Should have exactly one warning");
        assert_eq!(result[0].line, 1, "Should be on line 1");
        assert_eq!(
            result[0].column, 10,
            "Column must be a character offset, not a byte offset"
        );
        assert_eq!(result[0].end_column, 22, "End column must be character-based");
    }

    #[test]
    fn test_diagnostic_position_angle_brackets() {
        // Test position accuracy with angle bracket links
        let temp_dir = tempdir().unwrap();
        let base_path = temp_dir.path();

        // Position markers:     0         1         2
        //                       012345678901234567890
        let content = "[link](<missing.md>)";
        //             The URL "missing.md" starts at 0-indexed position 8 (1-indexed column 9)

        let rule = MD057ExistingRelativeLinks::new().with_path(base_path);
        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        assert_eq!(result.len(), 1, "Should have exactly one warning");
        assert_eq!(result[0].line, 1, "Should be on line 1");
        assert_eq!(result[0].column, 9, "Should point to start of URL in angle brackets");
    }

    #[test]
    fn test_diagnostic_position_multiline() {
        // Test that line numbers are correct for links on different lines
        let temp_dir = tempdir().unwrap();
        let base_path = temp_dir.path();

        let content = r#"# Title
Some text on line 2
[link on line 3](missing1.md)
More text
[link on line 5](missing2.md)"#;

        let rule = MD057ExistingRelativeLinks::new().with_path(base_path);
        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        assert_eq!(result.len(), 2, "Should have two warnings");

        // First warning should be on line 3
        assert_eq!(result[0].line, 3, "First warning should be on line 3");
        assert!(result[0].message.contains("missing1.md"));

        // Second warning should be on line 5
        assert_eq!(result[1].line, 5, "Second warning should be on line 5");
        assert!(result[1].message.contains("missing2.md"));
    }

    #[test]
    fn test_diagnostic_position_with_spaces() {
        // Test position with URLs that have spaces in parentheses
        let temp_dir = tempdir().unwrap();
        let base_path = temp_dir.path();

        let content = "[link]( missing.md )";
        //             0123456789012345678901
        //             0-indexed position 8 is 'm' in 'missing.md' (after space and paren)
        //             which is 1-indexed column 9

        let rule = MD057ExistingRelativeLinks::new().with_path(base_path);
        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        assert_eq!(result.len(), 1, "Should have exactly one warning");
        // The regex captures the URL without leading/trailing spaces
        assert_eq!(result[0].column, 9, "Should point to URL after stripping spaces");
    }

    #[test]
    fn test_diagnostic_position_image() {
        // Test that image diagnostics also have correct positions
        let temp_dir = tempdir().unwrap();
        let base_path = temp_dir.path();

        let content = "![alt text](missing.jpg)";

        let rule = MD057ExistingRelativeLinks::new().with_path(base_path);
        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        assert_eq!(result.len(), 1, "Should have exactly one warning for image");
        assert_eq!(result[0].line, 1);
        // Images use start_col from the parser, which should point to the URL
        assert!(result[0].column > 0, "Should have valid column position");
        assert!(result[0].message.contains("missing.jpg"));
    }

    #[test]
    fn test_diagnostic_position_non_ascii_image() {
        // Issue #670: image columns are character offsets, not byte offsets.
        let temp_dir = tempdir().unwrap();
        let base_path = temp_dir.path();

        // Character columns: 1:你 2:好 3:你 4:好 5:! 6:[ 7:你 8:好 9:] 10:( 11:n ...
        // The image syntax starts at the '!' which is 1-indexed character column 5.
        let content = "你好你好![你好](not-exist.png)";

        let rule = MD057ExistingRelativeLinks::new().with_path(base_path);
        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        assert_eq!(result.len(), 1, "Should have exactly one warning for image");
        assert_eq!(result[0].line, 1, "Should be on line 1");
        assert_eq!(
            result[0].column, 5,
            "Column must be a character offset, not a byte offset"
        );
        assert!(result[0].message.contains("not-exist.png"));
    }

    #[test]
    fn test_diagnostic_position_non_ascii_reference_def() {
        // Issue #670: reference-definition columns are character offsets. A
        // multi-byte label shifts the URL's byte offset away from its character
        // column.
        let temp_dir = tempdir().unwrap();
        let base_path = temp_dir.path();

        // Character columns: 1:[ 2:你 3:好 4:] 5:: 6:space 7:n ...
        // The URL "not-exist.md" (12 chars) starts at 1-indexed character column 7.
        let content = "[你好]: not-exist.md";

        let rule = MD057ExistingRelativeLinks::new().with_path(base_path);
        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        assert_eq!(result.len(), 1, "Should have exactly one warning for reference def");
        assert_eq!(result[0].line, 1, "Should be on line 1");
        assert_eq!(
            result[0].column, 7,
            "Column must be a character offset, not a byte offset"
        );
        assert_eq!(result[0].end_column, 19, "End column must be character-based");
    }

    #[test]
    fn test_wikilinks_skipped() {
        // Wikilinks should not trigger MD057 warnings
        // They use a different linking system (e.g., Obsidian, wiki software)
        let temp_dir = tempdir().unwrap();
        let base_path = temp_dir.path();

        let content = r#"# Test Document

[[Microsoft#Windows OS]]
[[SomePage]]
[[Page With Spaces]]
[[path/to/page#section]]
[[page|Display Text]]

This is a [real missing link](missing.md) that should be flagged.
"#;

        let rule = MD057ExistingRelativeLinks::new().with_path(base_path);
        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        // Should only warn about the regular markdown link, not wikilinks
        assert_eq!(
            result.len(),
            1,
            "Should only warn about missing.md, not wikilinks. Got: {result:?}"
        );
        assert!(
            result[0].message.contains("missing.md"),
            "Warning should be for missing.md, not wikilinks"
        );
    }

    #[test]
    fn test_wiki_embeds_skipped() {
        // A wiki embed names a vault entry, not a path relative to this file,
        // so `![[diagram.png]]` is not a missing relative link even though no
        // such file sits next to the document.
        let temp_dir = tempdir().unwrap();
        let base_path = temp_dir.path();

        let content = r#"# Test Document

![[diagram.png]]
![[subfolder/diagram.png]]
![[diagram.png|300]]
![[Some Note]]

This is a [real missing link](missing.md) that should be flagged.
"#;

        let rule = MD057ExistingRelativeLinks::new().with_path(base_path);
        for flavor in [
            crate::config::MarkdownFlavor::Obsidian,
            crate::config::MarkdownFlavor::Standard,
        ] {
            let ctx = crate::lint_context::LintContext::new(content, flavor, None);
            let result = rule.check(&ctx).unwrap();

            assert_eq!(
                result.len(),
                1,
                "{flavor:?}: should only warn about missing.md, not embeds. Got: {result:?}"
            );
            assert!(result[0].message.contains("missing.md"));
        }
    }

    #[test]
    fn test_wikilinks_not_added_to_index() {
        // Wikilinks should not be added to the cross-file link index
        let temp_dir = tempdir().unwrap();
        let base_path = temp_dir.path();

        let content = r#"# Test Document

[[Microsoft#Windows OS]]
[[SomePage#section]]
[Regular Link](other.md)
"#;

        let rule = MD057ExistingRelativeLinks::new().with_path(base_path);
        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);

        let mut file_index = FileIndex::new();
        rule.contribute_to_index(&ctx, &mut file_index);

        // Should only have the regular markdown link (if it's a markdown file)
        // Wikilinks should not be added
        let cross_file_links = &file_index.cross_file_links;
        assert_eq!(
            cross_file_links.len(),
            1,
            "Only regular markdown links should be indexed, not wikilinks. Got: {cross_file_links:?}"
        );
        assert_eq!(file_index.cross_file_links[0].target_path, "other.md");
    }

    #[test]
    fn test_reference_definition_missing_file() {
        // Reference definitions [ref]: ./path.md should be checked
        let temp_dir = tempdir().unwrap();
        let base_path = temp_dir.path();

        let content = r#"# Test Document

[test]: ./missing.md
[example]: ./nonexistent.html

Use [test] and [example] here.
"#;

        let rule = MD057ExistingRelativeLinks::new().with_path(base_path);
        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        // Should have warnings for both reference definitions
        assert_eq!(
            result.len(),
            2,
            "Should have warnings for missing reference definition targets. Got: {result:?}"
        );
        assert!(
            result.iter().any(|w| w.message.contains("missing.md")),
            "Should warn about missing.md"
        );
        assert!(
            result.iter().any(|w| w.message.contains("nonexistent.html")),
            "Should warn about nonexistent.html"
        );
    }

    #[test]
    fn test_reference_definition_existing_file() {
        // Reference definitions to existing files should NOT trigger warnings
        let temp_dir = tempdir().unwrap();
        let base_path = temp_dir.path();

        // Create an existing file
        let exists_path = base_path.join("exists.md");
        File::create(&exists_path)
            .unwrap()
            .write_all(b"# Existing file")
            .unwrap();

        let content = r#"# Test Document

[test]: ./exists.md

Use [test] here.
"#;

        let rule = MD057ExistingRelativeLinks::new().with_path(base_path);
        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        // Should have NO warnings since the file exists
        assert!(
            result.is_empty(),
            "Should not warn about existing file. Got: {result:?}"
        );
    }

    #[test]
    fn test_reference_definition_external_url_skipped() {
        // Reference definitions with external URLs should be skipped
        let temp_dir = tempdir().unwrap();
        let base_path = temp_dir.path();

        let content = r#"# Test Document

[google]: https://google.com
[example]: http://example.org
[mail]: mailto:test@example.com
[ftp]: ftp://files.example.com
[local]: ./missing.md

Use [google], [example], [mail], [ftp], [local] here.
"#;

        let rule = MD057ExistingRelativeLinks::new().with_path(base_path);
        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        // Should only warn about the local missing file, not external URLs
        assert_eq!(
            result.len(),
            1,
            "Should only warn about local missing file. Got: {result:?}"
        );
        assert!(
            result[0].message.contains("missing.md"),
            "Warning should be for missing.md"
        );
    }

    #[test]
    fn test_reference_definition_fragment_only_skipped() {
        // Reference definitions with fragment-only URLs should be skipped
        let temp_dir = tempdir().unwrap();
        let base_path = temp_dir.path();

        let content = r#"# Test Document

[section]: #my-section

Use [section] here.
"#;

        let rule = MD057ExistingRelativeLinks::new().with_path(base_path);
        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        // Should have NO warnings for fragment-only links
        assert!(
            result.is_empty(),
            "Should not warn about fragment-only reference. Got: {result:?}"
        );
    }

    #[test]
    fn test_reference_definition_column_position() {
        // Test that column position points to the URL in the reference definition
        let temp_dir = tempdir().unwrap();
        let base_path = temp_dir.path();

        // Position markers:     0         1         2
        //                       0123456789012345678901
        let content = "[ref]: ./missing.md";
        //             The URL "./missing.md" starts at 0-indexed position 7
        //             which is 1-indexed column 8

        let rule = MD057ExistingRelativeLinks::new().with_path(base_path);
        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        assert_eq!(result.len(), 1, "Should have exactly one warning");
        assert_eq!(result[0].line, 1, "Should be on line 1");
        assert_eq!(result[0].column, 8, "Should point to start of URL './missing.md'");
    }

    #[test]
    fn test_reference_definition_html_with_md_source() {
        // Reference definitions to .html files should pass if corresponding .md source exists
        let temp_dir = tempdir().unwrap();
        let base_path = temp_dir.path();

        // Create guide.md (source file)
        let md_file = base_path.join("guide.md");
        File::create(&md_file).unwrap().write_all(b"# Guide").unwrap();

        let content = r#"# Test Document

[guide]: ./guide.html
[missing]: ./missing.html

Use [guide] and [missing] here.
"#;

        let rule = MD057ExistingRelativeLinks::new().with_path(base_path);
        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        // guide.html passes (guide.md exists), missing.html fails
        assert_eq!(
            result.len(),
            1,
            "Should only warn about missing source. Got: {result:?}"
        );
        assert!(result[0].message.contains("missing.html"));
    }

    #[test]
    fn test_reference_definition_url_encoded() {
        // Reference definitions with URL-encoded paths should be decoded before checking
        let temp_dir = tempdir().unwrap();
        let base_path = temp_dir.path();

        // Create a file with spaces in the name
        let file_with_spaces = base_path.join("file with spaces.md");
        File::create(&file_with_spaces).unwrap().write_all(b"# Spaces").unwrap();

        let content = r#"# Test Document

[spaces]: ./file%20with%20spaces.md
[missing]: ./missing%20file.md

Use [spaces] and [missing] here.
"#;

        let rule = MD057ExistingRelativeLinks::new().with_path(base_path);
        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        // Should only warn about the missing file
        assert_eq!(
            result.len(),
            1,
            "Should only warn about missing URL-encoded file. Got: {result:?}"
        );
        assert!(result[0].message.contains("missing%20file.md"));
    }

    #[test]
    fn test_definition_shaped_paragraph_continuation_is_not_checked() {
        let temp_dir = tempdir().unwrap();
        let rule = MD057ExistingRelativeLinks::new().with_path(temp_dir.path());
        for content in [
            "Some text\n[r]: missing.md\n",
            "- item\n  [r]: missing.md\n",
            "> quoted\n> [r]: missing.md\n",
            "Term\n: definition\n[r]: missing.md\n",
        ] {
            let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
            let result = rule.check(&ctx).unwrap();
            assert!(result.is_empty(), "{content:?} is text, not a definition: {result:?}");
        }
        // The control: the same line after a blank line is a definition.
        let content = "Some text\n\n[r]: missing.md\n";
        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        assert_eq!(rule.check(&ctx).unwrap().len(), 1);
    }

    #[test]
    fn test_inline_and_reference_both_checked() {
        // Both inline links and reference definitions should be checked
        let temp_dir = tempdir().unwrap();
        let base_path = temp_dir.path();

        let content = r#"# Test Document

[inline link](./inline-missing.md)

[ref]: ./ref-missing.md

Use [ref] here.
"#;

        let rule = MD057ExistingRelativeLinks::new().with_path(base_path);
        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        // Should warn about both the inline link and the reference definition
        assert_eq!(
            result.len(),
            2,
            "Should warn about both inline and reference links. Got: {result:?}"
        );
        assert!(
            result.iter().any(|w| w.message.contains("inline-missing.md")),
            "Should warn about inline-missing.md"
        );
        assert!(
            result.iter().any(|w| w.message.contains("ref-missing.md")),
            "Should warn about ref-missing.md"
        );
    }

    #[test]
    fn test_only_parsed_reference_definitions_are_checked() {
        let temp_dir = tempdir().unwrap();
        let rule = MD057ExistingRelativeLinks::new().with_path(temp_dir.path());
        // (text, line of the definition the parser reads, if any)
        let cases: &[(&str, Option<usize>)] = &[
            ("[r]: missing.md\n", Some(1)),
            ("- [r]: missing.md\n", Some(1)),
            ("> [r]:\n> missing.md\n", Some(2)),
            // A definition cannot interrupt a paragraph.
            ("para\n[r]: missing.md\n", None),
            ("- item\n  [r]: missing.md\n", None),
            // Indented four columns, it is code.
            ("    [r]: missing.md\n", None),
            // Trailing text that is not a title makes it a paragraph.
            ("[r]: missing.md junk\n", None),
        ];
        for &(content, line) in cases {
            let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
            let lines: Vec<_> = rule.check(&ctx).unwrap().iter().map(|w| w.line).collect();
            assert_eq!(lines, line.into_iter().collect::<Vec<_>>(), "{content:?}");
        }
    }

    #[test]
    fn test_footnote_definitions_not_flagged() {
        // Regression test for issue #286: footnote definitions should not be
        // treated as reference definitions and flagged as broken links
        let rule = MD057ExistingRelativeLinks::default();

        let content = r#"# Title

A footnote[^1].

[^1]: [link](https://www.google.com).
"#;

        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        assert!(
            result.is_empty(),
            "Footnote definitions should not trigger MD057 warnings. Got: {result:?}"
        );
    }

    #[test]
    fn test_footnote_with_relative_link_inside() {
        // Footnotes containing relative links should not be checked
        // (the footnote content is not a URL, it's content that may contain links)
        let rule = MD057ExistingRelativeLinks::default();

        let content = r#"# Title

See the footnote[^1].

[^1]: Check out [this file](./existing.md) for more info.
[^2]: Also see [missing](./does-not-exist.md).
"#;

        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        // The inline links INSIDE footnotes should be checked (./existing.md, ./does-not-exist.md)
        // but the footnote definition itself should not be treated as a reference definition
        // Note: This test verifies that [^1]: and [^2]: are not parsed as ref defs with
        // URLs like "[this file](./existing.md)" or "[missing](./does-not-exist.md)"
        for warning in &result {
            assert!(
                !warning.message.contains("[this file]"),
                "Footnote content should not be treated as URL: {warning:?}"
            );
            assert!(
                !warning.message.contains("[missing]"),
                "Footnote content should not be treated as URL: {warning:?}"
            );
        }
    }

    #[test]
    fn test_mixed_footnotes_and_reference_definitions() {
        // Ensure regular reference definitions are still checked while footnotes are skipped
        let temp_dir = tempdir().unwrap();
        let base_path = temp_dir.path();

        let rule = MD057ExistingRelativeLinks::new().with_path(base_path);

        let content = r#"# Title

A footnote[^1] and a [ref link][myref].

[^1]: This is a footnote with [link](https://example.com).

[myref]: ./missing-file.md "This should be checked"
"#;

        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        // Should only warn about the regular reference definition, not the footnote
        assert_eq!(
            result.len(),
            1,
            "Should only warn about the regular reference definition. Got: {result:?}"
        );
        assert!(
            result[0].message.contains("missing-file.md"),
            "Should warn about missing-file.md in reference definition"
        );
    }

    #[test]
    fn test_absolute_links_ignore_by_default() {
        // By default, absolute links are ignored (not validated)
        let temp_dir = tempdir().unwrap();
        let base_path = temp_dir.path();

        let rule = MD057ExistingRelativeLinks::new().with_path(base_path);

        let content = r#"# Links

[API docs](/api/v1/users)
[Blog post](/blog/2024/release.html)
![Logo](/assets/logo.png)

[ref]: /docs/reference.md
"#;

        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        // No warnings - absolute links are ignored by default
        assert!(
            result.is_empty(),
            "Absolute links should be ignored by default. Got: {result:?}"
        );
    }

    #[test]
    fn test_absolute_links_warn_config() {
        // When configured to warn, absolute links should generate warnings
        let temp_dir = tempdir().unwrap();
        let base_path = temp_dir.path();

        let config = MD057Config {
            absolute_links: AbsoluteLinksOption::Warn,
            ..Default::default()
        };
        let rule = MD057ExistingRelativeLinks::from_config_struct(config).with_path(base_path);

        let content = r#"# Links

[API docs](/api/v1/users)
[Blog post](/blog/2024/release.html)
"#;

        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        // Should have 2 warnings for the 2 absolute links
        assert_eq!(
            result.len(),
            2,
            "Should warn about both absolute links. Got: {result:?}"
        );
        assert!(
            result[0].message.contains("cannot be validated locally"),
            "Warning should explain why: {}",
            result[0].message
        );
        assert!(
            result[0].message.contains("/api/v1/users"),
            "Warning should include the link path"
        );
    }

    #[test]
    fn test_absolute_links_warn_images() {
        // Images with absolute paths should also warn when configured
        let temp_dir = tempdir().unwrap();
        let base_path = temp_dir.path();

        let config = MD057Config {
            absolute_links: AbsoluteLinksOption::Warn,
            ..Default::default()
        };
        let rule = MD057ExistingRelativeLinks::from_config_struct(config).with_path(base_path);

        let content = r#"# Images

![Logo](/assets/logo.png)
"#;

        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        assert_eq!(
            result.len(),
            1,
            "Should warn about absolute image path. Got: {result:?}"
        );
        assert!(
            result[0].message.contains("/assets/logo.png"),
            "Warning should include the image path"
        );
    }

    #[test]
    fn test_absolute_links_warn_reference_definitions() {
        // Reference definitions with absolute paths should also warn when configured
        let temp_dir = tempdir().unwrap();
        let base_path = temp_dir.path();

        let config = MD057Config {
            absolute_links: AbsoluteLinksOption::Warn,
            ..Default::default()
        };
        let rule = MD057ExistingRelativeLinks::from_config_struct(config).with_path(base_path);

        let content = r#"# Reference

See the [docs][ref].

[ref]: /docs/reference.md
"#;

        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        assert_eq!(
            result.len(),
            1,
            "Should warn about absolute reference definition. Got: {result:?}"
        );
        assert!(
            result[0].message.contains("/docs/reference.md"),
            "Warning should include the reference path"
        );
    }

    #[test]
    fn test_search_paths_inline_link() {
        let temp_dir = tempdir().unwrap();
        let base_path = temp_dir.path();

        // Create an "assets" directory with an image
        let assets_dir = base_path.join("assets");
        std::fs::create_dir_all(&assets_dir).unwrap();
        std::fs::write(assets_dir.join("photo.png"), "fake image").unwrap();

        let config = MD057Config {
            search_paths: vec![assets_dir.to_string_lossy().into_owned()],
            ..Default::default()
        };
        let rule = MD057ExistingRelativeLinks::from_config_struct(config).with_path(base_path);

        let content = "# Test\n\n[Photo](photo.png)\n";
        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        assert!(
            result.is_empty(),
            "Should find photo.png via search-paths. Got: {result:?}"
        );
    }

    #[test]
    fn test_search_paths_image() {
        let temp_dir = tempdir().unwrap();
        let base_path = temp_dir.path();

        let assets_dir = base_path.join("attachments");
        std::fs::create_dir_all(&assets_dir).unwrap();
        std::fs::write(assets_dir.join("diagram.svg"), "<svg/>").unwrap();

        let config = MD057Config {
            search_paths: vec![assets_dir.to_string_lossy().into_owned()],
            ..Default::default()
        };
        let rule = MD057ExistingRelativeLinks::from_config_struct(config).with_path(base_path);

        let content = "# Test\n\n![Diagram](diagram.svg)\n";
        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        assert!(
            result.is_empty(),
            "Should find diagram.svg via search-paths. Got: {result:?}"
        );
    }

    #[test]
    fn test_search_paths_reference_definition() {
        let temp_dir = tempdir().unwrap();
        let base_path = temp_dir.path();

        let assets_dir = base_path.join("images");
        std::fs::create_dir_all(&assets_dir).unwrap();
        std::fs::write(assets_dir.join("logo.png"), "fake").unwrap();

        let config = MD057Config {
            search_paths: vec![assets_dir.to_string_lossy().into_owned()],
            ..Default::default()
        };
        let rule = MD057ExistingRelativeLinks::from_config_struct(config).with_path(base_path);

        let content = "# Test\n\nSee [logo][ref].\n\n[ref]: logo.png\n";
        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        assert!(
            result.is_empty(),
            "Should find logo.png via search-paths in reference definition. Got: {result:?}"
        );
    }

    #[test]
    fn test_search_paths_still_warns_when_truly_missing() {
        let temp_dir = tempdir().unwrap();
        let base_path = temp_dir.path();

        let assets_dir = base_path.join("assets");
        std::fs::create_dir_all(&assets_dir).unwrap();

        let config = MD057Config {
            search_paths: vec![assets_dir.to_string_lossy().into_owned()],
            ..Default::default()
        };
        let rule = MD057ExistingRelativeLinks::from_config_struct(config).with_path(base_path);

        let content = "# Test\n\n![Missing](nonexistent.png)\n";
        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        assert_eq!(
            result.len(),
            1,
            "Should still warn when file doesn't exist in any search path. Got: {result:?}"
        );
    }

    #[test]
    fn test_search_paths_nonexistent_directory() {
        let temp_dir = tempdir().unwrap();
        let base_path = temp_dir.path();

        let config = MD057Config {
            search_paths: vec!["/nonexistent/path/that/does/not/exist".to_string()],
            ..Default::default()
        };
        let rule = MD057ExistingRelativeLinks::from_config_struct(config).with_path(base_path);

        let content = "# Test\n\n![Missing](photo.png)\n";
        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        assert_eq!(
            result.len(),
            1,
            "Nonexistent search path should not cause errors, just not find the file. Got: {result:?}"
        );
    }

    #[test]
    fn test_obsidian_attachment_folder_named() {
        let temp_dir = tempdir().unwrap();
        let vault = temp_dir.path().join("vault");
        std::fs::create_dir_all(vault.join(".obsidian")).unwrap();
        std::fs::create_dir_all(vault.join("Attachments")).unwrap();
        std::fs::create_dir_all(vault.join("notes")).unwrap();

        std::fs::write(
            vault.join(".obsidian/app.json"),
            r#"{"attachmentFolderPath": "Attachments"}"#,
        )
        .unwrap();
        std::fs::write(vault.join("Attachments/photo.png"), "fake").unwrap();

        let notes_dir = vault.join("notes");
        let source_file = notes_dir.join("test.md");
        std::fs::write(&source_file, "# Test\n\n![Photo](photo.png)\n").unwrap();

        let rule = MD057ExistingRelativeLinks::from_config_struct(MD057Config::default()).with_path(&notes_dir);

        let content = "# Test\n\n![Photo](photo.png)\n";
        let ctx =
            crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Obsidian, Some(source_file));
        let result = rule.check(&ctx).unwrap();

        assert!(
            result.is_empty(),
            "Obsidian attachment folder should resolve photo.png. Got: {result:?}"
        );
    }

    #[test]
    fn test_obsidian_attachment_same_folder_as_file() {
        let temp_dir = tempdir().unwrap();
        let vault = temp_dir.path().join("vault-rf");
        std::fs::create_dir_all(vault.join(".obsidian")).unwrap();
        std::fs::create_dir_all(vault.join("notes")).unwrap();

        std::fs::write(vault.join(".obsidian/app.json"), r#"{"attachmentFolderPath": "./"}"#).unwrap();

        // Image in the same directory as the file — default behavior, no extra search needed
        let notes_dir = vault.join("notes");
        let source_file = notes_dir.join("test.md");
        std::fs::write(&source_file, "placeholder").unwrap();
        std::fs::write(notes_dir.join("photo.png"), "fake").unwrap();

        let rule = MD057ExistingRelativeLinks::from_config_struct(MD057Config::default()).with_path(&notes_dir);

        let content = "# Test\n\n![Photo](photo.png)\n";
        let ctx =
            crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Obsidian, Some(source_file));
        let result = rule.check(&ctx).unwrap();

        assert!(
            result.is_empty(),
            "'./' attachment mode resolves to same folder — should work by default. Got: {result:?}"
        );
    }

    #[test]
    fn test_obsidian_not_triggered_without_obsidian_flavor() {
        let temp_dir = tempdir().unwrap();
        let vault = temp_dir.path().join("vault-nf");
        std::fs::create_dir_all(vault.join(".obsidian")).unwrap();
        std::fs::create_dir_all(vault.join("Attachments")).unwrap();
        std::fs::create_dir_all(vault.join("notes")).unwrap();

        std::fs::write(
            vault.join(".obsidian/app.json"),
            r#"{"attachmentFolderPath": "Attachments"}"#,
        )
        .unwrap();
        std::fs::write(vault.join("Attachments/photo.png"), "fake").unwrap();

        let notes_dir = vault.join("notes");
        let source_file = notes_dir.join("test.md");
        std::fs::write(&source_file, "placeholder").unwrap();

        let rule = MD057ExistingRelativeLinks::from_config_struct(MD057Config::default()).with_path(&notes_dir);

        let content = "# Test\n\n![Photo](photo.png)\n";
        // Standard flavor — NOT Obsidian
        let ctx =
            crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, Some(source_file));
        let result = rule.check(&ctx).unwrap();

        assert_eq!(
            result.len(),
            1,
            "Without Obsidian flavor, attachment folder should not be auto-detected. Got: {result:?}"
        );
    }

    #[test]
    fn test_search_paths_combined_with_obsidian() {
        let temp_dir = tempdir().unwrap();
        let vault = temp_dir.path().join("vault-combo");
        std::fs::create_dir_all(vault.join(".obsidian")).unwrap();
        std::fs::create_dir_all(vault.join("Attachments")).unwrap();
        std::fs::create_dir_all(vault.join("extra-assets")).unwrap();
        std::fs::create_dir_all(vault.join("notes")).unwrap();

        std::fs::write(
            vault.join(".obsidian/app.json"),
            r#"{"attachmentFolderPath": "Attachments"}"#,
        )
        .unwrap();
        std::fs::write(vault.join("Attachments/photo.png"), "fake").unwrap();
        std::fs::write(vault.join("extra-assets/diagram.svg"), "fake").unwrap();

        let notes_dir = vault.join("notes");
        let source_file = notes_dir.join("test.md");
        std::fs::write(&source_file, "placeholder").unwrap();

        let extra_assets_dir = vault.join("extra-assets");
        let config = MD057Config {
            search_paths: vec![extra_assets_dir.to_string_lossy().into_owned()],
            ..Default::default()
        };
        let rule = MD057ExistingRelativeLinks::from_config_struct(config).with_path(&notes_dir);

        // Both links should resolve: photo.png via Obsidian, diagram.svg via search-paths
        let content = "# Test\n\n![Photo](photo.png)\n\n![Diagram](diagram.svg)\n";
        let ctx =
            crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Obsidian, Some(source_file));
        let result = rule.check(&ctx).unwrap();

        assert!(
            result.is_empty(),
            "Both Obsidian attachment and search-paths should resolve. Got: {result:?}"
        );
    }

    #[test]
    fn test_obsidian_attachment_subfolder_under_file() {
        let temp_dir = tempdir().unwrap();
        let vault = temp_dir.path().join("vault-sub");
        std::fs::create_dir_all(vault.join(".obsidian")).unwrap();
        std::fs::create_dir_all(vault.join("notes/assets")).unwrap();

        std::fs::write(
            vault.join(".obsidian/app.json"),
            r#"{"attachmentFolderPath": "./assets"}"#,
        )
        .unwrap();
        std::fs::write(vault.join("notes/assets/photo.png"), "fake").unwrap();

        let notes_dir = vault.join("notes");
        let source_file = notes_dir.join("test.md");
        std::fs::write(&source_file, "placeholder").unwrap();

        let rule = MD057ExistingRelativeLinks::from_config_struct(MD057Config::default()).with_path(&notes_dir);

        let content = "# Test\n\n![Photo](photo.png)\n";
        let ctx =
            crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Obsidian, Some(source_file));
        let result = rule.check(&ctx).unwrap();

        assert!(
            result.is_empty(),
            "Obsidian './assets' mode should find photo.png in <file-dir>/assets/. Got: {result:?}"
        );
    }

    #[test]
    fn test_obsidian_attachment_vault_root() {
        let temp_dir = tempdir().unwrap();
        let vault = temp_dir.path().join("vault-root");
        std::fs::create_dir_all(vault.join(".obsidian")).unwrap();
        std::fs::create_dir_all(vault.join("notes")).unwrap();

        // Empty string = vault root
        std::fs::write(vault.join(".obsidian/app.json"), r#"{"attachmentFolderPath": ""}"#).unwrap();
        std::fs::write(vault.join("photo.png"), "fake").unwrap();

        let notes_dir = vault.join("notes");
        let source_file = notes_dir.join("test.md");
        std::fs::write(&source_file, "placeholder").unwrap();

        let rule = MD057ExistingRelativeLinks::from_config_struct(MD057Config::default()).with_path(&notes_dir);

        let content = "# Test\n\n![Photo](photo.png)\n";
        let ctx =
            crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Obsidian, Some(source_file));
        let result = rule.check(&ctx).unwrap();

        assert!(
            result.is_empty(),
            "Obsidian vault-root mode should find photo.png at vault root. Got: {result:?}"
        );
    }

    #[test]
    fn test_search_paths_multiple_directories() {
        let temp_dir = tempdir().unwrap();
        let base_path = temp_dir.path();

        let dir_a = base_path.join("dir-a");
        let dir_b = base_path.join("dir-b");
        std::fs::create_dir_all(&dir_a).unwrap();
        std::fs::create_dir_all(&dir_b).unwrap();
        std::fs::write(dir_a.join("alpha.png"), "fake").unwrap();
        std::fs::write(dir_b.join("beta.png"), "fake").unwrap();

        let config = MD057Config {
            search_paths: vec![
                dir_a.to_string_lossy().into_owned(),
                dir_b.to_string_lossy().into_owned(),
            ],
            ..Default::default()
        };
        let rule = MD057ExistingRelativeLinks::from_config_struct(config).with_path(base_path);

        let content = "# Test\n\n![A](alpha.png)\n\n![B](beta.png)\n";
        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        assert!(
            result.is_empty(),
            "Should find files across multiple search paths. Got: {result:?}"
        );
    }

    /// MD057 validates every link target in `check()`, so its `cross_file_check`
    /// deliberately reports nothing: emitting there too would double every broken
    /// link warning.
    ///
    /// The target here does not exist anywhere the rule would look, so a
    /// `cross_file_check` that started resolving paths would report it and fail
    /// this test. The paired `check()` call is the positive control proving the
    /// link really is broken, which is what keeps the empty result meaningful.
    #[test]
    fn test_cross_file_check_reports_nothing_even_for_a_broken_link() {
        use crate::workspace_index::{CrossFileLinkIndex, FileIndex, LinkOrigin, WorkspaceIndex};

        let temp_dir = tempdir().unwrap();
        let base_path = temp_dir.path();

        let file_path = base_path.join("README.md");
        let content = "# Readme\n\n[Guide](missing-guide.md)\n";
        std::fs::write(&file_path, content).unwrap();

        let rule = MD057ExistingRelativeLinks::from_config_struct(MD057Config::default()).with_path(base_path);

        let ctx = crate::lint_context::LintContext::new(
            content,
            crate::config::MarkdownFlavor::Standard,
            Some(file_path.clone()),
        );
        let per_file = rule.check(&ctx).unwrap();
        assert_eq!(
            per_file.len(),
            1,
            "control: check() is the pass that reports the broken link. Got: {per_file:?}"
        );

        let mut file_index = FileIndex::default();
        file_index.cross_file_links.push(CrossFileLinkIndex {
            target_path: "missing-guide.md".to_string(),
            fragment: String::new(),
            line: 3,
            column: 1,
            origin: LinkOrigin::Body,
        });

        let result = rule
            .cross_file_check(&file_path, &file_index, &WorkspaceIndex::new())
            .unwrap();

        assert!(
            result.is_empty(),
            "cross_file_check must stay silent so the link is reported once, not twice. Got: {result:?}"
        );
    }

    #[test]
    fn test_check_clears_stale_cache() {
        // Verify that check() resets the file existence cache so stale entries from
        // a previous lint cycle do not suppress valid warnings.
        let temp_dir = tempdir().unwrap();
        let base_path = temp_dir.path();

        let rule = MD057ExistingRelativeLinks::new().with_path(base_path);

        // Seed the cache with a stale "exists" entry for a file that is NOT on disk.
        let phantom_path = base_path.join("phantom.md");
        FILE_EXISTENCE_CACHE.with_borrow_mut(|cache| cache.insert(phantom_path.clone(), true));

        let content = "[phantom](phantom.md)\n";
        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let warnings = rule.check(&ctx).unwrap();

        // check() must reset the cache; stale "exists=true" must not suppress the warning.
        assert_eq!(
            warnings.len(),
            1,
            "check() should report missing file after clearing stale cache. Got: {warnings:?}"
        );
        assert!(warnings[0].message.contains("phantom.md"));
    }

    #[test]
    fn test_check_does_not_carry_over_cache_between_runs() {
        // Two consecutive check() calls should each start with a fresh cache.
        let temp_dir = tempdir().unwrap();
        let base_path = temp_dir.path();

        let rule = MD057ExistingRelativeLinks::new().with_path(base_path);

        let content = "[missing](nonexistent.md)\n";
        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);

        // First run: file doesn't exist — warning expected.
        let warnings_1 = rule.check(&ctx).unwrap();
        assert_eq!(warnings_1.len(), 1, "First run should detect missing file");

        // Inject a stale "exists = true" entry for the resolved path.
        let nonexistent_path = base_path.join("nonexistent.md");
        FILE_EXISTENCE_CACHE.with_borrow_mut(|cache| cache.insert(nonexistent_path.clone(), true));

        // Second run: cache says file exists, but check() should reset it first.
        let warnings_2 = rule.check(&ctx).unwrap();
        assert_eq!(
            warnings_2.len(),
            1,
            "Second check() run should still detect missing file after cache reset. Got: {warnings_2:?}"
        );
    }

    /// Checks `content` as the file `name` in `dir` and counts the anchors the
    /// check worked out.
    fn anchor_resolutions_for(dir: &Path, name: &str, content: &str, config: MD057Config) -> (Vec<LintWarning>, usize) {
        let before = ANCHOR_RESOLUTIONS.with(std::cell::Cell::get);
        let warnings = self_referential_links_tests::check_as_file(dir, name, content, config);
        (warnings, ANCHOR_RESOLUTIONS.with(std::cell::Cell::get) - before)
    }

    #[test]
    fn a_document_without_relative_destinations_never_resolves_its_anchor() {
        let temp_dir = tempdir().unwrap();
        let content = "[web](https://example.com/a.md) [top](#top) [abs](/docs/a.md)\n\
                       ![img](https://example.com/i.png) ![abs](/i.png)\n\n\
                       [ref]: https://example.com/r.md\n[aref]: /r.md\n";
        let (warnings, resolutions) =
            anchor_resolutions_for(temp_dir.path(), "doc.md", content, MD057Config::default());
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(resolutions, 0, "no destination here reads the document's directory");
    }

    #[test]
    fn a_document_resolves_its_anchor_once_for_every_relative_destination() {
        let temp_dir = tempdir().unwrap();
        std::fs::write(temp_dir.path().join("there.md"), "# There\n").unwrap();
        let content = "[a](there.md) [b](missing.md) ![c](missing.png)\n\n[d]: there.md\n";
        let (warnings, resolutions) =
            anchor_resolutions_for(temp_dir.path(), "doc.md", content, MD057Config::default());
        assert_eq!(warnings.len(), 2, "{warnings:?}");
        assert_eq!(resolutions, 1);
    }

    #[test]
    fn an_absolute_link_resolved_from_the_docs_dir_resolves_the_anchor() {
        let temp_dir = tempdir().unwrap();
        std::fs::write(temp_dir.path().join("mkdocs.yml"), "site_name: x\n").unwrap();
        std::fs::create_dir(temp_dir.path().join("docs")).unwrap();
        let config = MD057Config {
            absolute_links: AbsoluteLinksOption::RelativeToDocs,
            ..Default::default()
        };
        let (warnings, resolutions) =
            anchor_resolutions_for(&temp_dir.path().join("docs"), "doc.md", "[abs](/missing.md)\n", config);
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert!(warnings[0].message.contains("does not exist"), "{warnings:?}");
        assert_eq!(resolutions, 1);
    }

    /// Fingerprints `content` as the file `doc.md` in `dir`, counting the anchors
    /// the fingerprint worked out.
    #[cfg(feature = "blake3")]
    fn fingerprint_anchor_resolutions(dir: &Path, content: &str) -> (String, usize) {
        let source_file = dir.join("doc.md");
        std::fs::write(&source_file, content).unwrap();
        let rule = MD057ExistingRelativeLinks::default();
        let ctx = crate::lint_context::LintContext::new(
            content,
            crate::config::MarkdownFlavor::Standard,
            Some(source_file.clone()),
        );
        let mut file_index = FileIndex::new();
        rule.contribute_to_index(&ctx, &mut file_index);
        // Each CLI run is a fresh process, so no existence answer carries over.
        reset_file_existence_cache();
        let before = ANCHOR_RESOLUTIONS.with(std::cell::Cell::get);
        let fingerprint =
            rule.link_target_fingerprint(&source_file, crate::config::MarkdownFlavor::Standard, &file_index);
        (fingerprint, ANCHOR_RESOLUTIONS.with(std::cell::Cell::get) - before)
    }

    #[cfg(feature = "blake3")]
    #[test]
    fn a_fingerprint_over_absolute_destinations_never_resolves_the_anchor() {
        let temp_dir = tempdir().unwrap();
        let (_, resolutions) =
            fingerprint_anchor_resolutions(temp_dir.path(), "[a](/docs/a.md) ![b](/i.png)\n\n[c]: /r.md\n");
        assert_eq!(resolutions, 0, "no destination here reads the document's directory");
    }

    #[cfg(feature = "blake3")]
    #[test]
    fn a_fingerprint_over_relative_destinations_resolves_the_anchor_once_and_tracks_them() {
        let temp_dir = tempdir().unwrap();
        let content = "[a](there.md) [b](missing.md)\n\n[c]: there.md\n";
        let (missing, resolutions) = fingerprint_anchor_resolutions(temp_dir.path(), content);
        assert_eq!(resolutions, 1);
        std::fs::write(temp_dir.path().join("there.md"), "# There\n").unwrap();
        let (present, _) = fingerprint_anchor_resolutions(temp_dir.path(), content);
        assert_ne!(missing, present, "creating a link target must change the fingerprint");
    }

    #[cfg(feature = "blake3")]
    #[test]
    fn the_rule_trait_gives_the_md057_dependency_fingerprint_unchanged() {
        use crate::rule::CacheDependency;

        let temp_dir = tempdir().unwrap();
        let source_file = temp_dir.path().join("doc.md");
        let content = "[a](there.md) [b](missing.md)\n";
        std::fs::write(&source_file, content).unwrap();
        std::fs::write(temp_dir.path().join("there.md"), "# There\n").unwrap();
        let rule = MD057ExistingRelativeLinks::default();
        let ctx = crate::lint_context::LintContext::new(
            content,
            crate::config::MarkdownFlavor::Standard,
            Some(source_file.clone()),
        );
        let mut file_index = FileIndex::new();
        rule.contribute_to_index(&ctx, &mut file_index);
        let flavor = crate::config::MarkdownFlavor::Standard;
        let link_target_fingerprint = rule.link_target_fingerprint(&source_file, flavor, &file_index);

        assert_eq!(
            rule.cache_dependency_fingerprint(&source_file, flavor, Some(&file_index)),
            CacheDependency::Fingerprint(link_target_fingerprint)
        );
        assert_eq!(
            rule.cache_dependency_fingerprint(&source_file, flavor, None),
            CacheDependency::Unavailable,
            "without the content-matched index entry the dependencies cannot be observed"
        );
    }

    #[test]
    fn a_rule_without_file_dependencies_needs_no_dependency_fingerprint() {
        let rule = crate::rules::MD001HeadingIncrement::default();

        assert_eq!(
            rule.cache_dependency_fingerprint(Path::new("doc.md"), crate::config::MarkdownFlavor::Standard, None),
            crate::rule::CacheDependency::NotRequired
        );
    }

    // --- Bug #631: duplicate warnings for broken relative links ---

    /// Regression test: a single broken relative link must produce exactly one
    /// warning across both check() and cross_file_check(). Previously, each
    /// code path emitted an identical warning independently, causing duplicates.
    #[test]
    fn test_no_duplicate_warnings_for_broken_relative_link() {
        use crate::workspace_index::WorkspaceIndex;

        let temp_dir = tempdir().unwrap();
        let base_path = temp_dir.path();

        // The broken link target does NOT exist on disk.
        let source_file = base_path.join("index.md");
        std::fs::write(&source_file, "[broken](does/not/exist.md)\n").unwrap();

        let content = "[broken](does/not/exist.md)\n";

        let rule = MD057ExistingRelativeLinks::new().with_path(base_path);

        // Collect warnings from check() (per-file path)
        let ctx = crate::lint_context::LintContext::new(
            content,
            crate::config::MarkdownFlavor::Standard,
            Some(source_file.clone()),
        );
        let check_warnings = rule.check(&ctx).unwrap();

        // Collect warnings from cross_file_check() (workspace-index path)
        let mut file_index = FileIndex::new();
        rule.contribute_to_index(&ctx, &mut file_index);
        let workspace_index = WorkspaceIndex::new();
        let cross_warnings = rule
            .cross_file_check(&source_file, &file_index, &workspace_index)
            .unwrap();

        let total = check_warnings.len() + cross_warnings.len();
        assert_eq!(
            total, 1,
            "Expected exactly 1 warning total across check() and cross_file_check(), got {total}: \
             check={check_warnings:?}, cross={cross_warnings:?}"
        );
    }

    // --- Bug #632: absolute directory links incorrectly flagged ---

    /// With absolute-links = "relative_to_roots", links to existing targets must
    /// be accepted for all four cases: {relative, absolute} x {file, directory}.
    #[test]
    fn test_absolute_dir_link_accepted_relative_to_roots() {
        let temp_dir = tempdir().unwrap();
        let root = temp_dir.path();

        // Create directory `d` with a file inside (but no index.md)
        let dir_d = root.join("d");
        std::fs::create_dir_all(&dir_d).unwrap();
        std::fs::write(dir_d.join("foo.md"), "# Foo\n").unwrap();

        // Content exercises all four matrix cells:
        //   relative file, relative dir, absolute file, absolute dir
        let content = "\
[absolute dir](/d)\n\
[relative dir](d)\n\
[absolute file](/d/foo.md)\n\
[relative file](d/foo.md)\n";

        let config = MD057Config {
            absolute_links: AbsoluteLinksOption::RelativeToRoots,
            roots: vec![],
            ..Default::default()
        };
        let rule = MD057ExistingRelativeLinks::from_config_struct(config).with_path(root);

        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        assert!(
            result.is_empty(),
            "All four {{relative,absolute}} x {{file,dir}} links to existing targets must pass. Got: {result:?}"
        );
    }

    /// In filesystem mode every spelling of a link to an existing directory is
    /// accepted, and a link to a directory that does not exist is still reported.
    /// The trailing slash is punctuation here: nothing routes `/d/` to `d/index.md`
    /// outside a site generator, and the relative form `../d/` is already accepted
    /// by `path.exists()` with no such requirement. (#863)
    #[test]
    fn test_absolute_directory_link_is_accepted_however_it_is_spelled() {
        let temp_dir = tempdir().unwrap();
        let root = temp_dir.path();

        // Create directory `d` WITHOUT index.md
        let dir_d = root.join("d");
        std::fs::create_dir_all(&dir_d).unwrap();
        std::fs::write(dir_d.join("foo.md"), "# Foo\n").unwrap();

        let content = "\
[no slash](/d)\n\
[trailing slash](/d/)\n\
[trailing slash and fragment](/d/#intro)\n\
[relative](d/)\n";

        let config = MD057Config {
            absolute_links: AbsoluteLinksOption::RelativeToRoots,
            roots: vec![],
            ..Default::default()
        };
        let rule = MD057ExistingRelativeLinks::from_config_struct(config).with_path(root);

        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        assert!(
            result.is_empty(),
            "Every spelling of a link to an existing directory must agree. Got: {result:?}"
        );
    }

    /// The control for the test above: dropping the index.md requirement must not
    /// have dropped the existence check with it.
    #[test]
    fn test_absolute_directory_link_to_a_missing_directory_is_still_reported() {
        let temp_dir = tempdir().unwrap();
        let root = temp_dir.path();

        let content = "[gone](/nodir/)\n";

        let config = MD057Config {
            absolute_links: AbsoluteLinksOption::RelativeToRoots,
            roots: vec![],
            ..Default::default()
        };
        let rule = MD057ExistingRelativeLinks::from_config_struct(config).with_path(root);

        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        assert_eq!(
            result.len(),
            1,
            "A directory link naming nothing on disk must still be reported. Got: {result:?}"
        );
    }

    /// The docs_dir (MkDocs) variant must still flag a directory link when index.md
    /// is absent. This is tested via the full check() path with RelativeToDocs config
    /// and a real mkdocs.yml pointing at a docs dir that contains the directory target.
    #[test]
    fn test_docs_dir_variant_still_enforces_index_md() {
        let temp_dir = tempdir().unwrap();
        let root = temp_dir.path();

        // Create a minimal mkdocs.yml pointing at a "docs" directory
        std::fs::write(root.join("mkdocs.yml"), "site_name: Test\ndocs_dir: docs\n").unwrap();

        // Create docs/section/ WITHOUT index.md
        let docs_dir = root.join("docs");
        std::fs::create_dir_all(&docs_dir).unwrap();
        let section_dir = docs_dir.join("section");
        std::fs::create_dir_all(&section_dir).unwrap();
        std::fs::write(section_dir.join("page.md"), "# Page\n").unwrap();

        // Create the source markdown file inside docs/
        let source_file = docs_dir.join("index.md");
        std::fs::write(&source_file, "[sec](/section)\n").unwrap();

        let config = MD057Config {
            absolute_links: AbsoluteLinksOption::RelativeToDocs,
            ..Default::default()
        };
        let rule = MD057ExistingRelativeLinks::from_config_struct(config).with_path(&docs_dir);

        let content = "[sec](/section)\n";
        let ctx = crate::lint_context::LintContext::new(
            content,
            crate::config::MarkdownFlavor::Standard,
            Some(source_file.clone()),
        );
        let result = rule.check(&ctx).unwrap();

        // MkDocs enforces index.md for directory links, so this should be flagged.
        assert_eq!(
            result.len(),
            1,
            "MkDocs docs_dir variant must flag directory link without index.md. Got: {result:?}"
        );
        assert!(
            result[0].message.contains("index.md") || result[0].message.contains("section"),
            "Message should mention the directory or missing index.md: {}",
            result[0].message
        );
    }

    /// MkDocs mode is where the index.md requirement belongs, and every spelling
    /// of a directory link has to reach it — including one whose trailing slash is
    /// hidden behind a fragment (`/guide/#intro`). This is the control proving the
    /// roots-mode change did not disable the check everywhere.
    #[test]
    fn test_docs_mode_requires_index_for_every_spelling_of_a_directory_link() {
        let temp_dir = tempdir().unwrap();
        let root = temp_dir.path();
        std::fs::write(root.join("mkdocs.yml"), "site_name: Test\ndocs_dir: docs\n").unwrap();

        // Create docs/guide WITHOUT index.md
        let docs_dir = root.join("docs");
        let guide_dir = docs_dir.join("guide");
        std::fs::create_dir_all(&guide_dir).unwrap();
        std::fs::write(guide_dir.join("page.md"), "# Page\n").unwrap();

        let source_file = docs_dir.join("t.md");
        let content = "\
[no slash](/guide)\n\
[trailing slash](/guide/)\n\
[trailing slash and fragment](/guide/#intro)\n";
        std::fs::write(&source_file, content).unwrap();

        let config = MD057Config {
            absolute_links: AbsoluteLinksOption::RelativeToDocs,
            ..Default::default()
        };
        let rule = MD057ExistingRelativeLinks::from_config_struct(config).with_path(&docs_dir);
        let ctx = crate::lint_context::LintContext::new(
            content,
            crate::config::MarkdownFlavor::Standard,
            Some(source_file.clone()),
        );
        let result = rule.check(&ctx).unwrap();

        assert_eq!(
            result.len(),
            3,
            "Every directory link must be routed through the index.md check. Got: {result:?}"
        );
        for warning in &result {
            assert!(
                warning.message.contains("which has no index.md"),
                "The message must name the reason, not report the directory as missing: {}",
                warning.message
            );
        }
    }
}

#[cfg(test)]
mod self_referential_links_tests {
    use super::*;
    use tempfile::tempdir;

    /// A document written to `dir/<name>`, checked as itself.
    pub(super) fn check_as_file(dir: &Path, name: &str, content: &str, config: MD057Config) -> Vec<LintWarning> {
        let source_file = dir.join(name);
        std::fs::write(&source_file, content).unwrap();
        let rule = MD057ExistingRelativeLinks::from_config_struct(config);
        let ctx =
            crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, Some(source_file));
        rule.check(&ctx).unwrap()
    }

    fn enabled() -> MD057Config {
        MD057Config {
            self_referential_links: true,
            ..Default::default()
        }
    }

    #[test]
    fn test_a_link_with_a_fragment_is_reduced_to_the_fragment() {
        let temp_dir = tempdir().unwrap();
        let content = "# Title\n\nSee [the section](test.md#level-2-heading).\n\n## Level 2 heading\n";
        let result = check_as_file(temp_dir.path(), "test.md", content, enabled());

        assert_eq!(result.len(), 1, "Expected one warning. Got: {result:?}");
        assert_eq!(
            result[0].message,
            "Relative link 'test.md#level-2-heading' points to the file it is in and can be simplified to '#level-2-heading'"
        );
        let fix = result[0].fix.as_ref().expect("the fragment form is fixable");
        assert_eq!(fix.replacement, "#level-2-heading");
        assert_eq!(&content[fix.range.clone()], "test.md#level-2-heading");
    }

    #[test]
    fn test_a_link_to_the_whole_file_is_reported_without_a_fix() {
        let temp_dir = tempdir().unwrap();
        let content = "# Title\n\nSee [this file](test.md).\n";
        let result = check_as_file(temp_dir.path(), "test.md", content, enabled());

        assert_eq!(result.len(), 1, "Expected one warning. Got: {result:?}");
        assert_eq!(result[0].message, "Relative link 'test.md' points to the file it is in");
        assert!(
            result[0].fix.is_none(),
            "Dropping the link would change the document, so there is no fix"
        );
    }

    #[test]
    fn test_the_check_is_off_by_default() {
        let temp_dir = tempdir().unwrap();
        let content = "# Title\n\nSee [this file](test.md) and [the section](test.md#title).\n";
        let result = check_as_file(temp_dir.path(), "test.md", content, MD057Config::default());

        assert!(result.is_empty(), "Off by default. Got: {result:?}");
    }

    #[test]
    fn test_a_link_to_another_file_is_left_alone() {
        let temp_dir = tempdir().unwrap();
        std::fs::write(temp_dir.path().join("other.md"), "# Other\n").unwrap();
        let content = "# Title\n\nSee [the other file](other.md#other) and [a heading here](#title).\n";
        let result = check_as_file(temp_dir.path(), "test.md", content, enabled());

        assert!(result.is_empty(), "Neither link is self-referential. Got: {result:?}");
    }

    #[test]
    fn test_a_self_link_written_with_traversal_reports_once() {
        let temp_dir = tempdir().unwrap();
        let sub_dir = temp_dir.path().join("sub");
        std::fs::create_dir_all(&sub_dir).unwrap();

        let content = "# Title\n\nSee [the long way round](../sub/test.md).\n";
        let config = MD057Config {
            self_referential_links: true,
            compact_paths: true,
            ..Default::default()
        };
        let result = check_as_file(&sub_dir, "test.md", content, config);

        assert_eq!(
            result.len(),
            1,
            "A compacted path would still be a link back to this file. Got: {result:?}"
        );
        assert_eq!(
            result[0].message,
            "Relative link '../sub/test.md' points to the file it is in"
        );
    }

    #[test]
    fn test_compact_paths_still_reports_a_link_to_another_file() {
        let temp_dir = tempdir().unwrap();
        let sub_dir = temp_dir.path().join("sub");
        std::fs::create_dir_all(&sub_dir).unwrap();
        std::fs::write(sub_dir.join("other.md"), "# Other\n").unwrap();

        let content = "# Title\n\nSee [the long way round](../sub/other.md).\n";
        let config = MD057Config {
            self_referential_links: true,
            compact_paths: true,
            ..Default::default()
        };
        let result = check_as_file(&sub_dir, "test.md", content, config);

        assert_eq!(result.len(), 1, "Expected the compaction warning. Got: {result:?}");
        assert_eq!(
            result[0].message,
            "Relative link '../sub/other.md' can be simplified to 'other.md'"
        );
    }

    #[test]
    fn test_an_extensionless_self_link_resolves_the_same_way_the_existence_check_does() {
        let temp_dir = tempdir().unwrap();
        let content = "# Title\n\nSee [this file](test#title).\n";
        let result = check_as_file(temp_dir.path(), "test.md", content, enabled());

        assert_eq!(result.len(), 1, "Expected one warning. Got: {result:?}");
        assert_eq!(
            result[0].fix.as_ref().map(|f| f.replacement.as_str()),
            Some("#title"),
            "Got: {result:?}"
        );
    }

    #[test]
    fn test_a_reference_definition_pointing_at_its_own_file() {
        let temp_dir = tempdir().unwrap();
        let content = "# Title\n\nSee [the section][here].\n\n## Level 2 heading\n\n[here]: test.md#level-2-heading\n";
        let result = check_as_file(temp_dir.path(), "test.md", content, enabled());

        assert_eq!(result.len(), 1, "Expected one warning. Got: {result:?}");
        let fix = result[0].fix.as_ref().expect("the fragment form is fixable");
        assert_eq!(fix.replacement, "#level-2-heading");
        assert_eq!(&content[fix.range.clone()], "test.md#level-2-heading");
    }

    #[test]
    fn test_a_reference_definition_whose_label_repeats_the_destination() {
        let temp_dir = tempdir().unwrap();
        let content = "# Title\n\nSee [the section][test.md#title].\n\n## Title\n\n[test.md#title]: test.md#title\n";
        let result = check_as_file(temp_dir.path(), "test.md", content, enabled());

        assert_eq!(result.len(), 1, "Expected one warning. Got: {result:?}");
        let fix = result[0].fix.as_ref().expect("the fragment form is fixable");
        // The label reads the same as the destination, so an unanchored search
        // would rewrite the label and orphan the usage above.
        assert_eq!(fix.range.start, content.rfind("test.md#title").unwrap());
        let fixed = MD057ExistingRelativeLinks::from_config_struct(enabled())
            .fix(&crate::lint_context::LintContext::new(
                content,
                crate::config::MarkdownFlavor::Standard,
                Some(temp_dir.path().join("test.md")),
            ))
            .unwrap();
        assert!(fixed.contains("[test.md#title]: #title"), "Got: {fixed}");
        assert!(fixed.contains("[the section][test.md#title]"), "Got: {fixed}");
    }

    #[test]
    fn test_a_self_link_resolved_through_a_search_path() {
        let temp_dir = tempdir().unwrap();
        let guide_dir = temp_dir.path().join("docs/guide");
        std::fs::create_dir_all(&guide_dir).unwrap();
        let config = MD057Config {
            search_paths: vec![temp_dir.path().join("docs").to_string_lossy().into_owned()],
            ..enabled()
        };
        let content = "# Title\n\nSee [this file](guide/test.md#title).\n";
        let result = check_as_file(&guide_dir, "test.md", content, config);

        assert_eq!(
            result.len(),
            1,
            "A link the existence check accepts through a search path resolves to this same file. Got: {result:?}"
        );
        assert_eq!(
            result[0].fix.as_ref().map(|f| f.replacement.as_str()),
            Some("#title"),
            "Got: {result:?}"
        );
    }

    #[test]
    fn test_a_target_next_to_the_document_outranks_a_search_path() {
        let temp_dir = tempdir().unwrap();
        let guide_dir = temp_dir.path().join("docs/guide");
        std::fs::create_dir_all(guide_dir.join("guide")).unwrap();
        std::fs::write(guide_dir.join("guide/test.md"), "# Other\n\n## Title\n").unwrap();
        let config = MD057Config {
            search_paths: vec![temp_dir.path().join("docs").to_string_lossy().into_owned()],
            ..enabled()
        };
        let content = "# Title\n\nSee [another file](guide/test.md#title).\n";
        let result = check_as_file(&guide_dir, "test.md", content, config);

        assert!(
            result.is_empty(),
            "The link resolves to guide/guide/test.md, so the search path never answers for it. Got: {result:?}"
        );
    }

    #[test]
    fn test_an_image_pointing_at_its_own_file_is_not_reported() {
        let temp_dir = tempdir().unwrap();
        let content = "# Title\n\n![not a navigation link](test.md)\n";
        let result = check_as_file(temp_dir.path(), "test.md", content, enabled());

        assert!(
            result.is_empty(),
            "An image is not a link the reader follows. Got: {result:?}"
        );
    }

    #[test]
    fn test_a_query_string_is_reported_without_a_suggestion() {
        let temp_dir = tempdir().unwrap();
        let content = "# Title\n\nSee [this file](test.md?raw=true#title).\n";
        let result = check_as_file(temp_dir.path(), "test.md", content, enabled());

        assert_eq!(result.len(), 1, "Expected one warning. Got: {result:?}");
        assert!(
            result[0].fix.is_none(),
            "A query does not survive losing its path. Got: {result:?}"
        );
    }

    #[test]
    fn test_fix_rewrites_the_document_and_settles() {
        let temp_dir = tempdir().unwrap();
        let content = "# Title\n\nSee [the section](test.md#level-2-heading).\n\n## Level 2 heading\n";
        let source_file = temp_dir.path().join("test.md");
        std::fs::write(&source_file, content).unwrap();

        let rule = MD057ExistingRelativeLinks::from_config_struct(enabled());
        let ctx = crate::lint_context::LintContext::new(
            content,
            crate::config::MarkdownFlavor::Standard,
            Some(source_file.clone()),
        );
        let fixed = rule.fix(&ctx).unwrap();
        assert_eq!(
            fixed,
            "# Title\n\nSee [the section](#level-2-heading).\n\n## Level 2 heading\n"
        );

        let refixed =
            crate::lint_context::LintContext::new(&fixed, crate::config::MarkdownFlavor::Standard, Some(source_file));
        assert_eq!(rule.fix(&refixed).unwrap(), fixed, "The fix converges in one pass");
    }

    #[test]
    fn test_the_rule_reports_no_fixes_when_neither_rewriting_option_is_on() {
        let unfixable = MD057ExistingRelativeLinks::default();
        assert_eq!(unfixable.fix_capability(), FixCapability::Unfixable);

        let fixable = MD057ExistingRelativeLinks::from_config_struct(enabled());
        assert_eq!(fixable.fix_capability(), FixCapability::ConditionallyFixable);
    }

    #[test]
    fn test_the_option_is_read_from_kebab_and_snake_case() {
        let kebab: MD057Config = toml::from_str("self-referential-links = true").unwrap();
        assert!(kebab.self_referential_links);

        let snake: MD057Config = toml::from_str("self_referential_links = true").unwrap();
        assert!(snake.self_referential_links);
    }

    fn front_matter_checked() -> MD057Config {
        MD057Config {
            check_frontmatter: true,
            ..Default::default()
        }
    }

    #[test]
    fn test_a_broken_frontmatter_path_is_reported_when_enabled() {
        let temp_dir = tempdir().unwrap();
        let content = "---\ntemplate: ./missing.md\n---\n\n# Title\n";
        let result = check_as_file(temp_dir.path(), "test.md", content, front_matter_checked());

        assert_eq!(result.len(), 1, "Expected one warning. Got: {result:?}");
        assert_eq!(result[0].message, "Relative link './missing.md' does not exist");
        assert_eq!(result[0].line, 2);
        assert_eq!(result[0].column, 11, "The warning points at the value, not the key");
        assert_eq!(result[0].end_column, 23);
    }

    #[test]
    fn test_frontmatter_paths_are_not_checked_by_default() {
        let temp_dir = tempdir().unwrap();
        let content = "---\ntemplate: ./missing.md\n---\n\n# Title\n";
        let result = check_as_file(temp_dir.path(), "test.md", content, MD057Config::default());

        assert!(
            result.is_empty(),
            "Frontmatter is only checked on request. Got: {result:?}"
        );
    }

    #[test]
    fn test_an_existing_frontmatter_path_is_not_reported() {
        let temp_dir = tempdir().unwrap();
        std::fs::write(temp_dir.path().join("guide.md"), "# Guide\n").unwrap();
        let content = "---\ntemplate: ./guide.md\nfallback: ./gone.md\n---\n\n# Title\n";
        let result = check_as_file(temp_dir.path(), "test.md", content, front_matter_checked());

        assert_eq!(result.len(), 1, "Only the missing target is reported. Got: {result:?}");
        assert_eq!(result[0].line, 3);
    }

    #[test]
    fn test_an_ignored_frontmatter_field_is_not_checked() {
        let temp_dir = tempdir().unwrap();
        let content = "---\nimage: ./missing.png\ntemplate: ./missing.md\n---\n\n# Title\n";
        let config = MD057Config {
            check_frontmatter: true,
            ignore_frontmatter_fields: vec!["Image".to_string()],
            ..Default::default()
        };
        let result = check_as_file(temp_dir.path(), "test.md", content, config);

        assert_eq!(
            result.len(),
            1,
            "The ignored field is skipped and the other is not. Got: {result:?}"
        );
        assert_eq!(result[0].line, 3);
    }

    #[test]
    fn test_an_external_frontmatter_url_is_not_reported() {
        let temp_dir = tempdir().unwrap();
        let content = "---\ncanonical: https://example.com/docs/guide.md\n---\n\n# Title\n";
        let result = check_as_file(temp_dir.path(), "test.md", content, front_matter_checked());

        assert!(
            result.is_empty(),
            "An external URL has no local target. Got: {result:?}"
        );
    }

    #[test]
    fn test_a_frontmatter_fragment_is_left_to_md051() {
        let temp_dir = tempdir().unwrap();
        let content = "---\nanchor: '#missing'\n---\n\n# Title\n";
        let result = check_as_file(temp_dir.path(), "test.md", content, front_matter_checked());

        assert!(
            result.is_empty(),
            "A fragment names a heading, not a file. Got: {result:?}"
        );
    }

    #[test]
    fn test_an_absolute_frontmatter_path_follows_the_absolute_links_option() {
        let temp_dir = tempdir().unwrap();
        let content = "---\ntemplate: /docs/guide.md\n---\n\n# Title\n";

        let ignored = check_as_file(temp_dir.path(), "ignored.md", content, front_matter_checked());
        assert!(
            ignored.is_empty(),
            "Absolute paths are ignored by default. Got: {ignored:?}"
        );

        let warning_config = MD057Config {
            check_frontmatter: true,
            absolute_links: AbsoluteLinksOption::Warn,
            ..Default::default()
        };
        let warned = check_as_file(temp_dir.path(), "warned.md", content, warning_config);
        assert_eq!(warned.len(), 1, "Expected one warning. Got: {warned:?}");
        assert_eq!(
            warned[0].message,
            "Absolute link '/docs/guide.md' cannot be validated locally"
        );
    }

    #[test]
    fn test_a_frontmatter_path_carrying_a_query_is_checked() {
        let temp_dir = tempdir().unwrap();
        std::fs::write(temp_dir.path().join("guide.md"), "# Guide\n").unwrap();
        let content = "---\ntemplate: docs/missing.md?raw=true\nfallback: guide.md?raw=true\n---\n\n# Title\n";
        let result = check_as_file(temp_dir.path(), "test.md", content, front_matter_checked());

        assert_eq!(
            result.len(),
            1,
            "A query names no file, so only the missing target is reported. Got: {result:?}"
        );
        assert_eq!(result[0].line, 2);
        assert_eq!(
            result[0].message,
            "Relative link 'docs/missing.md?raw=true' does not exist"
        );
    }

    #[test]
    fn test_prose_in_frontmatter_is_not_read_as_a_path() {
        let temp_dir = tempdir().unwrap();
        let content = "---\ntitle: Node.js\nversion: 1.2.3\ntags: ci/cd\ndate: 2026-07-31\n---\n\n# Title\n";
        let result = check_as_file(temp_dir.path(), "test.md", content, front_matter_checked());

        assert!(
            result.is_empty(),
            "Only path-shaped values are destinations. Got: {result:?}"
        );
    }
}

/// An inline link whose text carries a newline is checked like any other.
///
/// The destination of such a link sits on the line the link ends on, so every
/// report on it names that line and the column the destination starts at.
#[cfg(test)]
mod wrapped_link_text_tests {
    use super::self_referential_links_tests::check_as_file;
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn test_a_wrapped_link_in_a_list_item_is_reported() {
        let temp_dir = tempdir().unwrap();
        let content = "- Items reimbursable by the various [one-off\n  expense](does-not-exist-anywhere)\n  budgets.\n";
        let result = check_as_file(temp_dir.path(), "test.md", content, MD057Config::default());

        assert_eq!(result.len(), 1, "Expected one warning. Got: {result:?}");
        assert_eq!(
            result[0].message,
            "Relative link 'does-not-exist-anywhere' does not exist"
        );
        assert_eq!(result[0].line, 2, "The destination sits on the second line");
        assert_eq!(result[0].end_line, 2);
        // Line 2 is `  expense](does-not-exist-anywhere)`, so the destination
        // starts at the twelfth character and runs 23 characters.
        assert_eq!(result[0].column, 12);
        assert_eq!(result[0].end_column, 35);
    }

    #[test]
    fn test_a_wrapped_link_in_a_paragraph_is_reported() {
        let temp_dir = tempdir().unwrap();
        let content = "Paragraph with [wrapped\ntext](also-missing) here.\n";
        let result = check_as_file(temp_dir.path(), "test.md", content, MD057Config::default());

        assert_eq!(result.len(), 1, "Expected one warning. Got: {result:?}");
        assert_eq!(result[0].message, "Relative link 'also-missing' does not exist");
        assert_eq!(result[0].line, 2, "The destination sits on the second line");
        // Line 2 is `text](also-missing) here.`, so the destination starts at
        // the seventh character and runs 12 characters.
        assert_eq!(result[0].column, 7);
        assert_eq!(result[0].end_column, 19);
    }

    #[test]
    fn test_a_wrapped_link_carrying_a_title_is_reported() {
        let temp_dir = tempdir().unwrap();
        let content = "[wrapped\ntext](missing-titled.md \"t\")\n";
        let result = check_as_file(temp_dir.path(), "test.md", content, MD057Config::default());

        assert_eq!(result.len(), 1, "Expected one warning. Got: {result:?}");
        assert_eq!(result[0].message, "Relative link 'missing-titled.md' does not exist");
        assert_eq!(result[0].line, 2);
        // The title is not part of the destination, so the warning ends with
        // the path at the twenty-fourth character.
        assert_eq!(result[0].column, 7);
        assert_eq!(result[0].end_column, 24);
    }

    #[test]
    fn test_a_wrapped_link_to_an_existing_file_is_left_alone() {
        let temp_dir = tempdir().unwrap();
        std::fs::write(temp_dir.path().join("target.md"), "# Target\n").unwrap();
        let content = "Paragraph with [wrapped\ntext](target.md) here.\n";
        let result = check_as_file(temp_dir.path(), "test.md", content, MD057Config::default());

        assert!(result.is_empty(), "The target exists. Got: {result:?}");
    }

    #[test]
    fn test_a_wrapped_link_target_reaches_the_dependency_index() {
        let rule = MD057ExistingRelativeLinks::new();
        let content = "Paragraph with [wrapped\ntext](./docs/guide.md) here.\n";

        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let mut index = FileIndex::new();
        rule.contribute_to_index(&ctx, &mut index);

        let targets: Vec<&str> = index
            .md057_link_targets
            .iter()
            .map(|target| target.target.as_str())
            .collect();
        assert_eq!(
            targets,
            vec!["./docs/guide.md"],
            "The index must record the target so a cached verdict is invalidated when the file appears"
        );
    }

    #[test]
    fn test_a_wrapped_link_is_compacted_over_the_right_bytes() {
        let temp_dir = tempdir().unwrap();
        let sub_dir = temp_dir.path().join("sub");
        std::fs::create_dir_all(&sub_dir).unwrap();
        std::fs::write(sub_dir.join("other.md"), "# Other\n").unwrap();

        let content = "See [the long way\nround](../sub/other.md#part) here.\n";
        let config = MD057Config {
            compact_paths: true,
            ..Default::default()
        };
        let result = check_as_file(&sub_dir, "test.md", content, config);

        assert_eq!(result.len(), 1, "Expected the compaction warning. Got: {result:?}");
        assert_eq!(
            result[0].message,
            "Relative link '../sub/other.md#part' can be simplified to 'other.md#part'"
        );
        assert_eq!(result[0].line, 2);
        let fix = result[0].fix.as_ref().expect("a compaction is fixable");
        assert_eq!(&content[fix.range.clone()], "../sub/other.md#part");
        assert_eq!(fix.replacement, "other.md#part");
    }

    #[test]
    fn test_a_wrapped_self_link_is_reduced_over_the_right_bytes() {
        let temp_dir = tempdir().unwrap();
        let content = "# Title\n\nSee [the section\nbelow](test.md#level-2-heading).\n\n## Level 2 heading\n";
        let config = MD057Config {
            self_referential_links: true,
            ..Default::default()
        };
        let result = check_as_file(temp_dir.path(), "test.md", content, config);

        assert_eq!(result.len(), 1, "Expected one warning. Got: {result:?}");
        assert_eq!(
            result[0].message,
            "Relative link 'test.md#level-2-heading' points to the file it is in and can be simplified to '#level-2-heading'"
        );
        assert_eq!(result[0].line, 4);
        let fix = result[0].fix.as_ref().expect("the fragment form is fixable");
        assert_eq!(&content[fix.range.clone()], "test.md#level-2-heading");
        assert_eq!(fix.replacement, "#level-2-heading");
    }
}

/// The destination is read from inside the link's label, never from past it.
///
/// A label can spell `](` in a code span, and a destination title can spell it
/// in plain text. Neither opens a destination, and a shape that carries no
/// destination at all yields nothing to report and nothing to rewrite.
#[cfg(test)]
mod destination_boundary_tests {
    use super::self_referential_links_tests::check_as_file;
    use super::*;
    use tempfile::tempdir;

    fn compacting() -> MD057Config {
        MD057Config {
            compact_paths: true,
            ..Default::default()
        }
    }

    /// A label holding an unmatched backtick still ends where the parse closes
    /// it. The destination is the one the label closes on, not the `](` the
    /// title happens to contain.
    #[test]
    fn test_a_title_spelling_a_bracket_paren_is_not_the_destination() {
        let temp_dir = tempdir().unwrap();
        std::fs::write(temp_dir.path().join("existing.md"), "# Existing\n").unwrap();
        let content = "[literal `](missing.md \"See ](./existing.md)\")\n";

        let result = check_as_file(temp_dir.path(), "test.md", content, MD057Config::default());

        assert_eq!(result.len(), 1, "Expected one warning. Got: {result:?}");
        assert_eq!(result[0].message, "Relative link 'missing.md' does not exist");
        assert_eq!(result[0].line, 1);
        // `missing.md` opens at the thirteenth character, just past `](`.
        assert_eq!(result[0].column, 13);
        assert_eq!(result[0].end_column, 23);
        assert!(result[0].fix.is_none(), "A missing target carries no fix");
    }

    /// The same document with compaction on. The path inside the title looks
    /// compactable, so a report naming it would rewrite the title.
    #[test]
    fn test_compaction_never_rewrites_a_title() {
        let temp_dir = tempdir().unwrap();
        std::fs::write(temp_dir.path().join("existing.md"), "# Existing\n").unwrap();
        let content = "[literal `](missing.md \"See ](./existing.md)\")\n";

        let result = check_as_file(temp_dir.path(), "test.md", content, compacting());

        assert_eq!(result.len(), 1, "Expected one warning. Got: {result:?}");
        assert_eq!(result[0].message, "Relative link 'missing.md' does not exist");
        assert_eq!(result[0].column, 13);
        assert!(
            result.iter().all(|warning| warning.fix.is_none()),
            "Nothing in this document is rewritable. Got: {result:?}"
        );
    }

    /// Brackets nest inside a label, so the first `]` is not the one that
    /// closes it.
    #[test]
    fn test_a_nested_bracket_does_not_close_the_label() {
        let temp_dir = tempdir().unwrap();
        let content = "[see [note]](./missing.md)\n";

        let result = check_as_file(temp_dir.path(), "test.md", content, MD057Config::default());

        assert_eq!(result.len(), 1, "Expected one warning. Got: {result:?}");
        assert_eq!(result[0].message, "Relative link './missing.md' does not exist");
        // `./missing.md` opens at the fourteenth character, past both brackets.
        assert_eq!(result[0].column, 14);
        assert_eq!(result[0].end_column, 26);
    }

    /// An autolink is a URL between angle brackets. Its text is the URL itself,
    /// so a `](` written in it opens no destination and nothing in it is a path
    /// this rule may rewrite.
    #[test]
    fn test_an_autolink_carries_no_destination() {
        let temp_dir = tempdir().unwrap();
        std::fs::write(temp_dir.path().join("existing.md"), "# Existing\n").unwrap();
        let content = "<https://example.com/](./existing.md)> [ok](existing.md)\n";

        let result = check_as_file(temp_dir.path(), "test.md", content, compacting());

        assert!(result.is_empty(), "An autolink is not a relative link. Got: {result:?}");
    }

    /// Control for the autolink case: an email autolink is the same shape.
    #[test]
    fn test_an_email_autolink_carries_no_destination() {
        let temp_dir = tempdir().unwrap();
        let content = "<user@example.com>\n";

        let result = check_as_file(temp_dir.path(), "test.md", content, compacting());

        assert!(
            result.is_empty(),
            "An email autolink is not a relative link. Got: {result:?}"
        );
    }

    /// A code span holds its own `](`, and the span runs past it to the second
    /// run of backticks. The link closes on the bracket after that run, so the
    /// path inside the code span is not a destination and nothing about it is
    /// reportable or rewritable.
    #[test]
    fn test_a_code_span_spelling_a_bracket_paren_is_not_the_destination() {
        let temp_dir = tempdir().unwrap();
        std::fs::write(temp_dir.path().join("exists.md"), "# Exists\n").unwrap();
        let content = "[``a\n](./exists.md)``](exists.md)\n";

        let result = check_as_file(temp_dir.path(), "test.md", content, compacting());

        assert!(
            result.is_empty(),
            "Both destinations exist, so nothing is reported. Got: {result:?}"
        );
        assert!(
            result.iter().all(|warning| warning.fix.is_none()),
            "Nothing here is rewritable, the code span least of all. Got: {result:?}"
        );
    }

    /// Inline HTML in a label can spell `[` inside an attribute value. The
    /// parse reads the attribute as text rather than as an opening bracket, so
    /// the label closes where it is written to.
    #[test]
    fn test_a_bracket_in_an_html_attribute_does_not_open_a_label() {
        let temp_dir = tempdir().unwrap();
        let content = "[<i title=\"[\">text</i>](missing.md)\n";

        let result = check_as_file(temp_dir.path(), "test.md", content, MD057Config::default());

        assert_eq!(result.len(), 1, "Expected one warning. Got: {result:?}");
        assert_eq!(result[0].message, "Relative link 'missing.md' does not exist");
        assert_eq!(result[0].line, 1);
        // `missing.md` opens at the twenty fifth character, just past `](`.
        assert_eq!(result[0].column, 25);
        assert_eq!(result[0].end_column, 35);
    }

    /// Link syntax inside an image's description is not a link. The renderer
    /// puts the description in an `alt` attribute, where a hyperlink cannot
    /// exist, so its destination names no target this document reaches.
    #[test]
    fn test_a_link_inside_an_image_description_is_not_a_link() {
        let temp_dir = tempdir().unwrap();
        std::fs::write(temp_dir.path().join("exists.png"), "x").unwrap();
        let content = "![an [example](missing.md)](exists.png)\n";

        let result = check_as_file(temp_dir.path(), "test.md", content, MD057Config::default());

        assert!(
            result.is_empty(),
            "The description of an image carries no link. Got: {result:?}"
        );
    }

    /// The control for the case above. A link cannot nest inside a link, so
    /// the outer brackets here are literal text and the inner link is the only
    /// one in the line. Nothing about it sits inside an image.
    #[test]
    fn test_a_link_inside_literal_brackets_is_still_a_link() {
        let temp_dir = tempdir().unwrap();
        std::fs::write(temp_dir.path().join("exists.png"), "x").unwrap();
        let content = "[outer [inner](missing2.md)](exists.png)\n";

        let result = check_as_file(temp_dir.path(), "test.md", content, MD057Config::default());

        assert_eq!(result.len(), 1, "Expected one warning. Got: {result:?}");
        assert_eq!(result[0].message, "Relative link 'missing2.md' does not exist");
        assert_eq!(result[0].line, 1);
        // `missing2.md` opens at the sixteenth character, just past `](`.
        assert_eq!(result[0].column, 16);
    }

    /// The second control. An image is still read by the image pass, which the
    /// link pass does not touch.
    #[test]
    fn test_an_image_of_its_own_is_still_reported() {
        let temp_dir = tempdir().unwrap();
        let content = "![plain](missing.png)\n";

        let result = check_as_file(temp_dir.path(), "test.md", content, MD057Config::default());

        assert_eq!(result.len(), 1, "Expected one warning. Got: {result:?}");
        assert_eq!(result[0].message, "Relative link 'missing.png' does not exist");
        assert_eq!(result[0].column, 1);
    }

    #[test]
    fn path_compaction_requires_a_complete_image_span() {
        let root = tempdir().unwrap();
        let dir = root.path().join("sub");
        std::fs::create_dir(&dir).unwrap();
        std::fs::write(dir.join("present.png"), "x").unwrap();
        let content = "[[a ![x|y](../sub/present.png)]]\n\n![ok](../sub/present.png)\n";
        let config = MD057Config {
            compact_paths: true,
            ..Default::default()
        };
        let warnings = check_as_file(&dir, "test.md", content, config);
        assert_eq!(warnings.len(), 2);
        let clipped = warnings.iter().find(|w| w.line == 1).unwrap();
        let complete = warnings.iter().find(|w| w.line == 3).unwrap();
        assert!(clipped.fix.is_none());
        assert_eq!(complete.fix.as_ref().unwrap().replacement, "present.png");
    }

    #[test]
    fn wiki_separator_in_an_image_preserves_the_destination_check() {
        let temp_dir = tempdir().unwrap();
        std::fs::write(temp_dir.path().join("exists.png"), "x").unwrap();
        let content = "[[a ![x|y](missing.png)]]\n\n[[b ![x|y](exists.png)]]\n";
        let warnings = check_as_file(temp_dir.path(), "test.md", content, MD057Config::default());
        assert_eq!(warnings.len(), 1);
        assert_eq!(warnings[0].line, 1);
        assert_eq!(warnings[0].message, "Relative link 'missing.png' does not exist");
    }

    /// The third control. An image used as a link's text leaves the link
    /// itself outside the image, so the link's own destination is still read.
    #[test]
    fn test_an_image_used_as_link_text_leaves_the_link_readable() {
        let temp_dir = tempdir().unwrap();
        std::fs::write(temp_dir.path().join("exists.png"), "x").unwrap();
        let content = "[![alt](exists.png)](missing.md)\n";

        let result = check_as_file(temp_dir.path(), "test.md", content, MD057Config::default());

        assert_eq!(result.len(), 1, "Expected one warning. Got: {result:?}");
        assert_eq!(result[0].message, "Relative link 'missing.md' does not exist");
        // `missing.md` opens at the twenty second character.
        assert_eq!(result[0].column, 22);
    }

    /// The image used as link text is a collapsed reference. The label closes
    /// on the bracket after the image's `[]`, and the link's own destination
    /// is read from past that bracket.
    #[test]
    fn test_a_link_wrapping_a_collapsed_reference_image_is_still_read() {
        let temp_dir = tempdir().unwrap();
        std::fs::write(temp_dir.path().join("exists.png"), "x").unwrap();
        let content = "[![alt][]](missing.md)\n\n[alt]: exists.png\n";

        let result = check_as_file(temp_dir.path(), "test.md", content, MD057Config::default());

        assert_eq!(result.len(), 1, "Expected one warning. Got: {result:?}");
        assert_eq!(result[0].message, "Relative link 'missing.md' does not exist");
        assert_eq!(result[0].line, 1);
        // `missing.md` opens at the twelfth character, just past `](`.
        assert_eq!(result[0].column, 12);
        assert_eq!(result[0].end_column, 22);
    }

    /// A reference image with no definition is not an image. The renderer
    /// leaves its brackets as text, so a link written between them is a real
    /// link and its destination is a real target. All three reference
    /// spellings behave the same way.
    #[test]
    fn test_a_link_inside_an_undefined_reference_image_is_a_link() {
        for content in [
            "![alt [x](missing.md)][nodef]\n",
            "![alt [x](missing.md)][]\n",
            "![alt [x](missing.md)]\n",
        ] {
            let temp_dir = tempdir().unwrap();

            let result = check_as_file(temp_dir.path(), "test.md", content, MD057Config::default());

            assert_eq!(result.len(), 1, "Expected one warning for {content:?}. Got: {result:?}");
            assert_eq!(result[0].message, "Relative link 'missing.md' does not exist");
            // `missing.md` opens at the eleventh character, just past `](`.
            assert_eq!(result[0].column, 11, "Wrong column for {content:?}");
        }
    }

    /// An inline image with an empty destination is still an image, so what is
    /// written between its brackets is still alt text.
    #[test]
    fn test_an_image_with_an_empty_destination_is_still_an_image() {
        let temp_dir = tempdir().unwrap();
        let content = "![alt [x](missing.md)]()\n";

        let result = check_as_file(temp_dir.path(), "test.md", content, MD057Config::default());

        assert!(
            result.is_empty(),
            "An image with no destination is still an image. Got: {result:?}"
        );
    }

    /// An image's description can hold another image before the link. The
    /// inner image ends before the link starts, so the image that contains
    /// the link is the outer one, and the link is alt text all the same.
    #[test]
    fn test_a_link_after_an_inner_image_is_still_inside_the_outer_image() {
        let temp_dir = tempdir().unwrap();
        std::fs::write(temp_dir.path().join("exists.png"), "x").unwrap();
        let content = "![outer ![inner](exists.png) [link](missing.md)](exists.png)\n";

        let result = check_as_file(temp_dir.path(), "test.md", content, MD057Config::default());

        assert!(
            result.is_empty(),
            "The link sits inside the outer image's description. Got: {result:?}"
        );
    }

    /// The control for the case above. Without the outer image, the link
    /// follows an image rather than sitting inside one.
    #[test]
    fn test_a_link_after_an_image_is_a_link() {
        let temp_dir = tempdir().unwrap();
        std::fs::write(temp_dir.path().join("exists.png"), "x").unwrap();
        let content = "![inner](exists.png) [link](missing.md)\n";

        let result = check_as_file(temp_dir.path(), "test.md", content, MD057Config::default());

        assert_eq!(result.len(), 1, "Expected one warning. Got: {result:?}");
        assert_eq!(result[0].message, "Relative link 'missing.md' does not exist");
        // `missing.md` opens at the twenty ninth character, just past `](`.
        assert_eq!(result[0].column, 29);
    }

    /// A reference image whose definition exists is an image like any other.
    #[test]
    fn test_a_link_inside_a_defined_reference_image_is_not_a_link() {
        let temp_dir = tempdir().unwrap();
        std::fs::write(temp_dir.path().join("exists.png"), "x").unwrap();
        let content = "![alt [x](missing.md)][def]\n\n[def]: exists.png\n";

        let result = check_as_file(temp_dir.path(), "test.md", content, MD057Config::default());

        assert!(
            result.is_empty(),
            "The description of a resolved reference image carries no link. Got: {result:?}"
        );
    }

    /// A destination may start on the line after the `](` that opens it. The
    /// report names the line the destination is written on.
    #[test]
    fn test_a_destination_on_the_next_line_is_reported_there() {
        let temp_dir = tempdir().unwrap();
        let content = "[a](\n  ./gone.md)\n";

        let result = check_as_file(temp_dir.path(), "test.md", content, MD057Config::default());

        assert_eq!(result.len(), 1, "Expected one warning. Got: {result:?}");
        assert_eq!(result[0].message, "Relative link './gone.md' does not exist");
        assert_eq!(result[0].line, 2, "The destination sits on the second line");
        assert_eq!(result[0].end_line, 2);
        // Line 2 is `  ./gone.md)`, so the destination opens at the third character.
        assert_eq!(result[0].column, 3);
        assert_eq!(result[0].end_column, 12);
    }
}

/// A link target has to be spelled the way the filesystem stores it.
///
/// macOS and Windows resolve a differently cased spelling to the same file, so
/// a link that 404s once the project is served, or once it is checked out on
/// Linux, passes on the machine it was written on. On Linux the metadata probe
/// alone reports every one of these rows, so the walk is only observable on a
/// case-insensitive volume.
#[cfg(test)]
mod exact_case_tests {
    use super::self_referential_links_tests::check_as_file;
    use super::*;
    use tempfile::tempdir;

    /// Whether the volume holding `dir` resolves a differently cased spelling
    /// to the same entry. Only such a volume can hide a case mismatch, so the
    /// rows that turn on one skip elsewhere, where the filesystem cannot
    /// produce the difference they assert.
    fn volume_folds_case(dir: &Path) -> bool {
        let probe = dir.join("case-fold-probe.tmp");
        std::fs::write(&probe, "").unwrap();
        let folded = dir.join("CASE-FOLD-PROBE.TMP").exists();
        std::fs::remove_file(&probe).unwrap();
        folded
    }

    /// `Foo.md` and `Docs/Guide.md` on disk, linked in every spelling from the
    /// report: the four case mismatches, the three exact spellings and a target
    /// that is not there at all.
    fn write_case_fixture(dir: &Path) {
        std::fs::write(dir.join("Foo.md"), "# Foo\n").unwrap();
        std::fs::create_dir_all(dir.join("Docs")).unwrap();
        std::fs::write(dir.join("Docs").join("Guide.md"), "# Guide\n").unwrap();
    }

    /// The control for every row below: on a volume that folds case the
    /// filesystem answers for a spelling it does not store, which is the whole
    /// reason the spelling has to be confirmed against the listing. On a volume
    /// that does not fold, the rows hold for the plainer reason that the path
    /// is simply not there.
    #[test]
    fn test_the_filesystem_answers_for_a_spelling_it_does_not_store() {
        let temp_dir = tempdir().unwrap();
        let anchor = temp_dir.path();
        write_case_fixture(anchor);
        reset_file_existence_cache();

        assert_eq!(anchor.join("foo.md").exists(), volume_folds_case(anchor));
        assert!(!exists_exact_case(anchor, &anchor.join("foo.md")));
    }

    #[test]
    fn test_only_the_stored_spelling_of_a_target_exists() {
        let temp_dir = tempdir().unwrap();
        let anchor = temp_dir.path();
        write_case_fixture(anchor);
        reset_file_existence_cache();

        for target in ["Foo.md", "Docs/Guide.md", "Docs"] {
            assert!(
                exists_exact_case(anchor, &anchor.join(target)),
                "{target} is on disk under this spelling"
            );
        }
        for target in ["foo.md", "docs/Guide.md", "Docs/guide.md", "docs", "Bar.md"] {
            assert!(
                !exists_exact_case(anchor, &anchor.join(target)),
                "{target} is not on disk under this spelling"
            );
        }
    }

    /// A target without an extension is looked for under each markdown
    /// extension, and every candidate answers for its own spelling.
    #[test]
    fn test_the_extension_fallback_keeps_the_case_of_the_target() {
        let temp_dir = tempdir().unwrap();
        let anchor = temp_dir.path();
        write_case_fixture(anchor);
        reset_file_existence_cache();

        assert!(resolve_existing_target(anchor, &anchor.join("Foo")).is_some());
        assert!(resolve_existing_target(anchor, &anchor.join("foo")).is_none());
    }

    /// A link out of a subdirectory names entries of the directory it climbs
    /// to, and those are checked like any other.
    #[test]
    fn test_a_target_reached_through_a_parent_step_is_checked() {
        let temp_dir = tempdir().unwrap();
        write_case_fixture(temp_dir.path());
        let anchor = temp_dir.path().join("Docs");
        reset_file_existence_cache();

        assert!(exists_exact_case(&anchor, &anchor.join("..").join("Foo.md")));
        assert!(!exists_exact_case(&anchor, &anchor.join("..").join("foo.md")));
    }

    /// The path to the project is not the link author's, so the anchor and
    /// everything above it are taken as given whatever their case.
    #[test]
    fn test_a_component_above_the_anchor_is_accepted() {
        let temp_dir = tempdir().unwrap();
        write_case_fixture(temp_dir.path());
        let anchor = temp_dir.path().join("docs");
        reset_file_existence_cache();

        assert!(has_exact_case_components(&anchor, &anchor.join("Guide.md")));
    }

    /// A symlinked directory is named by the link, and the name the symlink
    /// points at is the filesystem's business. Resolving the link to its
    /// target's path would compare that other name and report a link that works.
    #[cfg(unix)]
    #[test]
    fn test_a_link_through_a_symlinked_directory_exists() {
        let temp_dir = tempdir().unwrap();
        let anchor = temp_dir.path();
        std::fs::create_dir_all(anchor.join("shared").join("Docs")).unwrap();
        std::fs::write(anchor.join("shared").join("Docs").join("Guide.md"), "# Guide\n").unwrap();
        std::os::unix::fs::symlink("shared/Docs", anchor.join("docs")).unwrap();
        reset_file_existence_cache();

        assert!(exists_exact_case(anchor, &anchor.join("docs").join("Guide.md")));
    }

    /// macOS stores a name outside ASCII in whichever normalization it is
    /// created with and answers for either, so the two forms spell one name.
    #[cfg(target_os = "macos")]
    #[test]
    fn test_a_decomposed_name_matches_a_composed_link() {
        let temp_dir = tempdir().unwrap();
        let anchor = temp_dir.path();
        std::fs::write(anchor.join("cafe\u{301}.md"), "# Cafe\n").unwrap();
        reset_file_existence_cache();

        assert!(exists_exact_case(anchor, &anchor.join("caf\u{e9}.md")));
        assert!(!exists_exact_case(anchor, &anchor.join("CAF\u{c9}.md")));
    }

    #[test]
    fn test_a_link_reports_every_spelling_the_filesystem_does_not_store() {
        let temp_dir = tempdir().unwrap();
        write_case_fixture(temp_dir.path());
        let content = "\
[a](foo.md)\n\
[b](docs/Guide.md)\n\
[c](foo)\n\
[d](docs)\n\
[e](Foo.md)\n\
[f](Docs/Guide.md)\n\
[g](Docs)\n\
[h](Bar.md)\n";

        let result = check_as_file(temp_dir.path(), "test.md", content, MD057Config::default());

        let messages: Vec<&str> = result.iter().map(|warning| warning.message.as_str()).collect();
        assert_eq!(
            messages,
            vec![
                "Relative link 'foo.md' does not exist",
                "Relative link 'docs/Guide.md' does not exist",
                "Relative link 'foo' does not exist",
                "Relative link 'docs' does not exist",
                "Relative link 'Bar.md' does not exist",
            ],
            "Got: {result:?}"
        );
    }

    /// The reporter's own document: the file on disk is `changelog.md` and the
    /// link names `CHANGELOG.md`.
    #[test]
    fn test_the_reporters_link_is_reported() {
        let temp_dir = tempdir().unwrap();
        std::fs::write(temp_dir.path().join("changelog.md"), "").unwrap();
        let content = "# Test\n\nSee the [changelog](CHANGELOG.md).\n";

        let result = check_as_file(temp_dir.path(), "test.md", content, MD057Config::default());

        assert_eq!(result.len(), 1, "Expected one warning. Got: {result:?}");
        assert_eq!(result[0].message, "Relative link 'CHANGELOG.md' does not exist");
        assert_eq!(result[0].line, 3);
        assert_eq!(result[0].column, 21);
    }

    /// The markdown source behind an `.html` link is looked for under the stem
    /// the link spells, so a mis-cased stem finds nothing.
    #[test]
    fn test_the_html_fallback_keeps_the_case_of_the_stem() {
        let temp_dir = tempdir().unwrap();
        std::fs::write(temp_dir.path().join("Guide.md"), "# Guide\n").unwrap();
        let content = "[a](Guide.html)\n[b](guide.html)\n";

        let result = check_as_file(temp_dir.path(), "test.md", content, MD057Config::default());

        assert_eq!(result.len(), 1, "Expected one warning. Got: {result:?}");
        assert_eq!(result[0].message, "Relative link 'guide.html' does not exist");
        assert_eq!(result[0].line, 2);
    }

    /// A search path answers for the spelling it stores, like the document's
    /// own directory does.
    #[test]
    fn test_a_search_path_answers_for_the_exact_spelling() {
        let temp_dir = tempdir().unwrap();
        let assets = temp_dir.path().join("assets");
        std::fs::create_dir_all(&assets).unwrap();
        std::fs::write(assets.join("Logo.png"), "").unwrap();
        let config = MD057Config {
            search_paths: vec![assets.to_string_lossy().into_owned()],
            ..Default::default()
        };
        let content = "[a](Logo.png)\n[b](logo.png)\n";

        let result = check_as_file(temp_dir.path(), "test.md", content, config);

        assert_eq!(result.len(), 1, "Expected one warning. Got: {result:?}");
        assert_eq!(result[0].message, "Relative link 'logo.png' does not exist");
        assert_eq!(result[0].line, 2);
    }

    /// An absolute link resolves under a root, and the components below that
    /// root are the link author's spelling just as a relative link's are.
    #[test]
    fn test_an_absolute_link_under_a_root_keeps_its_case() {
        let temp_dir = tempdir().unwrap();
        let root = temp_dir.path();
        write_case_fixture(root);
        let content = "[a](/Docs/Guide.md)\n[b](/docs/Guide.md)\n[c](/Docs)\n[d](/docs)\n";

        let config = MD057Config {
            absolute_links: AbsoluteLinksOption::RelativeToRoots,
            roots: vec![],
            ..Default::default()
        };
        let rule = MD057ExistingRelativeLinks::from_config_struct(config).with_path(root);
        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        let messages: Vec<&str> = result.iter().map(|warning| warning.message.as_str()).collect();
        assert_eq!(
            messages,
            vec![
                "Absolute link '/docs/Guide.md' was not found under the project root",
                "Absolute link '/docs' was not found under the project root",
            ],
            "Got: {result:?}"
        );
    }

    /// A `..` is resolved lexically, so `docs/../Foo.md` names `Foo.md` beside
    /// the document however `docs` is stored. Every renderer of the document
    /// resolves the link that way, and the reader gets whatever is at that
    /// path, so the rule reports what the reader sees.
    #[cfg(unix)]
    #[test]
    fn test_a_parent_step_is_resolved_lexically_through_a_symlink() {
        let temp_dir = tempdir().unwrap();
        let anchor = temp_dir.path();
        std::fs::create_dir_all(anchor.join("shared").join("Docs")).unwrap();
        std::fs::write(anchor.join("shared").join("Foo.md"), "# Foo\n").unwrap();
        std::fs::write(anchor.join("shared").join("Docs").join("Bar.md"), "# Bar\n").unwrap();
        std::os::unix::fs::symlink("shared/Docs", anchor.join("docs")).unwrap();
        let content = "[a](docs/../Foo.md)\n[b](docs/Bar.md)\n[c](docs/bar.md)\n";

        let result = check_as_file(anchor, "test.md", content, MD057Config::default());

        let messages: Vec<&str> = result.iter().map(|warning| warning.message.as_str()).collect();
        assert_eq!(
            messages,
            vec![
                "Relative link 'docs/../Foo.md' does not exist",
                "Relative link 'docs/bar.md' does not exist",
            ],
            "Got: {result:?}"
        );
    }

    /// Restores the mode a directory had when the guard was taken, so a test
    /// that takes read permission away gives it back even when an assertion
    /// between the two panics and the temporary directory still has to be
    /// removable.
    #[cfg(unix)]
    struct RestoreMode {
        directory: PathBuf,
        mode: u32,
    }

    #[cfg(unix)]
    impl RestoreMode {
        fn take(directory: &Path) -> Self {
            use std::os::unix::fs::PermissionsExt;
            Self {
                directory: directory.to_path_buf(),
                mode: std::fs::metadata(directory).unwrap().permissions().mode(),
            }
        }
    }

    #[cfg(unix)]
    impl Drop for RestoreMode {
        fn drop(&mut self) {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&self.directory, std::fs::Permissions::from_mode(self.mode));
        }
    }

    /// A directory the process may enter but not read says nothing about how
    /// its entries are spelled, so every name under it is accepted. That is the
    /// branch making the walk unable to report a link that is really there.
    #[cfg(unix)]
    #[test]
    fn test_a_directory_that_cannot_be_listed_is_accepted() {
        use std::os::unix::fs::PermissionsExt;

        let temp_dir = tempdir().unwrap();
        let anchor = temp_dir.path();
        let locked = anchor.join("locked");
        std::fs::create_dir_all(&locked).unwrap();
        std::fs::write(locked.join("Target.md"), "# Target\n").unwrap();

        let _restore = RestoreMode::take(&locked);
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o111)).unwrap();
        if std::fs::read_dir(&locked).is_ok() {
            // A process with the privilege to read any directory cannot reach
            // the branch under test.
            return;
        }
        assert!(locked.join("Target.md").exists(), "the directory can still be entered");
        let content = "[a](locked/Target.md)\n";

        let result = check_as_file(anchor, "test.md", content, MD057Config::default());

        assert!(result.is_empty(), "Expected no warning. Got: {result:?}");
    }

    /// The other direction of the same name: a composed name on disk answers
    /// for a decomposed link, because the two spell one name. Case is a
    /// difference in the name itself and is still reported.
    #[cfg(target_os = "macos")]
    #[test]
    fn test_a_composed_name_matches_a_decomposed_link() {
        let temp_dir = tempdir().unwrap();
        let anchor = temp_dir.path();
        std::fs::write(anchor.join("caf\u{e9}.md"), "# Cafe\n").unwrap();
        reset_file_existence_cache();

        assert!(exists_exact_case(anchor, &anchor.join("cafe\u{301}.md")));
        assert!(!exists_exact_case(anchor, &anchor.join("CAFE\u{301}.md")));

        let content = "[a](cafe\u{301}.md)\n[b](CAFE\u{301}.md)\n";

        let result = check_as_file(anchor, "test.md", content, MD057Config::default());

        let messages: Vec<&str> = result.iter().map(|warning| warning.message.as_str()).collect();
        assert_eq!(
            messages,
            vec!["Relative link 'CAFE\u{301}.md' does not exist"],
            "Got: {result:?}"
        );
    }

    /// The Kelvin sign composes to the ASCII letter K, so a name written with
    /// it and the same name written with the letter spell one name, and the
    /// volume answers for both. A link in the ASCII spelling is accepted; a
    /// case difference is still reported.
    #[cfg(target_os = "macos")]
    #[test]
    fn test_a_name_composing_to_ascii_matches_an_ascii_link() {
        let temp_dir = tempdir().unwrap();
        let anchor = temp_dir.path();
        std::fs::write(anchor.join("\u{212a}elvin.md"), "# Kelvin\n").unwrap();
        reset_file_existence_cache();

        assert!(exists_exact_case(anchor, &anchor.join("Kelvin.md")));
        assert!(!exists_exact_case(anchor, &anchor.join("kelvin.md")));

        let content = "[a](Kelvin.md)\n[b](kelvin.md)\n";

        let result = check_as_file(anchor, "test.md", content, MD057Config::default());

        let messages: Vec<&str> = result.iter().map(|warning| warning.message.as_str()).collect();
        assert_eq!(
            messages,
            vec!["Relative link 'kelvin.md' does not exist"],
            "Got: {result:?}"
        );
    }

    /// The other direction: an ASCII name on disk answers for a link whose
    /// spelling composes to it, because the two spell one name. Case is a
    /// difference in the name itself and is still reported.
    #[cfg(target_os = "macos")]
    #[test]
    fn test_an_ascii_name_matches_a_link_composing_to_it() {
        let temp_dir = tempdir().unwrap();
        let anchor = temp_dir.path();
        std::fs::write(anchor.join("Kelvin.md"), "# Kelvin\n").unwrap();
        reset_file_existence_cache();

        assert!(exists_exact_case(anchor, &anchor.join("\u{212a}elvin.md")));
        assert!(!exists_exact_case(anchor, &anchor.join("\u{212a}ELVIN.md")));

        let content = "[a](\u{212a}elvin.md)\n[b](\u{212a}ELVIN.md)\n";

        let result = check_as_file(anchor, "test.md", content, MD057Config::default());

        let messages: Vec<&str> = result.iter().map(|warning| warning.message.as_str()).collect();
        assert_eq!(
            messages,
            vec!["Relative link '\u{212a}ELVIN.md' does not exist"],
            "Got: {result:?}"
        );
    }

    /// Puts a listing in the cache for `directory` naming only `Other.md`,
    /// recorded at `modified`. Any other name is absent from it, so a link to
    /// a file that is really on disk is reported for as long as this listing
    /// is the one a lookup accepts.
    ///
    /// The key is the directory's canonical path, which is what a check
    /// resolves a document's directory to and so what a lookup asks for.
    fn seed_listing(directory: &Path, modified: SystemTime) {
        let listing = DirectoryListing {
            modified: Some(modified),
            settled: true,
            listed: true,
            names: HashSet::from([OsString::from("Other.md")]),
            composed: HashSet::new(),
        };
        let key = std::fs::canonicalize(directory).unwrap();
        DIRECTORY_LISTING_CACHE.lock().unwrap().insert(key, Arc::new(listing));
    }

    // Choose distinct times explicitly: filesystems and VM shared mounts may
    // report one timestamp for several writes within the same clock tick.
    fn set_directory_modified(directory: &Path, modified: SystemTime) {
        let mut options = std::fs::OpenOptions::new();
        options.read(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            // FILE_WRITE_ATTRIBUTES and FILE_FLAG_BACKUP_SEMANTICS permit
            // setting timestamps on a Windows directory without opening data.
            options.access_mode(0x0100).custom_flags(0x02000000);
        }
        options
            .open(directory)
            .unwrap()
            .set_times(std::fs::FileTimes::new().set_modified(modified))
            .unwrap();
    }

    #[test]
    fn test_a_time_vouches_for_a_listing_once_the_clock_has_moved_on() {
        let modified = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000_000);
        let instant = Duration::from_millis(1);
        for (now, expected) in [
            (modified - instant, false),
            (modified, false),
            (modified + COARSEST_TIMESTAMP_STEP, false),
            (modified + COARSEST_TIMESTAMP_STEP + instant, true),
        ] {
            assert_eq!(settled(modified, now), expected, "{now:?}");
        }
    }

    /// A file created in the same clock tick as the read before it leaves the
    /// directory's modification time where it was, so that time cannot vouch for
    /// the listing. The directory is dated ahead of the clock to hold it still
    /// inside the uncertain period however slowly this test runs.
    #[test]
    fn test_a_file_created_in_the_same_tick_as_the_read_is_seen() {
        let temp_dir = tempdir().unwrap();
        let anchor = temp_dir.path();
        std::fs::write(anchor.join("README.md"), "# Readme\n").unwrap();
        std::fs::write(anchor.join("test.md"), "").unwrap();
        let tick = SystemTime::now() + Duration::from_secs(3600);
        set_directory_modified(anchor, tick);
        let read_at = std::fs::metadata(anchor).unwrap().modified().unwrap();
        let content = "[a](README.md) [b](Another.md)\n";

        let reported = check_as_file(anchor, "test.md", content, MD057Config::default());
        let messages: Vec<&str> = reported.iter().map(|warning| warning.message.as_str()).collect();
        assert_eq!(messages, vec!["Relative link 'Another.md' does not exist"], "control");

        std::fs::write(anchor.join("Another.md"), "# Another\n").unwrap();
        set_directory_modified(anchor, tick);
        assert_eq!(
            std::fs::metadata(anchor).unwrap().modified().unwrap(),
            read_at,
            "the fixture must report one time for both states of the directory"
        );

        let accepted = check_as_file(anchor, "test.md", content, MD057Config::default());
        assert!(accepted.is_empty(), "the new file is seen. Got: {accepted:?}");
    }

    /// Fingerprinting a document's links reads a directory once, however many of
    /// them name an entry in another case. Only a filesystem that ignores case
    /// looks such a name up in a listing.
    #[cfg(feature = "blake3")]
    #[test]
    fn test_a_fingerprint_reads_a_directory_once() {
        let temp_dir = tempdir().unwrap();
        let source_file = temp_dir.path().join("test.md");
        let content = "[a](one.md) [b](two.md) [c](three.md)\n";
        std::fs::write(&source_file, content).unwrap();
        for name in ["One.md", "Two.md", "Three.md"] {
            std::fs::write(temp_dir.path().join(name), "").unwrap();
        }
        set_directory_modified(temp_dir.path(), SystemTime::now() + Duration::from_secs(3600));
        let ignores_case = temp_dir.path().join("one.md").exists();

        let rule = MD057ExistingRelativeLinks::default();
        let flavor = crate::config::MarkdownFlavor::Standard;
        let ctx = crate::lint_context::LintContext::new(content, flavor, Some(source_file.clone()));
        let mut file_index = FileIndex::new();
        rule.contribute_to_index(&ctx, &mut file_index);

        let before = LISTING_READS.get();
        rule.link_target_fingerprint(&source_file, flavor, &file_index);
        assert_eq!(LISTING_READS.get() - before, usize::from(ignores_case));
    }

    /// A listing answers for as long as the directory's modification time
    /// stands, so checking many documents in one directory reads it once; and
    /// it is read again as soon as that time moves, so a file appearing
    /// between two checks is seen.
    #[test]
    fn test_a_listing_answers_until_the_directory_changes() {
        let temp_dir = tempdir().unwrap();
        let anchor = temp_dir.path();
        std::fs::write(anchor.join("README.md"), "# Readme\n").unwrap();
        // The document is written before the time is taken, so the check's own
        // write of it does not move the directory on.
        std::fs::write(anchor.join("test.md"), "").unwrap();
        let initial_time = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000_000);
        set_directory_modified(anchor, initial_time);
        let read_at = std::fs::metadata(anchor).unwrap().modified().unwrap();
        seed_listing(anchor, read_at);

        let reported = check_as_file(anchor, "test.md", "[a](README.md)\n", MD057Config::default());

        let messages: Vec<&str> = reported.iter().map(|warning| warning.message.as_str()).collect();
        assert_eq!(
            messages,
            vec!["Relative link 'README.md' does not exist"],
            "the seeded listing answers while the directory's time stands. Got: {reported:?}"
        );

        std::fs::write(anchor.join("Another.md"), "# Another\n").unwrap();
        set_directory_modified(anchor, initial_time + Duration::from_secs(10));
        assert_ne!(
            std::fs::metadata(anchor).unwrap().modified().unwrap(),
            read_at,
            "the fixture must expose a distinct directory modification time"
        );

        let accepted = check_as_file(anchor, "test.md", "[a](README.md)\n", MD057Config::default());

        assert!(
            accepted.is_empty(),
            "the listing is read again once the directory has moved on. Got: {accepted:?}"
        );
    }

    /// A listing recorded at a moment that is not the directory's is
    /// discarded, so a directory that changed while nothing was checking it is
    /// read again rather than answered from.
    #[test]
    fn test_a_listing_from_another_moment_is_discarded() {
        let temp_dir = tempdir().unwrap();
        let anchor = temp_dir.path();
        std::fs::write(anchor.join("README.md"), "# Readme\n").unwrap();
        seed_listing(anchor, SystemTime::UNIX_EPOCH);

        let result = check_as_file(anchor, "test.md", "[a](README.md)\n", MD057Config::default());

        assert!(result.is_empty(), "Expected no warning. Got: {result:?}");
    }
}

#[cfg(test)]
mod cached_position_tests {
    use super::*;
    use crate::config::MarkdownFlavor;

    #[test]
    fn cached_positions_preserve_scalar_line_boundary_semantics() {
        for content in [
            String::new(),
            "\r\n".to_string(),
            format!("{}\r\n{}\n", "é日本🙂 ".repeat(130), "é\t".repeat(300)),
            format!("{}\r", "é日本🙂 ".repeat(130)),
        ] {
            let ctx = LintContext::new(&content, MarkdownFlavor::Standard, None);
            let mut positions = SourcePositions::new(&content, &ctx.lines);
            for offset in (0..=content.len() + 3).rev().chain([usize::MAX, 0]) {
                assert_eq!(
                    MD057ExistingRelativeLinks::diagnostic_position(&ctx, &mut positions, offset),
                    ctx.offset_to_line_col(offset),
                    "offset {offset}"
                );
            }
        }
    }

    #[test]
    fn warning_and_fix_ranges_keep_unicode_source_coordinates() {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path().join("sub");
        std::fs::create_dir(&base).unwrap();
        std::fs::write(base.join("target.md"), "target").unwrap();
        let source = base.join("page.md");
        std::fs::write(&source, "source").unwrap();
        let config = MD057Config {
            absolute_links: AbsoluteLinksOption::Warn,
            compact_paths: true,
            self_referential_links: true,
            ..Default::default()
        };
        let rule = MD057ExistingRelativeLinks::from_config_struct(config).with_path(&base);
        for flavor in [MarkdownFlavor::Standard, MarkdownFlavor::MkDocs, MarkdownFlavor::MDX] {
            for newline in ["\n", "\r\n"] {
                let prefix = "é日本🙂 ".repeat(150);
                let content = format!(
                    "[{}]: missing.md{newline}{newline}{prefix}[missing](missing.md) [abs](/missing.md) [compact](../sub/target.md#part) [self](page.md#part){newline}[wrapped{newline}{prefix}label](missing.md)",
                    "é".repeat(300)
                );
                let ctx = LintContext::new(&content, flavor, Some(source.clone()));
                let warnings = rule.check(&ctx).unwrap();
                let destinations: Vec<_> = ctx.body_link_destinations().collect();
                assert_eq!(destinations.len(), 5);
                assert_eq!(warnings.len(), 6);
                for (warning, destination) in warnings.iter().zip(destinations) {
                    let (line, column) = ctx.offset_to_line_col(destination.url_range.start);
                    let fix_range = destination
                        .fix_range
                        .clone()
                        .expect("every destination here is located");
                    let end = if warning.fix.is_some() {
                        fix_range.end
                    } else {
                        destination.url_range.end
                    };
                    assert_eq!(
                        (warning.line, warning.column, warning.end_line, warning.end_column),
                        (line, column, line, ctx.offset_to_line_col(end).1)
                    );
                    if let Some(fix) = &warning.fix {
                        assert_eq!(fix.range, fix_range);
                        assert_eq!(
                            fix.replacement,
                            if destination.url == "page.md" {
                                "#part"
                            } else {
                                "target.md#part"
                            }
                        );
                    }
                }
                let definition = ctx.body_reference_definitions().next().unwrap();
                let range = definition.destination.clone().unwrap();
                let (line, column) = ctx.offset_to_line_col(range.start);
                let warning = warnings.last().unwrap();
                assert_eq!(
                    (warning.line, warning.column, warning.end_line, warning.end_column),
                    (line, column, line, column + definition.url.chars().count())
                );
            }
        }
    }
}

#[cfg(test)]
mod ignore_patterns_tests {
    use super::self_referential_links_tests::check_as_file;
    use super::*;
    use tempfile::tempdir;

    fn with_ignore_patterns(patterns: &[&str]) -> MD057Config {
        MD057Config {
            ignore_patterns: patterns.iter().map(|p| (*p).to_string()).collect(),
            ..Default::default()
        }
    }

    const TABLEAU: &str = r"^\$(site|ref):";

    #[test]
    fn ignore_patterns_skip_matching_inline_links_images_and_definitions() {
        let temp_dir = tempdir().unwrap();
        let content = "[a]($site:posts/index.html)\n\n[b]($ref:2024-01-20-second-post.md#top)\n\n![c]($site:img/x.png)\n\n[d][ref]\n\n[ref]: $ref:other.md\n";

        let without = check_as_file(temp_dir.path(), "test.md", content, MD057Config::default());
        assert_eq!(
            without.len(),
            4,
            "Every destination is missing by default. Got: {without:?}"
        );

        let with = check_as_file(temp_dir.path(), "test.md", content, with_ignore_patterns(&[TABLEAU]));
        assert!(with.is_empty(), "Matching destinations are skipped. Got: {with:?}");
    }

    #[test]
    fn ignore_patterns_still_report_non_matching_links() {
        let temp_dir = tempdir().unwrap();
        let content = "[a]($site:posts/index.html)\n\n[b](missing.md)\n\n[c]($other:x.md)\n";
        let result = check_as_file(temp_dir.path(), "test.md", content, with_ignore_patterns(&[TABLEAU]));

        assert_eq!(result.len(), 2, "Only the non-matching links remain. Got: {result:?}");
        assert!(result[0].message.contains("missing.md"));
        assert!(result[1].message.contains("$other:x.md"));
    }

    #[test]
    fn ignore_patterns_match_the_destination_with_its_fragment_and_query() {
        let temp_dir = tempdir().unwrap();
        let content = "[a](gone.md#section)\n\n[b](gone.md?raw=true)\n";

        let fragment = check_as_file(
            temp_dir.path(),
            "test.md",
            content,
            with_ignore_patterns(&[r"\.md#section$"]),
        );
        assert_eq!(fragment.len(), 1, "Only the fragment link matches. Got: {fragment:?}");
        assert!(fragment[0].message.contains("gone.md?raw=true"));

        let query = check_as_file(
            temp_dir.path(),
            "test.md",
            content,
            with_ignore_patterns(&[r"\?raw=true$"]),
        );
        assert_eq!(query.len(), 1, "Only the query link matches. Got: {query:?}");
    }

    #[test]
    fn ignore_patterns_match_before_percent_decoding() {
        let temp_dir = tempdir().unwrap();
        let content = "[a](my%20file.md)\n";

        let encoded = check_as_file(
            temp_dir.path(),
            "test.md",
            content,
            with_ignore_patterns(&["my%20file"]),
        );
        assert!(encoded.is_empty(), "The written form matches. Got: {encoded:?}");

        let decoded = check_as_file(temp_dir.path(), "test.md", content, with_ignore_patterns(&["my file"]));
        assert_eq!(decoded.len(), 1, "The decoded form does not. Got: {decoded:?}");
    }

    #[test]
    fn ignore_patterns_apply_to_frontmatter_and_html_comment_links() {
        let temp_dir = tempdir().unwrap();
        let content =
            "---\ntemplate: ./$ref:a.md\nother: ./gone.md\n---\n\n<!-- [x](./$ref:b.md) [y](./gone2.md) -->\n";
        let config = MD057Config {
            check_frontmatter: true,
            html_comments: true,
            ignore_patterns: vec![r"\$ref:".to_string()],
            ..Default::default()
        };
        let result = check_as_file(temp_dir.path(), "test.md", content, config);

        assert_eq!(result.len(), 2, "Only the non-matching ones remain. Got: {result:?}");
        let messages: Vec<&str> = result.iter().map(|w| w.message.as_str()).collect();
        assert!(messages.iter().any(|m| m.contains("./gone.md")), "Got: {messages:?}");
        assert!(messages.iter().any(|m| m.contains("./gone2.md")), "Got: {messages:?}");
    }

    #[test]
    fn an_invalid_ignore_pattern_is_skipped_and_valid_ones_still_apply() {
        let temp_dir = tempdir().unwrap();
        let content = "[a]($site:x.md)\n\n[b](missing.md)\n";
        let result = check_as_file(
            temp_dir.path(),
            "test.md",
            content,
            with_ignore_patterns(&["[", TABLEAU]),
        );

        assert_eq!(result.len(), 1, "The invalid pattern hides nothing. Got: {result:?}");
        assert!(result[0].message.contains("missing.md"));
    }

    #[test]
    fn ignore_patterns_is_read_from_config() {
        let config: MD057Config = toml::from_str(r"ignore-patterns = ['^\$ref:']").unwrap();
        assert_eq!(config.ignore_patterns, vec![r"^\$ref:".to_string()]);
        assert!(MD057Config::default().ignore_patterns.is_empty());
    }
}
