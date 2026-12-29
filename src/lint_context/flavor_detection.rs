use crate::config::MarkdownFlavor;
use crate::utils::mkdocs_html_markdown::{MarkdownHtmlTracker, closes_markdown_element};

use super::ByteRanges;
use super::element_parsers::{ContainerText, indented_line};
use super::types::*;
use std::collections::HashMap;

/// Tracks whether we're inside a fenced code block within a MkDocs container.
///
/// MkDocs admonitions, content tabs, and markdown HTML blocks use 4-space indentation
/// which pulldown-cmark misclassifies as indented code blocks. We clear `in_code_block`
/// for container content, but must preserve it for actual fenced code blocks (``` or ~~~)
/// within those containers.
struct FencedCodeTracker {
    in_fenced_code: bool,
    fence_marker: Option<String>,
}

impl FencedCodeTracker {
    fn new() -> Self {
        Self {
            in_fenced_code: false,
            fence_marker: None,
        }
    }

    /// Process a trimmed line and update fenced code state.
    /// Returns true if currently inside a fenced code block.
    fn process_line(&mut self, trimmed: &str) -> bool {
        if !self.in_fenced_code {
            if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
                let fence_char = trimmed.chars().next().unwrap();
                let fence_len = trimmed.chars().take_while(|&c| c == fence_char).count();
                if fence_len >= 3 {
                    self.in_fenced_code = true;
                    self.fence_marker = Some(fence_char.to_string().repeat(fence_len));
                }
            }
            self.in_fenced_code
        } else if let Some(ref marker) = self.fence_marker {
            let fence_char = marker.chars().next().unwrap();
            if trimmed.starts_with(marker.as_str())
                && trimmed
                    .chars()
                    .skip(marker.len())
                    .all(|c| c == fence_char || c.is_whitespace())
            {
                // The closing fence is still part of the code block for the
                // current line, so return true. Subsequent lines will see
                // in_fenced_code = false.
                self.in_fenced_code = false;
                self.fence_marker = None;
                return true;
            }
            true
        } else {
            self.in_fenced_code
        }
    }

    /// Reset state when exiting a container.
    fn reset(&mut self) {
        self.in_fenced_code = false;
        self.fence_marker = None;
    }
}

/// Detect ESM import/export blocks anywhere in MDX files
/// MDX 2.0+ allows imports/exports anywhere in the document, not just at the top
pub(super) fn detect_esm_blocks(content: &str, lines: &mut [LineInfo], flavor: MarkdownFlavor) {
    // Only process MDX files
    if !flavor.supports_esm_blocks() {
        return;
    }

    let mut in_multiline_import = false;

    for line in lines.iter_mut() {
        // Skip code blocks, front matter, and HTML comments
        if line.in_code_block || line.in_front_matter || line.in_html_comment {
            in_multiline_import = false;
            continue;
        }

        let line_content = line.content(content);
        let trimmed = line_content.trim();

        // Handle continuation of multi-line import/export
        if in_multiline_import {
            line.in_esm_block = true;
            // Check if this line completes the statement
            // Multi-line import ends when we see the closing quote + optional semicolon
            if trimmed.ends_with('\'')
                || trimmed.ends_with('"')
                || trimmed.ends_with("';")
                || trimmed.ends_with("\";")
                || line_content.contains(';')
            {
                in_multiline_import = false;
            }
            continue;
        }

        // Skip blank lines
        if line.is_blank {
            continue;
        }

        // Check if line starts with import or export
        if trimmed.starts_with("import ") || trimmed.starts_with("export ") {
            line.in_esm_block = true;

            // Determine if this is a complete single-line statement or starts a multi-line one
            let is_import = trimmed.starts_with("import ");

            // Check for simple complete statements
            let is_complete =
                // Ends with semicolon
                trimmed.ends_with(';')
                // import/export with from clause that ends with quote
                || (trimmed.contains(" from ") && (trimmed.ends_with('\'') || trimmed.ends_with('"')))
                // Simple export (export const/let/var/function/class without from)
                || (!is_import && !trimmed.contains(" from ") && (
                    trimmed.starts_with("export const ")
                    || trimmed.starts_with("export let ")
                    || trimmed.starts_with("export var ")
                    || trimmed.starts_with("export function ")
                    || trimmed.starts_with("export class ")
                    || trimmed.starts_with("export default ")
                ));

            if !is_complete && is_import {
                // Only imports can span multiple lines in the typical case
                if trimmed.contains('{') && !trimmed.contains('}') {
                    in_multiline_import = true;
                }
            }
        }
    }
}

/// Detect JSX component blocks in MDX files.
///
/// JSX components use uppercase-first naming (React convention) to distinguish from HTML.
/// Lines between matched opening and closing JSX component tags are marked with `in_jsx_block`.
/// Also clears false `in_code_block` flags for indented content inside JSX blocks
/// (pulldown-cmark misclassifies 4-space indented content as indented code blocks).
pub(super) fn detect_jsx_blocks(
    content: &str,
    lines: &mut [LineInfo],
    flavor: MarkdownFlavor,
    code_spans: &[(usize, usize)],
) {
    if !flavor.supports_jsx() {
        return;
    }

    // Name and line of each open tag, and its element when that can hold blocks,
    // which takes a line without text.
    let mut tag_stack: Vec<(&str, usize, Option<JsxElement>)> = Vec::new();
    // The same for the tags in expressions.
    let mut expression_stack = Vec::new();
    let mut elements = 0;
    let mut scanner = JsxScanner::new(content, lines, code_spans);

    for i in 0..lines.len() {
        if lines[i].in_front_matter || lines[i].in_html_comment {
            continue;
        }

        let line_content = lines[i].content(content);

        // Skip lines in code blocks that don't contain '<' — they can't have JSX tags
        if lines[i].in_code_block && !line_content.contains('<') {
            continue;
        }

        let after_marker = lines[i]
            .list_item
            .as_ref()
            .and_then(|item| line_content.get(item.content_column..))
            .unwrap_or(line_content);
        let text = after_marker.trim_start_matches([' ', '\t', '>']);
        let line_end = lines[i].byte_offset + line_content.len();

        let (tags, tags_only) = scanner.scan_line(line_end - text.len(), line_end);
        for tag in tags {
            if tag.is_self_closing {
                lines[i].in_jsx_block = true;
                continue;
            }

            // The tags in expressions pair up with each other only.
            let depth = tag_stack.len() + 1;
            let tag_stack = if tag.in_expression {
                &mut expression_stack
            } else {
                &mut tag_stack
            };
            if tag.is_closing {
                // Find the matching opening tag (innermost match)
                if let Some(pos) = tag_stack.iter().rposition(|(name, ..)| *name == tag.name) {
                    let (_tag_name, start_idx, element) = tag_stack.remove(pos);
                    for line in &mut lines[start_idx..=i] {
                        line.in_jsx_block = true;
                    }
                    // Inner elements close first and keep their lines.
                    for line in &mut lines[start_idx + 1..=i] {
                        line.jsx_element = line.jsx_element.or(element);
                    }
                }
            } else {
                elements += 1;
                let element = tags_only.then_some(JsxElement { id: elements, depth });
                tag_stack.push((tag.name, i, element));
            }
        }
    }

    // Reconcile `in_code_block` for content inside JSX blocks. pulldown-cmark
    // classifies the whole component as one HTML block, so it neither marks a
    // nested fenced code block as code (a false negative that let MD034 rewrite
    // URLs inside ```bash``` fences - issue #678) nor is reliable about 4-space
    // indented content (a false positive). Re-derive the flag from the fence
    // markers: lines inside a fence are code, everything else is not.
    let mut fenced_code = FencedCodeTracker::new();
    for line in lines.iter_mut() {
        if line.in_jsx_block {
            let trimmed = line.content(content).trim();
            line.in_code_block = fenced_code.process_line(trimmed);
        } else {
            fenced_code.reset();
        }
    }
}

/// A JSX component tag found during line scanning.
struct JsxTag<'a> {
    name: &'a str,
    is_closing: bool,
    is_self_closing: bool,
    in_expression: bool,
}

/// Finds JSX tags without an MDX parse, for lines that are asked for in order.
/// Tags in attribute values, in code spans and in the strings and comments of an
/// expression do not count.
struct JsxScanner<'a> {
    content: &'a str,
    code_spans: &'a [(usize, usize)],
    /// The end of each `{...}`, by where it starts. A `{` without a partner starts
    /// no expression.
    expressions: HashMap<usize, usize>,
    /// Where the last `*/` ends.
    last_comment_end: usize,
    /// Where to go on, which is past the start of a line when a tag, string or
    /// comment above goes on there.
    pos: usize,
    /// Where the last expression outside others that was entered ends.
    expression_end: usize,
}

impl<'a> JsxScanner<'a> {
    fn new(content: &'a str, lines: &[LineInfo], code_spans: &'a [(usize, usize)]) -> Self {
        let mut scanner = Self {
            content,
            code_spans,
            expressions: HashMap::new(),
            last_comment_end: content.rfind("*/").map_or(0, |start| start + 2),
            pos: 0,
            expression_end: 0,
        };
        let bytes = content.as_bytes();
        let mut open = Vec::new();
        let mut pos = 0;
        while pos < bytes.len() {
            if !open.is_empty()
                && let Some(end) = scanner.js_literal_end(pos)
            {
                pos = end;
                continue;
            }
            match bytes[pos] {
                b'\\' => pos += 1,
                b'{' if !scanner.in_code_span(pos) => {
                    // Only within an expression can what looks like code be more of it.
                    let line = lines.partition_point(|line| line.byte_offset <= pos).checked_sub(1);
                    if !open.is_empty()
                        || line.is_some_and(|line| {
                            let line = &lines[line];
                            !(line.in_code_block || line.in_front_matter || line.in_html_comment)
                        })
                    {
                        open.push(pos);
                    }
                }
                b'}' => {
                    if let Some(start) = open.pop() {
                        scanner.expressions.insert(start, pos + 1);
                    }
                }
                _ => {}
            }
            pos += 1;
        }
        scanner
    }

    fn in_code_span(&self, pos: usize) -> bool {
        super::LintContext::binary_search_ranges(self.code_spans, pos)
    }

    /// The byte after the JavaScript string, comment, regular expression or escaped
    /// character that starts at `pos`, if one does. A quote without a partner on its line is an
    /// apostrophe in JSX text.
    fn js_literal_end(&self, pos: usize) -> Option<usize> {
        let bytes = self.content.as_bytes();
        let line_end = || {
            pos + bytes[pos..]
                .iter()
                .position(|&byte| byte == b'\n')
                .unwrap_or(bytes.len() - pos)
        };
        match &bytes[pos..] {
            [b'\\', ..] => Some(pos + 2),
            [b'/', b'*', ..] if pos + 4 <= self.last_comment_end => {
                self.content[pos + 2..].find("*/").map(|end| pos + 4 + end)
            }
            // The slashes of a URL in JSX text follow a colon.
            [b'/', b'/', ..] if pos == 0 || bytes[pos - 1] != b':' => Some(line_end()),
            &[quote @ (b'"' | b'\'' | b'`'), ..] => {
                let mut end = pos + 1;
                while end < bytes.len() && bytes[end] != quote && (quote == b'`' || bytes[end] != b'\n') {
                    end += 1 + usize::from(bytes[end] == b'\\');
                }
                (bytes.get(end) == Some(&quote)).then_some(end + 1)
            }
            // A slash after an operand divides. One in a character class ends the
            // expression here too, which leaves the rest of the class as code.
            [b'/', next, ..] if *next != b'/' => {
                let before = bytes[..pos].trim_ascii_end();
                let starts = before.ends_with(b"=>") || before.last().is_some_and(|c| b"{([=,:;!&|?".contains(c));
                let mut end = pos + 1;
                while starts && end < bytes.len() && !matches!(bytes[end], b'/' | b'\n') {
                    end += 1 + usize::from(bytes[end] == b'\\');
                }
                (starts && bytes.get(end) == Some(&b'/')).then_some(end + 1)
            }
            _ => None,
        }
    }

    /// The byte after the `>` that ends the tag whose name ends at `pos`, or `None`
    /// if the tag goes on after the line. An expression may span lines.
    fn tag_end(&self, mut pos: usize) -> Option<usize> {
        let bytes = self.content.as_bytes();
        loop {
            pos = match *bytes.get(pos)? {
                b'>' => return Some(pos + 1),
                b'\n' => return None,
                b'{' => self.expressions.get(&pos).copied().unwrap_or(pos + 1),
                quote @ (b'"' | b'\'') => {
                    let mut value = bytes[pos + 1..].iter().take_while(|&&byte| byte != b'\n');
                    pos + 2 + value.position(|&byte| byte == quote)?
                }
                _ => pos + 1,
            };
        }
    }

    /// The JSX component tags (uppercase-first names) that start in `start..end`,
    /// which is the text of a line, and whether that text holds nothing but tags
    /// and expressions.
    fn scan_line(&mut self, start: usize, end: usize) -> (Vec<JsxTag<'a>>, bool) {
        let content = self.content;
        let bytes = content.as_bytes();
        let mut tags = Vec::new();
        let mut tags_only = true;
        let mut pos = self.pos.max(start);
        // The last backtick run of each width, from the first backtick on.
        let mut last_runs: Option<HashMap<usize, usize>> = None;
        let run = |at: usize| bytes[at..end].iter().take_while(|&&byte| byte == b'`').count();

        while pos < end {
            let in_expression = pos < self.expression_end;
            let byte = bytes[pos];
            if in_expression && let Some(literal_end) = self.js_literal_end(pos) {
                pos = literal_end;
                continue;
            }
            if byte == b'{' && !in_expression && self.expressions.contains_key(&pos) {
                self.expression_end = self.expressions[&pos];
            } else if byte == b'<' && !self.in_code_span(pos) {
                let is_closing = bytes.get(pos + 1) == Some(&b'/');
                let name_start = pos + 1 + usize::from(is_closing);
                let name_len = bytes[name_start..]
                    .iter()
                    .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_'))
                    .count();
                let first = bytes.get(name_start);
                // Only uppercase names are components, but the others are no text either.
                let is_component = first.is_some_and(u8::is_ascii_uppercase);
                if is_component || first.is_some_and(|c| c.is_ascii_lowercase() || *c == b'>') {
                    let tag_end = self.tag_end(name_start + name_len);
                    if is_component {
                        tags.push(JsxTag {
                            name: &content[name_start..name_start + name_len],
                            is_closing,
                            is_self_closing: !is_closing && tag_end.is_some_and(|end| bytes[end - 2] == b'/'),
                            in_expression,
                        });
                    }
                    // The attributes of a tag without an end go on after the line.
                    pos = tag_end.unwrap_or(end);
                    continue;
                }
                tags_only &= in_expression;
            } else {
                tags_only &= in_expression || byte.is_ascii_whitespace();
                if byte == b'\\' {
                    pos += 1;
                } else if byte == b'`' {
                    let width = run(pos);
                    let last_runs = last_runs.get_or_insert_with(|| {
                        let mut runs = HashMap::new();
                        let mut at = pos;
                        while at < end {
                            let width = run(at);
                            if width > 0 {
                                runs.insert(width, at);
                            }
                            at += width.max(1);
                        }
                        runs
                    });
                    pos += width;
                    // The code span ends at the next run of the same width, if any.
                    if last_runs.get(&width).is_some_and(|&last| last >= pos) {
                        while run(pos) != width {
                            pos += run(pos).max(1);
                        }
                        pos += width;
                    }
                    continue;
                }
            }
            pos += 1;
        }

        self.pos = pos;
        (tags, tags_only)
    }
}

/// Detect JSX expressions {expression} and MDX comments {/* comment */} in MDX files
/// Returns (jsx_expression_ranges, mdx_comment_ranges)
pub(super) fn detect_jsx_and_mdx_comments(
    content: &str,
    lines: &mut [LineInfo],
    flavor: MarkdownFlavor,
    code_blocks: &[(usize, usize)],
    body_start: usize,
) -> (ByteRanges, ByteRanges) {
    // Only process MDX files
    if !flavor.supports_jsx() {
        return (Vec::new(), Vec::new());
    }

    let mut jsx_expression_ranges: Vec<(usize, usize)> = Vec::new();
    let mut mdx_comment_ranges: Vec<(usize, usize)> = Vec::new();

    // Quick check - if no braces, no JSX expressions or MDX comments
    if !content[body_start..].contains('{') {
        return (jsx_expression_ranges, mdx_comment_ranges);
    }

    let bytes = content.as_bytes();
    let mut i = body_start;

    while i < bytes.len() {
        if bytes[i] == b'{' {
            // Check if we're in a code block
            if code_blocks.iter().any(|(start, end)| i >= *start && i < *end) {
                i += 1;
                continue;
            }

            let start = i;

            // Check if it's an MDX comment: {/* ... */}
            if i + 2 < bytes.len() && &bytes[i + 1..i + 3] == b"/*" {
                // Find the end of the comment and the expression's closing brace.
                let mut j = i + 3;
                while j + 2 < bytes.len() {
                    if &bytes[j..j + 2] == b"*/"
                        && let after_comment = bytes[j + 2..].trim_ascii_start()
                        && after_comment.starts_with(b"}")
                    {
                        let end = bytes.len() - after_comment.len() + 1;
                        mdx_comment_ranges.push((start, end));

                        // Mark lines as in MDX comment
                        mark_lines_in_range(lines, content, start, end, |line| {
                            line.in_mdx_comment = true;
                        });

                        i = end;
                        break;
                    }
                    j += 1;
                }
                if j + 2 >= bytes.len() {
                    // Unclosed MDX comment - mark rest as comment
                    mdx_comment_ranges.push((start, bytes.len()));
                    mark_lines_in_range(lines, content, start, bytes.len(), |line| {
                        line.in_mdx_comment = true;
                    });
                    break;
                }
            } else {
                // Regular JSX expression: { ... }
                // Need to handle nested braces
                let mut brace_depth = 1;
                let mut j = i + 1;
                let mut in_string = false;
                let mut string_char = b'"';

                while j < bytes.len() && brace_depth > 0 {
                    let c = bytes[j];

                    // Handle strings to avoid counting braces inside them
                    if !in_string && (c == b'"' || c == b'\'' || c == b'`') {
                        in_string = true;
                        string_char = c;
                    } else if in_string && c == string_char && (j == 0 || bytes[j - 1] != b'\\') {
                        in_string = false;
                    } else if !in_string {
                        if c == b'{' {
                            brace_depth += 1;
                        } else if c == b'}' {
                            brace_depth -= 1;
                        }
                    }
                    j += 1;
                }

                if brace_depth == 0 {
                    let end = j;
                    jsx_expression_ranges.push((start, end));

                    // Mark lines as in JSX expression
                    mark_lines_in_range(lines, content, start, end, |line| {
                        line.in_jsx_expression = true;
                    });

                    i = end;
                } else {
                    i += 1;
                }
            }
        } else {
            i += 1;
        }
    }

    (jsx_expression_ranges, mdx_comment_ranges)
}

/// Lines whose leading indentation is container structure rather than code.
///
/// MkDocs admonitions, content tabs and `<div markdown>` blocks hold their
/// content at a 4-space indent, which pulldown-cmark reads as an indented code
/// block. Every flag here is derived from the line text alone, so the answer is
/// available before the parse it corrects, and there is one computation behind
/// both the `LineInfo` flags and the byte ranges built from them.
pub(super) struct ContainerLines {
    /// Line is an admonition marker or admonition content.
    in_admonition: Vec<bool>,
    /// Line is a content-tab marker or tab content.
    in_content_tab: Vec<bool>,
    /// Line is inside a `<div markdown>`-style block.
    in_html_markdown: Vec<bool>,
    /// Line is inside a `markdown="span"` element, whose content is inline only.
    in_markdown_span: Vec<bool>,
    /// Line is the closing tag that ends an open `markdown` element.
    closes_markdown_element: Vec<bool>,
    /// Line sits in a container where the indentation is structure, so a parse
    /// that read it as an indented code block was wrong. False for a fenced
    /// code block nested in the container, where the content really is code.
    is_container_body: Vec<bool>,
    /// Line opens a container, so it owns the body below it rather than
    /// belonging to the body above it.
    opens_container: Vec<bool>,
    /// Indent of the innermost admonition or content tab that holds this line, so its
    /// body sits four columns further in. An opener holds itself, and a line that no
    /// such container holds has `usize::MAX`.
    container_indent: Vec<usize>,
}

impl ContainerLines {
    /// Whether the line's indentation is container structure rather than code.
    pub(super) fn is_container_body(&self, line_index: usize) -> bool {
        self.is_container_body.get(line_index).copied().unwrap_or(false)
    }

    /// Whether the line belongs to a container, nested fenced code included.
    fn in_container(&self, line_index: usize) -> bool {
        self.in_admonition[line_index] || self.in_content_tab[line_index] || self.in_html_markdown[line_index]
    }

    /// Whether an admonition or content tab holds this line at a fixed indent.
    fn has_body_indent(&self, line_index: usize) -> bool {
        self.in_admonition[line_index] || self.in_content_tab[line_index]
    }

    pub(super) fn into_mkdocs_body_columns(mut self) -> Vec<usize> {
        for index in 0..self.container_indent.len() {
            self.container_indent[index] = if self.has_body_indent(index) && !self.opens_container[index] {
                self.container_indent[index] + 4
            } else {
                0
            };
        }
        self.container_indent
    }

    /// The parts of a parser-reported code block that really are code.
    ///
    /// A block laid over container content is the parser reading structure as
    /// code. What is left are the lines the container does not hold as
    /// structure, which is exactly the fenced code blocks written inside it.
    pub(super) fn code_line_spans_in(&self, line_range: std::ops::Range<usize>) -> Vec<std::ops::Range<usize>> {
        let start = line_range.start.min(self.is_container_body.len());
        let end = line_range.end.min(self.is_container_body.len());
        let mut spans = Vec::new();
        let mut span_start = None;
        for (i, &is_container_body) in self.is_container_body.iter().enumerate().take(end).skip(start) {
            if is_container_body {
                if let Some(from) = span_start.take() {
                    spans.push(from..i);
                }
            } else if span_start.is_none() {
                span_start = Some(i);
            }
        }
        if let Some(from) = span_start {
            spans.push(from..end);
        }
        spans
    }

    /// The last line of the container body that starts at `line_index`.
    ///
    /// The body ends where the container ends, or where a sibling container
    /// takes over: an opener at the same indent belongs to the container around
    /// this one, not to its body. A fenced code block inside
    /// the container does not end it, matching what an unclosed comment hides
    /// at the top level.
    pub(super) fn body_end_line(&self, line_index: usize) -> Option<usize> {
        if !self.is_container_body(line_index) {
            return None;
        }
        let owner = self.container_indent[line_index];
        let mut end = line_index;
        for i in line_index + 1..self.is_container_body.len() {
            let holder = self.container_indent[i];
            if !self.in_container(i) || holder < owner || (holder == owner && self.opens_container[i]) {
                break;
            }
            end = i;
        }
        Some(end)
    }
}

/// Lines whose leading text is not markup, so a tag there neither opens nor
/// closes a `markdown` element.
pub(super) struct TagHiding {
    /// For a line that starts inside an HTML comment or an inline code span, the
    /// byte column where it ends (the line length when it runs on). Text after
    /// it is markup.
    pub text_resume: Vec<Option<usize>>,
    /// The line is part of an indented code block the parser found. Inside an open
    /// element such a block can be the element's own indented content instead.
    pub outside_elements: Vec<bool>,
}

/// Compute the container structure that the line text alone determines.
///
/// Admonitions and content tabs are MkDocs syntax and are only recognized in
/// that flavor. A `markdown` attribute on a block-level HTML element is an
/// unambiguous author-supplied signal, so those blocks are recognized in every
/// flavor - otherwise `rumdl fmt` silently mangles a page whose flavor is unset.
///
/// `in_fenced_code` marks the lines of the fenced code blocks the parser found.
/// Tags written there are code, so they neither open nor close such a block.
pub(super) fn detect_container_lines(
    content_lines: &[&str],
    in_fenced_code: &[bool],
    tag_hidden: &TagHiding,
    flavor: MarkdownFlavor,
) -> ContainerLines {
    let count = content_lines.len();
    let mut containers = ContainerLines {
        in_admonition: vec![false; count],
        in_content_tab: vec![false; count],
        in_html_markdown: vec![false; count],
        in_markdown_span: vec![false; count],
        closes_markdown_element: vec![false; count],
        is_container_body: vec![false; count],
        opens_container: vec![false; count],
        container_indent: vec![usize::MAX; count],
    };

    let mut markdown_html_tracker = MarkdownHtmlTracker::new();
    let mut html_markdown_fence = FencedCodeTracker::new();

    let openers = std::cell::LazyCell::new(|| {
        crate::utils::mkdocs_admonitions::container_opener_lines(content_lines, in_fenced_code)
    });

    // The admonitions and content tabs around the current line, innermost last: the
    // indent of each, and whether it is a tab.
    let mut open: Vec<(usize, bool)> = Vec::new();

    // A comment with no `-->` after it hides nothing: the parser ends it where the
    // element does.
    let last_comment_close = content_lines.iter().rposition(|line| line.contains("-->")).unwrap_or(0);
    let mut indented_comment_open = false;
    let mut not_a_comment_until = 0;

    for (i, line) in content_lines.iter().enumerate() {
        // Tags written in code or in a comment are text. A line of an indented code
        // block is only code outside an open element, admonition or tab: inside one,
        // the indent is the container's own structure.
        // A fence inside the element is code, whether or not the parser saw it. A
        // comment the scan found opening there is not one: the lines it spans are read
        // as markup again.
        let in_local_fence = html_markdown_fence.in_fenced_code;
        let resume_at = |line_index: usize| tag_hidden.text_resume.get(line_index).copied().flatten();
        let starts_comment = resume_at(i).is_some() && (i == 0 || resume_at(i - 1).is_none());
        if in_local_fence && starts_comment && line.contains("<!--") {
            let run = (i..count).take_while(|&next| resume_at(next).is_some()).count();
            not_a_comment_until = not_a_comment_until.max(i + run);
        }
        let text_resume = if i < not_a_comment_until { None } else { resume_at(i) };
        let hidden = in_fenced_code.get(i).copied().unwrap_or(false)
            || in_local_fence
            || (tag_hidden.outside_elements.get(i).copied().unwrap_or(false)
                && !markdown_html_tracker.is_open()
                && open.is_empty());
        // Only the commented part of a line is text: a tag after the `-->` is real.
        let mut visible = match text_resume {
            Some(column) => line.get(column..).filter(|rest| !rest.trim().is_empty()),
            None => Some(*line),
        };
        // A comment written at the indent of an element's body was read as code, so
        // the scan above did not see it; follow it here.
        let indent_is_structure = markdown_html_tracker.is_open() || !open.is_empty();
        let comment_at = if in_fenced_code.get(i).copied().unwrap_or(false) || in_local_fence {
            None
        } else if indented_comment_open {
            Some(0)
        } else if i < not_a_comment_until {
            // The scan merged this stretch into one comment; the comments really
            // written here are found again.
            line.find("<!--")
        } else if indent_is_structure && line.trim_start().starts_with("<!--") {
            Some(line.len() - line.trim_start().len())
        } else {
            None
        };
        if let Some(at) = comment_at {
            // The closer of `<!-->` and `<!--->` overlaps the opener, so an opening
            // line is searched from just after `<!`.
            let (text, search_from) = if indented_comment_open {
                (*line, 0)
            } else {
                (&line[at..], 2)
            };
            visible = match text[search_from..].find("-->") {
                Some(end) => {
                    indented_comment_open = false;
                    Some(&text[search_from + end + 3..]).filter(|rest| !rest.trim().is_empty())
                }
                None if i <= last_comment_close => {
                    indented_comment_open = true;
                    None
                }
                None => visible,
            };
        }
        let open_before = markdown_html_tracker.open_elements();
        containers.in_html_markdown[i] = match visible {
            Some(text) if !hidden => markdown_html_tracker.process_line(text),
            _ => markdown_html_tracker.is_open(),
        };
        containers.closes_markdown_element[i] = markdown_html_tracker.open_elements() < open_before
            && visible.is_some_and(|text| !hidden && closes_markdown_element(text));
        containers.in_markdown_span[i] = containers.in_html_markdown[i] && markdown_html_tracker.in_span();
        if containers.in_html_markdown[i] {
            // A fence marker written in a comment is comment text.
            // Span content is inline text: a backtick run there is no code fence.
            let in_fenced = if visible.is_some() && !markdown_html_tracker.in_span() {
                html_markdown_fence.process_line(line.trim())
            } else {
                html_markdown_fence.in_fenced_code
            };
            if !in_fenced {
                containers.is_container_body[i] = true;
            }
        } else {
            html_markdown_fence.reset();
        }

        if flavor != MarkdownFlavor::MkDocs {
            continue;
        }

        // Markers are recognized even on lines the parser called code: a nested
        // container sits at a 4-space indent, which is exactly what the parser
        // mistook for an indented code block.
        let indent = leading_columns(line).0;
        let is_blank = line.trim().is_empty();
        while open.pop_if(|(outer, _)| !is_blank && indent < *outer + 4).is_some() {}
        if openers[i] {
            open.push((indent, line.trim_start().starts_with('=')));
        }
        let Some(&(innermost, _)) = open.last() else {
            continue;
        };
        containers.in_admonition[i] = open.iter().any(|&(_, is_tab)| !is_tab);
        containers.in_content_tab[i] = open.iter().any(|&(_, is_tab)| is_tab);
        containers.opens_container[i] = openers[i];
        containers.container_indent[i] = innermost;
        // The code in a body is found when the body is parsed. An element with Markdown
        // in it has had its fences told apart above.
        if !containers.in_html_markdown[i] {
            containers.is_container_body[i] = true;
        }
    }

    restore_code_in_bodies(content_lines, &mut containers);

    containers
}

/// The width of a line's indentation in columns, and the bytes it occupies.
///
/// A tab advances to the next four-column stop, which is how the parser counts
/// one.
pub(super) fn leading_columns(line: &str) -> (usize, usize) {
    let mut columns = 0;
    let mut width = 0;
    for byte in line.bytes() {
        match byte {
            b' ' => columns += 1,
            b'\t' => columns += 4 - (columns % 4),
            _ => break,
        }
        width += 1;
    }
    (columns, width)
}

/// Give back the container-body lines that really are code.
///
/// A container holds its content four columns in, so a body line four columns
/// further still opens an indented code block of its own, and a fence opens one
/// where the lists and quotes in the body allow it. Deciding that from the line text
/// would mean re-deriving this nesting, so each body is instead pulled back to the
/// column its container gives it and read by the same parser the rest of the document
/// goes through. Only a line the parser calls code loses its body flag, so this can
/// shrink the correction and never grow it.
fn restore_code_in_bodies(content_lines: &[&str], containers: &mut ContainerLines) {
    // The bodies around the current line, innermost last.
    let mut open: Vec<ContainerBody> = Vec::new();
    let mut code = Vec::new();
    for (i, line) in content_lines.iter().enumerate() {
        if containers.opens_container[i] {
            let indent = leading_columns(line).0;
            close_bodies(&mut open, |body| body.indent >= indent, &mut code);
            // In the body around it the marker is a block of its own: it ends a list that
            // it is not part of, and the text after the container does not continue it.
            if let Some(body) = open.last_mut() {
                body.push(line);
                body.push("");
            }
            open.push(ContainerBody::new(indent));
            continue;
        }
        let indent = containers.has_body_indent(i).then_some(containers.container_indent[i]);
        close_bodies(&mut open, |body| Some(body.indent) > indent, &mut code);
        let Some(body) = open.last_mut().filter(|body| Some(body.indent) == indent) else {
            continue;
        };
        let at = body.push(line);
        // A `markdown` attribute says the element's whole body is markdown however
        // far in the author indented it, so its lines keep the reading the container
        // gave them.
        if containers.is_container_body[i] && !containers.in_html_markdown[i] {
            body.judged.push((i, at));
        }
    }
    close_bodies(&mut open, |_| true, &mut code);
    for line in code {
        containers.is_container_body[line] = false;
    }
}

/// The body of an admonition or a content tab, without what other containers in it hold.
struct ContainerBody {
    /// The column of the marker that opens the container.
    indent: usize,
    /// The lines of the body, at the column that the container gives them.
    text: String,
    /// Where each line stands in `text`.
    placed: Vec<std::ops::Range<usize>>,
    /// The lines that can be code, by their number in the document and in the body.
    judged: Vec<(usize, usize)>,
}

impl ContainerBody {
    fn new(indent: usize) -> Self {
        Self {
            indent,
            text: String::new(),
            placed: Vec::new(),
            judged: Vec::new(),
        }
    }

    /// Add a line to the body, and return its number there.
    ///
    /// Indentation is measured in columns, so a tab is worth what it takes to reach
    /// the next stop and the whitespace is rewritten as the spaces the parser would
    /// have counted.
    fn push(&mut self, line: &str) -> usize {
        let (columns, width) = leading_columns(line);
        let start = self.text.len();
        self.text
            .extend(std::iter::repeat_n(' ', columns.saturating_sub(self.indent + 4)));
        self.text.push_str(&line[width..]);
        self.text.push('\n');
        self.placed.push(start..self.text.len());
        self.placed.len() - 1
    }
}

/// Take the innermost of the `open` bodies off as long as they are `closed`, and add
/// the lines in them that are code to `code`.
fn close_bodies(open: &mut Vec<ContainerBody>, closed: impl Fn(&ContainerBody) -> bool, code: &mut Vec<usize>) {
    while let Some(body) = open.pop_if(|body| closed(body)) {
        // The parse is worth making only for a container that holds something.
        let is_blank = |&(_, at): &(usize, usize)| body.text[body.placed[at].clone()].trim().is_empty();
        if body.judged.iter().all(is_blank) {
            continue;
        }
        let is_code = code_in_body(&body.text, &body.placed);
        code.extend(
            body.judged
                .iter()
                .filter(|&&(_, at)| is_code[at])
                .map(|&(line, _)| line),
        );
    }
}

/// How often the body of a container is read again without the samples that were found in
/// it. The limit is for a text made to need many readings.
const MAX_READINGS: usize = 16;

/// Whether each line of `text`, the body of a container with a line at each of the
/// `placed` ranges, is code.
fn code_in_body(text: &str, placed: &[std::ops::Range<usize>]) -> Vec<bool> {
    use crate::utils::pymdown_blocks::{FenceSyntax, nested_fences};

    let lines = body_lines(text, placed);
    // The title in a header can hold a backtick, and CommonMark takes that line for text.
    let quoting: Vec<bool> = lines
        .iter()
        .map(|line| {
            let header = line.trim_start_matches([' ', '\t', '>']);
            header.starts_with("```") && header.trim_start_matches('`').contains('`')
        })
        .collect();
    let any_quoting = quoting.contains(&true);
    let mut samples = Vec::new();
    if any_quoting {
        samples = nested_fences(&lines, |_| false);
        samples.retain(|&(first, _)| quoting[first]);
    }
    let mut is_code = vec![false; placed.len()];
    for _ in 0..MAX_READINGS {
        // The parser pairs the end of a sample that it doesn't see with a later fence.
        let mut shown = text.to_owned();
        for &(first, last) in &samples {
            for at in &placed[first..=last] {
                shown.replace_range(at.start..at.end - 1, &" ".repeat(at.len() - 1));
            }
        }
        let parsed = parse_body(&shown);
        let found = if any_quoting || !parsed.html_blocks.is_empty() {
            unseen_fences(&lines, placed, &parsed, FenceSyntax::SuperFences, |index| {
                quoting[index]
            })
        } else {
            Vec::new()
        };
        is_code.fill(false);
        for &block in &parsed.code_blocks {
            is_code[lines_of(block, placed)].fill(true);
        }
        for &(first, last) in &found {
            is_code[first..=last].fill(true);
        }
        if found == samples {
            break;
        }
        samples = found;
    }
    is_code
}

/// The lines at the `placed` ranges of `text`, without their ends.
fn body_lines<'a>(text: &'a str, placed: &[std::ops::Range<usize>]) -> Vec<&'a str> {
    placed.iter().map(|at| &text[at.start..at.end - 1]).collect()
}

/// The lines that `block` is on, in a text with a line at each of the `placed` ranges. An
/// indented block starts at its text, not where the line starts.
fn lines_of((from, to): (usize, usize), placed: &[std::ops::Range<usize>]) -> std::ops::Range<usize> {
    placed.partition_point(|at| at.end <= from)..placed.partition_point(|at| at.start < to)
}

/// Parse `text`, the body of a container, which has no front matter.
fn parse_body(text: &str) -> crate::utils::code_block_utils::ParseResult {
    use crate::utils::code_block_utils::CodeBlockUtils;
    use crate::utils::parser_options::{MarkdownBody, rumdl_parser_options_for};

    let line_starts: Vec<usize> = std::iter::once(0)
        .chain(memchr::memchr_iter(b'\n', text.as_bytes()).map(|end| end + 1))
        .collect();
    let body = MarkdownBody::new(text, &line_starts, 0);
    let options = rumdl_parser_options_for(text);
    CodeBlockUtils::collect_code_blocks_and_spans(body, &line_starts, options, body.events(options))
}

/// The first and last line of each closed fence that the parser, which read `lines` as
/// `parsed`, did not see: one directly below a line of HTML, or with a header that
/// `is_text` for it. Each line stands at its range in `placed`.
///
/// CommonMark takes a fence below HTML for more HTML, up to a blank line. Python-Markdown
/// looks for fences first, and in any flavor it is meant as a sample.
fn unseen_fences(
    lines: &[&str],
    placed: &[std::ops::Range<usize>],
    parsed: &crate::utils::code_block_utils::ParseResult,
    syntax: crate::utils::pymdown_blocks::FenceSyntax,
    is_text: impl Fn(usize) -> bool,
) -> Vec<(usize, usize)> {
    let holds = |blocks: &[(usize, usize)], at: &std::ops::Range<usize>| {
        let next = blocks.partition_point(|&(_, to)| to <= at.start);
        blocks.get(next).is_some_and(|&(from, _)| from < at.end)
    };
    crate::utils::pymdown_blocks::closed_fences(lines, syntax, |index| {
        let below_html = index > 0 && holds(&parsed.html_blocks, &placed[index - 1]);
        !(below_html || is_text(index)) || holds(&parsed.code_blocks, &placed[index])
    })
}

/// Apply `<div markdown>`-style HTML block structure to the line info.
///
/// The `markdown` attribute on a block-level HTML element is Python-Markdown's
/// `md_in_html` opt-in and is also used by MkDocs Material for constructs like
/// grid cards.
///
/// Also clears `in_code_block` for container content, which the parser read as
/// an indented code block.
pub(super) fn detect_markdown_html_blocks(lines: &mut [LineInfo], containers: &ContainerLines) {
    for (i, line) in lines.iter_mut().enumerate() {
        line.in_mkdocs_html_markdown = containers.in_html_markdown.get(i).copied().unwrap_or(false);
        line.in_markdown_span = containers.in_markdown_span.get(i).copied().unwrap_or(false);
        line.closes_markdown_element = containers.closes_markdown_element.get(i).copied().unwrap_or(false);
        if containers.is_container_body(i) {
            line.in_code_block = false;
        }
    }
}

/// Detect MkDocs-specific constructs (admonitions, tabs, definition lists)
/// and populate the corresponding fields in LineInfo
pub(super) fn detect_mkdocs_line_info(
    content_lines: &[&str],
    lines: &mut [LineInfo],
    flavor: MarkdownFlavor,
    containers: &ContainerLines,
) {
    if flavor != MarkdownFlavor::MkDocs {
        return;
    }

    use crate::utils::mkdocs_definition_lists;

    // Track definition list context
    let mut in_definition = false;

    for (i, line) in content_lines.iter().enumerate() {
        if i >= lines.len() {
            break;
        }

        lines[i].in_admonition = containers.in_admonition[i];
        lines[i].in_content_tab = containers.in_content_tab[i];
        lines[i].is_container_marker |= containers.opens_container[i];
        if containers.is_container_body(i) {
            lines[i].in_code_block = false;
        }

        // Skip remaining detection for lines in actual code blocks
        if lines[i].in_code_block {
            continue;
        }

        // Check for definition list items
        if mkdocs_definition_lists::is_definition_line(line) {
            in_definition = true;
            lines[i].in_definition_list = true;
        } else if in_definition {
            // Check if continuation
            if mkdocs_definition_lists::is_definition_continuation(line) {
                lines[i].in_definition_list = true;
            } else if line.trim().is_empty() {
                // Blank line might continue definition
                lines[i].in_definition_list = true;
            } else if mkdocs_definition_lists::could_be_term_line(line) {
                // This could be a new term - check if followed by definition
                if i + 1 < content_lines.len() && mkdocs_definition_lists::is_definition_line(content_lines[i + 1]) {
                    lines[i].in_definition_list = true;
                } else {
                    in_definition = false;
                }
            } else {
                in_definition = false;
            }
        } else if mkdocs_definition_lists::could_be_term_line(line) {
            // Check if this is a term followed by a definition
            if i + 1 < content_lines.len() && mkdocs_definition_lists::is_definition_line(content_lines[i + 1]) {
                lines[i].in_definition_list = true;
                in_definition = true;
            }
        }
    }
}

/// Detect Obsidian comment blocks (%%...%%) in Obsidian flavor
///
/// Obsidian comments use `%%` as delimiters:
/// - Inline: `text %%hidden%% text`
/// - Block: `%%\nmulti-line\n%%`
///
/// Comments do NOT nest - the first `%%` after an opening `%%` closes the comment.
/// Comments are NOT detected inside code blocks or HTML comments.
///
/// Returns the computed comment ranges for use by rules that need position-level checking.
pub(super) fn detect_obsidian_comments(
    content: &str,
    lines: &mut [LineInfo],
    flavor: MarkdownFlavor,
    code_span_ranges: &[(usize, usize)],
    html_comment_ranges: &[crate::utils::skip_context::ByteRange],
    body_start: usize,
) -> ObsidianCommentScan {
    if flavor != MarkdownFlavor::Obsidian || !content.contains("%%") {
        return ObsidianCommentScan::default();
    }

    let code = lines
        .iter()
        .filter(|line| line.in_code_block)
        .map(|line| (line.byte_offset, line.byte_offset + line.byte_len))
        .chain(code_span_ranges.iter().copied());
    let scan = compute_obsidian_comment_ranges(content, code, html_comment_ranges, body_start);

    // Both sequences are in source order. A line with visible text beside
    // either delimiter still needs position-level checks.
    let mut comments = scan.ranges.iter().peekable();
    for line in lines {
        while comments.peek().is_some_and(|&&(_, end)| end <= line.byte_offset) {
            comments.next();
        }
        let Some(&(start, end)) = comments.peek().copied() else {
            break;
        };
        if start <= line.byte_offset && line.byte_offset + line.byte_len <= end {
            line.in_obsidian_comment = true;
        }
    }

    scan
}

/// What a scan of the content found for Obsidian `%%` comments.
#[derive(Debug, Default)]
pub(super) struct ObsidianCommentScan {
    /// Byte ranges of the comments, in document order. An unclosed comment
    /// still gets a range, running to the end of the document, because that is
    /// how much of the document Obsidian hides.
    pub ranges: Vec<(usize, usize)>,
    /// Byte offset of a `%%` that no second `%%` closes. A closed comment can
    /// also end at the end of the document, so the fact is carried out of the
    /// scan rather than inferred from the last range.
    pub unterminated: Option<usize>,
}

/// Compute byte ranges for all Obsidian comments in the content
///
/// Returns a vector of (start, end) byte offset pairs for each comment.
/// Comments do not nest - first `%%` after an opening `%%` closes it.
///
/// The scan starts at `body_start`, the byte offset of the first line after
/// front matter. A `%%` in a YAML value is part of the value, and treating it
/// as a delimiter would hide the rest of the note from every rule.
pub(super) fn compute_obsidian_comment_ranges(
    content: &str,
    code: impl Iterator<Item = (usize, usize)>,
    html_comment_ranges: &[crate::utils::skip_context::ByteRange],
    body_start: usize,
) -> ObsidianCommentScan {
    let code = crate::utils::skip_context::SkipRegions::new(code.collect());
    let mut scan = ObsidianCommentScan::default();
    let mut delimiters = content[body_start..]
        .match_indices("%%")
        .map(|(i, _)| body_start + i)
        .filter(|&i| !code.contains(i));
    // Code protects literal delimiters. HTML comments can hide openers,
    // but an HTML opener inside an Obsidian comment cannot hide its closer.
    while let Some(start) =
        delimiters.find(|&i| !crate::utils::skip_context::is_in_html_comment_ranges(html_comment_ranges, i))
    {
        if let Some(close) = delimiters.next() {
            scan.ranges.push((start, close + 2));
        } else {
            scan.ranges.push((start, content.len()));
            scan.unterminated = Some(start);
        }
    }
    scan
}

/// Detect kramdown-specific constructs (extension blocks, IALs, ALDs)
/// and populate the corresponding fields in LineInfo
pub(super) fn detect_kramdown_line_info(content: &str, lines: &mut [LineInfo], flavor: MarkdownFlavor) {
    if !flavor.supports_kramdown_syntax() {
        return;
    }

    use crate::utils::kramdown_utils;

    let mut in_extension_block = false;

    for line in lines.iter_mut() {
        let line_content = line.content(content);
        let trimmed = line_content.trim();

        // Extension block tracking takes priority over base parser flags.
        // The base parser doesn't know about kramdown extensions, so it may
        // mark lines inside {::nomarkdown} or {::comment} as code blocks
        // or HTML blocks. We need to keep tracking the extension block
        // through these regions.
        if in_extension_block {
            line.in_kramdown_extension_block = true;
            if kramdown_utils::is_kramdown_extension_close(trimmed) {
                in_extension_block = false;
            }
            continue;
        }

        // Outside extension blocks, skip code blocks, front matter, and HTML comments
        if line.in_code_block || line.in_front_matter || line.in_html_comment {
            continue;
        }

        // Check for self-closing extension blocks first ({::options ... /}, {::comment /})
        if kramdown_utils::is_kramdown_extension_self_closing(trimmed) {
            line.in_kramdown_extension_block = true;
            continue;
        }

        // Check for multi-line extension block opening
        if kramdown_utils::is_kramdown_extension_open(trimmed) {
            line.in_kramdown_extension_block = true;
            in_extension_block = true;
            continue;
        }

        // Check for block IAL or ALD (standalone lines with {: ...} syntax)
        if kramdown_utils::is_kramdown_block_attribute(trimmed) {
            line.is_kramdown_block_ial = true;
        }
    }
}

/// Helper to mark lines within a byte range
pub(super) fn mark_lines_in_range<F>(lines: &mut [LineInfo], content: &str, start: usize, end: usize, mut f: F)
where
    F: FnMut(&mut LineInfo),
{
    // Find lines that overlap with the range
    for line in lines.iter_mut() {
        let line_start = line.byte_offset;
        let line_end = line.byte_offset + line.byte_len;

        // Check if this line overlaps with the range
        if line_start < end && line_end > start {
            f(line);
        }
    }

    // Silence unused warning for content (needed for signature consistency)
    let _ = content;
}

/// Count leading ASCII space characters (tabs do not count).
fn count_leading_spaces(s: &str) -> usize {
    s.bytes().take_while(|&b| b == b' ').count()
}

/// A colon fence opener is 0–3 leading spaces, then `:::`, then at least one
/// non-whitespace character. Tabs before `:::` disqualify the line.
fn is_colon_fence_opener(line: &str) -> bool {
    let spaces = count_leading_spaces(line);
    if spaces > 3 {
        return false;
    }
    let rest = &line[spaces..];
    if rest.starts_with('\t') {
        return false;
    }
    rest.starts_with(":::") && !rest[3..].trim().is_empty()
}

/// A colon fence closer is 0–3 leading spaces, then `:::`, then only whitespace.
fn is_colon_fence_closer(line: &str) -> bool {
    let spaces = count_leading_spaces(line);
    if spaces > 3 {
        return false;
    }
    let rest = &line[spaces..];
    if rest.starts_with('\t') {
        return false;
    }
    rest.starts_with(":::") && rest[3..].trim().is_empty()
}

/// Detect Azure DevOps colon code fences (`:::lang … :::`) and mark their
/// lines as `in_code_block`. Returns one detail per fence, carrying its byte
/// range so the caller can extend `code_blocks` for byte-range consumers, and
/// the opener's info string (`:::makefile` and `::: makefile` both give
/// `makefile`) so rules can tell one fence language from another.
///
/// Only runs when `flavor.supports_colon_code_fences()`. Skips lines already
/// in front matter or HTML comments. Nesting is not supported — the first bare
/// `:::` after an opener closes the block.
pub(super) fn detect_azure_colon_fences(
    content: &str,
    lines: &mut [LineInfo],
    flavor: MarkdownFlavor,
) -> Vec<crate::utils::code_block_utils::CodeBlockDetail> {
    if !flavor.supports_colon_code_fences() {
        return Vec::new();
    }

    let mut fences: Vec<crate::utils::code_block_utils::CodeBlockDetail> = Vec::new();
    let mut open_fence: Option<(usize, String)> = None;

    for line in lines.iter_mut() {
        if line.in_front_matter || line.in_html_comment {
            continue;
        }

        let line_content = line.content(content);

        if open_fence.is_none() {
            if !line.in_code_block && is_colon_fence_opener(line_content) {
                // The opener guarantees `:::` sits right after the leading spaces.
                let info = line_content[count_leading_spaces(line_content) + 3..]
                    .trim()
                    .to_string();
                open_fence = Some((line.byte_offset, info));
                line.in_code_block = true;
            }
        } else {
            // Inside an open fence — mark everything as code.
            line.in_code_block = true;

            if is_colon_fence_closer(line_content) {
                let (start, info_string) = open_fence.take().unwrap();
                // End is exclusive: byte after the last byte of the closer line
                // (including its newline if present).
                let end = (line.byte_offset + line.byte_len + 1).min(content.len());
                fences.push(crate::utils::code_block_utils::CodeBlockDetail {
                    start,
                    end,
                    is_fenced: true,
                    info_string,
                    content_column: None,
                    closed: true,
                    enclosing: Vec::new(),
                });
            }
        }
    }

    // Unclosed fence — extend to end of document.
    if let Some((start, info_string)) = open_fence {
        fences.push(crate::utils::code_block_utils::CodeBlockDetail {
            start,
            end: content.len(),
            is_fenced: true,
            info_string,
            content_column: None,
            closed: false,
            enclosing: Vec::new(),
        });
    }

    fences
}

#[cfg(test)]
mod colon_fence_tests {
    use crate::config::MarkdownFlavor;
    use crate::lint_context::LintContext;

    fn azure_ctx(content: &str) -> LintContext<'_> {
        LintContext::new(content, MarkdownFlavor::AzureDevOps, None)
    }

    fn standard_ctx(content: &str) -> LintContext<'_> {
        LintContext::new(content, MarkdownFlavor::Standard, None)
    }

    /// Each line says whether MkDocs shows it as "code" or as "text".
    #[test]
    fn test_mkdocs_containers_tell_indented_code_from_text() {
        let pages = [
            ("one container", "!!! note\n\n    text\n\n        code\n\n    text\n"),
            (
                "a list around it",
                "- item\n\n    !!! note\n\n        text\n\n            code\n\n        text\n",
            ),
            (
                "a numbered list around it",
                "1. item\n\n    !!! note\n\n            code\n",
            ),
            (
                "a list in it",
                "!!! note\n\n    - item\n\n        text\n\n            code\n",
            ),
            (
                "an admonition in a list in it",
                "!!! note\n\n    - item\n\n        !!! tip\n\n            text\n\n                code\n\n        text\n\n            code\n",
            ),
            (
                "an empty admonition in a list in it",
                "!!! note\n\n    - item\n\n        !!! tip\n\n        text\n",
            ),
            (
                "a tab in a list in it",
                "!!! note\n\n    - item\n\n        === \"Tab\"\n\n            text\n\n        text\n",
            ),
            (
                "code after an admonition in it",
                "!!! note\n\n    !!! tip\n\n        text\n\n    text\n\n        code\n",
            ),
            (
                "code before an admonition in it",
                "!!! note\n\n        code\n    !!! tip\n\n        text\n",
            ),
            (
                "a tab in a tab",
                "=== \"A\"\n\n    === \"B\"\n\n        text\n\n            code\n\n    text\n\n        code\n\n    text\n",
            ),
            (
                "a tab after a tab in a tab",
                "=== \"A\"\n\n    === \"B\"\n\n        text\n\n    === \"C\"\n\n            code\n\n        text\n\n    text\n",
            ),
            (
                "a fence that is not closed in one before it",
                "!!! note\n\n    ```\n    fence\n\n!!! note\n\n    text\n\n        code\n",
            ),
            (
                "a fence that is not closed in a tab in it",
                "=== \"A\"\n\n    === \"B\"\n\n        ```\n        fence\n\n    text\n\n        code\n",
            ),
            (
                "a fence that is not closed in a tab in an admonition",
                "!!! note\n\n    === \"A\"\n\n        ```\n        code\n\n    text\n\n        code\n\n    !!! tip\n\n        text\n",
            ),
            (
                "a fence that is not closed in an admonition in a tab",
                "=== \"A\"\n\n    !!! note\n\n        ```\n        code\n\n    text\n\n        code\n\n    === \"B\"\n\n        text\n",
            ),
            (
                "a fence, and a line that only looks like one",
                "!!! note\n\n    ```\n    code\n\n    code\n    ```\n    text\n\n    ```sample``` is inline\n\n    text\n",
            ),
            (
                "a fence in a list in it",
                "!!! note\n\n    - ```\n      code\n      ```\n\n    text\n",
            ),
            (
                "a header shown in a fence in it",
                "=== \"A\"\n\n    ```\n    !!! note\n        code\n    === \"B\"\n        code\n    code\n    ```\n\n    text\n",
            ),
            (
                "two containers that end together",
                "!!! note\n\n    === \"A\"\n\n        text\n\ntext\n\n    code\n",
            ),
            (
                "text that is indented too little for it",
                "!!! note\n\n    text\n\n   text\n\n    code\n",
            ),
            (
                "an admonition after one that is deeper in it",
                "!!! note\n\n    - item\n\n        !!! tip\n\n            text\n\n    !!! tip\n\n        text\n\n      text\n\n        code\n",
            ),
            (
                "tabs without quotes at the margin",
                "=== A\n\n    text\n\n        code\n\n    === B\n\n        code\n",
            ),
            (
                "a tab in the header of one",
                "===+\t\"A\"\t\n\n    text\n\n    ===\t\"B\"\n\n        text\n\n            code\n",
            ),
            (
                "a list before an admonition in it",
                "!!! note\n\n    - item\n\n    !!! tip\n\n        text\n\n      text\n\n        code\n",
            ),
            (
                "a list with an admonition in it, and text after the list",
                "!!! note\n\n    1. item\n\n        !!! tip\n\n            text\n\n    text\n\n        code\n",
            ),
            (
                "a list before a tab in it",
                "!!! note\n\n    1. item\n\n    === \"A\"\n\n        text\n\n     text\n\n        code\n",
            ),
            (
                "tabs with modifiers",
                "===! \"A\"\n\n    text\n\n    ===+ \"B\"\n\n        text\n\n            code\n\n===+! \"C\"\n\n    text\n",
            ),
            (
                "a tab shown in a fence",
                "```markdown\n=== \"A\"\n    code\n```\n\ntext\n\n    code\n",
            ),
            (
                "a tab in a tab shown in a fence",
                "```markdown\n=== \"A\"\n    === \"B\"\n        code\n    code\n```\n\ntext\n",
            ),
            (
                "a tab shown in indented code",
                "text\n\n    === \"A\"\n\n        code\n\ntext\n",
            ),
            (
                "a tab indented with a space and a tab",
                "=== \"A\"\n\n \t=== \"B\"\n\n        text\n\n             code\n\n \ttext\n",
            ),
            (
                "tabs for the indent",
                "!!! note\n\n\ttext\n\n\t\tcode\n\n\t!!! tip\n\n\t\ttext\n\n\t\t\tcode\n\n\ttext\n",
            ),
            (
                "an admonition in a definition",
                "Term\n\n:   Text\n\n    !!! note\n\n        text\n\n            code\n\n    text\n\n        code\n",
            ),
            (
                "an admonition right below the text of a definition",
                "Term\n:   Text\n    !!! note\n\n        text\n\n            code\n",
            ),
            (
                "admonitions right below text in a definition",
                "Term\n:   Text\n    !!! note\n        text\n    !!! note\n        text\n\n        text\n\n            code\n",
            ),
            (
                "an admonition right below the text of a definition in an admonition",
                "!!! note\n\n    Term\n    :   Text\n        !!! tip\n            Text\n\n            code\n",
            ),
            (
                "a tab in a definition",
                "Term\n:   Text\n\n    === \"A\"\n\n        text\n\n            code\n\n    === \"B\"\n\n        text\n",
            ),
            (
                "an admonition in the second definition of a term",
                "Term\n:   Text\n\n:   Text\n\n    ??? note\n\n        text\n",
            ),
            (
                "a definition in an admonition",
                "!!! note\n\n    Term\n\n    :   Text\n\n        !!! tip\n\n            text\n\n                code\n\n        text\n",
            ),
            (
                "a list in a definition",
                "Term\n:   Text\n\n    - item\n\n        !!! note\n\n            text\n\n                code\n",
            ),
            (
                "a definition in a list",
                "- item\n\n    Term\n\n    :   Text\n\n        !!! note\n\n            code\n",
            ),
            (
                "a definition below a heading",
                "# Title\n\n:   Text\n\n    === \"A\"\n\n        text\n",
            ),
            (
                "a definition below a comment",
                "Text\n\n<!-- comment -->\n\n:   Text\n\n    === \"A\"\n\n        text\n",
            ),
            (
                "a definition below a rule",
                "Text\n\n---\n\n:   Text\n\n    !!! note\n\n        text\n",
            ),
            (
                "an admonition shown below a list and a rule",
                "- item\n***\n\n    !!! note\n\n        code\n",
            ),
            (
                "a definition without a term",
                ":   Text\n\n    !!! note\n\n        code\n",
            ),
            (
                "an admonition shown in a definition",
                "Term\n:   Text\n\n        !!! note\n\n            code\n",
            ),
            (
                "a rule of plus signs on top",
                "=== \"A\"\n    +++\n\n    ~~~\n    +++\n    code\n    ~~~\n\n    text\n",
            ),
            (
                "a fence below HTML",
                "!!! note\n\n    <hr>\n    ~~~\n    code\n\n    code\n    ~~~\n\n    text\n",
            ),
            (
                "a fence in HTML",
                "=== \"A\"\n\n    <div>\n    ```html\n    code\n    ```\n    </div>\n\n    text\n\n        code\n",
            ),
            (
                "a fence below HTML in a list in it",
                "!!! note\n\n    - item\n\n        <br>\n        ~~~\n        code\n        ~~~\n\n        text\n",
            ),
            (
                "a fence below HTML in a fence",
                "!!! note\n\n    <hr>\n    ~~~\n    code\n\n    <pre>\n    ~~~\n\n    text\n",
            ),
            (
                "two fences below HTML",
                "!!! note\n\n    <hr>\n    ~~~\n    code\n    ~~~\n    <hr>\n    ```\n    code\n    ```\n\n    text\n",
            ),
            (
                "a fence with a backtick in its title",
                "!!! note\n\n    ```sh title=\"With `curl`\"\n    code\n\n    code\n    ```\n\n    text\n\n    ```sh\n    code\n    ```\n    text\n",
            ),
            (
                "a fence with a backtick in its title, in a list in it",
                "!!! note\n\n    - item\n\n        ```sh title=\"With `curl`\"\n        code\n        ```\n\n        text\n",
            ),
            (
                "a header with a backtick in it that a fence shows",
                "!!! note\n\n    ~~~\n    ```sh title=\"With `curl`\"\n    ~~~\n\n    text\n",
            ),
            (
                "a definition in a list in it",
                "!!! note\n\n    - item\n\n        Term\n        :   Text\n\n            text\n\n            === \"A\"\n\n                text\n\n                    code\n\n            === \"B\"\n\n                text\n",
            ),
            (
                "a fence below HTML that is not closed",
                "!!! note\n\n    <hr>\n    ~~~\n\n    text\n\n    <hr>\n\n    text\n",
            ),
        ];
        let titled = "    ```sh title=\"With `curl`\"\n    code\n    ```\n\n    text\n\n".repeat(40);
        let many_titled = format!("!!! note\n\n{titled}");
        for (name, page) in pages
            .into_iter()
            .chain([("many fences with a title", many_titled.as_str())])
        {
            let ctx = LintContext::new(page, MarkdownFlavor::MkDocs, None);
            for (number, (line, info)) in page.lines().zip(&ctx.lines).enumerate() {
                if matches!(line.trim(), "code" | "text") {
                    assert_eq!(
                        info.in_code_block,
                        line.trim() == "code",
                        "{name}, line {}:\n{page}",
                        number + 1
                    );
                }
            }
        }
    }

    #[test]
    fn test_colon_fence_basic_marks_content_as_code_block() {
        let content = "::: mermaid\nflowchart LR\n    A --> B\n:::\n";
        let ctx = azure_ctx(content);
        assert!(ctx.lines[0].in_code_block, "opener should be in_code_block");
        assert!(ctx.lines[1].in_code_block, "content should be in_code_block");
        assert!(ctx.lines[2].in_code_block, "content should be in_code_block");
        assert!(ctx.lines[3].in_code_block, "closer should be in_code_block");
    }

    #[test]
    fn test_colon_fence_no_space_variant() {
        let content = ":::mermaid\ndata\n:::\n";
        let ctx = azure_ctx(content);
        assert!(ctx.lines[0].in_code_block);
        assert!(ctx.lines[1].in_code_block);
        assert!(ctx.lines[2].in_code_block);
    }

    #[test]
    fn test_colon_fence_space_variant() {
        let content = "::: mermaid\ndata\n:::\n";
        let ctx = azure_ctx(content);
        assert!(ctx.lines[0].in_code_block);
        assert!(ctx.lines[1].in_code_block);
        assert!(ctx.lines[2].in_code_block);
    }

    #[test]
    fn test_bare_colon_without_opener_is_not_a_block() {
        let content = "Some text\n:::\nMore text\n";
        let ctx = azure_ctx(content);
        assert!(!ctx.lines[0].in_code_block);
        assert!(
            !ctx.lines[1].in_code_block,
            "bare ::: without opener should not be code block"
        );
        assert!(!ctx.lines[2].in_code_block);
    }

    #[test]
    fn test_four_leading_spaces_is_not_opener() {
        let content = "    ::: mermaid\ndata\n:::\n";
        let ctx = azure_ctx(content);
        // 4 spaces = indented code, not a colon opener
        assert!(!ctx.lines[1].in_code_block, "content should not be in_code_block");
    }

    #[test]
    fn test_three_leading_spaces_is_opener() {
        let content = "   ::: mermaid\ndata\n   :::\n";
        let ctx = azure_ctx(content);
        assert!(ctx.lines[0].in_code_block);
        assert!(ctx.lines[1].in_code_block);
        assert!(ctx.lines[2].in_code_block);
    }

    #[test]
    fn test_colon_fence_inside_front_matter_ignored() {
        let content = "---\ntitle: test\n---\n::: mermaid\ndata\n:::\n";
        let ctx = azure_ctx(content);
        // Front matter lines 0-2 are in_front_matter; colon block starts at line 3
        assert!(ctx.lines[3].in_code_block);
        assert!(ctx.lines[4].in_code_block);
        assert!(ctx.lines[5].in_code_block);
    }

    #[test]
    fn test_standard_flavor_does_not_treat_colon_as_code_block() {
        let content = "::: mermaid\nflowchart LR\n    A --> B\n:::\n";
        let ctx = standard_ctx(content);
        for line in &ctx.lines {
            assert!(
                !line.in_code_block,
                "standard flavor should not mark colon blocks as code"
            );
        }
    }

    #[test]
    fn test_colon_fence_byte_ranges_in_code_blocks() {
        let content = "text\n::: mermaid\ndiagram\n:::\nafter\n";
        let ctx = azure_ctx(content);
        let diagram_line_start = ctx.lines[2].byte_offset;
        let in_block = ctx
            .code_blocks
            .iter()
            .any(|&(s, e)| diagram_line_start >= s && diagram_line_start < e);
        assert!(in_block, "diagram line should be in code_blocks byte ranges");
    }

    #[test]
    fn test_colon_fence_content_not_flagged_by_md013() {
        use crate::rule::Rule;
        use crate::rules::md013_line_length::MD013LineLength;
        let long_line = "A".repeat(200);
        let content = format!("::: mermaid\n{long_line}\n:::\n");
        let ctx = azure_ctx(&content);
        let rule = MD013LineLength::default();
        let warnings = rule.check(&ctx).unwrap();
        assert!(
            warnings.is_empty(),
            "MD013 should not fire inside colon fence: {warnings:?}"
        );
    }
}

// ============================================================================
// MyST Markdown Detection
// ============================================================================

/// Check if a line is a MyST colon directive opener.
/// Pattern: 0-3 leading spaces, 3+ colons, immediately followed by `{name}`.
/// Returns the fence width and directive name for an opener.
pub(super) fn myst_colon_directive_opener(line: &str) -> Option<(usize, &str)> {
    let spaces = count_leading_spaces(line);
    if spaces > 3 {
        return None;
    }
    let rest = &line[spaces..];
    if rest.starts_with('\t') {
        return None;
    }
    let colon_count = rest.bytes().take_while(|&b| b == b':').count();
    if colon_count < 3 {
        return None;
    }
    let after_colons = &rest[colon_count..];
    if after_colons.starts_with('{') && after_colons.contains('}') {
        let name = after_colons.trim_start_matches('{').split('}').next().unwrap_or("");
        if !name.is_empty() && name.chars().next().is_some_and(|c| c.is_alphabetic() || c == '_') {
            return Some((colon_count, name));
        }
    }
    None
}

impl super::LintContext<'_> {
    /// Only matched directives can be realigned. The broader directive ranges
    /// include unclosed blocks and can also cover examples inside literal text.
    pub(crate) fn myst_fence_pairs(&self) -> Vec<(usize, usize)> {
        struct Fence {
            line: usize,
            width: usize,
            directive: bool,
            allows_nested: bool,
        }

        let mut pairs = Vec::new();
        let mut stack: Vec<Fence> = Vec::new();
        // Backtick directives can expose Markdown for prose rules. Their
        // original fences still bound the colon scan, including CSV data.
        let mut fenced = self
            .code_block_details
            .iter()
            .filter(|block| block.is_fenced)
            .peekable();
        let mut options_end = 0;
        for (index, info) in self.lines.iter().enumerate() {
            let text = info.content(self.content);
            let indent = count_leading_spaces(text);
            if indent > 3 || !text[indent..].starts_with(":::") {
                continue;
            }
            let rest = &text[indent..];
            let width = rest.bytes().take_while(|&b| b == b':').count();
            while fenced.next_if(|block| block.end <= info.byte_offset).is_some() {}
            let excluded = info.in_front_matter
                || info.in_code_block
                || fenced.peek().is_some_and(|block| block.start <= info.byte_offset)
                || info.in_html_block
                || info.in_html_comment
                || (info.in_list_block && self.myst_item_at(info).is_some())
                || info.list_item.is_some()
                || info.blockquote.is_some()
                || self.line_holds_html_block(index);

            // MyST finds the outer closer before parsing its body. A wide
            // enough bare run therefore ends the outermost matching fence.
            let pos = stack.partition_point(|f| f.width > width);
            if rest[width..].trim_matches([' ', '\t', '\r']).is_empty()
                && let Some(open) = stack.get(pos)
            {
                if excluded {
                    // The Markdown parse spans a MyST boundary. Even later
                    // lines can now be on the wrong side of a code fence.
                    break;
                }
                if open.directive {
                    pairs.push((open.line, index));
                }
                stack.truncate(pos);
                // Even unterminated options end with their directive.
                options_end = 0;
                continue;
            }
            if excluded || info.byte_offset < options_end {
                continue;
            }
            if let Some(conflict) = stack.get_mut(pos) {
                // This child cannot close independently. Keep the outer
                // boundary but leave its ambiguous indentation untouched.
                conflict.directive = false;
                conflict.allows_nested = false;
                stack.truncate(pos + 1);
                continue;
            }
            if stack.last().is_some_and(|parent| !parent.allows_nested) {
                continue;
            }
            let name = myst_colon_directive_opener(text).map(|(_, name)| name);
            let has_content = name.is_some_and(holds_markdown);
            if has_content {
                // YAML and indented option values can contain examples.
                // Never scan the same option region again for nested fences.
                options_end = info.byte_offset + myst_options_end(&self.content[info.byte_offset..]);
            }
            stack.push(Fence {
                line: index,
                width,
                directive: name.is_some(),
                // MyST strips the parent's indent before reading the body.
                // Only an unindented parent preserves source columns.
                allows_nested: has_content && indent == 0,
            });
        }
        pairs
    }
}

/// Detect MyST colon fence directives (`:::{name} ... :::`) and mark their
/// lines as `in_myst_directive`. Returns byte ranges for each detected directive.
///
/// Supports nesting: outer directives use more colons than inner ones.
pub(super) fn detect_myst_colon_directives(
    content: &str,
    lines: &mut [LineInfo],
    flavor: MarkdownFlavor,
    target_exclusions: &mut ByteRanges,
) -> Vec<(usize, usize)> {
    if !flavor.supports_myst_directives() {
        return Vec::new();
    }

    let mut ranges: Vec<(usize, usize)> = Vec::new();
    // Open directives retain their name until their extent is known.
    let mut stack: Vec<(usize, usize, &str)> = Vec::new();
    // True while the lines immediately following an opener are still the directive's
    // option block (`:key: value`), before any prose body. Mirrors the backtick path:
    // option lines are structural metadata, not prose, so they are flagged
    // `in_code_block` to keep reflow (MD013) from joining them.
    let mut in_option_region = false;
    // Where the options of the innermost directive end. A value in them can show an
    // opener, but a closer ends the directive there too.
    let mut options_end = 0;

    for line in lines.iter_mut() {
        if line.in_front_matter || line.in_html_comment || line.in_code_block {
            continue;
        }

        let line_content = line.content(content);
        let in_options = line.byte_offset < options_end;

        if let Some((colon_count, name)) = myst_colon_directive_opener(line_content).filter(|_| !in_options) {
            stack.push((colon_count, line.byte_offset, name));
            options_end = line.byte_offset + myst_options_end(&content[line.byte_offset..]);
            line.in_myst_directive = true;
            line.is_container_marker = true;
            in_option_region = true;
        } else if !stack.is_empty() {
            // Check if this is a closer for any level in the stack
            // Closers match the innermost directive with <= colon count
            let spaces = count_leading_spaces(line_content);
            let rest = if spaces <= 3 { &line_content[spaces..] } else { "" };

            if let Some(colon_count) = bare_colons(rest) {
                in_option_region = false;
                options_end = 0;
                // Find the innermost directive this closer matches
                // A closer with N colons closes the innermost directive with <= N colons
                if let Some(pos) = stack.iter().rposition(|&(c, _, _)| c <= colon_count) {
                    let (_, start, name) = stack.remove(pos);
                    // Also remove any inner directives that were opened after this one
                    for (_, inner, name) in stack.drain(pos..) {
                        target_exclusions.push(directive_target_exclusion(content, inner, line.byte_offset, name));
                    }
                    let end = (line.byte_offset + line.byte_len + 1).min(content.len());
                    target_exclusions.push(directive_target_exclusion(content, start, end, name));
                    ranges.push((start, end));
                    line.in_myst_directive = true;
                    line.is_container_marker = true;
                } else {
                    // Not a valid closer, mark as directive content if inside one
                    line.in_myst_directive = true;
                }
            } else {
                // Regular content inside a directive.
                line.in_myst_directive = true;
                let trimmed = line_content.trim();
                let is_option_line = myst_option_field(trimmed);
                if in_option_region && is_option_line {
                    // Structural option line: keep verbatim, do not reflow.
                    line.in_code_block = true;
                } else {
                    // First prose/blank line ends the option block; the body reflows.
                    in_option_region = false;
                }
            }
        }
    }

    // An unclosed directive ends with the document.
    for (_, start, name) in stack {
        target_exclusions.push(directive_target_exclusion(content, start, content.len(), name));
        ranges.push((start, content.len()));
    }

    ranges.sort_by_key(|&(s, _)| s);
    ranges
}

/// The number of colons in `text`, the rest of a line, when it can close a directive.
fn bare_colons(text: &str) -> Option<usize> {
    let count = text.bytes().take_while(|&byte| byte == b':').count();
    (count >= 3 && text[count..].trim().is_empty()).then_some(count)
}

/// Detect MyST `%` comments and mark their lines.
/// Pattern: 0-3 leading spaces followed by `%`.
pub(super) fn detect_myst_comments(
    content: &str,
    lines: &mut [LineInfo],
    flavor: MarkdownFlavor,
) -> Vec<(usize, usize)> {
    if !flavor.supports_myst_comments() {
        return Vec::new();
    }

    let mut ranges: Vec<(usize, usize)> = Vec::new();

    for line in lines.iter_mut() {
        if line.in_code_block || line.in_front_matter || line.in_html_comment || line.in_myst_directive {
            continue;
        }

        let line_content = line.content(content);
        let spaces = count_leading_spaces(line_content);
        if spaces > 3 {
            continue;
        }
        let rest = &line_content[spaces..];
        if rest.starts_with('%') {
            line.is_myst_comment = true;
            let end = (line.byte_offset + line.byte_len + 1).min(content.len());
            ranges.push((line.byte_offset, end));
        }
    }

    ranges
}

/// Field-list option such as `:caption:`, distinct from a nested colon fence.
fn myst_option_field(text: &str) -> bool {
    text.strip_prefix(':')
        .and_then(|field| field.split_once(':'))
        .is_some_and(|(name, _)| !name.is_empty() && !name.chars().any(char::is_whitespace))
}

/// The opaque prefix of a directive, including its initial options. For a
/// literal or unknown directive the whole body is opaque.
fn directive_target_exclusion(source: &str, start: usize, end: usize, name: &str) -> (usize, usize) {
    if !holds_markdown(name) {
        return (start, end);
    }
    (start, start + myst_options_end(&source[start..end]))
}

/// Where the options of `directive`, a text that begins with its opener, end.
fn myst_options_end(directive: &str) -> usize {
    let opener = directive.find('\n').map_or(directive.len(), |newline| newline + 1);
    opener + myst_options_len(&directive[opener..])
}

/// How much of `body`, the lines below the opener of a directive, its options take up.
fn myst_options_len(body: &str) -> usize {
    let mut offset = 0;
    let mut lines = body.split_inclusive('\n').peekable();
    if lines.peek().is_some_and(|line| line.trim() == "---") {
        offset += lines.next().unwrap().len();
        for line in lines {
            offset += line.len();
            if line.trim() == "---" {
                break;
            }
        }
    } else {
        offset += lines
            .take_while(|line| myst_option_field(line.trim_start()))
            .map(str::len)
            .sum::<usize>();
    }
    offset
}

/// Detect MyST targets (`(label)=`) and block breaks (`+++`) and mark their lines.
///
/// Both are block-level syntax of myst-parser's block rules, which interrupt a
/// paragraph, a quote and a list, and which an indented code block (4 or more
/// columns) shields. A target is a line that starts with `(`, ends with `)=` and
/// has a label between; the label is otherwise unrestricted. A block break is
/// three or more `+`, and whatever follows them is its JSON metadata.
///
/// Targets are recognized in Markdown directive bodies. Code, directive options,
/// front matter, comments, HTML and math are skipped. `html_block_lines` lists
/// the parser's blocks in document order, including those opened in a container.
pub(super) fn detect_myst_targets(
    content: &str,
    lines: &mut [LineInfo],
    flavor: MarkdownFlavor,
    html_block_lines: &[std::ops::Range<usize>],
    mut exclusions: ByteRanges,
) {
    if !flavor.supports_myst_targets() {
        return;
    }

    let mut html_runs = html_block_lines.iter().peekable();
    let mut html_end_line = 0;
    exclusions.sort_unstable();
    let mut exclusions = exclusions.into_iter().peekable();
    let mut opaque_end_byte = 0;
    for (idx, line) in lines.iter_mut().enumerate() {
        while let Some(run) = html_runs.next_if(|run| run.start <= idx) {
            html_end_line = html_end_line.max(run.end);
        }
        while let Some((_, end)) = exclusions.next_if(|&(start, _)| start <= line.byte_offset) {
            opaque_end_byte = opaque_end_byte.max(end);
        }
        if line.in_code_block
            || line.in_front_matter
            || line.in_html_comment
            || line.in_html_block
            || line.in_math_block
            || line.byte_offset < opaque_end_byte
            || line.is_myst_comment
            || idx < html_end_line
        {
            continue;
        }

        let line_content = line.content(content);
        let spaces = count_leading_spaces(line_content);
        if spaces > 3 {
            continue;
        }
        let rest = &line_content[spaces..];
        if rest.starts_with('\t') {
            continue;
        }

        if is_myst_target_text(rest) {
            line.is_myst_target = true;
        } else if !line.in_myst_directive && rest.starts_with("+++") {
            line.is_myst_block_break = true;
        }
    }
}

/// Whether `text`, a line without its indentation, is a MyST target: it starts
/// with `(`, ends with `)=` once trailing whitespace is dropped, and holds a
/// label between them.
pub(crate) fn is_myst_target_text(text: &str) -> bool {
    let trimmed = text.trim();
    trimmed.len() > "()=".len() && trimmed.starts_with('(') && trimmed.ends_with(")=")
}

/// Known MyST content-bearing directives whose body should be linted as markdown.
const MYST_CONTENT_DIRECTIVES: &[&str] = &[
    "note",
    "warning",
    "tip",
    "hint",
    "important",
    "caution",
    "danger",
    "admonition",
    "attention",
    "error",
    "seealso",
    "topic",
    "sidebar",
    "margin",
    "exercise",
    "solution",
    "dropdown",
    "tab-item",
    "grid",
    "card",
    "tab-set",
    "toggle",
    "proof",
    "prf:proof",
    "prf:theorem",
    "prf:lemma",
    "prf:definition",
    "prf:criterion",
    "prf:remark",
    "prf:conjecture",
    "prf:corollary",
    "prf:algorithm",
    "prf:example",
    "prf:property",
    "prf:observation",
    "prf:proposition",
    "prf:assumption",
    "figure",
    "table",
    "list-table",
    "csv-table",
];

/// Check if a MyST directive name is content-bearing (body is markdown, not code).
fn is_myst_content_directive(name: &str) -> bool {
    MYST_CONTENT_DIRECTIVES.contains(&name)
}

/// Whether the body of a directive is Markdown as a whole. CSV cells are data even when
/// the directive accepts a Markdown caption.
fn holds_markdown(name: &str) -> bool {
    is_myst_content_directive(name) && name != "csv-table"
}

/// Directives with code or data in the body, or the source of a chart.
const MYST_LITERAL_DIRECTIVES: &[&str] = &[
    "actdiag",
    "altair-plot",
    "anywidget",
    "autosummary",
    "bibliography",
    "blockdiag",
    "bokeh-plot",
    "code",
    "code-block",
    "code-cell",
    "csv-table",
    "digraph",
    "doctest",
    "eval-rst",
    "graph",
    "graphviz",
    "index",
    "inheritance-diagram",
    "ipython",
    "jupyter-execute",
    "literalinclude",
    "math",
    "mermaid",
    "meta",
    "myst",
    "nwdiag",
    "parsed-literal",
    "plantuml",
    "plot",
    "productionlist",
    "prompt",
    "raw",
    "raw-cell",
    "seqdiag",
    "sourcecode",
    "testcleanup",
    "testcode",
    "testoutput",
    "testsetup",
    "tikz",
    "toctree",
    "uml",
];

/// Whether the body of a directive is known to be a sample or data. An extension can add
/// a directive with any name, and most of these hold Markdown. A name can go on with the
/// format of the body, as `raw:latex` does.
fn holds_sample(name: &str) -> bool {
    MYST_LITERAL_DIRECTIVES.contains(&name.split(':').next().unwrap_or(name))
}

/// Detect MyST backtick directives (` ```{name} `) and clear `in_code_block` for
/// content-bearing directives so their body is linted as markdown.
///
/// Code-bearing directives ({code-cell}, {code-block}, {raw}, etc.) keep `in_code_block = true`.
///
/// Returns each body that is markdown, without the code in it. Adds the lines of code in
/// them on which a footnote definition starts.
pub(super) fn detect_myst_backtick_directives(
    content: &str,
    lines: &mut [LineInfo],
    flavor: MarkdownFlavor,
    code_block_details: &[crate::utils::code_block_utils::CodeBlockDetail],
    line_offsets: &[usize],
    target_exclusions: &mut ByteRanges,
    footnote_definition_starts: &mut Vec<usize>,
) -> Vec<ContainerText> {
    let mut bodies = Vec::new();
    if !flavor.supports_myst_directives() {
        return bodies;
    }

    for block in code_block_details {
        if !block.is_fenced {
            continue;
        }

        // Check if info string matches MyST directive pattern: {name} or {name} args
        let info = block.info_string.trim();
        if !info.starts_with('{') || !info.contains('}') {
            continue;
        }

        let name = info.trim_start_matches('{').split('}').next().unwrap_or("");
        if name.is_empty() || !name.chars().next().is_some_and(|c| c.is_alphabetic() || c == '_') {
            continue;
        }

        // Find the line index for this block's start byte offset
        let start_line_idx = line_offsets
            .partition_point(|&offset| offset <= block.start)
            .saturating_sub(1);
        let end_line_idx = line_offsets
            .partition_point(|&offset| offset < block.end)
            .min(lines.len());

        // Mark the opener line as a directive
        if let Some(line) = lines.get_mut(start_line_idx) {
            line.in_myst_directive = true;
        }

        // For content-bearing directives, clear in_code_block for body lines.
        if is_myst_content_directive(name) {
            if !holds_markdown(name) {
                target_exclusions.push((block.start, block.end));
            }
            let body_end = end_line_idx.saturating_sub(usize::from(block.closed)).min(lines.len());
            let start = (start_line_idx + 1).min(body_end);
            // The closer and options retain the fenced block's code protection.
            for line in &mut lines[start..end_line_idx] {
                line.in_myst_directive = true;
            }
            let (mut text, placed) = directive_text(content, &lines[start..body_end], block);
            let options_end = myst_options_len(&text.text);
            let options = placed.partition_point(|at| at.start < options_end);
            for at in &placed[..options] {
                text.blank(at);
            }
            let body = &mut lines[start + options..body_end];
            let footnotes = read_directive_body(&mut text, &placed[options..], body);
            footnote_definition_starts.extend(footnotes.iter().map(|index| start + options + index));
            bodies.push(text);
        } else {
            // Code-bearing directive (e.g. `{eval-rst}`, `{code-block}`): the body is
            // opaque code, so keep `in_code_block` set on the body lines. Mark every
            // line of the directive (opener, body, closer) as `in_myst_directive` so
            // rules that skip directive structure (MD046, MD048) treat the whole block
            // as one directive. Marking only the fences left the indented body lines
            // looking like a standalone indented code block to those rules.
            let body_end = end_line_idx.min(lines.len());
            for line in &mut lines[start_line_idx..body_end] {
                line.in_myst_directive = true;
            }
        }
    }
    bodies
}

/// The directives with colons in the body of a fenced directive.
#[derive(Default, PartialEq)]
struct NestedDirectives {
    /// The lines of the options, and of the samples.
    literal: Vec<usize>,
    /// The lines that open or close a directive, and the column where each stands in the
    /// text around the directive.
    markers: Vec<(usize, usize)>,
    /// How many columns of its indentation each line has from the directives around it.
    margins: Vec<usize>,
}

/// Read the directives in `text`, the body of a fenced one with a line at each of the
/// `placed` ranges. A line that `is_hidden` opens and closes nothing, where the second
/// argument says that it would open a directive. The text of the list items around a line
/// starts at its `item_column`.
///
/// A directive in a sample is part of the sample. The body of any other one is dedented by
/// as much as its opener is indented.
fn nested_directives(
    text: &str,
    placed: &[std::ops::Range<usize>],
    is_hidden: impl Fn(usize, bool) -> bool,
    item_column: impl Fn(usize) -> usize,
) -> NestedDirectives {
    struct Open {
        colons: usize,
        column: usize,
        /// Where the text of the list items around the directive starts.
        start: usize,
        /// The largest `start` from the first open directive to this one.
        largest_start: usize,
        is_sample: bool,
    }
    /// The indentation of the directive at this place in the stack, behind the column where
    /// the text of the list items around it starts.
    struct Margin {
        directive: usize,
        start: usize,
        columns: usize,
    }

    let mut found = NestedDirectives::default();
    let mut stack: Vec<Open> = Vec::new();
    // Only for the directives with an indentation.
    let mut margins: Vec<Margin> = Vec::new();
    let mut options_end = 0;
    for (index, at) in placed.iter().enumerate() {
        let line = &text[at.start..at.end - 1];
        let spaces = count_leading_spaces(line);
        let rest = &line[spaces..];
        let dedented = |margins: &[Margin]| {
            margins.iter().fold(spaces, |column, margin| {
                column - margin.columns.min(column.saturating_sub(margin.start))
            })
        };
        let column = dedented(&margins);
        let closing = bare_colons(rest);
        // Text to the left of a list item ends it, with the directives that are open in it.
        if closing.is_none() && !rest.is_empty() {
            let kept = stack.partition_point(|open| open.largest_start <= column);
            if kept < stack.len() {
                stack.truncate(kept);
                margins.truncate(margins.partition_point(|margin| margin.directive < kept));
                options_end = 0;
            }
        }
        let is_literal = index < options_end || stack.last().is_some_and(|open| open.is_sample);

        let opener = (!is_literal)
            .then(|| myst_colon_directive_opener(rest))
            .flatten()
            .filter(|_| !is_hidden(index, true))
            .map(|(colons, name)| {
                let start = if column > 0 { item_column(index).min(column) } else { 0 };
                (colons, name, start)
            });
        if let Some((colons, name, start)) = opener
            && column <= start + 3
        {
            if column > start {
                margins.push(Margin {
                    directive: stack.len(),
                    start,
                    columns: column - start,
                });
            }
            stack.push(Open {
                colons,
                column,
                start,
                largest_start: stack.last().map_or(start, |open| open.largest_start.max(start)),
                is_sample: holds_sample(name),
            });
            let options = at.end + myst_options_len(&text[at.end..]);
            options_end = placed.partition_point(|at| at.start < options);
            found.markers.push((index, column));
            found.margins.push(0);
            continue;
        }

        if let Some(colons) = closing
            && let Some(closed) = stack.iter().rposition(|open| open.colons <= colons)
        {
            let around = margins.partition_point(|margin| margin.directive < closed);
            let column = dedented(&margins[..around]);
            if column <= stack[closed].start + 3 && !is_hidden(index, false) {
                // This line is not part of a list in the directive.
                found.markers.push((index, column.min(stack[closed].column)));
                found.margins.push(0);
                stack.truncate(closed);
                margins.truncate(around);
                options_end = 0;
                continue;
            }
        }

        if is_literal {
            found.literal.push(index);
        }
        found.margins.push(spaces - column);
    }
    found
}

/// Mark the code in `lines`, the body of a fenced directive, each of which stands in
/// `text` where `placed` says. Leaves nothing in `text` of the samples in nested
/// directives, nor of the options of the other ones, and takes the indentation of these
/// off their bodies. The lines that open and close them turn into headings, or into blank
/// ones below HTML, which end what stands above them as such a line does.
///
/// Returns the lines of code on which a footnote definition starts.
fn read_directive_body(
    text: &mut ContainerText,
    placed: &[std::ops::Range<usize>],
    lines: &mut [LineInfo],
) -> Vec<usize> {
    use super::document_parser::blocks::BlockFacts;
    use crate::utils::code_block_utils::{footnote_label_end, strip_enclosure};
    use crate::utils::parser_options::MarkdownBody;
    use crate::utils::pymdown_blocks::FenceSyntax;
    use crate::utils::skip_context::{is_in_html_comment_ranges, scan_html_comments};

    // A sample can hold what opens a block over the text behind it, and a block can hide
    // what looks like a directive. So the text is read again without the samples until
    // that finds the same ones.
    let whole = text.clone();
    let source = body_lines(&whole.text, placed);
    let mut known = NestedDirectives::default();
    // The lines that close a directive below HTML, where a heading is more HTML.
    let mut ends_html = vec![false; placed.len()];
    let mut footnotes = Vec::new();
    for _ in 0..MAX_READINGS {
        let parsed = parse_body(&text.text);
        for line in lines.iter_mut() {
            line.in_code_block = false;
            line.is_container_marker = false;
        }
        footnotes.clear();
        for &(from, to) in &parsed.code_blocks {
            let block = lines_of((from, to), placed);
            // Only a label that opens a footnote can stand before a block.
            let before = &text.text[placed[block.start].start..from];
            if before
                .find("[^")
                .is_some_and(|label| footnote_label_end(&before[label..]).is_some())
            {
                footnotes.push(block.start);
            }
            for line in &mut lines[block] {
                line.in_code_block = true;
            }
        }
        let fences = if parsed.html_blocks.is_empty() {
            Vec::new()
        } else {
            unseen_fences(&source, placed, &parsed, FenceSyntax::CommonMark, |_| false)
        };
        for &(first, last) in &fences {
            for line in &mut lines[first..=last] {
                line.in_code_block = true;
            }
        }
        let comments = scan_html_comments(&text.text, &parsed.code_spans, &parsed.code_blocks, 0).ranges;

        // Classify nested literal regions only within this fenced body.
        // Its fence owns the outer spacing checked by MD031.
        let in_html = |index: usize| {
            let start = placed[index].start;
            let next = parsed.html_blocks.partition_point(|&(from, _)| from <= start);
            next > 0 && start < parsed.html_blocks[next - 1].1
        };
        let is_hidden = |index: usize, opens: bool| {
            // No directive opens in HTML, but one around it can close there.
            lines[index].in_code_block
                || (opens && in_html(index))
                || is_in_html_comment_ranges(&comments, placed[index].start)
        };
        let blocks = std::cell::OnceCell::new();
        let item_column = |index: usize| {
            let blocks = blocks.get_or_init(|| BlockFacts::parse(MarkdownBody::new(&text.text, &[0], 0)));
            let line = &text.text[placed[index].clone()];
            let enclosing = blocks.enclosing(&text.text, placed[index].start, line);
            strip_enclosure(line, &enclosing).map_or(0, |at| at.col)
        };
        let mut read = nested_directives(&whole.text, placed, is_hidden, item_column);
        read.literal
            .extend(fences.iter().flat_map(|&(first, last)| first..=last));
        read.literal.sort_unstable();
        read.literal.dedup();
        for &index in &read.literal {
            lines[index].in_code_block = true;
        }
        for &(index, _) in &read.markers {
            lines[index].is_container_marker = true;
        }
        let mut is_settled = read == known;
        for marker in &read.markers {
            let index = marker.0;
            // Only a blank line ends HTML at the column of the heading.
            if !ends_html[index] && in_html(index) && known.markers.binary_search(marker).is_ok() {
                ends_html[index] = true;
                is_settled = false;
            }
        }
        if is_settled {
            break;
        }
        text.clone_from(&whole);
        text.dedent(placed, &read.margins);
        for &index in &read.literal {
            text.blank(&placed[index]);
        }
        for &(index, column) in &read.markers {
            if ends_html[index] {
                text.blank(&placed[index]);
            } else {
                text.colons_to_heading(&placed[index], column);
            }
        }
        known = read;
    }
    footnotes
}

/// The `lines` of the body of the fenced directive `block`, without the prefix that the
/// fence and the containers around it give them, and where each stands in that text.
fn directive_text(
    content: &str,
    lines: &[LineInfo],
    block: &crate::utils::code_block_utils::CodeBlockDetail,
) -> (ContainerText, Vec<std::ops::Range<usize>>) {
    use crate::utils::code_block_utils::{Enclosure, strip_enclosure, visual_column};

    let line_start = content[..block.start].rfind(['\n', '\r']).map_or(0, |end| end + 1);
    let prefix = &content[line_start..block.start];
    let opaque = |enclosure: &Enclosure| matches!(enclosure, Enclosure::Opaque { .. });
    let (enclosing, fence_indent) = if let Some(depth) = block.enclosing.iter().position(opaque) {
        // How far a line has to be indented in this container is unknown, but no line of
        // the body stands left of that, and the text that opens it is not wider.
        let around = &block.enclosing[..depth];
        let (around, opener) = strip_enclosure(prefix, around).map_or((&[][..], 0), |at| (around, at.col));
        let columns = lines.iter().filter_map(|line| {
            let line = line.content(content);
            let (columns, text) = strip_enclosure(line, around).unwrap_or_default().indent(line);
            text.map(|_| columns)
        });
        let width = visual_column(content, block.start) - opener;
        (around, columns.min().unwrap_or(0).min(width))
    } else {
        let indent = strip_enclosure(prefix, &block.enclosing).map_or(0, |at| at.indent(prefix).0);
        (&block.enclosing[..], indent)
    };
    let mut text = ContainerText::default();
    let placed = lines
        .iter()
        .map(|line| {
            let line_content = line.content(content);
            let mut at = strip_enclosure(line_content, enclosing).unwrap_or_default();
            at.take_whitespace(line_content, fence_indent);
            let (columns, start) = at.indent(line_content);
            let (columns, start) = start.map_or((0, line_content.len()), |start| (columns, start));
            text.push(
                &indented_line(line_content, start, columns),
                line.byte_offset,
                start,
                columns,
            )
        })
        .collect();
    (text, placed)
}

/// Detect MyST role syntax (`{rolename}`content``) and return byte ranges.
/// Roles look like `{name}`content`` where name is alphanumeric with hyphens/underscores.
pub(super) fn detect_myst_role_ranges(
    content: &str,
    lines: &[LineInfo],
    flavor: MarkdownFlavor,
    code_blocks: &[(usize, usize)],
) -> Vec<(usize, usize)> {
    if !flavor.supports_myst_roles() {
        return Vec::new();
    }

    let mut ranges: Vec<(usize, usize)> = Vec::new();
    let bytes = content.as_bytes();

    for line in lines {
        if line.in_code_block || line.in_front_matter || line.in_html_comment {
            continue;
        }

        let line_start = line.byte_offset;
        let line_end = line.byte_offset + line.byte_len;
        let line_bytes = &bytes[line_start..line_end];

        let mut i = 0;
        while i < line_bytes.len() {
            // Look for `{` that starts a role
            if line_bytes[i] != b'{' {
                i += 1;
                continue;
            }

            let role_start = line_start + i;

            // Check if inside a code block (byte-range check)
            if code_blocks.iter().any(|&(s, e)| role_start >= s && role_start < e) {
                i += 1;
                continue;
            }

            // Parse role name: {name}
            let mut j = i + 1;
            if j >= line_bytes.len() || !(line_bytes[j].is_ascii_alphabetic() || line_bytes[j] == b'_') {
                i += 1;
                continue;
            }
            while j < line_bytes.len()
                && (line_bytes[j].is_ascii_alphanumeric()
                    || line_bytes[j] == b'-'
                    || line_bytes[j] == b'_'
                    || line_bytes[j] == b':'
                    || line_bytes[j] == b'.')
            {
                j += 1;
            }
            if j >= line_bytes.len() || line_bytes[j] != b'}' {
                i += 1;
                continue;
            }
            j += 1; // past '}'

            // Must be immediately followed by backtick(s)
            if j >= line_bytes.len() || line_bytes[j] != b'`' {
                i += 1;
                continue;
            }

            // Count opening backticks
            let backtick_start = j;
            while j < line_bytes.len() && line_bytes[j] == b'`' {
                j += 1;
            }
            let backtick_count = j - backtick_start;

            // Find matching closing backticks
            let mut found_close = false;
            while j + backtick_count <= line_bytes.len() {
                if line_bytes[j] == b'`' {
                    let close_count = line_bytes[j..].iter().take_while(|&&b| b == b'`').count();
                    if close_count == backtick_count {
                        j += close_count;
                        found_close = true;
                        break;
                    }
                    j += close_count;
                } else {
                    j += 1;
                }
            }

            if found_close {
                let role_end = line_start + j;
                ranges.push((role_start, role_end));
                i = j;
            } else {
                i += 1;
            }
        }
    }

    ranges.sort_by_key(|&(s, _)| s);
    ranges
}

#[cfg(test)]
mod myst_tests {
    use crate::config::MarkdownFlavor;
    use crate::lint_context::LintContext;

    fn myst_ctx(content: &str) -> LintContext<'_> {
        LintContext::new(content, MarkdownFlavor::MyST, None)
    }

    #[test]
    fn test_myst_colon_directive_basic() {
        let content = ":::{note}\nThis is a note.\n:::\n";
        let ctx = myst_ctx(content);
        assert!(ctx.lines[0].in_myst_directive);
        assert!(ctx.lines[1].in_myst_directive);
        assert!(ctx.lines[2].in_myst_directive);
        assert!(!ctx.lines[0].in_code_block);
        assert!(!ctx.lines[1].in_code_block);
    }

    #[test]
    fn test_myst_colon_directive_nested() {
        let content = "::::{note}\n:::{warning}\nInner content\n:::\nOuter content\n::::\n";
        let ctx = myst_ctx(content);
        for (i, line) in ctx.lines[..6].iter().enumerate() {
            assert!(line.in_myst_directive, "line {i} should be in_myst_directive");
        }
    }

    #[test]
    fn test_myst_comment() {
        let content = "% This is a comment\nRegular text\n";
        let ctx = myst_ctx(content);
        assert!(ctx.lines[0].is_myst_comment);
        assert!(!ctx.lines[1].is_myst_comment);
    }

    #[test]
    fn test_myst_comment_not_in_standard_flavor() {
        let content = "% This is a comment\n";
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        assert!(!ctx.lines[0].is_myst_comment);
    }

    fn target_flags(content: &str) -> Vec<bool> {
        myst_ctx(content).lines.iter().map(|line| line.is_myst_target).collect()
    }

    fn break_flags(content: &str) -> Vec<bool> {
        myst_ctx(content)
            .lines
            .iter()
            .map(|line| line.is_myst_block_break)
            .collect()
    }

    #[test]
    fn test_myst_target_line() {
        assert_eq!(target_flags("(sphinx)=\n\n# Intro\n"), [true, false, false]);
        assert_eq!(target_flags("   (sphinx)=  \n"), [true]);
        assert_eq!(target_flags("(my label: 1)=\n"), [true], "labels are unrestricted");
        assert_eq!(target_flags("(a)=\n(b)=\n# H\n"), [true, true, false]);
    }

    #[test]
    fn test_myst_target_interrupts_a_paragraph() {
        let ctx = myst_ctx("Para\n(x)=\nmore\n");
        assert!(!ctx.lines[0].is_myst_target);
        assert!(ctx.lines[1].is_myst_target);
        assert!(!ctx.lines[2].is_myst_target);
    }

    #[test]
    fn test_myst_target_rejects_non_targets() {
        for text in [
            "Text (sphinx)= inline.",
            "(sphinx)= tail",
            "(sphinx)",
            "()=",
            "    (sphinx)=",
            "\t(sphinx)=",
            "> (sphinx)=",
            "- (sphinx)=",
        ] {
            assert_eq!(target_flags(&format!("{text}\n")), [false], "{text:?}");
        }
    }

    #[test]
    fn test_myst_target_not_flagged_in_opaque_blocks() {
        for content in [
            "```\n(x)=\n```\n",
            "---\ntitle: a\n(x)=\n---\n",
            "<!--\n(x)=\n-->\n",
            "<div>\n(x)=\n</div>\n",
            "- item\n\n  <div>\n  (x)=\n  </div>\n",
            "$$\n(x)=\n$$\n",
        ] {
            assert!(
                target_flags(content).iter().all(|&flag| !flag),
                "target flagged inside an opaque block: {content:?}"
            );
        }
    }

    #[test]
    fn myst_targets_and_breaks_resume_after_container_html() {
        // A list marker before the tag leaves the block out of the line-level HTML flags.
        let content = concat!(
            "(before)=\n",
            "- <pre>\n  (raw)=\n  +++\n  text</pre>\n",
            "(between)=\n+++\n",
            "- <pre>\n  +++\n  (raw)=\n  text</pre>\n",
            "+++\n(after)=\n",
        );
        let ctx = myst_ctx(content);
        for line in &ctx.lines {
            let text = line.content(content);
            let target = matches!(text, "(before)=" | "(between)=" | "(after)=");
            assert_eq!(line.is_myst_target, target, "target on {text:?}");
            assert_eq!(line.is_myst_block_break, text == "+++", "break on {text:?}");
        }
    }

    #[test]
    fn myst_targets_only_in_markdown_parts_of_directives() {
        for fence in [":::", "````"] {
            for name in ["code-block", "raw", "csv-table", "custom-unknown"] {
                let input = format!("{fence}{{{name}}}\n(literal)=\n{fence}\n");
                assert!(!target_flags(&input).contains(&true), "{input}");
            }
            // Only a `---` block holds indented lines. An option is one line.
            for (metadata, targets) in [
                ("---\ncaption: |\n  (metadata)=\n---", &["(body)="][..]),
                (":caption: value\n  (below)=", &["  (below)=", "(body)="]),
            ] {
                let input = format!("{fence}{{note}}\n{metadata}\n(body)=\n{fence}\n");
                let flagged: Vec<_> = input
                    .lines()
                    .zip(target_flags(&input))
                    .filter_map(|(line, target)| target.then_some(line))
                    .collect();
                assert_eq!(flagged, targets, "{input}");
            }
            let input = format!("{fence}{{note}}\n~~~\n(example)=\n~~~\n(body)=\n{fence}\n");
            let flags = target_flags(&input);
            assert!(!flags[2] && flags[4], "{input}");
        }
        let mixed = "````{note}\n:::{raw}\n(literal)=\n:::\n(body)=\n````\n";
        let flags = target_flags(mixed);
        assert!(!flags[2] && flags[4], "{mixed}");
        let in_sample = "````{note}\n::::{raw}\n:::{tip}\n(literal)=\n:::\n(literal)=\n::::\n(body)=\n````\n";
        let flags = target_flags(in_sample);
        assert!(!flags[3] && !flags[5] && flags[7], "{in_sample}");
        let inverted = ":::{note}\n::::{raw}\n(literal)=\n:::\n(outside)=\n";
        let flags = target_flags(inverted);
        assert!(!flags[2] && flags[4], "{inverted}");
    }

    #[test]
    fn unclosed_colon_directive_ends_at_enclosing_backtick_fence() {
        let input = "````{note}\nIntro.\n:::{raw}\n(literal)=\n````\n\n+++\n% comment\n(outside)=\n";
        let ctx = myst_ctx(input);
        assert!(!ctx.lines[3].is_myst_target);
        assert!(ctx.lines[6].is_myst_block_break);
        assert!(ctx.lines[7].is_myst_comment);
        assert!(ctx.lines[8].is_myst_target);
    }

    #[test]
    fn test_myst_target_not_in_standard_flavor() {
        let ctx = LintContext::new("(sphinx)=\n+++\n", MarkdownFlavor::Standard, None);
        assert!(!ctx.lines[0].is_myst_target);
        assert!(!ctx.lines[1].is_myst_block_break);
    }

    #[test]
    fn test_myst_block_break_line() {
        assert_eq!(break_flags("+++\n"), [true]);
        assert_eq!(break_flags("+++ {\"tags\": [\"a\"]}\n"), [true]);
        assert_eq!(break_flags("++++\n"), [true]);
        assert_eq!(break_flags("  +++\n"), [true]);
        for text in ["++", "    +++", "+ item", "text +++", "> +++"] {
            assert_eq!(break_flags(&format!("{text}\n")), [false], "{text:?}");
        }
    }

    #[test]
    fn test_myst_structural_line_covers_comment_target_and_break() {
        let ctx = myst_ctx("% c\n(x)=\n+++\ntext\n");
        let flags: Vec<bool> = ctx
            .lines
            .iter()
            .map(crate::lint_context::types::LineInfo::is_myst_structural_line)
            .collect();
        assert_eq!(flags, [true, true, true, false]);
    }

    #[test]
    fn test_myst_target_ends_setext_paragraph() {
        let ctx = myst_ctx("Para\n(x)=\n===\n");
        assert!(ctx.lines.iter().all(|line| line.heading.is_none()));
        let standard = LintContext::new("Para\n(x)=\n===\n", MarkdownFlavor::Standard, None);
        assert!(standard.lines.iter().any(|line| line.heading.is_some()));
    }

    #[test]
    fn test_myst_backtick_content_directive() {
        let content = "```{note}\nThis is **markdown** content.\n```\n";
        let ctx = myst_ctx(content);
        assert!(ctx.lines[0].in_myst_directive);
        assert!(ctx.lines[1].in_myst_directive);
        assert!(
            !ctx.lines[1].in_code_block,
            "content directive body should not be in_code_block"
        );
    }

    #[test]
    fn test_myst_backtick_code_directive() {
        let content = "```{code-cell} python\nprint('hello')\n```\n";
        let ctx = myst_ctx(content);
        assert!(ctx.lines[0].in_myst_directive);
        assert!(
            ctx.lines[1].in_code_block,
            "code directive body should remain in_code_block"
        );
    }

    #[test]
    fn test_myst_role_detection() {
        let content = "See {ref}`my-label` for details.\n";
        let ctx = myst_ctx(content);
        // The role should be detected
        assert!(ctx.is_in_myst_role(4)); // byte position of `{ref}`
    }

    #[test]
    fn test_myst_role_not_in_standard_flavor() {
        let content = "See {ref}`my-label` for details.\n";
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        assert!(!ctx.is_in_myst_role(4));
    }
}
