//! MkDocs and Zensical projects: which Markdown files a site builds as pages.
//!
//! A site is configured by `zensical.toml`, `mkdocs.yml` or `mkdocs.yaml`, and
//! builds the Markdown files under its `docs_dir` with Python-Markdown. The
//! nearest site config above a file decides: the first directory on the way up
//! that holds any of the three names is the project, and the first existing
//! name in that order is its config (the order Zensical reads them in).
//!
//! `docs_dir` is accepted where the tool reading the config accepts it:
//!
//! - `zensical.toml` (Zensical only): a non-empty relative path whose resolved
//!   directory lies inside the config file's directory.
//! - `mkdocs.yml` (MkDocs, or Zensical reading MkDocs' format): any path,
//!   absolute or with `..` (MkDocs takes both), resolved against the config
//!   file's directory, except that directory itself. An empty or null value
//!   means the default, `docs`. `INHERIT` and the `!ENV` tag are followed as
//!   MkDocs follows them: the `INHERIT` chain is read and validated even when
//!   the child sets `docs_dir`, and an environment value is typed the way YAML
//!   types a plain scalar, so `5` or `yes` is not a path.
//!
//! A file is a page when the path it was named by lies under the docs directory
//! as written, or the path it resolves to lies under the resolved docs
//! directory, so a page reached through a symlink inside the site counts.
//! MkDocs follows directory symlinks below the docs directory and Zensical
//! does not, so for a Zensical site only a symlink to a file leads to a page.
//!
//! A docs directory that does not exist yields no project and no complaint: the
//! site cannot build, and a stray config is not evidence of one. That answer is
//! re-checked when the directory appears, for the site and for each file looked
//! up, so a site set up config first still has its pages found without a cache
//! reset. A config that cannot be read or parsed, or whose `docs_dir` the tool
//! would reject, is a [`SiteLookup::Invalid`] the caller reports.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, OnceLock};

use regex::Regex;
use serde::Deserialize;
use serde_saphyr::{Spanned, Tagged};

use crate::utils::upward_walk::UpwardWalk;

#[cfg(test)]
thread_local! {
    static ANCESTOR_PROBES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn enclosing_repository_marker(above: &Path) -> bool {
    #[cfg(test)]
    ANCESTOR_PROBES.set(ANCESTOR_PROBES.get() + 1);
    above.join(".git").exists()
}

/// Directory lookups and outer-site symlink searches cross the same roots.
/// Share one ancestor scan per root without holding the map lock during I/O.
#[derive(Debug, Default)]
struct RepositoryNesting(Mutex<HashMap<PathBuf, Arc<OnceLock<bool>>>>);

impl RepositoryNesting {
    fn is_nested(&self, root: &Path, scan: impl FnOnce(&Path) -> bool) -> bool {
        let Some(parent) = root.parent() else {
            return false;
        };
        let result = {
            let mut cache = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            cache.entry(root.to_path_buf()).or_default().clone()
        };
        *result.get_or_init(|| scan(parent))
    }
}

/// The walk a site lookup from `dir` takes: up to the root of the outermost
/// repository around it, and up to the home directory at most. A submodule
/// or a checkout nested in a repository belongs to the site of the
/// repository around it, which MkDocs builds it as part of, whatever git
/// makes of it.
fn site_walk(dir: &Path, home: Option<&Path>, nesting: &RepositoryNesting) -> impl Iterator<Item = PathBuf> {
    // Inclusive: a site whose root is the home directory (a CI checkout with
    // HOME pointed at it) is still found, and nothing above is probed.
    let bounded = move |start: &Path| {
        let walk = UpwardWalk::new(start);
        match home {
            Some(home) => walk.stop_at(home),
            None => walk,
        }
    };
    let mut walk = bounded(dir);
    let mut repository_root: Option<PathBuf> = None;
    std::iter::from_fn(move || {
        // Whether a repository encloses the one whose root the walk yielded
        // is asked only when the walk goes on, which a lookup that finds its
        // site there, or a cached one below, never does.
        if let Some(root) = repository_root.take()
            && !nesting.is_nested(&root, |parent| {
                bounded(parent).any(|above| enclosing_repository_marker(&above))
            })
        {
            return None;
        }
        let current = walk.next()?;
        if walk.stop_reason().is_none() && current.join(".git").exists() {
            repository_root = Some(current.clone());
        }
        Some(current)
    })
}

/// The home directory, canonical where it exists.
fn canonical_home() -> Option<PathBuf> {
    let home = crate::config::user_paths::process_home_path()?;
    Some(home.canonicalize().unwrap_or(home))
}

/// Whether a watcher should leave `dir` alone: the home directory and the
/// filesystem root. A site config there is a user's or the system's file
/// rather than a site's, and a subscription to either streams every change
/// below it on platforms that watch recursively.
pub fn too_broad_to_watch(dir: &Path) -> bool {
    dir.parent().is_none() || canonical_home().as_deref() == Some(dir)
}

/// The directories a site lookup from `dir` probes for a site config, nearest
/// first, for a watcher to notice a site config created later: all of them
/// but those [`too_broad_to_watch`]. A lookup that no repository or home
/// directory bounds climbs into system directories, each of which streams
/// every change below it, so it yields nothing.
pub fn site_search_dirs(dir: &Path) -> Vec<PathBuf> {
    let home = canonical_home();
    let walk: Vec<PathBuf> = site_walk(dir, home.as_deref(), &RepositoryNesting::default()).collect();
    if walk.last().is_none_or(|last| last.parent().is_none()) {
        return Vec::new();
    }
    walk.into_iter()
        .filter(|current| home.as_deref() != Some(current.as_path()))
        .collect()
}

/// Site config file names, in the order a directory is probed.
pub const SITE_CONFIG_FILES: [&str; 3] = ["zensical.toml", "mkdocs.yml", "mkdocs.yaml"];

/// Whether a change to a file of this name can change a site lookup: a name
/// of [`SITE_CONFIG_FILES`] in any case, since on a case-insensitive
/// filesystem the lookup, and MkDocs, open `MKDOCS.yml` as `mkdocs.yml`.
pub fn is_site_config_name(name: &str) -> bool {
    SITE_CONFIG_FILES
        .iter()
        .any(|site_config| site_config.eq_ignore_ascii_case(name))
}

/// File name endings MkDocs builds as pages. Case-sensitive, as MkDocs matches them.
pub const PAGE_SUFFIXES: [&str; 5] = [".markdown", ".mdown", ".mkdn", ".mkd", ".md"];

/// File name endings Zensical builds as pages; it copies the rest of
/// [`PAGE_SUFFIXES`] as assets.
pub const ZENSICAL_PAGE_SUFFIXES: [&str; 1] = [".md"];

/// `INHERIT` chains deeper than this are treated as a cycle.
const MAX_INHERIT_DEPTH: usize = 32;

/// The most symlinks [`link_chain`] follows, the limit Linux puts on
/// resolving one path.
const MAX_LINK_HOPS: usize = 40;

/// The YAML core schema's string tag, which leaves the value a plain string.
const YAML_STR_TAG: &str = "tag:yaml.org,2002:str";
const YAML_NULL_TAG: &str = "tag:yaml.org,2002:null";

/// Which format a site config is written in, and so which rules its `docs_dir` follows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SiteConfigKind {
    /// `zensical.toml`.
    Zensical,
    /// `mkdocs.yml` or `mkdocs.yaml`.
    MkDocs,
}

impl SiteConfigKind {
    fn for_file_name(name: &str) -> Self {
        if name == "zensical.toml" {
            Self::Zensical
        } else {
            Self::MkDocs
        }
    }

    /// The file name endings this kind of site builds as pages.
    fn page_suffixes(self) -> &'static [&'static str] {
        match self {
            Self::Zensical => &ZENSICAL_PAGE_SUFFIXES,
            Self::MkDocs => &PAGE_SUFFIXES,
        }
    }

    /// Whether `path`'s file name ends in a suffix this kind of site builds as a page.
    fn is_page_name(self, path: &Path) -> bool {
        has_suffix(path, self.page_suffixes())
    }
}

/// A site and the directory of Markdown sources it builds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocsProject {
    /// The site config file, as found by the walk.
    pub config_file: PathBuf,
    pub kind: SiteConfigKind,
    /// The docs directory, canonical.
    pub docs_dir: PathBuf,
    /// The docs directory as the config names it, absolute with `.` and `..`
    /// resolved lexically and symlinks kept: the path the site's build walks.
    pub named_docs_dir: PathBuf,
}

impl DocsProject {
    /// Whether the site builds a file as a page. `named` is the file's absolute
    /// path with symlinks kept, `resolved` the same file resolved the way
    /// [`crate::discovery::resolve_for_matching`] resolves it.
    ///
    /// MkDocs follows symlinks while it walks the docs directory, so a file it
    /// reaches through one is a page under the name it has there: a page by
    /// either spelling is a page. Zensical skips directory symlinks below the
    /// docs directory, so a name that passes through one is no page of it.
    pub fn builds_page(&self, named: &Path, resolved: &Path) -> bool {
        (self.kind.is_page_name(named)
            && named.starts_with(&self.named_docs_dir)
            && !(self.kind == SiteConfigKind::Zensical && passes_through_dir_link(&self.named_docs_dir, named)))
            || (self.kind.is_page_name(resolved) && resolved.starts_with(&self.docs_dir))
    }

    /// Whether the walk of the docs directory enters a directory symlink.
    fn follows_dir_links(&self) -> bool {
        self.kind == SiteConfigKind::MkDocs
    }
}

/// Whether a directory between `docs_dir` and the file `named` below it is a
/// symlink.
fn passes_through_dir_link(docs_dir: &Path, named: &Path) -> bool {
    let Some(between) = named.parent().and_then(|dir| dir.strip_prefix(docs_dir).ok()) else {
        return false;
    };
    let mut dir = docs_dir.to_path_buf();
    between.components().any(|component| {
        dir.push(component);
        dir.symlink_metadata().is_ok_and(|meta| meta.file_type().is_symlink())
    })
}

fn has_suffix(path: &Path, suffixes: &[&str]) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| suffixes.iter().any(|suffix| name.ends_with(suffix)))
}

/// The site, if any, that governs a directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SiteLookup {
    /// No site config above the directory, or the nearest one's docs directory
    /// does not exist.
    None,
    Project(Arc<DocsProject>),
    /// The nearest site config cannot be used: unreadable, unparsable, or with a
    /// `docs_dir` its tool would reject.
    Invalid {
        config_file: PathBuf,
        message: String,
    },
}

/// Site lookups, cached per directory.
///
/// Owned by the `Config` that consults it, so a configuration reload starts
/// from a clean cache. A long-lived configuration (a language server, watch
/// mode) is reloaded when a file in [`Self::sources`] changes or a site
/// config appears.
#[derive(Debug, Default)]
pub struct DocsProjects {
    nesting: RepositoryNesting,
    by_dir: Mutex<HashMap<PathBuf, Cached<SiteLookup>>>,
    by_file: Mutex<HashMap<PathBuf, Cached<FileLookup>>>,
    /// Per site config, the pages its docs directory reaches through symlinks.
    linked_pages: Mutex<HashMap<PathBuf, Arc<LinkedPages>>>,
    sources: Mutex<BTreeSet<PathBuf>>,
    home: OnceLock<Option<PathBuf>>,
}

/// The pages a docs directory reaches through symlinks, by resolved path:
/// the files the walk found, and the directories it entered through a link,
/// so that a page created in one of those later is one too.
#[derive(Debug, Default)]
struct LinkedPages {
    files: HashSet<PathBuf>,
    dirs: Vec<PathBuf>,
}

impl LinkedPages {
    fn contains(&self, kind: SiteConfigKind, resolved: &Path) -> bool {
        self.files.contains(resolved)
            || (kind.is_page_name(resolved) && self.dirs.iter().any(|dir| resolved.starts_with(dir)))
    }
}

/// A cached answer, and the docs directories it found missing: it holds only
/// until one of them appears.
#[derive(Debug, Clone)]
struct Cached<T> {
    value: T,
    missing_docs: Vec<PathBuf>,
}

impl<T> Cached<T> {
    fn is_current(&self) -> bool {
        self.missing_docs.iter().all(|docs| !docs.is_dir())
    }
}

/// The site governing a file, and whether it builds the file as a page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileLookup {
    pub site: SiteLookup,
    pub is_page: bool,
}

impl DocsProjects {
    /// The site governing `file`, an existing file or one not written yet.
    /// Cached by the path as given: flavor resolution asks about the same file
    /// many times per run.
    ///
    /// The site is looked for above the file's path as named, symlinks kept,
    /// since that is where a build that reaches the file through a symlink
    /// finds it. When that path is no page and resolving its symlinks leads
    /// elsewhere, the site above the resolved path is asked too.
    ///
    /// A file named outside the docs directory is still a page when a symlink
    /// in the docs directory leads to it, as a `docs/index.md` that links to
    /// the `README.md` beside the site config does: rumdl names every file by
    /// its resolved path, and MkDocs builds that one.
    ///
    /// A file whose name is no page name, as named or resolved, is no page of
    /// any site: no site config is read for it, and none can be reported. A
    /// file whose name only MkDocs builds, such as `.markdown`, is no page of
    /// a Zensical site, and that site's config is not reported for it either.
    pub fn for_file(&self, file: &Path) -> FileLookup {
        let hit = self
            .by_file
            .lock()
            .ok()
            .and_then(|cache| cache.get(file).filter(|hit| hit.is_current()).cloned());
        if let Some(hit) = hit {
            return hit.value;
        }
        let (lookup, missing_docs) = self.lookup_file(file);
        if let Ok(mut cache) = self.by_file.lock() {
            let cached = Cached {
                value: lookup.clone(),
                missing_docs,
            };
            cache.insert(file.to_path_buf(), cached);
        }
        lookup
    }

    /// [`Self::for_file`] for a file a run names by its resolved path `file`
    /// but was given as each of `given`, paths through a symlink.
    ///
    /// A given path can lead to the file from a docs directory the resolved
    /// path is nowhere near, as a `docs/external.md` that links outside the
    /// site tree does, and under a page name the resolved path lacks; MkDocs
    /// builds that path as a page. With no such page, a site config of a given
    /// path that cannot be read is still reported: it may have made the file a
    /// page.
    pub fn for_file_given(&self, file: &Path, given: &[PathBuf]) -> FileLookup {
        let mut lookup = self.for_file(file);
        if !lookup.is_page {
            let given: Vec<FileLookup> = given.iter().map(|given| self.for_file(given)).collect();
            if let Some(page) = given.iter().find(|given| given.is_page) {
                lookup = page.clone();
            } else if !matches!(lookup.site, SiteLookup::Invalid { .. })
                && let Some(invalid) = given
                    .into_iter()
                    .find(|given| matches!(given.site, SiteLookup::Invalid { .. }))
            {
                lookup = invalid;
            }
        }
        lookup
    }

    /// The site governing `file` by its own path, as named and resolved, and
    /// the docs directories found missing on the way.
    fn lookup_file(&self, file: &Path) -> (FileLookup, Vec<PathBuf>) {
        let named = std::path::absolute(file).unwrap_or_else(|_| file.to_path_buf());
        let named = crate::workspace_index::normalize_relative_path(&named);
        let resolved = crate::discovery::resolve_for_matching(file);
        // A file under no page name is looked up all the same: a symlink with
        // a page name in a docs directory can still lead to it.
        let mut missing_docs = Vec::new();
        let mut lookup_above = |path: &Path| {
            let site = match path.parent() {
                Some(dir) => self.site_for_dir(dir),
                None => Cached {
                    value: SiteLookup::None,
                    missing_docs: Vec::new(),
                },
            };
            missing_docs.extend(site.missing_docs);
            let is_page = matches!(&site.value, SiteLookup::Project(project) if project.builds_page(&named, &resolved));
            FileLookup {
                site: site.value,
                is_page,
            }
        };
        let mut lookup = lookup_above(&named);
        if !lookup.is_page && named.parent() != resolved.parent() {
            let other = lookup_above(&resolved);
            if other.is_page || lookup.site == SiteLookup::None {
                lookup = other;
            }
        }
        // A site that does not build this file name as a page has nothing to
        // say about it, also when its config cannot be read.
        if let SiteLookup::Invalid { config_file, .. } = &lookup.site
            && let Some(kind) = config_file
                .file_name()
                .and_then(|name| name.to_str())
                .map(SiteConfigKind::for_file_name)
            && !kind.is_page_name(&named)
            && !kind.is_page_name(&resolved)
        {
            lookup.site = SiteLookup::None;
        }
        if !lookup.is_page
            && let SiteLookup::Project(project) = &lookup.site
        {
            lookup.is_page = self.pages_through_links(project).contains(project.kind, &resolved);
        }
        // A symlink in the docs directory of a site further up can lead to the
        // file past a nearer site that does not build it, or that builds
        // nothing, and MkDocs building that outer site builds it as a page.
        // Such a link leads into its own site's directory tree, so the outer
        // sites are those of the directories above the file, as far as a
        // lookup walks: not past the outermost repository root or the home
        // directory.
        if !lookup.is_page
            && let Some(dir) = resolved.parent()
        {
            let home = self
                .home
                .get_or_init(crate::config::user_paths::process_home_path)
                .clone();
            let mut asked = None;
            for dir in site_walk(dir, home.as_deref(), &self.nesting) {
                let outer = self.site_for_dir(&dir);
                missing_docs.extend(outer.missing_docs);
                let SiteLookup::Project(project) = &outer.value else {
                    continue;
                };
                if asked.as_ref() == Some(&project.config_file) {
                    continue;
                }
                asked = Some(project.config_file.clone());
                if self.pages_through_links(project).contains(project.kind, &resolved) {
                    lookup = FileLookup {
                        site: outer.value.clone(),
                        is_page: true,
                    };
                    break;
                }
            }
        }
        (lookup, missing_docs)
    }

    /// The resolved paths of the pages `project` reaches through a symlink in
    /// its docs directory, walked once per site.
    fn pages_through_links(&self, project: &DocsProject) -> Arc<LinkedPages> {
        if let Some(hit) = self
            .linked_pages
            .lock()
            .ok()
            .and_then(|cache| cache.get(&project.config_file).cloned())
        {
            return hit;
        }
        let (pages, links) = walk_pages_through_links(project);
        let pages = Arc::new(pages);
        // Removing or replacing a link the walk met changes which files it
        // leads to, so each link is watched like a site config.
        if let Ok(mut sources) = self.sources.lock() {
            sources.extend(links);
        }
        if let Ok(mut cache) = self.linked_pages.lock() {
            cache.insert(project.config_file.clone(), Arc::clone(&pages));
        }
        pages
    }

    /// The site governing the directory `dir`.
    pub fn for_dir(&self, dir: &Path) -> SiteLookup {
        self.site_for_dir(dir).value
    }

    /// [`Self::for_dir`], with the docs directory it found missing.
    fn site_for_dir(&self, dir: &Path) -> Cached<SiteLookup> {
        if let Some(hit) = self.cached(dir) {
            return hit;
        }
        let home = self
            .home
            .get_or_init(crate::config::user_paths::process_home_path)
            .clone();
        let walk = site_walk(dir, home.as_deref(), &self.nesting);
        let mut visited = Vec::new();
        let mut site = Cached {
            value: SiteLookup::None,
            missing_docs: Vec::new(),
        };
        for current in walk {
            if let Some(hit) = self.cached(&current) {
                site = hit;
                break;
            }
            visited.push(current.clone());
            if let Some(config_file) = site_config_in(&current) {
                let loaded = load_site(&config_file);
                if let Ok(mut sources) = self.sources.lock() {
                    sources.extend(loaded.sources);
                    // Pointing a link on the way elsewhere, or creating what a
                    // dangling one leads to, changes the choice.
                    for name in SITE_CONFIG_FILES {
                        sources.extend(link_chain(&current.join(name)));
                    }
                }
                site = loaded.site;
                break;
            }
        }
        // Every directory passed on the way has the same nearest site.
        if let Ok(mut cache) = self.by_dir.lock() {
            for visited_dir in visited {
                cache.insert(visited_dir, site.clone());
            }
        }
        site
    }

    /// Every site config file the lookups so far have read, `INHERIT` parents
    /// included, canonical, and every symlink a walk of a docs directory met,
    /// by its own name with its directory resolved: the files whose change
    /// can change an answer.
    pub fn sources(&self) -> BTreeSet<PathBuf> {
        self.sources.lock().map_or_default(|sources| sources.clone())
    }

    /// The cached lookup for `dir`, unless the docs directory it found missing
    /// has appeared since.
    fn cached(&self, dir: &Path) -> Option<Cached<SiteLookup>> {
        self.by_dir
            .lock()
            .ok()?
            .get(dir)
            .filter(|site| site.is_current())
            .cloned()
    }
}

/// The pages in `project`'s docs directory that the walk reaches through a
/// symlink, to a file or to a directory above it, and the [`link_name`] of
/// every symlink the walk meets. The walk follows
/// directory symlinks when the site's tool does (MkDocs, not Zensical), and
/// enters each directory once.
fn walk_pages_through_links(project: &DocsProject) -> (LinkedPages, Vec<PathBuf>) {
    let mut pages = LinkedPages::default();
    let mut links = Vec::new();
    let mut entered = HashSet::new();
    // Each directory is entered once, by its resolved path, so a symlink
    // cycle ends. Only the docs directory and symlink targets are resolved:
    // a plain subdirectory's resolved path is its parent's plus its name.
    let Ok(docs_real) = project.named_docs_dir.canonicalize() else {
        return (pages, links);
    };
    let mut pending = vec![(project.named_docs_dir.clone(), docs_real, false)];
    while let Some((dir, real, through_link)) = pending.pop() {
        if !entered.insert(real.clone()) {
            continue;
        }
        if through_link {
            pages.dirs.push(identity(&dir));
        }
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for entry in entries.flatten() {
            let Ok(file_type) = entry.file_type() else { continue };
            let path = entry.path();
            let is_link = file_type.is_symlink();
            if is_link {
                // Each link of a chain counts, as does a missing end: pointing
                // one elsewhere, or creating the end, changes where it leads.
                links.push(link_name(&path));
                links.extend(link_chain(&path).into_iter().filter(|name| {
                    name.symlink_metadata()
                        .map_or(true, |meta| meta.file_type().is_symlink())
                }));
            }
            let is_dir = if is_link {
                std::fs::metadata(&path).is_ok_and(|target| target.is_dir())
            } else {
                file_type.is_dir()
            };
            if is_dir {
                if is_link && !project.follows_dir_links() {
                    continue;
                }
                let target = if is_link {
                    let Ok(target) = path.canonicalize() else { continue };
                    target
                } else {
                    real.join(entry.file_name())
                };
                pending.push((path, target, through_link || is_link));
            } else if (through_link || is_link) && project.kind.is_page_name(&path) {
                pages.files.insert(identity(&path));
            }
        }
    }
    (pages, links)
}

/// What reading one site config found, and which files it read to find it.
struct LoadedSite {
    site: Cached<SiteLookup>,
    sources: Vec<PathBuf>,
}

/// The site config in `dir`: the first name of [`SITE_CONFIG_FILES`] that is
/// a file, as MkDocs and Zensical choose it, else the first that is a symlink.
/// Neither tool can open a symlink that leads to no file, so a directory
/// whose site config is one holds a site that does not build.
fn site_config_in(dir: &Path) -> Option<PathBuf> {
    let candidates = SITE_CONFIG_FILES.map(|name| dir.join(name));
    candidates
        .iter()
        .find(|candidate| candidate.is_file())
        .or_else(|| candidates.iter().find(|candidate| candidate.is_symlink()))
        .cloned()
}

/// Read the site config at `config_file` and resolve its docs directory.
fn load_site(config_file: &Path) -> LoadedSite {
    let mut read = HashSet::new();
    let (lookup, missing_docs) = resolve_site(config_file, &mut read);
    LoadedSite {
        site: Cached {
            value: lookup,
            missing_docs: missing_docs.into_iter().collect(),
        },
        sources: read.into_iter().collect(),
    }
}

/// The site `config_file` configures, and the docs directory it names while
/// that does not exist. `read` collects the config files read on the way, and
/// the symlinks on the way to the docs directory.
fn resolve_site(config_file: &Path, read: &mut HashSet<PathBuf>) -> (SiteLookup, Option<PathBuf>) {
    let name = config_file.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    let kind = SiteConfigKind::for_file_name(name);
    let invalid = |message: String| {
        let lookup = SiteLookup::Invalid {
            config_file: config_file.to_path_buf(),
            message,
        };
        (lookup, None)
    };
    let docs_dir = match kind {
        SiteConfigKind::Zensical => {
            read.insert(identity(config_file));
            zensical_docs_dir(config_file).map(|value| value.map(|path| (DocsDirValue::Path(path), true)))
        }
        SiteConfigKind::MkDocs => mkdocs_docs_dir(
            config_file,
            config_file.parent().unwrap_or(Path::new("")),
            None,
            0,
            false,
            read,
        ),
    };
    let (docs_dir, quotable) = match docs_dir {
        Ok(None | Some((DocsDirValue::Default, _))) => ("docs".to_string(), true),
        Ok(Some((DocsDirValue::Path(value), quotable))) => (value, quotable),
        Ok(Some((DocsDirValue::NotAString, _))) => return invalid("docs_dir must be a string".to_string()),
        Err(message) => return invalid(message),
    };
    // The warning quotes the value only when the site config wrote it; one
    // from an environment variable or an inherited file is withheld.
    let shown = if quotable {
        format!("docs_dir `{docs_dir}`")
    } else {
        "docs_dir".to_string()
    };
    if docs_dir.is_empty() {
        return invalid("docs_dir must not be empty".to_string());
    }
    let Some(config_dir) = config_file.parent() else {
        return (SiteLookup::None, None);
    };
    if kind == SiteConfigKind::Zensical && Path::new(&docs_dir).is_absolute() {
        return invalid(format!("{shown} must be a relative path"));
    }
    // Zensical fails on any `..` in the path, even one that leads back inside.
    if kind == SiteConfigKind::Zensical && Path::new(&docs_dir).components().any(|c| c == Component::ParentDir) {
        return invalid(format!("{shown} must not contain `..`"));
    }
    let named_docs = config_dir.join(&docs_dir);
    let named_docs_dir = lexical_absolute(&named_docs);
    // MkDocs compares the two paths as written, before any symlink is resolved.
    if kind == SiteConfigKind::MkDocs && named_docs_dir == lexical_absolute(config_dir) {
        return invalid(format!(
            "{shown} must not be the directory that holds {name}; MkDocs needs a subdirectory"
        ));
    }
    // MkDocs checks the path as joined, so `link/..` follows the symlink, and
    // then builds the pages of that path with `..` resolved lexically.
    let missing = |docs: PathBuf| {
        log::debug!(
            "[docs-project] {}: the directory {shown} names does not exist",
            config_file.display()
        );
        (SiteLookup::None, Some(docs))
    };
    // Pointing a symlink on the way to the docs directory elsewhere moves the
    // pages, so it is watched like the config, also when it leads to nothing
    // yet.
    read.extend(linked_dirs(&named_docs_dir, config_dir));
    if !named_docs.is_dir() {
        return missing(named_docs);
    }
    let canonical_docs = match named_docs_dir.canonicalize() {
        Ok(canonical) if canonical.is_dir() => canonical,
        _ => return missing(named_docs_dir),
    };
    if kind == SiteConfigKind::Zensical {
        let inside = config_dir
            .canonicalize()
            .is_ok_and(|root| canonical_docs.starts_with(root));
        if !inside {
            return invalid(format!("{shown} must be within the project directory"));
        }
    }
    let docs_dir = crate::discovery::canonicalize_for_matching(&canonical_docs).unwrap_or(canonical_docs);
    let project = DocsProject {
        config_file: config_file.to_path_buf(),
        kind,
        docs_dir,
        named_docs_dir,
    };
    (SiteLookup::Project(Arc::new(project)), None)
}

/// `path` made absolute against the working directory, with `.` and `..`
/// resolved lexically and symlinks kept, as Python's `os.path.abspath` does.
fn lexical_absolute(path: &Path) -> PathBuf {
    let absolute = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    crate::workspace_index::normalize_relative_path(&absolute)
}

/// A config file's identity: the resolved form editors and watchers name it by.
fn identity(path: &Path) -> PathBuf {
    crate::discovery::resolve_for_matching(path)
}

/// A file's name: its directory resolved, the file name kept. For a symlink
/// this differs from the path the link resolves to, and it is the name a
/// change to the link itself, such as an atomic replacement, is reported
/// under.
fn link_name(path: &Path) -> PathBuf {
    match (path.parent(), path.file_name()) {
        (Some(dir), Some(name)) => {
            crate::discovery::canonicalize_for_matching(dir).map_or_else(|| path.to_path_buf(), |dir| dir.join(name))
        }
        _ => path.to_path_buf(),
    }
}

/// `docs_dir` from a `zensical.toml`: under `[project]`, or at the top level
/// when there is no such table. `None` when unset.
fn zensical_docs_dir(config_file: &Path) -> Result<Option<String>, String> {
    let content = std::fs::read_to_string(config_file).map_err(|e| format!("zensical.toml cannot be read: {e}"))?;
    let table: toml::Table =
        toml::from_str(&content).map_err(|e| format!("zensical.toml cannot be parsed: {}", e.message()))?;
    let settings = match table.get("project") {
        Some(toml::Value::Table(project)) => project,
        Some(_) => return Err("`project` must be a table".to_string()),
        None => &table,
    };
    match settings.get("docs_dir") {
        None => Ok(None),
        Some(toml::Value::String(value)) => Ok(Some(value.clone())),
        Some(_) => Err("docs_dir must be a string".to_string()),
    }
}

/// What a config sets `docs_dir` to.
#[derive(Debug, Clone, PartialEq, Eq)]
enum DocsDirValue {
    Path(String),
    /// Null, which MkDocs reads as the default, `docs`.
    Default,
    /// A number, boolean, date or other non-string value, which MkDocs rejects.
    NotAString,
}

/// A key as a YAML mapping holds it: left out, or set, null included.
/// `Option<T>` cannot tell the two apart, and MkDocs' `INHERIT` merge does: a
/// key the child leaves out comes from the parent, a null one does not. Nor
/// does it keep the tag of a null, which `!ENV null` needs.
#[derive(Debug, Default)]
enum Setting<T> {
    #[default]
    Absent,
    Set(T),
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Setting<T> {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        T::deserialize(deserializer).map(Setting::Set)
    }
}

/// A YAML node with its tag and where it was written.
type TaggedNode = Tagged<Spanned<YamlNode>>;

/// A YAML node reduced to what locating the docs directory needs, as
/// `serde_saphyr` types it. Its typing of plain scalars differs from PyYAML's
/// (`08` is a number to one and a string to the other), so a plain scalar is
/// typed again from its text (see [`YamlSource::type_untagged`]). The span
/// keeps the text a typed scalar was written as, which `!ENV` reads as a
/// variable name.
#[derive(Debug, Clone)]
enum YamlNode {
    Str(String),
    Null,
    /// The items keep their tags: an `!ENV` default is resolved like a value.
    Seq(Vec<TaggedNode>),
    Map,
    /// A boolean or number.
    Other,
}

/// The text of a parsed `mkdocs.yml`, with where its plain scalars start: the
/// only scalars PyYAML's implicit resolvers type, as quoted and block scalars
/// stay strings.
struct YamlSource<'a> {
    text: &'a str,
    plain: HashSet<usize>,
}

impl<'a> YamlSource<'a> {
    /// `text` must have parsed, so the event stream holds no error.
    fn new(text: &'a str) -> Self {
        use serde_saphyr::granit_parser::{Event, Parser, ScalarStyle};
        let plain = Parser::new_from_str(text)
            .map_while(Result::ok)
            .filter_map(|(event, span)| match event {
                Event::Scalar(_, ScalarStyle::Plain, _, _) => span.start.byte_offset(),
                _ => None,
            })
            .collect();
        Self { text, plain }
    }

    /// A node without a tag, typed as MkDocs types it: a plain scalar as
    /// [`type_plain_scalar`] does, any other scalar as the string it reads.
    fn type_untagged(&self, node: &Spanned<YamlNode>) -> DocsDirValue {
        let plain = node
            .defined
            .span()
            .byte_offset()
            .and_then(|offset| usize::try_from(offset).ok())
            .is_some_and(|offset| self.plain.contains(&offset));
        match &node.value {
            YamlNode::Null => DocsDirValue::Default,
            YamlNode::Seq(_) | YamlNode::Map => DocsDirValue::NotAString,
            YamlNode::Str(value) if !plain => DocsDirValue::Path(value.clone()),
            YamlNode::Str(_) | YamlNode::Other => {
                scalar_text(node, self.text).map_or(DocsDirValue::NotAString, |text| type_plain_scalar(&text))
            }
        }
    }
}

impl<'de> Deserialize<'de> for YamlNode {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct NodeVisitor;
        impl<'de> serde::de::Visitor<'de> for NodeVisitor {
            type Value = YamlNode;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("a YAML node")
            }
            fn visit_str<E>(self, value: &str) -> Result<YamlNode, E> {
                Ok(YamlNode::Str(value.to_string()))
            }
            fn visit_bool<E>(self, _: bool) -> Result<YamlNode, E> {
                Ok(YamlNode::Other)
            }
            fn visit_i64<E>(self, _: i64) -> Result<YamlNode, E> {
                Ok(YamlNode::Other)
            }
            fn visit_u64<E>(self, _: u64) -> Result<YamlNode, E> {
                Ok(YamlNode::Other)
            }
            fn visit_i128<E>(self, _: i128) -> Result<YamlNode, E> {
                Ok(YamlNode::Other)
            }
            fn visit_u128<E>(self, _: u128) -> Result<YamlNode, E> {
                Ok(YamlNode::Other)
            }
            fn visit_f64<E>(self, _: f64) -> Result<YamlNode, E> {
                Ok(YamlNode::Other)
            }
            fn visit_unit<E>(self) -> Result<YamlNode, E> {
                Ok(YamlNode::Null)
            }
            fn visit_none<E>(self) -> Result<YamlNode, E> {
                Ok(YamlNode::Null)
            }
            fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut seq: A) -> Result<YamlNode, A::Error> {
                let mut items = Vec::new();
                while let Some(item) = seq.next_element()? {
                    items.push(item);
                }
                Ok(YamlNode::Seq(items))
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(self, mut map: A) -> Result<YamlNode, A::Error> {
                use serde::de::IgnoredAny;
                while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
                Ok(YamlNode::Map)
            }
        }
        deserializer.deserialize_any(NodeVisitor)
    }
}

/// The two keys of a `mkdocs.yml` that locate the docs directory.
#[derive(Deserialize)]
struct MkDocsKeys {
    #[serde(rename = "INHERIT", default = "Setting::default")]
    inherit: Setting<TaggedNode>,
    #[serde(default = "Setting::default")]
    docs_dir: Setting<TaggedNode>,
}

/// Parsing options for a `mkdocs.yml`: `.inf` is a number rather than an
/// error, and a key repeated in a mapping takes its last value, as PyYAML
/// gives MkDocs.
fn mkdocs_yaml_options() -> serde_saphyr::Options {
    serde_saphyr::options! {
        non_finite_float_policy: serde_saphyr::NonFiniteFloatPolicy::PassThrough,
        duplicate_keys: serde_saphyr::DuplicateKeyPolicy::LastWins,
    }
}

/// `docs_dir` from a `mkdocs.yml`, as MkDocs merges it over the `INHERIT`
/// chain: the value of the nearest file that sets the key, `None` when none
/// does, and whether a warning may quote it. Every file of the chain must exist
/// and parse, as MkDocs requires, even past the one that decides. `seen`
/// collects the files of the chain, each inherited one also by its
/// [`link_name`]; `depth` counts the files before this one, and `decided` is
/// whether one of them set `docs_dir`, which then overrides this file's.
/// `site_dir` is the site config's directory, which `!relative $config_dir`
/// names in every file of the chain.
///
/// `reference` is `None` for the site config itself and, for an inherited
/// file, how its warnings name it. Like a file reached through `extends`, an
/// inherited file is named by the reference as written, and only when the site
/// config wrote it; its text, and every value an environment variable
/// supplied, stays out of the warning.
fn mkdocs_docs_dir(
    config_file: &Path,
    site_dir: &Path,
    reference: Option<&str>,
    depth: usize,
    decided: bool,
    seen: &mut HashSet<PathBuf>,
) -> Result<Option<(DocsDirValue, bool)>, String> {
    if !seen.insert(identity(config_file)) || depth > MAX_INHERIT_DEPTH {
        return Err("INHERIT forms a cycle".to_string());
    }
    let quotable = reference.is_none();
    let in_file = |message: String| match reference {
        None => message,
        Some(reference) => format!("inherited config {reference}: {message}"),
    };
    let content = read_yaml_text(config_file).map_err(|e| match reference {
        None => format!(
            "{} cannot be read: {e}",
            config_file.file_name().unwrap_or_default().display()
        ),
        Some(reference) => format!("inherited config {reference} cannot be read: {e}"),
    })?;
    // A null document sets no key, as PyYAML's `None` merges for MkDocs.
    let keys = serde_saphyr::from_str_with_options::<Option<MkDocsKeys>>(&content, mkdocs_yaml_options())
        .map_err(|e| {
            let message = e.to_string();
            let first_line = message.lines().next().unwrap_or_default().trim_start_matches("error: ");
            match reference {
                None => format!(
                    "{} cannot be parsed: {first_line}",
                    config_file.file_name().unwrap_or_default().display()
                ),
                Some(reference) => format!("inherited config {reference} cannot be parsed"),
            }
        })?
        .unwrap_or(MkDocsKeys {
            inherit: Setting::Absent,
            docs_dir: Setting::Absent,
        });
    let source = YamlSource::new(&content);
    let docs_dir = match keys.docs_dir {
        Setting::Absent => None,
        // An overridden value is never used, so it fails only the way MkDocs
        // fails while loading the file: on an `!ENV` name that is no scalar,
        // not on its default or on a tag such as `!relative`, which only
        // Python can evaluate.
        Setting::Set(Tagged(node, tag)) if decided => {
            if tag.as_deref() == Some("!ENV") {
                env_names(&node, &source, "docs_dir").map_err(in_file)?;
            }
            None
        }
        Setting::Set(node) => {
            let (value, written) = resolve_node(node, &source, "docs_dir", quotable).map_err(in_file)?;
            (!decided).then_some((value, quotable && written))
        }
    };
    let must_be_a_string = || in_file("INHERIT must be a string".to_string());
    // The path, and how the file wrote it when it did.
    let (parent, written) = match keys.inherit {
        Setting::Absent => return Ok(docs_dir),
        Setting::Set(node) => inherit_parent(node, &source, site_dir, quotable)
            .map_err(in_file)?
            .ok_or_else(must_be_a_string)?,
    };
    let parent_reference = match written {
        Some(text) if quotable => format!("`{text}`"),
        _ => crate::config::WITHHELD.to_string(),
    };
    // MkDocs joins and normalizes the path as written, so `..` climbs out of
    // the name, not out of whatever a symlink points at.
    let base = config_file.parent().unwrap_or(Path::new(""));
    let parent_file = crate::workspace_index::normalize_relative_path(&base.join(&parent));
    if !parent_file.is_file() {
        // Still a source: creating it changes the answer.
        seen.insert(identity(&parent_file));
        seen.extend(link_chain(&parent_file));
        seen.extend(parent_file.parent().map_or_default(|dir| linked_dirs(dir, base)));
        return Err(in_file(format!("inherited config {parent_reference} does not exist")));
    }
    let decided = decided || docs_dir.is_some();
    let inherited = mkdocs_docs_dir(
        &parent_file,
        site_dir,
        Some(&parent_reference),
        depth + 1,
        decided,
        seen,
    );
    // Added once the chain below is read, so the name of a parent that is no
    // symlink, its identity too, cannot pass for a cycle.
    seen.insert(link_name(&parent_file));
    seen.extend(link_chain(&parent_file));
    seen.extend(parent_file.parent().map_or_default(|dir| linked_dirs(dir, base)));
    Ok(docs_dir.or(inherited?))
}

/// The names the symlink at `path` leads through, each link by its
/// [`link_name`] and the end of a chain that leads to nothing by its
/// [`identity`]: pointing one of the links elsewhere, or creating the missing
/// end, changes what `path` reads as without an event for `path`. Empty when
/// `path` is no symlink.
fn link_chain(path: &Path) -> Vec<PathBuf> {
    let mut names = Vec::new();
    let mut current = path.to_path_buf();
    while names.len() < MAX_LINK_HOPS
        && let Ok(target) = std::fs::read_link(&current)
    {
        current = current.parent().unwrap_or(Path::new("")).join(target);
        names.push(if current.symlink_metadata().is_ok() {
            link_name(&current)
        } else {
            identity(&current)
        });
    }
    names
}

/// The directory symlinks a path written in `from` passes on the way to the
/// directory `dir`, `dir` included, each by its [`link_name`]: pointing one
/// elsewhere changes what the path names without an event for anything it
/// names. The directories `from` lies in are where the path starts, not part
/// of it.
fn linked_dirs(dir: &Path, from: &Path) -> Vec<PathBuf> {
    dir.ancestors()
        .filter(|dir| !from.starts_with(dir))
        .filter(|dir| dir.symlink_metadata().is_ok_and(|meta| meta.file_type().is_symlink()))
        .map(link_name)
        .collect()
}

/// A YAML file's text, decoded the way PyYAML decodes it for MkDocs: UTF-16
/// when it starts with a byte order mark for it, UTF-8 otherwise.
fn read_yaml_text(path: &Path) -> std::io::Result<String> {
    let bytes = std::fs::read(path)?;
    let utf16 = |to_unit: fn([u8; 2]) -> u16| {
        let units: Vec<u16> = bytes[2..]
            .chunks(2)
            .map(|pair| match pair {
                [a, b] => to_unit([*a, *b]),
                // An odd trailing byte is truncated data, as is an unpaired
                // surrogate; both fail the decode below.
                _ => 0xD800,
            })
            .collect();
        String::from_utf16(&units).map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidData, "invalid UTF-16"))
    };
    match bytes.get(..2) {
        Some([0xFF, 0xFE]) => utf16(u16::from_le_bytes),
        Some([0xFE, 0xFF]) => utf16(u16::from_be_bytes),
        _ => String::from_utf8(bytes)
            .map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidData, "stream did not contain valid UTF-8")),
    }
}

/// The value of a key MkDocs reads as a path: a node without a tag typed as
/// [`YamlSource::type_untagged`] types it, `!!str` as written; `!ENV` as the
/// named variable (see [`type_plain_scalar`]) or, for
/// `!ENV [VAR, ..., default]`, the first variable that is set, else the last
/// item, resolved as a value in its own right, when there is more than one; null (also an unset variable without a
/// default) as [`DocsDirValue::Default`]; the non-specific tag `!` as PyYAML
/// types it. Any other tag is something only Python can evaluate. Also says whether the file wrote the value, rather than
/// an environment variable supplying it; `quotable` is whether an error may
/// quote the file's text.
fn resolve_node(
    Tagged(node, tag): TaggedNode,
    source: &YamlSource,
    key: &str,
    quotable: bool,
) -> Result<(DocsDirValue, bool), String> {
    if tag.as_deref() == Some("!ENV") {
        let (names, default) = env_names(&node, source, key)?;
        return Ok(match (names.iter().find_map(|name| env_value(name)), default) {
            (Some(value), _) => (type_plain_scalar(&value), false),
            (None, None) => (DocsDirValue::Default, true),
            (None, Some(default)) => resolve_node(default.clone(), source, key, quotable)?,
        });
    }
    match (&node.value, tag.as_deref()) {
        (_, None) => Ok((source.type_untagged(&node), true)),
        (YamlNode::Str(value), Some(YAML_STR_TAG) | Some("!!str")) => Ok((DocsDirValue::Path(value.clone()), true)),
        (YamlNode::Null, Some(YAML_NULL_TAG) | Some("!!null")) => Ok((DocsDirValue::Default, true)),
        // PyYAML types a scalar with the non-specific tag `!` as a plain
        // scalar, quoted or not, and a collection as it has no tag.
        (_, Some("!")) => Ok((
            scalar_text(&node, source.text).map_or(DocsDirValue::NotAString, |text| type_plain_scalar(&text)),
            true,
        )),
        (_, Some(other)) if quotable => Err(format!("{key} uses the tag `{other}`, which rumdl cannot resolve")),
        (_, Some(_)) => Err(format!("{key} uses a tag rumdl cannot resolve")),
    }
}

/// The path an `INHERIT` value names, and how the file wrote it when it did;
/// `None` when it is no string, since MkDocs joins the value to the config's
/// directory, which fails for anything else: null, an unset `!ENV` and numbers
/// included. `!relative $config_dir/<path>` names a path also as the default
/// of an `!ENV` whose variables are all unset, as MkDocs constructs the
/// default like any other value.
fn inherit_parent(
    Tagged(node, tag): TaggedNode,
    source: &YamlSource,
    site_dir: &Path,
    quotable: bool,
) -> Result<Option<(String, Option<String>)>, String> {
    match tag.as_deref() {
        Some("!relative") => {
            let (parent, text) = config_dir_path(&node, source.text, site_dir)?;
            return Ok(Some((parent, Some(format!("!relative {text}")))));
        }
        Some("!ENV") => {
            let (names, default) = env_names(&node, source, "INHERIT")?;
            if let Some(default) = default
                && names.iter().all(|name| env_value(name).is_none())
            {
                return inherit_parent(default.clone(), source, site_dir, quotable);
            }
        }
        _ => {}
    }
    Ok(match resolve_node(Tagged(node, tag), source, "INHERIT", quotable)? {
        (DocsDirValue::Path(parent), written) => {
            let text = written.then(|| parent.clone());
            Some((parent, text))
        }
        (DocsDirValue::Default | DocsDirValue::NotAString, _) => None,
    })
}

/// The variable names of the `!ENV` node `node`, in order, and the default
/// of `!ENV [VAR, ..., default]` when the list has more than one item. Every
/// name is read, as MkDocs constructs them all before it looks one up, so a
/// name that is no scalar fails even after a set one.
fn env_names<'a>(
    node: &'a Spanned<YamlNode>,
    source: &YamlSource,
    key: &str,
) -> Result<(Vec<String>, Option<&'a TaggedNode>), String> {
    let not_a_name = || format!("{key}: `!ENV` takes a variable name or a list of them");
    let YamlNode::Seq(items) = &node.value else {
        return Ok((vec![scalar_text(node, source.text).ok_or_else(not_a_name)?], None));
    };
    let (names, default) = match items.split_last() {
        Some((last, rest)) if !rest.is_empty() => (rest, Some(last)),
        _ => (&items[..], None),
    };
    let names = names
        .iter()
        .map(|Tagged(name, _)| scalar_text(name, source.text).ok_or_else(not_a_name))
        .collect::<Result<_, _>>()?;
    Ok((names, default))
}

/// The path `!relative $config_dir/<suffix>` names: `suffix` joined to the
/// site config's directory, which an absolute suffix replaces, as MkDocs
/// joins them. The tag's other forms name the docs directory or the page
/// being rendered, which a site config cannot inherit from before it is
/// loaded, so they fail.
/// Also returns the text as written.
fn config_dir_path(node: &Spanned<YamlNode>, content: &str, site_dir: &Path) -> Result<(String, String), String> {
    let unsupported = || "INHERIT: rumdl resolves `!relative` only as `$config_dir/<path>`".to_string();
    let text = scalar_text(node, content).ok_or_else(unsupported)?;
    let (prefix, suffix) = text.split_once('/').unwrap_or((&text, ""));
    if prefix != "$config_dir" {
        return Err(unsupported());
    }
    Ok((site_dir.join(suffix).to_string_lossy().into_owned(), text))
}

/// A scalar's text before YAML typed it, as PyYAML's `construct_scalar` gives
/// it to `!ENV`: a string as it reads, and a null, boolean or number as it is
/// written, which for the plain scalar it must be is its text in `content`.
/// `None` for a sequence or mapping.
fn scalar_text(node: &Spanned<YamlNode>, content: &str) -> Option<String> {
    match &node.value {
        YamlNode::Str(value) => Some(value.clone()),
        YamlNode::Null | YamlNode::Other => {
            let span = node.defined.span();
            let start = usize::try_from(span.byte_offset()?).ok()?;
            let len = usize::try_from(span.byte_len()?).ok()?;
            content.get(start..start.checked_add(len)?).map(str::to_string)
        }
        YamlNode::Seq(_) | YamlNode::Map => None,
    }
}

/// An environment variable's value, `None` when it is unset. A name no
/// environment can hold (empty, or with `=` or NUL in it) is unset.
fn env_value(name: &str) -> Option<String> {
    if name.is_empty() || name.contains(['=', '\0']) {
        return None;
    }
    std::env::var_os(name).map(|value| value.to_string_lossy().into_owned())
}

/// A plain scalar, or an `!ENV` value, typed the way MkDocs types it: as
/// PyYAML's implicit resolvers type a plain scalar. Null is the default, a
/// boolean, number or date is no path, nor is `=` or `<<`, which resolve to
/// tags MkDocs cannot construct; anything else is the string itself.
fn type_plain_scalar(value: &str) -> DocsDirValue {
    static NULL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(?:~|null|Null|NULL|)$").unwrap());
    static NOT_A_STRING: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"^(?:",
            // bool
            r"yes|Yes|YES|no|No|NO|true|True|TRUE|false|False|FALSE|on|On|ON|off|Off|OFF",
            // float
            r"|[-+]?(?:[0-9][0-9_]*)\.[0-9_]*(?:[eE][-+][0-9]+)?",
            r"|\.[0-9][0-9_]*(?:[eE][-+][0-9]+)?",
            r"|[-+]?[0-9][0-9_]*(?::[0-5]?[0-9])+\.[0-9_]*",
            r"|[-+]?\.(?:inf|Inf|INF)",
            r"|\.(?:nan|NaN|NAN)",
            // int
            r"|[-+]?0b[0-1_]+",
            r"|[-+]?0[0-7_]+",
            r"|[-+]?(?:0|[1-9][0-9_]*)",
            r"|[-+]?0x[0-9a-fA-F_]+",
            r"|[-+]?[1-9][0-9_]*(?::[0-5]?[0-9])+",
            // timestamp
            r"|[0-9]{4}-[0-9][0-9]-[0-9][0-9]",
            r"|[0-9]{4}-[0-9][0-9]?-[0-9][0-9]?(?:[Tt]|[ \t]+)[0-9][0-9]?:[0-9][0-9]:[0-9][0-9](?:\.[0-9]*)?(?:[ \t]*(?:Z|[-+][0-9][0-9]?(?::[0-9][0-9])?))?",
            // value and merge
            r"|=|<<",
            r")$"
        ))
        .unwrap()
    });
    if NULL.is_match(value) {
        DocsDirValue::Default
    } else if NOT_A_STRING.is_match(value) {
        DocsDirValue::NotAString
    } else {
        DocsDirValue::Path(value.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// A temporary tree with a `.git` marker at its root, so walks stop there.
    fn repo() -> tempfile::TempDir {
        let temp = tempfile::tempdir().unwrap();
        fs::create_dir(temp.path().join(".git")).unwrap();
        temp
    }

    fn write(root: &Path, relative: &str, content: &str) -> PathBuf {
        let path = root.join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, content).unwrap();
        path
    }

    fn project(lookup: SiteLookup) -> DocsProject {
        match lookup {
            SiteLookup::Project(project) => (*project).clone(),
            other => panic!("expected a project, got {other:?}"),
        }
    }

    fn invalid_message(lookup: SiteLookup) -> String {
        match lookup {
            SiteLookup::Invalid { message, .. } => message,
            other => panic!("expected an invalid site config, got {other:?}"),
        }
    }

    fn canonical(path: &Path) -> PathBuf {
        crate::discovery::canonicalize_for_matching(path).unwrap()
    }

    fn builds(root: &Path, file: &str) -> bool {
        DocsProjects::default().for_file(&root.join(file)).is_page
    }

    #[test]
    fn sibling_files_share_one_enclosing_repository_scan() {
        let temp = tempfile::tempdir().unwrap();
        let home = canonical(temp.path());
        let root = home.join("repo");
        write(&root, ".git", "gitdir: elsewhere\n");
        let projects = DocsProjects::default();
        projects.home.set(Some(home.clone())).unwrap();
        ANCESTOR_PROBES.set(0);
        for i in 0..100 {
            let file = write(&root, &format!("dir{}/page{i}.md", i % 2), "");
            assert!(!projects.for_file(&file).is_page);
            assert_eq!(ANCESTOR_PROBES.get(), 1, "file {i}");
        }

        let other = home.join("other");
        write(&other, ".git", "gitdir: elsewhere\n");
        assert!(!projects.for_file(&write(&other, "page.md", "")).is_page);
        assert_eq!(ANCESTOR_PROBES.get(), 2);
    }

    #[test]
    fn a_repository_at_home_never_probes_its_parent() {
        let temp = repo();
        let home = canonical(temp.path());
        let projects = DocsProjects::default();
        projects.home.set(Some(home.clone())).unwrap();
        ANCESTOR_PROBES.set(0);
        assert!(!projects.for_file(&write(&home, "page.md", "")).is_page);
        assert_eq!(ANCESTOR_PROBES.get(), 0);
    }

    #[test]
    fn default_docs_dir_is_docs() {
        let temp = repo();
        let root = temp.path();
        write(root, "mkdocs.yml", "site_name: x\n");
        write(root, "docs/index.md", "# Home\n");
        assert!(builds(root, "docs/index.md"));
        assert!(builds(root, "docs/deep/er/page.md"), "a file not written yet");
        assert!(!builds(root, "README.md"), "outside docs_dir");
        let found = project(DocsProjects::default().for_file(&root.join("docs/index.md")).site);
        assert_eq!(found.docs_dir, canonical(&root.join("docs")));
        assert_eq!(found.kind, SiteConfigKind::MkDocs);
    }

    #[test]
    fn custom_docs_dir_in_mkdocs_yaml() {
        let temp = repo();
        let root = temp.path();
        write(root, "mkdocs.yaml", "site_name: x\ndocs_dir: documentation\n");
        write(root, "documentation/index.md", "");
        write(root, "docs/index.md", "");
        assert!(builds(root, "documentation/index.md"));
        assert!(!builds(root, "docs/index.md"));
    }

    #[test]
    fn page_suffixes_are_mkdocs_suffixes() {
        let temp = repo();
        let root = temp.path();
        write(root, "mkdocs.yml", "site_name: x\n");
        fs::create_dir(root.join("docs")).unwrap();
        for page in ["a.md", "a.markdown", "a.mdown", "a.mkdn", "a.mkd", "a.feature.md"] {
            assert!(builds(root, &format!("docs/{page}")), "{page}");
        }
        for other in ["a.MD", "a.mdx", "a.qmd", "a.Rmd", "a.mdwn", "a.txt"] {
            assert!(!builds(root, &format!("docs/{other}")), "{other}");
        }
    }

    /// MkDocs reads YAML with PyYAML, which keeps the last of a repeated key,
    /// in an inherited file and in a mapping rumdl does not otherwise read.
    #[test]
    fn a_repeated_key_takes_its_last_value() {
        let temp = repo();
        let root = temp.path();
        write(root, "a/mkdocs.yml", "docs_dir: other\ndocs_dir: docs\n");
        write(root, "b/mkdocs.yml", "docs_dir: docs\ndocs_dir: other\n");
        write(root, "c/mkdocs.yml", "INHERIT: base.yml\n");
        write(root, "c/base.yml", "docs_dir: docs\ndocs_dir: other\n");
        write(
            root,
            "d/mkdocs.yml",
            "docs_dir: 5\ndocs_dir: other\ntheme:\n  name: a\n  name: b\n",
        );
        write(root, "e/mkdocs.yml", "INHERIT: missing.yml\nINHERIT: base.yml\n");
        write(root, "e/base.yml", "docs_dir: other\n");
        for site in ["a", "b", "c", "d", "e"] {
            fs::create_dir_all(root.join(site).join("docs")).unwrap();
            fs::create_dir_all(root.join(site).join("other")).unwrap();
        }
        assert!(builds(root, "a/docs/p.md"));
        assert!(!builds(root, "a/other/p.md"));
        for site in ["b", "c", "d", "e"] {
            assert!(builds(root, &format!("{site}/other/p.md")), "{site}");
            assert!(!builds(root, &format!("{site}/docs/p.md")), "{site}");
        }
    }

    /// Zensical renders only `.md` and copies the other MkDocs suffixes as
    /// assets, so those are no pages of its site, and a broken `zensical.toml`
    /// is nothing to report for them.
    #[test]
    fn zensical_pages_are_md_files() {
        let temp = repo();
        let root = temp.path();
        write(root, "site/zensical.toml", "[project]\nsite_name = \"x\"\n");
        write(root, "broken/zensical.toml", "[project\n");
        fs::create_dir_all(root.join("site/docs")).unwrap();
        fs::create_dir_all(root.join("broken/docs")).unwrap();
        assert!(builds(root, "site/docs/a.md"));
        for other in ["a.markdown", "a.mdown", "a.mkdn", "a.mkd", "a.MD"] {
            assert!(!builds(root, &format!("site/docs/{other}")), "{other}");
            let lookup = DocsProjects::default().for_file(&canonical(root).join("broken/docs").join(other));
            assert_eq!(lookup.site, SiteLookup::None, "{other}");
        }
        let page = DocsProjects::default().for_file(&canonical(root).join("broken/docs/a.md"));
        assert!(matches!(page.site, SiteLookup::Invalid { .. }), "the control: {page:?}");
    }

    /// A symlink in a Zensical docs directory leads to a page only by `.md`.
    #[cfg(unix)]
    #[test]
    fn a_zensical_page_reached_through_a_symlink_is_an_md_file() {
        let temp = repo();
        let root = temp.path();
        write(root, "zensical.toml", "[project]\nsite_name = \"x\"\n");
        write(root, "shared/a.md", "");
        write(root, "shared/a.mkd", "");
        fs::create_dir(root.join("docs")).unwrap();
        std::os::unix::fs::symlink(root.join("shared/a.md"), root.join("docs/a.md")).unwrap();
        std::os::unix::fs::symlink(root.join("shared/a.mkd"), root.join("docs/a.mkd")).unwrap();
        let root = canonical(root);
        let projects = DocsProjects::default();
        assert!(projects.for_file(&root.join("shared/a.md")).is_page);
        assert!(!projects.for_file(&root.join("shared/a.mkd")).is_page);
    }

    /// Zensical builds a file a symlink in the docs directory leads to, and a
    /// docs directory that is itself a symlink, but enters no directory
    /// symlink below it: a file there is no page by either of its names.
    #[cfg(unix)]
    #[test]
    fn a_zensical_site_does_not_enter_a_directory_symlink() {
        let temp = repo();
        let root = temp.path();
        write(root, "zensical.toml", "[project]\nsite_name = \"x\"\n");
        write(root, "notes/guide.md", "");
        write(root, "notes/other.md", "");
        write(root, "real/sub/page.md", "");
        fs::create_dir(root.join("docs")).unwrap();
        std::os::unix::fs::symlink(root.join("notes"), root.join("docs/sub")).unwrap();
        fs::create_dir(root.join("docs/nested")).unwrap();
        std::os::unix::fs::symlink(root.join("notes"), root.join("docs/nested/deep")).unwrap();
        std::os::unix::fs::symlink(root.join("notes/other.md"), root.join("docs/other.md")).unwrap();
        let root = canonical(root);
        let projects = DocsProjects::default();
        for no_page in ["notes/guide.md", "docs/sub/guide.md", "docs/nested/deep/guide.md"] {
            assert!(!projects.for_file(&root.join(no_page)).is_page, "{no_page}");
        }
        assert!(
            projects.for_file(&root.join("notes/other.md")).is_page,
            "a file symlink"
        );
        assert!(projects.for_file(&root.join("docs/other.md")).is_page, "a file symlink");

        // The same tree as an MkDocs site: MkDocs enters directory symlinks.
        fs::remove_file(root.join("zensical.toml")).unwrap();
        write(&root, "mkdocs.yml", "");
        let projects = DocsProjects::default();
        for page in ["notes/guide.md", "docs/sub/guide.md", "docs/nested/deep/guide.md"] {
            assert!(projects.for_file(&root.join(page)).is_page, "{page}");
        }

        // A Zensical docs directory that is itself a symlink is walked.
        fs::remove_file(root.join("mkdocs.yml")).unwrap();
        write(
            &root,
            "zensical.toml",
            "[project]\nsite_name = \"x\"\ndocs_dir = \"pages\"\n",
        );
        std::os::unix::fs::symlink(root.join("real"), root.join("pages")).unwrap();
        let projects = DocsProjects::default();
        assert!(projects.for_file(&root.join("real/sub/page.md")).is_page);
        assert!(projects.for_file(&root.join("pages/sub/page.md")).is_page);
    }

    /// Each symlink the walk for linked pages meets is a source by its own
    /// name, so removing or replacing it reloads the configuration.
    #[cfg(unix)]
    #[test]
    fn a_symlink_in_the_docs_directory_is_a_source() {
        let temp = repo();
        let root = temp.path();
        write(root, "mkdocs.yml", "");
        write(root, "README.md", "");
        write(root, "shared/pages/guide.md", "");
        fs::create_dir(root.join("docs")).unwrap();
        std::os::unix::fs::symlink(root.join("README.md"), root.join("docs/index.md")).unwrap();
        std::os::unix::fs::symlink(root.join("shared/pages"), root.join("docs/more")).unwrap();
        let root = canonical(root);
        let projects = DocsProjects::default();
        assert!(projects.for_file(&root.join("README.md")).is_page);
        let sources = projects.sources();
        for link in ["docs/index.md", "docs/more"] {
            assert!(sources.contains(&root.join(link)), "{link}: {sources:?}");
        }
        assert!(
            !sources.contains(&root.join("README.md")),
            "a link's target is no source"
        );
    }

    #[test]
    fn zensical_toml_reads_project_table_and_top_level() {
        for content in [
            "[project]\nsite_name = \"x\"\ndocs_dir = \"content\"\n",
            "site_name = \"x\"\ndocs_dir = \"content\"\n",
        ] {
            let temp = repo();
            let root = temp.path();
            write(root, "zensical.toml", content);
            write(root, "content/index.md", "");
            assert!(builds(root, "content/index.md"), "{content}");
            assert!(!builds(root, "docs/index.md"), "{content}");
        }
    }

    #[test]
    fn project_table_wins_over_top_level_keys() {
        let temp = repo();
        let root = temp.path();
        write(
            root,
            "zensical.toml",
            "docs_dir = \"top\"\n[project]\nsite_name = \"x\"\n",
        );
        write(root, "top/index.md", "");
        write(root, "docs/index.md", "");
        assert!(
            builds(root, "docs/index.md"),
            "[project] leaves docs_dir at its default"
        );
        assert!(!builds(root, "top/index.md"));
    }

    #[test]
    fn zensical_toml_wins_over_mkdocs_yml_in_the_same_directory() {
        let temp = repo();
        let root = temp.path();
        write(
            root,
            "zensical.toml",
            "[project]\nsite_name = \"x\"\ndocs_dir = \"z\"\n",
        );
        write(root, "mkdocs.yml", "site_name: x\ndocs_dir: m\n");
        write(root, "z/index.md", "");
        write(root, "m/index.md", "");
        let found = project(DocsProjects::default().for_dir(&canonical(root)));
        assert_eq!(found.kind, SiteConfigKind::Zensical);
        assert!(builds(root, "z/index.md"));
        assert!(!builds(root, "m/index.md"));
    }

    #[test]
    fn mkdocs_yml_wins_over_mkdocs_yaml() {
        let temp = repo();
        let root = temp.path();
        write(root, "mkdocs.yml", "docs_dir: a\n");
        write(root, "mkdocs.yaml", "docs_dir: b\n");
        write(root, "a/index.md", "");
        write(root, "b/index.md", "");
        assert!(builds(root, "a/index.md"));
        assert!(!builds(root, "b/index.md"));
    }

    #[test]
    fn the_nearest_site_decides_without_falling_through() {
        let temp = repo();
        let root = temp.path();
        write(root, "mkdocs.yml", "docs_dir: content\n");
        write(root, "content/sub/mkdocs.yml", "site_name: sub\n");
        write(root, "content/sub/docs/index.md", "");
        write(root, "content/sub/notes/page.md", "");
        assert!(builds(root, "content/sub/docs/index.md"));
        // Inside the outer site's docs_dir, but `sub/mkdocs.yml` is nearer.
        assert!(!builds(root, "content/sub/notes/page.md"));
        assert!(
            builds(root, "content/other/page.md"),
            "the outer site still covers the rest"
        );
    }

    #[test]
    fn the_walk_stops_at_the_git_root() {
        let temp = tempfile::tempdir().unwrap();
        let outer = temp.path();
        write(outer, "mkdocs.yml", "docs_dir: repo\n");
        fs::create_dir_all(outer.join("repo/.git")).unwrap();
        write(outer, "repo/page.md", "");
        assert!(!builds(outer, "repo/page.md"));
        // Control: without the repository boundary the outer site is found.
        fs::remove_dir(outer.join("repo/.git")).unwrap();
        assert!(builds(outer, "repo/page.md"));
    }

    /// A submodule (a `.git` file) or a checkout nested in the site's
    /// repository (a `.git` directory) inside the docs directory is built by
    /// MkDocs as part of the site, so its files are pages of it.
    #[test]
    fn a_repository_nested_in_the_sites_repository_is_part_of_the_site() {
        for nested_as_file in [false, true] {
            let temp = repo();
            let root = temp.path();
            write(root, "mkdocs.yml", "site_name: x\n");
            write(root, "docs/sub/page.md", "");
            if nested_as_file {
                write(root, "docs/sub/.git", "gitdir: ../../.git/modules/sub\n");
            } else {
                fs::create_dir(root.join("docs/sub/.git")).unwrap();
            }
            assert!(builds(root, "docs/sub/page.md"), "nested as file {nested_as_file}");
            assert_eq!(
                site_search_dirs(&canonical(root).join("docs/sub")),
                vec![
                    canonical(root).join("docs/sub"),
                    canonical(root).join("docs"),
                    canonical(root)
                ],
                "nested as file {nested_as_file}"
            );
            // The site of a nearer repository still decides.
            write(root, "docs/sub/mkdocs.yml", "docs_dir: pages\n");
            assert!(!builds(root, "docs/sub/page.md"), "nested as file {nested_as_file}");
        }
    }

    #[test]
    fn a_site_at_the_git_root_is_found() {
        let temp = repo();
        let root = temp.path();
        write(root, "mkdocs.yml", "");
        write(root, "docs/a/b/page.md", "");
        assert!(builds(root, "docs/a/b/page.md"));
    }

    #[test]
    fn a_missing_docs_dir_is_no_site_and_no_complaint() {
        let temp = repo();
        let root = temp.path();
        write(root, "mkdocs.yml", "site_name: x\n");
        assert_eq!(DocsProjects::default().for_dir(&canonical(root)), SiteLookup::None);
        write(root, "zensical.toml", "[project]\ndocs_dir = \"missing\"\n");
        assert_eq!(DocsProjects::default().for_dir(&canonical(root)), SiteLookup::None);
    }

    #[test]
    fn a_docs_dir_that_is_a_file_is_no_site() {
        let temp = repo();
        let root = temp.path();
        write(root, "mkdocs.yml", "");
        write(root, "docs", "not a directory");
        assert_eq!(DocsProjects::default().for_dir(&canonical(root)), SiteLookup::None);
    }

    /// A site config that cannot be read is no concern of a file under a name
    /// the site does not build, though it is still read: a page link in the
    /// docs directory could lead to that file.
    #[test]
    fn a_file_no_site_builds_gets_no_site_config_warning() {
        let temp = repo();
        let root = temp.path();
        fs::create_dir(root.join("docs")).unwrap();
        write(root, "mkdocs.yml", "docs_dir: 'unclosed\n");
        let projects = DocsProjects::default();

        let quarto = projects.for_file(&root.join("docs/tutorial.qmd"));
        assert_eq!(quarto.site, SiteLookup::None);
        assert!(!quarto.is_page);

        let page = projects.for_file(&root.join("docs/index.md"));
        assert!(matches!(page.site, SiteLookup::Invalid { .. }), "the control: {page:?}");
    }

    #[test]
    fn the_watched_search_dirs_end_at_the_repository_and_need_a_bound() {
        let temp = repo();
        let root = temp.path().canonicalize().unwrap();
        fs::create_dir_all(root.join("docs/guide")).unwrap();
        assert_eq!(
            site_search_dirs(&root.join("docs/guide")),
            vec![root.join("docs/guide"), root.join("docs"), root.clone()]
        );

        // Outside any repository and the home directory, the lookup climbs
        // to the filesystem root through system directories.
        let unbounded = tempfile::tempdir().unwrap();
        let unbounded = unbounded.path().canonicalize().unwrap();
        if unbounded.ancestors().all(|dir| !dir.join(".git").exists()) {
            if let Some(home) = canonical_home().filter(|home| unbounded.starts_with(home)) {
                let expected: Vec<_> = unbounded
                    .ancestors()
                    .take_while(|dir| *dir != home)
                    .map(Path::to_path_buf)
                    .collect();
                assert!(!expected.is_empty());
                assert_eq!(site_search_dirs(&unbounded), expected);
                assert!(too_broad_to_watch(&home));
            } else {
                assert!(site_search_dirs(&unbounded).is_empty());
            }
        }
        assert!(too_broad_to_watch(Path::new("/")));
        assert!(!too_broad_to_watch(&root));
    }

    #[test]
    fn an_unparsable_config_is_invalid() {
        let temp = repo();
        let root = temp.path();
        fs::create_dir(root.join("docs")).unwrap();
        write(root, "mkdocs.yml", "docs_dir: 'unclosed\n");
        let message = invalid_message(DocsProjects::default().for_dir(&canonical(root)));
        assert!(message.contains("cannot be parsed"), "{message}");

        let temp = repo();
        let root = temp.path();
        fs::create_dir(root.join("docs")).unwrap();
        write(root, "zensical.toml", "[project\n");
        let message = invalid_message(DocsProjects::default().for_dir(&canonical(root)));
        assert!(message.contains("cannot be parsed"), "{message}");
    }

    #[test]
    fn non_string_docs_dir_is_invalid() {
        for (name, content) in [
            ("mkdocs.yml", "docs_dir: [a]\n"),
            ("mkdocs.yml", "docs_dir: {a: 1}\n"),
            ("zensical.toml", "[project]\ndocs_dir = 1\n"),
            ("zensical.toml", "project = 1\n"),
        ] {
            let temp = repo();
            let root = temp.path();
            write(root, name, content);
            fs::create_dir(root.join("a")).unwrap();
            assert!(
                matches!(
                    DocsProjects::default().for_dir(&canonical(root)),
                    SiteLookup::Invalid { .. }
                ),
                "{content}"
            );
        }
    }

    /// A plain scalar PyYAML types as a boolean or number is no path, and MkDocs
    /// rejects it; the same text quoted is a string, and a valid path.
    #[test]
    fn a_plain_scalar_is_typed_and_a_quoted_one_is_a_string() {
        let unset = "RUMDL_TEST_DOCS_PROJECT_TYPED_UNSET";
        // SAFETY: no other test reads or writes this variable.
        unsafe { std::env::remove_var(unset) };
        for value in ["5", "-5", "yes", "on", "07", "1_000", "1.5", ".inf"] {
            for (content, quoted) in [
                (format!("docs_dir: {value}\n"), false),
                (format!("docs_dir: '{value}'\n"), true),
                (format!("docs_dir: \"{value}\"\n"), true),
                (format!("docs_dir: !ENV [{unset}, {value}]\n"), false),
                (format!("docs_dir: !ENV [{unset}, '{value}']\n"), true),
            ] {
                let temp = repo();
                let root = temp.path();
                write(root, "mkdocs.yml", &content);
                fs::create_dir(root.join(value)).unwrap();
                let lookup = DocsProjects::default().for_dir(&canonical(root));
                if quoted {
                    assert_eq!(project(lookup).docs_dir, canonical(&root.join(value)), "{content}");
                } else {
                    assert!(invalid_message(lookup).contains("must be a string"), "{content}");
                }
            }
        }
    }

    /// Plain scalars are typed by PyYAML's YAML 1.1 rules, which MkDocs uses,
    /// not by YAML 1.2's: `08` and `1e3` are strings, `0_7` and a date are no
    /// strings. A block scalar is a string whatever its text, and an alias is
    /// typed as the node it names.
    #[test]
    fn a_plain_scalar_is_typed_by_pyyaml_rules() {
        let unset = "RUMDL_TEST_DOCS_PROJECT_PYYAML_UNSET";
        // SAFETY: no other test reads or writes this variable.
        unsafe { std::env::remove_var(unset) };
        let strings = ["08", "1e3", "1E3", "0o17", "y", "n", "tRue", "+.5"];
        let not_strings = ["0_7", "1__0", "1:30", "1:30.5", "2024-01-01", "2024-01-01T01:02:03Z"];
        let mut cases = Vec::new();
        for (values, string) in [(&strings[..], true), (&not_strings[..], false)] {
            for &value in values {
                cases.push((format!("docs_dir: {value}\n"), value, string));
                cases.push((format!("docs_dir:\n  {value}\n"), value, string));
                cases.push((format!("docs_dir: !ENV [{unset}, {value}]\n"), value, string));
                cases.push((format!("docs_dir: !ENV\n  - {unset}\n  - {value}\n"), value, string));
                cases.push((format!("anchor: &a {value}\ndocs_dir: *a\n"), value, string));
                cases.push((format!("docs_dir: |-\n  {value}\n"), value, true));
                cases.push((format!("docs_dir: >-\n  {value}\n"), value, true));
                cases.push((format!("anchor: &a '{value}'\ndocs_dir: *a\n"), value, true));
            }
        }
        cases.push((
            "docs_dir: 2024-01-01\n  1:02:03\n".to_string(),
            "2024-01-01 1:02:03",
            false,
        ));
        cases.push(("docs_dir: |-\n  yes\n".to_string(), "yes", true));
        cases.push(("\u{feff}docs_dir: 08\n".to_string(), "08", true));
        for (content, value, string) in cases {
            let temp = repo();
            let root = temp.path();
            write(root, "mkdocs.yml", &content);
            // Some YAML strings are not valid directory names on every OS.
            // Inspect the parsed value before resolving it against the filesystem.
            let (parsed, _) = mkdocs_docs_dir(&root.join("mkdocs.yml"), root, None, 0, false, &mut HashSet::new())
                .unwrap()
                .unwrap();
            if string {
                assert!(
                    matches!(parsed, DocsDirValue::Path(ref path) if path == value),
                    "{content}"
                );
            } else {
                assert!(matches!(parsed, DocsDirValue::NotAString), "{content}");
            }
        }
    }

    /// `INHERIT` is read like `docs_dir`, `!ENV` sequences included, but MkDocs
    /// joins it to a path, so null, an unset variable and a number fail.
    #[test]
    fn inherit_takes_env_sequences_and_rejects_what_is_no_path() {
        let unset = "RUMDL_TEST_DOCS_PROJECT_INHERIT_UNSET";
        // SAFETY: no other test reads or writes this variable.
        unsafe { std::env::remove_var(unset) };

        let temp = repo();
        let root = temp.path();
        write(root, "base.yml", "docs_dir: pages\n");
        write(root, "mkdocs.yml", &format!("INHERIT: !ENV [{unset}, base.yml]\n"));
        fs::create_dir(root.join("pages")).unwrap();
        let found = project(DocsProjects::default().for_dir(&canonical(root)));
        assert_eq!(found.docs_dir, canonical(&root.join("pages")));

        // A `!relative` default names the file as it does directly under
        // `INHERIT`, also from a nested `!ENV`.
        for inherit in [
            format!("!ENV [{unset}, !relative $config_dir/shared/base.yml]"),
            format!("!ENV [{unset}, !ENV [{unset}, !relative $config_dir/shared/base.yml]]"),
        ] {
            let temp = repo();
            let root = temp.path();
            write(root, "shared/base.yml", "docs_dir: pages\n");
            write(root, "mkdocs.yml", &format!("INHERIT: {inherit}\n"));
            fs::create_dir(root.join("pages")).unwrap();
            let found = project(DocsProjects::default().for_dir(&canonical(root)));
            assert_eq!(found.docs_dir, canonical(&root.join("pages")), "{inherit}");
        }

        for inherit in [
            "null".to_string(),
            format!("!ENV {unset}"),
            format!("!ENV [{unset}]"),
            format!("!ENV [{unset}, null]"),
            "5".to_string(),
        ] {
            let temp = repo();
            let root = temp.path();
            write(root, "base.yml", "docs_dir: pages\n");
            write(root, "mkdocs.yml", &format!("INHERIT: {inherit}\n"));
            fs::create_dir(root.join("docs")).unwrap();
            let message = invalid_message(DocsProjects::default().for_dir(&canonical(root)));
            assert!(message.contains("INHERIT must be a string"), "{inherit}: {message}");
        }
    }

    #[test]
    fn empty_docs_dir_is_invalid() {
        for (name, content) in [("mkdocs.yml", "docs_dir: ''\n"), ("zensical.toml", "docs_dir = \"\"\n")] {
            let temp = repo();
            let root = temp.path();
            write(root, name, content);
            let message = invalid_message(DocsProjects::default().for_dir(&canonical(root)));
            assert!(message.contains("empty"), "{message}");
        }
    }

    #[test]
    fn python_tags_elsewhere_do_not_matter() {
        let temp = repo();
        let root = temp.path();
        write(
            root,
            "mkdocs.yml",
            "site_name: x\nmarkdown_extensions:\n  - pymdownx.emoji:\n      emoji_index: !!python/name:material.extensions.emoji.twemoji\n",
        );
        write(root, "docs/index.md", "");
        assert!(builds(root, "docs/index.md"));
    }

    #[test]
    fn str_tag_is_a_plain_string() {
        let temp = repo();
        let root = temp.path();
        write(root, "mkdocs.yml", "docs_dir: !!str site-docs\n");
        write(root, "site-docs/index.md", "");
        assert!(builds(root, "site-docs/index.md"));
    }

    /// PyYAML types a scalar with the non-specific tag `!` as a plain scalar,
    /// quoted or not: `! "null"` is the default docs directory, as MkDocs
    /// 1.6.1 builds it, and `! 123` is no path.
    #[test]
    fn the_non_specific_tag_types_a_value_as_a_plain_scalar() {
        let temp = repo();
        let root = temp.path();
        write(root, "docs/index.md", "");
        write(root, "pages/index.md", "");
        write(root, "base.yml", "docs_dir: pages\n");
        let cases = [
            ("docs_dir: ! pages\n", Some("pages")),
            ("docs_dir: ! 'pages'\n", Some("pages")),
            ("INHERIT: ! base.yml\n", Some("pages")),
            ("docs_dir: ! \"null\"\n", Some("docs")),
            ("docs_dir: !\n", Some("docs")),
            ("docs_dir: ! 123\n", None),
            ("docs_dir: ! [pages]\n", None),
        ];
        for (content, docs) in cases {
            write(root, "mkdocs.yml", content);
            match docs {
                Some(docs) => {
                    let other = if docs == "docs" { "pages" } else { "docs" };
                    assert!(builds(root, &format!("{docs}/index.md")), "{content}");
                    assert!(!builds(root, &format!("{other}/index.md")), "{content}");
                }
                None => {
                    let lookup = DocsProjects::default().for_dir(&canonical(root));
                    assert!(matches!(lookup, SiteLookup::Invalid { .. }), "{content}: {lookup:?}");
                }
            }
        }
    }

    #[test]
    fn unknown_tag_on_docs_dir_is_invalid() {
        let temp = repo();
        let root = temp.path();
        write(root, "mkdocs.yml", "docs_dir: !relative docs\n");
        let message = invalid_message(DocsProjects::default().for_dir(&canonical(root)));
        assert!(message.contains("!relative"), "{message}");
    }

    #[test]
    fn a_null_is_the_default_only_untagged_or_tagged_null() {
        let temp = repo();
        let root = temp.path();
        write(root, "docs/index.md", "");
        for content in ["docs_dir: !!null\n", "docs_dir: !!null null\n", "docs_dir: ~\n"] {
            write(root, "mkdocs.yml", content);
            assert!(builds(root, "docs/index.md"), "{content}");
        }
        // MkDocs cannot construct an unknown tag, whatever its value.
        for content in ["docs_dir: !nonexistent null\n", "docs_dir: !nonexistent\n"] {
            write(root, "mkdocs.yml", content);
            let message = invalid_message(DocsProjects::default().for_dir(&canonical(root)));
            assert!(message.contains("!nonexistent"), "{content}: {message}");
        }
    }

    #[test]
    fn a_warning_withholds_environment_values_and_inherited_text() {
        // A variable name unique to this test, so parallel tests cannot race on it.
        let var = "RUMDL_TEST_DOCS_PROJECT_WITHHELD";
        // SAFETY: no other test reads or writes this variable.
        unsafe { std::env::set_var(var, "secret-from-env") };
        let message_for = |files: &[(&str, &str)]| {
            let temp = repo();
            let root = temp.path();
            fs::create_dir(root.join("docs")).unwrap();
            for (name, content) in files {
                write(root, name, content);
            }
            invalid_message(DocsProjects::default().for_dir(&canonical(root)))
        };
        let withheld = [
            // An `INHERIT` taken from the environment names no file.
            (
                vec![("mkdocs.yml", format!("INHERIT: !ENV {var}\n"))],
                "inherited config <withheld> does not exist",
            ),
            // An inherited file's text is not repeated, tags and parse errors included.
            (
                vec![
                    ("mkdocs.yml", "INHERIT: base.yml\n".to_string()),
                    ("base.yml", "docs_dir: !secret-tag docs\n".to_string()),
                ],
                "inherited config `base.yml`: docs_dir uses a tag rumdl cannot resolve",
            ),
            (
                vec![
                    ("mkdocs.yml", "INHERIT: base.yml\n".to_string()),
                    ("base.yml", "docs_dir: .\n".to_string()),
                ],
                "docs_dir must not be",
            ),
            // A reference an inherited file wrote is its text too.
            (
                vec![
                    ("mkdocs.yml", "INHERIT: base.yml\n".to_string()),
                    ("base.yml", "INHERIT: secret-parent.yml\n".to_string()),
                ],
                "inherited config `base.yml`: inherited config <withheld> does not exist",
            ),
        ];
        for (files, expected) in withheld {
            let files: Vec<(&str, &str)> = files.iter().map(|(n, c)| (*n, c.as_str())).collect();
            let message = message_for(&files);
            assert!(message.contains(expected), "{expected:?} not in {message}");
            assert!(!message.contains("secret"), "{message}");
        }
        let message = message_for(&[
            ("mkdocs.yml", "INHERIT: base.yml\n"),
            ("base.yml", "secret-key: 'unclosed\n"),
        ]);
        assert_eq!(message, "inherited config `base.yml` cannot be parsed");
        // SAFETY: as above.
        unsafe { std::env::set_var(var, ".") };
        // Nor does a `docs_dir` taken from it, here the config's own directory.
        let message = message_for(&[("mkdocs.yml", &format!("docs_dir: !ENV {var}\n"))]);
        assert!(message.starts_with("docs_dir must not be"), "{message}");
        // SAFETY: as above.
        unsafe { std::env::remove_var(var) };

        // What the site config itself wrote is quoted, so the warning still
        // points at the mistake.
        let quoted = [
            ("docs_dir: .\n", "docs_dir `.` must not be"),
            (
                "INHERIT: missing.yml\n",
                "inherited config `missing.yml` does not exist",
            ),
            ("docs_dir: !relative docs\n", "`!relative`"),
            ("docs_dir: 'unclosed\n", "mkdocs.yml cannot be parsed: "),
        ];
        for (content, expected) in quoted {
            let message = message_for(&[("mkdocs.yml", content)]);
            assert!(message.contains(expected), "{expected:?} not in {message}");
        }
    }

    #[test]
    fn env_tag_reads_the_variable_or_its_default() {
        // Variable names unique to this test, so parallel tests cannot race on them.
        let set = "RUMDL_TEST_DOCS_PROJECT_ENV_SET";
        let unset = "RUMDL_TEST_DOCS_PROJECT_ENV_UNSET";
        // SAFETY: no other test reads or writes these variables.
        unsafe {
            std::env::set_var(set, "from-env");
            std::env::remove_var(unset);
        }
        let cases = [
            (format!("docs_dir: !ENV {set}\n"), "from-env"),
            (format!("docs_dir: !ENV {unset}\n"), "docs"),
            (format!("docs_dir: !ENV [{unset}, fallback]\n"), "fallback"),
            (format!("docs_dir: !ENV [{unset}, {set}, fallback]\n"), "from-env"),
            (format!("docs_dir: !ENV [{unset}]\n"), "docs"),
        ];
        for (content, expected) in cases {
            let temp = repo();
            let root = temp.path();
            write(root, "mkdocs.yml", &content);
            for dir in ["from-env", "docs", "fallback"] {
                fs::create_dir(root.join(dir)).unwrap();
            }
            let found = project(DocsProjects::default().for_dir(&canonical(root)));
            assert_eq!(found.docs_dir, canonical(&root.join(expected)), "{content}");
        }
    }

    /// MkDocs constructs an `!ENV` default as any other node, so its tag
    /// counts: `!!str 5` is the directory `5`, a nested `!ENV` is read in
    /// turn, and a tag only Python knows is rejected.
    #[test]
    fn an_env_default_is_resolved_with_its_tag() {
        // Variable names unique to this test, so parallel tests cannot race on them.
        let set = "RUMDL_TEST_DOCS_PROJECT_TAGGED_DEFAULT_SET";
        let unset = "RUMDL_TEST_DOCS_PROJECT_TAGGED_DEFAULT_UNSET";
        // SAFETY: no other test reads or writes these variables.
        unsafe {
            std::env::set_var(set, "from-env");
            std::env::remove_var(unset);
        }
        let valid = [
            (format!("!ENV [{unset}, !!str 5]"), "5"),
            (format!("!ENV [{unset}, !!str yes]"), "yes"),
            (format!("!ENV [{unset}, !!null ]"), "docs"),
            (format!("!ENV [{unset}, !ENV [{unset}, fallback]]"), "fallback"),
            (format!("!ENV [{unset}, !ENV {set}]"), "from-env"),
            // The control: untagged, the same text is no string.
            (format!("!ENV [{unset}, \"5\"]"), "5"),
        ];
        for (value, expected) in valid {
            let temp = repo();
            let root = temp.path();
            write(root, "mkdocs.yml", &format!("docs_dir: {value}\n"));
            for dir in ["5", "yes", "docs", "fallback", "from-env"] {
                fs::create_dir(root.join(dir)).unwrap();
            }
            let found = project(DocsProjects::default().for_dir(&canonical(root)));
            assert_eq!(found.docs_dir, canonical(&root.join(expected)), "{value}");
        }
        for value in [
            format!("!ENV [{unset}, 5]"),
            format!("!ENV [{unset}, !!str ]"),
            format!("!ENV [{unset}, !foo x]"),
        ] {
            let temp = repo();
            let root = temp.path();
            write(root, "mkdocs.yml", &format!("docs_dir: {value}\n"));
            fs::create_dir_all(root.join("docs")).unwrap();
            let site = DocsProjects::default().for_dir(&canonical(root));
            assert!(matches!(site, SiteLookup::Invalid { .. }), "{value}: {site:?}");
        }
    }

    #[test]
    fn inherit_supplies_docs_dir_resolved_against_the_child() {
        let temp = repo();
        let root = temp.path();
        write(root, "shared/base.yml", "docs_dir: pages\n");
        write(root, "site/mkdocs.yml", "INHERIT: ../shared/base.yml\nsite_name: x\n");
        write(root, "site/pages/index.md", "");
        write(root, "shared/pages/index.md", "");
        assert!(builds(root, "site/pages/index.md"));
        assert!(!builds(root, "shared/pages/index.md"));
    }

    #[test]
    fn inherit_is_followed_recursively_and_the_child_wins() {
        let temp = repo();
        let root = temp.path();
        write(root, "a.yml", "docs_dir: from-a\n");
        write(root, "b.yml", "INHERIT: a.yml\n");
        write(root, "mkdocs.yml", "INHERIT: b.yml\n");
        write(root, "from-a/index.md", "");
        assert!(builds(root, "from-a/index.md"));

        write(root, "mkdocs.yml", "INHERIT: b.yml\ndocs_dir: own\n");
        write(root, "own/index.md", "");
        assert!(builds(root, "own/index.md"));
        assert!(!builds(root, "from-a/index.md"));
    }

    #[test]
    fn inherit_resolves_relative_config_dir_against_the_site_config() {
        let temp = repo();
        let root = temp.path();
        write(root, "base.yml", "docs_dir: pages\n");
        write(root, "pages/index.md", "");
        write(root, "mkdocs.yml", "INHERIT: !relative $config_dir/base.yml\n");
        assert!(builds(root, "pages/index.md"));

        // In an inherited file too, `$config_dir` is the site config's
        // directory, not the inherited file's.
        write(root, "sub/base.yml", "docs_dir: other\n");
        write(root, "sub/mid.yml", "INHERIT: !relative '$config_dir/base.yml'\n");
        write(root, "mkdocs.yml", "INHERIT: sub/mid.yml\n");
        assert!(builds(root, "pages/index.md"));

        // The other forms name what only a loaded config or a rendered page
        // knows, and a suffix that is absolute replaces the directory.
        for value in [
            "!relative",
            "!relative $docs_dir/base.yml",
            "!relative $config_dir",
            "!relative $config_dir//base.yml",
        ] {
            write(root, "mkdocs.yml", &format!("INHERIT: {value}\n"));
            let message = invalid_message(DocsProjects::default().for_dir(&canonical(root)));
            assert!(
                message.contains("INHERIT") || message.contains("inherited config"),
                "{value}: {message}"
            );
        }
        write(root, "mkdocs.yml", "INHERIT: !relative $config_dir/missing.yml\n");
        let message = invalid_message(DocsProjects::default().for_dir(&canonical(root)));
        assert!(
            message.contains("`!relative $config_dir/missing.yml` does not exist"),
            "{message}"
        );
    }

    #[test]
    fn inherit_cycle_and_missing_parent_are_invalid() {
        let temp = repo();
        let root = temp.path();
        write(root, "mkdocs.yml", "INHERIT: other.yml\n");
        write(root, "other.yml", "INHERIT: mkdocs.yml\n");
        let message = invalid_message(DocsProjects::default().for_dir(&canonical(root)));
        assert!(message.contains("cycle"), "{message}");

        write(root, "mkdocs.yml", "INHERIT: missing.yml\n");
        let message = invalid_message(DocsProjects::default().for_dir(&canonical(root)));
        assert!(message.contains("missing.yml"), "{message}");
    }

    #[test]
    fn mkdocs_accepts_absolute_and_parent_docs_dirs() {
        let temp = repo();
        let root = temp.path();
        write(root, "shared-docs/index.md", "");
        let shared = canonical(&root.join("shared-docs"));
        fs::create_dir(root.join("site")).unwrap();
        let site = canonical(&root.join("site"));
        for docs_dir in ["../shared-docs".to_string(), shared.display().to_string()] {
            write(root, "site/mkdocs.yml", &format!("docs_dir: '{docs_dir}'\n"));
            let found = project(DocsProjects::default().for_dir(&site));
            assert_eq!(found.docs_dir, shared, "{docs_dir}");
            let page = shared.join("index.md");
            assert!(found.builds_page(&page, &page));
        }
        // The walk from a file reaches only the sites above it, so a page outside
        // the config's own tree is not attributed to it.
        assert!(!builds(root, "shared-docs/index.md"));
    }

    #[test]
    fn zensical_rejects_absolute_docs_dirs_and_parent_components() {
        let temp = repo();
        let root = temp.path();
        write(root, "shared-docs/index.md", "");
        write(root, "site/zensical.toml", "docs_dir = \"../shared-docs\"\n");
        let message = invalid_message(DocsProjects::default().for_dir(&canonical(&root.join("site"))));
        assert!(message.contains("must not contain `..`"), "{message}");

        // Zensical fails on `..` even when the path leads back inside.
        write(root, "site/docs/index.md", "");
        fs::create_dir(root.join("site/sub")).unwrap();
        write(root, "site/zensical.toml", "docs_dir = \"sub/../docs\"\n");
        let message = invalid_message(DocsProjects::default().for_dir(&canonical(&root.join("site"))));
        assert!(message.contains("must not contain `..`"), "{message}");
        // The control: the same directory without `..` is the site's.
        write(root, "site/zensical.toml", "docs_dir = \"./docs/\"\n");
        assert_eq!(
            project(DocsProjects::default().for_dir(&canonical(&root.join("site")))).docs_dir,
            canonical(&root.join("site/docs"))
        );

        let absolute = canonical(&root.join("shared-docs"));
        write(
            root,
            "site/zensical.toml",
            &format!("docs_dir = '{}'\n", absolute.display()),
        );
        let message = invalid_message(DocsProjects::default().for_dir(&canonical(&root.join("site"))));
        assert!(message.contains("relative"), "{message}");
    }

    #[cfg(unix)]
    #[test]
    fn zensical_rejects_a_docs_dir_symlinked_out_of_the_project() {
        let temp = repo();
        let root = temp.path();
        write(root, "elsewhere/index.md", "");
        write(root, "site/zensical.toml", "docs_dir = \"docs\"\n");
        std::os::unix::fs::symlink(root.join("elsewhere"), root.join("site/docs")).unwrap();
        let message = invalid_message(DocsProjects::default().for_dir(&canonical(&root.join("site"))));
        assert!(message.contains("within the project"), "{message}");
    }

    #[cfg(unix)]
    #[test]
    fn a_file_reached_through_a_symlink_is_compared_canonically() {
        let temp = repo();
        let root = temp.path();
        write(root, "mkdocs.yml", "");
        fs::create_dir(root.join("docs")).unwrap();
        let outside = tempfile::tempdir().unwrap();
        let link = outside.path().join("link");
        std::os::unix::fs::symlink(root, &link).unwrap();
        let projects = DocsProjects::default();
        // An unsaved file in a subdirectory not created yet, named through the link.
        assert!(projects.for_file(&link.join("docs/new/page.md")).is_page);
    }

    #[test]
    fn lookups_are_cached_for_the_life_of_the_cache() {
        let temp = repo();
        let root = temp.path();
        write(root, "docs/index.md", "");
        let projects = DocsProjects::default();
        let docs = canonical(&root.join("docs"));
        let page = root.join("docs/index.md");
        assert_eq!(projects.for_dir(&docs), SiteLookup::None);
        assert!(!projects.for_file(&page).is_page);
        write(root, "mkdocs.yml", "");
        assert_eq!(projects.for_dir(&docs), SiteLookup::None, "cached");
        assert!(!projects.for_file(&page).is_page, "cached");
        let reloaded = DocsProjects::default();
        assert!(matches!(reloaded.for_dir(&docs), SiteLookup::Project(_)));
        assert!(reloaded.for_file(&page).is_page);
    }

    #[test]
    fn a_cached_ancestor_answers_for_a_new_subdirectory() {
        let temp = repo();
        let root = temp.path();
        write(root, "mkdocs.yml", "");
        write(root, "docs/a/index.md", "");
        write(root, "docs/b/index.md", "");
        let projects = DocsProjects::default();
        assert!(matches!(
            projects.for_dir(&canonical(&root.join("docs/a"))),
            SiteLookup::Project(_)
        ));
        // `docs/b` was never visited; its walk reaches the cached `docs`.
        fs::remove_file(root.join("mkdocs.yml")).unwrap();
        assert!(matches!(
            projects.for_dir(&canonical(&root.join("docs/b"))),
            SiteLookup::Project(_)
        ));
    }

    /// MkDocs checks that `docs_dir` exists with symlinks followed, then builds
    /// it with `..` resolved lexically: `link/../pages` is the `pages` beside
    /// the config, not the one beside the link's target, and when only the
    /// latter exists, the site has no pages until the former appears.
    #[cfg(unix)]
    #[test]
    fn a_docs_dir_with_dotdot_after_a_symlink_is_resolved_lexically() {
        let temp = repo();
        let root = temp.path();
        write(root, "mkdocs.yml", "docs_dir: link/../pages\n");
        write(root, "other/pages/index.md", "");
        fs::create_dir(root.join("other/sub")).unwrap();
        std::os::unix::fs::symlink("other/sub", root.join("link")).unwrap();
        let site = canonical(root);

        let projects = DocsProjects::default();
        assert_eq!(projects.for_dir(&site), SiteLookup::None);
        assert!(!projects.for_file(&root.join("other/pages/index.md")).is_page);

        write(root, "pages/index.md", "");
        assert_eq!(
            project(projects.for_dir(&site)).docs_dir,
            canonical(&root.join("pages"))
        );
        assert!(projects.for_file(&root.join("pages/index.md")).is_page);
        assert!(!projects.for_file(&root.join("other/pages/index.md")).is_page);

        // MkDocs rejects the config once the joined path names no directory.
        fs::remove_dir_all(root.join("other/pages")).unwrap();
        let projects = DocsProjects::default();
        assert_eq!(projects.for_dir(&site), SiteLookup::None);
        assert!(!projects.for_file(&root.join("pages/index.md")).is_page);
    }

    #[test]
    fn a_docs_directory_created_after_its_config_is_found_without_a_reset() {
        let temp = repo();
        let root = temp.path();
        write(root, "mkdocs.yml", "");
        let projects = DocsProjects::default();
        let site = canonical(root);
        assert_eq!(projects.for_dir(&site), SiteLookup::None, "no docs directory yet");
        write(root, "docs/index.md", "");
        assert!(matches!(projects.for_dir(&site), SiteLookup::Project(_)));
        assert!(projects.for_file(&root.join("docs/index.md")).is_page);
    }

    #[test]
    fn sources_name_the_config_and_every_inherited_file() {
        let temp = repo();
        let root = temp.path();
        write(root, "base/common.yml", "docs_dir: pages\n");
        write(root, "site/mkdocs.yml", "INHERIT: ../base/common.yml\n");
        write(root, "site/pages/index.md", "");
        write(root, "other/zensical.toml", "");
        let projects = DocsProjects::default();
        assert!(projects.sources().is_empty());
        assert!(projects.for_file(&root.join("site/pages/index.md")).is_page);
        projects.for_dir(&canonical(&root.join("other")));
        let expected: BTreeSet<PathBuf> = ["base/common.yml", "site/mkdocs.yml", "other/zensical.toml"]
            .iter()
            .map(|file| canonical(&root.join(file)))
            .collect();
        assert_eq!(projects.sources(), expected);
    }

    /// Replacing a symlinked parent changes the answer without touching the
    /// file it pointed at, so the link is a source by its own name too.
    #[cfg(unix)]
    #[test]
    fn a_symlinked_inherited_file_is_a_source_by_both_names() {
        let temp = repo();
        let root = temp.path();
        write(root, "shared/base.yml", "");
        write(root, "site/mkdocs.yml", "INHERIT: base.yml\n");
        std::os::unix::fs::symlink(root.join("shared/base.yml"), root.join("site/base.yml")).unwrap();
        let projects = DocsProjects::default();
        projects.for_dir(&canonical(&root.join("site")));
        let sources = projects.sources();
        assert!(
            sources.contains(&canonical(&root.join("shared/base.yml"))),
            "{sources:?}"
        );
        assert!(
            sources.contains(&canonical(&root.join("site")).join("base.yml")),
            "{sources:?}"
        );
    }

    /// Pointing a directory symlink on the way to an inherited file elsewhere
    /// changes the file without an event for it, so the link is a source too,
    /// also while the file it leads to is missing.
    #[cfg(unix)]
    #[test]
    fn a_symlinked_directory_on_the_way_to_an_inherited_file_is_a_source() {
        for target in ["v1", "missing"] {
            let temp = repo();
            let root = temp.path();
            write(root, "shared/v1/base.yml", "docs_dir: pages\n");
            write(root, "site/mkdocs.yml", "INHERIT: ../shared/current/base.yml\n");
            std::os::unix::fs::symlink(root.join("shared").join(target), root.join("shared/current")).unwrap();
            let projects = DocsProjects::default();
            projects.for_dir(&canonical(&root.join("site")));
            let sources = projects.sources();
            assert!(
                sources.contains(&canonical(&root.join("shared")).join("current")),
                "{target}: {sources:?}"
            );
            // A directory on the way that is no symlink is not a source.
            assert!(
                !sources.contains(&canonical(&root.join("shared"))),
                "{target}: {sources:?}"
            );
            if target == "v1" {
                assert!(
                    sources.contains(&canonical(&root.join("shared/v1/base.yml"))),
                    "{sources:?}"
                );
            }
        }
    }

    /// A docs directory reached through a symlink moves when the link is
    /// pointed elsewhere, with no event for any page or config, so each
    /// symlink on the way from the config's directory is a source.
    #[cfg(unix)]
    #[test]
    fn a_symlink_on_the_way_to_the_docs_directory_is_a_source() {
        let temp = repo();
        let root = temp.path();
        write(root, "mkdocs.yml", "docs_dir: site/pages\n");
        write(root, "old/pages/index.md", "");
        std::os::unix::fs::symlink(root.join("old"), root.join("site")).unwrap();
        let root = canonical(root);
        let projects = DocsProjects::default();
        assert!(projects.for_file(&root.join("old/pages/index.md")).is_page);
        let sources = projects.sources();
        assert!(sources.contains(&root.join("site")), "{sources:?}");
        // Neither the docs directory, no symlink here, nor the config's own
        // directory is one.
        assert!(!sources.contains(&root.join("site/pages")), "{sources:?}");
        assert!(!sources.contains(&root), "{sources:?}");
    }

    /// A docs directory symlink that leads to nothing yet makes no site, and
    /// pointing it at a directory makes one, so it is a source all the same.
    #[cfg(unix)]
    #[test]
    fn a_dangling_docs_directory_symlink_is_a_source() {
        let temp = repo();
        let root = temp.path();
        write(root, "mkdocs.yml", "");
        write(root, "pages/index.md", "");
        std::os::unix::fs::symlink("missing", root.join("docs")).unwrap();
        let root = canonical(root);
        let projects = DocsProjects::default();
        assert_eq!(projects.for_dir(&root), SiteLookup::None);
        let sources = projects.sources();
        assert!(sources.contains(&root.join("docs")), "{sources:?}");
    }

    /// rumdl names a file by its resolved path, so a page a symlink in the docs
    /// directory leads to is found there: the `README.md` a `docs/index.md`
    /// links to, and the files under a linked directory.
    #[cfg(unix)]
    #[test]
    fn a_file_a_symlink_in_the_docs_directory_leads_to_is_a_page() {
        let temp = repo();
        let root = temp.path();
        write(root, "mkdocs.yml", "");
        write(root, "README.md", "");
        write(root, "CONTRIBUTING.md", "");
        write(root, "shared/pages/guide.md", "");
        write(root, "shared/other.md", "");
        fs::create_dir(root.join("docs")).unwrap();
        std::os::unix::fs::symlink(root.join("README.md"), root.join("docs/index.md")).unwrap();
        std::os::unix::fs::symlink(root.join("shared/pages"), root.join("docs/more")).unwrap();
        // A cycle the walk has to leave.
        std::os::unix::fs::symlink(root.join("docs"), root.join("docs/more/again")).unwrap();
        let root = canonical(root);
        let projects = DocsProjects::default();
        for page in ["README.md", "shared/pages/guide.md"] {
            assert!(projects.for_file(&root.join(page)).is_page, "{page}");
        }
        for other in ["CONTRIBUTING.md", "shared/other.md"] {
            assert!(!projects.for_file(&root.join(other)).is_page, "{other}");
        }
    }

    /// The walk enters each directory once, also through a symlink back to
    /// a directory it has entered: a link cycle would otherwise be walked
    /// again on every lap until the path is too long to open.
    #[cfg(unix)]
    #[test]
    fn the_walk_for_linked_pages_enters_each_directory_once() {
        let temp = repo();
        let root = temp.path();
        write(root, "mkdocs.yml", "");
        write(root, "shared/pages/guide.md", "");
        fs::create_dir(root.join("docs")).unwrap();
        std::os::unix::fs::symlink(root.join("shared/pages"), root.join("docs/more")).unwrap();
        std::os::unix::fs::symlink(root.join("docs"), root.join("docs/more/again")).unwrap();
        std::os::unix::fs::symlink(root.join("shared/pages"), root.join("docs/more/same")).unwrap();
        let found = project(DocsProjects::default().for_dir(&canonical(root)));

        let (pages, _) = walk_pages_through_links(&found);

        assert_eq!(pages.dirs, vec![canonical(&root.join("shared/pages"))]);
        assert_eq!(
            pages.files,
            HashSet::from([canonical(&root.join("shared/pages/guide.md"))])
        );
    }

    #[test]
    fn a_missing_inherited_file_is_a_source() {
        let temp = repo();
        let root = temp.path();
        write(root, "mkdocs.yml", "INHERIT: base.yml\n");
        let projects = DocsProjects::default();
        projects.for_dir(&canonical(root));
        assert!(projects.sources().contains(&canonical(root).join("base.yml")));
    }

    #[test]
    fn a_missing_inherited_file_is_a_source_under_the_name_it_will_have() {
        let temp = repo();
        let root = temp.path();
        fs::create_dir(root.join("settings")).unwrap();
        write(root, "mkdocs.yml", "INHERIT: settings/../base.yml\n");
        let projects = DocsProjects::default();
        projects.for_dir(&canonical(root));
        assert!(
            projects.sources().contains(&canonical(root).join("base.yml")),
            "{:?}",
            projects.sources()
        );
    }

    /// MkDocs and Zensical skip a site config that is a symlink to nothing and
    /// fail when no other one opens, so it is a site that does not build. What
    /// it leads to is a source: creating that makes the site build.
    #[cfg(unix)]
    #[test]
    fn a_site_config_symlink_to_nothing_is_invalid() {
        let temp = repo();
        let root = temp.path();
        write(root, "docs/index.md", "");
        std::os::unix::fs::symlink("config/site.yml", root.join("mkdocs.yml")).unwrap();
        let root = canonical(root);
        let projects = DocsProjects::default();
        let message = invalid_message(projects.for_dir(&root));
        assert!(message.starts_with("mkdocs.yml cannot be read"), "{message}");
        let page = projects.for_file(&root.join("docs/index.md"));
        assert!(matches!(page.site, SiteLookup::Invalid { .. }), "{page:?}");
        let sources = projects.sources();
        assert!(sources.contains(&root.join("config/site.yml")), "{sources:?}");
        assert!(sources.contains(&root.join("mkdocs.yml")), "{sources:?}");

        // Once the target exists it is the site config.
        write(&root, "config/site.yml", "");
        assert_eq!(
            project(DocsProjects::default().for_dir(&root)).docs_dir,
            root.join("docs")
        );
    }

    /// The tools pass over a dangling symlink to the next name that opens, and
    /// creating its target makes it the one they choose.
    #[cfg(unix)]
    #[test]
    fn a_site_config_symlink_to_nothing_yields_to_the_next_name() {
        let temp = repo();
        let root = temp.path();
        write(root, "mkdocs.yml", "docs_dir: pages\n");
        write(root, "pages/index.md", "");
        std::os::unix::fs::symlink("missing.toml", root.join("zensical.toml")).unwrap();
        let root = canonical(root);
        let projects = DocsProjects::default();
        let site = project(projects.for_dir(&root));
        assert_eq!(site.config_file, root.join("mkdocs.yml"));
        assert_eq!(site.docs_dir, root.join("pages"));
        let sources = projects.sources();
        assert!(sources.contains(&root.join("missing.toml")), "{sources:?}");
    }

    /// An `INHERIT` parent that is a symlink to nothing is missing, and the
    /// file it leads to is a source as much as the link itself.
    #[cfg(unix)]
    #[test]
    fn the_target_of_a_dangling_inherited_symlink_is_a_source() {
        let temp = repo();
        let root = temp.path();
        write(root, "mkdocs.yml", "INHERIT: base.yml\n");
        std::os::unix::fs::symlink("shared/actual.yml", root.join("base.yml")).unwrap();
        let root = canonical(root);
        let projects = DocsProjects::default();
        let message = invalid_message(projects.for_dir(&root));
        assert!(message.contains("does not exist"), "{message}");
        let sources = projects.sources();
        assert!(sources.contains(&root.join("base.yml")), "{sources:?}");
        assert!(sources.contains(&root.join("shared/actual.yml")), "{sources:?}");
    }

    /// A page name in the docs directory makes a page of what it leads to,
    /// whatever that file is named.
    #[cfg(unix)]
    #[test]
    fn a_file_under_no_page_name_a_page_link_leads_to_is_a_page() {
        let temp = repo();
        let root = temp.path();
        write(root, "mkdocs.yml", "");
        write(root, "source.txt", "");
        write(root, "other.txt", "");
        fs::create_dir(root.join("docs")).unwrap();
        std::os::unix::fs::symlink("../source.txt", root.join("docs/index.md")).unwrap();
        let root = canonical(root);
        let projects = DocsProjects::default();
        assert!(projects.for_file(&root.join("source.txt")).is_page);
        // The control: a file no page name leads to is no page.
        assert!(!projects.for_file(&root.join("other.txt")).is_page);
    }

    /// A page link that leads through another link changes its target when
    /// that one is pointed elsewhere, so every link of the chain is a source,
    /// and so is a missing end; the file at the end is not.
    #[cfg(unix)]
    #[test]
    fn each_link_of_a_chain_from_the_docs_directory_is_a_source() {
        let temp = repo();
        let root = temp.path();
        write(root, "mkdocs.yml", "");
        write(root, "README.md", "");
        fs::create_dir(root.join("docs")).unwrap();
        std::os::unix::fs::symlink("README.md", root.join("current.md")).unwrap();
        std::os::unix::fs::symlink("../current.md", root.join("docs/index.md")).unwrap();
        std::os::unix::fs::symlink("../gone.md", root.join("docs/gone.md")).unwrap();
        let root = canonical(root);
        let projects = DocsProjects::default();
        assert!(projects.for_file(&root.join("README.md")).is_page);
        let sources = projects.sources();
        assert!(sources.contains(&root.join("docs/index.md")), "{sources:?}");
        assert!(sources.contains(&root.join("current.md")), "{sources:?}");
        assert!(sources.contains(&root.join("gone.md")), "{sources:?}");
        assert!(!sources.contains(&root.join("README.md")), "{sources:?}");
    }

    /// A symlink in a site's docs directory makes its target a page of that
    /// site also where a nearer site config, which does not build the target,
    /// lies between the two.
    #[cfg(unix)]
    #[test]
    fn a_page_linked_from_an_outer_site_past_a_nearer_one_is_a_page() {
        let temp = repo();
        let root = temp.path();
        write(root, "mkdocs.yml", "");
        write(root, "other/mkdocs.yml", "docs_dir: pages\n");
        write(root, "other/article.md", "");
        write(root, "other/plain.md", "");
        write(root, "other/pages/index.md", "");
        fs::create_dir(root.join("docs")).unwrap();
        std::os::unix::fs::symlink("../other/article.md", root.join("docs/article.md")).unwrap();
        let root = canonical(root);
        let projects = DocsProjects::default();
        let linked = projects.for_file(&root.join("other/article.md"));
        assert!(linked.is_page, "{linked:?}");
        assert_eq!(project(linked.site).config_file, root.join("mkdocs.yml"));
        // The nearer site still governs its own pages and the files no link
        // leads to.
        let own = projects.for_file(&root.join("other/pages/index.md"));
        assert!(own.is_page);
        assert_eq!(project(own.site).config_file, root.join("other/mkdocs.yml"));
        let plain = projects.for_file(&root.join("other/plain.md"));
        assert!(!plain.is_page, "{plain:?}");
        assert_eq!(project(plain.site).config_file, root.join("other/mkdocs.yml"));
    }

    /// A nearer site config that builds nothing, its docs directory missing,
    /// does not hide the outer site whose docs directory links to the file.
    #[cfg(unix)]
    #[test]
    fn a_page_linked_from_an_outer_site_past_one_that_builds_nothing_is_a_page() {
        let temp = repo();
        let root = temp.path();
        write(root, "mkdocs.yml", "");
        write(root, "sub/mkdocs.yml", "");
        write(root, "sub/README.md", "");
        fs::create_dir(root.join("docs")).unwrap();
        std::os::unix::fs::symlink("../sub/README.md", root.join("docs/index.md")).unwrap();
        let root = canonical(root);
        let projects = DocsProjects::default();
        let linked = projects.for_file(&root.join("sub/README.md"));
        assert!(linked.is_page, "{linked:?}");
        assert_eq!(project(linked.site).config_file, root.join("mkdocs.yml"));
        let unlinked = projects.for_file(&root.join("sub/other.md"));
        assert!(!unlinked.is_page, "the control: no link leads to it, {unlinked:?}");
    }

    /// A page created in a directory a symlink in the docs directory leads to
    /// is a page without a new walk of the docs directory.
    #[cfg(unix)]
    #[test]
    fn a_page_created_in_a_linked_directory_is_a_page() {
        let temp = repo();
        let root = temp.path();
        write(root, "mkdocs.yml", "");
        write(root, "shared/first.md", "");
        fs::create_dir(root.join("docs")).unwrap();
        std::os::unix::fs::symlink("../shared", root.join("docs/alias")).unwrap();
        let root = canonical(root);
        let projects = DocsProjects::default();
        assert!(projects.for_file(&root.join("shared/first.md")).is_page);
        write(&root, "shared/new.md", "");
        write(&root, "shared/sub/deep.md", "");
        write(&root, "elsewhere/new.md", "");
        assert!(projects.for_file(&root.join("shared/new.md")).is_page);
        assert!(projects.for_file(&root.join("shared/sub/deep.md")).is_page);
        assert!(!projects.for_file(&root.join("elsewhere/new.md")).is_page);
    }

    /// Every link of a symlink chain to a site config or an `INHERIT` parent
    /// is a source: pointing one elsewhere changes the config read.
    #[cfg(unix)]
    #[test]
    fn the_links_of_a_config_symlink_chain_are_sources() {
        for (config, inherit) in [("mkdocs.yml", None), ("base.yml", Some("INHERIT: base.yml\n"))] {
            let temp = repo();
            let root = temp.path();
            write(root, "one.yml", "docs_dir: pages\n");
            write(root, "pages/index.md", "");
            if let Some(child) = inherit {
                write(root, "mkdocs.yml", child);
            }
            std::os::unix::fs::symlink("one.yml", root.join("profile.yml")).unwrap();
            std::os::unix::fs::symlink("profile.yml", root.join(config)).unwrap();
            let root = canonical(root);
            let projects = DocsProjects::default();
            assert_eq!(
                project(projects.for_dir(&root)).docs_dir,
                root.join("pages"),
                "{config}"
            );
            let sources = projects.sources();
            // A site config's own name is watched in every directory a
            // lookup passes; an `INHERIT` parent is a source by its name.
            let own = inherit.map(|_| config);
            for source in ["profile.yml", "one.yml"].into_iter().chain(own) {
                assert!(
                    sources.contains(&root.join(source)),
                    "{config}: {source} in {sources:?}"
                );
            }
        }
    }

    /// MkDocs reads an inherited file's `docs_dir` only where the child leaves
    /// the key out: an explicit null, or an `!ENV` that resolves to nothing,
    /// sets it, and the default applies.
    #[test]
    fn a_null_docs_dir_in_the_child_overrides_the_parent_with_the_default() {
        let unset = "RUMDL_TEST_DOCS_PROJECT_CHILD_NULL_UNSET";
        // SAFETY: no other test reads or writes this variable.
        unsafe { std::env::remove_var(unset) };
        for child in [
            "docs_dir: null\n".to_string(),
            "docs_dir:\n".to_string(),
            "docs_dir: ~\n".to_string(),
            format!("docs_dir: !ENV {unset}\n"),
            format!("docs_dir: !ENV [{unset}]\n"),
            format!("docs_dir: !ENV [{unset}, null]\n"),
        ] {
            let temp = repo();
            let root = temp.path();
            write(root, "base.yml", "docs_dir: other\n");
            write(root, "mkdocs.yml", &format!("INHERIT: base.yml\n{child}"));
            fs::create_dir(root.join("docs")).unwrap();
            fs::create_dir(root.join("other")).unwrap();
            let found = project(DocsProjects::default().for_dir(&canonical(root)));
            assert_eq!(found.docs_dir, canonical(&root.join("docs")), "{child}");
        }
    }

    #[test]
    fn inherit_is_validated_even_when_the_child_sets_docs_dir() {
        let temp = repo();
        let root = temp.path();
        fs::create_dir(root.join("docs")).unwrap();
        write(root, "mkdocs.yml", "INHERIT: missing.yml\ndocs_dir: docs\n");
        let message = invalid_message(DocsProjects::default().for_dir(&canonical(root)));
        assert!(message.contains("missing.yml"), "{message}");

        write(root, "mkdocs.yml", "INHERIT: broken.yml\ndocs_dir: docs\n");
        write(root, "broken.yml", "docs_dir: [unclosed\n");
        let message = invalid_message(DocsProjects::default().for_dir(&canonical(root)));
        assert!(message.contains("broken.yml"), "{message}");
    }

    /// An environment variable's value is typed the way PyYAML types a plain
    /// scalar: empty or null means the default, and a number, boolean or date is
    /// no path at all.
    #[test]
    fn an_env_value_is_typed_as_yaml_types_it() {
        let var = "RUMDL_TEST_DOCS_PROJECT_ENV_TYPED";
        let cases: [(&str, Option<&str>); 13] = [
            ("", Some("docs")),
            ("~", Some("docs")),
            ("null", Some("docs")),
            ("from-env", Some("from-env")),
            ("1e3", Some("1e3")),
            ("5", None),
            ("0x1F", None),
            ("1.5", None),
            ("yes", None),
            ("Off", None),
            ("2024-01-01", None),
            ("=", None),
            ("<<", None),
        ];
        for (value, expected) in cases {
            // SAFETY: no other test reads or writes this variable, and the
            // lookup below reads it before the next iteration sets it again.
            unsafe { std::env::set_var(var, value) };
            let temp = repo();
            let root = temp.path();
            write(root, "mkdocs.yml", &format!("docs_dir: !ENV {var}\n"));
            for dir in ["docs", "from-env", "1e3", "5", "yes"] {
                fs::create_dir(root.join(dir)).unwrap();
            }
            let lookup = DocsProjects::default().for_dir(&canonical(root));
            match expected {
                Some(dir) => assert_eq!(project(lookup).docs_dir, canonical(&root.join(dir)), "{value:?}"),
                None => assert!(invalid_message(lookup).contains("string"), "{value:?}"),
            }
        }
    }

    /// `!ENV` reads a variable by the name as written, also a name YAML would
    /// type as a number or null, and rejects a name that is no scalar.
    #[test]
    fn an_env_name_is_read_as_written() {
        // Names unique to this test; `null` is a name no other test sets.
        let number = "4815162342";
        let null = "null";
        let unset = "4815162343";
        // SAFETY: no other test reads or writes these variables.
        unsafe {
            std::env::set_var(number, "from-number");
            std::env::set_var(null, "from-null");
            std::env::remove_var(unset);
        }
        let cases = [
            (format!("docs_dir: !ENV {number}\n"), Some("from-number")),
            ("docs_dir: !ENV null\n".to_string(), Some("from-null")),
            (
                format!("docs_dir: !ENV [{unset}, {number}, fallback]\n"),
                Some("from-number"),
            ),
            (format!("docs_dir: !ENV [{unset}, null, fallback]\n"), Some("from-null")),
            (format!("docs_dir: !ENV [{unset}, null]\n"), Some("docs")),
            (format!("docs_dir: !ENV [{unset}, fallback]\n"), Some("fallback")),
            (format!("docs_dir: !ENV [{unset}, {{a: b}}]\n"), Some("map-default")),
            (format!("docs_dir: !ENV [[{number}], fallback]\n"), None),
            (format!("docs_dir: !ENV [{number}, {{a: b}}, fallback]\n"), None),
            ("docs_dir: !ENV {a: b}\n".to_string(), None),
        ];
        for (content, expected) in cases {
            let temp = repo();
            let root = temp.path();
            write(root, "mkdocs.yml", &content);
            for dir in ["docs", "from-number", "from-null", "fallback"] {
                fs::create_dir(root.join(dir)).unwrap();
            }
            let lookup = DocsProjects::default().for_dir(&canonical(root));
            match expected {
                Some("map-default") => assert!(invalid_message(lookup).contains("string"), "{content}"),
                Some(dir) => assert_eq!(project(lookup).docs_dir, canonical(&root.join(dir)), "{content}"),
                None => assert!(invalid_message(lookup).contains("variable name"), "{content}"),
            }
        }
        // The name is read from the file that writes it, also an inherited one.
        let temp = repo();
        let root = temp.path();
        write(
            root,
            "base/base.yml",
            &format!("site_name: padding\ndocs_dir: !ENV {number}\n"),
        );
        write(root, "mkdocs.yml", "INHERIT: base/base.yml\n");
        fs::create_dir(root.join("from-number")).unwrap();
        let found = project(DocsProjects::default().for_dir(&canonical(root)));
        assert_eq!(found.docs_dir, canonical(&root.join("from-number")));
    }

    /// MkDocs merges an inherited document that is null as one that sets
    /// nothing, and fails on any other document that is no mapping.
    #[test]
    fn an_inherited_null_document_sets_nothing() {
        let cases = [
            ("null\n", true),
            ("~\n", true),
            ("!!null\n", true),
            ("--- null\n", true),
            ("---\n", true),
            ("# only a comment\n", true),
            ("false\n", false),
            ("0\n", false),
            ("\"\"\n", false),
            ("[]\n", false),
        ];
        for (base, accepted) in cases {
            let temp = repo();
            let root = temp.path();
            write(root, "base.yml", base);
            write(root, "mkdocs.yml", "INHERIT: base.yml\ndocs_dir: pages\n");
            fs::create_dir(root.join("pages")).unwrap();
            let lookup = DocsProjects::default().for_dir(&canonical(root));
            if accepted {
                assert_eq!(project(lookup).docs_dir, canonical(&root.join("pages")), "{base:?}");
            } else {
                assert!(invalid_message(lookup).contains("cannot be parsed"), "{base:?}");
            }
        }
    }

    /// MkDocs reads a config as PyYAML decodes it: UTF-8, with or without a
    /// byte order mark, or UTF-16 behind one; anything else fails to load.
    #[test]
    fn a_site_config_is_decoded_as_mkdocs_decodes_it() {
        let text = "docs_dir: pages\n";
        let utf16 = |bom: &[u8], to_bytes: fn(u16) -> [u8; 2]| {
            let mut bytes = bom.to_vec();
            bytes.extend(text.encode_utf16().flat_map(to_bytes));
            bytes
        };
        let le = utf16(&[0xFF, 0xFE], u16::to_le_bytes);
        let be = utf16(&[0xFE, 0xFF], u16::to_be_bytes);
        let mut odd = le.clone();
        odd.push(b'x');
        let mut unpaired = le.clone();
        unpaired.extend([0x00, 0xD8]);
        let cases: [(Vec<u8>, bool); 7] = [
            ([&[0xEF, 0xBB, 0xBF][..], text.as_bytes()].concat(), true),
            (le.clone(), true),
            (be, true),
            (le[2..].to_vec(), false),
            (odd, false),
            (unpaired, false),
            (text.chars().flat_map(|c| (c as u32).to_le_bytes()).collect(), false),
        ];
        for (bytes, accepted) in cases {
            for inherited in [false, true] {
                let temp = repo();
                let root = temp.path();
                fs::create_dir(root.join("pages")).unwrap();
                fs::create_dir(root.join("docs")).unwrap();
                let file = if inherited {
                    write(root, "mkdocs.yml", "INHERIT: base.yml\n");
                    "base.yml"
                } else {
                    "mkdocs.yml"
                };
                fs::write(root.join(file), &bytes).unwrap();
                let lookup = DocsProjects::default().for_dir(&canonical(root));
                if accepted {
                    assert_eq!(project(lookup).docs_dir, canonical(&root.join("pages")), "{bytes:?}");
                } else {
                    let message = invalid_message(lookup);
                    assert!(message.contains("cannot be"), "{bytes:?}: {message}");
                }
            }
        }
    }

    /// An inherited `docs_dir` that a nearer file overrides is never used, so
    /// MkDocs builds the site whatever its tag, and fails only on a malformed
    /// `!ENV`, which it rejects while loading the file.
    #[test]
    fn an_overridden_inherited_docs_dir_is_not_resolved() {
        let cases = [
            // (site config, middle file, base file's docs_dir, accepted)
            (
                "INHERIT: base.yml\ndocs_dir: pages\n",
                None,
                "!relative $config_dir/thing",
                true,
            ),
            ("INHERIT: base.yml\ndocs_dir: pages\n", None, "!!binary aGk=", true),
            ("INHERIT: base.yml\ndocs_dir: pages\n", None, "!ENV [[X], y]", false),
            // The default of an overridden `!ENV` is never used either.
            (
                "INHERIT: base.yml\ndocs_dir: pages\n",
                None,
                "!ENV [RUMDL_TEST_DOCS_PROJECT_OVERRIDDEN_UNSET, !relative $config_dir/thing]",
                true,
            ),
            (
                "INHERIT: base.yml\ndocs_dir: pages\n",
                None,
                "!ENV [RUMDL_TEST_DOCS_PROJECT_OVERRIDDEN_UNSET, 5]",
                true,
            ),
            (
                "INHERIT: mid.yml\n",
                Some("INHERIT: base.yml\ndocs_dir: pages\n"),
                "!relative $config_dir/thing",
                true,
            ),
            (
                "INHERIT: mid.yml\n",
                Some("INHERIT: base.yml\ndocs_dir: pages\n"),
                "!ENV [[X], y]",
                false,
            ),
            // Overridden from two files up, past one that sets no docs_dir.
            (
                "INHERIT: mid.yml\ndocs_dir: pages\n",
                Some("INHERIT: base.yml\n"),
                "!relative $config_dir/thing",
                true,
            ),
            ("INHERIT: base.yml\n", None, "!relative $config_dir/thing", false),
        ];
        for (site, middle, base, accepted) in cases {
            let temp = repo();
            let root = temp.path();
            write(root, "mkdocs.yml", site);
            if let Some(middle) = middle {
                write(root, "mid.yml", middle);
            }
            write(root, "base.yml", &format!("docs_dir: {base}\n"));
            for dir in ["docs", "pages", "thing"] {
                fs::create_dir(root.join(dir)).unwrap();
            }
            let lookup = DocsProjects::default().for_dir(&canonical(root));
            if accepted {
                assert_eq!(
                    project(lookup).docs_dir,
                    canonical(&root.join("pages")),
                    "{site} {base}"
                );
            } else {
                let message = invalid_message(lookup);
                let expected = if base.starts_with("!ENV") {
                    "variable name"
                } else {
                    "cannot resolve"
                };
                assert!(message.contains(expected), "{site} {base}: {message}");
            }
        }
    }

    #[test]
    fn mkdocs_rejects_its_own_directory_as_docs_dir() {
        for docs_dir in [".", "./", "../site", "docs/.."] {
            let temp = repo();
            let root = temp.path();
            write(root, "site/mkdocs.yml", &format!("docs_dir: '{docs_dir}'\n"));
            fs::create_dir(root.join("site/docs")).unwrap();
            let message = invalid_message(DocsProjects::default().for_dir(&canonical(&root.join("site"))));
            assert!(message.contains("directory"), "{docs_dir}: {message}");
        }
    }

    /// MkDocs follows symlinks while it walks the docs directory, so a page is
    /// found by the path it has inside the site, wherever the bytes live.
    #[cfg(unix)]
    #[test]
    fn a_page_reached_through_a_symlink_inside_the_site_is_a_page() {
        let shared = tempfile::tempdir().unwrap();
        write(shared.path(), "pages/index.md", "");
        write(shared.path(), "page.md", "");

        let temp = repo();
        let root = temp.path();
        write(root, "linked-dir/mkdocs.yml", "");
        std::os::unix::fs::symlink(shared.path().join("pages"), root.join("linked-dir/docs")).unwrap();
        write(root, "linked-file/mkdocs.yml", "");
        fs::create_dir_all(root.join("linked-file/docs")).unwrap();
        std::os::unix::fs::symlink(shared.path().join("page.md"), root.join("linked-file/docs/index.md")).unwrap();
        write(root, "linked-sub/mkdocs.yml", "");
        fs::create_dir_all(root.join("linked-sub/docs")).unwrap();
        std::os::unix::fs::symlink(shared.path().join("pages"), root.join("linked-sub/docs/sub")).unwrap();

        for page in [
            "linked-dir/docs/index.md",
            "linked-file/docs/index.md",
            "linked-sub/docs/sub/index.md",
        ] {
            assert!(builds(root, page), "{page}");
            // The same spelling relative to the working directory.
            let relative = pathdiff_from_cwd(&root.join(page));
            assert!(
                DocsProjects::default().for_file(&relative).is_page,
                "{page} as {relative:?}"
            );
        }
        // Control: the shared bytes, named where they live, belong to no site.
        assert!(!DocsProjects::default().for_file(&shared.path().join("page.md")).is_page);
    }

    /// `path` spelled relative to the working directory, through `..` where it
    /// lies elsewhere.
    #[cfg(unix)]
    fn pathdiff_from_cwd(path: &Path) -> PathBuf {
        let cwd = std::env::current_dir().unwrap();
        let common = cwd
            .ancestors()
            .find(|ancestor| path.starts_with(ancestor))
            .unwrap()
            .to_path_buf();
        let ups = cwd.strip_prefix(&common).unwrap().components().count();
        let mut relative: PathBuf = std::iter::repeat_n("..", ups).collect();
        relative.push(path.strip_prefix(&common).unwrap());
        relative
    }

    #[test]
    fn a_cached_file_lookup_is_rechecked_when_its_docs_directory_appears() {
        let temp = repo();
        let root = temp.path();
        write(root, "mkdocs.yml", "");
        let projects = DocsProjects::default();
        let page = root.join("docs/index.md");
        assert!(!projects.for_file(&page).is_page, "no docs directory yet");
        write(root, "docs/index.md", "");
        assert!(projects.for_file(&page).is_page);
    }
}
