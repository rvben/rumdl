//! PyMdown Extensions Blocks detection utilities
//!
//! This module provides detection for PyMdown Extensions "Blocks" syntax which uses
//! `///` markers to create structured content blocks.
//!
//! Common patterns:
//! - `/// caption` - Caption block for figures/tables
//! - `/// details | Summary title` - Collapsible content
//! - `/// admonition | Title` - Admonition with custom title
//! - `/// html | div` - HTML wrapper block
//! - `///` - Closing marker
//!
//! A marker has three or more slashes and a block ends at a closing marker with as
//! many slashes as its opening one, which is how a block holds another:
//! ```text
//! //// details | Outer
//! /// caption
//! Caption text
//! ///
//! ////
//! ```
//!
//! Blocks can have YAML options indented 4 spaces after the header line:
//! ```text
//! /// caption
//!     attrs: {id: my-id}
//! Caption text
//! ///
//! ```
//!
//! Supported block types: caption, figure-caption, details, admonition, html, definition, tab

use regex::Regex;
use std::cell::LazyCell;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use crate::utils::skip_context::ByteRange;

/// Pattern to match block opening markers
/// Matches: /// block-type, //// block-type | args, etc.
/// Does NOT match a closing /// on its own, nor other text after the type
static BLOCK_OPEN_PATTERN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[ \t]*/{3,}[ \t]*[a-zA-Z][\w-]*[ \t\r]*(?:\|.*)?$").unwrap());

/// Pattern to match block closing markers
/// Matches: three or more slashes (with optional spaces or tabs before and after)
static BLOCK_CLOSE_PATTERN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[ \t]*/{3,}[ \t\r]*$").unwrap());

/// The shorthand HTML selector accepts one ID and any number of classes.
pub(crate) fn html_shorthand_id(line: &str) -> Option<std::ops::Range<usize>> {
    static SELECTOR: LazyLock<Regex> = LazyLock::new(|| {
        let ident = r"(?:--|-?[a-zA-Z_\x{a0}-\x{10ffff}])[a-zA-Z0-9_\-\x{a0}-\x{10ffff}]*";
        Regex::new(&format!(
            r"^/{{3,}}[ \t]*(?i:html)[ \t]*\|[ \t]*{ident}(?:\.{ident})*#({ident})(?:\.{ident})*[ \t]*$"
        ))
        .unwrap()
    });
    Some(SELECTOR.captures(line)?.get(1)?.range())
}

/// Consume quote markers and indentation up to a fence's opening column.
/// A quote marker beyond that column is part of the code sample.
fn fence_margin(text: &str, limit: usize) -> (usize, usize, &str) {
    let mut column = 0;
    let mut quotes = 0;
    let mut end = 0;
    for byte in text.bytes() {
        if column >= limit {
            break;
        }
        match byte {
            b' ' => column += 1,
            b'\t' => column += 4 - column % 4,
            b'>' => {
                column += 1;
                quotes += 1;
            }
            _ => break,
        }
        end += 1;
    }
    (column, quotes, &text[end..])
}

/// A SuperFences header accepts a language, a braced attribute list or the
/// highlighter's options. Other trailing text leaves the block as Markdown.
fn is_superfence_header(header: &str) -> bool {
    static HEADER: LazyLock<Regex> = LazyLock::new(|| {
        let highlights = r"\d+(?:-\d+)?(?:[ \t]+\d+(?:-\d+)?)*";
        let option = format!(
            r#"(?:title(?:_mode)?(?:="[^"]*"|='[^']*')?|hl_lines=(?:"{highlights}"|'{highlights}')|linenums=(?:"\d[^"]*"|'\d[^']*'))"#
        );
        Regex::new(&format!(
            r"^(?:[\w#.+-]+(?:[ \t]+|$))?(?:\{{.*\}}|(?:{option}(?:[ \t]+|$))*)$"
        ))
        .unwrap()
    });
    HEADER.is_match(header.trim_matches([' ', '\t']))
}

/// SuperFences can enclose a sample farther inside a list or admonition than
/// a CommonMark fence. A matching closer at the opening margin confirms it.
pub(crate) fn add_nested_fences(
    lines: &[&str],
    openers: &mut std::collections::BTreeSet<usize>,
    inside: &mut std::collections::BTreeSet<usize>,
) {
    for (first, last) in nested_fences(lines, |idx| openers.contains(&idx) || inside.contains(&idx)) {
        openers.insert(first);
        inside.extend(first + 1..=last);
    }
}

/// Return zero-based opener and closer pairs, ignoring candidate openers
/// already owned by a parser fence.
pub(crate) fn nested_fences(lines: &[&str], skip: impl Fn(usize) -> bool) -> Vec<(usize, usize)> {
    closed_fences(lines, FenceSyntax::SuperFences, skip)
}

/// Who decides which lines open and close a fence.
#[derive(Clone, Copy)]
pub(crate) enum FenceSyntax {
    CommonMark,
    SuperFences,
}

impl FenceSyntax {
    /// Whether a line with this `marker` and `header` opens a fence.
    fn opens(self, marker: &str, header: &str) -> bool {
        match self {
            Self::CommonMark => marker.starts_with('~') || !header.contains('`'),
            Self::SuperFences => is_superfence_header(header),
        }
    }

    /// Whether `line`, from the column of the fence on, closes the one that `marker` opened.
    fn closes(self, marker: &str, line: &str) -> bool {
        match self {
            Self::CommonMark => {
                let end = line.trim_start_matches(' ');
                line.len() - end.len() <= 3
                    && end.starts_with(marker)
                    && end.trim_start_matches(&marker[..1]).is_empty()
            }
            Self::SuperFences => line == marker,
        }
    }
}

/// The pairs that `nested_fences` returns, in this `syntax`.
pub(crate) fn closed_fences(lines: &[&str], syntax: FenceSyntax, skip: impl Fn(usize) -> bool) -> Vec<(usize, usize)> {
    let mut fences = Vec::new();
    let mut open: Option<(usize, usize, usize, &str)> = None;
    let mut after_blank = false;
    for (idx, &raw) in lines.iter().enumerate() {
        let raw = raw.trim_end_matches([' ', '\t', '\r']);
        if let Some((first, margin, depth, marker)) = open {
            let (width, quotes, content) = fence_margin(raw, margin);
            if quotes <= depth && content.is_empty() {
                after_blank = true;
                continue;
            }
            if width >= margin && quotes <= depth && !(after_blank && quotes < depth) {
                after_blank = false;
                if width == margin && syntax.closes(marker, content) {
                    fences.push((first, idx));
                    open = None;
                }
                continue;
            }
            // The line that ends the search for a closer opens no fence itself.
            open = None;
            continue;
        }
        let (margin, depth, text) = fence_margin(raw, usize::MAX);
        if let Some(&mark @ (b'`' | b'~')) = text.as_bytes().first() {
            let width = text.bytes().take_while(|&b| b == mark).count();
            if width >= 3 && !skip(idx) && syntax.opens(&text[..width], &text[width..]) {
                open = Some((idx, margin, depth, &text[..width]));
                after_blank = false;
            }
        }
    }
    fences
}

/// Whether a line ends the paragraph above it. The renderer strips only spaces and
/// tabs from it, so any other white space is text.
pub(crate) fn is_paragraph_break(line: &str) -> bool {
    line.bytes().all(|byte| matches!(byte, b' ' | b'\t' | b'\r'))
}

/// Check if a line is a block opening marker. The renderer takes an `html` or `tab`
/// block without its argument for text.
pub fn is_block_open(line: &str) -> bool {
    if !BLOCK_OPEN_PATTERN.is_match(line) {
        return false;
    }
    let header = line.trim_start().trim_start_matches('/');
    let (name, argument) = header.split_once('|').unwrap_or((header, ""));
    let name = name.trim();
    let needs_argument = name.eq_ignore_ascii_case("html") || name.eq_ignore_ascii_case("tab");
    !needs_argument || !argument.trim().is_empty()
}

/// Check if a line is a block closing marker (just `///`, or more slashes)
pub fn is_block_close(line: &str) -> bool {
    BLOCK_CLOSE_PATTERN.is_match(line)
}

/// Whether a line has an opening marker after its list markers, definition markers
/// and footnote labels. Whether these are what they look like depends on the text
/// around the line.
pub(crate) fn opens_block_after_label(line: &str) -> bool {
    is_block_open(text_after_labels(line))
}

/// The text of a line after its list markers, definition markers and footnote labels.
pub(crate) fn text_after_labels(line: &str) -> &str {
    let mut rest = line.trim_start_matches([' ', '\t']);
    loop {
        // A quote marker is left out, as the lines below one repeat it.
        let after = if let Some(label) = rest.strip_prefix("[^") {
            label.split_once("]:").map(|(_, after)| after)
        } else {
            rest.split_once([' ', '\t']).and_then(|(label, after)| {
                let number = label.strip_suffix('.').unwrap_or_default();
                let is_label = matches!(label, "-" | "*" | "+" | ":")
                    || (!number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit()));
                is_label.then_some(after)
            })
        };
        let Some(after) = after else { return rest };
        rest = after.trim_start_matches([' ', '\t']);
    }
}

/// Get the indentation level of a block marker
pub fn get_block_indent(line: &str) -> usize {
    let mut indent = 0;
    for c in line.chars() {
        match c {
            ' ' => indent += 1,
            '\t' => indent += 4 - indent % 4, // A tab reaches the next multiple of four
            _ => break,
        }
    }
    indent
}

/// An open block.
#[derive(Debug, Clone, Copy)]
struct OpenBlock {
    slashes: usize,
    indent: usize,
    /// The content is text, so only the closing marker has a meaning in it.
    literal: bool,
    /// The number of the HTML element that holds the opening marker.
    element: usize,
}

/// Track block nesting state for a document
#[derive(Debug, Clone, Default)]
pub struct BlockTracker {
    open: Vec<OpenBlock>,
    /// The blocks that hold one opened in the paragraph being read, from the
    /// outermost inwards.
    around: Vec<usize>,
    /// The same blocks by the number of slashes in their markers.
    around_by_slashes: BTreeMap<usize, Vec<usize>>,
    /// The number of the HTML element that holds the line being read.
    element: usize,
}

impl BlockTracker {
    pub fn new() -> Self {
        Self::default()
    }

    /// Process a line and return whether we're inside a block after processing
    pub fn process_line(&mut self, line: &str) -> bool {
        self.process_marker(line, [])
    }

    /// Note the HTML element that holds the line read next, by its number in the
    /// order of the opening tags
    pub(crate) fn enter_element(&mut self, element: usize) {
        self.element = element;
    }

    /// The open block that a closing marker is written for, counted from the outermost
    pub(crate) fn owner(&self, line: &str) -> Option<usize> {
        // An element opened in literal content is part of the text as a whole.
        if self
            .open
            .last()
            .is_some_and(|block| block.literal && block.element < self.element)
        {
            return None;
        }
        // Each paragraph goes to the block that is innermost where it starts,
        // which looks for its own closing marker in all of it. An outer block
        // therefore finds one only in the paragraph that opened a block inside
        // it, and what ends there is the innermost block. In any later
        // paragraph the marker is text. Both markers can sit up to three
        // columns into their container; one a full level deeper than the
        // block's opening marker does not close it.
        let indent = get_block_indent(line);
        let slashes = line.trim().len();
        let around = self.around_by_slashes.get(&slashes).into_iter().flatten().copied();
        around.chain(self.open.len().checked_sub(1)).find(|&idx| {
            let block = &self.open[idx];
            // An element inside the block has content of its own.
            block.slashes == slashes && block.indent / 4 >= indent / 4 && block.element >= self.element
        })
    }

    /// Whether the line opens or closes a block here. A closing marker without an
    /// open block is text, and so is an opening marker in literal content.
    pub(crate) fn takes(&self, line: &str) -> bool {
        if is_block_close(line) {
            self.owner(line).is_some()
        } else {
            is_block_open(line) && !self.holds_text()
        }
    }

    /// Process a line with the lines below it, which can hold the block's options
    pub(crate) fn process_marker<'a>(&mut self, line: &str, below: impl IntoIterator<Item = &'a str>) -> bool {
        let trimmed = line.trim_start();

        if trimmed.starts_with("///") {
            let indent = get_block_indent(line);

            let slashes = trimmed.bytes().take_while(|&b| b == b'/').count();

            if is_block_close(line) {
                if let Some(idx) = self.owner(line) {
                    // The rest of the paragraph is read as a new one.
                    self.leave_paragraph(idx);
                    self.open.pop();
                }
            } else if self.takes(line) {
                if let Some(idx) = self.open.len().checked_sub(1) {
                    self.around.push(idx);
                    let same_slashes = self.around_by_slashes.entry(self.open[idx].slashes);
                    same_slashes.or_default().push(idx);
                }
                self.open.push(OpenBlock {
                    slashes,
                    indent,
                    literal: has_literal_content(&trimmed[slashes..], indent, below),
                    element: self.element,
                });
            }
        } else if trimmed.is_empty() {
            self.end_paragraph();
        }

        !self.open.is_empty()
    }

    /// Note that the lines read next belong to another paragraph
    pub(crate) fn end_paragraph(&mut self) {
        self.leave_paragraph(0);
    }

    /// Note that the blocks inside the one at an index belong to an earlier paragraph
    fn leave_paragraph(&mut self, outer: usize) {
        while let Some(idx) = self.around.pop_if(|&mut idx| idx >= outer) {
            if let Some(same_slashes) = self.around_by_slashes.get_mut(&self.open[idx].slashes) {
                same_slashes.pop();
            }
        }
    }

    /// The number of open blocks
    pub(crate) fn depth(&self) -> usize {
        self.open.len()
    }

    /// Whether the innermost open block holds text instead of further blocks
    pub(crate) fn holds_text(&self) -> bool {
        self.open.last().is_some_and(|block| block.literal)
    }

    /// Check if we're currently inside a block
    pub fn is_inside_block(&self) -> bool {
        !self.open.is_empty()
    }
}

/// Whether a block with this header holds text instead of further blocks. That
/// is the case for an `html` block whose element is raw or takes inline content,
/// unless its `markdown` option decides otherwise.
fn has_literal_content<'a>(header: &str, indent: usize, below: impl IntoIterator<Item = &'a str>) -> bool {
    /// Elements whose content is read as Markdown blocks.
    const BLOCK_ELEMENTS: &[&str] = &[
        "article",
        "aside",
        "blockquote",
        "body",
        "center",
        "colgroup",
        "details",
        "div",
        "dl",
        "fieldset",
        "figcaption",
        "figure",
        "footer",
        "form",
        "group",
        "header",
        "hgroup",
        "html",
        "iframe",
        "main",
        "map",
        "menu",
        "nav",
        "noscript",
        "object",
        "ol",
        "output",
        "progress",
        "section",
        "table",
        "tbody",
        "tfoot",
        "thead",
        "tr",
        "ul",
        "video",
    ];
    let Some((name, selector)) = header.split_once('|') else {
        return false;
    };
    if !name.trim().eq_ignore_ascii_case("html") {
        return false;
    }
    let margin = indent / 4 * 4 + 4;
    let options: Vec<String> = below
        .into_iter()
        .map(crate::utils::python_markdown_lists::expand_tabs)
        .take_while(|line| !line.trim().is_empty() && get_block_indent(line) >= margin)
        .map(|mut line| line.split_off(margin))
        .collect();
    let options: Option<serde_json::Value> = (!options.is_empty())
        .then(|| serde_saphyr::from_str_with_options(&options.join("\n"), crate::utils::yaml::options()).ok())
        .flatten();
    let mode = options
        .as_ref()
        .and_then(|options| options.get("markdown")?.as_str())
        .map(str::to_ascii_lowercase);
    match mode.as_deref() {
        Some("block") => false,
        Some("inline" | "raw" | "html") => true,
        _ => {
            let selector = selector.trim();
            let element = &selector[..selector.find(['#', '.', '[']).unwrap_or(selector.len())];
            !BLOCK_ELEMENTS.iter().any(|name| name.eq_ignore_ascii_case(element))
        }
    }
}

/// The PyMdown blocks of a document, as byte ranges.
#[derive(Debug, Clone, Default)]
pub(crate) struct PymdownBlocks {
    /// The blocks, from the opening marker to the end of the closing one. A block
    /// opened after a list marker or a footnote label starts on the next line, as
    /// the line with the label is part of the container.
    pub ranges: Vec<ByteRange>,
    /// Not blocks: code samples and raw HTML, from a line that starts like a
    /// marker onwards. The renderer shows them as they are written.
    pub literal_ranges: Vec<ByteRange>,
    /// The same in a fence of SuperFences, which can end on another line than the
    /// CommonMark fence does.
    pub fenced_ranges: Vec<ByteRange>,
}

impl PymdownBlocks {
    /// The blocks and the literal text that looks like one, in document order and
    /// without overlap.
    pub(crate) fn protected_ranges(&self) -> Vec<ByteRange> {
        let mut ranges = [self.ranges.as_slice(), &self.literal_ranges].concat();
        ranges.sort_unstable_by_key(|range| range.start);
        ranges.dedup_by(|next, range| {
            let overlaps = next.start <= range.end;
            if overlaps {
                range.end = range.end.max(next.end);
            }
            overlaps
        });
        ranges
    }
}

/// Detect PyMdown block ranges in content
/// Returns a vector of byte ranges (start, end) for each block
pub fn detect_block_ranges(content: &str) -> Vec<ByteRange> {
    detect_blocks(content).ranges
}

/// Detect the PyMdown blocks in content, and the literal text that looks like one.
///
/// A marker in a code sample, such as a `/// name` comment, is code and opens or
/// closes nothing. SuperFences takes fenced samples out before any block is
/// read. A fence it finds no end for stays text, and markers below it count.
/// Markers in raw HTML are part of the HTML.
pub(crate) fn detect_blocks(content: &str) -> PymdownBlocks {
    use crate::utils::mkdocs_html_markdown::{HtmlBlockReader, block_html_lines, stash_html};
    use crate::utils::python_markdown_lists::{Source, block_marker_lines};

    if !content.contains("///") {
        return PymdownBlocks::default();
    }
    let lines: Vec<&str> = content.lines().collect();
    let fences = nested_fences(&lines, |_| false);
    let fence_openers: BTreeSet<usize> = fences.iter().map(|&(first, _)| first).collect();
    let fence_inside: BTreeSet<usize> = fences.iter().flat_map(|&(first, last)| first + 1..=last).collect();
    let html = LazyCell::new(|| {
        lines
            .iter()
            .any(|line| line.trim_start().starts_with('<'))
            .then(|| block_html_lines(&lines, &fence_inside, HtmlBlockReader::PythonMarkdown))
    });
    // An indented marker can be a code sample, which depends on its container.
    // Without a model of a document nested too deeply, every marker counts.
    let model = LazyCell::new(|| {
        let (visible, elements) = match html.as_ref() {
            Some(html) => (stash_html(&lines, html), html.element.as_slice()),
            None => (lines.clone(), [].as_slice()),
        };
        let source = Source {
            lines: &visible,
            fence_openers: &fence_openers,
            fence_inside: &fence_inside,
        };
        block_marker_lines(&source, elements)
    });

    // The indentation of a marker counts from the container that holds it, and a block
    // left open in a quote goes on below it. A marker can also share its line with a
    // closing tag, and a block left open in an HTML element can end below it. Only the
    // model has that. Any other document with every marker on a line of
    // its own at the margin needs none.
    let needs_model = lines.iter().enumerate().any(|(idx, line)| {
        line.split_once("///").is_some_and(|(before, _)| {
            !fence_inside.contains(&idx)
                && if is_block_open(line) || is_block_close(line) {
                    get_block_indent(line) >= 4
                } else {
                    before.contains('>') || opens_block_after_label(line)
                }
        })
    }) || html.as_ref().is_some_and(|html| !html.element_openers.is_empty());
    let state = needs_model.then(|| model.as_ref()).flatten();

    let mut ranges = Vec::new();
    let mut literal_ranges: Vec<ByteRange> = Vec::new();
    let mut literal: Option<Literal> = None;
    let mut fenced_ranges: Vec<ByteRange> = Vec::new();
    let mut is_fenced_marker = false;
    let mut tracker = BlockTracker::new();
    let mut is_inside = false;
    let mut block_start: Option<usize> = None;
    let mut byte_offset = 0;

    for (idx, (&line, source)) in lines.iter().zip(content.split_inclusive('\n')).enumerate() {
        let line_len = line.len();
        let next_line = byte_offset + source.len();
        if is_inside && state.is_some_and(|model| model.ends_above[idx]) {
            is_inside = false;
            if let Some(start) = block_start.take().filter(|&start| start < byte_offset) {
                ranges.push(ByteRange {
                    start,
                    end: byte_offset,
                });
            }
        }
        let was_inside = is_inside;
        let in_fence = fence_inside.contains(&idx);
        if !in_fence {
            is_fenced_marker = false;
        } else if is_fenced_marker {
            if let Some(range) = fenced_ranges.last_mut() {
                range.end = byte_offset + line_len;
            }
        } else if line.trim_start().starts_with("///") {
            is_fenced_marker = true;
            fenced_ranges.push(ByteRange {
                start: byte_offset,
                end: byte_offset + line_len,
            });
        }
        let in_raw_html = html.as_ref().is_some_and(|html| html.raw[idx]);
        tracker.enter_element(html.as_ref().map_or(0, |html| html.element[idx]));
        // A blank line in a fenced sample is code. Raw HTML and an element with
        // Markdown are set apart from the text around them.
        if html.as_ref().is_some_and(|html| html.stashed[idx]) || (!in_fence && is_paragraph_break(line)) {
            tracker.end_paragraph();
        }
        let is_marker = match state {
            Some(model) => model.markers[idx],
            None => (is_block_open(line) || is_block_close(line)) && !in_fence && !in_raw_html,
        };
        is_inside = match state {
            Some(model) => model.inside[idx].unwrap_or(was_inside),
            None if is_marker => tracker.process_marker(line, lines[idx + 1..].iter().copied()),
            None => was_inside,
        };

        let is_code = || model.as_ref().is_some_and(|model| model.code[idx]);
        let starts_literal = if is_inside || in_fence || is_marker || !line.trim_start().starts_with("///") {
            None
        } else if in_raw_html {
            Some(Literal::RawHtml)
        } else {
            is_code().then_some(Literal::Code)
        };
        if starts_literal.is_some() && starts_literal != literal {
            literal = starts_literal;
            literal_ranges.push(ByteRange {
                start: byte_offset,
                end: byte_offset + line_len,
            });
        } else if literal.is_some() && !line.trim().is_empty() {
            let continues = match literal {
                Some(Literal::RawHtml) => in_raw_html,
                _ => !in_raw_html && is_code(),
            };
            if !continues {
                literal = None;
            } else if let Some(range) = literal_ranges.last_mut() {
                range.end = byte_offset + line_len;
            }
        }

        // Started a new block
        if !was_inside && is_inside {
            // Neither the label in front of an opening marker nor a blank line above
            // the first text is in the block.
            let below = line.trim().is_empty() || (is_marker && !is_block_open(line));
            block_start = Some(if below { next_line } else { byte_offset });
        }
        // Exited a block
        else if was_inside
            && !is_inside
            && let Some(start) = block_start.take()
        {
            ranges.push(ByteRange {
                start,
                end: byte_offset + line_len,
            });
        }

        byte_offset = next_line;
    }

    // Handle unclosed blocks at end of document
    if let Some(start) = block_start.filter(|&start| start < content.len()) {
        ranges.push(ByteRange {
            start,
            end: content.len(),
        });
    }

    PymdownBlocks {
        ranges,
        literal_ranges,
        fenced_ranges,
    }
}

/// Text the renderer shows as it is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Literal {
    /// An indented code sample.
    Code,
    RawHtml,
}

/// Check if a byte position is within a block. The ranges are in document order and do
/// not overlap.
pub fn is_within_block_ranges(ranges: &[ByteRange], position: usize) -> bool {
    let next = ranges.partition_point(|range| range.end <= position);
    ranges.get(next).is_some_and(|range| range.start <= position)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_block_open_detection() {
        // Valid block openings
        assert!(is_block_open("/// caption"));
        assert!(is_block_open("/// details | Summary"));
        assert!(is_block_open("/// admonition | Custom Title"));
        assert!(is_block_open("/// html | div"));
        assert!(is_block_open("/// figure-caption"));
        assert!(is_block_open("  /// caption")); // Indented

        // Invalid patterns
        assert!(!is_block_open("///")); // Just closing marker
        assert!(!is_block_open("///  ")); // Just closing with trailing space
        assert!(!is_block_open("Regular text"));
        assert!(!is_block_open("# Heading"));
        assert!(!is_block_open("```python")); // Code fence
        assert!(!is_block_open("// comment")); // Not enough slashes
    }

    #[test]
    fn test_block_close_detection() {
        assert!(is_block_close("///"));
        assert!(is_block_close("///  "));
        assert!(is_block_close("  ///"));
        assert!(is_block_close("    ///  "));
        assert!(is_block_close("///\r"));

        // Only spaces and tabs can surround a marker.
        for text in ["///\u{a0}", "\u{a0}///", "///\u{c}", "\u{a0}/// caption"] {
            assert!(!is_block_close(text) && !is_block_open(text), "{text:?}");
        }
        assert!(!is_block_close("/// caption"));
        assert!(!is_block_close("/// details | Summary"));
        assert!(!is_block_close("///caption")); // No space, but this matches opening
    }

    #[test]
    fn test_block_tracker() {
        let mut tracker = BlockTracker::new();

        // Enter a block
        assert!(tracker.process_line("/// caption"));
        assert!(tracker.is_inside_block());

        // Inside content
        assert!(tracker.process_line("This is content."));
        assert!(tracker.is_inside_block());

        // Exit the block
        assert!(!tracker.process_line("///"));
        assert!(!tracker.is_inside_block());
    }

    #[test]
    fn test_nested_blocks() {
        let mut tracker = BlockTracker::new();

        // Outer block
        assert!(tracker.process_line("/// details | Outer"));
        assert!(tracker.is_inside_block());

        // Inner block
        assert!(tracker.process_line("  /// caption"));
        assert!(tracker.is_inside_block());

        // Content
        assert!(tracker.process_line("    Content"));
        assert!(tracker.is_inside_block());

        // Close inner
        assert!(tracker.process_line("  ///"));
        assert!(tracker.is_inside_block());

        // Close outer
        assert!(!tracker.process_line("///"));
        assert!(!tracker.is_inside_block());
    }

    #[test]
    fn block_closes_on_its_own_slash_count() {
        assert!(is_block_open("//// details | Title"));
        assert!(is_block_close("  ///// "));
        assert!(!is_block_open("// comment"));
        assert!(!is_block_close("//"));

        let mut tracker = BlockTracker::new();
        for line in [
            "//// details | Outer",
            "/// caption",
            "Text",
            "///",
            "Still in the outer block",
            "/////",
        ] {
            assert!(tracker.process_line(line), "{line}");
        }
        assert!(!tracker.process_line("////"));

        // A marker indented deeper than the opening one does not close the block.
        assert!(tracker.process_line("/// details"));
        assert!(tracker.process_line("    ///"));
        assert!(!tracker.process_line("///"));

        // Either marker can sit up to three columns into the container.
        assert!(tracker.process_line("/// details"));
        assert!(!tracker.process_line("   ///"));

        // An outer closing marker ends the block left open inside it first.
        assert!(tracker.process_line("//// details | Outer"));
        assert!(tracker.process_line("/// caption"));
        assert!(tracker.process_line("////"));
        assert!(!tracker.process_line("////"));
    }

    #[test]
    fn markers_in_a_code_fence_are_code() {
        let content = "```rust\n/// details\n```\nText\n/// details\n```\n///\n```\nBody\n///\nAfter\n";
        let ranges = detect_block_ranges(content);
        assert_eq!(ranges.len(), 1);
        assert_eq!(
            &content[ranges[0].start..ranges[0].end],
            "/// details\n```\n///\n```\nBody\n///"
        );
    }

    /// The block type is followed by the end of the line or by `|`.
    #[test]
    fn other_text_after_the_slashes_opens_no_block() {
        for line in [
            "/// Doc comment",
            "////server/share/file",
            "/// details: x",
            "/// 1",
            "/// | T",
        ] {
            assert!(!is_block_open(line), "{line}");
        }
        for line in [
            "///details",
            "/// details ",
            "/// details|T",
            "/// details | a b | c",
            "/// details | T\r",
        ] {
            assert!(is_block_open(line), "{line}");
        }
    }

    /// A marker is read at the margin of its container. Farther in it belongs to
    /// an indented code sample.
    #[test]
    fn indented_markers_count_only_at_a_container_margin() {
        for content in [
            "Text\n\n    /// details\n    int a;\n\nAfter\n",
            "- item\n\n        /// details\n        int a;\n\nAfter\n",
            "!!! note\n\n        /// details\n        int a;\n\nAfter\n",
            "- item\n\nText\n\n    /// details\n\nAfter\n",
        ] {
            assert!(detect_block_ranges(content).is_empty(), "{content}");
        }
        for (before, indent) in [
            ("- item\n\n", "    "),
            ("1. item\n\n    - item\n\n", "        "),
            ("!!! note\n\n", "    "),
            ("=== \"Tab\"\n\n    !!! note\n\n", "        "),
            ("[^1]:\n    Note.\n\n", "    "),
            ("Term\n\n:   Definition\n\n", "    "),
            ("- item\n\n", "\t"),
        ] {
            let block = format!("{indent}/// details\n{indent}Text\n{indent}///");
            let content = format!("{before}{block}\n\nAfter\n");
            let ranges = detect_block_ranges(&content);
            assert_eq!(ranges.len(), 1, "{content}");
            assert_eq!(&content[ranges[0].start..ranges[0].end], block);
        }
    }

    /// A marker is read before headings and rules, and it ends its paragraph.
    #[test]
    fn a_marker_splits_the_text_around_it() {
        for underline in ["---", "===", "***"] {
            let content = format!(
                "- item\n\n    /// details | T\n    {underline}\n    Text\n    ///\n    {underline}\n\nAfter\n"
            );
            let ranges = detect_block_ranges(&content);
            assert_eq!(ranges.len(), 1, "{content}");
            assert_eq!(
                &content[ranges[0].start..ranges[0].end],
                format!("    /// details | T\n    {underline}\n    Text\n    ///")
            );
        }
        for container in ["- item", "!!! note"] {
            let content =
                format!("/// details | T\n{container}\n\n    /// caption\n    c\n    ///\n\nText\n///\n\nAfter\n");
            let ranges = detect_block_ranges(&content);
            assert_eq!(ranges.len(), 1, "{content}");
            assert!(content[ranges[0].end..].starts_with("\n\nAfter"), "{content}");

            let content = format!("/// details | T\n///\n{container}\n\n    /// caption\n    c\n    ///\n\nAfter\n");
            assert_eq!(detect_block_ranges(&content).len(), 2, "{content}");
        }
    }

    /// The HTML preprocessor takes raw HTML out before any block is read.
    #[test]
    fn markers_in_raw_html_are_html() {
        for content in [
            "<pre>\n//// details\n</pre>\n\nAfter\n",
            "<!--\n/// details\n-->\n\nAfter\n",
            "<div>\n\n/// details | T\n\n</div>\n\nAfter\n",
            "<div>\n\n- item\n</div>\n\n    /// details | T\n\nAfter\n",
        ] {
            assert!(detect_block_ranges(content).is_empty(), "{content}");
        }
        let content = "/// details | T\n<pre>\n///\n</pre>\nText\n///\n\nAfter\n";
        let ranges = detect_block_ranges(content);
        assert_eq!(ranges.len(), 1);
        assert!(content[ranges[0].end..].starts_with("\n\nAfter"));

        let content = "<div markdown>\n/// details | T\nText\n///\n</div>\n\nAfter\n";
        assert_eq!(detect_block_ranges(content).len(), 1);
    }

    /// An `html` block with raw or inline content reads no block inside it.
    #[test]
    fn an_opening_marker_in_literal_content_is_text() {
        for header in [
            "html | pre",
            "HTML|PRE.a#b",
            "html | p",
            "html | span[x=y]",
            "html | my-element",
            "html | div\n    markdown: raw\n",
            "html | div\n    attrs: {id: a}\n    markdown: 'inline'",
            "html | div\n    markdown: raw # literal",
            "html | div\n    {attrs: {id: a}, markdown: raw}",
            "html | div\n\tmarkdown: Raw",
        ] {
            let content = format!("//// {header}\n//// details | T\nText\n////\n\nAfter\n");
            let ranges = detect_block_ranges(&content);
            assert_eq!(ranges.len(), 1, "{content}");
            assert!(content[ranges[0].end..].starts_with("\n\nAfter"), "{content}");
        }
        for header in [
            "html | div",
            "html | Section.a#b[x=y]",
            "html | pre\n    markdown: block\n",
            "html | div\n\n    markdown: raw\n",
            "html | div\n    \n    markdown: raw\n",
            "details | pre",
        ] {
            let content = format!("//// {header}\n//// details | T\nText\n////\nMore\n////\n\nAfter\n");
            let ranges = detect_block_ranges(&content);
            assert_eq!(ranges.len(), 1, "{content}");
            assert!(content[ranges[0].end..].starts_with("\n\nAfter"), "{content}");
        }
    }

    /// Only its own closing marker ends a block with literal content.
    #[test]
    fn a_closing_marker_in_literal_content_is_text() {
        let content = "//// details | T\n\n/// html | pre\n\nOne\n\n////\n\nTwo\n\n///\n\n////\n\nAfter\n";
        let ranges = detect_block_ranges(content);
        assert_eq!(ranges.len(), 1);
        assert!(content[ranges[0].end..].starts_with("\n\nAfter"));

        let content = content.replace("/// html | pre", "/// html | div");
        let ranges = detect_block_ranges(&content);
        assert!(content[ranges[0].end..].starts_with("\n\nAfter"));
    }

    /// An outer block looks for its closing marker only in the paragraph that
    /// opened a block inside it. What ends there is the innermost block.
    #[test]
    fn an_outer_closing_marker_counts_only_in_the_opening_paragraph() {
        for content in [
            // A paragraph of its own: text in the inner block
            "/// details | O\n\n//// details | I\n\nx\n\n ///\n\n///\n\ny\n\n////\n\n///\n\nAfter\n",
            // The same paragraph: ends the inner block, and the outer one goes on
            "/// details | O\n//// details | I\nx\n///\ny\n////\nz\n\n///\n\nAfter\n",
            "/// details | O\n\n//// details | I\nx\n///\n\nin\n\n////\n\n///\n\nAfter\n",
            "/// details | O\n//// html | pre\nx\n///\n\ny\n\n///\n\nAfter\n",
            "/// details | A\n//// details | B\n///// details | C\nx\n///\n\ny\n\n////\n\nz\n\n///\n\nAfter\n",
            // Only once in that paragraph
            "/// details | A\n//// details | B\n///// details | C\nx\n///\n///\n///\n\ny\n\n////\n\n///\n\nAfter\n",
            // A blank line in a code sample does not end the paragraph
            "/// details | O\n//// details | I\n```\na\n\nb\n```\nx\n///\n\ny\n\n///\n\nAfter\n",
            // Raw HTML does
            "/// details | O\n//// details | I\nx\n<div>\nb\n</div>\n///\n\n///\n\ny\n\n////\n\n///\n\nAfter\n",
        ] {
            let ranges = detect_block_ranges(content);
            assert_eq!(ranges.len(), 1, "{content}");
            assert_eq!(&content[ranges[0].end..], "\n\nAfter\n", "{content}");
        }
    }

    /// Tabs in the indentation of an option reach the next multiple of four.
    #[test]
    fn options_can_be_indented_with_tabs() {
        assert_eq!(get_block_indent("   \t x"), 5);
        assert_eq!(get_block_indent("\t \tx"), 8);
        for option in ["   \t x", "    \tmarkdown: raw", "\t   \tmarkdown: raw"] {
            let content = format!("- item\n\n    /// html | figure\n{option}\n    ///\n\nAfter\n");
            let ranges = detect_block_ranges(&content);
            assert_eq!(ranges.len(), 1, "{content}");
            assert_eq!(&content[ranges[0].end..], "\n\nAfter\n", "{content}");
        }
        for option in ["    \tmarkdown: raw", "\t   \tmarkdown: raw"] {
            let below = [option];
            assert!(has_literal_content(" html | figure", 4, below), "{option:?}");
        }
    }

    /// Every option SuperFences knows makes a fence, so its closing fence does not
    /// open another one that would hide the block below.
    #[test]
    fn a_fence_with_a_title_mode_ends_at_its_closing_fence() {
        for option in ["title_mode=\"text\"", "title_mode='html'", "title_mode"] {
            let content = format!(
                "```rust title=\"example.rs\" {option}\nfn a() {{}}\n```\n\n/// html | pre\ntext\n///\n\n```\ncode\n```\n"
            );
            let ranges = detect_block_ranges(&content);
            assert_eq!(ranges.len(), 1, "{content}");
            assert_eq!(&content[ranges[0].start..ranges[0].end], "/// html | pre\ntext\n///");
        }
    }

    /// A footnote's body is read on its own once each line has lost one level.
    #[test]
    fn a_footnote_holds_blocks() {
        for content in [
            "[^a]:\n    /// html | pre\n    # Text\n    ///\n\nAfter\n",
            "  [^a]:\n    /// html | pre\n    # Text\n    ///\n\nAfter\n",
            "[^a]: Note\n\n    /// html | pre\n    # Text\n    ///\n\nAfter\n",
            "[^a]: Note\n    /// html | pre\n    # Text\n    ///\n\nAfter\n",
            "Text\n[^a]: Note\n[^b]:\n    /// html | pre\n    # Text\n    ///\n\nAfter\n",
            "[^a]:\n    - item\n\n        /// html | pre\n        # Text\n        ///\n\nAfter\n",
            "- item\n\n    [^a]:\n        /// html | pre\n        # Text\n        ///\n\nAfter\n",
        ] {
            let ranges = detect_block_ranges(content);
            assert_eq!(ranges.len(), 1, "{content}");
            assert!(
                content[ranges[0].start..].trim_start().starts_with("/// html"),
                "{content}"
            );
            assert!(content[ranges[0].end..].starts_with("\n\nAfter"), "{content}");
        }
        for content in [
            "[^a]: Note\n\n        /// details\n        ///\n",
            "[^a]: Note\n\nText\n\n    /// details\n    ///\n",
            "    [^a]: Note\n\n    /// details\n    ///\n",
        ] {
            assert!(detect_block_ranges(content).is_empty(), "{content}");
        }
    }

    /// A closing marker with no block to close is part of the paragraph around it,
    /// so the list item it is in goes on and holds the block below.
    #[test]
    fn a_closing_marker_without_a_block_is_text() {
        for before in ["", "/// note\nText\n///\n\n"] {
            let content = format!("{before}- list\n///\n\n    /// html | pre\n    a\n\n#Text\n\n///\n\nAfter\n");
            let ranges = detect_block_ranges(&content);
            let last = ranges.last().unwrap();
            assert!(content[last.start..].starts_with("    /// html"), "{content}");
            assert!(content[last.end..].starts_with("\n\nAfter"), "{content}");
        }
    }

    /// The line with the label is part of the container, so the block starts
    /// below it. Markers in its literal content are text.
    #[test]
    fn a_block_opened_on_a_label_line_holds_the_lines_below() {
        let body = "    a\n\n    //// details\n    ///";
        for label in ["x[^a]\n\n[^a]:", "Term\n:  ", "-", "1.", "- -"] {
            let body = match label {
                "- -" => body.replace("    ", "        "),
                // In a definition the indented marker is text as well.
                "Term\n:  " => format!("{body}\n\n///"),
                _ => body.to_owned(),
            };
            let content = format!("{label} /// html | pre\n{body}\n\nAfter\n");
            let ranges = detect_block_ranges(&content);
            assert_eq!(ranges.len(), 1, "{content}");
            assert_eq!(&content[ranges[0].start..ranges[0].end], body, "{content}");
        }
        for text in [
            "- [ ] /// html | pre",
            "> /// html | pre\n> a\n> ///\n",
            "a /// html | pre",
            "- a /// html | pre",
        ] {
            let content = format!("{text}\n    a\n\nAfter\n");
            assert!(detect_block_ranges(&content).is_empty(), "{content}");
        }
        for end in ["[^a]: /// details", "[^a]: /// details\n"] {
            let ranges = detect_block_ranges(end);
            assert!(ranges.iter().all(|range| range.start == end.len()), "{end}");
        }
    }

    /// A closing marker counts at the margin of its own container. One in a list
    /// that is literal content is deeper than the block and closes nothing.
    #[test]
    fn a_deeper_marker_in_literal_content_leaves_the_block_open() {
        for item in ["    - item\n\n        ///\n", "    - item\n        ///\n"] {
            let content = format!("- Item.\n\n    /// html | pre\n{item}    ///\n\nAfter\n\n/// details\n///\n");
            let found: Vec<&str> = detect_block_ranges(&content)
                .iter()
                .map(|range| content[range.start..range.end].trim_start())
                .collect();
            let block = format!("/// html | pre\n{item}    ///");
            assert_eq!(found, [block.as_str(), "/// details\n///"], "{content}");
        }
    }

    /// Footnotes are read after the rest of the document, each on its own. A block
    /// left open in one ends with it, and a marker in one closes no block around it.
    #[test]
    fn a_footnote_neither_leaves_a_block_open_nor_closes_one_around_it() {
        let block = "/// details\nb\n///";
        for (note, inside) in [
            ("[^a]: /// html | pre\n    a\n\n", "    a\n"),
            ("[^a]:\n    /// html | pre\n    a\n\n", "    /// html | pre\n    a\n"),
            (
                "[^a]:\n    /// html | pre\n\n    ```\n    a\n\n    ```\n\n",
                "    /// html | pre\n\n    ```\n    a\n\n    ```\n",
            ),
        ] {
            let content = format!("x[^a]\n\n{note}{block}\n\nAfter\n");
            let found: Vec<&str> = detect_block_ranges(&content)
                .iter()
                .map(|range| &content[range.start..range.end])
                .collect();
            assert_eq!(found, [inside, block], "{content}");
        }

        let block = "//// details\n[^a]: Note\n\n    ////\n\nb\n////";
        let content = format!("{block}\n\nAfter\n");
        let ranges = detect_block_ranges(&content);
        assert_eq!(ranges.len(), 1);
        assert_eq!(&content[ranges[0].start..ranges[0].end], block);
    }

    /// The renderer reads all footnotes into one element, so a block left open in one
    /// goes on in the next, wherever that is, until a marker closes it.
    #[test]
    fn a_block_left_open_in_a_footnote_goes_on_in_the_next() {
        let open = "[^a]:\n    /// html | pre\n    a\n\n";
        for (notes, text, goes_on) in [
            (format!("{open}[^b]: Text\n"), "[^b]: Text", true),
            (format!("{open}[^b]:\n    Text\n"), "Text", true),
            (format!("{open}Between\n\n[^b]: Text\n"), "[^b]: Text", true),
            (format!("{open}Between\n\n[^b]: Text\n"), "Between", false),
            (format!("{open}[^b]: b\n\n    ///\n\n    Text\n"), "Text", false),
            (format!("{open}[^b]: b\n\n    ///\n\n[^c]: Text\n"), "[^c]: Text", false),
            // One left open in a list of the note ends there.
            (
                "[^a]:\n    - /// html | pre\n      a\n\n[^b]: Text\n".to_string(),
                "[^b]: Text",
                false,
            ),
        ] {
            let content = format!("x[^a] y[^b] z[^c]\n\n{notes}\nAfter\n");
            let blocks = detect_block_ranges(&content);
            let is_inside = |text| is_within_block_ranges(&blocks, content.find(text).unwrap());
            assert_eq!(is_inside(text), goes_on, "{text} in {content}");
            assert!(!is_inside("After"), "{content}");
        }
    }

    /// The renderer reads an HTML element with Markdown on its own. What a block took
    /// in it no longer keeps the block open once the element is closed.
    #[test]
    fn a_new_element_below_a_closed_one_ends_a_block_left_open_in_it() {
        let item = "- /// html | pre\n  Body\n";
        let direct = "/// html | pre\n\nBody\n";
        let took = "- /// html | pre\n  Body\n\nText\n";
        let note = "!!! note\n    c\n";
        let div = "<div markdown>\nc\n</div>\n";
        let element = |inner: &str| format!("<div markdown>\n\n{inner}</div>\n");
        for (content, goes_on) in [
            (format!("{}\n{note}", element(item)), false),
            (format!("{}\n{note}", element(took)), false),
            (format!("{}\n{note}", element(direct)), false),
            (format!("{}\n{div}", element(took)), false),
            (format!("{}\n{div}", element(direct)), false),
            (format!("{}{div}", element(took)), false),
            (format!("{}{div}", element(direct)), false),
            (format!("{}\n{note}", element(&element(took))), false),
            // Text goes into the block, and so does what is below that text.
            (format!("{}\nText\n", element(took)), true),
            (format!("{}\nText\n\n{note}", element(direct)), true),
            // Text the block took around the element still counts below it.
            (format!("{took}\n{}\n{note}", element("x\n\n")), true),
            (format!("{direct}\n{}\n{note}", element("x\n\n")), true),
        ] {
            let content = format!("{content}\nAfter\n");
            let ranges = detect_block_ranges(&content);
            let after = content.find("After").unwrap();
            assert_eq!(is_within_block_ranges(&ranges, after), goes_on, "{content}");
        }
    }

    /// An open block takes a line that is almost the header of an admonition as text.
    #[test]
    fn only_a_header_the_renderer_accepts_ends_a_block_left_open_above_it() {
        for (header, goes_on) in [
            ("!!! note", false),
            ("!!!note", false),
            ("!!! note inline end \"T\"", false),
            ("??? note \"T\"", false),
            ("???+ note", false),
            ("??? \"T\"", false),
            ("??? what is this?", true),
            ("??? note T.", true),
            ("!!! what, no", true),
            ("!!! note \"T\" x", true),
            ("!!! \"T\"", true),
        ] {
            let content = format!("- Item.\n\n    /// html | pre\n\n{header}\n\nAfter\n");
            let ranges = detect_block_ranges(&content);
            let after = content.find("After").unwrap();
            assert_eq!(is_within_block_ranges(&ranges, after), goes_on, "{content}");
        }
    }

    /// The range of a block that a footnote ends stops above the line below the note.
    #[test]
    fn a_block_ended_by_its_footnote_stops_above_the_next_line() {
        let content = "x[^a]\n\n[^a]:\n    /// html | pre\n    a\n<!-- note -->\n\nAfter\n";
        let ranges = detect_block_ranges(content);
        assert_eq!(ranges.len(), 1);
        assert_eq!(&content[ranges[0].start..ranges[0].end], "    /// html | pre\n    a\n");
    }

    /// The renderer sets an element with a `markdown` attribute apart before it reads
    /// the blocks around it, so a marker in the element is text of a literal block.
    #[test]
    fn a_marker_in_an_element_leaves_the_literal_block_around_it_open() {
        let block = |inner: &str| format!("/// html | pre\n{inner}\n\nOther\n\n///");
        for (before, block) in [
            ("", block("<div markdown>\n///\n</div>")),
            ("", block("\n<div markdown>\n/// details\n///\n</div>")),
            ("", block("<p markdown>\n///\n</p>")),
            ("", block("<div markdown>\n<section markdown>\n</section>\n///\n</div>")),
            ("<div markdown>\n", block("<section markdown>\n///\n</section>")),
            // The element of the block ends before its closing marker.
            (
                "<div markdown>\n",
                "/// html | pre\na\n</div>\n\nOther\n\n///".to_string(),
            ),
        ] {
            // An indented marker below makes the container model read the document.
            for after in ["", "Text\n\n    /// sample\n"] {
                let content = format!("{before}{block}\n\nAfter\n\n{after}");
                let found: Vec<_> = detect_block_ranges(&content)
                    .iter()
                    .map(|range| &content[range.start..range.end])
                    .collect();
                assert_eq!(found, [block.as_str()], "{content:?}");
            }
        }
    }

    /// A closing tag at the end of its line ends the paragraph, so a list can start
    /// right below it and hold a block. Below other text it is part of the paragraph.
    #[test]
    fn a_list_below_the_closing_tag_of_an_element_holds_a_block() {
        let block = "    /// html | pre\n    First\n\nAfter\n\n///";
        for (above, found) in [
            ("<div markdown>\nText\n</div>\n", vec![block]),
            ("<div markdown>\nText</div>\n", vec![block]),
            ("<div markdown>\n<section markdown>\nText\n</section>\n", vec![block]),
            ("<div markdown>\nText\n</div> tail\n", vec![]),
        ] {
            let content = format!("{above}- Item\n\n{block}\n\nEnd\n");
            let ranges = detect_block_ranges(&content);
            let ranges: Vec<_> = ranges.iter().map(|range| &content[range.start..range.end]).collect();
            assert_eq!(ranges, found, "{content:?}");
        }
    }

    /// The content of an element is read on its own, so a marker in it does not close
    /// a block around the element.
    #[test]
    fn a_marker_in_an_element_does_not_close_the_block_around_it() {
        for marker in ["///", "  ///"] {
            let block = format!("/// details\n\n<div markdown>\n{marker}\n</div>\n\nOne. Two.\n\n///");
            let content = format!("{block}\n\nEnd\n");
            let ranges = detect_block_ranges(&content);
            let ranges: Vec<_> = ranges.iter().map(|range| &content[range.start..range.end]).collect();
            assert_eq!(ranges, [block], "{content:?}");
        }
    }

    /// A closing marker in front of the closing tag of an element ends its block.
    #[test]
    fn a_marker_in_front_of_a_closing_tag_closes_a_block() {
        for (slashes, after) in [("///", ""), ("////", ""), ("////", " "), ("////", "\t ")] {
            let block = format!("{slashes} details\nBody\n{slashes}</div>{after}");
            let content = format!("<div markdown>\n{block}\n\n#Outside\n");
            let ranges = detect_block_ranges(&content);
            let ranges: Vec<_> = ranges.iter().map(|range| &content[range.start..range.end]).collect();
            assert_eq!(ranges, [block], "{content:?}");
        }
    }

    /// A block marker in front of the closing tag of an element is still a marker.
    #[test]
    fn a_marker_in_front_of_a_closing_tag_opens_a_block() {
        for tag in ["</div>", " </div>", "</section></div>"] {
            let open = if tag.contains("section") {
                "<section markdown>\n"
            } else {
                ""
            };
            let block = format!("/// html | pre{tag}\n\nOne. Two.\n\n///");
            let content = format!("<div markdown>\n{open}{block}\n\n    /// example\n");
            let ranges = detect_block_ranges(&content);
            let ranges: Vec<_> = ranges.iter().map(|range| &content[range.start..range.end]).collect();
            assert_eq!(ranges, [block], "{content:?}");
        }
    }

    /// A literal block left open in an admonition takes the text below it as written,
    /// with its indentation. That ends with the block: a later one is read as usual.
    #[test]
    fn text_is_taken_as_written_until_the_literal_block_that_takes_it_closes() {
        for (content, expected) in [
            (
                "!!! note\n\n    /// html | pre\n\n/// details\n\n    ///\n\nOne. Two.\n\n///\n\nEnd\n",
                vec!["    /// html | pre\n\n/// details\n\n    ///\n\nOne. Two.\n\n///"],
            ),
            (
                "/// html | pre\na\n\n///\n\n- Item\n\n    /// html | pre\n    b\n\n    ///\n\n#Bad\n",
                vec!["/// html | pre\na\n\n///", "    /// html | pre\n    b\n\n    ///"],
            ),
        ] {
            let ranges = detect_block_ranges(content);
            let ranges: Vec<_> = ranges.iter().map(|range| &content[range.start..range.end]).collect();
            assert_eq!(ranges, expected, "{content}");
        }
    }

    /// Details can have only a title, and hold a block then as well.
    #[test]
    fn details_with_only_a_title_hold_a_block() {
        let block = "    /// html | pre\n    One. Two.\n    ///";
        for (header, is_container) in [
            ("??? \"Title\"", true),
            ("???+ \"Title\"", true),
            ("???+ note", true),
            ("???+ \"Title", false),
            ("!!! \"Title\"", false),
        ] {
            let content = format!("{header}\n{block}\n\nEnd\n");
            let ranges = detect_block_ranges(&content);
            let ranges: Vec<_> = ranges.iter().map(|range| &content[range.start..range.end]).collect();
            let expected = if is_container { vec![block] } else { vec![] };
            assert_eq!(ranges, expected, "{content}");
        }
    }

    /// Without its argument an `html` or `tab` block is text. Other blocks need none.
    #[test]
    fn a_block_that_needs_an_argument_is_text_without_one() {
        for header in ["html", "tab", "HTML", "html |", "tab | "] {
            assert!(!is_block_open(&format!("/// {header}")), "{header}");
            for content in [
                format!("/// {header}\ntext\n///\n"),
                format!("- /// {header}\n\n#Bad\n"),
            ] {
                assert!(detect_block_ranges(&content).is_empty(), "{content}");
            }
        }
        for header in [
            "html | div",
            "html|div",
            "tab | A",
            "details",
            "details |",
            "tabs",
            "my-html",
        ] {
            assert!(is_block_open(&format!("/// {header}")), "{header}");
        }
    }

    /// A no-break space is text, so the outer closing marker is in the paragraph
    /// that opened the inner block.
    #[test]
    fn a_line_with_a_no_break_space_is_part_of_the_paragraph() {
        let block = "/// details\n//// html | pre\n\u{a0}\n///\n///";
        for after in ["", "Text\n\n    /// sample\n"] {
            let content = format!("{block}\n\nAfter\n\n{after}");
            let ranges = detect_block_ranges(&content);
            assert_eq!(ranges.len(), 1, "{content:?}");
            assert_eq!(&content[ranges[0].start..ranges[0].end], block, "{content:?}");
        }
    }

    /// Ranges are offsets into the source, whatever ends its lines.
    #[test]
    fn ranges_cover_the_same_text_with_crlf_line_endings() {
        for block in [
            "/// details\na\n///\n\nText\n",
            "- /// html | pre\n  a\n  ///\n\nText\n",
            "- /// html | pre\n  a\n",
            "- /// html | pre\n  a\n- b\n",
            "    /// sample\n    a\n\nText\n",
        ] {
            let unix = format!("{}{block}", "Text\n\n".repeat(20));
            let windows = unix.replace('\n', "\r\n");
            let texts = |content: &str| {
                let blocks = detect_blocks(content);
                [blocks.ranges, blocks.literal_ranges].map(|ranges| {
                    let text = |range: &ByteRange| content[range.start..range.end].replace("\r\n", "\n");
                    ranges.iter().map(text).collect::<Vec<_>>()
                })
            };
            assert!(texts(&unix).iter().any(|found| !found.is_empty()), "{unix:?}");
            assert_eq!(texts(&windows), texts(&unix), "{unix:?}");
        }
    }

    /// A block that closes in a footnote leaves the block around the note open.
    #[test]
    fn a_block_in_a_footnote_leaves_the_one_around_it_open() {
        let block = "//// details\n[^a]:\n    /// html | pre\n    a\n    ///\n\nb\n////";
        let content = format!("{block}\n\nAfter\n");
        let ranges = detect_block_ranges(&content);
        assert_eq!(ranges.len(), 1);
        assert_eq!(&content[ranges[0].start..ranges[0].end], block);
    }

    /// The lines of a quoted block have a quote marker, so the ranges leave it out.
    /// It stays left out when a marker elsewhere needs the list model.
    #[test]
    fn a_quoted_block_has_no_range_next_to_a_block_in_a_list() {
        let block = "    /// details\n    b\n    ///";
        let content = format!("> /// details\n> a\n> ///\n\nText\n\n- Item\n\n{block}\n");
        let ranges = detect_block_ranges(&content);
        assert_eq!(ranges.len(), 1);
        assert_eq!(&content[ranges[0].start..ranges[0].end], block);
    }

    /// A block in a quote that is not closed there takes the text below the quote.
    #[test]
    fn a_block_left_open_in_a_quote_takes_the_text_below() {
        for quote in ["> /// html | pre\n> a\n", "> > /// html | pre\n> > a\n>\n> b\n"] {
            let below = "/// details\nb\n///";
            let content = format!("{quote}\n{below}\n\n    /// sample\n");
            let ranges = detect_block_ranges(&content);
            assert_eq!(ranges.len(), 1, "{content}");
            assert_eq!(&content[ranges[0].start..ranges[0].end], below, "{content}");
        }
    }

    /// The renderer hands the paragraphs below a marker to its block before it looks
    /// for admonitions. In a list item it reads each of them on its own, so there the
    /// admonition comes first. A marker in one does not close the block either way.
    #[test]
    fn an_admonition_in_literal_content_closes_no_block() {
        for margin in ["", "    "] {
            let item = if margin.is_empty() { "" } else { "- Item\n\n" };
            let block =
                format!("{margin}/// html | pre\n\n{margin}!!! note\n{margin}    ///\n\n{margin}a\n\n{margin}///");
            let content = format!("{item}{block}\n\nAfter\n\n- b\n\n    /// details\n    ///\n");
            let ranges = detect_block_ranges(&content);
            assert_eq!(ranges.len(), 2, "{content}");
            assert_eq!(&content[ranges[0].start..ranges[0].end], block, "{content}");
        }
    }

    /// Definitions are looked for after blocks are, so an indented marker below a blank
    /// line is text of a literal block in a definition. List items come first.
    #[test]
    fn an_indented_marker_in_literal_content_of_a_definition_is_text() {
        for close in ["    ///", "      ///"] {
            let block = format!("/// html | pre\n    a\n\n{close}");
            let text = "\n\nb\n\n///";
            let content = format!("Term\n:   Definition\n\n    {block}{text}\n\nAfter\n");
            let ranges = detect_block_ranges(&content);
            assert_eq!(ranges.len(), 1, "{content}");
            assert_eq!(
                content[ranges[0].start..ranges[0].end].trim_start(),
                format!("{block}{text}")
            );

            let content = format!("- Item\n\n    {block}\n\nAfter\n");
            let ranges = detect_block_ranges(&content);
            assert_eq!(ranges.len(), 1, "{content}");
            assert_eq!(content[ranges[0].start..ranges[0].end].trim_start(), block);
        }
    }

    /// The indented line below a marker goes through the indent processors. The
    /// renderer reads this item as text, not as a code sample.
    #[test]
    fn an_indented_line_below_a_marker_in_an_item_is_not_split_off() {
        let content = "- /// details\n    ///\n///\n        /// details\n\nText\n";
        assert!(detect_blocks(content).literal_ranges.is_empty());
    }

    /// The marker of an item that opens a block is not part of the block left open
    /// in the item above.
    #[test]
    fn a_block_left_open_ends_above_an_item_that_opens_the_next_one() {
        let content = "- /// details | A\n  a\n+ /// details | B\n  b\n  ///\n\nText\n";
        let blocks: Vec<_> = detect_block_ranges(content)
            .iter()
            .map(|range| &content[range.start..range.end])
            .collect();
        assert_eq!(blocks, ["  a\n", "  b\n  ///"]);
    }

    /// A block left open in a quote takes the text below the quote.
    #[test]
    fn a_block_left_open_in_a_quote_goes_on_below_it() {
        for quote in [
            "> /// html | pre\n> a\n",
            "> - /// html | pre\n>   a\n",
            "- > /// html | pre\n  > a\n",
        ] {
            let content = format!("{quote}\n/// Example text\nb\n\n///\n\nText\n");
            let ranges = detect_block_ranges(&content);
            assert_eq!(ranges.len(), 1, "{content}");
            assert!(
                ranges[0].start <= content.find("/// Example text").unwrap(),
                "{content}"
            );
            assert_eq!(ranges[0].end, content.find("\n\nText").unwrap(), "{content}");
        }
    }

    /// A block that is closed in a quote leaves the text below it in the block around the
    /// quote.
    #[test]
    fn a_block_closed_in_a_quote_does_not_end_the_block_around_the_quote() {
        let content = "> Text\n//// tab | T\n> /// details\n> a\n> ///\nAlpha\n////\n\nText\n";
        let ranges = detect_block_ranges(content);
        let text = content.find("Alpha").unwrap();
        assert!(
            ranges.iter().any(|range| range.start <= text && text < range.end),
            "{ranges:?}"
        );
    }

    /// Reading a marker does not copy the lines below it.
    #[test]
    fn successive_blocks_have_linear_complexity() {
        let time = |block: &str, count: usize| {
            let blocks = block.repeat(count);
            let content = format!("//// details\n{blocks}////\n\nText\n\n    /// sample\n");
            (0..3)
                .map(|_| {
                    let start = std::time::Instant::now();
                    assert_eq!(detect_block_ranges(&content).len(), 1);
                    start.elapsed()
                })
                .min()
                .unwrap()
        };
        for block in ["/// details\na\n///\n", "/// details\n    type: warning\na\n///\n"] {
            let (small, large) = (time(block, 2_000), time(block, 16_000));
            assert!(
                large < small * 24,
                "8 times {block:?} took {large:?} instead of {small:?}"
            );
        }
    }

    /// A closing tag does not read the rest of its line, so elements on one long line
    /// are not slower than on lines of their own.
    #[test]
    fn html_elements_on_one_line_have_linear_complexity() {
        let time = |count: usize| {
            let (elements, text) = ("<div>x</div>".repeat(count), "x".repeat(100 * count));
            let content = format!("{elements}{text}\n\n/// details\na\n///\n");
            (0..3)
                .map(|_| {
                    let start = std::time::Instant::now();
                    assert_eq!(detect_block_ranges(&content).len(), 1);
                    start.elapsed()
                })
                .min()
                .unwrap()
        };
        let (small, large) = (time(2_000), time(16_000));
        assert!(
            large < small * 24,
            "8 times the elements took {large:?} instead of {small:?}"
        );
    }

    /// A closing marker does not visit the blocks around its own, whether it closes one
    /// or is text.
    #[test]
    fn nested_blocks_in_a_paragraph_have_linear_complexity() {
        let time = |marker: &str, count: usize| {
            let content = format!("{}{}", "/// details\n".repeat(count), marker.repeat(count));
            (0..3)
                .map(|_| {
                    let start = std::time::Instant::now();
                    assert_eq!(detect_block_ranges(&content).len(), 1);
                    start.elapsed()
                })
                .min()
                .unwrap()
        };
        for marker in ["///\n", "////\n"] {
            let (small, large) = (time(marker, 4_000), time(marker, 32_000));
            assert!(
                large < small * 24,
                "8 times the blocks took {large:?} instead of {small:?} with {marker:?}"
            );
        }
    }

    /// Text at the margin goes on in a block left open in a list item. From there on
    /// the renderer hands every line to the block as it is written, so a marker has to
    /// sit at the margin of the document to close it.
    #[test]
    fn a_block_that_goes_on_below_its_item_closes_at_the_margin() {
        for (first, indented, closed) in [
            ("more\n\n", "      ///", false),
            ("more\n\n", "    ///", false),
            ("more\n\n", "  ///", true),
            ("", "      ///", true),
            ("", "    ///", true),
        ] {
            let content =
                format!("- Item\n\n    /// html | pre\n    text\n\n{first}{indented}\n\nProbe\n\n///\n\nEnd\n");
            let ranges = detect_block_ranges(&content);
            assert_eq!(ranges.len(), 1, "{content}");
            let below = &content[ranges[0].end..];
            assert_eq!(below.contains("Probe"), closed, "{content}");
            assert!(below.contains("End"), "{content}");
        }
    }

    /// An element right below a list ends a block left open in it, as the renderer looks
    /// for one only in the last element. In a paragraph of its own a heading or a rule is
    /// part of the block, and an admonition is not.
    /// Within an outer block a heading or a rule leaves both open, and an admonition ends
    /// both.
    #[test]
    fn an_element_right_below_a_list_ends_a_block_left_open_in_it() {
        for next in ["# Heading\n", "---\n", "!!! note\n    Text\n"] {
            let list = "- /// details | Example\n  First\n";
            let content = format!("{list}{next}\nAfter\n");
            let ranges = detect_block_ranges(&content);
            assert_eq!(ranges[0].end, list.len(), "{content}");
            assert!(
                ranges.last().unwrap().end <= content.find("After").unwrap(),
                "{content}"
            );

            let content = format!("{list}\n{next}\nAfter\n");
            let ranges = detect_block_ranges(&content);
            let end = if next.starts_with("!!!") {
                content.find(next).unwrap()
            } else {
                content.len()
            };
            assert_eq!(ranges[0].end, end, "{content}");

            let outer = format!("//// details\n{list}");
            let content = format!("{outer}{next}\nAfter\n");
            let ranges = detect_block_ranges(&content);
            let end = if next.starts_with("!!!") {
                outer.len()
            } else {
                content.len()
            };
            assert_eq!(ranges.last().unwrap().end, end, "{content}");
        }
    }

    /// An admonition next to a list ends a block left open in it, but not one that has
    /// taken text next to the list, which takes everything below that text too. A block
    /// around the list goes on.
    #[test]
    fn an_admonition_below_a_list_is_in_a_block_that_took_text_there() {
        let list = "- /// details | Example\n  First\n\n";
        let note = "!!! note\n    Text\n\n";
        let nested = "    !!! note\n        Text\n\n";
        for (content, goes_on) in [
            (format!("{list}{note}"), false),
            (format!("{list}{note}{note}"), false),
            (format!("{list}Text\n{note}"), false),
            (format!("{list}Text\n\n{note}"), true),
            (format!("{list}Text\n\n{note}{nested}"), true),
            (format!("{list}{nested}Text\n\n{note}"), true),
            (format!("//// details\n\n{list}{note}"), true),
            (format!("//// details\n\n!!! note\n\n    /// details\n\n{note}"), true),
        ] {
            let content = format!("{content}After\n");
            let after = content.find("After").unwrap();
            let is_inside = detect_block_ranges(&content)
                .iter()
                .any(|range| range.start <= after && after < range.end);
            assert_eq!(is_inside, goes_on, "{content}");
        }
    }

    /// A content tab ends a block left open in an admonition or a list item above it. A line
    /// without a quoted label is no tab, so the block takes it.
    #[test]
    fn only_a_tab_with_a_quoted_label_ends_a_block_left_open_above_it() {
        for container in ["!!! note\n\n", "- Item\n\n"] {
            for (line, goes_on) in [
                ("=== \"Tab\"", false),
                ("===! \"Tab\"", false),
                ("=== plain text", true),
                ("=== \"Tab\" more", true),
            ] {
                let content = format!("{container}    /// html | pre\n\n{line}\n\nAfter\n\n///\n");
                let after = content.find("After").unwrap();
                let is_inside = detect_block_ranges(&content)
                    .iter()
                    .any(|range| range.start <= after && after < range.end);
                assert_eq!(is_inside, goes_on, "{content}");
            }
        }
    }

    /// The same for an HTML element that holds Markdown and for any element directly in
    /// one. Raw HTML elsewhere is text of a paragraph, which the block takes.
    #[test]
    fn an_html_element_of_its_own_below_a_list_ends_a_block_left_open_in_it() {
        let list = "- /// details | Example\n\n    First\n\n";
        for (before, element, goes_on) in [
            ("", "<div markdown>\nText\n</div>\n", false),
            ("", "<div markdown=\"1\">\nText\n</div>\n", false),
            ("", "<div markdown=\"span\">\nText\n</div>\n", false),
            ("", "<p markdown>Text</p>\n", false),
            ("", "<div>\nText\n</div>\n", true),
            ("", "<div markdown=\"0\">\nText\n</div>\n", true),
            ("", "<div><div markdown>Text</div></div>\n", true),
            ("", "<hr markdown>\n", true),
            ("", "<span markdown>Text</span>\n", true),
            ("<div markdown>\n\n", "<div>\nText\n</div>\n", false),
            ("<div markdown>\n\n", "<pre>\nText\n</pre>\n", false),
            ("<div markdown>\n\n", "<script>\nText\n</script>\n", false),
            ("<div markdown>\n\n", "<hr>\n", true),
            ("//// details\n\n", "<div markdown>\nText\n</div>\n", true),
        ] {
            for (text, takes_text) in [("", false), ("Taken\n\n", true)] {
                let content = format!("{before}{list}{text}{element}\nAfter\n");
                let after = content.find("After").unwrap();
                let is_inside = detect_block_ranges(&content)
                    .iter()
                    .any(|range| range.start <= after && after < range.end);
                assert_eq!(is_inside, goes_on || takes_text, "{content}");
            }
        }
    }

    /// Successive headings, definitions and quoted blocks do not visit the lines below
    /// or the blocks above each of them.
    #[test]
    fn successive_containers_have_linear_complexity() {
        let time = |above: &str, lines: &str, count: usize| {
            let content = format!("{above}{}\n    /// sample\n", lines.repeat(count));
            (0..3)
                .map(|_| {
                    let start = std::time::Instant::now();
                    detect_block_ranges(&content);
                    start.elapsed()
                })
                .min()
                .unwrap()
        };
        for (above, lines) in [
            ("", "# Title\n"),
            ("", "# Title\n- Item\n"),
            ("", "# Title\n    /// sample\n"),
            ("", "---\n    code\n"),
            ("", "Term\n: Definition\n"),
            ("- /// details\n\n", ": /// details\n"),
            ("", "> /// details\n"),
        ] {
            let (small, large) = (time(above, lines, 500), time(above, lines, 4_000));
            assert!(
                large < small * 24,
                "8 times {lines:?} took {large:?} instead of {small:?}"
            );
        }
    }

    /// The search for markers goes on where it ended in the same container, and still
    /// finds one that has lost its indentation or follows a block that ended.
    #[test]
    fn a_marker_below_headings_and_definitions_is_found() {
        for (above, indent) in [
            ("# One\n# Two\n", ""),
            ("# One\nText\n# Two\n", ""),
            ("Term\n: One\n: Two\n\n", ""),
            ("- # One\n    # Two\n\n", "    "),
            ("- /// details\n    Left open\n# One\n# Two\n", ""),
        ] {
            let content = format!("{above}{indent}/// details\n{indent}Text\n{indent}///\n\nAfter\n");
            let ranges = detect_block_ranges(&content);
            let last = ranges.last().expect(&content);
            assert!(content[last.start..last.end].contains("Text"), "{content}");
            assert!(content[last.end..].contains("After"), "{content}");
        }
    }

    /// A header that an open block takes as text is an admonition once that block ends.
    #[test]
    fn an_admonition_below_a_closed_block_in_the_same_paragraph_is_found() {
        let block = "/// details\n    Text\n    ///";
        let admonition = |above: &str| format!("/// details\n\nText\n{above}!!! note \"Title\n    {block}\n\nAfter\n");
        for (above, is_found) in [("///\n", true), ("", false)] {
            let content = admonition(above);
            let ranges = detect_block_ranges(&content);
            assert_eq!(
                ranges
                    .iter()
                    .any(|range| content[range.start..range.end].trim() == block),
                is_found,
                "{content}"
            );
        }
    }

    /// The end of a paragraph does not visit the blocks opened above it, and neither
    /// does a closing marker.
    #[test]
    fn blocks_left_open_have_linear_complexity() {
        let time = |count: usize| {
            let content = "/// details\n\n////\n\n".repeat(count);
            (0..3)
                .map(|_| {
                    let start = std::time::Instant::now();
                    assert_eq!(detect_block_ranges(&content).len(), 1);
                    start.elapsed()
                })
                .min()
                .unwrap()
        };
        let (small, large) = (time(4_000), time(32_000));
        assert!(
            large < small * 24,
            "8 times the blocks took {large:?} instead of {small:?}"
        );
    }

    #[test]
    fn protected_ranges_are_in_order_and_do_not_overlap() {
        let range = |(start, end)| ByteRange { start, end };
        let blocks = PymdownBlocks {
            ranges: [(10, 20), (40, 50)].map(range).to_vec(),
            literal_ranges: [(0, 5), (15, 30), (42, 45), (60, 70)].map(range).to_vec(),
            fenced_ranges: Vec::new(),
        };
        let ranges = blocks.protected_ranges();
        let pairs: Vec<_> = ranges.iter().map(|range| (range.start, range.end)).collect();
        assert_eq!(pairs, [(0, 5), (10, 30), (40, 50), (60, 70)]);
        for position in 0..75 {
            assert_eq!(
                is_within_block_ranges(&ranges, position),
                pairs.iter().any(|&(start, end)| (start..end).contains(&position)),
                "{position}"
            );
        }
    }

    /// The samples above and below a line are not visited for it.
    #[test]
    fn literal_samples_in_a_document_have_linear_complexity() {
        let time = |count: usize| {
            let content = "Text\n\n    ///\n\n".repeat(count);
            let ranges = detect_blocks(&content).protected_ranges();
            assert_eq!(ranges.len(), count);
            let offsets: Vec<usize> = (0..content.len()).step_by(8).collect();
            (0..20)
                .map(|_| {
                    let start = std::time::Instant::now();
                    let inside = offsets
                        .iter()
                        .filter(|&&offset| is_within_block_ranges(&ranges, offset));
                    assert!(std::hint::black_box(inside.count()) > 0);
                    start.elapsed()
                })
                .min()
                .unwrap()
        };
        let (small, large) = (time(2_000), time(16_000));
        assert!(
            large < small * 24,
            "8 times the samples took {large:?} instead of {small:?}"
        );
    }

    /// Text is not searched again after each block that is closed in it or each
    /// admonition.
    #[test]
    fn closed_blocks_and_admonitions_in_one_paragraph_have_linear_complexity() {
        for (part, end, count) in [
            ("# H\n- /// html | pre\n  a\n  ///\n", "", 500),
            ("# H\n- /// html | pre\n  a\n", "", 500),
            (": /// html | pre\n    ///\n", "", 500),
            ("!!! note\n", "\n    /// details\n", 4_000),
        ] {
            let time = |count: usize| {
                let content = format!("T\n{}{end}", part.repeat(count));
                (0..3)
                    .map(|_| {
                        let start = std::time::Instant::now();
                        std::hint::black_box(detect_block_ranges(&content));
                        start.elapsed()
                    })
                    .min()
                    .unwrap()
            };
            let (small, large) = (time(count), time(8 * count));
            assert!(
                large < small * 24,
                "8 times {part:?} took {large:?} instead of {small:?}"
            );
        }
    }

    /// A block opened in an item and left open there takes the text below it in an
    /// outer block, where its closing marker has a meaning from then on.
    #[test]
    fn a_marker_closes_a_block_left_open_below_another_definition() {
        let block = "//// details\n\nT\n: /// details\n    a\n: b\n///\n\nc\n\n////";
        let content = format!("{block}\n\nAfter\n");
        let ranges = detect_block_ranges(&content);
        assert_eq!(ranges.len(), 1);
        assert_eq!(&content[ranges[0].start..ranges[0].end], block);
    }

    /// A line that ends the search for the closer of a fence opens no fence itself.
    #[test]
    fn the_line_that_ends_an_unclosed_fence_opens_none() {
        let lines: Vec<&str> = "    ~~~\n\n~~~\n/// html | pre\n~~~\n\na\n".lines().collect();
        assert_eq!(nested_fences(&lines, |_| false), []);
        let lines: Vec<&str> = "    ~~~\n\na\n~~~\nb\n~~~\n".lines().collect();
        assert_eq!(nested_fences(&lines, |_| false), [(3, 5)]);

        let content = "    ~~~\n\n~~~\n/// html | pre\n~~~\n\nOne. Two.\n\n///\n";
        let ranges = detect_block_ranges(content);
        assert_eq!(ranges.len(), 1);
        assert!(content[ranges[0].start..].starts_with("/// html | pre"));
    }

    /// A block left open in a list item ends at the next item of the same paragraph,
    /// and takes the items of a later paragraph. In an outer block it stays open, as
    /// the renderer hands the text below to the last block opened.
    #[test]
    fn the_next_item_ends_a_block_left_open_in_a_list_item() {
        for (list, next) in [
            ("- /// details\n  a\n", "- b\n"),
            ("- /// html | pre\n  a\n", "- b\n  ///\n"),
            ("- a\n    - /// details\n      b\n", "    - c\n"),
            ("- a\n    - /// details\n      b\n", "- c\n"),
        ] {
            let content = format!("{list}{next}\nAfter\n");
            let ranges = detect_block_ranges(&content);
            assert_eq!(ranges.len(), 1, "{content}");
            assert!(
                content[ranges[0].end..].trim_start().starts_with(next.trim_start()),
                "{content}"
            );

            let content = format!("//// details\n{list}{next}\nb\n\n////\n\nAfter\n");
            let ranges = detect_block_ranges(&content);
            assert_eq!(ranges.len(), 1, "{content}");
            assert!(content[ranges[0].end..].trim().is_empty(), "{content}");
        }
        let content = "- /// details\n  a\n\n- b\n- c\n\nAfter\n";
        let ranges = detect_block_ranges(content);
        assert_eq!(ranges.len(), 1);
        assert!(content[ranges[0].end..].trim().is_empty());
    }

    /// A marker in a list item is not the closing marker of a block around the list.
    #[test]
    fn a_marker_in_a_list_item_closes_no_block_around_the_list() {
        let block = "/// details\n\n- a\n\n    ///\n\nb\n\n///";
        let content = format!("{block}\n\nAfter\n");
        let ranges = detect_block_ranges(&content);
        assert_eq!(ranges.len(), 1);
        assert_eq!(&content[ranges[0].start..ranges[0].end], block);
    }

    /// Only a label can stand between the margin and an opening marker.
    #[test]
    fn words_before_slashes_are_no_label() {
        for line in [
            "- /// details",
            "1. /// details",
            "- 2. /// details",
            ":   /// details",
            "[^a]: /// details",
        ] {
            assert!(opens_block_after_label(line), "{line}");
        }
        for line in [
            "- a /// details",
            "a /// details",
            "- [ ] /// details",
            "1) /// details",
            "- 1: /// details",
            "> /// details",
        ] {
            assert!(!opens_block_after_label(line), "{line}");
        }
    }

    /// A label in literal content is text, so it starts no footnote there.
    #[test]
    fn a_footnote_label_in_literal_content_holds_no_block() {
        let block = "/// html | pre\n[^a]:\n    /// details\n    b\n///";
        let content = format!("{block}\n\nAfter\n");
        let ranges = detect_block_ranges(&content);
        assert_eq!(ranges.len(), 1);
        assert_eq!(&content[ranges[0].start..ranges[0].end], block);
    }

    /// Raw HTML is set apart from the lines that touch it. A list below it opens
    /// and owns the block, and a list above it has ended. HTML whose tag is indented
    /// is text of the item above it.
    #[test]
    fn raw_html_touching_a_list_is_a_paragraph_of_its_own() {
        let block = "    /// html | pre\n    text\n    ///";
        for before in [
            "<div markdown>\n- item\n\n",
            "text\n<div>raw</div>\n- item\n\n",
            "<hr>\n- item\n\n",
            "- item\n  <hr>\n",
            "- item\n   <div>raw</div>\n\n",
            "- item\n <!-- c -->\n",
            "<div markdown>\n- item\n  <hr>\n",
        ] {
            let content = format!("{before}{block}\n\nAfter\n");
            let ranges = detect_block_ranges(&content);
            assert_eq!(ranges.len(), 1, "{content}");
            assert_eq!(&content[ranges[0].start..ranges[0].end], block, "{content}");
        }
        for before in [
            "- item\n<div>raw</div>\n\n",
            "- item\n<!-- c -->\n",
            "- item\n<hr>\n",
            "- item\n\n  <hr>\n",
            "<div markdown>\n- item\n  </div>\n",
        ] {
            let content = format!("{before}{block}\n\nAfter\n");
            assert!(detect_block_ranges(&content).is_empty(), "{content}");
        }
    }

    /// SuperFences needs a closing fence. Without one the backticks are text and
    /// the block still ends at its own marker.
    #[test]
    fn a_fence_without_an_end_hides_no_marker() {
        let content = "- item\n\n    /// details | T\n\n    ```\n    text\n    ///\n\nAfter\n";
        let ranges = detect_block_ranges(content);
        assert_eq!(ranges.len(), 1);
        assert!(content[ranges[0].end..].starts_with("\n\nAfter"));
    }

    #[test]
    fn test_detect_block_ranges() {
        let content = r#"# Heading

/// caption
Table caption here.
///

Regular text.

/// details | Click to expand
Hidden content.
///
"#;
        let ranges = detect_block_ranges(content);
        assert_eq!(ranges.len(), 2);

        // First block
        let first_block_content = &content[ranges[0].start..ranges[0].end];
        assert!(first_block_content.contains("caption"));
        assert!(first_block_content.contains("Table caption here"));

        // Second block
        let second_block_content = &content[ranges[1].start..ranges[1].end];
        assert!(second_block_content.contains("details"));
        assert!(second_block_content.contains("Hidden content"));
    }

    #[test]
    fn test_block_with_yaml_options() {
        let content = r#"/// caption
    attrs: {id: my-id, class: special}
Caption text here.
///
"#;
        let ranges = detect_block_ranges(content);
        assert_eq!(ranges.len(), 1);

        let block_content = &content[ranges[0].start..ranges[0].end];
        assert!(block_content.contains("attrs:"));
        assert!(block_content.contains("Caption text"));
    }

    #[test]
    fn test_unclosed_block() {
        let content = r#"/// caption
This block is never closed.
"#;
        let ranges = detect_block_ranges(content);
        assert_eq!(ranges.len(), 1);
        // Should include all content to end of document
        assert_eq!(ranges[0].end, content.len());
    }

    #[test]
    fn test_prepend_caption() {
        // Caption before content using | <
        let content = r#"![image](./image.jpeg)

/// caption | <
Caption above the image
///
"#;
        let ranges = detect_block_ranges(content);
        assert_eq!(ranges.len(), 1);
    }

    #[test]
    fn test_figure_caption_with_number() {
        let content = r#"/// figure-caption | 12
Figure 12: Description
///
"#;
        let ranges = detect_block_ranges(content);
        assert_eq!(ranges.len(), 1);
    }
}

#[cfg(test)]
mod integration_tests {
    //! Integration tests verifying LintContext correctly marks lines inside PyMdown blocks
    use crate::config::MarkdownFlavor;
    use crate::lint_context::LintContext;

    /// Test line_info flag is correctly set for PyMdown blocks
    #[test]
    fn test_line_info_in_pymdown_block_flag() {
        let content = r#"# Heading
/// caption
Content line
///
Normal line
"#;

        let ctx = LintContext::new(content, MarkdownFlavor::MkDocs, None);

        // Line 1 (Heading) - not in block
        assert!(
            !ctx.line_info(1).is_some_and(|info| info.in_pymdown_block),
            "Line 1 should not be in PyMdown block"
        );

        // Line 2 (/// caption) - is in block (opening marker is part of block)
        assert!(
            ctx.line_info(2).is_some_and(|info| info.in_pymdown_block),
            "Line 2 should be in PyMdown block"
        );

        // Line 3 (Content line) - is in block
        assert!(
            ctx.line_info(3).is_some_and(|info| info.in_pymdown_block),
            "Line 3 should be in PyMdown block"
        );

        // Line 4 (///) - is in block (closing marker is part of block)
        assert!(
            ctx.line_info(4).is_some_and(|info| info.in_pymdown_block),
            "Line 4 should be in PyMdown block"
        );

        // Line 5 (Normal line) - not in block
        assert!(
            !ctx.line_info(5).is_some_and(|info| info.in_pymdown_block),
            "Line 5 should not be in PyMdown block"
        );
    }

    /// A block marker in a code sample opens no block, whichever container the
    /// fence is written in, so the text after the sample is still linted.
    #[test]
    fn test_markers_in_code_fences_open_no_block() {
        for content in [
            "# T\n\n```rust\n/// details\nfn a() {}\n```\n\nText after.\n",
            "# T\n\n- item\n\n    ```rust\n    /// details\n    ```\n\nText after.\n",
            "# T\n\n!!! note\n\n    ```cpp\n    //// details\n    ```\n\nText after.\n",
            "# T\n\n!!! note\n\n    - item\n\n        ```rust\n        /// details\n        ```\n\nText after.\n",
        ] {
            let ctx = LintContext::new(content, MarkdownFlavor::MkDocs, None);
            assert!(ctx.lines.iter().all(|info| !info.in_pymdown_block), "{content}");
        }
        // The same words outside a fence do open one.
        let ctx = LintContext::new("# T\n\n/// details\n\nText after.\n", MarkdownFlavor::MkDocs, None);
        assert!(ctx.lines[4].in_pymdown_block);
    }

    /// Test that standard flavor does NOT enable PyMdown block detection
    #[test]
    fn test_standard_flavor_ignores_pymdown_syntax() {
        let content = r#"# Heading
/// caption
Content line
///
Normal line
"#;

        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);

        // In Standard flavor, PyMdown blocks should NOT be detected
        assert!(
            !ctx.line_info(2).is_some_and(|info| info.in_pymdown_block),
            "Standard flavor should NOT recognize PyMdown blocks"
        );
        assert!(
            !ctx.line_info(3).is_some_and(|info| info.in_pymdown_block),
            "Standard flavor should NOT recognize PyMdown blocks"
        );
    }

    /// Test nested PyMdown blocks
    #[test]
    fn test_nested_pymdown_blocks() {
        let content = r#"# Heading
/// details | Outer
Outer content
  /// caption
  Nested content
  ///
More outer content
///
Normal line
"#;

        let ctx = LintContext::new(content, MarkdownFlavor::MkDocs, None);

        // All lines 2-8 should be inside a PyMdown block
        for line_num in 2..=8 {
            assert!(
                ctx.line_info(line_num).is_some_and(|info| info.in_pymdown_block),
                "Line {line_num} should be in PyMdown block"
            );
        }

        // Line 9 (Normal line) - not in block
        assert!(
            !ctx.line_info(9).is_some_and(|info| info.in_pymdown_block),
            "Line 9 should not be in PyMdown block"
        );
    }

    /// Test filtered_lines skips PyMdown blocks correctly
    #[test]
    fn test_filtered_lines_skips_pymdown_blocks() {
        use crate::filtered_lines::FilteredLinesExt;

        let content = r#"Line 1
/// caption
Inside block line 3
///
Line 5
"#;

        let ctx = LintContext::new(content, MarkdownFlavor::MkDocs, None);

        let filtered: Vec<_> = ctx.filtered_lines().skip_pymdown_blocks().into_iter().collect();

        // Should only contain lines 1 and 5 (not lines 2-4 which are in the block)
        let line_nums: Vec<_> = filtered.iter().map(|l| l.line_num).collect();
        assert_eq!(line_nums, vec![1, 5], "filtered_lines should skip PyMdown block lines");
    }
}
