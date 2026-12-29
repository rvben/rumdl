//! Source ranges for block events shared by structural rules. No source text
//! or inline events are retained. The primary parse and the fallback use the
//! same options and ignore unresolved links in the same way.

use crate::utils::code_block_utils::{Enclosure, OpenContainers, continued_depth, item_runs};
use pulldown_cmark::{Event, Tag, TagEnd};
use std::ops::Range;
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BlockKind {
    ItemStart,
    ItemEnd,
    QuoteStart,
    QuoteEnd,
    HeadingStart,
    ListStart,
    ListEnd,
    BlockStart,
    BlockEnd,
    Rule,
    Other,
}

impl BlockKind {
    pub(crate) fn of(event: &Event<'_>) -> Self {
        match event {
            Event::Start(Tag::Item) => Self::ItemStart,
            Event::End(TagEnd::Item) => Self::ItemEnd,
            Event::Start(Tag::BlockQuote(_)) => Self::QuoteStart,
            Event::End(TagEnd::BlockQuote(_)) => Self::QuoteEnd,
            Event::Start(Tag::Heading { .. }) => Self::HeadingStart,
            Event::Start(Tag::List(_)) => Self::ListStart,
            Event::End(TagEnd::List(_)) => Self::ListEnd,
            Event::Start(
                Tag::Paragraph
                | Tag::CodeBlock(_)
                | Tag::HtmlBlock
                | Tag::FootnoteDefinition(_)
                | Tag::DefinitionList
                | Tag::DefinitionListTitle
                | Tag::DefinitionListDefinition
                | Tag::Table(_)
                | Tag::TableHead
                | Tag::TableRow
                | Tag::TableCell
                | Tag::MetadataBlock(_),
            ) => Self::BlockStart,
            Event::End(
                TagEnd::Paragraph
                | TagEnd::Heading(_)
                | TagEnd::CodeBlock
                | TagEnd::HtmlBlock
                | TagEnd::FootnoteDefinition
                | TagEnd::DefinitionList
                | TagEnd::DefinitionListTitle
                | TagEnd::DefinitionListDefinition
                | TagEnd::Table
                | TagEnd::TableHead
                | TagEnd::TableRow
                | TagEnd::TableCell
                | TagEnd::MetadataBlock(_),
            ) => Self::BlockEnd,
            Event::Rule => Self::Rule,
            _ => Self::Other,
        }
    }
}

#[derive(Default)]
pub(crate) struct BlockFacts {
    // Preserve a single separator for consecutive uninteresting events: MD065
    // asks whether a rule is the event immediately after an item opens.
    pub(crate) events: Vec<(BlockKind, Range<usize>)>,
    pub(in crate::lint_context) has_footnote_definition: bool,
    outer_item_ranges: OnceLock<Vec<Range<usize>>>,
    containers: OnceLock<Vec<Container>>,
}

/// A quote or a list item.
struct Container {
    kind: BlockKind,
    range: Range<usize>,
    /// The index of the quote or item directly around this one.
    parent: Option<usize>,
}

impl BlockFacts {
    pub(crate) fn push(&mut self, event: &Event<'_>, range: &Range<usize>) {
        self.has_footnote_definition |= matches!(event, Event::Start(Tag::FootnoteDefinition(_)));
        let kind = BlockKind::of(event);
        if kind != BlockKind::Other || self.events.last().is_none_or(|(last, _)| *last != BlockKind::Other) {
            self.events
                .push((kind, if kind == BlockKind::Other { 0..0 } else { range.clone() }));
        }
    }

    pub(crate) fn overlaps_list_item(&self, source: Range<usize>) -> bool {
        self.outer_item_overlapping(source).is_some()
    }

    pub(crate) fn outer_item_overlapping(&self, source: Range<usize>) -> Option<&Range<usize>> {
        let ranges = self.outer_item_ranges.get_or_init(|| {
            // Items are nested or disjoint. Keep the outermost ranges in source order.
            let mut ranges: Vec<Range<usize>> = Vec::new();
            for (kind, range) in &self.events {
                if *kind == BlockKind::ItemStart && ranges.last().is_none_or(|outer| outer.end <= range.start) {
                    ranges.push(range.clone());
                }
            }
            ranges
        });
        let index = ranges.partition_point(|item| item.start < source.end);
        index
            .checked_sub(1)
            .map(|i| &ranges[i])
            .filter(|item| item.end > source.start)
    }

    /// The quotes and list items of `content` that `line`, with a block at `offset`, stands
    /// in, outermost first.
    pub(crate) fn enclosing(&self, content: &str, offset: usize, line: &str) -> Vec<Enclosure> {
        let containers = self.containers.get_or_init(|| self.nested_containers());
        let mut around = Vec::new();
        let mut next = containers
            .partition_point(|container| container.range.start <= offset)
            .checked_sub(1);
        while let Some(container) = next.map(|index| &containers[index]) {
            if container.range.contains(&offset) {
                around.push(container);
            }
            next = container.parent;
        }
        let mut open = OpenContainers::default();
        for container in around.into_iter().rev() {
            if container.kind == BlockKind::QuoteStart {
                open.open_quote(content, &container.range);
            } else {
                open.open_item(content, &container.range);
            }
        }
        let mut enclosing = open.enclosing();
        // A line that continues no more than these containers ends the ones within.
        enclosing.truncate(continued_depth(line, &enclosing, &item_runs(&enclosing)));
        enclosing
    }

    /// The quotes and list items in source order.
    fn nested_containers(&self) -> Vec<Container> {
        let mut containers: Vec<Container> = Vec::new();
        let mut innermost: Option<usize> = None;
        for (kind, range) in &self.events {
            if !matches!(kind, BlockKind::QuoteStart | BlockKind::ItemStart) {
                continue;
            }
            while let Some(index) = innermost.filter(|&index| containers[index].range.end <= range.start) {
                innermost = containers[index].parent;
            }
            containers.push(Container {
                kind: *kind,
                range: range.clone(),
                parent: innermost,
            });
            innermost = Some(containers.len() - 1);
        }
        containers
    }

    pub(crate) fn parse(body: super::MarkdownBody<'_>) -> Self {
        let mut facts = Self::default();
        for (event, range) in body.events(crate::utils::parser_options::rumdl_parser_options_for(body.text())) {
            facts.push(&event, &range);
        }
        facts
    }
}

#[cfg(test)]
#[test]
fn a_container_that_has_ended_is_around_none() {
    let facts = BlockFacts::parse(super::MarkdownBody::new(
        "- a\n  - b\n  - c\n    > d\n- e\n\n> f\n",
        &[0],
        0,
    ));
    let parents: Vec<_> = facts.nested_containers().iter().map(|one| one.parent).collect();
    assert_eq!(parents, [None, Some(0), Some(0), Some(2), None, None]);
}
