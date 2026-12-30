//! Document linting, diagnostics, code actions, and auto-fix
//!
//! Handles the core linting workflow: running rules against documents,
//! converting warnings to LSP diagnostics, generating code actions,
//! and applying automatic fixes.

use tower_lsp::lsp_types::*;

use super::Result;

use crate::code_block_tools::CodeBlockToolProcessor;
use crate::embedded_lint::should_lint_embedded_markdown;
use crate::rule::FixCapability;
use crate::rules;

use super::line_endings::EditorText;
use super::server::RumdlLanguageServer;
use super::types::{IndexState, QuickFixContext, quick_fix_actions, warnings_to_diagnostics};

/// Selections end exclusively. A cursor at column zero still touches its line.
fn last_selected_line(range: Range) -> u32 {
    if range.end.character == 0 && range.end.line > range.start.line {
        range.end.line - 1
    } else {
        range.end.line
    }
}

/// MD009 stores a paragraph edit once, on its first warning. Only the
/// group crossing the start of the selection can have its owner outside
/// the selection. Offer its edit once on the first selected member.
fn selected_break_fix(
    warnings: &[crate::rule::LintWarning],
    selected: &[&crate::rule::LintWarning],
    text: &str,
    first: usize,
) -> Option<(usize, crate::rule::LintWarning)> {
    let is_break = |warning: &crate::rule::LintWarning| warning.rule_name.as_deref() == Some("MD009");
    if first == 0 || !selected.iter().any(|w| is_break(w) && w.fix.is_none()) {
        return None;
    }
    let fix = warnings
        .iter()
        .filter(|w| {
            is_break(w) && w.line <= first && w.fix.as_ref().is_some_and(|fix| !fix.additional_edits.is_empty())
        })
        .max_by_key(|w| w.line)?
        .fix
        .as_ref()?;
    let ranges: Vec<_> = fix.additional_edits.iter().map(|edit| edit.range.clone()).collect();
    let line = super::position::byte_ranges_to_lsp_ranges(text, &ranges)?
        .iter()
        .map(|range| range.start.line as usize + 1)
        .find(|&line| line > first)?;
    let index = selected
        .iter()
        .position(|w| w.line == line && is_break(w) && w.fix.is_none())?;
    let mut warning = selected[index].clone();
    warning.fix = Some(fix.clone());
    Some((index, warning))
}

/// `config` with the document's own `rumdl-configure-file` overrides applied.
///
/// The directives are found the way linting finds them, in the text after any
/// BOM and by the document's flavor: one in a MkDocs admonition counts, one in
/// a code block does not.
pub(super) fn with_inline_overrides(
    config: crate::config::Config,
    text: &str,
    path: Option<&std::path::Path>,
) -> crate::config::Config {
    if !text.contains("configure-file") {
        return config;
    }
    let flavor = match path {
        Some(path) => config.get_flavor_for_file(path),
        None => config.markdown_flavor(),
    };
    let text = crate::utils::bom::strip_bom(text);
    let ctx = crate::lint_context::LintContext::new(text, flavor, path.map(std::path::Path::to_path_buf));
    config.merge_with_inline_config(ctx.inline_config())
}

impl RumdlLanguageServer {
    /// The configuration governing a document: the one discovered for its path,
    /// or the server's own when the document names no file.
    async fn config_for_match_path(&self, names_file: bool, path: &std::path::Path) -> crate::config::Config {
        if names_file {
            self.resolve_config_for_file(path).await
        } else {
            (*self.rumdl_config.read().await).clone()
        }
    }

    /// Check if a file URI should be excluded based on exclude patterns
    pub(super) async fn should_exclude_uri(&self, uri: &Url) -> bool {
        // A document naming no file (an untitled buffer) is matched by its URI.
        let Some(file_path) = super::match_path(uri) else {
            return false; // If we can't get a path, don't exclude
        };
        let names_file = uri.scheme() == "file";

        // Resolve configuration for this specific file to get its exclude patterns
        // CLI2 selection follows the supplied path, before document identity
        // canonicalizes a symlinked directory for indexing and navigation.
        let supplied_path = uri.to_file_path().ok().unwrap_or_else(|| file_path.clone());
        let selection_config = self.config_for_match_path(names_file, &supplied_path).await;
        if selection_config.is_cli2_ignored(&supplied_path) {
            return true;
        }
        let rumdl_config = self.config_for_match_path(names_file, &file_path).await;
        let exclude_patterns = &rumdl_config.global.exclude;

        // If no exclude patterns, don't exclude
        if exclude_patterns.is_empty() {
            return false;
        }

        // Relativize for pattern matching, like the CLI relativizes against
        // the project root: prefer the deepest workspace root containing the
        // file, fall back to the current directory, then to the path as-is.
        // A URI has no project root to be relative to; it is matched as written.
        let path_to_check = if names_file {
            let base = {
                let roots = self.workspace_roots.read().await;
                roots
                    .iter()
                    .filter(|r| file_path.starts_with(r))
                    .max_by_key(|r| r.components().count())
                    .cloned()
                    .or_else(|| std::env::current_dir().ok())
            };
            base.and_then(|base| crate::discovery::path_relative_to(&file_path, &base))
        } else {
            Some(uri.as_str().to_string())
        };

        let matchers = crate::discovery::ExcludeMatchers::new(exclude_patterns);
        if let Some(pattern) = matchers.matched_pattern_for_file(path_to_check.as_deref(), &file_path) {
            log::debug!(
                "Excluding file from LSP linting: {} (pattern '{pattern}')",
                file_path.display()
            );
            return true;
        }

        false
    }

    /// Lint a document and return diagnostics.
    ///
    /// When `run_external_tools` is false, external code-block-tools (which spawn
    /// processes) are skipped. Use false for high-frequency events like `did_change`
    /// to avoid spawning processes on every keystroke.
    pub(crate) async fn lint_document(
        &self,
        uri: &Url,
        text: &str,
        run_external_tools: bool,
    ) -> Result<Vec<Diagnostic>> {
        let config_guard = self.config.read().await;

        // Skip linting if disabled
        if !config_guard.enable_linting {
            return Ok(Vec::new());
        }

        let lsp_config = config_guard.clone();
        drop(config_guard); // Release config lock early

        // Check if file should be excluded based on exclude patterns
        if !super::reads_as_markdown(uri) || self.should_exclude_uri(uri).await {
            return Ok(Vec::new());
        }

        // Resolve configuration for this specific file
        let document_config = self.document_config_with_warnings(uri).await;
        let file_path = document_config.path.clone();

        // Merge LSP settings with file config based on configuration_preference
        let mut rumdl_config = self.merge_lsp_settings(document_config.config.clone(), &lsp_config);
        if let Some(path) = &file_path {
            self.note_site_config_problem(&rumdl_config, path);
        }

        let document = EditorText::new(text);
        let text = document.text.as_ref();
        let mut filtered_rules = rules::enabled_rules(&rumdl_config, &rumdl_config.global);

        // The rule set configuration left enabled, which together with
        // per-file-ignores below decides whether an inline enable can take
        // effect. Taken here, before per-file-ignores, so the two are separable
        // and a warning can name the setting actually in play.
        let active_rules: std::collections::HashSet<String> =
            filtered_rules.iter().map(|rule| rule.name().to_string()).collect();

        // Apply per-file-ignores filtering
        let ignored_for_file = match super::match_path(uri) {
            Some(path) => rumdl_config.get_ignored_rules_for_file(&path),
            None => std::collections::HashSet::new(),
        };

        self.note_document_problems(document_config, &rumdl_config, &lsp_config, |rule| {
            active_rules.contains(rule) && !crate::config::ignores_rule(&ignored_for_file, rule)
        });
        let tools = &mut rumdl_config.code_block_tools;
        let requested = run_external_tools && tools.requests_external_tools(true, false);
        tools.run_state = if requested && uri.scheme() == "file" && uri.host_str().is_none() {
            self.tool_roots
                .for_document(file_path.as_deref(), tools)
                .map(std::sync::Arc::new)
        } else {
            None
        };
        let blocked = requested && tools.run_state.is_none();
        if blocked {
            self.config_resolver.problems.add(
                "rumdl: External code-block tools skipped. Review the folder and its startup settings before using --allow-code-block-tools <ROOT>. Editor settings cannot grant permission.".into(),
            );
        }
        self.send_config_problems();

        if let Some(conflict) = crate::merge_conflict::detect_for_rules(
            text,
            &filtered_rules,
            &rumdl_config,
            super::match_path(uri).as_deref(),
        ) {
            return Ok(warnings_to_diagnostics(&[conflict], text));
        }

        if !ignored_for_file.is_empty() {
            filtered_rules.retain(|rule| !crate::config::ignores_rule(&ignored_for_file, rule.name()));
        }

        // Run rumdl linting with the configured flavor.
        //
        // Isolate rule execution with `catch_unwind`: a panic in any single rule
        // (a slice on a non-char boundary, an unexpected `unwrap`) must not unwind
        // through the async request handler and take down the whole language
        // server for every open document. On panic we degrade to no diagnostics
        // for this document and keep serving. (A stack overflow is not catchable,
        // which is why the known recursion vectors are fixed at the source rather
        // than relied upon to be caught here.)
        let document_run = crate::document_run::DocumentRun::new(text, &filtered_rules, &rumdl_config);
        let document_run = if should_lint_embedded_markdown(&rumdl_config.code_block_tools) {
            document_run.embedded_markdown(&filtered_rules)
        } else {
            document_run
        };
        let document_run = match file_path.as_deref() {
            Some(path) => document_run.file_path(path),
            None => document_run,
        };
        let flavor = document_run.flavor();
        let lint_outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| document_run.analyze()));
        let analysis = match lint_outcome {
            Ok(Ok(analysis)) => analysis,
            Ok(Err(e)) => {
                log::error!("Failed to lint document {uri}: {e}");
                return Ok(Vec::new());
            }
            Err(_panic) => {
                log::error!(
                    "A rule panicked while linting {uri}; skipping diagnostics for this document to keep the server alive"
                );
                return Ok(Vec::new());
            }
        };

        let mut all_warnings = analysis.warnings;
        // Run cross-file checks if workspace index is ready
        if let Some(ref path) = file_path {
            let index_state = self.index_state.read().await.clone();
            if matches!(index_state, IndexState::Ready) {
                let workspace_index = self.workspace_index.read().await;
                if let Some(file_index) = workspace_index.get_file(path) {
                    // Positions belong to this edit, even while the worker is
                    // still debouncing its replacement of the indexed file.
                    workspace_index.resolve_quarto_fragments(path, &analysis.file_index, &mut all_warnings);
                    match crate::run_cross_file_checks(
                        path,
                        file_index,
                        &filtered_rules,
                        &workspace_index,
                        Some(&rumdl_config),
                    ) {
                        Ok(cross_file_warnings) => {
                            all_warnings.extend(cross_file_warnings);
                        }
                        Err(e) => {
                            log::warn!("Failed to run cross-file checks for {uri}: {e}");
                        }
                    }
                }
            }
        }

        // Report inline config comments that name something rumdl does not know,
        // the same set the CLI prints, so an editor shows a directive that silently
        // does nothing instead of leaving the user to wonder why it had no effect.
        all_warnings.extend(inline_config_warnings(
            text,
            flavor,
            &rumdl_config,
            &active_rules,
            &ignored_for_file,
        ));

        // Run external code-block-tools only when requested (skip on keystroke events)
        if run_external_tools && rumdl_config.code_block_tools.enabled {
            let processor = CodeBlockToolProcessor::new(&rumdl_config.code_block_tools, flavor)
                .with_document_config(&rumdl_config)
                .with_builtin_checks(!filtered_rules.is_empty());
            let processor = match file_path.as_deref() {
                Some(path) => processor.for_path(path),
                None => processor,
            };
            let content = crate::utils::bom::strip_bom(text);
            let result = if blocked {
                processor.lint_coverage(content)
            } else {
                processor.lint_output(content)
            };
            match result {
                Ok(output) => {
                    for message in &output.warnings {
                        log::warn!("Code block tool could not run: {message}");
                    }
                    all_warnings.extend(
                        output
                            .diagnostics
                            .iter()
                            .map(super::super::code_block_tools::processor::CodeBlockDiagnostic::to_lint_warning),
                    );
                }
                Err(e) => {
                    log::warn!("Code block tools linting failed: {e}");
                    all_warnings.push(e.to_lint_warning());
                }
            }
            for warning in processor.run_state().warnings() {
                log::warn!("Code block tools: {warning}");
            }
        }

        Ok(warnings_to_diagnostics(&all_warnings, text))
    }

    /// Update diagnostics for a document
    ///
    /// This method pushes diagnostics to the client via publishDiagnostics.
    /// A client that supports pull diagnostics (textDocument/diagnostic) is
    /// never pushed to: it asks after each open, change and save, and a push
    /// of any kind, an empty one included, replaces what such a client holds
    /// for the document without prompting it to ask again. When the answers
    /// change without an edit, as after a config change or an index update,
    /// the client is told through `workspace/diagnostic/refresh`, sent once the
    /// workspace rescan or index update completes.
    pub(super) async fn update_diagnostics(&self, uri: Url, text: String, run_external_tools: bool) {
        if *self.client_supports_pull_diagnostics.read().await {
            return;
        }

        // Get the document version if available
        let version = {
            let docs = self.documents.read().await;
            docs.get(&uri).and_then(|entry| entry.version)
        };

        match self.lint_document(&uri, &text, run_external_tools).await {
            Ok(diagnostics) => {
                self.client.publish_diagnostics(uri, diagnostics, version).await;
            }
            Err(e) => {
                log::error!("Failed to update diagnostics: {e}");
            }
        }
    }

    /// FormattingOptions can edit text even when the fix engine returns no edits.
    pub(super) async fn has_unsuppressed_conflict(&self, uri: &Url, text: &str) -> bool {
        if crate::merge_conflict::detect(text).is_none() {
            return false;
        }
        let lsp_config = self.config.read().await.clone();
        let (_, file_config) = self.document_config(uri).await;
        let config = self.merge_lsp_settings(file_config, &lsp_config);
        let selected = rules::enabled_rules(&config, &config.global);
        crate::merge_conflict::detect_for_rules(text, &selected, &config, super::match_path(uri).as_deref()).is_some()
    }

    /// Record that the MkDocs or Zensical config of the document's site could
    /// not be read, so the page is linted as standard Markdown.
    fn note_site_config_problem(&self, config: &crate::config::Config, path: &std::path::Path) {
        if config.detects_docs_projects()
            && let Some(problem) = config.resolve_flavor(path).site_problem
        {
            self.config_resolver.problems.add(format!("rumdl: {problem}"));
        }
    }

    /// Apply all available fixes to a document
    pub(super) async fn apply_all_fixes(&self, uri: &Url, text: &str) -> Result<Option<String>> {
        let document = EditorText::new(text);
        Ok(self
            .fix_document_text(uri, &document.text)
            .await?
            .map(|fixed| document.restore(fixed)))
    }

    async fn fix_document_text(&self, uri: &Url, text: &str) -> Result<Option<String>> {
        // Check if file should be excluded based on exclude patterns
        if !super::reads_as_markdown(uri) || self.should_exclude_uri(uri).await {
            return Ok(None);
        }

        let config_guard = self.config.read().await;
        let lsp_config = config_guard.clone();
        drop(config_guard);

        // Resolve configuration for this specific file
        let (file_path, file_config) = self.document_config(uri).await;

        // Merge LSP settings with file config based on configuration_preference
        let rumdl_config = self.merge_lsp_settings(file_config, &lsp_config);

        let mut filtered_rules = rules::enabled_rules(&rumdl_config, &rumdl_config.global);

        if crate::merge_conflict::detect_for_rules(
            text,
            &filtered_rules,
            &rumdl_config,
            super::match_path(uri).as_deref(),
        )
        .is_some()
        {
            return Ok(None);
        }

        // Apply per-file-ignores filtering
        if let Some(path) = super::match_path(uri) {
            let ignored = rumdl_config.get_ignored_rules_for_file(&path);
            if !ignored.is_empty() {
                filtered_rules.retain(|rule| !crate::config::ignores_rule(&ignored, rule.name()));
            }
        }

        // Apply fixes through the FixCoordinator, the same engine `rumdl fmt`
        // uses: rules run in dependency order, fixes iterate to a fixpoint
        // with oscillation detection, inline disable comments and the
        // fixable/unfixable config lists are honored. Formatting a document
        // therefore writes what `rumdl fmt` writes.
        let run = crate::document_run::DocumentRun::new(text, &filtered_rules, &rumdl_config);
        let run = match file_path.as_deref() {
            Some(path) => run.file_path(path),
            None => run,
        };
        let fixed_text = match run.fix(100) {
            Ok((fixed, _)) => fixed,
            Err(e) => {
                log::warn!("Failed to apply fixes: {e}");
                return Ok(None);
            }
        };

        if fixed_text != text {
            Ok(Some(fixed_text))
        } else {
            Ok(None)
        }
    }

    /// Get the end position of a document
    pub(super) fn get_end_position(&self, text: &str) -> Position {
        super::position::end_of_text(text)
    }

    /// The document text and what "Format Document" turns it into, or `None`
    /// when the document is unknown. The two are equal when there is nothing to
    /// change.
    pub(super) async fn format_document(&self, uri: &Url, options: &FormattingOptions) -> Option<(String, String)> {
        let text = self.get_document_content(uri).await?;
        let document = EditorText::new(&text);
        // FormattingOptions also mutate text, independently of the fix engine.
        if !super::reads_as_markdown(uri)
            || self.should_exclude_uri(uri).await
            || self.has_unsuppressed_conflict(uri, &document.text).await
        {
            return Some((text.clone(), text));
        }
        // Lint fixes first, iterated to a fixpoint through the same
        // `FixCoordinator` engine as `rumdl check --fix` and the fix-all action,
        // so a cascade (MD030 widening a marker, then MD007 re-indenting the
        // nested content) converges in one request. `fix_document_text` also
        // handles config resolution, rule filtering, LSP overrides and excludes.
        let fixed = match self.fix_document_text(uri, &document.text).await {
            Ok(Some(fixed)) => fixed,
            Ok(None) => document.text.to_string(),
            Err(e) => {
                log::error!("Failed to apply fixes during formatting: {e}");
                document.text.to_string()
            }
        };
        // Then the editor's own formatting options.
        let flavor = self.resolve_flavor_for_uri(uri).await;
        let formatted = Self::apply_formatting_options(fixed, options, flavor);
        let formatted = document.restore(formatted);
        Some((text, formatted))
    }

    /// The edits turning `original` into `formatted` on the lines `range`
    /// touches, one per changed region.
    ///
    /// The whole document is formatted, because fixes depend on context beyond
    /// the range, and the result is line-diffed against the original. A region
    /// of changed lines is kept whole when it touches the range and dropped
    /// otherwise, so each edit is one complete change. A range ending
    /// at the start of a line, as a selection of whole lines does, does not
    /// include that line.
    pub(super) fn range_edits(original: &str, formatted: &str, range: Range) -> Vec<TextEdit> {
        let old: Vec<&str> = super::position::lines_inclusive(original).collect();
        let new: Vec<&str> = super::position::lines_inclusive(formatted).collect();
        let first = range.start.line as usize;
        let last = last_selected_line(range) as usize;
        let position = |line: usize| {
            if line < old.len() {
                Position {
                    line: line as u32,
                    character: 0,
                }
            } else {
                super::position::end_of_text(original)
            }
        };

        // `ops` reports each changed region as one op, a replacement rather
        // than a deletion beside an insertion.
        similar::TextDiff::configure()
            .diff_slices(&old, &new)
            .ops()
            .iter()
            .filter(|op| !matches!(op, similar::DiffOp::Equal { .. }))
            .map(|op| (op.old_range(), op.new_range()))
            .filter(|(o, _)| {
                // A pure insertion touches the lines on both sides of it.
                let (touched_first, touched_last) = if o.is_empty() {
                    (o.start.saturating_sub(1), o.start.min(old.len().saturating_sub(1)))
                } else {
                    (o.start, o.end - 1)
                };
                touched_first <= last && touched_last >= first
            })
            .map(|(o, n)| TextEdit {
                range: Range {
                    start: position(o.start),
                    end: position(o.end),
                },
                new_text: new[n].concat(),
            })
            .collect()
    }

    /// Apply LSP FormattingOptions to content
    ///
    /// This implements the standard LSP formatting options that editors send:
    /// - `trim_trailing_whitespace`: Remove trailing whitespace that renders as
    ///   nothing; hard line breaks and verbatim content (code, math, HTML, front
    ///   matter) keep theirs, since removing it would change the output
    /// - `insert_final_newline`: Ensure file ends with a newline
    /// - `trim_final_newlines`: Remove extra blank lines at end of file
    ///
    /// This is applied AFTER lint fixes to ensure we respect editor preferences
    /// even when the editor's buffer content differs from the file on disk
    /// (e.g., nvim may strip trailing newlines from its buffer representation).
    ///
    /// The document keeps its line-ending convention: the options operate on
    /// LF text and each line's original ending is restored afterwards, the
    /// way `DocumentRun::fix` does, so a mixed-ending document stays mixed. A document the options leave alone comes back
    /// byte-identical.
    pub(super) fn apply_formatting_options(
        content: String,
        options: &FormattingOptions,
        flavor: crate::config::MarkdownFlavor,
    ) -> String {
        // If the original content is empty, keep it empty regardless of options
        // This prevents marking empty documents as needing formatting
        if content.is_empty() {
            return content;
        }

        let normalized = crate::utils::normalize_line_ending(&content, crate::utils::LineEnding::Lf);
        let mut result = normalized.to_string();
        let original_ended_with_newline = normalized.ends_with('\n');

        // 1. Trim trailing whitespace from each line (if requested), except
        // where it renders: verbatim content and hard line breaks.
        if options.trim_trailing_whitespace.unwrap_or(false) {
            // Structure is read after the byte order mark; line numbers agree.
            let ctx = crate::lint_context::LintContext::new(crate::utils::bom::strip_bom(&result), flavor, None);
            result = result
                .lines()
                .enumerate()
                .map(|(line_idx, line)| {
                    let verbatim = ctx.line_info(line_idx + 1).is_some_and(|info| {
                        info.in_code_block
                            || info.in_front_matter
                            || info.in_html_block
                            || info.in_html_comment
                            || info.in_math_block
                    });
                    let hard_break =
                        line.ends_with("  ") && crate::utils::hard_break::br_produces_useful_break(&ctx, line_idx);
                    if verbatim || hard_break { line } else { line.trim_end() }
                })
                .collect::<Vec<_>>()
                .join("\n");
            // `lines()` yields nothing after the final newline, so it is
            // restored after the join, even when the last line is blank.
            if original_ended_with_newline {
                result.push('\n');
            }
        }

        // 2. Trim final newlines (remove extra blank lines at EOF)
        // This runs BEFORE insert_final_newline to handle the case where
        // we have multiple trailing newlines and want exactly one
        if options.trim_final_newlines.unwrap_or(false) {
            // Remove all trailing newlines
            while result.ends_with('\n') {
                result.pop();
            }
            // We'll add back exactly one in the next step if insert_final_newline is true
        }

        // 3. Insert final newline (ensure file ends with exactly one newline)
        if options.insert_final_newline.unwrap_or(false) && !result.ends_with('\n') {
            result.push('\n');
        }

        if result == *normalized {
            return content;
        }
        crate::utils::NormalizedLineEndingMap::new(&content)
            .restore_fixed(&normalized, &result)
            .into_owned()
    }

    #[cfg(test)]
    pub(super) async fn get_code_actions(&self, uri: &Url, text: &str, range: Range) -> Result<Vec<CodeAction>> {
        self.requested_code_actions(uri, text, range, &[]).await
    }

    pub(super) async fn requested_code_actions(
        &self,
        uri: &Url,
        text: &str,
        range: Range,
        only: &[CodeActionKind],
    ) -> Result<Vec<CodeAction>> {
        // Match whole kind segments before building any edits. An empty
        // list and the root kind both request every supported action.
        let requested = |kind: &CodeActionKind| {
            only.is_empty()
                || only.iter().any(|parent| {
                    let parent = parent.as_str();
                    parent.is_empty()
                        || kind
                            .as_str()
                            .strip_prefix(parent)
                            .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
                })
        };
        let quick_fixes = requested(&CodeActionKind::QUICKFIX);
        let fix_all_kind = CodeActionKind::new("source.fixAll.rumdl");
        let fix_all = requested(&fix_all_kind);
        if !quick_fixes && !fix_all {
            return Ok(Vec::new());
        }
        if !super::reads_as_markdown(uri) || self.should_exclude_uri(uri).await {
            return Ok(Vec::new());
        }
        let document = EditorText::new(text);
        let text = document.text.as_ref();
        let config_guard = self.config.read().await;
        let lsp_config = config_guard.clone();
        drop(config_guard);

        // Resolve configuration for this specific file
        let (file_path, file_config) = self.document_config(uri).await;

        // Merge LSP settings with file config based on configuration_preference
        let rumdl_config = self.merge_lsp_settings(file_config, &lsp_config);

        let mut filtered_rules = rules::enabled_rules(&rumdl_config, &rumdl_config.global);

        if crate::merge_conflict::detect_for_rules(
            text,
            &filtered_rules,
            &rumdl_config,
            super::match_path(uri).as_deref(),
        )
        .is_some()
        {
            return Ok(Vec::new());
        }

        // Apply per-file-ignores filtering
        if let Some(path) = super::match_path(uri) {
            let ignored = rumdl_config.get_ignored_rules_for_file(&path);
            if !ignored.is_empty() {
                filtered_rules.retain(|rule| !crate::config::ignores_rule(&ignored, rule.name()));
            }
        }

        let run = crate::document_run::DocumentRun::new(text, &filtered_rules, &rumdl_config);
        let run = match file_path.as_deref() {
            Some(path) => run.file_path(path),
            None => run,
        };
        match run.analyze_for_actions() {
            // Empty and conflicted documents have no parsed edit context.
            Ok((_, None)) => Ok(Vec::new()),
            Ok((analysis, Some(code))) => {
                let mut warnings = analysis.warnings;
                if analysis.file_index.quarto.is_some()
                    && let Some(path) = file_path.as_deref()
                    && matches!(*self.index_state.read().await, IndexState::Ready)
                {
                    self.workspace_index.read().await.resolve_quarto_fragments(
                        path,
                        &analysis.file_index,
                        &mut warnings,
                    );
                }
                let mut actions = Vec::new();

                if quick_fixes {
                    // Manual reflow also reads the list spacing settings.
                    let action_config = with_inline_overrides(rumdl_config.clone(), text, file_path.as_deref());

                    // A warning may span several lines. Include it even when
                    // the cursor is on a later line of the affected paragraph.
                    let last = last_selected_line(range);
                    let mut selected: Vec<_> = warnings
                        .iter()
                        .filter(|warning| {
                            let lines = warning.covered_lines();
                            lines.start().saturating_sub(1) <= last as usize
                                && lines.end().saturating_sub(1) >= range.start.line as usize
                        })
                        .collect();
                    let member;
                    if let Some((index, warning)) =
                        selected_break_fix(&warnings, &selected, text, range.start.line as usize)
                    {
                        member = warning;
                        selected[index] = &member;
                    }
                    let context = QuickFixContext {
                        config: &action_config,
                        flavor: run.flavor(),
                        code: &code,
                    };
                    actions = quick_fix_actions(&selected, uri, text, Some(&context));
                    document.restore_actions(uri, &mut actions);
                }

                // Fix All always covers the document, even for a cursor request.
                if fix_all && warnings.iter().any(|warning| warning.fix.is_some()) {
                    // "Fix all" applies the fixes `rumdl fmt` applies: a rule's fixes
                    // count when configuration lets it fix (`unfixable`, `fixable`) and
                    // the rule, as this document configures it, is not Unfixable. The
                    // quick fixes above stay available for every warning.
                    let document_rules = rules::rules_reconfigured_by_document_at_path(
                        &filtered_rules,
                        &rumdl_config,
                        crate::utils::bom::strip_bom(text),
                        file_path.as_deref(),
                    );
                    let fixable_warnings: Vec<_> = warnings
                        .iter()
                        .filter(|w| {
                            w.rule_name.as_deref().is_some_and(|name| {
                                crate::fix_coordinator::config_allows_fix(&rumdl_config, name)
                                    && document_rules
                                        .iter()
                                        .chain(&filtered_rules)
                                        .find(|r| r.name() == name)
                                        .is_some_and(|r| r.fix_capability() != FixCapability::Unfixable)
                            })
                        })
                        .cloned()
                        .collect();

                    let total_fixable = fixable_warnings.len();

                    // Public warning fixes address the supplied document, BOM included.
                    let fixed = crate::utils::fix_utils::apply_warning_fixes(text, &fixable_warnings);
                    if let Ok(fixed_content) = fixed
                        && fixed_content != text
                    {
                        let document_end = self.get_end_position(text);

                        let fix_all_action = CodeAction {
                            title: format!("Fix all rumdl issues ({total_fixable} fixable)"),
                            kind: Some(fix_all_kind),
                            diagnostics: Some(Vec::new()),
                            edit: Some(WorkspaceEdit {
                                changes: Some(
                                    [(
                                        uri.clone(),
                                        vec![TextEdit {
                                            range: Range {
                                                start: Position { line: 0, character: 0 },
                                                end: document_end,
                                            },
                                            new_text: document.restore(fixed_content),
                                        }],
                                    )]
                                    .into_iter()
                                    .collect(),
                                ),
                                ..Default::default()
                            }),
                            command: None,
                            is_preferred: Some(true),
                            disabled: None,
                            data: None,
                        };

                        // Insert at the beginning to make it prominent
                        actions.insert(0, fix_all_action);
                    }
                }

                Ok(actions)
            }
            Err(e) => {
                log::error!("Failed to get code actions: {e}");
                Ok(Vec::new())
            }
        }
    }
}

/// The inline config problems in a document, as diagnostics.
///
/// Mirrors what the CLI validates for every file it checks: a directive naming an
/// unknown rule or option, and an inline enable that rule selection leaves with
/// nothing to do. `active_rules` is the set configuration left enabled and
/// `ignored_for_file` the set per-file-ignores then takes away, which together
/// decide the second one. `config` is the one the document is linted with.
fn inline_config_warnings(
    text: &str,
    flavor: crate::config::MarkdownFlavor,
    config: &crate::config::Config,
    active_rules: &std::collections::HashSet<String>,
    ignored_for_file: &std::collections::HashSet<String>,
) -> Vec<crate::rule::LintWarning> {
    // Directives are validated in the text after the byte order mark, so the
    // warnings' lines and columns agree with every other finding.
    let text = crate::utils::bom::strip_bom(text);
    let warnings =
        crate::inline_config::validate_inline_configuration(text, flavor, config, active_rules, ignored_for_file);
    warnings.iter().map(|w| w.to_lint_warning(text)).collect()
}

#[cfg(test)]
#[path = "link_boundaries_tests.rs"]
mod link_boundaries_tests;
