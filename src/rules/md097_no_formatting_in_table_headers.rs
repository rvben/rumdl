//! Optional checks for inline formatting in GFM pipe-table header cells.
use super::inline_formatting::InlineFormatting;
use crate::lint_context::LintContext;
use crate::rule::{FixCapability, LintError, LintResult, Rule, RuleCategory};

use crate::rule_config_serde::RuleConfig;
use serde::{Deserialize, Serialize};

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
struct MD097Config {
    /// Report inline code spans in table headers.
    #[serde(default = "default_true")]
    pub(super) code: bool,
    /// Report strong emphasis (`**`/`__`) in table headers.
    #[serde(default = "default_true")]
    pub(super) strong: bool,
    /// Report ordinary emphasis (`*`/`_`) in table headers.
    #[serde(default = "default_true")]
    pub(super) emphasis: bool,
}

impl Default for MD097Config {
    fn default() -> Self {
        Self {
            code: true,
            strong: true,
            emphasis: true,
        }
    }
}

impl RuleConfig for MD097Config {
    const RULE_NAME: &'static str = "MD097";
}

#[derive(Debug, Clone)]
pub struct MD097NoFormattingInTableHeaders {
    formatting: InlineFormatting,
}

impl Default for MD097NoFormattingInTableHeaders {
    fn default() -> Self {
        Self::from_config_struct(MD097Config::default())
    }
}

impl MD097NoFormattingInTableHeaders {
    fn from_config_struct(config: MD097Config) -> Self {
        Self {
            formatting: InlineFormatting {
                code: config.code,
                strong: config.strong,
                emphasis: config.emphasis,
            },
        }
    }
}

impl Rule for MD097NoFormattingInTableHeaders {
    fn name(&self) -> &'static str {
        "MD097"
    }
    fn description(&self) -> &'static str {
        "Table headers should not contain inline formatting"
    }
    fn category(&self) -> RuleCategory {
        RuleCategory::Table
    }
    fn should_skip(&self, _ctx: &LintContext) -> bool {
        self.formatting.disabled()
    }
    fn check(&self, ctx: &LintContext) -> LintResult {
        Ok(self
            .formatting
            .check(ctx, ctx.pipe_table_header_lines(), self.name(), "table header"))
    }
    fn fix_capability(&self) -> FixCapability {
        FixCapability::Unfixable
    }
    fn fix(&self, ctx: &LintContext) -> Result<String, LintError> {
        Ok(ctx.content.to_owned())
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    crate::impl_rule_config_methods!(MD097Config);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::MarkdownFlavor;

    #[test]
    fn reports_rendered_constructs_and_source_columns_in_header_only() {
        let text = "> | 名 **A** | `B` | *C* |\r\n> | --- | --- | --- |\r\n> | **D** | `E` | *F* |\r\n";
        let ctx = LintContext::new(text, MarkdownFlavor::Standard, None);
        let rule = MD097NoFormattingInTableHeaders::default();
        let warnings = rule.check(&ctx).unwrap();
        assert_eq!(
            warnings
                .iter()
                .map(|w| (w.line, w.column, w.end_column))
                .collect::<Vec<_>>(),
            [(1, 7, 12), (1, 15, 18), (1, 21, 24)]
        );
        assert!(warnings.iter().all(|w| w.fix.is_none()));
        assert_eq!(rule.fix(&ctx).unwrap(), text);
    }

    #[test]
    fn recognizes_tables_with_a_single_inner_pipe_per_line() {
        let text = "a | **b**\n--- | ---\n";
        let ctx = LintContext::new(text, MarkdownFlavor::Standard, None);
        let rule = MD097NoFormattingInTableHeaders::default();
        assert!(!rule.should_skip(&ctx));
        assert_eq!(rule.check(&ctx).unwrap().len(), 1);
    }

    #[test]
    fn reports_formatting_in_a_list_item_table() {
        let ctx = LintContext::new("- | **a** | b |\n  | --- | --- |\n", MarkdownFlavor::Standard, None);
        let warnings = MD097NoFormattingInTableHeaders::default().check(&ctx).unwrap();
        assert_eq!(warnings.len(), 1);
        assert_eq!((warnings[0].line, warnings[0].column), (1, 5));
    }

    #[test]
    fn leaves_literals_and_prose_alone() {
        for text in [
            "| \\*foo\\* | user_id |\n| --- | --- |\n| *body* | `body` |\n",
            "| *just* | `prose` |\n\nregular paragraph\n",
            "```markdown\n| *text* |\n| --- |\n```\n",
            "    | *text* |\n    | --- |\n",
            "<!--\n| *text* |\n| --- |\n-->\n",
            "---\n| **label** | b |\n| --- | --- |\n---\n\n# *Heading*\n",
        ] {
            let ctx = LintContext::new(text, MarkdownFlavor::Standard, None);
            assert!(
                MD097NoFormattingInTableHeaders::default()
                    .check(&ctx)
                    .unwrap()
                    .is_empty(),
                "{text}"
            );
        }
    }
}
