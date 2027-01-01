//! Text reflow utilities for MD013
//!
//! This module implements text wrapping/reflow functionality that preserves
//! Markdown elements like links, emphasis, code spans, etc.

use crate::config::flavor::DollarMath;
use crate::utils::calculate_indentation_width_default;
use crate::utils::mkdocs_attr_list::{ATTR_LIST_PATTERN, is_standalone_attr_list};
use crate::utils::mkdocs_snippets::is_snippet_block_delimiter;
use crate::utils::regex_cache::{
    DISPLAY_MATH_REGEX, EMAIL_PATTERN, EMOJI_SHORTCODE_REGEX, HTML_ENTITY_REGEX, HTML_TAG_PATTERN, WIKI_LINK_REGEX,
};
use crate::utils::sentence_utils::{
    Abbreviations, SentenceEmphasis, ends_with_latin_sentence_punctuation, get_abbreviations, is_cjk_char,
    is_cjk_sentence_ending, is_closing_bracket, is_closing_quote, is_opening_quote, text_ends_with_abbreviation,
    text_ends_with_numbered_abbreviation,
};
use crate::utils::unicode::joins_cjk_soft_break;
use pulldown_cmark::{BrokenLink, CowStr, Event, LinkType, Options, Parser, Tag, TagEnd};
use std::collections::HashSet;
use std::sync::LazyLock;
use unicode_width::UnicodeWidthStr;

/// How reflow joins a soft line break between CJK characters.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum CjkSoftBreak {
    /// Join with a space, as for every other soft break (default).
    #[default]
    Space,
    /// Join without a space when the characters on both sides of the break are
    /// Han, kana or CJK punctuation (see [`joins_cjk_soft_break`]).
    Join,
}

/// Whether punctuation at the end of a link label or image alt text may end
/// the surrounding sentence. The entire Markdown construct remains atomic.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum LinkTextPunctuation {
    /// Only punctuation outside the link or image ends a sentence.
    #[default]
    Ignore,
    /// Consider literal punctuation at the end of its visible text.
    Trailing,
}

/// A literal label terminator on an outermost link/image, in paragraph byte
/// coordinates. Collected in source order with no overlaps, so both starts and
/// ends are strictly increasing and may be searched independently.
#[derive(Clone, Copy)]
struct TerminalLink {
    start: usize,
    end: usize,
    punctuation: char,
}

/// Length calculation mode for reflow
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum ReflowLengthMode {
    /// Count Unicode characters (grapheme clusters)
    Chars,
    /// Count visual display width (CJK = 2 columns, emoji = 2, etc.)
    #[default]
    Visual,
    /// Count raw bytes
    Bytes,
}

/// Calculate the display length of a string based on the length mode
pub(crate) fn display_len(s: &str, mode: ReflowLengthMode) -> usize {
    match mode {
        ReflowLengthMode::Chars => s.chars().count(),
        // Every ASCII byte occupies one column except the CR in a CRLF pair.
        ReflowLengthMode::Visual if s.is_ascii() && !s.contains('\r') => s.len(),
        ReflowLengthMode::Visual => s.width(),
        ReflowLengthMode::Bytes => s.len(),
    }
}

/// Whitespace on which reflow may break and rejoin lines: the space, tab and
/// line ending characters, the only ones CommonMark strips at the edges of a
/// line and HTML collapses into one space.
fn is_breakable_whitespace(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r')
}

/// Whitespace a renderer shows as written: every other Unicode whitespace
/// character. It stays inside the surrounding token so it survives reflow
/// byte-for-byte and never becomes a wrap point, whether it forbids a break
/// (the French `mot\u{00A0}:` pair, a `10\u{00A0}000` thousands separator)
/// or is a visible space of its own (the ideographic space U+3000 that
/// indents CJK prose, the em space U+2003).
fn is_significant_whitespace(c: char) -> bool {
    c.is_whitespace() && !is_breakable_whitespace(c)
}

/// `text` without the breakable whitespace at either end. Significant
/// whitespace there is content and stays.
pub(crate) fn trim_breakable_whitespace(text: &str) -> &str {
    text.trim_matches(is_breakable_whitespace)
}

/// Split text into wrappable tokens on breakable whitespace only.
fn split_breakable_words(text: &str) -> impl Iterator<Item = &str> {
    text.split(is_breakable_whitespace).filter(|word| !word.is_empty())
}

/// Split text into wrappable tokens as [`split_breakable_words`] does, each
/// with the breakable whitespace in front of it in the source. The first
/// token's gap is the text's leading whitespace.
fn split_breakable_words_with_gaps(text: &str) -> Vec<(&str, &str)> {
    let mut tokens = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find(|c| !is_breakable_whitespace(c)) {
        let (gap, from_word) = rest.split_at(start);
        let end = from_word.find(is_breakable_whitespace).unwrap_or(from_word.len());
        let (word, after) = from_word.split_at(end);
        tokens.push((word, gap));
        rest = after;
    }
    tokens
}

/// Classify gaps using the original paragraph, including spans that start on a previous output line.
struct ParagraphSpacing<'a> {
    elements: &'a [Element],
    references: Option<&'a HashSet<String>>,
    footnotes: Option<&'a HashSet<String>>,
    source: std::cell::OnceCell<(String, Vec<(usize, usize)>)>,
    emphasis: std::cell::OnceCell<SentenceEmphasis>,
    abbreviations: Abbreviations,
}

impl<'a> ParagraphSpacing<'a> {
    fn new(
        elements: &'a [Element],
        abbreviations: Abbreviations,
        references: Option<&'a HashSet<String>>,
        footnotes: Option<&'a HashSet<String>>,
    ) -> Self {
        Self {
            elements,
            references,
            footnotes,
            source: Default::default(),
            emphasis: Default::default(),
            abbreviations,
        }
    }

    /// The gap may be trailing whitespace in the previous text element.
    fn separator(&self, element: usize, word_offset: usize, gap: &str) -> &'static str {
        if gap.len() < 2 {
            return " ";
        }
        let (source, pieces) = self.source.get_or_init(|| elements_source_text(self.elements));
        let start = pieces[element].0 + word_offset - gap.len();
        let index = SentenceEmphasis::for_prefix(&source[..start], || {
            self.emphasis
                .get_or_init(|| paragraph_sentence_emphasis(source, self.references, self.footnotes))
        });
        if index.allows_double_space(source, start, &self.abbreviations) {
            "  "
        } else {
            " "
        }
    }
}

/// Parse the paragraph with the document's inline extensions and reference labels.
/// A delimiter in math, a wikilink or a resolved reference belongs to that construct.
fn paragraph_sentence_emphasis(
    text: &str,
    references: Option<&HashSet<String>>,
    footnotes: Option<&HashSet<String>>,
) -> SentenceEmphasis {
    let options = crate::utils::parser_options::rumdl_parser_options_for(text);
    let resolve = |link: BrokenLink<'_>| {
        references
            .is_some_and(|labels| labels.contains(&normalize_reference_label(&link.reference)))
            .then_some((CowStr::Borrowed(""), CowStr::Borrowed("")))
    };
    let mut source = std::borrow::Cow::Borrowed(text);
    if text.contains("[^")
        && let Some(footnotes) = footnotes
    {
        // The parser asks a callback about missing links, but recognizes a
        // footnote only when its definition is present in the parsed text.
        // The old-footnote parser also reports unresolved labels. Keep only
        // those the complete document recognizes and this paragraph uses.
        for event in Parser::new_with_broken_link_callback(text, options | Options::ENABLE_OLD_FOOTNOTES, Some(resolve))
        {
            if let Event::FootnoteReference(id) = event
                && footnotes.contains(&unicase::UniCase::new(&*id).to_folded_case())
            {
                let source = source.to_mut();
                source.push_str("\n\n[^");
                source.push_str(&id);
                source.push_str("]: .");
            }
        }
    }
    let parser = Parser::new_with_broken_link_callback(&source, options, Some(resolve));
    let mut index = SentenceEmphasis::default();
    index.add_parsed_source(&source, parser, |i| i, |_, end| end <= text.len());
    index
}

/// The breakable whitespace that ends the text element before `idx`: the gap
/// the source has in front of the element at `idx`, or nothing when no text
/// element precedes it.
fn gap_before_element(elements: &[Element], idx: usize) -> &str {
    match idx.checked_sub(1).map(|previous| &elements[previous]) {
        Some(Element::Text(previous)) => &previous[previous.trim_end_matches(is_breakable_whitespace).len()..],
        _ => "",
    }
}

/// Whether an inline code span's content can be word-wrapped without altering it.
///
/// Interior whitespace in code spans is literal. Word-splitting collapses a run
/// of whitespace to a single space and cannot represent tabs, so wrapping would
/// corrupt content like `a    b` (four spaces) into `a b`. Only wrap when every
/// breakable-whitespace separator is already a single plain space; a lone
/// leading/trailing space still round-trips (CommonMark normalizes it and the
/// marker-padding path re-adds it for backtick-adjacent content).
fn code_span_wraps_losslessly(content: &str) -> bool {
    let mut prev_ws = false;
    for c in content.chars() {
        let ws = is_breakable_whitespace(c);
        if ws && (prev_ws || c != ' ') {
            return false;
        }
        prev_ws = ws;
    }
    true
}

/// How the inline structure nested inside a span's content constrains where a
/// line break may land.
#[derive(Default)]
struct NestedStructure {
    /// Balanced prose asides, held together only by semantic sentence detection.
    parentheticals: Vec<(usize, usize)>,
    /// Attribute lists, in which no sentence ends. Only sentence detection
    /// fills them in.
    attr_lists: Vec<(usize, usize)>,
    /// Outermost label terminals, sorted by start and end without overlaps.
    terminal_links: Vec<TerminalLink>,
    /// Ranges a break may never land inside, merged into outermost,
    /// non-overlapping ranges. The whitespace in a code span is literal, and
    /// the whitespace in a link destination or an HTML tag is structural, so
    /// replacing it with a newline rewrites the document. A link, image or
    /// attr list is held whole beyond that too, matching how the top level
    /// treats one.
    atomic: Vec<(usize, usize)>,
    /// The delimiter runs of nested emphasis, strong and strikethrough spans.
    /// These marker characters belong to a well-formed span, so they do not
    /// force the whole span to be kept whole, but they are not break points
    /// either: the prose between them breaks at whitespace as usual.
    markers: Vec<(usize, usize)>,
    /// The subset of `markers` that closes a span rather than opening one,
    /// merged so that stacked closers such as the `*_` of `_*text*_` form one
    /// range. A closer travels with the text in front of it and an opener with
    /// the text behind it, so telling the two apart is what lets a line break
    /// land between a closing run and the opening run glued to it.
    marker_closers: Vec<(usize, usize)>,
    /// Every link, image, wikilink and footnote reference the parse recognised,
    /// nested ones included, sorted by start. Where `atomic` folds a construct
    /// into the one enclosing it, this keeps each one's own start, so a sentence
    /// opener can be walked into a link whose text begins with an image.
    links: Vec<(usize, usize)>,
    /// Every code span the parse recognised, sorted by start. A backtick that
    /// opens none is ordinary text, so this is what tells the two apart.
    code_spans: Vec<(usize, usize)>,
}

/// An emphasis, strong or strikethrough span whose end has not been seen yet.
struct OpenSpan {
    /// The span's full range, delimiters included.
    span: (usize, usize),
    /// Bounds of the content found inside it so far. What falls outside these
    /// but inside `span` is the delimiter run.
    content: Option<(usize, usize)>,
}

/// Record an event as content of every enclosing span still open, widening the
/// bounds that separate a span's delimiters from what sits between them.
fn note_span_content(open: &mut [OpenSpan], start: usize, end: usize) {
    for open_span in open.iter_mut() {
        if start >= open_span.span.0 && end <= open_span.span.1 {
            open_span.content = Some(match open_span.content {
                Some((known_start, known_end)) => (known_start.min(start), known_end.max(end)),
                None => (start, end),
            });
        }
    }
}

fn merge_ranges(mut ranges: Vec<(usize, usize)>) -> Vec<(usize, usize)> {
    // A nested construct is reported alongside its parent, so any range
    // starting at or before the current end is already covered by it.
    ranges.sort_unstable();
    let mut merged: Vec<(usize, usize)> = Vec::with_capacity(ranges.len());
    for (start, end) in ranges {
        match merged.last_mut() {
            Some(last) if start <= last.1 => last.1 = last.1.max(end),
            _ => merged.push((start, end)),
        }
    }
    merged
}

/// Complete code, link and image spans in paragraph text, without
/// interpreting reference-like text on a continuation as a definition.
pub(crate) fn inline_literal_ranges(text: &str) -> Vec<(usize, usize)> {
    let mut structure = nested_structure(text, None, AttrLists::Prose, DollarMath::default());
    structure.links.extend(structure.code_spans);
    if text.contains('$') {
        // Parse math with the inline grammar so escapes and code delimiters
        // bind in source order. A closing dollar before a digit is currency.
        for (event, range) in Parser::new_ext(text, Options::ENABLE_MATH).into_offset_iter() {
            if matches!(event, Event::InlineMath(_))
                && !text.as_bytes().get(range.end).is_some_and(u8::is_ascii_digit)
                && !text[range.start + 1..range.end - 1].starts_with(char::is_whitespace)
                && !text[range.start + 1..range.end - 1].ends_with(char::is_whitespace)
            {
                structure.links.push((range.start, range.end));
            }
        }
    }
    merge_ranges(structure.links)
}

/// How attribute lists such as `{.class key="value"}` are read.
#[derive(Clone, Copy, PartialEq, Eq)]
enum AttrLists {
    /// As prose.
    Prose,
    /// Held whole once every other construct is known, as the top level does
    /// when it wraps to a width.
    Wrapping,
    /// Found ahead of math and never cut, for finding where a sentence ends.
    Sentences,
}

impl AttrLists {
    fn wrapping(attr_lists: bool) -> Self {
        if attr_lists { Self::Wrapping } else { Self::Prose }
    }
}

/// Classify the inline constructs nested inside a span's content.
fn nested_structure(
    content: &str,
    defined_references: Option<&HashSet<String>>,
    attr_lists: AttrLists,
    dollar_math: DollarMath,
) -> NestedStructure {
    // All captured links, emphasis, code, HTML, templates, attributes and math
    // require at least one of these opening characters.
    if !content
        .bytes()
        .any(|b| matches!(b, b'[' | b'*' | b'_' | b'~' | b'`' | b'<' | b'{' | b'$'))
    {
        return NestedStructure::default();
    }
    let mut options = Options::empty();
    options.insert(Options::ENABLE_STRIKETHROUGH);

    let mut atomic: Vec<(usize, usize)> = Vec::new();
    let mut markers: Vec<(usize, usize)> = Vec::new();
    let mut marker_closers: Vec<(usize, usize)> = Vec::new();
    let mut links: Vec<(usize, usize)> = Vec::new();
    let mut code_spans: Vec<(usize, usize)> = Vec::new();
    // Emphasis-like spans whose end has not been seen yet, each with the bounds
    // of the content found inside it so far.
    let mut open: Vec<OpenSpan> = Vec::new();

    // The content is inline text, so whitespace starting it is no block
    // structure. Parsed as a document, four columns of it would open an
    // indented code block and hide every construct the content holds, so the
    // parse starts after it and its offsets are moved back.
    let indent = content.len() - content.trim_start_matches([' ', '\t']).len();
    // Definitions belong to the document. A marker inside a reference label
    // cannot close emphasis outside that label when the reference resolves.
    let resolve = |link: BrokenLink<'_>| {
        defined_references
            .is_some_and(|defs| defs.contains(&normalize_reference_label(link.reference.as_ref())))
            .then_some((CowStr::Borrowed(""), CowStr::Borrowed("")))
    };
    let parser = Parser::new_with_broken_link_callback(&content[indent..], options, Some(resolve));
    for (event, range) in parser.into_offset_iter() {
        let (start, end) = (range.start + indent, range.end + indent);
        // An `End` repeats the range its `Start` already contributed, and the
        // one closing a span covers that span whole, which would swallow its
        // own delimiters.
        if !matches!(event, Event::End(_)) {
            note_span_content(&mut open, start, end);
        }
        match event {
            Event::Start(Tag::Link { .. } | Tag::Image { .. }) => {
                atomic.push((start, end));
                links.push((start, end));
            }
            Event::Code(_) => {
                atomic.push((start, end));
                code_spans.push((start, end));
            }
            Event::InlineHtml(_) => {
                atomic.push((start, end));
            }
            Event::Start(Tag::Emphasis | Tag::Strong | Tag::Strikethrough) => {
                open.push(OpenSpan {
                    span: (start, end),
                    content: None,
                });
            }
            Event::End(TagEnd::Emphasis | TagEnd::Strong | TagEnd::Strikethrough) => {
                if let Some(OpenSpan {
                    span: (span_start, span_end),
                    content,
                }) = open.pop()
                {
                    match content {
                        // Whatever sits outside the content is the delimiter run.
                        // Its length is read off the parse rather than assumed,
                        // since `~x~` and `~~x~~` are both strikethrough.
                        Some((content_start, content_end)) => {
                            markers.push((span_start, content_start));
                            markers.push((content_end, span_end));
                            marker_closers.push((content_end, span_end));
                        }
                        // Nothing inside to anchor the delimiters against, so
                        // keep the span whole rather than guess where they end.
                        None => atomic.push((span_start, span_end)),
                    }
                }
            }
            _ => {}
        }
    }

    // Reference-style links and images (`[text][ref]`, `[text][]`, `[text]`) and
    // footnote references need the document's definitions to be recognised, which
    // the parse above has no access to. Reusing the walk the top level runs
    // keeps a link atomic under exactly the same conditions wherever it appears.
    // Nested constructs come along too: the reference image inside
    // `[![alt][img]](url)` is what that link's sentence opens with.
    for span in all_link_spans(content, defined_references) {
        atomic.push((span.start, span.end));
        links.push((span.start, span.end));
    }

    // Constructs pulldown does not model, but that `parse_elements` holds
    // atomic at the top level. Only those that can contain whitespace matter
    // here: an emoji shortcode or HTML entity has no break point inside it.
    if content.contains("[[") {
        for found in WIKI_LINK_REGEX.find_iter(content) {
            atomic.push((found.start(), found.end()));
            links.push((found.start(), found.end()));
        }
    }
    atomic.extend(crate::utils::shortcode_utils::inline_template_ranges(content));

    // A price in an attribute cannot pair with a dollar in the prose. Text
    // that reads as math here may be code to the renderer, so a list is found
    // even where a dollar before it and one in it would pair up.
    let (priced_lists, sentence_lists) = if attr_lists == AttrLists::Sentences && content.contains('{') {
        let (whole, crossing) = sentence_attr_lists(content, &merge_ranges(atomic.clone()));
        let all = merge_ranges(whole.iter().copied().chain(crossing).collect());
        (whole, all)
    } else {
        (Vec::new(), Vec::new())
    };

    // A `$` inside a code span, a link, an HTML tag or a shortcode neither
    // opens nor closes a math span: the code span wins in the renderer, and
    // the top level takes the construct that starts first. Read over a whole
    // paragraph, a `$` in prose and one in a later code span, or two code
    // spans each holding a `$`, would otherwise pair up across the prose
    // between them and hide every sentence end there. Mask only the dollar
    // signs. A link next to a delimiter in $[f](x) = n! A$ must still count
    // as non-whitespace for the strict opening and closing rules.
    if content.contains('$') {
        let held = with_attr_lists(merge_ranges(atomic.clone()), &priced_lists);
        let mut masked = String::with_capacity(content.len());
        let mut next_held = 0;
        for (pos, ch) in content.char_indices() {
            while held.get(next_held).is_some_and(|&(_, end)| end <= pos) {
                next_held += 1;
            }
            if ch == '$' && held.get(next_held).is_some_and(|&(start, _)| start <= pos) {
                masked.push(' ');
            } else {
                masked.push(ch);
            }
        }
        if masked.contains("$$") {
            for found in DISPLAY_MATH_REGEX.find_iter(&masked) {
                atomic.push((found.start(), found.end()));
            }
        }
        let mut from = 0;
        while let Ok(Some(found)) = dollar_math.inline_math_regex().find_from_pos(&masked, from) {
            atomic.push((found.start(), found.end()));
            from = found.end();
        }
    }

    // A MkDocs/kramdown attr list (`{.class key="value"}`) holds interior
    // whitespace that is structural, so breaking inside one rewrites it. The
    // pattern anchors on `{`, so a non-overlapping sweep finds the same units
    // the top level does. Only when the flavor is enabled: otherwise `{a b}` is
    // literal prose and breaks like any other words, matching the top level.
    if attr_lists == AttrLists::Wrapping && content.contains('{') {
        for found in ATTR_LIST_PATTERN.find_iter(content) {
            atomic.push((found.start(), found.end()));
        }
    }

    // Both parses report an outermost inline link, so the same range can arrive
    // twice; a nested one arrives once, from the parse without definitions.
    links.sort_unstable();
    links.dedup();

    // Every list is sorted by start: the merged ones by the merge, which also
    // leaves them non-overlapping and so with their ends in order, the links
    // by the sort above, and the code spans by the parse, since code spans do
    // not nest. Terminal links start empty; the opt-in collector supplies
    // outermost, non-overlapping ranges in source order. A paragraph window
    // bisects these lists on that ordering.
    NestedStructure {
        parentheticals: Vec::new(),
        attr_lists: sentence_lists,
        terminal_links: Vec::new(),
        atomic: merge_ranges(atomic),
        markers: merge_ranges(markers),
        marker_closers: merge_ranges(marker_closers),
        links,
        code_spans,
    }
}

/// Split an emphasis, strong or strikethrough span's content into the units
/// that may be placed on separate lines, or `None` when the span has to stay
/// atomic.
///
/// Breaking such a span at whitespace is safe: emphasis carries across a soft
/// line break, and a newline is whitespace just like the space it replaces, so
/// every delimiter keeps its flanking classification. A `*`, `_` or `~` that is
/// literal text (`publish_event`, `~1M`) stays literal for the same reason.
/// Three things are not safe, and this rules them out:
///
/// - A break inside a code span, link, image or HTML tag. Each is one
///   unbreakable unit, matching how they are already held atomic at the top
///   level, because the whitespace in one is literal or structural.
/// - A stray backtick, or a backslash-escaped `` ` ``, `*`, `_` or `~`. The
///   content's structure is then not fully modelled, so the span is kept whole
///   rather than broken on a guess.
/// - A word of nothing but literal `*`, `_` or `~`. Breaking `**a * b**` at its
///   spaces could put the `*` at the start of a line, turning it into a list
///   item, so the span is kept whole.
///
/// A nested emphasis, strong or strikethrough span is not one of those. The
/// whitespace inside it is ordinary prose whitespace, so it breaks like any
/// other, and only its delimiter runs are held together with the words they
/// flank.
fn breakable_units<'a>(
    content: &'a str,
    defined_references: Option<&HashSet<String>>,
    attr_lists: bool,
    dollar_math: DollarMath,
) -> Option<Vec<&'a str>> {
    // Plain prose cannot hold a nested construct, so every whitespace run is a
    // break point and the parse below can be skipped.
    if !content.contains(['`', '*', '_', '~', '[', '<', '$', '{']) {
        return Some(split_breakable_words(content).collect());
    }

    let NestedStructure { atomic, markers, .. } = nested_structure(
        content,
        defined_references,
        AttrLists::wrapping(attr_lists),
        dollar_math,
    );

    let mut units = Vec::new();
    let mut unit_start = None;
    let mut next_atomic = 0;
    let mut next_marker = 0;
    let mut has_stray_marker = false;
    for (offset, ch) in content.char_indices() {
        while atomic.get(next_atomic).is_some_and(|&(_, end)| end <= offset) {
            next_atomic += 1;
        }
        if atomic.get(next_atomic).is_some_and(|&(start, _)| offset >= start) {
            // Inside an atomic construct: never a break point, and its markers
            // are accounted for.
            if unit_start.is_none() {
                unit_start = Some(offset);
            }
            continue;
        }
        while markers.get(next_marker).is_some_and(|&(_, end)| end <= offset) {
            next_marker += 1;
        }
        if matches!(ch, '`' | '*' | '_' | '~') && markers.get(next_marker).is_none_or(|&(start, _)| offset < start) {
            // A stray backtick or an escaped marker means the content is not
            // fully modelled. Any other stray `*`, `_` or `~` is literal text
            // (`publish_event`, `~1M`); it is only a hazard when it ends up
            // alone on a line, checked below.
            if ch == '`' || content[..offset].ends_with('\\') {
                return None;
            }
            has_stray_marker = true;
        }
        if is_breakable_whitespace(ch) {
            if let Some(start) = unit_start.take() {
                units.push(&content[start..offset]);
            }
        } else if unit_start.is_none() {
            unit_start = Some(offset);
        }
    }
    if let Some(start) = unit_start {
        units.push(&content[start..]);
    }
    // A unit of nothing but marker characters would start its own line as a
    // list item (`*`) or a thematic break (`***`, `___`), rewriting the text.
    if has_stray_marker && units.iter().any(|u| u.chars().all(|c| matches!(c, '*' | '_' | '~'))) {
        return None;
    }
    Some(units)
}

/// Split a link or image's text into wrappable units, or `None` when the
/// construct has to stay whole. Only consulted when
/// [`ReflowOptions::break_link_text`] is enabled.
///
/// `inner` is the bracketed text and `suffix` everything from the closing `]`
/// on (`](url)`, `][ref]`, `][]`, or a bare `]`). The suffix is never split:
/// its whitespace is structural (a destination or title), and the checker's
/// inline-URL exemption only ever applies to an intact link. That bounds what
/// breaking can achieve, and two checks keep reflow from splitting a link
/// into lines the checker would then report but reflow could never fix:
///
/// - When the suffix alone exceeds the budget but the bracketed text fits,
///   every split still leaves a line at least as wide as the suffix. Breaking
///   would trade one forgiven line (a standalone link is exempt, and an intact
///   inline link earns the URL exemption) for fragments that earn nothing, so
///   the link stays whole.
/// - The last line of a split link is the final unit plus the suffix. That
///   closing line must either fit or overflow only within its final
///   whitespace-delimited token, the one overflow the checker forgives.
pub(crate) fn link_text_break_units<'a>(
    inner: &'a str,
    suffix: &str,
    budget: usize,
    mode: ReflowLengthMode,
    defined_references: Option<&HashSet<String>>,
    attr_lists: bool,
    dollar_math: DollarMath,
) -> Option<Vec<&'a str>> {
    if display_len(suffix, mode) > budget && display_len(inner, mode) + 2 <= budget {
        return None;
    }
    let units = breakable_units(inner, defined_references, attr_lists, dollar_math)?;
    if units.len() < 2 {
        return None;
    }
    let tail = format!("{}{suffix}", units[units.len() - 1]);
    if display_len(&tail, mode) > budget && !last_token_overflow_only(&tail, budget, mode) {
        return None;
    }
    Some(units)
}

/// Whether `line` overflows `budget` only within its final
/// whitespace-delimited token. Mirrors the checker's trailing-token
/// forgiveness (markdownlint's `line.replace(/\S*$/u, "#")`): the width up to
/// and including the last whitespace, plus one for the replaced token, is what
/// the checker measures.
fn last_token_overflow_only(line: &str, budget: usize, mode: ReflowLengthMode) -> bool {
    match line.rfind(char::is_whitespace) {
        None => true,
        Some(pos) => {
            let ws_len = line[pos..].chars().next().map_or(1, char::len_utf8);
            display_len(&line[..pos + ws_len], mode) < budget
        }
    }
}

/// Options for reflowing text
#[derive(Clone)]
pub struct ReflowOptions {
    /// Target line length
    pub line_length: usize,
    /// Whether to break on sentence boundaries when possible
    pub break_on_sentences: bool,
    /// Whether to preserve existing line breaks in paragraphs
    pub preserve_breaks: bool,
    /// Whether to enforce one sentence per line
    pub sentence_per_line: bool,
    /// Whether to pack whole sentences within a soft line-length budget
    pub sentence_pack: bool,
    /// First-line budget for sentence packing and simple prose with a wider marker.
    pub first_line_length: Option<usize>,
    /// Whether to use semantic line breaks (cascading split strategy)
    pub semantic_line_breaks: bool,
    /// Custom abbreviations for sentence detection
    /// Periods are optional - both "Dr" and "Dr." work the same
    /// Custom abbreviations are always added to the built-in defaults
    pub abbreviations: Option<Vec<String>>,
    /// Additional whole-word split points for semantic reflow, matched without
    /// case sensitivity and added to the built-in English break words.
    pub break_words: Vec<String>,
    /// How to measure string length for line-length comparisons
    pub length_mode: ReflowLengthMode,
    /// Whether to treat {#id .class key="value"} as atomic (unsplittable) elements.
    /// Enabled for MkDocs, Kramdown and Hugo.
    pub attr_lists: bool,
    /// Rule for deciding when `$...$` is inline math (see `DollarMath`).
    pub dollar_math: DollarMath,
    /// Whether to treat MyST inline roles (`` {role}`content` ``) as atomic
    /// (unsplittable) elements. Enabled for the MyST flavor so the colon inside
    /// `{domain:role}` is never used as a clause-break point.
    pub myst_roles: bool,
    /// Whether to require uppercase after periods for sentence detection.
    /// When true (default), only "word. Capital" is a sentence boundary.
    /// When false, "word. lowercase" is also treated as a sentence boundary.
    /// Does not affect ! and ? which are always treated as sentence boundaries.
    pub require_sentence_capital: bool,
    /// Whether terminal link-label punctuation can end the surrounding sentence.
    pub link_text_punctuation: LinkTextPunctuation,
    /// Cap list continuation indent to this value when set.
    /// Used by mkdocs flavor where continuation is always 4 spaces
    /// regardless of checkbox markers.
    pub max_list_continuation_indent: Option<usize>,
    /// Defined reference labels for the surrounding document, used to decide
    /// whether a bare shortcut reference (`[text]`) is a real link (kept atomic
    /// during reflow) or literal bracketed prose (wrapped like normal text).
    ///
    /// `None` means no reference information is available: every shortcut is
    /// treated as atomic. This is the safe default - it never splits a real
    /// link, at the cost of also not wrapping literal bracketed prose.
    ///
    /// `Some(set)` enables definition-aware behavior: a shortcut is atomic only
    /// when its normalized label (see [`normalize_reference_label`]) is in the
    /// set. Full and collapsed reference links and reference images are always
    /// atomic regardless, because their `][ref]` / `[]` syntax is an explicit
    /// link signal that does not depend on a definition being in scope.
    pub defined_references: Option<HashSet<String>>,
    /// Whether to hold emphasis/strong/strikethrough and code spans atomic during reflow.
    /// When true (default), these spans are treated as atomic units.
    /// When false, they can be wrapped word-by-word like normal text.
    pub atomic_spans: bool,
    /// Whether code spans may wrap when atomic spans are disabled. Callers
    /// adding continuation prefixes must disable this: some renderers retain
    /// that indentation as literal whitespace inside a code span.
    pub wrap_code_spans: bool,
    /// Whether the text of a link or image may wrap at its whitespace.
    /// When false (default), every link and image is one atomic token. When
    /// true, `[text](url)` and its reference, shortcut and image forms follow
    /// the same rules `atomic_spans` applies to emphasis spans: the text wraps
    /// when the construct alone can never fit a line (or always, when
    /// `atomic_spans` is off). The `](...)` tail is never split, and a link
    /// whose tail rules out a useful break stays whole; see
    /// `link_text_break_units`.
    pub break_link_text: bool,
    /// Whether to keep two spaces after the end of a sentence, the spacing
    /// that marks a sentence end apart from an abbreviation. When true, two
    /// or more spaces after sentence-ending punctuation, as MD064's
    /// `allow-sentence-double-space` recognizes it, stay two spaces when the
    /// words share a line, and a line break that ends a sentence becomes two
    /// spaces when reflow joins the lines. When false (default), every gap
    /// becomes one space.
    pub sentence_double_space: bool,
    /// Which of the checker's line-length exemptions reflow mirrors when it
    /// measures a line. Empty measures the markdown as written.
    pub length_exemptions: LengthExemptions,
    /// How a soft line break between CJK characters is joined.
    pub cjk_soft_break: CjkSoftBreak,
}

/// The line-length exemptions MD013's check applies, as far as reflow can mirror
/// them.
///
/// The checker tests each one against the budget separately, so a line is
/// forgiven when either reduced length fits, never when the two savings together
/// would fit. Reflow therefore has to keep them apart too.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LengthExemptions {
    /// An inline `[text](url)` costs `[text]` and an inline `![alt](url)` costs
    /// `![alt]`. Reference, collapsed and shortcut forms are never exempt.
    pub link_urls: bool,
    /// An inline code span costs nothing, because it cannot be wrapped.
    pub code_spans: bool,
}

impl LengthExemptions {
    /// Whether any exemption is active. When none is, every width below reduces
    /// to the plain source width and the whole mechanism is inert.
    fn any(&self) -> bool {
        self.link_urls || self.code_spans
    }
}

impl Default for ReflowOptions {
    fn default() -> Self {
        Self {
            line_length: 80,
            break_on_sentences: true,
            preserve_breaks: false,
            sentence_per_line: false,
            sentence_pack: false,
            first_line_length: None,
            semantic_line_breaks: false,
            abbreviations: None,
            break_words: Vec::new(),
            length_mode: ReflowLengthMode::default(),
            attr_lists: false,
            dollar_math: DollarMath::default(),
            myst_roles: false,
            require_sentence_capital: true,
            link_text_punctuation: LinkTextPunctuation::default(),
            max_list_continuation_indent: None,
            defined_references: None,
            atomic_spans: true,
            wrap_code_spans: true,
            break_link_text: false,
            sentence_double_space: false,
            length_exemptions: LengthExemptions::default(),
            cjk_soft_break: CjkSoftBreak::default(),
        }
    }
}

/// A line's width under each exemption the checker applies independently.
///
/// The checker forgives a line when the link-exempt length fits *or* the
/// code-exempt length fits, so the width that decides whether reflow may stop is
/// the smaller of the two, never one total with both savings taken out. Adding
/// widths is component-wise, which is what makes it usable as a running total.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct LineWidth {
    /// Width with inline link and image destinations discounted.
    link_exempt: usize,
    /// Width with inline code spans discounted.
    code_exempt: usize,
}

impl LineWidth {
    /// A span of text that no exemption touches, so both components are its
    /// full width.
    fn plain(width: usize) -> Self {
        Self {
            link_exempt: width,
            code_exempt: width,
        }
    }

    /// The width the checker measures this line at: whichever exemption helps
    /// more.
    fn effective(self) -> usize {
        self.link_exempt.min(self.code_exempt)
    }

    fn fits(self, line_length: usize) -> bool {
        self.effective() <= line_length
    }

    /// Whether nothing has been accumulated. Only an empty string measures zero
    /// under both exemptions: the cheapest an exempt link can be is `[]`, and a
    /// code span still costs its full width against the link exemption.
    fn is_empty(self) -> bool {
        self.link_exempt == 0 && self.code_exempt == 0
    }
}

impl std::ops::Add for LineWidth {
    type Output = Self;

    fn add(self, other: Self) -> Self {
        Self {
            link_exempt: self.link_exempt + other.link_exempt,
            code_exempt: self.code_exempt + other.code_exempt,
        }
    }
}

impl std::ops::AddAssign for LineWidth {
    fn add_assign(&mut self, other: Self) {
        *self = *self + other;
    }
}

/// Fold a reference label's case and collapse its Markdown whitespace.
/// A nonbreaking space belongs to the label and remains distinct from a space.
pub fn normalize_reference_label(label: &str) -> String {
    unicase::UniCase::new(label.split_ascii_whitespace().collect::<Vec<_>>().join(" ")).to_folded_case()
}

/// If `chars` starts at `start` with a footnote reference (`[^label]`,
/// matching the same `[a-zA-Z0-9_-]+` label grammar as `FOOTNOTE_REF` in
/// `mkdocs_footnotes.rs`), return the position just past it. Returns `None`
/// if `start` is not the beginning of a footnote reference, so a bare `[1]` or
/// `[text]` never matches.
fn footnote_ref_end(chars: &[char], start: usize) -> Option<usize> {
    if chars.get(start) != Some(&'[') || chars.get(start + 1) != Some(&'^') {
        return None;
    }
    let label_start = start + 2;
    let mut label_end = label_start;
    while matches!(chars.get(label_end), Some(c) if c.is_ascii_alphanumeric() || *c == '_' || *c == '-') {
        label_end += 1;
    }
    (label_end > label_start && chars.get(label_end) == Some(&']')).then_some(label_end + 1)
}

/// If `chars` starts at `start` with one or more consecutive footnote
/// references, return the position just past the last one; `None` when no
/// footnote reference starts there.
fn footnote_refs_end(chars: &[char], start: usize) -> Option<usize> {
    let mut end = footnote_ref_end(chars, start)?;
    while let Some(after_ref) = footnote_ref_end(chars, end) {
        end = after_ref;
    }
    Some(end)
}

/// Byte offset of each char in the text `chars` was collected from, with the
/// text's byte length as a final entry.
fn char_byte_offsets(chars: &[char]) -> Vec<usize> {
    let mut offsets = Vec::with_capacity(chars.len() + 1);
    let mut offset = 0;
    for c in chars {
        offsets.push(offset);
        offset += c.len_utf8();
    }
    offsets.push(offset);
    offsets
}

/// A text being split into sentences, with the views the boundary check reads
/// alongside it: its chars, each char's byte offset (plus the text's length as
/// a final entry), and the `links` list of its [`NestedStructure`], the
/// link-like constructs a sentence may open with, nested ones included.
struct SentenceText<'a> {
    text: &'a str,
    chars: &'a [char],
    char_offsets: &'a [usize],
    links: &'a [(usize, usize)],
    code_spans: &'a [(usize, usize)],
    markers: &'a [(usize, usize)],
    marker_closers: &'a [(usize, usize)],
    /// The paragraph `text` is a part of, with the byte offset at which it
    /// begins there. A cut is judged against the whole paragraph when the caller
    /// knows it, since a delimiter run pairs with one that can sit outside the
    /// part being split.
    paragraph: Option<ParagraphStructure<'a>>,
    /// How the lines a cut makes are joined again, which decides whether a
    /// line break between two CJK sentences renders as a space.
    cjk_soft_break: CjkSoftBreak,
}

impl SentenceText<'_> {
    /// Whether `chars[pos]` belongs to the delimiter run of a span the parse
    /// matched. The run may be the one closing that span or the one opening it;
    /// either way the characters are markup rather than the literal asterisks,
    /// underscores or tildes an unmatched run renders as.
    fn in_span_delimiter(&self, pos: usize) -> bool {
        let Some(&offset) = self.char_offsets.get(pos) else {
            return false;
        };
        match self.markers.binary_search_by_key(&offset, |&(start, _)| start) {
            Ok(_) => true,
            Err(0) => false,
            Err(i) => offset < self.markers[i - 1].1,
        }
    }

    /// Char index just past the closing delimiter runs that cover `chars[pos]`,
    /// or `None` when the parse reads no closing run there.
    ///
    /// Stacked closers are one range, so `_*已经完成。*_` reports the end of
    /// `*_` from the first of its two characters.
    fn span_closer_end(&self, pos: usize) -> Option<usize> {
        let &offset = self.char_offsets.get(pos)?;
        let covering = match self.marker_closers.binary_search_by_key(&offset, |&(start, _)| start) {
            Ok(i) => i,
            Err(0) => return None,
            Err(i) if offset < self.marker_closers[i - 1].1 => i - 1,
            Err(_) => return None,
        };
        let end = self.marker_closers[covering].1;
        Some(self.char_offsets.binary_search(&end).unwrap_or_else(|i| i))
    }

    /// Whether a code span the parse recognised opens at `chars[pos]`.
    ///
    /// An unmatched backtick opens nothing, and the sentence it sits in carries
    /// on through it, so the character alone cannot stand for a code span.
    fn opens_code_span(&self, pos: usize) -> bool {
        self.char_offsets
            .get(pos)
            .is_some_and(|&start| self.code_spans.binary_search_by_key(&start, |&(s, _)| s).is_ok())
    }

    /// Char index just past the link, image, wikilink or footnote reference
    /// that starts at `chars[pos]`, or `None` when no such construct starts
    /// there. The construct is one the parse behind `links` recognised, so a
    /// bracket the parse reads as text (`[Smith 2020]` with no such reference
    /// defined, `[text](unterminated`) opens nothing here either, and one
    /// nested in another (`[![alt](img)](url)`) is found at its own start. An
    /// Obsidian embed `![[note]]` is known to the parse from its `[[`, so the
    /// range starts one char after its `!`.
    fn link_end_at(&self, pos: usize) -> Option<usize> {
        let range_start = match self.chars.get(pos) {
            Some('[') => pos,
            Some('!') if self.chars.get(pos + 1) == Some(&'[') => match self.link_range_end_at(pos) {
                Some(end) => return Some(end),
                None => pos + 1,
            },
            _ => return None,
        };
        self.link_range_end_at(range_start)
    }

    /// Char index just past the link-like construct that starts at `chars[pos]`.
    fn link_range_end_at(&self, pos: usize) -> Option<usize> {
        let start = self.char_offsets[pos];
        let idx = self.links.binary_search_by_key(&start, |&(s, _)| s).ok()?;
        let end = self.links[idx].1;
        Some(self.char_offsets.binary_search(&end).unwrap_or_else(|i| i))
    }

    /// The byte offset of `chars[pos]`, or the text's length past the last char.
    fn byte_at(&self, pos: usize) -> usize {
        self.char_offsets.get(pos).copied().unwrap_or(self.text.len())
    }

    /// Whether a line break written in place of `chars[cut..resume]` can be
    /// taken back.
    ///
    /// A line that reads as a block construct is folded into the line above with
    /// a space between the two. Where the break replaced whitespace that gives
    /// the source back; where it was written into text that ran on without any,
    /// as one CJK sentence does into the next, the space is text the author
    /// never wrote, so the cut is refused.
    fn cut_keeps_text(&self, cut: usize, resume: usize) -> bool {
        if cut < resume {
            return true;
        }
        let resume_byte = self.byte_at(resume);
        let rest = match self.paragraph {
            Some(paragraph) => &paragraph.text[paragraph.base + resume_byte..],
            None => &self.text[resume_byte..],
        };
        !starts_block_construct(rest)
    }
}

/// The inline structure of a whole paragraph, as one parse of that paragraph
/// read it, and the byte offset at which the text being split begins in it.
///
/// What a run of characters is inside a paragraph is a property of the
/// paragraph, not of any part of it. A delimiter run closes a span whose opener
/// can sit arbitrarily far in front of it, and a parse of a part alone reads
/// such a closer as an opener. Three backticks at the head of a part are a
/// fenced code block to a parse of that part alone, and the link after them is
/// gone from that parse, where the paragraph reads them as three characters of
/// text in front of a link. So a caller splitting a paragraph piece by piece
/// carries this instead of parsing the piece, and the structure stays the one
/// the paragraph has.
#[derive(Clone, Copy)]
struct ParagraphStructure<'a> {
    text: &'a str,
    structure: &'a NestedStructure,
    base: usize,
}

impl ParagraphStructure<'_> {
    /// The paragraph's structure moved onto the window `[base, base + len)`.
    ///
    /// A range straddling an edge keeps the part that is inside, which is the
    /// part whose characters the split reads. The links and code spans are
    /// found by where they start, so one starting outside the window is left
    /// out: no character inside the window is where it starts.
    ///
    /// A paragraph is windowed once per part it is split into, so each list is
    /// bisected rather than walked: the lists are sorted by start, and the
    /// merged ones do not overlap, which puts their ends in order too. The
    /// ranges touching the window are then one stretch of each list.
    fn window(&self, len: usize) -> NestedStructure {
        let base = self.base;
        let window_end = base + len;
        let inside = |ranges: &[(usize, usize)]| -> Vec<(usize, usize)> {
            let first = ranges.partition_point(|&(_, end)| end <= base);
            let past = first + ranges[first..].partition_point(|&(start, _)| start < window_end);
            ranges[first..past]
                .iter()
                .map(|&(start, end)| (start.saturating_sub(base), (end - base).min(len)))
                .collect()
        };
        let starting_inside = |ranges: &[(usize, usize)]| -> Vec<(usize, usize)> {
            let first = ranges.partition_point(|&(start, _)| start < base);
            let past = first + ranges[first..].partition_point(|&(start, _)| start < window_end);
            ranges[first..past]
                .iter()
                .map(|&(start, end)| (start - base, (end - base).min(len)))
                .collect()
        };
        let first_terminal = self.structure.terminal_links.partition_point(|link| link.start < base);
        let past_terminal = first_terminal
            + self.structure.terminal_links[first_terminal..].partition_point(|link| link.start < window_end);
        NestedStructure {
            parentheticals: inside(&self.structure.parentheticals),
            attr_lists: inside(&self.structure.attr_lists),
            // A partial link must never acquire a synthetic terminal boundary.
            terminal_links: self.structure.terminal_links[first_terminal..past_terminal]
                .iter()
                .filter(|link| link.end <= window_end)
                .map(|link| TerminalLink {
                    start: link.start - base,
                    end: link.end - base,
                    ..*link
                })
                .collect(),
            atomic: inside(&self.structure.atomic),
            markers: inside(&self.structure.markers),
            marker_closers: inside(&self.structure.marker_closers),
            links: starting_inside(&self.structure.links),
            code_spans: starting_inside(&self.structure.code_spans),
        }
    }
}

/// Char index just past the stretch of emphasis and strikethrough markers
/// starting at `from`, which is `from` itself when no marker sits there.
///
/// The stretch mixes the three marker characters, because the closers of nested
/// spans are written together: `_**` closes `**_bold ital._**` in one stretch of
/// three characters that CommonMark reads as two delimiter runs.
fn marker_run_extent(chars: &[char], from: usize) -> usize {
    let mut end = from;
    while end < chars.len() && matches!(chars[end], '*' | '_' | '~') {
        end += 1;
    }
    end
}

/// Char index just past the CommonMark delimiter run starting at `from`, which
/// is `from` itself when no marker sits there.
///
/// A delimiter run is one delimiter character repeated, so `**_` is two runs and
/// this reports the end of the first.
fn delimiter_run_extent(chars: &[char], from: usize) -> usize {
    let Some(&first) = chars.get(from) else {
        return from;
    };
    if !matches!(first, '*' | '_' | '~') {
        return from;
    }
    let mut end = from;
    while chars.get(end) == Some(&first) {
        end += 1;
    }
    end
}

/// Char index just past everything glued to the CJK sentence ender at
/// `chars[pos]` that belongs to the sentence ending there, or `None` when a
/// marker run sits there that the reflow must not move.
///
/// This is the one reading of where such a sentence ends: the boundary check
/// validates the cut it returns and the range consumer takes that same cut, so
/// the cut a pairing check approved is the cut the line breaks at. Four kinds
/// of thing follow such an ender, and this walks them in whatever order they
/// appear:
///
/// - A footnote reference. `完成。[^1]` is annotated by its footnote, which
///   stays with the sentence it annotates, and whatever closes the sentence
///   after it is read the same way as when it stands right after the ender.
///   The same bracket can open a link, `[^1](url)`, whose text happens to read
///   like a label; the parse behind `links` knows the link, and a link opens
///   the next sentence whole, so the sentence ends in front of it.
/// - A bracket or a quote closing what encloses the sentence. `（已经完成。）`
///   ends after its bracket rather than in front of it.
/// - A delimiter run the parse reads as closing a span. The run is markup that
///   belongs to the text in front of it, so it travels with the sentence, and a
///   stretch of stacked closers travels whole.
/// - A delimiter run the parse reads as opening a span. It belongs to the
///   sentence that follows, so the sentence ends in front of it. This is what
///   separates the `**已经完成。**` closing a span from the `_继续_` opening the
///   next.
///
/// A run the parse matched to nothing renders as literal marker characters. It
/// comes along when whitespace or the end of the text follows it, since nothing
/// then reads it as markup. Otherwise there is no boundary here at all: the run
/// is markup the parse cannot place, and moving it to either side of a line
/// break can change what the text renders as, so the paragraph stays as written.
///
/// One delimiter run can hold both a closer and an opener: `***` is three
/// asterisks the parse divides between the span ending there and the one
/// starting. Whether a run matches at all depends on its whole length, so a
/// break inside it changes the lengths CommonMark reads and can leave both
/// halves matching nothing. There is no boundary inside a run either.
fn cjk_sentence_end(st: &SentenceText<'_>, pos: usize) -> Option<usize> {
    let mut end = pos + 1;
    loop {
        if let Some(after_ref) = footnote_ref_end(st.chars, end)
            && st.link_range_end_at(end).is_none_or(|link_end| link_end == after_ref)
        {
            end = after_ref;
            continue;
        }
        let Some(&next) = st.chars.get(end) else {
            return Some(end);
        };
        if is_closing_bracket(next) || is_closing_quote(next) {
            end += 1;
            continue;
        }
        if !matches!(next, '*' | '_' | '~') {
            return Some(end);
        }
        if let Some(closer_end) = st.span_closer_end(end) {
            if st
                .chars
                .get(closer_end)
                .is_some_and(|after| Some(after) == st.chars.get(closer_end - 1))
            {
                return None;
            }
            end = closer_end;
            continue;
        }
        if st.in_span_delimiter(end) {
            return Some(end);
        }
        let run_end = delimiter_run_extent(st.chars, end);
        match st.chars.get(run_end) {
            None => return Some(run_end),
            Some(&after) if is_breakable_whitespace(after) => return Some(run_end),
            Some(_) => return None,
        }
    }
}

/// The char index the line break is written at to end the sentence ending at
/// `chars[pos]`, or `None` when no sentence ends there.
///
/// The break replaces the whitespace from the cut to the next sentence, and is
/// written in where a CJK sentence runs into the next one without any. The cut
/// returned is the one every check here approved, and the caller cutting the
/// text takes it as it is: a second reading of the closers glued to the ender
/// could land the break where no check looked.
///
/// Based on the approach from github.com/JoshuaKGoldberg/sentences-per-line.
/// Supports both ASCII punctuation (. ! ?) and CJK punctuation (。 ！ ？).
fn sentence_boundary(
    st: &SentenceText<'_>,
    pos: usize,
    abbreviations: &Abbreviations,
    require_sentence_capital: bool,
) -> Option<usize> {
    let SentenceText { text, chars, .. } = *st;
    if pos + 1 >= chars.len() {
        return None;
    }
    let byte_offset_after_punct = st.char_offsets[pos + 1];

    let c = chars[pos];
    let next_char = chars[pos + 1];

    // Check for CJK sentence-ending punctuation (。, ！, ？)
    // CJK punctuation doesn't require space or uppercase after it
    if is_cjk_sentence_ending(c) {
        // Skip everything glued to the ender: footnote references, the
        // brackets and quotes closing what encloses the sentence, and the
        // delimiter runs closing the spans it ends inside. A run the parse
        // cannot place stops the boundary here.
        let cut = cjk_sentence_end(st, pos)?;

        // Skip whitespace
        let mut after_punct_pos = cut;
        while after_punct_pos < chars.len() && is_breakable_whitespace(chars[after_punct_pos]) {
            after_punct_pos += 1;
        }
        let resume = after_punct_pos;

        // Check if we have more content (any non-whitespace). What is left of a
        // sentence once its own closers are taken off it is not a sentence.
        if after_punct_pos >= chars.len() {
            return None;
        }

        // A line break between two CJK characters renders as a space unless
        // `cjk-soft-break = "join"` drops it, so a cut there is allowed only
        // where the break renders as what it replaces: no space after the ender
        // where the break is dropped, a space where it is kept. Significant
        // whitespace glued to the ender (an ideographic space) is the
        // sentences' own separator and replaces nothing, so it holds no cut.
        let break_dropped = st.cjk_soft_break == CjkSoftBreak::Join
            && joins_cjk_soft_break(chars[cut - 1])
            && joins_cjk_soft_break(chars[resume]);
        if (resume > cut) == break_dropped {
            return None;
        }

        // Punctuation that ends or continues a clause belongs to the text in
        // front of it, so `(。, ！)` and `！！` hold no boundary. With no
        // whitespace to replace, a break there would also render as a space.
        if continues_clause(chars[resume]) {
            return None;
        }

        // Same rule as after ASCII punctuation below: no sentence opens with
        // an ordered-list marker.
        if opens_ordered_list_marker(&chars[after_punct_pos..]) {
            return None;
        }

        // Skip leading emphasis/strikethrough markers
        while after_punct_pos < chars.len()
            && (chars[after_punct_pos] == '*' || chars[after_punct_pos] == '_' || chars[after_punct_pos] == '~')
        {
            after_punct_pos += 1;
        }

        if after_punct_pos >= chars.len() {
            return None;
        }

        // For CJK, we accept any character as the start of the next sentence
        // (no uppercase requirement, since CJK doesn't have case)
        return st.cut_keeps_text(cut, resume).then_some(cut);
    }

    // Check for ASCII sentence-ending punctuation
    if c != '.' && c != '!' && c != '?' {
        return None;
    }

    // A terminator immediately followed by a closing quote sits inside the
    // quotation, not after it.
    let inside_quotation = is_closing_quote(next_char);

    // Must be followed by space, closing quote, or a run of emphasis/strikethrough
    // markers followed by space
    let (space_pos, after_space_pos) = if matches!(next_char, ' ' | '\n') {
        // Normal case: punctuation followed by space
        (pos + 1, pos + 2)
    } else if is_closing_quote(next_char) && pos + 2 < chars.len() {
        // Sentence ends with a quote, optionally closing spans around it:
        // 'sentence." ', 'sentence."* ', 'sentence."** '
        let end = marker_run_end(chars, pos + 2)?;
        (end, end + 1)
    } else if matches!(next_char, '*' | '_' | '~') {
        // Sentence ends inside one or more spans, whose closers form a run of
        // any length and any mix: "sentence.* ", "sentence.** ", "sentence.~ ",
        // "sentence.*** ", "sentence._** ".
        let end = marker_run_end(chars, pos + 1)?;
        (end, end + 1)
    } else if next_char == '[' {
        // Sentence ends with one or more footnote references glued directly to
        // the punctuation, e.g. "sentence.[^1]" or "sentence.[^1][^2]". A bare
        // `[1]` or `[text]` doesn't match `footnote_refs_end` and falls through
        // to `return None` below, since that's link/citation-like text, not
        // footnote syntax.
        match footnote_refs_end(chars, pos + 1) {
            Some(end_pos) if matches!(chars.get(end_pos), Some(' ' | '\n')) => (end_pos, end_pos + 1),
            _ => return None,
        }
    } else {
        return None;
    };

    // Skip all whitespace after the space to find the start of the next sentence
    let mut next_char_pos = after_space_pos;
    while next_char_pos < chars.len() && is_breakable_whitespace(chars[next_char_pos]) {
        next_char_pos += 1;
    }

    // Check if we reached the end of the string
    if next_char_pos >= chars.len() {
        return None;
    }

    // A sentence is not allowed to open with an ordered-list marker. Every
    // line this splitter produces ends a sentence, and text shaped `2. Do that`
    // right after such a line is a list item: to CommonMark when the number is
    // 1, and to MD032 (which reports a list item missing its blank line, in
    // any document that has a list) for any number. So `Do this. 2. Do that.`
    // keeps its enumerator on the line of the sentence before it, and the
    // enumerated text opens the next line. The CJK path above applies the
    // same rule.
    if opens_ordered_list_marker(&chars[next_char_pos..]) {
        return None;
    }

    // Skip leading emphasis/strikethrough markers, opening quotes and the
    // opener of a link, image or wikilink to find the actual first letter: a
    // sentence that starts with `[Link text](url)` starts with its text. A
    // bracket the parse reads as text is not skipped, so a citation like
    // `[Smith 2020]` or a footnote label opens no sentence.
    let mut first_letter_pos = next_char_pos;
    while first_letter_pos < chars.len() {
        let ch = chars[first_letter_pos];
        if let Some(end) = st.link_end_at(first_letter_pos) {
            first_letter_pos += link_opener_len(chars, first_letter_pos, end);
        } else if matches!(ch, '*' | '_' | '~') || is_opening_quote(ch) {
            first_letter_pos += 1;
        } else {
            break;
        }
    }

    // Check if we reached the end after skipping emphasis
    if first_letter_pos >= chars.len() {
        return None;
    }

    let first_char = chars[first_letter_pos];

    // A bare ! or ? ends a sentence unambiguously, unlike a period, which also
    // ends abbreviations and initials. Inside a quotation it is ambiguous
    // again: the question can belong to the quoted phrase rather than to the
    // sentence carrying it, as in `A "Is this a test?" guide`. A lowercase
    // word after the closing quote means that sentence continues.
    if c == '!' || c == '?' {
        if inside_quotation && require_sentence_capital && !opens_sentence_in_strict_mode(first_char) {
            return None;
        }
        return Some(space_pos);
    }

    // Period-specific checks: periods are ambiguous (abbreviations, initials)
    // so we apply additional guards before accepting a sentence boundary. A
    // decimal such as `3.14` never reaches this point: the period must be
    // followed by a space to get here.

    if pos > 0 {
        // An enumerator opening an emphasis span is a step label, not a
        // sentence: `**1. Verify the user name.**`. Use the parsed opener so
        // literal asterisks and numbers ending ordinary prose still split.
        if matches!(next_char, ' ' | '\n') && chars[pos - 1].is_ascii_digit() {
            let mut digit_start = pos - 1;
            while digit_start > 0 && chars[digit_start - 1].is_ascii_digit() {
                digit_start -= 1;
            }
            let start = st.byte_at(digit_start);
            if st.markers.iter().any(|&(open, end)| {
                end == start
                    && !st
                        .marker_closers
                        .iter()
                        .any(|&(close, end)| close <= open && open < end)
            }) {
                return None;
            }
        }

        // Check for common abbreviations
        if text_ends_with_abbreviation(&text[..byte_offset_after_punct], abbreviations)
            || text_ends_with_numbered_abbreviation(
                &text[..byte_offset_after_punct],
                &text[st.byte_at(first_letter_pos)..],
            )
        {
            return None;
        }

        // A lone capital can be a name initial or a technical label ("plan B.").
        // Keep initials in name context, at sentence start, or in a chain like
        // "J. K. Rowling". Only lowercase context followed by a strict-mode
        // sentence opener relaxes this guard, even with a source break or relaxed mode.
        if single_letter_initial(chars, pos, next_char_pos, first_char) {
            return None;
        }
    }

    // Both relaxations below end a sentence where the word after it does not
    // vouch for one, so both read the form of the period instead. Every other
    // discrimination `require_sentence_capital` was making here is already caught
    // by a guard above — abbreviations, initials, and a decimal, which needs a
    // digit after the period as well as in front of it.
    //
    // One mark of an elision is never a terminator. A period closing a digit run
    // is an enumerator or a version where it stands bare, as in `Steps: 1. ` and
    // `0.2.43. `; between a span's closing markers and the space it belongs to a
    // label instead, as in `**A2.**`, and a label ends what it labels.
    let elision = pos > 0 && chars[pos - 1] == '.';
    let digit_run = pos > 0 && chars[pos - 1].is_numeric();
    let bare = space_pos == pos + 1;

    // A source line break is evidence of a sentence boundary even when the
    // next sentence starts with lowercase text or a numeric reference link.
    // Keep the guards for abbreviations, initials, enumerators and quoted
    // phrases: a hard-wrapped continuation after those is still a continuation.
    let numeric_label = digit_run && bare && {
        let mut start = pos;
        while start > 0 && chars[start - 1].is_ascii_digit() {
            start -= 1;
        }
        start == 0 || chars[start - 1] == '.' || chars[..start].iter().rev().find(|c| !c.is_whitespace()) == Some(&':')
    };
    // These abbreviations can end a sentence, so they are deliberately absent
    // from the unconditional abbreviation set. A source break after one still
    // needs the normal capitalization evidence.
    static SENTENCE_FINAL_ABBREVIATIONS: LazyLock<Abbreviations> =
        LazyLock::new(|| Abbreviations::from_words(["etc", "inc", "ph.d", "u.s"]));
    let ends_with_optional_abbreviation =
        text_ends_with_abbreviation(&text[..byte_offset_after_punct], &SENTENCE_FINAL_ABBREVIATIONS);
    if chars[space_pos..next_char_pos].contains(&'\n')
        && !inside_quotation
        && !elision
        && !numeric_label
        && !ends_with_optional_abbreviation
    {
        return Some(space_pos);
    }

    // A code span opens a sentence on its own terms. It starts on a backtick
    // rather than on a letter, and the case of what it holds belongs to the code,
    // so `require_sentence_capital` has nothing to read there. `!` and `?` already
    // accept any following character above; a period was the outlier. Vouching for
    // itself is also what lets it act on a label's period.
    if st.opens_code_span(first_letter_pos) && !elision && !(digit_run && bare) {
        return Some(space_pos);
    }

    // In strict mode the next sentence must open with something a lowercase
    // continuation cannot. In relaxed mode, accept any character.
    if require_sentence_capital && !opens_sentence_in_strict_mode(first_char) {
        return None;
    }

    Some(space_pos)
}

/// Whether a lone capital keeps the initial guard instead of ending a sentence.
/// `next_word` precedes inline opener/quote skipping; `first_char` follows it.
fn single_letter_initial(chars: &[char], period: usize, next_word: usize, first_char: char) -> bool {
    if period == 0 || !chars[period - 1].is_ascii_uppercase() || (period > 1 && !chars[period - 2].is_whitespace()) {
        return false;
    }

    let before = &chars[..period - 1];
    let end = before.iter().rposition(|c| !c.is_whitespace()).map_or(0, |i| i + 1);
    if end == 0 {
        return true;
    }
    let before = &before[..end];
    let start = before.iter().rposition(|c| c.is_whitespace()).map_or(0, |i| i + 1);
    let previous_word = &before[start..];
    let previous_ender = previous_word
        .iter()
        .rev()
        .copied()
        .find(|&c| !matches!(c, '*' | '_' | '~') && !is_closing_quote(c) && !is_closing_bracket(c));
    // Tags and entities can precede a capitalized visible name; their
    // own lowercase spelling is not evidence for a sentence ending.
    if previous_word
        .iter()
        .any(|&c| matches!(c, '.' | '!' | '?' | '<' | '>' | '&') || is_cjk_sentence_ending(c))
        || previous_ender.is_some_and(continues_clause)
        || !previous_word
            .iter()
            .find(|c| c.is_alphabetic())
            .is_some_and(|c| c.is_lowercase())
        || !opens_sentence_in_strict_mode(first_char)
    {
        return true;
    }

    // A following initial identifies the start of a chain even after a
    // lowercase word, as in "written by J. K. Rowling".
    chars.get(next_word).is_some_and(char::is_ascii_uppercase)
        && chars.get(next_word + 1) == Some(&'.')
        && chars.get(next_word + 2).is_none_or(|c| c.is_whitespace())
}

/// Index of the space that follows the run of emphasis and strikethrough
/// markers starting at `from`, or `None` when something else follows it.
///
/// The run is read by character rather than by shape, so closers of any length
/// (`*`, `**`, `***`, `****`) and any nesting (`_**` closing `**_bold ital._**`)
/// all end the sentence they close. An empty run is allowed, which is what lets
/// a closing quote be followed directly by the space.
fn marker_run_end(chars: &[char], from: usize) -> Option<usize> {
    let end = marker_run_extent(chars, from);
    matches!(chars.get(end), Some(' ' | '\n')).then_some(end)
}

/// Whether `first_char` can open a sentence under `require-sentence-capital`.
///
/// The option exists to keep `word. lowercase` continuations such as
/// `etc. and` or `approx. ten` from being read as two sentences, so what it
/// requires is a first character that is not a lowercase letter: an uppercase
/// letter, a digit (`2nd try.`, `1976 was hot.`, `6:00 is early.`), or a CJK
/// character, none of which has a lowercase form.
fn opens_sentence_in_strict_mode(first_char: char) -> bool {
    first_char.is_uppercase() || first_char.is_numeric() || is_cjk_char(first_char)
}

/// True for punctuation that ends or continues a clause, ASCII or CJK
/// (fullwidth and ideographic), which no sentence opens with.
fn continues_clause(c: char) -> bool {
    matches!(
        c,
        ',' | ';' | ':' | '.' | '!' | '?' | '、' | '，' | '；' | '：' | '．' | '｡' | '､'
    ) || is_cjk_sentence_ending(c)
}

/// Whether `chars` opens with an ordered-list marker: digits, `.` or `)`,
/// then a space or tab. Any number qualifies, and any number of digits:
/// CommonMark stops reading a marker at nine digits and only lets `1` open a
/// list mid-paragraph, but a line shaped this way reads as a list item to a
/// person and to MD032 alike, whatever the number.
fn opens_ordered_list_marker(chars: &[char]) -> bool {
    let digits = chars.iter().take_while(|c| c.is_ascii_digit()).count();
    digits > 0
        && matches!(chars.get(digits), Some('.' | ')'))
        && matches!(chars.get(digits + 1), Some(' ' | '\t' | '\n'))
}

/// Length in chars of the opener of the link, image, wikilink or footnote
/// reference occupying `chars[pos..end]`: the part before the text a reader
/// sees. `[` opens a link and `![` an image. A wikilink's `[[` opener runs
/// past its alias pipe, since `[[target|display]]` shows `display`; the pipe
/// is looked for inside the construct only, before its closing `]]`.
fn link_opener_len(chars: &[char], pos: usize, end: usize) -> usize {
    let open = if chars[pos] == '!' { pos + 1 } else { pos };
    let body = open + 1;
    if chars.get(body) != Some(&'[') {
        return body - pos;
    }
    let body = body + 1;
    let alias = chars[body..end.saturating_sub(2).max(body)]
        .iter()
        .position(|&c| c == '|')
        .map_or(body, |p| body + p + 1);
    alias - pos
}

/// Read terminal evidence from actual link/image labels, never destinations,
/// titles, autolinks, code or HTML. References need a real definition. This
/// parse is opt-in and skipped without `[`. Unlike `nested_structure`, it
/// keeps leading indentation as written; if that hides a link from this parse,
/// no terminal is inferred. The atomic-end check also fails closed on any
/// disagreement, including the deliberate footnote-enabled parse here.
fn parse_terminal_links(
    text: &str,
    references: Option<&HashSet<String>>,
    abbreviations: &Abbreviations,
) -> Vec<TerminalLink> {
    if !text.contains('[') {
        return Vec::new();
    }
    struct Label {
        start: usize,
        link_type: LinkType,
        visible: String,
        literal_terminal: bool,
    }
    let resolve = |link: BrokenLink<'_>| {
        references
            .filter(|defs| defs.contains(&normalize_reference_label(&link.reference)))
            .map(|_| (CowStr::Borrowed(""), CowStr::Borrowed("")))
    };
    let parser = Parser::new_with_broken_link_callback(
        text,
        Options::ENABLE_STRIKETHROUGH | Options::ENABLE_FOOTNOTES,
        Some(resolve),
    )
    .into_offset_iter();
    let mut labels: Vec<Label> = Vec::new();
    let mut result = Vec::new();
    for (event, range) in parser {
        match event {
            Event::Start(Tag::Link { link_type, .. } | Tag::Image { link_type, .. }) => {
                labels.push(Label {
                    start: range.start,
                    link_type,
                    visible: String::new(),
                    literal_terminal: false,
                });
            }
            Event::Text(value) => {
                if let Some(label) = labels.last_mut() {
                    label.visible.push_str(&value);
                    let visible = value.trim_end_matches(is_closing_quote);
                    if let Some(last) = visible.chars().next_back() {
                        // Entity-expanded punctuation is not literal source evidence.
                        let source = text[range].trim_end_matches(is_closing_quote);
                        label.literal_terminal =
                            (matches!(last, '.' | '!' | '?') || is_cjk_sentence_ending(last)) && source.ends_with(last);
                    }
                }
            }
            Event::End(TagEnd::Link | TagEnd::Image) => {
                let Some(label) = labels.pop() else { continue };
                let mut end = range.end;
                if matches!(label.link_type, LinkType::Collapsed | LinkType::CollapsedUnknown)
                    && text[end..].starts_with("[]")
                {
                    // pulldown can omit the final [] from a collapsed
                    // reference range. Keep it inside the construct; the
                    // atomic-end check rejects any remaining disagreement.
                    end += 2;
                }
                if let Some(parent) = labels.last_mut() {
                    parent.visible.push_str(&label.visible);
                    parent.literal_terminal =
                        label.literal_terminal && !matches!(label.link_type, LinkType::Autolink | LinkType::Email);
                } else if !matches!(label.link_type, LinkType::Autolink | LinkType::Email)
                    && label.literal_terminal
                    && let Some(punctuation) = label_terminator(&label.visible, abbreviations)
                {
                    result.push(TerminalLink {
                        start: label.start,
                        end,
                        punctuation,
                    });
                }
            }
            Event::Code(_)
            | Event::Html(_)
            | Event::InlineHtml(_)
            | Event::InlineMath(_)
            | Event::DisplayMath(_)
            | Event::FootnoteReference(_)
            | Event::SoftBreak
            | Event::HardBreak => {
                if let Some(label) = labels.last_mut() {
                    label.visible.push(' ');
                    label.literal_terminal = false;
                }
            }
            _ => {}
        }
    }
    result
}

/// Apply the existing period guards to the visible label alone, never the
/// prose before the link. Probe coordinates stay local: no offset is used to
/// cut source Markdown.
fn label_terminator(label: &str, abbreviations: &Abbreviations) -> Option<char> {
    let label = label.trim_end_matches(is_closing_quote);
    let punctuation = label.chars().next_back()?;
    if !matches!(punctuation, '.' | '!' | '?') && !is_cjk_sentence_ending(punctuation) {
        return None;
    }
    let prefix = &label[..label.len() - punctuation.len_utf8()];
    if !prefix.chars().any(char::is_alphanumeric) {
        return None;
    }
    // Exclamation, question and CJK enders have no period-specific lexical
    // guards. The actual next sentence is checked in source coordinates.
    if punctuation != '.' {
        return Some(punctuation);
    }
    // A numeric label or version is not a complete sentence.
    if punctuation == '.'
        && label[..label.len() - 1]
            .chars()
            .next_back()
            .is_some_and(char::is_numeric)
    {
        return None;
    }
    // Any strict opener gives the period guards the same lexical evidence.
    const STRICT_OPENER: &str = " Next";
    let probe = format!("{label}{STRICT_OPENER}");
    let chars: Vec<char> = probe.chars().collect();
    let offsets = char_byte_offsets(&chars);
    let st = SentenceText {
        text: &probe,
        chars: &chars,
        char_offsets: &offsets,
        links: &[],
        code_spans: &[],
        markers: &[],
        marker_closers: &[],
        paragraph: None,
        cjk_soft_break: CjkSoftBreak::Space,
    };
    let pos = label.chars().count() - 1;
    debug_assert_eq!(chars[pos], punctuation);
    sentence_boundary(&st, pos, abbreviations, true).map(|_| punctuation)
}

/// Decide the cut after the complete construct in original source coordinates.
/// Labels can be titles ("Yahoo! today"), so ASCII punctuation always needs a
/// strict sentence opener, including when prose capitalization is relaxed.
fn terminal_link_boundary(st: &SentenceText<'_>, pos: usize, punctuation: char) -> Option<usize> {
    let cut = cjk_sentence_end(st, pos)?;
    let chars = st.chars;
    let mut resume = cut;
    while resume < chars.len() && is_breakable_whitespace(chars[resume]) {
        resume += 1;
    }
    if resume == chars.len() || opens_ordered_list_marker(&chars[resume..]) {
        return None;
    }
    if is_cjk_sentence_ending(punctuation) {
        let break_dropped = st.cjk_soft_break == CjkSoftBreak::Join
            && joins_cjk_soft_break(chars[cut - 1])
            && joins_cjk_soft_break(chars[resume]);
        if (resume > cut) == break_dropped || continues_clause(chars[resume]) {
            return None;
        }
    } else {
        if resume == cut {
            return None;
        }
        let mut first = resume;
        while first < chars.len() {
            if let Some(end) = st.link_end_at(first) {
                first += link_opener_len(chars, first, end);
            } else if matches!(chars[first], '*' | '_' | '~') || is_opening_quote(chars[first]) {
                first += 1;
            } else {
                break;
            }
        }
        if !chars.get(first).is_some_and(|&c| opens_sentence_in_strict_mode(c)) {
            return None;
        }
    }
    st.cut_keeps_text(cut, resume).then_some(cut)
}

/// Inline syntax that determines where a sentence may end.
#[derive(Clone, Copy, Default)]
pub(crate) struct SentenceSyntax {
    pub link_text_punctuation: LinkTextPunctuation,
    pub dollar_math: DollarMath,
    /// Whether no sentence ends in an attribute list such as `{key="value"}`.
    pub attr_lists: bool,
}

impl SentenceSyntax {
    /// `attr_lists` is whether the flavor has attribute lists. They are held
    /// whole only under a strict dollar rule, the one that lets a sentence
    /// end between two dollar signs in an attribute's value.
    pub(crate) fn new(link_text_punctuation: LinkTextPunctuation, dollar_math: DollarMath, attr_lists: bool) -> Self {
        Self {
            link_text_punctuation,
            dollar_math,
            attr_lists: attr_lists && dollar_math != DollarMath::AnyPairOfDollarSigns,
        }
    }
}

impl ReflowOptions {
    fn sentence_syntax(&self) -> SentenceSyntax {
        SentenceSyntax::new(self.link_text_punctuation, self.dollar_math, self.attr_lists)
    }
}

fn sentence_structure_with_links(
    text: &str,
    references: Option<&HashSet<String>>,
    abbreviations: &Abbreviations,
    syntax: SentenceSyntax,
    semantic: bool,
) -> NestedStructure {
    let mut structure = if semantic {
        semantic_sentence_structure(text, references, syntax)
    } else {
        sentence_structure(text, references, syntax)
    };
    if syntax.link_text_punctuation == LinkTextPunctuation::Trailing {
        structure.terminal_links = parse_terminal_links(text, references, abbreviations);
    }
    structure
}

/// Split text into sentences.
///
/// `defined_references` is the document's set of normalized reference labels,
/// which decides whether a bare `[text]` is a link (its label is defined) or
/// prose; `None` means the definitions are unknown and every shortcut is held
/// to be a link, so no real one is ever split. See
/// [`ReflowOptions::defined_references`].
///
/// `require_sentence_capital` is the caller's configured value, not a fixed
/// policy: it decides whether a lowercase word after a period opens a sentence,
/// so a caller that counts sentences and a caller that splits them have to be
/// given the same answer. See [`ReflowOptions::require_sentence_capital`].
pub fn split_into_sentences(
    text: &str,
    defined_references: Option<&HashSet<String>>,
    require_sentence_capital: bool,
    cjk_soft_break: CjkSoftBreak,
) -> Vec<String> {
    let abbreviations = get_abbreviations(&None);
    split_into_sentences_with_set(
        text,
        &abbreviations,
        require_sentence_capital,
        cjk_soft_break,
        defined_references,
        None,
        SentenceSyntax::default(),
    )
}

/// Configured sentence detection for MD013's check and reflow paths.
pub(crate) fn split_into_sentences_with_link_text(
    text: &str,
    references: Option<&HashSet<String>>,
    require_sentence_capital: bool,
    cjk: CjkSoftBreak,
    syntax: SentenceSyntax,
    abbreviations: &Option<Vec<String>>,
) -> Vec<String> {
    // Preserve the legacy checker's built-in-only abbreviation policy when
    // this option is off. The enabled path shares configured label guards.
    let abbreviations = get_abbreviations(if syntax.link_text_punctuation == LinkTextPunctuation::Trailing {
        abbreviations
    } else {
        &None
    });
    split_into_sentences_with_set(
        text,
        &abbreviations,
        require_sentence_capital,
        cjk,
        references,
        None,
        syntax,
    )
}

/// Count units in the supplied text, with balanced asides held together. This
/// count does not model subsequent width wrapping or hard-break segmentation.
pub(crate) fn semantic_sentence_count(
    text: &str,
    defined_references: Option<&HashSet<String>>,
    require_sentence_capital: bool,
    cjk_soft_break: CjkSoftBreak,
    abbreviations: &Option<Vec<String>>,
    syntax: SentenceSyntax,
) -> usize {
    let abbreviations = get_abbreviations(abbreviations);
    let structure = sentence_structure_with_links(text, defined_references, &abbreviations, syntax, true);
    split_into_sentence_ranges(
        text,
        &abbreviations,
        require_sentence_capital,
        cjk_soft_break,
        defined_references,
        Some(ParagraphStructure {
            text,
            structure: &structure,
            base: 0,
        }),
        syntax,
    )
    .len()
}

/// Internal function to split text into sentences with a pre-computed abbreviations set
/// Use this when calling multiple times in a loop to avoid repeatedly computing the set
///
/// `paragraph` carries the structure of the paragraph `text` is a part of, for
/// callers that assemble a line one element at a time. Without it the structure
/// comes from parsing `text` on its own, which is right only when `text` is a
/// whole paragraph.
fn split_into_sentences_with_set(
    text: &str,
    abbreviations: &Abbreviations,
    require_sentence_capital: bool,
    cjk_soft_break: CjkSoftBreak,
    defined_references: Option<&HashSet<String>>,
    paragraph: Option<ParagraphStructure<'_>>,
    syntax: SentenceSyntax,
) -> Vec<String> {
    split_into_sentence_ranges(
        text,
        abbreviations,
        require_sentence_capital,
        cjk_soft_break,
        defined_references,
        paragraph,
        syntax,
    )
    .into_iter()
    .map(|(start, end)| text[start..end].to_string())
    .collect()
}

/// `start..end` with the whitespace at either end left out, or `None` when
/// nothing else is there.
fn trim_range(text: &str, start: usize, end: usize) -> Option<(usize, usize)> {
    let slice = &text[start..end];
    let leading = slice.len() - slice.trim_start_matches(is_breakable_whitespace).len();
    let trailing = slice.len() - slice.trim_end_matches(is_breakable_whitespace).len();
    (leading + trailing < slice.len()).then(|| (start + leading, end - trailing))
}

/// The byte ranges [`split_into_sentences_with_set`] cuts `text` into, each one
/// a sentence with its surrounding whitespace left out.
///
/// A caller assembling a line element by element works in these coordinates: a
/// sentence it holds back is the text between two of them, so the line it
/// carries stays the paragraph's own bytes and the structure read off the
/// paragraph keeps applying to it.
fn split_into_sentence_ranges(
    text: &str,
    abbreviations: &Abbreviations,
    require_sentence_capital: bool,
    cjk_soft_break: CjkSoftBreak,
    defined_references: Option<&HashSet<String>>,
    paragraph: Option<ParagraphStructure<'_>>,
    syntax: SentenceSyntax,
) -> Vec<(usize, usize)> {
    // A cut requires literal sentence punctuation, including in a link label.
    // Keep the full scan for non-ASCII text, which can contain CJK enders.
    if memchr::memchr3(b'.', b'!', b'?', text.as_bytes()).is_none() && text.is_ascii() {
        return trim_range(text, 0, text.len()).into_iter().collect();
    }
    let char_vec: Vec<char> = text.chars().collect();
    let char_offsets = char_byte_offsets(&char_vec);

    // The constructs a boundary must not fall inside, sorted and non-overlapping,
    // and the link-like ones a sentence may open with. A part of a paragraph
    // takes them from the paragraph's parse; only a whole text is parsed here.
    let NestedStructure {
        parentheticals,
        attr_lists,
        terminal_links,
        atomic,
        links,
        code_spans,
        markers,
        marker_closers,
    } = match paragraph {
        Some(paragraph) => paragraph.window(text.len()),
        None => sentence_structure_with_links(text, defined_references, abbreviations, syntax, false),
    };
    let mut atomic_it = atomic.iter().peekable();
    let st = SentenceText {
        text,
        chars: &char_vec,
        char_offsets: &char_offsets,
        links: &links,
        code_spans: &code_spans,
        markers: &markers,
        marker_closers: &marker_closers,
        paragraph,
        cjk_soft_break,
    };

    // The space after a sentence belongs to neither it nor the next one, so
    // the next sentence begins past it.
    let next_sentence_start = |cut: usize| if char_vec.get(cut) == Some(&' ') { cut + 1 } else { cut };

    // Every cut the boundary check approves, in order. A cut is judged where
    // it is found, from the text and its structure alone, so no cut depends
    // on the ones before it.
    let mut cuts: Vec<usize> = Vec::new();
    let mut pos = 0;
    let mut lists_it = attr_lists.iter().peekable();

    while pos < char_vec.len() {
        let byte_idx = char_offsets[pos];

        // Advance past every atomic range the current char start has left behind.
        while let Some(&&(_, end)) = atomic_it.peek() {
            if end <= byte_idx {
                atomic_it.next();
            } else {
                break;
            }
        }

        // Text that reads as an attribute list may be code to the renderer,
        // where a new line break would show, so no sentence ends in one.
        while lists_it.peek().is_some_and(|&&(_, end)| end <= byte_idx) {
            lists_it.next();
        }
        if let Some(&&(_, end)) = lists_it.peek().filter(|&&&(start, _)| start <= byte_idx) {
            pos += text[byte_idx..end].chars().count();
            continue;
        }

        // True if the current character position falls inside an atomic construct.
        let in_atomic = atomic_it
            .peek()
            .is_some_and(|&&(start, end)| byte_idx >= start && byte_idx < end);

        let boundary = if in_atomic && !terminal_links.is_empty() {
            let end = st.byte_at(pos + 1);
            // Only the complete outermost label may end its merged atomic
            // range. Reject labels enclosed in a larger construct, adjacent
            // atomic constructs (such as attr lists), and parse disagreements.
            terminal_links
                .binary_search_by_key(&end, |link| link.end)
                .ok()
                .filter(|_| atomic_it.peek().is_some_and(|&&(_, atomic_end)| atomic_end == end))
                .and_then(|index| terminal_link_boundary(&st, pos, terminal_links[index].punctuation))
        } else if !in_atomic {
            sentence_boundary(&st, pos, abbreviations, require_sentence_capital)
        } else {
            None
        };
        if let Some(cut) = boundary
            && !inside_group(char_offsets[cut], &parentheticals)
        {
            // Everything from the ender to the cut is glued to the sentence,
            // and none of it ends one, so the walk resumes past the cut.
            pos = next_sentence_start(cut);
            cuts.push(cut);
            continue;
        }

        pos += 1;
    }

    let mut sentences = Vec::new();
    // Where the sentence under construction begins.
    let mut sentence_start = 0;
    for &cut in &cuts {
        // The sentence runs to the cut the boundary check validated, which
        // sits after the ender and everything glued to it: footnote
        // references, closing quotes and brackets, and the delimiter runs
        // closing the spans the sentence ends inside. Taking that cut as
        // it is keeps `check` and `fmt` cutting in the same place.
        if let Some(range) = trim_range(text, sentence_start, char_offsets[cut]) {
            sentences.push(range);
        }
        sentence_start = char_offsets[next_sentence_start(cut)];
    }

    // Add any remaining text as the last sentence
    if let Some(range) = trim_range(text, sentence_start, text.len()) {
        sentences.push(range);
    }
    sentences
}

/// The inline structure of a text being split into sentences: the byte ranges
/// a boundary must not fall inside, and the link-like constructs a sentence
/// may open with.
///
/// A link's text, destination and title, an image's alt text, a wikilink's
/// target, a math span, an HTML tag's attributes and a code span each hold text
/// that reads like prose to the boundary check (`[First. Second](url)`) but is
/// one construct to the renderer, so a line break inside it rewrites the
/// document rather than its layout. These are the ranges `parse_elements`
/// holds atomic, computed here from the raw text so that the check counting a
/// line's sentences and the reflow splitting them agree on where a sentence
/// can end. A bare `[text]` is a link only when `defined_references` holds
/// its label, prose otherwise; without the definitions (`None`) it is held
/// atomic wherever it appears, which keeps a real shortcut link whole at the
/// price of leaving a bracketed prose aside on one line.
fn sentence_structure(
    text: &str,
    defined_references: Option<&HashSet<String>>,
    syntax: SentenceSyntax,
) -> NestedStructure {
    // Every construct that can hold whitespace, and every link-like construct,
    // opens with one of these. Emphasis needs the parse as well: its openers
    // identify step labels, and its closers determine CJK sentence boundaries.
    // Plain prose skips the parse entirely.
    let holds_construct = memchr::memchr3(b'`', b'[', b'<', text.as_bytes()).is_some()
        || text.contains('$')
        || text.contains("{{%")
        || (syntax.attr_lists && text.contains('{'));
    let holds_emphasis = memchr::memchr3(b'*', b'_', b'~', text.as_bytes()).is_some();
    if !holds_construct && !holds_emphasis {
        return NestedStructure {
            parentheticals: Vec::new(),
            attr_lists: Vec::new(),
            terminal_links: Vec::new(),
            atomic: Vec::new(),
            markers: Vec::new(),
            marker_closers: Vec::new(),
            links: Vec::new(),
            code_spans: Vec::new(),
        };
    }
    let attr_lists = if syntax.attr_lists {
        AttrLists::Sentences
    } else {
        AttrLists::Prose
    };
    nested_structure(text, defined_references, attr_lists, syntax.dollar_math)
}

/// Byte ranges as `(start, end)` pairs.
type Ranges = Vec<(usize, usize)>;

/// A complete attribute list. Only the quote that opens a value ends it, so the
/// value may hold the other one.
static ATTR_LIST: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(r#"\{:?\s*(?:(?:#[a-zA-Z0-9_][a-zA-Z0-9_-]*|\.[a-zA-Z_][a-zA-Z0-9_-]*|[a-zA-Z_][a-zA-Z0-9_-]*=(?:"[^"]*"|'[^']*'))\s*)+\}"#).unwrap()
});

/// Whether a line break falls inside a complete attribute list in `text`,
/// counting lists in code spans and in the values of other lists.
pub(crate) fn attr_list_spans_lines(text: &str) -> bool {
    let mut from = 0;
    while let Some(found) = ATTR_LIST.find_at(text, from) {
        if found.as_str().contains('\n') {
            return true;
        }
        from = found.start() + 1;
    }
    false
}

/// The complete attribute lists that start outside every `held` range, which
/// must be sorted and disjoint: first those that meet none, then those that
/// reach into one, as a list with a code span in a value does. A brace inside
/// a code span opens no list, so it cannot pair with one in a later span and
/// hide the prose between.
fn sentence_attr_lists(text: &str, held: &[(usize, usize)]) -> (Ranges, Ranges) {
    let (mut whole, mut crossing) = (Vec::new(), Vec::new());
    let mut from = 0;
    while let Some(found) = ATTR_LIST.find_at(text, from) {
        let list = (found.start(), found.end());
        let next_held = held.partition_point(|&(_, end)| end <= list.0);
        from = match held.get(next_held) {
            Some(&(start, end)) if start < list.0 => end,
            Some(&(start, _)) if start < list.1 => {
                crossing.push(list);
                // The construct it reaches into may be the one that counts,
                // and another list may start before that.
                list.0 + 1
            }
            _ => {
                whole.push(list);
                list.1
            }
        };
    }
    (whole, crossing)
}

/// The `atomic` ranges with the attribute lists added.
fn with_attr_lists(mut atomic: Ranges, attr_lists: &[(usize, usize)]) -> Ranges {
    if attr_lists.is_empty() {
        return atomic;
    }
    atomic.extend(attr_lists);
    merge_ranges(atomic)
}

/// Semantic reflow treats a balanced prose aside as one unit during sentence
/// detection. The width cascade can still wrap it if the aside itself is long.
/// Read the whole paragraph so a group spanning inline elements is recognised.
fn semantic_sentence_structure(
    text: &str,
    defined_references: Option<&HashSet<String>>,
    syntax: SentenceSyntax,
) -> NestedStructure {
    let mut structure = sentence_structure(text, defined_references, syntax);
    let (Some(open), Some(close)) = (text.find('('), text.rfind(')')) else {
        return structure;
    };
    // Without a terminator between any pair of parentheses there is no
    // sentence cut to protect, so ordinary asides need no stack or ranges.
    if open >= close || !text[open..close].contains(['.', '!', '?', '。', '！', '？']) {
        return structure;
    }
    let atomic = with_attr_lists(structure.atomic.clone(), &structure.attr_lists);
    let mut atomic = atomic.iter().peekable();
    let mut opens = Vec::new();
    let mut groups = Vec::new();
    let mut escaped = false;
    for (offset, character) in text.char_indices() {
        while atomic.peek().is_some_and(|&&(_, end)| end <= offset) {
            atomic.next();
        }
        if atomic
            .peek()
            .is_some_and(|&&(start, end)| start <= offset && offset < end)
        {
            escaped = false;
            continue;
        }
        if escaped {
            escaped = false;
            continue;
        }
        match character {
            '\\' => escaped = true,
            '(' => opens.push(offset),
            ')' => {
                if let Some(start) = opens.pop() {
                    groups.push((start, offset + 1));
                }
            }
            _ => {}
        }
    }
    structure.parentheticals = merge_ranges(groups);
    structure
}

/// A cut at a group's closing edge leaves the group intact and is allowed.
fn inside_group(offset: usize, groups: &[(usize, usize)]) -> bool {
    let past = groups.partition_point(|&(start, _)| start < offset);
    past > 0 && offset < groups[past - 1].1
}

/// Check if a line is a horizontal rule (---, ___, ***)
fn is_horizontal_rule(line: &str) -> bool {
    if line.len() < 3 {
        return false;
    }

    // Line must consist only of a single marker char (-, _, or *) plus spaces,
    // with at least 3 markers. Scan chars directly to avoid allocating a Vec.
    let mut chars = line.chars();
    let Some(first_char) = chars.next() else {
        return false;
    };
    if first_char != '-' && first_char != '_' && first_char != '*' {
        return false;
    }

    let mut non_space_count = 1usize; // first_char is a marker
    for c in chars {
        if c == ' ' {
            continue;
        }
        if c != first_char {
            return false;
        }
        non_space_count += 1;
    }
    non_space_count >= 3
}

/// Check if a line is a numbered list item (e.g., "1. ", "10. ")
fn is_numbered_list_item(line: &str) -> bool {
    let mut chars = line.chars();

    // Must start with a digit
    if !chars.next().is_some_and(char::is_numeric) {
        return false;
    }

    // Can have more digits
    while let Some(c) = chars.next() {
        if c == '.' {
            // After period, must have a space (consistent with list marker extraction)
            // "2019." alone is NOT treated as a list item to avoid false positives
            return chars.next() == Some(' ');
        }
        if !c.is_numeric() {
            return false;
        }
    }

    false
}

/// Check if a trimmed line is an unordered list item (-, *, + followed by space)
fn is_unordered_list_marker(s: &str) -> bool {
    matches!(s.as_bytes().first(), Some(b'-' | b'*' | b'+'))
        && !is_horizontal_rule(s)
        && (s.len() == 1 || s.as_bytes().get(1) == Some(&b' '))
}

/// True when `line` opens a definition, which is to say a colon is its first
/// character and at most three columns of indentation precede it.
///
/// The definition-list extensions read the colon and nothing else: `:text`
/// opens a definition exactly as `: text` does, and a colon with nothing after
/// it opens an empty one. The shared check wants whitespace after the colon,
/// which suits the rules that look for the definition itself; a reflow has to
/// see the marker wherever a parse sees one, in both directions. A source line
/// holding one is a block of its own rather than a paragraph continuation, and
/// a line the split left holding one must be folded back into the line above.
///
/// The fourth column is where a parse stops reading a marker and reads a lazy
/// continuation of the paragraph above, which is prose and reflows as prose.
/// The count runs from wherever the block's own content starts, so a caller
/// holding lines that carry a blockquote prefix or a list item's indentation
/// takes that off first.
///
/// The colon opens a definition only under a term, so which lines a caller
/// asks about decides what a positive answer means. A caller collecting a
/// block's lines reads a marker only on a line with a line of the same block
/// before it: the first line of a paragraph, of a list item's content or of a
/// blockquote's content is prose whatever it starts with, and it reflows as
/// prose with its colon staying at the head of the block's first emitted
/// line. A caller asking whether a line ends the paragraph above it, or
/// whether a line the split produced has to fold back onto the line above,
/// holds a line with a line before it by construction and reads every
/// colon-led line as a marker.
pub(crate) fn is_definition_list_marker(line: &str) -> bool {
    let trimmed = line.trim_start();
    trimmed.starts_with(':') && calculate_indentation_width_default(&line[..line.len() - trimmed.len()]) <= 3
}

/// Whether `line` is a whole line holding one closed `$$...$$` display-math
/// span.
///
/// A renderer that reads `$$` shows such a line as a centred display block,
/// and shows the same span sharing a line with prose inline or not as math at
/// all. So the line is a block for reflow's purposes: it keeps the line it was
/// written on, and the prose before and after it reflows within its own
/// paragraph.
///
/// The check runs on the block's own content, so a caller holding lines that
/// carry a list item's indentation takes that off first; a blockquote prefix
/// comes off here, and so does the backslash of a hard break, which such a
/// line may end in like any other. The span has to close the line: a span
/// followed by prose renders inline, and a line of two dollar signs alone
/// opens a multi-line block rather than holding an expression. The first `$$`
/// after the opening one closes the span, so it has to be the pair ending the
/// line: a line whose span closes earlier holds prose beside it, whatever the
/// line ends in.
///
/// A line inside a code span opened on an earlier line is code however it is
/// spelled; a caller that can hold one asks about the span beside this.
pub(crate) fn is_self_contained_display_math_line(line: &str) -> bool {
    let trimmed = line.trim();
    let inner = crate::utils::blockquote::parse_blockquote_prefix(trimmed).map_or(trimmed, |p| p.content.trim());
    let inner = inner.strip_suffix('\\').map_or(inner, str::trim_end);
    inner.len() >= 4
        && inner.starts_with("$$")
        && inner.ends_with("$$")
        && inner[2..].find("$$") == Some(inner.len() - 4)
}

/// Whether each line of `text` is touched on either boundary by a code span
/// crossing more than one line: a span containing the newline that ends the
/// line before it, or the newline that ends it. One entry per line of
/// `str::lines`.
///
/// A renderer reads the line break inside a code span as one space, so such a
/// line is code however it is spelled, and a `$$...$$` expression on it is no
/// display block. A span that begins and ends on the line itself does not
/// matter. The flags only ever gate the display math recognizer, so a text
/// holding no `$$` never reads them and the parse is skipped along with the
/// no-backtick case. The parse runs once over the whole text and the spans
/// and the lines both run forward through it, so one cursor over the spans
/// finds the span reaching each line from an earlier one; a line also
/// touches whichever span reaches the line after it, since that is the same
/// span crossing the newline this line ends on.
///
/// The parse reads code spans on their own, not alongside math delimiters: a
/// `$$...$$` pair closes wherever the next `$$` sits regardless of what
/// stands between, so it can close over a backtick that in fact opens a span
/// reaching past the line. Reading code spans this way keeps that backtick's
/// span visible to callers deciding whether a `$$...$$` line is a display
/// block.
pub(crate) fn lines_touching_multiline_code_span(text: &str) -> Vec<bool> {
    let line_count = text.lines().count();
    if !text.contains('`') || !text.contains("$$") {
        return vec![false; line_count];
    }
    let code_spans = crate::utils::parser_options::code_span_ranges_without_math(text);
    let mut spans = code_spans.iter().copied().peekable();
    let mut starts_inside = Vec::with_capacity(line_count);
    let mut line_start = 0;
    for line in text.split_inclusive('\n') {
        while spans.next_if(|&(_, end)| end <= line_start).is_some() {}
        starts_inside.push(spans.peek().is_some_and(|&(start, _)| start < line_start));
        line_start += line.len();
    }
    (0..line_count)
        .map(|i| starts_inside[i] || starts_inside.get(i + 1).is_some_and(|&b| b))
        .collect()
}

/// For each of `lines`, the consecutive lines of one paragraph, whether a code
/// span crosses the line break ending it.
///
/// A code span keeps every character before such a break, so whitespace
/// ending the line there is code: it is neither trimmed nor a hard break.
pub(crate) fn lines_ending_in_code_span(lines: &[&str]) -> Vec<bool> {
    if !lines.iter().any(|line| line.contains('`')) {
        return vec![false; lines.len()];
    }
    let text = lines.join("\n");
    let code_spans = nested_structure(&text, None, AttrLists::Prose, DollarMath::default()).code_spans;
    let mut spans = code_spans.iter().copied().peekable();
    let mut line_end = 0;
    lines
        .iter()
        .map(|line| {
            line_end += line.len();
            while spans.next_if(|&(_, end)| end <= line_end).is_some() {}
            let inside = spans.peek().is_some_and(|&(start, _)| start <= line_end);
            line_end += 1;
            inside
        })
        .collect()
}

/// Whether the source line at `index` has a line of its own block before it,
/// which is what lets a colon leading it open a definition.
///
/// A blank line, a heading, a fence, a thematic break and a div marker each
/// close their block, so a line after one of them starts a block of its own.
/// Any other line above is prose, a marker, or a line of a container the line
/// at `index` continues, and the line is read as a marker: a marker line is
/// kept as written, and a line kept as written renders as it did.
fn has_block_line_above(lines: &[&str], index: usize) -> bool {
    let Some(previous) = index.checked_sub(1).map(|above| lines[above].trim()) else {
        return false;
    };
    !(previous.is_empty()
        || previous.starts_with('#')
        || previous.starts_with("```")
        || previous.starts_with("~~~")
        || previous.starts_with(":::")
        || is_horizontal_rule(previous))
}

/// Shared structural checks for block boundary detection.
/// Checks elements that only depend on the trimmed line content.
fn is_block_boundary_core(trimmed: &str) -> bool {
    trimmed.is_empty()
        || trimmed.starts_with('#')
        || trimmed.starts_with("```")
        || trimmed.starts_with("~~~")
        || trimmed.starts_with('>')
        || (trimmed.starts_with('[') && trimmed.contains("]:"))
        || is_horizontal_rule(trimmed)
        || is_unordered_list_marker(trimmed)
        || is_numbered_list_item(trimmed)
        || is_definition_list_marker(trimmed)
        || trimmed.starts_with(":::")
}

/// Check if a trimmed line starts a new structural block element.
/// Used for paragraph boundary detection in `reflow_markdown()`.
fn is_block_boundary(trimmed: &str) -> bool {
    is_block_boundary_core(trimmed) || trimmed.starts_with('|')
}

/// Check if a line starts a new structural block for paragraph boundary detection
/// in `reflow_paragraph_at_line()`. Extends the core checks with indented code blocks
/// (≥4 spaces) and table row detection via `is_potential_table_row`.
fn is_paragraph_boundary(trimmed: &str, line: &str) -> bool {
    is_block_boundary_core(trimmed)
        || calculate_indentation_width_default(line) >= 4
        || crate::utils::table_utils::TableUtils::is_potential_table_row(line)
}

/// Check if a line ends with a hard break (either two spaces or backslash)
///
/// CommonMark supports two formats for hard line breaks:
/// 1. Two or more trailing spaces
/// 2. A backslash at the end of the line
pub(crate) fn has_hard_break(line: &str) -> bool {
    let line = line.strip_suffix('\r').unwrap_or(line);
    line.ends_with("  ") || line.ends_with('\\')
}

/// The lines of one paragraph part joined with a space for each line break.
struct SoftBreakJoin {
    joined: String,
    /// The byte offset in `joined` of the space written for each break.
    joins: Vec<usize>,
    /// The code spans `joined` holds, sorted by start.
    code_spans: Vec<(usize, usize)>,
}

impl SoftBreakJoin {
    fn new<S: AsRef<str>>(lines: &[S]) -> Self {
        let mut joined = String::new();
        let mut joins = Vec::with_capacity(lines.len().saturating_sub(1));
        for (idx, line) in lines.iter().enumerate() {
            let line = line.as_ref();
            if idx + 1 == lines.len() {
                joined.push_str(line);
            } else {
                joined.push_str(line.strip_suffix('\r').unwrap_or(line));
                joins.push(joined.len());
                joined.push(' ');
            }
        }
        let code_spans = if !joins.is_empty() && joined.contains('`') {
            nested_structure(&joined, None, AttrLists::Prose, DollarMath::default()).code_spans
        } else {
            Vec::new()
        };
        Self {
            joined,
            joins,
            code_spans,
        }
    }
}

/// Whether a code span crossing a break between `lines` runs on into
/// whitespace starting the next line, which is left after whatever container
/// indentation the caller took off.
///
/// A paragraph drops the indentation of its continuation lines, and under the
/// spec it does inside a code span too, as cmark and comrak (behind GitHub)
/// render it, while markdown-rs and pulldown-cmark keep that whitespace in the
/// code. Joined onto one line, the span shows it to one side and not the
/// other, so no reflow keeps such a paragraph rendering the same everywhere,
/// and it is left as written.
pub(crate) fn code_span_runs_into_indentation<S: AsRef<str>>(lines: &[S]) -> bool {
    if !lines.iter().skip(1).any(|line| line.as_ref().starts_with([' ', '\t'])) {
        return false;
    }
    let SoftBreakJoin {
        joined,
        joins,
        code_spans,
    } = SoftBreakJoin::new(lines);
    joins.iter().enumerate().any(|(k, &join)| {
        let next_line = &joined[join + 1..joins.get(k + 1).copied().unwrap_or(joined.len())];
        next_line.starts_with([' ', '\t']) && code_spans.iter().any(|&(start, end)| start <= join && join < end)
    })
}

/// Whether a code span crosses the last break between `lines`, read as the
/// lines of one paragraph.
pub(crate) fn code_span_crosses_last_break<S: AsRef<str>>(lines: &[S]) -> bool {
    let SoftBreakJoin { joins, code_spans, .. } = SoftBreakJoin::new(lines);
    joins
        .last()
        .is_some_and(|&join| code_spans.iter().any(|&(start, end)| start <= join && join < end))
}

/// Join the source lines of one paragraph part, writing the single space a
/// renderer shows where a soft line break was.
///
/// Outside a code span a renderer drops the ASCII spaces and tabs ending a
/// line and shows the break as one space, so joining the lines as written
/// would put that whitespace in the output on top of the joining space.
/// Inside a code span it keeps every character and shows the break itself as
/// one space, so a line ending inside one keeps its whitespace, and so does
/// the start of the next line (where renderers disagree on that whitespace,
/// see [`code_span_runs_into_indentation`]). Outside a code span the spaces
/// and tabs starting a line render as nothing and are dropped. A no-break
/// space, ASCII or ideographic, is content to a renderer wherever it sits and
/// stays as well. Only the last line keeps its end as written, since a hard
/// break closes the part it ends and so is always last.
///
/// Which joins sit inside a code span is read off the parse of the joined
/// text, so a backtick that opens no span leaves its line end outside one.
///
/// With [`CjkSoftBreak::Join`], a break outside a code span whose nearest
/// characters on both sides join without a space (see [`joins_cjk_soft_break`])
/// is removed along with the next line's indentation, as CJK-aware renderers
/// show nothing there. Only the adjacent characters decide, so a break next to
/// emphasis delimiters, a link or a code span keeps its space: removing it could
/// change what the delimiters parse as.
pub(crate) fn join_soft_break_lines<S: AsRef<str>>(lines: &[S], cjk: CjkSoftBreak) -> String {
    join_soft_break_lines_with_sentences(lines, cjk, None, SentenceSyntax::default(), None, None)
}

/// What a joined line break that ends a sentence becomes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SentenceJoin {
    /// A newline, so the next sentence starts a line of its own.
    Break,
    /// Two spaces after a sentence that ends with `.`, `!` or `?`, the
    /// traditional sentence spacing. CJK sentence enders take no spaces.
    DoubleSpace,
}

/// Join hard-wrapped continuations while retaining existing sentence breaks.
/// The newline reaches the shared sentence splitter as source evidence; it is
/// never introduced where the author wrote a space. No sentence ends in
/// an attribute list, and the splitter has to find the same lists, so where
/// there may be one the join is given the references the splitter knows.
pub(crate) fn join_sentence_lines<S: AsRef<str>>(
    lines: &[S],
    cjk: CjkSoftBreak,
    abbreviations: &Option<Vec<String>>,
    syntax: SentenceSyntax,
    references: Option<&HashSet<String>>,
) -> String {
    let may_hold_list = syntax.attr_lists && lines.iter().any(|line| line.as_ref().contains('{'));
    join_soft_break_lines_with_sentences(
        lines,
        cjk,
        Some((abbreviations, SentenceJoin::Break)),
        syntax,
        references.filter(|_| syntax.link_text_punctuation == LinkTextPunctuation::Trailing || may_hold_list),
        None,
    )
}

/// Join hard-wrapped continuations, writing two spaces where a line break
/// ends a sentence with `.`, `!` or `?`. The break is the source evidence of
/// the sentence end that [`join_sentence_lines`] keeps as a newline; every
/// other break becomes one space, as in [`join_soft_break_lines`].
pub(crate) fn join_double_spaced_sentence_lines<S: AsRef<str>>(
    lines: &[S],
    cjk: CjkSoftBreak,
    abbreviations: &Option<Vec<String>>,
    syntax: SentenceSyntax,
    references: Option<&HashSet<String>>,
    footnotes: Option<&HashSet<String>>,
) -> String {
    join_soft_break_lines_with_sentences(
        lines,
        cjk,
        Some((abbreviations, SentenceJoin::DoubleSpace)),
        syntax,
        references,
        footnotes,
    )
}

fn join_reflow_lines<S: AsRef<str>>(
    lines: &[S],
    options: &ReflowOptions,
    footnotes: Option<&HashSet<String>>,
) -> String {
    if options.sentence_per_line {
        join_sentence_lines(
            lines,
            options.cjk_soft_break,
            &options.abbreviations,
            options.sentence_syntax(),
            options.defined_references.as_ref(),
        )
    } else if options.sentence_double_space {
        join_double_spaced_sentence_lines(
            lines,
            options.cjk_soft_break,
            &options.abbreviations,
            options.sentence_syntax(),
            options.defined_references.as_ref(),
            footnotes,
        )
    } else {
        join_soft_break_lines(lines, options.cjk_soft_break)
    }
}

fn join_soft_break_lines_with_sentences<S: AsRef<str>>(
    lines: &[S],
    cjk: CjkSoftBreak,
    sentences: Option<(&Option<Vec<String>>, SentenceJoin)>,
    syntax: SentenceSyntax,
    references: Option<&HashSet<String>>,
    footnotes: Option<&HashSet<String>>,
) -> String {
    let SoftBreakJoin {
        mut joined,
        joins,
        code_spans,
    } = SoftBreakJoin::new(lines);
    if joins.is_empty() {
        return joined;
    }
    let abbreviations = sentences.map(|(list, _)| get_abbreviations(list));
    let sentence_ends = abbreviations.as_ref().map(|abbreviations| {
        // The soft breaks occupy one byte, so their source offsets stay valid.
        for &join in &joins {
            joined.replace_range(join..=join, "\n");
        }
        let structure = sentence_structure_with_links(&joined, references, abbreviations, syntax, false);
        split_into_sentence_ranges(
            &joined,
            abbreviations,
            true,
            cjk,
            references,
            Some(ParagraphStructure {
                text: &joined,
                structure: &structure,
                base: 0,
            }),
            syntax,
        )
        .into_iter()
        .map(|(_, end)| end)
        .collect::<HashSet<_>>()
    });
    // The joins and the code spans both run forward through the text, so one
    // cursor over the spans finds the span around each join, and the text is
    // copied once with the whitespace around each join left out. The joining
    // space is written only once text follows it, so a line of whitespace
    // alone adds no second one.
    let emphasis = std::cell::OnceCell::new();
    let mut trimmed = String::with_capacity(joined.len());
    let mut copied = 0;
    let mut space_pending = false;
    let mut separator = " ";
    let mut spans = code_spans.iter().copied().peekable();
    for (k, &join) in joins.iter().enumerate() {
        while spans.next_if(|&(_, end)| end <= join).is_some() {}
        let inside_code_span = spans.peek().is_some_and(|&(start, _)| start <= join);
        let content_end = if inside_code_span {
            join
        } else {
            joined[..join].trim_end_matches([' ', '\t']).len().max(copied)
        };
        let wrote_text = content_end > copied;
        if wrote_text {
            if space_pending {
                trimmed.push_str(separator);
            }
            trimmed.push_str(&joined[copied..content_end]);
        }
        let next_line = &joined[join + 1..joins.get(k + 1).copied().unwrap_or(joined.len())];
        let next_content = if inside_code_span {
            next_line
        } else {
            next_line.trim_start_matches([' ', '\t'])
        };
        copied = join + 1 + (next_line.len() - next_content.len());
        let break_removed = !inside_code_span
            && cjk == CjkSoftBreak::Join
            && joined[..content_end]
                .chars()
                .next_back()
                .is_some_and(joins_cjk_soft_break)
            && next_content.chars().next().is_some_and(joins_cjk_soft_break);
        space_pending = !break_removed || (space_pending && !wrote_text);
        let ends_sentence = sentence_ends.as_ref().is_some_and(|ends| ends.contains(&content_end));
        separator = match sentences.map(|(_, join)| join) {
            Some(SentenceJoin::Break) if ends_sentence => "\n",
            Some(SentenceJoin::DoubleSpace)
                if ends_sentence
                    && abbreviations.as_ref().is_some_and(|abbr| {
                        SentenceEmphasis::for_prefix(&joined[..content_end], || {
                            emphasis.get_or_init(|| paragraph_sentence_emphasis(&joined, references, footnotes))
                        })
                        .latin_join(&joined, content_end, abbr)
                    }) =>
            {
                "  "
            }
            _ => " ",
        };
    }
    if space_pending {
        trimmed.push_str(separator);
    }
    trimmed.push_str(&joined[copied..]);
    trimmed
}

/// Check if text ends with sentence-terminating punctuation (. ! ?)
fn ends_with_sentence_punct(text: &str) -> bool {
    text.ends_with('.') || text.ends_with('!') || text.ends_with('?')
}

/// Whether `text` ends with a CJK sentence ender followed by the brackets or
/// quotes closing it, as in `（已经完成。）` or `（“已经完成。”）`.
///
/// At least one closer is required: a line ending in a bare `。` is ambiguous
/// between a finished sentence and a clause the next line carries on, and the
/// sentence splitter reads that from the joined text instead.
fn ends_cjk_sentence_with_closer(text: &str) -> bool {
    let stripped = text.trim_end_matches(|c| is_closing_bracket(c) || is_closing_quote(c));
    stripped.len() < text.len() && stripped.chars().next_back().is_some_and(is_cjk_sentence_ending)
}

/// Trim trailing whitespace while preserving hard breaks (two trailing spaces or backslash)
///
/// Hard breaks in Markdown can be indicated by:
/// 1. Two trailing spaces before a newline (traditional)
/// 2. A backslash at the end of the line (mdformat style)
fn trim_preserving_hard_break(s: &str) -> String {
    // Strip trailing \r from CRLF line endings first to handle Windows files
    let s = s.strip_suffix('\r').unwrap_or(s);

    // Check for backslash hard break (mdformat style)
    if s.ends_with('\\') {
        // Preserve the backslash exactly as-is
        return s.to_string();
    }

    // Check if there are at least 2 trailing spaces (traditional hard break)
    if s.ends_with("  ") {
        // Find the position where non-space content ends
        let content_end = s.trim_end().len();
        if content_end == 0 {
            // String is all whitespace
            return String::new();
        }
        // Preserve exactly 2 trailing spaces for hard break
        format!("{}  ", &s[..content_end])
    } else {
        // No hard break, just trim all trailing whitespace
        s.trim_end().to_string()
    }
}

/// Parse markdown elements using the appropriate parser based on options.
fn parse_elements(text: &str, options: &ReflowOptions) -> Vec<Element> {
    parse_markdown_elements_inner(
        text,
        options.attr_lists,
        options.myst_roles,
        options.defined_references.as_ref(),
        options.dollar_math,
    )
}

/// A break marker can force the last line to wrap again. Restrict
/// the retry to text outside links, code and other inline elements.
pub(crate) fn plain_text_suffix(source: &str, suffix: &str, options: &ReflowOptions) -> bool {
    source.ends_with(suffix)
        && matches!(parse_elements(source, options).last(), Some(Element::Text(text)) if text.ends_with(suffix))
}

/// Reflow a line, falling back to the input when the result would not preserve it.
///
/// Reflow redistributes whitespace: it decides where lines break, never which
/// characters a paragraph contains. So the sequence of non-whitespace characters
/// is invariant across a correct reflow, and any difference means the reflow
/// dropped, duplicated, reordered, or invented content. Returning the input
/// unchanged in that case costs a paragraph that stays unwrapped; the alternative
/// is writing corrupted prose into the user's file. A caller comparing its
/// replacement against the original then sees no change and reports nothing.
pub fn reflow_line(line: &str, options: &ReflowOptions) -> Vec<String> {
    reflow_line_with_footnotes(line, options, None)
}

pub(crate) fn reflow_line_with_footnotes(
    line: &str,
    options: &ReflowOptions,
    footnotes: Option<&HashSet<String>>,
) -> Vec<String> {
    let reflowed = reflow_line_unchecked(line, options, footnotes);
    if preserves_content(line, &reflowed) {
        reflowed
    } else {
        vec![line.to_string()]
    }
}

/// Whether `reflowed` still holds `original`'s text: the same non-whitespace
/// characters in the same order, with every word boundary intact.
///
/// Reflow may add a boundary the input did not have, since wrapping a script
/// that writes without spaces has to break somewhere. Removing one is different:
/// it glues two words into a word the author never wrote.
pub(crate) fn preserves_content(original: &str, reflowed: &[String]) -> bool {
    let (original_text, original_breaks) = visible_text_and_breaks(original.chars());
    let (reflowed_text, reflowed_breaks) =
        visible_text_and_breaks(reflowed.iter().flat_map(|line| line.chars().chain(['\n'])));

    original_text == reflowed_text && contains_all(&reflowed_breaks, &original_breaks)
}

/// The non-whitespace characters of `text`, and for each interior run of
/// whitespace, how many characters precede it.
fn visible_text_and_breaks(text: impl Iterator<Item = char>) -> (String, Vec<usize>) {
    let mut visible = String::new();
    let mut breaks = Vec::new();
    let mut count = 0usize;
    let mut pending_break = false;

    for c in text {
        if c.is_whitespace() {
            pending_break = count > 0;
        } else {
            if pending_break {
                breaks.push(count);
                pending_break = false;
            }
            visible.push(c);
            count += 1;
        }
    }

    (visible, breaks)
}

/// Whether every value in `subset` appears in `superset`. Both are ascending.
fn contains_all(superset: &[usize], subset: &[usize]) -> bool {
    let mut candidates = superset.iter();
    subset
        .iter()
        .all(|wanted| candidates.by_ref().any(|found| found == wanted))
}

fn reflow_line_unchecked(line: &str, options: &ReflowOptions, footnotes: Option<&HashSet<String>>) -> Vec<String> {
    let lines = keep_first_line_out_of_backtick_fence(line, reflow_lines(line, options, footnotes));
    keep_first_line_out_of_html_block(keep_first_line_out_of_setext(lines))
}

/// `=== word` is ordinary text, but wrapping after the `===` leaves a line which
/// underlines the text above it: the line before a hard break becomes a heading.
/// A lone `---` or `***` would likewise turn into a thematic break.
fn keep_first_line_out_of_setext(mut lines: Vec<String>) -> Vec<String> {
    while lines.len() > 1 && is_setext_or_thematic(lines[0].trim()) {
        let next = lines.remove(1);
        lines[0].push(' ');
        lines[0].push_str(next.trim_start_matches([' ', '\t']));
    }
    lines
}

/// A backtick fence cannot have another backtick in its info string. Such a
/// line is ordinary paragraph text, but wrapping before that backtick would
/// make its first line a valid fence. Keep enough text on the first line to
/// retain the backtick that prevents it from opening a code block.
fn keep_first_line_out_of_backtick_fence(source: &str, mut lines: Vec<String>) -> Vec<String> {
    let first_source = source.lines().next().unwrap_or("").trim_start_matches([' ', '\t']);
    let ticks = first_source.bytes().take_while(|&b| b == b'`').count();
    if ticks < 3 || !first_source[ticks..].contains('`') {
        return lines;
    }
    while lines.len() > 1 {
        let first = lines[0].trim_start_matches([' ', '\t']);
        let ticks = first.bytes().take_while(|&b| b == b'`').count();
        if ticks < 3 || first[ticks..].contains('`') {
            break;
        }
        let next = lines.remove(1);
        lines[0].push(' ');
        lines[0].push_str(next.trim_start_matches([' ', '\t']));
    }
    lines
}

fn reflow_lines(line: &str, options: &ReflowOptions, footnotes: Option<&HashSet<String>>) -> Vec<String> {
    if options.sentence_pack {
        let elements = parse_elements(line, options);
        return reflow_elements_sentence_pack(&elements, options, footnotes);
    }

    // For sentence-per-line mode, always process regardless of length
    if options.sentence_per_line {
        let elements = parse_elements(line, options);
        return merge_block_construct_continuations(reflow_elements_sentence_per_line(&elements, options).lines);
    }

    // For semantic line breaks mode, use cascading split strategy
    if options.semantic_line_breaks {
        let elements = parse_elements(line, options);
        return merge_block_construct_continuations(reflow_elements_semantic(&elements, options, footnotes));
    }

    // A first line with less room than the rest (a marker wider than the
    // continuation indent) is wrapped behind a stand-in for the width it
    // lacks, which the greedy wrapper then counts like any other word.
    if let Some(first) = options.first_line_length
        && options.line_length != 0
        && options.line_length != usize::MAX
        && first < options.line_length
    {
        // The stand-in is followed by a space, so it is one column short of the overhang.
        let overhang = options.line_length - first;
        let stand_in = "x".repeat(overhang.saturating_sub(1).max(1));
        let padded = format!("{stand_in} {line}");
        let mut lines = reflow_greedy(&padded, options, footnotes);
        // A first word too wide for the first line leaves the stand-in alone on
        // it. Such a word is never moved off the first line, so wrap without one.
        let Some(rest) = lines
            .first()
            .and_then(|first| first.strip_prefix(&format!("{stand_in} ")))
        else {
            return reflow_greedy(line, options, footnotes);
        };
        lines[0] = rest.to_string();
        return lines;
    }
    reflow_greedy(line, options, footnotes)
}

fn reflow_greedy(line: &str, options: &ReflowOptions, footnotes: Option<&HashSet<String>>) -> Vec<String> {
    // Quick check: if line is already short enough or no wrapping requested, return as-is
    // line_length = 0 means no wrapping (unlimited line length)
    if options.line_length == 0 || line_fits(line, options) {
        return vec![line.to_string()];
    }

    // Parse the markdown to identify elements
    let elements = parse_elements(line, options);

    // Reflow the elements into lines
    merge_block_construct_continuations(reflow_elements(&elements, options, footnotes))
}

/// Represents a piece of content in the markdown
#[derive(Debug, Clone)]
enum Element {
    /// Plain text that can be wrapped
    Text(String),
    /// A complete markdown inline link `[text](url)`
    Link(String),
    /// A complete markdown reference link `[text][ref]`
    ReferenceLink(String),
    /// A complete markdown empty reference link `[text][]`
    EmptyReferenceLink(String),
    /// A complete markdown shortcut reference link `[ref]`
    ShortcutReference(String),
    /// A complete markdown inline image ![alt](url)
    InlineImage(String),
    /// A complete markdown reference image ![alt][ref]
    ReferenceImage(String),
    /// A complete markdown empty reference image ![alt][]
    EmptyReferenceImage(String),
    /// A clickable image badge
    LinkedImage(String),
    /// Footnote reference `[^note]`
    FootnoteReference(String),
    /// Strikethrough text ~~text~~ or ~text~ (GFM allows one or two tildes)
    Strikethrough {
        content: String,
        /// True if the original used a double-tilde (~~) marker, false for a single tilde (~)
        double: bool,
    },
    /// Wiki-style link `[[wiki]]` or `[[wiki|text]]`
    WikiLink(String),
    /// Inline math $math$
    InlineMath(String),
    /// Display math $$math$$
    DisplayMath(String),
    /// Emoji shortcode :emoji:
    EmojiShortcode(String),
    /// Autolink <https://...> or <mailto:...> or <user@domain.com>
    Autolink(String),
    /// HTML tag `<tag>` or `</tag>` or `<tag/>`
    HtmlTag(String),
    /// HTML entity &nbsp; or &#123;
    HtmlEntity(String),
    /// Hugo/Go template shortcode {{< ... >}} or {{% ... %}}
    HugoShortcode(String),
    /// MkDocs/kramdown attribute list {#id .class key="value"}
    AttrList(String),
    /// MyST inline role `` {role}`content` `` (or `` {domain:role}`content` ``).
    /// Stored as the raw matched text and rendered verbatim so it round-trips
    /// exactly; treated as atomic so it is never split mid-role.
    MystRole(String),
    /// Inline code `code`
    Code { content: String, marker: String },
    /// Bold text **text** or __text__
    Bold {
        content: String,
        /// True if underscore markers (__), false for asterisks (**)
        underscore: bool,
    },
    /// Italic text *text* or _text_
    Italic {
        content: String,
        /// True if underscore marker (_), false for asterisk (*)
        underscore: bool,
    },
}

impl Element {
    /// Whether the element's source form opens with `[` or `![`: a link,
    /// image, wikilink, footnote or shortcut reference. What the sentence
    /// splitter makes of that bracket decides whether the element can start a
    /// sentence, so the reflow defers to the splitter for these.
    fn opens_with_bracket(&self) -> bool {
        matches!(
            self,
            Element::Link(_)
                | Element::ReferenceLink(_)
                | Element::EmptyReferenceLink(_)
                | Element::ShortcutReference(_)
                | Element::FootnoteReference(_)
                | Element::InlineImage(_)
                | Element::ReferenceImage(_)
                | Element::EmptyReferenceImage(_)
                | Element::LinkedImage(_)
                | Element::WikiLink(_)
        )
    }
}

impl std::fmt::Display for Element {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Element::Text(s) => write!(f, "{s}"),
            Element::Link(s) => write!(f, "{s}"),
            Element::ReferenceLink(s) => write!(f, "{s}"),
            Element::EmptyReferenceLink(s) => write!(f, "{s}"),
            Element::ShortcutReference(s) => write!(f, "{s}"),
            Element::InlineImage(s) => write!(f, "{s}"),
            Element::ReferenceImage(s) => write!(f, "{s}"),
            Element::EmptyReferenceImage(s) => write!(f, "{s}"),
            Element::LinkedImage(s) => write!(f, "{s}"),
            Element::FootnoteReference(s) => write!(f, "{s}"),
            Element::Strikethrough { content, double } => {
                let marker = if *double { "~~" } else { "~" };
                write!(f, "{marker}{content}{marker}")
            }
            Element::WikiLink(s) => write!(f, "[[{s}]]"),
            Element::InlineMath(s) => write!(f, "${s}$"),
            Element::DisplayMath(s) => write!(f, "$${s}$$"),
            Element::EmojiShortcode(s) => write!(f, ":{s}:"),
            Element::Autolink(s) => write!(f, "{s}"),
            Element::HtmlTag(s) => write!(f, "{s}"),
            Element::HtmlEntity(s) => write!(f, "{s}"),
            Element::HugoShortcode(s) => write!(f, "{s}"),
            Element::AttrList(s) => write!(f, "{s}"),
            Element::MystRole(s) => write!(f, "{s}"),
            Element::Code { content, marker } => write!(f, "{marker}{content}{marker}"),
            Element::Bold { content, underscore } => {
                if *underscore {
                    write!(f, "__{content}__")
                } else {
                    write!(f, "**{content}**")
                }
            }
            Element::Italic { content, underscore } => {
                if *underscore {
                    write!(f, "_{content}_")
                } else {
                    write!(f, "*{content}*")
                }
            }
        }
    }
}

impl Element {
    fn display_len(&self, mode: ReflowLengthMode) -> usize {
        match self {
            Element::Text(s)
            | Element::Link(s)
            | Element::ReferenceLink(s)
            | Element::EmptyReferenceLink(s)
            | Element::ShortcutReference(s)
            | Element::InlineImage(s)
            | Element::ReferenceImage(s)
            | Element::EmptyReferenceImage(s)
            | Element::LinkedImage(s)
            | Element::FootnoteReference(s)
            | Element::Autolink(s)
            | Element::HtmlTag(s)
            | Element::HtmlEntity(s)
            | Element::HugoShortcode(s)
            | Element::AttrList(s)
            | Element::MystRole(s) => display_len(s, mode),
            Element::WikiLink(s) => display_len(s, mode) + 4,
            Element::InlineMath(s) => display_len(s, mode) + 2,
            Element::DisplayMath(s) => display_len(s, mode) + 4,
            Element::EmojiShortcode(s) => display_len(s, mode) + 2,
            Element::Strikethrough { content, double } => display_len(content, mode) + if *double { 4 } else { 2 },
            Element::Code { content, marker } => display_len(content, mode) + display_len(marker, mode) * 2,
            Element::Bold { content, .. } => display_len(content, mode) + 4,
            Element::Italic { content, .. } => display_len(content, mode) + 2,
        }
    }

    /// The width the checker measures this element at, under each exemption.
    ///
    /// An inline link costs `[text]` and an inline image `![alt]`, exactly as
    /// `MD013`'s check computes them; a code span costs nothing. Every other
    /// element, reference and shortcut link forms included, costs its full
    /// width, because the check does not exempt those either.
    ///
    /// An element whose text cannot be delimited is charged in full. Charging
    /// too much only makes reflow wrap a line the check would have forgiven;
    /// charging too little would leave a line the check reports.
    fn exempt_width(&self, mode: ReflowLengthMode, exemptions: LengthExemptions) -> LineWidth {
        let full = self.display_len(mode);
        let mut width = LineWidth::plain(full);
        match self {
            Element::Link(s) | Element::LinkedImage(s) if exemptions.link_urls => {
                if let Some(text) = bracketed_text(s, 0) {
                    width.link_exempt = (2 + display_len(text, mode)).min(full);
                }
            }
            Element::InlineImage(s) if exemptions.link_urls => {
                if let Some(alt) = bracketed_text(s, 1) {
                    width.link_exempt = (3 + display_len(alt, mode)).min(full);
                }
            }
            Element::Code { .. } if exemptions.code_spans => width.code_exempt = 0,
            _ => {}
        }
        width
    }
}

/// The source between the `[` at byte `open` and its matching `]`.
///
/// Bracket matching follows the document parser: a nested `[` raises the depth,
/// a backslash-escaped bracket is literal, and a bracket inside a code span is
/// literal too, so `[a \] b](url)` and ``[a `]` b](url)`` are each one link.
/// Returns `None` when `open` is not a `[` or the bracket never closes.
pub(crate) fn bracketed_text(s: &str, open: usize) -> Option<&str> {
    let bytes = s.as_bytes();
    if bytes.get(open) != Some(&b'[') {
        return None;
    }
    let mut depth = 0usize;
    let mut in_code_span = false;
    let mut escaped = false;
    for (i, &byte) in bytes.iter().enumerate().skip(open + 1) {
        if escaped {
            escaped = false;
            continue;
        }
        match byte {
            b'\\' => escaped = true,
            b'`' => in_code_span = !in_code_span,
            b'[' if !in_code_span => depth += 1,
            b']' if !in_code_span => match depth.checked_sub(1) {
                Some(next) => depth = next,
                None => return s.get(open + 1..i),
            },
            _ => {}
        }
    }
    None
}

/// An emphasis or formatting span parsed by pulldown-cmark
#[derive(Debug, Clone)]
struct EmphasisSpan {
    /// Byte offset where the emphasis starts (including markers)
    start: usize,
    /// Byte offset where the emphasis ends (after closing markers)
    end: usize,
    /// The content inside the emphasis markers
    content: String,
    /// Whether this is strong (bold) emphasis
    is_strong: bool,
    /// Whether this is strikethrough (~~text~~)
    is_strikethrough: bool,
    /// Whether the original used underscore markers (for emphasis only)
    uses_underscore: bool,
    /// For strikethrough spans, whether the original used a double-tilde (~~)
    /// marker rather than a single tilde (~). Meaningless for other spans.
    strikethrough_double: bool,
}

/// Extract emphasis and strikethrough spans from text using pulldown-cmark
///
/// This provides CommonMark-compliant emphasis parsing, correctly handling:
/// - Nested emphasis like `*text **bold** more*`
/// - Left/right flanking delimiter rules
/// - Underscore vs asterisk markers
/// - GFM strikethrough (~~text~~)
///
/// Returns spans sorted by start position.
fn extract_emphasis_and_code_spans(text: &str) -> (Vec<EmphasisSpan>, Vec<CodeSpan>) {
    // If neither marker is present, skip the parser entirely.
    let has_emphasis = text.contains(['*', '_', '~']);
    let has_code = text.contains('`');
    if !has_emphasis && !has_code {
        return (Vec::new(), Vec::new());
    }

    let mut emphasis_spans = Vec::new();
    let mut code_spans = Vec::new();

    let mut options = Options::empty();
    if has_emphasis {
        options.insert(Options::ENABLE_STRIKETHROUGH);
    }

    // Stacks to track nested formatting with their start positions
    let mut emphasis_stack: Vec<(usize, bool)> = Vec::new(); // (start_byte, uses_underscore)
    let mut strong_stack: Vec<(usize, bool)> = Vec::new();
    let mut strikethrough_stack: Vec<usize> = Vec::new();

    let parser = Parser::new_ext(text, options).into_offset_iter();

    for (event, range) in parser {
        match event {
            Event::Code(_) => {
                code_spans.push(CodeSpan {
                    start: range.start,
                    end: range.end,
                });
            }
            Event::Start(Tag::Emphasis) => {
                // Check if this uses underscore by looking at the original text
                let uses_underscore = text.get(range.start..range.start + 1) == Some("_");
                emphasis_stack.push((range.start, uses_underscore));
            }
            Event::End(TagEnd::Emphasis) => {
                if let Some((start_byte, uses_underscore)) = emphasis_stack.pop() {
                    let content_start = start_byte + 1;
                    let content_end = range.end - 1;
                    if content_end > content_start
                        && let Some(content) = text.get(content_start..content_end)
                    {
                        emphasis_spans.push(EmphasisSpan {
                            start: start_byte,
                            end: range.end,
                            content: content.to_string(),
                            is_strong: false,
                            is_strikethrough: false,
                            uses_underscore,
                            strikethrough_double: false,
                        });
                    }
                }
            }
            Event::Start(Tag::Strong) => {
                let uses_underscore = text.get(range.start..range.start + 2) == Some("__");
                strong_stack.push((range.start, uses_underscore));
            }
            Event::End(TagEnd::Strong) => {
                if let Some((start_byte, uses_underscore)) = strong_stack.pop() {
                    let content_start = start_byte + 2;
                    let content_end = range.end - 2;
                    if content_end > content_start
                        && let Some(content) = text.get(content_start..content_end)
                    {
                        emphasis_spans.push(EmphasisSpan {
                            start: start_byte,
                            end: range.end,
                            content: content.to_string(),
                            is_strong: true,
                            is_strikethrough: false,
                            uses_underscore,
                            strikethrough_double: false,
                        });
                    }
                }
            }
            Event::Start(Tag::Strikethrough) => {
                strikethrough_stack.push(range.start);
            }
            Event::End(TagEnd::Strikethrough) => {
                if let Some(start_byte) = strikethrough_stack.pop() {
                    let double = text.get(start_byte..start_byte + 2) == Some("~~");
                    let marker_len = if double { 2 } else { 1 };
                    let content_start = start_byte + marker_len;
                    let content_end = range.end - marker_len;
                    if content_end > content_start
                        && let Some(content) = text.get(content_start..content_end)
                    {
                        emphasis_spans.push(EmphasisSpan {
                            start: start_byte,
                            end: range.end,
                            content: content.to_string(),
                            is_strong: false,
                            is_strikethrough: true,
                            uses_underscore: false,
                            strikethrough_double: double,
                        });
                    }
                }
            }
            _ => {}
        }
    }

    emphasis_spans.sort_by_key(|s| s.start);
    (emphasis_spans, code_spans)
}

#[derive(Debug, Clone)]
struct CodeSpan {
    start: usize,
    end: usize,
}

#[derive(Debug, Clone)]
struct LinkSpan {
    start: usize,
    end: usize,
    link_type: Option<LinkType>,
    is_image: bool,
    is_footnote: bool,
    /// How many links or images enclose this one. The image in
    /// `[![alt](img)](url)` sits at depth 1.
    depth: usize,
}

/// The outermost links, images and footnote references in `text`, sorted by
/// start. The top level holds each of these whole, so a construct nested in
/// another is covered by the one enclosing it.
fn extract_link_spans(text: &str, defined_references: Option<&HashSet<String>>) -> Vec<LinkSpan> {
    let mut spans = all_link_spans(text, defined_references);
    spans.retain(|span| span.depth == 0);
    spans
}

/// Every link, image and footnote reference in `text`, nested ones included,
/// sorted by start.
fn all_link_spans(text: &str, defined_references: Option<&HashSet<String>>) -> Vec<LinkSpan> {
    // Links, images, and footnote references all open with `[`; skip the
    // parser entirely without one.
    if !text.contains('[') {
        return Vec::new();
    }

    let mut spans = Vec::new();
    let mut options = Options::empty();
    options.insert(Options::ENABLE_FOOTNOTES);

    // Reflow parses each paragraph in isolation, so the document's reference
    // definitions are never in scope. Without a broken-link callback,
    // pulldown-cmark would emit reference-style links (`[text][ref]`,
    // `[text][]`, `[text]`, `![alt][ref]`) as plain text, and reflow would wrap
    // their text mid-link. Resolving an unresolved reference to a dummy
    // destination makes pulldown emit the full link span so reflow treats it as
    // an atomic unit; the destination is unused because the element is rebuilt
    // verbatim from the source bytes.
    //
    // Full and collapsed references and reference images carry explicit
    // `][ref]` / `[]` syntax, so they are always resolved (atomic). A bare
    // shortcut `[text]` is ambiguous: it is only a real link when its label is
    // actually defined. With `Some(defined_references)` an undefined shortcut is
    // left unresolved (returns `None`) so it reflows as literal prose; with
    // `None` (no reference info) every shortcut stays atomic, which never splits
    // a real link.
    let resolve = move |link: BrokenLink<'_>| -> Option<(CowStr<'_>, CowStr<'_>)> {
        // The callback reports the syntactic reference type (`Shortcut` for a
        // bare `[text]`); the eventual emitted tag carries the `*Unknown`
        // variant. Only a bare shortcut is ambiguous - full and collapsed
        // references fall through and stay atomic.
        let atomic = match link.link_type {
            LinkType::Shortcut | LinkType::ShortcutUnknown => match defined_references {
                Some(defs) => defs.contains(&normalize_reference_label(link.reference.as_ref())),
                None => true,
            },
            _ => true,
        };
        atomic.then_some((CowStr::Borrowed(""), CowStr::Borrowed("")))
    };
    let parser = Parser::new_with_broken_link_callback(text, options, Some(resolve)).into_offset_iter();
    let mut stack = Vec::new();

    for (event, range) in parser {
        match event {
            Event::Start(Tag::Link { link_type, .. }) => {
                stack.push((range.start, Some(link_type), false));
            }
            Event::Start(Tag::Image { link_type, .. }) => {
                stack.push((range.start, Some(link_type), true));
            }
            Event::End(TagEnd::Link | TagEnd::Image) => {
                if let Some((start_byte, link_type, is_image)) = stack.pop() {
                    let mut end = range.end;
                    if matches!(link_type, Some(LinkType::Collapsed) | Some(LinkType::CollapsedUnknown))
                        && text[end..].starts_with("[]")
                    {
                        end += 2;
                    }
                    spans.push(LinkSpan {
                        start: start_byte,
                        end,
                        link_type,
                        is_image,
                        is_footnote: false,
                        depth: stack.len(),
                    });
                }
            }
            Event::FootnoteReference(_) => {
                spans.push(LinkSpan {
                    start: range.start,
                    end: range.end,
                    link_type: None,
                    is_image: false,
                    is_footnote: true,
                    depth: stack.len(),
                });
            }
            _ => {}
        }
    }

    spans.sort_by_key(|s| s.start);
    spans
}

/// If `text` starts with a MyST inline role (`` {name}`content` `` or
/// `` {domain:role}`content` ``), return the byte length of the whole role unit.
///
/// Mirrors the grammar in `lint_context::flavor_detection::detect_myst_role_ranges`:
/// a `{`, a name starting with an ASCII letter or `_` and continuing with
/// alphanumerics / `-` / `_` / `:` / `.`, a closing `}`, then a balanced inline
/// code span using one or more backticks. Returns `None` when any part is missing.
fn myst_role_len_at(text: &str, absolute_pos: usize, code_spans: &[CodeSpan]) -> Option<usize> {
    let bytes = text.as_bytes();
    if bytes.first() != Some(&b'{') {
        return None;
    }

    // Role name.
    let mut j = 1;
    match bytes.get(j) {
        Some(&b) if b.is_ascii_alphabetic() || b == b'_' => {}
        _ => return None,
    }
    while let Some(&b) = bytes.get(j) {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b':' | b'.') {
            j += 1;
        } else {
            break;
        }
    }
    if bytes.get(j) != Some(&b'}') {
        return None;
    }
    j += 1; // past '}'

    // Must be immediately followed by an inline code span.
    let code_span_start = absolute_pos + j;
    if let Ok(idx) = code_spans.binary_search_by_key(&code_span_start, |span| span.start) {
        let span = &code_spans[idx];
        let code_span_len = span.end - span.start;
        return Some(j + code_span_len);
    }

    None
}

/// Byte length of an inline-math span (`$math$`) starting at the very
/// beginning of `s`, if one starts there.
///
/// Mirrors INLINE_MATH_REGEX (`(?<!\$)\$(?!\$)([^\$]+)\$(?!\$)`) with the
/// leading lookbehind dropped: callers probe only at a slice start, where
/// the lookbehind passes vacuously.
fn inline_math_len_at_start(s: &str, dollar_math: DollarMath) -> Option<usize> {
    let bytes = s.as_bytes();
    // Opening `$` must not be followed by another `$` (that is display math).
    if bytes.first() != Some(&b'$') || bytes.get(1) == Some(&b'$') {
        return None;
    }
    let strict = dollar_math != DollarMath::AnyPairOfDollarSigns;
    // Pandoc and arithmatex: the opening `$` must be followed by a non-space.
    if strict && s[1..].chars().next().is_none_or(char::is_whitespace) {
        return None;
    }
    // Content is `[^$]+`: everything up to the closing `$`.
    let close = 1 + s[1..].find('$')?;
    // Closing `$` must not be followed by another `$`.
    if bytes.get(close + 1) == Some(&b'$') {
        return None;
    }
    if strict {
        // The closing `$` must not be preceded by whitespace.
        if s[..close].chars().next_back().is_some_and(char::is_whitespace) {
            return None;
        }
        // Pandoc: the closing `$` must not be followed by a digit.
        if dollar_math == DollarMath::Pandoc && bytes.get(close + 1).is_some_and(u8::is_ascii_digit) {
            return None;
        }
    }
    Some(close + 1)
}

/// Absolute byte offsets of a cached pattern match within the full input text.
#[derive(Clone, Copy, Debug)]
struct PatternMatch {
    start: usize,
    end: usize,
}

/// The first inline HTML comment in `text`, as a byte range.
///
/// CommonMark 0.31 reads `<!-->` and `<!--->` as whole comments, and any
/// other `<!--` as one running to the first `-->` after it. An opener with no
/// such end is text, and so is every opener after it.
fn inline_html_comment(text: &str) -> Option<(usize, usize)> {
    let start = text.find("<!--")?;
    let body = &text[start + 4..];
    let end = if body.starts_with('>') {
        start + 5
    } else if body.starts_with("->") {
        start + 6
    } else {
        start + 4 + body.find("-->")? + 3
    };
    Some((start, end))
}

/// Lazily-computed earliest match of one pattern within the unparsed suffix.
///
/// `parse_markdown_elements_inner` probes every pattern on every loop
/// iteration; re-running each search against the whole remaining suffix made
/// pathological inputs quadratic. The cache keeps the previous result as
/// absolute offsets: until the parse cursor moves past a cached match, that
/// match is still the earliest one, so the search is skipped.
///
/// This is sound only for patterns whose match at a given position does not
/// depend on where the searched slice starts (no `^`, no lookbehind): for
/// those, a cached miss stays a miss and a cached hit stays the earliest hit
/// as the cursor advances. A start-sensitive pattern needs a dedicated probe
/// at the cursor first (see the inline-math call site).
#[derive(Clone, Copy)]
enum PatternCache {
    Unsearched,
    NotFound,
    Found(PatternMatch),
}

impl PatternCache {
    /// A missing delimiter rules out a match in every suffix. Check once before
    /// walking the text so plain prose never initializes the corresponding regex.
    fn for_delimiters(text: &str, open: &str, close: &str) -> Self {
        if text.split_once(open).is_some_and(|(_, tail)| tail.contains(close)) {
            Self::Unsearched
        } else {
            Self::NotFound
        }
    }

    /// Returns the earliest match at or after `cursor` as offsets relative to
    /// `remaining` (the unparsed suffix starting at `cursor`), re-running
    /// `find` on the suffix only when the cached result no longer applies.
    fn earliest_in(
        &mut self,
        remaining: &str,
        cursor: usize,
        find: impl FnOnce(&str) -> Option<(usize, usize)>,
    ) -> Option<(usize, usize)> {
        let stale = match self {
            PatternCache::Found(pm) => pm.start < cursor,
            PatternCache::NotFound => false,
            PatternCache::Unsearched => true,
        };
        if stale {
            *self = match find(remaining) {
                Some((start, end)) => PatternCache::Found(PatternMatch {
                    start: cursor + start,
                    end: cursor + end,
                }),
                None => PatternCache::NotFound,
            };
        }
        match self {
            PatternCache::Found(pm) => Some((pm.start - cursor, pm.end - cursor)),
            _ => None,
        }
    }
}

/// Parse markdown elements from text preserving the raw syntax.
///
/// Detection order is critical:
/// 1. Linked images `[![alt](img)](link)` - must be detected first as atomic units
/// 2. Inline images `![alt](url)` - before links to handle ! prefix
/// 3. Reference images `![alt][ref]` - before reference links
/// 4. Inline links `[text](url)` - before reference links
/// 5. Reference links `[text][ref]` - before shortcut references
/// 6. Shortcut reference links `[ref]` - detected last to avoid false positives
/// 7. Other elements (code, bold, italic, MyST roles, etc.) - processed normally
fn parse_markdown_elements_inner(
    text: &str,
    attr_lists: bool,
    myst_roles: bool,
    defined_references: Option<&HashSet<String>>,
    dollar_math: DollarMath,
) -> Vec<Element> {
    let mut elements = Vec::new();
    let mut remaining = text;

    // Pre-extract emphasis spans, link spans, and code spans using pulldown-cmark.
    // Emphasis and code spans are extracted in a single shared parse to reduce cmark overhead.
    // Link spans must run as a separate parse because link resolution (the broken-link
    // callback) changes bracket collapses, which shifts delimiter range boundaries.
    let (mut emphasis_spans, code_spans) = extract_emphasis_and_code_spans(text);
    let mut link_spans = extract_link_spans(text, defined_references);

    let mut templates = crate::utils::shortcode_utils::inline_template_ranges(text);
    // The code of a highlight shortcode closes nothing opened before it.
    let highlights = crate::utils::shortcode_utils::inline_highlight_ranges(text);
    // The start of the shortcode whose code the range ends in, when it starts before it.
    let cut_highlight = |start: usize, end: usize| {
        let next = highlights.partition_point(|&(_, close)| close <= end);
        highlights
            .get(next)
            .map(|&(open, _)| open)
            .filter(|&open| start < open && open < end)
    };
    let cuts_highlight = |start: usize, end: usize| cut_highlight(start, end).is_some();
    if !highlights.is_empty() {
        emphasis_spans.retain(|span| !cuts_highlight(span.start, span.end));
        link_spans.retain(|span| !cuts_highlight(span.start, span.end));
    }
    // The first match of `find` in a suffix of `text` that keeps to that. A match ends at
    // the nearest closer, which every opener before the shortcode shares.
    let find_uncut = |suffix: &str, find: &dyn Fn(&str) -> Option<(usize, usize)>| {
        let offset = text.len() - suffix.len();
        let mut from = 0;
        loop {
            let (start, end) = find(&suffix[from..])?;
            let (start, end) = (from + start, from + end);
            match cut_highlight(offset + start, offset + end) {
                Some(open) => from = open - offset,
                None => return Some((start, end)),
            }
        }
    };

    // One cache per probed pattern to avoid an O(N^2) worst case on long
    // inputs; see PatternCache for the validity rules.
    let mut cached_wiki_link = PatternCache::for_delimiters(text, "[[", "]]");
    let mut cached_display_math = PatternCache::for_delimiters(text, "$$", "$$");
    let mut cached_inline_math = PatternCache::for_delimiters(text, "$", "$");
    let mut cached_emoji = PatternCache::for_delimiters(text, ":", ":");
    let mut cached_html_entity = PatternCache::for_delimiters(text, "&", ";");
    let mut cached_html_tag = PatternCache::for_delimiters(text, "<", ">");
    let mut cached_next_curly = PatternCache::Unsearched;

    // Cursor indices into the sorted span lists: spans behind the parse cursor
    // can never match again, so each list is advanced monotonically instead of
    // rescanned from the start on every iteration.
    let mut link_span_idx = 0usize;
    let mut emphasis_span_idx = 0usize;
    let mut code_span_idx = 0usize;
    let mut template_idx = 0usize;

    while !remaining.is_empty() {
        // Calculate current byte offset in original text
        let current_offset = text.len() - remaining.len();
        // Find the earliest occurrence of any markdown pattern
        // Store (start, end, pattern_name) to unify regex and span-list results
        let mut earliest_match: Option<(usize, usize, &str)> = None;

        // Find the earliest link span
        while link_span_idx < link_spans.len() && link_spans[link_span_idx].start < current_offset {
            link_span_idx += 1;
        }
        let next_link: Option<&LinkSpan> = link_spans.get(link_span_idx);

        if let Some(span) = next_link {
            let pos_in_remaining = span.start - current_offset;
            if earliest_match
                .as_ref()
                .is_none_or(|(start, _, _)| pos_in_remaining < *start)
            {
                let match_end = span.end - current_offset;
                earliest_match = Some((pos_in_remaining, match_end, "link_span"));
            }
        }

        // Check for wiki-style links - [[wiki]]
        if let Some((start, end)) = cached_wiki_link.earliest_in(remaining, current_offset, |suffix| {
            find_uncut(suffix, &|text| WIKI_LINK_REGEX.find(text).map(|m| (m.start(), m.end())))
        }) && earliest_match.as_ref().is_none_or(|(s, _, _)| start < *s)
        {
            earliest_match = Some((start, end, "wiki_link"));
        }

        // Check for display math first (before inline) - $$math$$
        if let Some((start, end)) = cached_display_math.earliest_in(remaining, current_offset, |suffix| {
            find_uncut(suffix, &|text| {
                DISPLAY_MATH_REGEX.find(text).map(|m| (m.start(), m.end()))
            })
        }) && earliest_match.as_ref().is_none_or(|(s, _, _)| start < *s)
        {
            earliest_match = Some((start, end, "display_math"));
        }

        // Check for inline math - $math$
        // INLINE_MATH_REGEX opens with the lookbehind `(?<!\$)`, which is
        // slice-start-sensitive: at the start of the searched slice there is
        // no preceding character, so the lookbehind trivially passes, while
        // the cached search, anchored earlier, saw the real `$` predecessor
        // and can have rejected the same position. Positions past the cursor
        // are unaffected by where the slice starts, so the cache stays valid
        // for them; only a match beginning exactly at the cursor can be
        // missing from it. When the cursor sits directly after a `$`, probe
        // for that one match in place, leaving the cache untouched. (Either
        // rescanning the suffix here or storing the probe hit in the cache is
        // quadratic on math-heavy inputs: each consumed span would trigger a
        // fresh scan of everything that follows.)
        let inline_math_probe = if current_offset > 0 && text.as_bytes()[current_offset - 1] == b'$' {
            inline_math_len_at_start(remaining, dollar_math)
                .filter(|len| !cuts_highlight(current_offset, current_offset + len))
                .map(|len| (0, len))
        } else {
            None
        };
        if let Some((start, end)) = inline_math_probe.or_else(|| {
            cached_inline_math.earliest_in(remaining, current_offset, |suffix| {
                find_uncut(suffix, &|text| {
                    dollar_math
                        .inline_math_regex()
                        .find(text)
                        .ok()
                        .flatten()
                        .map(|m| (m.start(), m.end()))
                })
            })
        }) && earliest_match.as_ref().is_none_or(|(s, _, _)| start < *s)
        {
            earliest_match = Some((start, end, "inline_math"));
        }

        // Check for emoji shortcodes - :emoji:
        if let Some((start, end)) = cached_emoji.earliest_in(remaining, current_offset, |suffix| {
            EMOJI_SHORTCODE_REGEX.find(suffix).map(|m| (m.start(), m.end()))
        }) && earliest_match.as_ref().is_none_or(|(s, _, _)| start < *s)
        {
            earliest_match = Some((start, end, "emoji"));
        }

        // Check for HTML entities - &nbsp; etc
        if let Some((start, end)) = cached_html_entity.earliest_in(remaining, current_offset, |suffix| {
            HTML_ENTITY_REGEX.find(suffix).map(|m| (m.start(), m.end()))
        }) && earliest_match.as_ref().is_none_or(|(s, _, _)| start < *s)
        {
            earliest_match = Some((start, end, "html_entity"));
        }

        // Check for Hugo shortcodes - {{< ... >}} or {{% ... %}}
        // Must be checked before other patterns to avoid false sentence breaks
        while let Some(&(start, end)) = templates.get(template_idx)
            && start < current_offset
        {
            template_idx += 1;
            if end > current_offset {
                // Another construct holds the `{{<` this range starts with, as in a
                // code span that shows one, so what follows is read on its own,
                // up to the next range.
                let next = templates.get(template_idx).map_or(text.len(), |&(start, _)| start);
                let shown = crate::utils::shortcode_utils::shortcode_ranges(remaining)
                    .map(|(start, end)| (start + current_offset, end + current_offset))
                    .take_while(|&(start, _)| start < next);
                templates.splice(..template_idx, shown);
                template_idx = 0;
            }
        }
        if let Some((start, end)) = templates
            .get(template_idx)
            .map(|&(start, end)| (start - current_offset, end - current_offset))
            && earliest_match.as_ref().is_none_or(|(s, _, _)| start < *s)
        {
            earliest_match = Some((start, end, "hugo_shortcode"));
        }

        // Check for HTML tags - <tag> </tag> <tag/>
        // But exclude autolinks like <https://...> or <mailto:...> or email
        // autolinks <user@domain.com>: those are left for link_span handling.
        // The search skips past autolinks instead of giving up so the cache
        // lands on the first real tag; bailing out at an autolink would re-run
        // this scan from the same spot on every iteration.
        // A comment is captured the same way, so no break lands inside it.
        if let Some((start, end)) = cached_html_tag.earliest_in(remaining, current_offset, |suffix| {
            find_uncut(suffix, &|suffix| {
                let comment = inline_html_comment(suffix);
                let mut from = 0;
                while let Some(m) = HTML_TAG_PATTERN.find(&suffix[from..]) {
                    let (tag_start, tag_end) = (from + m.start(), from + m.end());
                    let tag = &suffix[tag_start..tag_end];
                    // Autolink starting with a protocol or mailto:?
                    let is_url_autolink = tag.starts_with("<http://")
                        || tag.starts_with("<https://")
                        || tag.starts_with("<mailto:")
                        || tag.starts_with("<ftp://")
                        || tag.starts_with("<ftps://");
                    // Email autolink (per CommonMark spec: <local@domain.tld>)?
                    // Use centralized EMAIL_PATTERN for consistency with MD034 and other rules
                    let is_email_autolink = {
                        let content = tag.trim_start_matches('<').trim_end_matches('>');
                        EMAIL_PATTERN.is_match(content)
                    };
                    if is_url_autolink || is_email_autolink {
                        from = tag_end;
                    } else {
                        return match comment {
                            Some(comment) if comment.0 < tag_start => Some(comment),
                            _ => Some((tag_start, tag_end)),
                        };
                    }
                }
                comment
            })
        }) && earliest_match.as_ref().is_none_or(|(s, _, _)| start < *s)
        {
            earliest_match = Some((start, end, "html_tag"));
        }

        // Find earliest non-link special characters
        let mut next_special = remaining.len();
        let mut special_type = "";
        let mut pulldown_emphasis: Option<&EmphasisSpan> = None;
        let mut attr_list_len: usize = 0;
        let mut myst_role_len: usize = 0;

        // Check for code spans using pulldown-cmark pre-extracted spans
        while code_span_idx < code_spans.len() && code_spans[code_span_idx].start < current_offset {
            code_span_idx += 1;
        }
        let next_code_span: Option<&CodeSpan> = code_spans.get(code_span_idx);
        if let Some(span) = next_code_span {
            let pos_in_remaining = span.start - current_offset;
            if pos_in_remaining < next_special {
                next_special = pos_in_remaining;
                special_type = "pulldown_code";
            }
        }

        // Position of the next `{`, shared by the MyST-role and attr-list
        // probes below
        let next_curly_pos = cached_next_curly
            .earliest_in(remaining, current_offset, |suffix| {
                suffix.find('{').map(|pos| (pos, pos + 1))
            })
            .map(|(start, _)| start);

        // Check for MyST inline roles - {role}`content` (e.g. {cite:p}`ref`).
        // Checked before the bare code-span handling so the role's trailing code
        // span is absorbed into the atomic role rather than split off, and before
        // attr lists since a role's `{` would otherwise be probed as an attr list.
        if myst_roles
            && let Some(pos) = next_curly_pos
            && pos < next_special
            && let Some(role_len) = myst_role_len_at(&remaining[pos..], current_offset + pos, &code_spans)
        {
            next_special = pos;
            special_type = "myst_role";
            myst_role_len = role_len;
        }

        // Check for MkDocs/kramdown attr lists - {#id .class key="value"}
        if attr_lists
            && let Some(pos) = next_curly_pos
            && pos < next_special
            && let Some(m) = ATTR_LIST_PATTERN.find(&remaining[pos..])
            && m.start() == 0
        {
            next_special = pos;
            special_type = "attr_list";
            attr_list_len = m.end();
        }

        // Check for emphasis using pulldown-cmark's pre-extracted spans
        while emphasis_span_idx < emphasis_spans.len() && emphasis_spans[emphasis_span_idx].start < current_offset {
            emphasis_span_idx += 1;
        }
        if let Some(span) = emphasis_spans.get(emphasis_span_idx) {
            let pos_in_remaining = span.start - current_offset;
            if pos_in_remaining < next_special {
                next_special = pos_in_remaining;
                special_type = "pulldown_emphasis";
                pulldown_emphasis = Some(span);
            }
        }

        // Determine which pattern to process first
        let should_process_markdown_link = if let Some((pos, _, _)) = earliest_match {
            pos < next_special
        } else {
            false
        };

        if should_process_markdown_link {
            let (pos, match_end, pattern_type) = earliest_match.unwrap();

            // Add any text before the match
            if pos > 0 {
                elements.push(Element::Text(remaining[..pos].to_string()));
            }

            // Process the matched pattern
            match pattern_type {
                "link_span" => {
                    let span = next_link.unwrap();
                    let raw_text = remaining[pos..match_end].to_string();
                    if span.is_footnote {
                        elements.push(Element::FootnoteReference(raw_text));
                    } else if span.is_image {
                        match span.link_type {
                            Some(LinkType::Inline) => elements.push(Element::InlineImage(raw_text)),
                            // `*Unknown` variants are produced when reflow's broken-link
                            // callback resolves a reference whose definition is out of scope.
                            Some(LinkType::Reference)
                            | Some(LinkType::ReferenceUnknown)
                            | Some(LinkType::Shortcut)
                            | Some(LinkType::ShortcutUnknown) => elements.push(Element::ReferenceImage(raw_text)),
                            Some(LinkType::Collapsed) | Some(LinkType::CollapsedUnknown) => {
                                elements.push(Element::EmptyReferenceImage(raw_text))
                            }
                            _ => elements.push(Element::InlineImage(raw_text)),
                        }
                    } else {
                        match span.link_type {
                            Some(LinkType::Inline) => {
                                if raw_text.starts_with('[') && raw_text.contains("![") {
                                    elements.push(Element::LinkedImage(raw_text));
                                } else {
                                    elements.push(Element::Link(raw_text));
                                }
                            }
                            // `*Unknown` variants are produced when reflow's broken-link
                            // callback resolves a reference whose definition is out of scope.
                            Some(LinkType::Reference) | Some(LinkType::ReferenceUnknown) => {
                                elements.push(Element::ReferenceLink(raw_text))
                            }
                            Some(LinkType::Collapsed) | Some(LinkType::CollapsedUnknown) => {
                                elements.push(Element::EmptyReferenceLink(raw_text))
                            }
                            Some(LinkType::Shortcut) | Some(LinkType::ShortcutUnknown) => {
                                elements.push(Element::ShortcutReference(raw_text))
                            }
                            Some(LinkType::Autolink) | Some(LinkType::Email) => {
                                elements.push(Element::Autolink(raw_text))
                            }
                            _ => elements.push(Element::Link(raw_text)),
                        }
                    }
                    remaining = &remaining[match_end..];
                }
                "wiki_link" => {
                    if let Some(caps) = WIKI_LINK_REGEX.captures(&remaining[pos..match_end]) {
                        let content = caps.get(1).map_or("", |m| m.as_str());
                        elements.push(Element::WikiLink(content.to_string()));
                        remaining = &remaining[match_end..];
                    } else {
                        elements.push(Element::Text("[[".to_string()));
                        remaining = &remaining[2..];
                    }
                }
                "display_math" => {
                    if let Some(caps) = DISPLAY_MATH_REGEX.captures(&remaining[pos..match_end]) {
                        let math = caps.get(1).map_or("", |m| m.as_str());
                        elements.push(Element::DisplayMath(math.to_string()));
                        remaining = &remaining[match_end..];
                    } else {
                        elements.push(Element::Text("$$".to_string()));
                        remaining = &remaining[2..];
                    }
                }
                "inline_math" => {
                    if let Ok(Some(caps)) = dollar_math.inline_math_regex().captures(&remaining[pos..match_end]) {
                        let math = caps.get(1).map_or("", |m| m.as_str());
                        elements.push(Element::InlineMath(math.to_string()));
                        remaining = &remaining[match_end..];
                    } else {
                        elements.push(Element::Text("$".to_string()));
                        remaining = &remaining[1..];
                    }
                }
                "emoji" => {
                    if let Some(caps) = EMOJI_SHORTCODE_REGEX.captures(remaining) {
                        let emoji = caps.get(1).map_or("", |m| m.as_str());
                        elements.push(Element::EmojiShortcode(emoji.to_string()));
                        remaining = &remaining[match_end..];
                    } else {
                        elements.push(Element::Text(":".to_string()));
                        remaining = &remaining[1..];
                    }
                }
                "html_entity" => {
                    // HTML entities are captured whole
                    elements.push(Element::HtmlEntity(remaining[pos..match_end].to_string()));
                    remaining = &remaining[match_end..];
                }
                "hugo_shortcode" => {
                    // Hugo shortcodes are atomic elements - preserve them exactly
                    elements.push(Element::HugoShortcode(remaining[pos..match_end].to_string()));
                    remaining = &remaining[match_end..];
                }
                "html_tag" => {
                    // HTML tags are captured whole
                    elements.push(Element::HtmlTag(remaining[pos..match_end].to_string()));
                    remaining = &remaining[match_end..];
                }
                _ => unreachable!("unknown pattern type: {}", pattern_type),
            }
        } else {
            // Process non-link special characters

            // Add any text before the special character
            if next_special > 0 && next_special < remaining.len() {
                elements.push(Element::Text(remaining[..next_special].to_string()));
                remaining = &remaining[next_special..];
            }

            // Process the special element
            match special_type {
                "pulldown_code" => {
                    let span = next_code_span.unwrap();
                    let span_len = span.end - span.start;
                    let code_raw = &remaining[..span_len];
                    if let Some((content, marker)) = decompose_code_span(code_raw) {
                        elements.push(Element::Code {
                            content: content.to_string(),
                            marker: marker.to_string(),
                        });
                    } else {
                        elements.push(Element::Text(code_raw.to_string()));
                    }
                    remaining = &remaining[span_len..];
                }
                "attr_list" => {
                    elements.push(Element::AttrList(remaining[..attr_list_len].to_string()));
                    remaining = &remaining[attr_list_len..];
                }
                "myst_role" => {
                    elements.push(Element::MystRole(remaining[..myst_role_len].to_string()));
                    remaining = &remaining[myst_role_len..];
                }
                "pulldown_emphasis" => {
                    // Use pre-extracted emphasis/strikethrough span from pulldown-cmark
                    let span = pulldown_emphasis.expect("pulldown_emphasis must be set");
                    let span_len = span.end - span.start;
                    if span.is_strikethrough {
                        elements.push(Element::Strikethrough {
                            content: span.content.clone(),
                            double: span.strikethrough_double,
                        });
                    } else if span.is_strong {
                        elements.push(Element::Bold {
                            content: span.content.clone(),
                            underscore: span.uses_underscore,
                        });
                    } else {
                        elements.push(Element::Italic {
                            content: span.content.clone(),
                            underscore: span.uses_underscore,
                        });
                    }
                    remaining = &remaining[span_len..];
                }
                _ => {
                    // No special elements found, add all remaining text
                    elements.push(Element::Text(remaining.to_string()));
                    break;
                }
            }
        }
    }

    // Merge contiguous text elements to clean up the output.
    let mut merged_elements = Vec::new();
    for el in elements {
        match el {
            Element::Text(s) => {
                if let Some(Element::Text(last_s)) = merged_elements.last_mut() {
                    last_s.push_str(&s);
                } else {
                    merged_elements.push(Element::Text(s));
                }
            }
            other => merged_elements.push(other),
        }
    }
    merged_elements
}

/// The whitespace the source put in front of the element at `idx`, as reflow
/// should re-emit it.
///
/// A span carries no whitespace of its own, so the gap before it lives at the
/// end of the text element preceding it, which the sentence and clause paths
/// trim away as they accumulate. Reading the gap back from the source is what
/// keeps a standalone `-` from being glued onto the span after it: the
/// characters a line happens to end with cannot tell a dash that closes a word
/// from one that stands alone, and the same holds for a bracket or paren.
///
/// A run of breakable whitespace renders as one space and comes back as one.
/// Significant whitespace (a non-breaking or ideographic space) is a character
/// the reader sees, so a gap containing one is carried through exactly as
/// written.
fn source_gap_before(elements: &[Element], idx: usize) -> &str {
    let Some(Element::Text(previous)) = idx.checked_sub(1).map(|prev| &elements[prev]) else {
        return "";
    };

    let gap = &previous[previous.trim_end_matches(char::is_whitespace).len()..];
    if gap.is_empty() {
        ""
    } else if gap.contains(is_significant_whitespace) {
        gap
    } else {
        " "
    }
}

/// Open `gap` before the element about to be appended, unless the line has
/// nothing for it to follow or already ends with whitespace of its own.
fn push_source_gap(current_line: &mut String, gap: &str) {
    if !gap.is_empty() && !current_line.is_empty() && !current_line.ends_with(char::is_whitespace) {
        current_line.push_str(gap);
    }
}

/// True when `text` consists solely of setext-underline or thematic-break
/// characters: a run of `=` or `-` (setext underline, any count, no internal
/// spaces) or 3+ `-`/`*`/`_` optionally separated by spaces (thematic break).
/// A paragraph-continuation line like this converts the previous line into a
/// heading or inserts a horizontal rule.
fn is_setext_or_thematic(text: &str) -> bool {
    let mut marker = 0u8;
    let mut count = 0usize;
    let mut has_space = false;
    for &b in text.as_bytes() {
        match b {
            b' ' | b'\t' => has_space = true,
            b'-' | b'=' | b'*' | b'_' => {
                if marker == 0 {
                    marker = b;
                } else if b != marker {
                    return false;
                }
                count += 1;
            }
            _ => return false,
        }
    }
    match marker {
        b'=' => !has_space,
        b'-' => !has_space || count >= 3,
        b'*' | b'_' => count >= 3,
        _ => false,
    }
}

/// True when `text` reads as a GFM table delimiter row: cells of one or more
/// dashes, each optionally led and ended by a colon, separated by pipes, with
/// a pipe allowed at either end. Under a line with as many cells it makes that
/// line a table header, and a table may interrupt a paragraph. The pipes are
/// optional, so `---:` alone is a one-cell row; a row of bare dashes is not,
/// since the parser reads it as a setext underline or thematic break first.
pub(crate) fn is_table_delimiter_row(text: &str) -> bool {
    let text = text.trim_matches([' ', '\t']);
    // Prose ends this scan at its first word, however long the text is.
    if !text.bytes().all(|b| matches!(b, b'|' | b':' | b'-' | b' ' | b'\t')) || !text.contains(['|', ':']) {
        return false;
    }
    let text = text.strip_prefix('|').unwrap_or(text);
    let text = text.strip_suffix('|').unwrap_or(text);
    text.split('|').all(|cell| {
        let cell = cell.trim_matches([' ', '\t']);
        let cell = cell.strip_prefix(':').unwrap_or(cell);
        let cell = cell.strip_suffix(':').unwrap_or(cell);
        !cell.is_empty() && cell.bytes().all(|b| b == b'-')
    })
}

/// True when `text`, placed at the start of a paragraph-continuation line,
/// would be re-parsed as opening a block construct - a list item (`- `, `* `,
/// `+ `, `1. `, `1) `), blockquote (`>`), ATX heading (`# `, or `#word`, which
/// MD018 turns into one), code fence (3+ backticks or tildes), thematic break, setext underline, footnote or
/// link-reference definition (`[^note]:`, `[label]: url`), table delimiter
/// row (`--- | ---`, `---:`; one led by `|` or `:` is caught by that
/// character), or
/// HTML block (`<div>` and the other block-level tags rumdl's parser
/// recognizes, and the `<!--`, `<?`, `<!X` and `<![CDATA[` openers that no tag
/// name identifies).
/// Reflow must never start a wrapped line with such content: prose that was
/// harmless mid-line becomes real block syntax at line start, silently
/// changing the document's structure (a `- ` clause becomes a nested list
/// item, a `# ` becomes a heading, a `[ref]: url` turns a dangling reference
/// elsewhere in the document into a live link, and so on).
pub(crate) fn starts_block_construct(text: &str) -> bool {
    let text = text.trim_start();
    let bytes = text.as_bytes();
    let Some(&first) = bytes.first() else {
        return false;
    };
    let marker_then_boundary = |len: usize| bytes.len() == len || bytes[len] == b' ' || bytes[len] == b'\t';
    match first {
        // A blockquote marker needs no following space
        b'>' => true,
        b'-' => marker_then_boundary(1) || is_setext_or_thematic(text) || is_table_delimiter_row(text),
        b'*' | b'+' => marker_then_boundary(1) || is_setext_or_thematic(text),
        b'_' | b'=' => is_setext_or_thematic(text),
        // A leading colon opens a definition, and three of them open a fenced div.
        b':' => true,
        b'|' => true,
        b'#' => {
            // 1 to 6 `#`s open an ATX heading, or a heading missing its space
            // that MD018 repairs (`#word` becomes `## word`), so a hashtag or
            // issue reference must not start a line either. Seven or more are
            // prose to every rule.
            let hashes = bytes.iter().take_while(|&&b| b == b'#').count();
            hashes <= 6
        }
        b'`' => bytes.iter().take_while(|&&b| b == b'`').count() >= 3,
        b'~' => bytes.iter().take_while(|&&b| b == b'~').count() >= 3,
        // An ordered list is the one construct here that cannot always
        // interrupt a paragraph: it does so only when it is numbered 1 and its
        // first item has content. `7. item` and a bare `123456.` are prose to
        // the parser, so guarding them would refuse a legal wrap and leave an
        // unfixable long line. Leading zeros still make the number 1 (`01.`),
        // and a marker is at most 9 digits.
        b'0'..=b'9' => {
            let digits = bytes.iter().take_while(|b| b.is_ascii_digit()).count();
            digits <= 9
                && text[..digits].trim_start_matches('0') == "1"
                && bytes.len() > digits + 1
                && (bytes[digits] == b'.' || bytes[digits] == b')')
                && (bytes[digits + 1] == b' ' || bytes[digits + 1] == b'\t')
        }
        // Footnote/link-reference definition: `[label]:` anchored at line
        // start, meaning the label's own closing bracket is immediately
        // followed by a colon ("[ref]: url", "[^1]: note" - but not
        // "[a](b) [ref]:", whose first bracket is an inline link). rumdl's
        // parser recognizes definitions even on paragraph-continuation lines,
        // so hoisting one to line start reclassifies it (and can resolve
        // dangling references elsewhere in the document). A label holds at most
        // 999 characters after any `^`, so its end is searched no further.
        b'[' => {
            // A label cannot close beyond 1001 four-byte characters.
            if memchr::memchr(b']', &bytes[1..bytes.len().min(1 + 1001 * 4)]).is_none() {
                return false;
            }
            let mut escaped = false;
            let mut label_close = None;
            for (i, c) in text.char_indices().skip(1).take(1001) {
                if escaped {
                    escaped = false;
                } else if c == '\\' {
                    escaped = true;
                } else if c == ']' {
                    label_close = Some(i);
                    break;
                }
            }
            label_close.is_some_and(|i| bytes.get(i + 1) == Some(&b':'))
        }
        // Block-level HTML tag per rumdl's parser (shared predicate, so the
        // guard cannot drift from what lint_context classifies as a block), or
        // a comment, processing instruction, declaration or CDATA section.
        b'<' => {
            crate::utils::html_block::parse_html_block_start(text).is_some()
                || crate::utils::html_block::opens_untagged_html_block(text)
        }
        _ => false,
    }
}

/// Whether `text`, for which `starts_block_construct` holds, keeps opening a
/// block however much text is appended to it. A thematic break, setext
/// underline or delimiter row is one only while nothing else follows, and a
/// marker or tag name that ends the text can still grow into another word.
fn block_construct_is_settled(text: &str) -> bool {
    let text = text.trim_start();
    match text.as_bytes() {
        [b'-' | b'*' | b'+', next, ..] => matches!(next, b' ' | b'\t'),
        [b'-' | b'*' | b'+' | b'_' | b'=', ..] => false,
        _ => text.contains([' ', '\t']),
    }
}

/// Whether `line` ends in a backslash that no other backslash escapes, which
/// makes a line ending after it a hard line break.
fn ends_with_unescaped_backslash(line: &str) -> bool {
    line.bytes().rev().take_while(|&b| b == b'\\').count() % 2 == 1
}

/// Whether a token is only punctuation (optionally led by significant
/// whitespace, e.g. French "\u{00A0}:"), which must never start a line.
fn is_trailing_punctuation(word: &str) -> bool {
    !word.is_empty()
        && word
            .chars()
            .all(|c| matches!(c, ',' | '.' | ':' | ';' | '!' | '?' | ')' | ']' | '}') || is_significant_whitespace(c))
}

/// Merge any reflowed continuation line that would open a block construct back
/// into the previous line. This is the safety net behind the per-break-site
/// guards: no matter which emitter produced the lines, a wrapped continuation
/// must never turn prose into a list item, heading, blockquote, code fence, or
/// horizontal rule. The first line keeps its position - it replaces the
/// paragraph's original start, where the source already established the
/// context. The merged line may exceed the configured width; a long line is
/// the correct failure direction, corrupted structure is not.
///
/// A line ending in an unescaped backslash is folded the same way: a backslash
/// before a line ending is a hard line break, so a break written after a
/// literal `\` in the prose would render as a `<br>`.
fn merge_block_construct_continuations(lines: Vec<String>) -> Vec<String> {
    let mut merged: Vec<String> = Vec::with_capacity(lines.len());
    for line in lines {
        merged.push(line);
        // A merge can itself produce an opener: a line holding just `1.` is
        // inert on its own, but absorbing a following `[ref]:` turns it into
        // `1. [ref]:`, a real list item. Keep folding until the tail is inert.
        while merged.len() > 1
            && (starts_block_construct(merged.last().expect("non-empty"))
                || ends_with_unescaped_backslash(&merged[merged.len() - 2]))
        {
            let last = merged.pop().expect("non-empty");
            let prev = merged.last_mut().expect("len > 1");
            prev.push(' ');
            prev.push_str(last.trim_start());
        }
    }
    merged
}

/// Keep a paragraph's first line from opening an HTML block. A complete tag
/// alone on a line opens one (CommonMark start condition 7), and reflow can
/// produce that line by joining a tag the source wrapped between its
/// attributes, so `<img alt="..."` over two lines stops being an image in a
/// paragraph. Only the first line is at risk, since such a block cannot
/// interrupt a paragraph. The next line is folded into it, like a continuation
/// that would open a block; when the tag is the whole paragraph, it is broken
/// again at its last whitespace between attributes instead, or inside a quoted
/// value when that is where all of its whitespace is.
fn keep_first_line_out_of_html_block(mut lines: Vec<String>) -> Vec<String> {
    let Some(first) = lines.first() else {
        return lines;
    };
    if !crate::utils::html_block::opens_tag_line_html_block(first.trim_start()) {
        return lines;
    }
    if lines.len() > 1 {
        let next = lines.remove(1);
        lines[0].push(' ');
        lines[0].push_str(next.trim_start());
        return lines;
    }
    let tag = lines.remove(0);
    let indent = tag.len() - tag.trim_start().len();
    let tag_len = crate::utils::html_block::complete_tag_len(&tag[indent..]).unwrap_or(0);
    let mut quote = None;
    let mut split = None;
    let mut quoted_split = None;
    for (offset, byte) in tag.bytes().enumerate().skip(indent).take(tag_len) {
        let breakable = matches!(byte, b' ' | b'\t') && !starts_block_construct(&tag[offset..]);
        match (quote, byte) {
            (None, b'"' | b'\'') => quote = Some(byte),
            (Some(open), _) if open == byte => quote = None,
            (None, _) if breakable => split = Some(offset),
            (Some(_), _) if breakable => quoted_split = Some(offset),
            _ => {}
        }
    }
    match split.or(quoted_split) {
        Some(offset) => vec![
            tag[..offset].trim_end().to_string(),
            tag[offset..].trim_start().to_string(),
        ],
        None => vec![tag],
    }
}

/// The paragraph's source text as [`reflow_elements_sentence_per_line`]
/// assembles it, together with the byte range each element's own text occupies
/// in it.
///
/// The ranges are what lets a line under construction be a range of the
/// paragraph: a line runs from where an element or a held-back sentence begins
/// to where the last element absorbed into it ends.
fn elements_source_text(elements: &[Element]) -> (String, Vec<(usize, usize)>) {
    let mut text = String::new();
    let mut ranges = Vec::with_capacity(elements.len());
    for (idx, element) in elements.iter().enumerate() {
        let gap = source_gap_before(elements, idx);
        let piece = match element {
            // Text already carries its own spacing from tokenization.
            Element::Text(content) => content.clone(),
            Element::Italic { content, underscore } => {
                wrap_emphasis(content, if *underscore { "_" } else { "*" }, &mut text, gap)
            }
            Element::Bold { content, underscore } => {
                wrap_emphasis(content, if *underscore { "__" } else { "**" }, &mut text, gap)
            }
            Element::Strikethrough { content, double } => {
                wrap_emphasis(content, if *double { "~~" } else { "~" }, &mut text, gap)
            }
            _ => {
                push_source_gap(&mut text, gap);
                element.to_string()
            }
        };
        let start = text.len();
        text.push_str(&piece);
        ranges.push((start, text.len()));
    }
    (text, ranges)
}

/// Reflow elements for sentence-per-line mode
struct ReflowSentences {
    lines: Vec<String>,
    source: String,
}

fn reflow_elements_sentence_per_line(elements: &[Element], options: &ReflowOptions) -> ReflowSentences {
    let abbreviations = get_abbreviations(&options.abbreviations);
    let require_sentence_capital = options.require_sentence_capital;
    let mut lines = Vec::new();

    // The inline structure is read off one parse of the whole paragraph. A line
    // under construction holds the tail of the text, and a parse of that tail
    // alone reads it differently: the runs closing spans that opened in an
    // already emitted sentence have no opener left in it and read as openers,
    // and three backticks at its head open a code fence and swallow the link
    // after them, so the sentence breaks on the wrong side of a run or inside
    // a link.
    let (paragraph_text, piece_ranges) = elements_source_text(elements);
    let paragraph = sentence_structure_with_links(
        &paragraph_text,
        options.defined_references.as_ref(),
        &abbreviations,
        options.sentence_syntax(),
        options.semantic_line_breaks,
    );
    let structure_from = |base: usize| ParagraphStructure {
        text: &paragraph_text,
        structure: &paragraph,
        base,
    };
    // Where the line under construction begins in the paragraph, or `None` for
    // an empty line. The line is a byte range of the paragraph: it begins where
    // an element or a sentence held back from an earlier element begins and
    // runs to the end of the last element absorbed into it, so its bytes are
    // the paragraph's own, the gap in front of an element it absorbs is the gap
    // the source had there, and the structure read off the paragraph applies
    // to it from its start.
    let mut line: Option<usize> = None;
    // The line beginning at `line_start` once the element occupying `piece` is
    // absorbed into it, as its byte range and the structure the paragraph has
    // from that start. A line begins at or in front of the element it absorbs,
    // since everything on it was read from earlier elements. A start past the
    // element is a bug in this loop, so the debug build says so and the
    // release build takes the element on its own, with no structure to split
    // it by, and leaves it whole.
    let absorb = |line_start: usize, (piece_start, piece_end): (usize, usize)| {
        let in_front = line_start <= piece_start;
        debug_assert!(
            in_front,
            "line under construction begins at {line_start}, past the element at {piece_start} of {paragraph_text:?}"
        );
        if in_front {
            (line_start, piece_end, Some(structure_from(line_start)))
        } else {
            (piece_start, piece_end, None)
        }
    };

    for (idx, element) in elements.iter().enumerate() {
        let (line_start, line_end, structure) = absorb(line.unwrap_or(piece_ranges[idx].0), piece_ranges[idx]);
        // Once a held line has entered a protected aside or an attribute list,
        // intervening pieces cannot contain a sentence cut. Read the held bytes
        // again only when the group closes, rather than re-scanning a growing
        // paragraph for every inline code/emphasis element inside the group.
        if line.is_some() && idx > 0 {
            let previous_end = piece_ranges[idx - 1].1;
            let stays_inside = |groups: &[(usize, usize)]| {
                let past = groups.partition_point(|&(start, _)| start < previous_end);
                past > 0 && line_end < groups[past - 1].1
            };
            if stays_inside(&paragraph.parentheticals) || stays_inside(&paragraph.attr_lists) {
                line = Some(line_start);
                continue;
            }
        }
        let combined = &paragraph_text[line_start..line_end];

        // Text and emphasis are absorbed the same way. An emphasis span is
        // rendered back to its source form and then treated as ordinary text,
        // so a sentence boundary inside it breaks the line without closing and
        // reopening the markers: a line break inside a span is whitespace, and
        // whitespace is all a reflow is allowed to change.
        let splits = matches!(
            element,
            Element::Text(_) | Element::Italic { .. } | Element::Bold { .. } | Element::Strikethrough { .. }
        );

        if splits {
            // Use the pre-computed abbreviations set to avoid redundant computation.
            // Without the structure the line is left whole: one range covering it.
            let sentences = match structure {
                Some(structure) => split_into_sentence_ranges(
                    combined,
                    &abbreviations,
                    require_sentence_capital,
                    options.cjk_soft_break,
                    options.defined_references.as_ref(),
                    Some(structure),
                    options.sentence_syntax(),
                ),
                None => trim_range(combined, 0, combined.len()).into_iter().collect(),
            };

            // A bracketed element right after the piece may hold the sentence
            // in front of it open: `Claim ends here. [smith](url) continues.`
            // is one sentence to the splitter, since the link's text starts
            // with a lowercase letter, and so is `Claim ends here. [Smith 2020]`.
            // The splitter decides by reading the sentence with the element
            // appended, so the check counting sentences and this reflow agree
            // on where the line breaks. Every other kind of element closes the
            // sentence in front of it when whitespace a break can replace
            // separates them; one glued to the punctuation (`Done.`x``) is
            // part of the sentence, and a break there would render as a space.
            let glued_to_next = piece_ranges
                .get(idx + 1)
                .is_some_and(|&(next_start, _)| !paragraph_text[..next_start].ends_with(is_breakable_whitespace));
            let next_bracketed = elements
                .get(idx + 1)
                .filter(|next| next.opens_with_bracket())
                .map(|_| piece_ranges[idx + 1]);
            let closes_before_next = |sentence: &str| -> bool {
                let sentence_end = line_start + combined.trim_end_matches(is_breakable_whitespace).len();
                if glued_to_next
                    || inside_group(sentence_end, &paragraph.parentheticals)
                    || inside_group(sentence_end, &paragraph.attr_lists)
                    || text_ends_with_numbered_abbreviation(sentence, &paragraph_text[sentence_end..])
                {
                    return false;
                }
                let Some((next_start, next_end)) = next_bracketed else {
                    return true;
                };
                // Probe the paragraph's own bytes and structure, including an
                // aside or emphasis span that opened before this sentence.
                let probe_start = sentence_end - sentence.len();
                let probe = &paragraph_text[probe_start..next_end];
                let next_str = &paragraph_text[next_start..next_end];
                let probe_sentences = split_into_sentences_with_set(
                    probe,
                    &abbreviations,
                    require_sentence_capital,
                    options.cjk_soft_break,
                    options.defined_references.as_ref(),
                    Some(structure_from(probe_start)),
                    options.sentence_syntax(),
                );
                probe_sentences.last().is_some_and(|last| last == next_str)
            };

            if sentences.len() > 1 {
                // Accumulate rather than emit-and-overwrite: a sentence held
                // back for the next element must absorb what follows it, or the
                // text that follows would reach the output ahead of it. What is
                // held is the text between the two cuts, so the line carried on
                // stays the paragraph's own bytes.
                let mut pending_start = None;
                let last = sentences.len() - 1;
                for (i, &(start, end)) in sentences.iter().enumerate() {
                    let pending = &combined[*pending_start.get_or_insert(start)..end];

                    // The splitter already decided every boundary except the
                    // final one, which is just the leftover tail. Hold a tail
                    // that no punctuation closed, and hold any piece ending in
                    // an abbreviation the splitter broke after regardless.
                    let closed = i < last || (ends_with_sentence_punct(pending) && closes_before_next(pending));
                    if closed && !text_ends_with_abbreviation(pending, &abbreviations) {
                        lines.push(pending.to_string());
                        pending_start = None;
                    }
                }
                line = pending_start.map(|held| line_start + held);
            } else {
                // Single sentence - check if it's complete
                let trimmed = combined.trim_matches(is_breakable_whitespace);

                // If the combined result is only whitespace, don't accumulate it.
                // This prevents leading spaces on subsequent elements when lines
                // are joined with spaces during reflow iteration.
                if trimmed.is_empty() {
                    continue;
                }

                let ends_with_sentence_punct = ends_with_sentence_punct(trimmed);

                if ends_with_sentence_punct
                    && !text_ends_with_abbreviation(trimmed, &abbreviations)
                    && closes_before_next(trimmed)
                {
                    // Complete single sentence - emit it (trimming only
                    // breakable whitespace so edge NBSPs survive)
                    lines.push(combined.trim_matches(is_breakable_whitespace).to_string());
                    line = None;
                } else {
                    // Incomplete sentence - continue accumulating
                    line = Some(line_start);
                }
            }
        } else {
            // Non-text, non-emphasis elements (Code, Links, etc.) join the
            // line without the splitter reading them.
            line = Some(line_start);
        }
    }

    // Add any remaining content.
    //
    // An atomic element (a code span, a link, an autolink) is appended without
    // the splitter ever reading it, on the understanding that a later text
    // element re-splits the line. A trailing one has no later element, so a
    // sentence boundary in front of it is taken here or lost, and a lost one
    // leaves `check` reporting a paragraph that `fmt` will not break.
    if let Some(line_start) = line {
        // The leftover runs from where the line began to the end of the
        // paragraph, and is split with the structure the paragraph has from
        // there.
        let tail = &paragraph_text[line_start..];
        lines.extend(split_into_sentences_with_set(
            tail,
            &abbreviations,
            require_sentence_capital,
            options.cjk_soft_break,
            options.defined_references.as_ref(),
            Some(structure_from(line_start)),
            options.sentence_syntax(),
        ));
    }
    ReflowSentences {
        lines,
        source: paragraph_text,
    }
}

#[derive(Clone)]
struct SentencePackSeparator {
    text: String,
    preserve_inline: bool,
}

struct SentencePackUnit {
    text: String,
    separator_before: SentencePackSeparator,
}

/// Record the source separator between adjacent CJK sentences.
///
/// `cjk-soft-break = "join"` removes only eligible source soft breaks. By the
/// time sentence packing runs, that removed break and an authored no-space
/// boundary both appear as adjacent text, while an authored space remains in
/// the paragraph. Preserve the exact authored separator instead of
/// manufacturing or normalizing spaces between CJK sentences.
///
/// Other sentences are separated by one space, or by two after `.`, `!` or `?`
/// when [`ReflowOptions::sentence_double_space`] is on.
fn sentence_pack_separators(
    paragraph: &ReflowSentences,
    options: &ReflowOptions,
    footnotes: Option<&HashSet<String>>,
) -> Vec<SentencePackSeparator> {
    let sentences = &paragraph.lines;
    let mut separators: Vec<SentencePackSeparator> = sentences
        .windows(2)
        .map(|pair| SentencePackSeparator {
            text: if options.sentence_double_space
                && ends_with_latin_sentence_punctuation(
                    pair[0].trim_end_matches(|c| is_closing_bracket(c) || is_closing_quote(c)),
                ) {
                "  "
            } else {
                " "
            }
            .to_string(),
            preserve_inline: false,
        })
        .collect();
    let has_marked_join =
        options.sentence_double_space && sentences.windows(2).any(|pair| SentenceEmphasis::needs_index(&pair[0]));
    if !has_marked_join && options.cjk_soft_break != CjkSoftBreak::Join {
        return separators;
    }

    let source = &paragraph.source;
    let spacing = has_marked_join.then(|| (std::cell::OnceCell::new(), get_abbreviations(&options.abbreviations)));
    let mut cursor = 0;
    for (idx, pair) in sentences.windows(2).enumerate() {
        let Some(current_offset) = source[cursor..].find(&pair[0]) else {
            continue;
        };
        let current_end = cursor + current_offset + pair[0].len();
        if let Some((emphasis, abbreviations)) = &spacing {
            let index = SentenceEmphasis::for_prefix(&source[..current_end], || {
                emphasis
                    .get_or_init(|| paragraph_sentence_emphasis(source, options.defined_references.as_ref(), footnotes))
            });
            separators[idx].text = if index.latin_join(source, current_end, abbreviations) {
                "  "
            } else {
                " "
            }
            .into();
        }
        let Some(next_offset) = source[current_end..].find(&pair[1]) else {
            cursor = current_end;
            continue;
        };
        let next_start = current_end + next_offset;
        cursor = next_start;

        if options.cjk_soft_break == CjkSoftBreak::Join
            && pair[0].chars().next_back().is_some_and(joins_cjk_soft_break)
            && pair[1].chars().next().is_some_and(joins_cjk_soft_break)
        {
            let text = source[current_end..next_start].to_string();
            separators[idx] = SentencePackSeparator {
                preserve_inline: !text.is_empty(),
                text,
            };
        }
    }
    separators
}

/// Attach source separators before structure-safety merging changes sentence text.
fn sentence_pack_units(
    elements: &[Element],
    options: &ReflowOptions,
    footnotes: Option<&HashSet<String>>,
) -> Vec<SentencePackUnit> {
    let paragraph = reflow_elements_sentence_per_line(elements, options);
    let separators = sentence_pack_separators(&paragraph, options, footnotes);
    let sentences = paragraph.lines;
    let mut units: Vec<SentencePackUnit> = Vec::with_capacity(sentences.len());

    for (idx, text) in sentences.into_iter().enumerate() {
        let separator_before = idx.checked_sub(1).map_or(
            SentencePackSeparator {
                text: String::new(),
                preserve_inline: false,
            },
            |separator| separators[separator].clone(),
        );
        units.push(SentencePackUnit { text, separator_before });

        while units.len() > 1 && starts_block_construct(&units.last().expect("non-empty").text) {
            let last = units.pop().expect("non-empty");
            let previous = &mut units.last_mut().expect("len > 1").text;
            previous.push(' ');
            previous.push_str(last.text.trim_start());
        }
    }
    units
}

/// Group sentences joined by authored CJK whitespace before packing by width.
fn sentence_pack_groups(
    elements: &[Element],
    options: &ReflowOptions,
    footnotes: Option<&HashSet<String>>,
) -> Vec<SentencePackUnit> {
    let units = sentence_pack_units(elements, options, footnotes);
    let mut groups: Vec<SentencePackUnit> = Vec::with_capacity(units.len());

    for unit in units {
        if unit.separator_before.preserve_inline
            && let Some(previous) = groups.last_mut()
        {
            previous.text.push_str(&unit.separator_before.text);
            previous.text.push_str(&unit.text);
            continue;
        }
        groups.push(unit);
    }
    groups
}

/// Pack sentence units only after folding boundaries that would create block syntax.
fn reflow_elements_sentence_pack(
    elements: &[Element],
    options: &ReflowOptions,
    footnotes: Option<&HashSet<String>>,
) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for unit in sentence_pack_groups(elements, options, footnotes) {
        let budget = if lines.len() == 1 {
            options.first_line_length.unwrap_or(options.line_length)
        } else {
            options.line_length
        };
        if let Some(current) = lines.last_mut() {
            let previous_len = current.len();
            current.push_str(&unit.separator_before.text);
            current.push_str(&unit.text);
            if budget == 0 || budget == usize::MAX || line_width(current, options) <= budget {
                continue;
            }
            current.truncate(previous_len);
        }
        lines.push(unit.text);
    }
    lines
}

/// Restore an emphasis span to its source form, opening the gap the source had
/// in front of it. Unlike text elements, a span carries no surrounding
/// whitespace of its own.
fn wrap_emphasis(content: &str, marker: &str, current_line: &mut String, gap: &str) -> String {
    push_source_gap(current_line, gap);
    format!("{marker}{content}{marker}")
}

/// English break-words used for semantic line break splitting.
/// These are conjunctions and relative pronouns where a line break
/// reads naturally.
const BREAK_WORDS: &[&str] = &[
    "and",
    "or",
    "but",
    "nor",
    "yet",
    "so",
    "for",
    "which",
    "that",
    "because",
    "when",
    "if",
    "while",
    "where",
    "although",
    "though",
    "unless",
    "since",
    "after",
    "before",
    "until",
    "as",
    "once",
    "whether",
    "however",
    "therefore",
    "moreover",
    "furthermore",
    "nevertheless",
    "whereas",
];

/// Check if a character is clause punctuation for semantic line breaks
fn is_clause_punctuation(c: char) -> bool {
    matches!(c, ',' | ';' | ':' | '\u{2014}' | '、')
}

/// Whether the clause-punctuation char `c`, with `tail` after it, is a
/// legitimate break point.
///
/// Most clause boundaries are followed by breakable whitespace (or end the
/// text). Two reasons, and they agree: `,;:` with no following space sit
/// *inside* a token (`16:9`, `key:value`, a MyST role like `{cite:p}`), and a
/// line break renders as a space, so breaking where the source has none inserts
/// one. That holds for the em dash too: `cost—benefit` renders as one word,
/// `cost—\nbenefit` as two. Significant whitespace is not a boundary either: a
/// non-breaking space exists to forbid the break, and any other is content, so
/// the scan keeps looking for an earlier one.
fn clause_break_allowed_after(c: char, tail: &str, cjk_soft_break: CjkSoftBreak) -> bool {
    let Some(next) = tail.chars().next() else {
        return true;
    };
    let has_space = is_breakable_whitespace(next);
    if c != '、' || cjk_soft_break != CjkSoftBreak::Join {
        return has_space;
    }

    // The soft break must render with the same spacing as the original.
    tail.chars()
        .find(|&c| !is_breakable_whitespace(c))
        .is_some_and(|c| has_space != joins_cjk_soft_break(c))
}

/// Whether the parenthesis at `pos` can open or close an aside. One inside an
/// inline element is that element's own, and a backslash-escaped one is
/// ordinary text.
fn delimits_aside(text: &str, pos: usize, spans: &[ElementSpan]) -> bool {
    !is_inside_element(pos, spans) && !ends_with_unescaped_backslash(&text[..pos])
}

/// Every balanced group of more than one word outside the inline elements,
/// nested ones included, ordered by where it opens.
fn parenthetical_groups(text: &str, spans: &[ElementSpan]) -> Vec<std::ops::Range<usize>> {
    let mut groups = Vec::new();
    let mut openers = Vec::new();
    let mut last_space = 0;
    for (pos, ch) in text.match_indices(['(', ')', ' ']) {
        if ch == " " {
            last_space = pos;
        } else if !delimits_aside(text, pos, spans) {
            continue;
        } else if ch == "(" {
            openers.push(pos);
        } else if let Some(start) = openers.pop()
            && last_space > start
        {
            groups.push(start..pos + 1);
        }
    }
    groups.sort_unstable_by_key(|group| group.start);
    groups
}

/// The outermost of the `groups` that open at or after `start`. A split inside
/// an oversized group leaves the groups nested in its rest as the outermost.
fn outermost_groups(
    groups: &[std::ops::Range<usize>],
    mut start: usize,
) -> impl Iterator<Item = std::ops::Range<usize>> + '_ {
    std::iter::from_fn(move || {
        let group = groups.get(groups.partition_point(|group| group.start < start))?;
        start = group.end;
        Some(group.clone())
    })
}

/// End of the text attached to `pos`: the next breakable whitespace. Whitespace
/// inside an inline element is that element's own content, so a boundary landing
/// there is no boundary at all and the scan resumes past the element.
fn attached_end(text: &str, pos: usize, element_spans: &[ElementSpan]) -> usize {
    let mut end = pos;
    loop {
        end += text[end..].find(is_breakable_whitespace).unwrap_or(text.len() - end);
        match element_containing(end, element_spans) {
            Some(span) => end = span.end,
            None => return end,
        }
    }
}

/// Start of the text attached to `pos`, on the same terms as [`attached_end`].
fn attached_start(text: &str, pos: usize, element_spans: &[ElementSpan]) -> usize {
    let mut start = pos;
    loop {
        start = text[..start].trim_end_matches(|c| !is_breakable_whitespace(c)).len();
        match element_containing(start, element_spans) {
            Some(span) => start = span.start,
            None => return start,
        }
    }
}

/// Isolate the parenthetical `text` starts with, when it is one of `asides`, so
/// that the rest starts the next line. This handles lines produced by a prior
/// split that placed a `(` at the very beginning.
fn split_after_leading_parenthetical<'a>(
    text: &'a str,
    line_length: usize,
    asides: &[std::ops::Range<usize>],
    element_spans: &[ElementSpan],
    length_mode: ReflowLengthMode,
) -> Option<(&'a str, &'a str)> {
    let group = asides.first().filter(|group| group.start == 0)?;
    // Whatever follows the closing ')' up to the next breakable whitespace
    // belongs to the parenthetical: a break there would render as a space the
    // text does not have, and it would orphan the punctuation (`).`, `),`,
    // `)"`) at the head of the continuation line.
    let first_end = attached_end(text, group.end, element_spans);
    let first = &text[..first_end];
    let rest = text[first_end..].trim_start();
    (measure(first, 0, element_spans, length_mode).fits(line_length) && !rest.is_empty()).then_some((first, rest))
}

/// Split just before the rightmost of `asides` whose preceding text fits within
/// `[min_first_len, line_length]`, so the parenthetical begins the next line.
/// A candidate `accepts` turns down leaves the ones before it in play.
fn split_before_parenthetical<'a>(
    text: &'a str,
    line_length: usize,
    asides: &[std::ops::Range<usize>],
    element_spans: &[ElementSpan],
    length_mode: ReflowLengthMode,
    accepts: impl Fn(&str, &str) -> bool,
) -> Option<(&'a str, &'a str)> {
    let min_first_len = ((line_length as f64) * MIN_SPLIT_RATIO) as usize;
    let mut best = None;
    for group in asides {
        // Splitting a call such as f(a b) would introduce a space.
        let first = text[..group.start].trim_end_matches(is_breakable_whitespace);
        if first.is_empty() || first.len() == group.start {
            continue;
        }
        if !range_fits(text, 0..first.len(), line_length, element_spans, length_mode) {
            break;
        }
        let rest = &text[group.start..];
        if measure(first, 0, element_spans, length_mode).effective() >= min_first_len && accepts(first, rest) {
            best = Some((first, rest));
        }
    }
    best
}

/// An aside with the text attached to either side of it, when that fits a line.
fn fitting_unit(
    text: &str,
    aside: &std::ops::Range<usize>,
    line_length: usize,
    element_spans: &[ElementSpan],
    length_mode: ReflowLengthMode,
) -> Option<std::ops::Range<usize>> {
    let start = attached_start(text, aside.start, element_spans);
    let end = attached_end(text, aside.end, element_spans);
    range_fits(text, start..end, line_length, element_spans, length_mode).then_some(start..end)
}

/// Split at the last breakable whitespace that keeps the first part within
/// `line_length` and lies outside every one of `groups` that fits a line. A
/// candidate `accepts` turns down leaves the ones before it in play.
fn split_at_last_space<'a>(
    text: &'a str,
    line_length: usize,
    groups: impl Iterator<Item = std::ops::Range<usize>>,
    element_spans: &[ElementSpan],
    length_mode: ReflowLengthMode,
    accepts: impl Fn(&str, &str) -> bool,
) -> Option<(&'a str, &'a str)> {
    let mut groups = groups.peekable();
    // In a plain byte-counted prefix all whitespace up to the limit is
    // within budget. Search from the preferred end, including a space at the limit.
    if length_mode == ReflowLengthMode::Bytes
        && element_spans.first().is_none_or(|span| span.start > line_length)
        && groups.peek().is_none_or(|group| group.start > line_length)
    {
        let end = text.floor_char_boundary(line_length.saturating_add(1));
        for (pos, _) in text[..end].rmatch_indices(is_breakable_whitespace) {
            let first = &text[..pos];
            if first.is_empty() || first.ends_with(is_breakable_whitespace) {
                continue;
            }
            let rest = text[pos..].trim_start_matches(is_breakable_whitespace);
            if !rest.is_empty() && accepts(first, rest) {
                return Some((first, rest));
            }
        }
        return None;
    }
    let mut best = None;
    let mut whole: Vec<std::ops::Range<usize>> = Vec::new();
    for (pos, _) in text.match_indices(is_breakable_whitespace) {
        let first = &text[..pos];
        // One candidate per run of whitespace, where the run begins.
        if first.is_empty() || first.ends_with(is_breakable_whitespace) || is_inside_element(pos, element_spans) {
            continue;
        }
        if !measure(first, 0, element_spans, length_mode).fits(line_length) {
            break;
        }
        let rest = text[pos..].trim_start_matches(is_breakable_whitespace);
        while let Some(group) = groups.next_if(|group| group.start < pos) {
            if fitting_unit(text, &group, line_length, element_spans, length_mode).is_some() {
                whole.push(group);
            }
        }
        let cuts_aside = whole.iter().any(|group| group.contains(&pos));
        if !rest.is_empty() && !cuts_aside && accepts(first, rest) {
            best = Some((first, rest));
        }
    }
    best
}

/// A non-Text element's byte span in a flat text representation, with the
/// columns each of the checker's exemptions forgives it.
///
/// The offsets exist so a split position can be kept out of an element; the
/// savings exist so a substring can be measured the way the checker measures it.
/// Both are computed from the same walk over the same elements, which is what
/// keeps them consistent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ElementSpan {
    start: usize,
    end: usize,
    full: usize,
    /// Columns the link/image URL exemption forgives, zero when it is off or
    /// does not apply to this element.
    link_saving: usize,
    /// Columns the code-span exemption forgives, on the same terms.
    code_saving: usize,
    /// Whether this element is hard atomic (cannot be broken even as fallback)
    is_hard: bool,
}

impl ElementSpan {
    /// A span covering `len` bytes from `start`, for an element whose full
    /// width is `full` and whose exempt widths are `width`.
    fn new(start: usize, len: usize, full: usize, width: LineWidth, is_hard: bool) -> Self {
        Self {
            start,
            end: start + len,
            full,
            link_saving: full - width.link_exempt,
            code_saving: full - width.code_exempt,
            is_hard,
        }
    }

    fn contains(&self, pos: usize) -> bool {
        pos > self.start && pos < self.end
    }

    fn exempt_width(&self) -> LineWidth {
        LineWidth {
            link_exempt: self.full - self.link_saving,
            code_exempt: self.full - self.code_saving,
        }
    }
}

/// The wrappable text of a link or image element, with the source around it:
/// `(prefix, inner, suffix)` where `prefix` is `[` or `![`, `inner` the
/// bracketed text, and `suffix` everything from the closing `]` on. `None`
/// when the element's text may not wrap: the option is off, or the element
/// has no prose text to wrap (a linked image's "text" is an image).
fn link_text_parts(element: &Element, break_link_text: bool) -> Option<(&str, &str, &str)> {
    if !break_link_text {
        return None;
    }
    let (raw, open) = match element {
        Element::Link(raw)
        | Element::ReferenceLink(raw)
        | Element::EmptyReferenceLink(raw)
        | Element::ShortcutReference(raw) => (raw.as_str(), 0),
        Element::InlineImage(raw) | Element::ReferenceImage(raw) | Element::EmptyReferenceImage(raw) => {
            (raw.as_str(), 1)
        }
        _ => return None,
    };
    let inner = bracketed_text(raw, open)?;
    Some((&raw[..=open], inner, &raw[open + 1 + inner.len()..]))
}

/// Whether an element's span is hard atomic: even the fallback pass that
/// relaxes soft spans may not break inside it. An emphasis span is soft
/// unless it nests a construct whose whitespace is not prose (a code span,
/// link, HTML tag, math or attr list). A link or image whose text may wrap
/// (see [`ReflowOptions::break_link_text`]) is soft on the same terms, and
/// additionally only when its suffix holds no whitespace: a break inside a
/// title or a spaced destination would rewrite the link.
fn element_is_hard(element: &Element, break_link_text: bool) -> bool {
    match element {
        Element::Bold { content, .. } | Element::Italic { content, .. } | Element::Strikethrough { content, .. } => {
            content.contains(['[', '`', '<', '$', '{'])
        }
        _ => match link_text_parts(element, break_link_text) {
            Some((_, inner, suffix)) => {
                inner.contains(['[', '`', '<', '$', '{']) || suffix.chars().any(char::is_whitespace)
            }
            None => true,
        },
    }
}

/// Compute element spans for a flat text representation of elements.
///
/// The offsets are byte positions, so they are always measured in
/// [`ReflowLengthMode::Bytes`] regardless of how lines are measured; only the
/// savings depend on `mode` and the active exemptions.
fn compute_element_spans(
    elements: &[Element],
    mode: ReflowLengthMode,
    exemptions: LengthExemptions,
    break_link_text: bool,
) -> Vec<ElementSpan> {
    let mut spans = Vec::new();
    let mut offset = 0;
    for element in elements {
        let len = element.display_len(ReflowLengthMode::Bytes);
        if !matches!(element, Element::Text(_)) {
            let full = element.display_len(mode);
            let width = element.exempt_width(mode, exemptions);
            spans.push(ElementSpan::new(
                offset,
                len,
                full,
                width,
                element_is_hard(element, break_link_text),
            ));
        }
        offset += len;
    }
    spans
}

/// Width of `text`, which sits at `[offset, offset + text.len())` of the line the
/// spans were computed for, under each exemption separately.
///
/// Only elements lying wholly inside the range are discounted. A split never
/// lands inside an element, so a partially covered element means the caller is
/// measuring something that is not a candidate line, and charging it in full is
/// the safe reading.
fn measure(text: &str, offset: usize, spans: &[ElementSpan], mode: ReflowLengthMode) -> LineWidth {
    let full = display_len(text, mode);
    let end = offset + text.len();
    let mut width = LineWidth::plain(full);
    let first = spans.partition_point(|span| span.start < offset);
    for span in spans[first..].iter().take_while(|span| span.end <= end) {
        width.link_exempt -= span.link_saving;
        width.code_exempt -= span.code_saving;
    }
    width
}

/// Whether `text[range]` fits `line_length`, measuring little more than a line of
/// it.
fn range_fits(
    text: &str,
    range: std::ops::Range<usize>,
    line_length: usize,
    spans: &[ElementSpan],
    mode: ReflowLengthMode,
) -> bool {
    overlong_prefix_end(text, range, line_length, spans, mode).is_none()
}

/// Where a prefix of `text[range]` too wide for `line_length` ends, or `None`
/// when the range fits. Whitespace outside the elements separates widths that
/// simply add up, so a prefix that ends there and is already too wide settles
/// the answer for the whole range.
fn overlong_prefix_end(
    text: &str,
    range: std::ops::Range<usize>,
    line_length: usize,
    spans: &[ElementSpan],
    mode: ReflowLengthMode,
) -> Option<usize> {
    let mut len = line_length;
    loop {
        let mut end = range.start.saturating_add(len).min(range.end);
        while !text.is_char_boundary(end) {
            end += 1;
        }
        end = attached_end(text, end, spans).min(range.end);
        if !measure(&text[range.start..end], range.start, spans, mode).fits(line_length) {
            return Some(end);
        }
        if end == range.end {
            return None;
        }
        len = (end - range.start).saturating_mul(2);
    }
}

/// Width of a standalone line under each exemption.
///
/// Callers that already hold the line's element spans should use [`measure`];
/// this is for the sites that see only the finished line and so have to parse it.
fn line_width_components(line: &str, options: &ReflowOptions) -> LineWidth {
    let raw = display_len(line, options.length_mode);
    if !options.length_exemptions.any() {
        return LineWidth::plain(raw);
    }
    let elements = parse_markdown_elements_inner(
        line,
        options.attr_lists,
        options.myst_roles,
        options.defined_references.as_ref(),
        options.dollar_math,
    );
    let spans = compute_element_spans(
        &elements,
        options.length_mode,
        options.length_exemptions,
        options.break_link_text,
    );
    measure(line, 0, &spans, options.length_mode)
}

/// Width of a standalone line as the checker measures it.
fn line_width(line: &str, options: &ReflowOptions) -> usize {
    line_width_components(line, options).effective()
}

/// Whether a standalone line fits the budget as the checker measures it.
///
/// A saving is never negative, so the exempt width never exceeds the raw width:
/// a line that already fits as written fits under any exemption too, and needs
/// no parse. That keeps the parse off the path most lines take.
fn line_fits(line: &str, options: &ReflowOptions) -> bool {
    display_len(line, options.length_mode) <= options.line_length || line_width(line, options) <= options.line_length
}

/// The non-Text element span that strictly contains `pos`, if any.
/// Flat element spans are sorted and non-overlapping; searching every span for
/// each character would make long parenthetical scans quadratic.
fn element_containing(pos: usize, spans: &[ElementSpan]) -> Option<ElementSpan> {
    let past = spans.partition_point(|span| span.start < pos);
    past.checked_sub(1)
        .map(|index| spans[index])
        .filter(|span| span.contains(pos))
}

/// Check if a byte position falls inside any non-Text element span
fn is_inside_element(pos: usize, spans: &[ElementSpan]) -> bool {
    element_containing(pos, spans).is_some()
}

/// Minimum fraction of line_length that the first part of a split must occupy.
/// Prevents awkwardly short first lines like "A," or "Note:" on their own.
const MIN_SPLIT_RATIO: f64 = 0.3;

/// Split a line at the latest clause punctuation that keeps the first part
/// within `line_length`. Returns None if no valid split point exists or if
/// the split would create an unreasonably short first line. A candidate
/// `accepts` turns down leaves the ones before it in play.
fn split_at_clause_punctuation<'a>(
    text: &'a str,
    line_length: usize,
    groups: impl Iterator<Item = std::ops::Range<usize>>,
    element_spans: &[ElementSpan],
    length_mode: ReflowLengthMode,
    cjk_soft_break: CjkSoftBreak,
    accepts: impl Fn(&str, &str) -> bool,
) -> Option<(&'a str, &'a str)> {
    let min_first_len = ((line_length as f64) * MIN_SPLIT_RATIO) as usize;

    // Find the byte where accumulated display width exceeds line_length.
    // An element the checker discounts is charged its reduced width and stepped
    // over whole, so the search window reaches as far as the exempt measure of a
    // prefix allows; scanning char by char through a discounted URL would stop
    // short of break points that are legal under it.
    // A plain byte-counted prefix has no discounted elements. Round down
    // when the budget would split a multibyte character.
    let mut search_end = if length_mode == ReflowLengthMode::Bytes
        && element_spans.first().is_none_or(|span| span.start >= line_length)
    {
        text.floor_char_boundary(line_length)
    } else {
        0
    };
    let mut width_acc = LineWidth::plain(search_end);
    while let Some(c) = text[search_end..].chars().next() {
        let element = element_spans
            .get(element_spans.partition_point(|span| span.start < search_end))
            .filter(|span| span.start == search_end);
        let end = element.map_or(search_end + c.len_utf8(), |span| span.end);
        let width = measure(&text[search_end..end], search_end, element_spans, length_mode);
        if !(width_acc + width).fits(line_length) {
            break;
        }
        width_acc += width;
        search_end = end;
    }

    // An aside that opens inside the window and closes beyond it is invisible to
    // the depth count below. Where the line can break before it instead, its own
    // punctuation is no split point. Otherwise that goes for one nested in it.
    let mut open_groups = groups
        .take_while(|group| group.start <= search_end)
        .filter(|group| group.contains(&search_end));
    if let Some(group) = open_groups.next() {
        let before = text[..group.start].trim_end_matches(is_breakable_whitespace);
        let breaks_before =
            before.len() < group.start && measure(before, 0, element_spans, length_mode).effective() >= min_first_len;
        let start = fitting_unit(text, &group, line_length, element_spans, length_mode)
            .map(|unit| unit.start)
            .or(breaks_before.then_some(group.start))
            .or_else(|| {
                open_groups
                    .find_map(|group| fitting_unit(text, &group, line_length, element_spans, length_mode))
                    .map(|unit| unit.start)
            });
        if let Some(start) = start {
            search_end = start;
        }
    }

    // Scan backwards tracking parenthesis depth to skip clause punctuation
    // inside plain-text parenthetical groups.  Scanning right-to-left means
    // ')' opens a depth level and '(' closes it.  Parens that belong to a
    // markdown element are excluded using the char's start byte (not byte-after)
    // so that closing element delimiters at the span boundary are correctly
    // treated as part of the element.
    // An opener whose closer lies beyond the window has nothing to close here.
    let mut paren_depth = 0usize;
    for (byte_start, c) in text[..search_end].char_indices().rev() {
        let byte_after = byte_start + c.len_utf8();
        if matches!(c, '(' | ')') && delimits_aside(text, byte_start, element_spans) {
            paren_depth = if c == ')' {
                paren_depth + 1
            } else {
                paren_depth.saturating_sub(1)
            };
        }

        if paren_depth == 0
            && is_clause_punctuation(c)
            && clause_break_allowed_after(c, &text[byte_after..], cjk_soft_break)
            && !is_inside_element(byte_after, element_spans)
        {
            // Every earlier candidate would leave an even shorter first line.
            let first = &text[..byte_after];
            if measure(first, 0, element_spans, length_mode).effective() < min_first_len {
                return None;
            }

            // At an unspaced ideographic comma, the scan requires Join and a next
            // character that the renderer joins across the line break.
            let tail = &text[byte_after..];
            let rest = tail.trim_start();
            if !rest.is_empty()
                && ((c == '、' && rest.len() == tail.len()) || replaces_whitespace(text, first, rest, element_spans))
                && accepts(first, rest)
            {
                return Some((first, rest));
            }
        }
    }
    None
}

/// Whether `word` is a built-in or configured break-word, ignoring case.
fn is_break_word(word: &str, custom_break_words: &[String]) -> bool {
    BREAK_WORDS.iter().any(|default| word.eq_ignore_ascii_case(default))
        || custom_break_words
            .iter()
            .any(|custom| unicase::UniCase::new(word) == unicase::UniCase::new(custom.as_str()))
}

/// Split a line before the latest break-word that keeps the first part
/// within `line_length`. Returns None if no valid split point exists or if
/// the split would create an unreasonably short first line. A candidate
/// `accepts` turns down leaves the ones before it in play.
fn split_at_break_word<'a>(
    text: &'a str,
    line_length: usize,
    element_spans: &[ElementSpan],
    length_mode: ReflowLengthMode,
    custom_break_words: &[String],
    accepts: impl Fn(&str, &str) -> bool,
) -> Option<(&'a str, &'a str)> {
    let min_first_len = ((line_length as f64) * MIN_SPLIT_RATIO) as usize;
    let mut best_split = None;

    // Depth of the plain-text parentheses up to and including the byte before
    // `scanned`, so break-words inside a parenthetical can be skipped.
    let mut paren_depth = 0usize;
    let mut scanned = 0usize;

    // Keep offsets in the original text. Lowercasing an entire Unicode string
    // can change its byte length, making offsets into that copy unsafe here.
    let mut offset = 0;
    for token in text.split_inclusive(' ') {
        let Some(word) = token.strip_suffix(' ') else {
            break;
        };
        let position = offset;
        offset += token.len();
        if word.is_empty() || is_inside_element(position, element_spans) {
            continue;
        }
        let first_part = text[..position].trim_end();
        let first_part_len = measure(first_part, 0, element_spans, length_mode).effective();
        if first_part_len > line_length {
            break;
        }
        if !is_break_word(word, custom_break_words) {
            continue;
        }
        // A custom break-word can open with a parenthesis of its own.
        let word_start = position + word.chars().next().map_or(0, char::len_utf8);
        for (byte, paren) in text[scanned..word_start].match_indices(['(', ')']) {
            if !delimits_aside(text, scanned + byte, element_spans) {
                continue;
            }
            paren_depth = if paren == "(" {
                paren_depth + 1
            } else {
                paren_depth.saturating_sub(1)
            };
        }
        scanned = word_start;
        let inside_paren = paren_depth > 0;
        if first_part_len >= min_first_len && !inside_paren && accepts(first_part, &text[position..]) {
            // Positions arrive in source order, so the last valid one wins.
            best_split = Some(position);
        }
    }

    let byte_start = best_split?;

    let first = text[..byte_start].trim_end();
    let rest = &text[byte_start..];

    if first.is_empty() || rest.trim().is_empty() {
        return None;
    }

    Some((first, rest))
}

/// Whether a proposed split takes the place of whitespace that `text` already has.
///
/// `first` is a prefix of `text` with its trailing whitespace removed and `rest`
/// a suffix with its leading whitespace removed, so the bytes between them are
/// exactly what the split consumed. That gap must be non-empty and hold nothing
/// but breakable whitespace the paragraph owns: the newline replacing it renders
/// as a single space, so an empty gap inserts a word boundary the author did not
/// write, and a gap holding anything else drops content. Whitespace inside an
/// inline element belongs to that element, where it is literal (a code span) or
/// structural (a link destination), never a place a line may break.
fn replaces_whitespace(text: &str, first: &str, rest: &str, element_spans: &[ElementSpan]) -> bool {
    let gap_end = text.len() - rest.len();
    gap_end > first.len()
        && text[first.len()..gap_end].chars().all(is_breakable_whitespace)
        && element_spans
            .get(element_spans.partition_point(|span| span.end <= first.len()))
            .is_none_or(|span| span.start >= gap_end)
}

/// Moving words or indentation before a trailing tab can change its
/// expansion, creating or removing a hard break or altering inline text.
pub(crate) fn tab_sensitive_break(ctx: &crate::lint_context::LintContext, idx: usize) -> bool {
    if !ctx.flavor.is_pandoc_compatible() && ctx.flavor != crate::config::MarkdownFlavor::MkDocs {
        return false;
    }
    let lines = ctx.raw_lines();
    let line = lines[idx].trim_end_matches('\r');
    let text = line.trim_end_matches([' ', '\t']);
    !text.is_empty()
        && line[text.len()..].contains('\t')
        && lines
            .get(idx + 1)
            .is_some_and(|next| !next.trim_matches([' ', '\t', '\r']).is_empty())
}

/// Require words, ordinary punctuation and no hard breaks.
/// Every word can end up at the start of a line, so exclude potential
/// list markers anywhere, including letter and Roman numeral markers
/// accepted by Pandoc.
pub(crate) fn is_plain_prose_line(line: &str) -> bool {
    !line.ends_with("  ")
        && line.split([' ', '\t']).filter(|word| !word.is_empty()).all(|word| {
            if word.bytes().all(|byte| byte.is_ascii_alphanumeric()) {
                return true;
            }
            let stem = word.strip_suffix([',', ';', ':', '.', '!', '?']).unwrap_or(word);
            if word.ends_with('.')
                && (stem.chars().count() == 1
                    || stem.chars().all(char::is_numeric)
                    || stem.bytes().all(|b| b"ivxlcdmIVXLCDM".contains(&b)))
            {
                return false;
            }
            stem.split(['-', '\'', '’'])
                .all(|part| !part.is_empty() && part.chars().all(char::is_alphanumeric))
        })
}

/// A literal tab in markup expands at its source column. The punctuation
/// identifying a multiline construct can be on a different line from the tab.
pub(crate) fn has_literal_tab<'a>(
    ctx: &crate::lint_context::LintContext,
    mut lines: impl Iterator<Item = &'a str> + Clone,
) -> bool {
    (ctx.flavor.is_pandoc_compatible() || ctx.flavor == crate::config::MarkdownFlavor::MkDocs)
        && lines
            .clone()
            .any(|line| line.trim_matches([' ', '\t', '\r']).contains('\t'))
        && !lines.all(is_plain_prose_line)
}

/// One paragraph decision for the diagnostic, editor edit and formatter.
pub(crate) struct PlainLayout {
    pub(crate) lines: Vec<String>,
    pub(crate) sentence_count: usize,
}

/// Default abbreviations from Pandoc 3.13 (pandoc --print-default-data-file=abbreviations).
/// Unlike the sentence detector, the renderer matches case exactly. It
/// makes a following space nonbreaking, but leaves a soft newline breakable.
pub(crate) fn pandoc_abbreviation(word: &str) -> bool {
    const ABBREVIATIONS: &[&str] = &[
        "e.g.", "i.e.", "M.A.", "M.D.", "n.b.", "Ph.D.", "q.v.", "s.v.", "s.vv.", "c.", "d.", "f.", "n.", "p.", "aet.",
        "aetat.", "al.", "Apr.", "Aug.", "bk.", "Bros.", "Capt.", "cf.", "ch.", "chap.", "chs.", "Co.", "col.",
        "Corp.", "cp.", "Dec.", "Dr.", "ed.", "eds.", "esp.", "fasc.", "Feb.", "ff.", "fig.", "fl.", "fol.", "fols.",
        "Fr.", "Gen.", "Gov.", "Hon.", "ill.", "Inc.", "incl.", "Jan.", "Jr.", "Jul.", "Jun.", "Ltd.", "Mar.", "Mr.",
        "Mrs.", "Ms.", "nn.", "No.", "Nov.", "Oct.", "pp.", "Pres.", "Prof.", "pt.", "Rep.", "Rev.", "saec.", "sec.",
        "Sen.", "Sep.", "Sept.", "Sgt.", "Sr.", "St.", "univ.", "viz.", "vol.", "vs.",
    ];
    // Pandoc treats combining marks, hyphens and apostrophes as boundaries.
    // Rust's is_alphanumeric also accepts some combining marks.
    static LAST_WORD: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"[\p{L}\p{N}]+(?:\.[\p{L}\p{N}]+)*\.\z").unwrap());
    word.ends_with('.')
        && LAST_WORD
            .find(word)
            .is_some_and(|last| ABBREVIATIONS.contains(&last.as_str()))
}

/// Pandoc treats the space after an abbreviation as nonbreaking. Compare
/// occurrences in order, including a space just before a physical newline.
pub(crate) fn preserves_pandoc_abbreviations(source: &str, replacement: &str) -> bool {
    fn gaps(text: &str) -> impl Iterator<Item = (bool, bool)> + '_ {
        text.lines().flat_map(|line| {
            let mut words = line.split([' ', '\t']).filter(|word| !word.is_empty()).peekable();
            std::iter::from_fn(move || {
                words.find(|word| pandoc_abbreviation(word))?;
                let at_end = words.peek().is_none();
                Some((!at_end || line.ends_with([' ', '\t']), at_end))
            })
        })
    }
    gaps(source).eq(gaps(replacement))
}

/// Does a hard-break segment contain a double gap that sentence
/// spacing would collapse? Preserve ambiguous source spacing there.
pub(crate) fn has_ambiguous_gap(text: &str, options: &ReflowOptions) -> bool {
    if !options.sentence_double_space || !text.contains("  ") {
        return false;
    }
    let abbreviations = get_abbreviations(&options.abbreviations);
    let emphasis = SentenceEmphasis::default();
    let mut offset = 0;
    for (word, gap) in split_breakable_words_with_gaps(text) {
        if gap.len() >= 2 && !emphasis.allows_double_space(text, offset, &abbreviations) {
            return true;
        }
        offset += gap.len() + word.len();
    }
    false
}

/// Multiword abbreviations defined in the current MkDocs document.
/// Layout sees normalized spaces. Validation compares the exact
/// spelling, including soft breaks that form part of a name.
pub(crate) struct MkDocsPhrases {
    exact: aho_corasick::AhoCorasick,
    projected: Option<aho_corasick::AhoCorasick>,
}

impl MkDocsPhrases {
    pub(crate) fn new(names: &std::collections::HashSet<String>) -> Result<Self, aho_corasick::BuildError> {
        let exact = aho_corasick::AhoCorasick::new(names)?;
        let projected = names
            .iter()
            .any(|name| name.contains('\n'))
            .then(|| aho_corasick::AhoCorasick::new(names.iter().map(|name| name.replace('\n', " "))))
            .transpose()?;
        Ok(Self { exact, projected })
    }

    fn matches<'a>(
        matcher: &'a aho_corasick::AhoCorasick,
        text: &'a str,
    ) -> impl Iterator<Item = aho_corasick::Match> + 'a {
        // Python-Markdown uses a word boundary at each end, even
        // when a name begins or ends with punctuation.
        // Python counts letters, numbers and the underscore. Rust's
        // Alphabetic property also includes some combining marks.
        fn word(c: char) -> bool {
            if c.is_ascii() {
                return c == '_' || c.is_ascii_alphanumeric();
            }
            static LETTER_OR_NUMBER: LazyLock<regex::Regex> =
                LazyLock::new(|| regex::Regex::new(r"[\p{L}\p{N}]").unwrap());
            LETTER_OR_NUMBER.is_match(c.encode_utf8(&mut [0; 4]))
        }
        let boundary =
            move |at| text[..at].chars().next_back().is_some_and(word) != text[at..].chars().next().is_some_and(word);
        matcher
            .find_overlapping_iter(text)
            .filter(move |m| boundary(m.start()) && boundary(m.end()))
    }

    /// Compare identities and positions in the non-whitespace stream.
    /// Counting occurrences alone misses a switch to an overlapping name.
    pub(crate) fn preserves(&self, before: &str, after: &str) -> bool {
        fn occurrences<'a>(phrases: &'a MkDocsPhrases, text: &'a str) -> impl Iterator<Item = (usize, usize)> + 'a {
            let mut end = 0;
            let mut position = 0;
            MkDocsPhrases::matches(&phrases.exact, text).map(move |m| {
                position += text.as_bytes()[end..m.end()]
                    .iter()
                    .filter(|b| !b.is_ascii_whitespace())
                    .count();
                end = m.end();
                (m.pattern().as_usize(), position)
            })
        }
        occurrences(self, before).eq(occurrences(self, after))
    }
}

/// Normalize breakable gaps before detecting sentences and measuring lines.
/// Record the gaps whose source line matters at their normalized byte offset.
/// In semantic mode the same layout supplies the diagnostic sentence count.
pub(crate) fn plain_layout(
    source: &[&str],
    options: &ReflowOptions,
    pandoc: bool,
    joined: Option<&str>,
    phrases: Option<&MkDocsPhrases>,
) -> Option<PlainLayout> {
    enum Gap {
        KeepTogether,
        KeepNewline,
        DoubleSpace,
    }
    // The joined text carries sentence spacing across soft breaks. Keep
    // source lines too, since an abbreviation can require the original break.
    let mut spacing = joined.filter(|_| options.sentence_double_space).map(|text| {
        let abbreviations = get_abbreviations(&options.abbreviations);
        let emphasis = SentenceEmphasis::default();
        let mut offset = 0;
        split_breakable_words_with_gaps(text)
            .into_iter()
            .map(move |(word, gap)| {
                let double = gap.len() >= 2 && emphasis.allows_double_space(text, offset, &abbreviations);
                offset += gap.len() + word.len();
                double
            })
    });
    let mut canonical = String::new();
    let mut protected = std::collections::HashMap::new();
    let abbreviations = get_abbreviations(&options.abbreviations);
    let emphasis = SentenceEmphasis::default();
    let mut after_abbreviation = false;
    let mut original_breaks = std::collections::HashSet::new();
    for line in source {
        if phrases.is_some() && !canonical.is_empty() {
            original_breaks.insert(canonical.len());
        }
        let mut offset = 0;
        for (index, (word, gap)) in split_breakable_words_with_gaps(line).into_iter().enumerate() {
            let double = spacing.as_mut().is_some_and(|gaps| gaps.next() == Some(true));
            // A single-letter abbreviation such as c. becomes an
            // ordered marker if wrapping puts it at the start of a line.
            let before_marker = pandoc && index > 0 && word.len() == 2 && pandoc_abbreviation(word);
            if after_abbreviation || before_marker {
                // A renderer's nonbreaking gap can still be a sentence gap
                // for MD064. Measure and protect both spaces as one unit.
                if index > 0
                    && options.sentence_double_space
                    && gap.len() >= 2
                    && emphasis.allows_double_space(line, offset, &abbreviations)
                {
                    protected.insert(canonical.len(), Gap::KeepTogether);
                    canonical.push(' ');
                }
                protected.insert(
                    canonical.len(),
                    if index == 0 {
                        Gap::KeepNewline
                    } else {
                        Gap::KeepTogether
                    },
                );
            } else if double {
                protected.insert(canonical.len(), Gap::DoubleSpace);
            }
            if !canonical.is_empty() {
                canonical.push(' ');
            }
            canonical.push_str(word);
            offset += gap.len() + word.len();
            after_abbreviation = pandoc && pandoc_abbreviation(word);
        }
    }
    if let Some(phrases) = phrases {
        // Track the union of overlapping phrases without revisiting
        // their shared gaps. Joining a source break can create a match.
        let mut ends = vec![0; canonical.len()];
        let projected = phrases.projected.as_ref().unwrap_or(&phrases.exact);
        for m in MkDocsPhrases::matches(projected, &canonical) {
            ends[m.start()] = m.end();
        }
        let mut through = 0;
        for (i, &end) in ends.iter().enumerate() {
            through = through.max(end);
            if i < through && canonical.as_bytes()[i] == b' ' {
                protected.insert(
                    i,
                    if original_breaks.contains(&i) {
                        Gap::KeepNewline
                    } else {
                        Gap::KeepTogether
                    },
                );
            }
        }
    }
    let sentences = if options.semantic_line_breaks {
        split_into_sentence_ranges(
            &canonical,
            &abbreviations,
            options.require_sentence_capital,
            options.cjk_soft_break,
            options.defined_references.as_ref(),
            None,
            options.sentence_syntax(),
        )
    } else {
        // Default and normalize modes wrap words across sentence boundaries.
        std::iter::once((0, canonical.len())).collect()
    };
    let mut lines = Vec::with_capacity(sentences.len());
    // A renderer can keep two sentences on one line. The diagnostic
    // describes the detected sentences, independent of wrapping.
    let sentence_count = sentences.len();
    let mut pending_start = None;
    let mut words = Vec::new();
    for (start, end) in sentences {
        let start = pending_start.take().unwrap_or(start);
        if matches!(protected.get(&end), Some(Gap::KeepTogether)) {
            pending_start = Some(start);
            continue;
        }
        let sentence = &canonical[start..end];
        // An internal period can carry a configured double space even
        // when the next word is lowercase. Keep the spacing-aware path.
        if options.sentence_double_space
            && joined.is_none()
            && sentence
                .strip_suffix(['.', '!', '?'])
                .unwrap_or(sentence)
                .match_indices(['.', '!', '?'])
                .any(|(offset, _)| !protected.contains_key(&(start + offset + 1)))
        {
            return None;
        }
        let mut unit = start;
        let mut separator = " ";
        for (offset, _) in sentence.match_indices(' ') {
            let gap = start + offset;
            let boundary = protected.get(&gap);
            if matches!(boundary, Some(Gap::KeepTogether)) {
                continue;
            }
            words.push((&canonical[unit..gap], separator));
            separator = if matches!(boundary, Some(Gap::DoubleSpace)) {
                "  "
            } else {
                " "
            };
            unit = gap + 1;
            if matches!(boundary, Some(Gap::KeepNewline)) {
                wrap_plain_words(&words, options, &mut lines);
                words.clear();
            }
        }
        words.push((&canonical[unit..end], separator));
        wrap_plain_words(&words, options, &mut lines);
        words.clear();
    }
    Some(PlainLayout { lines, sentence_count })
}

/// Measure the words and separators that will actually be emitted. Look
/// through the first overflowing word, which can itself be a break word.
/// Each semantic cut consumes at least MIN_SPLIT_RATIO of the line, so the
/// scan never needs to measure the whole remaining sentence for each line.
fn wrap_plain_words(words: &[(&str, &str)], options: &ReflowOptions, lines: &mut Vec<String>) {
    let mut start = 0;
    while start < words.len() {
        let budget = if lines.is_empty() {
            options.first_line_length.unwrap_or(options.line_length)
        } else {
            options.line_length
        };
        let minimum = (budget as f64 * MIN_SPLIT_RATIO) as usize;
        let mut width = 0;
        let mut clause = None;
        let mut break_word = None;
        let mut end = start;
        while end < words.len() {
            let (word, separator) = words[end];
            if end > start {
                // A nonbreaking unit can contain several words. Only the
                // first word is eligible for a break before the unit.
                let first = word.split(' ').next().unwrap_or(word);
                if width >= minimum
                    && (end + 1 < words.len() || first.len() < word.len())
                    && is_break_word(first, &options.break_words)
                {
                    break_word = Some(end);
                }
                width += separator.len();
            }
            width += display_len(word, options.length_mode);
            if width > budget {
                break;
            }
            end += 1;
            if width >= minimum && word.ends_with(is_clause_punctuation) {
                clause = Some(end);
            }
        }

        // The first word can be indivisible and wider than the budget.
        if end == start {
            end += 1;
        } else if end < words.len() && options.semantic_line_breaks {
            end = clause.or(break_word).unwrap_or(end);
        }
        let mut line = words[start].0.to_owned();
        for &(word, separator) in &words[start + 1..end] {
            line.push_str(separator);
            line.push_str(word);
        }
        lines.push(line);
        start = end;
    }
}

/// Cascade-split a line that exceeds line_length.
/// Tries boundaries of longer parentheticals, then clause punctuation, then
/// break-words, then boundaries of short parentheticals, then word wrap.
///
/// This is iterative rather than recursive so a single very long line (tens of
/// thousands of words) cannot overflow the stack. Each accepted split shrinks
/// the remaining text by a non-empty prefix, so the loop always makes progress.
/// The whole line is parsed into markdown elements once up front; every
/// remaining suffix reuses those element spans (re-based to the suffix offset)
/// instead of re-parsing, which keeps repeated element parsing out of the loop.
/// Parentheses are matched once as well, and a split looks no further than the
/// text that can fill its line, so the work stays proportional to the output.
fn cascade_split_line(text: &str, options: &ReflowOptions, footnotes: Option<&HashSet<String>>) -> Vec<String> {
    let line_length = options.line_length;
    // For ASCII without CR every prefix has its byte width. Check once
    // per sentence to avoid rescanning prefixes at each candidate split.
    let length_mode = if text.is_ascii() && !text.contains('\r') {
        ReflowLengthMode::Bytes
    } else {
        options.length_mode
    };
    let attr_lists = options.attr_lists;
    let myst_roles = options.myst_roles;
    let defined_references = options.defined_references.as_ref();
    if line_length == 0 || display_len(text, length_mode) <= line_length {
        return vec![text.to_string()];
    }

    let elements = parse_markdown_elements_inner(text, attr_lists, myst_roles, defined_references, options.dollar_math);
    let element_spans = compute_element_spans(
        &elements,
        length_mode,
        options.length_exemptions,
        options.break_link_text,
    );

    // The raw width is over budget, but an exemption may still bring the line
    // under it, in which case the checker accepts it as written.
    if measure(text, 0, &element_spans, length_mode).fits(line_length) {
        return vec![text.to_string()];
    }

    // Element spans in `text[start..end]`, re-based so their offsets are relative
    // to `start`. Split points never fall inside an element, so every span lies
    // wholly before or wholly at/after `start`.
    let rebased_spans = |start: usize, end: usize| -> Vec<ElementSpan> {
        let first = element_spans.partition_point(|span| span.end <= start);
        element_spans[first..]
            .iter()
            .take_while(|span| span.start < end)
            .map(|span| ElementSpan {
                start: span.start.saturating_sub(start),
                end: span.end.saturating_sub(start),
                ..*span
            })
            .collect()
    };

    let groups = parenthetical_groups(text, &element_spans);
    let mut result = Vec::new();
    let mut start = 0usize;

    loop {
        let remaining = &text[start..];
        let overlong =
            |from: usize| overlong_prefix_end(text, from..text.len(), line_length, &element_spans, length_mode);
        let Some(line_reach) = overlong(start) else {
            result.push(remaining.to_string());
            return result;
        };
        // An aside that opens in this line and fits one of its own closes within
        // the next line's reach, so no split looks at a span beyond that.
        let spans = rebased_spans(start, overlong(line_reach).unwrap_or(text.len()));

        // `rest` is always a suffix of `remaining` (the splitters only trim its
        // leading whitespace), so `remaining.len() - rest.len()` is the number of
        // bytes consumed, and the new absolute offset is `start + consumed`.
        //
        // A split replaces authored whitespace, or uses a CJK clause boundary
        // where the soft line break disappears in the rendered paragraph.
        let at_whitespace = |first: &str, rest: &str| {
            replaces_whitespace(remaining, first, rest, &spans)
                && !soft_break_drops_cjk_space(first, rest, options.cjk_soft_break)
        };
        // A break that would open a block, or turn a literal backslash into a hard
        // break, is folded away afterwards and leaves the line overlong. A lone
        // punctuation mark stays with the word before it.
        let stays_prose = |first: &str, rest: &str| {
            let word = rest.split(is_breakable_whitespace).next().unwrap_or(rest);
            !starts_block_construct(rest) && !ends_with_unescaped_backslash(first) && !is_trailing_punctuation(word)
        };
        let accepts = |first: &str, rest: &str| at_whitespace(first, rest) && stays_prose(first, rest);
        let nested = groups[groups.partition_point(|group| group.start < start)..]
            .iter()
            .map(|group| group.start - start..group.end - start);
        // An aside too short to stand as a line of its own reads better inside its
        // sentence, so a break before one is only preferred to a plain word wrap.
        // The share is rounded up, so an aside just below it stays short.
        let min_aside = ((line_length as f64) * MIN_SPLIT_RATIO).ceil() as usize;
        let mut asides = Vec::new();
        let mut long_asides = Vec::new();
        for group in outermost_groups(&groups, start) {
            let group = group.start - start..group.end - start;
            let before = remaining[..group.start].trim_end_matches(is_breakable_whitespace);
            // No split reads past the first aside that opens beyond this line.
            if !range_fits(remaining, 0..before.len(), line_length, &spans, length_mode) {
                asides.push(group);
                break;
            }
            if !range_fits(remaining, group.clone(), min_aside - 1, &spans, length_mode) {
                long_asides.push(group.clone());
            }
            asides.push(group);
        }
        let before = |asides: &[std::ops::Range<usize>]| {
            split_before_parenthetical(remaining, line_length, asides, &spans, length_mode, accepts)
        };
        let split = split_after_leading_parenthetical(remaining, line_length, &long_asides, &spans, length_mode)
            .filter(|(first, rest)| accepts(first, rest))
            .or_else(|| before(&long_asides))
            .or_else(|| {
                split_at_clause_punctuation(
                    remaining,
                    line_length,
                    nested.clone(),
                    &spans,
                    length_mode,
                    options.cjk_soft_break,
                    stays_prose,
                )
            })
            .or_else(|| {
                split_at_break_word(
                    remaining,
                    line_length,
                    &spans,
                    length_mode,
                    &options.break_words,
                    accepts,
                )
            })
            .or_else(|| before(&asides))
            .or_else(|| {
                // Wrapping one line at a time keeps the asides after it whole and
                // the better breaks in play. Text without asides is left to the
                // ordinary word wrap.
                if asides.is_empty() {
                    return None;
                }
                // A later wrap can leave the first word alone on its line, where
                // a dash becomes a thematic break.
                let accepts = |first: &str, rest: &str| {
                    let word = rest.split(is_breakable_whitespace).next().unwrap_or(rest);
                    accepts(first, rest) && !starts_block_construct(word)
                };
                split_at_last_space(remaining, line_length, nested.clone(), &spans, length_mode, accepts)
            });

        if let Some((first, rest)) = split {
            let consumed = remaining.len().saturating_sub(rest.len());
            // Defensive: a zero-length advance would loop forever. Splitters only
            // return a non-empty `first`, so this never triggers, but guard anyway.
            if consumed == 0 {
                break;
            }
            result.push(first.to_string());
            start += consumed;
            continue;
        }

        // No semantic split point: word-wrap the remaining suffix and finish.
        break;
    }

    // Fallback: word wrap the still-oversized suffix using reflow_elements.
    let mut fallback_options = options.clone();
    fallback_options.break_on_sentences = false;
    fallback_options.preserve_breaks = false;
    fallback_options.sentence_per_line = false;
    fallback_options.semantic_line_breaks = false;
    fallback_options.require_sentence_capital = true;
    fallback_options.max_list_continuation_indent = None;
    fallback_options.defined_references = None;
    let remaining = &text[start..];
    let tail_elements = if start == 0 {
        elements
    } else {
        parse_markdown_elements_inner(
            remaining,
            attr_lists,
            myst_roles,
            defined_references,
            options.dollar_math,
        )
    };
    result.extend(reflow_elements(&tail_elements, &fallback_options, footnotes));
    result
}

/// A fitting aside stays intact. For an oversized aside, restore its inner
/// sentence boundaries before the width cascade. Besides preferring natural
/// breaks, this avoids repeatedly cascading a whole paragraph as one sentence.
fn cascade_semantic_sentence(text: &str, options: &ReflowOptions, footnotes: Option<&HashSet<String>>) -> Vec<String> {
    let (Some(open), Some(close)) = (text.find('('), text.rfind(')')) else {
        return cascade_split_line(text, options, footnotes);
    };
    if open >= close || !text[open..close].contains(['.', '!', '?', '。', '！', '？']) {
        return cascade_split_line(text, options, footnotes);
    }
    let abbreviations = get_abbreviations(&options.abbreviations);
    let mut structure = sentence_structure_with_links(
        text,
        options.defined_references.as_ref(),
        &abbreviations,
        options.sentence_syntax(),
        true,
    );
    let protected = structure.parentheticals.len();
    structure
        .parentheticals
        .retain(|&(start, end)| line_fits(&text[start..end], options));
    if structure.parentheticals.len() == protected {
        return cascade_split_line(text, options, footnotes);
    }

    split_into_sentence_ranges(
        text,
        &abbreviations,
        options.require_sentence_capital,
        options.cjk_soft_break,
        options.defined_references.as_ref(),
        Some(ParagraphStructure {
            text,
            structure: &structure,
            base: 0,
        }),
        options.sentence_syntax(),
    )
    .into_iter()
    .flat_map(|(start, end)| cascade_split_line(&text[start..end], options, footnotes))
    .collect()
}

/// Reflow elements using semantic line breaks strategy:
/// 1. Split at sentence boundaries (always)
/// 2. For lines exceeding line_length, cascade through clause punct → break-words → word wrap
fn reflow_elements_semantic(
    elements: &[Element],
    options: &ReflowOptions,
    footnotes: Option<&HashSet<String>>,
) -> Vec<String> {
    // Step 1: Split into sentences using existing sentence-per-line logic
    let sentence_lines = reflow_elements_sentence_per_line(elements, options).lines;

    // Step 2: For each sentence line, apply cascading splits if it exceeds line_length
    // When line_length is 0 (unlimited), skip cascading — sentence splits only
    if options.line_length == 0 {
        return sentence_lines;
    }

    let mut result = Vec::new();
    let mut sentence_starts = Vec::new();
    for line in sentence_lines {
        // Markdown can hide the punctuation that ends the sentence before a
        // parenthetical one, so the check on the previous line may not see it.
        if options.link_text_punctuation == LinkTextPunctuation::Trailing || line.starts_with('(') {
            sentence_starts.push(result.len());
        }
        if line_fits(&line, options) {
            result.push(line);
        } else {
            result.extend(cascade_semantic_sentence(&line, options, footnotes));
        }
    }

    // Step 3: Merge very short trailing lines back into the previous line.
    // Word wrap can produce lines like "was" or "see" on their own, which reads poorly.
    let min_line_len = ((options.line_length as f64) * MIN_SPLIT_RATIO) as usize;
    // A line break inside a code span renders as a space between any characters.
    let breaks_in_code = if options.cjk_soft_break == CjkSoftBreak::Join {
        lines_ending_in_code_span(&result.iter().map(String::as_str).collect::<Vec<_>>())
    } else {
        Vec::new()
    };
    let mut merged: Vec<String> = Vec::with_capacity(result.len());
    for (index, line) in result.into_iter().enumerate() {
        // A label terminal ends at Markdown syntax rather than a punctuation
        // character, so the trailing-character heuristic below cannot see it.
        if !merged.is_empty()
            && sentence_starts.binary_search(&index).is_err()
            && line_width(&line, options) < min_line_len
            && !line.trim().is_empty()
        {
            // Don't merge across sentence boundaries — sentence splits are intentional
            let prev_ends_at_sentence = {
                let trimmed = merged.last().unwrap().trim_end();
                trimmed
                    .chars()
                    .rev()
                    .find(|&c| !(is_closing_quote(c) || is_closing_bracket(c)))
                    .is_some_and(|c| matches!(c, '.' | '!' | '?') || is_cjk_sentence_ending(c))
            };

            if !prev_ends_at_sentence {
                let prev = merged.last_mut().unwrap();
                // The lines join as their break renders: with no space where a
                // CJK-aware renderer shows none.
                let in_code = breaks_in_code.get(index - 1).is_some_and(|&inside| inside);
                let separator = if !in_code && soft_break_drops_cjk_space(prev, &line, options.cjk_soft_break) {
                    ""
                } else {
                    " "
                };
                let combined = format!("{prev}{separator}{line}");
                // Only merge if the combined line fits within the limit
                if line_fits(&combined, options) {
                    *prev = combined;
                    continue;
                }
            }
        }
        merged.push(line);
    }
    merged
}

/// A soft line break under Join cannot replace a visible space between CJK characters.
fn soft_break_drops_cjk_space(before: &str, after: &str, cjk: CjkSoftBreak) -> bool {
    cjk == CjkSoftBreak::Join
        && before
            .trim_end_matches(is_breakable_whitespace)
            .chars()
            .next_back()
            .is_some_and(joins_cjk_soft_break)
        && after
            .trim_start_matches(is_breakable_whitespace)
            .chars()
            .next()
            .is_some_and(joins_cjk_soft_break)
}

/// Find the last space in `line` that is safe to split at.
/// Safe spaces are those NOT inside rendered non-Text elements, whose
/// suffix would not open a block construct when placed at line start, and
/// whose prefix does not end in a backslash (a hard line break).
/// `element_spans` locates the non-Text elements in the line. Spans use
/// exclusive bounds (pos > start && pos < end) because element delimiters
/// (e.g., `[`, `]`, `(`, `)`, `<`, `>`, `` ` ``) are never spaces, so only
/// interior positions need protection. The scan keeps looking left past
/// construct-leading suffixes (e.g. a trailing `- `), so a usable earlier break
/// point is found instead of forcing an overlong line.
///
/// Only spaces from byte `from` on are considered. Without a safe one, the error
/// is the offset before which no space can become safe by appending to the line.
fn rfind_safe_space(
    line: &str,
    element_spans: &[ElementSpan],
    options: &ReflowOptions,
    relax_soft_spans: bool,
    from: usize,
) -> Result<usize, usize> {
    let mut never_safe_before = line.len();
    for pos in (from..line.len()).rev() {
        if line.as_bytes()[pos] != b' '
            || is_inside_element_filtered(pos, element_spans, options, relax_soft_spans)
            || ends_with_unescaped_backslash(line[..pos].trim_end_matches(is_breakable_whitespace))
            || soft_break_drops_cjk_space(&line[..pos], &line[pos + 1..], options.cjk_soft_break)
        {
            continue;
        }
        let rest = &line[pos + 1..];
        if !starts_block_construct(rest) {
            return Ok(pos);
        }
        if !block_construct_is_settled(rest) {
            never_safe_before = pos;
        }
    }
    Err(never_safe_before)
}

/// The non-Text elements of the line being filled, with how much of that line
/// is known to offer no break. The two change together: replacing the line
/// clears or rebases its spans, which forgets the searched part as well.
#[derive(Default)]
struct LineSpans {
    spans: Vec<ElementSpan>,
    /// No space before this byte offset can become a safe break, so a line that
    /// keeps growing without one is not searched from its start each time.
    never_safe_before: usize,
}

impl LineSpans {
    fn push(&mut self, span: ElementSpan) {
        self.spans.push(span);
    }

    fn clear(&mut self) {
        self.spans.clear();
        self.never_safe_before = 0;
    }

    /// The last safe space of `line`, one inside a soft span only when there is
    /// no other.
    fn last_safe_space(&mut self, line: &str, options: &ReflowOptions) -> Option<usize> {
        let from = self.never_safe_before;
        let found = rfind_safe_space(line, &self.spans, options, false, from)
            .or_else(|_| rfind_safe_space(line, &self.spans, options, true, from));
        match found {
            Ok(pos) => Some(pos),
            Err(never_safe_before) => {
                self.never_safe_before = never_safe_before;
                None
            }
        }
    }

    /// Keep the spans that reach into the text starting at `carried_start` and
    /// move them into that text's coordinates, discarding the ones that belong to
    /// the line just emitted.
    ///
    /// A span that starts before `carried_start` is clamped to 0 rather than
    /// dropped. `rfind_safe_space` never breaks inside a span, so this cannot
    /// normally happen; clamping keeps the whole prefix protected if it ever does,
    /// where dropping the span would license a break inside an element.
    fn rebase_after_break(&mut self, carried_start: usize) {
        self.spans.retain(|span| span.end > carried_start);
        for span in &mut self.spans {
            span.start = span.start.saturating_sub(carried_start);
            span.end -= carried_start;
        }
        self.never_safe_before = 0;
    }
}

fn is_inside_element_filtered(
    pos: usize,
    spans: &[ElementSpan],
    options: &ReflowOptions,
    relax_soft_spans: bool,
) -> bool {
    spans.iter().any(|span| {
        span.contains(pos)
            && (!relax_soft_spans
                || span.is_hard
                || (options.atomic_spans && span.exempt_width().fits(options.line_length)))
    })
}

/// A token that must not start a wrapped line, together with the width it
/// contributes and the separator that precedes it. The width travels with the
/// text because only the caller knows which construct produced it, and so which
/// exemption it earns.
#[derive(Clone, Copy)]
struct Attached<'a> {
    text: &'a str,
    width: LineWidth,
    separator: &'a str,
}

/// Break `current_line` one word earlier so `attach` never starts a wrapped
/// line: everything before the line's last safe space is emitted as a
/// finished line, and the carried word plus the separator plus the attached
/// text becomes the new current line. The returned byte length of the carried
/// word lets callers re-record a span for the attached text. Returns `None`
/// (line untouched) when the line has no safe break point.
///
/// The new width is the carried text measured through the spans it came with,
/// plus the attached width, so an exemption the carried text or the attached
/// token earns is preserved across the break instead of being re-derived from a
/// bare string.
///
/// The carried text keeps the element spans that fell inside it, rebased to the
/// new line. Dropping them would leave a later break blind to an element the
/// carried text still holds, and so free to split a link or a code span down
/// the middle.
fn break_before_attached(
    lines: &mut Vec<String>,
    current_line: &mut String,
    current_width: &mut LineWidth,
    element_spans: &mut LineSpans,
    attach: Attached<'_>,
    options: &ReflowOptions,
) -> Option<usize> {
    let length_mode = options.length_mode;
    let last_space = element_spans.last_safe_space(current_line, options)?;
    let before = current_line[..last_space]
        .trim_end_matches(is_breakable_whitespace)
        .to_string();
    let after = current_line[last_space + 1..].to_string();
    let after_width = measure(&after, last_space + 1, &element_spans.spans, length_mode);
    lines.push(before);
    let carried = after.len();
    let Attached { text, width, separator } = attach;
    *current_line = format!("{after}{separator}{text}");
    *current_width = after_width + LineWidth::plain(display_len(separator, length_mode)) + width;
    element_spans.rebase_after_break(last_space + 1);
    Some(carried)
}

/// Reflow elements into lines that fit within the line length
fn reflow_elements(elements: &[Element], options: &ReflowOptions, footnotes: Option<&HashSet<String>>) -> Vec<String> {
    let mut lines = Vec::new();
    let mut current_line = String::new();
    // The line's width under each exemption the checker applies. With no
    // exemption active both components are the plain display width.
    let mut current_width = LineWidth::default();
    // Track byte spans of non-Text elements in current_line for safe splitting
    let mut current_line_element_spans = LineSpans::default();
    let length_mode = options.length_mode;
    let exemptions = options.length_exemptions;
    // Abbreviations that end no sentence, when double spaces after sentences stay
    let sentence_spacing = options.sentence_double_space.then(|| {
        ParagraphSpacing::new(
            elements,
            get_abbreviations(&options.abbreviations),
            options.defined_references.as_ref(),
            footnotes,
        )
    });

    for (idx, element) in elements.iter().enumerate() {
        let element_len = element.display_len(length_mode);
        let element_width = element.exempt_width(length_mode, exemptions);
        let is_hard = element_is_hard(element, options.break_link_text);

        // Determine adjacency from the original elements, not from current_line.
        // Elements are adjacent when there's no breakable whitespace between them
        // in the source (significant whitespace such as a non-breaking space stays
        // inside the neighboring token, so the pair must also stay attached):
        // - Text("v") → HugoShortcode("{{<...>}}") = adjacent (text has no trailing space)
        // - Text(" and ") → InlineLink("[a](url)") = NOT adjacent (text has trailing space)
        // - HugoShortcode("{{<...>}}") → Text(",") = adjacent (text has no leading space)
        // - Code("`x`") → Text("\u{00A0}:") = adjacent (only a non-breaking space between)
        let is_adjacent_to_prev = if idx > 0 {
            match (&elements[idx - 1], element) {
                (Element::Text(t), _) => !t.is_empty() && !t.ends_with(is_breakable_whitespace),
                (_, Element::Text(t)) => !t.is_empty() && !t.starts_with(is_breakable_whitespace),
                _ => true,
            }
        } else {
            false
        };

        // For text elements that might need breaking
        if let Element::Text(text) = element {
            // Check if original text had leading breakable whitespace
            let has_leading_space = text.starts_with(is_breakable_whitespace);
            // If this is a text element, always process it word by word
            let words = split_breakable_words_with_gaps(text);

            let mut source_offset = 0;
            for (i, &(word, gap)) in words.iter().enumerate() {
                // A bare word carries no construct the checker exempts.
                let word_width = LineWidth::plain(display_len(word, length_mode));
                // Space in front of the word, should it stay on this line
                source_offset += gap.len();
                let separator = sentence_spacing
                    .as_ref()
                    .map_or(" ", |spacing| spacing.separator(idx, source_offset, gap));
                source_offset += word.len();
                let separator_width = LineWidth::plain(separator.len());
                let is_trailing_punct = is_trailing_punctuation(word);

                // First word of text adjacent to preceding non-text element
                // must stay attached (e.g., shortcode followed by punctuation or text)
                let is_first_adjacent = i == 0 && is_adjacent_to_prev;

                if is_first_adjacent {
                    // Attach directly without space, preventing line break
                    if !(current_width + word_width).fits(options.line_length)
                        && !current_width.is_empty()
                        && break_before_attached(
                            &mut lines,
                            &mut current_line,
                            &mut current_width,
                            &mut current_line_element_spans,
                            Attached {
                                text: word,
                                width: word_width,
                                separator: "",
                            },
                            options,
                        )
                        .is_some()
                    {
                        // Would exceed — broke before the adjacent group at the
                        // last safe space (element-aware, so links/code stay
                        // intact); with no safe break point the group is
                        // attached and the long line accepted.
                    } else {
                        current_line.push_str(word);
                        current_width += word_width;
                    }
                } else if !current_width.is_empty()
                    && !(current_width + separator_width + word_width).fits(options.line_length)
                {
                    if is_trailing_punct {
                        // The overflowing token is bare punctuation, which must
                        // not start a line. Break one word earlier so the mark
                        // travels with the word it follows ("… mot :"), keeping
                        // the source space (French double punctuation requires
                        // it); with no safe earlier break point, accept the
                        // overlong line rather than rewrite content.
                        if break_before_attached(
                            &mut lines,
                            &mut current_line,
                            &mut current_width,
                            &mut current_line_element_spans,
                            Attached {
                                text: word,
                                width: word_width,
                                separator,
                            },
                            options,
                        )
                        .is_none()
                        {
                            current_line.push_str(separator);
                            current_line.push_str(word);
                            current_width += separator_width + word_width;
                        }
                    } else if !starts_block_construct(word)
                        && !ends_with_unescaped_backslash(current_line.trim_end_matches(is_breakable_whitespace))
                        && !soft_break_drops_cjk_space(&current_line, word, options.cjk_soft_break)
                    {
                        // Start a new line
                        lines.push(current_line.trim_matches(is_breakable_whitespace).to_string());
                        current_line = word.to_string();
                        current_width = word_width;
                        current_line_element_spans.clear();
                    } else if break_before_attached(
                        &mut lines,
                        &mut current_line,
                        &mut current_width,
                        &mut current_line_element_spans,
                        Attached {
                            text: word,
                            width: word_width,
                            separator,
                        },
                        options,
                    )
                    .is_some()
                    {
                        // The current gap cannot become a soft line break.
                        // Break one word earlier when possible:
                        // "... and then" + "- clause" becomes "... and" +
                        // "then - clause".
                    } else {
                        // No safe earlier break point — keep the marker attached and
                        // accept the long line rather than corrupt the structure.
                        if i > 0 || has_leading_space {
                            current_line.push_str(separator);
                            current_width += separator_width;
                        }
                        current_line.push_str(word);
                        current_width += word_width;
                    }
                } else {
                    // Add a space wherever the source had breakable whitespace at
                    // this position. For the first word of a text run (i == 0)
                    // that means the run had a leading space — and reaching this
                    // branch already implies the word is not adjacent to the
                    // previous element, so the space is real. Later words
                    // (i > 0) always had whitespace before them: that is what
                    // separated them during tokenization. This holds for bare
                    // punctuation too ("ligne : la" keeps its French
                    // orthographic space): reflow moves line breaks, it does not
                    // rewrite characters. The no-space (adjacent) case is
                    // handled above by `is_first_adjacent`.
                    let add_space = !current_width.is_empty() && (i > 0 || has_leading_space);
                    if add_space {
                        current_line.push_str(separator);
                        current_width += separator_width;
                    }
                    current_line.push_str(word);
                    current_width += word_width;
                }
            }
        } else {
            // Space in front of the element, should it follow on this line
            let separator = sentence_spacing.as_ref().map_or(" ", |spacing| {
                spacing.separator(idx, 0, gap_before_element(elements, idx))
            });
            let separator_width = LineWidth::plain(separator.len());
            let link_parts = link_text_parts(element, options.break_link_text);
            let span_info = match element {
                Element::Italic { content, underscore } => {
                    let marker = if *underscore { "_" } else { "*" };
                    Some((content.as_str(), marker, marker, false))
                }
                Element::Bold { content, underscore } => {
                    let marker = if *underscore { "__" } else { "**" };
                    Some((content.as_str(), marker, marker, false))
                }
                Element::Strikethrough { content, double } => {
                    let marker = if *double { "~~" } else { "~" };
                    Some((content.as_str(), marker, marker, false))
                }
                Element::Code { content, marker } => Some((content.as_str(), marker.as_str(), marker.as_str(), true)),
                _ => link_parts.map(|(prefix, inner, suffix)| (inner, prefix, suffix, false)),
            };
            let is_link = link_parts.is_some();

            // A span that alone exceeds the line budget is broken even when
            // spans are atomic, since keeping it whole would leave a line that can
            // never fit. `breakable_units` decides where that is safe. A link is
            // measured through its exemptions (a whole link may be forgiven where
            // a split one is not), and `link_text_break_units` additionally rules
            // out splits whose lines the checker would report.
            let breakable: Option<Vec<&str>> = match span_info {
                Some((content, _, suffix, is_code)) => {
                    if is_code {
                        (!options.atomic_spans && options.wrap_code_spans && code_span_wraps_losslessly(content))
                            .then(|| split_breakable_words(content).collect())
                    } else if is_link {
                        (!options.atomic_spans || !element_width.fits(options.line_length))
                            .then(|| {
                                link_text_break_units(
                                    content,
                                    suffix,
                                    options.line_length,
                                    length_mode,
                                    options.defined_references.as_ref(),
                                    options.attr_lists,
                                    options.dollar_math,
                                )
                            })
                            .flatten()
                    } else {
                        (!options.atomic_spans || element_len > options.line_length)
                            .then(|| {
                                breakable_units(
                                    content,
                                    options.defined_references.as_ref(),
                                    options.attr_lists,
                                    options.dollar_math,
                                )
                            })
                            .flatten()
                    }
                }
                None => None,
            };

            if let Some(words) = breakable {
                let (_, prefix, suffix, is_code) = span_info.expect("breakable implies a span");
                let n = words.len();
                if n == 0 {
                    // Empty span — treat as atomic
                    let full = format!("{prefix}{suffix}");
                    let full_width = LineWidth::plain(display_len(&full, length_mode));
                    if !is_adjacent_to_prev && !current_width.is_empty() {
                        current_line.push_str(separator);
                        current_width += separator_width;
                    }
                    current_line.push_str(&full);
                    current_width += full_width;
                } else {
                    // A split link's tail earns no exemption from the checker
                    // (only an intact inline link does), so the suffix is
                    // measured at its plain width. The span is hard: a title or
                    // spaced destination inside it must never host a fallback
                    // break.
                    let suffix_span_width = LineWidth::plain(display_len(suffix, length_mode));

                    for (i, word) in words.iter().enumerate() {
                        let is_first = i == 0;
                        let is_last = i == n - 1;

                        let space_start = if is_first && is_code && word.starts_with('`') {
                            " "
                        } else {
                            ""
                        };
                        let space_end = if is_last && is_code && word.ends_with('`') {
                            " "
                        } else {
                            ""
                        };

                        let word_str: String = match (is_first, is_last) {
                            (true, true) => format!("{prefix}{space_start}{word}{space_end}{suffix}"),
                            (true, false) => format!("{prefix}{space_start}{word}"),
                            (false, true) => format!("{word}{space_end}{suffix}"),
                            (false, false) => word.to_string(),
                        };
                        let word_elements = parse_elements(&word_str, options);
                        let word_spans =
                            compute_element_spans(&word_elements, length_mode, exemptions, options.break_link_text);
                        let word_width = measure(&word_str, 0, &word_spans, length_mode);

                        let needs_space = if is_first {
                            !is_adjacent_to_prev && !current_width.is_empty()
                        } else {
                            !current_width.is_empty()
                        };
                        // Only the first word follows the source gap before the span
                        let (space, space_width) = if is_first {
                            (separator, separator_width)
                        } else {
                            (" ", LineWidth::plain(1))
                        };

                        if needs_space
                            && !(current_width + space_width + word_width).fits(options.line_length)
                            && !starts_block_construct(&word_str)
                        {
                            lines.push(current_line.trim_matches(is_breakable_whitespace).to_string());
                            current_line = word_str;
                            current_width = word_width;
                            current_line_element_spans.clear();
                            for span in word_spans {
                                current_line_element_spans.push(span);
                            }
                            if is_link && is_last {
                                current_line_element_spans.push(ElementSpan::new(
                                    word.len(),
                                    suffix.len(),
                                    display_len(suffix, length_mode),
                                    suffix_span_width,
                                    true,
                                ));
                            }
                        } else {
                            let mut start_pos = current_line.len();
                            if needs_space {
                                current_line.push_str(space);
                                current_width += space_width;
                                start_pos += space.len();
                            }
                            current_line.push_str(&word_str);
                            current_width += word_width;
                            for mut span in word_spans {
                                span.start += start_pos;
                                span.end += start_pos;
                                current_line_element_spans.push(span);
                            }
                            if is_link && is_last {
                                current_line_element_spans.push(ElementSpan::new(
                                    start_pos + word.len(),
                                    suffix.len(),
                                    display_len(suffix, length_mode),
                                    suffix_span_width,
                                    true,
                                ));
                            }
                        }
                    }
                }
            } else {
                // For non-text elements (code, links, references), treat as atomic units
                // These should never be broken across lines
                let element_str = format!("{element}");

                if is_adjacent_to_prev {
                    // Adjacent to preceding text — attach directly without space
                    if !(current_width + element_width).fits(options.line_length)
                        && let Some(carried) = break_before_attached(
                            &mut lines,
                            &mut current_line,
                            &mut current_width,
                            &mut current_line_element_spans,
                            Attached {
                                text: &element_str,
                                width: element_width,
                                separator: "",
                            },
                            options,
                        )
                    {
                        // Would exceed limit — broke before the adjacent word group
                        // at the last safe space (element-aware, so links/code stay
                        // intact). Record the element span in the new current_line.
                        current_line_element_spans.push(ElementSpan::new(
                            carried,
                            element_str.len(),
                            element_len,
                            element_width,
                            is_hard,
                        ));
                    } else {
                        let start = current_line.len();
                        current_line.push_str(&element_str);
                        current_width += element_width;
                        current_line_element_spans.push(ElementSpan::new(
                            start,
                            element_str.len(),
                            element_len,
                            element_width,
                            is_hard,
                        ));
                    }
                } else if !current_width.is_empty()
                    && !(current_width + separator_width + element_width).fits(options.line_length)
                {
                    if !starts_block_construct(&element_str) {
                        // Not adjacent, would exceed — start new line
                        lines.push(current_line.trim_matches(is_breakable_whitespace).to_string());
                        current_line.clone_from(&element_str);
                        current_width = element_width;
                        current_line_element_spans.clear();
                        current_line_element_spans.push(ElementSpan::new(
                            0,
                            element_str.len(),
                            element_len,
                            element_width,
                            is_hard,
                        ));
                    } else if let Some(carried) = break_before_attached(
                        &mut lines,
                        &mut current_line,
                        &mut current_width,
                        &mut current_line_element_spans,
                        Attached {
                            text: &element_str,
                            width: element_width,
                            separator,
                        },
                        options,
                    ) {
                        // The overflowing element would open a block construct at
                        // line start (e.g. an HtmlTag like `<div>`). Broke one word
                        // earlier instead so the element stays mid-line.
                        let start = carried + separator.len();
                        current_line_element_spans.push(ElementSpan::new(
                            start,
                            element_str.len(),
                            element_len,
                            element_width,
                            is_hard,
                        ));
                    } else {
                        // No safe earlier break point — keep the element attached
                        // and accept the long line rather than corrupt the structure.
                        let ends_with_opener =
                            current_line.ends_with('(') || current_line.ends_with('[') || current_line.ends_with('{');
                        if !ends_with_opener {
                            current_line.push_str(separator);
                            current_width += separator_width;
                        }
                        let start = current_line.len();
                        current_line.push_str(&element_str);
                        current_width += element_width;
                        current_line_element_spans.push(ElementSpan::new(
                            start,
                            element_str.len(),
                            element_len,
                            element_width,
                            is_hard,
                        ));
                    }
                } else {
                    // Not adjacent, fits — add with space
                    let ends_with_opener =
                        current_line.ends_with('(') || current_line.ends_with('[') || current_line.ends_with('{');
                    if !current_width.is_empty() && !ends_with_opener {
                        current_line.push_str(separator);
                        current_width += separator_width;
                    }
                    let start = current_line.len();
                    current_line.push_str(&element_str);
                    current_width += element_width;
                    current_line_element_spans.push(ElementSpan::new(
                        start,
                        element_str.len(),
                        element_len,
                        element_width,
                        is_hard,
                    ));
                }
            }
        }
    }

    // Don't forget the last line
    if !current_line.is_empty() {
        lines.push(current_line.trim_end_matches(is_breakable_whitespace).to_string());
    }

    lines
}

/// Reflow markdown content preserving structure
pub fn reflow_markdown(content: &str, options: &ReflowOptions) -> String {
    let lines: Vec<&str> = content.lines().collect();
    // One entry per line of `lines`, read off one parse of the whole content.
    let inside_code_span = lines_touching_multiline_code_span(content);
    let mut result = Vec::new();
    let mut i = 0;

    while i < lines.len() {
        let line = lines[i];
        let trimmed = line.trim();

        // Preserve empty lines
        if trimmed.is_empty() {
            result.push(String::new());
            i += 1;
            continue;
        }

        // Preserve headings as-is
        if trimmed.starts_with('#') {
            result.push(line.to_string());
            i += 1;
            continue;
        }

        // Preserve Quarto/Pandoc div markers (:::) as-is
        if trimmed.starts_with(":::") {
            result.push(line.to_string());
            i += 1;
            continue;
        }

        // Preserve fenced code blocks
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            result.push(line.to_string());
            i += 1;
            // Copy lines until closing fence
            while i < lines.len() {
                result.push(lines[i].to_string());
                if lines[i].trim().starts_with("```") || lines[i].trim().starts_with("~~~") {
                    i += 1;
                    break;
                }
                i += 1;
            }
            continue;
        }

        // Preserve indented code blocks (4+ columns accounting for tab expansion)
        if calculate_indentation_width_default(line) >= 4 {
            // Collect all consecutive indented lines
            result.push(line.to_string());
            i += 1;
            while i < lines.len() {
                let next_line = lines[i];
                // Continue if next line is also indented or empty (empty lines in code blocks are ok)
                if calculate_indentation_width_default(next_line) >= 4 || next_line.trim().is_empty() {
                    result.push(next_line.to_string());
                    i += 1;
                } else {
                    break;
                }
            }
            continue;
        }

        // Preserve block quotes (but reflow their content)
        if trimmed.starts_with('>') {
            // find() returns byte position which is correct for str slicing
            // The unwrap is safe because we already verified trimmed starts with '>'
            let gt_pos = line.find('>').expect("'>' must exist since trimmed.starts_with('>')");
            let quote_prefix = line[0..=gt_pos].to_string();
            let quote_content = &line[quote_prefix.len()..].trim_start();

            let reflowed = reflow_line(quote_content, options);
            for reflowed_line in &reflowed {
                result.push(format!("{quote_prefix} {reflowed_line}"));
            }
            i += 1;
            continue;
        }

        // Preserve horizontal rules first (before checking for lists)
        if is_horizontal_rule(trimmed) {
            result.push(line.to_string());
            i += 1;
            continue;
        }

        // Preserve lists (but not horizontal rules)
        if is_unordered_list_marker(trimmed) || is_numbered_list_item(trimmed) {
            // Find the list marker and preserve indentation
            let indent = line.len() - line.trim_start().len();
            let indent_str = " ".repeat(indent);

            // For numbered lists, find the period and the space after it
            // For bullet lists, find the marker and the space after it
            let mut marker_end = indent;
            let mut content_start = indent;

            if trimmed.chars().next().is_some_and(char::is_numeric) {
                // Numbered list: find the period
                if let Some(period_pos) = line[indent..].find('.') {
                    marker_end = indent + period_pos + 1; // Include the period
                    content_start = marker_end;
                    // Skip any spaces after the period to find content start
                    // Use byte-based check since content_start is a byte index
                    // This is safe because space is ASCII (single byte)
                    while content_start < line.len() && line.as_bytes().get(content_start) == Some(&b' ') {
                        content_start += 1;
                    }
                }
            } else {
                // Bullet list: marker is single character
                marker_end = indent + 1; // Just the marker character
                content_start = marker_end;
                // Skip any spaces after the marker
                // Use byte-based check since content_start is a byte index
                // This is safe because space is ASCII (single byte)
                while content_start < line.len() && line.as_bytes().get(content_start) == Some(&b' ') {
                    content_start += 1;
                }
            }

            // Minimum indent for continuation lines (based on list marker, before checkbox)
            let min_continuation_indent = content_start;

            // Detect checkbox/task list markers: [ ], [x], [X]
            // GFM task lists work with both unordered and ordered lists
            let rest = &line[content_start..];
            if rest.starts_with("[ ] ") || rest.starts_with("[x] ") || rest.starts_with("[X] ") {
                marker_end = content_start + 3; // Include the checkbox `[ ]`
                content_start += 4; // Skip past `[ ] `
            }

            let marker = &line[indent..marker_end];

            // Collect all content for this list item (including continuation lines)
            // Preserve hard breaks (2 trailing spaces) while trimming excessive whitespace
            let mut list_content = vec![trim_preserving_hard_break(&line[content_start..])];
            i += 1;

            // Collect continuation lines (indented lines that are part of this list item)
            // Use the base marker indent (not checkbox-extended) for collection,
            // since users may indent continuations to the bullet level, not the checkbox level
            while i < lines.len() {
                let next_line = lines[i];
                let next_trimmed = next_line.trim();

                // Stop if we hit an empty line or another list item or special block
                if is_block_boundary(next_trimmed) {
                    break;
                }

                // Check if this line is indented (continuation of list item)
                let next_indent = next_line.len() - next_line.trim_start().len();
                if next_indent >= min_continuation_indent {
                    // This is a continuation line - add its content
                    // Preserve hard breaks while trimming excessive whitespace
                    let trimmed_start = next_line.trim_start();
                    list_content.push(trim_preserving_hard_break(trimmed_start));
                    i += 1;
                } else {
                    // Not indented enough, not part of this list item
                    break;
                }
            }

            // Join content, but respect hard breaks (lines ending with 2 spaces or backslash)
            // Hard breaks should prevent joining with the next line
            let combined_content = if options.preserve_breaks {
                list_content[0].clone()
            } else {
                // Check if any lines have hard breaks - if so, preserve the structure
                let has_hard_breaks = list_content.iter().any(|line| has_hard_break(line));
                if has_hard_breaks {
                    // Don't join lines with hard breaks - keep them separate with newlines
                    list_content.join("\n")
                } else {
                    join_reflow_lines(&list_content, options, None)
                }
            };

            // Calculate the proper indentation for continuation lines
            let trimmed_marker = marker;
            let continuation_spaces = if let Some(max_indent) = options.max_list_continuation_indent {
                // Cap the relative indent (past the nesting level) to max_indent,
                // then add back the nesting indent so nested items stay correct
                indent + (content_start - indent).min(max_indent)
            } else {
                content_start
            };

            // Adjust line length to account for list marker and space
            let prefix_length = indent + trimmed_marker.len() + 1;

            // Create adjusted options with reduced line length
            let adjusted_options = ReflowOptions {
                line_length: options.line_length.saturating_sub(prefix_length),
                ..options.clone()
            };

            let reflowed = reflow_line(&combined_content, &adjusted_options);
            for (j, reflowed_line) in reflowed.iter().enumerate() {
                if j == 0 {
                    result.push(format!("{indent_str}{trimmed_marker} {reflowed_line}"));
                } else {
                    // Continuation lines aligned with text after marker
                    let continuation_indent = " ".repeat(continuation_spaces);
                    result.push(format!("{continuation_indent}{reflowed_line}"));
                }
            }
            continue;
        }

        // Preserve tables
        if crate::utils::table_utils::TableUtils::is_potential_table_row(line) {
            result.push(line.to_string());
            i += 1;
            continue;
        }

        // Preserve reference definitions
        if trimmed.starts_with('[') && line.contains("]:") {
            result.push(line.to_string());
            i += 1;
            continue;
        }

        // A colon-led line opens a definition when a line of its block precedes
        // it. The paragraph collection below ends in front of such a line, so
        // a block's later marker lines arrive here one at a time and are kept
        // as written. The first line of a block is prose whatever it starts
        // with, and reflows as prose below.
        if is_definition_list_marker(trimmed) && has_block_line_above(&lines, i) {
            result.push(line.to_string());
            i += 1;
            continue;
        }

        // Check if this is a single line that doesn't need processing
        let mut is_single_line_paragraph = true;
        if i + 1 < lines.len() {
            let next_trimmed = lines[i + 1].trim();
            // Check if next line continues this paragraph
            if !is_block_boundary(next_trimmed) {
                is_single_line_paragraph = false;
            }
        }

        // If it's a single line that fits, just add it as-is
        if is_single_line_paragraph && line_fits(line, options) {
            result.push(line.to_string());
            i += 1;
            continue;
        }

        // For regular paragraphs, collect consecutive lines
        // Each part carries whether it closed at a hard break, which decides
        // whether the break is written back after the part is reflowed.
        let mut paragraph_parts: Vec<(String, bool)> = Vec::new();
        let mut current_part = vec![line];
        i += 1;

        // If preserve_breaks is true, treat each line separately
        if options.preserve_breaks {
            // Don't collect consecutive lines - just reflow this single line
            let hard_break_type = if line.strip_suffix('\r').unwrap_or(line).ends_with('\\') {
                Some("\\")
            } else if line.ends_with("  ") {
                Some("  ")
            } else {
                None
            };
            let reflowed = reflow_line(line, options);

            // Preserve hard breaks (two trailing spaces or backslash)
            if let Some(break_marker) = hard_break_type {
                if !reflowed.is_empty() {
                    let mut reflowed_with_break = reflowed;
                    let last_idx = reflowed_with_break.len() - 1;
                    if !has_hard_break(&reflowed_with_break[last_idx]) {
                        reflowed_with_break[last_idx].push_str(break_marker);
                    }
                    result.extend(reflowed_with_break);
                }
            } else {
                result.extend(reflowed);
            }
        } else {
            // Original behavior: collect consecutive lines into a paragraph.
            //
            // The whitespace inside a link, an image, a code span or an HTML tag
            // is structural, so a part never ends at a line break one of them
            // spans: ending it there leaves the newline inside the construct and
            // rewrites the document. The ranges are read off a parse of the
            // whole paragraph joined, since a construct opened on one line is
            // closed on a later one and an unterminated one is no construct at
            // all.
            //
            // Only one sentence per line starts a part in the middle of a
            // paragraph, so only that mode asks where the constructs are and
            // only there is the paragraph read ahead and parsed.
            let paragraph_start = i - 1;
            let paragraph_scan = options.sentence_per_line.then(|| {
                let mut paragraph_end = i;
                while paragraph_end < lines.len() && !is_block_boundary(lines[paragraph_end].trim()) {
                    paragraph_end += 1;
                }
                let joined_paragraph = lines[paragraph_start..paragraph_end].join(" ");
                let joined_atomic = sentence_structure(
                    &joined_paragraph,
                    options.defined_references.as_ref(),
                    options.sentence_syntax(),
                )
                .atomic;
                let mut line_starts = Vec::with_capacity(paragraph_end - paragraph_start);
                let mut line_offset = 0;
                for paragraph_line in &lines[paragraph_start..paragraph_end] {
                    line_starts.push(line_offset);
                    line_offset += paragraph_line.len() + 1;
                }
                (joined_atomic, line_starts)
            });

            while i < lines.len() {
                let prev_line = if !current_part.is_empty() {
                    current_part.last().unwrap()
                } else {
                    ""
                };
                let next_line = lines[i];
                let next_trimmed = next_line.trim();

                // Stop at empty lines or special blocks
                if is_block_boundary(next_trimmed) {
                    break;
                }

                // Check if previous line ends with hard break (two spaces or backslash)
                // or is a complete sentence in sentence_per_line mode
                let prev_trimmed = prev_line.trim();
                let abbreviations = get_abbreviations(&options.abbreviations);
                let ends_with_sentence = (prev_trimmed.ends_with('.')
                    || prev_trimmed.ends_with('!')
                    || prev_trimmed.ends_with('?')
                    || prev_trimmed.ends_with(".*")
                    || prev_trimmed.ends_with("!*")
                    || prev_trimmed.ends_with("?*")
                    || prev_trimmed.ends_with("._")
                    || prev_trimmed.ends_with("!_")
                    || prev_trimmed.ends_with("?_")
                    // Quote-terminated sentences (straight and curly quotes)
                    || prev_trimmed.ends_with(".\"")
                    || prev_trimmed.ends_with("!\"")
                    || prev_trimmed.ends_with("?\"")
                    || prev_trimmed.ends_with(".'")
                    || prev_trimmed.ends_with("!'")
                    || prev_trimmed.ends_with("?'")
                    || prev_trimmed.ends_with(".\u{201D}")
                    || prev_trimmed.ends_with("!\u{201D}")
                    || prev_trimmed.ends_with("?\u{201D}")
                    || prev_trimmed.ends_with(".\u{2019}")
                    || prev_trimmed.ends_with("!\u{2019}")
                    || prev_trimmed.ends_with("?\u{2019}")
                    // A CJK sentence closed by a bracket or a quote, as in
                    // `（已经完成。）`. The bare CJK enders are left to the reflow
                    // below, which splits a joined CJK paragraph into sentences
                    // of its own.
                    || ends_cjk_sentence_with_closer(prev_trimmed))
                    && !text_ends_with_abbreviation(
                        prev_trimmed.trim_end_matches(['*', '_', '"', '\'', '\u{201D}', '\u{2019}']),
                        &abbreviations,
                    )
                    && !text_ends_with_numbered_abbreviation(
                        prev_trimmed.trim_end_matches(['*', '_', '"', '\'', '\u{201D}', '\u{2019}']),
                        next_line,
                    );

                // The space that joins this line to the one before it, and
                // whether an atomic range of the parse spans it.
                let inside_construct = paragraph_scan.as_ref().is_some_and(|(joined_atomic, line_starts)| {
                    let join_offset = line_starts[i - paragraph_start] - 1;
                    joined_atomic
                        .iter()
                        .any(|&(start, end)| start <= join_offset && join_offset < end)
                });

                // A line that is one whole `$$...$$` expression is a display
                // block of its own, so it is a part of its own: the part before
                // it closes, and a new one opens after it. A line touched by a
                // code span crossing one of its boundaries is code, not such a
                // block. The previous line is the one before `next_line` in
                // `lines`.
                let ends_at_hard_break = has_hard_break(prev_line);
                if ends_at_hard_break
                    || (is_self_contained_display_math_line(prev_line) && !inside_code_span[i - 1])
                    || (is_self_contained_display_math_line(next_line) && !inside_code_span[i])
                    || (options.sentence_per_line && ends_with_sentence && !inside_construct)
                {
                    // Start a new part after hard break, display math or complete sentence
                    paragraph_parts.push((join_reflow_lines(&current_part, options, None), ends_at_hard_break));
                    current_part = vec![next_line];
                } else {
                    current_part.push(next_line);
                }
                i += 1;
            }

            // Add the last part
            if !current_part.is_empty() {
                if current_part.len() == 1 {
                    // Single line, don't add trailing space
                    paragraph_parts.push((current_part[0].to_string(), false));
                } else {
                    paragraph_parts.push((join_reflow_lines(&current_part, options, None), false));
                }
            }

            // Reflow each part separately, preserving hard breaks
            for (j, (part, ends_at_hard_break)) in paragraph_parts.iter().enumerate() {
                let reflowed = reflow_line(part, options);
                result.extend(reflowed);

                // Preserve hard break by ensuring last line of part ends with hard break marker
                // Use two spaces as the default hard break format for reflows
                // But don't add hard breaks in sentence_per_line mode - lines are already separate
                // A part that closed at a display-math line ends at no hard break
                // and gets no marker.
                if *ends_at_hard_break
                    && j < paragraph_parts.len() - 1
                    && !result.is_empty()
                    && !options.sentence_per_line
                {
                    let last_idx = result.len() - 1;
                    if !has_hard_break(&result[last_idx]) {
                        result[last_idx].push_str("  ");
                    }
                }
            }
        }
    }

    // `lines()` yields nothing after the final newline, so it is restored
    // after the join, even when the last line is blank.
    let mut result_text = result.join("\n");
    if content.ends_with('\n') {
        result_text.push('\n');
    }
    result_text
}

/// Information about a reflowed paragraph
#[derive(Debug, Clone)]
pub struct ParagraphReflow {
    /// Starting byte offset of the paragraph in the original content
    pub start_byte: usize,
    /// Ending byte offset of the paragraph in the original content
    pub end_byte: usize,
    /// The reflowed text for this paragraph
    pub reflowed_text: String,
}

/// A collected blockquote line used for style-preserving reflow.
///
/// The invariant `is_explicit == true` iff `prefix.is_some()` is enforced by the
/// constructors. Use [`BlockquoteLineData::explicit`] or [`BlockquoteLineData::lazy`]
/// rather than constructing the struct directly.
#[derive(Debug, Clone)]
pub struct BlockquoteLineData {
    /// Trimmed content without the `> ` prefix.
    pub(crate) content: String,
    /// Whether this line carries an explicit blockquote marker.
    pub(crate) is_explicit: bool,
    /// Full blockquote prefix (e.g. `"> "`, `"> > "`). `None` for lazy continuation lines.
    pub(crate) prefix: Option<String>,
}

impl BlockquoteLineData {
    /// Create an explicit (marker-bearing) blockquote line.
    pub fn explicit(content: String, prefix: String) -> Self {
        Self {
            content,
            is_explicit: true,
            prefix: Some(prefix),
        }
    }

    /// Create a lazy continuation line (no blockquote marker).
    pub fn lazy(content: String) -> Self {
        Self {
            content,
            is_explicit: false,
            prefix: None,
        }
    }
}

/// Style for blockquote continuation lines after reflow.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockquoteContinuationStyle {
    Explicit,
    Lazy,
}

/// Determine the continuation style for a blockquote paragraph from its collected lines.
///
/// The first line is always explicit (it carries the marker), so only continuation
/// lines (index 1+) are counted. Ties resolve to `Explicit`.
///
/// When the slice has only one element (no continuation lines to inspect), both
/// counts are zero and the tie-breaking rule returns `Explicit`.
pub fn blockquote_continuation_style(lines: &[BlockquoteLineData]) -> BlockquoteContinuationStyle {
    let mut explicit_count = 0usize;
    let mut lazy_count = 0usize;

    for line in lines.iter().skip(1) {
        if line.is_explicit {
            explicit_count += 1;
        } else {
            lazy_count += 1;
        }
    }

    if explicit_count > 0 && lazy_count == 0 {
        BlockquoteContinuationStyle::Explicit
    } else if lazy_count > 0 && explicit_count == 0 {
        BlockquoteContinuationStyle::Lazy
    } else if explicit_count >= lazy_count {
        BlockquoteContinuationStyle::Explicit
    } else {
        BlockquoteContinuationStyle::Lazy
    }
}

/// Determine the dominant blockquote prefix for a paragraph.
///
/// The most frequently occurring explicit prefix wins. Ties are broken by earliest
/// first appearance. Falls back to `fallback` when no explicit lines are present.
pub fn dominant_blockquote_prefix(lines: &[BlockquoteLineData], fallback: &str) -> String {
    let mut counts: std::collections::HashMap<String, (usize, usize)> = std::collections::HashMap::new();

    for (idx, line) in lines.iter().enumerate() {
        let Some(prefix) = line.prefix.as_ref() else {
            continue;
        };
        counts
            .entry(prefix.clone())
            .and_modify(|entry| entry.0 += 1)
            .or_insert((1, idx));
    }

    counts
        .into_iter()
        .max_by(|(_, (count_a, first_idx_a)), (_, (count_b, first_idx_b))| {
            count_a.cmp(count_b).then_with(|| first_idx_b.cmp(first_idx_a))
        })
        .map_or_else(|| fallback.to_string(), |(prefix, _)| prefix)
}

/// Whether a reflowed blockquote content line must carry an explicit prefix.
///
/// Lines that would start a new block structure (headings, fences, lists, etc.)
/// cannot safely use lazy continuation syntax.
pub(crate) fn should_force_explicit_blockquote_line(content_line: &str) -> bool {
    let trimmed = content_line.trim_start();
    trimmed.starts_with('>')
        || trimmed.starts_with('#')
        || trimmed.starts_with("```")
        || trimmed.starts_with("~~~")
        || is_unordered_list_marker(trimmed)
        || is_numbered_list_item(trimmed)
        || is_horizontal_rule(trimmed)
        || is_definition_list_marker(trimmed)
        || (trimmed.starts_with('[') && trimmed.contains("]:"))
        || trimmed.starts_with(":::")
        || (trimmed.starts_with('<')
            && !trimmed.starts_with("<http")
            && !trimmed.starts_with("<https")
            && !trimmed.starts_with("<mailto:"))
}

/// Reflow blockquote content lines and apply continuation style.
///
/// Segments separated by hard breaks are reflowed independently. The output lines
/// receive blockquote prefixes according to `continuation_style`: the first line and
/// any line that would start a new block structure always get an explicit prefix;
/// other lines follow the detected style.
///
/// Returns the styled, reflowed lines (without a trailing newline).
pub fn reflow_blockquote_content(
    lines: &[BlockquoteLineData],
    explicit_prefix: &str,
    continuation_style: BlockquoteContinuationStyle,
    options: &ReflowOptions,
) -> Vec<String> {
    reflow_blockquote_with_footnotes(lines, explicit_prefix, continuation_style, options, None)
}

pub(crate) fn reflow_blockquote_with_footnotes(
    lines: &[BlockquoteLineData],
    explicit_prefix: &str,
    continuation_style: BlockquoteContinuationStyle,
    options: &ReflowOptions,
    footnotes: Option<&HashSet<String>>,
) -> Vec<String> {
    let content_strs: Vec<&str> = lines.iter().map(|l| l.content.as_str()).collect();
    let ends_in_code_span = lines_ending_in_code_span(&content_strs);
    let segments = split_into_segments_strs(&content_strs, &ends_in_code_span);
    let mut reflowed_content_lines: Vec<String> = Vec::new();

    for segment in segments {
        let hard_break_type = segment.last().and_then(|&(line, in_code_span)| {
            let line = line.strip_suffix('\r').unwrap_or(line);
            if in_code_span {
                None
            } else if line.ends_with('\\') {
                Some("\\")
            } else if line.ends_with("  ") {
                Some("  ")
            } else {
                None
            }
        });

        let pieces: Vec<&str> = segment
            .iter()
            .map(|&(line, in_code_span)| {
                if in_code_span {
                    line
                } else if let Some(l) = line.strip_suffix('\\') {
                    l.trim_end_matches(is_breakable_whitespace)
                } else if let Some(l) = line.strip_suffix("  ") {
                    l.trim_end_matches(is_breakable_whitespace)
                } else {
                    line.trim_end_matches(is_breakable_whitespace)
                }
            })
            .collect();

        let segment_text = join_reflow_lines(&pieces, options, footnotes);
        let segment_text = trim_breakable_whitespace(&segment_text);
        if segment_text.is_empty() {
            continue;
        }

        let mut segment_options = options.clone();
        if options.sentence_pack
            && !reflowed_content_lines.is_empty()
            && !should_force_explicit_blockquote_line(segment_text)
        {
            segment_options.first_line_length = None;
        }
        let mut reflowed = reflow_line_with_footnotes(segment_text, &segment_options, footnotes);
        if let Some(break_marker) = hard_break_type
            && !reflowed.is_empty()
        {
            let last_idx = reflowed.len() - 1;
            if !has_hard_break(&reflowed[last_idx]) {
                reflowed[last_idx].push_str(break_marker);
            }
        }
        reflowed_content_lines.extend(reflowed);
    }

    let mut styled_lines: Vec<String> = Vec::new();
    for (idx, line) in reflowed_content_lines.iter().enumerate() {
        let force_explicit = idx == 0
            || continuation_style == BlockquoteContinuationStyle::Explicit
            || should_force_explicit_blockquote_line(line);
        if force_explicit {
            styled_lines.push(format!("{explicit_prefix}{line}"));
        } else {
            styled_lines.push(line.clone());
        }
    }

    styled_lines
}

fn is_blockquote_content_boundary(content: &str) -> bool {
    let trimmed = content.trim();
    trimmed.is_empty()
        || is_block_boundary(trimmed)
        // Removing indentation could expose an underline under the previous line.
        || is_setext_or_thematic(trimmed)
        || crate::utils::table_utils::TableUtils::is_potential_table_row(content)
        || trimmed.starts_with(":::")
        || crate::utils::is_template_directive_only(content)
        || is_standalone_attr_list(content)
        || is_snippet_block_delimiter(content)
}

/// Split a quote's paragraph lines into the segments its hard breaks and
/// display-math lines separate, pairing each line with whether it ends inside
/// a code span, where trailing whitespace is code and no hard break.
fn split_into_segments_strs<'a>(lines: &[&'a str], ends_in_code_span: &[bool]) -> Vec<Vec<(&'a str, bool)>> {
    let mut segments = Vec::new();
    let mut current = Vec::new();
    // The lines are the quote's own content, so a code span runs across them
    // as it does across the content joined by its line breaks. A trailing
    // empty line has no entry and is never an expression either.
    let inside_code_span = lines_touching_multiline_code_span(&lines.join("\n"));

    for (idx, &line) in lines.iter().enumerate() {
        // A line that is one whole `$$...$$` expression is a display block of
        // its own, so it is a segment of its own: it closes the segment above
        // it and closes again on itself. A line touched by a code span
        // crossing one of its boundaries is code, not such a block.
        let is_display_math =
            is_self_contained_display_math_line(line) && !inside_code_span.get(idx).is_some_and(|&inside| inside);
        if is_display_math && !current.is_empty() {
            segments.push(std::mem::take(&mut current));
        }
        current.push((line, ends_in_code_span[idx]));
        if (has_hard_break(line) && !ends_in_code_span[idx]) || is_display_math {
            segments.push(std::mem::take(&mut current));
        }
    }

    if !current.is_empty() {
        segments.push(current);
    }

    segments
}

/// A paragraph spans whole lines. Editors can use these zero-based line
/// bounds directly, while byte-oriented callers can measure the same span.
pub(crate) struct ReflowPlan {
    pub lines: std::ops::Range<usize>,
    /// Keep the bounds of a protected paragraph so the editor can skip
    /// every warning in it without walking the paragraph again.
    pub text: Option<String>,
}

impl ReflowPlan {
    fn new(lines: std::ops::Range<usize>, mut text: String, trailing_newline: bool) -> Self {
        // Keep the following line separate without adding a newline at EOF.
        if trailing_newline {
            if !text.ends_with('\n') {
                text.push('\n');
            }
        } else {
            text.truncate(text.trim_end_matches('\n').len());
        }
        Self {
            lines,
            text: Some(text),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ReflowLine {
    Prose,
    Protected,
    EndsInCodeSpan,
}

/// Source lines shared by all manual paragraph edits in one document.
pub(crate) struct ReflowSource<'a> {
    pub lines: &'a [&'a str],
    context: Vec<ReflowLine>,
    front_matter_end: usize,
    final_newline: bool,
}

impl<'a> ReflowSource<'a> {
    pub(crate) fn new(text: &str, lines: &'a [&'a str], flavor: crate::config::MarkdownFlavor) -> Self {
        // A fence in a YAML scalar or a Kramdown comment must not change
        // how the Markdown following it is parsed. Check for a second
        // leading mark here too, so it cannot expose editable metadata.
        let front_matter_end = crate::rules::front_matter_utils::FrontMatterUtils::front_matter_boundary(
            crate::utils::bom::strip_bom(text),
        )
        .map_or(0, |(_, end)| end);
        let starts: Vec<_> = std::iter::once(0)
            .chain(memchr::memchr_iter(b'\n', text.as_bytes()).map(|i| i + 1))
            .collect();
        let body_start = starts.get(front_matter_end).copied().unwrap_or(text.len());
        let mut context = vec![ReflowLine::Prose; lines.len()];
        let body = &text[body_start..];
        let obsidian = (flavor == crate::config::MarkdownFlavor::Obsidian && body.contains("%%"))
            .then(|| crate::lint_context::ObsidianFenceInput::new(text));
        let mut input = std::borrow::Cow::Borrowed(body);
        if let Some(obsidian) = &obsidian {
            if let Some(masked) = &obsidian.masked {
                input = std::borrow::Cow::Borrowed(&masked[body_start..]);
            }
            // Reflow replaces whole lines, including any inline comments.
            for &(start, end) in &obsidian.comments {
                let first = starts[1..].partition_point(|&offset| offset <= start);
                let last = starts[1..].partition_point(|&offset| offset < end);
                context[first..=last].fill(ReflowLine::Protected);
            }
        }
        if flavor.supports_kramdown_syntax() && body.contains("{::") {
            let (masked, extensions) = crate::lint_context::LintContext::kramdown_reflow_input(body);
            for (line, inside) in context[front_matter_end..].iter_mut().zip(extensions) {
                if inside {
                    *line = ReflowLine::Protected;
                }
            }
            input = std::borrow::Cow::Owned(masked);
        }

        // Classify whole blocks once per document. Their interior lines can
        // look like prose, and either end of a proposed edit can touch one.
        let line_at = |byte| starts[1..].partition_point(|&offset| offset <= body_start + byte);
        let mut options = crate::utils::parser_options::rumdl_parser_options_for(&input);
        // Read backticks even where math delimiters could hide them.
        options.remove(Options::ENABLE_MATH);
        for (event, range) in crate::utils::parser_options::document_events(&input, options) {
            match event {
                Event::Start(Tag::CodeBlock(_) | Tag::Heading { .. } | Tag::HtmlBlock) => {
                    context[line_at(range.start)..=line_at(range.end.saturating_sub(1))].fill(ReflowLine::Protected);
                }
                Event::Code(_) => {
                    for line in &mut context[line_at(range.start)..line_at(range.end)] {
                        if *line == ReflowLine::Prose {
                            *line = ReflowLine::EndsInCodeSpan;
                        }
                    }
                }
                _ => {}
            }
        }
        Self {
            lines,
            context,
            front_matter_end,
            final_newline: text.ends_with('\n'),
        }
    }

    pub(crate) fn has_newline_after(&self, lines: &std::ops::Range<usize>) -> bool {
        lines.end < self.lines.len() || self.final_newline
    }

    fn quote_break(&self, idx: usize) -> bool {
        has_hard_break(self.lines[idx]) && self.context[idx] == ReflowLine::Prose
    }

    fn can_reflow_quote(&self, span: &std::ops::Range<usize>) -> bool {
        let context = &self.context;
        if span.start > 0 && context[span.start - 1] == ReflowLine::EndsInCodeSpan {
            return false;
        }
        for i in span.clone() {
            match context[i] {
                ReflowLine::Protected => return false,
                ReflowLine::EndsInCodeSpan => {
                    // A partial span cannot be reflowed. Readers also disagree
                    // about indentation after the optional quote marker space.
                    if i + 1 == span.end {
                        return false;
                    }
                    let next = self.lines[i + 1];
                    let content = crate::utils::blockquote::parse_blockquote_prefix(next).map_or(next, |q| q.content);
                    if content.starts_with([' ', '\t']) {
                        return false;
                    }
                }
                ReflowLine::Prose => {}
            }
        }
        true
    }
}

fn blockquote_paragraph_at_line(
    source: &ReflowSource<'_>,
    target_idx: usize,
) -> Option<(std::ops::Range<usize>, Vec<BlockquoteLineData>)> {
    let lines = source.lines;
    let (anchor, level) = (source.front_matter_end..=target_idx)
        .rev()
        .take_while(|&i| source.context[i] != ReflowLine::Protected && !lines[i].trim().is_empty())
        .find_map(|i| crate::utils::blockquote::parse_blockquote_prefix(lines[i]).map(|q| (i, q.nesting_level)))?;
    let context = &source.context;

    // Only explicit markers can start the edit. Cross lazy continuations
    // while looking for an earlier marker at the same nesting level.
    let mut para_start = anchor;
    for i in (source.front_matter_end..anchor).rev() {
        if context[i] == ReflowLine::Protected || source.quote_break(i) {
            break;
        }
        if let Some(parsed) = crate::utils::blockquote::parse_blockquote_prefix(lines[i]) {
            if parsed.nesting_level != level || is_blockquote_content_boundary(parsed.content) {
                break;
            }
            para_start = i;
        } else if is_blockquote_content_boundary(lines[i].trim_start()) {
            break;
        }
    }

    // Preserve trailing whitespace until the reflower distinguishes hard
    // breaks from literal whitespace inside a multiline code span.
    let mut line_data = Vec::new();
    let mut idx = para_start;
    while idx < lines.len() {
        if context[idx] == ReflowLine::Protected || (idx > para_start && source.quote_break(idx - 1)) {
            break;
        }

        let line = lines[idx];
        if line.trim().is_empty() {
            break;
        }

        if let Some(parsed) = crate::utils::blockquote::parse_blockquote_prefix(line) {
            if parsed.nesting_level != level || is_blockquote_content_boundary(parsed.content) {
                break;
            }
            line_data.push(BlockquoteLineData::explicit(
                parsed.content.to_string(),
                parsed.prefix.to_string(),
            ));
            idx += 1;
            continue;
        }

        let lazy_content = line.trim_start_matches(is_breakable_whitespace);
        if is_blockquote_content_boundary(lazy_content) {
            break;
        }

        line_data.push(BlockquoteLineData::lazy(lazy_content.to_string()));
        idx += 1;
    }

    (target_idx < idx).then_some((para_start..idx, line_data))
}

fn reflow_quoted_lines(line_data: &[BlockquoteLineData], options: &ReflowOptions) -> Vec<String> {
    let explicit_prefix = dominant_blockquote_prefix(line_data, "> ");
    let continuation_style = blockquote_continuation_style(line_data);

    let adjusted_line_length = options
        .line_length
        .saturating_sub(display_len(&explicit_prefix, options.length_mode))
        .max(1);

    let adjusted_options = if options.sentence_pack && continuation_style == BlockquoteContinuationStyle::Lazy {
        ReflowOptions {
            first_line_length: if options.line_length == 0 || options.line_length == usize::MAX {
                None
            } else {
                Some(adjusted_line_length)
            },
            ..options.clone()
        }
    } else {
        ReflowOptions {
            line_length: adjusted_line_length,
            first_line_length: None,
            ..options.clone()
        }
    };

    reflow_blockquote_content(line_data, &explicit_prefix, continuation_style, &adjusted_options)
}

/// Reflow a single paragraph at the specified line number
///
/// This function finds the paragraph containing the given line number,
/// reflows it according to the specified line length, and returns
/// information about the paragraph location and its reflowed text.
///
/// # Arguments
///
/// * `content` - The full document content
/// * `line_number` - The 1-based line number within the paragraph to reflow
/// * `line_length` - The target line length for reflowing
///
/// # Returns
///
/// Returns `Some(ParagraphReflow)` if a paragraph was found and reflowed,
/// or `None` if the line number is out of bounds or the content at that
/// line shouldn't be reflowed (e.g., code blocks, headings, etc.)
pub fn reflow_paragraph_at_line(content: &str, line_number: usize, line_length: usize) -> Option<ParagraphReflow> {
    reflow_paragraph_at_line_with_mode(content, line_number, line_length, ReflowLengthMode::default())
}

/// Reflow a paragraph at the given line with a specific length mode.
pub fn reflow_paragraph_at_line_with_mode(
    content: &str,
    line_number: usize,
    line_length: usize,
    length_mode: ReflowLengthMode,
) -> Option<ParagraphReflow> {
    let options = ReflowOptions {
        line_length,
        length_mode,
        ..Default::default()
    };
    reflow_paragraph_at_line_with_options(content, line_number, &options)
}

/// Reflow a paragraph at the given line using the provided options.
///
/// Shares paragraph selection with the LSP "Reflow paragraph" action.
/// The returned range addresses the original input and excludes a leading
/// byte order mark.
///
/// # Returns
///
/// Returns `Some(ParagraphReflow)` with byte offsets and reflowed text, or `None`
/// if the line is out of bounds or sits inside a non-reflow-able construct.
pub fn reflow_paragraph_at_line_with_options(
    content: &str,
    line_number: usize,
    options: &ReflowOptions,
) -> Option<ParagraphReflow> {
    if line_number == 0 {
        return None;
    }
    let body = crate::utils::bom::strip_bom(content);
    let lines: Vec<_> = body.lines().collect();
    let source = ReflowSource::new(body, &lines, crate::config::MarkdownFlavor::Standard);
    let result = reflow_paragraph_in_lines(&source, line_number, options)?;
    // Measure the original spellings of the line endings, including both
    // bytes of CRLF and any unterminated last line.
    let mut original = body.split_inclusive('\n');
    let start_byte =
        crate::utils::bom::bom_len(content) + original.by_ref().take(result.lines.start).map(str::len).sum::<usize>();
    let end_byte = start_byte + original.take(result.lines.len()).map(str::len).sum::<usize>();
    Some(ParagraphReflow {
        start_byte,
        end_byte,
        reflowed_text: result.text?,
    })
}

/// Reflow a 1-based line in a document already split with `str::lines`.
pub(crate) fn reflow_paragraph_in_lines(
    source: &ReflowSource<'_>,
    line_number: usize,
    options: &ReflowOptions,
) -> Option<ReflowPlan> {
    let lines = source.lines;
    let target_idx = line_number.checked_sub(1)?;
    // A code block may have a warning on every line. Reject those targets
    // before searching for a quote marker or expanding a prose paragraph.
    if target_idx < source.front_matter_end || *source.context.get(target_idx)? == ReflowLine::Protected {
        return None;
    }

    // Handle blockquote paragraphs (including lazy continuation lines) with
    // style-preserving output.
    if let Some((span, data)) = blockquote_paragraph_at_line(source, target_idx) {
        if !source.can_reflow_quote(&span) {
            return Some(ReflowPlan {
                lines: span,
                text: None,
            });
        }
        let styled = reflow_quoted_lines(&data, options);
        let trailing_newline = source.has_newline_after(&span);
        return (!styled.is_empty()).then(|| ReflowPlan::new(span, styled.join("\n"), trailing_newline));
    }

    let boundary = |idx: usize| {
        let line = lines[idx];
        source.context[idx] == ReflowLine::Protected || is_paragraph_boundary(line.trim(), line)
    };
    if boundary(target_idx) {
        return None;
    }

    let mut span = target_idx..target_idx + 1;
    while span.start > 0 && !boundary(span.start - 1) {
        span.start -= 1;
    }
    while span.end < lines.len() && !boundary(span.end) {
        span.end += 1;
    }
    // Without a blank line after TOML or JSON, expansion can include the
    // closing delimiter. Reject that whole group of warnings together.
    if span.start < source.front_matter_end {
        return Some(ReflowPlan {
            lines: span,
            text: None,
        });
    }
    let paragraph = lines[span.clone()].join("\n");
    let trailing_newline = source.has_newline_after(&span);
    Some(ReflowPlan::new(
        span,
        reflow_markdown(&paragraph, options),
        trailing_newline,
    ))
}

/// Decomposes a raw inline code span string into its inner content and backtick marker.
///
/// For example, `decompose_code_span("`code`")` returns `Some(("code", "`"))`.
/// If the input is not a valid code span (e.g., it doesn't start and end with the
/// same number of backticks), returns `None`.
fn decompose_code_span(raw: &str) -> Option<(&str, &str)> {
    let marker_len = raw.bytes().take_while(|&b| b == b'`').count();
    if marker_len == 0 {
        return None;
    }
    let marker = &raw[..marker_len];
    if raw.len() < marker_len * 2 {
        return None;
    }
    let content = &raw[marker_len..raw.len() - marker_len];
    Some((content, marker))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visual_width_matches_unicode_width_across_ascii_and_line_endings() {
        for first in 0..=127u8 {
            for second in 0..=127u8 {
                let bytes = [first, second];
                let text = std::str::from_utf8(&bytes).unwrap();
                assert_eq!(display_len(text, ReflowLengthMode::Visual), text.width(), "{text:?}");
            }
        }
        for text in ["a\r\nb", "a\u{301}", "界", "👩‍💻"] {
            assert_eq!(display_len(text, ReflowLengthMode::Visual), text.width(), "{text:?}");
        }
    }

    #[test]
    fn sentence_ranges_trim_only_breakable_whitespace_and_keep_real_boundaries() {
        let split = |text: &str| split_into_sentences(text, None, true, CjkSoftBreak::Space);
        assert!(split(" \t\r\n").is_empty());
        assert_eq!(
            split("  A [link](path)\nwith `code`  "),
            ["A [link](path)\nwith `code`"]
        );
        assert_eq!(split(" \u{a0}word\u{a0} "), ["\u{a0}word\u{a0}"]);
        for end in [".", "!", "?", "。", "！", "？"] {
            let first = format!("First sentence{end}");
            assert_eq!(
                split(&format!("{first} Second sentence")),
                [first, "Second sentence".into()]
            );
        }
    }

    #[test]
    fn source_sentence_breaks_respect_custom_abbreviations_and_atomic_constructs() {
        let custom = Some(vec!["Widget".to_string()]);
        assert_eq!(
            join_sentence_lines(
                &["Use Widget.", "then retry."],
                CjkSoftBreak::Space,
                &custom,
                SentenceSyntax::default(),
                None,
            ),
            "Use Widget. then retry."
        );
        for lines in [
            vec!["Read `literal.", "text` here."],
            vec!["Read [literal.", "text](url) here."],
            vec!["Read <span title=\"literal.", "text\"> here."],
        ] {
            assert_eq!(
                join_sentence_lines(&lines, CjkSoftBreak::Space, &None, SentenceSyntax::default(), None),
                lines.join(" ")
            );
        }
        assert_eq!(
            join_sentence_lines(
                &["First sentence.", "lowercase follows."],
                CjkSoftBreak::Space,
                &None,
                SentenceSyntax::default(),
                None,
            ),
            "First sentence.\nlowercase follows."
        );
    }

    #[test]
    fn double_spaced_sentence_lines_put_two_spaces_only_where_a_break_ends_a_sentence() {
        let join = |lines: &[&str], cjk| {
            join_double_spaced_sentence_lines(lines, cjk, &None, SentenceSyntax::default(), None, None)
        };
        assert_eq!(
            join(&["First sentence.", "Second one."], CjkSoftBreak::Space),
            "First sentence.  Second one."
        );
        assert_eq!(
            join(&["Is it?", "It is!", "Done."], CjkSoftBreak::Space),
            "Is it?  It is!  Done."
        );
        // A closing quote ends the sentence with it
        assert_eq!(
            join(&["He said “done.”", "Then he left."], CjkSoftBreak::Space),
            "He said “done.”  Then he left."
        );
        // A full stop inside parentheses does not end the outer sentence for
        // the splitter, so its break is one space, as sentence-per-line keeps
        // no break there either
        assert_eq!(
            join(&["Then (he left.)", "End."], CjkSoftBreak::Space),
            "Then (he left.) End."
        );
        // A break inside a sentence, or after an abbreviation, is one space
        assert_eq!(
            join(&["A sentence that", "goes on."], CjkSoftBreak::Space),
            "A sentence that goes on."
        );
        assert_eq!(
            join(&["Ask e.g.", "the team."], CjkSoftBreak::Space),
            "Ask e.g. the team."
        );
        // CJK sentence enders take no extra space
        assert_eq!(
            join(&["完成了。", "下一句。"], CjkSoftBreak::Space),
            "完成了。 下一句。"
        );
        assert_eq!(join(&["完成了。", "下一句。"], CjkSoftBreak::Join), "完成了。下一句。");
    }

    #[test]
    fn gap_separator_keeps_two_spaces_only_after_a_sentence_end() {
        let abbreviations = get_abbreviations(&None);
        for (prefix, gap, expected) in [
            ("It ended.", "  ", "  "),
            ("It ended.)", "   ", "  "),
            ("**It ended.**", "  ", "  "),
            ("**It goes**", "  ", " "),
            ("It ended.", " ", " "),
            ("It goes", "  ", " "),
            ("Ask Dr.", "  ", " "),
            ("Use log.*", "  ", " "),
            ("Ask **A.**", "  ", " "),
        ] {
            let text = format!("{prefix}{gap}Next");
            let elements = [Element::Text(text)];
            let spacing = ParagraphSpacing::new(&elements, abbreviations.clone(), None, None);
            assert_eq!(
                spacing.separator(0, prefix.len() + gap.len(), gap),
                expected,
                "{prefix}"
            );
        }
    }

    #[test]
    fn breakable_words_come_with_the_gaps_before_them() {
        assert_eq!(
            split_breakable_words_with_gaps(" One.  Two\tthree  "),
            vec![("One.", " "), ("Two", "  "), ("three", "\t")]
        );
        assert_eq!(split_breakable_words_with_gaps("word"), vec![("word", "")]);
        assert!(split_breakable_words_with_gaps("  ").is_empty());
    }

    /// `preserves_content` is the last line of defense against a reflow writing
    /// corrupted prose into a file, so it has to actually reject the ways a
    /// reflow can go wrong - not merely accept the ways it can go right.
    #[test]
    fn preserves_content_accepts_whitespace_changes_and_rejects_the_rest() {
        let accepted: &[(&str, &[&str])] = &[
            ("one two three", &["one two three"]),
            ("one two three", &["one two", "three"]),
            ("one two three", &["one", "two", "three"]),
            // Collapsing runs of whitespace and dropping trailing whitespace
            ("one   two  ", &["one two"]),
            // A script written without spaces has to break somewhere
            ("日本語のテキスト", &["日本語の", "テキスト"]),
            // Markers move to the line their content moved to
            ("_First. Second._", &["_First.", "Second._"]),
        ];
        for (original, reflowed) in accepted {
            let reflowed: Vec<String> = reflowed.iter().map(ToString::to_string).collect();
            assert!(
                preserves_content(original, &reflowed),
                "{original:?} -> {reflowed:?} only moves whitespace"
            );
        }

        let rejected: &[(&str, &[&str])] = &[
            // Dropped
            ("one two three", &["one two"]),
            // Invented
            ("one two", &["one two three"]),
            // Reordered
            ("one two", &["two one"]),
            // Duplicated
            ("_First. Second._", &["_First._", "_Second._"]),
            // Two words glued into one
            ("alpha and beta", &["alpha", "andbeta"]),
            // A space deleted around punctuation
            ("mot suivant : autre", &["mot suivant: autre"]),
        ];
        for (original, reflowed) in rejected {
            let reflowed: Vec<String> = reflowed.iter().map(ToString::to_string).collect();
            assert!(
                !preserves_content(original, &reflowed),
                "{original:?} -> {reflowed:?} changes the text, not just its line breaks"
            );
        }
    }

    /// Indentation starting the text is no indented code block: the spans
    /// after it are read, and their offsets point into the text as given.
    #[test]
    fn nested_structure_reads_past_indentation_starting_the_text() {
        for indent in ["    ", "\t", "      "] {
            let text = format!("{indent}run `cargo  test` now");
            let start = text.find('`').unwrap();
            let end = text.rfind('`').unwrap() + 1;
            assert_eq!(
                nested_structure(&text, None, AttrLists::Prose, DollarMath::default()).code_spans,
                vec![(start, end)],
                "{text:?}"
            );
        }
        assert!(!code_span_runs_into_indentation(&["    `cargo test", "--all`"]));
        assert!(code_span_runs_into_indentation(&["`cargo", "test", "\t--all`"]));
        assert!(code_span_runs_into_indentation(&["    `cargo test", "  --all`"]));
    }

    /// The flags read a whole document, where indentation starting it does
    /// open an indented code block, and a backtick in code opens no span.
    #[test]
    fn lines_touching_multiline_code_span_reads_an_indented_code_block_as_code() {
        assert_eq!(
            lines_touching_multiline_code_span("    `a\n    $$x`$$\n"),
            [false, false]
        );
        assert_eq!(lines_touching_multiline_code_span("Run `a\n$$x`$$\n"), [true, true]);
    }

    /// A rejected reflow leaves the line alone rather than writing the damage.
    #[test]
    fn reflow_line_falls_back_to_the_input_when_content_would_change() {
        let options = ReflowOptions {
            line_length: 40,
            ..Default::default()
        };
        let line = "one two three four five six seven eight nine ten";

        assert!(preserves_content(line, &reflow_line(line, &options)));
        assert_eq!(reflow_line(line, &options), reflow_line_unchecked(line, &options, None));
    }

    #[test]
    fn byte_budget_keeps_whole_characters_and_uses_the_last_accepted_space() {
        let clause = "alpha, beta 🙂 then";
        for budget in 12..=14 {
            assert_eq!(
                split_at_clause_punctuation(
                    clause,
                    budget,
                    std::iter::empty(),
                    &[],
                    ReflowLengthMode::Bytes,
                    CjkSoftBreak::Space,
                    |_, _| true
                ),
                Some(("alpha,", "beta 🙂 then")),
            );
        }
        let text = "one two   three four";
        for (limit, expected) in [
            (7, ("one two", "three four")),
            (9, ("one two", "three four")),
            (15, ("one two   three", "four")),
        ] {
            assert_eq!(
                split_at_last_space(text, limit, std::iter::empty(), &[], ReflowLengthMode::Bytes, |_, _| {
                    true
                }),
                Some(expected)
            );
        }
        assert_eq!(
            split_at_last_space(
                text,
                15,
                std::iter::empty(),
                &[],
                ReflowLengthMode::Bytes,
                |_, rest| rest != "four"
            ),
            Some(("one two", "three four"))
        );
    }

    #[test]
    fn cascade_split_line_handles_a_very_long_line_without_overflowing() {
        // A single line of thousands of words once drove `cascade_split_line`
        // into deep recursion (stack overflow / hang). The iterative version
        // must complete and split it into many lines that each fit the width and
        // that together preserve every word. The test finishing at all is the
        // core assertion (no stack overflow); the content checks guard behavior.
        let words: Vec<String> = (0..4000).map(|i| format!("word{i}")).collect();
        let line = words.join(" ");

        let options = ReflowOptions {
            line_length: 80,
            length_mode: ReflowLengthMode::Chars,
            ..Default::default()
        };
        let out = cascade_split_line(&line, &options, None);

        assert!(out.len() > 1, "a very long line should split into many lines");
        for segment in &out {
            assert!(
                display_len(segment, ReflowLengthMode::Chars) <= 80 || !segment.contains(' '),
                "each wrapped line should fit the width (or be a single unbreakable token)"
            );
        }
        // Every original word survives, in order.
        let rejoined = out.join(" ");
        let original_words: Vec<&str> = line.split(' ').collect();
        let result_words: Vec<&str> = rejoined.split_whitespace().collect();
        assert_eq!(original_words, result_words, "reflow must preserve all words in order");
    }

    /// Unit test for private helper function text_ends_with_abbreviation()
    ///
    /// This test stays inline because it tests a private function.
    /// All other tests (public API, integration tests) are in tests/utils/text_reflow_test.rs
    #[test]
    fn test_helper_function_text_ends_with_abbreviation() {
        // Test the helper function directly
        let abbreviations = get_abbreviations(&None);

        // True cases - built-in abbreviations (titles and i.e./e.g.)
        assert!(text_ends_with_abbreviation("Dr.", &abbreviations));
        assert!(text_ends_with_abbreviation("word Dr.", &abbreviations));
        assert!(text_ends_with_abbreviation("e.g.", &abbreviations));
        assert!(text_ends_with_abbreviation("i.e.", &abbreviations));
        assert!(text_ends_with_abbreviation("Mr.", &abbreviations));
        assert!(text_ends_with_abbreviation("Mrs.", &abbreviations));
        assert!(text_ends_with_abbreviation("Ms.", &abbreviations));
        assert!(text_ends_with_abbreviation("Prof.", &abbreviations));

        // False cases - NOT in built-in list (etc doesn't always have period)
        assert!(!text_ends_with_abbreviation("etc.", &abbreviations));
        assert!(!text_ends_with_abbreviation("paradigms.", &abbreviations));
        assert!(!text_ends_with_abbreviation("programs.", &abbreviations));
        assert!(!text_ends_with_abbreviation("items.", &abbreviations));
        assert!(!text_ends_with_abbreviation("systems.", &abbreviations));
        assert!(!text_ends_with_abbreviation("Dr?", &abbreviations)); // question mark, not period
        assert!(!text_ends_with_abbreviation("Mr!", &abbreviations)); // exclamation, not period
        assert!(!text_ends_with_abbreviation("paradigms?", &abbreviations)); // question mark
        assert!(!text_ends_with_abbreviation("word", &abbreviations)); // no punctuation
        assert!(!text_ends_with_abbreviation("", &abbreviations)); // empty string
    }

    #[test]
    fn test_footnote_after_period_splits_sentence() {
        // A footnote reference glued to the period (no space) must not swallow
        // the sentence boundary; the reference stays attached to the sentence
        // it annotates.
        let text = "First sentence.[^1] Second sentence.";
        let sentences = split_into_sentences(text, None, true, CjkSoftBreak::Space);
        assert_eq!(
            sentences,
            vec!["First sentence.[^1]".to_string(), "Second sentence.".to_string()],
            "footnote glued to the period should keep the boundary and stay attached to the first sentence"
        );
    }

    #[test]
    fn test_multiple_consecutive_footnotes_after_period_splits_sentence() {
        // Multiple footnote references glued back-to-back after the period.
        let text = "Notes here.[^1][^2] Second sentence.";
        let sentences = split_into_sentences(text, None, true, CjkSoftBreak::Space);
        assert_eq!(
            sentences,
            vec!["Notes here.[^1][^2]".to_string(), "Second sentence.".to_string()]
        );
    }

    #[test]
    fn test_footnote_before_period_still_splits_sentence() {
        // Control: a footnote reference before the period was already followed
        // by a space, so this boundary worked before this fix and must keep
        // working.
        let text = "Annotation here[^1]. Second sentence.";
        let sentences = split_into_sentences(text, None, true, CjkSoftBreak::Space);
        assert_eq!(
            sentences,
            vec!["Annotation here[^1].".to_string(), "Second sentence.".to_string()]
        );
    }

    #[test]
    fn test_mid_sentence_footnote_does_not_split() {
        // A footnote reference not glued to sentence-ending punctuation must not
        // introduce a spurious boundary at the bracket itself.
        let text = "The system word[^1] more words. Next sentence.";
        let sentences = split_into_sentences(text, None, true, CjkSoftBreak::Space);
        assert_eq!(
            sentences,
            vec![
                "The system word[^1] more words.".to_string(),
                "Next sentence.".to_string()
            ]
        );
    }

    #[test]
    fn test_bare_numeric_bracket_after_period_does_not_split() {
        // A bare `[1]` is link/citation-like text, not footnote syntax; the fix
        // is scoped to `[^label]` only.
        let text = "Citation here.[1] Second sentence.";
        let sentences = split_into_sentences(text, None, true, CjkSoftBreak::Space);
        assert_eq!(
            sentences,
            vec![text.to_string()],
            "a bare numeric bracket must not be treated as a sentence boundary"
        );
    }

    #[test]
    fn test_footnote_glued_to_following_word_does_not_split() {
        // No whitespace after the footnote reference means there is nowhere a
        // next sentence can start, so this must not be treated as a boundary.
        let text = "First sentence.[^1]Continued glued text.";
        let sentences = split_into_sentences(text, None, true, CjkSoftBreak::Space);
        assert_eq!(sentences, vec![text.to_string()]);
    }

    #[test]
    fn test_footnote_at_end_of_text_is_preserved() {
        // A footnote reference at the very end of the text has nothing after it
        // to split off; it is preserved as part of the single trailing sentence.
        let text = "Sentence.[^1]";
        let sentences = split_into_sentences(text, None, true, CjkSoftBreak::Space);
        assert_eq!(sentences, vec![text.to_string()]);
    }

    #[test]
    fn test_abbreviation_before_footnote_does_not_split() {
        // The existing abbreviation guard must still apply when a footnote
        // reference immediately follows the abbreviation's period.
        let text = "See the notes, e.g.[^1] this one.";
        let sentences = split_into_sentences(text, None, true, CjkSoftBreak::Space);
        assert_eq!(
            sentences,
            vec![text.to_string()],
            "e.g. is an abbreviation, not a sentence boundary"
        );
    }

    #[test]
    fn sentence_boundary_never_falls_inside_an_atomic_construct() {
        // Each construct holds text that reads like a sentence boundary
        // (`. ` followed by a capital) but is one unit to the renderer: a
        // break inside it rewrites the document. The boundary after each
        // construct is real and must still split, so a construct that simply
        // silenced the splitter would fail here too.
        let cases = [
            "Prefix [link. Still link](https://example.com) tail. Next sentence.",
            "Prefix [target](<https://example.com/First. Second>) tail. Next sentence.",
            "Prefix [text](url \"Title. More\") tail. Next sentence.",
            "Prefix ![alt. Alt](img.png) tail. Next sentence.",
            "Prefix [ref text. More][ref] tail. Next sentence.",
            "Prefix [collapsed. More][] tail. Next sentence.",
            "Prefix [[Page name. Title]] tail. Next sentence.",
            "Prefix $x. Y$ tail. Next sentence.",
            "Prefix $$x. Y$$ tail. Next sentence.",
            "Prefix <span title=\"A. B\">x</span> tail. Next sentence.",
            "Prefix `code. Still code` tail. Next sentence.",
            "Prefix {{% note \"A. B\" %}} tail. Next sentence.",
            "Prefix {{< note \"A. B\" >}} tail. Next sentence.",
        ];
        for text in cases {
            let sentences = split_into_sentences(text, None, true, CjkSoftBreak::Space);
            let (head, tail) = text.rsplit_once(" tail. ").expect("case has a tail");
            assert_eq!(
                sentences,
                vec![format!("{head} tail."), tail.to_string()],
                "input {text:?}"
            );
        }

        // A bare `[text]` is a link only when its label is defined. Defined,
        // or with the definitions unknown, it is held whole like the rest;
        // known undefined, it is prose and the boundary inside it is real.
        let text = "Prefix [shortcut. More] tail. Next sentence.";
        let whole = vec![
            "Prefix [shortcut. More] tail.".to_string(),
            "Next sentence.".to_string(),
        ];
        let defined = HashSet::from(["shortcut. more".to_string()]);
        assert_eq!(
            split_into_sentences(text, Some(&defined), true, CjkSoftBreak::Space),
            whole
        );
        assert_eq!(split_into_sentences(text, None, true, CjkSoftBreak::Space), whole);
        assert_eq!(
            split_into_sentences(text, Some(&HashSet::new()), true, CjkSoftBreak::Space),
            vec!["Prefix [shortcut.", "More] tail.", "Next sentence."]
        );
    }

    #[test]
    fn a_sentence_may_open_with_a_link_or_image() {
        // The next sentence's first letter sits behind the link opener; a
        // capital there is a capital start. The reflow already emits the text
        // before the link as its own line, so the check has to count the same
        // boundary or it never asks for that split.
        for text in [
            "Opening sentence. [First. Second](https://example.com)",
            "Opening sentence. ![First. Second](img.png)",
            "Opening sentence. [[First. Second]]",
            "Opening sentence. [[first-note|First. Second]]",
            "Opening sentence. [Ref link][ref]",
            // A link whose text is an image opens with the image's alt text,
            // one construct inside another; each is walked into at its own start.
            "Opening sentence. [![First image](img.png)](url) continues.",
            "Opening sentence. [![First image](img.png)][ref] continues.",
            // The nested image may be a reference image; its full and
            // collapsed forms are images whether or not the label is defined.
            "Opening sentence. [![First image][img]](url) continues.",
            "Opening sentence. [![First image][]](url) continues.",
            "Opening sentence. [![First image][img]][ref] continues.",
        ] {
            let (head, tail) = text.split_once(". ").expect("case has a boundary");
            assert_eq!(
                split_into_sentences(text, None, true, CjkSoftBreak::Space),
                vec![format!("{head}."), tail.to_string()],
                "input {text:?}"
            );
        }
        // A shortcut reference image nested in a link is an image only when
        // its label is defined, exactly as at the top level.
        let text = "Opening sentence. [![First image]](url) continues.";
        let defined = HashSet::from(["first image".to_string()]);
        assert_eq!(
            split_into_sentences(text, Some(&defined), true, CjkSoftBreak::Space),
            vec!["Opening sentence.", "[![First image]](url) continues."]
        );
        assert_eq!(
            split_into_sentences(text, Some(&HashSet::new()), true, CjkSoftBreak::Space),
            vec![text.to_string()],
            "an undefined shortcut is bracketed text, and `!` opens no sentence"
        );
        // The nested image's alt text is what has to be capitalized: the same
        // link with a lowercase alt opens no sentence.
        assert_eq!(
            split_into_sentences(
                "Opening sentence. [![first image](img.png)](url) continues.",
                None,
                true,
                CjkSoftBreak::Space
            ),
            vec!["Opening sentence. [![first image](img.png)](url) continues."]
        );
        // A bare `[text]` whose label is defined is a link too, and its text
        // opens the sentence the same way.
        let defined = HashSet::from(["smith 2020".to_string()]);
        assert_eq!(
            split_into_sentences(
                "Claim ends here. [Smith 2020] more text.",
                Some(&defined),
                true,
                CjkSoftBreak::Space
            ),
            vec!["Claim ends here.", "[Smith 2020] more text."]
        );
        // Controls: a lowercase link text is no sentence start, and a bracket
        // the parse reads as text is not a link opener, so a citation, an
        // undefined shortcut, a footnote label or a link left unterminated
        // starts no sentence however it is capitalized. The definitions are
        // known and empty here, as the rule always supplies them.
        let none_defined = HashSet::new();
        for text in [
            "Opening sentence. [first link](https://example.com) continues.",
            "Opening sentence. [[first note]] continues.",
            "Opening sentence. [[First Note|first note]] continues.",
            "Opening sentence. [[Page continues.",
            "Opening sentence. [[First] stray]] continues.",
            "Opening sentence. ![first alt](img.png) continues.",
            "Opening sentence. [1] is the citation.",
            "Opening sentence. [First](unterminated",
            "Opening sentence. [First][unterminated",
            "Opening sentence. [First] (aside) continues.",
            "Claim ends here. [Smith 2020]",
            "Claim ends here. [Smith 2020] more text.",
            "See the RFC. [RFC] More text.",
            "Claim ends here. [^Note] more text.",
        ] {
            assert_eq!(
                split_into_sentences(text, Some(&none_defined), true, CjkSoftBreak::Space),
                vec![text.to_string()],
                "input {text:?}"
            );
        }
    }

    #[test]
    fn link_opener_is_read_off_the_parse() {
        // Length of the opener at the start of `text`, or 0 when the parse
        // (with the given definitions) finds no link, image or wikilink there.
        let len = |text: &str, defs: Option<&HashSet<String>>| {
            let chars: Vec<char> = text.chars().collect();
            let char_offsets = char_byte_offsets(&chars);
            let NestedStructure { links, .. } = sentence_structure(text, defs, SentenceSyntax::default());
            let st = SentenceText {
                text,
                chars: &chars,
                char_offsets: &char_offsets,
                links: &links,
                code_spans: &[],
                markers: &[],
                marker_closers: &[],
                paragraph: None,
                cjk_soft_break: CjkSoftBreak::Space,
            };
            st.link_end_at(0).map_or(0, |end| link_opener_len(&chars, 0, end))
        };
        let none = HashSet::new();
        assert_eq!(len("[text](url)", Some(&none)), 1);
        assert_eq!(
            len("[text][ref]", Some(&none)),
            1,
            "a full reference is a link whether or not defined"
        );
        assert_eq!(len("[text][]", Some(&none)), 1);
        assert_eq!(len("![alt](img.png)", Some(&none)), 2);
        assert_eq!(len("[[wiki]]", Some(&none)), 2);
        assert_eq!(
            len("[[wiki|shown]]", Some(&none)),
            7,
            "the displayed text starts after the alias pipe"
        );
        assert_eq!(len("![[img.png|100]]", Some(&none)), 11);
        assert_eq!(len("[[wiki|a|b]]", Some(&none)), 7, "the first pipe starts the alias");
        assert_eq!(
            len("[[wiki|shown]] [[a|b]]", Some(&none)),
            7,
            "a pipe past the closing `]]` is not this alias"
        );
        assert_eq!(
            len("[a \\] b](url)", Some(&none)),
            1,
            "an escaped bracket does not close the text"
        );
        assert_eq!(
            len("[![alt](img)](url)", Some(&none)),
            1,
            "the outer opener is skipped first"
        );
        // Text to the parse, so no opener: unterminated links, an unclosed or
        // malformed wikilink, a shortcut nothing defines, and a footnote
        // reference, which the paragraph-level parse has no definition for.
        for text in [
            "[^1]",
            "[text](unterminated",
            "[text][unterminated",
            "[text] (url)",
            "[[wiki",
            "[[wiki]",
            "[[First] stray]]",
            "[Smith 2020]",
            "[Smith 2020] (see also)",
            "[unclosed",
            "!bang",
            "text",
        ] {
            assert_eq!(len(text, Some(&none)), 0, "input {text:?}");
        }
        // The same shortcut is a link once its label is defined, or when the
        // definitions are unknown.
        let smith = HashSet::from(["smith 2020".to_string()]);
        assert_eq!(len("[Smith 2020]", Some(&smith)), 1);
        assert_eq!(len("[Smith 2020]", None), 1);
    }

    #[test]
    fn sentence_per_line_reflow_breaks_before_a_bracket_only_where_the_check_counts() {
        // The check counts a boundary before a link, image or wikilink whose
        // text starts a sentence and none before a lowercase one, a bare
        // citation or a glued link. The reflow has to break at exactly those
        // boundaries: a break the check never counts is a fix that keeps
        // reporting, and a boundary the reflow ignores is a line it never
        // splits. The definitions are known, as the rule always supplies
        // them: `[RFC]` alone is a citation, `[Spec]` a defined shortcut link.
        let defined = HashSet::from(["spec".to_string()]);
        let options = ReflowOptions {
            line_length: 120,
            sentence_per_line: true,
            defined_references: Some(defined.clone()),
            ..Default::default()
        };
        for (text, expected) in [
            (
                "Claim ends here. [Smith](https://example.com) more text. Second sentence.",
                vec![
                    "Claim ends here.",
                    "[Smith](https://example.com) more text.",
                    "Second sentence.",
                ],
            ),
            (
                "Wow! [smith](https://example.com) more text. Second sentence.",
                vec!["Wow!", "[smith](https://example.com) more text.", "Second sentence."],
            ),
            (
                "Claim ends here. [smith](https://example.com) more text. Second sentence.",
                vec![
                    "Claim ends here. [smith](https://example.com) more text.",
                    "Second sentence.",
                ],
            ),
            (
                "Claim ends here. [smith][ref] more text. Second sentence.",
                vec!["Claim ends here. [smith][ref] more text.", "Second sentence."],
            ),
            (
                "Claim ends here. ![alt](img.png) more text. Second sentence.",
                vec!["Claim ends here. ![alt](img.png) more text.", "Second sentence."],
            ),
            (
                "Claim ends here.[Link](https://example.com) more text. Second sentence.",
                vec![
                    "Claim ends here.[Link](https://example.com) more text.",
                    "Second sentence.",
                ],
            ),
            (
                "See the RFC. [RFC] More text. Second sentence.",
                vec!["See the RFC. [RFC] More text.", "Second sentence."],
            ),
            (
                "See the spec. [Spec] More text. Second sentence.",
                vec!["See the spec.", "[Spec] More text.", "Second sentence."],
            ),
            (
                "See the spec. [spec] more text. Second sentence.",
                vec!["See the spec. [spec] more text.", "Second sentence."],
            ),
            (
                "Claim ends here. [[page|Second sentence]] continues. Third sentence.",
                vec![
                    "Claim ends here.",
                    "[[page|Second sentence]] continues.",
                    "Third sentence.",
                ],
            ),
            (
                "Claim ends here. [[Page|second sentence]] continues. Third sentence.",
                vec![
                    "Claim ends here. [[Page|second sentence]] continues.",
                    "Third sentence.",
                ],
            ),
        ] {
            let lines = reflow_line(text, &options);
            assert_eq!(lines, expected, "input {text:?}");
            // The check counts the same number of sentences on the input as
            // the reflow produced lines, and one on each line it produced.
            assert_eq!(
                split_into_sentences(text, Some(&defined), true, CjkSoftBreak::Space).len(),
                expected.len(),
                "check count for {text:?}"
            );
            for line in &lines {
                assert_eq!(
                    split_into_sentences(line, Some(&defined), true, CjkSoftBreak::Space).len(),
                    1,
                    "line {line:?} of {text:?}"
                );
            }
        }
    }

    #[test]
    fn reflow_recognizes_shortcodes_and_entities_after_plain_prose() {
        let elements =
            parse_markdown_elements_inner("Hello :wave: and &nbsp;.", false, false, None, DollarMath::default());
        assert!(
            elements
                .iter()
                .any(|e| matches!(e, Element::EmojiShortcode(s) if s == "wave"))
        );
        assert!(
            elements
                .iter()
                .any(|e| matches!(e, Element::HtmlEntity(s) if s == "&nbsp;"))
        );
    }

    #[test]
    fn sentence_reflow_protects_the_only_inline_construct_after_plain_prose() {
        let options = ReflowOptions {
            sentence_per_line: true,
            ..Default::default()
        };
        for phrase in [
            "plain words",
            "[[One. Two]]",
            "$One. Two$",
            "$$One. Two$$",
            "<i title=\"One. Two\">",
            "{{< caption \"One. Two\" >}}",
            "`One. Two`",
            "[One. Two](doc.md)",
        ] {
            let input = format!("Intro. See {phrase} here. Next.");
            let lines = reflow_line(&input, &options);
            assert_eq!(
                lines.join("\n"),
                format!("Intro.\nSee {phrase} here.\nNext."),
                "{input}"
            );
        }
    }

    #[test]
    fn sentence_per_line_reflow_holds_atomic_constructs_whole() {
        // The reflow assembles a line one element at a time and re-splits the
        // whole line after each text element, so an atomic element already on
        // the line is exposed to the splitter along with the text after it.
        let options = ReflowOptions {
            line_length: 80,
            sentence_per_line: true,
            ..Default::default()
        };
        let lines = reflow_line(
            "Prefix `code. Still code` and [link. Still link](https://example.com) tail. Next sentence.",
            &options,
        );
        assert_eq!(
            lines,
            vec![
                "Prefix `code. Still code` and [link. Still link](https://example.com) tail.".to_string(),
                "Next sentence.".to_string(),
            ]
        );

        let lines = reflow_line(
            "Prefix ![alt. Alt](img.png) and [target](<https://example.com/First. Second>) tail. Next sentence.",
            &options,
        );
        assert_eq!(
            lines,
            vec![
                "Prefix ![alt. Alt](img.png) and [target](<https://example.com/First. Second>) tail.".to_string(),
                "Next sentence.".to_string(),
            ]
        );

        // Control: a link that carries no boundary of its own leaves the
        // surrounding boundaries exactly where they were.
        let lines = reflow_line("First one. Then [link](url) second. Third one.", &options);
        assert_eq!(
            lines,
            vec![
                "First one.".to_string(),
                "Then [link](url) second.".to_string(),
                "Third one.".to_string(),
            ]
        );
    }

    #[test]
    fn test_is_unordered_list_marker() {
        // Valid unordered list markers
        assert!(is_unordered_list_marker("- item"));
        assert!(is_unordered_list_marker("* item"));
        assert!(is_unordered_list_marker("+ item"));
        assert!(is_unordered_list_marker("-")); // lone marker
        assert!(is_unordered_list_marker("*"));
        assert!(is_unordered_list_marker("+"));

        // Not list markers
        assert!(!is_unordered_list_marker("---")); // horizontal rule
        assert!(!is_unordered_list_marker("***")); // horizontal rule
        assert!(!is_unordered_list_marker("- - -")); // horizontal rule
        assert!(!is_unordered_list_marker("* * *")); // horizontal rule
        assert!(!is_unordered_list_marker("*emphasis*")); // emphasis, not list
        assert!(!is_unordered_list_marker("-word")); // no space after marker
        assert!(!is_unordered_list_marker("")); // empty
        assert!(!is_unordered_list_marker("text")); // plain text
        assert!(!is_unordered_list_marker("# heading")); // heading
    }

    #[test]
    fn test_is_block_boundary() {
        // Block boundaries
        assert!(is_block_boundary("")); // empty line
        assert!(is_block_boundary("# Heading")); // ATX heading
        assert!(is_block_boundary("## Level 2")); // ATX heading
        assert!(is_block_boundary("```rust")); // code fence
        assert!(is_block_boundary("~~~")); // tilde code fence
        assert!(is_block_boundary("> quote")); // blockquote
        assert!(is_block_boundary("| cell |")); // table
        assert!(is_block_boundary("[link]: http://example.com")); // reference def
        assert!(is_block_boundary("---")); // horizontal rule
        assert!(is_block_boundary("***")); // horizontal rule
        assert!(is_block_boundary("- item")); // unordered list
        assert!(is_block_boundary("* item")); // unordered list
        assert!(is_block_boundary("+ item")); // unordered list
        assert!(is_block_boundary("1. item")); // ordered list
        assert!(is_block_boundary("10. item")); // ordered list
        assert!(is_block_boundary(": definition")); // definition list
        assert!(is_block_boundary(":::")); // div marker
        assert!(is_block_boundary("::::: {.callout-note}")); // div marker with attrs

        // NOT block boundaries (paragraph continuation)
        assert!(!is_block_boundary("regular text"));
        assert!(!is_block_boundary("*emphasis*")); // emphasis, not list
        assert!(!is_block_boundary("[link](url)")); // inline link, not reference def
        assert!(!is_block_boundary("some words here"));
    }

    #[test]
    fn test_definition_list_boundary_in_single_line_paragraph() {
        // Verifies that a definition list item after a single-line paragraph
        // is treated as a block boundary, not merged into the paragraph
        let options = ReflowOptions {
            line_length: 80,
            ..Default::default()
        };
        let input = "Term\n: Definition of the term";
        let result = reflow_markdown(input, &options);
        // The definition list marker should remain on its own line
        assert!(
            result.contains(": Definition"),
            "Definition list item should not be merged into previous line. Got: {result:?}"
        );
        let lines: Vec<&str> = result.lines().collect();
        assert_eq!(lines.len(), 2, "Should remain two separate lines. Got: {lines:?}");
        assert_eq!(lines[0], "Term");
        assert_eq!(lines[1], ": Definition of the term");
    }

    #[test]
    fn test_is_paragraph_boundary() {
        // Core block boundary checks are inherited
        assert!(is_paragraph_boundary("# Heading", "# Heading"));
        assert!(is_paragraph_boundary("- item", "- item"));
        assert!(is_paragraph_boundary(":::", ":::"));
        assert!(is_paragraph_boundary(": definition", ": definition"));

        // Indented code blocks (≥4 spaces or tab)
        assert!(is_paragraph_boundary("code", "    code"));
        assert!(is_paragraph_boundary("code", "\tcode"));

        // Table rows via is_potential_table_row
        assert!(is_paragraph_boundary("| a | b |", "| a | b |"));
        assert!(is_paragraph_boundary("a | b", "a | b")); // pipe-delimited without leading pipe

        // Not paragraph boundaries
        assert!(!is_paragraph_boundary("regular text", "regular text"));
        assert!(!is_paragraph_boundary("text", "  text")); // 2-space indent is not code
    }

    #[test]
    fn test_div_marker_boundary_in_reflow_paragraph_at_line() {
        // Verifies that div markers (:::) are treated as paragraph boundaries
        // in reflow_paragraph_at_line, preventing reflow across div boundaries
        let content = "Some paragraph text here.\n\n::: {.callout-note}\nThis is a callout.\n:::\n";
        // Line 3 is the div marker — should not be reflowed
        let result = reflow_paragraph_at_line(content, 3, 80);
        assert!(result.is_none(), "Div marker line should not be reflowed");
    }

    /// What the spans remember about a growing line never changes the break
    /// that a search of the whole line finds.
    #[test]
    fn a_growing_line_offers_the_same_breaks_as_a_fresh_search() {
        const TOKENS: [&str; 24] = [
            "-", "*", "+", "_", "=", "---", "--", "***", "<div", "<div>", "<!--", "#", "###", "1.", "[a", "]:", ":",
            "|", "```", "end\\", "\u{4E2D}", "`a b`", "word", "x",
        ];
        let mut state = 7u64;
        let mut next = |bound: usize| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (state >> 33) as usize % bound
        };
        let options = ReflowOptions {
            cjk_soft_break: CjkSoftBreak::Join,
            ..Default::default()
        };
        let (mut found, mut skipped) = (0, 0);
        for _ in 0..20_000 {
            let mut line = String::from("<div");
            let mut spans = LineSpans::default();
            for _ in 0..8 {
                if next(4) > 0 {
                    line.push(' ');
                }
                // The words are rare, so that lines without a safe space get long.
                let choices = if next(6) == 0 { TOKENS.len() } else { TOKENS.len() - 2 };
                let token = TOKENS[next(choices)];
                if token.starts_with("`a") {
                    let width = LineWidth::plain(token.len());
                    let hard = next(2) == 0;
                    spans.push(ElementSpan::new(line.len(), token.len(), token.len(), width, hard));
                }
                line.push_str(token);
                let whole = rfind_safe_space(&line, &spans.spans, &options, false, 0)
                    .or_else(|_| rfind_safe_space(&line, &spans.spans, &options, true, 0));
                skipped += usize::from(spans.never_safe_before > 0);
                let grown = spans.last_safe_space(&line, &options);
                assert_eq!(grown, whole.ok(), "{line:?}");
                if grown.is_some() {
                    found += 1;
                    break;
                }
            }
        }
        assert!(found > 1_000 && skipped > 1_000, "{found} found, {skipped} skipped");
    }

    /// What was found on a line without a safe break does not carry over to the
    /// line after it, whether that one starts afresh or with carried text.
    #[test]
    fn a_line_after_one_without_a_safe_break_is_searched_whole() {
        let options = ReflowOptions {
            line_length: 20,
            ..Default::default()
        };
        let long = format!("word{}", " <div".repeat(6));
        let reflow = |rest: &str| reflow_line(&format!("{long} {rest}"), &options);
        assert_eq!(
            reflow("alpha beta gamma dd <div"),
            [long.as_str(), "alpha beta gamma", "dd <div"]
        );
        assert_eq!(
            reflow("=== <div # alpha be <div"),
            [long.as_str(), "=== <div # alpha", "be <div"]
        );
    }

    /// A line of nothing but block markers offers no break however long it gets.
    /// Searching all of it for each marker costs the square of their number.
    #[test]
    fn a_line_without_a_safe_break_linear_complexity() {
        let options = ReflowOptions::default();
        let time = |markers: usize| {
            let line = format!("word{}", " <div".repeat(markers));
            (0..5)
                .map(|_| {
                    let start = std::time::Instant::now();
                    assert_eq!(reflow_line(&line, &options), [line.as_str()]);
                    start.elapsed()
                })
                .min()
                .unwrap()
        };
        let (short, long) = (time(500), time(4_000));
        let ratio = long.as_secs_f64() / short.as_secs_f64();
        println!("guard: {short:?} for 500 markers, {long:?} for 4000 ({ratio:.2}x)");
        assert!(
            ratio < 20.0,
            "filling a line grows faster than its length: {short:?} for 500, {long:?} for 4000 ({ratio:.2}x)"
        );
    }

    #[test]
    fn wrap_keeps_a_leading_marker_run_with_the_next_word() {
        let options = ReflowOptions {
            line_length: 20,
            ..Default::default()
        };
        for marker in ["===", "==", "---", "***"] {
            let line = format!("{marker} bbbbbbbbbbbbbbbbbbbbbbbbb");
            assert_eq!(reflow_line(&line, &options), [line.as_str()], "{marker}");
        }
    }

    #[test]
    fn starts_block_construct_detects_block_openers() {
        // Bullet list markers: marker char followed by space or end
        for case in ["- item", "-", "* item", "*", "+ item", "+", "-\titem"] {
            assert!(starts_block_construct(case), "bullet: {case:?}");
        }
        // Ordered list markers: only a list numbered 1 with a non-empty first
        // item interrupts a paragraph. Leading zeros keep the number 1.
        for case in ["1. item", "1) item", "01. x", "000000001. x", "1.\titem"] {
            assert!(starts_block_construct(case), "ordered: {case:?}");
        }
        // Blockquote: `>` needs no following space
        for case in ["> quote", ">quote", ">"] {
            assert!(starts_block_construct(case), "blockquote: {case:?}");
        }
        // ATX headings: 1-6 hashes then space or end
        for case in ["# heading", "###### h6", "#", "##"] {
            assert!(starts_block_construct(case), "heading: {case:?}");
        }
        // A run of 1-6 hashes with no space is a heading missing its space,
        // which MD018 rewrites into a real heading.
        for case in [
            "#hashtag",
            "#help-desk.",
            "#123",
            "##tag",
            "######x",
            "#\u{1F600}",
            "#*x",
            "#_x",
        ] {
            assert!(starts_block_construct(case), "heading missing space: {case:?}");
        }
        // Code fences: 3+ backticks or tildes
        for case in ["```", "```rust", "````", "~~~", "~~~text"] {
            assert!(starts_block_construct(case), "fence: {case:?}");
        }
        // Setext underlines and thematic breaks
        for case in ["---", "--", "===", "=", "***", "___", "_ _ _", "- - -"] {
            assert!(starts_block_construct(case), "setext/thematic: {case:?}");
        }
        // Definition-list markers, a colon alone included, and the fenced-div
        // marker that shares the character
        for case in [": definition", ":\tdefinition", ":", ":  ", "::: note"] {
            assert!(starts_block_construct(case), "definition list: {case:?}");
        }
        // Footnote and link-reference definitions: hoisting one to line start
        // reclassifies it and can resolve dangling references elsewhere
        for case in [
            "[^1]: text",
            "[^note]:",
            "[ref]: http://example.com",
            "[wat]: url follows",
        ] {
            assert!(starts_block_construct(case), "definition: {case:?}");
        }
        // Block-level HTML tags (rumdl parser's HTML block classification)
        for case in ["<div>content", "</div>", "<p>text", "<table>", "<pre>code", "<h1>x"] {
            assert!(starts_block_construct(case), "html block: {case:?}");
        }
        // HTML blocks that no tag name opens
        for case in ["<!-- note -->", "<!-->", "<?php", "<!DOCTYPE html>", "<![CDATA[x]]>"] {
            assert!(starts_block_construct(case), "untagged html block: {case:?}");
        }
        // GFM table delimiter rows: under the line before, which becomes the
        // header, they open a table, and GFM lets a table interrupt a paragraph
        for case in [
            "--- | ---",
            "------ | - |",
            "-|-",
            "--:|:--",
            "- | -",
            "---|",
            "-- |\t:-:",
        ] {
            assert!(starts_block_construct(case), "table delimiter row: {case:?}");
        }
    }

    #[test]
    fn starts_block_construct_detects_the_longest_labels() {
        for label in ["a".repeat(999), "🌲".repeat(999)] {
            assert!(starts_block_construct(&format!("[{label}]: url")));
            assert!(starts_block_construct(&format!("[^{label}]: note")));
        }
    }

    #[test]
    fn starts_block_construct_allows_ordinary_prose() {
        for case in [
            "",
            "word",
            "-5 degrees",
            "--flag",
            "-item",
            "####### seven hashes is not a heading",
            "#######x",
            "a #b",
            "x#y",
            "7#8",
            "1.5 million",
            "1234567890. ten digits is not a list marker",
            "0000000001. ten digits is not a list marker either",
            // A number other than 1 cannot interrupt a paragraph, nor can an
            // empty first item, so neither changes the parse at line start.
            "2. item",
            "7. item",
            "0. item",
            "42) x",
            "123456. item",
            "1.",
            "1)",
            "123456.",
            "123456)",
            "1.item",
            "1:30 pm",
            "*emphasis*",
            "**bold** text",
            "__bold__ text",
            "_emphasis_ text",
            "`code` span",
            "`` double backtick span ``",
            "~~strikethrough~~",
            "=x",
            "== ==",
            "(parenthetical)",
            "[link](url)",
            "[text][ref] more",
            "[bracketed] aside",
            "[a](b) [ref]: first bracket is a link, not a label",
            "[esc\\]: not a close] text",
            "<span>inline</span>",
            "<b>bold</b>",
            "<https://example.com> autolink",
            "<mailto:a@b.com>",
            "<notarealtag>",
            "--flag | grep x",
            "-- | it depends",
            "--- | -x |",
        ] {
            assert!(!starts_block_construct(case), "prose: {case:?}");
        }
    }

    #[test]
    fn merge_block_construct_continuations_merges_marker_led_lines() {
        let lines = vec![
            "First sentence?".to_string(),
            "- looks like a list item".to_string(),
            "Second sentence.".to_string(),
        ];
        assert_eq!(
            merge_block_construct_continuations(lines),
            vec![
                "First sentence? - looks like a list item".to_string(),
                "Second sentence.".to_string(),
            ]
        );

        // The first line keeps its position: it replaces the paragraph's
        // original start, where the source already established the context.
        let lines = vec!["- real list content".to_string(), "continuation".to_string()];
        assert_eq!(
            merge_block_construct_continuations(lines.clone()),
            lines,
            "first line must never be merged"
        );

        // Folding cascades: `1.` alone is inert, but absorbing `[ref]:` makes
        // it a list item, so the grown line has to fold back in turn.
        let lines = vec!["prose".to_string(), "1.".to_string(), "[ref]:".to_string()];
        assert_eq!(
            merge_block_construct_continuations(lines),
            vec!["prose 1. [ref]:".to_string()],
            "a merge that creates an opener must fold again"
        );
    }

    #[test]
    fn merge_block_construct_continuations_folds_a_line_after_a_backslash() {
        // A backslash before a line ending is a hard line break.
        let lines = vec!["Press the \\".to_string(), "key.".to_string()];
        assert_eq!(
            merge_block_construct_continuations(lines),
            vec!["Press the \\ key.".to_string()]
        );

        // An escaped backslash is a literal one, and a break after it is a
        // soft break.
        let lines = vec!["A path C:\\\\".to_string(), "here.".to_string()];
        assert_eq!(merge_block_construct_continuations(lines.clone()), lines);

        // A backslash on the last line is the source's own hard break (or its
        // end), which the caller carries over.
        let lines = vec!["Line one".to_string(), "ends here \\".to_string()];
        assert_eq!(merge_block_construct_continuations(lines.clone()), lines);
    }

    #[test]
    fn wrap_never_starts_a_line_with_a_block_marker() {
        let options = ReflowOptions {
            line_length: 25,
            ..Default::default()
        };
        // The dash lands exactly at the wrap point; the wrapper must break one
        // word earlier so the dash stays mid-line.
        let lines = reflow_line(
            "Some words here and then - a dash clause that wraps around the limit.",
            &options,
        );
        assert_eq!(
            lines,
            vec![
                "Some words here and",
                "then - a dash clause that",
                "wraps around the limit."
            ]
        );

        // Every marker category must stay mid-line in wrap mode, whatever the width.
        for input in [
            "Alpha beta gamma delta epsilon - dash clause here to wrap",
            "Alpha beta gamma delta epsilon > quote lookalike here to wrap",
            "Alpha beta gamma delta epsilon # heading lookalike here to wrap",
            "Alpha beta gamma delta epsilon 1. ordered lookalike here to wrap",
            "Alpha beta gamma delta epsilon * star clause here to wrap",
            "Alpha beta gamma delta epsilon + plus clause here to wrap",
        ] {
            for width in 10..40 {
                let options = ReflowOptions {
                    line_length: width,
                    ..Default::default()
                };
                for line in reflow_line(input, &options) {
                    assert!(
                        !starts_block_construct(&line),
                        "width {width}: wrapped line opens a block construct: {line:?} (input {input:?})"
                    );
                }
            }
        }
    }

    /// A hashtag, channel or issue reference must never begin a wrapped line:
    /// MD018 rewrites a column-1 `#word` into a heading.
    #[test]
    fn hash_word_never_starts_a_wrapped_line_in_any_mode() {
        let options_for = |mode: &str, width: usize| ReflowOptions {
            line_length: width,
            sentence_per_line: mode == "sentence-per-line",
            semantic_line_breaks: mode == "semantic",
            ..Default::default()
        };
        let inputs = [
            "Alpha beta gamma delta epsilon #help-desk and the rest here to wrap",
            "Alpha beta gamma delta epsilon, ##tag and the rest here to wrap",
            "Alpha beta gamma delta fixed in #123, thanks everyone for the report here",
            "Is it open? #help-desk is. Really! #123 too. Yes? #1 also.",
            "Ask in the channel, #help-desk or elsewhere, and #123 maybe, then more.",
            "Questions about this guide? Post them in the channel #help-desk.",
        ];
        for mode in ["wrap", "sentence-per-line", "semantic"] {
            for input in inputs {
                for width in 10..60 {
                    let lines = reflow_line(input, &options_for(mode, width));
                    for line in &lines {
                        let hashes = line.bytes().take_while(|&b| b == b'#').count();
                        assert!(
                            !starts_block_construct(line) && !(1..=6).contains(&hashes),
                            "{mode} width {width}: line opens a block construct: {line:?} (input {input:?})"
                        );
                    }
                    let words = |s: &str| s.split_whitespace().map(String::from).collect::<Vec<_>>();
                    assert_eq!(
                        words(&lines.join(" ")),
                        words(input),
                        "{mode} width {width}: content changed (input {input:?})"
                    );
                }
            }
        }
    }

    /// Controls: a `#` that is not a run of 1-6 at a line start is left alone.
    #[test]
    fn hash_controls_stay_where_they_are() {
        let options = ReflowOptions {
            line_length: 80,
            ..Default::default()
        };
        for input in [
            "Issue numbers like # alone and 7#8 and a#b stay mid-line",
            "Seven hashes #######y are prose and fixes #12 are fine here",
        ] {
            assert_eq!(reflow_line(input, &options), vec![input.to_string()]);
        }
        // Seven hashes may start a line.
        let options = ReflowOptions {
            line_length: 20,
            ..Default::default()
        };
        let lines = reflow_line("aaaa bbbb cccc dddd #######y zzzz", &options);
        assert!(
            lines.iter().any(|l| l.starts_with("#######y")),
            "7+ hashes may start a line: {lines:?}"
        );
    }

    /// The reflow guard must refuse every line start that MD018 or the heading
    /// detector would act on, so the two cannot drift apart.
    #[test]
    fn block_guard_covers_every_line_start_md018_acts_on() {
        use crate::config::MarkdownFlavor;
        use crate::lint_context::LintContext;
        use crate::rule::Rule;
        use crate::rules::MD018NoMissingSpaceAtx;

        let rule = MD018NoMissingSpaceAtx::new();
        let mut acted_on = 0;
        for line in [
            "#a",
            "##a",
            "###a",
            "####a",
            "#####a",
            "######a",
            "#######a",
            "# a",
            "## a",
            "#",
            "##",
            "#1",
            "#123",
            "#help-desk.",
            "#*a",
            "#_a",
            "#\u{FE0F}",
            "#\u{1F600}",
            "#a#b",
            "##\u{00e9}",
            "#-x",
            "#.x",
            "#(x)",
        ] {
            let content = format!("para\n{line}\n");
            let ctx = LintContext::new(&content, MarkdownFlavor::Standard, None);
            let acts = ctx.lines[1].heading.is_some()
                || ctx.lines[1].atx_missing_space.is_some()
                || !rule.check(&ctx).unwrap().is_empty();
            if acts {
                acted_on += 1;
                assert!(
                    starts_block_construct(line),
                    "MD018/heading detection acts on {line:?} but the reflow guard allows it"
                );
            }
        }
        assert!(acted_on >= 10, "the corpus must exercise the detector, got {acted_on}");
    }

    #[test]
    fn sentence_per_line_keeps_block_markers_mid_line() {
        let options = ReflowOptions {
            line_length: 80,
            sentence_per_line: true,
            ..Default::default()
        };
        // A sentence "starting" with a dash must stay attached to the previous
        // sentence instead of becoming a list item (issue #728).
        let lines = reflow_line(
            "Google Calendar (Can't we get rid of this dependency? - I don't really see the need)",
            &options,
        );
        assert_eq!(
            lines,
            vec!["Google Calendar (Can't we get rid of this dependency? - I don't really see the need)".to_string()]
        );

        // Same for heading, blockquote, and ordered-list lookalikes.
        let lines = reflow_line("See section 4? # is the marker we use. Fine.", &options);
        assert_eq!(lines, vec!["See section 4? # is the marker we use.", "Fine."]);

        let lines = reflow_line("Is this a problem? > I quote someone here.", &options);
        assert_eq!(lines, vec!["Is this a problem? > I quote someone here."]);

        let lines = reflow_line("Another case! 1. Not a list. More text follows here.", &options);
        for line in &lines {
            assert!(
                !starts_block_construct(line),
                "sentence-per-line output opens a block construct: {line:?}"
            );
        }
    }

    /// Sentence-per-line reflow of `input` under `require-sentence-capital`.
    fn strict_sentence_lines(input: &str, require_sentence_capital: bool) -> Vec<String> {
        let options = ReflowOptions {
            line_length: 80,
            sentence_per_line: true,
            require_sentence_capital,
            ..Default::default()
        };
        reflow_line(input, &options)
    }

    #[test]
    fn strict_mode_lets_a_sentence_open_with_a_number() {
        // `require-sentence-capital` exists to keep `word. lowercase`
        // continuations together; a digit is not a lowercase letter, so a
        // sentence may open with a count, a year, an ordinal or a time.
        for (input, expected) in [
            (
                "The number of items was 5. 2 of them failed.",
                vec!["The number of items was 5.", "2 of them failed."],
            ),
            (
                "Sometimes we have 2. 3 might be here.",
                vec!["Sometimes we have 2.", "3 might be here."],
            ),
            (
                "The number of items was 5. 2nd sentence.",
                vec!["The number of items was 5.", "2nd sentence."],
            ),
            (
                "Released in 2020. 3 of them failed.",
                vec!["Released in 2020.", "3 of them failed."],
            ),
            (
                "First sentence. 2nd sentence.",
                vec!["First sentence.", "2nd sentence."],
            ),
            (
                "We met at 6:00 sharp. 6:00 is early.",
                vec!["We met at 6:00 sharp.", "6:00 is early."],
            ),
            ("Pi is 3.14 roughly. Next.", vec!["Pi is 3.14 roughly.", "Next."]),
            // A `?` inside a quotation follows the same rule as a period, so a
            // digit after the closing quote opens a sentence there too.
            (
                "A \"Is this a test?\" 2020 was memorable.",
                vec!["A \"Is this a test?\"", "2020 was memorable."],
            ),
        ] {
            assert_eq!(strict_sentence_lines(input, true), expected, "input {input:?}");
        }

        // A lowercase continuation still holds the sentence open, and an
        // abbreviation before a number is still an abbreviation.
        for input in [
            "The count was 5. and that was all.",
            "See fig. 3 for details.",
            "See no. 5 in the list.",
            "See ch. 12 and vol. 3 for more.",
            "A \"Is this a test?\" guide to it.",
        ] {
            assert_eq!(
                strict_sentence_lines(input, true),
                vec![input.to_string()],
                "input {input:?}"
            );
        }
    }

    #[test]
    fn sentence_never_opens_with_an_ordered_list_marker() {
        // An inline enumerator keeps its place after the sentence before it,
        // in either mode. Every line the splitter produces ends a sentence,
        // and `2. Do that.` under such a line is a list item to MD032 (in any
        // document that has a list) and to CommonMark for `1.`, so the
        // enumerator is never hoisted to line start; the enumerated text opens
        // the next line instead.
        for (input, require_capital, expected) in [
            (
                "Steps: 1. Do this. 2. Do that.",
                true,
                vec!["Steps: 1.", "Do this. 2.", "Do that."],
            ),
            (
                "First sentence. 1. Do that.",
                true,
                vec!["First sentence. 1.", "Do that."],
            ),
            ("Do this! 2. Do that.", true, vec!["Do this! 2.", "Do that."]),
            ("Do this. 12) Do that.", true, vec!["Do this. 12) Do that."]),
            ("Do this. 2. do that.", true, vec!["Do this. 2. do that."]),
            ("Do this. 2. do that.", false, vec!["Do this. 2.", "do that."]),
            (
                "Twelve. 1234567890. next one here.",
                true,
                vec!["Twelve. 1234567890. next one here."],
            ),
            // A number that is not followed by a marker's `.`/`)` and space
            // opens a sentence as usual.
            ("Do this. 2 more times.", true, vec!["Do this.", "2 more times."]),
            ("How many? 2.", true, vec!["How many?", "2."]),
            // The marker rule holds after CJK punctuation as well.
            ("第一句。 2. Do that.", true, vec!["第一句。 2.", "Do that."]),
            ("第一句。 2) 第二句。", true, vec!["第一句。 2) 第二句。"]),
            ("第一句。 2 more.", true, vec!["第一句。", "2 more."]),
            ("第一句。 第二句。", true, vec!["第一句。", "第二句。"]),
        ] {
            let lines = strict_sentence_lines(input, require_capital);
            assert_eq!(lines, expected, "input {input:?}, require capital {require_capital}");
            for line in &lines {
                let chars: Vec<char> = line.chars().collect();
                assert!(
                    !opens_ordered_list_marker(&chars),
                    "line opens with an ordered-list marker: {line:?} (input {input:?})"
                );
            }
        }
    }

    #[test]
    fn opens_ordered_list_marker_matches_the_marker_shape() {
        let chars = |s: &str| s.chars().collect::<Vec<char>>();
        for text in [
            "2. x",
            "1) x",
            "12. x",
            "1.\tx",
            "2.\nx",
            "1)\nx",
            "1234567890. x",
            "0. x",
        ] {
            assert!(opens_ordered_list_marker(&chars(text)), "{text:?} is a marker");
        }
        for text in ["2.x", "2.", "2)", "2 x", "x. y", "", " 2. x", "2.5 x", "-2. x"] {
            assert!(!opens_ordered_list_marker(&chars(text)), "{text:?} is not a marker");
        }
    }

    #[test]
    fn inline_math_directly_after_display_math_stays_atomic() {
        // The inline-math regex's lookbehind `(?<!\$)` is slice-start-sensitive:
        // a search anchored at the cursor accepts a `$` whose real predecessor
        // is a `$` (the lookbehind sees nothing before the slice), while a
        // cached search anchored earlier sees the `$` and rejects it. After
        // display math consumes `$$a$$`, the cursor sits directly after a `$`;
        // the match cache must re-search there or `$bb cc dd$` degrades to
        // plain text and gets wrapped apart, breaking math rendering.
        let options = ReflowOptions {
            line_length: 8,
            ..Default::default()
        };
        let lines = reflow_line("$$a$$$bb cc dd$ x", &options);
        assert_eq!(lines, vec!["$$a$$$bb cc dd$".to_string(), "x".to_string()]);
    }

    #[test]
    fn test_code_span_parsing() {
        // 1. Single backtick
        let elements = parse_markdown_elements_inner("`code`", false, false, None, DollarMath::default());
        assert_eq!(elements.len(), 1);
        assert!(matches!(&elements[0], Element::Code { content, marker } if content == "code" && marker == "`"));

        // 2. Double backtick
        let elements = parse_markdown_elements_inner("``code``", false, false, None, DollarMath::default());
        assert_eq!(elements.len(), 1);
        assert!(matches!(&elements[0], Element::Code { content, marker } if content == "code" && marker == "``"));

        // 3. Double backtick with single backtick inside
        let elements = parse_markdown_elements_inner("``code`inside``", false, false, None, DollarMath::default());
        assert_eq!(elements.len(), 1);
        assert!(
            matches!(&elements[0], Element::Code { content, marker } if content == "code`inside" && marker == "``")
        );

        // 4. Spaces inside
        let elements = parse_markdown_elements_inner("`` code ``", false, false, None, DollarMath::default());
        assert_eq!(elements.len(), 1);
        assert!(matches!(&elements[0], Element::Code { content, marker } if content == " code " && marker == "``"));

        // 5. Unclosed backtick (should be parsed as Text)
        let elements = parse_markdown_elements_inner("`unclosed", false, false, None, DollarMath::default());
        assert_eq!(elements.len(), 1);
        assert!(matches!(&elements[0], Element::Text(s) if s == "`unclosed"));

        // 6. Unclosed backtick followed by a link (the link should be parsed as Link, not Text)
        let elements =
            parse_markdown_elements_inner("`unclosed [link](url)", false, false, None, DollarMath::default());
        // We expect: Text("`unclosed "), Link("[link](url)")
        assert_eq!(elements.len(), 2);
        assert!(matches!(&elements[0], Element::Text(s) if s == "`unclosed "));
        assert!(matches!(&elements[1], Element::Link(s) if s == "[link](url)"));
    }

    #[test]
    fn test_reflow_performance_long_input() {
        // Generate a string with many distinct unclosed backtick runs to test worst-case performance.
        // E.g., "` `` ` `` ` ...`"
        let mut text = String::new();
        for i in 1..400 {
            let backticks = "`".repeat(i);
            text.push_str(&backticks);
            text.push(' ');
        }

        let start = std::time::Instant::now();
        let elements = parse_markdown_elements_inner(&text, false, false, None, DollarMath::default());
        let duration = start.elapsed();

        // Ensure it completes in under 100ms.
        assert!(duration.as_millis() < 100, "Parsing took too long: {duration:?}");
        assert!(!elements.is_empty());
    }

    #[test]
    fn test_reflow_performance_display_math_heavy() {
        // Every consumed `$$a$$` leaves the cursor directly after a `$`. The
        // inline-math slice-start probe must run in place at the cursor; a
        // suffix rescan there makes this input quadratic (~9s in a debug
        // build for these 4000 spans).
        let text = "$$a$$".repeat(4000);

        let start = std::time::Instant::now();
        let elements = parse_markdown_elements_inner(&text, false, false, None, DollarMath::default());
        let duration = start.elapsed();

        assert!(duration.as_millis() < 100, "Parsing took too long: {duration:?}");
        assert_eq!(elements.len(), 4000);
    }

    #[test]
    fn inline_math_len_at_start_matches_regex_at_slice_start() {
        // Exhaustive parity with INLINE_MATH_REGEX over short `$`-soup
        // strings: the helper must equal "regex match starting at position 0"
        // exactly, since the regex's leading lookbehind is vacuous at a slice
        // start. Any drift silently changes which math spans stay atomic.
        let alphabet = ['$', 'a', ' ', '5'];
        let mut inputs: Vec<String> = vec![String::new()];
        let mut frontier: Vec<String> = vec![String::new()];
        for _ in 0..6 {
            let mut longer = Vec::new();
            for prefix in &frontier {
                for ch in alphabet {
                    let mut s = prefix.clone();
                    s.push(ch);
                    longer.push(s);
                }
            }
            inputs.extend(longer.iter().cloned());
            frontier = longer;
        }
        // Multi-byte content must count bytes, not characters.
        inputs.push("$αβ$x".to_string());
        inputs.push("$α$$".to_string());

        for dm in [
            DollarMath::AnyPairOfDollarSigns,
            DollarMath::Pandoc,
            DollarMath::Arithmatex,
        ] {
            for s in &inputs {
                let expected = dm
                    .inline_math_regex()
                    .find(s)
                    .ok()
                    .flatten()
                    .filter(|m| m.start() == 0)
                    .map(|m| m.end());
                assert_eq!(inline_math_len_at_start(s, dm), expected, "rule {dm}, input: {s:?}");
            }
        }
    }

    // ---- dollar-math option (issue: currency "$5 to $10" read as inline math) ----

    use crate::config::flavor::DollarMath;

    const CURRENCY: &str =
        "Plans cost $5 to $10 per seat and the team agreed that the cheaper one wins every time here.";

    fn reflow_with(text: &str, dm: Option<DollarMath>) -> Vec<String> {
        let mut opts = ReflowOptions {
            line_length: 18,
            ..Default::default()
        };
        if let Some(dm) = dm {
            opts.dollar_math = dm;
        }
        reflow_line(text, &opts)
    }

    #[test]
    fn dollar_math_default_keeps_current_behavior_any_pair() {
        // No option set: "$5 to $10" stays one unbreakable span (today's behavior).
        let lines = reflow_with(CURRENCY, None);
        assert!(lines.iter().any(|l| l.contains("$5 to $10")), "{lines:?}");
    }

    #[test]
    fn dollar_math_pandoc_wraps_currency() {
        let lines = reflow_with(CURRENCY, Some(DollarMath::Pandoc));
        assert!(lines.iter().all(|l| !l.contains("$5 to $10")), "{lines:?}");
        assert!(lines.iter().all(|l| l.chars().count() <= 18), "{lines:?}");
    }

    #[test]
    fn dollar_math_arithmatex_wraps_currency() {
        // smart_dollar: closing `$` preceded by whitespace is not a closer.
        let lines = reflow_with(CURRENCY, Some(DollarMath::Arithmatex));
        assert!(lines.iter().all(|l| !l.contains("$5 to $10")), "{lines:?}");
        assert!(lines.iter().all(|l| l.chars().count() <= 18), "{lines:?}");
    }

    #[test]
    fn dollar_math_real_math_stays_atomic_in_every_rule() {
        let text = "The identity $E=mc^2$ holds for every body at rest in the chosen frame of reference.";
        for dm in [
            DollarMath::AnyPairOfDollarSigns,
            DollarMath::Pandoc,
            DollarMath::Arithmatex,
        ] {
            let lines = reflow_with(text, Some(dm));
            assert!(lines.iter().any(|l| l.contains("$E=mc^2$")), "{dm:?}: {lines:?}");
        }
    }

    #[test]
    fn inline_math_len_at_start_per_rule() {
        use DollarMath::*;
        // (input, any-pair, pandoc, arithmatex)
        type Case = (&'static str, Option<usize>, Option<usize>, Option<usize>);
        let cases: &[Case] = &[
            ("$E=mc^2$ x", Some(8), Some(8), Some(8)),
            ("$5 to $10", Some(7), None, None), // any-pair matches "$5 to $"; others: closer preceded by space
            ("$x$5", Some(3), None, Some(3)),   // pandoc: closer followed by digit
            ("$ x$", Some(4), None, None),      // opener followed by space
            ("$$x$$", None, None, None),        // display math is never inline
        ];
        for (s, any, pandoc, arith) in cases {
            assert_eq!(inline_math_len_at_start(s, AnyPairOfDollarSigns), *any, "any {s:?}");
            assert_eq!(inline_math_len_at_start(s, Pandoc), *pandoc, "pandoc {s:?}");
            assert_eq!(inline_math_len_at_start(s, Arithmatex), *arith, "arithmatex {s:?}");
        }
    }

    #[test]
    fn inline_math_len_at_start_matches_regex_for_every_rule() {
        // Parity per rule over `$`, digit, space, letter soup (alphabet extended with '5').
        let alphabet = ['$', 'a', ' ', '5'];
        let mut inputs = vec![String::new()];
        let mut frontier = vec![String::new()];
        for _ in 0..6 {
            let mut longer = Vec::new();
            for prefix in &frontier {
                for ch in alphabet {
                    let mut s = prefix.clone();
                    s.push(ch);
                    longer.push(s);
                }
            }
            inputs.extend(longer.iter().cloned());
            frontier = longer;
        }
        for dm in [
            DollarMath::AnyPairOfDollarSigns,
            DollarMath::Pandoc,
            DollarMath::Arithmatex,
        ] {
            let re = dm.inline_math_regex();
            for s in &inputs {
                let expected = re.find(s).ok().flatten().filter(|m| m.start() == 0).map(|m| m.end());
                assert_eq!(inline_math_len_at_start(s, dm), expected, "{dm:?} input: {s:?}");
            }
        }
    }

    #[test]
    fn inline_math_probe_after_dollar_matches_uncached_parse() {
        // Expected element lists verified against the uncached parser (the
        // parent of the match-cache commit): when a consumed span leaves the
        // cursor directly after a `$`, the at-cursor probe must reproduce
        // exactly what rescanning the suffix used to find - both the hits
        // (the lookbehind is vacuous at the cursor) and the misses.
        let cases = [
            ("$$a$$$b c$ x", r#"[DisplayMath("a"), InlineMath("b c"), Text(" x")]"#),
            (
                "$$a$$$b$ $$a$$$b$",
                r#"[DisplayMath("a"), InlineMath("b"), Text(" "), DisplayMath("a"), InlineMath("b")]"#,
            ),
            // Probe hit whose content is only whitespace.
            (
                "$$a$$$ x $y z$",
                r#"[DisplayMath("a"), InlineMath(" x "), Text("y z$")]"#,
            ),
            // Probe miss: `$$` after the cursor is not inline math.
            ("$$a$$$$ x", r#"[DisplayMath("a"), Text("$$ x")]"#),
            ("$$a$$$$b$$ x", r#"[DisplayMath("a"), DisplayMath("b"), Text(" x")]"#),
            // Probe miss: the trailing lookahead rejects `$c$$`.
            (
                "$a$$b$$c$$d$ tail",
                r#"[Text("$a"), DisplayMath("b"), Text("c$$d$ tail")]"#,
            ),
        ];
        for (input, expected) in cases {
            let elements = parse_markdown_elements_inner(input, false, false, None, DollarMath::default());
            assert_eq!(format!("{elements:?}"), expected, "input: {input:?}");
        }
    }

    #[test]
    fn test_atomic_spans() {
        // --- Emphasis Spans ---
        let text_emphasis = "hello **word1 word2**";

        let options_disabled = ReflowOptions {
            line_length: 18,
            atomic_spans: true,
            ..Default::default()
        };
        let lines_disabled = reflow_line(text_emphasis, &options_disabled);
        assert_eq!(lines_disabled, vec!["hello", "**word1 word2**"]);

        let options_enabled = ReflowOptions {
            line_length: 18,
            atomic_spans: false,
            ..Default::default()
        };
        let lines_enabled = reflow_line(text_emphasis, &options_enabled);
        assert_eq!(lines_enabled, vec!["hello **word1", "word2**"]);

        // --- Code Spans ---
        let text_code = "hello `word1 word2`";

        let lines_code_disabled = reflow_line(text_code, &options_disabled);
        assert_eq!(lines_code_disabled, vec!["hello", "`word1 word2`"]);

        let lines_code_enabled = reflow_line(text_code, &options_enabled);
        assert_eq!(lines_code_enabled, vec!["hello `word1", "word2`"]);

        // Test multiple backticks with space padding
        let text_code_padding = "hello `` `word1` `word2` ``";
        let lines_padding_enabled = reflow_line(text_code_padding, &options_enabled);
        assert_eq!(lines_padding_enabled, vec![r#"hello `` `word1`"#, r#"`word2` ``"#]);

        // Test atomic span wrapping with attached punctuation (maintainer feedback)
        let text_attached = "**one two**,"; // length 12, bold span is 11

        // With limit 11, the bold span (11) fits, so it should NOT be split even though the total (12) exceeds 11.
        let options_11 = ReflowOptions {
            line_length: 11,
            atomic_spans: true,
            ..Default::default()
        };
        assert_eq!(reflow_line(text_attached, &options_11), vec!["**one two**,"]);

        // With limit 10, the bold span (11) exceeds 10, so it is allowed to be split.
        let options_10 = ReflowOptions {
            line_length: 10,
            atomic_spans: true,
            ..Default::default()
        };
        assert_eq!(reflow_line(text_attached, &options_10), vec!["**one", "two**,"]);
    }

    #[test]
    fn test_emphasis_containing_markers_is_not_split() {
        let options = ReflowOptions {
            line_length: 5,
            atomic_spans: false,
            ..Default::default()
        };
        // Emphasis containing internal markers (e.g. escaped asterisks) should not be split to avoid formatting corruption
        let lines = reflow_line(r#"*foo \*bar*"#, &options);
        assert_eq!(lines, vec![r#"*foo \*bar*"#.to_string()]);
    }

    /// The parsed shape of a markdown fragment, normalized the way wrapping is
    /// allowed to change it and no further: block/inline structure and
    /// code-span contents are compared exactly, while prose whitespace is
    /// collapsed, because a wrap only ever swaps a space for a newline.
    fn semantic_shape(markdown: &str) -> String {
        let mut options = Options::empty();
        options.insert(Options::ENABLE_STRIKETHROUGH);
        let mut out = String::new();
        let push_prose = |out: &mut String, text: &str| {
            for c in text.chars() {
                if c.is_whitespace() {
                    if !out.ends_with(char::is_whitespace) {
                        out.push(' ');
                    }
                } else {
                    out.push(c);
                }
            }
        };
        for event in Parser::new_ext(markdown, options) {
            match event {
                Event::Text(text) => push_prose(&mut out, &text),
                Event::SoftBreak | Event::HardBreak => push_prose(&mut out, " "),
                // Interior whitespace in a code span is literal: compare verbatim.
                Event::Code(code) => out.push_str(&format!("<code>{code}</code>")),
                Event::Start(tag) => out.push_str(&format!("<{tag:?}>")),
                Event::End(tag) => out.push_str(&format!("</{tag:?}>")),
                other => out.push_str(&format!("{other:?}")),
            }
        }
        out.trim().to_string()
    }

    #[test]
    fn test_wrapping_a_span_never_changes_what_it_parses_to() {
        // Breaking a span is only safe if the document still parses the same.
        // Cover both settings and several budgets so the break lands in a
        // different place in each run.
        let corpus = [
            "_This is a very, very, very, very, very long line with some `code` inside._",
            "_alpha beta gamma delta epsilon `a  b` zeta eta theta iota kappa lambda_",
            "**strong text with `code` and more words than fit on one single line**",
            "~~struck text with `code` and more words than fit on one single line~~",
            "_emphasis with **nested strong that is quite long** and trailing words_",
            // Doubly nested spans: the whole content of the outer span is one
            // nested span, so there is no prose outside it to break at.
            "***A doubly nested bold italic span with more words than fit on a line***",
            "___Another doubly nested span with more words than fit on a single line___",
            "**_mixed strong then emphasis with more words than fit on a single line_**",
            "*__mixed emphasis then strong with more words than fit on a single line__*",
            "**~~strong strikethrough with more words than fit on a single line here~~**",
            // A marker that belongs to no well-formed span. Breaking at these
            // spaces would start a line with `* `, making it a list item.
            "**a * b with a stray marker and plenty more words to pass the budget**",
            "_foo `a` bar `b` baz qux quux corge grault garply waldo fred plugh xyzzy_",
            "text before _a long emphasis with `code` inside of it here_ and after",
            "(_a parenthesized long emphasis with `code` inside of it right here_)",
            r#"*foo \*bar baz qux quux corge grault garply waldo fred plugh xyzzy*"#,
            "_tab\tseparated `a\tb` words spread out over quite a long emphasis span_",
            // A link nested in the span: its destination and title are not prose
            // and cannot absorb a line break.
            "_This has [text](<a b c d e f g h i j k>) and trailing words to wrap._",
            "_This has [`code`](<a b c d e f g h i j k>) and trailing words to wrap._",
            r#"_See [x](https://example.com "a long link title here") and `code` too._"#,
            "_A [link with a long label](https://example.com/path) and `code` here._",
            "_An image ![alt text here](<a b c d e f g h>) plus `code` and more text_",
        ];
        for text in corpus {
            let expected = semantic_shape(text);
            for line_length in [20, 30, 40, 80] {
                for atomic_spans in [true, false] {
                    let options = ReflowOptions {
                        line_length,
                        atomic_spans,
                        ..Default::default()
                    };
                    let wrapped = reflow_line(text, &options).join("\n");
                    assert_eq!(
                        semantic_shape(&wrapped),
                        expected,
                        "reflow changed the parse of {text:?} at line_length={line_length} \
                         atomic_spans={atomic_spans}\n  wrapped: {wrapped:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn test_wrapping_a_span_keeps_whole_the_constructs_pulldown_cannot_see() {
        // Wiki links, Hugo shortcodes and math are atomic elements at the top
        // level but are invisible to the CommonMark parser, so `semantic_shape`
        // cannot catch a break inside one. Assert directly that they survive.
        let cases = [
            (
                "_alpha beta gamma [[a wiki link]] delta epsilon zeta eta_",
                "[[a wiki link]]",
            ),
            (
                "_alpha beta gamma {{< foo bar >}} delta epsilon zeta eta_",
                "{{< foo bar >}}",
            ),
            ("_alpha beta gamma $a + b$ delta epsilon zeta eta theta_", "$a + b$"),
            ("_alpha beta gamma $$a + b$$ delta epsilon zeta eta theta_", "$$a + b$$"),
        ];
        for (text, construct) in cases {
            for line_length in [12, 20, 30] {
                for atomic_spans in [true, false] {
                    let options = ReflowOptions {
                        line_length,
                        atomic_spans,
                        ..Default::default()
                    };
                    let wrapped = reflow_line(text, &options).join("\n");
                    assert!(
                        wrapped.contains(construct),
                        "{construct} was broken at line_length={line_length} \
                         atomic_spans={atomic_spans}: {wrapped:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn test_overlong_emphasis_with_nested_code_span_wraps() {
        // An emphasis span longer than the whole line budget must still wrap,
        // even when it contains a nested code span: keeping it atomic would
        // leave a line that can never fit.
        let options = ReflowOptions {
            line_length: 80,
            atomic_spans: true,
            ..Default::default()
        };
        let text = "_This is a very, very, very, very, very, very, very long line that exceeds 80 characters with some `code` inside._";
        let lines = reflow_line(text, &options);
        assert_eq!(
            lines,
            vec![
                "_This is a very, very, very, very, very, very, very long line that exceeds 80",
                "characters with some `code` inside._",
            ]
        );
    }

    #[test]
    fn test_overlong_emphasis_with_nested_strong_wraps() {
        // Same for a nested strong span. The nested span itself stays whole.
        let options = ReflowOptions {
            line_length: 80,
            atomic_spans: true,
            ..Default::default()
        };
        let text = "_This is a very, very, very, very, very, very, very long line that exceeds 80 characters with some **bold** inside._";
        let lines = reflow_line(text, &options);
        assert_eq!(
            lines,
            vec![
                "_This is a very, very, very, very, very, very, very long line that exceeds 80",
                "characters with some **bold** inside._",
            ]
        );
    }

    #[test]
    fn test_overlong_doubly_nested_span_wraps() {
        // The whole content of the outer span is a single nested emphasis span.
        // Holding a nested span whole regardless of length left no break point
        // anywhere inside, so the line could never be wrapped and MD013 reported
        // a violation its own fixer refused to touch.
        let options = ReflowOptions {
            line_length: 80,
            atomic_spans: true,
            ..Default::default()
        };
        let body = "This is a very, very, very, very, very, very, very, very, very, very long line that is emphasised.";
        for (open, close) in [
            ("***", "***"),
            ("___", "___"),
            ("**_", "_**"),
            ("*__", "__*"),
            ("**~~", "~~**"),
        ] {
            let text = format!("{open}{body}{close}");
            assert!(text.len() > options.line_length, "case must start over budget");
            let lines = reflow_line(&text, &options);
            assert!(
                lines.len() > 1,
                "{open}...{close} should wrap but stayed on one line: {lines:?}"
            );
            assert!(
                lines.iter().all(|line| line.len() <= options.line_length),
                "{open}...{close} left a line over the budget: {lines:?}"
            );
            assert_eq!(
                lines.join(" "),
                text,
                "{open}...{close} wrapping must only replace a space with a newline"
            );
        }
    }

    #[test]
    fn test_overlong_span_with_literal_marker_chars_wraps() {
        // `_` inside a word, a `~` before a number and a `*` inside a word are
        // literal text. They must not keep an overlong span on one line.
        let options = ReflowOptions {
            line_length: 40,
            atomic_spans: true,
            ..Default::default()
        };
        for (open, body, close) in [
            (
                "**",
                "publish_event users alpha beta gamma delta epsilon zeta eta theta",
                "**",
            ),
            (
                "_",
                "Methodology ~1M users alpha beta gamma delta epsilon zeta eta theta",
                "_",
            ),
            (
                "*",
                "Methodology ~1M users alpha beta gamma delta epsilon zeta eta theta",
                "*",
            ),
            (
                "**",
                "publish*event users alpha beta gamma delta epsilon zeta eta theta",
                "**",
            ),
        ] {
            let text = format!("{open}{body}{close}");
            let lines = reflow_line(&text, &options);
            assert!(lines.len() > 1, "{text} was left on one line: {lines:?}");
            assert!(lines.iter().all(|l| l.len() <= 40), "{text}: {lines:?}");
            assert_eq!(lines.join(" "), text);
        }
    }

    #[test]
    fn test_overlong_span_with_stray_marker_stays_whole() {
        // A `*` that belongs to no well-formed span means the content is not
        // fully modelled. Breaking at these spaces would put `* ` at the start
        // of a line, turning literal text into a list item.
        let options = ReflowOptions {
            line_length: 40,
            atomic_spans: true,
            ..Default::default()
        };
        let text = "**alpha * beta gamma delta epsilon zeta eta theta iota kappa**";
        let lines = reflow_line(text, &options);
        assert_eq!(lines, vec![text], "stray marker must keep the span whole");
    }

    #[test]
    fn test_overlong_span_never_breaks_inside_a_nested_reference_link() {
        // A reference-style link only looks like a link once the document's
        // definitions are in scope, so the span's own parse sees plain text and
        // used to break inside the label. The top level holds these atomic, and
        // an inner span has to agree or `fmt` splits a link in one context and
        // not the other.
        let options = ReflowOptions {
            line_length: 30,
            atomic_spans: true,
            defined_references: Some(HashSet::from([
                "ref".to_string(),
                // A bare `[text]` is a link only when its own label is defined.
                "one two three four five six seven".to_string(),
            ])),
            ..Default::default()
        };
        for (text, link) in [
            (
                "_**alpha [one two three four five six seven][ref] beta gamma delta**_",
                "[one two three four five six seven][ref]",
            ),
            (
                "**alpha [one two three four five six seven][ref] beta gamma delta**",
                "[one two three four five six seven][ref]",
            ),
            (
                "_**alpha ![one two three four five six seven][ref] beta gamma delta**_",
                "![one two three four five six seven][ref]",
            ),
            (
                "_**alpha [one two three four five six seven][] beta gamma delta**_",
                "[one two three four five six seven][]",
            ),
            (
                "_**alpha [one two three four five six seven] beta gamma delta**_",
                "[one two three four five six seven]",
            ),
        ] {
            let lines = reflow_line(text, &options);
            assert!(lines.len() > 1, "over-long span should wrap: {lines:?}");
            assert!(
                lines.iter().any(|line| line.contains(link)),
                "{link} must stay on one line: {lines:?}"
            );
            assert_eq!(lines.join(" "), text, "wrapping must only move line breaks");
        }
    }

    #[test]
    fn test_overlong_span_breaks_inside_an_undefined_shortcut_reference() {
        // A bare `[text]` is only a link when its label is defined. With the
        // definitions in scope and no match, it is literal prose and breaks like
        // any other words, exactly as the top level treats it.
        let options = ReflowOptions {
            line_length: 30,
            atomic_spans: true,
            defined_references: Some(HashSet::new()),
            ..Default::default()
        };
        let text = "_**alpha [one two three four five six seven] beta gamma delta**_";
        let lines = reflow_line(text, &options);
        assert!(lines.len() > 1, "over-long span should wrap: {lines:?}");
        assert!(
            !lines
                .iter()
                .any(|line| line.contains("[one two three four five six seven]")),
            "an undefined shortcut is prose and should break: {lines:?}"
        );
        assert_eq!(lines.join(" "), text, "wrapping must only move line breaks");
    }

    #[test]
    fn test_overlong_span_never_breaks_inside_a_nested_attr_list() {
        // A MkDocs/kramdown attr list carries structural interior whitespace, so
        // splitting it rewrites the attributes. The top level holds it whole; an
        // inner span has to agree. Only when the flavor is enabled.
        let attr = "{.highlight key=\"a b c\"}";
        let text = format!("_**alpha beta gamma delta epsilon zeta{attr} eta theta iota kappa**_");
        let options = ReflowOptions {
            line_length: 20,
            atomic_spans: true,
            attr_lists: true,
            ..Default::default()
        };
        let lines = reflow_line(&text, &options);
        assert!(lines.len() > 1, "over-long span should wrap: {lines:?}");
        assert!(
            lines.iter().any(|line| line.contains(attr)),
            "attr list must stay on one line: {lines:?}"
        );
        assert_eq!(lines.join(" "), text, "wrapping must only move line breaks");

        // With the flavor off, the same braces are literal prose and break like
        // any other words, exactly as the top level treats them.
        let plain = ReflowOptions {
            attr_lists: false,
            ..options
        };
        let lines = reflow_line(&text, &plain);
        assert!(
            !lines.iter().any(|line| line.contains(attr)),
            "without the flavor the braces are prose and should break: {lines:?}"
        );
        assert_eq!(lines.join(" "), text, "wrapping must only move line breaks");
    }

    #[test]
    fn test_overlong_emphasis_never_breaks_inside_nested_code_span() {
        // Interior whitespace in a code span is literal, so a break inside one
        // would rewrite the code. The nested span is a single unbreakable unit
        // and its interior survives byte-for-byte.
        let options = ReflowOptions {
            line_length: 30,
            atomic_spans: true,
            ..Default::default()
        };
        let text = "_alpha beta gamma delta epsilon `a  b` zeta eta theta iota kappa_";
        let lines = reflow_line(text, &options);
        assert!(lines.len() > 1, "over-long emphasis should wrap: {lines:?}");
        assert!(
            lines.iter().any(|line| line.contains("`a  b`")),
            "nested code span must stay whole with its interior spaces: {lines:?}"
        );
        for line in &lines {
            assert_eq!(
                line.matches('`').count() % 2,
                0,
                "no line may contain half a code span: {line:?}"
            );
        }
    }

    #[test]
    fn test_definition_list_marker_does_not_start_line() {
        let options = ReflowOptions {
            line_length: 20,
            ..Default::default()
        };
        // Wrap should not start a line with ": "
        let lines = reflow_line("This is a term and : definition here.", &options);
        for line in &lines {
            assert!(
                !line.trim_start().starts_with(": "),
                "Wrapped line should not start with definition marker: {line}"
            );
        }
    }

    #[test]
    fn test_div_marker_does_not_start_line() {
        let options = ReflowOptions {
            line_length: 20,
            ..Default::default()
        };
        // Wrap should not start a line with ":::"
        let lines = reflow_line("This is some text with ::: class marker.", &options);
        for line in &lines {
            assert!(
                !line.trim_start().starts_with(":::"),
                "Wrapped line should not start with div marker: {line}"
            );
        }
    }

    /// Rewrite `content` with `reflow_markdown`, assert the result renders to
    /// the same HTML, and return it.
    ///
    /// ASCII whitespace is removed from both renderings, because a soft line
    /// break renders as a newline where a space rendered as a space. The parse
    /// reads wider than the one this module consults, since it enables definition
    /// lists as well, so a rewrite that changes what a reader's parser sees is
    /// caught even where the module's own parse says nothing.
    ///
    /// Strikethrough and definition lists are enabled because the reflow reads
    /// both as markup. Plain CommonMark renders a definition-list marker as
    /// text, which hides a marker the rewrite moved or absorbed.
    fn reflow_markdown_preserving_rendering(content: &str, options: &ReflowOptions) -> String {
        let render = |text: &str| {
            let mut parser_options = Options::empty();
            parser_options.insert(Options::ENABLE_STRIKETHROUGH);
            parser_options.insert(Options::ENABLE_DEFINITION_LIST);
            let mut html = String::new();
            pulldown_cmark::html::push_html(&mut html, Parser::new_ext(text, parser_options));
            html.retain(|c| !c.is_ascii_whitespace());
            html
        };
        let reflowed = reflow_markdown(content, options);
        assert_eq!(
            render(content),
            render(&reflowed),
            "rendering changed for input: {content:?}"
        );
        reflowed
    }

    /// A paragraph part never ends at a line break an atomic range of the parse
    /// spans.
    ///
    /// `reflow_markdown` joins a paragraph's lines into parts before reflowing
    /// each one, and a sentence ending in the middle of a link, an image, a code
    /// span or an HTML tag is no place to end a part: the newline stays inside
    /// the construct, where its whitespace is structural.
    #[test]
    fn a_paragraph_part_never_ends_inside_an_atomic_construct() {
        let options = ReflowOptions {
            line_length: 0,
            sentence_per_line: true,
            ..Default::default()
        };

        let cases = [
            // A CJK sentence closed by a bracket, inside a link's text.
            ("[（完成。）\n继续。](url)", "[（完成。） 继续。](url)"),
            // The same inside a code span, where the whitespace is literal.
            ("`（完成。）\n继续。`", "`（完成。） 继续。`"),
            // An ASCII sentence inside a link's text. The line joins rather than
            // splitting, which is what the single-line path already produces.
            ("[Done.\nNext](url)", "[Done. Next](url)"),
            // A control: the same sentence outside any construct still splits.
            ("（完成。）\n继续。", "（完成。）\n继续。"),
            ("Done. Next", "Done.\nNext"),
        ];

        for (input, expected) in cases {
            assert_eq!(
                reflow_markdown_preserving_rendering(input, &options),
                expected,
                "input: {input:?}"
            );
        }
    }

    /// A colon alone on a line opens a definition with no text, so a paragraph
    /// ends in front of it and the line the author wrote survives the rewrite.
    #[test]
    fn a_bare_colon_line_ends_the_paragraph_above_it() {
        let options = ReflowOptions {
            line_length: 0,
            sentence_per_line: true,
            ..Default::default()
        };

        for input in ["文章です。\n:", "Done!\n:", "完成。\n:", "Term\n:\nNext term\n: text"] {
            assert_eq!(
                reflow_markdown_preserving_rendering(input, &options),
                input,
                "input: {input:?}"
            );
        }
    }

    /// A definition needs a term on the line before it in the same block, so
    /// the first line of a paragraph is prose whatever it starts with and is
    /// split like any prose. A colon-led line with a line of its block before
    /// it opens a definition and is left as written.
    #[test]
    fn a_colon_leading_the_first_line_of_a_paragraph_is_prose() {
        let options = ReflowOptions {
            line_length: 0,
            sentence_per_line: true,
            ..Default::default()
        };

        for (input, expected) in [
            (
                ":warning: First sentence. Second sentence.",
                ":warning: First sentence.\nSecond sentence.",
            ),
            (
                "Term\n\n:warning: First sentence. Second sentence.",
                "Term\n\n:warning: First sentence.\nSecond sentence.",
            ),
            (
                "# Heading\n:warning: First sentence. Second sentence.",
                "# Heading\n:warning: First sentence.\nSecond sentence.",
            ),
        ] {
            assert_eq!(
                reflow_markdown_preserving_rendering(input, &options),
                expected,
                "input: {input:?}"
            );
        }
        for input in [
            "Term\n:warning: First sentence. Second sentence.",
            ":warning: First sentence.\n:note: Second sentence.",
            "- term\n  :warning: First sentence. Second sentence.",
        ] {
            assert_eq!(
                reflow_markdown_preserving_rendering(input, &options),
                input,
                "input: {input:?}"
            );
        }
    }
}

#[cfg(test)]
mod shortcode_delimiter_tests {
    use super::*;

    #[test]
    fn reflow_preserves_shortcode_arguments_containing_closing_markers() {
        let options = ReflowOptions {
            line_length: 30,
            ..Default::default()
        };
        for (open, close) in [("{{<", ">}}"), ("{{%", "%}}")] {
            for quote in ["`", "\""] {
                let tag =
                    format!("{open} note title={quote}literal {close} friend with some words and more{quote} {close}");
                let line = format!("Before {tag} after with more prose words.");
                let fixed = reflow_line(&line, &options).join("\n");
                assert!(fixed.contains(&tag), "{line:?} -> {fixed:?}");
                assert!(fixed.contains('\n'), "surrounding prose should still reflow");
            }
        }
    }
}
