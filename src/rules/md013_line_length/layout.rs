//! Source coordinates shared by the CLI and editor. Resolve document
//! structure before any producer starts collecting paragraph text.

use super::attr_guard::{AttrGuard, Dialect};
use super::{footnotes, line_ends_in_code_span};
use crate::config::MarkdownFlavor;
use crate::lint_context::LintContext;
use crate::rule::Fix;
use crate::utils::python_markdown_lists::{self, BodyLine};
use crate::utils::text_reflow::{self, MkDocsPhrases};
use std::collections::HashSet;
use std::ops::Range;

#[derive(PartialEq, Eq)]
enum FixedLine<'a> {
    Exact {
        table: bool,
        literal: bool,
        note: bool,
        text: &'a str,
    },
    ListRow {
        owner: (usize, usize),
        text: &'a str,
    },
}

pub(super) struct ReflowPlan {
    pub blocks: footnotes::Regions,
    pub phrases: Option<MkDocsPhrases>,
    // These constraints apply to a paragraph, not to the enclosing
    // item or definition. Literal lines also stop paragraph collection.
    locked: Vec<bool>,
    tab_breaks: Vec<bool>,
    pub note_columns: Vec<usize>,
    attributes: Option<AttrGuard>,
}

impl ReflowPlan {
    pub(super) fn new(ctx: &LintContext) -> Self {
        let mkdocs = ctx.flavor == MarkdownFlavor::MkDocs;
        let containers = mkdocs && (ctx.content.contains("*[") || ctx.lines.iter().any(needs_container_parse));
        let raw_html =
            (containers || (mkdocs && !ctx.footnote_lines.is_empty())).then(|| ctx.python_markdown_raw_html_lines());
        let mut blocks = footnotes::Regions::new(ctx, raw_html.as_deref());
        if mkdocs {
            mark_indented_examples(ctx, &mut blocks.literal);
        }
        // A definition's destination and title may be written on
        // following lines. Prose can start immediately after the title.
        for def in ctx.reference_definitions() {
            let start = def.line - 1;
            let end = ctx.content[..def.byte_end].trim_end_matches(['\r', '\n']).len();
            if end > ctx.lines[start].byte_offset + ctx.lines[start].content(ctx.content).len() {
                let last = ctx.line_number_at_offset(end - 1);
                blocks.literal[start..last].fill(true);
            }
        }
        if ctx.flavor.supports_kramdown_syntax() {
            for (literal, line) in blocks.literal.iter_mut().zip(&ctx.lines) {
                *literal |= line.in_kramdown_extension_block;
            }
        }
        let note_columns = footnotes::note_content_columns(ctx);
        if ctx.flavor.is_pandoc_compatible() {
            footnotes::mark_ended_notes(ctx, &note_columns, &mut blocks.literal);
        }
        let phrases = raw_html
            .as_deref()
            .filter(|_| containers)
            .and_then(|raw| mark_mkdocs_bodies(ctx, raw, &mut blocks.literal));
        let mut locked = vec![false; ctx.lines.len()];
        // A line inside a title can look like a complete paragraph
        // between two hard breaks. Check the parsed title itself so a
        // soft break in just the label does not lock the paragraph.
        if !ctx.footnote_lines.is_empty() {
            let links = ctx
                .links()
                .iter()
                .filter(|link| !link.is_reference)
                .map(|link| (link.line, link.end_line, link.title.as_deref()));
            let images = ctx
                .images()
                .iter()
                .filter(|image| !image.is_reference)
                .map(|image| (image.line, image.end_line, image.title.as_deref()));
            for (first, last, title) in links.chain(images) {
                if first < last && title.is_some_and(|s| s.contains('\n')) {
                    for i in first - 1..last {
                        locked[i] |= ctx.lines[i].in_footnote_definition;
                    }
                }
            }
        }
        let mut tab_breaks = vec![false; ctx.lines.len()];
        let tabs = ctx.content.contains('\t');
        let mut start = 0;
        // A collector must never see just part of an inline span. Union
        // intersecting ranges after every producer of literal regions,
        // including definitions outside notes, has registered its lines.
        for (i, info) in ctx.lines.iter().enumerate() {
            tab_breaks[i] = tabs && text_reflow::tab_sensitive_break(ctx, i);
            let crossing = i + 1 < ctx.lines.len() && line_ends_in_code_span(ctx, i);
            locked[i] |= tab_breaks[i]
                || (mkdocs
                    && info.in_footnote_definition
                    && (crossing
                        || ctx.is_in_link(info.byte_offset + info.content(ctx.content).len())
                        || footnotes::open_destination(info.content(ctx.content))));
            if !crossing {
                let span = start..=i;
                if blocks.literal[span.clone()].contains(&true) {
                    blocks.literal[span.clone()].fill(true);
                    locked[span].fill(true);
                }
                start = i + 1;
            }
        }
        Self {
            blocks,
            phrases,
            locked,
            tab_breaks,
            note_columns,
            attributes: None,
        }
    }

    /// Guard attribute lists against sentence reflow in this dialect.
    pub(super) fn guard_attr_lists(&mut self, ctx: &LintContext, dialect: Dialect) {
        self.attributes = Some(AttrGuard::new(ctx, dialect));
    }

    /// An attribute line at the edge of a paragraph, which stays out of it.
    pub(super) fn attr_edge_line(&self, index: usize) -> bool {
        self.attributes.as_ref().is_some_and(|guard| guard.is_edge_line(index))
    }

    /// Whether an edit keeps the gaps around every attribute list.
    pub(super) fn preserves_attr_lists(&self, ctx: &LintContext, range: Range<usize>, replacement: &str) -> bool {
        self.attributes
            .as_ref()
            .is_none_or(|guard| guard.preserves(ctx.content, range, replacement))
    }

    /// Edits that share a gap next to an attribute list.
    pub(super) fn attr_conflicts<'a>(&self, ctx: &LintContext, edits: impl Iterator<Item = &'a Fix>) -> HashSet<usize> {
        self.attributes
            .as_ref()
            .map_or_else(HashSet::new, |guard| guard.conflicts(ctx.content, edits))
    }

    /// Multiple diagnostics can share a fix. Assemble each distinct edit
    /// once, then parse the result once. A change to a table boundary or
    /// phrase can involve more than one otherwise valid paragraph edit.
    pub(super) fn conflicts<'a>(&self, ctx: &LintContext, edits: impl Iterator<Item = &'a Fix>) -> HashSet<usize> {
        let mut conflicts = HashSet::new();
        let tables = ctx.flavor.is_pandoc_compatible() && !ctx.footnote_lines.is_empty() && ctx.content.contains('-');
        let abbreviations = ctx.flavor == MarkdownFlavor::MkDocs && ctx.content.contains("*[");
        if !tables && !abbreviations {
            return conflicts;
        }

        let mut edits: Vec<_> = edits.collect();
        if edits.is_empty() {
            return conflicts;
        }
        edits.sort_unstable_by_key(|fix| (fix.range.start, fix.range.end));
        edits.dedup();
        let mut preview = String::with_capacity(ctx.content.len());
        let mut cursor = 0;
        let mut groups = Vec::new();
        let mut first = 0;
        let mut before = 0;
        let mut after = 0;
        for (i, fix) in edits.iter().enumerate() {
            if fix.range.start < cursor {
                // There is no single layout for overlapping replacements.
                conflicts.extend(edits.iter().map(|edit| edit.range.start));
                return conflicts;
            }
            // Only untouched blank lines separate independent groups.
            // A replacement may itself span several paragraphs.
            if i > 0 {
                let left = ctx.line_number_at_offset(cursor.saturating_sub(1));
                let right = ctx.line_number_at_offset(fix.range.start) - 1;
                if let Some(blank) = (left..right).find(|&n| ctx.lines[n].is_blank) {
                    let cut = ctx.lines[blank].byte_offset;
                    let mapped = preview.len() + (cut - cursor);
                    groups.push((first..i, before..cut, after..mapped));
                    (first, before, after) = (i, cut, mapped);
                }
            }
            preview.push_str(&ctx.content[cursor..fix.range.start]);
            preview.push_str(&fix.replacement);
            cursor = fix.range.end;
        }
        preview.push_str(&ctx.content[cursor..]);
        groups.push((first..edits.len(), before..ctx.content.len(), after..preview.len()));

        let output = LintContext::new(&preview, ctx.flavor, None);
        let resolved = footnotes::enclosing_fences(&output);
        let output = resolved.as_ref().unwrap_or(&output);
        let proposed = Self::new(output);
        for (group, old, new) in groups {
            let old = lines_in(ctx, old);
            let new = lines_in(output, new);
            if !self
                .fixed_lines(ctx, old.clone())
                .eq(proposed.fixed_lines(output, new.clone()))
                || self
                    .phrases
                    .as_ref()
                    .is_some_and(|phrases| !phrases.preserves(&phrase_text(ctx, old), &phrase_text(output, new)))
            {
                conflicts.extend(edits[group].iter().map(|fix| fix.range.start));
            }
        }
        conflicts
    }

    fn fixed_lines<'a>(&'a self, ctx: &'a LintContext, lines: Range<usize>) -> impl Iterator<Item = FixedLine<'a>> {
        lines.filter_map(move |i| {
            let table = self.blocks.tables[i];
            let literal = self.blocks.literal[i];
            if !table && !literal {
                return None;
            }
            let info = &ctx.lines[i];
            let text = info.content(ctx.content);
            let note = info.in_footnote_definition;
            // A list can move its whole table when the marker spacing
            // changes. Strip exactly the owning item's margin, keeping
            // extra padding, every cell byte and the identity of the item.
            if !literal && !note && info.in_table_block {
                let idx = ctx.table_blocks.partition_point(|block| block.end_line < i);
                if let Some(block) = ctx.table_blocks.get(idx)
                    && block.start_line <= i
                    && let Some(list) = &block.list_context
                    && let Some(&owner) = self.blocks.table_items.get(&block.header_line)
                    && let Some((margin, row)) = text.split_at_checked(list.content_indent)
                    && (margin.bytes().all(|b| b == b' ')
                        || (i == block.header_line
                            && margin
                                .strip_prefix(&list.list_prefix)
                                .is_some_and(|padding| padding.bytes().all(|b| b == b' '))))
                {
                    return Some(FixedLine::ListRow { owner, text: row });
                }
            }
            Some(FixedLine::Exact {
                table,
                literal,
                note,
                text,
            })
        })
    }

    pub(super) fn protected_paragraph(&self, range: Range<usize>) -> bool {
        self.locked[range].contains(&true)
    }

    pub(super) fn tab_break(&self, index: usize) -> bool {
        self.tab_breaks[index]
    }

    /// The last check on every edit, for constructs that depend on which
    /// words share a line and on how far a line is indented.
    pub(super) fn preserves_line_meaning(&self, ctx: &LintContext, range: Range<usize>, replacement: &str) -> bool {
        let source = &ctx.content[range.clone()];
        self.preserves_attr_lists(ctx, range.clone(), replacement)
            && (ctx.flavor != MarkdownFlavor::MkDocs || keeps_block_markers(source, replacement))
            && self
                .phrases
                .as_ref()
                .is_none_or(|phrases| phrases.preserves(source, replacement))
            && (!ctx.flavor.is_pandoc_compatible()
                || (text_reflow::preserves_pandoc_abbreviations(source, replacement)
                    && footnotes::preserves_note_ends(ctx, &self.note_columns, range, replacement)))
    }
}

/// Whether an edit leaves the lines that read as PyMdown block markers or content tab
/// headers as they are: the same ones in the same order, each as far in. Slashes in
/// prose open or close a block when a break, a join or a smaller indent completes a
/// marker, and a marker right below text is lost when it joins that text.
fn keeps_block_markers(source: &str, replacement: &str) -> bool {
    use crate::utils::mkdocs_tabs::opens_tab;
    use crate::utils::pymdown_blocks::{is_block_close, is_block_open, text_after_labels};

    fn markers(text: &str) -> impl Iterator<Item = &str> {
        text.lines()
            .filter(|line| {
                // The renderer takes a closing tag off the line before it looks for markers.
                let line = line.split_once("</").map_or(*line, |(before, _)| before);
                let text = text_after_labels(line);
                is_block_close(line) || is_block_open(text) || opens_tab(text)
            })
            .map(str::trim_end)
    }
    let may_have_markers = |text: &str| text.contains("///") || text.contains("===");
    !(may_have_markers(source) || may_have_markers(replacement)) || markers(source).eq(markers(replacement))
}

/// A list writer also lays out non-prose blocks and their separating
/// blanks. Manual actions own only the selected paragraph slices.
#[derive(Default)]
pub(super) struct ListSelection {
    spans: Vec<(Range<usize>, Range<usize>)>,
}

impl ListSelection {
    pub(super) fn record(&mut self, paragraph: &[(String, usize)], output: Range<usize>) {
        if let (Some(first), Some(last)) = (paragraph.first(), paragraph.last()) {
            self.spans.push((first.1 - 1..last.1, output));
        }
    }

    pub(super) fn assemble(
        self,
        lines: &[&str],
        item: Range<usize>,
        result: &[String],
        ending: &str,
    ) -> Option<String> {
        let mut next = item.start;
        let mut text = Vec::new();
        for (source, output) in self.spans {
            text.extend_from_slice(lines.get(next..source.start)?);
            text.extend(result.get(output)?.iter().map(String::as_str));
            next = source.end;
        }
        text.extend_from_slice(lines.get(next..item.end)?);
        Some(text.join(ending))
    }
}

pub(super) fn ordered_marker(word: &str) -> bool {
    !matches!(word, "-" | "+" | "*") && footnotes::list_marker(word, true)
}

/// In a Pandoc list, a line such as `(a) before` can start a sublist.
/// Count words up to each marker so moving one to another occurrence
/// is observable even when both labels have the same spelling.
pub(super) fn list_markers<'a>(
    flavor: MarkdownFlavor,
    lines: impl Iterator<Item = &'a str>,
) -> impl Iterator<Item = (usize, usize, &'a str)> {
    let mut position = 0;
    lines.filter_map(move |line| {
        let start = position;
        let mut words = line.split_ascii_whitespace();
        let marker = words.next()?;
        position += 1 + words.count();
        if flavor == MarkdownFlavor::MkDocs {
            let tail = &line.trim_ascii_start()[marker.len()..];
            if !python_markdown_lists::is_marker(marker) || !tail.starts_with([' ', '\t']) {
                return None;
            }
        } else if !ordered_marker(marker) {
            return None;
        }
        // A capital initial followed by a single space is prose.
        if marker.len() == 2 && marker.ends_with('.') && marker.as_bytes()[0].is_ascii_uppercase() {
            let tail = &line.trim_ascii_start()[marker.len()..];
            if tail.starts_with(' ') && !tail.starts_with("  ") {
                return None;
            }
        }
        // An extra four columns make the same marker ordinary text.
        Some((start, crate::utils::calculate_indentation_width_default(line), marker))
    })
}

fn lines_in(ctx: &LintContext, bytes: Range<usize>) -> Range<usize> {
    let line = |pos| {
        if pos == ctx.content.len() {
            ctx.lines.len()
        } else {
            ctx.line_number_at_offset(pos) - 1
        }
    };
    line(bytes.start)..line(bytes.end)
}

/// Structural indentation and repeated quote markers are not part of
/// a multiline name. Preserve the remaining gaps, including newlines.
fn phrase_text(ctx: &LintContext, lines: Range<usize>) -> String {
    let mut body = String::new();
    for i in lines {
        let info = &ctx.lines[i];
        let text = crate::utils::python_markdown_lists::expand_tabs(info.content(ctx.content));
        let relative = if info.in_footnote_definition {
            text.strip_prefix("    ").unwrap_or(&text)
        } else {
            &text
        };
        let margin = info
            .blockquote
            .as_ref()
            .and_then(|quote| crate::utils::blockquote::quote_margin_len(relative, quote.nesting_level));
        body.push_str(&relative[margin.unwrap_or(0)..]);
        body.push('\n');
    }
    body
}

fn needs_container_parse(info: &crate::lint_context::types::LineInfo) -> bool {
    info.in_admonition || info.in_content_tab || (info.in_mkdocs_html_markdown && info.visual_indent >= 8)
}

/// An apparent list marker can belong to a preceding paragraph. In
/// that case an indented definition below it is code. Classify openers
/// before extracting any definitions or removing their indentation.
fn mark_indented_examples(ctx: &LintContext, keep: &mut [bool]) {
    let mut candidates = ctx
        .footnote_lines
        .iter()
        .filter(|range| ctx.lines[range.start].visual_indent >= 4)
        .peekable();
    if candidates.peek().is_none() {
        return;
    }
    let (openers, inside) = ctx.native_list_source().fence_lines(ctx.lines.len());
    let bodies = python_markdown_lists::body_lines(&python_markdown_lists::Source {
        lines: ctx.raw_lines(),
        fence_openers: &openers,
        fence_inside: &inside,
    });
    for range in candidates {
        if !matches!(
            bodies.as_ref().map(|rows| rows[range.start]),
            Some(BodyLine::Paragraph { .. })
        ) {
            keep[range.clone()].fill(true);
        }
    }
}

/// Parse each definition in its own container. An adjoining list cannot
/// consume a note's first paragraph or supply indentation for its body.
fn body_lines(ctx: &LintContext, raw: &[bool], lines: &[String]) -> Option<Vec<BodyLine>> {
    let (openers, inside) = ctx.native_list_source().fence_lines(lines.len());
    let mut result = vec![BodyLine::Other; lines.len()];
    let mut extracted = vec![false; lines.len()];
    for range in &ctx.footnote_lines {
        extracted[range.clone()].fill(true);
    }
    let mut parse = |range: Range<usize>, note: bool| -> Option<()> {
        if !range
            .clone()
            .any(|i| lines[i].contains("*[") || needs_container_parse(&ctx.lines[i]))
        {
            return Some(());
        }
        let start = range.start;
        let body: Vec<_> = range
            .clone()
            .map(|i| {
                let text = lines[i].as_str();
                if !note && extracted[i] {
                    ""
                } else if raw[i] || ctx.lines[i].in_front_matter {
                    python_markdown_lists::HTML_PLACEHOLDER
                } else if note
                    && i == start
                    && text.trim_start().starts_with("[^")
                    && let Some((_, rest)) = text.split_once("]:")
                {
                    rest.trim_start_matches(' ')
                } else if note {
                    text.strip_prefix("    ").unwrap_or(text)
                } else {
                    text
                }
            })
            .collect();
        let source = python_markdown_lists::Source {
            lines: &body,
            fence_openers: &openers
                .range(range.clone())
                .filter(|&&i| note || !extracted[i])
                .map(|i| i - start)
                .collect(),
            fence_inside: &inside
                .range(range.clone())
                .filter(|&&i| note || !extracted[i])
                .map(|i| i - start)
                .collect(),
        };
        let mut parsed = python_markdown_lists::body_lines(&source)?;
        for line in &mut parsed {
            if let BodyLine::Paragraph { first, .. } = line {
                *first += start;
            }
        }
        result[range].copy_from_slice(&parsed);
        Some(())
    };
    // Footnote extraction leaves the surrounding blocks in one document.
    // A definition can still refer to the term preceding the note.
    parse(0..lines.len(), false)?;
    for range in &ctx.footnote_lines {
        parse(range.clone(), true)?;
    }
    Some(result)
}

/// Both container collectors join consecutive lines. Only join a run
/// when it belongs to one plain paragraph at its own container margin.
fn mark_container_blocks(ctx: &LintContext, lines: &[String], bodies: &[BodyLine], keep: &mut [bool]) {
    let member = |i: usize| {
        let info = &ctx.lines[i];
        (info.in_admonition || info.in_content_tab) && !info.is_container_marker && !super::is_blank_source_line(ctx, i)
    };
    let mut start = 0;
    while start < lines.len() {
        if !member(start) {
            start += 1;
            continue;
        }
        let mut end = start + 1;
        while end < lines.len() && member(end) {
            end += 1;
        }
        if (start..end).any(|i| {
            let text = lines[i].trim_start_matches(' ');
            let BodyLine::Paragraph { first, len } = bodies[i] else {
                return true;
            };
            first != start
                || len < text.len()
                || super::has_hard_break(ctx.lines[i].content(ctx.content))
                || super::is_list_item(text)
                || super::TableUtils::is_potential_table_row_with_flavor(text, ctx.flavor)
                || python_markdown_lists::definition_body(text).is_some()
                || crate::utils::html_block::parse_html_block_start(text).is_some()
                || crate::utils::html_block::opens_untagged_html_block(text)
                || text.starts_with('>')
                || text.starts_with("```")
                || text.starts_with("~~~")
        }) {
            keep[start..end].fill(true);
        }
        start = end;
    }
}

/// Python-Markdown reads the title on the definition line or the next
/// line. Wrapping that line changes the tooltip at every use of the name.
fn mark_mkdocs_bodies(ctx: &LintContext, raw: &[bool], keep: &mut [bool]) -> Option<MkDocsPhrases> {
    let expanded: Vec<_> = ctx
        .lines
        .iter()
        .map(|line| python_markdown_lists::expand_tabs(line.content(ctx.content)))
        .collect();
    let Some(bodies) = body_lines(ctx, raw, &expanded) else {
        let definitions = ctx.content.contains("*[");
        for (flag, info) in keep.iter_mut().zip(&ctx.lines) {
            *flag |= needs_container_parse(info) || definitions;
        }
        return None;
    };
    mark_container_blocks(ctx, &expanded, &bodies, keep);
    let native = ctx.native_list_source();
    let mut names = HashSet::new();
    let mut pending = None;
    let mut name = String::new();
    let mut definition = false;
    for (i, (line, info)) in expanded.iter().zip(&ctx.lines).enumerate() {
        let BodyLine::Paragraph { first, len } = bodies[i] else {
            if matches!(bodies[i], BodyLine::Code) && info.in_mkdocs_container() {
                keep[i] = true;
            }
            pending = None;
            continue;
        };
        if info.is_blank || info.in_front_matter || raw[i] || native.fenced_block_overlaps_line(info) {
            pending = None;
            continue;
        }
        // A preprocessor placeholder is not a suffix of its source.
        let Some(start) = line.len().checked_sub(len) else {
            pending = None;
            continue;
        };
        let text = &line[start..];
        // A mid-line example can become a definition when reflowed,
        // but only a real definition can consume the next opener.
        if first == i || (!definition && text.starts_with("*[")) {
            pending = None;
        }
        let (first, tail) = if let Some(first) = pending {
            name.push('\n');
            (first, text)
        } else {
            let Some((prefix, rest)) = text.split_once("*[") else {
                continue;
            };
            name.clear();
            definition = prefix.is_empty();
            (i, rest)
        };
        // Both separators can occur in a tooltip. The first ends the name.
        let separator = ["]:", "] :"]
            .into_iter()
            .filter_map(|s| tail.find(s).map(|pos| (pos, s.len())))
            .min();
        let Some((pos, len)) = separator else {
            name.push_str(tail);
            pending = (!tail.contains('\\')).then_some(first);
            continue;
        };
        keep[first..=i].fill(true);
        pending = None;
        name.push_str(&tail[..pos]);
        let title = &tail[pos + len..];
        if !definition || name.contains('\\') {
            continue;
        }
        if title.trim().is_empty() && ctx.lines.get(i + 1).is_some_and(|next| !next.is_blank) {
            keep[i + 1] = true;
        }
        let name = name.trim();
        if name.contains([' ', '\t', '\n']) {
            names.insert(name.to_owned());
        }
    }
    if names.is_empty() {
        return None;
    }
    match MkDocsPhrases::new(&names) {
        Ok(phrases) => Some(phrases),
        Err(_) => {
            // If the dictionary exceeds the automaton's limits, the
            // absence of protected phrases cannot be established.
            keep.fill(true);
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn composed_fixes_preserve_multiline_phrases_and_independent_edits() {
        for eol in ["\n", "\r\n"] {
            let first = format!("Alpha Beta{eol}");
            let second = format!("Gamma Delta{eol}");
            let text =
                format!("{first}{second}{eol}Short. More.{eol}{eol}*[Alpha{eol}Beta{eol}Gamma{eol}Delta]: name{eol}");
            let ctx = LintContext::new(&text, MarkdownFlavor::MkDocs, None);
            let plan = ReflowPlan::new(&ctx);
            let end = first.len() + second.len();
            let start = end + eol.len();
            let a = Fix::new(0..first.len(), format!("Alpha{eol}Beta{eol}"));
            let b = Fix::new(first.len()..end, format!("Gamma{eol}Delta{eol}"));
            let c = Fix::new(start..start + 12, format!("Short.{eol}More."));
            assert!(plan.conflicts(&ctx, [&a, &c].into_iter()).is_empty());
            assert!(plan.conflicts(&ctx, [&b, &c].into_iter()).is_empty());
            assert_eq!(
                plan.conflicts(&ctx, [&c, &b, &a, &a].into_iter()),
                HashSet::from([0, first.len()])
            );
        }
    }

    #[test]
    fn composed_fixes_preserve_table_ownership_and_cell_offsets() {
        let source = "-   Item\n\n    | A | B |\n    |---|---|\n    | 1 | 2 |\n";
        let text = format!("{source}\n[^1]: Note.\n");
        let ctx = LintContext::new(&text, MarkdownFlavor::Pandoc, None);
        let plan = ReflowPlan::new(&ctx);
        for (marker, indent, accepted) in [("- ", "  ", true), ("- ", "   ", false), ("- ", "", false)] {
            let edit = Fix::new(
                0..source.len(),
                format!("{marker}Item\n\n{indent}| A | B |\n{indent}|---|---|\n{indent}| 1 | 2 |\n"),
            );
            assert_eq!(
                plan.conflicts(&ctx, [&edit].into_iter()).is_empty(),
                accepted,
                "{edit:?}"
            );
        }
    }

    #[test]
    fn composed_fixes_preserve_the_table_boundary_and_independent_edits() {
        for fence in ["", "> ~~~\n[^0]: sample\n~~~\n\n"] {
            let text = format!(
                "{fence}Key   Meaning\n----- -------------------\n[^1]: Example footnote\n\n[^2]: Extra. More.\n"
            );
            let ctx = LintContext::new(&text, MarkdownFlavor::Pandoc, None);
            let resolved = footnotes::enclosing_fences(&ctx);
            let ctx = resolved.as_ref().unwrap_or(&ctx);
            let plan = ReflowPlan::new(ctx);
            let start = text.find("[^1]").unwrap();
            let other = text.find("[^2]").unwrap();
            let a = Fix::new(start..other - 2, "[^1]: Example\n    footnote".into());
            let b = Fix::new(other..text.len() - 1, "[^2]: Extra.\n    More.".into());
            assert_eq!(plan.conflicts(ctx, [&a, &b].into_iter()), HashSet::from([start]));
        }
    }

    /// A list item can hold any number of notes. Looking back for the item
    /// from each of them costs the square of their number.
    #[test]
    fn note_checks_in_one_item_linear_complexity() {
        let time = |notes: usize| {
            let note = |i: usize| format!("  [^{i}]: note wraps\n\n");
            let text = format!("- item\n\n{}", (0..notes).map(note).collect::<String>());
            let ctx = LintContext::new(&text, MarkdownFlavor::Pandoc, None);
            assert_eq!(ctx.footnote_lines.len(), notes);
            let mut plan = ReflowPlan::new(&ctx);
            (0..5)
                .map(|_| {
                    let start = std::time::Instant::now();
                    plan.note_columns = footnotes::note_content_columns(&ctx);
                    for note in &ctx.footnote_lines {
                        let range = ctx.lines[note.start].byte_offset..ctx.lines[note.start + 1].byte_offset;
                        assert!(plan.preserves_line_meaning(&ctx, range.clone(), &ctx.content[range]));
                    }
                    let elapsed = start.elapsed();
                    // The item's content starts at column 2, so a reference
                    // ends the note up to column 5.
                    assert!(plan.note_columns.iter().all(|&column| column == 6));
                    elapsed
                })
                .min()
                .unwrap()
        };
        let (short, long) = (time(1_000), time(8_000));
        let ratio = long.as_secs_f64() / short.as_secs_f64();
        println!("guard: {short:?} for 1000 notes, {long:?} for 8000 ({ratio:.2}x)");
        assert!(
            ratio < 20.0,
            "checking notes grows faster than their number: {short:?} for 1000, {long:?} for 8000 ({ratio:.2}x)"
        );
    }
}
