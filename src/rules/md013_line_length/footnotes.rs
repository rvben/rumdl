//! Both the footnote collector and the general paragraph path can handle
//! parts of one definition. Find literal regions over the parsed note before
//! either path starts, including continuations after fences and blank lines.

use std::ops::Range;

use crate::config::MarkdownFlavor;
use crate::lint_context::LintContext;
use crate::utils::header_id_utils::is_backslash_escaped;
use crate::utils::html_block::TYPE_1_BLOCK_ELEMENTS;
use crate::utils::skip_context::SkipRegions;

pub(super) struct Regions {
    pub tables: Vec<bool>,
    pub literal: Vec<bool>,
    /// TeX that can contain apparent HTML openers.
    pub(super) tex: SkipRegions,
    pub resumed: Vec<bool>,
    pub(super) parsed_items: Vec<Range<usize>>,
    // The innermost parsed item (ordinal and depth) for each table header.
    pub(super) table_items: std::collections::HashMap<usize, (usize, usize)>,
    dividers: std::collections::HashSet<usize>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TexLine {
    Environment,
    ContinuedCommand,
}

/// A lazy continuation can outlive the CommonMark definition. Keep
/// structural lookahead separate from the parser's edit ownership.
/// A blank ends the note unless another indented block follows.
fn note_bodies<'a>(ctx: &'a LintContext<'_>) -> impl Iterator<Item = Range<usize>> + 'a {
    ctx.footnote_lines.iter().enumerate().map(|(index, note)| {
        let mut end = note.end;
        if ctx.flavor.is_pandoc_compatible() || ctx.flavor == MarkdownFlavor::MkDocs {
            let limit = ctx
                .footnote_lines
                .get(index + 1)
                .map_or(ctx.lines.len(), |next| next.start);
            while end < limit {
                let info = &ctx.lines[end];
                if info.is_blank {
                    if end + 1 == limit || ctx.lines[end + 1].is_blank || ctx.lines[end + 1].visual_indent < 4 {
                        break;
                    }
                } else if ctx.lines[end - 1].is_blank && info.visual_indent < 4 {
                    break;
                }
                end += 1;
            }
        }
        note.start..end
    })
}

/// Python-Markdown resolves an underline on the second line of a
/// paragraph and accepts multiple terms before a definition.
fn mark_mkdocs_terms(lines: &[&str], keep: &mut [bool]) {
    use crate::utils::python_markdown_lists::{definition_body, expand_tabs, setext_marker};
    let mut first = 0;
    for (i, &line) in lines.iter().enumerate() {
        if line.trim_matches([' ', '\t']).is_empty() {
            if let Some(next) = lines.get(i + 1) {
                let next = expand_tabs(next);
                if let Some(body) = next.strip_prefix("    ")
                    && definition_body(body).is_some()
                {
                    keep[first..=i + 1].fill(true);
                }
            }
            first = i + 1;
        } else if i > first {
            let expanded = expand_tabs(line);
            let text = expanded.strip_prefix("    ").unwrap_or(&expanded);
            if (i == first + 1 && setext_marker(text)) || definition_body(text).is_some() {
                keep[first..=i].fill(true);
                first = i + 1;
            }
        }
    }
}

/// The second parse collects list items, tables inside them, and literal
/// blocks inside quotes. An ordered marker ends in a digit and a dot or
/// closing parenthesis, even when the item itself is empty.
fn needs_container_scan(ctx: &LintContext) -> bool {
    if ctx.likely_has_blockquotes() {
        return true;
    }
    if ctx.flavor != MarkdownFlavor::Standard && ctx.footnote_lines.is_empty() {
        return false;
    }
    let bytes = ctx.parser_input().as_bytes();
    ctx.likely_has_lists() || memchr::memchr2_iter(b'.', b')', bytes).any(|i| i > 0 && bytes[i - 1].is_ascii_digit())
}

impl Regions {
    /// Joining all the prose above a spaced rule into a single line
    /// would turn that line into a table header.
    pub(super) fn creates_table(&self, end: usize, original: usize, reflowed: usize) -> bool {
        original > 1 && reflowed == 1 && self.dividers.contains(&end)
    }

    pub(super) fn new(ctx: &LintContext, raw_html: Option<&[bool]>) -> Self {
        // The line-based list index can end an item early at table-like lazy
        // continuation text. CommonMark still owns later indented paragraphs
        // in that item, so retain their indentation using the parsed ranges.
        let mut parsed_items = Vec::new();
        let mut table_items = std::collections::HashMap::new();
        let mut literal = vec![false; ctx.lines.len()];
        if needs_container_scan(ctx) {
            let mut items = Vec::new();
            let mut ordinal = 0;
            for (event, range) in crate::utils::parser_options::document_events(
                ctx.parser_input(),
                crate::utils::parser_options::rumdl_parser_options_for(ctx.content),
            ) {
                match event {
                    // A quote can start with an item whose body is a heading
                    // or raw HTML. The marker line remains visible to list
                    // rules, but none of the block is paragraph text.
                    pulldown_cmark::Event::Start(
                        tag @ (pulldown_cmark::Tag::HtmlBlock | pulldown_cmark::Tag::Heading { .. }),
                    ) => {
                        let first = ctx.line_number_at_offset(range.start) - 1;
                        if ctx.lines[first].blockquote.is_some() {
                            let end = ctx.line_number_at_offset(range.end.saturating_sub(1));
                            for (flag, info) in literal[first..end].iter_mut().zip(&ctx.lines[first..end]) {
                                *flag |=
                                    !matches!(tag, pulldown_cmark::Tag::HtmlBlock) || !info.in_mkdocs_html_markdown;
                            }
                        }
                    }
                    pulldown_cmark::Event::Start(pulldown_cmark::Tag::Item) => {
                        if items.is_empty() {
                            parsed_items.push(range);
                        }
                        items.push(ordinal);
                        ordinal += 1;
                    }
                    pulldown_cmark::Event::End(pulldown_cmark::TagEnd::Item) => {
                        items.pop();
                    }
                    pulldown_cmark::Event::Start(pulldown_cmark::Tag::Table(_)) => {
                        if let Some(&item) = items.last() {
                            let header = ctx.line_number_at_offset(range.start) - 1;
                            table_items.insert(header, (item, items.len()));
                        }
                    }
                    _ => {}
                }
            }
        }
        let mut tables = super::gfm_table_lines(ctx, &parsed_items);
        let mut resumed = vec![false; ctx.lines.len()];
        let mut dividers = std::collections::HashSet::new();
        let mut tex = Vec::new();
        if ctx.footnote_lines.is_empty() {
            if ctx.flavor.is_pandoc_compatible() && ctx.content.contains('<') && ctx.content.contains('\\') {
                // The scan also marks literal lines inside notes. Keep only
                // the outer TeX spans when there are no notes.
                for span in literal_spans(ctx, ctx, ctx.raw_lines(), &mut literal.clone()) {
                    if ctx.content[span.clone()].starts_with('\\') {
                        tex.push((span.start, span.end));
                    }
                }
            }
            return Self {
                tex: SkipRegions::new(tex),
                tables,
                literal,
                resumed,
                parsed_items,
                table_items,
                dividers,
            };
        }

        // The literal scans narrow their matches to notes and tables.
        // Quoted blocks belong to the whole document, including when a
        // note elsewhere triggers those scans.
        let quoted = literal.contains(&true).then(|| literal.clone());

        // Footnote continuations lose the generic indented-code flag.
        // Keep the ranges that the parser identified as code.
        for block in ctx
            .code_block_details
            .iter()
            .filter(|b| !b.is_fenced && b.start < b.end)
        {
            let first = ctx.line_number_at_offset(block.start) - 1;
            if ctx.lines[first].in_footnote_definition {
                literal[first..ctx.line_number_at_offset(block.end - 1)].fill(true);
            }
        }

        if let Some(raw) = &raw_html {
            // Only a block Markdown container can define a footnote.
            // Raw and inline-only elements stay opaque across blank lines.
            for range in &ctx.footnote_lines {
                for i in range.clone() {
                    literal[i] |= raw[i];
                }
            }
        }
        mark_templates(ctx, &mut literal);
        if ctx.flavor == MarkdownFlavor::Hugo {
            mark_highlights(ctx, &mut literal);
        }
        let mut lines: Vec<_> = ctx.lines.iter().map(|line| line.content(ctx.content)).collect();
        // Resolve enclosing tables before stripping note markers. A cell
        // beginning with [^x]: belongs to its table, regardless of the
        // CommonMark interpretation of the same bytes.
        if ctx.flavor.is_pandoc_compatible() && ctx.content.contains('-') {
            let outer: Vec<_> = lines.iter().map(|line| Container::parse(line, true)).collect();
            let mut rows = vec![false; lines.len()];
            let opaque = |i: usize| {
                let info = &ctx.lines[i];
                info.in_code_block || info.in_front_matter || info.in_math_block || literal[i]
            };
            let mut owners = Vec::new();
            mark_tables(
                &lines,
                &outer,
                &mut rows,
                opaque,
                |_| None,
                TableScope::Document,
                |divider, span| {
                    if !ctx.lines[divider].in_footnote_definition
                        && ctx.lines[span.clone()].iter().any(|info| info.in_footnote_definition)
                    {
                        owners.push(span);
                    }
                },
            );
            for span in owners {
                tables[span.clone()].fill(true);
                literal[span].fill(true);
            }
        }
        for range in &ctx.footnote_lines {
            if literal[range.start] && tables[range.start] {
                continue;
            }
            let body = &mut lines[range.clone()];
            if body[0].trim_start().starts_with("[^")
                && let Some((_, text)) = body[0].split_once("]:")
            {
                body[0] = text;
            }
            // The marker is outside the note's block grammar. Measure
            // padding before stripping it, with tabs at source columns.
            let marker = ctx.lines[range.start].content(ctx.content);
            let after = marker.len() - body[0].len();
            let text = body[0].trim_start_matches([' ', '\t']);
            let code = !ctx.flavor.is_pandoc_compatible()
                && ctx.flavor != MarkdownFlavor::MkDocs
                && !text.is_empty()
                && crate::lint_context::column_at(marker, marker.len() - text.len())
                    >= crate::lint_context::column_at(marker, after) + 4;
            if code {
                literal[range.start] = true;
            }
            if ctx.flavor.is_pandoc_compatible() {
                mark_pandoc_blocks(body, &mut literal[range.clone()]);
            }
            if ctx.flavor == MarkdownFlavor::MkDocs {
                mark_detached_code(body, &mut literal[range.clone()]);
            }
        }

        let pandoc = ctx.flavor.is_pandoc_compatible();
        let mut tex_lines = std::collections::HashMap::new();
        mark_literals(ctx, ctx, &lines, &tables, &mut literal, &mut tex_lines, &mut tex);
        let native = ctx.native_list_source();
        if pandoc {
            for range in note_bodies(ctx) {
                if literal[range.start] && tables[range.start] {
                    continue;
                }
                let containers: Vec<_> = lines[range.clone()]
                    .iter()
                    .map(|line| Container::parse(line, true))
                    .collect();
                mark_nested_fences(
                    &native,
                    range.start,
                    &containers,
                    &mut literal[range.clone()],
                    &mut resumed[range.clone()],
                );
            }
            if resumed.contains(&true) {
                // A lazy closer looks like an unclosed opener to CommonMark.
                // Mask its delimiter once for the document so HTML tags
                // and TeX after it are visible at their original offsets.
                let mut visible = ctx.content.as_bytes().to_vec();
                for i in 1..resumed.len() {
                    if resumed[i] && !resumed[i - 1] {
                        let info = &ctx.lines[i - 1];
                        let line = info.content(ctx.content).trim_end_matches([' ', '\t']);
                        let start = line.trim_end_matches(['~', '`']).len();
                        visible[info.byte_offset + start..info.byte_offset + line.len()].fill(b' ');
                    }
                }
                let visible = String::from_utf8(visible).expect("only ASCII fence delimiters are masked");
                let parsed = LintContext::new(&visible, ctx.flavor, None);
                mark_literals(ctx, &parsed, &lines, &tables, &mut literal, &mut tex_lines, &mut tex);
                // The original parse treats the rest of the note as
                // code. Preserve complete inline spans recovered across
                // a newline before any collector can trim their indent.
                for i in 0..resumed.len().saturating_sub(1) {
                    if resumed[i]
                        && (super::line_ends_in_code_span(&parsed, i)
                            || parsed.is_in_link(parsed.lines[i].byte_offset + lines[i].len()))
                    {
                        literal[i..=i + 1].fill(true);
                    }
                }
                // A quoted fence can itself be display math content.
                // Only a pair within the same source paragraph can bind.
                for note in &ctx.footnote_lines {
                    let mut opening = None;
                    for i in note.clone() {
                        let line = lines[i].trim_matches([' ', '\t']);
                        if line.is_empty() {
                            opening = None;
                        } else if line == "$$" && (ctx.lines[i].in_math_block || parsed.lines[i].in_math_block) {
                            if let Some(start) = opening.take() {
                                literal[start..=i].fill(true);
                            } else if !literal[i] {
                                opening = Some(i);
                            }
                        }
                    }
                }
            }
        }
        for range in note_bodies(ctx) {
            if literal[range.start] && tables[range.start] {
                continue;
            }
            let body = &lines[range.clone()];
            if ctx.flavor == MarkdownFlavor::MkDocs {
                mark_mkdocs_terms(body, &mut literal[range.clone()]);
            }
            let containers: Vec<_> = body.iter().map(|line| Container::parse(line, pandoc)).collect();
            mark_nested_blocks(
                ctx,
                range.start,
                &containers,
                &tables[range.clone()],
                &parsed_items,
                &mut literal[range.clone()],
            );
            if pandoc {
                // A lazy underline or a definition marker separated by
                // one blank can belong to the outer document.
                let end = (range.end + 2).min(lines.len());
                mark_single_line_terms(&lines[range.start..end], &mut literal[range.clone()]);
                let start = range.start;
                mark_tables(
                    body,
                    &containers,
                    &mut tables[range.clone()],
                    |idx| literal[start + idx] || (ctx.lines[start + idx].in_code_block && !resumed[start + idx]),
                    |idx| tex_lines.get(&(start + idx)).copied(),
                    TableScope::Footnote {
                        start,
                        dividers: &mut dividers,
                    },
                    |_, _| {},
                );
            }
            // The table scanner needs to see heading boundaries. Once it
            // has assigned the rows, keep the heading itself verbatim.
            for (i, line) in range.clone().zip(containers) {
                // Python-Markdown needs no space after the number signs.
                if !tables[i]
                    && (crate::utils::regex_cache::ATX_HEADING_REGEX.is_match(line.body)
                        || (ctx.flavor == MarkdownFlavor::MkDocs && line.body.starts_with('#')))
                {
                    literal[i] = true;
                }
            }
        }
        if pandoc && (ctx.content.contains(['`', '$']) || ctx.content.contains("](")) {
            mark_inline_notes(ctx, &mut literal);
        }
        if let Some(quoted) = quoted {
            for (flag, protected) in literal.iter_mut().zip(quoted) {
                *flag |= protected;
            }
        }
        Self {
            tex: SkipRegions::new(tex),
            tables,
            literal,
            resumed,
            parsed_items,
            table_items,
            dividers,
        }
    }
}

/// Pandoc can read a definition-looking line as part of the preceding
/// code span, link or formula. Resolve each candidate paragraph once,
/// keeping byte offsets while hiding soft breaks and container prefixes.
fn mark_inline_notes(ctx: &LintContext, keep: &mut [bool]) {
    let mut through = 0;
    for note in &ctx.footnote_lines {
        let marker = note.start;
        if marker == 0 || marker < through {
            continue;
        }
        let boundary = |i: usize| {
            let info = &ctx.lines[i];
            // Heading and block flags can come from the contents of
            // the very span we are resolving.
            info.is_blank || info.in_front_matter
        };
        if boundary(marker - 1) {
            continue;
        }
        let mut first = marker - 1;
        while first > through && !boundary(first - 1) {
            first -= 1;
        }
        let mut end = marker + 1;
        while end < ctx.lines.len() && !boundary(end) {
            end += 1;
        }
        through = end;
        let base = ctx.lines[first].byte_offset;
        let last = &ctx.lines[end - 1];
        let raw = &ctx.content[base..last.byte_offset + last.content(ctx.content).len()];
        if !raw.contains(['`', '$']) && !raw.contains("](") {
            continue;
        }
        let mut paragraph = raw.replace(['\r', '\n'], " ").into_bytes();
        // A closing angle destination can start a line with `>)`.
        // Only remove quote markers already present at the opener.
        let depth = ctx.lines[first]
            .blockquote
            .as_ref()
            .map_or(0, |quote| quote.nesting_level);
        for info in &ctx.lines[first..end] {
            let line = info.content(ctx.content);
            let start = info.byte_offset - base;
            let prefix = crate::utils::blockquote::quote_margin_len(line, depth).unwrap_or(0);
            if let Some(body) = line.get(prefix..) {
                let padding = super::source_list_marker(body).map_or(0, |marker| marker.text.len());
                paragraph[start..start + prefix + padding].fill(b' ');
            }
        }
        let paragraph = String::from_utf8(paragraph).expect("only complete prefixes are masked");
        for (start, stop) in crate::utils::text_reflow::inline_literal_ranges(&paragraph) {
            let a = ctx.line_number_at_offset(base + start) - 1;
            let b = ctx.line_number_at_offset(base + stop - 1);
            let next = ctx.footnote_lines.partition_point(|range| range.start <= a);
            if ctx.footnote_lines.get(next).is_some_and(|range| range.start < b) {
                keep[a..b].fill(true);
            }
        }
    }
}

/// A note label followed by `$$` can look like a reference definition.
/// Read just the opening paragraph in its own indentation, then map
/// matched display rows back by line number.
pub(super) fn opening_math_end(ctx: &LintContext, start: usize, first: &str, brackets: bool) -> usize {
    if !(first.contains("$$") || brackets && first.trim() == r"\[") {
        return start;
    }
    let Ok(idx) = ctx.footnote_lines.binary_search_by_key(&start, |r| r.start) else {
        return start;
    };
    let mut paragraph = first.to_owned();
    for info in &ctx.lines[start + 1..ctx.footnote_lines[idx].end] {
        if info.is_blank {
            break;
        }
        let line = info.content(ctx.content);
        paragraph.push('\n');
        paragraph.push_str(
            line.strip_prefix("    ")
                .or_else(|| line.strip_prefix('\t'))
                .unwrap_or(line),
        );
    }
    let parsed = LintContext::new(&paragraph, ctx.flavor, None);
    if brackets && first.trim() == r"\[" {
        return start
            + parsed
                .bracket_display_math_lines()
                .multiline
                .iter()
                .take_while(|&&v| v)
                .count();
    }
    parsed
        .math_spans_on_line(1)
        .iter()
        .find(|s| s.is_display && s.end_line > 1)
        .map_or(start, |s| start + s.end_line)
}

fn literal_spans(ctx: &LintContext, parsed: &LintContext, lines: &[&str], literal: &mut [bool]) -> Vec<Range<usize>> {
    // A literal block can contain an apparent footnote definition.
    // Match outside openers across the document, but only pair a
    // command starting in a note with a closer in that same note.
    let mut spans = Vec::new();
    if ctx.content.contains('<') {
        html_spans(parsed, &ctx.footnote_lines, literal, &mut spans);
    }
    let pandoc = ctx.flavor.is_pandoc_compatible();
    if pandoc && ctx.content.contains('\\') {
        let html = &spans[..];
        let mut tex = Vec::new();
        for (pass, range) in std::iter::once(0..lines.len())
            .chain(ctx.footnote_lines.iter().cloned())
            .enumerate()
        {
            let outside = pass == 0;
            let start = range.start;
            let opaque = |idx: usize, byte: usize| {
                let info = &ctx.lines[start + idx];
                parsed.lines[start + idx].in_code_block
                    || info.in_front_matter
                    || info.in_math_block
                    || (outside && info.in_footnote_definition)
                    || html
                        .get(html.partition_point(|span| span.end <= byte))
                        .is_some_and(|span| span.contains(&byte))
            };
            let keep = &literal[range.clone()];
            mark_tex(parsed, start, keep, opaque, &mut tex);
            mark_tex_arguments(parsed, start, &lines[range], keep, opaque, &mut tex);
        }
        spans.extend(tex);
        spans.sort_unstable_by_key(|span| (span.start, std::cmp::Reverse(span.end)));
    }
    let mut through = 0;
    spans.retain(|span| {
        if span.start < through {
            return false;
        }
        through = span.end;
        true
    });
    spans
}

fn mark_literals(
    ctx: &LintContext,
    parsed: &LintContext,
    lines: &[&str],
    tables: &[bool],
    literal: &mut [bool],
    tex_lines: &mut std::collections::HashMap<usize, TexLine>,
    tex_regions: &mut Vec<(usize, usize)>,
) {
    let pandoc = ctx.flavor.is_pandoc_compatible();
    let spans = literal_spans(ctx, parsed, lines, literal);
    for ((flag, info), table) in literal.iter_mut().zip(&ctx.lines).zip(tables) {
        *flag &= info.in_footnote_definition || *table;
    }
    for span in spans {
        if pandoc && ctx.content[span.clone()].starts_with('\\') {
            tex_regions.push((span.start, span.end));
        }
        let first = ctx.line_number_at_offset(span.start) - 1;
        let end = ctx.line_number_at_offset(span.end - 1);
        // An apparent definition can be inside a multiline command.
        // Keep the command intact, including its opening arguments.
        if ctx.lines[first..end].iter().any(|info| info.in_footnote_definition) {
            literal[first..end].fill(true);
            if pandoc && ctx.content[span.clone()].starts_with('\\') {
                if first + 1 == end && ctx.content[span].starts_with("\\begin") {
                    tex_lines.insert(first, TexLine::Environment);
                } else if first + 2 == end && is_tex_block_command(lines[first].trim()) {
                    tex_lines.insert(first, TexLine::ContinuedCommand);
                }
            }
        }
    }
}

/// Keep the lines of a paired highlight shortcode, its tags included. Both
/// delimiter styles can contain literal Markdown examples.
fn mark_highlights(ctx: &LintContext, keep: &mut [bool]) {
    let matched = crate::utils::shortcode_utils::active_highlights(ctx.content, |_| false)
        .into_iter()
        .map(|pair| {
            (
                ctx.line_number_at_offset(pair.opener.0) - 1,
                ctx.line_number_at_offset(pair.closer.1 - 1) - 1,
            )
        })
        .collect();
    mark_matched(keep, matched);
}

/// A Python-Markdown destination can contain spaces and newlines
/// rejected by CommonMark. Require evidence that it ends on this line
/// before treating trailing spaces as a Markdown hard break.
pub(super) fn open_destination(line: &str) -> bool {
    let bytes = line.as_bytes();
    let mut depth = 0usize;
    let mut until = None;
    let mut i = 0;
    while i < bytes.len() {
        let ch = bytes[i];
        if ch == b'\\' {
            i += 2;
            continue;
        }
        if let Some(close) = until {
            if ch == close {
                until = None;
            }
        } else if depth == 0 {
            if ch == b']' && bytes.get(i + 1) == Some(&b'(') {
                depth = 1;
                i += 1;
            }
        } else {
            match ch {
                b'(' => depth += 1,
                b')' => depth -= 1,
                b'<' => until = Some(b'>'),
                b'\'' | b'"' if bytes[i - 1].is_ascii_whitespace() => until = Some(ch),
                _ => {}
            }
        }
        i += 1;
    }
    depth > 0
}

/// Preserve template values, including blank lines inside a string.
/// In Jinja a capture can also include Markdown between two statements.
fn mark_templates(ctx: &LintContext, keep: &mut [bool]) {
    let mut stack = Vec::new();
    let mut captures = Vec::new();
    for &(start, end) in ctx.jinja_ranges() {
        let first = ctx.line_number_at_offset(start) - 1;
        let last = ctx.line_number_at_offset(end - 1) - 1;
        if first < last {
            keep[first..=last].fill(true);
        }
        let Some(body) = ctx.content[start..end]
            .strip_prefix("{%")
            .and_then(|s| s.strip_suffix("%}"))
        else {
            continue;
        };
        let body = body.trim_matches(['+', '-', ' ', '\t', '\r', '\n']);
        // The argument list can touch the keyword in {% call(user) ... %}.
        let Some(keyword) = body
            .split(|c: char| !c.is_alphanumeric() && c != '_')
            .next()
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        if let Some(&(open, line)) = stack.last() {
            if keyword.strip_prefix("end") == Some(open) {
                stack.pop();
                captures.push((line, last));
                continue;
            }
            if open == "raw" {
                continue;
            }
        }
        // A set capture accepts filters with their own keyword arguments.
        let target = body.split_once('|').map_or(body, |(target, _)| target);
        if matches!(keyword, "macro" | "raw" | "filter" | "call") || (keyword == "set" && !target.contains('=')) {
            stack.push((keyword, first));
        }
    }
    mark_matched(keep, captures);
    for (line, flag) in ctx.lines.iter().zip(keep) {
        *flag |= line.in_jsx_expression || line.in_jsx_block;
    }
}

/// A raw element or comment inside an HTML block can continue past
/// the blank line that ends the outer Markdown block. Walk both kinds
/// of opener in source order, including tags after a comment's end.
fn html_spans(ctx: &LintContext, notes: &[Range<usize>], keep: &mut [bool], spans: &mut Vec<Range<usize>>) {
    let mut pending: Option<(usize, &str, bool)> = None;
    let mut raw: Vec<&crate::lint_context::HtmlTag> = Vec::new();
    let mut suspended = None;
    let tags = ctx.html_tags();
    let mut tags = tags.iter().peekable();
    let mut resume: usize = 0;
    let mut remaining = notes.iter().peekable();
    let mut spills = false;
    for (i, info) in ctx.lines.iter().enumerate() {
        // A pre element ends with its list item. A raw-text child
        // can consume that end tag and the markup between notes.
        if let Some(note) = remaining.next_if(|note| note.end == i) {
            let start = ctx.lines[note.start].byte_offset;
            if let Some(first) = raw.first()
                && first.byte_offset >= start
            {
                spills |= raw.last().is_some_and(|tag| tag.tag_name != "pre");
                spans.push(first.byte_offset..info.byte_offset);
                raw.clear();
            }
            if pending.is_some_and(|(first, _, _)| first >= start) {
                pending = None;
            }
            if let Some((elements, comment, count)) = suspended.take() {
                // Keep the ranges in source order. The outer span can
                // still turn out to be inside TeX, so protect only the
                // literals that belong to this note.
                for span in spans.drain(count..) {
                    let first = ctx.line_number_at_offset(span.start) - 1;
                    let end = ctx.line_number_at_offset(span.end - 1);
                    keep[first..end].fill(true);
                }
                raw = elements;
                pending = comment;
            }
        }
        // A renderer can move a note outside the raw element that
        // surrounds its definition. Read that note on its own.
        if remaining.peek().is_some_and(|note| note.start == i)
            && (!raw.is_empty() || pending.is_some() && !ctx.flavor.is_pandoc_compatible())
        {
            suspended = Some((std::mem::take(&mut raw), pending.take(), spans.len()));
        }
        let line = info.content(ctx.content);
        let mut cursor = resume.saturating_sub(info.byte_offset);
        while cursor < line.len() {
            if let Some((first, end, inline)) = pending {
                let Some(close) = line[cursor..].find(end) else { break };
                cursor += close + end.len();
                // The inline tokenizer keeps comments atomic. Splitting
                // the paragraph here can separate a tag from its attributes.
                if raw.is_empty() && (first < info.byte_offset || !inline) {
                    spans.push(first..info.byte_offset + cursor);
                }
                pending = None;
                continue;
            }
            let Some(pos) = line[cursor..].find('<') else { break };
            let pos = pos + cursor;
            cursor = pos + 1;
            let byte = info.byte_offset + pos;
            while tags.next_if(|tag| tag.byte_offset < byte).is_some() {}
            let tag = tags.next_if(|tag| tag.byte_offset == byte);
            // An unmatched inline example cannot own a subsequent
            // raw block, even when that block uses the same tag.
            if let Some(first) = raw.first()
                && tag.is_some_and(|tag| !tag.is_closing)
                && ctx.html_block_range_at(byte).is_some()
                && ctx.html_block_range_at(first.byte_offset).is_none()
                && !ctx.lines[first.line - 1].in_footnote_definition
            {
                raw.clear();
            }
            if let Some(open) = raw.last() {
                if let Some(tag) = tag.filter(|tag| tag.is_closing && tag.tag_name == open.tag_name) {
                    let start = open.byte_offset;
                    raw.pop();
                    if raw.is_empty() {
                        spans.push(start..tag.byte_end);
                    }
                    resume = tag.byte_end;
                    cursor = resume - info.byte_offset;
                    continue;
                }
                // Only pre admits nested markup. In script and style
                // bodies, even comment markers are literal text.
                if open.tag_name != "pre" {
                    continue;
                }
            }
            if info.in_code_block
                || info.in_front_matter
                || info.in_math_block
                || ctx.is_in_code_span_byte_with_or_without_math(byte)
            {
                continue;
            }
            if let Some(tag) = tag {
                resume = tag.byte_end;
                cursor = resume - info.byte_offset;
                let end = ctx.line_number_at_offset(resume - 1);
                let text = &ctx.content[byte..resume - 1];
                // Joining a newline in a quoted value changes its bytes.
                // The inline tokenizer also stops at the first '>'.
                let follows_literal = spans.last().is_some_and(|span| span.end > info.byte_offset);
                if text.contains('>')
                    || (end > i + 1 && (follows_literal || keep[i..end].contains(&true) || quoted_newline(text)))
                {
                    keep[i..end].fill(true);
                }
                if !tag.is_closing
                    && (!tag.is_self_closing
                        || !ctx.flavor.supports_jsx() && remaining.peek().is_some_and(|note| note.contains(&i)))
                    && TYPE_1_BLOCK_ELEMENTS.contains(&tag.tag_name.as_str())
                {
                    raw.push(tag);
                }
                continue;
            }
            let rest = &line[pos..];
            if crate::utils::html_block::opens_untagged_html_block(rest) && !is_backslash_escaped(line, pos) {
                let (open, close) = if rest.starts_with("<!--") {
                    ("<!--", "-->")
                } else if rest.starts_with("<?") {
                    ("<?", "?>")
                } else if rest.starts_with("<![CDATA[") {
                    ("<![CDATA[", "]]>")
                } else {
                    ("<!", ">")
                };
                cursor = pos + open.len();
                let inline = open == "<!--"
                    || (open == "<?"
                        && rest
                            .split_once(close)
                            .is_some_and(|(body, _)| !body.contains(char::is_whitespace)));
                pending = Some((byte, close, inline));
            }
        }
    }
    if let Some(first) = raw.first() {
        let opening = first.byte_offset;
        if let Some(note) = remaining.peek()
            && opening >= ctx.lines[note.start].byte_offset
        {
            spills |= raw.last().is_some_and(|tag| tag.tag_name != "pre");
            spans.push(opening..ctx.content.len());
        } else if let Some((_, end)) = ctx.html_block_range_at(opening) {
            spans.push(opening..end);
        } else if ctx.lines[ctx.line_number_at_offset(opening) - 1].in_footnote_definition {
            spans.push(opening..ctx.content.len());
        }
    }
    if spills {
        // Reference order can differ from definition order.
        for note in notes {
            keep[note.clone()].fill(true);
        }
    }
}

fn quoted_newline(tag: &str) -> bool {
    let mut quote = None;
    for byte in tag.bytes() {
        match byte {
            b'\n' if quote.is_some() => return true,
            b'\'' | b'"' if quote.is_none() => quote = Some(byte),
            _ if quote == Some(byte) => quote = None,
            _ => {}
        }
    }
    false
}

/// Python-Markdown consumes indented continuation blocks after one blank
/// line. Another blank ends the note and the indentation starts code.
fn mark_detached_code(lines: &[&str], keep: &mut [bool]) {
    let mut blanks = 0;
    let mut detached = false;
    for (i, line) in lines.iter().enumerate().skip(1) {
        if line.trim_matches([' ', '\t', '\r']).is_empty() {
            blanks += 1;
            continue;
        }
        detached = (detached || blanks >= 2) && crate::utils::calculate_indentation_width_default(line) >= 4;
        keep[i] |= detached;
        blanks = 0;
    }
}

/// The argument of a verb command is delimited by the first
/// non-letter after the command name, on this physical line.
fn verb_length(text: &str) -> Option<usize> {
    let after = text.strip_prefix("\\verb")?;
    let after = after.strip_prefix('*').unwrap_or(after);
    let delimiter = after.chars().next()?;
    if delimiter.is_ascii_alphabetic() || delimiter.is_whitespace() {
        return None;
    }
    let end = after[delimiter.len_utf8()..].find([delimiter, '\r', '\n'])?;
    after[delimiter.len_utf8() + end..]
        .starts_with(delimiter)
        .then_some(text.len() - after.len() + end + 2 * delimiter.len_utf8())
}

/// Beamer overlay specifications precede the braced arguments. A
/// letters-only token is an HTML tag unless it names a Beamer mode.
fn overlay_length(text: &str) -> Option<usize> {
    static OVERLAY: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"^<([\p{L}\p{N} +,:@|-]+)>").unwrap());
    let captures = OVERLAY.captures(text)?;
    let spec = &captures[1];
    (matches!(
        spec,
        "beamer" | "presentation" | "trans" | "handout" | "article" | "second"
    ) || !spec.chars().all(char::is_alphabetic))
    .then_some(spec.len() + 2)
}

/// Numeric dimensions and Beamer overlays can stand alone or be
/// immediately followed by a group. Do not consume a partial unit.
fn tex_prefix(text: &str) -> Option<usize> {
    static DIMENSION: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"^=?[ \t]*-?(?:[0-9]+\.?[0-9]*|\.[0-9]+)(?:pt|pc|in|bp|cm|mm|dd|cc|sp|em|ex|mu|px)?")
            .unwrap()
    });
    let len = match text.as_bytes().first()? {
        b'<' => overlay_length(text)?,
        b'0'..=b'9' | b'.' | b'-' | b'=' => DIMENSION.find(text)?.end(),
        _ => return None,
    };
    (len == text.len() || text[len..].starts_with(['{', '['])).then_some(len)
}

/// Index balanced groups before scanning commands. An unmatched opener
/// must not hide a later command. Looking forward separately from every
/// unmatched opener would repeatedly scan the rest of the definition.
fn tex_groups<'a>(lines: impl DoubleEndedIterator<Item = (usize, &'a str)>) -> std::collections::HashMap<usize, usize> {
    #[derive(Clone, Copy, Default)]
    struct Suffix {
        brace: Option<usize>,
        bracket: Option<usize>,
    }

    let mut groups = std::collections::HashMap::new();
    let mut after = Vec::new();
    let mut next = Suffix::default();
    let mut tokens = Vec::new();
    for (base, line) in lines.rev() {
        tokens.clear();
        let bytes = line.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            match bytes[i] {
                b'\\' => {
                    i += verb_length(&line[i..]).unwrap_or(2);
                    continue;
                }
                ch @ (b'{' | b'}' | b'[' | b']' | b'%') => tokens.push((base + i, ch)),
                _ => {}
            }
            i += 1;
        }
        let line_end = next;
        for &(at, ch) in tokens.iter().rev() {
            match ch {
                // A percent hides the rest of this line only for a
                // group that started before the comment.
                b'%' => next = line_end,
                b'}' => {
                    after.push((at, next));
                    next.brace = Some(after.len() - 1);
                }
                b'{' => {
                    if let Some(idx) = next.brace {
                        let (close, rest) = after[idx];
                        groups.insert(at, close);
                        next = rest;
                    }
                }
                // Inside an option, only balanced braces shield a ].
                // A second [ and stray braces are literal.
                b']' => next.bracket = Some(at),
                b'[' => {
                    if let Some(close) = next.bracket {
                        groups.insert(at, close);
                    }
                }
                _ => unreachable!(),
            }
        }
    }
    groups
}

#[derive(Default)]
struct TexArguments {
    required: usize,
    completed: usize,
    definition: bool,
    option: bool,
    commented: bool,
}

impl TexArguments {
    fn new(name: &str) -> Self {
        let required = match name {
            "newcommand" | "renewcommand" | "providecommand" | "DeclareRobustCommand" | "parbox" => 2,
            "newenvironment" | "renewenvironment" => 3,
            _ => 0,
        };
        Self {
            required,
            definition: required > 0 && name != "parbox",
            ..Self::default()
        }
    }

    fn expects_body(&self) -> bool {
        self.completed > 0 && self.completed < self.required
    }

    fn accepts_comment(&self) -> bool {
        self.expects_body() || (self.required == 0 && self.completed == 0 && self.option)
    }
}

fn extend_tex_span(spans: &mut Vec<Range<usize>>, opening: usize, end: usize) {
    if let Some(span) = spans.last_mut().filter(|span| span.start == opening) {
        span.end = end;
    } else {
        spans.push(opening..end);
    }
}

/// Pandoc raw commands can hold several paragraphs in an argument,
/// including a command following ordinary prose on the same line.
fn mark_tex_arguments(
    ctx: &LintContext,
    start: usize,
    lines: &[&str],
    keep: &[bool],
    opaque: impl Fn(usize, usize) -> bool,
    spans: &mut Vec<Range<usize>>,
) {
    let mut command = None;
    let mut args = TexArguments::default();
    let source = || {
        lines.iter().enumerate().map(|(i, &line)| {
            let info = &ctx.lines[start + i];
            (info.byte_offset + info.content(ctx.content).len() - line.len(), line)
        })
    };
    let groups = tex_groups(source());
    let mut resume = 0;
    for (i, (base, line)) in source().enumerate() {
        if base + line.len() <= resume && base < resume {
            continue;
        }
        if keep[i] || line.trim().is_empty() {
            if keep[i] || !(args.definition && args.commented && args.expects_body()) {
                command = None;
            }
            continue;
        }
        let mut cursor = resume.saturating_sub(base);
        let bytes = line.as_bytes();
        while cursor < bytes.len() {
            let at = cursor;
            let ch = bytes[at];
            cursor += 1;
            // Consume an escaped pair once. Scanning back to the start
            // of a run for each backslash makes long runs quadratic.
            if ch == b'\\' {
                if let Some(len) = verb_length(&line[at..]) {
                    if !opaque(i, base + at) && !ctx.is_in_code_span_byte_with_or_without_math(base + at) {
                        spans.push(base + at..base + at + len);
                    }
                    command = None;
                    cursor = at + len;
                    continue;
                }
                if bytes
                    .get(cursor)
                    .is_some_and(|b| matches!(b, b'\\' | b'%' | b'{' | b'}' | b'[' | b']'))
                {
                    command = None;
                    cursor += 1;
                    continue;
                }
            } else if ch == b'%' {
                // Outside arguments a percent can be plain Markdown.
                // Definitions can span successive comments while waiting
                // for a body. Ordinary options permit a single comment.
                if let Some((_, opening)) = command
                    && args.accepts_comment()
                {
                    extend_tex_span(spans, opening, base + bytes.len());
                    if args.commented && !args.definition {
                        command = None;
                    }
                    args.commented = true;
                    break;
                }
            }
            if ch == b'\\' {
                cursor = line.len() - line[cursor..].trim_start_matches(char::is_alphabetic).len();
                let name = &line[at + 1..cursor];
                // The macro name in \newcommand\name need not be braced.
                if command.is_some() && args.definition && args.required == 2 && args.completed == 0 && !name.is_empty()
                {
                    args.completed = 1;
                    continue;
                }
                args = TexArguments::new(name);
                command = (!matches!(name, "" | "textbf" | "textit" | "section")
                    && !opaque(i, base + at)
                    && !ctx.is_in_code_span_byte_with_or_without_math(base + at))
                .then_some((i, base + at));
                if command.is_some() && matches!(name, "def" | "gdef" | "edef" | "xdef") {
                    // A macro's parameters may contain delimiters,
                    // as in \def\foo#1,#2{...}. Only advance to a
                    // replacement group on this line.
                    static PARAMETERS: std::sync::LazyLock<regex::Regex> =
                        std::sync::LazyLock::new(|| regex::Regex::new(r"^[ \t]*\\[a-zA-Z]+[^\s\\%{}]*\{").unwrap());
                    if let Some(params) = PARAMETERS.find(&line[cursor..]) {
                        cursor += params.end() - 1;
                    }
                }
                continue;
            }
            if ch == b'*' {
                args.option = true;
                continue;
            }
            if ch.is_ascii_whitespace() {
                continue;
            }
            if ch == b'#' && bytes.get(cursor).is_some_and(u8::is_ascii_digit) {
                cursor += 1;
                continue;
            }
            let Some((first, opening)) = command else { continue };
            if args.completed == 0
                && ch.is_ascii()
                && let Some(len) = tex_prefix(&line[at..])
            {
                cursor = at + len;
                if cursor == line.len() {
                    command = None;
                }
                continue;
            }
            if matches!(ch, b'[' | b'{')
                && let Some(&end) = groups.get(&(base + at))
            {
                args.option |= ch == b'[';
                args.completed += usize::from(ch == b'{');
                args.commented = false;
                resume = end + 1;
                if first < i || resume > base + line.len() {
                    extend_tex_span(spans, opening, resume);
                }
                cursor = resume - base;
                continue;
            }
            if args.definition && args.commented && args.expects_body() {
                // An unbraced replacement consumes one token.
                extend_tex_span(
                    spans,
                    opening,
                    base + at + line[at..].chars().next().unwrap().len_utf8(),
                );
            }
            command = None;
        }
    }
}

/// ConTeXt uses paired \startNAME and \stopNAME delimiters. A
/// nested opener without a matching stop is ordinary content. Neither
/// percent comments nor LaTeX commands consume delimiters here.
fn mark_context(
    ctx: &LintContext,
    start: usize,
    keep: &[bool],
    opaque: impl Fn(usize, usize) -> bool,
    body: &str,
    spans: &mut Vec<Range<usize>>,
) {
    static DELIMITER: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"\\(start|stop)(\p{L}+|\[[^\]\r\n]+\])").unwrap());
    let base = ctx.lines[start].byte_offset;
    let mut delimiters: Vec<_> = DELIMITER.captures_iter(body).collect();
    // A stop matches the name as a prefix. A sorted set lets us test
    // this without rescanning the rest of the definition at each start.
    let mut stops = std::collections::BTreeSet::new();
    delimiters.reverse();
    delimiters.retain(|cap| {
        let name = cap.get(2).unwrap().as_str();
        if &cap[1] == "stop" {
            stops.insert(name);
            true
        } else {
            stops.range(name..).next().is_some_and(|stop| stop.starts_with(name))
        }
    });
    let mut stack = Vec::new();
    for cap in delimiters.into_iter().rev() {
        let pos = cap.get(0).unwrap().start();
        let name = cap.get(2).unwrap().as_str();
        let i = ctx.line_number_at_offset(base + pos) - 1 - start;
        if &cap[1] == "start" {
            if stack.is_empty()
                && (opaque(i, base + pos)
                    || keep[i]
                    || is_backslash_escaped(body, pos)
                    || ctx.is_in_code_span_byte_with_or_without_math(base + pos))
            {
                continue;
            }
            stack.push((base + pos, name));
        } else if let Some(&(first, open)) = stack.last()
            && name.starts_with(open)
        {
            stack.pop();
            spans.push(first..base + cap.get(0).unwrap().end());
        }
    }
}

/// A matched raw TeX environment can span several Markdown paragraphs.
fn mark_tex(
    ctx: &LintContext,
    start: usize,
    keep: &[bool],
    opaque: impl Fn(usize, usize) -> bool,
    spans: &mut Vec<Range<usize>>,
) {
    static DELIMITER: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        // A closer can consume TeX comments and blank lines before
        // its argument. An opener still requires a same-line name.
        regex::Regex::new(
            r"%|\\verb|\\(?:(begin)[ \t]*(?:\r?\n[ \t]*)?|(end)(?:[ \t\r\n]|%[^\r\n]*\r?\n)*)\{([^{}\r\n]+)\}",
        )
        .unwrap()
    });
    let base = ctx.lines[start].byte_offset;
    let last = &ctx.lines[start + keep.len() - 1];
    let body = &ctx.content[base..last.byte_offset + last.byte_len];
    if body.contains("\\start") {
        mark_context(ctx, start, keep, &opaque, body, spans);
    }
    if !body.contains("\\begin") {
        return;
    }
    // A literal environment with no end cannot hide a valid block
    // later in the note. Use the same byte positions in both passes.
    let mut last_end = std::collections::HashMap::new();
    let delimiters = DELIMITER
        .captures_iter(body)
        .filter(|captures| !is_backslash_escaped(body, captures.get(0).unwrap().start()))
        .collect::<Vec<_>>();
    for captures in &delimiters {
        if captures.get(2).is_some() {
            last_end.insert(captures.get(3).unwrap().as_str(), captures.get(0).unwrap().start());
        }
    }
    let line = |byte: usize| ctx.line_number_at_offset(base + byte) - 1 - start;
    struct Open {
        first: usize,
        literal: bool,
        previous: Option<usize>,
        fallback: bool,
        nested_end: Option<usize>,
    }
    let mut stack: Vec<Open> = Vec::new();
    let mut opens = std::collections::HashMap::new();
    let mut ends = std::collections::BTreeMap::new();
    let mut active_from = 0;
    // Overlapping minted openers share the next ']' and the language
    // check after it. Cache both, including an absent closing bracket.
    let mut options_end = 0;
    let mut has_language = false;
    let mut resume = 0;
    for captures in delimiters {
        let token = captures.get(0).unwrap();
        let offset = token.start();
        if offset < resume {
            continue;
        }
        let active = stack.len() > active_from;
        let literal = active && stack.last().is_some_and(|entry| entry.literal);
        if token.as_str() == "%" {
            if active {
                resume = offset + body[offset..].find('\n').unwrap_or(body.len() - offset);
            }
            continue;
        }
        if token.as_str() == "\\verb" {
            if !literal && let Some(len) = verb_length(&body[offset..]) {
                resume = offset + len;
            }
            continue;
        }
        let name = captures.get(3).unwrap().as_str();
        let opening = captures.get(1).is_some();
        if opening {
            let first = line(offset);
            if literal
                || (!active
                    && (keep[first]
                        || opaque(first, base + offset)
                        || ctx.is_in_code_span_byte_with_or_without_math(base + offset)))
            {
                continue;
            }
            // Joining a split opener would create an environment.
            // A closing delimiter can itself span two lines.
            if token.as_str().contains('\n') {
                spans.push(base + offset..base + token.end());
                continue;
            }
            // In these environments a verb command is ordinary text.
            // A minted block takes a language and optional settings.
            let literal = matches!(
                name,
                "verbatim"
                    | "Verbatim"
                    | "BVerbatim"
                    | "lstlisting"
                    | "comment"
                    | "tikzpicture"
                    | "tikzcd"
                    | "ly"
                    | "lilypond"
            ) || (name == "minted" && {
                let args = &body[token.end()..];
                if args.starts_with('[') {
                    if token.end() >= options_end {
                        (options_end, has_language) = match args.split_once(']') {
                            Some((_, rest)) => (body.len() - rest.len(), rest.trim_start().starts_with('{')),
                            None => (body.len(), false),
                        };
                    }
                    has_language
                } else {
                    args.starts_with('{')
                }
            });
            if last_end.get(name).is_none_or(|&end| end <= offset) {
                continue;
            }
            if name == "document" && !active {
                // A raw document includes the remainder of the note.
                spans.push(base + offset..base + body.len());
                break;
            }
            let previous = opens.insert(name, stack.len());
            stack.push(Open {
                first: base + offset,
                literal,
                previous,
                fallback: false,
                nested_end: None,
            });
        } else if let Some(&index) = opens.get(name) {
            let first = stack[index].first;
            if index + 1 == stack.len() {
                let entry = stack.pop().unwrap();
                active_from = active_from.min(stack.len());
                if let Some(outer) = entry.previous {
                    opens.insert(name, outer);
                    // Raw TeX can contain an example of its own opening
                    // delimiter. Structured environments require a pair.
                    if !matches!(
                        name,
                        "quote" | "quotation" | "center" | "abstract" | "figure" | "table" | "proof"
                    ) {
                        stack[outer].nested_end.get_or_insert(base + token.end());
                    }
                } else {
                    opens.remove(name);
                }
            } else if !stack[index].fallback {
                // An outer closer may be an example in a nested block.
                // Keep the first possible match if the inner opener is
                // unpaired. Older entries can still match, but must not
                // hide prose or independent environments that follow.
                stack[index].fallback = true;
                active_from = stack.len();
            } else {
                continue;
            }
            // A complete nested match supersedes its provisional end.
            ends.insert(first, base + token.end());
        }
    }
    // Only unmatched openers remain. Prefer a complete match, then
    // the first nested closer, leaving subsequent blocks independent.
    while let Some(entry) = stack.pop() {
        if let Some(end) = entry.nested_end {
            ends.entry(entry.first).or_insert(end);
            if let Some(outer) = entry.previous {
                stack[outer].nested_end.get_or_insert(end);
            }
        }
    }
    spans.extend(ends.into_iter().map(|(first, end)| first..end));
}

fn mark_matched(keep: &mut [bool], matched: Vec<(usize, usize)>) {
    // Even an unclosed outer environment can contain a complete block.
    // Visit outer matches first, so nested ranges are filled just once.
    let mut low = keep.len();
    for (first, last) in matched.into_iter().rev() {
        if first < low {
            keep[first..=last.min(low - 1)].fill(true);
            low = first;
        }
    }
}

/// Remove just the footnote indentation. Extra whitespace changes
/// whether Pandoc sees a line block, a continuation or ordinary prose.
fn note_content(line: &str) -> &str {
    let mut rest = line;
    for _ in 0..4 {
        if let Some(after) = rest.strip_prefix('\t') {
            return after;
        }
        let Some(after) = rest.strip_prefix(' ') else {
            return line;
        };
        rest = after;
    }
    rest
}

fn mark_pandoc_blocks(lines: &[&str], keep: &mut [bool]) {
    // Div delimiters bound paragraphs even without a blank line.
    // The text between them remains eligible for reflow.
    for (line, literal) in lines.iter().zip(keep.iter_mut()) {
        let text = line.trim_start_matches([' ', '\t']);
        if text.starts_with(":::")
            && (crate::utils::pandoc::is_div_open(text) || crate::utils::pandoc::is_div_close(text))
        {
            *literal = true;
        }
    }
    let pipe = |s: &str| {
        s.strip_prefix('|')
            .is_some_and(|tail| tail.is_empty() || tail.starts_with([' ', '\t']))
    };
    let mut i = 0;
    while i < lines.len() {
        let start = i;
        i += 1;
        if keep[start] || (start > 0 && !lines[start - 1].trim().is_empty() && !keep[start - 1]) {
            continue;
        }
        let line = if start == 0 {
            lines[start].trim_start()
        } else {
            note_content(lines[start])
        };
        if line.trim_end() == "---" && lines.get(i).is_some_and(|s| !s.trim().is_empty()) {
            // Metadata may contain blank lines. A blank immediately
            // after the opening rule instead introduces ordinary prose.
            let mut end = i;
            let mut mapping = false;
            while end < lines.len() {
                let content = note_content(lines[end]).trim_end();
                if matches!(content, "---" | "...") {
                    if mapping {
                        keep[start..=end].fill(true);
                        i = end + 1;
                    }
                    break;
                }
                mapping |= content.contains(':') || content.starts_with('{');
                end += 1;
            }
        } else if pipe(line) && start > 0 {
            keep[start] = true;
            while i < lines.len() {
                let content = note_content(lines[i]);
                if content.trim().is_empty() || !(pipe(content) || content.starts_with([' ', '\t'])) {
                    break;
                }
                keep[i] = true;
                i += 1;
            }
        } else if start > 0 && pipe(line.trim_start_matches([' ', '\t'])) {
            // Removing residual indentation would create a line block.
            while i < lines.len() && !lines[i].trim().is_empty() {
                i += 1;
            }
            keep[start..i].fill(true);
        }
    }
}

/// Pandoc terms and Setext titles occupy one line. Both wrapping a
/// title and joining lines above a marker can change block structure.
/// Indented colon definitions are handled by the definition parser.
fn mark_single_line_terms(lines: &[&str], keep: &mut [bool]) {
    let mut i = 1;
    while i < lines.len() {
        let text = lines[i].trim_start_matches([' ', '\t']);
        let indent = crate::utils::calculate_indentation_width_default(lines[i]);
        let marker = |ch| {
            text.strip_prefix(ch)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with([' ', '\t']))
        };
        let title = indent == 0 && super::is_setext_underline_content(text);
        let definition = (indent < 8 && marker('~')) || (indent < 4 && marker(':'));
        if !title && !definition {
            i += 1;
            continue;
        }
        let mut end = i;
        while end > 0 && lines[end - 1].trim().is_empty() {
            end -= 1;
        }
        let mut first = end;
        while first > 0 && !lines[first - 1].trim().is_empty() {
            first -= 1;
        }
        // Inside a note Pandoc folds blank runs before an indented
        // definition. A lazy marker across a blank can only attach to
        // a term in the outer document, starting at the note marker.
        let across_blank = definition && (indent >= 4 || (first == 0 && i == end + 1));
        if first == end || first >= keep.len() || (i != end && !across_blank) {
            i += 1;
            continue;
        }
        while i < lines.len() && !lines[i].trim().is_empty() {
            i += 1;
        }
        let end = i.min(keep.len());
        keep[first..end].fill(true);
    }
}

/// The visual column at the end of a line prefix.
fn prefix_columns(prefix: &str) -> usize {
    prefix
        .chars()
        .fold(0, |column, c| if c == '\t' { (column / 4 + 1) * 4 } else { column + 1 })
}

/// For each note in `footnote_lines`, the column from which an indented line
/// stays in the note: four past the note's container. One pass over the
/// document finds the enclosing items, however many notes there are.
pub(super) fn note_content_columns(ctx: &LintContext) -> Vec<usize> {
    // Content columns of the items still open at the scanned line. An item in
    // one note closes before the next note without closing the item around both.
    let mut items: Vec<usize> = Vec::new();
    let mut scanned = 0;
    let mut below_blank = false;
    ctx.footnote_lines
        .iter()
        .map(|note| {
            for info in &ctx.lines[scanned..note.start] {
                let line = info.content(ctx.content);
                let text = line.trim_start_matches(['>', ' ', '\t']);
                if let Some(item) = &info.list_item {
                    items.retain(|&content| content <= item.marker_column);
                    items.push(item.content_column);
                } else if below_blank && !text.trim().is_empty() {
                    let column = prefix_columns(&line[..line.len() - text.len()]);
                    items.retain(|&content| content <= column);
                }
                below_blank = text.trim().is_empty();
            }
            scanned = note.start;
            let line = ctx.lines[note.start].content(ctx.content);
            let Some(marker_start) = line.find("[^") else {
                return 0;
            };
            let prefix = &line[..marker_start];
            let marker = prefix.trim_end_matches([' ', '\t']);
            let column = prefix_columns(prefix);
            // The definition's own indentation does not count, only that of
            // the quote or list item around it. One space belongs to a `>`.
            let quote = if marker.is_empty() {
                0
            } else {
                prefix_columns(marker) + 1
            };
            let container = if !marker.is_empty() && !marker.ends_with('>') {
                column
            } else if ctx.flavor == MarkdownFlavor::MkDocs {
                // Python-Markdown nests by whole steps of four columns.
                quote + column.saturating_sub(quote) / 4 * 4
            } else {
                items
                    .iter()
                    .copied()
                    .rfind(|item| (quote..=column).contains(item))
                    .unwrap_or(quote)
            };
            container + 4
        })
        .collect()
}

/// The column of a note reference that starts the line's own text.
fn leading_reference(line: &str) -> Option<usize> {
    let body = line.trim_start_matches(['>', ' ', '\t']);
    let (label, _) = body.strip_prefix("[^")?.split_once(']')?;
    (!label.is_empty() && !label.contains(char::is_whitespace))
        .then(|| prefix_columns(&line[..line.len() - body.len()]))
}

/// After a leading reference has ended a note, Pandoc reads the paragraph it
/// starts as ordinary text and the indented blocks below as code, although
/// the parsed note still covers them. A definition directly below such a
/// paragraph is part of its text and opens no note either.
pub(super) fn mark_ended_notes(ctx: &LintContext, content_columns: &[usize], literal: &mut [bool]) {
    let mut open_paragraph = None;
    for (note, &content) in ctx.footnote_lines.iter().zip(content_columns) {
        let mut ended = open_paragraph == Some(note.start);
        let mut below_blank = false;
        for i in note.clone() {
            let line = ctx.lines[i].content(ctx.content);
            if line.trim_matches(['>', ' ', '\t', '\r']).is_empty() {
                below_blank |= ended;
            } else if below_blank {
                literal[i] = true;
            } else if i > note.start {
                ended |= leading_reference(line).is_some_and(|column| column < content);
            }
        }
        open_paragraph = (ended && !below_blank).then_some(note.end);
    }
}

/// Pandoc ends a note at a line that starts with a note reference, unless the
/// line reaches the note's content column. Such lines have to come at the same
/// places in the text before and after an edit: a new one moves the text after
/// it out of the note, and a lost one moves that text in.
pub(super) fn preserves_note_ends(
    ctx: &LintContext,
    content_columns: &[usize],
    range: Range<usize>,
    replacement: &str,
) -> bool {
    let source = &ctx.content[range.clone()];
    if !source.contains("[^") {
        return true;
    }
    let first = ctx.line_number_at_offset(range.start) - 1;
    let end = first + source.lines().count();
    let from = ctx.footnote_lines.partition_point(|note| note.end <= first);
    let Some(content) = ctx.footnote_lines[from..]
        .iter()
        .zip(&content_columns[from..])
        .take_while(|(note, _)| note.start < end)
        .map(|(_, &column)| column)
        .max()
    else {
        return true;
    };
    // Count the characters of the text itself, which an edit keeps while it
    // changes the spaces, the indentation and the quote markers around them.
    let note_ends = |text: &str| {
        let mut position = 0;
        text.lines()
            .filter_map(|line| {
                let body = line.trim_start_matches(['>', ' ', '\t']);
                let start = position;
                position += body.chars().filter(|c| !c.is_whitespace()).count();
                (leading_reference(line)? < content).then_some(start)
            })
            .collect::<Vec<_>>()
    };
    note_ends(source) == note_ends(replacement)
}

/// The colon must follow the matching bracket, not a later link in
/// the paragraph. A lone backtick is literal in a Pandoc label.
pub(super) fn reference_tail(text: &str) -> Option<&str> {
    let label = crate::utils::text_reflow::bracketed_text(text, 0).or_else(|| {
        let body = text.strip_prefix('[')?;
        let end = body.find(']')?;
        body[..end].contains('`').then_some(&body[..end])
    })?;
    if label.starts_with('^') && !label.contains(char::is_whitespace) && !label.contains(']') {
        return None;
    }
    text[label.len() + 2..].strip_prefix(':')
}

/// A standalone raw command can end a block before the table header.
/// Inline commands, math and commands followed by prose cannot.
fn is_tex_block_command(mut text: &str) -> bool {
    if !text.starts_with('\\') {
        return false;
    }
    let size = text.len();
    let groups = tex_groups(std::iter::once((0, text)));
    while let Some(command) = text.strip_prefix('\\') {
        let args = command.trim_start_matches(char::is_alphabetic);
        let name = &command[..command.len() - args.len()];
        if matches!(
            name,
            "" | "begin" | "end" | "verb" | "textbf" | "textit" | "emph" | "href" | "label" | "LaTeX"
        ) {
            return false;
        }
        text = args.strip_prefix('*').unwrap_or(args).trim_start_matches([' ', '\t']);
        if let Some(len) = tex_prefix(text) {
            text = &text[len..];
        }
        while text.starts_with(['{', '[']) {
            let at = size - text.len();
            let Some(end) = groups.get(&at) else { return false };
            text = text[end + 1 - at..].trim_start_matches([' ', '\t']);
        }
    }
    text.is_empty()
}

/// Pandoc can use a math environment as Setext heading text, even
/// when other raw environments before the same rule introduce a table.
fn math_environment(text: &str) -> bool {
    let Some((name, _)) = text
        .strip_prefix("\\begin")
        .and_then(|s| s.trim_start().strip_prefix('{'))
        .and_then(|s| s.split_once('}'))
    else {
        return false;
    };
    matches!(name, "math" | "displaymath" | "subequations")
        || matches!(
            name.strip_suffix('*').unwrap_or(name),
            "equation" | "align" | "alignat" | "flalign" | "gather" | "multline" | "eqnarray" | "dmath"
        )
}

fn single_indented_header(lines: &[&str], idx: usize, scope: &TableScope) -> bool {
    let column = match scope {
        TableScope::Document => 4,
        TableScope::Footnote { .. } => 8,
    };
    let indented = |line: &str| crate::utils::calculate_indentation_width_default(line) >= column;
    indented(lines[idx])
        && !lines[..idx]
            .iter()
            .rev()
            .find(|line| !line.trim().is_empty())
            .is_some_and(|line| indented(line))
}

/// A standalone HTML construct or reference at the start of a block
/// can be followed immediately by the first row of a Pandoc table.
fn table_prefix_end(lines: &[&str], i: usize, container: &Container, scope: &TableScope) -> Option<usize> {
    let text = lines[i].trim();
    let html = crate::utils::html_block::opens_untagged_html_block(text) && text.ends_with('>');
    let heading = container.body;
    let level = heading.bytes().take(7).take_while(|&b| b == b'#').count();
    // Only the first line of a note shares its line with a definition marker.
    let atx = (i > 0 || matches!(scope, TableScope::Document))
        && (1..=6).contains(&level)
        && (heading.len() == level || heading[level..].starts_with([' ', '\t']));
    let thematic = (heading.starts_with(['*', '_']) || container.quotes > 0 || container.list_column.is_some())
        && crate::lint_context::is_horizontal_rule_content(heading);
    let tail = reference_tail(text);
    if !html && !atx && !thematic && tail.is_none() {
        return None;
    }
    // A solid underline turns even an apparent reference or thematic
    // break into Setext text. A spaced divider can use it as its header.
    if let Some(below) = lines.get(i + 1).map(|s| s.trim()) {
        if super::is_setext_underline_content(below) {
            return Some(i + 2);
        }
        if !html && !atx && below.contains('-') && below.bytes().all(|b| matches!(b, b'-' | b' ' | b'\t')) {
            return None;
        }
    }
    if html || atx || thematic {
        return Some(i + 1);
    }
    let tail = tail?;
    let mut next = i + 1;
    if tail.trim().is_empty() {
        if lines.get(next)?.trim().is_empty() {
            return None;
        }
        next += 1;
    }
    if let Some(title) = lines.get(next).map(|s| s.trim())
        && title.len() >= 2
        && matches!(
            (title.as_bytes()[0], title.as_bytes()[title.len() - 1]),
            (b'"', b'"') | (b'\'', b'\'') | (b'(', b')')
        )
    {
        next += 1;
    }
    Some(next)
}

/// Pandoc also accepts alphabetic, Roman and example markers.
pub(super) fn list_marker(marker: &str, pandoc: bool) -> bool {
    if matches!(marker, "-" | "+" | "*") {
        return true;
    }
    if !pandoc {
        return marker
            .strip_suffix(['.', ')'])
            .is_some_and(|s| !s.is_empty() && s.len() <= 9 && s.bytes().all(|b| b.is_ascii_digit()));
    }
    static ROMAN: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"(?i)^m*(?:cm|cd|d?c*)(?:xc|xl|l?x*)(?:ix|iv|v?i*)$").unwrap());
    let Some(label) = marker
        .strip_prefix('(')
        .and_then(|s| s.strip_suffix(')'))
        .or_else(|| marker.strip_suffix(['.', ')']))
    else {
        return false;
    };
    !label.is_empty()
        && (label == "#"
            || label.bytes().all(|b| b.is_ascii_digit())
            || label
                .strip_prefix('@')
                .is_some_and(|s| s.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | '-')))
            || (label.len() == 1 && label.as_bytes()[0].is_ascii_alphabetic())
            || ((label.bytes().all(|b| b.is_ascii_lowercase()) || label.bytes().all(|b| b.is_ascii_uppercase()))
                && ROMAN.is_match(label)))
}

/// One source line in a definition. Keep the original marker columns
/// while interpreting the block that follows the container prefix.
struct Container<'a> {
    body: &'a str,
    indent: usize,
    quotes: usize,
    list_column: Option<usize>,
    // Where the text of the outermost item on the line starts. In `- - a`,
    // a paragraph below can belong to either item.
    outer_list_column: Option<usize>,
    blank: bool,
}

impl<'a> Container<'a> {
    fn parse(line: &'a str, pandoc: bool) -> Self {
        let indent = crate::utils::calculate_indentation_width_default(line);
        let mut body = line.trim_matches([' ', '\t']);
        let blank = body.is_empty();
        let mut quotes = 0;
        let mut list_end = None;
        let mut outer_end = None;
        if !crate::lint_context::is_horizontal_rule_content(body) {
            let origin = body;
            while !body.is_empty() {
                if let Some(inner) = body.strip_prefix('>') {
                    quotes += 1;
                    body = inner.trim_start_matches([' ', '\t']);
                } else {
                    let end = body.find([' ', '\t']).unwrap_or(body.len());
                    if !list_marker(&body[..end], pandoc) {
                        break;
                    }
                    body = body[end..].trim_start_matches([' ', '\t']);
                    list_end = Some(origin.len() - body.len());
                    outer_end = outer_end.or(list_end);
                }
            }
        }
        let column = |end| {
            let offset = line.len() - line.trim_start_matches([' ', '\t']).len() + end;
            crate::lint_context::column_at(line, offset)
        };
        Self {
            body,
            indent,
            quotes,
            list_column: list_end.map(column),
            outer_list_column: outer_end.map(column),
            blank,
        }
    }

    fn empty(&self) -> bool {
        !self.blank && self.body.is_empty()
    }

    fn fence(&self) -> Option<(u8, usize)> {
        let &ch = self.body.as_bytes().first()?;
        if !matches!(ch, b'~' | b'`') {
            return None;
        }
        let len = self.body.bytes().take_while(|&b| b == ch).count();
        (len >= 3 && (ch != b'`' || !self.body[len..].contains('`'))).then_some((ch, len))
    }
}

/// A Pandoc fence in a quote or list can enclose an unprefixed line.
/// Present those complete examples as ordinary fenced blocks to both
/// parsers, so a lazy closer cannot hide definitions later in the file.
pub(super) fn enclosing_fences<'a>(ctx: &LintContext<'a>) -> Option<LintContext<'a>> {
    if !ctx.flavor.is_pandoc_compatible()
        || ctx.footnote_lines.is_empty()
        || !(ctx.content.contains("~~~") || ctx.content.contains("```"))
    {
        return None;
    }
    let lines: Vec<_> = ctx
        .lines
        .iter()
        .map(|info| Container::parse(info.content(ctx.content), true))
        .collect();
    let mut masked = None;
    // A lazy closer beyond a note can itself open an unmatched
    // CommonMark fence hiding the next definition. Mask only the
    // delimiter so the source remains available to the note scanner.
    let native = ctx.native_list_source();
    for range in note_bodies(ctx) {
        let mut fence = None;
        for i in range {
            let info = &ctx.lines[i];
            if nested_fence(&lines, i, &mut fence, true).is_some()
                && !info.in_footnote_definition
                && native
                    .fenced_block_opened_on_line(info)
                    .is_some_and(|other| !other.closed)
            {
                let bytes = masked.get_or_insert_with(|| ctx.content.as_bytes().to_vec());
                let text = info.content(ctx.content).trim_end_matches([' ', '\t']);
                let first = text.trim_end_matches(['~', '`']).len();
                bytes[info.byte_offset + first..info.byte_offset + text.len()].fill(b' ');
            }
        }
    }
    let mut fence = None;
    let mut through = 0;
    for (i, info) in ctx.lines.iter().enumerate() {
        if i < through {
            continue;
        }
        if let Some(first) = nested_fence(
            &lines,
            i,
            &mut fence,
            !info.in_footnote_definition && !info.in_front_matter,
        ) && ctx.lines[first..=i].iter().any(|row| row.in_footnote_definition)
        {
            // The same delimiter can open a complete code block
            // outside the list. Preserve both readings through its
            // closing line without treating that line as a new opener.
            through = native
                .fenced_block_opened_on_line(info)
                .filter(|block| block.closed)
                .map_or(i + 1, |block| ctx.line_number_at_offset(block.end - 1));
            let bytes = masked.get_or_insert_with(|| ctx.content.as_bytes().to_vec());
            for row in &ctx.lines[first..through] {
                let start = row.byte_offset;
                bytes[start..start + row.content(ctx.content).len()].fill(b' ');
            }
            for index in [first, through - 1] {
                let start = ctx.lines[index].byte_offset;
                bytes[start..start + 3].copy_from_slice(b"~~~");
            }
        }
    }
    masked.map(|bytes| ctx.masked_reflow_context(&String::from_utf8(bytes).expect("only complete lines are masked")))
}

/// Advance one line. Return the opening row only at a matching closer.
fn nested_fence(
    lines: &[Container],
    i: usize,
    fence: &mut Option<(usize, u8, usize)>,
    can_open: bool,
) -> Option<usize> {
    let line = &lines[i];
    let delimiter = line.fence();
    if let Some((first, ch, len)) = *fence {
        let opener = &lines[first];
        if line.list_column.is_none()
            && line.quotes <= opener.quotes
            && delimiter.is_some_and(|(c, n)| c == ch && n >= len && n == line.body.len())
        {
            *fence = None;
            return Some(first);
        }
        if !lines[i - 1].blank
            || line.blank
            || line.quotes > 0
            || opener.list_column.is_some_and(|col| line.indent >= col)
        {
            return None;
        }
        *fence = None;
    }
    if can_open
        && (line.quotes > 0 || line.list_column.is_some())
        && let Some((ch, len)) = delimiter
    {
        *fence = Some((i, ch, len));
    }
    None
}

fn mark_nested_fences(
    ctx: &crate::lint_context::NativeListSource<'_, '_>,
    start: usize,
    lines: &[Container],
    keep: &mut [bool],
    resumed: &mut [bool],
) {
    let mut fence: Option<(usize, u8, usize)> = None;
    let mut after_close = false;
    for (i, line) in lines.iter().enumerate() {
        let info = &ctx.lines[start + i];
        let delimiter = line.fence();
        if after_close {
            // A lazy closer can look like a fresh opener to CommonMark.
            // Stop overriding its code flag at the next fence.
            after_close = info.in_code_block && delimiter.is_none();
            resumed[i] = after_close;
        }
        if let Some(first) = nested_fence(lines, i, &mut fence, !keep[i]) {
            keep[first..=i].fill(true);
            if let Some(other) = ctx.fenced_block_opened_on_line(info) {
                if other.closed {
                    // This delimiter also opens a complete block under
                    // CommonMark. A chain of delimiters can alternate
                    // between the two readings until the final fence.
                    if let Some(end) = lines.iter().rposition(|line| line.fence().is_some()) {
                        keep[i..=end].fill(true);
                    }
                    break;
                }
                after_close = true;
            }
        }
    }
}

pub(super) fn mkdocs_header(body: &str) -> bool {
    crate::utils::mkdocs_admonitions::is_admonition_start(body) || crate::utils::mkdocs_tabs::is_tab_marker(body)
}

fn mark_nested_blocks(
    ctx: &LintContext,
    start: usize,
    lines: &[Container],
    tables: &[bool],
    items: &[Range<usize>],
    keep: &mut [bool],
) {
    let pandoc = ctx.flavor.is_pandoc_compatible();
    let mut nested: Option<(usize, bool)> = None;
    // List ownership is independent of the fence grammar. Retain the
    // extra indentation of a following list paragraph and all its lazy
    // lines, even when a table or fence precedes the paragraph.
    let mut continuation = false;
    for (i, line) in lines.iter().enumerate() {
        let info = &ctx.lines[start + i];
        if line.blank {
            continuation = false;
            continue;
        }
        if ctx.flavor == MarkdownFlavor::MkDocs && mkdocs_header(line.body) {
            keep[i] = true;
        }
        let block_start = i == 0 || lines[i - 1].blank;
        if let Some(col) = line.outer_list_column {
            // An item can also start on the note's marker line or right below
            // text. Python-Markdown needs four columns to continue an item,
            // which is code here, so a smaller indentation is only padding.
            let (col, offset) = if i == 0 {
                let text = info.content(ctx.content);
                let label = text.find("]:").map_or(0, |end| end + 2);
                let marker = text.len() - text[label..].trim_start_matches([' ', '\t']).len();
                // The text after the label counts from the note's content.
                (col + 4, info.byte_offset + marker)
            } else {
                (col, info.byte_offset + info.indent)
            };
            let parsed = ctx.flavor != MarkdownFlavor::MkDocs && super::in_parsed_item(items, offset);
            if block_start {
                let item = parsed
                    || super::in_parsed_item(items, info.byte_offset + info.indent)
                    || ctx.is_in_list_block(start + i + 1);
                let fence_opener = pandoc && line.fence().is_some() && (item || !info.in_code_block || keep[i]);
                if item || fence_opener {
                    // An item inside another one leaves the outer one open, so
                    // a later paragraph can still belong to that.
                    let outer = nested.filter(|(outer, _)| line.indent >= *outer);
                    nested = Some(outer.map_or((col, fence_opener), |(outer, fence)| (outer, fence || fence_opener)));
                }
            } else if parsed && (nested.is_some() || !pandoc) {
                // Pandoc starts no list right below text.
                nested = Some(nested.map_or((col, false), |(outer, fence)| (col.min(outer), fence)));
            }
        }
        if i > 0 && lines[i - 1].blank && line.list_column.is_none() {
            continuation = nested.is_some_and(|(col, fence_opener)| {
                line.indent >= col
                    && (fence_opener
                        || super::in_parsed_item(items, info.byte_offset + info.indent)
                        || ctx.is_in_list_block(start + i + 1))
            });
            if !continuation {
                nested = None;
            }
        }
        if continuation && i > 0 && tables[i - 1] && !tables[i] && nested.is_some_and(|(col, _)| line.indent < col) {
            continuation = false;
            nested = None;
        }
        if continuation {
            keep[i] = true;
        }
    }
}

enum TableScope<'a> {
    Document,
    Footnote {
        start: usize,
        dividers: &'a mut std::collections::HashSet<usize>,
    },
}

/// Simple tables span one block. Multiline tables can have blank
/// lines between rows and end at a dashed rule. That rule may have
/// spaces between columns, regardless of how the table started.
fn mark_tables(
    lines: &[&str],
    containers: &[Container],
    flags: &mut [bool],
    opaque: impl Fn(usize) -> bool,
    tex_line: impl Fn(usize) -> Option<TexLine>,
    mut scope: TableScope<'_>,
    mut record_table: impl FnMut(usize, Range<usize>),
) {
    // A quoted header can have a partially or fully lazy divider.
    // A deeper quote starts a different block. Strip only quote
    // prefixes here, since dashes can also look like list markers.
    let divider = |i: usize| lines[i].trim().trim_start_matches(['>', ' ', '\t']);
    let mut rules = Vec::new();
    for (i, container) in containers.iter().enumerate() {
        let text = divider(i);
        if container.quotes > 0 && !text.contains([' ', '\t']) {
            continue;
        }
        if text.contains('-') && text.bytes().all(|b| matches!(b, b'-' | b' ' | b'\t')) && !opaque(i) {
            rules.push(i);
        }
    }
    let has_body = |i: usize| lines.get(i + 1).is_some_and(|next| !next.trim().is_empty());
    let mut block_start = 0;
    let mut cursor = 0;
    for (idx, &i) in rules.iter().enumerate() {
        if i < cursor {
            continue;
        }
        let text = divider(i);
        let spaced = text.contains([' ', '\t']);
        let deeper_quote = containers[i].quotes > 0 && (i == 0 || containers[i].quotes > containers[i - 1].quotes);
        if spaced
            && !deeper_quote
            && has_body(i)
            && let TableScope::Footnote { start, dividers } = &mut scope
        {
            dividers.insert(*start + i);
        }
        let mut raw_header = false;
        while cursor < i {
            // A multiline table may immediately follow a block,
            // without a blank line. Resolve Setext first: a solid
            // underline belongs to its heading, even after an ATX marker.
            let line = lines[cursor].trim();
            // A single right-aligned header may start in the code column.
            // A complete TeX environment can itself occupy the header line.
            if cursor == block_start
                && cursor + 1 == i
                && !line.is_empty()
                && ((tex_line(cursor) == Some(TexLine::Environment)
                    && line.starts_with("\\begin")
                    && (spaced || !math_environment(line)))
                    || (spaced
                        && single_indented_header(lines, cursor, &scope)
                        && (cursor == 0 || !opaque(cursor - 1) || lines[cursor - 1].trim().is_empty())))
            {
                raw_header = true;
            } else if cursor == block_start
                && (!opaque(cursor) || tex_line(cursor) == Some(TexLine::ContinuedCommand))
                && is_tex_block_command(line)
                && (cursor + 1 < i || (cursor > 0 && is_tex_block_command(lines[cursor - 1].trim())))
            {
                // Raw commands retain their line boundaries even if
                // the following text is not a table. A final option or
                // star prevents an immediate header from starting.
                flags[cursor] = true;
                if !line.ends_with(['*', ']']) {
                    block_start = cursor + 1;
                    if spaced && cursor + 2 == i {
                        let header = lines[cursor + 1].trim();
                        let argument = !line.ends_with('}')
                            && crate::utils::text_reflow::bracketed_text(header, 0)
                                .is_some_and(|arg| arg.len() + 2 == header.len());
                        if argument {
                            flags[cursor + 1] = true;
                            block_start = i;
                            cursor = i;
                            continue;
                        }
                        if tex_line(cursor) == Some(TexLine::ContinuedCommand) {
                            raw_header = true;
                            cursor = i;
                            continue;
                        }
                    }
                }
            } else if line.is_empty() || opaque(cursor) || line.starts_with(":::") {
                block_start = cursor + 1;
            } else if cursor == block_start
                && spaced
                && cursor + 2 == i
                && has_body(i)
                && !lines[cursor + 1].trim().is_empty()
                && containers[cursor].empty()
            {
                flags[cursor] = true;
                block_start = cursor + 1;
            } else if cursor == block_start
                && let Some(next) = table_prefix_end(lines, cursor, &containers[cursor], &scope)
            {
                flags[cursor..next].fill(true);
                block_start = next;
                cursor = next;
                continue;
            } else if cursor == block_start + 1 && super::is_setext_underline_content(line) {
                flags[block_start..=cursor].fill(true);
                block_start = cursor + 1;
            }
            cursor += 1;
        }
        if i < cursor || !has_body(i) {
            continue;
        }
        // A new quote cannot supply a divider for preceding prose.
        // At a block boundary it can open a headerless table. A lazy
        // row or closer can omit some or all of the quote markers.
        let depth = containers[i].quotes;
        let mut compatible = rules[idx + 1..]
            .iter()
            .copied()
            .filter(|&j| containers[j].quotes <= depth);
        let next_rule = compatible.next();
        let ends_quote = |j: usize| containers[j].quotes < depth && divider(j).is_empty();
        if deeper_quote {
            let Some(next) = next_rule else { continue };
            if (i != block_start && !containers[i - 1].empty())
                || next == i + 1
                || (i + 1..next).any(|j| ends_quote(j) || opaque(j))
            {
                continue;
            }
            block_start = i;
        }
        // A bare bullet can also look like a dashed rule. Require
        // a distinct header, spaced divider and body before consuming it.
        if i == block_start
            && containers[i].empty()
            && let Some(&next) = rules.get(idx + 1)
            && next == i + 2
            && divider(next).contains([' ', '\t'])
            && has_body(next)
        {
            flags[i] = true;
            cursor = i + 1;
            block_start = cursor;
            continue;
        }
        let after_dash_rule = spaced
            && i == block_start + 2
            && crate::lint_context::is_horizontal_rule_content(lines[block_start].trim());
        let after_html = i > block_start && super::is_html_only_line(lines[i - 1].trim());
        let end = if (i == block_start || after_html)
            && text.len() >= 2
            && let Some(next) = next_rule
            && (depth == 0 || !(i + 1..next).any(ends_quote))
        {
            // The first row can itself consist of dashes. A spaced
            // divider immediately below it starts a simple table.
            if next == i + 1 && divider(next).contains([' ', '\t']) && has_body(next) {
                next + lines[next..].iter().take_while(|line| !line.trim().is_empty()).count()
            } else {
                // A second rule after the header can also close a one-row
                // table. It separates a header only if a third rule closes
                // the body. A multiline header can contain blank lines.
                let closer = if next > i + 1
                    && has_body(next)
                    && let Some(third) = compatible.next()
                    && (depth == 0 || !(next + 1..third).any(ends_quote))
                {
                    third
                } else {
                    next
                };
                closer + 1
            }
        } else if raw_header || (spaced && (i == block_start + 1 || after_dash_rule)) {
            // Without a closing rule, only a simple table is possible.
            // A solid Setext underline leaves the next paragraph alone.
            let limit = rules.get(idx + 1).map_or(lines.len(), |next| next + 1);
            i + lines[i..limit]
                .iter()
                .take_while(|line| !line.trim().is_empty())
                .count()
        } else {
            if !spaced && i == block_start + 1 {
                flags[block_start..=i].fill(true);
                block_start = i + 1;
                cursor = block_start;
            }
            continue;
        };
        record_table(i, block_start..end);
        for j in block_start..end {
            if !lines[j].trim().is_empty() && !opaque(j) {
                flags[j] = true;
            }
        }
        cursor = end;
        block_start = end;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reflow_scans_both_ordered_markers_and_quoted_blocks() {
        let context = |text| LintContext::new(text, MarkdownFlavor::Standard, None);
        assert!(!needs_container_scan(&context("Prose. (More prose.)\n")));
        for text in ["1. item\n", "42) item\n", "* item\n", "+ item\n", "- item\n"] {
            let ctx = context(text);
            assert_eq!(Regions::new(&ctx, None).parsed_items.len(), 1, "{text:?}");
        }
        let ctx = context("> # Heading\n");
        assert!(Regions::new(&ctx, None).literal[0]);
    }

    #[test]
    fn tex_group_index_matches_forward_scanning() {
        fn scan(text: &str, start: usize) -> Option<usize> {
            let bytes = text.as_bytes();
            let option = bytes[start] == b'[';
            let mut i = start + 1;
            while i < bytes.len() {
                match bytes[i] {
                    b'\\' => i += verb_length(&text[i..]).unwrap_or(2),
                    b'%' => i += text[i..].find('\n')?,
                    b'{' => match scan(text, i) {
                        Some(end) => i = end + 1,
                        None if option => i += 1,
                        None => return None,
                    },
                    b'}' if !option => return Some(i),
                    b']' if option => return Some(i),
                    _ => i += 1,
                }
            }
            None
        }

        let tokens = ["{", "}", "[", "]", "%", "\n", r"\]", r"\{", r"\%", r"\verb|%}]|"];
        for open in ["[", "{"] {
            for a in tokens {
                for b in tokens {
                    for c in tokens {
                        let text = format!("{open}{a}{b}{c}\n]}}");
                        let mut base = 0;
                        let lines: Vec<_> = text
                            .split('\n')
                            .map(|line| {
                                let offset = base;
                                base += line.len() + 1;
                                (offset, line)
                            })
                            .collect();
                        assert_eq!(
                            tex_groups(lines.into_iter()).get(&0).copied(),
                            scan(&text, 0),
                            "{text:?}"
                        );
                    }
                }
            }
        }
    }
}
