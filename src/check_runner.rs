//! Core check/fix execution logic.
//!
//! This module contains the main check run logic shared by both
//! the `check` command and watch mode.

use crate::formatter;
use colored::*;
use rayon::prelude::*;
use rumdl_lib::config as rumdl_config;
use rumdl_lib::output::OutputFormat;
use rumdl_lib::rule::CrossFileScope;
use rumdl_lib::workspace_index::WorkspaceIndex;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

/// Context for a single check run, grouping parameters to avoid too many function arguments.
pub struct CheckRunContext<'a> {
    pub args: &'a crate::CheckArgs,
    pub watch_tools: Option<&'a crate::watch::ToolApprovals>,
    pub config: &'a rumdl_config::Config,
    /// The same configuration with provenance intact. `.editorconfig` layers
    /// into it, which is what lets it fill in a setting no rumdl config mentions
    /// while losing to any that one does.
    pub sourced: &'a rumdl_config::SourcedConfig<rumdl_config::ConfigValidated>,
    pub quiet: bool,
    pub cache: Option<Arc<crate::cache::LintCache>>,
    pub workspace_cache_dir: Option<&'a Path>,
    pub project_root: Option<&'a Path>,
    /// Upper bound for per-directory config grouping. Equals `project_root` for
    /// single/zero-path runs; for multi-path runs with no discovered project
    /// config it is the common-ancestor anchor, so standalone subdirectory configs
    /// are still grouped while `project_root` stays unset (keeping the cache dir,
    /// per-file globs and displayed paths cwd-relative).
    pub grouping_root: Option<&'a Path>,
    /// Inline `--config 'RULE.key=value'` overrides, re-applied to each discovered
    /// subdirectory config so CLI precedence holds across all config groups.
    pub inline_overrides: &'a [toml::Table],
    pub explicit_config: bool,
    pub isolated: bool,
    /// Whether a config-file, CLI-flag, or discovery config warning was already
    /// seen before the run (the classes visible in `run_check`). The stdin
    /// processor combines it with its own inline-comment detection to honor
    /// --deny-config-warnings, since stdin owns its own exit path.
    pub external_config_warning: bool,
}

/// Result of a single check run.
pub struct CheckRunOutcome {
    /// Any violations (info, warning, or error severity).
    pub has_issues: bool,
    /// Any Warning- or Error-severity violations.
    pub has_warnings: bool,
    /// Any Error-severity violations.
    pub has_errors: bool,
    /// How many files the fix pass rewrote, or in diff/`--check` mode would have.
    pub files_changed: usize,
    /// A file could not be read (missing/unreadable/invalid UTF-8); a tool error
    /// that must exit with code 2, not a lint result.
    pub had_tool_error: bool,
    /// An inline disable comment referenced an unknown rule name in at least one
    /// processed file. Feeds the --deny-config-warnings exit decision.
    pub config_warning: bool,
    /// Whether any config this run resolved reads `.editorconfig` files. The
    /// opt-in can come from a subdirectory config, which only per-file
    /// resolution knows about, so watch mode learns it from the run it just did.
    pub reads_editorconfig: bool,
    /// The MkDocs/Zensical config files the run read to decide flavors,
    /// `INHERIT` parents included, canonical. Watch mode reloads when one changes.
    pub site_config_sources: std::collections::BTreeSet<PathBuf>,
}

impl CheckRunOutcome {
    /// A run that produced no findings and no tool error.
    pub(crate) fn empty() -> Self {
        Self {
            has_issues: false,
            has_warnings: false,
            has_errors: false,
            files_changed: 0,
            had_tool_error: false,
            config_warning: false,
            reads_editorconfig: false,
            site_config_sources: std::collections::BTreeSet::new(),
        }
    }

    /// A run aborted by a tool error (exit code 2).
    pub(crate) fn tool_error() -> Self {
        Self {
            had_tool_error: true,
            ..Self::empty()
        }
    }
}

/// Report that `path` is source code rumdl will not read. Linting it as
/// Markdown reports on the program, and fixing it rewrites the program, so a
/// run that names one is a tool error rather than a run over noise.
pub(crate) fn report_source_code_refused(args: &crate::CheckArgs, path: &str) {
    if !args.silent {
        eprintln!(
            "{}: {path} is source code, not Markdown; rumdl lints Markdown files and the doc comments of Rust (.rs) files",
            "Error".red().bold()
        );
    }
}

/// Most skipped names a warning spells out before it counts the rest.
const SKIPPED_NAMES_SHOWN: usize = 10;

/// Report the source-code files an `include` wildcard matched and rumdl passed
/// over, as one line so a wildcard sweep over a large tree stays readable.
///
/// A diagnostic about the run rather than a finding, so it survives --quiet and
/// only --silent suppresses it, like the other discovery warnings. With
/// --stderr it goes to stdout, as [`report_empty_run`] does.
pub(crate) fn report_source_code_skipped(args: &crate::CheckArgs, skipped: &[String]) {
    if args.silent || skipped.is_empty() {
        return;
    }
    let shown = skipped
        .iter()
        .take(SKIPPED_NAMES_SHOWN)
        .map(String::as_str)
        .collect::<Vec<_>>()
        .join(", ");
    let more = skipped.len().saturating_sub(SKIPPED_NAMES_SHOWN);
    let tail = if more > 0 {
        format!(", and {more} more")
    } else {
        String::new()
    };
    let count = skipped.len();
    let noun = if count == 1 { "file" } else { "files" };
    let message = format!(
        "{}: skipped {count} {noun} matched by an include wildcard that {verb} not Markdown: {shown}{tail}",
        "Warning".yellow().bold(),
        verb = if count == 1 { "is" } else { "are" },
    );

    // --stderr gives the report stream to the selected output, so the notice
    // moves to the other one rather than landing in front of a JSON document.
    if args.stderr {
        println!("{message}");
    } else {
        eprintln!("{message}");
    }
}

/// Report a run that checked nothing, and return its outcome.
///
/// A run that checked nothing must not read as a clean one. This is a
/// diagnostic about the run rather than a summary of findings, so it survives
/// --quiet and only --silent suppresses it.
///
/// It goes to whichever stream the selected output is not using. Sharing one
/// would put a human sentence in front of a machine-readable document and leave
/// an empty run unparseable, which is the failure this notice exists to prevent,
/// so --stderr moves the notice rather than stacking it on top of the output.
///
/// `stdout_holds_document` is set when stdout carries a document being passed
/// through (fix and format modes over stdin). The report then has stderr to
/// itself, and the notice is left out when the selected output is
/// machine-readable, since there is no second stream to move it to.
pub(crate) fn report_empty_run(
    args: &crate::CheckArgs,
    output_format: rumdl_lib::output::OutputFormat,
    reason: &crate::file_processor::EmptyDiscovery,
    stdout_holds_document: bool,
) -> CheckRunOutcome {
    if !args.silent {
        if stdout_holds_document {
            if !output_format.is_machine_readable() {
                eprintln!("{reason}");
            }
        } else if args.stderr {
            println!("{reason}");
        } else {
            eprintln!("{reason}");
        }
    }
    // A machine-readable consumer still gets a valid, empty document. Left bare,
    // the stream carries either nothing or a human sentence, and both make an
    // empty run unparseable rather than simply empty. No file was processed, so
    // the reported duration is zero.
    if let Some(output) = output_format.format_batch(&[], &[], 0) {
        let output_writer = rumdl_lib::output::OutputWriter::new(args.stderr || stdout_holds_document, args.silent);
        output_writer.writeln(&output).unwrap_or_else(|e| {
            eprintln!("Error writing output: {e}");
        });
    }
    CheckRunOutcome {
        // Files that exist but are all filtered away is a configuration problem,
        // so --deny-config-warnings can fail the run. A directory that simply
        // holds no markdown is not.
        config_warning: reason.is_misconfiguration(),
        ..CheckRunOutcome::empty()
    }
}

const NO_TOOLS_MESSAGE: &str = "No tools executed and no valid cached tool results were used";

fn report_no_tools_error(args: &crate::CheckArgs) {
    if !args.silent {
        if args.stderr {
            println!("error: code-block-tools: {NO_TOOLS_MESSAGE}");
        } else {
            eprintln!("error: code-block-tools: {NO_TOOLS_MESSAGE}");
        }
    }
}

/// An empty selection must still honor the invocation's tool execution policy.
fn report_empty_selection(
    args: &crate::CheckArgs,
    output_format: rumdl_lib::output::OutputFormat,
    config: &rumdl_config::Config,
    reason: &crate::file_processor::EmptyDiscovery,
) -> CheckRunOutcome {
    use rumdl_lib::code_block_tools::OnMissing;
    use rumdl_lib::output::OutputWriter;
    if config.code_block_tools.enabled {
        match config.code_block_tools.on_no_tools_run {
            OnMissing::Fail | OnMissing::FailFast => {
                report_no_tools_error(args);
                if let Some(output) = output_format.format_batch_with_invocation(&[], &[], 0, Some(NO_TOOLS_MESSAGE)) {
                    OutputWriter::new(args.stderr, args.silent)
                        .writeln(&output)
                        .unwrap_or_else(|e| eprintln!("Error writing output: {e}"));
                }
                return CheckRunOutcome::tool_error();
            }
            OnMissing::Warn => {
                let mut outcome = report_empty_run(args, output_format, reason, false);
                outcome.config_warning = true;
                if !args.silent {
                    let message = "code-block-tools: no tools executed and no valid cached tool results were used";
                    if args.stderr {
                        println!("{} {message}", rumdl_lib::utils::warning_label("config warning"));
                    } else {
                        eprintln!("{} {message}", rumdl_lib::utils::warning_label("config warning"));
                    }
                }
                return outcome;
            }
            OnMissing::Ignore => {}
        }
    }
    report_empty_run(args, output_format, reason, false)
}

/// Perform a single check run.
pub fn perform_check_run(ctx: &CheckRunContext<'_>) -> CheckRunOutcome {
    let CheckRunContext {
        args,
        watch_tools,
        config,
        sourced,
        quiet,
        ref cache,
        workspace_cache_dir,
        project_root,
        grouping_root,
        inline_overrides,
        explicit_config,
        isolated,
        external_config_warning,
    } = *ctx;
    use rumdl_lib::output::OutputWriter;
    use rumdl_lib::rule::Severity;

    // Create output writer for linting results
    let output_writer = OutputWriter::new(args.stderr, args.silent);

    let output_format = match crate::cli_utils::resolve_output_format(args, config) {
        Ok(fmt) => fmt,
        Err(e) => {
            eprintln!("{}: {}", "Error".red().bold(), e);
            // An invalid --output-format is a tool error (exit code 2).
            return CheckRunOutcome::tool_error();
        }
    };

    if args.stdin_batch {
        return crate::stdin_batch_processor::process_stdin_batch(ctx, output_format);
    }

    // Handle stdin input - either explicit --stdin flag or "-" as file argument
    if args.stdin || (args.paths.len() == 1 && args.paths[0] == "-") {
        // `--stdin-filename` says which file the piped text is, and a file the
        // exclude patterns remove is one this run does not lint, exactly as
        // `rumdl check <file>` skips it.
        if let Some(name) = args.stdin_filename.as_deref() {
            let exclude_matchers = crate::file_processor::run_exclude_matchers(args, config);
            if let Some(pattern) =
                crate::file_processor::named_file_exclude_pattern(&exclude_matchers, project_root, Path::new(name))
            {
                return crate::stdin_processor::process_excluded_stdin(args, output_format, name, pattern);
            }
        }
        let stdin = crate::resolution::resolve_stdin_config(&crate::resolution::RootConfig { config, sourced }, args);
        if !args.no_exclude
            && let Some(name) = args.stdin_filename.as_deref()
            && stdin.config.is_cli2_ignored(Path::new(name))
        {
            return crate::stdin_processor::process_excluded_stdin(
                args,
                output_format,
                name,
                "markdownlint-cli2 ignores",
            );
        }
        if let Some(name) = args.stdin_filename.as_deref()
            && rumdl_lib::discovery::classify_file(Path::new(name)) == rumdl_lib::discovery::FileKind::SourceCode
        {
            return crate::stdin_processor::process_source_code_stdin(args, name);
        }
        crate::stdin_processor::process_stdin(
            &stdin.rules,
            args,
            &stdin.config,
            external_config_warning || stdin.config_warning,
            // Resolving this document's cross-file references reads files from the
            // project, and each of them is governed by whatever config a scan would
            // have resolved for it, so the stdin path is handed the same roots and
            // overrides a run over paths resolves its groups with.
            &crate::stdin_processor::StdinWorkspace {
                root: crate::resolution::RootConfig { config, sourced },
                roots: crate::resolution::ResolutionRoots {
                    grouping_root,
                    project_root,
                },
                inline_overrides,
                bypass_discovery: explicit_config || isolated,
            },
        );
        // stdin owns its own exit (including the --deny-config-warnings decision,
        // wired in the stdin processor), so nothing to report here.
        return CheckRunOutcome::empty();
    }

    // Loading the workspace index cache depends on nothing discovery decides,
    // so it runs beside the walk. Only a run with cross-file rules uses it.
    let index_load = workspace_cache_dir.map(|cache_dir| {
        let cache_dir = cache_dir.to_path_buf();
        std::thread::spawn(move || {
            rumdl_lib::time_function!(
                "workspace: load index cache",
                WorkspaceIndex::load_from_cache(&cache_dir)
            )
        })
    });

    // Find all markdown files to check
    let discovered = match rumdl_lib::time_function!(
        "check: discover markdown files",
        crate::file_processor::find_markdown_files(&args.paths, args, config, project_root)
    ) {
        Ok(discovered) => discovered,
        Err(e) => {
            if !args.silent {
                eprintln!("{}: Failed to find markdown files: {}", "Error".red().bold(), e);
            }
            // A target path that does not exist (or is otherwise unreadable) is a
            // tool error (exit code 2), not a lint finding: flag had_tool_error
            // rather than reporting phantom violations.
            return CheckRunOutcome::tool_error();
        }
    };
    // CLI2 selection applies before source-code refusal, like native excludes.
    #[cfg(unix)]
    let canonical_walk_root = discovered.canonical_walk_root;
    // Skipped wildcard matches take part in selection like any other file, so a
    // CLI2 or per-directory ignore silences the warning for the files it covers.
    // They are told apart again by the name they were supplied under, since two
    // spellings of one file (a symlink and its target) can be ignored separately.
    let skipped_names: std::collections::HashSet<String> = discovered.skipped.iter().cloned().collect();
    let refused_names: std::collections::HashSet<String> = discovered.refused.iter().cloned().collect();
    let mut file_paths = discovered.files;
    file_paths.extend(discovered.refused);
    let selected_file_count = file_paths.len();
    if file_paths.is_empty() && discovered.skipped.is_empty() {
        let reason = discovered
            .empty_reason
            .unwrap_or(crate::file_processor::EmptyDiscovery::NoMarkdownFiles);
        return report_empty_selection(args, output_format, config, &reason);
    }
    file_paths.extend(discovered.skipped);

    // Resolve files into config groups (per-directory config discovery)
    let resolved = rumdl_lib::time_function!(
        "check: resolve config groups",
        crate::resolution::resolve_config_groups(
            &file_paths,
            &crate::resolution::RootConfig { config, sourced },
            args,
            &crate::resolution::ResolutionRoots {
                grouping_root,
                project_root,
            },
            inline_overrides,
            cache,
            explicit_config || isolated,
        )
    );
    let crate::resolution::ResolvedGroups {
        groups: mut config_groups,
        config_warning: resolution_config_warning,
        failed_configs: _,
        load_warnings: _,
    } = resolved;

    // Configuration and CLI2 ignore globs refer to the supplied pathname,
    // which may be a symlink. Canonicalize only the selected files, preserving
    // one processing pass per physical file across all configuration groups.
    let mut selected = std::collections::HashSet::new();
    let mut canonical_sources = std::collections::HashSet::new();
    let mut skipped = std::collections::BTreeSet::new();
    // Every path a file was given as counts for its site detection, also one
    // given in a group that does not process it.
    let mut given_as: HashMap<PathBuf, Vec<PathBuf>> = HashMap::new();
    let mut processed_by: Vec<(usize, PathBuf)> = Vec::new();
    for (group_index, group) in config_groups.iter_mut().enumerate() {
        group.files = group
            .files
            .iter()
            .filter_map(|file| {
                if skipped_names.contains(file) && !refused_names.contains(file) {
                    skipped.insert(file.clone());
                    return None;
                }
                #[cfg(unix)]
                let canonical = canonical_walk_root
                    .as_ref()
                    .and_then(|root| root.resolve(file))
                    .map_or_else(|| std::fs::canonicalize(file), Ok);
                #[cfg(not(unix))]
                let canonical = std::fs::canonicalize(file);
                let path = match canonical {
                    Ok(path) => {
                        canonical_sources.insert(path.clone());
                        given_as.entry(path.clone()).or_default().push(PathBuf::from(file));
                        path
                    }
                    Err(_) => Path::new(file).to_path_buf(),
                };
                let name = path.to_string_lossy().into_owned();
                if !selected.insert(name.clone()) {
                    return None;
                }
                processed_by.push((group_index, path));
                Some(name)
            })
            .collect();
    }
    for (group_index, path) in processed_by {
        for given in given_as.get(&path).into_iter().flatten() {
            config_groups[group_index].config.name_file(&path, given);
        }
    }
    config_groups.retain(|group| !group.files.is_empty());
    report_source_code_skipped(args, &skipped.into_iter().collect::<Vec<_>>());
    let canonical_sources = rumdl_lib::source_paths::CanonicalSourcePaths::new(canonical_sources);
    let _source_scope = canonical_sources.enter();

    // CLI2 selection belongs to the resolved configuration. Filter before
    // preflight reads the batch, so an ignored file cannot block formatting.
    let file_paths: Vec<String> = config_groups
        .iter()
        .flat_map(|group| group.files.iter().cloned())
        .collect();
    let refused: Vec<_> = file_paths
        .iter()
        .filter(|file| {
            rumdl_lib::discovery::classify_file(Path::new(file)) == rumdl_lib::discovery::FileKind::SourceCode
        })
        .collect();
    if !refused.is_empty() {
        for file in refused {
            report_source_code_refused(args, file);
        }
        return CheckRunOutcome::tool_error();
    }
    if file_paths.is_empty() {
        // Nothing but skipped source files was selected: that is a directory
        // with no Markdown in it, not files lost to ignores.
        let reason = if selected_file_count == 0 {
            discovered
                .empty_reason
                .unwrap_or(crate::file_processor::EmptyDiscovery::NoMarkdownFiles)
        } else {
            crate::file_processor::EmptyDiscovery::all_named_files_excluded(selected_file_count)
        };
        return report_empty_selection(args, output_format, config, &reason);
    }

    // Decide for the entire selected batch before processing or writing any file.
    if config_groups.iter().any(|group| {
        group.external_tools_blocked
            && group
                .files
                .iter()
                .any(|file| !rumdl_lib::doc_comment_lint::is_rust_source(Path::new(file)))
    }) {
        if !args.silent {
            eprintln!(
                "Error: External code-block tools require permission. Use --no-code-block-tools to skip them, or --allow-code-block-tools only if you trust all projects and commands in this run."
            );
        }
        return CheckRunOutcome::tool_error();
    }

    if let Some(approved) = watch_tools
        && !approved.accepts(&config_groups)
    {
        if !args.silent {
            eprintln!(
                "Error: The watched files or their code-block tool settings changed. Review them and restart with --allow-code-block-tools to approve the changes."
            );
        }
        return CheckRunOutcome::tool_error();
    }

    // Read and decode the entire selected batch before running any formatter.
    let preflight = if args.preflight {
        match crate::file_processor::PreflightPlan::read(&file_paths) {
            Ok(plan) => Some(plan),
            Err(failure) => {
                let path = failure.path.to_string_lossy().into_owned();
                let warning = failure.warning();
                let warnings = vec![(path.clone(), vec![warning.clone()])];
                let output = output_format
                    .format_batch(&warnings, std::slice::from_ref(&path), 0)
                    .unwrap_or_else(|| output_format.create_formatter().format_warnings(&[warning], &path));
                output_writer
                    .writeln(&output)
                    .unwrap_or_else(|e| eprintln!("Error writing output: {e}"));
                report_preflight_notice(args, "Preflight failed; no files were written by rumdl.");
                return CheckRunOutcome::tool_error();
            }
        }
    } else {
        None
    };

    // One invocation context across configuration groups, files, and phases.
    use rumdl_lib::code_block_tools::run_state::RunState;
    let tool_run_state = Arc::new(if args.allow_external_tools {
        RunState::with_external_tools()
    } else {
        RunState::default()
    });
    for group in &mut config_groups {
        group.config.code_block_tools.run_state = Some(Arc::clone(&tool_run_state));
    }

    let resolution_config_warning = resolution_config_warning
        | crate::resolution::report_only_mode_without_tools(&config_groups, args)
        | crate::resolution::report_missing_tool_binaries(&config_groups, args)
        | crate::resolution::report_cancelled_extend_enable(config_groups.iter().map(|group| &group.config), args)
        | crate::resolution::report_site_config_problems(&config_groups, args);

    // A subdirectory config can opt in on its own, so the answer is only known
    // once every file has been resolved.
    let reads_editorconfig = config_groups.iter().any(|group| group.config.global.editorconfig);

    // Build file → group index mapping for cross-file analysis (Phase 2)
    let file_group_map: HashMap<PathBuf, usize> = rumdl_lib::time_function!(
        "check: build file group map",
        config_groups
            .iter()
            .enumerate()
            .flat_map(|(gi, g)| { g.files.iter().map(move |f| (PathBuf::from(f), gi)) })
            .collect()
    );

    // Only the CLI's built-in rule registry reaches this request. A silent
    // formatter consumes rewritten bytes and tool/configuration status, whereas
    // check, diagnostics, statistics and preflight consume full lint analysis.
    // Auxiliary checks can have observable failures even when output is silent.
    // Embedded Markdown formatting also requires code_block_tools.enabled,
    // so this exclusion keeps every auxiliary formatter outside the fast path.
    let format_only = args.fix_mode == crate::FixMode::Format
        && args.silent
        && !args.statistics
        && !args.profile
        && !args.preflight
        && config_groups.iter().all(|group| {
            !group.config.code_block_tools.enabled
                // Preserve existing cache/index dependency validation for
                // filesystem fixes and Kramdown's diagnostic-gated formatting.
                && (cache.is_none()
                    || (!group.files.iter().any(|path| group.config.get_flavor_for_file(Path::new(path)).supports_kramdown_syntax())
                        && !group.rule_sets.document.iter().any(|rule| {
                            rule.as_any().is::<rumdl_lib::rules::MD057ExistingRelativeLinks>()
                                && rule.fix_capability() != rumdl_lib::rule::FixCapability::Unfixable
                        })))
        });

    // Check if any enabled rule across any group needs cross-file analysis
    let needs_cross_file = !format_only
        && config_groups.iter().any(|g| {
            g.rule_sets
                .document
                .iter()
                .any(|r| r.cross_file_scope() != CrossFileScope::None)
        });

    // Load the workspace index before file processing so cache-hit files can reuse
    // their existing FileIndex when the content hash still matches.
    let workspace = needs_cross_file.then(|| {
        let loaded = index_load.and_then(|load| load.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic)));
        // A plain Markdown file can supply headings to a Quarto document.
        // Keep its edits only when the batch can contain such a document.
        let fixing = args.diff || args.fix_mode != crate::FixMode::Check;
        let track_quarto = file_paths.len() > 1
            && (!fixing
                || config_groups.iter().any(|group| {
                    group.files.iter().any(|path| {
                        group.config.get_flavor_for_file(Path::new(path)) == rumdl_config::MarkdownFlavor::Quarto
                    })
                }));
        crate::file_processor::WorkspaceRun {
            cached: loaded.unwrap_or_default(),
            quarto_warnings: track_quarto.then(Default::default),
        }
    });

    // Batch output formats need to collect all warnings before formatting
    let needs_collection = output_format.is_batch() || args.preflight;

    // Some batch formats report passing files too and need every checked
    // file's path, not just the ones with warnings.
    let collect_all_files = output_format.needs_all_files();

    // Use a silent output writer for batch formats so per-file output is suppressed
    // (warnings are collected and formatted as a batch at the end)
    let batch_output_writer;
    let effective_output_writer = if needs_collection {
        batch_output_writer = OutputWriter::new(false, true);
        &batch_output_writer
    } else {
        &output_writer
    };

    let mut reflow_hint = crate::file_processor::ReflowHint::for_run(args, quiet, &output_format);
    let start_time = Instant::now();

    // Enable parallel processing for both check and fix modes when there are multiple files
    // A fail-fast policy must not speculatively execute tools in later files.
    let use_parallel = file_paths.len() > 1
        && !config_groups
            .iter()
            .any(|g| g.config.code_block_tools.requires_fail_fast());

    // Collect all warnings for statistics if requested
    let mut all_warnings_for_stats = Vec::new();

    // For cross-file analysis, we collect FileIndex data during linting (no second pass needed).
    // Files whose index the loaded snapshot already holds contribute nothing.
    let mut file_indices: Vec<(PathBuf, rumdl_lib::workspace_index::FileIndex)> = Vec::new();

    // Track files that already have issues from Phase 1 to avoid double-counting in Phase 2
    let mut files_already_with_issues: std::collections::HashSet<PathBuf> = std::collections::HashSet::new();

    // Build flat list of (file_path, group_index) for parallel processing
    let file_tasks: Vec<(usize, &str)> = rumdl_lib::time_function!(
        "check: build file tasks",
        config_groups
            .iter()
            .enumerate()
            .flat_map(|(gi, g)| g.files.iter().map(move |f| (gi, f.as_str())))
            .collect()
    );

    // The zero-tools fail-fast case can be determined without spawning tools.
    // Include both auxiliary phases on fixing runs and existing embedded rules.
    if config_groups.iter().any(|g| {
        g.config.code_block_tools.enabled
            && g.config.code_block_tools.on_no_tools_run == rumdl_lib::code_block_tools::OnMissing::FailFast
    }) {
        let can_check = file_tasks.iter().any(|(gi, file)| {
            let group = &config_groups[*gi];
            if !group.config.code_block_tools.enabled || Path::new(file).extension().is_some_and(|ext| ext == "rs") {
                return false;
            }
            let Ok(Some(content)) = rumdl_lib::encoding::read_markdown_lossy(Path::new(file)) else {
                // Preserve the file-read/encoding diagnostic rather than hide it
                // behind a zero-tools preflight failure.
                return true;
            };
            let processor = rumdl_lib::code_block_tools::CodeBlockToolProcessor::new(
                &group.config.code_block_tools,
                group.config.get_flavor_for_file(Path::new(file)),
            )
            .with_document_config(&group.config)
            .for_path(Path::new(file))
            .with_builtin_checks(
                !group
                    .rule_sets
                    .for_file(&group.config.get_ignored_rules_for_file(Path::new(file)))
                    .embedded_markdown
                    .is_empty(),
            );
            // Blocks are found in the text after a leading byte order mark.
            let content = rumdl_lib::utils::bom::strip_bom(&content);
            (group.rule_sets.auxiliary.lint && processor.has_work(content, true))
                || (group.rule_sets.auxiliary.format && processor.has_work(content, false))
        });
        if !can_check {
            tool_run_state.abort();
        }
    }

    // For batch formats, collect (display_path, warnings) tuples
    let mut batch_file_warnings: Vec<(String, Vec<rumdl_lib::rule::LintWarning>)> = Vec::new();
    // For JUnit, the display paths of every checked file (clean and dirty).
    let mut batch_all_files: Vec<String> = Vec::new();

    // Set when a file could not be read (missing, unreadable, invalid UTF-8).
    // This is a tool error (exit code 2), distinct from lint violations, so it
    // is tracked separately from `has_issues`/`has_errors` and reported to the
    // caller regardless of which processing branch ran.
    let mut had_tool_error = false;

    // Set when any processed file had an inline disable comment naming an unknown
    // rule, or when config resolution failed to load a subdirectory config or read
    // an `.editorconfig` property it could not apply. OR-aggregated across files
    // and reported so run_check can honor --deny-config-warnings.
    let mut config_warning = resolution_config_warning;

    let (
        mut has_issues,
        mut has_warnings,
        mut has_errors,
        mut files_with_issues,
        mut files_fixed,
        mut total_issues,
        mut summary_issues_fixed,
        total_fixable_issues,
        total_files_processed,
    ) = if use_parallel {
        // Parallel processing for multiple files with thread-safe cache
        let results: Vec<_> = rumdl_lib::time_function!(
            "check: process files parallel",
            file_tasks
                .par_iter()
                .map(|(gi, file_path)| {
                    let _source_scope = canonical_sources.enter();
                    let group = &config_groups[*gi];
                    let result = crate::file_processor::process_file_with_formatter(
                        file_path,
                        &group.rule_sets,
                        args.fix_mode,
                        args.diff,
                        args.verbose && !args.silent,
                        quiet,
                        args.silent,
                        &output_format,
                        effective_output_writer,
                        &group.config,
                        cache.as_ref().map(Arc::clone),
                        workspace.as_ref(),
                        project_root,
                        args.show_full_path,
                        group.cache_hashes.as_deref(),
                        preflight.as_ref(),
                        format_only,
                        args.check,
                        reflow_hint.as_ref(),
                    );
                    (*file_path, result)
                })
                .collect()
        );

        // Aggregate results and extract FileIndex for cross-file analysis
        let mut has_issues = false;
        let mut has_warnings = false;
        let mut has_errors = false;
        let mut files_with_issues = 0;
        let mut files_fixed = 0;
        let mut total_issues = 0;
        let mut summary_issues_fixed = 0;
        let mut total_fixable_issues = 0;
        let total_files_processed = results.len();

        rumdl_lib::time_section!("check: aggregate file results", {
            for (file_path, result) in results {
                let crate::file_processor::FileProcessResult {
                    has_issues: file_has_issues,
                    issues_found,
                    content_changed,
                    summary_issues_fixed: file_summary_issues_fixed,
                    fixable_issues,
                    warnings,
                    file_index,
                    file_index_reused,
                    errored: file_errored,
                    config_warning: file_config_warning,
                } = result;

                if file_errored {
                    had_tool_error = true;
                }
                if args.preflight
                    && warnings
                        .iter()
                        .any(|w| w.severity == Severity::Error && w.rule_name.as_deref() == Some("code-block-tools"))
                {
                    had_tool_error = true;
                }
                config_warning |= file_config_warning;

                summary_issues_fixed += file_summary_issues_fixed;
                total_fixable_issues += fixable_issues;
                total_issues += issues_found;

                if content_changed {
                    files_fixed += 1;
                }

                if file_has_issues {
                    has_issues = true;
                    files_with_issues += 1;
                    files_already_with_issues.insert(PathBuf::from(file_path));
                }

                if warnings
                    .iter()
                    .any(|w| matches!(w.severity, Severity::Warning | Severity::Error))
                {
                    has_warnings = true;
                }

                if warnings.iter().any(|w| w.severity == Severity::Error) {
                    has_errors = true;
                }

                // Collect warnings for batch output formats; for JUnit also record every
                // checked file so passing files appear in the report.
                if needs_collection && (collect_all_files || !warnings.is_empty()) {
                    let display_path = crate::file_processor::resolve_discovered_display_path(
                        file_path,
                        args.show_full_path,
                        project_root,
                    );
                    if collect_all_files {
                        batch_all_files.push(display_path.clone());
                    }
                    if !warnings.is_empty() {
                        batch_file_warnings.push((display_path, warnings));
                    }
                } else if args.statistics {
                    all_warnings_for_stats.extend(warnings);
                }

                if needs_cross_file && !file_index_reused {
                    file_indices.push((PathBuf::from(file_path), file_index));
                }
            }
        });

        (
            has_issues,
            has_warnings,
            has_errors,
            files_with_issues,
            files_fixed,
            total_issues,
            summary_issues_fixed,
            total_fixable_issues,
            total_files_processed,
        )
    } else {
        // Sequential processing for single files or when fixing
        let mut has_issues = false;
        let mut has_warnings = false;
        let mut has_errors = false;
        let mut files_with_issues = 0;
        let mut files_fixed = 0;
        let mut total_issues = 0;
        let mut summary_issues_fixed = 0;
        let mut total_fixable_issues = 0;
        let mut total_files_processed = 0;

        rumdl_lib::time_section!("check: process files sequential", {
            for &(gi, file_path) in &file_tasks {
                if tool_run_state.aborted() {
                    break;
                }
                let group = &config_groups[gi];
                let crate::file_processor::FileProcessResult {
                    has_issues: file_has_issues,
                    issues_found,
                    content_changed,
                    summary_issues_fixed: file_summary_issues_fixed,
                    fixable_issues,
                    warnings,
                    file_index,
                    file_index_reused,
                    errored: file_errored,
                    config_warning: file_config_warning,
                } = crate::file_processor::process_file_with_formatter(
                    file_path,
                    &group.rule_sets,
                    args.fix_mode,
                    args.diff,
                    args.verbose && !args.silent,
                    quiet,
                    args.silent,
                    &output_format,
                    effective_output_writer,
                    &group.config,
                    cache.as_ref().map(Arc::clone),
                    workspace.as_ref(),
                    project_root,
                    args.show_full_path,
                    group.cache_hashes.as_deref(),
                    preflight.as_ref(),
                    format_only,
                    args.check,
                    reflow_hint.as_ref(),
                );

                if file_errored {
                    had_tool_error = true;
                }
                if args.preflight
                    && warnings
                        .iter()
                        .any(|w| w.severity == Severity::Error && w.rule_name.as_deref() == Some("code-block-tools"))
                {
                    had_tool_error = true;
                }
                config_warning |= file_config_warning;

                if needs_cross_file && !file_index_reused {
                    file_indices.push((PathBuf::from(file_path), file_index));
                }

                total_files_processed += 1;
                summary_issues_fixed += file_summary_issues_fixed;
                total_fixable_issues += fixable_issues;
                total_issues += issues_found;

                if content_changed {
                    files_fixed += 1;
                }

                if file_has_issues {
                    has_issues = true;
                    files_with_issues += 1;
                    files_already_with_issues.insert(PathBuf::from(file_path));
                }

                if warnings
                    .iter()
                    .any(|w| matches!(w.severity, Severity::Warning | Severity::Error))
                {
                    has_warnings = true;
                }

                if warnings.iter().any(|w| w.severity == Severity::Error) {
                    has_errors = true;
                }

                // Collect warnings for batch output formats; for JUnit also record every
                // checked file so passing files appear in the report.
                if needs_collection && (collect_all_files || !warnings.is_empty()) {
                    let display_path = crate::file_processor::resolve_discovered_display_path(
                        file_path,
                        args.show_full_path,
                        project_root,
                    );
                    if collect_all_files {
                        batch_all_files.push(display_path.clone());
                    }
                    if !warnings.is_empty() {
                        batch_file_warnings.push((display_path, warnings));
                    }
                } else if args.statistics {
                    all_warnings_for_stats.extend(warnings);
                }
            }
        });

        (
            has_issues,
            has_warnings,
            has_errors,
            files_with_issues,
            files_fixed,
            total_issues,
            summary_issues_fixed,
            total_fixable_issues,
            total_files_processed,
        )
    };

    // An aborted traversal is incomplete, irrespective of finding severity filters.
    had_tool_error |= tool_run_state.aborted();

    // Policy warnings are gathered from workers and emitted once per invocation.
    let mut tool_policy_warnings = tool_run_state.warnings();
    let mut invocation_error = None;
    if !tool_run_state.checked_anything() {
        use rumdl_lib::code_block_tools::OnMissing;
        let policies: Vec<_> = config_groups
            .iter()
            .filter(|g| g.config.code_block_tools.enabled)
            .map(|g| g.config.code_block_tools.on_no_tools_run)
            .collect();
        if policies
            .iter()
            .any(|p| matches!(p, OnMissing::Fail | OnMissing::FailFast))
        {
            had_tool_error = true;
            invocation_error = Some(NO_TOOLS_MESSAGE);
            report_no_tools_error(args);
        } else if policies.contains(&OnMissing::Warn) {
            tool_policy_warnings
                .push("code-block-tools: no tools executed and no valid cached tool results were used".into());
        }
    }
    config_warning |= !tool_policy_warnings.is_empty();
    if !args.silent {
        for message in tool_policy_warnings {
            if args.stderr {
                println!("{} {message}", rumdl_lib::utils::warning_label("config warning"));
            } else {
                eprintln!("{} {message}", rumdl_lib::utils::warning_label("config warning"));
            }
        }
    }

    if let Some(plan) = &preflight {
        if had_tool_error
            || tool_run_state.aborted()
            || (args.deny_config_warnings && (config_warning || external_config_warning))
        {
            reflow_hint = None;
            files_fixed = 0;
            summary_issues_fixed = 0;
            restore_preflight_diagnostics(plan, 0, &mut batch_file_warnings, args, project_root);
            report_preflight_notice(
                args,
                "Preflight failed; no files were written by rumdl. Planned changes were discarded.",
            );
        } else {
            match plan.apply() {
                Ok(written) => files_fixed = written,
                Err(failure) => {
                    reflow_hint = None;
                    had_tool_error = true;
                    has_errors = true;
                    has_issues = true;
                    files_fixed = failure.written;
                    summary_issues_fixed = 0;
                    restore_preflight_diagnostics(plan, failure.written, &mut batch_file_warnings, args, project_root);
                    total_issues += 1;
                    let display_path = crate::file_processor::resolve_discovered_display_path(
                        &failure.path.to_string_lossy(),
                        args.show_full_path,
                        project_root,
                    );
                    if let Some((_, warnings)) = batch_file_warnings.iter_mut().find(|(path, _)| *path == display_path)
                    {
                        warnings.push(failure.warning());
                    } else {
                        batch_file_warnings.push((display_path, vec![failure.warning()]));
                    }
                    let message = if failure.written == 0 {
                        "Preflight failed; no files were written by rumdl.".to_string()
                    } else {
                        format!(
                            "Preflight apply failed after writing {} file(s); earlier writes were retained.",
                            failure.written
                        )
                    };
                    report_preflight_notice(args, &message);
                }
            }
        }
    }

    // Phase 2: Run cross-file checks if needed
    // Joined before returning: see the spawn below.
    let mut index_drop: Option<std::thread::JoinHandle<()>> = None;
    if needs_cross_file && total_files_processed > 0 {
        let index_start = Instant::now();

        // The workers have released their borrows of the snapshot.
        let run = workspace.unwrap_or_default();
        let mut workspace_index = run.cached;
        let loaded_version = workspace_index.version();

        let loaded_from_cache = workspace_index.file_count() > 0;
        if args.verbose && !args.silent && loaded_from_cache {
            eprintln!(
                "Loaded workspace index from cache with {} files",
                workspace_index.file_count()
            );
        }

        // Cross-file checks and the persisted snapshot describe the same
        // writes, including a partially applied preflight batch.
        if let Some(plan) = &preflight {
            plan.publish_indices(files_fixed, &mut file_indices);
        }

        // Incremental update: only files the snapshot did not already hold
        let updated_count = file_indices.len();
        let skipped_count = total_files_processed - updated_count;
        rumdl_lib::time_section!("workspace: update stale file indexes", {
            for (path, mut file_index) in file_indices {
                file_index.indexing_config = file_group_map
                    .get(&path)
                    .and_then(|&group| config_groups[group].cache_hashes.as_ref())
                    .map(|hashes| hashes.indexing_config);
                workspace_index.update_file(&path, file_index);
            }
        });

        // Prune deleted files from workspace index. file_paths come from discovery,
        // which canonicalizes them, so they match the index keys as given.
        let current_files: std::collections::HashSet<PathBuf> = file_paths.iter().map(PathBuf::from).collect();
        let pruned_count = rumdl_lib::time_function!(
            "workspace: prune deleted files",
            workspace_index.retain_only(&current_files)
        );

        if args.verbose && !args.silent {
            eprintln!(
                "Workspace index: {} updated, {} unchanged, {} pruned ({} total) in {:?}",
                updated_count,
                skipped_count,
                pruned_count,
                workspace_index.file_count(),
                index_start.elapsed()
            );
        }

        // A preflight may have committed only some of its writes. Keep the
        // diagnostics for the version of each file that actually landed.
        let mut quarto_warnings: HashMap<_, _> = run
            .quarto_warnings
            .into_iter()
            .flat_map(|pending| pending.into_inner().unwrap())
            .filter(|report| {
                workspace_index
                    .get_file(&report.path)
                    .is_some_and(|file| file.content_hash == report.hash)
            })
            .map(|report| (report.path.clone(), report))
            .collect();

        // A preview compares disk with the whole patch. A write compares
        // the files that landed with their original versions.
        let quarto_edits =
            workspace_index.quarto_documents_with_edits(quarto_warnings.values().filter_map(|report| report.edit()));

        // Run cross-file checks using per-file config group rules
        let formatter = output_format.create_formatter();
        rumdl_lib::time_section!("workspace: run cross-file checks", {
            // Files are checked in parallel against the read-only index, then
            // reported in path order so cross-file diagnostics are emitted in a
            // stable order across runs (the workspace index is a HashMap).
            let checked: Vec<_> = workspace_index
                .files_sorted()
                .into_par_iter()
                .filter_map(|(file_path, file_index)| {
                    let _source_scope = canonical_sources.enter();
                    // Use the file's own config group for cross-file rules
                    let group = &config_groups[*file_group_map.get(file_path)?];
                    let result = rumdl_lib::run_cross_file_checks(
                        file_path,
                        file_index,
                        &group.rule_sets.document,
                        &workspace_index,
                        Some(&group.config),
                    );
                    Some((file_path, file_index, result))
                })
                .collect();
            // Batch entries by display path, so attaching cross-file warnings to
            // a file's existing entry does not rescan every collected file.
            let mut batch_positions: HashMap<String, usize> = HashMap::new();
            if needs_collection {
                for (position, (path, _)) in batch_file_warnings.iter().enumerate() {
                    batch_positions.entry(path.clone()).or_insert(position);
                }
            }
            for (file_path, file_index, result) in checked {
                let mut cross_file_warnings = result.unwrap_or_default();
                let mut stream_from = 0;
                if let Some(report) = quarto_warnings.remove(file_path) {
                    let (mut local, mut fixed) =
                        report.resolve(&workspace_index, file_index, quarto_edits.as_ref(), args.diff);
                    if !fixed.is_empty() {
                        summary_issues_fixed += fixed.len();
                        if args.diff {
                            // Count all original findings, but list only those
                            // that the patch leaves unresolved.
                            if output_format.carries_diff() {
                                stream_from = fixed.len();
                            }
                            fixed.append(&mut local);
                            local = fixed;
                        } else {
                            total_issues += fixed.len();
                            if !needs_collection
                                && !args.silent
                                && matches!(output_format, OutputFormat::Text | OutputFormat::Full)
                            {
                                let display = crate::file_processor::resolve_discovered_display_path(
                                    &file_path.to_string_lossy(),
                                    args.show_full_path,
                                    project_root,
                                );
                                crate::file_processor::write_fix_results(
                                    &output_writer,
                                    &display,
                                    fixed.iter().map(|w| (w, true)),
                                );
                            }
                        }
                    }
                    // A format preview counts local findings but writes only
                    // the patch to the stream, just like the single-file pass.
                    if args.diff && args.fix_mode == crate::FixMode::Format && output_format.carries_diff() {
                        stream_from = local.len();
                    }
                    local.append(&mut cross_file_warnings);
                    cross_file_warnings = local;
                }
                if !cross_file_warnings.is_empty() {
                    has_issues = true;
                    if !files_already_with_issues.contains(file_path) {
                        files_with_issues += 1;
                    }
                    total_issues += cross_file_warnings.len();

                    if cross_file_warnings
                        .iter()
                        .any(|w| matches!(w.severity, Severity::Warning | Severity::Error))
                    {
                        has_warnings = true;
                    }

                    if cross_file_warnings.iter().any(|w| w.severity == Severity::Error) {
                        has_errors = true;
                    }

                    let display_path = crate::file_processor::resolve_discovered_display_path(
                        &file_path.to_string_lossy(),
                        args.show_full_path,
                        project_root,
                    );

                    if needs_collection {
                        // Collect cross-file warnings for batch output
                        if let Some(&position) = batch_positions.get(&display_path) {
                            batch_file_warnings[position].1.extend(cross_file_warnings);
                        } else {
                            batch_positions.insert(display_path.clone(), batch_file_warnings.len());
                            batch_file_warnings.push((display_path, cross_file_warnings));
                        }
                    } else {
                        // Stream cross-file warnings immediately
                        if !args.silent && stream_from < cross_file_warnings.len() {
                            let file_content = rumdl_lib::encoding::read_markdown_lossy(file_path)
                                .ok()
                                .flatten()
                                .unwrap_or_default();
                            let formatted = formatter.format_warnings_with_content(
                                &cross_file_warnings[stream_from..],
                                &display_path,
                                &file_content,
                            );
                            if !formatted.is_empty() {
                                output_writer.writeln(&formatted).unwrap_or_else(|e| {
                                    eprintln!("Error writing output: {e}");
                                });
                            }
                        }
                        if args.statistics {
                            all_warnings_for_stats.extend(cross_file_warnings);
                        }
                    }
                }
            }
        });

        // Save workspace index to cache. An index no file changed is already
        // what the cache holds, so rewriting it would only cost a full
        // serialization and a synced write.
        if let Some(cache_dir) = workspace_cache_dir
            && workspace_index.version() != loaded_version
        {
            if let Err(e) =
                rumdl_lib::time_function!("workspace: save index cache", workspace_index.save_to_cache(cache_dir))
            {
                log::warn!("Failed to save workspace index cache: {e}");
            } else if args.verbose && !args.silent {
                eprintln!(
                    "Saved workspace index cache with {} files",
                    workspace_index.file_count()
                );
            }
        }

        // Freeing an index of every workspace file takes measurable time, so it
        // runs off the main thread while results are printed, and is joined
        // before this function returns. A caller may call `process::exit` right
        // after; on Windows that terminates other threads first, and a thread
        // killed mid-free leaves mimalloc's delayed-free state set, so its exit
        // cleanup spins forever.
        index_drop = Some(std::thread::spawn(move || drop(workspace_index)));
    }

    // Emit batch output for collection formats
    if output_format == OutputFormat::Json {
        if let Err(e) = output_writer.write_json_batch(&batch_file_warnings) {
            eprintln!("Error writing output: {e}");
            had_tool_error = true;
        }
    } else if !args.silent
        && let Some(output) = output_format.format_batch_with_invocation(
            &batch_file_warnings,
            &batch_all_files,
            start_time.elapsed().as_millis() as u64,
            invocation_error,
        )
    {
        output_writer.writeln(&output).unwrap_or_else(|e| {
            eprintln!("Error writing output: {e}");
        });
    }

    if args.preflight && !args.silent && !output_format.is_batch() {
        let formatter = output_format.create_formatter();
        for (path, warnings) in &batch_file_warnings {
            let output = formatter.format_warnings(warnings, path);
            if !output.is_empty() {
                output_writer
                    .writeln(&output)
                    .unwrap_or_else(|e| eprintln!("Error writing output: {e}"));
            }
        }
    }

    if let Some(hint) = reflow_hint {
        hint.report(&output_writer);
    }

    let duration = start_time.elapsed();
    let duration_ms = duration.as_secs() * 1000 + duration.subsec_millis() as u64;

    // Print results summary if not in quiet or silent mode
    // Skip for batch formats to keep stdout as pure structured output
    if !quiet && !args.silent && !output_format.is_batch() && !output_format.is_machine_readable() {
        formatter::print_results_from_checkargs(formatter::PrintResultsArgs {
            args,
            has_issues,
            files_with_issues,
            files_fixed,
            total_issues,
            summary_issues_fixed,
            total_fixable_issues,
            total_files_processed,
            duration_ms,
            had_tool_error,
        });
    }

    // Print statistics if enabled and not in quiet or silent mode
    if args.statistics
        && !quiet
        && !args.silent
        && !needs_collection
        && !output_format.is_machine_readable()
        && !all_warnings_for_stats.is_empty()
    {
        formatter::print_statistics(&all_warnings_for_stats);
    }

    // Print profiling information when explicitly requested. This intentionally
    // ignores --silent because --profile is itself an explicit output request.
    if args.profile && !quiet {
        match std::panic::catch_unwind(rumdl_lib::profiling::get_report) {
            Ok(report) => {
                if args.stderr {
                    eprintln!("\n{report}");
                } else {
                    println!("\n{report}");
                }
            }
            Err(_) => {
                if args.stderr {
                    eprintln!("\nProfiling information not available");
                } else {
                    println!("\nProfiling information not available");
                }
            }
        }
    }

    if let Some(handle) = index_drop
        && let Err(panic) = handle.join()
    {
        std::panic::resume_unwind(panic);
    }

    // Read once every file is linted: by then each flavor has been resolved.
    let site_config_sources = config_groups
        .iter()
        .flat_map(|group| group.config.site_config_sources())
        .collect();
    CheckRunOutcome {
        has_issues,
        has_warnings,
        has_errors,
        files_changed: files_fixed,
        had_tool_error,
        config_warning,
        reads_editorconfig,
        site_config_sources,
    }
}

fn report_preflight_notice(args: &crate::CheckArgs, message: &str) {
    if !args.silent {
        if args.stderr {
            println!("{message}");
        } else {
            eprintln!("{message}");
        }
    }
}

/// A discarded plan leaves original findings unresolved. Preserve new fatal
/// tool/planning diagnostics, but do not report the proposed content as clean.
fn restore_preflight_diagnostics(
    plan: &crate::file_processor::PreflightPlan,
    written: usize,
    warnings: &mut Vec<(String, Vec<rumdl_lib::rule::LintWarning>)>,
    args: &crate::CheckArgs,
    project_root: Option<&Path>,
) {
    for (path, mut original) in plan.original_diagnostics(written) {
        let display = crate::file_processor::resolve_discovered_display_path(
            &path.to_string_lossy(),
            args.show_full_path,
            project_root,
        );
        if let Some((_, current)) = warnings.iter_mut().find(|(path, _)| path == &display) {
            for warning in current
                .iter()
                .filter(|w| matches!(w.rule_name.as_deref(), Some("preflight" | "code-block-tools")))
            {
                if !original.contains(warning) {
                    original.push(warning.clone());
                }
            }
            *current = original;
        } else if !original.is_empty() {
            warnings.push((display, original));
        }
    }
}
