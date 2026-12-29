//! Keep list fixes from changing what a document renders.
//!
//! The list indentation and spacing rules (MD005, MD007, MD029, MD030) move
//! markers and the lines they own, and MD032 inserts blank lines around lists.
//! Whether a moved line still belongs to the same item, list or paragraph
//! depends on every container around it, and no per-rule model of those
//! containers covers every shape a document can take.
//! The parser is the authority, so this guard asks it: the fixes are applied,
//! both texts are parsed, and each outermost list whose fixes change the
//! parsed structure keeps its warnings but loses their fixes. The list is the
//! unit because its fixes come from one reading of it: when that reading is
//! wrong for one line, the rest of its fixes are not to be trusted either.

use crate::lint_context::LintContext;
use crate::rule::LintWarning;
use crate::utils::fix_utils::apply_warning_fixes;
use crate::utils::parser_options::{MarkdownBody, rumdl_parser_options_for};
use pulldown_cmark::{Event, Tag, TagEnd};
use std::collections::HashSet;
use std::ops::Range;

/// What a rule's fixes are allowed to change in the parsed document.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Allowed {
    /// Nothing: the fixes only move whitespace the parser discards.
    Nothing,
    /// The number an ordered list starts at, which renumbering sets.
    ListStart,
}

/// Whether a marker or diagnostic position belongs to literal or hidden text.
pub(crate) fn is_inside_literal_code(ctx: &LintContext, position: usize) -> bool {
    ctx.is_inside_template_code(position) || ctx.is_inside_mdx_code(position) || ctx.is_in_obsidian_comment(position)
}

/// Ignore hidden markers and protect literal values from overlapping edits.
/// Template-owned continuation edits invalidate the whole atomic fix. Native
/// MDX deindents list-owned prefixes while reading expressions, so those safe
/// container moves remain eligible; its primary marker edits are protected.
pub(crate) fn protect_literal_code(ctx: &LintContext, warnings: &mut Vec<LintWarning>) {
    warnings.retain_mut(|warning| {
        let position = ctx.line_column_byte_range(warning.line, warning.column).start;
        if is_inside_literal_code(ctx, position) {
            return false;
        }
        if warning.fix.as_ref().is_some_and(|fix| {
            std::iter::once(fix).chain(&fix.additional_edits).any(|edit| {
                ctx.overlaps_template_code(edit.range.start, edit.range.end)
                    || ctx.overlaps_obsidian_comment(edit.range.start, edit.range.end)
                    || (edit.range.is_empty() && ctx.is_inside_template_code(edit.range.start))
            }) || ctx.overlaps_mdx_code(fix.range.start, fix.range.end)
                || (fix.range.is_empty() && ctx.is_inside_mdx_code(fix.range.start))
        }) {
            warning.fix = None;
        }
        true
    });
}

/// Remove the fixes whose outermost list would parse differently once fixed.
///
/// When every fix together preserves the structure, which is the case for
/// ordinary documents, this costs two parses. Otherwise each line whose parse
/// changed points at the list responsible, those lists lose their fixes, and
/// the rest are applied and compared again, so a document with many broken
/// lists costs a parse per round rather than per list.
pub(crate) fn drop_structure_changing_fixes(ctx: &LintContext, warnings: &mut [LintWarning], allowed: Allowed) {
    if ctx.flavor == crate::config::MarkdownFlavor::MDX {
        drop_mdx_structure_changing_fixes(ctx, warnings, allowed);
    } else {
        drop_commonmark_structure_changing_fixes(ctx, warnings, allowed);
    }
}

fn drop_commonmark_structure_changing_fixes(ctx: &LintContext, warnings: &mut [LintWarning], allowed: Allowed) {
    let content = ctx.content;
    if warnings.iter().all(|w| w.fix.is_none()) {
        return;
    }

    let before = ctx.list_guard_parse();

    // The original events and outermost lists come from the same parse.
    let lists = &before.lists;
    let list_at = |offset: usize| {
        lists
            .partition_point(|l| l.start <= offset)
            .checked_sub(1)
            .filter(|&i| offset < lists[i].end)
    };
    let group_of = |w: &LintWarning| -> Option<usize> {
        let start = w.fix.as_ref()?.range.start;
        // A fix outside every list forms a group of its own.
        Some(list_at(start).unwrap_or(lists.len() + start))
    };

    // CommonMark does not see the hard break a trailing tab can create
    // in other flavors. Check each edit independently, including shifts
    // of continuation lines, since an editor may apply just one fix.
    if content.contains('\t') {
        for warning in warnings.iter_mut() {
            let Some(fix) = &warning.fix else {
                continue;
            };
            let mut shifts_tab = false;
            for edit in std::iter::once(fix).chain(&fix.additional_edits) {
                let idx = before.line_of(edit.range.start);
                let Some(info) = ctx.lines.get(idx) else { continue };
                let line = ctx.raw_lines()[idx];
                let body = info.blockquote.as_ref().map_or(line, |quote| quote.content.as_str());
                let body = info
                    .list_item
                    .as_ref()
                    .and_then(|item| body.trim_start().strip_prefix(&item.marker))
                    .unwrap_or(body);
                // A plain-looking continuation can be the middle of a code
                // span. Its opening and closing delimiters are on other lines.
                let continuation_tab = info.list_item.is_none()
                    && (ctx.flavor.is_pandoc_compatible() || ctx.flavor == crate::config::MarkdownFlavor::MkDocs)
                    && body.trim_matches([' ', '\t', '\r']).contains('\t');
                if info.in_code_block
                    || !(crate::utils::text_reflow::tab_sensitive_break(ctx, idx)
                        || continuation_tab
                        || crate::utils::text_reflow::has_literal_tab(ctx, std::iter::once(body)))
                {
                    continue;
                }
                // Pandoc and Python-Markdown default to four-column tab stops.
                let start = crate::lint_context::column_at(line, edit.range.start - info.byte_offset);
                // Inserting a blank line leaves the following marker at column zero.
                let end = |text: &str| {
                    text.chars().fold(start, |column, ch| {
                        if ch == '\n' {
                            0
                        } else {
                            crate::lint_context::column_after(column, ch)
                        }
                    })
                };
                if end(&content[edit.range.clone()]) % 4 != end(&edit.replacement) % 4 {
                    shifts_tab = true;
                    break;
                }
            }
            // Keep dependent edits atomic. The structure check below
            // sees the exact set of remaining fixes, including siblings.
            if shifts_tab {
                warning.fix = None;
            }
        }
    }

    let mut groups: Vec<usize> = warnings.iter().filter_map(group_of).collect();
    groups.sort_unstable();
    groups.dedup();

    let fixed_with = |kept: &[usize]| -> Option<String> {
        let subset: Vec<LintWarning> = warnings
            .iter()
            .filter(|w| group_of(w).is_some_and(|g| kept.binary_search(&g).is_ok()))
            .cloned()
            .collect();
        apply_warning_fixes(content, &subset).ok()
    };
    // The line of every edit a fix makes, with the fix's group, by line. A
    // fix's additional edits count too: one can reach past its list.
    let before_ref = &before;
    let mut fix_lines: Vec<(usize, usize)> = warnings
        .iter()
        .filter_map(|w| Some((w.fix.as_ref()?, group_of(w)?)))
        .flat_map(|(fix, group)| {
            std::iter::once(fix)
                .chain(&fix.additional_edits)
                .map(move |edit| (before_ref.line_of(edit.range.start), group))
        })
        .collect();
    fix_lines.sort_unstable();
    // The group to blame for a line whose parse changed: the list around it,
    // else the one whose fix is nearest, since a moved line can change the
    // blocks on either side of it.
    let culprit = |line: usize, kept: &[usize]| -> Option<usize> {
        let is_kept = |g: &usize| kept.binary_search(g).is_ok();
        list_at(before.line_starts[line]).filter(is_kept).or_else(|| {
            let split = fix_lines.partition_point(|&(l, _)| l < line);
            let above = fix_lines[..split].iter().rev().find(|(_, g)| is_kept(g));
            let below = fix_lines[split..].iter().find(|(_, g)| is_kept(g));
            match (above, below) {
                (Some(a), Some(b)) => Some(if line - a.0 <= b.0 - line { a.1 } else { b.1 }),
                (a, b) => a.or(b).map(|&(_, g)| g),
            }
        })
    };

    let mut kept = groups;
    while let Some(fixed) = fixed_with(&kept) {
        let (document, after, proof_events) =
            crate::lint_context::document_parser::ParsedDocument::parse_for_proof_guard(&fixed, ctx.flavor);

        if before.equivalent(&after, allowed) {
            // This verdict belongs to this immutable context and these
            // exact output bytes. Cleanup may reuse it with the same
            // policy; other candidates still need their native comparison.
            let handoff = document
                .into_handoff()
                .with_list_guard_policy(allowed)
                .with_format_proof_events(proof_events);
            ctx.store_parse_handoff(handoff);
            break;
        }
        let mut blamed: Vec<usize> = match before.changed_lines(&after, allowed) {
            Some(lines) => lines.into_iter().filter_map(|line| culprit(line, &kept)).collect(),
            None => Vec::new(),
        };
        if blamed.is_empty() {
            // The change could not be traced to a list: search for it.
            let preserves =
                |kept: &[usize]| fixed_with(kept).is_some_and(|fixed| before.equivalent(&Parsed::new(&fixed), allowed));
            kept = select_groups(&kept, &preserves);
            break;
        }
        blamed.sort_unstable();
        kept.retain(|g| blamed.binary_search(g).is_err());
    }

    for warning in warnings.iter_mut() {
        if group_of(warning).is_some_and(|g| kept.binary_search(&g).is_err()) {
            warning.fix = None;
        }
    }
}

/// The most fixes in one MDX block that are told apart individually.
const MAX_FIXES_TO_SEPARATE: usize = 16;

/// Remove the fixes that would change what the document parses to as MDX.
///
/// Compare the complete edit using MDX syntax and the rule's allowed changes.
/// When it changes the tree, test fixes within their source blocks and verify the
/// survivors together. Unparseable MDX uses the CommonMark recovery comparison.
fn drop_mdx_structure_changing_fixes(ctx: &LintContext, warnings: &mut [LintWarning], allowed: Allowed) {
    let content = ctx.content;
    if warnings.iter().all(|w| w.fix.is_none()) {
        return;
    }
    let signature = |source: &str| crate::lint_context::mdx_structure_signature(source, allowed == Allowed::ListStart);
    let Some(source) = ctx.mdx_guard_source(allowed == Allowed::ListStart) else {
        drop_commonmark_structure_changing_fixes(ctx, warnings, allowed);
        return;
    };
    let metadata = &content[..source.body_start];
    let whole_signature = |source: &str| source.strip_prefix(metadata).and_then(signature);
    // A list's marker and the lines it owns can span multiple leaf blocks.
    // Compare the complete edit first, in its actual container.
    if apply_warning_fixes(content, warnings)
        .ok()
        .and_then(|fixed| whole_signature(&fixed))
        .as_ref()
        == Some(&source.signature)
    {
        return;
    }
    let blocks = &source.blocks;
    let block_of = |offset: usize| {
        blocks
            .partition_point(|block| block.start <= offset)
            .checked_sub(1)
            .filter(|&i| offset < blocks[i].end || (offset == blocks[i].end && offset == content.len()))
    };
    // The block holding every edit of a fix, if one block does.
    let home = |warning: &LintWarning| {
        let fix = warning.fix.as_ref()?;
        let block = block_of(fix.range.start)?;
        std::iter::once(fix)
            .chain(&fix.additional_edits)
            .all(|edit| edit.range.start >= blocks[block].start && edit.range.end <= blocks[block].end)
            .then_some(block)
    };
    let mut by_block: std::collections::BTreeMap<usize, Vec<usize>> = std::collections::BTreeMap::new();
    // The fixes each block keeps, without and with those a retry adds.
    let mut selected: Vec<usize> = Vec::new();
    let mut retried: Vec<usize> = Vec::new();
    // Fixes whose edits do not sit in one block are judged only by the final
    // whole-document comparison.
    let mut unplaced: Vec<usize> = Vec::new();
    for (i, warning) in warnings.iter().enumerate().filter(|(_, w)| w.fix.is_some()) {
        match home(warning) {
            Some(block) => by_block.entry(block).or_default().push(i),
            None => unplaced.push(i),
        }
    }
    for (block, members) in &by_block {
        let range = &blocks[*block];
        let slice = &content[range.clone()];
        let start = range.start;
        let slice_before = signature(slice);
        let shifted = |i: usize| {
            let mut warning = warnings[i].clone();
            if let Some(fix) = warning.fix.as_mut() {
                let shift = |range: &mut std::ops::Range<usize>| *range = range.start - start..range.end - start;
                shift(&mut fix.range);
                fix.additional_edits.iter_mut().for_each(|edit| shift(&mut edit.range));
            }
            warning
        };
        let preserves = |chosen: &[usize]| {
            let subset: Vec<LintWarning> = chosen.iter().map(|&position| shifted(members[position])).collect();
            slice_before.is_some()
                && apply_warning_fixes(slice, &subset)
                    .ok()
                    .and_then(|fixed| signature(&fixed))
                    == slice_before
        };
        let positions: Vec<usize> = (0..members.len()).collect();
        if members.len() > MAX_FIXES_TO_SEPARATE {
            // Telling the fixes of one block apart costs a parse of the block
            // per attempt; past this many, the block is kept or dropped whole.
            if preserves(&positions) {
                selected.extend(members);
                retried.extend(members);
            }
        } else {
            let chosen = select_groups(&positions, &preserves);
            selected.extend(chosen.iter().map(|&p| members[p]));
            retried.extend(
                retry_dropped(&positions, chosen, &preserves)
                    .into_iter()
                    .map(|p| members[p]),
            );
        }
    }
    // The blocks were judged apart; the whole document has the last word.
    let preserves_whole = |chosen: &[usize]| {
        let subset: Vec<LintWarning> = chosen.iter().map(|&i| warnings[i].clone()).collect();
        apply_warning_fixes(content, &subset)
            .ok()
            .and_then(|fixed| whole_signature(&fixed))
            .is_some_and(|after| after == source.signature)
    };
    // A retried fix that is sound in its block can still fail in the document,
    // which must not cost the fixes that were sound without it.
    let mut candidates = vec![retried];
    if candidates[0] != selected {
        candidates.push(selected);
    }
    let mut kept = candidates
        .into_iter()
        .find_map(|chosen| {
            let with_unplaced: Vec<usize> = chosen.iter().chain(&unplaced).copied().collect();
            [with_unplaced, chosen].into_iter().find(|c| preserves_whole(c))
        })
        .unwrap_or_default();
    kept.sort_unstable();
    for (i, warning) in warnings.iter_mut().enumerate() {
        if kept.binary_search(&i).is_err() {
            warning.fix = None;
        }
    }
}

/// The part of `groups` (sorted) found to preserve the structure, still
/// sorted: bisection finds the members that fail, and if the rest still fail
/// together, they are re-added one at a time.
fn select_groups(groups: &[usize], preserves: &impl Fn(&[usize]) -> bool) -> Vec<usize> {
    let mut kept = bisect(groups, preserves);
    // Lists that are sound one at a time can still interact once all are
    // fixed, so the survivors must also pass together.
    if kept.len() > 1 && !preserves(&kept) {
        let candidates = std::mem::take(&mut kept);
        for group in candidates {
            kept.push(group);
            if !preserves(&kept) {
                kept.pop();
            }
        }
    }
    kept
}

/// `kept` (sorted) with every member of `groups` that preserves the structure
/// beside it: moving one item can be sound only once its siblings move as well,
/// so a member that fails alone gets another try after each one that is added.
fn retry_dropped(groups: &[usize], mut kept: Vec<usize>, preserves: &impl Fn(&[usize]) -> bool) -> Vec<usize> {
    if kept.is_empty() {
        return kept;
    }
    loop {
        let count = kept.len();
        for group in groups {
            if let Err(at) = kept.binary_search(group) {
                kept.insert(at, *group);
                if !preserves(&kept) {
                    kept.remove(at);
                }
            }
        }
        if kept.len() == count {
            return kept;
        }
    }
}

/// The groups of `groups` (sorted) that do not change the structure, found by
/// splitting any set that does.
fn bisect(groups: &[usize], preserves: &impl Fn(&[usize]) -> bool) -> Vec<usize> {
    if groups.is_empty() || preserves(groups) {
        return groups.to_vec();
    }
    if groups.len() == 1 {
        return Vec::new();
    }
    let (left, right) = groups.split_at(groups.len() / 2);
    let mut kept = bisect(left, preserves);
    kept.extend(bisect(right, preserves));
    kept
}

/// A parse of a document, with enough position to say which lines changed.
pub(crate) struct Parsed<'a> {
    /// The original events; allowed list-number changes are ignored when
    /// comparing them, so one parse serves both guard modes. Source positions are
    /// not kept: moving them is the point. Text is compared exactly: where a
    /// line's indentation lands inside a code span, renderers disagree on
    /// whether it counts, and a fix that moves it is declined rather than
    /// guessed at.
    events: Vec<Event<'a>>,
    /// For each event, the line it belongs to (an end tag belongs to the line
    /// its element ends on) and how many elements enclose it.
    places: Vec<(usize, usize)>,
    /// For each event, the line its source ends on.
    ends: Vec<usize>,
    line_starts: Vec<usize>,
    lists: Vec<Range<usize>>,
    depth: usize,
    list_depth: usize,
}

/// A document's blocks in order, each with what it holds, leaving out which
/// list or item holds it.
///
/// A fix that moves a paragraph into the list item above it changes what
/// holds the paragraph and nothing else, and two documents that differ only
/// so have the same blocks. The parser writes the text of an item in a tight
/// list without a paragraph around it and the same text in a loose list with
/// one, and a paragraph joining an item makes its list loose, so text written
/// straight into an item counts as a paragraph here. Where a list begins and
/// ends is left out with it: two lists a paragraph stood between become one
/// when it joins the first. Each item is still marked where it begins, so
/// text that becomes an item, or an item that becomes text, is a difference.
pub(crate) struct Blocks<'p, 'a> {
    /// Each event with the line it belongs to and, for the start of a task
    /// item, whether the task is checked.
    events: Vec<(usize, &'p Event<'a>, Option<bool>)>,
    lines: usize,
}

/// Whether the element is part of a block's text rather than a block.
fn is_inline(tag: &Tag<'_>) -> bool {
    matches!(
        tag,
        Tag::Emphasis
            | Tag::Strong
            | Tag::Strikethrough
            | Tag::Superscript
            | Tag::Subscript
            | Tag::Link { .. }
            | Tag::Image { .. }
    )
}

impl Blocks<'_, '_> {
    /// The first and last line of every paragraph, in order.
    pub(crate) fn paragraphs(&self) -> Vec<(usize, usize)> {
        let mut paragraphs = Vec::new();
        let mut opened = None;
        for &(line, event, _) in &self.events {
            match event {
                Event::Start(Tag::Paragraph) => opened = Some(line),
                Event::End(TagEnd::Paragraph) => paragraphs.extend(opened.take().map(|first| (first, line))),
                _ => {}
            }
        }
        paragraphs
    }

    /// The first and last line of every block that is neither a paragraph nor
    /// a list or an item, ordered by first line, without the blocks another
    /// of them holds.
    pub(crate) fn others(&self) -> Vec<(usize, usize)> {
        let mut spans: Vec<(usize, usize)> = Vec::new();
        let mut open: Vec<Option<usize>> = Vec::new();
        for &(line, event, _) in &self.events {
            match event {
                // An item is written here without its end.
                Event::Start(Tag::Item) => {}
                Event::Start(tag) => open.push((!is_inline(tag) && !matches!(tag, Tag::Paragraph)).then_some(line)),
                Event::End(_) => {
                    if let Some(Some(first)) = open.pop() {
                        spans.push((first, line));
                    }
                }
                _ => {}
            }
        }
        spans.sort_unstable_by_key(|&(first, last)| (first, std::cmp::Reverse(last)));
        let mut outer: Vec<(usize, usize)> = Vec::new();
        for span in spans {
            if outer.last().is_none_or(|&(_, last)| span.0 > last) {
                outer.push(span);
            }
        }
        outer
    }

    /// The lines whose blocks differ in `other`, which must have as many
    /// lines; `None` when it does not, since lines then do not correspond.
    pub(crate) fn changed_lines(&self, other: &Blocks<'_, '_>) -> Option<Vec<usize>> {
        if self.lines != other.lines {
            return None;
        }
        // The parser does not write its events in line order: the cell a
        // short table row lacks is placed on the line below the row's end.
        // The text of a code block is kept whole with the line the block
        // opens on: the parser writes it in pieces that follow the
        // indentation of its lines and their endings, not what it holds.
        #[derive(Clone, Default, PartialEq)]
        struct Line<'e> {
            events: Vec<(&'e Event<'e>, Option<bool>)>,
            code: String,
        }
        fn by_line<'e>(blocks: &'e Blocks<'_, '_>) -> Vec<Line<'e>> {
            let mut lines = vec![Line::default(); blocks.lines];
            let mut code_opened: Option<usize> = None;
            for &(line, event, task) in &blocks.events {
                match (event, code_opened) {
                    (Event::Text(text), Some(opened)) => {
                        lines[opened].code.push_str(text);
                        continue;
                    }
                    (Event::Start(Tag::CodeBlock(_)), _) => code_opened = Some(line),
                    (Event::End(TagEnd::CodeBlock), _) => code_opened = None,
                    _ => {}
                }
                lines[line].events.push((event, task));
            }
            lines
        }
        let (mine, theirs) = (by_line(self), by_line(other));
        Some((0..self.lines).filter(|&line| mine[line] != theirs[line]).collect())
    }
}

/// The line holding `offset`, given where each line starts.
fn line_at(line_starts: &[usize], offset: usize) -> usize {
    line_starts.partition_point(|&start| start <= offset) - 1
}

#[cfg(test)]
thread_local! {
    static PARSES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl<'a> Parsed<'a> {
    #[cfg(test)]
    pub(crate) fn record_parse() {
        PARSES.with(|parses| parses.set(parses.get() + 1));
    }

    pub(crate) fn empty(text: &str) -> Self {
        Self::from_line_starts(
            std::iter::once(0)
                .chain(text.match_indices('\n').map(|(i, _)| i + 1))
                .collect(),
        )
    }

    pub(crate) fn from_line_starts(line_starts: Vec<usize>) -> Self {
        Self {
            events: Vec::new(),
            places: Vec::new(),
            ends: Vec::new(),
            line_starts,
            lists: Vec::new(),
            depth: 0,
            list_depth: 0,
        }
    }

    pub(crate) fn line_starts(&self) -> &[usize] {
        &self.line_starts
    }

    pub(crate) fn push(&mut self, event: Event<'a>, range: &Range<usize>) {
        let end_line = line_at(&self.line_starts, range.end.saturating_sub(1).max(range.start));
        let line = match event {
            Event::End(_) => {
                self.depth -= 1;
                end_line
            }
            // The start can only be on the last line or an earlier one.
            _ if range.start >= self.line_starts[end_line] => end_line,
            _ => line_at(&self.line_starts, range.start),
        };
        self.places.push((line, self.depth));
        self.ends.push(end_line);
        if matches!(event, Event::Start(_)) {
            self.depth += 1;
        }
        match &event {
            Event::Start(Tag::List(_)) => {
                if self.list_depth == 0 {
                    self.lists.push(range.clone());
                }
                self.list_depth += 1;
            }
            Event::End(pulldown_cmark::TagEnd::List(_)) => self.list_depth -= 1,
            _ => {}
        }
        self.events.push(event);
    }

    /// Find affected list runs and any enclosing items whose fixes must move
    /// with them. Use item ranges so unrelated siblings retain their own fixes.
    pub(crate) fn affected_list_runs(
        &self,
        ctx: &LintContext,
        mut markers: HashSet<usize>,
        moving_lines: &HashSet<usize>,
    ) -> Vec<Range<usize>> {
        let mut runs: Vec<Range<usize>> = Vec::new();
        let mut open_lists = Vec::new();
        let mut moving_ancestors: Vec<Option<Range<usize>>> = Vec::new();
        let mut preceding: Option<usize> = None;
        let mut affected = Vec::new();
        let mut scopes = Vec::new();
        for (index, event) in self.events.iter().enumerate() {
            let (line, _) = self.places[index];
            let end = self.ends[index] + 1;
            match event {
                Event::Start(Tag::List(start)) => {
                    // An ordered marker at the container margin stays there.
                    // Its list cannot become a child of the preceding list.
                    let at_ordered_margin = start.is_some()
                        && ctx.list_item_on_line(line + 1).is_some_and(|item| {
                            item.is_ordered() && item.marker_column() == item.blockquote_prefix_len()
                        });
                    let run = match preceding.take() {
                        Some(run) if !at_ordered_margin => {
                            runs[run].end = end;
                            run
                        }
                        _ => {
                            runs.push(line..end);
                            runs.len() - 1
                        }
                    };
                    open_lists.push(run);
                }
                Event::End(TagEnd::List(_)) => preceding = open_lists.pop(),
                Event::Start(Tag::Item) => {
                    preceding = None;
                    let ancestor = moving_ancestors.last().cloned().flatten();
                    if let Some(&run) = open_lists.last()
                        && markers.remove(&line)
                    {
                        affected.push(run);
                        scopes.extend(ancestor.clone());
                    }
                    moving_ancestors.push(ancestor.or_else(|| moving_lines.contains(&line).then_some(line..end)));
                }
                Event::End(TagEnd::Item) => {
                    preceding = None;
                    moving_ancestors.pop();
                }
                _ => preceding = None,
            }
        }

        scopes.extend(affected.into_iter().map(|index| runs[index].clone()));
        scopes.sort_unstable_by_key(|scope| scope.start);
        let mut merged: Vec<Range<usize>> = Vec::new();
        for scope in scopes {
            if let Some(last) = merged.last_mut()
                && scope.start < last.end
            {
                last.end = last.end.max(scope.end);
            } else {
                merged.push(scope);
            }
        }
        merged
    }

    pub(crate) fn new(text: &'a str) -> Self {
        #[cfg(test)]
        Self::record_parse();
        let mut parsed = Self::empty(text);
        let body = MarkdownBody::detect(text, parsed.line_starts());
        for (event, range) in body.events(rumdl_parser_options_for(body.text())) {
            parsed.push(event, &range);
        }
        parsed
    }

    pub(crate) fn into_owned(self) -> Parsed<'static> {
        Parsed {
            events: self.events.into_iter().map(Event::into_static).collect(),
            places: self.places,
            ends: self.ends,
            line_starts: self.line_starts,
            lists: self.lists,
            depth: self.depth,
            list_depth: self.list_depth,
        }
    }

    fn event_eq(a: &Event<'_>, b: &Event<'_>, allowed: Allowed) -> bool {
        if allowed == Allowed::ListStart
            && matches!(a, Event::Start(Tag::List(Some(_))))
            && matches!(b, Event::Start(Tag::List(Some(_))))
        {
            true
        } else {
            a == b
        }
    }

    pub(crate) fn equivalent(&self, other: &Parsed<'_>, allowed: Allowed) -> bool {
        self.events.len() == other.events.len()
            && self
                .events
                .iter()
                .zip(&other.events)
                .all(|(a, b)| Self::event_eq(a, b, allowed))
    }

    pub(crate) fn inside_list(&self, offset: usize) -> bool {
        self.lists
            .iter()
            .any(|range| range.start < offset && offset < range.end)
    }

    /// Word-internal ASCII-space contractions may change ordinary prose, but
    /// preserve every tag, destination, attribute, break and literal payload.
    /// The caller separately checks the exact source edits and their owners.
    pub(crate) fn equivalent_word_spacing(&self, other: &Parsed<'_>) -> bool {
        fn collapsed(text: &str) -> impl Iterator<Item = u8> + '_ {
            let mut previous = None;
            text.bytes().filter(move |&byte| {
                let keep = byte != b' ' || previous != Some(b' ');
                previous = Some(byte);
                keep
            })
        }
        if self.events.len() != other.events.len() {
            return false;
        }
        let mut in_code = false;
        self.events.iter().zip(&other.events).all(|(before, after)| {
            let same = before == after
                || (!in_code
                    && matches!((before, after), (Event::Text(a), Event::Text(b)) if collapsed(a).eq(collapsed(b))));
            match before {
                Event::Start(Tag::CodeBlock(_)) => in_code = true,
                Event::End(pulldown_cmark::TagEnd::CodeBlock) => in_code = false,
                _ => {}
            }
            same
        })
    }

    fn line_of(&self, offset: usize) -> usize {
        line_at(&self.line_starts, offset)
    }

    /// The document's blocks without the lists that hold them.
    pub(crate) fn blocks(&self) -> Blocks<'_, 'a> {
        static PARAGRAPH: Event<'static> = Event::Start(Tag::Paragraph);
        static PARAGRAPH_END: Event<'static> = Event::End(TagEnd::Paragraph);

        let mut events: Vec<(usize, &Event<'a>, Option<bool>)> = Vec::with_capacity(self.events.len());
        // Where each open item starts in `events`.
        let mut items: Vec<usize> = Vec::new();
        // The last line of the text written straight into an item so far.
        let mut bare_end = 0;
        // For each open block, whether it is a list item.
        let mut open: Vec<bool> = Vec::new();
        let mut inline_depth = 0usize;
        // Whether text written straight into an item has opened a paragraph.
        let mut bare = false;
        // The line the event before ends on, unless that event opens a block.
        let mut content_end: Option<usize> = None;
        for ((event, &(line, _)), &end) in self.events.iter().zip(&self.places).zip(&self.ends) {
            // A definition list ends where what it holds does. The parser's
            // range for it can reach further, over the blank lines below it
            // and up to the block after them, which says nothing of the list
            // itself.
            let line = match event {
                Event::End(TagEnd::DefinitionList | TagEnd::DefinitionListDefinition) => {
                    content_end.map_or(line, |held| line.min(held))
                }
                _ => line,
            };
            content_end = match event {
                Event::Start(_) => None,
                Event::End(_) => Some(line),
                _ => Some(end),
            };
            // The parser writes a task marker inside the item's paragraph or
            // ahead of it, depending on the list and on where the text
            // starts, so the marker is kept with its item.
            if let Event::TaskListMarker(checked) = event {
                if let Some(&item) = items.last() {
                    events[item].2 = Some(*checked);
                }
                continue;
            }
            let inline = match event {
                Event::Start(tag) => is_inline(tag),
                Event::End(_) => inline_depth > 0,
                Event::Rule | Event::Html(_) => false,
                _ => true,
            };
            if inline {
                if !bare && inline_depth == 0 && open.last() == Some(&true) {
                    events.push((line, &PARAGRAPH, None));
                    bare = true;
                }
                bare_end = end;
                match event {
                    Event::Start(_) => inline_depth += 1,
                    Event::End(_) => inline_depth -= 1,
                    _ => {}
                }
                events.push((line, event, None));
                continue;
            }
            if std::mem::take(&mut bare) {
                events.push((bare_end, &PARAGRAPH_END, None));
            }
            match event {
                Event::Start(tag) => {
                    open.push(matches!(tag, Tag::Item));
                    if matches!(tag, Tag::Item) {
                        items.push(events.len());
                    }
                    if !matches!(tag, Tag::List(_)) {
                        events.push((line, event, None));
                    }
                }
                Event::End(end) => {
                    open.pop();
                    match end {
                        TagEnd::List(_) => {}
                        TagEnd::Item => {
                            items.pop();
                        }
                        _ => events.push((line, event, None)),
                    }
                }
                _ => events.push((line, event, None)),
            }
        }
        Blocks {
            events,
            lines: self.line_starts.len(),
        }
    }

    /// Each line's events, with how deeply each is nested.
    fn by_line(&self) -> Vec<Vec<(&Event<'a>, usize)>> {
        let mut lines = vec![Vec::new(); self.line_starts.len()];
        for (event, &(line, depth)) in self.events.iter().zip(&self.places) {
            lines[line].push((event, depth));
        }
        lines
    }

    /// The lines whose events differ in `other`, which must have as many
    /// lines; `None` when it does not, since lines then do not correspond.
    fn changed_lines(&self, other: &Parsed<'_>, allowed: Allowed) -> Option<Vec<usize>> {
        if self.line_starts.len() != other.line_starts.len() {
            return None;
        }
        let (mine, theirs) = (self.by_line(), other.by_line());
        Some(
            (0..mine.len())
                .filter(|&line| {
                    mine[line].len() != theirs[line].len()
                        || !mine[line]
                            .iter()
                            .zip(&theirs[line])
                            .all(|((a, ad), (b, bd))| ad == bd && Self::event_eq(a, b, allowed))
                })
                .collect(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn candidate_observer_keeps_the_independent_guard_events_exactly() {
        for content in [
            "- [missing] and [collapsed][] and ![image][none]\n",
            "[ref]: target \"title\"\n\n- [ref] and [ref][]\n",
            "- **strong** with \"quotes\" -- and $math$ and ~~strike~~\n",
            "- ![text *emphasis*](target) and [a\\]b](<target>)\n",
            "Term\n: definition\n\n[^a]: footnote\n",
            "- | header | two |\n  | --- | --- |\n",
            "1. - nested\n   continuation\n",
        ] {
            for flavor in crate::format_proof::ALL_FLAVORS {
                let (_, actual, _) =
                    crate::lint_context::document_parser::ParsedDocument::parse_for_proof_guard(content, flavor);
                let expected = Parsed::new(content);
                assert_eq!(actual.events, expected.events, "{flavor}: {content:?}");
                assert_eq!(actual.places, expected.places, "{flavor}: {content:?}");
                assert_eq!(actual.line_starts, expected.line_starts);
                assert_eq!(actual.lists, expected.lists);
            }
        }
    }

    use crate::config::MarkdownFlavor;
    use crate::rule::Fix;

    fn edit(line: usize, range: Range<usize>, replacement: &str) -> LintWarning {
        LintWarning {
            message: String::new(),
            line,
            column: 1,
            end_line: line,
            end_column: 1,
            severity: crate::rule::Severity::Warning,
            fix: Some(Fix::new(range, replacement.to_string())),
            rule_name: None,
        }
    }

    fn guard(content: &str, warnings: &mut [LintWarning], allowed: Allowed) {
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        drop_structure_changing_fixes(&ctx, warnings, allowed);
    }

    #[test]
    fn cached_events_match_the_independent_guard_reading() {
        let fragments = [
            "plain &amp; escaped \\* text -- smart...",
            "[missing] and [reference][absent] and ![alt](img.png)",
            "[resolved](url \"title\") and <https://example.com>",
            "- a\n   - b\n",
            "3. first\n4. second\n",
            "# heading {#id .class}\n",
            "Term\n: *definition*\n",
            "{::comment}\n```\n{:/comment}\nvisible\n",
            "export const value = 1;\n\n<Card>{/* comment */}text</Card>\n",
            "$$\nmath `code`\n$$\n",
            "---\ntitle: Header\n---\n# Heading\n",
            "|a|b|\n|-|-|\n|x|y|\n",
            "`literal` and **bold** and $math$ and ~~strike~~",
            "[^note]\n\n[^note]: footnote\n",
            "> paragraph\n>   {}\n> =\n",
            "```md\n[code] and *literal*\n```\n",
        ];
        for a in fragments {
            for b in fragments {
                let content = format!("{a}\n\n{b}\n");
                for flavor in crate::format_proof::ALL_FLAVORS {
                    let ctx = LintContext::new(&content, flavor, None);
                    let actual = ctx.list_guard_parse();
                    let expected = Parsed::new(&content);
                    assert_eq!(actual.events, expected.events, "{flavor:?}: {content:?}");
                    assert_eq!(actual.places, expected.places, "{flavor:?}: {content:?}");
                    assert_eq!(actual.lists, expected.lists, "{flavor:?}: {content:?}");
                }
            }
        }
    }

    #[test]
    fn repeated_guards_share_one_original_parse() {
        let content = "3. first\n4. second\n";
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        PARSES.with(|parses| parses.set(0));
        for allowed in [Allowed::ListStart, Allowed::Nothing, Allowed::ListStart] {
            let mut warnings = vec![edit(1, 0..1, "1"), edit(2, 9..10, "2")];
            drop_structure_changing_fixes(&ctx, &mut warnings, allowed);
            assert!(
                warnings
                    .iter()
                    .all(|w| w.fix.is_some() == (allowed == Allowed::ListStart))
            );
        }
        // Candidate parses include the empty candidate after a forbidden
        // list-start change. The original parse is shared when available.
        // One shared original, then 1 + 2 + 1 candidate parses.
        assert_eq!(PARSES.with(std::cell::Cell::get), 5);
    }

    #[test]
    fn native_guard_certificate_requires_exact_output_and_policy() {
        let content = "- a\n   - b\n";
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let candidate = "- a\n  - b\n";
        assert!(!ctx.certifies_list_guard(candidate, Allowed::Nothing));
        let mut warnings = vec![edit(2, 4..7, "  ")];
        drop_structure_changing_fixes(&ctx, &mut warnings, Allowed::Nothing);
        assert!(warnings[0].fix.is_some());
        assert!(ctx.certifies_list_guard(candidate, Allowed::Nothing));
        assert!(!ctx.certifies_list_guard(candidate, Allowed::ListStart));
        assert!(!ctx.certifies_list_guard("- a\n - b\n", Allowed::Nothing));
        assert!(!ctx.certifies_list_guard(content, Allowed::Nothing));
        // A generic parse handoff does not carry a guard verdict.
        let (parsed, _) = crate::lint_context::document_parser::ParsedDocument::parse_for_guard(candidate);
        ctx.store_parse_handoff(parsed.into_handoff());
        assert!(!ctx.certifies_list_guard(candidate, Allowed::Nothing));

        let ordered = "3. first\n4. second\n";
        let ctx = LintContext::new(ordered, MarkdownFlavor::Standard, None);
        let mut warnings = vec![edit(1, 0..1, "1"), edit(2, 9..10, "2")];
        drop_structure_changing_fixes(&ctx, &mut warnings, Allowed::ListStart);
        assert!(ctx.certifies_list_guard("1. first\n2. second\n", Allowed::ListStart));
        assert!(!ctx.certifies_list_guard("1. first\n2. second\n", Allowed::Nothing));
        assert!(ctx.take_parse_handoff("1. first\n2. second\n").is_some());
        assert!(!ctx.certifies_list_guard("1. first\n2. second\n", Allowed::ListStart));
    }

    #[test]
    fn keeps_fixes_that_only_move_discarded_whitespace() {
        let content = "- a\n   - b\n";
        let mut warnings = vec![edit(2, 4..7, "  ")];
        guard(content, &mut warnings, Allowed::Nothing);
        assert!(warnings[0].fix.is_some());
    }

    #[test]
    fn drops_only_the_fixes_of_the_list_whose_structure_changes() {
        // Dedenting the lazy `+ item` line would open a list outside the quote.
        // The later list's fix is sound and stays.
        let content = ">   - item\n     + item\n\ntext\n\n- a\n   - b\n";
        let lazy = content.find("     + item").unwrap();
        let nested = content.rfind("   - b").unwrap();
        let mut warnings = vec![edit(2, lazy..lazy + 5, ""), edit(7, nested..nested + 3, "  ")];
        guard(content, &mut warnings, Allowed::Nothing);
        assert!(warnings[0].fix.is_none());
        assert!(warnings[1].fix.is_some());
    }

    #[test]
    fn a_list_start_changes_only_when_allowed() {
        let content = "3. a\n4. b\n";
        let renumber = || vec![edit(1, 0..1, "1"), edit(2, 5..6, "2")];

        let mut warnings = renumber();
        guard(content, &mut warnings, Allowed::ListStart);
        assert!(warnings.iter().all(|w| w.fix.is_some()));

        // Only the first number sets the start, but the list's fixes stand or
        // fall together.
        let mut warnings = renumber();
        guard(content, &mut warnings, Allowed::Nothing);
        assert!(warnings.iter().all(|w| w.fix.is_none()));
    }

    #[test]
    fn indentation_inside_a_code_span_is_compared_exactly() {
        // Lazy lines keep their indentation inside the span, so dedenting the
        // closing line narrows what renders.
        let content = ">  - item\n          ```\n          ```\n";
        let closing = content.rfind("          ```").unwrap();
        let mut warnings = vec![edit(3, closing..closing + 10, "         ")];
        guard(content, &mut warnings, Allowed::Nothing);
        assert!(warnings[0].fix.is_none());
    }

    #[test]
    fn a_change_is_blamed_on_the_nearest_fix_below_it_too() {
        // Turning `  - c` into an underline makes `text` a heading. `text` is in
        // no list, and the fix nearest to it is the one below, not the sound
        // one in the list above.
        let content = "- a\n   - b\n\ntext\n  - c\n";
        let nested = content.find("   - b").unwrap();
        let below = content.find("  - c").unwrap();
        let mut warnings = vec![edit(2, nested..nested + 3, "  "), edit(5, below..below + 5, "  ===")];
        guard(content, &mut warnings, Allowed::Nothing);
        assert!(warnings[0].fix.is_some());
        assert!(warnings[1].fix.is_none());
    }

    #[test]
    fn a_change_is_blamed_on_the_fix_that_edits_its_line() {
        // The quoted list's fix also dedents the line below the quote, which
        // turns its code block into a paragraph. That line's nearest primary
        // edit is the sound fix of the last list, but the edit on the line
        // itself belongs to the quoted list's fix.
        let content = "> - a\n>\n>       code\n        text\n *  c\n";
        let quoted = content.find("- a").unwrap();
        let inner = content.find("      code").unwrap();
        let outer = content.find("        text").unwrap();
        let last = content.find(" *  c").unwrap();
        let mut quoted_fix = edit(1, quoted..quoted, " ");
        let fix = quoted_fix.fix.as_mut().unwrap();
        fix.additional_edits = vec![
            Fix::new(inner..inner + 4, String::new()),
            Fix::new(outer..outer + 5, String::new()),
        ];
        let mut warnings = vec![quoted_fix, edit(5, last..last + 1, "")];
        guard(content, &mut warnings, Allowed::Nothing);
        assert!(warnings[0].fix.is_none());
        assert!(warnings[1].fix.is_some());
    }

    #[test]
    fn a_fix_that_adds_lines_is_found_by_search() {
        // Lines no longer correspond once one is added, so the change cannot be
        // traced by line and the lists are searched instead.
        let content = "- a\n   - b\n\ntext\n\n- c\n";
        let nested = content.find("   - b").unwrap();
        let last = content.rfind("- c").unwrap();
        let mut warnings = vec![
            edit(2, nested..nested + 3, "  "),
            edit(6, last..last + 3, "- c\n\n    code"),
        ];
        guard(content, &mut warnings, Allowed::Nothing);
        assert!(warnings[0].fix.is_some());
        assert!(warnings[1].fix.is_none());
    }

    #[test]
    fn many_broken_lists_cost_a_few_parses_not_one_per_list() {
        let broken = ">   - item\n     + item\n\n";
        let sound = "- a\n   - b\n\n";
        let content = format!("{broken}{sound}").repeat(200);
        let mut warnings = Vec::new();
        for (block, start) in content.match_indices(">   - item").map(|(i, _)| i).enumerate() {
            let lazy = start + ">   - item\n".len();
            let nested = start + broken.len() + "- a\n".len();
            warnings.push(edit(4 * block + 2, lazy..lazy + 5, ""));
            warnings.push(edit(4 * block + 4, nested..nested + 3, "  "));
        }

        PARSES.with(|parses| parses.set(0));
        guard(&content, &mut warnings, Allowed::Nothing);
        let parses = PARSES.with(std::cell::Cell::get);

        assert!(warnings.iter().step_by(2).all(|w| w.fix.is_none()));
        assert!(warnings.iter().skip(1).step_by(2).all(|w| w.fix.is_some()));
        assert!(parses <= 4, "{parses} parses");
    }

    #[test]
    fn groups_sound_alone_must_also_pass_together() {
        // 1 and 3 are each sound, 2 never is, and 1 with 3 conflict: the first
        // of the conflicting pair wins.
        let preserves = |kept: &[usize]| !(kept.contains(&2) || (kept.contains(&1) && kept.contains(&3)));
        assert_eq!(select_groups(&[1, 2, 3], &preserves), vec![1]);
        assert_eq!(select_groups(&[1, 3], &|_: &[usize]| true), vec![1, 3]);
        assert_eq!(select_groups(&[4], &|_: &[usize]| false), Vec::<usize>::new());
    }

    #[test]
    fn a_dropped_member_is_retried_beside_the_ones_that_were_kept() {
        // 3 is sound alone, 2 only beside 3, 1 only beside 2, and 4 never.
        let preserves = |kept: &[usize]| {
            let has = |group: usize| kept.contains(&group);
            !has(4) && (!has(2) || has(3)) && (!has(1) || has(2))
        };
        assert_eq!(retry_dropped(&[1, 2, 3, 4], vec![3], &preserves), vec![1, 2, 3]);
        assert_eq!(retry_dropped(&[4], Vec::new(), &preserves), Vec::<usize>::new());
    }

    #[test]
    fn mdx_fixes_that_are_sound_only_together_are_kept_in_any_order() {
        // Line 2 can move only with line 3, and line 5 can never move.
        let content = "       * a w\n        - a w\n  - w\n    1. It's w\n          1. a w\n";
        let ctx = LintContext::new(content, MarkdownFlavor::MDX, None);
        let fixes = [
            edit(1, 0..7, ""),
            edit(2, 13..21, ""),
            edit(3, 27..29, ""),
            edit(5, 47..57, "    "),
        ];
        for order in [[0, 1, 2, 3], [3, 2, 1, 0], [3, 0, 1, 2], [1, 3, 0, 2], [2, 0, 3, 1]] {
            let mut warnings: Vec<LintWarning> = order.iter().map(|&i| fixes[i].clone()).collect();
            drop_structure_changing_fixes(&ctx, &mut warnings, Allowed::Nothing);
            let mut kept: Vec<usize> = warnings.iter().filter(|w| w.fix.is_some()).map(|w| w.line).collect();
            kept.sort_unstable();
            assert_eq!(kept, [1, 2, 3], "{order:?}");
        }
    }

    #[test]
    fn mdx_a_retried_fix_that_fails_in_the_document_costs_no_other_fix() {
        // Widening the marker is sound in its block once the paragraph below it
        // has moved, but it turns `*` into `-` and so joins the next list.
        let content = "* a\n\n  b\n\n- c\n";
        let mut warnings = [edit(3, 5..7, "    "), edit(1, 2..3, "changed"), edit(1, 0..2, "-   ")];
        mdx_guard(content, &mut warnings);
        let kept: Vec<bool> = warnings.iter().map(|w| w.fix.is_some()).collect();
        assert_eq!(kept, [true, false, false]);
    }

    fn mdx_guard(content: &str, warnings: &mut [LintWarning]) {
        let ctx = LintContext::new(content, MarkdownFlavor::MDX, None);
        drop_structure_changing_fixes(&ctx, warnings, Allowed::Nothing);
    }

    #[test]
    fn mdx_keeps_a_fix_that_preserves_the_mdx_tree() {
        // MDX has no indented code, so `***` is a thematic break either way.
        let content = "> o\n>     ***\n> after\n";
        let start = content.find("    ***").unwrap();
        let mut warnings = vec![edit(2, start..start + 4, "")];
        mdx_guard(content, &mut warnings);
        assert!(warnings[0].fix.is_some());
    }

    #[test]
    fn mdx_drops_a_fix_that_changes_the_mdx_tree() {
        // The whitespace is part of the code span's value, so removing it
        // changes the value. The other fix is sound.
        let content = "> `a\n>      b`\n\n> o\n>   p\n";
        let span = content.find("     b").unwrap();
        let prose = content.find("  p").unwrap();
        let mut warnings = vec![edit(2, span..span + 4, ""), edit(5, prose..prose + 1, "")];
        mdx_guard(content, &mut warnings);
        assert!(warnings[0].fix.is_none());
        assert!(warnings[1].fix.is_some());
    }

    #[test]
    fn mdx_falls_back_to_the_commonmark_comparison_when_the_document_is_not_mdx() {
        // An unclosed expression does not parse as MDX; the fix preserves the
        // CommonMark structure and stays.
        let content = "> {x\n>    b\n";
        let start = content.find("   b").unwrap();
        let mut warnings = vec![edit(2, start..start + 2, "")];
        mdx_guard(content, &mut warnings);
        assert!(warnings[0].fix.is_some());
    }

    fn block_changes(before: &str, after: &str) -> Option<Vec<usize>> {
        Parsed::new(before).blocks().changed_lines(&Parsed::new(after).blocks())
    }

    #[test]
    fn blocks_are_the_same_whichever_list_holds_them() {
        // A paragraph joining the item above it, which makes the list loose.
        assert_eq!(block_changes("- X\n\n a\n", "- X\n\n  a\n"), Some(vec![]));
        // The text of a tight item is the paragraph a loose one holds.
        assert_eq!(block_changes("- *X* y\n\nz\n", "- *X* y\n\n  z\n"), Some(vec![]));
        // Two lists becoming one hold the same items. The items of the
        // second are numbered on from the first, which is what joining the
        // paragraph is for where every item is written `1.`.
        assert_eq!(block_changes("- X\n\n a\n- Y\n", "- X\n\n  a\n- Y\n"), Some(vec![]));
        assert_eq!(
            block_changes("1. X\n\n a\n1. Y\n", "1. X\n\n   a\n1. Y\n"),
            Some(vec![])
        );
        // The text of a tight item ends where its last element does.
        assert_eq!(
            block_changes("- X\n  `b\n  c`\n\n a\n", "- X\n  `b\n  c`\n\n  a\n"),
            Some(vec![])
        );
        // A task marker, with the text beside it and on the next line.
        assert_eq!(block_changes("- [ ] task\n\n a\n", "- [ ] task\n\n  a\n"), Some(vec![]));
        assert_eq!(
            block_changes("- [ ]\n  task\n\n a\n", "- [ ]\n  task\n\n  a\n"),
            Some(vec![])
        );
    }

    #[test]
    fn blocks_differ_where_text_becomes_a_block() {
        // Text becoming an item, and an item becoming text. The paragraph
        // above ends on another line as well.
        assert_eq!(
            block_changes("- X\n\n a\n2. b\n", "- X\n\n  a\n2. b\n"),
            Some(vec![2, 3])
        );
        assert_eq!(
            block_changes("- X\n\n  a\n2. b\n", "- X\n\n a\n2. b\n"),
            Some(vec![2, 3])
        );
        // Text becoming a heading, a quote and code.
        assert_eq!(
            block_changes("- X\n\n a\n    # h\n", "- X\n\n  a\n  # h\n"),
            Some(vec![2, 3])
        );
        assert_eq!(
            block_changes("- X\n\n a\n    > q\n", "- X\n\n  a\n  > q\n"),
            Some(vec![2, 3])
        );
        assert_eq!(block_changes("- X\n\n  a\n", "- X\n\n      a\n"), Some(vec![2]));
        // A task that becomes checked.
        assert_eq!(block_changes("- [ ] a\n", "- [x] a\n"), Some(vec![0]));
        // A table row short of a cell, whose events the parser does not write
        // in line order, hides nothing below it.
        let table = "| a | b |\n| - | - |\n| c |\n\n";
        assert_eq!(
            block_changes(
                &format!("{table}- X\n\n a\n2. b\n"),
                &format!("{table}- X\n\n  a\n2. b\n")
            ),
            Some(vec![6, 7])
        );
        // Documents of different lengths have no lines to compare.
        assert_eq!(block_changes("a\n", "a\n\nb\n"), None);
    }

    #[test]
    fn the_text_of_a_code_block_is_compared_whole() {
        // The parser writes the text of a fence in one piece or in one for
        // each line, by the indentation and the ending of its lines.
        for (before, after) in [
            ("- X\n\n ~~~\nx\ny\n ~~~\n", "- X\n\n  ~~~\n  x\n  y\n  ~~~\n"),
            ("- X\n\n ~~~\n x\ny\n ~~~\n", "- X\n\n  ~~~\n  x\n  y\n  ~~~\n"),
            (
                "- X\r\n\r\n ~~~\r\nx\r\ny\r\n ~~~\r\n",
                "- X\r\n\r\n  ~~~\r\n  x\r\n  y\r\n  ~~~\r\n",
            ),
        ] {
            assert_eq!(block_changes(before, after), Some(vec![]), "{before:?}");
        }
        // Text that differs is a change of the block, on the line it opens.
        assert_eq!(
            block_changes("a\n\n~~~\nx\ny\n~~~\n", "a\n\n~~~\nx\n y\n~~~\n"),
            Some(vec![2])
        );
        assert_eq!(block_changes("~~~\nxy\n\n~~~\n", "~~~\nx\ny\n~~~\n"), Some(vec![0]));
        // So is text that leaves the block, or the language it is written in.
        assert_ne!(
            block_changes("- X\n\n ~~~\n x\ny\n ~~~\n", "- X\n\n  ~~~\n  x\n y\n  ~~~\n"),
            Some(vec![])
        );
        assert_ne!(block_changes("~~~\nx\n~~~\ny\n", "~~~\nx\ny\n~~~\n"), Some(vec![]));
        assert_eq!(block_changes("~~~a\nx\n~~~\n", "~~~b\nx\n~~~\n"), Some(vec![0]));
    }

    #[test]
    fn a_block_ends_where_what_it_holds_does() {
        // The parser's range for the definition list reaches the paragraph
        // below it only while the item holds that paragraph.
        assert_eq!(
            block_changes("- X\n  : def\n\n a\n", "- X\n  : def\n\n  a\n"),
            Some(vec![])
        );
        // What the block holds is still compared line by line.
        assert_eq!(
            block_changes("- X\n  : def\n\n a\n", "- X\n  : def\n  a\n\n"),
            Some(vec![1, 2, 3])
        );
    }

    #[test]
    fn blocks_that_are_not_paragraphs_are_listed_with_their_first_and_last_line() {
        let parsed = Parsed::new("- X\n\n | a | b |\n | - | - |\n | x | y |\n\n~~~\nc\n~~~\n\np\n\n> q\n> r\n");
        assert_eq!(parsed.blocks().others(), [(2, 4), (6, 8), (12, 13)]);
    }

    #[test]
    fn paragraphs_are_listed_with_their_first_and_last_line() {
        let parsed = Parsed::new("- X\n\n a\n    > b\n c\n\n# h\n\nd\n");
        // The text of the tight item is a paragraph as well.
        assert_eq!(parsed.blocks().paragraphs(), [(0, 0), (2, 4), (8, 8)]);
    }
}
