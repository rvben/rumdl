//! Per-directory configuration resolution.
//!
//! Groups files by their effective config, enabling subdirectory configs
//! to override the root config for files within their scope. This follows
//! the Ruff model: subdirectory configs are standalone by default, and
//! users can use `extends` for inheritance.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use rumdl_lib::config as rumdl_config;
use rumdl_lib::config::editorconfig::{self, EditorConfigSettings, EditorConfigWarning, indent_problems};
use rumdl_lib::discovery::resolve_for_matching;
use rumdl_lib::rule::Rule;

use crate::cache::LintCache;
use crate::file_processor::{CacheHashes, RuleSets};

/// A group of files that share the same configuration.
pub struct ConfigGroup {
    pub config: rumdl_config::Config,
    pub rule_sets: RuleSets,
    pub cache_hashes: Option<Arc<CacheHashes>>,
    pub external_tools_blocked: bool,
    pub files: Vec<String>,
}

/// Report an `--only-code-block-tools` run that has nothing configured to run.
///
/// Only mode drops the outer document's rules, so a configuration with no
/// language holding a tool leaves the run with no work at all: it reads every
/// file, reports nothing and exits 0, which is indistinguishable from a clean
/// check. That is the same silence `validate_code_block_tools` refuses for a
/// tool id that resolves to nothing.
///
/// Asked of the resolved groups rather than the root config, because a
/// subdirectory config can be the one carrying the tools.
pub fn report_only_mode_without_tools(groups: &[ConfigGroup], args: &crate::CheckArgs) -> bool {
    if args.code_block_tools_mode() != crate::CodeBlockToolsMode::Only
        || groups.iter().any(|group| runs_a_tool(&group.config.code_block_tools))
    {
        return false;
    }

    if !args.silent {
        eprintln!(
            "{} --only-code-block-tools: no code-block tools are \
             configured, so nothing was checked",
            rumdl_lib::utils::warning_label("config warning")
        );
    }
    true
}

/// Report the configured code-block tools whose binaries are not installed.
///
/// The tools rumdl drives are installed separately from rumdl, so the common
/// case in CI and in a pre-commit hook is a machine that has rumdl and none of
/// them. Under `on-missing-tool-binary = "ignore"` every block is then skipped
/// in silence and the run reports success without having checked a single code
/// block. `warn`, the default, says so once for the run: exit code 0 still, and
/// `--deny-config-warnings` is what turns it into a failure.
///
/// Asked of the configuration rather than of the documents, so it costs one PATH
/// lookup per tool no matter how many files are checked, and says the same thing
/// whichever files a run happens to cover. It follows that a tool can be reported
/// missing when no block would have used it - which is still true, and still the
/// thing the user has to fix.
pub fn report_missing_tool_binaries(groups: &[ConfigGroup], args: &crate::CheckArgs) -> bool {
    use rumdl_lib::code_block_tools::{OnMissing, ToolExecutor, ToolRegistry, ToolSlot, is_rumdl_builtin};

    if !args.allow_external_tools || args.code_block_tools_mode() == crate::CodeBlockToolsMode::Disabled {
        return false;
    }

    // `check` runs the lint tools and a fixing run the format ones. Reporting the
    // slot that will not run would name a binary this run never needed.
    let slot = if args.fix_mode == crate::FixMode::Check {
        ToolSlot::Lint
    } else {
        ToolSlot::Format
    };

    let mut missing: BTreeSet<String> = BTreeSet::new();

    for group in groups {
        let config = &group.config.code_block_tools;
        if !config.enabled || config.on_missing_tool_binary != OnMissing::Warn {
            continue;
        }

        // The same configuration can cover documents in several projects.
        let project_lookup = config
            .binary_preferences
            .values()
            .any(|preference| *preference != rumdl_lib::code_block_tools::BinaryPreference::OnlySystem);
        let roots: BTreeSet<_> = if project_lookup {
            group
                .files
                .iter()
                .map(|file| rumdl_lib::code_block_tools::binary::project_root(Path::new(file)))
                .collect()
        } else {
            BTreeSet::from([std::env::current_dir().unwrap_or_default()])
        };
        let executors: Vec<_> = roots
            .into_iter()
            .map(|root| {
                ToolExecutor::new(config.timeout).with_binary_resolution(config.binary_preferences.clone(), root)
            })
            .collect();

        let registry = ToolRegistry::new(config.tools.clone());
        for language in config.languages.values() {
            if !language.enabled {
                continue;
            }
            let tool_ids = match slot {
                ToolSlot::Lint => &language.lint,
                ToolSlot::Format => &language.format,
            };
            for tool_id in tool_ids {
                if is_rumdl_builtin(tool_id) || registry.definition_problem(tool_id, slot).is_some() {
                    continue;
                }
                let Some(tool_def) = registry.resolve(tool_id, slot) else {
                    // An unresolvable id is not a missing binary, and config
                    // validation already reports it under its own name.
                    continue;
                };
                let Some(binary) = tool_def.command.first() else {
                    continue;
                };
                if executors.iter().any(|executor| !executor.is_tool_available(binary)) {
                    missing.insert(binary.clone());
                }
            }
        }
    }

    if missing.is_empty() {
        return false;
    }

    if !args.silent {
        let names: Vec<&str> = missing.iter().map(String::as_str).collect();
        eprintln!(
            "{} code-block tools not installed: {}. \
             Those code blocks were not checked. Install them, or set \
             `code-block-tools.on-missing-tool-binary` to \"fail\" to stop the run \
             or \"ignore\" to accept the gap",
            rumdl_lib::utils::warning_label("config warning"),
            names.join(", ")
        );
    }
    true
}

/// Whether any language in this configuration would hand a block to a tool.
fn runs_a_tool(config: &rumdl_lib::code_block_tools::CodeBlockToolsConfig) -> bool {
    config
        .languages
        .values()
        .any(|language| language.enabled && !(language.lint.is_empty() && language.format.is_empty()))
}

/// The run's root configuration, in both the forms grouping needs.
///
/// `config` is what every file falls back to. `sourced` is the same
/// configuration with provenance intact, which `.editorconfig` layers into: it
/// can only fill in a setting no rumdl config mentions, and that distinction
/// exists solely in the sourced form.
pub struct RootConfig<'a> {
    pub config: &'a rumdl_config::Config,
    pub sourced: &'a rumdl_config::SourcedConfig<rumdl_config::ConfigValidated>,
}

/// The two roots that anchor config resolution for a run.
///
/// They coincide for the common case (a project root discovered below the cwd).
/// They diverge only for a multi-path run with no discovered project config: then
/// `grouping_root` is the common-ancestor anchor (so subdirectory configs are still
/// grouped) while `project_root` stays unset (so the cache dir, per-file globs and
/// displayed paths remain cwd-relative).
pub struct ResolutionRoots<'a> {
    /// Upper bound for the per-directory config walk.
    pub grouping_root: Option<&'a Path>,
    /// The run's project root; bases a discovered subdir config's per-file globs.
    pub project_root: Option<&'a Path>,
}

/// The directory a config file governs (its scope).
///
/// For `.rumdl.toml`, `rumdl.toml` and `pyproject.toml` this is the containing
/// directory. A `.config/rumdl.toml` config governs the directory that holds
/// `.config/`, not `.config/` itself, so its scope is the grandparent. Used to base
/// a discovered subdir config's per-file globs on the files it actually governs.
fn config_scope_dir(config_path: &Path) -> Option<&Path> {
    let parent = config_path.parent()?;
    if parent.file_name() == Some(std::ffi::OsStr::new(".config")) {
        parent.parent()
    } else {
        Some(parent)
    }
}

/// Check whether a config path is at a root-level location.
///
/// Root-level means the config lives directly in the project root
/// or in `project_root/.config/`. Both are considered the "root config"
/// and should not create a separate subdirectory group.
///
/// Paths are canonicalized before comparison so platform-specific
/// representations do not cause a false negative. On Windows the discovered
/// `config_path` is a canonical, long-name `\\?\` path while `project_root` may
/// be an 8.3 short name (e.g. `RUNNER~1`); on Unix symlinks can differ. A false
/// negative here misclassifies the root config as a subdirectory config and
/// reloads it without the inline `--config` overrides.
fn is_root_level_config(config_path: &Path, project_root: &Path) -> bool {
    let canon = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let Some(parent) = config_path.parent() else {
        return false;
    };
    let parent = canon(parent);
    // Direct child of project root: .rumdl.toml, rumdl.toml, pyproject.toml
    // or config in a `.config/` subdirectory: .config/rumdl.toml
    parent == canon(project_root) || parent == canon(&project_root.join(".config"))
}

/// Resolve files into config groups based on per-directory config discovery.
///
/// In auto-discovery mode, files in subdirectories that contain their own
/// config files will use that config instead of the root config.
///
/// Fast path: when discovery is bypassed (`bypass_discovery`, i.e. an explicit
/// `--config` or `--isolated`) or there is no grouping root, all files use the root
/// config (zero overhead).
///
/// `inline_overrides` are the inline `--config 'RULE.key=value'` overrides already
/// merged into `root_config`; they are re-applied on top of each discovered
/// subdirectory config so CLI precedence holds across every group, not just the root.
///
/// See [`ResolutionRoots`] for how the grouping root and project root relate.
pub fn resolve_config_groups(
    file_paths: &[String],
    root: &RootConfig<'_>,
    args: &crate::CheckArgs,
    roots: &ResolutionRoots<'_>,
    inline_overrides: &[toml::Table],
    cache: &Option<Arc<LintCache>>,
    bypass_discovery: bool,
) -> ResolvedGroups {
    let mut grouping = Grouping::default();
    // Root CLI2 ignores select files for the whole invocation, including
    // groups whose native rumdl config replaces the root rule settings.
    let selected_files: Vec<String>;
    let file_paths = if args.no_exclude || !root.config.cli2_ignores.iter().any(|scope| scope.root) {
        file_paths
    } else {
        selected_files = file_paths
            .iter()
            .filter(|file| {
                !root
                    .config
                    .cli2_ignores
                    .iter()
                    .any(|scope| scope.root && scope.matches(Path::new(file)))
            })
            .cloned()
            .collect();
        &selected_files
    };
    // CLI2's invocation directory bounds nested configuration even outside a
    // repository. Markdownlint discovery does not set rumdl's project root.
    let markdownlint_root = root
        .sourced
        .loaded_files
        .iter()
        .any(|file| {
            Path::new(file)
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with(".markdownlint") || name == "markdownlint.json")
        })
        .then(|| std::env::current_dir().ok())
        .flatten();
    let grouping_root = roots.grouping_root.or(markdownlint_root.as_deref());
    // Fast path: discovery bypassed or no grouping root; all files use the root config
    if bypass_discovery || grouping_root.is_none() {
        grouping.push_groups(root.sourced, root.config.clone(), file_paths.to_vec(), args, cache);
        return grouping.finish();
    }

    // The root warnings were already surfaced by the command. Deduplicate
    // inherited messages while still recording warnings in every nested config.
    grouping
        .reported
        .extend(root.sourced.discovery_warnings.iter().cloned());
    grouping.reported.extend(
        root.sourced
            .validation_warnings
            .iter()
            .map(|warning| warning.message.clone()),
    );

    let grouping_root = grouping_root.unwrap();

    // Cache: directory → Option<config file path>
    // None means "no subdirectory config found, use root"
    let mut dir_config_cache: HashMap<PathBuf, Option<PathBuf>> = HashMap::new();

    // Map each file to its effective config path.
    // BTreeMap ensures deterministic group ordering across runs.
    let mut file_config_map: BTreeMap<Option<PathBuf>, Vec<String>> = BTreeMap::new();

    for file_path in file_paths {
        let path = rumdl_lib::workspace_index::absolute_selection_path(Path::new(file_path))
            .unwrap_or_else(|_| PathBuf::from(file_path));
        let parent_dir = match path.parent() {
            Some(dir) if dir.is_dir() => dir.to_path_buf(),
            _ => grouping_root.to_path_buf(),
        };

        // Look up or discover the config for this directory
        let config_path = discover_with_cache(&parent_dir, grouping_root, &mut dir_config_cache);

        // Configs at the grouping root level use the already-loaded root config
        let effective_config = config_path.filter(|cp| !is_root_level_config(cp, grouping_root));

        file_config_map
            .entry(effective_config)
            .or_default()
            .push(file_path.clone());
    }

    for (config_path, files) in file_config_map {
        // A directory holding only source code has nothing rumdl lints (the files
        // are skipped or refused), so its configuration is read to decide which
        // of them an ignore covers but any problem with it is not worth raising.
        let reports_problems = files.iter().any(|file| is_lintable_target(file));
        match config_path {
            None => {
                // Root config group
                grouping.push_groups(root.sourced, root.config.clone(), files, args, cache);
            }
            Some(path) => {
                // Subdirectory config group. Base its per-file globs on the real
                // project root, or on the directory the config governs when there is
                // none, never on the grouping anchor (which may sit above its scope).
                let subconfig_root = roots
                    .project_root
                    .or_else(|| config_scope_dir(&path))
                    .unwrap_or(grouping_root);
                match rumdl_config::SourcedConfig::load_sourced_for_path(&path, subconfig_root) {
                    Ok(mut sourced) => {
                        // Validate the file and inline settings before the CLI
                        // rule lists replace their values.
                        crate::cli_config_override::apply_inline_overrides(&mut sourced, inline_overrides);
                        crate::cli_utils::apply_cli_flavor(&mut sourced, args);
                        let validation = rumdl_config::validate_builtin_config(&sourced);
                        if reports_problems {
                            grouping
                                .load_warnings
                                .extend(sourced.discovery_warnings.iter().cloned());
                        }
                        let messages = sourced
                            .discovery_warnings
                            .iter()
                            .cloned()
                            .chain(validation.into_iter().map(|warning| warning.message));
                        for message in messages.filter(|_| reports_problems) {
                            grouping.config_warning = true;
                            if !args.silent && grouping.reported.insert(message.clone()) {
                                eprintln!("{} {message}", rumdl_lib::utils::warning_label("config warning"));
                            }
                        }
                        crate::apply_cli_overrides(&mut sourced, args);
                        let sourced = sourced.into_validated_unchecked();
                        let mut subdir_config: rumdl_config::Config = sourced.clone().into();
                        crate::apply_runtime_cli_overrides(&mut subdir_config, args);

                        grouping.push_groups(&sourced, subdir_config, files, args, cache);
                    }
                    Err(e) => {
                        // A subdirectory config that cannot be loaded is a configuration
                        // problem, so it counts whether or not it is printed: the files it
                        // governs are linted under settings their author did not write.
                        // Suppressed by --silent like every other config warning.
                        grouping.config_warning |= reports_problems;
                        grouping.failed_configs.push((path.clone(), e.to_string()));
                        if !args.silent && reports_problems {
                            eprintln!(
                                "{} Failed to load config {}: {}. Using root config for affected files.",
                                rumdl_lib::utils::warning_label("config warning"),
                                path.display(),
                                e
                            );
                        }

                        grouping.push_groups(root.sourced, root.config.clone(), files, args, cache);
                    }
                }
            }
        }
    }

    grouping.finish()
}

/// The config groups a run resolved to, and whether resolving them turned up a
/// configuration problem.
pub struct ResolvedGroups {
    pub groups: Vec<ConfigGroup>,
    /// Set when a subdirectory config failed to load, or an `.editorconfig`
    /// property was read but could not be applied. Reported like rumdl's own
    /// config warnings, and counted the same way by `--deny-config-warnings`.
    pub config_warning: bool,
    /// Subdirectory configs that could not be loaded, with the reason. `check`
    /// falls back to the root config for their files and warns; a caller that
    /// cannot tolerate a silently different config reads this instead.
    pub failed_configs: Vec<(PathBuf, String)>,
    /// What loading left out of the subdirectory configs. `check` prints it as it
    /// resolves; a caller that resolves under `--silent` reports it from here.
    pub load_warnings: Vec<String>,
}

/// The groups being built, plus the state that spans them.
#[derive(Default)]
struct Grouping {
    groups: Vec<ConfigGroup>,
    /// The `.editorconfig` messages already printed, so one covering many files
    /// is reported once for the run rather than once per group.
    reported: BTreeSet<String>,
    /// Whether resolving the groups turned up a configuration problem, which
    /// `--deny-config-warnings` fails the run on.
    config_warning: bool,
    failed_configs: Vec<(PathBuf, String)>,
    load_warnings: Vec<String>,
}

impl Grouping {
    fn finish(self) -> ResolvedGroups {
        ResolvedGroups {
            groups: self.groups,
            config_warning: self.config_warning,
            failed_configs: self.failed_configs,
            load_warnings: self.load_warnings,
        }
    }

    /// Build the config groups for a set of files that share one rumdl config.
    ///
    /// That is a single group unless the config opts into `.editorconfig`
    /// reading, in which case the files are sub-grouped by the properties
    /// resolved for each: section globs and nested `.editorconfig` files can
    /// give two files in the same directory different settings, so the grouping
    /// has to be per file even though the rules are instantiated per group.
    fn push_groups(
        &mut self,
        base: &rumdl_config::SourcedConfig<rumdl_config::ConfigValidated>,
        base_config: rumdl_config::Config,
        files: Vec<String>,
        args: &crate::CheckArgs,
        cache: &Option<Arc<LintCache>>,
    ) {
        let files: Vec<String> = files
            .into_iter()
            .filter(|file| args.no_exclude || !base_config.is_cli2_ignored(Path::new(file)))
            .collect();
        if files.is_empty() {
            return;
        }

        if !base_config.global.editorconfig {
            self.groups.push(build_group(base_config, files, args, cache));
            return;
        }

        // Keyed by the resolved settings so files resolving identically share one
        // config, and by a `BTreeMap` so the group order is the same on every run.
        let mut by_settings: BTreeMap<(EditorConfigSettings, Option<String>), SettingsGroup> = BTreeMap::new();

        for file in files {
            let resolution = editorconfig::resolve(Path::new(&file));
            let group = by_settings.entry((resolution.settings, resolution.origin)).or_default();
            // A source-code file never reaches a rule: it is skipped or refused,
            // so what `.editorconfig` says about it is not a configuration problem.
            if is_lintable_target(&file) {
                group
                    .warnings
                    .extend(resolution.warnings.into_iter().map(|warning| (file.clone(), warning)));
            }
            group.files.push(file);
        }

        for ((settings, origin), mut group) in by_settings {
            let mut config = config_with_editorconfig(base, &base_config, &settings, origin.as_deref(), args);
            // A project can have MkDocs files and others, so an indent that suits one
            // file of the group can be a problem for the next.
            let [other, mkdocs] = [false, true].map(|mkdocs| indent_problems(&base_config, &config, mkdocs));
            if !(other.is_empty() && mkdocs.is_empty()) {
                for file in group.files.iter().filter(|file| is_lintable_target(file)) {
                    let problems = if other != mkdocs && is_mkdocs(&mut config, Path::new(file)) {
                        &mkdocs
                    } else {
                        &other
                    };
                    group
                        .warnings
                        .extend(problems.iter().map(|problem| (file.clone(), problem.clone())));
                }
            }
            let built = build_group(config, group.files, args, cache);
            self.config_warning |= report_editorconfig_warnings(
                &group.warnings,
                &built.rule_sets.configuration_relevant_rule_names(&built.config),
                &built.config,
                &mut self.reported,
                args,
            );
            self.groups.push(built);
        }
    }
}

/// The files that resolved to one set of `.editorconfig` settings, along with the
/// warnings those resolutions raised.
///
/// Each warning keeps the file it came from: whether it is worth reporting
/// depends on the rules that run for that one file, and `per-file-ignores` can
/// make those differ from the ones its group-mates run.
#[derive(Default)]
struct SettingsGroup {
    files: Vec<String>,
    warnings: Vec<(String, EditorConfigWarning)>,
}

/// Layer a file's resolved `.editorconfig` settings onto the config it would
/// otherwise use.
fn config_with_editorconfig(
    base: &rumdl_config::SourcedConfig<rumdl_config::ConfigValidated>,
    base_config: &rumdl_config::Config,
    settings: &EditorConfigSettings,
    origin: Option<&str>,
    args: &crate::CheckArgs,
) -> rumdl_config::Config {
    if settings.is_empty() {
        return base_config.clone();
    }

    let mut sourced = base.clone();
    editorconfig::apply(&mut sourced, settings, origin);
    let mut config: rumdl_config::Config = sourced.into();
    crate::apply_runtime_cli_overrides(&mut config, args);
    config.share_site_detection(base_config);
    config
}

/// Whether the rule a warning names runs for the file that raised it: enabled by
/// that file's config, and left on for its path by `per-file-ignores`.
///
/// This is the decision `filter_rules_for_file` makes before linting, asked
/// without cloning a rule set that is only being consulted. `given` is how the
/// command line names the file; patterns are matched against its resolved path.
fn rule_runs_for(rule: &str, relevant_rules: &HashSet<String>, config: &rumdl_config::Config, given: &Path) -> bool {
    relevant_rules.contains(rule)
        && !config
            .get_ignored_rules_for_file(&resolve_for_matching(given))
            .contains(rule)
}

/// Whether the file that the command line names as `given` is linted as MkDocs, in a
/// project that mentions it. Linting looks a file up by its resolved path and counts
/// the name it was given too, so `config` is told both.
fn is_mkdocs(config: &mut rumdl_config::Config, given: &Path) -> bool {
    if !editorconfig::mentions_mkdocs(config) {
        return false;
    }
    let path = resolve_for_matching(given);
    config.name_file(&path, given);
    editorconfig::is_mkdocs(config, &path)
}

/// Report the `--extend-enable` rules that no config of the run lets through, and
/// answer whether there were any.
///
/// Asked of the resolved configs rather than the root one, because a subdirectory
/// config can replace the `disable = ["ALL"]` that cancels the flag at the root.
pub fn report_cancelled_extend_enable<'a>(
    configs: impl IntoIterator<Item = &'a rumdl_config::Config>,
    args: &crate::CheckArgs,
) -> bool {
    let flags = crate::file_processor::RuleSelectionFlags::from(&args.shared);
    let configs = configs.into_iter().map(|config| &config.global);
    let Some(message) = crate::file_processor::cancelled_extend_enable(&flags, configs) else {
        return false;
    };
    if !args.silent {
        eprintln!("{} {message}", rumdl_lib::utils::warning_label("cli warning"));
    }
    true
}

/// Report the MkDocs/Zensical site configs that could not decide the flavor of
/// the files checked, and answer whether there were any.
///
/// A site config rumdl cannot read, or whose `docs_dir` it cannot accept, leaves
/// its pages linted as standard Markdown, which for a Python-Markdown site means
/// list fixes that change how pages render. That is a configuration problem the
/// user has to see: once per site config, counted under `--silent` too, so
/// `--deny-config-warnings` fails the run either way.
pub fn report_site_config_problems(groups: &[ConfigGroup], args: &crate::CheckArgs) -> bool {
    report_site_config_problems_for(
        groups
            .iter()
            .flat_map(|group| group.files.iter().map(|file| (&group.config, Path::new(file)))),
        args,
    )
}

/// `path` as output names files: relative to the working directory when inside it.
fn display_path(path: &Path) -> String {
    crate::file_processor::discovered_display_path(&path.to_string_lossy(), None)
}

/// [`report_site_config_problems`] over any set of files and their configs.
pub fn report_site_config_problems_for<'a>(
    files: impl IntoIterator<Item = (&'a rumdl_config::Config, &'a Path)>,
    args: &crate::CheckArgs,
) -> bool {
    let reported: BTreeSet<String> = files
        .into_iter()
        .filter(|(config, _)| config.detects_docs_projects())
        .filter_map(|(config, file)| config.resolve_flavor(file).site_problem)
        .map(|mut problem| {
            problem.config_file = display_path(&problem.config_file).into();
            problem.to_string()
        })
        .collect();
    if !args.silent {
        for message in &reported {
            eprintln!("{} {}", rumdl_lib::utils::warning_label("config warning"), message);
        }
    }
    !reported.is_empty()
}

/// Report the `.editorconfig` properties rumdl read but does not act on, and
/// answer whether any of them counts as a configuration problem.
///
/// A warning naming a rule is only true while that rule runs for the file that
/// raised it, so it is dropped otherwise. The rest count whether or not they are
/// printed, so `--silent` suppresses the output without changing what
/// `--deny-config-warnings` sees. `reported` carries the messages already
/// printed: one `.editorconfig` typically covers many files, and repeating a
/// message once per file would bury the lint output.
fn report_editorconfig_warnings(
    warnings: &[(String, EditorConfigWarning)],
    relevant_rules: &HashSet<String>,
    config: &rumdl_config::Config,
    reported: &mut BTreeSet<String>,
    args: &crate::CheckArgs,
) -> bool {
    let mut problem = false;
    for (file, warning) in warnings {
        if let Some(rule) = warning.rule
            && !rule_runs_for(rule, relevant_rules, config, Path::new(file))
        {
            continue;
        }
        problem = true;
        if !args.silent && reported.insert(warning.message.clone()) {
            eprintln!(
                "{} {}",
                rumdl_lib::utils::warning_label("config warning"),
                warning.message
            );
        }
    }
    problem
}

/// The configuration content piped in on stdin is linted with.
pub struct StdinConfig {
    pub config: rumdl_config::Config,
    pub rules: Vec<Box<dyn Rule>>,
    /// Set when an `.editorconfig` property was read but could not be applied.
    pub config_warning: bool,
}

/// Resolve the configuration for content piped in on stdin.
///
/// `--stdin-filename` names a file in the project, and the rest of the stdin
/// path already treats it as one for per-file ignores and flavor, so the
/// `.editorconfig` that applies to that file applies to this content too.
/// Without a filename there is no file to resolve properties for. Per-directory
/// rumdl configs are deliberately not discovered here: that is the caller's
/// decision, unchanged by this.
pub fn resolve_stdin_config(root: &RootConfig<'_>, args: &crate::CheckArgs) -> StdinConfig {
    let mut resolved = resolve_stdin_editorconfig(root, args);
    resolved.config_warning |= report_cancelled_extend_enable([&resolved.config], args);
    // Per-file settings look the piped text up by its resolved path. The name
    // it was given counts too: through a symlink it can lie in an MkDocs docs
    // directory the resolved path is outside of, which makes it a page there.
    // The site that would build it decides its flavor here as on disk, so a
    // site config that cannot decide it is reported here too.
    if let Some(name) = args.stdin_filename.as_deref() {
        let name = Path::new(name);
        let path = rumdl_lib::discovery::resolve_for_matching(name);
        resolved.config.name_file(&path, name);
        resolved.config_warning |= report_site_config_problems_for([(&resolved.config, path.as_path())], args);
    }
    resolved
}

fn resolve_stdin_editorconfig(root: &RootConfig<'_>, args: &crate::CheckArgs) -> StdinConfig {
    let file = args
        .stdin_filename
        .as_deref()
        .filter(|_| root.config.global.editorconfig);

    let Some(file) = file else {
        return StdinConfig {
            rules: crate::file_processor::get_enabled_rules_from_checkargs(args, root.config),
            config: root.config.clone(),
            config_warning: false,
        };
    };

    let resolution = editorconfig::resolve(Path::new(file));
    let mut config = config_with_editorconfig(
        root.sourced,
        root.config,
        &resolution.settings,
        resolution.origin.as_deref(),
        args,
    );
    let rules = crate::file_processor::get_enabled_rules_from_checkargs(args, &config);

    let mkdocs = is_mkdocs(&mut config, Path::new(file));
    let warnings: Vec<(String, EditorConfigWarning)> = resolution
        .warnings
        .into_iter()
        .chain(indent_problems(root.config, &config, mkdocs))
        .map(|warning| (file.to_string(), warning))
        .collect();
    let relevant_rules: HashSet<String> = rules.iter().map(|rule| rule.name().to_string()).collect();
    let config_warning = report_editorconfig_warnings(&warnings, &relevant_rules, &config, &mut BTreeSet::new(), args);

    StdinConfig {
        config,
        rules,
        config_warning,
    }
}

/// Instantiate the rules and cache hashes a config implies.
fn build_group(
    config: rumdl_config::Config,
    files: Vec<String>,
    args: &crate::CheckArgs,
    cache: &Option<Arc<LintCache>>,
) -> ConfigGroup {
    let rule_sets = crate::file_processor::get_rule_sets_from_checkargs(args, &config);
    let phases = rule_sets.auxiliary;
    let external_tools_blocked = !args.allow_external_tools
        && config
            .code_block_tools
            .requests_external_tools(phases.lint, phases.format);
    // Cache construction looks up configured executables to fingerprint them.
    let cache_hashes = cache
        .as_ref()
        .filter(|_| !external_tools_blocked)
        .map(|_| Arc::new(CacheHashes::new(&config, &rule_sets)));

    ConfigGroup {
        config,
        rule_sets,
        cache_hashes,
        external_tools_blocked,
        files,
    }
}

/// Discover the config file for a directory, using and populating the cache.
///
/// Also caches intermediate directories traversed during the upward walk
/// so that sibling files sharing a parent directory get cache hits.
fn discover_with_cache(
    dir: &Path,
    project_root: &Path,
    cache: &mut HashMap<PathBuf, Option<PathBuf>>,
) -> Option<PathBuf> {
    if let Some(cached) = cache.get(dir) {
        return cached.clone();
    }

    // Walk upward collecting directories we traverse, so we can cache them all
    let result = rumdl_config::SourcedConfig::discover_config_for_dir(dir, project_root);

    // Cache the result for this directory
    cache.insert(dir.to_path_buf(), result.clone());

    // Also cache intermediate directories between dir and the config location
    // (or project root if no config found). This prevents redundant walks.
    if let Some(ref config_path) = result {
        if let Some(config_dir) = config_path.parent() {
            let mut intermediate = dir.to_path_buf();
            while intermediate != config_dir && intermediate.starts_with(project_root) {
                cache.entry(intermediate.clone()).or_insert_with(|| result.clone());
                match intermediate.parent() {
                    Some(parent) => intermediate = parent.to_path_buf(),
                    None => break,
                }
            }
        }
    } else {
        // No config found - cache all directories up to project root
        let mut intermediate = dir.to_path_buf();
        while intermediate.starts_with(project_root) {
            cache.entry(intermediate.clone()).or_insert(None);
            if intermediate == project_root.to_path_buf() {
                break;
            }
            match intermediate.parent() {
                Some(parent) => intermediate = parent.to_path_buf(),
                None => break,
            }
        }
    }

    result
}

/// The canonical root of the git or jujutsu repository enclosing `start` (the
/// cwd when `None`): the nearest ancestor holding a `.git` or `.jj` entry.
pub fn enclosing_repository_root(start: Option<&std::path::Path>) -> Option<std::path::PathBuf> {
    let start = match start {
        Some(dir) => dir.to_path_buf(),
        None => std::env::current_dir().ok()?,
    };
    let start = std::fs::canonicalize(start).ok()?;
    start
        .ancestors()
        .find(|dir| dir.join(".git").exists() || dir.join(".jj").exists())
        .map(std::path::Path::to_path_buf)
}

/// Whether a file handed to resolution is one rumdl will lint rather than skip or
/// refuse as source code. A symlink is classified by its target, as discovery does.
fn is_lintable_target(file: &str) -> bool {
    let target = std::fs::canonicalize(file).unwrap_or_else(|_| PathBuf::from(file));
    rumdl_lib::discovery::classify_file(&target) != rumdl_lib::discovery::FileKind::SourceCode
}

#[cfg(test)]
mod tests {
    use super::config_scope_dir;
    use std::path::Path;

    #[test]
    fn config_scope_dir_uses_containing_dir_for_plain_configs() {
        for name in ["myproj/.rumdl.toml", "myproj/rumdl.toml", "myproj/pyproject.toml"] {
            assert_eq!(
                config_scope_dir(Path::new(name)),
                Some(Path::new("myproj")),
                "{name} should be scoped to its containing directory"
            );
        }
    }

    #[test]
    fn config_scope_dir_skips_dot_config_directory() {
        // `.config/rumdl.toml` governs the directory that holds `.config`, not
        // `.config` itself, so its per-file globs must resolve one level up.
        assert_eq!(
            config_scope_dir(Path::new("myproj/.config/rumdl.toml")),
            Some(Path::new("myproj"))
        );
    }
}
