//! A fence inside an Obsidian comment can claim a visible fence as its
//! closer, or consume the entire note. Resolve that ambiguity before sharing
//! the parser's block, span and link positions with the rules.

use super::{MarkdownBody, ParsedDocument, PendingLinks, rumdl_parser_options_for};
use crate::lint_context::flavor_detection::compute_obsidian_comment_ranges;
use crate::utils::code_block_utils::{CodeBlockUtils, ParseResult, strip_enclosure};
use crate::utils::skip_context::{scan_html_comments, unterminated_comment_range};

struct Crossing {
    start: usize,
    close: usize,
    closing_text: usize,
    list_prefix: String,
}

fn first_crossing(text: &str, start: usize, parsed: &ParseResult) -> Option<Crossing> {
    let mut fences = parsed
        .code_block_details
        .iter()
        .filter(|block| block.is_fenced)
        .peekable();
    fences.peek()?;
    let mut html = scan_html_comments(text, &parsed.code_spans, &parsed.code_blocks, start);
    if let Some(range) = html
        .unterminated
        .and_then(|at| unterminated_comment_range(at, &parsed.html_blocks))
    {
        html.ranges.push(range);
    }
    let code = parsed.code_blocks.iter().chain(&parsed.code_spans).copied();
    let comments = compute_obsidian_comment_ranges(text, code, &html.ranges, start);
    for (open, end) in comments.ranges {
        while fences.peek()?.start < open {
            fences.next();
        }
        while fences.peek()?.start < end {
            let fence = fences.next()?;
            // A complete example already protects its contents and separates
            // paragraphs. Only a fence that consumes a delimiter needs repair.
            let Some(i) = text[fence.start..fence.end].find("%%") else {
                continue;
            };
            let close = fence.start + i;
            // In a fully enclosed example, e.g. a Mermaid diagram, %%
            // can itself be code. A standalone delimiter followed by a
            // paragraph break can instead separate two hidden examples.
            let after = text[close + 2..fence.end].trim_start_matches([' ', '\t', '\r']);
            if fence.closed
                && comments.unterminated != Some(open)
                && !after
                    .strip_prefix('\n')
                    .is_some_and(|line| line.trim_start_matches([' ', '\t', '\r']).starts_with('\n'))
            {
                continue;
            }
            let line = text[..close].rfind('\n').map_or(0, |i| i + 1);
            let prefix = strip_enclosure(&text[line..close + 2], &fence.enclosing).map_or(0, |p| p.pos);
            return Some(Crossing {
                start: fence.start,
                close,
                closing_text: (line + prefix).max(fence.start),
                list_prefix: enclosing_list_prefix(text, parsed, fence.start),
            });
        }
    }
    None
}

// Replay just the enclosing item markers so indentation after the closer is
// read relative to the same list. Several items can start on the same line.
fn enclosing_list_prefix(text: &str, parsed: &ParseResult, fence: usize) -> String {
    let mut result = String::new();
    let mut previous = None;
    for &(marker, end, content) in &parsed.list_items {
        if marker <= fence
            && fence < end
            && let Some(prefix) = text.get(..content)
        {
            let line = prefix.rfind('\n').map_or(0, |i| i + 1);
            if marker >= line {
                if let Some((start, len)) = previous
                    && start == line
                {
                    result.truncate(len);
                }
                previous = Some((line, result.len()));
                result.push_str(&prefix[line..]);
                result.push_str("x\n");
            }
        }
    }
    result
}

// After a hidden fence the original interpretation of later markers is
// unreliable, including which %% are literal code. Read ahead in doubling
// windows of complete lines to avoid parsing the entire remaining note for
// each conflict. The full parse below resolves the actual container extents.
fn next_crossing(source: &str, offsets: &[usize], previous: &Crossing) -> Option<Crossing> {
    let from = previous.close;
    let mut lines = 16;
    let first = offsets.partition_point(|&off| off <= from);
    loop {
        let end = offsets.get(first + lines).copied().unwrap_or(source.len());
        let suffix = &source[from..end];
        // Include the previous closer as ordinary paragraph text so a
        // marker immediately after it cannot open a block mid-line.
        if suffix[2..].contains("%%") && (suffix.contains("```") || suffix.contains("~~~")) {
            let text = format!("{}{suffix}", previous.list_prefix);
            let text = text.as_str();
            let starts: Vec<_> = std::iter::once(0)
                .chain(text.match_indices('\n').map(|(i, _)| i + 1))
                .collect();
            let body = MarkdownBody::new(text, &starts, 0);
            let options = rumdl_parser_options_for(text);
            let parsed = CodeBlockUtils::collect_code_blocks_and_spans(body, &starts, options, body.events(options));
            let prefix = previous.list_prefix.len();
            if let Some(mut crossing) = first_crossing(text, prefix + 2, &parsed) {
                crossing.start = from + (crossing.start - prefix);
                crossing.close = from + (crossing.close - prefix);
                crossing.closing_text = from + (crossing.closing_text - prefix);
                return Some(crossing);
            }
        }
        if end == source.len() {
            return None;
        }
        lines *= 2;
    }
}

impl<'a> ParsedDocument<'a> {
    pub(in crate::lint_context) fn resolve_obsidian_fences(
        self,
        source: &'a str,
        offsets: &[usize],
    ) -> (Self, Option<String>) {
        let body = MarkdownBody::new(source, offsets, self.front_matter_end);
        if !body.text().contains("%%") {
            return (self, None);
        }
        let Some(mut crossing) = first_crossing(source, body.start, &self.structure) else {
            return (self, None);
        };
        let mut masked = source.as_bytes().to_vec();
        let mut literal = Vec::new();
        loop {
            let Crossing {
                start,
                close,
                closing_text,
                ..
            } = crossing;
            // Keep every UTF-8 boundary and line ending. The hidden example
            // stays literal for prose rules, but supplies no editable fences.
            for byte in &mut masked[start..closing_text] {
                if byte.is_ascii() && !matches!(*byte, b'\r' | b'\n' | b'\t' | b'>') {
                    *byte = b' ';
                }
            }
            // Spaces before the closer could turn it into indented code.
            // Keep the list or quote prefix and give the rest ordinary text.
            for byte in &mut masked[closing_text..close] {
                if byte.is_ascii() {
                    *byte = b'x';
                }
            }
            let end = offsets[offsets.partition_point(|&off| off <= close) - 1];
            if start < end {
                // A fence can be the first content on a list marker line.
                // An empty marker could become a setext underline, losing
                // the container that owns the closer's indentation.
                let line = offsets[offsets.partition_point(|&off| off <= start) - 1];
                if !source[line..start]
                    .trim_matches(|c: char| c.is_whitespace() || c == '>')
                    .is_empty()
                {
                    masked[start] = b'x';
                }
                literal.push((start, end));
            }
            let Some(next) = next_crossing(source, offsets, &crossing) else {
                break;
            };
            crossing = next;
        }
        let masked = String::from_utf8(masked).expect("only ASCII bytes are masked");
        let body = MarkdownBody::new(&masked, offsets, self.front_matter_end);
        let mut parsed = ParsedDocument::parse_pulldown_observing_refs(body, offsets, |_, _| {}, None);
        parsed.structure.code_blocks.extend(literal);
        parsed.structure.code_blocks.sort_unstable();
        // Only link events borrow the temporary input. Keep their values
        // owned and read all source slices at the original offsets.
        let links = parsed.pending_links;
        let document = Self {
            pending_links: PendingLinks {
                content: source,
                events: links
                    .events
                    .into_iter()
                    .map(|(event, range)| (event.into_static(), range))
                    .collect(),
                ..links
            },
            ..parsed
        };
        (document, Some(masked))
    }
}
