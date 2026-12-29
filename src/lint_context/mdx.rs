//! MDX syntax, shared by context classification and link consumers.
//!
//! CommonMark's HTML events cannot describe JSX children: blank lines have no
//! bearing on whether those children are Markdown. Parse MDX once and use its
//! source positions, including for expressions and attributes on mixed lines.

use super::flavor_detection::js_literal_end;
use super::line_computation::spanned_lines;
use super::{
    FootnoteRef, HtmlTag, JsxElement, JsxListItem, LineInfo, ParsedImage, ParsedLink, ReferenceDef, SourcePositions,
};
use crate::mdx_parser as markdown;
use crate::utils::code_block_utils::{CodeBlockDetail, Enclosure};
use markdown::mdast::{AttributeContent, AttributeValue, Node, ReferenceKind};
use pulldown_cmark::LinkType;
use std::borrow::Cow;
use std::cell::Cell;
use std::collections::HashMap;
use std::panic::AssertUnwindSafe;
use std::sync::Once;

pub(super) struct MdxContext {
    root: Node,
    image_labels: Vec<(usize, usize)>,
    pub code_blocks: Vec<(usize, usize)>,
    code_block_details: Vec<CodeBlockDetail>,
    pub code_spans: Vec<(usize, usize)>,
    pub(super) sentence_delimiters: Vec<(usize, usize, usize)>,
    pub expressions: Vec<(usize, usize)>,
    pub comments: Vec<(usize, usize)>,
    text: Vec<(usize, usize)>,
    jsx: Vec<(usize, usize)>,
    /// Every JSX flow element, nested ones included, in source order.
    jsx_flow: Vec<(usize, usize)>,
    lists: Vec<(usize, usize)>,
    list_items: Vec<(usize, usize)>,
    thematic_break_starts: Vec<usize>,
    pub(super) esm: Vec<(usize, usize)>,
    /// Byte ranges of the tables markdown-rs reads, JSX-wrapped ones included
    pub(super) tables: Vec<(usize, usize)>,
}

impl Drop for MdxContext {
    fn drop(&mut self) {
        // Traversal is iterative, and releasing a deeply nested JSX tree must
        // be too. Empty each node before its ordinary destructor runs. The
        // children accessor covers every field that owns further nodes.
        let Some(children) = self.root.children_mut() else {
            return;
        };
        let mut pending = std::mem::take(children);
        while let Some(mut node) = pending.pop() {
            if let Some(children) = node.children_mut() {
                pending.append(children);
            }
        }
    }
}

thread_local! {
    /// Set only while `parse_without_crashing` is inside the MDX parser.
    static RECOVERING_FROM_MDX_PARSE: Cell<bool> = const { Cell::new(false) };
}

/// Run the MDX parser, answering a parser panic the same way as a parse error.
///
/// Known malformed-JSX failures return errors in the bundled parser. Retain
/// this boundary as a last resort for other upstream parser assertions, so
/// incomplete editor input can still use the recovery context.
///
/// The panic report is suppressed for this call alone. It names a crash that
/// did not happen, and printing it also captures a backtrace, which costs more
/// than the parse. The flag is thread-local and set only around the parser, so
/// panics from anywhere else still report in full.
fn parse_without_crashing<T, E: ToString>(parse: impl FnOnce() -> Result<T, E>) -> Result<T, String> {
    static INSTALL_HOOK: Once = Once::new();
    INSTALL_HOOK.call_once(|| {
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            if !RECOVERING_FROM_MDX_PARSE.get() {
                previous(info);
            }
        }));
    });

    struct Guard;
    impl Drop for Guard {
        fn drop(&mut self) {
            RECOVERING_FROM_MDX_PARSE.set(false);
        }
    }

    RECOVERING_FROM_MDX_PARSE.set(true);
    let guard = Guard;
    let parsed = std::panic::catch_unwind(AssertUnwindSafe(parse));
    drop(guard);

    match parsed {
        Ok(result) => result.map_err(|error| error.to_string()),
        Err(_) => Err("MDX parser panicked on malformed syntax".to_string()),
    }
}

impl super::LintContext<'_> {
    /// This tokenizer recognizes any case-insensitive Type-1 end tag.
    /// The primary parser waits for the opening name in lowercase.
    pub(crate) fn commonmark_html_ranges(&self, extended: bool) -> Option<markdown::CommonMarkSpans> {
        let mut options = markdown::ParseOptions::default();
        let source = self.parser_input();
        let mut input = Cow::Borrowed(source);
        if extended {
            options.constructs.gfm_footnote_definition = true;
            options.constructs.gfm_label_start_footnote = true;
            options.constructs.math_flow = true;
            options.constructs.math_text = true;
            // Python-Markdown permits spaces in note labels. Preserve byte
            // offsets while letting the GFM reader see those definitions.
            if source.contains("[^") {
                static LABEL: std::sync::LazyLock<regex::Regex> =
                    std::sync::LazyLock::new(|| regex::Regex::new(r"\[\^[^\]\r\n]+\]:").unwrap());
                input = LABEL.replace_all(source, |m: &regex::Captures<'_>| m[0].replace([' ', '\t'], "_"));
            }
        }
        if self.flavor == crate::config::MarkdownFlavor::MkDocs && input.contains(r"\<") {
            // Python-Markdown keeps the backslash as text and parses the
            // tag. Keep the same byte offsets in the CommonMark probe.
            input = Cow::Owned(input.replace(r"\<", "!<"));
        }
        parse_without_crashing(|| markdown::commonmark_html_ranges(&input, &options)).ok()
    }
}

/// Compare parsed structure and literal values independently of source positions.
/// Renumbering may also change the start value of an ordered list.
pub(crate) fn structure_signature(content: &str, allow_list_start: bool) -> Option<String> {
    let mut root = parse_for_structure(content)?;
    strip_positions(&mut root, allow_list_start);
    Some(format!("{root:?}"))
}

pub(crate) struct MdxGuardSource {
    pub body_start: usize,
    pub signature: String,
    pub blocks: Vec<std::ops::Range<usize>>,
}

/// Collect the original signature and the source ranges used to isolate unsafe
/// edits in one parse. A list is one block so its sibling and parent relationships
/// participate in the comparison.
pub(super) fn guard_source(body: &str, body_start: usize, allow_list_start: bool) -> Option<MdxGuardSource> {
    fn collect(node: &Node, content: &str, ranges: &mut Vec<std::ops::Range<usize>>) {
        for child in node.children().into_iter().flatten() {
            let container = matches!(child, Node::Blockquote(_));
            if container && child.children().is_some_and(|c| !c.is_empty()) {
                collect(child, content, ranges);
                continue;
            }
            let Some(position) = child.position() else { continue };
            let start = content[..position.start.offset].rfind('\n').map_or(0, |i| i + 1);
            let end = content[position.end.offset..]
                .find('\n')
                .map_or(content.len(), |i| position.end.offset + i);
            match ranges.last_mut() {
                // Blocks that share a line are one range, so ranges never overlap.
                Some(last) if start < last.end => last.end = last.end.max(end),
                _ => ranges.push(start..end),
            }
        }
    }
    let mut root = parse_for_structure(body)?;
    let mut blocks = Vec::new();
    collect(&root, body, &mut blocks);
    for block in &mut blocks {
        block.start += body_start;
        block.end += body_start;
    }
    strip_positions(&mut root, allow_list_start);
    Some(MdxGuardSource {
        body_start,
        signature: format!("{root:?}"),
        blocks,
    })
}

fn parse_for_structure(content: &str) -> Option<Node> {
    let options = mdx_parse_options();
    parse_without_crashing(|| markdown::to_mdast(content, &options)).ok()
}

fn mdx_parse_options() -> markdown::ParseOptions {
    let mut options = markdown::ParseOptions::mdx();
    options.mdx_expression_parse = Some(Box::new(parse_expression));
    options.mdx_esm_parse = Some(Box::new(parse_esm));
    options.constructs.gfm_table = true;
    options.constructs.gfm_strikethrough = true;
    options.constructs.gfm_task_list_item = true;
    options.constructs.gfm_footnote_definition = true;
    options.constructs.gfm_label_start_footnote = true;
    options
}

fn strip_positions(node: &mut Node, allow_list_start: bool) {
    if let Some(position) = node.position_mut() {
        *position = markdown::unist::Position::new(1, 1, 0, 1, 1, 0);
    }
    // The stops of an expression say where each slice of it sits in the source,
    // which is a position too.
    match node {
        Node::List(list) if allow_list_start && list.ordered => list.start = None,
        Node::MdxFlowExpression(expression) => expression.stops.clear(),
        Node::MdxTextExpression(expression) => expression.stops.clear(),
        Node::MdxjsEsm(esm) => esm.stops.clear(),
        Node::MdxJsxFlowElement(element) => strip_attribute_stops(&mut element.attributes),
        Node::MdxJsxTextElement(element) => strip_attribute_stops(&mut element.attributes),
        _ => {}
    }
    if let Some(children) = node.children_mut() {
        for child in children {
            strip_positions(child, allow_list_start);
        }
    }
}

fn strip_attribute_stops(attributes: &mut [AttributeContent]) {
    for attribute in attributes {
        match attribute {
            AttributeContent::Expression(expression) => expression.stops.clear(),
            AttributeContent::Property(property) => {
                if let Some(AttributeValue::Expression(expression)) = &mut property.value {
                    expression.stops.clear();
                }
            }
        }
    }
}

fn nodes(root: &Node) -> impl Iterator<Item = &Node> {
    let mut stack = vec![root];
    std::iter::from_fn(move || {
        let node = stack.pop()?;
        if let Some(children) = node.children() {
            stack.extend(children.iter().rev());
        }
        Some(node)
    })
}

impl MdxContext {
    /// Tag ranges from native JSX nodes exclude their child Markdown. Attribute
    /// expressions already have JavaScript-aware source ranges, so an arrow,
    /// regex or nested JSX element in a prop cannot end the outer opening tag.
    pub(super) fn html_tags(&self, content: &str, lines: &[LineInfo]) -> (Vec<HtmlTag>, Vec<HtmlTag>) {
        let mut html = Vec::new();
        let mut components = Vec::new();
        let mut positions = SourcePositions::new(content, lines);
        for node in nodes(&self.root) {
            let (name, position) = match node {
                Node::MdxJsxFlowElement(element) => (&element.name, &element.position),
                Node::MdxJsxTextElement(element) => (&element.name, &element.position),
                _ => continue,
            };
            let (Some(name), Some(position)) = (name, position) else {
                // Fragments have no attributes or tag name to classify.
                continue;
            };
            let start = position.start.offset;
            let end = position.end.offset;
            let Some(open_end) = jsx_tag_end(content, start, end, &self.expressions) else {
                continue;
            };
            let self_closing = content[start..open_end - 1].trim_end().ends_with('/');
            let closing = if self_closing {
                None
            } else {
                content[open_end..end].rfind("</").and_then(|relative| {
                    let close_start = open_end + relative;
                    content[close_start..end]
                        .find('>')
                        .map(|relative_end| (close_start, close_start + relative_end + 1, true, false))
                })
            };
            let is_component =
                name.contains('.') || (!name.contains(':') && name.chars().next().is_some_and(char::is_uppercase));
            let tags = if is_component { &mut components } else { &mut html };
            for (tag_start, tag_end, is_closing, is_self_closing) in
                std::iter::once((start, open_end, false, self_closing)).chain(closing)
            {
                let (index, line, start_col) = positions.position(tag_start);
                let end_col = positions.column_on_line(index, tag_end);
                tags.push(HtmlTag {
                    line,
                    start_col,
                    end_col,
                    byte_offset: tag_start,
                    byte_end: tag_end,
                    tag_name: name.to_lowercase(),
                    is_closing,
                    is_self_closing,
                });
            }
        }
        // Walking the AST visits an outer closing tag before its children.
        html.sort_unstable_by_key(|tag| tag.byte_offset);
        components.sort_unstable_by_key(|tag| tag.byte_offset);
        (html, components)
    }

    pub(super) fn parse(content: &str, body_start: usize) -> Option<Self> {
        Self::parse_with_definitions(content, body_start, markdown::DocumentLabels::default())
    }

    /// Sort and merge ranges that overlap, so nested ranges collapse into the
    /// outermost one. The input arrives in source order.
    fn merge_ranges(ranges: impl Iterator<Item = (usize, usize)>) -> Vec<(usize, usize)> {
        let mut merged: Vec<(usize, usize)> = Vec::new();
        for (start, end) in ranges {
            match merged.last_mut() {
                Some(last) if start < last.1 => last.1 = last.1.max(end),
                _ => merged.push((start, end)),
            }
        }
        merged
    }

    /// The index of the disjoint, sorted range holding `pos`.
    fn range_containing(ranges: &[(usize, usize)], pos: usize) -> Option<usize> {
        let index = ranges.partition_point(|&(start, _)| start <= pos).checked_sub(1)?;
        (pos < ranges[index].1).then_some(index)
    }

    #[cfg(test)]
    pub(super) fn parse_for_test(content: &str, ctx: &super::LintContext<'_>) -> Option<Self> {
        let body_start = ctx
            .line_offsets
            .get(ctx.front_matter_end_line())
            .copied()
            .unwrap_or(content.len());
        Self::parse(content, body_start)
    }

    pub(super) fn parse_with_definitions(
        content: &str,
        body_start: usize,
        definitions: markdown::DocumentLabels<'_>,
    ) -> Option<Self> {
        // Front matter is metadata, not MDX. Mask it without changing source
        // offsets or line endings.
        let mut input = content.as_bytes().to_vec();
        for byte in &mut input[..body_start] {
            if !matches!(*byte, b'\n' | b'\r') {
                *byte = b' ';
            }
        }
        let options = mdx_parse_options();
        let source = std::str::from_utf8(&input).expect("masked UTF-8");
        let markdown::ParsedMdx {
            root,
            image_labels,
            attribute_ranges,
            fences,
        } = match parse_without_crashing(|| markdown::parse_with_source_facts(source, &options, definitions)) {
            Ok(parsed) => parsed,
            Err(error) => {
                log::debug!("MDX syntax unavailable; retaining recovery context: {error}");
                return None;
            }
        };
        let mut fences = fences.into_iter().peekable();
        let mut ctx = Self {
            root,
            image_labels,
            code_blocks: Vec::new(),
            code_block_details: Vec::new(),
            code_spans: Vec::new(),
            sentence_delimiters: Vec::new(),
            expressions: attribute_ranges,
            comments: Vec::new(),
            text: Vec::new(),
            jsx: Vec::new(),
            jsx_flow: Vec::new(),
            lists: Vec::new(),
            list_items: Vec::new(),
            thematic_break_starts: Vec::new(),
            esm: Vec::new(),
            tables: Vec::new(),
        };
        let has_multiple_spaces = content.contains("  ");
        for node in nodes(&ctx.root) {
            let Some(pos) = node.position() else { continue };
            let range = (pos.start.offset, pos.end.offset);
            match node {
                Node::Code(code) => {
                    ctx.code_blocks.push(range);
                    if let Some((_, closed)) = fences.next_if(|&(start, _)| start == range.0) {
                        let (start, mut end) = range;
                        // An unclosed fence owns the line ending before EOF
                        // or the next container, just as CommonMark does.
                        if !closed {
                            if content[end..].starts_with("\r\n") {
                                end += 2;
                            } else if content[end..].starts_with(['\n', '\r']) {
                                end += 1;
                            }
                        }
                        let mut info_string = code.lang.clone().unwrap_or_default();
                        if let Some(meta) = &code.meta {
                            info_string.push(' ');
                            info_string.push_str(meta);
                        }
                        ctx.code_block_details.push(CodeBlockDetail {
                            start,
                            end,
                            is_fenced: true,
                            info_string,
                            content_column: None,
                            closed,
                            enclosing: Vec::new(),
                        });
                    }
                }
                Node::List(_) => ctx.lists.push(range),
                Node::ListItem(_) => ctx.list_items.push(range),
                Node::ThematicBreak(_) => ctx.thematic_break_starts.push(range.0),
                Node::InlineCode(_) => ctx.code_spans.push(range),
                Node::Emphasis(_) | Node::Strong(_) | Node::Delete(_) if has_multiple_spaces => {
                    let width = match node {
                        Node::Strong(_) => 2,
                        Node::Delete(_) if content[range.0..range.1].starts_with("~~") => 2,
                        _ => 1,
                    };
                    ctx.sentence_delimiters.push((range.0, range.1, width));
                }
                Node::Text(_) => ctx.text.push(range),
                Node::MdxjsEsm(_) => ctx.esm.push(range),
                Node::Table(_) => ctx.tables.push(range),
                Node::MdxJsxFlowElement(_) => {
                    ctx.jsx_flow.push(range);
                    if ctx.jsx.last().is_none_or(|&(_, end)| range.0 >= end) {
                        ctx.jsx.push(range);
                    }
                }
                Node::MdxJsxTextElement(_) => {
                    if ctx.jsx.last().is_none_or(|&(_, end)| range.0 >= end) {
                        ctx.jsx.push(range);
                    }
                }
                Node::MdxFlowExpression(_) | Node::MdxTextExpression(_) => {
                    if crate::utils::mdx_comments::is_comment_only_expression(&content[range.0..range.1]) {
                        ctx.comments.push(range);
                    } else {
                        ctx.expressions.push(range);
                    }
                }
                _ => {}
            }
        }
        ctx.expressions.sort_unstable();
        Some(ctx)
    }

    pub(super) fn javascript_ranges(&self) -> impl Iterator<Item = (usize, usize)> + '_ {
        self.expressions.iter().chain(&self.comments).chain(&self.esm).copied()
    }

    /// The template literals in the JavaScript, sorted. One within another splits it.
    pub(super) fn template_literals(&self, content: &str) -> Vec<(usize, usize)> {
        let mut literals = Vec::new();
        for &(start, end) in self.expressions.iter().chain(&self.esm) {
            let code = &content[start..end];
            if !code.contains('`') {
                continue;
            }
            let last_comment_end = code.rfind("*/").map_or(0, |start| start + 2);
            let mut pos = 0;
            while pos < code.len() {
                let Some(literal_end) = js_literal_end(code, last_comment_end, pos) else {
                    pos += 1;
                    continue;
                };
                if code.as_bytes()[pos] == b'`' {
                    literals.push((start + pos, start + literal_end));
                }
                pos = literal_end;
            }
        }
        literals.sort_unstable();
        literals
    }

    pub(super) fn take_code_block_details(
        &mut self,
        content: &str,
        shared: Vec<CodeBlockDetail>,
    ) -> Vec<CodeBlockDetail> {
        let mut native = std::mem::take(&mut self.code_block_details);
        let mut shared = shared.into_iter().peekable();
        for detail in &mut native {
            while shared.next_if(|old| old.start < detail.start).is_some() {}
            // Reuse modeled quote and list prefixes only for a block both
            // parsers agree on. Prefix-sensitive consumers treat the others
            // as opaque rather than guessing how to rewrite their markers.
            let previous = shared.next_if(|old| {
                let suffix = &content[old.end.min(detail.end)..old.end.max(detail.end)];
                old.is_fenced
                    && old.start == detail.start
                    && old.closed == detail.closed
                    && (suffix.is_empty()
                        || (detail.closed && suffix.bytes().all(|byte| matches!(byte, b' ' | b'\t' | b'\r' | b'\n'))))
            });
            if let Some(previous) = previous {
                *detail = previous;
            } else {
                detail.enclosing.push(Enclosure::Opaque { end: detail.end });
            }
        }
        native
    }

    /// Each ordered list owns its direct item markers, including when a nested
    /// list opens on the same line as the item containing it.
    pub(super) fn ordered_lists(&self, content: &str, lines: &[LineInfo]) -> Vec<super::CommonMarkOrderedListInfo> {
        nodes(&self.root)
            .filter_map(|node| {
                let Node::List(list) = node else { return None };
                let start_value = u64::from(list.start?);
                let items: Vec<_> = list
                    .children
                    .iter()
                    .filter_map(|child| {
                        let start = child.position()?.start.offset;
                        let item = super::OrderedItemSource::at(content, lines, start)?;
                        let line = &lines[item.line_num - 1];
                        (!line.in_math_block && !line.in_mkdocstrings && !line.in_html_comment).then_some(item)
                    })
                    .collect();
                (!items.is_empty()).then_some(super::CommonMarkOrderedListInfo { start_value, items })
            })
            .collect()
    }

    /// Every list item in the content of a JSX element, in source order.
    pub(super) fn jsx_list_items(&self, content: &str, lines: &[LineInfo]) -> Vec<JsxListItem> {
        if self.jsx_flow.is_empty() || self.lists.is_empty() {
            return Vec::new();
        }
        let mut items = HashMap::new();
        // Each open list or element: where it ends, the line where the outermost list
        // in the innermost element starts, and whether it is a list nested in that one.
        let mut open: Vec<(usize, Option<(usize, bool)>)> = Vec::new();
        for node in nodes(&self.root) {
            if !matches!(node, Node::MdxJsxFlowElement(_) | Node::List(_) | Node::ListItem(_)) {
                continue;
            }
            let Some(position) = node.position() else { continue };
            let start = Self::marker_offset(content, position.start.offset);
            let line = lines.partition_point(|line| line.byte_offset <= start);
            while open.pop_if(|(end, _)| *end <= start).is_some() {}
            let list = open.last().and_then(|&(_, list)| list);
            match node {
                Node::List(_) => {
                    let list = list.map_or((line, false), |(root, _)| (root, true));
                    open.push((position.end.offset, Some(list)));
                }
                Node::ListItem(_) => {
                    items.entry(line).or_insert(list);
                }
                _ => open.push((position.end.offset, None)),
            }
        }
        (1..)
            .zip(lines)
            .filter(|(_, info)| info.list_item.is_some() && info.list_element().is_some())
            .map(|(line, _)| {
                // An item that only the line scan reads is measured from itself.
                let (root, nested) = items
                    .get(&line)
                    .copied()
                    .flatten()
                    .filter(|(root, _)| lines[root - 1].list_item.is_some())
                    .unwrap_or((line, false));
                JsxListItem { line, root, nested }
            })
            .collect()
    }

    /// Where the marker of a list item the MDX tree starts at `start` stands.
    /// The tree starts an item at the beginning of its line's indentation, and
    /// of its quote markers, while the CommonMark code ranges start at the
    /// marker. A position test has to read the marker, or the first item of an
    /// indented block is placed differently from the items after it.
    fn marker_offset(content: &str, start: usize) -> usize {
        start
            + content[start..]
                .bytes()
                .take_while(|b| matches!(b, b' ' | b'\t' | b'>'))
                .count()
    }

    /// Whether a node starting here may change what the line-level scans read:
    /// the start is in code the CommonMark parse reads past its end, or outside
    /// every JSX element.
    fn applies_at(&self, commonmark_code: &[(usize, usize)], start: usize) -> bool {
        super::LintContext::binary_search_ranges(commonmark_code, start)
            || !super::LintContext::binary_search_ranges(&self.jsx, start)
    }

    /// Flag the lines that hold nothing but a thematic break the MDX tree reads.
    /// CommonMark takes a run indented four or more columns for text, which the
    /// line text alone cannot tell apart. A break sharing its line with a
    /// container marker (`- ***`, `[^a]: ***`) is not flagged, as the flag
    /// stands for the whole line.
    pub(super) fn apply_thematic_breaks(
        &self,
        content: &str,
        lines: &mut [LineInfo],
        commonmark_code: &[(usize, usize)],
    ) {
        let unplaced = Self::merge_ranges(self.list_items.iter().copied().filter(|&(item_start, _)| {
            lines[lines.partition_point(|l| l.byte_offset <= item_start) - 1]
                .list_item
                .is_none()
        }));
        for &start in &self.thematic_break_starts {
            if !self.applies_at(commonmark_code, Self::marker_offset(content, start)) {
                continue;
            }
            let idx = lines.partition_point(|line| line.byte_offset <= start) - 1;
            let line = &lines[idx];
            let text = line.content(content);
            let leading = text.len() - text.trim_start_matches([' ', '\t']).len();
            // A break inside an item the item pass left unplaced belongs to
            // that item, which the container checks cannot see.
            let in_unplaced_item = Self::range_containing(&unplaced, start).is_some();
            let line = &mut lines[idx];
            if !in_unplaced_item
                && start - line.byte_offset <= leading
                && !line.in_math_block
                && !line.in_mkdocstrings
                && !line.in_html_comment
                && !line.in_front_matter
                && super::is_horizontal_rule_content(text.trim_matches([' ', '\t', '\r']))
            {
                line.is_horizontal_rule = true;
            }
        }
    }

    /// The outermost lists, merged, that hold an item a tab indents under a
    /// paragraph. The MDX tree nests such an item where @mdx-js/mdx makes it a
    /// sibling, so no item of that list, nested ones included, is placed from
    /// the tree outside code.
    fn tab_indented_lists(
        &self,
        content: &str,
        lines: &[LineInfo],
        commonmark_code: &[(usize, usize)],
    ) -> Vec<(usize, usize)> {
        let outermost = Self::merge_ranges(self.lists.iter().copied());
        let mut tainted: Vec<usize> = Vec::new();
        for &(start, _) in &self.list_items {
            if super::LintContext::binary_search_ranges(commonmark_code, Self::marker_offset(content, start)) {
                continue;
            }
            let line = &lines[lines.partition_point(|l| l.byte_offset <= start) - 1];
            let marker = &line.content(content)[start - line.byte_offset..];
            let indent = marker.len() - marker.trim_start_matches([' ', '\t']).len();
            if marker[..indent].contains('\t')
                && let Some(list) = Self::range_containing(&outermost, start)
            {
                tainted.push(list);
            }
        }
        tainted.sort_unstable();
        tainted.dedup();
        tainted.into_iter().map(|list| outermost[list]).collect()
    }

    pub(super) fn apply_lines(&self, content: &str, lines: &mut [LineInfo], commonmark_code: &[(usize, usize)]) {
        for line in lines.iter_mut() {
            // JSX is not literal HTML, including lowercase intrinsic elements.
            line.in_html_block = false;
            line.in_jsx_block = false;
            line.jsx_element = None;
            line.in_code_block = false;
            line.in_jsx_expression = false;
            line.in_mdx_comment = false;
            line.in_esm_block = false;
        }
        // The MDX tree opens the items its reading of the text opens. CommonMark
        // reads a line indented four or more columns under a paragraph as that
        // paragraph's text, and after a JSX child fence it can stay inside code
        // past the closing tag. The children of a JSX element keep the reading
        // of the lines around them.
        let tab_lists = self.tab_indented_lists(content, lines, commonmark_code);
        for &(start, _) in &self.list_items {
            let marker_at = Self::marker_offset(content, start);
            if !self.applies_at(commonmark_code, marker_at) {
                continue;
            }
            let in_code = super::LintContext::binary_search_ranges(commonmark_code, marker_at);
            if !in_code && Self::range_containing(&tab_lists, start).is_some() {
                continue;
            }
            let idx = lines.partition_point(|line| line.byte_offset <= start) - 1;
            let line = &mut lines[idx];
            if line.list_item.is_none() && !line.in_math_block && !line.in_mkdocstrings && !line.in_html_comment {
                let col = start - line.byte_offset;
                let marker = &line.content(content)[col..];
                // The bundled tree reads a footnote definition's text as an item
                // where @mdx-js/mdx reads plain text, so an item that follows
                // anything but quote markers and indentation keeps the CommonMark
                // reading.
                if !in_code
                    && !line.content(content)[..col]
                        .chars()
                        .all(|c| matches!(c, ' ' | '\t' | '>'))
                {
                    continue;
                }
                let ordered = marker
                    .trim_start_matches([' ', '\t'])
                    .as_bytes()
                    .first()
                    .is_some_and(u8::is_ascii_digit);
                line.list_item = super::line_computation::list_item_info(marker, col, ordered).map(Box::new);
            }
        }
        for &(start, end) in &self.esm {
            mark_lines(lines, start, end, |line| line.in_esm_block = true);
        }
        for &(start, end) in &self.jsx {
            mark_lines(lines, start, end, |line| line.in_jsx_block = true);
        }
        // An element comes before the ones it holds, so the last open one is innermost.
        let mut elements = self.jsx_flow.iter().peekable();
        let mut open = Vec::new();
        for line in lines.iter_mut() {
            while let Some(&(start, end)) = elements.next_if(|&&(start, _)| start < line.byte_offset) {
                while open.pop_if(|&mut (_, open_end)| open_end <= start).is_some() {}
                open.push((start, end));
            }
            while open.pop_if(|&mut (_, open_end)| open_end <= line.byte_offset).is_some() {}
            line.jsx_element = open.last().map(|&(id, _)| JsxElement { id, depth: open.len() });
        }
        for &(start, end) in &self.code_blocks {
            mark_lines(lines, start, end, |line| line.in_code_block = true);
        }
        for &(start, end) in &self.expressions {
            mark_lines(lines, start, end, |line| line.in_jsx_expression = true);
        }
        for &(start, end) in &self.comments {
            mark_lines(lines, start, end, |line| line.in_mdx_comment = true);
        }
    }

    /// Whether each line holds MDX flow syntax, the lines a paragraph cannot run
    /// across: a flow expression, which is a block of its own, and a JSX flow
    /// element's own tags.
    ///
    /// An element's tags sit on the lines of its span that none of its children
    /// covers, such as the middle of a tag written across several lines. The
    /// children are Markdown blocks of their own, so their lines stay unmarked
    /// and a paragraph among them reads as one, while a flow element or
    /// expression among them marks its own lines. Only those two can share a
    /// line with a tag; any other block there is a parse error, which leaves no
    /// MDX parse to read. `in_jsx_block` cannot say this: it marks every line
    /// of the outermost element, and text elements too. Nor can
    /// `in_jsx_expression`, which also marks an expression inside a line of text.
    pub(super) fn flow_lines(&self, lines: &[LineInfo]) -> Vec<bool> {
        let mut flow = vec![false; lines.len()];
        for node in nodes(&self.root) {
            match node {
                Node::MdxFlowExpression(expression) => {
                    let Some(pos) = &expression.position else { continue };
                    flow[spanned_lines(lines, pos.start.offset, pos.end.offset)].fill(true);
                }
                Node::MdxJsxFlowElement(element) => {
                    let Some(pos) = &element.position else { continue };
                    let children: Vec<_> = element
                        .children
                        .iter()
                        .filter_map(Node::position)
                        .map(|child| spanned_lines(lines, child.start.offset, child.end.offset))
                        .collect();
                    for index in spanned_lines(lines, pos.start.offset, pos.end.offset) {
                        if !children.iter().any(|child| child.contains(&index)) {
                            flow[index] = true;
                        }
                    }
                }
                _ => {}
            }
        }
        flow
    }

    /// Only text nodes may contain unresolved reference syntax. In particular,
    /// regex fallbacks must never resurrect links from JSX attributes or JS.
    pub(super) fn contains_text(&self, start: usize, end: usize) -> bool {
        let idx = self.text.partition_point(|&(s, _)| s <= start);
        idx > 0 && end <= self.text[idx - 1].1
    }

    pub(super) fn reference_defs(&self, content: &str) -> Vec<ReferenceDef> {
        nodes(&self.root)
            .filter_map(|node| {
                let Node::Definition(def) = node else { return None };
                let pos = def.position.as_ref()?;
                let raw = &content[pos.start.offset..pos.end.offset];
                let title = def
                    .title
                    .clone()
                    .or_else(|| super::link_parser::has_explicit_empty_title_ending(raw).then(String::new));
                let title_range = title.as_ref().and_then(|_| title_range(raw));
                Some(ReferenceDef {
                    line: pos.start.line,
                    id: def.identifier.to_lowercase(),
                    url: def.url.clone(),
                    // The MDX parser has already resolved escapes and
                    // character references.
                    destination: def.url.clone(),
                    title,
                    byte_offset: pos.start.offset,
                    byte_end: pos.end.offset,
                    title_byte_start: title_range.map(|r| pos.start.offset + r.0),
                    title_byte_end: title_range.map(|r| pos.start.offset + r.1),
                })
            })
            .collect()
    }

    pub(super) fn footnote_refs(&self) -> Vec<FootnoteRef> {
        nodes(&self.root)
            .filter_map(|node| {
                let Node::FootnoteReference(reference) = node else {
                    return None;
                };
                let pos = reference.position.as_ref()?;
                Some(FootnoteRef {
                    id: reference.identifier.clone(),
                    line: pos.start.line,
                    byte_offset: pos.start.offset,
                })
            })
            .collect()
    }

    pub(super) fn links_and_images<'a>(
        &self,
        content: &'a str,
        lines: &[LineInfo],
    ) -> (Vec<ParsedLink<'a>>, Vec<ParsedImage<'a>>) {
        let mut definitions = HashMap::new();
        for node in nodes(&self.root) {
            if let Node::Definition(def) = node {
                definitions.entry(def.identifier.clone()).or_insert(def);
            }
        }
        let mut links = Vec::new();
        let mut images = Vec::new();
        let mut positions = SourcePositions::new(content, lines);
        for node in nodes(&self.root) {
            let (url, title, reference_id, link_type, image) = match node {
                Node::Link(link) => (link.url.as_str(), link.title.as_deref(), None, LinkType::Inline, false),
                Node::Image(image) => (image.url.as_str(), image.title.as_deref(), None, LinkType::Inline, true),
                Node::LinkReference(link) => {
                    let Some(def) = definitions.get(&link.identifier) else {
                        continue;
                    };
                    (
                        def.url.as_str(),
                        def.title.as_deref(),
                        Some(link.identifier.as_str()),
                        reference_type(&link.reference_kind),
                        false,
                    )
                }
                Node::ImageReference(image) => {
                    let Some(def) = definitions.get(&image.identifier) else {
                        continue;
                    };
                    (
                        def.url.as_str(),
                        def.title.as_deref(),
                        Some(image.identifier.as_str()),
                        reference_type(&image.reference_kind),
                        true,
                    )
                }
                _ => continue,
            };
            let pos = node.position().expect("parsed node position");
            let start = pos.start.offset;
            let end = pos.end.offset;
            let (_, line, start_col) = positions.position(start);
            let (_, end_line, end_col) = positions.position(end);
            let text = if let Some(children) = node.children() {
                // MDX labels may contain JSX with brackets in its attributes.
                // Child positions identify the label boundary without treating
                // those attribute brackets as Markdown delimiters.
                let label_end = children
                    .last()
                    .and_then(Node::position)
                    .map_or(start + 1, |p| p.end.offset);
                Cow::Borrowed(&content[start + 1..label_end])
            } else {
                // Nested images can have tokens without a corresponding AST
                // node, so match the image by its opening byte offset.
                let Ok(index) = self.image_labels.binary_search_by_key(&start, |&(open, _)| open) else {
                    log::debug!("MDX image label unavailable at {start}..{end}");
                    continue;
                };
                Cow::Borrowed(&content[start + 2..self.image_labels[index].1 - 1])
            };
            let url = Cow::Owned(url.to_owned());
            let title = title.or_else(|| {
                let def = definitions.get(reference_id?)?;
                let position = def.position.as_ref()?;
                super::link_parser::has_explicit_empty_title_ending(
                    &content[position.start.offset..position.end.offset],
                )
                .then_some("")
            });
            let title = title.map(|s| Cow::Owned(s.to_owned())).or_else(|| {
                (matches!(link_type, LinkType::Inline)
                    && super::link_parser::has_explicit_empty_inline_title(&content[start..end]))
                .then_some(Cow::Borrowed(""))
            });
            let is_reference = reference_id.is_some();
            let reference_id = reference_id.map(|s| Cow::Owned(s.to_lowercase()));
            if image {
                images.push(ParsedImage {
                    line,
                    end_line,
                    start_col,
                    end_col,
                    byte_offset: start,
                    byte_end: end,
                    alt_text: text,
                    url,
                    title,
                    is_reference,
                    reference_id,
                    link_type,
                });
            } else {
                links.push(ParsedLink {
                    line,
                    end_line,
                    start_col,
                    end_col,
                    byte_offset: start,
                    byte_end: end,
                    text,
                    url,
                    title,
                    is_reference,
                    reference_id,
                    link_type,
                });
            }
        }
        (links, images)
    }
}

/// A parsed definition's title is the final delimited string. Locate the raw
/// delimiters without comparing its decoded value with escaped source text.
fn title_range(source: &str) -> Option<(usize, usize)> {
    let bytes = source.trim_end().as_bytes();
    let end = bytes.len();
    let open = match bytes.last()? {
        b')' => b'(',
        b'"' => b'"',
        b'\'' => b'\'',
        _ => return None,
    };
    let mut escaped = false;
    let mut candidate = None;
    for (i, &byte) in bytes[..end - 1].iter().enumerate() {
        if byte == open && !escaped && i > 0 && bytes[i - 1].is_ascii_whitespace() {
            candidate = Some(i);
        }
        escaped = byte == b'\\' && !escaped;
    }
    candidate.map(|start| (start, end))
}

fn jsx_tag_end(content: &str, start: usize, limit: usize, expressions: &[(usize, usize)]) -> Option<usize> {
    let bytes = content.as_bytes();
    let mut pos = start + 1;
    let mut quote = None;
    while pos < limit {
        let byte = bytes[pos];
        if let Some(delimiter) = quote {
            if byte == delimiter {
                quote = None;
            }
        } else if byte == b'{' {
            let index = expressions.partition_point(|&(_, end)| end <= pos);
            if let Some(&(expression_start, expression_end)) = expressions.get(index)
                && expression_start <= pos
            {
                pos = expression_end;
                continue;
            }
        } else if matches!(byte, b'"' | b'\'') {
            quote = Some(byte);
        } else if byte == b'>' {
            return Some(pos + 1);
        }
        pos += 1;
    }
    None
}

/// Let a JavaScript parser decide whether a candidate `}` closes the MDX
/// expression. Counting braces cannot distinguish strings, regex literals,
/// comments, templates, or JSX nested in an expression.
fn parse_expression(value: &str, kind: &markdown::MdxExpressionKind) -> markdown::MdxSignal {
    // Mintlify-style heading IDs are opaque markup in Markdown prose. Keeping
    // them as brace nodes preserves their source range and the surrounding MDX.
    if matches!(kind, markdown::MdxExpressionKind::Expression)
        && value
            .strip_prefix('#')
            .is_some_and(crate::utils::header_id_utils::is_valid_custom_id)
    {
        return markdown::MdxSignal::Ok;
    }

    let allocator = oxc_allocator::Allocator::default();
    let source_type = oxc_span::SourceType::jsx();
    let empty = oxc_parser::Parser::new(&allocator, value, source_type).parse();
    if empty.diagnostics.is_empty() && empty.program.body.is_empty() && empty.program.directives.is_empty() {
        return markdown::MdxSignal::Ok;
    }
    let wrapped = if matches!(kind, markdown::MdxExpressionKind::AttributeExpression) {
        format!("const mdx = ({{{value}\n}});")
    } else {
        format!("const mdx = (\n{value}\n);")
    };
    parse_esm(&wrapped)
}

fn parse_esm(value: &str) -> markdown::MdxSignal {
    let allocator = oxc_allocator::Allocator::default();
    let parsed = oxc_parser::Parser::new(&allocator, value, oxc_span::SourceType::jsx()).parse();
    if parsed.diagnostics.is_empty() && !parsed.fatal_error {
        markdown::MdxSignal::Ok
    } else {
        // A candidate ending may lie inside JS. Ask markdown-rs to continue to
        // the next candidate; at EOF it returns a syntax error for recovery.
        markdown::MdxSignal::Eof(
            "Incomplete JavaScript".into(),
            Box::new("rumdl".into()),
            Box::new("mdx".into()),
        )
    }
}

fn reference_type(kind: &ReferenceKind) -> LinkType {
    match kind {
        ReferenceKind::Full => LinkType::Reference,
        ReferenceKind::Collapsed => LinkType::Collapsed,
        ReferenceKind::Shortcut => LinkType::Shortcut,
    }
}

/// Image nodes store decoded alt text rather than children. Find the label
/// from the resource/reference suffix so brackets inside JSX and code in the
/// alt text cannot truncate a link-style fix.
pub(crate) fn image_label(source: &str, kind: LinkType, has_title: bool) -> Option<&str> {
    let bytes = source.as_bytes();
    let suffix = bytes.len().checked_sub(1)?;
    let label_end = match kind {
        LinkType::Shortcut => Some(suffix),
        LinkType::Collapsed => bytes.len().checked_sub(3),
        LinkType::Reference => (2..suffix)
            .rev()
            .find(|&i| bytes[i] == b'[' && !escaped_at(bytes, i))
            .and_then(|i| i.checked_sub(1)),
        LinkType::Inline => {
            let mut end = suffix; // outer closing parenthesis
            if (has_title || super::link_parser::has_explicit_empty_inline_title(source))
                && let Some((start, _)) = title_range(&source[..end])
            {
                end = start;
            }
            while end > 0 && bytes[end - 1].is_ascii_whitespace() {
                end -= 1;
            }
            // Angle destinations may themselves contain unbalanced parentheses.
            if end > 0
                && bytes[end - 1] == b'>'
                && !escaped_at(bytes, end - 1)
                && let Some(open) = (2..end - 1).rev().find(|&i| bytes[i] == b'<' && !escaped_at(bytes, i))
            {
                let before = source[..open].trim_end();
                if before.ends_with("](")
                    && !(open + 1..end - 1).any(|i| matches!(bytes[i], b'<' | b'>') && !escaped_at(bytes, i))
                {
                    end = open;
                }
            }
            let mut depth = 0usize;
            let mut opener = None;
            for i in (2..end).rev() {
                if !matches!(bytes[i], b'(' | b')') || escaped_at(bytes, i) {
                    continue;
                }
                match bytes[i] {
                    b')' => depth += 1,
                    b'(' if depth == 0 => {
                        opener = i.checked_sub(1);
                        break;
                    }
                    b'(' => depth -= 1,
                    _ => {}
                }
            }
            opener
        }
        _ => None,
    };
    let end = label_end.filter(|&end| end >= 2 && bytes.get(end) == Some(&b']'))?;
    source.get(2..end)
}

fn escaped_at(bytes: &[u8], offset: usize) -> bool {
    bytes[..offset].iter().rev().take_while(|&&b| b == b'\\').count() % 2 == 1
}

fn mark_lines(lines: &mut [LineInfo], start: usize, end: usize, mark: impl Fn(&mut LineInfo)) {
    let span = spanned_lines(lines, start, end);
    for line in &mut lines[span] {
        mark(line);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::MarkdownFlavor;
    use crate::lint_context::LintContext;
    use crate::rule::Rule;
    use crate::rules::{MD042NoEmptyLinks, MD059LinkText, MD091NoMarkdownInHtml};

    fn context(content: &str) -> LintContext<'_> {
        let ctx = LintContext::new(content, MarkdownFlavor::MDX, None);
        assert!(
            MdxContext::parse_for_test(content, &ctx).is_some(),
            "MDX parse failed: {content}"
        );
        ctx
    }

    #[test]
    fn custom_ids_keep_native_mdx_structure() {
        for prefix in ["## Heading {#custom-id}", "Text {#custom_id:1}", "{#custom-id}"] {
            let content = format!("{prefix}\n\n* item\n\n  <Tip>\n  Text\n  </Tip>\n");
            let mdx = MdxContext::parse(&content, 0).unwrap();
            let anchor = content.find("{#").unwrap();
            assert!(mdx.expressions.contains(&(anchor, prefix.len())));
            let component = content.find("<Tip>").unwrap();
            let component_end = content.find("</Tip>").unwrap() + "</Tip>".len();
            assert!(mdx.jsx.contains(&(component, component_end)));
            assert!(structure_signature(&content, false).is_some());
        }
    }

    #[test]
    fn custom_ids_do_not_validate_javascript_attributes_or_malformed_expressions() {
        for content in [
            "<Tip id={#custom-id} />\n",
            "<Tip {#custom-id} />\n",
            "Text {#}\n",
            "Text {#custom-id + value}\n",
            "Text {#custom-id\n}\n",
        ] {
            assert!(MdxContext::parse(content, 0).is_none(), "{content:?}");
        }
    }

    #[test]
    fn mdx_jsx_fence_details_agree_with_the_native_code_node() {
        for (marker, newline, prefix) in [("```", "\n", ""), ("~~~~", "\r\n", "> ")] {
            let lines = [
                "<Accordion>".to_owned(),
                format!("  {marker}python"),
                String::new(),
                "  x = 1".to_owned(),
                format!("  {marker}"),
                "</Accordion>".to_owned(),
            ];
            let mut content = String::new();
            for line in lines {
                content.push_str(prefix);
                content.push_str(&line);
                content.push_str(newline);
            }
            let ctx = context(&content);
            let detail = &ctx.code_block_details[0];
            assert_eq!(ctx.code_block_details.len(), 1, "{content:?}");
            assert_eq!(detail.start, content.find(marker).unwrap(), "{content:?}");
            assert_eq!(detail.end, content.rfind(marker).unwrap() + marker.len(), "{content:?}");
            assert_eq!(detail.info_string, "python", "{content:?}");
            assert!(detail.closed && detail.is_fenced, "{content:?}");
        }
    }

    #[test]
    fn attribute_ranges_preserve_indentation_tabs_and_container_prefixes() {
        for source in [
            "<A b={x\n  } />",
            "- <A b={\n\tx}/>",
            "- <A b={\n\t x}/>",
            "> <A b={x\n>   } />",
            "<A {...props\n  } />",
            "<A b={/* } */} />",
            "<A b={x > y} />",
            "<A b={<B title='}' />} />",
        ] {
            for newline in ["\n", "\r\n"] {
                let content = source.replace('\n', newline);
                let ctx = context(&content);
                let mdx = MdxContext::parse_for_test(&content, &ctx).unwrap();
                assert_eq!(
                    mdx.expressions,
                    vec![(content.find('{').unwrap(), content.rfind('}').unwrap() + 1)],
                    "{content:?}",
                );
                let (_, components) = mdx.html_tags(&content, &ctx.lines);
                assert_eq!(components.len(), 1, "{content:?}");
                assert_eq!(components[0].byte_offset, content.find('<').unwrap());
                assert_eq!(components[0].byte_end, content.len());
            }
        }
        let content = "{before}\n\n<A b={after} />\n\n{tail}";
        let ctx = context(content);
        let mdx = MdxContext::parse_for_test(content, &ctx).unwrap();
        let slices: Vec<_> = mdx
            .expressions
            .iter()
            .map(|&(start, end)| &content[start..end])
            .collect();
        assert_eq!(slices, ["{before}", "{after}", "{tail}"]);
    }

    #[test]
    fn native_positions_match_source_for_nested_and_multiline_elements() {
        let prefix = "é日本🙂e\u{301}\t".repeat(80);
        let source = format!(
            "{prefix}<Card><span title=\"日本\">text <b>bold</b></span></Card> [![图](image.png)](target)\n\n\
             <Card\n  title=\"multiline\">\n\n{prefix}[multi\nline](target) ![multi\nimage](image.png)\n\n</Card>\n\n\
             {prefix}[ref][] ![ref][] [full][ref] ![full][ref] [ref] ![ref]\n\n[ref]: target"
        );
        for newline in ["\n", "\r\n"] {
            let content = source.replace('\n', newline);
            let ctx = context(&content);
            let mdx = MdxContext::parse_for_test(&content, &ctx).unwrap();
            let (links, images) = mdx.links_and_images(&content, &ctx.lines);
            assert_eq!(links.len(), 5);
            assert_eq!(images.len(), 5);
            for (start, end, line, col, end_line, end_col) in links
                .iter()
                .map(|s| (s.byte_offset, s.byte_end, s.line, s.start_col, s.end_line, s.end_col))
                .chain(
                    images
                        .iter()
                        .map(|s| (s.byte_offset, s.byte_end, s.line, s.start_col, s.end_line, s.end_col)),
                )
            {
                let (_, expected_line, expected_col) = LintContext::find_line_for_offset(&ctx.lines, &content, start);
                let (_, expected_end_line, expected_end_col) =
                    LintContext::find_line_for_offset(&ctx.lines, &content, end);
                assert_eq!(
                    (line, col, end_line, end_col),
                    (expected_line, expected_col, expected_end_line, expected_end_col)
                );
            }
            let (html, components) = mdx.html_tags(&content, &ctx.lines);
            assert_eq!(html.len(), 4);
            assert_eq!(components.len(), 4);
            for tag in html.iter().chain(&components) {
                let (index, line, col) = LintContext::find_line_for_offset(&ctx.lines, &content, tag.byte_offset);
                let info = &ctx.lines[index];
                let end_col = crate::utils::range_utils::byte_to_char_count(
                    info.content(&content),
                    tag.byte_end - info.byte_offset,
                ) - 1;
                assert_eq!((tag.line, tag.start_col, tag.end_col), (line, col, end_col));
            }
        }
    }

    #[test]
    fn native_parser_matches_upstream_with_javascript_callbacks() {
        use ::markdown as upstream;

        fn signal(value: markdown::MdxSignal) -> upstream::MdxSignal {
            match value {
                markdown::MdxSignal::Ok => upstream::MdxSignal::Ok,
                markdown::MdxSignal::Eof(message, source, rule) => upstream::MdxSignal::Eof(message, source, rule),
                markdown::MdxSignal::Error(message, offset, source, rule) => {
                    upstream::MdxSignal::Error(message, offset, source, rule)
                }
            }
        }
        let mut options = upstream::ParseOptions::mdx();
        options.constructs.gfm_table = true;
        options.constructs.gfm_strikethrough = true;
        options.constructs.gfm_task_list_item = true;
        options.constructs.gfm_footnote_definition = true;
        options.constructs.gfm_label_start_footnote = true;
        options.mdx_esm_parse = Some(Box::new(|value| signal(parse_esm(value))));
        options.mdx_expression_parse = Some(Box::new(|value, kind| {
            let kind = match kind {
                upstream::MdxExpressionKind::Expression => markdown::MdxExpressionKind::Expression,
                upstream::MdxExpressionKind::AttributeExpression => markdown::MdxExpressionKind::AttributeExpression,
                upstream::MdxExpressionKind::AttributeValueExpression => {
                    markdown::MdxExpressionKind::AttributeValueExpression
                }
            };
            signal(parse_expression(value, &kind))
        }));
        for source in [
            "import Card from './card';\n\nexport const value = {nested: '日本'};\n\n<Card>{value.nested}</Card>\n",
            "<Card {...props} title={foo({a: 1})}>[![图](img)](url) {`hello ${name}`}</Card>\n",
            "<日本 属性={value}>[é *label*](target)</日本> {/* [hidden](url) */}\n",
            "[a <span>{value}</span> b](target) ![<Icon /> image](image.png)\n",
            "<Card>{(() => { return /[}]/.test('}'); })()}</Card>\n",
            "Heading <b>text</b>\n===\n",
            "# Heading <b>text</b> #\n",
            "<Card title={value +} />\n",
            "export const = broken;\n",
            "<Card>{unterminated",
        ] {
            for newline in ["\n", "\r\n"] {
                let content = source.replace('\n', newline);
                let ctx = LintContext::new(&content, MarkdownFlavor::MDX, None);
                let actual = MdxContext::parse_for_test(&content, &ctx);
                let expected = parse_without_crashing(|| upstream::to_mdast(&content, &options)).ok();
                assert_eq!(
                    actual.as_ref().map(|mdx| format!("{:?}", mdx.root)),
                    expected.as_ref().map(|root| format!("{root:?}")),
                    "source: {content:?}",
                );
            }
        }
    }

    #[test]
    fn unclosed_jsx_before_setext_underline_uses_recovery_context() {
        for content in [
            "<span>\\</span>\n``\n- ",
            "<span>\\</span>\ntext\n---",
            "<span>\\</span>\r\ntext\r\n===",
        ] {
            let ctx = LintContext::new(content, MarkdownFlavor::MDX, None);
            assert!(MdxContext::parse_for_test(content, &ctx).is_none());
            assert_eq!(ctx.content, content);
        }
    }

    #[test]
    fn unclosed_jsx_in_link_label_is_linted_without_crashing() {
        let rules = crate::rules::all_rules(&crate::config::Config::default());
        for content in [
            "[<span>text](/x)\n",
            "[<>]()\n",
            "[<>](x)\n",
            "[<Foo>]()\n",
            "[a<>b](/x)\n",
            "![<>]()\n",
            "[<div>](/x)\r\n",
            "<b>[x</b>](/y)",
            "<b>![x</b>](/y)",
            "> <b>[x</b>](/y)",
        ] {
            let ctx = LintContext::new(content, MarkdownFlavor::MDX, None);
            assert!(
                MdxContext::parse_for_test(content, &ctx).is_none(),
                "expected recovery context for {content:?}"
            );
            assert_eq!(ctx.content, content);
            let linted = crate::lint(content, &rules, false, MarkdownFlavor::MDX, None, None);
            assert!(linted.is_ok(), "{content:?}: {linted:?}");
        }
    }

    #[test]
    fn a_parser_panic_reads_as_a_parse_error() {
        let panicked = parse_without_crashing(|| -> Result<(), String> { panic!("node stack not drained") });
        assert_eq!(panicked, Err("MDX parser panicked on malformed syntax".to_string()));

        let rejected = parse_without_crashing(|| Err::<(), _>("unexpected end of file"));
        assert_eq!(rejected, Err("unexpected end of file".to_string()));
    }

    #[test]
    fn a_recovered_parse_leaves_panic_reporting_on() {
        // The report is silenced only while the parser runs. If the flag
        // survived a panic, every later panic in this thread would vanish.
        let panicked = parse_without_crashing(|| -> Result<(), String> { panic!("node stack not drained") });
        assert!(panicked.is_err());
        assert!(!RECOVERING_FROM_MDX_PARSE.get());
    }

    #[test]
    fn well_formed_jsx_in_link_label_still_parses() {
        // The recovery path must not swallow labels that markdown-rs handles.
        for content in [
            "[<code>npm</code>](/install)\n",
            "[<Icon />](/docs)\n",
            "[<b>bold</b> link](/x)\n",
        ] {
            let ctx = LintContext::new(content, MarkdownFlavor::MDX, None);
            assert!(
                MdxContext::parse_for_test(content, &ctx).is_some(),
                "expected an MDX parse for {content:?}"
            );
        }
    }

    #[test]
    fn setext_headings_keep_mdx_links_and_code_positions() {
        for underline in ["-", "---", "==="] {
            for ending in ["\n", "\r\n"] {
                let content = format!(
                    "Heading <span>é [Visible](/visible) `[Hidden](/hidden)`</span>{ending}{underline}{ending}"
                );
                let ctx = context(&content);
                assert_eq!(ctx.links.len(), 1);
                assert_eq!(ctx.links[0].url, "/visible");
                assert_eq!(
                    &content[ctx.links[0].byte_offset..ctx.links[0].byte_end],
                    "[Visible](/visible)"
                );
                assert_eq!(ctx.code_spans().len(), 1);
                assert!(ctx.lines[0].heading.is_some());
            }
        }
    }

    #[test]
    fn generated_table_blank_lines_do_not_change_link_semantics() {
        // Shape emitted by typedoc-plugin-markdown's htmlTable renderer.
        let expanded = "<table>\n<thead>\n<tr><th>Function</th></tr>\n</thead>\n<tbody>\n<tr>\n<td>\n\n[Documentation](functions/example.md)\n\n</td>\n</tr>\n</tbody>\n</table>\n";
        for content in [expanded.to_owned(), expanded.replace("\n\n", "\n")] {
            let ctx = context(&content);
            assert_eq!(ctx.links.len(), 1);
            assert_eq!(ctx.links[0].url, "functions/example.md");
            assert!(ctx.lines.iter().all(|line| !line.in_html_block));
            assert!(MD091NoMarkdownInHtml::new().check(&ctx).unwrap().is_empty());
        }
        let compact = expanded.replace("\n\n", "\n");
        let standard = LintContext::new(&compact, MarkdownFlavor::Standard, None);
        assert_eq!(MD091NoMarkdownInHtml::new().check(&standard).unwrap().len(), 1);
        assert!(standard.links.is_empty());
    }

    #[test]
    fn table_links_reach_other_rules_with_original_unicode_positions() {
        let content = "<table>\n<tr><td>é [click here](/docs) [Empty]()</td></tr>\n</table>\n";
        let ctx = context(content);
        let empty = MD042NoEmptyLinks::new().check(&ctx).unwrap();
        let vague = MD059LinkText::default().check(&ctx).unwrap();
        assert_eq!(empty.len(), 1);
        assert_eq!(vague.len(), 1);
        assert_eq!(empty[0].line, 2);
        assert_eq!(vague[0].column, 11);
        for link in &ctx.links {
            assert!(content[link.byte_offset..link.byte_end].starts_with('['));
        }
    }

    #[test]
    fn comment_followed_by_template_code_does_not_create_literal_headings() {
        let source = "{/* c */ `literal\n# hidden heading\n`}\n\n# actual heading\n";
        let ctx = context(source);
        let headings: Vec<_> = ctx.headings().map(|h| h.heading.raw_text.as_str()).collect();
        assert_eq!(headings, vec!["actual heading"]);
    }

    #[test]
    fn comment_only_expressions_with_whitespace_have_comment_ranges() {
        for expression in [
            "{ /* hidden */ }",
            "{\n/*\n# hidden heading\n*/\n}",
            "{ // hidden\n}",
            "{/* first */ /* second */}",
        ] {
            let prefix = "export const unused = 1\n\n";
            let source = format!("{prefix}{expression}\n\n# visible title\n");
            let ctx = context(&source);
            assert_eq!(
                ctx.mdx_comment_ranges(),
                &[(prefix.len(), prefix.len() + expression.len())],
                "invisible comment: {source}"
            );
            assert!(ctx.is_in_mdx_comment(prefix.len()));
            let headings: Vec<_> = ctx.headings().map(|h| h.heading.raw_text.as_str()).collect();
            assert_eq!(headings, vec!["visible title"]);
            let rule = crate::MD041FirstLineHeading::default();
            assert!(rule.check(&ctx).unwrap().is_empty());
        }
    }

    #[test]
    fn a_comment_followed_by_expression_code_is_not_an_invisible_comment() {
        let source = "export const name = \"Visible prose\"\n\n{/* c */ name}\n\n# actual heading\n";
        let ctx = context(source);
        let start = source.find("{/*").unwrap();
        assert!(!ctx.is_in_mdx_comment(start));
        assert!(ctx.is_in_jsx_expression(start));
        let rule = crate::MD041FirstLineHeading::default();
        let warnings = rule.check(&ctx).unwrap();
        assert_eq!(warnings.len(), 1);
        assert_eq!(warnings[0].line, 3);
    }

    #[test]
    fn expressions_attributes_and_comments_are_not_links() {
        let content = "<div title=\"[Empty]()\" data-text={'[click here](/docs)'}>\n{<table><tbody><tr><td>[click here](/docs) [Empty]()</td></tr></tbody></table>}\n{/* [Empty]() */}\n[Actual](/actual)\n</div>\n";
        let ctx = context(content);
        assert_eq!(ctx.links.len(), 1);
        assert_eq!(ctx.links[0].text, "Actual");
        assert!(MD042NoEmptyLinks::new().check(&ctx).unwrap().is_empty());
        assert!(MD059LinkText::default().check(&ctx).unwrap().is_empty());
    }

    #[test]
    fn code_inside_intrinsic_and_custom_elements_stays_code() {
        let content = "<section>\n<Card>\n    [Visible](/visible)\n    `[Empty]()`\n    ```md\n    [Empty]()\n    ```\n</Card>\n</section>\n";
        let ctx = context(content);
        assert_eq!(ctx.links.len(), 1);
        assert_eq!(ctx.code_spans().len(), 1);
        assert!(ctx.lines[5].in_code_block);
        assert!(MD042NoEmptyLinks::new().check(&ctx).unwrap().is_empty());
    }

    #[test]
    fn reference_links_images_and_titles_resolve_inside_jsx() {
        let content = "<div>\n[Named][target] [target][] [target] ![alt][target]\n![Inline](image.png \"title\")\n</div>\n\n[target]: path.md \"Reference title\"\n";
        let ctx = context(content);
        assert_eq!(ctx.links.len(), 3);
        assert_eq!(ctx.images.len(), 2);
        for link in &ctx.links {
            assert_eq!(link.url, "path.md");
            assert_eq!(link.title.as_deref(), Some("Reference title"));
        }
        assert_eq!(ctx.images[1].title.as_deref(), Some("title"));
        assert_eq!(ctx.reference_defs.len(), 1);
    }

    #[test]
    fn unresolved_references_only_come_from_markdown_text() {
        let content = "<div title=\"[Fake][missing]\">\n{'[Fake][missing]'}\n[Actual][missing]\n</div>\n";
        let ctx = context(content);
        assert_eq!(ctx.links.len(), 0);
        assert_eq!(ctx.unresolved_links.len(), 1);
        assert_eq!(ctx.unresolved_links[0].text, "Actual");
    }

    #[test]
    fn inline_jsx_fragments_and_multiline_attributes() {
        let content =
            "<>\n<ui.Card\n title=\"a > [Empty]()\"\n>\n<span>[Actual](a(b).md \"\")</span>\n</ui.Card>\n</>\n";
        let ctx = context(content);
        assert_eq!(ctx.links.len(), 1);
        assert_eq!(ctx.links[0].url, "a(b).md");
        assert_eq!(ctx.links[0].title.as_deref(), Some(""));
    }

    #[test]
    fn source_label_retains_nested_markup_and_escapes() {
        let content = "<div>[a `]` and **b**](target.md) ![a\\]b](image.png)</div>\n";
        let ctx = context(content);
        assert_eq!(ctx.links[0].text, "a `]` and **b**");
        assert_eq!(ctx.images[0].alt_text, "a\\]b");
    }

    #[test]
    fn braces_in_javascript_strings_do_not_end_the_expression() {
        for content in [
            "<div>{'} [Empty]()'} [Actual](/docs)</div>\n",
            "<div>{/}/.test('}') ? '[Empty]()' : ''} [Actual](/docs)</div>\n",
            "<div>{`text } ${\"[Empty]()\"}`} [Actual](/docs)</div>\n",
            "<div>{/* } [Empty]() */} [Actual](/docs)</div>\n",
        ] {
            let ctx = context(content);
            assert_eq!(ctx.links.len(), 1, "{content}");
            assert_eq!(ctx.links[0].text, "Actual");
        }
    }
    #[test]
    fn esm_frontmatter_and_indented_reference_definitions() {
        let content = "---\ntitle: '[Fake]()'\n---\nimport Component from './component.js'\n\nexport const example = {\n  text: '[Fake]()',\n}\n\n<Component>\n    [Actual][target]\n\n    [target]: path.md \"title\"\n</Component>\n";
        let ctx = context(content);
        assert_eq!(ctx.links.len(), 1);
        assert_eq!(ctx.reference_defs.len(), 1);
        assert_eq!(ctx.reference_defs[0].url, "path.md");
        let def = &ctx.reference_defs[0];
        assert_eq!(
            &content[def.title_byte_start.unwrap()..def.title_byte_end.unwrap()],
            "\"title\""
        );
    }

    #[test]
    fn code_and_attribute_expression_ranges_remain_available_to_other_rules() {
        let content = "<div value={{text: '[Fake]()'}}>é `[Code]()` [Actual](/docs)</div>\n";
        let ctx = context(content);
        assert!(ctx.is_in_jsx_expression(content.find("[Fake]").unwrap()));
        assert!(ctx.is_in_code_span_byte(content.find("[Code]").unwrap()));
        assert_eq!(ctx.links.len(), 1);
    }

    #[test]
    fn unmatched_backticks_in_link_labels_remain_literal() {
        let ctx = context("<div>[a ` b](url)</div>\n");
        assert_eq!(ctx.links[0].text, "a ` b");
    }
    #[test]
    fn jsx_brackets_in_a_link_label_do_not_truncate_its_source() {
        let content = "<div>[a <Badge title=\"]\" /> b](url) [ spaced ](url) [](url)</div>\n";
        let ctx = context(content);
        assert_eq!(ctx.links[0].text, "a <Badge title=\"]\" /> b");
        assert_eq!(ctx.links[1].text, " spaced ");
        assert_eq!(ctx.links[2].text, "");
    }
    #[test]
    fn image_alt_source_is_preserved_even_with_jsx_brackets() {
        for (source, expected) in [
            ("![a <Badge title=\"]\" /> b](url)", "a <Badge title=\"]\" /> b"),
            ("![a `]` b](url)", "a `]` b"),
            ("![a <Badge />](url>)", "a <Badge />"),
            ("![a](<unbalanced(.png> \"title\")", "a"),
            ("![a](url(with\\)escape).png)", "a"),
            ("![a][ref]\n\n[ref]: url", "a"),
        ] {
            let ctx = context(source);
            assert_eq!(ctx.images.len(), 1, "{source}");
            assert_eq!(ctx.images[0].alt_text, expected, "{source}");
        }
    }

    #[test]
    fn image_labels_use_the_mdx_closing_bracket() {
        let label = r#"{"[x]( <foo)"}"#;
        let source = format!("![{label}]( url> ) ![a ![b](b)](c) ![](d)");
        let ctx = context(&source);
        let images: Vec<_> = ctx
            .images
            .iter()
            .map(|i| (i.alt_text.as_ref(), i.url.as_ref()))
            .collect();
        assert_eq!(images, [(label, "url>"), ("a ![b](b)", "c"), ("", "d")]);
    }

    #[test]
    fn image_labels_end_before_a_quoted_destination_and_title() {
        for sample in [
            "> ![a\n> b](u\n>\"see ]( text\")",
            "> ![a\n> b](u\n> \"see ]( text\")",
            "> ![a\n> b](u\n>'see ]( text')",
        ] {
            let ctx = context(sample);
            assert_eq!(ctx.images.len(), 1, "{sample}");
            assert_eq!(ctx.images[0].alt_text, "a\n> b", "{sample}");
            assert_eq!(ctx.images[0].url, "u", "{sample}");
            assert_eq!(ctx.images[0].title.as_deref(), Some("see ]( text"), "{sample}");
        }
    }

    #[test]
    fn image_suffixes_do_not_confuse_label_brackets_with_destinations() {
        for alt in ["plain", "a `]` b", "a <Badge title=\"]\" /> b", "a [nested](url) b"] {
            for destination in [
                "",
                "file.png",
                "a(b)c.png",
                r"a\)b.png",
                "url>",
                "<a(b.png>",
                "<a)b.png>",
            ] {
                for title in ["", " \"\"", " 'title'", r" (title \(escaped\))"] {
                    // With no destination, a leading parenthesis is parsed as
                    // the destination rather than a parenthesized title.
                    if destination.is_empty() && title.starts_with(" (") {
                        continue;
                    }
                    let source = format!("![{alt}]({destination}{title})");
                    let ctx = context(&source);
                    assert_eq!(ctx.images.len(), 1, "{source}");
                    assert_eq!(ctx.images[0].alt_text, alt, "{source}");
                }
            }
        }
    }
}
