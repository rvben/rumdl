//! Rule MD093: inline formatting inside a heading.
//!
//! A heading is not only text on the page. It is also the source of generated
//! artifacts — a table of contents, an anchor, a sidebar or outline entry, a
//! PDF bookmark — and inline markup reaches those inconsistently. One generator
//! strips the markers, another emits them literally, a third keeps the markup in
//! the page and drops it from the anchor, so the same heading can read
//! `Method map()` in the body and ``Method `map()` `` in the table of contents.
//! Nothing in the source says which will happen, because the answer belongs to
//! the tool that consumes the document rather than to the document.
//!
//! The other half of the problem is that markup in a heading is often
//! unintentional. A heading that names a file or an identifier containing `_`
//! or `*` becomes emphasis on its own: the heading `## __tests__/gt.test.js`
//! renders as *tests*/gt.test.js. The underscores are gone from the page, from
//! the anchor and from the table of contents, and the document lints clean, so
//! nothing tells the author the path they published is not the path they wrote.
//!
//! The rule is off by default: a code span naming a method in a heading is
//! normal practice in plenty of projects, and a project that wants its headings
//! free of markup enables the rule deliberately.
//!
//! **Detection only, by design.** Removing the markers changes what renders
//! rather than only how the source reads:
//!
//! - a heading whose path sits in a code span — dropping the backticks turns
//!   the path into bold text;
//! - `## **tests**/sort.test.js` — dropping the emphasis yields
//!   `tests/sort.test.js`, a plausible path that was never in the source.
//!
//! Both rewrites are silent corruptions, and which one the author meant (rewrite
//! the heading, escape the markers, move the identifier out of the heading) is
//! not derivable from the source.

mod md093_config;
#[cfg(test)]
mod tests;

use super::inline_formatting::InlineFormatting;
use crate::lint_context::LintContext;
use crate::rule::{FixCapability, LintError, LintResult, Rule, RuleCategory};
use md093_config::MD093Config;

#[derive(Debug, Clone)]
pub struct MD093NoFormattingInHeadings {
    formatting: InlineFormatting,
}

impl Default for MD093NoFormattingInHeadings {
    fn default() -> Self {
        Self::from_config_struct(MD093Config::default())
    }
}

impl MD093NoFormattingInHeadings {
    fn from_config_struct(config: MD093Config) -> Self {
        Self {
            formatting: InlineFormatting {
                code: config.code,
                strong: config.strong,
                emphasis: config.emphasis,
            },
        }
    }
}

impl Rule for MD093NoFormattingInHeadings {
    fn name(&self) -> &'static str {
        "MD093"
    }

    fn description(&self) -> &'static str {
        "Headings should not contain inline formatting"
    }

    fn category(&self) -> RuleCategory {
        RuleCategory::Heading
    }

    fn should_skip(&self, _ctx: &LintContext) -> bool {
        // Every switch off is the only cheap answer. Whether a document has
        // headings is not decidable from a character: an ATX heading needs `#`,
        // a setext heading needs neither.
        self.formatting.disabled()
    }

    fn check(&self, ctx: &LintContext) -> LintResult {
        // A setext underline makes every text line of the preceding paragraph
        // heading text, but a heading is recorded on its last text line only.
        let lines = ctx
            .headings()
            .flat_map(|heading| heading.first_line_num()..=heading.line_num);
        Ok(self.formatting.check(ctx, lines, self.name(), "heading"))
    }

    fn fix_capability(&self) -> FixCapability {
        FixCapability::Unfixable
    }

    fn fix(&self, ctx: &LintContext) -> Result<String, LintError> {
        // Detection only: see the module comment. Every mechanical rewrite of
        // the markers changes the rendered heading.
        Ok(ctx.content.to_string())
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    crate::impl_rule_config_methods!(MD093Config);
}
