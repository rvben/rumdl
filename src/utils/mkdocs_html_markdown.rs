//! HTML with a `markdown` attribute detection
//!
//! Both Python-Markdown's `md_in_html` extension (MkDocs) and kramdown (Jekyll)
//! let an element opt its content into Markdown parsing with a `markdown`
//! attribute:
//! - `<div class="grid cards" markdown>` - Material grid cards
//! - `<div markdown="1">`, `<details markdown="block">`, `<div markdown="span">`
//! - `<p markdown="1">` and `<h5 markdown="1">` - common in Jekyll docs
//!
//! `<div markdown="0">` is kramdown's opposite and declares the content to be
//! raw HTML, so it does not open a block here.

/// Elements a `markdown` attribute can open a Markdown block on.
///
/// Derived from Python-Markdown's `markdown.util.BLOCK_LEVEL_ELEMENTS`, minus
/// the two groups `md_in_html` excludes from `span_and_blocks_tags`:
///
/// - its raw tags (`canvas`, `math`, `option`, `pre`, `script`, `style`,
///   `textarea`), whose content is never parsed - and four of which CommonMark
///   itself treats as raw-text HTML blocks under every flavor;
/// - its empty tag `hr`, which holds no content, so a tracked block opened on it
///   would never find a closing tag and would swallow the rest of the document.
///
/// kramdown accepts the attribute on any element at all, so this is the narrower
/// of the two rules.
const MARKDOWN_ATTRIBUTE_ELEMENTS: &[&str] = &[
    "address",
    "article",
    "aside",
    "blockquote",
    "body",
    "colgroup",
    "dd",
    "details",
    "div",
    "dl",
    "dt",
    "fieldset",
    "figcaption",
    "figure",
    "footer",
    "form",
    "group",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "header",
    "hgroup",
    "iframe",
    "legend",
    "li",
    "main",
    "map",
    "menu",
    "nav",
    "noscript",
    "object",
    "ol",
    "output",
    "p",
    "progress",
    "section",
    "summary",
    "table",
    "tbody",
    "td",
    "tfoot",
    "th",
    "thead",
    "tr",
    "ul",
    "video",
];

/// Block elements that `md_in_html` lets take the attribute as well. They count
/// where raw HTML is told from Markdown, but do not open a tracked block.
const UNTRACKED_ATTRIBUTE_ELEMENTS: &[&str] = &["center", "html"];

/// How an element with a `markdown` attribute reads its content.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarkdownContent {
    /// `markdown="1"`, `"block"` or a bare attribute: the content is Markdown blocks.
    Block,
    /// `markdown="span"`: the content is inline Markdown only, so it holds no
    /// table, list or heading.
    Span,
}

/// kramdown's `HTML_SPAN_ELEMENTS`: every other element that opens a line opens
/// block HTML.
const KRAMDOWN_SPAN_ELEMENTS: &[&str] = &[
    "a", "abbr", "acronym", "b", "big", "bdo", "br", "button", "cite", "code", "del", "dfn", "em", "i", "img", "input",
    "ins", "kbd", "label", "mark", "option", "q", "rb", "rbc", "rp", "rt", "rtc", "ruby", "samp", "select", "small",
    "span", "strong", "sub", "sup", "time", "tt", "u", "var",
];

/// The renderer whose reading of block HTML `raw_block_lines` follows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HtmlBlockReader {
    /// Python-Markdown: a block-level element opens block HTML.
    PythonMarkdown,
    /// kramdown: any element but a span-level one opens block HTML.
    Kramdown,
}

/// The lines as Python-Markdown's block parser reads them, with a placeholder
/// for each run of stashed lines. A list marker inside raw HTML cannot own an
/// indented block after the closing tag. A PyMdown block marker in front of a
/// closing tag is read without the tag.
pub(crate) fn stash_html<'a>(lines: &[&'a str], html: &BlockHtmlLines) -> Vec<&'a str> {
    let mut visible: Vec<_> = lines
        .iter()
        .enumerate()
        .map(|(i, &line)| match html.stashed[i] {
            false => line,
            true if html.element_openers.contains(&i) => super::python_markdown_lists::ELEMENT_PLACEHOLDER,
            true if i > 0 && html.stashed[i - 1] => "",
            true if html.raw[i] && line.starts_with(' ') => super::python_markdown_lists::INDENTED_HTML_PLACEHOLDER,
            true => super::python_markdown_lists::HTML_PLACEHOLDER,
        })
        .collect();
    for &(i, end) in &html.markers_before_tag {
        visible[i] = &lines[i][..end];
    }
    visible
}

/// What block HTML makes of each line.
pub(crate) struct BlockHtmlLines {
    /// Whether the line is raw HTML.
    pub raw: Vec<bool>,
    /// Whether the line is raw HTML or ends with the closing tag of an element that
    /// holds Markdown. Python-Markdown leaves a placeholder for either, so the line
    /// below is in another paragraph.
    pub stashed: Vec<bool>,
    /// Lines with the opening tag of an element the renderer adds to the tree: one whose
    /// `markdown` attribute it follows, or any directly inside such an element. Other raw
    /// HTML is text of a paragraph to the block parser.
    pub element_openers: std::collections::BTreeSet<usize>,
    /// Lines with a PyMdown block marker in front of a closing tag, each with the
    /// offset of the tag. They are not stashed.
    pub markers_before_tag: Vec<(usize, usize)>,
    /// The innermost element open where the line starts, numbered from one in the
    /// order of the opening tags, or zero outside any element.
    pub element: Vec<usize>,
}

/// Lines hidden from block extensions by Python-Markdown's HTML preprocessor,
/// or kept raw by kramdown's block HTML parser.
pub(crate) fn raw_block_lines(
    lines: &[&str],
    fenced: &std::collections::BTreeSet<usize>,
    reader: HtmlBlockReader,
) -> Vec<bool> {
    block_html_lines(lines, fenced, reader).raw
}

/// The raw HTML of a document and the elements around its lines.
/// CommonMark supplies genuine block starts, excluding tags written as code.
/// An element keeps its content mode across blank lines until its closing tag.
/// A raw parent also keeps its descendants raw.
pub(crate) fn block_html_lines(
    lines: &[&str],
    fenced: &std::collections::BTreeSet<usize>,
    reader: HtmlBlockReader,
) -> BlockHtmlLines {
    use super::header_id_utils::{HTML_TAG_ATTRIBUTES_PATTERN, HTML_TAG_NAME_PATTERN};
    use pulldown_cmark::{Event, Tag};
    use std::sync::LazyLock;

    // kramdown ends an element only at a bare end tag. Python's HTMLParser reads
    // any end tag whose name ends at a space, `/` or `>`, up to the next `>`.
    fn tag_pattern(end: &str) -> regex::Regex {
        let open = format!(r"<({HTML_TAG_NAME_PATTERN}){HTML_TAG_ATTRIBUTES_PATTERN}\s*/?>");
        regex::Regex::new(&format!(
            r"(?s:<!--.*?(?:-->|\z)|<!\[CDATA\[.*?\]\]>|<\?.*?\?>)|</({HTML_TAG_NAME_PATTERN}){end}|{open}"
        ))
        .unwrap()
    }
    static KRAMDOWN_TAG: LazyLock<regex::Regex> = LazyLock::new(|| tag_pattern(r"\s*>"));
    static PYTHON_MARKDOWN_TAG: LazyLock<regex::Regex> = LazyLock::new(|| tag_pattern(r"(?:[\t\n\x0C\r /][^>]*)?>"));
    let tag_regex: &regex::Regex = match reader {
        HtmlBlockReader::PythonMarkdown => &PYTHON_MARKDOWN_TAG,
        HtmlBlockReader::Kramdown => &KRAMDOWN_TAG,
    };

    static SCRIPT_END: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"(?i)</script\s*>").unwrap());
    static STYLE_END: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"(?i)</style\s*>").unwrap());

    let mut raw = vec![false; lines.len()];
    let mut element = vec![0; lines.len()];
    let source = lines.join("\n");
    let starts: Vec<_> = std::iter::once(0)
        .chain(source.match_indices('\n').map(|(at, _)| at + 1))
        .collect();
    let line_at = |offset| starts.partition_point(|&start| start <= offset) - 1;
    let blocks: Vec<_> = super::parser_options::document_events(&source, pulldown_cmark::Options::empty())
        .filter_map(|(event, range)| {
            matches!(event, Event::Start(Tag::HtmlBlock) | Event::InlineHtml(_)).then_some(range)
        })
        .collect();
    // A SuperFence inside a markdown-enabled HTML block is a code sample even
    // where CommonMark returns one HTML event for the wrapper and its contents.
    let mut visible = source.into_bytes();
    for &i in fenced {
        let end = starts.get(i + 1).copied().map_or(visible.len(), |next| next - 1);
        visible[starts[i]..end].fill(b' ');
    }
    let source = String::from_utf8(visible).unwrap();
    // Each open element with whether its content is raw and its number.
    let mut elements: Vec<(&str, bool, usize)> = Vec::new();
    // The lines that end with a closing tag, each with the offset of its first one.
    let mut closing = Vec::new();
    let mut element_openers = std::collections::BTreeSet::new();
    let mut first_closing: Option<(usize, usize)> = None;
    let mut opened = 0;
    // The first line after the last tag that opened or closed an element.
    let mut below_tag = 0;
    let mut raw_from = None;
    let mut tail_line = None;
    let mut cursor = 0;
    let mut blocks = blocks.into_iter().peekable();
    while cursor < source.len() {
        // Inside raw HTML the HTML preprocessor reads tags even on lines that
        // CommonMark calls indented code. Outside it, parser spans exclude code.
        let limit = if raw_from.is_some() {
            source.len()
        } else {
            while blocks.next_if(|range| range.end <= cursor).is_some() {}
            let Some(range) = blocks.peek() else { break };
            cursor = cursor.max(range.start);
            range.end
        };
        let Some(cap) = tag_regex.captures_at(&source[..limit], cursor) else {
            cursor = limit;
            continue;
        };
        let tag = cap.get(0).unwrap();
        let start = tag.start();
        let first = line_at(start);
        let end = tag.end();
        cursor = end;
        let last = line_at(end - 1);
        // HTML is extracted before lists are parsed. At most three physical
        // spaces precede a root tag, unless a block just closed on this line.
        let prefix = &source[starts[first]..start];
        let at_margin = tail_line == Some(first) || (prefix.len() <= 3 && prefix.bytes().all(|b| b == b' '));
        if tag.as_str().starts_with("<!--") || tag.as_str().starts_with("<![CDATA[") || tag.as_str().starts_with("<?") {
            // Comments, CDATA and processing instructions are stashed only
            // where a block could start; elsewhere they stay in the text and do
            // not end the list item that holds them. Inside a raw element the
            // element's own range already covers them.
            if at_margin {
                raw[first..=last].fill(true);
            }
            continue;
        }
        let around = elements.last().map_or(0, |&(.., number)| number);
        if let Some(name) = cap.get(1) {
            if let Some(open) = elements
                .iter()
                .rposition(|(tag, ..)| tag.eq_ignore_ascii_case(name.as_str()))
            {
                elements.truncate(open);
                if first_closing.is_none_or(|(line, _)| line != first) {
                    first_closing = Some((first, start - starts[first]));
                }
                let mut rest = source[end..].chars();
                if rest
                    .find(|&c| c == '\n' || !c.is_whitespace())
                    .is_none_or(|c| c == '\n')
                {
                    closing.extend(if first == last { first_closing } else { Some((last, 0)) });
                }
                if elements.is_empty() {
                    tail_line = Some(last);
                }
            }
        } else {
            let name = cap.get(2).unwrap().as_str();
            let lower = name.to_ascii_lowercase();
            let takes_attribute = MARKDOWN_ATTRIBUTE_ELEMENTS.contains(&lower.as_str())
                || UNTRACKED_ATTRIBUTE_ELEMENTS.contains(&lower.as_str());
            let opens_block = match reader {
                HtmlBlockReader::PythonMarkdown => {
                    takes_attribute
                        || matches!(
                            lower.as_str(),
                            "canvas" | "hr" | "math" | "option" | "pre" | "script" | "style" | "textarea"
                        )
                }
                HtmlBlockReader::Kramdown => !KRAMDOWN_SPAN_ELEMENTS.contains(&lower.as_str()),
            };
            if !opens_block || (!at_margin && raw_from.is_none()) {
                continue;
            }
            // A void or self-closed element holds no content, so it keeps only its
            // own lines raw.
            if super::html_elements::is_void_element(&lower) || tag.as_str().ends_with("/>") {
                raw[first..=last].fill(true);
                if elements.is_empty() {
                    tail_line = Some(last);
                }
                continue;
            }
            if raw_from.is_none() && !elements.is_empty() {
                element_openers.insert(first);
            }
            // HTMLParser treats script and style contents as character data.
            // A quoted tag or comment inside one cannot change the element stack.
            if let Some(closer) = match lower.as_str() {
                "script" => Some(&*SCRIPT_END),
                "style" => Some(&*STYLE_END),
                _ => None,
            } {
                let close = closer.find_at(&source, end);
                cursor = close.map_or(source.len(), |close| close.end());
                if elements.is_empty() && close.is_some() {
                    tail_line = Some(line_at(cursor - 1));
                }
                raw[first..=line_at(cursor - 1)].fill(true);
                continue;
            }
            let span_by_default = matches!(
                lower.as_str(),
                "address"
                    | "dd"
                    | "dt"
                    | "h1"
                    | "h2"
                    | "h3"
                    | "h4"
                    | "h5"
                    | "h6"
                    | "legend"
                    | "li"
                    | "p"
                    | "summary"
                    | "td"
                    | "th"
            );
            let attribute = takes_attribute
                .then(|| super::html_elements::extract_attribute_with_range(tag.as_str(), "markdown"))
                .flatten();
            let (allow, holds_markdown) = attribute.map_or((false, false), |(value, range)| {
                let bare = value.is_empty() && !matches!(tag.as_str().as_bytes().get(range.start), Some(b'\'' | b'"'));
                let by_name = bare || matches!(value.as_str(), "1" | "markdown");
                (
                    value == "block" || (!span_by_default && by_name),
                    by_name || matches!(value.as_str(), "block" | "span"),
                )
            });
            if holds_markdown && raw_from.is_none() {
                element_openers.insert(first);
            }
            opened += 1;
            elements.push((name, !allow || raw_from.is_some(), opened));
            raw[first..=last].fill(true);
        }
        element[below_tag..=last].fill(around);
        below_tag = last + 1;
        if elements.last().is_some_and(|(_, hidden, _)| *hidden) {
            raw_from.get_or_insert(first);
        } else if let Some(start) = raw_from.take() {
            raw[start..=last].fill(true);
        }
    }
    if let Some(start) = raw_from {
        raw[start..].fill(true);
    }
    element[below_tag..].fill(elements.last().map_or(0, |&(.., number)| number));
    let mut stashed = raw.clone();
    let mut markers_before_tag = Vec::new();
    for (line, tag) in closing {
        let before = &lines[line][..tag];
        if !raw[line] && (super::pymdown_blocks::is_block_open(before) || super::pymdown_blocks::is_block_close(before))
        {
            markers_before_tag.push((line, tag));
        } else {
            stashed[line] = true;
        }
    }
    BlockHtmlLines {
        raw,
        stashed,
        element_openers,
        markers_before_tag,
        element,
    }
}

/// Project a line inside a Markdown-enabled element for inline parsing.
/// Use blank lines for block boundaries and preserve every byte offset,
/// including when a closing tag and the next opener share a line.
pub(crate) fn inline_source<'a>(mut line: &'a str, stack: &mut Vec<String>) -> std::borrow::Cow<'a, str> {
    use super::html_block::{TYPE_1_BLOCK_ELEMENTS, complete_tag_len};
    use std::borrow::Cow;

    if !line.contains('<') {
        return Cow::Borrowed(line);
    }
    let mut out = String::with_capacity(line.len());
    while !line.is_empty() {
        let trimmed = line.trim_start();
        if let Some(end) = complete_tag_len(trimmed) {
            let name = trimmed[1..end]
                .trim_start_matches('/')
                .split([' ', '\t', '/', '>'])
                .next()
                .unwrap()
                .to_ascii_lowercase();
            if MARKDOWN_ATTRIBUTE_ELEMENTS.contains(&name.as_str()) {
                if trimmed.starts_with("</") {
                    if stack.last() == Some(&name) {
                        stack.pop();
                    }
                } else if !trimmed[..end].ends_with("/>") {
                    stack.push(name);
                }
                let rest = trimmed[end..].trim_start();
                out.extend(std::iter::repeat_n('\n', line.len() - rest.len()));
                line = rest;
                continue;
            }
            // A standalone inline tag must neither start a raw HTML block
            // nor introduce a blank line in a multiline code span.
            if !TYPE_1_BLOCK_ELEMENTS.contains(&name.as_str()) && trimmed[end..].trim().is_empty() {
                out.extend(std::iter::repeat_n('x', line.len()));
                break;
            }
        }
        let close = stack.last().and_then(|tag| {
            line.match_indices("</").find_map(|(i, _)| {
                let tail = &line[i + 2..];
                (tail.get(..tag.len())?.eq_ignore_ascii_case(tag)
                    && tail[tag.len()..].trim_start().starts_with('>')
                    && complete_tag_len(&line[i..]).is_some())
                .then_some(i)
            })
        });
        let end = close.unwrap_or(line.len());
        out.push_str(&line[..end]);
        line = &line[end..];
    }
    Cow::Owned(out)
}

/// Whether the line holds nothing but the opening tag of an element that declares
/// block Markdown content, so the content starts on the next line.
pub fn opens_markdown_block_alone(line: &str) -> bool {
    scan_markdown_open_tag(line).is_some_and(|(_, content, end)| {
        content == MarkdownContent::Block && line.trim_start()[end..].trim().is_empty()
    })
}

/// Whether the line is the closing tag of an element that can declare its content
/// to be Markdown.
pub fn closes_markdown_element(line: &str) -> bool {
    let Some(rest) = line.trim().strip_prefix("</") else {
        return false;
    };
    let name: String = rest
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '-')
        .collect::<String>()
        .to_ascii_lowercase();
    MARKDOWN_ATTRIBUTE_ELEMENTS.contains(&name.as_str()) && rest[name.len()..].trim_start().starts_with('>')
}

/// Name of the element a line opens, when that element declares its content to
/// be Markdown.
///
/// Attributes are read with their quoting honoured, so the word `markdown`
/// sitting inside another attribute's value is not an opt-in: neither
/// `<div class="markdown-body">` nor `<video title="editing markdown files">`
/// opens a block. The tag has to close on this line to open anything.
fn markdown_html_open_tag(line: &str) -> Option<(String, MarkdownContent)> {
    scan_markdown_open_tag(line).map(|(tag, content, _)| (tag, content))
}

/// Like [`markdown_html_open_tag`], also returning the byte offset just past the
/// tag's closing `>` within the line with its leading whitespace removed.
fn scan_markdown_open_tag(line: &str) -> Option<(String, MarkdownContent, usize)> {
    let line = line.trim_start();
    let bytes = line.as_bytes();
    if bytes.first() != Some(&b'<') || !bytes.get(1).is_some_and(u8::is_ascii_alphabetic) {
        return None;
    }

    let mut i = 1;
    while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'-') {
        i += 1;
    }
    let tag = line[1..i].to_ascii_lowercase();
    if !MARKDOWN_ATTRIBUTE_ELEMENTS.contains(&tag.as_str()) {
        return None;
    }

    // The last `markdown` attribute wins, matching how a browser resolves a
    // repeated attribute.
    let mut declared: Option<&str> = None;
    while i < bytes.len() {
        match bytes[i] {
            b'>' => {
                return declared.filter(|value| *value != "0").map(|value| {
                    let content = if value.eq_ignore_ascii_case("span") {
                        MarkdownContent::Span
                    } else {
                        MarkdownContent::Block
                    };
                    (tag, content, i + 1)
                });
            }
            b' ' | b'\t' | b'/' => i += 1,
            _ => {
                let name_start = i;
                while i < bytes.len() && !matches!(bytes[i], b' ' | b'\t' | b'=' | b'>' | b'/') {
                    i += 1;
                }
                let name = &line[name_start..i];

                let mut value = "";
                let mut j = i;
                while j < bytes.len() && matches!(bytes[j], b' ' | b'\t') {
                    j += 1;
                }
                if bytes.get(j) == Some(&b'=') {
                    j += 1;
                    while j < bytes.len() && matches!(bytes[j], b' ' | b'\t') {
                        j += 1;
                    }
                    match bytes.get(j) {
                        Some(&quote @ (b'"' | b'\'')) => {
                            let start = j + 1;
                            // An unterminated quote runs off the end of the line, so
                            // there is no complete opening tag here.
                            let end = start + line[start..].find(quote as char)?;
                            value = &line[start..end];
                            j = end + 1;
                        }
                        _ => {
                            let start = j;
                            while j < bytes.len() && !matches!(bytes[j], b' ' | b'\t' | b'>') {
                                j += 1;
                            }
                            value = &line[start..j];
                        }
                    }
                    i = j;
                }

                if name.eq_ignore_ascii_case("markdown") {
                    declared = Some(value);
                }
            }
        }
    }
    None
}

/// Track state for markdown HTML block parsing
#[derive(Debug, Default)]
pub struct MarkdownHtmlTracker {
    /// Stack of open tags (tag name, depth at that level)
    tag_stack: Vec<(String, usize)>,
    /// Content mode of each open element, parallel to `tag_stack`
    content_stack: Vec<MarkdownContent>,
    /// Current nesting depth
    depth: usize,
}

impl MarkdownHtmlTracker {
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether a markdown HTML block is open, i.e. the next line is inside one.
    pub fn is_open(&self) -> bool {
        !self.tag_stack.is_empty()
    }

    /// Process a line and return whether the line is inside a markdown HTML block.
    /// Returns true if:
    /// - This line opens a new markdown HTML block
    /// - This line is part of an existing markdown HTML block (even if it closes it)
    pub fn process_line(&mut self, line: &str) -> bool {
        let trimmed = line.trim();

        // Check for opening tag
        if let Some((tag, content)) = markdown_html_open_tag(line) {
            // Check if this line also closes the tag (self-contained)
            let closes_here = Self::count_closes_lowered(&line.to_lowercase(), &tag) > 0;

            self.depth += 1;
            self.tag_stack.push((tag, self.depth));
            self.content_stack.push(content);
            if closes_here {
                self.depth -= 1;
                self.tag_stack.pop();
                self.content_stack.pop();
            }
            return true;
        }

        // If we're inside a markdown HTML block at the start of this line
        if !self.tag_stack.is_empty() {
            // Lowercase the line once for all tag comparisons
            let line_lower = trimmed.to_lowercase();

            // Collect tag names by reference before mutating depth
            let tags: Vec<String> = self.tag_stack.iter().map(|(tag, _)| tag.clone()).collect();
            for tag in &tags {
                let opens = Self::count_opens_lowered(&line_lower, tag);
                let closes = Self::count_closes_lowered(&line_lower, tag);

                self.depth += opens;

                for _ in 0..closes {
                    if self.depth > 0 {
                        self.depth -= 1;
                    }
                }
            }

            // Clean up stack when depth reaches initial level
            while let Some((_, start_depth)) = self.tag_stack.last() {
                if self.depth < *start_depth {
                    self.tag_stack.pop();
                    self.content_stack.pop();
                } else {
                    break;
                }
            }

            // Return true because this line was inside the block at the start
            // (even if it also closes the block)
            return true;
        }

        false
    }

    /// Count opening tags of a specific type in a pre-lowercased line.
    /// `tag` is already lowercase (stored that way in `tag_stack`).
    fn count_opens_lowered(line_lower: &str, tag: &str) -> usize {
        let open_pattern = format!("<{tag}");
        let mut count = 0;
        let mut search_start = 0;

        while let Some(pos) = line_lower[search_start..].find(&open_pattern) {
            let abs_pos = search_start + pos;
            let after_tag = abs_pos + open_pattern.len();

            // Verify it's a tag boundary (followed by whitespace, >, or /)
            if after_tag >= line_lower.len()
                || line_lower[after_tag..].starts_with(|c: char| c.is_whitespace() || c == '>' || c == '/')
            {
                count += 1;
            }
            search_start = after_tag;
        }
        count
    }

    /// Count closing tags of a specific type in a pre-lowercased line.
    /// `tag` is already lowercase (stored that way in `tag_stack`).
    fn count_closes_lowered(line_lower: &str, tag: &str) -> usize {
        let close_pattern = format!("</{tag}");
        let mut count = 0;
        let mut search_start = 0;

        while let Some(pos) = line_lower[search_start..].find(&close_pattern) {
            let abs_pos = search_start + pos;
            let after_tag = abs_pos + close_pattern.len();

            // Find the closing > (may have whitespace before it)
            if let Some(rest) = line_lower.get(after_tag..)
                && rest.trim_start().starts_with('>')
            {
                count += 1;
            }
            search_start = after_tag;
        }
        count
    }

    /// Whether the innermost open element reads its content as inline Markdown
    /// only. Asked right after [`Self::process_line`], it describes that line.
    pub fn in_span(&self) -> bool {
        self.content_stack.last() == Some(&MarkdownContent::Span)
    }

    /// How many `markdown` elements are open.
    pub fn open_elements(&self) -> usize {
        self.tag_stack.len()
    }

    /// Check if currently inside a markdown HTML block
    pub fn is_inside(&self) -> bool {
        !self.tag_stack.is_empty()
    }

    /// Reset the tracker state
    pub fn reset(&mut self) {
        self.tag_stack.clear();
        self.content_stack.clear();
        self.depth = 0;
    }
}

/// Whether `text` contains the word "markdown" in any letter case, including
/// the Kelvin sign, which Python also lowercases to `k`.
pub fn mentions_markdown(text: &str) -> bool {
    let bytes = text.as_bytes();
    memchr::memchr2_iter(b'm', b'M', bytes).any(|start| {
        let tail = &bytes[start..];
        tail.get(..8).is_some_and(|word| word.eq_ignore_ascii_case(b"markdown"))
            || tail.get(..10).is_some_and(|word| {
                word[..3].eq_ignore_ascii_case(b"mar")
                    && word[3..6] == *"\u{212a}".as_bytes()
                    && word[6..].eq_ignore_ascii_case(b"down")
            })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markdown_marker_can_start_at_any_byte_and_end_at_eof() {
        for text in ["markdown", "éMArKDoWN", "mmmAR\u{212a}dowN", "mMarkdown!"] {
            assert!(mentions_markdown(text), "{text}");
        }
        for text in ["m", "markdow", "mar\u{212a}dow", "ar\u{212a}down", "mark-down"] {
            assert!(!mentions_markdown(text), "{text}");
        }
    }

    fn opens(line: &str) -> bool {
        markdown_html_open_tag(line).is_some()
    }

    #[test]
    fn test_markdown_html_detection() {
        // Basic patterns
        assert!(opens("<div markdown>"));
        assert!(opens("<div class=\"grid cards\" markdown>"));
        assert!(opens("<div markdown=\"1\">"));
        assert!(opens("<div markdown=\"block\">"));

        // Attribute order variations
        assert!(opens("<div markdown class=\"test\">"));
        assert!(opens("<div id=\"foo\" markdown>"));

        // Case insensitivity
        assert!(opens("<DIV markdown>"));
        assert!(opens("<Div Markdown>"));

        // With indentation
        assert!(opens("  <div markdown>"));
        assert!(opens("    <div class=\"grid\" markdown>"));

        // Other valid HTML5 elements
        assert!(opens("<section markdown>"));
        assert!(opens("<article markdown>"));
        assert!(opens("<details markdown>"));

        // Should NOT match
        assert!(!opens("<div class=\"test\">"));
        assert!(!opens("<span markdown>")); // span is not a block-level element
        assert!(!opens("text with markdown word"));
        assert!(!opens("<div>markdown</div>"));
    }

    #[test]
    fn test_attribute_value_quoting() {
        assert_eq!(
            markdown_html_open_tag("<div markdown=1>")
                .map(|(tag, _)| tag)
                .as_deref(),
            Some("div")
        );
        assert_eq!(
            markdown_html_open_tag("<div markdown='block'>")
                .map(|(tag, _)| tag)
                .as_deref(),
            Some("div")
        );
        assert_eq!(
            markdown_html_open_tag("<div markdown = \"1\" >")
                .map(|(tag, _)| tag)
                .as_deref(),
            Some("div")
        );
        assert_eq!(
            markdown_html_open_tag("<div markdown=\"default\"/>")
                .map(|(tag, _)| tag)
                .as_deref(),
            Some("div")
        );

        // An unterminated quote runs off the end of the line, so the tag never closes.
        assert!(!opens("<div class=\"unclosed markdown>"));
        // Nor does a tag that simply has no `>` on this line.
        assert!(!opens("<div markdown"));
    }

    #[test]
    fn test_span_level_block_elements_take_the_attribute() {
        // Python-Markdown parses these with span-level rules and kramdown accepts
        // them too; either way their content is Markdown, not raw HTML. Jekyll's
        // own docs open notices with `<h5 markdown="1">` / `<p markdown="1">`.
        for line in [
            "<p markdown=\"1\">",
            "<h1 markdown=\"1\">",
            "<h5 markdown=\"1\">Diving in</h5>",
            "<h6 markdown>",
            "<li markdown=\"1\">",
            "<td markdown=\"1\">",
            "<th markdown=\"1\">",
            "<dd markdown=\"1\">",
            "<summary markdown=\"span\">",
            "<blockquote markdown=\"1\">",
            "<table markdown=\"block\">",
        ] {
            assert!(opens(line), "{line} should open a markdown block");
        }
    }

    #[test]
    fn test_the_word_markdown_in_another_attribute_is_not_an_opt_in() {
        // Each of these matched the tag-name-plus-`\bmarkdown\b` test that this
        // scanner replaces, and none of them declares anything.
        for line in [
            "<div class=\"markdown-body\">",
            "<div id=\"hello-markdown\">",
            "<div class=\"marketplace-extensions-markdown-preview-curated\"></div>",
            "<video title=\"Rendering markdown in the editor\" autoplay controls></video>",
            "<section data-note=\"see markdown docs\">",
        ] {
            assert!(!opens(line), "{line} must not open a markdown block");
        }

        // The attribute itself still counts when it sits beside such a value.
        assert!(opens("<div class=\"markdown-body\" markdown=\"1\">"));
    }

    #[test]
    fn test_markdown_zero_declares_raw_html() {
        // kramdown's `markdown="0"` is the opposite of `markdown="1"`: the content
        // stays raw HTML.
        assert!(!opens("<div markdown=\"0\">"));
        assert!(!opens("<div markdown='0'>"));
        assert!(!opens("<div markdown=0>"));
        assert!(!opens(
            "<div markdown=\"0\"><a href=\"#\" class=\"btn\">Button</a></div>"
        ));

        let mut tracker = MarkdownHtmlTracker::new();
        assert!(!tracker.process_line("<div markdown=\"0\">"));
        assert!(!tracker.is_inside());

        // `0` only speaks for itself; a `10` or a `0.5` is not it.
        assert!(opens("<div markdown=\"10\">"));
    }

    #[test]
    fn test_raw_text_and_void_elements_never_open_a_block() {
        // Python-Markdown never parses the content of these, and CommonMark reads
        // four of them as raw-text HTML blocks under every flavor.
        for line in [
            "<pre markdown=\"1\">",
            "<script markdown=\"1\">",
            "<style markdown>",
            "<textarea markdown=\"1\">",
            "<canvas markdown=\"1\">",
            "<option markdown=\"1\">",
        ] {
            assert!(!opens(line), "{line} must not open a markdown block");
        }

        // `hr` holds no content, so a block opened on it would never be closed and
        // would swallow the rest of the document.
        assert!(!opens("<hr markdown>"));
        assert!(!opens("<img src=\"x.png\" markdown=\"1\">"));
    }

    #[test]
    fn test_tracker_paragraph_block_ends_at_its_closing_tag() {
        // The shape Jekyll's upgrade notices use, and the one that used to leave
        // list-marker and indent rules policing content they do not own.
        let mut tracker = MarkdownHtmlTracker::new();

        assert!(tracker.process_line("<p markdown=\"1\">"));
        assert!(tracker.is_inside());
        assert!(tracker.process_line("-  a list marker with custom spacing"));
        assert!(tracker.is_inside());
        assert!(tracker.process_line("</p>"));
        assert!(!tracker.is_inside());

        assert!(!tracker.process_line("-  back outside the block"));
    }

    #[test]
    fn test_tracker_basic() {
        let mut tracker = MarkdownHtmlTracker::new();

        assert!(!tracker.is_inside());

        assert!(tracker.process_line("<div class=\"grid cards\" markdown>"));
        assert!(tracker.is_inside());

        assert!(tracker.process_line("-   Content here"));
        assert!(tracker.is_inside());

        assert!(tracker.process_line("    ---"));
        assert!(tracker.is_inside());

        // Close the div
        tracker.process_line("</div>");
        assert!(!tracker.is_inside());
    }

    #[test]
    fn test_tracker_nested() {
        let mut tracker = MarkdownHtmlTracker::new();

        tracker.process_line("<div markdown>");
        assert!(tracker.is_inside());

        tracker.process_line("<div>nested</div>");
        assert!(tracker.is_inside());

        tracker.process_line("</div>");
        assert!(!tracker.is_inside());
    }

    #[test]
    fn test_grid_cards_pattern() {
        let content = r#"<div class="grid cards" markdown>

-   :zap:{ .lg .middle } **Built for speed**

    ---

    Written in Rust.

</div>"#;

        let mut tracker = MarkdownHtmlTracker::new();
        let mut inside_lines = Vec::new();

        for (i, line) in content.lines().enumerate() {
            let inside = tracker.process_line(line);
            if inside {
                inside_lines.push(i);
            }
        }

        // All lines except the last </div> should be marked as inside
        assert!(inside_lines.contains(&0)); // <div ...>
        assert!(inside_lines.contains(&2)); // -   :zap:...
        assert!(inside_lines.contains(&4)); // ---
        assert!(inside_lines.contains(&6)); // Written in Rust.
        assert!(!tracker.is_inside()); // After </div>
    }

    #[test]
    fn test_same_line_open_close() {
        let mut tracker = MarkdownHtmlTracker::new();

        // Single line with both open and close
        let result = tracker.process_line("<div markdown>content</div>");
        assert!(result); // The line itself is part of the block
        assert!(!tracker.is_inside()); // But after processing, we're outside
    }

    #[test]
    fn test_multiple_sequential_blocks() {
        let mut tracker = MarkdownHtmlTracker::new();

        // First block
        assert!(tracker.process_line("<div markdown>"));
        assert!(tracker.is_inside());
        assert!(tracker.process_line("Content 1"));
        tracker.process_line("</div>");
        assert!(!tracker.is_inside());

        // Second block (should work independently)
        assert!(tracker.process_line("<section markdown>"));
        assert!(tracker.is_inside());
        assert!(tracker.process_line("Content 2"));
        tracker.process_line("</section>");
        assert!(!tracker.is_inside());
    }

    #[test]
    fn test_deeply_nested_same_tag() {
        let mut tracker = MarkdownHtmlTracker::new();

        assert!(tracker.process_line("<div markdown>"));
        assert!(tracker.is_inside());

        // Nested div (without markdown attr)
        assert!(tracker.process_line("<div class=\"inner\">"));
        assert!(tracker.is_inside());

        // Close inner div
        assert!(tracker.process_line("</div>"));
        assert!(tracker.is_inside()); // Still inside outer div

        // Close outer div
        tracker.process_line("</div>");
        assert!(!tracker.is_inside());
    }

    #[test]
    fn test_deeply_nested_different_tags() {
        let mut tracker = MarkdownHtmlTracker::new();

        assert!(tracker.process_line("<article markdown>"));
        assert!(tracker.is_inside());

        // Inner section (without markdown)
        assert!(tracker.process_line("<section>"));
        assert!(tracker.is_inside());

        // Close section - tracker only tracks article
        assert!(tracker.process_line("</section>"));
        assert!(tracker.is_inside());

        // Close article
        tracker.process_line("</article>");
        assert!(!tracker.is_inside());
    }

    #[test]
    fn test_multiple_closes_same_line() {
        let mut tracker = MarkdownHtmlTracker::new();

        assert!(tracker.process_line("<div markdown>"));
        assert!(tracker.process_line("<div>inner</div></div>"));
        assert!(!tracker.is_inside());
    }

    #[test]
    fn test_count_opens_boundary_check() {
        // Should match (input is pre-lowercased)
        assert_eq!(MarkdownHtmlTracker::count_opens_lowered("<div>", "div"), 1);
        assert_eq!(MarkdownHtmlTracker::count_opens_lowered("<div class='x'>", "div"), 1);
        assert_eq!(MarkdownHtmlTracker::count_opens_lowered("<div>", "div"), 1);
        assert_eq!(MarkdownHtmlTracker::count_opens_lowered("<div/><div>", "div"), 2);

        // Should NOT match (divider is not div)
        assert_eq!(MarkdownHtmlTracker::count_opens_lowered("<divider>", "div"), 0);
        assert_eq!(MarkdownHtmlTracker::count_opens_lowered("<dividend>", "div"), 0);

        // Case-insensitive via pre-lowercased input
        assert_eq!(
            MarkdownHtmlTracker::count_opens_lowered(&"<DIV>".to_lowercase(), "div"),
            1
        );
    }

    #[test]
    fn test_count_closes_variations() {
        // Input is pre-lowercased
        assert_eq!(MarkdownHtmlTracker::count_closes_lowered("</div>", "div"), 1);
        assert_eq!(
            MarkdownHtmlTracker::count_closes_lowered(&"</DIV>".to_lowercase(), "div"),
            1
        );
        assert_eq!(MarkdownHtmlTracker::count_closes_lowered("</div >", "div"), 1);
        assert_eq!(MarkdownHtmlTracker::count_closes_lowered("</div  >", "div"), 1);
        assert_eq!(MarkdownHtmlTracker::count_closes_lowered("</div></div>", "div"), 2);
        assert_eq!(
            MarkdownHtmlTracker::count_closes_lowered("text</div>more</div>end", "div"),
            2
        );
    }

    #[test]
    fn test_reset() {
        let mut tracker = MarkdownHtmlTracker::new();

        tracker.process_line("<div markdown>");
        assert!(tracker.is_inside());

        tracker.reset();
        assert!(!tracker.is_inside());

        // Should work fresh after reset
        tracker.process_line("<section markdown>");
        assert!(tracker.is_inside());
    }

    fn raw_lines_of(doc: &str) -> Vec<bool> {
        let lines: Vec<&str> = doc.lines().collect();
        raw_block_lines(
            &lines,
            &std::collections::BTreeSet::new(),
            HtmlBlockReader::PythonMarkdown,
        )
    }

    const STANDALONE: [&str; 3] = ["<!-- c -->", "<![CDATA[ x ]]>", "<?php x ?>"];

    #[test]
    fn comment_cdata_and_pi_indented_four_spaces_in_a_list_item_are_not_raw() {
        // Python-Markdown stashes them only within three spaces of the margin;
        // further in they stay text of the list item.
        for construct in STANDALONE {
            let doc = format!("- foo\n\n    {construct}\n    !!! foo\n");
            assert_eq!(
                raw_lines_of(&doc),
                vec![false; 4],
                "{construct} indented four spaces stays in the item"
            );
        }
        assert_eq!(
            raw_lines_of("- foo\n\n    <!--\n    c\n    -->\n    !!! foo\n"),
            vec![false; 6],
            "a multi-line comment indented four spaces stays in the item"
        );
    }

    #[test]
    fn comment_cdata_and_pi_within_three_spaces_are_raw() {
        for construct in STANDALONE {
            for indent in ["", " ", "   "] {
                let doc = format!("- foo\n\n{indent}{construct}\n");
                assert_eq!(
                    raw_lines_of(&doc),
                    vec![false, false, true],
                    "{construct} indented {} spaces is stashed",
                    indent.len()
                );
            }
        }
        assert_eq!(
            raw_lines_of("para\n\n<!--\n    c\n-->\ntext\n"),
            vec![false, false, true, true, true, false],
            "every line of a multi-line comment at the margin is raw"
        );
    }

    #[test]
    fn element_after_a_comment_on_its_line_is_not_read_as_a_raw_block() {
        // Python-Markdown keeps a comment inside an unclosed inline element as
        // text, so the `<div>` after it does not start a raw block and the
        // admonition below stays visible. Only the comment line is raw.
        assert_eq!(
            raw_lines_of("<span>\n<!-- c --></span><div>\n!!! note\n\n    body\n</div>\n"),
            vec![false, true, false, false, false, false]
        );
    }

    #[test]
    fn comment_inside_a_raw_element_is_raw_at_any_indent() {
        assert_eq!(
            raw_lines_of("para\n\n<div>\n    <!-- c -->\n    !!! foo\n</div>\n"),
            vec![false, false, true, true, true, true]
        );
    }

    #[test]
    fn comment_after_text_on_its_line_is_not_raw() {
        assert_eq!(raw_lines_of("- foo\n\n  text <!-- c -->\n  !!! foo\n"), vec![false; 4]);
    }

    #[test]
    fn tags_after_an_unstashed_pi_or_cdata_are_still_read() {
        // The parser reads only `<?` or `<![` of an unstashed construct as
        // text, so the `<div>` that follows still opens a raw block.
        for (open, close) in [("<?pi", "?>"), ("<![CDATA[", "]]>")] {
            let doc = format!("- a\n\n    {open}\n<div>\n{close}\n!!! note\n</div>\n");
            assert_eq!(
                raw_lines_of(&doc),
                vec![false, false, false, true, true, true, true],
                "{open} indented four spaces"
            );
        }
    }

    #[test]
    fn test_raw_block_lines_comments() {
        let raw = |lines: &[&str]| {
            raw_block_lines(
                lines,
                &std::collections::BTreeSet::new(),
                HtmlBlockReader::PythonMarkdown,
            )
        };
        // A comment that opens its line is a raw block.
        assert_eq!(raw(&["<!-- n --> x", "", "<div></div>"]), [true, false, true]);
        assert_eq!(raw(&["   <?php x ?>", "", "<div></div>"]), [true, false, true]);
        // Within prose it is inline text.
        assert_eq!(raw(&["Text <!-- n --> x", "", "<div></div>"]), [false, false, true]);
        assert_eq!(raw(&["Text <?php x ?> y", "", "<div></div>"]), [false, false, true]);
        assert_eq!(raw(&["    <!-- n -->", "", "<div></div>"]), [false, false, true]);
        // A raw element keeps its lines raw, a comment within them included.
        assert_eq!(raw(&["<div>", "x <!-- n -->", "</div>"]), [true, true, true]);
    }

    #[test]
    fn test_raw_block_lines_by_reader() {
        let raw = |lines: &[&str], reader| raw_block_lines(lines, &std::collections::BTreeSet::new(), reader);
        // kramdown keeps any element but a span element raw; Python-Markdown
        // only the block elements it knows.
        let custom = ["<foo>", "x", "</foo>"];
        assert_eq!(raw(&custom, HtmlBlockReader::Kramdown), [true, true, true]);
        assert_eq!(raw(&custom, HtmlBlockReader::PythonMarkdown), [false, false, false]);
        for reader in [HtmlBlockReader::Kramdown, HtmlBlockReader::PythonMarkdown] {
            assert_eq!(raw(&["<div>", "x", "</div>"], reader), [true, true, true]);
            assert_eq!(raw(&["<span>", "x", "</span>"], reader), [false, false, false]);
        }
        let python = |lines: &[&str]| raw(lines, HtmlBlockReader::PythonMarkdown);
        assert_eq!(python(&["<hr>", "x"]), [true, false]);
        assert_eq!(python(&["<center>", "x", "</center>", "y"]), [true, true, true, false]);
        assert_eq!(python(&["<html>", "x", "</html>", "y"]), [true, true, true, false]);
        for name in ["div", "center", "html"] {
            let lines = [format!("<{name} markdown>"), "x".to_string(), format!("</{name}>")];
            assert_eq!(
                python(&lines.each_ref().map(String::as_str)),
                [true, false, false],
                "{name}"
            );
        }
        // Python's HTMLParser ends an element at an end tag with anything after its
        // name; kramdown only at a bare one.
        for end in ["</div foo>", "</DIV/>", "</div\t>"] {
            let lines = ["<div>", "x", end, "", "y"];
            assert_eq!(
                raw(&lines, HtmlBlockReader::PythonMarkdown),
                [true, true, true, false, false],
                "{end:?}"
            );
            if end != "</div\t>" {
                assert_eq!(raw(&lines, HtmlBlockReader::Kramdown), [true; 5], "{end:?}");
            }
        }
        assert_eq!(
            raw(&["<div>", "x", "</div", ">", "", "y"], HtmlBlockReader::PythonMarkdown),
            [true, true, true, true, false, false]
        );
        // Python before 3.14 reads script source up to a bare end tag only.
        assert_eq!(
            raw(
                &["<script>", "x", "</script =x>", "", "y"],
                HtmlBlockReader::PythonMarkdown
            ),
            [true; 5]
        );
        // A void element holds no content, so only its own lines are raw.
        for hr in ["<hr>", "<HR class=\"x\">", "<hr/>", "<hr />", "<div />"] {
            for reader in [HtmlBlockReader::Kramdown, HtmlBlockReader::PythonMarkdown] {
                assert_eq!(raw(&[hr, "", "x"], reader), [true, false, false], "{hr}");
                assert_eq!(raw(&[hr, "x"], reader), [true, false], "{hr}");
            }
        }
        assert_eq!(python(&["<br />", "x"]), [false, false]);
        assert_eq!(
            raw(&["<div>", "<hr>", "x", "</div>", "y"], HtmlBlockReader::Kramdown),
            [true, true, true, true, false]
        );
    }
}
