//! Require explicit rule selectors in inline disable directives.
use crate::inline_config::collect_disable_sites;
use crate::lint_context::LintContext;
use crate::rule::{FixCapability, LintError, LintResult, LintWarning, Rule, RuleCategory, Severity};

#[derive(Debug, Clone, Default)]
pub struct MD098BlanketDisable;

impl Rule for MD098BlanketDisable {
    fn name(&self) -> &'static str {
        "MD098"
    }

    fn description(&self) -> &'static str {
        "Disable comments should name explicit rules"
    }

    fn category(&self) -> RuleCategory {
        RuleCategory::Other
    }

    fn should_skip(&self, ctx: &LintContext) -> bool {
        !ctx.content.contains("<!--")
    }

    fn check(&self, ctx: &LintContext) -> LintResult {
        let sites = collect_disable_sites(ctx.content, &ctx.code_blocks, ctx.inline_code_ranges());
        Ok(sites
            .into_iter()
            .filter(|site| site.rules.is_empty() || site.rules.iter().any(|rule| rule == "*"))
            .map(|site| {
                let offset = site.line_offset;
                let (line, column) = ctx.offset_to_line_col(offset + site.span.start);
                let end = offset + site.span.end;
                let end = if ctx.content.as_bytes().get(end.saturating_sub(1)) == Some(&b'\r') {
                    end - 1
                } else {
                    end
                };
                let (_, end_column) = ctx.offset_to_line_col(end);
                LintWarning {
                    rule_name: Some(self.name().to_owned()),
                    severity: Severity::Warning,
                    line,
                    column,
                    end_line: line,
                    end_column,
                    message: format!("Name explicit rules in this {} comment", site.kind),
                    fix: None,
                }
            })
            .collect())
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

    fn from_config(_config: &crate::config::Config) -> Box<dyn Rule> {
        Box::new(Self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::MarkdownFlavor;

    fn lint(content: &str) -> Vec<LintWarning> {
        crate::lint(
            content,
            &[Box::new(MD098BlanketDisable)],
            false,
            MarkdownFlavor::Standard,
            None,
            None,
        )
        .unwrap()
    }

    #[test]
    fn reports_all_blanket_scopes_even_inside_a_disabled_file() {
        let content = "<!-- rumdl-disable-file -->\n<!-- rumdl-disable -->\n<!-- markdownlint-disable-line -->\n<!-- rumdl-disable-next-line -->\nText.\n";
        let warnings = lint(content);
        assert_eq!(warnings.iter().map(|w| w.line).collect::<Vec<_>>(), [1, 2, 3, 4]);
        assert!(warnings.iter().all(|w| w.fix.is_none()));
    }

    #[test]
    fn explicit_selectors_and_code_examples_are_not_blanket_disables() {
        let content = "<!-- rumdl-disable-file MD013 -->\n<!-- markdownlint-disable-line line-length -->\n<!-- rumdl-disable-next-line MD001 MD033 -->\nText.\n\n```markdown\n<!-- rumdl-disable -->\n```\n\n`<!-- rumdl-disable -->`\n\n    <!-- rumdl-disable -->\n";
        assert!(lint(content).is_empty());
    }

    #[test]
    fn reports_wildcards_and_multiline_directives_at_the_opening_line() {
        let content = "é <!-- rumdl-disable-line * -->\r\n<!-- markdownlint-disable\r\n -->\r\n";
        let warnings = lint(content);
        assert_eq!(warnings[1].end_column, "<!-- markdownlint-disable".len() + 1);
        assert_eq!(
            warnings.iter().map(|w| (w.line, w.column)).collect::<Vec<_>>(),
            [(1, 3), (2, 1)]
        );
    }

    #[test]
    fn unknown_names_are_not_wildcards() {
        let content = "<!-- rumdl-disable-line lnie-length -->\n";
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        assert!(!ctx.inline_config().is_rule_disabled("MD013", 1));
        assert!(lint(content).is_empty());
    }

    #[test]
    fn wildcard_still_disables_other_rules() {
        let content = "# Heading. <!-- rumdl-disable-line * -->\n";
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        assert!(ctx.inline_config().is_rule_disabled("MD026", 1));
        assert_eq!(lint(content).len(), 1);
    }

    #[test]
    fn inline_policy_cannot_disable_itself() {
        let content = "<!-- rumdl-disable-file MD098 -->\n<!-- rumdl-disable-line -->\n";
        assert_eq!(lint(content).len(), 1);
    }
}
