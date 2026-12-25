//! Handler for the `check` command.

use colored::*;

use rumdl_lib::config as rumdl_config;
use rumdl_lib::exit_codes::exit;

use crate::cli_utils::{apply_cli_flavor, apply_cli_overrides, load_config_with_cli_error_handling_with_dir};
use crate::{CheckArgs, CodeBlockToolsMode, FailOn, FixMode};

/// Run the check/lint/fmt command.
pub fn run_check(args: &CheckArgs, global_config_path: Option<&str>, isolated: bool, inline_overrides: &[toml::Table]) {
    let quiet = args.quiet;
    let silent = args.silent;

    if args.preflight
        && (args.fix_mode == FixMode::Check
            || args.diff
            || args.check
            || args.stdin
            || args.stdin_batch
            || args.watch
            || args.paths.iter().any(|path| path == "-"))
    {
        if !silent {
            eprintln!(
                "Error: --preflight requires file-based fmt or check --fix; stdin, previews and watch are unsupported"
            );
        }
        exit::tool_error();
    }

    // `--list-rules` / `-l` was removed: rule listing lives in dedicated commands.
    // Rather than a bare "unexpected argument" error, point users (especially those
    // migrating from other linters who reach for `-l`) at the right commands, and
    // exit non-zero so a script relying on it fails loudly instead of silently
    // skipping the lint.
    if args.list_rules {
        eprintln!("{}: `--list-rules` has been removed", "Error".red().bold());
        eprintln!("  To list all rules:                   rumdl rule");
        eprintln!("  Rules active for your config:        rumdl check --verbose");
        eprintln!("  Inspect your effective config:       rumdl config");
        exit::tool_error();
    }

    // Validate mutually exclusive options
    if args.diff && args.fix {
        eprintln!("{}: --diff and --fix cannot be used together", "Error".red().bold());
        eprintln!("Use --diff to preview changes, or --fix to apply them");
        exit::tool_error();
    }

    if args.check && args.fix {
        eprintln!("{}: --check and --fix cannot be used together", "Error".red().bold());
        eprintln!("Use --check to verify formatting without changes, or --fix to apply them");
        exit::tool_error();
    }

    // clap's `requires` is skipped when the required flag conflicts with
    // another argument that was given (a path or `--watch`), so check it here,
    // before any mode is entered.
    if args.stdin_batch_targets.is_some() && !args.stdin_batch {
        if !silent {
            eprintln!("{}: --stdin-batch-targets requires --stdin-batch", "Error".red().bold());
        }
        exit::tool_error();
    }

    if args.code_block_tools_mode() != CodeBlockToolsMode::Configured && args.paths.len() == 1 && args.paths[0] == "-" {
        let flag = match args.code_block_tools_mode() {
            CodeBlockToolsMode::Disabled => "--no-code-block-tools",
            CodeBlockToolsMode::Only => "--only-code-block-tools",
            CodeBlockToolsMode::Configured => unreachable!(),
        };
        eprintln!("{}: {flag} is not supported with stdin", "Error".red().bold());
        exit::tool_error();
    }

    // Warn about deprecated --force-exclude flag
    if args.force_exclude {
        eprintln!(
            "{}: --force-exclude is deprecated and has no effect",
            "warning".yellow().bold()
        );
        eprintln!("Exclude patterns are now always respected by default (as of v0.0.156)");
        eprintln!("Use --no-exclude if you want to disable exclusions");
    }

    // Check for watch mode
    if args.watch {
        crate::watch::run_watch_mode(args, global_config_path, isolated, quiet, inline_overrides);
        return;
    }

    // 1. Determine the directory for config discovery.
    //
    // A single path discovers config next to that path (if it's a directory) or
    // next to its parent. This keeps file-scoped runs (and pre-commit passing one
    // relative file) finding the right nearest config.
    //
    // Multiple paths may span several config scopes (e.g. a repo-root config plus
    // nested `.rumdl.toml` files that `extend-disable` a rule). The *global*
    // config is the baseline for every file whose nearest config is the project
    // root, so it must reflect the shared scope of the files being checked, not
    // any single path's own directory. Anchoring at the first path's directory
    // would let that directory's nested config become the baseline for files in
    // sibling directories (silently suppressing a rule there); anchoring at the
    // current working directory would leak an unrelated cwd config onto files
    // elsewhere. So we anchor discovery at the nearest common ancestor of all
    // target paths and let discovery walk up from there to the project root.
    // Per-file grouping still layers each file's own nearest config on top.
    //
    // Zero paths (lint the cwd recursively) keeps the cwd-based discovery.
    //
    // Text piped in on stdin is linted as the file `--stdin-filename` names, so
    // it discovers config exactly as `rumdl check <that file>` would. The file
    // need not exist; without a filename, discovery starts at the cwd.
    let multi_path_root = if args.paths.len() > 1 {
        common_ancestor_dir(&args.paths)
    } else {
        None
    };

    let reads_stdin = args.stdin || (args.paths.len() == 1 && args.paths[0] == "-");
    let single_path = if reads_stdin {
        args.stdin_filename.as_deref()
    } else if args.paths.len() == 1 {
        Some(args.paths[0].as_str())
    } else {
        None
    };

    let discovery_dir = match single_path {
        Some(path) => {
            let path = std::path::Path::new(path);
            if path.is_dir() {
                Some(path)
            } else {
                path.parent().filter(|&parent| parent.is_dir())
            }
        }
        None => multi_path_root.as_deref(),
    };

    // 2. Load sourced config (for provenance and validation)
    let mut sourced = load_config_with_cli_error_handling_with_dir(global_config_path, isolated, discovery_dir);

    // 2b. Apply inline `--config 'RULE.key=value'` overrides at CLI precedence
    // (highest), so they win over both file-loaded values and any later CLI
    // arg overrides that touch top-level globals.
    crate::cli_config_override::apply_inline_overrides(&mut sourced, inline_overrides);

    // 2c. Surface config-discovery warnings (e.g. a `rumdl.toml` shadowed by a
    // sibling `.rumdl.toml`, or a value an inline `--config` override could not
    // apply). Resolution is unchanged; this only tells the user what was found
    // and what was skipped. Suppressed by --silent, like other config warnings.
    if !sourced.discovery_warnings.is_empty() && !args.silent {
        for warning in &sourced.discovery_warnings {
            eprintln!("{} {warning}", rumdl_lib::utils::warning_label("config warning"));
        }
    }

    // 3. Validate configuration
    apply_cli_flavor(&mut sourced, args);
    let registry = rumdl_config::default_registry();
    let validation_warnings = rumdl_config::validate_config_sourced(&sourced, registry);
    if !validation_warnings.is_empty() && !args.silent {
        for warn in &validation_warnings {
            eprintln!("{} {}", rumdl_lib::utils::warning_label("config warning"), warn.message);
        }
        // Do NOT exit; continue with valid config
    }

    // 3b. Validate CLI rule names
    let cli_warnings = rumdl_config::validate_cli_rule_names(
        args.enable.as_deref(),
        args.disable.as_deref(),
        args.extend_enable.as_deref(),
        args.extend_disable.as_deref(),
        args.fixable.as_deref(),
        args.unfixable.as_deref(),
    );
    if !cli_warnings.is_empty() && !args.silent {
        for warn in &cli_warnings {
            eprintln!("{} {}", rumdl_lib::utils::warning_label("cli warning"), warn.message);
        }
    }

    let flag_conflicts = crate::file_processor::enable_disable_flag_conflicts(
        &crate::file_processor::RuleSelectionFlags::from(&args.shared),
    );
    if !args.silent {
        for message in &flag_conflicts {
            eprintln!("{} {message}", rumdl_lib::utils::warning_label("cli warning"));
        }
    }

    // Whether any configuration problem outside per-file inline comments was
    // seen (a shadowed config, an unknown rule/option in a config file, or an
    // unknown or contradictory rule in a CLI flag). Combined with the inline-comment class from
    // the run below to decide the --deny-config-warnings exit. Computed before
    // `sourced` is consumed, since `discovery_warnings` lives on it.
    let mut external_config_warning = !sourced.discovery_warnings.is_empty()
        || !validation_warnings.is_empty()
        || !cli_warnings.is_empty()
        || !flag_conflicts.is_empty();

    // 3c. Apply CLI argument overrides (e.g., --flavor)
    apply_cli_overrides(&mut sourced, args);

    // 4. Extract cache_dir and project_root before converting sourced
    let cache_dir_from_config = sourced.global.cache_dir.clone();

    let project_root = sourced.project_root.clone();

    // Grouping root: the upper bound for per-directory config grouping. It is the
    // discovered `project_root` when there is one; otherwise, for a multi-path run,
    // it falls back to the common-ancestor anchor, and failing that to the
    // repository enclosing the discovery start, so standalone subdirectory
    // configs are still grouped when the project root has no config of its own.
    // Unlike `project_root` it does not base the cache
    // dir, per-file globs or displayed paths, so those stay cwd-relative when no
    // project config was found. `discover_config_for_dir` keeps the home boundary,
    // so a grouping root above home never promotes `~/.rumdl.toml`. Isolated and
    // explicit-config runs are unaffected: `resolve_config_groups` fast-paths on
    // those regardless of the grouping root.
    let grouping_root = grouping_root(project_root.clone(), multi_path_root.clone(), discovery_dir);

    // 5. Convert to Config for the rest of the linter
    // Validation warnings are already printed above, so we use into_validated_unchecked
    // The sourced form is kept alongside it: `.editorconfig` layers into that one,
    // where a setting's provenance still says whether a rumdl config set it.
    let mut sourced = sourced.into_validated_unchecked();
    // Keep the already-reported warnings for nested-config deduplication.
    sourced.validation_warnings = validation_warnings;
    let mut config: rumdl_config::Config = sourced.clone().into();
    crate::apply_runtime_cli_overrides(&mut config, args);

    // 6. Initialize cache if enabled
    // CLI --no-cache flag takes precedence over config
    let cache_enabled = !args.no_cache && config.global.cache;

    let cache_dir = cache_enabled
        .then(|| {
            crate::cache::resolve_cache_dir(
                args.cache_dir.as_deref(),
                cache_dir_from_config.as_ref(),
                project_root.as_deref(),
                global_config_path.is_some(),
            )
        })
        .and_then(|resolved| {
            resolved
                .inspect_err(|refusal| {
                    external_config_warning = true;
                    if !args.silent {
                        eprintln!("{} {refusal}", rumdl_lib::utils::warning_label("config warning"));
                    }
                })
                .ok()
        })
        .filter(|cache_dir| {
            // Without a usable cache directory the run continues uncached.
            let initialized = crate::cache::LintCache::new(cache_dir.clone(), true).init();
            if let Err(e) = &initialized
                && !silent
            {
                eprintln!("Warning: Failed to initialize cache: {e}");
            }
            initialized.is_ok()
        });

    // Wrap in Arc for thread-safe sharing across parallel workers.
    let cache = cache_dir
        .as_ref()
        .map(|cache_dir| std::sync::Arc::new(crate::cache::LintCache::new(cache_dir.clone(), true)));

    // The workspace index shares the cache directory.
    let workspace_cache_dir = cache_dir.as_deref();

    let ctx = crate::check_runner::CheckRunContext {
        args,
        config: &config,
        sourced: &sourced,
        quiet,
        cache,
        workspace_cache_dir,
        project_root: project_root.as_deref(),
        grouping_root: grouping_root.as_deref(),
        inline_overrides,
        explicit_config: global_config_path.is_some(),
        isolated,
        external_config_warning,
    };

    let outcome = crate::check_runner::perform_check_run(&ctx);

    // A file that could not be read is a tool error (exit code 2). It takes
    // precedence over lint findings: the run was incomplete, so reporting it as
    // "clean" or "violations found" would be misleading in CI.
    if outcome.had_tool_error {
        exit::tool_error();
    }

    // A configuration problem is a tooling error (exit code 2), reported after
    // the best-effort lint pass so every warning is still printed. It takes
    // precedence over Markdown violations (exit code 1), and stays orthogonal
    // to --fail-on (which governs violation severity). Covers the three classes
    // visible here plus the inline-comment class bubbled up from the run.
    if args.deny_config_warnings && (external_config_warning || outcome.config_warning) {
        exit::tool_error();
    }

    // In --check mode (for fmt), exit with code 1 if any formatting changes would be made
    if args.check && outcome.files_changed > 0 {
        exit::violations_found();
    }

    // Determine if we should fail based on --fail-on setting
    let should_fail = match args.fail_on_mode {
        FailOn::Never => false,
        FailOn::Error => outcome.has_errors,
        FailOn::Warning => outcome.has_warnings,
        FailOn::Any => outcome.has_issues,
    };

    if should_fail && args.fix_mode != FixMode::Format {
        exit::violations_found();
    }
}

/// The upper bound for per-directory config grouping: the discovered project
/// root, else the multi-path anchor, else the repository enclosing the
/// discovery start.
pub(crate) fn grouping_root(
    project_root: Option<std::path::PathBuf>,
    multi_path_root: Option<std::path::PathBuf>,
    discovery_dir: Option<&std::path::Path>,
) -> Option<std::path::PathBuf> {
    project_root
        .or(multi_path_root)
        .or_else(|| crate::resolution::enclosing_repository_root(discovery_dir))
}

/// The nearest common-ancestor directory of every target path, resolved against
/// the current working directory.
///
/// Used to anchor multi-path config discovery so the global baseline reflects the
/// shared scope of the targets rather than any single path's (possibly
/// nested-config) directory. Each path is reduced to its containing directory (the
/// path itself when it is a directory, otherwise its parent); the result is the
/// longest shared component prefix of those directories. Returns `None` when the
/// paths share no common ancestor (e.g. different Windows drives) or the working
/// directory cannot be resolved for a relative path, in which case the caller
/// falls back to cwd-based discovery.
pub(crate) fn common_ancestor_dir(paths: &[String]) -> Option<std::path::PathBuf> {
    use std::ffi::OsString;
    use std::path::{Path, PathBuf};

    let cwd = std::env::current_dir().ok();

    let to_dir = |p: &str| -> Option<PathBuf> {
        let path = Path::new(p);
        let abs = if path.is_absolute() {
            path.to_path_buf()
        } else {
            cwd.as_ref()?.join(path)
        };
        let dir = if abs.is_dir() {
            abs
        } else {
            abs.parent().map(Path::to_path_buf).unwrap_or(abs)
        };
        // Canonicalize so `..`/`.` components are resolved before the prefix is
        // computed; a literal `../sibling` would otherwise share the first path's
        // directory as a false common prefix. Falls back to the raw directory when
        // the path does not exist (it will be reported later as a missing file).
        Some(std::fs::canonicalize(&dir).unwrap_or(dir))
    };

    let components = |dir: &Path| -> Vec<OsString> { dir.components().map(|c| c.as_os_str().to_owned()).collect() };

    let mut dirs = paths.iter().filter_map(|p| to_dir(p));
    let mut common = components(&dirs.next()?);
    for dir in dirs {
        let comps = components(&dir);
        let shared = common.iter().zip(&comps).take_while(|(a, b)| a == b).count();
        common.truncate(shared);
        if common.is_empty() {
            return None;
        }
    }

    let mut result = PathBuf::new();
    for component in common {
        result.push(component);
    }
    Some(result)
}
