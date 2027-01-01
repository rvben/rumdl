/// Rule MD034: No unformatted URLs
///
/// See [docs/md034.md](../../docs/md034.md) for full documentation, configuration, and examples.
use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::rule::{Fix, LintError, LintResult, LintWarning, Rule, RuleCategory, Severity};
use crate::rule_config_serde::RuleConfig;
use crate::utils::range_utils::ColumnCursor;
use crate::utils::regex_cache::{
    EMAIL_PATTERN, URL_IPV6_REGEX, URL_STANDARD_REGEX, URL_WWW_REGEX, URL_WWW_STR, XMPP_URI_REGEX,
};

use crate::filtered_lines::FilteredLinesExt;
use crate::lint_context::LintContext;

/// Configuration for MD034 (No bare URLs)
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, schemars::JsonSchema)]
pub struct MD034Config {
    /// End a bare URL or XMPP URI right before full-width or CJK punctuation
    /// (`、`, `。`, `）` and others) instead of running on through it. Off by
    /// default: the same punctuation can be part of an internationalized URL,
    /// and cutting it there would change where an existing bare link points.
    #[serde(default, rename = "cjk-punctuation", alias = "cjk_punctuation")]
    pub cjk_punctuation: bool,
}

impl RuleConfig for MD034Config {
    const RULE_NAME: &'static str = "MD034";
}

/// Full-width and CJK punctuation that ends a bare URL under `cjk-punctuation`,
/// since CJK prose puts no space after one. `）` is handled in [`cjk_marks`] to
/// keep a balanced `（…）`.
fn is_cjk_url_terminator(c: char) -> bool {
    matches!(
        c,
        '、' | '。' | '，' | '．' | '：' | '；' | '！' | '？' | '」' | '』' | '】' | '〕' | '〉' | '》' | '”'
    )
}

/// A `（`, `）` or terminator in a line. `cut` and `next_stop` index the marks;
/// `marks.len()` stands for "none, the line end".
struct CjkMark {
    pos: usize,
    c: char,
    /// The first mark that cuts a URL starting here: a terminator, or a `）` that
    /// closes no `（` opened at or after this mark.
    cut: usize,
    /// The first mark at or after this one that is not a `（`.
    next_stop: usize,
}

/// The marks of `line` in order, with each one's first cut. Filled from the end:
/// a `（` is closed by the first cut after it if that cut is a `）`, and the URL
/// then runs on to the first cut after that `）`.
fn cjk_marks(line: &str) -> Vec<CjkMark> {
    if line.is_ascii() {
        return Vec::new();
    }
    let mut marks: Vec<CjkMark> = line
        .char_indices()
        .filter(|&(_, c)| c == '（' || c == '）' || is_cjk_url_terminator(c))
        .map(|(pos, c)| CjkMark {
            pos,
            c,
            cut: 0,
            next_stop: 0,
        })
        .collect();
    let n = marks.len();
    for i in (0..n).rev() {
        if marks[i].c != '（' {
            marks[i].cut = i;
            marks[i].next_stop = i;
            continue;
        }
        let cut_from = |j: usize| marks.get(j).map_or(n, |m| m.cut);
        let first = cut_from(i + 1);
        let cut = if marks.get(first).is_some_and(|m| m.c == '）') {
            cut_from(first + 1)
        } else {
            first
        };
        marks[i].cut = cut;
        marks[i].next_stop = marks.get(i + 1).map_or(n, |m| m.next_stop);
    }
    marks
}

/// Byte ranges of the matches of `regex` in `line`, each cut at full-width
/// punctuation. `marks` are the [`cjk_marks`] of `line`. The search resumes at
/// the cut, so a URL right after it is found.
///
/// A match runs to the next whitespace, so a search over the whole line would
/// reread the rest of it for every URL. Each search is instead cut off right
/// after a mark, which keeps the leftmost start and ends the match at the cut-off
/// if it ran past it: the patterns have no anchors, `\b` or look-around, every
/// required part of them is ASCII, and a mark (never whitespace) is accepted by
/// every repetition it can fall in, after which the rest of the pattern is
/// optional.
///
/// The first search finds the start, cut off after the next `）` or terminator.
/// If a `（` inside the URL keeps that `）` from cutting, a second search from the
/// start is cut off after the URL's own cut. For an exempt scheme, the
/// caller bounds the search at the next distinct URI or the line end.
fn cut_url_matches<'a>(
    regex: &'a Regex,
    line: &'a str,
    marks: &'a [CjkMark],
    mut uncut_limit: impl FnMut(usize) -> Option<usize> + 'a,
) -> impl Iterator<Item = (usize, usize)> + 'a {
    let mut mark = 0; // the first mark at or after the last position looked up
    let mut pos = 0;
    std::iter::from_fn(move || {
        let mut first_mark_from = |at: usize| {
            while marks.get(mark).is_some_and(|m| m.pos < at) {
                mark += 1;
            }
            mark
        };
        let end_of = |i: usize| marks.get(i).map_or(line.len(), |m| m.pos + m.c.len_utf8());
        loop {
            let stop = marks.get(first_mark_from(pos)).map_or(marks.len(), |m| m.next_stop);
            let search_end = end_of(stop);
            let Some(mat) = regex.find_at(&line[..search_end], pos) else {
                if search_end == line.len() {
                    return None;
                }
                // Nothing starts before the mark; continue after it.
                pos = search_end;
                continue;
            };
            let start = mat.start();
            if let Some(limit) = uncut_limit(start) {
                let Some(whole) = regex.find_at(&line[..limit], start).filter(|m| m.start() == start) else {
                    pos = limit;
                    continue;
                };
                pos = whole.end();
                return Some((start, pos));
            }
            let cut = marks.get(first_mark_from(start)).map_or(marks.len(), |m| m.cut);
            let cut_end = end_of(cut);
            let match_end = if cut_end == search_end {
                mat.end()
            } else {
                // `mat` is also a match in this longer haystack and nothing
                // starts between `pos` and `start`, so this finds `start` again.
                regex
                    .find_at(&line[..cut_end], start)
                    .expect("a match found in a prefix of the haystack")
                    .end()
            };
            let end = match_end.min(marks.get(cut).map_or(line.len(), |m| m.pos));
            // Every URL pattern starts with an ASCII prefix (`https://`, `www.`),
            // so a cut never empties a match.
            debug_assert!(end > start, "empty URL cut at {start} in {line:?}");
            pos = end;
            return Some((start, end));
        }
    })
}

/// Either plain regex matches or matches cut at full-width punctuation, without
/// boxing or a per-item check of which one is in use.
enum UrlMatches<W, C> {
    Whole(W),
    Cut(C),
}

impl<W: Iterator<Item = (usize, usize)>, C: Iterator<Item = (usize, usize)>> Iterator for UrlMatches<W, C> {
    type Item = (usize, usize);

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        match self {
            Self::Whole(matches) => matches.next(),
            Self::Cut(matches) => matches.next(),
        }
    }
}

/// Byte ranges of the matches of `regex` in `line`. With `cjk-punctuation` on,
/// `marks` holds the line's [`cjk_marks`] and each match is cut at them; `None`
/// is the plain regex search.
fn url_matches<'a>(
    regex: &'a Regex,
    line: &'a str,
    marks: Option<&'a [CjkMark]>,
) -> impl Iterator<Item = (usize, usize)> + 'a {
    url_matches_with_cut_policy(regex, line, marks, |_| None)
}

fn url_matches_with_cut_policy<'a>(
    regex: &'a Regex,
    line: &'a str,
    marks: Option<&'a [CjkMark]>,
    uncut_limit: impl FnMut(usize) -> Option<usize> + 'a,
) -> impl Iterator<Item = (usize, usize)> + 'a {
    match marks {
        None => UrlMatches::Whole(regex.find_iter(line).map(|mat| (mat.start(), mat.end()))),
        Some(marks) => UrlMatches::Cut(cut_url_matches(regex, line, marks, uncut_limit)),
    }
}

// Literal prefixes are necessary for every match of their pattern. Skip
// irrelevant engines while preserving independent cursors and overlap ordering.
fn collect_urls(line: &str, marks: Option<&[CjkMark]>, found: &mut Vec<(usize, usize)>) {
    found.clear();
    if line.contains("://[") {
        // First, find IPv6 URLs (they need special handling)
        found.extend(url_matches(&URL_IPV6_REGEX, line, marks));
    }
    if line.contains("://") {
        // Then find regular URLs
        for (start, end) in url_matches(&URL_STANDARD_REGEX, line, marks) {
            let url_str = &line[start..end];

            // Skip if it's an IPv6 URL (already handled)
            if url_str.contains("://[") {
                continue;
            }

            // Skip malformed IPv6-like URLs
            // Check for IPv6-like patterns that are malformed
            if let Some(host_start) = url_str.find("://") {
                let after_protocol = &url_str[host_start + 3..];
                // If it looks like IPv6 (has :: or multiple :) but no brackets, skip if followed by ]
                if after_protocol.contains("::") || after_protocol.chars().filter(|&c| c == ':').count() > 1 {
                    // Check if the next byte after our match is ] (ASCII, so byte check is safe)
                    if line.as_bytes().get(end) == Some(&b']') {
                        // This is likely a malformed IPv6 URL like "https://::1]:8080"
                        continue;
                    }
                }
            }

            found.push((start, end));
        }
    }
    if line.contains("www.") {
        // Find www URLs without protocol (e.g., www.example.com)
        for (start_pos, end_pos) in url_matches(&URL_WWW_REGEX, line, marks) {
            // Skip if preceded by / or @ (likely part of a full URL)
            if start_pos > 0 {
                let prev_char = line.as_bytes().get(start_pos - 1).copied();
                if prev_char == Some(b'/') || prev_char == Some(b'@') {
                    continue;
                }
            }

            // Skip if inside angle brackets (autolink syntax like <www.example.com>)
            if start_pos > 0 && end_pos < line.len() {
                let prev_char = line.as_bytes().get(start_pos - 1).copied();
                let next_char = line.as_bytes().get(end_pos).copied();
                if prev_char == Some(b'<') && next_char == Some(b'>') {
                    continue;
                }
            }

            found.push((start_pos, end_pos));
        }
    }
    if line.contains("xmpp:") {
        // Find XMPP URIs (GFM extended autolinks: xmpp:user@domain/resource)
        for (start_pos, end_pos) in url_matches(&XMPP_URI_REGEX, line, marks) {
            // Skip if inside angle brackets (already properly formatted: <xmpp:user@domain>)
            if start_pos > 0 && end_pos < line.len() {
                let prev_char = line.as_bytes().get(start_pos - 1).copied();
                let next_char = line.as_bytes().get(end_pos).copied();
                if prev_char == Some(b'<') && next_char == Some(b'>') {
                    continue;
                }
            }

            found.push((start_pos, end_pos));
        }
    }
    // Different patterns can match parts of the same URL, such as a WWW URL
    // in a query or an HTTP URL in an XMPP resource. Keep the outermost match
    // so diagnostics describe one link and fixes never overlap. Sorting by
    // start, then longest first, lets us discard nested matches in one pass.
    found.sort_by_key(|&(start, end)| (start, std::cmp::Reverse(end)));
    let mut previous_end = 0;
    found.retain(|&(start, end)| {
        if start < previous_end {
            false
        } else {
            previous_end = end;
            true
        }
    });
}

/// Naive reference for [`url_matches`]. Off, a plain search. On, it searches
/// the whole rest of the line after every cut and cuts with a separate char
/// loop. Quadratic, test only.
#[cfg(test)]
fn naive_url_matches(regex: &Regex, line: &str, cjk_punctuation: bool) -> Vec<(usize, usize)> {
    let mut ranges = Vec::new();
    let mut pos = 0;
    while let Some(mat) = regex.find_at(line, pos) {
        let mut end = mat.end();
        if cjk_punctuation {
            let mut open = 0;
            for (idx, c) in mat.as_str().char_indices() {
                if c == '（' {
                    open += 1;
                } else if c == '）' && open > 0 {
                    open -= 1;
                } else if "、。，．：；！？」』）】〕〉》”".contains(c) {
                    end = mat.start() + idx;
                    break;
                }
            }
        }
        ranges.push((mat.start(), end));
        pos = end.max(mat.start() + 1);
    }
    ranges
}

#[cfg(test)]
fn collect_urls_legacy(line: &str, cjk_punctuation: bool, found: &mut Vec<(usize, usize)>) {
    // First, find IPv6 URLs (they need special handling)
    found.extend(naive_url_matches(&URL_IPV6_REGEX, line, cjk_punctuation));

    // Then find regular URLs
    for (start, end) in naive_url_matches(&URL_STANDARD_REGEX, line, cjk_punctuation) {
        let url_str = &line[start..end];

        // Skip if it's an IPv6 URL (already handled)
        if url_str.contains("://[") {
            continue;
        }

        // Skip malformed IPv6-like URLs
        // Check for IPv6-like patterns that are malformed
        if let Some(host_start) = url_str.find("://") {
            let after_protocol = &url_str[host_start + 3..];
            // If it looks like IPv6 (has :: or multiple :) but no brackets, skip if followed by ]
            if after_protocol.contains("::") || after_protocol.chars().filter(|&c| c == ':').count() > 1 {
                // Check if the next byte after our match is ] (ASCII, so byte check is safe)
                if line.as_bytes().get(end) == Some(&b']') {
                    // This is likely a malformed IPv6 URL like "https://::1]:8080"
                    continue;
                }
            }
        }

        found.push((start, end));
    }

    // Find www URLs without protocol (e.g., www.example.com)
    for (start_pos, end_pos) in naive_url_matches(&URL_WWW_REGEX, line, cjk_punctuation) {
        // Skip if preceded by / or @ (likely part of a full URL)
        if start_pos > 0 {
            let prev_char = line.as_bytes().get(start_pos - 1).copied();
            if prev_char == Some(b'/') || prev_char == Some(b'@') {
                continue;
            }
        }

        // Skip if inside angle brackets (autolink syntax like <www.example.com>)
        if start_pos > 0 && end_pos < line.len() {
            let prev_char = line.as_bytes().get(start_pos - 1).copied();
            let next_char = line.as_bytes().get(end_pos).copied();
            if prev_char == Some(b'<') && next_char == Some(b'>') {
                continue;
            }
        }

        found.push((start_pos, end_pos));
    }

    // Find XMPP URIs (GFM extended autolinks: xmpp:user@domain/resource)
    for (start_pos, end_pos) in naive_url_matches(&XMPP_URI_REGEX, line, cjk_punctuation) {
        // Skip if inside angle brackets (already properly formatted: <xmpp:user@domain>)
        if start_pos > 0 && end_pos < line.len() {
            let prev_char = line.as_bytes().get(start_pos - 1).copied();
            let next_char = line.as_bytes().get(end_pos).copied();
            if prev_char == Some(b'<') && next_char == Some(b'>') {
                continue;
            }
        }

        found.push((start_pos, end_pos));
    }

    // Different patterns can match parts of the same URL, such as a WWW URL
    // in a query or an HTTP URL in an XMPP resource. Keep the outermost match
    // so diagnostics describe one link and fixes never overlap. Sorting by
    // start, then longest first, lets us discard nested matches in one pass.
    found.sort_by_key(|&(start, end)| (start, std::cmp::Reverse(end)));
    let mut previous_end = 0;
    found.retain(|&(start, end)| {
        if start < previous_end {
            false
        } else {
            previous_end = end;
            true
        }
    });
}

// MD034-specific pre-compiled regex patterns for markdown constructs
static MARKDOWN_LINK_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"\[(?:[^\[\]]|\[[^\]]*\])*\]\(([^)\s]+)(?:\s+(?:\"[^\"]*\"|\'[^\']*\'))?\)"#).unwrap()
});
static MARKDOWN_EMPTY_LINK_REGEX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"\[(?:[^\[\]]|\[[^\]]*\])*\]\(\)"#).unwrap());
static MARKDOWN_EMPTY_REF_REGEX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"\[(?:[^\[\]]|\[[^\]]*\])*\]\[\]"#).unwrap());
static ANGLE_LINK_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"<((?:https?|ftps?)://(?:\[[0-9a-fA-F:]+(?:%[a-zA-Z0-9]+)?\]|[^>]+)|xmpp:[^>]+|[^@\s]+@[^@\s]+\.[^@\s>]+)>"#,
    )
    .unwrap()
});
static ANGLE_WWW_LINK_REGEX: LazyLock<Regex> = LazyLock::new(|| Regex::new(&format!("<{URL_WWW_STR}>")).unwrap());
static BADGE_LINK_LINE_REGEX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"^\s*\[!\[[^\]]*\]\([^)]*\)\]\([^)]*\)\s*$"#).unwrap());
static MARKDOWN_IMAGE_REGEX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"!\s*\[([^\]]*)\]\s*\(([^)\s]+)(?:\s+(?:\"[^\"]*\"|\'[^\']*\'))?\)"#).unwrap());
static SHORTCUT_REF_REGEX: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"\[([^\[\]]+)\]"#).unwrap());
// These URIs need not be linted as URLs, but their components must not be
// independently rewritten as email addresses. Use the same text delimiters as
// the URL patterns; balanced parentheses and IPv6 brackets are handled below.
static SCHEMED_URI_REGEX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"[a-zA-Z][a-zA-Z0-9+.-]*://[^\s<>\\'\"`]+"#).unwrap());

/// Characters that are active inside a Markdown link text and must be escaped so
/// the text renders as the literal URL.
///
/// `{` and `}` are the MDX-specific members and the ones that matter most: an
/// unescaped `{b}` is evaluated as a JSX expression instead of shown, and a lone
/// brace is a hard MDX compile error, so omitting them would let the fix turn a
/// building document into one that no longer compiles. `*` and `&` are the other
/// two verified against the `@mdx-js/mdx` compiler: a `*` pair renders as emphasis
/// and `&amp;` decodes to `&`.
///
/// The remainder are escaped to keep the helper total rather than because a URL can
/// reach them today. ``< > [ ] \ ` `` all terminate the match in `URL_STANDARD_STR`
/// and `EMAIL_PATTERN`, so they cannot appear in captured text; `_` and `~` can, and
/// are inert under CommonMark alone but active under `remark-gfm`. Escaping is
/// always safe here (an escaped punctuation character renders as itself), so the
/// superset costs nothing and survives those patterns widening.
const MDX_LINK_TEXT_ESCAPES: [char; 12] = ['\\', '`', '*', '_', '{', '}', '[', ']', '<', '>', '~', '&'];

/// Escape a URL or email so it renders literally as the text of a Markdown link.
fn escape_mdx_link_text(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for ch in text.chars() {
        if MDX_LINK_TEXT_ESCAPES.contains(&ch) {
            escaped.push('\\');
        }
        escaped.push(ch);
    }
    escaped
}

/// Whether every parenthesis in the URL is matched.
///
/// A bare link destination may only contain balanced parentheses; an unmatched
/// `(` makes CommonMark reject the link entirely and emit no anchor at all.
fn has_balanced_parens(url: &str) -> bool {
    let mut depth: i32 = 0;
    for ch in url.chars() {
        match ch {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth < 0 {
                    return false;
                }
            }
            _ => {}
        }
    }
    depth == 0
}

/// Build the replacement for a bare URL or email under a JSX-carrying flavor.
///
/// `<` opens JSX in MDX, so the autolink form `<https://example.com>` is a parse
/// error and the "fixed" document stops compiling. The link form is what MDX's own
/// error message recommends and it renders identically to the autolink it replaces.
///
/// `trim_trailing_punctuation` already removes unmatched closing parens, so only
/// unmatched openers reach the destination here; those go in angle brackets, which
/// carry no balancing requirement. No URL this rule captures can contain `<`, `>`
/// or whitespace, so that wrapping is always safe.
fn jsx_safe_link(text: &str, destination: &str) -> String {
    let escaped = escape_mdx_link_text(text);
    if has_balanced_parens(destination) {
        format!("[{escaped}]({destination})")
    } else {
        format!("[{escaped}](<{destination}>)")
    }
}

/// What the source text immediately before a span would bind to if the span became a
/// `[text](destination)` link.
///
/// A link is self-contained only in isolation: its opening `[` binds leftwards. The
/// autolink form opens with `<` and binds to nothing, so both hazards below belong to
/// the link form alone and have to be handled where it is emitted.
enum LinkPrefix {
    /// Nothing before the span can bind to a `[`.
    Free,
    /// An active `!`, which would read the emitted link as an image instead.
    ActiveBang,
    /// An active `]`, which would read the emitted link text as that span's reference
    /// label, resolving the anchor against an unrelated definition and leaving the
    /// real destination behind as literal text.
    ActiveCloseBracket,
}

/// Classify the character immediately before `start` in `line`.
fn classify_link_prefix(line: &str, start: usize) -> LinkPrefix {
    let before = &line[..start];
    let Some(last) = before.chars().next_back() else {
        return LinkPrefix::Free;
    };
    if last != '!' && last != ']' {
        return LinkPrefix::Free;
    }

    // An odd run of backslashes escapes the character, leaving it literal text that
    // binds to nothing. An even run escapes only itself, so the character stays active.
    let preceding = &before[..before.len() - last.len_utf8()];
    if preceding.bytes().rev().take_while(|&b| b == b'\\').count() % 2 == 1 {
        return LinkPrefix::Free;
    }

    if last == '!' {
        LinkPrefix::ActiveBang
    } else {
        LinkPrefix::ActiveCloseBracket
    }
}

/// Build the JSX-flavor fix for the span at `start`, guarded against what precedes it.
///
/// Returns the byte offset within `line` that the replacement starts at, which is not
/// always `start`, together with the replacement. `None` means no replacement is safe
/// and the finding is reported without one.
fn jsx_fix(line: &str, start: usize, text: &str, destination: &str) -> Option<(usize, String)> {
    let link = jsx_safe_link(text, destination);
    match classify_link_prefix(line, start) {
        LinkPrefix::Free => Some((start, link)),
        // Absorb the `!` into the replacement and escape it, so it renders as itself
        // rather than opening an image. It is one byte, so the span grows by one.
        LinkPrefix::ActiveBang => Some((start - 1, format!("\\!{link}"))),
        // Escaping the `]` would break the span it closes, and no other spelling of the
        // link avoids the reference-label reading, so leave the text to the author.
        LinkPrefix::ActiveCloseBracket => None,
    }
}

/// Whether the address at `start` is already carrying a URI scheme, as in
/// `mailto:user@example.com`, `xmpp:user@example.com`, or `ssh://user@example.com`.
///
/// `EMAIL_PATTERN` matches only the address part, so a schemed URI presents its tail as a
/// bare email. Wrapping that tail alone would produce `mailto:[user@example.com](...)`,
/// splitting the URI. GFM's autolink extension also declines to link an address whose
/// preceding character is anything but whitespace or one of `*_~(`, so an address behind a
/// scheme is not a link waiting to happen either way.
///
/// The scheme grammar is RFC 3986's: `ALPHA *( ALPHA / DIGIT / "+" / "-" / "." )`.
fn follows_uri_scheme(line: &str, start: usize) -> bool {
    let prefix = &line[..start];
    let Some(before) = prefix.strip_suffix("://").or_else(|| prefix.strip_suffix(':')) else {
        return false;
    };
    let scheme: &str = {
        let tail = before.len() - before.bytes().rev().take_while(|b| is_scheme_byte(*b)).count();
        &before[tail..]
    };
    scheme.bytes().next().is_some_and(|b| b.is_ascii_alphabetic())
}

/// Whether a byte may appear in a URI scheme.
fn is_scheme_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.')
}

/// Stop before a closing Markdown delimiter outside the URI, while preserving
/// balanced path parentheses and bracketed IPv6 hosts.
fn uri_content_end(uri: &str) -> usize {
    let mut parens = 0usize;
    let mut brackets = 0usize;
    for (offset, byte) in uri.bytes().enumerate() {
        match byte {
            b'(' => parens += 1,
            b'[' => brackets += 1,
            b')' if parens == 0 => return offset,
            b']' if brackets == 0 => return offset,
            b')' => parens -= 1,
            b']' => brackets -= 1,
            _ => {}
        }
    }
    uri.len()
}

/// Starts in ascending order, with each end replaced by the largest end seen
/// so far. A predecessor lookup then answers whether *one* original range
/// contains a point or span, even when ranges overlap or nest. Merging ranges
/// would incorrectly accept spans crossing from one construct into another.
#[derive(Default)]
struct ConstructRanges(Vec<(usize, usize)>);

impl ConstructRanges {
    fn clear(&mut self) {
        self.0.clear();
    }

    fn push(&mut self, range: (usize, usize)) {
        self.0.push(range);
    }

    fn index(&mut self) {
        self.0.sort_unstable_by_key(|&(start, _)| start);
        let mut max_end = 0;
        for (_, end) in &mut self.0 {
            max_end = max_end.max(*end);
            *end = max_end;
        }
    }

    fn end_at(&self, start: usize) -> Option<usize> {
        let count = self.0.partition_point(|&(range_start, _)| range_start <= start);
        count.checked_sub(1).map(|index| self.0[index].1)
    }

    fn contains_start(&self, start: usize) -> bool {
        self.end_at(start).is_some_and(|end| start < end)
    }

    fn contains_span(&self, start: usize, end: usize) -> bool {
        self.end_at(start).is_some_and(|range_end| end <= range_end)
    }
}

/// Reusable buffers for check_line to reduce allocations
#[derive(Default)]
struct LineCheckBuffers {
    markdown_link_ranges: ConstructRanges,
    image_ranges: ConstructRanges,
    urls_found: Vec<(usize, usize)>,
    schemed_uri_ranges: Vec<(usize, usize)>,
}

#[derive(Default, Clone)]
pub struct MD034NoBareUrls {
    config: MD034Config,
}

impl MD034NoBareUrls {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn from_config_struct(config: MD034Config) -> Self {
        Self { config }
    }

    /// Construct with `cjk-punctuation` explicitly enabled or disabled.
    pub fn with_cjk_punctuation(cjk_punctuation: bool) -> Self {
        Self::from_config_struct(MD034Config { cjk_punctuation })
    }

    #[inline]
    pub fn should_skip_content(&self, content: &str) -> bool {
        // Protocol URLs require ://. Both email and XMPP require @.
        // Masking templates with ampersands cannot introduce any of these markers.
        !content.contains('@')
            && crate::utils::find_ascii_delimiter(content, "://").is_none()
            && crate::utils::find_ascii_delimiter(content, "www.").is_none()
    }

    /// Remove trailing punctuation that is likely sentence punctuation, not part of the URL
    fn trim_trailing_punctuation<'a>(&self, url: &'a str) -> &'a str {
        let mut trimmed = url;

        // Check for balanced parentheses - if we have unmatched closing parens, they're likely punctuation
        let open_parens = url.chars().filter(|&c| c == '(').count();
        let close_parens = url.chars().filter(|&c| c == ')').count();

        if close_parens > open_parens {
            // Find the last balanced closing paren position
            let mut balance = 0;
            let mut last_balanced_pos = url.len();

            for (byte_idx, c) in url.char_indices() {
                if c == '(' {
                    balance += 1;
                } else if c == ')' {
                    balance -= 1;
                    if balance < 0 {
                        // Found an unmatched closing paren
                        last_balanced_pos = byte_idx;
                        break;
                    }
                }
            }

            trimmed = &trimmed[..last_balanced_pos];
        }

        // GFM's extended autolink rule: trailing `? ! . , : * _ ~` belong to the
        // surrounding prose, not the link, and so does a trailing `;` (GFM drops
        // one only as part of an entity reference, which a bare URL in prose never
        // ends with). That covers sentence punctuation and the
        // closing delimiter of emphasis or strikethrough wrapped around the URL
        // (`_https://x_`). A trailing colon is never a port, which needs digits
        // after it. Interior occurrences stay part of the URL.
        trimmed.trim_end_matches(['.', ',', ';', ':', '!', '?', '*', '_', '~'])
    }

    fn check_line(
        &self,
        line: &str,
        ctx: &LintContext,
        line_number: usize,
        buffers: &mut LineCheckBuffers,
    ) -> Vec<LintWarning> {
        let mut warnings = Vec::new();

        // HTML block contents and MyST comments are not visible Markdown prose.
        if ctx
            .line_info(line_number)
            .is_some_and(|info| info.in_html_block || info.is_myst_structural_line())
        {
            return warnings;
        }

        // Quick check - does this line potentially have a URL or email?
        let has_quick_check = line.contains("://") || line.contains("xmpp:");
        let has_www = line.contains("www.");
        let has_at = line.contains('@');

        if !has_quick_check && !has_at && !has_www {
            return warnings;
        }

        // Clear and reuse buffers instead of allocating new ones
        buffers.markdown_link_ranges.clear();
        buffers.image_ranges.clear();
        buffers.schemed_uri_ranges.clear();

        // Indexed once per line and shared by every pattern below.
        let marks = self.config.cjk_punctuation.then(|| cjk_marks(line));
        let marks = marks.as_deref();

        if has_at && line.contains("://") {
            // Keep protecting address-like components of schemes outside MD034.
            // A hard separator followed by another scheme starts a new URI.
            let mut scheme_breaks = marks
                .into_iter()
                .flatten()
                .filter_map(|mark| {
                    let next = &line[mark.pos + mark.c.len_utf8()..];
                    if !is_cjk_url_terminator(mark.c) || !next.as_bytes().first().is_some_and(u8::is_ascii_alphabetic) {
                        return None;
                    }
                    let scheme_end = next.bytes().position(|b| !is_scheme_byte(b))?;
                    next[scheme_end..].starts_with("://").then_some(mark.pos)
                })
                .peekable();
            let uri_matches = url_matches_with_cut_policy(&SCHEMED_URI_REGEX, line, marks, |start| {
                let uri = &line[start..];
                if ["http://", "https://", "ftp://", "ftps://"]
                    .iter()
                    .any(|prefix| uri.starts_with(prefix))
                {
                    return None;
                }
                while scheme_breaks.peek().is_some_and(|&position| position < start) {
                    scheme_breaks.next();
                }
                Some(scheme_breaks.peek().copied().unwrap_or(line.len()))
            });
            for (start, end) in uri_matches {
                // Do not accept the alphabetic suffix of an invalid scheme
                // starting with a digit, such as `3ssh://`.
                if start > 0 && is_scheme_byte(line.as_bytes()[start - 1]) {
                    continue;
                }
                let uri_end = start + uri_content_end(&line[start..end]);
                buffers.schemed_uri_ranges.push((start, uri_end));
            }
        }

        let has_bracket = line.contains('[');
        let has_angle = line.contains('<');
        let has_bang = line.contains('!');

        if has_bracket {
            for mat in MARKDOWN_LINK_REGEX.find_iter(line) {
                buffers.markdown_link_ranges.push((mat.start(), mat.end()));
            }

            // Also include empty link patterns like [text]() and [text][]
            for mat in MARKDOWN_EMPTY_LINK_REGEX.find_iter(line) {
                buffers.markdown_link_ranges.push((mat.start(), mat.end()));
            }

            for mat in MARKDOWN_EMPTY_REF_REGEX.find_iter(line) {
                buffers.markdown_link_ranges.push((mat.start(), mat.end()));
            }

            // Also exclude shortcut reference links like [URL]
            for mat in SHORTCUT_REF_REGEX.find_iter(line) {
                let end = mat.end();
                let next_non_ws = line[end..].bytes().find(|b| !b.is_ascii_whitespace());
                if next_non_ws == Some(b'(') || next_non_ws == Some(b'[') {
                    continue;
                }
                buffers.markdown_link_ranges.push((mat.start(), mat.end()));
            }

            // Check if this line contains only a badge link (common pattern)
            if has_bang && BADGE_LINK_LINE_REGEX.is_match(line) {
                return warnings;
            }
        }

        if has_angle {
            for mat in ANGLE_LINK_REGEX.find_iter(line) {
                buffers.markdown_link_ranges.push((mat.start(), mat.end()));
            }
            if marks.is_some_and(|marks| !marks.is_empty()) && has_www {
                for mat in ANGLE_WWW_LINK_REGEX.find_iter(line) {
                    buffers.markdown_link_ranges.push((mat.start(), mat.end()));
                }
            }
        }

        // Find all markdown images for exclusion
        if has_bang && has_bracket {
            for mat in MARKDOWN_IMAGE_REGEX.find_iter(line) {
                buffers.image_ranges.push((mat.start(), mat.end()));
            }
        }

        buffers.markdown_link_ranges.index();
        buffers.image_ranges.index();

        // Find bare URLs
        buffers.urls_found.clear();

        collect_urls(line, marks, &mut buffers.urls_found);

        // Process found URLs
        let mut url_columns = ColumnCursor::default();
        for &(start, end) in &buffers.urls_found {
            let url_str = &line[start..end];
            // Check if this URL is inside a markdown link, angle bracket, or image
            // We check if the URL starts within a construct, not if it's entirely contained.
            // This handles cases where URL detection may include trailing characters
            // that extend past the construct boundary (e.g., parentheses).
            let is_inside_construct =
                buffers.markdown_link_ranges.contains_start(start) || buffers.image_ranges.contains_start(start);

            if is_inside_construct {
                continue;
            }

            // Calculate absolute byte position for context-aware checks
            let line_start_byte = ctx.line_start_byte(line_number).unwrap_or(0);
            let absolute_pos = line_start_byte + start;

            if ctx.image_containing(absolute_pos).is_some() {
                continue;
            }

            // Template strings are values, not bare Markdown prose.
            if ctx.is_in_jinja_string(absolute_pos) {
                continue;
            }

            if ctx.overlaps_mdx_inline_code(absolute_pos, line_start_byte + end) {
                continue;
            }

            // Math contains TeX source, not prose that should become an autolink.
            if ctx.is_in_math_span(absolute_pos) {
                continue;
            }

            // Check if URL is inside an HTML tag (handles multiline tags correctly)
            if ctx.is_in_html_tag(absolute_pos) {
                continue;
            }

            // Check if URL is a JSX component attribute value (e.g. `<Card href="..."/>`).
            // These are string props, not bare prose; wrapping them in angle brackets
            // would produce invalid JSX. No-op for non-JSX flavors.
            if ctx.is_in_jsx_component_tag(absolute_pos) {
                continue;
            }

            // Check if we're inside an HTML comment
            if ctx.is_in_html_comment(absolute_pos) || ctx.is_in_mdx_comment(absolute_pos) {
                continue;
            }

            // Check if we're inside a Hugo/Quarto shortcode
            if ctx.is_in_shortcode(absolute_pos) {
                continue;
            }

            // Skip URLs inside Pandoc line blocks (`| text`) or YAML metadata blocks.
            // Both constructs treat their content as literal/structured text where bare
            // URLs are intentional and should not be reformatted.
            if ctx.flavor.is_pandoc_compatible()
                && (ctx.is_in_line_block(absolute_pos) || ctx.is_in_pandoc_metadata(absolute_pos))
            {
                continue;
            }

            // Clean up the URL by removing trailing punctuation
            let trimmed_url = self.trim_trailing_punctuation(url_str);

            // Only report if a URL remains after trimming. A scheme whose host was
            // nothing but punctuation (`https://.`) trims down to the bare scheme.
            if !trimmed_url.is_empty() && !is_scheme_without_host(trimmed_url) {
                let trimmed_len = trimmed_url.len();
                let (start_line, start_col, end_line, end_col) =
                    url_columns.range(line_number, line, start, trimmed_len);

                // For www URLs without protocol, add https:// prefix in the fix
                let destination = if trimmed_url.starts_with("www.") {
                    format!("https://{trimmed_url}")
                } else {
                    trimmed_url.to_string()
                };
                let line_start_byte = ctx.line_start_byte(line_number).unwrap_or(0);
                let span_end = line_start_byte + start + trimmed_len;
                let fix = if ctx.flavor.supports_jsx() {
                    jsx_fix(line, start, trimmed_url, &destination)
                        .map(|(fix_start, replacement)| Fix::new((line_start_byte + fix_start)..span_end, replacement))
                } else {
                    Some(Fix::new(
                        (line_start_byte + start)..span_end,
                        format!("<{destination}>"),
                    ))
                };

                warnings.push(LintWarning {
                    rule_name: Some("MD034".to_string()),
                    line: start_line,
                    column: start_col,
                    end_line,
                    end_column: end_col,
                    message: if ctx.flavor == crate::config::MarkdownFlavor::MDG {
                        format!(
                            "URL without link formatting: '{trimmed_url}' (angle brackets are Gherkin placeholder syntax; use explicit link formatting where appropriate, or disable MD034)"
                        )
                    } else {
                        format!("URL without angle brackets or link formatting: '{trimmed_url}'")
                    },
                    severity: Severity::Warning,
                    fix,
                });
            }
        }

        if !has_at {
            return warnings;
        }

        // Email scanning restarts at the beginning of the line.
        let mut email_columns = ColumnCursor::default();
        for cap in EMAIL_PATTERN.captures_iter(line) {
            if let Some(mat) = cap.get(0) {
                let email = mat.as_str();
                let start = mat.start();
                let end = mat.end();

                // An address within a URL is part of that URL, not another bare
                // link. Reporting it separately would generate overlapping fixes.
                let url_index = buffers.urls_found.partition_point(|&(url_start, _)| url_start <= start);
                if url_index > 0 && end <= buffers.urls_found[url_index - 1].1 {
                    continue;
                }

                // Skip an address that is the tail of a schemed URI (xmpp:, mailto:, ...);
                // the scheme is outside the match, so wrapping the tail would split the URI.
                if follows_uri_scheme(line, start) {
                    continue;
                }

                let uri_index = buffers
                    .schemed_uri_ranges
                    .partition_point(|&(uri_start, _)| uri_start <= start);
                if uri_index > 0 && end <= buffers.schemed_uri_ranges[uri_index - 1].1 {
                    continue;
                }

                // Check if email is inside angle brackets or markdown link
                let is_inside_construct = buffers.markdown_link_ranges.contains_span(start, end);

                if !is_inside_construct {
                    // Calculate absolute byte position for context-aware checks
                    let line_start_byte = ctx.line_start_byte(line_number).unwrap_or(0);
                    let absolute_pos = line_start_byte + start;

                    if ctx.image_containing(absolute_pos).is_some() {
                        continue;
                    }

                    if ctx.is_in_jinja_string(absolute_pos) {
                        continue;
                    }

                    if ctx.overlaps_mdx_inline_code(absolute_pos, line_start_byte + end) {
                        continue;
                    }

                    if ctx.is_in_math_span(absolute_pos) {
                        continue;
                    }

                    // Check if email is inside an HTML tag (handles multiline tags)
                    if ctx.is_in_html_tag(absolute_pos) {
                        continue;
                    }

                    // Check if email is a JSX component attribute value (e.g.
                    // `<Contact email="..."/>`). No-op for non-JSX flavors.
                    if ctx.is_in_jsx_component_tag(absolute_pos) {
                        continue;
                    }

                    // Comments and shortcode arguments are not Markdown prose.
                    if ctx.is_in_html_comment(absolute_pos)
                        || ctx.is_in_mdx_comment(absolute_pos)
                        || ctx.is_in_shortcode(absolute_pos)
                    {
                        continue;
                    }

                    // Skip emails inside Pandoc line blocks or YAML metadata blocks.
                    if ctx.flavor.is_pandoc_compatible()
                        && (ctx.is_in_line_block(absolute_pos) || ctx.is_in_pandoc_metadata(absolute_pos))
                    {
                        continue;
                    }

                    // Check if email is inside a code span (byte offsets handle multi-line spans)
                    let is_in_code_span = ctx.is_code_span_text_byte(absolute_pos);

                    if !is_in_code_span {
                        let email_len = end - start;
                        let (start_line, start_col, end_line, end_col) =
                            email_columns.range(line_number, line, start, email_len);

                        let fix = if ctx.flavor.supports_jsx() {
                            jsx_fix(line, start, email, &format!("mailto:{email}")).map(|(fix_start, replacement)| {
                                Fix::new((line_start_byte + fix_start)..(line_start_byte + end), replacement)
                            })
                        } else {
                            Some(Fix::new(
                                (line_start_byte + start)..(line_start_byte + end),
                                format!("<{email}>"),
                            ))
                        };

                        warnings.push(LintWarning {
                            rule_name: Some("MD034".to_string()),
                            line: start_line,
                            column: start_col,
                            end_line,
                            end_column: end_col,
                            message: if ctx.flavor == crate::config::MarkdownFlavor::MDG {
                                format!(
                                    "Email address without link formatting: '{email}' (angle brackets are Gherkin placeholder syntax; use explicit link formatting where appropriate, or disable MD034)"
                                )
                            } else {
                                format!("Email address without angle brackets or link formatting: '{email}'")
                            },
                            severity: Severity::Warning,
                            fix,
                        });
                    }
                }
            }
        }

        warnings
    }
}

fn sorted_by_position(mut warnings: Vec<LintWarning>) -> Vec<LintWarning> {
    warnings.sort_by_key(|warning| (warning.line, warning.column));
    warnings
}

/// Converts between byte offsets and 1-indexed (line, character column)
/// positions. Queries in ascending order continue from the previous one, so a
/// line holding many URLs has its characters counted once rather than once
/// per URL.
struct PositionCursor<'a> {
    ctx: &'a LintContext<'a>,
    line: usize,
    byte: usize,
    column: usize,
}

impl<'a> PositionCursor<'a> {
    fn new(ctx: &'a LintContext<'a>) -> Self {
        Self {
            ctx,
            line: 0,
            byte: 0,
            column: 1,
        }
    }

    /// Continue on `line` from the last position when `byte` lies at or after
    /// it, otherwise start again at the line's first byte.
    fn seek(&mut self, line: usize, line_start: usize, byte: usize) {
        if line != self.line || byte < self.byte {
            self.line = line;
            self.byte = line_start;
            self.column = 1;
        }
    }

    /// The byte offset of a column, clamped to the end of the line's content,
    /// as [`LintContext::line_column_byte_range`] gives it.
    fn byte_at(&mut self, line: usize, column: usize) -> usize {
        let content = self.ctx.line_content_byte_range(line);
        // A position on the line ending lies past the content, where columns
        // are clamped, so counting starts again from the line's first byte.
        if line != self.line || column < self.column || self.byte > content.end {
            self.seek(line, content.start, content.start);
        }
        for c in self.ctx.content[self.byte..content.end].chars() {
            if self.column >= column {
                break;
            }
            self.byte += c.len_utf8();
            self.column += 1;
        }
        self.byte
    }

    /// The line and column of a byte offset, as
    /// [`LintContext::offset_to_line_col`] gives them.
    fn position_of(&mut self, offset: usize) -> (usize, usize) {
        let line = self.ctx.line_number_at_offset(offset);
        let line_start = self.ctx.line_start_byte(line).unwrap_or(0);
        self.seek(line, line_start, offset);
        self.column += self.ctx.content[self.byte..offset].chars().count();
        self.byte = offset;
        (line, self.column)
    }
}

impl MD034NoBareUrls {
    /// The line checker excludes both kinds of link before consulting parser
    /// facts. Their delimiters cannot split a scheme, www. prefix or email,
    /// so only the gaps can contain a reportable address. Match each pattern
    /// against the whole line, just as in `check_line`.
    /// Return the first candidate in masked line numbers (one-based).
    fn first_unprotected_line(&self, masked: &str) -> Option<usize> {
        let index = masked.lines().position(|line| {
            if self.should_skip_content(line) {
                return false;
            }
            if line.contains('[') && MARKDOWN_LINK_REGEX.split(line).all(|gap| self.should_skip_content(gap)) {
                return false;
            }
            !line.contains('<') || ANGLE_LINK_REGEX.split(line).any(|gap| !self.should_skip_content(gap))
        })?;
        Some(index + 1)
    }

    /// Hugo, Quarto and Jinja expand their template regions before the Markdown
    /// is parsed, so a region inside a link destination does not end the link,
    /// and a URL that runs into a region continues through it. The document is
    /// therefore checked with every region replaced by `&` bytes of the same
    /// length: a URL character that cannot extend a scheme, an email address or
    /// a `www.` domain, and that means nothing in Markdown unless an entity name
    /// and `;` follow the region. Byte offsets do not move, so each warning maps
    /// back onto the source. URLs that begin inside a region are template
    /// arguments, which the masked document cannot see, so they come from
    /// checking the source. A JSX flavor reads braces as
    /// expressions evaluated after parsing, not as templates, so it is checked
    /// as written.
    fn check_through_templates(&self, ctx: &LintContext) -> Vec<LintWarning> {
        if self.should_skip_content(ctx.content) {
            return Vec::new();
        }
        let regions = ctx.jinja_ranges().iter().chain(ctx.shortcode_ranges());
        if ctx.flavor.supports_jsx() || regions.clone().next().is_none() {
            return self.check_context_from(ctx, 1);
        }
        let mut masked = ctx.parser_input().as_bytes().to_vec();
        let mut in_template = vec![false; masked.len()];
        // Only addresses starting inside a template need the original reading.
        // The closing brace cannot split a scheme, www. or an email local part.
        let mut check_source = false;
        for &(start, end) in regions {
            check_source = check_source || !self.should_skip_content(&ctx.content[start..end]);
            masked[start..end].fill(b'&');
            in_template[start..end].fill(true);
        }
        let overlaps = |range: &std::ops::Range<usize>| in_template[range.clone()].contains(&true);

        let mut warnings = Vec::new();
        let mut source_positions = PositionCursor::new(ctx);
        let source_warnings = if check_source {
            self.check_context_from(ctx, 1)
        } else {
            Vec::new()
        };
        for mut warning in sorted_by_position(source_warnings) {
            let range = source_positions.byte_at(warning.line, warning.column)
                ..source_positions.byte_at(warning.end_line, warning.end_column);
            if !in_template.get(range.start).copied().unwrap_or(false) {
                continue;
            }
            // A URL that runs out of its region, or that holds a template
            // delimiter, would move part of the template's structure into the
            // autolink.
            let url = &ctx.content[range.clone()];
            if in_template[range].contains(&false) || ["{{", "}}", "{%", "%}"].iter().any(|d| url.contains(d)) {
                warning.fix = None;
            }
            warnings.push(warning);
        }

        // Regions begin and end at ASCII delimiters, so each replaced byte
        // belongs to a character that lies wholly inside a region.
        let masked = String::from_utf8(masked).expect("masking whole characters keeps UTF-8 valid");
        if self.should_skip_content(&masked) {
            return warnings;
        }
        let Some(first_line) = self.first_unprotected_line(&masked) else {
            return warnings;
        };
        // Earlier lines can open a fence or define a reference. Parse them
        // with the rest of the document, but only check addresses from here.
        let masked_ctx = LintContext::new(&masked, ctx.flavor, None);

        let mut masked_positions = PositionCursor::new(&masked_ctx);
        let mut source_positions = PositionCursor::new(ctx);
        for mut warning in sorted_by_position(self.check_context_from(&masked_ctx, first_line)) {
            let range = masked_positions.byte_at(warning.line, warning.column)
                ..masked_positions.byte_at(warning.end_line, warning.end_column);
            // A region may span lines or hold multi-byte characters, so the
            // position is recounted in the source.
            (warning.line, warning.column) = source_positions.position_of(range.start);
            (warning.end_line, warning.end_column) = source_positions.position_of(range.end);
            if !overlaps(&range) {
                warnings.push(warning);
                continue;
            }
            let masked_url = &masked[range.clone()];
            let source_url = &ctx.content[range];
            warning.message = warning
                .message
                .replacen(&format!("'{masked_url}'"), &format!("'{source_url}'"), 1);
            // The fix stays only when the source text, template included, is
            // one URL by the characters the URL pattern accepts, and crosses no
            // statement, which may open or close a conditional around it.
            let autolink_safe = !source_url.contains("{%")
                && !source_url.contains(|c: char| c.is_whitespace() || "<>[]\\'\"`".contains(c));
            warning.fix = match warning.fix.take() {
                Some(fix) if autolink_safe => {
                    Some(Fix::new(fix.range, fix.replacement.replace(masked_url, source_url)))
                }
                _ => None,
            };
            warnings.push(warning);
        }
        warnings.sort_by_key(|warning| (warning.line, warning.column));
        warnings
    }

    /// Check a document whose template regions are already masked or absent.
    fn check_context_from(&self, ctx: &LintContext, first_line: usize) -> Vec<LintWarning> {
        let mut warnings = Vec::new();

        // Reference-definition lines are detected by rumdl's shared parser (which
        // understands blockquote-prefixed definitions and the full CommonMark
        // grammar), so their destination URLs are not flagged as bare URLs.
        // A definition may put its destination and title on the following lines
        // (`[id]:\n  https://…`), so every line it spans is skipped, not just the first.
        let ref_def_lines: std::collections::HashSet<usize> = ctx
            .reference_definitions()
            .iter()
            .flat_map(|def| def.line..=ctx.offset_to_line_col(def.byte_end.saturating_sub(1)).0)
            .collect();

        // Allocate reusable buffers once instead of per-line to reduce allocations
        let mut buffers = LineCheckBuffers::default();

        // Iterate over content lines, automatically skipping front matter, code blocks,
        // and Obsidian comments (when in Obsidian flavor)
        // This uses the filtered iterator API which centralizes the skip logic
        for line in ctx
            .filtered_lines()
            .skip_front_matter()
            .skip_code_blocks()
            .skip_esm_blocks()
            .skip_obsidian_comments()
            .candidates(crate::lint_context::LineCandidateKind::Url)
            .skip_while(|line| line.line_num < first_line)
        {
            // A gh-aw control directive is template syntax, not Markdown prose.
            // In particular, wrapping a runtime-import URL would corrupt the
            // directive by making the closing braces part of the autolink.
            if ctx.flavor == crate::config::MarkdownFlavor::GhAw && crate::utils::gh_aw::is_control_line(line.content) {
                continue;
            }

            // Skip MyST colon-fence directive openers (`:::{name} <arg>`). The text
            // after the directive name is an opaque argument (a URL, path, or label),
            // not markdown prose, so a bare URL there must not be wrapped in angle
            // brackets. Directive body lines are not openers, so they fall through to
            // `check_line` and are linted as usual.
            if ctx.is_myst_colon_directive_opener_line(line.line_num) {
                continue;
            }

            // Skip reference-definition lines (`[id]: url`, including inside blockquotes
            // and the continuation lines of a multi-line definition).
            if ref_def_lines.contains(&line.line_num) {
                continue;
            }

            let mut line_warnings = self.check_line(line.content, ctx, line.line_num, &mut buffers);

            // Filter out warnings that are inside code spans (handles multi-line spans via byte offsets)
            line_warnings.retain(|warning| {
                if let Some(fix) = &warning.fix {
                    !ctx.is_code_span_text_byte(fix.range.start)
                } else {
                    !ctx.source_code_spans().iter().any(|span| {
                        span.line == warning.line
                            && span.end_line == warning.line
                            && warning.column > 0
                            && (warning.column - 1) >= span.start_col
                            && (warning.column - 1) < span.end_col
                    })
                }
            });

            line_warnings.retain(|warning| {
                if let Some(fix) = &warning.fix {
                    // Check if the fix range falls inside any parsed link's byte range
                    !ctx.is_range_in_rendered_link(&fix.range)
                } else {
                    true
                }
            });

            // Filter out warnings where the URL is inside an Obsidian comment (%%...%%)
            // This handles inline comments like: text %%https://hidden.com%% text
            line_warnings.retain(|warning| !ctx.is_position_in_obsidian_comment(warning.line, warning.column));

            warnings.extend(line_warnings);
        }

        // The generated ranges are needed by the filters above. Strip fixes only
        // after filtering: under MDG `<...>` is placeholder syntax, so the
        // standard automatic correction is not semantics-preserving.
        if ctx.flavor == crate::config::MarkdownFlavor::MDG {
            for warning in &mut warnings {
                warning.fix = None;
            }
        }

        warnings
    }
}

impl Rule for MD034NoBareUrls {
    fn native_format_policy(&self) -> Option<crate::format_proof::NativeFormatPolicy> {
        (self.config == Default::default()).then_some(crate::format_proof::NativeFormatPolicy::for_rule::<Self>(34))
    }

    #[inline]
    fn name(&self) -> &'static str {
        "MD034"
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    crate::impl_rule_config_methods!(MD034Config);

    #[inline]
    fn category(&self) -> RuleCategory {
        RuleCategory::Link
    }

    fn skippable_by_category(&self) -> bool {
        // Bare email addresses and `xmpp:` URIs are MD034 findings, but the
        // document-wide Link prefilter deliberately recognizes only Markdown
        // links and common URL forms. Let MD034's own cheap `should_skip`
        // predicate decide so email/XMPP-only documents are still checked.
        false
    }

    fn should_skip(&self, ctx: &crate::lint_context::LintContext) -> bool {
        ctx.candidate_line_indices(crate::lint_context::LineCandidateKind::Url)
            .is_empty()
    }

    #[inline]
    fn description(&self) -> &'static str {
        "No bare URLs - wrap URLs in angle brackets"
    }

    fn check(&self, ctx: &LintContext) -> LintResult {
        Ok(self.check_through_templates(ctx))
    }

    fn fix(&self, ctx: &LintContext) -> Result<String, LintError> {
        let mut content = ctx.content.to_string();
        let warnings = self.check(ctx)?;
        let mut warnings =
            crate::utils::fix_utils::filter_warnings_by_inline_config(warnings, ctx.inline_config(), self.name());

        // Sort warnings by position to ensure consistent fix application
        warnings.sort_by_key(|w| w.fix.as_ref().map_or(0, |f| f.range.start));

        // Apply fixes in reverse order to maintain positions
        for warning in warnings.iter().rev() {
            if let Some(fix) = &warning.fix {
                let start = fix.range.start;
                let end = fix.range.end;
                content.replace_range(start..end, &fix.replacement);
            }
        }

        Ok(content)
    }
}

/// True when a `scheme://` URL has only ASCII punctuation after the separator,
/// so there is no host to link (`https://`, `https://-`). A bracketed IP literal
/// is a host even without alphanumerics (`http://[::]/`), and any non-ASCII
/// character may belong to an internationalized host (`https://☃/`).
/// Candidates without `://` (`www.` links) and ones whose `://` sits later in a
/// path or query are never hostless in this sense.
fn is_scheme_without_host(url: &str) -> bool {
    url.split_once("://").is_some_and(|(scheme, authority)| {
        !scheme.is_empty()
            && scheme
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
            && !authority.starts_with('[')
            && authority.chars().all(|c| c.is_ascii_punctuation())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::MarkdownFlavor;

    #[test]
    fn template_prefilter_requires_a_possible_address() {
        let rule = MD034NoBareUrls::default();
        for source in [
            "Reference: {{ page.title }}",
            "{{#include file.md:3:8}}",
            "Time: 12:45",
            "www",
        ] {
            assert!(rule.should_skip_content(source), "{source}");
        }

        for address in [
            "https://example.org",
            "ftps://example.org/file",
            "www.example.org",
            "a@example.org",
            "xmpp:a@example.org",
        ] {
            for source in [
                format!("{{{{ page.title }}}} {address}"),
                format!("{{{{ include {address} }}}}"),
            ] {
                let ctx = LintContext::new(&source, MarkdownFlavor::Standard, None);
                assert!(!rule.should_skip(&ctx), "{source}");
                let warnings = rule.check(&ctx).unwrap();
                assert_eq!(warnings.len(), 1, "{source}");
                let fix = warnings[0].fix.as_ref().unwrap();
                assert_eq!(&source[fix.range.clone()], address);
            }
        }
    }

    /// The option reaches the rule through the config in both spellings and is
    /// off by default.
    #[test]
    fn test_cjk_punctuation_option_from_config() {
        use crate::config::{Config, RuleConfig};

        let content = "https://example.com/a、b\n";
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let fixed_by = |config: &Config| MD034NoBareUrls::from_config(config).fix(&ctx).unwrap();
        assert_eq!(fixed_by(&Config::default()), "<https://example.com/a、b>\n");
        for key in ["cjk-punctuation", "cjk_punctuation"] {
            let mut config = Config::default();
            config.rules.insert(
                "MD034".into(),
                RuleConfig {
                    severity: None,
                    values: toml::from_str(&format!("{key} = true")).unwrap(),
                },
            );
            assert_eq!(fixed_by(&config), "<https://example.com/a>、b\n", "{key}");
        }
    }

    #[test]
    fn test_cjk_punctuation_preserves_bracketed_www_urls() {
        let rule = MD034NoBareUrls::with_cjk_punctuation(true);
        let content = "<www.example.com/path、rest> www.example.com/path、rest\n";
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let warnings = rule.check(&ctx).unwrap();
        assert_eq!(warnings.len(), 1);
        assert_eq!(warnings[0].column, 29);
        assert_eq!(
            rule.fix(&ctx).unwrap(),
            "<www.example.com/path、rest> <https://www.example.com/path>、rest\n"
        );
    }

    #[test]
    fn test_cjk_punctuation_preserves_addresses_in_other_uri_schemes() {
        let rule = MD034NoBareUrls::with_cjk_punctuation(true);
        let content = "https://example.com/path、ssh://example.org/日本、private@example.org\n\
                       https://example.com/path、public@example.org\n\
                       ssh://example.org/日本、https://example.com/path、public@example.org\n\
                       ssh://、https://example.com/path、public@example.org\n";
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let warnings = rule.check(&ctx).unwrap();
        assert_eq!(warnings.len(), 7);
        assert_eq!(
            rule.fix(&ctx).unwrap(),
            "<https://example.com/path>、ssh://example.org/日本、private@example.org\n\
             <https://example.com/path>、<public@example.org>\n\
             ssh://example.org/日本、<https://example.com/path>、<public@example.org>\n\
             ssh://、<https://example.com/path>、<public@example.org>\n"
        );
    }

    /// The format proof models the default scan only, so the option opts out of it.
    #[test]
    fn test_cjk_punctuation_option_drops_the_native_format_policy() {
        assert!(MD034NoBareUrls::default().native_format_policy().is_some());
        assert!(
            MD034NoBareUrls::with_cjk_punctuation(true)
                .native_format_policy()
                .is_none()
        );
    }

    #[test]
    fn construct_lookup_preserves_nested_ranges_and_span_boundaries() {
        let ranges = [(5, 12), (0, 10), (2, 4), (5, 7), (12, 15), (20, 20)];
        let mut indexed = ConstructRanges(ranges.to_vec());
        indexed.index();
        for start in 0..=21 {
            assert_eq!(
                indexed.contains_start(start),
                ranges.iter().any(|&(s, e)| s <= start && start < e),
                "point {start}"
            );
            for end in start..=21 {
                assert_eq!(
                    indexed.contains_span(start, end),
                    ranges.iter().any(|&(s, e)| s <= start && end <= e),
                    "span {start}..{end}"
                );
            }
        }
        indexed.clear();
        indexed.push((30, 40));
        indexed.index();
        assert!(!indexed.contains_start(5));
        assert!(indexed.contains_span(30, 40));
    }

    proptest::proptest! {
        #[test]
        fn construct_lookup_matches_linear_scan(
            raw in proptest::collection::vec((0usize..256, 0usize..256), 0..64),
            start in 0usize..256,
            len in 0usize..256,
        ) {
            let ranges: Vec<_> = raw.into_iter().map(|(a, b)| (a.min(b), a.max(b))).collect();
            let mut indexed = ConstructRanges(ranges.clone());
            indexed.index();
            proptest::prop_assert_eq!(
                indexed.contains_start(start),
                ranges.iter().any(|&(s, e)| s <= start && start < e)
            );
            proptest::prop_assert_eq!(
                indexed.contains_span(start, start + len),
                ranges.iter().any(|&(s, e)| s <= start && start + len <= e)
            );
        }
    }

    #[test]
    fn diagnostic_cursors_handle_trimmed_urls_and_skipped_matches() {
        use crate::config::MarkdownFlavor;
        use crate::utils::range_utils::calculate_url_range;

        for (content, count) in [
            (
                "é https://one.example/path., https://two.example/ 🦀 www.three.example!",
                3,
            ),
            (
                "é first@example.com [middle@example.com](https://hidden.example) last@example.com",
                2,
            ),
            ("é www.one.example café https://two.example/path, third@example.com", 3),
        ] {
            let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
            let warnings = MD034NoBareUrls::default().check(&ctx).unwrap();
            assert_eq!(warnings.len(), count, "{content}");
            for warning in warnings {
                let fix = warning.fix.unwrap();
                assert_eq!(
                    (warning.line, warning.column, warning.end_line, warning.end_column),
                    calculate_url_range(1, content, fix.range.start, fix.range.len()),
                    "{content}"
                );
            }
        }
    }

    #[test]
    fn long_unicode_lines_preserve_url_and_email_columns_and_fixes() {
        use crate::config::MarkdownFlavor;
        use crate::utils::range_utils::calculate_url_range;

        let unit = "é🦀 [label](https://hidden.example) https://bare.example/path café hello@example.com ";
        // Emails are scanned after URLs, so their cursor must restart. The
        // second line also exercises clearing ranges and resetting columns.
        for ending in ["\n", "\r\n"] {
            let content = format!(
                "{}{ending}尾 hello@example.com https://bare.example/path{ending}",
                unit.repeat(128)
            );
            let ctx = LintContext::new(&content, MarkdownFlavor::Standard, None);
            let rule = MD034NoBareUrls::default();
            let warnings = rule.check(&ctx).unwrap();
            assert_eq!(warnings.len(), 258);
            for warning in &warnings {
                let fix = warning.fix.as_ref().unwrap();
                let line_start = ctx.line_start_byte(warning.line).unwrap();
                let line = content.lines().nth(warning.line - 1).unwrap();
                assert_eq!(
                    (warning.line, warning.column, warning.end_line, warning.end_column),
                    calculate_url_range(warning.line, line, fix.range.start - line_start, fix.range.len())
                );
            }
            let expected = content
                .replace("https://bare.example/path", "<https://bare.example/path>")
                .replace("hello@example.com", "<hello@example.com>");
            assert_eq!(rule.fix(&ctx).unwrap(), expected);
        }
    }

    #[test]
    fn test_shortcut_ref_at_end_of_line_no_trailing_chars() {
        let rule = MD034NoBareUrls::default();
        let content = "See [https://example.com]";
        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "[URL] at end of line should be treated as shortcut ref: {result:?}"
        );
    }

    #[test]
    fn test_shortcut_ref_multiple_spaces_before_paren() {
        let rule = MD034NoBareUrls::default();
        let content = "[text]  (https://example.com)";
        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        // [text]  (url) — the spaces between ] and ( mean this should be treated
        // as shortcut ref then bare parens, NOT a markdown link. URL may still be bare.
        // This test verifies consistent behavior with the FancyRegex that had (?!\s*[\[(])
        let _ = result; // Just verify no panic; the exact warning count depends on other rules
    }

    #[test]
    fn test_shortcut_ref_tab_before_bracket() {
        let rule = MD034NoBareUrls::default();
        let content = "[https://example.com]\t[other]";
        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        // Tab between ] and [ does not form a full reference link in Markdown.
        // The first [URL] is a shortcut ref containing a bare URL, so MD034 warns.
        // This test verifies consistent behavior and no panic with tab characters.
        assert_eq!(
            result.len(),
            1,
            "Bare URL inside shortcut ref should be detected: {result:?}"
        );
    }

    #[test]
    fn test_shortcut_ref_followed_by_punctuation() {
        let rule = MD034NoBareUrls::default();
        let content = "[https://example.com], see also other things.";
        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "[URL] followed by comma should be treated as shortcut ref: {result:?}"
        );
    }

    #[test]
    fn test_url_in_backticks_inside_mdx_component_not_flagged() {
        // Exact reproduction from issue #572: URL inside inline code within an MDX
        // component body must not be flagged. The same URL in backticks outside the
        // component is already handled correctly and serves as a control.
        let rule = MD034NoBareUrls::default();
        let content = "# Test\n\nControl: `https://rumdl.example.com/` is fine here.\n\n<ParamField path=\"--stuff\">\n  This URL `https://rumdl.example.com/` must not be flagged.\n</ParamField>\n";
        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::MDX, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "URL in backticks inside MDX component must not be flagged: {result:?}"
        );
    }

    #[test]
    fn test_bare_url_inside_mdx_component_still_flagged() {
        // A bare URL (not in backticks) inside an MDX component body must still be flagged.
        // This ensures the fix for issue #572 only suppresses properly code-spanned URLs.
        let rule = MD034NoBareUrls::default();
        let content =
            "# Test\n\n<ParamField path=\"--stuff\">\n  Visit https://rumdl.example.com/ for details.\n</ParamField>\n";
        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::MDX, None);
        let result = rule.check(&ctx).unwrap();
        assert_eq!(
            result.len(),
            1,
            "Bare URL in MDX component body must still be flagged: {result:?}"
        );
    }

    #[test]
    fn test_url_in_backticks_inside_nested_mdx_component_not_flagged() {
        // Nested MDX components must also respect code spans.
        let rule = MD034NoBareUrls::default();
        let content = "<Outer>\n  <Inner>\n    Check `https://example.com/` here.\n  </Inner>\n</Outer>\n";
        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::MDX, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "URL in backticks inside nested MDX component must not be flagged: {result:?}"
        );
    }

    /// Issue #678: a URL inside a fenced code block that is nested within a JSX/MDX
    /// component (e.g. `<Steps><Step>`) is code, not bare prose. It must not be
    /// flagged, and `fix` must not rewrite it (which would corrupt the command).
    #[test]
    fn test_url_in_fenced_code_block_inside_jsx_not_flagged() {
        let rule = MD034NoBareUrls::default();
        let content = "# Title\n\n<Steps>\n  <Step title=\"Send a request\">\n```bash\ncurl https://example.com/api\n```\n  </Step>\n</Steps>\n";
        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::MDX, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "URL in a fenced code block nested in a JSX component must not be flagged: {result:?}"
        );
    }

    /// The same code block must be left byte-for-byte intact by `fix` (no
    /// `<https://...>` rewrite that breaks a copy-pasteable command).
    #[test]
    fn test_fix_does_not_rewrite_url_in_fenced_code_block_inside_jsx() {
        let rule = MD034NoBareUrls::default();
        let content = "# Title\n\n<Steps>\n  <Step title=\"Send a request\">\n```bash\ncurl https://example.com/api\n```\n  </Step>\n</Steps>\n";
        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::MDX, None);
        let fixed = rule.fix(&ctx).unwrap();
        assert_eq!(
            fixed, content,
            "fix must not rewrite a URL inside a JSX-nested fenced code block"
        );
    }

    /// Control: a bare URL in the JSX *body* (outside any fence) is genuine prose
    /// and must still be flagged, so the fence exemption is not over-broad.
    #[test]
    fn test_bare_url_in_jsx_body_outside_fence_still_flagged() {
        let rule = MD034NoBareUrls::default();
        let content = "# Title\n\n<Steps>\n  <Step title=\"Send a request\">\n  Visit https://example.com/api now.\n  </Step>\n</Steps>\n";
        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::MDX, None);
        let result = rule.check(&ctx).unwrap();
        assert_eq!(
            result.len(),
            1,
            "A bare URL in the JSX body (not in a fence) must still be flagged: {result:?}"
        );
    }

    /// A `<!--` inside a fenced code block is literal, not a comment opener, so it
    /// must not pair with a later `-->` to form a comment range that masks a real
    /// bare URL between them (the code-block counterpart to the code-span fix).
    #[test]
    fn test_bare_url_not_masked_by_comment_delimiter_in_code_block() {
        let rule = MD034NoBareUrls::default();
        let content =
            "# T\n\n```text\n<!-- literal opener, not a comment\n```\n\nhttps://example.com should be flagged\n\n-->\n";
        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert_eq!(result.len(), 1, "the bare URL must still be flagged: {result:?}");
        assert!(
            result[0].message.contains("example.com"),
            "the flagged URL must be the bare one: {result:?}"
        );
    }

    /// Only *fenced* code blocks suppress `<!--`/`-->` as literal. A real HTML
    /// comment indented inside a MkDocs admonition (which pulldown-cmark
    /// misclassifies as an indented code block) must still be recognized as a
    /// comment, so its bare URL stays skipped.
    #[test]
    fn test_bare_url_in_indented_comment_in_admonition_still_skipped() {
        let rule = MD034NoBareUrls::default();
        let content = "# T\n\n!!! note\n    Some text.\n\n    <!--\n    https://example.com\n    -->\n";
        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::MkDocs, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "URL inside an indented HTML comment in an admonition must not be flagged: {result:?}"
        );
    }

    /// Issue #649: a URL that is a JSX component attribute value (e.g. `href="..."`)
    /// is a string prop, not bare prose. Wrapping it in angle brackets produces
    /// invalid JSX, so MD034 must not flag it under the MDX flavor.
    #[test]
    fn test_url_in_jsx_component_attribute_not_flagged() {
        let rule = MD034NoBareUrls::default();
        let content = "<Card title=\"Docs\" href=\"https://example.com/docs\" />\n";
        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::MDX, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "URL in a JSX component attribute must not be flagged: {result:?}"
        );
    }

    /// The same exemption must apply when the JSX opening tag spans multiple lines.
    #[test]
    fn test_url_in_multiline_jsx_component_attribute_not_flagged() {
        let rule = MD034NoBareUrls::default();
        let content = "<Card\n  title=\"Docs\"\n  href=\"https://example.com/docs\"\n/>\n";
        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::MDX, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "URL in a multi-line JSX component attribute must not be flagged: {result:?}"
        );
    }

    /// The exemption is surgical: a URL in the component's *attributes* is skipped,
    /// but a bare URL in the component's *body* is genuine prose and still flagged.
    #[test]
    fn test_jsx_attribute_url_skipped_but_body_url_flagged() {
        let rule = MD034NoBareUrls::default();
        let content = "<Card href=\"https://attr.example.com\">\n  Visit https://body.example.com now.\n</Card>\n";
        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::MDX, None);
        let result = rule.check(&ctx).unwrap();
        assert_eq!(
            result.len(),
            1,
            "Only the body URL must be flagged, not the attribute URL: {result:?}"
        );
        assert!(
            result[0].message.contains("body.example.com"),
            "The flagged URL must be the body one: {result:?}"
        );
    }

    /// The email path has the same JSX-attribute blind spot; an email used as a
    /// JSX component attribute value must not be flagged either.
    #[test]
    fn test_email_in_jsx_component_attribute_not_flagged() {
        let rule = MD034NoBareUrls::default();
        let content = "<Contact email=\"hello@example.com\" />\n";
        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::MDX, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "Email in a JSX component attribute must not be flagged: {result:?}"
        );
    }

    /// Control: under the Standard flavor `<Card .../>` is parsed as an HTML tag,
    /// so the attribute URL is already covered by the existing HTML-tag guard.
    /// This locks in that the two flavors agree.
    #[test]
    fn test_jsx_attribute_url_not_flagged_in_standard_flavor() {
        let rule = MD034NoBareUrls::default();
        let content = "<Card href=\"https://example.com/docs\" />\n";
        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "URL in a tag attribute must not be flagged under Standard flavor either: {result:?}"
        );
    }

    /// URLs inside Pandoc line blocks (`| text`) must not be flagged as bare URLs.
    #[test]
    fn test_pandoc_skips_urls_in_line_blocks() {
        use crate::config::MarkdownFlavor;
        use crate::lint_context::LintContext;
        let rule = MD034NoBareUrls::default();
        let content = "| See https://example.com\n| For details\n";
        let ctx = LintContext::new(content, MarkdownFlavor::Pandoc, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "MD034 should skip URLs in Pandoc line blocks: {result:?}"
        );
    }

    /// URLs inside Pandoc YAML metadata blocks must not be flagged.
    #[test]
    fn test_pandoc_skips_urls_in_metadata() {
        use crate::config::MarkdownFlavor;
        use crate::lint_context::LintContext;
        let rule = MD034NoBareUrls::default();
        let content = "---\nhomepage: https://example.com\n---\n\nBody.\n";
        let ctx = LintContext::new(content, MarkdownFlavor::Pandoc, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "MD034 should skip URLs in Pandoc YAML metadata: {result:?}"
        );
    }

    /// Standard flavor must still flag bare URLs in lines starting with `|`
    /// (which are not interpreted as line blocks).
    #[test]
    fn test_standard_still_flags_urls_in_pipe_prefixed_lines() {
        use crate::config::MarkdownFlavor;
        use crate::lint_context::LintContext;
        let rule = MD034NoBareUrls::default();
        let content = "| See https://example.com\n";
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            !result.is_empty(),
            "MD034 should still flag URLs in pipe-prefixed lines under Standard flavor"
        );
    }

    #[test]
    fn test_url_in_backticks_after_fenced_code_block_inside_mdx_not_flagged() {
        // A fenced code block inside a JSX component must not misalign the code-span
        // offset map. The URL in backticks that appears *after* the code block must
        // still be recognised as being inside a code span.
        let rule = MD034NoBareUrls::default();
        let content = "\
<Component>
Some intro text.

```
example code here
```

Check `https://example.com/` here.
</Component>
";
        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::MDX, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "URL in backticks after a fenced code block inside MDX must not be flagged: {result:?}"
        );
    }

    /// Issue #642: a URL given as the argument of a MyST colon-fence directive
    /// (`:::{name} <url>`) is the directive's opaque argument, not markdown prose,
    /// and must not be wrapped in angle brackets.
    #[test]
    fn test_myst_colon_directive_argument_url_not_flagged() {
        use crate::config::MarkdownFlavor;
        use crate::lint_context::LintContext;
        let rule = MD034NoBareUrls::default();
        let content = "\
:::{anywidget} https://cdn.jsdelivr.net/npm/repo-review-webapp@1.1.3/dist/repo-review-anywidget.mjs
{
  \"deps\": [\"repo-review~=1.1.0\"]
}
:::
";
        let ctx = LintContext::new(content, MarkdownFlavor::MyST, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "URL argument on a MyST colon directive opener must not be flagged: {result:?}"
        );
    }

    /// A nested MyST colon directive opener also carries an opaque argument.
    #[test]
    fn test_myst_nested_colon_directive_argument_url_not_flagged() {
        use crate::config::MarkdownFlavor;
        use crate::lint_context::LintContext;
        let rule = MD034NoBareUrls::default();
        let content = "\
::::{grid}
:::{card} https://example.com/card-target
Some caption.
:::
::::
";
        let ctx = LintContext::new(content, MarkdownFlavor::MyST, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "URL argument on a nested MyST colon directive opener must not be flagged: {result:?}"
        );
    }

    /// A bare URL in the *body* of a content directive (e.g. `{note}`) is genuine
    /// prose and must still be flagged. The opener exemption must not leak to the body.
    #[test]
    fn test_myst_directive_body_url_still_flagged() {
        use crate::config::MarkdownFlavor;
        use crate::lint_context::LintContext;
        let rule = MD034NoBareUrls::default();
        let content = "\
:::{note}
See https://example.com/docs for more details.
:::
";
        let ctx = LintContext::new(content, MarkdownFlavor::MyST, None);
        let result = rule.check(&ctx).unwrap();
        assert_eq!(
            result.len(),
            1,
            "Bare URL in a MyST directive body must still be flagged: {result:?}"
        );
    }

    /// An unclosed colon directive (no terminating `:::`) still has its opener
    /// argument treated as opaque: the URL must not be flagged.
    #[test]
    fn test_myst_unclosed_colon_directive_argument_url_not_flagged() {
        use crate::config::MarkdownFlavor;
        use crate::lint_context::LintContext;
        let rule = MD034NoBareUrls::default();
        let content = "\
:::{anywidget} https://example.com/widget.mjs
Some trailing content with no closing fence.
";
        let ctx = LintContext::new(content, MarkdownFlavor::MyST, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "URL argument on an unclosed MyST colon directive opener must not be flagged: {result:?}"
        );
    }

    /// The colon-directive exemption is MyST-specific: under the Standard flavor a
    /// `:::{...}` line is ordinary text and a bare URL on it must still be flagged.
    #[test]
    fn test_colon_directive_url_flagged_in_standard_flavor() {
        use crate::config::MarkdownFlavor;
        use crate::lint_context::LintContext;
        let rule = MD034NoBareUrls::default();
        let content = ":::{anywidget} https://example.com/widget.mjs\n";
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert_eq!(
            result.len(),
            1,
            "Under Standard flavor a bare URL on a `:::` line must still be flagged: {result:?}"
        );
    }

    #[test]
    fn test_md034_complex_link() {
        let rule = MD034NoBareUrls::default();

        // Case 1: Balanced brackets in code span.
        // We should flag the bare URL at the end, but NOT the one inside the link.
        let content = "Check [link `code [with brackets]` text](http://example.com) and see http://bare.com.\n";
        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert_eq!(result.len(), 1, "Should flag exactly 1 URL (the bare one): {result:?}");
        assert!(result[0].message.contains("bare.com"));

        // Case 2: Unbalanced brackets in code span.
        // We should flag the bare URL at the end, but NOT the one inside the link.
        let content2 = "Check [link `code [` text](http://example.com) and see http://bare.com.\n";
        let ctx2 = crate::lint_context::LintContext::new(content2, crate::config::MarkdownFlavor::Standard, None);
        let result2 = rule.check(&ctx2).unwrap();
        assert_eq!(
            result2.len(),
            1,
            "Should flag exactly 1 URL (the bare one): {result2:?}"
        );
        assert!(result2[0].message.contains("bare.com"));
    }

    /// `<...>` is Gherkin placeholder syntax, substituted from `Examples` data. MD034
    /// still reports bare URLs under MDG, but withholds that unsafe automatic fix.
    #[test]
    fn test_mdg_reports_bare_urls_without_fixing_them() {
        let rule = MD034NoBareUrls::default();
        let content = "\
# Feature: Visit https://feature.example.com

Prose about https://prose.example.com for background.

## Scenario Outline: Open https://outline.example.com

* Given I go to https://step.example.com
  | site                          |
  | https://datatable.example.com |

> * Given I go to https://blockquoted.example.com

1. Given I go to https://ordered.example.com

| url                            |
| ------------------------------ |
| https://unindented.example.com |

### Examples:

  | url                          |
  | ---------------------------- |
  | https://examples.example.com |
";

        let standard_ctx =
            crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let standard_lines: Vec<usize> = rule.check(&standard_ctx).unwrap().iter().map(|w| w.line).collect();
        assert_eq!(
            standard_lines,
            vec![1, 3, 5, 7, 9, 11, 13, 17, 23],
            "Standard flavor flags every bare URL"
        );

        let mdg_ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::MDG, None);
        assert!(!rule.should_skip(&mdg_ctx), "MDG must still run the diagnostic");
        let mdg = rule.check(&mdg_ctx).unwrap();
        assert_eq!(mdg.iter().map(|w| w.line).collect::<Vec<_>>(), standard_lines);
        assert!(mdg.iter().all(|warning| warning.fix.is_none()));
        assert!(
            mdg.iter()
                .all(|warning| warning.message.contains("Gherkin placeholder"))
        );
        assert!(mdg.iter().all(|warning| warning.message.contains("disable MD034")));
        assert_eq!(rule.fix(&mdg_ctx).unwrap(), content, "MDG must rewrite nothing");
    }

    #[test]
    fn test_mdg_reports_bare_email_without_fixing_it() {
        let rule = MD034NoBareUrls::default();
        let content = "# Feature: Contact\n\n* Given I email user@example.com\n";
        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::MDG, None);

        let warnings = rule.check(&ctx).unwrap();
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].message.contains("Gherkin placeholder"));
        assert!(warnings[0].message.contains("disable MD034"));
        assert!(warnings[0].fix.is_none());
        assert_eq!(rule.fix(&ctx).unwrap(), content);
    }

    /// The exemption is confined to MDG: every other flavor still rewrites the same
    /// document, at every position.
    #[test]
    fn test_mdg_exemption_does_not_affect_other_flavors() {
        let rule = MD034NoBareUrls::default();
        let content = "\
# Feature: Visit https://feature.example.com

Prose about https://prose.example.com for background.

## Scenario Outline: Open https://outline.example.com

* Given I go to https://step.example.com
  | site                          |
  | https://datatable.example.com |

### Examples:

  | url                          |
  | ---------------------------- |
  | https://examples.example.com |
";
        let expected = "\
# Feature: Visit <https://feature.example.com>

Prose about <https://prose.example.com> for background.

## Scenario Outline: Open <https://outline.example.com>

* Given I go to <https://step.example.com>
  | site                          |
  | <https://datatable.example.com> |

### Examples:

  | url                          |
  | ---------------------------- |
  | <https://examples.example.com> |
";

        for flavor in [
            crate::config::MarkdownFlavor::Standard,
            crate::config::MarkdownFlavor::MkDocs,
            crate::config::MarkdownFlavor::MyST,
        ] {
            let ctx = crate::lint_context::LintContext::new(content, flavor, None);
            assert!(!rule.should_skip(&ctx), "{flavor:?} must still run the rule");
            assert_eq!(rule.check(&ctx).unwrap().len(), 6, "{flavor:?} must flag all six URLs");

            let fixed = rule.fix(&ctx).unwrap();
            assert_eq!(fixed, expected, "{flavor:?} must wrap all six URLs");

            let fixed_ctx = crate::lint_context::LintContext::new(&fixed, flavor, None);
            assert!(rule.check(&fixed_ctx).unwrap().is_empty());
            assert_eq!(
                rule.fix(&fixed_ctx).unwrap(),
                fixed,
                "{flavor:?} fix must be idempotent"
            );
        }
    }

    /// `<` opens JSX, so the autolink form the other flavors use is a parse error in
    /// MDX and the "fixed" document stops compiling. Each MDX expectation below was
    /// verified to compile under `@mdx-js/mdx` 3.x and to render an anchor whose
    /// href is the URL and whose text is the URL, literally.
    ///
    /// The Standard rows are the control: a change that merely stopped emitting the
    /// angle-bracket form everywhere would pass a one-sided test.
    #[test]
    fn test_mdx_fixes_bare_urls_to_links_instead_of_autolinks() {
        let rule = MD034NoBareUrls::default();
        let cases = [
            (
                "Bare link: http://localhost/\n",
                "Bare link: [http://localhost/](http://localhost/)\n",
                "Bare link: <http://localhost/>\n",
            ),
            (
                "Visit www.example.com today\n",
                "Visit [www.example.com](https://www.example.com) today\n",
                "Visit <https://www.example.com> today\n",
            ),
            (
                "Mail user@example.com now\n",
                "Mail [user@example.com](mailto:user@example.com) now\n",
                "Mail <user@example.com> now\n",
            ),
            (
                "Chat xmpp:foo@bar.baz please\n",
                "Chat [xmpp:foo@bar.baz](xmpp:foo@bar.baz) please\n",
                "Chat <xmpp:foo@bar.baz> please\n",
            ),
        ];

        for (content, expected_mdx, expected_standard) in cases {
            let mdx_ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::MDX, None);
            assert_eq!(
                rule.check(&mdx_ctx).unwrap().len(),
                1,
                "MDX must still report the bare URL in {content:?}"
            );
            assert_eq!(rule.fix(&mdx_ctx).unwrap(), expected_mdx, "MDX fix for {content:?}");

            let standard_ctx =
                crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
            assert_eq!(
                rule.fix(&standard_ctx).unwrap(),
                expected_standard,
                "Standard fix for {content:?} must be unchanged"
            );
        }
    }

    /// `EMAIL_PATTERN` matches the address alone, so every schemed URI ending in one
    /// presents its tail as a bare email. `xmpp:` was recognized by name; the others are
    /// the same construct and were reported, which would have split the URI at the colon.
    #[test]
    fn test_an_address_behind_a_uri_scheme_is_not_a_bare_email() {
        let rule = MD034NoBareUrls::default();
        for content in [
            "Mail mailto:user@example.com now\n",
            "Chat xmpp:foo@bar.baz please\n",
            "Call sip:user@example.com now\n",
            "Key openpgp4fpr:user@example.com here\n",
            "Ping xmpp+tls:user@example.com now\n",
        ] {
            for flavor in [
                crate::config::MarkdownFlavor::Standard,
                crate::config::MarkdownFlavor::MDX,
            ] {
                let ctx = crate::lint_context::LintContext::new(content, flavor, None);
                let emails: Vec<_> = rule
                    .check(&ctx)
                    .unwrap()
                    .into_iter()
                    .filter(|w| w.message.starts_with("Email address"))
                    .collect();
                assert!(
                    emails.is_empty(),
                    "{flavor:?} reported the tail of a schemed URI in {content:?} as a bare email: {emails:?}"
                );
            }
        }
    }

    /// The control for the guard above: it must not swallow an address that merely has a
    /// colon somewhere before it, which is ordinary prose and a real finding.
    #[test]
    fn test_a_colon_before_an_address_is_still_a_bare_email() {
        let rule = MD034NoBareUrls::default();
        for content in [
            "Contact: user@example.com\n",
            "Note (see 3:1): user@example.com\n",
            "Mail 2user@example.com now\n",
            // The colon is adjacent, so only the scheme grammar separates these from a
            // schemed URI: a scheme cannot start with a digit, and cannot be empty.
            "Ratio 3:user@example.com now\n",
            "Mail :user@example.com now\n",
        ] {
            let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
            assert_eq!(
                rule.check(&ctx).unwrap().len(),
                1,
                "{content:?} must still report a bare email"
            );
        }
    }

    #[test]
    fn test_follows_uri_scheme() {
        // The address starts right after the colon in each of these.
        assert!(follows_uri_scheme("mailto:a@b.co", 7));
        assert!(follows_uri_scheme("Mail mailto:a@b.co", 12));
        assert!(follows_uri_scheme("xmpp+tls:a@b.co", 9));
        assert!(follows_uri_scheme("a:a@b.co", 2));

        assert!(!follows_uri_scheme("a@b.co", 0));
        assert!(!follows_uri_scheme("Contact: a@b.co", 9), "a space separates the colon");
        // A scheme must begin with a letter, so neither of these is one.
        assert!(!follows_uri_scheme("2mailto:a@b.co", 8));
        assert!(!follows_uri_scheme(":a@b.co", 1), "empty scheme");
        // Multi-byte text before the colon must not panic or be misread. `é` is not a
        // scheme character, so the run ends on it and the slice must land on its boundary.
        assert!(follows_uri_scheme("Schrijf mailto:a@b.co", 15));
        assert!(!follows_uri_scheme("Schrijf é:a@b.co", 11));
    }

    /// A `[` binds to the character before it, which the `<url>` form this replaces
    /// never had to care about. Every expectation below was rendered through a
    /// spec-exact CommonMark+GFM implementation: unguarded, the first two produce an
    /// `<img>` instead of an `<a>`, silently and permanently, since the result is
    /// valid Markdown that MD034 does not report again.
    #[test]
    fn test_mdx_escapes_an_active_bang_before_the_link() {
        let rule = MD034NoBareUrls::default();
        let cases = [
            (
                "Download now!https://example.com/f today\n",
                "Download now\\![https://example.com/f](https://example.com/f) today\n",
            ),
            (
                "Contact us!user@example.com now\n",
                "Contact us\\![user@example.com](mailto:user@example.com) now\n",
            ),
            // Already escaped: the `!` is literal text and binds to nothing, so a second
            // backslash would escape the backslash instead and reinstate the image.
            (
                "Escaped already\\!https://example.com/e today\n",
                "Escaped already\\![https://example.com/e](https://example.com/e) today\n",
            ),
            // An even run leaves the `!` active again.
            (
                "Two slashes\\\\!https://example.com/t today\n",
                "Two slashes\\\\\\![https://example.com/t](https://example.com/t) today\n",
            ),
            // Separated by a space, the `!` cannot bind to the link at all.
            (
                "Normal! https://example.com/s today\n",
                "Normal! [https://example.com/s](https://example.com/s) today\n",
            ),
        ];

        for (content, expected) in cases {
            let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::MDX, None);
            assert_eq!(rule.fix(&ctx).unwrap(), expected, "MDX fix for {content:?}");
        }
    }

    /// The bang guard belongs to the link form, so the autolink flavors must not grow
    /// an escape they never needed: `!<url>` is not image syntax.
    #[test]
    fn test_a_preceding_bang_is_untouched_outside_jsx_flavors() {
        let rule = MD034NoBareUrls::default();
        let ctx = crate::lint_context::LintContext::new(
            "Download now!https://example.com/f today\n",
            crate::config::MarkdownFlavor::Standard,
            None,
        );
        assert_eq!(rule.fix(&ctx).unwrap(), "Download now!<https://example.com/f> today\n");
    }

    /// After a `]`, the emitted link text is read as that span's reference label, so the
    /// anchor resolves against an unrelated definition and the real destination is left
    /// behind as literal text. Escaping the `]` would break the span it closes, so the
    /// finding is reported with no fix rather than with a corrupting one.
    #[test]
    fn test_mdx_reports_but_does_not_fix_a_url_after_an_active_close_bracket() {
        let rule = MD034NoBareUrls::default();
        let content =
            "[See more]https://example.com/x here\n\n[https://example.com/x]: https://elsewhere.example.com/\n";
        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::MDX, None);

        let warnings = rule.check(&ctx).unwrap();
        assert_eq!(warnings.len(), 1, "the bare URL is still a finding");
        assert!(warnings[0].fix.is_none(), "no replacement is safe here");
        assert_eq!(rule.fix(&ctx).unwrap(), content, "fmt must leave the line alone");
    }

    /// An escaped `]` closes no span, so the link is safe and keeps its fix.
    #[test]
    fn test_mdx_fixes_after_an_escaped_close_bracket() {
        let rule = MD034NoBareUrls::default();
        let ctx = crate::lint_context::LintContext::new(
            "Text \\]https://example.com/x here\n",
            crate::config::MarkdownFlavor::MDX,
            None,
        );
        assert_eq!(
            rule.fix(&ctx).unwrap(),
            "Text \\][https://example.com/x](https://example.com/x) here\n"
        );
    }

    #[test]
    fn test_classify_link_prefix() {
        let free = |s: &str| matches!(classify_link_prefix(s, s.len()), LinkPrefix::Free);
        let bang = |s: &str| matches!(classify_link_prefix(s, s.len()), LinkPrefix::ActiveBang);
        let bracket = |s: &str| matches!(classify_link_prefix(s, s.len()), LinkPrefix::ActiveCloseBracket);

        assert!(free(""), "start of line binds to nothing");
        assert!(free("plain "));
        assert!(free("plain"));
        assert!(bang("hi!"));
        assert!(free("hi\\!"), "one backslash escapes the bang");
        assert!(bang("hi\\\\!"), "two backslashes escape each other, not the bang");
        assert!(free("hi\\\\\\!"), "three escape the bang again");
        assert!(bracket("[a]"));
        assert!(free("[a\\]"), "an escaped bracket closes no span");
        // A multi-byte character before the span must not be mistaken for either.
        assert!(free("café"));
        assert!(bang("café!"));
    }

    /// The link text must display the URL literally, so every character that is
    /// active there is escaped. Each case below was checked against the `@mdx-js/mdx`
    /// 3.x compiler: unescaped, a `*` pair becomes emphasis and `&amp;` decodes to a
    /// bare `&`, both dropping characters from the URL the reader sees. `_` and `~`
    /// happen to render literally today (intraword `_` is not emphasis, and MDX
    /// enables no strikethrough by default), but a `remark-gfm` pipeline is the norm
    /// in MDX projects, so they are escaped rather than left to the plugin set.
    #[test]
    fn test_mdx_link_text_escapes_characters_that_would_not_render_literally() {
        let rule = MD034NoBareUrls::default();
        let cases = [
            ("https://ex.com/a*b*c", "https://ex.com/a\\*b\\*c"),
            ("https://ex.com/a&amp;b", "https://ex.com/a\\&amp;b"),
            ("https://ex.com/a~b~c", "https://ex.com/a\\~b\\~c"),
            ("https://ex.com/a_b_c", "https://ex.com/a\\_b\\_c"),
        ];

        for (url, escaped_text) in cases {
            let content = format!("See {url} here\n");
            let ctx = crate::lint_context::LintContext::new(&content, crate::config::MarkdownFlavor::MDX, None);
            assert_eq!(
                rule.fix(&ctx).unwrap(),
                format!("See [{escaped_text}]({url}) here\n"),
                "MDX must escape the link text for {url}"
            );

            let standard_ctx =
                crate::lint_context::LintContext::new(&content, crate::config::MarkdownFlavor::Standard, None);
            assert_eq!(
                rule.fix(&standard_ctx).unwrap(),
                format!("See <{url}> here\n"),
                "Standard emits the autolink, which needs no escaping"
            );
        }
    }

    /// A `{...}` pair inside a URL makes MDX treat the span as a JSX expression, so
    /// the rule never reports it and no fix is offered. An UNMATCHED brace is not a
    /// complete expression, so it reaches the fix and must be escaped: left alone it
    /// is a hard MDX compile error ("expected a corresponding closing brace"), which
    /// would make the fix produce a document that no longer builds.
    #[test]
    fn test_mdx_braces_are_skipped_when_paired_and_escaped_when_not() {
        let rule = MD034NoBareUrls::default();

        let paired = "See https://ex.com/a{b}c here\n";
        let paired_ctx = crate::lint_context::LintContext::new(paired, crate::config::MarkdownFlavor::MDX, None);
        assert!(
            rule.check(&paired_ctx).unwrap().is_empty(),
            "a balanced brace pair is a JSX expression, which MD034 leaves alone"
        );

        let standard_ctx = crate::lint_context::LintContext::new(paired, crate::config::MarkdownFlavor::Standard, None);
        assert_eq!(
            rule.fix(&standard_ctx).unwrap(),
            "See <https://ex.com/a{b}c> here\n",
            "outside MDX the braces carry no meaning, so the URL is still reported"
        );

        for (url, escaped_text) in [
            ("https://ex.com/a{b", "https://ex.com/a\\{b"),
            ("https://ex.com/a}b", "https://ex.com/a\\}b"),
        ] {
            let content = format!("See {url} here\n");
            let ctx = crate::lint_context::LintContext::new(&content, crate::config::MarkdownFlavor::MDX, None);
            assert_eq!(
                rule.fix(&ctx).unwrap(),
                format!("See [{escaped_text}]({url}) here\n"),
                "an unmatched brace reaches the fix and must be escaped"
            );
        }
    }

    /// A bare link destination may only hold balanced parentheses: with an unmatched
    /// `(`, CommonMark rejects the link and renders no anchor at all. Unmatched
    /// closers never reach here (`trim_trailing_punctuation` strips those), so the
    /// angle-bracket destination is what covers the remaining case.
    #[test]
    fn test_mdx_unbalanced_open_paren_uses_an_angle_bracket_destination() {
        let rule = MD034NoBareUrls::default();

        let unbalanced = "Go to https://ex.com/a(b now\n";
        let ctx = crate::lint_context::LintContext::new(unbalanced, crate::config::MarkdownFlavor::MDX, None);
        assert_eq!(
            rule.fix(&ctx).unwrap(),
            "Go to [https://ex.com/a(b](<https://ex.com/a(b>) now\n"
        );

        let balanced = "Go to https://en.wikipedia.org/wiki/Foo_(bar) now\n";
        let ctx = crate::lint_context::LintContext::new(balanced, crate::config::MarkdownFlavor::MDX, None);
        assert_eq!(
            rule.fix(&ctx).unwrap(),
            "Go to [https://en.wikipedia.org/wiki/Foo\\_(bar)](https://en.wikipedia.org/wiki/Foo_(bar)) now\n",
            "balanced parens need no angle brackets"
        );
    }

    /// Everything the MDX branch emits must survive a second pass untouched,
    /// including the shapes whose escaping or angle brackets are unusual.
    #[test]
    fn test_mdx_fix_is_idempotent_and_stops_reporting() {
        let rule = MD034NoBareUrls::default();
        let content = "\
Plain http://localhost/ and www.example.com.

Mail user@example.com or see https://ex.com/a*b_c{d}e.

Parens https://ex.com/a(b and https://en.wikipedia.org/wiki/Foo_(bar).
";
        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::MDX, None);
        let fixed = rule.fix(&ctx).unwrap();
        assert_ne!(fixed, content, "the fix must actually rewrite this document");

        let fixed_ctx = crate::lint_context::LintContext::new(&fixed, crate::config::MarkdownFlavor::MDX, None);
        assert!(
            rule.check(&fixed_ctx).unwrap().is_empty(),
            "MDX must not re-report its own output: {:?}",
            rule.check(&fixed_ctx).unwrap()
        );
        assert_eq!(rule.fix(&fixed_ctx).unwrap(), fixed, "MDX fix must be idempotent");
    }

    /// The carve-out is confined to flavors that carry JSX. MDG in particular reaches
    /// its own fix-stripping branch unchanged.
    #[test]
    fn test_link_form_is_confined_to_jsx_flavors() {
        let rule = MD034NoBareUrls::default();
        let content = "Visit https://example.com today\n";

        for flavor in [
            crate::config::MarkdownFlavor::Standard,
            crate::config::MarkdownFlavor::MkDocs,
            crate::config::MarkdownFlavor::MyST,
            crate::config::MarkdownFlavor::Quarto,
            crate::config::MarkdownFlavor::Obsidian,
        ] {
            assert!(!flavor.supports_jsx(), "{flavor:?} is not a JSX flavor");
            let ctx = crate::lint_context::LintContext::new(content, flavor, None);
            assert_eq!(
                rule.fix(&ctx).unwrap(),
                "Visit <https://example.com> today\n",
                "{flavor:?} must keep the autolink form"
            );
        }

        let mdg_ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::MDG, None);
        assert_eq!(rule.check(&mdg_ctx).unwrap().len(), 1);
        assert!(rule.check(&mdg_ctx).unwrap()[0].fix.is_none());
        assert_eq!(rule.fix(&mdg_ctx).unwrap(), content);
    }

    #[test]
    fn test_escape_mdx_link_text_covers_every_active_character() {
        assert_eq!(escape_mdx_link_text("plain"), "plain");
        for ch in MDX_LINK_TEXT_ESCAPES {
            assert_eq!(escape_mdx_link_text(&ch.to_string()), format!("\\{ch}"));
        }
    }

    #[test]
    fn test_has_balanced_parens() {
        assert!(has_balanced_parens("https://ex.com/a"));
        assert!(has_balanced_parens("https://ex.com/(a)"));
        assert!(has_balanced_parens("https://ex.com/(a)(b)"));
        assert!(has_balanced_parens("https://ex.com/((a))"));
        assert!(!has_balanced_parens("https://ex.com/(a"));
        assert!(!has_balanced_parens("https://ex.com/a)"));
        assert!(
            !has_balanced_parens("https://ex.com/)a("),
            "equal counts are not balance"
        );
    }

    fn template_findings(content: &str, flavor: MarkdownFlavor) -> Vec<(usize, String, bool)> {
        let rule = MD034NoBareUrls::default();
        let ctx = crate::lint_context::LintContext::new(content, flavor, None);
        rule.check(&ctx)
            .unwrap()
            .into_iter()
            .map(|w| (w.line, w.message, w.fix.is_some()))
            .collect()
    }

    #[test]
    fn masked_scan_resumes_at_the_first_unprotected_line() {
        let prefix = "[Doc](https://example.org/{{ page\n.slug }})\n\n";
        let bare = "https://bare.example";
        let source = format!("{prefix}{bare}\n");
        let rule = MD034NoBareUrls::default();
        let ctx = LintContext::new(&source, MarkdownFlavor::Standard, None);
        let warnings = rule.check(&ctx).unwrap();
        assert_eq!(warnings.len(), 1);
        assert_eq!(warnings[0].line, 4);
        assert_eq!(
            warnings[0].fix.as_ref().unwrap().range,
            prefix.len()..prefix.len() + bare.len()
        );

        let fenced = format!("{prefix}~~~\n{bare}\n~~~\n");
        assert!(template_findings(&fenced, MarkdownFlavor::Standard).is_empty());
    }

    const TEMPLATED_DESTINATIONS: &[&str] = &[
        "[Slides](https://example.org/{{< meta talk-slug >}})",
        "[Slides](https://example.org/{{% meta talk-slug %}})",
        "[A](https://example.org/{{ page.slug }})",
        "[C](https://example.org/{% raw %}x{% endraw %})",
        "[Ref](https://example.org/{{< meta slug >}}/page \"Title\")",
        "[Ref](https://example.org/{{< meta slug >}}/page 'Title')",
        "[Ref]( https://example.org/{{< meta slug >}} )",
        "[Ref](<https://example.org/{{< meta slug >}}>)",
        "[Multi](https://example.org/{{< a x >}}/mid/{{< b y >}}.html)",
        "[Paren](https://example.org/{{< ref \"a(b\" >}}/c)",
        "![Img](https://example.org/{{< meta img >}}.png)",
        "[ref]: https://example.org/{{< meta talk-slug >}}",
        "[ref]: <https://example.org/{{< meta talk-slug >}}>",
        "[ref]: https://example.org/{{< meta talk-slug >}} \"Title\"",
        "<https://example.org/{{< meta talk-slug >}}>",
        "<https://example.org/{{ page.slug }}>",
        "- [Slides](https://example.org/{{< meta talk-slug >}})",
        "1. [Slides](https://example.org/{{< meta talk-slug >}})",
        "> [Slides](https://example.org/{{< meta talk-slug >}})",
        "> - [Slides](https://example.org/{{< meta talk-slug >}})",
        "> [ref]: https://example.org/{{< meta talk-slug >}}",
        "- [ref]: https://example.org/{{< meta talk-slug >}}",
        "[www](www.example.org/{{< meta talk-slug >}})",
        "<www.example.org/{{ page.slug }}>",
    ];

    #[test]
    fn test_templated_link_destination_is_not_bare() {
        for flavor in [MarkdownFlavor::Standard, MarkdownFlavor::Quarto] {
            for source in TEMPLATED_DESTINATIONS {
                let content = format!("# Doc\n\n{source}\n");
                let findings = template_findings(&content, flavor);
                assert!(
                    findings.is_empty(),
                    "templated link destination must not be reported ({flavor:?}): {source:?} -> {findings:?}"
                );
            }
        }
    }

    #[test]
    fn test_templated_url_in_code_span_or_link_text_is_not_reported() {
        for content in [
            "# Doc\n\n`https://example.org/{{ page.slug }}`\n",
            "# Doc\n\nText `start\nhttps://example.org/{{< a b >}}\nend` text\n",
            "# Doc\n\n[see https://example.org/{{ page.slug }} now](https://real.example.org)\n",
        ] {
            let findings = template_findings(content, MarkdownFlavor::Quarto);
            assert!(findings.is_empty(), "{content:?} -> {findings:?}");
        }
    }

    #[test]
    fn test_templated_destination_split_over_lines_is_not_bare() {
        for content in [
            "[a](https://example.org/{{< a b >}}\n\"title\")\n",
            "[a](https://example.org/{{< a b >}}\n)\n",
            "[a]: https://example.org/{{< a b >}}\n\"title\"\n",
            "> - [a](https://example.org/{{< a b >}}\n>   \"title\")\n",
            "[a]:\n  https://example.org/{{ b c }}\n",
            "> [a]:\n> https://example.org/{{ b c }}\n",
            "[a]: <https://example.org/{{ b c }}>\n",
            "[a](https://example.org/{{ b\nc }}/x)\n",
            "[a](https://example.org/{{< b\nc >}}/x \"t\")\n",
            "- [a]: https://example.org/{{ b\nc }}\n",
        ] {
            let findings = template_findings(content, MarkdownFlavor::Quarto);
            assert!(findings.is_empty(), "{content:?} -> {findings:?}");
        }
    }

    #[test]
    fn test_templated_url_in_prose_is_reported_whole_without_fix() {
        let cases = [
            (
                "Text https://example.org/{{< meta x >}} bare.",
                "https://example.org/{{< meta x >}}",
            ),
            (
                "Text https://example.org/{{ page.slug }} bare.",
                "https://example.org/{{ page.slug }}",
            ),
            (
                "Text https://example.org/{{< a x >}}/mid/{{< b y >}}.html bare.",
                "https://example.org/{{< a x >}}/mid/{{< b y >}}.html",
            ),
            (
                "Text https://example.org/{{< a x >}}/p?q=1#f, bare.",
                "https://example.org/{{< a x >}}/p?q=1#f",
            ),
            ("Text www.example.org/{{< a x >}} bare.", "www.example.org/{{< a x >}}"),
            (
                "Text https://example.org/{{ a b }}/(x{{ c d }}) bare.",
                "https://example.org/{{ a b }}/(x{{ c d }})",
            ),
            (
                "(see https://example.org/{{< a x >}})",
                "https://example.org/{{< a x >}}",
            ),
        ];
        for (content, url) in cases {
            let findings = template_findings(&format!("# Doc\n\n{content}\n"), MarkdownFlavor::Quarto);
            assert_eq!(
                findings,
                vec![(
                    3,
                    format!("URL without angle brackets or link formatting: '{url}'"),
                    false
                )],
                "{content:?}"
            );
        }
    }

    #[test]
    fn test_invalid_templated_destination_is_still_reported() {
        for content in [
            "[a]: https://example.org/{{< a b >}} \"t\" trailing",
            "[a](https://example.org/{{< a b >}} 'x)",
            "[a](https://example.org/{{< a b >}} trailing words",
            "word https://example.org/{{< a b >}}",
            "[a] https://example.org/{{< a b >}}",
            "word](https://example.org/{{< a b >}})",
            "plain line\nword](https://example.org/{{< a b >}})",
        ] {
            let findings = template_findings(&format!("# Doc\n\n{content}\n"), MarkdownFlavor::Quarto);
            assert_eq!(findings.len(), 1, "{content:?} -> {findings:?}");
            assert!(!findings[0].2, "a templated URL gets no fix: {content:?}");
        }
    }

    #[test]
    fn test_templated_url_outside_a_link_construct_is_still_reported() {
        for content in [
            "[^1]: https://ex.org/{{< a b >}}\n",
            "see x]: y\n[a]: https://ex.org/{{ a b }}\n",
            "`foo` is great\n[a]: https://ex.org/{{< a b >}}/x\n",
            "~5 items\n[a]: https://ex.org/{{< a b >}}/x\n",
            "#hashtag text\n[a]: https://ex.org/{{< a b >}}/x\n",
            "see x]:\n[a]: https://ex.org/{{ a b }}\n",
            "[^1]:\n    https://ex.org/{{ a b }}\n",
            "text\n[a]: https://ex.org/{{< a b >}}\n",
            "text\n[a]:\nhttps://ex.org/{{ a b }}\n",
            "if a < https://ex.org/{{ a b }}> ok\n",
        ] {
            let findings = template_findings(&format!("# Doc\n\n{content}"), MarkdownFlavor::Quarto);
            assert_eq!(findings.len(), 1, "{content:?} -> {findings:?}");
            assert!(!findings[0].2, "{content:?}");
        }
    }

    #[test]
    fn test_templated_definition_after_non_paragraph_line_is_not_bare() {
        for content in [
            "[x]: https://ex.org/a\n[a]: https://ex.org/{{< a b >}}\n",
            "# Head\n[a]: https://ex.org/{{< a b >}}\n",
            "```\ncode\n```\n[a]: https://ex.org/{{< a b >}}\n",
            "text\n\n[a]: https://ex.org/{{< a b >}}\n",
            "text\n- [a]: https://ex.org/{{< a b >}}\n",
            "<!-- c -->\n[a]: https://ex.org/{{ a b }}\n",
            "[a](\nhttps://ex.org/{{ a b }})\n",
            "see [the long\ntalk slides](https://ex.org/{{ a b }}) ok\n",
            "![alt text\nmore](https://ex.org/{{ a b }}.png)\n",
            "[x\ny](https://ex.org/{{ a b }}\n\"title\")\n",
            "- [a]\n  [b](https://ex.org/{{ a b }})\n",
            "> [a](\n> https://ex.org/{{ a b }}/x \"t\")\n",
            "<div>\nx\n</div>\n[a]: https://ex.org/{{ a b }}\n",
            "[a](https://ex.org/{{< a b >}}/x) and [b](https://ex.org/{{< c d >}}/y)\n",
        ] {
            let findings = template_findings(&format!("# Doc\n\n{content}"), MarkdownFlavor::Quarto);
            assert!(findings.is_empty(), "{content:?} -> {findings:?}");
        }
    }

    #[test]
    fn test_templated_urls_on_one_line_linear_complexity() {
        let time = |count: usize| {
            let content = format!("# Doc\n\n{}\n", "x https://ex.org/{{ a }}".repeat(count));
            let start = std::time::Instant::now();
            let findings = template_findings(&content, MarkdownFlavor::Quarto);
            assert_eq!(findings.len(), count);
            start.elapsed().as_secs_f64()
        };
        let small = time(1000).max(0.001);
        let large = time(4000);
        assert!(large / small < 12.0, "4x the URLs took {:.1}x the time", large / small);
    }

    #[test]
    fn test_templated_urls_next_to_a_long_line_linear_complexity() {
        let time = |neighbour_words: usize| {
            let content = format!(
                "# Doc\n\n{}\n{}\n",
                "word ".repeat(neighbour_words),
                "x https://ex.org/{{ a }}".repeat(400)
            );
            let start = std::time::Instant::now();
            let findings = template_findings(&content, MarkdownFlavor::Quarto);
            assert_eq!(findings.len(), 400);
            start.elapsed().as_secs_f64()
        };
        let short = time(10).max(0.002);
        let long = time(40000);
        assert!(
            long / short < 10.0,
            "a 4000x longer neighbouring line took {:.1}x the time",
            long / short
        );
    }

    #[test]
    fn test_many_templated_urls_on_one_line_linear_complexity() {
        let time = |count: usize| {
            let content = format!("# Doc\n\n{}\n", "x https://e.org/{{ a }} ".repeat(count));
            let start = std::time::Instant::now();
            let findings = template_findings(&content, MarkdownFlavor::Quarto);
            assert_eq!(findings.len(), count);
            start.elapsed().as_secs_f64()
        };
        let small = time(5000).max(0.002);
        let large = time(40000);
        assert!(large / small < 16.0, "8x the URLs took {:.1}x the time", large / small);
    }

    #[test]
    fn test_many_destinations_without_link_text_linear_complexity() {
        let time = |count: usize| {
            let content = format!("# Doc\n\n{}\n", "](https://e.org/{{ a }}".repeat(count));
            let start = std::time::Instant::now();
            let findings = template_findings(&content, MarkdownFlavor::Quarto);
            assert_eq!(findings.len(), count);
            start.elapsed().as_secs_f64()
        };
        let small = time(5000).max(0.002);
        let large = time(80000);
        assert!(large / small < 40.0, "16x the URLs took {:.1}x the time", large / small);
    }

    #[test]
    fn test_unterminated_titles_on_one_line_linear_complexity() {
        let time = |count: usize| {
            let content = format!("# Doc\n\n{}\n", "[a](https://e.org/{{ a }} (".repeat(count));
            let start = std::time::Instant::now();
            let _ = template_findings(&content, MarkdownFlavor::Quarto);
            start.elapsed().as_secs_f64()
        };
        let small = time(500).max(0.002);
        let large = time(4000);
        assert!(large / small < 16.0, "8x the links took {:.1}x the time", large / small);
    }

    #[test]
    fn test_templated_url_after_unrelated_line_is_still_reported() {
        for content in [
            "# Doc\n\nplain text\n  https://example.org/{{ b c }}\n",
            "# Doc\n\n[a]: https://example.org/x\n\nhttps://example.org/{{ b c }}\n",
            "# Doc\n\n[a]:\n  https://example.org/{{ b c }} trailing\n",
            "# Doc\n\nSee https://example.org/{{ b\nc }}/x there\n",
        ] {
            let findings = template_findings(content, MarkdownFlavor::Quarto);
            assert_eq!(findings.len(), 1, "{content:?} -> {findings:?}");
            assert!(!findings[0].2, "{content:?}");
        }
    }

    #[test]
    fn template_arguments_and_prose_keep_their_own_url_candidates() {
        let rule = MD034NoBareUrls::default();
        for address in [
            "https://example.org",
            "www.example.org",
            "mail@example.org",
            "xmpp:chat@example.org",
        ] {
            for text in [address.to_string(), format!("{{{{ {address} }}}}")] {
                let content = format!("Category: {{{{ page.slug }}}}\n\n{text}\n");
                let ctx = LintContext::new(&content, MarkdownFlavor::Standard, None);
                assert!(!ctx.jinja_ranges().is_empty());
                let warnings = rule.check(&ctx).unwrap();
                assert_eq!(warnings.len(), 1, "{content}");
                assert_eq!(warnings[0].line, 3);
                assert!(warnings[0].message.contains(address), "{content}");
            }
        }
        let ctx = LintContext::new("Category: {{ page.slug }}\n", MarkdownFlavor::Standard, None);
        assert!(rule.check(&ctx).unwrap().is_empty());
    }

    #[test]
    fn test_url_not_touching_a_template_is_unchanged() {
        let content = "# Doc\n\nSee https://example.org/plain and {{< meta x >}} next.\n";
        let findings = template_findings(content, MarkdownFlavor::Quarto);
        assert_eq!(
            findings,
            vec![(
                3,
                "URL without angle brackets or link formatting: 'https://example.org/plain'".to_string(),
                true
            )]
        );
        let content = "# Doc\n\nSee https://example.org/plain {{ page.slug }} then.\n";
        let findings = template_findings(content, MarkdownFlavor::Standard);
        assert_eq!(findings.len(), 1);
        assert!(findings[0].2, "the fix of an untemplated URL stays");
    }

    #[test]
    fn test_templated_url_continues_through_a_multiline_region() {
        let content = "# Doc\n\nSee https://ex.org/{{ a\nb }}/x tail\n";
        let ctx = crate::lint_context::LintContext::new(content, MarkdownFlavor::Standard, None);
        let warnings = MD034NoBareUrls::default().check(&ctx).unwrap();
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        let warning = &warnings[0];
        assert_eq!(
            (warning.line, warning.column, warning.end_line, warning.end_column),
            (3, 5, 4, 7)
        );
        assert!(
            warning.message.ends_with("'https://ex.org/{{ a\nb }}/x'"),
            "{warning:?}"
        );
        assert!(warning.fix.is_none());
    }

    #[test]
    fn test_templated_url_extension_respects_cjk_punctuation() {
        let rule = MD034NoBareUrls::with_cjk_punctuation(true);
        let content = "# Doc\n\n见https://example.org/{{< a b >}}/x。后文\n";
        let ctx = crate::lint_context::LintContext::new(content, MarkdownFlavor::Quarto, None);
        let result = rule.check(&ctx).unwrap();
        assert_eq!(result.len(), 1);
        assert!(
            result[0].message.ends_with("'https://example.org/{{< a b >}}/x'"),
            "{result:?}"
        );
    }

    #[test]
    fn test_template_syntax_inside_a_destination_does_not_end_the_link() {
        for content in [
            "[a](https://ex.org/{{< ref \"x]\" >}})\n",
            "[a](https://ex.org/{{< ref \"x)\" >}}/y)\n",
            "[a]: https://ex.org/{{< a b >}}\n  \"wrapped\n  title\"\n",
            "[one\ntwo\nthree](https://ex.org/{{ a b }})\n",
            "[a](https://ex.org/{{< meta \"é\" >}}/x)\n",
        ] {
            let findings = template_findings(&format!("# Doc\n\n{content}"), MarkdownFlavor::Quarto);
            assert!(findings.is_empty(), "{content:?} -> {findings:?}");
        }
    }

    #[test]
    fn test_templated_url_after_multibyte_region_keeps_source_columns() {
        let content = "# Doc\n\n{{ \"é\" }} https://ex.org/{{ é }} x\n";
        let ctx = crate::lint_context::LintContext::new(content, MarkdownFlavor::Standard, None);
        let warnings = MD034NoBareUrls::default().check(&ctx).unwrap();
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert_eq!((warnings[0].column, warnings[0].end_column), (11, 33));
        assert!(warnings[0].message.ends_with("'https://ex.org/{{ é }}'"));
    }

    #[test]
    fn test_url_inside_a_template_expression_is_still_reported() {
        let content = "# Doc\n\nA {{ include https://ex.org/x }} b\n";
        let findings = template_findings(content, MarkdownFlavor::Standard);
        assert_eq!(
            findings,
            vec![(
                3,
                "URL without angle brackets or link formatting: 'https://ex.org/x'".to_string(),
                true
            )]
        );
    }

    #[test]
    fn test_url_running_out_of_a_template_has_no_fix() {
        let content = "# Doc\n\nA {{ base https://ex.org}}/path b\n";
        let findings = template_findings(content, MarkdownFlavor::Standard);
        assert_eq!(
            findings,
            vec![(
                3,
                "URL without angle brackets or link formatting: 'https://ex.org}}/path'".to_string(),
                false
            )]
        );
    }

    #[test]
    fn test_position_cursor_matches_the_context_conversions() {
        let content = "# é\r\n\nab日c 🙂 d\n\nlast é";
        let ctx = crate::lint_context::LintContext::new(content, MarkdownFlavor::Standard, None);
        let offsets: Vec<usize> = (0..=content.len()).filter(|&i| content.is_char_boundary(i)).collect();
        let columns: Vec<(usize, usize)> = (1..=7).flat_map(|line| (1..=12).map(move |col| (line, col))).collect();
        for reverse in [false, true] {
            let mut cursor = PositionCursor::new(&ctx);
            let mut ordered = offsets.clone();
            let mut ordered_columns = columns.clone();
            if reverse {
                ordered.reverse();
                ordered_columns.reverse();
            }
            for &offset in &ordered {
                assert_eq!(
                    cursor.position_of(offset),
                    ctx.offset_to_line_col(offset),
                    "offset {offset}"
                );
            }
            for &(line, col) in &ordered_columns {
                assert_eq!(
                    cursor.byte_at(line, col),
                    ctx.line_column_byte_range(line, col).start,
                    "line {line} column {col}"
                );
            }
            // Alternating the two queries, including positions on a line
            // ending, continues from wherever the other one stopped.
            for &offset in &ordered {
                let (line, col) = ctx.offset_to_line_col(offset);
                assert_eq!(cursor.position_of(offset), (line, col), "offset {offset}");
                for column in [col, col + 1, col + 5] {
                    assert_eq!(
                        cursor.byte_at(line, column),
                        ctx.line_column_byte_range(line, column).start,
                        "line {line} column {column} after offset {offset}"
                    );
                }
            }
        }
    }

    #[test]
    fn test_url_holding_a_delimiter_inside_a_template_has_no_fix() {
        // Wrapping either URL would move a delimiter of the enclosing template
        // into the autolink, changing the template's structure.
        let content = "# Doc\n\n{{ https://ex.org/{{ a }}\n\n{{ https://ex.org/{{x}} }}\n";
        let findings = template_findings(content, MarkdownFlavor::Standard);
        assert_eq!(
            findings,
            vec![
                (
                    3,
                    "URL without angle brackets or link formatting: 'https://ex.org/{{'".to_string(),
                    false
                ),
                (
                    5,
                    "URL without angle brackets or link formatting: 'https://ex.org/{{x}}'".to_string(),
                    false
                ),
            ]
        );
        let ctx = crate::lint_context::LintContext::new(content, MarkdownFlavor::Standard, None);
        assert_eq!(MD034NoBareUrls::default().fix(&ctx).unwrap(), content);
    }

    #[test]
    fn test_templated_url_is_read_through_its_template_except_in_jsx() {
        let content = "# Doc\n\nBefore https://example.com/{{value}} after\n";
        let standard = template_findings(content, MarkdownFlavor::Standard);
        assert_eq!(standard.len(), 1, "{standard:?}");
        assert!(standard[0].2, "the whole URL fits in an autolink");
        let ctx = crate::lint_context::LintContext::new(content, MarkdownFlavor::Standard, None);
        assert_eq!(
            MD034NoBareUrls::default().fix(&ctx).unwrap(),
            "# Doc\n\nBefore <https://example.com/{{value}}> after\n"
        );
        // MDX reads braces as expressions, not templates, so the document is
        // checked as written, where a URL next to an expression is not reported.
        let mdx_content = format!("{content}\nhttps://ex.org/{{{{ a }}}}\n\n[s](https://ex.org/{{{{< a >}}}})\n");
        let mdx = template_findings(&mdx_content, MarkdownFlavor::MDX);
        assert_eq!(mdx, Vec::new());
    }

    #[test]
    fn test_email_next_to_template_is_unchanged() {
        let content = "# Doc\n\nMail me@example.org{{< a b >}} now.\n";
        let findings = template_findings(content, MarkdownFlavor::Quarto);
        assert_eq!(findings.len(), 1, "{findings:?}");
        assert!(findings[0].1.contains("me@example.org"), "{findings:?}");
    }
}

#[cfg(test)]
mod shared_url_scan_tests {
    use super::{cjk_marks, collect_urls, collect_urls_legacy};
    use proptest::prelude::*;

    #[test]
    fn crossing_domain_and_scheme_preserves_independent_cursors() {
        for line in [
            "WWW.example.com Www.example.com XMPP:user@example.com HTTPS://host HTTP://[::1]",
            "www.example.comhttps://example.comhttps://host/https://host/",
            "www.x.com/https://[::1]/https://foo",
            "<www.example.com/https://inner.com>",
            "xmpp:user@example.comhttps://host/https://host/",
            "（https://a.example/x、www.b.example/y）。",
            "xmpp:user@example.com/東京、xmpp:other@example.com/a）",
        ] {
            for cjk_punctuation in [false, true] {
                let mut expected = Vec::new();
                collect_urls_legacy(line, cjk_punctuation, &mut expected);
                let mut actual = Vec::new();
                collect_urls(line, cjk_punctuation.then(|| cjk_marks(line)).as_deref(), &mut actual);
                assert_eq!(actual, expected, "{line} (cjk-punctuation = {cjk_punctuation})");
            }
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(12000))]
        #[test]
        fn prefix_gated_scan_matches_independent_patterns(
            parts in prop::collection::vec(prop::sample::select(vec![
                "https://example.com", "http://localhost:80/a(b)?x=y#z",
                "ftps://host/a", "www.example.com", "www.a.com/path",
                "xmpp:user@example.com/path", "https://[::1]/path",
                "https://::1]", "https://host/a:b:c]", "https://host/",
                "WWW.", "Www.", "XMPP:", "HTTPS://", "HTTP://[",
                "https://", "www.", "xmpp:", "@", "://", "[", "]",
                "(", ")", "<", ">", "\"", "'", "`", "\\", "/", "?", "#",
                " ", "\n", "\t", "\r\n", "\u{a0}", "\u{2003}", "é", "中文", ":", ".", "_", "*",
                "、", "。", "：", "】", "（", "）", "」", "”", "（（", "））", "（https://", "）www.", "\u{3000}",
            ]), 0..40),
            // One setting per case rather than both, so the run time stays the same.
            cjk_punctuation in any::<bool>(),
        ) {
            let line = parts.concat();
            let mut expected = Vec::new();
            collect_urls_legacy(&line, cjk_punctuation, &mut expected);
            let mut actual = vec![(999, 999)];
            collect_urls(&line, cjk_punctuation.then(|| cjk_marks(&line)).as_deref(), &mut actual);
            prop_assert_eq!(actual, expected, "input: {:?}, cjk-punctuation: {}", line, cjk_punctuation);
        }
    }
}
