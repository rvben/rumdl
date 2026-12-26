use crate::rule::{Fix, FixCapability, LintError, LintResult, LintWarning, Rule, RuleCategory, Severity};
use crate::rule_config_serde::{FlavorOverrideNotice, option_is_explicit};
use crate::utils::calculate_indentation_width_default;
use crate::utils::mdg;
use crate::utils::range_utils::calculate_line_range;
use toml;

mod md046_config;
pub use md046_config::CodeBlockStyle;
use md046_config::MD046Config;

/// Reports the MDG style override once per process; see [`FlavorOverrideNotice`].
static MDG_STYLE_OVERRIDE: FlavorOverrideNotice = FlavorOverrideNotice::new();
static MDX_STYLE_OVERRIDE: FlavorOverrideNotice = FlavorOverrideNotice::new();

/// Pre-computed context arrays for indented code block detection.
struct IndentContext<'a> {
    in_list_context: &'a [bool],
    /// Lines belonging to a non-code container whose body can legitimately
    /// hold verbatim fence markers: HTML/MDX comments, raw HTML blocks, JSX
    /// blocks, mkdocstrings blocks, footnote definitions, blockquotes and
    /// front matter. `detect_style` leaves their fence markers out of its
    /// tally, keeping detection in lockstep with the skip list in `check`.
    in_comment_or_html: &'a [bool],
    /// Per-line content column of the most recent list item this line
    /// belongs to (in list continuation), or None if not in list context.
    ///
    /// A fence inside a list item may be indented up to 3 columns past this
    /// baseline, so fence detection, closer matching and the fenced-to-indented
    /// conversion all measure from it.
    list_item_baseline: &'a [Option<usize>],
}

/// Owned backing storage for [`IndentContext`], built once per `check`/`fix`
/// invocation by [`MD046CodeBlockStyle::build_indent_context`].
struct OwnedIndentContext {
    in_list_context: Vec<bool>,
    in_comment_or_html: Vec<bool>,
    list_item_baseline: Vec<Option<usize>>,
}

impl OwnedIndentContext {
    fn borrow(&self) -> IndentContext<'_> {
        IndentContext {
            in_list_context: &self.in_list_context,
            in_comment_or_html: &self.in_comment_or_html,
            list_item_baseline: &self.list_item_baseline,
        }
    }
}

/// Rule MD046: Code block style
///
/// See [docs/md046.md](../../docs/md046.md) for full documentation, configuration, and examples.
///
/// This rule is triggered when code blocks do not use a consistent style (either fenced or indented).
#[derive(Clone)]
pub struct MD046CodeBlockStyle {
    config: MD046Config,
    /// Whether `style` came from the configuration rather than from the
    /// default. MDG enforces fenced either way; this only decides whether the
    /// user is told that the style they asked for was not adopted.
    style_explicit: bool,
}

impl MD046CodeBlockStyle {
    /// Style required by the flavor before any document-specific detection.
    pub fn required_style(flavor: crate::config::MarkdownFlavor) -> Option<CodeBlockStyle> {
        matches!(
            flavor,
            crate::config::MarkdownFlavor::MDG | crate::config::MarkdownFlavor::MDX
        )
        .then_some(CodeBlockStyle::Fenced)
    }

    /// The fence `fix` opens when it converts an indented block.
    const FENCE: &'static str = "```";

    pub fn new(style: CodeBlockStyle) -> Self {
        Self {
            config: MD046Config { style },
            style_explicit: true,
        }
    }

    pub fn from_config_struct(config: MD046Config) -> Self {
        Self {
            config,
            style_explicit: false,
        }
    }

    /// Check if line has valid fence indentation per CommonMark spec (0-3 spaces)
    ///
    /// Per CommonMark 0.31.2: "An opening code fence may be indented 0-3 spaces."
    /// 4+ spaces of indentation makes it an indented code block instead.
    fn has_valid_fence_indent(line: &str) -> bool {
        calculate_indentation_width_default(line) < 4
    }

    /// Check fence indentation relative to an enclosing list item's content
    /// column. CommonMark applies the container prefix before its 0-3-space
    /// fence rule, so a nested fence can have 4+ leading spaces in the source.
    fn has_valid_fence_indent_at(line: &str, baseline: usize) -> bool {
        let indent = calculate_indentation_width_default(line);
        indent >= baseline && indent - baseline < 4
    }

    /// Check if a line is a valid fenced code block start per CommonMark spec
    ///
    /// Per CommonMark 0.31.2: "A code fence is a sequence of at least three consecutive
    /// backtick characters (`) or tilde characters (~). An opening code fence may be
    /// indented 0-3 spaces."
    ///
    /// This means 4+ spaces of indentation makes it an indented code block instead,
    /// where the fence characters become literal content.
    fn is_fenced_code_block_start(&self, line: &str) -> bool {
        if !Self::has_valid_fence_indent(line) {
            return false;
        }

        let trimmed = line.trim_start();
        trimmed.starts_with("```") || trimmed.starts_with("~~~")
    }

    fn is_fenced_code_block_start_at(&self, line: &str, baseline: usize) -> bool {
        if baseline == 0 {
            return self.is_fenced_code_block_start(line);
        }

        Self::has_valid_fence_indent_at(line, baseline)
            && (line.trim_start().starts_with("```") || line.trim_start().starts_with("~~~"))
    }

    fn is_closing_fence(line: &str, fence_char: char, opener_len: usize, baseline: usize) -> bool {
        if !Self::has_valid_fence_indent_at(line, baseline) {
            return false;
        }

        let trimmed = line.trim_start();
        let closer_len = trimmed.chars().take_while(|&ch| ch == fence_char).count();
        closer_len >= opener_len && closer_len > 0 && trimmed[closer_len..].trim().is_empty()
    }

    /// Remove up to `columns` visual columns of leading Markdown indentation.
    /// Tabs advance to four-column tab stops; when the boundary falls inside a
    /// tab, retain the unconsumed part as spaces so the payload column stays
    /// unchanged.
    fn strip_indentation_columns(line: &str, columns: usize) -> String {
        if columns == 0 {
            return line.to_string();
        }

        let mut width = 0usize;
        let mut consumed = 0usize;

        for (byte_index, ch) in line.char_indices() {
            let next_width = match ch {
                ' ' => width + 1,
                '\t' => ((width / 4) + 1) * 4,
                _ => break,
            };
            consumed = byte_index + ch.len_utf8();

            if next_width >= columns {
                let remainder = next_width - columns;
                let mut stripped = String::with_capacity(remainder + line.len() - consumed);
                stripped.extend(std::iter::repeat_n(' ', remainder));
                stripped.push_str(&line[consumed..]);
                return stripped;
            }

            width = next_width;
        }

        line[consumed..].to_string()
    }

    /// Move a line `columns` visual columns to the left, keeping every part of
    /// its indentation on the same column relative to the shift. A shift by a
    /// whole number of tab stops leaves the remaining tabs aligned; any other
    /// shift would move a surviving tab to a different stop, so the remaining
    /// indentation is written as spaces.
    fn shift_left_columns(line: &str, columns: usize) -> String {
        if columns.is_multiple_of(4) {
            return Self::strip_indentation_columns(line, columns);
        }
        let text = line.trim_start_matches([' ', '\t']);
        let width = calculate_indentation_width_default(&line[..line.len() - text.len()]);
        format!("{}{text}", " ".repeat(width.saturating_sub(columns)))
    }

    fn is_list_item(&self, line: &str) -> bool {
        let trimmed = line.trim_start();
        if trimmed.starts_with("- ") || trimmed.starts_with("* ") || trimmed.starts_with("+ ") {
            return true;
        }
        // Ordered list item: one or more leading digits immediately followed by
        // ". " or ") ". Checking the delimiter right after the digit run avoids
        // misclassifying prose like "2 results. More info." (which merely
        // contains ". ") as a list item.
        let after_digits = trimmed.trim_start_matches(|c: char| c.is_ascii_digit());
        after_digits.len() < trimmed.len() && (after_digits.starts_with(". ") || after_digits.starts_with(") "))
    }

    /// Check if a line is a footnote definition according to CommonMark footnote extension spec
    ///
    /// # Specification Compliance
    /// Based on commonmark-hs footnote extension and GitHub's implementation:
    /// - Format: `[^label]: content`
    /// - Labels cannot be empty or whitespace-only
    /// - Labels cannot contain line breaks (unlike regular link references)
    /// - Labels typically contain alphanumerics, hyphens, underscores (though some parsers are more permissive)
    ///
    /// # Examples
    /// Valid:
    /// - `[^1]: Footnote text`
    /// - `[^foo-bar]: Content`
    /// - `[^test_123]: More content`
    ///
    /// Invalid:
    /// - `[^]: No label`
    /// - `[^ ]: Whitespace only`
    /// - `[^]]: Extra bracket`
    fn is_footnote_definition(&self, line: &str) -> bool {
        let trimmed = line.trim_start();
        if !trimmed.starts_with("[^") || trimmed.len() < 5 {
            return false;
        }

        if let Some(close_bracket_pos) = trimmed.find("]:")
            && close_bracket_pos > 2
        {
            let label = &trimmed[2..close_bracket_pos];

            if label.trim().is_empty() {
                return false;
            }

            // Per spec: labels cannot contain line breaks (check for \r since \n can't appear in a single line)
            if label.contains('\r') {
                return false;
            }

            // Validate characters per GitHub's behavior: alphanumeric, hyphens, underscores only
            if label.chars().all(|c| c.is_alphanumeric() || c == '-' || c == '_') {
                return true;
            }
        }

        false
    }

    /// Pre-compute which lines are in block continuation context (lists, footnotes) with a single forward pass
    ///
    /// # Specification-Based Context Tracking
    /// This function implements CommonMark-style block continuation semantics:
    ///
    /// ## List Items
    /// - List items can contain multiple paragraphs and blocks
    /// - Content continues if indented appropriately
    /// - Context ends at structural boundaries (headings, horizontal rules) or column-0 paragraphs
    ///
    /// ## Footnotes
    /// Per commonmark-hs footnote extension and GitHub's implementation:
    /// - Footnote content continues as long as it's indented
    /// - Blank lines within footnotes don't terminate them (if next content is indented)
    /// - Non-indented content terminates the footnote
    /// - Similar to list items but can span more content
    ///
    /// # Performance
    /// O(n) single forward pass, replacing O(n²) backward scanning
    ///
    /// ## Indented code
    /// A line the parser places inside an indented code block is literal text,
    /// so `in_indented_code` stops it from opening a list item or footnote
    /// definition however much it looks like one.
    ///
    /// # Returns
    /// Boolean vector where `true` indicates the line is part of a list/footnote continuation
    fn precompute_block_continuation_context(&self, lines: &[&str], in_indented_code: &[bool]) -> Vec<bool> {
        let mut in_continuation_context = vec![false; lines.len()];
        let mut last_list_item_line: Option<usize> = None;
        let mut last_footnote_line: Option<usize> = None;
        let mut blank_line_count = 0;

        for (i, line) in lines.iter().enumerate() {
            let trimmed = line.trim_start();
            let indent_len = line.len() - trimmed.len();

            let is_code = in_indented_code.get(i).copied().unwrap_or(false);

            // Check if this is a list item
            if !is_code && self.is_list_item(line) {
                last_list_item_line = Some(i);
                last_footnote_line = None; // List item ends any footnote context
                blank_line_count = 0;
                in_continuation_context[i] = true;
                continue;
            }

            // Check if this is a footnote definition
            if !is_code && self.is_footnote_definition(line) {
                last_footnote_line = Some(i);
                last_list_item_line = None; // Footnote ends any list context
                blank_line_count = 0;
                in_continuation_context[i] = true;
                continue;
            }

            // Handle empty lines
            if line.trim().is_empty() {
                // Blank lines within continuations are allowed
                if last_list_item_line.is_some() || last_footnote_line.is_some() {
                    blank_line_count += 1;
                    in_continuation_context[i] = true;

                    // Per spec: multiple consecutive blank lines might terminate context
                    // GitHub allows multiple blank lines within footnotes if next content is indented
                    // We'll check on the next non-blank line
                }
                continue;
            }

            // Non-empty line - check for structural breaks or continuation
            if indent_len == 0 && !trimmed.is_empty() {
                // Content at column 0 (not indented)

                // Headings definitely end all contexts
                if trimmed.starts_with('#') {
                    last_list_item_line = None;
                    last_footnote_line = None;
                    blank_line_count = 0;
                    continue;
                }

                // Horizontal rules end all contexts
                if trimmed.starts_with("---") || trimmed.starts_with("***") {
                    last_list_item_line = None;
                    last_footnote_line = None;
                    blank_line_count = 0;
                    continue;
                }

                // Non-indented paragraph/content terminates contexts
                // But be conservative: allow some distance for lists
                if let Some(list_line) = last_list_item_line
                    && (i - list_line > 5 || blank_line_count > 1)
                {
                    last_list_item_line = None;
                }

                // For footnotes, non-indented content always terminates
                if last_footnote_line.is_some() {
                    last_footnote_line = None;
                }

                blank_line_count = 0;

                // If no active context, this is a regular line
                if last_list_item_line.is_none() && last_footnote_line.is_some() {
                    last_footnote_line = None;
                }
                continue;
            }

            // Indented content - part of continuation if we have active context
            if indent_len > 0 && (last_list_item_line.is_some() || last_footnote_line.is_some()) {
                in_continuation_context[i] = true;
                blank_line_count = 0;
            }
        }

        in_continuation_context
    }

    /// Per-line content column of the most recent list item this line
    /// belongs to (in list continuation), or None.
    ///
    /// Mirrors the iteration in `precompute_block_continuation_context` but
    /// captures the parsed list item's `content_column` from `LineInfo`.
    /// `is_indented_code_block_with_context` consults this so list-internal
    /// indented blocks are recognized iff their indent crosses
    /// `baseline + 4` — the CommonMark threshold for an indented code block
    /// inside a list item. The fix loop reuses the baseline to anchor the
    /// generated fences at the list-item content column.
    ///
    /// Open items are kept as a stack of content columns, innermost last. An
    /// indented line short of the innermost column leaves every item it does
    /// not reach, unless it is a lazy paragraph continuation. A line the parser
    /// opens a fenced block on is never one, and no line after a blank line is.
    fn precompute_list_item_baseline(
        &self,
        ctx: &crate::lint_context::LintContext,
        lines: &[&str],
    ) -> Vec<Option<usize>> {
        let mut opens_fence = vec![false; lines.len()];
        for detail in ctx.code_block_details.iter().filter(|detail| detail.is_fenced) {
            if let Some(line) = Self::code_block_start_line(ctx, detail).filter(|&line| line < lines.len()) {
                opens_fence[line] = true;
            }
        }

        let mut baselines = vec![None; lines.len()];
        let mut open_items: Vec<usize> = Vec::new();
        let mut last_list_item_line: Option<usize> = None;
        let mut blank_line_count = 0usize;
        let mut last_item_quoted = false;

        for (i, line) in lines.iter().enumerate() {
            let trimmed = line.trim_start();
            let indent_len = line.len() - trimmed.len();

            // List item line — read the parsed content column directly. The
            // item closes every open item whose content its marker does not
            // reach.
            if let Some(info) = ctx.line_info(i + 1)
                && let Some(item) = info.list_item.as_ref()
            {
                while open_items.last().is_some_and(|&column| column > item.marker_column) {
                    open_items.pop();
                }
                open_items.push(item.content_column);
                last_list_item_line = Some(i);
                last_item_quoted = info.blockquote.is_some();
                blank_line_count = 0;
                baselines[i] = Some(item.content_column);
                continue;
            }

            // A blank line without a `>` closes a blockquote, and with it any
            // list inside the quote.
            if last_item_quoted && line.trim().is_empty() {
                open_items.clear();
                last_list_item_line = None;
                last_item_quoted = false;
                continue;
            }

            // Blank line within continuation — propagate baseline.
            if line.trim().is_empty() {
                if let Some(&column) = open_items.last() {
                    blank_line_count += 1;
                    baselines[i] = Some(column);
                }
                continue;
            }

            // Non-empty unindented content. Headings/HRs always end the list;
            // otherwise mirror the >5-line / >1-blank heuristic from
            // `precompute_block_continuation_context`.
            if indent_len == 0 {
                if trimmed.starts_with('#') || trimmed.starts_with("---") || trimmed.starts_with("***") {
                    open_items.clear();
                    last_list_item_line = None;
                } else if let Some(list_line) = last_list_item_line
                    && (i - list_line > 5 || blank_line_count > 1)
                {
                    open_items.clear();
                    last_list_item_line = None;
                }
                blank_line_count = 0;
                continue;
            }

            // Content columns grow with nesting, so the items the line reaches
            // are a prefix of the stack.
            if opens_fence[i] || blank_line_count > 0 {
                let indent = calculate_indentation_width_default(line);
                let reached = open_items.iter().take_while(|&&column| column <= indent).count();
                open_items.truncate(reached);
            }

            // Indented continuation — keep the baseline.
            if let Some(&column) = open_items.last() {
                baselines[i] = Some(column);
                blank_line_count = 0;
            }
        }

        baselines
    }

    /// First line at or after `start` that `block_lines` still counts as
    /// indented code, bounded by the byte offset `block_end`, or `None` when
    /// the block holds no such line.
    ///
    /// Under MDG a Gherkin table row is dropped from the block even though
    /// CommonMark counts it as indented code, so a block reported by the
    /// parser can start on a line the fix will leave alone. `check` reports
    /// the first line the fix actually converts, which keeps the two in step.
    fn first_code_block_line(
        ctx: &crate::lint_context::LintContext,
        block_lines: &[Option<usize>],
        start: usize,
        block_end: usize,
    ) -> Option<usize> {
        (start..block_lines.len())
            .take_while(|&idx| ctx.line_offsets.get(idx).is_some_and(|&offset| offset < block_end))
            .find(|&idx| block_lines[idx].is_some())
    }

    /// Every indented code block `fix` converts, as its 0-based line range
    /// and the content column of the container it sits in.
    ///
    /// A block that starts on its list item's marker line (`-     code`, five
    /// or more spaces past the marker) is reported but not converted: fences
    /// are written on lines of their own, and the marker line cannot be split
    /// without changing the item. The converter treats a fence that opens on a
    /// marker line the same way.
    fn convertible_indented_blocks<'c>(
        ctx: &'c crate::lint_context::LintContext<'_>,
    ) -> impl Iterator<Item = (std::ops::Range<usize>, usize)> + 'c {
        let ambiguity_limit = crate::rules::code_fence_utils::fence_ambiguity_limit(ctx);
        ctx.code_block_details
            .iter()
            .filter(move |detail| Self::indented_block_is_reported(ctx, detail, ambiguity_limit))
            .filter_map(|detail| {
                let first = Self::code_block_start_line(ctx, detail)?;
                if !ctx.content[ctx.line_offsets[first]..detail.start].trim().is_empty() {
                    return None;
                }
                let end = ctx.line_offsets.partition_point(|&offset| offset < detail.end);
                Some((first..end.max(first + 1), detail.content_column?))
            })
    }

    /// Per-line membership of the indented code blocks that style detection,
    /// block categorization and the fix all operate on: the index of the block
    /// a line belongs to, or `None`. Two blocks in different containers can
    /// touch with no blank line between them, so a run of member lines is one
    /// block only while the index stays the same.
    ///
    /// The parser decides what an indented code block is and where it ends,
    /// and `convertible_indented_blocks` decides, from its first line,
    /// whether MD046 converts it. Inside a block every line is literal text,
    /// so one that would open a list item, block quote or footnote definition
    /// elsewhere (`- `, `> `, `[^1]: `) is still code. A blank line belongs to
    /// a block only between two of its code lines: CommonMark keeps interior
    /// blank lines inside an indented code block and leaves the blank lines
    /// before and after it outside.
    ///
    /// Under MDG, Gherkin tables are dropped from the result. This is the only
    /// place that decision is made: `check`, `detect_style` and `fix` all read
    /// the array returned here, so they cannot disagree about what MD046
    /// converts.
    fn indented_block_lines(lines: &[&str], ctx: &crate::lint_context::LintContext) -> Vec<Option<usize>> {
        let blocks: Vec<std::ops::Range<usize>> = Self::convertible_indented_blocks(ctx)
            .map(|(range, _)| range.start.min(lines.len())..range.end.min(lines.len()))
            .collect();
        let mut member = vec![None; lines.len()];
        for (id, block) in blocks.iter().enumerate() {
            for i in block.clone() {
                member[i] = (!lines[i].trim().is_empty()).then_some(id);
            }
        }

        // Fencing a run of Gherkin table rows would delete the table from the
        // Gherkin document, so they are withheld from indented-code detection.
        // That happens before blank lines are folded in, so each
        // blank-line-delimited run is judged on its own rows: an Examples table
        // followed by a blank line and a paragraph must keep the table out of
        // the block instead of being outvoted by the paragraph.
        if ctx.flavor == crate::config::MarkdownFlavor::MDG {
            let mut i = 0;
            while i < member.len() {
                if member[i].is_none() {
                    i += 1;
                    continue;
                }
                let start = i;
                while i < member.len() && member[i] == member[start] {
                    i += 1;
                }
                if lines[start..i].iter().all(|line| mdg::is_table_row(line)) {
                    member[start..i].fill(None);
                }
            }
        }

        for (id, block) in blocks.into_iter().enumerate() {
            let mut i = block.start;
            while i < block.end {
                if member[i] != Some(id) {
                    i += 1;
                    continue;
                }
                let mut next = i + 1;
                while next < block.end && lines[next].trim().is_empty() {
                    next += 1;
                }
                if next < block.end && member[next] == Some(id) {
                    member[i + 1..next].fill(Some(id));
                }
                i = next;
            }
        }

        member
    }

    /// Pre-compute which lines sit inside a non-code container whose body may
    /// legitimately be indented by 4+ spaces without being an indented code
    /// block: HTML comments, raw HTML blocks, JSX blocks, MDX comments,
    /// mkdocstrings blocks, footnote definitions, blockquotes, and front-matter.
    ///
    /// This mirrors the skip list used in `check` when emitting indented
    /// code-block warnings, keeping style detection and warning emission in
    /// lockstep.
    fn precompute_comment_or_html_context(ctx: &crate::lint_context::LintContext, line_count: usize) -> Vec<bool> {
        let mut ignored: Vec<bool> = (0..line_count)
            .map(|i| {
                ctx.line_info(i + 1)
                    .is_some_and(|info| Self::in_skipped_container(info, info.byte_offset + info.byte_len))
            })
            .collect();
        let ambiguity_limit = crate::rules::code_fence_utils::fence_ambiguity_limit(ctx);
        for detail in &ctx.code_block_details {
            if Self::block_is_literal(ctx, detail, ambiguity_limit)
                && let Some(first) = Self::code_block_start_line(ctx, detail)
            {
                let last = ctx.line_offsets.partition_point(|&offset| offset < detail.end);
                ignored[first..last.min(line_count)].fill(true);
            }
        }
        if let Some(limit) = ambiguity_limit {
            let first = ctx
                .line_offsets
                .partition_point(|&offset| offset <= limit)
                .saturating_sub(1);
            ignored[first..].fill(true);
        }
        ignored
    }

    /// Build the pre-computed per-line context arrays that indented code
    /// block detection consults. One call per `check`/`fix` invocation.
    ///
    /// The list tracker intentionally differs from `LineInfo.in_list_block`:
    /// it applies a conservative continuation heuristic (a list context
    /// survives up to 5 unindented lines or one blank) tuned to avoid turning
    /// a fenced block into an indented one that would read as list prose. It
    /// consults the parser only to keep lines of an indented code block from
    /// opening a list item or footnote definition. `in_comment_or_html` and
    /// the list item baselines project straight from `LintContext`.
    fn build_indent_context(&self, ctx: &crate::lint_context::LintContext, lines: &[&str]) -> OwnedIndentContext {
        OwnedIndentContext {
            in_list_context: self
                .precompute_block_continuation_context(lines, &Self::parsed_indented_code_lines(ctx, lines.len())),
            in_comment_or_html: Self::precompute_comment_or_html_context(ctx, lines.len()),
            list_item_baseline: self.precompute_list_item_baseline(ctx, lines),
        }
    }

    /// Categorize indented blocks for fix behavior
    ///
    /// Returns two vectors:
    /// - `misplaced_dedent`: for each line of a complete misplaced fenced block, the
    ///   columns to remove from it (dedent only)
    /// - `contains_fences`: Lines that contain fence markers but aren't a complete block (skip fixing)
    ///
    /// A misplaced fenced block is a contiguous indented block that:
    /// 1. Starts with a valid fence opener (``` or ~~~)
    /// 2. Ends with its first matching fence closer
    ///
    /// Every line loses the columns that put the opener past its container's
    /// content column (`block_columns`), so the opener lands on that column and
    /// the code keeps its indentation relative to the opener. A line indented
    /// less than the opener stops at the content column, which keeps it inside
    /// the container. The closer goes to the content column too, since a closer
    /// four or more columns in would not close the fence.
    ///
    /// An unsafe block contains fence markers but isn't complete - wrapping would create invalid markdown.
    fn categorize_indented_blocks(
        &self,
        lines: &[&str],
        block_lines: &[Option<usize>],
        block_columns: &[usize],
    ) -> (Vec<Option<usize>>, Vec<bool>) {
        let mut misplaced_dedent = vec![None; lines.len()];
        let mut contains_fences = vec![false; lines.len()];

        // Find contiguous indented blocks and categorize them
        let mut i = 0;
        while i < lines.len() {
            // Find the start of an indented block
            if block_lines[i].is_none() {
                i += 1;
                continue;
            }

            // Found start of an indented block - collect all its lines
            let block_start = i;
            let mut block_end = i;

            while block_end < lines.len() && block_lines[block_end] == block_lines[block_start] {
                block_end += 1;
            }

            // Now we have an indented block from block_start to block_end (exclusive)
            if block_end > block_start {
                let first_line = lines[block_start].trim_start();

                // Check if first line is a fence opener
                // A backtick fence's info string cannot hold a backtick.
                let is_backtick_fence =
                    first_line.starts_with("```") && !first_line.trim_start_matches('`').contains('`');
                let is_tilde_fence = first_line.starts_with("~~~");

                if is_backtick_fence || is_tilde_fence {
                    let fence_char = if is_backtick_fence { '`' } else { '~' };
                    let opener_len = first_line.chars().take_while(|&c| c == fence_char).count();

                    let column = block_columns[block_start];
                    let excess = |j: usize| calculate_indentation_width_default(lines[j]).saturating_sub(column);
                    let opener_excess = excess(block_start);

                    let is_closer_text = |j: usize| {
                        let trimmed = lines[j].trim_start();
                        let run = trimmed.chars().take_while(|&c| c == fence_char).count();
                        run >= opener_len && trimmed[run..].trim().is_empty()
                    };
                    // The last line becomes the closer, which is moved to the
                    // content column. Any earlier line that is still a closer
                    // once dedented (within three columns of the opener) would
                    // end the fence first and leave the rest outside it.
                    let closes_early = (block_start + 1..block_end - 1)
                        .any(|j| excess(j).saturating_sub(opener_excess) < 4 && is_closer_text(j));

                    if block_end - block_start > 1 && is_closer_text(block_end - 1) && !closes_early {
                        // Complete misplaced fenced block - safe to dedent
                        for (j, dedent) in misplaced_dedent[block_start..block_end - 1].iter_mut().enumerate() {
                            *dedent = Some(opener_excess.min(excess(block_start + j)));
                        }
                        misplaced_dedent[block_end - 1] = Some(excess(block_end - 1));
                    } else {
                        // Unclosed, or closed before the block ends: wrapping
                        // or dedenting would change where the fence ends
                        contains_fences[block_start..block_end].fill(true);
                    }
                } else {
                    // Check if ANY line in the block contains fence markers
                    // If so, wrapping would create invalid markdown
                    let has_fence_markers = (block_start..block_end).any(|j| {
                        let trimmed = lines[j].trim_start();
                        trimmed.starts_with("```") || trimmed.starts_with("~~~")
                    });

                    if has_fence_markers {
                        contains_fences[block_start..block_end].fill(true);
                    }
                }
            }

            i = block_end;
        }

        (misplaced_dedent, contains_fences)
    }

    fn check_unclosed_code_blocks(&self, source: &crate::lint_context::LintContext) -> Vec<LintWarning> {
        if !source
            .code_block_details
            .iter()
            .any(|d| d.is_fenced && !d.closed && d.end == source.content.len())
        {
            return Vec::new();
        }

        // CommonMark also ends lines at a lone CR. Give the fence and its
        // containers the same line boundaries, retaining every byte offset
        // so diagnostics and edits still address the original document.
        let mut text = std::borrow::Cow::Borrowed(source.content);
        for (i, _) in source.content.match_indices('\r') {
            if !source.content[i + 1..].starts_with('\n') {
                text.to_mut().replace_range(i..=i, "\n");
            }
        }
        let normalized;
        let ctx = if let std::borrow::Cow::Owned(ref text) = text {
            normalized = crate::lint_context::LintContext::new(
                text,
                source.flavor,
                source.source_file().map(std::path::Path::to_path_buf),
            );
            &normalized
        } else {
            source
        };
        let mut warnings = Vec::new();
        let lines = ctx.raw_lines();
        let ambiguity_limit = crate::rules::code_fence_utils::fence_ambiguity_limit(ctx);

        // Check if any fenced block has a markdown/md language tag
        let has_markdown_doc_block = ctx.code_block_details.iter().any(|d| {
            if !d.is_fenced || Self::block_is_literal(ctx, d, ambiguity_limit) {
                return false;
            }
            // CommonMark skips Markdown examples in opaque MDX containers.
            // Their native fence metadata does not signify a CommonMark collision.
            if ctx.flavor == crate::config::MarkdownFlavor::MDX
                && d.enclosing
                    .iter()
                    .any(|e| matches!(e, crate::utils::code_block_utils::Enclosure::Opaque { .. }))
            {
                return false;
            }
            let lang = d.info_string.to_lowercase();
            lang.starts_with("markdown") || lang.starts_with("md")
        });

        // Skip unclosed block detection if document contains markdown documentation blocks
        // (they have nested fence examples that pulldown-cmark misparses)
        if has_markdown_doc_block {
            return warnings;
        }

        for detail in &ctx.code_block_details {
            if !detail.is_fenced || Self::block_is_literal(ctx, detail, ambiguity_limit) {
                continue;
            }

            // Only check blocks that extend to EOF
            if detail.closed || detail.end != ctx.content.len() {
                continue;
            }

            // Find the line index for this block's start
            let opening_line_idx = match ctx.line_offsets.binary_search(&detail.start) {
                Ok(idx) => idx,
                Err(idx) => idx.saturating_sub(1),
            };

            let line = lines.get(opening_line_idx).unwrap_or(&"");
            let fence_pos = line.find("```").into_iter().chain(line.find("~~~")).min().unwrap_or(0);
            let fence_char = line[fence_pos..].chars().next().unwrap_or('`');
            let fence_marker: String = line[fence_pos..].chars().take_while(|&ch| ch == fence_char).collect();
            let opening_quote = crate::utils::blockquote::parse_blockquote_prefix(line);
            let quote_level = opening_quote.map_or(0, |quote| quote.nesting_level);
            let owned = self.build_indent_context(ctx, lines);
            let baseline = owned
                .list_item_baseline
                .get(opening_line_idx)
                .copied()
                .flatten()
                .unwrap_or(0);

            // A closer must follow the opener, match its container and marker,
            // and be at least as long. Quote-only blank lines are not closers.
            let has_closing_fence = lines
                .iter()
                .enumerate()
                .rev()
                .find_map(|(idx, candidate)| {
                    let quote = crate::utils::blockquote::parse_blockquote_prefix(candidate);
                    let body = quote.map_or(*candidate, |quote| quote.content);
                    if body.trim().is_empty() {
                        return None;
                    }
                    Some(
                        idx > opening_line_idx
                            && quote.map_or(0, |quote| quote.nesting_level) == quote_level
                            && Self::is_closing_fence(body, fence_char, fence_marker.len(), baseline),
                    )
                })
                .unwrap_or(false);

            if !has_closing_fence {
                // Skip if inside HTML comment
                if ctx
                    .lines
                    .get(opening_line_idx)
                    .is_some_and(|info| info.in_html_comment || info.in_mdx_comment)
                {
                    continue;
                }

                let line_start = ctx.line_offsets[opening_line_idx];
                let (start_line, start_col) = source.offset_to_line_col(line_start);
                let (end_line, end_col) = source.offset_to_line_col(line_start + line.trim_end().len());

                warnings.push(LintWarning {
                    rule_name: Some(self.name().to_string()),
                    line: start_line,
                    column: start_col,
                    end_line,
                    end_column: end_col,
                    message: format!("Code block opened with '{fence_marker}' but never closed"),
                    severity: Severity::Warning,
                    fix: Some(Fix::new(source.content.len()..source.content.len(), {
                        // Replace a list marker with equal-width indentation;
                        // retain quote markers and the opener's indentation.
                        let prefix: String = line[..fence_pos]
                            .chars()
                            .map(|ch| if ch == '>' || ch.is_whitespace() { ch } else { ' ' })
                            .collect();
                        let newline = crate::utils::detect_line_ending(source.content);
                        if source.content.ends_with(['\n', '\r']) {
                            format!("{prefix}{fence_marker}{newline}")
                        } else {
                            format!("{newline}{prefix}{fence_marker}")
                        }
                    })),
                });
            }
        }

        warnings
    }

    /// Resolve the style MD046 should converge on.
    ///
    /// A Gherkin Doc String is only ever a backtick fence, so an indented block
    /// can never be one, and a configuration demanding indented code cannot be
    /// satisfied in this flavor. MDG therefore always converges on fenced:
    /// `consistent` resolves to fenced rather than to whichever style happens
    /// to be more common, and an explicit `indented` is not adopted.
    fn effective_target_style(
        &self,
        ctx: &crate::lint_context::LintContext,
        detect: impl FnOnce() -> CodeBlockStyle,
    ) -> CodeBlockStyle {
        if let Some(style) = Self::required_style(ctx.flavor) {
            self.warn_once_about_overridden_style();
            return style;
        }

        let ambiguity_limit = crate::rules::code_fence_utils::fence_ambiguity_limit(ctx);
        match self.config.style {
            CodeBlockStyle::Consistent => {
                let detected = detect();
                if detected == CodeBlockStyle::Indented
                    && ctx.code_block_details.iter().any(|detail| {
                        detail.is_fenced
                            && !detail.info_string.trim().is_empty()
                            && Self::code_block_is_style_eligible(ctx, detail, ambiguity_limit)
                    })
                {
                    // Indented blocks cannot carry a fence's info string. In
                    // consistent mode, choose the lossless direction even when
                    // indented blocks are more prevalent.
                    CodeBlockStyle::Fenced
                } else {
                    detected
                }
            }
            style => style,
        }
    }

    /// Cached Markdown blocks whose opening content belongs to another language
    /// cannot determine visible code style or be rewritten as Markdown.
    fn block_is_literal(
        ctx: &crate::lint_context::LintContext,
        detail: &crate::utils::code_block_utils::CodeBlockDetail,
        ambiguity_limit: Option<usize>,
    ) -> bool {
        ambiguity_limit.is_some_and(|limit| detail.start >= limit)
            || Self::code_block_start_line(ctx, detail).is_some_and(|line| {
                ctx.lines.get(line).is_some_and(|info| {
                    let marker = info.byte_offset + info.indent;
                    ctx.is_inside_template_code(marker) || ctx.is_inside_mdx_code(marker)
                })
            })
    }

    /// Whether a parsed code block participates in MD046 style selection.
    /// Keep this aligned with the container exclusions in `detect_style` and
    /// `check` so metadata in an ignored block cannot steer unrelated blocks.
    fn code_block_is_style_eligible(
        ctx: &crate::lint_context::LintContext,
        detail: &crate::utils::code_block_utils::CodeBlockDetail,
        ambiguity_limit: Option<usize>,
    ) -> bool {
        if Self::block_is_literal(ctx, detail, ambiguity_limit) {
            return false;
        }
        let Some(line_idx) = Self::code_block_start_line(ctx, detail) else {
            return false;
        };

        !ctx.lines
            .get(line_idx)
            .is_some_and(|info| Self::in_skipped_container(info, detail.start))
    }

    /// Whether text starting at byte `start` on the line `info` describes sits
    /// in a container whose body MD046 leaves alone, because it can hold 4+
    /// space indented text or fence markers that are not code: an HTML or MDX
    /// comment, a raw HTML or JSX block, a mkdocstrings block, a footnote
    /// definition, a blockquote, or front matter.
    ///
    /// The quote flag is read from the line's text, so it is also set for a
    /// `>` that an indented code block holds as its own first character. A
    /// quote only encloses `start` when its marker comes before it.
    fn in_skipped_container(info: &crate::lint_context::LineInfo, start: usize) -> bool {
        info.in_html_comment
            || info.in_mdx_comment
            || info.in_html_block
            || info.in_jsx_block
            || info.in_mkdocstrings
            || info.in_footnote_definition
            || info
                .blockquote
                .as_ref()
                .is_some_and(|quote| info.byte_offset + quote.marker_column < start)
            || info.in_front_matter
    }

    /// Whether `check` reports the parsed indented code block `detail` when
    /// fenced blocks are wanted. Decided at its first line for the whole
    /// block: a skipped container or, under MkDocs, an admonition or content
    /// tab there keeps every line of it as it is.
    fn indented_block_is_reported(
        ctx: &crate::lint_context::LintContext,
        detail: &crate::utils::code_block_utils::CodeBlockDetail,
        ambiguity_limit: Option<usize>,
    ) -> bool {
        if detail.is_fenced || Self::block_is_literal(ctx, detail, ambiguity_limit) {
            return false;
        }
        let is_mkdocs = ctx.flavor == crate::config::MarkdownFlavor::MkDocs;
        Self::code_block_start_line(ctx, detail)
            .and_then(|line_idx| ctx.lines.get(line_idx))
            .is_some_and(|info| {
                !Self::in_skipped_container(info, detail.start)
                    && !(is_mkdocs && (info.in_admonition || info.in_content_tab))
            })
    }

    fn code_block_start_line(
        ctx: &crate::lint_context::LintContext,
        detail: &crate::utils::code_block_utils::CodeBlockDetail,
    ) -> Option<usize> {
        if detail.start >= ctx.content.len() {
            return None;
        }

        Some(match ctx.line_offsets.binary_search(&detail.start) {
            Ok(idx) => idx,
            Err(idx) => idx.saturating_sub(1),
        })
    }

    /// Per-line flag: the parser places the line inside an indented code block.
    fn parsed_indented_code_lines(ctx: &crate::lint_context::LintContext, line_count: usize) -> Vec<bool> {
        let mut in_code = vec![false; line_count];
        for block in Self::parsed_indented_block_lines(ctx) {
            let end = block.end.min(line_count);
            if block.start < end {
                in_code[block.start..end].fill(true);
            }
        }
        in_code
    }

    /// The 0-based line range of every indented code block the parser found.
    fn parsed_indented_block_lines<'c>(
        ctx: &'c crate::lint_context::LintContext<'_>,
    ) -> impl Iterator<Item = std::ops::Range<usize>> + 'c {
        ctx.code_block_details
            .iter()
            .filter(|detail| !detail.is_fenced)
            .filter_map(|detail| {
                let first = Self::code_block_start_line(ctx, detail)?;
                let end = ctx.line_offsets.partition_point(|&offset| offset < detail.end);
                Some(first..end.max(first + 1))
            })
    }

    /// Fences that must remain as separators between otherwise adjacent code
    /// blocks. Converting every block in such a pair to indented form would
    /// merge two semantic blocks into one.
    fn fenced_separator_lines(ctx: &crate::lint_context::LintContext) -> std::collections::HashSet<usize> {
        let mut lines = std::collections::HashSet::new();

        for pair in ctx.code_block_details.windows(2) {
            let [previous, next] = pair else {
                continue;
            };
            if previous.end > next.start || next.start > ctx.content.len() {
                continue;
            }
            if !ctx.content[previous.end..next.start].trim().is_empty() {
                continue;
            }

            for detail in [previous, next] {
                if detail.is_fenced
                    && let Some(line) = Self::code_block_start_line(ctx, detail)
                {
                    lines.insert(line);
                }
            }
        }

        lines
    }

    /// Empty fenced blocks and blocks whose first or last payload line is
    /// blank. Indented code blocks cannot represent either shape: Markdown
    /// treats boundary blanks as ordinary whitespace outside the block, so
    /// these fences must remain.
    fn fenced_boundary_blank_lines(
        ctx: &crate::lint_context::LintContext,
        lines: &[&str],
        ictx: &IndentContext,
    ) -> std::collections::HashSet<usize> {
        let mut boundary_blank_lines = std::collections::HashSet::new();

        for detail in ctx.code_block_details.iter().filter(|detail| detail.is_fenced) {
            let Some(start) = Self::code_block_start_line(ctx, detail) else {
                continue;
            };
            let Some(opener) = lines.get(start) else {
                continue;
            };
            let baseline = ictx.list_item_baseline.get(start).copied().flatten().unwrap_or(0);
            let trimmed = opener.trim_start();
            if !Self::has_valid_fence_indent_at(opener, baseline) {
                continue;
            }
            let fence_char = if trimmed.starts_with("```") {
                '`'
            } else if trimmed.starts_with("~~~") {
                '~'
            } else {
                // A fence on the list-marker line is deliberately left alone
                // by the converter; it needs no boundary-blank preflight.
                continue;
            };
            let opener_len = trimmed.chars().take_while(|&ch| ch == fence_char).count();

            let mut block_end = start + 1;
            let mut closer = None;
            while block_end < lines.len()
                && ctx
                    .line_offsets
                    .get(block_end)
                    .is_some_and(|&offset| offset < detail.end)
            {
                if Self::is_closing_fence(lines[block_end], fence_char, opener_len, baseline) {
                    closer = Some(block_end);
                    break;
                }
                block_end += 1;
            }

            let payload_end = closer.unwrap_or(block_end);
            if start + 1 == payload_end
                || (start + 1 < payload_end
                    && (lines[start + 1].trim().is_empty() || lines[payload_end - 1].trim().is_empty()))
            {
                boundary_blank_lines.insert(start);
            }
        }

        boundary_blank_lines
    }

    /// Tell the user once that MDG did not adopt the style they configured.
    ///
    /// Only `indented` is worth reporting: it is the one setting MDG cannot
    /// satisfy. `consistent` asks for no particular form, and fenced is what
    /// MDG picks for it anyway.
    fn warn_once_about_overridden_style(&self) {
        if !self.style_explicit || self.config.style != CodeBlockStyle::Indented {
            return;
        }

        MDG_STYLE_OVERRIDE.report(
            "MD046",
            "style",
            "indented",
            "fenced",
            "a Gherkin Doc String is only ever a backtick fence",
        );
    }

    fn warn_about_mdx_indented_style(&self) {
        if self.style_explicit && self.config.style == CodeBlockStyle::Indented {
            MDX_STYLE_OVERRIDE.report(
                "MD046",
                "style",
                "indented",
                "fenced",
                "MDX does not support indented code blocks",
            );
        }
    }

    fn detect_style(
        &self,
        ctx: &crate::lint_context::LintContext,
        lines: &[&str],
        ictx: &IndentContext,
    ) -> Option<CodeBlockStyle> {
        if lines.is_empty() {
            return None;
        }

        let block_lines = Self::indented_block_lines(lines, ctx);

        // Count all code block occurrences (prevalence-based approach).
        //
        // Fenced blocks are counted from the parser's block list, never from
        // lines that look like fences: a `~~~` block holding a line of three
        // backticks is one block, and the fence-looking line is its text.
        // Indented blocks come from `indented_block_lines`, which reads the
        // same list.
        //
        // Both counts must ignore blocks that live inside a non-code
        // container (HTML/MDX comments, raw HTML/JSX blocks, mkdocstrings,
        // footnote definitions, blockquotes) so that the detected style stays
        // in lockstep with `in_skipped_container`, which decides the warnings
        // in `check`. Without this, a document that contains a single real
        // code block plus a fake fence or indented paragraph nested in a
        // comment is wrongly classified and the real block gets flagged.
        let mut fenced_count = 0;
        let mut indented_count = 0;
        let mut prev_block = None;

        let mut fence_opens = vec![false; lines.len()];
        for detail in ctx.code_block_details.iter().filter(|detail| detail.is_fenced) {
            if let Some(line) = Self::code_block_start_line(ctx, detail)
                && line < fence_opens.len()
            {
                fence_opens[line] = true;
            }
        }

        for (i, _) in lines.iter().enumerate() {
            let in_container = ictx.in_comment_or_html.get(i).copied().unwrap_or(false);

            // Lines inside MyST colon directives are structural containers, not code blocks.
            if ctx.flavor.supports_myst_directives() && ctx.lines.get(i).is_some_and(|l| l.in_myst_directive) {
                prev_block = None;
                continue;
            }

            if fence_opens[i] {
                if !in_container {
                    fenced_count += 1;
                }
                prev_block = None;
            } else if block_lines[i].is_some() {
                // Count each indented block once
                if prev_block != block_lines[i] {
                    indented_count += 1;
                }
                prev_block = block_lines[i];
            } else {
                prev_block = None;
            }
        }

        if fenced_count == 0 && indented_count == 0 {
            None
        } else if fenced_count > 0 && indented_count == 0 {
            Some(CodeBlockStyle::Fenced)
        } else if fenced_count == 0 && indented_count > 0 {
            Some(CodeBlockStyle::Indented)
        } else if fenced_count >= indented_count {
            Some(CodeBlockStyle::Fenced)
        } else {
            Some(CodeBlockStyle::Indented)
        }
    }
}

impl Rule for MD046CodeBlockStyle {
    fn native_format_policy(&self) -> Option<crate::format_proof::NativeFormatPolicy> {
        (self.config == Default::default()).then_some(crate::format_proof::NativeFormatPolicy::for_rule::<Self>(46))
    }

    fn name(&self) -> &'static str {
        "MD046"
    }

    fn description(&self) -> &'static str {
        "Code blocks should use a consistent style"
    }

    fn check(&self, ctx: &crate::lint_context::LintContext) -> LintResult {
        self.check_and_retain_conversion(ctx, None)
    }

    fn check_with_prepared_fix(
        &self,
        ctx: &crate::lint_context::LintContext,
    ) -> Result<(Vec<LintWarning>, Option<String>), LintError> {
        let mut prepared = None;
        let warnings = self.check_and_retain_conversion(ctx, Some(&mut prepared))?;
        Ok((warnings, prepared))
    }

    fn fix(&self, ctx: &crate::lint_context::LintContext) -> Result<String, LintError> {
        self.fix_native(ctx)
    }

    /// Get the category of this rule for selective processing
    fn category(&self) -> RuleCategory {
        RuleCategory::CodeBlock
    }

    fn fix_capability(&self) -> FixCapability {
        // Tagged fences and conversions that would change CommonMark block
        // structure are intentionally retained rather than fixed lossily.
        FixCapability::ConditionallyFixable
    }

    /// Check if this rule should be skipped
    fn should_skip(&self, ctx: &crate::lint_context::LintContext) -> bool {
        // Everything MD046 checks is a code block the parser found, indented
        // ones included, however they are indented.
        ctx.content.is_empty() || ctx.code_block_details.is_empty()
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    crate::impl_rule_config_sections!(MD046Config);

    fn from_config(config: &crate::config::Config) -> Box<dyn Rule>
    where
        Self: Sized,
    {
        let rule_config = crate::rule_config_serde::load_rule_config::<MD046Config>(config);
        let style_explicit = option_is_explicit(config, "MD046", "style");

        Box::new(Self {
            config: rule_config,
            style_explicit,
        })
    }
}

impl MD046CodeBlockStyle {
    /// Checking warnings already computes a native conversion for every
    /// actionable code-block style. Retain that exact result on request.
    fn check_and_retain_conversion(
        &self,
        ctx: &crate::lint_context::LintContext,
        prepared: Option<&mut Option<String>>,
    ) -> LintResult {
        // Early return for empty content
        if ctx.content.is_empty() {
            return Ok(Vec::new());
        }

        // Quick check for code blocks before processing
        if !ctx.content.contains("```")
            && !ctx.content.contains("~~~")
            && !ctx.content.contains("    ")
            && !ctx.content.contains('\t')
        {
            return Ok(Vec::new());
        }

        let is_mdx = ctx.flavor == crate::config::MarkdownFlavor::MDX;
        if is_mdx {
            self.warn_about_mdx_indented_style();
        }

        // First, always check for unclosed code blocks
        let mut unclosed_warnings = self.check_unclosed_code_blocks(ctx);

        // If we found unclosed blocks, return those warnings first
        if !unclosed_warnings.is_empty() {
            let fixed = self.fix(ctx)?;
            for warning in &mut unclosed_warnings {
                warning.fix = if fixed == ctx.content {
                    None
                } else if let Some(suffix) = fixed.strip_prefix(ctx.content) {
                    Some(Fix::new(ctx.content.len()..ctx.content.len(), suffix.to_string()))
                } else {
                    Some(Fix::new(0..ctx.content.len(), fixed.clone()))
                };
            }
            if let Some(prepared) = prepared {
                *prepared = Some(fixed);
            }
            return Ok(unclosed_warnings);
        }

        // MDX only recognizes fenced code blocks.
        if is_mdx {
            return Ok(Vec::new());
        }

        // Check for code block style consistency
        let lines = ctx.raw_lines();
        let mut warnings = Vec::new();

        // Determine the target style
        let target_style = self.effective_target_style(ctx, || {
            let owned = self.build_indent_context(ctx, lines);
            let detected = self.detect_style(ctx, lines, &owned.borrow());
            detected.unwrap_or(CodeBlockStyle::Fenced)
        });

        // Under MDG, `indented_block_lines` is the single source of truth for
        // which indented lines are code and which are Gherkin Data/Examples
        // table rows. Reading the array `fix` converts from — rather than
        // re-deciding it here — is what keeps the two paths in agreement.
        let mdg_block_lines = (ctx.flavor == crate::config::MarkdownFlavor::MDG
            && ctx.code_block_details.iter().any(|detail| !detail.is_fenced))
        .then(|| Self::indented_block_lines(lines, ctx));

        // Iterate code_block_details directly (O(k) where k is number of blocks)
        let ambiguity_limit = crate::rules::code_fence_utils::fence_ambiguity_limit(ctx);
        let mut reported_indented_lines: std::collections::HashSet<usize> = std::collections::HashSet::new();

        for detail in &ctx.code_block_details {
            if detail.start >= ctx.content.len()
                || detail.end > ctx.content.len()
                || Self::block_is_literal(ctx, detail, ambiguity_limit)
            {
                continue;
            }

            let start_line_idx = match ctx.line_offsets.binary_search(&detail.start) {
                Ok(idx) => idx,
                Err(idx) => idx.saturating_sub(1),
            };

            if detail.is_fenced {
                if target_style == CodeBlockStyle::Indented {
                    let line = lines.get(start_line_idx).unwrap_or(&"");

                    if ctx.lines.get(start_line_idx).is_some_and(|info| {
                        info.in_html_comment
                            || info.in_mdx_comment
                            || info.in_footnote_definition
                            || info.in_front_matter
                    }) {
                        continue;
                    }

                    let (start_line, start_col, end_line, end_col) = calculate_line_range(start_line_idx + 1, line);
                    warnings.push(LintWarning {
                        rule_name: Some(self.name().to_string()),
                        line: start_line,
                        column: start_col,
                        end_line,
                        end_column: end_col,
                        message: "Use indented code blocks".to_string(),
                        severity: Severity::Warning,
                        fix: None,
                    });
                }
            } else {
                // Indented code block
                if target_style == CodeBlockStyle::Fenced {
                    if !Self::indented_block_is_reported(ctx, detail, ambiguity_limit) {
                        continue;
                    }

                    // Under MDG the block may open on Gherkin table rows that
                    // are not code; the line to report is the first one the fix
                    // will fence, and a block of nothing but rows is no code
                    // block at all.
                    let start_line_idx = match &mdg_block_lines {
                        Some(block_lines) => {
                            match Self::first_code_block_line(ctx, block_lines, start_line_idx, detail.end) {
                                Some(idx) => idx,
                                None => continue,
                            }
                        }
                        None => start_line_idx,
                    };

                    if reported_indented_lines.contains(&start_line_idx) {
                        continue;
                    }

                    let line = lines.get(start_line_idx).unwrap_or(&"");

                    reported_indented_lines.insert(start_line_idx);

                    let (start_line, start_col, end_line, end_col) = calculate_line_range(start_line_idx + 1, line);
                    warnings.push(LintWarning {
                        rule_name: Some(self.name().to_string()),
                        line: start_line,
                        column: start_col,
                        end_line,
                        end_column: end_col,
                        message: "Use fenced code blocks".to_string(),
                        severity: Severity::Warning,
                        fix: None,
                    });
                }
            }
        }

        // Each warning carries the edit `fix` makes to its block; a block
        // `fix` leaves as it is gets none.
        if !warnings.is_empty() {
            let conversion = self.convert_closed_blocks(ctx)?;
            for warning in &mut warnings {
                let line_idx = warning.line - 1;
                warning.fix = conversion
                    .edits
                    .iter()
                    .find(|edit| edit.lines.contains(&line_idx))
                    .map(|edit| edit.fix.clone());
            }
            if let Some(prepared) = prepared {
                *prepared = Some(conversion.content);
            }
        }

        // Sort warnings by line number for consistent output
        warnings.sort_by_key(|w| (w.line, w.column));

        Ok(warnings)
    }

    fn fix_native(&self, ctx: &crate::lint_context::LintContext) -> Result<String, LintError> {
        let content = ctx.content;
        if content.is_empty() {
            return Ok(String::new());
        }

        let unclosed = crate::utils::fix_utils::filter_warnings_by_inline_config(
            self.check_unclosed_code_blocks(ctx),
            ctx.inline_config(),
            self.name(),
        );
        if !unclosed.is_empty() {
            let repaired =
                crate::utils::fix_utils::apply_warning_fixes(content, &unclosed).map_err(LintError::FixFailed)?;
            let repaired_ctx = crate::lint_context::LintContext::new(
                &repaired,
                ctx.flavor,
                ctx.source_file().map(std::path::Path::to_path_buf),
            );
            // Resolve the style on the repaired block, so a single diagnostic
            // fix and document formatting converge on the same final output.
            return Ok(self.convert_closed_blocks(&repaired_ctx)?.content);
        }

        Ok(self.convert_closed_blocks(ctx)?.content)
    }
}

impl MD046CodeBlockStyle {
    /// Convert every code block to the target style. The caller repairs
    /// missing closers first. Besides the converted document, this returns the
    /// edit made to each block, which is the fix its style warning carries.
    fn convert_closed_blocks(&self, ctx: &crate::lint_context::LintContext) -> Result<Conversion, LintError> {
        let content = ctx.content;
        if ctx.flavor == crate::config::MarkdownFlavor::MDX {
            self.warn_about_mdx_indented_style();
            return Ok(Conversion {
                content: content.to_owned(),
                edits: Vec::new(),
            });
        }
        let ambiguity_limit = crate::rules::code_fence_utils::fence_ambiguity_limit(ctx);
        let lines = ctx.raw_lines();

        let owned = self.build_indent_context(ctx, lines);
        let ictx = owned.borrow();

        let target_style = self.effective_target_style(ctx, || {
            self.detect_style(ctx, lines, &ictx).unwrap_or(CodeBlockStyle::Fenced)
        });

        let block_lines = Self::indented_block_lines(lines, ctx);
        let mut block_columns = vec![0; lines.len()];
        for (range, column) in Self::convertible_indented_blocks(ctx) {
            let end = range.end.min(lines.len());
            if range.start < end {
                block_columns[range.start..end].fill(column);
            }
        }
        let fenced_separator_lines = if target_style == CodeBlockStyle::Indented {
            Self::fenced_separator_lines(ctx)
        } else {
            std::collections::HashSet::new()
        };
        let fenced_boundary_blank_lines = if target_style == CodeBlockStyle::Indented {
            Self::fenced_boundary_blank_lines(ctx, lines, &ictx)
        } else {
            std::collections::HashSet::new()
        };
        // Trust the parser for opener identity. In particular, a fence may
        // open on a list-marker line (`- ```); its later closer must never be
        // mistaken for a fresh opener merely because it starts with backticks.
        let fenced_start_lines: std::collections::HashSet<usize> = ctx
            .code_block_details
            .iter()
            .filter(|detail| detail.is_fenced && !Self::block_is_literal(ctx, detail, ambiguity_limit))
            .filter_map(|detail| Self::code_block_start_line(ctx, detail))
            .collect();
        let has_unsupported_fence_opener = ctx
            .code_block_details
            .iter()
            .filter(|detail| detail.is_fenced && Self::code_block_is_style_eligible(ctx, detail, ambiguity_limit))
            .filter_map(|detail| Self::code_block_start_line(ctx, detail))
            .any(|line_index| {
                let Some(line) = lines.get(line_index) else {
                    return true;
                };
                let baseline = ictx.list_item_baseline.get(line_index).copied().flatten().unwrap_or(0);
                !self.is_fenced_code_block_start_at(line, baseline)
            });

        // Categorize indented blocks:
        // - misplaced_dedent: complete fenced blocks that were over-indented (safe to dedent)
        // - unsafe_fence_lines: contain fence markers but aren't complete (skip fixing to avoid broken output)
        let (misplaced_dedent, unsafe_fence_lines) =
            self.categorize_indented_blocks(lines, &block_lines, &block_columns);

        let mut result = String::with_capacity(content.len());
        let mut in_fenced_block = false;
        // Tracks the opening fence: (fence_char, opener_length).
        // Per CommonMark spec, the closing fence must use the same character and have
        // at least as many characters as the opener, with no info string.
        let mut fenced_fence_opener: Option<(char, usize)> = None;
        let mut in_indented_block = false;
        // Indent string emitted on the opening fence of the current
        // indented→fenced conversion (e.g. "  " for an indented block inside
        // a `- ` list item, "" at top level). Reused on close so the closing
        // fence sits at the same column as the opener.
        let mut current_block_fence_indent = String::new();

        // Track whether the current fenced block must be preserved. Inline
        // config can disable the rule, and indented code blocks have no
        // representation for a fence's info string.
        let mut current_block_must_stay_fenced = false;
        let mut current_fence_indent = 0usize;
        let mut current_fence_baseline = 0usize;
        let mut current_block_indented_prefix = String::from("    ");
        let mut converted_fenced_to_indented = false;
        let mut retained_structurally_unsafe_fence =
            target_style == CodeBlockStyle::Indented && has_unsupported_fence_opener;

        // Where each line's output starts, and the block (by its first line)
        // each line belongs to, so the output can be split into per-block edits.
        let mut output_starts = Vec::with_capacity(lines.len() + 1);
        let mut line_blocks: Vec<Option<usize>> = vec![None; lines.len()];
        let mut current_block: Option<usize> = None;

        for (i, line) in lines.iter().enumerate() {
            output_starts.push(result.len());
            let line_num = i + 1;
            let trimmed = line.trim_start();
            let list_baseline = ictx.list_item_baseline.get(i).copied().flatten();
            let fence_baseline = list_baseline.unwrap_or(0);

            // Handle fenced code blocks
            // Per CommonMark: fence must have 0-3 spaces of indentation
            if !in_fenced_block
                && fenced_start_lines.contains(&i)
                && Self::has_valid_fence_indent_at(line, fence_baseline)
                && (trimmed.starts_with("```") || trimmed.starts_with("~~~"))
            {
                // Check if inline config disables this rule for the opening fence
                let block_disabled = ctx.inline_config().is_rule_disabled(self.name(), line_num);
                in_fenced_block = true;
                current_block = Some(i);
                line_blocks[i] = current_block;
                let fence_char = if trimmed.starts_with("```") { '`' } else { '~' };
                let opener_len = trimmed.chars().take_while(|&c| c == fence_char).count();
                fenced_fence_opener = Some((fence_char, opener_len));
                current_fence_indent = calculate_indentation_width_default(line);
                current_fence_baseline = fence_baseline;
                current_block_indented_prefix = " ".repeat(fence_baseline + 4);
                let follows_list_item = i
                    .checked_sub(1)
                    .and_then(|previous| ictx.list_item_baseline.get(previous))
                    .copied()
                    .flatten()
                    .is_some();
                let would_become_list_prose = target_style == CodeBlockStyle::Indented
                    && list_baseline.is_none()
                    && (ictx.in_list_context.get(i).copied().unwrap_or(false) || follows_list_item);
                let would_interrupt_paragraph = target_style == CodeBlockStyle::Indented
                    && i > 0
                    && !lines[i - 1].trim().is_empty()
                    && ctx
                        .lines
                        .get(i - 1)
                        .is_some_and(crate::lint_context::LineInfo::is_paragraph_context)
                    && crate::lint_context::is_paragraph_text_line(lines[i - 1]);
                let would_merge_code_blocks = fenced_separator_lines.contains(&i);
                let would_lose_boundary_blanks = fenced_boundary_blank_lines.contains(&i);
                current_block_must_stay_fenced = block_disabled
                    || !trimmed[opener_len..].trim().is_empty()
                    || would_become_list_prose
                    || would_interrupt_paragraph
                    || would_merge_code_blocks
                    || would_lose_boundary_blanks;
                retained_structurally_unsafe_fence |= would_become_list_prose
                    || would_interrupt_paragraph
                    || would_merge_code_blocks
                    || would_lose_boundary_blanks;

                if current_block_must_stay_fenced {
                    // Inline config disables this rule, or converting would
                    // discard the fence's info string — preserve original.
                    result.push_str(line);
                    result.push('\n');
                } else if target_style == CodeBlockStyle::Indented {
                    // Skip the opening fence
                    in_indented_block = true;
                    converted_fenced_to_indented = true;
                } else {
                    // Keep the fenced block
                    result.push_str(line);
                    result.push('\n');
                }
            } else if in_fenced_block && fenced_fence_opener.is_some() {
                line_blocks[i] = current_block;
                let (fence_char, opener_len) = fenced_fence_opener.unwrap();
                // Per CommonMark: closing fence uses the same character, has at least as
                // many characters as the opener, and has no info string (only optional trailing spaces).
                let is_closer = Self::is_closing_fence(line, fence_char, opener_len, current_fence_baseline);
                if is_closer {
                    in_fenced_block = false;
                    fenced_fence_opener = None;
                    in_indented_block = false;

                    if current_block_must_stay_fenced {
                        result.push_str(line);
                        result.push('\n');
                    } else if target_style == CodeBlockStyle::Indented {
                        // Skip the closing fence
                    } else {
                        // Keep the fenced block
                        result.push_str(line);
                        result.push('\n');
                    }
                    current_block_must_stay_fenced = false;
                    current_fence_indent = 0;
                    current_fence_baseline = 0;
                    current_block_indented_prefix.clear();
                } else if current_block_must_stay_fenced {
                    // Preserve every line of a block whose opener was kept.
                    result.push_str(line);
                    result.push('\n');
                } else if target_style == CodeBlockStyle::Indented {
                    // Convert content inside fenced block to indented.
                    // IMPORTANT: Preserve the original line content (including internal indentation);
                    // don't use trimmed, as that would strip internal code indentation.
                    // Leave blank lines empty so we don't emit "    " (trailing
                    // whitespace), which MD009 would flag and which would break
                    // idempotency on a second fix pass.
                    if !line.is_empty() {
                        // CommonMark removes up to the opening fence's indent
                        // from each body line. Remove the same source prefix
                        // before adding the indented-code prefix so parsed code
                        // content remains byte-for-byte equivalent.
                        let body = Self::strip_indentation_columns(line, current_fence_indent);
                        result.push_str(&current_block_indented_prefix);
                        result.push_str(&body);
                    }
                    result.push('\n');
                } else {
                    // Keep fenced block content as is
                    result.push_str(line);
                    result.push('\n');
                }
            } else if block_lines[i].is_some() {
                // This is an indented code block

                // Respect inline disable comments
                if ctx.inline_config().is_rule_disabled(self.name(), line_num) {
                    result.push_str(line);
                    result.push('\n');
                    continue;
                }

                // Check if we need to start a new fenced block
                let prev_line_is_indented = i > 0 && block_lines[i - 1] == block_lines[i];
                if !prev_line_is_indented {
                    current_block = Some(i);
                }
                line_blocks[i] = current_block;

                if target_style == CodeBlockStyle::Fenced {
                    // Anchor the fences at the content column of the block's
                    // container (column 2 for code in a `- ` item, 0 at the
                    // margin), so the fenced block stays where the indented
                    // one was.
                    let baseline = block_columns[i];
                    // Per CommonMark, the indented-code prefix is exactly 4
                    // spaces past the surrounding container's content
                    // column. Strip those 4 spaces (not all leading
                    // whitespace) so any internal indentation past that
                    // point is preserved verbatim in the fenced body. A
                    // whitespace-only line keeps the whitespace past that
                    // prefix, which is part of the code; one that ends
                    // within the prefix carries no code and is emitted empty.
                    let is_blank = line.trim().is_empty();
                    let width = calculate_indentation_width_default(line);
                    let body = if is_blank && width <= baseline + 4 {
                        String::new()
                    } else {
                        Self::strip_indentation_columns(line, 4)
                    };

                    // Check if this line is part of a misplaced fenced block
                    // (pre-computed block-level analysis, not per-line)
                    if let Some(dedent) = misplaced_dedent[i] {
                        // A complete fence indented into code: move it back to
                        // its container's content column. A whitespace-only
                        // line keeps only what lies past that column.
                        if !is_blank || width.saturating_sub(dedent) > baseline {
                            result.push_str(&Self::shift_left_columns(line, dedent));
                        }
                        result.push('\n');
                    } else if unsafe_fence_lines[i] {
                        // This block contains fence markers but isn't a complete fenced block
                        // Wrapping would create invalid nested fences - keep as-is (don't fix)
                        result.push_str(line);
                        result.push('\n');
                    } else if !prev_line_is_indented && !in_indented_block {
                        // Start of a new indented block that should be fenced
                        current_block_fence_indent = " ".repeat(baseline);
                        result.push_str(&current_block_fence_indent);
                        result.push_str(Self::FENCE);
                        result.push('\n');
                        result.push_str(&body);
                        result.push('\n');
                        in_indented_block = true;
                    } else {
                        // Inside an indented block
                        result.push_str(&body);
                        result.push('\n');
                    }

                    // Check if this is the end of the indented block
                    let next_line_is_indented = block_lines.get(i + 1) == Some(&block_lines[i]);
                    // Don't close if this is an unsafe block (kept as-is)
                    if !next_line_is_indented
                        && in_indented_block
                        && misplaced_dedent[i].is_none()
                        && !unsafe_fence_lines[i]
                    {
                        result.push_str(&current_block_fence_indent);
                        result.push_str(Self::FENCE);
                        result.push('\n');
                        in_indented_block = false;
                        current_block_fence_indent.clear();
                    }
                } else {
                    // Keep indented block as is
                    result.push_str(line);
                    result.push('\n');
                }
            } else {
                // Regular line
                if in_indented_block && target_style == CodeBlockStyle::Fenced {
                    result.push_str(&current_block_fence_indent);
                    result.push_str(Self::FENCE);
                    result.push('\n');
                    in_indented_block = false;
                    current_block_fence_indent.clear();
                    // The closing fence ends the block above, not this line.
                    output_starts[i] = result.len();
                }
                current_block = None;

                result.push_str(line);
                result.push('\n');
            }
        }

        // Close any remaining blocks
        if in_indented_block && target_style == CodeBlockStyle::Fenced {
            result.push_str(&current_block_fence_indent);
            result.push_str(Self::FENCE);
            result.push('\n');
        }
        output_starts.push(result.len());

        // Remove trailing newline if original didn't have one
        if !content.ends_with('\n') && result.ends_with('\n') {
            result.pop();
        }

        if retained_structurally_unsafe_fence && self.config.style == CodeBlockStyle::Consistent {
            return Self::new(CodeBlockStyle::Fenced).convert_closed_blocks(ctx);
        }

        if converted_fenced_to_indented {
            let reparsed_block_count = if (ctx.flavor == crate::config::MarkdownFlavor::Obsidian
                && content.contains("%%"))
                || !ctx.colon_fence_details().is_empty()
            {
                // Compare visible blocks on both sides. A hidden fence can
                // change which blocks the plain Markdown parser recognizes,
                // and that parser reads blocks in a colon fence's body.
                crate::lint_context::LintContext::new(&result, ctx.flavor, None)
                    .code_block_details
                    .len()
            } else {
                crate::utils::CodeBlockUtils::detect_code_blocks_and_spans(&result)
                    .code_block_details
                    .len()
            };
            if reparsed_block_count != ctx.code_block_details.len() {
                // A fenced block can interrupt structures that an indented
                // block cannot. In consistent mode, fenced is the only
                // lossless way to converge; an explicit indented preference
                // is instead left unchanged.
                if self.config.style == CodeBlockStyle::Consistent {
                    return Self::new(CodeBlockStyle::Fenced).convert_closed_blocks(ctx);
                }

                return Ok(Conversion::unchanged(content));
            }
        }

        if result == content || (content.contains('\r') && result == content.replace("\r\n", "\n")) {
            return Ok(Conversion::unchanged(content));
        }

        let mut edits = Self::block_edits(ctx, &result, &output_starts, &line_blocks);
        // Prefix changes inside a multiline value would alter that value. Keep
        // its entire original block atomic, while retaining independent edits.
        let unsafe_blocks: Vec<_> = ctx
            .code_block_details
            .iter()
            .filter(|detail| {
                !Self::block_is_literal(ctx, detail, ambiguity_limit)
                    && Self::code_block_start_line(ctx, detail).is_some_and(|first| {
                        let last = ctx.line_offsets.partition_point(|&offset| offset < detail.end);
                        (first..last).any(|line| {
                            !lines[line].is_empty()
                                && ctx.lines.get(line).is_some_and(|info| {
                                    ctx.is_inside_template_code(info.byte_offset)
                                        || ctx.is_inside_mdx_code(info.byte_offset)
                                })
                        })
                    })
            })
            .map(|detail| detail.start..detail.end)
            .collect();
        let original_edit_count = edits.len();
        edits.retain(|edit| {
            !unsafe_blocks
                .iter()
                .any(|block| edit.fix.range.start < block.end && block.start < edit.fix.range.end)
        });
        if edits.len() != original_edit_count {
            let mut preserved = content.to_string();
            for edit in edits.iter().rev() {
                preserved.replace_range(edit.fix.range.clone(), &edit.fix.replacement);
            }
            return Ok(Conversion {
                content: preserved,
                edits,
            });
        }

        let content = crate::utils::line_ending::LineEndingPolicy::new(content).apply_owned(result);

        Ok(Conversion { content, edits })
    }

    /// Split the converted output into one edit per block it changed.
    /// `output_starts[i]` is where line `i`'s output begins (with one final
    /// entry for the end), and `line_blocks[i]` the block line `i` belongs to.
    fn block_edits(
        ctx: &crate::lint_context::LintContext,
        result: &str,
        output_starts: &[usize],
        line_blocks: &[Option<usize>],
    ) -> Vec<BlockEdit> {
        let content = ctx.content;
        let line_count = line_blocks.len();
        let line_start = |i: usize| {
            if i < line_count {
                ctx.line_offsets[i]
            } else {
                content.len()
            }
        };

        let mut edits = Vec::new();

        let endings = crate::utils::line_ending::LineEndingPolicy::new(content);
        let mut i = 0;
        while i < line_count {
            let Some(block) = line_blocks[i] else {
                i += 1;
                continue;
            };
            let first = i;
            while i < line_count && line_blocks[i] == Some(block) {
                i += 1;
            }
            let last = i - 1;

            let original = &content[line_start(first)..line_start(i)];
            // The final entry can pass the end of a result whose last newline
            // was dropped to match the source.
            let replacement = &result[output_starts[first]..output_starts[i].min(result.len())];
            if original.replace("\r\n", "\n") == replacement {
                continue;
            }

            let replacement = endings.apply_to(replacement);

            edits.push(BlockEdit {
                lines: first..=last,
                fix: Fix::new(line_start(first)..line_start(i), replacement),
            });
        }
        edits
    }
}

/// A document converted to one code block style.
struct Conversion {
    content: String,
    /// The edit made to each changed block, in document order.
    edits: Vec<BlockEdit>,
}

impl Conversion {
    fn unchanged(content: &str) -> Self {
        Self {
            content: content.to_string(),
            edits: Vec::new(),
        }
    }
}

/// The edit converting one code block, spanning its 0-based source lines.
struct BlockEdit {
    lines: std::ops::RangeInclusive<usize>,
    fix: Fix,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lint_context::LintContext;

    #[test]
    fn prepared_conversion_preserves_native_findings_and_full_fixes() {
        let sources = [
            "plain prose\n",
            "    one\n    two\n",
            "```\none\n```\n",
            "```rust\none\n```\n",
            "~~~\none\n~~~\n\n    two\n",
            "```rust\nunclosed\n",
            "- item\n\n      code\n\n  ```\n  nested\n  ```\n",
            "> ```\n> literal\n> ```\n\n    outside\n",
            "---\nvalue: |\n    literal\n---\n\n    code\n",
            "<!-- rumdl-disable MD046 -->\n    first\n<!-- rumdl-enable MD046 -->\n\n    second\n",
            "<!-- rumdl-disable MD046 -->\n```\nunclosed\n",
            "<!-- rumdl-configure-file {\"MD046\": {\"style\": \"indented\"}} -->\n```\nx\n```\n",
            "<!--\n```\nliteral\n-->\n\n    outside\n",
            "    café\n\t🙂\n",
        ];
        let mut prepared_closed = 0;
        let mut prepared_unclosed = 0;
        for flavor in crate::format_proof::ALL_FLAVORS {
            for style in [
                CodeBlockStyle::Consistent,
                CodeBlockStyle::Fenced,
                CodeBlockStyle::Indented,
            ] {
                let rule = MD046CodeBlockStyle::new(style);
                for source in sources {
                    for ending in ["\n", "\r\n", "\r\n\n"] {
                        let source = source.replace('\n', ending);
                        let ctx = LintContext::new(&source, flavor, Some("document.md".into()));
                        let warnings = rule.check(&ctx).unwrap();
                        let (actual_warnings, prepared) = rule.check_with_prepared_fix(&ctx).unwrap();
                        assert_eq!(actual_warnings, warnings, "{flavor:?}/{style:?}/{source:?}");
                        if let Some(prepared) = prepared {
                            assert_eq!(prepared, rule.fix(&ctx).unwrap(), "{flavor:?}/{style:?}/{source:?}");
                            if rule.check_unclosed_code_blocks(&ctx).is_empty() {
                                prepared_closed += 1;
                            } else {
                                prepared_unclosed += 1;
                            }
                        }
                    }
                }
            }
        }
        assert!(prepared_closed > 0);
        assert!(prepared_unclosed > 0);
    }

    /// Test helper: `detect_style` over `content` parsed as Standard, or as
    /// MkDocs when `is_mkdocs` is set, with the context `check` builds.
    fn detect_style_from_content(rule: &MD046CodeBlockStyle, content: &str, is_mkdocs: bool) -> Option<CodeBlockStyle> {
        let flavor = if is_mkdocs {
            crate::config::MarkdownFlavor::MkDocs
        } else {
            crate::config::MarkdownFlavor::Standard
        };
        let ctx = LintContext::new(content, flavor, None);
        let lines = ctx.raw_lines();
        rule.detect_style(&ctx, lines, &rule.build_indent_context(&ctx, lines).borrow())
    }

    #[test]
    fn test_unclosed_fence_diagnostic_matches_document_fix() {
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Fenced);
        for (content, expected) in [
            ("```", "```\n```"),
            ("```\ncode\n", "```\ncode\n```\n"),
            ("````\ncode\n```\n", "````\ncode\n```\n````\n"),
            ("> ```rust\n> code\n", "> ```rust\n> code\n> ```\n"),
            ("> > ~~~~\n> > code", "> > ~~~~\n> > code\n> > ~~~~"),
            ("- ```\n  code\n", "- ```\n  code\n  ```\n"),
            ("  ```\n  code\n", "  ```\n  code\n  ```\n"),
        ] {
            for newline in ["\n", "\r\n"] {
                let content = content.replace('\n', newline);
                let expected = if content.contains('\n') {
                    expected.replace('\n', newline)
                } else {
                    expected.to_string()
                };
                let ctx = LintContext::new(&content, crate::config::MarkdownFlavor::Standard, None);
                let warnings = rule.check(&ctx).unwrap();
                assert_eq!(warnings.len(), 1, "{content:?}: {warnings:?}");
                let edited = crate::utils::fix_utils::apply_warning_fixes(&content, &warnings).unwrap();
                assert_eq!(edited, expected, "{content:?}");
                assert_eq!(rule.fix(&ctx).unwrap(), expected, "{content:?}");
                let fixed_ctx = LintContext::new(&expected, crate::config::MarkdownFlavor::Standard, None);
                assert!(rule.check(&fixed_ctx).unwrap().is_empty(), "{expected:?}");
                assert_eq!(rule.fix(&fixed_ctx).unwrap(), expected);
            }
        }
    }

    #[test]
    fn a_lone_cr_separates_a_fence_from_the_preceding_text() {
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Fenced);
        for (content, suffix) in [
            ("- a\r~~~\n~~~", ""),
            ("- a\r~~~\r~~~", ""),
            ("- > ~~~\n  > ~~~", ""),
            ("> x\r- > ~~~\n  > ~~~", ""),
            ("text\r-   ~~~\n    ~~~", ""),
            ("g>\r~~~", "\n~~~"),
            ("é>\r```rust\rbody", "\n```"),
            ("text\r> ~~~~\r> code", "\n> ~~~~"),
            ("text\r~~~\rbody\r~~~", ""),
            ("text\r~~~\rbody\r~~~\n", ""),
            ("text\r~~~\rbody\r\n~~~\r\n", ""),
        ] {
            let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
            let warnings = rule.check(&ctx).unwrap();
            let expected = format!("{content}{suffix}");
            assert_eq!(warnings.len(), usize::from(!suffix.is_empty()), "{content:?}");
            if let Some(warning) = warnings.first() {
                let start = content.find('\r').unwrap() + 1;
                let end = start + content[start..].find('\r').unwrap_or(content.len() - start);
                assert_eq!(
                    (warning.line, warning.column),
                    (1, content[..start].chars().count() + 1)
                );
                assert_eq!(
                    (warning.end_line, warning.end_column),
                    (1, content[..end].chars().count() + 1)
                );
            }
            assert_eq!(rule.fix(&ctx).unwrap(), expected, "{content:?}");
            assert_eq!(
                crate::utils::fix_utils::apply_warning_fixes(content, &warnings).unwrap(),
                expected
            );
            let repaired = LintContext::new(&expected, crate::config::MarkdownFlavor::Standard, None);
            assert!(rule.check(&repaired).unwrap().is_empty(), "{expected:?}");
            assert_eq!(rule.fix(&repaired).unwrap(), expected);
        }
    }

    #[test]
    fn a_final_carriage_return_already_ends_the_code_line() {
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Fenced);
        for (content, expected) in [
            ("~~~\r\nbody\r", "~~~\r\nbody\r~~~\r\n"),
            ("~~~\rbody\r", "~~~\rbody\r~~~\n"),
        ] {
            let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
            let warnings = rule.check(&ctx).unwrap();
            assert_eq!(warnings.len(), 1);
            assert_eq!(rule.fix(&ctx).unwrap(), expected);
            assert_eq!(
                crate::utils::fix_utils::apply_warning_fixes(content, &warnings).unwrap(),
                expected
            );
            let repaired = LintContext::new(expected, crate::config::MarkdownFlavor::Standard, None);
            assert!(rule.check(&repaired).unwrap().is_empty());
        }
    }

    #[test]
    fn test_closed_quote_fence_at_eof_is_unchanged() {
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Fenced);
        for content in [
            "> - item\n> ```\n> code\n> ```",
            "> > ~~~~\n> > code\n> > ~~~~",
            "```\r\ncode\r\n```\r\n",
            "Text\r\n\n- item\r\n",
        ] {
            let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
            let warnings = rule.check(&ctx).unwrap();
            assert!(warnings.is_empty(), "{content:?}: {warnings:?}");
            assert_eq!(rule.fix(&ctx).unwrap(), content);
        }
    }

    #[test]
    fn test_unclosed_quote_repair_keeps_unsupported_style_warning() {
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Indented);
        let content = "> ```\n> code\n";
        let expected = "> ```\n> code\n> ```\n";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let warnings = rule.check(&ctx).unwrap();
        assert_eq!(warnings.len(), 1);
        assert_eq!(
            crate::utils::fix_utils::apply_warning_fixes(content, &warnings).unwrap(),
            expected
        );
        assert_eq!(rule.fix(&ctx).unwrap(), expected);
        let fixed_ctx = LintContext::new(expected, crate::config::MarkdownFlavor::Standard, None);
        let remaining = rule.check(&fixed_ctx).unwrap();
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].message, "Use indented code blocks");
        assert!(
            remaining[0].fix.is_none(),
            "Container conversion is intentionally unsupported"
        );
        assert_eq!(rule.fix(&fixed_ctx).unwrap(), expected);
    }

    #[test]
    fn test_unclosed_fence_diagnostic_includes_indented_conversion() {
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Indented);
        let content = "```\ncode\n";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let warnings = rule.check(&ctx).unwrap();
        assert_eq!(warnings.len(), 1);
        let edited = crate::utils::fix_utils::apply_warning_fixes(content, &warnings).unwrap();
        assert_eq!(edited, "    code\n");
        assert_eq!(rule.fix(&ctx).unwrap(), edited);
        let fixed_ctx = LintContext::new(&edited, crate::config::MarkdownFlavor::Standard, None);
        assert!(rule.check(&fixed_ctx).unwrap().is_empty());
        assert_eq!(rule.fix(&fixed_ctx).unwrap(), edited);
    }

    #[test]
    fn test_fenced_code_block_detection() {
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Fenced);
        assert!(rule.is_fenced_code_block_start("```"));
        assert!(rule.is_fenced_code_block_start("```rust"));
        assert!(rule.is_fenced_code_block_start("~~~"));
        assert!(rule.is_fenced_code_block_start("~~~python"));
        assert!(rule.is_fenced_code_block_start("  ```"));
        assert!(!rule.is_fenced_code_block_start("``"));
        assert!(!rule.is_fenced_code_block_start("~~"));
        assert!(!rule.is_fenced_code_block_start("Regular text"));
    }

    #[test]
    fn test_fix_capability_is_conditional() {
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Indented);
        assert_eq!(rule.fix_capability(), FixCapability::ConditionallyFixable);
    }

    #[test]
    fn test_consistent_style_with_fenced_blocks() {
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Consistent);
        let content = "```\ncode\n```\n\nMore text\n\n```\nmore code\n```";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        // All blocks are fenced, so consistent style should be OK
        assert_eq!(result.len(), 0);
    }

    #[test]
    fn test_consistent_style_with_indented_blocks() {
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Consistent);
        let content = "Text\n\n    code\n    more code\n\nMore text\n\n    another block";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        // All blocks are indented, so consistent style should be OK
        assert_eq!(result.len(), 0);
    }

    #[test]
    fn test_consistent_style_mixed() {
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Consistent);
        let content = "```\nfenced code\n```\n\nText\n\n    indented code\n\nMore";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        // Mixed styles should be flagged
        assert!(!result.is_empty());
    }

    #[test]
    fn test_fenced_style_with_indented_blocks() {
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Fenced);
        let content = "Text\n\n    indented code\n    more code\n\nMore text";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        // Indented blocks should be flagged when fenced style is required
        assert!(!result.is_empty());
        assert!(result[0].message.contains("Use fenced code blocks"));
    }

    #[test]
    fn test_fenced_style_with_tab_indented_blocks() {
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Fenced);
        let content = "Text\n\n\ttab indented code\n\tmore code\n\nMore text";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        // Tab-indented blocks should also be flagged when fenced style is required
        assert!(!result.is_empty());
        assert!(result[0].message.contains("Use fenced code blocks"));
    }

    #[test]
    fn test_fenced_style_with_mixed_whitespace_indented_blocks() {
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Fenced);
        // 2 spaces + tab = 4 columns due to tab expansion (tab goes to column 4)
        let content = "Text\n\n  \tmixed indent code\n  \tmore code\n\nMore text";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        // Mixed whitespace indented blocks should also be flagged
        assert!(
            !result.is_empty(),
            "Mixed whitespace (2 spaces + tab) should be detected as indented code"
        );
        assert!(result[0].message.contains("Use fenced code blocks"));
    }

    #[test]
    fn test_fenced_style_with_one_space_tab_indent() {
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Fenced);
        // 1 space + tab = 4 columns (tab expands to next tab stop at column 4)
        let content = "Text\n\n \ttab after one space\n \tmore code\n\nMore text";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        assert!(!result.is_empty(), "1 space + tab should be detected as indented code");
        assert!(result[0].message.contains("Use fenced code blocks"));
    }

    #[test]
    fn test_indented_style_with_fenced_blocks() {
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Indented);
        let content = "Text\n\n```\nfenced code\n```\n\nMore text";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        // Fenced blocks should be flagged when indented style is required
        assert!(!result.is_empty());
        assert!(result[0].message.contains("Use indented code blocks"));
    }

    #[test]
    fn test_unclosed_code_block() {
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Fenced);
        let content = "```\ncode without closing fence";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        assert_eq!(result.len(), 1);
        assert!(result[0].message.contains("never closed"));
    }

    #[test]
    fn test_nested_code_blocks() {
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Fenced);
        let content = "```\nouter\n```\n\ninner text\n\n```\ncode\n```";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        // This should parse as two separate code blocks
        assert_eq!(result.len(), 0);
    }

    #[test]
    fn test_fix_indented_to_fenced() {
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Fenced);
        let content = "Text\n\n    code line 1\n    code line 2\n\nMore text";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let fixed = rule.fix(&ctx).unwrap();

        assert!(fixed.contains("```\ncode line 1\ncode line 2\n```"));
    }

    #[test]
    fn obsidian_hidden_fences_do_not_veto_visible_indented_conversion() {
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Indented);
        for comment in ["%%\n~~~text\nhidden\n~~~\n%%", "%%\n~~~\n%%"] {
            let content = format!("{comment}\n\n~~~\nreal\n~~~\n");
            let ctx = LintContext::new(&content, crate::config::MarkdownFlavor::Obsidian, None);
            assert_eq!(rule.fix(&ctx).unwrap(), format!("{comment}\n\n    real\n"));
        }
    }

    #[test]
    fn test_fix_fenced_to_indented() {
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Indented);
        let content = "Text\n\n```\ncode line 1\ncode line 2\n```\n\nMore text";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let fixed = rule.fix(&ctx).unwrap();

        assert!(fixed.contains("    code line 1\n    code line 2"));
        assert!(!fixed.contains("```"));
    }

    #[test]
    fn test_fix_fenced_to_indented_blank_lines_have_no_trailing_spaces() {
        // A blank line inside a fenced block must become an empty line, not
        // "    " (four trailing spaces), which would violate MD009 and break
        // idempotency on the second fix pass.
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Indented);
        let content = "Text\n\n```\ncode line 1\n\ncode line 2\n```\n\nMore text";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let fixed = rule.fix(&ctx).unwrap();

        for line in fixed.lines() {
            assert!(
                line.is_empty() || !line.trim_end().is_empty() || line == line.trim_end(),
                "no line may have trailing whitespace, got {line:?}"
            );
            assert_ne!(line, "    ", "blank line was indented to trailing spaces");
        }
        // The blank line between the two code lines is preserved as empty.
        assert!(fixed.contains("    code line 1\n\n    code line 2"));
    }

    #[test]
    fn test_is_list_item_requires_delimiter_after_digits() {
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Consistent);
        // Real ordered list items.
        assert!(rule.is_list_item("1. First"));
        assert!(rule.is_list_item("42) Item"));
        assert!(rule.is_list_item("  3. Indented item"));
        // Bullet list items.
        assert!(rule.is_list_item("- bullet"));
        assert!(rule.is_list_item("* bullet"));
        // Prose starting with a digit but containing ". " or ") " mid-sentence
        // is NOT a list item.
        assert!(!rule.is_list_item("2 results. More info."));
        assert!(!rule.is_list_item("3 options (a, b) here"));
        assert!(!rule.is_list_item("100 items in stock. Buy now"));
    }

    #[test]
    fn test_fix_fenced_to_indented_preserves_internal_indentation() {
        // Issue #270: When converting fenced code to indented, internal indentation must be preserved
        // HTML templates, Python, etc. rely on proper indentation
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Indented);
        let content = r#"# Test

```
<!doctype html>
<html>
  <head>
    <title>Test</title>
  </head>
</html>
```
"#;
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let fixed = rule.fix(&ctx).unwrap();

        // The internal indentation (2 spaces for <head>, 4 for <title>) must be preserved
        // Each line gets 4 spaces prepended for the indented code block
        assert!(
            fixed.contains("      <head>"),
            "Expected 6 spaces before <head> (4 for code block + 2 original), got:\n{fixed}"
        );
        assert!(
            fixed.contains("        <title>"),
            "Expected 8 spaces before <title> (4 for code block + 4 original), got:\n{fixed}"
        );
        assert!(!fixed.contains("```"), "Fenced markers should be removed");
    }

    #[test]
    fn test_fix_fenced_to_indented_preserves_python_indentation() {
        // Issue #270: Python is indentation-sensitive - must preserve internal structure
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Indented);
        let content = r#"# Python Example

```
def greet(name):
    if name:
        print(f"Hello, {name}!")
    else:
        print("Hello, World!")
```
"#;
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let fixed = rule.fix(&ctx).unwrap();

        // Python indentation must be preserved exactly
        assert!(
            fixed.contains("    def greet(name):"),
            "Function def should have 4 spaces (code block indent)"
        );
        assert!(
            fixed.contains("        if name:"),
            "if statement should have 8 spaces (4 code + 4 Python)"
        );
        assert!(
            fixed.contains("            print"),
            "print should have 12 spaces (4 code + 8 Python)"
        );
    }

    #[test]
    fn test_fix_fenced_to_indented_preserves_yaml_indentation() {
        // Issue #270: YAML is also indentation-sensitive
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Indented);
        let content = r#"# Config

```
server:
  host: localhost
  port: 8080
  ssl:
    enabled: true
    cert: /path/to/cert
```
"#;
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let fixed = rule.fix(&ctx).unwrap();

        assert!(fixed.contains("    server:"), "Root key should have 4 spaces");
        assert!(fixed.contains("      host:"), "First level should have 6 spaces");
        assert!(fixed.contains("      ssl:"), "ssl key should have 6 spaces");
        assert!(fixed.contains("        enabled:"), "Nested ssl should have 8 spaces");
    }

    #[test]
    fn test_fix_fenced_to_indented_preserves_empty_lines() {
        // Blank lines within a converted code block stay blank: they keep their
        // place but must not gain the 4-space prefix (that would be trailing
        // whitespace).
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Indented);
        let content = "```\nline1\n\nline2\n```\n";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let fixed = rule.fix(&ctx).unwrap();

        // Content lines are indented; the blank line between them stays empty.
        assert!(fixed.contains("    line1"), "line1 should be indented");
        assert!(fixed.contains("    line2"), "line2 should be indented");
        assert!(
            fixed.contains("    line1\n\n    line2"),
            "blank line must stay empty, got {fixed:?}"
        );
    }

    #[test]
    fn test_fix_fenced_to_indented_multiple_blocks() {
        // Multiple fenced blocks should all preserve their indentation
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Indented);
        let content = r#"# Doc

```
def foo():
    pass
```

Text between.

```
key:
  value: 1
```
"#;
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let fixed = rule.fix(&ctx).unwrap();

        assert!(fixed.contains("    def foo():"), "Python def should be indented");
        assert!(fixed.contains("        pass"), "Python body should have 8 spaces");
        assert!(fixed.contains("    key:"), "YAML root should have 4 spaces");
        assert!(fixed.contains("      value:"), "YAML nested should have 6 spaces");
        assert!(!fixed.contains("```"), "No fence markers should remain");
    }

    #[test]
    fn test_fix_unclosed_block() {
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Fenced);
        let content = "```\ncode without closing";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let fixed = rule.fix(&ctx).unwrap();

        // Should add closing fence
        assert!(fixed.ends_with("```"));
    }

    #[test]
    fn test_code_block_in_list() {
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Fenced);
        let content = "- List item\n    code in list\n    more code\n- Next item";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        // Code in lists should not be flagged
        assert_eq!(result.len(), 0);
    }

    #[test]
    fn test_detect_style_fenced() {
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Consistent);
        let content = "```\ncode\n```";
        let style = detect_style_from_content(&rule, content, false);

        assert_eq!(style, Some(CodeBlockStyle::Fenced));
    }

    #[test]
    fn test_detect_style_indented() {
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Consistent);
        let content = "Text\n\n    code\n\nMore";
        let style = detect_style_from_content(&rule, content, false);

        assert_eq!(style, Some(CodeBlockStyle::Indented));
    }

    #[test]
    fn test_detect_style_none() {
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Consistent);
        let content = "No code blocks here";
        let style = detect_style_from_content(&rule, content, false);

        assert_eq!(style, None);
    }

    #[test]
    fn test_tilde_fence() {
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Fenced);
        let content = "~~~\ncode\n~~~";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        // Tilde fences should be accepted as fenced blocks
        assert_eq!(result.len(), 0);
    }

    #[test]
    fn test_language_specification() {
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Fenced);
        let content = "```rust\nfn main() {}\n```";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        assert_eq!(result.len(), 0);
    }

    #[test]
    fn test_empty_content() {
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Fenced);
        let content = "";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        assert_eq!(result.len(), 0);
    }

    #[test]
    fn test_default_config() {
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Consistent);
        let (name, _config) = rule.default_config_section().unwrap();
        assert_eq!(name, "MD046");
    }

    #[test]
    fn test_markdown_documentation_block() {
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Fenced);
        let content = "```markdown\n# Example\n\n```\ncode\n```\n\nText\n```";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        // Nested code blocks in markdown documentation should be allowed
        assert_eq!(result.len(), 0);
    }

    #[test]
    fn test_preserve_trailing_newline() {
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Fenced);
        let content = "```\ncode\n```\n";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let fixed = rule.fix(&ctx).unwrap();

        assert_eq!(fixed, content);
    }

    #[test]
    fn test_mkdocs_tabs_not_flagged_as_indented_code() {
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Fenced);
        let content = r#"# Document

=== "Python"

    This is tab content
    Not an indented code block

    ```python
    def hello():
        print("Hello")
    ```

=== "JavaScript"

    More tab content here
    Also not an indented code block"#;

        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::MkDocs, None);
        let result = rule.check(&ctx).unwrap();

        // Should not flag tab content as indented code blocks
        assert_eq!(result.len(), 0);
    }

    #[test]
    fn test_mkdocs_tabs_with_actual_indented_code() {
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Fenced);
        let content = r#"# Document

=== "Tab 1"

    This is tab content

Regular text

    This is an actual indented code block
    Should be flagged"#;

        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::MkDocs, None);
        let result = rule.check(&ctx).unwrap();

        // Should flag the actual indented code block but not the tab content
        assert_eq!(result.len(), 1);
        assert!(result[0].message.contains("Use fenced code blocks"));
    }

    #[test]
    fn test_mkdocs_tabs_detect_style() {
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Consistent);
        let content = r#"=== "Tab 1"

    Content in tab
    More content

=== "Tab 2"

    Content in second tab"#;

        // In MkDocs mode, tab content should not be detected as indented code blocks
        let style = detect_style_from_content(&rule, content, true);
        assert_eq!(style, None); // No code blocks detected

        // In standard mode, it would detect indented code blocks
        let style = detect_style_from_content(&rule, content, false);
        assert_eq!(style, Some(CodeBlockStyle::Indented));
    }

    #[test]
    fn test_mkdocs_nested_tabs() {
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Fenced);
        let content = r#"# Document

=== "Outer Tab"

    Some content

    === "Nested Tab"

        Nested tab content
        Should not be flagged"#;

        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::MkDocs, None);
        let result = rule.check(&ctx).unwrap();

        // Nested tabs should not be flagged
        assert_eq!(result.len(), 0);
    }

    #[test]
    fn test_mkdocs_admonitions_not_flagged_as_indented_code() {
        // Issue #269: MkDocs admonitions have indented bodies that should NOT be
        // treated as indented code blocks when style = "fenced"
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Fenced);
        let content = r#"# Document

!!! note
    This is normal admonition content, not a code block.
    It spans multiple lines.

??? warning "Collapsible Warning"
    This is also admonition content.

???+ tip "Expanded Tip"
    And this one too.

Regular text outside admonitions."#;

        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::MkDocs, None);
        let result = rule.check(&ctx).unwrap();

        // Admonition content should not be flagged
        assert_eq!(
            result.len(),
            0,
            "Admonition content in MkDocs mode should not trigger MD046"
        );
    }

    #[test]
    fn test_mkdocs_admonition_with_actual_indented_code() {
        // After an admonition ends, regular indented code blocks SHOULD be flagged
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Fenced);
        let content = r#"# Document

!!! note
    This is admonition content.

Regular text ends the admonition.

    This is actual indented code (should be flagged)"#;

        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::MkDocs, None);
        let result = rule.check(&ctx).unwrap();

        // Should only flag the actual indented code block
        assert_eq!(result.len(), 1);
        assert!(result[0].message.contains("Use fenced code blocks"));
    }

    #[test]
    fn test_admonition_in_standard_mode_flagged() {
        // In standard Markdown mode, admonitions are not recognized, so the
        // indented content should be flagged as indented code
        // Note: A blank line is required before indented code blocks per CommonMark
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Fenced);
        let content = r#"# Document

!!! note

    This looks like code in standard mode.

Regular text."#;

        // In Standard mode, admonitions are not recognized
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        // The indented content should be flagged in standard mode
        assert_eq!(
            result.len(),
            1,
            "Admonition content in Standard mode should be flagged as indented code"
        );
    }

    #[test]
    fn test_mkdocs_admonition_with_fenced_code_inside() {
        // Issue #269: Admonitions can contain fenced code blocks - must handle correctly
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Fenced);
        let content = r#"# Document

!!! note "Code Example"
    Here's some code:

    ```python
    def hello():
        print("world")
    ```

    More text after code.

Regular text."#;

        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::MkDocs, None);
        let result = rule.check(&ctx).unwrap();

        // Should not flag anything - the fenced block inside admonition is valid
        assert_eq!(result.len(), 0, "Fenced code blocks inside admonitions should be valid");
    }

    #[test]
    fn test_mkdocs_nested_admonitions() {
        // Nested admonitions are valid MkDocs syntax
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Fenced);
        let content = r#"# Document

!!! note "Outer"
    Outer content.

    !!! warning "Inner"
        Inner content.
        More inner content.

    Back to outer.

Regular text."#;

        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::MkDocs, None);
        let result = rule.check(&ctx).unwrap();

        // Nested admonitions should not trigger MD046
        assert_eq!(result.len(), 0, "Nested admonitions should not be flagged");
    }

    #[test]
    fn test_mkdocs_admonition_fix_does_not_wrap() {
        // The fix function should not wrap admonition content in fences
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Fenced);
        let content = r#"!!! note
    Content that should stay as admonition content.
    Not be wrapped in code fences.
"#;

        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::MkDocs, None);
        let fixed = rule.fix(&ctx).unwrap();

        // Fix should not add fence markers to admonition content
        assert!(
            !fixed.contains("```\n    Content"),
            "Admonition content should not be wrapped in fences"
        );
        assert_eq!(fixed, content, "Content should remain unchanged");
    }

    #[test]
    fn test_mkdocs_empty_admonition() {
        // Empty admonitions (marker only) should not cause issues
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Fenced);
        let content = r#"!!! note

Regular paragraph after empty admonition.

    This IS an indented code block (after blank + non-indented line)."#;

        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::MkDocs, None);
        let result = rule.check(&ctx).unwrap();

        // The indented code block after the paragraph should be flagged
        assert_eq!(result.len(), 1, "Indented code after admonition ends should be flagged");
    }

    #[test]
    fn test_mkdocs_indented_admonition() {
        // Admonitions can themselves be indented (e.g., inside list items)
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Fenced);
        let content = r#"- List item

    !!! note
        Indented admonition content.
        More content.

- Next item"#;

        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::MkDocs, None);
        let result = rule.check(&ctx).unwrap();

        // Admonition inside list should not be flagged
        assert_eq!(
            result.len(),
            0,
            "Indented admonitions (e.g., in lists) should not be flagged"
        );
    }

    #[test]
    fn test_footnote_indented_paragraphs_not_flagged() {
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Fenced);
        let content = r#"# Test Document with Footnotes

This is some text with a footnote[^1].

Here's some code:

```bash
echo "fenced code block"
```

More text with another footnote[^2].

[^1]: Really interesting footnote text.

    Even more interesting second paragraph.

[^2]: Another footnote.

    With a second paragraph too.

    And even a third paragraph!"#;

        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        // Indented paragraphs in footnotes should not be flagged as code blocks
        assert_eq!(result.len(), 0);
    }

    #[test]
    fn test_footnote_definition_detection() {
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Fenced);

        // Valid footnote definitions (per CommonMark footnote extension spec)
        // Reference: https://github.com/jgm/commonmark-hs/blob/master/commonmark-extensions/test/footnotes.md
        assert!(rule.is_footnote_definition("[^1]: Footnote text"));
        assert!(rule.is_footnote_definition("[^foo]: Footnote text"));
        assert!(rule.is_footnote_definition("[^long-name]: Footnote text"));
        assert!(rule.is_footnote_definition("[^test_123]: Mixed chars"));
        assert!(rule.is_footnote_definition("    [^1]: Indented footnote"));
        assert!(rule.is_footnote_definition("[^a]: Minimal valid footnote"));
        assert!(rule.is_footnote_definition("[^123]: Numeric label"));
        assert!(rule.is_footnote_definition("[^_]: Single underscore"));
        assert!(rule.is_footnote_definition("[^-]: Single hyphen"));

        // Invalid: empty or whitespace-only labels (spec violation)
        assert!(!rule.is_footnote_definition("[^]: No label"));
        assert!(!rule.is_footnote_definition("[^ ]: Whitespace only"));
        assert!(!rule.is_footnote_definition("[^  ]: Multiple spaces"));
        assert!(!rule.is_footnote_definition("[^\t]: Tab only"));

        // Invalid: malformed syntax
        assert!(!rule.is_footnote_definition("[^]]: Extra bracket"));
        assert!(!rule.is_footnote_definition("Regular text [^1]:"));
        assert!(!rule.is_footnote_definition("[1]: Not a footnote"));
        assert!(!rule.is_footnote_definition("[^")); // Too short
        assert!(!rule.is_footnote_definition("[^1:")); // Missing closing bracket
        assert!(!rule.is_footnote_definition("^1]: Missing opening bracket"));

        // Invalid: disallowed characters in label
        assert!(!rule.is_footnote_definition("[^test.name]: Period"));
        assert!(!rule.is_footnote_definition("[^test name]: Space in label"));
        assert!(!rule.is_footnote_definition("[^test@name]: Special char"));
        assert!(!rule.is_footnote_definition("[^test/name]: Slash"));
        assert!(!rule.is_footnote_definition("[^test\\name]: Backslash"));

        // Edge case: line breaks not allowed in labels
        // (This is a string test, actual multiline would need different testing)
        assert!(!rule.is_footnote_definition("[^test\r]: Carriage return"));
    }

    #[test]
    fn test_footnote_with_blank_lines() {
        // Spec requirement: blank lines within footnotes don't terminate them
        // if next content is indented (matches GitHub's implementation)
        // Reference: commonmark-hs footnote extension behavior
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Fenced);
        let content = r#"# Document

Text with footnote[^1].

[^1]: First paragraph.

    Second paragraph after blank line.

    Third paragraph after another blank line.

Regular text at column 0 ends the footnote."#;

        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        // The indented paragraphs in the footnote should not be flagged as code blocks
        assert_eq!(
            result.len(),
            0,
            "Indented content within footnotes should not trigger MD046"
        );
    }

    #[test]
    fn test_footnote_multiple_consecutive_blank_lines() {
        // Edge case: multiple consecutive blank lines within a footnote
        // Should still work if next content is indented
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Fenced);
        let content = r#"Text[^1].

[^1]: First paragraph.



    Content after three blank lines (still part of footnote).

Not indented, so footnote ends here."#;

        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        // The indented content should not be flagged
        assert_eq!(
            result.len(),
            0,
            "Multiple blank lines shouldn't break footnote continuation"
        );
    }

    #[test]
    fn test_footnote_terminated_by_non_indented_content() {
        // Spec requirement: non-indented content always terminates the footnote
        // Reference: commonmark-hs footnote extension
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Fenced);
        let content = r#"[^1]: Footnote content.

    More indented content in footnote.

This paragraph is not indented, so footnote ends.

    This should be flagged as indented code block."#;

        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        // The last indented block should be flagged (it's after the footnote ended)
        assert_eq!(
            result.len(),
            1,
            "Indented code after footnote termination should be flagged"
        );
        assert!(
            result[0].message.contains("Use fenced code blocks"),
            "Expected MD046 warning for indented code block"
        );
        assert!(result[0].line >= 7, "Warning should be on the indented code block line");
    }

    #[test]
    fn test_footnote_terminated_by_structural_elements() {
        // Spec requirement: headings and horizontal rules terminate footnotes
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Fenced);
        let content = r#"[^1]: Footnote content.

    More content.

## Heading terminates footnote

    This indented content should be flagged.

---

    This should also be flagged (after horizontal rule)."#;

        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        // Both indented blocks after structural elements should be flagged
        assert_eq!(
            result.len(),
            2,
            "Both indented blocks after termination should be flagged"
        );
    }

    #[test]
    fn test_footnote_with_code_block_inside() {
        // Spec behavior: footnotes can contain fenced code blocks
        // The fenced code must be properly indented within the footnote
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Fenced);
        let content = r#"Text[^1].

[^1]: Footnote with code:

    ```python
    def hello():
        print("world")
    ```

    More footnote text after code."#;

        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        // Should have no warnings - the fenced code block is valid
        assert_eq!(result.len(), 0, "Fenced code blocks within footnotes should be allowed");
    }

    #[test]
    fn test_footnote_with_8_space_indented_code() {
        // Edge case: code blocks within footnotes need 8 spaces (4 for footnote + 4 for code)
        // This should NOT be flagged as it's properly nested indented code
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Fenced);
        let content = r#"Text[^1].

[^1]: Footnote with nested code.

        code block
        more code"#;

        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        // The 8-space indented code is valid within footnote
        assert_eq!(
            result.len(),
            0,
            "8-space indented code within footnotes represents nested code blocks"
        );
    }

    #[test]
    fn test_multiple_footnotes() {
        // Spec behavior: each footnote definition starts a new block context
        // Previous footnote ends when new footnote begins
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Fenced);
        let content = r#"Text[^1] and more[^2].

[^1]: First footnote.

    Continuation of first.

[^2]: Second footnote starts here, ending the first.

    Continuation of second."#;

        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        // All indented content is part of footnotes
        assert_eq!(
            result.len(),
            0,
            "Multiple footnotes should each maintain their continuation context"
        );
    }

    #[test]
    fn test_list_item_ends_footnote_context() {
        // Spec behavior: list items and footnotes are mutually exclusive contexts
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Fenced);
        let content = r#"[^1]: Footnote.

    Content in footnote.

- List item starts here (ends footnote context).

    This indented content is part of the list, not the footnote."#;

        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        // List continuation should not be flagged
        assert_eq!(
            result.len(),
            0,
            "List items should end footnote context and start their own"
        );
    }

    #[test]
    fn test_footnote_vs_actual_indented_code() {
        // Critical test: verify we can still detect actual indented code blocks outside footnotes
        // This ensures the fix doesn't cause false negatives
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Fenced);
        let content = r#"# Heading

Text with footnote[^1].

[^1]: Footnote content.

    Part of footnote (should not be flagged).

Regular paragraph ends footnote context.

    This is actual indented code (MUST be flagged)
    Should be detected as code block"#;

        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        // Should flag the indented code after the regular paragraph
        assert_eq!(
            result.len(),
            1,
            "Must still detect indented code blocks outside footnotes"
        );
        assert!(
            result[0].message.contains("Use fenced code blocks"),
            "Expected MD046 warning for indented code"
        );
        assert!(
            result[0].line >= 11,
            "Warning should be on the actual indented code line"
        );
    }

    #[test]
    fn test_spec_compliant_label_characters() {
        // Spec requirement: labels must contain only alphanumerics, hyphens, underscores
        // Reference: commonmark-hs footnote extension
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Fenced);

        // Valid according to spec
        assert!(rule.is_footnote_definition("[^test]: text"));
        assert!(rule.is_footnote_definition("[^TEST]: text"));
        assert!(rule.is_footnote_definition("[^test-name]: text"));
        assert!(rule.is_footnote_definition("[^test_name]: text"));
        assert!(rule.is_footnote_definition("[^test123]: text"));
        assert!(rule.is_footnote_definition("[^123]: text"));
        assert!(rule.is_footnote_definition("[^a1b2c3]: text"));

        // Invalid characters (spec violations)
        assert!(!rule.is_footnote_definition("[^test.name]: text")); // Period
        assert!(!rule.is_footnote_definition("[^test name]: text")); // Space
        assert!(!rule.is_footnote_definition("[^test@name]: text")); // At sign
        assert!(!rule.is_footnote_definition("[^test#name]: text")); // Hash
        assert!(!rule.is_footnote_definition("[^test$name]: text")); // Dollar
        assert!(!rule.is_footnote_definition("[^test%name]: text")); // Percent
    }

    #[test]
    fn test_code_block_inside_html_comment() {
        // Regression test: code blocks inside HTML comments should not be flagged
        // Found in denoland/deno test fixture during sanity testing
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Fenced);
        let content = r#"# Document

Some text.

<!--
Example code block in comment:

```typescript
console.log("Hello");
```

More comment text.
-->

More content."#;

        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        assert_eq!(
            result.len(),
            0,
            "Code blocks inside HTML comments should not be flagged as unclosed"
        );
    }

    #[test]
    fn test_unclosed_fence_inside_html_comment() {
        // Even an unclosed fence inside an HTML comment should be ignored
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Fenced);
        let content = r#"# Document

<!--
Example with intentionally unclosed fence:

```
code without closing
-->

More content."#;

        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        assert_eq!(
            result.len(),
            0,
            "Unclosed fences inside HTML comments should be ignored"
        );
    }

    #[test]
    fn test_multiline_html_comment_with_indented_code() {
        // Indented code inside HTML comments should also be ignored
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Fenced);
        let content = r#"# Document

<!--
Example:

    indented code
    more code

End of comment.
-->

Regular text."#;

        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        assert_eq!(
            result.len(),
            0,
            "Indented code inside HTML comments should not be flagged"
        );
    }

    #[test]
    fn test_code_block_after_html_comment() {
        // Code blocks after HTML comments should still be detected
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Fenced);
        let content = r#"# Document

<!-- comment -->

Text before.

    indented code should be flagged

More text."#;

        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        assert_eq!(
            result.len(),
            1,
            "Code blocks after HTML comments should still be detected"
        );
        assert!(result[0].message.contains("Use fenced code blocks"));
    }

    #[test]
    fn test_consistent_style_indented_html_comment() {
        // Under the default `Consistent` style, indented content inside an
        // HTML comment must not contribute to the document's code-block style
        // tally. Otherwise a single fenced block alongside an indented HTML
        // comment flips the detected style to `Indented`, emitting a spurious
        // "Use indented code blocks" warning against the only real code block.
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Consistent);
        let content = "# MD046 false-positive reproduction\n\
                       \n\
                       <!--\n    \
                       This is just an indented comment, not a code block.\n\
                       \n    \
                       A second line is required to trigger the false-positive.\n\
                       \n    \
                       Actually, three lines are required.\n\
                       -->\n\
                       \n\
                       ```md\n\
                       This should be fine, since it's the only code block and therefore consistent.\n\
                       ```\n";

        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        assert_eq!(
            result,
            vec![],
            "A single fenced block and an indented HTML comment must produce no MD046 warnings",
        );
    }

    #[test]
    fn test_consistent_style_indented_html_block() {
        // Indented content inside a raw HTML block (e.g. a `<div>` tag pair)
        // must not count as an indented code block when `detect_style` picks
        // the document's predominant style.
        //
        // Per CommonMark, a type-6 HTML block is terminated by a blank line,
        // so the content here is kept contiguous to remain inside the block.
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Consistent);
        let content = "# Heading\n\
                       \n\
                       <div class=\"note\">\n    \
                       line one of indented html content\n    \
                       line two of indented html content\n    \
                       line three of indented html content\n\
                       </div>\n\
                       \n\
                       ```md\n\
                       real fenced block\n\
                       ```\n";

        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        assert_eq!(
            result,
            vec![],
            "Indented content inside a raw HTML block must not influence MD046 style detection",
        );
    }

    #[test]
    fn test_consistent_style_fake_fence_inside_html_comment() {
        // Fence markers inside an HTML comment must not contribute to the
        // fenced count during style detection. Otherwise a document whose
        // only real code block is indented gets flagged "Use fenced code
        // blocks" under `Consistent` because the verbatim ``` inside the
        // comment ties the count.
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Consistent);
        let content = "# Title\n\
                       \n\
                       <!--\n\
                       ```\n\
                       fake fence inside comment\n\
                       ```\n\
                       -->\n\
                       \n    \
                       real indented code block line 1\n    \
                       real indented code block line 2\n";

        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        assert_eq!(
            result,
            vec![],
            "Fence markers inside an HTML comment must not influence MD046 style detection",
        );
    }

    #[test]
    fn test_consistent_style_indented_footnote_definition() {
        // Footnote-definition continuation lines are commonly indented by 4+
        // spaces. They must not be counted as indented code blocks during
        // style detection under `Consistent`.
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Consistent);
        let content = "# Heading\n\
                       \n\
                       Reference to a footnote[^note].\n\
                       \n\
                       [^note]: First line of the footnote.\n    \
                       Second indented continuation line.\n    \
                       Third indented continuation line.\n    \
                       Fourth indented continuation line.\n\
                       \n\
                       ```md\n\
                       real fenced block\n\
                       ```\n";

        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        assert_eq!(
            result,
            vec![],
            "Footnote-definition continuation content must not influence MD046 style detection",
        );
    }

    #[test]
    fn test_consistent_style_indented_blockquote() {
        // Indented content inside a blockquote (`>     foo`) must not be
        // counted as an indented code block by `detect_style`. `check` skips an
        // indented block that starts after a quote marker, so detection must
        // match to keep `Consistent` stable.
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Consistent);
        let content = "# Heading\n\
                       \n\
                       >     line one of quoted indented content\n\
                       >\n\
                       >     line two of quoted indented content\n\
                       >\n\
                       >     line three of quoted indented content\n\
                       \n\
                       ```md\n\
                       real fenced block\n\
                       ```\n";

        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        assert_eq!(
            result,
            vec![],
            "Indented content inside a blockquote must not influence MD046 style detection",
        );
    }

    #[test]
    fn test_consistent_style_genuine_indented_block_detected_as_indented() {
        // A top-level indented code block that is not inside any container
        // must still count toward the Indented tally under `Consistent` style.
        // This guards against over-filtering: the `in_comment_or_html` skip
        // must not suppress real indented code blocks.
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Consistent);
        let content = "# Heading\n\
                       \n\
                       Some prose.\n\
                       \n    \
                       real indented code line 1\n    \
                       real indented code line 2\n";

        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        // Only one indented block exists; Consistent must detect it as Indented and
        // produce no warnings (the detected style matches the only real block).
        assert_eq!(
            result,
            vec![],
            "A genuine top-level indented block must be detected as Indented style under Consistent",
        );
    }

    #[test]
    fn test_consistent_style_skipped_lines_dont_override_real_block() {
        // Two indented-but-skipped regions (inside HTML comments) plus one
        // genuine indented code block and no fenced blocks: the skipped lines
        // must be excluded from the tally, leaving indented_count=1, fenced_count=0,
        // so Consistent still selects Indented and emits no warnings.
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Consistent);
        let content = "# Heading\n\
                       \n\
                       <!--\n    \
                       skipped indented comment line 1\n    \
                       skipped indented comment line 2\n\
                       -->\n\
                       \n\
                       <!--\n    \
                       second skipped region\n    \
                       also skipped\n\
                       -->\n\
                       \n    \
                       real indented code line\n";

        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        assert_eq!(
            result,
            vec![],
            "Skipped container lines must not outweigh the single real indented block",
        );
    }

    #[test]
    fn test_consistent_style_fenced_wins_over_skipped_indented() {
        // One real fenced block plus two indented-but-skipped regions: after
        // filtering the skipped lines the tally is fenced=1, indented=0, so
        // Consistent selects Fenced and emits no warnings.
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Consistent);
        let content = "# Heading\n\
                       \n\
                       <!--\n    \
                       skipped indented region one\n    \
                       more of region one\n\
                       -->\n\
                       \n\
                       <!--\n    \
                       skipped indented region two\n    \
                       more of region two\n\
                       -->\n\
                       \n\
                       ```md\n\
                       real fenced block\n\
                       ```\n";

        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        assert_eq!(
            result,
            vec![],
            "Fenced block must win when all indented lines are inside skipped containers",
        );
    }

    #[test]
    fn test_four_space_indented_fence_is_not_valid_fence() {
        // Per CommonMark 0.31.2: "An opening code fence may be indented 0-3 spaces."
        // 4+ spaces means it's NOT a valid fence opener - it becomes an indented code block
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Fenced);

        // Valid fences (0-3 spaces)
        assert!(rule.is_fenced_code_block_start("```"));
        assert!(rule.is_fenced_code_block_start(" ```"));
        assert!(rule.is_fenced_code_block_start("  ```"));
        assert!(rule.is_fenced_code_block_start("   ```"));

        // Invalid fences (4+ spaces) - these are indented code blocks instead
        assert!(!rule.is_fenced_code_block_start("    ```"));
        assert!(!rule.is_fenced_code_block_start("     ```"));
        assert!(!rule.is_fenced_code_block_start("        ```"));

        // Tab counts as 4 spaces per CommonMark
        assert!(!rule.is_fenced_code_block_start("\t```"));
    }

    #[test]
    fn test_issue_237_indented_fenced_block_detected_as_indented() {
        // Issue #237: User has fenced code block indented by 4 spaces
        // Per CommonMark, this should be detected as an INDENTED code block
        // because 4+ spaces of indentation makes the fence invalid
        //
        // Reference: https://github.com/rvben/rumdl/issues/237
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Fenced);

        // This is the exact test case from issue #237
        let content = r#"## Test

    ```js
    var foo = "hello";
    ```
"#;

        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        // Should flag this as an indented code block that should use fenced style
        assert_eq!(
            result.len(),
            1,
            "4-space indented fence should be detected as indented code block"
        );
        assert!(
            result[0].message.contains("Use fenced code blocks"),
            "Expected 'Use fenced code blocks' message"
        );
    }

    #[test]
    fn test_issue_276_indented_code_in_list() {
        // Issue #276: Indented code blocks inside lists should be detected
        // Reference: https://github.com/rvben/rumdl/issues/276
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Fenced);

        let content = r#"1. First item
2. Second item with code:

        # This is a code block in a list
        print("Hello, world!")

4. Third item"#;

        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        // Should flag the indented code block inside the list
        assert!(
            !result.is_empty(),
            "Indented code block inside list should be flagged when style=fenced"
        );
        assert!(
            result[0].message.contains("Use fenced code blocks"),
            "Expected 'Use fenced code blocks' message"
        );
    }

    #[test]
    fn test_three_space_indented_fence_is_valid() {
        // 3 spaces is the maximum allowed per CommonMark - should be recognized as fenced
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Fenced);

        let content = r#"## Test

   ```js
   var foo = "hello";
   ```
"#;

        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        // 3-space indent is valid for fenced blocks - should pass
        assert_eq!(
            result.len(),
            0,
            "3-space indented fence should be recognized as valid fenced code block"
        );
    }

    #[test]
    fn test_indented_style_with_deeply_indented_fenced() {
        // When style=indented, a 4-space indented "fenced" block should still be detected
        // as an indented code block (which is what we want!)
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Indented);

        let content = r#"Text

    ```js
    var foo = "hello";
    ```

More text
"#;

        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        // When target style is "indented", 4-space indented content is correct
        // The fence markers become literal content in the indented code block
        assert_eq!(
            result.len(),
            0,
            "4-space indented content should be valid when style=indented"
        );
    }

    #[test]
    fn test_fix_misplaced_fenced_block() {
        // Issue #237: When a fenced code block is accidentally indented 4+ spaces,
        // the fix should just remove the indentation, not wrap in more fences
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Fenced);

        let content = r#"## Test

    ```js
    var foo = "hello";
    ```
"#;

        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let fixed = rule.fix(&ctx).unwrap();

        // The fix should just remove the 4-space indentation
        let expected = r#"## Test

```js
var foo = "hello";
```
"#;

        assert_eq!(fixed, expected, "Fix should remove indentation, not add more fences");
    }

    #[test]
    fn test_fix_regular_indented_block() {
        // Regular indented code blocks (without fence markers) should still be
        // wrapped in fences when converted
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Fenced);

        let content = r#"Text

    var foo = "hello";
    console.log(foo);

More text
"#;

        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let fixed = rule.fix(&ctx).unwrap();

        // Should wrap in fences
        assert!(fixed.contains("```\nvar foo"), "Should add opening fence");
        assert!(fixed.contains("console.log(foo);\n```"), "Should add closing fence");
    }

    #[test]
    fn test_fix_indented_block_with_fence_like_content() {
        // If an indented block contains fence-like content but doesn't form a
        // complete fenced block, we should NOT autofix it because wrapping would
        // create invalid nested fences. The block is left unchanged.
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Fenced);

        let content = r#"Text

    some code
    ```not a fence opener
    more code
"#;

        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let fixed = rule.fix(&ctx).unwrap();

        // Block should be left unchanged to avoid creating invalid nested fences
        assert!(fixed.contains("    some code"), "Unsafe block should be left unchanged");
        assert!(!fixed.contains("```\nsome code"), "Should NOT wrap unsafe block");
    }

    #[test]
    fn test_fix_mixed_indented_and_misplaced_blocks() {
        // Mixed blocks: regular indented code followed by misplaced fenced block
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Fenced);

        let content = r#"Text

    regular indented code

More text

    ```python
    print("hello")
    ```
"#;

        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let fixed = rule.fix(&ctx).unwrap();

        // First block should be wrapped
        assert!(
            fixed.contains("```\nregular indented code\n```"),
            "First block should be wrapped in fences"
        );

        // Second block should be dedented (not wrapped)
        assert!(
            fixed.contains("\n```python\nprint(\"hello\")\n```"),
            "Second block should be dedented, not double-wrapped"
        );
        // Should NOT have nested fences
        assert!(
            !fixed.contains("```\n```python"),
            "Should not have nested fence openers"
        );
    }

    #[test]
    fn test_md046_front_matter() {
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Fenced);
        let content = "---\nmetadata:\n\n    description: Indented\n---\n";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert_eq!(result.len(), 0);
    }

    #[test]
    fn test_md046_fix_front_matter() {
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Fenced);
        let content = "---\nmetadata:\n\n    description: Indented\n---\n";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let fixed = rule.fix(&ctx).unwrap();
        assert_eq!(fixed, content);
    }

    #[test]
    fn test_whitespace_only_line_is_not_an_indented_code_block() {
        // A line holding four spaces and nothing else is a blank line to
        // CommonMark. The fix used to wrap it in a fence of its own, so a
        // document with one real indented block elsewhere gained an empty
        // fenced block where a blank line stood.
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Fenced);
        let content = "# T\n\nPara\n\n    \nMore\n\n    real code\n\nEnd\n";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let fixed = rule.fix(&ctx).unwrap();
        assert_eq!(fixed, "# T\n\nPara\n\n    \nMore\n\n```\nreal code\n```\n\nEnd\n");
    }

    #[test]
    fn test_interior_blank_line_keeps_indented_block_together() {
        // CommonMark keeps a blank line between two indented code lines inside
        // the block, so `a`, the blank and `b` are one block and convert to one
        // fence with an empty line in it, not two fences.
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Fenced);
        let content = "# T\n\nPara\n\n    a\n\n    b\n\nAfter\n";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let fixed = rule.fix(&ctx).unwrap();
        assert_eq!(fixed, "# T\n\nPara\n\n```\na\n\nb\n```\n\nAfter\n");
    }

    #[test]
    fn test_consistent_style_counts_a_block_with_interior_blank_once() {
        // Style detection counts blocks. Splitting `a` / blank / `b` in two made
        // one indented block outvote one fenced block, and the fenced block was
        // reported instead of the indented one.
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Consistent);
        let content = "# T\n\n```\nfenced\n```\n\nPara\n\n    a\n\n    b\n\nEnd\n";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        let reported: Vec<(usize, &str)> = result.iter().map(|w| (w.line, w.message.as_str())).collect();
        assert_eq!(reported, vec![(9, "Use fenced code blocks")]);
    }

    #[test]
    fn test_indented_lazy_continuation_lines_are_not_code() {
        // Indented lines directly under a paragraph line continue that
        // paragraph, and so does every indented line after them. Classifying
        // the second line by the raw indent of the first turned the run into
        // code from its second line on, and the fix fenced the tail of a
        // paragraph.
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Fenced);
        let content = "# T\n\nPara\n    lazy one\n    lazy two\n    lazy three\n\n    real code\n\nEnd\n";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let fixed = rule.fix(&ctx).unwrap();
        assert_eq!(
            fixed,
            "# T\n\nPara\n    lazy one\n    lazy two\n    lazy three\n\n```\nreal code\n```\n\nEnd\n"
        );
    }

    #[test]
    fn test_misplaced_fence_with_interior_blank_dedents_as_one_block() {
        // An over-indented fenced block whose body has a blank line is still
        // one complete fenced block, so it is dedented as a whole. Split at the
        // blank, neither half had both fences and the block was left alone.
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Fenced);
        let content = "# T\n\nPara\n\n    ```python\n    x = 1\n\n    y = 2\n    ```\n\nAfter\n";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let fixed = rule.fix(&ctx).unwrap();
        assert_eq!(fixed, "# T\n\nPara\n\n```python\nx = 1\n\ny = 2\n```\n\nAfter\n");
    }
    #[test]
    fn test_mdg_overrides_indented_style_to_fenced() {
        // A Gherkin Doc String is only ever a backtick fence, so a
        // configuration demanding indented code cannot be satisfied in this
        // flavor. MDG does not adopt it: the Doc String keeps its fence instead
        // of being unwrapped into an indented block that deletes it.
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Indented);
        let content = "# Feature: Payloads\n\n## Scenario: JSON payload\n\n* Given this payload\n\n  ```json\n  {\"ok\": true}\n  ```\n";

        let mdg_ctx = LintContext::new(content, crate::config::MarkdownFlavor::MDG, None);
        assert!(rule.check(&mdg_ctx).unwrap().is_empty());
        assert_eq!(rule.fix(&mdg_ctx).unwrap(), content);

        // Standard still reports the configured style mismatch, but cannot
        // apply it without discarding the JSON info string.
        let standard_ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let standard_warnings = rule.check(&standard_ctx).unwrap();
        assert_eq!(standard_warnings.len(), 1);
        assert_eq!(standard_warnings[0].message, "Use indented code blocks");
        assert_eq!(rule.fix(&standard_ctx).unwrap(), content);
    }

    #[test]
    fn test_mdg_indented_style_still_fences_indented_blocks() {
        // The override is not merely a refusal to unwrap fences: MDG enforces
        // fenced, so an indented block is converted even though the
        // configuration asked for indented code.
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Indented);
        let content =
            "# Feature: Payloads\n\n## Scenario: Plain payload\n\nSome description.\n\n      ordinary indented code\n";

        let mdg_ctx = LintContext::new(content, crate::config::MarkdownFlavor::MDG, None);
        let warnings = rule.check(&mdg_ctx).unwrap();
        assert_eq!(warnings.len(), 1);
        assert_eq!(warnings[0].message, "Use fenced code blocks");

        let fixed = rule.fix(&mdg_ctx).unwrap();
        assert_eq!(
            fixed,
            "# Feature: Payloads\n\n## Scenario: Plain payload\n\nSome description.\n\n```\n  ordinary indented code\n```\n"
        );

        let fixed_ctx = LintContext::new(&fixed, crate::config::MarkdownFlavor::MDG, None);
        assert!(rule.check(&fixed_ctx).unwrap().is_empty());
        assert_eq!(rule.fix(&fixed_ctx).unwrap(), fixed, "MDG fix should be idempotent");

        // Standard honours `indented`: the block is already indented, so there
        // is nothing to report and nothing to change.
        let standard_ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        assert!(rule.check(&standard_ctx).unwrap().is_empty());
        assert_eq!(rule.fix(&standard_ctx).unwrap(), content);
    }

    #[test]
    fn test_mdg_steers_indented_code_to_fenced() {
        // Under MDG a code block is expected to be a backtick fence, so an
        // indented block is corrected rather than preserved — whichever style
        // the configuration names.
        let content = "# Feature: Payloads\n\n## Scenario: Plain payload\n\n* Given this payload\n\n      ordinary indented code\n";

        for rule in [
            MD046CodeBlockStyle::new(CodeBlockStyle::Fenced),
            MD046CodeBlockStyle::new(CodeBlockStyle::Consistent),
            MD046CodeBlockStyle::new(CodeBlockStyle::Indented),
        ] {
            let ctx = LintContext::new(content, crate::config::MarkdownFlavor::MDG, None);
            let warnings = rule.check(&ctx).unwrap();
            assert_eq!(warnings.len(), 1);
            assert_eq!(warnings[0].message, "Use fenced code blocks");

            let fixed = rule.fix(&ctx).unwrap();
            assert!(fixed.contains("```"), "MDG must fence the block: {fixed:?}");

            let fixed_ctx = LintContext::new(&fixed, crate::config::MarkdownFlavor::MDG, None);
            assert!(rule.check(&fixed_ctx).unwrap().is_empty());
            assert_eq!(rule.fix(&fixed_ctx).unwrap(), fixed, "MDG fix should be idempotent");
        }
    }

    #[test]
    fn test_mdg_consistent_style_ignores_indented_prevalence() {
        // Standard resolves `consistent` by prevalence; MDG always resolves it
        // to fenced because only a backtick fence can be a Doc String.
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Consistent);
        let indented_majority = "# Feature: Payloads\n\n## Scenario: Mixed payloads\n\n* Given this payload\n\n```\n{\"ok\": true}\n```\n\nFirst ordinary example:\n\n    one\n\nSecond ordinary example:\n\n    two\n";

        let standard_ctx = LintContext::new(indented_majority, crate::config::MarkdownFlavor::Standard, None);
        let standard_warnings = rule.check(&standard_ctx).unwrap();
        assert_eq!(standard_warnings.len(), 1);
        assert_eq!(standard_warnings[0].message, "Use indented code blocks");

        let mdg_ctx = LintContext::new(indented_majority, crate::config::MarkdownFlavor::MDG, None);
        let mdg_warnings = rule.check(&mdg_ctx).unwrap();
        assert_eq!(mdg_warnings.len(), 2);
        assert!(
            mdg_warnings
                .iter()
                .all(|warning| warning.message == "Use fenced code blocks")
        );
    }

    #[test]
    fn test_mdg_repairs_unclosed_fence_like_standard() {
        // The unclosed-fence repair is flavor independent now that MDG no
        // longer takes a bespoke fix path.
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Fenced);
        let content = "# Feature: Payloads\n\n```json\n{\"ok\": true}\n";

        let mdg_ctx = LintContext::new(content, crate::config::MarkdownFlavor::MDG, None);
        let warnings = rule.check(&mdg_ctx).unwrap();
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].message.contains("never closed"));

        let standard_ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        assert_eq!(
            rule.fix(&mdg_ctx).unwrap(),
            rule.fix(&standard_ctx).unwrap(),
            "MDG must not differ from Standard"
        );
    }

    #[test]
    fn test_mdg_table_above_prose_is_never_fenced() {
        // The Examples table and the paragraph below it sit in one CommonMark
        // indented code block, split by a blank line. `check` and `fix` read
        // the same per-line membership, so the table stays a table and only the
        // paragraph is fenced — reporting the block and fencing all of it (or
        // skipping the block and fencing it anyway) would delete the table.
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Fenced);
        let content = "# Feature: Eating\n\n#### Examples:\n\n    | start | eat | left |\n    | ----- | --- | ---- |\n\n    a note about the data\n\n## Scenario: Other\n\n      unrelated indented code\n";

        let mdg_ctx = LintContext::new(content, crate::config::MarkdownFlavor::MDG, None);
        let reported: Vec<usize> = rule.check(&mdg_ctx).unwrap().iter().map(|w| w.line).collect();
        assert_eq!(reported, vec![8, 12]);

        let fixed = rule.fix(&mdg_ctx).unwrap();
        assert_eq!(
            fixed,
            "# Feature: Eating\n\n#### Examples:\n\n    | start | eat | left |\n    | ----- | --- | ---- |\n\n```\na note about the data\n```\n\n## Scenario: Other\n\n```\n  unrelated indented code\n```\n"
        );

        let fixed_ctx = LintContext::new(&fixed, crate::config::MarkdownFlavor::MDG, None);
        assert!(
            rule.check(&fixed_ctx).unwrap().is_empty(),
            "MDG check must have nothing left to report after its own fix"
        );
        assert_eq!(rule.fix(&fixed_ctx).unwrap(), fixed, "MDG fix should be idempotent");

        // Standard has no Gherkin tables, so the whole block is code there.
        let standard_ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let standard_reported: Vec<usize> = rule.check(&standard_ctx).unwrap().iter().map(|w| w.line).collect();
        assert_eq!(standard_reported, vec![5, 12]);
        assert!(rule.fix(&standard_ctx).unwrap().contains("```\n| start | eat | left |"));
    }

    #[test]
    fn test_mdg_repairs_unclosed_fence_under_indented_style() {
        // MDG does not adopt the configured `indented` style, but closing an
        // unclosed fence is a repair rather than a conversion: `check` reports
        // it before any style is resolved, so `fix` has to resolve it too.
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Indented);
        let content = "# Feature: Payloads\n\n```json\n{\"ok\": true}\n";

        let mdg_ctx = LintContext::new(content, crate::config::MarkdownFlavor::MDG, None);
        let warnings = rule.check(&mdg_ctx).unwrap();
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].message.contains("never closed"));

        let fixed = rule.fix(&mdg_ctx).unwrap();
        assert_eq!(fixed, "# Feature: Payloads\n\n```json\n{\"ok\": true}\n```\n");

        let fixed_ctx = LintContext::new(&fixed, crate::config::MarkdownFlavor::MDG, None);
        assert!(rule.check(&fixed_ctx).unwrap().is_empty());

        // Standard also preserves the tagged fence because conversion would
        // discard its info string, while still repairing the missing closer.
        let standard_ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        assert_eq!(rule.fix(&standard_ctx).unwrap(), fixed);
    }

    #[test]
    fn test_mdg_tab_indented_table_is_not_code() {
        // Gherkin matches table rows on `\s`, so two tabs — or a space and a
        // tab — indent a table just as two spaces do, even though both expand
        // past the 4-column indented-code threshold.
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Fenced);
        for indent in ["\t\t", " \t"] {
            let content = format!(
                "# Feature: Eating\n\n#### Examples:\n\n{indent}| start | eat |\n{indent}| ----- | --- |\n\n## Scenario: Other\n\n      code here\n"
            );

            let mdg_ctx = LintContext::new(&content, crate::config::MarkdownFlavor::MDG, None);
            let reported: Vec<usize> = rule.check(&mdg_ctx).unwrap().iter().map(|w| w.line).collect();
            assert_eq!(reported, vec![10], "tab-indented rows are a table, not code");

            let fixed = rule.fix(&mdg_ctx).unwrap();
            assert!(
                fixed.contains(&format!("{indent}| start | eat |\n{indent}| ----- | --- |")),
                "MDG must leave the tab-indented table alone: {fixed:?}"
            );

            let standard_ctx = LintContext::new(&content, crate::config::MarkdownFlavor::Standard, None);
            let standard_reported: Vec<usize> = rule.check(&standard_ctx).unwrap().iter().map(|w| w.line).collect();
            assert_eq!(standard_reported, vec![5, 10]);
        }
    }

    #[test]
    fn test_from_config_records_whether_style_was_configured() {
        // The MDG override applies either way, but the warning is only for a
        // style the user actually asked for, so a configured style has to be
        // told apart from a defaulted one.
        use crate::config::Config;
        use std::collections::BTreeMap;

        let mut values = BTreeMap::new();
        values.insert("style".to_string(), toml::Value::String("indented".to_string()));
        let mut config = Config::default();
        config.rules.insert(
            "MD046".to_string(),
            crate::config::RuleConfig { severity: None, values },
        );

        let configured = MD046CodeBlockStyle::from_config(&config);
        let configured = configured.as_any().downcast_ref::<MD046CodeBlockStyle>().unwrap();
        assert_eq!(configured.config.style, CodeBlockStyle::Indented);
        assert!(configured.style_explicit);

        let defaulted = MD046CodeBlockStyle::from_config(&Config::default());
        let defaulted = defaulted.as_any().downcast_ref::<MD046CodeBlockStyle>().unwrap();
        assert!(!defaulted.style_explicit);

        // The override does not depend on the warning: a defaulted `indented`
        // is enforced as fenced just the same.
        let indented = MD046CodeBlockStyle::from_config_struct(MD046Config {
            style: CodeBlockStyle::Indented,
        });
        let content = "# Feature: F\n\nText.\n\n      code here\n";
        let mdg_ctx = LintContext::new(content, crate::config::MarkdownFlavor::MDG, None);
        assert!(indented.fix(&mdg_ctx).unwrap().contains("```\n  code here\n```"));
    }

    #[test]
    fn test_mdg_indented_style_keeps_tables_out_of_code() {
        // Enforcing fenced does not widen what MDG counts as code: a
        // Data/Examples table is still not an indented code block.
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Indented);
        let content = "# Feature: Eating\n\n#### Examples:\n\n    | start | eat | left |\n    | ----- | --- | ---- |\n";

        let mdg_ctx = LintContext::new(content, crate::config::MarkdownFlavor::MDG, None);
        assert!(rule.check(&mdg_ctx).unwrap().is_empty());
        assert_eq!(rule.fix(&mdg_ctx).unwrap(), content);

        // Standard has no Gherkin tables, so the rows are code — and `indented`
        // is honoured there, so they are already in the requested form.
        let standard_ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        assert!(rule.check(&standard_ctx).unwrap().is_empty());
        assert_eq!(rule.fix(&standard_ctx).unwrap(), content);
    }

    /// Each style warning carries the edit `fix()` makes to its own block, so
    /// applying every warning's fix gives `fix()`'s document, and applying one
    /// leaves the other blocks alone.
    #[test]
    fn test_style_warnings_carry_their_block_fix() {
        let cases = [
            (
                CodeBlockStyle::Fenced,
                "# T\n\n    one\n\n    still one\n\nText\n\n    two\n",
                "# T\n\n```\none\n\nstill one\n```\n\nText\n\n```\ntwo\n```\n",
            ),
            (
                CodeBlockStyle::Indented,
                "# T\n\n```\none\n```\n\nText\n\n~~~\ntwo\n~~~\n",
                "# T\n\n    one\n\nText\n\n    two\n",
            ),
            // A complete fence indented into a code block is dedented.
            (
                CodeBlockStyle::Fenced,
                "# T\n\n    ```bash\n    ls\n    ```\n",
                "# T\n\n```bash\nls\n```\n",
            ),
            // No trailing newline.
            (CodeBlockStyle::Fenced, "# T\n\n    code", "# T\n\n```\ncode\n```"),
        ];
        for (style, content, expected) in cases {
            let rule = MD046CodeBlockStyle::new(style);
            for newline in ["\n", "\r\n"] {
                let content = content.replace('\n', newline);
                let expected = expected.replace('\n', newline);
                let ctx = LintContext::new(&content, crate::config::MarkdownFlavor::Standard, None);
                assert_eq!(rule.fix(&ctx).unwrap(), expected, "{content:?}");
                let warnings = rule.check(&ctx).unwrap();
                assert!(!warnings.is_empty(), "{content:?}");
                for warning in &warnings {
                    let fix = warning
                        .fix
                        .as_ref()
                        .unwrap_or_else(|| panic!("{content:?}: {warning:?}"));
                    let fix_line = content[..fix.range.start].matches('\n').count() + 1;
                    assert_eq!(
                        fix_line, warning.line,
                        "a warning's fix starts at its block: {content:?}"
                    );
                }
                let edited = crate::utils::fix_utils::apply_warning_fixes(&content, &warnings).unwrap();
                assert_eq!(edited, expected, "{content:?}");

                // One block's fix leaves every other block as it was.
                let first = crate::utils::fix_utils::apply_warning_fixes(&content, &warnings[..1]).unwrap();
                let first_ctx = LintContext::new(&first, crate::config::MarkdownFlavor::Standard, None);
                assert_eq!(
                    rule.check(&first_ctx).unwrap().len(),
                    warnings.len() - 1,
                    "{content:?} -> {first:?}"
                );
            }
        }
    }

    /// A block `fix()` leaves as it is gets a warning without a fix.
    #[test]
    fn test_style_warning_without_a_fix_where_fix_keeps_the_block() {
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Fenced);
        // Fence markers in a block that is not a complete fence: fencing it
        // would nest fences, so the block stays indented.
        let content = "# T\n\n    ```\n    code\n";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        assert_eq!(rule.fix(&ctx).unwrap(), content);
        let warnings = rule.check(&ctx).unwrap();
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert!(warnings[0].fix.is_none(), "{warnings:?}");
    }

    #[test]
    fn literal_code_blocks_are_preserved_beside_real_style_fixes() {
        for (style, value, adjacent, target) in [
            (
                CodeBlockStyle::Fenced,
                "first\n\n    inner\n\nlast",
                "    Adjacent",
                "```\nAdjacent\n```",
            ),
            (
                CodeBlockStyle::Indented,
                "first\n\n~~~\ninner\n~~~\n\nlast",
                "~~~\nAdjacent\n~~~",
                "    Adjacent",
            ),
        ] {
            let rule = MD046CodeBlockStyle::new(style);
            for (flavor, code) in [
                (
                    crate::config::MarkdownFlavor::Standard,
                    format!("{{% set unused=\"{value}\" %}}{{{{ unused|length }}}}"),
                ),
                (
                    crate::config::MarkdownFlavor::Hugo,
                    format!("{{{{< note title=`{value}` >}}}}"),
                ),
            ] {
                for ending in ["\n", "\r\n"] {
                    let source = format!("{code}\n\n{adjacent}\n").replace('\n', ending);
                    let expected = format!("{code}\n\n{target}\n").replace('\n', ending);
                    let ctx = LintContext::new(&source, flavor, None);
                    let warnings = rule.check(&ctx).unwrap();
                    assert_eq!(warnings.len(), 1, "{source}");
                    assert!(warnings[0].fix.is_some());
                    assert_eq!(
                        crate::utils::fix_utils::apply_warning_fixes(&source, &warnings).unwrap(),
                        expected
                    );
                    assert_eq!(rule.fix(&ctx).unwrap(), expected);
                }
            }
        }
    }

    #[test]
    fn literal_block_styles_do_not_choose_visible_code_style() {
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Consistent);
        for (value, adjacent) in [
            ("first\n\n~~~\nFake\n~~~\n\n~~~\nOther\n~~~\n\nlast", "    Adjacent"),
            ("first\n\n    Fake\n\nText\n\n    Other\n\nlast", "~~~\nAdjacent\n~~~"),
        ] {
            let source = format!("{{% set unused=\"{value}\" %}}{{{{ unused|length }}}}\n\n{adjacent}\n");
            let ctx = LintContext::new(&source, crate::config::MarkdownFlavor::Standard, None);
            assert!(rule.check(&ctx).unwrap().is_empty(), "{source}");
            assert_eq!(rule.fix(&ctx).unwrap(), source);
        }
    }

    #[test]
    fn literal_unclosed_fences_do_not_trigger_document_repair() {
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Fenced);
        for (flavor, code) in [
            (
                crate::config::MarkdownFlavor::Standard,
                "{% set unused=\"first\n\n~~~\ninner\nlast\" %}{{ unused|length }}",
            ),
            (
                crate::config::MarkdownFlavor::Hugo,
                "{{< note title=`first\n\n~~~\ninner\nlast` >}}",
            ),
        ] {
            for ending in ["\n", "\r\n"] {
                let source = format!("{code}\n\nVisible.\n").replace('\n', ending);
                let ctx = LintContext::new(&source, flavor, None);
                assert!(rule.check(&ctx).unwrap().is_empty());
                assert_eq!(rule.fix(&ctx).unwrap(), source);
            }
        }
    }

    #[test]
    fn real_indented_template_blocks_are_not_partially_converted() {
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Fenced);
        let title = "    {% set unused=\"first\n    last\" %}{{ unused|length }}";
        let source = format!("{title}\n\nParagraph.\n\n    Adjacent\n");
        let expected = format!("{title}\n\nParagraph.\n\n```\nAdjacent\n```\n");
        let ctx = LintContext::new(&source, crate::config::MarkdownFlavor::Standard, None);
        let warnings = rule.check(&ctx).unwrap();
        assert_eq!(warnings.len(), 2);
        assert!(warnings[0].fix.is_none());
        assert!(warnings[1].fix.is_some());
        assert_eq!(
            crate::utils::fix_utils::apply_warning_fixes(&source, &warnings).unwrap(),
            expected
        );
        assert_eq!(rule.fix(&ctx).unwrap(), expected);
    }

    #[test]
    fn real_fenced_template_blocks_are_not_partially_converted() {
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Indented);
        let title = "~~~\n{% set unused=\"first\nlast\" %}{{ unused|length }}\n~~~";
        let source = format!("{title}\n\nParagraph.\n\n~~~\nAdjacent\n~~~\n");
        let expected = format!("{title}\n\nParagraph.\n\n    Adjacent\n");
        let ctx = LintContext::new(&source, crate::config::MarkdownFlavor::Standard, None);
        let warnings = rule.check(&ctx).unwrap();
        assert_eq!(warnings.len(), 2);
        assert!(warnings[0].fix.is_none());
        assert!(warnings[1].fix.is_some());
        assert_eq!(
            crate::utils::fix_utils::apply_warning_fixes(&source, &warnings).unwrap(),
            expected
        );
        assert_eq!(rule.fix(&ctx).unwrap(), expected);
    }

    #[test]
    fn real_single_line_template_code_blocks_remain_convertible() {
        for (style, source, expected) in [
            (CodeBlockStyle::Fenced, "    {{ title }}\n", "```\n{{ title }}\n```\n"),
            (CodeBlockStyle::Indented, "~~~\n{{ title }}\n~~~\n", "    {{ title }}\n"),
        ] {
            let rule = MD046CodeBlockStyle::new(style);
            let ctx = LintContext::new(source, crate::config::MarkdownFlavor::Standard, None);
            assert_eq!(rule.check(&ctx).unwrap().len(), 1);
            assert!(rule.check(&ctx).unwrap()[0].fix.is_some());
            assert_eq!(rule.fix(&ctx).unwrap(), expected);
        }
    }

    #[test]
    fn mdx_literal_indentation_does_not_become_a_code_block() {
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Fenced);
        for code in [
            "export const text = `first\n\n    inner\n\nlast`\n\n{text}",
            "{`first\n\n    inner\n\nlast`}",
        ] {
            let source = format!("{code}\n\n```\nAdjacent\n```\n");
            let expected = format!("{code}\n\n```\nAdjacent\n```\n");
            let ctx = LintContext::new(&source, crate::config::MarkdownFlavor::MDX, None);
            let warnings = rule.check(&ctx).unwrap();
            assert!(warnings.is_empty());
            assert_eq!(rule.fix(&ctx).unwrap(), expected);
        }
    }

    #[test]
    fn literal_closers_keep_ambiguous_fence_suffixes_unchanged() {
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Indented);
        let suffix = "~~~\n{% set unused=\"first\n~~~\nlast\" %}{{ unused|length }}\n~~~\n";
        let source = format!("~~~\nEarlier\n~~~\n\nParagraph.\n\n{suffix}");
        let expected = format!("    Earlier\n\nParagraph.\n\n{suffix}");
        let ctx = LintContext::new(&source, crate::config::MarkdownFlavor::Standard, None);
        let warnings = rule.check(&ctx).unwrap();
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].fix.is_some());
        assert_eq!(rule.fix(&ctx).unwrap(), expected);
    }

    /// A fence line that does not match the open fence's character and length
    /// is the fence's text; the indented blocks after the fence still count.
    #[test]
    fn detect_style_counts_indented_blocks_after_a_fence_holding_other_fence_lines() {
        let head = "# T\n\nPara.\n\n    one\n\nPara.\n\n    two\n\nPara.\n\n";
        for inner in [
            "~~~\n```\n~~~\n",
            "````\n```\n````\n",
            "~~~~\n~~~\n~~~~\n",
            "```\n~~~\n```\n",
        ] {
            let content = format!("{head}{inner}");
            for flavor in crate::format_proof::ALL_FLAVORS {
                // These flavors do not resolve style by counting both forms.
                if matches!(
                    flavor,
                    crate::config::MarkdownFlavor::MDG
                        | crate::config::MarkdownFlavor::MDX
                        | crate::config::MarkdownFlavor::AzureDevOps
                ) {
                    continue;
                }
                let ctx = LintContext::new(&content, flavor, None);
                let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Consistent);
                let lines = ctx.raw_lines();
                let owned = rule.build_indent_context(&ctx, lines);
                assert_eq!(
                    rule.detect_style(&ctx, lines, &owned.borrow()),
                    Some(CodeBlockStyle::Indented),
                    "{flavor:?}: two indented blocks outnumber one fenced block in {inner:?}"
                );
                let warnings = rule.check(&ctx).unwrap();
                assert_eq!(
                    warnings
                        .iter()
                        .map(|w| (w.line, w.message.as_str()))
                        .collect::<Vec<_>>(),
                    vec![(13, "Use indented code blocks")],
                    "{flavor:?}: {inner:?}"
                );
            }
        }
    }

    #[test]
    fn detect_style_keeps_fenced_when_fences_outnumber_indented_blocks() {
        let content = "# T\n\nPara.\n\n    one\n\nPara.\n\n~~~\n```\n~~~\n\nPara.\n\n~~~\n```\n~~~\n";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let rule = MD046CodeBlockStyle::new(CodeBlockStyle::Consistent);
        let lines = ctx.raw_lines();
        let owned = rule.build_indent_context(&ctx, lines);
        assert_eq!(
            rule.detect_style(&ctx, lines, &owned.borrow()),
            Some(CodeBlockStyle::Fenced)
        );
        let warnings = rule.check(&ctx).unwrap();
        assert_eq!(
            warnings
                .iter()
                .map(|w| (w.line, w.message.as_str()))
                .collect::<Vec<_>>(),
            vec![(5, "Use fenced code blocks")]
        );
    }
}
