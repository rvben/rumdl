//! MD101: a closing code fence is indented like its opening fence.
use crate::config::MarkdownFlavor;
use crate::lint_context::LintContext;
use crate::rule::{FixCapability, LintError, LintResult, LintWarning, Rule, RuleCategory, Severity};
use crate::utils::code_block_utils::{CodeBlockDetail, Enclosure, strip_enclosure};

/// Rule MD101: closing fence indentation matches the opening fence.
///
/// CommonMark lets a closing fence sit 0-3 columns from its container's
/// content edge whatever the opener's indentation is. The mismatch renders
/// the same, so the fix edits only the closer's leading whitespace and never
/// the opener, whose indentation is stripped from the block's content lines.
///
/// A closer left of the content column of the list item holding its opener
/// does not close that block (the list ends first). It is reported without a
/// fix, because indenting it would change what the document renders.
///
/// See [docs/md101.md](../../docs/md101.md) for full documentation.
#[derive(Debug, Clone, Default)]
pub struct MD101ClosingFenceIndent;

/// A fence line with its indentation measured from its container's content.
struct FenceLine {
    /// Columns of indentation past the container prefix.
    indent: usize,
    /// Byte offset in the line where the container prefix ends.
    prefix_end: usize,
    /// Byte offset in the line of the first fence character.
    run_start: usize,
    ch: char,
    len: usize,
    /// Whether anything other than spaces and tabs follows the run.
    has_info: bool,
}

impl FenceLine {
    /// The fence on `line`, read relative to the containers in `enclosing`.
    fn parse(line: &str, enclosing: &[Enclosure]) -> Option<Self> {
        let stripped = strip_enclosure(line, enclosing)?;
        // A partly consumed tab leaves indentation that cannot be rewritten as spaces.
        if stripped.pending > 0 {
            return None;
        }
        let (indent, run_start) = stripped.indent(line);
        let run_start = run_start?;
        if indent > 3 {
            return None;
        }
        let ch = line[run_start..].chars().next().filter(|&c| c == '`' || c == '~')?;
        let len = line[run_start..].chars().take_while(|&c| c == ch).count();
        if len < 3 {
            return None;
        }
        Some(Self {
            indent,
            prefix_end: stripped.pos,
            run_start,
            ch,
            len,
            has_info: !line[run_start + len..].trim_matches([' ', '\t', '\r']).is_empty(),
        })
    }

    /// Whether the indentation is spaces only, so it can be rewritten as spaces.
    fn indents_with_spaces(&self, line: &str) -> bool {
        line[self.prefix_end..self.run_start].bytes().all(|b| b == b' ')
    }
}

impl MD101ClosingFenceIndent {
    /// Zero-based line holding byte `offset`.
    fn line_of(ctx: &LintContext, offset: usize) -> usize {
        ctx.lines
            .partition_point(|line| line.byte_offset <= offset)
            .saturating_sub(1)
    }

    fn line_text<'a>(ctx: &LintContext<'a>, index: usize) -> &'a str {
        ctx.raw_lines()[index]
    }

    fn warning(ctx: &LintContext, line: usize, message: String, fix: Option<crate::rule::Fix>) -> LintWarning {
        let text = Self::line_text(ctx, line);
        LintWarning {
            rule_name: Some("MD101".to_string()),
            message,
            line: line + 1,
            column: 1,
            end_line: line + 1,
            end_column: text.trim_end_matches('\r').chars().count() + 1,
            severity: Severity::Warning,
            fix,
        }
    }

    fn contains_opaque(enclosing: &[Enclosure]) -> bool {
        enclosing.iter().any(|e| matches!(e, Enclosure::Opaque { .. }))
    }

    /// A closed fenced block whose closer is indented differently from its opener.
    fn check_closed(ctx: &LintContext, detail: &CodeBlockDetail) -> Option<LintWarning> {
        let open_line = Self::line_of(ctx, detail.start);
        let close_line = Self::line_of(ctx, detail.end.saturating_sub(1));
        if close_line <= open_line || ctx.lines.get(close_line).is_none() {
            return None;
        }
        let open_text = Self::line_text(ctx, open_line);
        let close_text = Self::line_text(ctx, close_line);
        let opener = FenceLine::parse(open_text, &detail.enclosing)?;
        let closer = FenceLine::parse(close_text, &detail.enclosing)?;
        if closer.has_info || closer.ch != opener.ch || closer.len < opener.len || closer.indent == opener.indent {
            return None;
        }
        if !opener.indents_with_spaces(open_text) || !closer.indents_with_spaces(close_text) {
            return None;
        }
        let line_start = ctx.lines[close_line].byte_offset;
        let fix = crate::rule::Fix::new(
            line_start + closer.prefix_end..line_start + closer.run_start,
            " ".repeat(opener.indent),
        );
        Some(Self::warning(
            ctx,
            close_line,
            format!(
                "Closing fence is indented {} but the opening fence is indented {}",
                columns(closer.indent),
                columns(opener.indent)
            ),
            Some(fix),
        ))
    }

    /// A fenced block in a list item that the parser leaves unclosed, followed
    /// directly by a bare fence left of the item's content column. That line
    /// ends the list and opens a new block, so it was most likely meant as the
    /// closer. It is reported only when the block it opens shows the inversion:
    /// that block is itself unclosed, or holds a line that opens a fence.
    fn check_unclosed(ctx: &LintContext, detail: &CodeBlockDetail) -> Option<LintWarning> {
        if detail.closed || !detail.enclosing.iter().any(|e| matches!(e, Enclosure::Item { .. })) {
            return None;
        }
        let open_line = Self::line_of(ctx, detail.start);
        let open_text = Self::line_text(ctx, open_line);
        let opener = FenceLine::parse(open_text, &detail.enclosing)?;
        if opener.has_info && opener.ch == '`' && open_text[opener.run_start + opener.len..].contains('`') {
            return None;
        }
        let candidate_line = ctx.lines.partition_point(|line| line.byte_offset < detail.end);
        let candidate_text = *ctx.raw_lines().get(candidate_line)?;
        if candidate_line <= open_line || strip_enclosure(candidate_text, &detail.enclosing).is_some() {
            return None;
        }
        // The containers the candidate does still continue.
        let depth = (0..detail.enclosing.len())
            .rev()
            .find(|&k| strip_enclosure(candidate_text, &detail.enclosing[..k]).is_some())?;
        let fence = FenceLine::parse(candidate_text, &detail.enclosing[..depth])?;
        if fence.has_info || fence.ch != opener.ch || fence.len < opener.len {
            return None;
        }
        // The block the candidate opens.
        let swallowed = ctx
            .code_block_details
            .iter()
            .find(|d| d.is_fenced && Self::line_of(ctx, d.start) == candidate_line)?;
        let inverted = !swallowed.closed || {
            let last = Self::line_of(ctx, swallowed.end.saturating_sub(1));
            (candidate_line + 1..last).any(|j| {
                FenceLine::parse(Self::line_text(ctx, j), &swallowed.enclosing)
                    .is_some_and(|f| f.ch == fence.ch && f.len >= fence.len && f.has_info)
            })
        };
        if !inverted {
            return None;
        }
        Some(Self::warning(
            ctx,
            candidate_line,
            format!(
                "Fence is left of the list item content that opens at line {}, so it does not close that code block; indent it to the item's content",
                open_line + 1
            ),
            None,
        ))
    }

    /// MyST colon fences: `:::{name}` directives and their closing `:::`.
    fn check_myst(ctx: &LintContext, out: &mut Vec<LintWarning>) {
        for (open_line, close_line) in ctx.myst_fence_pairs() {
            let indent = |line| Self::line_text(ctx, line).bytes().take_while(|&b| b == b' ').count();
            let open_indent = indent(open_line);
            let close_indent = indent(close_line);
            if open_indent == close_indent {
                continue;
            }
            let line_start = ctx.lines[close_line].byte_offset;
            let fix = crate::rule::Fix::new(line_start..line_start + close_indent, " ".repeat(open_indent));
            out.push(Self::warning(
                ctx,
                close_line,
                format!(
                    "Closing fence is indented {} but the opening fence is indented {}",
                    columns(close_indent),
                    columns(open_indent)
                ),
                Some(fix),
            ));
        }
    }
}

fn columns(n: usize) -> String {
    if n == 1 {
        "1 space".to_string()
    } else {
        format!("{n} spaces")
    }
}

impl Rule for MD101ClosingFenceIndent {
    fn native_format_policy(&self) -> Option<crate::format_proof::NativeFormatPolicy> {
        Some(crate::format_proof::NativeFormatPolicy::for_rule::<Self>(101))
    }

    fn name(&self) -> &'static str {
        "MD101"
    }

    fn description(&self) -> &'static str {
        "Closing code fence should be indented like its opening fence"
    }

    fn category(&self) -> RuleCategory {
        RuleCategory::CodeBlock
    }

    // A MyST colon directive can be the only fence in a document.
    fn skippable_by_category(&self) -> bool {
        false
    }

    fn should_skip(&self, ctx: &LintContext) -> bool {
        let has_colon_fence = ctx.flavor == MarkdownFlavor::MyST && ctx.content.contains(":::");
        ctx.content.is_empty() || !(ctx.likely_has_code() || ctx.has_char('~') || has_colon_fence)
    }

    fn check(&self, ctx: &LintContext) -> LintResult {
        if self.should_skip(ctx) {
            return Ok(Vec::new());
        }
        let mut warnings = Vec::new();
        for detail in ctx.code_block_details.iter().filter(|d| d.is_fenced) {
            if Self::contains_opaque(&detail.enclosing) {
                continue;
            }
            let Some(info) = ctx.lines.get(Self::line_of(ctx, detail.start)) else {
                continue;
            };
            if info.in_front_matter || info.in_html_comment || info.in_html_block || info.in_mdx_comment {
                continue;
            }
            let warning = if detail.closed {
                Self::check_closed(ctx, detail)
            } else {
                Self::check_unclosed(ctx, detail)
            };
            warnings.extend(warning);
        }
        if ctx.flavor == MarkdownFlavor::MyST {
            Self::check_myst(ctx, &mut warnings);
        }
        warnings.sort_by_key(|w| w.line);
        Ok(warnings)
    }

    fn fixes_from_diagnostics(&self) -> bool {
        true
    }

    fn fix(&self, ctx: &LintContext) -> Result<String, LintError> {
        let warnings = self.check(ctx)?;
        let warnings =
            crate::utils::fix_utils::filter_warnings_by_inline_config(warnings, ctx.inline_config(), self.name());
        if warnings.iter().all(|w| w.fix.is_none()) {
            return Ok(ctx.content.to_string());
        }
        crate::utils::fix_utils::apply_warning_fixes(ctx.content, &warnings).map_err(LintError::FixFailed)
    }

    fn fix_capability(&self) -> FixCapability {
        FixCapability::ConditionallyFixable
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn from_config(_config: &crate::config::Config) -> Box<dyn Rule> {
        Box::new(Self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check_with(content: &str, flavor: MarkdownFlavor) -> Vec<LintWarning> {
        MD101ClosingFenceIndent
            .check(&LintContext::new(content, flavor, None))
            .unwrap()
    }

    fn check(content: &str) -> Vec<LintWarning> {
        check_with(content, MarkdownFlavor::Standard)
    }

    fn fix_with(content: &str, flavor: MarkdownFlavor) -> String {
        MD101ClosingFenceIndent
            .fix(&LintContext::new(content, flavor, None))
            .unwrap()
    }

    fn fix(content: &str) -> String {
        fix_with(content, MarkdownFlavor::Standard)
    }

    fn render(markdown: &str) -> String {
        let mut html = String::new();
        pulldown_cmark::html::push_html(&mut html, pulldown_cmark::Parser::new(markdown));
        html
    }

    /// Fixes `content`, asserting the fix is stable and keeps the rendering.
    fn fix_preserving_render(content: &str) -> String {
        let fixed = fix(content);
        assert_eq!(fix(&fixed), fixed, "second fix changes the document");
        assert_eq!(render(&fixed), render(content), "fix changes the rendering");
        assert!(check(&fixed).is_empty(), "fixed document still reports");
        fixed
    }

    #[test]
    fn aligned_fences_are_clean() {
        assert!(check("```rust\nlet a = 1;\n```\n").is_empty());
        assert!(check("  ```rust\n  let a = 1;\n  ```\n").is_empty());
        assert!(check("~~~\ncode\n~~~\n").is_empty());
        assert!(check("- item\n\n  ```\n  code\n  ```\n").is_empty());
    }

    #[test]
    fn closer_indented_past_opener() {
        let content = "```rust\ncode\n  ```\n";
        let warnings = check(content);
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert_eq!(warnings[0].line, 3);
        assert_eq!(fix_preserving_render(content), "```rust\ncode\n```\n");
    }

    #[test]
    fn closer_left_of_opener() {
        let content = "  ```\n  code\n```\n";
        assert_eq!(check(content).len(), 1);
        assert_eq!(fix_preserving_render(content), "  ```\n  code\n  ```\n");
    }

    #[test]
    fn tilde_fences() {
        let content = "~~~\ncode\n ~~~\n";
        assert_eq!(check(content).len(), 1);
        assert_eq!(fix_preserving_render(content), "~~~\ncode\n~~~\n");
    }

    #[test]
    fn longer_closer_is_aligned() {
        let content = "```\ncode\n   `````\n";
        assert_eq!(fix_preserving_render(content), "```\ncode\n`````\n");
    }

    #[test]
    fn opener_indentation_is_never_edited() {
        let content = "  ```\n  keep\n    deeper\n```\n";
        let fixed = fix_preserving_render(content);
        assert!(fixed.starts_with("  ```\n  keep\n    deeper\n"), "{fixed:?}");
    }

    #[test]
    fn closer_four_deep_is_content_not_a_closer() {
        // The block never closes, so there is no closer to align.
        assert!(check("```\ncode\n    ```\n").is_empty());
    }

    #[test]
    fn unclosed_fence_is_untouched() {
        assert!(check("```\ncode\nmore\n").is_empty());
        assert!(check("  ```\ncode\n").is_empty());
    }

    #[test]
    fn indented_code_block_is_untouched() {
        assert!(check("para\n\n    ```\n    code\n    ```\n").is_empty());
    }

    #[test]
    fn fence_like_lines_inside_a_block_are_untouched() {
        assert!(check("````md\n```\n  ```\n````\n").is_empty());
        assert!(check("```\n~~~\n  ~~~\n```\n").is_empty());
    }

    #[test]
    fn shorter_or_other_char_closer_is_not_a_closer() {
        assert!(check("````\ncode\n  ```\n").is_empty());
        assert!(check("```\ncode\n  ~~~\n").is_empty());
    }

    #[test]
    fn list_item_compares_relative_to_content() {
        let content = "- item\n\n  ```\n  code\n   ```\n";
        let warnings = check(content);
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert_eq!(fix_preserving_render(content), "- item\n\n  ```\n  code\n  ```\n");
    }

    #[test]
    fn list_item_with_wide_marker() {
        let content = "1. item\n\n   ```\n   code\n  ```\n";
        // 2 spaces is left of the 3 column content, so it ends the list.
        assert!(check(content).iter().all(|w| w.fix.is_none()));
        let content = "1. item\n\n   ```\n   code\n    ```\n";
        assert_eq!(fix_preserving_render(content), "1. item\n\n   ```\n   code\n   ```\n");
    }

    #[test]
    fn nested_list() {
        let content = "- a\n  - b\n\n    ```\n    code\n     ```\n";
        assert_eq!(check(content).len(), 1);
        assert_eq!(
            fix_preserving_render(content),
            "- a\n  - b\n\n    ```\n    code\n    ```\n"
        );
    }

    #[test]
    fn blockquote_compares_relative_to_the_quote() {
        let content = "> ```\n> code\n>   ```\n";
        assert_eq!(check(content).len(), 1);
        assert_eq!(fix_preserving_render(content), "> ```\n> code\n> ```\n");
        let content = ">  ```\n>  code\n> ```\n";
        assert_eq!(fix_preserving_render(content), ">  ```\n>  code\n>  ```\n");
        assert!(check(">```\n>code\n>```\n").is_empty());
        assert!(check("> ```\n> code\n> ```\n").is_empty());
    }

    #[test]
    fn list_inside_blockquote() {
        let content = "> - item\n>\n>   ```\n>   code\n>    ```\n";
        assert_eq!(check(content).len(), 1);
        assert_eq!(
            fix_preserving_render(content),
            "> - item\n>\n>   ```\n>   code\n>   ```\n"
        );
    }

    #[test]
    fn crlf_is_preserved() {
        let content = "```\r\ncode\r\n  ```\r\n";
        assert_eq!(check(content).len(), 1);
        assert_eq!(fix(content), "```\r\ncode\r\n```\r\n");
        let content = "  ```\r\ncode\r\n```\r\ntext\r\n";
        assert_eq!(fix(content), "  ```\r\ncode\r\n  ```\r\ntext\r\n");
    }

    #[test]
    fn tab_indented_closers_are_left_alone() {
        assert!(check("  ```\ncode\n\t```\n").is_empty());
        assert!(check("```\ncode\n \t```\n").is_empty());
    }

    #[test]
    fn closer_without_trailing_newline() {
        assert_eq!(fix("```\ncode\n  ```"), "```\ncode\n```");
    }

    #[test]
    fn several_blocks_are_fixed_independently() {
        let content = "```\na\n  ```\n\ntext\n\n  ```\nb\n```\n";
        assert_eq!(check(content).len(), 2);
        assert_eq!(
            fix_preserving_render(content),
            "```\na\n```\n\ntext\n\n  ```\nb\n  ```\n"
        );
    }

    #[test]
    fn inline_disable_is_honored_by_fix() {
        let content = "<!-- rumdl-disable MD101 -->\n```\ncode\n  ```\n";
        assert_eq!(fix(content), content);
    }

    // The closer left of the item's content column: reported, never fixed.

    #[test]
    fn closer_left_of_list_content_is_reported_without_fix() {
        let content = "- item\n\n  ```bash\n  run\n```\n\nafter\n\n```rust\nlet a = 1;\n```\n";
        let warnings = check(content);
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert_eq!(warnings[0].line, 5);
        assert!(warnings[0].fix.is_none());
        assert_eq!(fix(content), content);
    }

    #[test]
    fn closer_left_of_list_content_with_unclosed_swallow() {
        let content = "- item\n\n  ```bash\n  run\n```\n\nafter\n";
        let warnings = check(content);
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert_eq!(warnings[0].line, 5);
        assert!(warnings[0].fix.is_none());
    }

    #[test]
    fn bare_fence_after_list_that_forms_a_complete_block_is_not_reported() {
        // The later fence closes the block the left fence opens: consistent.
        let content = "- item\n\n  ```bash\n  run\n```\n\nprose\n\n```\nother\n```\n";
        assert!(check(content).is_empty(), "{:?}", check(content));
    }

    #[test]
    fn fence_with_info_string_after_list_is_not_a_closer() {
        let content = "- item\n\n  ```bash\n  run\n```rust\nlet a = 1;\n";
        assert!(check(content).is_empty());
    }

    // MyST colon fences.

    #[test]
    fn myst_colon_fence_runs_without_other_code_syntax() {
        let content = ":::{note}\ntext\n  :::\n";
        let rules: Vec<Box<dyn Rule>> = vec![Box::new(MD101ClosingFenceIndent)];
        let lint = |flavor| crate::lint(content, &rules, false, flavor, None, None).unwrap();
        assert!(lint(MarkdownFlavor::Standard).is_empty());
        let warnings = lint(MarkdownFlavor::MyST);
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert_eq!(warnings[0].line, 3);
    }

    #[test]
    fn myst_colon_fences_in_literal_content_are_left_alone() {
        for content in [
            "::::\n:::{note}\nbody\n  :::\n::::\n",
            "::::python\n:::{note}\nbody\n  :::\n::::\n",
            ":::{code-block} text\n```\n:::\n```\n  :::\n",
            ":::{code-block} text\n```\n:::\n```\n:::{note}\nbody\n  :::\n```\n",
            "<pre>\n:::{note}\n</pre>\n\n::::{code-block} text\n:::\n:::{note}\nbody\n  :::\n::::\n",
            "::::{csv-table}\n:::{note}\nbody\n  :::\n::::\n",
            "<pre>\n:::{note}\nbody\n  :::\n</pre>\n",
            ":::{note}\n<pre>\n  :::\n</pre>\n:::\n",
            "::::{code-block} text\n:::{note}\nbody\n  :::\n::::\n",
            "::::{raw} html\n:::{note}\nbody\n  :::\n::::\n",
        ] {
            assert!(check_with(content, MarkdownFlavor::MyST).is_empty(), "{content}");
            assert_eq!(fix_with(content, MarkdownFlavor::MyST), content);
        }
    }

    #[test]
    fn myst_indented_parent_changes_the_nested_indent_base() {
        let literal = "  ::::{note}\n  Intro.\n  :::{tip}\n  Body\n    :::\n\n   :::\n     literal\n   :::\n  ::::\n";
        assert!(check_with(literal, MarkdownFlavor::MyST).is_empty());
        assert_eq!(fix_with(literal, MarkdownFlavor::MyST), literal);

        let child = "::::{note}\n  :::{tip}\n  Body\n :::\n::::\n";
        assert_eq!(
            fix_with(child, MarkdownFlavor::MyST),
            child.replace("\n :::\n", "\n  :::\n")
        );
        let options = "  ::::{note}\n  ---\n  title: |\n   ::::{tip}\n  ---\n  Body\n::::\n";
        assert_eq!(
            fix_with(options, MarkdownFlavor::MyST),
            options.replace("\n::::\n", "\n  ::::\n")
        );
    }

    #[test]
    fn myst_options_cannot_escape_their_directive() {
        let literal = ":::{note}\n---\ntitle: x\n:::\n\n::::python\ntext\n---\n:::{tip}\nbody\n  :::\n::::\n";
        assert!(check_with(literal, MarkdownFlavor::MyST).is_empty());
        assert_eq!(fix_with(literal, MarkdownFlavor::MyST), literal);
        let next = ":::{note}\n---\ntitle: x\n:::\n\n:::{note}\nbody\n  :::\n";
        let warnings = check_with(next, MarkdownFlavor::MyST);
        assert_eq!(warnings.len(), 1);
        assert_eq!(warnings[0].line, 8);
        assert_eq!(fix_with(next, MarkdownFlavor::MyST), next.replace("  :::", ":::"));
    }

    #[test]
    fn myst_backtick_bodies_and_directive_options_are_opaque() {
        for content in [
            "```{note}\nIntro.\n:::{tip}\nBody\n```\n\n  :::\n  literal\n  :::\n",
            "```{csv-table} Example\n:keepspace:\n\nMarker\n:::{note}\n  :::\n```\n",
            "::::{figure} example.png\n---\nalt: |\n  :::{note}\n   :::\n---\nCaption\n::::\n",
        ] {
            assert!(check_with(content, MarkdownFlavor::MyST).is_empty(), "{content}");
            assert_eq!(fix_with(content, MarkdownFlavor::MyST), content);
        }
        let content = "::::{tip}\n---\nclass: example\n---\n:::{note}\nBody\n  :::\n::::\n";
        assert_eq!(fix_with(content, MarkdownFlavor::MyST), content.replace("  :::", ":::"));
        // The options of the first form end at the directive below them, also an indented one.
        let content = "::::{figure} example.png\n:alt: value\n  :::{note}\n   :::\n\nCaption\n::::\n";
        assert_eq!(
            fix_with(content, MarkdownFlavor::MyST),
            content.replace("   :::", "  :::")
        );
    }

    #[test]
    fn myst_literal_fence_can_interrupt_a_list_paragraph() {
        for (marker, indent) in [("- ", ""), ("- ", " "), ("1. ", "  ")] {
            let content =
                format!("{marker}item\n{indent}::::{{code-block}} text\n\n:::{{note}}\nbody\n  :::\n{indent}::::\n");
            assert!(check_with(&content, MarkdownFlavor::MyST).is_empty(), "{content}");
            assert_eq!(fix_with(&content, MarkdownFlavor::MyST), content);
        }

        // A fence at the item's content column stays in the list. The
        // outdented note that follows the blank line is a separate block.
        for prefix in ["- item\n  ", "- item\n\n  ", "1. item\n   "] {
            let content = format!("{prefix}::::{{code-block}} text\n\n:::{{note}}\nbody\n  :::\n::::\n");
            assert_eq!(
                fix_with(&content, MarkdownFlavor::MyST),
                content.replace("  :::\n", ":::\n")
            );
        }
        assert_eq!(
            fix_with(" :::{note}\n- item\n:::\n", MarkdownFlavor::MyST),
            " :::{note}\n- item\n :::\n"
        );
    }

    #[test]
    fn myst_conflicting_fence_widths_are_left_alone() {
        for content in [
            ":::{tip}\n  :::{note}\n  text\n  :::\n:::\n",
            ":::{tip}\n  ::::{note}\n  text\n  ::::\n:::\n",
            "::::{tip}\n:::{note}\n  ::::{note}\n  ::::\n",
            "::::{tip}\n:::{note}\n:::{note}\n  ::::{note}\n  ::::\n",
            ":::{code-block} text\n  :::{note}\n  :::\n",
        ] {
            assert!(check_with(content, MarkdownFlavor::MyST).is_empty(), "{content}");
            assert_eq!(fix_with(content, MarkdownFlavor::MyST), content);
        }
        let literal = "::::{code-block} text\n  :::{note}\n  :::\n  ::::\n";
        assert_eq!(
            fix_with(literal, MarkdownFlavor::MyST),
            "::::{code-block} text\n  :::{note}\n  :::\n::::\n"
        );
    }

    #[test]
    fn myst_closer_belongs_to_the_outermost_matching_fence() {
        for content in [
            "::::{tip}\n  :::{note}\ntext\n::::\n",
            ":::{tip}\n  :::{note}\ntext\n:::\n:::\n",
            "::::{code-block} text\n:::{note}\n::::\n\n:::::{code-block} text\n  ::::\n:::::\n",
        ] {
            assert!(check_with(content, MarkdownFlavor::MyST).is_empty(), "{content}");
        }
        let misaligned = "::::{tip}\n  :::{note}\n ::::\n";
        assert_eq!(check_with(misaligned, MarkdownFlavor::MyST).len(), 1);
        assert_eq!(
            fix_with(misaligned, MarkdownFlavor::MyST),
            "::::{tip}\n  :::{note}\n::::\n"
        );
    }

    #[test]
    fn myst_literal_opener_does_not_hide_the_next_directive() {
        let content = "<pre>\n:::{code-block} text\n</pre>\n\n:::{note}\ntext\n  :::\n";
        let warnings = check_with(content, MarkdownFlavor::MyST);
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert_eq!(warnings[0].line, 7);
        assert_eq!(fix_with(content, MarkdownFlavor::MyST), content.replace("  :::", ":::"));
    }

    #[test]
    fn myst_colon_fence_is_flavor_gated() {
        let content = ":::{note}\ntext\n  :::\n";
        assert!(check_with(content, MarkdownFlavor::Standard).is_empty());
        assert_eq!(check_with(content, MarkdownFlavor::MyST).len(), 1);
        assert_eq!(fix_with(content, MarkdownFlavor::MyST), ":::{note}\ntext\n:::\n");
        assert_eq!(fix_with(content, MarkdownFlavor::Standard), content);
    }

    #[test]
    fn myst_closer_left_of_opener() {
        let content = "  :::{note}\n  text\n:::\n";
        assert_eq!(fix_with(content, MarkdownFlavor::MyST), "  :::{note}\n  text\n  :::\n");
    }

    #[test]
    fn myst_nested_directives() {
        let content = "::::{tip}\n:::{note}\ntext\n :::\n  ::::\n";
        let warnings = check_with(content, MarkdownFlavor::MyST);
        assert_eq!(warnings.len(), 2, "{warnings:?}");
        assert_eq!(
            fix_with(content, MarkdownFlavor::MyST),
            "::::{tip}\n:::{note}\ntext\n:::\n::::\n"
        );
    }

    #[test]
    fn myst_aligned_unclosed_and_four_deep_are_clean() {
        assert!(check_with(":::{note}\ntext\n:::\n", MarkdownFlavor::MyST).is_empty());
        assert!(check_with(":::{note}\ntext\n", MarkdownFlavor::MyST).is_empty());
        assert!(check_with(":::{note}\ntext\n    :::\n", MarkdownFlavor::MyST).is_empty());
    }

    #[test]
    fn myst_directive_in_a_list_is_left_alone() {
        let content = "- item\n\n  :::{note}\n  text\n:::\n";
        assert!(check_with(content, MarkdownFlavor::MyST).is_empty());
    }

    #[test]
    fn myst_crlf_is_preserved() {
        let content = ":::{note}\r\ntext\r\n  :::\r\n";
        assert_eq!(fix_with(content, MarkdownFlavor::MyST), ":::{note}\r\ntext\r\n:::\r\n");
    }

    #[test]
    fn myst_backtick_directive_uses_the_fence_path() {
        let content = "```{note}\ntext\n  ```\n";
        assert_eq!(fix_with(content, MarkdownFlavor::MyST), "```{note}\ntext\n```\n");
    }
}
