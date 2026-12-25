//! Markdown that shares a line with the code of a Hugo `highlight` shortcode.
//!
//! Such a line is recorded as code, since no rule can rewrite it safely, but the
//! rest of the document still depends on the headings and references in it.

use super::LintContext;
use crate::utils::parser_options::{MarkdownBody, rumdl_parser_options_for};
use crate::utils::shortcode_utils::MaskedBodies;
use pulldown_cmark::{Event, LinkType, Tag};
use std::ops::Range;

#[derive(Default)]
pub(crate) struct HighlightNeighbors {
    /// Where each heading that is not in [`LintContext::headings`] starts, and its
    /// level, in document order.
    pub(crate) headings: Vec<(usize, usize)>,
    /// The labels of references that have a definition, with the `^` of a footnote.
    pub(crate) references: Vec<String>,
    /// Where each footnote reference on a line recorded as code starts, sorted.
    footnote_references: Vec<usize>,
    /// The number of each line recorded as code that a footnote definition starts
    /// on, sorted.
    footnote_definitions: Vec<usize>,
}

impl HighlightNeighbors {
    pub(super) fn read(ctx: &LintContext<'_>) -> Self {
        let mut neighbors = Self::default();
        if ctx.highlight_breaks.is_empty() {
            return neighbors;
        }
        let bodies = ctx.highlight_breaks.iter().chain(&ctx.highlight_spans).copied();
        let bodies = MaskedBodies::new(ctx.content, ctx.parser_input(), bodies);
        let restore = |range: &Range<usize>, id: &str| match bodies.restore(range.clone(), [id]) {
            Some([id]) => id,
            None => id.to_string(),
        };
        let body = MarkdownBody::new(ctx.parser_input(), &ctx.line_offsets, ctx.front_matter_end);
        for (event, range) in body.events(rumdl_parser_options_for(body.text())) {
            match event {
                Event::Start(Tag::Heading { level, .. }) => {
                    let mut lines = line_numbers(ctx, &range);
                    if touches_code(ctx, &range) && !lines.any(|line| ctx.heading_on_line(line).is_some()) {
                        neighbors.headings.push((range.start, level as usize));
                    }
                }
                Event::Start(Tag::Link { link_type, id, .. } | Tag::Image { link_type, id, .. })
                    if matches!(
                        link_type,
                        LinkType::Reference | LinkType::Collapsed | LinkType::Shortcut
                    ) && shares_a_line_with_code(ctx, &range) =>
                {
                    neighbors.references.push(restore(&range, &id));
                }
                Event::FootnoteReference(id) if shares_a_line_with_code(ctx, &range) => {
                    neighbors.references.push(format!("^{}", restore(&range, &id)));
                    neighbors.footnote_references.push(range.start);
                }
                Event::Start(Tag::FootnoteDefinition(_)) => {
                    let line = ctx.line_number_at_offset(range.start);
                    if ctx.lines[line - 1].in_code_block {
                        neighbors.footnote_definitions.push(line);
                    }
                }
                _ => {}
            }
        }
        neighbors
    }

    pub(super) fn has_footnote_reference(&self, start: usize) -> bool {
        self.footnote_references.binary_search(&start).is_ok()
    }

    pub(super) fn has_footnote_definition(&self, line: usize) -> bool {
        self.footnote_definitions.binary_search(&line).is_ok()
    }
}

fn line_numbers(ctx: &LintContext<'_>, range: &Range<usize>) -> std::ops::RangeInclusive<usize> {
    let last = range.end.saturating_sub(1).max(range.start);
    ctx.line_number_at_offset(range.start)..=ctx.line_number_at_offset(last)
}

/// Whether code that spans lines starts, continues or ends in `range`.
fn touches_code(ctx: &LintContext<'_>, range: &Range<usize>) -> bool {
    let next = ctx.highlight_breaks.partition_point(|&(_, end)| end < range.start);
    ctx.highlight_breaks
        .get(next)
        .is_some_and(|&(start, _)| start <= range.end)
}

fn shares_a_line_with_code(ctx: &LintContext<'_>, range: &Range<usize>) -> bool {
    let lines = line_numbers(ctx, range);
    let start = ctx.line_offsets[lines.start() - 1];
    let end = ctx.line_offsets.get(*lines.end()).copied().unwrap_or(ctx.content.len());
    touches_code(ctx, &(start..end))
}
