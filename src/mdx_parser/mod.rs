//! Internal MDX parser, adapted from markdown-rs 1.0.0 (MIT).
//!
//! See README.md for provenance and the changes maintained here.

// Preserve upstream visibility and unused parser capabilities to keep the
// imported source easy to compare with upstream. This is a private module.
#![forbid(unsafe_code)]
#![allow(dead_code, unreachable_pub, unused_imports)]
// Keep upstream code mechanically comparable instead of mixing stylistic
// modernization into the parser import.
#![allow(
    clippy::box_collection,
    clippy::collapsible_if,
    clippy::implicit_saturating_sub,
    clippy::manual_is_multiple_of,
    clippy::manual_pattern_char_comparison,
    clippy::manual_repeat_n,
    clippy::uninlined_format_args,
    clippy::unnecessary_map_or
)]

mod configuration;
mod construct;
mod event;
pub mod mdast;
pub mod message;
mod parser;
mod resolve;
mod state;
mod subtokenize;
mod to_mdast;
mod tokenizer;
pub mod unist;
mod util;

pub use configuration::{Constructs, ParseOptions};
pub(crate) use parser::{DocumentLabels, sorted_labels};
pub(crate) use util::character_reference::{decode_named, decode_numeric};
pub use util::mdx::{
    EsmParse as MdxEsmParse, ExpressionKind as MdxExpressionKind, ExpressionParse as MdxExpressionParse,
    Signal as MdxSignal,
};

pub fn to_mdast(value: &str, options: &ParseOptions) -> Result<mdast::Node, message::Message> {
    let (events, parse_state) = parser::parse(value, options, DocumentLabels::default())?;
    to_mdast::compile(&events, parse_state.bytes)
}

#[derive(Default)]
pub(crate) struct CommonMarkSpans {
    pub(crate) html: Vec<core::ops::Range<usize>>,
    pub(crate) code: Vec<core::ops::Range<usize>>,
    /// End of the innermost heading, item or quote around each HTML
    /// range. Closing that container can implicitly close a pre element.
    html_container_ends: Vec<usize>,
}

impl CommonMarkSpans {
    pub(crate) fn html_container_end(&self, byte: usize) -> Option<usize> {
        let i = self.html.partition_point(|range| range.end <= byte);
        self.html
            .get(i)
            .filter(|range| range.contains(&byte))
            .map(|_| self.html_container_ends[i])
    }
}

/// Source passed through as HTML in place. Tags in image labels become
/// alt text, and footnote definitions can move to the end of the document.
pub(crate) fn commonmark_html_ranges(value: &str, options: &ParseOptions) -> Result<CommonMarkSpans, message::Message> {
    use event::{Kind, Name};

    let (events, _) = parser::parse(value, options, DocumentLabels::default())?;
    let mut ranges = CommonMarkSpans::default();
    let mut hidden = 0;
    let mut start = 0;
    let mut containers = Vec::new();
    let mut pending = Vec::new();
    for event in events {
        match (event.kind, event.name) {
            (Kind::Enter, Name::HeadingAtx | Name::HeadingSetext | Name::BlockQuote | Name::ListItem) => {
                containers.push(pending.len());
            }
            (Kind::Exit, Name::HeadingAtx | Name::HeadingSetext | Name::BlockQuote | Name::ListItem) => {
                if let Some(first) = containers.pop() {
                    // Each range belongs to its innermost container only.
                    for i in pending.drain(first..) {
                        ranges.html_container_ends[i] = event.point.index;
                    }
                }
            }
            (Kind::Enter, Name::Image | Name::GfmFootnoteDefinition) => hidden += 1,
            (Kind::Exit, Name::Image | Name::GfmFootnoteDefinition) => hidden -= 1,
            (Kind::Enter, Name::HtmlFlow | Name::HtmlText | Name::CodeText) => start = event.point.index,
            (Kind::Exit, Name::HtmlFlow | Name::HtmlText) if hidden == 0 => {
                if !containers.is_empty() {
                    pending.push(ranges.html.len());
                }
                ranges.html_container_ends.push(value.len());
                ranges.html.push(start..event.point.index);
            }
            (Kind::Exit, Name::CodeText) => ranges.code.push(start..event.point.index),
            _ => {}
        }
    }
    Ok(ranges)
}

#[cfg(test)]
mod tests;

// Keep the renderer available only as an oracle for upstream regression tests.
#[cfg(test)]
mod to_html;
#[cfg(test)]
pub use configuration::{CompileOptions, Options};
#[cfg(test)]
pub use util::line_ending::LineEnding;

#[cfg(test)]
pub fn to_html(value: &str) -> alloc::string::String {
    to_html_with_options(value, &Options::default()).unwrap()
}

#[cfg(test)]
pub fn to_html_with_options(value: &str, options: &Options) -> Result<alloc::string::String, message::Message> {
    let (events, parse_state) = parser::parse(value, &options.parse, DocumentLabels::default())?;
    Ok(to_html::compile(&events, parse_state.bytes, &options.compile))
}

#[cfg(test)]
mod mdx_collect_tests;
#[cfg(test)]
mod mdx_parse_budget_tests;
#[cfg(test)]
mod pending_regressions;

pub(crate) struct ParsedMdx {
    pub root: mdast::Node,
    pub attribute_ranges: alloc::vec::Vec<(usize, usize)>,
    /// Source ranges including the opening ![ and closing ], in source order.
    pub image_labels: alloc::vec::Vec<(usize, usize)>,
    /// Fenced code opener offsets paired with whether a closer was tokenized.
    pub fences: alloc::vec::Vec<(usize, bool)>,
}

/// Preserve source facts the AST does not encode. Attribute values can omit
/// indentation, and a code node alone does not say whether its fence closed.
pub(crate) fn parse_with_source_facts(
    value: &str,
    options: &ParseOptions,
    document_labels: DocumentLabels<'_>,
) -> Result<ParsedMdx, message::Message> {
    use event::{Kind, Name};

    let (events, parse_state) = parser::parse(value, options, document_labels)?;
    let root = to_mdast::compile(&events, parse_state.bytes)?;
    let mut attribute_ranges = alloc::vec::Vec::new();
    let mut label_starts = alloc::vec::Vec::new();
    let mut image_labels = alloc::vec::Vec::new();
    let mut fences = alloc::vec::Vec::new();
    let mut attribute_start = 0;
    let mut fence_start = 0;
    let mut fence_count = 0;
    for event in &events {
        match (&event.kind, &event.name) {
            // Image nodes flatten nested labels and decode their text. Pair
            // the label tokens while their original boundaries are available.
            (Kind::Enter, Name::Label) => label_starts.push(event.point.index),
            (Kind::Exit, Name::Label) => {
                if let Some(start) = label_starts.pop()
                    && value[start..].starts_with("![")
                {
                    image_labels.push((start, event.point.index));
                }
            }
            // Attribute-expression bodies are opaque JavaScript, so these tokens
            // never nest even when the JavaScript itself contains JSX.
            (Kind::Enter, Name::MdxJsxTagAttributeExpression | Name::MdxJsxTagAttributeValueExpression) => {
                attribute_start = event.point.index;
            }
            (Kind::Exit, Name::MdxJsxTagAttributeExpression | Name::MdxJsxTagAttributeValueExpression) => {
                attribute_ranges.push((attribute_start, event.point.index));
            }
            (Kind::Enter, Name::CodeFenced) => {
                fence_start = event.point.index;
                fence_count = 0;
            }
            (Kind::Enter, Name::CodeFencedFence) => fence_count += 1,
            (Kind::Exit, Name::CodeFenced) => fences.push((fence_start, fence_count == 2)),
            _ => {}
        }
    }
    // Nested image labels close before their parents.
    image_labels.sort_unstable();
    Ok(ParsedMdx {
        root,
        attribute_ranges,
        image_labels,
        fences,
    })
}
