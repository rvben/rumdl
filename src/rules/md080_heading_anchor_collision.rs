//! Rule MD080: Heading anchors must be unique.
//!
//! Two headings whose generated URL-safe anchor (slug) is identical produce a
//! collision: a `[text](#slug)` link and, under the MDXG virtual-page model,
//! the page identifier derived from an H1/H2 title can only resolve to the
//! *first* occurrence. GitHub/MkDocs paper over this by auto-suffixing the
//! later anchor (`slug-1`), which is functional but surprising and breaks any
//! hand-written `#slug` link that meant the second heading.
//!
//! This is distinct from:
//! - **MD024** (duplicate heading *text*) - misses distinct texts that
//!   slugify identically (`Setup & Run` vs `Setup Run`, `C++` vs `C`).
//! - **MD051** (broken/missing fragment *targets*) - this flags *ambiguous*
//!   targets, where the reference resolves but not unambiguously.
//!
//! Diagnostic only: renaming a heading is a semantic choice, so there is no
//! auto-fix. Opt-in, because the collision is functional under platform
//! auto-suffixing and flagging it changes established lint output.

use crate::lint_context::{LintContext, ParsedHeading};
use crate::rule::{FixCapability, LintError, LintResult, LintWarning, Rule, RuleCategory, Severity};
use crate::rule_config_serde::RuleConfig;
use crate::utils::anchor_styles::AnchorStyle;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

fn default_levels() -> Vec<u8> {
    vec![1, 2, 3, 4, 5, 6]
}

/// Configuration for MD080 (Heading anchor collision)
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct MD080Config {
    /// Anchor generation style to match the target platform.
    #[serde(default, alias = "anchor_style")]
    pub anchor_style: AnchorStyle,

    /// Heading levels whose anchors must be unique. Defaults to all levels
    /// (any heading can be a fragment target). Set to `[1, 2]` to check only
    /// the MDXG virtual-page identifiers derived from H1/H2 titles.
    #[serde(default = "default_levels")]
    #[schemars(inner(range(min = 1, max = 6)))]
    pub levels: Vec<u8>,
}

impl Default for MD080Config {
    fn default() -> Self {
        Self {
            anchor_style: AnchorStyle::default(),
            levels: default_levels(),
        }
    }
}

impl RuleConfig for MD080Config {
    const RULE_NAME: &'static str = "MD080";
}

#[derive(Debug, Clone)]
pub struct MD080HeadingAnchorCollision {
    config: MD080Config,
    /// Whether `config.anchor_style` was chosen rather than derived from a
    /// flavor. Unpinned, the style follows the flavor of the file being
    /// checked; see [`MD080HeadingAnchorCollision::anchor_style`].
    anchor_style_pinned: bool,
}

impl Default for MD080HeadingAnchorCollision {
    fn default() -> Self {
        Self::from_config_struct(MD080Config::default())
    }
}

impl MD080HeadingAnchorCollision {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn from_config_struct(config: MD080Config) -> Self {
        Self {
            config,
            anchor_style_pinned: true,
        }
    }

    /// The anchor style to generate slugs with for the file in `ctx`.
    ///
    /// A style the user pinned applies to every file. Otherwise it follows the
    /// flavor the file is parsed with, which `per-file-flavor` can make
    /// different from the global flavor the rule was constructed with.
    fn anchor_style(&self, ctx: &LintContext) -> AnchorStyle {
        if self.anchor_style_pinned {
            self.config.anchor_style
        } else {
            AnchorStyle::for_flavor(ctx.flavor)
        }
    }

    /// Resolve a heading's anchor and either record it as the first occurrence
    /// or, if some earlier heading already produced the same anchor, emit a
    /// collision warning pointing back at that first heading. The warning covers the heading text, which the
    /// underline of a Setext heading can stretch across several lines.
    fn record(
        &self,
        parsed: &ParsedHeading<'_>,
        ctx: &LintContext,
        anchor_style: AnchorStyle,
        seen: &mut HashMap<String, usize>,
        warnings: &mut Vec<LintWarning>,
    ) {
        let heading = parsed.heading;
        if !self.config.levels.contains(&heading.level) {
            return;
        }

        // Explicit IDs retain their case for case-sensitive HTML matching.
        let anchor = heading
            .custom_id
            .clone()
            .unwrap_or_else(|| anchor_style.heading_fragment(parsed, ctx.content));
        if anchor.is_empty() {
            return;
        }

        if let Some(&first_line) = seen.get(&anchor) {
            let (start_line, start_col, end_line, end_col) = parsed.text_position_range(ctx);
            warnings.push(LintWarning {
                rule_name: Some(self.name().to_string()),
                severity: Severity::Warning,
                line: start_line,
                column: start_col,
                end_line,
                end_column: end_col,
                message: format!(
                    "Heading anchor '{anchor}' collides with the heading at line {first_line}; \
                     fragment links and any derived page identifier resolve only to the first occurrence"
                ),
                fix: None,
            });
        } else {
            seen.insert(anchor, parsed.first_line_num());
        }
    }
}

impl Rule for MD080HeadingAnchorCollision {
    fn name(&self) -> &'static str {
        "MD080"
    }

    fn description(&self) -> &'static str {
        "Heading anchors must be unique"
    }

    fn check(&self, ctx: &LintContext) -> LintResult {
        let mut warnings = Vec::new();
        // anchor -> 1-based line of the first heading that produced it.
        let mut seen: HashMap<String, usize> = HashMap::new();
        let anchor_style = self.anchor_style(ctx);

        for parsed in ctx.headings() {
            let heading = parsed.heading;
            if heading.text.is_empty() {
                continue;
            }
            self.record(&parsed, ctx, anchor_style, &mut seen, &mut warnings);
        }

        Ok(warnings)
    }

    fn fix_capability(&self) -> FixCapability {
        // Renaming a heading (and every link that targets it) is a semantic
        // decision the linter must not make automatically, so the fix
        // coordinator must treat MD080 as diagnostic-only.
        FixCapability::Unfixable
    }

    fn fix(&self, _ctx: &LintContext) -> Result<String, LintError> {
        Err(LintError::FixFailed("MD080 has no auto-fix".to_string()))
    }

    fn category(&self) -> RuleCategory {
        RuleCategory::Heading
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    crate::impl_rule_config_sections!(MD080Config);

    fn from_config(config: &crate::config::Config) -> Box<dyn Rule>
    where
        Self: Sized,
    {
        let mut rule_config = crate::rule_config_serde::load_rule_config::<MD080Config>(config);

        // Mirror MD051: when the user has not pinned an anchor style, follow
        // the active flavor's native anchor generation. The global flavor settles
        // it here for `rumdl config`; a file `per-file-flavor` gives another flavor
        // re-derives it in `anchor_style()`.
        let explicit_style_present = config
            .rules
            .get("MD080")
            .is_some_and(|rc| rc.values.contains_key("anchor-style") || rc.values.contains_key("anchor_style"));
        if !explicit_style_present {
            rule_config.anchor_style = AnchorStyle::for_flavor(config.global.flavor);
        }

        Box::new(MD080HeadingAnchorCollision {
            config: rule_config,
            anchor_style_pinned: explicit_style_present,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::MarkdownFlavor;

    fn check(content: &str) -> Vec<LintWarning> {
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        MD080HeadingAnchorCollision::new().check(&ctx).unwrap()
    }

    fn check_with(config: MD080Config, content: &str) -> Vec<LintWarning> {
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        MD080HeadingAnchorCollision::from_config_struct(config)
            .check(&ctx)
            .unwrap()
    }

    /// Python-Markdown collapses the doubled hyphen, so these two headings share
    /// `#test-double`; GitHub keeps it, so they do not collide. The count alone
    /// therefore names the anchor style in force.
    const ANCHOR_STYLE_PROBE: &str = "# Test--Double\n\n## Test Double\n";

    fn collisions(rule: &dyn Rule, flavor: MarkdownFlavor) -> usize {
        let ctx = LintContext::new(ANCHOR_STYLE_PROBE, flavor, None);
        rule.check(&ctx).unwrap().len()
    }

    /// An unpinned anchor style follows the flavor of the file being checked,
    /// not the global flavor the rule was constructed with. `per-file-flavor`
    /// makes those differ, and the style is decided per file.
    #[test]
    fn test_unpinned_anchor_style_follows_the_file_flavor() {
        let rule_from_global = |flavor| {
            let mut config = crate::config::Config::default();
            config.global.flavor = flavor;
            MD080HeadingAnchorCollision::from_config(&config)
        };

        // Global standard: construction settles on GitHub anchors, under which
        // the two headings keep distinct slugs.
        let standard_global = rule_from_global(MarkdownFlavor::Standard);
        assert_eq!(
            collisions(standard_global.as_ref(), MarkdownFlavor::Standard),
            0,
            "GitHub anchors keep the doubled hyphen, so there is no collision"
        );
        // A file `per-file-flavor` parses as MkDocs is checked against
        // Python-Markdown anchors, where the two slugs are the same.
        assert_eq!(
            collisions(standard_global.as_ref(), MarkdownFlavor::MkDocs),
            1,
            "a mkdocs file must be checked against Python-Markdown anchors even under a standard global flavor"
        );

        // The same in reverse: a standard file under a MkDocs global flavor.
        let mkdocs_global = rule_from_global(MarkdownFlavor::MkDocs);
        assert_eq!(collisions(mkdocs_global.as_ref(), MarkdownFlavor::MkDocs), 1);
        assert_eq!(
            collisions(mkdocs_global.as_ref(), MarkdownFlavor::Standard),
            0,
            "a standard file must be checked against GitHub anchors even under a mkdocs global flavor"
        );
    }

    /// Control for the above: a style the user pinned is theirs, and applies to
    /// every file whatever flavor it is parsed with.
    #[test]
    fn test_pinned_anchor_style_ignores_the_file_flavor() {
        let mut config = crate::config::Config::default();
        config.global.flavor = MarkdownFlavor::MkDocs;
        let mut rule_config = crate::config::RuleConfig::default();
        rule_config
            .values
            .insert("anchor-style".to_string(), toml::Value::String("github".to_string()));
        config.rules.insert("MD080".to_string(), rule_config);
        let rule = MD080HeadingAnchorCollision::from_config(&config);

        for flavor in [
            MarkdownFlavor::Standard,
            MarkdownFlavor::MkDocs,
            MarkdownFlavor::Kramdown,
        ] {
            assert_eq!(
                collisions(rule.as_ref(), flavor),
                0,
                "pinned github anchors must survive a {flavor:?} file"
            );
        }
    }

    /// Directly constructed rules are pinned: nothing derived their style from a
    /// flavor, so there is nothing to re-derive.
    #[test]
    fn test_directly_constructed_rule_keeps_its_anchor_style() {
        let rule = MD080HeadingAnchorCollision::from_config_struct(MD080Config {
            anchor_style: AnchorStyle::PythonMarkdown,
            ..Default::default()
        });
        assert_eq!(
            collisions(&rule, MarkdownFlavor::Standard),
            1,
            "an explicitly constructed Python-Markdown rule must not follow the file flavor"
        );
    }

    #[test]
    fn flags_distinct_text_same_github_slug() {
        // "Setup & Run" and "Setup Run" both slugify to `setup--run` /
        // `setup-run` family; under GitHub they collide on `setup--run`.
        let w = check("# Setup & Run\n\n# Setup  Run\n");
        assert_eq!(w.len(), 1, "got: {w:?}");
        assert!(w[0].message.contains("collides with the heading at line 1"));
        assert_eq!(w[0].line, 3);
    }

    #[test]
    fn flags_punctuation_only_difference() {
        // "C++" -> "c", "C" -> "c" under GitHub.
        let w = check("# C++\n\n## C\n");
        assert_eq!(w.len(), 1, "got: {w:?}");
    }

    #[test]
    fn flags_same_text_across_levels() {
        // Same text at different levels: MD024 with allow_different_nesting
        // would NOT flag this, but the anchor `#intro` is genuinely ambiguous.
        let w = check("# Intro\n\nbody\n\n## Intro\n");
        assert_eq!(w.len(), 1, "distinct-level slug collision must flag: {w:?}");
        assert_eq!(w[0].line, 5);
    }

    #[test]
    fn no_warning_when_slugs_differ() {
        assert!(check("# Alpha\n\n## Beta\n\n### Gamma\n").is_empty());
    }

    #[test]
    fn flags_three_way_collision_once_per_extra() {
        let w = check("# Dup\n\n## Dup\n\n### Dup\n");
        assert_eq!(w.len(), 2, "first defines, each later collides: {w:?}");
        assert_eq!(w[0].line, 3);
        assert_eq!(w[1].line, 5);
    }

    #[test]
    fn flags_colliding_custom_ids() {
        let w = check("# Alpha {#dup}\n\n## Beta {#dup}\n");
        assert_eq!(w.len(), 1, "got: {w:?}");
        assert!(w[0].message.contains("'dup'"));
    }

    #[test]
    fn custom_id_disambiguates_same_text() {
        // Same visible text but explicit distinct ids => no collision.
        let w = check("# Repeat {#first}\n\n## Repeat {#second}\n");
        assert!(w.is_empty(), "explicit ids disambiguate: {w:?}");
    }

    #[test]
    fn ignores_headings_in_code_fences() {
        let w = check("# Title\n\n```\n# Title\n```\n");
        assert!(w.is_empty(), "fenced `# Title` is not a heading: {w:?}");
    }

    #[test]
    fn ignores_front_matter() {
        let w = check("---\ntitle: Title\n---\n\n# Title\n\n## Title\n");
        // Two real headings still collide; front matter must not add a third.
        assert_eq!(w.len(), 1, "got: {w:?}");
        assert_eq!(w[0].line, 7);
    }

    #[test]
    fn levels_filter_restricts_scope() {
        // H3 collision is ignored when only H1/H2 page ids are checked.
        let cfg = MD080Config {
            anchor_style: AnchorStyle::GitHub,
            levels: vec![1, 2],
        };
        let w = check_with(cfg, "# Page\n\n### Dup\n\n### Dup\n");
        assert!(w.is_empty(), "H3 collisions excluded by levels=[1,2]: {w:?}");
    }

    #[test]
    fn forgejo_anchor_style_collapses_separator_runs() {
        // Both headings slug to `the-end-yay` under Forgejo, while GitHub
        // keeps the punctuation as three hyphens and separates them.
        let content = "# The End - yay\n\n## The End yay\n";
        let forgejo = MD080Config {
            anchor_style: AnchorStyle::Forgejo,
            ..Default::default()
        };
        let github = MD080Config {
            anchor_style: AnchorStyle::GitHub,
            ..Default::default()
        };
        assert_eq!(
            check_with(forgejo, content).len(),
            1,
            "Forgejo collapses `-` and spaces into one separator"
        );
        assert!(
            check_with(github, content).is_empty(),
            "GitHub keeps the slugs distinct"
        );
    }

    #[test]
    fn forgejo_fallback_and_source_markup_affect_collisions() {
        let cfg = MD080Config {
            anchor_style: AnchorStyle::Forgejo,
            ..Default::default()
        };
        let content = "# !!!\n\n# ???\n\n# See [docs](a)\n\n# See [docs](b)\n\n# Title\n\n# Title <a id=\"x\"></a>\n";
        let warnings = check_with(cfg, content);
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert_eq!(warnings[0].line, 3);
    }

    #[test]
    fn forgejo_prefixed_and_setext_headings_collide_with_their_base() {
        let cfg = MD080Config {
            anchor_style: AnchorStyle::Forgejo,
            ..Default::default()
        };
        let warnings = check_with(cfg, "# Foo\n\n# User content foo\n\nFirst line\nFoo\n===\n");
        assert_eq!(warnings.iter().map(|w| w.line).collect::<Vec<_>>(), [3, 5]);
    }

    #[test]
    fn forgejo_anchor_style_is_configurable() {
        let config: MD080Config = toml::from_str("anchor-style = \"forgejo\"").unwrap();
        assert_eq!(config.anchor_style, AnchorStyle::Forgejo);
        // `1.2 Foo bar` -> `1-2-foo-bar`, so it collides with that literal text.
        assert_eq!(check_with(config, "# 1.2 Foo bar\n\n## 1-2-foo-bar\n").len(), 1);
    }

    #[test]
    fn anchor_style_changes_collision_outcome() {
        // "a_b" vs "ab": GitHub preserves `_` (slugs `a_b` / `ab`, distinct),
        // Kramdown strips `_` (both become `ab`, a collision).
        let content = "# a_b\n\n## ab\n";
        assert!(
            check_with(
                MD080Config {
                    anchor_style: AnchorStyle::GitHub,
                    levels: default_levels()
                },
                content
            )
            .is_empty(),
            "GitHub keeps the underscore, slugs stay distinct"
        );
        assert_eq!(
            check_with(
                MD080Config {
                    anchor_style: AnchorStyle::Kramdown,
                    levels: default_levels()
                },
                content
            )
            .len(),
            1,
            "Kramdown removes `_`, so both headings slug to `ab`"
        );
    }

    #[test]
    fn flags_setext_heading_collision() {
        // Setext headings produce fragment anchors too; a Setext H1 and an
        // ATX H2 with the same slug collide just like two ATX headings.
        let w = check("Intro\n=====\n\nbody\n\n## Intro\n");
        assert_eq!(w.len(), 1, "setext + atx slug collision must flag: {w:?}");
        assert_eq!(w[0].line, 6);
    }

    #[test]
    fn custom_id_case_is_significant() {
        // HTML id matching is case-sensitive: {#API} and {#api} are distinct
        // anchors, so they must NOT be reported as a collision.
        let w = check("# Alpha {#API}\n\n## Beta {#api}\n");
        assert!(w.is_empty(), "custom ids differing only in case are distinct: {w:?}");
    }

    #[test]
    fn flags_blockquote_heading_collision() {
        // A blockquoted ATX heading still emits a fragment anchor (mirrors
        // MD051), so it collides with a same-slug top-level heading.
        let w = check("> ## Intro\n\n## Intro\n");
        assert_eq!(w.len(), 1, "blockquote heading slug collision must flag: {w:?}");
        assert_eq!(w[0].line, 3);
    }

    #[test]
    fn flags_blockquote_setext_heading_collision() {
        // A quoted setext heading emits an anchor just like a quoted ATX heading.
        let w = check("> Intro\n> -----\n\n## Intro\n");
        assert_eq!(w.len(), 1, "quoted setext heading slug collision must flag: {w:?}");
        assert_eq!(w[0].line, 4);
    }

    #[test]
    fn blockquote_in_html_block_is_not_a_heading() {
        // A CommonMark HTML block is raw content. Its blockquote-like line does
        // not render as Markdown and therefore emits no heading anchor.
        let w = check("<div>\n> ## Intro\n</div>\n\n## Intro\n");
        assert!(w.is_empty(), "raw HTML must not create a heading collision: {w:?}");
    }

    #[test]
    fn no_auto_fix_offered() {
        let w = check("# Dup\n\n## Dup\n");
        assert!(w[0].fix.is_none());
        let ctx = LintContext::new("# Dup\n\n## Dup\n", MarkdownFlavor::Standard, None);
        assert!(MD080HeadingAnchorCollision::new().fix(&ctx).is_err());
    }

    #[test]
    fn empty_document_is_clean() {
        assert!(check("").is_empty());
        assert!(check("Just prose, no headings.\n").is_empty());
    }

    #[test]
    fn flags_multi_line_setext_heading_colliding_with_an_atx_heading() {
        // The setext heading's anchor comes from the joined text of both its
        // lines, so it collides with the ATX heading above. The warning covers
        // the whole heading text: from its first line to the end of its last.
        let w = check("# First line second line\n\nFirst line\nsecond line\n===\n");
        assert_eq!(w.len(), 1, "the joined text collides: {w:?}");
        assert_eq!(w[0].line, 3, "reported on the heading's first text line");
        assert_eq!(w[0].column, 1);
        assert_eq!(w[0].end_line, 4, "the range ends on the last text line");
        assert_eq!(w[0].end_column, 12, "one past the end of `second line`");
    }
}
