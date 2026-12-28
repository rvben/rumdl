//! Keeps sentence reflow away from attribute lists it cannot see.
//!
//! A sentence fix changes only the whitespace between words, but where a line
//! starts decides what an attribute list attaches to, and whether it is one
//! at all. The renderers disagree with each other and with rumdl's parse on
//! where a list ends: Python-Markdown's `attr_list` reads `{` in a paragraph,
//! kramdown's `{:` can run across lines and blocks to a closer far away. So a
//! block of lines that holds a candidate keeps every byte between its words.
//!
//! In kramdown, so does a block with a line break inside a complete list
//! without a colon, such as `{title="..."}`. That is no attribute list to
//! kramdown, but often code that rumdl reads as text.
//!
//! The one exception is the common idiom of a whole attribute line at the top
//! or bottom of a paragraph of plain prose. Its body may reflow, provided the
//! attribute line, the gap next to it and the gaps around the block stay as
//! written, and no new line starts with anything but prose.

use crate::config::MarkdownFlavor;
use crate::config::flavor::DollarMath;
use crate::lint_context::{LineInfo, LintContext};
use crate::rule::Fix;
use crate::utils::text_reflow::attr_list_spans_lines;
use std::cell::Cell;
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, HashSet};
use std::ops::{Range, RangeInclusive};

/// The renderer whose attribute syntax is guarded.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Dialect {
    /// Python-Markdown `attr_list`: any `{` may open one.
    MkDocs {
        /// `pymdownx.arithmatex` reads math before `attr_list` sees the
        /// text, so a brace closed inside a math span is not an attribute.
        arithmatex: bool,
    },
    /// kramdown: `{:` opens an IAL, an ALD or an extension.
    Kramdown,
}

impl Dialect {
    pub(super) fn of(flavor: MarkdownFlavor, dollar_math: DollarMath) -> Option<Self> {
        match flavor {
            MarkdownFlavor::MkDocs => Some(Self::MkDocs {
                arithmatex: dollar_math == DollarMath::Arithmatex,
            }),
            MarkdownFlavor::Kramdown => Some(Self::Kramdown),
            _ => None,
        }
    }
}

#[derive(Debug)]
enum Kind {
    /// Every gap in it and next to it stays byte for byte.
    Frozen,
    /// A body of prose lines with one attribute line at an edge.
    Governed {
        /// The attribute line, without its line ending.
        edge: Range<usize>,
        /// The container prefix every body line starts with.
        prefix: String,
        /// The line ending a new line in the body uses.
        newline: &'static str,
    },
}

#[derive(Debug)]
struct Region {
    span: Range<usize>,
    kind: Kind,
}

/// The guarded regions of one document, in source order and disjoint.
pub(super) struct AttrGuard {
    regions: Vec<Region>,
    /// Attribute lines a paragraph collector must not take into the body.
    edge_lines: HashSet<usize>,
    /// Edits arrive in source order, so lookups resume where the last ended.
    cursor: Cell<usize>,
}

struct Block {
    /// Line indexes, end exclusive.
    lines: Range<usize>,
    /// Bytes from the first line's start to the last line's content end.
    span: Range<usize>,
    /// Line indexes that hold at least one candidate.
    candidate_lines: Vec<usize>,
    /// A candidate's list reaches past its own line, or one from another block
    /// reaches into this one.
    extended: bool,
    /// Its paragraph in the renderer may run past it: a line the guard skips
    /// meets it without a blank line between, or a blank line that may be
    /// inside an element with a `markdown` attribute does.
    unsure_bounds: bool,
}

/// The container prefix of a line: indentation and blockquote markers.
fn prefix_len(line: &str) -> usize {
    let bytes = line.as_bytes();
    let mut i = 0;
    loop {
        while i < bytes.len() && matches!(bytes[i], b' ' | b'\t') {
            i += 1;
        }
        if i < bytes.len() && bytes[i] == b'>' {
            i += 1;
        } else {
            return i;
        }
    }
}

/// A blank line as the renderers read one: spaces and tabs only, so a line
/// holding a form feed is not blank to Python-Markdown.
fn is_blank(line: &str) -> bool {
    line.bytes().all(|b| matches!(b, b' ' | b'\t' | b'\r'))
}

/// Whether `info` is a front matter line the renderer removes: MkDocs and
/// Jekyll remove YAML front matter only, so TOML or JSON front matter is
/// text to them.
fn stripped_front_matter(content: &str, info: &LineInfo) -> bool {
    info.in_front_matter && content.starts_with("---")
}

/// Whether `content` holds a `\r` without a `\n` after it, which both
/// renderers read as a line end, so their lines are not rumdl's.
fn has_lone_cr(content: &str) -> bool {
    let bytes = content.as_bytes();
    bytes
        .iter()
        .enumerate()
        .any(|(i, &b)| b == b'\r' && bytes.get(i + 1) != Some(&b'\n'))
}

/// Whether kramdown may start a block on `line` that runs on across blank
/// lines and holds any fence in between: raw HTML or math after up to three
/// spaces, running to its end tag or closing `$$`, or a fence at the margin,
/// running to its closing fence. It is asked of lines outside rumdl's fences,
/// where rumdl reads no fence: in front matter kramdown does not remove, say.
fn opens_kramdown_block(line: &str) -> bool {
    let text = &line[line.bytes().take(3).take_while(|&b| b == b' ').count()..];
    line.starts_with("~~~") || text.starts_with('<') || text.strip_prefix('\\').unwrap_or(text).starts_with("$$")
}

/// Python-Markdown's tab width, which its whitespace normalization and
/// SuperFences use.
const TAB_LENGTH: usize = 4;

/// The most fence readings followed at once before every later line counts
/// as possibly fenced.
const MAX_READINGS: usize = 32;

/// `text` with its tabs expanded the way Python's `str.expandtabs` does.
fn expand_tabs(text: &str) -> std::borrow::Cow<'_, str> {
    if !text.contains('\t') {
        return text.into();
    }
    let mut out = String::with_capacity(text.len() + 8);
    let mut column = 0;
    for c in text.chars() {
        if c == '\t' {
            let width = TAB_LENGTH - column % TAB_LENGTH;
            out.extend(std::iter::repeat_n(' ', width));
            column += width;
        } else {
            out.push(c);
            column += 1;
        }
    }
    out.into()
}

/// The fence at the start of `text`: its character and length, three or
/// more backticks or tildes, all of the run.
fn fence_run(text: &str) -> Option<(u8, usize)> {
    let first = *text.as_bytes().first()?;
    if !matches!(first, b'`' | b'~') {
        return None;
    }
    let len = text.bytes().take_while(|&b| b == first).count();
    (len >= 3).then_some((first, len))
}

fn is_lang_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'#' | b'.' | b'+' | b'-')
}

/// How `fenced_code` reads the rest of a line that starts with a fence.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum FcInfo {
    /// It opens a block if a closing fence follows.
    Opens,
    /// It may open a block or not: an attribute list with a `}` in it, which
    /// opens one only if its braces balance, or a language with letters this
    /// reading does not decide.
    MayOpen,
    /// An `hl_lines` value that may run on to a later line, so the block
    /// may start its code on any later line.
    Unbounded,
    NotAFence,
}

/// The rest of a fence line, read as `fenced_code`'s pattern reads it:
/// `[ ]*`, then `{attrs}` up to the line end, or an optional `.lang` and
/// spaces, then an optional `hl_lines="..."` and spaces.
fn fc_info(info: &str) -> FcInfo {
    let rest = info.trim_start_matches(' ');
    if let Some(list) = rest.strip_prefix('{').and_then(|rest| rest.strip_suffix('}')) {
        return if list.contains('}') {
            FcInfo::MayOpen
        } else {
            FcInfo::Opens
        };
    }
    let b = rest.as_bytes();
    // Python's `\w` holds the letters and digits of every script. Which
    // characters those are is left open.
    let lang_end = b
        .iter()
        .position(|&b| !is_lang_byte(b) && b.is_ascii())
        .unwrap_or(b.len());
    let opens = if rest[..lang_end].is_ascii() {
        FcInfo::Opens
    } else {
        FcInfo::MayOpen
    };
    let i = lang_end + b[lang_end..].iter().take_while(|&&b| b == b' ').count();
    if i == b.len() {
        return opens;
    }
    // The language may give back an `hl_lines` it took.
    const HL: &[u8] = b"hl_lines=";
    let at = if b[i..].starts_with(HL) {
        Some(i)
    } else {
        lang_end.checked_sub(HL.len() - 1).filter(|&at| b[at..].starts_with(HL))
    };
    if let Some(at) = at {
        let value = at + HL.len();
        if let Some(&quote) = b.get(value).filter(|&&q| matches!(q, b'"' | b'\'')) {
            // The value ends at a quote on this line only if spaces alone
            // follow that quote, so only the line's last quote can end it.
            return match rest[value + 1..].rfind(char::from(quote)) {
                Some(close) if rest[value + 1 + close + 1..].bytes().all(|b| b == b' ') => opens,
                _ => FcInfo::Unbounded,
            };
        }
    }
    FcInfo::NotAFence
}

/// The header of a SuperFences opener.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum SfInfo {
    /// A language, an attribute list, or both: it opens a block, which is
    /// stashed if it is closed.
    Opens,
    /// Options SuperFences knows, with values it takes: it opens a block
    /// unless highlighting without Pygments, where no option is known.
    Options,
    /// Anything else: whether it opens a block, and whether that is stashed,
    /// depends on the configuration.
    MayOpen,
}

fn sf_info(info: &str) -> SfInfo {
    /// Python reads a number of this many digits under any setting. One it
    /// does not read makes the block fail when it is closed.
    const MAX_DIGITS: usize = 640;
    let gap = [' ', '\t'];
    let info = info.trim_matches(gap);
    if info
        .split(|c: char| !c.is_numeric())
        .any(|number| number.chars().count() > MAX_DIGITS)
    {
        return SfInfo::MayOpen;
    }
    let lang_end = info.bytes().take_while(|&b| is_lang_byte(b)).count();
    let mut rest = match &info[lang_end..] {
        "" => return SfInfo::Opens,
        rest if rest.starts_with(gap) => rest.trim_start_matches(gap),
        _ => info,
    };
    if rest.starts_with('{') && rest.ends_with('}') {
        // One of these without a value opens a block that fails when it is
        // closed, so nothing is stashed.
        let lacks_value = ["hl_lines", "linenums"].iter().any(|key| {
            rest.match_indices(key).any(|(at, _)| {
                let after = &rest[at + key.len()..];
                after
                    .strip_prefix('=')
                    .is_none_or(|value| value.starts_with([' ', '\t', '=', '}']))
            })
        });
        return if lacks_value { SfInfo::MayOpen } else { SfInfo::Opens };
    }
    let is_number = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    while !rest.is_empty() {
        let Some((key, quoted)) = rest.split_once('=') else {
            return SfInfo::MayOpen;
        };
        let Some((value, after)) = quoted
            .chars()
            .next()
            .filter(|quote| matches!(quote, '"' | '\''))
            .and_then(|quote| quoted[1..].split_once(quote))
        else {
            return SfInfo::MayOpen;
        };
        let known = match key {
            "title" | "title_mode" => true,
            "linenums" => value.starts_with(|c: char| c.is_ascii_digit()),
            "hl_lines" => {
                value.split(gap).filter(|lines| !lines.is_empty()).all(|lines| {
                    lines
                        .split_once('-')
                        .map_or(is_number(lines), |(a, b)| is_number(a) && is_number(b))
                }) && value.starts_with(|c: char| c.is_ascii_digit())
                    && !value.ends_with(gap)
            }
            _ => false,
        };
        if !known || !(after.is_empty() || after.starts_with(gap)) {
            return SfInfo::MayOpen;
        }
        rest = after.trim_start_matches(gap);
    }
    SfInfo::Options
}

/// Where the text starts below MultiMarkdown metadata, which MkDocs removes
/// from a document without YAML front matter: `key: value` lines and their
/// indented continuations, up to a blank line or any other line.
fn multimarkdown_metadata_end(lines: &[&str]) -> usize {
    let is_key = |line: &str| {
        let line = line.as_bytes();
        let start = line.iter().take_while(|&&b| b == b' ').count();
        let len = line[start..]
            .iter()
            .take_while(|&&b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
            .count();
        start <= 3 && len > 0 && line.get(start + len) == Some(&b':')
    };
    lines
        .iter()
        .enumerate()
        .position(|(i, line)| {
            line.chars().all(is_python_space)
                || !(is_key(line) || (i > 0 && (line.starts_with("    ") || line.starts_with('\t'))))
        })
        .unwrap_or(lines.len())
}

/// Lines covered by any of the ranges added, however much those overlap.
struct LineMarks(Vec<i32>);

impl LineMarks {
    fn new(lines: usize) -> Self {
        Self(vec![0; lines + 1])
    }

    fn add(&mut self, lines: RangeInclusive<usize>) {
        self.0[*lines.start()] += 1;
        self.0[*lines.end() + 1] -= 1;
    }

    /// Whether each line is covered.
    fn covered(&self) -> impl Iterator<Item = bool> + '_ {
        self.0[..self.0.len() - 1].iter().scan(0, |depth, change| {
            *depth += change;
            Some(*depth > 0)
        })
    }
}

/// An open SuperFences block, as `search_nested` keeps it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct SfOpen {
    fence: (u8, usize),
    /// The opener's prefix width with tabs expanded, and its length in
    /// characters.
    width: usize,
    prefix_chars: usize,
    quote_level: usize,
    /// The last line was empty.
    empty: bool,
    start: usize,
    /// Every reading of the lines so far has this block open.
    certain: bool,
}

impl SfOpen {
    fn key(&self) -> ((u8, usize), usize, usize, usize, bool) {
        (self.fence, self.width, self.prefix_chars, self.quote_level, self.empty)
    }

    /// Whether `content` closes the block: the fence, then spaces or tabs.
    fn closes(&self, content: &str) -> bool {
        let (c, len) = self.fence;
        let b = content.as_bytes();
        b.len() >= len && b[..len].iter().all(|&x| x == c) && b[len..].iter().all(|&x| matches!(x, b' ' | b'\t'))
    }
}

/// The line after YAML front matter as MkDocs delimits it.
fn yaml_front_matter_end(lines: &[&str]) -> Option<usize> {
    let is_marker = |line: &str, marker: &str| {
        line.strip_prefix(marker)
            .is_some_and(|rest| rest.bytes().all(|b| matches!(b, b' ' | b'\t')))
    };
    let first = lines.first()?;
    if !is_marker(first.strip_prefix('\u{feff}').unwrap_or(first), "---") {
        return None;
    }
    (2..lines.len().saturating_sub(1))
        .find(|&k| is_marker(lines[k], "---") || is_marker(lines[k], "..."))
        .map(|k| k + 1)
}

fn has_fence_marks(text: &str) -> bool {
    text.contains("```") || text.contains("~~~")
}

/// The extension that reads a site's fences.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum FenceReader {
    /// SuperFences. `options` is whether it takes the options it knows.
    SuperFences { options: bool },
    /// `fenced_code`, which MkDocs uses when SuperFences is not configured.
    FencedCode,
}

impl FenceReader {
    const ALL: [Self; 3] = [
        Self::SuperFences { options: true },
        Self::SuperFences { options: false },
        Self::FencedCode,
    ];
}

/// The lines Python-Markdown may stash as fenced code before its HTML
/// parser reads the text: what it stashes is gone from that text.
///
/// One extension is followed, with every way it could read a header or a
/// line at once: before or after tabs are expanded, and with front matter
/// and metadata both stripped and kept.
#[derive(PartialEq)]
struct Fences {
    /// Lines before each line that any reading stashes.
    possible_before: Vec<u32>,
    /// Lines every reading stashes.
    certain: Vec<bool>,
    /// Lines on which some reading opens a fence, ascending.
    openers: Vec<usize>,
}

impl Fences {
    /// The fences as each extension reads them, without repeats. The first is
    /// that of SuperFences with its options.
    fn readings(lines: &[&str]) -> Vec<Self> {
        let mut readings = Vec::new();
        if lines.iter().any(|line| has_fence_marks(line)) {
            for reader in FenceReader::ALL {
                let fences = Self::new(lines, reader);
                if !readings.contains(&fences) {
                    readings.push(fences);
                }
            }
        } else {
            readings.push(Self {
                possible_before: Vec::new(),
                certain: Vec::new(),
                openers: Vec::new(),
            });
        }
        readings
    }

    /// `lines` are the document's lines without line endings.
    fn new(lines: &[&str], reader: FenceReader) -> Self {
        let lines: Vec<&str> = lines
            .iter()
            .enumerate()
            .map(|(i, line)| {
                if i == 0 {
                    line.strip_prefix('\u{feff}').unwrap_or(line)
                } else {
                    line
                }
            })
            .collect();
        // MkDocs strips YAML front matter only when it parses, and other
        // users of Python-Markdown may strip none, so the lines after front
        // matter or metadata are read both as the start of the text and as
        // more of it.
        let front_matter_end =
            yaml_front_matter_end(&lines).or_else(|| Some(multimarkdown_metadata_end(&lines)).filter(|&end| end > 0));
        let normalized: Vec<std::borrow::Cow<'_, str>> = lines.iter().map(|line| expand_tabs(line)).collect();
        let mut marks = FenceMarks {
            possible: LineMarks::new(lines.len()),
            certain: LineMarks::new(lines.len()),
            openers: Vec::new(),
        };
        match reader {
            FenceReader::SuperFences { options } => {
                marks.read_super_fences(&lines, &normalized, front_matter_end, options);
            }
            FenceReader::FencedCode => marks.read_fenced_code(&normalized, front_matter_end),
        }
        let mut possible_before = Vec::with_capacity(lines.len() + 1);
        let mut count = 0;
        possible_before.push(0);
        for flag in marks.possible.covered() {
            count += u32::from(flag);
            possible_before.push(count);
        }
        let mut openers = marks.openers;
        openers.sort_unstable();
        openers.dedup();
        Self {
            possible_before,
            certain: marks.certain.covered().collect(),
            openers,
        }
    }

    fn certain(&self, line: usize) -> bool {
        self.certain.get(line).copied().unwrap_or(false)
    }

    /// Whether any line from `first` to `last` may be stashed.
    fn any_possible(&self, first: usize, last: usize) -> bool {
        self.possible_before
            .get(last + 1)
            .is_some_and(|&end| end > self.possible_before[first])
    }

    /// The runs of lines that may be stashed.
    fn stretches(&self) -> impl Iterator<Item = Range<usize>> + '_ {
        let mut line = 0;
        std::iter::from_fn(move || {
            let lines = self.possible_before.len().saturating_sub(1);
            let start = (line..lines).find(|&l| self.any_possible(l, l))?;
            line = (start..lines).find(|&l| !self.any_possible(l, l)).unwrap_or(lines);
            Some(start..line)
        })
    }

    /// Whether a reading opens a fence on a line after `first`, up to
    /// `last`: text read from line `first` into it is not the text the HTML
    /// parser reads.
    fn touches(&self, first: usize, last: usize) -> bool {
        let next = self.openers.partition_point(|&l| l <= first);
        self.openers.get(next).is_some_and(|&l| l <= last)
    }
}

/// What one extension stashes, as `Fences` gathers it.
struct FenceMarks {
    possible: LineMarks,
    certain: LineMarks,
    openers: Vec<usize>,
}

impl FenceMarks {
    /// `lines` are the document's lines, and `normalized` those with their
    /// tabs expanded.
    fn read_super_fences(
        &mut self,
        lines: &[&str],
        normalized: &[std::borrow::Cow<'_, str>],
        front_matter_end: Option<usize>,
        options: bool,
    ) {
        let mut states: Vec<Option<SfOpen>> = vec![None];
        for (l, &raw) in lines.iter().enumerate() {
            if Some(l) == front_matter_end && !states.contains(&None) {
                states.push(None);
            }
            let both: [&str; 2] = [&normalized[l], raw];
            let variants = if both[0] == raw { &both[1..] } else { &both[..] };
            let mut next: Vec<Option<SfOpen>> = Vec::new();
            let mut closed: Vec<(usize, bool)> = Vec::new();
            for state in &states {
                for &line in variants {
                    sf_step(*state, line, l, options, &mut next, &mut closed, &mut self.openers);
                }
            }
            // The block is stashed for sure only if every reading of the line
            // closes it: one that clears it goes on in the same state.
            let all_close = closed.len() == next.len();
            // Merge readings in the same state, keeping the earliest start.
            // A line with a tab is read twice, and a block both readings
            // surely have open stays sure.
            let mut merged: Vec<Option<SfOpen>> = Vec::new();
            for state in next {
                match state {
                    None if merged.contains(&None) => {}
                    None => merged.push(None),
                    Some(open) => match merged.iter_mut().find(|m| m.is_some_and(|m| m.key() == open.key())) {
                        Some(Some(m)) => {
                            m.certain &= open.certain;
                            m.start = m.start.min(open.start);
                        }
                        _ => merged.push(Some(open)),
                    },
                }
            }
            let sure = merged.len() == 1 && front_matter_end.is_none_or(|end| l >= end);
            for (start, was_certain) in closed {
                self.possible.add(start..=l);
                if was_certain && sure && all_close {
                    self.certain.add(start..=l);
                }
            }
            if !sure {
                for open in merged.iter_mut().flatten() {
                    open.certain = false;
                }
            }
            if merged.len() > MAX_READINGS {
                let from = merged.iter().flatten().map(|open| open.start).min().unwrap_or(l);
                self.possible.add(from..=lines.len() - 1);
                self.openers.extend(l + 1..lines.len());
                break;
            }
            states = merged;
        }
    }

    fn read_fenced_code(&mut self, lines: &[std::borrow::Cow<'_, str>], front_matter_end: Option<usize>) {
        // `fenced_code`: a closing fence is the opening one exactly, at the
        // margin, with spaces after it.
        let mut closers: HashMap<(u8, usize), Vec<usize>> = HashMap::new();
        for (l, line) in lines.iter().enumerate() {
            if let Some((c, len)) = fence_run(line)
                && line[len..].bytes().all(|b| b == b' ')
            {
                closers.entry((c, len)).or_default().push(l);
            }
        }
        let first_closer = |fence: (u8, usize), after: usize| {
            let at = closers.get(&fence)?;
            at.get(at.partition_point(|&c| c <= after)).copied()
        };
        // `None` is searching, `Some(c)` is in a block that ends on line c.
        let mut states: Vec<Option<usize>> = vec![None];
        for (l, line) in lines.iter().enumerate() {
            if Some(l) == front_matter_end && !states.contains(&None) {
                states.push(None);
            }
            let sure = states.len() == 1 && front_matter_end.is_none_or(|end| l >= end);
            let mut next: Vec<Option<usize>> = Vec::new();
            let mut unbounded = false;
            for &state in &states {
                match state {
                    Some(close) => next.push((close > l).then_some(close)),
                    None => {
                        let fence = fence_run(line);
                        let info = fence.map_or(FcInfo::NotAFence, |(_, len)| fc_info(&line[len..]));
                        let close = fence.and_then(|fence| first_closer(fence, l));
                        match (info, close) {
                            (FcInfo::Unbounded, Some(_)) => unbounded = true,
                            (FcInfo::Opens, Some(close)) => {
                                self.openers.push(l);
                                self.possible.add(l..=close);
                                if sure {
                                    self.certain.add(l..=close);
                                }
                                next.push(Some(close));
                            }
                            (FcInfo::MayOpen, Some(close)) => {
                                self.openers.push(l);
                                self.possible.add(l..=close);
                                next.push(Some(close));
                                next.push(None);
                            }
                            _ => next.push(None),
                        }
                    }
                }
            }
            next.sort_unstable();
            next.dedup();
            if unbounded || next.len() > MAX_READINGS {
                self.possible.add(l..=lines.len() - 1);
                self.openers.extend(l..lines.len());
                break;
            }
            states = next;
        }
    }
}

/// One line of SuperFences' `search_nested` for one reading.
fn sf_step(
    state: Option<SfOpen>,
    line: &str,
    l: usize,
    options: bool,
    next: &mut Vec<Option<SfOpen>>,
    closed: &mut Vec<(usize, bool)>,
    openers: &mut Vec<usize>,
) {
    let prefix = |c: char| matches!(c, ' ' | '\t' | '>');
    let Some(open) = state else {
        let chars = line.chars().take_while(|&c| prefix(c)).count();
        let ws = expand_tabs(&line[..chars]);
        let rest = &line[chars..];
        let Some(fence) = fence_run(rest) else {
            next.push(None);
            return;
        };
        let certain = match sf_info(&rest[fence.1..]) {
            SfInfo::Options if !options => {
                next.push(None);
                return;
            }
            SfInfo::Opens | SfInfo::Options => true,
            SfInfo::MayOpen => {
                next.push(None);
                false
            }
        };
        openers.push(l);
        next.push(Some(SfOpen {
            fence,
            width: ws.len(),
            prefix_chars: chars,
            quote_level: ws.bytes().filter(|&b| b == b'>').count(),
            empty: false,
            start: l,
            certain,
        }));
        return;
    };
    // `parse_fence_line`: prefix characters up to the opener's width.
    let mut width = 0;
    let mut chars = 0;
    let mut quote_level = 0;
    for c in line.chars() {
        if width >= open.width || !prefix(c) {
            break;
        }
        chars += 1;
        width += if c == '\t' { TAB_LENGTH - width % TAB_LENGTH } else { 1 };
        quote_level += usize::from(c == '>');
    }
    let content = &line[chars..];
    // `None` clears the block, `Some(empty)` keeps it open.
    let kept = if open.quote_level > 0 {
        if quote_level > open.quote_level {
            None
        } else {
            // With `pymdownx.quotes` every line keeps the opener's level.
            if quote_level != open.quote_level {
                next.push(None);
            }
            if content.is_empty() {
                Some(true)
            } else if width < open.prefix_chars || (open.empty && quote_level < open.quote_level) {
                None
            } else if open.closes(content) {
                closed.push((open.start, open.certain));
                None
            } else {
                Some(false)
            }
        }
    } else if quote_level > 0 {
        None
    } else if content.chars().all(is_python_space) {
        Some(true)
    } else if width != open.width {
        None
    } else if open.closes(content) {
        closed.push((open.start, open.certain));
        None
    } else {
        Some(false)
    };
    next.push(kept.map(|empty| SfOpen { empty, ..open }));
}

/// Character classes of Python's `html.parser` patterns.
fn is_tag_space(b: u8) -> bool {
    matches!(b, b'\t' | b'\n' | b'\r' | b'\x0c' | b' ')
}

/// Whether `b` may continue a tag name in `locatetagend`, which
/// Python-Markdown patches to stop at a backtick.
fn continues_tag_end_name(b: u8) -> bool {
    !is_tag_space(b) && !matches!(b, b'`' | b'/' | b'>')
}

/// Scans the source for tags with memos that keep it linear.
struct TagScan<'a> {
    content: &'a str,
    bytes: &'a [u8],
    quotes: [Vec<usize>; 2],
    /// Runs of a byte class end at the same byte from every byte in them,
    /// so each run read is kept for the next read that starts inside it.
    runs: [Range<usize>; 4],
    /// From a position where `locatetagend` starts another attribute: where
    /// its match ends (after `>`, or `None` without one) and the last byte
    /// it looked at. Different tags reach the same positions.
    tag_ends: HashMap<usize, (Option<usize>, usize)>,
    /// From a position where the attribute reader starts another
    /// attribute: whether a `markdown` attribute starts there or later.
    holds: Vec<Option<bool>>,
}

#[derive(Clone, Copy)]
enum Run {
    /// `locatetagend`'s tag name.
    EndName,
    /// `locatetagend`'s attribute name after its first byte.
    EndAttribute,
    /// An unquoted value, in both patterns.
    Value,
    /// A tag name as `tagfind_tolerant` reads it.
    Name,
}

impl<'a> TagScan<'a> {
    fn new(content: &'a str) -> Self {
        let bytes = content.as_bytes();
        let quotes = (*b"\"'").map(|quote| {
            bytes
                .iter()
                .enumerate()
                .filter_map(|(i, &b)| (b == quote).then_some(i))
                .collect::<Vec<_>>()
        });
        Self {
            content,
            bytes,
            quotes,
            runs: [0..0, 0..0, 0..0, 0..0],
            tag_ends: HashMap::new(),
            holds: vec![None; bytes.len() + 1],
        }
    }

    fn next_quote(&self, quote: u8, from: usize) -> Option<usize> {
        let at = &self.quotes[usize::from(quote == b'\'')];
        at.get(at.partition_point(|&i| i < from)).copied()
    }

    /// The end of the run of `class` that starts at `from`.
    fn run(&mut self, class: Run, from: usize) -> usize {
        let member = |b: u8| match class {
            Run::EndName => continues_tag_end_name(b),
            Run::EndAttribute => !is_tag_space(b) && !matches!(b, b'/' | b'=' | b'>'),
            Run::Value => !is_tag_space(b) && b != b'>',
            Run::Name => !is_tag_space(b) && !matches!(b, b'/' | b'>'),
        };
        let cached = &mut self.runs[class as usize];
        if cached.contains(&from) {
            return cached.end;
        }
        let mut i = from;
        while i < self.bytes.len() && member(self.bytes[i]) {
            i += 1;
        }
        *cached = from..i;
        i
    }

    /// Where Python-Markdown's `locatetagend` match from the tag name at
    /// `name` ends, if it ends with `>` (the tag is complete), and the last
    /// byte the match looked at.
    fn tag_end(&mut self, name: usize) -> (Option<usize>, usize) {
        let b = self.bytes;
        let n = b.len();
        let mut i = self.run(Run::EndName, name + 1);
        let mut tops = Vec::new();
        let found = loop {
            if let Some(&known) = self.tag_ends.get(&i) {
                break known;
            }
            tops.push(i);
            while i < n && (is_tag_space(b[i]) || b[i] == b'/') {
                i += 1;
            }
            if i >= n {
                break (None, n - 1);
            }
            let after_gap = is_tag_space(b[i - 1]) || matches!(b[i - 1], b'/' | b'"' | b'\'');
            if !after_gap || !continues_tag_end_name(b[i]) {
                break ((b[i] == b'>').then_some(i + 1), i);
            }
            i = self.run(Run::EndAttribute, i + 1);
            if b.get(i) == Some(&b'=') {
                match b.get(i + 1) {
                    // A value without its closing quote is no value, and the
                    // match goes on from the `=`.
                    Some(&quote @ (b'"' | b'\'')) => {
                        if let Some(close) = self.next_quote(quote, i + 2) {
                            i = close + 1;
                        }
                    }
                    _ => i = self.run(Run::Value, i + 1),
                }
            }
        };
        for top in tops {
            self.tag_ends.insert(top, found);
        }
        found
    }

    /// Where `tagfind_tolerant`'s tag name from `name` ends.
    fn name_end(&mut self, name: usize) -> usize {
        self.run(Run::Name, name)
    }

    /// The attribute read from `from`: its name, and where the next one is
    /// read from. `None` at the end of the tag.
    ///
    /// Attributes are read leniently, with a value or bare, separated by
    /// whitespace or `/`, with whitespace allowed around `=`, so any
    /// attribute `html.parser` reads is read here too.
    fn attribute(&mut self, from: usize) -> Option<(Range<usize>, usize)> {
        let b = self.bytes;
        let n = b.len();
        let ends_name = |b: u8| is_tag_space(b) || matches!(b, b'/' | b'>' | b'=');
        let mut i = from;
        while i < n && (is_tag_space(b[i]) || b[i] == b'/') {
            i += 1;
        }
        if i >= n || b[i] == b'>' {
            return None;
        }
        // An attribute name's first byte may be `=`.
        let start = i;
        i += 1;
        while i < n && !ends_name(b[i]) {
            i += 1;
        }
        let name = start..i;
        let skip_space = |mut j: usize| {
            while j < n && is_tag_space(b[j]) {
                j += 1;
            }
            j
        };
        let equals = skip_space(i);
        if b.get(equals) != Some(&b'=') {
            return Some((name, i));
        }
        let value = skip_space(equals + 1);
        let next = match b.get(value) {
            // Without a closing quote the rest is read as attributes, which
            // may find an attribute where the renderer would not.
            Some(&quote @ (b'"' | b'\'')) => self.next_quote(quote, value + 1).map_or(value + 1, |close| close + 1),
            _ => self.run(Run::Value, value),
        };
        Some((name, next))
    }

    /// Whether the attributes read from `from` hold `markdown`, in lower
    /// case as Python writes it.
    fn holds_markdown(&mut self, from: usize) -> bool {
        let mut i = from;
        let mut read = Vec::new();
        let later = loop {
            if let Some(known) = self.holds[i] {
                break known;
            }
            let Some((name, next)) = self.attribute(i) else {
                read.push((i, false));
                break false;
            };
            read.push((i, name.len() <= 10 && self.content[name].to_lowercase() == "markdown"));
            i = next;
        };
        read.iter().rev().fold(later, |later, &(top, markdown)| {
            let holds = later || markdown;
            self.holds[top] = Some(holds);
            holds
        })
    }

    /// How the parser takes the start tag whose name ends at `from`, and
    /// which ends at `end`. A long tag is not read, which keeps the scan
    /// linear.
    fn form(&mut self, from: usize, end: usize) -> Form {
        const MAX_TAG: usize = 1024;
        if end - from > MAX_TAG {
            return Form::Unsure;
        }
        if self.bytes[from..end].ends_with(b"/>") {
            let mut i = from;
            while i < end
                && let Some((_, next)) = self.attribute(i)
            {
                i = next;
            }
            // The `/` is not part of a value.
            return if i <= end - 2 { Form::ClosesItself } else { Form::Unsure };
        }
        match self.plain_attributes(from, end - 1) {
            Some(markdown) => Form::Opens { markdown },
            None => Form::Unsure,
        }
    }

    /// Reads the attributes between `from` and `end` if they are written so
    /// that every pattern of the parser reads them alike: names of common
    /// characters after whitespace, with a quoted or simple value, or none,
    /// and any whitespace around the `=`.
    /// Returns whether they surely turn Markdown on.
    fn plain_attributes(&self, from: usize, end: usize) -> Option<bool> {
        let b = &self.bytes[..end];
        let run = |mut i: usize, member: fn(u8) -> bool| {
            while b.get(i).is_some_and(|&b| member(b)) {
                i += 1;
            }
            i
        };
        let mut markdown = false;
        let mut i = from;
        loop {
            let start = run(i, is_tag_space);
            if start == end {
                return Some(markdown);
            }
            let name_end = run(start, |b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b':'));
            if start == i || name_end == start {
                return None;
            }
            let mut value = None;
            i = name_end;
            let equals = run(i, is_tag_space);
            if b.get(equals) == Some(&b'=') {
                let from = run(equals + 1, is_tag_space);
                let quoted = from + 1;
                (value, i) = match b.get(from) {
                    Some(&quote @ (b'"' | b'\'')) => {
                        let close = self.next_quote(quote, quoted).filter(|&close| close < end)?;
                        (Some(quoted..close), close + 1)
                    }
                    _ => {
                        let value_end = run(from, |b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'));
                        if value_end == from {
                            return None;
                        }
                        (Some(from..value_end), value_end)
                    }
                };
            }
            if self.bytes[start..name_end].eq_ignore_ascii_case(b"markdown") {
                // The last of several counts. A value may hold references,
                // which are not resolved here.
                markdown = match value.map(|value| &self.content[value]) {
                    None | Some("1" | "block" | "span" | "markdown") => true,
                    Some(value) if value.contains('&') => return None,
                    Some(_) => false,
                };
            }
        }
    }
}

/// How the parser takes a complete start tag.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Form {
    /// As a start tag. `markdown` is whether its attributes turn Markdown
    /// on for an element that may hold it.
    Opens { markdown: bool },
    /// As a tag that closes itself: its `/>` is not part of a value.
    ClosesItself,
    /// Any of these, or as text.
    Unsure,
}

/// The names Python-Markdown reads as blocks.
#[rustfmt::skip]
const BLOCK_LEVEL: [&str; 59] = [
    "address", "article", "aside", "blockquote", "body", "canvas", "center", "colgroup", "dd", "details", "div", "dl",
    "dt", "fieldset", "figcaption", "figure", "footer", "form", "group", "h1", "h2", "h3", "h4", "h5", "h6", "header",
    "hgroup", "hr", "html", "iframe", "legend", "li", "main", "map", "math", "menu", "nav", "noscript", "object", "ol",
    "option", "output", "p", "pre", "progress", "script", "section", "style", "summary", "table", "tbody", "td",
    "textarea", "tfoot", "th", "thead", "tr", "ul", "video",
];

/// Block names that never hold Markdown.
const NO_MARKDOWN: [&str; 8] = ["canvas", "hr", "math", "option", "pre", "script", "style", "textarea"];

/// Elements whose content the parser may read as text, up to their own end
/// tag.
const RAW_TEXT: [&str; 6] = ["script", "style", "xmp", "iframe", "noembed", "noframes"];

/// A complete tag the parser surely comes to outside other constructs.
struct Tag<'a> {
    start: usize,
    end: usize,
    /// Its name in lower case, or `None` for one too long to read.
    name: Option<&'a str>,
    closing: bool,
    void: bool,
    /// Whether it starts its line, if that is sure.
    begins: Option<bool>,
    form: Form,
}

/// A block the parser is surely in, read exactly from its start tag for as
/// long as nothing in it is in doubt.
///
/// `md_in_html` reads a block in one of two ways. In raw HTML every start
/// tag counts. In an element with `markdown` only a start tag of a block
/// name does, at the start of its line or right after another such start
/// tag; the others are text, as in a code span. The content of a
/// `<script>` and the like is text only where its start tag counts.
struct ExactBlock {
    /// Where its start tag starts.
    start: usize,
    /// Whether it is raw HTML.
    raw: bool,
    /// The start tags that count and are not closed, and whether nothing
    /// has been read in each yet.
    open: Vec<(String, bool)>,
    /// Where the last tag that counts ends.
    last: usize,
    /// Whether the innermost start tag's content is text.
    text: bool,
    /// Where a tail starts, if this is in one: text up to a line end in
    /// which every start tag of a block name counts.
    tail: Option<usize>,
}

/// What a tag is to the `ExactBlock` it is read in.
enum Reading {
    /// The block goes on after it.
    Inside,
    /// It is the end tag that closes the block.
    Closes,
    /// Unknown.
    Doubt,
}

impl ExactBlock {
    /// More open tags than this are not followed, which keeps the scan
    /// linear.
    const MAX_OPEN: usize = 64;

    fn new(raw: bool, name: &str, tag: Range<usize>, tail: Option<usize>) -> Self {
        Self {
            start: tag.start,
            raw,
            open: vec![(name.to_owned(), true)],
            last: tag.end,
            text: RAW_TEXT.contains(&name),
            tail,
        }
    }

    /// Whether a tag is in text that only another tag ends.
    fn hides(&self, name: Option<&str>, closing: bool) -> bool {
        self.text && !(closing && self.open.last().map(|(open, _)| open.as_str()) == name)
    }

    /// Reads a tag. `outside` is whether an element around the block may be
    /// open that an end tag of this name closes.
    fn read(&mut self, tag: &Tag, outside: bool) -> Reading {
        if tag.closing {
            // It may close a start tag that is not followed below, and what
            // is open in it.
            if self.raw && (tag.void || tag.name.is_none()) {
                return Reading::Doubt;
            }
            let Some(at) = self.open.iter().rposition(|(open, _)| Some(open.as_str()) == tag.name) else {
                return if outside { Reading::Doubt } else { Reading::Inside };
            };
            self.open.truncate(at);
            self.last = tag.end;
            self.text = false;
            return if at == 0 { Reading::Closes } else { Reading::Inside };
        }
        let Some(name) = tag.name else {
            return Reading::Inside;
        };
        if !self.raw {
            if !BLOCK_LEVEL.contains(&name) {
                return Reading::Inside;
            }
            let Some(begins) = tag.begins else {
                return Reading::Doubt;
            };
            let first = tag.start == self.last && self.open.last().is_some_and(|&(_, empty)| empty);
            if !begins && !first && self.tail.is_none() {
                return Reading::Inside;
            }
            // Complete at the start of a line or in a tail, and an element
            // right after a start tag.
            if name == "hr" && (begins || self.tail.is_some()) {
                return Reading::Inside;
            }
        } else if tag.void {
            return Reading::Inside;
        }
        match tag.form {
            Form::ClosesItself => return Reading::Inside,
            Form::Unsure => return Reading::Doubt,
            Form::Opens { .. } => {}
        }
        if self.open.len() == Self::MAX_OPEN {
            return Reading::Doubt;
        }
        if !self.raw {
            if tag.start != self.last
                && let Some((_, empty)) = self.open.last_mut()
            {
                *empty = false;
            }
            // A block closes an open paragraph, and is an element even where
            // that was the only one.
            if self.open.last().is_some_and(|(open, _)| open == "p") {
                self.open.pop();
                if self.open.is_empty() {
                    self.tail = Some(tag.end);
                }
            }
        }
        self.open.push((name.to_owned(), true));
        self.last = tag.end;
        self.text = RAW_TEXT.contains(&name);
        Reading::Inside
    }
}

/// A start tag not yet closed.
struct Unclosed {
    /// Its stretch, if it opens one.
    stretch: Option<usize>,
    /// It, or one of its name before it, may have begun a block.
    block: bool,
    /// Where it starts, if it may have begun raw HTML.
    raw: Option<usize>,
}

/// The start tags that may be open where the parser's reading is in doubt.
#[derive(Default)]
struct OpenTags {
    /// The start of each stretch, and its end where it has one.
    stretches: Vec<(usize, Option<usize>)>,
    /// How many of `stretches` have no end yet.
    live: usize,
    /// How many of those a `<p>` opened.
    live_paragraphs: usize,
    /// For each name the start tags not yet closed, innermost last.
    unclosed: HashMap<String, Vec<Unclosed>>,
    /// The start tags that may have begun raw HTML that is still open. Raw
    /// HTML ends at the latest where the start tag that began it is closed.
    raw: HashSet<usize>,
    /// For each `RAW_TEXT` element whose text may be running, where the last
    /// start tag of it ends.
    text_from: [Option<usize>; RAW_TEXT.len()],
}

impl OpenTags {
    fn in_text(&self) -> bool {
        self.text_from.iter().any(Option::is_some)
    }

    fn has(&self, name: &str) -> bool {
        self.unclosed.get(name).is_some_and(|tags| !tags.is_empty())
    }

    fn push(&mut self, name: String, start: usize, stretch: bool, block: bool, raw: bool) {
        let stretch = stretch.then(|| {
            self.stretches.push((start, None));
            self.live += 1;
            self.live_paragraphs += usize::from(name == "p");
            self.stretches.len() - 1
        });
        let raw = raw.then_some(start);
        self.raw.extend(raw);
        let tags = self.unclosed.entry(name).or_default();
        let block = block || tags.last().is_some_and(|tag| tag.block);
        tags.push(Unclosed { stretch, block, raw });
    }

    /// Closes the innermost start tag of `name` at `end`.
    fn close(&mut self, name: &str, end: usize) {
        let Some(tag) = self.unclosed.get_mut(name).and_then(Vec::pop) else {
            return;
        };
        if let Some(id) = tag.stretch {
            self.stretches[id].1 = Some(end);
            self.live -= 1;
            self.live_paragraphs -= usize::from(name == "p");
        }
        if let Some(start) = tag.raw {
            self.raw.remove(&start);
        }
    }

    /// Takes over the start tags of a block that can no longer be read
    /// exactly. The first holds the others, so only it opens a stretch or
    /// raw HTML.
    fn take_over(&mut self, block: ExactBlock) {
        if block.text
            && let Some((name, _)) = block.open.last()
            && let Some(at) = RAW_TEXT.iter().position(|text| text == name)
        {
            self.text_from[at] = Some(block.last);
        }
        for (depth, (name, _)) in block.open.into_iter().enumerate() {
            let first = depth == 0;
            self.push(name, block.start, first && !block.raw, true, first && block.raw);
        }
    }
}

/// The matches of one closing pattern, to find the first after a position.
struct Closers {
    /// Start and end of each match, in order.
    at: Vec<(usize, usize)>,
    /// For each match, the index of the first at or after it on a line no
    /// reading stashes, or `at.len()`.
    next_sure: Vec<usize>,
    /// Matches before this index are already candidate ends.
    pushed: usize,
}

impl Closers {
    fn new(content: &str, pattern: impl Fn(&[u8]) -> Option<usize>, sure: impl Fn(usize) -> bool) -> Self {
        let bytes = content.as_bytes();
        let at: Vec<(usize, usize)> = (0..bytes.len())
            .filter_map(|i| pattern(&bytes[i..]).map(|len| (i, i + len)))
            .collect();
        let mut next_sure = vec![at.len(); at.len()];
        for k in (0..at.len()).rev() {
            next_sure[k] = if sure(at[k].0) {
                k
            } else {
                next_sure.get(k + 1).copied().unwrap_or(at.len())
            };
        }
        Self {
            at,
            next_sure,
            pushed: 0,
        }
    }

    /// The matches from `from` the renderer may end a construct at: the
    /// first, unless it is stashed, up to the first that no reading
    /// stashes. `None` without any match.
    fn after(&self, from: usize) -> Option<RangeInclusive<usize>> {
        let first = self.at.partition_point(|&(start, _)| start < from);
        (first < self.at.len()).then(|| first..=self.next_sure[first].min(self.at.len() - 1))
    }

    fn end(&self, k: usize) -> usize {
        self.at[k].1
    }

    /// Whether it is sure where a construct whose content starts at `from`
    /// ends, or that it does not end.
    fn is_certain(&self, from: usize) -> bool {
        let first = self.at.partition_point(|&(start, _)| start < from);
        first == self.at.len() || self.next_sure[first] == first
    }

    /// Pushes the ends of `matches` not yet pushed.
    fn push_ends(&mut self, matches: &RangeInclusive<usize>, ends: &mut BinaryHeap<Reverse<usize>>) {
        let from = self.pushed.max(*matches.start());
        if from <= *matches.end() {
            ends.extend(self.at[from..=*matches.end()].iter().map(|&(_, end)| Reverse(end)));
        }
        self.pushed = self.pushed.max(matches.end() + 1);
    }
}

/// Where Python-Markdown's preprocessors change how `content` is split into
/// paragraphs. Each list is in order and disjoint.
#[derive(Default)]
struct Html {
    /// The stretches that may be inside an element with a `markdown`
    /// attribute, each from its start tag to the end of the name of the end
    /// tag that may close it (or to the end of `content`).
    elements: Vec<Range<usize>>,
    /// The lines SuperFences may stash as fenced code. It puts a fence back as
    /// text where its block starts with indented code, and the blank lines in
    /// it then separate no paragraphs. `fenced_code` puts none back. Nor are
    /// the lines read as if SuperFences knew no options: that shows the header
    /// of each fence with a title as text, and would make the text between two
    /// such fences look like code.
    fences: Vec<Range<usize>>,
    /// Where raw HTML that is taken out of the text may end, each a point or
    /// a range that holds it: the rest of that line is a paragraph of its own.
    /// Also the text of an end tag after its first `>`, which is dropped.
    cuts: Vec<Range<usize>>,
}

impl Html {
    /// The stretches in which a blank line may not end a paragraph, in order
    /// and disjoint.
    fn joined(&self) -> Vec<Range<usize>> {
        let mut joined = [&self.elements[..], &self.fences].concat();
        merge(&mut joined);
        joined
    }
}

/// Puts `ranges` in order and joins those that meet.
fn merge(ranges: &mut Vec<Range<usize>>) {
    ranges.sort_unstable_by_key(|range| range.start);
    ranges.dedup_by(|next, last| {
        let meets = next.start <= last.end;
        if meets {
            last.end = last.end.max(next.end);
        }
        meets
    });
}

/// Reads the raw HTML and the fences in `content`.
///
/// The text is read as Python-Markdown reads it, with `md_in_html`, its
/// patched `html.parser` (Python 3.14) and one of the fence extensions.
/// `md_in_html` reads an element's content as one text even where rumdl's
/// parser sees no element (an opening tag across lines, or in a fence rumdl
/// reads and SuperFences rejects).
///
/// - Fenced code is stashed before the HTML parser reads the text, so a `<`
///   on a line every reading stashes is no tag, and a tag, comment or other
///   construct read across a line that may open a fence ends where the
///   parser's may not.
/// - A tag ends where `locatetagend` ends it: one without its `>` is text.
///   Its attributes are read leniently for `markdown`.
/// - An end tag inside a comment, a CDATA section, a `<?` instruction to its
///   `?>`, another `<!` declaration, or another tag is not read.
/// - The text of a `<script>` and the like runs to its own end tag, and no
///   other end tag in it is read, where the start tag may begin a block or
///   may be in raw HTML. Elsewhere, as in a code span, it is a plain tag.
/// - Where nothing is in doubt, a block is read exactly (see `ExactBlock`),
///   which tells where it ends and where raw HTML is open. After it every
///   start tag of a block name counts up to the line end. The points below
///   are for the rest of the text.
/// - A start tag opens a stretch where `md_in_html` may start an element:
///   after at most three whitespace characters on its line, after the end of
///   another construct the parser may read as a block on its line (the
///   tail of a raw block), or inside an earlier stretch. An end tag ends a
///   block only if a start tag of its name began one. A void element holds
///   nothing and opens none, but for an `<hr>` in the place of a paragraph.
/// - A start tag of a block name closes an open `<p>` that has `markdown`
///   and is an element in its place, with or without `markdown` of its own.
/// - An end tag closes the innermost open start tag of its name, counting
///   every start tag read, even one the parser does not read. Only an end
///   tag the parser surely reads closes one. So an element never ends
///   before the parser ends it.
/// - A name too long for an element is read as one with no end tag.
/// - Nothing in a comment is read where the parser surely comes to the
///   comment and its end is sure.
/// - Raw HTML is taken out at a tag of a block name, a comment or another
///   construct that begins a line or follows other raw HTML on its line, and
///   at an end tag that ends a block. Other tags stay in the text.
///
/// Every reading error is made in the direction that widens a stretch, but
/// for a lone `\r`, which the caller handles: Python-Markdown ends a line
/// there.
fn read_html(content: &str) -> Html {
    use crate::utils::mkdocs_html_markdown::mentions_markdown;
    // Python-Markdown deletes these before it reads anything, so they may
    // split any construct in the source.
    let deleted = ['\x02', '\x03'];
    let splits = content.contains(deleted);
    let has_tags = content.contains('<');
    if !has_tags && !splits && !has_fence_marks(content) {
        return Html::default();
    }
    let mentions = if splits {
        mentions_markdown(&content.replace(deleted, ""))
    } else {
        mentions_markdown(content)
    };
    let whole = 0..content.len();
    if splits {
        return Html {
            elements: if mentions { vec![whole.clone()] } else { Vec::new() },
            fences: vec![whole.clone()],
            cuts: vec![whole],
        };
    }
    let line_starts: Vec<usize> = std::iter::once(0)
        .chain(content.match_indices('\n').map(|(i, _)| i + 1))
        .collect();
    let lines: Vec<&str> = content.split('\n').map(|line| line.trim_end_matches('\r')).collect();
    let mut html = Html::default();
    let readings = Fences::readings(&lines);
    html.fences.extend(
        readings[0]
            .stretches()
            .map(|lines| line_starts[lines.start]..line_starts.get(lines.end).copied().unwrap_or(content.len())),
    );
    for fences in &readings {
        if has_tags {
            let (elements, cuts) = read_html_with_fences(content, &lines, &line_starts, fences);
            html.elements.extend(elements);
            html.cuts.extend(cuts);
        }
    }
    if !mentions {
        html.elements.clear();
    }
    for ranges in [&mut html.elements, &mut html.fences, &mut html.cuts] {
        merge(ranges);
    }
    html
}

/// The elements and cuts of `read_html` where the fences are read as
/// `fences`. The ranges may overlap.
fn read_html_with_fences(
    content: &str,
    lines: &[&str],
    line_starts: &[usize],
    fences: &Fences,
) -> (Vec<Range<usize>>, Vec<Range<usize>>) {
    /// Longer than any element name `md_in_html` reads as a block.
    const MAX_NAME: usize = 32;
    const VOID: [&str; 14] = [
        "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source", "track", "wbr",
    ];
    let bytes = content.as_bytes();
    let n = bytes.len();
    let line_of = |at: usize| line_starts.partition_point(|&start| start <= at) - 1;
    let sure = |at: usize| !fences.any_possible(line_of(at), line_of(at));
    let mut comment_ends = Closers::new(
        content,
        |b| match b {
            [b'-', b'-', b'>', ..] => Some(3),
            [b'-', b'-', b'!', b'>', ..] => Some(4),
            _ => None,
        },
        sure,
    );
    let mut pi_ends = Closers::new(content, |b| b.starts_with(b"?>").then_some(2), sure);
    let mut cdata_ends = Closers::new(content, |b| b.starts_with(b"]]>").then_some(3), sure);
    let mut gt_ends = Closers::new(content, |b| (b.first() == Some(&b'>')).then_some(1), sure);
    let mut scan = TagScan::new(content);

    let mut tags = OpenTags::default();
    // While this is read, no tag in it is in `tags`.
    let mut exact: Option<ExactBlock> = None;
    // Where the last exact block ends, if a tail surely follows it.
    let mut tail: Option<usize> = None;
    // Front matter may not be in the text at all.
    let body = yaml_front_matter_end(lines)
        .unwrap_or(0)
        .max(multimarkdown_metadata_end(lines));
    let mut cuts: Vec<Range<usize>> = Vec::new();
    // The end of the last of `cuts`.
    let mut last_cut: Option<usize> = None;
    let mut cut = |range: Range<usize>, last_cut: &mut Option<usize>| {
        *last_cut = (*last_cut).max(Some(range.end));
        cuts.push(range);
    };
    let mut dropped: Vec<Range<usize>> = Vec::new();
    // The end of a comment the parser surely reads.
    let mut comment_to = 0;
    // No end tag before this is read: it is inside a construct.
    let mut hidden_to = 0;
    // Where constructs the parser may read as blocks may end, and the
    // latest of those passed.
    let mut block_ends: BinaryHeap<Reverse<usize>> = BinaryHeap::new();
    let mut latest_block_end: Option<usize> = None;
    // A block construct ran into a line that may open a fence, so where it
    // ends, and so where a later element may start, is unknown.
    let mut wild = false;
    for (tag, _) in content.match_indices('<') {
        let line = line_of(tag);
        let line_start = line_starts[line];
        while let Some(&Reverse(end)) = block_ends.peek()
            && end <= tag
        {
            block_ends.pop();
            latest_block_end = latest_block_end.max(Some(end));
        }
        if fences.certain(line) || tag < comment_to {
            // Every reading stashes this line or has it in a comment, so the
            // parser reads no tag here.
            continue;
        }
        if fences.any_possible(line, line)
            && let Some(block) = exact.take()
        {
            tags.take_over(block);
        }
        let closing = bytes.get(tag + 1) == Some(&b'/');
        let name = tag + 1 + usize::from(closing);
        let is_tag = bytes.get(name).is_some_and(u8::is_ascii_alphabetic);
        let name_end = if is_tag { scan.name_end(name) } else { name };
        let key = (is_tag && name_end - name <= MAX_NAME).then(|| content[name..name_end].to_lowercase());
        let void = key.as_deref().is_some_and(|key| VOID.contains(&key));
        // What an exact reading does not come to is not a tag.
        if let Some(block) = &exact
            && (hidden_to > tag || block.hides(key.as_deref(), closing))
        {
            continue;
        }
        if let Some(mut block) = exact.take_if(|block| block.tail.is_some_and(|tail| line_of(tail) != line)) {
            if line_of(hidden_to) == line {
                // The line end is in a tag or another construct, which may
                // not end the tail.
                tags.take_over(block);
            } else {
                block.tail = None;
                exact = Some(block);
            }
        }
        tail = tail.filter(|&tail| line_of(tail) == line);
        let before = &content[line_start..tag];
        let before = if line == 0 {
            before.strip_prefix('\u{feff}').unwrap_or(before)
        } else {
            before
        };
        let line_begins = before.len() <= 12 && before.chars().count() <= 3 && before.chars().all(is_python_space);
        let chained = latest_block_end.is_some_and(|end| end >= line_start);
        let block = line_begins || chained || wild;
        // Whether raw HTML may begin here, and whether it follows other raw
        // HTML on its line.
        let follows_cut = last_cut.is_some_and(|end| end >= line_start);
        let cuts_here = line_begins || follows_cut;
        let construct = match bytes.get(tag + 1) {
            Some(b'!') if content[tag..].starts_with("<!--") => Some((&mut comment_ends, tag + 4, false)),
            Some(b'!') if content[tag..].starts_with("<![CDATA[") => Some((&mut cdata_ends, tag + 9, true)),
            Some(b'!') => Some((&mut gt_ends, tag + 2, true)),
            Some(b'?') => Some((&mut pi_ends, tag + 2, true)),
            _ => None,
        };
        if let Some((closers, from, unclosed_hides)) = construct {
            let cdata = from == tag + 9;
            // A comment is one anywhere in the text, the others only where
            // raw HTML may begin.
            if !unclosed_hides
                && hidden_to <= tag
                && line >= body
                && !fences.any_possible(line, line)
                && !tags.in_text()
                && closers.is_certain(from)
                && let Some(matches) = closers.after(from)
            {
                comment_to = closers.end(*matches.start());
            }
            if (unclosed_hides || !closers.is_certain(from))
                && let Some(block) = exact.take()
            {
                tags.take_over(block);
            }
            match closers.after(from) {
                Some(matches) => {
                    hidden_to = hidden_to.max(closers.end(*matches.end()));
                    if cuts_here {
                        cut(
                            closers.end(*matches.start())..closers.end(*matches.end()),
                            &mut last_cut,
                        );
                    }
                    if block {
                        closers.push_ends(&matches, &mut block_ends);
                    }
                }
                None if unclosed_hides => {
                    hidden_to = n;
                    if cuts_here {
                        cut(tag..n, &mut last_cut);
                    }
                }
                None => {}
            }
            // A CDATA section is read as a bogus comment, to its first `>`,
            // where `html.parser` does not support it, so an element may
            // start there too.
            if cdata
                && block
                && let Some(matches) = gt_ends.after(tag + 2)
            {
                if cuts_here {
                    cut(
                        gt_ends.end(*matches.start())..gt_ends.end(*matches.end()),
                        &mut last_cut,
                    );
                }
                gt_ends.push_ends(&matches, &mut block_ends);
            }
            continue;
        }
        if !is_tag {
            continue;
        }
        let read_before = hidden_to > tag;
        let follows = hidden_to >= tag;
        let (end, last) = scan.tag_end(name);
        let touches = fences.touches(line, line_of(last));
        // An end tag may end past its first `>`, in a quoted value. The parser
        // keeps the tag only up to that `>`.
        if closing
            && let Some(end) = end
            && let Some(first) = gt_ends.after(name_end).map(|matches| gt_ends.end(*matches.start()))
            && first < end
        {
            dropped.push(first..end);
        }
        let form = match end {
            Some(end) if !closing => scan.form(name_end, end),
            _ => Form::Unsure,
        };
        let block_level = key.as_deref().is_some_and(|key| BLOCK_LEVEL.contains(&key));
        let no_markdown = key.as_deref().is_some_and(|key| NO_MARKDOWN.contains(&key));
        // Whether it starts an element with `markdown` where it begins a
        // block outside raw HTML.
        let element = block_level && !no_markdown && form == (Form::Opens { markdown: true });
        let begins = if line_begins {
            before.bytes().all(|b| b == b' ').then_some(true)
        } else {
            Some(false)
        };
        let sure_end = end.filter(|&end| !touches && !fences.any_possible(line, line_of(end - 1)));
        if let Some(mut block) = exact.take() {
            let reading = match (end, sure_end) {
                // Without its `>` it is text.
                (None, _) if !touches => Reading::Inside,
                (_, None) => Reading::Doubt,
                (_, Some(end)) => {
                    let outside = tags.live > 0 && key.as_deref().is_some_and(|key| tags.has(key));
                    let tag = Tag {
                        start: tag,
                        end,
                        name: key.as_deref(),
                        closing,
                        void,
                        begins,
                        form,
                    };
                    block.read(&tag, outside)
                }
            };
            match reading {
                Reading::Inside | Reading::Closes => {
                    if let Some(end) = end {
                        hidden_to = hidden_to.max(end);
                        block_ends.push(Reverse(end));
                        // In raw HTML only its own end tag ends it. In an
                        // element raw HTML may begin and end.
                        let counts = block.last == end || (cuts_here && !closing);
                        if matches!(reading, Reading::Closes)
                            || (!block.raw
                                && ((block_level && counts)
                                    || (follows_cut && !closing && (void || !matches!(form, Form::Opens { .. })))))
                        {
                            cut(end..end, &mut last_cut);
                        }
                    }
                    if matches!(reading, Reading::Inside) {
                        exact = Some(block);
                    } else {
                        tail = end;
                        if !block.raw {
                            tags.stretches.push((block.start, Some(name_end)));
                        }
                    }
                    continue;
                }
                Reading::Doubt => tags.take_over(block),
            }
        }
        if let Some(end) = sure_end
            && block_level
            && key.as_deref() != Some("hr")
            && matches!(form, Form::Opens { .. })
            && (begins == Some(true) || tail.is_some())
            && !read_before
            && line >= body
            && tags.raw.is_empty()
            && (element || tags.live == 0)
            && let Some(key) = &key
        {
            exact = Some(ExactBlock::new(!element, key, tag..end, tail));
            hidden_to = hidden_to.max(end);
            block_ends.push(Reverse(end));
            cut(end..end, &mut last_cut);
            continue;
        }
        // An end tag ends a block only if it closes a tag that began one.
        // Void and overlong names are not tracked.
        let ends_block = closing
            && (void
                || key.as_ref().is_none_or(|key| {
                    tags.unclosed
                        .get(key)
                        .and_then(|tags| tags.last())
                        .is_some_and(|tag| tag.block)
                }));
        let cuts_text = if block_level {
            (cuts_here && !closing) || ends_block
        } else {
            // Any tag that is complete in itself is taken out with the raw HTML
            // before it.
            follows_cut && !closing && (void || !matches!(form, Form::Opens { .. }))
        };
        if touches {
            hidden_to = n;
            wild |= (block && !closing) || ends_block;
            if cuts_text {
                cut(tag..n, &mut last_cut);
            }
        } else if let Some(end) = end {
            hidden_to = hidden_to.max(end);
            if cuts_text {
                cut(end..end, &mut last_cut);
            }
            if (block && !closing) || ends_block {
                block_ends.push(Reverse(end));
            }
        }
        let raw_text = key
            .as_deref()
            .and_then(|key| RAW_TEXT.iter().position(|&name| name == key));
        if closing {
            // Nothing in the element's text hides its own end tag.
            if sure_end.is_some()
                && let Some(name) = raw_text
            {
                tags.text_from[name] = tags.text_from[name].filter(|&from| from > tag);
            }
            if sure_end.is_some()
                && !read_before
                && !tags.in_text()
                && let Some(key) = key
            {
                tags.close(&key, name_end);
            }
            continue;
        }
        let complete = touches || end.is_some();
        let raw = block && block_level && !element && form != Form::ClosesItself && complete;
        // A block closes an open paragraph with `markdown` and is an element
        // in its place.
        let replaces = block_level && tags.live_paragraphs > 0;
        // An `<hr>` is one only right after another tag.
        if void && !(replaces && follows) {
            continue;
        }
        let stretch = (block || tags.live > 0) && complete && (touches || replaces || scan.holds_markdown(name_end));
        if let Some(name) = raw_text
            && let Some(end) = end
            && form != Form::ClosesItself
            && ((block && block_level) || !tags.raw.is_empty())
        {
            tags.text_from[name] = Some(end);
        }
        if let Some(key) = key {
            tags.push(key, tag, stretch, block, raw);
        } else if stretch {
            tags.stretches.push((tag, None));
            tags.live += 1;
        }
    }
    if let Some(block) = exact {
        tags.take_over(block);
    }
    let elements = tags
        .stretches
        .into_iter()
        .map(|(start, end)| start..end.unwrap_or(n))
        .collect();
    cuts.append(&mut dropped);
    (elements, cuts)
}

fn is_gap_byte(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | b'\r')
}

/// Python's `\s` on text, which pymdownx uses around `$`.
fn is_python_space(c: char) -> bool {
    c.is_whitespace() || ('\x1c'..='\x1f').contains(&c)
}

/// Inline math spans in `text` as `pymdownx.arithmatex` reads them with its
/// default `smart_dollar`, or `None` when one crosses a line.
///
/// The renderer scans once, left to right, resuming after each span and one
/// opener past each failed one. `$` opens unless whitespace follows, and its
/// span closes at the first unescaped `$`, which must not follow whitespace.
/// `\(` opens after an odd run of backslashes, the others being escaped
/// pairs, and closes at the first unescaped `\)`. Content stops at any
/// backslash that escapes nothing.
///
/// Like the renderer, the scan remembers the last failed `\(` search: a later
/// `\(` whose content starts inside that content stops where it stopped, so
/// it fails too. Without this, a run of unclosed `\(` takes quadratic time.
/// `$` content holds no `$` opener, since each `$` in it follows a backslash.
fn arithmatex_spans(text: &str) -> Option<Vec<Range<usize>>> {
    let spans = inline_math_spans(text, |_| true);
    (!spans.iter().any(|span| text[span.clone()].contains('\n'))).then_some(spans)
}

/// Scan one paragraph. Raw elements can contain multiline math, while
/// attribute checks require a span to stay on one line.
pub(super) fn inline_math_spans(text: &str, can_open: impl Fn(usize) -> bool) -> Vec<Range<usize>> {
    let bytes = text.as_bytes();
    // End of the content starting at `start`: escapes are skipped whole, and
    // `stops` ends it. For `\(` math, `\)` is no escape but the closer.
    let content_end = |mut i: usize, stops: u8| {
        while let Some(&b) = bytes.get(i) {
            if b == b'\\' {
                match text[i + 1..].chars().next() {
                    Some(next) if !(stops == b'(' && next == ')') => i += 1 + next.len_utf8(),
                    _ => break,
                }
            } else if (b == stops && stops == b'$') || matches!(b, b'\x02' | b'\x03') {
                break;
            } else {
                i += text[i..].chars().next().map_or(1, char::len_utf8);
            }
        }
        i
    };
    let mut spans = Vec::new();
    // The content of the last unclosed `\(`, as `first..=stop`.
    let mut unclosed: Option<RangeInclusive<usize>> = None;
    let mut pos = 0;
    let mut i = 0;
    while i < bytes.len() {
        let span = match bytes[i] {
            b'$' if (i == pos || bytes[i - 1] != b'\\')
                && text[i + 1..].chars().next().is_some_and(|c| !is_python_space(c))
                && can_open(i) =>
            {
                let stop = content_end(i + 1, b'$');
                let closed = stop > i + 1
                    && bytes.get(stop) == Some(&b'$')
                    && !text[..stop].chars().next_back().is_some_and(is_python_space);
                closed.then(|| i..stop + 1).ok_or(i + 1)
            }
            b'\\'
                if bytes.get(i + 1) == Some(&b'(')
                    && bytes[pos..=i].iter().rev().take_while(|&&b| b == b'\\').count() % 2 == 1
                    && can_open(i) =>
            {
                if unclosed.as_ref().is_some_and(|content| content.contains(&(i + 2))) {
                    Err(i + 2)
                } else {
                    let stop = content_end(i + 2, b'(');
                    let closed = stop > i + 2 && text[stop..].starts_with("\\)");
                    if !closed {
                        unclosed = Some(i + 2..=stop);
                    }
                    closed.then(|| i..stop + 2).ok_or(i + 2)
                }
            }
            _ => Err(i + 1),
        };
        match span {
            Ok(span) => {
                (pos, i) = (span.end, span.end);
                spans.push(span);
            }
            Err(next) => i = next,
        }
    }
    spans
}

/// Whether a line, container prefix removed, starts like plain prose and
/// cannot open a block construct in either renderer. An allowlist: anything
/// it does not know freezes the block.
fn starts_prose(rest: &str) -> bool {
    let bytes = rest.as_bytes();
    let Some(first) = rest.chars().next() else {
        return false;
    };
    match first {
        c if c.is_alphabetic() => true,
        '0'..='9' => {
            // `1.` and `1)` followed by whitespace open an ordered list. Both
            // renderers take a marker of any length, not CommonMark's nine
            // digits.
            let digits = bytes.iter().take_while(|b| b.is_ascii_digit()).count();
            !(matches!(bytes.get(digits), Some(b'.' | b')')) && bytes.get(digits + 1).is_none_or(|&b| is_gap_byte(b)))
        }
        '"' | '\'' | '(' => true,
        // Three backticks open a fence.
        '`' => bytes.iter().take_while(|&&b| b == b'`').count() < 3,
        // Emphasis, but not a list marker or a thematic break.
        '*' | '_' => {
            let next = |i: usize| rest[i..].chars().next();
            next(1).is_some_and(char::is_alphanumeric)
                || (next(1) == Some(first) && next(2).is_some_and(char::is_alphanumeric))
        }
        _ => false,
    }
}

/// Words and the gaps between them, reading each line's container prefix
/// as part of the gap before it. `text` starts at a line start.
fn words(text: &str) -> Vec<Range<usize>> {
    let bytes = text.as_bytes();
    let mut words = Vec::new();
    let mut i = 0;
    let mut line_start = true;
    while i < bytes.len() {
        if line_start {
            i += prefix_len(&text[i..]);
            line_start = false;
            continue;
        }
        if is_gap_byte(bytes[i]) {
            line_start = bytes[i] == b'\n';
            i += 1;
            continue;
        }
        let start = i;
        while i < bytes.len() && !is_gap_byte(bytes[i]) {
            i += 1;
        }
        words.push(start..i);
    }
    words
}

/// Gaps from the word ranges: before the first word, between words, after
/// the last.
fn gaps(len: usize, words: &[Range<usize>]) -> Vec<Range<usize>> {
    let mut gaps = Vec::with_capacity(words.len() + 1);
    let mut end = 0;
    for word in words {
        gaps.push(end..word.start);
        end = word.end;
    }
    gaps.push(end..len);
    gaps
}

impl AttrGuard {
    pub(super) fn new(ctx: &LintContext, dialect: Dialect) -> Self {
        let content = ctx.content;
        // Both renderers read a lone `\r` as a line end, so their lines and
        // blocks are not rumdl's.
        let lone_cr = has_lone_cr(content);
        let mut blocks: Vec<Block> = Vec::new();
        // The block each line belongs to, if any.
        let mut block_of = vec![usize::MAX; ctx.lines.len()];
        // kramdown reads an IAL up to its first `}` not directly after a
        // backslash. Without one it backtracks to an escaped brace, so the
        // last `}` anywhere bounds it. An extension that is not closed on its
        // own runs to a closing tag, and the last `{:/` bounds every one.
        let unescaped_closers: Vec<usize> = content
            .match_indices('}')
            .map(|(pos, _)| pos)
            .filter(|&pos| pos == 0 || content.as_bytes()[pos - 1] != b'\\')
            .collect();
        let last_closer = content.rfind('}');
        let last_end_tag = content.rfind("{:/");
        // Where the span opened by the `{:` at `pos` ends, or `unclosed` if
        // it has no closer.
        let span_end = |pos: usize, unclosed: usize| {
            let first_closer = unescaped_closers
                .get(unescaped_closers.partition_point(|&c| c <= pos + 1))
                .copied();
            let opens_extension = content[pos..].starts_with("{::");
            match first_closer {
                Some(closer) if opens_extension && content.as_bytes()[closer - 1] != b'/' => last_end_tag
                    .filter(|&tag| tag > pos)
                    .map_or(content.len(), |tag| tag + 3),
                Some(closer) => closer + 1,
                None => match last_closer.filter(|&c| c > pos + 1) {
                    Some(closer) if !opens_extension => closer + 1,
                    _ if opens_extension => last_end_tag
                        .filter(|&tag| tag > pos)
                        .map_or(content.len(), |tag| tag + 3),
                    _ => unclosed,
                },
            }
        };

        // rumdl's fenced blocks, each certainly kramdown's fenced code while
        // every one before it is: kramdown pairs fences in document order, so
        // after one fence it may read differently, no later fence is certain
        // either. MkDocs needs none: see the skipped lines below.
        let ours = ctx
            .code_block_details
            .iter()
            .filter(|detail| detail.is_fenced)
            .map(|detail| {
                let first = ctx.lines.partition_point(|info| info.byte_offset <= detail.start) - 1;
                (first, ctx.lines.partition_point(|info| info.byte_offset < detail.end))
            });
        let certain: Vec<(usize, usize)> = match dialect {
            Dialect::MkDocs { .. } => Vec::new(),
            Dialect::Kramdown => {
                // A span opened before a fence and reaching its opening line
                // holds that line, so kramdown reads no fence there.
                let openers: Vec<usize> = content
                    .match_indices("{:")
                    .map(|(pos, _)| pos)
                    .filter(|&pos| {
                        !stripped_front_matter(
                            content,
                            &ctx.lines[ctx.lines.partition_point(|info| info.byte_offset <= pos) - 1],
                        )
                    })
                    .collect();
                // A block opened before a fence may hold its opening line.
                let mut next = 0;
                let mut reach = 0;
                let mut scanned = 0;
                ours.take_while(|&(first, last)| {
                    let raw_block = ctx.lines[scanned..first].iter().any(|info| {
                        !stripped_front_matter(content, info) && opens_kramdown_block(info.content(content))
                    });
                    scanned = last;
                    if lone_cr || raw_block {
                        return false;
                    }
                    let start = ctx.lines[first].byte_offset;
                    while let Some(&pos) = openers.get(next).filter(|&&pos| pos < start) {
                        reach = reach.max(span_end(pos, 0));
                        next += 1;
                    }
                    let end = ctx.lines.get(last).map_or(content.len(), |info| info.byte_offset);
                    while openers.get(next).is_some_and(|&pos| pos < end) {
                        next += 1;
                    }
                    reach <= start && Self::certain_kramdown_fence(ctx, first, last)
                })
                .collect()
            }
        };
        let mut fenced = vec![false; ctx.lines.len()];
        for (first, last) in certain {
            fenced[first..last].iter_mut().for_each(|f| *f = true);
        }
        // Runs of lines that are not blank (or, in MkDocs, blank and maybe
        // inside an element with a `markdown` attribute or a fence), which the renderer
        // may read as one paragraph where rumdl sees a container marker line,
        // indented code, front matter or a fence between two blocks. Per run:
        // its first block, and whether a skipped line in it is unsure, or
        // unsure and holds a kramdown candidate.
        let mut runs: Vec<(usize, bool, bool)> = Vec::new();
        let mut in_run = false;
        // A kramdown `{:` on such a line, with its line's end: its span may
        // run on past the line, across blank lines too.
        let mut skipped_candidates: Vec<(usize, usize)> = Vec::new();
        // In kramdown an unsure bound changes nothing: no code span there is
        // trusted, and no math span is read.
        let html = match dialect {
            Dialect::MkDocs { .. } => read_html(content),
            Dialect::Kramdown => Html::default(),
        };
        let joined = html.joined();
        let mut next_joined = 0;
        for (i, info) in ctx.lines.iter().enumerate() {
            let text = info.content(content);
            if is_blank(text) {
                // Python-Markdown reads `markdown="span"`, and `markdown="1"` on
                // an element such as `p`, `li` or `td`, as one inline text, so
                // the run goes on across a blank line that may be in a
                // `markdown` element. That is only what `read_html`
                // cannot rule out: rumdl's own parser counts a tag in a code
                // span, and so may read on past the end of the element. A
                // blank line in a fence that is put back as text ends no
                // paragraph either.
                // kramdown needs no such run: a `{:` reaches across a blank
                // line only forwards, as `skipped_candidates` follows it.
                while joined
                    .get(next_joined)
                    .is_some_and(|stretch| stretch.end <= info.byte_offset)
                {
                    next_joined += 1;
                }
                let may_go_on = joined
                    .get(next_joined)
                    .is_some_and(|stretch| stretch.start < info.byte_offset);
                if in_run && may_go_on {
                    runs.last_mut().expect("a run is open").1 = true;
                } else {
                    in_run = false;
                }
                continue;
            }
            if !in_run {
                runs.push((blocks.len(), lone_cr, false));
                in_run = true;
            }
            let separator =
                info.in_code_block || info.in_front_matter || text[prefix_len(text)..].trim_ascii().is_empty();
            if separator {
                // The renderer's paragraph may run on across this line: MkDocs
                // keeps a `---` block whose YAML is not a mapping, and
                // Python-Markdown leaves a placeholder for a fenced block in the
                // paragraph around it, so a code span pairs across even a fence
                // both renderers read as rumdl does.
                let run = runs.last_mut().expect("a run is open");
                run.1 = true;
                // Python-Markdown's attribute lists end at their line, and
                // rumdl leaves this line as it is, so in MkDocs a brace on it
                // holds nothing rumdl reflows. A kramdown span may run on.
                if dialect == Dialect::Kramdown && !stripped_front_matter(content, info) && !fenced[i] {
                    run.2 |= text.contains("{:");
                    let line_end = info.byte_offset + text.len();
                    skipped_candidates.extend(text.match_indices("{:").map(|(p, _)| (info.byte_offset + p, line_end)));
                }
                continue;
            }
            let end = info.byte_offset + text.len();
            match blocks.last_mut() {
                Some(block) if block.lines.end == i => {
                    block.lines.end = i + 1;
                    block.span.end = end;
                }
                _ => blocks.push(Block {
                    lines: i..i + 1,
                    span: info.byte_offset..end,
                    candidate_lines: Vec::new(),
                    extended: false,
                    unsure_bounds: false,
                }),
            }
            block_of[i] = blocks.len() - 1;
        }
        // A candidate the guard cannot see may hold the run's blocks, so they
        // are frozen; and a code or math span may cross their bounds, so none
        // of theirs is trusted.
        let mut unsure_frozen: Vec<Range<usize>> = Vec::new();
        for (r, &(first, unsure, holds_candidate)) in runs.iter().enumerate() {
            let end = runs.get(r + 1).map_or(blocks.len(), |next| next.0);
            for block in &mut blocks[first..end] {
                block.unsure_bounds = unsure;
                if holds_candidate {
                    block.extended = true;
                    unsure_frozen.push(block.span.clone());
                }
            }
        }

        // Where raw HTML ends partway through a paragraph, the text before it
        // and after it are paragraphs of their own.
        let mut next_cut = 0;
        for block in &mut blocks {
            while html.cuts.get(next_cut).is_some_and(|cut| cut.end < block.span.start) {
                next_cut += 1;
            }
            block.unsure_bounds |= html.cuts.get(next_cut).is_some_and(|cut| cut.start <= block.span.end);
        }

        // A brace inside a code span is not an attribute, but only where
        // rumdl's span is certainly the renderer's: a span on one line, in a
        // block whose every backtick is a delimiter of such a span and whose
        // bounds are the renderer's paragraph's. Anything
        // else (a span across lines, an escaped backtick, a backtick in an
        // HTML attribute) may pair differently in the renderer. kramdown's
        // pairing departs from CommonMark in too many places to follow (a
        // lone backtick between spaces is text, inline HTML and link syntax
        // consume backticks), so in kramdown no code span hides a `{:`.
        let mut spans: Vec<Vec<Range<usize>>> = vec![Vec::new(); blocks.len()];
        let mut trusted = vec![true; blocks.len()];
        let mut delimiters = vec![0usize; blocks.len()];
        for span in ctx.source_code_spans() {
            let Some(&block) = block_of.get(span.line - 1).filter(|&&b| b != usize::MAX) else {
                continue;
            };
            if span.line != span.end_line {
                trusted[block] = false;
                if let Some(&end) = block_of.get(span.end_line - 1).filter(|&&b| b != usize::MAX) {
                    trusted[end] = false;
                }
                continue;
            }
            delimiters[block] += 2 * span.backtick_count;
            spans[block].push(span.byte_offset..span.byte_end);
        }
        for (b, block) in blocks.iter().enumerate() {
            let backticks = content[block.span.clone()].bytes().filter(|&b| b == b'`').count();
            if backticks != delimiters[b] || dialect == Dialect::Kramdown || block.unsure_bounds {
                trusted[b] = false;
            }
            spans[b].sort_unstable_by_key(|span| span.start);
        }

        let math: Vec<Vec<Range<usize>>> = match dialect {
            Dialect::MkDocs { arithmatex: true } => blocks
                .iter()
                .map(|block| {
                    if block.unsure_bounds {
                        Vec::new()
                    } else {
                        Self::math_spans(ctx, block)
                    }
                })
                .collect(),
            _ => vec![Vec::new(); blocks.len()],
        };

        // Spans reaching past their candidate's line.
        let mut extensions: Vec<Range<usize>> = skipped_candidates
            .into_iter()
            .filter_map(|(pos, line_end)| Some(pos..span_end(pos, line_end)).filter(|span| span.end > line_end))
            .collect();
        for (b, block) in blocks.iter_mut().enumerate() {
            let mut next_span = 0;
            let mut next_math = 0;
            for i in block.lines.clone() {
                let info = &ctx.lines[i];
                let text = info.content(content);
                let line_end = info.byte_offset + text.len();
                let mut found = false;
                let candidates: Box<dyn Iterator<Item = usize>> = match dialect {
                    Dialect::MkDocs { .. } => Box::new(text.match_indices('{').map(|(p, _)| p)),
                    Dialect::Kramdown => Box::new(text.match_indices("{:").map(|(p, _)| p)),
                };
                for offset in candidates {
                    let pos = info.byte_offset + offset;
                    if trusted[b] {
                        let block_spans = &spans[b];
                        while block_spans.get(next_span).is_some_and(|span| span.end <= pos) {
                            next_span += 1;
                        }
                        if block_spans.get(next_span).is_some_and(|span| span.start <= pos) {
                            continue;
                        }
                    }
                    let block_math = &math[b];
                    while block_math.get(next_math).is_some_and(|span| span.end <= pos) {
                        next_math += 1;
                    }
                    if block_math.get(next_math).is_some_and(|span| span.contains(&pos)) {
                        continue;
                    }
                    found = true;
                    if dialect != Dialect::Kramdown {
                        continue;
                    }
                    let end = span_end(pos, block.span.end);
                    if end > line_end {
                        extensions.push(pos..end);
                    }
                }
                if found {
                    block.candidate_lines.push(i);
                }
            }
        }

        // Starts are increasing, so one pass merges the extensions, and a
        // second walks them against the blocks.
        extensions.sort_unstable_by_key(|span| span.start);
        let mut merged: Vec<Range<usize>> = Vec::new();
        for span in extensions {
            match merged.last_mut() {
                Some(last) if span.start <= last.end => last.end = last.end.max(span.end),
                _ => merged.push(span),
            }
        }
        let mut frozen_spans = unsure_frozen;
        let mut b = 0;
        for span in merged {
            let mut covered = span.clone();
            while blocks.get(b).is_some_and(|block| block.span.end < span.start) {
                b += 1;
            }
            let mut last = b;
            while let Some(block) = blocks.get_mut(last)
                && block.span.start <= span.end
            {
                block.extended = true;
                covered.start = covered.start.min(block.span.start);
                covered.end = covered.end.max(block.span.end);
                last += 1;
            }
            // The last block may reach the next extension as well.
            b = last.saturating_sub(1).max(b);
            frozen_spans.push(covered);
        }

        let mut regions: Vec<Region> = Vec::new();
        let mut edge_lines = HashSet::new();
        for block in &blocks {
            if block.extended {
                continue;
            }
            // kramdown gives a list without a colon no meaning, but the text
            // may be code to it, where a line break in the list is content.
            let spans_lines = dialect == Dialect::Kramdown && Self::holds_list_across_lines(ctx, block);
            if block.candidate_lines.is_empty() && !spans_lines {
                continue;
            }
            // With a lone `\r` the renderer's block may be a part of this one.
            let kind = match Self::governed(ctx, dialect, block).filter(|_| !lone_cr && !spans_lines) {
                Some((edge_line, kind)) => {
                    edge_lines.insert(edge_line);
                    kind
                }
                None => Kind::Frozen,
            };
            regions.push(Region {
                span: block.span.clone(),
                kind,
            });
        }
        regions.extend(frozen_spans.into_iter().map(|span| Region {
            span,
            kind: Kind::Frozen,
        }));
        regions.sort_unstable_by_key(|region| region.span.start);
        let mut disjoint: Vec<Region> = Vec::with_capacity(regions.len());
        for region in regions {
            match disjoint.last_mut() {
                Some(last) if region.span.start <= last.span.end => {
                    // Only frozen spans can meet: a governed block is never
                    // reached by an extension.
                    last.span.end = last.span.end.max(region.span.end);
                    last.kind = Kind::Frozen;
                }
                _ => disjoint.push(region),
            }
        }
        Self {
            regions: disjoint,
            edge_lines,
            cursor: Cell::new(0),
        }
    }

    /// Whether the fenced block on `lines[first..last]` is one kramdown
    /// removes before it builds paragraphs: a `~` fence at the margin (kramdown
    /// rejects an indented fence and one in a container, and has no backtick
    /// fences) after a blank line or at the document start, since a fence
    /// does not interrupt its paragraphs; an info string of one word; a
    /// closing fence equal to the opening one, with spaces after it; and no
    /// line before it that kramdown takes as the closing fence: as many `~`
    /// or more, then whitespace.
    fn certain_kramdown_fence(ctx: &LintContext, first: usize, last: usize) -> bool {
        if last < first + 2 || (first > 0 && !is_blank(ctx.lines[first - 1].content(ctx.content))) {
            return false;
        }
        let open = ctx.lines[first].content(ctx.content);
        let close = ctx.lines[last - 1].content(ctx.content);
        let fence_len = open.bytes().take_while(|&b| b == b'~').count();
        let info = open[fence_len..].trim_end_matches('\r').trim_matches(' ');
        let closes_early = ctx.lines[first + 1..last - 1].iter().any(|info| {
            let text = info
                .content(ctx.content)
                .trim_end_matches([' ', '\t', '\r', '\x0b', '\x0c']);
            text.len() >= fence_len && text.bytes().all(|b| b == b'~')
        });
        fence_len >= 3
            && !info.contains(char::is_whitespace)
            && close.trim_end_matches([' ', '\r']) == &open[..fence_len]
            && !closes_early
    }

    /// The parts of a block's arithmatex math spans that can hide a candidate,
    /// each running from its opener to the span's last `}`, where the scan is
    /// certainly the renderer's; otherwise none. A backtick (code spans are
    /// read first), an escaped `$`, `\x02` or `\x03` (Python-Markdown deletes
    /// them before the scan stops at them), a blockquote marker, a
    /// `[^` (so is a footnote definition's marker), a `|` (a table cell is
    /// scanned on its own) or a span across lines (arithmatex reads each
    /// paragraph or list item on its own) can pair the delimiters differently.
    fn math_spans(ctx: &LintContext, block: &Block) -> Vec<Range<usize>> {
        let text = &ctx.content[block.span.clone()];
        let quoted = block.lines.clone().any(|i| {
            let line = ctx.lines[i].content(ctx.content);
            line[..prefix_len(line)].contains('>')
        });
        if !(text.contains('$') || text.contains("\\("))
            || text.contains(['`', '|', '\x02', '\x03'])
            || text.contains("\\$")
            || text.contains("[^")
            || quoted
        {
            return Vec::new();
        }
        let Some(spans) = arithmatex_spans(text) else {
            return Vec::new();
        };
        // Only the part of a span up to its last `}` can hide a candidate, so
        // each span shrinks to that part and a candidate test is a lookup.
        spans
            .into_iter()
            .filter_map(|span| {
                let last_closer = text[span.clone()].rfind('}')?;
                Some(block.span.start + span.start..block.span.start + span.start + last_closer)
            })
            .collect()
    }

    /// Whether a line break in `block` falls inside a complete attribute list.
    fn holds_list_across_lines(ctx: &LintContext, block: &Block) -> bool {
        if block.lines.len() < 2 || !ctx.content[block.span.clone()].contains('{') {
            return false;
        }
        let lines: Vec<&str> = block
            .lines
            .clone()
            .map(|i| {
                let line = ctx.lines[i].content(ctx.content);
                &line[prefix_len(line)..]
            })
            .collect();
        attr_list_spans_lines(&lines.join("\n"))
    }

    /// The edge-line exception, when `block` qualifies for it.
    fn governed(ctx: &LintContext, dialect: Dialect, block: &Block) -> Option<(usize, Kind)> {
        let content = ctx.content;
        let [edge_line] = block.candidate_lines[..] else {
            return None;
        };
        if block.lines.len() < 2 || (edge_line != block.lines.start && edge_line + 1 != block.lines.end) {
            return None;
        }
        let text_of = |i: usize| ctx.lines[i].content(content);
        let edge_text = text_of(edge_line);
        let group = edge_text[prefix_len(edge_text)..].trim_end_matches([' ', '\t']);
        let opener = match dialect {
            Dialect::MkDocs { .. } => "{",
            Dialect::Kramdown => "{:",
        };
        let single_group = group.starts_with(opener)
            && !group.starts_with("{::")
            && !group.starts_with("{:/")
            && group.ends_with('}')
            && group.matches('{').count() == 1
            && group.matches('}').count() == 1;
        if !single_group {
            return None;
        }
        let mut body = block.lines.clone().filter(|&i| i != edge_line);
        let first = text_of(body.next()?);
        let prefix = &first[..prefix_len(first)];
        let body_ok = block.lines.clone().filter(|&i| i != edge_line).all(|i| {
            let text = text_of(i);
            let len = prefix_len(text);
            &text[..len] == prefix && starts_prose(&text[len..])
        });
        if !body_ok {
            return None;
        }
        let info = &ctx.lines[block.lines.start];
        let after = info.byte_offset + info.content(content).len();
        let newline = if content[after..].starts_with("\r\n") {
            "\r\n"
        } else {
            "\n"
        };
        let edge_info = &ctx.lines[edge_line];
        let edge = edge_info.byte_offset..edge_info.byte_offset + edge_text.len();
        Some((
            edge_line,
            Kind::Governed {
                edge,
                prefix: prefix.to_string(),
                newline,
            },
        ))
    }

    /// A governed attribute line, which a paragraph collector leaves alone.
    pub(super) fn is_edge_line(&self, line: usize) -> bool {
        self.edge_lines.contains(&line)
    }

    /// The index of the first region whose span, closed at both ends, does
    /// not lie wholly before `pos`.
    fn first_reaching(&self, pos: usize) -> usize {
        let mut cursor = self.cursor.get().min(self.regions.len());
        if cursor > 0 && self.regions[cursor - 1].span.end >= pos {
            cursor = self.regions.partition_point(|region| region.span.end < pos);
        }
        while self.regions.get(cursor).is_some_and(|region| region.span.end < pos) {
            cursor += 1;
        }
        self.cursor.set(cursor);
        cursor
    }

    /// The regions meeting `range`, both ends inclusive.
    fn meeting(&self, range: Range<usize>) -> &[Region] {
        let first = self.first_reaching(range.start);
        let mut last = first;
        while self
            .regions
            .get(last)
            .is_some_and(|region| region.span.start <= range.end)
        {
            last += 1;
        }
        &self.regions[first..last]
    }

    /// Whole lines around an edit, out to the nearest non-blank line on each
    /// side, so every gap the edit touches is complete on both sides.
    fn expand(content: &str, range: &Range<usize>) -> Range<usize> {
        let bytes = content.as_bytes();
        let line_start = |pos: usize| content[..pos].rfind('\n').map_or(0, |nl| nl + 1);
        let line_end = |pos: usize| content[pos..].find('\n').map_or(content.len(), |nl| pos + nl);
        let blank = |start: usize, end: usize| {
            let line = content[start..end].trim_end_matches('\r');
            line[prefix_len(line)..].trim_ascii().is_empty()
        };
        let mut left = line_start(range.start);
        while left > 0 {
            let start = line_start(left - 1);
            left = start;
            if !blank(start, line_end(start)) {
                break;
            }
        }
        let mut right = line_end(range.end);
        while right < bytes.len() {
            let start = right + 1;
            right = line_end(start);
            if !blank(start, right) {
                break;
            }
        }
        left..right
    }

    /// Whether an edit keeps every guarded gap as its rule requires.
    pub(super) fn preserves(&self, content: &str, range: Range<usize>, replacement: &str) -> bool {
        if self.regions.is_empty() {
            return true;
        }
        let outer = Self::expand(content, &range);
        if self.meeting(outer.clone()).is_empty() {
            return true;
        }
        let source = &content[outer.clone()];
        let mut edited = String::with_capacity(source.len() + replacement.len());
        edited.push_str(&content[outer.start..range.start]);
        edited.push_str(replacement);
        edited.push_str(&content[range.end..outer.end]);
        let source_words = words(source);
        let edited_words = words(&edited);
        if source_words.len() != edited_words.len()
            || source_words
                .iter()
                .zip(&edited_words)
                .any(|(a, b)| source[a.clone()] != edited[b.clone()])
        {
            return false;
        }
        let source_gaps = gaps(source.len(), &source_words);
        let edited_gaps = gaps(edited.len(), &edited_words);
        for (k, (old, new)) in source_gaps.iter().zip(&edited_gaps).enumerate() {
            let (old_text, new_text) = (&source[old.clone()], &edited[new.clone()]);
            if old_text == new_text {
                continue;
            }
            let at = outer.start + old.start..outer.start + old.end;
            let regions = self.meeting(at.clone());
            let [region] = regions else {
                if regions.is_empty() {
                    continue;
                }
                return false;
            };
            let Kind::Governed { edge, prefix, newline } = &region.kind else {
                return false;
            };
            let inside = region.span.start < at.start && at.end < region.span.end;
            let at_edge = at.start <= edge.end && edge.start <= at.end;
            if !inside || at_edge {
                return false;
            }
            let joined = new_text.bytes().all(|b| matches!(b, b' ' | b'\t'));
            let broken = new_text.strip_prefix(*newline) == Some(prefix.as_str());
            if !joined && !broken {
                return false;
            }
            // A new line must start as plain prose, so a break with no word
            // after it is refused too.
            if broken
                && !edited_words
                    .get(k)
                    .is_some_and(|word| starts_prose(&edited[word.start..]))
            {
                return false;
            }
        }
        true
    }

    /// Edits that share a gap inside a governed body. Each is checked against
    /// the source alone, and two passing changes to one body gap need not pass
    /// together, so neither is applied. Any other guarded gap allows no change
    /// at all, so an edit that changes its part of one is already refused.
    pub(super) fn conflicts<'a>(&self, content: &str, edits: impl Iterator<Item = &'a Fix>) -> HashSet<usize> {
        let mut conflicts = HashSet::new();
        if self.regions.is_empty() {
            return conflicts;
        }
        let mut edits: Vec<_> = edits.map(|fix| fix.range.clone()).collect();
        edits.sort_unstable_by_key(|range| (range.start, range.end));
        edits.dedup();
        self.cursor.set(0);
        for pair in edits.windows(2) {
            let (a, b) = (&pair[0], &pair[1]);
            let (lo, hi) = (a.end.min(b.start), a.end.max(b.start));
            let shared = content[lo..hi].bytes().all(|b| is_gap_byte(b) || b == b'>');
            let in_body = || {
                self.meeting(lo..hi).iter().any(|region| {
                    matches!(region.kind, Kind::Governed { .. }) && region.span.start < hi && lo < region.span.end
                })
            };
            if shared && in_body() {
                conflicts.insert(a.start);
                conflicts.insert(b.start);
            }
        }
        self.cursor.set(0);
        conflicts
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn markdown_elements(content: &str) -> Vec<Range<usize>> {
        read_html(content).elements
    }

    fn guard(content: &str, flavor: MarkdownFlavor) -> (LintContext<'_>, AttrGuard) {
        let ctx = LintContext::new(content, flavor, None);
        let guard = AttrGuard::new(&ctx, Dialect::of(flavor, DollarMath::Pandoc).unwrap());
        (ctx, guard)
    }

    fn check(content: &str, flavor: MarkdownFlavor, from: &str, to: &str) -> bool {
        let (ctx, guard) = guard(content, flavor);
        let start = content.find(from).unwrap();
        guard.preserves(ctx.content, start..start + from.len(), to)
    }

    #[test]
    fn markdown_elements_follow_the_html_parser() {
        // Each stretch runs from its start tag to the end of the last `</p`.
        let to_close = |text: &str| 0..text.to_ascii_lowercase().rfind("</p").expect("an end tag") + 3;
        for text in [
            "<p markdown>a\n\nb</p>\n",
            "<P MARKDOWN=\"span\">a\n\nb</P>\n",
            "<P markdown>a\n\nb</p>\n",
            "<p class=x\n   markdown\n=\"span\">a\n\nb</p>\n",
            "<p title=\"a>b\" markdown='1'>a\n\nb</p>\n",
            "<p/markdown>a\n\nb</p>\n",
            "<p title=\"a\"markdown>a\n\nb</p>\n",
            // An end tag the parser does not read closes nothing.
            "<p markdown>a</p`x>\n\nb</p>\n",
            "<p markdown>a</ p>\n\nb</p>\n",
            "<p markdown>a <!--> </p> -->\n\nb</p>\n",
            // `==` is a value of `=`, and an attribute follows it.
            "<p data-symbol==\n   markdown=\"span\">a\n\nb</p>\n",
            // An end tag `html.parser` does not read is not the last one.
            "<p markdown><!-- </p> -->a\n\nb</p>\n\nc\n",
        ] {
            assert_eq!(markdown_elements(text), vec![to_close(text)], "{text:?}");
        }
        // The first end tag of the name closes it.
        let first = "<p markdown>a</p>\n\n<p>b</p>\n";
        assert_eq!(markdown_elements(first), vec![0..first.find("</p").unwrap() + 3]);
        // After it, only a tag that may begin a block opens a stretch.
        let after = "<p markdown>a</p>\n\nUse `<p markdown>`.\n\nSet `{a}` first.\n";
        assert_eq!(markdown_elements(after), vec![0..after.find("</p").unwrap() + 3]);
        // End tags `html.parser` reads, whatever their spelling.
        for text in [
            "<p markdown>a</p >\n\nb\n",
            "<p markdown>a</P\n>\n\nb\n",
            "<p markdown>a</p/>\n\nb\n",
            // A quote before the `=` of an unclosed value starts another
            // attribute, which completes the tag.
            "<p markdown>a</p a\"=\"x>\n\nb\n",
        ] {
            assert_eq!(
                markdown_elements(text),
                vec![0..text.find("</").unwrap() + 3],
                "{text:?}"
            );
        }
        // In a script and the like only its own end tag is read.
        for text in [
            "<div markdown>\n<script>\"</div>\"</script>\na\n\nb\n</div>\n",
            "<div markdown>\n<STYLE title='/'>\"</div>\"</Style >\na\n\nb\n</div>\n",
            "<div markdown>\n<iframe src=a/>\"</div>\"</iframe>\na\n\nb\n</div>\n",
            "<div markdown>\n<script>if(a<b)</script>\na\n\nb\n</div>\n",
            "<div markdown>\n<script a='</script>'>\"</div>\"</script>\na\n\nb\n</div>\n",
            // An end tag that is not read does not end it.
            "<div markdown>\n<script></script `></div></script>\na\n\nb\n</div>\n",
        ] {
            assert_eq!(
                markdown_elements(text),
                vec![0..text.rfind("</div").unwrap() + 5],
                "{text:?}"
            );
        }
        // It holds no text if it closes itself, or as a plain tag, as in a
        // code span: outside raw HTML and not at the start of its line.
        for text in [
            "<div markdown>\n\nUse `<script>` here.\n\n</div>\n\nb\n",
            "<div markdown>\nx <xmp></div>\n\n</xmp> b\n",
            "<div markdown>\n<xmp></div>\n\n</xmp> b\n",
            "<div markdown=block>\n<p>x</p>\n<ul>\n<li>a\n<li>b\n</ul>\nUse `<script>`.\n</div>\n\nb\n",
            "<div markdown>\n<iframe src=\"a\"/>\na</div>\n\nb\n",
            "<div markdown>\n<iframe src='a' x />\na</div>\n\nb\n",
            "<div markdown>\n<iframe/>\na</div>\n\nb\n",
            "Use `<script>`.\n\n<div markdown>\na</div>\n\nb\n",
        ] {
            let element = text.find("<div").unwrap()..text.rfind("</div").unwrap() + 5;
            assert_eq!(markdown_elements(text), vec![element], "{text:?}");
        }
        // Each stretch runs from the first `markdown` tag to the last end
        // tag of its name.
        for (text, name) in [
            // Right after a start tag a block may start, in text not.
            (
                "<details class=\"x y\" markdown='1'><summary>Use `<style>`</summary>\nx <script></details>\n\nb\n",
                "details",
            ),
            // Raw HTML ends with the tag that began it, whatever is open in
            // it.
            (
                "<section>\n<ul>\n<li>a\n<li>b\n</ul>\n<p>x<br>y</p>\n</section>\n\n<div markdown>\nUse `<script>`.\n</div>\n\nb\n",
                "div",
            ),
            (
                "<section>\n<section>x</section>\n<!-- </section> -->\n</section>\n\n<div markdown>\nUse `<script>`.\n</div>\n\nb\n",
                "div",
            ),
            // In raw HTML the text of a script runs to its end tag wherever
            // its start tag is, so the outer end tag is read as one and an
            // element may start after it.
            (
                "<div>\nx <script>\"</div>\";</script>\ny</div><div markdown=\"span\">\na\n\nb\n</div>\n",
                "div",
            ),
            (
                "<div>\nx <xmp></div></xmp>\ny</div><div markdown=\"span\">\na\n\nb\n</div>\n",
                "div",
            ),
            (
                "<section>\n<p title='a`b' x=`>\nx <xmp></section></xmp>\ny</section><div markdown=\"span\">\na\n\nb\n</div>\n",
                "div",
            ),
            // Python lowercases the Kelvin sign to `k`.
            ("<div mar\u{212a}down>\na\n\nb\n</div>\n\nc\n", "div"),
        ] {
            let opening = text
                .to_lowercase()
                .find(" markdown")
                .map(|at| text[..at].rfind('<').unwrap());
            let element = opening.unwrap()..text.rfind(&format!("</{name}")).unwrap() + 2 + name.len();
            assert_eq!(markdown_elements(text), vec![element], "{text:?}");
        }
        // Without an end tag the element may run to the end.
        let open = "<div markdown>\n\nx\n";
        let whole = 0..open.len();
        assert_eq!(markdown_elements(open), vec![whole]);
        // A quote left open before a tag does not hide it.
        let swallowed = "```\n<a title=\"x\n```\n\n<p\n markdown=\"span\">a\n\nb</p>\n";
        let element = swallowed.find("<p").unwrap()..swallowed.rfind("</p").unwrap() + 3;
        assert_eq!(markdown_elements(swallowed), vec![element]);
        // An end tag in a comment, a declaration or a tag ends nothing.
        for text in [
            "<p markdown=\"span\">a <!-- </p> -->\n\nb\n",
            "<p markdown>a <![CDATA[</p>]]>\n\nb\n",
            "<p markdown>a <?php </p> ?>\n\nb\n",
            "<p markdown>a <? b > </p> ?>\n\nb\n",
            "<p markdown>a <? b </p>\n\nb\n",
            "<p markdown>a <!-- b > </p> -->\n\nb\n",
            "<p markdown>a <!-- c --> <!-- </p> -->\n\nb\n",
            "<p markdown>a <![CDATA[ b > </p> ]]>\n\nb\n",
            "<p markdown>a <!DOCTYPE </p>\n\nb\n",
            "<p markdown title=\"</p>\">a\n\nb\n",
            "<p title=\"</p>\" markdown>a\n\nb\n",
            "<p title=\"a>b</p>\" markdown>a\n\nb\n",
            "<p markdown title=\"a>b</p>\">a\n\nb\n",
            "<p markdown>a <b title=\"</p>\">\n\nb\n",
            // `md_in_html` may start an element inside an element.
            "\t<div markdown>\nx <p markdown>a\n</div>\n\nb\n",
            // A comment without its end hides nothing, so a later one is
            // its end.
            "<p markdown>a <!-- </p> --!>\n\nb\n",
            "<p markdown>a <? </p> ?>\n\nb\n",
            "<p markdown>a <?x> </p>\n\nb\n",
            "<p markdown>a <![CDATA[ ]> </p>\n\nb\n",
            "<p markdown>a <!x </p> >\n\nb\n",
            // An end tag the parser does not complete is text.
            "<p\n   markdown>Show `</p `. Solve\n\nb\n",
            "<p markdown>a</p `x>\n\nb\n",
            "<p markdown>a</p a=\"x>\n\nb\n",
            // The inner element closes first.
            "<div\n   markdown=\"span\"><div>Inner.</div> Solve\n\nb\n",
            // A name too long for an element is read as one without an end.
            format!("<{0} markdown>a</{0}>\n\nb\n", "a".repeat(40)).as_str(),
        ] {
            let start = text.find('<').unwrap();
            assert_eq!(markdown_elements(text), vec![start..text.len()], "{text:?}");
        }
        // A tag read from inside another learns from the memo that it holds
        // the attribute too.
        let inner = "<a <b x markdown>a</a>\n\nb</b>\n";
        assert_eq!(markdown_elements(inner), vec![0..inner.rfind("</b").unwrap() + 3]);
        // After a block construct ends on its line, `md_in_html` may start
        // an element, wherever the construct started.
        for tail in [
            "<div>x</div> <p markdown>a\n\nb\n",
            "<hr\n/><p markdown=\"span\">a\n\nb\n",
            "<!--\nx\n--><p\nmarkdown=\"span\">a\n\nb\n",
            "<div\n>x</div\n><p markdown>a\n\nb\n",
            "<div>\nx</div><p markdown>a\n\nb\n",
            "<div>\n<div>x</div>\n</div><p markdown>a\n\nb\n",
            // The parser may not read the inner start tag, so its end tag
            // may end the block.
            "\t<div>\nx <div></div> <p markdown>a\n\nb\n",
            // A fence inside the end tag of a block moves its end.
            "<div>\nx </div\n```a b=\"1\"\n> y <p markdown>a\n```\n\nb\n",
            // A void name may have begun a block that is not tracked.
            "<link>x\ny</link><p markdown>a\n\nb\n",
            // CDATA ends at its first `>` in an `html.parser` without it.
            "<![CDATA[x\ny><p markdown>a\n\nb ]]>\n",
            // A fence inside a tag moves the tag's end.
            "<hr title=\"\n```\n\">\n```\n\"><p markdown>a\n\nb\n",
            // A byte order mark is not text before the tag.
            "\u{feff}<p markdown>a\n\nb\n",
        ] {
            assert_eq!(
                markdown_elements(tail),
                vec![tail.find("<p").unwrap()..tail.len()],
                "{tail:?}"
            );
        }
        // Fenced code is gone before the parser reads the text.
        for text in [
            "<div markdown=\"span\">\n~~~html\n</div>\n<!--\n~~~\nSolve\n\nb\n</div>\n",
            "<div markdown>\n```\n<div>\n```\na\n\nb\n</div>\n",
        ] {
            assert_eq!(
                markdown_elements(text),
                vec![0..text.rfind("</div").unwrap() + 5],
                "{text:?}"
            );
        }
        // A fence only one extension reads may hide the end, and one that
        // starts inside a tag leaves its end unknown.
        for text in [
            "<div markdown>\n  ```\n  </div>\n  ```\n\nb\n",
            "<div markdown>\n```title=\"x\"\n</div>\n```\n\nb\n",
            "<p title=\"\n```\n\" markdown>\n```\n</p>\n\nb\n",
            "<p\n```\nmarkdown>\n```\n</p>\n\nb\n",
        ] {
            assert_eq!(markdown_elements(text), vec![0..text.len()], "{text:?}");
        }
        // A construct hidden only by a fence ends at a later end.
        let late = "<p markdown>a <!--\n```\n-->\n```\n</p> -->\n\nb</p>\n";
        assert_eq!(markdown_elements(late), vec![0..late.rfind("</p").unwrap() + 3]);
        // Python-Markdown deletes STX and ETX, which may split any construct.
        for text in [
            "a <b x\u{2}=1 markdown> c\n",
            "<div mar\u{2}kdown>\na\n",
            "<div m\u{3}arkdown>\na\n",
        ] {
            assert_eq!(markdown_elements(text), vec![0..text.len()], "{text:?}");
        }
        assert_eq!(markdown_elements("a \u{2} <b> \u{3}\n"), Vec::<Range<usize>>::new());
        // Stretches that meet merge.
        let nested = "<div markdown>\n<p markdown>a\n\nb</p>\n</div>\n\nc\n";
        let outer = 0..nested.rfind("</div").unwrap() + 5;
        assert_eq!(markdown_elements(nested), vec![outer]);
        for text in [
            "<p data-markdown=\"span\">a\n\nb</p>\n",
            "<p title=\"markdown\">a\n\nb</p>\n",
            "<p title='x markdown'>a\n\nb</p>\n",
            "<p title='x \" markdown y'>a\n\nb</p>\n",
            // A tag read from inside another reads its attributes alike.
            "<a b <c d>\n\nUse markdown here.\n",
            "Use markdown = 1 here.\n\n< markdown\n",
            "</p markdown>\n\nx\n",
            // Only a tag `md_in_html` may read as a block opens a stretch.
            "Start with `<div markdown>`.\n\nSet {a} first.\n",
            "    <p markdown>a\n\nb\n",
            "<hr markdown>\n\nSet {a} first.\n",
            "<HR markdown/>\n\nSet {a} first.\n",
            "Use `<p>` or `<p markdown>`.\n\nSet `{a}` first. Then go on.\n",
            // An end tag ends no block unless a start tag began one.
            "Use `</p>` after `<p markdown>`.\n\nSet `{a}` first.\n",
            "Use `<p>`, `</p>` and `<p markdown>`.\n\nSet `{a}` first.\n",
            "~~~{.html}\n<p markdown>\n~~~\n\nSet `{a}` first.\n",
            "```\n<div markdown>\n```\n\nSet `{a}` first. Then go on.\n",
            "~~~text\n<p markdown>\n~~~\n\nSet `{a}` first.\n",
            "<p markdown\n\nSet `{a}` first.\n",
        ] {
            assert_eq!(markdown_elements(text), Vec::<Range<usize>>::new(), "{text:?}");
        }
    }

    #[test]
    fn raw_html_is_exact_only_where_nothing_is_in_doubt() {
        // Each stretch, or nothing if the parser starts no element.
        for (text, stretch) in [
            (
                "<div markdown = \"1\">\n\nUse `<div>` here.\n\n</div>\n\nb\n",
                "<div markdown = \"1\">\n\nUse `<div>` here.\n\n</div",
            ),
            // Fenced code holds no tags, with or without tabs in it.
            ("```html\n<div markdown>\n\t<p>a</p>\n```\n\nb\n", ""),
            // `fenced_code` stashes the raw HTML and SuperFences stashes
            // nothing, and either way the paragraph is an element.
            ("```\n~~~\n<script>\n~~~\n<p markdown>a</p>\n\nb\n", "<p markdown>a</p"),
            // Right after a start tag, or at the start of a line, a script's
            // content is text.
            (
                "<div markdown=\"span\"><script>\"</div>\"</script>\na</div>\n\nb\n",
                "<div markdown=\"span\"><script>\"</div>\"</script>\na</div",
            ),
            (
                "<div markdown>\n\t<iframe markdown>\"</div>\"</iframe>\na</div>\n\nb\n",
                "<div markdown>\n\t<iframe markdown>\"</div>\"</iframe>\na</div",
            ),
            // After an element that has ended, or an `<hr>`, it is not.
            (
                "<div markdown>\n<style></style><script></div>\n\n</script> b\n",
                "<div markdown>\n<style></style><script></div",
            ),
            (
                "<div markdown>\n<hr><style></div>\n\n</style> b\n",
                "<div markdown>\n<hr><style></div",
            ),
            // Nor in text outside raw HTML.
            ("<xmp><p markdown>a</p>\n\nb\n", "<p markdown>a</p"),
            (
                "<br><div markdown=\"span\"><xmp></div>\n\nb\n",
                "<div markdown=\"span\"><xmp></div",
            ),
            // After a block that has ended, every block counts up to the
            // line end, and is read as exactly as the first.
            (
                "<p>a</p> `<p markdown>`<div>`<p>`</div></p>\n\nb\n",
                "<p markdown>`<div>`<p>`</div",
            ),
            (
                "<p>a</p><hr><ul markdown>\n<li markdown>a\n</ul>\n\nb\n",
                "<ul markdown>\n<li markdown>a\n</ul",
            ),
            ("<p>a</p><div>`<li markdown>`</div>\n\nb\n", ""),
            ("<p>a</p>\n`<li markdown>`\n\nb\n", ""),
            // An end tag that closes nothing starts no such tail.
            ("</div>`<li markdown>`\n\nb\n", ""),
            // The text ends with its own end tag.
            ("<div><p><xmp></xmp></div><p markdown>a</p>\n\nb\n", "<p markdown>a</p"),
            // Raw HTML ends with its end tag, and the text of a script that
            // follows holds no element.
            ("<p>a</p>\n<script><p markdown>a</p></script>\n\nb\n", ""),
            // A tag inside a comment or another tag is not read.
            (
                "<div markdown><!-- <div> --></div>\n\nb\n",
                "<div markdown><!-- <div> --></div",
            ),
            ("<div><br <p markdown>a</p>\n</div>\n\nb\n", ""),
            // `/>` in a value closes nothing.
            ("<div markdown=<script/>a</div>\n\nb\n", "<div markdown=<script/>a</div"),
            // Nor is one in a comment, however many lines that has.
            ("<!--\n<p markdown>a</p>\n-->\n\nb\n", ""),
            ("a <!--\n\n<div markdown=\"1\">\n<? x\n--> b\n\nc\n", ""),
            ("<div>\n<!-- <p markdown> -->\n</div>\n\nb\n", ""),
            // Its end ends it, whatever tag it holds.
            ("<!--\n<script --><p markdown>a</p>\n\nb\n", "<p markdown>a</p"),
            // Without its end it is text.
            ("<!--\n<p markdown>a</p>\n\nb\n", "<p markdown>a</p"),
            // `markdown=0` leaves raw HTML raw, and nothing in raw HTML is an
            // element.
            ("<p markdown=0><xmp></p></xmp>a</p>\n\nb\n", ""),
            ("<div>\n<p markdown>a\n</div>\n\nb\n", ""),
            ("<div>\nx <div></div> <p markdown>a\n\nb\n", ""),
            // A start tag that is text needs no end tag, nor one that closes
            // itself.
            (
                "<div markdown>\n\nUse `<div>` here.\n\n</div>\n\nb\n",
                "<div markdown>\n\nUse `<div>` here.\n\n</div",
            ),
            (
                "<div markdown>\n\n<div/>\n\na</div>\n\nb\n",
                "<div markdown>\n\n<div/>\n\na</div",
            ),
            // The end tag of an element closes what is open in it.
            (
                "<ul markdown>\n<li markdown>a\n<li markdown>b\n</ul>\n\nc\n",
                "<ul markdown>\n<li markdown>a\n<li markdown>b\n</ul",
            ),
            // A block closes an open paragraph and is the element in its
            // place, so the paragraph's end tag is text.
            ("<p markdown><p>a</p>\n\nb</p>\n", "<p markdown><p>a</p"),
            (
                "<p markdown>\na\n<div>\nb</p>\n\nc</div>\n\nd\n",
                "<p markdown>\na\n<div>\nb</p>\n\nc</div",
            ),
            ("<p markdown><hr>a</p>\n\nb\n", "<p markdown><hr>a</p>\n\nb\n"),
            // In the rest of its line every block does the same.
            (
                "<p markdown>a\n<div>b <div>c</div>\n\nd\n",
                "<p markdown>a\n<div>b <div>c</div>\n\nd\n",
            ),
            (
                "<p markdown>a\n<div>b\nc <div>d</div>\n\ne\n",
                "<p markdown>a\n<div>b\nc <div>d</div",
            ),
            (
                "<p markdown><script><p></script></p>\n\nb</p>\n",
                "<p markdown><script><p></script",
            ),
            ("<p markdown><p><hr></p>\n\nb\n", "<p markdown><p><hr></p"),
            // Nothing but blocks in an element keeps it at its start, where
            // every block counts.
            (
                "<div markdown><div></div><div></div>\n\nb\n",
                "<div markdown><div></div><div></div>\n\nb\n",
            ),
            (
                "<div markdown><div><div></div></div>\n\nb\n",
                "<div markdown><div><div></div></div>\n\nb\n",
            ),
            (
                "<iframe markdown><iframe</iframe>\n\nb\n",
                "<iframe markdown><iframe</iframe",
            ),
            // A start tag without its `>` is text.
            (
                "<div markdown>\na <b and c\n`<div>`\n</div>\n\nb\n",
                "<div markdown>\na <b and c\n`<div>`\n</div",
            ),
            // An end tag in an element closes nothing before it that the
            // parser does not read.
            (
                "Use `<p>`.\n\n<div markdown>\nUse `</p>` or `<div>`.\n</div>\n\nb\n",
                "<div markdown>\nUse `</p>` or `<div>`.\n</div",
            ),
            // A block that closes itself is over at once.
            ("<p/><div markdown>a</div>\n\nb\n", "<div markdown>a</div"),
            ("<p/>\n<style markdown>a</style>\n\nb\n", ""),
            // An end tag that closes nothing ends no block, wherever a fence
            // may move its end.
            ("</li\n~~~ {a}\n>x <div markdown>a\n\nb\n", ""),
            // Raw HTML stays raw after a start tag with a name too long to read.
            (
                "<div><xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx><p markdown>a</p></div>\n\nb\n",
                "",
            ),
            // What was read in doubt is over with its end tag.
            ("\u{c}<div></div>\n<p markdown=0>a</p>\n\nb\n", ""),
            (
                "<li a=\"\"markdown>a</li>\n<p>`<p markdown>`</p>\n\nb\n",
                "<li a=\"\"markdown>a</li",
            ),
            ("<p a=\"\"markdown>a</p><li>b\n\nb\n", "<p a=\"\"markdown>a</p"),
        ] {
            let read: Vec<&str> = markdown_elements(text).into_iter().map(|range| &text[range]).collect();
            let expected: Vec<&str> = Some(stretch)
                .filter(|stretch| !stretch.is_empty())
                .into_iter()
                .collect();
            assert_eq!(read, expected, "{text:?}");
        }
        // In doubt, a stretch starts at the first tag that may start an
        // element and ends at the last end tag that may end it, or at the end of
        // the text.
        for (text, from, to) in [
            // A start tag whose attributes may be read in more ways.
            ("<div><style a =\"></div><p markdown>a</p>\n\nb\n", "<p", ""),
            ("<iframe a=><p markdown>a</p>\n\nb\n", "<p", ""),
            ("<iframe markdown=\"&\"><xmp</iframe>\n\nb\n", "<iframe", ""),
            ("<p a=\"\"markdown><xmp></p></xmp>a</p>\n\nb\n", "<p", "</p"),
            // An instruction that may not end.
            ("<div><?</div><p markdown>a</p>\n\nb\n", "<p", ""),
            // A tag that may be in a comment.
            ("<!foo\n<!--\n<script --><p markdown>a</p>\n\nb\n", "<p", ""),
            // A comment whose only end a fence may stash.
            ("<!--\n<p markdown>a</p>\n~~~a b\n-->\n~~~\n\nb\n", "<p", ""),
            // One whose start may be in a fence, or surely is in metadata or
            // a script.
            ("~~~a b\n<!--\n~~~\n<p markdown>a</p>\n\nb -->\n", "<p", ""),
            ("---\nt: <!--\n---\n<p markdown>a</p>\n\nb -->\n", "<p", ""),
            ("T: <!--\n\n<p markdown>a</p>\n\nb -->\n", "<p", ""),
            ("\t<script>\n<!--\n</script>\n<p markdown>a</p>\n\nb -->\n", "<p", ""),
            // A comment that ends at one end or another by what a fence
            // stashes.
            (
                "<div markdown>\n<!--\n~~~a b\n-->\n~~~\n<script>\n-->\n</div></script>\n</div>\n\nb\n",
                "<div",
                "</div",
            ),
            // An end tag that a fence may stash, or in the script's own tag.
            (
                "<div markdown>\n<script>\n~~~a b\n</script>\n~~~\n</div></script>\n</div>\n\nb\n",
                "<div",
                "</div",
            ),
            (
                "\t<div markdown>\n<script a='</script>'>\"</div>\"</script>\na</div>\n\nb\n",
                "<div",
                "</div",
            ),
            // A block that takes the place of an open paragraph.
            ("<p markdown><section a=></p>\n\nb\n", "<p", ""),
            ("<p a=\"\"markdown><hr>a</p>\n\nb\n", "<p", ""),
            // Not an `<hr>` after text, nor what is no block.
            ("<p a=\"\"markdown>a <hr></p>\n\nb\n", "<p", "</p"),
            ("<p a=\"\"markdown><b>a</p>\n\nb\n", "<p", "</p"),
            // A comment that may end the tail in which that block starts.
            (
                "<p markdown><p markdown><!--\n--><div></div>\n\na</p>\n\nb\n",
                "<p",
                "</p",
            ),
            ("<p markdown><p><!--\n--><ul></p>\n\nb\n", "<p", ""),
            // The start tags open where the doubt starts stay open, and only
            // the outermost is an element.
            ("<li markdown><li><div a=></li>\n\nb\n", "<li", ""),
            ("<div markdown><div a=></div>\n\nb\n", "<div", ""),
            ("<ul markdown><li><div a=></ul>\n\nb\n", "<ul", "</ul"),
            ("<div><!x>\n<p markdown=0>a\n\nb\n", "<p", ""),
            // An end tag in raw HTML of a void element, or with a name too
            // long to read, closes what is open in it.
            ("<div><br><div></br></div><p markdown>a</p>\n\nb\n", "<p", "</p"),
            (
                "<div><xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx><div></xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx></div><p markdown>a</p>\n\nb\n",
                "<p",
                "</p",
            ),
            // The parser may read an element right after a block.
            ("<div>\n</div><li markdown a=>x\n\nb\n", "<li", ""),
            // The text of an `<iframe>` with `markdown`, in an element.
            (
                "\u{c}<section markdown>\n<iframe markdown></section></iframe>\n\nb\n",
                "<section",
                "",
            ),
            // A tag whose end a fence may move.
            ("<p markdown><a\n~~~ a b\nb>\n</p>\n\nb\n", "<p", ""),
            ("Use <i markdown>.\n\n<div\n```\nb>\n\nb\n", "<div", ""),
            // An end tag that may close an element around the block.
            ("<xmp><div markdown>\n<li markdown></div></li>\n\nb\n", "<div", "</li"),
            (
                "\t<section markdown>\n<div markdown>\n</section>\n<p>\n<div>\n</p><div markdown>a\n\nb\n",
                "<section",
                "",
            ),
            // Raw HTML or the text of a script that may still be open, or an
            // element it may be in.
            ("<p a=>\n<script><p markdown>a</p>\n\nb\n", "<p markdown", ""),
            (
                "\t<iframe markdown>\n<div markdown></iframe><script></div>\n\nb\n",
                "<iframe",
                "",
            ),
            ("<br><p markdown>\n<li><xmp><p></p></xmp>a</p>\n\nb\n", "<p", ""),
            // Lines a configuration may stash, or that may be front matter.
            ("```{.a}}\n```py\n<p markdown>\n```\n\nb\n", "<p", ""),
            ("<script>\n~~~a b\n<p markdown>a</p>\n~~~\n\nb\n", "<p", ""),
            ("---\n<script>\n---\n<p markdown>a</p>\n\nb\n", "<p", ""),
        ] {
            let start = text.find(from).unwrap();
            let end = text.rfind(to).unwrap() + to.len();
            assert_eq!(markdown_elements(text), vec![start..end], "{text:?}");
        }
    }

    #[test]
    fn a_paragraph_ends_where_raw_html_is_taken_out() {
        // `|` marks each place.
        for marked in [
            "<div>|\n\nx</div>| y\n",
            "<div>|x</div>|<hr>| y\n",
            "<div>|\nx\n</div>| y </div> z\n",
            "<div markdown=\"1\">|\n\nx</div>| y\n",
            "<p markdown>|x</p>| y\n",
            "<hr>| y <hr>| z\n",
            "<hr>|<br>| y\n",
            // So is any tag that closes itself, in the same tail.
            "<hr>|<svg a=\"b\n\nc\"/>| y\n",
            "<div>|x</div>|<b/>| y\n",
            "<div markdown>|\n<hr>|<b/>| z\n</div>|\n",
            "\t<div>|\nx</div>| y\n",
            // Raw HTML ends with its own end tag only, but in an element it
            // may begin and end anywhere.
            "<div>|<p>x</p><hr></div>| y\n",
            "<div markdown>|\nx <hr> y\n<hr>|<br>| z\n</div>|\n",
            // A tag may run over blank lines.
            "<hr a=\"\n\nx\">| y\n",
            "<div>|\n\nx</div a=\"\n\ny\">| z\n",
            "<!-- a\n\nb -->| c\n",
            "<? a\n\nb ?>| c\n",
            "<!a\n\nb>| c\n",
            // What is not taken out ends nothing.
            "a <b>x</b> <span>y</span> <br> <i/> z\n",
            "<hr>| <b>x</b> z\n",
            "<hr>| y</b> z\n",
            "<div markdown>|\n<hr>| <b>x</b> z\n</div>|\n",
            "a <div>x</div> <hr> <!-- y --> z\n",
            "Use `</div>` here.\n",
            "</div> x\n",
            "a <b c=\">\"> x\n",
            "    <div> x\n",
            "```\n<div>\nx</div> y\n```\n",
            "<!-- <div>x</div> -->| y\n",
            // Raw HTML that has ended no longer counts on the next line.
            "<div>|x</div>|\ny <hr> z</div>\n",
        ] {
            let content = marked.replace('|', "");
            let places: Vec<_> = marked
                .match_indices('|')
                .enumerate()
                .map(|(i, (at, _))| at - i..at - i)
                .collect();
            assert_eq!(read_html(&content).cuts, places, "{marked:?}");
        }
        // In doubt a range holds the place.
        for (text, from, to) in [
            // The parser does not see the first `>`, but a fence it does not
            // stash would show it.
            ("<hr a=\"\n~~~a b\n\">\n~~~\n\"> x\n", "<hr", ""),
            ("<? a\n\nb\n", "<?", ""),
            ("a \u{2}<b>\n", "a", ""),
            // What an end tag holds after its first `>` is dropped.
            ("a </b c=\">\n\nx\"> y\n", "\n\nx", " y"),
        ] {
            let start = text.find(from).unwrap();
            let end = if to.is_empty() {
                text.len()
            } else {
                text.find(to).unwrap()
            };
            let place = start..end;
            assert_eq!(read_html(text).cuts, std::slice::from_ref(&place), "{text:?}");
        }
    }

    #[test]
    fn a_paragraph_may_run_on_across_a_fence() {
        // The lines in which a blank line may end no paragraph.
        for (text, joined) in [
            // SuperFences puts this fence back as text: its block starts with
            // indented code.
            ("    code\n~~~\na\n\nb\n~~~\nc\n\nd\n", ".xxxxx..."),
            // Other fences count too, each on its own.
            ("a\n\n```\nb\n\nc\n```\n\n~~~\nd\n~~~\n\ne\n", "..xxxxx.xxx.."),
            ("~~~\na\n\nb\n~~~", "xxxxx"),
            // A site that shows titles knows the options of a fence.
            (
                "```py title=\"a\"\nb\n```\n\nc\n\n```py hl_lines=\"1\"\nd\n```\n",
                "xxx...xxx",
            ),
            // SuperFences opens this one only with `relaxed_headers`. Without
            // it, its last line opens a fence that holds the text after it.
            ("```rust,ignore\nb\n```\n\nc\n\n```\n", "xxxxxxx"),
            // A fence that is not closed is text to every reader.
            ("    code\n~~~\na\n\nb\n", "....."),
            ("a\n\nb `~` c\n", "..."),
            // An element with `markdown` counts as well.
            ("<div markdown>\na\n\nb\n</div>\nc\n", "xxxxx."),
            // A deleted character may split the marks of a fence.
            ("a\n\n~\u{2}~~\nb\n", "xxxx"),
        ] {
            let ranges = read_html(text).joined();
            let mut start = 0;
            let read: String = text
                .split_inclusive('\n')
                .map(|line| {
                    let at = start;
                    start += line.len();
                    if ranges.iter().any(|range| range.contains(&at)) {
                        'x'
                    } else {
                        '.'
                    }
                })
                .collect();
            assert_eq!(read, joined, "{text:?}");
        }
    }

    #[test]
    fn fences_follow_both_extensions() {
        // The lines either extension may stash, and those both stash.
        for (text, possible, certain) in [
            ("```\na\n```\n", "xxx", "xxx"),
            // Only SuperFences reads a fence after a prefix, or with a
            // header `fenced_code` does not take.
            ("- x\n\n  ```\n  a\n  ```\n", "..xxx", "....."),
            ("> ```\n> a\n> ```\n", "xxx", "..."),
            ("- x\n\n\t```\n\ta\n\t```\n", "..xxx", "....."),
            ("```title=\"x\"\na\n```\n", "xxx", "..."),
            // Both take an attribute list, but only SuperFences one with a
            // brace in it.
            ("```{.x}\na\n```\n", "xxx", "xxx"),
            ("``` { .x-y  #z }\na\n```\n", "xxx", "xxx"),
            ("```{.x y=1}\na\n```\n", "xxx", "xxx"),
            ("```{.x}}\na\n```\n", "xxx", "..."),
            ("```{x}\na\n```\n", "xxx", "xxx"),
            // SuperFences may fail to close one with an option that lacks
            // its value.
            ("```{.x linenums}\na\n```\n", "xxx", "..."),
            // Openers with one closer between them.
            ("```{y=1}\n```{y=1}\n```\nb\n", "xxx.", "xxx."),
            // Text between two fences is not fenced.
            ("```\na\n```\nb\n```\nc\n```\n", "xxx.xxx", "xxx.xxx"),
            // Front matter is stripped only if it parses.
            ("---\na: 1\n---\n```\na\n```\n", "...xxx", "...xxx"),
            ("---\n```\n---\na\n```\n", ".xxxx", "....."),
            // So is metadata, with its continuation lines.
            (
                "a: 1\n    ```\n\n```a b=\"1\"\nb\n```\nc\n```\n",
                "...xxxxx",
                "........",
            ),
            (
                "   a_-: 1\nb:\n\t```\n```a b=\"1\"\nc\n```\nd\n```\n",
                "...xxxxx",
                "........",
            ),
            ("a: 1\n```\nb\n```\n", ".xxx", ".xxx"),
            // A fence, four spaces or a blank line first is not metadata.
            ("```\na: 1\n```\n", "xxx", "xxx"),
            ("    a: 1\n```\nb\n```\n", ".xxx", ".xxx"),
            (
                "    a: 1\n    ```\n\n```a b=\"1\"\nb\n```\nc\n```\n",
                ".....xxx",
                ".....xxx",
            ),
            (
                "\na: 1\n    ```\n\n```a b=\"1\"\nb\n```\nc\n```\n",
                "......xxx",
                "......xxx",
            ),
            // An `hl_lines` value may run on to any later line.
            ("```hl_lines=\"1\na\n```\n\"\n```\nb\n```\n", "xxxxxxx", "......."),
            ("  ```\n```hl_lines=\"1\na\n\"\nb\n```\n", ".xxxxx", "......"),
            // It ends at a quote with only spaces after it.
            ("```hl_lines=\"1\" x\"\na\n```\nb\n", "xxx.", "...."),
            // SuperFences may not take a header with options, so a later
            // fence may open instead.
            ("```hl_lines=\"1\"\na\n```\n", "xxx", "..."),
            ("```hl_lines=\"1\"\n```py\na\n```\n", "xxxx", ".xxx"),
            // Only a fence without a header closes one.
            ("```\na\n```py\nb\n```\n", "xxxxx", "xxxxx"),
            // SuperFences drops a block at a line that leaves its prefix,
            // and does not read a fence on that line. `fenced_code` does.
            ("  ```\n```{y=1}\n  ```\n```\na\n```\n", ".xxx..", "......"),
            ("  ```\n```{y=1}\na\n```\nb\n```\n", ".xxxxx", "...x.."),
            ("  ```\n```\u{e9}\na\n```\n", ".xxx", "...."),
            ("> ```\na\n> ```\n", "...", "..."),
            ("> ```\n>\n  a\n> ```\n", "....", "...."),
            // Only `pymdownx.quotes` drops it at a line without the marker.
            ("> ```\n  a\n> ```\n  b\n> ```\n", "xxxxx", "....."),
            // A tab past the prefix leaves it unless tabs are expanded.
            ("  ```\n\ta\n  ```\n", "xxx", "..."),
            ("  ```\n\ta\n  ```\n  b\n  ```\n", "xxxxx", "....."),
            ("---\n```\n---\n```\na\n```\n", ".xxxxx", "......"),
            // Nor, unless they are expanded, is it part of a closing fence.
            ("  ```\n```\n> ~~~\n> a\n>\t~~~\n```\n", ".xxxxx", "......"),
            // An unclosed fence stashes nothing.
            ("```\na\n", "..", ".."),
        ] {
            let lines: Vec<&str> = text.split('\n').collect();
            let readings = FenceReader::ALL.map(|reader| Fences::new(&lines, reader));
            let read = |flag: &dyn Fn(usize) -> bool| -> String {
                (0..possible.len()).map(|l| if flag(l) { 'x' } else { '.' }).collect()
            };
            let any = |l| readings.iter().any(|fences| fences.any_possible(l, l));
            let all = |l| readings.iter().all(|fences| fences.certain(l));
            assert_eq!(read(&any), possible, "{text:?}");
            assert_eq!(read(&all), certain, "{text:?}");
        }
    }

    #[test]
    fn fences_are_sure_only_where_every_reading_agrees() {
        let super_fences = FenceReader::SuperFences { options: true };
        let fenced_code = FenceReader::FencedCode;
        // The lines one extension may stash, and those it surely stashes.
        for (text, reader, possible, certain) in [
            // A header that opens a block in some configurations only: in
            // the others the next fence opens one.
            ("```a b\na\n```\nb\n```\n", super_fences, "xxxxx", "....."),
            ("```a b\n```py\na\n```\nb\n```\n", super_fences, "xxxx..", "......"),
            ("```{.x}}\na\n```\nb\n```\n", fenced_code, "xxxxx", "....."),
            ("```{.x}}\n```py\na\n```\nb\n```\n", fenced_code, "xxxx..", "......"),
            // Lines with tabs are read twice, to the same effect.
            ("```\tpy\na\n```\n", super_fences, "xxx", "xxx"),
            ("```\n\ta\n```\n", super_fences, "xxx", "xxx"),
            ("```\na\n```\t\n", super_fences, "xxx", "xxx"),
            ("```\na\n```\n\tb\n", super_fences, "xxx.", "xxx."),
            // Here with the tab kept the block is dropped, and the quoted
            // fence that opens instead is dropped where the block closes.
            ("  ```\n\ta\n  > ~~~\n  ```\n", super_fences, "xxxx", "...."),
            // With `pymdownx.quotes` a line at another quote level drops the
            // block.
            ("> ```\n> a\n> ```\n", super_fences, "xxx", "xxx"),
            ("> ```\n> a\n  ```\n", super_fences, "xxx", "..."),
            ("> ```\n  a\n> ```\n", super_fences, "xxx", "..."),
            // Here it is dropped too, and the next fence opens a block that
            // closes with it.
            ("  ```\n\ta\n  ```py\n  b\n  ```\n", super_fences, "xxxxx", "....."),
            // Front matter may not be in the text at all.
            ("---\na: \"\n~~~\nb\n~~~\n\"\n---\n", super_fences, "..xxx..", "......."),
            ("---\na: \"\n~~~\nb\n~~~\n\"\n---\n", fenced_code, "..xxx..", "......."),
        ] {
            let lines: Vec<&str> = text.split('\n').collect();
            let fences = Fences::new(&lines, reader);
            let read = |flag: &dyn Fn(usize) -> bool| -> String {
                (0..possible.len()).map(|l| if flag(l) { 'x' } else { '.' }).collect()
            };
            assert_eq!(read(&|l| fences.any_possible(l, l)), possible, "{text:?}");
            assert_eq!(read(&|l| fences.certain(l)), certain, "{text:?}");
        }
    }

    #[test]
    fn fence_headers_follow_each_extension() {
        use {FcInfo as Fc, SfInfo as Sf};
        for (info, fenced_code, super_fences) in [
            ("", Fc::Opens, Sf::Opens),
            (" .py ", Fc::Opens, Sf::Opens),
            ("{.x}", Fc::Opens, Sf::Opens),
            ("{.x title=\"A b\" y=1}", Fc::Opens, Sf::Opens),
            // Its braces may not balance.
            ("{.x}}", Fc::MayOpen, Sf::Opens),
            // Only SuperFences takes a list after a language, or spaces
            // after a list.
            ("py {.x}", Fc::NotAFence, Sf::Opens),
            ("{.x} ", Fc::NotAFence, Sf::Opens),
            ("py{.x}", Fc::NotAFence, Sf::MayOpen),
            ("py title=\"A = 'b'\"", Fc::NotAFence, Sf::Options),
            (
                "title='a' linenums=\"1 2\"\thl_lines=\"1 3-4\"",
                Fc::NotAFence,
                Sf::Options,
            ),
            ("py hl_lines=\"1\"", Fc::Opens, Sf::Options),
            ("py title=\"a\" title_mode=\"html\"", Fc::NotAFence, Sf::Options),
            // A list with an option that lacks its value.
            ("{.py linenums=\"1\" hl_lines='1 2'}", Fc::Opens, Sf::Opens),
            ("{.py linenums=1}", Fc::Opens, Sf::Opens),
            ("{.py linenums}", Fc::Opens, Sf::MayOpen),
            ("{.py linenums=}", Fc::Opens, Sf::MayOpen),
            ("{.py linenums=\t}", Fc::Opens, Sf::MayOpen),
            ("{.py linenums=\"1\" linenums}", Fc::Opens, Sf::MayOpen),
            ("{hl_lines .py}", Fc::Opens, Sf::MayOpen),
            ("{hl_lines= .py}", Fc::Opens, Sf::MayOpen),
            ("py {hl_lines==\"1\"}", Fc::NotAFence, Sf::MayOpen),
            // Values and options SuperFences does not know.
            ("py hl_lines=\"a\"", Fc::Opens, Sf::MayOpen),
            ("py hl_lines=\"1-\"", Fc::Opens, Sf::MayOpen),
            ("py hl_lines=\" 1\"", Fc::Opens, Sf::MayOpen),
            ("py hl_lines=\"1 \"", Fc::Opens, Sf::MayOpen),
            ("py hl_lines=\"\"", Fc::Opens, Sf::MayOpen),
            ("py linenums=\"x\"", Fc::NotAFence, Sf::MayOpen),
            ("py title", Fc::NotAFence, Sf::MayOpen),
            ("py title=a", Fc::NotAFence, Sf::MayOpen),
            ("py title=\"a", Fc::NotAFence, Sf::MayOpen),
            ("py title=\"a\"b", Fc::NotAFence, Sf::MayOpen),
            ("py title=\"a\"linenums=\"1\"", Fc::NotAFence, Sf::MayOpen),
            ("py title=\"a\" exec=\"on\"", Fc::NotAFence, Sf::MayOpen),
            // A language may have letters of any script.
            ("\u{e9}", Fc::MayOpen, Sf::MayOpen),
            ("\u{65e5}\u{672c} hl_lines=\"1\"", Fc::MayOpen, Sf::MayOpen),
            ("x\u{b2} hl_lines=\"1", Fc::Unbounded, Sf::MayOpen),
            ("\u{e9}hl_lines=\"1", Fc::Unbounded, Sf::MayOpen),
            ("p\u{e9}y title=\"a\"", Fc::NotAFence, Sf::MayOpen),
        ] {
            assert_eq!(fc_info(info), fenced_code, "{info:?}");
            assert_eq!(sf_info(info), super_fences, "{info:?}");
        }
        // Python reads no number beyond a limit a site can lower to 640
        // digits, and SuperFences drops the block then.
        for (digits, listed, plain) in [(640, Sf::Opens, Sf::Options), (641, Sf::MayOpen, Sf::MayOpen)] {
            let number = "1".repeat(digits);
            for option in ["hl_lines", "linenums"] {
                let info = format!("{{.py {option}=\"{number}\"}}");
                assert_eq!(sf_info(&info), listed, "{option}, {digits} digits");
                let info = format!("py {option}=\"{number}\"");
                assert_eq!(sf_info(&info), plain, "{option}, {digits} digits");
            }
        }
    }

    #[test]
    fn prose_starts_are_an_allowlist() {
        for prose in [
            "word",
            "Élan",
            "日本",
            "12 apples",
            "1.5 litres",
            "\"q\"",
            "(a)",
            "`x`",
            "*a*",
            "**b**",
        ] {
            assert!(starts_prose(prose), "{prose}");
        }
        for block in [
            "", "1. item", "1) item", "1.", "- item", "+ x", "* x", "***", "^", "{: .a}", ": def", "[x]: y", "|a|",
            "#h", "<div>", "```", "~~~", "=", "---", "$x$", "\\x", "!x",
        ] {
            assert!(!starts_prose(block), "{block}");
        }
    }

    #[test]
    fn arithmatex_spans_match_the_renderer() {
        // Spans recorded from `pymdownx.arithmatex` for each text.
        for (text, spans) in [
            ("Let $x_{i}$ be one.", &[(4, 11)][..]),
            ("$a$ and $b$", &[(0, 3), (8, 11)]),
            ("See $$x${.a}$ one.", &[(5, 8)]),
            ("A \\(x$\\)*b*{.x}$ one.", &[(2, 8)]),
            ("Use \\(x$y\\) and $5! Then $10", &[(4, 11)]),
            ("a $ b$ c$d$", &[(8, 11)]),
            ("$x $y$", &[(3, 6)]),
            ("\\\\(a\\) \\\\\\(b\\)", &[(9, 14)]),
            ("\\(a \\) b\\)", &[(0, 6)]),
            ("$a\\$b$", &[(0, 6)]),
            ("x $\u{a0}y$ z$w$", &[(9, 12)]),
            ("$\u{e9}$ and $\u{a0}$", &[(0, 4)]),
            ("a $\u{1c}x$ b$y\u{1c}$ c$z$", &[(14, 17)]),
            // A failed opener resumes the scan one opener past itself.
            ("$a \\(x\\) $", &[(3, 8)]),
            ("\\(a $b$", &[(4, 7)]),
            // Every `\(` inside an unclosed one fails with it.
            ("\\(a \\(b", &[]),
            ("\\(a \\(b $c$ d", &[(8, 11)]),
            ("\\(\\(\\(x $y_{i}$ z", &[(8, 15)]),
            ("\\(a \\(b\\) c", &[(0, 9)]),
            ("a \\(x\\) \\(y \\(z\\) w", &[(2, 7), (8, 17)]),
            ("\\(\\) \\(x\\)", &[(5, 10)]),
        ] {
            let spans: Vec<_> = spans.iter().map(|&(start, end)| start..end).collect();
            assert_eq!(arithmatex_spans(text).unwrap(), spans, "{text:?}");
        }
        assert_eq!(arithmatex_spans("Use $a\nb$ here."), None);
    }

    #[test]
    fn a_kramdown_list_across_lines_keeps_the_gaps_of_its_block() {
        let kramdown = MarkdownFlavor::Kramdown;
        for list in [
            "{.a\n.b}",
            "> {.a\n> .b}",
            "- {k='x \\\n  y'}",
            "{k='x  \n    y'}",
            "{a=\"{b='\" .c}\n.d'}",
        ] {
            let text = format!("One {list} two. Three");
            assert!(!check(&text, kramdown, "two. Three", "two.\nThree"), "{list:?}");
            let governed = format!("One two. Three {list}\n{{: .x}}");
            assert!(!check(&governed, kramdown, "two. Three", "two.\nThree"), "{list:?}");
        }
        // Every line of this body starts like prose, so only its list keeps
        // the edge line from governing it.
        let edge = "One two. Three {k='x\ny'}\n{: .x}";
        assert!(!check(edge, kramdown, "two. Three", "two.\nThree"));
        let edge = "One two. Three {k='x y'}\nfour\n{: .x}";
        assert!(check(edge, kramdown, "two. Three", "two.\nThree"));
        // Python-Markdown reads no list from a brace in a code span.
        let span = "Use `{k='` one. Two\nx'} three.";
        assert!(!check(span, kramdown, "one. Two", "one.\nTwo"));
        assert!(check(span, MarkdownFlavor::MkDocs, "one. Two", "one.\nTwo"));
        for text in [
            "One {.a .b} two. Three\nfour",
            "One {a\nb} two. Three",
            "One {.a\n\n.b} two. Three",
        ] {
            assert!(check(text, kramdown, "two. Three", "two.\nThree"), "{text:?}");
        }
    }

    #[test]
    fn a_block_with_a_candidate_keeps_its_gaps() {
        let doc = "See [x](y){title=\"A! B\"} now. Then more.\n";
        assert!(!check(doc, MarkdownFlavor::MkDocs, "now. Then", "now.\nThen"));
        // The same edit without a candidate is not guarded at all.
        let doc = "See [x](y) now. Then more.\n";
        assert!(check(doc, MarkdownFlavor::MkDocs, "now. Then", "now.\nThen"));
    }

    #[test]
    fn single_line_code_spans_exclude_their_braces() {
        let doc = "Set `{a}` first. Then `{b}` next.\n";
        assert!(check(doc, MarkdownFlavor::MkDocs, "first. Then", "first.\nThen"));
        // kramdown pairs backticks too differently to trust a span there.
        assert!(!check(
            "Set `{: a}` first. Then go.\n",
            MarkdownFlavor::Kramdown,
            "first. Then",
            "first.\nThen"
        ));
        // A backtick that is not a delimiter of a one-line span voids the
        // exclusion for the block.
        let doc = "Go <i t=\"`\">x</i>`{.a}` now. Next } one.\n";
        assert!(!check(doc, MarkdownFlavor::MkDocs, "now. Next", "now.\nNext"));
        let doc = "Text `open\n{: .a}\nclose` more. Next one.\n";
        assert!(!check(doc, MarkdownFlavor::Kramdown, "more. Next", "more.\nNext"));
    }

    #[test]
    fn a_governed_body_may_break_and_join_but_not_touch_its_edge() {
        let doc = "Text one. Text two.\n{: .warning }\n";
        assert!(check(doc, MarkdownFlavor::Kramdown, "one. Text", "one.\nText"));
        assert!(!check(doc, MarkdownFlavor::Kramdown, "two.\n{", "two. {"));
        let doc = "{: .warning }\nOne. Two.\n";
        assert!(check(doc, MarkdownFlavor::Kramdown, "One. Two.", "One.\nTwo."));
        assert!(!check(doc, MarkdownFlavor::Kramdown, "}\nOne", "} One"));
        let doc = "> Para one. Two.\n> { .card }\n";
        assert!(check(doc, MarkdownFlavor::MkDocs, "one. Two", "one.\n> Two"));
        assert!(!check(doc, MarkdownFlavor::MkDocs, "one. Two", "one.\nTwo"));
        // A new line may not open a block construct.
        let doc = "Text one. 1. Two.\n{: .warning }\n";
        assert!(!check(doc, MarkdownFlavor::Kramdown, "one. 1.", "one.\n1."));
        let doc = "Text one ^\n{: .a}\n";
        assert!(!check(doc, MarkdownFlavor::Kramdown, "one ^", "one\n^"));
    }

    #[test]
    fn a_body_that_could_be_a_construct_freezes_the_block() {
        let doc = "one\n^\n{: .a}\n";
        assert!(!check(doc, MarkdownFlavor::Kramdown, "one\n^", "one ^"));
        let doc = "Intro text\n^\nmore\n{: .a}\n";
        assert!(!check(doc, MarkdownFlavor::Kramdown, "text\n^", "text ^"));
        let doc = "Term\n: Def one. Two.\n{: .a}\n";
        assert!(!check(doc, MarkdownFlavor::Kramdown, "one. Two", "one.\nTwo"));
    }

    #[test]
    fn kramdown_lists_reach_their_closer() {
        // An escaped closer: the list runs on into the next block.
        let doc = "{: title=\"Start\\}\n\nHello! Then go.\"}\n\nBody.\n";
        assert!(!check(doc, MarkdownFlavor::Kramdown, "Hello! Then", "Hello!\nThen"));
        // An edge group whose closer is escaped is not closed on its line.
        let doc = "{: title=\"Start\\}  \nHello! Then go.\"}  \nBody.\n";
        assert!(!check(doc, MarkdownFlavor::Kramdown, "Hello! Then", "Hello!\nThen"));
        // An extension runs to the last end tag, past an inner one.
        let doc = "{::nomarkdown}\n\n{:/comment}\n\n<a title=\"Hello!\nThen go\">here</a>.\n\n{:/nomarkdown}\n";
        assert!(!check(doc, MarkdownFlavor::Kramdown, "Hello!\nThen", "Hello! Then"));
        // After the last closer the document is free again.
        let doc = "{::comment}\nx\n{:/comment}\n\nOne. Two.\n";
        assert!(check(doc, MarkdownFlavor::Kramdown, "One. Two.", "One.\nTwo."));
    }

    #[test]
    fn edits_sharing_a_guarded_gap_conflict() {
        let doc = " one.  ^\n{: .a}\n";
        let (ctx, guard) = guard(doc, MarkdownFlavor::Kramdown);
        let first = Fix::new(5..6, "\n".to_string());
        let second = Fix::new(6..7, String::new());
        let conflicts = guard.conflicts(ctx.content, [&first, &second].into_iter());
        assert_eq!(conflicts, HashSet::from([5, 6]));
    }

    #[test]
    fn edits_beside_a_frozen_block_do_not_conflict() {
        // Each edit changes only its own paragraph, and the frozen block one
        // line further on is reached by neither.
        let doc = "One. Two.\n\nThree. Four.\n\nSee {.a} here.\n";
        let (ctx, guard) = guard(doc, MarkdownFlavor::MkDocs);
        let first = Fix::new(0..9, "One.\nTwo.".to_string());
        let second = Fix::new(11..23, "Three.\nFour.".to_string());
        assert!(guard.preserves(doc, first.range.clone(), &first.replacement));
        assert!(guard.preserves(doc, second.range.clone(), &second.replacement));
        assert!(guard.conflicts(ctx.content, [&first, &second].into_iter()).is_empty());
    }

    /// Build the guard and check one edit per `unit`, best of five runs.
    fn time_edits(flavor: MarkdownFlavor, unit: &str, count: usize, from: &str, to: &str, kept: bool) -> f64 {
        let doc = unit.repeat(count);
        let ctx = LintContext::new(&doc, flavor, None);
        let edits: Vec<_> = doc.match_indices(from).map(|(at, _)| at..at + from.len()).collect();
        assert_eq!(edits.len(), count);
        (0..5)
            .map(|_| {
                let start = std::time::Instant::now();
                let guard = AttrGuard::new(&ctx, Dialect::of(flavor, DollarMath::Pandoc).unwrap());
                for range in &edits {
                    assert_eq!(guard.preserves(&doc, range.clone(), to), kept);
                }
                start.elapsed().as_secs_f64()
            })
            .fold(f64::INFINITY, f64::min)
    }

    fn assert_linear(name: &str, time: impl Fn(usize) -> f64) {
        let (short, long) = (time(1_000), time(8_000));
        let ratio = long / short;
        println!("{name}: {short:.4}s for 1000, {long:.4}s for 8000 ({ratio:.2}x)");
        assert!(ratio < 20.0, "{name} grows faster than its size: {ratio:.2}x");
    }

    #[test]
    fn disjoint_governed_blocks_linear_complexity() {
        let unit = "Sentence one. Sentence two.\n{: .a}\n\nSpacer.\n\n";
        assert_linear("governed blocks", |n| {
            time_edits(
                MarkdownFlavor::Kramdown,
                unit,
                n,
                "one. Sentence",
                "one.\nSentence",
                true,
            )
        });
    }

    #[test]
    fn edits_in_one_tight_list_linear_complexity() {
        let unit = "- Item {.a} one. Two.\n";
        assert_linear("tight list", |n| {
            time_edits(MarkdownFlavor::MkDocs, unit, n, "one. Two", "one.\n  Two", false)
        });
    }

    #[test]
    fn edits_in_one_kramdown_title_linear_complexity() {
        let time = |n: usize| {
            let doc = format!("{{: title=\"{}\"}}\n", "One. Two.\n".repeat(n));
            let ctx = LintContext::new(&doc, MarkdownFlavor::Kramdown, None);
            let edits: Vec<_> = doc.match_indices("One. Two").map(|(at, _)| at..at + 8).collect();
            (0..5)
                .map(|_| {
                    let start = std::time::Instant::now();
                    let guard = AttrGuard::new(&ctx, Dialect::Kramdown);
                    for range in &edits {
                        assert!(!guard.preserves(&doc, range.clone(), "One.\nTwo"));
                    }
                    start.elapsed().as_secs_f64()
                })
                .fold(f64::INFINITY, f64::min)
        };
        assert_linear("kramdown title", time);
    }

    #[test]
    fn braces_in_one_math_span_linear_complexity() {
        let time = |n: usize| {
            let doc = format!("Use ${}x{}$ first. Then go on.\n", "{".repeat(n), "}".repeat(n));
            let ctx = LintContext::new(&doc, MarkdownFlavor::MkDocs, None);
            let edit = doc.find("first. Then").unwrap();
            (0..5)
                .map(|_| {
                    let start = std::time::Instant::now();
                    let guard = AttrGuard::new(&ctx, Dialect::MkDocs { arithmatex: true });
                    assert!(guard.preserves(&doc, edit..edit + 11, "first.\nThen"));
                    start.elapsed().as_secs_f64()
                })
                .fold(f64::INFINITY, f64::min)
        };
        // `memchr` hides a quadratic scan at the usual sizes.
        let (short, long) = (time(20_000), time(160_000));
        let ratio = long / short;
        println!("braces in math: {short:.4}s for 20000, {long:.4}s for 160000 ({ratio:.2}x)");
        assert!(ratio < 20.0, "braces in math grow faster than their count: {ratio:.2}x");
    }

    #[test]
    fn unclosed_round_math_linear_complexity() {
        let time = |n: usize| {
            let doc = format!("Use {}x $y_{{i}}$ first. Then go on.\n", "\\(".repeat(n));
            let ctx = LintContext::new(&doc, MarkdownFlavor::MkDocs, None);
            let edit = doc.find("first. Then").unwrap();
            (0..5)
                .map(|_| {
                    let start = std::time::Instant::now();
                    let guard = AttrGuard::new(&ctx, Dialect::MkDocs { arithmatex: true });
                    assert!(guard.preserves(&doc, edit..edit + 11, "first.\nThen"));
                    start.elapsed().as_secs_f64()
                })
                .fold(f64::INFINITY, f64::min)
        };
        assert_linear("unclosed round math", time);
    }

    #[test]
    fn lists_in_one_kramdown_block_linear_complexity() {
        for unit in ["{k=\"v\"} ", "{b='\" {c=\"' .d} "] {
            assert_linear("lists in one block", |n| {
                let doc = format!("{{b='{}\nOne. Two", unit.repeat(n));
                let ctx = LintContext::new(&doc, MarkdownFlavor::Kramdown, None);
                let edit = doc.find("One. Two").unwrap();
                (0..5)
                    .map(|_| {
                        let start = std::time::Instant::now();
                        let guard = AttrGuard::new(&ctx, Dialect::Kramdown);
                        std::hint::black_box(guard.preserves(&doc, edit..edit + 8, "One.\nTwo"));
                        start.elapsed().as_secs_f64()
                    })
                    .fold(f64::INFINITY, f64::min)
            });
        }
    }

    #[test]
    fn unclosed_kramdown_lists_linear_complexity() {
        let unit = "Text {: .a one. Two.\n\n";
        assert_linear("unclosed lists", |n| {
            time_edits(MarkdownFlavor::Kramdown, unit, n, "one. Two", "one.\nTwo", false)
        });
    }

    #[test]
    fn markdown_elements_linear_complexity() {
        for unit in [
            "<a b ",
            "<a x='<b y=\" ",
            "</p a=\"",
            "<!-- </p> ",
            "<? <![CDATA[ > ",
            "<p markdown>x\n",
            "```\n<p markdown\n```\n-->\n<!--\n",
        ] {
            assert_linear(unit, |n| {
                let doc = format!("{} markdown>\n", unit.repeat(n));
                time_elements(&doc)
            });
        }
        assert_linear("names before a gap", |n| {
            time_elements(&format!("{}{} markdown>\n", "<a".repeat(n), " ".repeat(n)))
        });
        assert_linear("fences with one closer", |n| {
            time_elements(&format!("{}~~~\n<p markdown>\n", "~~~{x=1}\n".repeat(n)))
        });
        // Every comment may end at any of the ends after it.
        assert_linear("comments in what may be a fence", |n| {
            time_elements(&format!("~~~{{x=1}}\n{}~~~\n<p markdown>\n", "<!--\n-->\n".repeat(n)))
        });
        assert_linear("end tags of nothing in deep raw HTML", |n| {
            time_elements(&format!("{}{}<p markdown>\n", "<ul>".repeat(n), "</b>".repeat(n)))
        });
        assert_linear("tags after a long indentation", |n| {
            time_elements(&format!("<p markdown>\n{}{}\n", " ".repeat(n), "<a>".repeat(n)))
        });
        assert_linear("scripts in one tag", |n| {
            time_elements(&format!("<p markdown>{}/>\n", "<script ".repeat(n)))
        });
    }

    fn time_elements(doc: &str) -> f64 {
        (0..5)
            .map(|_| {
                let start = std::time::Instant::now();
                std::hint::black_box(markdown_elements(doc));
                start.elapsed().as_secs_f64()
            })
            .fold(f64::INFINITY, f64::min)
    }
}
