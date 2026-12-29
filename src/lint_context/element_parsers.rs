use super::flavor_detection::leading_columns;
use super::source_positions::SourcePositions;
use crate::config::MarkdownFlavor;
use crate::utils::code_block_utils::CodeBlockUtils;
use crate::utils::mkdocs_admonitions;
use crate::utils::mkdocs_tabs;
use crate::utils::parser_options::{document_events, rumdl_parser_options_for};
use crate::utils::regex_cache::URL_SIMPLE_REGEX;
use pulldown_cmark::{Event, Options, Tag, TagEnd};
use regex::Regex;
use std::sync::LazyLock;

use super::types::*;

/// Pattern for email addresses
static BARE_EMAIL_PATTERN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[a-zA-Z0-9._%+-]+@[a-zA-Z0-9.-]+\.[a-zA-Z]{2,}").unwrap());

/// Visit flavor-specific Markdown bodies with a byte map back to the document.
/// Pulldown-cmark treats the surrounding container as an HTML or code block.
fn visit_container_inline_sources(
    flavor: MarkdownFlavor,
    content: &str,
    lines: &[LineInfo],
    markers: &[char],
    separate_blocks: bool,
    visit: impl FnMut(&str, &[(usize, usize)]),
) {
    match flavor {
        MarkdownFlavor::MkDocs => visit_mkdocs_inline_sources(content, lines, markers, separate_blocks, visit),
        MarkdownFlavor::MDX => visit_jsx_inline_sources(content, lines, markers, separate_blocks, visit),
        _ => {}
    }
}

/// Markdown from a container, without what the container puts before each line.
#[derive(Clone, Default)]
pub(super) struct ContainerText {
    pub(super) text: String,
    /// Where each line and what follows its indentation begin, in `text` and in the
    /// document.
    pub(super) line_map: Vec<(usize, usize)>,
}

impl ContainerText {
    /// Add a line that `indented_line` gives, which begins at `offset` in the document.
    /// Returns where it stands in the text.
    pub(super) fn push(&mut self, line: &str, offset: usize, start: usize, columns: usize) -> std::ops::Range<usize> {
        let at = self.text.len();
        self.line_map.push((at, offset + start.saturating_sub(columns)));
        self.line_map.push((at + columns, offset + start));
        self.text.push_str(line);
        self.text.push('\n');
        at..self.text.len()
    }

    /// Leave nothing to read of the line that stands `at` this range.
    pub(super) fn blank(&mut self, at: &std::ops::Range<usize>) {
        self.text.replace_range(at.start..at.end - 1, &" ".repeat(at.len() - 1));
    }

    /// Take as many columns as `margins` says of its indentation off each line that stands at
    /// one of the `placed` ranges. The lines keep their length.
    pub(super) fn dedent(&mut self, placed: &[std::ops::Range<usize>], margins: &[usize]) {
        let mut text = String::with_capacity(self.text.len());
        let mut copied = 0;
        for (at, &columns) in placed.iter().zip(margins).filter(|&(_, &columns)| columns > 0) {
            text.push_str(&self.text[copied..at.start]);
            text.push_str(&self.text[at.start + columns..at.end - 1]);
            text.extend(std::iter::repeat_n(' ', columns));
            copied = at.end - 1;
            let first = self.line_map.partition_point(|&(from, _)| from < at.start);
            self.line_map[first].1 += columns;
            self.line_map[first + 1].0 -= columns;
        }
        text.push_str(&self.text[copied..]);
        self.text = text;
    }

    /// Make a heading at `column` of the line of a colon fence that stands `at` this range.
    pub(super) fn colons_to_heading(&mut self, at: &std::ops::Range<usize>, column: usize) {
        let fence = self.text[at.clone()].trim_start_matches(' ').trim_start_matches(':');
        let start = at.start + column;
        let count = at.end - fence.len() - start;
        self.text
            .replace_range(start..start + count, &format!("{:count$}", "#"));
    }
}

/// The text of `line` from the byte `start` on, behind `columns` spaces.
///
/// The parser measures indentation in columns, so what remains of an indentation that
/// is written with a tab becomes the spaces that the parser counts.
pub(super) fn indented_line(line: &str, start: usize, columns: usize) -> std::borrow::Cow<'_, str> {
    match start.checked_sub(columns) {
        Some(from) if line.as_bytes()[from..start].iter().all(|&byte| byte == b' ') => line[from..].into(),
        _ => (" ".repeat(columns) + &line[start..]).into(),
    }
}

fn visit_mkdocs_inline_sources(
    content: &str,
    lines: &[LineInfo],
    markers: &[char],
    separate_blocks: bool,
    mut visit: impl FnMut(&str, &[(usize, usize)]),
) {
    let is_header = |line: &LineInfo| {
        let text = line.content(content);
        line.is_container_marker
            && !line.in_code_block
            && (mkdocs_admonitions::is_admonition_start(text)
                || mkdocs_tabs::is_tab_marker(text)
                || mkdocs_tabs::opens_tab(text))
    };
    // Fences belong to their surrounding list or container. The Markdown
    // parser skips their contents and resumes at the correct list indentation.
    let in_run = |line: &LineInfo| line.in_mkdocs_container() && (separate_blocks || !line.in_code_block);
    // Process contiguous runs of lines in one MkDocs container. `margins` holds the
    // column of each body around the current line.
    let mut margins = Vec::new();
    let mut html_tags = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        // Find start of a container run
        if !in_run(&lines[i]) {
            if !lines[i].in_mkdocs_container() {
                html_tags.clear();
                margins.clear();
            }
            i += 1;
            continue;
        }

        let run_start = i;
        let header = is_header(&lines[i]);
        if !lines[i].is_blank {
            let column = lines[i].visual_indent;
            margins.truncate(margins.partition_point(|&margin| margin <= column));
            if header {
                margins.push(column + 4);
            }
        }
        while i < lines.len() && in_run(&lines[i]) {
            let line = &lines[i];
            // Titles are distinct inline contexts. Returning to a less indented
            // container ends its nested body, whose lines need their own dedent.
            if i > run_start
                && (header
                    || is_header(line)
                    || !line.is_blank && margins.last().is_some_and(|&margin| line.visual_indent < margin))
            {
                break;
            }
            i += 1;
        }
        let run_end = i;

        // Skip runs without relevant inline syntax.
        let has_syntax = lines[run_start..run_end]
            .iter()
            .any(|li| li.content(content).contains(markers));
        if !has_syntax {
            continue;
        }

        // The indentation that all lines have belongs to the containers around them.
        let margin = lines[run_start..run_end]
            .iter()
            .filter(|li| !li.is_blank && li.visual_indent > 0)
            .map(|li| li.visual_indent)
            .min()
            .unwrap_or(0);

        let mut dedented = ContainerText::default();
        // Only a block element opens HTML in a container. An inline tag on the first line is
        // part of a paragraph, so one starts above it.
        let first = &lines[run_start];
        if !separate_blocks && first.content(content).trim_start().starts_with('<') {
            dedented.push("x", first.byte_offset, 0, 0);
        }
        // The margin around the text read so far. A run can go on inside a list item
        // that opened before a nested body, which the run doesn't have. The indentation
        // of that text belongs to the item, until a later block returns to a smaller one.
        let mut text_margin = None;
        for (index, li) in (run_start..).zip(&lines[run_start..run_end]) {
            let line_content = li.content(content);
            let (columns, start) = leading_columns(line_content);
            if !li.is_blank && !li.in_code_block {
                let own = if columns > 0 { columns } else { margin };
                let current = text_margin.get_or_insert(own);
                if index > run_start && lines[index - 1].is_blank {
                    *current = own.min(*current);
                }
            }
            let columns = columns.saturating_sub(text_margin.unwrap_or(margin));
            let mut stripped = indented_line(line_content, start, columns);
            if li.in_mkdocs_html_markdown && !separate_blocks {
                stripped = crate::utils::mkdocs_html_markdown::inline_source(&stripped, &mut html_tags)
                    .into_owned()
                    .into();
            }
            if !separate_blocks && stripped.contains('|') && stripped.contains('`') {
                stripped = crate::utils::table_utils::TableUtils::mask_pipes_in_inline_code(&stripped).into();
            }
            dedented.push(&stripped, li.byte_offset, start, columns);
        }

        visit(&dedented.text, &dedented.line_map);
    }
}

fn visit_jsx_inline_sources(
    content: &str,
    lines: &[LineInfo],
    markers: &[char],
    separate_blocks: bool,
    mut visit: impl FnMut(&str, &[(usize, usize)]),
) {
    let mut i = 0;
    while i < lines.len() {
        if !lines[i].in_jsx_block || lines[i].in_code_block {
            i += 1;
            continue;
        }

        // Collect the contiguous in_jsx_block run.
        let run_start = i;
        while i < lines.len() && lines[i].in_jsx_block {
            i += 1;
        }
        let run_end = i;

        // Skip runs without relevant inline syntax.
        let has_syntax = lines[run_start..run_end]
            .iter()
            .any(|li| li.content(content).contains(markers));
        if !has_syntax {
            continue;
        }

        // Build an extracted string from non-tag content lines with an offset line map.
        // Tag lines (those whose trimmed content starts with `<`) are excluded because
        // including them would cause pulldown-cmark to start an HTML block again.
        // Each entry: (byte offset in extracted string, byte offset in original document)
        let mut extracted = String::new();
        let mut line_map: Vec<(usize, usize)> = Vec::new();

        for li in &lines[run_start..run_end] {
            if li.in_code_block {
                if separate_blocks {
                    extracted.push('\n');
                }
                continue;
            }
            let line_content = li.content(content);
            let trimmed = line_content.trim_start();

            // Skip opening/closing JSX component tag lines — they would trigger HTML
            // block parsing. Only JSX components have uppercase-initial names, so we
            // match `<Component...>` and `</Component>` but leave lowercase HTML like
            // `<br>` in the extracted string where it belongs.
            {
                let after_bracket = trimmed.strip_prefix('<').unwrap_or("");
                let tag_start = after_bracket.strip_prefix('/').unwrap_or(after_bracket);
                if tag_start.as_bytes().first().is_some_and(u8::is_ascii_uppercase) {
                    if separate_blocks {
                        extracted.push('\n');
                    }
                    continue;
                }
            }

            // If the content is indented 4+ spaces, strip down to 3 to stay below
            // pulldown-cmark's indented-code-block threshold (≥ 4 spaces).
            let bytes_to_strip = if li.indent >= 4 { li.indent - 3 } else { 0 };
            let stripped = &line_content[bytes_to_strip..];
            let original_start = li.byte_offset + bytes_to_strip;

            line_map.push((extracted.len(), original_start));
            extracted.push_str(stripped);
            extracted.push('\n');
        }

        if !extracted.contains(markers) {
            continue;
        }

        visit(&extracted, &line_map);
    }
}

#[derive(Default)]
pub(super) struct ContainerInlines {
    pub code_spans: Vec<(usize, usize)>,
    pub link_targets: Vec<(usize, usize)>,
}

pub(super) fn container_inlines(
    flavor: MarkdownFlavor,
    content: &str,
    lines: &[LineInfo],
    fenced_bodies: &[ContainerText],
    existing_ranges: &[(usize, usize)],
) -> ContainerInlines {
    let mut extra = ContainerInlines::default();
    let mut remaining = existing_ranges;
    let mkdocs = flavor == MarkdownFlavor::MkDocs;
    let markers: &[char] = if mkdocs { &['`', '['] } else { &['`'] };
    let mut visit = |source: &str, line_map: &[(usize, usize)]| {
        if !source.contains('`') && !source.contains("](") {
            return;
        }
        let mut add_code = |range: &std::ops::Range<usize>| {
            let start = dedented_to_original(range.start, line_map);
            let end = dedented_to_original(range.end, line_map);
            // Both the primary spans and the mapped container spans arrive in
            // source order. Keep a primary span until it ends, since it can
            // overlap several spans in the dedented reading.
            while remaining.first().is_some_and(|&(_, stop)| stop <= start) {
                remaining = &remaining[1..];
            }
            if remaining.first().is_none_or(|&(begin, _)| begin >= end) {
                extra.code_spans.push((start, end));
            }
        };
        // A pipe between cells ends an apparent link. The table parser
        // drops excess cells, so retain code in those cells independently.
        let table = mkdocs && source.contains('|') && source.contains("](");
        if table && source.contains('`') {
            for (event, range) in document_events(source, Options::empty()) {
                if matches!(event, Event::Code(_)) {
                    add_code(&range);
                }
            }
        }
        // The body of a directive is read as the document is.
        let options = if !fenced_bodies.is_empty() {
            rumdl_parser_options_for(source)
        } else if table {
            Options::ENABLE_TABLES
        } else {
            Options::empty()
        };
        let mut child_end = 0;
        for (event, range) in document_events(source, options) {
            if !table && matches!(event, Event::Code(_)) {
                add_code(&range);
            } else if mkdocs
                && matches!(event, Event::End(TagEnd::Link | TagEnd::Image))
                && let Some(suffix) = source.get(child_end..range.end)
                && let Some((_, target)) = suffix.split_once("](")
                && target.contains(['[', '('])
            {
                // Only the destination and title are literal. A nested image
                // in the label remains editable and its target ends first.
                extra.link_targets.push((
                    dedented_to_original(range.end - target.len(), line_map),
                    dedented_to_original(range.end, line_map),
                ));
            }
            // End events span the whole construct. The preceding event ends
            // at the last child, or opens the label when it is empty.
            child_end = match event {
                Event::Start(Tag::Link { .. }) => range.start + 1,
                Event::Start(Tag::Image { .. }) => range.start + 2,
                _ => range.end,
            };
        }
    };
    if fenced_bodies.is_empty() {
        visit_container_inline_sources(flavor, content, lines, markers, false, visit);
    } else {
        for body in fenced_bodies {
            visit(&body.text, &body.line_map);
        }
    }
    extra
}

pub(super) fn sentence_emphasis(
    flavor: MarkdownFlavor,
    content: &str,
    lines: &[LineInfo],
    spans: &[SourceEmphasisSpan],
    definitions: &[ReferenceDef],
    footnotes: &[String],
) -> crate::utils::sentence_utils::SentenceEmphasis {
    use crate::utils::sentence_utils::SentenceEmphasis;
    // A document parse can pair a title delimiter with a body delimiter, or
    // pair one inside a body with text outside it. Only the body projection
    // owns spans that intersect such a region.
    let projected: Vec<_> = match flavor {
        MarkdownFlavor::MkDocs | MarkdownFlavor::MDX => {
            let in_container = |line: &LineInfo| {
                if flavor == MarkdownFlavor::MkDocs {
                    line.in_mkdocs_container()
                } else {
                    line.in_jsx_block
                }
            };
            lines
                .chunk_by(|a, b| in_container(a) == in_container(b))
                .filter(|run| in_container(&run[0]))
                .map(|run| {
                    let last = &run[run.len() - 1];
                    run[0].byte_offset..last.byte_offset + last.byte_len
                })
                .collect()
        }
        _ => Vec::new(),
    };
    let in_document = |start, end| {
        let next = projected.partition_point(|r| r.end <= start);
        projected.get(next).is_none_or(|r| r.start >= end)
    };
    let mut index = SentenceEmphasis::default();
    if content.contains('~') {
        // The document emphasis cache excludes strikethrough and subscript.
        index.add_source(content, |i| i, in_document);
    } else {
        for span in spans {
            if in_document(span.byte_offset, span.byte_end) {
                index.add_span(span.byte_offset, span.byte_end, if span.is_strong { 2 } else { 1 });
            }
        }
    }
    // If the full MDX parse failed, an independent JSX body may still be
    // valid. Its native tree preserves inline children across soft breaks
    // and distinguishes consecutive components from a single paragraph.
    let mut native_bodies = Vec::new();
    if flavor == MarkdownFlavor::MDX {
        let document_labels = std::cell::OnceCell::new();
        for range in &projected {
            let fragment = &content[range.clone()];
            if !fragment.contains("  ") || !fragment.contains(['*', '_', '~']) {
                continue;
            }
            // A reference label belongs to the whole document. Keep its
            // definition available when parsing just this body so a delimiter
            // inside a resolved link cannot close surrounding emphasis.
            let labels = if fragment.contains('[') && !(definitions.is_empty() && footnotes.is_empty()) {
                let (references, footnotes) = document_labels.get_or_init(|| {
                    (
                        crate::mdx_parser::sorted_labels(definitions.iter().map(|def| def.id.as_str())),
                        crate::mdx_parser::sorted_labels(footnotes.iter().map(String::as_str)),
                    )
                });
                crate::mdx_parser::DocumentLabels { references, footnotes }
            } else {
                crate::mdx_parser::DocumentLabels::default()
            };
            if let Some(mdx) = super::mdx::MdxContext::parse_with_definitions(fragment, 0, labels) {
                for &(start, end, width) in &mdx.sentence_delimiters {
                    index.add_span(range.start + start, range.start + end, width);
                }
                native_bodies.push(range.clone());
            }
        }
    }
    visit_container_inline_sources(flavor, content, lines, &['*', '_', '~'], true, |source, line_map| {
        let Some(&(_, start)) = line_map.first() else {
            return;
        };
        let next = native_bodies.partition_point(|r| r.end <= start);
        if native_bodies.get(next).is_some_and(|r| r.contains(&start)) {
            return;
        }
        index.add_source(source, |i| dedented_to_original(i, line_map), |_, _| true);
    });
    index
}

/// Convert a byte offset in the dedented string back to the original document offset.
///
/// `line_map` entries are `(offset in the dedented string, offset in the document)`.
fn dedented_to_original(dedented_offset: usize, line_map: &[(usize, usize)]) -> usize {
    // Find the rightmost entry whose dedented_line_start <= dedented_offset
    let idx = line_map
        .partition_point(|&(ds, _)| ds <= dedented_offset)
        .saturating_sub(1);
    let (dedented_line_start, original_line_start) = line_map[idx];
    original_line_start + (dedented_offset - dedented_line_start)
}

pub(super) fn build_code_spans_from_ranges(
    content: &str,
    lines: &[LineInfo],
    ranges: &[(usize, usize)],
) -> Vec<SourceCodeSpan> {
    let mut code_spans = Vec::new();
    if ranges.is_empty() {
        return code_spans;
    }

    let mut positions = SourcePositions::new(content, lines);
    for &(start_pos, end_pos) in ranges {
        // The range includes the backticks, extract the actual content
        let full_span = &content[start_pos..end_pos];
        let backtick_count = full_span.chars().take_while(|&c| c == '`').count();

        // Extract content between backticks, preserving spaces
        let content_start = start_pos + backtick_count;
        let content_end = end_pos - backtick_count;
        let span_content = if content_start < content_end {
            content_start..content_end
        } else {
            content_start..content_start
        };

        // Use binary search to find line number - O(log n) instead of O(n)
        // Find the rightmost line whose byte_offset <= start_pos
        let line_idx = lines
            .partition_point(|line| line.byte_offset <= start_pos)
            .saturating_sub(1);
        let line_num = line_idx + 1;

        // Find end column using binary search
        let end_line_idx = lines
            .partition_point(|line| line.byte_offset <= end_pos)
            .saturating_sub(1);

        let col_start = positions.column_on_line(line_idx, start_pos);
        let col_end = positions.column_on_line(end_line_idx, end_pos);

        code_spans.push(SourceCodeSpan {
            line: line_num,
            end_line: end_line_idx + 1,
            start_col: col_start,
            end_col: col_end,
            byte_offset: start_pos,
            byte_end: end_pos,
            backtick_count,
            content: span_content,
        });
    }

    // Sort by position to ensure consistent ordering
    code_spans.sort_by_key(|span| span.byte_offset);

    code_spans
}

/// Parse all math spans (inline $...$ and display $$...$$) using pulldown-cmark
///
/// `content` is `source` with the code a parser must not read masked, at the same
/// byte offsets. Columns count the characters of `source`.
pub(super) fn parse_math_spans(source: &str, content: &str, lines: &[LineInfo]) -> Vec<MathSpan> {
    let mut math_spans = Vec::new();

    // Quick check - if no $ signs, no math spans
    if !content.contains('$') {
        return math_spans;
    }

    // Use pulldown-cmark with ENABLE_MATH option
    let mut options = Options::empty();
    options.insert(Options::ENABLE_MATH);
    let parser = document_events(content, options);

    let mut positions = SourcePositions::new(source, lines);
    for (event, range) in parser {
        let (is_display, math_content) = match &event {
            Event::InlineMath(text) => (false, text.as_ref()),
            Event::DisplayMath(text) => (true, text.as_ref()),
            _ => continue,
        };

        let start_pos = range.start;
        let end_pos = range.end;

        // Use binary search to find line number - O(log n) instead of O(n)
        let line_idx = lines
            .partition_point(|line| line.byte_offset <= start_pos)
            .saturating_sub(1);
        let line_num = line_idx + 1;

        // Find end column using binary search
        let end_line_idx = lines
            .partition_point(|line| line.byte_offset <= end_pos)
            .saturating_sub(1);

        let col_start = positions.column_on_line(line_idx, start_pos);
        let col_end = positions.column_on_line(end_line_idx, end_pos);

        math_spans.push(MathSpan {
            line: line_num,
            end_line: end_line_idx + 1,
            start_col: col_start,
            end_col: col_end,
            byte_offset: start_pos,
            byte_end: end_pos,
            is_display,
            content: math_content.to_string(),
        });
    }

    // Sort by position to ensure consistent ordering
    math_spans.sort_by_key(|span| span.byte_offset);

    math_spans
}

/// Parse HTML tags in the content.
///
/// Returns `(html_tags, jsx_component_tags)`. JSX component tags (uppercase-named,
/// only under JSX-supporting flavors) are split out rather than dropped, so that
/// HTML-specific rules keep ignoring them while rules that must look inside a
/// component's opening tag (e.g. MD034 attribute URLs) can still consult them.
///
/// `content` is `source` with the code a parser must not read masked, at the same
/// byte offsets. Columns count the characters of `source`.
pub(super) fn parse_html_tags(
    source: &str,
    content: &str,
    lines: &[LineInfo],
    code_blocks: &[(usize, usize)],
    flavor: MarkdownFlavor,
) -> (Vec<HtmlTag>, Vec<HtmlTag>) {
    static HTML_TAG_REGEX: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"(?i)<(/?)([a-zA-Z][a-zA-Z0-9-]*)(?:\s+[^>]*?)?\s*(/?)>").unwrap());
    static QUOTED_HTML_TAG_REGEX: LazyLock<regex::Regex> = LazyLock::new(|| {
        use crate::utils::header_id_utils::{HTML_TAG_ATTRIBUTES_PATTERN, HTML_TAG_NAME_PATTERN};
        regex::Regex::new(&format!(
            r"^<(/?)({HTML_TAG_NAME_PATTERN}){HTML_TAG_ATTRIBUTES_PATTERN}\s*(/?)>"
        ))
        .unwrap()
    });

    let bytes = content.as_bytes();
    let content_len = bytes.len();
    let mut html_tags = Vec::new();
    let mut jsx_component_tags = Vec::new();
    let mut search_pos = 0;
    let mut next_gt = None;
    let mut positions = SourcePositions::new(source, lines);

    // Find each '<' and run the regex from that position instead of scanning full content
    while search_pos < content_len {
        let Some(lt_offset) = bytes[search_pos..].iter().position(|&b| b == b'<') else {
            break;
        };
        let lt_pos = search_pos + lt_offset;
        search_pos = lt_pos + 1;

        // Backslashes escape a less-than sign in CommonMark. Python-Markdown
        // does not include that character among its escapable punctuation.
        if flavor != MarkdownFlavor::MkDocs
            && bytes[..lt_pos].iter().rev().take_while(|&&byte| byte == b'\\').count() % 2 == 1
        {
            continue;
        }

        // Quick check: next char after '<' must be '/' or ASCII alpha for a valid tag
        if lt_pos + 1 >= content_len {
            break;
        }
        let next = bytes[lt_pos + 1];
        if next != b'/' && !next.is_ascii_alphabetic() {
            continue;
        }

        // Skip if in code block
        if CodeBlockUtils::is_in_code_block_or_span(code_blocks, lt_pos) {
            continue;
        }

        // Cache the legacy first-'>' window across rejected '<' candidates.
        // With no remaining '>', no remaining tag can match either grammar.
        if next_gt.is_none_or(|position| position < lt_pos) {
            next_gt = bytes[lt_pos..]
                .iter()
                .position(|&byte| byte == b'>')
                .map(|offset| lt_pos + offset);
        }
        let Some(window_end) = next_gt.map(|position| position + 1) else {
            break;
        };

        // Valid quoted attributes can contain '>' and span several lines.
        // Keep the old fragment recognition for template/JSX syntax and
        // malformed tags that the CommonMark attribute grammar cannot parse.
        let captures = QUOTED_HTML_TAG_REGEX
            .captures(&content[lt_pos..])
            .or_else(|| HTML_TAG_REGEX.captures(&content[lt_pos..window_end]));
        if let Some(cap) = captures {
            let full_match = cap.get(0).unwrap();
            // Only accept matches starting at position 0 (the '<' we found)
            if full_match.start() != 0 {
                continue;
            }

            let match_start = lt_pos;
            let match_end = lt_pos + full_match.end();

            let is_closing = !cap.get(1).unwrap().as_str().is_empty();
            let tag_name_original = cap.get(2).unwrap().as_str();
            let tag_name = tag_name_original.to_lowercase();
            let is_self_closing = !cap.get(3).unwrap().as_str().is_empty();

            // Find which line this tag is on using binary search
            let line_idx = lines.partition_point(|info| info.byte_offset <= match_start);
            let line_idx = line_idx.saturating_sub(1);
            let line_num = line_idx + 1;
            let col_start = positions.column_on_line(line_idx, match_start);
            // Multiline tag end columns are clamped to the starting line.
            let col_end = positions.column_on_line(line_idx, match_end);

            let tag = HtmlTag {
                line: line_num,
                start_col: col_start,
                end_col: col_end,
                byte_offset: match_start,
                byte_end: match_end,
                tag_name,
                is_closing,
                is_self_closing,
            };

            // Split JSX component tags (uppercase-named, JSX flavors only) from real
            // HTML tags. Both are recorded in document order, so each list stays sorted
            // by byte offset for binary search.
            if flavor.supports_jsx() && tag_name_original.chars().next().is_some_and(char::is_uppercase) {
                jsx_component_tags.push(tag);
            } else {
                html_tags.push(tag);
            }

            // Advance past the match to avoid overlapping
            search_pos = match_end;
        }
    }

    (html_tags, jsx_component_tags)
}

/// Parse bare URLs and emails in the content
pub(super) fn parse_bare_urls(content: &str, lines: &[LineInfo], code_blocks: &[(usize, usize)]) -> Vec<BareUrl> {
    let mut bare_urls = Vec::with_capacity(content.matches("http").count() + content.matches('@').count());

    // Check for bare URLs (not in angle brackets or markdown links)
    for cap in URL_SIMPLE_REGEX.captures_iter(content) {
        let full_match = cap.get(0).unwrap();
        let match_start = full_match.start();
        let match_end = full_match.end();

        // Skip if in code block
        if CodeBlockUtils::is_in_code_block_or_span(code_blocks, match_start) {
            continue;
        }

        // Skip if already in angle brackets or markdown links
        // All delimiter characters checked here are ASCII, so byte indexing is safe
        let preceding_byte = if match_start > 0 {
            Some(content.as_bytes()[match_start - 1])
        } else {
            None
        };
        let following_byte = content.as_bytes().get(match_end).copied();

        if preceding_byte == Some(b'<') || preceding_byte == Some(b'(') || preceding_byte == Some(b'[') {
            continue;
        }
        if following_byte == Some(b'>') || following_byte == Some(b')') || following_byte == Some(b']') {
            continue;
        }

        let url = full_match.as_str();

        // Find which line this URL is on using binary search
        let line_idx = lines
            .partition_point(|info| info.byte_offset <= match_start)
            .saturating_sub(1);
        let line_num = line_idx + 1;
        let col_start = match_start - lines[line_idx].byte_offset;
        let col_end = match_end - lines[line_idx].byte_offset;

        bare_urls.push(BareUrl {
            line: line_num,
            start_col: col_start,
            end_col: col_end,
            byte_offset: match_start,
            byte_end: match_end,
            url: url.to_string(),
        });
    }

    // Check for bare email addresses
    for cap in BARE_EMAIL_PATTERN.captures_iter(content) {
        let full_match = cap.get(0).unwrap();
        let match_start = full_match.start();
        let match_end = full_match.end();

        // Skip if in code block
        if CodeBlockUtils::is_in_code_block_or_span(code_blocks, match_start) {
            continue;
        }

        // Skip if already in angle brackets or markdown links
        // All delimiter characters checked here are ASCII, so byte indexing is safe
        let preceding_byte = if match_start > 0 {
            Some(content.as_bytes()[match_start - 1])
        } else {
            None
        };
        let following_byte = content.as_bytes().get(match_end).copied();

        if preceding_byte == Some(b'<') || preceding_byte == Some(b'(') || preceding_byte == Some(b'[') {
            continue;
        }
        if following_byte == Some(b'>') || following_byte == Some(b')') || following_byte == Some(b']') {
            continue;
        }

        let email = full_match.as_str();

        // Find which line this email is on using binary search
        let line_idx = lines
            .partition_point(|info| info.byte_offset <= match_start)
            .saturating_sub(1);
        let line_num = line_idx + 1;
        let col_start = match_start - lines[line_idx].byte_offset;
        let col_end = match_end - lines[line_idx].byte_offset;

        bare_urls.push(BareUrl {
            line: line_num,
            start_col: col_start,
            end_col: col_end,
            byte_offset: match_start,
            byte_end: match_end,
            url: email.to_string(),
        });
    }

    // URLs and emails are collected in two separate passes; sort so consumers
    // can binary-search by byte offset.
    bare_urls.sort_by_key(|u| u.byte_offset);

    bare_urls
}

/// Detect lazy continuation lines within list items using pulldown-cmark's SoftBreak events.
///
/// Lazy continuation occurs when text continues a list item paragraph but with less
/// indentation than expected. pulldown-cmark identifies this via SoftBreak followed by Text
/// within a list Item, where the Text starts at a column less than the item's content column.
pub(super) fn detect_lazy_continuation_lines(
    content: &str,
    lines: &[LineInfo],
    line_offsets: &[usize],
) -> Vec<LazyContLine> {
    use crate::utils::blockquote::effective_indent_in_blockquote;

    let mut lazy_lines = Vec::new();
    let parser = document_events(content, rumdl_parser_options_for(content));

    // Stack of (expected_indent_within_context, blockquote_level) for nested items
    let mut item_stack: Vec<(usize, usize)> = vec![];
    let mut after_soft_break = false;

    for (event, range) in parser {
        match event {
            Event::Start(Tag::Item) => {
                let line_num = byte_to_line(line_offsets, range.start);
                let line_info = lines.get(line_num.saturating_sub(1));
                let line_content = line_info.map_or("", |li| li.content(content));

                // Determine blockquote level from the line content
                let bq_level = line_content
                    .chars()
                    .take_while(|c| *c == '>' || c.is_whitespace())
                    .filter(|&c| c == '>')
                    .count();

                // Calculate expected indent relative to blockquote context
                let expected_indent = if bq_level > 0 {
                    // For blockquote lists, expected indent is the marker width
                    line_info
                        .and_then(|li| li.list_item.as_ref())
                        .map_or(2, |item| item.content_column.saturating_sub(item.marker_column))
                } else {
                    // For regular lists, use content_column directly
                    line_info
                        .and_then(|li| li.list_item.as_ref())
                        .map_or(0, |item| item.content_column)
                };

                item_stack.push((expected_indent, bq_level));
                after_soft_break = false;
            }
            Event::End(TagEnd::Item) => {
                item_stack.pop();
                after_soft_break = false;
            }
            Event::SoftBreak if !item_stack.is_empty() => {
                after_soft_break = true;
            }
            // Detect content starting after a soft break - text, code, or inline formatting
            Event::Text(_)
            | Event::Code(_)
            | Event::Start(Tag::Emphasis)
            | Event::Start(Tag::Strong)
            | Event::Start(Tag::Strikethrough)
            | Event::Start(Tag::Subscript)
            | Event::Start(Tag::Superscript)
            | Event::Start(Tag::Link { .. })
            | Event::Start(Tag::Image { .. })
                if after_soft_break =>
            {
                if let Some(&(expected_indent, expected_bq_level)) = item_stack.last() {
                    let line_num = byte_to_line(line_offsets, range.start);
                    let line_info = lines.get(line_num.saturating_sub(1));
                    let line_content = line_info.map_or("", |li| li.content(content));
                    let fallback_indent = line_info.map_or(0, |li| li.indent);

                    let actual_indent =
                        effective_indent_in_blockquote(line_content, expected_bq_level, fallback_indent);

                    if actual_indent < expected_indent {
                        lazy_lines.push(LazyContLine {
                            line_num,
                            expected_indent,
                            current_indent: actual_indent,
                            blockquote_level: expected_bq_level,
                        });
                    }
                }
                after_soft_break = false;
            }
            _ => {
                after_soft_break = false;
            }
        }
    }

    lazy_lines
}

/// Convert a byte offset to a 1-indexed line number
fn byte_to_line(line_offsets: &[usize], byte_offset: usize) -> usize {
    match line_offsets.binary_search(&byte_offset) {
        Ok(idx) => idx + 1,
        Err(idx) => idx.max(1),
    }
}

#[test]
fn container_code_spans_respect_half_open_primary_ranges() {
    use crate::lint_context::LintContext;

    for (flavor, source) in [
        (
            MarkdownFlavor::MkDocs,
            "!!! note\n\n    `α` `b`\n\ntext\n\n!!! tip\n\n    `c` `d`\n",
        ),
        (
            MarkdownFlavor::MDX,
            "<Box>\n`α` `b`\n</Box>\n\ntext\n\n<Box>\n`c` `d`\n</Box>\n",
        ),
    ] {
        let ctx = LintContext::new(source, flavor, None);
        let [a, b, c, d] = ["`α`", "`b`", "`c`", "`d`"].map(|text| {
            let start = source.find(text).unwrap();
            (start, start + text.len())
        });
        for existing in [
            vec![],
            vec![(a.1, b.0), (c.1, d.0)],
            vec![a, c],
            vec![(a.1 - 1, c.0 + 1)],
            vec![(b.0 + 1, b.1 - 1), d],
        ] {
            let expected: Vec<_> = [a, b, c, d]
                .into_iter()
                .filter(|&(start, end)| !existing.iter().any(|&(s, e)| s < end && e > start))
                .collect();
            assert_eq!(
                container_inlines(flavor, source, &ctx.lines, &[], &existing).code_spans,
                expected,
                "{flavor:?} with {existing:?}"
            );
        }
    }
}

/// The text of a container is read as if its lines started at the column where the text
/// does, so that what is further in is code only if it is four columns further in.
#[test]
fn the_text_of_a_container_is_read_without_its_indentation() {
    use crate::lint_context::LintContext;

    for (content, expected) in [
        ("!!! note\n\n    a\n\n        code *x*\n", "\na\n\n    code *x*\n"),
        ("!!! note\n\n        code *x*\n\n    a\n", "\n    code *x*\n\na\n"),
        (
            "!!! note\n\n    a\n\n       b\n\n        code *x*\n",
            "\na\n\n   b\n\n    code *x*\n",
        ),
        // Behind a nested body, the text belongs to the item that holds the body.
        (
            "!!! note\n\n    - a\n\n        !!! tip\n\n            b\n\n        c\n    d\n\n        e\n\n            code *x*\n\n    f\n\n        code *y*\n",
            "c\nd\n\ne\n\n    code *x*\n\nf\n\n    code *y*\n",
        ),
    ] {
        let ctx = LintContext::new(content, MarkdownFlavor::MkDocs, None);
        let mut sources = Vec::new();
        visit_container_inline_sources(
            MarkdownFlavor::MkDocs,
            content,
            &ctx.lines,
            &['*'],
            true,
            |source, _| {
                sources.push(source.to_string());
            },
        );
        assert_eq!(sources, [expected], "{content:?}");
    }
}

#[cfg(test)]
#[test]
fn a_container_text_keeps_the_place_of_each_line_without_its_indentation() {
    let mut text = ContainerText::default();
    let placed = [("    a", 10, 4), ("", 20, 0), ("  bc", 30, 2), ("   d", 40, 3)]
        .map(|(line, offset, columns)| text.push(line, offset, columns, columns));
    text.dedent(&placed, &[4, 0, 1, 0]);
    assert_eq!(text.text, "a    \n\n bc \n   d\n");
    // What stands at each place of the text stands at this place of the document.
    let places: Vec<_> = text
        .text
        .bytes()
        .enumerate()
        .filter(|(_, byte)| byte.is_ascii_alphabetic())
        .map(|(at, _)| dedented_to_original(at, &text.line_map))
        .collect();
    assert_eq!(places, [14, 32, 33, 43]);
    // So does what is left of an indentation.
    assert_eq!(dedented_to_original(placed[2].start, &text.line_map), 31);
}

#[cfg(test)]
mod column_tests {
    use super::*;
    use crate::lint_context::LintContext;
    use crate::utils::range_utils::byte_to_char_count;

    /// The former conversion, independent of the checkpoint index.
    fn legacy_position(content: &str, lines: &[LineInfo], byte: usize) -> (usize, usize) {
        let idx = lines.partition_point(|line| line.byte_offset <= byte).saturating_sub(1);
        let line = &lines[idx];
        (
            idx + 1,
            byte_to_char_count(line.content(content), byte - line.byte_offset) - 1,
        )
    }

    #[test]
    fn code_columns_preserve_unicode_multiline_and_unordered_ranges() {
        for newline in ["\n", "\r\n"] {
            let prefix = "é日本🙂\t".repeat(80);
            let content = format!("{prefix}`one` {prefix}``two ` ticks``\n{prefix}`multi\n{prefix}line`\n")
                .replace('\n', newline);
            for flavor in crate::format_proof::ALL_FLAVORS {
                let ctx = LintContext::new(&content, flavor, None);
                // Query the final span first, then revisit earlier lines.
                let ranges: Vec<_> = ctx.inline_code_ranges().iter().copied().rev().collect();
                let spans = build_code_spans_from_ranges(&content, &ctx.lines, &ranges);
                assert_eq!(spans.len(), 3, "{flavor:?}");
                assert!(spans.windows(2).all(|pair| pair[0].byte_offset < pair[1].byte_offset));
                for span in &spans {
                    assert_eq!(
                        (span.line, span.start_col),
                        legacy_position(&content, &ctx.lines, span.byte_offset)
                    );
                    assert_eq!(
                        (span.end_line, span.end_col),
                        legacy_position(&content, &ctx.lines, span.byte_end)
                    );
                }
                assert_eq!(spans[0].content(&content), "one");
                assert_eq!(spans[1].backtick_count, 2);
                assert_eq!(spans[1].content(&content), "two ` ticks");
                assert_eq!(spans[2].content(&content), format!("multi{newline}{prefix}line"));
                assert!(spans[2].end_line > spans[2].line);
            }
        }
    }

    #[test]
    fn math_columns_preserve_unicode_and_multiline_spans() {
        for newline in ["\n", "\r\n"] {
            let prefix = "é日本🙂\t".repeat(80);
            let content = format!("{prefix}$x + y$ {prefix}$z$\n\n$$\n{prefix}x + y\n$$\n").replace('\n', newline);
            let ctx = LintContext::new(&content, MarkdownFlavor::Standard, None);
            let spans = parse_math_spans(&content, &content, &ctx.lines);
            assert_eq!(spans.len(), 3);
            assert_eq!(spans[0].content, "x + y");
            assert!(!spans[0].is_display);
            assert!(spans[2].is_display);
            assert!(spans[2].end_line > spans[2].line);
            for span in spans {
                assert_eq!(
                    (span.line, span.start_col),
                    legacy_position(&content, &ctx.lines, span.byte_offset)
                );
                assert_eq!(
                    (span.end_line, span.end_col),
                    legacy_position(&content, &ctx.lines, span.byte_end)
                );
            }
        }
    }

    #[test]
    fn html_columns_preserve_start_line_clamping_and_jsx_split() {
        for newline in ["\n", "\r\n"] {
            let prefix = "é日本🙂\t".repeat(80);
            let content = format!("{prefix}<span title=\"long >\n{prefix}value\">x</span> <Card value=\"日本\"/>\n")
                .replace('\n', newline);
            for flavor in crate::format_proof::ALL_FLAVORS {
                let ctx = LintContext::new(&content, flavor, None);
                let (tags, jsx) = parse_html_tags(&content, &content, &ctx.lines, &[], flavor);
                assert_eq!(tags.len() + jsx.len(), 3, "{flavor:?}");
                assert_eq!(jsx.len(), usize::from(flavor.supports_jsx()));
                assert_eq!(tags[0].tag_name, "span");
                assert!(!tags[0].is_closing);
                assert!(tags[1].is_closing);
                // The quoted '>' and newline belong to the opening tag.
                assert!(content[tags[0].byte_offset..tags[0].byte_end].contains('\n'));
                assert_eq!(tags[0].end_col, ctx.lines[0].content(&content).chars().count());
                for tag in tags.iter().chain(&jsx) {
                    assert_eq!(
                        (tag.line, tag.start_col),
                        legacy_position(&content, &ctx.lines, tag.byte_offset)
                    );
                    let line = &ctx.lines[tag.line - 1];
                    assert_eq!(
                        tag.end_col,
                        byte_to_char_count(line.content(&content), tag.byte_end - line.byte_offset) - 1
                    );
                }
            }
        }
    }
}
