//! The native source and list preparation, before derived collections finish.
//!
//! This is a restricted view, not an incomplete `LintContext`. In particular,
//! table/list membership flags are settled by completion and are not inputs
//! of the native continuation algorithm.

use crate::utils::code_block_utils::CodeBlockUtils;

use super::{CodeBlockDetail, InlineConfig, LineInfo, LintContext, ListBlock, MarkdownFlavor, OnceLock};

pub(crate) struct NativePreparedStructure<'a> {
    pub(super) content: &'a str,
    pub(super) flavor: MarkdownFlavor,
    pub(super) line_offsets: Vec<usize>,
    pub(super) code_blocks: Vec<(usize, usize)>,
    pub(super) code_block_details: Vec<CodeBlockDetail>,
    pub(super) colon_fence_details: Vec<CodeBlockDetail>,
    pub(super) lines: Vec<LineInfo>,
    pub(super) list_blocks: Vec<ListBlock>,
    pub(super) html_block_lines: Vec<std::ops::Range<usize>>,
    pub(super) inline_code_ranges: Vec<(usize, usize)>,
    pub(super) code_span_ranges: Vec<(usize, usize)>,
    pub(crate) inline_config: InlineConfig,
    /// The code of each `highlight` shortcode written on one line.
    pub(super) highlight_spans: Vec<(usize, usize)>,
    pub(super) template_literals: Vec<(usize, usize)>,
    pub(super) obsidian: super::ObsidianFenceInput,
    pub(super) front_matter_end: usize,
    pub(super) code_spans_without_math_cache: OnceLock<Vec<(usize, usize)>>,

    pub(super) parser_has_math: bool,
}

/// Inputs of the native continuation algorithm. Borrowing these facts keeps
/// their source revision and cannot initialize links, references or tables.
pub(crate) struct NativeListSource<'a, 's> {
    pub(crate) content: &'s str,
    /// See [`LintContext::parser_input`].
    parser_input: &'s str,
    pub(crate) flavor: MarkdownFlavor,
    pub(crate) lines: &'a [LineInfo],
    pub(crate) list_blocks: &'a [ListBlock],
    pub(crate) code_block_details: &'a [CodeBlockDetail],
    colon_fence_details: &'a [CodeBlockDetail],
    fenced_blocks: OnceLock<FencedBlockIndex>,
    html_block_lines: &'a [std::ops::Range<usize>],
    offsets: &'a [usize],
    inline_code_ranges: &'a [(usize, usize)],
    code_span_ranges: &'a [(usize, usize)],
    inline_config: &'a InlineConfig,
    front_matter_end: usize,
    has_dollar: bool,
    without_math: &'a OnceLock<Vec<(usize, usize)>>,

    parser_has_math: bool,
}

/// Per-view fence queries, initialized only when a continuation candidate looks
/// like a fence. Neither ordinary prose nor other users of this view pay for
/// indexing the blocks.
#[derive(Default)]
struct FencedBlockIndex {
    /// First fenced detail opening on each line, preserving source-vector order.
    openers: std::collections::HashMap<usize, usize>,
    /// Sorted starts paired with the largest end seen up to that start.
    ranges: Vec<(usize, usize)>,
}

impl NativePreparedStructure<'_> {
    #[cfg(test)]
    pub(crate) fn list_source(&self) -> NativeListSource<'_, '_> {
        NativeListSource {
            content: self.content,
            parser_input: self.content,
            flavor: self.flavor,
            lines: &self.lines,
            list_blocks: &self.list_blocks,
            code_block_details: &self.code_block_details,
            colon_fence_details: &self.colon_fence_details,
            fenced_blocks: OnceLock::new(),
            html_block_lines: &self.html_block_lines,
            offsets: &self.line_offsets,
            inline_code_ranges: &self.inline_code_ranges,
            code_span_ranges: &self.code_span_ranges,
            inline_config: &self.inline_config,
            front_matter_end: self.front_matter_end,
            has_dollar: self.content.contains('$'),
            without_math: &self.code_spans_without_math_cache,

            parser_has_math: self.parser_has_math,
        }
    }
}

impl LintContext<'_> {
    pub(crate) fn native_list_source(&self) -> NativeListSource<'_, '_> {
        NativeListSource {
            content: self.content,
            parser_input: self.parser_input(),
            flavor: self.flavor,
            lines: &self.lines,
            list_blocks: &self.list_blocks,
            code_block_details: &self.code_block_details,
            colon_fence_details: &self.colon_fence_details,
            fenced_blocks: OnceLock::new(),
            html_block_lines: &self.html_block_lines,
            offsets: &self.line_offsets,
            inline_code_ranges: &self.inline_code_ranges,
            code_span_ranges: &self.code_span_byte_ranges,
            inline_config: &self.inline_config,
            front_matter_end: self.front_matter_end,
            has_dollar: self.has_char('$'),
            without_math: &self.code_spans_without_math_cache,

            parser_has_math: self.parser_has_math,
        }
    }
}

pub(super) fn offset_to_line_col(content: &str, offsets: &[usize], offset: usize) -> (usize, usize) {
    match offsets.binary_search(&offset) {
        Ok(line) => (line + 1, 1),
        Err(line) => {
            let line_start = offsets.get(line.wrapping_sub(1)).copied().unwrap_or(0);
            let column = super::byte_to_char_count(&content[line_start..], offset.saturating_sub(line_start));
            (line, column)
        }
    }
}

impl NativeListSource<'_, '_> {
    pub(crate) fn line_holds_html_block(&self, line_idx: usize) -> bool {
        let run = self.html_block_lines.partition_point(|run| run.end <= line_idx);
        self.html_block_lines
            .get(run)
            .is_some_and(|run| run.contains(&line_idx))
    }

    pub(crate) fn line_info(&self, line: usize) -> Option<&LineInfo> {
        line.checked_sub(1).and_then(|index| self.lines.get(index))
    }

    pub(crate) fn offset_to_line_col(&self, offset: usize) -> (usize, usize) {
        offset_to_line_col(self.content, self.offsets, offset)
    }

    pub(crate) fn line_number_at_offset(&self, offset: usize) -> usize {
        self.offsets.partition_point(|&start| start <= offset)
    }

    /// The opening line of every fenced block, and the other lines inside one.
    pub(crate) fn fence_lines(
        &self,
        line_count: usize,
    ) -> (std::collections::BTreeSet<usize>, std::collections::BTreeSet<usize>) {
        let last_line = line_count.saturating_sub(1);
        let line_of = |offset: usize| self.offset_to_line_col(offset).0.saturating_sub(1).min(last_line);
        let mut openers = std::collections::BTreeSet::new();
        let mut inside = std::collections::BTreeSet::new();
        for block in self.code_block_details.iter().filter(|b| b.is_fenced) {
            let first = line_of(block.start);
            let last = line_of(block.end.saturating_sub(1).max(block.start));
            openers.insert(first);
            inside.extend(first + 1..=last);
        }
        (openers, inside)
    }

    fn fenced_block_index(&self) -> &FencedBlockIndex {
        self.fenced_blocks.get_or_init(|| {
            let mut index = FencedBlockIndex::default();
            for (detail_idx, detail) in self.code_block_details.iter().enumerate() {
                if !detail.is_fenced {
                    continue;
                }
                index.ranges.push((detail.start, detail.end));
                if let Some(info) = self.line_info(self.line_number_at_offset(detail.start))
                    && info.byte_offset <= detail.start
                    && detail.start <= info.byte_offset + info.byte_len
                {
                    index.openers.entry(info.byte_offset).or_insert(detail_idx);
                }
            }
            index.ranges.sort_unstable_by_key(|&(start, _)| start);
            let mut max_end = 0;
            for (_, end) in &mut index.ranges {
                max_end = max_end.max(*end);
                *end = max_end;
            }
            index
        })
    }

    pub(crate) fn fenced_block_overlaps_line(&self, info: &LineInfo) -> bool {
        let ranges = &self.fenced_block_index().ranges;
        let after = ranges.partition_point(|&(start, _)| start <= info.byte_offset + info.byte_len);
        after > 0 && ranges[after - 1].1 > info.byte_offset
    }

    pub(crate) fn fenced_block_opened_on_line(&self, info: &LineInfo) -> Option<&CodeBlockDetail> {
        self.fenced_block_index()
            .openers
            .get(&info.byte_offset)
            .map(|&index| &self.code_block_details[index])
    }

    /// Whether an Azure DevOps colon code fence opens on the line.
    pub(crate) fn colon_fence_opens_on_line(&self, info: &LineInfo) -> bool {
        self.colon_fence_details
            .binary_search_by_key(&info.byte_offset, |fence| fence.start)
            .is_ok()
    }

    /// See [`LintContext::is_in_colon_fence`].
    pub(crate) fn is_in_colon_fence(&self, pos: usize) -> bool {
        super::in_details(self.colon_fence_details, pos)
    }

    pub(crate) fn front_matter_end_line(&self) -> usize {
        self.front_matter_end
    }

    pub(crate) fn is_rule_disabled(&self, name: &str, line: usize) -> bool {
        self.inline_config.is_rule_disabled(name, line)
    }

    pub(crate) fn is_in_code_span_byte_with_or_without_math(&self, pos: usize) -> bool {
        self.in_code_span_reading(|ranges| LintContext::binary_search_ranges(ranges, pos))
    }

    /// An insertion immediately before or after a span leaves its text intact.
    /// Check each reading separately because their delimiters can overlap.
    pub(crate) fn insertion_splits_code_span(&self, pos: usize) -> bool {
        let inside = |ranges: &[(usize, usize)]| CodeBlockUtils::is_strictly_inside(ranges, pos);
        inside(self.inline_code_ranges) || self.in_code_span_reading(inside)
    }

    /// A replacement can cover a whole code span even if both endpoints are outside it.
    pub(crate) fn overlaps_code_span(&self, range: &std::ops::Range<usize>) -> bool {
        let overlaps = |ranges: &[(usize, usize)]| {
            let idx = ranges.partition_point(|&(start, _)| start < range.end);
            idx > 0 && ranges[idx - 1].1 > range.start
        };
        !range.is_empty() && (overlaps(self.inline_code_ranges) || self.in_code_span_reading(overlaps))
    }

    /// Whether `line` begins inside a code span opened on an earlier line, as
    /// rumdl reads the document, as a reader without math does, or as a
    /// supplemental MkDocs or MDX scan finds the spans. A span that opens at the
    /// first byte of the line does not count: the line starts the span rather
    /// than continuing one. A rewrite of the line's leading whitespace must leave
    /// it alone when this is true, since the whitespace is then code.
    pub(crate) fn line_starts_inside_code_span(&self, line: &LineInfo) -> bool {
        self.insertion_splits_code_span(line.byte_offset)
    }

    /// [`Self::line_starts_inside_code_span`] for the primary spans and the
    /// without-math reading only.
    pub(crate) fn line_starts_inside_code_span_with_or_without_math(&self, line: &LineInfo) -> bool {
        self.in_code_span_reading(|ranges| CodeBlockUtils::is_strictly_inside(ranges, line.byte_offset))
    }

    /// Whether `matches` holds for the primary code spans or, in a document
    /// with math, for the spans a reader without math finds.
    fn in_code_span_reading(&self, matches: impl Fn(&[(usize, usize)]) -> bool) -> bool {
        let in_primary = matches(self.code_span_ranges);
        // This is the native alternate reading, shared by the full context and
        // the early list view. MDX can supply different primary code spans.

        if !self.parser_has_math && self.flavor != MarkdownFlavor::MDX {
            return in_primary;
        }
        let without_math = self.without_math.get_or_init(|| {
            if self.has_dollar {
                crate::utils::parser_options::code_span_ranges_without_math(self.parser_input)
            } else {
                Vec::new()
            }
        });
        in_primary || matches(without_math)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rule::Rule;
    use crate::rules::{ContinuationStyle, MD077ListContinuationIndent};

    #[test]
    fn indexed_fence_queries_match_block_scans() {
        for content in ["", "\n", "é日本🙂\r\n\n```rust\nx\n```", "```\r\nx\r\n", "```\nx\n"] {
            let mut ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
            // Exercise overlapping, empty, reversed, duplicate and out-of-range
            // records, without assuming parser order or UTF-8 boundaries.
            for variant in 0..24 {
                ctx.code_block_details = (0..8)
                    .map(|i| {
                        let start = if i == 7 {
                            usize::MAX
                        } else {
                            (i / 2 * 7 + variant * 13) % (content.len() + 3)
                        };
                        let end = (i * 11 + variant * 17) % (content.len() + 5);
                        CodeBlockDetail {
                            start,
                            end: if variant == 1 { 0 } else { end },
                            is_fenced: variant != 0 && i % 3 != 0,
                            info_string: i.to_string(),
                            content_column: None,
                            closed: i % 2 == 0,
                            enclosing: Vec::new(),
                        }
                    })
                    .collect();
                for order in 0..3 {
                    match order {
                        1 => ctx.code_block_details.reverse(),
                        2 => ctx.code_block_details.rotate_left(3),
                        _ => {}
                    }
                    let source = ctx.native_list_source();
                    for info in &ctx.lines {
                        let line_end = info.byte_offset + info.byte_len;
                        let overlaps = ctx
                            .code_block_details
                            .iter()
                            .any(|b| b.is_fenced && b.start <= line_end && info.byte_offset < b.end);
                        assert_eq!(source.fenced_block_overlaps_line(info), overlaps, "{content:?}");
                        let opener = ctx
                            .code_block_details
                            .iter()
                            .find(|b| b.is_fenced && info.byte_offset <= b.start && b.start <= line_end);
                        assert_eq!(
                            source.fenced_block_opened_on_line(info).map(std::ptr::from_ref),
                            opener.map(std::ptr::from_ref),
                            "{content:?}"
                        );
                    }
                    for offset in (0..=content.len() + 1).chain(std::iter::once(usize::MAX)) {
                        assert_eq!(
                            source.line_number_at_offset(offset),
                            source.offset_to_line_col(offset).0
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn edits_respect_the_boundaries_of_each_code_span() {
        for (flavor, input) in [
            (MarkdownFlavor::Standard, "中文`a中`文"),
            (MarkdownFlavor::Standard, "$x`a$中文`"),
            (MarkdownFlavor::MkDocs, "!!! note\n\n    text `a中` more\n"),
        ] {
            let ctx = LintContext::new(input, flavor, None);
            let source = ctx.native_list_source();
            let start = input.find('`').unwrap();
            let end = input.rfind('`').unwrap() + 1;
            assert!(!source.insertion_splits_code_span(start), "{input}");
            assert!(source.insertion_splits_code_span(start + 1), "{input}");
            assert!(source.insertion_splits_code_span(end - 1), "{input}");
            assert!(!source.insertion_splits_code_span(end), "{input}");
            assert!(!source.overlaps_code_span(&(0..start)), "{input}");
            assert!(!source.overlaps_code_span(&(end..input.len())), "{input}");
            assert!(!source.overlaps_code_span(&(start + 1..start + 1)), "{input}");
            assert!(source.overlaps_code_span(&(0..start + 1)), "{input}");
            assert!(source.overlaps_code_span(&(end - 1..input.len())), "{input}");
            assert!(source.overlaps_code_span(&(0..input.len())), "{input}");
        }
    }

    #[test]
    fn a_line_inside_a_span_only_the_mkdocs_container_scan_finds_starts_inside_code() {
        // After the blank line the parser reads the admonition's body as
        // indented code and finds no span in it. The container scan does, and
        // the span runs over two lines.
        let content = "!!! note\n\n    text `a\n    b` more\n\n    `c` opens its own span\n";
        let ctx = LintContext::new(content, MarkdownFlavor::MkDocs, None);
        let source = ctx.native_list_source();
        let starts_inside: Vec<bool> = ctx
            .lines
            .iter()
            .map(|line| source.line_starts_inside_code_span(line))
            .collect();
        assert_eq!(starts_inside, [false, false, false, true, false, false]);
        // No other reading of the document has the span.
        assert!(!source.line_starts_inside_code_span_with_or_without_math(&ctx.lines[3]));
    }

    fn compare(source: &str, flavor: MarkdownFlavor) {
        let (prepared, finish) = LintContext::prepare_native_structure(source, flavor, None, None, None);
        let rules = [
            MD077ListContinuationIndent::new(ContinuationStyle::Any),
            MD077ListContinuationIndent::new(ContinuationStyle::Aligned),
        ];
        let early: Vec<_> = rules
            .iter()
            .map(|rule| rule.check_native_source(&prepared.list_source()))
            .collect();
        let full = finish(prepared);
        for (rule, early) in rules.iter().zip(early) {
            assert_eq!(early, rule.check(&full).unwrap(), "{flavor:?}: {source:?}");
            let fixed =
                crate::utils::fix_utils::filter_warnings_by_inline_config(early, full.inline_config(), rule.name());
            // The native fixer retains its ordered edit handling, including
            // paired fence edits and overlapping continuation ranges.
            let expected = rule.fix(&full).unwrap();
            let fixes: Vec<_> = fixed.into_iter().filter_map(|warning| warning.fix).collect();
            assert_eq!(
                MD077ListContinuationIndent::apply_native_fixes(source, fixes),
                expected,
                "{flavor:?}: {source:?}"
            );
        }
    }

    #[test]
    fn native_list_source_matches_completed_context() {
        let fragments = [
            "- item\n    continuation\n",
            "- item\n\nescaped prose\n",
            "- - nested\n    paragraph\n",
            "- [x] task\n      continuation\n",
            "- item\n  ```sh\n  echo ok\n  ```\n",
            "> - quoted\n>   continuation\n",
            "- <div>\n  html\n\n- next\n    continuation\n",
            "[^id]: footnote\n    body\n",
            "label\n: definition\n    continuation\n",
            "name | value\n--- | ---\n| a | b |\n",
            "`unclosed | other\n--- | ---\n--- | ---\n",
            "<!-- comment\n- literal\n-->\n",
            "!!! note\n    - item\n      continuation\n",
            "<div markdown=\"1\">\n- item\n    continuation\n</div>\n",
            "$math ` span$\n- item\n    `tail\n",
            "<!-- rumdl-disable MD077 -->\n- item\n    continuation\n",
            "---\ntitle: hi\n---\n- item\n    continuation\n",
            "# Heading\n- item\n    continuation\n",
            "- élève\n\tcontinuación\n",
            "- item\n\n::: mermaid\nA --> B\n:::\n    outer\n",
        ];
        for flavor in crate::format_proof::ALL_FLAVORS {
            for left in fragments {
                for right in fragments {
                    compare(&format!("{left}\n{right}"), flavor);
                }
            }
        }
    }

    proptest::proptest! {
        #[test]
        fn generated_native_list_source_matches_completed_context(
            parts in proptest::collection::vec(
                proptest::sample::select(vec!["- a", "1. b", "    continuation", "", "---", "a | b", "`", "```", "[^x]: x", "> text", "# heading", "::: x", "!!! note", "[a]: /url"]),
                0..24,
            ),
            mkdocs in proptest::bool::ANY,
        ) {
            compare(&parts.join("\n"), if mkdocs { MarkdownFlavor::MkDocs } else { MarkdownFlavor::Standard });
        }
    }
}
