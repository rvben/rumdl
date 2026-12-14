use crate::rule::{Fix, LintError, LintResult, LintWarning, Rule, RuleCategory, Severity};
use crate::utils::header_id_utils::{balanced_end, is_backslash_escaped};
use pulldown_cmark::LinkType;

/// Rule MD039: No space inside link text
///
/// See [docs/md039.md](../../docs/md039.md) for full documentation, configuration, and examples.
///
/// This rule is triggered when link text has leading or trailing spaces which can cause
/// unexpected rendering in some Markdown parsers.
#[derive(Debug, Default, Clone)]
pub struct MD039NoSpaceInLinks;

/// Whether `c` is a space at the edge of link text. Spaces, tabs and line endings are
/// what CommonMark treats as whitespace; U+00A0 and other Unicode spaces are part of
/// the text, so trimming them rewrites it.
fn is_link_text_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r')
}

// Static definition for the warning message
const WARNING_MESSAGE: &str = "Remove spaces inside link text";

/// Outermost potential delimiters between blank lines. Only whitespace is
/// removed, so a new wiki delimiter must already have two brackets separated
/// by label whitespace. Include pairs a second trim could join and markers
/// that could become active if another edit changes inline parsing.
#[derive(Default)]
struct LabelDelimiters {
    wiki: Vec<std::ops::RangeInclusive<usize>>,
    math: Vec<std::ops::RangeInclusive<usize>>,
}

impl LabelDelimiters {
    fn collect(ctx: &crate::lint_context::LintContext) -> Self {
        let mut result = Self::default();
        for lines in ctx
            .lines
            .split(|line| line.content(ctx.content).trim_matches([' ', '\t']).is_empty())
        {
            let (Some(first), Some(last)) = (lines.first(), lines.last()) else {
                continue;
            };
            let base = first.byte_offset;
            let block = &ctx.content[base..last.byte_offset + last.byte_len];
            if let Some((open, _)) = block
                .match_indices('[')
                .find(|&(i, _)| block[i + 1..].trim_start_matches(is_link_text_space).starts_with('['))
                && let Some((close, _)) = block
                    .rmatch_indices(']')
                    .find(|&(i, _)| block[..i].trim_end_matches(is_link_text_space).ends_with(']'))
                && open < close
            {
                result.wiki.push(base + open..=base + close);
            }
            if let Some(open) = block.find('$')
                && let Some(close) = block.rfind('$')
                && open < close
            {
                result.math.push(base + open..=base + close);
            }
        }
        result
    }

    fn can_pair(&self, marker: u8, pos: usize) -> bool {
        let ranges = if marker == b'$' { &self.math } else { &self.wiki };
        let i = ranges.partition_point(|range| *range.end() < pos);
        ranges.get(i).is_some_and(|range| range.contains(&pos))
    }
}

impl MD039NoSpaceInLinks {
    pub fn new() -> Self {
        Self
    }

    /// Either bracket can be literal code for a reader without math.
    /// A complete code span inside a real label leaves both brackets outside.
    fn trimmed_label<'a>(
        ctx: &crate::lint_context::LintContext,
        open: usize,
        text: &'a str,
        protected: &mut Vec<usize>,
    ) -> Option<&'a str> {
        let trimmed = text.trim_matches(is_link_text_space);
        let close = open + 1 + text.len();
        if trimmed.len() == text.len() {
            return None;
        }
        if ctx.is_in_obsidian_comment(open)
            || ctx.is_in_obsidian_comment(close)
            || ctx.is_code_span_text_byte(open)
            || ctx.is_code_span_text_byte(close)
            || ctx.content.as_bytes().get(close..close + 2) != Some(b"](")
        {
            protected.push(open);
            return None;
        }
        Some(trimmed)
    }

    /// Trimming can change inline parsing, including emphasis around code.
    /// Require the raw brackets to agree with the parsed label before editing.
    fn image_boundary_matches(original: &str, image: &crate::lint_context::ParsedImage) -> bool {
        let after_label = 2 + image.alt_text.len() + 1;
        if balanced_end(original.as_bytes(), 2, b'[', b']') != Some(after_label) {
            return false;
        }
        if original.matches("](").nth(1).is_none() {
            return true;
        }

        // A quote marker can touch the title or look like the end of an
        // angle destination. Mask continuation prefixes without moving offsets.
        let mut source = std::borrow::Cow::Borrowed(original);
        for (newline, _) in original.match_indices('\n') {
            let start = newline + 1;
            if let Some(quote) = crate::utils::blockquote::parse_blockquote_prefix(&original[start..]) {
                let len = quote.prefix.len();
                source.to_mut().replace_range(start..start + len, &" ".repeat(len));
            }
        }
        crate::lint_context::image_label_from_suffix(&source, image.link_type, image.title.is_some())
            .is_some_and(|label| label.len() == image.alt_text.len())
    }

    /// Keep the raw destination and title. Report the spaces without a fix
    /// if joining either edge could change the Markdown syntax.
    fn replacement(
        span: &str,
        text: &str,
        trimmed: &str,
        prefix: &str,
        open: usize,
        can_pair: impl Fn(u8, usize) -> bool,
    ) -> Option<String> {
        if is_backslash_escaped(trimmed, trimmed.len()) {
            return None;
        }
        let leading = &text[..text.len() - text.trim_start_matches(is_link_text_space).len()];
        let trailing = &text[text.trim_end_matches(is_link_text_space).len()..];
        // Joining paragraphs could connect delimiters across a blank line
        // in a fallback match. Joining a quote continuation to the opening
        // bracket turns its marker into visible label text.
        if leading.matches('\n').nth(1).is_some()
            || trailing.matches('\n').nth(1).is_some()
            || (trimmed.starts_with('>') && leading.contains(['\n', '\r']))
        {
            return None;
        }
        if !leading.is_empty()
            && let Some(marker @ (b'[' | b'$')) = trimmed.as_bytes().first().copied()
            && can_pair(marker, open)
        {
            return None;
        }
        if !trailing.is_empty()
            && let Some(marker @ (b']' | b'$')) = trimmed.as_bytes().last().copied()
            && !is_backslash_escaped(trimmed, trimmed.len() - 1)
            && can_pair(marker, open + 1 + text.len())
        {
            return None;
        }
        let suffix = span.get(prefix.len() + text.len()..)?;
        Some(format!("{prefix}{trimmed}{suffix}"))
    }
}

impl Rule for MD039NoSpaceInLinks {
    fn native_format_policy(&self) -> Option<crate::format_proof::NativeFormatPolicy> {
        Some(crate::format_proof::NativeFormatPolicy::for_rule::<Self>(39))
    }

    fn name(&self) -> &'static str {
        "MD039"
    }

    fn description(&self) -> &'static str {
        "Spaces inside link text"
    }

    fn category(&self) -> RuleCategory {
        RuleCategory::Link
    }

    fn should_skip(&self, ctx: &crate::lint_context::LintContext) -> bool {
        ctx.content.is_empty() || !ctx.likely_has_links_or_images()
    }

    fn check(&self, ctx: &crate::lint_context::LintContext) -> LintResult {
        let mut warnings = Vec::new();
        let mut protected = Vec::new();
        let delimiters = std::cell::LazyCell::new(|| LabelDelimiters::collect(ctx));
        let can_pair = |marker, pos| delimiters.can_pair(marker, pos);

        // Use centralized link parsing from LintContext
        for link in ctx.links() {
            // Skip reference links (markdownlint doesn't check these)
            if link.is_reference {
                continue;
            }

            // A wikilink writes its display text as `[[target|text]]`, which
            // this rule cannot rewrite: the fix below emits `[text](dest)`
            // syntax, and a wikilink has no destination to carry over.
            if matches!(link.link_type, LinkType::WikiLink { .. }) {
                continue;
            }

            // Skip links inside Jinja templates
            if ctx.is_in_jinja_range(link.byte_offset) {
                continue;
            }

            // Skip links inside JSX expressions, MDX comments, or MyST comments
            if ctx.is_in_jsx_expression(link.byte_offset)
                || ctx.is_in_mdx_comment(link.byte_offset)
                || ctx.is_in_myst_comment(link.byte_offset)
                || ctx
                    .line_info(link.line)
                    .is_some_and(crate::lint_context::types::LineInfo::is_myst_structural_line)
            {
                continue;
            }

            let Some(trimmed) = Self::trimmed_label(ctx, link.byte_offset, &link.text, &mut protected) else {
                continue;
            };
            let original = &ctx.content[link.byte_offset..link.byte_end];
            let fix = Self::replacement(original, &link.text, trimmed, "[", link.byte_offset, can_pair)
                .map(|fixed| Fix::new(link.byte_offset..link.byte_end, fixed));
            if fix.is_none() {
                protected.push(link.byte_offset);
            }

            warnings.push(LintWarning {
                rule_name: Some(self.name().to_string()),
                line: link.line,
                column: link.start_col + 1, // Convert to 1-indexed
                end_line: link.end_line,
                end_column: link.end_col + 1, // Convert to 1-indexed
                message: WARNING_MESSAGE.to_string(),
                severity: Severity::Warning,
                fix,
            });
        }

        // Also check images
        for image in ctx.images() {
            // Skip reference images (markdownlint doesn't check these)
            if image.is_reference {
                continue;
            }

            // Skip images inside JSX expressions, MDX comments, or MyST comments
            if ctx.is_in_jsx_expression(image.byte_offset)
                || ctx.is_in_mdx_comment(image.byte_offset)
                || ctx.is_in_myst_comment(image.byte_offset)
                || ctx
                    .line_info(image.line)
                    .is_some_and(crate::lint_context::types::LineInfo::is_myst_structural_line)
            {
                continue;
            }

            // Skip images inside Jinja templates
            if ctx.is_in_jinja_range(image.byte_offset) {
                continue;
            }

            let Some(trimmed) = Self::trimmed_label(ctx, image.byte_offset + 1, &image.alt_text, &mut protected) else {
                continue;
            };
            let original = &ctx.content[image.byte_offset..image.byte_end];
            if !Self::image_boundary_matches(original, image) {
                protected.push(image.byte_offset);
                continue;
            }
            let fix = Self::replacement(
                original,
                &image.alt_text,
                trimmed,
                "![",
                image.byte_offset + 1,
                can_pair,
            )
            .map(|fixed| Fix::new(image.byte_offset..image.byte_end, fixed));
            if fix.is_none() {
                protected.push(image.byte_offset);
            }

            warnings.push(LintWarning {
                rule_name: Some(self.name().to_string()),
                line: image.line,
                column: image.start_col + 1, // Convert to 1-indexed
                end_line: image.end_line,
                end_column: image.end_col + 1, // Convert to 1-indexed
                message: WARNING_MESSAGE.to_string(),
                severity: Severity::Warning,
                fix,
            });
        }

        // An inner edit takes precedence over an overlapping outer edit.
        // Withholding it must not activate a rewrite of the enclosing label.
        if !protected.is_empty() {
            let mut edits: Vec<_> = protected.into_iter().map(|start| (start, None)).collect();
            for warning in &mut warnings {
                if let Some(fix) = &warning.fix {
                    edits.push((fix.range.start, Some(warning)));
                }
            }
            edits.sort_unstable_by_key(|(start, warning)| (std::cmp::Reverse(*start), warning.is_some()));
            let mut boundary = usize::MAX;
            for (start, warning) in edits {
                if let Some(warning) = warning {
                    if warning.fix.as_ref().is_some_and(|fix| fix.range.end <= boundary) {
                        continue;
                    }
                    warning.fix = None;
                }
                // A skipped edit can itself overlap an earlier one.
                boundary = start;
            }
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

    fn from_config(_config: &crate::config::Config) -> Box<dyn Rule>
    where
        Self: Sized,
    {
        Box::new(Self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{config::MarkdownFlavor, lint_context::LintContext};

    #[test]
    fn ambiguous_trims_keep_the_warning_without_a_fix() {
        let rule = MD039NoSpaceInLinks;
        for prefix in ["", "!"] {
            for sample in [
                "> X[\n> label ](u)",
                ">> X[\n>> label ](u)",
                "X[ [alt] ](u)",
                "X[ [a] b ](u) [x [y]](v)",
                "X[ a [[b] ] ](u)",
                "$foo X[ $ abc ](u)",
                "X[ foo $ ](u) x$",
                r"X[ foo \\$ ](u) x$",
                "X[ foo $ ](u)\n\u{a0}\nx$",
                "X[ a $ ](u) `x$ ]]`",
                "X[ [a] $ ](u) `x$ ]]`",
            ] {
                for nl in ["\n", "\r\n"] {
                    let input = format!("{}\n\n[ ok ](v)\n", sample.replace('X', prefix)).replace('\n', nl);
                    let ctx = LintContext::new(&input, MarkdownFlavor::Standard, None);
                    let warnings = rule.check(&ctx).unwrap();
                    assert_eq!(warnings.len(), 2, "{input:?}");
                    let first = warnings.iter().find(|w| w.line == 1).unwrap();
                    assert!(first.fix.is_none(), "{input:?}");
                    assert_eq!(rule.fix(&ctx).unwrap(), input.replace("[ ok ]", "[ok]"));
                }
            }
        }
    }

    #[test]
    fn simultaneous_trims_cannot_form_wiki_delimiters() {
        let rule = MD039NoSpaceInLinks;
        let input = "![ [a] b ](img) [text [tag] ](u)";
        let ctx = LintContext::new(input, MarkdownFlavor::Standard, None);
        let warnings = rule.check(&ctx).unwrap();
        assert_eq!(warnings.len(), 2);
        assert!(warnings.iter().all(|w| w.fix.is_none()));
        assert_eq!(rule.fix(&ctx).unwrap(), input);
    }

    #[test]
    fn fallback_labels_cannot_remove_a_blank_line() {
        let rule = MD039NoSpaceInLinks;
        for label in ["\n\n    z", "z\n\n    ", "\n\n    "] {
            for nl in ["\n", "\r\n"] {
                let input = format!("!!! note\n    [ foo $ ](u) [{label}](v) x$\n").replace('\n', nl);
                let ctx = LintContext::new(&input, MarkdownFlavor::MkDocs, None);
                let fixed = rule.fix(&ctx).unwrap();
                assert_eq!(fixed, input.replace("[ foo $ ]", "[foo $]"));
            }
        }
    }

    #[test]
    fn ordinary_label_edges_remain_fixable() {
        for (input, expected) in [
            ("[ > text ](u)", "[> text](u)"),
            ("[\n plain ](u)", "[plain](u)"),
            ("![ [foo](url) ](image)", "![[foo](url)](image)"),
            ("[ text [tag] ](u)", "[text [tag]](u)"),
            ("[ $10 ](u)", "[$10](u)"),
            ("[ 10$ ](u)", "[10$](u)"),
            ("[ $x$ ](u)", "[$x$](u)"),
            (r"[ cost\$ ](u) x$", r"[cost\$](u) x$"),
            (r"[[note [ label\] ](u)", r"[[note [label\]](u)"),
            ("![ [a] c ](u)\n\n[x [y]](v)", "![[a] c](u)\n\n[x [y]](v)"),
            ("[a $ ](u)\r\n\r\nx$", "[a $](u)\r\n\r\nx$"),
            ("[a $ ](u)\n \t\nx$", "[a $](u)\n \t\nx$"),
        ] {
            let ctx = LintContext::new(input, MarkdownFlavor::Standard, None);
            assert_eq!(MD039NoSpaceInLinks.fix(&ctx).unwrap(), expected, "{input:?}");
        }
    }

    #[test]
    fn skip_labels_with_either_bracket_in_literal_code() {
        let rule = MD039NoSpaceInLinks::new();
        for prefix in ["", "!"] {
            for example in [
                format!("$x`a$ {prefix}[ label ](u)`"),
                format!("$x`a$ {prefix}[ label ` ](u)"),
                format!("{prefix}[ one $x`a$ label ](u) after`"),
                format!("{prefix}[ <i title=\"]\"> $x`a$ label ](u) after`"),
            ] {
                let input = format!("é {example}\r\n\r\n{prefix}[ `ok` ](v)\r\n");
                let ctx = LintContext::new(&input, MarkdownFlavor::Standard, None);
                let warnings = rule.check(&ctx).unwrap();
                assert_eq!(warnings.len(), 1, "{input:?}");
                assert_eq!(warnings[0].line, 3);
                assert_eq!(rule.fix(&ctx).unwrap(), input.replace("[ `ok` ]", "[`ok`]"));
            }
        }
    }

    #[test]
    fn image_edits_require_unambiguous_brackets() {
        for sample in [
            "![ *`[` *foo** ](u)",
            "![ *`[` ~~*foo~~ bar* baz** ](u)",
            "label | ![ a `[` b\n](u)\n--- | ---",
            "![ [a `[`] $ ](img) `x$ ]]`",
            "> ![\n> a `[` ](img)",
        ] {
            let input = format!("{sample}\n\n![ `[]` ](v)\n");
            let ctx = LintContext::new(&input, MarkdownFlavor::Standard, None);
            assert_eq!(
                MD039NoSpaceInLinks.fix(&ctx).unwrap(),
                input.replace("![ `[]` ]", "![`[]`]")
            );
        }
    }

    #[test]
    fn skip_ambiguous_image_labels_without_touching_destinations_or_titles() {
        let rule = MD039NoSpaceInLinks::new();
        for input in [
            "![a `[` b](<keep ](this)>)",
            "![a `[` b](u \"keep ](this)\")",
            "![a <i title=\"keep ](this)\"> b](u)",
            "![ a ` ]` b ](u)",
        ] {
            let ctx = LintContext::new(input, MarkdownFlavor::Standard, None);
            assert!(rule.check(&ctx).unwrap().is_empty(), "{input}");
            assert_eq!(rule.fix(&ctx).unwrap(), input);
        }
        let input = "![ a [foo](url) ](image \"keep ](this)\")";
        let ctx = LintContext::new(input, MarkdownFlavor::Standard, None);
        assert_eq!(rule.fix(&ctx).unwrap(), "![a [foo](url)](image \"keep ](this)\")");
    }

    #[test]
    fn image_suffixes_after_quote_markers_are_not_part_of_the_label() {
        for prefix in [">", ">>", "> >"] {
            for (url, title) in [
                ("u", "\"keep ](this\""),
                ("<keep ](this>", " "),
                ("<keep ](this>", "\"\""),
            ] {
                for label in [" alt ", "a `[` b"] {
                    let input = format!("{prefix} ![{label}]({url}\n{prefix}{title})\n");
                    let ctx = LintContext::new(&input, MarkdownFlavor::Standard, None);
                    let expected = input.replace("[ alt ]", "[alt]");
                    assert_eq!(MD039NoSpaceInLinks.fix(&ctx).unwrap(), expected);
                    assert_eq!(
                        MD039NoSpaceInLinks.check(&ctx).unwrap().len(),
                        usize::from(label == " alt ")
                    );
                }
            }
        }
    }

    #[test]
    fn a_protected_inner_label_cannot_activate_an_outer_rewrite() {
        let input = r"![ [![ x\ ](i) [keep](z)] ](t) and [ prose ](v)";
        let ctx = LintContext::new(input, MarkdownFlavor::Standard, None);
        let fixed = MD039NoSpaceInLinks.fix(&ctx).unwrap();
        assert_eq!(fixed, input.replace("[ prose ]", "[prose]"));
    }

    #[test]
    fn protection_propagates_through_overlapping_mkdocs_labels() {
        // Unbalanced destinations leave the overlapping candidates to the fallback.
        let input = "!!! note\n\n    [ a ](u(![ \"title\") y ](i( '[ c\\ ](v( \"end ') ![ d ](j) \")\n";
        let ctx = LintContext::new(input, MarkdownFlavor::MkDocs, None);
        assert_eq!(MD039NoSpaceInLinks.fix(&ctx).unwrap(), input.replace("[ d ]", "[d]"));
    }

    #[test]
    fn mkdocs_title_text_does_not_supply_overlapping_images() {
        let input = "!!! note\n\n    [ a ](u![ \"title\") y ](i '[ c\\ ](v \"end ') ![ d ](j) \")\n";
        let ctx = LintContext::new(input, MarkdownFlavor::MkDocs, None);
        assert!(ctx.images().is_empty());
        assert_eq!(MD039NoSpaceInLinks.fix(&ctx).unwrap(), input.replace("[ a ]", "[a]"));
    }

    #[test]
    fn preserve_backslashes_at_the_end_of_a_label() {
        let rule = MD039NoSpaceInLinks::new();
        let quoted = "> ![ alt\\ ](u\n>\"a(b\")";
        let ctx = LintContext::new(quoted, crate::config::MarkdownFlavor::Standard, None);
        let warnings = rule.check(&ctx).unwrap();
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].fix.is_none());
        assert_eq!(rule.fix(&ctx).unwrap(), quoted);
        for prefix in ["", "!"] {
            for label in [r" \ ", r" word\ ", r" word\\\  "] {
                let input = format!("{prefix}[{label}](u)");
                let ctx = LintContext::new(&input, MarkdownFlavor::Standard, None);
                let warnings = rule.check(&ctx).unwrap();
                assert_eq!(warnings.len(), 1);
                assert!(warnings[0].fix.is_none(), "unsafe fix for {input:?}");
                assert_eq!(rule.fix(&ctx).unwrap(), input);
            }
            let input = format!(r"{prefix}[ word\\ ](u)");
            let ctx = LintContext::new(&input, MarkdownFlavor::Standard, None);
            assert_eq!(rule.fix(&ctx).unwrap(), format!(r"{prefix}[word\\](u)"));
        }
    }

    #[test]
    fn test_valid_links() {
        let rule = MD039NoSpaceInLinks::new();
        let content = "[link](url) and [another link](url) here";
        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(result.is_empty());
    }

    #[test]
    fn test_spaces_both_ends() {
        let rule = MD039NoSpaceInLinks::new();
        let content = "[ link ](url) and [ another link ](url) here";
        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert_eq!(result.len(), 2);
        let fixed = rule.fix(&ctx).unwrap();
        assert_eq!(fixed, "[link](url) and [another link](url) here");
    }

    #[test]
    fn test_space_at_start() {
        let rule = MD039NoSpaceInLinks::new();
        let content = "[ link](url) and [ another link](url) here";
        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert_eq!(result.len(), 2);
        let fixed = rule.fix(&ctx).unwrap();
        assert_eq!(fixed, "[link](url) and [another link](url) here");
    }

    #[test]
    fn test_space_at_end() {
        let rule = MD039NoSpaceInLinks::new();
        let content = "[link ](url) and [another link ](url) here";
        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert_eq!(result.len(), 2);
        let fixed = rule.fix(&ctx).unwrap();
        assert_eq!(fixed, "[link](url) and [another link](url) here");
    }

    #[test]
    fn test_link_in_code_block() {
        let rule = MD039NoSpaceInLinks::new();
        let content = "```
[ link ](url)
```
[ link ](url)";
        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert_eq!(result.len(), 1);
        let fixed = rule.fix(&ctx).unwrap();
        assert_eq!(
            fixed,
            "```
[ link ](url)
```
[link](url)"
        );
    }

    #[test]
    fn test_multiple_links() {
        let rule = MD039NoSpaceInLinks::new();
        let content = "[ link ](url) and [ another ](url) in one line";
        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert_eq!(result.len(), 2);
        let fixed = rule.fix(&ctx).unwrap();
        assert_eq!(fixed, "[link](url) and [another](url) in one line");
    }

    #[test]
    fn test_link_with_internal_spaces() {
        let rule = MD039NoSpaceInLinks::new();
        let content = "[this is link](url) and [ this is also link ](url)";
        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert_eq!(result.len(), 1);
        let fixed = rule.fix(&ctx).unwrap();
        assert_eq!(fixed, "[this is link](url) and [this is also link](url)");
    }

    #[test]
    fn test_link_with_punctuation() {
        let rule = MD039NoSpaceInLinks::new();
        let content = "[ link! ](url) and [ link? ](url) here";
        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert_eq!(result.len(), 2);
        let fixed = rule.fix(&ctx).unwrap();
        assert_eq!(fixed, "[link!](url) and [link?](url) here");
    }

    #[test]
    fn test_parity_only_whitespace_and_newlines_minimal() {
        let rule = MD039NoSpaceInLinks::new();
        let content = "[   \n  ](url) and [\t\n\t](url)";
        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let fixed = rule.fix(&ctx).unwrap();
        // markdownlint removes all whitespace, resulting in empty link text
        assert_eq!(fixed, "[](url) and [](url)");
    }

    #[test]
    fn test_parity_internal_newlines_minimal() {
        let rule = MD039NoSpaceInLinks::new();
        let content = "[link\ntext](url) and [ another\nlink ](url)";
        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let fixed = rule.fix(&ctx).unwrap();
        // markdownlint trims only leading/trailing whitespace, preserves internal newlines
        assert_eq!(fixed, "[link\ntext](url) and [another\nlink](url)");
    }

    #[test]
    fn test_parity_escaped_brackets_minimal() {
        let rule = MD039NoSpaceInLinks::new();
        let content = "[link\\]](url) and [link\\[]](url)";
        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let fixed = rule.fix(&ctx).unwrap();
        // markdownlint does not trim or remove escapes, so output should be unchanged
        assert_eq!(fixed, "[link\\]](url) and [link\\[]](url)");
    }

    #[test]
    fn test_performance_md039() {
        use std::time::Instant;

        let rule = MD039NoSpaceInLinks::new();

        // Generate test content with many links
        let mut content = String::with_capacity(100_000);

        // Add links with spaces (should be detected and fixed)
        for i in 0..500 {
            content.push_str(&format!("Line {i} with [ spaced link {i} ](url{i}) and text.\n"));
        }

        // Add valid links (should be fast to skip)
        for i in 0..500 {
            content.push_str(&format!(
                "Line {} with [valid link {}](url{}) and text.\n",
                i + 500,
                i,
                i
            ));
        }

        println!(
            "MD039 Performance Test - Content: {} bytes, {} lines",
            content.len(),
            content.lines().count()
        );

        let ctx = crate::lint_context::LintContext::new(&content, crate::config::MarkdownFlavor::Standard, None);

        // Warm up
        let _ = rule.check(&ctx).unwrap();

        // Measure check performance
        let mut total_duration = std::time::Duration::ZERO;
        let runs = 5;
        let mut warnings_count = 0;

        for _ in 0..runs {
            let start = Instant::now();
            let warnings = rule.check(&ctx).unwrap();
            total_duration += start.elapsed();
            warnings_count = warnings.len();
        }

        let avg_check_duration = total_duration / runs;

        println!("MD039 Optimized Performance:");
        println!(
            "- Average check time: {:?} ({:.2} ms)",
            avg_check_duration,
            avg_check_duration.as_secs_f64() * 1000.0
        );
        println!("- Found {warnings_count} warnings");
        println!(
            "- Lines per second: {:.0}",
            content.lines().count() as f64 / avg_check_duration.as_secs_f64()
        );
        println!(
            "- Microseconds per line: {:.2}",
            avg_check_duration.as_micros() as f64 / content.lines().count() as f64
        );

        // Performance assertion - should complete reasonably fast
        assert!(
            avg_check_duration.as_millis() < 200,
            "MD039 check should complete in under 200ms, took {}ms",
            avg_check_duration.as_millis()
        );

        // Verify we're finding the expected number of warnings (500 links with spaces)
        assert_eq!(warnings_count, 500, "Should find 500 warnings for links with spaces");
    }
}

#[cfg(test)]
mod myst_comment_tests {
    use super::*;
    #[test]
    fn md039_myst_comments_preserve_link_and_image_examples() {
        let rule = MD039NoSpaceInLinks;
        for marker in ["%", "% ", "  %\t", "   % "] {
            for prefix in ["", "!"] {
                for ending in ["\n", "\r\n"] {
                    let comment = format!("{marker}{prefix}[ 内容 literal ](https://literal.example.org \"title\")");
                    let visible = format!("{prefix}[ visible ](https://visible.example.org \"title\")");
                    let source = format!("{comment}{ending}{ending}内容 {visible}{ending}");
                    let expected = source.replace(&visible, &visible.replace("[ visible ]", "[visible]"));
                    let ctx = crate::lint_context::LintContext::new(&source, crate::config::MarkdownFlavor::MyST, None);
                    let warnings = rule.check(&ctx).unwrap();
                    assert_eq!(warnings.len(), 1, "{source}");
                    assert_eq!(warnings[0].line, 3);
                    assert_eq!(rule.fix(&ctx).unwrap(), expected);
                    let ctx =
                        crate::lint_context::LintContext::new(&expected, crate::config::MarkdownFlavor::MyST, None);
                    assert!(rule.check(&ctx).unwrap().is_empty());
                    assert_eq!(rule.fix(&ctx).unwrap(), expected);
                }
            }
        }
    }
    #[test]
    fn md039_percent_inside_myst_prose_remains_lintable() {
        let rule = MD039NoSpaceInLinks;
        for flavor in [
            crate::config::MarkdownFlavor::MyST,
            crate::config::MarkdownFlavor::Standard,
        ] {
            let source = "Before % [ visible ](https://example.org)\n";
            let ctx = crate::lint_context::LintContext::new(source, flavor, None);
            assert_eq!(rule.check(&ctx).unwrap().len(), 1);
            assert_eq!(rule.fix(&ctx).unwrap(), "Before % [visible](https://example.org)\n");
        }
    }

    #[test]
    fn test_unicode_space_in_link_text_is_content() {
        let rule = MD039NoSpaceInLinks;
        for src in ["[\u{a0}text](u)\n", "[text\u{2003}](u)\n", "![\u{3000}alt](u)\n"] {
            let ctx = crate::lint_context::LintContext::new(src, crate::config::MarkdownFlavor::Standard, None);
            assert!(rule.check(&ctx).unwrap().is_empty(), "{src:?}");
            assert_eq!(rule.fix(&ctx).unwrap(), src);
        }
    }

    #[test]
    fn test_ascii_space_beside_unicode_space_is_still_trimmed() {
        let rule = MD039NoSpaceInLinks;
        let ctx =
            crate::lint_context::LintContext::new("[ \u{a0}text](u)\n", crate::config::MarkdownFlavor::Standard, None);
        assert_eq!(rule.check(&ctx).unwrap().len(), 1);
        assert_eq!(rule.fix(&ctx).unwrap(), "[\u{a0}text](u)\n");
    }
}
