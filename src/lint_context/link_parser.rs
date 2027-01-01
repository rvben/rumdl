use crate::config::MarkdownFlavor;
use crate::utils::code_block_utils::CodeBlockUtils;
use crate::utils::parser_options::{closing_fence_view, document_events, rumdl_parser_options_for};
use crate::utils::shortcode_utils::{MaskedBodies, body_prefix, has_highlight_tag, quote_depth};
#[cfg(test)]
use pulldown_cmark::BrokenLink;
use pulldown_cmark::{CowStr, Event, LinkType, Tag, TagEnd};
use regex::Regex;
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use super::document_parser::ParserDefinition;
use super::types::*;

// Comprehensive link pattern that captures both inline and reference links
// Use (?s) flag to make . match newlines.
//
// Title alternatives include all three CommonMark §6.7 delimiter forms:
// `"..."` (group 4), `'...'` (group 5), and `(...)` (group 6). The paren form
// is required so MkDocs admonition fallbacks (which only fire when
// pulldown-cmark misses the link) don't silently drop a `[t](url (title))`
// title — that would let MD054 auto-fix rewrite the link without it,
// changing semantics.
static LINK_PATTERN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?sx)
        \[((?:[^\[\]\\]|\\.)*)\]          # Link text in group 1 (optimized - no nested brackets to prevent catastrophic backtracking)
        (?:
            \((?:<([^<>\n]*)>|([^\s)"']*))(?:\s+(?:"((?:[^"\\]|\\.)*)"|'((?:[^'\\]|\\.)*)'|\(((?:[^()\\]|\\.)*)\)))?\)  # URL in group 2 (angle) or 3 (bare), title in 4 (dq) / 5 (sq) / 6 (paren)
            |
            \[([^\]]*)\]      # Reference ID in group 7
        )"#
    ).unwrap()
});

// Image pattern (similar to links but with ! prefix)
// Use (?s) flag to make . match newlines.
//
// Mirrors LINK_PATTERN's title-form alternatives so the MkDocs fallback
// recognizes paren-form titles in `![alt](url (title))` images.
static IMAGE_PATTERN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?sx)
        !\[((?:[^\[\]\\]|\\.)*)\]         # Alt text in group 1 (optimized - no nested brackets to prevent catastrophic backtracking)
        (?:
            \((?:<([^<>\n]*)>|([^\s)"']*))(?:\s+(?:"((?:[^"\\]|\\.)*)"|'((?:[^'\\]|\\.)*)'|\(((?:[^()\\]|\\.)*)\)))?\)  # URL in group 2 (angle) or 3 (bare), title in 4 (dq) / 5 (sq) / 6 (paren)
            |
            \[([^\]]*)\]      # Reference ID in group 7
        )"#
    ).unwrap()
});

/// The link and image patterns rumdl falls back to when pulldown-cmark does not
/// report a construct. Exposed so a rule that has to scan text the parser
/// deliberately skipped (MD091, over HTML blocks) recognizes exactly what rumdl
/// recognizes elsewhere, rather than hand-rolling a second grammar that drifts.
pub(crate) fn link_pattern() -> &'static Regex {
    &LINK_PATTERN
}

/// See [`link_pattern`].
pub(crate) fn image_pattern() -> &'static Regex {
    &IMAGE_PATTERN
}

/// Pulldown-cmark's offset_iter range for `Collapsed` links and images covers
/// only the `[text]` portion, omitting the trailing `[]` that distinguishes
/// the collapsed form from a shortcut. Extend the end offset to include those
/// two bytes so consumers see the full syntactic span (notably MD054's
/// auto-fix, which replaces the entire link span when converting styles).
pub(super) fn extend_collapsed_byte_end(content: &str, link_type: LinkType, byte_end: usize) -> usize {
    if !matches!(link_type, LinkType::Collapsed) {
        return byte_end;
    }
    let bytes = content.as_bytes();
    if bytes.get(byte_end) == Some(&b'[') && bytes.get(byte_end + 1) == Some(&b']') {
        byte_end + 2
    } else {
        byte_end
    }
}

// Reference definition pattern
//
// Mirrors the CommonMark §4.7 grammar closely enough for downstream consumers
// (MD053, MD057, the MD054 round-trip pass) to see every valid ref def:
//
// - **Label** (group 1) ends at the first `]` that is *not* backslash-escaped,
//   so `\]` stays inside the label (`[a\[\]]: url` is one definition). A scan
//   that stops at any `]` fails the whole anchored match and drops the
//   definition, which makes MD034 lint the destination as a bare URL and hides
//   it from MD053. The label is captured raw: CommonMark normalization
//   case-folds and collapses whitespace but does not unescape, and
//   pulldown-cmark reports the raw id, so both sides must agree to match.
//
// - **Destination** has two §6.6 forms: a bare sequence containing no spaces
//   (group 3), or an angle-bracketed sequence that may contain spaces but no
//   line endings or unescaped `<`/`>` (group 2). Without the angle form,
//   destinations like `<./has space.md>` (which `format_url_destination`
//   emits whenever the URL would otherwise be unparseable inline) silently
//   drop out of `ctx.reference_defs`.
//
// - **Title** has three §4.7 delimiter forms — `"..."` (group 4), `'...'`
//   (group 5), and `(...)` (group 6). All three branches permit backslash
//   escapes so titles like `"he said \"hi\""`, `'it\'s fine'`, or
//   `(title \(x\))` parse — per spec, an unescaped delimiter would
//   otherwise terminate the title prematurely.
//
// Round-trip safety: the angle-bracket destination and the double/single
// quoted title forms accept `\<delim>` (and `\\`) so that values emitted
// by `format_url_destination` / `format_title` (e.g. `<a\<b\>c>` or
// `"he said \"hi\""`) re-parse on the next lint pass instead of dropping
// out of `ctx.reference_defs` and breaking MD053/MD057 follow-ups.
static REF_DEF_PATTERN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?ms)^[ ]{0,3}\[((?:[^\]\\]|\\.)+)\]:[\t-\r ]*(?:<((?:[^<>\n\\]|\\.)*)>|([^\t-\r <][^\t-\r ]*))(?:[\t-\r ]+(?:"((?:[^"\\]|\\.)*)"|'((?:[^'\\]|\\.)*)'|\(((?:[^()\\]|\\.)*)\)))?[ \t\x0B\x0C\r]*$"#,
    )
    .unwrap()
});

// A definition line holding only its label (`[id]:`), whose destination is on
// the next line (CommonMark §4.7).
static REF_DEF_LABEL_ONLY: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[ ]{0,3}\[((?:[^\]\\]|\\.)+)\]:[ \t\x0B\x0C\r]*$").unwrap());

// A definition line whose destination is followed by a title opener (`"`, `'`
// or `(`) that does not close on the line: the title continues on the lines
// below, so the parser has to supply the extent.
static REF_DEF_TITLE_OPEN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"^[ ]{0,3}\[((?:[^\]\\]|\\.)+)\]:[\t-\r ]*(?:<(?:[^<>\n\\]|\\.)*>|[^\t-\r <][^\t-\r ]*)[\t-\r ]+["'(]"#,
    )
    .unwrap()
});

// Python-Markdown accepts a non-whitespace destination and matches the closing
// title delimiter at the end of the line, allowing that delimiter inside the title.
static MKDOCS_REF_DEF: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"^\[([^\[\]\r\n]+)\]:[ \t]*(?:\r?\n[ \t]*)?\S+(?:[ \t]*(?:"[^\r\n]*"|'[^\r\n]*'|\([^\r\n]*\)))?[ \t]*$"#,
    )
    .unwrap()
});

// CommonMark §4.7 allows a reference definition's title to appear on the line
// immediately after the destination. This matches a line that is *only* such a
// title (double-quoted, single-quoted, or parenthesised), with the same escape
// handling as `REF_DEF_PATTERN`. The capture groups mirror the title groups
// (1 = "...", 2 = '...', 3 = (...)) so the same unescape path applies.
static REF_DEF_TITLE_CONTINUATION: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"^[\t-\r ]*(?:"((?:[^"\\]|\\.)*)"|'((?:[^'\\]|\\.)*)'|\(((?:[^()\\]|\\.)*)\))[\t-\r ]*$"#).unwrap()
});

/// How many of the lines a paragraph opens with are link reference definitions.
/// Those definitions are not the paragraph's text (CommonMark 4.7), so its text
/// starts below them. A definition may carry its destination, and the title
/// after that, on the lines below its label, so the lines are read together the
/// way the parser reads them: the text starts where its first block starts, and
/// a paragraph of definitions alone has no text at all. A footnote definition
/// is a block of its own rather than a reference definition, and ends the count.
pub(super) fn leading_reference_definition_lines(lines: &[&str]) -> usize {
    if !lines.first().is_some_and(|line| line.trim_start().starts_with('[')) {
        return 0;
    }
    let text = lines.join("\n");
    let first_block = pulldown_cmark::Parser::new_ext(&text, rumdl_parser_options_for(&text))
        .into_offset_iter()
        .next()
        .map_or(text.len(), |(_, range)| range.start);
    text[..first_block].matches('\n').count() + usize::from(first_block == text.len())
}

/// Link facts from the shared source analysis, before context filtering.
/// Regex fallback and code_span filtering happen in the finalize phase.
pub(super) struct ParsedLinks<'a> {
    pub link_byte_ranges: Vec<(usize, usize)>,
    pub clipped_labels: Vec<ClippedLabel<'a>>,
    pub links: Vec<ParsedLink<'a>>,
    pub images: Vec<ParsedImage<'a>>,
    pub broken_links: Vec<BrokenLinkInfo>,
    pub footnote_refs: Vec<FootnoteRef>,
    pub link_found_positions: HashSet<usize>,
    pub image_found_positions: HashSet<usize>,
}

/// Independent parser path used to compare the shared parse in tests.
#[cfg(test)]
pub(super) fn parse_links_images_pulldown<'a>(
    content: &'a str,
    lines: &[LineInfo],
    code_blocks: &[(usize, usize)],
    flavor: MarkdownFlavor,
    html_comment_ranges: &[crate::utils::skip_context::ByteRange],
) -> ParsedLinks<'a> {
    let mut broken_links = Vec::new();
    // Use the line classification as an independent boundary oracle.
    let start = lines
        .iter()
        .find(|line| !line.in_front_matter)
        .map_or(content.len(), |line| line.byte_offset);
    let body = &content[start..];
    let options = rumdl_parser_options_for(body);

    let parser = pulldown_cmark::Parser::new_with_broken_link_callback(
        body,
        options,
        Some(|link: BrokenLink<'_>| {
            let span_end = extend_collapsed_byte_end(body, link.link_type, link.span.end);
            broken_links.push(BrokenLinkInfo {
                reference: link.reference.to_string(),
                span: start + link.span.start..start + span_end,
                link_type: link.link_type,
            });
            None
        }),
    )
    .into_offset_iter()
    .map(|(event, range)| (event, start + range.start..start + range.end));

    let prefix = &content[..start];
    let metadata = document_events(prefix, rumdl_parser_options_for(prefix));
    let mut result = collect_links_images(
        content,
        lines,
        code_blocks,
        flavor,
        html_comment_ranges,
        metadata.chain(parser),
        Vec::new(),
    );
    result.broken_links = broken_links;
    result
}

/// Read link facts from the shared document parse. Line-dependent filtering is
/// deferred until the context has classified containers and HTML comments.
pub(super) fn collect_links_images<'a>(
    content: &'a str,
    lines: &[LineInfo],
    code_blocks: &[(usize, usize)],
    flavor: MarkdownFlavor,
    html_comment_ranges: &[crate::utils::skip_context::ByteRange],
    events: impl Iterator<Item = (Event<'a>, std::ops::Range<usize>)>,
    broken_links: Vec<BrokenLinkInfo>,
) -> ParsedLinks<'a> {
    use crate::utils::skip_context::{is_in_html_comment_ranges, is_mkdocs_snippet_line};

    let mut positions = super::source_positions::SourcePositions::new(content, lines);

    let mut link_byte_ranges = Vec::new();
    let mut clipped_labels = Vec::new();
    let mut links = Vec::with_capacity(content.len() / 500);
    let mut images = Vec::with_capacity(content.len() / 1000);
    let mut footnote_refs = Vec::new();
    let mut link_found_positions = HashSet::new();
    let mut image_found_positions = HashSet::new();

    /// The parser supplies the entire source span on both Start and End.
    /// Only the intervening events tell us where the label itself ends.
    struct OpenLabel<'b> {
        start: usize,
        label: std::ops::Range<usize>,
        image: bool,
        url: CowStr<'b>,
        link_type: LinkType,
        id: CowStr<'b>,
        title: CowStr<'b>,
    }

    let mut labels: Vec<OpenLabel<'a>> = Vec::new();
    // Wiki displays include nested image text. An explicit empty display
    // produces an empty Text event, distinct from receiving no text at all.
    let mut in_wikilink = false;
    let mut wiki_text: Option<Cow<'a, str>> = None;

    for (event, range) in events {
        // Record the full child span in its parent before opening a child.
        // The matching End would incorrectly include the child's own target.
        if let Some(open) = labels.last_mut()
            && !matches!(&event, Event::End(TagEnd::Link | TagEnd::Image))
        {
            let end = match &event {
                Event::Start(Tag::Image { link_type, .. } | Tag::Link { link_type, .. }) => {
                    // A collapsed child can consume an escaped opener. Include
                    // that suffix in the surrounding image description too.
                    if open.image && *link_type == LinkType::Collapsed && content[range.end..].starts_with(r"\[]") {
                        range.end + 3
                    } else {
                        extend_collapsed_byte_end(content, *link_type, range.end)
                    }
                }
                _ => range.end,
            };
            open.label.start = open.label.start.min(range.start);
            open.label.end = open.label.end.max(end);
        }

        let image = matches!(event, Event::Start(Tag::Image { .. }));
        match event {
            Event::Start(
                Tag::Link {
                    link_type,
                    dest_url,
                    title,
                    id,
                }
                | Tag::Image {
                    link_type,
                    dest_url,
                    title,
                    id,
                },
            ) => {
                let start = range.start + 1 + usize::from(image);
                labels.push(OpenLabel {
                    start: range.start,
                    label: start..start,
                    image,
                    url: dest_url,
                    link_type,
                    id,
                    title,
                });
                if !image && matches!(link_type, LinkType::WikiLink { .. }) {
                    in_wikilink = true;
                }
            }
            Event::Text(text) if in_wikilink => {
                if let Some(display) = &mut wiki_text {
                    display.to_mut().push_str(&text);
                } else {
                    wiki_text = Some(source_cow(text));
                }
            }
            Event::Code(code) if in_wikilink => {
                let display = wiki_text.get_or_insert_with(Cow::default).to_mut();
                display.push('`');
                display.push_str(&code);
                display.push('`');
            }
            Event::End(TagEnd::Link | TagEnd::Image) => {
                let Some(OpenLabel {
                    start,
                    label,
                    image,
                    url,
                    link_type,
                    id,
                    title,
                }) = labels.pop()
                else {
                    continue;
                };
                let end = extend_collapsed_byte_end(content, link_type, range.end);
                let wiki = matches!(link_type, LinkType::WikiLink { .. });
                let display = if wiki && !image {
                    in_wikilink = false;
                    Some(wiki_text.take().unwrap_or_else(|| source_cow(url.clone())))
                } else {
                    None
                };

                if image {
                    if CodeBlockUtils::is_in_code_block(code_blocks, start) {
                        continue;
                    }
                } else {
                    // Heading detection needs the range even for a filtered link.
                    link_byte_ranges.push((start, end));
                }
                if is_in_html_comment_ranges(html_comment_ranges, start) {
                    continue;
                }

                let (line_idx, line, start_col) = positions.position(start);
                if !image && is_mkdocs_snippet_line(lines[line_idx].content(content), flavor) {
                    continue;
                }
                let (_, end_line, end_col) = positions.position(end);
                // Even a clipped label occupies its parser-reported start.
                // A fallback match there would reinterpret the destination.
                if image {
                    image_found_positions.insert(start);
                } else {
                    link_found_positions.insert(start);
                }
                let text = if let Some(display) = display {
                    display
                } else if wiki || matches!(link_type, LinkType::Autolink | LinkType::Email) {
                    // A wiki embed's display can specify dimensions.
                    // An autolink has no label.
                    Cow::Borrowed("")
                } else {
                    let opener = if image { "![" } else { "[" };
                    let no_children = label.is_empty();
                    let mut text = raw_label(content, start..end, label, opener);
                    // With no children, the only evidence of a clipped label
                    // can be the wiki separator itself. A complete source span
                    // must account for every pipe in the destination and title,
                    // including those written as character references.
                    if no_children
                        && link_type == LinkType::Inline
                        && content[..start].ends_with('|')
                        && labels
                            .last()
                            .is_some_and(|parent| matches!(parent.link_type, LinkType::WikiLink { .. }))
                    {
                        let pipes = url.matches('|').count() + title.matches('|').count();
                        if pipes > 0 && unescape_and_decode(&content[start..end]).matches('|').count() < pipes {
                            text = None;
                        }
                    }
                    let Some(text) = text else {
                        clipped_labels.push(ClippedLabel {
                            line,
                            start_col,
                            span: start..end,
                            image_url: image.then(|| source_cow(url)),
                            reference_id: (!id.is_empty()).then(|| id.to_lowercase()),
                        });
                        continue;
                    };
                    Cow::Borrowed(text)
                };

                let is_reference = matches!(
                    link_type,
                    LinkType::Reference | LinkType::Collapsed | LinkType::Shortcut
                );
                let reference_id = is_reference.then(|| {
                    let key = if id.is_empty() { text.as_ref() } else { id.as_ref() };
                    Cow::Owned(key.to_lowercase())
                });
                // Pulldown reports the same empty string for a missing and an
                // explicitly empty title. Reference titles live at the definition.
                let title = if !title.is_empty() {
                    Some(source_cow(title))
                } else if link_type == LinkType::Inline && has_explicit_empty_inline_title(&content[start..end]) {
                    Some(Cow::Borrowed(""))
                } else {
                    None
                };
                let url = source_cow(url);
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
            Event::FootnoteReference(footnote_id) => {
                if is_in_html_comment_ranges(html_comment_ranges, range.start) {
                    continue;
                }

                let line_num = super::source_positions::line_index(lines, range.start) + 1;
                footnote_refs.push(FootnoteRef {
                    id: footnote_id.to_string(),
                    line: line_num,
                    byte_offset: range.start,
                });
            }
            _ => {}
        }
    }

    ParsedLinks {
        link_byte_ranges,
        clipped_labels,
        links,
        images,
        broken_links,
        footnote_refs,
        link_found_positions,
        image_found_positions,
    }
}

/// Preserve the source spelling, including escapes, code, and inline HTML.
/// A wiki separator can move the start of an image past its own children.
/// Such a range supplies display text but cannot be edited as an image.
fn raw_label<'a>(
    content: &'a str,
    span: std::ops::Range<usize>,
    label: std::ops::Range<usize>,
    opener: &str,
) -> Option<&'a str> {
    let start = span.start + opener.len();
    if label.start != start || !content.get(span.clone())?.starts_with(opener) {
        return None;
    }
    // Trailing whitespace and quote continuation markers have no events.
    let close = label.end + content.get(label.end..span.end)?.find(']')?;
    content.get(start..close)
}

/// Retain borrowed source slices and move decoded strings out of the backend.
fn source_cow(value: pulldown_cmark::CowStr<'_>) -> Cow<'_, str> {
    match value {
        pulldown_cmark::CowStr::Borrowed(value) => Cow::Borrowed(value),
        pulldown_cmark::CowStr::Boxed(value) => Cow::Owned(value.into()),
        pulldown_cmark::CowStr::Inlined(value) => Cow::Owned(value.to_string()),
    }
}

/// True when a regex-fallback match sits in raw HTML, where CommonMark parses no
/// markdown and the construct renders as literal text.
///
/// MkDocs containers are the exception: an admonition body, a content tab and a
/// `markdown="1"` block all hold real markdown, and the last of those is marked
/// `in_html_block` as well.
fn is_literal_html_context(line_info: &LineInfo) -> bool {
    line_info.in_html_block && !line_info.in_mkdocs_container()
}

/// Contexts where a link-looking string must not enter the link index.
pub(super) struct LinkExclusions<'a> {
    /// See [`LintContext::parser_input`](super::LintContext::parser_input).
    pub parser_input: &'a str,
    /// Both fallback patterns require `](` or `][` at the end of the label.
    pub has_link_target: bool,
    pub code_blocks: &'a [(usize, usize)],
    pub code_spans: &'a [(usize, usize)],
    pub container_targets: &'a [(usize, usize)],
    pub html_comment_ranges: &'a [crate::utils::skip_context::ByteRange],
    pub mdx: Option<&'a super::mdx::MdxContext>,
}

struct ContainerTarget<'a> {
    end: usize,
    url: Cow<'a, str>,
    title: Option<Cow<'a, str>>,
}

/// Recover a complete target when the bare URL pattern stops at a nested
/// parenthesis. Only accept a parse covering the exact projected construct.
fn container_inline_target<'a>(
    content: &'a str,
    cap: &regex::Captures<'a>,
    targets: &[(usize, usize)],
) -> Option<ContainerTarget<'a>> {
    let span = cap.get(0)?.range();
    let first = targets.partition_point(|&(_, stop)| stop <= span.start);
    if let Some(&(begin, stop)) = targets.get(first)
        && begin < span.end
        && span.end < stop
    {
        if begin != cap.get(1)?.end() + 2 {
            return None;
        }
        let source = &content[span.start..stop];
        return pulldown_cmark::Parser::new(source)
            .into_offset_iter()
            .find_map(|(event, range)| match event {
                Event::Start(Tag::Link { dest_url, title, .. } | Tag::Image { dest_url, title, .. })
                    if range == (0..source.len()) =>
                {
                    Some(ContainerTarget {
                        end: stop,
                        url: source_cow(dest_url),
                        title: (!title.is_empty()).then(|| source_cow(title)),
                    })
                }
                _ => None,
            });
    }

    // Keep character references as written, but unescape punctuation in
    // both URL forms and all three title forms.
    let url = cap.get(2).or_else(|| cap.get(3))?;
    let title = cap
        .get(4)
        .or_else(|| cap.get(5))
        .or_else(|| cap.get(6))
        .map(|m| Cow::Owned(unescape_commonmark_punctuation(m.as_str())));
    Some(ContainerTarget {
        end: span.end,
        url: Cow::Owned(unescape_commonmark_punctuation(url.as_str().trim())),
        title,
    })
}

/// Links, images and footnote references after context filtering.
///
/// `links` and `images` hold only constructs a CommonMark renderer turns into a
/// link or image. A reference whose label has no definition renders as literal
/// text, so it is kept apart in `unresolved_links` and `unresolved_images` for
/// the few readers that need the candidates (the undefined-reference rule and
/// the line-wrapping and fix-safety guards).
pub(super) struct FinalizedLinks<'a> {
    pub clipped_labels: Vec<ClippedLabel<'a>>,
    pub links: Vec<ParsedLink<'a>>,
    pub images: Vec<ParsedImage<'a>>,
    pub unresolved_links: Vec<ParsedLink<'a>>,
    pub unresolved_images: Vec<ParsedImage<'a>>,
    pub broken_links: Vec<BrokenLinkInfo>,
    pub footnote_refs: Vec<FootnoteRef>,
}

/// Canonical form of a reference label: the stripped text with every whitespace
/// run collapsed to one space (CommonMark 4.7). Case folding is left to the
/// consumer, which compares with a Unicode case fold.
fn collapse_label(label: &str) -> String {
    label.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Offset of the label's opening bracket in the source of a full reference
/// (`[text][label]`, with or without a leading `!`): the last `[` that is not
/// backslash-escaped, since a label cannot contain an unescaped bracket.
pub(crate) fn reference_label_start(source: &str) -> Option<usize> {
    let mut open = None;
    let mut chars = source.char_indices();
    while let Some((i, c)) = chars.next() {
        match c {
            '\\' => {
                chars.next();
            }
            '[' => open = Some(i),
            _ => {}
        }
    }
    open
}

pub(crate) fn fold_label(label: &str) -> String {
    unicase::UniCase::new(collapse_label(label)).to_folded_case()
}

/// A definition's label in a MkDocs paragraph or container body.
pub(super) fn mkdocs_reference_label<'a>(line: &'a str, with_continuation: Option<&'a str>) -> Option<&'a str> {
    let line = line.trim_end_matches([' ', '\t', '\r']);
    let captures = MKDOCS_REF_DEF.captures(line).or_else(|| {
        let text = with_continuation?.trim_end_matches([' ', '\t', '\r']);
        MKDOCS_REF_DEF.captures(text)
    })?;
    let label = captures.get(1)?.as_str().trim();
    (!label.is_empty() && !label.starts_with('^')).then_some(label)
}

/// Decides whether a reference label has a definition, the one test that
/// separates a rendered reference link from literal bracket text.
///
/// The answer never depends on the destination: `[r]: <>` defines `r` with an
/// empty URL and its references are links.
struct ReferenceResolver<'c> {
    content: &'c str,
    /// [`closing_fence_view`] of [`LintContext::parser_input`](super::LintContext::parser_input).
    parser_input: &'c str,
    lines: &'c [LineInfo],
    html_comment_ranges: &'c [crate::utils::skip_context::ByteRange],
    mdx: Option<&'c super::mdx::MdxContext>,
    flavor: MarkdownFlavor,
    /// Folded heading texts, read only for the Pandoc flavors, where a heading
    /// is an implicit definition of the reference that carries its text.
    heading_labels: std::cell::OnceCell<HashSet<String>>,
    /// The parser's own definitions, built on first use. Construction runs the
    /// parser's first pass, which collects every definition, so the lookup
    /// applies its label normalisation and Unicode case fold and sees
    /// multi-line definitions while ignoring `[r]: /x` in code and raw HTML.
    parser: std::cell::OnceCell<pulldown_cmark::Parser<'c>>,
    /// Folded labels defined where the parser cannot see them: inside a
    /// `markdown="1"` element or a MkDocs container (and, for MDX, anywhere the
    /// MDX reader finds a definition).
    container_defs: std::cell::OnceCell<HashSet<String>>,
}

impl<'c> ReferenceResolver<'c> {
    fn new(
        content: &'c str,
        parser_input: &'c str,
        lines: &'c [LineInfo],
        html_comment_ranges: &'c [crate::utils::skip_context::ByteRange],
        mdx: Option<&'c super::mdx::MdxContext>,
        flavor: MarkdownFlavor,
    ) -> Self {
        Self {
            content,
            parser_input,
            lines,
            html_comment_ranges,
            mdx,
            flavor,
            heading_labels: std::cell::OnceCell::new(),
            parser: std::cell::OnceCell::new(),
            container_defs: std::cell::OnceCell::new(),
        }
    }

    fn container_defs(&self) -> &HashSet<String> {
        self.container_defs.get_or_init(|| {
            if let Some(mdx) = self.mdx {
                return mdx
                    .reference_defs(self.content)
                    .iter()
                    .map(|def| fold_label(&def.id))
                    .collect();
            }
            // A MkDocs container indents its body, and the markdown renderer strips
            // that indent before reading the definitions. Reading the container
            // lines with their indent removed through the parser gives the same
            // normalisation, titles and continuation lines as top-level text.
            //
            // Markdown renderers for these containers read a definition anywhere,
            // even straight after a paragraph line, which the CommonMark parser
            // does not, so single-line definitions are also matched line by line.
            let mut body = String::new();
            let mut defs = HashSet::new();
            for line in self.lines.iter().filter(|line| {
                line.in_mkdocs_container()
                    && !line.in_code_block
                    && !crate::utils::skip_context::is_in_html_comment_ranges(
                        self.html_comment_ranges,
                        line.byte_offset,
                    )
            }) {
                let text = line.content(self.content).trim();
                if let Some(id) = REF_DEF_PATTERN
                    .captures(text)
                    .and_then(|cap| cap.get(1))
                    .map(|m| m.as_str())
                    .filter(|id| !id.starts_with('^'))
                {
                    defs.insert(fold_label(id));
                }
                body.push_str(text);
                body.push('\n');
            }
            if !body.is_empty() {
                let parser = pulldown_cmark::Parser::new_ext(&body, rumdl_parser_options_for(&body));
                defs.extend(
                    parser
                        .reference_definitions()
                        .iter()
                        .map(|(label, _)| fold_label(label)),
                );
            }
            defs
        })
    }

    /// `parser_reported_missing` is true for a label the parser's resolution
    /// callback already rejected, which makes the parser lookup redundant.
    fn is_defined(&self, label: &str, parser_reported_missing: bool) -> bool {
        let container_defs = self.container_defs();
        if !container_defs.is_empty() && container_defs.contains(&fold_label(label)) {
            return true;
        }
        if self.flavor.is_pandoc_compatible()
            && self
                .heading_labels
                .get_or_init(|| {
                    self.lines
                        .iter()
                        .filter_map(|line| line.heading.as_ref())
                        .map(|heading| fold_label(&heading.text))
                        .collect()
                })
                .contains(&fold_label(label))
        {
            return true;
        }
        if parser_reported_missing || self.mdx.is_some() {
            return false;
        }
        let parser = self.parser.get_or_init(|| {
            pulldown_cmark::Parser::new_ext(self.parser_input, rumdl_parser_options_for(self.parser_input))
        });
        parser.reference_definitions().get(&collapse_label(label)).is_some()
    }
}

/// Phase B: Filter images by code_spans, run regex fallbacks, and sort results.
/// Requires code_spans which are computed after heading detection.
pub(super) fn finalize_links_and_images<'a>(
    content: &'a str,
    lines: &[LineInfo],
    flavor: MarkdownFlavor,
    exclusions: &LinkExclusions<'_>,
    mut result: ParsedLinks<'a>,
) -> FinalizedLinks<'a> {
    use crate::utils::skip_context::{is_in_html_comment_ranges, is_mkdocs_snippet_line};

    let mut positions = super::source_positions::SourcePositions::new(content, lines);

    let LinkExclusions {
        parser_input,
        has_link_target,
        code_blocks,
        code_spans,
        container_targets,
        html_comment_ranges,
        mdx,
    } = *exclusions;

    let fence_view = closing_fence_view(parser_input, rumdl_parser_options_for(parser_input));
    let resolver = ReferenceResolver::new(content, &fence_view, lines, html_comment_ranges, mdx, flavor);
    // The fallbacks below read the source, where the code of a `highlight`
    // shortcode is not masked.
    let is_highlighted = |start: usize| parser_input.as_bytes()[start] != content.as_bytes()[start];
    let mut unresolved_links: Vec<ParsedLink<'a>> = Vec::new();
    let mut unresolved_images: Vec<ParsedImage<'a>> = Vec::new();

    // Filter out images that fall inside code spans (deferred from Phase A)
    result
        .images
        .retain(|img| !super::LintContext::binary_search_ranges(code_spans, img.byte_offset));
    result
        .clipped_labels
        .retain(|img| !super::LintContext::binary_search_ranges(code_spans, img.span.start));

    // Convert broken links to ParsedLink and add them to result.links
    for broken in &result.broken_links {
        let start_pos = broken.span.start;
        let span_end = broken.span.end;

        if is_in_html_comment_ranges(html_comment_ranges, start_pos) {
            continue;
        }

        let (line_idx, line_num, col_start) = positions.position(start_pos);

        if is_mkdocs_snippet_line(lines[line_idx].content(content), flavor) {
            continue;
        }

        let (_, end_line_num, col_end) = positions.position(span_end);

        let raw_span = &content[broken.span.clone()];
        let is_image = raw_span.starts_with('!');
        let bracketed = if is_image { &raw_span[1..] } else { raw_span };
        let link_text = if bracketed.starts_with('[') {
            let mut depth = 0;
            let mut close_pos = None;
            for (i, byte) in bracketed.bytes().enumerate().skip(1) {
                if byte == b'[' {
                    depth += 1;
                } else if byte == b']' {
                    if depth == 0 {
                        close_pos = Some(i);
                        break;
                    } else {
                        depth -= 1;
                    }
                }
            }
            if let Some(pos) = close_pos {
                &bracketed[1..pos]
            } else {
                ""
            }
        } else {
            ""
        };

        let defined = resolver.is_defined(&broken.reference, true);
        let is_reference = true;
        let reference_id = Some(Cow::Owned(broken.reference.to_lowercase()));

        if is_image {
            (if defined {
                &mut result.images
            } else {
                &mut unresolved_images
            })
            .push(ParsedImage {
                line: line_num,
                end_line: end_line_num,
                start_col: col_start,
                end_col: col_end,
                byte_offset: start_pos,
                byte_end: span_end,
                alt_text: Cow::Borrowed(link_text),
                url: Cow::Borrowed(""),
                title: None,
                is_reference,
                reference_id,
                link_type: broken.link_type,
            });
            result.image_found_positions.insert(start_pos);
        } else {
            (if defined {
                &mut result.links
            } else {
                &mut unresolved_links
            })
            .push(ParsedLink {
                line: line_num,
                end_line: end_line_num,
                start_col: col_start,
                end_col: col_end,
                byte_offset: start_pos,
                byte_end: span_end,
                text: Cow::Borrowed(link_text),
                url: Cow::Borrowed(""),
                title: None,
                is_reference,
                reference_id,
                link_type: broken.link_type,
            });
            result.link_found_positions.insert(start_pos);
        }
    }

    // Regex fallback for links: find undefined references missed by pulldown-cmark

    let needs_links = has_link_target
        && memchr::memchr_iter(b'[', content.as_bytes()).any(|start| {
            !result.link_found_positions.contains(&start)
                && (start == 0 || !matches!(content.as_bytes()[start - 1], b'\\' | b'!'))
        });
    // Every regex match starts at '['. If every possible start is already
    // handled by the parser or rejected by the native prefix checks, the
    // fallback cannot add a link. Keep all other cases on the native regex.

    let matches = needs_links
        .then(|| LINK_PATTERN.find_iter(content))
        .into_iter()
        .flatten();

    for full_match in matches {
        let match_start = full_match.start();
        let match_end = full_match.end();

        if mdx.is_some_and(|mdx| !mdx.contains_text(match_start, match_end)) {
            continue;
        }

        if result.link_found_positions.contains(&match_start) {
            continue;
        }

        if match_start > 0 && content.as_bytes().get(match_start - 1) == Some(&b'\\') {
            continue;
        }

        if match_start > 0 && content.as_bytes().get(match_start - 1) == Some(&b'!') {
            continue;
        }

        if CodeBlockUtils::is_in_code_block(code_blocks, match_start) || is_highlighted(match_start) {
            continue;
        }

        if super::LintContext::binary_search_ranges(code_spans, match_start)
            || super::LintContext::binary_search_ranges(container_targets, match_start)
        {
            continue;
        }

        if is_in_html_comment_ranges(html_comment_ranges, match_start) {
            continue;
        }

        let (line_idx, line_num, col_start) = positions.position(match_start);

        if is_mkdocs_snippet_line(lines[line_idx].content(content), flavor) {
            continue;
        }

        if lines.get(line_idx).is_some_and(is_literal_html_context) {
            continue;
        }

        // Match discovery retains the native regex traversal, including spans
        // already covered by parser links. Extract groups only when this match
        // survives the same exclusions and can enter the fallback index.
        let cap = LINK_PATTERN
            .captures_at(content, match_start)
            .expect("the same regex already found this match");
        debug_assert_eq!(cap.get(0).unwrap().range(), full_match.range());
        let text = cap.get(1).map_or("", |m| m.as_str());

        if let Some(ref_id) = cap.get(7) {
            let (_, end_line_num, col_end) = positions.position(match_end);
            let ref_id_str = ref_id.as_str();
            let normalized_ref = if ref_id_str.is_empty() {
                Cow::Owned(text.to_lowercase())
            } else {
                Cow::Owned(ref_id_str.to_lowercase())
            };
            let defined = resolver.is_defined(if ref_id_str.is_empty() { text } else { ref_id_str }, false);

            (if defined {
                &mut result.links
            } else {
                &mut unresolved_links
            })
            .push(ParsedLink {
                line: line_num,
                end_line: end_line_num,
                start_col: col_start,
                end_col: col_end,
                byte_offset: match_start,
                byte_end: match_end,
                text: Cow::Borrowed(text),
                url: Cow::Borrowed(""),
                title: None,
                is_reference: true,
                reference_id: Some(normalized_ref),
                link_type: LinkType::Reference,
            });
        } else if let Some(line_info) = lines.get(line_idx)
            && line_info.in_mkdocs_container()
        {
            let Some(ContainerTarget {
                end: match_end,
                url,
                title,
            }) = container_inline_target(content, &cap, container_targets)
            else {
                continue;
            };
            let (_, end_line_num, col_end) = positions.position(match_end);
            result.links.push(ParsedLink {
                line: line_num,
                end_line: end_line_num,
                start_col: col_start,
                end_col: col_end,
                byte_offset: match_start,
                byte_end: match_end,
                text: Cow::Borrowed(text),
                url,
                title,
                is_reference: false,
                reference_id: None,
                link_type: LinkType::Inline,
            });
        }
    }

    // Regex fallback for images: find undefined references missed by pulldown-cmark

    let needs_images = has_link_target
        && memchr::memchr_iter(b'!', content.as_bytes()).any(|start| {
            content.as_bytes().get(start + 1) == Some(&b'[')
                && !result.image_found_positions.contains(&start)
                && (start == 0 || content.as_bytes()[start - 1] != b'\\')
        });

    let matches = needs_images
        .then(|| IMAGE_PATTERN.find_iter(content))
        .into_iter()
        .flatten();

    for full_match in matches {
        let match_start = full_match.start();
        let match_end = full_match.end();

        if mdx.is_some_and(|mdx| !mdx.contains_text(match_start, match_end)) {
            continue;
        }

        if result.image_found_positions.contains(&match_start) {
            continue;
        }

        if match_start > 0 && content.as_bytes().get(match_start - 1) == Some(&b'\\') {
            continue;
        }

        if CodeBlockUtils::is_in_code_block(code_blocks, match_start)
            || is_highlighted(match_start)
            || super::LintContext::binary_search_ranges(code_spans, match_start)
            || super::LintContext::binary_search_ranges(container_targets, match_start)
            || is_in_html_comment_ranges(html_comment_ranges, match_start)
        {
            continue;
        }

        let (line_idx, line_num, col_start) = positions.position(match_start);

        if lines.get(line_idx).is_some_and(is_literal_html_context) {
            continue;
        }

        let cap = IMAGE_PATTERN
            .captures_at(content, match_start)
            .expect("the same regex already found this match");
        debug_assert_eq!(cap.get(0).unwrap().range(), full_match.range());
        let alt_text = cap.get(1).map_or("", |m| m.as_str());

        if let Some(ref_id) = cap.get(7) {
            let (_, end_line_num, col_end) = positions.position(match_end);
            let ref_id_str = ref_id.as_str();
            let normalized_ref = if ref_id_str.is_empty() {
                Cow::Owned(alt_text.to_lowercase())
            } else {
                Cow::Owned(ref_id_str.to_lowercase())
            };
            let defined = resolver.is_defined(if ref_id_str.is_empty() { alt_text } else { ref_id_str }, false);

            (if defined {
                &mut result.images
            } else {
                &mut unresolved_images
            })
            .push(ParsedImage {
                line: line_num,
                end_line: end_line_num,
                start_col: col_start,
                end_col: col_end,
                byte_offset: match_start,
                byte_end: match_end,
                alt_text: Cow::Borrowed(alt_text),
                url: Cow::Borrowed(""),
                title: None,
                is_reference: true,
                reference_id: Some(normalized_ref),
                link_type: LinkType::Reference,
            });
        } else if let Some(line_info) = lines.get(line_idx)
            && line_info.in_mkdocs_container()
        {
            let Some(ContainerTarget {
                end: match_end,
                url,
                title,
            }) = container_inline_target(content, &cap, container_targets)
            else {
                continue;
            };
            let (_, end_line_num, col_end) = positions.position(match_end);
            result.images.push(ParsedImage {
                line: line_num,
                end_line: end_line_num,
                start_col: col_start,
                end_col: col_end,
                byte_offset: match_start,
                byte_end: match_end,
                alt_text: Cow::Borrowed(alt_text),
                url,
                title,
                is_reference: false,
                reference_id: None,
                link_type: LinkType::Inline,
            });
        }
    }

    // Sort by line number so binary search consumers work correctly.
    result.links.sort_by_key(|l| (l.line, l.byte_offset));
    result.images.sort_by_key(|i| (i.line, i.byte_offset));
    result.clipped_labels.sort_unstable_by_key(|i| i.span.start);
    unresolved_links.sort_by_key(|l| (l.line, l.byte_offset));
    unresolved_images.sort_by_key(|i| (i.line, i.byte_offset));

    FinalizedLinks {
        clipped_labels: result.clipped_labels,
        links: result.links,
        images: result.images,
        unresolved_links,
        unresolved_images,
        broken_links: result.broken_links,
        footnote_refs: result.footnote_refs,
    }
}

/// True iff the source span of an *inline* link/image carries an explicit
/// empty title — `[t](url "")`, `[t](url '')`, or `[t](url ())`.
///
/// Pulldown-cmark collapses these into the same empty `CowStr<'_>` it emits
/// when a link has no title delimiter at all (`[t](url)`), so the parser-level
/// title alone can't tell them apart. The distinction matters for MD054's
/// auto-fix: a conversion to autolink (`<url>`) would silently drop the
/// `""`/`''`/`()` delimiters the author wrote, changing the document. The
/// planner's reachability check gates Autolink targets on `!has_title`, so
/// preserving "explicit empty" as `Some("")` (instead of collapsing to `None`)
/// is enough to block the unsafe rewrite.
///
/// The detector walks the span backwards from the closing `)` of the inline
/// link, skips optional CommonMark-permitted whitespace between the title and
/// the closing paren, and matches an empty `""`/`''`/`()` pair preceded by
/// the whitespace separator that distinguishes the title from the destination.
/// This is intentionally narrow — anything more elaborate (e.g. a non-empty
/// title) is already represented by pulldown-cmark and doesn't need rescue.
pub(super) fn has_explicit_empty_inline_title(span: &str) -> bool {
    span.strip_suffix(')').is_some_and(has_explicit_empty_title_ending)
}

pub(super) fn has_explicit_empty_title_ending(span: &str) -> bool {
    let bytes = span.as_bytes();
    let mut i = bytes.len();
    while i > 0 && matches!(bytes[i - 1], b' ' | b'\t' | b'\n' | b'\r') {
        i -= 1;
    }
    if i < 2 {
        return false;
    }
    let close = bytes[i - 1];
    let open = match close {
        b'"' => b'"',
        b'\'' => b'\'',
        b')' => b'(',
        _ => return false,
    };
    if bytes[i - 2] != open {
        return false;
    }
    // The empty-title pair must be separated from the destination by at least
    // one whitespace byte — without that gap, the bytes belong to the
    // destination (e.g. an angle-bracketed URL ending in `""`) rather than
    // forming a title delimiter.
    if i < 3 {
        return false;
    }
    matches!(bytes[i - 3], b' ' | b'\t' | b'\n' | b'\r')
}

/// CommonMark §6.1 backslash escapes: a backslash followed by any ASCII
/// punctuation character represents that character literally; backslashes
/// before any other character (or at end of input) are preserved verbatim.
///
/// pulldown-cmark applies this transformation when it parses URLs and titles,
/// so downstream rules that read the parser's `Tag::Link`/`Tag::Image` values
/// see unescaped strings. The regex fallback in `parse_reference_defs` reads
/// the raw source slice between the destination/title delimiters, so it must
/// apply the same transform for the two views to agree. Without this, a
/// definition like `[id]: /path "with \"quote\""` would expose
/// `with \"quote\"` to MD054/MD053, and a transformer that copies that string
/// back into the document would either double-escape or leave the wrong
/// character count.
pub(super) fn unescape_commonmark_punctuation(input: &str) -> String {
    if !input.contains('\\') {
        return input.to_string();
    }
    let mut out = String::with_capacity(input.len());
    let bytes = input.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'\\' && i + 1 < bytes.len() && is_ascii_punctuation(bytes[i + 1]) {
            out.push(bytes[i + 1] as char);
            i += 2;
        } else {
            // Push the next UTF-8 scalar (could be multi-byte).
            let ch_len = utf8_char_len(b);
            out.push_str(&input[i..i + ch_len]);
            i += ch_len;
        }
    }
    out
}

/// CommonMark §6.1: resolve backslash escapes and character references in one
/// pass, as the parser does for a destination or title, so `\&amp;` stays the
/// literal text `&amp;` and `&amp;amp;` becomes `&amp;`.
pub(super) fn unescape_and_decode(input: &str) -> String {
    if !input.contains(['\\', '&']) {
        return input.to_string();
    }
    let mut out = String::with_capacity(input.len());
    let bytes = input.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'\\' && i + 1 < bytes.len() && is_ascii_punctuation(bytes[i + 1]) {
            out.push(bytes[i + 1] as char);
            i += 2;
        } else if b == b'&'
            && let Some((decoded, len)) = character_reference(&input[i..])
        {
            out.push_str(&decoded);
            i += len;
        } else {
            let ch_len = utf8_char_len(b);
            out.push_str(&input[i..i + ch_len]);
            i += ch_len;
        }
    }
    out
}

/// The character reference at the start of `text` (which begins with `&`) and
/// its length in bytes. Numeric references follow CommonMark §2.5: 1 to 7
/// decimal or 1 to 6 hexadecimal digits, and an invalid code point (zero, a
/// surrogate, beyond U+10FFFF) is U+FFFD. Named references are those the
/// shared decoder knows.
fn character_reference(text: &str) -> Option<(String, usize)> {
    let end = text.bytes().take(34).position(|c| c == b';')?;
    let body = &text[1..end];
    if body.is_empty() || !body.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'#') {
        return None;
    }
    let decoded = if let Some(digits) = body.strip_prefix("#x").or_else(|| body.strip_prefix("#X")) {
        numeric_reference(digits, 16, 6)?
    } else if let Some(digits) = body.strip_prefix('#') {
        numeric_reference(digits, 10, 7)?
    } else {
        let decoded = crate::unused_assets::decode_entities(&text[..=end]);
        if decoded == text[..=end] {
            return None;
        }
        decoded
    };
    Some((decoded, end + 1))
}

fn numeric_reference(digits: &str, radix: u32, max_digits: usize) -> Option<String> {
    if digits.is_empty() || digits.len() > max_digits || !digits.chars().all(|c| c.is_digit(radix)) {
        return None;
    }
    let code = u32::from_str_radix(digits, radix).ok()?;
    let ch = char::from_u32(code)
        .filter(|&c| c != '\0')
        .unwrap_or(char::REPLACEMENT_CHARACTER);
    Some(ch.to_string())
}

#[inline]
fn is_ascii_punctuation(b: u8) -> bool {
    // CommonMark §2.1: ASCII punctuation = !"#$%&'()*+,-./:;<=>?@[\]^_`{|}~
    matches!(
        b,
        b'!' | b'"'
            | b'#'
            | b'$'
            | b'%'
            | b'&'
            | b'\''
            | b'('
            | b')'
            | b'*'
            | b'+'
            | b','
            | b'-'
            | b'.'
            | b'/'
            | b':'
            | b';'
            | b'<'
            | b'='
            | b'>'
            | b'?'
            | b'@'
            | b'['
            | b'\\'
            | b']'
            | b'^'
            | b'_'
            | b'`'
            | b'{'
            | b'|'
            | b'}'
            | b'~'
    )
}

#[inline]
fn utf8_char_len(first_byte: u8) -> usize {
    match first_byte {
        0x00..=0x7F => 1,
        0xC0..=0xDF => 2,
        0xE0..=0xEF => 3,
        0xF0..=0xF7 => 4,
        _ => 1, // Continuation/invalid byte; advance by 1 to avoid infinite loop.
    }
}

/// Each definition the parser reads at `starts`, the
/// offsets of `[` opening labels, or `None` where it reads none.
///
/// The parser lists only the first definition of a label, so each label at
/// `starts` gets a prefix no other label in the document holds before the
/// document is parsed again. The prefixes do not change the destination or
/// title grammar.
fn parser_definitions_at(content: &str, starts: &[usize]) -> Vec<Option<ParserDefinition>> {
    let longest_run = content.split(|c| c != '\x7f').map(str::len).max().unwrap_or(0);
    let marker = "\x7f".repeat(longest_run + 1);
    let mut relabeled = String::with_capacity(content.len() + starts.len() * (2 * marker.len() + 8));
    let mut edits = Vec::with_capacity(starts.len());
    let mut copied = 0;
    for (index, &start) in starts.iter().enumerate() {
        relabeled.push_str(&content[copied..=start]);
        copied = start + 1;
        let prefix = format!("{marker}{index}{marker}");
        relabeled.push_str(&prefix);
        edits.push((relabeled.len(), copied));
    }
    relabeled.push_str(&content[copied..]);

    let mut definitions = vec![None; starts.len()];
    let options = rumdl_parser_options_for(content);
    let view = closing_fence_view(&relabeled, options);
    let parser = pulldown_cmark::Parser::new_ext(&view, options);
    for (label, definition) in parser.reference_definitions().iter() {
        let index = label
            .strip_prefix(marker.as_str())
            .and_then(|rest| rest.split_once(marker.as_str()))
            .and_then(|(index, _)| index.parse::<usize>().ok());
        if let Some(index) = index.filter(|&index| index < definitions.len()) {
            // Map past the latest label edit, including edits inside a title.
            let count = edits.partition_point(|&(end, _)| end <= definition.span.end);
            let end = count.checked_sub(1).map_or(definition.span.end, |i| {
                let (relabeled_end, source_end) = edits[i];
                source_end + definition.span.end - relabeled_end
            });
            definitions[index] = Some(ParserDefinition {
                span: starts[index]..end,
                dest: definition.dest.to_string(),
                title: definition.title.as_ref().map(|title| strip_relabels(title, &marker)),
            });
        }
    }
    definitions
}

/// `text` without the prefixes `parser_definitions_at` put inside labels.
fn strip_relabels(text: &str, marker: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find(marker) {
        out.push_str(&rest[..start]);
        let after = &rest[start + marker.len()..];
        let digits = after.bytes().take_while(u8::is_ascii_digit).count();
        if digits > 0
            && let Some(tail) = after[digits..].strip_prefix(marker)
        {
            rest = tail;
        } else {
            out.push_str(marker);
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

/// The destination and title of the definition `text` opens with, as the
/// parser reads them.
fn definition_reading(text: &str) -> Option<(String, Option<String>)> {
    let parser = pulldown_cmark::Parser::new_ext(text, rumdl_parser_options_for(text));
    parser.reference_definitions().iter().next().map(|(_, definition)| {
        (
            definition.dest.to_string(),
            definition.title.as_ref().map(ToString::to_string),
        )
    })
}

/// Whether `c` is whitespace to the parser (0x09 to 0x0D and the space).
fn is_parser_whitespace(c: char) -> bool {
    matches!(c, '\t'..='\r' | ' ')
}

/// Byte offset of the label of a definition written inside a container: past
/// spaces, tabs and any run of list and quote markers. `None` when the text
/// after them does not open with `[`.
fn container_label_offset(line: &str) -> Option<usize> {
    let bytes = line.as_bytes();
    let mut i = 0;
    loop {
        while matches!(bytes.get(i), Some(b' ' | b'\t')) {
            i += 1;
        }
        match bytes.get(i)? {
            b'[' => return Some(i),
            b'>' => i += 1,
            b'-' | b'+' | b'*' => {
                if !matches!(bytes.get(i + 1), None | Some(b' ' | b'\t')) {
                    return None;
                }
                i += 1;
            }
            b'0'..=b'9' => {
                let digits = bytes[i..].iter().take_while(|b| b.is_ascii_digit()).count();
                if digits > 9 || !matches!(bytes.get(i + digits), Some(b'.' | b')')) {
                    return None;
                }
                if !matches!(bytes.get(i + digits + 1), None | Some(b' ' | b'\t')) {
                    return None;
                }
                i += digits + 1;
            }
            _ => return None,
        }
    }
}

/// Whether a label is blank, which the parser never reads as a definition.
fn is_blank_label(label: &str) -> bool {
    label.bytes().all(|b| b == b' ' || (0x09..=0x0d).contains(&b))
}

/// The text of a definition spanning several lines, from its label to the end
/// of its extent, with a map `(text offset, source offset, length)` per line.
///
/// With `quotes` unset every blockquote prefix is stripped from the lines (the
/// line's own blockquote reading). With `quotes` set only that many `>`
/// markers are stripped from the continuation lines, the number written before
/// the label, so a `>` further in stays part of the text.
fn wrapped_definition_text(
    content: &str,
    lines: &[LineInfo],
    line_idx: usize,
    definition: &ParserDefinition,
    quotes: Option<(usize, usize)>,
) -> (String, Vec<(usize, usize, usize)>) {
    let mut text = String::new();
    let mut offsets = Vec::new();
    for (position, line_info) in lines[line_idx..].iter().enumerate() {
        if line_info.byte_offset >= definition.span.end {
            break;
        }
        let (line, base) = match (quotes, line_info.blockquote.as_deref()) {
            (None, Some(bq)) => (bq.content.as_str(), line_info.byte_offset + bq.prefix.len()),
            (Some((quotes, indent)), _) if position > 0 => {
                let raw = line_info.content(content);
                let stripped = strip_quote_markers(raw, quotes, indent);
                (&raw[stripped..], line_info.byte_offset + stripped)
            }
            _ => (line_info.content(content), line_info.byte_offset),
        };
        // The first line's text starts at the label, so list markers and
        // indentation in front of it are not part of the definition.
        let skip = definition.span.start.saturating_sub(base).min(line.len());
        let (line, base) = if position == 0 {
            (&line[skip..], base + skip)
        } else {
            (line, base)
        };
        let len = definition.span.end.saturating_sub(base).min(line.len());
        offsets.push((text.len(), base, len));
        text.push_str(&line[..len]);
        text.push('\n');
    }
    (text, offsets)
}

/// Bytes of leading blockquote markers on `line`, at most `quotes` of them,
/// each followed by one optional space. The first marker may follow the
/// `indent` columns of the enclosing list item plus up to three spaces, later
/// ones up to three. A line without the marker where one is expected is a lazy
/// continuation.
fn strip_quote_markers(line: &str, quotes: usize, indent: usize) -> usize {
    let bytes = line.as_bytes();
    let mut i = 0;
    for marker in 0..quotes {
        let spaces = bytes[i..].iter().take_while(|&&b| b == b' ').count();
        let allowed = if marker == 0 { indent + 3 } else { 3 };
        if spaces > allowed || bytes.get(i + spaces) != Some(&b'>') {
            break;
        }
        i += spaces + 1;
        if bytes.get(i) == Some(&b' ') {
            i += 1;
        }
    }
    i
}

/// Read a wrapped definition using the same grammar as a single-line one.
/// The parser supplies the full extent, so a title may span several lines
/// without consuming following prose. The line's own blockquote reading comes
/// first; a definition it cannot read (an indented `>` run that is the
/// destination, not a quote marker) is read again with only the quote markers
/// written before the label stripped, and that reading is kept only when the
/// parser reads the same destination from it.
fn wrapped_reference_definition(
    content: &str,
    lines: &[LineInfo],
    line_idx: usize,
    definition: &ParserDefinition,
) -> Option<ReferenceDef> {
    let line_start = lines[line_idx].byte_offset;
    let quotes = content[line_start..definition.span.start.max(line_start)]
        .matches('>')
        .count();
    let indent = content[line_start..definition.span.start.max(line_start)]
        .find('>')
        .unwrap_or(0);
    let quotes = (quotes, indent);
    // The parser's own reading is the reference: the first text that reads the
    // same destination and title wins. Stripping only the markers written
    // before the label keeps a `>` further in (a title line indented four
    // columns) as literal text; the line's blockquote reading strips every
    // marker. A definition no text reproduces keeps the line reading.
    let agrees = |text: &str| {
        definition_reading(text)
            .is_some_and(|(destination, title)| destination == definition.dest && title == definition.title)
    };
    for mode in [Some(quotes), None] {
        let (text, offsets) = wrapped_definition_text(content, lines, line_idx, definition, mode);
        if agrees(&text)
            && let Some(read) = read_wrapped_definition(&text, &offsets, line_idx, definition)
        {
            return Some(read);
        }
    }
    // No reconstruction reproduces the parser's title: keep the parser's own,
    // which is the definition's identity, over the stripped text's.
    let (text, offsets) = wrapped_definition_text(content, lines, line_idx, definition, None);
    if let Some(mut read) = read_wrapped_definition(&text, &offsets, line_idx, definition) {
        read.title.clone_from(&definition.title);
        return Some(read);
    }
    let (text, offsets) = wrapped_definition_text(content, lines, line_idx, definition, Some(quotes));
    let mut read = read_wrapped_definition(&text, &offsets, line_idx, definition)?;
    read.title.clone_from(&definition.title);
    (definition_reading(&text)?.0 == definition.dest).then_some(read)
}

fn read_wrapped_definition(
    text: &str,
    offsets: &[(usize, usize, usize)],
    line_idx: usize,
    definition: &ParserDefinition,
) -> Option<ReferenceDef> {
    let cap = REF_DEF_PATTERN.captures(text)?;
    if cap.get(0)?.start() != 0 {
        return None;
    }
    let source_offset = |offset| {
        let index = offsets
            .partition_point(|&(start, _, _)| start <= offset)
            .checked_sub(1)?;
        let (start, base, len) = offsets[index];
        (offset < start + len).then_some(base + offset - start)
    };
    let title_match = cap.get(4).or_else(|| cap.get(5)).or_else(|| cap.get(6));
    let (title_byte_start, title_byte_end) = match title_match {
        Some(m) => (Some(source_offset(m.start() - 1)?), Some(source_offset(m.end())? + 1)),
        None => (None, None),
    };
    // Read semantic title text from this bounded definition, not the relabeled
    // document used to discover duplicates. That pass may have inserted label
    // markers inside a multiline title. The parser also removes continuation
    // indentation and decodes character references for MD054's title identity.
    let parser = pulldown_cmark::Parser::new_ext(text, rumdl_parser_options_for(text));
    let title = parser
        .reference_definitions()
        .iter()
        .next()?
        .1
        .title
        .as_ref()
        .map(ToString::to_string);
    Some(ReferenceDef {
        line: line_idx + 1,
        id: cap[1].to_lowercase(),
        url: unescape_commonmark_punctuation(cap.get(2).or_else(|| cap.get(3))?.as_str()),
        destination: definition.dest.clone(),
        title,
        byte_offset: offsets.first()?.1,
        byte_end: definition.span.end,
        title_byte_start,
        title_byte_end,
    })
}

/// Whether the line reading of a definition the parser reads differs from the
/// parser's: another extent, or a title whose character references the line
/// reading does not resolve.
fn needs_parser_reading(parsed: &ParserDefinition, reference: &ReferenceDef) -> bool {
    parsed.span.end != reference.byte_end || reference.title.as_deref().is_some_and(|title| title.contains('&'))
}

/// Mask standalone Jinja control statements for a reference-definition
/// validation pass, without moving source offsets. Model the more restrictive
/// trim-blocks rendering (no extra blank line at a tag). Expressions, inline
/// statements and left-trimming statements keep their original text.
fn mask_jinja_control_lines(content: &str, lines: &[LineInfo]) -> Option<String> {
    if !content.contains("{%") {
        return None;
    }
    // Only mask tags in actual prose paragraphs. A standalone-looking tag
    // in a multiline reference title (including a duplicate definition) is
    // not paragraph text, and masking it could manufacture a new definition.
    let paragraphs: Vec<_> = document_events(content, rumdl_parser_options_for(content))
        .filter_map(|(event, span)| matches!(event, Event::Start(Tag::Paragraph)).then_some(span))
        .collect();
    let mut masked = None;
    let mut raw = false;
    for (start, end) in crate::utils::jinja_utils::find_jinja_ranges(content) {
        let tag = &content[start..end];
        if !tag.starts_with("{%") {
            continue;
        }
        let Some(body) = tag.strip_prefix("{%").and_then(|tag| tag.strip_suffix("%}")) else {
            continue;
        };
        let left_trim = body.starts_with('-');
        let body = body.trim_matches(['+', '-', ' ', '\t', '\r', '\n']);
        if raw {
            if body == "endraw" {
                raw = false;
            }
            continue;
        }
        if body == "raw" {
            raw = true;
            continue;
        }
        if left_trim || !matches!(body.split_whitespace().next(), Some("if" | "endif" | "for" | "endfor")) {
            continue;
        }
        let paragraph_index = paragraphs.partition_point(|range| range.start <= start);
        if paragraph_index == 0 || end > paragraphs[paragraph_index - 1].end {
            continue;
        }
        let index = lines.partition_point(|line| line.byte_offset <= start);
        let Some(line) = index.checked_sub(1).and_then(|i| lines.get(i)) else {
            continue;
        };
        if end > line.byte_offset + line.byte_len
            || line.content(content).trim() != tag
            || line.in_code_block
            || line.in_code_span_continuation
            || line.in_front_matter
            || line.in_html_block
            || line.in_html_comment
            || line.in_math_block
        {
            continue;
        }
        // A preceding unmasked tag can trim away the very blank line that
        // would otherwise separate this block from prose.
        let before = content[..start].trim_end();
        if before.ends_with("-%}") || before.ends_with("-}}") || before.ends_with("-#}") {
            continue;
        }
        let buffer = masked.get_or_insert_with(|| content.as_bytes().to_vec());
        buffer[start..end].fill(b' ');
        // Keep the tag line's ending as the preceding line's ending. This
        // removes the extra blank line without moving the following content.
        if let Some(previous) = index.checked_sub(2).and_then(|i| lines.get(i)) {
            buffer[previous.byte_offset + previous.byte_len..line.byte_offset].fill(b' ');
        }
        if tag.ends_with("-%}") {
            // A right-trim marker removes any following blank lines as well.
            let mut previous = line;
            for next in lines[index..].iter().take_while(|next| next.is_blank) {
                buffer[previous.byte_offset + previous.byte_len..next.byte_offset].fill(b' ');
                previous = next;
            }
        }
    }
    masked.map(|bytes| String::from_utf8(bytes).expect("replacing complete tags with spaces preserves UTF-8"))
}

/// The link reference definitions of a document: the lines written as one
/// that the Markdown parser reads as one, plus those the flavor reads where
/// the parser sees text.
///
/// A line shaped like a definition is text when it continues a paragraph, a
/// list item or a definition list term, or sits in a code block, heading,
/// table or HTML block. `parser_definitions`
/// holds the parser's first definition of each label; a repeated label's
/// definition is consumed by the parser without being listed there, so a
/// line not found among them is a definition exactly when the parser reads
/// one there once its label is unique. A line inside the title of another
/// definition, or in any block that swallows it, is then text. MkDocs
/// containers read definitions anywhere in their body, and
/// a definition straight after a Pandoc div fence, a container's opening or
/// closing marker, a kramdown block attribute list or extension block, or
/// after another such definition, is one where the flavor ends the block
/// before it.
pub(super) fn parse_reference_defs(
    content: &str,
    parser_input: &str,
    lines: &[LineInfo],
    flavor: MarkdownFlavor,
    parser_definitions: &[ParserDefinition],
) -> Vec<ReferenceDef> {
    let mut refs = Vec::with_capacity(lines.len() / 20);
    // Definitions the parser does not list, with their label offsets, to be
    // checked against the parser once every line is read.
    // Each entry is (reference index, label offset, whether it is wrapped,
    // whether it sits deeper than a definition may be written outside a container).
    let mut unlisted: Vec<(usize, usize, bool, bool)> = Vec::new();
    // The last line of the latest definition the flavor alone reads.
    let mut flavor_definition_end: Option<usize> = None;

    for (line_idx, line_info) in lines.iter().enumerate() {
        // Front matter is metadata, never read as Markdown.
        if line_info.in_code_block || line_info.in_front_matter {
            continue;
        }

        let line_num = line_idx + 1;

        // Reference definitions are document-global per CommonMark even inside a
        // blockquote (`> [id]: url`). Match the quoted content and offset the byte
        // positions past the blockquote prefix; plain lines are matched verbatim.
        let (line, base_offset) = match line_info.blockquote.as_deref() {
            Some(bq) => (bq.content.as_str(), line_info.byte_offset + bq.prefix.len()),
            None => (line_info.content(content), line_info.byte_offset),
        };

        // A definition is written 0-3 spaces in. Deeper, or after list or quote
        // markers on the same line, it can still be one inside a container; the
        // text from the label on is then read like any other line, and the
        // parser has to confirm it.
        let plain = line.trim_start_matches(' ');
        let (line, base_offset, deep) = if plain.starts_with('[') && line.len() - plain.len() <= 3 {
            (line, base_offset, false)
        } else if let Some(label) = container_label_offset(line) {
            (&line[label..], base_offset + label, true)
        } else {
            continue;
        };

        if let Some(cap) = REF_DEF_PATTERN.captures(line) {
            let id_raw = cap.get(1).unwrap().as_str();

            // Skip footnote definitions
            if id_raw.starts_with('^') {
                continue;
            }

            if is_blank_label(id_raw) {
                continue;
            }

            let id = id_raw.to_lowercase();
            // Group 2: <...> destination (angle-bracket content stripped).
            // Group 3: bare destination.
            // CommonMark §6.1: apply backslash unescape so the regex fallback
            // produces the same string as pulldown-cmark's parsed value.
            let raw_destination = cap
                .get(2)
                .or_else(|| cap.get(3))
                .expect("destination alternation always matches")
                .as_str()
                .to_string();
            let url = unescape_commonmark_punctuation(&raw_destination);
            // Group 4: "..." title, group 5: '...' title, group 6: (...) title.
            let title_match = cap.get(4).or_else(|| cap.get(5)).or_else(|| cap.get(6));

            let match_obj = cap.get(0).unwrap();
            let byte_offset = base_offset + match_obj.start();

            // The definition ends at its last non-whitespace byte, as the parser's does.
            let mut byte_end =
                base_offset + match_obj.start() + match_obj.as_str().trim_end_matches(is_parser_whitespace).len();
            let mut raw_title = title_match.map(|m| m.as_str().to_string());
            let mut title = title_match.map(|m| unescape_commonmark_punctuation(m.as_str()));
            let (mut title_byte_start, mut title_byte_end) = if let Some(m) = title_match {
                let start = base_offset + m.start().saturating_sub(1);
                let end = base_offset + m.end() + 1;
                (Some(start), Some(end))
            } else {
                (None, None)
            };

            // CommonMark §4.7: when the destination line carries no title, the
            // title may be on the immediately following line (no blank line
            // between, same blockquote context, not in a code block). Pull it in
            // so the whole definition is one reference definition.
            if title_match.is_none()
                && let Some(next) = lines.get(line_idx + 1)
                && !next.in_code_block
            {
                let cur_nesting = line_info.blockquote.as_deref().map_or(0, |bq| bq.nesting_level);
                let (next_line, next_base, next_nesting) = match next.blockquote.as_deref() {
                    Some(bq) => (
                        bq.content.as_str(),
                        next.byte_offset + bq.prefix.len(),
                        bq.nesting_level,
                    ),
                    None => (next.content(content), next.byte_offset, 0),
                };
                if next_nesting == cur_nesting
                    && let Some(tcap) = REF_DEF_TITLE_CONTINUATION.captures(next_line)
                {
                    let tmatch = tcap
                        .get(1)
                        .or_else(|| tcap.get(2))
                        .or_else(|| tcap.get(3))
                        .expect("title alternation always matches");
                    raw_title = Some(tmatch.as_str().to_string());
                    title = Some(unescape_commonmark_punctuation(tmatch.as_str()));
                    title_byte_start = Some(next_base + tmatch.start().saturating_sub(1));
                    title_byte_end = Some(next_base + tmatch.end() + 1);
                    byte_end = next_base + next_line.trim_end_matches(is_parser_whitespace).len();
                }
            }

            let label_start =
                byte_offset + (match_obj.as_str().len() - match_obj.as_str().trim_start_matches(' ').len());
            let listed = parser_definitions.binary_search_by_key(&label_start, |definition| definition.span.start);
            let destination = match listed {
                Ok(index) => parser_definitions[index].dest.clone(),
                Err(_) => {
                    let after_flavor_marker = line_idx
                        .checked_sub(1)
                        .and_then(|previous| lines.get(previous))
                        .is_some_and(|previous| {
                            previous.is_container_marker
                                || previous.is_kramdown_block_ial
                                || previous.in_kramdown_extension_block
                                || (flavor.is_pandoc_compatible() && previous.is_div_marker)
                        });
                    let read_by_flavor = !deep
                        && (line_info.in_mkdocs_container()
                            || after_flavor_marker
                            || flavor_definition_end.is_some_and(|end| end + 1 == line_idx));
                    if read_by_flavor {
                        let last_line = lines[line_idx..]
                            .iter()
                            .take_while(|line| line.byte_offset < byte_end)
                            .count();
                        flavor_definition_end = Some(line_idx + last_line.max(1) - 1);
                        // The definition keeps the extent the flavor read; its
                        // destination and title are the parser's reading of that
                        // text, or the written values resolved the same way.
                        match definition_reading(&content[label_start..byte_end.max(label_start)]) {
                            Some((destination, parsed_title)) => {
                                if let Some(parsed_title) = parsed_title {
                                    title = Some(parsed_title);
                                } else {
                                    title = raw_title.as_deref().map(unescape_and_decode);
                                }
                                destination
                            }
                            None => {
                                title = raw_title.as_deref().map(unescape_and_decode);
                                unescape_and_decode(&raw_destination)
                            }
                        }
                    } else {
                        // Set once the parser has been asked about every such line.
                        unlisted.push((refs.len(), label_start, false, deep));
                        String::new()
                    }
                }
            };

            let mut reference = ReferenceDef {
                line: line_num,
                id,
                url,
                destination,
                title,
                byte_offset,
                byte_end,
                title_byte_start,
                title_byte_end,
            };
            // The parser's extent and decoded title win over the line reading
            // where they differ: a title that closes on a later line, or one
            // holding a character reference.
            if let Ok(index) = listed
                && needs_parser_reading(&parser_definitions[index], &reference)
                && let Some(read) = wrapped_reference_definition(content, lines, line_idx, &parser_definitions[index])
            {
                reference = ReferenceDef {
                    byte_offset: reference.byte_offset,
                    ..read
                };
            }
            refs.push(reference);
        } else if let Some(cap) = REF_DEF_LABEL_ONLY
            .captures(line)
            .or_else(|| REF_DEF_TITLE_OPEN.captures(line))
            && !cap[1].starts_with('^')
            && !is_blank_label(&cap[1])
        {
            // CommonMark §4.7: the destination (and title) may sit on the lines
            // after the label (`[id]:\n  https://…`), as Prettier and markdownlint
            // wrap a long definition. The line-by-line pattern cannot see across
            // the line ending, so take the parser's reading of the definition.
            let label_start = base_offset + (line.len() - line.trim_start_matches(' ').len());
            match parser_definitions.binary_search_by_key(&label_start, |definition| definition.span.start) {
                Ok(index) => {
                    if let Some(reference) =
                        wrapped_reference_definition(content, lines, line_idx, &parser_definitions[index])
                    {
                        refs.push(reference);
                    }
                }
                Err(_) => {
                    // Repeated labels are consumed but not listed by the
                    // parser. Validate them in the same batch as inline ones.
                    unlisted.push((refs.len(), label_start, true, deep));
                    refs.push(ReferenceDef {
                        line: line_num,
                        id: cap[1].to_lowercase(),
                        url: String::new(),
                        destination: String::new(),
                        title: None,
                        byte_offset: base_offset,
                        byte_end: base_offset + line.len(),
                        title_byte_start: None,
                        title_byte_end: None,
                    });
                }
            }
        }
    }

    if !unlisted.is_empty() {
        let starts: Vec<usize> = unlisted.iter().map(|&(_, start, _, _)| start).collect();
        let mut definitions = parser_definitions_at(parser_input, &starts);
        // Only a line outside a container is read once Jinja control lines are
        // masked: the parser has to read a deeper one as it is written.
        if unlisted
            .iter()
            .zip(&definitions)
            .any(|(&(_, _, _, deep), def)| def.is_none() && !deep)
            && let Some(masked) = mask_jinja_control_lines(parser_input, lines)
        {
            let missing: Vec<_> = unlisted
                .iter()
                .zip(&definitions)
                .filter_map(|(&(_, start, _, deep), def)| (def.is_none() && !deep).then_some(start))
                .collect();
            let mut recovered = parser_definitions_at(&masked, &missing).into_iter();
            for (&(_, _, _, deep), definition) in unlisted.iter().zip(&mut definitions) {
                if definition.is_none() && !deep {
                    *definition = recovered.next().flatten();
                }
            }
        }
        let mut read = vec![true; refs.len()];
        for (&(index, _, wrapped, _), definition) in unlisted.iter().zip(definitions) {
            match definition {
                Some(definition) if wrapped => {
                    if let Some(reference) =
                        wrapped_reference_definition(content, lines, refs[index].line - 1, &definition)
                    {
                        refs[index] = reference;
                    } else {
                        read[index] = false;
                    }
                }
                Some(definition) => {
                    if needs_parser_reading(&definition, &refs[index])
                        && let Some(read) =
                            wrapped_reference_definition(content, lines, refs[index].line - 1, &definition)
                    {
                        refs[index] = ReferenceDef {
                            byte_offset: refs[index].byte_offset,
                            ..read
                        };
                    } else {
                        refs[index].destination = definition.dest;
                    }
                }
                None => read[index] = false,
            }
        }
        let mut read = read.into_iter();
        refs.retain(|_| read.next().unwrap_or(true));
    }

    if flavor == MarkdownFlavor::MkDocs {
        refs.retain_mut(|reference| python_markdown_reads(content, reference));
    }
    if flavor == MarkdownFlavor::Kramdown {
        refs.retain_mut(|reference| kramdown_reads(content, reference));
    }

    refs
}

/// Whether Python-Markdown reads `reference` as a definition, whose grammar is
/// narrower than CommonMark's: a destination holds no whitespace, also between
/// angle brackets, only spaces, tabs and line endings separate it from the colon
/// and the title, a title sits on one line, and only spaces and tabs follow on the
/// last line. A title on a line of its own that breaks any of the last three is
/// prose, and the definition before it stands without a title.
fn python_markdown_reads(content: &str, reference: &mut ReferenceDef) -> bool {
    if reference.url.chars().any(char::is_whitespace) {
        return false;
    }
    let reads_whole =
        |reference: &ReferenceDef| plain_separators(content, reference) && ends_its_line(content, reference);
    let reads = (title_is_one_line(content, reference) && reads_whole(reference))
        || (drop_title_on_its_own_line(content, reference) && reads_whole(reference));
    if reads && reference.title_byte_start.is_none() {
        take_title_from_next_line(content, reference);
    }
    reads
}

/// Whether kramdown reads `reference` as a definition, whose grammar is narrower
/// than CommonMark's: the label holds no `]`, the destination starts on the
/// label's line, and a title sits on one line. A title on a line of its own that
/// spans lines is prose, and the definition before it stands without a title.
fn kramdown_reads(content: &str, reference: &mut ReferenceDef) -> bool {
    let written = &content[reference.byte_offset..reference.byte_end];
    let after_label = written
        .find('[')
        .and_then(|open| written[open..].find(']').map(|close| &written[open + close + 1..]));
    let destination_on_label_line = after_label
        .and_then(|rest| rest.strip_prefix(':'))
        .is_some_and(|rest| !rest.trim_start_matches([' ', '\t']).starts_with(['\n', '\r']));
    destination_on_label_line
        && (title_is_one_line(content, reference) || drop_title_on_its_own_line(content, reference))
}

/// Extends an untitled `reference` over the next line when Python-Markdown reads
/// that line as its title: after spaces, tabs and no more quote markers than the
/// definition's own line has (one more opens a new quote), a whole line of
/// `"..."`, `'...'` or `(...)`, matched greedily, so `"A "quoted" title"` is one
/// title where CommonMark reads no title and a paragraph. The title is decoded
/// as every other definition title is, so rules compare it with decoded values.
fn take_title_from_next_line(content: &str, reference: &mut ReferenceDef) {
    let Some(newline) = content[reference.byte_end..].find('\n') else {
        return;
    };
    let definition_line = content[..reference.byte_offset]
        .rfind('\n')
        .map_or(0, |newline| newline + 1);
    let label = content[reference.byte_offset..]
        .find('[')
        .map_or(reference.byte_offset, |bracket| reference.byte_offset + bracket);
    let depth = content[definition_line..label].matches('>').count();
    let line_start = reference.byte_end + newline + 1;
    let line_end = content[line_start..]
        .find('\n')
        .map_or(content.len(), |newline| line_start + newline);
    let line = &content[line_start..line_end];
    let after_markers = line.trim_start_matches([' ', '\t', '>']);
    if line[..line.len() - after_markers.len()].matches('>').count() > depth {
        return;
    }
    let body = after_markers.trim_end_matches([' ', '\t', '\r']);
    let start = line_start + (line.len() - after_markers.len());
    let close = match body.chars().next() {
        Some('(') => ')',
        Some(quote @ ('"' | '\'')) => quote,
        _ => return,
    };
    if body.len() < 2 || !body.ends_with(close) {
        return;
    }
    let end = start + body.len();
    reference.title = Some(unescape_and_decode(&body[1..body.len() - 1])).filter(|title| !title.is_empty());
    reference.title_byte_start = Some(start);
    reference.title_byte_end = Some(end);
    reference.byte_end = end;
}

/// Whether only spaces, tabs and line endings separate the destination of
/// `reference` from its colon and from its title, if any.
fn plain_separators(content: &str, reference: &ReferenceDef) -> bool {
    let end = reference.title_byte_start.unwrap_or(reference.byte_end);
    content
        .get(reference.byte_offset..end)
        .and_then(|source| source.find("]:").map(|colon| &source[colon + 2..]))
        .is_none_or(|separators| {
            !separators.contains(|c: char| c.is_whitespace() && !matches!(c, ' ' | '\t' | '\n' | '\r'))
        })
}

/// Whether the title of `reference`, if any, stays on one line.
fn title_is_one_line(content: &str, reference: &ReferenceDef) -> bool {
    reference
        .title_byte_start
        .zip(reference.title_byte_end)
        .is_none_or(|(start, end)| {
            content
                .get(start..end)
                .is_some_and(|title| !title.contains(['\n', '\r']))
        })
}

/// Whether only spaces and tabs follow `reference` on its last line.
fn ends_its_line(content: &str, reference: &ReferenceDef) -> bool {
    let line_end = content[reference.byte_end..]
        .find('\n')
        .map_or(content.len(), |newline| reference.byte_end + newline);
    !content[reference.byte_offset..line_end]
        .trim_end_matches([' ', '\t', '\r'])
        .ends_with(char::is_whitespace)
}

/// Ends `reference` before its title when the title opens a line of its own,
/// and reports whether it did.
fn drop_title_on_its_own_line(content: &str, reference: &mut ReferenceDef) -> bool {
    let Some(start) = reference.title_byte_start else {
        return false;
    };
    let line_start = content[..start].rfind('\n').map_or(0, |newline| newline + 1);
    let opens_its_line = line_start > reference.byte_offset
        && content[line_start..start]
            .chars()
            .all(|c| c.is_whitespace() || c == '>');
    if !opens_its_line {
        return false;
    }
    reference.title = None;
    reference.title_byte_start = None;
    reference.title_byte_end = None;
    reference.byte_end = content[..line_start].trim_end_matches(['\n', '\r']).len();
    true
}

/// A definition a link may resolve to, with its label folded for matching.
pub(super) struct DefinitionCandidate {
    pub(super) label: String,
    pub(super) definition: ParserDefinition,
}

/// The definitions links may resolve to, in source order: those the Markdown
/// parser reads, and those in `reference_defs` that only the flavor reads,
/// where it starts a block the parser continues. A label can occur more than
/// once; which occurrence a link resolves to depends on which of them are in
/// the document body, so the choice is left to the reader of this list.
pub(super) fn definition_candidates(
    content: &str,
    parser_definitions: Vec<ParserDefinition>,
    reference_defs: &[ReferenceDef],
) -> Vec<DefinitionCandidate> {
    let parser_starts: HashSet<usize> = parser_definitions.iter().map(|d| d.span.start).collect();
    let mut candidates: Vec<DefinitionCandidate> = parser_definitions
        .into_iter()
        .filter_map(|definition| {
            Some(DefinitionCandidate {
                label: fold_label(&written_label(content, definition.span.start)?),
                definition,
            })
        })
        .collect();
    for def in reference_defs {
        let start = definition_label_start(content, def);
        if parser_starts.contains(&start) {
            continue;
        }
        candidates.push(DefinitionCandidate {
            label: fold_label(&def.id),
            definition: ParserDefinition {
                span: start..def.byte_end,
                dest: def.destination.clone(),
                title: def.title.clone(),
            },
        });
    }
    candidates.sort_by_key(|candidate| candidate.definition.span.start);
    candidates
}

/// Puts the code of `highlight` shortcodes back into the destinations, titles and
/// labels the parser read from a document with that code masked.
pub(super) struct MaskedLinks<'a> {
    bodies: MaskedBodies<'a>,
}

impl<'a> MaskedLinks<'a> {
    pub(super) fn new(bodies: MaskedBodies<'a>) -> Self {
        Self { bodies }
    }

    fn target(
        &self,
        span: std::ops::Range<usize>,
        dest: &str,
        title: Option<&str>,
    ) -> Option<(String, Option<String>)> {
        let [dest, text] = self.bodies.restore(span, [dest, title.unwrap_or_default()])?;
        Some((dest, title.map(|_| text)))
    }

    pub(super) fn restore_definitions(
        &self,
        definitions: &mut [ParserDefinition],
        reference_defs: &mut [ReferenceDef],
    ) {
        for definition in definitions {
            let title = definition.title.as_deref();
            if let Some((dest, title)) = self.target(definition.span.clone(), &definition.dest, title) {
                definition.dest = dest;
                definition.title = title;
            }
        }
        // The title of these is usually read from the source, unlike the destination,
        // so each is looked for in its own part of the definition.
        for def in reference_defs {
            let title_start = def.title_byte_start.unwrap_or(def.byte_end);
            if let Some([dest]) = self.bodies.restore(def.byte_offset..title_start, [&def.destination]) {
                def.destination = dest;
            }
            if let Some(title) = &mut def.title
                && let Some([text]) = self.bodies.restore(title_start..def.byte_end, [title])
            {
                *title = text;
            }
        }
    }

    /// Restore the IDs of footnote references, which are read as they are written.
    pub(super) fn restore_footnotes(&self, references: &mut [FootnoteRef]) {
        for reference in references {
            let start = reference.byte_offset + "[^".len();
            if let Some(id) = self.bodies.source_of(start, &reference.id) {
                reference.id = id.to_string();
            }
        }
    }

    /// Restore links and images, whose `definitions` are restored already. Labels
    /// with different code of the same length are one label to the parser, so a
    /// label with code is resolved again, and a link without a definition of its own
    /// moves to the unresolved ones.
    pub(super) fn restore_links<'c>(
        &self,
        definitions: &[DefinitionCandidate],
        links: &mut Vec<ParsedLink<'c>>,
        unresolved_links: &mut Vec<ParsedLink<'c>>,
        images: &mut Vec<ParsedImage<'c>>,
        unresolved_images: &mut Vec<ParsedImage<'c>>,
        clipped_labels: &mut [ClippedLabel<'_>],
    ) {
        let mut by_label: HashMap<&str, &ParserDefinition> = HashMap::new();
        for DefinitionCandidate { label, definition } in definitions {
            by_label.entry(label).or_insert(definition);
        }
        let restore_id = |span: std::ops::Range<usize>, id: &mut Option<Cow<'_, str>>| {
            let restored = id.as_deref().and_then(|id| self.bodies.restore(span, [id]));
            restored
                .map(|[label]| *id = Some(Cow::Owned(label.to_lowercase())))
                .is_some()
        };
        // Whether the link has a definition, if it needs one.
        let restore = |mut span: std::ops::Range<usize>,
                       url: &mut Cow<'_, str>,
                       title: &mut Option<Cow<'_, str>>,
                       id: &mut Option<Cow<'_, str>>| {
            let has_code = restore_id(span.clone(), id);
            if let Some(id) = id {
                let definition = by_label.get(fold_label(id).as_str());
                if has_code {
                    let found = definition.map(|found| (found.dest.clone(), found.title.clone()));
                    let (dest, text) = found.unwrap_or_default();
                    *url = Cow::Owned(dest);
                    *title = text.map(Cow::Owned);
                    return definition.is_some();
                }
                let Some(definition) = definition else {
                    // Without its definition, code in the target cannot be restored.
                    return !has_highlight_tag(url) && !title.as_deref().is_some_and(has_highlight_tag);
                };
                span = definition.span.clone();
            }
            if let Some((dest, text)) = self.target(span, url, title.as_deref()) {
                *url = Cow::Owned(dest);
                *title = text.map(Cow::Owned);
            }
            true
        };
        for link in unresolved_links.iter_mut() {
            restore_id(link.byte_offset..link.byte_end, &mut link.reference_id);
        }
        for image in unresolved_images.iter_mut() {
            restore_id(image.byte_offset..image.byte_end, &mut image.reference_id);
        }
        unresolved_links.extend(links.extract_if(.., |link| {
            let span = link.byte_offset..link.byte_end;
            !restore(span, &mut link.url, &mut link.title, &mut link.reference_id)
        }));
        unresolved_links.sort_by_key(|link| link.byte_offset);
        unresolved_images.extend(images.extract_if(.., |image| {
            let span = image.byte_offset..image.byte_end;
            !restore(span, &mut image.url, &mut image.title, &mut image.reference_id)
        }));
        unresolved_images.sort_by_key(|image| image.byte_offset);
        for label in clipped_labels {
            let is_image = label.image_url.is_some();
            let mut url = label.image_url.take().unwrap_or_default();
            let mut id = label.reference_id.take().map(Cow::Owned);
            restore(label.span.clone(), &mut url, &mut None, &mut id);
            label.image_url = is_image.then_some(url);
            label.reference_id = id.map(Cow::into_owned);
        }
    }
}

/// Byte offset of the `[` opening the label of `def`.
pub(super) fn definition_label_start(content: &str, def: &ReferenceDef) -> usize {
    let rest = &content[def.byte_offset..];
    def.byte_offset + rest.len() - rest.trim_start_matches(' ').len()
}

/// The label of the definition whose `[` is at `start`, as written: up to
/// the first unescaped `]`, without the quote markers that hold its later lines.
fn written_label(content: &str, start: usize) -> Option<Cow<'_, str>> {
    let rest = content.get(start..)?.strip_prefix('[')?;
    let mut escaped = false;
    for (i, c) in rest.char_indices() {
        match c {
            _ if escaped => escaped = false,
            '\\' => escaped = true,
            ']' => {
                let label = &rest[..i];
                if !label.contains('\n') {
                    return Some(Cow::Borrowed(label));
                }
                let line_start = content[..start].rfind('\n').map_or(0, |newline| newline + 1);
                let depth = quote_depth(&content[line_start..start]);
                let lines = label.split('\n').enumerate().map(|(index, line)| match index {
                    0 => line,
                    _ => &line[body_prefix(line, depth)..],
                });
                return Some(Cow::Owned(lines.collect::<Vec<_>>().join("\n")));
            }
            _ => {}
        }
    }
    None
}
