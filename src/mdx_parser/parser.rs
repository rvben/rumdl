//! Turn bytes of markdown into events.

use crate::mdx_parser::ParseOptions;
use crate::mdx_parser::event::{Event, Point};
use crate::mdx_parser::message;
use crate::mdx_parser::state::{Name as StateName, State};
use crate::mdx_parser::subtokenize::subtokenize;
use crate::mdx_parser::tokenizer::Tokenizer;
use alloc::{string::String, vec, vec::Vec};
use core::cell::Cell;

/// Sorted, normalized labels from the document containing a parsed fragment.
#[derive(Clone, Copy, Debug, Default)]
pub struct DocumentLabels<'a> {
    pub references: &'a [String],
    pub footnotes: &'a [String],
}

pub fn sorted_labels<'a>(ids: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut labels: Vec<_> = ids
        .map(crate::mdx_parser::util::normalize_identifier::normalize_identifier)
        .collect();
    labels.sort_unstable();
    labels.dedup();
    labels
}

/// Info needed, in all content types, when parsing markdown.
///
/// Importantly, this contains a set of known definitions.
/// It also references the input value as bytes (`u8`).
#[derive(Debug)]
pub struct ParseState<'a> {
    /// Configuration.
    pub options: &'a ParseOptions,
    /// Bytes of MDX expressions and ESM that may still be read, if limited.
    pub mdx_parse_budget: Option<Cell<usize>>,
    /// List of chars.
    pub bytes: &'a [u8],
    /// Set of defined definition identifiers.
    pub definitions: Vec<String>,
    /// Sorted, normalized definitions supplied by the document owning this fragment.
    pub document_labels: DocumentLabels<'a>,
    /// Set of defined GFM footnote definition identifiers.
    pub gfm_footnote_definitions: Vec<String>,
}

impl ParseState<'_> {
    pub fn has_definition(&self, id: &str) -> bool {
        let compare = |known: &String| known.as_str().cmp(id);
        self.definitions.binary_search_by(compare).is_ok()
            || self.document_labels.references.binary_search_by(compare).is_ok()
    }
}

/// Turn a string of markdown into events.
///
/// Passes the bytes back so the compiler can access the source.
pub fn parse<'a>(
    value: &'a str,
    options: &'a ParseOptions,
    document_labels: DocumentLabels<'a>,
) -> Result<(Vec<Event>, ParseState<'a>), message::Message> {
    let bytes = value.as_bytes();

    let mut parse_state = ParseState {
        options,
        bytes,
        mdx_parse_budget: options
            .mdx_parse_budget_factor
            .map(|factor| Cell::new(factor.saturating_mul(bytes.len()))),
        definitions: vec![],
        document_labels,
        gfm_footnote_definitions: vec![],
    };

    let start = Point {
        line: 1,
        column: 1,
        index: 0,
        vs: 0,
    };
    let mut tokenizer = Tokenizer::new(start, &parse_state);

    let state = tokenizer.push(
        (0, 0),
        (parse_state.bytes.len(), 0),
        State::Next(StateName::DocumentStart),
    );
    let mut result = tokenizer.flush(state, true)?;
    let mut events = tokenizer.events;

    loop {
        // Sorted and unique, so `label_end` can binary search them.
        let fn_defs = &mut parse_state.gfm_footnote_definitions;
        let defs = &mut parse_state.definitions;
        if !result.gfm_footnote_definitions.is_empty() {
            fn_defs.append(&mut result.gfm_footnote_definitions);
            fn_defs.sort_unstable();
            fn_defs.dedup();
        }
        if !result.definitions.is_empty() {
            defs.append(&mut result.definitions);
            defs.sort_unstable();
            defs.dedup();
        }

        if result.done {
            return Ok((events, parse_state));
        }

        result = subtokenize(&mut events, &parse_state, None)?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fragment_borrows_document_definitions() {
        let definitions: Vec<_> = (0..600).map(|i| format!("REF{i:03}")).collect();
        let options = ParseOptions::default();
        let (_, state) = parse(
            "[ref500] and [local]\n\n[local]: /help",
            &options,
            DocumentLabels {
                references: &definitions,
                footnotes: &[],
            },
        )
        .unwrap();
        assert!(core::ptr::eq(state.document_labels.references, definitions.as_slice()));
        assert_eq!(state.definitions, ["LOCAL"]);
        assert!(state.has_definition("REF500"));
        assert!(!state.has_definition("MISSING"));
    }
}
