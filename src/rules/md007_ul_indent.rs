/// Rule MD007: Unordered list indentation
///
/// See [docs/md007.md](../../docs/md007.md) for full documentation, configuration, and examples.
use crate::lint_context::JsxElement;
use crate::rule::{LintError, LintResult, LintWarning, Rule, RuleCategory, Severity};
use crate::utils::list_fix_guard::{Allowed, drop_structure_changing_fixes, protect_literal_code};
use crate::utils::list_indent_shift::{Nesting, move_owned_lines};
use std::collections::{HashMap, HashSet};

pub mod md007_config;
use md007_config::MD007Config;

#[derive(Debug, Clone, Default)]
pub struct MD007ULIndent {
    config: MD007Config,
}

/// An open list item on the nesting stack.
struct OpenItem {
    /// Visual column of the marker, as written.
    marker_col: usize,
    ordered: bool,
    marker: Option<char>,
    /// Content column the item will have after its indent is fixed; expectation
    /// math for its children builds on it.
    content_col: usize,
    bq_depth: usize,
    /// An unordered item that inherited the ordered-ancestor exemption or was
    /// checked under the fixed-style clamp.
    chain: bool,
    /// Content column as written; containment is judged against it.
    source_content_col: usize,
    /// The marker is followed by one to four spaces and then content, so the
    /// written content column is the one CommonMark uses.
    regular: bool,
    /// The item or one of its ancestors is anchored to the written layout.
    unresolved: bool,
    /// Starts or continues an unordered list after leaving an ordered item.
    separate: bool,
    /// Marker column of the first bullet of this item's list when the item was
    /// aligned with it, otherwise the item's own marker column.
    list_col: usize,
}

impl MD007ULIndent {
    pub fn new(indent: usize) -> Self {
        Self {
            config: MD007Config {
                indent: crate::types::IndentSize::from_const(indent as u8),
                start_indented: false,
                start_indent: crate::types::IndentSize::from_const(2),
                style: md007_config::IndentStyle::TextAligned,
                style_explicit: false,  // Allow auto-detection for programmatic construction
                indent_explicit: false, // Programmatic construction uses default behavior
            },
        }
    }

    pub fn from_config_struct(config: MD007Config) -> Self {
        Self { config }
    }

    /// The config a MkDocs file is checked with: Python-Markdown nests list content
    /// only at 4-space steps, so the indent is at least 4 and the style is fixed.
    pub fn mkdocs_config(mut config: MD007Config) -> MD007Config {
        if config.indent.get() < 4 {
            config.indent = crate::types::IndentSize::from_const(4);
        }
        config.style = md007_config::IndentStyle::Fixed;
        config
    }

    /// Convert character position to visual column (accounting for tabs)
    fn char_pos_to_visual_column(content: &str, char_pos: usize) -> usize {
        let mut visual_col = 0;

        for (current_pos, ch) in content.chars().enumerate() {
            if current_pos >= char_pos {
                break;
            }
            if ch == '\t' {
                // Tab moves to next multiple of 4
                visual_col = (visual_col / 4 + 1) * 4;
            } else {
                visual_col += 1;
            }
        }
        visual_col
    }

    /// Pop list-stack entries that a content line at (`bq_depth`, `visual_indent`)
    /// has closed. An open item still contains the line only when the line stays
    /// in the item's blockquote context (or a deeper one) and begins at or past
    /// the item's content column; otherwise the item has ended. Keeping the stack
    /// accurate prevents a later list from being mistaken for a sublist of an item
    /// that already closed (which would, e.g., wrongly extend the ordered-ancestor
    /// exemption past a terminating paragraph, blockquote, or code block).
    /// Visual indentation of a line measured in the same coordinate space the
    /// stack uses for `content_col`: for a blockquoted line that is the width of
    /// the leading whitespace *after* the `>` prefix(es); for any other line it is
    /// the absolute `visual_indent`. Comparing a blockquoted line's absolute indent
    /// (which counts the `>` markers) against a blockquote-relative content column
    /// would otherwise treat in-quote content as if it had dedented out of the item.
    /// Measure the line's indentation in the coordinate space of a blockquote at the
    /// given nesting `depth`: strip exactly `depth` `>` markers (each with one optional
    /// following space or tab) and return the leading whitespace of the remainder as
    /// visual columns. At depth 0 this is the line's own visual indent.
    ///
    /// The remainder may itself begin with deeper `>` markers; the whitespace measured
    /// is whatever precedes them, so an interrupting deeper quote reports the column at
    /// which its `>` begins inside the shallower container. That lets a closed-item check
    /// compare the line against an item using the item's own quote coordinate space,
    /// avoiding any relative-vs-absolute mismatch.
    fn indent_relative_to_depth(
        ctx: &crate::lint_context::LintContext,
        line_info: &crate::lint_context::LineInfo,
        depth: usize,
    ) -> usize {
        if depth == 0 {
            return line_info.visual_indent;
        }
        // The blockquote's pre-parsed `content` has its leading whitespace stripped,
        // so it cannot report the in-quote indentation. Walk the `>` prefix(es) on the
        // raw line (mirroring the list-item indent calculation) and measure the
        // whitespace that follows, which is the indent inside the quote container.
        let line_content = line_info.content(ctx.content);
        let mut remaining = line_content;
        let mut content_start = 0;
        let mut stripped_levels = 0;
        while stripped_levels < depth {
            let trimmed = remaining.trim_start();
            if !trimmed.starts_with('>') {
                break;
            }
            content_start += remaining.len() - trimmed.len();
            content_start += 1;
            let after_gt = &trimmed[1..];
            if let Some(stripped) = after_gt.strip_prefix(' ') {
                content_start += 1;
                remaining = stripped;
            } else if let Some(stripped) = after_gt.strip_prefix('\t') {
                content_start += 1;
                remaining = stripped;
            } else {
                remaining = after_gt;
            }
            stripped_levels += 1;
        }
        let content_after_prefix = &line_content[content_start..];
        let ws_chars = content_after_prefix
            .chars()
            .take_while(|c| *c == ' ' || *c == '\t')
            .count();
        Self::char_pos_to_visual_column(content_after_prefix, ws_chars)
    }

    /// Present dependent edits as one action. Moving one list or item alone
    /// can change the ownership of a child or of the next marker.
    fn bundle_ordered_list_fixes(
        ctx: &crate::lint_context::LintContext,
        markers: HashSet<usize>,
        warnings: &mut [LintWarning],
    ) {
        if markers.is_empty() || warnings.iter().all(|warning| warning.fix.is_none()) {
            return;
        }

        debug_assert!(warnings.windows(2).all(|pair| pair[0].line <= pair[1].line));
        let moving_lines = warnings
            .iter()
            .filter(|warning| warning.fix.is_some())
            .map(|warning| warning.line - 1)
            .collect();
        let scopes = ctx.list_guard_parse().affected_list_runs(ctx, markers, &moving_lines);
        let mut scopes = scopes.into_iter().peekable();
        let mut bundle: Option<(usize, crate::rule::Fix)> = None;
        for index in 0..warnings.len() {
            let line = warnings[index].line - 1;
            while scopes.peek().is_some_and(|scope| scope.end <= line) {
                scopes.next();
                if let Some((first, fix)) = bundle.take() {
                    warnings[first].fix = Some(fix);
                }
            }
            if scopes.peek().is_some_and(|scope| scope.contains(&line))
                && let Some(mut fix) = warnings[index].fix.take()
            {
                if let Some((_, combined)) = &mut bundle {
                    let owned = std::mem::take(&mut fix.additional_edits);
                    combined.additional_edits.push(fix);
                    combined.additional_edits.extend(owned);
                } else {
                    bundle = Some((index, fix));
                }
            }
        }
        if let Some((first, fix)) = bundle {
            warnings[first].fix = Some(fix);
        }
    }

    /// Whether the item's marker is preceded by no tab and followed by one to
    /// four spaces and then content, so the written marker and content columns
    /// equal the ones CommonMark uses to decide what the item contains (tabs,
    /// wider padding, a bare marker and a blank-start item do not qualify).
    fn is_regular_item(line: &str, item: crate::lint_context::ParsedListItem<'_>) -> bool {
        let marker_end = item.marker_column() + item.marker().chars().count();
        let spacing = item.content_column().saturating_sub(marker_end);
        let mut after_marker = line.chars().skip(marker_end);
        (1..=4).contains(&spacing)
            && line.chars().take(item.marker_column()).all(|c| c != '\t')
            && after_marker.by_ref().take(spacing).all(|c| c == ' ')
            && after_marker.any(|c| !c.is_whitespace())
    }

    fn terminate_closed_items(
        ctx: &crate::lint_context::LintContext,
        line_info: &crate::lint_context::LineInfo,
        list_stack: &mut Vec<OpenItem>,
        line_bq_depth: usize,
    ) {
        // JSX tags and expressions can hold or precede the children of an item, so
        // which items they close is judged by the layout as written.
        let as_written = line_info.is_mdx_flow;
        while let Some(&OpenItem {
            content_col,
            source_content_col,
            bq_depth: item_bq_depth,
            ..
        }) = list_stack.last()
        {
            let content_col = if as_written { source_content_col } else { content_col };
            let closed = match item_bq_depth.cmp(&line_bq_depth) {
                // The line has exited a deeper blockquote the item lived in.
                std::cmp::Ordering::Greater => true,
                // The line is in the same or a deeper blockquote than the item.
                // Measure the line's indent in the item's own quote coordinate space
                // and close the item when the line begins left of the item's content.
                // For a same-depth line this is the in-container indent; for a deeper
                // interrupting quote it is the column where that quote's `>` begins
                // inside the item's container, so a `> > quote` left of the item's
                // content (e.g. interrupting `> 1. ordered`) closes it, while a quote
                // indented into the item's content keeps it open.
                std::cmp::Ordering::Equal | std::cmp::Ordering::Less => {
                    content_col > Self::indent_relative_to_depth(ctx, line_info, item_bq_depth)
                }
            };
            if closed {
                list_stack.pop();
            } else {
                break;
            }
        }
    }

    /// Fixed indentation includes the configured offset of the outermost list.
    fn fixed_indent(&self, nesting_level: usize, start_indent: usize) -> usize {
        start_indent + nesting_level * self.config.indent.get() as usize
    }

    /// Calculate expected indentation for a list item.
    ///
    /// This uses per-parent logic rather than document-wide style selection:
    /// - When parent is **ordered**: align with parent's text (handles variable-width markers)
    /// - When parent is **unordered**: use configured indent (fixed-width markers)
    ///
    /// If user explicitly sets `style`, that choice is respected uniformly.
    /// "Do What I Mean" behavior: if user sets `indent` but not `style`, use fixed style.
    fn calculate_expected_indent(
        &self,
        nesting_level: usize,
        parent_info: Option<(bool, usize)>, // (is_ordered, content_visual_col)
        start_indent: usize,
    ) -> usize {
        if nesting_level == 0 {
            return start_indent;
        }

        // If user explicitly set style, respect their choice uniformly
        if self.config.style_explicit {
            return match self.config.style {
                md007_config::IndentStyle::Fixed => self.fixed_indent(nesting_level, start_indent),
                md007_config::IndentStyle::TextAligned => {
                    parent_info.map_or(start_indent + nesting_level * 2, |(_, content_col)| content_col)
                }
            };
        }

        // "Do What I Mean": if indent is explicitly set (but style is not), use fixed style
        // This is the expected behavior when users configure `indent = 4` - they want 4-space increments
        if self.config.indent_explicit {
            match parent_info {
                Some((true, parent_content_col)) => {
                    // Parent is ordered: return text-aligned as primary expected value.
                    // The caller also accepts the fixed indent as an alternative.
                    return parent_content_col;
                }
                _ => {
                    // Parent is unordered or no parent: use fixed indent
                    return self.fixed_indent(nesting_level, start_indent);
                }
            }
        }

        // Smart default: per-parent type decision
        match parent_info {
            Some((true, parent_content_col)) => {
                // Parent is ordered: align with parent's text position
                // This handles variable-width markers ("1." vs "10." vs "100.")
                parent_content_col
            }
            Some((false, parent_content_col)) => {
                // Parent is unordered: check if it's at the expected fixed position
                // If yes, continue with fixed style (for pure unordered lists)
                // If no, parent is offset (e.g., inside ordered list), use text-aligned
                let parent_level = nesting_level.saturating_sub(1);
                let expected_parent_marker = self.fixed_indent(parent_level, start_indent);
                // Parent's marker column is content column minus marker width (2 for "- ")
                let parent_marker_col = parent_content_col.saturating_sub(2);

                if parent_marker_col == expected_parent_marker {
                    // Parent is at expected fixed position, continue with fixed style
                    self.fixed_indent(nesting_level, start_indent)
                } else {
                    // Parent is offset, use text-aligned
                    parent_content_col
                }
            }
            None => {
                // No parent found (shouldn't happen at nesting_level > 0)
                self.fixed_indent(nesting_level, start_indent)
            }
        }
    }
}

impl Rule for MD007ULIndent {
    fn native_format_policy(&self) -> Option<crate::format_proof::NativeFormatPolicy> {
        (self.config == Default::default()).then_some(crate::format_proof::NativeFormatPolicy::for_rule::<Self>(7))
    }

    fn name(&self) -> &'static str {
        "MD007"
    }

    fn description(&self) -> &'static str {
        "Unordered list indentation"
    }

    fn check(&self, ctx: &crate::lint_context::LintContext) -> LintResult {
        // The flavor is the file's, so a MkDocs file gets the MkDocs requirements
        // even when the rule was built under another global flavor.
        if ctx.flavor == crate::config::MarkdownFlavor::MkDocs {
            let mkdocs = Self::mkdocs_config(self.config.clone());
            if mkdocs != self.config {
                return Self::from_config_struct(mkdocs).check(ctx);
            }
        }

        let mut warnings = Vec::new();
        let mut list_stack: Vec<OpenItem> = Vec::new();
        // The JSX element the line is in, and the items open around each element
        // that is open. The lists of an element are its own: the items around it are
        // not their parents, and are open again after it.
        let mut jsx_element = None;
        let mut around_jsx: Vec<(Option<JsxElement>, Vec<OpenItem>)> = Vec::new();
        let jsx_depth = |element: Option<JsxElement>| element.map_or(0, |element| element.depth);
        // Whether an element closed since the last list item.
        let mut after_jsx = false;

        // Line of each re-indented item -> (its warning, how far its content moves).
        let mut moves = HashMap::new();
        let mut affected_list_markers = HashSet::new();
        let mut separate_moves = HashMap::new();

        for (line_idx, line_info) in ctx.lines.iter().enumerate() {
            if line_info.jsx_element != jsx_element {
                let items = std::mem::take(&mut list_stack);
                let depth = jsx_depth(line_info.jsx_element);
                if depth > jsx_depth(jsx_element) {
                    around_jsx.push((jsx_element, items));
                } else {
                    // Elements at this depth or deeper have closed, but for the line's own.
                    while around_jsx
                        .pop_if(|(element, _)| *element != line_info.jsx_element && jsx_depth(*element) >= depth)
                        .is_some()
                    {}
                    if let Some((_, items)) = around_jsx.pop_if(|(element, _)| *element == line_info.jsx_element) {
                        list_stack = items;
                    }
                    after_jsx = true;
                }
                jsx_element = line_info.jsx_element;
            }

            let parsed_list_item = ctx.list_item_on_line(line_idx + 1);
            // Skip if this line is in a code block, front matter, or mkdocstrings
            let is_skipped_region = |info: &crate::lint_context::LineInfo| {
                info.in_code_block || info.in_front_matter || info.in_mkdocstrings || info.in_footnote_definition
            };
            // Exception: a fenced code block can open on a list-marker line
            // (e.g. "- ```"). Such a line is flagged `in_code_block` but is
            // genuinely a list item, so it must fall through to the list-item
            // handling below to be pushed onto the ancestor stack; otherwise its
            // descendants resolve one nesting level too shallow and get wrongly
            // flagged (and "fixed") as over-indented. The line must ITSELF open a
            // backtick/tilde fence: a list-like line interior to a code construct
            // that pulldown-cmark does not parse (e.g. an Azure `:::` block) is also
            // `in_code_block` with a `list_item`, but it is opaque code, not a list
            // item, so it stays skipped. The other skipped regions (front matter,
            // mkdocstrings, footnote definitions) genuinely contain their list
            // items, so those are still skipped.
            let opens_fence_on_marker_line = parsed_list_item
                .and_then(|item| line_info.content(ctx.content).get(item.content_column()..))
                .is_some_and(|after_marker| {
                    let after_marker = after_marker.trim_start();
                    after_marker.starts_with("```") || after_marker.starts_with("~~~")
                });
            let fence_opening_marker_line = opens_fence_on_marker_line
                && line_info.in_code_block
                && !line_info.in_front_matter
                && !line_info.in_mkdocstrings
                && !line_info.in_footnote_definition;
            if is_skipped_region(line_info) && !fence_opening_marker_line {
                // The opening line of such a region (e.g. an unindented code fence)
                // breaks out of any open list just like a paragraph would, so the
                // stale list stack must be cleared even though the region's lines
                // are otherwise skipped. Interior lines (code contents, etc.) are
                // immaterial: only act on the region's first non-blank line, using
                // its indentation to decide which items it closed.
                let region_start = line_idx == 0 || !is_skipped_region(&ctx.lines[line_idx - 1]);
                if region_start && !line_info.is_blank {
                    let bq_depth = line_info.blockquote.as_ref().map_or(0, |bq| bq.nesting_level);
                    Self::terminate_closed_items(ctx, line_info, &mut list_stack, bq_depth);
                }
                continue;
            }

            // Check if this line has a list item
            if let Some(list_item) = parsed_list_item {
                // For blockquoted lists, we need to calculate indentation relative to the blockquote content
                // not the full line. This is because blockquoted lists follow the same indentation rules
                // as regular lists, just within their blockquote context.
                let (content_for_calculation, adjusted_marker_column) = if line_info.blockquote.is_some() {
                    // Find the position after ALL blockquote prefixes (handles nested > > > etc)
                    let line_content = line_info.content(ctx.content);
                    let mut remaining = line_content;
                    let mut content_start = 0;

                    loop {
                        let trimmed = remaining.trim_start();
                        if !trimmed.starts_with('>') {
                            break;
                        }
                        // Account for leading whitespace
                        content_start += remaining.len() - trimmed.len();
                        // Account for '>'
                        content_start += 1;
                        let after_gt = &trimmed[1..];
                        // Handle optional whitespace after '>' (space or tab)
                        if let Some(stripped) = after_gt.strip_prefix(' ') {
                            content_start += 1;
                            remaining = stripped;
                        } else if let Some(stripped) = after_gt.strip_prefix('\t') {
                            content_start += 1;
                            remaining = stripped;
                        } else {
                            remaining = after_gt;
                        }
                    }

                    // Extract the content after the blockquote prefix
                    let content_after_prefix = &line_content[content_start..];
                    // Adjust the marker column to be relative to the content after the prefix
                    let adjusted_col = if list_item.marker_column() >= content_start {
                        list_item.marker_column() - content_start
                    } else {
                        // This shouldn't happen, but handle it gracefully
                        list_item.marker_column()
                    };
                    (content_after_prefix.to_string(), adjusted_col)
                } else {
                    (line_info.content(ctx.content).to_string(), list_item.marker_column())
                };

                // Convert marker position to visual column
                let visual_marker_column =
                    Self::char_pos_to_visual_column(&content_for_calculation, adjusted_marker_column);

                // Calculate content visual column for text-aligned style
                let visual_content_column = if line_info.blockquote.is_some() {
                    // For blockquoted content, we already have the adjusted content
                    let adjusted_content_col =
                        if list_item.content_column() >= (line_info.byte_len - content_for_calculation.len()) {
                            list_item.content_column() - (line_info.byte_len - content_for_calculation.len())
                        } else {
                            list_item.content_column()
                        };
                    Self::char_pos_to_visual_column(&content_for_calculation, adjusted_content_col)
                } else {
                    Self::char_pos_to_visual_column(line_info.content(ctx.content), list_item.content_column())
                };

                // For nesting detection, treat 1-space indent as if it's at column 0
                // because 1 space is insufficient to establish a nesting relationship
                // UNLESS the user has explicitly configured indent=1, in which case 1 space IS valid nesting
                let visual_marker_for_nesting = if visual_marker_column == 1 && self.config.indent.get() != 1 {
                    0
                } else {
                    visual_marker_column
                };

                // Determine blockquote depth for this line
                let bq_depth = line_info.blockquote.as_ref().map_or(0, |bq| bq.nesting_level);

                // The first item of a list in a JSX element has no parent there.
                if ctx.jsx_list_root(line_idx + 1) == Some(line_idx + 1) {
                    list_stack.retain(|item| item.bq_depth != bq_depth);
                }

                // Clean up stack - remove items at same or deeper indentation,
                // but only consider items at the same blockquote depth
                // Column of the first bullet of the list the item left last belongs to,
                // when that item is a sibling bullet reported without a fix: this
                // bullet then continues its list.
                let marker = list_item.marker_char();
                let mut unfixed_sibling_col = None;
                while let Some(top) = list_stack.last() {
                    let (indent, item_bq_depth) = (top.marker_col, top.bq_depth);
                    if item_bq_depth == bq_depth && indent >= visual_marker_for_nesting {
                        unfixed_sibling_col =
                            (top.unresolved && top.separate && top.marker == marker).then_some(top.list_col);
                        list_stack.pop();
                    } else if item_bq_depth > bq_depth {
                        // Pop items from deeper blockquote contexts that we've left
                        list_stack.pop();
                    } else {
                        break;
                    }
                }

                // The loop above only reconciles items at the same (or deeper)
                // blockquote depth. A list item that enters a deeper blockquote than an
                // ancestor (e.g. `> > - item` after `> 1. ordered`, or `> - item` after
                // a top-level `1. ordered`) starts a separate container when that quote
                // begins left of the ancestor's content. Measured in the ancestor's own
                // quote coordinate space, the deeper quote's marker is then to the left
                // of the ancestor's content column, so the ancestor is closed. Pop it
                // here, otherwise a closed ordered ancestor would linger and wrongly
                // extend its exemption to a later, separately indented unordered list.
                // A deeper quote indented into the ancestor's content is part of that
                // item and keeps it open. Same-depth nesting and items already inside a
                // blockquote are left to the loop above and the exemption check below.
                while let Some(top) = list_stack.last() {
                    if top.bq_depth < bq_depth
                        && top.content_col > Self::indent_relative_to_depth(ctx, line_info, top.bq_depth)
                    {
                        list_stack.pop();
                    } else {
                        break;
                    }
                }

                // After an element, a marker left of an open item's content is not in
                // that item: its list follows it.
                if std::mem::take(&mut after_jsx) {
                    while list_stack.last().is_some_and(|top| {
                        top.bq_depth == bq_depth && top.regular && top.source_content_col > visual_marker_column
                    }) {
                        list_stack.pop();
                    }
                }

                // For ordered list items, just track them in the stack
                if list_item.is_ordered() {
                    // For ordered lists, we don't check indentation but we need to track for text-aligned children
                    // Use the actual positions since we don't enforce indentation for ordered lists
                    list_stack.push(OpenItem {
                        marker_col: visual_marker_column,
                        ordered: true,
                        marker,
                        content_col: visual_content_column,
                        bq_depth,
                        chain: false,
                        source_content_col: visual_content_column,
                        regular: Self::is_regular_item(line_info.content(ctx.content), list_item),
                        unresolved: false,
                        separate: false,
                        list_col: visual_marker_column,
                    });
                    continue;
                }

                // At this point, we know this is an unordered list item.
                //
                // markdownlint applies MD007 to a sublist only if its parent lists
                // are all also unordered. An unordered item that is genuinely nested
                // under an ordered ancestor is therefore exempt from the indentation
                // check, at any depth. Two conditions must both hold:
                //
                //   1. threshold: an ordered ancestor at this blockquote depth has its
                //      content column at or left of this bullet's marker, so the bullet
                //      is indented far enough to be that ordered item's sublist. A
                //      bullet indented less than the ordered content column is a new
                //      top-level list, which markdownlint still checks.
                //   2. chain: the nearest same-depth ancestor is itself ordered, or is
                //      an unordered item that already inherited the exemption. This
                //      stops the exemption from leaking past a non-nested unordered
                //      parent to its children. For `100. ordered` / `   - parent` /
                //      `     - child`, the parent is left of the ordered content column
                //      (not nested, not exempt), so the child resolves against the real
                //      unordered layout and is still checked.
                //
                // The MkDocs flavor is excluded: it deliberately enforces
                // Python-Markdown's stricter continuation indent under ordered parents
                // (insufficient indent there is a real rendering bug, not a style nit).
                let threshold_ok = list_stack
                    .iter()
                    .any(|item| item.bq_depth == bq_depth && item.ordered && item.content_col <= visual_marker_column);
                // The marker-based cleanup above keeps a list item whose marker sits
                // between the previous item's marker and its content column, even
                // though per CommonMark such an item is the previous one's sibling,
                // not its child. Pop every trailing item whose source content column
                // this marker sits left of, so the bullet is judged against the list
                // it actually belongs to. Ordered items qualify only when both they
                // and the bullet are regular, i.e. their written content column is
                // the one CommonMark uses. Under an explicit fixed style, any item
                // qualifies once some ordered ancestor contains the bullet, which
                // keeps the clamp from resolving against a parent that is too deep.
                let explicit_fixed =
                    self.config.style_explicit && self.config.style == md007_config::IndentStyle::Fixed;
                let bullet_regular = Self::is_regular_item(line_info.content(ctx.content), list_item);
                // Content column of the nearest ordered item this bullet sits left of.
                let mut popped_ordered_content_col = None;
                if ctx.flavor != crate::config::MarkdownFlavor::MkDocs {
                    while let Some(top) = list_stack.last() {
                        // Once an ordered item has been left, a regular ancestor whose
                        // content also starts right of the bullet does not contain it either.
                        let sibling_of_ordered = bullet_regular
                            && top.regular
                            && (top.ordered || top.unresolved || top.separate || popped_ordered_content_col.is_some());
                        if top.bq_depth == bq_depth
                            && top.source_content_col > visual_marker_column
                            && (sibling_of_ordered || (threshold_ok && explicit_fixed))
                        {
                            if sibling_of_ordered && top.ordered && popped_ordered_content_col.is_none() {
                                popped_ordered_content_col = Some(top.source_content_col);
                            }
                            unfixed_sibling_col =
                                (top.unresolved && top.separate && top.marker == marker).then_some(top.list_col);
                            list_stack.pop();
                        } else {
                            break;
                        }
                    }
                }
                let chain_ok = list_stack
                    .iter()
                    .rev()
                    .find(|item| item.bq_depth == bq_depth)
                    .is_some_and(|item| item.ordered || item.chain);
                let ordered_chain = ctx.flavor != crate::config::MarkdownFlavor::MkDocs && threshold_ok && chain_ok;
                // An explicit style = "fixed" opts out of the exemption: the item is
                // checked against the fixed expectation, clamped below to the parent's
                // content column. The clamp is what makes checking safe here: a bullet
                // left of its parent's content column leaves the item, so an unclamped
                // fixed expectation would let the fix restructure the document.
                let clamp_to_parent = ordered_chain && explicit_fixed;
                if ordered_chain && !clamp_to_parent {
                    list_stack.push(OpenItem {
                        marker_col: visual_marker_column,
                        ordered: false,
                        marker,
                        content_col: visual_content_column,
                        bq_depth,
                        chain: true,
                        source_content_col: visual_content_column,
                        regular: bullet_regular,
                        unresolved: false,
                        separate: false,
                        list_col: visual_marker_column,
                    });
                    continue;
                }

                let disabled = ctx.is_rule_disabled(self.name(), line_idx + 1);
                if popped_ordered_content_col.is_some() || clamp_to_parent || disabled {
                    affected_list_markers.insert(line_idx);
                }

                // Count only items at the same blockquote depth for nesting level
                let nesting_level = list_stack.iter().filter(|item| item.bq_depth == bq_depth).count();

                // Get parent info for per-parent calculation (only from same blockquote depth)
                let parent = list_stack.iter().rev().find(|item| item.bq_depth == bq_depth);
                let parent_info = parent.map(|item| (item.ordered, item.content_col));
                let parent_unresolved = parent.is_some_and(|item| item.unresolved);
                // Where the parent's marker stands once its own indent is fixed.
                let parent_marker_col = parent.map_or(0, |item| {
                    item.content_col
                        .saturating_sub(item.source_content_col.saturating_sub(item.marker_col))
                });

                // MD007 only indents unordered roots. An ordered root owns its own
                // position, so its descendants must not receive the bullet-root offset.
                let ordered_root = list_stack
                    .iter()
                    .find(|item| item.bq_depth == bq_depth)
                    .is_some_and(|item| item.ordered);
                // A list inside a JSX element starts where its first item stands: the
                // component's content column is its author's, not the margin's.
                let jsx_start = ctx.jsx_list_root(line_idx + 1).and_then(|root| {
                    let root_item = ctx.list_item_on_line(root)?;
                    Some(
                        Self::char_pos_to_visual_column(
                            ctx.lines.get(root - 1)?.content(ctx.content),
                            root_item.marker_column(),
                        )
                        .saturating_sub(ctx.jsx_list_quote_prefix_width(root)),
                    )
                });
                let start_indent = match jsx_start {
                    Some(column) if !ordered_root => column,
                    _ if self.config.start_indented && !ordered_root => self.config.start_indent.get() as usize,
                    _ => 0,
                };
                // Where a child of the ordered item just left would start: the ordered
                // item was a root when nothing remains open, so no start indent applies.
                let child_start = if list_stack.iter().any(|item| item.bq_depth == bq_depth) {
                    start_indent
                } else {
                    0
                };
                // Text-aligned expectations already inherit the parent's offset.
                let mut expected_indent = self.calculate_expected_indent(nesting_level, parent_info, start_indent);

                // A sibling reported without a fix stays where it was written, so its
                // children are judged against that column rather than a fixed grid:
                // one configured indent step right of its marker when `indent` is set
                // without a style, otherwise aligned with its content.
                if parent_unresolved && let Some((_, parent_content_col)) = parent_info {
                    expected_indent = if self.config.indent_explicit && !self.config.style_explicit {
                        (parent_marker_col + self.config.indent.get() as usize).max(parent_content_col)
                    } else {
                        parent_content_col
                    };
                }

                // Clamp the fixed expectation to the parent's content column. The
                // floor cascades: a fixed child stores its corrected content column
                // on the stack, so a grandchild's floor is measured from where the
                // fix puts the child, not from the source.
                if clamp_to_parent && let Some((_, parent_content_col)) = parent_info {
                    expected_indent = expected_indent.max(parent_content_col);
                }

                // A later bullet of a list whose first bullet was reported without a
                // fix: that list stays where it was written, so anything but the
                // separate-list column is aligned with the first bullet. Moving this
                // bullet alone would leave the list ragged.
                let sibling_col = unfixed_sibling_col.filter(|_| {
                    popped_ordered_content_col.is_none()
                        && (explicit_fixed || visual_marker_column != expected_indent)
                        && parent.is_none_or(|item| item.source_content_col <= visual_marker_column)
                });
                if let Some(col) = sibling_col {
                    expected_indent = col;
                }

                // When indent is explicitly set and parent is ordered, also accept
                // the fixed indent value (start_indent + nesting_level * indent). This lets users
                // choose either text-aligned or their configured indent under ordered lists.
                // Not under the clamp: there the fixed value can sit left of the
                // parent's content column, and suggesting it would detach the item.
                let also_acceptable = if !clamp_to_parent
                    && sibling_col.is_none()
                    && self.config.indent_explicit
                    && parent_info.is_some_and(|(is_ordered, _)| is_ordered)
                {
                    Some(self.fixed_indent(nesting_level, start_indent))
                } else {
                    None
                };

                // MkDocs (Python-Markdown) uses 4-space-tab continuation for list items.
                // Under an ordered list item, Python-Markdown requires at least
                // marker_column + 4 spaces for continuation content to be recognized.
                if ctx.flavor == crate::config::MarkdownFlavor::MkDocs
                    && let Some(ordered_parent) = list_stack
                        .iter()
                        .rev()
                        .find(|item| item.bq_depth == bq_depth && item.ordered)
                {
                    expected_indent = expected_indent.max(ordered_parent.marker_col + 4);
                }

                // A bullet left of the content column of the ordered item before it
                // starts a separate list, and moving it to the item's content column
                // would turn it into a child instead. Which of the two the author
                // meant is not knowable, so report both targets and offer no fix.
                if let Some(nest_col) = popped_ordered_content_col
                    && !explicit_fixed
                    && visual_marker_column != expected_indent
                {
                    let parent_content_col = parent_info.map_or(0, |(_, content_col)| content_col);
                    let separate_list_fits = expected_indent < nest_col
                        && expected_indent >= parent_content_col
                        && expected_indent - parent_content_col <= 3;
                    let message = if separate_list_fits {
                        format!(
                            "Expected {expected_indent} spaces for a separate list at indent depth {nesting_level}, or {nest_col} spaces to nest under the preceding ordered item, found {visual_marker_column}"
                        )
                    } else {
                        format!(
                            "Expected {nest_col} spaces to nest under the preceding ordered item, found {visual_marker_column}"
                        )
                    };
                    list_stack.push(OpenItem {
                        marker_col: visual_marker_column,
                        ordered: false,
                        marker,
                        content_col: visual_content_column,
                        bq_depth,
                        chain: false,
                        source_content_col: visual_content_column,
                        regular: bullet_regular,
                        unresolved: true,
                        separate: true,
                        list_col: visual_marker_column,
                    });
                    warnings.push(LintWarning {
                        rule_name: Some(self.name().to_string()),
                        message,
                        line: line_idx + 1,
                        column: 1,
                        end_line: line_idx + 1,
                        end_column: visual_marker_column + 1,
                        severity: Severity::Warning,
                        fix: None,
                    });
                    continue;
                }

                // A separate list must fit in the three columns after its parent's
                // content column and remain left of the preceding ordered item's content.
                let parent_content_col = parent_info.map_or(0, |(_, content_col)| content_col);
                let nest_only_target = popped_ordered_content_col
                    .filter(|&nest_col| {
                        explicit_fixed
                            && (expected_indent >= nest_col
                                || expected_indent < parent_content_col
                                || expected_indent - parent_content_col > 3)
                    })
                    .map(|nest_col| {
                        let target = self.fixed_indent(nesting_level + 1, child_start).max(nest_col);
                        (target - nest_col <= 3).then_some(target)
                    });
                let stays_written = nest_only_target.is_some() || disabled;

                // Add current item to stack
                // Use actual marker position for cleanup logic
                // For text-aligned children, store the EXPECTED content position after fix
                // (not the actual position) to prevent error cascade
                // When accepted via also_acceptable, use that indent for content col
                let accepted_indent = if also_acceptable.is_some_and(|alt| visual_marker_column == alt) {
                    visual_marker_column
                } else {
                    expected_indent
                };
                // Store the content column the item will have *after* its indent is
                // fixed: the corrected marker column plus this marker's actual width
                // (marker char + the spaces after it). Using the real width rather than a
                // hard-coded 2 keeps a child aligned to a parent whose marker was widened
                // by a non-default MD030 (e.g. `-   ` under `ul-multi = 3`, content column
                // 4); hard-coding 2 stored column 2 and flagged the correctly-nested child
                // as over-indented, then "fixed" it to a column where it detaches into a
                // sibling. For the common single-space marker the width is 2, so the
                // stored value is unchanged.
                let marker_width = visual_content_column.saturating_sub(visual_marker_column);
                let expected_content_visual_col = if stays_written {
                    visual_content_column
                } else {
                    accepted_indent + marker_width
                };
                // A clamped item stays part of the ordered-rooted chain: its own
                // descendants must resolve through the chain flag exactly as they
                // would have through an exempt ancestor, or they would fall back to
                // the unclamped fixed expectation and detach.
                list_stack.push(OpenItem {
                    marker_col: visual_marker_column,
                    ordered: false,
                    marker,
                    content_col: expected_content_visual_col,
                    bq_depth,
                    chain: clamp_to_parent,
                    source_content_col: visual_content_column,
                    regular: bullet_regular,
                    unresolved: stays_written || parent_unresolved || sibling_col.is_some(),
                    separate: popped_ordered_content_col.is_some() || sibling_col.is_some(),
                    list_col: sibling_col.unwrap_or(visual_marker_column),
                });

                // A top-level item (depth 0) is expected at column 0 when start_indented
                // is false. Column 0 is already correct, so skip it; any other column
                // (1, 2, or 3) is a misindented top-level list and must be flagged with
                // "Expected 0". Four or more leading spaces form an indented code block,
                // not a list, so such lines never reach here as list items.
                if !self.config.start_indented && nesting_level == 0 && visual_marker_column == 0 {
                    continue;
                }

                if visual_marker_column != expected_indent && also_acceptable != Some(visual_marker_column) {
                    // Use the fixed indent as the suggested value when the alternative was available
                    if let Some(alt) = also_acceptable {
                        expected_indent = alt;
                    }
                    // Generate fix for this list item
                    let fix = if stays_written {
                        None
                    } else {
                        let correct_indent = " ".repeat(expected_indent);

                        // Build the replacement string - need to preserve everything before the list marker
                        // For blockquoted lines, this includes the blockquote prefix
                        let replacement = if line_info.blockquote.is_some() {
                            // Count the blockquote markers
                            let mut blockquote_count = 0;
                            for ch in line_info.content(ctx.content).chars() {
                                if ch == '>' {
                                    blockquote_count += 1;
                                } else if ch != ' ' && ch != '\t' {
                                    break;
                                }
                            }
                            // Build the blockquote prefix (one '>' per level, with spaces between for nested)
                            let blockquote_prefix = if blockquote_count > 1 {
                                (0..blockquote_count)
                                    .map(|_| "> ")
                                    .collect::<String>()
                                    .trim_end()
                                    .to_string()
                            } else {
                                ">".to_string()
                            };
                            // Add correct indentation after the blockquote prefix
                            // Include one space after the blockquote marker(s) as part of the indent
                            format!("{blockquote_prefix} {correct_indent}")
                        } else {
                            correct_indent
                        };

                        // Calculate the byte positions
                        // The range should cover from start of line to the marker position
                        let start_byte = line_info.byte_offset;
                        let mut end_byte = line_info.byte_offset;

                        // Calculate where the marker starts
                        for (i, ch) in line_info.content(ctx.content).chars().enumerate() {
                            if i >= list_item.marker_column() {
                                break;
                            }
                            end_byte += ch.len_utf8();
                        }

                        Some(crate::rule::Fix::new(start_byte..end_byte, replacement))
                    };

                    warnings.push(LintWarning {
                        rule_name: Some(self.name().to_string()),
                        message: match nest_only_target {
                            Some(Some(target)) => format!(
                                "Expected {target} spaces to nest under the preceding ordered item, found {visual_marker_column}"
                            ),
                            Some(None) => format!(
                                "The MD007 configuration has no valid indent for this separate list or a nested bullet, found {visual_marker_column} spaces"
                            ),
                            None => format!(
                                "Expected {expected_indent} spaces for indent depth {nesting_level}, found {visual_marker_column}"
                            ),
                        },
                        line: line_idx + 1, // Convert to 1-indexed
                        column: 1,          // Start of line
                        end_line: line_idx + 1,
                        end_column: visual_marker_column + 1, // End of visual indentation
                        severity: Severity::Warning,
                        fix,
                    });
                    if !stays_written {
                        if popped_ordered_content_col.is_some() && explicit_fixed {
                            separate_moves.insert(line_idx + 1, expected_indent);
                        }
                        moves.insert(
                            line_idx,
                            (
                                warnings.len() - 1,
                                expected_indent as isize - visual_marker_column as isize,
                            ),
                        );
                    }
                }
            } else if !line_info.is_blank {
                // A non-blank, non-list content line that breaks out of the open
                // list terminates every list item whose content begins to its
                // right: an item's children must be indented past its content
                // column, so a line indented less cannot belong to it. Popping
                // these closed items keeps list_stack accurate, so a later list
                // is not mistaken for a sublist of one that has already ended
                // (e.g. a top-level paragraph closing an ordered list, after
                // which a separately indented bullet is a new top-level list).
                //
                // A CommonMark lazy continuation line is the exception: plain
                // paragraph text that immediately follows the item (no blank line
                // between) continues the item's open paragraph and so keeps the
                // list open. Constructs that interrupt a paragraph (ATX heading,
                // thematic break, fenced code, HTML block, HTML comment, div block)
                // end the list even without a blank line, matching markdownlint. A
                // line beginning with
                // a list marker is likewise not lazy paragraph text - it would start
                // a new list item - so it must still terminate stale ancestors (e.g.
                // a deeper bullet that pulldown-cmark treats as item content rather
                // than a sublist).
                //
                // Blockquotes need container awareness: a continuation in the *same*
                // quote (`> text` after `> 1. item`) is lazy, but newly entering a
                // quote (`> text` after a non-quoted item) interrupts the paragraph
                // and ends the list. So compare the previous line's quote depth, and
                // examine the marker on the quote-stripped content.
                let bq_depth = line_info.blockquote.as_ref().map_or(0, |bq| bq.nesting_level);
                let prev_line = line_idx.checked_sub(1).map(|i| &ctx.lines[i]);
                let prev_blank = prev_line.is_none_or(|p| p.is_blank);
                let prev_bq_depth = prev_line
                    .and_then(|p| p.blockquote.as_ref())
                    .map_or(0, |bq| bq.nesting_level);
                let same_container = prev_bq_depth == bq_depth;
                let text = line_info
                    .blockquote
                    .as_ref()
                    .map_or_else(|| line_info.content(ctx.content), |bq| bq.content.as_str());
                let trimmed = text.trim_start();
                let starts_like_list_marker = match trimmed.as_bytes().first() {
                    Some(b'-' | b'*' | b'+') => {
                        matches!(trimmed.as_bytes().get(1), Some(b' ' | b'\t'))
                    }
                    Some(c) if c.is_ascii_digit() => {
                        // CommonMark allows at most 9 digits in an ordered list marker.
                        // A longer digit run is not a marker, so the line can be lazy
                        // paragraph text rather than a list-interrupting item.
                        let after_digits = trimmed.trim_start_matches(|ch: char| ch.is_ascii_digit());
                        let num_digits = trimmed.len() - after_digits.len();
                        let mut rest = after_digits.chars();
                        (1..=9).contains(&num_digits)
                            && matches!(rest.next(), Some('.' | ')'))
                            && matches!(rest.next(), Some(' ' | '\t') | None)
                    }
                    _ => false,
                };
                // Lazy continuation only extends an OPEN paragraph. The previous line
                // must itself be paragraph text (or a list-item line whose paragraph the
                // current line continues), not a closed block such as a fenced code
                // block, heading, thematic break, HTML block/comment, div marker or JSX tag.
                // After such a block, an unindented line starts a new paragraph and
                // closes the list instead of lazily continuing it.
                let prev_is_open_paragraph = prev_line.is_some_and(|p| {
                    !p.is_blank
                        && !p.in_code_block
                        && p.heading.is_none()
                        && !p.is_horizontal_rule
                        && !p.in_html_block
                        && !p.in_html_comment
                        && !p.is_div_marker
                        && !p.is_mdx_flow
                        && p.jsx_element == line_info.jsx_element
                });
                let is_lazy_paragraph_continuation = !prev_blank
                    && prev_is_open_paragraph
                    && same_container
                    && !starts_like_list_marker
                    && line_info.heading.is_none()
                    && !line_info.is_horizontal_rule
                    && !line_info.in_code_block
                    && !line_info.in_html_block
                    && !line_info.in_html_comment
                    && !line_info.is_div_marker
                    && !ctx.is_jsx_flow_line(line_idx);
                if is_lazy_paragraph_continuation {
                    // Lazy continuation: the list stays open, leave the stack intact.
                    continue;
                }
                Self::terminate_closed_items(ctx, line_info, &mut list_stack, bq_depth);
            }
        }

        // Re-indenting a marker moves its item's content column, so the lines the
        // item owns move with it. MD007 places every marker at an absolute column,
        // so nested markers are left to their own warnings.
        move_owned_lines(ctx, &moves, Nesting::Absolute, &mut warnings);
        protect_literal_code(ctx, &mut warnings);
        Self::bundle_ordered_list_fixes(ctx, affected_list_markers, &mut warnings);
        drop_structure_changing_fixes(ctx, &mut warnings, Allowed::Nothing);
        if !separate_moves.is_empty() {
            let edited: HashSet<_> = warnings
                .iter()
                .filter_map(|warning| warning.fix.as_ref())
                .flat_map(|fix| std::iter::once(fix).chain(&fix.additional_edits))
                .map(|edit| edit.range.start)
                .collect();
            for warning in &mut warnings {
                if let Some(target) = separate_moves.get(&warning.line)
                    && !edited.contains(&ctx.lines[warning.line - 1].byte_offset)
                {
                    warning.message = format!(
                        "Moving this separate list to column {target} would require other edits to preserve its structure"
                    );
                }
            }
        }
        Ok(warnings)
    }

    fn fixes_from_diagnostics(&self) -> bool {
        true
    }

    fn fix(&self, ctx: &crate::lint_context::LintContext) -> Result<String, LintError> {
        // Get all warnings with their fixes
        let warnings = self.check(ctx)?;
        let warnings =
            crate::utils::fix_utils::filter_warnings_by_inline_config(warnings, ctx.inline_config(), self.name());

        // If no warnings, return original content
        if warnings.is_empty() {
            return Ok(ctx.content.to_string());
        }

        crate::utils::fix_utils::apply_warning_fixes(ctx.content, &warnings).map_err(LintError::InvalidInput)
    }

    /// Get the category of this rule for selective processing
    fn category(&self) -> RuleCategory {
        RuleCategory::List
    }

    /// Check if this rule should be skipped
    fn should_skip(&self, ctx: &crate::lint_context::LintContext) -> bool {
        // Fast path: check if document likely has lists
        if ctx.content.is_empty() || !ctx.likely_has_lists() {
            return true;
        }
        // Verify unordered list items actually exist
        !ctx.has_unordered_list_items()
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    crate::impl_rule_config_sections!(MD007Config);

    fn from_config(config: &crate::config::Config) -> Box<dyn Rule>
    where
        Self: Sized,
    {
        let mut rule_config = crate::rule_config_serde::load_rule_config::<MD007Config>(config);

        // Check if style and/or indent were explicitly set in the config
        if let Some(rule_cfg) = config.rules.get("MD007") {
            rule_config.style_explicit = rule_cfg.values.contains_key("style");
            rule_config.indent_explicit = rule_cfg.values.contains_key("indent");

            // Warn if both indent and text-aligned style are explicitly set
            // This combination is contradictory: indent implies fixed increments,
            // but text-aligned ignores the indent value and aligns with parent text
            if rule_config.indent_explicit
                && rule_config.style_explicit
                && rule_config.style == md007_config::IndentStyle::TextAligned
            {
                eprintln!(
                    "{} MD007: 'indent' has no effect when 'style = \"text-aligned\"'. \
                     Text-aligned style ignores indent and aligns nested items with parent text. \
                     To use fixed {} space increments, either remove 'style' or set 'style = \"fixed\"'.",
                    crate::utils::warning_label("config warning"),
                    rule_config.indent.get()
                );
            }
        }

        // MkDocs/Python-Markdown requires 4-space indentation for nested list content,
        // which `check` enforces for every MkDocs file. Warn once here when a configured
        // flavor is MkDocs and the rule config asks for something else.
        let mkdocs_configured = config.markdown_flavor() == crate::config::MarkdownFlavor::MkDocs
            || config
                .per_file_flavor
                .values()
                .any(|flavor| *flavor == crate::config::MarkdownFlavor::MkDocs);
        if mkdocs_configured {
            if rule_config.indent_explicit && rule_config.indent.get() < 4 {
                eprintln!(
                    "{} MD007: MkDocs flavor requires indent >= 4 \
                     (Python-Markdown enforces 4-space indentation). \
                     MkDocs files use indent=4 instead of indent={}.",
                    crate::utils::warning_label("config warning"),
                    rule_config.indent.get()
                );
            }
            if rule_config.style_explicit && rule_config.style == md007_config::IndentStyle::TextAligned {
                eprintln!(
                    "{} MD007: MkDocs flavor requires style=\"fixed\" \
                     (Python-Markdown uses fixed 4-space indentation). \
                     MkDocs files use style=\"fixed\" instead of style=\"text-aligned\".",
                    crate::utils::warning_label("config warning")
                );
            }
        }
        // The global flavor settles the config here, so `rumdl config` shows it.
        if config.markdown_flavor() == crate::config::MarkdownFlavor::MkDocs {
            rule_config = Self::mkdocs_config(rule_config);
        }

        Box::new(Self::from_config_struct(rule_config))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lint_context::LintContext;
    use crate::rule::Rule;
    use indoc::indoc;

    fn fix_md007(content: &str) -> String {
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        MD007ULIndent::default().fix(&ctx).unwrap()
    }

    #[test]
    fn test_fix_keeps_a_parent_paragraph_out_of_the_shifted_child() {
        // The paragraph sits below the child's content column, so it belongs to
        // the parent. Moving the child left must not let it capture the line.
        let content = "* parent\n\n    * child\n\n    Parent paragraph.\n";
        assert_eq!(fix_md007(content), "* parent\n\n  * child\n\n  Parent paragraph.\n");

        let quoted = "> * parent\n>\n>     * child\n>\n>     Parent paragraph.\n";
        assert_eq!(
            fix_md007(quoted),
            "> * parent\n>\n>   * child\n>\n>   Parent paragraph.\n"
        );
    }

    #[test]
    fn test_fix_declines_when_the_child_would_capture_a_parent_code_block() {
        // Moving the fence to the parent's content column would change the code
        // block's content, so the item is reported but left unfixed.
        let content = "* parent\n\n    * child\n\n    ```\n    code\n    ```\n";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let warnings = MD007ULIndent::default().check(&ctx).unwrap();
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].fix.is_none());
        assert_eq!(fix_md007(content), content);
    }

    #[test]
    fn test_unfixable_list_leaves_other_lists_fixable() {
        // The second list cannot be fixed, which says nothing about the first.
        let content = "* a\n   * b\n\nParagraph.\n\n* parent\n\n    * child\n\n    ```\n    code\n    ```\n";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let warnings = MD007ULIndent::default().check(&ctx).unwrap();
        assert_eq!(warnings.len(), 2, "{warnings:?}");
        assert!(warnings[0].fix.is_some(), "{warnings:?}");
        assert!(warnings[1].fix.is_none(), "{warnings:?}");
        assert_eq!(
            fix_md007(content),
            "* a\n  * b\n\nParagraph.\n\n* parent\n\n    * child\n\n    ```\n    code\n    ```\n"
        );
    }

    #[test]
    fn test_unfixable_list_leaves_a_later_list_fixable() {
        let content = "* parent\n\n    * child\n\n    ```\n    code\n    ```\n\nParagraph.\n\n* a\n   * b\n";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let warnings = MD007ULIndent::default().check(&ctx).unwrap();
        assert_eq!(warnings.len(), 2, "{warnings:?}");
        assert!(warnings[0].fix.is_none(), "{warnings:?}");
        assert!(warnings[1].fix.is_some(), "{warnings:?}");
        assert_eq!(
            fix_md007(content),
            "* parent\n\n    * child\n\n    ```\n    code\n    ```\n\nParagraph.\n\n* a\n  * b\n"
        );
    }

    #[test]
    fn test_valid_list_indent() {
        let rule = MD007ULIndent::default();
        let content = "* Item 1\n  * Item 2\n    * Item 3";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "Expected no warnings for valid indentation, but got {} warnings",
            result.len()
        );
    }

    #[test]
    fn test_invalid_list_indent() {
        let rule = MD007ULIndent::default();
        let content = "* Item 1\n   * Item 2\n      * Item 3";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert_eq!(result.len(), 2);
        assert_eq!(result[0].line, 2);
        assert_eq!(result[0].column, 1);
        assert_eq!(result[1].line, 3);
        assert_eq!(result[1].column, 1);
    }

    #[test]
    fn test_mixed_indentation() {
        let rule = MD007ULIndent::default();
        let content = "* Item 1\n  * Item 2\n   * Item 3\n  * Item 4";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].line, 3);
        assert_eq!(result[0].column, 1);
    }

    #[test]
    fn test_fix_indentation() {
        let rule = MD007ULIndent::default();
        let content = "* Item 1\n   * Item 2\n      * Item 3";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.fix(&ctx).unwrap();
        // With text-aligned style and non-cascade:
        // Item 2 aligns with Item 1's text (2 spaces)
        // Item 3 aligns with Item 2's expected text position (4 spaces)
        let expected = "* Item 1\n  * Item 2\n    * Item 3";
        assert_eq!(result, expected);
    }

    #[test]
    fn test_md007_in_yaml_code_block() {
        let rule = MD007ULIndent::default();
        let content = r#"```yaml
repos:
-   repo: https://github.com/rvben/rumdl
    rev: v0.5.0
    hooks:
    -   id: rumdl-check
```"#;
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "MD007 should not trigger inside a code block, but got warnings: {result:?}"
        );
    }

    #[test]
    fn test_blockquoted_list_indent() {
        let rule = MD007ULIndent::default();
        let content = "> * Item 1\n>   * Item 2\n>     * Item 3";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "Expected no warnings for valid blockquoted list indentation, but got {result:?}"
        );
    }

    #[test]
    fn test_blockquoted_list_invalid_indent() {
        let rule = MD007ULIndent::default();
        let content = "> * Item 1\n>    * Item 2\n>       * Item 3";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert_eq!(
            result.len(),
            2,
            "Expected 2 warnings for invalid blockquoted list indentation, got {result:?}"
        );
        assert_eq!(result[0].line, 2);
        assert_eq!(result[1].line, 3);
    }

    #[test]
    fn test_nested_blockquote_list_indent() {
        let rule = MD007ULIndent::default();
        let content = "> > * Item 1\n> >   * Item 2\n> >     * Item 3";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "Expected no warnings for valid nested blockquoted list indentation, but got {result:?}"
        );
    }

    #[test]
    fn test_blockquote_list_with_code_block() {
        let rule = MD007ULIndent::default();
        let content = "> * Item 1\n>   * Item 2\n>   ```\n>   code\n>   ```\n>   * Item 3";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "MD007 should not trigger inside a code block within a blockquote, but got warnings: {result:?}"
        );
    }

    #[test]
    fn test_properly_indented_lists() {
        let rule = MD007ULIndent::default();

        // Test various properly indented lists
        let test_cases = vec![
            "* Item 1\n* Item 2",
            "* Item 1\n  * Item 1.1\n    * Item 1.1.1",
            "- Item 1\n  - Item 1.1",
            "+ Item 1\n  + Item 1.1",
            "* Item 1\n  * Item 1.1\n* Item 2\n  * Item 2.1",
        ];

        for content in test_cases {
            let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
            let result = rule.check(&ctx).unwrap();
            assert!(
                result.is_empty(),
                "Expected no warnings for properly indented list:\n{}\nGot {} warnings",
                content,
                result.len()
            );
        }
    }

    #[test]
    fn test_under_indented_lists() {
        let rule = MD007ULIndent::default();

        let test_cases = vec![
            ("* Item 1\n * Item 1.1", 1, 2),                   // Expected 2 spaces, got 1
            ("* Item 1\n  * Item 1.1\n   * Item 1.1.1", 1, 3), // Expected 4 spaces, got 3
        ];

        for (content, expected_warnings, line) in test_cases {
            let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
            let result = rule.check(&ctx).unwrap();
            assert_eq!(
                result.len(),
                expected_warnings,
                "Expected {expected_warnings} warnings for under-indented list:\n{content}"
            );
            if expected_warnings > 0 {
                assert_eq!(result[0].line, line);
            }
        }
    }

    #[test]
    fn test_over_indented_lists() {
        let rule = MD007ULIndent::default();

        let test_cases = vec![
            ("* Item 1\n   * Item 1.1", 1, 2),                   // Expected 2 spaces, got 3
            ("* Item 1\n    * Item 1.1", 1, 2),                  // Expected 2 spaces, got 4
            ("* Item 1\n  * Item 1.1\n     * Item 1.1.1", 1, 3), // Expected 4 spaces, got 5
        ];

        for (content, expected_warnings, line) in test_cases {
            let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
            let result = rule.check(&ctx).unwrap();
            assert_eq!(
                result.len(),
                expected_warnings,
                "Expected {expected_warnings} warnings for over-indented list:\n{content}"
            );
            if expected_warnings > 0 {
                assert_eq!(result[0].line, line);
            }
        }
    }

    #[test]
    fn test_custom_indent_2_spaces() {
        let rule = MD007ULIndent::new(2); // Default
        let content = "* Item 1\n  * Item 2\n    * Item 3";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(result.is_empty());
    }

    #[test]
    fn test_custom_indent_3_spaces() {
        // With smart auto-detection, pure unordered lists with indent=3 use fixed style
        // This provides markdownlint compatibility for the common case
        let rule = MD007ULIndent::new(3);

        // Fixed style with indent=3: level 0 = 0, level 1 = 3, level 2 = 6
        let correct_content = "* Item 1\n   * Item 2\n      * Item 3";
        let ctx = LintContext::new(correct_content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "Fixed style expects 0, 3, 6 spaces but got: {result:?}"
        );

        // Wrong indentation (text-aligned style spacing)
        let wrong_content = "* Item 1\n  * Item 2\n    * Item 3";
        let ctx = LintContext::new(wrong_content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(!result.is_empty(), "Should warn: expected 3 spaces, found 2");
    }

    #[test]
    fn test_custom_indent_4_spaces() {
        // With smart auto-detection, pure unordered lists with indent=4 use fixed style
        // This provides markdownlint compatibility (fixes issue #210)
        let rule = MD007ULIndent::new(4);

        // Fixed style with indent=4: level 0 = 0, level 1 = 4, level 2 = 8
        let correct_content = "* Item 1\n    * Item 2\n        * Item 3";
        let ctx = LintContext::new(correct_content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "Fixed style expects 0, 4, 8 spaces but got: {result:?}"
        );

        // Wrong indentation (text-aligned style spacing)
        let wrong_content = "* Item 1\n  * Item 2\n    * Item 3";
        let ctx = LintContext::new(wrong_content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(!result.is_empty(), "Should warn: expected 4 spaces, found 2");
    }

    #[test]
    fn test_tab_indentation() {
        let rule = MD007ULIndent::default();

        // Note: Tab at line start = 4 spaces = indented code per CommonMark, not a list item
        // MD007 checks list indentation, so this test now checks actual nested lists
        // Hard tabs within lists should be caught by MD010, not MD007

        // Single wrong indentation (3 spaces instead of 2)
        let content = "* Item 1\n   * Item 2";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert_eq!(result.len(), 1, "Wrong indentation should trigger warning");

        // Fix should correct to 2 spaces
        let fixed = rule.fix(&ctx).unwrap();
        assert_eq!(fixed, "* Item 1\n  * Item 2");

        // Multiple indentation errors
        let content_multi = "* Item 1\n   * Item 2\n      * Item 3";
        let ctx = LintContext::new(content_multi, crate::config::MarkdownFlavor::Standard, None);
        let fixed = rule.fix(&ctx).unwrap();
        // With non-cascade: Item 2 at 2 spaces, content at 4
        // Item 3 aligns with Item 2's expected content at 4 spaces
        assert_eq!(fixed, "* Item 1\n  * Item 2\n    * Item 3");

        // Mixed wrong indentations
        let content_mixed = "* Item 1\n   * Item 2\n     * Item 3";
        let ctx = LintContext::new(content_mixed, crate::config::MarkdownFlavor::Standard, None);
        let fixed = rule.fix(&ctx).unwrap();
        // With non-cascade: Item 2 at 2 spaces, content at 4
        // Item 3 aligns with Item 2's expected content at 4 spaces
        assert_eq!(fixed, "* Item 1\n  * Item 2\n    * Item 3");
    }

    #[test]
    fn test_mixed_ordered_unordered_lists() {
        let rule = MD007ULIndent::default();

        // MD007 only checks unordered lists, so ordered lists should be ignored
        // Note: 3 spaces is now correct for bullets under ordered items
        let content = r#"1. Ordered item
   * Unordered sub-item (correct - 3 spaces under ordered)
   2. Ordered sub-item
* Unordered item
  1. Ordered sub-item
  * Unordered sub-item"#;

        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert_eq!(result.len(), 0, "All unordered list indentation should be correct");

        // No fix needed as all indentation is correct
        let fixed = rule.fix(&ctx).unwrap();
        assert_eq!(fixed, content);
    }

    #[test]
    fn test_list_markers_variety() {
        let rule = MD007ULIndent::default();

        // Test all three unordered list markers
        let content = r#"* Asterisk
  * Nested asterisk
- Hyphen
  - Nested hyphen
+ Plus
  + Nested plus"#;

        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "All unordered list markers should work with proper indentation"
        );

        // Test with wrong indentation for each marker type
        let wrong_content = r#"* Asterisk
   * Wrong asterisk
- Hyphen
 - Wrong hyphen
+ Plus
    + Wrong plus"#;

        let ctx = LintContext::new(wrong_content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert_eq!(result.len(), 3, "All marker types should be checked for indentation");
    }

    #[test]
    fn test_empty_list_items() {
        let rule = MD007ULIndent::default();
        let content = "* Item 1\n* \n  * Item 2";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "Empty list items should not affect indentation checks"
        );
    }

    #[test]
    fn test_list_with_code_blocks() {
        let rule = MD007ULIndent::default();
        let content = r#"* Item 1
  ```
  code
  ```
  * Item 2
    * Item 3"#;
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(result.is_empty());
    }

    #[test]
    fn test_list_in_front_matter() {
        let rule = MD007ULIndent::default();
        let content = r#"---
tags:
  - tag1
  - tag2
---
* Item 1
  * Item 2"#;
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(result.is_empty(), "Lists in YAML front matter should be ignored");
    }

    #[test]
    fn test_fix_preserves_content() {
        let rule = MD007ULIndent::default();
        let content = "* Item 1 with **bold** and *italic*\n   * Item 2 with `code`\n     * Item 3 with [link](url)";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let fixed = rule.fix(&ctx).unwrap();
        // With non-cascade: Item 2 at 2 spaces, content at 4
        // Item 3 aligns with Item 2's expected content at 4 spaces
        let expected = "* Item 1 with **bold** and *italic*\n  * Item 2 with `code`\n    * Item 3 with [link](url)";
        assert_eq!(fixed, expected, "Fix should only change indentation, not content");
    }

    #[test]
    fn test_start_indented_config() {
        let config = MD007Config {
            start_indented: true,
            start_indent: crate::types::IndentSize::from_const(4),
            indent: crate::types::IndentSize::from_const(2),
            style: md007_config::IndentStyle::TextAligned,
            style_explicit: true, // Explicit style for this test
            indent_explicit: false,
        };
        let rule = MD007ULIndent::from_config_struct(config);

        // First level should be indented by start_indent (4 spaces)
        // Level 0: 4 spaces (start_indent)
        // Level 1: 6 spaces (start_indent + indent = 4 + 2)
        // Level 2: 8 spaces (start_indent + 2*indent = 4 + 4)
        let content = "    * Item 1\n      * Item 2\n        * Item 3";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(result.is_empty(), "Expected no warnings with start_indented config");

        // Wrong first level indentation
        let wrong_content = "  * Item 1\n    * Item 2";
        let ctx = LintContext::new(wrong_content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert_eq!(result.len(), 2);
        assert_eq!(result[0].line, 1);
        assert_eq!(result[0].message, "Expected 4 spaces for indent depth 0, found 2");
        assert_eq!(result[1].line, 2);
        assert_eq!(result[1].message, "Expected 6 spaces for indent depth 1, found 4");

        // Four spaces at the start of a document open an indented code block,
        // so moving the list there is withheld.
        let fixed = rule.fix(&ctx).unwrap();
        assert_eq!(fixed, wrong_content);
    }

    #[test]
    fn test_start_indented_false_flags_indented_first_level() {
        let rule = MD007ULIndent::default(); // start_indented is false by default

        // When start_indented is false, a top-level item is expected at column 0. A
        // top-level item indented 1-3 spaces is a misindented list and must be flagged
        // with "Expected 0", matching markdownlint-cli2 (which reports Expected: 0;
        // Actual: 3 here).
        let content = "   * Item 1"; // First level at 3 spaces
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.iter().any(|w| w.line == 1 && w.message.contains("Expected 0")),
            "a top-level item indented 3 spaces must be flagged with Expected 0, got: {result:?}"
        );

        // A correctly nested list (0/2/4 spaces) produces no warnings: these are a
        // top-level item and its properly indented descendants, not three first-level
        // items.
        let content = "* Item 1\n  * Item 2\n    * Item 3";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "a correctly nested 0/2/4-space list should produce no warnings, got: {result:?}"
        );
    }

    #[test]
    fn test_deeply_nested_lists() {
        let rule = MD007ULIndent::default();
        let content = r#"* L1
  * L2
    * L3
      * L4
        * L5
          * L6"#;
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(result.is_empty());

        // Test with wrong deep nesting
        let wrong_content = r#"* L1
  * L2
    * L3
      * L4
         * L5
            * L6"#;
        let ctx = LintContext::new(wrong_content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert_eq!(result.len(), 2, "Deep nesting errors should be detected");
    }

    #[test]
    fn test_excessive_indentation_detected() {
        let rule = MD007ULIndent::default();

        // Test excessive indentation (5 spaces instead of 2)
        let content = "- Item 1\n     - Item 2 with 5 spaces";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert_eq!(result.len(), 1, "Should detect excessive indentation (5 instead of 2)");
        assert_eq!(result[0].line, 2);
        assert!(result[0].message.contains("Expected 2 spaces"));
        assert!(result[0].message.contains("found 5"));

        // Test slightly excessive indentation (3 spaces instead of 2)
        let content = "- Item 1\n   - Item 2 with 3 spaces";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert_eq!(
            result.len(),
            1,
            "Should detect slightly excessive indentation (3 instead of 2)"
        );
        assert_eq!(result[0].line, 2);
        assert!(result[0].message.contains("Expected 2 spaces"));
        assert!(result[0].message.contains("found 3"));

        // Test insufficient indentation (1 space is treated as level 0, should be 0)
        let content = "- Item 1\n - Item 2 with 1 space";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert_eq!(
            result.len(),
            1,
            "Should detect 1-space indent (insufficient for nesting, expected 0)"
        );
        assert_eq!(result[0].line, 2);
        assert!(result[0].message.contains("Expected 0 spaces"));
        assert!(result[0].message.contains("found 1"));
    }

    #[test]
    fn test_excessive_indentation_with_4_space_config() {
        // With smart auto-detection, pure unordered lists use fixed style
        // Fixed style with indent=4: level 0 = 0, level 1 = 4, level 2 = 8
        let rule = MD007ULIndent::new(4);

        // Test excessive indentation (5 spaces instead of 4)
        let content = "- Formatter:\n     - The stable style changed";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            !result.is_empty(),
            "Should detect 5 spaces when expecting 4 (fixed style)"
        );

        // Test with correct fixed style alignment (4 spaces for level 1)
        let correct_content = "- Formatter:\n    - The stable style changed";
        let ctx = LintContext::new(correct_content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(result.is_empty(), "Should accept correct fixed style indent (4 spaces)");
    }

    #[test]
    fn test_bullets_nested_under_numbered_items() {
        let rule = MD007ULIndent::default();
        let content = "\
1. **Active Directory/LDAP**
   - User authentication and directory services
   - LDAP for user information and validation

2. **Oracle Unified Directory (OUD)**
   - Extended user directory services";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        // Should have no warnings - 3 spaces is correct for bullets under numbered items
        assert!(
            result.is_empty(),
            "Expected no warnings for bullets with 3 spaces under numbered items, got: {result:?}"
        );
    }

    #[test]
    fn test_bullets_nested_under_numbered_items_wrong_indent() {
        let rule = MD007ULIndent::default();
        let content = "\
1. **Active Directory/LDAP**
  - Wrong: only 2 spaces";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        // Two spaces is left of the ordered content column (3): a separate list.
        assert_eq!(
            result.len(),
            1,
            "Expected warning for incorrect indentation under numbered items"
        );
        assert_eq!(result[0].line, 2);
        assert_eq!(
            result[0].message,
            "Expected 0 spaces for a separate list at indent depth 0, or 3 spaces to nest under the preceding ordered item, found 2"
        );
        assert!(result[0].fix.is_none(), "the intent (separate or nested) is ambiguous");
    }

    #[test]
    fn test_regular_bullet_nesting_still_works() {
        let rule = MD007ULIndent::default();
        let content = "\
* Top level
  * Nested bullet (2 spaces is correct)
    * Deeply nested (4 spaces)";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        // Should have no warnings - standard bullet nesting still uses 2-space increments
        assert!(
            result.is_empty(),
            "Expected no warnings for standard bullet nesting, got: {result:?}"
        );
    }

    #[test]
    fn test_blockquote_with_tab_after_marker() {
        let rule = MD007ULIndent::default();
        let content = ">\t* List item\n>\t  * Nested\n";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "Tab after blockquote marker should be handled correctly, got: {result:?}"
        );
    }

    #[test]
    fn test_blockquote_with_space_then_tab_after_marker() {
        let rule = MD007ULIndent::default();
        let content = "> \t* List item\n";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        // Inside the blockquote the bullet is indented away from column 0, so it is a
        // misindented top-level list and is flagged with "Expected 0", matching
        // markdownlint-cli2 (which flags Expected: 0). The reported actual column
        // reflects rumdl's CommonMark tab-stop expansion rather than a raw char count.
        assert!(
            result.iter().any(|w| w.line == 1 && w.message.contains("Expected 0")),
            "an indented blockquoted top-level item must be flagged with Expected 0, got: {result:?}"
        );
    }

    #[test]
    fn test_blockquote_with_multiple_tabs() {
        let rule = MD007ULIndent::default();
        let content = ">\t\t* List item\n";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        // First-level list item at any indentation is allowed when start_indented=false (default)
        assert!(
            result.is_empty(),
            "First-level list item at any indentation is allowed when start_indented=false, got: {result:?}"
        );
    }

    #[test]
    fn test_nested_blockquote_with_tab() {
        let rule = MD007ULIndent::default();
        let content = ">\t>\t* List item\n>\t>\t  * Nested\n";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "Nested blockquotes with tabs should work correctly, got: {result:?}"
        );
    }

    // Tests for smart style auto-detection (fixes issue #210 while preserving #209 fix)

    #[test]
    fn test_smart_style_pure_unordered_uses_fixed() {
        // Issue #210: Pure unordered lists with custom indent should use fixed style
        let rule = MD007ULIndent::new(4);

        // With fixed style (auto-detected), this should be valid
        let content = "* Level 0\n    * Level 1\n        * Level 2";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "Pure unordered with indent=4 should use fixed style (0, 4, 8), got: {result:?}"
        );
    }

    #[test]
    fn test_smart_style_mixed_lists_uses_text_aligned() {
        // Issue #209: Mixed lists should use text-aligned to avoid oscillation
        let rule = MD007ULIndent::new(4);

        // With text-aligned style (auto-detected for mixed), bullets align with parent text
        let content = "1. Ordered\n   * Bullet aligns with 'Ordered' text (3 spaces)";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "Mixed lists should use text-aligned style, got: {result:?}"
        );
    }

    #[test]
    fn test_smart_style_explicit_fixed_overrides() {
        // When style is explicitly set to fixed, it should be respected even for mixed lists
        let config = MD007Config {
            indent: crate::types::IndentSize::from_const(4),
            start_indented: false,
            start_indent: crate::types::IndentSize::from_const(2),
            style: md007_config::IndentStyle::Fixed,
            style_explicit: true, // Explicit setting
            indent_explicit: false,
        };
        let rule = MD007ULIndent::from_config_struct(config);

        // With explicit fixed style, expect fixed calculations even for mixed lists
        let content = "1. Ordered\n    * Should be at 4 spaces (fixed)";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        // The bullet is at 4 spaces which matches fixed style level 1
        assert!(
            result.is_empty(),
            "Explicit fixed style should be respected, got: {result:?}"
        );
    }

    #[test]
    fn test_smart_style_explicit_text_aligned_overrides() {
        // When style is explicitly set to text-aligned, it should be respected
        let config = MD007Config {
            indent: crate::types::IndentSize::from_const(4),
            start_indented: false,
            start_indent: crate::types::IndentSize::from_const(2),
            style: md007_config::IndentStyle::TextAligned,
            style_explicit: true, // Explicit setting
            indent_explicit: false,
        };
        let rule = MD007ULIndent::from_config_struct(config);

        // With explicit text-aligned, pure unordered should use text-aligned (not auto-switch to fixed)
        let content = "* Level 0\n  * Level 1 (aligned with 'Level 0' text)";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "Explicit text-aligned should be respected, got: {result:?}"
        );

        // This would be correct for fixed but wrong for text-aligned
        let fixed_style_content = "* Level 0\n    * Level 1 (4 spaces - fixed style)";
        let ctx = LintContext::new(fixed_style_content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            !result.is_empty(),
            "With explicit text-aligned, 4-space indent should be wrong (expected 2)"
        );
    }

    #[test]
    fn test_smart_style_default_indent_no_autoswitch() {
        // When indent is default (2), no auto-switch happens (both styles produce same result)
        let rule = MD007ULIndent::new(2);

        let content = "* Level 0\n  * Level 1\n    * Level 2";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "Default indent should work regardless of style, got: {result:?}"
        );
    }

    #[test]
    fn test_has_mixed_list_nesting_detection() {
        // Test the mixed list detection function directly

        // Pure unordered - no mixed nesting
        let content = "* Item 1\n  * Item 2\n    * Item 3";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        assert!(
            !ctx.has_mixed_list_nesting(),
            "Pure unordered should not be detected as mixed"
        );

        // Pure ordered - no mixed nesting
        let content = "1. Item 1\n   2. Item 2\n      3. Item 3";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        assert!(
            !ctx.has_mixed_list_nesting(),
            "Pure ordered should not be detected as mixed"
        );

        // Mixed: unordered under ordered
        let content = "1. Ordered\n   * Unordered child";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        assert!(
            ctx.has_mixed_list_nesting(),
            "Unordered under ordered should be detected as mixed"
        );

        // Mixed: ordered under unordered
        let content = "* Unordered\n  1. Ordered child";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        assert!(
            ctx.has_mixed_list_nesting(),
            "Ordered under unordered should be detected as mixed"
        );

        // Separate lists (not nested) - not mixed
        let content = "* Unordered\n\n1. Ordered (separate list)";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        assert!(
            !ctx.has_mixed_list_nesting(),
            "Separate lists should not be detected as mixed"
        );

        // Mixed lists inside blockquotes should be detected
        let content = "> 1. Ordered in blockquote\n>    * Unordered child";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        assert!(
            ctx.has_mixed_list_nesting(),
            "Mixed lists in blockquotes should be detected"
        );
    }

    #[test]
    fn test_issue_210_exact_reproduction() {
        // Exact reproduction from issue #210
        let config = MD007Config {
            indent: crate::types::IndentSize::from_const(4),
            start_indented: false,
            start_indent: crate::types::IndentSize::from_const(2),
            style: md007_config::IndentStyle::TextAligned, // Default
            style_explicit: false,                         // Not explicitly set - should auto-detect
            indent_explicit: false,                        // Not explicitly set
        };
        let rule = MD007ULIndent::from_config_struct(config);

        let content = "# Title\n\n* some\n    * list\n    * items\n";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        assert!(
            result.is_empty(),
            "Issue #210: indent=4 on pure unordered should work (auto-fixed style), got: {result:?}"
        );
    }

    #[test]
    fn test_issue_209_still_fixed() {
        // Verify issue #209 (oscillation) is still fixed when style is explicitly set
        // With issue #236 fix, explicit style must be set to get pure text-aligned behavior
        let config = MD007Config {
            indent: crate::types::IndentSize::from_const(3),
            start_indented: false,
            start_indent: crate::types::IndentSize::from_const(2),
            style: md007_config::IndentStyle::TextAligned,
            style_explicit: true, // Explicit style to test text-aligned behavior
            indent_explicit: false,
        };
        let rule = MD007ULIndent::from_config_struct(config);

        // Mixed list from issue #209 - with explicit text-aligned, no oscillation
        let content = r#"# Header 1

- **Second item**:
  - **This is a nested list**:
    1. **First point**
       - First subpoint
"#;
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        assert!(
            result.is_empty(),
            "Issue #209: With explicit text-aligned style, should have no issues, got: {result:?}"
        );
    }

    // Edge case tests for review findings

    #[test]
    fn test_multi_level_mixed_detection_grandparent() {
        // Test that multi-level mixed detection finds grandparent type differences
        // ordered → unordered → unordered should be detected as mixed
        // because the grandparent (ordered) is different from descendants (unordered)
        let content = "1. Ordered grandparent\n   * Unordered child\n     * Unordered grandchild";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        assert!(
            ctx.has_mixed_list_nesting(),
            "Should detect mixed nesting when grandparent differs in type"
        );

        // unordered → ordered → ordered should also be detected as mixed
        let content = "* Unordered grandparent\n  1. Ordered child\n     2. Ordered grandchild";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        assert!(
            ctx.has_mixed_list_nesting(),
            "Should detect mixed nesting for ordered descendants under unordered"
        );
    }

    #[test]
    fn test_html_comments_skipped_in_detection() {
        // Lists inside HTML comments should not affect mixed detection
        let content = r#"* Unordered list
<!-- This is a comment
  1. This ordered list is inside a comment
     * This nested bullet is also inside
-->
  * Another unordered item"#;
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        assert!(
            !ctx.has_mixed_list_nesting(),
            "Lists in HTML comments should be ignored in mixed detection"
        );
    }

    #[test]
    fn test_blank_lines_separate_lists() {
        // Blank lines at root level should separate lists, treating them as independent
        let content = "* First unordered list\n\n1. Second list is ordered (separate)";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        assert!(
            !ctx.has_mixed_list_nesting(),
            "Blank line at root should separate lists"
        );

        // But nested lists after blank should still be detected if mixed
        let content = "1. Ordered parent\n\n   * Still a child due to indentation";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        assert!(
            ctx.has_mixed_list_nesting(),
            "Indented list after blank is still nested"
        );
    }

    #[test]
    fn test_column_1_normalization() {
        // 1-space indent should be treated as column 0 (root level)
        // This creates a sibling relationship, not nesting
        let content = "* First item\n * Second item with 1 space (sibling)";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let rule = MD007ULIndent::default();
        let result = rule.check(&ctx).unwrap();
        // The second item should be flagged as wrong (1 space is not valid for nesting)
        assert!(
            result.iter().any(|w| w.line == 2),
            "1-space indent should be flagged as incorrect"
        );
    }

    #[test]
    fn test_code_blocks_skipped_in_detection() {
        // Lists inside code blocks should not affect mixed detection
        let content = r#"* Unordered list
```
1. This ordered list is inside a code block
   * This nested bullet is also inside
```
  * Another unordered item"#;
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        assert!(
            !ctx.has_mixed_list_nesting(),
            "Lists in code blocks should be ignored in mixed detection"
        );
    }

    #[test]
    fn test_front_matter_skipped_in_detection() {
        // Lists inside YAML front matter should not affect mixed detection
        let content = r#"---
items:
  - yaml list item
  - another item
---
* Unordered list after front matter"#;
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        assert!(
            !ctx.has_mixed_list_nesting(),
            "Lists in front matter should be ignored in mixed detection"
        );
    }

    #[test]
    fn test_alternating_types_at_same_level() {
        // Alternating between ordered and unordered at the same nesting level
        // is NOT mixed nesting (they are siblings, not parent-child)
        let content = "* First bullet\n1. First number\n* Second bullet\n2. Second number";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        assert!(
            !ctx.has_mixed_list_nesting(),
            "Alternating types at same level should not be detected as mixed"
        );
    }

    #[test]
    fn test_five_level_deep_mixed_nesting() {
        // Test detection at 5+ levels of nesting
        let content = "* L0\n  1. L1\n     * L2\n       1. L3\n          * L4\n            1. L5";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        assert!(ctx.has_mixed_list_nesting(), "Should detect mixed nesting at 5+ levels");
    }

    #[test]
    fn test_very_deep_pure_unordered_nesting() {
        // Test pure unordered list with 10+ levels of nesting
        let mut content = String::from("* L1");
        for level in 2..=12 {
            let indent = "  ".repeat(level - 1);
            content.push_str(&format!("\n{indent}* L{level}"));
        }

        let ctx = LintContext::new(&content, crate::config::MarkdownFlavor::Standard, None);

        // Should NOT be detected as mixed (all unordered)
        assert!(
            !ctx.has_mixed_list_nesting(),
            "Pure unordered deep nesting should not be detected as mixed"
        );

        // Should use fixed style with custom indent
        let rule = MD007ULIndent::new(4);
        let result = rule.check(&ctx).unwrap();
        // With text-aligned default but auto-switch to fixed for pure unordered,
        // the first nested level should be flagged (2 spaces instead of 4)
        assert!(!result.is_empty(), "Should flag incorrect indentation for fixed style");
    }

    #[test]
    fn test_interleaved_content_between_list_items() {
        // Paragraph continuation between list items should not break detection
        let content = "1. Ordered parent\n\n   Paragraph continuation\n\n   * Unordered child";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        assert!(
            ctx.has_mixed_list_nesting(),
            "Should detect mixed nesting even with interleaved paragraphs"
        );
    }

    #[test]
    fn test_esm_blocks_skipped_in_detection() {
        // ESM import/export blocks in MDX should be skipped
        // Note: ESM detection depends on LintContext properly setting in_esm_block
        let content = "* Unordered list\n  * Nested unordered";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        assert!(
            !ctx.has_mixed_list_nesting(),
            "Pure unordered should not be detected as mixed"
        );
    }

    #[test]
    fn test_multiple_list_blocks_pure_then_mixed() {
        // Document with pure unordered list followed by mixed list
        // Detection should find the mixed list and return true
        let content = r#"* Pure unordered
  * Nested unordered

1. Mixed section
   * Bullet under ordered"#;
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        assert!(
            ctx.has_mixed_list_nesting(),
            "Should detect mixed nesting in any part of document"
        );
    }

    #[test]
    fn test_multiple_separate_pure_lists() {
        // Multiple pure unordered lists separated by blank lines
        // Should NOT be detected as mixed
        let content = r#"* First list
  * Nested

* Second list
  * Also nested

* Third list
  * Deeply
    * Nested"#;
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        assert!(
            !ctx.has_mixed_list_nesting(),
            "Multiple separate pure unordered lists should not be mixed"
        );
    }

    #[test]
    fn test_code_block_between_list_items() {
        // Code block between list items should not affect detection
        let content = r#"1. Ordered
   ```
   code
   ```
   * Still a mixed child"#;
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        assert!(
            ctx.has_mixed_list_nesting(),
            "Code block between items should not prevent mixed detection"
        );
    }

    #[test]
    fn test_blockquoted_mixed_detection() {
        // Mixed lists inside blockquotes should be detected
        let content = "> 1. Ordered in blockquote\n>    * Mixed child";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        // Note: Detection depends on correct marker_column calculation in blockquotes
        // This test verifies the detection logic works with blockquoted content
        assert!(
            ctx.has_mixed_list_nesting(),
            "Should detect mixed nesting in blockquotes"
        );
    }

    // Tests for "Do What I Mean" behavior (issue #273)

    #[test]
    fn test_indent_explicit_uses_fixed_style() {
        // When indent is explicitly set but style is not, use fixed style automatically
        // This is the "Do What I Mean" behavior for issue #273
        let config = MD007Config {
            indent: crate::types::IndentSize::from_const(4),
            start_indented: false,
            start_indent: crate::types::IndentSize::from_const(2),
            style: md007_config::IndentStyle::TextAligned, // Default
            style_explicit: false,                         // Style NOT explicitly set
            indent_explicit: true,                         // Indent explicitly set
        };
        let rule = MD007ULIndent::from_config_struct(config);

        // With indent_explicit=true and style_explicit=false, should use fixed style
        // Fixed style with indent=4: level 0 = 0, level 1 = 4, level 2 = 8
        let content = "* Level 0\n    * Level 1\n        * Level 2";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "With indent_explicit=true, should use fixed style (0, 4, 8), got: {result:?}"
        );

        // Text-aligned spacing (2 spaces per level) should now be wrong
        let wrong_content = "* Level 0\n  * Level 1\n    * Level 2";
        let ctx = LintContext::new(wrong_content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            !result.is_empty(),
            "Should flag text-aligned spacing when indent_explicit=true"
        );
    }

    #[test]
    fn test_explicit_style_overrides_indent_explicit() {
        // When both indent and style are explicitly set, style wins
        // This ensures backwards compatibility and respects explicit user choice
        let config = MD007Config {
            indent: crate::types::IndentSize::from_const(4),
            start_indented: false,
            start_indent: crate::types::IndentSize::from_const(2),
            style: md007_config::IndentStyle::TextAligned,
            style_explicit: true,  // Style explicitly set
            indent_explicit: true, // Indent also explicitly set (user will see warning)
        };
        let rule = MD007ULIndent::from_config_struct(config);

        // With explicit text-aligned style, should use text-aligned even with indent_explicit
        let content = "* Level 0\n  * Level 1\n    * Level 2";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "Explicit text-aligned style should be respected, got: {result:?}"
        );
    }

    #[test]
    fn test_no_indent_explicit_uses_smart_detection() {
        // When neither is explicitly set, use smart per-parent detection (original behavior)
        let config = MD007Config {
            indent: crate::types::IndentSize::from_const(4),
            start_indented: false,
            start_indent: crate::types::IndentSize::from_const(2),
            style: md007_config::IndentStyle::TextAligned,
            style_explicit: false,
            indent_explicit: false, // Neither explicitly set - use smart detection
        };
        let rule = MD007ULIndent::from_config_struct(config);

        // Pure unordered with neither explicit: per-parent logic applies
        // For pure unordered at expected positions, fixed style is used
        let content = "* Level 0\n    * Level 1";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        // This should work with smart detection for pure unordered lists
        assert!(
            result.is_empty(),
            "Smart detection should accept 4-space indent, got: {result:?}"
        );
    }

    #[test]
    fn test_issue_273_exact_reproduction() {
        // Exact reproduction from issue #273:
        // User sets `indent = 4` without setting style, expects 4-space increments
        let config = MD007Config {
            indent: crate::types::IndentSize::from_const(4),
            start_indented: false,
            start_indent: crate::types::IndentSize::from_const(2),
            style: md007_config::IndentStyle::TextAligned, // Default (would use text-aligned)
            style_explicit: false,
            indent_explicit: true, // User explicitly set indent
        };
        let rule = MD007ULIndent::from_config_struct(config);

        let content = r#"* Item 1
    * Item 2
        * Item 3"#;
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "Issue #273: indent=4 should use 4-space increments, got: {result:?}"
        );
    }

    #[test]
    fn test_indent_explicit_with_ordered_parent() {
        // When indent is explicitly set, both text-aligned and fixed indent are accepted
        // under ordered parents, since the user wants their configured indent but
        // text-aligned is also valid for ordered list children.
        let config = MD007Config {
            indent: crate::types::IndentSize::from_const(4),
            start_indented: false,
            start_indent: crate::types::IndentSize::from_const(2),
            style: md007_config::IndentStyle::TextAligned,
            style_explicit: false,
            indent_explicit: true, // User set indent=4
        };
        let rule = MD007ULIndent::from_config_struct(config);

        // 4-space indent under "1. " should pass (matches configured indent)
        let content = "1. Ordered\n    * Bullet with 4-space indent";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "4-space indent under ordered should pass with indent=4: {result:?}"
        );

        // 3-space indent under "1. " should also pass (text-aligned with "1. ")
        let content_3 = "1. Ordered\n   * Bullet with 3-space indent";
        let ctx = LintContext::new(content_3, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "3-space indent under ordered should pass (text-aligned): {result:?}"
        );

        // 2-space indent under "1. " should be wrong (neither text-aligned nor fixed)
        let wrong_content = "1. Ordered\n  * Bullet with 2-space indent";
        let ctx = LintContext::new(wrong_content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            !result.is_empty(),
            "2-space indent under ordered list should be flagged when indent=4: {result:?}"
        );
    }

    #[test]
    fn test_indent_explicit_mixed_list_deep_nesting() {
        // Deep nesting with alternating list types tests the edge case thoroughly:
        // - Bullets under bullets: use configured indent (4)
        // - Bullets under ordered: use text-aligned
        // - Ordered under bullets: N/A (MD007 only checks bullets)
        let config = MD007Config {
            indent: crate::types::IndentSize::from_const(4),
            start_indented: false,
            start_indent: crate::types::IndentSize::from_const(2),
            style: md007_config::IndentStyle::TextAligned,
            style_explicit: false,
            indent_explicit: true,
        };
        let rule = MD007ULIndent::from_config_struct(config);

        // Level 0: bullet (col 0)
        // Level 1: bullet (col 4 - fixed, parent is bullet)
        // Level 2: ordered (col 8 - not checked by MD007)
        // Level 3: bullet - text-aligned=11 (3 chars for "1. " from col 8), fixed=12
        // Both 11 (text-aligned) and 12 (fixed) should be accepted
        let content_text_aligned = r#"* Level 0
    * Level 1 (4-space indent from bullet parent)
        1. Level 2 ordered
           * Level 3 bullet (text-aligned under ordered)"#;
        let ctx = LintContext::new(content_text_aligned, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "Text-aligned nesting under ordered should pass: {result:?}"
        );

        let content_fixed = r#"* Level 0
    * Level 1 (4-space indent from bullet parent)
        1. Level 2 ordered
            * Level 3 bullet (fixed indent under ordered)"#;
        let ctx = LintContext::new(content_fixed, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "Fixed indent nesting under ordered should also pass: {result:?}"
        );
    }

    #[test]
    fn test_ordered_list_double_digit_markers() {
        // Ordered lists with 10+ items have wider markers ("10." vs "9.")
        // Bullets nested under these must text-align correctly
        let config = MD007Config {
            indent: crate::types::IndentSize::from_const(4),
            start_indented: false,
            start_indent: crate::types::IndentSize::from_const(2),
            style: md007_config::IndentStyle::TextAligned,
            style_explicit: false,
            indent_explicit: true,
        };
        let rule = MD007ULIndent::from_config_struct(config);

        // "10. " = 4 chars, text-aligned = 4, fixed = 4
        let content = "10. Double digit\n    * Bullet at col 4";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "Bullet under '10.' should align at column 4: {result:?}"
        );

        // Single digit "1. " = 3 chars, text-aligned = 3, fixed = 4
        // Both should be accepted under ordered parent with explicit indent
        let content_3 = "1. Single digit\n   * Bullet at col 3";
        let ctx = LintContext::new(content_3, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "Bullet under '1.' with 3-space indent should pass (text-aligned): {result:?}"
        );

        let content_4 = "1. Single digit\n    * Bullet at col 4";
        let ctx = LintContext::new(content_4, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "Bullet under '1.' with 4-space indent should pass (fixed): {result:?}"
        );
    }

    #[test]
    fn test_indent_explicit_pure_unordered_uses_fixed() {
        // Regression test: pure unordered lists should use fixed indent
        // when indent is explicitly configured
        let config = MD007Config {
            indent: crate::types::IndentSize::from_const(4),
            start_indented: false,
            start_indent: crate::types::IndentSize::from_const(2),
            style: md007_config::IndentStyle::TextAligned,
            style_explicit: false,
            indent_explicit: true,
        };
        let rule = MD007ULIndent::from_config_struct(config);

        // Pure unordered with 4-space indent should pass
        let content = "* Level 0\n    * Level 1\n        * Level 2";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "Pure unordered with indent=4 should use 4-space increments: {result:?}"
        );

        // Text-aligned (2-space) should fail with indent=4
        let wrong_content = "* Level 0\n  * Level 1\n    * Level 2";
        let ctx = LintContext::new(wrong_content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            !result.is_empty(),
            "2-space indent should be flagged when indent=4 is configured"
        );
    }

    #[test]
    fn test_mkdocs_ordered_list_with_4_space_nested_unordered() {
        // MkDocs (Python-Markdown) requires 4-space continuation for ordered
        // list items. `1. text` has content at column 3, but Python-Markdown
        // needs marker_col + 4 = 4 spaces minimum.
        let rule = MD007ULIndent::default();
        let content = "1. text\n\n    - nested item";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::MkDocs, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "4-space indent under ordered list should be valid in MkDocs flavor, got: {result:?}"
        );
    }

    #[test]
    fn test_standard_flavor_ordered_list_with_3_space_nested_unordered() {
        // Without MkDocs, `1. text` has content at column 3,
        // so 3-space indent is correct (text-aligned).
        let rule = MD007ULIndent::default();
        let content = "1. text\n\n   - nested item";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "3-space indent under ordered list should be valid in Standard flavor, got: {result:?}"
        );
    }

    #[test]
    fn test_standard_flavor_ordered_list_under_ordered_is_exempt() {
        // markdownlint exempts unordered sublists of an ordered list from MD007
        // ("applies only if parent lists are all also unordered"). A 4-space bullet
        // under `1. text` (content column 3) is a genuine sublist, so it must not be
        // flagged. Verified: markdownlint-cli2 reports 0 MD007 errors here.
        let rule = MD007ULIndent::default();
        let content = "1. text\n\n    - nested item";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "unordered sublist of an ordered list must be exempt in Standard flavor, got: {result:?}"
        );
    }

    #[test]
    fn test_mkdocs_multi_digit_ordered_list() {
        // `10. text` has content at column 4, which already meets
        // the 4-space minimum (marker_col 0 + 4 = 4). No adjustment needed.
        let rule = MD007ULIndent::default();
        let content = "10. text\n\n    - nested item";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::MkDocs, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "4-space indent under `10.` should be valid in MkDocs flavor, got: {result:?}"
        );
    }

    #[test]
    fn test_mkdocs_triple_digit_ordered_list() {
        // `100. text` has content at column 5, which exceeds
        // the 4-space minimum (marker_col 0 + 4 = 4). No adjustment needed.
        let rule = MD007ULIndent::default();
        let content = "100. text\n\n     - nested item";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::MkDocs, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "5-space indent under `100.` should be valid in MkDocs flavor, got: {result:?}"
        );
    }

    #[test]
    fn test_mkdocs_insufficient_indent_under_ordered() {
        // In MkDocs, 2-space indent under `1. text` is insufficient.
        // Expected: marker_col(0) + 4 = 4, got: 2.
        let rule = MD007ULIndent::default();
        let content = "1. text\n\n  - nested item";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::MkDocs, None);
        let result = rule.check(&ctx).unwrap();
        assert_eq!(
            result.len(),
            1,
            "2-space indent under ordered list should warn in MkDocs flavor"
        );
        assert!(
            result[0].message.contains("Expected 4"),
            "Warning should expect 4 spaces (MkDocs minimum), got: {}",
            result[0].message
        );
    }

    #[test]
    fn test_mkdocs_deeper_nesting_under_ordered() {
        // `1. text` -> `    - sub` (4 spaces) -> `        - subsub` (8 spaces).
        // Python-Markdown nests an item only 4 spaces past its parent's marker, so
        // the sub-sub-item belongs at 8. At 6 (aligned with `sub`'s text) it renders
        // as a sibling of `sub`.
        let rule = MD007ULIndent::default();
        let content = "1. text\n\n    - sub\n        - subsub";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::MkDocs, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "Deeper nesting under ordered list should be valid in MkDocs flavor, got: {result:?}"
        );

        let content = "1. text\n\n    - sub\n      - subsub";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::MkDocs, None);
        let result = rule.check(&ctx).unwrap();
        assert_eq!(result.len(), 1, "{result:?}");
        assert!(result[0].message.contains("Expected 8"), "{}", result[0].message);
        assert_eq!(
            rule.fix(&ctx).unwrap(),
            "1. text\n\n    - sub\n        - subsub",
            "Fix should nest the item 4 spaces past its parent"
        );
    }

    #[test]
    fn test_mkdocs_fix_adjusts_to_4_spaces() {
        // Verify that auto-fix corrects 3-space indent to 4-space in MkDocs
        let rule = MD007ULIndent::default();
        let content = "1. text\n\n   - nested item";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::MkDocs, None);
        let result = rule.check(&ctx).unwrap();
        assert_eq!(result.len(), 1, "3-space indent should warn in MkDocs");
        let fixed = rule.fix(&ctx).unwrap();
        assert_eq!(
            fixed, "1. text\n\n    - nested item",
            "Fix should adjust indent to 4 spaces in MkDocs"
        );
    }

    #[test]
    fn test_mkdocs_start_indented_with_ordered_parent() {
        // start_indented mode with MkDocs: the MkDocs adjustment should still apply
        // as a floor on top of the start_indented calculation.
        let config = MD007Config {
            start_indented: true,
            ..Default::default()
        };
        let rule = MD007ULIndent::from_config_struct(config);
        let content = "1. text\n\n    - nested item";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::MkDocs, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "4-space indent under ordered list with start_indented should be valid in MkDocs, got: {result:?}"
        );
    }

    #[test]
    fn test_mkdocs_ordered_at_nonzero_indent() {
        // Ordered list nested inside an unordered list, with a further unordered child.
        // `- outer` at col 0, `  1. inner` at col 2, `      - deep` at col 6.
        // For `deep`: parent is ordered at marker_col=2, so MkDocs minimum = 2+4 = 6.
        // Text-aligned: content_col of `1. inner` = 5. max(5, 6) = 6.
        let rule = MD007ULIndent::default();
        let content = "- outer\n  1. inner\n      - deep";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::MkDocs, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "6-space indent under nested ordered list should be valid in MkDocs, got: {result:?}"
        );
    }

    #[test]
    fn test_mkdocs_blockquoted_ordered_list() {
        // Blockquoted ordered list in MkDocs: the indent is relative to
        // the blockquote content, so `> 1. text` with `>     - nested`
        // has 4 spaces of indent within the blockquote context.
        let rule = MD007ULIndent::default();
        let content = "> 1. text\n>\n>     - nested item";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::MkDocs, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "4-space indent under blockquoted ordered list should be valid in MkDocs, got: {result:?}"
        );
    }

    #[test]
    fn test_mkdocs_ordered_at_nonzero_indent_insufficient() {
        // Same structure but with only 5 spaces for `deep`.
        // MkDocs minimum = marker_col(2) + 4 = 6, but got 5. Should warn.
        let rule = MD007ULIndent::default();
        let content = "- outer\n  1. inner\n     - deep";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::MkDocs, None);
        let result = rule.check(&ctx).unwrap();
        assert_eq!(
            result.len(),
            1,
            "5-space indent under nested ordered at col 2 should warn in MkDocs (needs 6)"
        );
    }

    #[test]
    fn test_issue_504_indent4_ordered_parent() {
        // Reproduction case from issue #504:
        // With indent=4, nested unordered items under ordered parent
        // should accept 4-space indentation
        let config = MD007Config {
            indent: crate::types::IndentSize::from_const(4),
            start_indented: false,
            start_indent: crate::types::IndentSize::from_const(2),
            style: md007_config::IndentStyle::TextAligned,
            style_explicit: false,
            indent_explicit: true,
        };
        let rule = MD007ULIndent::from_config_struct(config);

        let content = r#"# Things

+ An unordered list
    + An item with 4 spaces, ok.

1. A numbered list
    + A sublist with 4 spaces, not ok
        + A sub item with 4 spaces, ok
    + Why is rumdl expecting 3 spaces for a 4 space indent?
2. Item 2
3. Item 3"#;
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "Issue #504: indent=4 with ordered parent should accept 4-space indent: {result:?}"
        );
    }

    #[test]
    fn test_indent2_explicit_with_ordered_parent() {
        // When indent=2 is explicit and parent is "1. " (text-aligned=3), 3 is
        // accepted; 2 is a separate list, not a child.
        let config = MD007Config {
            indent: crate::types::IndentSize::from_const(2),
            start_indented: false,
            start_indent: crate::types::IndentSize::from_const(2),
            style: md007_config::IndentStyle::TextAligned,
            style_explicit: false,
            indent_explicit: true,
        };
        let rule = MD007ULIndent::from_config_struct(config);

        // 3-space indent should pass (text-aligned with "1. ")
        let content = "1. Ordered\n   * Bullet at 3 spaces";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "indent=2 under '1.' should accept text-aligned (3 spaces): {result:?}"
        );

        // 2-space indent is left of the ordered content column (3): a separate
        // list, reported like the unset default, with no fix.
        let content_2 = "1. Ordered\n  * Bullet at 2 spaces";
        let ctx = LintContext::new(content_2, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert_eq!(result.len(), 1, "{result:?}");
        assert_eq!(
            result[0].message,
            "Expected 0 spaces for a separate list at indent depth 0, or 3 spaces to nest under the preceding ordered item, found 2"
        );
        assert!(result[0].fix.is_none());
    }

    // Issue #638: MD007 must not fire on unordered items nested under an ordered
    // list. markdownlint: "applies to a sublist only if its parent lists are all
    // also unordered." Verified against markdownlint-cli2 v0.18.1 (0 MD007 errors).
    const ISSUE_638_INPUT: &str = "# Title\n\n1. Some text\n   - Indented text\n     - more indented\n";

    #[test]
    fn test_issue_638_unordered_under_ordered_smart_default() {
        let rule = MD007ULIndent::new(2);
        let ctx = LintContext::new(ISSUE_638_INPUT, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "smart default: unordered items under an ordered list must not be flagged, got: {result:?}"
        );
    }

    #[test]
    fn test_issue_638_unordered_under_ordered_indent_explicit() {
        let config = MD007Config {
            indent: crate::types::IndentSize::from_const(2),
            start_indented: false,
            start_indent: crate::types::IndentSize::from_const(2),
            style: md007_config::IndentStyle::TextAligned,
            style_explicit: false,
            indent_explicit: true,
        };
        let rule = MD007ULIndent::from_config_struct(config);
        let ctx = LintContext::new(ISSUE_638_INPUT, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "indent=2 explicit: unordered items under an ordered list must not be flagged, got: {result:?}"
        );
    }

    #[test]
    fn test_issue_638_unordered_under_ordered_style_fixed() {
        // The reporter's exact config: indent = 2, style = "fixed".
        let config = MD007Config {
            indent: crate::types::IndentSize::from_const(2),
            start_indented: false,
            start_indent: crate::types::IndentSize::from_const(2),
            style: md007_config::IndentStyle::Fixed,
            style_explicit: true,
            indent_explicit: true,
        };
        let rule = MD007ULIndent::from_config_struct(config);
        let ctx = LintContext::new(ISSUE_638_INPUT, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "style=fixed: unordered items under an ordered list must not be flagged, got: {result:?}"
        );
    }

    // An explicit style = "fixed" under an ordered parent clamps instead of
    // exempting: the expectation is max(nesting_level * indent, parent content
    // column). A bullet cannot sit left of its parent's content column without
    // leaving the item, so the floor keeps the fix from walking an item out of
    // its list; the ISSUE_638_INPUT guard above stays green because 3 and 5 are
    // exactly the clamped expectations for indent = 2.
    fn fixed_style_rule(indent: u8) -> MD007ULIndent {
        MD007ULIndent::from_config_struct(MD007Config {
            indent: crate::types::IndentSize::from_const(indent),
            start_indented: false,
            start_indent: crate::types::IndentSize::from_const(2),
            style: md007_config::IndentStyle::Fixed,
            style_explicit: true,
            indent_explicit: true,
        })
    }

    #[test]
    fn test_fixed_style_clamp_flags_over_indented_bullet_under_ordered() {
        let rule = fixed_style_rule(2);
        let content = "1. Some text\n    - four spaces\n";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert_eq!(
            result.len(),
            1,
            "a bullet at 4 under a content column of 3 is flagged: {result:?}"
        );
        assert!(
            result[0].message.contains("Expected 3") && result[0].message.contains("found 4"),
            "clamped expectation is the parent content column, got: {}",
            result[0].message
        );
        let fixed = rule.fix(&ctx).unwrap();
        assert_eq!(fixed, "1. Some text\n   - four spaces\n");
    }

    #[test]
    fn test_fixed_style_clamp_accepts_bullet_at_parent_content_column() {
        let rule = fixed_style_rule(2);
        let content = "1. Some text\n   - three spaces\n";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(result.is_empty(), "the clamped expectation itself passes: {result:?}");
    }

    #[test]
    fn test_fixed_style_clamp_pulls_five_spaces_to_content_column() {
        let rule = fixed_style_rule(2);
        let content = "1. Some text\n     - five spaces\n";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert_eq!(result.len(), 1, "{result:?}");
        let fixed = rule.fix(&ctx).unwrap();
        assert_eq!(fixed, "1. Some text\n   - five spaces\n");
    }

    #[test]
    fn test_fixed_style_clamp_cascades_through_nested_bullets() {
        // The grandchild's floor is the (fixed) child's content column: the
        // child sits at the clamped 3, its content starts at 5, so fixed 4 is
        // clamped to 5 and the source's 6 is pulled in.
        let rule = fixed_style_rule(2);
        let content = "1. Ordered\n   - child\n      - grandchild\n";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert_eq!(result.len(), 1, "only the grandchild is off: {result:?}");
        assert!(
            result[0].message.contains("Expected 5") && result[0].message.contains("found 6"),
            "got: {}",
            result[0].message
        );
        let fixed = rule.fix(&ctx).unwrap();
        assert_eq!(fixed, "1. Ordered\n   - child\n     - grandchild\n");
        let refixed_ctx = LintContext::new(&fixed, crate::config::MarkdownFlavor::Standard, None);
        assert!(rule.check(&refixed_ctx).unwrap().is_empty(), "fix is stable");
    }

    #[test]
    fn test_fixed_style_clamp_respects_wider_fixed_indent() {
        // With indent = 4 the fixed expectation (4) is already at or past the
        // parent content column (3), so the clamp is inert and fixed style wins.
        let rule = fixed_style_rule(4);
        let content = "1. Some text\n   - three spaces\n";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert_eq!(result.len(), 1, "{result:?}");
        assert!(
            result[0].message.contains("Expected 4") && result[0].message.contains("found 3"),
            "got: {}",
            result[0].message
        );
        let fixed = rule.fix(&ctx).unwrap();
        assert_eq!(fixed, "1. Some text\n    - three spaces\n");
    }

    #[test]
    fn test_fixed_style_clamp_uses_measured_content_column_of_wide_marker() {
        // An ol-align-column style source pads the ordered marker, so the
        // content column is 4; the floor follows the measured column.
        let rule = fixed_style_rule(2);
        let content = "1.  Some text\n     - five spaces\n";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert_eq!(result.len(), 1, "{result:?}");
        assert!(
            result[0].message.contains("Expected 4") && result[0].message.contains("found 5"),
            "got: {}",
            result[0].message
        );
        let fixed = rule.fix(&ctx).unwrap();
        assert_eq!(fixed, "1.  Some text\n    - five spaces\n");

        let ok = "1.  Some text\n    - four spaces\n";
        let ok_ctx = LintContext::new(ok, crate::config::MarkdownFlavor::Standard, None);
        assert!(rule.check(&ok_ctx).unwrap().is_empty());
    }

    #[test]
    fn test_fixed_style_clamp_in_blockquote() {
        let rule = fixed_style_rule(2);
        let content = "> 1. Some text\n>     - four spaces\n";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert_eq!(result.len(), 1, "{result:?}");
        assert!(
            result[0].message.contains("Expected 3") && result[0].message.contains("found 4"),
            "got: {}",
            result[0].message
        );
        let fixed = rule.fix(&ctx).unwrap();
        assert_eq!(fixed, "> 1. Some text\n>    - four spaces\n");
    }

    #[test]
    fn test_fixed_style_clamp_treats_near_sibling_as_sibling() {
        // The bullet at 4 sits left of the previous bullet's content column
        // (5), so per CommonMark it is that bullet's sibling, not its child.
        // The clamp must resolve it against the ordered parent (expected 3,
        // agreeing with MD005), not against the deeper bullet (5): a fix to 5
        // would rewrite the sibling into a child.
        let rule = fixed_style_rule(2);
        let content = "1. x\n   - a\n    - b\n";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert_eq!(result.len(), 1, "{result:?}");
        assert!(
            result[0].message.contains("Expected 3") && result[0].message.contains("found 4"),
            "near-sibling resolves against the ordered parent, got: {}",
            result[0].message
        );
        let fixed = rule.fix(&ctx).unwrap();
        assert_eq!(fixed, "1. x\n   - a\n   - b\n");
    }

    #[test]
    fn test_fixed_style_clamp_child_after_near_sibling_resolves_against_it() {
        // b is a's sibling (marker 4 < a's content 5, then fixed to 3); c at 6
        // is inside b's content and is its child, so c's floor is b's corrected
        // content column.
        let rule = fixed_style_rule(2);
        let content = "1. x\n   - a\n    - b\n      - c\n";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert_eq!(result.len(), 2, "b and c are both off: {result:?}");
        assert!(
            result[0].message.contains("Expected 3") && result[0].message.contains("found 4"),
            "got: {}",
            result[0].message
        );
        assert!(
            result[1].message.contains("Expected 5") && result[1].message.contains("found 6"),
            "got: {}",
            result[1].message
        );
        let fixed = rule.fix(&ctx).unwrap();
        assert_eq!(fixed, "1. x\n   - a\n   - b\n     - c\n");
    }

    #[test]
    fn test_fixed_style_clamp_pops_near_sibling_of_over_indented_bullet() {
        // Containment is judged against a's SOURCE content column (6), so b at
        // 5 is a's sibling even though a itself gets pulled to 3. Both land at
        // 3; resolving b against a's corrected column would leave b at 5 and
        // silently turn the sibling into a child once a moves.
        let rule = fixed_style_rule(2);
        let content = "1. x\n    - a\n     - b\n";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert_eq!(result.len(), 2, "a and b are both flagged: {result:?}");
        assert!(
            result[1].message.contains("Expected 3") && result[1].message.contains("found 5"),
            "b resolves against the ordered parent, got: {}",
            result[1].message
        );
        let fixed = rule.fix(&ctx).unwrap();
        assert_eq!(fixed, "1. x\n   - a\n   - b\n");
    }

    #[test]
    fn test_fixed_style_clamp_keeps_child_of_over_indented_bullet() {
        // c at 7 is inside a's source content column (6), so it stays a's
        // child and follows a to the corrected floor.
        let rule = fixed_style_rule(2);
        let content = "1. x\n    - a\n       - c\n";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert_eq!(result.len(), 2, "a and c are both flagged: {result:?}");
        assert!(
            result[1].message.contains("Expected 5") && result[1].message.contains("found 7"),
            "c's floor is a's corrected content column, got: {}",
            result[1].message
        );
        let fixed = rule.fix(&ctx).unwrap();
        assert_eq!(fixed, "1. x\n   - a\n     - c\n");
    }

    #[test]
    fn test_fixed_style_clamp_pops_ordered_near_sibling() {
        // b at 6 sits between the nested ordered item's marker (5) and its
        // content column (8), so b is that item's sibling: a child of a, whose
        // corrected content column (5) is its floor. Resolving b against the
        // nested ordered item would fix it to 8 and rewrite the sibling into
        // a child.
        let rule = fixed_style_rule(2);
        let content = "1. root\n   - a\n     1. sub\n      - b\n";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert_eq!(result.len(), 1, "only b is off: {result:?}");
        assert!(
            result[0].message.contains("Expected 5") && result[0].message.contains("found 6"),
            "b resolves against a, not the nested ordered sibling, got: {}",
            result[0].message
        );
        let fixed = rule.fix(&ctx).unwrap();
        assert_eq!(fixed, "1. root\n   - a\n     1. sub\n     - b\n");
    }

    #[test]
    fn test_fixed_style_sibling_bullet_left_of_content_column_moves_to_column_zero() {
        // A bullet left of the ordered content column is a sibling list, not a
        // sublist. It is judged as a top-level bullet (expected 0), and no fix
        // ever moves a sibling right into the item.
        let rule = fixed_style_rule(2);
        let content = "1. Some text\n  - two spaces\n";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert_eq!(
            line_messages(&result),
            vec![(2, "Expected 0 spaces for indent depth 0, found 2".to_string(), true)]
        );
        assert_eq!(rule.fix(&ctx).unwrap(), "1. Some text\n- two spaces\n");
    }

    #[test]
    fn test_fixed_style_clamp_requires_explicit_style() {
        // indent_explicit alone keeps the ordered-ancestor exemption; only an
        // explicit style = "fixed" opts into the clamp.
        let config = MD007Config {
            indent: crate::types::IndentSize::from_const(2),
            start_indented: false,
            start_indent: crate::types::IndentSize::from_const(2),
            style: md007_config::IndentStyle::TextAligned,
            style_explicit: false,
            indent_explicit: true,
        };
        let rule = MD007ULIndent::from_config_struct(config);
        let content = "1. Some text\n    - four spaces\n";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(result.is_empty(), "no explicit style, exemption stays: {result:?}");

        let smart = MD007ULIndent::new(2);
        assert!(
            smart.check(&ctx).unwrap().is_empty(),
            "smart default keeps the exemption too"
        );
    }

    #[test]
    fn test_issue_638_deeper_unordered_chain_under_ordered() {
        // Every unordered item below the ordered ancestor is exempt, at any depth.
        let rule = MD007ULIndent::new(2);
        let content = "1. Ordered\n   - child\n      - grandchild\n         - great-grandchild\n";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "all unordered descendants of an ordered list are exempt, got: {result:?}"
        );
    }

    #[test]
    fn test_issue_638_pure_unordered_still_checked() {
        // Guard: the exemption must not leak into pure unordered lists.
        let rule = MD007ULIndent::new(2);
        let content = "- Top\n   - three spaces (wrong, expected 2)\n";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert_eq!(
            result.len(),
            1,
            "pure unordered nesting must still be checked, got: {result:?}"
        );
    }

    #[test]
    fn test_issue_638_exemption_not_applied_after_list_terminated_by_paragraph() {
        // A top-level paragraph terminates the ordered list. The later, separately
        // indented unordered list is NOT a sublist of the (now-closed) ordered item, so
        // the ordered-ancestor exemption must not apply: MD007 flags both the misindented
        // top-level item and its child. Verified against markdownlint-cli2, which reports
        // MD007 on the parent (Expected: 0; Actual: 3) and the child (Expected: 2;
        // Actual: 6).
        let rule = MD007ULIndent::new(2);
        let content = "1. ordered\n\nparagraph\n\n   - parent\n      - child six\n";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert_eq!(
            result.len(),
            2,
            "the new top-level list following a terminated ordered list is checked at both levels, got: {result:?}"
        );
        assert!(
            result.iter().any(|w| w.line == 5 && w.message.contains("Expected 0")),
            "the misindented top-level item must be flagged with Expected 0, got: {result:?}"
        );
        assert!(
            result
                .iter()
                .any(|w| w.line == 6 && w.message.contains("Expected 2") && w.message.contains("found 6")),
            "the misindented child must be flagged with Expected 2, found 6, got: {result:?}"
        );
    }

    #[test]
    fn test_issue_638_lazy_continuation_does_not_terminate_ordered_list() {
        // A non-indented paragraph line that immediately follows the ordered item
        // (no blank line between) is a CommonMark lazy continuation of that item,
        // so the ordered list stays open and its unordered sublist is exempt.
        // markdownlint-cli2 reports 0 MD007 errors here; the stale-ancestor
        // termination must not fire on a lazy continuation line.
        let rule = MD007ULIndent::new(2);
        let content = "1. ordered\nlazy continuation\n   - child\n     - grandchild\n";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "lazy continuation must not terminate the ordered list; sublist stays exempt, got: {result:?}"
        );
    }

    #[test]
    fn test_issue_638_heading_interrupts_ordered_list_without_blank() {
        // Unlike a lazy paragraph continuation, an ATX heading interrupts the open
        // paragraph and therefore terminates the ordered list even without an
        // intervening blank line. The following bullets are then a new top-level list,
        // so both the misindented top item and its child are flagged. markdownlint-cli2
        // reports MD007 on the top item (Expected: 0; Actual: 3) and the child
        // (Expected: 2; Actual: 5).
        let rule = MD007ULIndent::new(2);
        let content = "1. ordered\n# heading\n   - child\n     - grandchild\n";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert_eq!(
            result.len(),
            2,
            "a heading terminates the ordered list, so the new top-level list and its child are both checked, got: {result:?}"
        );
        assert!(
            result.iter().any(|w| w.line == 3 && w.message.contains("Expected 0")),
            "the misindented top-level item must be flagged with Expected 0, got: {result:?}"
        );
        assert!(
            result.iter().any(|w| w.line == 4 && w.message.contains("Expected 2")),
            "the misindented child must be flagged with Expected 2, got: {result:?}"
        );
    }

    #[test]
    fn test_issue_638_lazy_continuation_inside_blockquote_keeps_exemption() {
        // Inside a blockquote, a plain continuation line in the same quote is a
        // lazy paragraph continuation of the ordered item, so the list stays open
        // and its sublist remains exempt. markdownlint-cli2 reports 0 MD007 errors;
        // termination must operate in blockquote-content coordinates, not absolute.
        let rule = MD007ULIndent::new(2);
        let content = "> 1. ordered\n> continuation\n>\n>    - child\n>      - grandchild\n";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "a lazy continuation within the same blockquote must keep the sublist exempt, got: {result:?}"
        );
    }

    #[test]
    fn test_issue_638_indented_fence_inside_blockquoted_ordered_item_keeps_exemption() {
        // A fenced code block indented to the ordered item's content column, all
        // within a blockquote, is part of that item. The list stays open and the
        // sublist remains exempt. markdownlint-cli2 reports 0 MD007 errors; the
        // skip-region termination must use blockquote-content-relative indent.
        let rule = MD007ULIndent::new(2);
        let content = "> 1. ordered\n>    ```\n>    code\n>    ```\n>    - child\n>      - grandchild\n";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "an indented fence inside a blockquoted ordered item must keep the sublist exempt, got: {result:?}"
        );
    }

    #[test]
    fn test_issue_638_fenced_code_block_terminates_ordered_list() {
        // A top-level fenced code block (its opening fence not indented into the
        // item) terminates the ordered list. Because the rule skips code-block
        // lines, the stale ordered ancestor must still be cleared so the exemption
        // does not leak to a later list. markdownlint-cli2 flags the misindented
        // child (Expected: 2; Actual: 6).
        let rule = MD007ULIndent::new(2);
        let content = "1. ordered\n```\ncode\n```\n\n   - parent\n      - child\n";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.iter().any(|w| w.line == 7),
            "a top-level fenced code block terminates the ordered list; the child must be flagged, got: {result:?}"
        );
    }

    #[test]
    fn test_issue_638_fenced_code_block_inside_item_keeps_exemption() {
        // A fenced code block indented into the ordered item's content column is
        // part of that item, so the list stays open and the sublist remains exempt.
        // markdownlint-cli2 reports 0 MD007 errors; termination must not over-fire
        // on the code block's interior lines.
        let rule = MD007ULIndent::new(2);
        let content = "1. ordered\n   ```\n   code\n   ```\n   - child\n     - grandchild\n";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "a fenced code block nested inside the item must keep the sublist exempt, got: {result:?}"
        );
    }

    #[test]
    fn test_issue_638_blockquote_terminates_ordered_list() {
        // A top-level blockquote interrupts the open paragraph and terminates the
        // ordered list (it is not indented into the item's content). The later,
        // separately indented unordered list is therefore NOT a sublist of the
        // closed ordered item, so the ordered-ancestor exemption must not leak:
        // the misindented child must still be flagged. markdownlint-cli2 reports
        // MD007 on the child (Expected: 2; Actual: 6).
        let rule = MD007ULIndent::new(2);
        let content = "1. ordered\n> quote\n\n   - parent\n      - child\n";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.iter().any(|w| w.line == 5),
            "blockquote terminates the ordered list, so the child must still be flagged, got: {result:?}"
        );
    }

    #[test]
    fn test_issue_638_blockquote_inside_item_keeps_exemption() {
        // When the blockquote is indented into the ordered item's content column it
        // is part of that item, so the list stays open and its unordered sublist
        // remains exempt. markdownlint-cli2 reports 0 MD007 errors here; the
        // termination must not over-fire on a blockquote nested inside the item.
        let rule = MD007ULIndent::new(2);
        let content = "1. ordered\n   > quote inside item\n   - child\n     - grandchild\n";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "a blockquote nested inside the item must keep the sublist exempt, got: {result:?}"
        );
    }

    #[test]
    fn test_issue_638_exemption_requires_genuine_nesting_under_ordered() {
        // A wide ordered marker ("100. ") has its content at column 5. An unordered
        // bullet indented only 3 spaces is left of that content column, so it is NOT
        // nested under the ordered item but a new top-level list. The ordered-ancestor
        // exemption must not leak through this non-nested bullet to its child: with
        // the ordered item no longer a genuine ancestor, a child that is not aligned
        // to its (as written) parent is still checked, reported and fixed against
        // that parent, never flattened into a sibling.
        let rule = MD007ULIndent::new(2);
        let content = "100. ordered\n   - parent\n      - child\n";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert_eq!(
            line_messages(&result),
            vec![
                (2, separate_list_message(0, 0, 5, 3), false),
                (3, "Expected 5 spaces for indent depth 1, found 6".to_string(), true),
            ],
            "the child of a non-nested bullet must be checked, not exempted"
        );
        assert_eq!(rule.fix(&ctx).unwrap(), "100. ordered\n   - parent\n     - child\n");

        // Aligned to the parent's written content column, the child is correct.
        let aligned = "100. ordered\n   - parent\n     - child\n";
        let ctx = LintContext::new(aligned, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert_eq!(
            line_messages(&result),
            vec![(2, separate_list_message(0, 0, 5, 3), false)],
            "only the parent is reported"
        );
    }

    #[test]
    fn test_issue_638_paragraph_after_fenced_code_closes_ordered_list() {
        // A fenced code block inside an ordered item is not paragraph text, so an
        // unindented line after the closing fence is NOT a lazy paragraph continuation:
        // it closes the list. The later, separately indented bullet list is therefore a
        // new top-level list, not a sublist of the ordered item, so the ordered-ancestor
        // exemption must not leak: the misindented child must still be flagged.
        // (markdownlint-cli2 also flags the parent with Expected: 0; rumdl does not flag
        // indented top-level list items, a separate pre-existing limitation, so we assert
        // only the child here - the part this fix governs.)
        let rule = MD007ULIndent::new(2);
        let content = "1. ordered\n   ```\n   code\n   ```\nnot lazy text\n   - parent\n     - child\n";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.iter().any(|w| w.line == 7),
            "fenced code is not paragraph text, so the list closes and the nested child must still be checked, not exempted; got: {result:?}"
        );
    }

    #[test]
    fn test_issue_638_overlong_ordered_marker_is_lazy_continuation() {
        // CommonMark ordered list markers allow at most 9 digits. A run of 10+ digits
        // (`1234567890.`) is not a valid marker, so the line is a lazy paragraph
        // continuation of the open ordered item, which keeps the list open. The nested
        // bullets remain a sublist under the ordered item and are exempt from MD007.
        // markdownlint-cli2 reports no MD007 warnings here.
        let rule = MD007ULIndent::new(2);
        let content = "1. ordered\n1234567890. this is continuation text\n   - child\n     - grandchild\n";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "an overlong digit run is not a valid ordered marker, so the list stays open and the nested bullets are exempt; got: {result:?}"
        );
    }

    #[test]
    fn test_indented_top_level_list_item_is_flagged() {
        // A top-level unordered list item indented 2 or 3 spaces is a misindented list
        // (4+ spaces would be an indented code block, not a list). markdownlint-cli2
        // flags the top item with "Expected: 0". rumdl must flag it too, not only its
        // children. The default config has start_indented = false, so the expected
        // indent for a depth-0 item is column 0.
        let rule = MD007ULIndent::new(2);
        for indent in 2..=3 {
            let pad = " ".repeat(indent);
            let content = format!("{pad}- parent\n{pad}  - child\n");
            let ctx = LintContext::new(&content, crate::config::MarkdownFlavor::Standard, None);
            let result = rule.check(&ctx).unwrap();
            assert!(
                result.iter().any(|w| w.line == 1),
                "a top-level item indented {indent} spaces must be flagged (Expected 0); got: {result:?}"
            );
        }
    }

    #[test]
    fn test_indented_code_block_bullet_is_not_a_list_item() {
        // Four or more leading spaces at the top level form an indented code block, not a
        // list, so MD007 must not fire. Both rumdl and markdownlint-cli2 stay silent.
        let rule = MD007ULIndent::new(2);
        let content = "    - not a list, this is code\n";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "a 4-space-indented bullet is an indented code block, not a misindented list; got: {result:?}"
        );
    }

    #[test]
    fn test_tab_indent_expands_to_four_column_tabstop() {
        // CommonMark expands a leading tab to the next 4-column tab stop when it helps
        // define block structure. A single-tab-indented sublist therefore sits at visual
        // column 4, which is an over-indent for depth 1 (expected 2). rumdl must report
        // the expanded column (found 4), NOT a raw character count of 1. (markdownlint
        // counts the tab as a single character and reports "Actual 1"; that is incorrect
        // per the CommonMark tab-stop rule, so rumdl deliberately diverges here.)
        let rule = MD007ULIndent::new(2);
        let content = "- a\n\t- b\n";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        let warning = result
            .iter()
            .find(|w| w.line == 2)
            .expect("a tab-indented sublist at column 4 is over-indented for depth 1 and must be flagged");
        assert!(
            warning.message.contains("found 4"),
            "the tab must expand to the 4-column tab stop (found 4), not be counted as one character; got: {}",
            warning.message
        );
    }

    #[test]
    fn test_tab_completing_two_space_indent_to_tabstop_is_accepted() {
        // Two spaces advance to column 2; a following tab then advances to the next
        // 4-column tab stop, landing the sublist marker at column 4 - exactly the
        // expected indent for depth 2. With correct tab-stop math the line is well
        // indented and must produce no warning. (markdownlint miscounts `  \t` as three
        // characters and false-positives with "Actual 3"; rumdl correctly stays silent.)
        let rule = MD007ULIndent::new(2);
        let content = "- a\n  - b\n  \t- c\n";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "`  \\t` expands to column 4, the correct depth-2 indent, so no MD007 warning is expected; got: {result:?}"
        );
    }

    #[test]
    fn test_issue_638_html_comment_terminates_ordered_list() {
        // An HTML comment is a block construct that interrupts the open paragraph and
        // terminates the ordered list, just like a heading or fenced code block. The
        // later, separately indented unordered list is therefore not a sublist of the
        // closed ordered item, so the ordered-ancestor exemption must not leak: the
        // misindented child must still be flagged. markdownlint-cli2 reports MD007 on
        // the child (Expected: 2; Actual: 6).
        let rule = MD007ULIndent::new(2);
        let content = "1. ordered\n<!-- comment -->\n\n   - parent\n      - child\n";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.iter().any(|w| w.line == 5),
            "an HTML comment terminates the ordered list, so the child must still be flagged, got: {result:?}"
        );
    }

    #[test]
    fn test_issue_638_blockquoted_list_item_terminates_ordered_list() {
        // A blockquoted list item that begins left of the ordered item's content
        // column starts a new container and terminates the ordered list (the `>` is
        // not indented into the item). The later, separately indented unordered list
        // is therefore not a sublist of the closed ordered item, so the
        // ordered-ancestor exemption must not leak: the misindented child must still
        // be flagged. markdownlint-cli2 reports MD007 on the child
        // (Expected: 2; Actual: 5).
        let rule = MD007ULIndent::new(2);
        let content = "1. ordered\n> - quote list\n\n   - parent\n     - child\n";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.iter().any(|w| w.line == 5),
            "a blockquoted list item terminates the ordered list, so the child must still be flagged, got: {result:?}"
        );
    }

    #[test]
    fn test_issue_638_deeper_nested_quote_terminates_blockquoted_ordered_list() {
        // A blockquoted ordered item (`> 1. ordered`) is interrupted by a deeper
        // nested quote (`> > quote`). The inner `>` begins left of the ordered
        // item's content column (in the item's own quote coordinate space), so it
        // is a sibling block that closes the ordered list, not a continuation of
        // it. The unordered list that follows inside the same depth-1 quote is
        // therefore a fresh top-level list, not a sublist of the (closed) ordered
        // item, so the ordered-ancestor exemption must NOT leak to it.
        // markdownlint-cli2 (MD007 only) reports the parent (Expected: 0; Actual: 3)
        // and the child (Expected: 2; Actual: 6).
        let rule = MD007ULIndent::new(2);
        let content = "> 1. ordered\n> > quote\n>\n>    - parent\n>       - child\n";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.iter().any(|w| w.line == 4),
            "deeper nested quote closes the ordered list, so the misindented parent must be flagged, got: {result:?}"
        );
        assert!(
            result.iter().any(|w| w.line == 5),
            "the child of the fresh unordered list must be flagged, not exempted, got: {result:?}"
        );
    }

    #[test]
    fn test_issue_638_deeper_quote_list_item_terminates_blockquoted_ordered_list() {
        // Same leak as the deeper-nested-quote case, but the interrupting deeper
        // quote is itself a list item (`> > - quote list`). Its marker begins left
        // of the ordered item's content column (in the item's coordinate space), so
        // it closes the ordered list. The unordered list that follows in the depth-1
        // quote is therefore a fresh top-level list and must not inherit the
        // ordered-ancestor exemption. markdownlint-cli2 reports the parent
        // (Expected: 0; Actual: 3) and the child (Expected: 2; Actual: 6).
        let rule = MD007ULIndent::new(2);
        let content = "> 1. ordered\n> > - quote list\n>\n>    - parent\n>       - child\n";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.iter().any(|w| w.line == 4),
            "a deeper-quote list item closes the ordered list, so the parent must be flagged, got: {result:?}"
        );
        assert!(
            result.iter().any(|w| w.line == 5),
            "the child of the fresh unordered list must be flagged, not exempted, got: {result:?}"
        );
    }

    #[test]
    fn test_issue_638_deeper_quote_indented_into_item_keeps_exemption() {
        // When the deeper quote is indented to (or past) the ordered item's content
        // column, the `> quote` is a child block of the item, so the ordered list
        // stays open and its unordered sublist remains exempt. The termination must
        // not over-fire. markdownlint-cli2 reports 0 MD007 errors here.
        let rule = MD007ULIndent::new(2);
        let content = "> 1. ordered\n>    > quote inside item\n>    - child\n>      - grandchild\n";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "a deeper quote indented into the item must keep the sublist exempt, got: {result:?}"
        );
    }

    #[test]
    fn test_indent4_explicit_with_wide_ordered_parent() {
        // When indent=4 and parent is "100. " (text-aligned=5),
        // both 4-space and 5-space indent should be accepted.
        // The list parser may recognize 4-space as valid nesting under "100."
        let config = MD007Config {
            indent: crate::types::IndentSize::from_const(4),
            start_indented: false,
            start_indent: crate::types::IndentSize::from_const(2),
            style: md007_config::IndentStyle::TextAligned,
            style_explicit: false,
            indent_explicit: true,
        };
        let rule = MD007ULIndent::from_config_struct(config);

        // 5-space indent should pass
        let content = "100. Wide ordered\n     * Bullet at 5 spaces";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "indent=4 under '100.' should accept 5-space indent: {result:?}"
        );

        // 4-space indent should also pass (matches configured indent)
        let content_4 = "100. Wide ordered\n    * Bullet at 4 spaces";
        let ctx = LintContext::new(content_4, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "indent=4 under '100.' should accept 4-space indent: {result:?}"
        );
    }

    /// Maximum list-nesting depth a real CommonMark parser sees in `md`: 1 for a
    /// flat list, 2 for a list nested inside a list item. Guards against indent
    /// "fixes" that silently flatten a child into a sibling.
    fn commonmark_max_list_depth(md: &str) -> usize {
        use pulldown_cmark::{Event, Parser, Tag, TagEnd};
        let (mut depth, mut max) = (0usize, 0usize);
        for event in Parser::new(md) {
            match event {
                Event::Start(Tag::List(_)) => {
                    depth += 1;
                    max = max.max(depth);
                }
                Event::End(TagEnd::List(_)) => depth = depth.saturating_sub(1),
                _ => {}
            }
        }
        max
    }

    #[test]
    fn test_md007_widened_parent_marker_keeps_nested_child() {
        // A non-default MD030 (e.g. `ul-multi = 3`) widens a parent bullet to `-   `,
        // moving its content column to 4. A child aligned to that column (indent 4) is
        // correctly nested in CommonMark, so MD007 must accept it instead of flagging it
        // as over-indented — the old behavior stored the parent's content column as 2 and
        // "fixed" the child to column 2, detaching it into a sibling.
        let rule = MD007ULIndent::default();
        let content = indoc! {"
            -   Parent item
                - Nested item
        "};
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "a child aligned to a widened parent's content column must not be flagged: {result:?}"
        );
        assert_eq!(commonmark_max_list_depth(content), 2, "precondition: source is nested");
        assert_eq!(
            rule.fix(&ctx).unwrap(),
            content,
            "fix must be a no-op for an already correctly nested child"
        );
    }

    #[test]
    fn test_md007_widened_parent_aligns_child_to_content_column() {
        // A child mis-indented under a widened parent is corrected to the parent's
        // content column (4 here), not to the fixed-grid column 2 that would detach it.
        let rule = MD007ULIndent::default();
        let content = indoc! {"
            -   Parent item
                 - Nested item
        "};
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let fixed = rule.fix(&ctx).unwrap();
        assert_eq!(
            fixed,
            indoc! {"
                -   Parent item
                    - Nested item
            "},
            "child must align to the parent's content column 4: {fixed:?}"
        );
        assert_eq!(
            commonmark_max_list_depth(&fixed),
            2,
            "fixed child must remain nested, not flattened to a sibling:\n{fixed}"
        );
    }

    #[test]
    fn test_md007_widened_markers_nested_multiple_levels() {
        // Several levels of widened markers all stay nested: each child aligns to its
        // own parent's widened content column.
        let rule = MD007ULIndent::default();
        let content = indoc! {"
            -   Level 0
                -   Level 1
                    - Level 2
        "};
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "deeply nested widened markers must not be flagged: {result:?}"
        );
        assert_eq!(
            commonmark_max_list_depth(content),
            3,
            "three nesting levels are preserved"
        );
    }

    #[test]
    fn test_md007_default_marker_indent_still_enforced() {
        // Regression guard: the widened-marker handling must not relax the check for
        // ordinary single-space markers. An over-indented child is still flagged and
        // fixed back to the 2-space grid.
        let rule = MD007ULIndent::default();
        let content = indoc! {"
            - Parent item
                - Nested item
        "};
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert_eq!(
            result.len(),
            1,
            "an over-indented child under a normal marker is still flagged: {result:?}"
        );
        assert_eq!(
            rule.fix(&ctx).unwrap(),
            indoc! {"
                - Parent item
                  - Nested item
            "}
        );
    }

    // A bullet whose marker sits left of the preceding ordered item's content
    // column is a separate list, not a child of that item. These tests pin the
    // diagnostics for that shape under every style, and the genuine-child and
    // irregular-item shapes that must keep their previous verdict.

    const SIBLING_REPORT: &str = "1. a\n  - b\n\n10. c\n   - d\n\n10. e\n\nText.\n\n   - f\n";

    fn indent_alone_rule(indent: u8) -> MD007ULIndent {
        MD007ULIndent::from_config_struct(MD007Config {
            indent: crate::types::IndentSize::from_const(indent),
            start_indented: false,
            start_indent: crate::types::IndentSize::from_const(2),
            style: md007_config::IndentStyle::TextAligned,
            style_explicit: false,
            indent_explicit: true,
        })
    }

    fn text_aligned_rule() -> MD007ULIndent {
        MD007ULIndent::from_config_struct(MD007Config {
            indent: crate::types::IndentSize::from_const(2),
            start_indented: false,
            start_indent: crate::types::IndentSize::from_const(2),
            style: md007_config::IndentStyle::TextAligned,
            style_explicit: true,
            indent_explicit: false,
        })
    }

    fn start_indented_rule(start_indent: u8) -> MD007ULIndent {
        MD007ULIndent::from_config_struct(MD007Config {
            indent: crate::types::IndentSize::from_const(2),
            start_indented: true,
            start_indent: crate::types::IndentSize::from_const(start_indent),
            style: md007_config::IndentStyle::TextAligned,
            style_explicit: false,
            indent_explicit: false,
        })
    }

    fn check_standard(rule: &MD007ULIndent, content: &str) -> Vec<LintWarning> {
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        rule.check(&ctx).unwrap()
    }

    fn line_messages(warnings: &[LintWarning]) -> Vec<(usize, String, bool)> {
        warnings
            .iter()
            .map(|w| (w.line, w.message.clone(), w.fix.is_some()))
            .collect()
    }

    fn fix_standard(rule: &MD007ULIndent, content: &str) -> String {
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        rule.fix(&ctx).unwrap()
    }

    fn separate_list_message(expected: usize, depth: usize, nest: usize, found: usize) -> String {
        format!(
            "Expected {expected} spaces for a separate list at indent depth {depth}, or {nest} spaces to nest under the preceding ordered item, found {found}"
        )
    }

    #[test]
    fn grandchild_of_a_sibling_bullet_targets_the_corrected_parent_position() {
        // Bullet b (2 spaces) is left of the ordered content column, so it is a
        // sibling list whose fix is withheld; c and d nest under it.
        let content = "1. a\n  - b\n       - c\n          - d\n";
        let rule = indent_alone_rule(4);
        let result = line_messages(&check_standard(&rule, content));
        assert_eq!(
            result,
            [
                (2, separate_list_message(0, 0, 3, 2), false),
                (3, "Expected 6 spaces for indent depth 1, found 7".to_string(), true),
            ]
        );
        let fixed = fix_standard(&rule, content);
        assert_eq!(fixed, "1. a\n  - b\n      - c\n          - d\n");
        let after = line_messages(&check_standard(&rule, &fixed));
        assert_eq!(after, [(2, separate_list_message(0, 0, 3, 2), false)]);
    }

    fn assert_report_diagnostics(rule: &MD007ULIndent, label: &str) {
        let result = check_standard(rule, SIBLING_REPORT);
        assert_eq!(
            line_messages(&result),
            vec![
                (2, separate_list_message(0, 0, 3, 2), false),
                (5, separate_list_message(0, 0, 4, 3), false),
                (11, "Expected 0 spaces for indent depth 0, found 3".to_string(), true),
            ],
            "{label}: b and d are separate lists (no fix, two targets); f after a paragraph is fixable"
        );
        assert_eq!(
            fix_standard(rule, SIBLING_REPORT),
            "1. a\n  - b\n\n10. c\n   - d\n\n10. e\n\nText.\n\n- f\n",
            "{label}: only f is rewritten"
        );
    }

    #[test]
    fn test_sibling_after_ordered_default_style() {
        assert_report_diagnostics(&MD007ULIndent::default(), "default");
    }

    #[test]
    fn test_sibling_after_ordered_explicit_indent_matches_default() {
        // indent = 2 is the default value; stating it must not change the verdict.
        assert_report_diagnostics(&indent_alone_rule(2), "indent = 2");
    }

    #[test]
    fn test_sibling_after_ordered_text_aligned_style() {
        assert_report_diagnostics(&text_aligned_rule(), "text-aligned");
    }

    #[test]
    fn test_sibling_after_ordered_fixed_style_moves_to_column_zero() {
        let rule = fixed_style_rule(2);
        let result = check_standard(&rule, SIBLING_REPORT);
        assert_eq!(
            line_messages(&result),
            vec![
                (2, "Expected 0 spaces for indent depth 0, found 2".to_string(), true),
                (5, "Expected 0 spaces for indent depth 0, found 3".to_string(), true),
                (11, "Expected 0 spaces for indent depth 0, found 3".to_string(), true),
            ]
        );
        let fixed = fix_standard(&rule, SIBLING_REPORT);
        assert_eq!(fixed, "1. a\n- b\n\n10. c\n- d\n\n10. e\n\nText.\n\n- f\n");
        assert!(
            check_standard(&rule, &fixed).is_empty(),
            "the fixed text must satisfy the rule"
        );
        assert_eq!(fix_standard(&rule, &fixed), fixed, "fixing is idempotent");
    }

    #[test]
    fn test_sibling_after_ordered_under_real_ancestor_uses_its_level() {
        // `a` is nested under `root`, and b sits left of a's content column: b is
        // root's child in a separate list. The target is root's level, not 0.
        let content = "- root\n  1. a\n    - b\n";
        let result = check_standard(&MD007ULIndent::default(), content);
        assert_eq!(
            line_messages(&result),
            vec![(3, separate_list_message(2, 1, 5, 4), false)]
        );
        let result = check_standard(&fixed_style_rule(2), content);
        assert_eq!(
            line_messages(&result),
            vec![(3, "Expected 2 spaces for indent depth 1, found 4".to_string(), true)]
        );
    }

    #[test]
    fn test_sibling_after_ordered_inside_nested_bullet_offers_that_level() {
        // The separate-list target is 4 (inside `inner`), not 0.
        let content = "- root\n  - inner\n    1. a\n      - b\n";
        let result = check_standard(&MD007ULIndent::default(), content);
        assert_eq!(
            line_messages(&result),
            vec![(4, separate_list_message(4, 2, 7, 6), false)]
        );
    }

    #[test]
    fn test_sibling_after_ordered_in_blockquote() {
        let content = "> 1. a\n>   - b\n";
        let result = check_standard(&MD007ULIndent::default(), content);
        assert_eq!(
            line_messages(&result),
            vec![(2, separate_list_message(0, 0, 3, 2), false)]
        );
        let result = check_standard(&fixed_style_rule(2), content);
        assert_eq!(
            line_messages(&result),
            vec![(2, "Expected 0 spaces for indent depth 0, found 2".to_string(), true)]
        );
    }

    #[test]
    fn test_sibling_after_wide_ordered_marker_reports_its_content_column() {
        let content = "100. a\n   - b\n";
        let result = check_standard(&MD007ULIndent::default(), content);
        assert_eq!(
            line_messages(&result),
            vec![(2, separate_list_message(0, 0, 5, 3), false)]
        );
    }

    #[test]
    fn test_sibling_after_ordered_single_target_when_separate_column_is_unusable() {
        // start-indent 4 puts the separate-list column at 4: after a blank line
        // that is indented code, so only the nesting column is offered.
        let rule = start_indented_rule(4);
        let result = check_standard(&rule, "100. a\n\n   - b\n");
        assert_eq!(
            line_messages(&result),
            vec![(
                3,
                "Expected 5 spaces to nest under the preceding ordered item, found 3".to_string(),
                false
            )]
        );
        // start-indent 7 is at or right of the nesting column 3.
        let rule = start_indented_rule(7);
        let result = check_standard(&rule, "1. a\n\n  - b\n");
        assert_eq!(
            line_messages(&result),
            vec![(
                3,
                "Expected 3 spaces to nest under the preceding ordered item, found 2".to_string(),
                false
            )]
        );
    }

    #[test]
    fn test_sibling_after_ordered_silent_when_already_at_its_level() {
        // start-indent 2: a separate list at column 2 is where the bullet belongs.
        let rule = start_indented_rule(2);
        assert!(check_standard(&rule, "1. a\n\n  - b\n").is_empty());
    }

    #[test]
    fn test_sibling_after_ordered_one_space_keeps_fixable_depth_zero() {
        // One space counts as column 0 for nesting, so the existing cleanup
        // already treats this as a top-level bullet with a fixable report.
        let content = "1. a\n - b\n";
        let result = check_standard(&MD007ULIndent::default(), content);
        assert_eq!(
            line_messages(&result),
            vec![(2, "Expected 0 spaces for indent depth 0, found 1".to_string(), true)]
        );
        assert_eq!(fix_standard(&MD007ULIndent::default(), content), "1. a\n- b\n");
    }

    #[test]
    fn test_genuine_children_of_ordered_items_stay_exempt() {
        for content in ["1. a\n   - b\n", "10. c\n    - d\n", "100. e\n     - f\n"] {
            assert!(
                check_standard(&MD007ULIndent::default(), content).is_empty(),
                "default: {content:?}"
            );
            assert!(
                check_standard(&indent_alone_rule(2), content).is_empty(),
                "indent = 2: {content:?}"
            );
            assert!(
                check_standard(&fixed_style_rule(2), content).is_empty(),
                "fixed: {content:?}"
            );
        }
    }

    #[test]
    fn test_nested_ordered_item_keeps_ancestry_for_genuine_descendants() {
        // b at 6 is inside root's list via `a`; the nested ordered item is popped
        // but the outer ordered root still contains the bullet.
        let content = "1. root\n   - a\n     1. sub\n      - b\n";
        assert!(check_standard(&MD007ULIndent::default(), content).is_empty());
        let result = check_standard(&fixed_style_rule(2), content);
        assert_eq!(result.len(), 1);
        assert!(
            result[0].message.contains("Expected 5") && result[0].message.contains("found 6"),
            "{}",
            result[0].message
        );
    }

    #[test]
    fn test_children_of_sibling_bullet_follow_its_written_column() {
        // c is aligned to b's content (4), so it is where it should be even
        // though b itself is reported.
        let content = "1. a\n  - b\n    - c\n      - d\n";
        for (label, rule) in [
            ("default", MD007ULIndent::default()),
            ("indent = 2", indent_alone_rule(2)),
            ("text-aligned", text_aligned_rule()),
        ] {
            let result = check_standard(&rule, content);
            assert_eq!(
                line_messages(&result),
                vec![(2, separate_list_message(0, 0, 3, 2), false)],
                "{label}: only b is reported; its aligned descendants are silent"
            );
        }
    }

    #[test]
    fn test_sibling_bullet_does_not_use_an_ancestor_that_does_not_contain_it() {
        // Neither the ordered item nor the wide root contains the bullet at
        // column 3, so it starts a separate list whose position is column 0.
        let content = "-   root\n  1. a\n   - b\n";
        let result = check_standard(&MD007ULIndent::default(), content);
        assert_eq!(
            line_messages(&result),
            vec![(3, separate_list_message(0, 0, 5, 3), false)]
        );
    }

    #[test]
    fn test_children_of_sibling_bullet_keep_the_configured_indent_step() {
        // With `indent = 4` the children already sit one step right of their
        // written parent, so they are not reported or moved.
        let content = "1. a\n  - b\n      - c\n          - d\n";
        let rule = indent_alone_rule(4);
        let result = check_standard(&rule, content);
        assert_eq!(
            line_messages(&result),
            vec![(2, separate_list_message(0, 0, 3, 2), false)]
        );
        assert_eq!(fix_standard(&rule, content), content);
    }

    #[test]
    fn test_fixed_style_names_the_nesting_position_when_the_separate_list_one_is_unusable() {
        // start_indent places depth 0 at column 3, which is the ordered item's
        // content column: that column nests the bullet instead.
        let rule = MD007ULIndent::from_config_struct(MD007Config {
            indent: crate::types::IndentSize::from_const(4),
            start_indented: true,
            start_indent: crate::types::IndentSize::from_const(3),
            style: md007_config::IndentStyle::Fixed,
            style_explicit: true,
            indent_explicit: true,
        });
        let content = "1. a\n  - b\n";
        let result = check_standard(&rule, content);
        assert_eq!(
            line_messages(&result),
            vec![(
                2,
                "Expected 4 spaces to nest under the preceding ordered item, found 2".to_string(),
                false
            )]
        );
        assert_eq!(fix_standard(&rule, content), content);
        assert!(
            check_standard(&rule, "1. a\n    - b\n").is_empty(),
            "the named position is accepted"
        );
    }

    #[test]
    fn test_bullet_left_of_an_unresolved_bullets_content_is_its_sibling() {
        // c at column 3 is left of b's content column (4), so it is b's sibling,
        // not its child. b stays where it is written, so c is aligned with it.
        let content = "1. a\n  - b\n   - c\n";
        let rule = MD007ULIndent::default();
        let result = check_standard(&rule, content);
        assert_eq!(
            line_messages(&result),
            vec![
                (2, separate_list_message(0, 0, 3, 2), false),
                (3, "Expected 2 spaces for indent depth 0, found 3".to_string(), true),
            ]
        );
        assert_eq!(fix_standard(&rule, content), "1. a\n  - b\n  - c\n");
    }

    #[test]
    fn test_wide_marker_padding_keeps_the_child_verdict() {
        // Five spaces after the marker start an indented code block, so the
        // item's content column is 3 and b at column 3 is its child.
        let content = "1.     ~~~\n\n   - b\n";
        assert!(check_standard(&indent_alone_rule(3), content).is_empty());
    }

    #[test]
    fn test_tab_before_the_marker_keeps_the_child_verdict() {
        // The tab after `>` leaves b in a column the rule does not measure the
        // way CommonMark does (b is a child of a there), so b is not declared
        // a separate list.
        let content = "> 1. a\n>\t  - b\n";
        assert!(check_standard(&indent_alone_rule(2), content).is_empty());
        let result = check_standard(&MD007ULIndent::default(), content);
        assert_eq!(
            line_messages(&result),
            vec![(2, "Expected 3 spaces for indent depth 1, found 2".to_string(), true)]
        );
        // The same bullet written with spaces is measurable and is a separate list.
        let result = check_standard(&MD007ULIndent::default(), "> 1. a\n>   - b\n");
        assert_eq!(
            line_messages(&result),
            vec![(2, separate_list_message(0, 0, 3, 2), false)]
        );
    }

    #[test]
    fn test_every_misaligned_sibling_is_aligned_with_the_first_bullet() {
        // c and d share a column, but the list's column is b's: each of them is
        // reported and one fix pass aligns the whole list.
        let content = "1. a\n  - b\n   - c\n   - d\n";
        let rule = MD007ULIndent::default();
        let result = check_standard(&rule, content);
        assert_eq!(
            line_messages(&result),
            vec![
                (2, separate_list_message(0, 0, 3, 2), false),
                (3, "Expected 2 spaces for indent depth 0, found 3".to_string(), true),
                (4, "Expected 2 spaces for indent depth 0, found 3".to_string(), false),
            ]
        );
        let applied = crate::utils::fix_utils::apply_warning_fixes(content, &result[1..2]).unwrap();
        assert_eq!(applied, "1. a\n  - b\n  - c\n  - d\n");
        assert_eq!(fix_standard(&rule, content), applied);
    }

    #[test]
    fn test_later_siblings_of_an_unresolved_bullet_are_judged_against_it() {
        // One report for the list after `1. a`; its other bullets are aligned
        // with the first, at its column or at the separate-list column.
        let rule = MD007ULIndent::default();
        for content in [
            "1. a\n  - b\n  - c\n  - d\n",
            "1. a\n  - b\n    - child\n  - c\n",
            "1. a\n  - b\n\n- c\n",
        ] {
            let result = check_standard(&rule, content);
            assert_eq!(
                line_messages(&result),
                vec![(2, separate_list_message(0, 0, 3, 2), false)],
                "{content:?}"
            );
            assert_eq!(fix_standard(&rule, content), content, "{content:?}");
        }
    }

    #[test]
    fn test_configured_indent_step_never_leaves_the_unresolved_parents_content() {
        // `indent = 1` would put c at column 3, left of b's content column 4
        // where it is b's sibling; column 4 is the first child position.
        let content = "1. a\n  - b\n    - c\n";
        let result = check_standard(&indent_alone_rule(1), content);
        assert_eq!(
            line_messages(&result),
            vec![(2, separate_list_message(0, 0, 3, 2), false)]
        );
    }

    #[test]
    fn test_fixed_style_judges_adjacent_siblings_after_an_ordered_item_as_one_list() {
        let rule = MD007ULIndent::from_config_struct(MD007Config {
            indent: crate::types::IndentSize::from_const(2),
            start_indented: false,
            start_indent: crate::types::IndentSize::from_const(2),
            style: md007_config::IndentStyle::Fixed,
            style_explicit: true,
            indent_explicit: true,
        });
        let content = "1. a\n  - b\n   - c\n";
        let result = check_standard(&rule, content);
        assert_eq!(
            line_messages(&result),
            vec![
                (2, "Expected 0 spaces for indent depth 0, found 2".to_string(), true),
                (3, "Expected 0 spaces for indent depth 0, found 3".to_string(), false),
            ]
        );
        assert_eq!(fix_standard(&rule, content), "1. a\n- b\n- c\n");
    }

    #[test]
    fn test_misaligned_child_of_sibling_bullet_is_fixable_against_its_written_parent() {
        let content = "1. a\n  - b\n     - c\n";
        for (label, rule) in [
            ("default", MD007ULIndent::default()),
            ("indent = 2", indent_alone_rule(2)),
            ("text-aligned", text_aligned_rule()),
        ] {
            let result = check_standard(&rule, content);
            assert_eq!(
                line_messages(&result),
                vec![
                    (2, separate_list_message(0, 0, 3, 2), false),
                    (3, "Expected 4 spaces for indent depth 1, found 5".to_string(), true),
                ],
                "{label}"
            );
            assert_eq!(
                fix_standard(&rule, content),
                "1. a\n  - b\n    - c\n",
                "{label}: the child moves to b's content column, b is untouched"
            );
        }
    }

    #[test]
    fn test_fixed_style_child_of_sibling_bullet_follows_the_corrected_parent() {
        let rule = fixed_style_rule(2);
        let content = "1. a\n  - b\n    - c\n";
        let result = check_standard(&rule, content);
        assert_eq!(
            line_messages(&result),
            vec![
                (2, "Expected 0 spaces for indent depth 0, found 2".to_string(), true),
                (3, "Expected 2 spaces for indent depth 1, found 4".to_string(), false),
            ]
        );
        let applied = crate::utils::fix_utils::apply_warning_fixes(content, &result[..1]).unwrap();
        assert_eq!(applied, "1. a\n- b\n  - c\n");
        assert_eq!(fix_standard(&rule, content), applied);
    }

    #[test]
    fn test_bullet_after_blank_start_ordered_item_keeps_written_column_verdict() {
        // An ordered item with nothing after its marker has CommonMark content
        // column 3, but its written column is 6. Such items are not judged by the
        // written column: with indent = 4 the bullet at 4 is a child and stays
        // silent.
        let content = "1.    \n    - b\n";
        assert!(check_standard(&indent_alone_rule(4), content).is_empty());
    }

    #[test]
    fn test_irregular_items_are_not_judged_by_their_written_content_column() {
        // A tab after the ordered marker or a bullet without content has no
        // reliable written content column, so these shapes are outside the
        // sibling handling and keep the nesting-based verdict (whose fix the structure guard drops).
        let tab_after_marker = check_standard(&MD007ULIndent::default(), "1.\ta\n  - b\n");
        assert_eq!(
            line_messages(&tab_after_marker),
            vec![(2, "Expected 4 spaces for indent depth 1, found 2".to_string(), false)]
        );
        let bare_bullet = check_standard(&MD007ULIndent::default(), "1. a\n  -\n");
        assert_eq!(
            line_messages(&bare_bullet),
            vec![(2, "Expected 3 spaces for indent depth 1, found 2".to_string(), false)]
        );
    }

    #[test]
    fn test_mkdocs_fixed_alternative_under_ordered_parent_is_accepted() {
        // MkDocs needs marker + 4 under an ordered item (primary expectation 4);
        // an explicit indent of 5 is accepted as the alternative.
        let rule = indent_alone_rule(5);
        let content = "1. a\n     - b\n";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::MkDocs, None);
        let result = rule.check(&ctx).unwrap();
        assert!(result.is_empty(), "{result:?}");
        let ctx = LintContext::new("1. a\n      - b\n", crate::config::MarkdownFlavor::MkDocs, None);
        assert_eq!(rule.check(&ctx).unwrap().len(), 1, "6 is neither 4 nor 5");
    }

    /// A file can be MkDocs while the global flavor is not (`per-file-flavor`), so the
    /// Python-Markdown indentation requirements must follow the file's flavor. A rule
    /// built under the standard global flavor has to check and fix a MkDocs file
    /// exactly as a rule built under a global MkDocs flavor does.
    #[test]
    fn test_mkdocs_file_flavor_matches_global_mkdocs_flavor() {
        use crate::config::{Config, MarkdownFlavor, RuleConfig};

        let with_md007 = |global: MarkdownFlavor, md007: &str| {
            let mut config = Config::default();
            config.global.flavor = global;
            if !md007.is_empty() {
                config.rules.insert(
                    "MD007".into(),
                    RuleConfig {
                        severity: None,
                        values: toml::from_str(md007).unwrap(),
                    },
                );
            }
            MD007ULIndent::from_config(&config)
        };
        let documents = [
            "- item\n    - nested\n        - deeper\n",
            "- item\n  - nested\n",
            "- item\n   - nested\n",
            "1. step\n\n    - nested\n",
            "* a\n    * b\n\n    continuation\n",
        ];
        for md007 in [
            "",
            "indent = 2",
            "style = \"text-aligned\"",
            "indent = 3\nstyle = \"fixed\"",
        ] {
            let per_file = with_md007(MarkdownFlavor::Standard, md007);
            let global = with_md007(MarkdownFlavor::MkDocs, md007);
            for content in documents {
                let ctx = LintContext::new(content, MarkdownFlavor::MkDocs, None);
                let messages = |rule: &dyn Rule| -> Vec<String> {
                    rule.check(&ctx)
                        .unwrap()
                        .into_iter()
                        .map(|w| format!("{}:{} {}", w.line, w.column, w.message))
                        .collect()
                };
                assert_eq!(
                    messages(per_file.as_ref()),
                    messages(global.as_ref()),
                    "config {md007:?}, content {content:?}"
                );
                assert_eq!(
                    per_file.fix(&ctx).unwrap(),
                    global.fix(&ctx).unwrap(),
                    "config {md007:?}, content {content:?}"
                );
            }
        }

        // The 4-space nesting Python-Markdown requires is clean on a MkDocs file and
        // still flagged on a standard one by the same rule.
        let rule = with_md007(MarkdownFlavor::Standard, "");
        let content = "- item\n    - nested\n";
        let mkdocs = LintContext::new(content, MarkdownFlavor::MkDocs, None);
        assert!(rule.check(&mkdocs).unwrap().is_empty());
        let standard = LintContext::new(content, MarkdownFlavor::Standard, None);
        assert_eq!(rule.check(&standard).unwrap().len(), 1);
    }
}
