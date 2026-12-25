/// Rule MD013: Line length
///
/// See [docs/md013.md](../../docs/md013.md) for full documentation, configuration, and examples.
use crate::lint_context::column_at;
use crate::rule::{LintError, LintResult, LintWarning, Rule, RuleCategory, Severity};
use crate::utils::mkdocs_admonitions;
use crate::utils::mkdocs_attr_list::is_standalone_attr_list;
use crate::utils::mkdocs_snippets::is_snippet_block_delimiter;
use crate::utils::mkdocs_tabs::opens_tab;
use crate::utils::pymdown_blocks::{is_block_open, opens_block_after_label, text_after_labels};
use crate::utils::range_utils::calculate_excess_range;
use crate::utils::regex_cache::{IMAGE_REF_PATTERN, LINK_REF_PATTERN, URL_PATTERN};
use crate::utils::table_utils::TableUtils;
use crate::utils::text_reflow::{
    BlockquoteLineData, blockquote_continuation_style, code_span_crosses_last_break, code_span_runs_into_indentation,
    dominant_blockquote_prefix, has_hard_break, is_self_contained_display_math_line, join_double_spaced_sentence_lines,
    join_sentence_lines, join_soft_break_lines, reflow_blockquote_with_footnotes, semantic_sentence_count,
    split_into_sentences_with_link_text, trim_breakable_whitespace,
};
use pulldown_cmark::LinkType;
use std::collections::HashSet;
use toml;

mod attr_guard;
mod block_builder;
mod footnotes;
mod front_matter;
mod helpers;
mod layout;
pub mod md013_config;
use crate::rules::md030_list_marker_space::MD030Config;
use crate::utils::html_block::opens_tag_line_html_block;
use crate::utils::is_template_directive_only;
use crate::utils::list_indent_shift::is_lazy_continuation;
use block_builder::{Block, BlockBuilder};
use helpers::{
    ends_in_bare_list_marker, extract_list_marker_and_content, holds_only_container_markers, is_github_alert_marker,
    is_horizontal_rule, is_html_only_line, is_list_item, is_setext_heading_text_line, is_setext_underline_content,
    is_standalone_link_or_image_line, is_unwrappable_line, item_owns_lines_from, marker_line_opens_non_paragraph,
    markers_padded_with_tab, may_be_link_ref_def, source_list_marker, split_into_segments,
    standalone_link_ends_paragraph, trim_preserving_hard_break,
};
pub use md013_config::MD013Config;
use md013_config::{CjkSoftBreak, LengthMode, ReflowMode};

#[cfg(test)]
mod tests;
use unicode_width::UnicodeWidthStr;

/// Manual actions target the prose under the selected diagnostics.
/// A single container replacement can also span untouched paragraphs
/// and code, so its byte range cannot identify those targets.
#[derive(Default)]
struct ReflowTargets<'a> {
    selected: Option<&'a HashSet<usize>>,
    eligible: HashSet<usize>,
}

impl ReflowTargets<'_> {
    fn record(&mut self, numbers: impl IntoIterator<Item = usize>) {
        if self.selected.is_some() {
            self.eligible.extend(numbers);
        }
    }
}

/// Whether a line, by index, holds only spaces and tabs. The line info also
/// counts a line holding only `>` as blank, which can be a quote, code or part of
/// a block. A no-break space is text as well.
fn is_blank_source_line(ctx: &crate::lint_context::LintContext, line: usize) -> bool {
    ctx.lines[line]
        .content(ctx.content)
        .bytes()
        .all(|b| matches!(b, b' ' | b'\t' | b'\r'))
}

#[derive(Clone, Default)]
pub struct MD013LineLength {
    pub(crate) config: MD013Config,
    /// MD030 list-marker spacing, applied when reflowing list items so the rewrite
    /// uses the configured post-marker spacing rather than a hard-coded single
    /// space. Defaults to MD030's defaults (a single space everywhere), which
    /// reproduces the previous behaviour exactly. See [`MD030Config::expected_spaces`].
    pub(crate) list_spacing: MD030Config,
}

/// Blockquote paragraph line collected for reflow, with original line index for range computation.
struct CollectedBlockquoteLine {
    line_idx: usize,
    data: BlockquoteLineData,
}

/// A deliberately conservative MDG step candidate.
///
/// Gherkin keywords are localized, so recognizing the word after the marker is
/// not reliable without the complete dialect table. MDG represents steps as
/// unordered Markdown list items; withholding reflow from all such items in the
/// flavor is safer than splitting a step and changing its Gherkin text.
fn is_potential_mdg_step(ctx: &crate::lint_context::LintContext, line_num: usize) -> bool {
    let Some(item) = ctx.list_item_on_line(line_num) else {
        return false;
    };
    !item.is_ordered() && matches!(item.marker_char(), Some('*' | '-' | '+'))
}

/// One flag per line of the document: whether a GFM reader takes the line for
/// part of a table, the header line, the delimiter row under it, or a body
/// row after that, up to a blank line or the next block.
///
/// GFM tables need no pipes (`head` over `---:` is a one-cell table), and
/// rumdl's own table detection, which feeds the table rules, wants pipes and
/// leaves such tables to the paragraph collectors. This reads the delimiter
/// row by the GFM grammar instead, in whatever container the line sits:
/// a delimiter row holds no `>`, so stripping every leading `>` and space
/// leaves the row itself.
fn gfm_table_lines(ctx: &crate::lint_context::LintContext, parsed_items: &[std::ops::Range<usize>]) -> Vec<bool> {
    let lines = &ctx.lines;
    let text = |idx: usize| lines[idx].content(ctx.content).trim_start_matches([' ', '\t', '>']);
    // The `>` markers and the width of the whole run of markers and
    // whitespace a line starts with.
    let prefix = |idx: usize| {
        let content = lines[idx].content(ctx.content);
        let lead = &content[..content.len() - text(idx).len()];
        (lead.matches('>').count(), lead.len())
    };
    let opaque = |idx: usize| {
        let line = &lines[idx];
        line.in_code_block || line.in_html_block || line.in_front_matter || line.in_math_block
    };
    let mut flags = vec![false; lines.len()];
    for idx in 1..lines.len() {
        let header = idx - 1;
        if flags[header]
            || opaque(header)
            || lines[header].heading.is_some()
            || text(header).is_empty()
            || !crate::utils::text_reflow::is_table_delimiter_row(text(idx))
        {
            continue;
        }
        flags[header] = true;
        flags[idx] = true;
        // A body row sits in the delimiter row's container: a line with
        // another number of `>` markers, or short of the delimiter row's
        // column, is a lazy line, which only a paragraph takes in.
        let (quotes, column) = prefix(idx);
        // In a footnote, up to three spaces after the four structural
        // columns are delimiter padding. Nested list items and quotes
        // have their own content columns.
        let note_end = if quotes == 0 && lines[idx].in_footnote_definition && (4..8).contains(&lines[idx].visual_indent)
        {
            let offset = lines[idx].byte_offset + lines[idx].indent;
            let note = ctx.footnote_lines.partition_point(|range| range.end <= idx);
            ctx.footnote_lines
                .get(note)
                .filter(|range| range.contains(&header) && !in_parsed_item(parsed_items, offset))
                .map(|range| range.end)
        } else {
            None
        };
        for (body, flag) in flags.iter_mut().enumerate().skip(idx + 1) {
            let (body_quotes, body_column) = prefix(body);
            if opaque(body)
                || lines[body].list_item.is_some()
                || lines[body].heading.is_some()
                || text(body).is_empty()
                || body_quotes != quotes
                || match note_end {
                    Some(end) => body >= end || lines[body].visual_indent < 4,
                    None => body_column < column,
                }
            {
                break;
            }
            *flag = true;
        }
    }
    flags
}

fn in_parsed_item(items: &[std::ops::Range<usize>], offset: usize) -> bool {
    let idx = items.partition_point(|range| range.start <= offset);
    idx > 0 && items[idx - 1].contains(&offset)
}

/// Whether line `line_num` (1-based) is touched on either boundary by a code
/// span crossing more than one line: a span containing the newline that ends
/// the line before it, or the newline that ends it.
///
/// A renderer reads the line break inside a code span as one space, so such a
/// line is code however it is spelled, and a `$$...$$` expression on it is no
/// display block. A span that begins and ends on the line itself does not
/// matter. `flags` holds one entry per line of the document, indexed here by
/// the 1-based line number, and comes from
/// [`crate::utils::text_reflow::lines_touching_multiline_code_span`], which
/// reads code spans on their own rather than alongside math delimiters: a
/// `$$...$$` pair closes wherever the next `$$` sits, backtick or not, so a
/// backtick between them that in fact opens a span reaching past the line
/// needs a parser that isn't also deciding where the math closes.
fn line_touches_multiline_code_span(flags: &[bool], line_num: usize) -> bool {
    line_num
        .checked_sub(1)
        .and_then(|idx| flags.get(idx))
        .copied()
        .unwrap_or(false)
}

/// How many bytes of indentation to strip from the 0-indexed continuation
/// line `idx` of a container whose content starts at `content_col`, given
/// that the line is indented `indent`.
///
/// Outside a code span the whole indentation renders as nothing. A code span
/// crossing into the line keeps every character past the container's content
/// column, so only the container's own indentation goes.
fn continuation_indent_to_strip(
    ctx: &crate::lint_context::LintContext,
    idx: usize,
    indent: usize,
    content_col: usize,
) -> usize {
    if ctx.line_starts_inside_code_span_with_or_without_math(&ctx.lines[idx]) {
        indent.min(content_col)
    } else {
        indent
    }
}

/// The content column of the deepest list item enclosing the item on the
/// 0-indexed line `item_idx` that a line indented `indent` still reaches, or 0
/// when it reaches none.
///
/// A lazy continuation line falls short of the innermost item, but it matches
/// every enclosing item out to that one, so their indentation is container
/// indentation and never part of a code span crossing into the line.
fn enclosing_item_content_col_reached(ctx: &crate::lint_context::LintContext, item_idx: usize, indent: usize) -> usize {
    let mut limit = ctx.lines[item_idx]
        .list_item
        .as_ref()
        .map_or(0, |item| item.marker_column);
    for j in (0..item_idx).rev() {
        if limit == 0 {
            break;
        }
        let info = &ctx.lines[j];
        if let Some(item) = &info.list_item {
            if item.marker_column < limit {
                // Enclosing items are met innermost first, and every one
                // further out has a smaller content column, so the first one
                // reached is the deepest.
                if item.content_column <= indent {
                    return item.content_column;
                }
                limit = item.marker_column;
            }
        } else if !info.is_blank && info.indent < limit && !is_lazy_continuation(ctx, j) {
            // A line short of the marker column that continues no paragraph
            // ended every item that could have enclosed this one.
            break;
        }
    }
    0
}

/// `trimmed`, the text of the 0-indexed line `idx` with its end trimmed, with
/// that end restored when a code span crosses the line break after it: the
/// span keeps every character before the break, so the whitespace there is
/// code, and no hard break.
fn restore_code_span_line_end(ctx: &crate::lint_context::LintContext, idx: usize, trimmed: String) -> String {
    if !line_ends_in_code_span(ctx, idx) {
        return trimmed;
    }
    let raw = source_line_without_cr(ctx, idx);
    let ending = &raw[raw.trim_end_matches([' ', '\t']).len()..];
    format!("{}{ending}", trimmed.trim_end_matches([' ', '\t']))
}

/// The text of the 0-indexed blockquote line `idx` after its `>` markers, as a
/// block of the quote whose content starts `content_col` bytes into the quote's
/// content holds it: trimmed at both ends, except where a code span crosses
/// the line break at either end.
///
/// The parsed `content` starts after all of the whitespace following the last
/// `>`, but the quote itself takes only the one optional space after it, and
/// the block inside it only up to its content column. A code span crossing
/// into the line keeps the rest.
fn blockquote_continuation_line(
    ctx: &crate::lint_context::LintContext,
    idx: usize,
    bq: &crate::lint_context::types::BlockquoteInfo,
    content_col: usize,
) -> String {
    let mut text = trim_preserving_hard_break(&bq.content);
    if ctx.line_starts_inside_code_span_with_or_without_math(&ctx.lines[idx]) {
        let indent = &bq.prefix[blockquote_content_start(&bq.prefix)..];
        text.insert_str(0, &indent[content_col.min(indent.len())..]);
    }
    restore_code_span_line_end(ctx, idx, text)
}

/// Whether the 0-indexed line `idx` opens a list item whose marker is the last
/// thing on the line. The item's content column is one past the marker, so the
/// line below it is the item's content only when indented that far; reflow
/// leaves such a marker line alone and never lets a paragraph run through it.
/// The parser decides that the marker opens an item (a lone `1.` that cannot
/// interrupt a paragraph is text); the text decides that nothing follows it.
fn opens_bare_item(ctx: &crate::lint_context::LintContext, idx: usize) -> bool {
    ctx.lines.get(idx).is_some_and(|line| line.list_item.is_some())
        && ends_in_bare_list_marker(ctx.lines[idx].content(ctx.content))
}

/// Where the quote's own content starts in a blockquote `prefix`: after the
/// last `>` and the one optional space following it.
fn blockquote_content_start(prefix: &str) -> usize {
    let after_marker = prefix.rfind('>').map_or(0, |pos| pos + 1);
    after_marker + usize::from(prefix[after_marker..].starts_with(' '))
}

/// Whether a code span crosses the line break ending the 0-indexed line `idx`.
///
/// A MyST comment, target or block break is a block of its own that ends the
/// paragraph on either side, so no span crosses a break next to one even where
/// the CommonMark parse reads the lines as one paragraph.
fn line_ends_in_code_span(ctx: &crate::lint_context::LintContext, idx: usize) -> bool {
    let structural = |line: Option<&crate::lint_context::types::LineInfo>| {
        line.is_some_and(crate::lint_context::types::LineInfo::is_myst_structural_line)
    };
    if structural(ctx.lines.get(idx)) || structural(ctx.lines.get(idx + 1)) {
        return false;
    }
    ctx.is_in_code_span_byte_with_or_without_math(ctx.lines[idx].byte_offset + source_line_without_cr(ctx, idx).len())
}

fn source_line_without_cr<'a>(ctx: &'a crate::lint_context::LintContext, idx: usize) -> &'a str {
    let raw = ctx.lines[idx].content(ctx.content);
    raw.strip_suffix('\r').unwrap_or(raw)
}

/// Whether any of the lines `start_idx..=end_idx` (0-indexed) is a definition
/// list's term, a definition's marker line holding its text, or a line of a
/// definition the parser opens on a colon touching its text.
///
/// The container reflow paths join these into prose: a term is absorbed into
/// the text around it, and a marker loses the spacing that sets the
/// definition's content column. A definition's later paragraph is prose at
/// the definition's indentation, which the paths keep, and a list or
/// blockquote nested inside a definition holds none of these lines, so both
/// still reflow. The lines of a definition opened on a colon touching its
/// text are prose holding inline constructs the context does not report, so
/// they are kept as written too.
fn holds_definition_list(ctx: &crate::lint_context::LintContext, start_idx: usize, end_idx: usize) -> bool {
    (start_idx..=end_idx).any(|idx| {
        let line_num = idx + 1;
        ctx.is_definition_term(line_num)
            || ctx.in_colon_definition(line_num)
            || ctx
                .definition_text_at(line_num)
                .is_some_and(|text| text.start_line == line_num && text.marker_prefix_len.is_some())
    })
}

/// The span holding `line` among `spans`, which are ordered and do not overlap.
fn span_containing(spans: &[std::ops::RangeInclusive<usize>], line: usize) -> Option<&std::ops::RangeInclusive<usize>> {
    let index = spans.partition_point(|span| *span.end() < line);
    spans.get(index).filter(|span| *span.start() <= line)
}

impl MD013LineLength {
    pub fn new(line_length: usize, code_blocks: bool, tables: bool, headings: bool, strict: bool) -> Self {
        Self {
            config: MD013Config {
                line_length: crate::types::LineLength::new(line_length),
                code_blocks,
                code_spans: true,
                tables,
                headings,
                math_blocks: true,
                bracket_display_math: false,
                front_matter: false,
                paragraphs: true,  // Default to true for backwards compatibility
                blockquotes: true, // Default to true for backwards compatibility
                strict,
                stern: false,
                heading_line_length: None,
                code_block_line_length: None,
                reflow: false,
                reflow_mode: ReflowMode::default(),
                length_mode: LengthMode::default(),
                abbreviations: Vec::new(),
                break_words: Vec::new(),
                require_sentence_capital: true,
                link_text_punctuation: Default::default(),
                ignore_link_urls: true,
                atomic_spans: true,
                reflow_break_link_text: false,
                reflow_sentence_double_space: false,
                reflow_break_code_spans: true,
                reflow_length_exemptions: false,
                cjk_soft_break: CjkSoftBreak::default(),
                dollar_math: None,
            },
            list_spacing: MD030Config::default(),
        }
    }

    pub fn from_config_struct(config: MD013Config) -> Self {
        Self {
            config,
            list_spacing: MD030Config::default(),
        }
    }

    /// Return a clone with code block checking disabled.
    /// Used for doc comment linting where code blocks are Rust code managed by rustfmt.
    pub fn with_code_blocks_disabled(&self) -> Self {
        let mut clone = self.clone();
        clone.config.code_blocks = false;
        clone
    }

    /// Convert MD013 LengthMode to text_reflow ReflowLengthMode
    /// Normalized set of reference labels defined in the document.
    ///
    /// Passed to reflow so a bare shortcut reference (`[text]`) is treated as an
    /// atomic link only when its label is actually defined; an undefined
    /// bracketed run reflows as literal prose.
    fn defined_reference_labels(ctx: &crate::lint_context::LintContext) -> std::collections::HashSet<String> {
        ctx.reference_definitions()
            .iter()
            .map(|d| crate::utils::text_reflow::normalize_reference_label(&d.id))
            .collect()
    }

    /// Build the reflow options shared by every MD013 fix path.
    ///
    /// `line_length` varies per call site (some subtract a list-marker or
    /// blockquote prefix); every other field is derived uniformly from the
    /// effective config and the document flavor. Callers that need a different
    /// `max_list_continuation_indent` override it via struct update.
    fn reflow_options(
        ctx: &crate::lint_context::LintContext,
        config: &MD013Config,
        line_length: usize,
    ) -> crate::utils::text_reflow::ReflowOptions {
        let syntax = config.sentence_syntax(ctx.flavor);
        crate::utils::text_reflow::ReflowOptions {
            line_length,
            break_on_sentences: true,
            preserve_breaks: false,
            sentence_per_line: config.reflow_mode == ReflowMode::SentencePerLine,
            sentence_pack: config.reflow_mode == ReflowMode::SentencePack,
            first_line_length: None,
            semantic_line_breaks: config.reflow_mode == ReflowMode::SemanticLineBreaks,
            abbreviations: config.abbreviations_for_reflow(),
            break_words: config.break_words.clone(),
            length_mode: config.reflow_length_mode(),
            attr_lists: ctx.flavor.supports_attr_lists(),
            dollar_math: syntax.dollar_math,
            myst_roles: ctx.flavor.supports_myst_roles(),
            require_sentence_capital: config.require_sentence_capital,
            link_text_punctuation: config.link_text_punctuation,
            max_list_continuation_indent: if ctx.flavor.requires_strict_list_indent() {
                Some(4)
            } else {
                None
            },
            defined_references: Some(Self::defined_reference_labels(ctx)),
            atomic_spans: config.atomic_spans,
            // Container emitters add a continuation prefix. Only the plain
            // paragraph path can prove that no literal indentation is added.
            wrap_code_spans: false,
            break_link_text: config.reflow_break_link_text,
            sentence_double_space: config.reflow_sentence_double_space,
            length_exemptions: config.length_exemptions_for_reflow(),
            cjk_soft_break: config.cjk_soft_break,
        }
    }

    fn should_ignore_line(
        &self,
        line: &str,
        _lines: &[&str],
        current_line: usize,
        ctx: &crate::lint_context::LintContext,
    ) -> bool {
        if self.config.strict {
            return false;
        }

        // Quick check for common patterns before expensive regex
        let trimmed = line.trim();

        // Only skip if the entire line is a URL (quick check first)
        if (trimmed.starts_with("http://") || trimmed.starts_with("https://")) && URL_PATTERN.is_match(trimmed) {
            return true;
        }

        // Only skip if the entire line is an image reference (quick check first)
        if trimmed.starts_with("![") && trimmed.ends_with(']') && IMAGE_REF_PATTERN.is_match(trimmed) {
            return true;
        }

        // Note: link reference definitions are handled as always-exempt (even in strict mode)
        // in the main check loop, so they don't need to be checked here.

        // Code blocks with long strings (only check if in code block)
        if ctx.line_info(current_line + 1).is_some_and(|info| info.in_code_block)
            && !trimmed.is_empty()
            && !line.contains(' ')
            && !line.contains('\t')
        {
            return true;
        }

        false
    }

    /// Check if rule should skip based on provided config (used for inline config support)
    fn should_skip_with_config(&self, ctx: &crate::lint_context::LintContext, config: &MD013Config) -> bool {
        // Skip if content is empty
        if ctx.content.is_empty() {
            return true;
        }

        // For sentence-per-line, semantic-line-breaks, or normalize mode, never skip based on line length
        if config.reflow
            && (config.reflow_mode == ReflowMode::SentencePerLine
                || config.reflow_mode == ReflowMode::SentencePack
                || config.reflow_mode == ReflowMode::SemanticLineBreaks
                || config.reflow_mode == ReflowMode::Normalize)
        {
            return false;
        }

        // Use the smallest applicable budget across line/heading/code-block
        // contexts so a stricter context-specific limit doesn't get masked by
        // the document-wide budget.
        let min_limit = config.min_effective_line_length();
        if min_limit.is_unlimited() {
            return true;
        }
        let min_limit_bytes = min_limit.get();

        // Quick check: if total content is shorter than the smallest line limit,
        // definitely skip.
        if ctx.content.len() <= min_limit_bytes {
            return true;
        }

        // Skip if no line exceeds the smallest applicable limit.
        !ctx.lines.iter().any(|line| line.byte_len > min_limit_bytes)
    }

    /// Count units in the joined text or prose segment supplied by the caller,
    /// before width wrapping, including abbreviations and parenthetical asides.
    fn reflow_sentence_count(
        ctx: &crate::lint_context::LintContext,
        text: &str,
        config: &MD013Config,
        defined_references: &std::collections::HashSet<String>,
    ) -> usize {
        if config.reflow_mode == ReflowMode::SemanticLineBreaks {
            semantic_sentence_count(
                text,
                Some(defined_references),
                config.require_sentence_capital,
                config.cjk_soft_break,
                &config.abbreviations_for_reflow(),
                config.sentence_syntax(ctx.flavor),
            )
        } else {
            split_into_sentences_with_link_text(
                text,
                Some(defined_references),
                config.require_sentence_capital,
                config.cjk_soft_break,
                config.sentence_syntax(ctx.flavor),
                &config.abbreviations_for_reflow(),
            )
            .len()
        }
    }

    fn reflow_document_line(
        ctx: &crate::lint_context::LintContext,
        line: &str,
        options: &crate::utils::text_reflow::ReflowOptions,
    ) -> Vec<String> {
        crate::utils::text_reflow::reflow_line_with_footnotes(
            line,
            options,
            ctx.spacing_footnote_labels(options.sentence_double_space),
        )
    }

    fn join_paragraph_lines<S: AsRef<str>>(
        ctx: &crate::lint_context::LintContext,
        lines: &[S],
        config: &MD013Config,
        references: &std::collections::HashSet<String>,
    ) -> String {
        if config.reflow_mode == ReflowMode::SentencePerLine {
            join_sentence_lines(
                lines,
                config.cjk_soft_break,
                &config.abbreviations_for_reflow(),
                config.sentence_syntax(ctx.flavor),
                Some(references),
            )
        } else if config.reflow_sentence_double_space {
            join_double_spaced_sentence_lines(
                lines,
                config.cjk_soft_break,
                &config.abbreviations_for_reflow(),
                config.sentence_syntax(ctx.flavor),
                Some(references),
                ctx.spacing_footnote_labels(true),
            )
        } else {
            join_soft_break_lines(lines, config.cjk_soft_break)
        }
    }

    fn normalize_mode_needs_reflow<'a, I>(&self, lines: I, config: &MD013Config) -> bool
    where
        I: IntoIterator<Item = &'a str>,
    {
        let mut line_count = 0;
        let check_length = !config.line_length.is_unlimited();

        for line in lines {
            line_count += 1;
            if check_length && self.calculate_effective_length(line) > config.line_length.get() {
                return true;
            }
        }

        line_count > 1
    }
}

impl Rule for MD013LineLength {
    fn fix_capability(&self) -> crate::rule::FixCapability {
        crate::rule::FixCapability::ConditionallyFixable
    }

    fn native_format_policy(&self) -> Option<crate::format_proof::NativeFormatPolicy> {
        (!self.config.reflow).then_some(crate::format_proof::NativeFormatPolicy::for_rule::<Self>(13))
    }

    fn name(&self) -> &'static str {
        "MD013"
    }

    fn description(&self) -> &'static str {
        "Line length should not be excessive"
    }

    fn check(&self, ctx: &crate::lint_context::LintContext) -> LintResult {
        let resolved = ctx.kramdown_reflow_context();
        let ctx = resolved.as_ref().unwrap_or(ctx);
        // Use pre-parsed inline config from LintContext
        let config_override = ctx.inline_config().get_rule_config("MD013");

        // Apply configuration override if present
        let effective_config = if let Some(json_config) = config_override {
            if let Some(obj) = json_config.as_object() {
                let mut config = self.config.clone();
                if let Some(line_length) = obj.get("line_length").and_then(serde_json::Value::as_u64) {
                    config.line_length = crate::types::LineLength::new(line_length as usize);
                }
                if let Some(code_blocks) = obj.get("code_blocks").and_then(serde_json::Value::as_bool) {
                    config.code_blocks = code_blocks;
                }
                if let Some(code_spans) = obj.get("code_spans").and_then(serde_json::Value::as_bool) {
                    config.code_spans = code_spans;
                }
                if let Some(tables) = obj.get("tables").and_then(serde_json::Value::as_bool) {
                    config.tables = tables;
                }
                if let Some(headings) = obj.get("headings").and_then(serde_json::Value::as_bool) {
                    config.headings = headings;
                }
                if let Some(math_blocks) = obj
                    .get("math_blocks")
                    .or_else(|| obj.get("math-blocks"))
                    .and_then(serde_json::Value::as_bool)
                {
                    config.math_blocks = math_blocks;
                }
                if let Some(enabled) = obj
                    .get("bracket_display_math")
                    .or_else(|| obj.get("bracket-display-math"))
                    .and_then(serde_json::Value::as_bool)
                {
                    config.bracket_display_math = enabled;
                }
                if let Some(front_matter) = obj
                    .get("frontmatter")
                    .or_else(|| obj.get("front-matter"))
                    .or_else(|| obj.get("front_matter"))
                    .and_then(serde_json::Value::as_bool)
                {
                    config.front_matter = front_matter;
                }
                if let Some(blockquotes) = obj.get("blockquotes").and_then(serde_json::Value::as_bool) {
                    config.blockquotes = blockquotes;
                }
                if let Some(strict) = obj.get("strict").and_then(serde_json::Value::as_bool) {
                    config.strict = strict;
                }
                if let Some(stern) = obj.get("stern").and_then(serde_json::Value::as_bool) {
                    config.stern = stern;
                }
                if let Some(v) = obj
                    .get("ignore_link_urls")
                    .or_else(|| obj.get("ignore-link-urls"))
                    .or_else(|| obj.get("semantic_link_understanding"))
                    .or_else(|| obj.get("semantic-link-understanding"))
                    .and_then(serde_json::Value::as_bool)
                {
                    config.ignore_link_urls = v;
                }
                if let Some(reflow) = obj.get("reflow").and_then(serde_json::Value::as_bool) {
                    config.reflow = reflow;
                }
                if let Some(reflow_mode) = obj
                    .get("reflow_mode")
                    .or_else(|| obj.get("reflow-mode"))
                    .and_then(|v| v.as_str())
                {
                    config.reflow_mode = match reflow_mode {
                        "default" => ReflowMode::Default,
                        "normalize" => ReflowMode::Normalize,
                        "sentence-per-line" | "sentence_per_line" => ReflowMode::SentencePerLine,
                        "sentence-pack" | "sentence_pack" => ReflowMode::SentencePack,
                        "semantic-line-breaks" | "semantic_line_breaks" => ReflowMode::SemanticLineBreaks,
                        _ => ReflowMode::default(),
                    };
                }
                config
            } else {
                self.config.clone()
            }
        } else {
            self.config.clone()
        };

        // Fast early return using should_skip with EFFECTIVE config (after inline overrides)
        // But don't skip if we're in reflow mode with Normalize or SentencePerLine
        if self.should_skip_with_config(ctx, &effective_config)
            && !(effective_config.reflow
                && (effective_config.reflow_mode == ReflowMode::Normalize
                    || effective_config.reflow_mode == ReflowMode::SentencePack
                    || effective_config.reflow_mode == ReflowMode::SentencePerLine
                    || effective_config.reflow_mode == ReflowMode::SemanticLineBreaks))
        {
            return Ok(Vec::new());
        }

        // Direct implementation without DocumentStructure
        let mut warnings = Vec::new();

        // Special handling: line_length = 0 means "no line length limit"
        // Skip all line length checks, but still allow reflow if enabled
        let skip_length_checks = effective_config.line_length.is_unlimited();

        // Pre-filter lines that could be problematic to avoid processing all lines.
        // Use the smallest applicable budget across line/heading/code-block contexts
        // so candidates aren't dropped when a stricter context-specific budget applies.
        let prefilter_limit = effective_config.min_effective_line_length();
        let prefilter_skip = prefilter_limit.is_unlimited();
        let mut candidate_lines = Vec::new();
        let check_front_matter = effective_config.front_matter
            && matches!(
                crate::rules::front_matter_utils::FrontMatterUtils::detect_front_matter_type(ctx.content),
                crate::rules::front_matter_utils::FrontMatterType::Yaml
                    | crate::rules::front_matter_utils::FrontMatterType::Toml
            );
        // Wrapping front matter needs `reflow`; without it the lines are only reported.
        let mut front_matter_fixes = if check_front_matter && effective_config.reflow {
            front_matter::wrap_fixes(self, ctx, effective_config.line_length.get())
        } else {
            std::collections::HashMap::new()
        };
        if !skip_length_checks && !prefilter_skip {
            for (line_idx, line_info) in ctx.lines.iter().enumerate() {
                // Front matter is only measured when opted in, and only YAML or TOML
                if line_info.in_obsidian_comment || (line_info.in_front_matter && !check_front_matter) {
                    continue;
                }

                // Quick length check first
                if line_info.byte_len > prefilter_limit.get() {
                    candidate_lines.push(line_idx);
                }
            }
        }

        // If no candidate lines and not in normalize or sentence-per-line mode, early return
        if candidate_lines.is_empty()
            && !(effective_config.reflow
                && (effective_config.reflow_mode == ReflowMode::Normalize
                    || effective_config.reflow_mode == ReflowMode::SentencePack
                    || effective_config.reflow_mode == ReflowMode::SentencePerLine
                    || effective_config.reflow_mode == ReflowMode::SemanticLineBreaks))
        {
            return Ok(warnings);
        }

        let lines = ctx.raw_lines();

        // Whether a 1-indexed line is part of a heading. A setext heading's text
        // is the whole paragraph its underline ends, and the parser records the
        // heading itself only on the last of those lines, so the earlier ones
        // are recognized through `is_setext_heading_text`. Both are O(1)
        // per-line fields, so check them directly at each use site instead of
        // materializing a full-document HashSet (an extra O(n) pass and
        // allocation on a rule that runs on virtually every file).
        //
        // A heading inside a blockquote is recorded apart from the line fields,
        // so the 1-indexed line spans of those few headings are listed here.
        let quoted_heading_spans: Vec<std::ops::RangeInclusive<usize>> = ctx
            .headings()
            .filter(crate::lint_context::ParsedHeading::is_blockquote)
            .map(|heading| heading.first_line_num()..=heading.line_num)
            .collect();
        let is_heading_line_num = |line_number: usize| -> bool {
            line_number
                .checked_sub(1)
                .and_then(|idx| ctx.lines.get(idx))
                .is_some_and(|line| line.heading.is_some() || line.is_setext_heading_text)
                || span_containing(&quoted_heading_spans, line_number).is_some()
        };

        // Use pre-computed table blocks from context
        // We need this for both the table skip check AND the paragraphs check
        let table_blocks = &ctx.table_blocks;
        let mut table_lines_set = std::collections::HashSet::new();
        for table in table_blocks {
            table_lines_set.insert(table.header_line + 1);
            table_lines_set.insert(table.delimiter_line + 1);
            for &line in &table.content_lines {
                table_lines_set.insert(line + 1);
            }
        }

        let defined_references = Self::defined_reference_labels(ctx);

        // Process candidate lines for line length checks
        'line_loop: for &line_idx in &candidate_lines {
            let line_number = line_idx + 1;
            let line = lines[line_idx];

            // Calculate actual line length (used in warning messages)
            let effective_length = self.calculate_effective_length(line);

            // Pick the context-specific limit: heading > code-block > paragraph.
            // Headings dominate over code-block context if a setext underline ever
            // overlaps a fenced range (defensive — these are mutually exclusive in
            // practice, but the explicit ordering documents intent).
            let is_heading_line = is_heading_line_num(line_number);
            let in_code_block = ctx.line_info(line_number).is_some_and(|info| info.in_code_block);
            let line_limit = if is_heading_line {
                effective_config.effective_heading_line_length().get()
            } else if in_code_block {
                effective_config.effective_code_block_line_length().get()
            } else {
                effective_config.line_length.get()
            };

            // A context-specific limit of 0 means "unlimited for this context".
            if line_limit == 0 {
                continue;
            }

            // Front matter is data: measure the whole line before applying
            // Markdown's unwrappable-line and trailing-token exemptions.
            if ctx.lines[line_idx].in_front_matter {
                if effective_length > line_limit {
                    let (start_line, start_col, end_line, end_col) =
                        calculate_excess_range(line_number, line, line_limit);
                    warnings.push(LintWarning {
                        rule_name: Some(self.name().to_string()),
                        message: format!("Line length {effective_length} exceeds {line_limit} characters"),
                        line: start_line,
                        column: start_col,
                        end_line,
                        end_column: end_col,
                        severity: Severity::Warning,
                        fix: front_matter_fixes.remove(&line_idx),
                    });
                }
                continue;
            }

            // Stern mode: like default, but the trailing-token forgiveness is
            // disabled — a line with whitespace that exceeds the limit is a
            // violation even if the excess is the final token. The "unwrappable"
            // line exemption (single token, optionally prefixed by # or >) is
            // still honored. Strict overrides stern entirely.
            if effective_config.stern && !effective_config.strict && is_unwrappable_line(line) {
                continue;
            }

            // Trailing-token forgiveness: only in default mode (not strict, not stern).
            // If the line only exceeds the limit because of a long token at the end
            // (URL, link chain, identifier), it passes. This matches markdownlint's
            // behavior: line.replace(/\S*$/u, "#")
            let check_length = if effective_config.strict || effective_config.stern {
                effective_length
            } else {
                match line.rfind(char::is_whitespace) {
                    Some(pos) => {
                        let ws_char = line[pos..].chars().next().unwrap();
                        let prefix_end = pos + ws_char.len_utf8();
                        self.calculate_string_length(&line[..prefix_end]) + 1
                    }
                    None => 1, // No whitespace — entire line is a single token
                }
            };

            // Skip lines where the check length is within the limit
            if check_length <= line_limit {
                continue;
            }

            // Ignore inline link/image URLs: suppress when excess comes entirely from inline URLs.
            // Disabled by `strict` (all forgiveness off) and by `ignore_link_urls = false`
            // (count link/image URLs toward the line length so such lines are flagged).
            if !effective_config.strict && effective_config.ignore_link_urls {
                let length_without_urls = self.length_without_inline_link_urls(effective_length, line_number, ctx);
                if length_without_urls <= line_limit {
                    continue;
                }
            }

            // Inline code spans cannot be wrapped, so reflow cannot shorten a line
            // whose excess length is one. When code-span checking is disabled,
            // suppress a violation that would fit once inline code spans are excluded.
            if !effective_config.code_spans {
                let code_span_width: usize = ctx
                    .source_code_spans()
                    .iter()
                    .filter(|span| span.line == line_number && span.end_line == line_number)
                    .map(|span| self.calculate_string_length(&ctx.content[span.byte_offset..span.byte_end]))
                    .sum();
                if effective_length.saturating_sub(code_span_width) <= line_limit {
                    continue;
                }
            }

            // Skip mkdocstrings and pymdown blocks (already handled by LintContext)
            if ctx.lines[line_idx].in_mkdocstrings || ctx.lines[line_idx].in_pymdown_block {
                continue;
            }

            // Skip MyST comments, targets and block breaks: structural lines, not prose
            if ctx.lines[line_idx].is_myst_structural_line() {
                continue;
            }

            // Link reference definitions are always exempt, even in strict mode.
            // There's no way to shorten them without breaking the URL.
            // Also check after stripping list markers, since list items may
            // contain link ref defs as their content.
            {
                let trimmed = line.trim();
                if trimmed.starts_with('[') && trimmed.contains("]:") && LINK_REF_PATTERN.is_match(trimmed) {
                    continue;
                }
                if is_list_item(trimmed) {
                    let (_, content) = extract_list_marker_and_content(trimmed);
                    let content_trimmed = content.trim();
                    if content_trimmed.starts_with('[')
                        && content_trimmed.contains("]:")
                        && LINK_REF_PATTERN.is_match(content_trimmed)
                    {
                        continue;
                    }
                }
            }

            // Skip various block types efficiently
            if !effective_config.strict {
                // Lines whose only content is a link/image are exempt.
                // After stripping list markers, blockquote markers, and emphasis,
                // if only a link or image remains, there is no way to shorten it.
                if is_standalone_link_or_image_line(ctx, line_number) {
                    continue;
                }

                // Lines consisting entirely of HTML tags are exempt.
                // Badge lines, images with attributes, and similar inline HTML
                // are long due to URLs in attributes and can't be meaningfully shortened.
                if is_html_only_line(line) {
                    continue;
                }

                // Skip setext heading underlines
                if !line.trim().is_empty() && line.trim().chars().all(|c| c == '=' || c == '-') {
                    continue;
                }

                // Skip block elements according to config flags
                // The flags mean: true = check these elements, false = skip these elements
                // So we skip when the flag is FALSE and the line is in that element type
                if (!effective_config.headings && is_heading_line_num(line_number))
                    || (!effective_config.code_blocks
                        && ctx.line_info(line_number).is_some_and(|info| info.in_code_block))
                    || (!effective_config.tables && table_lines_set.contains(&line_number))
                    || (!effective_config.math_blocks && self.line_is_display_math(line_number, ctx, &effective_config))
                    || ctx.line_info(line_number).is_some_and(|info| info.in_html_block)
                    || ctx.line_info(line_number).is_some_and(|info| info.in_html_comment)
                    || ctx.line_info(line_number).is_some_and(|info| info.in_esm_block)
                    || ctx.line_info(line_number).is_some_and(|info| info.in_jsx_expression)
                    || ctx.line_info(line_number).is_some_and(|info| info.in_jsx_block)
                    || ctx.line_info(line_number).is_some_and(|info| info.in_mdx_comment)
                    || ctx.line_info(line_number).is_some_and(|info| info.in_pymdown_block)
                {
                    continue;
                }

                // Check if this is a paragraph/regular text line
                // If paragraphs = false, skip lines that are NOT in special blocks
                // Blockquote content is treated as paragraph text, so it's not
                // included in the special blocks list here.
                if !effective_config.paragraphs {
                    let is_special_block = is_heading_line_num(line_number)
                        || ctx.line_info(line_number).is_some_and(|info| info.in_code_block)
                        || table_lines_set.contains(&line_number)
                        || ctx.line_info(line_number).is_some_and(|info| info.in_html_block)
                        || ctx.line_info(line_number).is_some_and(|info| info.in_html_comment)
                        || ctx.line_info(line_number).is_some_and(|info| info.in_esm_block)
                        || ctx.line_info(line_number).is_some_and(|info| info.in_jsx_expression)
                        || ctx.line_info(line_number).is_some_and(|info| info.in_jsx_block)
                        || ctx.line_info(line_number).is_some_and(|info| info.in_mdx_comment)
                        || ctx
                            .line_info(line_number)
                            .is_some_and(super::super::lint_context::types::LineInfo::in_mkdocs_container);

                    // Skip regular paragraph text when paragraphs = false
                    if !is_special_block {
                        continue;
                    }
                }

                // Skip blockquote lines when blockquotes = false.
                // Also skip lazy continuation lines that belong to a blockquote
                // (lines without `>` prefix that follow a blockquote line).
                if !effective_config.blockquotes {
                    if ctx.lines[line_number - 1].blockquote.is_some() {
                        continue;
                    }
                    // Check for lazy continuation: scan backwards through
                    // non-blank lines to find if this paragraph started with
                    // a blockquote marker
                    if !line.trim().is_empty() {
                        let mut scan = line_number.saturating_sub(2);
                        loop {
                            if ctx.lines[scan].blockquote.is_some() {
                                // Found a blockquote ancestor — this is a lazy continuation
                                continue 'line_loop;
                            }
                            if lines[scan].trim().is_empty() || scan == 0 {
                                break;
                            }
                            scan -= 1;
                        }
                    }
                }

                // Skip lines that are only a URL, image ref, or link ref
                if self.should_ignore_line(line, lines, line_idx, ctx) {
                    continue;
                }
            }

            // In sentence-per-line mode, check if this is a single long sentence
            // If so, emit a warning without a fix (user must manually rephrase)
            if effective_config.reflow_mode == ReflowMode::SentencePerLine {
                let sentences = split_into_sentences_with_link_text(
                    line.trim(),
                    Some(&defined_references),
                    effective_config.require_sentence_capital,
                    effective_config.cjk_soft_break,
                    effective_config.sentence_syntax(ctx.flavor),
                    &effective_config.abbreviations_for_reflow(),
                );
                if sentences.len() == 1 {
                    // Single sentence that's too long - warn but don't auto-fix
                    let message = format!("Line length {effective_length} exceeds {line_limit} characters");

                    let (start_line, start_col, end_line, end_col) =
                        calculate_excess_range(line_number, line, line_limit);

                    warnings.push(LintWarning {
                        rule_name: Some(self.name().to_string()),
                        message,
                        line: start_line,
                        column: start_col,
                        end_line,
                        end_column: end_col,
                        severity: Severity::Warning,
                        fix: None, // No auto-fix for long single sentences
                    });
                    continue;
                }
                // Multiple sentences will be handled by paragraph-based reflow
                continue;
            }

            // In semantic-line-breaks mode, skip per-line checks —
            // all reflow is handled at the paragraph level with cascading splits
            if effective_config.reflow_mode == ReflowMode::SemanticLineBreaks {
                continue;
            }
            // Sentence packing is checked against the actual paragraph replacement.
            // An indivisible sentence may exceed the soft budget without a warning.
            if effective_config.reflow
                && effective_config.reflow_mode == ReflowMode::SentencePack
                && !is_heading_line
                && !in_code_block
                && !table_lines_set.contains(&line_number)
                && !self.line_is_display_math(line_number, ctx, &effective_config)
            {
                continue;
            }

            // Don't provide fix for individual lines when reflow is enabled
            // Paragraph-based fixes will be handled separately
            let fix = None;

            let message = format!("Line length {effective_length} exceeds {line_limit} characters");

            // Calculate precise character range for the excess portion
            let (start_line, start_col, end_line, end_col) = calculate_excess_range(line_number, line, line_limit);

            warnings.push(LintWarning {
                rule_name: Some(self.name().to_string()),
                message,
                line: start_line,
                column: start_col,
                end_line,
                end_column: end_col,
                severity: Severity::Warning,
                fix,
            });
        }

        // If reflow is enabled, generate paragraph-based fixes
        if effective_config.reflow {
            self.add_reflow_warnings(ctx, &effective_config, &mut warnings, None);
        }

        Ok(warnings)
    }

    fn fixes_from_diagnostics(&self) -> bool {
        true
    }

    fn fix(&self, ctx: &crate::lint_context::LintContext) -> Result<String, LintError> {
        // For CLI usage, apply fixes from warnings
        // LSP will use the warning-based fixes directly
        let warnings = self.check(ctx)?;
        let warnings =
            crate::utils::fix_utils::filter_warnings_by_inline_config(warnings, ctx.inline_config(), self.name());

        // If there are no fixes, return content unchanged
        if !warnings.iter().any(|w| w.fix.is_some()) {
            return Ok(ctx.content.to_string());
        }

        // Apply warning-based fixes
        crate::utils::fix_utils::apply_warning_fixes(ctx.content, &warnings)
            .map_err(|e| LintError::FixFailed(format!("Failed to apply fixes: {e}")))
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn category(&self) -> RuleCategory {
        RuleCategory::Whitespace
    }

    fn should_skip(&self, ctx: &crate::lint_context::LintContext) -> bool {
        self.should_skip_with_config(ctx, &self.config)
    }

    crate::impl_rule_config_sections!(MD013Config);

    fn config_aliases(&self) -> Option<std::collections::HashMap<String, String>> {
        let mut aliases = std::collections::HashMap::new();
        aliases.insert("enable_reflow".to_string(), "reflow".to_string());
        aliases.insert("strict_sentences".to_string(), "require-sentence-capital".to_string());
        aliases.insert("strict-sentences".to_string(), "require-sentence-capital".to_string());
        // Kept in step with the `alias` attributes on `MD013Config::ignore_link_urls`.
        // Serde accepts these spellings, so a config using one is honored; without
        // them here the key validator reports a documented, working key as unknown.
        aliases.insert(
            "semantic-link-understanding".to_string(),
            "ignore-link-urls".to_string(),
        );
        aliases.insert(
            "semantic_link_understanding".to_string(),
            "ignore-link-urls".to_string(),
        );
        aliases.insert("front-matter".to_string(), "frontmatter".to_string());
        aliases.insert("front_matter".to_string(), "frontmatter".to_string());
        Some(aliases)
    }

    fn from_config(config: &crate::config::Config) -> Box<dyn Rule>
    where
        Self: Sized,
    {
        Box::new(Self::configured(config))
    }
}

impl MD013LineLength {
    /// True when `line_num` (1-indexed) sits inside a `$$` span covering more
    /// than one line, as seen by the byte-level math parser.
    fn line_in_multiline_math_span(&self, line_num: usize, ctx: &crate::lint_context::LintContext) -> bool {
        ctx.math_spans_on_line(line_num)
            .iter()
            .any(|span| span.is_display && span.end_line > span.line)
    }

    /// True when `line_num` (1-indexed) holds nothing but display math, whether
    /// that is one line of a multi-line block, a delimiter line, or a whole line
    /// that is a single complete `$$...$$` span. This is what `math-blocks =
    /// false` exempts from the length check.
    ///
    /// rumdl models math twice and the two models miss different containers, so
    /// this consults both. `math_spans()` is byte-level and sees a block opened on
    /// a list marker line (`- $$`), which the line-level map cannot because that
    /// line does not begin with `$$`. `LineInfo::in_math_block` is line-level and
    /// sees a four-space-indented block inside a footnote, which the byte-level
    /// parser reads as an indented code block. Taking the union only ever adds
    /// coverage: neither signal fires on ordinary prose, and an unmatched `$$`
    /// opener is flagged by neither, so a stray delimiter cannot exempt the rest
    /// of the document.
    fn line_is_display_math(
        &self,
        line_num: usize,
        ctx: &crate::lint_context::LintContext,
        config: &MD013Config,
    ) -> bool {
        self.line_holds_only_multiline_math(line_num, ctx)
            || ctx.line_info(line_num).is_some_and(|info| info.in_math_block)
            || (config.bracket_display_math
                && ctx
                    .bracket_display_math_lines()
                    .multiline
                    .get(line_num.saturating_sub(1))
                    .copied()
                    .unwrap_or(false))
            || (config.bracket_display_math
                && ctx
                    .bracket_display_math_lines()
                    .standalone
                    .get(line_num.saturating_sub(1))
                    .copied()
                    .unwrap_or(false))
    }

    /// True when a multi-line `$$` span covers `line_num` (1-indexed) and the line
    /// holds nothing besides that math.
    ///
    /// A delimiter line can carry Markdown outside the delimiter: `$$ trailing
    /// prose` closes a block and then continues in prose, and `leading prose $$`
    /// opens one at the end of a sentence. That prose is ordinary text and counts
    /// toward the line's length like any other, so exempting the whole line would
    /// hide arbitrarily long prose behind a delimiter. The line-level map already
    /// leaves such mixed lines unflagged; this is the byte-level half of the same
    /// judgement.
    fn line_holds_only_multiline_math(&self, line_num: usize, ctx: &crate::lint_context::LintContext) -> bool {
        let Some(info) = ctx.line_info(line_num) else {
            return false;
        };
        let line = info.content(ctx.content);

        ctx.math_spans_on_line(line_num).iter().any(|span| {
            if !span.is_display || span.end_line <= span.line {
                return false;
            }
            if line_num == span.line {
                let before = line.get(..span.byte_offset.saturating_sub(info.byte_offset));
                if !before.is_none_or(|before| Self::only_structure_precedes_math(before, info)) {
                    return false;
                }
            }
            if line_num == span.end_line {
                let after = line.get(span.byte_end.saturating_sub(info.byte_offset)..);
                if !after.is_none_or(|after| after.trim().is_empty()) {
                    return false;
                }
            }
            true
        })
    }

    /// True when the text before a block's opening delimiter is only the structure
    /// the block sits in: indentation, a blockquote marker, or the list marker
    /// introducing it. Such a block still owns its whole line.
    fn only_structure_precedes_math(before: &str, info: &crate::lint_context::LineInfo) -> bool {
        let after_marker =
            crate::utils::blockquote::parse_blockquote_prefix(before).map_or(before, |prefix| prefix.content);
        if after_marker.trim().is_empty() {
            return true;
        }
        info.list_item.as_ref().is_some_and(|item| {
            let mut chars = before.chars();
            chars.by_ref().take(item.content_column).count() == item.content_column && chars.as_str().trim().is_empty()
        })
    }

    /// True when `line_num` (1-indexed) falls inside a display-math block that
    /// spans more than one line.
    ///
    /// Line breaks carry meaning inside such a block: a TeX `%` comment runs to
    /// the end of its line, so joining the lines pulls whatever followed on later
    /// lines into the comment and drops it from the rendered equation, which can
    /// also leave an environment unclosed. Reflow therefore leaves these blocks
    /// alone regardless of the `math_blocks` setting, which governs only whether
    /// their length is reported.
    ///
    /// This is `line_is_display_math` minus the case of a whole line that is one
    /// complete `$$...$$` span, which
    /// [`crate::utils::text_reflow::is_self_contained_display_math_line`]
    /// recognizes. Such a line is a block of its own: it has no internal line
    /// breaks to lose, and reflow keeps it on the line it was written on
    /// through that recognizer rather than through this one.
    fn line_in_multiline_math_block(
        &self,
        line_num: usize,
        ctx: &crate::lint_context::LintContext,
        config: &MD013Config,
    ) -> bool {
        self.line_in_multiline_math_span(line_num, ctx)
            || ctx.line_info(line_num).is_some_and(|info| {
                info.in_math_block && !is_self_contained_display_math_line(info.content(ctx.content))
            })
            || (config.bracket_display_math
                && ctx
                    .bracket_display_math_lines()
                    .multiline
                    .get(line_num.saturating_sub(1))
                    .copied()
                    .unwrap_or(false))
    }

    fn line_is_standalone_bracket_math(
        &self,
        line_num: usize,
        ctx: &crate::lint_context::LintContext,
        config: &MD013Config,
    ) -> bool {
        config.bracket_display_math
            && ctx
                .bracket_display_math_lines()
                .standalone
                .get(line_num.saturating_sub(1))
                .copied()
                .unwrap_or(false)
    }

    /// True when `line_num` (1-based) sits inside a structure whose lines must be
    /// preserved verbatim (code block, front matter, HTML/JSX/MDX block, MkDocs
    /// container, div marker, multi-line math block, ...). Used to keep blockquote
    /// reflow from touching quoted-looking text embedded in such structures.
    fn line_in_verbatim_context(
        &self,
        line_num: usize,
        ctx: &crate::lint_context::LintContext,
        config: &MD013Config,
    ) -> bool {
        if self.line_in_multiline_math_block(line_num, ctx, config) {
            return true;
        }
        ctx.line_info(line_num).is_some_and(|info| {
            info.in_code_block
                || info.in_front_matter
                || info.in_html_block
                || info.in_html_comment
                || ctx.line_overlaps_obsidian_comment(info)
                || info.in_esm_block
                || info.in_jsx_expression
                || info.in_jsx_block
                || info.in_mdx_comment
                || info.in_mkdocstrings
                || info.in_pymdown_block
                || info.in_mkdocs_container()
                || info.is_div_marker
        })
    }

    fn is_blockquote_content_boundary(
        &self,
        content: &str,
        line_num: usize,
        ctx: &crate::lint_context::LintContext,
        config: &MD013Config,
    ) -> bool {
        // A code span still open at the end of the line above proves the
        // parser read on into this one, whatever it starts with.
        if line_num >= 2 && line_ends_in_code_span(ctx, line_num - 2) {
            return false;
        }

        let trimmed = content.trim();

        trimmed.is_empty()
            || self.line_in_verbatim_context(line_num, ctx, config)
            || trimmed.starts_with('#')
            || trimmed.starts_with("```")
            || trimmed.starts_with("~~~")
            || trimmed.starts_with('>')
            || TableUtils::is_potential_table_row_with_flavor(content, ctx.flavor)
            // A GFM table's rows run on without pipes until a blank line or
            // another block, so a quoted row can hold nothing a table needs.
            || ctx.lines.get(line_num - 1).is_some_and(|line| line.in_table_block)
            || is_list_item(trimmed)
            || opens_bare_item(ctx, line_num - 1)
            || is_horizontal_rule(content)
            // A setext underline ends the quoted paragraph. The text decides
            // it: under quoted paragraph text the run is an underline, a dash
            // run anywhere else is a thematic break, and stopping at an equals
            // run that is neither only leaves text unreflowed.
            || is_setext_underline_content(content)
            || (trimmed.starts_with('[') && content.contains("]:"))
            || is_template_directive_only(content)
            || is_standalone_attr_list(content)
            || is_snippet_block_delimiter(content)
            || is_github_alert_marker(trimmed)
            || is_html_only_line(content)
            || self.line_is_standalone_bracket_math(line_num, ctx, config)
            || standalone_link_ends_paragraph(ctx, line_num, config)
    }

    fn generate_blockquote_paragraph_fix(
        &self,
        ctx: &crate::lint_context::LintContext,
        config: &MD013Config,
        lines: &[&str],
        start_idx: usize,
        line_ending: &str,
    ) -> (Option<LintWarning>, usize) {
        let Some(start_bq) = ctx.lines.get(start_idx).and_then(|line| line.blockquote.as_deref()) else {
            return (None, start_idx + 1);
        };
        let target_level = start_bq.nesting_level;
        let defined_references = Self::defined_reference_labels(ctx);

        let mut collected: Vec<CollectedBlockquoteLine> = Vec::new();
        let mut i = start_idx;

        while i < lines.len() {
            if let Some(last) = collected.last()
                && has_hard_break(&last.data.content)
                && !line_ends_in_code_span(ctx, last.line_idx)
            {
                break;
            }

            let line_num = i + 1;
            if line_num > ctx.lines.len() {
                break;
            }

            if lines[i].trim().is_empty() {
                break;
            }

            let line_bq = ctx.lines[i].blockquote.as_deref();
            if let Some(bq) = line_bq {
                if bq.nesting_level != target_level {
                    break;
                }

                if self.is_blockquote_content_boundary(&bq.content, line_num, ctx, config) {
                    break;
                }

                collected.push(CollectedBlockquoteLine {
                    line_idx: i,
                    data: BlockquoteLineData::explicit(blockquote_continuation_line(ctx, i, bq, 0), bq.prefix.clone()),
                });
                i += 1;
                continue;
            }

            let lazy_content = lines[i].trim_start();
            if self.is_blockquote_content_boundary(lazy_content, line_num, ctx, config) {
                break;
            }

            // A lazy line has no container indentation of its own, so a code
            // span crossing into it keeps all of its leading whitespace.
            let strip = continuation_indent_to_strip(ctx, i, lines[i].len() - lazy_content.len(), 0);
            collected.push(CollectedBlockquoteLine {
                line_idx: i,
                data: BlockquoteLineData::lazy(restore_code_span_line_end(
                    ctx,
                    i,
                    trim_preserving_hard_break(&lines[i][strip..]),
                )),
            });
            i += 1;
        }

        if collected.is_empty() {
            return (None, start_idx + 1);
        }

        let next_idx = i;
        let paragraph_start = collected[0].line_idx;
        let end_line = collected[collected.len() - 1].line_idx;
        let line_data: Vec<BlockquoteLineData> = collected.iter().map(|l| l.data.clone()).collect();
        let pieces: Vec<&str> = line_data.iter().map(|d| d.content.as_str()).collect();
        if code_span_runs_into_indentation(&pieces) {
            return (None, next_idx);
        }
        let paragraph_text = Self::join_paragraph_lines(ctx, &pieces, config, &defined_references);

        // A colon-led line with a line of the paragraph before it opens a
        // definition, and joining the lines would flatten the definition list
        // into prose. The paragraph's first line is prose whatever it starts
        // with, since a definition needs a term on the line before it.
        let contains_definition_list = line_data
            .iter()
            .skip(1)
            .any(|d| crate::utils::text_reflow::is_definition_list_marker(&d.content));
        if contains_definition_list || holds_definition_list(ctx, paragraph_start, end_line) {
            return (None, next_idx);
        }

        let contains_snippets = line_data.iter().any(|d| is_snippet_block_delimiter(&d.content));
        if contains_snippets {
            return (None, next_idx);
        }

        let needs_reflow = match config.reflow_mode {
            ReflowMode::SentencePack => true,
            ReflowMode::Normalize => {
                self.normalize_mode_needs_reflow(line_data.iter().map(|d| d.content.as_str()), config)
            }
            ReflowMode::SentencePerLine => {
                let sentences = split_into_sentences_with_link_text(
                    &paragraph_text,
                    Some(&defined_references),
                    config.require_sentence_capital,
                    config.cjk_soft_break,
                    config.sentence_syntax(ctx.flavor),
                    &config.abbreviations_for_reflow(),
                );
                sentences.len() > 1 || line_data.len() > 1
            }
            ReflowMode::SemanticLineBreaks => {
                let sentences = Self::reflow_sentence_count(ctx, &paragraph_text, config, &defined_references);
                sentences > 1
                    || line_data.len() > 1
                    || collected
                        .iter()
                        .any(|l| self.calculate_effective_length(lines[l.line_idx]) > config.line_length.get())
            }
            ReflowMode::Default => collected
                .iter()
                .any(|l| self.calculate_effective_length(lines[l.line_idx]) > config.line_length.get()),
        };

        if !needs_reflow {
            return (None, next_idx);
        }

        let fallback_prefix = start_bq.prefix.clone();
        // Text under a marker with nothing after it is inside the item or outside
        // it according to how far its first line is indented. Rewrapping under
        // the prefix most lines happen to share could move the first line across
        // that boundary, so the first line's prefix is kept.
        let explicit_prefix = if paragraph_start > 0 && opens_bare_item(ctx, paragraph_start - 1) {
            line_data[0].prefix.clone().unwrap_or(fallback_prefix)
        } else {
            dominant_blockquote_prefix(&line_data, &fallback_prefix)
        };
        let continuation_style = blockquote_continuation_style(&line_data);

        let reflow_line_length = if config.line_length.is_unlimited() {
            usize::MAX
        } else {
            config
                .line_length
                .get()
                .saturating_sub(self.calculate_string_length(&explicit_prefix))
                .max(1)
        };

        let mut reflow_options = Self::reflow_options(ctx, config, reflow_line_length);
        if config.reflow_mode == ReflowMode::SentencePack
            && continuation_style == crate::utils::text_reflow::BlockquoteContinuationStyle::Lazy
            && !config.line_length.is_unlimited()
        {
            reflow_options.line_length = config.line_length.get();
            reflow_options.first_line_length = Some(reflow_line_length);
        }

        let reflowed_with_style = reflow_blockquote_with_footnotes(
            &line_data,
            &explicit_prefix,
            continuation_style,
            &reflow_options,
            ctx.spacing_footnote_labels(reflow_options.sentence_double_space),
        );

        if reflowed_with_style.is_empty() {
            return (None, next_idx);
        }

        let reflowed_text = reflowed_with_style.join(line_ending);

        let start_range = ctx.whole_line_byte_range(paragraph_start + 1);
        let end_range = if end_line == lines.len() - 1 && !ctx.content.ends_with('\n') {
            ctx.line_text_byte_range(end_line + 1, 1, lines[end_line].len() + 1)
        } else {
            ctx.whole_line_byte_range(end_line + 1)
        };
        let byte_range = start_range.start..end_range.end;

        let replacement = if end_line < lines.len() - 1 || ctx.content.ends_with('\n') {
            format!("{reflowed_text}{line_ending}")
        } else {
            reflowed_text
        };

        let original_text = &ctx.content[byte_range.clone()];
        if original_text == replacement {
            return (None, next_idx);
        }

        let (warning_line, warning_end_line) = match config.reflow_mode {
            ReflowMode::Normalize => (paragraph_start + 1, end_line + 1),
            ReflowMode::SentencePerLine | ReflowMode::SemanticLineBreaks | ReflowMode::SentencePack => {
                (paragraph_start + 1, end_line + 1)
            }
            ReflowMode::Default => {
                let violating_line = collected
                    .iter()
                    .find(|line| self.calculate_effective_length(lines[line.line_idx]) > config.line_length.get())
                    .map_or(paragraph_start + 1, |line| line.line_idx + 1);
                (violating_line, violating_line)
            }
        };

        let warning = LintWarning {
            rule_name: Some(self.name().to_string()),
            message: match config.reflow_mode {
                ReflowMode::SentencePack => "Paragraph should pack complete sentences".to_string(),
                ReflowMode::Normalize => format!(
                    "Paragraph could be normalized to use line length of {} characters",
                    config.line_length.get()
                ),
                ReflowMode::SentencePerLine => {
                    let num_sentences = split_into_sentences_with_link_text(
                        &paragraph_text,
                        Some(&defined_references),
                        config.require_sentence_capital,
                        config.cjk_soft_break,
                        config.sentence_syntax(ctx.flavor),
                        &config.abbreviations_for_reflow(),
                    )
                    .len();
                    if line_data.len() == 1 {
                        format!("Line contains {num_sentences} sentences (one sentence per line required)")
                    } else {
                        let num_lines = line_data.len();
                        format!(
                            "Paragraph should have one sentence per line (found {num_sentences} sentences across {num_lines} lines)"
                        )
                    }
                }
                ReflowMode::SemanticLineBreaks => {
                    let num_sentences = Self::reflow_sentence_count(ctx, &paragraph_text, config, &defined_references);
                    format!("Paragraph should use semantic line breaks ({num_sentences} sentences)")
                }
                ReflowMode::Default => format!("Line length exceeds {} characters", config.line_length.get()),
            },
            line: warning_line,
            column: 1,
            end_line: warning_end_line,
            end_column: lines[warning_end_line.saturating_sub(1)].chars().count() + 1,
            severity: Severity::Warning,
            fix: Some(crate::rule::Fix::new(byte_range, replacement)),
        };

        (Some(warning), next_idx)
    }

    /// Reflow a single list item that lives inside a blockquote.
    ///
    /// The blockquote paragraph reflow treats a list marker as a content boundary,
    /// so `> - long item ...` is never wrapped even though the identical top-level
    /// item is. This handles that case: it collects one tight, prose-only list item
    /// at the starting blockquote level, reflows the item body to the configured
    /// width, and re-emits it with the blockquote prefix preserved and continuation
    /// lines aligned under the list content.
    ///
    /// Sibling and nested list items end collection and are reflowed independently
    /// by the caller's outer loop (a nested item carries its indent folded into the
    /// blockquote prefix, so it reflows correctly on its own). Items that are not
    /// simple tight prose - those embedding a code block, table, fence, or hard
    /// break - are left untouched (`None`) and the cursor still advances past the
    /// whole item so its inner lines are never reprocessed as loose prose.
    fn generate_blockquote_list_item_fix(
        &self,
        ctx: &crate::lint_context::LintContext,
        config: &MD013Config,
        lines: &[&str],
        start_idx: usize,
        line_ending: &str,
        // One entry per document line, true where a code span crosses one of the
        // line's boundaries. The caller reads them off one pass over the document
        // and shares them across every item, so an item costs no pass of its own.
        code_span_touches: &[bool],
    ) -> (Option<LintWarning>, usize) {
        use crate::utils::blockquote::effective_indent_in_blockquote;

        let Some(start_bq) = ctx.lines.get(start_idx).and_then(|line| line.blockquote.as_deref()) else {
            return (None, start_idx + 1);
        };

        let defined_references = Self::defined_reference_labels(ctx);

        // A `>`-prefixed line can be marked as a blockquote even inside a fenced code
        // block (or other verbatim structure); such content must never be reflowed.
        if self.line_in_verbatim_context(start_idx + 1, ctx, config) {
            return (None, start_idx + 1);
        }

        let target_level = start_bq.nesting_level;

        // The marker line carries the canonical blockquote prefix: its content begins
        // with the list marker, so no list indent has been folded into the prefix.
        let bq_prefix = start_bq.prefix.clone();

        // A thematic break opens with what looks like a bullet marker (`- - -`).
        // It is not a list item, and reflowing it as prose destroys the break.
        // The top-level reflow path applies the same exemption.
        if is_horizontal_rule(&start_bq.content) {
            return (None, start_idx + 1);
        }

        let (marker, first_body) = extract_list_marker_and_content(&start_bq.content);
        if marker.is_empty() {
            return (None, start_idx + 1);
        }
        let marker_width = marker.chars().count();

        // Continuation lines of a checkbox item align under the bullet+checkbox, but
        // are recognized from the bullet width, matching the top-level list reflow.
        let base_marker_width = ["[ ] ", "[x] ", "[X] "]
            .iter()
            .find_map(|cb| marker.find(*cb))
            .unwrap_or(marker_width);

        // Collect the item: the marker line plus its tight prose continuation lines.
        // `end_idx` always tracks the last consumed line so the cursor advances past
        // the entire item, even when it turns out to be too complex to reflow safely.
        // The item's content column within the quote's content, which a code
        // span crossing into a continuation line leaves in place.
        let item_content_col = ctx.lines[start_idx].list_item.as_ref().map_or(0, |item| {
            item.content_column
                .saturating_sub(blockquote_content_start(&start_bq.prefix))
        });
        let ends_with_hard_break = |piece: &str, idx: usize| has_hard_break(piece) && !line_ends_in_code_span(ctx, idx);
        let first_piece = restore_code_span_line_end(ctx, start_idx, trim_preserving_hard_break(&first_body));
        let mut simple = !ends_with_hard_break(&first_piece, start_idx);
        let mut body_pieces: Vec<String> = vec![first_piece];
        let mut end_idx = start_idx;
        let mut i = start_idx + 1;

        while i < lines.len() {
            let Some(bq) = ctx.lines[i].blockquote.as_deref() else {
                // A blank line ends the item.
                if lines[i].trim().is_empty() {
                    break;
                }
                // A lazy continuation (no `>` marker) is too ambiguous to reflow
                // safely. Consume the whole lazy run into this item's span and leave
                // the item untouched, so the caller does not reflow the continuation
                // in isolation and leave the marker line partially fixed.
                simple = false;
                while i < lines.len() && ctx.lines[i].blockquote.is_none() && !lines[i].trim().is_empty() {
                    end_idx = i;
                    i += 1;
                }
                break;
            };
            if bq.nesting_level != target_level {
                break;
            }

            let content = bq.content.as_str();
            if content.trim().is_empty() {
                // Blank quoted line ends the tight paragraph. A following indented
                // paragraph (loose item) is reflowed on its own by the prose path.
                break;
            }

            // A code span still open at the end of the line above proves the
            // parser read on into this line, so it is text of this item however
            // it is spelled and however far it is indented.
            let continues_code_span = line_ends_in_code_span(ctx, i - 1);
            let eff_indent = effective_indent_in_blockquote(lines[i], target_level, 0);
            if eff_indent < base_marker_width && !continues_code_span {
                // Dedented: a sibling list item or text outside this item. Stop here
                // and let the outer loop classify it.
                break;
            }
            if is_list_item(content) && !continues_code_span {
                // A nested list item: its own item, handled independently. A
                // line a code span runs on into is text of this item instead.
                break;
            }

            // An embedded structure (code block, table, fence, nested quote, ...)
            // means the item is not simple prose: keep consuming so the cursor clears
            // the whole structure, but do not produce a fix.
            if self.is_blockquote_content_boundary(content, i + 1, ctx, config) {
                simple = false;
            }

            // A line short of the item's content column continues its paragraph
            // lazily, and the item takes none of its indentation.
            let content_col_reached = if eff_indent >= item_content_col {
                item_content_col
            } else {
                0
            };
            let piece = blockquote_continuation_line(ctx, i, bq, content_col_reached);
            if ends_with_hard_break(&piece, i) {
                simple = false;
            }
            body_pieces.push(piece);
            end_idx = i;
            i += 1;
        }

        let next_idx = end_idx + 1;

        if !simple || holds_definition_list(ctx, start_idx, end_idx) || code_span_runs_into_indentation(&body_pieces) {
            return (None, next_idx);
        }

        let exceeds_limit =
            || (start_idx..=end_idx).any(|idx| self.calculate_effective_length(lines[idx]) > config.line_length.get());
        let body_text = Self::join_paragraph_lines(ctx, &body_pieces, config, &defined_references);
        let body_text = trim_breakable_whitespace(&body_text);

        // A body line that is one whole `$$...$$` expression renders as a display
        // block, so it holds a line of its own and the prose on either side of it
        // is reflowed separately. So does a link reference definition opening the
        // body, which ends at its line: text joined onto its destination would turn
        // it into visible text. Each segment carries whether it is such a line,
        // kept as written. A line touched by a code span crossing one of its
        // boundaries is code, not a display block. The pieces are the consecutive
        // lines from `start_idx`, one piece each.
        let body_segments: Vec<(bool, Vec<&str>)> = {
            let mut segments: Vec<(bool, Vec<&str>)> = Vec::new();
            let mut current: Vec<&str> = Vec::new();
            let mut in_leading_definitions = true;
            for (offset, piece) in body_pieces.iter().enumerate() {
                in_leading_definitions &= may_be_link_ref_def(piece);
                let is_display_math = (is_self_contained_display_math_line(piece)
                    || self.line_is_standalone_bracket_math(start_idx + offset + 1, ctx, config))
                    && !line_touches_multiline_code_span(code_span_touches, start_idx + offset + 1);
                if in_leading_definitions || is_display_math {
                    if !current.is_empty() {
                        segments.push((false, std::mem::take(&mut current)));
                    }
                    segments.push((true, vec![piece.trim_start()]));
                } else {
                    current.push(piece.as_str());
                }
            }
            if !current.is_empty() {
                segments.push((false, current));
            }
            segments
        };
        let holds_own_line = body_segments.iter().any(|(own_line, _)| *own_line);

        // Some bodies cannot be shortened and must stay verbatim, matching the
        // exemptions the top-level list reflow applies: link reference definitions
        // always, and (in non-strict mode) standalone links/images and HTML-only
        // lines. Reflowing a link reference definition would split it after the
        // colon/URL and break the definition.
        let is_link_ref_def =
            body_text.starts_with('[') && body_text.contains("]:") && LINK_REF_PATTERN.is_match(body_text);
        let raw_marker_line = lines[start_idx];
        let body_is_unwrappable = is_link_ref_def
            || standalone_link_ends_paragraph(ctx, start_idx + 1, config)
            || (!config.strict && is_html_only_line(raw_marker_line));
        if body_is_unwrappable {
            return (None, next_idx);
        }

        let needs_reflow = match config.reflow_mode {
            ReflowMode::SentencePack => true,
            ReflowMode::Normalize => body_pieces.len() > 1 || exceeds_limit(),
            ReflowMode::Default => exceeds_limit(),
            ReflowMode::SentencePerLine => {
                split_into_sentences_with_link_text(
                    body_text,
                    Some(&defined_references),
                    config.require_sentence_capital,
                    config.cjk_soft_break,
                    config.sentence_syntax(ctx.flavor),
                    &config.abbreviations_for_reflow(),
                )
                .len()
                    > 1
                    || body_pieces.len() > 1
            }
            ReflowMode::SemanticLineBreaks => {
                Self::reflow_sentence_count(ctx, body_text, config, &defined_references) > 1
                    || body_pieces.len() > 1
                    || exceeds_limit()
            }
        };
        if !needs_reflow {
            return (None, next_idx);
        }

        // Apply MD030 list-marker spacing in the spacing-normalizing modes, mirroring
        // the top-level list reflow: derive the post-marker spacing from MD030 and let
        // the continuation indent follow the resulting content width. Default MD030 (a
        // single space) leaves the marker unchanged. MkDocs keeps its rigid indent.
        let (marker, marker_width) = if matches!(config.reflow_mode, ReflowMode::Default | ReflowMode::Normalize)
            && !ctx.flavor.requires_strict_list_indent()
        {
            let is_ordered = marker.starts_with(|c: char| c.is_ascii_digit());
            // Bullet/number portion only (e.g. `-`, `1.`); the checkbox is content.
            let bullet = marker.split(' ').next().unwrap_or("");
            let bullet_len = bullet.chars().count();
            let checkbox_tail = &marker[base_marker_width..];
            // Decide single- vs multi-line spacing from the rewritten shape. This path
            // only handles a single tight prose paragraph (structural or multi-paragraph
            // items set `simple = false` and bail out above), so the emitted item stays
            // multi-line solely when the joined body wraps past one line. A multi-line
            // *source* that collapses onto the marker line must use MD030's single-line
            // spacing, matching the top-level reflow. The wrap test measures at the
            // single-line content column so it does not depend on the spacing chosen here.
            let single_col = self.calculate_string_length(&bq_prefix)
                + bullet_len
                + self.list_spacing.expected_spaces(is_ordered, false, bullet_len)
                + checkbox_tail.chars().count();
            // A display-math line or a definition always holds a line of its own,
            // so an item that carries one spans several lines whatever the joined
            // body measures.
            let is_multi = holds_own_line
                || (!body_text.is_empty()
                    && self.calculate_effective_length(&format!("{}{body_text}", " ".repeat(single_col)))
                        > config.line_length.effective_limit());
            let spaces = self.list_spacing.expected_spaces(is_ordered, is_multi, bullet_len);
            let new_marker = format!("{bullet}{}{checkbox_tail}", " ".repeat(spaces));
            let width = new_marker.chars().count();
            (new_marker, width)
        } else {
            (marker, marker_width)
        };

        // The fix rewrites only this paragraph, so every later line of the quote
        // keeps its indentation. A marker that moves the item's content column past
        // one of them changes the block that line belongs to: `>   7. b` beside
        // `> -   item` opens a list after the item, and beside `> - item` a list
        // nested in it. Such an item keeps its marker as written.
        let (marker, marker_width) = match source_list_marker(&start_bq.content) {
            Some(source) => {
                let source_col = if item_content_col > 0 {
                    item_content_col
                } else {
                    source.content_col
                };
                let (low, high) = (source_col.min(marker_width), source_col.max(marker_width));
                let moves_a_later_line = ctx.lines[next_idx..]
                    .iter()
                    .zip(&lines[next_idx..])
                    .map_while(|(info, line)| {
                        info.blockquote
                            .as_deref()
                            .filter(|bq| bq.nesting_level >= target_level)
                            .map(|bq| (bq, line))
                    })
                    .any(|(bq, line)| {
                        let indent = effective_indent_in_blockquote(line, target_level, 0);
                        bq.nesting_level == target_level
                            && !bq.content.trim().is_empty()
                            && (low..high).contains(&indent)
                    });
                if moves_a_later_line {
                    (source.text, source.content_col)
                } else {
                    (marker, marker_width)
                }
            }
            None => (marker, marker_width),
        };

        let prefix_width = self.calculate_string_length(&bq_prefix) + self.calculate_string_length(&marker);
        let reflow_line_length = if config.line_length.is_unlimited() {
            usize::MAX
        } else {
            config.line_length.get().saturating_sub(prefix_width).max(1)
        };

        let reflow_options = Self::reflow_options(ctx, config, reflow_line_length);

        // A segment holding a line of its own is emitted as written; a prose
        // segment is joined and reflowed on its own, so the prose above and below
        // it wraps within its own paragraph.
        let mut reflowed: Vec<String> = Vec::new();
        let mut rewritten_sentence_count = 0;
        for (own_line, segment) in &body_segments {
            if *own_line {
                reflowed.push(segment[0].to_string());
                continue;
            }
            let segment_text = Self::join_paragraph_lines(ctx, segment, config, &defined_references);
            let segment_text = trim_breakable_whitespace(&segment_text);
            if segment_text.is_empty() {
                continue;
            }
            let segment_reflowed = Self::reflow_document_line(ctx, segment_text, &reflow_options);
            if matches!(
                config.reflow_mode,
                ReflowMode::SentencePerLine | ReflowMode::SemanticLineBreaks
            ) && segment_reflowed.iter().map(String::as_str).ne(segment.iter().copied())
            {
                rewritten_sentence_count += Self::reflow_sentence_count(ctx, segment_text, config, &defined_references);
            }
            reflowed.extend(segment_reflowed);
        }
        if reflowed.is_empty() {
            return (None, next_idx);
        }

        let continuation_indent = " ".repeat(marker_width);
        let reflowed_text = reflowed
            .iter()
            .enumerate()
            .map(|(idx, line)| {
                if idx == 0 {
                    format!("{bq_prefix}{marker}{line}")
                } else {
                    format!("{bq_prefix}{continuation_indent}{line}")
                }
            })
            .collect::<Vec<_>>()
            .join(line_ending);

        let start_range = ctx.whole_line_byte_range(start_idx + 1);
        let end_range = if end_idx == lines.len() - 1 && !ctx.content.ends_with('\n') {
            ctx.line_text_byte_range(end_idx + 1, 1, lines[end_idx].len() + 1)
        } else {
            ctx.whole_line_byte_range(end_idx + 1)
        };
        let byte_range = start_range.start..end_range.end;

        let replacement = if end_idx < lines.len() - 1 || ctx.content.ends_with('\n') {
            format!("{reflowed_text}{line_ending}")
        } else {
            reflowed_text
        };

        let original_text = &ctx.content[byte_range.clone()];
        if original_text == replacement {
            return (None, next_idx);
        }

        let message = match config.reflow_mode {
            ReflowMode::SentencePack => "List item should pack complete sentences".to_string(),
            ReflowMode::Normalize => format!(
                "Paragraph could be normalized to use line length of {} characters",
                config.line_length.get()
            ),
            ReflowMode::SentencePerLine => {
                let num_sentences = rewritten_sentence_count;
                format!("List item should have one sentence per line (found {num_sentences} sentences)")
            }
            ReflowMode::SemanticLineBreaks => {
                let num_sentences = rewritten_sentence_count;
                format!("List item should use semantic line breaks ({num_sentences} sentences)")
            }
            ReflowMode::Default => format!("Line length exceeds {} characters", config.line_length.get()),
        };

        let warning = LintWarning {
            rule_name: Some(self.name().to_string()),
            message,
            line: start_idx + 1,
            column: 1,
            end_line: end_idx + 1,
            end_column: lines[end_idx].chars().count() + 1,
            severity: Severity::Warning,
            fix: Some(crate::rule::Fix::new(byte_range, replacement)),
        };

        (Some(warning), next_idx)
    }

    fn configured(config: &crate::config::Config) -> Self {
        let rule_config = MD013Config::from_document_config(config);
        let mut rule = Self::from_config_struct(rule_config);
        // Pull list-marker spacing from MD030 (via the shared serde config loader)
        // so reflow rewrites list items with the configured spacing rather than a
        // hard-coded single space.
        rule.list_spacing = crate::rule_config_serde::load_rule_config::<MD030Config>(config);
        rule
    }

    /// Manual editor actions use the same document plan and vetoes as automatic
    /// fixes. When automatic reflow is on, a missing fix is already a decision.
    #[cfg(feature = "native")]
    pub(crate) fn manual_reflow(
        config: &crate::config::Config,
        flavor: crate::config::MarkdownFlavor,
        text: &str,
        selected: &HashSet<usize>,
    ) -> (Vec<crate::rule::Fix>, HashSet<usize>) {
        let mut rule = Self::configured(config);
        if rule.config.reflow {
            return Default::default();
        }
        rule.config.reflow = true;
        let ctx = crate::lint_context::LintContext::new(text, flavor, None);
        let mut warnings = Vec::new();
        let resolved = ctx.kramdown_reflow_context();
        let eligible = rule.add_reflow_warnings(
            resolved.as_ref().unwrap_or(&ctx),
            &rule.config,
            &mut warnings,
            Some(selected),
        );
        (warnings.into_iter().filter_map(|w| w.fix).collect(), eligible)
    }

    fn add_reflow_warnings(
        &self,
        ctx: &crate::lint_context::LintContext,
        config: &MD013Config,
        warnings: &mut Vec<LintWarning>,
        selected: Option<&HashSet<usize>>,
    ) -> HashSet<usize> {
        let resolved = footnotes::enclosing_fences(ctx);
        let ctx = resolved.as_ref().unwrap_or(ctx);
        let mut targets = ReflowTargets {
            selected,
            ..Default::default()
        };
        let mut retained_lines = HashSet::new();
        let mut plan = layout::ReflowPlan::new(ctx);
        if let Some(dialect) = config.sentence_attr_guard(ctx.flavor) {
            plan.guard_attr_lists(ctx, dialect);
        }
        let table_lines = &plan.blocks.tables;
        let paragraph_warnings =
            self.generate_paragraph_fixes(ctx, config, ctx.raw_lines(), &plan, &mut retained_lines, &mut targets);
        let mut conflicts = plan.conflicts(ctx, paragraph_warnings.iter().filter_map(|pw| pw.fix.as_ref()));
        conflicts.extend(plan.attr_conflicts(ctx, paragraph_warnings.iter().filter_map(|pw| pw.fix.as_ref())));
        // Merge paragraph warnings with line warnings, removing duplicates
        for mut pw in paragraph_warnings {
            // Keep the original line warnings if the assembled changes
            // would alter a protected block or an abbreviation.
            if pw.fix.as_ref().is_some_and(|fix| conflicts.contains(&fix.range.start)) {
                continue;
            }
            // A list or quote can span a comment even when its first
            // line is visible. Keep the line warning without this edit.
            if pw
                .fix
                .as_ref()
                .is_some_and(|fix| ctx.overlaps_obsidian_comment(fix.range.start, fix.range.end))
            {
                continue;
            }
            // A diagnostic may start after a table or directive that its
            // edit covers. Test the original byte range before clearing a fix.
            let affected_lines = pw.fix.as_ref().map_or(pw.line..=pw.end_line, |fix| {
                let first = ctx.line_number_at_offset(fix.range.start);
                let last_byte = fix.range.end.saturating_sub(1).max(fix.range.start);
                first..=ctx.line_number_at_offset(last_byte)
            });
            if ctx.flavor == crate::config::MarkdownFlavor::MDG
                && affected_lines
                    .clone()
                    .any(|line_number| is_potential_mdg_step(ctx, line_number))
            {
                // Keep reporting the excessive line, but do not offer a fix
                // whose replacement would split a Gherkin step across lines.
                pw.fix = None;
            }
            if affected_lines.clone().any(|line_number| {
                let idx = line_number - 1;
                table_lines.get(idx).copied().unwrap_or(false)
                    && !ctx.lines[idx].in_table_block
                    && !retained_lines.contains(&line_number)
            }) {
                // A table rumdl's table detection does not see is no
                // paragraph to reformat: rewrapping its header or joining
                // its rows would turn it back into prose, or into a
                // different table. The line warnings stand as they would
                // for any table.
                continue;
            }
            // The inline-config filter judges a warning by the lines it is
            // reported on, and default mode reports one over-long line while
            // its fix replaces the whole paragraph. So the fix is judged here,
            // by the lines its byte range covers: when one of them is disabled
            // the fix is withheld and the warning stays, which keeps an
            // over-long enabled line reported. The range is end-exclusive, so
            // the line starting where it ends is not one of them. A line
            // that a line-scoped directive exempts from another rule counts
            // too: rewrapping would move its text off the line the
            // directive covers and the other rule would report it again.
            let fix_rewrites_disabled_line = pw.fix.is_some()
                && affected_lines.clone().any(|line_number| {
                    ctx.inline_config().is_rule_disabled(self.name(), line_number)
                        || ctx.inline_config().has_line_scoped_disable(line_number)
                });
            if fix_rewrites_disabled_line {
                pw.fix = None;
            }
            // Span-reported paragraph warnings touching a disabled line still
            // reach inline-config filtering for disable-comment accounting.
            // Keep the original per-line warnings in that case so enabled
            // over-long lines remain visible after the span warning is filtered.
            let touches_disabled_line = (pw.line..=pw.end_line)
                .any(|line_number| ctx.inline_config().is_rule_disabled(self.name(), line_number));
            if selected.is_none() && !touches_disabled_line {
                // An edit can span a paragraph whose source it preserves.
                // Keep the independent length warnings on those lines.
                warnings.retain(|w| w.line < pw.line || w.line > pw.end_line || retained_lines.contains(&w.line));
            }
            warnings.push(pw);
        }
        targets.eligible
    }

    /// Generate paragraph-based fixes
    fn generate_paragraph_fixes(
        &self,
        ctx: &crate::lint_context::LintContext,
        config: &MD013Config,
        lines: &[&str],
        plan: &layout::ReflowPlan,
        retained_lines: &mut HashSet<usize>,
        targets: &mut ReflowTargets<'_>,
    ) -> Vec<LintWarning> {
        let selected = targets.selected;
        let mut warnings = Vec::new();
        let defined_references = Self::defined_reference_labels(ctx);
        // A line touched by a code span crossing one of its boundaries is code
        // however it is spelled, so a `$$...$$` expression on one is no display
        // block.
        let code_span_touches = crate::utils::text_reflow::lines_touching_multiline_code_span(ctx.content);

        let regions = &plan.blocks;
        let table_lines = &regions.tables;
        let unsafe_footnote_wrap = |source: &[&str], output: &[String]| {
            // Joining a standalone marker with the next line can turn
            // ordinary text into a container header.
            if ctx.flavor == crate::config::MarkdownFlavor::MkDocs
                && output.iter().any(|line| footnotes::mkdocs_header(line))
            {
                return true;
            }
            // The general wrapper can expose an abbreviation as a list marker.
            // Keep the sequence of initials that start lines intact.
            let marker = |line: &str| {
                line.split_ascii_whitespace()
                    .next()
                    .filter(|word| word.len() == 2 && crate::utils::text_reflow::pandoc_abbreviation(word))
                    .map(|word| word.as_bytes()[0])
            };
            if ctx.flavor.is_pandoc_compatible()
                && (!source
                    .iter()
                    .filter_map(|line| marker(line))
                    .eq(output.iter().filter_map(|line| marker(line)))
                    || !layout::list_markers(ctx.flavor, source.iter().copied())
                        .eq(layout::list_markers(ctx.flavor, output.iter().map(String::as_str))))
            {
                return true;
            }
            output.iter().skip(1).any(|line| {
                let line = line.trim();
                (ctx.flavor.is_pandoc_compatible()
                    && line
                        .strip_prefix(['~', ':'])
                        .is_some_and(|rest| rest.is_empty() || rest.starts_with([' ', '\t'])))
                    || (ctx.flavor.supports_attr_lists() && line.starts_with('{') && line.ends_with('}'))
            })
        };
        let protect_tabs = ctx.content.contains('\t');
        let protected_boundary = |idx| plan.tab_break(idx);
        let protected_paragraph = |range| plan.protected_paragraph(range);
        let protected_source = |paragraph: &[(String, usize)]| {
            let range = paragraph.first()?.1 - 1..paragraph.last()?.1;
            (selected.is_some_and(|selection| !paragraph.iter().any(|(_, line)| selection.contains(line)))
                || protected_paragraph(range.clone())
                // A definition interrupts list prose. Joining it to the
                // preceding line would turn its label into ordinary text.
                || (matches!(ctx.flavor, crate::config::MarkdownFlavor::Standard | crate::config::MarkdownFlavor::MkDocs)
                    && ctx.footnote_lines.get(ctx.footnote_lines.partition_point(|note| note.start <= range.start))
                        .is_some_and(|note| note.start < range.end))
                || (ctx.lines[range.start].in_footnote_definition
                    && paragraph.len() > 1
                    && code_span_runs_into_indentation(&paragraph.iter().map(|(text, _)| text).collect::<Vec<_>>()))
                || (protect_tabs
                    && crate::utils::text_reflow::has_literal_tab(ctx, paragraph.iter().map(|(s, _)| s.as_str()))))
            .then(|| lines[range].iter().map(ToString::to_string))
        };

        let in_list = |line_idx: usize| {
            let offset = ctx.lines[line_idx].byte_offset;
            ctx.is_in_list_block(line_idx + 1)
                || (ctx.flavor == crate::config::MarkdownFlavor::Standard
                    && in_parsed_item(&regions.parsed_items, offset))
        };

        // A blank line can separate paragraphs, literal text or even cells
        // in a multiline table. Require positive evidence for the entire
        // document once, including syntax after the paragraph being wrapped.
        let finite_layout = !config.line_length.is_unlimited() && config.cjk_soft_break == CjkSoftBreak::Space;
        let semantic_layout = config.reflow_mode == ReflowMode::SemanticLineBreaks && finite_layout;
        let pandoc_wrap = ctx.flavor.is_pandoc_compatible()
            && finite_layout
            && matches!(config.reflow_mode, ReflowMode::Default | ReflowMode::Normalize)
            && ctx.content.contains('.');
        let prose_only = (semantic_layout || pandoc_wrap)
            // Python-Markdown metadata can start with an unfenced key.
            && ctx.content.split_ascii_whitespace().next().is_none_or(|word| !word.ends_with(':'))
            && lines.iter().enumerate().all(|(idx, line)| {
                if line.trim_matches([' ', '\t']).is_empty() {
                    return true;
                }
                let info = &ctx.lines[idx];
                info.is_paragraph_context()
                    && !in_list(idx)
                    && info.blockquote.is_none()
                    && !info.in_flavor_container()
                    && !info.in_jsx_block
                    && !info.in_esm_block
                    && !protected_boundary(idx)
                    // A wrap can also expose a new module statement.
                    && !(ctx.flavor.supports_esm_blocks()
                        && line.split_ascii_whitespace().any(|word| matches!(word, "import" | "export")))
                    && !info.in_footnote_definition
                    && !info.in_markdown_span
                    && crate::utils::text_reflow::is_plain_prose_line(line)
            });

        let prose_options =
            (prose_only && semantic_layout).then(|| Self::reflow_options(ctx, config, config.line_length.get()));
        // The options own the document's normalized reference labels.
        // Build them once and reset only the paragraph-specific widths.
        let mut paragraph_options = None;

        // Detect the content's line ending style to preserve it in replacements.
        // The LSP receives content from editors which may use CRLF (Windows).
        // Replacements must match the original line endings to avoid false positives.
        let line_ending = crate::utils::line_ending::detect_line_ending(ctx.content);

        // A setext heading inside a blockquote is a heading, not a paragraph:
        // its text lines, as 1-indexed spans, are left as written for the same
        // reason as an unquoted one. The underline ends a quoted paragraph on its
        // own, so no span covers it.
        let quoted_setext_spans: Vec<std::ops::RangeInclusive<usize>> = ctx
            .headings()
            .filter(|heading| heading.is_blockquote() && heading.is_setext())
            .map(|heading| heading.first_line_num()..=heading.line_num)
            .collect();

        let mut i = 0;
        while i < lines.len() {
            let line_num = i + 1;
            // A governed attribute line stays as written, so the paragraph
            // below it is reflowed without it.
            if plan.attr_edge_line(i) {
                i += 1;
                continue;
            }
            // A literal marker line still owns the note's continuations.
            // Let the collector copy it whole and preserve nested lists.
            if regions.literal[i]
                && (table_lines[i]
                    || !lines[i].trim_start().starts_with("[^")
                    || ctx
                        .footnote_lines
                        .binary_search_by_key(&i, |range| range.start)
                        .is_err())
            {
                i += 1;
                continue;
            }

            if let Some(span) = span_containing(&quoted_setext_spans, line_num) {
                i = *span.end();
                continue;
            }

            // No paragraph starts on a line a code span runs on into. A
            // collector that leaves the paragraph above as written stops short
            // of the rest of it, and reflowing that rest on its own would
            // rewrite the whitespace the span holds.
            if i > 0 && line_ends_in_code_span(ctx, i - 1) {
                i += 1;
                continue;
            }

            // Handle blockquote paragraphs with style-preserving reflow.
            // Skip blockquotes when blockquotes=false or paragraphs=false
            if let Some(quote) = ctx.lines.get(i).and_then(|line| line.blockquote.as_deref()) {
                if !config.blockquotes || !config.paragraphs {
                    // Skip past all blockquote lines (explicit and lazy continuations).
                    // A lazy continuation is a non-blank line without `>` that follows
                    // a blockquote line and isn't a structural element.
                    let mut saw_explicit_bq = false;
                    while i < lines.len() && i < ctx.lines.len() {
                        if ctx.lines[i].blockquote.is_some() {
                            saw_explicit_bq = true;
                            i += 1;
                        } else if saw_explicit_bq
                            && !lines[i].trim().is_empty()
                            && !lines[i].trim_start().starts_with('#')
                            && !lines[i].trim_start().starts_with('>')
                        {
                            // Lazy continuation of preceding blockquote
                            i += 1;
                        } else {
                            break;
                        }
                    }
                    continue;
                }
                // A list item inside the blockquote needs list-aware reflow (marker +
                // continuation indent); plain prose goes through the paragraph path.
                // A marker with nothing after it has no text to reflow; the line
                // below is reflowed on its own, so it stays where it was written.
                if opens_bare_item(ctx, i) {
                    i += 1;
                    continue;
                }
                let is_bq_list_item = is_list_item(&quote.content);
                let (warning, next_idx) = if is_bq_list_item {
                    self.generate_blockquote_list_item_fix(ctx, config, lines, i, line_ending, &code_span_touches)
                } else {
                    self.generate_blockquote_paragraph_fix(ctx, config, lines, i, line_ending)
                };
                if let Some(warning) = warning
                    && warning.fix.as_ref().is_none_or(|fix| {
                        let source = &ctx.content[fix.range.clone()];
                        // Wrapping adds quote markers before later phrases and list markers.
                        // Compare positions in the body, keeping lazy lines
                        // and any literal `>` beyond the paragraph's depth.
                        let body = |s: &str| {
                            s.lines()
                                .map(|line| {
                                    let margin = crate::utils::blockquote::quote_margin_len(line, quote.nesting_level);
                                    margin.map_or(line, |n| &line[n..])
                                })
                                .collect::<Vec<_>>()
                                .join("\n")
                        };
                        // A quote can contain an item or be nested inside one.
                        if (ctx.flavor.is_pandoc_compatible() || ctx.flavor == crate::config::MarkdownFlavor::MkDocs)
                            && (is_bq_list_item
                                || in_list(i)
                                || in_parsed_item(&regions.parsed_items, ctx.lines[i].byte_offset))
                            && !layout::list_markers(ctx.flavor, body(source).lines())
                                .eq(layout::list_markers(ctx.flavor, body(&fix.replacement).lines()))
                        {
                            return false;
                        }
                        if let Some(phrases) = &plan.phrases {
                            phrases.preserves(&body(source), &body(&fix.replacement))
                                && plan.preserves_attr_lists(ctx, fix.range.clone(), &fix.replacement)
                        } else {
                            plan.preserves_line_meaning(ctx, fix.range.clone(), &fix.replacement)
                        }
                    })
                    && !protected_paragraph(i..next_idx)
                    && !(protect_tabs
                        && crate::utils::text_reflow::has_literal_tab(
                            ctx,
                            (i..next_idx).map(|idx| {
                                ctx.lines[idx]
                                    .blockquote
                                    .as_ref()
                                    .map_or(lines[idx], |bq| bq.content.as_str())
                            }),
                        ))
                {
                    targets.record(i + 1..=next_idx);
                    warnings.push(warning);
                }
                i = next_idx;
                continue;
            }

            // Skip special structures (but NOT MkDocs containers - those get special handling)
            let should_skip_due_to_line_info = ctx.line_info(line_num).is_some_and(|info| {
                info.in_code_block
                    || info.in_front_matter
                    || info.in_html_block
                    || info.in_html_comment
                    || ctx.line_overlaps_obsidian_comment(info)
                    || info.in_esm_block
                    || info.in_jsx_expression
                    || info.in_jsx_block
                    || info.in_mdx_comment
                    // A break the context reads under four or more spaces of indent.
                    || (info.is_horizontal_rule && !is_list_item(lines[i].trim()))
                    || info.in_mkdocstrings
                    || info.in_pymdown_block
                    || info.in_table_block
            });

            // Skip link reference definitions but NOT footnote definitions.
            // Footnote definitions (`[^id]: prose`) contain reflowable text,
            // while link reference definitions (`[ref]: URL`) contain URLs
            // that cannot be shortened.
            // Pandoc accepts nested or spaced caret labels as references.
            let is_link_ref_def = may_be_link_ref_def(lines[i])
                || (ctx.flavor.is_pandoc_compatible() && footnotes::reference_tail(lines[i].trim_start()).is_some());

            // A setext heading is a heading, not a paragraph: skip every line of
            // its text and its underline together, the way an ATX heading is
            // skipped just below. Reflowing any part rewrites the document's
            // structure - joining the underline onto the text demotes the
            // heading to prose, and rewrapping the text moves words across the
            // heading boundary. The text spans the whole paragraph the underline
            // ends, so walk the flag to the end of it; the line after the last
            // text line is the underline.
            if is_setext_heading_text_line(ctx, line_num) {
                while i < lines.len() && is_setext_heading_text_line(ctx, i + 1) {
                    i += 1;
                }
                i += 1;
                continue;
            }

            // A line of an HTML block is HTML wherever the block opens, a list
            // item's marker line included, and that item holds no paragraph
            // to reflow until the block ends.
            if should_skip_due_to_line_info
                || ctx.line_holds_html_block(i)
                || lines[i].trim().starts_with('#')
                || TableUtils::is_potential_table_row_with_flavor(lines[i], ctx.flavor)
                || lines[i].trim().is_empty()
                || is_horizontal_rule(lines[i])
                || is_template_directive_only(lines[i])
                || is_link_ref_def
                || ctx.line_info(line_num).is_some_and(|info| info.is_div_marker)
                || ctx
                    .line_info(line_num)
                    .is_some_and(crate::lint_context::types::LineInfo::is_myst_structural_line)
                || is_html_only_line(lines[i])
                || standalone_link_ends_paragraph(ctx, line_num, config)
            {
                i += 1;
                continue;
            }

            // Handle footnote definitions: `[^id]: prose text that can be reflowed`
            // Supports multi-paragraph footnotes with code blocks, blockquotes,
            // tables, and lists preserved verbatim.
            // Validate structure: must start with `[^`, contain `]:`, and the ID
            // must not contain `[` or `]` (prevents false matches on nested brackets)
            if lines[i].trim().starts_with("[^") && lines[i].contains("]:") && {
                let after_caret = &lines[i].trim()[2..];
                after_caret
                    .find("]:")
                    .is_some_and(|pos| pos > 0 && !after_caret[..pos].contains(['[', ']']))
            } {
                let footnote_start = i;
                let line = lines[i];

                // Extract the prefix `[^id]:`
                let Some(colon_pos) = line.find("]:") else {
                    i += 1;
                    continue;
                };
                let prefix_end = colon_pos + 2;
                let prefix = &line[..prefix_end];

                // Content starts after `]: ` (with optional space)
                let content_start = if line[prefix_end..].starts_with(' ') {
                    prefix_end + 1
                } else {
                    prefix_end
                };
                let first_content = &line[content_start..];
                let math_end = if regions.literal[i] {
                    i
                } else {
                    footnotes::opening_math_end(ctx, i, first_content, config.bracket_display_math)
                };

                // CommonMark footnotes use 4-space continuation indent
                const FN_INDENT: usize = 4;

                // --- Line classification for footnote content ---
                #[derive(Debug, Clone)]
                enum FnLineType {
                    Content(String, usize), // text, 0-based line index
                    Verbatim(String, bool), // preserved text, and whether it is the whole source line
                    Empty,
                }

                // Deferred body: `[^id]:\n    content` — first line has no content,
                // actual content starts on the next indented line
                let deferred_body = trim_breakable_whitespace(first_content).is_empty();

                // Collect all lines belonging to this footnote definition
                let mut fn_lines: Vec<FnLineType> = Vec::new();
                if !deferred_body {
                    // Joining the next paragraph to a thematic break
                    // turns the rule into ordinary text or list markers.
                    if regions.literal[footnote_start]
                        || footnote_start < math_end
                        || self.line_in_multiline_math_block(line_num, ctx, config)
                        || table_lines[footnote_start]
                        || crate::lint_context::is_horizontal_rule_content(first_content.trim_matches([' ', '\t']))
                    {
                        retained_lines.insert(footnote_start + 1);
                        fn_lines.push(FnLineType::Verbatim(line.to_string(), true));
                    } else {
                        fn_lines.push(FnLineType::Content(first_content.to_string(), footnote_start));
                    }
                }
                let mut last_consumed = i;
                i += 1;

                // Strip only the footnote continuation indent, preserving
                // internal indentation (e.g., code block body indent)
                let strip_fn_indent = |s: &str| -> String {
                    let mut chars = s.chars();
                    let mut stripped = 0;
                    while stripped < FN_INDENT {
                        match chars.next() {
                            Some('\t') => stripped += 4,
                            Some(' ') => stripped += 1,
                            _ => break,
                        }
                    }
                    chars.as_str().to_string()
                };

                let mut consecutive_blanks = 0u32;

                // A line the parser puts in a fenced code block or a raw HTML block is
                // verbatim (an indented code block inside a footnote loses the flag and
                // is handled by its indent below). The closing rules - fence character,
                // length, info string - and where an unclosed block ends are the
                // parser's, so the collector never matches fences itself.
                let in_verbatim_block = |idx: usize| -> bool {
                    ctx.lines
                        .get(idx)
                        .is_some_and(|l| (l.in_code_block && !regions.resumed[idx]) || l.in_html_block)
                        || ctx.line_holds_html_block(idx)
                };

                while i < lines.len() {
                    let next = lines[i];
                    let next_trimmed = trim_breakable_whitespace(next);

                    // A PyMdown block is read line by line: joining a line to
                    // its closing marker leaves the block open.
                    if ctx.lines[i].in_pymdown_block
                        && (next_trimmed.is_empty() || ctx.lines[i].visual_indent >= FN_INDENT)
                    {
                        consecutive_blanks = 0;
                        retained_lines.insert(i + 1);
                        fn_lines.push(FnLineType::Verbatim(next.to_string(), true));
                        last_consumed = i;
                        i += 1;
                        continue;
                    }

                    // Blank line handling
                    if next_trimmed.is_empty() {
                        consecutive_blanks += 1;
                        // 2+ consecutive blanks terminate the footnote
                        if consecutive_blanks >= 2 {
                            break;
                        }

                        // Inside a verbatim block, blank lines are part of it
                        if regions.literal[i] || in_verbatim_block(i) {
                            consecutive_blanks = 0; // Don't count blanks inside code blocks
                            fn_lines.push(FnLineType::Verbatim(next.to_string(), true));
                            last_consumed = i;
                            i += 1;
                            continue;
                        }

                        // Peek ahead: if next non-blank line is indented >= FN_INDENT,
                        // this blank is an internal paragraph separator
                        if i + 1 < lines.len() {
                            let peek = lines[i + 1];
                            let peek_indent = ctx.lines[i + 1].visual_indent;
                            if !trim_breakable_whitespace(peek).is_empty() && peek_indent >= FN_INDENT {
                                // Only consume the separator with the next
                                // block. A heading or another definition
                                // can end this edit before that block.
                                fn_lines.push(FnLineType::Empty);
                                i += 1;
                                continue;
                            }
                        }
                        // No valid continuation after blank — end of footnote
                        break;
                    }

                    consecutive_blanks = 0;
                    let indent = ctx.lines[i].visual_indent;

                    // Not indented enough: end of footnote, unless a code span
                    // still open at the end of the line above runs on into this
                    // one, which makes it lazy text of the same paragraph.
                    let continues_code_span = line_ends_in_code_span(ctx, i - 1);
                    if indent < FN_INDENT && !continues_code_span {
                        break;
                    }

                    // A table and its preceding tag can also belong to a
                    // Markdown HTML block. Keep their original indentation
                    // and account for every retained row in the edit.
                    if i < math_end || regions.literal[i] || (table_lines[i] && in_verbatim_block(i)) {
                        retained_lines.insert(i + 1);
                        fn_lines.push(FnLineType::Verbatim(next.to_string(), true));
                        last_consumed = i;
                        i += 1;
                        continue;
                    }
                    if in_verbatim_block(i) {
                        fn_lines.push(FnLineType::Verbatim(strip_fn_indent(next), false));
                        last_consumed = i;
                        i += 1;
                        continue;
                    }

                    // The checks below stop at what starts a block of its own.
                    // A code span still open at the end of the line above proves
                    // the parser read on into this one, so it is prose however it
                    // is spelled.
                    if !continues_code_span {
                        let underline = is_setext_underline_content(next);
                        if table_lines[i] || underline {
                            if underline {
                                // Keep the entire heading in the verbatim block.
                                // Its first line may carry the footnote marker.
                                for prior in fn_lines.iter_mut().rev() {
                                    let FnLineType::Content(_, idx) = prior else { break };
                                    retained_lines.insert(*idx + 1);
                                    *prior = FnLineType::Verbatim(lines[*idx].to_string(), true);
                                }
                            }
                            retained_lines.insert(i + 1);
                            fn_lines.push(FnLineType::Verbatim(next.to_string(), true));
                            last_consumed = i;
                            i += 1;
                            continue;
                        }

                        // A multi-line display-math block is verbatim: its line breaks
                        // carry meaning (see `line_in_multiline_math_block`).
                        if self.line_in_multiline_math_block(i + 1, ctx, config) {
                            fn_lines.push(FnLineType::Verbatim(strip_fn_indent(next), false));
                            last_consumed = i;
                            i += 1;
                            continue;
                        }

                        // Indented code block: indent >= FN_INDENT + 4 (= 8 spaces)
                        if indent >= FN_INDENT + 4 {
                            fn_lines.push(FnLineType::Verbatim(strip_fn_indent(next), false));
                            last_consumed = i;
                            i += 1;
                            continue;
                        }

                        // Structural content that must be preserved verbatim
                        if next_trimmed.starts_with('#')
                            || is_list_item(next_trimmed)
                            || next_trimmed.starts_with('>')
                            || TableUtils::is_potential_table_row_with_flavor(next_trimmed, ctx.flavor)
                            || is_horizontal_rule(next_trimmed)
                            || crate::utils::mkdocs_footnotes::is_footnote_definition(next_trimmed)
                        {
                            // Preserve blockquotes, tables, lists and horizontal rules.
                            if next_trimmed.starts_with('>')
                                || TableUtils::is_potential_table_row_with_flavor(next_trimmed, ctx.flavor)
                                || is_list_item(next_trimmed)
                                || is_horizontal_rule(next_trimmed)
                            {
                                fn_lines.push(FnLineType::Verbatim(strip_fn_indent(next), false));
                                last_consumed = i;
                                i += 1;
                                continue;
                            }
                            // Headings, new footnote defs, link refs — end the footnote
                            break;
                        }

                        // Link reference definitions inside footnotes are not reflowable
                        if next_trimmed.starts_with('[')
                            && !next_trimmed.starts_with("[^")
                            && next_trimmed.contains("]:")
                            && LINK_REF_PATTERN.is_match(next_trimmed)
                        {
                            fn_lines.push(FnLineType::Verbatim(strip_fn_indent(next), false));
                            last_consumed = i;
                            i += 1;
                            continue;
                        }

                        // HTML-only lines inside footnotes are not reflowable
                        if is_html_only_line(next_trimmed) {
                            fn_lines.push(FnLineType::Verbatim(strip_fn_indent(next), false));
                            last_consumed = i;
                            i += 1;
                            continue;
                        }
                    }

                    // Deeply indented lines stay as written, and so does the line
                    // a code span carries on into from one.
                    if continues_code_span
                        && ctx.lines[i - 1].visual_indent >= FN_INDENT + 4
                        && matches!(fn_lines.last(), Some(FnLineType::Verbatim(..)))
                    {
                        retained_lines.insert(i + 1);
                        fn_lines.push(FnLineType::Verbatim(next.to_string(), true));
                        last_consumed = i;
                        i += 1;
                        continue;
                    }

                    // Regular prose content. A code span crossing into the line
                    // keeps the indentation past the footnote's own, which leaves
                    // its paragraph as written. A lazy line has none taken off. A
                    // hard break at the end stays, so the paragraph keeps it.
                    let text = if !ctx.line_starts_inside_code_span_with_or_without_math(&ctx.lines[i]) {
                        trim_preserving_hard_break(next.trim_start_matches([' ', '\t']))
                    } else if indent >= FN_INDENT {
                        trim_preserving_hard_break(&strip_fn_indent(next))
                    } else {
                        trim_preserving_hard_break(next)
                    };
                    fn_lines.push(FnLineType::Content(restore_code_span_line_end(ctx, i, text), i));
                    last_consumed = i;
                    i += 1;
                }

                // Nothing collected or only empty lines
                if fn_lines.iter().all(|l| matches!(l, FnLineType::Empty)) || fn_lines.is_empty() {
                    continue;
                }

                // The footnote is rebuilt with a fixed indent and its paragraphs
                // joined, which a definition list inside it does not survive.
                if holds_definition_list(ctx, footnote_start, last_consumed) {
                    continue;
                }
                // That indent is also short of the later blocks of a note in a
                // list item, which would leave the note.
                let note = ctx.footnote_lines.partition_point(|note| note.start < footnote_start);
                if ctx
                    .footnote_lines
                    .get(note)
                    .is_some_and(|note| note.start == footnote_start)
                    && plan.note_columns[note] > FN_INDENT
                    && fn_lines
                        .iter()
                        .skip_while(|line| !matches!(line, FnLineType::Empty))
                        .any(|line| !matches!(line, FnLineType::Empty))
                {
                    continue;
                }
                // This collector trims prose line ends. Leave hard-break footnotes
                // intact rather than losing their break markers while packing.
                if config.reflow_mode == ReflowMode::SentencePack
                    && lines[footnote_start..=last_consumed]
                        .iter()
                        .any(|line| has_hard_break(line))
                {
                    continue;
                }

                // --- Group into blocks ---
                #[derive(Debug)]
                enum FnBlock {
                    Paragraph(Vec<(String, usize)>), // (text, 1-based line number)
                    Verbatim(Vec<(String, bool)>),   // (content, whole source line) preserved as-is
                }

                // Each block carries whether a blank line comes before it in the
                // source. Only those get one in the rebuild: a line right after a
                // paragraph that cannot interrupt it (`7. b`, `[a]: b`, `<span>`)
                // is text of that paragraph, which a blank line would cut off.
                let mut blocks: Vec<(bool, FnBlock)> = Vec::new();
                let mut current_para: Vec<(String, usize)> = Vec::new();
                let mut current_verbatim: Vec<(String, bool)> = Vec::new();
                let mut blank_before = false;

                for fl in &fn_lines {
                    match fl {
                        FnLineType::Content(s, idx) => {
                            if !current_verbatim.is_empty() {
                                let verbatim = std::mem::take(&mut current_verbatim);
                                blocks.push((std::mem::take(&mut blank_before), FnBlock::Verbatim(verbatim)));
                            }
                            current_para.push((s.clone(), idx + 1));
                        }
                        FnLineType::Verbatim(s, whole_line) => {
                            if !current_para.is_empty() {
                                let para = std::mem::take(&mut current_para);
                                blocks.push((std::mem::take(&mut blank_before), FnBlock::Paragraph(para)));
                            }
                            current_verbatim.push((s.clone(), *whole_line));
                        }
                        FnLineType::Empty => {
                            if !current_para.is_empty() {
                                let para = std::mem::take(&mut current_para);
                                blocks.push((blank_before, FnBlock::Paragraph(para)));
                            }
                            if !current_verbatim.is_empty() {
                                let verbatim = std::mem::take(&mut current_verbatim);
                                blocks.push((blank_before, FnBlock::Verbatim(verbatim)));
                            }
                            blank_before = true;
                        }
                    }
                }
                if !current_para.is_empty() {
                    blocks.push((blank_before, FnBlock::Paragraph(current_para)));
                }
                if !current_verbatim.is_empty() {
                    blocks.push((blank_before, FnBlock::Verbatim(current_verbatim)));
                }
                // --- Reflow paragraphs and reconstruct ---
                // Keep enough room for the link splitter to break inside
                // a label. Plain prose can wrap at narrower widths.
                let prefix_display_width = self.calculate_string_length(prefix) + 1;
                let reflow_line_length = if config.line_length.is_unlimited() {
                    usize::MAX
                } else if config.reflow_mode == ReflowMode::SentencePack {
                    config.line_length.get().saturating_sub(FN_INDENT).max(1)
                } else {
                    config
                        .line_length
                        .get()
                        .saturating_sub(FN_INDENT.max(prefix_display_width))
                        .max(20)
                };
                // Footnote continuation uses a fixed 4-space indent, so list
                // continuation capping does not apply here.
                let mut reflow_options = crate::utils::text_reflow::ReflowOptions {
                    max_list_continuation_indent: None,
                    ..Self::reflow_options(ctx, config, reflow_line_length)
                };

                let indent_str = " ".repeat(FN_INDENT);
                let mut result_lines: Vec<String> = Vec::new();
                // Keep a standalone marker separate when the footnote has
                // protected lines. Moving the first paragraph onto the marker
                // can change a tab stop or merge two source paragraphs.
                if deferred_body
                    && (protected_boundary(footnote_start)
                        || blocks.iter().any(
                            |(_, block)| matches!(block, FnBlock::Paragraph(para) if protected_source(para).is_some()),
                        ))
                {
                    result_lines.push(line.to_string());
                    retained_lines.insert(footnote_start + 1);
                }
                let mut is_first_block = result_lines.is_empty();
                let length_mode = matches!(config.reflow_mode, ReflowMode::Default | ReflowMode::Normalize);
                let mut diagnostic_line = None;
                let mut max_length = 0;

                for (blank_before, block) in &blocks {
                    match block {
                        FnBlock::Paragraph(para_lines) => {
                            if let Some(source) = protected_source(para_lines) {
                                retained_lines.extend(para_lines.iter().map(|(_, number)| *number));
                                if *blank_before && !result_lines.is_empty() {
                                    result_lines.push(String::new());
                                }
                                result_lines.extend(source);
                                is_first_block = false;
                                continue;
                            }
                            targets.record(para_lines.iter().map(|(_, line)| *line));
                            // Code and retained paragraphs cannot justify a
                            // length fix on a different part of the note.
                            for &(_, number) in para_lines {
                                let length = self.calculate_effective_length(lines[number - 1]);
                                // Anchor at the first violation so the diagnostic
                                // covers every eligible line that the fix rewrites.
                                if !length_mode || length > config.line_length.effective_limit() {
                                    diagnostic_line.get_or_insert(number);
                                }
                                max_length = max_length.max(length);
                            }
                            // A hard break ends a line of the paragraph wherever
                            // reflow puts it, so the text between two of them is
                            // reflowed on its own and the break follows its last
                            // line. Trailing spaces a code span carries across the
                            // line break are code, not a hard break.
                            let ends_with_hard_break = |line: &str, line_num: usize| {
                                has_hard_break(line) && !line_ends_in_code_span(ctx, line_num - 1)
                            };
                            let mut reflowed: Vec<String> = Vec::new();
                            for (segment_idx, segment) in split_into_segments(para_lines, ends_with_hard_break)
                                .into_iter()
                                .enumerate()
                            {
                                let break_marker = segment.last().and_then(|(line, line_num)| {
                                    if !ends_with_hard_break(line, *line_num) {
                                        None
                                    } else if line.ends_with('\\') {
                                        Some("\\")
                                    } else {
                                        Some("  ")
                                    }
                                });
                                let texts: Vec<&str> = segment
                                    .iter()
                                    .map(|(line, line_num)| {
                                        if ends_with_hard_break(line, *line_num) {
                                            line.strip_suffix('\\').unwrap_or(line).trim_end_matches([' ', '\t'])
                                        } else {
                                            line.as_str()
                                        }
                                    })
                                    .collect();
                                let segment_text = Self::join_paragraph_lines(ctx, &texts, config, &defined_references);
                                let segment_text = trim_breakable_whitespace(&segment_text);
                                if segment_text.is_empty() {
                                    // The break can be the entire body of the
                                    // opening line. It still owns the prefix.
                                    if break_marker.is_some() {
                                        reflowed.extend(segment.iter().map(|(line, _)| line.clone()));
                                    }
                                    continue;
                                }
                                reflow_options.first_line_length = if config.reflow_mode == ReflowMode::SentencePack
                                    && is_first_block
                                    && segment_idx == 0
                                    && !config.line_length.is_unlimited()
                                {
                                    Some(
                                        config
                                            .line_length
                                            .effective_limit()
                                            .saturating_sub(self.calculate_string_length(prefix) + 1)
                                            .max(1),
                                    )
                                } else {
                                    None
                                };
                                let finite = config.reflow_mode != ReflowMode::SentencePack
                                    && !config.line_length.is_unlimited();
                                let limit = config.line_length.get();
                                let initial_indent = if is_first_block && reflowed.is_empty() {
                                    prefix_display_width
                                } else {
                                    FN_INDENT
                                };
                                let pandoc = ctx.flavor.is_pandoc_compatible();
                                let simple = |text: &str| {
                                    finite
                                        && config.reflow_mode != ReflowMode::SentencePerLine
                                        && config.cjk_soft_break == CjkSoftBreak::Space
                                        // Classify the words on either side of a visible
                                        // space. Even a space alone is content. The layout
                                        // receives the original token and cannot split it.
                                        && !text.contains(['\u{b}', '\u{c}', '\u{85}', '\u{2028}', '\u{2029}'])
                                        && text.split_whitespace().all(|word| {
                                            crate::utils::text_reflow::is_plain_prose_line(word)
                                                || pandoc
                                                    && crate::utils::text_reflow::pandoc_abbreviation(word)
                                                    && word.chars().all(|c| c.is_ascii_alphabetic() || c == '.')
                                        })
                                };
                                let original = || texts.iter().map(ToString::to_string).collect::<Vec<_>>();
                                let mut preserve_spacing = false;
                                let narrow = limit.saturating_sub(prefix_display_width) < 20
                                    && segment
                                        .iter()
                                        .all(|(_, number)| ctx.lines[number - 1].in_footnote_definition);
                                reflow_options.line_length = reflow_line_length;
                                let mut wrapped = if narrow && simple(segment_text) {
                                    reflow_options.first_line_length =
                                        Some(limit.saturating_sub(initial_indent).max(1));
                                    reflow_options.line_length = limit.saturating_sub(FN_INDENT).max(1);
                                    let candidate = crate::utils::text_reflow::plain_layout(
                                        &texts,
                                        &reflow_options,
                                        pandoc,
                                        Some(segment_text),
                                        plan.phrases.as_ref(),
                                    )
                                    .map_or_else(original, |layout| layout.lines);
                                    // A hard break can carry ambiguous spacing.
                                    // Keep it when the line breaks already match,
                                    // but still wrap a segment that needs new lines.
                                    preserve_spacing = !length_mode
                                        && break_marker.is_some()
                                        && texts.len() == candidate.len()
                                        && crate::utils::text_reflow::has_ambiguous_gap(segment_text, &reflow_options)
                                        && texts
                                            .iter()
                                            .zip(&candidate)
                                            .all(|(a, b)| a.split_ascii_whitespace().eq(b.split_ascii_whitespace()));
                                    if !preserve_spacing
                                        && crate::utils::text_reflow::preserves_content(segment_text, &candidate)
                                    {
                                        candidate
                                    } else {
                                        original()
                                    }
                                } else {
                                    Self::reflow_document_line(ctx, segment_text, &reflow_options)
                                };
                                if unsafe_footnote_wrap(&texts, &wrapped) {
                                    wrapped = original();
                                } else if let Some(marker) = break_marker
                                    && !preserve_spacing
                                    && finite
                                    && let Some(last) = wrapped.last()
                                {
                                    // Only the last line carries the marker. Never
                                    // squeeze preceding markup into a smaller budget.
                                    let indent = if wrapped.len() == 1 { initial_indent } else { FN_INDENT };
                                    let suffix = self.calculate_string_length(marker);
                                    let width = self.calculate_string_length(last);
                                    if indent + width + suffix > limit
                                        && simple(last)
                                        && crate::utils::text_reflow::plain_text_suffix(
                                            segment_text,
                                            last,
                                            &reflow_options,
                                        )
                                    {
                                        reflow_options.first_line_length =
                                            Some(limit.saturating_sub(indent + suffix).max(1));
                                        reflow_options.line_length = limit.saturating_sub(FN_INDENT + suffix).max(1);
                                        if let Some(layout) = crate::utils::text_reflow::plain_layout(
                                            &[last],
                                            &reflow_options,
                                            pandoc,
                                            Some(last),
                                            plan.phrases.as_ref(),
                                        ) && !unsafe_footnote_wrap(&[last], &layout.lines)
                                            && crate::utils::text_reflow::preserves_content(last, &layout.lines)
                                            && layout.lines.iter().enumerate().all(|(i, line)| {
                                                let length = self.calculate_string_length(line)
                                                    + if i == 0 { indent } else { FN_INDENT };
                                                length <= indent + width
                                                    && length + if i + 1 == layout.lines.len() { suffix } else { 0 }
                                                        <= limit
                                            })
                                        {
                                            wrapped.pop();
                                            wrapped.extend(layout.lines);
                                        }
                                    }
                                }
                                reflowed.extend(wrapped);
                                if let Some(break_marker) = break_marker
                                    && let Some(last) = reflowed.last_mut()
                                {
                                    last.push_str(break_marker);
                                }
                            }
                            if reflowed.is_empty() {
                                continue;
                            }

                            if *blank_before && !result_lines.is_empty() {
                                result_lines.push(String::new());
                            }

                            if let Some((_, last)) = para_lines.last()
                                && (regions.creates_table(*last, para_lines.len(), reflowed.len())
                                    || plan.phrases.as_ref().is_some_and(|phrases| {
                                        let source = para_lines
                                            .iter()
                                            .map(|(line, _)| line.as_str())
                                            .collect::<Vec<_>>()
                                            .join("\n");
                                        !phrases.preserves(&source, &reflowed.join("\n"))
                                    }))
                            {
                                reflowed = para_lines.iter().map(|(line, _)| line.clone()).collect();
                            }

                            for (idx, rline) in reflowed.iter().enumerate() {
                                if is_first_block && idx == 0 {
                                    result_lines.push(format!("{prefix} {rline}"));
                                } else {
                                    result_lines.push(format!("{indent_str}{rline}"));
                                }
                            }
                            is_first_block = false;
                        }
                        FnBlock::Verbatim(verb_lines) => {
                            if *blank_before && !result_lines.is_empty() {
                                result_lines.push(String::new());
                            }

                            if is_first_block {
                                // Verbatim as first block in a deferred-body footnote
                                if deferred_body {
                                    result_lines.push(prefix.to_string());
                                }
                                is_first_block = false;
                            }
                            for (content, whole_line) in verb_lines {
                                // A blank line inside code is code text: it keeps the
                                // whitespace it had, without the footnote indent added.
                                if *whole_line {
                                    result_lines.push(content.clone());
                                } else {
                                    result_lines.push(format!("{indent_str}{content}"));
                                }
                            }
                        }
                    }
                }

                // If nothing was produced, skip
                if result_lines.is_empty() {
                    continue;
                }

                let reflowed_text = result_lines.join(line_ending);

                // Calculate byte range using last_consumed
                let start_range = ctx.whole_line_byte_range(footnote_start + 1);
                let end_range = if last_consumed == lines.len() - 1 && !ctx.content.ends_with('\n') {
                    ctx.line_text_byte_range(last_consumed + 1, 1, lines[last_consumed].len() + 1)
                } else {
                    ctx.whole_line_byte_range(last_consumed + 1)
                };
                let byte_range = start_range.start..end_range.end;

                let replacement = if last_consumed < lines.len() - 1 || ctx.content.ends_with('\n') {
                    format!("{reflowed_text}{line_ending}")
                } else {
                    reflowed_text
                };

                let original_text = &ctx.content[byte_range.clone()];
                if let Some(line) = diagnostic_line
                    && original_text != replacement
                    && plan.preserves_line_meaning(ctx, byte_range.clone(), &replacement)
                {
                    warnings.push(LintWarning {
                        rule_name: Some(self.name().to_string()),
                        message: if config.reflow_mode == ReflowMode::SentencePack {
                            "Footnote should pack complete sentences".to_string()
                        } else if config.reflow_mode == ReflowMode::SentencePerLine {
                            "Footnote should have one sentence per line".to_string()
                        } else if config.reflow_mode == ReflowMode::SemanticLineBreaks {
                            "Footnote should use semantic line breaks".to_string()
                        } else {
                            format!(
                                "Line length {} exceeds {} characters",
                                max_length,
                                config.line_length.get()
                            )
                        },
                        line,
                        column: 1,
                        end_line: last_consumed + 1,
                        end_column: lines[last_consumed].chars().count() + 1,
                        severity: Severity::Warning,
                        fix: Some(crate::rule::Fix::new(byte_range, replacement)),
                    });
                }
                continue;
            }

            // Handle MkDocs container content (admonitions and tabs) with indent-preserving reflow
            if ctx
                .line_info(line_num)
                .is_some_and(super::super::lint_context::types::LineInfo::in_mkdocs_container)
            {
                // Skip admonition/tab marker lines — only reflow their indented content
                if ctx.lines[i].is_container_marker {
                    i += 1;
                    continue;
                }

                let container_start = i;

                // Detect the actual indent level from the first content line
                // (supports nested admonitions with 8+ spaces). Python-Markdown
                // expands a tab to the next multiple of four columns, so the indent
                // is measured in columns and re-emitted as that many spaces.
                let first_line = lines[i];
                let base_prefix = &first_line[..first_line.len() - first_line.trim_start_matches([' ', '\t']).len()];
                let base_indent_len = column_at(first_line, base_prefix.len());
                let base_indent: String = " ".repeat(base_indent_len);

                // Collect consecutive MkDocs container paragraph lines
                let mut container_lines: Vec<&str> = Vec::new();
                while i < lines.len() {
                    let current_line_num = i + 1;
                    let line_info = ctx.line_info(current_line_num);

                    // Stop if we leave the MkDocs container
                    if !line_info.is_some_and(|info| {
                        info.in_mkdocs_container() && !info.is_container_marker && !info.in_code_block
                    }) {
                        break;
                    }

                    let line = lines[i];

                    // Stop at paragraph boundaries within the container
                    if line.trim().is_empty() {
                        break;
                    }

                    if column_at(line, line.len() - line.trim_start_matches([' ', '\t']).len()) != base_indent_len {
                        break;
                    }

                    // Skip list items, code blocks, headings, HTML-only lines within containers
                    if is_list_item(line.trim())
                        || line.trim().starts_with("```")
                        || line.trim().starts_with("~~~")
                        || line.trim().starts_with('#')
                        || is_html_only_line(line)
                    {
                        break;
                    }

                    container_lines.push(line);
                    i += 1;
                }

                if container_lines.is_empty() {
                    // Must advance i to avoid infinite loop when we encounter
                    // non-paragraph content (code block, list, heading, empty line)
                    // at the start of an MkDocs container
                    i += 1;
                    continue;
                }

                if protected_paragraph(container_start..i)
                    || (protect_tabs
                        && crate::utils::text_reflow::has_literal_tab(ctx, container_lines.iter().copied()))
                {
                    continue;
                }

                // Strip the base indent from each line and join for reflow
                let stripped_lines: Vec<&str> = container_lines
                    .iter()
                    .map(|line| {
                        if let Some(rest) = line.strip_prefix(base_prefix) {
                            rest
                        } else {
                            line.trim_start()
                        }
                    })
                    .collect();
                if code_span_runs_into_indentation(&stripped_lines) {
                    continue;
                }
                let paragraph_text = Self::join_paragraph_lines(ctx, &stripped_lines, config, &defined_references);

                // Check if reflow is needed
                let needs_reflow = match config.reflow_mode {
                    ReflowMode::SentencePack => true,
                    ReflowMode::Normalize => self.normalize_mode_needs_reflow(container_lines.iter().copied(), config),
                    ReflowMode::SentencePerLine => {
                        let sentences = split_into_sentences_with_link_text(
                            &paragraph_text,
                            Some(&defined_references),
                            config.require_sentence_capital,
                            config.cjk_soft_break,
                            config.sentence_syntax(ctx.flavor),
                            &config.abbreviations_for_reflow(),
                        );
                        sentences.len() > 1 || container_lines.len() > 1
                    }
                    ReflowMode::SemanticLineBreaks => {
                        let sentences = Self::reflow_sentence_count(ctx, &paragraph_text, config, &defined_references);
                        sentences > 1
                            || container_lines.len() > 1
                            || container_lines
                                .iter()
                                .any(|line| self.calculate_effective_length(line) > config.line_length.get())
                    }
                    ReflowMode::Default => container_lines
                        .iter()
                        .any(|line| self.calculate_effective_length(line) > config.line_length.get()),
                };

                if !needs_reflow {
                    continue;
                }

                // Calculate byte range for this container paragraph
                let start_range = ctx.whole_line_byte_range(container_start + 1);
                let end_line = container_start + container_lines.len() - 1;
                let end_range = if end_line == lines.len() - 1 && !ctx.content.ends_with('\n') {
                    ctx.line_text_byte_range(end_line + 1, 1, lines[end_line].len() + 1)
                } else {
                    ctx.whole_line_byte_range(end_line + 1)
                };
                let byte_range = start_range.start..end_range.end;

                // Reflow with adjusted line length (accounting for the 4-space indent)
                let reflow_line_length = if config.line_length.is_unlimited() {
                    usize::MAX
                } else {
                    config.line_length.get().saturating_sub(base_indent_len).max(1)
                };
                let reflow_options = Self::reflow_options(ctx, config, reflow_line_length);
                let reflowed = Self::reflow_document_line(ctx, &paragraph_text, &reflow_options);

                // Re-add the 4-space indent to each reflowed line
                let reflowed_with_indent: Vec<String> =
                    reflowed.iter().map(|line| format!("{base_indent}{line}")).collect();
                let reflowed_text = reflowed_with_indent.join(line_ending);

                // Preserve trailing newline
                let replacement = if end_line < lines.len() - 1 || ctx.content.ends_with('\n') {
                    format!("{reflowed_text}{line_ending}")
                } else {
                    reflowed_text
                };

                // Only generate a warning if the replacement is different
                let original_text = &ctx.content[byte_range.clone()];
                if original_text != replacement && plan.preserves_line_meaning(ctx, byte_range.clone(), &replacement) {
                    targets.record(container_start + 1..=end_line + 1);
                    warnings.push(LintWarning {
                        rule_name: Some(self.name().to_string()),
                        message: if config.reflow_mode == ReflowMode::SentencePack {
                            "Paragraph should pack complete sentences".to_string()
                        } else {
                            format!(
                                "Line length {} exceeds {} characters (in MkDocs container)",
                                container_lines.iter().map(|l| l.len()).max().unwrap_or(0),
                                config.line_length.get()
                            )
                        },
                        line: container_start + 1,
                        column: 1,
                        end_line: end_line + 1,
                        end_column: lines[end_line].chars().count() + 1,
                        severity: Severity::Warning,
                        fix: Some(crate::rule::Fix::new(byte_range, replacement)),
                    });
                }
                continue;
            }

            // Helper function to detect semantic line markers
            let is_semantic_line = |content: &str| -> bool {
                let trimmed = content.trim_start();
                let semantic_markers = [
                    "NOTE:",
                    "WARNING:",
                    "IMPORTANT:",
                    "CAUTION:",
                    "TIP:",
                    "DANGER:",
                    "HINT:",
                    "INFO:",
                ];
                semantic_markers.iter().any(|marker| trimmed.starts_with(marker))
            };

            // Helper function to detect fence markers (opening or closing)
            let is_fence_marker = |content: &str| -> bool {
                let trimmed = content.trim_start();
                trimmed.starts_with("```") || trimmed.starts_with("~~~")
            };

            // A list item whose marker line holds nothing but the marker has no
            // text to reflow there. The line after it is the item's content only
            // when indented to the content column; otherwise the item is empty
            // and that line starts a block of its own. Either way it is reflowed
            // on its own, and never joined onto the marker.
            let trimmed = lines[i].trim();
            if opens_bare_item(ctx, i) {
                i += 1;
                continue;
            }

            // Check if this is a list item - handle it specially
            if is_list_item(trimmed) {
                // Collect the entire list item including continuation lines
                let list_start = i;
                let (marker, first_content) = extract_list_marker_and_content(lines[i]);
                let marker_len = marker.len();
                // The normalized marker above is what gets re-emitted; the source marker
                // is where the item's content actually starts. Nested blocks move by the
                // difference between the two content columns, so the shift must be
                // measured against the source, not against the normalized width.
                let source_marker = source_list_marker(lines[i]);
                let source_content_col = source_marker.as_ref().map_or(marker_len, |m| m.content_col);
                // Where the parser puts the item's content, which is what a
                // continuation line's indentation is measured against.
                let item_content_col = ctx.lines[i]
                    .list_item
                    .as_ref()
                    .map_or(source_content_col, |item| item.content_column);
                let first_content = restore_code_span_line_end(ctx, i, first_content);

                // Checkbox ([ ]/[x]/[X]) is inline content, not part of the list marker.
                // Use the base bullet/number marker width for continuation recognition
                // so that continuation lines at 2+ spaces are collected for "- [ ] " items.
                let base_marker_len = if marker.contains("[ ] ") || marker.contains("[x] ") || marker.contains("[X] ") {
                    marker.find('[').unwrap_or(marker_len)
                } else {
                    marker_len
                };

                // MkDocs flavor requires at least 4 spaces for list continuation
                // after a blank line (multi-paragraph list items). For non-blank
                // continuation (lines directly following the marker line), use
                // the natural marker width so that 2-space indent is recognized.
                //
                // The marker above keeps one padding space, and the item's content
                // starts past all of it, so a line is measured against the column
                // the padding as written reaches. A line short of that column
                // after a blank line is not in the item.
                let item_indent = ctx.lines[i].indent;
                let source_padding = item_content_col.saturating_sub(base_marker_len);
                // The thresholds above are byte offsets into the marker line. A
                // tab there reaches further than its one byte, so a line belongs
                // to the item only when its indentation reaches as many columns
                // as the content does. The bytes must reach the content as well:
                // lines are stripped and re-emitted by bytes, so a tab-indented
                // line that reaches it only by width is left to the outer loop,
                // which keeps it as written.
                let tab_widening = ctx.lines[i]
                    .list_item
                    .as_ref()
                    .map_or(0, |item| column_at(lines[i], item.content_column) - item.content_column);
                let min_continuation_indent = if ctx.flavor.requires_strict_list_indent() {
                    // Use 4-space relative indent from the list item's nesting level
                    item_indent + (base_marker_len - item_indent).max(4)
                } else {
                    marker_len + source_padding
                };
                let content_continuation_indent = base_marker_len + source_padding;
                let min_continuation_column = min_continuation_indent + tab_widening;
                let content_continuation_column = content_continuation_indent + tab_widening;

                // Track lines and their types (content, code block, fence, nested list)
                #[derive(Clone)]
                enum LineType {
                    Content(String, usize),           // content and 1-indexed line number
                    CodeBlock(String, usize),         // content and original indent
                    KeptLine(String, usize),          // line of a content tab or PyMdown block and original indent
                    SemanticLine(String, usize), // NOTE:, WARNING:, etc that should stay separate, and original indent
                    SnippetLine(String, usize), // MkDocs Snippets delimiter (-8<-) on its own line, and original indent
                    DivMarker(String, usize),   // Quarto/Pandoc div marker (::: opening or closing) and original indent
                    AdmonitionHeader(String, usize), // header text (e.g. "!!! note") and original indent
                    AdmonitionContent(String, usize), // body content text and original indent
                    Table(String, usize),       // GFM table row, preserved verbatim with original indent
                    Empty,
                }

                let start_idx = i;
                // A marker line holding a second marker opens an item of its own,
                // and the line info describes only the outer one. The inner
                // item's content column is the indentation a code span crossing
                // into a continuation line leaves out, so it cannot be told here.
                let opens_nested_item = is_list_item(first_content.trim_start());
                // A marker line whose content is one whole `$$...$$` expression
                // renders as a display block, so it keeps the line it was written
                // on and the prose under it starts a paragraph of its own. The
                // code-block carrier re-emits it unchanged after the marker.
                //
                // The marker keeps one padding space and leaves the rest at the
                // head of the content, and the carrier writes the marker as the
                // author spelled it, padding included. The carrier therefore
                // holds the content with its leading whitespace off, so the
                // padding is written once.
                //
                // A marker that cannot interrupt a paragraph, such as an
                // ordered one not starting at one, can sit inside a code span
                // the paragraph above opened, and its content is code then.
                // The marker line can just as well be the one that opens the
                // span, closing on a line still to come.
                let is_mkdocs = ctx.flavor == crate::config::MarkdownFlavor::MkDocs;
                let opens_on_tab = is_mkdocs && opens_tab(text_after_labels(lines[i]));
                let mut list_item_lines: Vec<LineType> = if (is_self_contained_display_math_line(&first_content)
                    || self.line_is_standalone_bracket_math(i + 1, ctx, config))
                    && !line_touches_multiline_code_span(&code_span_touches, i + 1)
                {
                    vec![LineType::CodeBlock(first_content.trim_start().to_string(), marker_len)]
                } else if marker_len == base_marker_len && marker_line_opens_non_paragraph(&first_content) {
                    // A heading, thematic break or reference definition on the
                    // marker line is written back as it is, and the prose under
                    // it is a paragraph of its own. After a task checkbox the
                    // text is inline, so none of them can open there.
                    vec![LineType::CodeBlock(first_content.trim_start().to_string(), marker_len)]
                } else if opens_on_tab || (is_mkdocs && opens_block_after_label(lines[i])) {
                    // The header of a PyMdown block or a content tab ends with its line.
                    vec![LineType::CodeBlock(first_content.trim_start().to_string(), marker_len)]
                } else {
                    vec![LineType::Content(first_content, i + 1)]
                };
                i += 1;
                let mut leave_as_written = false;
                // The column the body of the content tab above starts at, and the
                // lines of the item that tabs hold, headers included.
                // The body of one on the marker line starts one level past the item,
                // and two levels past it once a blank line precedes the body.
                let mut tab_body_column = opens_on_tab.then_some(min_continuation_column);
                let mut tab_lines: HashSet<usize> = HashSet::new();

                let is_blank = |line: usize| is_blank_source_line(ctx, line);

                // Collect continuation lines using ctx.lines for metadata
                while i < lines.len() {
                    let line_info = &ctx.lines[i];

                    // A PyMdown block marker is read before the list is, so one
                    // short of the item's content ends the item without a blank
                    // line between them. To the renderer that content starts at
                    // the next multiple of four columns, so an opening marker
                    // above that is outside the item as well.
                    if line_info.in_pymdown_block
                        && !is_blank(i)
                        && (line_info.visual_indent < content_continuation_column
                            || (is_block_open(lines[i])
                                && line_info.visual_indent / 4 <= ctx.lines[start_idx].visual_indent / 4))
                    {
                        break;
                    }

                    // An invalid fence can be a lazy continuation of this
                    // paragraph. Re-indenting or joining it changes how GFM
                    // renderers recognize neighboring bare autolinks. Keep
                    // the item as written unless the line continues a code span.
                    if !line_info.in_code_block
                        && line_info.visual_indent < content_continuation_column
                        && is_fence_marker(lines[i])
                        && !line_ends_in_code_span(ctx, i - 1)
                    {
                        leave_as_written = true;
                    }

                    if is_blank(i) {
                        // Empty line - check if next line is indented (part of list item)
                        if i + 1 < lines.len() {
                            let next_info = &ctx.lines[i + 1];

                            // Check if next line is indented enough to be continuation
                            if !is_blank(i + 1)
                                && next_info.indent >= min_continuation_indent
                                && next_info.visual_indent >= min_continuation_column
                            {
                                // This blank line is between paragraphs/blocks in the list item
                                list_item_lines.push(LineType::Empty);
                                i += 1;
                                continue;
                            }
                        }
                        // No indented line after blank, end of list item
                        break;
                    }

                    // Use pre-computed indent from ctx
                    let indent = line_info.indent;

                    // Valid continuation must be indented at least content_continuation_indent.
                    // For non-blank continuation, use marker_len (e.g. 2 for "- ").
                    // MkDocs strict 4-space requirement applies only after blank lines.
                    if indent >= content_continuation_indent && line_info.visual_indent >= content_continuation_column {
                        // A line kept on its own is re-indented with spaces, and
                        // implementations disagree on how much of a tab the
                        // item's indentation consumes, so an item holding a line
                        // indented with a tab is left as written.
                        leave_as_written |= line_info.content(ctx.content)[..indent].contains('\t');
                        // A list rewrite can move only the part of a JSX element
                        // above a nested item. Keep the enclosing segment as written
                        // so neither its tags nor their children change ownership.
                        leave_as_written |= line_info.is_mdx_flow;
                        let trimmed = line_info.content(ctx.content).trim();

                        // The body of a content tab (`=== "Tab"`) is every line four
                        // columns past the header, whatever block that line is in.
                        // A line that a code span runs on into is code, not a header.
                        if opens_on_tab && tab_body_column == Some(min_continuation_column) && is_blank(i - 1) {
                            tab_body_column = Some(min_continuation_column + 4);
                        }
                        let in_tab = tab_body_column.is_some_and(|column| line_info.visual_indent >= column)
                            || (is_mkdocs
                                && !line_info.in_code_block
                                && !line_info.in_pymdown_block
                                && opens_tab(lines[i])
                                && !line_ends_in_code_span(ctx, i - 1));
                        if !in_tab {
                            tab_body_column = None;
                        } else {
                            if tab_body_column.is_none_or(|column| line_info.visual_indent < column) {
                                tab_body_column = Some(line_info.visual_indent + 4);
                            }
                            tab_lines.insert(i);
                        }

                        // A PyMdown block (`/// name` to `///`) is read line by line:
                        // its markers and options hold only on lines of their own.
                        // The header of a tab holds on a line of its own as well, and
                        // its body can be any mix of blocks. Both are kept as written,
                        // whatever their lines look like. One written in an
                        // admonition's body stays in that body, so the admonition is
                        // not split around it.
                        if in_tab || line_info.in_pymdown_block {
                            let raw_content = line_info.content(ctx.content)[indent..].to_string();
                            let in_admonition_body = line_info.in_admonition
                                && matches!(
                                    list_item_lines.iter().rfind(|line| !matches!(line, LineType::Empty)),
                                    Some(LineType::AdmonitionHeader(..) | LineType::AdmonitionContent(..))
                                );
                            list_item_lines.push(if in_admonition_body {
                                LineType::AdmonitionContent(raw_content, indent)
                            } else {
                                LineType::KeptLine(raw_content, indent)
                            });
                            i += 1;
                            continue;
                        }

                        // Check for MkDocs admonition lines inside list items BEFORE
                        // checking in_code_block. Lines inside code blocks within
                        // admonitions have both in_admonition and in_code_block set;
                        // admonition membership takes priority so the entire admonition
                        // structure (including embedded code blocks) is preserved.
                        if line_info.in_admonition {
                            let raw_content = line_info.content(ctx.content);
                            if line_info.is_container_marker && mkdocs_admonitions::is_admonition_start(raw_content) {
                                let header_text = raw_content[indent..].trim_end_matches([' ', '\t']).to_string();
                                list_item_lines.push(LineType::AdmonitionHeader(header_text, indent));
                            } else {
                                let body_text = if protected_boundary(i) {
                                    raw_content[indent..].to_string()
                                } else {
                                    raw_content[indent..].trim_end_matches([' ', '\t']).to_string()
                                };
                                list_item_lines.push(LineType::AdmonitionContent(body_text, indent));
                            }
                            i += 1;
                            continue;
                        }

                        // Use pre-computed in_code_block from ctx
                        if line_info.in_code_block {
                            list_item_lines.push(LineType::CodeBlock(
                                line_info.content(ctx.content)[indent..].to_string(),
                                indent,
                            ));
                            i += 1;
                            continue;
                        }

                        // A multi-line display-math block inside the item is verbatim:
                        // its line breaks carry meaning (see
                        // `line_in_multiline_math_block`), so reuse the code-block
                        // carrier to re-emit it unchanged. A reader without math
                        // can see a code span crossing into this line from the
                        // prose above, and reflowing that prose on its own would
                        // rewrite the whitespace the span holds.
                        if self.line_in_multiline_math_block(i + 1, ctx, config) {
                            leave_as_written |= line_ends_in_code_span(ctx, i - 1);
                            list_item_lines.push(LineType::CodeBlock(
                                line_info.content(ctx.content)[indent..].to_string(),
                                indent,
                            ));
                            i += 1;
                            continue;
                        }

                        // A blockquote nested inside the list item is reflowed by the
                        // blockquote-aware path (it preserves the `>` prefix, including the
                        // list indent), not as list-item prose. Collecting it as Content
                        // would strip the markers and reflow `>` as words, collapsing the
                        // blank `>` line and dropping `>` from wrapped continuations. End
                        // the item here so the outer loop routes the blockquote line to
                        // generate_blockquote_paragraph_fix. Uncollect a pending blank so
                        // the separator between the list prose and the blockquote survives.
                        if line_info.blockquote.is_some() {
                            if matches!(list_item_lines.last(), Some(LineType::Empty)) {
                                list_item_lines.pop();
                                i -= 1;
                            }
                            break;
                        }

                        // Check if this is a SIBLING list item (breaks parent)
                        // Nested lists are indented >= marker_len and are PART of the parent item
                        // Siblings are at indent < marker_len (at or before parent marker)
                        // The parser also recognizes an item whose marker line holds
                        // nothing else, which `is_list_item` does not. A line a code
                        // span runs on into continues the paragraph that span is in,
                        // whatever marker it starts with.
                        //
                        // A thematic break of this item's own (`* * *` under its
                        // text) opens with what looks like a bullet marker and is
                        // not an item. It is one when it sits less than four
                        // columns past the item's content.
                        let marker_run = crate::lint_context::is_horizontal_rule_content(
                            line_info.content(ctx.content).trim_matches([' ', '\t', '\r']),
                        );
                        // Python-Markdown ends the list at a break short of its
                        // four-column continuation indent, and the lines after
                        // it are no longer the item's.
                        if marker_run
                            && !line_info.in_html_block
                            && ctx.flavor.requires_strict_list_indent()
                            && indent < min_continuation_indent
                        {
                            break;
                        }
                        // Inside an HTML block the run is that block's text.
                        let is_item_break = marker_run
                            && !line_info.in_html_block
                            && line_info.visual_indent.saturating_sub(item_content_col + tab_widening) < 4;
                        // The item a marker line opens inside this one has a
                        // content column of its own, and a break is measured from
                        // the column of the item it is in. A marker run under such
                        // a line is left as written with the item.
                        leave_as_written |= marker_run && opens_nested_item;
                        let starts_item = !is_item_break
                            && !line_ends_in_code_span(ctx, i - 1)
                            && (is_list_item(trimmed) || line_info.list_item.is_some());
                        if starts_item && indent < marker_len {
                            // This is a sibling item at same or higher level - end parent item
                            break;
                        }

                        // Nested list items are always processed independently
                        // by the outer loop, so break when we encounter one.
                        // If a blank line was collected before this, uncollect it
                        // so the outer loop preserves the blank between parent and nested.
                        if starts_item && indent >= marker_len {
                            if matches!(list_item_lines.last(), Some(LineType::Empty)) {
                                list_item_lines.pop();
                                i -= 1;
                            }
                            break;
                        }

                        // Normal continuation vs indented code block.
                        // Use min_continuation_indent for the threshold since
                        // code blocks start 4 spaces beyond the expected content
                        // level (which is min_continuation_indent for MkDocs).
                        // An indented code block cannot interrupt a paragraph, so
                        // a line under the item's prose continues that paragraph
                        // however deep it is indented.
                        //
                        // A task item's lines are measured from the checkbox
                        // text, four or more columns past the content the item
                        // has for CommonMark. A line that deep with no paragraph
                        // open above it is code, or text only its indentation
                        // keeps from opening a block, and stays as written.
                        // A pipe-bordered line no table holds is paragraph text
                        // as well. A marker run is kept even under such text: on
                        // a line of its own it would be written back as a break.
                        let paragraph_open = match list_item_lines.last() {
                            Some(LineType::Content(..) | LineType::SemanticLine(..)) => true,
                            Some(LineType::Table(..)) => !ctx.lines[i - 1].in_table_block,
                            _ => false,
                        };
                        let kept_by_indent = marker_len > base_marker_len
                            && !ctx.flavor.requires_strict_list_indent()
                            && line_info.visual_indent >= content_continuation_column + 4
                            && (marker_run || !paragraph_open);
                        // Text right below a tab but short of the column its body
                        // starts at goes on with the lines above it.
                        if (indent <= min_continuation_indent + 3 && !kept_by_indent)
                            || matches!(list_item_lines.last(), Some(LineType::Content(..)))
                            || tab_lines.contains(&(i - 1))
                        {
                            // Extract content (remove indentation and trailing whitespace)
                            // Preserve hard breaks (2 trailing spaces) while removing excessive whitespace
                            // See: https://github.com/rvben/rumdl/issues/76
                            let strip = continuation_indent_to_strip(ctx, i, indent, item_content_col);
                            let content = restore_code_span_line_end(
                                ctx,
                                i,
                                trim_preserving_hard_break(&line_info.content(ctx.content)[strip..]),
                            );

                            // An underline under the item's paragraph text makes
                            // that text a setext heading. The parser records no
                            // heading for one whose text starts on the marker
                            // line, so the collector cannot tell its lines from
                            // prose, and rewrapping them would end the heading
                            // elsewhere or join the underline into its text.
                            leave_as_written |= is_setext_underline_content(&content)
                                && matches!(list_item_lines.last(), Some(LineType::Content(..)));

                            // A line a code span crosses into or out of is text of
                            // the paragraph that span is in, whatever block its
                            // text alone would open. Kept on its own line, it
                            // would be written back past an indentation the span
                            // already holds part of.
                            if line_ends_in_code_span(ctx, i - 1) || line_ends_in_code_span(ctx, i) {
                                list_item_lines.push(LineType::Content(content, i + 1));
                            }
                            // Check if this is a div marker (::: opening or closing)
                            // These must be preserved on their own line, not merged into paragraphs
                            else if line_info.is_div_marker {
                                list_item_lines.push(LineType::DivMarker(content, indent));
                            }
                            // A fence marker opens or closes a code block, a
                            // heading is a block of its own, its setext text lines
                            // and underline included, a thematic break ends the
                            // paragraph above it, and a line that is one whole
                            // `$$...$$` expression renders as a display block.
                            // Each keeps the line it was written on, so the
                            // code-block carrier re-emits it unchanged between the
                            // prose above and below. A line touched by a code span
                            // crossing one of its boundaries is code, not such a
                            // block.
                            else if is_fence_marker(&content)
                                || line_info.heading.is_some()
                                || is_item_break
                                || line_info.is_setext_heading_text
                                || (is_setext_underline_content(&content) && ctx.lines[i - 1].is_setext_heading_text)
                                || ((is_self_contained_display_math_line(&content)
                                    || self.line_is_standalone_bracket_math(i + 1, ctx, config))
                                    && !line_touches_multiline_code_span(&code_span_touches, i + 1))
                            {
                                list_item_lines.push(LineType::CodeBlock(content, indent));
                            }
                            // Check if this is a semantic line (NOTE:, WARNING:, etc.).
                            else if is_semantic_line(&content) {
                                list_item_lines.push(LineType::SemanticLine(content, indent));
                            }
                            // Check if this is a snippet block delimiter (-8<- or --8<--)
                            // These must be preserved on their own lines for MkDocs Snippets extension
                            else if is_snippet_block_delimiter(&content) {
                                list_item_lines.push(LineType::SnippetLine(content, indent));
                            }
                            // Check if this is a GFM table row. Tables nested inside list
                            // items must be preserved verbatim — joining them with prose
                            // breaks the column structure.
                            //
                            // `is_potential_table_row` is intentionally permissive at the
                            // row level: any line with `|` and 2+ cells qualifies. To avoid
                            // misclassifying prose continuation lines that contain a literal
                            // pipe (e.g. "use grep | sort to ..."), require one of:
                            //   - the row is pipe-bordered (`| ... |`), the canonical form
                            //     for tables nested in lists; or
                            //   - the next line is a delimiter row (this is a header); or
                            //   - the previous classified line was already a Table (this is
                            //     a continuation row).
                            //
                            // A row the table detection found is a row whatever it holds:
                            // GFM runs the rows on without pipes until a blank line or
                            // another block.
                            else if line_info.in_table_block
                                || TableUtils::is_potential_table_row_with_flavor(&content, ctx.flavor) && {
                                    let pipe_bordered =
                                        content.trim().starts_with('|') && content.trim().ends_with('|');
                                    let next_is_delim = ctx
                                        .lines
                                        .get(i + 1)
                                        .is_some_and(|next| TableUtils::is_delimiter_row(next.content(ctx.content)));
                                    let prev_was_table = matches!(list_item_lines.last(), Some(LineType::Table(..)));
                                    pipe_bordered || next_is_delim || prev_was_table
                                }
                            {
                                list_item_lines.push(LineType::Table(content, indent));
                            } else {
                                list_item_lines.push(LineType::Content(content, i + 1));
                            }
                            i += 1;
                        } else {
                            // indent >= min_continuation_indent + 4: indented code block
                            list_item_lines.push(LineType::CodeBlock(
                                line_info.content(ctx.content)[indent..].to_string(),
                                indent,
                            ));
                            i += 1;
                        }
                    } else if matches!(list_item_lines.last(), Some(LineType::Content(..)))
                        && line_info.visual_indent < content_continuation_column
                        && is_lazy_continuation(ctx, i)
                    {
                        // A lazy continuation line continues the item's open
                        // paragraph, so it is reflowed with it. Reflowed on its own at
                        // its source column, a wrap could start a line with a marker
                        // such as `2)` that opens a list there, where no paragraph of
                        // the matched containers is open for it to continue. Only the
                        // indentation of the enclosing items the line still reaches is
                        // stripped, so a code span running into the rest leaves the
                        // item as written.
                        //
                        // A lazy line that is one whole tag would open a type-7
                        // HTML block outside the item. Such a block cannot
                        // interrupt a paragraph, so CommonMark keeps the line in
                        // the item, but markdown-rs and comrak end the item before
                        // it. Indenting the line or joining it into the paragraph
                        // changes how one of the two readings renders, so the item
                        // is left as written.
                        leave_as_written |= opens_tag_line_html_block(line_info.content(ctx.content).trim_start());
                        let strip = continuation_indent_to_strip(
                            ctx,
                            i,
                            indent,
                            enclosing_item_content_col_reached(ctx, list_start, indent),
                        );
                        let content = restore_code_span_line_end(
                            ctx,
                            i,
                            trim_preserving_hard_break(&line_info.content(ctx.content)[strip..]),
                        );
                        list_item_lines.push(LineType::Content(content, i + 1));
                        i += 1;
                    } else {
                        // Not indented enough, end of list item
                        break;
                    }
                }
                // A code span crossing out of the item's last line runs on into
                // a line the item does not collect. Its paragraph continues past
                // where the item ends, and reflowing the part inside the item
                // would rewrite the whitespace the span holds.
                leave_as_written |= line_ends_in_code_span(ctx, i - 1);
                leave_as_written |= opens_nested_item && (start_idx..i - 1).any(|idx| line_ends_in_code_span(ctx, idx));
                // Each run of content lines is one paragraph of the item.
                //
                // When a tab pads a marker on the item's first line, the
                // readers disagree on how far past the content column each
                // later line sits, so a line one of them takes for a block of
                // its own (a quote, a heading) is paragraph text to the other.
                // A code span then crosses into that line in one reading
                // only, and reflowing the paragraph above it would rewrite
                // the whitespace the span holds there.
                let readers_split_blocks = markers_padded_with_tab(lines[start_idx]);
                leave_as_written |= list_item_lines
                    .chunk_by(|a, b| matches!((a, b), (LineType::Content(..), LineType::Content(..))))
                    .any(|run| {
                        let mut texts: Vec<&str> = run
                            .iter()
                            .filter_map(|line| match line {
                                LineType::Content(text, _) => Some(text.as_str()),
                                _ => None,
                            })
                            .collect();
                        if code_span_runs_into_indentation(&texts) {
                            return true;
                        }
                        let Some(LineType::Content(_, last_line_num)) = run.last() else {
                            return false;
                        };
                        let next_line = lines
                            .get(*last_line_num)
                            .map(|line| line.trim_start_matches([' ', '\t']));
                        readers_split_blocks
                            && next_line.is_some_and(|next| {
                                texts.push(next);
                                !next.is_empty() && code_span_crosses_last_break(&texts)
                            })
                    });
                // The item a marker line opens inside this one has a content
                // column of its own. A paragraph after a blank line belongs to
                // that inner item when it reaches the inner column and to this
                // item when it does not, so it is written back at the column of
                // the item it is in. Paragraphs of both items cannot share one
                // indentation, so an item holding both is left as written.
                // Held as the inner marker's width, which is how far the inner
                // column sits past this item's, and the indentation the first
                // such paragraph was written at.
                let nested_paragraph = source_marker.as_ref().filter(|_| opens_nested_item).and_then(|outer| {
                    let inner = source_list_marker(&lines[start_idx][outer.text.len()..])?;
                    let nested_col = outer.content_col + inner.content_col;
                    let indents: Vec<usize> = list_item_lines
                        .iter()
                        .skip_while(|line| !matches!(line, LineType::Empty))
                        .filter_map(|line| match line {
                            LineType::Content(_, line_num) => Some(ctx.lines[line_num - 1].indent),
                            _ => None,
                        })
                        .collect();
                    leave_as_written |= indents.iter().any(|&indent| indent < nested_col)
                        && indents.iter().any(|&indent| indent >= nested_col);
                    let first = *indents.first()?;
                    (first >= nested_col).then_some((inner.content_col, first))
                });
                if leave_as_written {
                    // Left as written, the item renders as its author saw it.
                    continue;
                }

                // Determine the output continuation indent.
                // Normalize/Default modes canonicalize to min_continuation_indent
                // (fixing over-indented continuation). Semantic/SentencePerLine
                // modes preserve the user's actual indent since they only fix
                // line breaking, not indentation.
                let indent_size = match config.reflow_mode {
                    ReflowMode::SemanticLineBreaks | ReflowMode::SentencePerLine | ReflowMode::SentencePack => {
                        // Find indent of the first plain text continuation line,
                        // skipping the marker line (index 0), nested list items,
                        // code blocks, blank lines, and lazy lines, whose indent
                        // falls short of the item's content. Every paragraph of
                        // the item is written at this indent, and one after a
                        // blank line indented four or more past the content is
                        // a code block, so a continuation line indented that
                        // deep sets no indent.
                        list_item_lines
                            .iter()
                            .skip(1)
                            .find_map(|lt| match lt {
                                LineType::Content(_, line_num)
                                    if (content_continuation_indent..content_continuation_column + 4)
                                        .contains(&ctx.lines[line_num - 1].indent) =>
                                {
                                    Some(ctx.lines[line_num - 1].indent)
                                }
                                _ => None,
                            })
                            .unwrap_or(min_continuation_column)
                    }
                    _ => min_continuation_indent,
                };
                let indent_size = match (config.reflow_mode, nested_paragraph) {
                    (
                        ReflowMode::SemanticLineBreaks | ReflowMode::SentencePerLine | ReflowMode::SentencePack,
                        Some((_, written)),
                    ) => written,
                    _ => indent_size,
                };
                // For checkbox items in mkdocs flavor, enforce minimum indent so
                // continuation lines use the structural list indent (4), not the
                // content-aligned indent (6) which Python-Markdown doesn't support
                let has_checkbox = base_marker_len < marker_len;
                let indent_size = if has_checkbox && ctx.flavor.requires_strict_list_indent() {
                    indent_size.max(min_continuation_indent)
                } else {
                    indent_size
                };

                // Split list_item_lines into blocks (paragraphs, code blocks, nested lists, semantic lines, and HTML blocks)
                let mut builder = BlockBuilder::new_with_start_line(start_idx + 1);
                for line in &list_item_lines {
                    match line {
                        LineType::Empty => builder.feed_blank_line(),
                        LineType::Content(content, line_num) => {
                            builder.feed_content(content, ctx.lines[line_num - 1].indent)
                        }
                        LineType::CodeBlock(content, indent) => builder.feed_code_line(content, *indent),
                        LineType::KeptLine(content, indent) => builder.feed_kept_line(content, *indent),
                        LineType::SemanticLine(content, indent) => builder.feed_semantic_line(content, *indent),
                        LineType::SnippetLine(content, indent) => builder.feed_snippet_line(content, *indent),
                        LineType::DivMarker(content, indent) => builder.feed_div_marker(content, *indent),
                        LineType::AdmonitionHeader(header_text, indent) => {
                            builder.feed_admonition_header(header_text, *indent)
                        }
                        LineType::AdmonitionContent(content, indent) => {
                            builder.feed_admonition_content(content, *indent)
                        }
                        LineType::Table(content, indent) => builder.feed_table_line(content, *indent),
                    }
                }
                let blocks = builder.finalize();

                // Helper: check if a line (raw source or stripped content) is exempt
                // from line-length checks. Link reference definitions are always exempt;
                // standalone link/image lines are exempt when strict mode is off.
                // Also checks content after stripping list markers, since list item
                // continuation lines may contain link ref defs.
                let is_exempt_line = |raw_line: &str, line_num: usize| -> bool {
                    let trimmed = raw_line.trim();
                    // Link reference definitions: always exempt
                    if trimmed.starts_with('[') && trimmed.contains("]:") && LINK_REF_PATTERN.is_match(trimmed) {
                        return true;
                    }
                    // Also check after stripping list markers (for list item content)
                    if is_list_item(trimmed) {
                        let (_, content) = extract_list_marker_and_content(trimmed);
                        let content_trimmed = content.trim();
                        if content_trimmed.starts_with('[')
                            && content_trimmed.contains("]:")
                            && LINK_REF_PATTERN.is_match(content_trimmed)
                        {
                            return true;
                        }
                    }
                    // Standalone link/image lines: exempt when not strict
                    if standalone_link_ends_paragraph(ctx, line_num, config) {
                        return true;
                    }
                    // HTML-only lines: exempt when not strict
                    if !config.strict && is_html_only_line(raw_line) {
                        return true;
                    }
                    false
                };

                // Check if reflowing is needed (only for content paragraphs, not code blocks or nested lists)
                // Exclude link reference definitions and standalone link lines from content
                // so they don't pollute combined_content or trigger false reflow.
                let content_lines: Vec<String> = list_item_lines
                    .iter()
                    .filter_map(|line| {
                        if let LineType::Content(s, line_num) = line {
                            if is_exempt_line(s, *line_num) {
                                return None;
                            }
                            Some(s.clone())
                        } else {
                            None
                        }
                    })
                    .collect();

                // Check if we need to reflow this list item
                // We check the combined content to see if it exceeds length limits
                let combined_content = trim_breakable_whitespace(&Self::join_paragraph_lines(
                    ctx,
                    &content_lines,
                    config,
                    &defined_references,
                ))
                .to_string();

                // Helper to check if we should reflow in normalize mode
                let should_normalize = || {
                    // Don't normalize if the list item only contains nested lists, code blocks, or semantic lines
                    // DO normalize if it has plain text content that spans multiple lines
                    let has_code_blocks = blocks.iter().any(|b| matches!(b, Block::Code { .. }));
                    let has_semantic_lines = blocks.iter().any(|b| matches!(b, Block::SemanticLine { .. }));
                    let has_snippet_lines = blocks.iter().any(|b| matches!(b, Block::SnippetLine { .. }));
                    let has_div_markers = blocks.iter().any(|b| matches!(b, Block::DivMarker { .. }));
                    let has_admonitions = blocks.iter().any(|b| matches!(b, Block::Admonition { .. }));
                    let has_tables = blocks.iter().any(|b| matches!(b, Block::Table { .. }));
                    let has_paragraphs = blocks.iter().any(|b| matches!(b, Block::Paragraph { .. }));

                    // If we have structural blocks but no paragraphs, don't normalize
                    if (has_code_blocks
                        || has_semantic_lines
                        || has_snippet_lines
                        || has_div_markers
                        || has_admonitions
                        || has_tables)
                        && !has_paragraphs
                    {
                        return false;
                    }

                    // If we have paragraphs, check if they span multiple lines or there are multiple blocks
                    if has_paragraphs {
                        // Count only paragraphs that contain at least one non-exempt line.
                        // Paragraphs consisting entirely of link ref defs or standalone links
                        // should not trigger normalization.
                        let paragraph_count = blocks
                            .iter()
                            .filter(|b| {
                                if let Block::Paragraph { lines: para_lines, .. } = b {
                                    !para_lines
                                        .iter()
                                        .all(|(line, line_num)| is_exempt_line(line, *line_num))
                                } else {
                                    false
                                }
                            })
                            .count();
                        if paragraph_count > 1 {
                            // Multiple non-exempt paragraph blocks should be normalized
                            return true;
                        }

                        // Single paragraph block: normalize if it has multiple content lines
                        if content_lines.len() > 1 {
                            return true;
                        }
                    }

                    false
                };

                // Integrate MD030 list-marker spacing (and MD007's text-aligned
                // continuation). In Default/Normalize modes — the modes that already
                // canonicalize spacing/indent — derive the number of spaces after the
                // marker from the configured MD030 values instead of forcing a single
                // space, then align continuation lines to the resulting content column.
                // Sentence/Semantic modes only adjust line breaks, so they keep the
                // marker spacing and indentation already present in the source.
                //
                // Re-spacing the marker moves the item's content column, so it is only
                // safe when this fix rewrites every line the item owns. Nested lists,
                // nested blockquotes, and blocks after a tab-indented continuation are
                // left to the outer loop and keep their source indentation; an item that owns
                // any of them keeps its source marker and content column, and MD030
                // re-spaces it together with everything it owns.
                // The MkDocs flavor enforces a rigid structural indent (4 spaces,
                // capped via max_list_continuation_indent) that Python-Markdown
                // requires; leave its specialized handling untouched.
                //
                // A content column moved left can reach the first line after the
                // item, which stopped short of the written column and so ended
                // the item. That line would join the item, so the marker keeps
                // its spacing then.
                //
                // A tab after the marker reaches the next tab stop for
                // CommonMark, while markdown-rs counts it as one space of
                // padding. Only the marker as written keeps both readings of
                // where the item's lines belong, so it is kept.
                // Retaining any source lines also fixes the content column for
                // the other paragraphs, even when the marker itself can move.
                let keeps_source_paragraph = blocks
                    .iter()
                    .any(|block| matches!(block, Block::Paragraph { lines, .. } if protected_source(lines).is_some()));
                // A wrap can expose an inline marker as a sublist. Keeping
                // the source column lets us restore just that paragraph
                // without shifting its siblings or changing its indentation.
                let keeps_marker_column = ctx.flavor.is_pandoc_compatible()
                    && lines[list_start..i]
                        .iter()
                        .flat_map(|line| line.split_ascii_whitespace())
                        .skip(1) // the item's own marker
                        .any(layout::ordered_marker);
                let rewrites_whole_item = !((selected.is_some() && blocks.len() > 1)
                    || keeps_source_paragraph
                    || keeps_marker_column
                    || item_owns_lines_from(ctx, lines, list_start, i));
                let next_line_column = ctx.lines[i..]
                    .iter()
                    .find(|line| !line.is_blank)
                    .map(|line| line.visual_indent);
                let text_follows_block_after_checkbox = marker_len > base_marker_len
                    && blocks
                        .iter()
                        .skip_while(|block| {
                            matches!(
                                block,
                                Block::Paragraph { .. } | Block::SemanticLine { .. } | Block::Table { .. }
                            )
                        })
                        .skip(1)
                        .any(|block| !matches!(block, Block::Code { .. }));
                let respaced = if matches!(config.reflow_mode, ReflowMode::Default | ReflowMode::Normalize)
                    && !ctx.flavor.requires_strict_list_indent()
                    && rewrites_whole_item
                    && let Some(li) = ctx.lines[list_start].list_item.as_deref()
                {
                    let bullet_len = li.marker.len();
                    // The checkbox (e.g. `[ ] `) is content, not part of the list
                    // marker MD030 governs; carry it over verbatim after the spacing.
                    let checkbox_tail = marker[base_marker_len..].to_string();
                    let indent_prefix = &marker[..item_indent];

                    // Decide single- vs multi-line spacing from the *rewritten* shape,
                    // not the source. A multi-line source is not enough: plain prose
                    // continuation collapses onto the marker line during reflow, so a
                    // two-line bullet that fits becomes a single physical line and must
                    // use MD030's single-line spacing (otherwise MD013 emits a result
                    // that MD030 immediately rewrites). The emitted item stays
                    // multi-line only when reflow cannot collapse it:
                    //   - the prose wraps past the line length, or
                    //   - a structural block remains (code, table, admonition, semantic
                    //     line, snippet, div marker, HTML) that is not joinable prose, or
                    //   - more than one paragraph remains (blank-separated).
                    // The wrap test uses the single-line content column so it is
                    // independent of the spacing we are about to choose (avoiding a
                    // circular result). `ol-align-column` ignores this flag entirely in
                    // expected_spaces(), so ordered lists are unaffected.
                    //
                    // This is the rewritten-shape counterpart of MD030's
                    // `is_multi_line_list_item` (which keys off the *source*). The two
                    // are related but technically distinct and intentionally separate;
                    // if the notion of "multi-line" changes in one, revisit the other.
                    let single_col = item_indent
                        + bullet_len
                        + self.list_spacing.expected_spaces(li.is_ordered, false, bullet_len)
                        + checkbox_tail.len();
                    let prose_wraps = !combined_content.is_empty()
                        && self.calculate_effective_length(&format!("{}{combined_content}", " ".repeat(single_col)))
                            > config.line_length.effective_limit();
                    let has_structural_block = blocks.iter().any(|b| !matches!(b, Block::Paragraph { .. }));
                    let multiple_paragraphs =
                        blocks.iter().filter(|b| matches!(b, Block::Paragraph { .. })).count() > 1;
                    let is_multi = prose_wraps || has_structural_block || multiple_paragraphs;

                    let spaces = self.list_spacing.expected_spaces(li.is_ordered, is_multi, bullet_len);
                    let new_marker = format!("{indent_prefix}{}{}{checkbox_tail}", li.marker, " ".repeat(spaces));
                    let new_col = new_marker.chars().count();
                    let shift = new_col as isize - source_content_col as isize;
                    Some((new_marker, new_col, shift))
                } else {
                    None
                }
                .filter(|(_, new_col, _)| {
                    // The item's content starts at the checkbox, so that is
                    // the column a line after the item is measured against.
                    let new_content_col = new_col - (marker_len - base_marker_len);
                    tab_widening == 0
                        && next_line_column
                            .is_none_or(|column| !(new_content_col..source_content_col).contains(&column))
                })
                // After a task checkbox the rewritten column is the one the
                // checkbox text starts at, four or more past the item's
                // content. Text that follows another block there would be an
                // indented code block, so such an item keeps the column the
                // parser gives it. A code-block carrier is written at its own
                // indentation and is no such text.
                .filter(|_| !text_follows_block_after_checkbox);
                let (marker, indent_size, code_indent_shift) = respaced.unwrap_or_else(|| {
                    // The item is emitted exactly as written and the lines it owns
                    // never move. Re-emitting the normalized marker here would narrow
                    // the content column while leaving those lines behind. MkDocs
                    // keeps its structural continuation indent; elsewhere a line
                    // stays inside the item at the column the parser gives it.
                    let marker = source_marker.map_or(marker, |m| m.text);
                    let indent_size = if matches!(config.reflow_mode, ReflowMode::Default | ReflowMode::Normalize)
                        && !ctx.flavor.requires_strict_list_indent()
                    {
                        // A task item whose only other blocks are code blocks aligns
                        // its continuation lines with the checkbox text, as one
                        // without a nested block does. Code blocks keep their own
                        // indentation, so nothing else is written at this column.
                        // Any other block, or a second paragraph, would be
                        // re-indented to it and become indented code.
                        let only_code_follows = matches!(blocks.first(), Some(Block::Paragraph { .. }))
                            && blocks.iter().skip(1).all(|block| matches!(block, Block::Code { .. }));
                        if marker_len > base_marker_len && only_code_follows && tab_widening == 0 && source_padding == 0
                        {
                            self.calculate_string_length(&marker).max(item_content_col)
                        } else {
                            item_content_col + tab_widening
                        }
                    } else {
                        indent_size
                    };
                    (marker, indent_size, 0isize)
                });
                // The same holds for an indent taken from the marker's width
                // where the source gives none to keep.
                let indent_size =
                    if text_follows_block_after_checkbox && indent_size >= item_content_col + tab_widening + 4 {
                        item_content_col + tab_widening
                    } else {
                        indent_size
                    };
                let indent_size = match (config.reflow_mode, nested_paragraph) {
                    (ReflowMode::Default | ReflowMode::Normalize, Some((inner_marker_width, _))) => {
                        indent_size + inner_marker_width
                    }
                    _ => indent_size,
                };
                // Python-Markdown keeps a block after a blank line in the item only
                // at its four-column continuation indent, while the lines under the
                // marker may sit at the marker's width. A later block written that
                // deep therefore stays there when the first paragraph's lines set a
                // shallower indentation.
                let block_indent = |block: &Block| -> usize {
                    let source_indent = match block {
                        Block::Paragraph { lines, .. } => lines.first().map(|(_, number)| ctx.lines[number - 1].indent),
                        Block::SemanticLine { indent, .. }
                        | Block::SnippetLine { indent, .. }
                        | Block::DivMarker { indent, .. } => Some(*indent),
                        Block::Code { .. } | Block::Html { .. } | Block::Table { .. } | Block::Admonition { .. } => {
                            None
                        }
                    };
                    // A line short of the body of a tab on the marker line ends the tab. Any
                    // further in, it would be part of the body.
                    if opens_on_tab
                        && let Some(indent) = source_indent
                        && indent < min_continuation_column
                    {
                        indent
                    } else if ctx.flavor.requires_strict_list_indent()
                        && source_indent.is_some_and(|indent| indent >= min_continuation_indent)
                    {
                        indent_size.max(min_continuation_indent)
                    } else {
                        indent_size
                    }
                };

                // A colon-led line with a line of its paragraph before it opens a
                // definition and makes the item a definition list. Joining the
                // lines flattens that into prose, so the item is left as the
                // author wrote it. The first line of each paragraph is prose
                // whatever it starts with, since a definition needs a term on
                // the line before it. Content lines arrive with the item's own
                // indentation already off, which is what the marker's
                // indentation is counted from.
                let contains_definition_list = blocks.iter().any(|block| match block {
                    Block::Paragraph { lines: para_lines, .. } => para_lines
                        .iter()
                        .skip(1)
                        .any(|(line, _)| crate::utils::text_reflow::is_definition_list_marker(line)),
                    _ => false,
                });

                // Whether a run of prose lines between hard breaks, written as one
                // line, stays within the line length. The run is measured with
                // the prefix and the hard break it is emitted with: the marker
                // for the first run of the item, the continuation indent for the
                // others.
                let run_fits_on_one_line = |segment: &[(String, usize)], prefix_width: usize| -> bool {
                    if config.line_length.is_unlimited() {
                        return true;
                    }
                    let ends_with_hard_break = |line: &str, line_num: usize| {
                        has_hard_break(line) && !line_ends_in_code_span(ctx, line_num - 1)
                    };
                    let mut hard_break_width = 0;
                    let segment_lines: Vec<String> = segment
                        .iter()
                        .map(|(line, line_num)| {
                            let line = line.strip_suffix('\r').unwrap_or(line);
                            if !ends_with_hard_break(line, *line_num) {
                                line.to_string()
                            } else if let Some(text) = line.strip_suffix('\\') {
                                hard_break_width = 1;
                                text.trim_end_matches([' ', '\t']).to_string()
                            } else if let Some(text) = line.strip_suffix("  ") {
                                hard_break_width = 2;
                                text.trim_end_matches([' ', '\t']).to_string()
                            } else {
                                line.to_string()
                            }
                        })
                        .collect();
                    let joined = trim_breakable_whitespace(&Self::join_paragraph_lines(
                        ctx,
                        &segment_lines,
                        config,
                        &defined_references,
                    ))
                    .to_string();
                    self.calculate_effective_length(&joined) + prefix_width + hard_break_width
                        <= config.line_length.get()
                };

                // How many leading lines of a paragraph are kept as written: all
                // of them when every line is exempt, else the link reference
                // definitions opening it. After a task checkbox the item's first
                // line is inline text, so it is never a definition.
                let item_opens_with_checkbox = marker_len > base_marker_len;
                let verbatim_line_count = |block_idx: usize, para_lines: &[(String, usize)]| -> usize {
                    if para_lines
                        .iter()
                        .all(|(line, line_num)| is_exempt_line(line, *line_num))
                    {
                        para_lines.len()
                    } else {
                        let skip_first = item_opens_with_checkbox && block_idx == 0;
                        para_lines
                            .iter()
                            .enumerate()
                            .take_while(|(idx, (line, _))| !(skip_first && *idx == 0) && may_be_link_ref_def(line))
                            .count()
                    }
                };

                // A run of prose lines between hard breaks that spans several
                // physical lines. The reflow joins the runs that fit on one line
                // and writes the others back as they were, so an item with no
                // fitting run produces no change and no warning. Link reference
                // definitions opening a paragraph are kept as written and never
                // joined.
                let has_wrapped_prose_run = || {
                    let ends_with_hard_break = |line: &str, line_num: usize| {
                        has_hard_break(line) && !line_ends_in_code_span(ctx, line_num - 1)
                    };
                    blocks.iter().enumerate().any(|(block_idx, block)| {
                        let Block::Paragraph { lines: para_lines, .. } = block else {
                            return false;
                        };
                        let verbatim = verbatim_line_count(block_idx, para_lines);
                        split_into_segments(&para_lines[verbatim..], ends_with_hard_break)
                            .iter()
                            .any(|segment| segment.len() > 1)
                    })
                };

                let needs_reflow = !contains_definition_list
                    && !holds_definition_list(ctx, list_start, i - 1)
                    && match config.reflow_mode {
                        ReflowMode::SentencePack => true,
                        ReflowMode::Normalize => {
                            // Only reflow if:
                            // 1. Any non-exempt paragraph, when joined, exceeds the limit, OR
                            // 2. Any admonition content line exceeds the limit, OR
                            // 3. The list item should be normalized (has multi-line plain text)
                            let any_paragraph_exceeds = blocks.iter().any(|block| match block {
                                Block::Paragraph { lines: para_lines, .. } => {
                                    if para_lines
                                        .iter()
                                        .all(|(line, line_num)| is_exempt_line(line, *line_num))
                                    {
                                        return false;
                                    }
                                    let joined = Self::join_paragraph_lines(
                                        ctx,
                                        &para_lines.iter().map(|(l, _)| l.as_str()).collect::<Vec<_>>(),
                                        config,
                                        &defined_references,
                                    );
                                    let with_marker =
                                        format!("{}{}", " ".repeat(indent_size), trim_breakable_whitespace(&joined));
                                    self.calculate_effective_length(&with_marker) > config.line_length.get()
                                }
                                Block::Admonition {
                                    content_lines,
                                    header_indent,
                                    ..
                                } => content_lines.iter().any(|(content, indent)| {
                                    if content.is_empty() {
                                        return false;
                                    }
                                    let with_indent = format!("{}{}", " ".repeat(*indent.max(header_indent)), content);
                                    self.calculate_effective_length(&with_indent) > config.line_length.get()
                                }),
                                _ => false,
                            });
                            if any_paragraph_exceeds {
                                true
                            } else {
                                should_normalize()
                            }
                        }
                        ReflowMode::SentencePerLine => {
                            // Check if list item has multiple sentences
                            let sentences = split_into_sentences_with_link_text(
                                &combined_content,
                                Some(&defined_references),
                                config.require_sentence_capital,
                                config.cjk_soft_break,
                                config.sentence_syntax(ctx.flavor),
                                &config.abbreviations_for_reflow(),
                            );
                            sentences.len() > 1 || has_wrapped_prose_run()
                        }
                        ReflowMode::SemanticLineBreaks => {
                            let sentences =
                                Self::reflow_sentence_count(ctx, &combined_content, config, &defined_references);
                            sentences > 1
                                || has_wrapped_prose_run()
                                || (list_start..i).any(|line_idx| {
                                    let line = lines[line_idx];
                                    let trimmed = line.trim();
                                    if trimmed.is_empty() || is_exempt_line(line, line_idx + 1) {
                                        return false;
                                    }
                                    self.calculate_effective_length(line) > config.line_length.get()
                                })
                        }
                        ReflowMode::Default => {
                            // In default mode, only reflow if any individual non-exempt line exceeds limit
                            (list_start..i).any(|line_idx| {
                                let line = lines[line_idx];
                                let trimmed = line.trim();
                                // Skip blank lines and exempt lines
                                if trimmed.is_empty() || is_exempt_line(line, line_idx + 1) {
                                    return false;
                                }
                                self.calculate_effective_length(line) > config.line_length.get()
                            })
                        }
                    };

                if needs_reflow {
                    let retained_before = retained_lines.len();
                    let mut reflowable_lines = std::collections::HashSet::new();
                    let start_range = ctx.whole_line_byte_range(list_start + 1);
                    let end_line = i - 1;
                    let end_range = if end_line == lines.len() - 1 && !ctx.content.ends_with('\n') {
                        ctx.line_text_byte_range(end_line + 1, 1, lines[end_line].len() + 1)
                    } else {
                        ctx.whole_line_byte_range(end_line + 1)
                    };
                    let byte_range = start_range.start..end_range.end;

                    // Reflow each block (paragraphs only, preserve code blocks)
                    // When line_length = 0 (no limit), use a very large value for reflow
                    let reflow_line_length = |indent: usize| {
                        if config.line_length.is_unlimited() {
                            usize::MAX
                        } else {
                            config.line_length.get().saturating_sub(indent).max(1)
                        }
                    };
                    let mut reflow_options = Self::reflow_options(ctx, config, reflow_line_length(indent_size));

                    let mut result: Vec<String> = Vec::new();
                    let mut selection = selected.map(|_| layout::ListSelection::default());
                    let mut is_first_block = true;

                    for (block_idx, block) in blocks.iter().enumerate() {
                        let block_indent = block_indent(block);
                        let expected_indent = " ".repeat(block_indent);
                        reflow_options.line_length = reflow_line_length(block_indent);
                        let separate_next = |result: &mut Vec<String>| {
                            if blocks.get(block_idx + 1).is_some_and(Block::wants_preceding_blank)
                                && result.last().is_none_or(|line| !line.is_empty())
                            {
                                result.push(String::new());
                            }
                        };
                        match block {
                            Block::Paragraph { lines: para_lines, .. } => {
                                // A paragraph whose lines are all exempt (link ref defs,
                                // standalone links) is kept as written, since reflowing
                                // would corrupt link ref defs. Link reference definitions
                                // opening a paragraph are kept as written too: a definition
                                // ends at its line, so text joined onto its destination
                                // would turn it into visible text. Only what follows is
                                // reflowed.
                                let verbatim = verbatim_line_count(block_idx, para_lines);
                                let (verbatim_lines, prose_lines) = para_lines.split_at(verbatim);

                                for (line, number) in verbatim_lines {
                                    if protected_boundary(*number - 1) {
                                        retained_lines.insert(*number);
                                        result.push(lines[*number - 1].to_string());
                                        is_first_block = false;
                                    } else if is_first_block {
                                        // The item's first line still carries the
                                        // marker padding past its first space, which
                                        // `marker` already accounts for.
                                        result.push(format!("{marker}{}", line.trim_start()));
                                        is_first_block = false;
                                    } else {
                                        result.push(format!("{expected_indent}{line}"));
                                    }
                                }
                                if let Some(source) = protected_source(prose_lines) {
                                    retained_lines.extend(prose_lines.iter().map(|(_, number)| *number));
                                    result.extend(source);
                                    is_first_block = false;
                                } else if !prose_lines.is_empty() {
                                    let first_output = result.len();
                                    // Split the paragraph into segments at hard break boundaries
                                    // Each segment can be reflowed independently
                                    // Trailing spaces that a code span carries across
                                    // the line break are code, not a hard break.
                                    let ends_with_hard_break = |line: &str, line_num: usize| {
                                        has_hard_break(line) && !line_ends_in_code_span(ctx, line_num - 1)
                                    };
                                    let segments = split_into_segments(prose_lines, ends_with_hard_break);

                                    for (segment_idx, segment) in segments.iter().enumerate() {
                                        // Check if this segment ends with a hard break and what type
                                        let hard_break_type = segment.last().and_then(|(line, line_num)| {
                                            let line = line.strip_suffix('\r').unwrap_or(line);
                                            if !ends_with_hard_break(line, *line_num) {
                                                None
                                            } else if line.ends_with('\\') {
                                                Some("\\")
                                            } else if line.ends_with("  ") {
                                                Some("  ")
                                            } else {
                                                None
                                            }
                                        });

                                        // Join and reflow the segment (removing the hard break marker for processing)
                                        let segment_for_reflow: Vec<String> = segment
                                            .iter()
                                            .map(|(line, line_num)| {
                                                // Strip hard break marker (2 spaces or backslash) for reflow processing
                                                if !ends_with_hard_break(line, *line_num) {
                                                    line.clone()
                                                } else if line.ends_with('\\') {
                                                    line[..line.len() - 1].trim_end_matches([' ', '\t']).to_string()
                                                } else if line.ends_with("  ") {
                                                    line[..line.len() - 2].trim_end_matches([' ', '\t']).to_string()
                                                } else {
                                                    line.clone()
                                                }
                                            })
                                            .collect();

                                        let segment_text = trim_breakable_whitespace(&Self::join_paragraph_lines(
                                            ctx,
                                            &segment_for_reflow,
                                            config,
                                            &defined_references,
                                        ))
                                        .to_string();
                                        // A break can own the opening list marker even
                                        // when it has no prose. Keep its original line,
                                        // as for a sentence that cannot fit on one line.
                                        let starts_item = is_first_block && segment_idx == 0;
                                        if (segment_text.is_empty() && hard_break_type.is_some())
                                            || (config.reflow_mode == ReflowMode::SentencePerLine
                                                && segment.len() > 1
                                                && !run_fits_on_one_line(
                                                    segment,
                                                    if starts_item {
                                                        self.calculate_string_length(&marker)
                                                    } else {
                                                        block_indent
                                                    },
                                                )
                                                && split_into_sentences_with_link_text(
                                                    &segment_text,
                                                    Some(&defined_references),
                                                    config.require_sentence_capital,
                                                    config.cjk_soft_break,
                                                    config.sentence_syntax(ctx.flavor),
                                                    &config.abbreviations_for_reflow(),
                                                )
                                                .len()
                                                    == 1)
                                        {
                                            for (_, line_num) in segment {
                                                let written = ctx.lines[line_num - 1].content(ctx.content);
                                                result.push(written.strip_suffix('\r').unwrap_or(written).to_string());
                                            }
                                            is_first_block = false;
                                        } else if !segment_text.is_empty() {
                                            reflow_options.first_line_length = if config.reflow_mode
                                                == ReflowMode::SentencePack
                                                && is_first_block
                                                && segment_idx == 0
                                                && !config.line_length.is_unlimited()
                                            {
                                                Some(
                                                    config
                                                        .line_length
                                                        .effective_limit()
                                                        .saturating_sub(self.calculate_string_length(&marker))
                                                        .max(1),
                                                )
                                            } else if matches!(
                                                config.reflow_mode,
                                                ReflowMode::Default | ReflowMode::Normalize
                                            ) && is_first_block
                                                && segment_idx == 0
                                                && !config.line_length.is_unlimited()
                                            {
                                                // The marker can be wider than the continuation
                                                // indent (a task checkbox in an item that keeps
                                                // its parser column), so the first line has a
                                                // narrower budget than the lines after it.
                                                Some(
                                                    config
                                                        .line_length
                                                        .effective_limit()
                                                        .saturating_sub(self.calculate_string_length(&marker))
                                                        .max(1),
                                                )
                                            } else {
                                                None
                                            };
                                            let mut reflowed =
                                                Self::reflow_document_line(ctx, &segment_text, &reflow_options);

                                            if is_first_block && segment_idx == 0 {
                                                // An item's text can open containers of its own
                                                // (`- > quote`, `- - nested`). A line holding only
                                                // their markers opens them empty, and the text
                                                // after it then sits outside them, so the markers
                                                // keep their first word even when it overflows.
                                                while reflowed.len() > 1 && holds_only_container_markers(&reflowed[0]) {
                                                    let next = reflowed.remove(1);
                                                    reflowed[0] = format!("{} {next}", reflowed[0]);
                                                }
                                                // First segment of first block starts with marker
                                                result.push(format!("{marker}{}", reflowed[0]));
                                                for line in reflowed.iter().skip(1) {
                                                    result.push(format!("{expected_indent}{line}"));
                                                }
                                                is_first_block = false;
                                            } else {
                                                // Subsequent segments
                                                for line in reflowed {
                                                    result.push(format!("{expected_indent}{line}"));
                                                }
                                            }

                                            // If this segment had a hard break, add it back to the last line
                                            // Preserve the original hard break format (backslash or two spaces)
                                            if let Some(break_marker) = hard_break_type
                                                && let Some(last_line) = result.last_mut()
                                            {
                                                last_line.push_str(break_marker);
                                            }
                                        }
                                    }
                                    let source = prose_lines.iter().map(|(_, number)| lines[*number - 1]);
                                    let output = result[first_output..].iter().map(String::as_str);
                                    if (ctx.flavor.is_pandoc_compatible()
                                        || ctx.flavor == crate::config::MarkdownFlavor::MkDocs)
                                        && !layout::list_markers(ctx.flavor, source)
                                            .eq(layout::list_markers(ctx.flavor, output))
                                    {
                                        result.truncate(first_output);
                                        for (_, number) in prose_lines {
                                            retained_lines.insert(*number);
                                            result.push(lines[*number - 1].to_owned());
                                        }
                                    } else {
                                        if let Some(selected) = &mut selection {
                                            selected.record(prose_lines, first_output..result.len());
                                        }
                                        reflowable_lines.extend(prose_lines.iter().map(|(_, number)| *number));
                                    }
                                }

                                separate_next(&mut result);
                            }
                            Block::Code {
                                lines: code_lines,
                                has_preceding_blank: _,
                            } => {
                                // Preserve code blocks as-is with original indentation
                                // NOTE: Blank line before code block is handled by the previous block
                                // (see paragraph block's logic above)

                                for (idx, (content, orig_indent)) in code_lines.iter().enumerate() {
                                    if is_first_block && idx == 0 {
                                        // First line of first block gets marker
                                        result.push(format!(
                                            "{marker}{}",
                                            " ".repeat(orig_indent - marker_len) + content.as_str()
                                        ));
                                        is_first_block = false;
                                    } else if content.is_empty() {
                                        result.push(String::new());
                                    } else {
                                        // Shift nested code with the marker so it stays
                                        // aligned under content when MD030 widens spacing.
                                        result.push(format!(
                                            "{}{}",
                                            " ".repeat((*orig_indent as isize + code_indent_shift).max(0) as usize),
                                            content
                                        ));
                                    }
                                }
                            }
                            Block::SemanticLine {
                                content,
                                has_preceding_blank,
                                has_following_blank,
                                ..
                            } => {
                                // Preserve semantic lines (NOTE:, WARNING:, etc.) as-is on their own line.
                                // Without a blank line around it the marker line continues the
                                // paragraph it sits in, so a blank line is written only where the
                                // source had one; adding one would split that paragraph in two.
                                if *has_preceding_blank
                                    && !is_first_block
                                    && result.last().is_none_or(|s: &String| !s.is_empty())
                                {
                                    result.push(String::new());
                                }

                                if is_first_block {
                                    // First block starts with marker
                                    result.push(format!("{marker}{content}"));
                                    is_first_block = false;
                                } else {
                                    // Subsequent blocks use expected indent
                                    result.push(format!("{expected_indent}{content}"));
                                }

                                if *has_following_blank && block_idx < blocks.len() - 1 {
                                    result.push(String::new());
                                }
                            }
                            Block::SnippetLine { content, .. } | Block::DivMarker { content, .. } => {
                                // Snippet delimiters (-8<-) and div markers (::: opening or
                                // closing) keep their own line, and the blank line the
                                // source had after one.
                                if is_first_block {
                                    result.push(format!("{marker}{content}"));
                                    is_first_block = false;
                                } else {
                                    result.push(format!("{expected_indent}{content}"));
                                }
                                if blocks.get(block_idx + 1).is_some_and(Block::wants_preceding_blank) {
                                    result.push(String::new());
                                }
                            }
                            Block::Html {
                                lines: html_lines,
                                has_preceding_blank: _,
                            } => {
                                // HTML text keeps its indentation past the item's content
                                // column, which is part of the block (inside a `<pre>`,
                                // visibly), so it moves with the marker like code does.
                                // NOTE: Blank line before HTML block is handled by the previous block

                                for (idx, (line, orig_indent)) in html_lines.iter().enumerate() {
                                    if is_first_block && idx == 0 {
                                        // First line of first block gets marker
                                        result.push(format!("{marker}{line}"));
                                        is_first_block = false;
                                    } else if line.is_empty() {
                                        // Preserve blank lines inside HTML blocks
                                        result.push(String::new());
                                    } else {
                                        result.push(format!(
                                            "{}{line}",
                                            " ".repeat((*orig_indent as isize + code_indent_shift).max(0) as usize)
                                        ));
                                    }
                                }

                                // Add blank line after HTML block if there's a next block.
                                // Only add if not already ending with one (avoids double blanks
                                // when the HTML block itself contained a trailing blank line).
                                separate_next(&mut result);
                            }
                            Block::Table {
                                lines: table_lines,
                                has_preceding_blank: _,
                            } => {
                                // Preserve table rows verbatim with their original indentation.
                                // Reflowing rows would corrupt column alignment and inject `|`
                                // characters mid-paragraph (issue #590).
                                // The leading blank line is emitted by the previous block.
                                for (idx, (content, orig_indent)) in table_lines.iter().enumerate() {
                                    if is_first_block && idx == 0 {
                                        // First line of first block gets the list marker
                                        result.push(format!(
                                            "{marker}{}",
                                            " ".repeat(orig_indent.saturating_sub(marker_len)) + content.as_str()
                                        ));
                                        is_first_block = false;
                                    } else {
                                        // Shift nested table rows with the marker so they
                                        // stay aligned when MD030 widens marker spacing.
                                        result.push(format!(
                                            "{}{}",
                                            " ".repeat((*orig_indent as isize + code_indent_shift).max(0) as usize),
                                            content
                                        ));
                                    }
                                }

                                // Add blank line after table block if there's a next block.
                                separate_next(&mut result);
                            }
                            Block::Admonition {
                                header,
                                header_indent,
                                header_line,
                                content_lines: admon_lines,
                            } => {
                                // Reconstruct admonition block with header at original indent
                                // and body content reflowed to fit within the line length limit

                                // Add blank line before admonition if not first block
                                if !is_first_block && result.last().is_none_or(|s: &String| !s.is_empty()) {
                                    result.push(String::new());
                                }

                                // Output the header at its original indent
                                let header_indent_str = " ".repeat(*header_indent);
                                if is_first_block {
                                    result.push(format!(
                                        "{marker}{}",
                                        " ".repeat(header_indent.saturating_sub(marker_len)) + header.as_str()
                                    ));
                                    is_first_block = false;
                                } else {
                                    result.push(format!("{header_indent_str}{header}"));
                                }

                                // Segment body content into code and PyMdown blocks
                                // (verbatim) and text paragraphs (reflowable), separated
                                // by blank lines.
                                // Code lines keep their own source indentation.
                                enum AdmonSegment {
                                    Text(Vec<(String, usize)>),
                                    /// Text, indentation and line index
                                    Code(Vec<(String, usize, usize)>),
                                }

                                let mut segments: Vec<AdmonSegment> = Vec::new();
                                let mut current_text = Vec::new();
                                let mut current_code: Vec<(String, usize, usize)> = Vec::new();
                                let mut in_admon_code = false;
                                // Track the opening fence character so closing fences
                                // must match (backticks close backticks, tildes close tildes)
                                let mut fence_char: char = '`';

                                // Opening fences: ``` or ~~~ followed by optional info string
                                let get_opening_fence = |s: &str| -> Option<(char, usize)> {
                                    let t = s.trim_start();
                                    if t.starts_with("```") {
                                        Some(('`', t.bytes().take_while(|&b| b == b'`').count()))
                                    } else if t.starts_with("~~~") {
                                        Some(('~', t.bytes().take_while(|&b| b == b'~').count()))
                                    } else {
                                        None
                                    }
                                };
                                // Closing fences: ONLY fence chars + optional trailing spaces
                                let get_closing_fence = |s: &str| -> Option<(char, usize)> {
                                    let t = s.trim();
                                    if t.starts_with("```") && t.bytes().all(|b| b == b'`') {
                                        Some(('`', t.len()))
                                    } else if t.starts_with("~~~") && t.bytes().all(|b| b == b'~') {
                                        Some(('~', t.len()))
                                    } else {
                                        None
                                    }
                                };
                                let mut fence_len: usize = 3;
                                let kept_whole =
                                    |line: usize| ctx.lines[line].in_pymdown_block || tab_lines.contains(&line);

                                for (offset, (content, orig_indent)) in admon_lines.iter().enumerate() {
                                    if kept_whole(header_line + offset) {
                                        if !current_text.is_empty() {
                                            segments.push(AdmonSegment::Text(std::mem::take(&mut current_text)));
                                        }
                                        current_code.push((content.clone(), *orig_indent, header_line + offset));
                                        continue;
                                    }
                                    if !in_admon_code && !current_code.is_empty() {
                                        segments.push(AdmonSegment::Code(std::mem::take(&mut current_code)));
                                    }
                                    if in_admon_code {
                                        // Closing fence must use the same character, be
                                        // at least as long, and have no info string
                                        if let Some((ch, len)) = get_closing_fence(content)
                                            && ch == fence_char
                                            && len >= fence_len
                                        {
                                            current_code.push((content.clone(), *orig_indent, header_line + offset));
                                            in_admon_code = false;
                                            segments.push(AdmonSegment::Code(std::mem::take(&mut current_code)));
                                            continue;
                                        }
                                        current_code.push((content.clone(), *orig_indent, header_line + offset));
                                    } else if let Some((ch, len)) = get_opening_fence(content) {
                                        if !current_text.is_empty() {
                                            segments.push(AdmonSegment::Text(std::mem::take(&mut current_text)));
                                        }
                                        in_admon_code = true;
                                        fence_char = ch;
                                        fence_len = len;
                                        current_code.push((content.clone(), *orig_indent, header_line + offset));
                                    } else if content.is_empty() {
                                        if !current_text.is_empty() {
                                            segments.push(AdmonSegment::Text(std::mem::take(&mut current_text)));
                                        }
                                    } else {
                                        current_text.push((content.clone(), header_line + 1 + offset));
                                    }
                                }
                                if !current_code.is_empty() {
                                    segments.push(AdmonSegment::Code(std::mem::take(&mut current_code)));
                                }
                                if !current_text.is_empty() {
                                    segments.push(AdmonSegment::Text(std::mem::take(&mut current_text)));
                                }

                                // Output each segment
                                for segment in &segments {
                                    // Keep a literal first line immediately below its
                                    // header. A blank can move code out of the container.
                                    let adjacent_literal = matches!(segment, AdmonSegment::Text(lines)
                                        if lines.first().is_some_and(|(_, number)| *number == header_line + 1
                                            && regions.literal[*number - 1]));
                                    // A blank line can also change what such a block
                                    // holds, so its edges keep the source's spacing.
                                    let first = match segment {
                                        AdmonSegment::Text(lines) => lines[0].1 - 1,
                                        AdmonSegment::Code(lines) => lines[0].2,
                                    };
                                    let touches_kept = !is_blank_source_line(ctx, first - 1)
                                        && (kept_whole(first) || kept_whole(first - 1));
                                    if !adjacent_literal && !touches_kept {
                                        result.push(String::new());
                                    }

                                    match segment {
                                        AdmonSegment::Code(lines) => {
                                            for (line, orig_indent, _) in lines {
                                                if line.is_empty() {
                                                    // Preserve blank lines inside code blocks
                                                    result.push(String::new());
                                                } else {
                                                    let indent_str = " ".repeat(*orig_indent);
                                                    result.push(format!("{indent_str}{line}"));
                                                }
                                            }
                                        }
                                        AdmonSegment::Text(lines) => {
                                            if let Some(source) = protected_source(lines) {
                                                retained_lines.extend(lines.iter().map(|(_, number)| *number));
                                                result.extend(source);
                                                continue;
                                            }
                                            reflowable_lines.extend(lines.iter().map(|(_, number)| *number));
                                            let text: Vec<_> = lines.iter().map(|(line, _)| line).collect();
                                            let paragraph_text = trim_breakable_whitespace(
                                                &Self::join_paragraph_lines(ctx, &text, config, &defined_references),
                                            )
                                            .to_string();
                                            if paragraph_text.is_empty() {
                                                continue;
                                            }
                                            // A preceding code block can start farther in than this paragraph.
                                            let body_indent = ctx.lines[lines[0].1 - 1].visual_indent;
                                            let body_indent_str = " ".repeat(body_indent);
                                            let width = if config.line_length.is_unlimited() {
                                                usize::MAX
                                            } else {
                                                config.line_length.get().saturating_sub(body_indent).max(1)
                                            };
                                            let options = Self::reflow_options(ctx, config, width);
                                            let reflowed = Self::reflow_document_line(ctx, &paragraph_text, &options);
                                            let first_output = result.len();
                                            for line in &reflowed {
                                                result.push(format!("{body_indent_str}{line}"));
                                            }
                                            if let Some(selected) = &mut selection {
                                                selected.record(lines, first_output..result.len());
                                            }
                                        }
                                    }
                                }

                                // Add blank line after admonition if there's a next block
                                separate_next(&mut result);
                            }
                        }
                    }

                    let reflowed_text = if let Some(selected) = selection {
                        let Some(text) = selected.assemble(lines, list_start..i, &result, line_ending) else {
                            continue;
                        };
                        text
                    } else {
                        result.join(line_ending)
                    };

                    // Preserve trailing newline
                    let replacement = if end_line < lines.len() - 1 || ctx.content.ends_with('\n') {
                        format!("{reflowed_text}{line_ending}")
                    } else {
                        reflowed_text
                    };

                    // Get the original text to compare
                    let original_text = &ctx.content[byte_range.clone()];

                    // Use the collector's classification. A lazy continuation can
                    // be prose even when it starts with a semantic marker.
                    let has_retained_lines = retained_lines.len() != retained_before;
                    let should_count_for_length = |line_idx: usize| {
                        let number = line_idx + 1;
                        reflowable_lines.contains(&number)
                            && !retained_lines.contains(&number)
                            && !lines[line_idx].trim().is_empty()
                            && !is_exempt_line(lines[line_idx], number)
                    };
                    let max_physical_length = (list_start..i)
                        .filter(|&idx| should_count_for_length(idx))
                        .map(|idx| self.calculate_effective_length(lines[idx]))
                        .max()
                        .unwrap_or(0);
                    // `line-length = 0` means "no limit", so no physical line can be
                    // "over"; the message below then describes a structural join rather
                    // than a length violation.
                    let any_paragraph_line_over =
                        !config.line_length.is_unlimited() && max_physical_length > config.line_length.get();

                    // Normalize mode reflows list-item prose just like paragraphs:
                    // joining continuation lines and re-wrapping to `line-length`.
                    // `prose_changed` is true only when the reflow alters the words or
                    // line breaks, not when it would merely re-indent continuation
                    // lines or trim trailing whitespace. Comparing the texts with each
                    // line's leading and trailing whitespace removed isolates "did the
                    // words/line breaks change" from "did the surrounding whitespace
                    // change". Continuation indentation is MD077's responsibility and
                    // trailing whitespace is MD009's; an MD013 warning for either would
                    // both duplicate those rules and resurface a persistent advisory on
                    // already-fitting items that users disable MD013 fixing to avoid.
                    let prose_changed = {
                        let stripped = |text: &str| text.lines().map(str::trim).collect::<Vec<_>>().join("\n");
                        stripped(original_text) != stripped(&replacement)
                    };
                    // Warn when the reflow rewraps prose (the normalize feature for
                    // list items), or when a physical line genuinely exceeds the limit
                    // and the reflow can change something (a true length violation,
                    // even if all that changes is the continuation indent). A line that
                    // is already optimal in both respects produces no warning.
                    if config.reflow_mode == ReflowMode::Default && !any_paragraph_line_over {
                        continue;
                    }
                    let gate_ok = prose_changed || (any_paragraph_line_over && original_text != replacement);
                    if gate_ok && plan.preserves_line_meaning(ctx, byte_range.clone(), &replacement) {
                        // Generate an appropriate message based on why reflow is needed
                        let message = match config.reflow_mode {
                            ReflowMode::SentencePack => "List item should pack complete sentences".to_string(),
                            ReflowMode::SentencePerLine => {
                                let num_sentences = split_into_sentences_with_link_text(
                                    &combined_content,
                                    Some(&defined_references),
                                    config.require_sentence_capital,
                                    config.cjk_soft_break,
                                    config.sentence_syntax(ctx.flavor),
                                    &config.abbreviations_for_reflow(),
                                )
                                .len();
                                let num_lines = content_lines.len();
                                if num_lines == 1 {
                                    // Single line with multiple sentences
                                    format!("Line contains {num_sentences} sentences (one sentence per line required)")
                                } else {
                                    // Multiple lines - could be split sentences or mixed
                                    format!(
                                        "Paragraph should have one sentence per line (found {num_sentences} sentences across {num_lines} lines)"
                                    )
                                }
                            }
                            ReflowMode::SemanticLineBreaks => {
                                let num_sentences =
                                    Self::reflow_sentence_count(ctx, &combined_content, config, &defined_references);
                                format!("Paragraph should use semantic line breaks ({num_sentences} sentences)")
                            }
                            ReflowMode::Normalize => {
                                // When a physical line genuinely exceeds the limit, report
                                // it as a length violation. Otherwise the reflow is a
                                // structural normalization (joining/re-wrapping multi-line
                                // content that already fits), mirroring the paragraph path.
                                if any_paragraph_line_over {
                                    format!(
                                        "Line length {} exceeds {} characters",
                                        max_physical_length,
                                        config.line_length.get()
                                    )
                                } else {
                                    format!(
                                        "List item could be normalized to use line length of {} characters",
                                        config.line_length.get()
                                    )
                                }
                            }
                            ReflowMode::Default => format!(
                                "Line length {} exceeds {} characters",
                                max_physical_length,
                                config.line_length.get()
                            ),
                        };

                        let diagnostic_start = if has_retained_lines {
                            let Some(idx) = (list_start..i).find(|&idx| {
                                should_count_for_length(idx)
                                    && (!any_paragraph_line_over
                                        || self.calculate_effective_length(lines[idx]) > config.line_length.get())
                            }) else {
                                continue;
                            };
                            idx
                        } else {
                            list_start
                        };
                        targets.record(reflowable_lines);
                        warnings.push(LintWarning {
                            rule_name: Some(self.name().to_string()),
                            message,
                            line: diagnostic_start + 1,
                            column: 1,
                            end_line: end_line + 1,
                            end_column: lines[end_line].chars().count() + 1,
                            severity: Severity::Warning,
                            fix: Some(crate::rule::Fix::new(byte_range, replacement)),
                        });
                    }
                }
                continue;
            }

            // A definition's text reflows below, inside the definition. The rest
            // of a definition list is left as written: a term is one line of its
            // own, and a line holding a definition's marker but none of its text
            // opens a block the definition nests (a list, a quote, a code block)
            // or leaves the text for the lines below it.
            let definition_text = ctx.definition_text_at(line_num).cloned();
            if definition_text.is_none() && ctx.is_in_definition_list(line_num) {
                i += 1;
                continue;
            }

            // Found start of a paragraph - collect all lines in it
            let paragraph_start = i;
            let mut paragraph_lines = vec![lines[i]];
            i += 1;

            while i < lines.len() {
                let next_line = lines[i];
                let next_line_num = i + 1;
                let next_trimmed = next_line.trim();

                // A governed attribute line ends the paragraph above it in every
                // shape, including ones no attribute recognizer below accepts,
                // such as `{ hidden }` or `{: ref}`.
                if regions.literal[i] || plan.attr_edge_line(i) {
                    break;
                }

                // The checks below read one line at a time, and some of what
                // they stop at only looks like a block start. A code span still
                // open at the end of the line above proves the parser read on,
                // and reflowing the paragraph without the rest of the span
                // would rewrite the whitespace the span holds.
                if line_ends_in_code_span(ctx, i - 1) {
                    paragraph_lines.push(next_line);
                    i += 1;
                    continue;
                }

                // Stop at paragraph boundaries
                if next_trimmed.is_empty()
                    || ctx.line_info(next_line_num).is_some_and(|info| info.in_code_block)
                    || ctx.line_info(next_line_num).is_some_and(|info| info.in_front_matter)
                    || ctx.line_info(next_line_num).is_some_and(|info| info.in_html_block)
                    || ctx.line_info(next_line_num).is_some_and(|info| info.in_html_comment || ctx.line_overlaps_obsidian_comment(info))
                    || ctx
                        .line_info(next_line_num)
                        .is_some_and(crate::lint_context::types::LineInfo::is_myst_structural_line)
                    || ctx.line_holds_html_block(i)
                    // Retain source boundaries before fence-like lines, even
                    // when a backtick in the info string makes the fence invalid.
                    // Joining these lines can change neighboring GFM autolinks.
                    || (ctx.lines[i].visual_indent <= 3
                        && (next_trimmed.starts_with("```") || next_trimmed.starts_with("~~~")))
                    || ctx.line_info(next_line_num).is_some_and(|info| info.in_esm_block)
                    || ctx.line_info(next_line_num).is_some_and(|info| info.in_jsx_expression)
                    || ctx.line_info(next_line_num).is_some_and(|info| info.in_jsx_block)
                    || ctx.line_info(next_line_num).is_some_and(|info| info.in_mdx_comment)
                    || ctx
                        .line_info(next_line_num)
                        .is_some_and(super::super::lint_context::types::LineInfo::in_mkdocs_container)
                    || (next_line_num > 0
                        && next_line_num <= ctx.lines.len()
                        && ctx.lines[next_line_num - 1].blockquote.is_some())
                    || next_trimmed.starts_with('#')
                    // A setext heading ends the paragraph before it. The flag is
                    // set on every line of the heading's text, so the paragraph
                    // stops at the first of them and absorbs no heading text.
                    // That also protects the underline, which can only follow the
                    // last text line, so absorbing the construct and joining it
                    // into prose is unreachable from here. `is_horizontal_rule`
                    // below catches a `---` underline only by coincidence (3+
                    // dashes are also a thematic break); `=` and short `-` runs
                    // have no such overlap.
                    || is_setext_heading_text_line(ctx, next_line_num)
                    || TableUtils::is_potential_table_row_with_flavor(next_line, ctx.flavor)
                    || opens_bare_item(ctx, i)
                    || (is_list_item(next_trimmed)
                        && (in_list(paragraph_start) || {
                            // Only an ordered marker numbered one interrupts a
                            // top-level paragraph. Treating a wrapped `7.` or
                            // `819)` as a new item adds list indentation inside
                            // any code span that continues onto the next line.
                            let digits = next_trimmed.bytes().take_while(u8::is_ascii_digit).count();
                            digits == 0 || next_trimmed[..digits].trim_start_matches('0') == "1"
                        }))
                    // The context knows a break the line text alone cannot show,
                    // such as one MDX reads under four or more spaces of indent.
                    || ctx.line_info(next_line_num).is_some_and(|info| info.is_horizontal_rule)
                    || is_horizontal_rule(next_line)
                    || (next_trimmed.starts_with('[') && next_line.contains("]:"))
                    || is_template_directive_only(next_line)
                    || is_standalone_attr_list(next_line)
                    || is_snippet_block_delimiter(next_line)
                    || ctx.line_info(next_line_num).is_some_and(|info| info.is_div_marker)
                    || is_html_only_line(next_line)
                    || self.line_in_multiline_math_block(next_line_num, ctx, config)
                    // A line that is one whole `$$...$$` expression renders as a
                    // display block, so it ends the paragraph above it and is
                    // reflowed on its own. A line touched by a code span crossing
                    // one of its boundaries is code, not such a block.
                    || ((is_self_contained_display_math_line(next_line)
                        || self.line_is_standalone_bracket_math(next_line_num, ctx, config))
                        && !line_touches_multiline_code_span(&code_span_touches, next_line_num))
                    || standalone_link_ends_paragraph(ctx, next_line_num, config)
                    // A definition's text ends where the parser ends it.
                    || definition_text
                        .as_ref()
                        .is_some_and(|text| next_line_num > text.end_line)
                {
                    break;
                }

                // Check if the previous line ends with a hard break (2+ spaces or backslash)
                if i > 0 && has_hard_break(lines[i - 1]) {
                    // Don't include lines after hard breaks in the same paragraph
                    break;
                }

                paragraph_lines.push(next_line);
                i += 1;
            }

            if selected.is_some_and(|selection| !(paragraph_start + 1..=i).any(|line| selection.contains(&line))) {
                continue;
            }

            // After a bare marker, the first line's indent preserves whether
            // the paragraph belongs to the item. That indent is not necessarily
            // structural on later lines: inside a code span, parsers can retain
            // it as code text. Inspect the source before stripping the prefix,
            // which would hide that ambiguity from the guard below.
            if paragraph_start > 0
                && opens_bare_item(ctx, paragraph_start - 1)
                && code_span_runs_into_indentation(&paragraph_lines)
            {
                continue;
            }

            // Compute the structural indent of a continuation paragraph.
            // Indented continuation lines that follow a nested list arrive here
            // with their structural indentation intact (e.g. 2 spaces for a
            // top-level list item). Stripping the indent before reflow and
            // re-applying it afterward prevents the fixer from moving those
            // lines to column 0.
            //
            // The container guard is essential: top-level paragraphs that happen
            // to start with spaces (insignificant in Markdown) must NOT have those
            // spaces preserved or injected by the fixer.
            //
            // A lazy line falls short of the content of the item the paragraph
            // starts in, so its indentation does not count: the reflowed lines
            // belong to the item.
            //
            // Text under a marker with nothing after it is inside the item or
            // outside it according to how far its first line is indented, so
            // the first line's own indentation is kept for every line. A shared
            // indent taken from the other lines, which may be lazy or sit in
            // another item of a marker chain, could move the first line across
            // that boundary.
            let footnote_continuation = ctx.lines[paragraph_start].in_footnote_definition && !in_list(paragraph_start);
            let common_indent: String = if paragraph_start > 0 && opens_bare_item(ctx, paragraph_start - 1) {
                let first = paragraph_lines[0];
                first[..first.len() - first.trim_start_matches([' ', '\t']).len()].to_string()
            } else if in_list(paragraph_start) {
                let indent_of = |l: &str| l.len() - l.trim_start_matches([' ', '\t']).len();
                let item_content_col = ctx.lines[..paragraph_start].iter().rev().find_map(|info| {
                    info.list_item
                        .as_ref()
                        // Even an empty marker without source padding has a
                        // content column one space beyond the marker. Lazy
                        // lines short of it cannot reduce the paragraph indent.
                        .map(|item| item.content_column.max(item.marker_column + item.marker.len() + 1))
                        .filter(|&col| col <= indent_of(paragraph_lines[0]))
                });
                let min_len = paragraph_lines
                    .iter()
                    .filter(|l| !trim_breakable_whitespace(l).is_empty())
                    .map(|l| indent_of(l))
                    .filter(|&indent| item_content_col.is_none_or(|col| indent >= col))
                    .min()
                    .unwrap_or(0);
                paragraph_lines
                    .iter()
                    .find(|l| !trim_breakable_whitespace(l).is_empty())
                    .map_or_default(|l| l[..min_len].to_string())
            } else if footnote_continuation {
                // A fence on the marker line leaves later paragraphs to this
                // path. Their first line's indentation keeps them in the note.
                let first = paragraph_lines[0];
                first[..first.len() - first.trim_start_matches([' ', '\t']).len()].to_string()
            } else {
                String::new()
            };

            // What the reflowed lines are written after. A definition's text
            // starting on its marker line keeps the marker and the spacing the
            // author gave it, and its other lines are indented to where the text
            // starts, which is the definition's content column, or to four
            // columns when that is less. Text starting on a later line, a later
            // paragraph of the definition or the part after a hard break, keeps
            // the indentation its first line has. Everything else takes the
            // common indent: the first line and the rest alike.
            let (first_prefix, rest_indent) = match &definition_text {
                Some(text) => {
                    let indent_width = |line: &str| {
                        crate::utils::calculate_indentation_width_default(
                            &line[..line.len() - line.trim_start_matches([' ', '\t']).len()],
                        )
                    };
                    let text_lines = &lines[text.start_line - 1..text.end_line];
                    let marker_prefix = text.marker_prefix_len.map(|len| &text_lines[0][..len]);
                    // The colon takes one column, and a tab after it reaches the
                    // next tab stop. The other lines take at least four columns
                    // even after a narrower marker (`: text`): they continue the
                    // paragraph at any indentation in CommonMark, but
                    // Python-Markdown keeps a line indented less than four in the
                    // definition only when no other definition follows it
                    // directly, and otherwise reads the text as terms of a new
                    // list.
                    let continuation = match marker_prefix {
                        Some(prefix) => {
                            crate::utils::calculate_indentation_width_default(&prefix.replacen(':', " ", 1)).max(4)
                        }
                        None => indent_width(text_lines[0]),
                    };
                    // A hard break splits the text into parts reflowed one at a
                    // time. With a line after the break indented less than the
                    // continuation, reflowing one part would leave the parts
                    // indented differently, and Python-Markdown ends the
                    // definition at the first line indented less than the lines
                    // before it, so the text is left as written.
                    let split_by_hard_break = text_lines[..text_lines.len() - 1]
                        .iter()
                        .any(|line| has_hard_break(line));
                    if split_by_hard_break && text_lines[1..].iter().any(|line| indent_width(line) < continuation) {
                        i = paragraph_start + paragraph_lines.len();
                        continue;
                    }
                    match marker_prefix.filter(|_| text.start_line == paragraph_start + 1) {
                        Some(prefix) => (prefix.to_string(), " ".repeat(continuation)),
                        None => {
                            let first_line = lines[paragraph_start];
                            let indent =
                                &first_line[..first_line.len() - first_line.trim_start_matches([' ', '\t']).len()];
                            (indent.to_string(), indent.to_string())
                        }
                    }
                }
                None => (common_indent.clone(), common_indent.clone()),
            };

            // Combine paragraph lines into a single string for processing.
            // This must be done BEFORE the needs_reflow check for sentence-per-line mode.
            let stripped: Vec<&str> = if definition_text.is_some() {
                paragraph_lines
                    .iter()
                    .enumerate()
                    .map(|(idx, l)| {
                        if idx == 0 {
                            &l[first_prefix.len()..]
                        } else {
                            l.trim_start_matches([' ', '\t'])
                        }
                    })
                    .collect()
            } else {
                paragraph_lines
                    .iter()
                    .enumerate()
                    .map(|(idx, l)| {
                        if footnote_continuation && idx > 0 {
                            // Only four structural spaces belong to the note.
                            // Extra or lazy indentation can be literal code.
                            // The soft-break join trims prose indentation.
                            l.strip_prefix("    ").unwrap_or(l)
                        } else {
                            l.strip_prefix(common_indent.as_str())
                                .unwrap_or_else(|| l.trim_start_matches([' ', '\t']))
                        }
                    })
                    .collect()
            };
            if code_span_runs_into_indentation(&stripped) {
                i = paragraph_start + paragraph_lines.len();
                continue;
            }
            let paragraph_text = Self::join_paragraph_lines(ctx, &stripped, config, &defined_references);

            // A colon-led line with a line of the paragraph before it opens a
            // definition, and joining the lines would flatten the definition
            // list into prose, so the paragraph is skipped. Its first line is
            // prose whatever it starts with, since a definition needs a term on
            // the line before it. The indentation a marker is allowed is
            // counted from the block's own content, so a list item's
            // indentation comes off first. A paragraph holding a line of a
            // definition the parser opens on a colon touching its text is
            // skipped too when its inline constructs differ between the two
            // readings, since the context reports only the parser's.
            let contains_definition_list = paragraph_lines.iter().skip(1).any(|line| {
                let content = line.strip_prefix(rest_indent.as_str()).unwrap_or(line.trim_start());
                crate::utils::text_reflow::is_definition_list_marker(content)
            }) || (paragraph_start..paragraph_start + paragraph_lines.len())
                .any(|idx| ctx.in_colon_definition(idx + 1));

            if contains_definition_list {
                // Don't reflow definition lists - skip this paragraph
                i = paragraph_start + paragraph_lines.len();
                continue;
            }

            // Skip reflowing if this paragraph contains MkDocs Snippets markers
            // Snippets blocks (-8<- ... -8<-) should be preserved exactly
            let contains_snippets = paragraph_lines.iter().any(|line| is_snippet_block_delimiter(line));

            if contains_snippets {
                // Don't reflow Snippets blocks - skip this paragraph
                i = paragraph_start + paragraph_lines.len();
                continue;
            }

            // Leave a line of a multi-line display-math block as it is, where
            // joining lines would corrupt the equation (see
            // `line_in_multiline_math_block`). Only the first line has to be
            // asked about: such a line ends the paragraph above it, so a
            // paragraph reaching here holds one only when it starts on one.
            //
            // Only that line is passed over, not the rest of what was collected
            // with it: prose written directly under the closing delimiter is an
            // ordinary paragraph and still reflows.
            if self.line_in_multiline_math_block(paragraph_start + 1, ctx, config) {
                i = paragraph_start + 1;
                continue;
            }

            // A line that is one whole `$$...$$` expression is a display block:
            // it keeps the line it was written on, and the prose under it is an
            // ordinary paragraph that still reflows. The line above ended at
            // this one, so a paragraph reaching here holds one only when it
            // starts on one. A paragraph can start on a line touched by a code
            // span crossing one of its boundaries, under a hard break the span
            // holds, and its first line is code then.
            if (is_self_contained_display_math_line(lines[paragraph_start])
                || self.line_is_standalone_bracket_math(paragraph_start + 1, ctx, config))
                && !line_touches_multiline_code_span(&code_span_touches, paragraph_start + 1)
            {
                i = paragraph_start + 1;
                continue;
            }

            if protected_paragraph(paragraph_start..paragraph_start + paragraph_lines.len())
                || (protect_tabs && crate::utils::text_reflow::has_literal_tab(ctx, stripped.iter().copied()))
            {
                i = paragraph_start + paragraph_lines.len();
                continue;
            }

            // Pandoc renders even a terminal space after an abbreviation
            // as a nonbreaking space. It has no following word to carry it
            // through gap normalization, so retain the original paragraph.
            let pandoc = ctx.flavor.is_pandoc_compatible();
            let footnote_layout = footnote_continuation
                && pandoc
                && semantic_layout
                && first_prefix == rest_indent
                && stripped
                    .iter()
                    .all(|line| crate::utils::text_reflow::is_plain_prose_line(line))
                && stripped.iter().any(|line| {
                    line.split_ascii_whitespace()
                        .any(crate::utils::text_reflow::pandoc_abbreviation)
                });
            if (prose_only || footnote_layout)
                && pandoc
                && paragraph_lines.iter().any(|line| {
                    let text = line.trim_end_matches([' ', '\t']);
                    text.len() != line.len() && crate::utils::text_reflow::pandoc_abbreviation(text)
                })
            {
                i = paragraph_start + paragraph_lines.len();
                continue;
            }

            let layout = if footnote_layout {
                let width = config
                    .line_length
                    .get()
                    .saturating_sub(self.calculate_string_length(&rest_indent))
                    .max(1);
                crate::utils::text_reflow::plain_layout(
                    &stripped,
                    &Self::reflow_options(ctx, config, width),
                    true,
                    None,
                    None,
                )
            } else {
                prose_options.as_ref().and_then(|options| {
                    crate::utils::text_reflow::plain_layout(
                        &paragraph_lines,
                        options,
                        pandoc,
                        None,
                        plan.phrases.as_ref(),
                    )
                })
            };
            if let Some(layout) = &layout
                && !crate::utils::text_reflow::preserves_content(&paragraph_text, &layout.lines)
            {
                i = paragraph_start + paragraph_lines.len();
                continue;
            }
            let layout_count = layout.as_ref().map(|layout| layout.sentence_count);
            let semantic_count = std::cell::LazyCell::new(|| {
                layout_count
                    .unwrap_or_else(|| Self::reflow_sentence_count(ctx, &paragraph_text, config, &defined_references))
            });

            // Check if this paragraph needs reflowing
            let needs_reflow = match config.reflow_mode {
                ReflowMode::SentencePack => true,
                ReflowMode::Normalize => self.normalize_mode_needs_reflow(paragraph_lines.iter().copied(), config),
                ReflowMode::SentencePerLine => {
                    // In sentence-per-line mode, check if the JOINED paragraph has multiple sentences
                    // Note: we check the joined text because sentences can span multiple lines
                    let sentences = split_into_sentences_with_link_text(
                        &paragraph_text,
                        Some(&defined_references),
                        config.require_sentence_capital,
                        config.cjk_soft_break,
                        config.sentence_syntax(ctx.flavor),
                        &config.abbreviations_for_reflow(),
                    );

                    // Always reflow if multiple sentences on one line
                    if sentences.len() > 1 {
                        true
                    } else if paragraph_lines.len() > 1 {
                        // For single-sentence paragraphs spanning multiple lines:
                        // Reflow if they COULD fit on one line (respecting line-length constraint)
                        if config.line_length.is_unlimited() {
                            // No line-length constraint - always join single sentences
                            true
                        } else {
                            // Only join if it fits within line-length.
                            // paragraph_text has the prefix stripped, so add back
                            // the prefix of the first line, the one line the
                            // joined sentence is written on.
                            let effective_length =
                                self.calculate_effective_length(&paragraph_text) + first_prefix.len();
                            effective_length <= config.line_length.get()
                        }
                    } else {
                        false
                    }
                }
                ReflowMode::SemanticLineBreaks => {
                    let sentences = *semantic_count;
                    // Reflow if multiple sentences, multiple lines, or any line exceeds limit
                    sentences > 1
                        || paragraph_lines.len() > 1
                        || paragraph_lines
                            .iter()
                            .any(|line| self.calculate_effective_length(line) > config.line_length.get())
                }
                ReflowMode::Default => {
                    // In default mode, only reflow if lines exceed limit
                    paragraph_lines
                        .iter()
                        .any(|line| self.calculate_effective_length(line) > config.line_length.get())
                }
            };

            if needs_reflow {
                // Calculate byte range for this paragraph
                // Use whole_line_range for each line and combine
                let start_range = ctx.whole_line_byte_range(paragraph_start + 1);
                let end_line = paragraph_start + paragraph_lines.len() - 1;

                // For the last line, we want to preserve any trailing newline
                let end_range = if end_line == lines.len() - 1 && !ctx.content.ends_with('\n') {
                    // Last line without trailing newline - use line_text_range
                    ctx.line_text_byte_range(end_line + 1, 1, lines[end_line].len() + 1)
                } else {
                    // Not the last line or has trailing newline - use whole_line_range
                    ctx.whole_line_byte_range(end_line + 1)
                };

                let byte_range = start_range.start..end_range.end;

                // Check if the paragraph ends with a hard break and what type
                let hard_break_type = paragraph_lines.last().and_then(|line| {
                    let line = line.strip_suffix('\r').unwrap_or(line);
                    if line.ends_with('\\') {
                        Some("\\")
                    } else if line.ends_with("  ") {
                        Some("  ")
                    } else {
                        None
                    }
                });

                let mut reflowed = if let Some(layout) = layout {
                    layout.lines
                } else {
                    // Reflow the paragraph
                    // When line_length = 0 (no limit), use a very large value for reflow
                    let reflow_line_length = if config.line_length.is_unlimited() {
                        usize::MAX
                    } else {
                        config.line_length.get().saturating_sub(rest_indent.len()).max(1)
                    };
                    let reflow_options =
                        paragraph_options.get_or_insert_with(|| Self::reflow_options(ctx, config, reflow_line_length));
                    reflow_options.line_length = reflow_line_length;
                    reflow_options.first_line_length = None;
                    reflow_options.wrap_code_spans =
                        config.reflow_break_code_spans && first_prefix.is_empty() && rest_indent.is_empty();
                    if config.reflow_mode == ReflowMode::SentencePack && !config.line_length.is_unlimited() {
                        reflow_options.first_line_length = Some(
                            config
                                .line_length
                                .effective_limit()
                                .saturating_sub(self.calculate_string_length(&first_prefix))
                                .max(1),
                        );
                    }
                    let wrapped = Self::reflow_document_line(ctx, &paragraph_text, reflow_options);
                    if pandoc_wrap
                        && prose_only
                        && !crate::utils::text_reflow::preserves_pandoc_abbreviations(
                            &paragraph_lines.join("\n"),
                            &wrapped.join("\n"),
                        )
                        && let Some(retry) =
                            crate::utils::text_reflow::plain_layout(&stripped, reflow_options, true, None, None)
                        && crate::utils::text_reflow::preserves_content(&paragraph_text, &retry.lines)
                    {
                        retry.lines
                    } else {
                        wrapped
                    }
                };

                if regions.creates_table(
                    paragraph_start + paragraph_lines.len(),
                    paragraph_lines.len(),
                    reflowed.len(),
                ) || (footnote_continuation && unsafe_footnote_wrap(&stripped, &reflowed))
                {
                    continue;
                }

                // Re-apply the prefix to each non-empty reflowed line so that the
                // replacement preserves the original structural indentation.
                for (idx, line) in reflowed.iter_mut().enumerate() {
                    let prefix = if idx == 0 { &first_prefix } else { &rest_indent };
                    if !line.is_empty() && !prefix.is_empty() {
                        *line = format!("{prefix}{line}");
                    }
                }

                // If the original paragraph ended with a hard break, preserve it
                // Preserve the original hard break format (backslash or two spaces)
                if let Some(break_marker) = hard_break_type
                    && !reflowed.is_empty()
                {
                    let last_idx = reflowed.len() - 1;
                    if !has_hard_break(&reflowed[last_idx]) {
                        reflowed[last_idx].push_str(break_marker);
                    }
                }

                let reflowed_text = reflowed.join(line_ending);

                // Preserve trailing newline if the original paragraph had one
                let replacement = if end_line < lines.len() - 1 || ctx.content.ends_with('\n') {
                    format!("{reflowed_text}{line_ending}")
                } else {
                    reflowed_text
                };

                // Get the original text to compare
                let original_text = &ctx.content[byte_range.clone()];

                // A paragraph following a nested list still belongs to the outer item.
                if (ctx.flavor.is_pandoc_compatible() || ctx.flavor == crate::config::MarkdownFlavor::MkDocs)
                    && in_list(paragraph_start)
                    && !layout::list_markers(ctx.flavor, original_text.lines())
                        .eq(layout::list_markers(ctx.flavor, replacement.lines()))
                {
                    continue;
                }

                // Only generate a warning if the replacement is different from the original
                if original_text != replacement && plan.preserves_line_meaning(ctx, byte_range.clone(), &replacement) {
                    // Determine which line ranges and messages to report based on the reflow mode.
                    let warnings_to_report: Vec<(usize, usize, String)> = match config.reflow_mode {
                        ReflowMode::SentencePack => vec![(
                            paragraph_start + 1,
                            end_line + 1,
                            "Paragraph should pack complete sentences".to_string(),
                        )],
                        ReflowMode::Default => {
                            // In default mode, report a warning for *every* line in the paragraph
                            // that exceeds the limit. Each warning will carry the same paragraph-level
                            // fix, making all of them auto-fixable.
                            paragraph_lines
                                .iter()
                                .enumerate()
                                .filter(|(_, line)| self.calculate_effective_length(line) > config.line_length.get())
                                .map(|(idx, _)| {
                                    let violating_line = paragraph_start + idx + 1;
                                    (
                                        violating_line,
                                        violating_line,
                                        format!("Line length exceeds {} characters", config.line_length.get()),
                                    )
                                })
                                .collect()
                        }
                        ReflowMode::Normalize => {
                            // In normalize mode, report the whole paragraph as needing normalization.
                            vec![(
                                paragraph_start + 1,
                                end_line + 1,
                                format!(
                                    "Paragraph could be normalized to use line length of {} characters",
                                    config.line_length.get()
                                ),
                            )]
                        }
                        ReflowMode::SentencePerLine => {
                            // In sentence-per-line mode, highlight the entire paragraph that needs reformatting.
                            let num_sentences = split_into_sentences_with_link_text(
                                &paragraph_text,
                                Some(&defined_references),
                                config.require_sentence_capital,
                                config.cjk_soft_break,
                                config.sentence_syntax(ctx.flavor),
                                &config.abbreviations_for_reflow(),
                            )
                            .len();
                            let message = if paragraph_lines.len() == 1 {
                                // Single line with multiple sentences
                                format!("Line contains {num_sentences} sentences (one sentence per line required)")
                            } else {
                                // Multiple lines - could be split sentences or mixed
                                let num_lines = paragraph_lines.len();
                                format!(
                                    "Paragraph should have one sentence per line (found {num_sentences} sentences across {num_lines} lines)"
                                )
                            };
                            vec![(paragraph_start + 1, paragraph_start + paragraph_lines.len(), message)]
                        }
                        ReflowMode::SemanticLineBreaks => {
                            // In semantic-line-breaks mode, highlight the entire paragraph.
                            let num_sentences = *semantic_count;
                            vec![(
                                paragraph_start + 1,
                                paragraph_start + paragraph_lines.len(),
                                format!("Paragraph should use semantic line breaks ({num_sentences} sentences)"),
                            )]
                        }
                    };

                    // Generate the actual lint warnings. All warnings for this paragraph
                    // share the same paragraph-level fix.
                    // The editor already has per-line diagnostics. It needs one
                    // copy of the replacement regardless of the paragraph length.
                    targets.record(paragraph_start + 1..=end_line + 1);
                    let limit = if selected.is_some() {
                        1
                    } else {
                        warnings_to_report.len()
                    };
                    for (w_start, w_end, msg) in warnings_to_report.into_iter().take(limit) {
                        warnings.push(LintWarning {
                            rule_name: Some(self.name().to_string()),
                            message: msg,
                            line: w_start,
                            column: 1,
                            end_line: w_end,
                            end_column: lines[w_end.saturating_sub(1)].chars().count() + 1,
                            severity: Severity::Warning,
                            fix: Some(crate::rule::Fix::new(byte_range.clone(), replacement.clone())),
                        });
                    }
                }
            }
        }

        warnings
    }

    /// Calculate string length based on the configured length mode
    fn calculate_string_length(&self, s: &str) -> usize {
        match self.config.length_mode {
            LengthMode::Chars => s.chars().count(),
            LengthMode::Visual => s.width(),
            LengthMode::Bytes => s.len(),
        }
    }

    /// Calculate effective line length
    ///
    /// Returns the actual display length of the line using the configured length mode.
    fn calculate_effective_length(&self, line: &str) -> usize {
        self.calculate_string_length(line)
    }

    /// Calculate line length with inline link/image URLs removed.
    ///
    /// For each inline link `[text](url)` or image `![alt](url)` on the line,
    /// computes the "savings" from removing the URL portion (keeping only `[text]`
    /// or `![alt]`). Returns `effective_length - total_savings`.
    ///
    /// Handles nested constructs (e.g., `[![img](url)](url)`) by only counting the
    /// outermost construct to avoid double-counting.
    fn length_without_inline_link_urls(
        &self,
        effective_length: usize,
        line_number: usize,
        ctx: &crate::lint_context::LintContext,
    ) -> usize {
        let line_range = ctx.line_content_byte_range(line_number);
        let line_byte_end = line_range.end;

        // Collect inline links/images on this line: (byte_offset, byte_end, text_only_display_len)
        let mut constructs: Vec<(usize, usize, usize)> = Vec::new();

        for link in ctx.links_on_line(line_number) {
            if link.is_reference {
                continue;
            }
            if !matches!(link.link_type, LinkType::Inline) {
                continue;
            }
            if link.byte_end > line_byte_end {
                continue;
            }
            let text_only_len = 2 + self.calculate_string_length(&link.text);
            constructs.push((link.byte_offset, link.byte_end, text_only_len));
        }

        for image in ctx.images_on_line(line_number) {
            if image.is_reference {
                continue;
            }
            if !matches!(image.link_type, LinkType::Inline) {
                continue;
            }
            if image.byte_end > line_byte_end {
                continue;
            }
            let text_only_len = 3 + self.calculate_string_length(&image.alt_text);
            constructs.push((image.byte_offset, image.byte_end, text_only_len));
        }

        if constructs.is_empty() {
            return effective_length;
        }

        // Sort by byte offset to handle overlapping/nested constructs
        constructs.sort_by_key(|&(start, _, _)| start);

        let mut total_savings: usize = 0;
        let mut last_end: usize = 0;

        for (start, end, text_only_len) in &constructs {
            // Skip constructs nested inside a previously counted one
            if *start < last_end {
                continue;
            }
            // Full construct length in configured length mode
            let full_source = &ctx.content[*start..*end];
            let full_len = self.calculate_string_length(full_source);
            total_savings += full_len.saturating_sub(*text_only_len);
            last_end = *end;
        }

        effective_length.saturating_sub(total_savings)
    }
}
