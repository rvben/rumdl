use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd};
use std::borrow::Cow;
use std::ops::Range;

/// Parse only the Markdown body, but report every range in document bytes.
/// A literal fence in metadata must never open or close a block in the body.
#[derive(Clone, Copy)]
pub(crate) struct MarkdownBody<'a> {
    pub source: &'a str,
    pub start: usize,
    pub front_matter_end: usize,
}

impl<'a> MarkdownBody<'a> {
    pub(crate) fn detect(source: &'a str, offsets: &[usize]) -> Self {
        #[allow(clippy::disallowed_methods)]
        let end = crate::rules::front_matter_utils::FrontMatterUtils::get_front_matter_end_line(source);
        Self::new(source, offsets, end)
    }

    pub(crate) fn new(source: &'a str, offsets: &[usize], front_matter_end: usize) -> Self {
        // The delimiter line is one-based. Its index in the zero-based
        // offsets therefore gives the first body byte, or EOF for metadata alone.
        let start = offsets.get(front_matter_end).copied().unwrap_or(source.len());
        Self {
            source,
            start,
            front_matter_end,
        }
    }

    pub(crate) fn text(self) -> &'a str {
        &self.source[self.start..]
    }

    pub(crate) fn source_range(self, range: Range<usize>) -> Range<usize> {
        self.start + range.start..self.start + range.end
    }

    pub(crate) fn events(self, options: Options) -> impl Iterator<Item = (Event<'a>, Range<usize>)> {
        document_events(self.text(), options).map(move |(event, range)| (event, self.source_range(range)))
    }

    /// Directives and proper names can occur in metadata values. Keep their
    /// code and link exclusions local to the prefix. Ordinary scalar fields
    /// need no second parser.
    pub(crate) fn rich_metadata(self) -> Option<&'a str> {
        let prefix = &self.source[..self.start];
        (!prefix.is_empty()
            && (prefix.contains(['`', '[', '<', '_', '*', '\t']) || prefix.contains("~~~") || prefix.contains("    ")))
        .then_some(prefix)
    }

    pub(crate) fn metadata_events(self) -> impl Iterator<Item = (Event<'a>, Range<usize>)> {
        self.rich_metadata()
            .into_iter()
            .flat_map(|prefix| document_events(prefix, rumdl_parser_options_for(prefix)))
    }
}

/// `content` as a parser with `options` has to see it for a closing fence with a tab
/// after it to close its block.
///
/// CommonMark lets spaces and tabs follow a closing fence. pulldown-cmark's
/// `scan_closing_code_fence` accepts spaces only and runs the block on to the next
/// fence or the end of the document. Each tab after such a fence is a space here,
/// so every byte offset still names the same place in `content`.
///
/// A line that looks like a closing fence can also be code, raw HTML or part of a
/// link title. Those keep their tabs, so no event or definition of a parse holds
/// text that differs from `content`.
///
/// This can go once the parser accepts tabs.
pub(crate) fn closing_fence_view(content: &str, options: Options) -> Cow<'_, str> {
    let candidates = tabbed_fence_lines(content);
    if candidates.is_empty() {
        return Cow::Borrowed(content);
    }
    // A tab and a space differ to the parser only after a closing fence, so with
    // every candidate changed it finds the blocks CommonMark describes.
    let closers = closing_fences(&with_spaces(content, &candidates), &candidates, options);
    if closers.is_empty() {
        return Cow::Borrowed(content);
    }
    Cow::Owned(with_spaces(content, &closers))
}

/// The blanks after each fence that stands alone on its line, but for container
/// prefixes, and has a tab after it.
fn tabbed_fence_lines(content: &str) -> Vec<Range<usize>> {
    let bytes = content.as_bytes();
    let mut found = Vec::new();
    let mut at = 0;
    while let Some(offset) = memchr::memchr(b'\t', &bytes[at..]) {
        let tab = at + offset;
        let blank = |&&b: &&u8| matches!(b, b' ' | b'\t');
        at = tab + bytes[tab..].iter().take_while(blank).count();
        if !matches!(bytes.get(at), None | Some(b'\n' | b'\r')) {
            continue;
        }
        let before = content[..tab].trim_end_matches(' ');
        let Some(marker) = before.chars().next_back().filter(|c| matches!(c, '`' | '~')) else {
            continue;
        };
        let prefix = before.trim_end_matches(marker);
        if before.len() - prefix.len() < 3 {
            continue;
        }
        let line_before = prefix.trim_end_matches([' ', '\t', '>']);
        if line_before.is_empty() || line_before.ends_with(['\n', '\r']) {
            found.push(before.len()..at);
        }
    }
    found
}

/// `content` with a space for every byte of `blanks`.
fn with_spaces(content: &str, blanks: &[Range<usize>]) -> String {
    let mut view = String::with_capacity(content.len());
    let mut copied = 0;
    for blank in blanks {
        view.push_str(&content[copied..blank.start]);
        view.extend(std::iter::repeat_n(' ', blank.len()));
        copied = blank.end;
    }
    view.push_str(&content[copied..]);
    view
}

/// Those of `candidates` that follow the fence closing a code block of `view`: they
/// are in the block, past the line that opens it, and not in its code.
fn closing_fences(view: &str, candidates: &[Range<usize>], options: Options) -> Vec<Range<usize>> {
    let mut closers = Vec::new();
    let mut rest = candidates;
    let mut code_start = None;
    for (event, range) in Parser::new_ext(view, options).into_offset_iter() {
        match event {
            Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(_))) => {
                let opener = view[range.start..].find(['\n', '\r']);
                code_start = opener.map(|length| range.start + length);
            }
            Event::Text(_) if code_start.is_some() => code_start = Some(range.end),
            Event::End(TagEnd::CodeBlock) => {
                if let Some(start) = code_start.take() {
                    // The byte before the blanks is the fence's last marker.
                    rest = &rest[rest.partition_point(|blank| blank.start <= start)..];
                    let inside = rest.partition_point(|blank| blank.start <= range.end);
                    closers.extend_from_slice(&rest[..inside]);
                    rest = &rest[inside..];
                }
            }
            _ => {}
        }
    }
    closers
}

/// The events of a parse of `source`, a document or a part of one that can hold
/// fenced code, with their byte ranges. A parse that needs the parser itself reads
/// [`closing_fence_view`] instead.
#[doc(hidden)]
pub fn document_events(source: &str, options: Options) -> impl Iterator<Item = (Event<'_>, Range<usize>)> {
    let (parser, events) = match closing_fence_view(source, options) {
        Cow::Borrowed(source) => (Some(Parser::new_ext(source, options).into_offset_iter()), Vec::new()),
        Cow::Owned(view) => {
            // The events borrow from `view`, which ends here.
            let events = Parser::new_ext(&view, options)
                .into_offset_iter()
                .map(|(event, range)| (event.into_static(), range))
                .collect();
            (None, events)
        }
    };
    parser.into_iter().flatten().chain(events)
}

/// Standard pulldown-cmark options for rumdl parsing.
///
/// Uses an explicit allowlist rather than `Options::all()` to prevent
/// future pulldown-cmark releases from silently changing parse behavior.
///
/// Notably excludes `ENABLE_YAML_STYLE_METADATA_BLOCKS` and
/// `ENABLE_PLUSES_DELIMITED_METADATA_BLOCKS` because rumdl handles
/// front matter detection independently. These options cause pulldown-cmark
/// to misinterpret `---` horizontal rules as metadata delimiters,
/// corrupting code block detection across the entire document.
pub fn rumdl_parser_options() -> Options {
    let mut options = Options::empty();
    options.insert(Options::ENABLE_TABLES);
    options.insert(Options::ENABLE_FOOTNOTES);
    options.insert(Options::ENABLE_STRIKETHROUGH);
    options.insert(Options::ENABLE_TASKLISTS);
    options.insert(Options::ENABLE_SMART_PUNCTUATION);
    options.insert(Options::ENABLE_HEADING_ATTRIBUTES);
    options.insert(Options::ENABLE_MATH);
    options.insert(Options::ENABLE_GFM);
    options.insert(Options::ENABLE_DEFINITION_LIST);
    options.insert(Options::ENABLE_SUPERSCRIPT);
    options.insert(Options::ENABLE_SUBSCRIPT);
    options.insert(Options::ENABLE_WIKILINKS);
    options
}

/// The parser options for parsing `content`.
///
/// [`rumdl_parser_options`] with the heading attribute extension left out of
/// text where it corrupts the parser's tree (see `has_setext_attribute_line`).
/// Every parse of document text takes its options from here.
pub fn rumdl_parser_options_for(content: &str) -> Options {
    let mut options = rumdl_parser_options();
    if has_setext_attribute_line(content) {
        options.remove(Options::ENABLE_HEADING_ATTRIBUTES);
    }
    options
}

/// Whether `content` has a line that is nothing but a `{...}` block directly
/// followed by a setext underline, once block quote markers and indentation are
/// set aside.
///
/// With heading attributes enabled, pulldown-cmark cuts the attribute block off
/// the end of a setext heading's text. When that block is a whole line inside a
/// block quote or list item, the cut lands on the wrong bytes: the tree is left
/// corrupt, and the parse panics either immediately (debug builds) or when the
/// events are read (release builds). Without the extension the same lines are an
/// ordinary setext heading. The test over-approximates the failing shapes (it
/// also holds at top level, where the parser copes), so that no container,
/// indentation or tab arrangement of the failing shape is missed; the price of a
/// false positive is that such a document reads `{...}` as text.
fn has_setext_attribute_line(content: &str) -> bool {
    fn trimmed(line: &str) -> &str {
        line.trim_start_matches([' ', '\t', '\x0b', '\x0c', '>'])
            .trim_end_matches([' ', '\t', '\x0b', '\x0c'])
    }
    let bytes = content.as_bytes();
    let line_end =
        |from: usize| memchr::memchr2(b'\n', b'\r', &bytes[from..]).map_or(bytes.len(), |offset| from + offset);
    let Some(first) = memchr::memchr(b'{', bytes) else {
        return false;
    };
    // Template-heavy documents may have many braces and no possible underline.
    if memchr::memchr2(b'-', b'=', &bytes[first..]).is_none() {
        return false;
    }
    let mut seek = first;
    while let Some(relative) = memchr::memchr(b'{', &bytes[seek..]) {
        let brace = seek + relative;
        let start = memchr::memrchr2(b'\n', b'\r', &bytes[..brace]).map_or(0, |i| i + 1);
        let end = line_end(brace);
        let text = trimmed(&content[start..end]);
        let next = if bytes.get(end) == Some(&b'\r') && bytes.get(end + 1) == Some(&b'\n') {
            end + 2
        } else {
            (end + 1).min(content.len())
        };
        seek = next;
        if !text.starts_with('{') || !text.ends_with('}') || next == content.len() {
            continue;
        }
        let stop = line_end(next);
        let underline = trimmed(&content[next..stop]);
        if !underline.is_empty() && (underline.bytes().all(|b| b == b'=') || underline.bytes().all(|b| b == b'-')) {
            return true;
        }
    }
    false
}

/// The byte ranges of the code spans in `content` as a reader without math
/// finds them, sorted by start.
///
/// rumdl reads `$...$` and `$$...$$` as math, and a backtick inside math opens
/// no code span. CommonMark has no math, and there that backtick opens a span
/// closing at the next backtick run of its length, inside the math or past it.
/// A rewrite that has to keep a code span's text as written needs both
/// readings, so this one comes from the same parse with only math left out.
pub fn code_span_ranges_without_math(content: &str) -> Vec<(usize, usize)> {
    if !content.contains('`') {
        return Vec::new();
    }
    let mut options = rumdl_parser_options_for(content);
    options.remove(Options::ENABLE_MATH);
    document_events(content, options)
        .filter_map(|(event, range)| {
            matches!(event, pulldown_cmark::Event::Code(_)).then_some((range.start, range.end))
        })
        .collect()
}

/// The byte ranges of the code spans in `text`, a run of inline content such as
/// a heading's, sorted by start and read without math. The brackets of a wikilink
/// are text here, so code between them is found too.
pub(crate) fn inline_code_span_ranges(text: &str) -> Vec<(usize, usize)> {
    if !text.contains('`') {
        return Vec::new();
    }
    inline_ranges(text, |event| matches!(event, pulldown_cmark::Event::Code(_)))
}

/// The byte ranges of the code spans, HTML tags and autolinks in `text`, a run of
/// inline content such as a heading's, sorted by start and read without math.
pub(crate) fn inline_verbatim_ranges(text: &str) -> Vec<(usize, usize)> {
    use pulldown_cmark::Event;
    if !text.contains(['`', '<']) {
        return Vec::new();
    }
    inline_ranges(text, |event| {
        matches!(event, Event::Code(_) | Event::InlineHtml(_)) || is_autolink(event)
    })
}

/// The byte ranges of the autolinks in `text`, a run of inline content such as a
/// heading's, angle brackets included and sorted by start.
pub(crate) fn inline_autolink_ranges(text: &str) -> Vec<(usize, usize)> {
    if !text.contains('<') {
        return Vec::new();
    }
    inline_ranges(text, is_autolink)
}

fn is_autolink(event: &pulldown_cmark::Event) -> bool {
    use pulldown_cmark::{Event, LinkType, Tag};
    matches!(
        event,
        Event::Start(Tag::Link {
            link_type: LinkType::Autolink | LinkType::Email,
            ..
        })
    )
}

/// The byte ranges of the events in `text` that `wanted` picks, read without math
/// and wikilinks.
fn inline_ranges(text: &str, wanted: fn(&pulldown_cmark::Event) -> bool) -> Vec<(usize, usize)> {
    let content = format!("{INLINE_LEAD}{text}");
    let options = rumdl_parser_options_for(&content) - (Options::ENABLE_MATH | Options::ENABLE_WIKILINKS);
    pulldown_cmark::Parser::new_ext(&content, options)
        .into_offset_iter()
        .filter(|(event, _)| wanted(event))
        .map(|(_, range)| (range.start - INLINE_LEAD.len(), range.end - INLINE_LEAD.len()))
        .collect()
}

/// Text before a run of inline content keeps it from opening a block of its own.
const INLINE_LEAD: &str = "x ";

/// The byte ranges of the math in `text`, a run of inline content such as a
/// heading's, delimiters included and sorted by start.
pub(crate) fn inline_math_ranges(text: &str) -> Vec<(usize, usize)> {
    if !text.contains('$') {
        return Vec::new();
    }
    let content = format!("{INLINE_LEAD}{text}");
    pulldown_cmark::Parser::new_ext(&content, rumdl_parser_options_for(&content))
        .into_offset_iter()
        .filter_map(|(event, range)| {
            matches!(
                event,
                pulldown_cmark::Event::InlineMath(_) | pulldown_cmark::Event::DisplayMath(_)
            )
            .then(|| (range.start - INLINE_LEAD.len(), range.end - INLINE_LEAD.len()))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use pulldown_cmark::Parser;

    #[test]
    fn a_tab_after_a_closing_fence_reads_as_a_space() {
        for (content, expected) in [
            ("```\na\n```\t\n", Some("```\na\n``` \n")),
            ("```\na\n``` \t \t\n", Some("```\na\n```    \n")),
            ("```\n\n```\t", Some("```\n\n``` ")),
            ("~~~\na\n~~~~\t", Some("~~~\na\n~~~~ ")),
            ("```\r\na\r\n```\t\r\n\u{e9}", Some("```\r\na\r\n``` \r\n\u{e9}")),
            ("> > ```\n>\t> ```\t\n", Some("> > ```\n>\t> ``` \n")),
            ("````\n```\t\n````\t\n", Some("````\n```\t\n```` \n")),
            ("```\t\n\n```\t\n", Some("```\t\n\n``` \n")),
            (
                "> ```\n> a\n> ```\t\n\n~~~\n~~~\t\n",
                Some("> ```\n> a\n> ``` \n\n~~~\n~~~ \n"),
            ),
            // None of these lines is a closing fence with a tab after it.
            ("\t```\t\n```\t\n", None),
            // The parser ends no line of code at a lone `\r`, also after a space.
            ("```\ra\r```\t\rb", None),
            ("```\t\n", None),
            ("````\n```\t\n", None),
            ("```\na\n~~~\t\n", None),
            ("```\n    ```\t\n", None),
            ("<div>\n```\t\n</div>\n", None),
            ("a\n    ~~~\t\nb\n", None),
            ("a\n    ~~~\t\t\nb\n", None),
            ("[a](/u \"b\n    ~~~\t\nc\")\n", None),
            ("[a]: /u \"b\n    ~~~\t\nc\"\n", None),
            ("```\na\n``` \n", None),
            ("``\t\n", None),
            ("~~`\t\n", None),
            ("a ```\t\n", None),
            ("- ```\t\n", None),
            ("```\tx\n", None),
            ("```\t\u{a0}\n", None),
            ("```go\t\n", None),
            ("a\t\nb\n", None),
            ("\t\n\t", None),
            ("", None),
        ] {
            let view = closing_fence_view(content, rumdl_parser_options());
            assert_eq!(view, expected.unwrap_or(content), "{content:?}");
            assert_eq!(matches!(view, Cow::Owned(_)), expected.is_some(), "{content:?}");
            assert_eq!(view.len(), content.len());
        }
    }

    /// A document with a tabbed closing fence can also have a fence with a tab after it
    /// in a title.
    #[test]
    fn a_title_keeps_its_tab() {
        let content = "```\na\n```\t\n\n[a](/u \"b\n    ~~~\t\nc\")\n";
        let titles: Vec<_> = document_events(content, rumdl_parser_options())
            .filter_map(|(event, _)| match event {
                Event::Start(Tag::Link { title, .. }) => Some(title.to_string()),
                _ => None,
            })
            .collect();
        assert_eq!(titles, ["b\n~~~\t\nc"]);
    }

    /// The code of a longer block can itself be a fence with a tab after it.
    #[test]
    fn events_have_the_text_of_the_source() {
        let content = "````md\n```\t\n````\t\n\n<div>\n```\t\n</div>\n\n<!--\n```\t\n-->\n";
        let texts: Vec<_> = document_events(content, rumdl_parser_options())
            .filter_map(|(event, range)| match event {
                Event::Text(text) | Event::Html(text) => Some((text.to_string(), content[range].to_string())),
                _ => None,
            })
            .collect();
        assert_eq!(
            texts.iter().filter(|(text, _)| text == "```\t\n").count(),
            3,
            "{texts:?}"
        );
        for (text, written) in &texts {
            assert_eq!(text, written);
        }
    }

    fn legacy_has_setext_attribute_line(content: &str) -> bool {
        if !content.contains('{') {
            return false;
        }
        // A line ends at `\n`, `\r\n` or a lone `\r`.
        let lines = content
            .split('\n')
            .flat_map(|line| line.strip_suffix('\r').unwrap_or(line).split('\r'));
        let mut previous_is_attribute_block = false;
        for line in lines {
            let text = line
                .trim_start_matches([' ', '\t', '\x0b', '\x0c', '>'])
                .trim_end_matches([' ', '\t', '\x0b', '\x0c']);
            let is_underline = !text.is_empty() && (text.bytes().all(|b| b == b'=') || text.bytes().all(|b| b == b'-'));
            if previous_is_attribute_block && is_underline {
                return true;
            }
            previous_is_attribute_block = text.starts_with('{') && text.ends_with('}');
        }
        false
    }

    /// Drive a parse to its end the way a consumer does.
    fn parse_fully(content: &str) -> usize {
        Parser::new_ext(content, rumdl_parser_options_for(content))
            .into_offset_iter()
            .count()
    }

    #[test]
    fn parser_survives_a_setext_heading_whose_last_line_is_an_attribute_block() {
        for content in [
            ">o\n>  {}\n>=\n",
            ">o\n>      {}\n>=\n",
            ">o\n>    {}\n>-\n",
            "- o\n   {}\n  =\n",
            "1. o\n     {}\n   =\n",
            ">>o\n>>      {}\n>>=\n",
            "> - o\n>    {}\n>   =\n",
            ">o\n>  \u{c}{}\n>=\n",
            ">o\n>  \u{b}{}\n>=\n",
            ">o\r\n>  {}\r\n>=\r\n",
            ">o\r>  {}\r>=\r",
        ] {
            assert!(parse_fully(content) > 0, "{content:?}");
        }
    }

    #[test]
    fn parser_survives_every_short_combination_of_container_prefixes_and_attribute_lines() {
        let prefixes = ["", ">", "> ", ">  ", ">    ", "- ", "   ", "\t"];
        let bodies = ["o", "{}", "{#a}", "x {}", "=", "-", "---", "", "{ }"];
        let lines: Vec<String> = prefixes
            .iter()
            .flat_map(|p| bodies.iter().map(move |b| format!("{p}{b}")))
            .collect();
        let mut parsed = 0usize;
        for a in &lines {
            for b in &lines {
                parse_fully(&format!("{a}\n{b}\n"));
                for c in &lines {
                    parse_fully(&format!("{a}\n{b}\n{c}\n"));
                    parsed += 1;
                }
            }
        }
        assert!(parsed > 100_000, "corpus too small: {parsed}");
    }

    #[test]
    fn setext_attributes_after_a_dense_line_of_shortcodes() {
        let shortcodes = "{{< highlight c >}}例{{< /highlight >}} ".repeat(512);
        for ending in ["\r", "\n", "\r\n"] {
            let source = format!("{shortcodes}{ending}> {{#例}}{ending}> ---");
            assert!(has_setext_attribute_line(&source));
            // A whole line enclosed in braces can itself be an attribute block.
            assert!(has_setext_attribute_line(&format!("{shortcodes}{ending}> ---")));
            assert!(!has_setext_attribute_line(&format!("text {shortcodes}{ending}> ---")));
        }
    }

    #[test]
    fn setext_attribute_line_detects_the_shapes_that_corrupt_the_parse() {
        for content in [
            ">o\n>  {}\n>=\n",
            "- o\n   {}\n  =\n",
            ">o\n>  \u{c}{}\n>=\n",
            ">o\n>  {}\u{b}\n>-\n",
            ">o\r\n>  {}\r\n>=\r\n",
            ">o\r>  {}\r>=\r",
            "> > o\n> >   {#a .b}\n> > ---\n",
        ] {
            assert!(has_setext_attribute_line(content), "{content:?}");
            assert!(
                !rumdl_parser_options_for(content).contains(Options::ENABLE_HEADING_ATTRIBUTES),
                "{content:?}"
            );
        }
    }

    #[test]
    fn setext_attribute_line_leaves_other_text_with_attributes_enabled() {
        for content in [
            "# Heading {#id}\n",
            "Title {#id}\n=====\n",
            ">o\n>    x{}\n>=\n",
            "{}\n\n---\n",
            "{\"a\": 1}\n",
            "plain text\n",
            "{}\nnot an underline\n",
            "{}\n",
        ] {
            assert!(!has_setext_attribute_line(content), "{content:?}");
            assert!(
                rumdl_parser_options_for(content).contains(Options::ENABLE_HEADING_ATTRIBUTES),
                "{content:?}"
            );
        }
    }

    /// Every parse of document text goes through `rumdl_parser_options_for`, so no
    /// call site can hand the parser text it cannot survive.
    #[test]
    fn production_code_derives_parser_options_from_the_text_it_parses() {
        fn rust_files(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    rust_files(&path, out);
                } else if path.extension().is_some_and(|ext| ext == "rs") {
                    out.push(path);
                }
            }
        }

        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut files = Vec::new();
        rust_files(&src, &mut files);
        assert!(files.len() > 100, "source scan found only {} files", files.len());

        let mut offenders = Vec::new();
        for path in files {
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            if name == "parser_options.rs" || name == "tests.rs" || name.ends_with("_tests.rs") {
                continue;
            }
            let source = std::fs::read_to_string(&path).unwrap();
            let production = source.split("#[cfg(test)]").next().unwrap_or(&source);
            for (number, line) in production.lines().enumerate() {
                let code = line.split("//").next().unwrap_or(line);
                if code.contains("rumdl_parser_options()") {
                    offenders.push(format!("{}:{}", path.display(), number + 1));
                }
            }
        }
        assert!(
            offenders.is_empty(),
            "use rumdl_parser_options_for(<text>) instead of rumdl_parser_options() at: {offenders:#?}"
        );
    }

    #[test]
    fn attribute_candidates_match_the_legacy_line_walk() {
        let mut lines = Vec::new();
        for prefix in ["", ">", "> ", "\t", " > \t", "\x0b", "\x0c", "\u{a0}"] {
            for body in ["{}", "{#a}", "{ }", "a{}", "{}a", "{", "}", "=", "-", "---", "===", ""] {
                lines.push(format!("{prefix}{body}"));
            }
        }
        for a in &lines {
            for b in &lines {
                for ending in ["\n", "\r\n", "\r"] {
                    for source in [format!("{a}{ending}{b}"), format!("x\n{a}{ending}{b}\r\n")] {
                        assert_eq!(
                            has_setext_attribute_line(&source),
                            legacy_has_setext_attribute_line(&source),
                            "{source:?}"
                        );
                    }
                }
            }
        }
    }

    proptest::proptest! {
        #[test]
        fn attribute_candidates_match_generated_line_walk(
            pieces in proptest::collection::vec(
                proptest::sample::select(vec!["{", "}", "\n", "\r", "\r\n", ">", " ", "\t", "\x0b", "\x0c", "é", "\u{a0}", "=", "-", "--", "===", "abc", "\"", "{}"]),
                0..100,
            )
        ) {
            let source = pieces.concat();
            proptest::prop_assert_eq!(has_setext_attribute_line(&source), legacy_has_setext_attribute_line(&source), "{:?}", source);
        }
    }
}
