use crate::config::MarkdownFlavor;
use crate::filtered_lines::FilteredLinesExt;
use crate::rule::{Fix, LintError, LintResult, LintWarning, Rule, RuleCategory, Severity};
use crate::utils::code_block_utils::{OpenContainers, StrippedLine, is_inline_tag, is_inline_tag_end};
use crate::utils::hard_break::br_produces_useful_break;
use crate::utils::header_id_utils::is_backslash_escaped;
use crate::utils::parser_options::{MarkdownBody, closing_fence_view, document_events, rumdl_parser_options_for};
use crate::utils::range_utils::calculate_trailing_range;
use crate::utils::regex_cache::{ORDERED_LIST_MARKER_REGEX, UNORDERED_LIST_MARKER_REGEX};
use crate::utils::skip_context::SkipRegions;
use pulldown_cmark::{Event, LinkType, Options, Parser, Tag, TextMergeStream};
use std::collections::HashSet;

mod md009_config;
use md009_config::{HardBreakStyle, MD009Config};

struct HardBreaks {
    hard_starts: HashSet<usize>,
    indented_lazy: HashSet<usize>,
    section_ends: Vec<usize>,
    first_hard_break_is_backslash: Option<bool>,
    soft_starts: HashSet<usize>,
    literal_regions: SkipRegions,
    reference_labels: SkipRegions,
}

impl HardBreaks {
    /// A tab before a quote or after a marker inside a footnote can
    /// start indented code even when the parser sees a paragraph. Read
    /// the expanded columns too. Only line numbers survive expansion.
    fn tab_code_lines(ctx: &crate::lint_context::LintContext) -> SkipRegions {
        let body = MarkdownBody::new(ctx.parser_input(), &ctx.line_offsets, ctx.front_matter_end_line());
        let content = body.text();
        if !content.contains('\t') || !(content.contains('>') || content.contains("[^")) {
            return SkipRegions::default();
        }
        let mut expanded = String::with_capacity(content.len());
        let mut starts = Vec::new();
        for line in content.split_inclusive('\n') {
            let start = expanded.len();
            starts.push(start);
            let mut rest = line;
            while let Some((before, after)) = rest.split_once('\t') {
                expanded.push_str(before);
                // GFM counts UTF-8 bytes before the tab in a footnote label.
                let spaces = 4 - (expanded.len() - start) % 4;
                expanded.extend(std::iter::repeat_n(' ', spaces));
                rest = after;
            }
            expanded.push_str(rest);
        }
        let mut code = Vec::new();
        for (event, span) in document_events(&expanded, rumdl_parser_options_for(&expanded)) {
            if matches!(
                event,
                Event::Start(Tag::CodeBlock(pulldown_cmark::CodeBlockKind::Indented))
            ) {
                let first = starts.partition_point(|&offset| offset <= span.start);
                let last = starts.partition_point(|&offset| offset < span.end);
                code.push((body.front_matter_end + first, body.front_matter_end + last + 1));
            }
        }
        SkipRegions::new(code)
    }

    fn parse(ctx: &crate::lint_context::LintContext, tab_code: &SkipRegions) -> Self {
        #[cfg(test)]
        tests::BREAK_PARSES.set(tests::BREAK_PARSES.get() + 1);
        let body = MarkdownBody::new(ctx.parser_input(), &ctx.line_offsets, ctx.front_matter_end_line());
        let content = body.text();
        let mut literal_regions = Vec::new();
        let mut reference_labels = Vec::new();
        let options = rumdl_parser_options_for(content);
        let mut has_references = false;
        let mut indented_lazy = HashSet::new();
        // Mark both sides of each block. Tight list items have no
        // paragraph events around the text on either side of a fence.
        let mut boundaries = vec![false; ctx.lines.len() + 1];
        let mut mark_block = |span: std::ops::Range<usize>| {
            if !span.is_empty() {
                let first = ctx.line_number_at_offset(span.start) - 1;
                let last = ctx.line_number_at_offset(span.end - 1);
                boundaries[first] = true;
                boundaries[last] = true;
            }
        };
        let mut read = |options, record_sections: bool| {
            let mut hard_starts = HashSet::new();
            let mut soft_starts = HashSet::new();
            let view = closing_fence_view(content, options);
            let parser = Parser::new_ext(&view, options);
            let definitions = parser.reference_definitions();
            has_references |= definitions.iter().next().is_some();
            for (_, definition) in definitions.iter() {
                if record_sections {
                    mark_block(body.source_range(definition.span.clone()));
                }
                if definition.title.as_ref().is_some_and(|title| title.contains('\n')) {
                    // The parser's definition span ends at the closing title
                    // delimiter. Only whitespace inside that title is data.
                    let close = definition.span.end - 1;
                    let bytes = content.as_bytes();
                    let open = if bytes[close] == b')' { b'(' } else { bytes[close] };
                    let start = (definition.span.start..close)
                        .rev()
                        .find(|&offset| bytes[offset] == open && !is_backslash_escaped(content, offset))
                        .unwrap_or(definition.span.start);
                    literal_regions.push((body.start + start, body.start + definition.span.end));
                }
            }
            let mut containers = OpenContainers::default();
            for (event, span) in parser.into_offset_iter() {
                let span = body.source_range(span);
                containers.update_for_breaks(body.source, &event, &span);
                if record_sections
                    && matches!(
                        event,
                        Event::Rule
                            | Event::Start(
                                Tag::Paragraph
                                    | Tag::Item
                                    | Tag::Heading { .. }
                                    | Tag::CodeBlock(_)
                                    | Tag::HtmlBlock
                                    | Tag::BlockQuote(_)
                                    | Tag::TableHead
                                    | Tag::TableRow
                                    | Tag::FootnoteDefinition(_)
                                    | Tag::DefinitionListTitle
                                    | Tag::DefinitionListDefinition
                            )
                    )
                {
                    mark_block(span.clone());
                }
                match event {
                    Event::HardBreak => {
                        // A reader without math can see a code span here.
                        if ctx.is_code_span_text_byte(span.start)
                            || ctx.is_in_jinja_string(span.start)
                            || ctx.is_in_shortcode(span.start)
                        {
                            continue;
                        }
                        let line = ctx.line_number_at_offset(span.start);
                        if tab_code.contains(line) {
                            continue;
                        }
                        if let Some(next) = ctx.lines.get(line)
                            && containers.indented_lazy(next.content(ctx.content))
                        {
                            indented_lazy.insert(line);
                        }
                        hard_starts.insert(span.start);
                    }
                    Event::SoftBreak => {
                        soft_starts.insert(span.start);
                    }
                    Event::Html(_) | Event::InlineHtml(_) | Event::InlineMath(_) | Event::DisplayMath(_) => {
                        literal_regions.push((span.start, span.end))
                    }
                    Event::Start(Tag::Link { link_type, .. } | Tag::Image { link_type, .. }) => {
                        literal_regions.push((span.start, span.end));
                        if matches!(link_type, LinkType::Shortcut | LinkType::Collapsed) {
                            reference_labels.push((span.start, span.end));
                        }
                    }
                    _ => {}
                }
            }
            (hard_starts, soft_starts)
        };
        let (mut hard_starts, mut soft_starts) = read(options, true);
        // A prose dollar can hide an HTML attribute or a link title from
        // one reading. Honor literal regions in both and only act on breaks
        // that both recognize.
        if content.contains('$') {
            let (hard, soft) = read(options - Options::ENABLE_MATH, false);
            hard_starts.retain(|offset| hard.contains(offset));
            soft_starts.retain(|offset| soft.contains(offset));
        }
        // A backslash can make an unresolved reference label match an
        // existing definition, even when its label is separate.
        if has_references {
            reference_labels.extend(
                ctx.broken_links()
                    .iter()
                    .filter(|link| {
                        matches!(
                            link.link_type,
                            LinkType::Reference | LinkType::Shortcut | LinkType::Collapsed
                        )
                    })
                    .map(|link| (link.span.start, link.span.end)),
            );
        }
        // A CommonMark paragraph can span several definitions. A hard
        // break can change emphasis opened or closed in any part of it.
        // Tight items may have no explicit paragraph start or end.
        if !hard_starts.is_empty() {
            let mut first_break = None;
            let mut joined = false;
            for (event, span) in body.events(Options::empty()) {
                let boundary = match event {
                    Event::Start(ref tag) => !is_inline_tag(tag),
                    Event::End(tag) => !is_inline_tag_end(tag),
                    Event::Rule => true,
                    _ => false,
                };
                if boundary {
                    first_break = None;
                    joined = false;
                } else if matches!(event, Event::SoftBreak | Event::HardBreak) {
                    let line = ctx.line_number_at_offset(span.start);
                    let first = *first_break.get_or_insert(line);
                    if joined {
                        boundaries[line] = false;
                    } else if hard_starts.contains(&span.start) {
                        boundaries[first..=line].fill(false);
                        joined = true;
                    }
                }
            }
        }
        let mut section_ends = Vec::new();
        for (index, line) in ctx.lines.iter().enumerate() {
            if line.is_blank {
                boundaries[index] = true;
                boundaries[index + 1] = true;
            }
            let at = ctx.line_offsets[index];
            if boundaries[index] && at > body.start && at < ctx.content.len() {
                section_ends.push(at);
            }
        }
        section_ends.push(ctx.content.len());
        Self {
            first_hard_break_is_backslash: hard_starts.iter().min().map(|&at| ctx.content.as_bytes()[at] == b'\\'),
            hard_starts,
            indented_lazy,
            section_ends,
            soft_starts,
            literal_regions: SkipRegions::new(literal_regions),
            reference_labels: SkipRegions::new(reference_labels),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct MD009TrailingSpaces {
    config: MD009Config,
}

impl MD009TrailingSpaces {
    pub fn supports_backslash(flavor: MarkdownFlavor) -> bool {
        flavor == MarkdownFlavor::Standard
    }

    pub fn new(br_spaces: usize, strict: bool) -> Self {
        Self {
            config: MD009Config {
                br_spaces: crate::types::BrSpaces::new(br_spaces),
                hard_break_style: HardBreakStyle::Preserve,
                strict,
                list_item_empty_lines: false,
            },
        }
    }

    pub const fn from_config_struct(config: MD009Config) -> Self {
        Self { config }
    }

    // A hard break counts only spaces at the very end. The fix removes
    // the whole space and tab run. Other Unicode whitespace is content.
    fn is_trailing_char(c: char) -> bool {
        c == ' ' || c == '\t'
    }

    fn trimmed_len_ascii_whitespace(line: &str) -> usize {
        line.as_bytes()
            .iter()
            .rposition(|&b| b != b' ' && b != b'\t')
            .map_or(0, |idx| idx + 1)
    }

    fn calculate_trailing_range_ascii(
        line: usize,
        line_len: usize,
        content_end: usize,
    ) -> (usize, usize, usize, usize) {
        // Return 1-indexed columns to match calculate_trailing_range behavior
        (line, content_end + 1, line, line_len + 1)
    }

    fn is_empty_list_item_line(line: &str, prev_line: Option<&str>) -> bool {
        // A line is an empty list item line if:
        // 1. It's blank or only contains spaces
        // 2. The previous line is a list item
        if !line.trim_matches(Self::is_trailing_char).is_empty() {
            return false;
        }

        if let Some(prev) = prev_line {
            // Check for unordered list markers (*, -, +) with proper formatting
            UNORDERED_LIST_MARKER_REGEX.is_match(prev) || ORDERED_LIST_MARKER_REGEX.is_match(prev)
        } else {
            false
        }
    }

    const GFM: Options = Options::ENABLE_GFM
        .union(Options::ENABLE_TASKLISTS)
        .union(Options::ENABLE_TABLES)
        .union(Options::ENABLE_STRIKETHROUGH);

    /// Exposing a literal backslash at the end of a block is safe.
    /// A continuation in any supported reading could consume it.
    fn continuation_lines(ctx: &crate::lint_context::LintContext) -> HashSet<usize> {
        let body = MarkdownBody::new(ctx.parser_input(), &ctx.line_offsets, ctx.front_matter_end_line());
        let parser = rumdl_parser_options_for(body.text());
        let mut lines = HashSet::new();
        let mut read = |options| {
            for (event, span) in body.events(options) {
                if matches!(event, Event::SoftBreak | Event::HardBreak) {
                    lines.insert(ctx.line_number_at_offset(span.start));
                }
            }
        };
        read(Options::empty());
        read(Self::GFM);
        read(parser);
        if body.text().contains('$') {
            read(parser - Options::ENABLE_MATH);
        }
        lines
    }

    /// A break can change a whole block or the emphasis around a later
    /// break. Check the selection and keep dependent edits together.
    fn guard_break_fixes(ctx: &crate::lint_context::LintContext, breaks: &HardBreaks, warnings: &mut [LintWarning]) {
        use crate::utils::fix_utils::{apply_edits, warning_is_enabled};

        let mut edits = Vec::new();
        for (index, warning) in warnings.iter_mut().enumerate() {
            if !warning_is_enabled(warning, ctx.inline_config(), "MD009")
                || breaks.indented_lazy.contains(&warning.line)
            {
                warning.fix = None;
                continue;
            }
            // Strict mode deliberately trims literal code lines.
            if ctx.lines.get(warning.line - 1).is_some_and(|line| line.in_code_block) {
                continue;
            }
            if let Some(fix) = warning.fix.take() {
                edits.push((index, fix));
            }
        }
        if edits.is_empty() {
            return;
        }
        let start = MarkdownBody::new(ctx.content, &ctx.line_offsets, ctx.front_matter_end_line()).start;
        let apply = |edits: &[(usize, Fix)]| apply_edits(ctx.content, edits.iter().map(|(_, fix)| fix));
        let Ok(after) = apply(&edits) else { return };
        if !Self::same_breaks_and_content(&ctx.content[start..], &after[start..], None) {
            // Isolate independent paragraphs in one pass. A definition or
            // container can cross a blank line, so recheck the survivors
            // in the complete document before offering the fix.
            Self::keep_safe_sections(ctx, &after, start, &breaks.section_ends, &mut edits);
            if edits.is_empty()
                || !apply(&edits)
                    .is_ok_and(|after| Self::same_breaks_and_content(&ctx.content[start..], &after[start..], None))
            {
                return;
            }
        }
        // An editor quick fix must leave unrelated paragraphs alone.
        let mut chosen = edits.into_iter().peekable();
        for &end in &breaks.section_ends {
            let in_section = |(_, fix): &(usize, Fix)| fix.range.start < end;
            let Some((index, mut first)) = chosen.next_if(in_section) else {
                continue;
            };
            while let Some((_, fix)) = chosen.next_if(in_section) {
                first.additional_edits.push(fix);
            }
            warnings[index].fix = Some(first);
        }
    }

    /// MD009 edits only a single line ending at a time. Map the original
    /// block boundaries through these sorted, disjoint edits.
    fn keep_safe_sections(
        ctx: &crate::lint_context::LintContext,
        after: &str,
        start: usize,
        ends: &[usize],
        edits: &mut Vec<(usize, Fix)>,
    ) {
        let before = ctx.content;
        let mut candidates = std::mem::take(edits).into_iter().peekable();
        let mut source_start = start;
        let mut fixed_end = start;
        for &source_end in ends {
            let section = &before[source_start..source_end];
            source_start = source_end;
            let from = edits.len();
            let fixed_start = fixed_end;
            fixed_end += section.len();
            while let Some(edit) = candidates.next_if(|(_, fix)| fix.range.start < source_end) {
                fixed_end = fixed_end - edit.1.range.len() + edit.1.replacement.len();
                edits.push(edit);
            }
            if from < edits.len()
                && !after.get(fixed_start..fixed_end).is_some_and(|candidate| {
                    // The list marker can belong to an earlier section.
                    // Dedent every line so a nested Setext underline
                    // remains an underline in the isolated paragraph.
                    let (width, _) = StrippedLine::default().indent(section);
                    let dedent = |source: &str| {
                        let mut result = String::with_capacity(source.len());
                        for line in source.split_inclusive('\n') {
                            let mut at = StrippedLine::default();
                            at.take_whitespace(line, width);
                            result.extend(std::iter::repeat_n(' ', at.pending));
                            result.push_str(&line[at.pos..]);
                        }
                        result
                    };
                    if width == 0 {
                        Self::same_breaks_and_content(section, candidate, Some(ctx))
                    } else {
                        Self::same_breaks_and_content(&dedent(section), &dedent(candidate), Some(ctx))
                    }
                })
            {
                edits.truncate(from);
            }
        }
    }

    fn same_breaks_and_content(before: &str, after: &str, document: Option<&crate::lint_context::LintContext>) -> bool {
        // Only spaces and tabs immediately before a rendered break may
        // fold into its marker. Compare every other event, including code.
        fn events<'a>(
            text: &'a str,
            options: Options,
            document: Option<&'a crate::lint_context::LintContext>,
        ) -> impl Iterator<Item = Event<'a>> {
            // An isolated paragraph still resolves labels defined in
            // another block. Full documents use their own definitions.
            let resolve = document.map(|ctx| {
                move |link: pulldown_cmark::BrokenLink<'_>| {
                    ctx.reference_definition(&link.reference).map(|def| {
                        (
                            def.destination.as_str().into(),
                            def.title.as_deref().unwrap_or_default().into(),
                        )
                    })
                }
            });
            let parser = Parser::new_with_broken_link_callback(text, options, resolve);
            let mut events = TextMergeStream::new(parser).peekable();
            std::iter::from_fn(move || {
                loop {
                    let event = events.next()?;
                    if let Event::Text(ref part) = event
                        && matches!(events.peek(), Some(Event::HardBreak))
                    {
                        let trimmed = part.trim_end_matches([' ', '\t']);
                        if trimmed.is_empty() {
                            continue;
                        }
                        if trimmed.len() != part.len() {
                            return Some(Event::Text(trimmed.to_owned().into()));
                        }
                    }
                    return Some(event);
                }
            })
        }
        let same = |left, right| {
            let before = closing_fence_view(before, left);
            let after = closing_fence_view(after, right);
            events(&before, left, document).eq(events(&after, right, document))
        };

        // A task or strikethrough can change in GFM even when both plain
        // CommonMark and the math-enabled parser see the same text.
        let left = rumdl_parser_options_for(before);
        let right = rumdl_parser_options_for(after);
        same(Options::empty(), Options::empty())
            && same(Self::GFM, Self::GFM)
            && same(left, right)
            && (!before.contains('$') || same(left - Options::ENABLE_MATH, right - Options::ENABLE_MATH))
    }
}

impl Rule for MD009TrailingSpaces {
    fn native_format_policy(&self) -> Option<crate::format_proof::NativeFormatPolicy> {
        (self.config == Default::default()).then_some(crate::format_proof::NativeFormatPolicy::for_rule::<Self>(9))
    }

    fn name(&self) -> &'static str {
        "MD009"
    }

    fn description(&self) -> &'static str {
        "Trailing spaces should be removed"
    }

    fn check(&self, ctx: &crate::lint_context::LintContext) -> LintResult {
        let content = ctx.content;

        let tab_code = std::cell::LazyCell::new(|| HardBreaks::tab_code_lines(ctx));
        let mut warnings = Vec::new();
        let style = self.config.hard_break_style;
        let parsed = if style == HardBreakStyle::Preserve {
            None
        } else if Self::supports_backslash(ctx.flavor) {
            Some(HardBreaks::parse(ctx, &tab_code))
        } else {
            let name = if style == HardBreakStyle::Consistent {
                "consistent"
            } else {
                "backslash"
            };
            warnings.push(LintWarning {
                rule_name: Some(self.name().to_string()),
                line: 1,
                column: 1,
                end_line: 1,
                end_column: 1,
                message: format!(
                    "hard-break-style = \"{name}\" is unavailable for the {} flavor",
                    ctx.flavor
                ),
                severity: Severity::Warning,
                fix: None,
            });
            None
        };
        let first = parsed.as_ref().and_then(|breaks| breaks.first_hard_break_is_backslash);
        let to_spaces = style == HardBreakStyle::Consistent && first == Some(false);
        let to_backslash = parsed.is_some() && (style == HardBreakStyle::Backslash || first == Some(true));

        // Preserve mode rarely needs a second reading. Defer it until
        // there is trailing whitespace and markup that could enclose it.
        let literals = std::cell::LazyCell::new(|| {
            ctx.trailing_space_may_be_literal
                .then(|| HardBreaks::parse(ctx, &tab_code))
        });

        let continuations = std::cell::LazyCell::new(|| Self::continuation_lines(ctx));

        // Use pre-computed lines (needed for looking back at prev_line)
        let lines = ctx.raw_lines();

        let mut filtered = ctx
            .filtered_lines()
            .skip_front_matter()
            .skip_pymdown_blocks()
            .skip_esm_blocks();
        if !self.config.strict {
            filtered = filtered.skip_code_blocks();
        }

        for filtered_line in filtered {
            let line_num = filtered_line.line_num - 1;
            let line = filtered_line.content;

            if to_spaces && let Some(breaks) = &parsed {
                let line_start = ctx.line_offsets[line_num];
                let prefix = line.strip_suffix('\\').unwrap_or(line);
                let text = prefix.trim_end_matches(Self::is_trailing_char);
                let marker = if prefix.len() < line.len() {
                    prefix.len()
                } else {
                    text.len()
                };
                let offset = line_start + marker;
                if breaks.hard_starts.contains(&offset) {
                    let width = self.config.br_spaces.get().max(crate::types::BrSpaces::MIN);
                    let run = &line[text.len()..];
                    if run.len() == width && run.bytes().all(|b| b == b' ') {
                        continue;
                    }
                    let (line_number, column) = ctx.offset_to_line_col(offset);
                    let in_reference = breaks.reference_labels.contains(offset);
                    // A backslash can follow literal whitespace. Adding spaces
                    // there would make that text part of the break marker.
                    let has_literal_space = marker > text.len();
                    // Bound total replacement text even with a very large configured width.
                    let fits =
                        width.saturating_mul(breaks.hard_starts.len()) <= content.len().saturating_mul(4).max(1 << 20);
                    warnings.push(LintWarning {
                        rule_name: Some(self.name().to_string()),
                        line: line_number,
                        column,
                        end_line: line_number,
                        end_column: column + line.len() - marker,
                        message: if in_reference {
                            "Trailing spaces for hard line break would change the reference label".to_string()
                        } else if has_literal_space {
                            "Converting this hard break would remove literal whitespace before the backslash"
                                .to_string()
                        } else {
                            format!("Use {width} spaces for this hard line break")
                        },
                        severity: Severity::Warning,
                        fix: (!in_reference && !has_literal_space && fits)
                            .then(|| Fix::new(line_start + text.len()..line_start + line.len(), " ".repeat(width))),
                    });
                    continue;
                }
            }

            let line_is_ascii = line.is_ascii();
            let trailing_ascii_spaces = line.as_bytes().iter().rev().take_while(|&&b| b == b' ').count();

            // A line is reported only when it ends in a space: a bare trailing tab is
            // MD010's. The run the fix removes is every space and tab at the end.
            if trailing_ascii_spaces == 0 || (!self.config.strict && tab_code.contains(line_num + 1)) {
                continue;
            }

            // Handle empty lines
            let trimmed_len = if line_is_ascii {
                Self::trimmed_len_ascii_whitespace(line)
            } else {
                line.trim_end_matches(Self::is_trailing_char).len()
            };
            // In MDX and templates, trailing whitespace may be string data.
            // Protect the actual run so whitespace after a closing expression
            // remains lintable, including in strict mode and on blank lines.
            let trailing_all_whitespace = line.len() - trimmed_len;
            let whitespace_start = ctx.line_offsets[line_num] + trimmed_len;
            let whitespace_end = ctx.line_offsets[line_num] + line.len();
            // A run that ends a line inside a multi-line code span is part of the
            // span's text, which a renderer keeps, so it is neither trailing space
            // nor removable. The run is judged by its first byte: a span ends with
            // a backtick, so a run cannot begin before the span and end inside it,
            // and a run after the closing fence starts outside the span. The
            // parser's own spans are not enough: MkDocs container bodies are
            // supplemented in `code_spans()`, and a reader without math finds
            // spans that rumdl's math reading hides.
            if ctx.is_in_obsidian_comment(whitespace_start) || ctx.is_code_span_text_byte(whitespace_start) {
                continue;
            }
            if ctx.overlaps_mdx_inline_code(whitespace_start, whitespace_end)
                || (ctx.flavor.supports_jsx()
                    && (ctx.is_in_html_tag(whitespace_start) || ctx.is_in_jsx_component_tag(whitespace_start)))
                || ctx.is_in_jinja_string(whitespace_start)
                || ctx.is_in_shortcode(whitespace_start)
            {
                continue;
            }

            let use_backslash = to_backslash
                && parsed
                    .as_ref()
                    .is_some_and(|breaks| trailing_ascii_spaces >= 2 && breaks.hard_starts.contains(&whitespace_start));
            // Whitespace in raw markup, math, and titles can be content.
            // A parsed hard or soft break in a label is separate from its title.
            if !use_backslash
                && (ctx.is_in_link_title(whitespace_start)
                    || parsed.as_ref().or_else(|| literals.as_ref()).is_some_and(|breaks| {
                        breaks.literal_regions.contains(whitespace_start)
                            && !breaks.soft_starts.contains(&whitespace_end)
                            && !breaks.hard_starts.contains(&whitespace_start)
                    }))
            {
                continue;
            }

            if trimmed_len == 0 {
                let prev_line = line_num.checked_sub(1).map(|i| lines[i]);
                if self.config.list_item_empty_lines && Self::is_empty_list_item_line(line, prev_line) {
                    continue;
                }

                warnings.push(LintWarning {
                    rule_name: Some(self.name().to_string()),
                    line: line_num + 1,
                    column: 1,
                    end_line: line_num + 1,
                    end_column: line.len() + 1,
                    message: "Empty line has trailing spaces".to_string(),
                    severity: Severity::Warning,
                    fix: Some(Fix::new(whitespace_start..whitespace_end, String::new())),
                });
                continue;
            }

            // Check if it's a valid line break (only ASCII spaces count for br_spaces).
            // The br_spaces exception applies when the trailing whitespace produces a `<br>`;
            // a br_spaces below 2 turns the exception off, so nothing matches it.
            // In non-strict mode we accept br_spaces anywhere that isn't the literal final
            // line of the document. In strict mode (markdownlint parity) we additionally
            // require the line to be a non-last line of a paragraph: structural lines
            // (headings, fences, setext underlines, horizontal rules, ...) and last lines
            // of paragraphs (single-line paragraphs, lines before blanks, list-item ends,
            // ...) all get flagged because the `<br>` they would emit is unobservable.
            let is_truly_last_line = line_num == lines.len() - 1 && !content.ends_with('\n');
            let matches_br_spaces = self.config.br_spaces.line_break() == Some(trailing_ascii_spaces);
            if !to_backslash && !is_truly_last_line && matches_br_spaces {
                let allow = if self.config.strict {
                    br_produces_useful_break(ctx, line_num)
                } else {
                    true
                };
                if allow {
                    continue;
                }
            }

            // Check if this is an empty blockquote line ("> " or ">> " etc)
            // These are allowed by MD028 to have a single trailing ASCII space
            let trimmed = if line_is_ascii {
                &line[..trimmed_len]
            } else {
                line.trim_end_matches(Self::is_trailing_char)
            };
            let is_empty_blockquote_with_space = trimmed.chars().all(|c| c == '>' || c == ' ' || c == '\t')
                && trimmed.contains('>')
                && trailing_all_whitespace == 1;

            if is_empty_blockquote_with_space {
                continue; // Allow single trailing ASCII space for empty blockquote lines
            }
            // Calculate precise character range for all trailing whitespace
            let (start_line, start_col, end_line, end_col) = if line_is_ascii {
                Self::calculate_trailing_range_ascii(line_num + 1, line.len(), trimmed.len())
            } else {
                calculate_trailing_range(line_num + 1, line, trimmed.len())
            };
            let fix_range = whitespace_start..whitespace_end;
            // Exposing a literal backslash can create a hard break or
            // consume the backslash before an existing space break.
            let odd_backslashes = is_backslash_escaped(line, trimmed_len)
                && !ctx.lines[line_num].in_code_block
                && (use_backslash
                    || lines
                        .get(line_num + 1)
                        .is_some_and(|next| !next.trim_matches(Self::is_trailing_char).is_empty())
                        && (!Self::supports_backslash(ctx.flavor) || continuations.contains(&(line_num + 1))));
            let changes_reference = use_backslash
                && parsed
                    .as_ref()
                    .is_some_and(|breaks| breaks.reference_labels.contains(whitespace_start));
            let (message, fix) = if changes_reference {
                (
                    "A backslash hard break would change the reference label".to_string(),
                    None,
                )
            } else if use_backslash {
                // Pair a trailing literal backslash before adding the break.
                let replacement = if odd_backslashes { "\\\\" } else { "\\" };
                (
                    "Use a backslash for this hard line break".to_string(),
                    Some(Fix::new(fix_range, replacement.to_string())),
                )
            } else {
                let message = if trailing_all_whitespace == 1 {
                    "Trailing space found".to_string()
                } else {
                    format!("{trailing_all_whitespace} trailing spaces found")
                };
                // Trimming after an odd run can introduce a hard break.
                let fix = (!odd_backslashes).then(|| Fix::new(fix_range, String::new()));
                (message, fix)
            };

            warnings.push(LintWarning {
                rule_name: Some(self.name().to_string()),
                line: start_line,
                column: start_col,
                end_line,
                end_column: end_col,
                message,
                severity: Severity::Warning,
                fix,
            });
        }

        if let Some(breaks) = &parsed
            && !warnings.is_empty()
        {
            Self::guard_break_fixes(ctx, breaks, &mut warnings);
        }
        Ok(warnings)
    }

    fn fixes_from_diagnostics(&self) -> bool {
        true
    }

    fn fix(&self, ctx: &crate::lint_context::LintContext) -> Result<String, LintError> {
        if self.should_skip(ctx) {
            return Ok(ctx.content.to_string());
        }
        let warnings = self.check(ctx)?;
        if warnings.is_empty() {
            return Ok(ctx.content.to_string());
        }
        let warnings =
            crate::utils::fix_utils::filter_warnings_by_inline_config(warnings, ctx.inline_config(), self.name());
        crate::utils::fix_utils::apply_warning_fixes(ctx.content, &warnings).map_err(LintError::InvalidInput)
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn should_skip(&self, ctx: &crate::lint_context::LintContext) -> bool {
        // Other modes can report backslash breaks even without trailing spaces.
        ctx.content.is_empty()
            || (self.config.hard_break_style == HardBreakStyle::Preserve && !ctx.has_trailing_space())
    }

    fn category(&self) -> RuleCategory {
        RuleCategory::Whitespace
    }

    crate::impl_rule_config_methods!(MD009Config);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lint_context::LintContext;
    use crate::rule::Rule;

    thread_local! {
        pub(super) static BREAK_PARSES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    #[test]
    fn only_preserve_skips_documents_without_space_endings() {
        let rule = MD009TrailingSpaces::default();
        for source in ["text ", "text \nnext", "text \r\nnext", "text\t \r\n"] {
            let ctx = LintContext::new(source, MarkdownFlavor::Standard, None);
            assert!(!rule.should_skip(&ctx), "{source:?}");
        }
        let ctx = LintContext::new("text\\\nnext\t\n", MarkdownFlavor::Standard, None);
        assert!(rule.should_skip(&ctx));
        for hard_break_style in [HardBreakStyle::Backslash, HardBreakStyle::Consistent] {
            let configured = MD009TrailingSpaces::from_config_struct(MD009Config {
                hard_break_style,
                ..Default::default()
            });
            assert!(!configured.should_skip(&ctx));
        }
    }

    #[test]
    fn preserve_reuses_single_line_links_and_checks_multiline_literals() {
        let rule = MD009TrailingSpaces::default();
        for (source, parses) in [
            ("[text](url) and ![alt](image.png) \n", 0),
            ("> [text](url) \n", 0),
            ("[text](url \"a \nb\")\n\nProse. \n", 1),
            ("![alt](url \"a \nb\")\n\nProse. \n", 1),
            ("<span title=\"a \nb\">ok</span>\n\nProse. \n", 1),
            ("[id]: /url \"a \nb\"\n\nProse. \n", 1),
            ("[text](url) and $x$ \n", 1),
        ] {
            let ctx = LintContext::new(source, MarkdownFlavor::Standard, None);
            BREAK_PARSES.set(0);
            let warnings = rule.check(&ctx).unwrap();
            assert_eq!(warnings.len(), 1, "{source:?}");
            assert_eq!(warnings[0].line, source.lines().count(), "{source:?}");
            assert_eq!(BREAK_PARSES.get(), parses, "{source:?}");
        }
    }

    #[test]
    fn test_mdx_module_trailing_spaces_preserve_template_string_values() {
        for strict in [false, true] {
            let rule = MD009TrailingSpaces::new(0, strict);
            let source = "export const value = `left   \n   \nright`\n\nVisible prose   \n";
            let expected = "export const value = `left   \n   \nright`\n\nVisible prose\n";
            let ctx = LintContext::new(source, crate::config::MarkdownFlavor::MDX, None);
            assert_eq!(rule.check(&ctx).unwrap().len(), 1);
            assert_eq!(rule.fix(&ctx).unwrap(), expected);
        }
    }

    #[test]
    fn test_mdx_expression_trailing_spaces_preserve_values() {
        for strict in [false, true] {
            let rule = MD009TrailingSpaces::new(0, strict);
            for expression in ["{`left   \n   \nright`}", "{/* c */ `内容\u{2000}\nvalue`}"] {
                let source = format!("export const unused = 1\n\n{expression}   \n");
                let expected = format!("export const unused = 1\n\n{expression}\n");
                let ctx = LintContext::new(&source, crate::config::MarkdownFlavor::MDX, None);
                assert_eq!(
                    rule.check(&ctx).unwrap().len(),
                    1,
                    "only prose whitespace is lintable: {source}"
                );
                assert_eq!(rule.fix(&ctx).unwrap(), expected);
            }
        }
    }

    #[test]
    fn test_mdx_attribute_trailing_spaces_preserve_string_data() {
        for strict in [false, true] {
            let rule = MD009TrailingSpaces::new(0, strict);
            let source = "Before <span title={`left   \nright`}>text</span> after   \n";
            let expected = "Before <span title={`left   \nright`}>text</span> after\n";
            let ctx = LintContext::new(source, crate::config::MarkdownFlavor::MDX, None);
            assert_eq!(rule.check(&ctx).unwrap().len(), 1);
            assert_eq!(rule.fix(&ctx).unwrap(), expected);
        }
    }

    #[test]
    fn test_jinja_quoted_trailing_spaces_preserve_string_data() {
        for strict in [false, true] {
            let rule = MD009TrailingSpaces::new(0, strict);
            let source = "Before {{ 'left   \n   \nright' }} after   \n";
            let expected = "Before {{ 'left   \n   \nright' }} after\n";
            let ctx = LintContext::new(source, crate::config::MarkdownFlavor::Standard, None);
            assert_eq!(rule.check(&ctx).unwrap().len(), 1);
            assert_eq!(rule.fix(&ctx).unwrap(), expected);
        }
    }

    #[test]
    fn test_hugo_raw_argument_trailing_spaces_preserve_values() {
        for strict in [false, true] {
            let rule = MD009TrailingSpaces::new(0, strict);
            let source = "Before {{< note title=`left   \n   \nright` >}} after   \n";
            let expected = "Before {{< note title=`left   \n   \nright` >}} after\n";
            let ctx = LintContext::new(source, crate::config::MarkdownFlavor::Hugo, None);
            assert_eq!(rule.check(&ctx).unwrap().len(), 1);
            assert_eq!(rule.fix(&ctx).unwrap(), expected);
        }
    }

    #[test]
    fn test_no_trailing_spaces() {
        let rule = MD009TrailingSpaces::default();
        let content = "This is a line\nAnother line\nNo trailing spaces";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(result.is_empty());
    }

    #[test]
    fn test_basic_trailing_spaces() {
        let rule = MD009TrailingSpaces::default();
        let content = "Line with spaces   \nAnother line  \nClean line";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        // Default br_spaces=2, so line with 2 spaces is OK
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].line, 1);
        assert_eq!(result[0].message, "3 trailing spaces found");
    }

    #[test]
    fn test_md009_front_matter() {
        let rule = MD009TrailingSpaces::default();
        let content = "---\ntitle: Test   \n---\nBody   ";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        // Should only flag the one in the body (line 4), not the one in front-matter (line 2)
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].line, 4);
    }

    #[test]
    fn test_fix_basic_trailing_spaces() {
        let rule = MD009TrailingSpaces::default();
        let content = "Line with spaces   \nAnother line  \nClean line";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let fixed = rule.fix(&ctx).unwrap();
        // Line 1: 3 spaces -> removed (doesn't match br_spaces=2)
        // Line 2: 2 spaces -> kept (matches br_spaces=2)
        // Line 3: no spaces -> unchanged
        assert_eq!(fixed, "Line with spaces\nAnother line  \nClean line");
    }

    #[test]
    fn test_strict_mode() {
        let rule = MD009TrailingSpaces::new(2, true);
        // Strict mode keeps the br_spaces exception only on non-last paragraph lines:
        //   - line 1 ("Line with spaces  ") has paragraph continuation on line 2 -> allowed
        //   - line 2 ("Code block:  ") is followed by a code fence (non-paragraph next)
        //     so its `<br>` is wasted -> flagged
        //   - lines 3 and 5 are fence boundaries (non-paragraph) -> flagged
        //   - line 4 is inside the code block; rumdl's strict mode is intentionally
        //     more thorough than markdownlint and flags trailing whitespace there too
        let content = "Line with spaces  \nCode block:  \n```  \nCode with spaces  \n```  ";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        let lines_flagged: Vec<usize> = result.iter().map(|w| w.line).collect();
        assert_eq!(lines_flagged, vec![2, 3, 4, 5], "got: {result:?}");

        let fixed = rule.fix(&ctx).unwrap();
        assert_eq!(fixed, "Line with spaces  \nCode block:\n```\nCode with spaces\n```");
    }

    #[test]
    fn test_strict_mode_allows_br_spaces_on_paragraph_lines() {
        // markdownlint parity: when `strict = true`, the br_spaces (2-space) line break
        // is still allowed on paragraph-context lines because the trailing spaces
        // produce a real <br>. Strict only flags trailing spaces on lines that can't
        // produce a useful line break (headings, code blocks, last line, etc.).
        //
        // Reproduction from issue #593: blockquote prose with a 2-space line break.
        let rule = MD009TrailingSpaces::new(2, true);
        let content = "> Note:  \n> This is in a new line due to 2 spaces behind \"Note:\".\n";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "strict mode should allow br_spaces on paragraph-context lines, got: {result:?}"
        );

        // The fix() must not strip those spaces either, since the rule didn't flag them.
        let fixed = rule.fix(&ctx).unwrap();
        assert_eq!(fixed, content);
    }

    #[test]
    fn test_strict_mode_flags_br_spaces_on_heading() {
        // Headings don't produce a <br> from trailing spaces, so strict mode flags them.
        let rule = MD009TrailingSpaces::new(2, true);
        let content = "# Heading  \nFollow-up paragraph.\n";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert_eq!(result.len(), 1, "strict should flag heading br_spaces, got: {result:?}");
        assert_eq!(result[0].line, 1);
    }

    #[test]
    fn test_strict_mode_flags_br_spaces_on_last_paragraph_line() {
        // markdownlint parity: a `<br>` from trailing spaces on the last line of a
        // paragraph is unobservable (the paragraph already ends at the next blank
        // line), so strict mode flags it.
        let rule = MD009TrailingSpaces::new(2, true);
        let content = "Paragraph  \n\nNext paragraph.\n";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert_eq!(
            result.iter().map(|w| w.line).collect::<Vec<_>>(),
            vec![1],
            "strict should flag br_spaces on a single-line paragraph, got: {result:?}"
        );
    }

    #[test]
    fn test_strict_mode_flags_br_spaces_between_list_items() {
        // markdownlint parity: each top-level list item is its own paragraph block.
        // Trailing br_spaces on item 1 don't bridge into item 2; strict flags them.
        let rule = MD009TrailingSpaces::new(2, true);
        let content = "- item 1  \n- item 2\n";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert_eq!(
            result.iter().map(|w| w.line).collect::<Vec<_>>(),
            vec![1],
            "strict should flag br_spaces at the end of a list item, got: {result:?}"
        );
    }

    #[test]
    fn test_strict_mode_allows_br_spaces_in_list_item_continuation() {
        // markdownlint parity: a list item with a continuation line is a single
        // paragraph; a trailing 2-space line break inside it is meaningful.
        let rule = MD009TrailingSpaces::new(2, true);
        let content = "- first line  \n  second line of same item\n";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "strict should allow br_spaces between a list item and its continuation, got: {result:?}"
        );
    }

    #[test]
    fn test_strict_mode_flags_br_spaces_before_heading() {
        // markdownlint parity: an ATX heading interrupts the paragraph above it,
        // so the line before it is a paragraph end — strict flags trailing br_spaces.
        let rule = MD009TrailingSpaces::new(2, true);
        let content = "Paragraph  \n# Heading\n";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert_eq!(
            result.iter().map(|w| w.line).collect::<Vec<_>>(),
            vec![1],
            "strict should flag br_spaces on the line before a heading, got: {result:?}"
        );
    }

    #[test]
    fn test_strict_mode_flags_br_spaces_on_setext_heading_text() {
        // Setext heading text line is a heading, not a paragraph, so trailing spaces
        // on it can't produce a <br>. Strict mode flags it.
        let rule = MD009TrailingSpaces::new(2, true);
        let content = "Setext heading  \n===\n\nFollow-up paragraph.\n";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert_eq!(
            result.iter().map(|w| w.line).collect::<Vec<_>>(),
            vec![1],
            "strict should flag setext heading text trailing spaces, got: {result:?}"
        );
    }

    #[test]
    fn test_strict_mode_flags_br_spaces_on_setext_underline() {
        // The setext underline is part of the heading block, not a paragraph.
        // rumdl marks `heading` only on the text line; the underline is detected by
        // looking back. Strict mode flags trailing spaces on it.
        let rule = MD009TrailingSpaces::new(2, true);
        let content = "Setext heading\n===  \n\nFollow-up paragraph.\n";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert_eq!(
            result.iter().map(|w| w.line).collect::<Vec<_>>(),
            vec![2],
            "strict should flag setext underline trailing spaces, got: {result:?}"
        );
    }

    #[test]
    fn test_strict_mode_flags_br_spaces_in_indented_code_block() {
        // Indented code blocks aren't paragraphs. rumdl's strict mode is intentionally
        // stricter than markdownlint here (markdownlint excludes code blocks entirely
        // unless `code_blocks: true`); we surface the trailing whitespace as a warning.
        let rule = MD009TrailingSpaces::new(2, true);
        let content = "Paragraph above.\n\n    code line  \n    another code  \n\nParagraph below.\n";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert_eq!(
            result.iter().map(|w| w.line).collect::<Vec<_>>(),
            vec![3, 4],
            "strict should flag indented code block trailing spaces, got: {result:?}"
        );
    }

    #[test]
    fn test_strict_mode_allows_br_spaces_in_table_row() {
        // GFM table rows close with `|`; the trailing whitespace before that pipe is
        // inside the cell, not at the line end. This test guards against future
        // refactors mistakenly treating table rows as a special non-paragraph context
        // when there is in fact no end-of-line whitespace on the row.
        let rule = MD009TrailingSpaces::new(2, true);
        let content = "| col |\n| --- |\n| cell  |\n\nParagraph.\n";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "rows that don't actually have trailing whitespace shouldn't trigger MD009, got: {result:?}"
        );
    }

    #[test]
    fn test_non_strict_mode_with_code_blocks() {
        let rule = MD009TrailingSpaces::new(2, false);
        let content = "Line with spaces  \n```\nCode with spaces  \n```\nOutside code  ";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        // In non-strict mode, code blocks are not checked
        // Line 1 has 2 spaces (= br_spaces), so it's OK
        // Line 5 is last line without newline, so trailing spaces are flagged
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].line, 5);
    }

    #[test]
    fn test_br_spaces_preservation() {
        let rule = MD009TrailingSpaces::new(2, false);
        let content = "Line with two spaces  \nLine with three spaces   \nLine with one space ";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        // br_spaces=2, so lines with exactly 2 spaces are OK
        // Line 2 has 3 spaces (should be removed, not normalized)
        // Line 3 has 1 space and is last line without newline (will be removed)
        assert_eq!(result.len(), 2);
        assert_eq!(result[0].line, 2);
        assert_eq!(result[1].line, 3);

        let fixed = rule.fix(&ctx).unwrap();
        // Line 1: keeps 2 spaces (exact match with br_spaces)
        // Line 2: removes all 3 spaces (doesn't match br_spaces)
        // Line 3: last line without newline, spaces removed
        assert_eq!(
            fixed,
            "Line with two spaces  \nLine with three spaces\nLine with one space"
        );
    }

    #[test]
    fn test_empty_lines_with_spaces() {
        let rule = MD009TrailingSpaces::default();
        let content = "Normal line\n   \n  \nAnother line";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert_eq!(result.len(), 2);
        assert_eq!(result[0].message, "Empty line has trailing spaces");
        assert_eq!(result[1].message, "Empty line has trailing spaces");

        let fixed = rule.fix(&ctx).unwrap();
        assert_eq!(fixed, "Normal line\n\n\nAnother line");
    }

    #[test]
    fn test_empty_blockquote_lines() {
        let rule = MD009TrailingSpaces::default();
        let content = "> Quote\n>   \n> More quote";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].line, 2);
        assert_eq!(result[0].message, "3 trailing spaces found");

        let fixed = rule.fix(&ctx).unwrap();
        assert_eq!(fixed, "> Quote\n>\n> More quote"); // All trailing spaces removed
    }

    #[test]
    fn test_last_line_handling() {
        let rule = MD009TrailingSpaces::new(2, false);

        // Content without final newline
        let content = "First line  \nLast line  ";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        // Last line without newline should have trailing spaces removed
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].line, 2);

        let fixed = rule.fix(&ctx).unwrap();
        assert_eq!(fixed, "First line  \nLast line");

        // Content with final newline
        let content_with_newline = "First line  \nLast line  \n";
        let ctx = LintContext::new(content_with_newline, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        // Both lines should preserve br_spaces
        assert!(result.is_empty());
    }

    #[test]
    fn test_single_trailing_space() {
        let rule = MD009TrailingSpaces::new(2, false);
        let content = "Line with one space ";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].message, "Trailing space found");
    }

    #[test]
    fn test_tabs_not_spaces() {
        let rule = MD009TrailingSpaces::default();
        let content = "Line with tab\t\nLine with spaces  ";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        // Only spaces are checked, not tabs
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].line, 2);
    }

    #[test]
    fn test_mixed_content() {
        let rule = MD009TrailingSpaces::new(2, false);
        // Construct content with actual trailing spaces using string concatenation
        let mut content = String::new();
        content.push_str("# Heading");
        content.push_str("   "); // Add 3 trailing spaces (more than br_spaces=2)
        content.push('\n');
        content.push_str("Normal paragraph\n> Blockquote\n>\n```\nCode block\n```\n- List item\n");

        let ctx = LintContext::new(&content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        // Should flag the line with trailing spaces
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].line, 1);
        assert!(result[0].message.contains("trailing spaces"));
    }

    #[test]
    fn test_column_positions() {
        let rule = MD009TrailingSpaces::default();
        let content = "Text   ";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].column, 5); // After "Text"
        assert_eq!(result[0].end_column, 8); // After all spaces
    }

    #[test]
    fn test_default_config() {
        let rule = MD009TrailingSpaces::default();
        let config = rule.default_config_section();
        assert!(config.is_some());
        let (name, _value) = config.unwrap();
        assert_eq!(name, "MD009");
    }

    #[test]
    fn test_from_config() {
        let mut config = crate::config::Config::default();
        let mut rule_config = crate::config::RuleConfig::default();
        rule_config
            .values
            .insert("br_spaces".to_string(), toml::Value::Integer(3));
        rule_config
            .values
            .insert("strict".to_string(), toml::Value::Boolean(true));
        config.rules.insert("MD009".to_string(), rule_config);

        let rule = MD009TrailingSpaces::from_config(&config);
        let content = "Line   ";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert_eq!(result.len(), 1);

        // In strict mode, should remove all spaces
        let fixed = rule.fix(&ctx).unwrap();
        assert_eq!(fixed, "Line");
    }

    #[test]
    fn test_from_config_hard_break_style_snake_case() {
        let mut config = crate::config::Config::default();
        let mut rule_config = crate::config::RuleConfig::default();
        rule_config.values.insert(
            "hard_break_style".to_string(),
            toml::Value::String("backslash".to_string()),
        );
        config.rules.insert("MD009".to_string(), rule_config);

        let rule = MD009TrailingSpaces::from_config(&config);
        let ctx = LintContext::new("text  \nnext\n", MarkdownFlavor::Standard, None);
        let warnings = rule.check(&ctx).unwrap();
        assert!(
            warnings
                .iter()
                .any(|w| w.message == "Use a backslash for this hard line break"),
            "expected a backslash hard-break warning, got {warnings:?}"
        );
    }

    #[test]
    fn test_list_item_empty_lines() {
        // Create rule with list_item_empty_lines enabled
        let config = MD009Config {
            list_item_empty_lines: true,
            ..Default::default()
        };
        let rule = MD009TrailingSpaces::from_config_struct(config);

        // Test unordered list with empty line
        let content = "- First item\n  \n- Second item";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        // Should not flag the empty line with spaces after list item
        assert!(result.is_empty());

        // Test ordered list with empty line
        let content = "1. First item\n  \n2. Second item";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(result.is_empty());

        // Test that non-list empty lines are still flagged
        let content = "Normal paragraph\n  \nAnother paragraph";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].line, 2);
    }

    #[test]
    fn test_list_item_empty_lines_disabled() {
        // Default config has list_item_empty_lines disabled
        let rule = MD009TrailingSpaces::default();

        let content = "- First item\n  \n- Second item";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        // Should flag the empty line with spaces
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].line, 2);
    }

    #[test]
    fn test_performance_large_document() {
        let rule = MD009TrailingSpaces::default();
        let mut content = String::new();
        for i in 0..1000 {
            content.push_str(&format!("Line {i} with spaces  \n"));
        }
        let ctx = LintContext::new(&content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        // Default br_spaces=2, so all lines with 2 spaces are OK
        assert_eq!(result.len(), 0);
    }

    #[test]
    fn test_preserve_content_after_fix() {
        let rule = MD009TrailingSpaces::new(2, false);
        let content = "**Bold** text  \n*Italic* text  \n[Link](url)  ";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let fixed = rule.fix(&ctx).unwrap();
        assert_eq!(fixed, "**Bold** text  \n*Italic* text  \n[Link](url)");
    }

    #[test]
    fn test_nested_blockquotes() {
        let rule = MD009TrailingSpaces::default();
        let content = "> > Nested  \n> >   \n> Normal  ";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        // Line 2 has empty blockquote with 3 spaces, line 3 is last line without newline
        assert_eq!(result.len(), 2);
        assert_eq!(result[0].line, 2);
        assert_eq!(result[1].line, 3);

        let fixed = rule.fix(&ctx).unwrap();
        // Line 1: Keeps 2 spaces (exact match with br_spaces)
        // Line 2: Empty blockquote with 3 spaces -> removes all (doesn't match br_spaces)
        // Line 3: Last line without newline -> removes all spaces
        assert_eq!(fixed, "> > Nested  \n> >\n> Normal");
    }

    #[test]
    fn test_normalized_line_endings() {
        let rule = MD009TrailingSpaces::default();
        // In production, content is normalized to LF at I/O boundary
        let content = "Line with spaces  \nAnother line  ";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        // Line 1 has 2 spaces (= br_spaces) so it's OK
        // Line 2 is last line without newline, so it's flagged
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].line, 2);
    }

    #[test]
    fn test_issue_80_no_space_normalization() {
        // Test for GitHub issue #80 - MD009 should not add spaces when removing trailing spaces
        let rule = MD009TrailingSpaces::new(2, false); // br_spaces=2

        // Test that 1 trailing space is removed, not normalized to 2
        let content = "Line with one space \nNext line";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].line, 1);
        assert_eq!(result[0].message, "Trailing space found");

        let fixed = rule.fix(&ctx).unwrap();
        assert_eq!(fixed, "Line with one space\nNext line");

        // Test that 3 trailing spaces are removed, not normalized to 2
        let content = "Line with three spaces   \nNext line";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].line, 1);
        assert_eq!(result[0].message, "3 trailing spaces found");

        let fixed = rule.fix(&ctx).unwrap();
        assert_eq!(fixed, "Line with three spaces\nNext line");

        // Test that exactly 2 trailing spaces are preserved
        let content = "Line with two spaces  \nNext line";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert_eq!(result.len(), 0); // Should not flag lines with exact br_spaces

        let fixed = rule.fix(&ctx).unwrap();
        assert_eq!(fixed, "Line with two spaces  \nNext line");
    }

    #[test]
    fn test_unicode_whitespace_idempotent_fix() {
        // Only the ASCII space after the U+2000 is trailing whitespace. The U+2000
        // is text, so it stays and the fix reaches its fixed point in one pass.
        let rule = MD009TrailingSpaces::default(); // br_spaces=2

        let content = "> 0\u{2000} ";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert_eq!(result.len(), 1, "The ASCII space after the Unicode space is trailing");

        let fixed = rule.fix(&ctx).unwrap();
        assert_eq!(fixed, "> 0\u{2000}", "Only the ASCII space is removed");

        let ctx2 = LintContext::new(&fixed, crate::config::MarkdownFlavor::Standard, None);
        let fixed2 = rule.fix(&ctx2).unwrap();
        assert_eq!(fixed, fixed2, "Fix must be idempotent");
    }

    #[test]
    fn test_unicode_whitespace_is_text_not_trailing_whitespace() {
        // CommonMark trims only spaces and tabs at the end of a line, so every other
        // Unicode space is content: reporting or removing it changes the document.
        for strict in [false, true] {
            let rule = MD009TrailingSpaces::new(2, strict);
            for ws in ['\u{a0}', '\u{2000}', '\u{2001}', '\u{2003}', '\u{3000}'] {
                for content in [
                    format!("text{ws}\n"),
                    format!("text{ws}\t\n"),
                    format!("# head{ws}\n"),
                    format!("> quote{ws}\n"),
                    format!("- item{ws}\nnext\n"),
                    format!("a\n{ws}\nb\n"),
                    format!("{ws}\n"),
                ] {
                    let ctx = LintContext::new(&content, crate::config::MarkdownFlavor::Standard, None);
                    assert!(
                        rule.check(&ctx).unwrap().is_empty(),
                        "strict={strict}: flagged text {content:?}"
                    );
                    assert_eq!(rule.fix(&ctx).unwrap(), content);
                }
            }
        }
    }

    #[test]
    fn test_ascii_space_after_unicode_whitespace_is_still_trailing() {
        let rule = MD009TrailingSpaces::default();
        // The Unicode space stays, the ASCII run after it is removed. The run
        // of 2 would be a hard break, so use 3 to make the fix observable.
        for (content, expected) in [
            ("text\u{2000}   \n", "text\u{2000}\n"),
            ("text\u{a0}\t \n", "text\u{a0}\n"),
            ("text\u{3000}\t   \n", "text\u{3000}\n"),
        ] {
            let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
            assert_eq!(rule.check(&ctx).unwrap().len(), 1, "{content:?}");
            let fixed = rule.fix(&ctx).unwrap();
            assert_eq!(fixed, expected);
            let ctx2 = LintContext::new(&fixed, crate::config::MarkdownFlavor::Standard, None);
            assert_eq!(rule.fix(&ctx2).unwrap(), fixed, "idempotent: {content:?}");
        }
    }

    /// Helper: after fix(), run check() on the result and assert zero violations remain.
    fn assert_fix_roundtrip(rule: &MD009TrailingSpaces, content: &str) {
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let fixed = rule.fix(&ctx).unwrap();
        let ctx2 = LintContext::new(&fixed, crate::config::MarkdownFlavor::Standard, None);
        let remaining = rule.check(&ctx2).unwrap();
        assert!(
            remaining.is_empty(),
            "After fix(), check() should find 0 violations.\nOriginal: {content:?}\nFixed: {fixed:?}\nRemaining: {remaining:?}"
        );
    }

    #[test]
    fn test_roundtrip_basic_trailing_spaces() {
        let rule = MD009TrailingSpaces::default();
        assert_fix_roundtrip(&rule, "Line with spaces   \nAnother line  \nClean line");
    }

    #[test]
    fn test_roundtrip_strict_mode() {
        let rule = MD009TrailingSpaces::new(2, true);
        assert_fix_roundtrip(
            &rule,
            "Line with spaces  \nCode block:  \n```  \nCode with spaces  \n```  ",
        );
    }

    #[test]
    fn test_roundtrip_empty_lines() {
        let rule = MD009TrailingSpaces::default();
        assert_fix_roundtrip(&rule, "Normal line\n   \n  \nAnother line");
    }

    #[test]
    fn test_roundtrip_br_spaces_preservation() {
        let rule = MD009TrailingSpaces::new(2, false);
        assert_fix_roundtrip(
            &rule,
            "Line with two spaces  \nLine with three spaces   \nLine with one space ",
        );
    }

    #[test]
    fn test_roundtrip_last_line_no_newline() {
        let rule = MD009TrailingSpaces::new(2, false);
        assert_fix_roundtrip(&rule, "First line  \nLast line  ");
    }

    #[test]
    fn test_roundtrip_last_line_with_newline() {
        let rule = MD009TrailingSpaces::new(2, false);
        assert_fix_roundtrip(&rule, "First line  \nLast line  \n");
    }

    #[test]
    fn test_roundtrip_unicode_whitespace() {
        let rule = MD009TrailingSpaces::default();
        assert_fix_roundtrip(&rule, "> 0\u{2000} ");
        assert_fix_roundtrip(&rule, "text\u{2000}\n");
        assert_fix_roundtrip(&rule, "text\u{3000}\n");
        assert_fix_roundtrip(&rule, "text\u{2000}   \n");
    }

    #[test]
    fn test_roundtrip_code_blocks_non_strict() {
        let rule = MD009TrailingSpaces::new(2, false);
        assert_fix_roundtrip(
            &rule,
            "Line with spaces  \n```\nCode with spaces  \n```\nOutside code  ",
        );
    }

    #[test]
    fn test_roundtrip_blockquotes() {
        let rule = MD009TrailingSpaces::default();
        assert_fix_roundtrip(&rule, "> Quote\n>   \n> More quote");
        assert_fix_roundtrip(&rule, "> > Nested  \n> >   \n> Normal  ");
    }

    #[test]
    fn test_roundtrip_list_item_empty_lines() {
        let config = MD009Config {
            list_item_empty_lines: true,
            ..Default::default()
        };
        let rule = MD009TrailingSpaces::from_config_struct(config);
        assert_fix_roundtrip(&rule, "- First item\n  \n- Second item");
        assert_fix_roundtrip(&rule, "Normal paragraph\n  \nAnother paragraph");
    }

    #[test]
    fn test_roundtrip_complex_document() {
        let rule = MD009TrailingSpaces::default();
        assert_fix_roundtrip(
            &rule,
            "# Title   \n\nParagraph  \n\n- List   \n  - Nested  \n\n```\ncode   \n```\n\n> Quote   \n>    \n\nEnd  ",
        );
    }

    #[test]
    fn test_roundtrip_multibyte() {
        let rule = MD009TrailingSpaces::new(2, true);
        assert_fix_roundtrip(&rule, "- 1€ expenses \n");
        assert_fix_roundtrip(&rule, "€100 + €50 = €150   \n");
        assert_fix_roundtrip(&rule, "Hello 你好世界   \n");
        assert_fix_roundtrip(&rule, "Party 🎉🎉🎉   \n");
        assert_fix_roundtrip(&rule, "안녕하세요   \n");
    }

    #[test]
    fn preserve_keeps_whitespace_inside_titles_and_raw_html() {
        for strict in [false, true] {
            let rule = MD009TrailingSpaces::new(2, strict);
            for literal in [
                "a <a title=\"a \nb\">text</a>",
                "<span title=\"a\nb \nc\">text</span>",
                "[foo](/url \"x \ny\")",
                "![alt](/url \"x \ny\")",
                "[foo]: /url \"x \ny\"\n\n[foo]",
                "<pre>\ncode \n</pre>",
                "<script>\nvar x = `a \nb`\n</script>",
                "b $5 <a title=\"a$x\ny \nz\">link</a>",
                "b $5 [t](/u \"a$x\ny \nz\")",
            ] {
                let source = format!("{literal}\n\nProse \n");
                let ctx = LintContext::new(&source, MarkdownFlavor::Standard, None);
                let warnings = rule.check(&ctx).unwrap();
                assert_eq!(warnings.len(), 1, "{source:?} {warnings:?}");
                assert_eq!(rule.fix(&ctx).unwrap(), format!("{literal}\n\nProse\n"));
            }
            for (source, expected) in [
                ("[a \nb](/url \"t\") \n", "[a\nb](/url \"t\")\n"),
                ("[a   \nb](/url \"t\")\n", "[a\nb](/url \"t\")\n"),
                ("<a href='url'>text</a> \n", "<a href='url'>text</a>\n"),
            ] {
                let ctx = LintContext::new(source, MarkdownFlavor::Standard, None);
                assert_eq!(rule.fix(&ctx).unwrap(), expected);
            }
        }
    }

    #[test]
    fn preserve_does_not_create_a_break_by_exposing_a_backslash() {
        for strict in [false, true] {
            let rule = MD009TrailingSpaces::new(2, strict);
            for suffix in ["\\ ", "\\\t ", "\\\\\\ ", "\\   "] {
                let source = format!("text{suffix}\nmore \n");
                let ctx = LintContext::new(&source, MarkdownFlavor::Standard, None);
                let warnings = rule.check(&ctx).unwrap();
                assert_eq!(warnings.len(), 2);
                assert!(warnings[0].fix.is_none(), "{source:?}");
                assert_eq!(rule.fix(&ctx).unwrap(), format!("text{suffix}\nmore\n"));
            }
            for (source, expected) in [
                ("text\\\\ \nmore\n", "text\\\\\nmore\n"),
                ("text\\ \n", "text\\\n"),
                ("text\\ \n\nmore\n", "text\\\n\nmore\n"),
            ] {
                let ctx = LintContext::new(source, MarkdownFlavor::Standard, None);
                assert_eq!(rule.fix(&ctx).unwrap(), expected);
            }
        }
    }

    #[test]
    fn an_exact_break_after_a_tab_is_independent_of_the_text_before_it() {
        for word in ["a", "🌍"] {
            let source = format!("{word}\t  \nb\n");
            let ctx = LintContext::new(&source, MarkdownFlavor::Standard, None);
            for strict in [false, true] {
                let rule = MD009TrailingSpaces::new(2, strict);
                assert!(rule.check(&ctx).unwrap().is_empty(), "{source:?}");
                assert_eq!(rule.fix(&ctx).unwrap(), source);
            }
        }
    }

    #[test]
    fn one_fix_removes_the_entire_mixed_run() {
        let rule = MD009TrailingSpaces::default();
        for word in ["a", "🌍"] {
            for run in ["\t ", "  \t ", "\t\t "] {
                let source = format!("{word}{run}\r\nb\r\n");
                let ctx = LintContext::new(&source, MarkdownFlavor::Standard, None);
                let warnings = rule.check(&ctx).unwrap();
                assert_eq!(warnings.len(), 1, "{source:?}");
                let fix = warnings[0].fix.as_ref().unwrap();
                assert_eq!(&source[fix.range.clone()], run);
                assert_eq!(rule.fix(&ctx).unwrap(), format!("{word}\r\nb\r\n"));
            }
        }
    }

    #[test]
    fn test_roundtrip_mixed_tabs_and_spaces() {
        let rule = MD009TrailingSpaces::default();
        assert_fix_roundtrip(&rule, "Line with tab\t\nLine with spaces  ");
        assert_fix_roundtrip(&rule, "Line\t  \nAnother\n");
    }

    #[test]
    fn test_roundtrip_heading_with_br_spaces() {
        // Headings with exactly br_spaces trailing spaces: check() does not flag them,
        // so fix() should not remove them. This tests consistency.
        let rule = MD009TrailingSpaces::new(2, false);
        let content = "# Heading  \nParagraph\n";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let warnings = rule.check(&ctx).unwrap();
        // check() allows br_spaces on headings (does not flag)
        assert!(
            warnings.is_empty(),
            "check() should not flag heading with exactly br_spaces trailing spaces"
        );
        assert_fix_roundtrip(&rule, content);
    }

    #[test]
    fn test_fix_replacement_always_removes_trailing_spaces() {
        // The fix replacement must always be an empty string, fully removing
        // trailing spaces that do not match the br_spaces allowance.
        let rule = MD009TrailingSpaces::new(2, false);

        // 3 trailing spaces (not matching br_spaces=2) should produce a warning
        // with an empty replacement that removes them entirely
        let content = "Hello   \nWorld\n";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert_eq!(result.len(), 1);

        let fix = result[0].fix.as_ref().expect("Should have a fix");
        assert_eq!(
            fix.replacement, "",
            "Fix replacement should always be empty string (remove trailing spaces)"
        );

        // Also verify via fix() method
        let fixed = rule.fix(&ctx).unwrap();
        assert_eq!(fixed, "Hello\nWorld\n");
    }

    /// The rule configurations a code span must survive: the default, strict
    /// mode, and `br-spaces = 0`, which turns the hard-break exemption off.
    fn span_configs() -> [MD009TrailingSpaces; 3] {
        [
            MD009TrailingSpaces::default(),
            MD009TrailingSpaces::new(2, true),
            MD009TrailingSpaces::new(0, false),
        ]
    }

    fn assert_kept_whole(source: &str, flavor: crate::config::MarkdownFlavor) {
        for rule in span_configs() {
            let ctx = LintContext::new(source, flavor, None);
            let warnings = rule.check(&ctx).unwrap();
            assert!(
                warnings.is_empty(),
                "whitespace inside a code span is its text, not trailing space: {source:?} {:?} {warnings:?}",
                rule.config
            );
            assert_eq!(rule.fix(&ctx).unwrap(), source, "fix changed a code span: {source:?}");
        }
    }

    #[test]
    fn trailing_spaces_inside_a_multi_line_code_span_are_kept() {
        assert_kept_whole("`a   \nb`\n", crate::config::MarkdownFlavor::Standard);
    }

    #[test]
    fn code_span_whitespace_is_kept_in_every_shape_a_span_can_take() {
        for source in [
            // The count of spaces does not matter, including the hard-break count.
            "`a \nb`\n",
            "`a  \nb`\n",
            "`a    \nb`\n",
            // A run right after the opening fence.
            "` \n`\n",
            "``a   \nb``\n",
            "``a`  \nb``\n",
            // Three lines: every inner run is text, whatever its length.
            "`a   \nmid  \nb`\n",
            "`a   \nmid    \nb`\n",
            // Tabs and Unicode spaces are whitespace the rule would also remove.
            "`a \t \nb`\n",
            "`a\u{2000}\nb`\n",
            "`\u{e9}   \nb`\n",
            // Containers keep their prefix on the continuation line.
            "- `a   \n  b`\n",
            "1. `a   \n   b`\n",
            "- x\n  - `a   \n    b`\n",
            "> `a   \n> b`\n",
            "> > `a   \n> > b`\n",
            "- > `a   \n  > b`\n",
            "> - `a   \n>   b`\n",
            "> `a   \nb`\n",
            // CRLF documents.
            "`a   \r\nb`\r\n",
            // Spans that share a paragraph with other text, spans, or markup.
            "text `a   \nb` more\n",
            "`a   \nb` and `c   \nd`\n",
            "*`a   \nb`*\n",
            "[`a   \nb`](u)\n",
            "<span>`a   \nb`</span>\n",
            // No newline after the closing fence.
            "`a   \nb`",
            // Math: a backtick inside `$...$` opens no span for rumdl but does
            // for a reader without math, and the text must hold under both.
            "$x$ `a   \nb`\n",
            "A $x `y$   \nz` end\n",
        ] {
            assert_kept_whole(source, crate::config::MarkdownFlavor::Standard);
        }
    }

    #[test]
    fn code_span_whitespace_is_kept_in_a_mkdocs_container() {
        // pulldown-cmark reads the indented admonition body as indented code, so
        // the span is only known through the container supplement.
        assert_kept_whole("!!! note\n\n    `a   \n    b`\n", crate::config::MarkdownFlavor::MkDocs);
        for strict in [false, true] {
            let rule = MD009TrailingSpaces::new(2, strict);
            let source = "!!! note\n\n    `a   \n    b`\n\nouter   \n";
            let ctx = LintContext::new(source, crate::config::MarkdownFlavor::MkDocs, None);
            assert_eq!(rule.fix(&ctx).unwrap(), "!!! note\n\n    `a   \n    b`\n\nouter\n");
        }
    }

    #[test]
    fn spaces_after_a_span_on_its_closing_line_are_still_trailing() {
        for strict in [false, true] {
            let rule = MD009TrailingSpaces::new(2, strict);
            let source = "`a   \nb` tail   \nnext\n";
            let ctx = LintContext::new(source, crate::config::MarkdownFlavor::Standard, None);
            let warnings = rule.check(&ctx).unwrap();
            assert_eq!(warnings.len(), 1, "only the run after the span: {warnings:?}");
            assert_eq!(warnings[0].line, 2);
            assert_eq!(rule.fix(&ctx).unwrap(), "`a   \nb` tail\nnext\n");
        }
    }

    #[test]
    fn trailing_whitespace_outside_a_code_span_is_still_removed() {
        for (source, expected) in [
            // Right after the closing fence, on the line that closes the span.
            ("`a`   \nnext\n", "`a`\nnext\n"),
            ("text   \nnext\n", "text\nnext\n"),
            // A backtick that never closes opens no span.
            ("`a   \nb\n", "`a\nb\n"),
            // The span would have to cross a blank line, so there is none.
            ("`a   \n\nb`\n", "`a\n\nb`\n"),
            // Raw HTML is not a code span.
            ("<code>a   \nb</code>\n", "<code>a\nb</code>\n"),
            // A span that ends before the run is over.
            ("`a` and `b`   \nnext\n", "`a` and `b`\nnext\n"),
        ] {
            for strict in [false, true] {
                let rule = MD009TrailingSpaces::new(2, strict);
                let ctx = LintContext::new(source, crate::config::MarkdownFlavor::Standard, None);
                assert_eq!(rule.fix(&ctx).unwrap(), expected, "strict={strict}: {source:?}");
            }
        }
    }

    #[test]
    fn a_hard_break_next_to_a_code_span_is_kept() {
        let rule = MD009TrailingSpaces::default();
        let source = "`a`  \nnext `b`  \nlast\n";
        let ctx = LintContext::new(source, crate::config::MarkdownFlavor::Standard, None);
        assert!(rule.check(&ctx).unwrap().is_empty());
        assert_eq!(rule.fix(&ctx).unwrap(), source);
    }

    #[test]
    fn br_spaces_zero_still_removes_a_two_space_run_outside_a_code_span() {
        let rule = MD009TrailingSpaces::new(0, false);
        let source = "text  \nnext\n\n`a  \nb`\n";
        let ctx = LintContext::new(source, crate::config::MarkdownFlavor::Standard, None);
        assert_eq!(rule.fix(&ctx).unwrap(), "text\nnext\n\n`a  \nb`\n");
    }

    #[test]
    fn fenced_code_is_skipped_unless_strict_and_a_span_in_it_is_not_special() {
        let source = "```\n`a   \nb`\n```\n";
        let ctx = LintContext::new(source, crate::config::MarkdownFlavor::Standard, None);
        assert_eq!(MD009TrailingSpaces::default().fix(&ctx).unwrap(), source);
    }

    #[test]
    fn test_strict_hard_break_survives_a_unicode_space_line() {
        // A line holding only U+00A0 is a paragraph line, so the break before it
        // (and a break on it) still renders and must be kept.
        let rule = MD009TrailingSpaces::new(2, true);
        for content in ["a  \n\u{a0}\nb\n", "\u{a0}  \nb\n"] {
            let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
            assert!(rule.check(&ctx).unwrap().is_empty(), "{content:?}");
            assert_eq!(rule.fix(&ctx).unwrap(), content);
        }
        // Positive control: a real blank line after the break makes it useless.
        let content = "a  \n\nb\n";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        assert_eq!(rule.fix(&ctx).unwrap(), "a\n\nb\n");
    }

    #[test]
    fn backslash_edits_leave_whitespace_in_a_lazy_continuation_alone() {
        let rule = MD009TrailingSpaces::from_config_struct(MD009Config {
            hard_break_style: HardBreakStyle::Backslash,
            ..Default::default()
        });
        for source in [
            "> a  \n x\n",
            "> a\nlazy  \n    x\n",
            "> > a  \n>  x\n",
            "- a  \n x\n",
            "1. a  \n  x\n",
            "> - a  \n>  x\n",
            "- - a  \n   x\n",
            "> - - a  \n>    b\n",
            ">   > - - a  \n>   >    b\n",
        ] {
            let ctx = LintContext::new(source, MarkdownFlavor::Standard, None);
            let warnings = rule.check(&ctx).unwrap();
            assert_eq!(warnings.len(), 1, "{source:?}");
            assert!(warnings[0].fix.is_none(), "{source:?}");
            assert_eq!(rule.fix(&ctx).unwrap(), source);
        }
        for source in ["> a  \n> x\n", "- a  \n  x\n", "a  \n x\n"] {
            let ctx = LintContext::new(source, MarkdownFlavor::Standard, None);
            assert_eq!(rule.fix(&ctx).unwrap(), source.replace("  \n", "\\\n"));
        }
    }

    #[test]
    fn backslash_edits_keep_complete_paragraphs_across_definition_boundaries() {
        let rule = MD009TrailingSpaces::from_config_struct(MD009Config {
            hard_break_style: HardBreakStyle::Backslash,
            ..Default::default()
        });
        for ending in ["\n", "\r\n"] {
            for (safe, unsafe_tail) in [
                ("- a  \n  b\n  ===\n", "  p *  \n  q*\n"),
                ("a  \nb\n\n", "Term\n: x *  \ny\n: z*\n"),
                ("a  \nb\n\n", "Title\n[^a]: x *  \ny\n[^b]: z*\n"),
            ] {
                let source = format!("{safe}{unsafe_tail}").replace('\n', ending);
                let expected = format!("{}{unsafe_tail}", safe.replace("  \n", "\\\n")).replace('\n', ending);
                let ctx = LintContext::new(&source, MarkdownFlavor::Standard, None);
                assert_eq!(rule.fix(&ctx).unwrap(), expected, "{source:?}");
                let after = LintContext::new(&expected, MarkdownFlavor::Standard, None);
                assert_eq!(rule.fix(&after).unwrap(), expected);
            }
        }
    }

    #[test]
    fn checking_a_paragraph_keeps_references_defined_elsewhere() {
        let rule = MD009TrailingSpaces::from_config_struct(MD009Config {
            hard_break_style: HardBreakStyle::Backslash,
            ..Default::default()
        });
        let body = "a  \nb\n\nx *  \n[*b][r] c*\n";
        for source in [format!("{body}\n[R]: /url \"Title\"\n"), format!("[r]: /url\n\n{body}")] {
            let ctx = LintContext::new(&source, MarkdownFlavor::Standard, None);
            assert_eq!(rule.fix(&ctx).unwrap(), source.replace("a  ", "a\\"), "{source:?}");
        }
        let ctx = LintContext::new(body, MarkdownFlavor::Standard, None);
        assert_eq!(rule.fix(&ctx).unwrap(), body.replace("  \n", "\\\n"));
    }

    #[test]
    fn backslash_edits_keep_the_indent_of_a_nested_setext_underline() {
        let rule = MD009TrailingSpaces::from_config_struct(MD009Config {
            hard_break_style: HardBreakStyle::Backslash,
            ..Default::default()
        });
        for ending in ["\n", "\r\n"] {
            for (first, second) in [("    ", "    "), ("    ", "\t"), ("\t", "    ")] {
                let source = format!("10. first\n\n{first}a  \n{second}===\n\np *  \nq*\n").replace('\n', ending);
                let expected = source.replace("a  ", "a");
                let ctx = LintContext::new(&source, MarkdownFlavor::Standard, None);
                assert_eq!(rule.fix(&ctx).unwrap(), expected, "{source:?}");
            }
        }
    }

    #[test]
    fn backslash_edits_distinguish_footnote_indent_from_lazy_continuation() {
        let rule = MD009TrailingSpaces::from_config_struct(MD009Config {
            hard_break_style: HardBreakStyle::Backslash,
            ..Default::default()
        });
        for source in [
            "A.[^1]\n\n[^1]: a b  \n    c\n",
            "A.[^1]\n\n[^1]: a b  \n\tc\n",
            "A.[^1]\n\n[^1]:\n    > a  \n    > b\n",
            "A.[^1]\n\n[^1]:\n    - a  \n      b\n",
            "Term\n: a  \n  b\n",
        ] {
            let ctx = LintContext::new(source, MarkdownFlavor::Standard, None);
            assert_eq!(rule.fix(&ctx).unwrap(), source.replace("  \n", "\\\n"), "{source:?}");
        }
        for indent in [" ", "  ", "   "] {
            let source = format!("A.[^1]\n\n[^1]: a b  \n{indent}c\n");
            let ctx = LintContext::new(&source, MarkdownFlavor::Standard, None);
            assert_eq!(rule.fix(&ctx).unwrap(), source);
        }
    }

    #[test]
    fn a_list_on_the_footnote_marker_line_has_its_own_continuation_width() {
        let rule = MD009TrailingSpaces::from_config_struct(MD009Config {
            hard_break_style: HardBreakStyle::Backslash,
            ..Default::default()
        });
        for (marker, indent) in [
            ("- a", "      "),
            ("- a", "\t  "),
            ("10. a", "        "),
            ("- - a", "\t\t"),
            ("> - a", "    >   "),
        ] {
            for id in ["1", "long-note", "é"] {
                let source = format!("A.[^{id}]\n\n[^{id}]: {marker}  \n{indent}b\n");
                let ctx = LintContext::new(&source, MarkdownFlavor::Standard, None);
                let expected = source.replace("  \n", "\\\n");
                assert_eq!(rule.fix(&ctx).unwrap(), expected, "{source:?}");
                let after = LintContext::new(&expected, MarkdownFlavor::Standard, None);
                assert!(rule.check(&after).unwrap().is_empty(), "{expected:?}");
            }
        }
        let source = "A.[^1]\n\n[^1]: - a  \n     b\n";
        let ctx = LintContext::new(source, MarkdownFlavor::Standard, None);
        assert_eq!(rule.fix(&ctx).unwrap(), source);
    }

    #[test]
    fn a_tab_can_open_indented_code_beside_a_footnote_label() {
        let rule = MD009TrailingSpaces::from_config_struct(MD009Config {
            hard_break_style: HardBreakStyle::Backslash,
            ..Default::default()
        });
        for code in [
            "A.[^1]\n\n[^1]:-  \ta  \n          b  \n          c\n",
            "A.[^1]\n\n[^1]:>  \ta  \n    b\n",
            "A.[^1]\n\n[^1]:-  \ta\n\n          b \n",
        ] {
            for ending in ["\n", "\r\n"] {
                let text = format!("---\nx: y\n---\n\n{code}\nThen  \nmore\n").replace('\n', ending);
                let ctx = LintContext::new(&text, MarkdownFlavor::Standard, None);
                assert_eq!(rule.fix(&ctx).unwrap(), text.replace("Then  ", "Then\\"), "{text:?}");
                assert!(
                    MD009TrailingSpaces::default().check(&ctx).unwrap().is_empty(),
                    "{text:?}"
                );
            }
        }
    }

    #[test]
    fn a_tab_before_a_quote_can_be_a_code_indent() {
        let source = "> -     a\n\t> b \n\t> c\n";
        let ctx = LintContext::new(source, MarkdownFlavor::Standard, None);
        for hard_break_style in [HardBreakStyle::Preserve, HardBreakStyle::Backslash] {
            let rule = MD009TrailingSpaces::from_config_struct(MD009Config {
                hard_break_style,
                ..Default::default()
            });
            assert_eq!(rule.fix(&ctx).unwrap(), source);
            let strict = MD009TrailingSpaces::from_config_struct(MD009Config {
                hard_break_style,
                strict: true,
                ..Default::default()
            });
            assert_eq!(strict.fix(&ctx).unwrap(), source.replace("b ", "b"));
            let real = LintContext::new("- \t  code \n", MarkdownFlavor::Standard, None);
            assert_eq!(strict.fix(&real).unwrap(), "- \t  code\n");
        }
    }

    #[test]
    fn a_tab_indented_code_block_cannot_set_the_first_break_style() {
        let source = "A.[^1]\n\n[^1]:-  \ta  \n          b\n\nThen\\\nmore  \ntext\n";
        let ctx = LintContext::new(source, MarkdownFlavor::Standard, None);
        let rule = MD009TrailingSpaces::from_config_struct(MD009Config {
            hard_break_style: HardBreakStyle::Consistent,
            ..Default::default()
        });
        assert_eq!(rule.fix(&ctx).unwrap(), source.replace("more  ", "more\\"));
    }

    #[test]
    fn a_tab_after_an_item_marker_counts_the_utf8_bytes_of_the_footnote_label() {
        let rule = MD009TrailingSpaces::from_config_struct(MD009Config {
            hard_break_style: HardBreakStyle::Backslash,
            ..Default::default()
        });
        for (label, columns) in [("1", 6), ("é", 9), ("🙂", 7), ("foo", 8)] {
            let at = |width| format!("A.[^{label}]\n\n[^{label}]: -\ta  \n{}b\n", " ".repeat(width));
            let lazy = at(columns - 1);
            let ctx = LintContext::new(&lazy, MarkdownFlavor::Standard, None);
            assert_eq!(rule.fix(&ctx).unwrap(), lazy, "{label}");
            let complete = at(columns);
            let ctx = LintContext::new(&complete, MarkdownFlavor::Standard, None);
            assert_eq!(rule.fix(&ctx).unwrap(), complete.replace("  \n", "\\\n"), "{label}");
        }
    }

    #[test]
    fn a_literal_backslash_can_end_a_block_but_must_not_expose_a_break() {
        for style in [HardBreakStyle::Preserve, HardBreakStyle::Backslash] {
            let rule = MD009TrailingSpaces::from_config_struct(MD009Config {
                hard_break_style: style,
                ..Default::default()
            });
            for next in [
                "# h", "  # h", ">", "- item", "1. item", "---", "===", "~~~", "<div>", "",
            ] {
                for ending in ["\n", "\r\n"] {
                    let source = format!("text\\ {ending}{next}{ending}");
                    let ctx = LintContext::new(&source, MarkdownFlavor::Standard, None);
                    let expected = source.replace("\\ ", "\\");
                    assert_eq!(rule.fix(&ctx).unwrap(), expected, "{style:?}: {source:?}");
                }
            }
            for next in [
                "next",
                "#not-a-heading",
                "    # h",
                "2. item",
                "[^1]: body",
                "[t]: /target",
            ] {
                let source = format!("text\\ \n{next}\n");
                let ctx = LintContext::new(&source, MarkdownFlavor::Standard, None);
                let warnings = rule.check(&ctx).unwrap();
                assert_eq!(warnings.len(), 1);
                assert!(warnings[0].fix.is_none(), "{style:?}: {source:?}");
                assert_eq!(rule.fix(&ctx).unwrap(), source);
            }
        }
    }

    #[test]
    fn backslash_edits_count_tab_stops_in_item_continuations() {
        let rule = MD009TrailingSpaces::from_config_struct(MD009Config {
            hard_break_style: HardBreakStyle::Backslash,
            ..Default::default()
        });
        for source in [
            "- a  \n\tx\n",
            "- - a  \n\tx\n",
            "- - a  \n  \tx\n",
            "-\t- a  \n    b\n",
        ] {
            let ctx = LintContext::new(source, MarkdownFlavor::Standard, None);
            assert_eq!(rule.fix(&ctx).unwrap(), source.replace("  \n", "\\\n"), "{source:?}");
        }
    }

    #[test]
    fn a_space_after_a_tab_is_not_a_single_blockquote_space() {
        for source in [">\t \n", ">   \t \n"] {
            let ctx = LintContext::new(source, MarkdownFlavor::Standard, None);
            assert_eq!(MD009TrailingSpaces::default().fix(&ctx).unwrap(), ">\n");
        }
        let ctx = LintContext::new("> \n", MarkdownFlavor::Standard, None);
        assert!(MD009TrailingSpaces::default().check(&ctx).unwrap().is_empty());
    }

    #[test]
    fn strict_trimming_of_literal_code_is_independent_of_break_style() {
        let text = "~~~\nfoo\\ \n~~~\n";
        let ctx = LintContext::new(text, MarkdownFlavor::Standard, None);
        for hard_break_style in [HardBreakStyle::Preserve, HardBreakStyle::Backslash] {
            let rule = MD009TrailingSpaces::from_config_struct(MD009Config {
                hard_break_style,
                strict: true,
                ..Default::default()
            });
            assert_eq!(rule.fix(&ctx).unwrap(), "~~~\nfoo\\\n~~~\n");
        }
    }

    #[test]
    fn backslash_edits_keep_nested_paragraphs_when_another_break_is_unsafe() {
        let rule = MD009TrailingSpaces::from_config_struct(MD009Config {
            hard_break_style: HardBreakStyle::Backslash,
            ..Default::default()
        });
        for paragraph in [
            "10. first\n\n    a  \n    b\n",
            "10. first\n\n    a  \n    b\nc\n",
            "- a\n  - b\n    - c  \n      d\n",
        ] {
            let source = format!("{paragraph}\np *  \nq*\n");
            let expected = format!("{}\np *  \nq*\n", paragraph.replace("  \n", "\\\n"));
            let ctx = LintContext::new(&source, MarkdownFlavor::Standard, None);
            assert_eq!(rule.fix(&ctx).unwrap(), expected, "{source:?}");
        }
    }

    #[test]
    fn backslash_edits_keep_breaks_in_one_commonmark_paragraph_together() {
        let rule = MD009TrailingSpaces::from_config_struct(MD009Config {
            hard_break_style: HardBreakStyle::Backslash,
            ..Default::default()
        });
        for source in [
            "Term\n: x **  \ny\n: z.*  \nw\n",
            "Title\n[^a]: x **  \ny\n[^b]: z.*  \nw\n",
            "abc **  \ny\n: z.*  \nw\n",
        ] {
            let ctx = LintContext::new(source, MarkdownFlavor::Standard, None);
            let warnings = rule.check(&ctx).unwrap();
            assert_eq!(warnings.len(), 2);
            let expected = source.replace("  \n", "\\\n");
            assert_eq!(rule.fix(&ctx).unwrap(), expected);
            let first = &warnings[..1];
            assert_eq!(
                crate::utils::fix_utils::apply_warning_fixes(source, first).unwrap(),
                expected
            );
        }
    }

    #[test]
    fn backslash_edits_keep_independent_paragraphs_in_a_long_document() {
        let rule = MD009TrailingSpaces::from_config_struct(MD009Config {
            hard_break_style: HardBreakStyle::Backslash,
            ..Default::default()
        });
        let source = "a  \nb\n\nx *  \ny*\n\n".repeat(120);
        let expected = "a\\\nb\n\nx *  \ny*\n\n".repeat(120);
        for text in [&source, &expected] {
            let ctx = LintContext::new(text, MarkdownFlavor::Standard, None);
            assert_eq!(rule.fix(&ctx).unwrap(), expected);
        }
    }

    #[test]
    fn backslash_edits_preserve_inline_meaning_individually_and_together() {
        let rule = MD009TrailingSpaces::from_config_struct(MD009Config {
            hard_break_style: HardBreakStyle::Backslash,
            ..Default::default()
        });
        let source = "x **  \ny.*  \nz\n";
        let ctx = LintContext::new(source, MarkdownFlavor::Standard, None);
        let warnings = rule.check(&ctx).unwrap();
        assert_eq!(warnings.len(), 2);
        let render = |text: &str| {
            let mut out = String::new();
            pulldown_cmark::html::push_html(&mut out, pulldown_cmark::Parser::new(text));
            out
        };
        let expected = "x **\\\ny.*\\\nz\n";
        assert_eq!(render(source), render(expected));
        assert_eq!(rule.fix(&ctx).unwrap(), expected);
        for warning in warnings {
            let edit = crate::utils::fix_utils::apply_warning_fixes(source, &[warning]).unwrap();
            assert_eq!(render(&edit), render(source), "{edit:?}");
        }
        let source = "x *  \ny*  \nz\n";
        let ctx = LintContext::new(source, MarkdownFlavor::Standard, None);
        assert_eq!(render(&rule.fix(&ctx).unwrap()), render(source));
    }

    #[test]
    fn backslash_edits_skip_literal_breaks_under_either_math_reading() {
        let rule = MD009TrailingSpaces::from_config_struct(MD009Config {
            hard_break_style: HardBreakStyle::Backslash,
            ..Default::default()
        });
        for text in [
            "b $5 <a title=\"a$x\ny  \nz\">link</a>\n",
            "b $5 [t](/u \"a$x\ny  \nz\")\n",
            "b $5 <a title=\"a$x\ny \nz\">link</a>\n",
        ] {
            let source = format!("before  \nafter\n\n{text}");
            let ctx = LintContext::new(&source, MarkdownFlavor::Standard, None);
            let warnings = rule.check(&ctx).unwrap();
            assert_eq!(warnings.len(), 1, "{warnings:?}");
            assert_eq!(rule.fix(&ctx).unwrap(), format!("before\\\nafter\n\n{text}"));
        }
    }

    #[test]
    fn consistent_ignores_breaks_hidden_by_html_and_titles() {
        let rule = MD009TrailingSpaces::from_config_struct(MD009Config {
            hard_break_style: HardBreakStyle::Consistent,
            ..Default::default()
        });
        for literal in [
            "b $5 <a title=\"a$x\ny\\\nz\">link</a>\n",
            "b $5 [t](/u \"a$x\ny\\\nz\")\n",
        ] {
            for source in [format!("{literal}\na  \nb\n"), format!("a  \nb\n\n{literal}")] {
                let ctx = LintContext::new(&source, MarkdownFlavor::Standard, None);
                assert!(rule.check(&ctx).unwrap().is_empty(), "{source:?}");
                assert_eq!(rule.fix(&ctx).unwrap(), source);
            }
        }
    }

    #[test]
    fn consistent_preserves_safe_edits_next_to_a_rejected_break() {
        let rule = MD009TrailingSpaces::from_config_struct(MD009Config {
            hard_break_style: HardBreakStyle::Consistent,
            ..Default::default()
        });
        let source = "a  \nb\\\nc\n\np\n---\\\nq\n\nz \n";
        let ctx = LintContext::new(source, MarkdownFlavor::Standard, None);
        let warnings = rule.check(&ctx).unwrap();
        assert_eq!(warnings.len(), 3);
        assert!(warnings[1].fix.is_none());
        assert_eq!(rule.fix(&ctx).unwrap(), "a  \nb  \nc\n\np\n---\\\nq\n\nz\n");
    }

    #[test]
    fn consistent_does_not_veto_strict_trimming_in_code_blocks() {
        let rule = MD009TrailingSpaces::from_config_struct(MD009Config {
            hard_break_style: HardBreakStyle::Consistent,
            strict: true,
            ..Default::default()
        });
        let source = "a  \nb\\\nc\n\n~~~\nx  \n~~~\n";
        let ctx = LintContext::new(source, MarkdownFlavor::Standard, None);
        assert_eq!(rule.fix(&ctx).unwrap(), "a  \nb  \nc\n\n~~~\nx\n~~~\n");
    }

    #[test]
    fn backslash_edits_respect_paragraph_boundaries_without_an_empty_line() {
        let rule = MD009TrailingSpaces::from_config_struct(MD009Config {
            hard_break_style: HardBreakStyle::Backslash,
            ..Default::default()
        });
        for source in [
            "a  \nb\n# Heading\np *  \nq*\n",
            "p *  \nq*\n# Heading\na  \nb\n",
            "- a  \n  b\n- p *  \n  q*\n",
            "> a  \n> b\n> \n> p *  \n> q*\n",
            "a  \nb\n  \np *  \nq*\n",
        ] {
            let ctx = LintContext::new(source, MarkdownFlavor::Standard, None);
            let expected = source.replace("a  \n", "a\\\n").replace("\n  \n", "\n\n");
            assert_eq!(rule.fix(&ctx).unwrap(), expected, "{source:?}");
        }
    }

    #[test]
    fn backslash_edits_keep_safe_breaks_on_lf_and_crlf_lines() {
        let rule = MD009TrailingSpaces::from_config_struct(MD009Config {
            hard_break_style: HardBreakStyle::Backslash,
            ..Default::default()
        });
        // A lone CR is normalized at the editor boundary.
        for newline in ["\n", "\r\n"] {
            let source = "a  \nb\n\np *  \nq*\n".replace('\n', newline);
            let ctx = LintContext::new(&source, MarkdownFlavor::Standard, None);
            let warnings = rule.check(&ctx).unwrap();
            assert_eq!(warnings.len(), 2);
            let first = warnings[0].fix.as_ref().expect("safe first paragraph");
            assert_eq!(first.range, 1..3);
            assert!(first.additional_edits.is_empty());
            assert!(warnings[1].fix.is_none());
            assert_eq!(rule.fix(&ctx).unwrap(), source.replacen("  ", "\\", 1));
        }
    }

    #[test]
    fn backslash_edits_retry_dependent_breaks_before_returning_a_fix() {
        let rule = MD009TrailingSpaces::from_config_struct(MD009Config {
            hard_break_style: HardBreakStyle::Backslash,
            ..Default::default()
        });
        let source = "a  \nb\n\nx **  \ny.*  \nz\n\np *  \nq*\n";
        let expected = "a\\\nb\n\nx **\\\ny.*\\\nz\n\np *  \nq*\n";
        for text in [source, expected] {
            let ctx = LintContext::new(text, MarkdownFlavor::Standard, None);
            assert_eq!(rule.fix(&ctx).unwrap(), expected);
        }
    }

    #[test]
    fn backslash_edits_only_include_enabled_breaks() {
        let rule = MD009TrailingSpaces::from_config_struct(MD009Config {
            hard_break_style: HardBreakStyle::Backslash,
            ..Default::default()
        });
        let source = "a  \nb\n\n<!-- rumdl-disable-next-line MD009 -->\nc  \nd\n\ne  \nf\n";
        let expected = "a\\\nb\n\n<!-- rumdl-disable-next-line MD009 -->\nc  \nd\n\ne\\\nf\n";
        let ctx = LintContext::new(source, MarkdownFlavor::Standard, None);
        assert_eq!(rule.fix(&ctx).unwrap(), expected);
        let warnings = rule.check(&ctx).unwrap();
        let fixes: Vec<_> = warnings.iter().filter(|w| w.fix.is_some()).collect();
        assert_eq!(fixes.len(), 2);
        for (warning, text) in fixes.into_iter().zip(["a  \n", "e  \n"]) {
            let fixed = crate::utils::fix_utils::apply_warning_fixes(source, std::slice::from_ref(warning)).unwrap();
            assert_eq!(fixed, source.replace(text, &text.replace("  ", "\\")));
        }
    }

    #[test]
    fn consistent_never_offers_a_break_that_reinterprets_content() {
        let rule = MD009TrailingSpaces::from_config_struct(MD009Config {
            hard_break_style: HardBreakStyle::Consistent,
            ..Default::default()
        });
        for body in [
            "[foo]: /bar \\\nnext\n\n[foo]",
            "- #\\\n  c",
            "- [ ]\\\n  next",
            "- [x]\\\n  next",
            "- <div\\\n  c",
            "- ***\\\n  c",
            "- 1.\\\n  c",
            "- > \\\n  > c",
            "p ~~\\\n$x~~ y$",
            "b\\ \nc",
        ] {
            let input = format!("a  \nb\n\n{body}\n");
            let ctx = LintContext::new(&input, crate::config::MarkdownFlavor::Standard, None);
            let warnings = rule.check(&ctx).unwrap();
            assert_eq!(warnings.len(), 1, "{body:?}");
            assert!(warnings[0].fix.is_none(), "{body:?}");
            assert_eq!(rule.fix(&ctx).unwrap(), input);
        }
    }

    #[test]
    fn consistent_counts_only_breaks_in_visible_markdown() {
        let rule = MD009TrailingSpaces::from_config_struct(MD009Config {
            hard_break_style: HardBreakStyle::Consistent,
            ..Default::default()
        });
        for text in [
            "a  \nb $5 `$x` and `x\\\ny` c\n",
            "a  \nb\n\n[foo](/url \"x \ny\")\n",
            "a  \nb\n\nfoo <a title=\"foo \nbar\">x</a>\n",
            "---\ntext: ignore\\\nnext: field\n---\n\na  \nb  \nc\n",
            "---\ntext: ignore  \nnext: field\n---\n\na\\\nb\\\nc\n",
        ] {
            let ctx = LintContext::new(text, crate::config::MarkdownFlavor::Standard, None);
            assert!(rule.check(&ctx).unwrap().is_empty(), "{text:?}");
            assert_eq!(rule.fix(&ctx).unwrap(), text);
        }
    }

    #[test]
    fn test_hard_break_style_consistent() {
        let rule = MD009TrailingSpaces::from_config_struct(MD009Config {
            hard_break_style: HardBreakStyle::Consistent,
            ..Default::default()
        });

        // First hard break is backslash -> trailing-space hard break is converted to backslash
        let backslash_first = "line 1\\\nline 2  \nline 3\n";
        let ctx = LintContext::new(backslash_first, crate::config::MarkdownFlavor::Standard, None);
        let warnings = rule.check(&ctx).unwrap();
        assert_eq!(warnings.len(), 1);
        assert_eq!(rule.fix(&ctx).unwrap(), "line 1\\\nline 2\\\nline 3\n");

        // First hard break is spaces -> backslash hard break is converted to spaces
        let spaces_first = "line 1  \nline 2\\\nline 3\n";
        let ctx = LintContext::new(spaces_first, crate::config::MarkdownFlavor::Standard, None);
        let warnings = rule.check(&ctx).unwrap();
        assert_eq!(warnings.len(), 1);
        assert_eq!(rule.fix(&ctx).unwrap(), "line 1  \nline 2  \nline 3\n");

        // Consistent documents produce no warnings
        for consistent in ["line 1\\\nline 2\\\nline 3\n", "line 1  \nline 2  \nline 3\n"] {
            let ctx = LintContext::new(consistent, crate::config::MarkdownFlavor::Standard, None);
            assert!(rule.check(&ctx).unwrap().is_empty(), "{consistent:?}");
        }

        // Converting a backslash break inside a reference label to spaces would
        // turn `[foo\ bar]` (literal text) into a link to `/x`; flag without a fix.
        let ref_label = "a  \n[foo\\\nbar]\n\n[foo bar]: /x\n";
        let ctx = LintContext::new(ref_label, crate::config::MarkdownFlavor::Standard, None);
        let warnings = rule.check(&ctx).unwrap();
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].fix.is_none());
        assert_eq!(rule.fix(&ctx).unwrap(), ref_label);

        // Converting a backslash break to trailing spaces must not change block structure.
        let render = |s: &str| {
            let mut out = String::new();
            pulldown_cmark::html::push_html(&mut out, pulldown_cmark::Parser::new(s));
            out
        };
        for unsafe_case in [
            "a  \n---\\\nb\n",
            "a  \n===\\\nb\n",
            "a  \n***\\\nb\n",
            "a  \n\\\nb\n",
            "a  \n   \\\nb\n",
            "> a  \n> \\\n> b\n",
            "a  \n#\\\nb\n",
            "a  \nc\n\n+\\\nb\n",
            "a  \nc\n\n1.\\\nb\n",
            "a  \nc\n\n<span>\\\nb\n",
            "a  \n<div\\\nb\n",
            "a  \n<script\\\nb\n",
        ] {
            let ctx = LintContext::new(unsafe_case, crate::config::MarkdownFlavor::Standard, None);
            let warnings = rule.check(&ctx).unwrap();
            assert_eq!(warnings.len(), 1, "expected 1 warning for {unsafe_case:?}");
            assert!(warnings[0].fix.is_none(), "expected no fix for {unsafe_case:?}");
            let fixed = rule.fix(&ctx).unwrap();
            assert_eq!(fixed, unsafe_case);
            assert_eq!(render(&fixed), render(unsafe_case));
        }

        // A space or tab before a backslash is text. It can be visible
        // in a paragraph that preserves whitespace.
        for gap in [" ", "   ", "\t"] {
            for source in [
                format!("a  \nfoo{gap}\\\nb\n"),
                format!("a  \n<span style=\"white-space: pre-wrap\">foo{gap}\\\nb</span>\n"),
            ] {
                let ctx = LintContext::new(&source, MarkdownFlavor::Standard, None);
                let warnings = rule.check(&ctx).unwrap();
                assert_eq!(warnings.len(), 1, "{source:?}");
                assert!(warnings[0].fix.is_none(), "{source:?}");
                let fixed = rule.fix(&ctx).unwrap();
                assert_eq!(fixed, source);
                assert_eq!(render(&fixed), render(&source));
            }
        }
        let source = "a \\\nb  \nc\n";
        let ctx = LintContext::new(source, MarkdownFlavor::Standard, None);
        assert_eq!(rule.fix(&ctx).unwrap(), "a \\\nb\\\nc\n");
    }
}
