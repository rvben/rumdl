//! Conservative source regions where a text rewrite or suggestion can change a
//! reference label instead of ordinary prose.
use crate::lint_context::LintContext;
use crate::utils::parser_options::rumdl_parser_options_for;
use pulldown_cmark::{Event, Parser, Tag};
use std::ops::Range;

pub(super) fn reference_ranges(ctx: &LintContext) -> Vec<Range<usize>> {
    let mut ranges: Vec<_> = ctx.broken_links().iter().map(|link| link.span.clone()).collect();
    if ctx.content.contains("[^") {
        ranges.extend(
            Parser::new_ext(ctx.parser_input(), rumdl_parser_options_for(ctx.content))
                .into_offset_iter()
                .filter_map(|(event, span)| {
                    matches!(
                        event,
                        Event::FootnoteReference(_) | Event::Start(Tag::FootnoteDefinition(_))
                    )
                    .then_some(span)
                }),
        );
    }
    ranges.sort_unstable_by_key(|range| range.start);
    let mut merged: Vec<Range<usize>> = Vec::new();
    for range in ranges {
        if let Some(last) = merged.last_mut()
            && range.start <= last.end
        {
            last.end = last.end.max(range.end);
        } else {
            merged.push(range);
        }
    }
    merged
}

pub(super) fn in_ranges(ranges: &[Range<usize>], offset: usize) -> bool {
    let index = ranges.partition_point(|range| range.start <= offset);
    index > 0 && offset < ranges[index - 1].end
}

/// The parser's bare-URL ranges do not cover every GFM autolink, notably
/// www-prefixed ones. A URL-like token is not an ordinary prose token.
pub(super) fn url_like(token: &str) -> bool {
    token.contains('@') || token.contains("://") || token.as_bytes().windows(4).any(|w| w.eq_ignore_ascii_case(b"www."))
}
