//! Hugo/Quarto shortcode boundaries, including quoted argument values.

use crate::utils::regex_cache::HUGO_SHORTCODE_REGEX;
use std::collections::HashMap;

/// Yield shortcode byte ranges without splitting a quoted argument at `>}}`
/// or `%}}`. The iterator only scans through the next match, so reflow can
/// reuse its existing cached searches without collecting the remaining text.
pub(crate) fn shortcode_ranges(content: &str) -> impl Iterator<Item = (usize, usize)> + '_ {
    ShortcodeRanges {
        content,
        cursor: 0,
        recover_tail: false,
    }
}

struct ShortcodeRanges<'a> {
    content: &'a str,
    // Starts at zero and advances only to ASCII delimiter or regex boundaries.
    cursor: usize,
    recover_tail: bool,
}

impl Iterator for ShortcodeRanges<'_> {
    type Item = (usize, usize);

    fn next(&mut self) -> Option<Self::Item> {
        if !self.recover_tail {
            let bytes = self.content.as_bytes();
            let mut search = self.cursor;
            let start = loop {
                let start = search + super::find_ascii_delimiter(&self.content[search..], "{{")?;
                if matches!(bytes.get(start + 2), Some(b'<' | b'%')) {
                    break start;
                }
                // A rejected pair can overlap the next opener: {{{< begins
                // a shortcode at its second brace.
                search = start + 1;
            };
            let marker = if bytes[start + 2] == b'<' { b'>' } else { b'%' };
            let mut pos = start + 3;
            let mut quote = None;
            let mut escaped_outer = false;
            let mut parameter_start = true;
            let mut has_equals = false;

            while pos < bytes.len() {
                let byte = bytes[pos];
                if let Some(delimiter) = quote {
                    // Hugo raw strings end at the next backtick. Normal
                    // double quotes ignore a quote preceded by a backslash;
                    // the escaped-outer-quote syntax ends at the next quote.
                    if byte == delimiter && (delimiter == b'`' || escaped_outer || bytes[pos - 1] != b'\\') {
                        quote = None;
                        parameter_start = false;
                    }
                } else if matches!(byte, b'>' | b'%') && bytes.get(pos + 1..pos + 3) == Some(b"}}") {
                    if byte == marker {
                        self.cursor = pos + 3;
                        return Some((start, self.cursor));
                    }
                    // Preserve the legacy boundary for mismatched delimiters.
                    break;
                } else if parameter_start && matches!(byte, b'`' | b'"') {
                    quote = Some(byte);
                    escaped_outer = false;
                } else if parameter_start && byte == b'\\' && bytes.get(pos + 1) == Some(&b'"') {
                    quote = Some(b'"');
                    escaped_outer = true;
                    pos += 1;
                } else {
                    // Apostrophes and quotes inside bare values are ordinary
                    // argument characters, not Hugo string delimiters.
                    if byte.is_ascii_whitespace() {
                        parameter_start = true;
                        has_equals = false;
                    } else if byte == b'=' && !has_equals {
                        parameter_start = true;
                        has_equals = true;
                    } else {
                        parameter_start = false;
                    }
                }
                pos += 1;
            }

            // Unterminated strings/tags retain the previous recovery behavior.
            // Recover the whole remaining tail with the regex once instead of
            // rescanning it for each later malformed opener.
            self.cursor = start;
            self.recover_tail = true;
        }

        let found = HUGO_SHORTCODE_REGEX.find(&self.content[self.cursor..])?;
        let range = (self.cursor + found.start(), self.cursor + found.end());
        self.cursor = range.1;
        Some(range)
    }
}

/// The delimiter of the shortcode `tag`, and whether it closes, when it is one of a
/// paired `highlight` shortcode. A tag whose own delimiters differ is none.
fn highlight_tag(tag: &str) -> Option<(u8, bool)> {
    let delimiter = tag.as_bytes()[2];
    let end = if delimiter == b'<' { ">}}" } else { "%}}" };
    let name = tag.strip_suffix(end)?[3..].trim();
    // Hugo reads `{{< / highlight >}}` as a closing tag too.
    if name.strip_prefix('/').map(str::trim_start) == Some("highlight") {
        Some((delimiter, true))
    } else {
        (name.split_whitespace().next() == Some("highlight") && !name.ends_with('/')).then_some((delimiter, false))
    }
}

/// The opening and closing tag of each paired `highlight` shortcode in
/// `content`, in the order the pairs close, and the opening tags that nothing closes.
/// Hugo passes what is between a pair to its code renderer, whichever delimiters are
/// used, so it is never Markdown.
pub(crate) struct HighlightTags {
    pairs: Vec<HighlightPair>,
    never_closed: ByteRanges,
}

impl HighlightTags {
    pub(crate) fn read(content: &str) -> Self {
        let mut open: Vec<(u8, (usize, usize))> = Vec::new();
        let mut pairs = Vec::new();
        for (start, end) in shortcode_ranges(content) {
            match highlight_tag(&content[start..end]) {
                Some((delimiter, true)) => {
                    if let Some(&(marker, opener)) = open.last()
                        && marker == delimiter
                    {
                        open.pop();
                        pairs.push(HighlightPair {
                            opener,
                            closer: (start, end),
                        });
                    }
                }
                Some((delimiter, false)) => open.push((delimiter, (start, end))),
                None => {}
            }
        }
        Self {
            pairs,
            never_closed: open.into_iter().map(|(_, tag)| tag).collect(),
        }
    }

    pub(crate) fn has_pairs(&self) -> bool {
        !self.pairs.is_empty()
    }

    /// Filter pairs in closing order. A literal opener still consumes its closer.
    pub(crate) fn active(&self, is_literal: impl Fn(usize) -> bool) -> Vec<HighlightPair> {
        self.pairs
            .iter()
            .copied()
            .filter(|pair| !is_literal(pair.opener.0))
            .collect()
    }
}

/// The byte ranges of a paired `highlight` shortcode's two tags.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct HighlightPair {
    pub(crate) opener: (usize, usize),
    pub(crate) closer: (usize, usize),
}

/// The paired `highlight` shortcodes of `content`, without those whose opening
/// tag is itself text of some code according to `is_literal`. Such a pair is
/// dropped whole, so its closing tag closes no other shortcode.
pub(crate) fn active_highlights(content: &str, is_literal: impl Fn(usize) -> bool) -> Vec<HighlightPair> {
    if !content.contains("highlight") {
        return Vec::new();
    }
    let mut pairs = HighlightTags::read(content).pairs;
    pairs.retain(|pair| !is_literal(pair.opener.0));
    pairs
}

/// The range of the sorted, disjoint `ranges` that holds `at`.
fn containing(ranges: &[(usize, usize)], at: usize) -> Option<(usize, usize)> {
    let next = ranges.partition_point(|&(_, end)| end <= at);
    ranges.get(next).copied().filter(|&(start, _)| start <= at)
}

/// The character and length of the code fence that opens or closes on `line`, past
/// the prefix of a quote.
fn opened_fence(line: &str) -> Option<Fence> {
    let text = line.trim_start_matches(is_line_prefix).trim_end();
    let marker = text.chars().next().filter(|c| matches!(c, '`' | '~'))?;
    let run = text.chars().take_while(|&c| c == marker).count();
    (run >= 3 && !(marker == '`' && text[run..].contains('`'))).then_some((marker, run))
}

/// The columns between the last quote marker of `prefix`, with the space that belongs
/// to it, and the end of `prefix`.
fn indent_width(prefix: &str) -> usize {
    let (mut column, mut base) = (0, 0);
    let mut after_quote = false;
    for c in prefix.chars() {
        column += if c == '\t' { 4 - column % 4 } else { 1 };
        if c == '>' || (after_quote && c == ' ') {
            base = column;
        }
        after_quote = c == '>';
    }
    column - base
}

/// Where the last line starts in the closed code block at `block` that would open a
/// fence like its own, of `marker` and at least `length` long, were it not code. A
/// line with nothing after such a run would have closed the block, so it is none. A
/// fence is indented at most three columns in its container, which is no deeper than
/// any line of the block.
fn last_inner_fence(content: &str, block: (usize, usize), (marker, length): (char, usize)) -> Option<usize> {
    let line_start = content[..block.0].rfind('\n').map_or(0, |at| at + 1);
    let depth = quote_depth(&content[line_start..block.0]);
    let indent = |line: &str| indent_width(&line[..body_prefix(line, depth)]);
    let text = content[block.0..block.1].trim_end();
    let opener = line_start..block.0 + text.len() - text.trim_start_matches(is_line_prefix).len();
    let container = text
        .lines()
        .skip(1)
        .filter(|line| !line.trim_start_matches(is_line_prefix).is_empty())
        .map(indent)
        .fold(indent_width(&content[opener]), usize::min);
    let mut end = block.0 + text.len();
    text.rsplit('\n').find_map(|line| {
        let start = end - line.len();
        end = start.saturating_sub(1);
        let opens = opened_fence(line).is_some_and(|(found, run)| {
            let after = line.trim_start_matches(is_line_prefix)[run..].trim();
            found == marker && run >= length && !after.is_empty()
        });
        (opens && start > block.0 && indent(line) <= container + 3).then_some(start)
    })
}

/// Where the closed code block at `block` last shows that the code of one shortcode
/// opened it and that of another closed it, when it does: at an opening tag that is
/// closed after it, so not one of those that are `never_closed`, or at a fence that
/// could close the first one too.
fn second_body_in(
    content: &str,
    block: (usize, usize),
    fence: Fence,
    never_closed: &[(usize, usize)],
) -> Option<usize> {
    let open = HighlightTags::read(&content[block.0..block.1]).never_closed;
    let opener = open
        .iter()
        .map(|&(start, end)| (block.0 + start, block.0 + end))
        .rfind(|tag| never_closed.binary_search(tag).is_err())
        .map(|(start, _)| start);
    opener.max(last_inner_fence(content, block, fence))
}

/// The marker of a code fence and its length.
type Fence = (char, usize);

/// The opening fence of the code block at `block`, as its marker and length, and
/// whether the last line closes it, or `None` when the block is not a fenced one.
fn fence_is_closed(content: &str, block: (usize, usize)) -> Option<(Fence, bool)> {
    let text = content[block.0..block.1].trim_end_matches(is_line_prefix);
    let (first, rest) = text.split_once('\n').unwrap_or((text, ""));
    let (marker, length) = opened_fence(first)?;
    let last = rest.rsplit('\n').next().unwrap_or_default();
    let run = last.trim_start_matches(is_line_prefix);
    let closed = run.len() >= length && run.chars().all(|c| c == marker);
    Some(((marker, length), closed))
}

/// Whether `text` has a tag of a `highlight` shortcode.
pub(crate) fn has_highlight_tag(text: &str) -> bool {
    text.contains("highlight") && shortcode_ranges(text).any(|(start, end)| highlight_tag(&text[start..end]).is_some())
}

fn rest_of_line_is_blank(text: &str) -> bool {
    text.chars()
        .find(|&c| c == '\n' || !c.is_whitespace())
        .is_none_or(|c| c == '\n')
}

/// The sorted starts of the opening `highlight` tags of `content` that only a
/// closing tag shown as an example would close: a document that is not built by
/// Hugo can name either tag. `code_blocks` and `code_spans` are the parser's
/// reading of `content` as it is written.
///
/// A fence that nothing closes is itself part of the code, left open by it. Other
/// code around the closing tag makes that tag an example when the opening tag
/// shares its line, since a sentence could be naming it. An opening tag alone on
/// its line owns what follows, unless a code span that starts on the line of the
/// closing tag holds that tag, or a complete fence does and nothing says that two
/// bodies opened and closed it: a later `highlight` tag that is closed after it or a
/// fence that could close it too, or one of its marker left open further on.
pub(crate) fn unclosed_highlights(
    content: &str,
    tags: &HighlightTags,
    code_blocks: &[(usize, usize)],
    code_spans: &[(usize, usize)],
) -> Vec<usize> {
    // A closing tag can only be an example inside a block or span of code.
    if code_blocks.is_empty() && code_spans.is_empty() {
        return Vec::new();
    }
    // Where the last fence of each marker that nothing closes starts.
    let mut left_open: Option<[usize; 2]> = None;
    // Many closing tags can share a block of code, so each is read once: whether it is
    // a closed fence, where it last shows a second body, and where the first line of a
    // code span ends, all by where the code starts.
    let mut fences: HashMap<usize, Option<(Fence, bool)>> = HashMap::new();
    let mut first_lines: HashMap<usize, usize> = HashMap::new();
    let mut second_bodies: HashMap<usize, Option<usize>> = HashMap::new();
    let mut pairs = tags.pairs.clone();
    pairs.sort_unstable_by_key(|pair| pair.opener.0);
    // Many shortcodes can share a line, so what is before each on it is read once.
    let mut read_to = 0;
    let mut text_before = false;
    let mut unclosed: Vec<usize> = pairs
        .into_iter()
        .filter(|&HighlightPair { opener, closer }| {
            for c in content[read_to..opener.0].chars() {
                text_before = c != '\n' && (text_before || c.is_alphabetic());
            }
            read_to = opener.0;
            let alone = !text_before && rest_of_line_is_blank(&content[opener.1..]);
            if let Some(block) = containing(code_blocks, closer.0) {
                match *fences.entry(block.0).or_insert_with(|| fence_is_closed(content, block)) {
                    Some((fence @ (marker, _), true)) if alone => {
                        second_bodies
                            .entry(block.0)
                            .or_insert_with(|| second_body_in(content, block, fence, &tags.never_closed))
                            .is_none_or(|at| at < closer.1)
                            && left_open.get_or_insert_with(|| {
                                ['`', '~'].map(|marker| {
                                    code_blocks
                                        .iter()
                                        .rfind(|&&block| {
                                            fence_is_closed(content, block)
                                                .is_some_and(|((found, _), closed)| found == marker && !closed)
                                        })
                                        .map_or(0, |&(start, _)| start)
                                })
                            })[usize::from(marker == '~')]
                                < block.1
                    }
                    Some((_, closed)) => closed,
                    None => !alone,
                }
            } else {
                // A backtick on an earlier line of the code can pair with one after
                // the closing tag.
                containing(code_spans, closer.0).is_some_and(|(start, end)| {
                    !alone
                        || closer.0
                            <= *first_lines
                                .entry(start)
                                .or_insert_with(|| content[start..end].find('\n').map_or(end, |at| start + at))
                })
            }
        })
        .map(|pair| pair.opener.0)
        .collect();
    unclosed.sort_unstable();
    unclosed
}

/// The paired `highlight` shortcodes of `content` as a line scan sees them:
/// outside fenced code, where a fence written in a body opens nothing. A parser
/// has to confirm them, as the scan knows no other kind of code. `is_literal`
/// tells which opening tags the parser reads as text in `content` as it is
/// written: masking what follows a tag in a code span would remove the backticks
/// that make it one.
pub(crate) fn likely_highlights(
    content: &str,
    paired: &HighlightTags,
    is_literal: impl Fn(usize) -> bool,
) -> Vec<HighlightPair> {
    let mut tags = shortcode_ranges(content).peekable();
    let mut fence: Option<Fence> = None;
    let mut open_bodies = 0usize;
    let mut literal = Vec::new();
    let mut line_end = 0;
    for line in content.split_inclusive('\n') {
        line_end += line.len();
        let mut in_fence = fence.is_some();
        if open_bodies == 0 {
            let found = opened_fence(line);
            match (fence, found) {
                (Some((opened_by, length)), Some((marker, run))) => {
                    let text = line.trim_start_matches(is_line_prefix).trim_end();
                    if marker == opened_by && run >= length && run == text.len() {
                        fence = None;
                    }
                }
                (None, Some(_)) => {
                    fence = found;
                    in_fence = true;
                }
                _ => {}
            }
        }
        while let Some((start, end)) = tags.next_if(|&(start, _)| start < line_end) {
            match highlight_tag(&content[start..end]) {
                Some((_, true)) => open_bodies = open_bodies.saturating_sub(1),
                Some((_, false)) if in_fence || is_literal(start) => literal.push(start),
                Some((_, false)) => open_bodies += 1,
                None => {}
            }
        }
    }
    paired.active(|at| literal.binary_search(&at).is_ok())
}

/// The whole lines of `content` that hold the bodies of `pairs`, as sorted,
/// disjoint byte ranges. A tag's own line is included only when code shares it,
/// and a shortcode written on one line has no range, since prose can surround it.
pub(crate) fn highlight_body_lines(content: &str, pairs: &[HighlightPair]) -> Vec<(usize, usize)> {
    let bodies = outermost(pairs)
        .into_iter()
        .filter_map(|HighlightPair { opener, closer }| {
            let body = &content[opener.1..closer.0];
            let first_break = body.find('\n')?;
            let last_break = body.rfind('\n')?;
            let line_start = content[..opener.0].rfind('\n').map_or(0, |at| at + 1);
            let start = if body[..first_break].bytes().all(is_blank) {
                opener.1 + first_break + 1
            } else {
                line_start
            };
            // A closing tag in a quote or list item follows its line's prefix.
            let last_line = &body[last_break + 1..];
            let end = if body_prefix(last_line, quote_depth(&content[line_start..opener.0])) == last_line.len() {
                opener.1 + last_break + 1
            } else {
                content[closer.1..]
                    .find('\n')
                    .map_or(content.len(), |at| closer.1 + at + 1)
            };
            (start < end).then_some((start, end))
        });
    let mut merged: Vec<(usize, usize)> = Vec::new();
    for (start, end) in bodies {
        match merged.last_mut() {
            Some(last) if start < last.1 => last.1 = last.1.max(end),
            _ => merged.push((start, end)),
        }
    }
    merged
}

fn is_line_prefix(c: char) -> bool {
    c.is_whitespace() || c == '>'
}

/// Whether `byte` is blank space on a line of a body.
fn is_blank(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\r')
}

/// How many quotes hold the text after `before`, the start of its line.
pub(crate) fn quote_depth(before: &str) -> usize {
    let mut rest = before.trim_start();
    let mut depth = 0;
    loop {
        if let Some(quoted) = rest.strip_prefix('>') {
            depth += 1;
            rest = quoted.trim_start();
            continue;
        }
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        let item = if digits == 0 {
            rest.strip_prefix(['-', '+', '*'])
        } else {
            rest[digits..].strip_prefix(['.', ')'])
        };
        match item {
            Some(item) if item.starts_with([' ', '\t']) => rest = item.trim_start(),
            _ => return depth,
        }
    }
}

/// The length of the indentation and quote markers that hold a `line` of a body in
/// its container, `depth` quotes deep. Any other `>` is code.
pub(crate) fn body_prefix(line: &str, mut depth: usize) -> usize {
    line.bytes()
        .take_while(|&byte| {
            let marker = byte == b'>' && depth > 0;
            depth -= usize::from(marker);
            marker || is_blank(byte)
        })
        .count()
}

/// The pairs that are in no other one, in document order.
fn outermost(pairs: &[HighlightPair]) -> Vec<HighlightPair> {
    let mut pairs = pairs.to_vec();
    pairs.sort_unstable_by_key(|pair| pair.opener.0);
    let mut covered = 0;
    pairs.retain(|pair| {
        let keep = pair.opener.0 >= covered;
        covered = covered.max(pair.closer.1);
        keep
    });
    pairs
}

/// `content` with the text of each body in `pairs` replaced by plain letters, so
/// a Markdown parser reads nothing in it. Every byte offset and line ending
/// stays, and so do the indentation and quote markers that hold the body in its
/// container, and blank space that ends the line of an opening tag.
pub(crate) fn mask_highlight_bodies(content: &str, pairs: &[HighlightPair]) -> String {
    let mut masked = content.as_bytes().to_vec();
    let mut read_to = 0;
    let mut depth = 0;
    for HighlightPair { opener, closer } in outermost(pairs) {
        let before = &content[read_to..opener.0];
        if read_to == 0 || before.contains('\n') {
            let line_start = before.rfind('\n').map_or(0, |at| at + 1);
            depth = quote_depth(&before[line_start..]);
        }
        read_to = opener.0;
        let mut start = opener.1;
        for (index, line) in content[opener.1..closer.0].split_inclusive('\n').enumerate() {
            let text = line.trim_end_matches(['\r', '\n']);
            // Blank space that ends the opening tag's line is no code either.
            let blank = text.bytes().take_while(|&byte| is_blank(byte)).count();
            let kept = match index {
                0 if blank == text.len() && text.len() < line.len() => blank,
                0 => 0,
                _ => body_prefix(text, depth),
            };
            // A carriage return alone ends a line too.
            let body = &mut masked[start + kept..start + text.len()];
            if body.contains(&b'\r') {
                for part in body.split_mut(|&byte| byte == b'\r') {
                    part.fill(b'x');
                }
            } else {
                body.fill(b'x');
            }
            start += line.len();
        }
    }
    String::from_utf8(masked).expect("whole characters are replaced by ASCII")
}

/// `content` with the bodies that span lines masked, as by [`mask_highlight_bodies`].
pub(crate) fn mask_multiline_highlight_bodies(content: &str, pairs: &[HighlightPair]) -> String {
    // A body in another spans no more lines than that one, so each line is read once.
    let mut multiline = outermost(pairs);
    multiline.retain(|pair| content[pair.opener.1..pair.closer.0].contains('\n'));
    mask_highlight_bodies(content, &multiline)
}

/// Where the opening `highlight` tags of `text` end, in order. The parser has
/// resolved escapes and character references in it, which can leave a delimiter or
/// quote in it that the source does not have there, so each `}}` also ends a tag that
/// the last delimiter before it opens.
fn opening_tag_ends(text: &str) -> Vec<usize> {
    let opens = |start: usize, end: usize| matches!(highlight_tag(&text[start..end]), Some((_, false)));
    let mut ends: Vec<usize> = shortcode_ranges(text)
        .filter(|&(start, end)| opens(start, end))
        .map(|(_, end)| end)
        .collect();
    let mut from = 0;
    let mut opener = None;
    for (at, _) in text.match_indices("}}") {
        let end = at + 2;
        opener = ["{{<", "{{%"]
            .iter()
            .filter_map(|delimiter| text[from..at].rfind(delimiter))
            .max()
            .map(|start| from + start)
            .or(opener);
        if opener.is_some_and(|start| end - start >= 6 && opens(start, end)) {
            ends.push(end);
        }
        from = end;
    }
    ends.sort_unstable();
    ends.dedup();
    ends
}

/// Puts masked code back into text a parser took from a masked document.
pub(crate) struct MaskedBodies<'a> {
    source: &'a str,
    masked: &'a str,
    /// The byte range between the tags of each shortcode with code, in document order.
    bodies: Vec<(usize, usize)>,
}

impl<'a> MaskedBodies<'a> {
    /// `masked` is `source` with `bodies` masked, as by [`mask_highlight_bodies`].
    pub(crate) fn new(source: &'a str, masked: &'a str, bodies: impl Iterator<Item = (usize, usize)>) -> Self {
        let mut bodies: Vec<(usize, usize)> = bodies.collect();
        bodies.sort_unstable();
        let mut covered = 0;
        bodies.retain(|&(start, end)| {
            let keep = start >= covered;
            covered = covered.max(end);
            keep && masked[start..end].contains('x')
        });
        Self { source, masked, bodies }
    }

    /// `texts`, which the parser read in this order in `span` of the masked
    /// document, with the code of the source, or `None` when they hold none. The
    /// parser can have resolved escapes in them and removed the prefix of a
    /// container from their lines. They end `span`: code before them in it, such as
    /// in a link's label, is not theirs.
    pub(crate) fn restore<const N: usize>(
        &self,
        span: std::ops::Range<usize>,
        texts: [&str; N],
    ) -> Option<[String; N]> {
        if !texts.iter().any(|text| text.contains("}}")) {
            return None;
        }
        let first = self.bodies.partition_point(|&(start, _)| start < span.start);
        let count = self.bodies[first..].partition_point(|&(_, end)| end <= span.end);
        // Later code is looked for first, so that it is not taken for code before it
        // with the same length.
        let mut found: Vec<(usize, std::ops::Range<usize>, String)> = Vec::new();
        let mut bodies = self.bodies[first..first + count].iter().rev();
        let mut body = bodies.next();
        for (index, text) in texts.iter().enumerate().rev() {
            for at in opening_tag_ends(text).into_iter().rev() {
                let Some(&code_range) = body else { break };
                if let Some((end, code)) = self.code_at(text, at, code_range) {
                    found.push((index, at..end, code));
                    body = bodies.next();
                }
            }
        }
        if found.is_empty() {
            return None;
        }
        let mut restored = texts.map(|text| String::with_capacity(text.len()));
        let mut copied = [0; N];
        for (index, range, code) in found.into_iter().rev() {
            restored[index].push_str(&texts[index][copied[index]..range.start]);
            restored[index].push_str(&code);
            copied[index] = range.end;
        }
        for (index, text) in texts.iter().enumerate() {
            restored[index].push_str(&text[copied[index]..]);
        }
        Some(restored)
    }

    /// The source of `text`, which the masked document has at `start` as it is.
    pub(crate) fn source_of(&self, start: usize, text: &str) -> Option<&'a str> {
        let range = start..start + text.len();
        (self.masked.get(range.clone()) == Some(text)).then(|| &self.source[range])
    }

    /// The end of the masked `body` that starts at `at` in `text`, and its code.
    fn code_at(&self, text: &str, at: usize, body: (usize, usize)) -> Option<(usize, String)> {
        let mut code = String::new();
        let mut rest = &text[at..];
        let skip_prefix = |rest: &mut &str, code: &mut String| {
            let length = rest.len() - rest.trim_start_matches(is_line_prefix).len();
            code.push_str(&rest[..length]);
            *rest = &rest[length..];
        };
        let masked = &self.masked[body.0..body.1];
        let mut start = 0;
        while let Some(found) = masked[start..].find('x') {
            start += found;
            let length = masked[start..].bytes().take_while(|&byte| byte == b'x').count();
            skip_prefix(&mut rest, &mut code);
            rest = rest.strip_prefix(&masked[start..start + length])?;
            code.push_str(&self.source[body.0 + start..body.0 + start + length]);
            start += length;
        }
        skip_prefix(&mut rest, &mut code);
        rest.starts_with("{{").then_some((text.len() - rest.len(), code))
    }
}

/// Where the code of an indented block that ends at `end` goes on after a highlighted
/// body, which ends at `body_end`. The parser reads an indented closing tag as code,
/// but it is none, and code can only follow it after a blank line. `end` when no code
/// follows.
pub(crate) fn code_start_after_highlight(content: &str, body_end: usize, end: usize) -> usize {
    if body_end >= end {
        return end;
    }
    let mut start = body_end;
    let mut after_blank = false;
    for line in content[body_end..end].split_inclusive('\n') {
        if line.trim().is_empty() {
            after_blank = true;
        } else if after_blank {
            return start;
        }
        start += line.len();
    }
    end
}

/// Whether one of the sorted `newlines` lies in `start..end`.
fn spans_lines(newlines: &[usize], start: usize, end: usize) -> bool {
    let next = newlines.partition_point(|&at| at < start);
    newlines.get(next).is_some_and(|&at| at < end)
}

type ByteRanges = Vec<(usize, usize)>;

/// The bodies of `pairs` in `content` that span lines, and those on one line, both
/// sorted. A body on one line that lies in another is left out.
pub(crate) fn split_highlight_bodies(content: &str, pairs: &[HighlightPair]) -> (ByteRanges, ByteRanges) {
    if pairs.is_empty() {
        return (Vec::new(), Vec::new());
    }
    let newlines: Vec<usize> = content.match_indices('\n').map(|(at, _)| at).collect();
    let mut bodies: Vec<(usize, usize)> = pairs.iter().map(|pair| (pair.opener.1, pair.closer.0)).collect();
    bodies.sort_unstable();
    let (mut multiline, mut single): (Vec<_>, Vec<_>) = bodies
        .into_iter()
        .partition(|&(start, end)| spans_lines(&newlines, start, end));
    for bodies in [&mut multiline, &mut single] {
        let mut covered = 0;
        bodies.retain(|&(start, end)| {
            let keep = start >= covered;
            covered = covered.max(end);
            keep
        });
    }
    (multiline, single)
}

/// The template code of `content`: its shortcode tags, where a `highlight`
/// shortcode of `pairs` whose code has no line break is a single range, code
/// included.
pub(crate) fn template_ranges(content: &str, pairs: &[HighlightPair]) -> Vec<(usize, usize)> {
    if pairs.is_empty() {
        return shortcode_ranges(content).collect();
    }
    let newlines: Vec<usize> = content.match_indices('\n').map(|(at, _)| at).collect();
    let mut ranges: Vec<(usize, usize)> = pairs
        .iter()
        .filter(|pair| !spans_lines(&newlines, pair.opener.1, pair.closer.0))
        .map(|pair| (pair.opener.0, pair.closer.1))
        .collect();
    if ranges.is_empty() {
        return shortcode_ranges(content).collect();
    }
    ranges.extend(shortcode_ranges(content));
    ranges.sort_unstable_by_key(|&(start, end)| (start, std::cmp::Reverse(end)));
    // Tags are disjoint and pairs nest, so a range starting inside the last one
    // is part of it.
    let mut covered = 0;
    ranges.retain(|&(start, end)| {
        let keep = start >= covered;
        covered = covered.max(end);
        keep
    });
    ranges
}

/// The template code of `text`, a run of inline content, by [`template_ranges`].
pub(crate) fn inline_template_ranges(text: &str) -> Vec<(usize, usize)> {
    if !text.contains("highlight") {
        return shortcode_ranges(text).collect();
    }
    template_ranges(text, &inline_highlights(text))
}

/// The `highlight` shortcodes of `text`, a run of inline content, from the start of
/// the opening tag to the end of the closing one.
pub(crate) fn inline_highlight_ranges(text: &str) -> Vec<(usize, usize)> {
    inline_highlights(text)
        .iter()
        .map(|pair| (pair.opener.0, pair.closer.1))
        .collect()
}

/// `text`, a run of inline content such as a table row, with the code of its
/// `highlight` shortcodes masked, as by [`mask_highlight_bodies`].
pub(crate) fn mask_inline_highlights(text: &str) -> std::borrow::Cow<'_, str> {
    let pairs = inline_highlights(text);
    if pairs.is_empty() {
        std::borrow::Cow::Borrowed(text)
    } else {
        std::borrow::Cow::Owned(mask_highlight_bodies(text, &pairs))
    }
}

fn inline_highlights(text: &str) -> Vec<HighlightPair> {
    if !text.contains("highlight") {
        return Vec::new();
    }
    let tags = HighlightTags::read(text);
    if !tags.has_pairs() {
        return Vec::new();
    }
    let spans = super::parser_options::inline_code_span_ranges(text);
    let unclosed = unclosed_highlights(text, &tags, &[], &spans);
    tags.active(|at| unclosed.binary_search(&at).is_ok() || containing(&spans, at).is_some())
}

/// Add `bodies` to the sorted code ranges in `blocks`, giving each body
/// ownership of its lines. An indented body can start a block that runs on past
/// it; the rest of that block is kept.
pub(crate) fn own_code_ranges(blocks: &mut Vec<(usize, usize)>, bodies: &[(usize, usize)]) {
    if bodies.is_empty() {
        return;
    }
    let mut owned = Vec::with_capacity(blocks.len() + bodies.len());
    for &(start, end) in blocks.iter() {
        // The first body that ends after this block starts.
        let next = bodies.partition_point(|&(_, body_end)| body_end <= start);
        match bodies.get(next) {
            Some(&(body_start, body_end)) if body_start <= start => {
                if body_end < end {
                    owned.push((body_end, end));
                }
            }
            Some(&(body_start, _)) if body_start < end => owned.push((start, body_start)),
            _ => owned.push((start, end)),
        }
    }
    owned.extend_from_slice(bodies);
    owned.sort_unstable();
    *blocks = owned;
}

#[cfg(test)]
mod tests {
    use super::{
        active_highlights, highlight_body_lines, inline_template_ranges, last_inner_fence, mask_highlight_bodies,
        opened_fence, own_code_ranges, shortcode_ranges, split_highlight_bodies, template_ranges,
    };

    /// The line breaks are found once, however many bodies hold the same text.
    #[test]
    fn nested_highlights_on_one_line_linear_complexity() {
        let time = |count: usize| {
            let content = "{{< highlight c >}}".repeat(count) + &"{{< /highlight >}}".repeat(count);
            let pairs = active_highlights(&content, |_| false);
            assert_eq!(pairs.len(), count);
            let best = |read: &dyn Fn() -> usize| {
                (0..3)
                    .map(|_| {
                        let start = std::time::Instant::now();
                        assert_eq!(read(), 1);
                        start.elapsed().as_secs_f64()
                    })
                    .fold(f64::MAX, f64::min)
            };
            [
                best(&|| split_highlight_bodies(&content, &pairs).1.len()),
                best(&|| template_ranges(&content, &pairs).len()),
            ]
        };
        for (small, large) in time(8000).into_iter().zip(time(32000)) {
            // Four times the input takes about four times as long; a quadratic read
            // would take sixteen.
            assert!(large < small * 10.0 + 0.05, "8000: {small:.3}s, 32000: {large:.3}s");
        }
    }

    fn bodies(content: &str) -> Vec<&str> {
        highlight_body_lines(content, &active_highlights(content, |_| false))
            .into_iter()
            .map(|(start, end)| &content[start..end])
            .collect()
    }

    /// The lines are those of the block, whose container the first one may open.
    #[test]
    fn a_fence_in_a_code_block_is_one_its_container_could_hold() {
        for (lines, expected) in [
            (&["```", "x", "```c", "```"][..], true),
            (&["```", "x", "   ```c", "```"], true),
            (&["```", "x", "    ```c", "```"], false),
            (&["```", "x", "\t```c", "```"], false),
            // Only the opening fence, or only another line, is at the container's edge.
            (&["```", "  x", "    ```c", "  ```"], false),
            (&["  ```", "x", "    ```c", "  ```"], false),
            (&["  ```", "  x", "     ```c", "  ```"], true),
            // A blank line in a list item is not indented as its container is.
            (&["- ```", "  x", "", "     ```c", "  ```"], true),
            (&["- ```", "  x", "", "      ```c", "  ```"], false),
            // The space after a quote marker is not indentation, and can be left out.
            (&["> ```", ">x", ">    ```c", "> ```"], true),
            (&["> ```", "> x", ">     ```c", "> ```"], false),
            (&[">```", ">x", ">     ```c", ">```"], false),
            // Neither another marker nor a shorter run closes the block.
            (&["~~~", "x", "```c", "~~~"], false),
            (&["````", "x", "```c", "````"], false),
            (&["```", "x", "````c", "```"], true),
        ] {
            let content = format!("{}\n", lines.join("\n"));
            let start = content.find(['`', '~']).unwrap();
            let fence =
                opened_fence(&content[start..start + lines[0].trim_start_matches(['>', '-', ' ']).len()]).unwrap();
            assert_eq!(
                last_inner_fence(&content, (start, content.len()), fence).is_some(),
                expected,
                "{lines:?}"
            );
        }
    }

    #[test]
    fn a_one_line_highlight_is_one_template_range() {
        for (source, expected) in [
            (
                "a {{< highlight c >}}x  y{{< /highlight >}} b {{< ref >}}",
                vec!["{{< highlight c >}}x  y{{< /highlight >}}", "{{< ref >}}"],
            ),
            (
                "{{< highlight c >}}{{< ref >}}{{< /highlight >}}{{< b >}}",
                vec!["{{< highlight c >}}{{< ref >}}{{< /highlight >}}", "{{< b >}}"],
            ),
            (
                "{{< highlight c >}}\nx{{< /highlight >}}",
                vec!["{{< highlight c >}}", "{{< /highlight >}}"],
            ),
            ("{{< highlight c >}} x", vec!["{{< highlight c >}}"]),
        ] {
            let ranges = inline_template_ranges(source);
            let actual: Vec<_> = ranges.iter().map(|&(start, end)| &source[start..end]).collect();
            assert_eq!(actual, expected, "{source:?}");
        }
    }

    #[test]
    fn a_pair_opened_in_code_closes_no_shortcode_outside_it() {
        let source = "{{< highlight a >}} {{< highlight b >}}x{{< /highlight >}} y";
        let literal = source.find("{{< highlight b").unwrap();
        assert_eq!(active_highlights(source, |at| at == literal), []);
        assert_eq!(active_highlights(source, |_| false).len(), 1);
    }

    #[test]
    fn highlight_bodies_are_whole_lines_between_paired_tags() {
        for (source, expected) in [
            ("{{< highlight c >}}\na\nb\n{{< /highlight >}}\n", vec!["a\nb\n"]),
            ("{{% highlight c %}}\r\na\r\n{{% /highlight %}}", vec!["a\r\n"]),
            ("{{< highlight c >}}\na\n{{< / highlight >}}", vec!["a\n"]),
            (
                "x\n{{< highlight c >}}a\nb{{< /highlight >}} y\nz",
                vec!["{{< highlight c >}}a\nb{{< /highlight >}} y\n"],
            ),
            ("> {{< highlight c >}}\n> a\n> {{< /highlight >}}\n", vec!["> a\n"]),
            ("p {{< highlight c >}}a{{< /highlight >}} q\n", vec![]),
            ("{{< highlight c >}}\n{{< /highlight >}}\n", vec![]),
            ("{{< highlight c >}}\na\n", vec![]),
            ("{{< highlight c >}}\na\n{{% /highlight %}}\n", vec![]),
            ("{{< highlighter >}}\na\n{{< /highlighter >}}\n", vec![]),
            ("{{< highlight c />}}\na\n{{< /highlight >}}\n", vec![]),
            (
                "{{< highlight a >}}\n1\n{{< /highlight >}}\nt\n{{< highlight b >}}\n2\n{{< /highlight >}}\n",
                vec!["1\n", "2\n"],
            ),
        ] {
            assert_eq!(bodies(source), expected, "{source:?}");
        }
    }

    #[test]
    fn a_masked_body_keeps_its_offsets_and_its_container() {
        for (source, expected) in [
            (
                "a\n{{< highlight c >}}\n# é\r\n\n  * b\n> c\n{{< /highlight >}}\n# d\n",
                "a\n{{< highlight c >}}\nxxxx\r\n\n  xxx\nxxx\n{{< /highlight >}}\n# d\n",
            ),
            (
                "> {{< highlight c >}}\n> # a\n>\n> {{< /highlight >}}\n",
                "> {{< highlight c >}}\n> xxx\n>\n> {{< /highlight >}}\n",
            ),
            (
                "- {{< highlight c >}}*a*{{< /highlight >}} *b*\n",
                "- {{< highlight c >}}xxx{{< /highlight >}} *b*\n",
            ),
            (
                "- > 1. > {{< highlight c >}}a\rb\n  >> >c\n  > > {{< /highlight >}}\n",
                "- > 1. > {{< highlight c >}}x\rx\n  >> xx\n  > > {{< /highlight >}}\n",
            ),
        ] {
            let pairs = active_highlights(source, |_| false);
            assert_eq!(mask_highlight_bodies(source, &pairs), expected);
        }
    }

    #[test]
    fn a_body_takes_its_lines_from_the_parsed_code_ranges() {
        for (parsed, expected) in [
            (vec![], vec![(10, 20)]),
            (vec![(0, 5), (25, 30)], vec![(0, 5), (10, 20), (25, 30)]),
            (vec![(12, 15)], vec![(10, 20)]),
            (vec![(12, 40)], vec![(10, 20), (20, 40)]),
            (vec![(5, 15)], vec![(5, 10), (10, 20)]),
            (vec![(20, 30)], vec![(10, 20), (20, 30)]),
        ] {
            let mut blocks = parsed.clone();
            own_code_ranges(&mut blocks, &[(10, 20)]);
            assert_eq!(blocks, expected, "{parsed:?}");
        }
    }

    #[test]
    fn malformed_recovery_retains_utf8_boundaries() {
        for source in [
            "é🦀 {{< broken %}} 🐟 {{% kept %}}",
            "é🦀 {{% broken >}} 🐟 {{< kept >}}",
            "é🦀 {{< \"unterminated >}} 🐟 {{% kept %}}",
            "é🦀 {{% `unterminated %}} 🐟 {{< kept >}}",
        ] {
            let expected: Vec<_> = crate::utils::regex_cache::HUGO_SHORTCODE_REGEX
                .find_iter(source)
                .map(|found| (found.start(), found.end()))
                .collect();
            let actual: Vec<_> = shortcode_ranges(source).collect();
            assert_eq!(actual, expected, "{source:?}");
            assert_eq!(actual.len(), 2, "{source:?}");
            assert!(actual.iter().all(|&(start, end)| source.get(start..end).is_some()));
        }
    }

    #[test]
    fn overlapping_openers_and_quoted_closers_keep_byte_ranges() {
        for (source, expected) in [
            ("{{{<x>}}", vec![(1, 8)]),
            ("é🦀{{{{%x%}}", vec![(8, 15)]),
            ("{{< x \" >}} \" >}}", vec![(0, 17)]),
            ("{{% x ` %}} ` %}}", vec![(0, 17)]),
            ("{{< open", vec![]),
            ("ordinary prose {{ brace", vec![]),
        ] {
            assert_eq!(shortcode_ranges(source).collect::<Vec<_>>(), expected, "{source:?}");
        }
    }
}
