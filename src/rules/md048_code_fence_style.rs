use crate::config::MarkdownFlavor;
use crate::filtered_lines::FilteredLinesExt;
use crate::rule::{Fix, LintError, LintResult, LintWarning, Rule, RuleCategory, Severity};
use crate::rule_config_serde::{FlavorOverrideNotice, option_is_explicit};
use crate::rules::code_fence_utils::CodeFenceStyle;
use crate::utils::range_utils::calculate_match_range;
use toml;

mod md048_config;
use md048_config::MD048Config;

/// Reports the MDG style override once per process; see [`FlavorOverrideNotice`].
static MDG_STYLE_OVERRIDE: FlavorOverrideNotice = FlavorOverrideNotice::new();

/// Parsed fence marker candidate on a single line.
#[derive(Debug, Clone, Copy)]
struct FenceMarker<'a> {
    /// Fence character (` or ~).
    fence_char: char,
    /// Length of the contiguous fence run.
    fence_len: usize,
    /// Byte index where the fence run starts.
    fence_start: usize,
    /// Remaining text after the fence run.
    rest: &'a str,
}

/// Parse a candidate fence marker line.
///
/// CommonMark only recognizes fenced code block markers when indented by at most
/// three spaces (outside container contexts). This parser enforces that bound and
/// returns the marker run and trailing text for further opening/closing checks.
#[inline]
fn parse_fence_marker(line: &str) -> Option<FenceMarker<'_>> {
    let bytes = line.as_bytes();
    let mut pos = 0usize;
    while pos < bytes.len() && bytes[pos] == b' ' {
        pos += 1;
    }
    if pos > 3 {
        return None;
    }

    let fence_char = match bytes.get(pos).copied() {
        Some(b'`') => '`',
        Some(b'~') => '~',
        _ => return None,
    };

    let marker = if fence_char == '`' { b'`' } else { b'~' };
    let mut end = pos;
    while end < bytes.len() && bytes[end] == marker {
        end += 1;
    }
    let fence_len = end - pos;
    if fence_len < 3 {
        return None;
    }
    // An info string after backticks cannot have one, so this is inline code.
    if fence_char == '`' && line[end..].contains('`') {
        return None;
    }

    Some(FenceMarker {
        fence_char,
        fence_len,
        fence_start: pos,
        rest: &line[end..],
    })
}

#[inline]
fn is_closing_fence(marker: FenceMarker<'_>, opening_fence_char: char, opening_fence_len: usize) -> bool {
    marker.fence_char == opening_fence_char && marker.fence_len >= opening_fence_len && marker.rest.trim().is_empty()
}

#[inline]
fn needs_fence_conversion(fence_char: char, target_style: CodeFenceStyle) -> bool {
    (fence_char == '`' && target_style == CodeFenceStyle::Tilde)
        || (fence_char == '~' && target_style == CodeFenceStyle::Backtick)
}

/// A list item or the document can end a block without a closing fence.
#[derive(Clone, Copy)]
struct ListFenceEnd {
    line: usize,
    closed: bool,
}

impl ListFenceEnd {
    fn closer_on(self, index: usize, line: &str) -> Option<FenceMarker<'_>> {
        if !self.closed || index != self.line {
            return None;
        }
        // The list prefix can put a real closer past the third source column.
        parse_container_fence_marker(line)
    }
}

fn native_list_fence_end(
    ctx: &crate::lint_context::LintContext,
    line: usize,
    marker_start: usize,
) -> Option<ListFenceEnd> {
    let info = ctx.lines.get(line)?;
    if !info.in_list_block {
        return None;
    }
    let start = info.byte_offset + marker_start;
    let index = ctx.code_block_details.partition_point(|block| block.start < start);
    let block = ctx.code_block_details.get(index)?;
    if block.start != start || !block.is_fenced {
        return None;
    }
    Some(ListFenceEnd {
        line: ctx
            .line_offsets
            .partition_point(|&offset| offset < block.end)
            .checked_sub(1)?,
        closed: block.closed,
    })
}

/// Only use this for known container content, never for standalone indented code.
fn parse_container_fence_marker(line: &str) -> Option<FenceMarker<'_>> {
    let content = line.trim_start_matches([' ', '\t']);
    let mut marker = parse_fence_marker(content)?;
    marker.fence_start += line.len() - content.len();
    Some(marker)
}

/// Parse an opening fence that follows a list marker on the same line, as in `1. ~~~sh`.
///
/// Without it the closing fence of such a block is taken for an opening one. A block quote
/// inside the list item is left alone, like the fences of any other block quote.
fn parse_list_item_fence_marker<'a>(
    ctx: &crate::lint_context::LintContext,
    line_num: usize,
    line: &'a str,
) -> Option<FenceMarker<'a>> {
    let info = ctx.lines.get(line_num)?;
    if !info.in_list_block {
        return None;
    }
    let index = ctx
        .code_block_details
        .partition_point(|block| block.start < info.byte_offset);
    let block = ctx.code_block_details.get(index)?;
    let start = block.start - info.byte_offset;
    if !block.is_fenced || line.get(..start)?.contains('>') {
        return None;
    }
    let mut marker = parse_fence_marker(line.get(start..)?)?;
    marker.fence_start += start;
    Some(marker)
}

/// Rule MD048: Code fence style
///
/// See [docs/md048.md](../../docs/md048.md) for full documentation, configuration, and examples.
#[derive(Clone)]
pub struct MD048CodeFenceStyle {
    config: MD048Config,
    /// Whether `style` came from the configuration rather than from the
    /// default. MDG enforces backtick either way; this only decides whether the
    /// user is told that the style they asked for was not adopted.
    style_explicit: bool,
}

impl MD048CodeFenceStyle {
    /// Style required by the flavor before any document-specific detection.
    pub fn required_style(flavor: MarkdownFlavor) -> Option<CodeFenceStyle> {
        (flavor == MarkdownFlavor::MDG).then_some(CodeFenceStyle::Backtick)
    }

    pub fn new(style: CodeFenceStyle) -> Self {
        Self {
            config: MD048Config { style },
            style_explicit: true,
        }
    }

    pub fn from_config_struct(config: MD048Config) -> Self {
        Self {
            config,
            style_explicit: false,
        }
    }

    /// Resolve the fence style MD048 should converge on.
    ///
    /// A Gherkin Doc String is only ever a backtick fence, so a tilde fence can
    /// never be one, and a configuration demanding tilde fences cannot be
    /// satisfied in this flavor. MDG therefore always converges on backtick:
    /// `consistent` resolves to backtick rather than to whichever marker
    /// happens to be more common, and an explicit `tilde` is not adopted.
    fn effective_target_style(&self, ctx: &crate::lint_context::LintContext) -> CodeFenceStyle {
        if let Some(style) = Self::required_style(ctx.flavor) {
            self.warn_once_about_overridden_style();
            return style;
        }

        match self.config.style {
            CodeFenceStyle::Consistent => self.detect_style(ctx).unwrap_or(CodeFenceStyle::Backtick),
            style => style,
        }
    }

    /// Tell the user once that MDG did not adopt the style they configured.
    ///
    /// Only `tilde` is worth reporting: it is the one setting MDG cannot
    /// satisfy. `consistent` asks for no particular marker, and backtick is
    /// what MDG picks for it anyway.
    fn warn_once_about_overridden_style(&self) {
        if !self.style_explicit || self.config.style != CodeFenceStyle::Tilde {
            return;
        }

        MDG_STYLE_OVERRIDE.report(
            "MD048",
            "style",
            "tilde",
            "backtick",
            "a Gherkin Doc String is only ever a backtick fence",
        );
    }

    fn detect_style(&self, ctx: &crate::lint_context::LintContext) -> Option<CodeFenceStyle> {
        let ambiguity_limit = super::code_fence_utils::fence_ambiguity_limit(ctx);
        // Count occurrences of each fence style (prevalence-based approach)
        let mut backtick_count = 0;
        let mut tilde_count = 0;
        let mut in_code_block = false;
        let mut opening_fence_char = '`';
        let mut opening_fence_len = 0usize;
        let mut list_fence_end: Option<ListFenceEnd> = None;

        let lines = ctx.parser_lines();
        for filtered_line in ctx.filtered_lines().skip_front_matter() {
            let i = filtered_line.line_num - 1;
            if ambiguity_limit.is_some_and(|limit| ctx.lines[i].byte_offset >= limit) {
                break;
            }
            let line = lines[filtered_line.line_num - 1];
            if list_fence_end.is_some_and(|end| i > end.line) {
                in_code_block = false;
                list_fence_end = None;
            }
            // Skip lines inside Azure DevOps colon code fences — they are
            // opaque content and must not influence backtick/tilde style detection.
            if ctx.is_in_colon_fence(ctx.lines[i].byte_offset) {
                continue;
            }

            // Skip lines inside MyST colon directives — they are structural
            // containers, not code fences.
            if ctx.flavor.supports_myst_directives() && ctx.lines.get(i).is_some_and(|li| li.in_myst_directive) {
                continue;
            }

            let marker = if let Some(end) = list_fence_end {
                end.closer_on(i, line)
            } else if in_code_block {
                parse_fence_marker(line)
            } else {
                parse_fence_marker(line).or_else(|| parse_list_item_fence_marker(ctx, i, line))
            };
            let Some(marker) = marker else {
                continue;
            };

            let marker_offset = ctx.lines[i].byte_offset + marker.fence_start;
            if !in_code_block
                && (ctx.is_inside_template_code(marker_offset)
                    || ctx.is_inside_mdx_code(marker_offset)
                    || ctx.is_in_obsidian_comment(marker_offset))
            {
                continue;
            }

            // Skip MyST backtick directives (info string starts with {name})
            if ctx.flavor.supports_myst_directives()
                && marker.fence_char == '`'
                && marker.rest.trim_start().starts_with('{')
            {
                continue;
            }

            if !in_code_block {
                // Opening fence - count it
                if marker.fence_char == '`' {
                    backtick_count += 1;
                } else {
                    tilde_count += 1;
                }
                in_code_block = true;
                opening_fence_char = marker.fence_char;
                opening_fence_len = marker.fence_len;
                list_fence_end = native_list_fence_end(ctx, i, marker.fence_start);
            } else if is_closing_fence(marker, opening_fence_char, opening_fence_len) {
                in_code_block = false;
                list_fence_end = None;
            }
        }

        // Use the most prevalent style
        // In case of a tie, prefer backticks (more common, widely supported)
        if backtick_count >= tilde_count && backtick_count > 0 {
            Some(CodeFenceStyle::Backtick)
        } else if tilde_count > 0 {
            Some(CodeFenceStyle::Tilde)
        } else {
            None
        }
    }
}

/// Find the maximum fence length using `target_char` within the body of a fenced block.
///
/// Scans from the line after `opening_line` until the matching closing fence
/// (same `opening_char`, length >= `opening_fence_len`, no trailing content).
/// Returns the maximum number of consecutive `target_char` characters found at
/// the start of any interior bare fence line (after stripping leading whitespace).
///
/// This is used to compute the minimum fence length needed when converting a
/// fence from one style to another so that nesting remains unambiguous.
/// For example, converting a `~~~` outer fence that contains ```` ``` ```` inner
/// fences to backtick style requires using ```` ```` ```` (4 backticks) so that
/// the inner 3-backtick bare fences cannot inadvertently close the outer block.
///
/// Only bare interior sequences (no trailing content) are counted. Per CommonMark
/// spec section 4.5, a closing fence must be followed only by optional whitespace —
/// lines with info strings (e.g. `` ```rust ``) can never be closing fences, so
/// they never create ambiguity regardless of the outer fence's style.
fn max_inner_fence_length_of_char(
    lines: &[&str],
    opening_line: usize,
    opening_fence_len: usize,
    opening_char: char,
    target_char: char,
    list_fence_end: Option<ListFenceEnd>,
) -> usize {
    // The parser already distinguishes same-style literal text from the closer.
    if list_fence_end.is_some() && target_char == opening_char {
        return 0;
    }
    let mut max_len = 0usize;

    for (index, line) in lines.iter().enumerate().skip(opening_line + 1) {
        if list_fence_end.is_some_and(|end| index > end.line || (index == end.line && end.closed)) {
            break;
        }
        let marker = if list_fence_end.is_some() {
            parse_container_fence_marker(line)
        } else {
            parse_fence_marker(line)
        };
        let Some(marker) = marker else {
            continue;
        };

        // Stop at the closing fence of the outer block.
        if list_fence_end.is_none() && is_closing_fence(marker, opening_char, opening_fence_len) {
            break;
        }

        // Count only bare sequences (no info string). Lines with info strings
        // can never be closing fences per CommonMark and pose no ambiguity risk.
        if marker.fence_char == target_char && marker.rest.trim().is_empty() {
            max_len = max_len.max(marker.fence_len);
        }
    }

    max_len
}

impl Rule for MD048CodeFenceStyle {
    fn native_format_policy(&self) -> Option<crate::format_proof::NativeFormatPolicy> {
        (self.config == Default::default()).then_some(crate::format_proof::NativeFormatPolicy::for_rule::<Self>(48))
    }

    fn name(&self) -> &'static str {
        "MD048"
    }

    fn description(&self) -> &'static str {
        "Code fence style should be consistent"
    }

    fn category(&self) -> RuleCategory {
        RuleCategory::CodeBlock
    }

    fn check(&self, ctx: &crate::lint_context::LintContext) -> LintResult {
        let mut warnings = Vec::new();
        let ambiguity_limit = super::code_fence_utils::fence_ambiguity_limit(ctx);

        let target_style = self.effective_target_style(ctx);

        let lines = ctx.parser_lines();
        let mut in_code_block = false;
        let mut code_block_fence_char = '`';
        let mut code_block_fence_len = 0usize;
        // The fence length to use when writing the converted/lengthened closing fence.
        // May be longer than the original when inner fences require disambiguation by length.
        let mut converted_fence_len = 0usize;
        // True when the opening fence was already the correct style but its length is
        // ambiguous (interior has same-style fences of equal or greater length).
        let mut needs_lengthening = false;
        // A block's two fences are rewritten together or not at all: a closing
        // fence converted on its own no longer closes its opener, and the block
        // then runs to the end of the document. Each fence is reported on its
        // own line, though, so a directive naming only the opener filters out
        // half of the pair. Nothing between the fences can be a directive, so
        // the opener's line speaks for the whole block, as it does for MD046.
        let mut opening_fence_disabled = false;
        // Where the open block's opening fence was reported, if it was. The
        // fences are still reported one by one, and a consumer may apply the
        // fix of either warning alone, as an editor quick fix does. Each fix
        // therefore also carries the edit of the other fence.
        let mut opening_warning = None;
        let mut list_fence_end: Option<ListFenceEnd> = None;

        for filtered_line in ctx.filtered_lines().skip_front_matter() {
            let line_num = filtered_line.line_num - 1;
            if ambiguity_limit.is_some_and(|limit| ctx.lines[line_num].byte_offset >= limit) {
                break;
            }
            let line = lines[filtered_line.line_num - 1];
            if list_fence_end.is_some_and(|end| line_num > end.line) {
                in_code_block = false;
                list_fence_end = None;
            }
            // Skip lines inside Azure DevOps colon code fences.
            if ctx.is_in_colon_fence(ctx.lines[line_num].byte_offset) {
                continue;
            }

            // Skip lines inside MyST colon directives.
            if ctx.flavor.supports_myst_directives() && ctx.lines.get(line_num).is_some_and(|li| li.in_myst_directive) {
                continue;
            }

            let marker = if let Some(end) = list_fence_end {
                end.closer_on(line_num, line)
            } else if in_code_block {
                parse_fence_marker(line)
            } else {
                parse_fence_marker(line).or_else(|| parse_list_item_fence_marker(ctx, line_num, line))
            };
            let Some(marker) = marker else {
                continue;
            };

            let marker_offset = ctx.lines[line_num].byte_offset + marker.fence_start;
            if !in_code_block
                && (ctx.is_inside_template_code(marker_offset)
                    || ctx.is_inside_mdx_code(marker_offset)
                    || ctx.is_in_obsidian_comment(marker_offset))
            {
                continue;
            }

            // Skip MyST backtick directives (info string starts with {name})
            if ctx.flavor.supports_myst_directives()
                && !in_code_block
                && marker.fence_char == '`'
                && marker.rest.trim_start().starts_with('{')
            {
                continue;
            }
            let fence_char = marker.fence_char;
            let fence_len = marker.fence_len;
            // The fence is found in what the parser reads, and rewritten in what the
            // document says at the same offsets.
            let line = ctx.lines[line_num].content(ctx.content);
            let rest = &line[marker.fence_start + fence_len..];

            if !in_code_block {
                in_code_block = true;
                code_block_fence_char = fence_char;
                code_block_fence_len = fence_len;
                opening_fence_disabled = ctx.inline_config().is_rule_disabled(self.name(), line_num + 1);
                list_fence_end = native_list_fence_end(ctx, line_num, marker.fence_start);
                // A backtick fence cannot contain any backtick in its info string.
                let can_convert_block =
                    !(fence_char == '~' && target_style == CodeFenceStyle::Backtick && rest.contains('`'));
                let reported_before = warnings.len();

                let needs_conversion = needs_fence_conversion(fence_char, target_style);

                if needs_conversion {
                    let target_char = if target_style == CodeFenceStyle::Backtick {
                        '`'
                    } else {
                        '~'
                    };

                    // Compute how many target_char characters the converted fence needs.
                    // Must be strictly greater than any inner bare fence of the target style.
                    let prefix = &line[..marker.fence_start];
                    let max_inner = max_inner_fence_length_of_char(
                        &lines,
                        line_num,
                        fence_len,
                        fence_char,
                        target_char,
                        list_fence_end,
                    );
                    converted_fence_len = fence_len.max(max_inner + 1);
                    needs_lengthening = false;

                    // A leading tilde in the info string must not lengthen the new opener.
                    let separator = if rest.starts_with(target_char) { " " } else { "" };
                    let replacement = format!(
                        "{prefix}{}{separator}{rest}",
                        target_char.to_string().repeat(converted_fence_len)
                    );

                    let fence_start = marker.fence_start;
                    let fence_end = fence_start + fence_len;
                    let (start_line, start_col, end_line, end_col) =
                        calculate_match_range(line_num + 1, line, fence_start, fence_end - fence_start);

                    warnings.push(LintWarning {
                        rule_name: Some(self.name().to_string()),
                        message: format!(
                            "Code fence style: use {} instead of {}",
                            if target_style == CodeFenceStyle::Backtick {
                                "```"
                            } else {
                                "~~~"
                            },
                            if fence_char == '`' { "```" } else { "~~~" }
                        ),
                        line: start_line,
                        column: start_col,
                        end_line,
                        end_column: end_col,
                        severity: Severity::Warning,
                        fix: can_convert_block.then(|| {
                            Fix::new(
                                ctx.line_column_byte_range_with_length(line_num + 1, 1, line.len()),
                                replacement,
                            )
                        }),
                    });
                } else {
                    // No character conversion is required.
                    // Check for fence-length ambiguity:
                    // if the interior contains same-style bare fences of equal or greater
                    // length, the outer fence cannot be distinguished from an inner
                    // closing fence and must be made longer.
                    let prefix = &line[..marker.fence_start];
                    let max_inner = max_inner_fence_length_of_char(
                        &lines,
                        line_num,
                        fence_len,
                        fence_char,
                        fence_char,
                        list_fence_end,
                    );
                    if max_inner >= fence_len {
                        converted_fence_len = max_inner + 1;
                        needs_lengthening = true;

                        let replacement =
                            format!("{prefix}{}{rest}", fence_char.to_string().repeat(converted_fence_len));

                        let fence_start = marker.fence_start;
                        let fence_end = fence_start + fence_len;
                        let (start_line, start_col, end_line, end_col) =
                            calculate_match_range(line_num + 1, line, fence_start, fence_end - fence_start);

                        warnings.push(LintWarning {
                            rule_name: Some(self.name().to_string()),
                            message: format!(
                                "Code fence length is ambiguous: outer fence ({fence_len} {}) \
                                 contains interior fence sequences of equal length; \
                                 use {converted_fence_len}",
                                if fence_char == '`' { "backticks" } else { "tildes" },
                            ),
                            line: start_line,
                            column: start_col,
                            end_line,
                            end_column: end_col,
                            severity: Severity::Warning,
                            fix: Some(Fix::new(
                                ctx.line_column_byte_range_with_length(line_num + 1, 1, line.len()),
                                replacement,
                            )),
                        });
                    } else {
                        converted_fence_len = fence_len;
                        needs_lengthening = false;
                    }
                }
                opening_warning = (warnings.len() > reported_before).then_some(reported_before);
            } else {
                // Inside a code block — check if this is the closing fence.
                let is_closing = is_closing_fence(marker, code_block_fence_char, code_block_fence_len);

                if is_closing {
                    let needs_conversion = needs_fence_conversion(fence_char, target_style);

                    if (needs_conversion || needs_lengthening) && !opening_fence_disabled {
                        let target_char = if needs_conversion {
                            if target_style == CodeFenceStyle::Backtick {
                                '`'
                            } else {
                                '~'
                            }
                        } else {
                            fence_char
                        };

                        let prefix = &line[..marker.fence_start];
                        let replacement = format!(
                            "{prefix}{}{}",
                            target_char.to_string().repeat(converted_fence_len),
                            rest
                        );

                        let fence_start = marker.fence_start;
                        let fence_end = fence_start + fence_len;
                        let (start_line, start_col, end_line, end_col) =
                            calculate_match_range(line_num + 1, line, fence_start, fence_end - fence_start);

                        let message = if needs_conversion {
                            format!(
                                "Code fence style: use {} instead of {}",
                                if target_style == CodeFenceStyle::Backtick {
                                    "```"
                                } else {
                                    "~~~"
                                },
                                if fence_char == '`' { "```" } else { "~~~" }
                            )
                        } else {
                            format!(
                                "Code fence length is ambiguous: closing fence ({fence_len} {}) \
                                 must match the lengthened outer fence; use {converted_fence_len}",
                                if fence_char == '`' { "backticks" } else { "tildes" },
                            )
                        };

                        // An opening fence that cannot be converted has no fix,
                        // and then neither has its closing fence.
                        let closing_range = ctx.line_column_byte_range_with_length(line_num + 1, 1, line.len());
                        let fix = opening_warning
                            .and_then(|index| warnings[index].fix.as_mut())
                            .map(|opening| {
                                let opening_edit = Fix::new(opening.range.clone(), opening.replacement.to_string());
                                opening
                                    .additional_edits
                                    .push(Fix::new(closing_range.clone(), replacement.clone()));
                                Fix::with_additional_edits(closing_range, replacement, vec![opening_edit])
                            });

                        warnings.push(LintWarning {
                            rule_name: Some(self.name().to_string()),
                            message,
                            line: start_line,
                            column: start_col,
                            end_line,
                            end_column: end_col,
                            severity: Severity::Warning,
                            fix,
                        });
                    }

                    in_code_block = false;
                    list_fence_end = None;
                    code_block_fence_len = 0;
                    converted_fence_len = 0;
                    needs_lengthening = false;
                }
                // Lines inside the block that are not the closing fence are left alone.
            }
        }

        Ok(warnings)
    }

    /// Check if this rule should be skipped for performance
    fn should_skip(&self, ctx: &crate::lint_context::LintContext) -> bool {
        // Skip if content is empty or has no code fence markers
        ctx.content.is_empty() || (!ctx.likely_has_code() && !ctx.has_char('~'))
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
        crate::utils::fix_utils::apply_warning_fixes(ctx.content, &warnings)
            .map_err(crate::rule::LintError::InvalidInput)
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    crate::impl_rule_config_sections!(MD048Config);

    fn from_config(config: &crate::config::Config) -> Box<dyn Rule>
    where
        Self: Sized,
    {
        let rule_config = crate::rule_config_serde::load_rule_config::<MD048Config>(config);
        let style_explicit = option_is_explicit(config, "MD048", "style");

        Box::new(Self {
            config: rule_config,
            style_explicit,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lint_context::LintContext;

    #[test]
    fn obsidian_hidden_fences_neither_choose_the_style_nor_get_converted() {
        let content = "%%\n~~~text\nfirst\n~~~\n\n~~~\nsecond\n~~~\n%%\n\n```text\nreal\n```\n";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Obsidian, None);
        let rule = MD048CodeFenceStyle::new(CodeFenceStyle::Consistent);
        assert_eq!(rule.detect_style(&ctx), Some(CodeFenceStyle::Backtick));
        let rule = MD048CodeFenceStyle::new(CodeFenceStyle::Backtick);
        assert!(rule.check(&ctx).unwrap().is_empty());
        let rule = MD048CodeFenceStyle::new(CodeFenceStyle::Tilde);
        assert_eq!(rule.fix(&ctx).unwrap(), content.replace("```", "~~~"));
    }

    #[test]
    fn test_backtick_style_with_backticks() {
        let rule = MD048CodeFenceStyle::new(CodeFenceStyle::Backtick);
        let content = "```\ncode\n```";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        assert_eq!(result.len(), 0);
    }

    #[test]
    fn test_backtick_style_with_tildes() {
        let rule = MD048CodeFenceStyle::new(CodeFenceStyle::Backtick);
        let content = "~~~\ncode\n~~~";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        assert_eq!(result.len(), 2); // Opening and closing fence
        assert!(result[0].message.contains("use ``` instead of ~~~"));
        assert_eq!(result[0].line, 1);
        assert_eq!(result[1].line, 3);
    }

    #[test]
    fn test_tilde_style_with_tildes() {
        let rule = MD048CodeFenceStyle::new(CodeFenceStyle::Tilde);
        let content = "~~~\ncode\n~~~";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        assert_eq!(result.len(), 0);
    }

    #[test]
    fn test_tilde_style_with_backticks() {
        let rule = MD048CodeFenceStyle::new(CodeFenceStyle::Tilde);
        let content = "```\ncode\n```";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        assert_eq!(result.len(), 2); // Opening and closing fence
        assert!(result[0].message.contains("use ~~~ instead of ```"));
    }

    #[test]
    fn test_mdg_overrides_tilde_style_to_backtick() {
        // A Gherkin Doc String is only ever a backtick fence, so a
        // configuration demanding tilde fences cannot be satisfied in this
        // flavor. MDG does not adopt it: a Doc String keeps its backticks and a
        // tilde fence is still corrected into one.
        let backticks = "# Feature: Checkout\n\n## Scenario: Purchase\n\n* Given a JSON payload\n\n  ```json\n  {\"ok\": true}\n  ```";
        let tildes =
            "# Feature: Checkout\n\n## Scenario: Purchase\n\n* Given a rendered example\n\n  ~~~text\n  example\n  ~~~";

        let rule = MD048CodeFenceStyle::new(CodeFenceStyle::Tilde);
        let ctx = LintContext::new(backticks, crate::config::MarkdownFlavor::MDG, None);
        assert!(rule.check(&ctx).unwrap().is_empty());
        assert_eq!(rule.fix(&ctx).unwrap(), backticks);

        let ctx = LintContext::new(tildes, crate::config::MarkdownFlavor::MDG, None);
        assert_eq!(rule.check(&ctx).unwrap().len(), 2, "the opening and closing fence");
        let fixed = rule.fix(&ctx).unwrap();
        assert_eq!(
            fixed,
            "# Feature: Checkout\n\n## Scenario: Purchase\n\n* Given a rendered example\n\n  ```text\n  example\n  ```"
        );

        let fixed_ctx = LintContext::new(&fixed, crate::config::MarkdownFlavor::MDG, None);
        assert!(rule.check(&fixed_ctx).unwrap().is_empty());
        assert_eq!(rule.fix(&fixed_ctx).unwrap(), fixed, "MDG fix should be idempotent");

        // Standard honours `tilde` exactly as before, in both directions.
        let standard_ctx = LintContext::new(backticks, crate::config::MarkdownFlavor::Standard, None);
        assert_eq!(rule.check(&standard_ctx).unwrap().len(), 2);
        assert!(rule.fix(&standard_ctx).unwrap().contains("~~~json"));

        let standard_ctx = LintContext::new(tildes, crate::config::MarkdownFlavor::Standard, None);
        assert!(rule.check(&standard_ctx).unwrap().is_empty());
        assert_eq!(rule.fix(&standard_ctx).unwrap(), tildes);
    }

    #[test]
    fn test_mdg_applies_backtick_style() {
        // The explicit backtick style is the one MDG can satisfy, so it is
        // applied unchanged.
        let tildes =
            "# Feature: Checkout\n\n## Scenario: Purchase\n\n* Given a rendered example\n\n  ~~~text\n  example\n  ~~~";

        let rule = MD048CodeFenceStyle::new(CodeFenceStyle::Backtick);
        let ctx = LintContext::new(tildes, crate::config::MarkdownFlavor::MDG, None);
        assert_eq!(rule.check(&ctx).unwrap().len(), 2, "the opening and closing fence");
        assert_eq!(
            rule.fix(&ctx).unwrap(),
            "# Feature: Checkout\n\n## Scenario: Purchase\n\n* Given a rendered example\n\n  ```text\n  example\n  ```"
        );
    }

    #[test]
    fn test_mdg_tilde_style_still_disambiguates_fence_length() {
        // The override decides which marker MD048 converges on; it does not
        // touch the length arithmetic that keeps a converted outer fence from
        // being closed by an interior one.
        let rule = MD048CodeFenceStyle::new(CodeFenceStyle::Tilde);
        let content = "# Feature: Checkout\n\n## Scenario: Purchase\n\n* Given a rendered example\n\n~~~\n```rust\ncode\n```\n~~~";

        let mdg_ctx = LintContext::new(content, crate::config::MarkdownFlavor::MDG, None);
        let fixed = rule.fix(&mdg_ctx).unwrap();
        assert_eq!(
            fixed,
            "# Feature: Checkout\n\n## Scenario: Purchase\n\n* Given a rendered example\n\n````\n```rust\ncode\n```\n````"
        );

        let fixed_ctx = LintContext::new(&fixed, crate::config::MarkdownFlavor::MDG, None);
        assert!(rule.check(&fixed_ctx).unwrap().is_empty());

        // Standard honours `tilde`: the outer fence is already a tilde fence,
        // so nothing is converted or lengthened.
        let standard_ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        assert!(rule.check(&standard_ctx).unwrap().is_empty());
        assert_eq!(rule.fix(&standard_ctx).unwrap(), content);
    }

    #[test]
    fn test_from_config_records_whether_style_was_configured() {
        // The MDG override applies either way, but the warning is only for a
        // style the user actually asked for, so a configured style has to be
        // told apart from a defaulted one.
        use crate::config::Config;
        use std::collections::BTreeMap;

        let mut values = BTreeMap::new();
        values.insert("style".to_string(), toml::Value::String("tilde".to_string()));
        let mut config = Config::default();
        config.rules.insert(
            "MD048".to_string(),
            crate::config::RuleConfig { severity: None, values },
        );

        let configured = MD048CodeFenceStyle::from_config(&config);
        let configured = configured.as_any().downcast_ref::<MD048CodeFenceStyle>().unwrap();
        assert_eq!(configured.config.style, CodeFenceStyle::Tilde);
        assert!(configured.style_explicit);

        let defaulted = MD048CodeFenceStyle::from_config(&Config::default());
        let defaulted = defaulted.as_any().downcast_ref::<MD048CodeFenceStyle>().unwrap();
        assert!(!defaulted.style_explicit);

        // The override does not depend on the warning: a defaulted `tilde` is
        // enforced as backtick just the same.
        let tilde = MD048CodeFenceStyle::from_config_struct(MD048Config {
            style: CodeFenceStyle::Tilde,
        });
        let content = "# Feature: F\n\n~~~text\nexample\n~~~";
        let mdg_ctx = LintContext::new(content, crate::config::MarkdownFlavor::MDG, None);
        assert_eq!(tilde.fix(&mdg_ctx).unwrap(), "# Feature: F\n\n```text\nexample\n```");
    }

    #[test]
    fn test_mdg_consistent_fence_style_ignores_tilde_prevalence() {
        // Standard resolves `consistent` by prevalence (tilde wins here); MDG
        // always resolves it to backtick.
        let rule = MD048CodeFenceStyle::new(CodeFenceStyle::Consistent);
        let content = "# Feature: Checkout\n\n~~~text\nfirst example\n~~~\n\n~~~text\nsecond example\n~~~\n\n## Scenario: Purchase\n\n* Given a JSON payload\n\n  ```json\n  {\"ok\": true}\n  ```";

        let standard_ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        assert_eq!(rule.detect_style(&standard_ctx), Some(CodeFenceStyle::Tilde));

        let mdg_ctx = LintContext::new(content, crate::config::MarkdownFlavor::MDG, None);
        let warnings = rule.check(&mdg_ctx).unwrap();
        assert_eq!(warnings.len(), 4, "two tilde blocks, each with two fence lines");
        assert!(
            warnings
                .iter()
                .all(|warning| warning.message.contains("use ``` instead of ~~~"))
        );

        let fixed = rule.fix(&mdg_ctx).unwrap();
        assert!(!fixed.contains("~~~"), "MDG must convert every fence: {fixed:?}");

        let fixed_ctx = LintContext::new(&fixed, crate::config::MarkdownFlavor::MDG, None);
        assert!(rule.check(&fixed_ctx).unwrap().is_empty());
        assert_eq!(rule.fix(&fixed_ctx).unwrap(), fixed, "MDG fix should be idempotent");
    }

    #[test]
    fn test_consistent_style_tie_prefers_backtick() {
        let rule = MD048CodeFenceStyle::new(CodeFenceStyle::Consistent);
        // One backtick fence and one tilde fence - tie should prefer backticks
        let content = "```\ncode\n```\n\n~~~\nmore code\n~~~";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        // Backticks win due to tie-breaker, so tildes should be flagged
        assert_eq!(result.len(), 2);
        assert_eq!(result[0].line, 5);
        assert_eq!(result[1].line, 7);
    }

    #[test]
    fn test_consistent_style_tilde_most_prevalent() {
        let rule = MD048CodeFenceStyle::new(CodeFenceStyle::Consistent);
        // Two tilde fences and one backtick fence - tildes are most prevalent
        let content = "~~~\ncode\n~~~\n\n```\nmore code\n```\n\n~~~\neven more\n~~~";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        // Tildes are most prevalent, so backticks should be flagged
        assert_eq!(result.len(), 2);
        assert_eq!(result[0].line, 5);
        assert_eq!(result[1].line, 7);
    }

    #[test]
    fn test_detect_style_backtick() {
        let rule = MD048CodeFenceStyle::new(CodeFenceStyle::Consistent);
        let ctx = LintContext::new("```\ncode\n```", crate::config::MarkdownFlavor::Standard, None);
        let style = rule.detect_style(&ctx);

        assert_eq!(style, Some(CodeFenceStyle::Backtick));
    }

    #[test]
    fn test_detect_style_tilde() {
        let rule = MD048CodeFenceStyle::new(CodeFenceStyle::Consistent);
        let ctx = LintContext::new("~~~\ncode\n~~~", crate::config::MarkdownFlavor::Standard, None);
        let style = rule.detect_style(&ctx);

        assert_eq!(style, Some(CodeFenceStyle::Tilde));
    }

    #[test]
    fn test_detect_style_none() {
        let rule = MD048CodeFenceStyle::new(CodeFenceStyle::Consistent);
        let ctx = LintContext::new("No code fences here", crate::config::MarkdownFlavor::Standard, None);
        let style = rule.detect_style(&ctx);

        assert_eq!(style, None);
    }

    #[test]
    fn test_fix_backticks_to_tildes() {
        let rule = MD048CodeFenceStyle::new(CodeFenceStyle::Tilde);
        let content = "```\ncode\n```";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let fixed = rule.fix(&ctx).unwrap();

        assert_eq!(fixed, "~~~\ncode\n~~~");
    }

    #[test]
    fn test_fix_tildes_to_backticks() {
        let rule = MD048CodeFenceStyle::new(CodeFenceStyle::Backtick);
        let content = "~~~\ncode\n~~~";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let fixed = rule.fix(&ctx).unwrap();

        assert_eq!(fixed, "```\ncode\n```");
    }

    #[test]
    fn test_fix_preserves_fence_length() {
        let rule = MD048CodeFenceStyle::new(CodeFenceStyle::Tilde);
        let content = "````\ncode with backtick\n```\ncode\n````";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let fixed = rule.fix(&ctx).unwrap();

        assert_eq!(fixed, "~~~~\ncode with backtick\n```\ncode\n~~~~");
    }

    #[test]
    fn test_fix_preserves_language_info() {
        let rule = MD048CodeFenceStyle::new(CodeFenceStyle::Backtick);
        let content = "~~~rust\nfn main() {}\n~~~";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let fixed = rule.fix(&ctx).unwrap();

        assert_eq!(fixed, "```rust\nfn main() {}\n```");
    }

    #[test]
    fn test_indented_code_fences() {
        let rule = MD048CodeFenceStyle::new(CodeFenceStyle::Tilde);
        let content = "  ```\n  code\n  ```";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        assert_eq!(result.len(), 2);
    }

    #[test]
    fn test_fix_indented_fences() {
        let rule = MD048CodeFenceStyle::new(CodeFenceStyle::Tilde);
        let content = "  ```\n  code\n  ```";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let fixed = rule.fix(&ctx).unwrap();

        assert_eq!(fixed, "  ~~~\n  code\n  ~~~");
    }

    #[test]
    fn test_nested_fences_not_changed() {
        let rule = MD048CodeFenceStyle::new(CodeFenceStyle::Tilde);
        let content = "```\ncode with ``` inside\n```";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let fixed = rule.fix(&ctx).unwrap();

        assert_eq!(fixed, "~~~\ncode with ``` inside\n~~~");
    }

    #[test]
    fn test_multiple_code_blocks() {
        let rule = MD048CodeFenceStyle::new(CodeFenceStyle::Backtick);
        let content = "~~~\ncode1\n~~~\n\nText\n\n~~~python\ncode2\n~~~";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        assert_eq!(result.len(), 4); // 2 opening + 2 closing fences
    }

    #[test]
    fn test_empty_content() {
        let rule = MD048CodeFenceStyle::new(CodeFenceStyle::Backtick);
        let content = "";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        assert_eq!(result.len(), 0);
    }

    #[test]
    fn test_preserve_trailing_newline() {
        let rule = MD048CodeFenceStyle::new(CodeFenceStyle::Backtick);
        let content = "~~~\ncode\n~~~\n";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let fixed = rule.fix(&ctx).unwrap();

        assert_eq!(fixed, "```\ncode\n```\n");
    }

    #[test]
    fn test_no_trailing_newline() {
        let rule = MD048CodeFenceStyle::new(CodeFenceStyle::Backtick);
        let content = "~~~\ncode\n~~~";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let fixed = rule.fix(&ctx).unwrap();

        assert_eq!(fixed, "```\ncode\n```");
    }

    #[test]
    fn test_default_config() {
        let rule = MD048CodeFenceStyle::new(CodeFenceStyle::Consistent);
        let (name, _config) = rule.default_config_section().unwrap();
        assert_eq!(name, "MD048");
    }

    /// Tilde outer fence containing backtick inner fence: converting to backtick
    /// style must use a longer fence (4 backticks) to preserve valid nesting.
    #[test]
    fn test_tilde_outer_with_backtick_inner_uses_longer_fence() {
        let rule = MD048CodeFenceStyle::new(CodeFenceStyle::Backtick);
        let content = "~~~text\n```rust\ncode\n```\n~~~";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let fixed = rule.fix(&ctx).unwrap();

        // The outer fence must be 4 backticks to disambiguate from the inner 3-backtick fences.
        assert_eq!(fixed, "````text\n```rust\ncode\n```\n````");
    }

    /// check() warns about the outer tilde fences and the fix replacements use the
    /// correct (longer) fence length.
    #[test]
    fn test_check_tilde_outer_with_backtick_inner_warns_with_correct_replacement() {
        let rule = MD048CodeFenceStyle::new(CodeFenceStyle::Backtick);
        let content = "~~~text\n```rust\ncode\n```\n~~~";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let warnings = rule.check(&ctx).unwrap();

        // Only the outer tilde fences are warned about; inner backtick fences are untouched.
        assert_eq!(warnings.len(), 2);
        let open_fix = warnings[0].fix.as_ref().unwrap();
        let close_fix = warnings[1].fix.as_ref().unwrap();
        assert_eq!(open_fix.replacement, "````text");
        assert_eq!(close_fix.replacement, "````");
    }

    /// When the inner backtick fences use 4 backticks, the outer converted fence
    /// must use at least 5.
    #[test]
    fn test_tilde_outer_with_longer_backtick_inner() {
        let rule = MD048CodeFenceStyle::new(CodeFenceStyle::Backtick);
        let content = "~~~text\n````rust\ncode\n````\n~~~";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let fixed = rule.fix(&ctx).unwrap();

        assert_eq!(fixed, "`````text\n````rust\ncode\n````\n`````");
    }

    /// Backtick outer fence containing tilde inner fence: converting to tilde
    /// style must use a longer tilde fence.
    #[test]
    fn test_backtick_outer_with_tilde_inner_uses_longer_fence() {
        let rule = MD048CodeFenceStyle::new(CodeFenceStyle::Tilde);
        let content = "```text\n~~~rust\ncode\n~~~\n```";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let fixed = rule.fix(&ctx).unwrap();

        assert_eq!(fixed, "~~~~text\n~~~rust\ncode\n~~~\n~~~~");
    }

    // -----------------------------------------------------------------------
    // Fence-length ambiguity detection
    // -----------------------------------------------------------------------

    /// A backtick block containing only an info-string interior sequence (not bare)
    /// is NOT ambiguous: info-string sequences cannot be closing fences per CommonMark,
    /// so the bare ``` at line 3 is simply the closing fence — no lengthening needed.
    #[test]
    fn test_info_string_interior_not_ambiguous() {
        let rule = MD048CodeFenceStyle::new(CodeFenceStyle::Backtick);
        // line 0: ```text   ← opens block (len=3, info="text")
        // line 1: ```rust   ← interior content, has info "rust" → cannot close outer
        // line 2: code
        // line 3: ```       ← bare, len=3 >= 3 → closes block 1 (per CommonMark)
        // line 4: ```       ← orphaned second block
        let content = "```text\n```rust\ncode\n```\n```";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let warnings = rule.check(&ctx).unwrap();

        // No ambiguity: ```rust cannot close the outer, and the bare ``` IS the
        // unambiguous closing fence. No lengthening needed.
        assert_eq!(warnings.len(), 0, "expected 0 warnings, got {warnings:?}");
    }

    /// fix() leaves a block with only info-string interior sequences unchanged.
    #[test]
    fn test_info_string_interior_fix_unchanged() {
        let rule = MD048CodeFenceStyle::new(CodeFenceStyle::Backtick);
        let content = "```text\n```rust\ncode\n```\n```";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let fixed = rule.fix(&ctx).unwrap();

        // No conversion needed (already backtick), no lengthening needed → unchanged.
        assert_eq!(fixed, content);
    }

    /// Same for tilde style: an info-string tilde interior is not ambiguous.
    #[test]
    fn test_tilde_info_string_interior_not_ambiguous() {
        let rule = MD048CodeFenceStyle::new(CodeFenceStyle::Tilde);
        let content = "~~~text\n~~~rust\ncode\n~~~\n~~~";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let fixed = rule.fix(&ctx).unwrap();

        // ~~~rust cannot close outer (has info); ~~~ IS the closing fence → unchanged.
        assert_eq!(fixed, content);
    }

    /// No warning when the outer fence is already longer than any interior fence.
    #[test]
    fn test_no_ambiguity_when_outer_is_longer() {
        let rule = MD048CodeFenceStyle::new(CodeFenceStyle::Backtick);
        let content = "````text\n```rust\ncode\n```\n````";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let warnings = rule.check(&ctx).unwrap();

        assert_eq!(
            warnings.len(),
            0,
            "should have no warnings when outer is already longer"
        );
    }

    /// An outer block containing a longer info-string sequence and a bare closing
    /// fence is not ambiguous: the bare closing fence closes the outer normally,
    /// and the info-string sequence is just content.
    #[test]
    fn test_longer_info_string_interior_not_ambiguous() {
        let rule = MD048CodeFenceStyle::new(CodeFenceStyle::Backtick);
        // line 0: ```text    ← opens block (len=3, info="text")
        // line 1: `````rust  ← interior, 5 backticks with info → cannot close outer
        // line 2: code
        // line 3: `````      ← bare, len=5 >= 3, no info → closes block 1
        // line 4: ```        ← orphaned second block
        let content = "```text\n`````rust\ncode\n`````\n```";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let fixed = rule.fix(&ctx).unwrap();

        // `````rust cannot close the outer. ````` IS the closing fence. No lengthening.
        assert_eq!(fixed, content);
    }

    /// Consistent style: info-string interior sequences are not ambiguous.
    #[test]
    fn test_info_string_interior_consistent_style_no_warning() {
        let rule = MD048CodeFenceStyle::new(CodeFenceStyle::Consistent);
        let content = "```text\n```rust\ncode\n```\n```";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let warnings = rule.check(&ctx).unwrap();

        assert_eq!(warnings.len(), 0);
    }

    // -----------------------------------------------------------------------
    // Cross-style conversion: bare-only inner sequence counting
    // -----------------------------------------------------------------------

    /// Cross-style conversion where outer has NO info string: interior info-string
    /// sequences are not counted, only bare sequences are.
    #[test]
    fn test_cross_style_bare_inner_requires_lengthening() {
        let rule = MD048CodeFenceStyle::new(CodeFenceStyle::Backtick);
        // Outer tilde fence (no info). Interior has a 5-backtick info-string sequence
        // AND a 3-backtick bare sequence. Only the bare sequence (len=3) is counted
        // → outer becomes 4, not 6.
        let content = "~~~\n`````rust\ncode\n```\n~~~";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let fixed = rule.fix(&ctx).unwrap();

        // 4 backticks (bare seq len=3 → 3+1=4). The 5-backtick info-string seq is
        // not counted since it cannot be a closing fence.
        assert_eq!(fixed, "````\n`````rust\ncode\n```\n````");
    }

    /// Cross-style conversion where outer HAS an info string but interior has only
    /// info-string sequences: no bare inner sequences means no lengthening needed.
    /// The outer converts at its natural length.
    #[test]
    fn test_cross_style_info_only_interior_no_lengthening() {
        let rule = MD048CodeFenceStyle::new(CodeFenceStyle::Backtick);
        // Outer tilde fence (info "text"). Interior has only info-string backtick
        // sequences — no bare closing sequence. Info-string sequences cannot be
        // closing fences, so no lengthening is needed → outer converts at len=3.
        let content = "~~~text\n```rust\nexample\n```rust\n~~~";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let fixed = rule.fix(&ctx).unwrap();

        assert_eq!(fixed, "```text\n```rust\nexample\n```rust\n```");
    }

    /// Same-style block where outer has an info string but interior contains only
    /// bare sequences SHORTER than the outer fence: no ambiguity, no warning.
    #[test]
    fn test_same_style_info_outer_shorter_bare_interior_no_warning() {
        let rule = MD048CodeFenceStyle::new(CodeFenceStyle::Backtick);
        // Outer is 4 backticks with info "text". Interior shows raw fence syntax
        // (3-backtick bare lines). These are shorter than outer (3 < 4) so they
        // cannot close the outer block → no ambiguity.
        let content = "````text\n```\nshowing raw fence\n```\n````";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let warnings = rule.check(&ctx).unwrap();

        assert_eq!(
            warnings.len(),
            0,
            "shorter bare interior sequences cannot close a 4-backtick outer"
        );
    }

    /// Same-style block where outer has NO info string and interior has shorter
    /// bare sequences: no ambiguity, no warning.
    #[test]
    fn test_same_style_no_info_outer_shorter_bare_interior_no_warning() {
        let rule = MD048CodeFenceStyle::new(CodeFenceStyle::Backtick);
        // Outer is 4 backticks (no info). Interior has 3-backtick bare sequences.
        // 3 < 4 → they cannot close the outer block → no ambiguity.
        let content = "````\n```\nsome code\n```\n````";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let warnings = rule.check(&ctx).unwrap();

        assert_eq!(
            warnings.len(),
            0,
            "shorter bare interior sequences cannot close a 4-backtick outer (no info)"
        );
    }

    /// Regression: over-indented inner same-style sequence (4 spaces) is content,
    /// not a closing fence, and must not trigger ambiguity warnings.
    #[test]
    fn test_overindented_inner_sequence_not_ambiguous() {
        let rule = MD048CodeFenceStyle::new(CodeFenceStyle::Backtick);
        let content = "```text\n    ```\ncode\n```";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let warnings = rule.check(&ctx).unwrap();
        let fixed = rule.fix(&ctx).unwrap();

        assert_eq!(warnings.len(), 0, "over-indented inner fence should not warn");
        assert_eq!(fixed, content, "over-indented inner fence should remain unchanged");
    }

    /// Regression: when converting outer style, over-indented same-style content
    /// lines must not be mistaken for an outer closing fence.
    #[test]
    fn test_conversion_ignores_overindented_inner_sequence_for_closing_detection() {
        let rule = MD048CodeFenceStyle::new(CodeFenceStyle::Backtick);
        let content = "~~~text\n    ~~~\n```rust\ncode\n```\n~~~";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let fixed = rule.fix(&ctx).unwrap();

        assert_eq!(fixed, "````text\n    ~~~\n```rust\ncode\n```\n````");
    }

    /// CommonMark: a top-level fence marker indented 4 spaces is an indented code
    /// block line, not a fenced code block marker, so MD048 should ignore it.
    #[test]
    fn test_top_level_four_space_fence_marker_is_ignored() {
        let rule = MD048CodeFenceStyle::new(CodeFenceStyle::Tilde);
        let content = "    ```\n    code\n    ```";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let warnings = rule.check(&ctx).unwrap();
        let fixed = rule.fix(&ctx).unwrap();

        assert_eq!(warnings.len(), 0);
        assert_eq!(fixed, content);
    }

    // -----------------------------------------------------------------------
    // Roundtrip safety tests: fix() output must produce 0 violations
    // -----------------------------------------------------------------------

    /// Helper: apply fix, then re-check and assert zero violations remain.
    fn assert_fix_roundtrip(rule: &MD048CodeFenceStyle, content: &str) {
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let fixed = rule.fix(&ctx).unwrap();
        let ctx2 = LintContext::new(&fixed, crate::config::MarkdownFlavor::Standard, None);
        let remaining = rule.check(&ctx2).unwrap();
        assert!(
            remaining.is_empty(),
            "After fix, expected 0 violations but got {}.\nOriginal:\n{content}\nFixed:\n{fixed}\nRemaining: {remaining:?}",
            remaining.len(),
        );
    }

    #[test]
    fn test_roundtrip_backticks_to_tildes() {
        let rule = MD048CodeFenceStyle::new(CodeFenceStyle::Tilde);
        assert_fix_roundtrip(&rule, "```\ncode\n```");
    }

    #[test]
    fn test_roundtrip_tildes_to_backticks() {
        let rule = MD048CodeFenceStyle::new(CodeFenceStyle::Backtick);
        assert_fix_roundtrip(&rule, "~~~\ncode\n~~~");
    }

    #[test]
    fn test_roundtrip_mixed_fences_consistent() {
        let rule = MD048CodeFenceStyle::new(CodeFenceStyle::Consistent);
        assert_fix_roundtrip(&rule, "```\ncode\n```\n\n~~~\nmore code\n~~~");
    }

    #[test]
    fn test_roundtrip_with_info_string() {
        let rule = MD048CodeFenceStyle::new(CodeFenceStyle::Backtick);
        assert_fix_roundtrip(&rule, "~~~rust\nfn main() {}\n~~~");
    }

    #[test]
    fn test_roundtrip_longer_fences() {
        let rule = MD048CodeFenceStyle::new(CodeFenceStyle::Tilde);
        assert_fix_roundtrip(&rule, "`````\ncode\n`````");
    }

    #[test]
    fn test_roundtrip_nested_inner_fences() {
        let rule = MD048CodeFenceStyle::new(CodeFenceStyle::Backtick);
        assert_fix_roundtrip(&rule, "~~~text\n```rust\ncode\n```\n~~~");
    }

    #[test]
    fn test_roundtrip_indented_fences() {
        let rule = MD048CodeFenceStyle::new(CodeFenceStyle::Tilde);
        assert_fix_roundtrip(&rule, "  ```\n  code\n  ```");
    }

    #[test]
    fn test_roundtrip_multiple_blocks() {
        let rule = MD048CodeFenceStyle::new(CodeFenceStyle::Backtick);
        assert_fix_roundtrip(&rule, "~~~\ncode1\n~~~\n\nText\n\n~~~python\ncode2\n~~~");
    }

    #[test]
    fn test_roundtrip_fence_length_ambiguity() {
        let rule = MD048CodeFenceStyle::new(CodeFenceStyle::Backtick);
        assert_fix_roundtrip(&rule, "~~~\n`````rust\ncode\n```\n~~~");
    }

    #[test]
    fn test_roundtrip_trailing_newline() {
        let rule = MD048CodeFenceStyle::new(CodeFenceStyle::Backtick);
        assert_fix_roundtrip(&rule, "~~~\ncode\n~~~\n");
    }

    #[test]
    fn test_roundtrip_tilde_outer_longer_backtick_inner() {
        let rule = MD048CodeFenceStyle::new(CodeFenceStyle::Backtick);
        assert_fix_roundtrip(&rule, "~~~text\n````rust\ncode\n````\n~~~");
    }

    #[test]
    fn test_roundtrip_backtick_outer_tilde_inner() {
        let rule = MD048CodeFenceStyle::new(CodeFenceStyle::Tilde);
        assert_fix_roundtrip(&rule, "```text\n~~~rust\ncode\n~~~\n```");
    }

    #[test]
    fn test_roundtrip_consistent_tilde_prevalent() {
        let rule = MD048CodeFenceStyle::new(CodeFenceStyle::Consistent);
        assert_fix_roundtrip(&rule, "~~~\ncode\n~~~\n\n```\nmore code\n```\n\n~~~\neven more\n~~~");
    }

    /// The combined MD013+MD048 fix must be idempotent: applying the fix twice
    /// must produce the same result as applying it once, and must not introduce
    /// double blank lines (MD012).
    #[test]
    fn test_fix_idempotent_no_double_blanks_with_nested_fences() {
        use crate::fix_coordinator::FixCoordinator;
        use crate::rules::Rule;
        use crate::rules::md013_line_length::MD013LineLength;

        // This is the exact pattern that caused double blank lines when MD048 and
        // MD013 were applied together: a tilde outer fence with an inner backtick
        // fence inside a list item that is too long.
        let content = "\
- **edition**: Rust edition to use by default for the code snippets. Default is `\"2015\"`. \
Individual code blocks can be controlled with the `edition2015`, `edition2018`, `edition2021` \
or `edition2024` annotations, such as:

  ~~~text
  ```rust,edition2015
  // This only works in 2015.
  let try = true;
  ```
  ~~~

### Build options
";
        let rules: Vec<Box<dyn Rule>> = vec![
            Box::new(MD013LineLength::new(80, false, false, false, true)),
            Box::new(MD048CodeFenceStyle::new(CodeFenceStyle::Backtick)),
        ];

        let mut first_pass = content.to_string();
        let coordinator = FixCoordinator::new();
        coordinator
            .apply_fixes_iterative(&rules, &[], &mut first_pass, &Default::default(), 10, None)
            .expect("fix should not fail");

        // No double blank lines after first pass.
        let lines: Vec<&str> = first_pass.lines().collect();
        for i in 0..lines.len().saturating_sub(1) {
            assert!(
                !(lines[i].is_empty() && lines[i + 1].is_empty()),
                "Double blank at lines {},{} after first pass:\n{first_pass}",
                i + 1,
                i + 2
            );
        }

        // Second pass must produce identical output (idempotent).
        let mut second_pass = first_pass.clone();
        let rules2: Vec<Box<dyn Rule>> = vec![
            Box::new(MD013LineLength::new(80, false, false, false, true)),
            Box::new(MD048CodeFenceStyle::new(CodeFenceStyle::Backtick)),
        ];
        let coordinator2 = FixCoordinator::new();
        coordinator2
            .apply_fixes_iterative(&rules2, &[], &mut second_pass, &Default::default(), 10, None)
            .expect("fix should not fail");

        assert_eq!(
            first_pass, second_pass,
            "Fix is not idempotent:\nFirst pass:\n{first_pass}\nSecond pass:\n{second_pass}"
        );
    }

    #[test]
    fn test_front_matter_fence_does_not_drive_style_detection() {
        // A complete fence pair inside front matter must not influence consistent
        // style detection. The only real (body) fence is tilde, so the document is
        // self-consistent; counting the front-matter backtick pair would flip the
        // detected style to backtick and wrongly flag the body.
        let rule = MD048CodeFenceStyle::new(CodeFenceStyle::Consistent);
        let content = "---\ndescription: |\n  ```\n  code\n  ```\n---\n\n~~~python\nprint(\"hi\")\n~~~\n";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "front-matter fence must not drive style detection, got: {result:?}"
        );
    }
}

#[cfg(test)]
mod incompatible_info_tests {
    use super::*;
    use crate::lint_context::LintContext;

    #[test]
    fn md048_backtick_info_keeps_tilde_fences_without_unsafe_fixes() {
        let rule = MD048CodeFenceStyle::new(CodeFenceStyle::Backtick);
        for info in ["foo `bar`", r"foo \`bar\`", "`foo", "foo`", "``foo", "内容 `code`"] {
            for fence in ["~~~", "~~~~~"] {
                for ending in ["\n", "\r\n"] {
                    let source = format!("{fence}{info}{ending}literal code{ending}{fence}{ending}");
                    let ctx = LintContext::new(&source, MarkdownFlavor::Standard, None);
                    let warnings = rule.check(&ctx).unwrap();
                    assert_eq!(warnings.len(), 2, "{source}");
                    assert!(warnings.iter().all(|warning| warning.fix.is_none()), "{warnings:?}");
                    assert_eq!(rule.fix(&ctx).unwrap(), source);
                }
            }
        }
    }

    #[test]
    fn md048_safe_fences_after_incompatible_info_still_convert() {
        let rule = MD048CodeFenceStyle::new(CodeFenceStyle::Backtick);
        let source = "~~~foo `bar`\nfirst\n~~~\n\n~~~text\nsecond\n~~~\n";
        let expected = "~~~foo `bar`\nfirst\n~~~\n\n```text\nsecond\n```\n";
        let ctx = LintContext::new(source, MarkdownFlavor::Standard, None);
        let warnings = rule.check(&ctx).unwrap();
        assert_eq!(warnings.len(), 4);
        assert!(warnings[..2].iter().all(|warning| warning.fix.is_none()));
        assert!(warnings[2..].iter().all(|warning| warning.fix.is_some()));
        assert_eq!(rule.fix(&ctx).unwrap(), expected);
        let ctx = LintContext::new(expected, MarkdownFlavor::Standard, None);
        assert_eq!(rule.fix(&ctx).unwrap(), expected);
    }

    #[test]
    fn md048_unclosed_incompatible_tilde_fence_is_preserved() {
        let source = "~~~foo `bar`\nfirst\n```\nrest\n";
        let rule = MD048CodeFenceStyle::new(CodeFenceStyle::Backtick);
        let ctx = LintContext::new(source, MarkdownFlavor::Standard, None);
        assert_eq!(rule.check(&ctx).unwrap().len(), 1);
        assert!(rule.check(&ctx).unwrap()[0].fix.is_none());
        assert_eq!(rule.fix(&ctx).unwrap(), source);
    }
}

#[cfg(test)]
mod list_fence_content_tests {
    use super::*;
    use crate::lint_context::LintContext;

    #[test]
    fn md048_list_fences_account_for_container_indented_inner_markers() {
        for (opening, target, style) in [('~', '`', CodeFenceStyle::Backtick), ('`', '~', CodeFenceStyle::Tilde)] {
            let rule = MD048CodeFenceStyle::new(style);
            for opener_indent in [2, 3] {
                for inner_indent in [4, 5, 6, 10] {
                    for inner_length in [3, 5] {
                        let prefix = " ".repeat(opener_indent);
                        let inner_prefix = " ".repeat(inner_indent);
                        let fence = opening.to_string().repeat(3);
                        let inner = target.to_string().repeat(inner_length);
                        let source = format!(
                            "- item\n\n{prefix}{fence}text\n{inner_prefix}{inner}\n{prefix}literal code\n{inner_prefix}{inner}\n{prefix}{fence}\n"
                        );
                        let ctx = LintContext::new(&source, MarkdownFlavor::Standard, None);
                        let fixed = rule.fix(&ctx).unwrap();
                        let blocks = |content: &str| {
                            pulldown_cmark::Parser::new(content)
                                .filter_map(|event| match event {
                                    pulldown_cmark::Event::Start(pulldown_cmark::Tag::CodeBlock(kind)) => {
                                        Some(format!("{kind:?}"))
                                    }
                                    pulldown_cmark::Event::Text(text) => Some(text.to_string()),
                                    _ => None,
                                })
                                .collect::<Vec<_>>()
                        };
                        assert_eq!(
                            blocks(&source),
                            blocks(&fixed),
                            "{source} -> {fixed}; cached: {:?}",
                            ctx.code_block_details
                        );
                        assert!(
                            !fixed.contains(&format!("{prefix}{fence}text")),
                            "must still convert safe container fences: {fixed}"
                        );
                        let ctx = LintContext::new(&fixed, MarkdownFlavor::Standard, None);
                        assert!(rule.check(&ctx).unwrap().is_empty(), "{fixed}");
                        assert_eq!(rule.fix(&ctx).unwrap(), fixed);
                    }
                }
            }
        }
    }

    #[test]
    fn md048_native_list_closing_boundary_keeps_following_blocks_separate() {
        let rule = MD048CodeFenceStyle::new(CodeFenceStyle::Backtick);
        let source = "- item\n\n  ~~~text\n    ```\n  literal code\n    ```\n     ~~~\n\n~~~text\nafter\n~~~\n";
        let expected = "- item\n\n  ````text\n    ```\n  literal code\n    ```\n     ````\n\n```text\nafter\n```\n";
        let ctx = LintContext::new(source, MarkdownFlavor::Standard, None);
        assert_eq!(
            rule.fix(&ctx).unwrap(),
            expected,
            "cached: {:?}",
            ctx.code_block_details
        );
    }
}

#[cfg(test)]
mod paired_fix_tests {
    use super::*;
    use crate::lint_context::LintContext;
    use crate::utils::fix_utils::apply_warning_fixes;

    /// The two fences of a block are reported separately, and a consumer may
    /// apply either fix alone. Each must therefore rewrite both fences.
    #[test]
    fn md048_each_fence_fix_rewrites_both_fences_of_its_block() {
        for (style, document, converted) in [
            (
                CodeFenceStyle::Backtick,
                "~~~text\ncode\n~~~\n\nAfter.\n",
                "```text\ncode\n```\n\nAfter.\n",
            ),
            (
                CodeFenceStyle::Tilde,
                "```text\ncode\n```\n\nAfter.\n",
                "~~~text\ncode\n~~~\n\nAfter.\n",
            ),
            (
                CodeFenceStyle::Tilde,
                "- ```~js\n  a\n  ```\n  After.\n",
                "- ~~~ ~js\n  a\n  ~~~\n  After.\n",
            ),
            (
                CodeFenceStyle::Backtick,
                "~~~markdown\n```rust\ncode\n```\n~~~\n\nAfter.\n",
                "````markdown\n```rust\ncode\n```\n````\n\nAfter.\n",
            ),
            (
                CodeFenceStyle::Backtick,
                "- item\n\n  ~~~text\n  code\n   ~~~\n\n  After.\n",
                "- item\n\n  ```text\n  code\n   ```\n\n  After.\n",
            ),
            (
                CodeFenceStyle::Backtick,
                "~~~内容 🎉\ncode\n~~~",
                "```内容 🎉\ncode\n```",
            ),
        ] {
            let rule = MD048CodeFenceStyle::new(style);
            for (source, expected) in [
                (document.to_string(), converted.to_string()),
                (document.replace('\n', "\r\n"), converted.replace('\n', "\r\n")),
            ] {
                let ctx = LintContext::new(&source, MarkdownFlavor::Standard, None);
                let warnings = rule.check(&ctx).unwrap();
                assert_eq!(warnings.len(), 2, "{source:?}");
                for warning in &warnings {
                    assert_eq!(
                        apply_warning_fixes(&source, std::slice::from_ref(warning)).unwrap(),
                        expected,
                        "the fix on line {} of {source:?}",
                        warning.line
                    );
                }
                // Each fix leads with its own fence, then names the other one.
                let [opening, closing] = [&warnings[0], &warnings[1]].map(|warning| warning.fix.as_ref().unwrap());
                for (own, other) in [(opening, closing), (closing, opening)] {
                    assert_eq!(own.additional_edits.len(), 1, "{source:?}");
                    assert_eq!(own.additional_edits[0].range, other.range);
                    assert_eq!(own.additional_edits[0].replacement, other.replacement);
                    assert!(own.additional_edits[0].additional_edits.is_empty());
                }
                // Applied together, the repeated edits collapse.
                assert_eq!(rule.fix(&ctx).unwrap(), expected);
            }
        }
    }

    /// The opening fence can share its line with a list marker. Missing it made the closing
    /// fence look like an opening one, which was then converted alone.
    #[test]
    fn md048_opening_fence_after_a_list_marker() {
        let rule = MD048CodeFenceStyle::new(CodeFenceStyle::Backtick);
        for (source, expected) in [
            (
                "1. ~~~sh\n   make\n   ~~~\n2. two\n",
                "1. ```sh\n   make\n   ```\n2. two\n",
            ),
            ("- - ~~~\n    a\n    ~~~\n", "- - ```\n    a\n    ```\n"),
            ("- ~~~\n  ```\n  ~~~\n", "- ````\n  ```\n  ````\n"),
            // What looks like a fence is the content of the block.
            (
                "- ```md\n  ~~~\n  a\n  ~~~\n  ```\n",
                "- ```md\n  ~~~\n  a\n  ~~~\n  ```\n",
            ),
            ("- > ~~~\n  > a\n  > ~~~\n", "- > ~~~\n  > a\n  > ~~~\n"),
        ] {
            let ctx = LintContext::new(source, MarkdownFlavor::Standard, None);
            assert_eq!(rule.fix(&ctx).unwrap(), expected, "{source:?}");
        }

        let rule = MD048CodeFenceStyle::new(CodeFenceStyle::Consistent);
        let source = "- ~~~\n  a\n  ~~~\n- ~~~\n  b\n  ~~~\n\n```\nc\n```\n";
        let ctx = LintContext::new(source, MarkdownFlavor::Standard, None);
        assert_eq!(
            rule.check(&ctx).unwrap().iter().map(|w| w.line).collect::<Vec<_>>(),
            [8, 10]
        );
    }

    #[test]
    fn md048_list_fences_pair_only_with_a_parsed_closer() {
        let rule = MD048CodeFenceStyle::new(CodeFenceStyle::Backtick);
        for (source, expected, reported) in [
            // After the two list columns, three spaces allow a closer and four make it code.
            ("- ~~~\n  a\n     ~~~\n", "- ```\n  a\n     ```\n", &[1, 3][..]),
            ("- ~~~\n  a\n      ~~~\n", "- ```\n  a\n      ~~~\n", &[1]),
            ("1. ~~~\n       ~~~\n2. next\n", "1. ```\n       ~~~\n2. next\n", &[1]),
            ("- ~~~\n  ```\n", "- ````\n  ```\n", &[1]),
            // A nonbreaking space after the marker is literal content.
            (
                "- ~~~\n  ~~~\u{a0}\n  a\n  ~~~\n",
                "- ```\n  ~~~\u{a0}\n  a\n  ```\n",
                &[1, 4],
            ),
        ] {
            let ctx = LintContext::new(source, MarkdownFlavor::Standard, None);
            let warnings = rule.check(&ctx).unwrap();
            assert_eq!(
                warnings.iter().map(|w| w.line).collect::<Vec<_>>(),
                reported,
                "{source:?}"
            );
            for warning in warnings {
                assert_eq!(apply_warning_fixes(source, &[warning]).unwrap(), expected, "{source:?}");
            }
            assert_eq!(rule.fix(&ctx).unwrap(), expected, "{source:?}");
            let fixed = LintContext::new(expected, MarkdownFlavor::Standard, None);
            assert!(rule.check(&fixed).unwrap().is_empty(), "{expected:?}");
        }
    }

    /// Each block pairs its own fences, and a fence with no partner to rewrite
    /// keeps a fix for its line alone.
    #[test]
    fn md048_fix_pairs_only_the_fences_of_one_block() {
        let rule = MD048CodeFenceStyle::new(CodeFenceStyle::Backtick);

        let source = "~~~text\none\n~~~\n\n~~~text\ntwo\n~~~\n";
        let ctx = LintContext::new(source, MarkdownFlavor::Standard, None);
        let warnings = rule.check(&ctx).unwrap();
        assert_eq!(
            warnings.iter().map(|w| (w.line, w.column)).collect::<Vec<_>>(),
            [(1, 1), (3, 1), (5, 1), (7, 1)]
        );
        for (index, expected) in [
            "```text\none\n```\n\n~~~text\ntwo\n~~~\n",
            "```text\none\n```\n\n~~~text\ntwo\n~~~\n",
            "~~~text\none\n~~~\n\n```text\ntwo\n```\n",
            "~~~text\none\n~~~\n\n```text\ntwo\n```\n",
        ]
        .into_iter()
        .enumerate()
        {
            assert_eq!(
                apply_warning_fixes(source, &warnings[index..=index]).unwrap(),
                expected,
                "warning {index}"
            );
        }

        // Unclosed: the opening fence is the only one there is.
        let source = "~~~text\n```\ncode\n";
        let ctx = LintContext::new(source, MarkdownFlavor::Standard, None);
        let warnings = rule.check(&ctx).unwrap();
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].fix.as_ref().unwrap().additional_edits.is_empty());
        assert_eq!(rule.fix(&ctx).unwrap(), "````text\n```\ncode\n");

        // An unclosed block before a closed one does not lend it an opener.
        let source = "- item\n\n  ~~~text\n  code\n\n~~~text\ntwo\n~~~\n";
        let ctx = LintContext::new(source, MarkdownFlavor::Standard, None);
        let warnings = rule.check(&ctx).unwrap();
        assert_eq!(warnings.iter().map(|w| w.line).collect::<Vec<_>>(), [3, 6, 8]);
        assert_eq!(
            apply_warning_fixes(source, &warnings[..1]).unwrap(),
            "- item\n\n  ```text\n  code\n\n~~~text\ntwo\n~~~\n"
        );
        for warning in &warnings[1..] {
            assert_eq!(
                apply_warning_fixes(source, std::slice::from_ref(warning)).unwrap(),
                "- item\n\n  ~~~text\n  code\n\n```text\ntwo\n```\n"
            );
        }
    }

    #[test]
    fn inline_code_that_starts_a_line_is_no_fence() {
        let content = "```inline code``` here\n\n~~~sh\nls\n~~~\n\n```sh\nls\n```\n";
        for (style, expected) in [
            (
                CodeFenceStyle::Tilde,
                "```inline code``` here\n\n~~~sh\nls\n~~~\n\n~~~sh\nls\n~~~\n",
            ),
            (
                CodeFenceStyle::Backtick,
                "```inline code``` here\n\n```sh\nls\n```\n\n```sh\nls\n```\n",
            ),
        ] {
            let rule = MD048CodeFenceStyle::new(style);
            let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
            assert_eq!(rule.check(&ctx).unwrap().len(), 2, "{style:?}");
            assert_eq!(rule.fix(&ctx).unwrap(), expected, "{style:?}");
        }
    }

    #[test]
    fn inline_code_does_not_count_for_the_consistent_style() {
        let content = "~~~sh\nls\n~~~\n\n```inline code``` here\n";
        let rule = MD048CodeFenceStyle::new(CodeFenceStyle::Consistent);
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        assert!(rule.check(&ctx).unwrap().is_empty());
        assert_eq!(rule.fix(&ctx).unwrap(), content);
    }
}
