//! MD068: Footnote definitions should not be empty
//!
//! This rule flags footnote definitions that have no content,
//! which is almost always a mistake.
//!
//! ## Example
//!
//! ### Incorrect
//! ```markdown
//! Text with [^1] reference.
//!
//! [^1]:
//! ```
//!
//! ### Correct
//! ```markdown
//! Text with [^1] reference.
//!
//! [^1]: This is the footnote content.
//! ```

use crate::config::MarkdownFlavor;
use crate::rule::{FixCapability, LintError, LintResult, LintWarning, Rule, RuleCategory, Severity};
use crate::rules::md066_footnote_validation::{FOOTNOTE_DEF_PATTERN, strip_blockquote_prefix};
use crate::utils::blockquote::parse_blockquote_prefix;
use crate::utils::code_block_utils::{Enclosure, StrippedLine, strip_enclosure, strip_quotes};
use regex::Regex;
use std::sync::LazyLock;

/// Pattern to match a complete footnote definition line and capture its content
/// Group 1: footnote ID
/// Group 2: content after the colon (may be empty or whitespace-only)
static FOOTNOTE_DEF_WITH_CONTENT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[ ]{0,3}\[\^([^\]]+)\]:(.*)$").unwrap());

#[derive(Debug, Default, Clone)]
pub struct MD068EmptyFootnoteDefinition;

impl MD068EmptyFootnoteDefinition {
    pub fn new() -> Self {
        Self
    }

    /// Whether content of the footnote stands below the line of its definition: the
    /// next text in the same quotes and list items is four columns in.
    ///
    /// Python-Markdown and Pandoc don't count from the list item, and for them the line
    /// directly below the definition can leave out quote markers.
    fn has_continuation_content(ctx: &crate::lint_context::LintContext, def_line_idx: usize) -> bool {
        const CONTENT_COLUMN: usize = 4;
        let counts_from_the_page = ctx.flavor == MarkdownFlavor::MkDocs || ctx.flavor.is_pandoc_compatible();
        let def_line = ctx.lines[def_line_idx].content(ctx.content);
        let quote_depth = parse_blockquote_prefix(def_line).map_or(0, |quote| quote.nesting_level);
        let (margin, _) = StrippedLine::default().indent(def_line);
        let enclosing = if counts_from_the_page {
            None
        } else {
            Self::enclosing(ctx, def_line_idx)
        };
        let is_comment = |index: usize| ctx.lines[index].in_html_comment || ctx.lines[index].in_mdx_comment;
        let mut is_lazy = counts_from_the_page;
        for (index, line_info) in ctx.lines.iter().enumerate().skip(def_line_idx + 1) {
            let line = line_info.content(ctx.content);
            let stripped = match &enclosing {
                Some(enclosing) => strip_enclosure(line, enclosing).map(|at| (at, true)),
                None => (if is_lazy { 0 } else { quote_depth }..=quote_depth)
                    .rev()
                    .find_map(|depth| Some((strip_quotes(line, depth, margin)?, depth == quote_depth))),
            };
            let Some((at, has_all_markers)) = stripped else {
                return false;
            };
            let (columns, Some(_)) = at.indent(line) else {
                // A blank line within the quotes doesn't end them.
                is_lazy &= has_all_markers;
                continue;
            };
            // A comment is no content, and goes on wherever its lines start.
            if is_comment(index) && (is_lazy || is_comment(index - 1)) {
                continue;
            }
            if columns < CONTENT_COLUMN {
                return false;
            }
            if !is_comment(index) {
                return true;
            }
        }
        false
    }

    /// The quotes and list items that hold the definition on this line, or `None` where
    /// the parser doesn't read the line as one, such as in a fenced directive of MyST.
    fn enclosing(ctx: &crate::lint_context::LintContext, def_line_idx: usize) -> Option<Vec<Enclosure>> {
        let def_line = ctx.lines[def_line_idx].content(ctx.content);
        let label = def_line.find("[^")?;
        let enclosing = ctx
            .parser_blocks()
            .enclosing(ctx.content, ctx.line_offsets[def_line_idx] + label, def_line);
        let (_, start) = strip_enclosure(def_line, &enclosing)?.indent(def_line);
        (start == Some(label)).then_some(enclosing)
    }
}

impl Rule for MD068EmptyFootnoteDefinition {
    fn name(&self) -> &'static str {
        "MD068"
    }

    fn description(&self) -> &'static str {
        "Footnote definitions should not be empty"
    }

    fn category(&self) -> RuleCategory {
        RuleCategory::Other
    }

    fn fix_capability(&self) -> FixCapability {
        FixCapability::Unfixable
    }

    fn should_skip(&self, ctx: &crate::lint_context::LintContext) -> bool {
        ctx.content.is_empty() || !ctx.content.contains("[^")
    }

    fn check(&self, ctx: &crate::lint_context::LintContext) -> LintResult {
        let mut warnings = Vec::new();

        for (line_idx, line_info) in ctx.lines.iter().enumerate() {
            // Skip special contexts
            if line_info.in_code_block
                || line_info.in_front_matter
                || line_info.in_html_comment
                || line_info.in_mdx_comment
                || line_info.in_html_block
            {
                continue;
            }

            let line = line_info.content(ctx.content);
            let line_stripped = strip_blockquote_prefix(line);

            // Check if this is a footnote definition
            if !FOOTNOTE_DEF_PATTERN.is_match(line_stripped) {
                continue;
            }

            // Extract the content after the colon
            if let Some(caps) = FOOTNOTE_DEF_WITH_CONTENT.captures(line_stripped) {
                if ctx.is_in_obsidian_comment(line_info.byte_offset + line_info.indent) {
                    continue;
                }
                let id = caps.get(1).map_or("", |m| m.as_str());
                let content = caps.get(2).map_or("", |m| m.as_str());

                // Check if content is empty or whitespace-only
                if content.trim().is_empty() {
                    // Check if this is a multi-line footnote (next line is indented continuation)
                    let has_continuation = Self::has_continuation_content(ctx, line_idx);

                    if !has_continuation {
                        warnings.push(LintWarning {
                            rule_name: Some(self.name().to_string()),
                            line: line_idx + 1,
                            column: 1,
                            end_line: line_idx + 1,
                            end_column: line.chars().count() + 1,
                            message: format!("Footnote definition '[^{id}]' is empty"),
                            severity: Severity::Error,
                            fix: None,
                        });
                    }
                }
            }
        }

        Ok(warnings)
    }

    fn fix(&self, ctx: &crate::lint_context::LintContext) -> Result<String, LintError> {
        // Can't auto-fix - we don't know what content should be
        Ok(ctx.content.to_string())
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn from_config(_config: &crate::config::Config) -> Box<dyn Rule>
    where
        Self: Sized,
    {
        Box::new(MD068EmptyFootnoteDefinition)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::LintContext;

    fn check(content: &str) -> Vec<LintWarning> {
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        MD068EmptyFootnoteDefinition::new().check(&ctx).unwrap()
    }

    #[test]
    fn test_non_empty_definition() {
        let content = r#"Text with [^1].

[^1]: This has content.
"#;
        let warnings = check(content);
        assert!(warnings.is_empty());
    }

    #[test]
    fn test_empty_definition() {
        let content = r#"Text with [^1].

[^1]:
"#;
        let warnings = check(content);
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].message.contains("empty"));
        assert!(warnings[0].message.contains("[^1]"));
    }

    #[test]
    fn test_whitespace_only_definition() {
        let content = "Text with [^1].\n\n[^1]:   \n";
        let warnings = check(content);
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].message.contains("empty"));
    }

    #[test]
    fn test_multi_line_footnote() {
        // Using explicit string to ensure proper spacing
        let content = "Text with [^1].\n\n[^1]:\n    This is the content.\n";
        let warnings = check(content);
        assert!(
            warnings.is_empty(),
            "Multi-line footnotes with continuation are valid: {warnings:?}"
        );
    }

    #[test]
    fn test_multi_paragraph_footnote() {
        let content = "Text with [^1].\n\n[^1]:\n    First paragraph.\n\n    Second paragraph.\n";
        let warnings = check(content);
        assert!(warnings.is_empty(), "Multi-paragraph footnotes: {warnings:?}");
    }

    #[test]
    fn test_multiple_empty_definitions() {
        let content = r#"Text with [^1] and [^2].

[^1]:
[^2]:
"#;
        let warnings = check(content);
        assert_eq!(warnings.len(), 2);
    }

    #[test]
    fn test_mixed_empty_and_non_empty() {
        let content = r#"Text with [^1] and [^2].

[^1]: Has content
[^2]:
"#;
        let warnings = check(content);
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].message.contains("[^2]"));
    }

    #[test]
    fn test_skip_code_blocks() {
        let content = r#"Text.

```
[^1]:
```
"#;
        let warnings = check(content);
        assert!(warnings.is_empty());
    }

    #[test]
    fn test_blockquote_empty_definition() {
        let content = r#"> Text with [^1].
>
> [^1]:
"#;
        let warnings = check(content);
        assert_eq!(warnings.len(), 1);
    }

    #[test]
    fn test_blockquote_with_continuation() {
        // Using explicit string for clarity
        let content = "> Text with [^1].\n>\n> [^1]:\n>     Content on next line.\n";
        let warnings = check(content);
        assert!(warnings.is_empty(), "Blockquote with continuation: {warnings:?}");
    }

    /// A note holds the code that is indented below it, whatever the code says, and
    /// ends where another note or unindented code starts.
    #[test]
    fn test_definition_next_to_code() {
        for (content, empty) in [
            ("[^a]:\n\n        code\n", false),
            ("[^a]:\n\n        >\n", false),
            ("> [^a]:\n>\n>         >\n", false),
            ("> [^a]:\n>\n>\n>     Text\n", false),
            ("[^a]:\r\n\r\n    Text\r\n", false),
            ("[^a]:\n    > Text\n", false),
            // A tab after a marker counts from the marker's column.
            ("> [^a]:\n>\t  ~~~\n>     code\n>     ~~~\n", false),
            ("> [^a]:\n>\tText\n", true),
            // Without all of its markers, a line ends the quote with the note in it.
            ("> [^a]:\n\n>     >\n", true),
            ("> [^a]:\n\n>     code\n", true),
            ("> [^a]:\n\n    code\n", true),
            ("> > [^a]:\n>\n> >     code\n", true),
            ("> > [^a]:\n> >\n> >     code\n", false),
            ("1.  Item\n\n    > [^a]:\n    >     Text\n", false),
            // A marker four columns further in than the quote is code after it.
            ("> [^a]:\n>\n    >     sample\n", true),
            ("   > [^a]:\n>     Text\n", false),
            // Neither does one that is further in than the marker above allows.
            ("   > [^a]:\n>\n    >     sample\n", true),
            // An unquoted comment ends the quote too.
            ("> [^a]:\n<!-- comment -->\n>     Text\n", true),
            ("[^a]:\n    ~~~\n    code\n    ~~~\n", false),
            ("[^a]:\n~~~\n    code\n~~~\n", true),
            ("[^a]:\n\n[^b]: >     code\n\n    More text.\n", true),
            ("[^a]:\n\n[^b]: ~~~\n    code\n    ~~~\n", true),
            // HTML and comments end a note like text does, and only HTML is content.
            ("[^a]:\n\n<div>Outside</div>\n\n    > sample\n", true),
            ("[^a]:\n\n<!-- comment -->\n\n    > sample\n", true),
            ("[^a]:\n\n    <!-- comment -->\n", true),
            ("[^a]:\n\n    <!-- comment -->\n\n    Text\n", false),
            ("[^a]:\n\n    <!--\n    comment\n  -->\n\n    Text\n", false),
            ("[^a]:\n\n    <div>Text</div>\n", false),
        ] {
            let lines: Vec<_> = check(content).iter().map(|warning| warning.line).collect();
            assert_eq!(lines, vec![1; usize::from(empty)], "{content:?}");
        }
    }

    /// The content of a note in a list item is four columns further in than the content
    /// of the item.
    #[test]
    fn test_definition_in_a_list_item() {
        for (content, empty) in [
            ("- Item\n\n  [^a]:\n\n    Text\n", true),
            ("- Item\n\n  [^a]:\n\n    > Text\n", true),
            ("- Item\n\n  [^a]:\n\n     Text\n", true),
            ("- Item\n\n  [^a]:\n\n      Text\n", false),
            ("- Item\n\n  [^a]:\n\n      > Text\n", false),
            ("1. Item\n\n   [^a]:\n\n      Text\n", true),
            ("1. Item\n\n   [^a]:\n\n       Text\n", false),
            // One column into the item.
            ("- Item\n\n   [^a]:\n\n      Text\n", false),
            ("> - Item\n>\n>   [^a]:\n>\n>     Text\n", true),
            ("> - Item\n>\n>   [^a]:\n>\n>       Text\n", false),
            // The columns of the item are outside the quote.
            ("- Item\n\n  > [^a]:\n  >     Text\n", false),
            // Quotes and items in each other.
            ("> 1.  Item\n>\n>     > [^a]:\n>     >     Text\n", false),
            ("> 1.  Item\n>\n>     > [^a]:\n>     >    Text\n", true),
            ("- Outer\n\n  > - Inner\n  >\n  >   [^a]:\n  >\n  >     Text\n", true),
            ("- Outer\n\n  > - Inner\n  >\n  >   [^a]:\n  >\n  >       Text\n", false),
            // The item has ended, or was none. An empty one ends at the blank line.
            ("-\n\n  [^a]:\n\n    Text\n", false),
            ("- Item\n\n[^a]:\n\n    Text\n", false),
            ("- Item\n[^a]:\n    Text\n", false),
            ("Text\n\n  [^a]:\n\n    Text\n", false),
        ] {
            let warnings = check(content);
            assert_eq!(warnings.len(), usize::from(empty), "{content:?}: {warnings:?}");
        }
    }

    /// Python-Markdown and Pandoc count from the edge of the page, and take an unquoted
    /// line directly below the definition as part of the quote.
    #[test]
    fn test_definition_in_a_list_item_or_quote_by_flavor() {
        use MarkdownFlavor::{Hugo, Kramdown, MkDocs, MyST, Obsidian, Pandoc, Quarto, Standard};

        for (content, empty, empty_in_lazy_flavors) in [
            ("- Item\n\n  [^a]:\n    Text\n", true, false),
            ("1. Item\n\n   [^a]:\n\n    Text\n", true, false),
            ("> - Item\n>\n>   [^a]:\n>     Text\n", true, false),
            ("- Item\n\n  [^a]:\n      Text\n", false, false),
            ("- Item\n\n    > [^a]:\n    >     Text\n", false, false),
            ("- Item\n\n    > [^a]:\n    >\n    >\n    > Text\n", true, true),
            ("> [^a]:\n    Text\n", true, false),
            ("> > [^a]:\n>     Text\n", true, false),
            (
                "- > Item\n  >\n  > [^a]:\n    <!-- comment -->\n    Text\n",
                true,
                false,
            ),
            // Behind a blank line without the marker, the quote has ended for them too.
            ("> [^a]:\n\n    Text\n", true, true),
            ("> [^a]:\n>\n    Text\n", true, false),
            ("> > [^a]:\n> >\n>     Text\n", true, false),
            ("> > [^a]:\n>\n>     Text\n", true, true),
            ("> [^a]:\n>\n\n    Text\n", true, true),
            (
                "- > Item\n  >\n  > [^a]:\n    <!-- comment -->\n\n    Text\n",
                true,
                true,
            ),
            ("- Item\n\n  [^a]:\n\nText\n", true, true),
        ] {
            for (flavors, empty) in [
                (&[Standard, Obsidian, Kramdown, MyST, Hugo][..], empty),
                (&[MkDocs, Pandoc, Quarto], empty_in_lazy_flavors),
            ] {
                for &flavor in flavors {
                    let ctx = LintContext::new(content, flavor, None);
                    let warnings = MD068EmptyFootnoteDefinition::new().check(&ctx).unwrap();
                    assert_eq!(
                        warnings.len(),
                        usize::from(empty),
                        "{flavor:?} {content:?}: {warnings:?}"
                    );
                }
            }
        }
        // For Pandoc, a comment at the edge of the page is in the note.
        for flavor in [Pandoc, Quarto] {
            let ctx = LintContext::new("[^a]:\n\n<!-- comment -->\n    Text\n", flavor, None);
            assert_eq!(
                MD068EmptyFootnoteDefinition::new().check(&ctx).unwrap(),
                [],
                "{flavor:?}"
            );
        }
    }

    #[test]
    fn test_named_footnote_empty() {
        let content = r#"Text with [^note].

[^note]:
"#;
        let warnings = check(content);
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].message.contains("[^note]"));
    }

    #[test]
    fn test_content_after_colon_space() {
        let content = r#"Text with [^1].

[^1]: Content here
"#;
        let warnings = check(content);
        assert!(warnings.is_empty());
    }
}
