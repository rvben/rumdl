//! Rule MD088: Replace look-alike quotes, dashes and spaces with ASCII equivalents.
//!
//! This rule flags all kinds of Unicode quotes and optionally dashes and spaces
//! that are often introduced by smart-quote substitutions and rich text copy/paste,
//! and replaces them with plain ASCII equivalents.

mod md088_config;

use crate::filtered_lines::FilteredLinesExt;
use crate::lint_context::LintContext;
use crate::rule::{Fix, FixCapability, LintError, LintResult, LintWarning, Rule, RuleCategory, Severity};
use crate::utils::parser_options::rumdl_parser_options_for;
use crate::utils::skip_context::is_in_math_context;
use crate::utils::unicode;
use md088_config::MD088Config;
use pulldown_cmark::{Event, Parser, Tag};
use std::cell::Cell;
use std::cmp::Ordering;
use std::collections::HashSet;
use std::ops::Range;
use std::sync::LazyLock;

/// Name of a non-ASCII space character that `normalize-spaces` covers, or `None`
/// for any other character.
///
/// The set is an explicit list rather than `char::is_whitespace`: U+200B belongs to
/// MD084, U+2028/U+2029/U+0085 are line separators, and U+1680 is a script-specific
/// space mark, so none of them are look-alikes for a typed space.
fn space_name(c: char) -> Option<&'static str> {
    Some(match c {
        '\u{00A0}' => "No-Break Space",
        '\u{2000}' => "En Quad",
        '\u{2001}' => "Em Quad",
        '\u{2002}' => "En Space",
        '\u{2003}' => "Em Space",
        '\u{2004}' => "Three-Per-Em Space",
        '\u{2005}' => "Four-Per-Em Space",
        '\u{2006}' => "Six-Per-Em Space",
        '\u{2007}' => "Figure Space",
        '\u{2008}' => "Punctuation Space",
        '\u{2009}' => "Thin Space",
        '\u{200A}' => "Hair Space",
        '\u{202F}' => "Narrow No-Break Space",
        '\u{205F}' => "Medium Mathematical Space",
        '\u{3000}' => "Ideographic Space",
        _ => return None,
    })
}

/// Whether `token` is a block marker that a following space would activate: an ATX
/// heading run, bullet, blockquote or thematic-break character run (any token with
/// no letter or digit), an ordered-list number, or a link reference label.
fn is_block_marker_token(token: &str) -> bool {
    if !token.chars().any(char::is_alphanumeric) {
        return true;
    }
    if let Some(number) = token.strip_suffix(['.', ')']) {
        return (1..=9).contains(&number.len()) && number.bytes().all(|b| b.is_ascii_digit());
    }
    token.starts_with('[') && token.ends_with("]:")
}

/// The byte ranges of the whitespace runs of `line`, in order, in which replacing a
/// space character with U+0020 leaves the line's Markdown structure unchanged.
///
/// CommonMark gives only an ASCII space or tab structural meaning, so a Unicode
/// space can sit where an ASCII one would change the block: `#` + space opens a
/// heading, `1.` + space a list item, a trailing pair a hard break, four leading
/// spaces an indented code block. The substitution is therefore only safe when the
/// whitespace run holding the character has text before and after it on the line
/// and the text before it is not just block markers (which include a footnote or link
/// label such as `[^1]:`). The tail of a URL is excluded as well, because a URL ends at
/// an ASCII space but not necessarily at a Unicode one.
///
/// The line is read once, token by token, so a line holding many spaces costs no more
/// than its length.
fn structure_keeping_space_runs(line: &str) -> Vec<Range<usize>> {
    let mut runs = Vec::new();
    // Whether a token precedes the current position, whether every such token is a
    // block marker, and whether the nearest one is the tail of a URL.
    let mut seen_token = false;
    let mut only_markers = true;
    let mut after_url = false;
    let mut pos = 0;
    while pos < line.len() {
        let rest = &line[pos..];
        let token_start = pos + rest.len() - rest.trim_start_matches(char::is_whitespace).len();
        let token = line[token_start..].split(char::is_whitespace).next().unwrap_or("");
        if token.is_empty() {
            break;
        }
        if token_start > pos && seen_token && !only_markers && !after_url {
            runs.push(pos..token_start);
        }
        seen_token = true;
        only_markers = only_markers && is_block_marker_token(token);
        after_url = token.contains("://") || token.starts_with("www.");
        pos = token_start + token.len();
    }
    runs
}

/// Whether byte `idx` lies in one of the ordered, disjoint `runs`.
fn in_runs(runs: &[Range<usize>], idx: usize) -> bool {
    runs.binary_search_by(|run| {
        if run.end <= idx {
            Ordering::Less
        } else if run.start > idx {
            Ordering::Greater
        } else {
            Ordering::Equal
        }
    })
    .is_ok()
}

/// Appended to a space finding that is reported without a fix.
const STRUCTURE_RISK_NOTE: &str =
    "; not fixed automatically because an ASCII space here could change the Markdown structure";

/// Appended to a quote finding inside raw HTML, which is reported without a fix.
const HTML_NOTE: &str = "; not fixed automatically because an ASCII quote inside HTML could end an attribute value";

/// Appended to a quote finding inside an attribute list, which is reported without a fix.
const ATTR_LIST_NOTE: &str =
    "; not fixed automatically because an ASCII quote inside an attribute list could end an attribute value";

/// Appended to the diagnostic of a quote left unfixed because it sits in JavaScript.
const SCRIPT_NOTE: &str = "; not fixed automatically because an ASCII quote inside JavaScript could end a string";

/// Appended to the diagnostic of a quote left unfixed because it sits in CSS.
const STYLE_NOTE: &str = "; not fixed automatically because an ASCII quote inside CSS could end a string";

/// Appended to the diagnostic of a quote left unfixed because it sits in a template
/// expression or a shortcode, whose parameters are delimited by ASCII quotes.
const TEMPLATE_NOTE: &str = "; not fixed automatically because an ASCII quote inside template code could end a string";

/// How a flavor reads an attribute list.
#[derive(Clone, Copy, PartialEq, Eq)]
enum AttributeSyntax {
    /// Python-Markdown's `attr_list` (MkDocs): a name is any run of characters
    /// other than a space, `=` and `}`, and a backslash is a literal character.
    PythonMarkdown,
    /// Pandoc: a list may span lines up to a blank line, and a backslash escapes
    /// the character after it.
    Pandoc,
    /// kramdown: a list opens with `{:`, ends on its line, and a backslash escapes
    /// the character after it.
    Kramdown,
    /// Hugo: as kramdown, but a list also opens with `{` alone.
    Hugo,
}

/// The byte ranges of `text` that hold an attribute list, `{#id .class key="value"}`
/// or `{: ...}`, in kramdown only the latter, each through its closing brace. A list may open with
/// bare names, as in `{hidden title="..."}`, or with Pandoc's `-` for
/// `.unnumbered`, also right before the next attribute, as in `{-#id}`. A name
/// takes the characters its renderer reads in one. A quote right after `=` opens a
/// value, elsewhere it is a character of one, as in `name=O'Reilly`. A brace inside
/// a quoted value does not close the list. A list ends on its line, or in Pandoc
/// before the next blank line, a line of its blockquote's markers alone included,
/// where it may also break the line right after its `{` or its `-` and continue
/// after no more quote markers than its first line has, read past its list markers.
/// A brace right after a backslash is no opener, except in Pandoc after an escaped
/// one at the end of a heading, nor is one for which `in_code` holds. Braces
/// written after a space within a line of text, with more text after the closing
/// brace than a fenced div's closing colons or a heading's closing hashes, are
/// prose.
fn attribute_list_ranges(text: &str, syntax: AttributeSyntax, in_code: impl Fn(usize) -> bool) -> Vec<Range<usize>> {
    // kramdown starts a name with a word character, Hugo also with `:`.
    const NAMED: &str = r"(?:[\w:][\w.:-]*[ \t]+)*[\w:][\w.:-]*[ \t]*=";
    const PANDOC_NAMED: &str = r"(?:\p{L}[\w.:-]*[ \t]+)*\p{L}[\w.:-]*[ \t]*=";
    const PYTHON_MARKDOWN_NAMED: &str = r"(?:[^ \t\r\n=}{]+[ \t]+)*[^ \t\r\n=}{]+[ \t]*=";
    static OPENER: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(&format!(r"\{{:?[ \t]*(?:[#.]|{NAMED})")).unwrap());
    static KRAMDOWN_OPENER: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(&format!(r"\{{:[ \t]*(?:[#.]|{NAMED})")).unwrap());
    static PYTHON_MARKDOWN_OPENER: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(&format!(r"\{{:?[ \t]*(?:[#.]|{PYTHON_MARKDOWN_NAMED})")).unwrap());
    static PANDOC_OPENER: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(&format!(
            r"\{{:?[ \t]*(?:\r?\n(?:[ \t]*>)*[ \t]*)?(?:[#.]|-(?:[ \t\r\n#.]|{PANDOC_NAMED})|{PANDOC_NAMED})"
        ))
        .unwrap()
    });
    static QUOTE_MARKERS: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"^(?:[ \t]*>)*").unwrap());
    // The quote and list markers that open a line, as in `- > `, where a list
    // item's blockquote starts after its list marker.
    static BLOCK_MARKERS: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"^(?:[ \t]*(?:>|(?:[-*+]|\(?(?:\d+|#|[a-zA-Z]|[ivxlcdmIVXLCDM]+)[.)])[ \t]))*").unwrap()
    });
    let opener = match syntax {
        AttributeSyntax::PythonMarkdown => &PYTHON_MARKDOWN_OPENER,
        AttributeSyntax::Pandoc => &PANDOC_OPENER,
        AttributeSyntax::Kramdown => &KRAMDOWN_OPENER,
        AttributeSyntax::Hugo => &OPENER,
    };
    let mut ranges = Vec::new();
    // The scan table costs memory in proportion to the text, so text with no
    // opener skips it.
    let Some(first) = opener.find(text) else {
        return ranges;
    };
    let multiline = syntax == AttributeSyntax::Pandoc;
    let escapes = syntax != AttributeSyntax::PythonMarkdown;
    const NONE: u32 = u32::MAX;
    let bytes = text.as_bytes();
    // `close[i][state]`: the end of the closing `}` a scan reaches from byte `i`,
    // outside a value (state 0) or inside one opened by `"` (1) or `'` (2).
    // Computed backwards, so every opener is answered in one lookup.
    let mut close = vec![[NONE; 3]; bytes.len() + 2];
    let mut next_non_blank = None;
    for i in (0..bytes.len()).rev() {
        let byte = bytes[i];
        let ends_list = byte == b'\n' && (!multiline || matches!(next_non_blank, Some(b'\n') | None));
        if !matches!(byte, b' ' | b'\t' | b'\r') {
            next_non_blank = Some(byte);
        }
        close[i] = if ends_list {
            [NONE; 3]
        } else if escapes && byte == b'\\' && bytes.get(i + 1).is_some_and(|&next| next != b'\n') {
            close[i + 2]
        } else {
            let after = close[i + 1];
            let end = u32::try_from(i + 1).unwrap_or(NONE);
            let opens_value = i > 0 && bytes[i - 1] == b'=';
            match byte {
                b'}' => [end, after[1], after[2]],
                b'"' => [if opens_value { after[1] } else { after[0] }, after[0], after[2]],
                b'\'' => [if opens_value { after[2] } else { after[0] }, after[1], after[0]],
                _ => after,
            }
        };
    }
    let mut from = first.start();
    fn quote_markers(line: &str) -> &str {
        QUOTE_MARKERS.find(line).map_or("", |m| m.as_str())
    }
    // Only a Pandoc list spans lines, so only it can reach a blank line of its
    // blockquote.
    let mut line_at = 0;
    let mut quote_blank_lines = Vec::new();
    for line in text.split('\n').filter(|_| multiline) {
        let markers = quote_markers(line);
        let count = markers.matches('>').count();
        if count > 0 && line[markers.len()..].trim().is_empty() {
            quote_blank_lines.push((line_at, count));
        }
        line_at += line.len() + 1;
    }
    let quote_blank_lines = QuoteBlankLines::new(quote_blank_lines);
    // Openers are found in order, so the start of an opener's line is found
    // by reading on from the previous opener.
    let (mut line_start, mut read_to) = (0, 0);
    // The line end found for the last closing brace, and where that search began,
    // so a line of many lists is read to its end once.
    let (mut line_end_from, mut line_end) = (0, 0);
    while let Some(found) = opener.find_at(text, from) {
        if let Some(i) = text[read_to..found.start()].rfind('\n') {
            line_start = read_to + i + 1;
        }
        read_to = found.start();
        let before = &text[line_start..found.start()];
        let markers = BLOCK_MARKERS.find(before).map_or("", |markers| markers.as_str());
        let depth = markers.matches('>').count();
        let deeper = found
            .as_str()
            .split_once('\n')
            .is_some_and(|(_, next)| quote_markers(next).matches('>').count() > depth);
        let backslashes = before.len() - before.trim_end_matches('\\').len();
        // Pandoc reads a list after an escaped backslash only where it ends a heading.
        let after_backslash = multiline && backslashes > 0 && backslashes.is_multiple_of(2);
        if in_code(found.start()) || (backslashes > 0 && !after_backslash) || deeper {
            from = found.start() + 1;
            continue;
        }
        // A line break the opener took is scanned again, so a blank line after
        // it still ends the list.
        let scan_from = found.end() - usize::from(found.as_str().ends_with('\n'));
        match close[scan_from][0] {
            NONE => from = found.end(),
            end => {
                let end = end as usize;
                // A line of no more quote markers than the list's blockquote has
                // is a blank line of it, and ends the list.
                let quote_blank = quote_blank_lines.first(found.start()..end, depth);
                // Braces after a space, with text after them on their line, follow
                // no element and end no heading, block or table cell, so they are
                // prose.
                let text_before = &before[markers.len()..];
                if !(line_end_from..=line_end).contains(&end) {
                    line_end_from = end;
                    line_end = text[end..].find('\n').map_or(text.len(), |i| end + i);
                }
                let after = text[end..line_end].trim();
                let in_prose = text_before.ends_with([' ', '\t'])
                    && !text_before.trim().is_empty()
                    && !(after.bytes().all(|b| b == b':')
                        || after.bytes().all(|b| b == b'#')
                        || after.starts_with('|'));
                let ends_heading = || {
                    let underline = text[line_end..]
                        .strip_prefix('\n')
                        .map(|next| next.split('\n').next().unwrap_or(""))
                        .map(|next| next[quote_markers(next).len()..].trim())
                        .is_some_and(|next| {
                            !next.is_empty() && (next.bytes().all(|b| b == b'=') || next.bytes().all(|b| b == b'-'))
                        });
                    after.is_empty() && (text_before.trim_start().starts_with('#') || underline)
                };
                match quote_blank {
                    Some(start) => from = start,
                    // Prose braces can hold an attribute list of an element inside.
                    None if in_prose || (after_backslash && !ends_heading()) => from = found.start() + 1,
                    None => {
                        ranges.push(found.start()..end);
                        from = end;
                    }
                }
            }
        }
    }
    ranges
}

/// The lines of a text that hold blockquote markers alone, each as its start and
/// how many markers it has, with `fewest[k][j]`, the fewest markers among the
/// `2^k` such lines from the `j`th, so the first line within a range that has no
/// more than a given number of markers is found in a few steps.
struct QuoteBlankLines {
    lines: Vec<(usize, usize)>,
    fewest: Vec<Vec<usize>>,
}

impl QuoteBlankLines {
    fn new(lines: Vec<(usize, usize)>) -> Self {
        let mut fewest = vec![lines.iter().map(|&(_, count)| count).collect::<Vec<_>>()];
        while let Some(last) = fewest.last()
            && last.len() > 1 << (fewest.len() - 1)
        {
            let step = 1 << (fewest.len() - 1);
            let next = (0..last.len() - step).map(|j| last[j].min(last[j + step])).collect();
            fewest.push(next);
        }
        Self { lines, fewest }
    }

    /// The start of the first line starting within `within`, after its first byte,
    /// that has from one to `depth` markers.
    fn first(&self, within: Range<usize>, depth: usize) -> Option<usize> {
        let mut j = self.lines.partition_point(|&(start, _)| start <= within.start);
        let end = self.lines.partition_point(|&(start, _)| start < within.end);
        for (level, counts) in self.fewest.iter().enumerate().rev() {
            if j + (1 << level) <= end && counts[j] > depth {
                j += 1 << level;
            }
        }
        (j < end).then(|| self.lines[j].0)
    }
}

/// The byte ranges of the document body (from byte `body_start`, after any front
/// matter) that are raw HTML to the Markdown parser, in document order: inline HTML
/// constructs, container prefixes of their continuation lines included, and the
/// lines of HTML blocks.
fn html_ranges(content: &str, body_start: usize) -> Vec<Range<usize>> {
    let body = &content[body_start..];
    Parser::new_ext(body, rumdl_parser_options_for(body))
        .into_offset_iter()
        .filter(|(event, _)| matches!(event, Event::Html(_) | Event::InlineHtml(_)))
        .map(|(_, range)| body_start + range.start..body_start + range.end)
        .collect()
}

/// The byte ranges of `<script>` and `<style>` elements whose start tag is raw HTML
/// (one of the sorted `html` ranges), in document order. Each runs from its start
/// tag to the browser's end of the element, the next end tag of the same name, or
/// to the end of the document. The browser reads everything in between as script
/// or style source, also text the Markdown parser reads as a paragraph of its own.
/// Tag text inside a comment, a declaration, the quoted value of another tag's
/// attribute or an element the browser reads as text, such as `<textarea>`,
/// starts no element.
fn raw_text_element_ranges(content: &str, html: &[Range<usize>]) -> Vec<Range<usize>> {
    // Elements whose content the browser reads as text up to their end tag;
    // `<plaintext>` has none, so the rest of the document is its text.
    const TEXT_ELEMENTS: [&str; 7] = ["textarea", "title", "xmp", "iframe", "noembed", "noframes", "noscript"];
    let bytes = content.as_bytes();
    let mut ranges: Vec<Range<usize>> = Vec::new();
    // Where reading resumes: past the element, comment or declaration found last,
    // which may run on into later runs, as one spanning lines does.
    let mut resume = 0;
    for run in html {
        // A start tag inside an element already found adds nothing, and skipping it
        // keeps each search for an end tag from crossing text an earlier one crossed.
        let mut at = run.start.max(resume);
        while let Some(offset) = content.get(at..run.end).and_then(|rest| rest.find('<')) {
            let tag = at + offset;
            let rest = &content[tag..run.end];
            if rest.starts_with("<!--") {
                // A comment runs to its `-->`, which may close it right after `<!--`.
                at = content[tag + 2..]
                    .find("-->")
                    .map_or(content.len(), |end| tag + 2 + end + 3);
                continue;
            }
            if rest.starts_with("<!") || rest.starts_with("<?") {
                at = content[tag..].find('>').map_or(content.len(), |end| tag + end + 1);
                continue;
            }
            let name_start = tag + 1 + usize::from(rest.as_bytes().get(1) == Some(&b'/'));
            let name_len = bytes[name_start..run.end]
                .iter()
                .take_while(|byte| !matches!(byte, b'\t' | b'\n' | b'\x0C' | b'\r' | b' ' | b'/' | b'>'))
                .count();
            if name_len == 0 || !bytes[name_start].is_ascii_alphabetic() {
                at = tag + 1;
                continue;
            }
            let name = &content[name_start..name_start + name_len];
            let start_tag_end = tag_end(bytes, name_start + name_len, run.end);
            at = start_tag_end;
            if name_start > tag + 1 {
                continue;
            }
            if name.eq_ignore_ascii_case("script") || name.eq_ignore_ascii_case("style") {
                let end = raw_end_tag_start(content, html, start_tag_end, name).unwrap_or(content.len());
                ranges.push(tag..end);
                at = end;
            } else if name.eq_ignore_ascii_case("plaintext") {
                at = content.len();
            } else if TEXT_ELEMENTS.iter().any(|text| name.eq_ignore_ascii_case(text)) {
                at = raw_end_tag_start(content, html, start_tag_end, name).unwrap_or(content.len());
            }
        }
        resume = resume.max(at);
    }
    ranges
}

/// The start of the first end tag for the element `name` from byte `from` that is
/// raw HTML, inside one of the sorted, disjoint `html` ranges. One the Markdown
/// parser reads as text, such as in a code span, reaches the browser escaped and
/// ends nothing.
fn raw_end_tag_start(content: &str, html: &[Range<usize>], from: usize, name: &str) -> Option<usize> {
    let mut at = from;
    loop {
        let tag = end_tag_start(content, at, name)?;
        if in_runs(html, tag) {
            return Some(tag);
        }
        at = tag + 2;
    }
}

/// The start of the first end tag for the element `name` from byte `from`: one
/// naming it in full, in any case, followed by what ends a tag name.
fn end_tag_start(content: &str, from: usize, name: &str) -> Option<usize> {
    let bytes = content.as_bytes();
    let mut at = from;
    while let Some(offset) = content[at..].find("</") {
        let tag = at + offset;
        let name_end = tag + 2 + name.len();
        if bytes
            .get(tag + 2..name_end)
            .is_some_and(|written| written.eq_ignore_ascii_case(name.as_bytes()))
            && bytes
                .get(name_end)
                .is_some_and(|byte| matches!(byte, b'\t' | b'\n' | b'\x0C' | b'\r' | b' ' | b'/' | b'>'))
        {
            return Some(tag);
        }
        at = tag + 2;
    }
    None
}

/// The end of the tag whose name ends at `from`: past its `>`, read outside the
/// quoted values of its attributes, or `limit` when no `>` comes first.
fn tag_end(bytes: &[u8], from: usize, limit: usize) -> usize {
    let mut at = from;
    let mut after_equals = false;
    while at < limit {
        match bytes[at] {
            b'>' => return at + 1,
            quote @ (b'"' | b'\'') if after_equals => {
                at = bytes[at + 1..limit]
                    .iter()
                    .position(|&byte| byte == quote)
                    .map_or(limit, |end| at + 1 + end + 1);
                after_equals = false;
                continue;
            }
            b'=' => after_equals = true,
            b' ' | b'\t' | b'\n' | b'\r' | b'\x0C' => {}
            _ => after_equals = false,
        }
        at += 1;
    }
    limit
}

/// The byte ranges of the destinations and titles of the inline links and images,
/// from the `](` that ends the text to the end of the link, in document order.
fn link_destination_ranges(ctx: &LintContext) -> Vec<Range<usize>> {
    let mut ranges: Vec<Range<usize>> = ctx
        .links()
        .iter()
        .map(|link| (link.byte_offset, link.byte_end, link.link_type))
        .chain(
            ctx.images()
                .iter()
                .map(|image| (image.byte_offset, image.byte_end, image.link_type)),
        )
        .filter(|&(_, _, link_type)| link_type == pulldown_cmark::LinkType::Inline)
        .filter_map(|(start, end, _)| {
            let close = ctx.content.get(start..end)?.rfind("](")?;
            Some(start + close..end)
        })
        .collect();
    ranges.sort_unstable_by_key(|range| range.start);
    ranges
}

/// The byte ranges of the document body (from byte `body_start`) that Python-Markdown
/// reads as an inline HTML tag, in document order. It takes more attribute names than
/// CommonMark, such as Alpine's `@click`, and a tag may continue across lines up to a
/// blank line. A code span is read before any tag, so a tag starting or ending in
/// one is none.
fn python_markdown_tag_ranges(ctx: &LintContext, body_start: usize) -> Vec<Range<usize>> {
    let content = ctx.parser_input();
    static TAG: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(
            r#"</?[a-zA-Z][^\s"'<>@]*(?:\s+[^\s"'=<>]+(?:\s*=\s*(?:"[^"]*"|'[^']*'|[^\s"'=<>]+))?)*\s*/?>"#,
        )
        .unwrap()
    });
    let mut ranges = Vec::new();
    let mut block_start = body_start;
    let mut line_start = body_start;
    for line in content[body_start..].split_inclusive('\n') {
        let line_end = line_start + line.len();
        if line.trim().is_empty() || line_end == content.len() {
            let block_end = if line.trim().is_empty() { line_start } else { line_end };
            ranges.extend(
                TAG.find_iter(&content[block_start..block_end])
                    .map(|tag| block_start + tag.start()..block_start + tag.end())
                    .filter(|tag| {
                        !ctx.is_byte_offset_in_code_span(tag.start) && !ctx.is_byte_offset_in_code_span(tag.end - 1)
                    }),
            );
            block_start = line_end;
        }
        line_start = line_end;
    }
    ranges
}

/// The byte ranges that are raw HTML inside the MkDocs containers of the document
/// (admonitions and content tabs), in document order.
///
/// The Markdown parser reads the indented body of a container as code. Each body is
/// read here with its container indentation removed, one nesting depth at a time, as
/// MkDocs reads it.
fn mkdocs_container_html_ranges(ctx: &LintContext) -> Vec<Range<usize>> {
    if !ctx
        .lines
        .iter()
        .any(|line| line.in_mkdocs_container() && line.content(ctx.parser_input()).contains('<'))
    {
        return Vec::new();
    }
    // A container's body is one indent deeper than its opener. A line indented
    // deeper still is code or a continuation within that body, not another body.
    let depths: std::collections::BTreeSet<usize> = ctx
        .lines
        .iter()
        .filter(|line| line.is_container_marker && (line.in_admonition || line.in_content_tab))
        .map(|line| container_depth(line.content(ctx.parser_input())) + 1)
        .collect();

    let mut ranges: Vec<Range<usize>> = Vec::new();
    for depth in depths {
        // The body lines at this depth, dedented; every other line is blank. Each
        // entry is the start of a line in `text` and in the document.
        let mut text = String::new();
        let mut starts: Vec<(usize, Option<usize>)> = Vec::with_capacity(ctx.lines.len());
        for line in &ctx.lines {
            let content = line.content(ctx.parser_input());
            if line.in_mkdocs_container()
                && let Some(indent) = container_indent_len(content, depth)
            {
                starts.push((text.len(), Some(line.byte_offset + indent)));
                text.push_str(&content[indent..]);
            } else {
                starts.push((text.len(), None));
            }
            text.push('\n');
        }
        for (event, range) in Parser::new_ext(&text, rumdl_parser_options_for(&text)).into_offset_iter() {
            if !matches!(event, Event::Html(_) | Event::InlineHtml(_)) {
                continue;
            }
            let first = starts.partition_point(|&(start, _)| start <= range.start) - 1;
            for (idx, &(start, document_start)) in starts.iter().enumerate().skip(first) {
                if start >= range.end {
                    break;
                }
                let Some(document_start) = document_start else { continue };
                let line_end = starts.get(idx + 1).map_or(text.len(), |&(next, _)| next) - 1;
                let (from, to) = (range.start.max(start), range.end.min(line_end));
                if from < to {
                    ranges.push(document_start + from - start..document_start + to - start);
                }
            }
        }
    }

    ranges.sort_unstable_by_key(|range| range.start);
    let mut merged: Vec<Range<usize>> = Vec::with_capacity(ranges.len());
    for range in ranges {
        match merged.last_mut() {
            Some(last) if range.start <= last.end => last.end = last.end.max(range.end),
            _ => merged.push(range),
        }
    }
    merged
}

/// The byte length of `depth` container indents at the start of `text`, if it is
/// indented that deep. An indent is four columns, and a tab reaches the next one.
fn container_indent_len(text: &str, depth: usize) -> Option<usize> {
    let mut bytes = text.bytes();
    let mut len = 0;
    for _ in 0..depth {
        let mut column = 0;
        while column < 4 {
            match bytes.next()? {
                b' ' => column += 1,
                b'\t' => column = 4,
                _ => return None,
            }
            len += 1;
        }
    }
    Some(len)
}

/// The number of whole container indents at the start of `text`.
fn container_depth(text: &str) -> usize {
    let (mut depth, mut column) = (0, 0);
    for byte in text.bytes() {
        match byte {
            b' ' => column += 1,
            b'\t' => column = 4,
            _ => break,
        }
        if column == 4 {
            depth += 1;
            column = 0;
        }
    }
    depth
}

/// The byte range of the document body that may lie inside a JSX tag, if any.
///
/// A JSX tag can hold an expression with a `>`, a string, a nested tag or a blank line
/// in it, each of which ends the tag early for the Markdown parser. Without reading
/// JavaScript, the bounds that hold are these: a tag starts at a `<` followed by a name
/// character or `/`, and ends at a `>`. So the range is everything from the first such
/// `<` to the last `>`.
fn jsx_tag_range(content: &str, body_start: usize) -> Option<Range<usize>> {
    let text = &content[body_start..];
    let first = text.match_indices('<').map(|(i, _)| i).find(|&i| {
        text[i + 1..]
            .chars()
            .next()
            .is_some_and(|next| next.is_alphabetic() || matches!(next, '/' | '_' | '$'))
    });
    let (first, last) = first.zip(text.rfind('>'))?;
    (first < last).then(|| body_start + first..body_start + last + 1)
}

/// Maps every space `normalize-spaces` covers to an ASCII space, so that text can be
/// compared with and without the replacement applied.
fn fold_spaces(text: &str) -> String {
    text.chars()
        .map(|c| if space_name(c).is_some() { ' ' } else { c })
        .collect()
}

/// The block and inline structure of `content` as the Markdown parser reads it: every
/// event with its kind and tag data, and the text of each run of text, with the covered
/// Unicode spaces folded to ASCII ones.
///
/// Two documents that differ only in which of those spaces are written as ASCII yield
/// the same signature exactly when the substitution did not change how the document
/// parses: a heading, list item, task marker, hard break, table, link or HTML block
/// appearing or disappearing shows as a different event, and a closing-hash sequence or
/// a collapsed trailing space shows as different text.
fn structure_signature(content: &str) -> Vec<String> {
    let mut signature = Vec::new();
    let mut text = String::new();
    for event in Parser::new_ext(content, rumdl_parser_options_for(content)) {
        if let Event::Text(t) = &event {
            text.push_str(&fold_spaces(t));
            continue;
        }
        if !text.is_empty() {
            signature.push(format!("text:{}", std::mem::take(&mut text)));
        }
        signature.push(match &event {
            Event::Code(t) => format!("code:{}", fold_spaces(t)),
            Event::Html(t) => format!("html:{}", fold_spaces(t)),
            Event::InlineHtml(t) => format!("inline-html:{}", fold_spaces(t)),
            Event::InlineMath(t) => format!("inline-math:{}", fold_spaces(t)),
            Event::DisplayMath(t) => format!("display-math:{}", fold_spaces(t)),
            other => format!("{other:?}"),
        });
    }
    if !text.is_empty() {
        signature.push(format!("text:{text}"));
    }
    signature
}

/// `content` with the character at each of the byte offsets `at` replaced by an ASCII
/// space.
fn with_ascii_spaces(content: &str, at: &[usize]) -> String {
    let mut out = String::with_capacity(content.len());
    let mut last = 0;
    for &offset in at {
        out.push_str(&content[last..offset]);
        out.push(' ');
        last = offset + content[offset..].chars().next().map_or(0, char::len_utf8);
    }
    out.push_str(&content[last..]);
    out
}

/// Cap on the text the structure check may parse, as a multiple of the document length
/// (plus a fixed allowance for small documents). Isolating many offending spaces in one
/// block costs a parse of that block per probe; the cap keeps the total linear in the
/// document, and a probe the cap refuses counts as a structure change, so the space it
/// covers is reported without a fix instead of fixed unchecked.
const PARSE_BUDGET_FACTOR: usize = 16;
const PARSE_BUDGET_FLOOR: usize = 16 * 1024;

/// Counts the bytes handed to the parser and refuses further parses once the allowance
/// is spent.
struct ParseBudget {
    remaining: Cell<usize>,
}

impl ParseBudget {
    fn for_document(content: &str) -> Self {
        Self::with_allowance(content.len() * PARSE_BUDGET_FACTOR + PARSE_BUDGET_FLOOR)
    }

    fn with_allowance(bytes: usize) -> Self {
        Self {
            remaining: Cell::new(bytes),
        }
    }

    /// The structure signature of `text`, or `None` when the allowance cannot cover it.
    fn signature(&self, text: &str) -> Option<Vec<String>> {
        self.spend(text.len())?;
        Some(structure_signature(text))
    }

    /// The structure signature of `content` with the characters at `at` replaced by ASCII
    /// spaces, or `None` when the allowance cannot cover it. The allowance is checked
    /// against the length of the result before the result is built, so a refused probe
    /// costs nothing proportional to the block.
    fn signature_with_spaces(&self, content: &str, at: &[usize]) -> Option<Vec<String>> {
        let saved: usize = at
            .iter()
            .map(|&offset| content[offset..].chars().next().map_or(0, |c| c.len_utf8() - 1))
            .sum();
        self.spend(content.len() - saved)?;
        Some(structure_signature(&with_ascii_spaces(content, at)))
    }

    fn spend(&self, bytes: usize) -> Option<()> {
        let left = self.remaining.get();
        if left < bytes {
            self.remaining.set(0);
            return None;
        }
        self.remaining.set(left - bytes);
        Some(())
    }

    /// Whether a probe has been refused, after which every further probe is too.
    fn exhausted(&self) -> bool {
        self.remaining.get() == 0
    }
}

/// The offsets in `candidates` (sorted ascending) whose replacement by an ASCII space
/// would change how `content` parses, either alone or together with the others.
///
/// A group that leaves the signature unchanged is safe as a whole, so a document in which
/// every substitution is harmless costs one extra parse; a group that changes it is split
/// until the offending offsets are isolated. Offsets the budget cannot cover are returned
/// as changing the structure.
fn isolate_structure_changes(content: &str, candidates: &[usize], budget: &ParseBudget) -> HashSet<usize> {
    let Some(base) = budget.signature(content) else {
        return candidates.iter().copied().collect();
    };
    let changes = |group: &[usize]| match budget.signature_with_spaces(content, group) {
        Some(signature) => signature != base,
        None => true,
    };

    fn isolate(group: &[usize], budget: &ParseBudget, changes: &dyn Fn(&[usize]) -> bool, found: &mut HashSet<usize>) {
        if group.is_empty() {
            return;
        }
        // Once the allowance is spent nothing more can be proven safe, so the whole
        // group is reported without descending into it.
        if budget.exhausted() {
            found.extend(group);
            return;
        }
        if !changes(group) {
            return;
        }
        if let [only] = group {
            found.insert(*only);
            return;
        }
        let (left, right) = group.split_at(group.len() / 2);
        isolate(left, budget, changes, found);
        isolate(right, budget, changes, found);
    }

    let mut found = HashSet::new();
    isolate(candidates, budget, &changes, &mut found);

    // Spaces that are harmless alone can still change the structure together (the two
    // spaces of a trailing pair, say). Re-test the remainder, one by one when needed,
    // and give up on whatever still interacts.
    let mut remaining: Vec<usize> = candidates.iter().copied().filter(|c| !found.contains(c)).collect();
    if budget.exhausted() {
        found.extend(remaining);
        return found;
    }
    if changes(&remaining) {
        for &offset in &remaining {
            if budget.exhausted() {
                break;
            }
            if changes(&[offset]) {
                found.insert(offset);
            }
        }
        remaining.retain(|c| !found.contains(c));
        if changes(&remaining) {
            found.extend(remaining);
        }
    }
    found
}

/// Byte offsets, at line starts and ascending, where each top-level block of `content`
/// (and each item of a top-level list) begins. The first entry is always 0.
fn top_level_block_starts(content: &str) -> Vec<usize> {
    let mut starts = vec![0];
    let mut depth = 0usize;
    for (event, range) in Parser::new_ext(content, rumdl_parser_options_for(content)).into_offset_iter() {
        match event {
            Event::Start(tag) => {
                // The items of a top-level list are checked separately too: a list is
                // often most of a document.
                if depth == 0 || (depth == 1 && matches!(tag, Tag::Item)) {
                    starts.push(range.start);
                }
                depth += 1;
            }
            Event::End(_) => depth = depth.saturating_sub(1),
            _ if depth == 0 => starts.push(range.start),
            _ => {}
        }
    }
    for start in &mut starts {
        *start = content[..*start].rfind('\n').map_or(0, |i| i + 1);
    }
    starts.sort_unstable();
    starts.dedup();
    starts
}

/// The offsets in `candidates` (sorted ascending) whose replacement by an ASCII space
/// would change how `content` parses, either alone or together with the others.
///
/// Each top-level block is checked on its own text, so a probe costs a parse of one block
/// rather than of the document. A change can still reach across blocks (a link
/// reference definition whose title is read differently, a fence that opens), so the
/// spaces judged safe are then checked together against the whole document, and
/// isolated there when that fails. Both stages draw on a parse budget; whatever it
/// cannot cover is returned as changing the structure.
fn spaces_changing_structure(content: &str, candidates: &[usize]) -> HashSet<usize> {
    if candidates.is_empty() {
        return HashSet::new();
    }
    let starts = top_level_block_starts(content);
    let budget = ParseBudget::for_document(content);
    let mut found = HashSet::new();
    let mut from = 0;
    for (index, &start) in starts.iter().enumerate() {
        let end = starts.get(index + 1).copied().unwrap_or(content.len());
        let upto = from + candidates[from..].partition_point(|&c| c < end);
        let block = &candidates[from..upto];
        from = upto;
        if block.is_empty() {
            continue;
        }
        let local: Vec<usize> = block.iter().map(|&c| c - start).collect();
        found.extend(
            isolate_structure_changes(&content[start..end], &local, &budget)
                .into_iter()
                .map(|c| c + start),
        );
    }

    let safe: Vec<usize> = candidates.iter().copied().filter(|c| !found.contains(c)).collect();
    if !safe.is_empty() {
        found.extend(isolate_structure_changes(
            content,
            &safe,
            &ParseBudget::for_document(content),
        ));
    }
    found
}

/// Rule MD088: Look-alike punctuation.
#[derive(Debug, Clone)]
pub struct MD088QuotesDashes {
    config: MD088Config,
}

impl Default for MD088QuotesDashes {
    fn default() -> Self {
        Self::from_config_struct(MD088Config::default())
    }
}

impl MD088QuotesDashes {
    fn from_config_struct(config: MD088Config) -> Self {
        Self { config }
    }

    #[inline]
    fn is_allowed(&self, c: char) -> bool {
        self.config.allow.contains(&c)
    }

    #[inline]
    fn replacement_for(&self, c: char) -> Option<&'static str> {
        if self.is_allowed(c) {
            return None;
        }

        // U+02BC MODIFIER LETTER APOSTROPHE is deliberately absent. It is a
        // Modifier_Letter, not punctuation: Crimean Tatar, Nenets and Chechen spell
        // words with it, so rewriting it to ASCII changes a word rather than its
        // typography. U+02BB, the Hawaiian okina, is the same category and is absent
        // for the same reason. The guillemets and the CJK quotation marks
        // U+301D, U+301E and U+301F are absent too: they are the quotation marks
        // of their languages, not look-alikes of the ASCII ones.
        match c {
            '\u{2018}' | '\u{2019}' | '\u{201A}' | '\u{201B}' | '\u{2032}' | '\u{2035}'
                if self.config.normalize_quotes =>
            {
                Some("'")
            }
            '\u{201C}' | '\u{201D}' | '\u{201E}' | '\u{201F}' | '\u{2033}' | '\u{2036}'
                if self.config.normalize_quotes =>
            {
                Some("\"")
            }
            '\u{2010}' | '\u{2011}' | '\u{2012}' | '\u{2013}' | '\u{2014}' | '\u{2015}'
                if self.config.normalize_dashes =>
            {
                Some("-")
            }
            c if self.config.normalize_spaces && space_name(c).is_some() => Some(" "),
            _ => None,
        }
    }

    #[inline]
    fn has_target_char(&self, ctx: &LintContext) -> bool {
        ctx.content.chars().any(|c| self.replacement_for(c).is_some())
    }
}

impl Rule for MD088QuotesDashes {
    fn name(&self) -> &'static str {
        "MD088"
    }

    fn description(&self) -> &'static str {
        "Quotes and dashes should be replaced with ASCII equivalents"
    }

    fn category(&self) -> RuleCategory {
        RuleCategory::Whitespace
    }

    fn fix_capability(&self) -> FixCapability {
        FixCapability::FullyFixable
    }

    fn should_skip(&self, ctx: &LintContext) -> bool {
        ctx.content.is_empty() || !self.has_target_char(ctx)
    }

    fn check(&self, ctx: &LintContext) -> LintResult {
        let mut warnings = Vec::new();
        // (warning index, absolute byte) of each space finding that carries a fix.
        let mut space_fixes: Vec<(usize, usize)> = Vec::new();

        // Computed for the first quote finding of the document and shared by the rest.
        let mut html: Option<Vec<Range<usize>>> = None;
        let mut raw_text_elements: Option<Vec<Range<usize>>> = None;
        let mut jsx_tags: Option<Option<Range<usize>>> = None;
        let mut container_html: Option<Vec<Range<usize>>> = None;
        let mut python_markdown_raw: Option<Vec<bool>> = None;
        let mut kramdown_raw: Option<Vec<bool>> = None;
        let mut python_markdown_tags: Option<Vec<Range<usize>>> = None;
        let mut attribute_lists: Option<Vec<Range<usize>>> = None;

        let body_start = match ctx.front_matter_end_line() {
            0 => 0,
            end => ctx.lines.get(end).map_or(ctx.content.len(), |line| line.byte_offset),
        };

        let mut lines = ctx.filtered_lines();
        if !self.config.check_frontmatter {
            lines = lines.skip_front_matter();
        }
        if !self.config.code_blocks {
            lines = lines.skip_code_blocks();
        }
        for line in lines {
            let literal_line = line.line_info.in_front_matter || line.line_info.in_code_block;
            // Computed for the first finding that needs them and shared by the rest.
            let mut safe_space_runs: Option<Vec<Range<usize>>> = None;
            for (char_idx, (byte_idx, c)) in line.content.char_indices().enumerate() {
                let Some(replacement) = self.replacement_for(c) else {
                    continue;
                };

                let absolute_byte = line.line_info.byte_offset + byte_idx;
                if ctx.is_in_obsidian_comment(absolute_byte) {
                    continue;
                }
                let primary_literal = literal_line || ctx.is_byte_offset_in_code_span(absolute_byte);
                // Keep math notation such as primes out of code diagnostics
                // even if a reader without math sees backticks inside it.
                if !primary_literal && is_in_math_context(ctx, absolute_byte) {
                    continue;
                }

                // A code span can extend past a dollar sign that ends math.
                let report_only = primary_literal || ctx.is_in_code_span_byte_with_or_without_math(absolute_byte);
                if report_only && !literal_line && !self.config.code_blocks {
                    continue;
                }

                let column = char_idx + 1;
                let space_name = space_name(c);
                let structural_risk = !report_only
                    && space_name.is_some()
                    && (ctx.is_in_html_tag(absolute_byte)
                        || !in_runs(
                            safe_space_runs.get_or_insert_with(|| structure_keeping_space_runs(line.content)),
                            byte_idx,
                        ));
                // An attribute value is delimited by ASCII quotes, so an ASCII quote
                // written into a tag can end the value early.
                // The source of a `<script>` or `<style>` element delimits its strings
                // with ASCII quotes. `Some(true)` is a script, `Some(false)` a style.
                let raw_text_element = if !report_only && matches!(replacement, "'" | "\"") {
                    let elements = raw_text_elements.get_or_insert_with(|| {
                        if ctx.has_mdx_parse() {
                            // The MDX parser gives the exact tags, and a `<script>` or
                            // `<style>` element among them still holds source code.
                            let tags: Vec<Range<usize>> = ctx
                                .html_tags()
                                .iter()
                                .map(|tag| tag.byte_offset..tag.byte_end)
                                .collect();
                            return raw_text_element_ranges(ctx.parser_input(), &tags);
                        }
                        let html = html.get_or_insert_with(|| html_ranges(ctx.parser_input(), body_start));
                        // The Markdown parser reads a MkDocs container body as code,
                        // so the raw HTML in it comes from reading it dedented.
                        let container = container_html.get_or_insert_with(|| mkdocs_container_html_ranges(ctx));
                        // Python-Markdown passes on tags CommonMark reads as text,
                        // outside code.
                        let python_markdown = if ctx.flavor == crate::config::MarkdownFlavor::MkDocs {
                            python_markdown_tags
                                .get_or_insert_with(|| python_markdown_tag_ranges(ctx, body_start))
                                .as_slice()
                        } else {
                            &[]
                        };
                        if container.is_empty() && python_markdown.is_empty() {
                            raw_text_element_ranges(ctx.parser_input(), html)
                        } else {
                            // A tag written as a link destination is none to Python-Markdown.
                            let destinations = link_destination_ranges(ctx);
                            let mut runs: Vec<Range<usize>> = html
                                .iter()
                                .chain(container.iter())
                                .chain(python_markdown.iter().filter(|run| {
                                    !in_runs(&destinations, run.start) && !ctx.is_in_reference_def(run.start)
                                }))
                                .filter(|run| !ctx.is_in_code_block_or_span(run.start))
                                .cloned()
                                .collect();
                            runs.sort_unstable_by_key(|run| run.start);
                            // The readings overlap where they agree; one range stands for both.
                            runs.dedup_by(|next, kept| {
                                let overlaps = next.start < kept.end;
                                if overlaps {
                                    kept.end = kept.end.max(next.end);
                                }
                                overlaps
                            });
                            raw_text_element_ranges(ctx.parser_input(), &runs)
                        }
                    });
                    let index = elements.partition_point(|element| element.end <= absolute_byte);
                    elements
                        .get(index)
                        .filter(|element| element.start <= absolute_byte)
                        .map(|element| {
                            ctx.content.as_bytes()[element.start + 1..]
                                .get(..6)
                                .is_some_and(|name| name.eq_ignore_ascii_case(b"script"))
                        })
                } else {
                    None
                };
                let quote_in_html = !report_only && matches!(replacement, "'" | "\"") && {
                    let in_tag = ctx.is_in_html_tag(absolute_byte) || ctx.is_in_jsx_component_tag(absolute_byte);
                    if ctx.has_mdx_parse() {
                        // The MDX parser gives the exact tags; the text between them
                        // is prose, also where CommonMark reads an HTML block.
                        in_tag
                    } else {
                        in_runs(
                            html.get_or_insert_with(|| html_ranges(ctx.parser_input(), body_start)),
                            absolute_byte,
                        )
                        // In MDX that does not parse, the end of a tag is a guess.
                        || (ctx.flavor.supports_jsx()
                            && (in_tag
                                || jsx_tags
                                    .get_or_insert_with(|| jsx_tag_range(ctx.parser_input(), body_start))
                                    .as_ref()
                                    .is_some_and(|range| range.contains(&absolute_byte))))
                        || (line.line_info.in_mkdocs_container()
                            && in_runs(
                                container_html.get_or_insert_with(|| mkdocs_container_html_ranges(ctx)),
                                absolute_byte,
                            ))
                        // Python-Markdown keeps an element raw across blank lines,
                        // where CommonMark's HTML block has already ended, and reads
                        // tags CommonMark does not.
                        || (ctx.flavor == crate::config::MarkdownFlavor::MkDocs
                            && (python_markdown_raw
                                .get_or_insert_with(|| ctx.python_markdown_raw_html_lines())
                                .get(line.line_num - 1)
                                .copied()
                                .unwrap_or(false)
                                || in_runs(
                                    python_markdown_tags
                                        .get_or_insert_with(|| python_markdown_tag_ranges(ctx, body_start)),
                                    absolute_byte,
                                )))
                        // So does kramdown.
                        || (ctx.flavor == crate::config::MarkdownFlavor::Kramdown
                            && kramdown_raw
                                .get_or_insert_with(|| ctx.kramdown_raw_html_lines())
                                .get(line.line_num - 1)
                                .copied()
                                .unwrap_or(false))
                    }
                };
                // So is a value in an attribute list, in the flavors that read one.
                let quote_in_attribute_list = !report_only
                    && matches!(replacement, "'" | "\"")
                    && (ctx.flavor.supports_attr_lists() || ctx.flavor.is_pandoc_compatible())
                    && in_runs(
                        attribute_lists.get_or_insert_with(|| {
                            let syntax = if ctx.flavor.is_pandoc_compatible() {
                                AttributeSyntax::Pandoc
                            } else if ctx.flavor == crate::config::MarkdownFlavor::MkDocs {
                                AttributeSyntax::PythonMarkdown
                            } else if ctx.flavor == crate::config::MarkdownFlavor::Kramdown {
                                AttributeSyntax::Kramdown
                            } else {
                                AttributeSyntax::Hugo
                            };
                            attribute_list_ranges(ctx.parser_input(), syntax, |byte| ctx.is_in_code_block_or_span(byte))
                        }),
                        absolute_byte,
                    );
                // MDX module source and expressions are JavaScript, where a string is
                // delimited by ASCII quotes.
                let quote_in_script = !report_only
                    && matches!(replacement, "'" | "\"")
                    && ctx.flavor.supports_jsx()
                    && (line.line_info.in_esm_block || ctx.is_in_jsx_expression(absolute_byte));
                let quote_in_template =
                    !report_only && matches!(replacement, "'" | "\"") && ctx.is_inside_template_code(absolute_byte);
                let fix = if report_only
                    || ctx.is_in_link(absolute_byte)
                    || ctx.is_in_bare_url(absolute_byte)
                    || ctx.is_in_unresolved_autoref_identifier(absolute_byte)
                    || structural_risk
                    || quote_in_html
                    || quote_in_attribute_list
                    || quote_in_script
                    || quote_in_template
                    || raw_text_element.is_some()
                {
                    None
                } else {
                    Some(Fix::new(
                        absolute_byte..absolute_byte + c.len_utf8(),
                        replacement.to_string(),
                    ))
                };

                // A space is invisible, so the diagnostic names the code point rather
                // than printing the character.
                let message = match space_name {
                    Some(name) => {
                        let mut message = format!(
                            "Unicode space {} ({}) should be replaced with an ASCII space",
                            unicode::format_codepoint(c),
                            name
                        );
                        if structural_risk {
                            message.push_str(STRUCTURE_RISK_NOTE);
                        }
                        message
                    }
                    None => {
                        let mut message = format!(
                            "Unicode character {} ({}) should be replaced with {}",
                            c,
                            unicode::format_codepoint(c),
                            replacement
                        );
                        if quote_in_script || raw_text_element == Some(true) {
                            message.push_str(SCRIPT_NOTE);
                        } else if raw_text_element == Some(false) {
                            message.push_str(STYLE_NOTE);
                        } else if quote_in_html {
                            message.push_str(HTML_NOTE);
                        } else if quote_in_template {
                            message.push_str(TEMPLATE_NOTE);
                        } else if quote_in_attribute_list {
                            message.push_str(ATTR_LIST_NOTE);
                        }
                        message
                    }
                };

                if space_name.is_some() && fix.is_some() {
                    space_fixes.push((warnings.len(), absolute_byte));
                }
                warnings.push(LintWarning {
                    rule_name: Some(self.name().to_string()),
                    line: line.line_num,
                    column,
                    end_line: line.line_num,
                    end_column: column + 1,
                    severity: Severity::Warning,
                    message,
                    fix,
                });
            }
        }

        // The cheap checks above only rule spaces out. A fix is kept when the parser
        // reads the document the same way with the space replaced.
        if !space_fixes.is_empty() {
            let offsets: Vec<usize> = space_fixes.iter().map(|&(_, offset)| offset).collect();
            let unsafe_offsets = spaces_changing_structure(ctx.parser_input(), &offsets);
            for (index, offset) in space_fixes {
                if unsafe_offsets.contains(&offset) {
                    let warning = &mut warnings[index];
                    warning.fix = None;
                    warning.message.push_str(STRUCTURE_RISK_NOTE);
                }
            }
        }

        Ok(warnings)
    }

    fn fixes_from_diagnostics(&self) -> bool {
        true
    }

    fn fix(&self, ctx: &LintContext) -> Result<String, LintError> {
        if self.should_skip(ctx) {
            return Ok(ctx.content.to_string());
        }

        let warnings = self.check(ctx)?;
        if warnings.is_empty() {
            return Ok(ctx.content.to_string());
        }

        let warnings =
            crate::utils::fix_utils::filter_warnings_by_inline_config(warnings, ctx.inline_config(), self.name());
        crate::utils::fix_utils::apply_warning_fixes(ctx.content, &warnings)
            .map_err(crate::rule::LintError::InvalidInput)
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    crate::impl_rule_config_methods!(MD088Config);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Config, MarkdownFlavor};

    #[test]
    fn test_detects_and_fixes_single_and_double_quotes_look_alikes() {
        let rule = MD088QuotesDashes::default();
        let ctx = LintContext::new("It\u{2019}s \u{201C}fine\u{201D}.", MarkdownFlavor::Standard, None);

        let warnings = rule.check(&ctx).unwrap();
        assert_eq!(warnings.len(), 3);
        assert!(warnings.iter().all(|w| w.fix.is_some()));

        let fixed = rule.fix(&ctx).unwrap();
        assert_eq!(fixed, "It's \"fine\".");
    }

    #[test]
    fn test_detects_and_fixes_dash_look_alikes() {
        let rule = MD088QuotesDashes::from_config_struct(MD088Config {
            normalize_dashes: true,
            ..Default::default()
        });
        let ctx = LintContext::new(
            "Dash variants: \u{2010}\u{2011}\u{2012}\u{2013}\u{2014}\u{2015}",
            MarkdownFlavor::Standard,
            None,
        );

        let warnings = rule.check(&ctx).unwrap();
        assert_eq!(warnings.len(), 6);
        assert!(warnings.iter().all(|w| w.fix.is_some()));

        let fixed = rule.fix(&ctx).unwrap();
        assert_eq!(fixed, "Dash variants: ------");
    }

    #[test]
    fn test_detects_and_fixes_reversed_prime_marks() {
        let rule = MD088QuotesDashes::default();
        let ctx = LintContext::new("Marks: a\u{2035} and b\u{2036}", MarkdownFlavor::Standard, None);

        let warnings = rule.check(&ctx).unwrap();
        assert_eq!(warnings.len(), 2);
        assert!(warnings.iter().all(|w| w.fix.is_some()));

        assert_eq!(rule.fix(&ctx).unwrap(), "Marks: a' and b\"");
    }

    #[test]
    fn test_cjk_quotation_marks_are_left_alone() {
        let rule = MD088QuotesDashes::default();
        let content = "\u{301D}\u{5F15}\u{7528}\u{301E} and \u{301D}\u{5F15}\u{7528}\u{301F}";
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);

        assert!(rule.check(&ctx).unwrap().is_empty());
        assert_eq!(rule.fix(&ctx).unwrap(), content);
    }

    #[test]
    fn test_detects_and_fixes_prime_marks() {
        let rule = MD088QuotesDashes::default();
        let ctx = LintContext::new("Sizes: 6\u{2032} and 8\u{2033}", MarkdownFlavor::Standard, None);

        let warnings = rule.check(&ctx).unwrap();
        assert_eq!(warnings.len(), 2);
        assert!(warnings.iter().all(|w| w.fix.is_some()));

        let fixed = rule.fix(&ctx).unwrap();
        assert_eq!(fixed, "Sizes: 6' and 8\"");
    }

    #[test]
    fn test_modifier_letters_are_spelling_not_typography() {
        // U+02BC and U+02BB are Modifier_Letter, so they spell words rather than quote
        // them. Rewriting either to ASCII would change `Qaradenʼiz` into a different
        // word, which no `allow` entry should be needed to prevent.
        let rule = MD088QuotesDashes::default();
        let content = "Qaraden\u{02BC}iz and Hawai\u{02BB}i.";
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);

        assert!(
            rule.check(&ctx).unwrap().is_empty(),
            "a modifier letter is part of a word's spelling"
        );
        assert_eq!(rule.fix(&ctx).unwrap(), content, "fix must not respell the words");

        // Control: a real quotation mark in the same sentence is still normalized.
        let ctx = LintContext::new("Qaraden\u{02BC}iz \u{2019}s.", MarkdownFlavor::Standard, None);
        assert_eq!(rule.check(&ctx).unwrap().len(), 1);
        assert_eq!(rule.fix(&ctx).unwrap(), "Qaraden\u{02BC}iz 's.");
    }

    #[test]
    fn test_skips_math() {
        // In math, `′` and `″` are prime and double prime. ASCII `'` renders as a prime
        // but `"` does not, so normalizing changes the notation the reader sees.
        let rule = MD088QuotesDashes::default();
        let content = "Prose \u{2019}quote.\n\n$$\nx\u{2032} = y\u{2033}\n$$\n\nInline $a\u{2033}$ too.\n";
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);

        let warnings = rule.check(&ctx).unwrap();
        assert_eq!(
            warnings.len(),
            1,
            "only the prose quote is a finding, got {warnings:#?}"
        );
        assert_eq!(warnings[0].line, 1);
        assert_eq!(
            rule.fix(&ctx).unwrap(),
            "Prose 'quote.\n\n$$\nx\u{2032} = y\u{2033}\n$$\n\nInline $a\u{2033}$ too.\n"
        );

        // Control: the same primes outside math are still normalized, so the guard is
        // about math and not about primes.
        let ctx = LintContext::new("Sizes: 6\u{2032} and 8\u{2033}.", MarkdownFlavor::Standard, None);
        assert_eq!(rule.check(&ctx).unwrap().len(), 2);
        assert_eq!(rule.fix(&ctx).unwrap(), "Sizes: 6' and 8\".");
    }

    #[test]
    fn test_skips_inline_code_spans() {
        let rule = MD088QuotesDashes::default();
        let content = "Prose \u{2019}quote and `code \u{2019}quote`";
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);

        let warnings = rule.check(&ctx).unwrap();
        assert_eq!(warnings.len(), 1);
        assert_eq!(warnings[0].column, 7);
        assert_eq!(rule.fix(&ctx).unwrap(), "Prose 'quote and `code \u{2019}quote`");
    }

    #[test]
    fn code_crossing_a_math_delimiter_is_never_rewritten() {
        let input = "é $x`a$ “q”x\u{2014}y\u{a0}b` and it’s\r\n\r\n$x`“math”`$\r\n";
        let ctx = LintContext::new(input, MarkdownFlavor::Standard, None);
        for code_blocks in [false, true] {
            let rule = MD088QuotesDashes::from_config_struct(MD088Config {
                code_blocks,
                normalize_spaces: true,
                normalize_dashes: true,
                ..Default::default()
            });
            let warnings = rule.check(&ctx).unwrap();
            let findings: Vec<_> = warnings.iter().map(|w| (w.line, w.column, w.fix.is_some())).collect();
            if code_blocks {
                assert_eq!(
                    findings,
                    [
                        (1, 9, false),
                        (1, 11, false),
                        (1, 13, false),
                        (1, 15, false),
                        (1, 25, true)
                    ]
                );
            } else {
                assert_eq!(findings, [(1, 25, true)]);
            }
            assert_eq!(rule.fix(&ctx).unwrap(), input.replace("it’s", "it's"));
        }
    }

    #[test]
    fn test_skips_fenced_and_indented_code_blocks() {
        let rule = MD088QuotesDashes::default();
        let content = r#"
This is a ‘quote in prose’.

```
This is a ‘quote in fenced code block’
```

    This is a ‘quote in indented code block’
"#;
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);

        let warnings = rule.check(&ctx).unwrap();
        assert_eq!(warnings.len(), 2);
        assert_eq!(
            rule.fix(&ctx).unwrap(),
            r#"
This is a 'quote in prose'.

```
This is a ‘quote in fenced code block’
```

    This is a ‘quote in indented code block’
"#
        );
    }

    #[test]
    fn test_no_findings_for_plain_ascii_quotes() {
        let rule = MD088QuotesDashes::default();
        let content = "He said, \"it's fine\".";
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);

        let warnings = rule.check(&ctx).unwrap();
        assert!(warnings.is_empty());
        assert_eq!(rule.fix(&ctx).unwrap(), content);
    }

    #[test]
    fn test_allow_list_keeps_configured_codepoints() {
        let config: Config = toml::from_str(
            r#"
            [MD088]
            allow = ["U+2019", "U+2014"]
            "#,
        )
        .unwrap();

        let rule = MD088QuotesDashes::from_config(&config);
        let rule = rule.as_any().downcast_ref::<MD088QuotesDashes>().unwrap();

        let content = "It\u{2019}s \u{2014} and \u{201C}quoted\u{201D}";
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let fixed = rule.fix(&ctx).unwrap();

        assert_eq!(fixed, "It\u{2019}s \u{2014} and \"quoted\"");
    }

    #[test]
    fn test_reports_but_does_not_fix_bare_urls() {
        let config: Config = toml::from_str(
            r#"
            [MD088]
            normalize-quotes = true
            normalize-dashes = true
            "#,
        )
        .unwrap();

        let rule = MD088QuotesDashes::from_config(&config);
        let rule = rule.as_any().downcast_ref::<MD088QuotesDashes>().unwrap();

        let content = "Visit https://this\u{2010}site.com and \u{201C}enjoy\u{201D}!.";
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);

        let warnings = rule.check(&ctx).unwrap();
        assert_eq!(warnings.len(), 3, "Expected 3 warnings, got {warnings:#?}");

        let url_warning = warnings.iter().find(|w| w.column > 10).unwrap();
        assert!(url_warning.fix.is_none());

        let fixed = rule.fix(&ctx).unwrap();
        assert_eq!(fixed, "Visit https://this\u{2010}site.com and \"enjoy\"!.");
    }

    #[test]
    fn test_reports_but_does_not_fix_findings_in_link_destinations() {
        let rule = MD088QuotesDashes::from_config_struct(MD088Config {
            normalize_quotes: true,
            normalize_dashes: true,
            ..Default::default()
        });
        let rule = rule.as_any().downcast_ref::<MD088QuotesDashes>().unwrap();

        let content = "[link](https://example\u{2010}\u{2018}.com) and prose \u{2010}.";
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);

        let warnings = rule.check(&ctx).unwrap();
        assert_eq!(warnings.len(), 3, "Expected 3 warnings, got {warnings:#?}");

        let fixed = rule.fix(&ctx).unwrap();
        assert_eq!(fixed, "[link](https://example\u{2010}\u{2018}.com) and prose -.");
    }

    fn quotes_and_dashes_rule() -> MD088QuotesDashes {
        MD088QuotesDashes::from_config_struct(MD088Config {
            normalize_quotes: true,
            normalize_dashes: true,
            ..Default::default()
        })
    }

    /// Asserts that every finding in `content` is reported without a fix, with the
    /// HTML note, and that fixing leaves the document as written.
    fn assert_quotes_left_alone(content: &str, flavor: MarkdownFlavor) {
        assert_quotes_left_alone_with(content, flavor, HTML_NOTE);
    }

    fn assert_quotes_left_alone_with(content: &str, flavor: MarkdownFlavor, note: &str) {
        let rule = quotes_and_dashes_rule();
        let ctx = LintContext::new(content, flavor, None);
        let warnings = rule.check(&ctx).unwrap();
        assert!(!warnings.is_empty(), "the quotes are still reported in {content:?}");
        for warning in &warnings {
            assert!(warning.fix.is_none(), "no fix in {content:?}: {warning:#?}");
            assert!(warning.message.ends_with(note), "{content:?}: {}", warning.message);
        }
        assert_eq!(rule.fix(&ctx).unwrap(), content);
    }

    #[test]
    fn test_quotes_inside_html_are_reported_without_fix() {
        // An ASCII quote written into an attribute value closes or unbalances it.
        for content in [
            "Text <span title=\"Size: 8\u{2033} and \u{201C}q\u{201D}\">x</span> end.",
            "<div title=\"x\u{201D}\">\n\nbody\n\n</div>",
            "Text <span title='it\u{2019}s'>x</span> end.",
            "Text <span\n  title=\"a \u{2035}b\u{2036}\">x</span> end.",
            // A tag continued on the next line of a container.
            "> Text <span\n> title=\"8\u{2036} wide\">z</span>",
            "> <div\n> title=\"8\u{2036} wide\">\n> z\n> </div>",
            "- item <span\n  title='it\u{2019}s'>z</span>",
            // Markup earlier in an HTML block does not change how a later tag is read.
            "<div>\n<textarea><!--</textarea>\n<span title=\"8\u{2036} wide\">z</span>\n</div>\n",
            "<div>\n<!-->\n<span title=\"8\u{2036} wide\">z</span>\n</div>\n",
            "<div>\n<!-- <i x=\" -->\n<span title=\"a > b\u{2036} long\">z</span>\n</div>\n",
            "<div title=\"a > b\" data-x=\"8\u{2036}\">\nz\n</div>\n",
            // Nor does front matter.
            "---\nexample: |\n  <!--\n---\n\nText <span title=\"8\u{2036} wide\">z</span>\n",
        ] {
            assert_quotes_left_alone(content, MarkdownFlavor::Standard);
        }
        // Python-Markdown keeps an element raw across blank lines, an attribute
        // value included, where CommonMark's HTML block ends at the first one.
        assert_quotes_left_alone(
            "<div>\n<p title=\"a\n\nb \u{2036} c\">x</p>\n</div>\n",
            MarkdownFlavor::MkDocs,
        );
        // So does kramdown, and the prose after the element is still fixed.
        let ctx = LintContext::new(
            "<div>\n<span title=\"foo\n\n8\u{2036} wide\">z</span>\n</div>\n\nSay \u{201C}q\u{201D}\n",
            MarkdownFlavor::Kramdown,
            None,
        );
        assert_eq!(
            quotes_and_dashes_rule().fix(&ctx).unwrap(),
            "<div>\n<span title=\"foo\n\n8\u{2036} wide\">z</span>\n</div>\n\nSay \"q\"\n"
        );
        // Python-Markdown reads a tag with an attribute name CommonMark does not
        // take, such as `@click`, as HTML; the text after it is prose.
        assert_quotes_left_alone(
            "Text <button @click=\"toggle\" title=\"Size 8\u{2036} wide\">OK</button>.\n",
            MarkdownFlavor::MkDocs,
        );
        assert_quotes_left_alone(
            "Text <button\n@click=\"toggle\" title=\"8\u{2036}\">OK</button>.\n",
            MarkdownFlavor::MkDocs,
        );
        let ctx = LintContext::new(
            "Text <b @x=\"1\">Say \u{201C}q\u{201D}</b>\n\n<b\n\n@x=\"\u{201C}\">\n",
            MarkdownFlavor::MkDocs,
            None,
        );
        assert_eq!(
            quotes_and_dashes_rule().fix(&ctx).unwrap(),
            "Text <b @x=\"1\">Say \"q\"</b>\n\n<b\n\n@x=\"\"\">\n"
        );
        // A code span is read before a tag, so a tag starting or ending in one is
        // text and the quotes beside it are prose.
        for (content, fixed) in [
            (
                "Use `<span title=\"` around \u{201C}example\u{201D} and `\">`.\n",
                "Use `<span title=\"` around \"example\" and `\">`.\n",
            ),
            (
                "Use `<span title=\"` around \u{201C}example\u{201D}\">.\n",
                "Use `<span title=\"` around \"example\"\">.\n",
            ),
            (
                "Text <b @x=\"a \u{201C}q\u{201D} `\">` b.\n",
                "Text <b @x=\"a \"q\" `\">` b.\n",
            ),
        ] {
            let ctx = LintContext::new(content, MarkdownFlavor::MkDocs, None);
            assert_eq!(quotes_and_dashes_rule().fix(&ctx).unwrap(), fixed, "{content:?}");
        }
        // A comment within prose is inline, so the prose around it is fixed
        // also in a document that holds HTML blocks.
        let ctx = LintContext::new(
            "Text <!-- note --> \u{201C}prose\u{201D}\n\n<div></div>\n",
            MarkdownFlavor::MkDocs,
            None,
        );
        assert_eq!(
            quotes_and_dashes_rule().fix(&ctx).unwrap(),
            "Text <!-- note --> \"prose\"\n\n<div></div>\n"
        );
        // Markdown inside an element with a `markdown` attribute is prose.
        let ctx = LintContext::new(
            "<div markdown>\n\nSay \u{201C}q\u{201D}.\n\n</div>\n",
            MarkdownFlavor::MkDocs,
            None,
        );
        assert_eq!(
            quotes_and_dashes_rule().fix(&ctx).unwrap(),
            "<div markdown>\n\nSay \"q\".\n\n</div>\n"
        );
    }

    #[test]
    fn test_quotes_inside_jsx_tags_are_reported_without_fix() {
        // A JSX tag runs past a `>` inside an expression, where the Markdown parser
        // ends the tag.
        for content in [
            "<Card title=\"Size 8\u{2036} wide\" />\n",
            "<Card when={a > b} title=\"Size 8\u{2036} wide\" />\n",
            "Text <Card when={a > b} title=\"Size 8\u{2036} wide\" /> end.\n",
            "Text <span test={x > y} title=\"8\u{2036} wide\" /> end.\n",
            "Text <Card val={`x} > y`} title=\"8\u{2036} wide\" /> end.\n",
            "<Card\n  when={a > b}\n  title=\"8\u{2036} wide\"\n/>\n",
            "<\u{c9}tiquette title=\"Size 8\u{2036} wide\" />\n",
            "<Widget\n  size={3}\n\n  label=\"8\u{2036} wide\"\n/>\n",
            "<Card\n  when={a > b}\n\n  title=\"8\u{2036} wide\"\n/>\n",
            "<span\n  data-n={3}\n\n  title=\"8\u{2036} wide\"\n>x</span>\n",
            "<div\n\n  title=\"8\u{2036} wide\"\n>\n\nx\n\n</div>\n",
            "Text <_card title=\"Size 8\u{2036} wide\" /> end.\n",
        ] {
            assert_quotes_left_alone(content, MarkdownFlavor::MDX);
        }
    }

    #[test]
    fn test_quotes_inside_mdx_javascript_are_reported_without_fix() {
        for content in [
            "Use {\"length: 8\u{2036}\"} here.\n",
            "export const title = \"Size: 8\u{2036} wide\";\n\n# Hi\n",
            "import x from \"./8\u{2036}.js\";\n\n# Hi\n",
            "<Card title={\"8\u{2036} wide\"} />\n",
        ] {
            assert_quotes_left_alone_with(content, MarkdownFlavor::MDX, SCRIPT_NOTE);
        }
    }

    #[test]
    fn test_quotes_inside_script_and_style_elements_are_reported_without_fix() {
        // The browser reads the whole element as source up to its end tag, also the
        // text CommonMark reads as a paragraph after an HTML block ends.
        for flavor in [MarkdownFlavor::Standard, MarkdownFlavor::MkDocs] {
            for content in [
                "Sample <script>const unit = \"8\u{2036} wide\";</script> here.\n",
                "Sample <SCRIPT type=\"module\">const unit = '8\u{2032}';</Script> here.\n",
                "<p>A <script>\nlet a = \"8\u{2036} x\";\n\nlet b = \"9\u{2036} y\";\n</script></p>\n",
                "Open <script>\n\nlet b = \"9\u{2036} y\";\n",
                // Only an end tag naming the element in full ends it.
                "Intro <script>const s = \"</scripture>\"; const t = \"6\u{2036}\";</script>\n",
                // An end tag inside the start tag's attribute value ends nothing.
                "A <script data-x=\"</script>\">const x = \"8\u{2036} wide\";</script> b\n",
                // A start tag after an element read as text is one.
                "<textarea>a</textarea> <script>const x = \"8\u{2036} wide\";</script>\n",
                // An end tag in a code span reaches the browser escaped and ends
                // nothing.
                "Text <script>var s = 1; `</script>` and var t = \"8\u{2036}\";</script> end.\n",
            ] {
                assert_quotes_left_alone_with(content, flavor, SCRIPT_NOTE);
            }
            for content in [
                "A <style>p::after { content: \"8\u{2036}\"; }</style> b\n",
                // A second element of the same HTML block.
                "<p>A <script>x</script> <style>p::after { content: \"8\u{2036}\"; }</style></p>\n",
                "A <style>a::after { content: \"</styles>\"; } b::after { content: \"8\u{2036}\"; }</style> c\n",
                "A <style data-x='</style>'>p::after { content: \"8\u{2036}\"; }</style> b\n",
            ] {
                assert_quotes_left_alone_with(content, flavor, STYLE_NOTE);
            }
        }
        // MkDocs reads the body of an admonition as Markdown, its HTML included.
        assert_quotes_left_alone_with(
            "# T\n\n!!! note\n\n    Text <script>const s = \"6\u{2036}\";</script> end.\n",
            MarkdownFlavor::MkDocs,
            SCRIPT_NOTE,
        );
        // Python-Markdown passes on tags CommonMark reads as text, such as one with
        // an `@` attribute.
        assert_quotes_left_alone_with(
            "Before <script @load=\"x\">const msg = \"8\u{2036} wide\";</script> after.\n",
            MarkdownFlavor::MkDocs,
            SCRIPT_NOTE,
        );
        assert_quotes_left_alone_with(
            "Before <style @x>p::after { content: \"8\u{2036}\"; }</style> after.\n",
            MarkdownFlavor::MkDocs,
            STYLE_NOTE,
        );
        // MDX that parses gives the exact tags, and the elements between them still
        // hold source.
        for (content, note) in [
            ("<script>const text = \"8\u{2036} wide\";</script>\n", SCRIPT_NOTE),
            ("Text <script>const t = '8\u{2032}';</script> end.\n", SCRIPT_NOTE),
            ("<style>@import \"8\u{2036}.css\";</style>\n", STYLE_NOTE),
        ] {
            assert!(
                LintContext::new(content, MarkdownFlavor::MDX, None).has_mdx_parse(),
                "{content:?}"
            );
            assert_quotes_left_alone_with(content, MarkdownFlavor::MDX, note);
        }
        let mdx = "<script>x</script>\n\n<Note>Prose \u{201C}q\u{201D}.</Note>\n\nIt\u{2019}s.\n";
        assert!(LintContext::new(mdx, MarkdownFlavor::MDX, None).has_mdx_parse());
        assert_eq!(
            quotes_and_dashes_rule()
                .fix(&LintContext::new(mdx, MarkdownFlavor::MDX, None))
                .unwrap(),
            "<script>x</script>\n\n<Note>Prose \"q\".</Note>\n\nIt's.\n"
        );
        // A tag written as code opens no element.
        let mkdocs = quotes_and_dashes_rule();
        for content in [
            "Code `<script>` and \u{201C}q\u{201D}.\n",
            "```\n<style>\n```\n\nIt\u{2019}s fine.\n",
        ] {
            let fixed = mkdocs
                .fix(&LintContext::new(content, MarkdownFlavor::MkDocs, None))
                .unwrap();
            assert!(!fixed.contains(['\u{201C}', '\u{2019}']), "{content:?} -> {fixed:?}");
        }
        // An end tag the browser reads, in an HTML block whose tags Python-Markdown
        // reads too, ends the element: what follows it is HTML, not JavaScript.
        for content in [
            "<div>\n<script>\nvar a = 1;\n</script =x>\n<p>It\u{2019}s</p>\n</div>\n",
            "!!! note\n\n    <div>\n    <script>\n    var a = 1;\n    </script =x>\n    <p>It\u{2019}s</p>\n    </div>\n",
            // Tags Python-Markdown reads earlier on the end tag's line.
            "<div>\n<script>\nvar a = \"<b>x</b><i>y</i><u>z</u>\";</script =x>\n<p>It\u{2019}s</p>\n</div>\n",
        ] {
            assert_quotes_left_alone_with(content, MarkdownFlavor::MkDocs, HTML_NOTE);
        }
        // Python-Markdown ends an element at an end tag with text after its name.
        let content = "<div>\n<p>x</p>\n</div foo>\n\nIt\u{2019}s prose.\n";
        let fixed = mkdocs
            .fix(&LintContext::new(content, MarkdownFlavor::MkDocs, None))
            .unwrap();
        assert!(fixed.ends_with("It's prose.\n"), "{fixed:?}");
        // Python-Markdown reads a tag written as a link destination as the
        // destination, so no element opens there.
        for content in [
            "See [here](<script>).\n\nIt\u{2019}s prose.\n",
            "See ![pic](<style>).\n\nIt\u{2019}s prose.\n",
            "[doc]: <script>\n\nIt\u{2019}s prose.\n",
        ] {
            let fixed = mkdocs
                .fix(&LintContext::new(content, MarkdownFlavor::MkDocs, None))
                .unwrap();
            assert!(fixed.ends_with("It's prose.\n"), "{content:?} -> {fixed:?}");
        }

        // The element ends at its end tag, and a tag name that only starts with
        // `script` or `style` opens no element.
        let rule = quotes_and_dashes_rule();
        for (content, fixed) in [
            (
                "A <script>x</script> then \u{201C}q\u{201D}.\n",
                "A <script>x</script> then \"q\".\n",
            ),
            (
                "A <SCRIPT>x</Script> then \u{201C}q\u{201D}.\n",
                "A <SCRIPT>x</Script> then \"q\".\n",
            ),
            (
                "A <scripts>\u{201C}q\u{201D}</scripts>.\n",
                "A <scripts>\"q\"</scripts>.\n",
            ),
            ("A <styled>\u{201C}q\u{201D}</styled>.\n", "A <styled>\"q\"</styled>.\n"),
            (
                "Code `<script>` and \u{201C}q\u{201D}.\n",
                "Code `<script>` and \"q\".\n",
            ),
            // Tag text inside a comment or an attribute value starts no element.
            (
                "<!-- example: <script> -->\n\nIt\u{2019}s fine.\n",
                "<!-- example: <script> -->\n\nIt's fine.\n",
            ),
            (
                "<!-- 1 > 0, <script> -->\n\nIt\u{2019}s fine.\n",
                "<!-- 1 > 0, <script> -->\n\nIt's fine.\n",
            ),
            // A comment or a declaration that spans lines is still one.
            (
                "<!--\n<script>\n-->\n\nIt\u{2019}s fine.\n",
                "<!--\n<script>\n-->\n\nIt's fine.\n",
            ),
            (
                "A <!-- x\ny <script> --> b\n\nIt\u{2019}s fine.\n",
                "A <!-- x\ny <script> --> b\n\nIt's fine.\n",
            ),
            (
                "<?php\necho '<script>';\n?>\n\nIt\u{2019}s fine.\n",
                "<?php\necho '<script>';\n?>\n\nIt's fine.\n",
            ),
            (
                "<?php echo '<script>'; ?>\n\nIt\u{2019}s fine.\n",
                "<?php echo '<script>'; ?>\n\nIt's fine.\n",
            ),
            (
                "A <a title=\"1 > 0 <script>\">b</a> then \u{201C}q\u{201D}.\n",
                "A <a title=\"1 > 0 <script>\">b</a> then \"q\".\n",
            ),
            (
                "A <a title = \"1 > 0 <script>\">b</a> then \u{201C}q\u{201D}.\n",
                "A <a title = \"1 > 0 <script>\">b</a> then \"q\".\n",
            ),
            (
                "A <a title=\"<style>\">b</a> then \u{201C}q\u{201D}.\n",
                "A <a title=\"<style>\">b</a> then \"q\".\n",
            ),
        ] {
            let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
            assert_eq!(rule.fix(&ctx).unwrap(), fixed, "{content:?}");
        }
        // Tag text inside an element the browser reads as text starts no element.
        for name in [
            "textarea",
            "TITLE",
            "xmp",
            "iframe",
            "noembed",
            "noframes",
            "noscript",
            "plaintext",
        ] {
            let content = format!("<{name}>Example: <script></{name}>\n\nIt\u{2019}s fine.\n");
            let ctx = LintContext::new(&content, MarkdownFlavor::Standard, None);
            assert_eq!(rule.fix(&ctx).unwrap(), content.replace('\u{2019}', "'"), "{content:?}");
        }
    }

    #[test]
    fn test_quotes_between_parsed_mdx_tags_are_fixed() {
        let rule = quotes_and_dashes_rule();
        for (content, fixed) in [
            (
                "Try <b>\u{201C}quoted\u{201D}</b> today.\n",
                "Try <b>\"quoted\"</b> today.\n",
            ),
            (
                "<Card>\nHe said \u{201C}hello\u{201D}.\n</Card>\n",
                "<Card>\nHe said \"hello\".\n</Card>\n",
            ),
            (
                "<Card a=\"1\" /> then \u{201C}q\u{201D} and <Card b=\"2\" />\n",
                "<Card a=\"1\" /> then \"q\" and <Card b=\"2\" />\n",
            ),
        ] {
            let ctx = LintContext::new(content, MarkdownFlavor::MDX, None);
            assert_eq!(rule.fix(&ctx).unwrap(), fixed, "{content:?}");
        }
    }

    #[test]
    fn test_quotes_in_unparsable_mdx_are_left_alone_up_to_the_last_tag_end() {
        // The unclosed expression makes the document invalid MDX.
        let content = "Broken {expression\n\nText <Card when={a > b} title=\"8\u{2036} wide\" /> end.\n";
        let ctx = LintContext::new(content, MarkdownFlavor::MDX, None);
        assert!(!ctx.has_mdx_parse());
        assert_quotes_left_alone(content, MarkdownFlavor::MDX);

        // A tag continues after a blank line.
        let content = "<Card when={a > b}\n\n  title=\"8\u{2036} wide\"\n/>\n\nBroken {expression\n";
        assert!(!LintContext::new(content, MarkdownFlavor::MDX, None).has_mdx_parse());
        assert_quotes_left_alone(content, MarkdownFlavor::MDX);

        // No tag reaches the text before the first opener or after the last `>`.
        let content = "\u{201C}Before\u{201D} <b>x</b> \u{201C}after\u{201D}.\n\nBroken {expression\n";
        let ctx = LintContext::new(content, MarkdownFlavor::MDX, None);
        assert!(!ctx.has_mdx_parse());
        assert_eq!(
            quotes_and_dashes_rule().fix(&ctx).unwrap(),
            "\"Before\" <b>x</b> \"after\".\n\nBroken {expression\n"
        );
    }

    #[test]
    fn test_quotes_inside_html_in_a_mkdocs_container_are_reported_without_fix() {
        for content in [
            "!!! note\n\n    <span title=\"8\u{2036} wide\">Hello</span>\n",
            "!!! note\n\n    <div\n      title=\"8\u{2036} wide\">\n    x\n    </div>\n",
            "=== \"Tab\"\n\n    !!! note\n\n        <span title=\"8\u{2036} wide\">Hello</span>\n",
            "!!! note\n\n\t<span title=\"8\u{2036} wide\">Hello</span>\n",
            "!!! note\n\n  \t<span title=\"8\u{2036} wide\">Hello</span>\n",
            // A deeper line of an HTML block is HTML at both depths.
            "!!! note\n\n    <div>\n        <b>x</b> <i>y</i> 8\u{2036} wide\n    </div>\n",
            "!!! note\n\n    > Quote <span title=\"8\u{2036}\n    > wide\">Hello</span>\n",
            "=== \"Tab\"\n\n    Text <a href=\"x\" title=\"\u{201C}t\u{201D}\">l</a>\n",
        ] {
            assert_quotes_left_alone(content, MarkdownFlavor::MkDocs);
        }
        assert_quotes_left_alone_with(
            "!!! note\n\n    <script>\n    const size = \"8\u{2036} wide\";\n    </script>\n",
            MarkdownFlavor::MkDocs,
            SCRIPT_NOTE,
        );
        let rule = quotes_and_dashes_rule();
        let content = "!!! note\n\n    Text \u{201C}q\u{201D} <b>x</b>.\n";
        let ctx = LintContext::new(content, MarkdownFlavor::MkDocs, None);
        assert_eq!(rule.fix(&ctx).unwrap(), "!!! note\n\n    Text \"q\" <b>x</b>.\n");
    }

    #[test]
    fn test_quotes_inside_attribute_lists_are_reported_without_fix() {
        // An attribute value is delimited by ASCII quotes, in every flavor that
        // reads attribute lists.
        for (flavor, content) in [
            (MarkdownFlavor::MkDocs, "# Section {title=\"Size: 8\u{2033} wide\"}\n"),
            (MarkdownFlavor::MkDocs, "Text.\n{: title=\"it\u{2019}s\" }\n"),
            (MarkdownFlavor::MkDocs, "[a](/u){title=\"8\u{2036}\"}\n"),
            // Braces right after the element they qualify are a list even with
            // text after them.
            (MarkdownFlavor::Pandoc, "[S]{title=\"8\u{2036} wide\"} more text.\n"),
            // A blank line of the blockquote after the list does not end it.
            (
                MarkdownFlavor::Pandoc,
                "> # Section {title=\"8\u{2036} wide\"}\n>\n> more\n",
            ),
            // Prose braces can hold an element and its list.
            (
                MarkdownFlavor::Pandoc,
                "Text {x=plain [span]{title=\"a\u{201D}b\"}} tail.\n",
            ),
            // A fenced div's closing colons and a heading's closing hashes may
            // follow the list.
            (
                MarkdownFlavor::Pandoc,
                "::: {.note title=\"6\u{2036}\"} :::\nbody\n:::\n",
            ),
            (
                MarkdownFlavor::Quarto,
                "::: {.note title=\"6\u{2036}\"} ::\nbody\n:::\n",
            ),
            (MarkdownFlavor::MkDocs, "# Head {: #id title=\"6\u{2036}\"} ##\n"),
            (MarkdownFlavor::MkDocs, "## Head {#id title=\"6\u{2036}\"} #\n"),
            // A table cell's closing pipe may follow the list.
            (
                MarkdownFlavor::MkDocs,
                "| a | b |\n|---|---|\n| value {title=\"Size: 8\u{2033} wide\"} | x |\n",
            ),
            (MarkdownFlavor::Pandoc, "# Section {title=\"Size: 8\u{2036} wide\"}\n"),
            (
                MarkdownFlavor::Quarto,
                "# Section {#id .c title=\"\u{201C}q\u{201D}\"}\n",
            ),
            (MarkdownFlavor::Kramdown, "Text.\n{: title=\"\u{2018}q\u{2019}\"}\n"),
            (MarkdownFlavor::Hugo, "Text.\n{class=\"a\" title=\"8\u{2033}\"}\n"),
            // A brace inside a quoted value does not end the list.
            (MarkdownFlavor::MkDocs, "# S {title=\"a}b\" data-x=\"8\u{2033}\"}\n"),
            (MarkdownFlavor::MkDocs, "# S {title='a \"b\" }' data-x=\"8\u{2033}\"}\n"),
            (MarkdownFlavor::Hugo, "# S {data-x.y:z=\"8\u{2033}\"}\n"),
            // Python-Markdown and kramdown read bare names before the first value.
            (MarkdownFlavor::MkDocs, "# H {hidden title=\"8\u{2033} wide\"}\n"),
            (MarkdownFlavor::Kramdown, "Text\n{: hidden open title=\"8\u{2033}\"}\n"),
            // Pandoc reads a list across lines, up to a blank line.
            (MarkdownFlavor::Pandoc, "# Demo {#s\n  title=\"8\u{2036} wide\"}\n"),
            // Pandoc reads a list after an escaped backslash at the end of a heading.
            (MarkdownFlavor::Pandoc, "# Heading \\\\{title=\"O\u{201D}Malley\"}\n"),
            (MarkdownFlavor::Pandoc, "> Heading \\\\{title=\"8\u{2036}\"}\n> ===\n"),
            (
                MarkdownFlavor::Quarto,
                "# Demo {#s\n\n  .c}\n\n{#t\n  title=\"8\u{2036}\"}\n",
            ),
            // Python-Markdown reads a key with spaces around its `=`.
            (MarkdownFlavor::MkDocs, "Text.\n{: title = \"8\u{2033}\"}\n"),
            // Python-Markdown reads attribute names that start with any letter.
            (MarkdownFlavor::MkDocs, "# Title {\u{e9}tiquette=\"8\u{2036} wide\"}\n"),
            // Python-Markdown reads a backslash in a value as a literal character,
            // and a name that starts with any character but a space, `=` and `}`.
            (
                MarkdownFlavor::MkDocs,
                "# Heading {title=\"Size: 8\u{2036} on C:\\\"}\n",
            ),
            (MarkdownFlavor::MkDocs, "# H {-foo=\"8\u{2036} wide\"}\n"),
            // Pandoc reads a backslash-escaped quote inside a value, and a line
            // break right after the opening brace.
            (MarkdownFlavor::Pandoc, "[word]{title=\"a \\\" } \u{2036} z\"}\n"),
            (MarkdownFlavor::Pandoc, "[word]{\ntitle=\"a \u{2036} b\"}\n"),
            (MarkdownFlavor::Pandoc, "# H {\n#s title=\"a \u{2036} b\"}\n"),
            // Pandoc reads `-` as the `.unnumbered` class, also before a line break.
            (MarkdownFlavor::Pandoc, "# Head {- title=\"8\u{2036} wide\"}\n"),
            (MarkdownFlavor::Pandoc, "# Head {-\n title=\"a \u{2036} b\"}\n"),
            (MarkdownFlavor::Pandoc, "# X {-#s title=\"8\u{2036} wide\"}\n"),
            (MarkdownFlavor::Pandoc, "# X {-.c title=\"8\u{2036} wide\"}\n"),
            (MarkdownFlavor::Pandoc, "# X {-title=\"8\u{2036} wide\"}\n"),
            // Pandoc continues a list on the next line of its blockquote, also one
            // with fewer quote markers or none.
            (MarkdownFlavor::Pandoc, "> [Span]{\n> title=\"8\u{2036} wide\"}\n"),
            (MarkdownFlavor::Pandoc, "> [Span]{#s\n> title=\"8\u{2036} wide\"}\n"),
            (MarkdownFlavor::Pandoc, "> > [Span]{\n> title=\"8\u{2036} wide\"}\n"),
            (MarkdownFlavor::Pandoc, "> [Span]{\ntitle=\"8\u{2036} wide\"}\n"),
            // The blockquote of a list item starts after its list marker.
            (MarkdownFlavor::Pandoc, "- > [S]{\n  > title=\"8\u{2036} wide\"}\n"),
            (MarkdownFlavor::Pandoc, "1. > [S]{\n   > title=\"8\u{2036} wide\"}\n"),
            (MarkdownFlavor::Pandoc, "- > > [S]{\n  > > title=\"8\u{2036} wide\"}\n"),
            // Outside a blockquote, or deeper than its own, a `>` line is text.
            (MarkdownFlavor::Pandoc, "[x]{title=\"a\n>\nb \u{2036} c\"}\n"),
            (MarkdownFlavor::Pandoc, "> [x]{title=\"a\n> >\nb \u{2036} c\"}\n"),
            // kramdown reads a name that starts with a digit, Python-Markdown one
            // holding any space but an ASCII one.
            (MarkdownFlavor::Kramdown, "# H\n{: 123=\"8\u{2036} wide\"}\n"),
            (MarkdownFlavor::Kramdown, "# H\n{: 1-a=\"8\u{2036} wide\"}\n"),
            (MarkdownFlavor::MkDocs, "# H {key\u{a0}name=\"8\u{2036} wide\"}\n"),
            // Only a quote right after `=` opens a value.
            (
                MarkdownFlavor::MkDocs,
                "# Section {data-name=O'Reilly title=\"8\u{2036} wide\"}\n",
            ),
            (
                MarkdownFlavor::Pandoc,
                "[word]{data-q=say\"hi title=\"8\u{2036} wide\"}\n",
            ),
        ] {
            assert_quotes_left_alone_with(content, flavor, ATTR_LIST_NOTE);
        }
    }

    #[test]
    fn test_quotes_inside_template_code_are_reported_without_fix() {
        // An ASCII quote written into a shortcode parameter or a template string
        // ends it early.
        for (flavor, content) in [
            (MarkdownFlavor::Hugo, "{{< widget title=\"Size: 8\u{2036} wide\" >}}\n"),
            (MarkdownFlavor::Hugo, "{{< widget title=\"Size: 8\u{2033} wide\" >}}\n"),
            (
                MarkdownFlavor::Hugo,
                "Text {{% note title=\"\u{201C}q\u{201D}\" %}} end.\n",
            ),
            (MarkdownFlavor::MkDocs, "Size {{ \"8\u{2033}\" }} wide.\n"),
            (MarkdownFlavor::Standard, "{% set size = \"8\u{2036}\" %}\n"),
        ] {
            assert_quotes_left_alone_with(content, flavor, TEMPLATE_NOTE);
        }
        let rule = quotes_and_dashes_rule();
        let content = "{{< widget >}} and \u{201C}q\u{201D} after.\n";
        let ctx = LintContext::new(content, MarkdownFlavor::Hugo, None);
        assert_eq!(rule.fix(&ctx).unwrap(), "{{< widget >}} and \"q\" after.\n");
    }

    #[test]
    fn test_quotes_outside_attribute_lists_are_fixed() {
        let rule = quotes_and_dashes_rule();
        for (flavor, content, fixed) in [
            // Braces inside a code block open no list after it.
            (
                MarkdownFlavor::Pandoc,
                "```\n{.example\n```\nUse \u{201C}q\u{201D} inside {braces}.\n",
                "```\n{.example\n```\nUse \"q\" inside {braces}.\n",
            ),
            (
                MarkdownFlavor::Pandoc,
                "    {.example\nUse \u{201C}q\u{201D} inside {braces}.\n",
                "    {.example\nUse \"q\" inside {braces}.\n",
            ),
            // A flavor without attribute lists reads the braces as text.
            (
                MarkdownFlavor::Standard,
                "# Section {title=\"8\u{2033}\"}\n",
                "# Section {title=\"8\"\"}\n",
            ),
            (
                MarkdownFlavor::MkDocs,
                "# \u{201C}Quoted\u{201D} {#id}\n",
                "# \"Quoted\" {#id}\n",
            ),
            (
                MarkdownFlavor::MkDocs,
                "{#id} after \u{201C}q\u{201D}\n",
                "{#id} after \"q\"\n",
            ),
            // Braces that hold no attribute are prose.
            (
                MarkdownFlavor::Pandoc,
                "A set {\u{201C}a\u{201D}, b}\n",
                "A set {\"a\", b}\n",
            ),
            // A brace in a code span opens no list.
            (
                MarkdownFlavor::Pandoc,
                "# Using `{.class` in \u{201C}Markdown\u{201D} {#example}\n",
                "# Using `{.class` in \"Markdown\" {#example}\n",
            ),
            (
                MarkdownFlavor::MkDocs,
                "Say {hello \u{201C}q\u{201D}}\n",
                "Say {hello \"q\"}\n",
            ),
            // Only Pandoc reads a list across lines, and not across a blank line.
            (
                MarkdownFlavor::MkDocs,
                "# Demo {#s\n\u{201C}q\u{201D}}\n",
                "# Demo {#s\n\"q\"}\n",
            ),
            // A line of the blockquote's markers alone is a blank line, also
            // one of fewer markers, and a deeper quote is not the list's
            // continuation.
            (
                MarkdownFlavor::Pandoc,
                "> [S]{#a\n>\n> \u{201C}prose\u{201D}}\n",
                "> [S]{#a\n>\n> \"prose\"}\n",
            ),
            (
                MarkdownFlavor::Pandoc,
                "> > [S]{#a\n> b=1\n>\n> title=\"x\u{2036}\"}\n",
                "> > [S]{#a\n> b=1\n>\n> title=\"x\"\"}\n",
            ),
            (
                MarkdownFlavor::Pandoc,
                "> [S]{\n> > title=\"8\u{2036} wide\"}\n",
                "> [S]{\n> > title=\"8\" wide\"}\n",
            ),
            (
                MarkdownFlavor::Pandoc,
                "- > [S]{#a\n  >\n  > \u{201C}prose\u{201D}}\n",
                "- > [S]{#a\n  >\n  > \"prose\"}\n",
            ),
            (
                MarkdownFlavor::Pandoc,
                "- > [S]{\n  > > title=\"8\u{2036} wide\"}\n",
                "- > [S]{\n  > > title=\"8\" wide\"}\n",
            ),
            // A brace after a backslash is text, escaped or not.
            (
                MarkdownFlavor::Pandoc,
                "Literal \\{title=\u{201C}quoted\u{201D}} in prose.\n",
                "Literal \\{title=\"quoted\"} in prose.\n",
            ),
            (
                MarkdownFlavor::Kramdown,
                "# H\n\\{: title=\"8\u{2036} wide\"}\n",
                "# H\n\\{: title=\"8\" wide\"}\n",
            ),
            (
                MarkdownFlavor::MkDocs,
                "# H \\{title=\"8\u{2036} wide\"}\n",
                "# H \\{title=\"8\" wide\"}\n",
            ),
            (
                MarkdownFlavor::Pandoc,
                "[S]\\\\{title=\"8\u{2036} wide\"}\n",
                "[S]\\\\{title=\"8\" wide\"}\n",
            ),
            (
                MarkdownFlavor::Pandoc,
                "## H \\\\{title=\"8\u{2036} wide\"} ##\n",
                "## H \\\\{title=\"8\" wide\"} ##\n",
            ),
            (
                MarkdownFlavor::Pandoc,
                "# H \\\\\\{title=\"8\u{2036} wide\"}\n",
                "# H \\\\\\{title=\"8\" wide\"}\n",
            ),
            (
                MarkdownFlavor::Kramdown,
                "# H \\\\{: title=\"8\u{2036} wide\"}\n",
                "# H \\\\{: title=\"8\" wide\"}\n",
            ),
            // Pandoc reads a name that starts with a letter.
            (
                MarkdownFlavor::Pandoc,
                "[S]{_a=\"8\u{2036} wide\"}\n",
                "[S]{_a=\"8\" wide\"}\n",
            ),
            (
                MarkdownFlavor::Pandoc,
                "# Demo {#s\n\n\u{201C}q\u{201D}}\n",
                "# Demo {#s\n\n\"q\"}\n",
            ),
            (
                MarkdownFlavor::Pandoc,
                "# Demo {#s\n  \n\u{201C}q\u{201D}}\n",
                "# Demo {#s\n  \n\"q\"}\n",
            ),
            // A line break after the brace opens a list only in Pandoc, and not
            // before a blank line.
            (
                MarkdownFlavor::Pandoc,
                "[word]{\n\ntitle=\"a \u{2036} b\"}\n",
                "[word]{\n\ntitle=\"a \" b\"}\n",
            ),
            (
                MarkdownFlavor::Pandoc,
                "Text {-\n\n\u{201C}ordinary prose\u{201D}}\n",
                "Text {-\n\n\"ordinary prose\"}\n",
            ),
            (
                MarkdownFlavor::MkDocs,
                "[word]{\ntitle=\"a \u{2036} b\"}\n",
                "[word]{\ntitle=\"a \" b\"}\n",
            ),
            // An unclosed list leaves a later one to be found.
            (
                MarkdownFlavor::MkDocs,
                "{#a \u{201C}q\u{201D}\n# H {title=\"8\u{2033}\"}\n",
                "{#a \"q\"\n# H {title=\"8\u{2033}\"}\n",
            ),
            // A list ends at its closing brace, even when a brace inside a quoted
            // value looks like the start of another.
            (
                MarkdownFlavor::MkDocs,
                "Text{title=\"{#a\"} then \u{201C}q\u{201D} and \"x}\"\n",
                "Text{title=\"{#a\"} then \"q\" and \"x}\"\n",
            ),
            // Braces after a space inside a line of text, with text after them,
            // are prose in every flavor that reads attribute lists.
            (
                MarkdownFlavor::Pandoc,
                "The example is {title=\"8\u{2033} wide\"}.\n",
                "The example is {title=\"8\" wide\"}.\n",
            ),
            (
                MarkdownFlavor::MkDocs,
                "The example is {title=\"8\u{2033} wide\"}.\n",
                "The example is {title=\"8\" wide\"}.\n",
            ),
            (
                MarkdownFlavor::Kramdown,
                "The example is {: title=\"8\u{2033} wide\"} here.\n",
                "The example is {: title=\"8\" wide\"} here.\n",
            ),
            // kramdown reads an attribute list only after `{:`.
            (
                MarkdownFlavor::Kramdown,
                "Value: {name=\"It\u{2019}s fine\"}\n",
                "Value: {name=\"It's fine\"}\n",
            ),
            (
                MarkdownFlavor::Kramdown,
                "A *b*{.cls title=\"e\u{2019}f\"} c\n\nText\n{title=\"8\u{2033}\"}\n",
                "A *b*{.cls title=\"e'f\"} c\n\nText\n{title=\"8\"\"}\n",
            ),
            // Dashes inside an attribute list are fixed.
            (
                MarkdownFlavor::MkDocs,
                "# S {title=\"a\u{2013}b\"}\n",
                "# S {title=\"a-b\"}\n",
            ),
        ] {
            let ctx = LintContext::new(content, flavor, None);
            assert_eq!(rule.fix(&ctx).unwrap(), fixed, "{flavor:?} {content:?}");
        }
    }

    #[test]
    fn test_quotes_outside_html_and_dashes_inside_it_are_fixed() {
        let rule = quotes_and_dashes_rule();
        for (flavor, content, fixed) in [
            (
                MarkdownFlavor::Standard,
                "Text <span title=\"a\u{2013}b\">\u{201C}quoted\u{201D}</span> it\u{2019}s.",
                "Text <span title=\"a-b\">\"quoted\"</span> it's.",
            ),
            // Text the parser does not read as HTML: prose between two code spans,
            // and a comparison.
            (
                MarkdownFlavor::Standard,
                "Write `<span class` and \u{201C}name\u{201D} before typing `>`.",
                "Write `<span class` and \"name\" before typing `>`.",
            ),
            (
                MarkdownFlavor::Standard,
                "a < b \u{201C}c\u{201D} > d",
                "a < b \"c\" > d",
            ),
            // Front matter does not turn the body into HTML.
            (
                MarkdownFlavor::Standard,
                "---\na: |\n  <script x='\n---\n\nText \u{201C}q\u{201D} here.\n",
                "---\na: |\n  <script x='\n---\n\nText \"q\" here.\n",
            ),
            // In MDX, text before the first tag and after the last one, and a
            // paragraph without a tag.
            (
                MarkdownFlavor::MDX,
                "\u{201C}Before\u{201D} <b>x</b> and \u{201C}after\u{201D}.\n\nIt\u{2019}s a < b here.\n",
                "\"Before\" <b>x</b> and \"after\".\n\nIt's a < b here.\n",
            ),
        ] {
            let ctx = LintContext::new(content, flavor, None);
            assert_eq!(rule.fix(&ctx).unwrap(), fixed, "{content:?}");
        }
    }

    // ---- normalize-spaces ----

    fn spaces_rule() -> MD088QuotesDashes {
        MD088QuotesDashes::from_config_struct(MD088Config {
            normalize_spaces: true,
            ..Default::default()
        })
    }

    fn check_spaces(content: &str) -> (Vec<LintWarning>, String) {
        let rule = spaces_rule();
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        (rule.check(&ctx).unwrap(), rule.fix(&ctx).unwrap())
    }

    /// Block structure of `content` per pulldown-cmark, with text stripped: the
    /// shape a space substitution must not change.
    fn block_shape(content: &str) -> Vec<String> {
        use pulldown_cmark::{Event, Options, Parser};
        Parser::new_ext(content, Options::all())
            .filter_map(|event| match event {
                Event::Start(tag) => Some(format!("start {tag:?}")),
                Event::End(tag) => Some(format!("end {tag:?}")),
                Event::HardBreak => Some("hardbreak".to_string()),
                Event::Rule => Some("rule".to_string()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn test_spaces_reported_and_fixed_in_prose() {
        let (warnings, fixed) = check_spaces("a\u{00A0}b and c\u{202F}d");
        assert_eq!(warnings.len(), 2, "{warnings:#?}");
        assert!(warnings.iter().all(|w| w.fix.is_some()));
        assert_eq!(fixed, "a b and c d");
        assert_eq!((warnings[0].column, warnings[1].column), (2, 10));
    }

    #[test]
    fn test_space_diagnostics_name_the_code_point_not_the_glyph() {
        let (warnings, _) = check_spaces("a\u{00A0}b c\u{202F}d");
        assert!(warnings[0].message.contains("U+00A0"), "{}", warnings[0].message);
        assert!(
            warnings[0].message.contains("No-Break Space"),
            "{}",
            warnings[0].message
        );
        assert!(warnings[1].message.contains("U+202F"), "{}", warnings[1].message);
        assert!(
            warnings[1].message.contains("Narrow No-Break Space"),
            "{}",
            warnings[1].message
        );
        for w in &warnings {
            assert!(
                !w.message.chars().any(|c| c.is_whitespace() && c != ' '),
                "invisible glyph printed: {:?}",
                w.message
            );
        }
    }

    #[test]
    fn test_every_listed_space_is_normalized() {
        let listed: Vec<char> = std::iter::once('\u{00A0}')
            .chain('\u{2000}'..='\u{200A}')
            .chain(['\u{202F}', '\u{205F}', '\u{3000}'])
            .collect();
        for c in listed {
            let content = format!("x{c}y");
            let (warnings, fixed) = check_spaces(&content);
            assert_eq!(warnings.len(), 1, "U+{:04X} not reported", c as u32);
            assert_eq!(fixed, "x y", "U+{:04X} not fixed", c as u32);
        }
    }

    #[test]
    fn test_characters_owned_elsewhere_are_not_spaces_to_normalize() {
        // U+200B belongs to MD084, U+2028/2029/0085 are line separators, and U+1680
        // is the Ogham space mark, a script-specific character.
        for c in ['\u{200B}', '\u{2028}', '\u{2029}', '\u{0085}', '\u{1680}'] {
            let content = format!("x{c}y");
            let (warnings, fixed) = check_spaces(&content);
            assert!(warnings.is_empty(), "U+{:04X} reported: {warnings:#?}", c as u32);
            assert_eq!(fixed, content);
        }
    }

    #[test]
    fn test_default_config_leaves_spaces_alone() {
        let rule = MD088QuotesDashes::default();
        let content = "a\u{00A0}b c\u{202F}d\u{3000}e";
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        assert!(rule.should_skip(&ctx));
        assert!(rule.check(&ctx).unwrap().is_empty());
        assert_eq!(rule.fix(&ctx).unwrap(), content);

        // Control: the same rule still handles a quote in the same text.
        let content = "a\u{00A0}b \u{2019}c";
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        assert_eq!(rule.check(&ctx).unwrap().len(), 1);
        assert_eq!(rule.fix(&ctx).unwrap(), "a\u{00A0}b 'c");
    }

    #[test]
    fn test_spaces_option_is_independent_of_quotes_and_dashes() {
        let rule = MD088QuotesDashes::from_config_struct(MD088Config {
            normalize_quotes: false,
            normalize_spaces: true,
            ..Default::default()
        });
        let content = "it\u{2019}s a\u{00A0}b";
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        assert_eq!(rule.check(&ctx).unwrap().len(), 1);
        assert_eq!(rule.fix(&ctx).unwrap(), "it\u{2019}s a b");
    }

    #[test]
    fn test_allow_exempts_spaces() {
        let config: Config = toml::from_str(
            r#"
            [MD088]
            normalize-spaces = true
            allow = ["U+202F"]
            "#,
        )
        .unwrap();
        let rule = MD088QuotesDashes::from_config(&config);
        let rule = rule.as_any().downcast_ref::<MD088QuotesDashes>().unwrap();

        let content = "Quoi\u{202F}? Oui\u{00A0}!";
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let warnings = rule.check(&ctx).unwrap();
        assert_eq!(warnings.len(), 1, "{warnings:#?}");
        assert!(warnings[0].message.contains("U+00A0"));
        assert_eq!(rule.fix(&ctx).unwrap(), "Quoi\u{202F}? Oui !");
    }

    #[test]
    fn test_spaces_skipped_in_code_front_matter_and_math() {
        let content = "---\ntitle: a\u{00A0}b\n---\n\nCode `a\u{00A0}b` here.\n\n```\na\u{00A0}b\n```\n\n    a\u{00A0}b\n\n$$\nx\u{00A0}= 1\n$$\n\nInline $a\u{00A0}b$ too.\n";
        let (warnings, fixed) = check_spaces(content);
        assert!(warnings.is_empty(), "{warnings:#?}");
        assert_eq!(fixed, content);

        // Control: the same character in prose is reported.
        let (warnings, _) = check_spaces("Prose a\u{00A0}b.\n");
        assert_eq!(warnings.len(), 1);
    }

    #[test]
    fn test_spaces_in_link_destinations_and_urls_are_reported_without_fix() {
        let content = "[l](https://example.com/a\u{00A0}b) https://example.com/c\u{00A0}d and e\u{00A0}f";
        let (warnings, fixed) = check_spaces(content);
        assert_eq!(warnings.len(), 3, "{warnings:#?}");
        assert!(warnings[0].fix.is_none());
        assert!(warnings[1].fix.is_none());
        assert!(warnings[2].fix.is_some());
        assert_eq!(
            fixed,
            "[l](https://example.com/a\u{00A0}b) https://example.com/c\u{00A0}d and e f"
        );
    }

    #[test]
    fn test_space_fix_never_creates_markdown_structure() {
        // Each of these is a paragraph today. Replacing the space would make it a
        // heading, list item, quote, thematic break, definition, task item, hard
        // break, indented code block or an HTML tag, so the space is reported only.
        let reported_only = [
            "#\u{00A0}x",
            "###\u{00A0}x",
            "1.\u{00A0}x",
            "1)\u{00A0}x",
            "-\u{00A0}x",
            "+\u{00A0}x",
            "*\u{00A0}x",
            "- 1.\u{00A0}x",
            ">\u{00A0}x",
            "> -\u{00A0}x",
            "*\u{00A0}*\u{00A0}*",
            "-\u{00A0}-\u{00A0}-",
            "[a]:\u{00A0}/url",
            "[^1]:\u{00A0}note",
            "[a]: /url\u{00A0}\"title\"",
            "see https://example.com/c\u{00A0}d",
            "see www.example.com/c\u{00A0}d",
            "- [\u{00A0}] task",
            "foo\u{00A0}",
            "foo\u{00A0}\u{00A0}",
            "foo\u{00A0} ",
            "\u{00A0}foo",
            "\u{00A0}\u{00A0}\u{00A0}\u{00A0}code",
            "<a\u{00A0}href=\"x\">t</a>",
        ];
        for content in reported_only {
            let document = format!("para\n\n{content}\n\nend\n");
            let (warnings, fixed) = check_spaces(&document);
            assert!(!warnings.is_empty(), "{content:?}: not reported");
            assert!(
                warnings.iter().all(|w| w.fix.is_none()),
                "{content:?}: offered a fix: {warnings:#?}"
            );
            assert_eq!(fixed, document, "{content:?}: fix changed the document");
        }
    }

    #[test]
    fn test_space_fix_applies_where_structure_cannot_change() {
        let fixable = [
            ("100\u{00A0}km", "100 km"),
            ("foo\u{00A0}bar", "foo bar"),
            ("a.\u{00A0}b", "a. b"),
            ("# Title\u{00A0}here", "# Title here"),
            ("- item\u{00A0}x", "- item x"),
            ("1. item\u{00A0}x", "1. item x"),
            ("> quote\u{00A0}x", "> quote x"),
            ("Hello\u{00A0}\u{00A0}world", "Hello  world"),
            ("Hello \u{00A0}world", "Hello  world"),
            ("| a\u{00A0}b | c |", "| a b | c |"),
            ("Quoi\u{202F}?", "Quoi ?"),
        ];
        for (content, expected) in fixable {
            let document = format!("para\n\n{content}\n\nend\n");
            let (warnings, fixed) = check_spaces(&document);
            assert!(!warnings.is_empty(), "{content:?}: not reported");
            assert!(warnings.iter().all(|w| w.fix.is_some()), "{content:?}: {warnings:#?}");
            assert_eq!(fixed, format!("para\n\n{expected}\n\nend\n"), "{content:?}");
            assert_eq!(
                block_shape(&fixed),
                block_shape(&document),
                "{content:?}: the fix changed the block structure"
            );
        }
    }

    #[test]
    fn test_space_fix_with_following_lines_keeps_structure() {
        // A paragraph continuation line that starts after a marker-like word, and a
        // line ending in a lone space before a blank line.
        let document = "foo\u{00A0}bar\nbaz\u{00A0}\n\nqux\n";
        let (warnings, fixed) = check_spaces(document);
        assert_eq!(warnings.len(), 2);
        assert!(warnings[0].fix.is_some());
        assert!(warnings[1].fix.is_none(), "trailing space is reported only");
        assert_eq!(fixed, "foo bar\nbaz\u{00A0}\n\nqux\n");
        assert_eq!(block_shape(&fixed), block_shape(document));
    }

    #[test]
    fn test_spaces_with_crlf_line_endings() {
        let document = "a\u{00A0}b\r\nc\u{00A0}\r\n\r\n#\u{00A0}x\r\nd\u{00A0}e\r\n";
        let (warnings, fixed) = check_spaces(document);
        assert_eq!(warnings.len(), 4, "{warnings:#?}");
        let fixes: Vec<bool> = warnings.iter().map(|w| w.fix.is_some()).collect();
        assert_eq!(fixes, [true, false, false, true], "{warnings:#?}");
        assert_eq!(fixed, "a b\r\nc\u{00A0}\r\n\r\n#\u{00A0}x\r\nd e\r\n");
    }

    #[test]
    fn test_space_fix_is_idempotent() {
        let document = "---\ntitle: a\u{00A0}b\n---\n\nIt\u{2019}s a\u{00A0}b.\n\n#\u{00A0}x\n\nfoo\u{00A0}\n\n- 1.\u{00A0}y\u{202F}z\n";
        let rule = MD088QuotesDashes::from_config_struct(MD088Config {
            normalize_spaces: true,
            normalize_dashes: true,
            ..Default::default()
        });
        let ctx = LintContext::new(document, MarkdownFlavor::Standard, None);
        let once = rule.fix(&ctx).unwrap();
        assert_ne!(once, document, "the fix must change something");
        let ctx = LintContext::new(&once, MarkdownFlavor::Standard, None);
        let twice = rule.fix(&ctx).unwrap();
        assert_eq!(once, twice);
    }

    /// Block structure and text of `content` per pulldown-cmark with every option on,
    /// the covered spaces folded to ASCII ones: what a substitution must not change.
    fn parsed_shape(content: &str) -> Vec<String> {
        use pulldown_cmark::{Event, Options, Parser};
        let mut shape = Vec::new();
        let mut text = String::new();
        for event in Parser::new_ext(content, Options::all()) {
            if let Event::Text(t) = &event {
                text.extend(t.chars().map(|c| if space_name(c).is_some() { ' ' } else { c }));
                continue;
            }
            if !text.is_empty() {
                shape.push(format!("text {}", std::mem::take(&mut text)));
            }
            shape.push(format!("{event:?}").replace(['\u{a0}', '\u{202f}', '\u{3000}'], " "));
        }
        if !text.is_empty() {
            shape.push(format!("text {text}"));
        }
        shape
    }

    /// Fixing `doc` must leave the parse unchanged; returns (findings, fixes offered, fixed text).
    fn fix_keeps_parse(doc: &str) -> (usize, usize, String) {
        let (warnings, fixed) = check_spaces(doc);
        assert_eq!(
            parsed_shape(&fixed),
            parsed_shape(doc),
            "fix changed the parse of {doc:?} -> {fixed:?}"
        );
        let offered = warnings.iter().filter(|w| w.fix.is_some()).count();
        (warnings.len(), offered, fixed)
    }

    #[test]
    fn test_space_fix_is_withheld_where_the_parser_reads_the_result_differently() {
        // Each document has exactly one covered space, shown as U+00A0, and an ASCII
        // space there would change the parse; the finding stays without a fix.
        let refused = [
            "# title\u{a0}###\n",                   // closing hash sequence swallows the hashes
            "## title\u{a0}##   \n",                // same, with trailing spaces
            "- [x]\u{a0}text\n",                    // task list marker
            "- [ ]\u{a0}text\n",                    // unchecked task marker
            "Title\n===\u{a0}\n",                   // setext underline
            "Title\n---\u{a0}\n",                   // setext underline, dashes
            "*\u{a0}*\u{a0}*\n",                    // thematic break
            "- -\u{a0}-\n",                         // thematic break, dashes
            "| a | b |\n|---|\u{a0}---|\n",         // delimiter row that stops being invalid
            "[a]:\u{a0}/url\n\n[a]\n",              // link reference definition
            "[a]: /url\u{a0}\"title\"\n\n[a]\n",    // definition title
            "<div\u{a0}class=\"x\">\nhi\n</div>\n", // HTML block start
            "foo \u{a0}\nbar\n",                    // hard break
            "foo\u{a0}\u{a0}\nbar\n",               // hard break from two spaces
            "text\n\n  \u{a0}  code\n",             // indented code
            ">\u{a0}quote\n",                       // block quote marker
            "-\u{a0}item\n",                        // bullet
            "1.\u{a0}item\n",                       // ordered marker
            "*\u{a0}a*\n",                          // emphasis marker turned list marker
            "- a\n  -\u{a0}b\n",                    // nested bullet
            "> -\u{a0}b\n",                         // bullet in a quote
        ];
        for doc in refused {
            let (found, offered, fixed) = fix_keeps_parse(doc);
            assert_eq!(found, doc.matches('\u{a0}').count(), "{doc:?}");
            assert_eq!(offered, 0, "a fix was offered for {doc:?}");
            assert_eq!(fixed, doc, "{doc:?}");
        }
    }

    #[test]
    fn test_space_fix_is_offered_where_the_parse_cannot_change() {
        let applied = [
            ("100\u{a0}km\n", "100 km\n"),
            ("# title\u{a0}text\n", "# title text\n"),
            ("- [x] done\u{a0}today\n", "- [x] done today\n"),
            ("x *\u{a0}a* y\n", "x * a* y\n"),
            (
                "| a | b |\n|---|---|\n| c\u{a0}d | e |\n",
                "| a | b |\n|---|---|\n| c d | e |\n",
            ),
            ("> quote\u{a0}text\n", "> quote text\n"),
            ("Title\u{a0}one\n===\n", "Title one\n===\n"),
            ("1. item\u{a0}two\n", "1. item two\n"),
        ];
        for (doc, expected) in applied {
            let (found, offered, fixed) = fix_keeps_parse(doc);
            assert_eq!((found, offered), (1, 1), "{doc:?}");
            assert_eq!(fixed, expected);
        }
    }

    #[test]
    fn test_space_fix_withholds_only_the_offending_spaces_of_a_document() {
        // Many harmless spaces and one that closes a heading's hash run: the harmless
        // ones are still fixed, so the parser check is not all-or-nothing.
        let mut doc = String::new();
        for i in 0..40 {
            doc.push_str(&format!("line{i} a\u{a0}b\n\n"));
        }
        doc.push_str("# title\u{a0}###\n\ntail c\u{a0}d\n");
        let (found, offered, fixed) = fix_keeps_parse(&doc);
        assert_eq!((found, offered), (42, 41));
        assert!(fixed.contains("# title\u{a0}###\n"));
        assert!(fixed.contains("tail c d"));
        assert!(!fixed[..fixed.find("# title").unwrap()].contains('\u{a0}'));
    }

    #[test]
    fn test_space_fix_withholds_spaces_that_only_interact() {
        // Alone, either space leaves the line a plain paragraph; replaced together they
        // would form a hard break. Neither may be fixed.
        let doc = "foo\u{a0}\u{a0}\nbar\n";
        let (found, offered, fixed) = fix_keeps_parse(doc);
        assert_eq!((found, offered), (2, 0));
        assert_eq!(fixed, doc);
    }

    #[test]
    fn test_spaces_that_change_the_parse_only_together_are_all_flagged() {
        // Replacing either space alone leaves the second row an invalid delimiter row;
        // replacing both turns the lines into a table.
        let doc = "| a | b |\n|---\u{a0}|\u{a0}---|\n";
        let offsets: Vec<usize> = doc.match_indices('\u{a0}').map(|(i, _)| i).collect();
        assert_eq!(offsets.len(), 2);
        for &single in &offsets {
            assert!(spaces_changing_structure(doc, &[single]).is_empty());
        }
        let flagged = spaces_changing_structure(doc, &offsets);
        assert_eq!(flagged, offsets.iter().copied().collect::<HashSet<_>>());

        // A harmless space elsewhere is not flagged when the interacting pair is isolated.
        let doc = format!("{doc}\nplain a\u{a0}b\n");
        let all: Vec<usize> = doc.match_indices('\u{a0}').map(|(i, _)| i).collect();
        let flagged = spaces_changing_structure(&doc, &all);
        assert!(flagged.contains(&all[0]) && flagged.contains(&all[1]));
    }

    #[test]
    fn test_space_fix_is_withheld_where_the_change_reaches_another_block() {
        // Each space is harmless within its own block read alone; together with the
        // neighbouring block the parse changes, so no fix may be offered.
        let refused = [
            "- a\n\n\u{a0}\u{a0}b\n",                 // text joins the list item above
            "[a]: /url\u{a0}\"title\"\n\n[a]\n",      // definition read differently by a later link
            "\u{a0}```\nx\n\n# h\n\n```\n",           // a fence opens and swallows what follows
            "para\n\n\u{a0}\u{a0}\u{a0}\u{a0}code\n", // indented code
            "[a\u{a0}b]: /url\n\n[a b]\n",            // a later reference starts to resolve
        ];
        for doc in refused {
            let (found, offered, fixed) = fix_keeps_parse(doc);
            assert_eq!(found, doc.matches('\u{a0}').count(), "{doc:?}");
            assert_eq!(offered, 0, "a fix was offered for {doc:?}");
            assert_eq!(fixed, doc);
        }
    }

    #[test]
    fn test_space_guard_catches_a_change_visible_only_in_another_block() {
        // The definition reads the same alone with either space; the link in a later
        // block resolves only with the ASCII one. Blocks are checked apart, so the
        // spaces judged safe are checked once more against the whole document.
        for doc in [
            "[a\u{a0}b]: /url\n\n# h\n\n[a b]\n",
            "[a]: /url\u{a0}\"t\"\n\n# h\n\n[a]\n",
        ] {
            let offsets: Vec<usize> = doc.match_indices('\u{a0}').map(|(i, _)| i).collect();
            let starts = top_level_block_starts(doc);
            assert!(starts.len() > 2, "{doc:?}");
            let alone = isolate_structure_changes(&doc[..starts[1]], &offsets, &ParseBudget::for_document(doc));
            assert!(alone.is_empty(), "the block alone must look harmless: {doc:?}");
            let flagged = spaces_changing_structure(doc, &offsets);
            assert_eq!(flagged, offsets.iter().copied().collect::<HashSet<_>>(), "{doc:?}");
        }
    }

    #[test]
    fn test_space_guard_budget_never_turns_into_an_unchecked_fix() {
        let doc = "a\u{a0}b\n\nc\u{a0}d\n";
        let candidates: Vec<usize> = doc.match_indices('\u{a0}').map(|(i, _)| i).collect();
        let all: HashSet<usize> = candidates.iter().copied().collect();

        // Without a cap both are proven harmless.
        let ample = ParseBudget::for_document(doc);
        assert!(isolate_structure_changes(doc, &candidates, &ample).is_empty());

        // A cap too small to parse the document leaves every offset unproven.
        let none = ParseBudget::with_allowance(0);
        assert_eq!(isolate_structure_changes(doc, &candidates, &none), all);

        // A cap that covers the base parse and nothing else does too.
        let base_only = ParseBudget::with_allowance(doc.len());
        assert_eq!(isolate_structure_changes(doc, &candidates, &base_only), all);

        // End to end: one block quote with thousands of interleaved unsafe and harmless
        // spaces needs more probes than the cap pays for. The unsafe spaces never get a
        // fix, whatever the cap leaves unproven, and the result parses as before.
        let unit = "> - [x]\u{a0}done\n> - ok a\u{a0}b\n";
        let doc = unit.repeat(3000);
        let (warnings, fixed) = check_spaces(&doc);
        assert_eq!(warnings.len(), 6000);
        for (i, warning) in warnings.iter().enumerate() {
            if i % 2 == 0 {
                assert!(warning.fix.is_none(), "unsafe space {i} was offered a fix");
            }
        }
        let offered = warnings.iter().filter(|w| w.fix.is_some()).count();
        assert!(offered < 3000, "the cap should have left harmless spaces unproven");
        assert_eq!(parsed_shape(&fixed), parsed_shape(&doc));
    }

    #[test]
    fn test_space_guard_checks_each_block_on_its_own_text() {
        // Offending spaces in separate blocks are isolated without reparsing the whole
        // document for each: the cap here is far below what a whole-document probe per
        // space would need, and every offender is still found.
        let unit = "# title\u{a0}###\n\nplain a\u{a0}b\n\n";
        let doc = unit.repeat(300);
        let offsets: Vec<usize> = doc.match_indices('\u{a0}').map(|(i, _)| i).collect();
        let flagged = spaces_changing_structure(&doc, &offsets);
        assert_eq!(flagged.len(), 300);
        for (i, offset) in offsets.iter().enumerate() {
            assert_eq!(flagged.contains(offset), i % 2 == 0, "offset {offset}");
        }
    }

    #[test]
    fn test_space_fix_respects_tag_data_such_as_heading_attributes() {
        // The attribute block keeps its classes only with an ASCII space between them.
        let doc = "# t {.a\u{a0}.b}\n";
        let (found, offered, fixed) = fix_keeps_parse(doc);
        assert_eq!((found, offered), (1, 0), "{fixed:?}");
    }

    #[test]
    fn pandoc_prose_openers_sharing_a_brace_linear_complexity() {
        // Every opener is prose that reaches the same closing brace, at blockquote
        // depth zero and inside a blockquote: none may read the lines up to that
        // brace again. Compares the cost of one quadrupling.
        for prefix in ["", "> "] {
            let cost = |count: usize| {
                let content = format!(
                    "{}{prefix}}} prose \u{201c}x\u{201d}.\n",
                    format!("{prefix}say {{.x and\n").repeat(count)
                );
                let mut best = std::time::Duration::MAX;
                for _ in 0..5 {
                    let start = std::time::Instant::now();
                    let ranges =
                        attribute_list_ranges(std::hint::black_box(&content), AttributeSyntax::Pandoc, |_| false);
                    best = best.min(start.elapsed());
                    assert!(ranges.is_empty(), "{prefix:?}: {ranges:?}");
                }
                best.as_secs_f64()
            };
            let (small, large) = (cost(2_000), cost(8_000));
            assert!(
                large / small < 8.0,
                "{prefix:?}: 4x the openers took {:.1}x the time (linear is about 4x, quadratic about 16x)",
                large / small
            );
        }
    }

    #[test]
    fn quote_blank_lines_find_the_first_a_linear_scan_finds() {
        let counts = [3, 1, 4, 1, 5, 9, 2, 6, 5, 3, 5, 8, 9, 7, 9, 3, 2, 3, 8, 4];
        let lines: Vec<(usize, usize)> = counts
            .iter()
            .enumerate()
            .map(|(i, &count)| (10 * i + 5, count))
            .collect();
        let table = QuoteBlankLines::new(lines.clone());
        for from in 0..=lines.len() * 10 + 10 {
            for to in from..=lines.len() * 10 + 10 {
                for depth in 0..=10 {
                    let expected = lines
                        .iter()
                        .find(|&&(start, count)| start > from && start < to && (1..=depth).contains(&count))
                        .map(|&(start, _)| start);
                    assert_eq!(table.first(from..to, depth), expected, "{from}..{to} at depth {depth}");
                }
            }
        }
        assert_eq!(QuoteBlankLines::new(Vec::new()).first(0..10, 3), None);
    }
}
