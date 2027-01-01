//! LSP type definitions and utilities for rumdl
//!
//! This module contains LSP-specific types and utilities for rumdl,
//! following the Language Server Protocol specification.

use super::position::{byte_ranges_to_lsp_ranges, char_column_to_utf16, utf16_len};
use crate::config::MarkdownFlavor;
use crate::lint_context::CodeRanges;
use crate::rules::md013_line_length::MD013LineLength;
use serde::{Deserialize, Serialize};
use std::cell::LazyCell;
use std::path::PathBuf;
use tower_lsp::lsp_types::*;

/// State of the workspace index
#[derive(Debug, Clone, PartialEq)]
pub enum IndexState {
    /// Index is being built
    Building {
        /// Progress percentage (0-100)
        progress: f32,
        /// Number of files indexed so far
        files_indexed: usize,
        /// Total number of files to index
        total_files: usize,
    },
    /// Index is ready for use
    Ready,
    /// Index encountered an error
    Error(String),
}

impl Default for IndexState {
    fn default() -> Self {
        Self::Building {
            progress: 0.0,
            files_indexed: 0,
            total_files: 0,
        }
    }
}

/// Messages sent to the background index worker
#[derive(Debug)]
pub enum IndexUpdate {
    /// A file was changed (content included for debouncing)
    FileChanged { path: PathBuf, content: String },
    /// A path stopped being one the index covers, because the file was deleted
    /// or because an ignore or exclude rule began matching it.
    ///
    /// An ignore rule never reaches here for a document an editor holds, which
    /// is answered from its buffer instead. A deletion does: an entry says the
    /// file exists with these anchors, and a link to a file that is gone is a
    /// link to nothing however long the editor keeps showing it.
    FileRemoved { path: PathBuf },
    /// Request a full workspace rescan
    FullRescan,
    /// Shutdown the worker
    Shutdown,
}

/// A request from the background index worker asking the server to publish a
/// document's diagnostics again.
///
/// Cross-file diagnostics are computed from the workspace index, so their
/// answers can change with no editor event to recompute them: the file that
/// changed is a different one, or the change is the initial scan finishing
/// after a document was already opened and linted without it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RelintRequest {
    /// Re-lint this file, if the editor has it open.
    File(PathBuf),
    /// Re-lint every open document, for a change to the index as a whole that
    /// no per-file request describes.
    AllOpen,
}

/// Controls the order in which configuration sources are merged
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ConfigurationPreference {
    /// Editor settings take priority over config files (default)
    #[default]
    EditorFirst,
    /// Config files take priority over editor settings
    FilesystemFirst,
    /// Ignore discovered config files: editor settings apply over the defaults,
    /// or over the config the server was given (`--config`, `configPath`)
    EditorOnly,
}

/// Per-rule settings that can be passed via LSP initialization options
///
/// This struct mirrors the rule-specific settings from Config, allowing
/// editors to configure rules without needing a config file.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct LspRuleSettings {
    /// Global line length for rules that use it
    pub line_length: Option<usize>,
    /// Rules to disable
    pub disable: Option<Vec<String>>,
    /// Rules to enable
    pub enable: Option<Vec<String>>,
    /// Per-rule configuration (e.g., "MD013": { "lineLength": 120 })
    #[serde(flatten)]
    pub rules: std::collections::HashMap<String, serde_json::Value>,
}

/// Configuration for the rumdl LSP server (from initialization options)
///
/// Uses camelCase for all fields per LSP specification.
/// Follows Ruff's LSP configuration pattern for consistency.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct RumdlLspConfig {
    /// Path to rumdl configuration file
    pub config_path: Option<String>,
    /// Enable/disable real-time linting
    pub enable_linting: bool,
    /// Enable/disable auto-fixing on save
    pub enable_auto_fix: bool,
    /// Rules to enable (overrides config file)
    /// If specified, only these rules will be active
    pub enable_rules: Option<Vec<String>>,
    /// Rules to disable (overrides config file)
    pub disable_rules: Option<Vec<String>>,
    /// Controls priority between editor settings and config files
    pub configuration_preference: ConfigurationPreference,
    /// Rule-specific settings passed from the editor
    /// This allows configuring rules like MD013.lineLength directly from editor settings
    pub settings: Option<LspRuleSettings>,
    /// Enable file path and heading anchor completions inside markdown link targets
    /// When true, typing `](` triggers file path suggestions and `#` triggers anchor suggestions
    pub enable_link_completions: bool,
    /// Enable hover preview, go-to-definition, find-references, and rename for markdown links
    /// When false, rumdl will not respond to these requests, avoiding conflicts with other LSPs
    /// that provide the same features (e.g., PKM-focused LSPs)
    pub enable_link_navigation: bool,
    /// Enable the document and workspace symbol providers (the heading outline and
    /// cross-file heading search). When false, rumdl advertises neither symbol
    /// capability and answers neither request, avoiding duplicate heading entries
    /// when another Markdown LSP (e.g. marksman, markdown-oxide) already provides
    /// the outline. Takes effect when the server (re)starts, like the other
    /// capability flags.
    pub enable_symbols: bool,
    /// Content roots for absolute-style link completion (e.g. `/img/01.webp`).
    /// Each entry is an absolute path, or a path relative to the workspace root.
    /// When empty, the workspace root folders are used.
    pub link_completion_content_roots: Vec<String>,
}

impl Default for RumdlLspConfig {
    fn default() -> Self {
        Self {
            config_path: None,
            enable_linting: true,
            enable_auto_fix: false,
            enable_rules: None,
            disable_rules: None,
            configuration_preference: ConfigurationPreference::default(),
            settings: None,
            enable_link_completions: true,
            enable_link_navigation: true,
            enable_symbols: true,
            link_completion_content_roots: Vec::new(),
        }
    }
}

/// Convert rumdl warnings to LSP diagnostics.
///
/// The document text is needed to place the columns: a warning column counts
/// characters and an LSP position counts UTF-16 code units.
pub fn warnings_to_diagnostics(warnings: &[crate::rule::LintWarning], document_text: &str) -> Vec<Diagnostic> {
    let (lines, mark_units) = analysis_lines(document_text);
    warnings
        .iter()
        .map(|warning| diagnostic_in(warning, &lines, mark_units))
        .collect()
}

/// Convert a single rumdl warning to an LSP diagnostic.
///
/// [`warnings_to_diagnostics`] splits the document once for a whole batch;
/// prefer it when converting more than one warning.
pub fn warning_to_diagnostic(warning: &crate::rule::LintWarning, document_text: &str) -> Diagnostic {
    let (lines, mark_units) = analysis_lines(document_text);
    diagnostic_in(warning, &lines, mark_units)
}

/// The lines of the text after its leading byte order mark, which warning columns
/// count from, and the width of that mark in UTF-16 code units. The client counts
/// the mark as a character of the first line.
fn analysis_lines(document_text: &str) -> (Vec<&str>, u32) {
    let mark_units = crate::utils::bom::utf16_len(document_text);
    let mut lines: Vec<_> = document_text.lines().collect();
    if let Some(first) = lines.first_mut() {
        *first = crate::utils::bom::strip_bom(first);
    }
    (lines, mark_units)
}

fn diagnostic_in(warning: &crate::rule::LintWarning, lines: &[&str], mark_units: u32) -> Diagnostic {
    let on_first_line = |line: usize| if line == 0 { mark_units } else { 0 };
    let start_line = warning.line.saturating_sub(1);
    let end_line = warning.end_line.saturating_sub(1);

    let start_position = Position {
        line: start_line as u32,
        character: char_column_to_utf16(lines.get(start_line).copied(), warning.column) + on_first_line(start_line),
    };

    // Use proper range from warning
    let end_position = Position {
        line: end_line as u32,
        character: char_column_to_utf16(lines.get(end_line).copied(), warning.end_column) + on_first_line(end_line),
    };

    let severity = match warning.severity {
        crate::rule::Severity::Error => DiagnosticSeverity::ERROR,
        crate::rule::Severity::Warning => DiagnosticSeverity::WARNING,
        crate::rule::Severity::Info => DiagnosticSeverity::INFORMATION,
    };

    // Only generate documentation URLs for rumdl rule names (MD001, MD007, etc.),
    // not for external tool names (jq, tombi, shellcheck, etc.)
    let code_description = warning.rule_name.as_ref().and_then(|rule_name| {
        let is_rumdl_rule = rule_name.get(..2).is_some_and(|p| p.eq_ignore_ascii_case("MD"))
            && rule_name
                .get(2..)
                .is_some_and(|s| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit()));
        if is_rumdl_rule {
            Url::parse(&format!("https://rumdl.dev/{}/", rule_name.to_lowercase()))
                .ok()
                .map(|href| CodeDescription { href })
        } else {
            None
        }
    });

    Diagnostic {
        range: Range {
            start: start_position,
            end: end_position,
        },
        severity: Some(severity),
        code: warning.rule_name.as_ref().map(|s| NumberOrString::String(s.clone())),
        source: Some("rumdl".to_string()),
        message: warning.message.clone(),
        related_information: None,
        tags: None,
        code_description,
        data: None,
    }
}

/// Create quick fixes for one warning using the same conversion as a request.
pub fn warning_to_code_actions(warning: &crate::rule::LintWarning, uri: &Url, document_text: &str) -> Vec<CodeAction> {
    quick_fix_actions(&[warning], uri, document_text, None)
}

/// Resolve all edit positions in one pass over the document. An invalid range
/// suppresses only the fix that contains it, including its other edits.
fn edit_ranges(
    warnings: &[&crate::rule::LintWarning],
    text: &str,
) -> std::collections::HashMap<std::ops::Range<usize>, Range> {
    let offsets: Vec<_> = warnings
        .iter()
        .filter_map(|warning| warning.fix.as_ref())
        .flat_map(|fix| std::iter::once(fix).chain(&fix.additional_edits))
        .map(|edit| edit.range.clone())
        .filter(|range| {
            if range.start > range.end || range.end > text.len() {
                log::warn!(
                    "Failed to convert byte range {range:?} to LSP range for text of length {}",
                    text.len()
                );
                return false;
            }
            true
        })
        .collect();
    let Some(positions) = byte_ranges_to_lsp_ranges(text, &offsets) else {
        return std::collections::HashMap::new();
    };
    offsets.into_iter().zip(positions).collect()
}

pub(super) struct QuickFixContext<'a> {
    pub config: &'a crate::config::Config,
    pub flavor: MarkdownFlavor,
    pub code: &'a CodeRanges,
}

/// Build the quick fixes in warning order, sharing the document's line table
/// and edit positions across all diagnostics in the requested range.
pub(super) fn quick_fix_actions(
    warnings: &[&crate::rule::LintWarning],
    uri: &Url,
    document_text: &str,
    context: Option<&QuickFixContext<'_>>,
) -> Vec<CodeAction> {
    let mut actions = Vec::new();
    if warnings.is_empty() {
        return actions;
    }
    let text = crate::utils::bom::strip_bom(document_text);
    // Match paragraph selection even when another mark precedes the delimiter.
    let metadata_lines = front_matter_end(text).unwrap_or(0);
    let positions = edit_ranges(warnings, document_text);
    let line_table = LazyCell::new(|| analysis_lines(document_text));
    let flavor = context.map_or(MarkdownFlavor::Standard, |ctx| ctx.flavor);
    let code_lines = LazyCell::new(|| {
        let fallback;
        let code = if let Some(ctx) = context {
            ctx.code
        } else {
            fallback = crate::lint_context::code_ranges(text, flavor);
            &fallback
        };
        code_line_ends(text, code)
    });
    let body_code_lines = LazyCell::new(|| body_code_line_ends(text, metadata_lines, flavor));
    let mut reflows = None;
    for (index, warning) in warnings.iter().enumerate() {
        // A warning without an applicable action needs neither a diagnostic
        // nor a scan of the document to find its lines.
        let diagnostic = LazyCell::new(|| diagnostic_in(warning, &line_table.0, line_table.1));
        let action = |title, edits, preferred| CodeAction {
            title,
            kind: Some(CodeActionKind::QUICKFIX),
            diagnostics: Some(vec![diagnostic.clone()]),
            edit: Some(WorkspaceEdit {
                changes: Some([(uri.clone(), edits)].into()),
                ..Default::default()
            }),
            is_preferred: Some(preferred),
            ..Default::default()
        };

        if let Some(fix) = &warning.fix {
            let edits: Option<Vec<_>> = std::iter::once(fix)
                .chain(&fix.additional_edits)
                .map(|edit| {
                    Some(TextEdit {
                        range: *positions.get(&edit.range)?,
                        new_text: edit.replacement.to_string(),
                    })
                })
                .collect();
            if let Some(edits) = edits {
                let title = if warning.rule_name.as_deref() == Some("MD009") && edits.len() > 1 {
                    format!(
                        "Apply {} hard break and trailing whitespace fixes together",
                        edits.len()
                    )
                } else {
                    format!("Fix: {}", warning.message)
                };
                actions.push(action(title, edits, true));
            }
            if warning.rule_name.as_deref() == Some("MD034")
                && let Some(&range) = positions.get(&fix.range)
                && let Some(edit) = convert_to_link_edit(&fix.replacement, range)
            {
                actions.push(action("Convert to markdown link".to_string(), vec![edit], false));
            }
        }

        // Reflow and HTML suppression comments can change front matter data.
        if warning.line <= metadata_lines {
            continue;
        }
        let Some(rule_id) = warning.rule_name.as_deref() else {
            continue;
        };
        if rule_id == "MD013" && warning.fix.is_none() {
            let groups = reflows
                .get_or_insert_with(|| ReflowEdits::new(document_text, &line_table.0).grouped(warnings, context));
            if let Some((edit, others)) = groups.remove(&index) {
                let mut reflow = action("Reflow paragraph".to_string(), vec![edit], false);
                reflow.diagnostics.get_or_insert_default().extend(
                    others
                        .into_iter()
                        .map(|i| diagnostic_in(warnings[i], &line_table.0, line_table.1)),
                );
                actions.push(reflow);
            }
        }
        let line = warning.line - 1;
        if code_lines.get(line) == Some(&true) || body_code_lines.get(line - metadata_lines) == Some(&true) {
            continue;
        }
        if let Some((title, edit)) = ignore_line_edit(rule_id, line, &line_table.0, line_table.1) {
            actions.push(action(title, vec![edit], false));
        }
    }
    actions
}

fn front_matter_end(text: &str) -> Option<usize> {
    crate::rules::front_matter_utils::FrontMatterUtils::front_matter_boundary(crate::utils::bom::strip_bom(text))
        .map(|(_, end)| end)
}

/// Document data shared by manual MD013 edits in one code action request.
struct ReflowEdits<'a> {
    original: &'a str,
    lines: &'a [&'a str],
    starts: Vec<usize>,
    endings: crate::utils::NormalizedLineEndingMap,
    mark_units: u32,
}

impl<'a> ReflowEdits<'a> {
    fn new(original: &'a str, lines: &'a [&'a str]) -> Self {
        // The shared lines omit CRLF and LF alike. Count one byte per break
        // and keep the mark to address the normalized line ending map.
        let starts = lines
            .iter()
            .scan(crate::utils::bom::bom_len(original), |offset, line| {
                let start = *offset;
                *offset += line.len() + 1;
                Some(start)
            })
            .collect();
        Self {
            original,
            lines,
            starts,
            endings: crate::utils::NormalizedLineEndingMap::new(original),
            mark_units: crate::utils::bom::utf16_len(original),
        }
    }

    /// Plan in source order but emit at each group's first requested warning.
    /// Only group forward: after a hard break, a lazy quote continuation
    /// can select a different paragraph overlapping the preceding quote.
    fn grouped(
        &self,
        warnings: &[&crate::rule::LintWarning],
        context: Option<&QuickFixContext<'_>>,
    ) -> std::collections::HashMap<usize, (TextEdit, Vec<usize>)> {
        use crate::utils::text_reflow::{ReflowOptions, ReflowSource, reflow_paragraph_in_lines};

        // Callers converting a standalone warning have no document config.
        // Never consult their fallback for a configured document.
        let standalone = context.is_none().then(|| {
            ReflowSource::new(
                crate::utils::bom::strip_bom(self.original),
                self.lines,
                MarkdownFlavor::Standard,
            )
        });
        let (plans, eligible) = context.map_or_default(|ctx| {
            let selected = warnings
                .iter()
                .filter(|w| w.rule_name.as_deref() == Some("MD013") && w.fix.is_none())
                .map(|w| w.line)
                .collect();
            self.document_plans(ctx, &selected)
        });
        let mut plans = plans.into_iter().peekable();
        let mut candidates: Vec<_> = warnings
            .iter()
            .enumerate()
            .filter(|(_, w)| {
                w.rule_name.as_deref() == Some("MD013")
                    && w.fix.is_none()
                    && (standalone.is_some() || eligible.contains(&w.line))
            })
            .map(|(i, w)| {
                let width = standalone
                    .as_ref()
                    .map(|_| extract_line_length_from_message(&w.message).unwrap_or(80));
                (width, w.line, i)
            })
            .collect();
        candidates.sort_unstable();
        let mut groups = std::collections::HashMap::new();
        let mut pending = candidates.into_iter().peekable();
        while let Some((width, line, index)) = pending.next() {
            let paragraph = if let (Some(source), Some(line_length)) = (&standalone, width) {
                let options = ReflowOptions {
                    line_length,
                    ..Default::default()
                };
                let Some(plan) = reflow_paragraph_in_lines(source, line, &options) else {
                    continue;
                };
                plan
            } else {
                while plans.next_if(|p| p.lines.end < line).is_some() {}
                let Some(plan) = plans.next_if(|p| p.lines.start < line) else {
                    continue;
                };
                plan
            };
            let last_line = paragraph.lines.end;
            let mut selected = vec![index];
            while let Some((_, _, i)) = pending.next_if(|&(limit, line, _)| limit == width && line <= last_line) {
                selected.push(i);
            }
            let Some(edit) = self.edit(paragraph) else {
                continue;
            };
            selected.sort_unstable();
            let first = selected.remove(0);
            groups.insert(first, (edit, selected));
        }
        groups
    }

    /// Map the rule's whole-line edits back to the selected diagnostics.
    /// Drop unchanged lines at both ends so a hard break can bound the edit
    /// without wrapping the selected segment a second time.
    fn document_plans(
        &self,
        ctx: &QuickFixContext<'_>,
        selected: &std::collections::HashSet<usize>,
    ) -> (
        Vec<crate::utils::text_reflow::ReflowPlan>,
        std::collections::HashSet<usize>,
    ) {
        let body = crate::utils::bom::strip_bom(self.original);
        let text = crate::utils::normalize_line_ending(body, crate::utils::LineEnding::Lf);
        let mark = crate::utils::bom::bom_len(self.original);
        let metadata = front_matter_end(body).unwrap_or(0);
        let mut plans = Vec::new();
        let (fixes, eligible) = MD013LineLength::manual_reflow(ctx.config, ctx.flavor, &text, selected);
        for fix in fixes {
            let Ok(mut start) = self.starts.binary_search(&(mark + fix.range.start)) else {
                continue;
            };
            if !fix.additional_edits.is_empty() || start < metadata {
                continue;
            }
            // A TOML or JSON closing delimiter touches the paragraph if
            // there is no intervening blank line.
            if start == metadata && metadata > 0 && matches!(self.lines[start - 1].trim(), "+++" | "}") {
                continue;
            }
            let mut source = &text[fix.range];
            let mut replacement = fix.replacement.as_str();
            // Ordinary prose actions address the entire paragraph, including
            // any line that already happens to fit the proposed layout.
            let quote_break =
                source.trim_start().starts_with('>') && source.lines().any(crate::utils::text_reflow::has_hard_break);
            let mut end = start + source.lines().count();
            while (quote_break || !eligible.contains(&(start + 1)))
                && let Some(line) = source.split_inclusive('\n').next()
                && line.ends_with('\n')
                && replacement.starts_with(line)
            {
                source = &source[line.len()..];
                replacement = &replacement[line.len()..];
                start += 1;
            }
            while (quote_break || !eligible.contains(&end))
                && let Some(line) = source.split_inclusive('\n').next_back()
                && replacement.ends_with(line)
                && replacement[..replacement.len() - line.len()].ends_with('\n')
            {
                source = &source[..source.len() - line.len()];
                replacement = &replacement[..replacement.len() - line.len()];
                end -= 1;
            }
            if !source.is_empty() && source != replacement && eligible.contains(&(start + 1)) && eligible.contains(&end)
            {
                plans.push(crate::utils::text_reflow::ReflowPlan {
                    lines: start..end,
                    text: Some(replacement.to_owned()),
                });
            }
        }
        (plans, eligible)
    }

    fn edit(&self, paragraph: crate::utils::text_reflow::ReflowPlan) -> Option<TextEdit> {
        let text = paragraph.text?;
        let span = paragraph.lines;
        let start = Position::new(span.start as u32, if span.start == 0 { self.mark_units } else { 0 });
        let end = if span.end == self.lines.len() && !self.original.ends_with('\n') {
            let last = span.end - 1;
            let mark = if last == 0 { self.mark_units } else { 0 };
            Position::new(last as u32, utf16_len(self.lines[last]) + mark)
        } else {
            Position::new(span.end as u32, 0)
        };
        Some(TextEdit {
            range: Range::new(start, end),
            new_text: self
                .endings
                .original_text_at(&text, self.starts[span.start])
                .into_owned(),
        })
    }
}

/// Extract line length limit from MD013 warning message
/// Message format: "Line length X exceeds Y characters"
fn extract_line_length_from_message(message: &str) -> Option<usize> {
    // Find "exceeds" in the message
    let exceeds_idx = message.find("exceeds")?;
    let after_exceeds = &message[exceeds_idx + 7..]; // Skip "exceeds"

    // Find the number after "exceeds"
    let num_str = after_exceeds.split_whitespace().next()?;

    num_str.parse::<usize>().ok()
}

/// Create a "convert to markdown link" action for MD034 bare URL warnings
/// This provides an alternative to the default angle bracket fix, allowing users
/// to create proper markdown links with descriptive text
fn convert_to_link_edit(replacement: &str, range: Range) -> Option<TextEdit> {
    let url = extract_url_from_fix_replacement(replacement)?;

    // Create markdown link with the domain as link text
    // The user can then edit the link text manually
    // Note: LSP WorkspaceEdit doesn't support snippet placeholders like ${1:text}
    // so we just use the domain as default text that user can select and replace
    let link_text = extract_domain_for_placeholder(url);
    let destination = link_destination(url);
    let new_text = format!("[{link_text}]({destination})");

    Some(TextEdit { range, new_text })
}

/// Extract URL/email from MD034 fix replacement
/// MD034 fix format: "<https://example.com>" or "<user@example.com>"
///
/// Returns `None` for any other shape, which is what suppresses this action under
/// MDX: there MD034 already fixes to `[url](url)`, because the angle-bracket
/// autolink is a JSX parse error. Offering to "convert to a markdown link" a fix
/// that is one would produce a nested, broken edit, so no action is the right
/// outcome rather than an accident of parsing.
fn extract_url_from_fix_replacement(replacement: &str) -> Option<&str> {
    // Remove angle brackets that MD034's fix adds
    let trimmed = replacement.trim();
    if trimmed.starts_with('<') && trimmed.ends_with('>') {
        Some(&trimmed[1..trimmed.len() - 1])
    } else {
        None
    }
}

/// Whether an MD034 target is a bare email address rather than a URI.
///
/// `EMAIL_PATTERN` admits no colon in the local part or the domain, so a colon means
/// the target already carries a scheme and merely happens to contain an `@`:
/// `https://user@example.com`, and `xmpp:user@example.com`, which MD034 does emit.
fn is_bare_email(url: &str) -> bool {
    url.contains('@') && !url.contains(':')
}

/// Build the link destination for an MD034 target.
///
/// An email autolink carries an implicit `mailto:` scheme but a link destination does
/// not, so `[a@b.com](a@b.com)` is a relative link to a file named `a@b.com`. Converting
/// the autolink has to write the scheme out, which is what MD034's own MDX fix does.
fn link_destination(url: &str) -> std::borrow::Cow<'_, str> {
    if is_bare_email(url) {
        std::borrow::Cow::Owned(format!("mailto:{url}"))
    } else {
        std::borrow::Cow::Borrowed(url)
    }
}

/// Extract a smart placeholder from a URL for the link text
/// For `"https://example.com/path"` returns `"example.com"`
/// For `"user@example.com"` returns `"user@example.com"`
fn extract_domain_for_placeholder(url: &str) -> &str {
    // For email addresses, use the whole email
    if is_bare_email(url) {
        return url;
    }

    // For URLs, extract the domain
    url.split("://").nth(1).and_then(|s| s.split('/').next()).unwrap_or(url)
}

/// A literal marker in metadata or a Kramdown extension can hide actual
/// code from the full parse. Check the Markdown body under the same flavor
/// so MkDocs admonitions and MyST notes still accept directives in prose.
fn body_code_line_ends(text: &str, metadata_lines: usize, flavor: MarkdownFlavor) -> Vec<bool> {
    if metadata_lines == 0 && !flavor.supports_kramdown_syntax() {
        return Vec::new();
    }
    let start = text
        .split_inclusive('\n')
        .take(metadata_lines)
        .map(str::len)
        .sum::<usize>();
    let body = &text[start..];
    // Plain text without a backtick, fence or code indentation needs no
    // second reading, even in a document with front matter.
    if !body.contains(['`', '\t']) && !body.contains("~~~") && !body.contains("    ") {
        return Vec::new();
    }
    let masked;
    let input = if flavor.supports_kramdown_syntax() && body.contains("{::") {
        (masked, _) = crate::lint_context::LintContext::kramdown_reflow_input(body);
        masked.as_str()
    } else if start > 0 {
        body
    } else {
        return Vec::new();
    };
    code_line_ends(input, &crate::lint_context::code_ranges(input, flavor))
}

/// A comment in code is literal text. Appending to the opening fence
/// changes its info string and appending to the closing fence invalidates it.
fn code_line_ends(text: &str, code: &CodeRanges) -> Vec<bool> {
    let without_math = if text.contains('$') {
        crate::utils::parser_options::code_span_ranges_without_math(text)
    } else {
        Vec::new()
    };
    if code.blocks.is_empty() && code.spans.is_empty() && without_math.is_empty() {
        return Vec::new();
    }
    let breaks: Vec<_> = memchr::memchr_iter(b'\n', text.as_bytes()).collect();
    let line_at = |byte| breaks.partition_point(|&offset| offset < byte);
    let mut protected = vec![false; breaks.len() + 1];
    for &(start, end) in &code.blocks {
        if start < end {
            protected[line_at(start)..=line_at(end - 1)].fill(true);
        }
    }
    // The insertion point is outside the backticks on the closing line.
    for &(start, end) in code.spans.iter().chain(&without_math) {
        if start < end {
            protected[line_at(start)..line_at(end - 1)].fill(true);
        }
    }
    protected
}

/// Append a disable comment at the end of the editor line.
fn ignore_line_edit(rule_id: &str, warning_line: usize, lines: &[&str], mark_units: u32) -> Option<(String, TextEdit)> {
    let line_content = lines.get(warning_line)?;

    // Check if this line already has a rumdl-disable-line comment
    if line_content.contains("rumdl-disable-line") || line_content.contains("markdownlint-disable-line") {
        // Don't offer the action if the line already has a disable comment
        return None;
    }

    // Calculate position at end of line
    let line_end = Position {
        line: warning_line as u32,
        character: utf16_len(line_content) + if warning_line == 0 { mark_units } else { 0 },
    };

    // A readable name says what the rule checks, so the comment left behind
    // explains itself without a lookup. Both spellings are accepted wherever a
    // rule is named, and the ID stands in for a rule the registry has no name for.
    let rule_label = crate::config::primary_alias(rule_id).unwrap_or(rule_id);
    let comment = format!(" <!-- rumdl-disable-line {rule_label} -->");

    let edit = TextEdit {
        range: Range {
            start: line_end,
            end: line_end,
        },
        new_text: comment,
    };

    let title = if rule_label == rule_id {
        format!("Ignore {rule_id} for this line")
    } else {
        format!("Ignore {rule_label} ({rule_id}) for this line")
    };

    Some((title, edit))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rule::{Fix, LintWarning, Severity};

    fn ignore_action(warning: &LintWarning, uri: &Url, text: &str) -> Option<CodeAction> {
        warning_to_code_actions(warning, uri, text)
            .into_iter()
            .find(|action| action.title.starts_with("Ignore "))
    }

    fn reflow_action(warning: &LintWarning, uri: &Url, text: &str) -> Option<CodeAction> {
        warning_to_code_actions(warning, uri, text)
            .into_iter()
            .find(|action| action.title == "Reflow paragraph")
    }

    #[test]
    fn test_rumdl_lsp_config_default() {
        let config = RumdlLspConfig::default();
        assert_eq!(config.config_path, None);
        assert!(config.enable_linting);
        assert!(!config.enable_auto_fix);
    }

    #[test]
    fn test_rumdl_lsp_config_serialization() {
        let config = RumdlLspConfig {
            config_path: Some("/path/to/config.toml".to_string()),
            enable_linting: false,
            enable_auto_fix: true,
            enable_rules: None,
            disable_rules: None,
            configuration_preference: ConfigurationPreference::EditorFirst,
            settings: None,
            enable_link_completions: true,
            enable_link_navigation: true,
            enable_symbols: true,
            link_completion_content_roots: Vec::new(),
        };

        // Test serialization (uses camelCase)
        let json = serde_json::to_string(&config).unwrap();
        assert!(json.contains("\"configPath\":\"/path/to/config.toml\""));
        assert!(json.contains("\"enableLinting\":false"));
        assert!(json.contains("\"enableAutoFix\":true"));

        // Test deserialization
        let deserialized: RumdlLspConfig = serde_json::from_str(&json).unwrap();
        assert_eq!(deserialized.config_path, config.config_path);
        assert_eq!(deserialized.enable_linting, config.enable_linting);
        assert_eq!(deserialized.enable_auto_fix, config.enable_auto_fix);
    }

    #[test]
    fn test_warning_to_diagnostic_basic() {
        let warning = LintWarning {
            line: 5,
            column: 10,
            end_line: 5,
            end_column: 15,
            rule_name: Some("MD001".to_string()),
            message: "Test warning message".to_string(),
            severity: Severity::Warning,
            fix: None,
        };

        let diagnostic = warning_to_diagnostic(&warning, "one\ntwo\nthree\nfour\nfive: a longer line\n");

        assert_eq!(diagnostic.range.start.line, 4); // 0-indexed
        assert_eq!(diagnostic.range.start.character, 9); // 0-indexed
        assert_eq!(diagnostic.range.end.line, 4);
        assert_eq!(diagnostic.range.end.character, 14);
        assert_eq!(diagnostic.severity, Some(DiagnosticSeverity::WARNING));
        assert_eq!(diagnostic.source, Some("rumdl".to_string()));
        assert_eq!(diagnostic.message, "Test warning message");
        assert_eq!(diagnostic.code, Some(NumberOrString::String("MD001".to_string())));
    }

    #[test]
    fn test_warning_to_diagnostic_error_severity() {
        let warning = LintWarning {
            line: 1,
            column: 1,
            end_line: 1,
            end_column: 5,
            rule_name: Some("MD002".to_string()),
            message: "Error message".to_string(),
            severity: Severity::Error,
            fix: None,
        };

        let diagnostic = warning_to_diagnostic(&warning, "a line of text\n");
        assert_eq!(diagnostic.severity, Some(DiagnosticSeverity::ERROR));
    }

    #[test]
    fn test_warning_to_diagnostic_no_rule_name() {
        let warning = LintWarning {
            line: 1,
            column: 1,
            end_line: 1,
            end_column: 5,
            rule_name: None,
            message: "Generic warning".to_string(),
            severity: Severity::Warning,
            fix: None,
        };

        let diagnostic = warning_to_diagnostic(&warning, "a line of text\n");
        assert_eq!(diagnostic.code, None);
        assert!(diagnostic.code_description.is_none());
    }

    #[test]
    fn test_warning_to_diagnostic_edge_cases() {
        // Test with 0 line/column (should saturate to 0)
        let warning = LintWarning {
            line: 0,
            column: 0,
            end_line: 0,
            end_column: 0,
            rule_name: Some("MD001".to_string()),
            message: "Edge case".to_string(),
            severity: Severity::Warning,
            fix: None,
        };

        let diagnostic = warning_to_diagnostic(&warning, "a line of text\n");
        assert_eq!(diagnostic.range.start.line, 0);
        assert_eq!(diagnostic.range.start.character, 0);
    }

    #[test]
    fn a_diagnostic_column_after_a_non_bmp_codepoint_counts_both_code_units() {
        // U+1F389 PARTY POPPER is one character to the linter and two UTF-16
        // code units to the client, so the word behind it sits one position
        // further right than its column.
        let text = "🎉 badword here\n";
        let warning = LintWarning {
            line: 1,
            column: 3,
            end_line: 1,
            end_column: 10,
            rule_name: Some("MD001".to_string()),
            message: "Test".to_string(),
            severity: Severity::Warning,
            fix: None,
        };

        let diagnostic = warning_to_diagnostic(&warning, text);
        assert_eq!(diagnostic.range.start.character, 3);
        assert_eq!(diagnostic.range.end.character, 10);
    }

    #[test]
    fn a_batch_of_diagnostics_places_each_column_on_its_own_line() {
        let text = "🎉 first\nplain second\n";
        let warning_of = |line: usize, column: usize| LintWarning {
            line,
            column,
            end_line: line,
            end_column: column + 1,
            rule_name: Some("MD001".to_string()),
            message: "Test".to_string(),
            severity: Severity::Warning,
            fix: None,
        };

        let diagnostics = warnings_to_diagnostics(&[warning_of(1, 3), warning_of(2, 3)], text);
        assert_eq!(diagnostics[0].range.start.character, 3);
        assert_eq!(diagnostics[1].range.start.character, 2);
    }

    #[test]
    fn first_line_diagnostics_count_the_byte_order_mark_the_client_holds() {
        let text = "\u{feff}# Title\nsecond\n";
        let warning_of = |line: usize, column: usize| LintWarning {
            line,
            column,
            end_line: line,
            end_column: column + 2,
            rule_name: Some("MD001".to_string()),
            message: "Test".to_string(),
            severity: Severity::Warning,
            fix: None,
        };
        // Columns count from the text after the mark; the client's first line
        // starts with the mark, so line 1 moves right by one code unit.
        let single = warning_to_diagnostic(&warning_of(1, 3), text);
        assert_eq!((single.range.start.character, single.range.end.character), (3, 5));
        let batch = warnings_to_diagnostics(&[warning_of(1, 3), warning_of(2, 3)], text);
        assert_eq!((batch[0].range.start.character, batch[0].range.end.character), (3, 5));
        assert_eq!((batch[1].range.start.character, batch[1].range.end.character), (2, 4));
        // The same document without a mark is unchanged.
        let plain = warning_to_diagnostic(&warning_of(1, 3), "# Title\nsecond\n");
        assert_eq!(plain.range.start.character, 2);
    }

    #[test]
    fn a_fix_edit_behind_a_byte_order_mark_addresses_the_clients_text() {
        let text = "\u{feff}#Title\n\nbody\n";
        // The supplied text includes the mark; the space goes after its three bytes and the hash.
        let warning = LintWarning {
            line: 1,
            column: 2,
            end_line: 1,
            end_column: 2,
            rule_name: Some("MD018".to_string()),
            message: "No space after # in heading".to_string(),
            severity: Severity::Warning,
            fix: Some(crate::rule::Fix::new(4..4, " ".to_string())),
        };
        let uri = Url::parse("file:///t.md").unwrap();
        let actions = warning_to_code_actions(&warning, &uri, text);
        let edit = actions
            .iter()
            .find_map(|action| action.edit.as_ref())
            .and_then(|edit| edit.changes.as_ref())
            .and_then(|changes| changes.get(&uri))
            .map(|edits| edits[0].clone())
            .expect("a fix edit");
        // After the mark (1 unit) and the '#' (1 unit).
        assert_eq!((edit.range.start.line, edit.range.start.character), (0, 2));
        assert_eq!((edit.range.end.line, edit.range.end.character), (0, 2));
    }

    #[test]
    fn an_ignore_line_action_appends_after_the_last_code_unit_of_the_line() {
        let text = "🎉 needs an ignore\n";
        let warning = LintWarning {
            line: 1,
            column: 1,
            end_line: 1,
            end_column: 2,
            rule_name: Some("MD001".to_string()),
            message: "Test".to_string(),
            severity: Severity::Warning,
            fix: None,
        };

        let uri = Url::parse("file:///test.md").unwrap();
        let action = warning_to_code_actions(&warning, &uri, text)
            .into_iter()
            .find(|action| action.title.contains("Ignore"))
            .expect("an ignore-line action");
        let edits = action.edit.unwrap().changes.unwrap().remove(&uri).unwrap();
        // 17 characters, of which the emoji contributes two code units and
        // four bytes.
        assert_eq!(edits[0].range.start, Position { line: 0, character: 18 });
    }

    #[test]
    fn test_warning_to_code_action_with_fix() {
        let warning = LintWarning {
            line: 1,
            column: 1,
            end_line: 1,
            end_column: 5,
            rule_name: Some("MD001".to_string()),
            message: "Missing space".to_string(),
            severity: Severity::Warning,
            fix: Some(Fix::new(0..5, "Fixed".to_string())),
        };

        let uri = Url::parse("file:///test.md").unwrap();
        let document_text = "Hello World";

        let actions = warning_to_code_actions(&warning, &uri, document_text);
        assert!(!actions.is_empty());
        let action = &actions[0]; // First action is the fix

        assert_eq!(action.title, "Fix: Missing space");
        assert_eq!(action.kind, Some(CodeActionKind::QUICKFIX));
        assert_eq!(action.is_preferred, Some(true));

        let changes = action.edit.as_ref().unwrap().changes.as_ref().unwrap();
        let edits = &changes[&uri];
        assert_eq!(edits.len(), 1);
        assert_eq!(edits[0].new_text, "Fixed");
    }

    #[test]
    fn test_warning_to_code_action_no_fix() {
        let warning = LintWarning {
            line: 1,
            column: 1,
            end_line: 1,
            end_column: 5,
            rule_name: Some("MD001".to_string()),
            message: "No fix available".to_string(),
            severity: Severity::Warning,
            fix: None,
        };

        let uri = Url::parse("file:///test.md").unwrap();
        let document_text = "Hello World";

        let actions = warning_to_code_actions(&warning, &uri, document_text);
        // Should have ignore actions but no fix action (fix actions have is_preferred = true)
        assert!(actions.iter().all(|a| a.is_preferred != Some(true)));
    }

    #[test]
    fn reflow_keeps_overlapping_quote_edits_and_distinct_widths_separate() {
        let uri = Url::parse("untitled:lazy-quote.md").unwrap();
        let text = "> The first line is long enough to wrap.\nA lazy continuation with a hard break.  \nLast line of prose that also needs wrapping.\n";
        let warning = |line, width: usize| LintWarning {
            line,
            column: width + 1,
            end_line: line,
            end_column: 38,
            rule_name: Some("MD013".into()),
            message: format!("Line length 37 exceeds {width} characters"),
            severity: Severity::Warning,
            fix: None,
        };
        let first = warning(1, 25);
        let lazy = warning(2, 25);
        let last = warning(3, 25);
        let narrow = warning(1, 15);
        // The last line selects lines 2-3, but line 2 belongs with the quote.
        let actions = quick_fix_actions(&[&last, &lazy, &narrow, &first], &uri, text, None);
        let reflows: Vec<_> = actions.iter().filter(|a| a.title == "Reflow paragraph").collect();
        assert_eq!(reflows.len(), 3);
        for (action, warning) in reflows.iter().zip([&last, &lazy, &narrow]) {
            assert_eq!(action.edit, reflow_action(warning, &uri, text).unwrap().edit);
        }
        assert_ne!(reflows[1].edit, reflows[2].edit);
        assert_eq!(
            reflows[1].diagnostics.as_deref().unwrap(),
            [warning_to_diagnostic(&lazy, text), warning_to_diagnostic(&first, text)]
        );
    }

    #[test]
    fn bom_reflow_edits_preserve_first_line_positions_and_line_endings() {
        let warning = LintWarning {
            line: 1,
            column: 1,
            end_line: 1,
            end_column: 100,
            rule_name: Some("MD013".into()),
            message: "Line length 95 exceeds 40 characters".into(),
            severity: Severity::Warning,
            fix: None,
        };
        let uri = Url::parse("file:///test.md").unwrap();
        for ending in ["\n", "\r\n"] {
            let plain = format!(
                "This paragraph is long enough that it needs to wrap onto several short lines without losing any of its words.{ending}"
            );
            let marked = format!("\u{feff}{plain}");
            let edit = |text: &str| {
                let action = reflow_action(&warning, &uri, text).expect("reflow action");
                action.edit.unwrap().changes.unwrap().remove(&uri).unwrap().remove(0)
            };
            let (plain_edit, marked_edit) = (edit(&plain), edit(&marked));
            assert_eq!(marked_edit.range.start.character, plain_edit.range.start.character + 1);
            assert_eq!(marked_edit.range.start.line, 0);
            assert_eq!(marked_edit.range.end.line, plain_edit.range.end.line);
            let shift = u32::from(plain_edit.range.end.line == 0);
            assert_eq!(marked_edit.range.end.character, plain_edit.range.end.character + shift);
            assert_eq!(marked_edit.new_text, plain_edit.new_text);
            assert!(marked_edit.new_text.contains(ending));
            if ending == "\r\n" {
                assert!(!marked_edit.new_text.replace("\r\n", "").contains('\n'));
            }
        }
    }

    #[test]
    fn reflow_ends_at_the_utf16_column_of_an_unterminated_last_line() {
        let uri = Url::parse("untitled:marked.md").unwrap();
        let warning = LintWarning {
            line: 1,
            column: 41,
            end_line: 1,
            end_column: 52,
            rule_name: Some("MD013".into()),
            message: "Line length 51 exceeds 40 characters".into(),
            severity: Severity::Warning,
            fix: None,
        };
        let text = format!("\u{feff}{}🎉", "word ".repeat(10));
        let action = reflow_action(&warning, &uri, &text).unwrap();
        let edit = &action.edit.as_ref().unwrap().changes.as_ref().unwrap()[&uri][0];
        assert_eq!(edit.range, Range::new(Position::new(0, 1), Position::new(0, 53)));
        assert!(edit.new_text.contains('\n') && edit.new_text.ends_with('🎉'));
    }

    #[test]
    fn reflow_does_not_rewrite_front_matter_after_a_second_byte_order_mark() {
        let uri = Url::parse("untitled:marked.md").unwrap();
        let text = format!("\u{feff}\u{feff}---\nkey: {}\n---\n", "word ".repeat(22));
        let warning = LintWarning {
            line: 2,
            column: 81,
            end_line: 2,
            end_column: 116,
            rule_name: Some("MD013".into()),
            message: "Line length 115 exceeds 80 characters".into(),
            severity: Severity::Warning,
            fix: None,
        };
        assert!(reflow_action(&warning, &uri, &text).is_none());
    }

    #[test]
    fn empty_action_performance_is_independent_of_body_size() {
        let uri = Url::parse("untitled:metadata.md").unwrap();
        let warning = LintWarning {
            line: 1,
            column: 1,
            end_line: 1,
            end_column: 4,
            rule_name: Some("MD072".into()),
            message: "Missing required key".into(),
            severity: Severity::Warning,
            fix: None,
        };
        let time = |warning: &LintWarning, prefix: &str, count| {
            let text = format!("{prefix}{}", "body\n".repeat(count));
            let mut fastest = std::time::Duration::MAX;
            for _ in 0..5 {
                let start = std::time::Instant::now();
                for _ in 0..10 {
                    assert!(warning_to_code_actions(warning, &uri, &text).is_empty());
                }
                fastest = fastest.min(start.elapsed());
            }
            fastest
        };
        let metadata = "---\ndate: 2026-01-01\n---\n";
        let invalid = LintWarning {
            fix: Some(Fix::new(900_000..900_001, String::new())),
            ..warning.clone()
        };
        let unnamed = LintWarning {
            rule_name: None,
            ..warning.clone()
        };
        for (warning, prefix) in [(&warning, metadata), (&unnamed, "Hello\n"), (&invalid, metadata)] {
            let short = time(warning, prefix, 1000);
            let long = time(warning, prefix, 100_000);
            assert!(
                long < short * 8,
                "Empty actions for {warning:?} took {short:?} and {long:?}"
            );
        }
    }

    #[test]
    fn frontmatter_never_offers_markdown_reflow_or_ignore_comments() {
        let uri = Url::parse("file:///test.md").unwrap();
        let paragraph = "This paragraph is deliberately much longer than forty characters.";
        for (delimiter, field) in [
            (
                "---",
                "description: This description is deliberately much longer than forty characters.",
            ),
            (
                "+++",
                "description = \"This description is deliberately much longer than forty characters.\"",
            ),
        ] {
            for ending in ["\n", "\r\n"] {
                for bom in ["", "\u{feff}", "\u{feff}\u{feff}"] {
                    let content = format!(
                        "{bom}{delimiter}{ending}{field}{ending}{delimiter}{ending}{ending}{paragraph}{ending}"
                    );
                    let warning = LintWarning {
                        line: 2,
                        column: 41,
                        end_line: 2,
                        end_column: field.len() + 1,
                        rule_name: Some("MD013".into()),
                        message: "Line length 80 exceeds 40 characters".into(),
                        severity: Severity::Warning,
                        fix: None,
                    };
                    let actions = warning_to_code_actions(&warning, &uri, &content);
                    assert!(actions.is_empty(), "front matter offered unsafe actions: {actions:?}");
                    let prose_warning = LintWarning {
                        line: 5,
                        end_line: 5,
                        ..warning
                    };
                    assert!(reflow_action(&prose_warning, &uri, &content).is_some());
                    assert!(ignore_action(&prose_warning, &uri, &content).is_some());
                    let fix_warning = LintWarning {
                        fix: Some(crate::rule::Fix {
                            range: content.find(field).unwrap()..content.find(field).unwrap() + field.len(),
                            replacement: field.into(),
                            additional_edits: Vec::new(),
                        }),
                        ..prose_warning
                    };
                    let fix_warning = LintWarning {
                        line: 2,
                        end_line: 2,
                        ..fix_warning
                    };
                    let actions = warning_to_code_actions(&fix_warning, &uri, &content);
                    assert_eq!(actions.len(), 1);
                    assert!(actions[0].title.starts_with("Fix:"));
                }
            }
        }
    }

    #[test]
    fn prose_reflow_never_reaches_back_into_frontmatter() {
        let uri = Url::parse("file:///test.md").unwrap();
        let paragraph = "This paragraph is deliberately much longer than forty characters.";
        for (opening, field, closing) in [
            ("+++", "description = \"This is a description.\"", "+++"),
            ("{", "\"description\": \"This is a description.\"", "}"),
        ] {
            for ending in ["\n", "\r\n"] {
                for bom in ["", "\u{feff}", "\u{feff}\u{feff}"] {
                    let content = format!("{bom}{opening}{ending}{field}{ending}{closing}{ending}{paragraph}{ending}");
                    let warning = LintWarning {
                        line: 4,
                        column: 41,
                        end_line: 4,
                        end_column: paragraph.len() + 1,
                        rule_name: Some("MD013".into()),
                        message: "Line length 80 exceeds 40 characters".into(),
                        severity: Severity::Warning,
                        fix: None,
                    };
                    assert!(reflow_action(&warning, &uri, &content).is_none());
                    let actions = warning_to_code_actions(&warning, &uri, &content);
                    assert_eq!(actions.len(), 1, "unexpected actions: {actions:?}");
                    assert!(actions[0].title.starts_with("Ignore "));
                }
            }
        }
    }

    #[test]
    fn test_warning_to_code_actions_md013_blockquote_reflow_action() {
        let warning = LintWarning {
            line: 2,
            column: 1,
            end_line: 2,
            end_column: 100,
            rule_name: Some("MD013".to_string()),
            message: "Line length 95 exceeds 40 characters".to_string(),
            severity: Severity::Warning,
            fix: None,
        };

        let uri = Url::parse("file:///test.md").unwrap();
        let document_text = "> This quoted paragraph starts explicitly and is intentionally long enough for reflow.\nlazy continuation line should also be included when reflow is triggered from this warning.\n";

        let actions = warning_to_code_actions(&warning, &uri, document_text);
        let reflow_action = actions
            .iter()
            .find(|action| action.title == "Reflow paragraph")
            .expect("Expected manual reflow action for MD013");

        let changes = reflow_action
            .edit
            .as_ref()
            .and_then(|edit| edit.changes.as_ref())
            .expect("Expected edits for reflow action");
        let file_edits = changes.get(&uri).expect("Expected edits for URI");
        assert_eq!(file_edits.len(), 1);
        assert!(
            file_edits[0]
                .new_text
                .lines()
                .next()
                .is_some_and(|line| line.starts_with("> ")),
            "Expected blockquote prefix in reflow output"
        );
    }

    #[test]
    fn test_warning_to_code_action_multiline_fix() {
        let warning = LintWarning {
            line: 2,
            column: 1,
            end_line: 3,
            end_column: 5,
            rule_name: Some("MD001".to_string()),
            message: "Multiline fix".to_string(),
            severity: Severity::Warning,
            fix: Some(Fix::new(6..16, "Fixed\nContent".to_string())),
        };

        let uri = Url::parse("file:///test.md").unwrap();
        let document_text = "Hello\nWorld\nTest Line";

        let actions = warning_to_code_actions(&warning, &uri, document_text);
        assert!(!actions.is_empty());
        let action = &actions[0]; // First action is the fix

        let changes = action.edit.as_ref().unwrap().changes.as_ref().unwrap();
        let edits = &changes[&uri];
        assert_eq!(edits[0].new_text, "Fixed\nContent");
        assert_eq!(edits[0].range.start.line, 1);
        assert_eq!(edits[0].range.start.character, 0);
    }

    #[test]
    fn batched_quick_fixes_keep_ranges_and_fail_independently() {
        let text = "\u{feff}🎉a \r\nb \r\n";
        let uri = Url::parse("untitled:batch.md").unwrap();
        let warning = |line, column, fix| LintWarning {
            line,
            column,
            end_line: line,
            end_column: column + 1,
            rule_name: Some("MD009".into()),
            message: "Trailing space".into(),
            severity: Severity::Warning,
            fix: Some(fix),
        };
        let last = warning(2, 2, Fix::new(12..13, String::new()));
        let invalid = warning(
            1,
            3,
            Fix::with_additional_edits(8..9, String::new(), vec![Fix::new(15..16, String::new())]),
        );
        let first = warning(1, 3, Fix::new(8..9, String::new()));
        let actions = quick_fix_actions(&[&last, &invalid, &first], &uri, text, None);
        let edit = |action: &CodeAction| action.edit.as_ref().unwrap().changes.as_ref().unwrap()[&uri][0].clone();
        // The middle warning still offers Ignore, with no partial fix.
        assert_eq!(actions.len(), 5);
        assert_eq!(
            edit(&actions[0]).range,
            Range::new(Position::new(1, 1), Position::new(1, 2))
        );
        assert!(actions[2].title.starts_with("Ignore "));
        let range = Range::new(Position::new(0, 4), Position::new(0, 5));
        assert_eq!(edit(&actions[3]).range, range);
        assert_eq!(actions[3].diagnostics.as_ref().unwrap()[0].range, range);
        assert_eq!(edit(&actions[4]).range.start, range.end);
    }

    #[test]
    fn test_warning_to_code_action_atomic_with_additional_edits() {
        // Models MD054 ref-emit: the warning's fix carries a primary edit
        // (inline-link rewrite) plus an additional_edit (append ref-def at EOF).
        // The LSP code action must surface BOTH edits as a single WorkspaceEdit
        // so the client applies them atomically — applying only the primary
        // would leave a dangling reference.
        let document_text = "See [docs](https://example.com) for details.\n";
        let primary_start = document_text.find("[docs](https://example.com)").unwrap();
        let primary_end = document_text.find(" for details").unwrap();
        let appended = "\n[docs]: https://example.com\n".to_string();

        let warning = LintWarning {
            line: 1,
            column: primary_start + 1,
            end_line: 1,
            end_column: primary_end + 1,
            rule_name: Some("MD054".to_string()),
            message: "Inconsistent link style".to_string(),
            severity: Severity::Warning,
            fix: Some(Fix::with_additional_edits(
                primary_start..primary_end,
                "[docs]".to_string(),
                vec![Fix::new(document_text.len()..document_text.len(), appended.clone())],
            )),
        };

        let uri = Url::parse("file:///test.md").unwrap();
        let actions = warning_to_code_actions(&warning, &uri, document_text);

        let fix_action = actions
            .iter()
            .find(|a| a.is_preferred == Some(true))
            .expect("expected a preferred fix code action for MD054 ref-emit warning");
        assert_eq!(fix_action.kind, Some(CodeActionKind::QUICKFIX));

        let edits = fix_action
            .edit
            .as_ref()
            .and_then(|w| w.changes.as_ref())
            .and_then(|c| c.get(&uri))
            .expect("WorkspaceEdit should carry edits keyed by the document URI");

        assert_eq!(
            edits.len(),
            2,
            "atomic fix must surface primary + 1 additional edit as TWO TextEdits, got {edits:?}"
        );
        assert_eq!(edits[0].new_text, "[docs]");
        assert_eq!(edits[1].new_text, appended);

        // The additional EOF-insert edit is a zero-width range at end-of-document.
        assert_eq!(edits[1].range.start, edits[1].range.end);
    }

    #[test]
    fn non_ascii_rule_name_does_not_panic_in_diagnostic() {
        let warning = LintWarning {
            line: 1,
            column: 1,
            end_line: 1,
            end_column: 2,
            rule_name: Some("aé".to_string()),
            message: "x".to_string(),
            severity: Severity::Warning,
            fix: None,
        };
        assert!(warning_to_diagnostic(&warning, "x\n").code_description.is_none());
    }

    #[test]
    fn test_code_description_url_generation() {
        let warning = LintWarning {
            line: 1,
            column: 1,
            end_line: 1,
            end_column: 5,
            rule_name: Some("MD013".to_string()),
            message: "Line too long".to_string(),
            severity: Severity::Warning,
            fix: None,
        };

        let diagnostic = warning_to_diagnostic(&warning, "Line too long\n");
        assert!(diagnostic.code_description.is_some());

        let url = diagnostic.code_description.unwrap().href;
        assert_eq!(url.as_str(), "https://rumdl.dev/md013/");
    }

    #[test]
    fn test_no_url_for_code_block_tool_warnings() {
        // Warnings from code-block-tools use the tool name (e.g., "jq") as rule_name.
        // These should NOT produce documentation URLs since they aren't rumdl rules.
        for tool_name in &["jq", "tombi", "shellcheck", "prettier", "code-block-tools"] {
            let warning = LintWarning {
                line: 1,
                column: 1,
                end_line: 1,
                end_column: 10,
                rule_name: Some(tool_name.to_string()),
                message: "some tool warning".to_string(),
                severity: Severity::Warning,
                fix: None,
            };

            let diagnostic = warning_to_diagnostic(&warning, "some tool output\n");
            assert!(
                diagnostic.code_description.is_none(),
                "Expected no URL for tool name '{tool_name}', but got one",
            );
        }
    }

    #[test]
    fn test_lsp_config_partial_deserialization() {
        // Test that partial JSON can be deserialized with defaults (uses camelCase per LSP spec)
        let json = r#"{"enableLinting": false}"#;
        let config: RumdlLspConfig = serde_json::from_str(json).unwrap();

        assert!(!config.enable_linting);
        assert_eq!(config.config_path, None); // Should use default
        assert!(!config.enable_auto_fix); // Should use default
    }

    #[test]
    fn test_configuration_preference_serialization() {
        // Test EditorFirst (default)
        let pref = ConfigurationPreference::EditorFirst;
        let json = serde_json::to_string(&pref).unwrap();
        assert_eq!(json, "\"editorFirst\"");

        // Test FilesystemFirst
        let pref = ConfigurationPreference::FilesystemFirst;
        let json = serde_json::to_string(&pref).unwrap();
        assert_eq!(json, "\"filesystemFirst\"");

        // Test EditorOnly
        let pref = ConfigurationPreference::EditorOnly;
        let json = serde_json::to_string(&pref).unwrap();
        assert_eq!(json, "\"editorOnly\"");

        // Test deserialization
        let pref: ConfigurationPreference = serde_json::from_str("\"filesystemFirst\"").unwrap();
        assert_eq!(pref, ConfigurationPreference::FilesystemFirst);
    }

    #[test]
    fn test_lsp_rule_settings_deserialization() {
        // Test basic settings
        let json = r#"{
            "lineLength": 120,
            "disable": ["MD001", "MD002"],
            "enable": ["MD013"]
        }"#;
        let settings: LspRuleSettings = serde_json::from_str(json).unwrap();

        assert_eq!(settings.line_length, Some(120));
        assert_eq!(settings.disable, Some(vec!["MD001".to_string(), "MD002".to_string()]));
        assert_eq!(settings.enable, Some(vec!["MD013".to_string()]));
    }

    #[test]
    fn test_lsp_rule_settings_with_per_rule_config() {
        // Test per-rule configuration via flattened HashMap
        let json = r#"{
            "lineLength": 80,
            "MD013": {
                "lineLength": 120,
                "codeBlocks": false
            },
            "MD024": {
                "siblingsOnly": true
            }
        }"#;
        let settings: LspRuleSettings = serde_json::from_str(json).unwrap();

        assert_eq!(settings.line_length, Some(80));

        // Check MD013 config
        let md013 = settings.rules.get("MD013").unwrap();
        assert_eq!(md013.get("lineLength").unwrap().as_u64(), Some(120));
        assert_eq!(md013.get("codeBlocks").unwrap().as_bool(), Some(false));

        // Check MD024 config
        let md024 = settings.rules.get("MD024").unwrap();
        assert_eq!(md024.get("siblingsOnly").unwrap().as_bool(), Some(true));
    }

    #[test]
    fn test_full_lsp_config_with_settings() {
        // Test complete LSP config with all new fields (camelCase per LSP spec)
        let json = r#"{
            "configPath": "/path/to/config",
            "enableLinting": true,
            "enableAutoFix": false,
            "configurationPreference": "editorFirst",
            "settings": {
                "lineLength": 100,
                "disable": ["MD033"],
                "MD013": {
                    "lineLength": 120,
                    "tables": false
                }
            }
        }"#;
        let config: RumdlLspConfig = serde_json::from_str(json).unwrap();

        assert_eq!(config.config_path, Some("/path/to/config".to_string()));
        assert!(config.enable_linting);
        assert!(!config.enable_auto_fix);
        assert_eq!(config.configuration_preference, ConfigurationPreference::EditorFirst);

        let settings = config.settings.unwrap();
        assert_eq!(settings.line_length, Some(100));
        assert_eq!(settings.disable, Some(vec!["MD033".to_string()]));

        let md013 = settings.rules.get("MD013").unwrap();
        assert_eq!(md013.get("lineLength").unwrap().as_u64(), Some(120));
        assert_eq!(md013.get("tables").unwrap().as_bool(), Some(false));
    }

    #[test]
    fn ignore_line_preserves_code_spans_for_readers_without_math() {
        let uri = Url::parse("untitled:price.md").unwrap();
        let warning = LintWarning {
            line: 1,
            column: 81,
            end_line: 1,
            end_column: 134,
            rule_name: Some("MD013".into()),
            message: "Line length 133 exceeds 80 characters".into(),
            severity: Severity::Warning,
            fix: None,
        };
        let line = format!("{}$x and `cost$", "word ".repeat(24));
        assert!(ignore_action(&warning, &uri, &line).is_some());
        let span = format!("{line}\nmore` per unit");
        assert!(ignore_action(&warning, &uri, &span).is_none());
    }

    /// A comment in code is text, so it cannot ignore anything there.
    #[test]
    fn no_finding_in_the_code_of_a_footnote_can_be_ignored() {
        let uri = Url::parse("untitled:note.md").unwrap();
        let text = "ref[^a]\n\n[^a]: Note\n\n    text\twide\n\n        code\twide\n";
        for (line, offered) in [(5, true), (7, false)] {
            let warning = LintWarning {
                line,
                column: 9,
                end_line: line,
                end_column: 10,
                rule_name: Some("MD010".into()),
                message: "Hard tab".into(),
                severity: Severity::Warning,
                fix: None,
            };
            assert_eq!(ignore_action(&warning, &uri, text).is_some(), offered, "line {line}");
        }
    }

    #[test]
    fn test_create_ignore_line_action_uses_rumdl_syntax() {
        let warning = LintWarning {
            line: 5,
            column: 1,
            end_line: 5,
            end_column: 50,
            rule_name: Some("MD013".to_string()),
            message: "Line too long".to_string(),
            severity: Severity::Warning,
            fix: None,
        };

        let document = "Line 1\nLine 2\nLine 3\nLine 4\nThis is a very long line that exceeds the limit\nLine 6";
        let uri = Url::parse("file:///test.md").unwrap();

        let action = ignore_action(&warning, &uri, document).unwrap();

        assert_eq!(action.title, "Ignore line-length (MD013) for this line");
        assert_eq!(action.is_preferred, Some(false));
        assert!(action.edit.is_some());

        // Verify the edit adds the rumdl-disable-line comment
        let edit = action.edit.unwrap();
        let changes = edit.changes.unwrap();
        let file_edits = changes.get(&uri).unwrap();

        assert_eq!(file_edits.len(), 1);
        assert_eq!(file_edits[0].new_text, " <!-- rumdl-disable-line line-length -->");
        assert!(!file_edits[0].new_text.contains("markdownlint"));

        // Verify position is at end of line
        assert_eq!(file_edits[0].range.start.line, 4); // 0-indexed line 5
        assert_eq!(file_edits[0].range.start.character, 47); // End of "This is a very long line that exceeds the limit"
    }

    /// Apply a code action's single edit to `document`.
    fn apply_ignore_line_edit(action: &CodeAction, uri: &Url, document: &str) -> String {
        let edits = action
            .edit
            .as_ref()
            .unwrap()
            .changes
            .as_ref()
            .unwrap()
            .get(uri)
            .unwrap();
        assert_eq!(edits.len(), 1);
        let edit = &edits[0];
        let mut lines: Vec<String> = document.lines().map(str::to_string).collect();
        let line = &mut lines[edit.range.start.line as usize];
        line.push_str(&edit.new_text);
        lines.join("\n")
    }

    #[test]
    fn an_ignore_line_comment_names_the_rule_in_a_form_the_linter_accepts() {
        let long_line = "word ".repeat(40);
        let document = format!("# Title\n\n{long_line}text\n");
        let uri = Url::parse("file:///test.md").unwrap();
        let rules = crate::rules::all_rules(&crate::config::Config::default());

        let before = crate::lint(
            &document,
            &rules,
            false,
            crate::config::MarkdownFlavor::Standard,
            None,
            None,
        )
        .unwrap();
        let warning = before
            .iter()
            .find(|w| w.rule_name.as_deref() == Some("MD013"))
            .expect("control: the long line must be reported before the comment is added");

        let action = ignore_action(warning, &uri, &document).unwrap();
        let disabled = apply_ignore_line_edit(&action, &uri, &document);
        assert!(
            disabled.contains("<!-- rumdl-disable-line line-length -->"),
            "the comment names the rule readably, got: {disabled}"
        );

        let after = crate::lint(
            &disabled,
            &rules,
            false,
            crate::config::MarkdownFlavor::Standard,
            None,
            None,
        )
        .unwrap();
        assert!(
            !after.iter().any(|w| w.rule_name.as_deref() == Some("MD013")),
            "the readable name must suppress the rule it names, got: {after:?}"
        );
    }

    #[test]
    fn an_ignore_line_comment_falls_back_to_the_id_for_a_rule_with_no_readable_name() {
        let warning = LintWarning {
            line: 1,
            column: 1,
            end_line: 1,
            end_column: 2,
            rule_name: Some("MD999".to_string()),
            message: "From a rule the registry does not know".to_string(),
            severity: Severity::Warning,
            fix: None,
        };
        let uri = Url::parse("file:///test.md").unwrap();

        let action = ignore_action(&warning, &uri, "text").unwrap();
        assert_eq!(action.title, "Ignore MD999 for this line");
        let edit = action.edit.unwrap();
        let file_edits = edit.changes.unwrap();
        assert_eq!(
            file_edits.get(&uri).unwrap()[0].new_text,
            " <!-- rumdl-disable-line MD999 -->"
        );
    }

    #[test]
    fn test_create_ignore_line_action_no_duplicate() {
        let warning = LintWarning {
            line: 1,
            column: 1,
            end_line: 1,
            end_column: 50,
            rule_name: Some("MD013".to_string()),
            message: "Line too long".to_string(),
            severity: Severity::Warning,
            fix: None,
        };

        // Line already has a disable comment
        let document = "This is a line <!-- rumdl-disable-line MD013 -->";
        let uri = Url::parse("file:///test.md").unwrap();

        let action = ignore_action(&warning, &uri, document);

        // Should not offer the action if comment already exists
        assert!(action.is_none());
    }

    #[test]
    fn test_create_ignore_line_action_detects_markdownlint_syntax() {
        let warning = LintWarning {
            line: 1,
            column: 1,
            end_line: 1,
            end_column: 50,
            rule_name: Some("MD013".to_string()),
            message: "Line too long".to_string(),
            severity: Severity::Warning,
            fix: None,
        };

        // Line has markdownlint-disable-line comment
        let document = "This is a line <!-- markdownlint-disable-line MD013 -->";
        let uri = Url::parse("file:///test.md").unwrap();

        let action = ignore_action(&warning, &uri, document);

        // Should not offer the action if markdownlint comment exists
        assert!(action.is_none());
    }

    #[test]
    fn test_warning_to_code_actions_with_fix() {
        let warning = LintWarning {
            line: 1,
            column: 1,
            end_line: 1,
            end_column: 5,
            rule_name: Some("MD009".to_string()),
            message: "Trailing spaces".to_string(),
            severity: Severity::Warning,
            fix: Some(Fix::new(0..5, "Fixed".to_string())),
        };

        let uri = Url::parse("file:///test.md").unwrap();
        let document_text = "Hello   \nWorld";

        let actions = warning_to_code_actions(&warning, &uri, document_text);

        // Should have 2 actions: fix and ignore-line
        assert_eq!(actions.len(), 2);

        // First action should be fix (preferred)
        assert_eq!(actions[0].title, "Fix: Trailing spaces");
        assert_eq!(actions[0].is_preferred, Some(true));

        // Second action should be ignore-line
        assert_eq!(actions[1].title, "Ignore no-trailing-spaces (MD009) for this line");
        assert_eq!(actions[1].is_preferred, Some(false));
    }

    #[test]
    fn test_warning_to_code_actions_no_fix() {
        let warning = LintWarning {
            line: 1,
            column: 1,
            end_line: 1,
            end_column: 10,
            rule_name: Some("MD033".to_string()),
            message: "Inline HTML".to_string(),
            severity: Severity::Warning,
            fix: None,
        };

        let uri = Url::parse("file:///test.md").unwrap();
        let document_text = "<div>HTML</div>";

        let actions = warning_to_code_actions(&warning, &uri, document_text);

        // Should have 1 action: ignore-line only (no fix available)
        assert_eq!(actions.len(), 1);
        assert_eq!(actions[0].title, "Ignore no-inline-html (MD033) for this line");
        assert_eq!(actions[0].is_preferred, Some(false));
    }

    #[test]
    fn test_warning_to_code_actions_no_rule_name() {
        let warning = LintWarning {
            line: 1,
            column: 1,
            end_line: 1,
            end_column: 5,
            rule_name: None,
            message: "Generic warning".to_string(),
            severity: Severity::Warning,
            fix: None,
        };

        let uri = Url::parse("file:///test.md").unwrap();
        let document_text = "Hello World";

        let actions = warning_to_code_actions(&warning, &uri, document_text);

        // Should have no actions (no rule name means can't create ignore comment)
        assert_eq!(actions.len(), 0);
    }

    #[test]
    fn test_md034_convert_to_link_action() {
        // Test the "convert to markdown link" action for MD034 bare URLs
        let warning = LintWarning {
            line: 1,
            column: 1,
            end_line: 1,
            end_column: 25,
            rule_name: Some("MD034".to_string()),
            message: "URL without angle brackets or link formatting: 'https://example.com'".to_string(),
            severity: Severity::Warning,
            fix: Some(Fix::new(0..20, "<https://example.com>".to_string())),
        };

        let uri = Url::parse("file:///test.md").unwrap();
        let document_text = "https://example.com is a test URL";

        let actions = warning_to_code_actions(&warning, &uri, document_text);

        // Should have 3 actions: fix (angle brackets), convert to link, and ignore
        assert_eq!(actions.len(), 3);

        // First action should be the fix (angle brackets) - preferred
        assert_eq!(
            actions[0].title,
            "Fix: URL without angle brackets or link formatting: 'https://example.com'"
        );
        assert_eq!(actions[0].is_preferred, Some(true));

        // Second action should be convert to link - not preferred
        assert_eq!(actions[1].title, "Convert to markdown link");
        assert_eq!(actions[1].is_preferred, Some(false));

        // Check that the convert action creates a proper markdown link
        let edit = actions[1].edit.as_ref().unwrap();
        let changes = edit.changes.as_ref().unwrap();
        let file_edits = changes.get(&uri).unwrap();
        assert_eq!(file_edits.len(), 1);

        // The replacement should be: [example.com](https://example.com)
        assert_eq!(file_edits[0].new_text, "[example.com](https://example.com)");

        // Third action should be ignore
        assert_eq!(actions[2].title, "Ignore no-bare-urls (MD034) for this line");
    }

    #[test]
    fn test_md034_convert_to_link_action_email() {
        // Test the "convert to markdown link" action for MD034 bare emails
        let warning = LintWarning {
            line: 1,
            column: 1,
            end_line: 1,
            end_column: 20,
            rule_name: Some("MD034".to_string()),
            message: "Email address without angle brackets or link formatting: 'user@example.com'".to_string(),
            severity: Severity::Warning,
            fix: Some(Fix::new(0..16, "<user@example.com>".to_string())),
        };

        let uri = Url::parse("file:///test.md").unwrap();
        let document_text = "user@example.com is my email";

        let actions = warning_to_code_actions(&warning, &uri, document_text);

        // Should have 3 actions
        assert_eq!(actions.len(), 3);

        // Check convert to link action
        assert_eq!(actions[1].title, "Convert to markdown link");

        let edit = actions[1].edit.as_ref().unwrap();
        let changes = edit.changes.as_ref().unwrap();
        let file_edits = changes.get(&uri).unwrap();

        // The whole email is the link text, and the destination spells out the scheme the
        // autolink only implied. Without it this is a relative link to a file of that name.
        assert_eq!(file_edits[0].new_text, "[user@example.com](mailto:user@example.com)");
    }

    #[test]
    fn test_md034_convert_to_link_action_leaves_an_existing_scheme_alone() {
        // MD034 emits <xmpp:user@example.com> for a GFM extended autolink, and that target
        // contains an '@' without being an email. Prefixing it would yield mailto:xmpp:...
        let warning = LintWarning {
            line: 1,
            column: 1,
            end_line: 1,
            end_column: 26,
            rule_name: Some("MD034".to_string()),
            message: "URL without angle brackets or link formatting: 'xmpp:user@example.com'".to_string(),
            severity: Severity::Warning,
            fix: Some(Fix::new(0..21, "<xmpp:user@example.com>".to_string())),
        };

        let uri = Url::parse("file:///test.md").unwrap();
        let document_text = "xmpp:user@example.com is a chat address";

        let actions = warning_to_code_actions(&warning, &uri, document_text);
        let edit = actions[1].edit.as_ref().unwrap();
        let file_edits = edit.changes.as_ref().unwrap().get(&uri).unwrap();

        assert_eq!(file_edits[0].new_text, "[xmpp:user@example.com](xmpp:user@example.com)");
    }

    #[test]
    fn test_link_destination_writes_the_scheme_only_for_a_bare_email() {
        // A colon means a scheme is already present; EMAIL_PATTERN admits none.
        assert_eq!(link_destination("user@example.com"), "mailto:user@example.com");
        assert_eq!(
            link_destination("first.last+tag@sub.example.co.uk"),
            "mailto:first.last+tag@sub.example.co.uk"
        );
        assert_eq!(link_destination("xmpp:user@example.com"), "xmpp:user@example.com");
        assert_eq!(
            link_destination("https://user@example.com/path"),
            "https://user@example.com/path"
        );
        assert_eq!(link_destination("https://example.com"), "https://example.com");
    }

    #[test]
    fn test_converted_email_link_round_trips_through_md034() {
        // The action's output must not itself be a bare URL MD034 reports again.
        use crate::rule::Rule;
        let rule = crate::rules::MD034NoBareUrls::default();
        let ctx = crate::lint_context::LintContext::new(
            "Mail [user@example.com](mailto:user@example.com) now\n",
            crate::config::MarkdownFlavor::Standard,
            None,
        );
        assert!(rule.check(&ctx).unwrap().is_empty());
    }

    #[test]
    fn test_extract_url_from_fix_replacement() {
        assert_eq!(
            extract_url_from_fix_replacement("<https://example.com>"),
            Some("https://example.com")
        );
        assert_eq!(
            extract_url_from_fix_replacement("<user@example.com>"),
            Some("user@example.com")
        );
        assert_eq!(extract_url_from_fix_replacement("https://example.com"), None);
        assert_eq!(extract_url_from_fix_replacement("<>"), Some(""));

        // MD034's MDX fix is already a link, so it is deliberately not convertible.
        assert_eq!(
            extract_url_from_fix_replacement("[https://example.com](https://example.com)"),
            None
        );
    }

    /// Under MDX, MD034 fixes a bare URL to `[url](url)` rather than to an autolink,
    /// because `<` opens JSX. The "Convert to markdown link" alternative therefore has
    /// nothing left to offer and must not appear, or accepting it would nest a link
    /// inside a link.
    #[test]
    fn test_md034_convert_to_link_action_absent_for_mdx_link_fix() {
        let warning = LintWarning {
            line: 1,
            column: 1,
            end_line: 1,
            end_column: 20,
            rule_name: Some("MD034".to_string()),
            message: "URL without angle brackets or link formatting: 'https://example.com'".to_string(),
            fix: Some(Fix::new(
                0..19,
                "[https://example.com](https://example.com)".to_string(),
            )),
            severity: Severity::Warning,
        };

        let uri = Url::parse("file:///test.mdx").unwrap();
        let actions = warning_to_code_actions(&warning, &uri, "https://example.com is the site");

        assert!(
            !actions.iter().any(|a| a.title == "Convert to markdown link"),
            "the MDX fix is already a link, so no conversion action should be offered"
        );
        assert!(
            actions.iter().any(|a| a.title.starts_with("Fix")),
            "the primary fix action must still be offered"
        );
    }

    #[test]
    fn test_extract_domain_for_placeholder() {
        assert_eq!(extract_domain_for_placeholder("https://example.com"), "example.com");
        assert_eq!(
            extract_domain_for_placeholder("https://example.com/path/to/page"),
            "example.com"
        );
        assert_eq!(
            extract_domain_for_placeholder("http://sub.example.com:8080/"),
            "sub.example.com:8080"
        );
        assert_eq!(extract_domain_for_placeholder("user@example.com"), "user@example.com");
        assert_eq!(
            extract_domain_for_placeholder("ftp://files.example.com"),
            "files.example.com"
        );
    }
}
