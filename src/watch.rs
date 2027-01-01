//! Watch mode functionality for continuous linting

use crate::check_runner::{CheckRunContext, perform_check_run};
use chrono::Local;
use colored::*;
use notify::event::ModifyKind;
use notify::{Config as NotifyConfig, Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use rumdl_lib::code_block_tools::CodeBlockToolsConfig;
use rumdl_lib::config as rumdl_config;
use rumdl_lib::config::MARKDOWNLINT_CONFIG_FILES;
use rumdl_lib::utils::docs_project::{is_site_config_name, site_search_dirs, too_broad_to_watch};
use std::collections::{BTreeSet, HashMap};
use std::ffi::OsStr;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::channel;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

/// Only the initial watch run can approve documents and their tool settings.
/// Share one snapshot across files with the same configuration.
#[derive(Default)]
pub struct ToolApprovals(OnceLock<HashMap<PathBuf, Arc<CodeBlockToolsConfig>>>);

impl ToolApprovals {
    pub fn accepts(&self, groups: &[crate::resolution::ConfigGroup]) -> bool {
        let initial = self.0.get();
        let mut current = HashMap::new();
        for group in groups {
            let tools = &group.config.code_block_tools;
            let phases = group.rule_sets.auxiliary;
            if !tools.requests_external_tools(phases.lint, phases.format) {
                continue;
            }
            let mut snapshot = None;
            for file in &group.files {
                let path = Path::new(file);
                if rumdl_lib::doc_comment_lint::is_rust_source(path) {
                    continue;
                }
                let Ok(document) = path.canonicalize() else {
                    return false;
                };
                if let Some(approved) = initial {
                    if !approved
                        .get(&document)
                        .is_some_and(|settings| tools.matches_approved_settings(settings))
                    {
                        return false;
                    }
                } else {
                    let settings = snapshot.get_or_insert_with(|| Arc::new(tools.clone()));
                    current.insert(document, Arc::clone(settings));
                }
            }
        }
        initial.is_some() || self.0.set(current).is_ok()
    }
}

pub enum ChangeKind {
    Configuration,
    SourceFile,
}

/// What the watcher subscribed to, and therefore what an event can mean.
#[derive(Default)]
pub struct WatchScope {
    /// Whether an `.editorconfig` edit can change this run's result. The file
    /// supplies settings only while a config opts into reading it, so a project
    /// that never opted in is not re-linted for an edit that cannot matter.
    pub reads_editorconfig: bool,
    /// The MkDocs/Zensical config files the last run read to decide flavors.
    /// Those not named like a site config (`INHERIT` parents) are recognised
    /// only through this list.
    pub site_config_sources: BTreeSet<PathBuf>,
    /// The directories of site config sources that do not exist yet, such as
    /// an `INHERIT` parent's. Only their nearest existing ancestor can be
    /// subscribed, so creating a directory on the way to one is a change.
    missing_site_dirs: BTreeSet<PathBuf>,
    /// Directories subscribed for the configs they hold rather than for their
    /// contents, because they sit above the paths the run was given.
    config_dirs: BTreeSet<PathBuf>,
    /// The paths the run was pointed at that are single files. One of those can
    /// live in a configuration directory, and it is still part of the run even
    /// though its neighbours there are not.
    watched_files: BTreeSet<PathBuf>,
    /// The paths the run was pointed at that are directories, canonical, each
    /// subscribed recursively.
    watched_dirs: BTreeSet<PathBuf>,
}

impl WatchScope {
    /// Whether `path` is a site config file the last run read, also once removed.
    fn reads_site_config(&self, path: &Path) -> bool {
        !self.site_config_sources.is_empty()
            && (self.site_config_sources.contains(path)
                || self
                    .site_config_sources
                    .contains(&rumdl_lib::discovery::resolve_for_matching(path)))
    }

    /// Whether `path` is a directory holding a site config file the last run
    /// read. When such a directory is removed or renamed, the event can name
    /// only the directory, never the file it took along.
    fn holds_site_config(&self, path: &Path) -> bool {
        if self.site_config_sources.is_empty() {
            return false;
        }
        let resolved = rumdl_lib::discovery::resolve_for_matching(path);
        self.site_config_sources
            .iter()
            .any(|source| source.starts_with(path) || source.starts_with(&resolved))
    }

    /// Whether `path` is a directory on the way to a missing site config
    /// directory, or that directory itself, as opposed to a directory already
    /// subscribed on the way there, whose own events say nothing about it.
    fn leads_to_missing_site_dir(&self, path: &Path) -> bool {
        if self.missing_site_dirs.is_empty() || self.config_dirs.contains(path) || self.watched_dirs.contains(path) {
            return false;
        }
        let resolved = rumdl_lib::discovery::resolve_for_matching(path);
        self.missing_site_dirs
            .iter()
            .any(|missing| missing.starts_with(path) || missing.starts_with(&resolved))
    }

    /// Whether a path is one this run only reads configuration from.
    ///
    /// The directories are canonical, so a path in another representation simply
    /// does not match and is treated as part of the run: an extra re-lint costs a
    /// redraw, while a missed one leaves stale output on screen.
    fn config_only(&self, path: &Path) -> bool {
        path.parent().is_some_and(|parent| self.config_dirs.contains(parent)) && !self.watched_files.contains(path)
    }
}

/// Detects what kind of change occurred based on the file extension.
pub fn change_detected(event: &Event, scope: &WatchScope) -> Option<ChangeKind> {
    // Skip access and other non-modification events
    if !matches!(
        event.kind,
        EventKind::Create(_) | EventKind::Modify(_) | EventKind::Remove(_)
    ) {
        return None;
    }

    let mut source_file = false;
    for path in &event.paths {
        // Check if this is a configuration file
        if let Some(file_name) = path.file_name().and_then(|n| n.to_str())
            && (matches!(file_name, ".rumdl.toml" | "rumdl.toml" | "pyproject.toml")
                || MARKDOWNLINT_CONFIG_FILES.contains(&file_name)
                || is_site_config_name(file_name)
                || (scope.reads_editorconfig && file_name == ".editorconfig"))
        {
            return Some(ChangeKind::Configuration);
        }
        if scope.reads_site_config(path) || scope.leads_to_missing_site_dir(path) {
            return Some(ChangeKind::Configuration);
        }
        if matches!(
            event.kind,
            EventKind::Remove(_) | EventKind::Modify(ModifyKind::Name(_))
        ) && scope.holds_site_config(path)
        {
            return Some(ChangeKind::Configuration);
        }

        // Check for markdown files
        if let Some(extension) = path.extension()
            && matches!(extension.to_str(), Some("md" | "markdown" | "mdown" | "mkd" | "mdx"))
            && !scope.config_only(path)
        {
            source_file = true;
        }
    }

    if source_file {
        Some(ChangeKind::SourceFile)
    } else {
        None
    }
}

/// The directories to subscribe to beyond the watched paths themselves, and the
/// watched paths that are directories and those that are single files.
///
/// A run reads the configs above the paths it was given, so watching a
/// subdirectory or a single file still has to notice an edit to a config that
/// sits higher up. Those directories are subscribed non-recursively, up to and
/// including `root`: the project root, or the enclosing repository when there
/// is no rumdl config, since an MkDocs or Zensical site config anywhere up to
/// it can decide a file's flavor. Without either only the directory holding
/// each watched path is, since nothing says how far up the project reaches.
/// Every directory a site lookup probes is subscribed too, since a site
/// config created there decides the flavor of the files below it.
///
/// The paths come back canonicalized because a watched file can sit in a
/// directory subscribed this way, where it is the only thing the run lints.
fn config_directories(
    watch_paths: &[String],
    root: Option<&Path>,
) -> (BTreeSet<PathBuf>, BTreeSet<PathBuf>, BTreeSet<PathBuf>) {
    let root = root.and_then(|root| root.canonicalize().ok());

    let mut watched_dirs: BTreeSet<PathBuf> = BTreeSet::new();
    let mut watched_files: BTreeSet<PathBuf> = BTreeSet::new();
    // A path named through a symlink lies in the site its name lies in, so
    // the directories it was named in are searched as well as the one it
    // resolves into: each directory on its named path that does not hold it
    // once resolved, as the docs directory holding a link to it, or to a
    // directory on its way, does not.
    let mut named_in: BTreeSet<PathBuf> = BTreeSet::new();
    for path in watch_paths {
        let named = Path::new(path);
        let Ok(canonical) = named.canonicalize() else {
            continue;
        };
        let named = std::path::absolute(named).unwrap_or_else(|_| named.to_path_buf());
        let named = rumdl_lib::workspace_index::normalize_relative_path(&named);
        named_in.extend(
            named
                .ancestors()
                .skip(1)
                .filter_map(|dir| dir.canonicalize().ok())
                .filter(|dir| !canonical.starts_with(dir)),
        );
        if canonical.is_dir() {
            watched_dirs.insert(canonical);
        } else {
            watched_files.insert(canonical);
        }
    }

    let mut subscribe: BTreeSet<PathBuf> = BTreeSet::new();
    let starts = watched_dirs
        .iter()
        .map(PathBuf::as_path)
        .chain(watched_files.iter().filter_map(|file| file.parent()))
        .chain(named_in.iter().map(PathBuf::as_path));
    for start in starts {
        subscribe.extend(ancestors_up_to(start, root.as_deref()));
        subscribe.extend(site_search_dirs(start));
    }
    // A project can keep its config in a `.config` subdirectory, which a
    // non-recursive subscription to the directory above it does not reach.
    let nested: Vec<PathBuf> = subscribe
        .iter()
        .map(|dir| dir.join(".config"))
        .filter(|dir| dir.is_dir())
        .collect();
    subscribe.extend(nested);

    // Anything inside a watched directory already arrives through that
    // directory's recursive subscription. Subscribing it again here would
    // shallow it: notify records recursion per exact path, so a non-recursive
    // watch on a directory below a recursive one stops the subdirectories
    // created there later from being watched at all.
    subscribe.retain(|dir| !watched_dirs.iter().any(|watched| dir.starts_with(watched)));

    (subscribe, watched_dirs, watched_files)
}

/// The directories holding site configs the last run read that no
/// subscription reaches yet: an `INHERIT` parent beside the project, or a
/// `mkdocs.yml` above a root the walk to [`config_directories`] stopped at.
/// A missing source's directory is watched too, since creating the file
/// changes the answer; while that directory is missing as well, its nearest
/// existing ancestor stands in, unless that is [`too_broad_to_watch`].
///
/// Returns the directories to subscribe and the missing source directories.
fn unwatched_site_config_dirs(scope: &WatchScope) -> (BTreeSet<PathBuf>, BTreeSet<PathBuf>) {
    let mut subscribe = BTreeSet::new();
    let mut missing = BTreeSet::new();
    for dir in scope.site_config_sources.iter().filter_map(|source| source.parent()) {
        let Some(existing) = dir.ancestors().find(|ancestor| ancestor.is_dir()) else {
            continue;
        };
        // Canonical, as event paths and the other subscriptions are.
        let canonical = existing.canonicalize().unwrap_or_else(|_| existing.to_path_buf());
        if let Ok(rest) = dir.strip_prefix(existing)
            && !rest.as_os_str().is_empty()
        {
            missing.insert(canonical.join(rest));
        }
        if !scope.config_dirs.contains(&canonical)
            && !scope.watched_dirs.iter().any(|watched| canonical.starts_with(watched))
            && !too_broad_to_watch(&canonical)
        {
            subscribe.insert(canonical);
        }
    }
    (subscribe, missing)
}

/// Subscribe to the directories of [`unwatched_site_config_dirs`].
fn subscribe_site_config_dirs(watcher: &mut RecommendedWatcher, scope: &mut WatchScope) {
    let (subscribe, missing) = unwatched_site_config_dirs(scope);
    scope.missing_site_dirs = missing;
    for dir in subscribe {
        match watcher.watch(&dir, RecursiveMode::NonRecursive) {
            Ok(()) => {
                scope.config_dirs.insert(dir);
            }
            Err(e) => eprintln!(
                "{}: Failed to watch {}: {}",
                "Warning".yellow().bold(),
                dir.display(),
                e
            ),
        }
    }
}

/// The `.config` directories an event brought into scope: ones that now exist
/// under a directory watched for configuration, and that are not watched yet.
///
/// Such a directory holds a config from the moment it exists, and the directory
/// above it is watched non-recursively, so a file written into it would deliver
/// no event until the watcher subscribes to it as well.
///
/// The event kind is not consulted. A directory arrives either created in place
/// or moved in, and the kinds a platform reports for a move differ; asking
/// whether the path is a directory the watcher lacks answers for both.
fn appeared_config_dirs<'a>(event: &'a Event, watched: &BTreeSet<PathBuf>) -> Vec<&'a Path> {
    event
        .paths
        .iter()
        .filter(|path| {
            path.file_name() == Some(OsStr::new(".config"))
                && !watched.contains(path.as_path())
                && path.parent().is_some_and(|parent| watched.contains(parent))
                && path.is_dir()
        })
        .map(PathBuf::as_path)
        .collect()
}

/// Subscribe to the config directories an event brought into scope, and answer
/// whether any appeared.
fn subscribe_config_dirs(watcher: &mut RecommendedWatcher, scope: &mut WatchScope, event: &Event) -> bool {
    let mut appeared = false;
    for dir in appeared_config_dirs(event, &scope.config_dirs) {
        match watcher.watch(dir, RecursiveMode::NonRecursive) {
            Ok(()) => {
                scope.config_dirs.insert(dir.to_path_buf());
                appeared = true;
            }
            Err(e) => eprintln!(
                "{}: Failed to watch {}: {}",
                "Warning".yellow().bold(),
                dir.display(),
                e
            ),
        }
    }
    appeared
}

/// `start` and each directory above it, up to and including `root`.
///
/// Stops at `start` when there is no root, or when `start` lies outside it.
fn ancestors_up_to(start: &Path, root: Option<&Path>) -> Vec<PathBuf> {
    let mut dirs = vec![start.to_path_buf()];
    let Some(root) = root.filter(|root| start.starts_with(root)) else {
        return dirs;
    };

    let mut dir = start;
    while dir != root
        && let Some(parent) = dir.parent()
    {
        dirs.push(parent.to_path_buf());
        dir = parent;
    }
    dirs
}

/// Clear the terminal screen
pub fn clear_screen() {
    // ANSI escape sequence to clear screen and move cursor to top-left
    print!("\x1B[2J\x1B[1;1H");
    let _ = io::stdout().flush();
}

/// Prints what is wrong with the loaded config. Clearing the screen erases it, so
/// every run prints it again after that.
fn report_config_warnings(sourced: &rumdl_config::SourcedConfig<rumdl_config::ConfigValidated>, silent: bool) {
    if silent {
        return;
    }
    let validation = sourced.validation_warnings.iter().map(|warning| &warning.message);
    for message in sourced.discovery_warnings.iter().chain(validation) {
        eprintln!("{} {message}", rumdl_lib::utils::warning_label("config warning"));
    }
}

/// Run the linter in watch mode, re-running on file changes
pub fn run_watch_mode(
    args: &crate::CheckArgs,
    global_config_path: Option<&str>,
    isolated: bool,
    quiet: bool,
    inline_overrides: &[toml::Table],
) {
    // Always use current directory for config discovery to ensure config files are found
    // when pre-commit or other tools pass relative file paths
    let discovery_dir = None;

    // Load initial configuration
    let mut sourced = crate::load_config_with_cli_error_handling_with_dir(global_config_path, isolated, discovery_dir);

    // Apply inline `--config` rule overrides at CLI precedence
    crate::cli_config_override::apply_inline_overrides(&mut sourced, inline_overrides);

    // Apply CLI argument overrides (e.g., --flavor)
    crate::apply_cli_overrides(&mut sourced, args);

    // Validate configuration
    let validation_warnings = rumdl_config::validate_builtin_config(&sourced);

    // Extract project_root before converting to Config (for exclude pattern resolution)
    let mut project_root = sourced.project_root.clone();

    // Keep the sourced form for `.editorconfig` provenance and the already
    // reported warnings for nested-config deduplication.
    let mut validated = sourced.clone().into_validated_unchecked();
    validated.validation_warnings = validation_warnings;
    let mut config: rumdl_config::Config = validated.clone().into();
    crate::apply_runtime_cli_overrides(&mut config, args);

    // Configure the file watcher
    let (tx, rx) = channel();

    let mut watcher = match RecommendedWatcher::new(
        tx,
        NotifyConfig::default().with_poll_interval(Duration::from_millis(500)),
    ) {
        Ok(w) => w,
        Err(e) => {
            eprintln!("{}: Failed to create file watcher: {}", "Error".red().bold(), e);
            crate::exit::tool_error();
        }
    };

    // Watch directories for markdown and config files
    let watch_paths = if args.paths.is_empty() {
        vec![".".to_string()]
    } else {
        args.paths.clone()
    };

    for path_str in &watch_paths {
        // Subscribed canonical, so events name paths as the watch scope does:
        // a path given as `.` would have them come back as `./docs`, which
        // matches no site config source.
        let path = Path::new(path_str);
        let path = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        if let Err(e) = watcher.watch(&path, RecursiveMode::Recursive) {
            eprintln!("{}: Failed to watch {}: {}", "Warning".yellow().bold(), path_str, e);
        }
    }

    // And the directories above them, which hold configs the run reads without
    // linting anything in them.
    let grouping_root = project_root
        .clone()
        .or_else(|| crate::resolution::enclosing_repository_root(None));
    let (config_dirs, watched_dirs, watched_files) = config_directories(&watch_paths, grouping_root.as_deref());
    for dir in &config_dirs {
        if let Err(e) = watcher.watch(dir, RecursiveMode::NonRecursive) {
            eprintln!(
                "{}: Failed to watch {}: {}",
                "Warning".yellow().bold(),
                dir.display(),
                e
            );
        }
    }

    // Also watch configuration files
    if let Some(config_path) = global_config_path
        && let Err(e) = watcher.watch(Path::new(config_path), RecursiveMode::NonRecursive)
    {
        eprintln!("{}: Failed to watch config file: {}", "Warning".yellow().bold(), e);
    }

    // Perform initial run
    clear_screen();
    let timestamp = Local::now().format("%H:%M:%S");
    println!("[{}] {}...", timestamp, "Starting linter in watch mode".green().bold());
    println!("{}", "Press Ctrl-C to exit".cyan());
    println!();
    report_config_warnings(&validated, args.silent);

    let explicit_config = global_config_path.is_some();
    let approvals = ToolApprovals::default();
    let watch_tools = args.allow_external_tools.then_some(&approvals);
    let outcome = perform_check_run(&CheckRunContext {
        watch_tools,
        args,
        config: &config,
        sourced: &validated,
        quiet,
        cache: None,
        workspace_cache_dir: None,
        project_root: project_root.as_deref(),
        grouping_root: grouping_root.as_deref(),
        inline_overrides,
        explicit_config,
        isolated,
        // Watch never owns a process exit and re-runs continuously; the
        // --deny-config-warnings decision does not apply here.
        external_config_warning: false,
    });
    // An empty selection or an early error must not grant the next run permission.
    approvals.0.get_or_init(HashMap::new);
    if !quiet {
        println!("\n{}", "Watching for file changes...".cyan());
    }

    // Whether an `.editorconfig` edit can change a result here. The opt-in may
    // live in a subdirectory config, which only the run itself resolves, so it
    // is read back from the run as well as from the root config: a run that
    // linted nothing answers for no subdirectory.
    let mut scope = WatchScope {
        reads_editorconfig: config.global.editorconfig || outcome.reads_editorconfig,
        site_config_sources: outcome.site_config_sources,
        missing_site_dirs: BTreeSet::new(),
        config_dirs,
        watched_files,
        watched_dirs,
    };
    subscribe_site_config_dirs(&mut watcher, &mut scope);

    // Main watch loop with improved debouncing
    let debounce_duration = Duration::from_millis(100); // 100ms debounce - responsive while catching most duplicate events

    loop {
        match rx.recv() {
            Ok(event_result) => {
                match event_result {
                    Ok(first_event) => {
                        // Check what kind of change occurred. A config directory
                        // that just appeared is one, whatever it holds already.
                        let appeared = subscribe_config_dirs(&mut watcher, &mut scope, &first_event);
                        let detected = change_detected(&first_event, &scope);
                        let Some(mut change_kind) = (if appeared {
                            Some(ChangeKind::Configuration)
                        } else {
                            detected
                        }) else {
                            continue;
                        };

                        // Collect all events that occur within the debounce window
                        let start = Instant::now();
                        while start.elapsed() < debounce_duration {
                            // Try to receive more events with a short timeout
                            if let Ok(Ok(event)) = rx.recv_timeout(Duration::from_millis(10)) {
                                // If we get a config change, that takes priority
                                if subscribe_config_dirs(&mut watcher, &mut scope, &event) {
                                    change_kind = ChangeKind::Configuration;
                                }
                                if let Some(kind) = change_detected(&event, &scope)
                                    && matches!(kind, ChangeKind::Configuration)
                                {
                                    change_kind = ChangeKind::Configuration;
                                }
                            }
                        }

                        // Handle configuration changes if needed
                        if matches!(change_kind, ChangeKind::Configuration) {
                            // Reload configuration
                            sourced = crate::load_config_with_cli_error_handling_with_dir(
                                global_config_path,
                                isolated,
                                discovery_dir,
                            );

                            // Re-apply inline `--config` rule overrides
                            crate::cli_config_override::apply_inline_overrides(&mut sourced, inline_overrides);

                            // Re-apply CLI argument overrides (e.g., --flavor)
                            crate::apply_cli_overrides(&mut sourced, args);

                            // Re-validate configuration
                            let validation_warnings = rumdl_config::validate_builtin_config(&sourced);

                            // Update project_root from reloaded config
                            project_root = sourced.project_root.clone();
                            validated = sourced.clone().into_validated_unchecked();
                            validated.validation_warnings = validation_warnings;
                            config = validated.clone().into();
                            crate::apply_runtime_cli_overrides(&mut config, args);
                        }

                        // Build the header message before clearing
                        let timestamp = chrono::Local::now().format("%H:%M:%S");
                        let header = match change_kind {
                            ChangeKind::Configuration => {
                                format!(
                                    "[{}] {}...\n\n",
                                    timestamp,
                                    "Configuration change detected".yellow().bold()
                                )
                            }
                            ChangeKind::SourceFile => {
                                format!("[{}] {}...\n\n", timestamp, "File change detected".cyan().bold())
                            }
                        };

                        // Clear and immediately print header
                        clear_screen();
                        print!("{header}");
                        let _ = io::stdout().flush();
                        report_config_warnings(&validated, args.silent);

                        // Re-run the check
                        let grouping_root = project_root
                            .clone()
                            .or_else(|| crate::resolution::enclosing_repository_root(None));
                        let outcome = perform_check_run(&CheckRunContext {
                            watch_tools,
                            args,
                            config: &config,
                            sourced: &validated,
                            quiet,
                            cache: None,
                            workspace_cache_dir: None,
                            project_root: project_root.as_deref(),
                            grouping_root: grouping_root.as_deref(),
                            inline_overrides,
                            explicit_config,
                            isolated,
                            // Watch never owns a process exit; the flag does not apply.
                            external_config_warning: false,
                        });
                        scope.reads_editorconfig = config.global.editorconfig || outcome.reads_editorconfig;
                        scope.site_config_sources = outcome.site_config_sources;
                        subscribe_site_config_dirs(&mut watcher, &mut scope);
                        if !quiet {
                            println!("\n{}", "Watching for file changes...".cyan());
                        }
                    }
                    Err(e) => {
                        eprintln!("{}: Watch error: {}", "Error".red().bold(), e);
                    }
                }
            }
            Err(e) => {
                eprintln!("{}: Failed to receive watch event: {}", "Error".red().bold(), e);
                crate::exit::tool_error();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use notify::event::{CreateKind, RemoveKind, RenameMode};
    use std::path::PathBuf;

    fn modified(path: &str) -> Event {
        Event {
            kind: EventKind::Modify(ModifyKind::Any),
            paths: vec![PathBuf::from(path)],
            attrs: Default::default(),
        }
    }

    /// A scope over paths that are all part of the run.
    fn scope(reads_editorconfig: bool) -> WatchScope {
        WatchScope {
            reads_editorconfig,
            ..Default::default()
        }
    }

    /// A scope whose one configuration directory holds `watched_files`.
    fn config_dir_scope(dir: &str, watched_files: &[&str]) -> WatchScope {
        WatchScope {
            reads_editorconfig: true,
            config_dirs: BTreeSet::from([PathBuf::from(dir)]),
            watched_files: watched_files.iter().map(PathBuf::from).collect(),
            ..Default::default()
        }
    }

    #[test]
    fn a_site_config_edit_is_a_configuration_change() {
        // A case-insensitive filesystem opens `MKDOCS.yml` as `mkdocs.yml`.
        for name in [
            "mkdocs.yml",
            "mkdocs.yaml",
            "zensical.toml",
            "MKDOCS.yml",
            "Zensical.TOML",
        ] {
            assert!(
                matches!(
                    change_detected(&modified(&format!("/project/{name}")), &scope(false)),
                    Some(ChangeKind::Configuration)
                ),
                "{name}"
            );
        }
        for name in ["mkdocs.yml.bak", "my-mkdocs.yml", "zensical.tom"] {
            assert!(
                !matches!(
                    change_detected(&modified(&format!("/project/{name}")), &scope(false)),
                    Some(ChangeKind::Configuration)
                ),
                "{name}"
            );
        }
    }

    #[test]
    fn an_inherited_site_config_is_a_configuration_change_only_once_read() {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path().canonicalize().unwrap().join("base.yml");
        std::fs::write(&base, "docs_dir: pages\n").unwrap();
        let event = modified(base.to_str().unwrap());
        assert!(change_detected(&event, &scope(false)).is_none());
        let reading = WatchScope {
            site_config_sources: BTreeSet::from([base.clone()]),
            ..Default::default()
        };
        assert!(matches!(
            change_detected(&event, &reading),
            Some(ChangeKind::Configuration)
        ));
        // Removed: the event still names it.
        std::fs::remove_file(&base).unwrap();
        assert!(matches!(
            change_detected(&event, &reading),
            Some(ChangeKind::Configuration)
        ));
        let other = modified(temp.path().join("other.yml").to_str().unwrap());
        assert!(change_detected(&other, &reading).is_none());
    }

    /// Removing or renaming a directory reports only the directory, so one
    /// that took a site config source along is a configuration change.
    #[test]
    fn removing_the_directory_of_an_inherited_site_config_is_a_configuration_change() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let reading = WatchScope {
            site_config_sources: BTreeSet::from([root.join("shared/base/base.yml")]),
            ..Default::default()
        };
        let event = |kind: EventKind, path: &Path| Event {
            kind,
            paths: vec![path.to_path_buf()],
            attrs: Default::default(),
        };
        // The paths are gone by the time the event is read, as here.
        for dir in [root.join("shared/base"), root.join("shared")] {
            for kind in [
                EventKind::Remove(RemoveKind::Any),
                EventKind::Remove(RemoveKind::Folder),
                EventKind::Modify(ModifyKind::Name(RenameMode::From)),
                EventKind::Modify(ModifyKind::Name(RenameMode::Any)),
            ] {
                assert!(
                    matches!(
                        change_detected(&event(kind, &dir), &reading),
                        Some(ChangeKind::Configuration)
                    ),
                    "{kind:?} {}",
                    dir.display()
                );
            }
        }
        // A directory beside the source, or a change inside the directory that
        // leaves it in place, says nothing about the source.
        let unrelated = [
            event(EventKind::Remove(RemoveKind::Folder), &root.join("shared/other")),
            event(EventKind::Remove(RemoveKind::Folder), &root.join("shared/bas")),
            event(EventKind::Modify(ModifyKind::Any), &root.join("shared/base")),
            event(EventKind::Create(CreateKind::Folder), &root.join("shared/base")),
        ];
        for unrelated in unrelated {
            assert!(change_detected(&unrelated, &reading).is_none(), "{unrelated:?}");
        }
    }

    #[test]
    fn a_markdown_edit_is_a_source_change() {
        assert!(matches!(
            change_detected(&modified("docs/guide.md"), &scope(false)),
            Some(ChangeKind::SourceFile)
        ));
    }

    #[test]
    fn a_rumdl_config_edit_is_a_configuration_change() {
        assert!(matches!(
            change_detected(&modified(".rumdl.toml"), &scope(false)),
            Some(ChangeKind::Configuration)
        ));
    }

    #[test]
    fn an_editorconfig_edit_is_a_configuration_change_when_rumdl_reads_it() {
        assert!(
            matches!(
                change_detected(&modified("docs/.editorconfig"), &scope(true)),
                Some(ChangeKind::Configuration)
            ),
            "an opted-in project must re-lint when its .editorconfig changes"
        );
    }

    #[test]
    fn an_editorconfig_edit_is_ignored_when_rumdl_does_not_read_it() {
        assert!(
            change_detected(&modified(".editorconfig"), &scope(false)).is_none(),
            "without the opt-in the file cannot change the result, so it must not trigger a run"
        );
    }

    #[test]
    fn a_file_rumdl_never_lints_is_ignored() {
        assert!(change_detected(&modified("src/main.rs"), &scope(true)).is_none());
    }

    #[test]
    fn a_new_editorconfig_counts_like_an_edited_one() {
        let event = Event {
            kind: EventKind::Create(CreateKind::File),
            paths: vec![PathBuf::from(".editorconfig")],
            attrs: Default::default(),
        };
        assert!(matches!(
            change_detected(&event, &scope(true)),
            Some(ChangeKind::Configuration)
        ));
    }

    #[test]
    fn a_config_edit_above_the_watched_path_is_a_configuration_change() {
        assert!(
            matches!(
                change_detected(&modified("/project/.rumdl.toml"), &config_dir_scope("/project", &[])),
                Some(ChangeKind::Configuration)
            ),
            "the run reads that config, so an edit to it has to re-run the check"
        );
    }

    #[test]
    fn a_markdown_edit_above_the_watched_path_is_not_a_source_change() {
        assert!(
            change_detected(&modified("/project/README.md"), &config_dir_scope("/project", &[])).is_none(),
            "that directory is watched for its configs; the file itself is not being linted"
        );
    }

    #[test]
    fn a_watched_file_is_a_source_change_but_the_neighbours_it_shares_a_directory_with_are_not() {
        let watch = config_dir_scope("/project", &["/project/doc.md"]);
        assert!(
            matches!(
                change_detected(&modified("/project/doc.md"), &watch),
                Some(ChangeKind::SourceFile)
            ),
            "the run was pointed at this file, so its edits are the point of watching"
        );
        assert!(
            change_detected(&modified("/project/other.md"), &watch).is_none(),
            "its directory is subscribed for configs; the run never lints the file next to it"
        );
    }

    /// A temporary directory marked as a repository root, so a site lookup's
    /// walk stops there. Unmarked, the directories it probes above the fixture
    /// depend on where the system keeps temporary directories: inside a
    /// repository or the home directory, they include directories above it.
    fn repository() -> (tempfile::TempDir, PathBuf) {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        std::fs::create_dir(root.join(".git")).unwrap();
        (temp, root)
    }

    #[test]
    fn the_directories_watched_for_configs_reach_the_project_root() {
        let (_temp, root) = repository();
        std::fs::create_dir_all(root.join("docs/guide")).unwrap();

        let (subscribe, _, watched_files) =
            config_directories(&[root.join("docs/guide").to_string_lossy().into_owned()], Some(&root));

        assert_eq!(
            subscribe,
            BTreeSet::from([root.clone(), root.join("docs")]),
            "the watched directory arrives recursively; everything above it up to the root does not"
        );
        assert!(
            watched_files.is_empty(),
            "and a directory target names no file that has to stay in scope"
        );
    }

    #[test]
    fn a_dot_config_directory_above_the_watched_path_is_watched_too() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        std::fs::create_dir_all(root.join("docs")).unwrap();
        std::fs::create_dir_all(root.join(".config")).unwrap();
        std::fs::write(root.join(".config/rumdl.toml"), "").unwrap();

        let (subscribe, _, _) = config_directories(&[root.join("docs").to_string_lossy().into_owned()], Some(&root));

        assert!(
            subscribe.contains(&root.join(".config")),
            "a config kept there is discovered, so it has to be watched, got {subscribe:?}"
        );
    }

    /// Every subscription is non-recursive, and notify records recursion per
    /// exact path, so one landing inside a recursively watched directory would
    /// stop subdirectories created there later from being watched at all.
    #[test]
    fn nothing_inside_a_watched_tree_is_subscribed_again() {
        let (_temp, root) = repository();
        std::fs::create_dir_all(root.join("docs/guide")).unwrap();
        std::fs::create_dir_all(root.join("docs/.config")).unwrap();
        std::fs::write(root.join("docs/guide/doc.md"), "# Title\n").unwrap();

        for below in ["docs/guide", "docs/guide/doc.md"] {
            let (subscribe, _, _) = config_directories(
                &[
                    root.join("docs").to_string_lossy().into_owned(),
                    root.join(below).to_string_lossy().into_owned(),
                ],
                Some(&root),
            );

            assert_eq!(
                subscribe,
                BTreeSet::from([root.clone()]),
                "the recursive watch on docs covers everything under it, including its .config, \
                 so watching {below} too may add nothing below docs; only the root above it stays"
            );
        }
    }

    #[test]
    fn a_dot_config_directory_that_appears_while_watching_is_picked_up() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        std::fs::create_dir_all(root.join(".config")).unwrap();
        let watched = BTreeSet::from([root.clone()]);

        // Created in place, and moved in from elsewhere, which platforms report
        // as anything from a create to a rename to a plain modification.
        for kind in [
            EventKind::Create(CreateKind::Folder),
            EventKind::Modify(ModifyKind::Name(RenameMode::To)),
            EventKind::Modify(ModifyKind::Any),
        ] {
            let event = Event {
                kind,
                paths: vec![root.join(".config")],
                attrs: Default::default(),
            };
            assert_eq!(
                appeared_config_dirs(&event, &watched),
                vec![root.join(".config")],
                "a config written into it afterwards has to be noticed, whatever {kind:?} says"
            );
        }

        let created = Event {
            kind: EventKind::Create(CreateKind::Folder),
            paths: vec![root.join(".config")],
            attrs: Default::default(),
        };
        assert!(
            appeared_config_dirs(&created, &BTreeSet::from([root.join("elsewhere")])).is_empty(),
            "a directory this run does not read configuration from stays out of scope"
        );
        assert!(
            appeared_config_dirs(&created, &BTreeSet::from([root.clone(), root.join(".config")])).is_empty(),
            "and one the watcher already follows is not resubscribed on every event"
        );
    }

    #[test]
    fn the_directory_holding_a_watched_file_is_watched_and_the_file_stays_in_scope() {
        let (_temp, root) = repository();
        std::fs::write(root.join("doc.md"), "# Title\n").unwrap();

        let (subscribe, _, watched_files) =
            config_directories(&[root.join("doc.md").to_string_lossy().into_owned()], None);

        assert_eq!(
            subscribe,
            BTreeSet::from([root.clone()]),
            "a config beside the watched file still has to be noticed"
        );
        assert_eq!(
            watched_files,
            BTreeSet::from([root.join("doc.md")]),
            "and the watched file itself lives there, so its edits still count"
        );
    }

    /// A file named through a symlink in a site's docs directory is a page of
    /// that site, so a site config created or edited there has to be noticed,
    /// although the file itself lives elsewhere.
    #[cfg(unix)]
    #[test]
    fn the_site_a_watched_file_is_named_in_is_watched() {
        let (_temp, root) = repository();
        std::fs::create_dir_all(root.join("site/docs")).unwrap();
        std::fs::create_dir_all(root.join("shared")).unwrap();
        std::fs::write(root.join("shared/link.md"), "# Title\n").unwrap();
        std::os::unix::fs::symlink(root.join("shared/link.md"), root.join("site/docs/link.md")).unwrap();

        let (subscribe, _, watched_files) = config_directories(
            &[root.join("site/docs/link.md").to_string_lossy().into_owned()],
            Some(&root),
        );

        assert_eq!(
            subscribe,
            BTreeSet::from([
                root.clone(),
                root.join("shared"),
                root.join("site"),
                root.join("site/docs")
            ]),
            "the site the file is named in decides its flavor, and its own directory holds its edits"
        );
        assert_eq!(watched_files, BTreeSet::from([root.join("shared/link.md")]));
    }

    /// A directory named through a symlink in a site's docs directory holds
    /// pages of that site, so that site's config is watched, as for a file.
    #[cfg(unix)]
    #[test]
    fn the_site_a_watched_directory_is_named_in_is_watched() {
        let (_temp, root) = repository();
        std::fs::create_dir_all(root.join("site/docs")).unwrap();
        std::fs::create_dir_all(root.join("shared/pages")).unwrap();
        std::os::unix::fs::symlink(root.join("shared/pages"), root.join("site/docs/linked")).unwrap();

        let (subscribe, watched_dirs, _) = config_directories(
            &[root.join("site/docs/linked").to_string_lossy().into_owned()],
            Some(&root),
        );

        assert_eq!(
            subscribe,
            BTreeSet::from([
                root.clone(),
                root.join("shared"),
                root.join("site"),
                root.join("site/docs")
            ]),
            "the site the directory is named in decides the flavor of its files"
        );
        assert_eq!(watched_dirs, BTreeSet::from([root.join("shared/pages")]));
    }

    /// A file named through a symlink to a directory on its way, as
    /// `docs/shared/index.md` with `docs/shared` linking out of the docs
    /// directory, is a page of the site it is named in, as for a link to the
    /// file itself.
    #[cfg(unix)]
    #[test]
    fn the_site_a_watched_file_is_named_in_through_a_linked_directory_is_watched() {
        let (_temp, root) = repository();
        std::fs::create_dir_all(root.join("site/docs")).unwrap();
        std::fs::create_dir_all(root.join("shared")).unwrap();
        std::fs::write(root.join("shared/index.md"), "# Title\n").unwrap();
        std::os::unix::fs::symlink(root.join("shared"), root.join("site/docs/shared")).unwrap();

        let (subscribe, _, watched_files) = config_directories(
            &[root.join("site/docs/shared/index.md").to_string_lossy().into_owned()],
            Some(&root),
        );

        assert_eq!(
            subscribe,
            BTreeSet::from([
                root.clone(),
                root.join("shared"),
                root.join("site"),
                root.join("site/docs")
            ]),
            "the site the file is named in decides its flavor"
        );
        assert_eq!(watched_files, BTreeSet::from([root.join("shared/index.md")]));
    }

    /// A site config the run read is watched wherever it lives, except where
    /// a subscription already reaches it.
    #[test]
    fn the_directory_of_every_site_config_read_is_watched() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        for dir in ["site/docs", "shared", "above"] {
            std::fs::create_dir_all(root.join(dir)).unwrap();
        }
        let scope = WatchScope {
            site_config_sources: BTreeSet::from([
                root.join("site/mkdocs.yml"),
                root.join("shared/base.yml"),
                root.join("site/docs/nested.yml"),
                root.join("above/mkdocs.yml"),
                root.join("gone/base.yml"),
            ]),
            config_dirs: BTreeSet::from([root.join("above")]),
            watched_dirs: BTreeSet::from([root.join("site/docs")]),
            ..Default::default()
        };
        let (subscribe, missing) = unwatched_site_config_dirs(&scope);
        assert_eq!(
            subscribe,
            BTreeSet::from([root.clone(), root.join("site"), root.join("shared")]),
            "subscribed already: above (a config directory), site/docs (watched); \
             gone does not exist, so the root above it stands in"
        );
        assert_eq!(missing, BTreeSet::from([root.join("gone")]));
    }

    /// An `INHERIT` parent can name a directory that does not exist yet. The
    /// nearest existing directory is watched in its place, and each directory
    /// created on the way there is a change, whose re-run then watches it.
    #[test]
    fn a_directory_created_on_the_way_to_a_missing_site_config_is_a_change() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let mut scope = WatchScope {
            site_config_sources: BTreeSet::from([root.join("shared/base/base.yml")]),
            ..Default::default()
        };
        let (subscribe, missing) = unwatched_site_config_dirs(&scope);
        assert_eq!(subscribe, BTreeSet::from([root.clone()]));
        assert_eq!(missing, BTreeSet::from([root.join("shared/base")]));
        scope.missing_site_dirs = missing;
        scope.config_dirs = subscribe;

        let created = |path: PathBuf| Event {
            kind: EventKind::Create(CreateKind::Folder),
            paths: vec![path],
            attrs: Default::default(),
        };
        for on_the_way in ["shared", "shared/base"] {
            assert!(
                matches!(
                    change_detected(&created(root.join(on_the_way)), &scope),
                    Some(ChangeKind::Configuration)
                ),
                "{on_the_way} leads to the missing parent config"
            );
        }
        for elsewhere in [root.join("other"), root.join("shared/other"), root.clone()] {
            assert!(
                change_detected(&created(elsewhere.clone()), &scope).is_none(),
                "{} leads nowhere the run reads from",
                elsewhere.display()
            );
        }

        std::fs::create_dir(root.join("shared")).unwrap();
        let (subscribe, missing) = unwatched_site_config_dirs(&scope);
        assert_eq!(
            (subscribe, missing),
            (
                BTreeSet::from([root.join("shared")]),
                BTreeSet::from([root.join("shared/base")])
            ),
            "the re-run watches the new directory, closer to the parent config"
        );
    }

    /// A site config created anywhere a site lookup probes decides the flavor
    /// of the files below it, also above the project root, up to the
    /// repository root.
    #[test]
    fn the_directories_a_site_lookup_probes_are_watched() {
        let temp = tempfile::tempdir().unwrap();
        let repo = temp.path().canonicalize().unwrap().join("repo");
        std::fs::create_dir_all(repo.join(".git")).unwrap();
        std::fs::create_dir_all(repo.join("project/docs")).unwrap();

        let (subscribe, _, _) = config_directories(
            &[repo.join("project/docs").to_string_lossy().into_owned()],
            Some(&repo.join("project")),
        );
        assert_eq!(
            subscribe,
            BTreeSet::from([repo.clone(), repo.join("project")]),
            "the repository root above the project root is probed for a site config"
        );
    }

    /// Without a rumdl config the walk for configs reaches the enclosing
    /// repository, where an MkDocs site config can sit above the watched path.
    #[test]
    fn the_directories_watched_for_configs_reach_the_given_root() {
        let (_temp, root) = repository();
        std::fs::create_dir_all(root.join("docs")).unwrap();
        let docs = [root.join("docs").to_string_lossy().into_owned()];
        let (subscribe, watched_dirs, _) = config_directories(&docs, Some(&root));
        assert_eq!(subscribe, BTreeSet::from([root.clone()]));
        assert_eq!(watched_dirs, BTreeSet::from([root.join("docs")]));
    }

    #[test]
    fn a_nested_watched_directory_adds_no_subscription_of_its_own() {
        let (_temp, root) = repository();
        std::fs::create_dir_all(root.join("docs")).unwrap();

        let (subscribe, _, watched_files) = config_directories(
            &[
                root.to_string_lossy().into_owned(),
                root.join("docs").to_string_lossy().into_owned(),
            ],
            Some(&root),
        );

        assert!(
            subscribe.is_empty(),
            "both are watched recursively already, got {subscribe:?}"
        );
        assert!(watched_files.is_empty(), "and neither target is a single file");
    }
}
