//! File-level caching for lint results
//!
//! Inspired by Ruff's caching implementation, this module provides fast caching
//! of lint results to avoid re-checking unchanged files.
//!
//! Cache key: (file_content_hash, flavor, config_hash, rules_hash, dependency_fingerprint)
//! Cache value: `Vec<LintWarning>`
//! Storage: .rumdl_cache/{version}/{hash}_{flavor}_{rules}.json
//!
//! The flavor is part of the key because it is resolved per file (per-file
//! patterns, file names) rather than by the config hash, and the same bytes can
//! lint differently under two flavors.

use rumdl_lib::config::{ConfigSource, MarkdownFlavor, SourcedValue};
use rumdl_lib::rule::{CacheDependency, LintWarning};
use rumdl_lib::utils::atomic_write::create_unlinked;
use rumdl_lib::workspace_index::{CACHE_FILE_NAME, CACHE_MAGIC};
use serde::{Deserialize, Serialize};
use std::cell::Cell;
use std::fs;
use std::io::{BufReader, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Per-process counter that disambiguates concurrent temp files written by
/// `atomic_write`. Combined with the process id, this guarantees a unique
/// temp path even when many threads write to the same cache key at once.
static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Write `bytes` to `target` atomically by writing to a sibling temp file
/// and renaming into place. Required because parallel workers may produce
/// identical cache keys (same content + config + rules) for different files,
/// and concurrent `fs::write` calls to the same path can interleave bytes
/// because `CacheEntry.timestamp` differs per write.
fn atomic_write(target: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let counter = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    #[cfg(not(target_arch = "wasm32"))]
    let tmp_path = target.with_extension(format!("tmp.{}.{counter}", std::process::id()));
    // pid not available on WASI
    #[cfg(target_arch = "wasm32")]
    let tmp_path = target.with_extension(format!("tmp.{counter}"));
    let written = create_unlinked(&tmp_path).and_then(|mut file| file.write_all(bytes));
    match written.and_then(|()| fs::rename(&tmp_path, target)) {
        Ok(()) => Ok(()),
        Err(e) => {
            let _ = fs::remove_file(&tmp_path);
            Err(e)
        }
    }
}

/// Reason a cache lookup could not be used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CacheMissReason {
    Disabled,
    MissingEntry { path: PathBuf },
    UnreadableEntry { path: PathBuf, error: String },
    InvalidEntry { path: PathBuf, error: String },
    FileChanged,
    ConfigChanged,
    RulesChanged,
    CrossFileStateUnavailable,
    CrossFileStateChanged,
    VersionChanged { cached: String, current: &'static str },
}

impl std::fmt::Display for CacheMissReason {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Disabled => write!(f, "cache is disabled"),
            Self::MissingEntry { path } => write!(f, "no cache entry at {}", path.display()),
            Self::UnreadableEntry { path, error } => {
                write!(f, "could not read cache entry at {}: {error}", path.display())
            }
            Self::InvalidEntry { path, error } => {
                write!(f, "cache entry at {} is invalid: {error}", path.display())
            }
            Self::FileChanged => write!(f, "file content hash changed"),
            Self::ConfigChanged => write!(f, "configuration hash changed"),
            Self::RulesChanged => write!(f, "enabled rules hash changed"),
            Self::CrossFileStateUnavailable => write!(f, "cross-file dependency state is unavailable"),
            Self::CrossFileStateChanged => write!(f, "cross-file dependency state changed"),
            Self::VersionChanged { cached, current } => {
                write!(f, "rumdl version changed from {cached} to {current}")
            }
        }
    }
}

/// Cache statistics for reporting
#[derive(Debug, Default, Clone)]
pub struct CacheStats {
    pub hits: usize,
    pub misses: usize,
    pub writes: usize,
}

impl CacheStats {
    #[cfg(test)]
    pub fn hit_rate(&self) -> f64 {
        let total = self.hits + self.misses;
        if total == 0 {
            0.0
        } else {
            (self.hits as f64 / total as f64) * 100.0
        }
    }
}

/// A cache entry stored on disk
#[derive(Debug, Serialize, Deserialize)]
struct CacheEntry {
    /// Blake3 hash of file content
    file_hash: String,
    /// Blake3 hash of config
    config_hash: String,
    /// Blake3 hash of enabled rules (sorted rule names)
    rules_hash: String,
    /// rumdl version
    version: String,
    /// Cached lint warnings
    warnings: Vec<LintWarning>,
    /// The source of a freshly computed report. Ordinary cache consumers keep
    /// their existing validation; reuse between commands additionally requires
    /// this identity because per-file ignores can vary by path.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    source_path: Option<String>,
    /// Filesystem state that active per-file rules depend on.
    ///
    /// Older entries omit this field. They remain usable when no active rule
    /// needs cross-file state, but cannot validate an MD057 result.
    #[serde(default)]
    dependency_fingerprint: Option<String>,
    /// Timestamp when cached (Unix timestamp)
    timestamp: i64,
}

/// A formatter fixed point, stored separately from complete lint reports.
/// Only self-contained built-in formatting requests may create these entries.
#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
struct FormatStabilityEntry {
    source_path: String,
    file_hash: String,
    flavor: MarkdownFlavor,
    config_hash: String,
    rules_hash: String,
    version: String,
}

impl FormatStabilityEntry {
    fn new(source_path: &str, file_hash: &str, flavor: MarkdownFlavor, config_hash: &str, rules_hash: &str) -> Self {
        Self {
            source_path: source_path.to_owned(),
            file_hash: file_hash.to_owned(),
            flavor,
            config_hash: config_hash.to_owned(),
            rules_hash: rules_hash.to_owned(),
            version: VERSION.to_owned(),
        }
    }
}

/// The cache directory used when nothing configures one.
pub const DEFAULT_CACHE_DIR: &str = ".rumdl_cache";

const GITIGNORE: (&str, &str) = (".gitignore", "# Automatically created by rumdl.\n*\n");
const CACHEDIR_TAG: (&str, &str) = (
    "CACHEDIR.TAG",
    "Signature: 8a477f597d28d172789f06886806bc55\n# This file is a cache directory tag created by rumdl.\n",
);

/// Why a cache directory is not used.
///
/// The project's files are untrusted: linting a cloned repository must not
/// write to or delete from a directory that only the repository chose.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CacheDirRefusal {
    /// The project's configuration places the cache outside the project. The
    /// value is left out: it may come from an `extends` target, whose contents
    /// are not quoted back.
    ConfiguredOutside,
    /// A symlink stored in the project leads the cache directory out of it.
    SymlinkedOutside(PathBuf),
}

impl std::fmt::Display for CacheDirRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ConfiguredOutside => write!(
                f,
                "the project's `cache-dir` is outside the project and is not used; \
                 to cache there, set RUMDL_CACHE_DIR"
            ),
            Self::SymlinkedOutside(path) => write!(
                f,
                "the cache directory {} leads through a symlink to a location outside the project and is not used; \
                 to cache there, set RUMDL_CACHE_DIR to that location",
                path.display()
            ),
        }
    }
}

/// Resolve the cache directory from its layered sources, in precedence order:
/// an explicit CLI flag, `RUMDL_CACHE_DIR`, the config `cache-dir`, then
/// [`DEFAULT_CACHE_DIR`].
///
/// A leading `~/` expands to the home directory. A path that is still relative
/// resolves against `project_root`, except for [`DEFAULT_CACHE_DIR`] when an
/// explicit `--config` path was passed (in which case it stays relative to the
/// current working directory rather than the external config's directory). Both
/// `check` and `clean` resolve through here: a divergence between them would
/// leave `rumdl clean` wiping a different directory than the one `check` filled.
///
/// The user (flag, environment, inline override, user configuration) may place
/// the cache anywhere. The project's configuration may place it only inside the
/// project, and no symlink stored in the project may carry it out.
pub fn resolve_cache_dir(
    cli: Option<&str>,
    config: Option<&SourcedValue<String>>,
    project_root: Option<&Path>,
    explicit_config: bool,
) -> Result<PathBuf, CacheDirRefusal> {
    let env = std::env::var("RUMDL_CACHE_DIR").ok();
    resolve_cache_dir_with_env(cli, env.as_deref(), config, project_root, explicit_config)
}

fn resolve_cache_dir_with_env(
    cli: Option<&str>,
    env: Option<&str>,
    config: Option<&SourcedValue<String>>,
    project_root: Option<&Path>,
    explicit_config: bool,
) -> Result<PathBuf, CacheDirRefusal> {
    let (configured, user_chosen, is_default) = match (cli.or(env), config) {
        (Some(value), _) => (value, true, false),
        (None, Some(config)) => {
            let user_chosen = matches!(config.source, ConfigSource::Cli | ConfigSource::UserConfig);
            (config.value.as_str(), user_chosen, false)
        }
        (None, None) => (DEFAULT_CACHE_DIR, true, true),
    };

    let mut cache_dir = PathBuf::from(rumdl_lib::discovery::expand_home_prefix(configured).as_ref());
    let base = project_root.filter(|_| !(is_default && explicit_config));
    if let Some(root) = base
        && cache_dir.is_relative()
    {
        cache_dir = root.join(cache_dir);
    }

    let boundary = match base {
        Some(root) => root.to_path_buf(),
        None => project_around_working_dir(project_root),
    };

    match locate(&cache_dir, &boundary) {
        Location::Inside => Ok(cache_dir),
        Location::Outside if user_chosen => Ok(cache_dir),
        Location::LinkedOutside if user_chosen => Err(CacheDirRefusal::SymlinkedOutside(cache_dir)),
        Location::Outside | Location::LinkedOutside => Err(CacheDirRefusal::ConfiguredOutside),
    }
}

/// The project the working directory belongs to: `project_root` if that contains
/// it, else the enclosing repository, else the working directory itself.
fn project_around_working_dir(project_root: Option<&Path>) -> PathBuf {
    let working_dir = follow(Path::new("."), None).path;
    project_root
        .map(|root| follow(root, None).path)
        .filter(|root| working_dir.starts_with(root))
        .or_else(|| {
            let repository = working_dir.ancestors().find(|dir| dir.join(".git").exists());
            repository.map(Path::to_path_buf)
        })
        .unwrap_or(working_dir)
}

/// Where a path ends up relative to a project directory, symlinks followed.
#[derive(Debug, PartialEq, Eq)]
enum Location {
    Inside,
    /// Outside, or passing through a directory outside that does not exist and
    /// would be created, without a symlink stored in the project being involved.
    Outside,
    /// Taken outside, or nowhere, by a symlink stored in the project.
    LinkedOutside,
}

/// Locate `path` relative to `project`. Neither has to exist.
fn locate(path: &Path, project: &Path) -> Location {
    let project = follow(project, None).path;
    let followed = follow(path, Some(&project));
    if followed.linked_outside {
        Location::LinkedOutside
    } else if followed.path.starts_with(&project) && !followed.missing_outside {
        Location::Inside
    } else {
        Location::Outside
    }
}

/// Where a path leads, and how it relates to a project on the way there.
struct Followed {
    path: PathBuf,
    /// A symlink stored inside the project led out of it.
    linked_outside: bool,
    /// A `..` left a directory that is outside the project and does not exist.
    missing_outside: bool,
}

/// Follow `path` one component at a time, the way the filesystem does, so `..`
/// applies to a symlink's target and components that do not exist yet are kept.
fn follow(path: &Path, project: Option<&Path>) -> Followed {
    // An empty path names the working directory, but cannot be made absolute.
    let path = Path::new(".").join(path);
    let absolute = std::path::absolute(&path).unwrap_or(path);
    let mut current = PathBuf::new();
    let mut linked_outside = false;
    let mut missing_outside = false;
    for component in absolute.components() {
        match component {
            Component::CurDir => continue,
            Component::ParentDir => {
                missing_outside |= project.is_some_and(|project| !current.starts_with(project)) && !current.exists();
                current.pop();
                continue;
            }
            // `C:` alone names the drive's current directory, not its root.
            Component::Prefix(_) => {
                current.push(component);
                continue;
            }
            Component::RootDir | Component::Normal(_) => {}
        }
        let stored_in_project = project.is_some_and(|project| current.starts_with(project));
        current.push(component);
        let is_link = fs::symlink_metadata(&current).is_ok_and(|metadata| metadata.is_symlink());
        let target = fs::canonicalize(&current);
        if is_link && stored_in_project {
            // A dangling link has no target to judge, so it does not count as inside.
            linked_outside |= !target
                .as_ref()
                .is_ok_and(|target| project.is_some_and(|project| target.starts_with(project)));
        }
        if let Ok(target) = target {
            current = target;
        }
    }
    Followed {
        path: current,
        linked_outside,
        missing_outside,
    }
}

/// Whether `name` is a directory name rumdl gives a version's entries.
fn is_version_dir_name(name: &str) -> bool {
    let is_number = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
    name == VERSION || (name.split('.').count() == 3 && name.split('.').all(is_number))
}

/// Whether `suffix` ends a temporary file name: `.tmp`, then up to two numbers.
fn is_temp_suffix(suffix: &str) -> bool {
    let mut parts = suffix.split('.');
    parts.next() == Some("")
        && parts.next() == Some("tmp")
        && parts.clone().count() <= 2
        && parts.all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
}

/// Whether `name` is a cache entry of this or an earlier rumdl version, as
/// `.json` or as the temporary file it is written through:
/// - lint report: `<hash>`, `<hash>_<rules>` or `<hash>_<flavor>_<rules>`
/// - formatter fixed point: `format-<hash>_<hash>[_<flavor>]_<rules>`
fn is_entry_name(name: &str) -> bool {
    let is_hex =
        |part: &str, len: usize| part.len() == len && part.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
    let is_flavor = |part: &str| {
        part.parse::<MarkdownFlavor>()
            .is_ok_and(|flavor| flavor.to_string() == part)
    };
    // `<rules>` or `<flavor>_<rules>`; a flavor name may contain an underscore.
    let is_flavor_and_rules = |part: &str| match part.rsplit_once('_') {
        Some((flavor, rules)) => is_flavor(flavor) && is_hex(rules, 16),
        None => is_hex(part, 16),
    };

    let Some((stem, suffix)) = name.find('.').map(|dot| name.split_at(dot)) else {
        return false;
    };
    if suffix != ".json" && !is_temp_suffix(suffix) {
        return false;
    }
    if let Some(stem) = stem.strip_prefix("format-") {
        let mut parts = stem.splitn(3, '_');
        return parts.next().is_some_and(|hash| is_hex(hash, 64))
            && parts.next().is_some_and(|hash| is_hex(hash, 64))
            && parts.next().is_some_and(is_flavor_and_rules);
    }
    match stem.split_once('_') {
        Some((hash, rest)) => is_hex(hash, 64) && (is_hex(rest, 8) || is_flavor_and_rules(rest)),
        None => is_hex(stem, 64),
    }
}

/// Whether `name` is the workspace index or a temporary file it is written through.
fn is_index_name(name: &str) -> bool {
    name.strip_prefix(CACHE_FILE_NAME)
        .is_some_and(|suffix| suffix.is_empty() || is_temp_suffix(suffix))
}

/// The fields of a cache entry that say which entry it is. Every version has
/// written them.
#[derive(Deserialize)]
struct EntryIdentity {
    file_hash: String,
    #[serde(rename = "config_hash")]
    _config_hash: String,
    version: String,
}

/// Whether the file `name` at `path` is a cache entry: it has the name of one,
/// and records the hash in that name and the version its directory is named for.
/// So is an empty temporary file, which an interrupted write leaves.
fn is_entry(name: &str, path: &Path) -> std::io::Result<bool> {
    if !is_entry_name(name) {
        return Ok(false);
    }
    let file = fs::File::open(path)?;
    if file.metadata()?.len() == 0 {
        return Ok(!name.ends_with(".json"));
    }
    // Parsed as a stream: the file may be a large one that is not rumdl's.
    let entry: EntryIdentity = match serde_json::from_reader(BufReader::new(file)) {
        Ok(entry) => entry,
        Err(e) if e.is_io() => return Err(e.into()),
        Err(_) => return Ok(false),
    };
    // A formatter entry has the hash of the source path before the content's.
    let from_file_hash = name
        .strip_prefix("format-")
        .and_then(|rest| rest.split_once('_'))
        .map_or(name, |(_, rest)| rest);
    let version = path.parent().and_then(Path::file_name).and_then(|dir| dir.to_str());
    Ok(entry.file_hash.len() == 64
        && from_file_hash.starts_with(&entry.file_hash)
        && version == Some(entry.version.as_str()))
}

/// Whether the file `name` at `path` is a workspace index: it has the name of
/// one and starts with its signature. So is an empty temporary file, which an
/// interrupted write leaves.
fn is_index(name: &str, path: &Path) -> std::io::Result<bool> {
    if !is_index_name(name) {
        return Ok(false);
    }
    let mut head = Vec::new();
    fs::File::open(path)?
        .take(CACHE_MAGIC.len() as u64)
        .read_to_end(&mut head)?;
    Ok(head == CACHE_MAGIC || (head.is_empty() && name != CACHE_FILE_NAME))
}

/// Whether `path` itself is a symlink. A trailing separator, which would make the
/// filesystem look at the target instead, is ignored.
fn is_symlink(path: &Path) -> bool {
    let path: PathBuf = path.components().collect();
    fs::symlink_metadata(path).is_ok_and(|metadata| metadata.is_symlink())
}

/// What a removal deleted.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Removed {
    pub files: usize,
    pub bytes: u64,
}

/// Remove the regular files directly in `dir` that `is_ours` accepts, then `dir`
/// itself if that emptied it, or if it was empty and `is_own_dir`. Symlinks and
/// subdirectories stay.
fn remove_own_files(
    dir: &Path,
    is_own_dir: bool,
    removed: &mut Removed,
    is_ours: impl Fn(&str, &Path) -> std::io::Result<bool>,
) -> std::io::Result<()> {
    let mut kept_any = false;
    let mut removed_any = false;
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let file_name = entry.file_name();
        let is_own_file = match file_name.to_str() {
            Some(name) if entry.file_type()?.is_file() => match is_ours(name, &path) {
                // A concurrent run removed it.
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    removed_any = true;
                    continue;
                }
                is_ours => is_ours?,
            },
            _ => false,
        };
        if !is_own_file {
            kept_any = true;
            continue;
        }
        removed_any = true;
        let bytes = entry.metadata().map_or(0, |metadata| metadata.len());
        match fs::remove_file(&path) {
            Ok(()) => {
                removed.files += 1;
                removed.bytes += bytes;
            }
            // A concurrent run removed it.
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
    }
    if kept_any || !(removed_any || is_own_dir) {
        return Ok(());
    }
    // A symlinked cache directory stays: removing its target leaves the link dangling.
    if is_symlink(dir) {
        return Ok(());
    }
    // Without a trailing `.`, which cannot be removed.
    match fs::remove_dir(dir.components().collect::<PathBuf>()) {
        // A concurrent run added a file or removed the directory.
        Err(e)
            if !matches!(
                e.kind(),
                std::io::ErrorKind::DirectoryNotEmpty | std::io::ErrorKind::NotFound
            ) =>
        {
            Err(e)
        }
        _ => Ok(()),
    }
}

/// File-level cache for lint results
pub struct LintCache {
    /// Base cache directory (e.g., .rumdl_cache/)
    cache_dir: PathBuf,
    /// Whether caching is enabled
    enabled: bool,
    /// Cache statistics
    stats: Mutex<CacheStats>,
}

impl LintCache {
    /// Create a new cache instance
    ///
    /// # Arguments
    /// * `cache_dir` - Base directory for cache (e.g., ".rumdl_cache")
    /// * `enabled` - Whether caching is enabled
    pub fn new(cache_dir: PathBuf, enabled: bool) -> Self {
        Self {
            cache_dir,
            enabled,
            stats: Mutex::new(CacheStats::default()),
        }
    }

    fn record_hit(&self) {
        if let Ok(mut stats) = self.stats.lock() {
            stats.hits += 1;
        }
    }

    fn record_miss(&self) {
        if let Ok(mut stats) = self.stats.lock() {
            stats.misses += 1;
        }
    }

    fn record_write(&self) {
        if let Ok(mut stats) = self.stats.lock() {
            stats.writes += 1;
        }
    }

    /// Compute Blake3 hash of content
    pub fn hash_content(content: &str) -> String {
        #[cfg(feature = "profiling")]
        let start = std::time::Instant::now();
        let hash = blake3::hash(content.as_bytes()).to_hex().to_string();
        #[cfg(feature = "profiling")]
        rumdl_lib::profiling::record_duration("cache: hash content", start.elapsed());
        hash
    }

    /// Compute hash of config.
    ///
    /// The hash must be stable across repeated loads of the same config file:
    /// otherwise warm-cache runs see spurious "configuration hash changed" misses.
    /// Hashing serialized JSON means every map field reachable from `Config`
    /// must iterate in a deterministic order. Use `BTreeMap` for keyed config
    /// (sorted), `IndexMap` when config-file order is semantically required
    /// (e.g. `per-file-flavor`'s first-match-wins), or `Vec` for ordered lists.
    /// Never use `HashMap` in a serialized config field — Rust's `RandomState`
    /// randomizes iteration per-instance and breaks this invariant.
    pub fn hash_config(config: &rumdl_lib::config::Config) -> String {
        #[cfg(feature = "profiling")]
        let start = std::time::Instant::now();
        // Serialize config to JSON and hash it
        // If serialization fails, return a default hash
        // `withheld_rule_values` is not serialized, but it decides whether a
        // warning may quote a rule's settings, so the warnings depend on it.
        let config_json = serde_json::to_string(&(config, &config.withheld_rule_values)).unwrap_or_default();
        let hash = blake3::hash(config_json.as_bytes()).to_hex().to_string();
        #[cfg(feature = "profiling")]
        rumdl_lib::profiling::record_duration("cache: hash config", start.elapsed());
        hash
    }

    /// Compute hash of enabled rules (Ruff-style)
    /// This ensures different rule configurations get different cache entries
    pub fn hash_rules(rules: &[Box<dyn rumdl_lib::rule::Rule>]) -> String {
        #[cfg(feature = "profiling")]
        let start = std::time::Instant::now();
        // Sort rule names for deterministic hashing
        let mut rule_names: Vec<&str> = rules.iter().map(|r| r.name()).collect();
        rule_names.sort_unstable();

        // Hash the sorted rule names
        let rules_str = rule_names.join(",");
        let hash = blake3::hash(rules_str.as_bytes()).to_hex().to_string();
        #[cfg(feature = "profiling")]
        rumdl_lib::profiling::record_duration("cache: hash rules", start.elapsed());
        hash
    }

    /// Get the cache file path for a given content and config hash
    /// Includes rules_hash in filename to separate different rule configurations
    fn cache_file_path(&self, file_hash: &str, flavor: MarkdownFlavor, rules_hash: &str) -> PathBuf {
        // Use 16 chars of rules_hash to reduce collision probability
        // (8 chars = 2^32 combinations, 16 chars = 2^64 combinations)
        let short_rules_hash = &rules_hash[..16];
        self.cache_dir
            .join(VERSION)
            .join(format!("{file_hash}_{flavor}_{short_rules_hash}.json"))
    }

    fn format_cache_path(
        &self,
        source_path: &str,
        file_hash: &str,
        flavor: MarkdownFlavor,
        rules_hash: &str,
    ) -> PathBuf {
        let path_hash = blake3::hash(source_path.as_bytes());
        self.cache_dir.join(VERSION).join(format!(
            "format-{path_hash}_{file_hash}_{flavor}_{}.json",
            &rules_hash[..16]
        ))
    }

    /// Check a format-only fixed point without interpreting it as a lint report.
    pub(crate) fn format_is_stable(
        &self,
        source_path: &str,
        file_hash: &str,
        flavor: MarkdownFlavor,
        config_hash: &str,
        rules_hash: &str,
    ) -> bool {
        if !self.enabled {
            return false;
        }
        let path = self.format_cache_path(source_path, file_hash, flavor, rules_hash);
        let expected = FormatStabilityEntry::new(source_path, file_hash, flavor, config_hash, rules_hash);
        let hit = fs::read(path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<FormatStabilityEntry>(&bytes).ok())
            .is_some_and(|entry| entry == expected);
        if hit {
            self.record_hit();
        } else {
            self.record_miss();
        }
        hit
    }

    /// Store only a converged result whose formatting has no filesystem inputs.
    pub(crate) fn set_format_stable(
        &self,
        source_path: &str,
        file_hash: &str,
        flavor: MarkdownFlavor,
        config_hash: &str,
        rules_hash: &str,
    ) {
        if !self.enabled {
            return;
        }
        let path = self.format_cache_path(source_path, file_hash, flavor, rules_hash);
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let entry = FormatStabilityEntry::new(source_path, file_hash, flavor, config_hash, rules_hash);
        if let Ok(bytes) = serde_json::to_vec(&entry) {
            match atomic_write(&path, &bytes) {
                Ok(()) => self.record_write(),
                Err(error) => log::debug!("Format cache write failed for {}: {error}", path.display()),
            }
        }
    }

    /// Try to get cached results for a file
    ///
    /// Returns Some(warnings) if cache hit, None if cache miss
    #[cfg(test)]
    pub fn get(&self, content: &str, config_hash: &str, rules_hash: &str) -> Option<Vec<LintWarning>> {
        self.get_with_reason(content, config_hash, rules_hash).ok()
    }

    /// Try to get cached results for a file, preserving the miss reason for diagnostics.
    #[cfg(test)]
    pub fn get_with_reason(
        &self,
        content: &str,
        config_hash: &str,
        rules_hash: &str,
    ) -> Result<Vec<LintWarning>, CacheMissReason> {
        let file_hash = Self::hash_content(content);
        self.get_with_reason_for_hash(&file_hash, config_hash, rules_hash)
    }

    /// Try to get cached results for a precomputed file hash.
    #[cfg(test)]
    pub fn get_with_reason_for_hash(
        &self,
        file_hash: &str,
        config_hash: &str,
        rules_hash: &str,
    ) -> Result<Vec<LintWarning>, CacheMissReason> {
        self.get_with_reason_for_hash_and_dependencies(
            file_hash,
            MarkdownFlavor::Standard,
            config_hash,
            rules_hash,
            &CacheDependency::NotRequired,
        )
    }

    /// Try to get cached results while validating cross-file dependency state.
    pub fn get_with_reason_for_hash_and_dependencies(
        &self,
        file_hash: &str,
        flavor: MarkdownFlavor,
        config_hash: &str,
        rules_hash: &str,
        dependency: &CacheDependency,
    ) -> Result<Vec<LintWarning>, CacheMissReason> {
        self.get_entry_with_reason(file_hash, flavor, config_hash, rules_hash, dependency)
            .map(|entry| entry.warnings)
    }

    fn get_entry_with_reason(
        &self,
        file_hash: &str,
        flavor: MarkdownFlavor,
        config_hash: &str,
        rules_hash: &str,
        dependency: &CacheDependency,
    ) -> Result<CacheEntry, CacheMissReason> {
        if !self.enabled {
            return Err(CacheMissReason::Disabled);
        }

        let cache_path = self.cache_file_path(file_hash, flavor, rules_hash);

        // Try to read cache file
        #[cfg(feature = "profiling")]
        let start = std::time::Instant::now();
        let cache_data = match fs::read_to_string(&cache_path) {
            Ok(data) => data,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                #[cfg(feature = "profiling")]
                rumdl_lib::profiling::record_duration("cache: read entry", start.elapsed());
                self.record_miss();
                return Err(CacheMissReason::MissingEntry { path: cache_path });
            }
            Err(e) => {
                #[cfg(feature = "profiling")]
                rumdl_lib::profiling::record_duration("cache: read entry", start.elapsed());
                self.record_miss();
                return Err(CacheMissReason::UnreadableEntry {
                    path: cache_path,
                    error: e.to_string(),
                });
            }
        };
        #[cfg(feature = "profiling")]
        rumdl_lib::profiling::record_duration("cache: read entry", start.elapsed());

        // Try to parse cache entry
        #[cfg(feature = "profiling")]
        let start = std::time::Instant::now();
        let entry: CacheEntry = match serde_json::from_str(&cache_data) {
            Ok(entry) => entry,
            Err(e) => {
                #[cfg(feature = "profiling")]
                rumdl_lib::profiling::record_duration("cache: parse entry", start.elapsed());
                self.record_miss();
                return Err(CacheMissReason::InvalidEntry {
                    path: cache_path,
                    error: e.to_string(),
                });
            }
        };
        #[cfg(feature = "profiling")]
        rumdl_lib::profiling::record_duration("cache: parse entry", start.elapsed());

        // Validate cache entry (Ruff-style: file content + config + enabled rules)
        if entry.file_hash != file_hash {
            self.record_miss();
            return Err(CacheMissReason::FileChanged);
        }
        if entry.config_hash != config_hash {
            self.record_miss();
            return Err(CacheMissReason::ConfigChanged);
        }
        if entry.rules_hash != rules_hash {
            self.record_miss();
            return Err(CacheMissReason::RulesChanged);
        }
        if entry.version != VERSION {
            self.record_miss();
            return Err(CacheMissReason::VersionChanged {
                cached: entry.version,
                current: VERSION,
            });
        }
        match dependency {
            CacheDependency::NotRequired => {}
            CacheDependency::Unavailable => {
                self.record_miss();
                return Err(CacheMissReason::CrossFileStateUnavailable);
            }
            CacheDependency::Fingerprint(current) if entry.dependency_fingerprint.as_ref() != Some(current) => {
                self.record_miss();
                return Err(CacheMissReason::CrossFileStateChanged);
            }
            CacheDependency::Fingerprint(_) => {}
        }

        // Cache hit!
        self.record_hit();
        Ok(entry)
    }

    /// Whether a complete lint report for these inputs contains no findings.
    ///
    /// This is only a formatting hint for callers that have already excluded
    /// filesystem-dependent fixes. Dependency state may change report-only
    /// findings, so this must never be used to replay diagnostics.
    /// The caller validates the source's formatting settings before reuse
    /// both within and between commands. Older entries have no recorded source
    /// and cannot establish the formatting settings used for that report.
    pub(crate) fn has_empty_lint_report(
        &self,
        file_hash: &str,
        flavor: MarkdownFlavor,
        config_hash: &str,
        rules_hash: &str,
        accepts_source: impl FnOnce(Option<&str>) -> bool,
    ) -> bool {
        self.get_entry_with_reason(
            file_hash,
            flavor,
            config_hash,
            rules_hash,
            &CacheDependency::NotRequired,
        )
        .is_ok_and(|entry| entry.warnings.is_empty() && accepts_source(entry.source_path.as_deref()))
    }

    /// Store lint results in cache
    #[cfg(test)]
    pub fn set(&self, content: &str, config_hash: &str, rules_hash: &str, warnings: Vec<LintWarning>) {
        let file_hash = Self::hash_content(content);
        self.set_with_hash(&file_hash, config_hash, rules_hash, warnings);
    }

    /// Store lint results in cache using a precomputed file hash.
    #[cfg(test)]
    pub fn set_with_hash(&self, file_hash: &str, config_hash: &str, rules_hash: &str, warnings: Vec<LintWarning>) {
        self.set_with_hash_and_dependencies(file_hash, config_hash, rules_hash, warnings, None);
    }

    /// Store lint results with the filesystem state they depend on.
    #[cfg(test)]
    pub fn set_with_hash_and_dependencies(
        &self,
        file_hash: &str,
        config_hash: &str,
        rules_hash: &str,
        warnings: Vec<LintWarning>,
        dependency_fingerprint: Option<String>,
    ) {
        self.set_report(
            None,
            file_hash,
            MarkdownFlavor::Standard,
            config_hash,
            rules_hash,
            warnings,
            dependency_fingerprint,
        );
    }

    /// Store a fresh native-file report with the source that produced it.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn set_report_for_path(
        &self,
        source_path: &str,
        file_hash: &str,
        flavor: MarkdownFlavor,
        config_hash: &str,
        rules_hash: &str,
        warnings: Vec<LintWarning>,
        dependency_fingerprint: Option<String>,
    ) {
        self.set_report(
            Some(source_path),
            file_hash,
            flavor,
            config_hash,
            rules_hash,
            warnings,
            dependency_fingerprint,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn set_report(
        &self,
        source_path: Option<&str>,
        file_hash: &str,
        flavor: MarkdownFlavor,
        config_hash: &str,
        rules_hash: &str,
        warnings: Vec<LintWarning>,
        dependency_fingerprint: Option<String>,
    ) {
        if !self.enabled {
            return;
        }

        let cache_path = self.cache_file_path(file_hash, flavor, rules_hash);

        // Create cache directory if it doesn't exist
        if let Some(parent) = cache_path.parent() {
            let _ = fs::create_dir_all(parent);
        }

        // Create cache entry
        let entry = CacheEntry {
            file_hash: file_hash.to_string(),
            config_hash: config_hash.to_string(),
            rules_hash: rules_hash.to_string(),
            version: VERSION.to_string(),
            warnings,
            source_path: source_path.map(str::to_owned),
            dependency_fingerprint,
            timestamp: chrono::Utc::now().timestamp(),
        };

        // Write to cache (log errors but don't fail - cache is optional)
        #[cfg(feature = "profiling")]
        let start = std::time::Instant::now();
        let json = serde_json::to_string_pretty(&entry);
        #[cfg(feature = "profiling")]
        rumdl_lib::profiling::record_duration("cache: serialize entry", start.elapsed());

        if let Ok(json) = json {
            #[cfg(feature = "profiling")]
            let start = std::time::Instant::now();
            match atomic_write(&cache_path, json.as_bytes()) {
                Ok(()) => self.record_write(),
                Err(e) => log::debug!("Cache write failed for {}: {}", cache_path.display(), e),
            }
            #[cfg(feature = "profiling")]
            rumdl_lib::profiling::record_duration("cache: write entry", start.elapsed());
        }
    }

    /// Remove what rumdl created in the cache directory, and the directory
    /// itself if nothing else is in it.
    ///
    /// The ignore file stays with a file that has the name of a cache file but
    /// cannot be identified as one: an interrupted write leaves such a file, and
    /// it may name a source path that Git would then pick up.
    pub fn clear(&self) -> std::io::Result<Removed> {
        let mut removed = Removed::default();
        if !self.cache_dir.exists() {
            return Ok(removed);
        }
        let unidentified = Cell::new(false);
        let note = |has_name: bool, is_ours: bool| {
            unidentified.set(unidentified.get() || (has_name && !is_ours));
            Ok(is_ours)
        };
        for dir in self.version_dirs()? {
            remove_own_files(&dir, self.owns_version_dir(&dir), &mut removed, |name, path| {
                note(is_entry_name(name), is_entry(name, path)?)
            })?;
        }
        let is_marker = |(marker, content): (&str, &str), name: &str, path: &Path| {
            Ok(name == marker && fs::read(path)? == content.as_bytes())
        };
        // Emptied by the loop above, or rumdl's by name.
        let is_own_dir = removed.files > 0 || self.is_default_dir();
        remove_own_files(&self.cache_dir, is_own_dir, &mut removed, |name, path| {
            Ok(is_marker(CACHEDIR_TAG, name, path)? || note(is_index_name(name), is_index(name, path)?)?)
        })?;
        if !unidentified.get() && self.cache_dir.exists() {
            remove_own_files(&self.cache_dir, is_own_dir, &mut removed, |name, path| {
                is_marker(GITIGNORE, name, path)
            })?;
        }
        Ok(removed)
    }

    /// Whether the cache directory is the one rumdl creates by default. Another
    /// directory, or one behind a symlink, may be shared with other data.
    fn is_default_dir(&self) -> bool {
        self.cache_dir.file_name().is_some_and(|name| name == DEFAULT_CACHE_DIR) && !is_symlink(&self.cache_dir)
    }

    /// Whether the version directory `dir` is rumdl's even when it is empty. In a
    /// directory that may be shared, that takes this version's name and a marker
    /// file, because [`Self::init`] creates both.
    fn owns_version_dir(&self, dir: &Path) -> bool {
        let has_marker = || {
            [GITIGNORE, CACHEDIR_TAG].iter().any(|(name, content)| {
                let path = self.cache_dir.join(name);
                fs::symlink_metadata(&path).is_ok_and(|metadata| metadata.is_file())
                    && fs::read(&path).is_ok_and(|bytes| bytes == content.as_bytes())
            })
        };
        self.is_default_dir() || (dir.file_name().is_some_and(|name| name == VERSION) && has_marker())
    }

    /// Initialize cache directory structure
    ///
    /// This also prunes cache directories from old rumdl versions to prevent
    /// unbounded cache growth across version upgrades.
    pub fn init(&self) -> std::io::Result<()> {
        if !self.enabled {
            return Ok(());
        }

        // Create version-specific directory
        let version_dir = self.cache_dir.join(VERSION);
        fs::create_dir_all(&version_dir)?;
        if fs::symlink_metadata(&version_dir)?.is_symlink() {
            return Err(std::io::Error::other(format!("{} is a symlink", version_dir.display())));
        }

        self.prune_old_versions()?;

        // Exclusive creation keeps an existing file, and does not write through
        // a symlink that holds the name.
        for (name, content) in [GITIGNORE, CACHEDIR_TAG] {
            match fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(self.cache_dir.join(name))
            {
                Ok(mut file) => file.write_all(content.as_bytes())?,
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e),
            }
        }

        Ok(())
    }

    /// The version directories in the cache directory. A symlink is not one:
    /// rumdl never creates it, and following it leaves the cache.
    fn version_dirs(&self) -> std::io::Result<Vec<PathBuf>> {
        Ok(fs::read_dir(&self.cache_dir)?
            .flatten()
            .filter(|entry| entry.file_type().is_ok_and(|file_type| file_type.is_dir()))
            .filter(|entry| entry.file_name().to_str().is_some_and(is_version_dir_name))
            .map(|entry| entry.path())
            .collect())
    }

    /// Remove the cache entries of other rumdl versions, so upgrades do not grow
    /// the cache without bound. Only files rumdl created are removed, because the
    /// cache directory may be one the user shares with other data.
    fn prune_old_versions(&self) -> std::io::Result<()> {
        let current = self.cache_dir.join(VERSION);
        for dir in self.version_dirs()? {
            if dir == current {
                continue;
            }
            log::info!("Pruning old cache version: {}", dir.display());
            if let Err(e) = remove_own_files(&dir, self.owns_version_dir(&dir), &mut Removed::default(), is_entry) {
                log::warn!("Failed to prune old cache {}: {e}", dir.display());
            }
        }
        Ok(())
    }

    /// Get cache statistics
    #[cfg(test)]
    pub fn stats(&self) -> CacheStats {
        self.stats.lock().map(|stats| stats.clone()).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    const STD: rumdl_lib::config::MarkdownFlavor = rumdl_lib::config::MarkdownFlavor::Standard;
    const MKDOCS: rumdl_lib::config::MarkdownFlavor = rumdl_lib::config::MarkdownFlavor::MkDocs;

    #[test]
    fn reports_for_the_same_bytes_are_kept_per_flavor() {
        let dir = tempfile::tempdir().unwrap();
        let cache = super::LintCache::new(dir.path().to_path_buf(), true);
        cache.init().unwrap();
        let file_hash = super::LintCache::hash_content("# Title\n");
        let rules_hash = "a".repeat(64);
        let warning = |message: &str| rumdl_lib::rule::LintWarning {
            message: message.to_string(),
            line: 1,
            column: 1,
            end_line: 1,
            end_column: 1,
            severity: rumdl_lib::rule::Severity::Warning,
            fix: None,
            rule_name: Some("MD001".to_string()),
        };
        let lookup = |flavor| {
            cache.get_with_reason_for_hash_and_dependencies(
                &file_hash,
                flavor,
                "config",
                &rules_hash,
                &super::CacheDependency::NotRequired,
            )
        };
        cache.set_report_for_path(
            "a.md",
            &file_hash,
            STD,
            "config",
            &rules_hash,
            vec![warning("std")],
            None,
        );
        assert!(matches!(
            lookup(MKDOCS),
            Err(super::CacheMissReason::MissingEntry { .. })
        ));
        cache.set_report_for_path("b.md", &file_hash, MKDOCS, "config", &rules_hash, Vec::new(), None);
        // Neither entry replaces the other.
        assert_eq!(lookup(STD).unwrap()[0].message, "std");
        assert!(lookup(MKDOCS).unwrap().is_empty());
        assert!(!cache.has_empty_lint_report(&file_hash, STD, "config", &rules_hash, |_| true));
        assert!(cache.has_empty_lint_report(&file_hash, MKDOCS, "config", &rules_hash, |_| true));
    }

    #[test]
    fn cross_command_empty_report_reuse_requires_the_original_source() {
        let dir = tempfile::tempdir().unwrap();
        let cache = super::LintCache::new(dir.path().to_path_buf(), true);
        let file_hash = super::LintCache::hash_content("# Title\n");
        let rules_hash = "a".repeat(64);
        cache.set_report_for_path("a.md", &file_hash, STD, "config", &rules_hash, Vec::new(), None);
        let original_source = |source: Option<&str>| source == Some("a.md");
        assert!(cache.has_empty_lint_report(&file_hash, STD, "config", &rules_hash, original_source));
        assert!(!cache.has_empty_lint_report(&file_hash, STD, "config", &rules_hash, |source| source == Some("b.md")));
        assert!(!cache.has_empty_lint_report(&file_hash, STD, "other config", &rules_hash, original_source));

        // Legacy entries remain valid for diagnostics. Formatting rejects
        // them through its source predicate, within and between commands.
        cache.set_with_hash(&file_hash, "config", &rules_hash, Vec::new());
        assert!(
            cache
                .get_with_reason_for_hash(&file_hash, "config", &rules_hash)
                .unwrap()
                .is_empty()
        );
        assert!(cache.has_empty_lint_report(&file_hash, STD, "config", &rules_hash, |_| true));
        assert!(!cache.has_empty_lint_report(&file_hash, STD, "config", &rules_hash, original_source));
    }

    #[test]
    fn format_stability_is_separate_from_lint_and_scoped_to_its_inputs() {
        let dir = tempfile::tempdir().unwrap();
        let cache = super::LintCache::new(dir.path().to_path_buf(), true);
        cache.init().unwrap();
        let file_hash = super::LintCache::hash_content("# Title\n");
        let rules_hash = super::LintCache::hash_content("rules");
        let other_rules = super::LintCache::hash_content("other rules");
        cache.set_format_stable("a.md", &file_hash, STD, "config", &rules_hash);
        assert!(cache.format_is_stable("a.md", &file_hash, STD, "config", &rules_hash));
        assert!(!cache.format_is_stable("b.md", &file_hash, STD, "config", &rules_hash));
        assert!(!cache.format_is_stable("a.md", &file_hash, STD, "other config", &rules_hash));
        assert!(!cache.format_is_stable("a.md", &file_hash, STD, "config", &other_rules));
        assert!(!cache.format_is_stable("a.md", &file_hash, MKDOCS, "config", &rules_hash));
        assert!(!cache.format_is_stable(
            "a.md",
            &super::LintCache::hash_content("changed"),
            STD,
            "config",
            &rules_hash
        ));
        assert!(
            cache
                .get_with_reason_for_hash(&file_hash, "config", &rules_hash)
                .is_err()
        );
        std::fs::write(cache.format_cache_path("a.md", &file_hash, STD, &rules_hash), "partial").unwrap();
        assert!(!cache.format_is_stable("a.md", &file_hash, STD, "config", &rules_hash));
        let disabled = super::LintCache::new(dir.path().join("disabled"), false);
        disabled.set_format_stable("a.md", &file_hash, STD, "config", &rules_hash);
        assert!(!disabled.format_is_stable("a.md", &file_hash, STD, "config", &rules_hash));
        assert!(!dir.path().join("disabled").exists());
    }
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn test_cache_disabled() {
        let temp_dir = TempDir::new().unwrap();
        let cache = LintCache::new(temp_dir.path().to_path_buf(), false);

        let content = "# Test";
        let config_hash = "abc123";
        let rules_hash = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

        // Should return None when disabled
        assert!(cache.get(content, config_hash, rules_hash).is_none());

        // Set should be no-op when disabled
        cache.set(content, config_hash, rules_hash, vec![]);
        assert_eq!(cache.stats().writes, 0);
    }

    #[test]
    fn test_cache_miss() {
        let temp_dir = TempDir::new().unwrap();
        let cache = LintCache::new(temp_dir.path().to_path_buf(), true);

        let content = "# Test";
        let config_hash = "abc123";
        let rules_hash = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

        // First access should be a miss
        assert!(cache.get(content, config_hash, rules_hash).is_none());
        assert_eq!(cache.stats().misses, 1);
        assert_eq!(cache.stats().hits, 0);
    }

    #[test]
    fn test_cache_miss_reason_missing_entry() {
        let temp_dir = TempDir::new().unwrap();
        let cache = LintCache::new(temp_dir.path().to_path_buf(), true);

        let content = "# Test";
        let config_hash = "abc123";
        let rules_hash = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

        let reason = cache
            .get_with_reason(content, config_hash, rules_hash)
            .expect_err("empty cache should miss");
        assert!(matches!(reason, CacheMissReason::MissingEntry { .. }));
        assert!(reason.to_string().contains("no cache entry at"));
        assert_eq!(cache.stats().misses, 1);
    }

    #[test]
    fn test_cache_hit() {
        let temp_dir = TempDir::new().unwrap();
        let cache = LintCache::new(temp_dir.path().to_path_buf(), true);
        cache.init().unwrap();

        let content = "# Test";
        let config_hash = "abc123";
        let rules_hash = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        let warnings = vec![];

        // Store in cache
        cache.set(content, config_hash, rules_hash, warnings.clone());

        // Should hit cache
        let cached = cache.get(content, config_hash, rules_hash);
        assert!(cached.is_some());
        assert_eq!(cached.unwrap(), warnings);
        assert_eq!(cache.stats().hits, 1);
    }

    #[test]
    fn test_cache_invalidation_on_content_change() {
        let temp_dir = TempDir::new().unwrap();
        let cache = LintCache::new(temp_dir.path().to_path_buf(), true);
        cache.init().unwrap();

        let content1 = "# Test 1";
        let content2 = "# Test 2";
        let config_hash = "abc123";
        let rules_hash = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

        // Cache content1
        cache.set(content1, config_hash, rules_hash, vec![]);

        // content2 should miss (different content)
        assert!(cache.get(content2, config_hash, rules_hash).is_none());
    }

    #[test]
    fn test_cache_invalidation_on_config_change() {
        let temp_dir = TempDir::new().unwrap();
        let cache = LintCache::new(temp_dir.path().to_path_buf(), true);
        cache.init().unwrap();

        let content = "# Test";
        let config_hash1 = "abc123";
        let config_hash2 = "def456";
        let rules_hash = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

        // Cache with config1
        cache.set(content, config_hash1, rules_hash, vec![]);

        // Should miss with config2 (different config)
        assert!(cache.get(content, config_hash2, rules_hash).is_none());
    }

    #[test]
    fn test_cache_miss_reason_config_changed() {
        let temp_dir = TempDir::new().unwrap();
        let cache = LintCache::new(temp_dir.path().to_path_buf(), true);
        cache.init().unwrap();

        let content = "# Test";
        let config_hash1 = "abc123";
        let config_hash2 = "def456";
        let rules_hash = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

        cache.set(content, config_hash1, rules_hash, vec![]);

        let reason = cache
            .get_with_reason(content, config_hash2, rules_hash)
            .expect_err("changed config hash should miss");
        assert_eq!(reason, CacheMissReason::ConfigChanged);
        assert_eq!(reason.to_string(), "configuration hash changed");
    }

    #[test]
    fn test_hash_content() {
        let content1 = "# Test";
        let content2 = "# Test";
        let content3 = "# Different";

        let hash1 = LintCache::hash_content(content1);
        let hash2 = LintCache::hash_content(content2);
        let hash3 = LintCache::hash_content(content3);

        // Same content should produce same hash
        assert_eq!(hash1, hash2);

        // Different content should produce different hash
        assert_ne!(hash1, hash3);
    }

    #[test]
    fn test_hash_config_is_stable_across_repeated_config_loads() {
        let temp_dir = TempDir::new().unwrap();
        let config_path = temp_dir.path().join(".rumdl.toml");

        let mut config_content = String::from(
            r#"
[global]
line-length = 100

[per-file-ignores]
"#,
        );
        for i in 0..64 {
            config_content.push_str(&format!("\"docs/section-{i:02}/**/*.md\" = [\"MD013\", \"MD033\"]\n"));
        }
        std::fs::write(&config_path, config_content).unwrap();

        let mut hashes = std::collections::BTreeSet::new();
        for _ in 0..128 {
            let sourced =
                rumdl_lib::config::SourcedConfig::load_with_discovery(Some(config_path.to_str().unwrap()), None, true)
                    .unwrap();
            let config: rumdl_lib::config::Config = sourced.into_validated_unchecked().into();
            hashes.insert(LintCache::hash_config(&config));
        }

        let unique_count = hashes.len();
        let sample: Vec<_> = hashes.iter().take(3).cloned().collect();
        assert_eq!(
            unique_count, 1,
            "loading the same config repeatedly must produce one stable config hash, got {unique_count} unique hashes; sample: {sample:?}",
        );
    }

    #[test]
    fn test_hash_config_is_stable_with_code_block_tools_maps() {
        let temp_dir = TempDir::new().unwrap();
        let config_path = temp_dir.path().join(".rumdl.toml");

        let mut config_content = String::from(
            r#"
[global]
line-length = 100

[code-block-tools]
enabled = true

[code-block-tools.language-aliases]
"#,
        );
        for i in 0..32 {
            config_content.push_str(&format!("\"alias-{i:02}\" = \"lang-{i:02}\"\n"));
        }
        for i in 0..32 {
            config_content.push_str(&format!(
                "\n[code-block-tools.languages.\"lang-{i:02}\"]\nenabled = false\n",
            ));
            config_content.push_str(&format!(
                "\n[code-block-tools.tools.\"tool-{i:02}\"]\ncommand = [\"tool-{i:02}\"]\n",
            ));
        }
        std::fs::write(&config_path, config_content).unwrap();

        let mut hashes = std::collections::BTreeSet::new();
        for _ in 0..128 {
            let sourced =
                rumdl_lib::config::SourcedConfig::load_with_discovery(Some(config_path.to_str().unwrap()), None, true)
                    .unwrap();
            let config: rumdl_lib::config::Config = sourced.into_validated_unchecked().into();
            hashes.insert(LintCache::hash_config(&config));
        }

        let unique_count = hashes.len();
        let sample: Vec<_> = hashes.iter().take(3).cloned().collect();
        assert_eq!(
            unique_count, 1,
            "code-block-tools maps must serialize deterministically, got {unique_count} unique hashes; sample: {sample:?}",
        );
    }

    #[test]
    fn test_cache_stats() {
        let temp_dir = TempDir::new().unwrap();
        let cache = LintCache::new(temp_dir.path().to_path_buf(), true);
        cache.init().unwrap();

        let content = "# Test";
        let config_hash = "abc123";
        let rules_hash = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

        // Miss
        cache.get(content, config_hash, rules_hash);
        assert_eq!(cache.stats().misses, 1);
        assert_eq!(cache.stats().hits, 0);

        // Write
        cache.set(content, config_hash, rules_hash, vec![]);
        assert_eq!(cache.stats().writes, 1);

        // Hit
        cache.get(content, config_hash, rules_hash);
        assert_eq!(cache.stats().hits, 1);

        // Hit rate
        assert_eq!(cache.stats().hit_rate(), 50.0); // 1 hit out of 2 total
    }

    #[test]
    fn test_cache_clear() {
        let temp_dir = TempDir::new().unwrap();
        let cache = LintCache::new(temp_dir.path().to_path_buf(), true);
        cache.init().unwrap();

        let rules_hash = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

        // Add something to cache
        cache.set("# Test", "abc", rules_hash, vec![]);

        cache.set_format_stable("a.md", &"0".repeat(64), MarkdownFlavor::Standard, "abc", rules_hash);

        // Clear cache
        assert_eq!(cache.clear().unwrap().files, 4, "two entries and two markers");

        // Cache directory should be gone
        assert!(!cache.cache_dir.exists());
    }

    #[test]
    fn test_prune_old_versions() {
        let temp_dir = TempDir::new().unwrap();
        let cache_dir = temp_dir.path().join(DEFAULT_CACHE_DIR);

        // Create some fake old version directories
        fs::create_dir_all(cache_dir.join("0.0.1")).unwrap();
        fs::create_dir_all(cache_dir.join("0.0.50")).unwrap();
        fs::create_dir_all(cache_dir.join("0.0.100")).unwrap();
        let hash = LintCache::hash_content("# Title\n");
        for (version, name) in [
            ("0.0.1", format!("{hash}.json")),
            ("0.0.50", format!("{hash}_{}.json", &hash[..16])),
        ] {
            let entry = serde_json::json!({"file_hash": hash, "config_hash": "", "version": version});
            fs::write(cache_dir.join(version).join(name), entry.to_string()).unwrap();
        }

        // Create a non-version directory (should not be pruned)
        fs::create_dir_all(cache_dir.join("some_other_dir")).unwrap();

        // Initialize cache (should prune old versions)
        let cache = LintCache::new(cache_dir.clone(), true);
        cache.init().unwrap();

        // Current version directory should exist
        assert!(cache_dir.join(VERSION).exists());

        // Old version directories should be removed
        assert!(!cache_dir.join("0.0.1").exists());
        assert!(!cache_dir.join("0.0.50").exists());
        assert!(!cache_dir.join("0.0.100").exists());

        // Non-version directory should still exist
        assert!(cache_dir.join("some_other_dir").exists());
    }

    /// Concurrent writers targeting the same cache key must never produce a
    /// truncated or interleaved file. With direct `fs::write` two parallel
    /// `open(O_TRUNC) + write` sequences can race; the atomic tempfile +
    /// rename path serializes via the filesystem so the final contents are
    /// always one of the writers' full payloads.
    #[test]
    fn test_atomic_write_concurrent_no_corruption() {
        use std::sync::Arc;
        use std::thread;

        let temp_dir = TempDir::new().unwrap();
        let target = Arc::new(temp_dir.path().join("entry.json"));

        let mut handles = Vec::new();
        for writer_id in 0..16u8 {
            let target = Arc::clone(&target);
            handles.push(thread::spawn(move || {
                // Distinct payload per thread; size varies so a partial write
                // would be detectable. Repeated 4096 times to exceed typical
                // pipe-buffer / single-write atomicity boundaries.
                let payload = vec![b'a' + writer_id; 4096 * (writer_id as usize + 1)];
                for _ in 0..32 {
                    atomic_write(&target, &payload).expect("atomic write succeeds");
                }
                payload
            }));
        }

        let payloads: Vec<Vec<u8>> = handles.into_iter().map(|h| h.join().unwrap()).collect();
        let final_bytes = fs::read(&*target).expect("target file readable");

        assert!(
            payloads.iter().any(|p| p == &final_bytes),
            "final cache file must equal exactly one writer's full payload, got {} bytes",
            final_bytes.len()
        );
    }

    #[test]
    fn an_empty_project_root_is_the_working_directory() {
        for (value, allowed) in [("../victim", false), ("cache", true)] {
            let resolved =
                resolve_cache_dir_with_env(None, None, Some(&project_value(value)), Some(Path::new("")), false);
            assert_eq!(resolved.is_ok(), allowed, "{value}");
        }
    }

    fn project_value(value: &str) -> SourcedValue<String> {
        SourcedValue::new(value.to_string(), ConfigSource::ProjectConfig)
    }

    #[test]
    fn entry_names_cover_what_the_cache_writes_and_nothing_looser() {
        let cache = LintCache::new(PathBuf::from("cache"), true);
        let hash = LintCache::hash_content("# Title\n");
        let name = |path: PathBuf| path.file_name().unwrap().to_str().unwrap().to_string();
        for flavor in [
            MarkdownFlavor::Standard,
            MarkdownFlavor::AzureDevOps,
            MarkdownFlavor::GhAw,
        ] {
            for path in [
                cache.cache_file_path(&hash, flavor, &hash),
                cache.format_cache_path("a.md", &hash, flavor, &hash),
            ] {
                assert!(is_entry_name(&name(path.clone())), "{}", path.display());
                assert!(is_entry_name(&name(path.with_extension("tmp.12.3"))));
                assert!(is_entry_name(&name(path.with_extension("tmp.3"))));
            }
        }
        assert!(is_entry_name(&format!("{hash}.json")));
        assert!(is_entry_name(&format!("{hash}_{}.json", &hash[..8])));

        for other in [
            format!("{}.json", "A".repeat(64)),
            "report.json".to_string(),
            hash.clone(),
            format!("{hash}.txt"),
            format!("{hash}_notes.json"),
            format!("{hash}_notes_20261222.json"),
            format!("{hash}_notes_{}.json", &hash[..16]),
            format!("{hash}_standard_{}.json", &hash[..8]),
            format!("{hash}_{hash}_{}.json", &hash[..16]),
            format!("format-{hash}.json"),
            format!("format-{hash}_standard_{}.json", &hash[..16]),
            format!("{hash}.json.bak"),
            format!("{hash}.tmp.old"),
            format!("{}.json", &hash[..63]),
        ] {
            assert!(!is_entry_name(&other), "{other}");
        }
    }

    #[test]
    fn version_and_index_names_are_exact() {
        for name in [VERSION, "0.0.188", "10.20.30"] {
            assert!(is_version_dir_name(name), "{name}");
        }
        for name in ["2026-important", "2026", "1.2", "1.2.3.4", "1.2.x", "1..3", "v1.2.3"] {
            assert!(!is_version_dir_name(name), "{name}");
        }
        for name in [
            "workspace_index.bin",
            "workspace_index.bin.tmp",
            "workspace_index.bin.tmp.1.2",
        ] {
            assert!(is_index_name(name), "{name}");
        }
        for name in [
            "workspace_index.bin.bak",
            "workspace_index.binary",
            "workspace_index.bin.tmp.x",
        ] {
            assert!(!is_index_name(name), "{name}");
        }
    }

    /// Temporary names are predictable, so a link planted under one must not be
    /// written through. Other tests in this process advance the counter, hence
    /// a range of names.
    #[cfg(unix)]
    #[test]
    fn temporary_files_are_not_written_through_symlinks() {
        let dir = TempDir::new().unwrap();
        let outside = dir.path().join("outside");
        fs::write(&outside, "keep").unwrap();
        let target = dir.path().join("entry.json");
        let next = TEMP_COUNTER.load(Ordering::Relaxed);
        for counter in next..next + 1000 {
            let temporary = target.with_extension(format!("tmp.{}.{counter}", std::process::id()));
            std::os::unix::fs::symlink(&outside, temporary).unwrap();
        }

        atomic_write(&target, b"cache").unwrap();

        assert_eq!(fs::read_to_string(&outside).unwrap(), "keep");
        assert_eq!(fs::read_to_string(&target).unwrap(), "cache");
    }

    #[test]
    fn test_resolve_cache_dir_default() {
        let root = Path::new("/project");

        // Auto-discovered config: default resolves against project_root
        assert_eq!(
            resolve_cache_dir_with_env(None, None, None, Some(root), false),
            Ok(root.join(DEFAULT_CACHE_DIR))
        );

        // Explicit --config: default stays relative to CWD
        assert_eq!(
            resolve_cache_dir_with_env(None, None, None, Some(root), true),
            Ok(PathBuf::from(DEFAULT_CACHE_DIR))
        );

        // No config / no project_root: default stays relative to CWD
        assert_eq!(
            resolve_cache_dir_with_env(None, None, None, None, false),
            Ok(PathBuf::from(DEFAULT_CACHE_DIR))
        );
    }

    #[test]
    fn test_resolve_cache_dir_config_value() {
        let root = Path::new("/project");

        // Relative config cache-dir resolves against project_root even with explicit --config
        assert_eq!(
            resolve_cache_dir_with_env(None, None, Some(&project_value(".custom_cache")), Some(root), false),
            Ok(root.join(".custom_cache"))
        );
        assert_eq!(
            resolve_cache_dir_with_env(None, None, Some(&project_value(".custom_cache")), Some(root), true),
            Ok(root.join(".custom_cache"))
        );

        // An absolute path is the user's to choose, not the project's
        let abs = if cfg!(windows) {
            r"C:\tmp\rumdl-cache"
        } else {
            "/tmp/rumdl-cache"
        };
        assert_eq!(
            resolve_cache_dir_with_env(None, None, Some(&project_value(abs)), Some(root), true),
            Err(CacheDirRefusal::ConfiguredOutside)
        );
        for source in [ConfigSource::UserConfig, ConfigSource::Cli] {
            let value = SourcedValue::new(abs.to_string(), source);
            assert_eq!(
                resolve_cache_dir_with_env(None, None, Some(&value), Some(root), true),
                Ok(PathBuf::from(abs))
            );
        }
    }

    #[test]
    fn test_resolve_cache_dir_env_var() {
        let root = Path::new("/project");

        // Relative RUMDL_CACHE_DIR resolves against project_root when present
        assert_eq!(
            resolve_cache_dir_with_env(
                None,
                Some("env_cache"),
                Some(&project_value("cfg_cache")),
                Some(root),
                false
            ),
            Ok(root.join("env_cache"))
        );
        assert_eq!(
            resolve_cache_dir_with_env(
                None,
                Some("env_cache"),
                Some(&project_value("cfg_cache")),
                Some(root),
                true
            ),
            Ok(root.join("env_cache"))
        );
        assert_eq!(
            resolve_cache_dir_with_env(None, Some("env_cache"), None, None, false),
            Ok(PathBuf::from("env_cache"))
        );

        // Absolute RUMDL_CACHE_DIR is preserved
        let abs = if cfg!(windows) {
            r"C:\tmp\env-cache"
        } else {
            "/tmp/env-cache"
        };
        assert_eq!(
            resolve_cache_dir_with_env(None, Some(abs), Some(&project_value("cfg_cache")), Some(root), true),
            Ok(PathBuf::from(abs))
        );
    }

    #[test]
    fn test_resolve_cache_dir_cli_flag_and_precedence() {
        let root = Path::new("/project");

        // CLI flag takes precedence over env var and config
        assert_eq!(
            resolve_cache_dir_with_env(
                Some("cli_cache"),
                Some("env_cache"),
                Some(&project_value("cfg_cache")),
                Some(root),
                false
            ),
            Ok(root.join("cli_cache"))
        );
        assert_eq!(
            resolve_cache_dir_with_env(
                Some("cli_cache"),
                Some("env_cache"),
                Some(&project_value("cfg_cache")),
                Some(root),
                true
            ),
            Ok(root.join("cli_cache"))
        );
        assert_eq!(
            resolve_cache_dir_with_env(
                Some("cli_cache"),
                Some("env_cache"),
                Some(&project_value("cfg_cache")),
                None,
                false
            ),
            Ok(PathBuf::from("cli_cache"))
        );

        // Absolute CLI flag is preserved
        let abs = if cfg!(windows) {
            r"C:\tmp\cli-cache"
        } else {
            "/tmp/cli-cache"
        };
        assert_eq!(
            resolve_cache_dir_with_env(
                Some(abs),
                Some("env_cache"),
                Some(&project_value("cfg_cache")),
                Some(root),
                true
            ),
            Ok(PathBuf::from(abs))
        );
    }
}
