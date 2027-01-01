//!
//! Rule MD054: Link and image style should be consistent
//!
//! See [docs/md054.md](../../docs/md054.md) for full documentation, configuration, and examples.

use crate::rule::{Fix, LintError, LintResult, LintWarning, Rule, RuleCategory, Severity};
use pulldown_cmark::LinkType;
use std::collections::HashMap;

mod label;
mod md054_config;
mod transform;

use md054_config::{MD054Config, PreferredStyles};

/// URL-inline labels must display the literal URL. Parse labels containing
/// possible inline syntax to preserve authored formatting during conversion.
fn link_text_matches_url(text: &str, url: &str) -> bool {
    let equal = text == url;
    if equal && !text.contains(['\\', '`', '*', '_', '~', '[', ']', '&', '<', '>']) {
        return true;
    }
    if !equal && !text.contains('\\') {
        return false;
    }
    let mut remaining = url;
    for event in pulldown_cmark::Parser::new_ext(text, pulldown_cmark::Options::ENABLE_STRIKETHROUGH) {
        match event {
            pulldown_cmark::Event::Start(pulldown_cmark::Tag::Paragraph)
            | pulldown_cmark::Event::End(pulldown_cmark::TagEnd::Paragraph) => {}
            pulldown_cmark::Event::Text(value) => {
                let Some(rest) = remaining.strip_prefix(value.as_ref()) else {
                    return false;
                };
                remaining = rest;
            }
            _ => return false,
        }
    }
    remaining.is_empty()
}

/// Rule MD054: Link and image style should be consistent
///
/// This rule is triggered when different link or image styles are used in the same document.
/// Markdown supports various styles for links and images, and this rule enforces consistency.
///
/// ## Supported Link Styles
///
/// - **Autolink**: `<https://example.com>`
/// - **Inline**: `[link text](https://example.com)`
/// - **URL Inline**: Special case of inline links where the URL itself is also the link text: `[https://example.com](https://example.com)`
/// - **Shortcut**: `[link text]` (requires a reference definition elsewhere in the document)
/// - **Collapsed**: `[link text][]` (requires a reference definition with the same name)
/// - **Full**: `[link text][reference]` (requires a reference definition for the reference)
///
/// ## Configuration Options
///
/// You can configure which link styles are allowed. By default, all styles are allowed:
///
/// ```yaml
/// MD054:
///   autolink: true    # Allow autolink style
///   inline: true      # Allow inline style
///   url_inline: true  # Allow URL inline style
///   shortcut: true    # Allow shortcut style
///   collapsed: true   # Allow collapsed style
///   full: true        # Allow full style
/// ```
///
/// To enforce a specific style, set only that style to `true` and all others to `false`.
///
/// ## Unicode Support
///
/// This rule fully supports Unicode characters in link text and URLs, including:
/// - Combining characters (e.g., cafe)
/// - Zero-width joiners (e.g., family emojis)
/// - Right-to-left text (e.g., Arabic, Hebrew)
/// - Emojis and other special characters
///
/// ## Rationale
///
/// Consistent link styles improve document readability and maintainability. Different link
/// styles have different advantages (e.g., inline links are self-contained, reference links
/// keep the content cleaner), but mixing styles can create confusion.
///
#[derive(Debug, Default, Clone)]
pub struct MD054LinkImageStyle {
    config: MD054Config,
}

impl MD054LinkImageStyle {
    pub fn new(autolink: bool, collapsed: bool, full: bool, inline: bool, shortcut: bool, url_inline: bool) -> Self {
        Self {
            config: MD054Config {
                autolink,
                collapsed,
                full,
                inline,
                shortcut,
                url_inline,
                preferred_style: PreferredStyles::default(),
            },
        }
    }

    pub fn from_config_struct(config: MD054Config) -> Self {
        Self { config }
    }

    /// Check if a style is allowed based on configuration
    fn is_style_allowed(&self, style: &str) -> bool {
        match style {
            "autolink" => self.config.autolink,
            "collapsed" => self.config.collapsed,
            "full" => self.config.full,
            "inline" => self.config.inline,
            "shortcut" => self.config.shortcut,
            "url-inline" => self.config.url_inline,
            _ => false,
        }
    }
}

impl Rule for MD054LinkImageStyle {
    fn native_format_policy(&self) -> Option<crate::format_proof::NativeFormatPolicy> {
        (self.config == Default::default()).then_some(crate::format_proof::NativeFormatPolicy::for_rule::<Self>(54))
    }

    fn name(&self) -> &'static str {
        "MD054"
    }

    fn description(&self) -> &'static str {
        "Link and image style should be consistent"
    }

    fn category(&self) -> RuleCategory {
        RuleCategory::Link
    }

    fn check(&self, ctx: &crate::lint_context::LintContext) -> LintResult {
        if self.should_skip(ctx) {
            return Ok(Vec::new());
        }
        let content = ctx.content;
        let mut warnings = Vec::new();

        // Compute the fix plan once and index its planned entries by source
        // byte offset. Each warning whose link/image has an entry gets a Fix
        // attached so the fix coordinator (which gates on `fix.is_some()`) and
        // LSP code actions both see this rule as fixable.
        //
        // Conversions that require a new reference definition (inline → full,
        // etc.) carry the EOF-appended ref-def as an `additional_edit` on the
        // per-warning Fix, so quick-fix paths that apply a single warning
        // produce a complete result (link rewrite + ref def) atomically.
        let plan = transform::plan(ctx, &self.config);
        let entries_by_offset: HashMap<usize, &transform::PlannedEdit> =
            plan.entries.iter().map(|e| (e.edit.range.start, e)).collect();
        // Reference insertions share the document's line ending and EOF
        // padding. Inspect those once, and only when an insertion is needed.
        let ref_appender = std::cell::LazyCell::new(|| transform::RefDefAppender::new(content));
        let build_fix = |offset: usize| -> Option<Fix> {
            let entry = entries_by_offset.get(&offset)?;
            let primary_range = entry.edit.range.clone();
            let primary_replacement = entry.edit.replacement.clone();
            match &entry.new_ref {
                None => Some(Fix::new(primary_range, primary_replacement)),
                Some(def) => {
                    let appended = ref_appender.render(def)?;
                    let eof_range = content.len()..content.len();
                    Some(Fix::with_additional_edits(
                        primary_range,
                        primary_replacement,
                        vec![Fix::new(eof_range, appended)],
                    ))
                }
            }
        };

        // Process links from pre-parsed data
        for link in ctx.links() {
            // A reference whose destination is empty (a `[r]: <>` definition, or a
            // container match whose destination was never resolved) cannot be
            // rewritten to another style without losing the reference.
            if matches!(
                link.link_type,
                LinkType::Reference | LinkType::Collapsed | LinkType::Shortcut
            ) && link.url.is_empty()
            {
                continue;
            }

            let style = match link.link_type {
                LinkType::Autolink | LinkType::Email => "autolink",
                LinkType::Inline => {
                    if link_text_matches_url(&link.text, &link.url) {
                        "url-inline"
                    } else {
                        "inline"
                    }
                }
                LinkType::Reference => "full",
                LinkType::Collapsed => "collapsed",
                LinkType::Shortcut => "shortcut",
                _ => continue,
            };

            if !self.is_style_allowed(style)
                && !transform::skip_non_prose(ctx, link.line, link.byte_offset..link.byte_end, &link.text)
            {
                warnings.push(LintWarning {
                    rule_name: Some(self.name().to_string()),
                    line: link.line,
                    column: link.start_col + 1,
                    end_line: link.end_line,
                    end_column: link.end_col + 1,
                    message: format!("Link/image style '{style}' is not allowed"),
                    severity: Severity::Warning,
                    fix: build_fix(link.byte_offset),
                });
            }
        }

        // Process images from pre-parsed data
        for image in ctx.images() {
            // A reference whose destination is empty (a `[r]: <>` definition, or a
            // container match whose destination was never resolved) cannot be
            // rewritten to another style without losing the reference.
            if matches!(
                image.link_type,
                LinkType::Reference | LinkType::Collapsed | LinkType::Shortcut
            ) && image.url.is_empty()
            {
                continue;
            }

            let style = match image.link_type {
                LinkType::Autolink | LinkType::Email => "autolink",
                LinkType::Inline => {
                    if image.alt_text == image.url {
                        "url-inline"
                    } else {
                        "inline"
                    }
                }
                LinkType::Reference => "full",
                LinkType::Collapsed => "collapsed",
                LinkType::Shortcut => "shortcut",
                _ => continue,
            };

            if !self.is_style_allowed(style)
                && !transform::skip_non_prose(ctx, image.line, image.byte_offset..image.byte_end, &image.alt_text)
            {
                warnings.push(LintWarning {
                    rule_name: Some(self.name().to_string()),
                    line: image.line,
                    column: image.start_col + 1,
                    end_line: image.end_line,
                    end_column: image.end_col + 1,
                    message: format!("Link/image style '{style}' is not allowed"),
                    severity: Severity::Warning,
                    fix: build_fix(image.byte_offset),
                });
            }
        }

        Ok(warnings)
    }

    fn fix(&self, ctx: &crate::lint_context::LintContext) -> Result<String, LintError> {
        if self.should_skip(ctx) {
            return Ok(ctx.content.to_string());
        }
        let plan = transform::plan(ctx, &self.config);
        Ok(transform::apply(ctx.content, plan))
    }

    fn fix_capability(&self) -> crate::rule::FixCapability {
        // Some (source, target) pairs are intentionally not auto-fixed —
        // see `transform::reachable`.
        crate::rule::FixCapability::ConditionallyFixable
    }

    fn should_skip(&self, ctx: &crate::lint_context::LintContext) -> bool {
        // The preferred style only selects a replacement for a disallowed style.
        let cfg = &self.config;
        let all_allowed = cfg.autolink && cfg.collapsed && cfg.full && cfg.inline && cfg.shortcut && cfg.url_inline;
        all_allowed || ctx.content.is_empty() || (!ctx.likely_has_links_or_images() && !ctx.likely_has_html())
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    crate::impl_rule_config_methods!(MD054Config);

    fn polymorphic_config_keys(&self) -> &'static [&'static str] {
        // `preferred-style` accepts either a scalar string or a list of strings.
        // The serialized default can only encode one variant, so the registry
        // replaces this entry with a polymorphic sentinel for validation while
        // the user-facing default config (`rumdl config --defaults`) keeps the
        // serialized scalar form.
        &["preferred-style"]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lint_context::LintContext;

    #[test]
    fn diagnostic_positions_match_source_spans() {
        // Every style is disallowed so the oracle covers links and images,
        // including collapsed-reference suffixes and multiline endpoints.
        let rule = MD054LinkImageStyle::new(false, false, false, false, false, false);
        let prefix = "é日本🙂e\u{301}\t".repeat(100);
        let source = format!(
            "{prefix}[标签](target) ![图](image.png) <https://example.com> <user@example.com>\n\n\
             {prefix}[ref][] ![ref][] [ref] ![ref] [full][ref] ![full][ref]\n\n\
             {prefix}[multi\n{prefix}line](target) ![multi\n{prefix}image](image.png)\n\n\
             [![nested](image.png)](target) [target](target)\n\n[ref]: target\n"
        );
        for flavor in crate::format_proof::ALL_FLAVORS {
            for newline in ["\n", "\r\n"] {
                let content = source.replace('\n', newline);
                let ctx = LintContext::new(&content, flavor, None);
                let warnings = rule.check(&ctx).unwrap();
                let spans: Vec<_> = ctx
                    .links()
                    .iter()
                    .map(|link| (link.byte_offset, link.byte_end))
                    .chain(ctx.images().iter().map(|image| (image.byte_offset, image.byte_end)))
                    .collect();
                assert_eq!(warnings.len(), 15, "{flavor:?}");
                assert_eq!(warnings.len(), spans.len());
                for (warning, (start, end)) in warnings.iter().zip(spans) {
                    // Independent source scan, without using cached positions.
                    let position = |offset| {
                        let before = &content[..offset];
                        let line = before.bytes().filter(|&b| b == b'\n').count() + 1;
                        let column = before.rsplit('\n').next().unwrap().chars().count() + 1;
                        (line, column)
                    };
                    assert_eq!((warning.line, warning.column), position(start), "{flavor:?}");
                    assert_eq!((warning.end_line, warning.end_column), position(end), "{flavor:?}");
                }
            }
        }
    }

    #[test]
    fn test_all_styles_allowed_by_default() {
        let rule = MD054LinkImageStyle::new(true, true, true, true, true, true);
        let content = "[inline](url) [ref][] [ref] <https://autolink.com> [full][ref] [url](url)\n\n[ref]: url";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        assert_eq!(result.len(), 0);
    }

    #[test]
    fn skip_only_when_every_style_is_allowed() {
        let content = "[inline](url) [ref][] [ref] <https://example.com> [full][ref] [url](url)\n\n[ref]: url";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        for mask in 0u8..64 {
            let [autolink, collapsed, full, inline, shortcut, url_inline] =
                [1, 2, 4, 8, 16, 32].map(|bit| mask & bit != 0);
            let rule = MD054LinkImageStyle::new(autolink, collapsed, full, inline, shortcut, url_inline);
            assert_eq!(rule.should_skip(&ctx), mask == 63, "allowed styles {mask:06b}");
        }
    }

    #[test]
    fn test_only_inline_allowed() {
        let rule = MD054LinkImageStyle::new(false, false, false, true, false, false);
        // [bad][] has no definition for "bad", so pulldown-cmark doesn't emit it as a link
        let content = "[allowed](url) [not][ref] <https://bad.com> [collapsed][] [shortcut]\n\n[ref]: url\n[shortcut]: url\n[collapsed]: url";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        assert_eq!(result.len(), 4, "Expected 4 warnings, got: {result:?}");
        assert!(result[0].message.contains("'full'"));
        assert!(result[1].message.contains("'autolink'"));
        assert!(result[2].message.contains("'collapsed'"));
        assert!(result[3].message.contains("'shortcut'"));
    }

    #[test]
    fn test_only_autolink_allowed() {
        let rule = MD054LinkImageStyle::new(true, false, false, false, false, false);
        let content = "<https://good.com> [bad](url) [bad][ref]\n\n[ref]: url";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        assert_eq!(result.len(), 2, "Expected 2 warnings, got: {result:?}");
        assert!(result[0].message.contains("'inline'"));
        assert!(result[1].message.contains("'full'"));
    }

    #[test]
    fn test_url_inline_detection() {
        let rule = MD054LinkImageStyle::new(false, false, false, true, false, true);
        let content = "[https://example.com](https://example.com) [text](https://example.com)";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        // First is url_inline (allowed), second is inline (allowed)
        assert_eq!(result.len(), 0);
    }

    #[test]
    fn test_url_inline_not_allowed() {
        let rule = MD054LinkImageStyle::new(false, false, false, true, false, false);
        let content = "[https://example.com](https://example.com)";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        assert_eq!(result.len(), 1);
        assert!(result[0].message.contains("'url-inline'"));
    }

    #[test]
    fn test_shortcut_vs_full_detection() {
        let rule = MD054LinkImageStyle::new(false, false, true, false, false, false);
        let content = "[shortcut] [full][ref]\n\n[shortcut]: url\n[ref]: url2";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        // Only shortcut should be flagged
        assert_eq!(result.len(), 1, "Expected 1 warning, got: {result:?}");
        assert!(result[0].message.contains("'shortcut'"));
    }

    #[test]
    fn test_collapsed_reference() {
        let rule = MD054LinkImageStyle::new(false, true, false, false, false, false);
        let content = "[collapsed][] [bad][ref]\n\n[collapsed]: url\n[ref]: url2";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        assert_eq!(result.len(), 1, "Expected 1 warning, got: {result:?}");
        assert!(result[0].message.contains("'full'"));
    }

    #[test]
    fn test_code_blocks_ignored() {
        let rule = MD054LinkImageStyle::new(false, false, false, true, false, false);
        let content = "```\n[ignored](url) <https://ignored.com>\n```\n\n[checked](url)";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        // Only the link outside code block should be checked
        assert_eq!(result.len(), 0);
    }

    #[test]
    fn test_code_spans_ignored() {
        let rule = MD054LinkImageStyle::new(false, false, false, true, false, false);
        let content = "`[ignored](url)` and `<https://ignored.com>` but [checked](url)";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        // Only the link outside code spans should be checked
        assert_eq!(result.len(), 0);
    }

    #[test]
    fn test_reference_definitions_ignored() {
        let rule = MD054LinkImageStyle::new(false, false, false, true, false, false);
        let content = "[ref]: https://example.com\n[ref2]: <https://example2.com>";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        // Reference definitions should be ignored
        assert_eq!(result.len(), 0);
    }

    #[test]
    fn test_html_comments_ignored() {
        let rule = MD054LinkImageStyle::new(false, false, false, true, false, false);
        let content = "<!-- [ignored](url) -->\n  <!-- <https://ignored.com> -->";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        assert_eq!(result.len(), 0);
    }

    #[test]
    fn test_unicode_support() {
        let rule = MD054LinkImageStyle::new(false, false, false, true, false, false);
        let content = "[cafe](https://cafe.com) [emoji](url) [korean](url) [hebrew](url)";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        // All should be detected as inline (allowed)
        assert_eq!(result.len(), 0);
    }

    #[test]
    fn test_line_positions() {
        let rule = MD054LinkImageStyle::new(false, false, false, true, false, false);
        let content = "Line 1\n\nLine 3 with <https://bad.com> here";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        assert_eq!(result.len(), 1);
        assert_eq!(result[0].line, 3);
        assert_eq!(result[0].column, 13); // Position of '<'
    }

    #[test]
    fn test_multiple_links_same_line() {
        let rule = MD054LinkImageStyle::new(false, false, false, true, false, false);
        let content = "[ok](url) but <https://good.com> and [also][bad]\n\n[bad]: url";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        assert_eq!(result.len(), 2, "Expected 2 warnings, got: {result:?}");
        assert!(result[0].message.contains("'autolink'"));
        assert!(result[1].message.contains("'full'"));
    }

    #[test]
    fn test_empty_content() {
        let rule = MD054LinkImageStyle::new(false, false, false, true, false, false);
        let content = "";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        assert_eq!(result.len(), 0);
    }

    #[test]
    fn test_no_links() {
        let rule = MD054LinkImageStyle::new(false, false, false, true, false, false);
        let content = "Just plain text without any links";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        assert_eq!(result.len(), 0);
    }

    #[test]
    fn test_fix_unreachable_target_is_noop() {
        // inline disallowed but no reachable reference style allowed (only autolink),
        // and the link's text doesn't match its url so autolink is unreachable too.
        // The fix should leave the content unchanged rather than error.
        let rule = MD054LinkImageStyle::new(true, false, false, false, false, false);
        let content = "[link](url)";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let fixed = rule.fix(&ctx).unwrap();
        assert_eq!(fixed, content);
    }

    #[test]
    fn test_priority_order() {
        let rule = MD054LinkImageStyle::new(false, false, false, true, false, false);
        // Test that [text][ref] is detected as full, not shortcut
        let content = "[text][ref] not detected as [shortcut]\n\n[ref]: url\n[shortcut]: url2";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        assert_eq!(result.len(), 2, "Expected 2 warnings, got: {result:?}");
        assert!(result[0].message.contains("'full'"));
        assert!(result[1].message.contains("'shortcut'"));
    }

    #[test]
    fn test_not_shortcut_when_followed_by_bracket() {
        let rule = MD054LinkImageStyle::new(false, false, false, true, true, false);
        // [text][ should not be detected as shortcut
        let content = "[text][ more text\n[text](url) is inline";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        // Only second line should have inline link
        assert_eq!(result.len(), 0);
    }

    #[test]
    fn test_cjk_correct_column_positions() {
        let rule = MD054LinkImageStyle::new(false, false, false, true, false, false);
        let content = "日本語テスト <https://example.com>";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        assert_eq!(result.len(), 1);
        assert!(result[0].message.contains("'autolink'"));
        // The '<' starts at byte position 19 (after 6 CJK chars * 3 bytes + 1 space)
        // which is character position 8 (1-indexed)
        assert_eq!(
            result[0].column, 8,
            "Column should be 1-indexed character position of '<'"
        );
    }

    #[test]
    fn test_code_span_detection_with_cjk_prefix() {
        let rule = MD054LinkImageStyle::new(false, false, false, true, false, false);
        // Link inside code span after CJK characters
        let content = "日本語 `[link](url)` text";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        // The link is inside a code span, so it should not be flagged
        assert_eq!(result.len(), 0, "Link inside code span should not be flagged");
    }

    #[test]
    fn test_complex_unicode_with_zwj() {
        let rule = MD054LinkImageStyle::new(false, false, false, true, false, false);
        let content = "[family](url) [cafe](https://cafe.com)";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        // Both should be detected as inline (allowed)
        assert_eq!(result.len(), 0);
    }

    #[test]
    fn test_gfm_alert_not_flagged_as_shortcut() {
        let rule = MD054LinkImageStyle::new(true, true, true, true, false, true);
        let content = "> [!NOTE]\n> This is a note.\n";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "GFM alert should not be flagged as shortcut link, got: {result:?}"
        );
    }

    #[test]
    fn test_various_alert_types_not_flagged() {
        let rule = MD054LinkImageStyle::new(true, true, true, true, false, true);
        for alert_type in ["NOTE", "TIP", "IMPORTANT", "WARNING", "CAUTION", "note", "info"] {
            let content = format!("> [!{alert_type}]\n> Content.\n");
            let ctx = LintContext::new(&content, crate::config::MarkdownFlavor::Standard, None);
            let result = rule.check(&ctx).unwrap();
            assert!(
                result.is_empty(),
                "Alert type {alert_type} should not be flagged, got: {result:?}"
            );
        }
    }

    #[test]
    fn test_shortcut_link_still_flagged_when_disallowed() {
        let rule = MD054LinkImageStyle::new(true, true, true, true, false, true);
        let content = "See [reference] for details.\n\n[reference]: https://example.com\n";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(!result.is_empty(), "Regular shortcut links should still be flagged");
    }

    #[test]
    fn test_alert_with_frontmatter_not_flagged() {
        let rule = MD054LinkImageStyle::new(true, true, true, true, false, true);
        let content = "---\ntitle: heading\n---\n\n> [!note]\n> Content for the note.\n";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "Alert in blockquote with frontmatter should not be flagged, got: {result:?}"
        );
    }

    #[test]
    fn test_alert_without_blockquote_prefix_not_flagged() {
        // Even without the `> ` prefix, [!TYPE] is alert syntax and should not be
        // treated as a shortcut reference
        let rule = MD054LinkImageStyle::new(true, true, true, true, false, true);
        let content = "[!NOTE]\nSome content\n";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "[!NOTE] without blockquote prefix should not be flagged, got: {result:?}"
        );
    }

    #[test]
    fn test_alert_custom_types_not_flagged() {
        // Obsidian and other flavors support custom callout types
        let rule = MD054LinkImageStyle::new(true, true, true, true, false, true);
        for alert_type in ["bug", "example", "quote", "abstract", "todo", "faq"] {
            let content = format!("> [!{alert_type}]\n> Content.\n");
            let ctx = LintContext::new(&content, crate::config::MarkdownFlavor::Standard, None);
            let result = rule.check(&ctx).unwrap();
            assert!(
                result.is_empty(),
                "Custom alert type {alert_type} should not be flagged, got: {result:?}"
            );
        }
    }

    // Tests for issue #488: code spans with brackets in inline link text

    #[test]
    fn test_code_span_with_brackets_in_inline_link() {
        let rule = MD054LinkImageStyle::new(true, true, true, true, false, true);
        let content = "Link to [`[myArray]`](#info).";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        // The inline link should be detected correctly, [myArray] should NOT be flagged as shortcut
        assert!(
            result.is_empty(),
            "Code span with brackets in inline link should not be flagged, got: {result:?}"
        );
    }

    #[test]
    fn test_code_span_with_array_index_in_inline_link() {
        let rule = MD054LinkImageStyle::new(true, true, true, true, false, true);
        let content = "See [`item[0]`](#info) for details.";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "Array index in code span should not be flagged, got: {result:?}"
        );
    }

    #[test]
    fn test_code_span_with_hash_brackets_in_inline_link() {
        let rule = MD054LinkImageStyle::new(true, true, true, true, false, true);
        let content = r#"See [`hash["key"]`](#info) for details."#;
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "Hash access in code span should not be flagged, got: {result:?}"
        );
    }

    #[test]
    fn test_issue_488_full_reproduction() {
        // Exact reproduction case from issue #488
        let rule = MD054LinkImageStyle::new(true, true, true, true, false, true);
        let content = "---\ntitle: heading\n---\n\nLink to information about [`[myArray]`](#information-on-myarray).\n\n## Information on `[myArray]`\n\nSome section content.\n";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "Issue #488 reproduction case should produce no warnings, got: {result:?}"
        );
    }

    #[test]
    fn test_bracket_text_without_definition_not_flagged() {
        // [text] without a matching [text]: url definition is NOT a link.
        // It should never be flagged regardless of config.
        let rule = MD054LinkImageStyle::new(true, true, true, true, false, true);
        let content = "Some [noref] text without a definition.";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "Bracket text without definition should not be flagged as a link, got: {result:?}"
        );
    }

    #[test]
    fn test_array_index_notation_not_flagged() {
        // Common bracket patterns that are not links should never be flagged
        let rule = MD054LinkImageStyle::new(true, true, true, true, false, true);
        let content = "Access `arr[0]` and use [1] or [optional] in your code.";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "Array indices and bracket text should not be flagged, got: {result:?}"
        );
    }

    #[test]
    fn test_real_shortcut_reference_still_flagged() {
        // [text] WITH a matching definition IS a shortcut link and should be flagged
        let rule = MD054LinkImageStyle::new(true, true, true, true, false, true);
        let content = "See [example] for details.\n\n[example]: https://example.com\n";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert_eq!(
            result.len(),
            1,
            "Real shortcut reference with definition should be flagged, got: {result:?}"
        );
        assert!(result[0].message.contains("'shortcut'"));
    }

    #[test]
    fn test_footnote_syntax_not_flagged_as_shortcut() {
        // [^ref] should not be flagged as a shortcut reference
        let rule = MD054LinkImageStyle::new(true, true, true, true, false, true);
        let content = "See [^1] for details.";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "Footnote syntax should not be flagged as shortcut, got: {result:?}"
        );
    }

    #[test]
    fn test_inline_link_with_code_span_detected_as_inline() {
        // When inline is disallowed, code-span-with-brackets inline link should be flagged as inline
        let rule = MD054LinkImageStyle::new(true, true, true, false, true, true);
        let content = "See [`[myArray]`](#info) for details.";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert_eq!(
            result.len(),
            1,
            "Inline link with code span should be flagged when inline is disallowed"
        );
        assert!(
            result[0].message.contains("'inline'"),
            "Should be flagged as 'inline' style, got: {}",
            result[0].message
        );
    }

    #[test]
    fn test_autolink_only_document_not_skipped() {
        // Document with only autolinks (no brackets) must still be checked
        let rule = MD054LinkImageStyle::new(false, false, false, true, false, false);
        let content = "Visit <https://example.com> for more info.";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        assert!(
            !rule.should_skip(&ctx),
            "should_skip must return false for autolink-only documents"
        );
        let result = rule.check(&ctx).unwrap();
        assert_eq!(result.len(), 1, "Autolink should be flagged when disallowed");
        assert!(result[0].message.contains("'autolink'"));
    }

    #[test]
    fn test_nested_image_in_link() {
        // [![alt](img.png)](https://example.com) — image nested inside a link
        let rule = MD054LinkImageStyle::new(false, false, false, false, false, false);
        let content = "[![alt text](img.png)](https://example.com)";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        // Both the inner image (inline) and outer link (inline) should be detected
        assert!(
            result.len() >= 2,
            "Nested image-in-link should detect both elements, got: {result:?}"
        );
    }

    #[test]
    fn test_multi_line_link() {
        let rule = MD054LinkImageStyle::new(false, false, false, false, false, false);
        let content = "[long link\ntext](url)";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert_eq!(result.len(), 1, "Multi-line inline link should be detected");
        assert!(result[0].message.contains("'inline'"));
    }

    #[test]
    fn test_link_with_title() {
        let rule = MD054LinkImageStyle::new(false, false, false, false, false, false);
        let content = r#"[text](url "title")"#;
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert_eq!(result.len(), 1, "Link with title should be detected as inline");
        assert!(result[0].message.contains("'inline'"));
    }

    #[test]
    fn test_empty_link_text() {
        let rule = MD054LinkImageStyle::new(false, false, false, false, false, false);
        let content = "[](url)";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert_eq!(result.len(), 1, "Empty link text should be detected");
        assert!(result[0].message.contains("'inline'"));
    }

    #[test]
    fn test_escaped_brackets_not_detected() {
        let rule = MD054LinkImageStyle::new(true, true, true, true, false, true);
        let content = r"\[not a link\] and also \[not this either\]";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "Escaped brackets should not be flagged, got: {result:?}"
        );
    }

    #[test]
    fn test_links_in_blockquotes() {
        let rule = MD054LinkImageStyle::new(false, false, false, false, false, false);
        let content = "> [link](url) in a blockquote";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert_eq!(result.len(), 1, "Links in blockquotes should be detected");
        assert!(result[0].message.contains("'inline'"));
    }

    #[test]
    fn test_image_detection() {
        let rule = MD054LinkImageStyle::new(false, false, false, false, false, false);
        let content = "![alt](img.png)";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert_eq!(result.len(), 1, "Inline image should be detected");
        assert!(result[0].message.contains("'inline'"));
    }
}

#[cfg(test)]
mod fix_tests {
    use super::*;
    use crate::config::MarkdownFlavor;
    use crate::lint_context::LintContext;
    use md054_config::PreferredStyle;
    use pulldown_cmark::LinkType;

    /// Resolve a link's destination to its canonical form. Pulldown-cmark stores
    /// email autolinks (`<me@x>`) with the bare email in `url`, but per
    /// CommonMark §6.5 the resolved destination is `mailto:<email>`. Round-trip
    /// equivalence checks compare *destinations*, not raw `url` strings — so we
    /// canonicalize before comparing.
    fn canonical_link_url(link_type: LinkType, url: &str) -> String {
        match link_type {
            LinkType::Email => format!("mailto:{url}"),
            _ => url.to_string(),
        }
    }

    /// Helper: build a rule that disallows `inline` and leaves the remaining
    /// reference styles allowed (mirrors the reporter's MD054 config in #587).
    fn rule_inline_disallowed() -> MD054LinkImageStyle {
        // autolink, collapsed, full, inline, shortcut, url_inline
        MD054LinkImageStyle::new(true, true, true, false, true, true)
    }

    /// Helper: build a rule that disallows reference styles, leaving inline allowed.
    fn rule_only_inline() -> MD054LinkImageStyle {
        MD054LinkImageStyle::new(false, false, false, true, false, false)
    }

    /// Helper: assert four invariants together —
    ///
    /// 1. After `fix()`, MD054 emits zero warnings on the result (round-trip clean).
    /// 2. `fix()` is idempotent (running it twice yields the same content).
    /// 3. The multiset of resolved link URLs is preserved (no silent retargeting).
    /// 4. The multiset of resolved image URLs is preserved.
    fn assert_round_trip_clean(rule: &MD054LinkImageStyle, content: &str) -> String {
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let before_link_urls: Vec<String> = ctx
            .links()
            .iter()
            .map(|l| canonical_link_url(l.link_type, &l.url))
            .filter(|u| !u.is_empty())
            .collect();
        let before_image_urls: Vec<String> = ctx
            .images()
            .iter()
            .map(|i| canonical_link_url(i.link_type, &i.url))
            .filter(|u| !u.is_empty())
            .collect();

        let fixed = rule.fix(&ctx).unwrap();

        let ctx2 = LintContext::new(&fixed, MarkdownFlavor::Standard, None);
        let warnings = rule.check(&ctx2).unwrap();
        assert!(
            warnings.is_empty(),
            "fix() left disallowed-style warnings: {warnings:?} in:\n{fixed}"
        );

        let mut after_link_urls: Vec<String> = ctx2
            .links()
            .iter()
            .map(|l| canonical_link_url(l.link_type, &l.url))
            .filter(|u| !u.is_empty())
            .collect();
        let mut after_image_urls: Vec<String> = ctx2
            .images()
            .iter()
            .map(|i| canonical_link_url(i.link_type, &i.url))
            .filter(|u| !u.is_empty())
            .collect();
        let mut before_link_urls_sorted = before_link_urls;
        let mut before_image_urls_sorted = before_image_urls;
        before_link_urls_sorted.sort();
        before_image_urls_sorted.sort();
        after_link_urls.sort();
        after_image_urls.sort();
        assert_eq!(
            before_link_urls_sorted, after_link_urls,
            "fix() changed the set of link URLs.\nbefore: {before_link_urls_sorted:?}\nafter: {after_link_urls:?}\nfixed:\n{fixed}"
        );
        assert_eq!(
            before_image_urls_sorted, after_image_urls,
            "fix() changed the set of image URLs.\nbefore: {before_image_urls_sorted:?}\nafter: {after_image_urls:?}\nfixed:\n{fixed}"
        );

        let fixed2 = rule.fix(&ctx2).unwrap();
        assert_eq!(fixed, fixed2, "fix() is not idempotent");
        fixed
    }

    // -------------------------------------------------------------------
    // inline → full
    // -------------------------------------------------------------------

    #[test]
    fn fix_inline_to_full_single_link() {
        let rule = rule_inline_disallowed();
        let content = "See the [documentation](https://example.com/docs) for details.\n";
        let fixed = assert_round_trip_clean(&rule, content);
        assert_eq!(
            fixed,
            "See the [documentation][documentation] for details.\n\n\
             [documentation]: https://example.com/docs\n"
        );
    }

    #[test]
    fn fix_inline_to_full_multiple_links_dedup_by_url() {
        let rule = rule_inline_disallowed();
        let content = "First [docs](https://example.com/x).\nAgain [docs](https://example.com/x).\n";
        let fixed = assert_round_trip_clean(&rule, content);
        // Both inline links collapse onto the same generated label.
        assert_eq!(
            fixed,
            "First [docs][docs].\nAgain [docs][docs].\n\n\
             [docs]: https://example.com/x\n"
        );
    }

    #[test]
    fn fix_inline_to_full_same_url_different_titles_keeps_both_titles() {
        // Two inline links share a URL but carry distinct titles. A single
        // shared reference definition could only encode one title — silently
        // dropping the other. The fix must produce two distinct ref defs.
        let rule = rule_inline_disallowed();
        let content = "First [a](https://example.com \"Title A\").\nLater [b](https://example.com \"Title B\").\n";
        let fixed = assert_round_trip_clean(&rule, content);
        // Both titles must survive the round-trip.
        assert!(fixed.contains(r#""Title A""#), "Title A lost in conversion: {fixed}");
        assert!(fixed.contains(r#""Title B""#), "Title B lost in conversion: {fixed}");
        // Two distinct definitions, not one.
        let def_count = fixed.matches("]: https://example.com").count();
        assert_eq!(def_count, 2, "expected two ref defs (one per title), got:\n{fixed}");
    }

    #[test]
    fn fix_inline_to_full_collision_disambiguates_with_suffix() {
        let rule = rule_inline_disallowed();
        let content = "[docs](https://a.com) and [docs](https://b.com).\n";
        let fixed = assert_round_trip_clean(&rule, content);
        // Same slug, different URL → second link gets `-2` suffix.
        assert!(fixed.contains("[docs][docs]"));
        assert!(fixed.contains("[docs][docs-2]"));
        assert!(fixed.contains("[docs]: https://a.com"));
        assert!(fixed.contains("[docs-2]: https://b.com"));
    }

    #[test]
    fn fix_inline_to_full_keeps_unresolved_links_and_images_literal() {
        let rule = rule_inline_disallowed();
        let input = "[other][Docs] and [docs](guide.md) and ![missing][DOCS-2].\n";
        let fixed = assert_round_trip_clean(&rule, input);
        assert_eq!(
            fixed,
            "[other][Docs] and [docs][docs-3] and ![missing][DOCS-2].\n\n[docs-3]: guide.md\n"
        );
    }

    #[test]
    fn fix_inline_to_full_preserves_title() {
        let rule = rule_inline_disallowed();
        let content = "See [link](https://example.com \"My Title\").\n";
        let fixed = assert_round_trip_clean(&rule, content);
        assert!(fixed.contains("[link][link]"));
        assert!(fixed.contains(r#"[link]: https://example.com "My Title""#));
    }

    #[test]
    fn fix_inline_to_full_title_with_double_quotes_uses_single_quotes() {
        let rule = rule_inline_disallowed();
        let content = "See [link](https://example.com 'has \"double\" quotes').\n";
        let fixed = assert_round_trip_clean(&rule, content);
        // Output must use a delimiter that doesn't conflict; single quotes here.
        assert!(
            fixed.contains(r#"[link]: https://example.com 'has "double" quotes'"#),
            "got:\n{fixed}"
        );
    }

    #[test]
    fn fix_inline_to_full_title_with_escaped_quote_unescapes_through_parser() {
        // CommonMark allows backslash-escaping the title delimiter so the same
        // delimiter can appear inside the title: `"has \"escaped\" quotes"`.
        // pulldown-cmark unescapes those characters before handing us the title;
        // when MD054 emits the new ref def, it must pick a delimiter that doesn't
        // conflict — here, single quotes — and not blindly reuse the literal
        // backslashes from the source span.
        let rule = rule_inline_disallowed();
        let content = "See [link](https://example.com \"has \\\"escaped\\\" quotes\").\n";
        let fixed = assert_round_trip_clean(&rule, content);
        // The unescaped title contains real " characters, so output must wrap in 'single' quotes.
        assert!(
            fixed.contains(r#"[link]: https://example.com 'has "escaped" quotes'"#),
            "expected unescaped title with single-quote delimiter, got:\n{fixed}"
        );
        // And no stray backslash-quote in the emitted definition.
        assert!(
            !fixed.contains(r#"\""#),
            "title should be unescaped, not pass through literal `\\\"`:\n{fixed}"
        );
    }

    #[test]
    fn fix_inline_to_full_image() {
        let rule = rule_inline_disallowed();
        let content = "Logo: ![Company logo](https://example.com/logo.png).\n";
        let fixed = assert_round_trip_clean(&rule, content);
        assert!(fixed.contains("![Company logo][company-logo]"));
        assert!(fixed.contains("[company-logo]: https://example.com/logo.png"));
    }

    #[test]
    fn fix_inline_to_full_unicode_text() {
        let rule = rule_inline_disallowed();
        let content = "Voir [café résumé](https://cafe.example.com).\n";
        let fixed = assert_round_trip_clean(&rule, content);
        // Slug preserves the Unicode letters (they're alphanumeric) and lowercases them.
        assert!(fixed.contains("[café résumé][café-résumé]"));
        assert!(fixed.contains("[café-résumé]: https://cafe.example.com"));
    }

    #[test]
    fn fix_inline_to_full_reuses_existing_ref_def_for_same_url() {
        let rule = rule_inline_disallowed();
        let content = "Old: [other][site]\n\
                       New: [docs](https://example.com)\n\
                       \n\
                       [site]: https://example.com\n";
        let fixed = assert_round_trip_clean(&rule, content);
        // The new conversion should reuse the existing `site` label.
        assert!(
            fixed.contains("[docs][site]"),
            "expected reuse of existing label, got:\n{fixed}"
        );
        // No duplicate definition added.
        assert_eq!(fixed.matches("https://example.com").count(), 1);
    }

    #[test]
    fn fix_inline_to_full_avoids_existing_label_collision() {
        let rule = rule_inline_disallowed();
        let content = "Old: [a][docs]\n\
                       New: [docs](https://other.com)\n\
                       \n\
                       [docs]: https://existing.com\n";
        let fixed = assert_round_trip_clean(&rule, content);
        // New link must NOT reuse [docs] (different URL); should suffix.
        assert!(fixed.contains("[docs][docs-2]"));
        assert!(fixed.contains("[docs-2]: https://other.com"));
        // Original definition unchanged.
        assert!(fixed.contains("[docs]: https://existing.com"));
    }

    #[test]
    fn fix_inline_to_full_no_trailing_newline() {
        let rule = rule_inline_disallowed();
        let content = "[docs](https://example.com)";
        let fixed = assert_round_trip_clean(&rule, content);
        assert_eq!(fixed, "[docs][docs]\n\n[docs]: https://example.com\n");
    }

    #[test]
    fn fix_inline_to_full_skips_code_blocks() {
        let rule = rule_inline_disallowed();
        let content = "Outside [a](https://x.com).\n\n```\n[fenced](https://y.com)\n```\n";
        let fixed = assert_round_trip_clean(&rule, content);
        // The fenced block content stays untouched.
        assert!(fixed.contains("[fenced](https://y.com)"));
        // Outside link converted.
        assert!(fixed.contains("[a][a]"));
    }

    #[test]
    fn fix_inline_to_full_skips_frontmatter() {
        let rule = rule_inline_disallowed();
        let content = "---\nlink: [foo](https://x.com)\n---\n\n[doc](https://y.com)\n";
        let fixed = assert_round_trip_clean(&rule, content);
        // Frontmatter content untouched.
        assert!(fixed.contains("link: [foo](https://x.com)"));
        // Link in body converted.
        assert!(fixed.contains("[doc][doc]"));
    }

    // -------------------------------------------------------------------
    // reference → inline
    // -------------------------------------------------------------------

    #[test]
    fn fix_full_to_inline() {
        let rule = rule_only_inline();
        let content = "See [docs][site].\n\n[site]: https://example.com\n";
        let fixed = assert_round_trip_clean(&rule, content);
        // Inline splice; ref def remains (MD053 cleans up unused defs separately).
        assert!(fixed.contains("[docs](https://example.com)"));
    }

    #[test]
    fn fix_collapsed_to_inline() {
        let rule = rule_only_inline();
        let content = "See [docs][].\n\n[docs]: https://example.com\n";
        let fixed = assert_round_trip_clean(&rule, content);
        assert!(fixed.contains("[docs](https://example.com)"));
    }

    #[test]
    fn fix_shortcut_to_inline() {
        let rule = rule_only_inline();
        let content = "See [docs].\n\n[docs]: https://example.com\n";
        let fixed = assert_round_trip_clean(&rule, content);
        assert!(fixed.contains("[docs](https://example.com)"));
    }

    #[test]
    fn fix_full_to_inline_preserves_title() {
        let rule = rule_only_inline();
        let content = "See [docs][site].\n\n[site]: https://example.com \"Site Title\"\n";
        let fixed = assert_round_trip_clean(&rule, content);
        assert!(
            fixed.contains(r#"[docs](https://example.com "Site Title")"#),
            "title not preserved, got:\n{fixed}"
        );
    }

    #[test]
    fn code_examples_do_not_claim_reference_labels_or_get_quick_fixes() {
        let rule = MD054LinkImageStyle::new(false, false, true, false, false, false);
        for example in [
            "$x`b$ [a](u)`",
            "$x`b$ ![a](u)`",
            "$x`b$ <https://example.com>`",
            "[a $x`b$](u`)",
            "![a $x`b$](u`)",
        ] {
            let input = format!("{example} and [a](v)\n");
            let ctx = LintContext::new(&input, MarkdownFlavor::Standard, None);
            let warnings = rule.check(&ctx).unwrap();
            assert_eq!(warnings.len(), 1, "{input}");
            let fix = warnings[0].fix.as_ref().unwrap();
            assert_eq!(&input[fix.range.clone()], "[a](v)");
            assert_eq!(fix.replacement, "[a][a]");
            assert_eq!(fix.additional_edits.len(), 1);
            assert_eq!(fix.additional_edits[0].replacement, "\n[a]: v\n");
            assert_eq!(rule.fix(&ctx).unwrap(), format!("{example} and [a][a]\n\n[a]: v\n"));
        }
    }

    #[test]
    fn reference_conversion_preserves_code_across_the_closing_bracket() {
        let rule = rule_only_inline();
        for prefix in ["", "!"] {
            let example = format!("{prefix}[a $x`b$][ref] tail`");
            let input = format!("{example}\n\n{prefix}[`code`][ref]\n\n[ref]: u\n");
            let ctx = LintContext::new(&input, MarkdownFlavor::Standard, None);
            let warnings = rule.check(&ctx).unwrap();
            assert_eq!(warnings.len(), 1, "{input}");
            assert_eq!(warnings[0].line, 3);
            let expected = format!("{example}\n\n{prefix}[`code`](u)\n\n[ref]: u\n");
            assert_eq!(rule.fix(&ctx).unwrap(), expected);
        }
    }

    #[test]
    fn fix_inline_to_full_text_with_code_span_containing_brackets() {
        // Text containing a code span with brackets used to confuse a hand-rolled
        // bracket-counter. We rely on pulldown-cmark for the parse, so the
        // conversion must round-trip cleanly.
        let rule = rule_inline_disallowed();
        let content = "See [`a[0]` index](https://example.com).\n";
        let fixed = assert_round_trip_clean(&rule, content);
        assert!(
            fixed.contains("[`a[0]` index]["),
            "code-span text not preserved, got:\n{fixed}"
        );
        assert!(
            fixed.contains("]: https://example.com"),
            "missing emitted ref def, got:\n{fixed}"
        );
    }

    #[test]
    fn fix_full_to_inline_image() {
        let rule = rule_only_inline();
        let content = "Logo: ![alt][logo].\n\n[logo]: https://x.com/img.png\n";
        let fixed = assert_round_trip_clean(&rule, content);
        assert!(fixed.contains("![alt](https://x.com/img.png)"));
    }

    // -------------------------------------------------------------------
    // Trivial reference inter-conversions
    // -------------------------------------------------------------------

    #[test]
    fn fix_collapsed_to_full() {
        // Allow only full of the reference styles.
        let rule = MD054LinkImageStyle::new(false, false, true, false, false, false);
        let content = "[docs][].\n\n[docs]: https://example.com\n";
        let fixed = assert_round_trip_clean(&rule, content);
        assert_eq!(fixed, "[docs][docs].\n\n[docs]: https://example.com\n");
    }

    #[test]
    fn fix_collapsed_to_full_with_trailing_content() {
        // Regression: pulldown-cmark's offset_iter range for a `Collapsed` link
        // covers only the `[text]` portion, not the trailing `[]`. If the span
        // end isn't extended, the auto-fix replaces just `[text]` and leaves
        // the `[]` behind, producing malformed `[docs][docs][]` output.
        let rule = MD054LinkImageStyle::new(false, false, true, false, false, false);
        let content = "See [docs][] for details.\n\n[docs]: https://example.com\n";
        let fixed = assert_round_trip_clean(&rule, content);
        assert_eq!(fixed, "See [docs][docs] for details.\n\n[docs]: https://example.com\n");
    }

    #[test]
    fn fix_shortcut_to_full() {
        let rule = MD054LinkImageStyle::new(false, false, true, false, false, false);
        let content = "See [docs].\n\n[docs]: https://example.com\n";
        let fixed = assert_round_trip_clean(&rule, content);
        assert!(fixed.contains("See [docs][docs]"));
    }

    #[test]
    fn fix_shortcut_to_collapsed() {
        let rule = MD054LinkImageStyle::new(false, true, false, false, false, false);
        let content = "See [docs].\n\n[docs]: https://example.com\n";
        let fixed = assert_round_trip_clean(&rule, content);
        assert!(fixed.contains("See [docs][]"));
    }

    // -------------------------------------------------------------------
    // autolink ↔ inline
    // -------------------------------------------------------------------

    #[test]
    fn fix_autolink_to_inline_form() {
        // Disallow autolink only; allow inline + url_inline (the default for the
        // remaining styles). An autolink's visible text is the URL, so the only
        // inline-shaped conversion is `[url](url)` — which classifies as
        // `url-inline`. Both must be allowed for a clean round-trip.
        let rule = MD054LinkImageStyle::new(false, true, true, true, true, true);
        let content = "Visit <https://example.com> today.\n";
        let fixed = assert_round_trip_clean(&rule, content);
        assert!(
            fixed.contains("[https://example.com](https://example.com)"),
            "got: {fixed:?}"
        );
    }

    #[test]
    fn fix_autolink_to_full_when_inline_styles_disallowed() {
        // Disallow autolink + inline + url-inline; the only reachable target is
        // a reference style. The rule should fall through to `full` and emit a
        // generated ref def.
        let rule = MD054LinkImageStyle::new(false, true, true, false, true, false);
        let content = "Visit <https://example.com> today.\n";
        let fixed = assert_round_trip_clean(&rule, content);
        assert!(
            fixed.contains("[https://example.com][https-example-com]"),
            "got: {fixed:?}"
        );
        assert!(fixed.contains("[https-example-com]: https://example.com"));
    }

    #[test]
    fn fix_url_inline_to_autolink() {
        // Disallow url-inline; autolink is the natural target when text==url.
        let rule = MD054LinkImageStyle::new(true, false, false, false, false, false);
        let content = "Visit [https://example.com](https://example.com).\n";
        let fixed = assert_round_trip_clean(&rule, content);
        assert!(fixed.contains("<https://example.com>"));
    }

    // -------------------------------------------------------------------
    // No-op / unreachable-target cases
    // -------------------------------------------------------------------

    #[test]
    fn fix_no_op_when_target_unreachable() {
        // Disallow inline, allow ONLY autolink. The inline link's text doesn't
        // match its URL, so autolink is unreachable. The fix is a no-op.
        let rule = MD054LinkImageStyle::new(true, false, false, false, false, false);
        let content = "See [docs](https://example.com).\n";
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let fixed = rule.fix(&ctx).unwrap();
        assert_eq!(fixed, content);
        // The warning is still produced.
        let warnings = rule.check(&ctx).unwrap();
        assert_eq!(warnings.len(), 1);
    }

    #[test]
    fn fix_preserves_allowed_links() {
        let rule = rule_inline_disallowed();
        let content = "Already [ref][r] is fine.\n\n[r]: https://example.com\n";
        let fixed = assert_round_trip_clean(&rule, content);
        assert_eq!(fixed, content);
    }

    #[test]
    fn fix_keeps_the_closing_bracket_of_a_link_wrapping_a_collapsed_image() {
        // The link's text is the whole `![alt][]`. A text read short of the
        // image's trailing `[]` drops the outer link's closing bracket from
        // the rewrite and leaves `[![alt][][alt-2]` behind, which no longer
        // parses as a link.
        let rule = rule_inline_disallowed();
        let content = "[![alt][]](target.md)\n\n[alt]: exists.png\n";
        let fixed = assert_round_trip_clean(&rule, content);
        assert_eq!(fixed, "[![alt][]][alt-2]\n\n[alt]: exists.png\n\n[alt-2]: target.md\n");
    }

    // -------------------------------------------------------------------
    // preferred_style override
    // -------------------------------------------------------------------

    #[test]
    fn fix_preferred_style_explicit_full() {
        let config = md054_config::MD054Config {
            inline: false,
            preferred_style: PreferredStyles::single(PreferredStyle::Full),
            ..Default::default()
        };
        let rule = MD054LinkImageStyle::from_config_struct(config);
        let content = "[docs](https://example.com)\n";
        let fixed = assert_round_trip_clean(&rule, content);
        assert!(fixed.contains("[docs][docs]"));
    }

    #[test]
    fn fix_inline_to_collapsed_emits_matching_ref_def() {
        // Disallow inline, prefer collapsed. Inline → collapsed must produce
        // `[anchor][]` AND emit a `[anchor]: url` definition so the resulting
        // link still resolves to the original URL.
        let config = md054_config::MD054Config {
            inline: false,
            preferred_style: PreferredStyles::single(PreferredStyle::Collapsed),
            ..Default::default()
        };
        let rule = MD054LinkImageStyle::from_config_struct(config);
        let content = "[anchor](https://example.com)\n";
        let fixed = assert_round_trip_clean(&rule, content);
        assert!(fixed.contains("[anchor][]"), "got:\n{fixed}");
        assert!(fixed.contains("[anchor]: https://example.com"), "got:\n{fixed}");
    }

    #[test]
    fn fix_collapsed_ignores_brackets_in_titles_and_destinations() {
        let rule = MD054LinkImageStyle::from_config_struct(md054_config::MD054Config {
            inline: false,
            preferred_style: PreferredStyles::single(PreferredStyle::Collapsed),
            ..Default::default()
        });
        for destination in [r#"guide.md "![icon][docs]""#, "example/![icon][docs]"] {
            let input = format!("[docs]({destination})\n");
            let fixed = assert_round_trip_clean(&rule, &input);
            assert_eq!(fixed, format!("[docs][]\n\n[docs]: {destination}\n"));
        }
    }

    #[test]
    fn fix_full_reserves_references_inside_mkdocs_containers() {
        let rule = rule_inline_disallowed();
        for prefix in [
            "!!! note\n\n    [other][docs]\n",
            "<div markdown=\"1\">\n![icon][docs]\n</div>\n",
        ] {
            let input = format!("{prefix}\n[docs](guide.md)\n");
            let ctx = LintContext::new(&input, MarkdownFlavor::MkDocs, None);
            assert_eq!(
                rule.fix(&ctx).unwrap(),
                format!("{prefix}\n[docs][docs-2]\n\n[docs-2]: guide.md\n")
            );
        }
    }

    #[test]
    fn fix_falls_back_to_full_when_an_exact_label_would_capture_an_image() {
        for style in [PreferredStyle::Shortcut, PreferredStyle::Collapsed] {
            let rule = MD054LinkImageStyle::from_config_struct(md054_config::MD054Config {
                inline: false,
                preferred_style: PreferredStyles::from_iter([style, PreferredStyle::Full]),
                ..Default::default()
            });
            let input = "![note][STRASSE] and [Straße](guide.md).\n";
            let fixed = assert_round_trip_clean(&rule, input);
            assert_eq!(
                fixed,
                "![note][STRASSE] and [Straße][straße-2].\n\n[straße-2]: guide.md\n"
            );
        }
    }

    #[test]
    fn fix_full_reserves_mdx_child_text_but_ignores_expressions() {
        let rule = rule_inline_disallowed();
        let input = "<div>\n[docs-2]\n</div>\n\nText {'[docs]'} and [docs](guide.md)\n";
        let ctx = LintContext::new(input, MarkdownFlavor::MDX, None);
        assert_eq!(ctx.links().len(), 1);
        let fixed = rule.fix(&ctx).unwrap();
        let after = LintContext::new(&fixed, MarkdownFlavor::MDX, None);
        assert_eq!(after.links().len(), 1, "{fixed}");
        assert!(fixed.contains("[docs][docs]"), "{fixed}");

        for child in ["[docs]", "\n    [docs]\n"] {
            let prefix = format!("<div>\n{child}\n</div>\n\n");
            let input = format!("{prefix}[docs](guide.md)\n");
            let ctx = LintContext::new(&input, MarkdownFlavor::MDX, None);
            let fixed = rule.fix(&ctx).unwrap();
            assert_eq!(fixed, format!("{prefix}[docs][docs-2]\n\n[docs-2]: guide.md\n"));
            assert_eq!(LintContext::new(&fixed, MarkdownFlavor::MDX, None).links().len(), 1);
        }
    }

    #[test]
    fn fix_full_ignores_fence_markers_in_mdx_modules() {
        let rule = rule_inline_disallowed();
        let input = "export const note = `\n~~~\n`;\n\n[other][docs] and [docs](guide.md)\n";
        let ctx = LintContext::new(input, MarkdownFlavor::MDX, None);
        let fixed = rule.fix(&ctx).unwrap();
        assert!(fixed.contains("[other][docs] and [docs][docs-2]"), "{fixed}");
        assert_eq!(LintContext::new(&fixed, MarkdownFlavor::MDX, None).links().len(), 1);
    }

    #[test]
    fn fix_full_respects_the_byte_limit_for_unicode_labels() {
        let rule = rule_inline_disallowed();
        let label = "é".repeat(499);
        let input = format!("[{label}a](u)\n");
        let fixed = assert_round_trip_clean(&rule, &input);
        assert_eq!(fixed, format!("[{label}a][{label}a]\n\n[{label}a]: u\n"));

        let input = format!("[{label}é](u)\n");
        let ctx = LintContext::new(&input, MarkdownFlavor::Standard, None);
        assert_eq!(rule.fix(&ctx).unwrap(), input);
        assert!(rule.check(&ctx).unwrap()[0].fix.is_none());
    }

    #[test]
    fn fix_full_keeps_suffixed_labels_readable_in_mdx() {
        let rule = rule_inline_disallowed();
        let label = "a".repeat(998);
        let input = format!("[x][{label}] and [{label}](u)\n");
        let ctx = LintContext::new(&input, MarkdownFlavor::MDX, None);
        assert_eq!(ctx.links().len(), 1);
        let fixed = rule.fix(&ctx).unwrap();
        let after = LintContext::new(&fixed, MarkdownFlavor::MDX, None);
        assert_eq!(after.links().len(), 1);
        assert_eq!(after.links()[0].url, "u");
        assert_eq!(fixed, input);
        assert!(rule.check(&ctx).unwrap()[0].fix.is_none());
    }

    #[test]
    fn fix_shortcut_reserves_labels_in_the_body_only() {
        let rule = MD054LinkImageStyle::from_config_struct(md054_config::MD054Config {
            inline: false,
            preferred_style: PreferredStyles::single(PreferredStyle::Shortcut),
            ..Default::default()
        });
        for metadata in ["---\ntags: [docs]\n---\n", "+++\n[docs]\n+++\n"] {
            let input = format!("{metadata}\nSee [docs](guide.md).\n");
            let ctx = LintContext::new(&input, MarkdownFlavor::Standard, None);
            assert_eq!(
                rule.fix(&ctx).unwrap(),
                format!("{metadata}\nSee [docs].\n\n[docs]: guide.md\n")
            );

            let input = format!("{metadata}\n[other][DOCS] and [docs](guide.md).\n");
            let ctx = LintContext::new(&input, MarkdownFlavor::Standard, None);
            let warnings = rule.check(&ctx).unwrap();
            assert_eq!(warnings.len(), 1);
            assert!(warnings[0].fix.is_none());
            assert_eq!(rule.fix(&ctx).unwrap(), input);
        }
    }

    #[test]
    fn fix_inline_to_shortcut_emits_matching_ref_def() {
        let config = md054_config::MD054Config {
            inline: false,
            preferred_style: PreferredStyles::single(PreferredStyle::Shortcut),
            ..Default::default()
        };
        let rule = MD054LinkImageStyle::from_config_struct(config);
        // Trailing period guarantees the shortcut isn't followed by `[` or `(`.
        let content = "See [anchor](https://example.com).\n";
        let fixed = assert_round_trip_clean(&rule, content);
        assert!(fixed.contains("[anchor]"), "got:\n{fixed}");
        assert!(!fixed.contains("[anchor]("), "shortcut form, not inline: {fixed}");
        assert!(fixed.contains("[anchor]: https://example.com"), "got:\n{fixed}");
    }

    #[test]
    fn fix_inline_to_collapsed_skips_empty_text() {
        // `[](url)` has no text — collapsed/shortcut emission would produce
        // `[][]` / `[]`, which CommonMark cannot parse as a link. The fix must
        // back off and leave the inline form intact.
        let config = md054_config::MD054Config {
            inline: false,
            preferred_style: PreferredStyles::single(PreferredStyle::Collapsed),
            ..Default::default()
        };
        let rule = MD054LinkImageStyle::from_config_struct(config);
        let content = "[](https://example.com)\n";
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let fixed = rule.fix(&ctx).unwrap();
        assert_eq!(fixed, content, "empty text must not collapse: {fixed}");
    }

    #[test]
    fn fix_inline_to_shortcut_skips_empty_text() {
        let config = md054_config::MD054Config {
            inline: false,
            preferred_style: PreferredStyles::single(PreferredStyle::Shortcut),
            ..Default::default()
        };
        let rule = MD054LinkImageStyle::from_config_struct(config);
        let content = "See [](https://example.com).\n";
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let fixed = rule.fix(&ctx).unwrap();
        assert_eq!(fixed, content);
    }

    #[test]
    fn fix_inline_to_collapsed_skips_text_with_brackets() {
        // Text containing literal `[` / `]` cannot be spliced into a label
        // without escaping; emit nothing rather than produce a broken link.
        let config = md054_config::MD054Config {
            inline: false,
            preferred_style: PreferredStyles::single(PreferredStyle::Collapsed),
            ..Default::default()
        };
        let rule = MD054LinkImageStyle::from_config_struct(config);
        let content = "See [`a[0]` index](https://example.com).\n";
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let fixed = rule.fix(&ctx).unwrap();
        assert_eq!(fixed, content, "text containing `[` / `]` must not collapse: {fixed}");
    }

    #[test]
    fn fix_inline_to_full_url_with_space_uses_angle_brackets_in_def() {
        // A URL containing a space must be carried in the angle-bracket
        // destination form on both sides of the conversion. The source already
        // uses `<...>`; the appended ref def must do the same so the resulting
        // `[label]: <url with space>` line round-trips through CommonMark.
        let rule = rule_inline_disallowed();
        let content = "See [docs](<./has space.md>).\n";
        let fixed = assert_round_trip_clean(&rule, content);
        assert!(
            fixed.contains("[docs]: <./has space.md>"),
            "ref def must wrap URL in angle brackets: {fixed}"
        );
    }

    #[test]
    fn fix_inline_to_full_url_with_unbalanced_paren_uses_angle_brackets_in_def() {
        // Unbalanced parens can't appear in the bare ref-def destination
        // either — the appended `[label]: url` must use angle-bracket form.
        let rule = rule_inline_disallowed();
        let content = "See [docs](<https://example.com/a)b>).\n";
        let fixed = assert_round_trip_clean(&rule, content);
        assert!(
            fixed.contains("[docs]: <https://example.com/a)b>"),
            "ref def must wrap unbalanced-paren URL in angle brackets: {fixed}"
        );
    }

    #[test]
    fn fix_full_to_inline_preserves_backslash_unescaped_title() {
        // pulldown-cmark unescapes `\"` → `"` inside titles. The fix must use
        // pulldown-cmark's resolved title (not the regex-captured raw form),
        // and re-quote it appropriately when emitting the inline destination.
        let rule = rule_only_inline();
        let content = "See [docs][d].\n\n[d]: https://example.com \"He said \\\"hi\\\"\"\n";
        let fixed = assert_round_trip_clean(&rule, content);
        // Pulldown-cmark gives us the title `He said "hi"` (unescaped).
        // The serializer chooses parentheses since `\"` appears, but either way
        // the round-trip must reproduce the same logical title without losing
        // backslashes or quotes.
        assert!(fixed.contains("https://example.com"), "URL must round-trip: {fixed}");
        assert!(
            fixed.contains(r#"\"hi\""#) || fixed.contains(r#"He said "hi""#),
            "title must round-trip with quotes preserved: {fixed}"
        );
    }

    #[test]
    fn fix_full_to_inline_url_with_close_paren_uses_angle_brackets() {
        // Existing ref def points to a URL containing `)`. Splicing it into
        // an inline `[t](url)` destination would terminate the destination
        // early. The fix must use the angle-bracket form `<url)>`.
        let rule = rule_only_inline();
        let content = "See [t][r].\n\n[r]: <https://example.com/a)b>\n";
        let fixed = assert_round_trip_clean(&rule, content);
        assert!(
            fixed.contains("[t](<https://example.com/a)b>)"),
            "inline form must use angle brackets for `)` URLs: {fixed}"
        );
    }

    #[test]
    fn fix_inline_to_collapsed_skips_when_label_collides_with_different_url() {
        // Existing ref def for `anchor` points to a DIFFERENT URL. Converting
        // `[anchor](other.com)` to collapsed would produce a broken/wrong link
        // (CommonMark would resolve `[anchor][]` to the existing def). The fix
        // must back off rather than silently change the link target.
        let config = md054_config::MD054Config {
            inline: false,
            preferred_style: PreferredStyles::single(PreferredStyle::Collapsed),
            ..Default::default()
        };
        let rule = MD054LinkImageStyle::from_config_struct(config);
        let content = "[other][anchor]\n[anchor](https://other.com)\n\n[anchor]: https://existing.com\n";
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let fixed = rule.fix(&ctx).unwrap();
        // Inline link is left alone (no safe conversion); the warning persists.
        assert!(fixed.contains("[anchor](https://other.com)"), "got:\n{fixed}");
        // The original `[anchor]` definition is unchanged.
        assert!(fixed.contains("[anchor]: https://existing.com"));
    }

    #[test]
    fn fix_preferred_style_list_picks_first_reachable() {
        // List `[autolink, full]`: an autolinkable URL must convert to autolink
        // because it appears first AND is reachable.
        let config = md054_config::MD054Config {
            url_inline: false,
            preferred_style: PreferredStyles::from_iter([PreferredStyle::Autolink, PreferredStyle::Full]),
            ..Default::default()
        };
        let rule = MD054LinkImageStyle::from_config_struct(config);
        let content = "[https://example.com](https://example.com)\n";
        let fixed = assert_round_trip_clean(&rule, content);
        assert!(
            fixed.contains("<https://example.com>"),
            "expected autolink form, got:\n{fixed}"
        );
    }

    #[test]
    fn fix_writes_autolinks_only_for_schemes_the_flavor_links() {
        // Python-Markdown links http, https, ftp and ftps in `<...>` in any case,
        // kramdown only their lowercase forms, and Pandoc its registered schemes
        // in any case, ftps not among them, each with the text the inline link
        // shows.
        let config = md054_config::MD054Config {
            url_inline: false,
            preferred_style: PreferredStyles::from_iter([PreferredStyle::Autolink, PreferredStyle::Collapsed]),
            ..Default::default()
        };
        let rule = MD054LinkImageStyle::from_config_struct(config);
        let fix = |content: &str, flavor| rule.fix(&LintContext::new(content, flavor, None)).unwrap();
        let (mkdocs, kramdown, pandoc, quarto) = (
            MarkdownFlavor::MkDocs,
            MarkdownFlavor::Kramdown,
            MarkdownFlavor::Pandoc,
            MarkdownFlavor::Quarto,
        );
        let all = [mkdocs, kramdown, pandoc, quarto];
        let cases: &[(&str, &[MarkdownFlavor])] = &[
            ("http://x.org", &all),
            ("https://x.org/a?b", &all),
            ("ftp://x.org", &all),
            ("HTTP://x.org", &[mkdocs, pandoc, quarto]),
            ("Https://x.org", &[mkdocs, pandoc, quarto]),
            ("FTP://x.org", &[mkdocs, pandoc, quarto]),
            ("ftps://x.org", &[mkdocs, kramdown]),
            ("FTPS://x.org", &[mkdocs]),
            ("tel:123", &[pandoc, quarto]),
            ("mailto:me@example.com", &[pandoc, quarto]),
            ("SSH://x.org", &[pandoc, quarto]),
            ("urn:isbn:1", &[pandoc, quarto]),
            ("a+b://x", &[]),
            ("vscode://x", &[]),
        ];
        for &(url, linking) in cases {
            let content = format!("[{url}]({url})\n");
            for flavor in all {
                let expected = if linking.contains(&flavor) {
                    format!("<{url}>\n")
                } else {
                    format!("[{url}][]\n\n[{url}]: {url}\n")
                };
                assert_eq!(fix(&content, flavor), expected, "{url} {flavor:?}");
            }
            assert_eq!(fix(&content, MarkdownFlavor::Standard), format!("<{url}>\n"));
        }
    }

    #[test]
    fn fix_withheld_definition_leaves_the_existing_one_reusable() {
        // In MkDocs a new definition whose title needs escapes is withheld, but
        // the existing definition for the same destination stays reusable.
        let config = md054_config::MD054Config {
            inline: false,
            preferred_style: PreferredStyles::from_iter([PreferredStyle::Collapsed, PreferredStyle::Full]),
            ..Default::default()
        };
        let rule = MD054LinkImageStyle::from_config_struct(config);
        let content = "[x](/url \"A & B\")\n\n[u]: /url \"A & B\"\n";
        let got = rule
            .fix(&LintContext::new(content, MarkdownFlavor::MkDocs, None))
            .unwrap();
        assert_eq!(got, "[x][u]\n\n[u]: /url \"A & B\"\n");
    }

    #[test]
    fn fix_given_up_keeps_the_labels_earlier_links_took() {
        // The middle link's collapsed form would need a definition labeled `a  b`,
        // which MkDocs does not write; giving it up must not free the `a b` the
        // first link took, or the last link takes it for another destination. A
        // later pass collapses the middle link onto the definition written here.
        let config = md054_config::MD054Config {
            inline: false,
            preferred_style: PreferredStyles::single(PreferredStyle::Collapsed),
            ..Default::default()
        };
        let rule = MD054LinkImageStyle::from_config_struct(config);
        let content = "[a b](/one) and [a  b](/one) and [a b](/two)\n";
        let got = rule
            .fix(&LintContext::new(content, MarkdownFlavor::MkDocs, None))
            .unwrap();
        assert_eq!(got, "[a b][] and [a  b](/one) and [a b](/two)\n\n[a b]: /one\n");
    }

    #[test]
    fn fix_preferred_style_list_falls_back_to_next_when_first_unreachable() {
        // List `[autolink, full]`: URL is not autolinkable (relative), so the
        // first entry isn't reachable. Must fall back to the second (`full`).
        let config = md054_config::MD054Config {
            inline: false,
            preferred_style: PreferredStyles::from_iter([PreferredStyle::Autolink, PreferredStyle::Full]),
            ..Default::default()
        };
        let rule = MD054LinkImageStyle::from_config_struct(config);
        let content = "[docs](./guide.md)\n";
        let fixed = assert_round_trip_clean(&rule, content);
        assert!(
            fixed.contains("[docs][docs]"),
            "expected fallback to full, got:\n{fixed}"
        );
        assert!(
            fixed.contains("[docs]: ./guide.md"),
            "expected matching ref def, got:\n{fixed}"
        );
    }

    #[test]
    fn fix_preferred_style_auto_in_list_acts_as_wildcard_fallback() {
        // `[autolink, auto]` for a non-autolinkable URL must fall through to
        // the source-aware Auto candidates (which for an inline source defaults
        // to `full`).
        let config = md054_config::MD054Config {
            inline: false,
            preferred_style: PreferredStyles::from_iter([PreferredStyle::Autolink, PreferredStyle::Auto]),
            ..Default::default()
        };
        let rule = MD054LinkImageStyle::from_config_struct(config);
        let content = "[docs](./guide.md)\n";
        let fixed = assert_round_trip_clean(&rule, content);
        assert!(
            fixed.contains("[docs][docs]"),
            "Auto fallback should pick full for inline-disallowed config, got:\n{fixed}"
        );
    }

    #[test]
    fn fix_default_auto_prefers_autolink_for_url_inline_source() {
        // Source: `[url](url)` (url-inline). Disallow url-inline; default Auto.
        // Autolink must win over Full because `<url>` is the tightest form when
        // text equals the URL and the URL is autolinkable.
        let rule = MD054LinkImageStyle::new(true, true, true, true, true, false);
        let content = "[https://example.com](https://example.com)\n";
        let fixed = assert_round_trip_clean(&rule, content);
        assert!(
            fixed.contains("<https://example.com>"),
            "expected autolink, got:\n{fixed}"
        );
        assert!(
            !fixed.contains("[https://example.com]["),
            "should not produce reference form when autolink is reachable, got:\n{fixed}"
        );
    }

    #[test]
    fn fix_default_auto_falls_back_when_autolink_disallowed() {
        // Same shape as above but with autolink disallowed: must skip autolink
        // and pick the next Auto candidate (`full`).
        let rule = MD054LinkImageStyle::new(false, true, true, true, true, false);
        let content = "[https://example.com](https://example.com)\n";
        let fixed = assert_round_trip_clean(&rule, content);
        assert!(
            fixed.contains("[https://example.com][https-example-com]"),
            "expected full form, got:\n{fixed}"
        );
        assert!(
            fixed.contains("[https-example-com]: https://example.com"),
            "missing ref def, got:\n{fixed}"
        );
    }

    #[test]
    fn fix_preferred_style_explicit_no_match_skips_fix() {
        // Single-entry list pinning a target that's neither allowed nor reachable
        // must produce no fix (warning persists, content unchanged).
        let config = md054_config::MD054Config {
            inline: false,
            // Pinning `Inline` for an Inline source — same style; not reachable.
            preferred_style: PreferredStyles::single(PreferredStyle::Inline),
            ..Default::default()
        };
        let rule = MD054LinkImageStyle::from_config_struct(config);
        let content = "[docs](./guide.md)\n";
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let fixed = rule.fix(&ctx).unwrap();
        assert_eq!(fixed, content, "expected no-op fix, got:\n{fixed}");
    }

    // -------------------------------------------------------------------
    // Mixed / interaction scenarios
    // -------------------------------------------------------------------

    #[test]
    fn fix_mixes_inline_and_image_in_same_doc() {
        let rule = rule_inline_disallowed();
        let content = "Text [link](https://example.com) and ![pic](https://example.com/p.png).\n";
        let fixed = assert_round_trip_clean(&rule, content);
        assert!(fixed.contains("[link][link]"));
        assert!(fixed.contains("![pic][pic]"));
        assert!(fixed.contains("[link]: https://example.com"));
        assert!(fixed.contains("[pic]: https://example.com/p.png"));
    }

    #[test]
    fn fix_appends_one_blank_line_separator() {
        let rule = rule_inline_disallowed();
        let content = "Plain prose.\n\n[link](https://x.com)\n";
        let fixed = assert_round_trip_clean(&rule, content);
        // Exactly one blank line between body and ref-def block.
        assert!(fixed.ends_with("\n[link]: https://x.com\n"));
        assert!(!fixed.contains("\n\n\n[link]"));
    }

    // -------------------------------------------------------------------
    // Overlapping edits / nested constructs
    // -------------------------------------------------------------------

    #[test]
    fn fix_nested_image_in_link_does_not_panic_or_corrupt() {
        // `[![alt](img.png)](https://x)` is an inline link whose text is itself
        // an inline image. The two spans overlap (the image lives entirely
        // inside the link span). With `inline = false`, both are flagged and
        // both produce candidate edits. Applying both edits to the same byte
        // range would corrupt the document — the planner must drop overlapping
        // edits.
        let rule = rule_inline_disallowed();
        let content = "See [![alt](img.png)](https://x.com).\n";
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        // Must not panic, even though both candidate edits overlap.
        let fixed = rule.fix(&ctx).unwrap();
        // Both candidate edits got dropped, so the doc is unchanged and the
        // warnings persist for the user to resolve manually.
        assert_eq!(fixed, content);
        let warnings = rule.check(&ctx).unwrap();
        assert_eq!(warnings.len(), 2, "both nested constructs should still warn");
    }

    // -------------------------------------------------------------------
    // Email autolinks (CommonMark §6.5: bare email resolves to mailto:URL)
    // -------------------------------------------------------------------

    #[test]
    fn fix_email_autolink_to_inline_preserves_mailto_prefix() {
        // `<me@example.com>` is an email autolink. Per CommonMark §6.5 it
        // resolves to destination `mailto:me@example.com` while displaying the
        // bare email. Converting to any non-autolink form must preserve that
        // resolved destination — losing the `mailto:` prefix would silently
        // retarget the link to a relative path.
        let rule = MD054LinkImageStyle::new(false, true, true, true, true, true);
        let content = "Reach <me@example.com> for support.\n";
        let fixed = assert_round_trip_clean(&rule, content);
        assert!(
            fixed.contains("[me@example.com](mailto:me@example.com)"),
            "expected mailto: prefix on resolved destination, got:\n{fixed}"
        );
    }

    #[test]
    fn fix_email_autolink_to_full_preserves_mailto_in_ref_def() {
        // Same invariant as the inline conversion, but routed through `full`
        // when inline is disallowed: the generated ref-def URL must be
        // `mailto:me@example.com`, not the bare email.
        let rule = MD054LinkImageStyle::new(false, true, true, false, true, false);
        let content = "Reach <me@example.com> for support.\n";
        let fixed = assert_round_trip_clean(&rule, content);
        assert!(
            fixed.contains("]: mailto:me@example.com"),
            "ref def should carry the mailto: prefix, got:\n{fixed}"
        );
    }

    #[test]
    fn fix_rejects_bare_email_as_autolink_target() {
        // A `url-inline` link whose URL is a bare email must NOT be rewritten
        // to `<bare-email>`: that wraps the bare email in autolink syntax,
        // which the parser then resolves to `mailto:bare-email` — silently
        // changing the destination. The fix must fall through to a non-autolink
        // target instead.
        let config = md054_config::MD054Config {
            url_inline: false,
            preferred_style: PreferredStyles::from_iter([PreferredStyle::Autolink, PreferredStyle::Auto]),
            ..Default::default()
        };
        let rule = MD054LinkImageStyle::from_config_struct(config);
        let content = "[me@example.com](me@example.com)\n";
        let fixed = assert_round_trip_clean(&rule, content);
        assert!(
            !fixed.contains("<me@example.com>"),
            "bare-email autolink target would silently retarget to mailto:, got:\n{fixed}"
        );
    }

    // -------------------------------------------------------------------
    // Autolink target rejected when title would be lost
    // -------------------------------------------------------------------

    // -------------------------------------------------------------------
    // Generated ref defs round-trip through rumdl's own ref-def parser
    // -------------------------------------------------------------------

    #[test]
    fn fix_generated_ref_def_with_both_quote_types_round_trips_to_ctx() {
        // A title containing both `"` and `'` forces format_title onto the
        // paren-form CommonMark §4.7 delimiter. The generated ref def must
        // re-parse through rumdl's `parse_reference_defs` so downstream rules
        // (MD053 unused refs, MD057 link validity) still see the definition
        // — otherwise the URL silently disappears from `ctx.reference_definitions()`.
        let rule = rule_inline_disallowed();
        let content = "See [docs](https://example.com/x \"and 'both' quotes\") today.\n";
        let fixed = assert_round_trip_clean(&rule, content);
        // Confirm the fixer chose the paren form (the only valid CommonMark
        // delimiter when both quote types appear in the title).
        assert!(
            fixed.contains("(and 'both' quotes)") || fixed.contains("\"and 'both' quotes\""),
            "title should round-trip through some valid delimiter, got:\n{fixed}"
        );
        // The crucial invariant: the generated ref def is visible to rumdl's
        // own parser. `assert_round_trip_clean` already checks the URL set
        // round-trips, but let's also pin the title down explicitly.
        let ctx = LintContext::new(&fixed, MarkdownFlavor::Standard, None);
        let def = ctx
            .reference_definitions()
            .iter()
            .find(|d| d.url == "https://example.com/x")
            .expect("generated ref def must round-trip through parse_reference_defs");
        assert_eq!(
            def.title.as_deref(),
            Some("and 'both' quotes"),
            "title content must survive the round-trip"
        );
    }

    // -------------------------------------------------------------------
    // Generated ref-def block matches the document's line-ending style
    // -------------------------------------------------------------------

    #[test]
    fn fix_appends_generated_refs_with_crlf_when_source_is_crlf() {
        // A CRLF document must come back with CRLF endings — including the
        // separator and the per-ref lines we append. Otherwise `--fix` would
        // produce sequences like `\r\n\n[ref]: ...`, which `git diff` (and
        // any line-ending-strict tooling) flags as whole-file churn even
        // when only one link was rewritten.
        let rule = rule_inline_disallowed();
        let content = "See [docs](https://example.com/x).\r\n";
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let warnings = rule.check(&ctx).expect("check must succeed");
        assert!(!warnings.is_empty(), "expected at least one warning");
        let fixed = rule.fix(&ctx).expect("fix must succeed");
        assert!(
            fixed.contains("\r\n"),
            "fixed output must preserve CRLF, got:\n{fixed:?}"
        );
        assert!(
            !fixed.lines().any(|l| l.ends_with('\r')) || !fixed.contains("\n\n"),
            "no line should end with stray \\r and there should be no naked LF blanks; got:\n{fixed:?}"
        );
        // The fixed buffer must not contain a naked LF (i.e. `\n` not preceded
        // by `\r`) anywhere — that would be the mixed-ending bug.
        let bytes = fixed.as_bytes();
        for (i, &b) in bytes.iter().enumerate() {
            if b == b'\n' {
                assert!(
                    i > 0 && bytes[i - 1] == b'\r',
                    "found naked LF at byte {i} in CRLF document, full output:\n{fixed:?}"
                );
            }
        }
    }

    #[test]
    fn fix_appends_generated_refs_with_lf_when_source_is_lf() {
        // Mirror of the CRLF test: an LF-only document must stay LF-only.
        let rule = rule_inline_disallowed();
        let content = "See [docs](https://example.com/x).\n";
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let fixed = rule.fix(&ctx).expect("fix must succeed");
        assert!(
            !fixed.contains('\r'),
            "LF document must not gain any CR characters, got:\n{fixed:?}"
        );
    }

    // -------------------------------------------------------------------
    // Shortcut target rejected when follower would reparse the link
    // -------------------------------------------------------------------

    #[test]
    fn fix_rejects_shortcut_target_when_followed_by_paren() {
        // `[docs](url)(suffix)` is a disallowed inline link followed by literal
        // `(suffix)`. Naively rewriting the link to shortcut form yields
        // `[docs](suffix)`, which CommonMark reparses as an inline link with
        // destination `suffix` — silently retargeting to the wrong URL.
        // The planner must reject Shortcut for this source.
        let config = md054_config::MD054Config {
            inline: false,
            preferred_style: PreferredStyles::single(PreferredStyle::Shortcut),
            ..Default::default()
        };
        let rule = MD054LinkImageStyle::from_config_struct(config);
        let content = "[docs](https://example.com/x)(suffix)\n";
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let fixed = rule.fix(&ctx).unwrap();
        // Shortcut target is unreachable; with no other allowed style chosen
        // explicitly, the fix is a no-op.
        assert_eq!(fixed, content, "shortcut target was unsafe; fix should be a no-op");
    }

    #[test]
    fn fix_rejects_shortcut_target_when_followed_by_bracket() {
        // `[docs](url)[next]` rewritten to `[docs][next]` would parse as a
        // full reference link with label `next` — completely different
        // semantics. Reject Shortcut for this case.
        let config = md054_config::MD054Config {
            inline: false,
            preferred_style: PreferredStyles::single(PreferredStyle::Shortcut),
            ..Default::default()
        };
        let rule = MD054LinkImageStyle::from_config_struct(config);
        let content = "[docs](https://example.com/x)[next]\n\n[next]: https://example.com/n\n";
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let fixed = rule.fix(&ctx).unwrap();
        assert_eq!(fixed, content, "shortcut target was unsafe; fix should be a no-op");
    }

    #[test]
    fn fix_allows_shortcut_target_when_follower_is_safe() {
        // Sanity: when the follower is plain text (period, space, EOL), the
        // shortcut conversion is safe and proceeds normally. This guards
        // against an over-eager rejection that would block all shortcut fixes.
        let config = md054_config::MD054Config {
            inline: false,
            preferred_style: PreferredStyles::single(PreferredStyle::Shortcut),
            ..Default::default()
        };
        let rule = MD054LinkImageStyle::from_config_struct(config);
        let content = "See [docs](https://example.com/x). Also nice.\n";
        let fixed = assert_round_trip_clean(&rule, content);
        assert!(fixed.contains("[docs]"), "expected shortcut form, got:\n{fixed}");
        assert!(fixed.contains("[docs]: https://example.com/x"));
    }

    #[test]
    fn fix_writes_no_reference_a_neighbouring_bracket_joins() {
        // A `]` before a reference form makes its first label the label of the
        // reference before it, and a `[` after a shortcut supplies its label.
        // MkDocs and kramdown also read the two brackets across whitespace and
        // one line break, inside a container too; the other flavors do not.
        use MarkdownFlavor::{Kramdown, MkDocs, Standard};
        let fix = |flavor, preferred: &[PreferredStyle], full: bool, content: &str| {
            let config = md054_config::MD054Config {
                inline: false,
                full,
                preferred_style: preferred.iter().copied().collect(),
                ..Default::default()
            };
            let rule = MD054LinkImageStyle::from_config_struct(config);
            rule.fix(&LintContext::new(content, flavor, None)).unwrap()
        };
        let shortcut = [PreferredStyle::Shortcut];
        let after = "x [a](/one) [b] y\n\n[b]: /two\n";
        let unchanged = [
            (MkDocs, &shortcut[..], true, after),
            (Kramdown, &shortcut, true, after),
            (Kramdown, &shortcut, true, "x [a](/one)\t[b] y\n\n[b]: /two\n"),
            (MkDocs, &shortcut, true, "x [a](/one)\n[b] y\n\n[b]: /two\n"),
            (MkDocs, &shortcut, true, "> x [a](/one)\n> [b] y\n\n[b]: /two\n"),
            // Python's `\s` matches a non-breaking space too.
            (MkDocs, &shortcut, true, "x [a](/one)\u{a0}[b] y\n\n[b]: /two\n"),
            (MkDocs, &shortcut, true, "x [b]\u{a0}[a](/one) y\n\n[b]: /two\n"),
            (Standard, &shortcut, true, "x [x][a](/one) y\n"),
            (MkDocs, &shortcut, true, "x [x] [a](/one) y\n"),
            (Kramdown, &shortcut, true, "x [x]\n[a](/one) y\n"),
            (Standard, &[PreferredStyle::Collapsed], true, "x [x][a](/one) y\n"),
            (
                MkDocs,
                &[PreferredStyle::Inline, PreferredStyle::Shortcut],
                false,
                "[a][a] [b]\n\n[a]: /one\n[a]: /one\n[b]: /two\n",
            ),
            (
                Kramdown,
                &[PreferredStyle::Inline, PreferredStyle::Shortcut],
                false,
                "[a][a] [b]\n\n[a]: /one\n[a]: /one\n[b]: /two\n",
            ),
        ];
        for (flavor, preferred, full, content) in unchanged {
            assert_eq!(
                fix(flavor, preferred, full, content),
                content,
                "{flavor:?}: {content:?}"
            );
        }
        let rewritten = [
            (Standard, after, "x [a] [b] y\n\n[b]: /two\n\n[a]: /one\n"),
            (Standard, "x [x] [a](/one) y\n", "x [x] [a] y\n\n[a]: /one\n"),
            (MkDocs, "x [x]\n\n[a](/one) y\n", "x [x]\n\n[a] y\n\n[a]: /one\n"),
            (
                MkDocs,
                "x [a](/one)\n\n[b] y\n\n[b]: /two\n",
                "x [a]\n\n[b] y\n\n[b]: /two\n\n[a]: /one\n",
            ),
            (Kramdown, "x [x] ![a](/one) y\n", "x [x] ![a] y\n\n[a]: /one\n"),
            // Ruby's `\s` does not match a non-breaking space.
            (
                Kramdown,
                "x [a](/one)\u{a0}[b] y\n\n[b]: /two\n",
                "x [a]\u{a0}[b] y\n\n[b]: /two\n\n[a]: /one\n",
            ),
            (
                Kramdown,
                "x [b]\u{a0}[a](/one) y\n\n[b]: /two\n",
                "x [b]\u{a0}[a] y\n\n[b]: /two\n\n[a]: /one\n",
            ),
        ];
        for (flavor, content, expected) in rewritten {
            assert_eq!(
                fix(flavor, &shortcut, true, content),
                expected,
                "{flavor:?}: {content:?}"
            );
        }
        // A bracket that closed a full or collapsed reference takes no other label.
        let full = [PreferredStyle::Full];
        for (content, expected) in [
            (
                "[first][f][a](/one)\n\n[f]: /f\n",
                "[first][f][a][a]\n\n[f]: /f\n\n[a]: /one\n",
            ),
            ("[f][][a](/one)\n\n[f]: /f\n", "[f][][a][a]\n\n[f]: /f\n\n[a]: /one\n"),
            (
                "![first][f][a](/one)\n\n[f]: /f\n",
                "![first][f][a][a]\n\n[f]: /f\n\n[a]: /one\n",
            ),
        ] {
            assert_eq!(fix(Standard, &full, true, content), expected, "{content:?}");
        }
        // One that closed a shortcut reference, or a label with no definition, does.
        for content in ["[f][a](/one)\n\n[f]: /f\n", "[first][g][a](/one)\n"] {
            assert_eq!(fix(Standard, &full, true, content), content, "{content:?}");
        }
        // kramdown keeps a definition in an HTML element raw, so `[first][f]` is
        // text there and its `[f]` would take the next label.
        let content = "[first][f][a](/one)\n\n<div>\n\n[f]: /f\n\n</div>\n";
        assert_eq!(fix(Kramdown, &full, true, content), content);
        // The bracket an autolink's reference form opens with joins too.
        let rule = MD054LinkImageStyle::from_config_struct(md054_config::MD054Config {
            autolink: false,
            preferred_style: PreferredStyles::single(PreferredStyle::Full),
            ..Default::default()
        });
        let content = "[x]<https://example.com>\n\n[https://example.com]: /other\n";
        assert_eq!(rule.fix(&LintContext::new(content, Standard, None)).unwrap(), content);
        // An inline link carries its own destination, whatever bracket precedes it.
        let rule = MD054LinkImageStyle::from_config_struct(md054_config::MD054Config {
            full: false,
            preferred_style: PreferredStyles::single(PreferredStyle::Inline),
            ..Default::default()
        });
        let content = "x [x][a][l] y\n\n[l]: /u\n";
        assert_eq!(
            rule.fix(&LintContext::new(content, Standard, None)).unwrap(),
            "x [x][a](/u) y\n\n[l]: /u\n"
        );
    }

    // -------------------------------------------------------------------
    // Fix metadata is reachable through FixCoordinator
    // -------------------------------------------------------------------

    #[test]
    fn check_attaches_fix_for_self_contained_rewrites() {
        // For rewrites where the per-warning Fix carries the entire change
        // (no paired ref-def needed), check() must attach the Fix so editor
        // quick-fix paths (which apply only `warning.fix.range/replacement`)
        // produce a correct result. autolink → url-inline is fully encoded
        // in a single span replacement.
        let rule = MD054LinkImageStyle::new(false, true, true, true, true, true);
        let content = "See <https://example.com>.\n";
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let warnings = rule.check(&ctx).unwrap();
        assert_eq!(warnings.len(), 1, "should warn about the autolink");
        let fix = warnings[0]
            .fix
            .as_ref()
            .expect("self-contained rewrite must carry a Fix so quick-fix paths can apply it");
        assert_eq!(&content[fix.range.clone()], "<https://example.com>");
        assert_eq!(fix.replacement, "[https://example.com](https://example.com)");
    }

    #[test]
    fn check_carries_atomic_fix_when_rewrite_requires_new_ref_def() {
        // inline → collapsed/full/shortcut requires appending `[label]: url`
        // at end-of-file. The per-warning Fix carries the in-place rewrite
        // as its primary edit and the EOF ref-def insertion as an
        // additional_edit, so quick-fix paths that apply a single warning
        // produce a complete, parseable result without relying on a follow-up
        // fix-all pass to materialize the definition.
        let rule = rule_inline_disallowed();
        let content = "See [docs](https://example.com).\n";
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let warnings = rule.check(&ctx).unwrap();
        assert_eq!(warnings.len(), 1, "should warn about the inline link");
        let fix = warnings[0]
            .fix
            .as_ref()
            .expect("ref-emitting rewrite must carry an atomic per-warning Fix");
        assert_eq!(&content[fix.range.clone()], "[docs](https://example.com)");
        assert!(
            fix.replacement.starts_with("[docs]"),
            "primary replacement should rewrite the link to a reference form, got: {:?}",
            fix.replacement
        );
        assert_eq!(
            fix.additional_edits.len(),
            1,
            "ref-emitting fix should carry one additional_edit for the ref-def"
        );
        let extra = &fix.additional_edits[0];
        assert_eq!(
            extra.range,
            content.len()..content.len(),
            "ref-def insertion should be a zero-width edit at EOF"
        );
        assert!(
            extra.replacement.contains("[docs]: https://example.com"),
            "additional_edit should append the ref-def, got: {:?}",
            extra.replacement
        );
        // Applying the per-warning fix in isolation must yield the same shape
        // the whole-document fix() path produces: link rewritten to a
        // reference form AND the ref def appended at EOF.
        let applied = crate::utils::fix_utils::apply_warning_fixes(content, &warnings).unwrap();
        let from_fix_all = rule.fix(&ctx).unwrap();
        assert!(
            applied.contains("[docs]: https://example.com"),
            "single-warning application must include ref-def, got:\n{applied}"
        );
        assert!(
            !applied.contains("[docs](https://example.com)"),
            "single-warning application must rewrite the inline link, got:\n{applied}"
        );
        // Both paths must still drive the document into a stable, fixed shape
        // — but exact equality isn't required because per-warning EOF
        // insertions don't deduplicate trailing newlines the way the
        // whole-document apply() does.
        assert!(
            from_fix_all.contains("[docs]: https://example.com"),
            "fix-all path must also produce the ref-def, got:\n{from_fix_all}"
        );
    }

    #[test]
    fn check_attaches_no_fix_when_target_unreachable() {
        // When no allowed style is reachable, no edit is produced — so the
        // warning carries no Fix and the coordinator skips fix-all for it.
        // This avoids advertising an "automatic fix" the user can't actually
        // accept.
        let rule = MD054LinkImageStyle::new(true, false, false, false, false, false);
        let content = "See [docs](https://example.com).\n";
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let warnings = rule.check(&ctx).unwrap();
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].fix.is_none(), "unreachable target should leave fix empty");
    }

    #[test]
    fn fix_skips_autolink_target_when_title_present() {
        // Autolink syntax has no slot for a title. Rewriting
        // `[url](url "title")` to `<url>` would silently drop the title text,
        // so the planner must reject Autolink as a target and fall through to
        // a reference style.
        let config = md054_config::MD054Config {
            url_inline: false,
            preferred_style: PreferredStyles::from_iter([PreferredStyle::Autolink, PreferredStyle::Auto]),
            ..Default::default()
        };
        let rule = MD054LinkImageStyle::from_config_struct(config);
        let content = "[https://example.com](https://example.com \"Homepage\")\n";
        let fixed = assert_round_trip_clean(&rule, content);
        assert!(
            !fixed.contains("<https://example.com>"),
            "autolink target would drop the title, got:\n{fixed}"
        );
        assert!(
            fixed.contains("\"Homepage\""),
            "title text must survive the conversion, got:\n{fixed}"
        );
    }

    #[test]
    fn default_config_section_emits_clean_user_facing_defaults() {
        // `rumdl config --defaults` reads `default_config_section()` and prints the
        // values verbatim. The polymorphic sentinel is a schema-only marker — it
        // must never appear in user-facing output, otherwise the documented default
        // table contains a placeholder string the user can't actually paste back.
        let rule = MD054LinkImageStyle::default();
        let (_, value) = rule.default_config_section().expect("md054 has defaults");
        let table = value.as_table().expect("config section is a table");
        let preferred = table
            .get("preferred-style")
            .expect("preferred-style key must be present in defaults");
        assert!(
            !crate::rule_config_serde::is_polymorphic_sentinel(preferred),
            "preferred-style in user-facing defaults must be the serialized scalar, not the sentinel; got {preferred:?}"
        );
        // The serialized default of a single-element PreferredStyles collapses to a
        // scalar string. Verify the actual shape so a future serde change is caught.
        assert!(
            preferred.is_str(),
            "preferred-style default should serialize as a scalar string; got {preferred:?}"
        );
    }

    #[test]
    fn registry_marks_preferred_style_polymorphic_for_validation() {
        // The schema view (consumed by the validator) must carry the sentinel so
        // the alternative list form of `preferred-style` is accepted alongside the
        // serialized scalar default. This is the counterpart to
        // `default_config_section_emits_clean_user_facing_defaults`: the same key
        // looks different in the two views, by design.
        let registry = crate::config::registry::default_registry();
        let expected = registry
            .expected_value_for("MD054", "preferred-style")
            .or_else(|| registry.expected_value_for("MD054", "preferred_style"));
        // `expected_value_for` returns None precisely when the entry was filtered
        // as a sentinel — that's the contract the validator uses to skip type
        // checking. Any other return value would reintroduce the original bug
        // where the list form is rejected.
        assert!(
            expected.is_none(),
            "preferred-style must be sentinel-marked in the schema so type checking is skipped; got {expected:?}"
        );
        // Sanity check: the key is still recognized as valid (only the type check
        // is skipped, not the key-name check).
        let keys = registry.config_keys_for("MD054").expect("md054 must be registered");
        assert!(keys.contains("preferred-style"));
    }

    // -------------------------------------------------------------------
    // reuse of an existing definition compares what the parser reads
    // -------------------------------------------------------------------

    #[test]
    fn fix_does_not_reuse_a_definition_whose_decoded_destination_differs() {
        // `[a]` resolves to `/one&two`; the link resolves to `/one&amp;two`.
        let rule = rule_inline_disallowed();
        let content = "[a]: /one&amp;two\n\nSee [x](/one&amp;amp;two).\n";
        let fixed = assert_round_trip_clean(&rule, content);
        assert!(!fixed.contains("[x][a]"), "target changed, got:\n{fixed}");
        assert!(fixed.contains("[a]: /one&amp;two"), "got:\n{fixed}");
    }

    #[test]
    fn fix_does_not_reuse_a_definition_whose_destination_holds_a_c1_reference() {
        // HTML readers turn `&#128;` into `\u{20AC}`, not U+0080, so the definition
        // may point elsewhere than the link written with the character itself.
        let rule = rule_inline_disallowed();
        for flavor in [
            MarkdownFlavor::Standard,
            MarkdownFlavor::MkDocs,
            MarkdownFlavor::Kramdown,
        ] {
            for link in ["/a\u{80}b", "/a\u{20AC}b"] {
                let content = format!("[text]({link})\n\n[u]: /a&#128;b\n");
                let got = rule.fix(&LintContext::new(&content, flavor, None)).unwrap();
                assert_eq!(
                    got,
                    format!("[text][text]\n\n[u]: /a&#128;b\n\n[text]: {link}\n"),
                    "{flavor:?} {content:?}"
                );
            }
            // The same holds for a title.
            for title in ["x\u{80}", "x\u{20AC}"] {
                let content = format!("[text](/a \"{title}\")\n\n[u]: /a \"x&#128;\"\n");
                let got = rule.fix(&LintContext::new(&content, flavor, None)).unwrap();
                assert_eq!(
                    got,
                    format!("[text][text]\n\n[u]: /a \"x&#128;\"\n\n[text]: /a \"{title}\"\n"),
                    "{flavor:?} {content:?}"
                );
            }
            // Control: a reference outside the C1 range is reused.
            let content = "[text](/a\u{FF}b)\n\n[u]: /a&#255;b\n";
            let got = rule.fix(&LintContext::new(content, flavor, None)).unwrap();
            assert_eq!(got, "[text][u]\n\n[u]: /a&#255;b\n", "{flavor:?}");
            let content = "[text](/a \"x\u{FF}\")\n\n[u]: /a \"x&#255;\"\n";
            let got = rule.fix(&LintContext::new(content, flavor, None)).unwrap();
            assert_eq!(got, "[text][u]\n\n[u]: /a \"x&#255;\"\n", "{flavor:?}");
        }
    }

    #[test]
    fn fix_does_not_reuse_a_definition_a_setext_underline_takes() {
        // Python-Markdown, kramdown and Pandoc read a definition line followed by
        // an underline as a heading; CommonMark reads the definition.
        let rule = rule_inline_disallowed();
        for underline in ["===", "---", "=", "===  "] {
            let content = format!("[text](/a/b)\n\n[u]: /a/b\n{underline}\n");
            for flavor in [
                MarkdownFlavor::MkDocs,
                MarkdownFlavor::Kramdown,
                MarkdownFlavor::Pandoc,
                MarkdownFlavor::Quarto,
            ] {
                let got = rule.fix(&LintContext::new(&content, flavor, None)).unwrap();
                assert_eq!(
                    got,
                    format!("[text][text]\n\n[u]: /a/b\n{underline}\n\n[text]: /a/b\n"),
                    "{flavor:?} {content:?}"
                );
            }
            let got = rule
                .fix(&LintContext::new(&content, MarkdownFlavor::Standard, None))
                .unwrap();
            assert_eq!(got, format!("[text][u]\n\n[u]: /a/b\n{underline}\n"), "{content:?}");
        }
        // Control: an underline after a blank line takes no definition.
        for flavor in [MarkdownFlavor::MkDocs, MarkdownFlavor::Kramdown, MarkdownFlavor::Pandoc] {
            let content = "[text](/a/b)\n\n[u]: /a/b\n\n===\n";
            let got = rule.fix(&LintContext::new(content, flavor, None)).unwrap();
            assert_eq!(got, "[text][u]\n\n[u]: /a/b\n\n===\n", "{flavor:?}");
        }
    }

    #[test]
    fn fix_does_not_reuse_a_definition_kramdown_reads_as_html_or_text() {
        let rule = rule_inline_disallowed();
        let fixed = |content: &str| {
            rule.fix(&LintContext::new(content, MarkdownFlavor::Kramdown, None))
                .unwrap()
        };
        for content in [
            // kramdown keeps every element but a span element raw at a line
            // start, across blank lines too.
            "[text](/p&q)\n\n<div>\n[u]: /p&amp;q\n</div>\n",
            "[text](/p&q)\n\n<div>\n\n[u]: /p&amp;q\n\n</div>\n",
            "[text](/p&q)\n\n<foo>\n\n[u]: /p&amp;q\n\n</foo>\n",
            // A marker right after paragraph text opens no list or quote.
            "[text](/p&q)\n\nText\n- [u]: /p&amp;q\n",
            "[text](/p&q)\n\nText\n> [u]: /p&amp;q\n",
        ] {
            let rest = &content["[text](/p&q)".len()..];
            assert_eq!(
                fixed(content),
                format!("[text][text]{rest}\n[text]: /p&q\n"),
                "{content:?}"
            );
        }
        // Controls: kramdown reads a definition in a span element's own block,
        // in an element marked `markdown="1"`, after a void element, and at the
        // top level.
        for content in [
            "[text](/p&q)\n\n<hr>\n\n[u]: /p&amp;q\n",
            "[text](/p&q)\n\n<span>\n\n[u]: /p&amp;q\n\n</span>\n",
            "[text](/p&q)\n\n<div markdown=\"1\">\n\n[u]: /p&amp;q\n\n</div>\n",
            "[text](/p&q)\n\n[u]: /p&amp;q\n",
        ] {
            let rest = &content["[text](/p&q)".len()..];
            assert_eq!(fixed(content), format!("[text][u]{rest}"), "{content:?}");
        }
    }

    #[test]
    fn fix_reuses_a_definition_whose_decoded_destination_matches() {
        // Control: `/one&amp;two` and `/one&two` both read as `/one&two`.
        let rule = rule_inline_disallowed();
        let content = "[a]: /one&amp;two\n\nSee [x](/one&two).\n";
        let fixed = assert_round_trip_clean(&rule, content);
        assert!(fixed.contains("[x][a]"), "got:\n{fixed}");
    }

    #[test]
    fn fix_does_not_attach_a_multi_line_title_to_an_untitled_link() {
        let rule = rule_inline_disallowed();
        for definition in ["[u]: /url \"title\n  more\"", "[u]: /url\n  \"title\n  more\""] {
            let content = format!("{definition}\n\nSee [text](/url).\n");
            let fixed = assert_round_trip_clean(&rule, &content);
            assert!(!fixed.contains("[text][u]"), "title attached, got:\n{fixed}");
        }
    }

    #[test]
    fn fix_reuses_a_multi_line_titled_definition_for_the_same_title() {
        let rule = rule_inline_disallowed();
        let content = "[u]: /url\n  \"title\n  more\"\n\nSee [text](/url \"title\nmore\").\n";
        let fixed = assert_round_trip_clean(&rule, content);
        assert_eq!(
            fixed, "[u]: /url\n  \"title\n  more\"\n\nSee [text][u].\n",
            "the identical titled definition is reused"
        );
    }

    #[test]
    fn fix_does_not_reuse_a_definition_for_a_title_the_link_lacks_in_a_quote() {
        // The definition's title holds a literal `>`; the link's does not.
        let rule = rule_inline_disallowed();
        let content = "> [u]: /url \"a\n>     >b\"\n\nSee [text](/url \"a&#10;b\").\n";
        let parser = pulldown_cmark::Parser::new_ext(content, crate::utils::rumdl_parser_options_for(content));
        let titles: Vec<_> = parser
            .reference_definitions()
            .iter()
            .map(|(_, definition)| definition.title.as_ref().map(ToString::to_string))
            .collect();
        assert_eq!(
            titles,
            vec![Some("a\n>b".to_string())],
            "the parser reads the quote marker as text"
        );
        let fixed = assert_round_trip_clean(&rule, content);
        assert!(!fixed.contains("[text][u]"), "got:\n{fixed}");
    }

    #[test]
    fn fix_keeps_a_stripped_title_out_of_the_identity_when_no_reading_matches_the_parser() {
        let rule = rule_inline_disallowed();
        let content = " > > [u]: /url \"a\n    > >b\"\n\nSee [text](/url \"a&#10;b\").\n";
        let fixed = assert_round_trip_clean(&rule, content);
        assert!(!fixed.contains("[text][u]"), "got:\n{fixed}");
    }

    #[test]
    fn fix_leaves_a_mkdocs_container_link_with_a_character_reference_alone() {
        // The parser reads an admonition body as code, so these links keep the
        // text they were written with: `&amp;` is neither comparable with a
        // definition's decoded value nor safe to copy into a new definition.
        let rule = rule_inline_disallowed();
        for content in [
            "[a]: /one&amp;amp;two\n\n!!! note\n\n    See [text](/one&amp;two).\n",
            "[a]: /url \"A&amp;amp;B\"\n\n!!! note\n\n    See [text](/url \"A&amp;B\").\n",
            "!!! note\n\n    See [text](/one&amp;two).\n",
            "!!! note\n\n    [x](/a&#128;b(v2))\n",
            "!!! note\n\n    ![x](/a(v2) \"a&#128;\")\n",
            "!!! note\n\n    See [text](/url \"A&#38;B\").\n",
            "!!! note\n\n    See ![alt](/one&amp;two.png) and ![alt](/i.png \"A&amp;B\").\n",
        ] {
            let ctx = LintContext::new(content, MarkdownFlavor::MkDocs, None);
            assert_eq!(rule.fix(&ctx).unwrap(), content);
        }
    }

    #[test]
    fn fix_converts_a_mkdocs_container_link_without_a_character_reference() {
        let rule = rule_inline_disallowed();
        let content = "[a]: /one&amp;two\n\n!!! note\n\n    See [text](/url \"A B\") and [x](/one?a=1&b=2), not [y](/url \"A & B\").\n";
        let ctx = LintContext::new(content, MarkdownFlavor::MkDocs, None);
        let fixed = rule.fix(&ctx).unwrap();
        // A title with `&` would need `\&` in a definition, which Python-Markdown keeps.
        assert!(
            fixed.contains("See [text][text] and [x][x], not [y](/url \"A & B\")."),
            "got:\n{fixed}"
        );
    }

    #[test]
    fn fix_does_not_reuse_a_mkdocs_definition_written_with_a_backslash() {
        let rule = rule_inline_disallowed();
        let fixed = |content: &str, flavor| rule.fix(&LintContext::new(content, flavor, None)).unwrap();

        // Python-Markdown resolves `[u]` to `/a\*b&c`, which is not the link's `/a*b&c`.
        let escaped = "[x](/a*b&c)\n\n[y][u]\n\n[u]: /a\\*b&amp;c\n";
        let mkdocs = fixed(escaped, MarkdownFlavor::MkDocs);
        assert!(mkdocs.starts_with("[x][x]\n"), "got:\n{mkdocs}");
        assert!(mkdocs.contains("\n[x]: /a*b&c\n"), "got:\n{mkdocs}");
        assert!(fixed(escaped, MarkdownFlavor::Standard).starts_with("[x][u]\n"));

        let plain = "[x](/a*b&c)\n\n[y][u]\n\n[u]: /a*b&amp;c\n";
        assert!(fixed(plain, MarkdownFlavor::MkDocs).starts_with("[x][u]\n"));
    }

    #[test]
    fn fix_compares_a_decoded_next_line_title_in_mkdocs() {
        let rule = rule_inline_disallowed();
        let fixed = |content: &str| {
            rule.fix(&LintContext::new(content, MarkdownFlavor::MkDocs, None))
                .unwrap()
        };
        // The definition's title reads `A & "quoted" title`, the link's
        // `A &amp; "quoted" title`, so the link is not given that definition.
        let content = "[text](/url 'A &amp;amp; \"quoted\" title')\n\n[a]: /url\n\"A &amp; \"quoted\" title\"\n";
        assert_eq!(fixed(content), content);
        // A link with the same decoded title reuses it.
        let content = "[text](/url 'A & \"quoted\" title')\n\n[a]: /url\n\"A &amp; \"quoted\" title\"\n";
        assert_eq!(fixed(content), "[text][a]\n\n[a]: /url\n\"A &amp; \"quoted\" title\"\n");
    }

    #[test]
    fn fix_leaves_a_mkdocs_link_with_a_kept_backslash_alone() {
        let rule = rule_inline_disallowed();
        let fixed = |content: &str, flavor| rule.fix(&LintContext::new(content, flavor, None)).unwrap();

        // Python-Markdown keeps a backslash before `&`, `"` or `:` in an inline link,
        // so its href is `/a\&amp;b`, where the definition's is `/a&amp;b`.
        let reusable = "[text](/a\\&amp;b)\n\n[id]: /a&amp;amp;b\n";
        for content in [
            reusable,
            "[text](/a \"t\\\"q\")\n",
            "[text](/a\\:b)\n",
            "![alt](/a\\&amp;b)\n\n[id]: /a&amp;amp;b\n",
        ] {
            assert_eq!(fixed(content, MarkdownFlavor::MkDocs), content);
        }
        assert!(fixed(reusable, MarkdownFlavor::Standard).starts_with("[text][id]\n"));
        // It drops one before a character it escapes, as CommonMark does.
        assert_eq!(
            fixed("[text](/a\\*b)\n", MarkdownFlavor::MkDocs),
            "[text][text]\n\n[text]: /a*b\n"
        );
        assert_eq!(
            fixed("[text](/a \"t\\*q\")\n", MarkdownFlavor::MkDocs),
            "[text][text]\n\n[text]: /a \"t*q\"\n"
        );
        // The text is copied as written, so a backslash there is no obstacle.
        assert_eq!(
            fixed("[note\\: [a\\]] b](/url)\n\n[id]: /url\n", MarkdownFlavor::MkDocs),
            "[note\\: [a\\]] b][id]\n\n[id]: /url\n"
        );
        assert_eq!(
            fixed("![a\\:b](/url)\n\n[id]: /url\n", MarkdownFlavor::MkDocs),
            "![a\\:b][id]\n\n[id]: /url\n"
        );
        assert_eq!(
            fixed("[a\\] b\\: c](/url)\n\n[id]: /url\n", MarkdownFlavor::MkDocs),
            "[a\\] b\\: c][id]\n\n[id]: /url\n"
        );
    }

    #[test]
    fn fix_leaves_a_kramdown_link_with_a_backslash_alone() {
        let rule = rule_inline_disallowed();
        let fixed = |content: &str, flavor| rule.fix(&LintContext::new(content, flavor, None)).unwrap();

        // kramdown keeps every backslash in a destination or title, so a definition
        // written with one is not the inline link's destination, and an inline link
        // written with one has no definition CommonMark reads alike.
        assert_eq!(
            fixed("[x](/one*two&q)\n\n[a]: /one\\*two&amp;q\n", MarkdownFlavor::Kramdown),
            "[x][x]\n\n[a]: /one\\*two&amp;q\n\n[x]: /one*two&q\n"
        );
        for content in ["[x](/one\\*two)\n", "[x](/u \"a \\* b\")\n", "![x](/one\\*two)\n"] {
            assert_eq!(fixed(content, MarkdownFlavor::Kramdown), content);
        }
        assert_eq!(
            fixed("[x](/one*two&q)\n\n[a]: /one\\*two&amp;q\n", MarkdownFlavor::Standard),
            "[x][a]\n\n[a]: /one\\*two&amp;q\n"
        );
        // Without a backslash the definition is reused, and the text keeps its own.
        assert_eq!(
            fixed("[x\\*](/one&q)\n\n[a]: /one&amp;q\n", MarkdownFlavor::Kramdown),
            "[x\\*][a]\n\n[a]: /one&amp;q\n"
        );
    }

    #[test]
    fn fix_reuses_a_kramdown_definition_only_with_a_quoted_title() {
        let rule = rule_inline_disallowed();
        let fixed = |content: &str, flavor| rule.fix(&LintContext::new(content, flavor, None)).unwrap();

        // kramdown reads `(hello)` as part of the destination, not as a title.
        for destination in ["/one", "/one&q"] {
            let written = destination.replace('&', "&amp;");
            let content = format!("[x]({destination} \"hello\")\n\n[a]: {written} (hello)\n");
            assert_eq!(
                fixed(&content, MarkdownFlavor::Kramdown),
                format!("[x][x]\n\n[a]: {written} (hello)\n\n[x]: {destination} \"hello\"\n")
            );
            assert_eq!(
                fixed(&content, MarkdownFlavor::Standard),
                format!("[x][a]\n\n[a]: {written} (hello)\n")
            );
            for quoted in ["\"hello\"", "'hello'"] {
                assert_eq!(
                    fixed(
                        &format!("[x]({destination} \"hello\")\n\n[a]: {written} {quoted}\n"),
                        MarkdownFlavor::Kramdown
                    ),
                    format!("[x][a]\n\n[a]: {written} {quoted}\n")
                );
            }
        }
        // A destination ending in a parenthesis is still reused.
        assert_eq!(
            fixed(
                "[x](/wiki/Foo_(bar))\n\n[a]: /wiki/Foo_(bar)\n",
                MarkdownFlavor::Kramdown
            ),
            "[x][a]\n\n[a]: /wiki/Foo_(bar)\n"
        );
    }

    #[test]
    fn fix_reuses_a_kramdown_definition_only_when_kramdown_reads_it_alone() {
        let rule = rule_inline_disallowed();
        let fixed = |content: &str| {
            rule.fix(&LintContext::new(content, MarkdownFlavor::Kramdown, None))
                .unwrap()
        };

        for (content, expected) in [
            // kramdown resolves `id` to its last definition, one CommonMark does
            // not read because its destination holds spaces.
            (
                "[text](/a&b)\n\n[id]: /a&amp;b\n\n[id]: /other with spaces\n",
                "[text][text]\n\n[id]: /a&amp;b\n\n[id]: /other with spaces\n\n[text]: /a&b\n",
            ),
            // kramdown adds the attributes of the list after a definition to the link.
            (
                "[text](/a&b)\n\n[id]: /a&amp;b\n{: rel=\"nofollow\" .private}\n",
                "[text][text]\n\n[id]: /a&amp;b\n{: rel=\"nofollow\" .private}\n\n[text]: /a&b\n",
            ),
            (
                "[text](/a&b)\n\n> [id]: /a&b\n> {: .private}\n",
                "[text][text]\n\n> [id]: /a&b\n> {: .private}\n\n[text]: /a&b\n",
            ),
            // A new label avoids one only kramdown reads.
            (
                "[text](/a)\n\n[text]: /other with spaces\n",
                "[text][text-2]\n\n[text]: /other with spaces\n\n[text-2]: /a\n",
            ),
            // kramdown ends a label on its line, so a label spanning lines is no
            // definition of it, nor a second one of a label on one line.
            ("[x](/x)\n\n[a\nb]: /x\n", "[x][x]\n\n[a\nb]: /x\n\n[x]: /x\n"),
            (
                "[x](/x)\n\n[a b]: /x\n\n[a\nb]: /y\n",
                "[x][a b]\n\n[a b]: /x\n\n[a\nb]: /y\n",
            ),
            // A definition with no attribute list after it is reused.
            (
                "[text](/a&b)\n\n[id]: /a&amp;b\n\nA paragraph {: .private}\n",
                "[text][id]\n\n[id]: /a&amp;b\n\nA paragraph {: .private}\n",
            ),
        ] {
            assert_eq!(fixed(content), expected, "{content:?}");
        }
    }

    #[test]
    fn fix_reuses_a_pandoc_definition_only_when_pandoc_reads_it_alone() {
        // Pandoc resolves a label to its last definition, one inside an HTML
        // element included.
        let inline_off = rule_inline_disallowed();
        let full_off = MD054LinkImageStyle::from_config_struct(md054_config::MD054Config {
            full: false,
            preferred_style: PreferredStyles::single(PreferredStyle::Inline),
            ..Default::default()
        });
        for flavor in [MarkdownFlavor::Pandoc, MarkdownFlavor::Quarto] {
            for (content, expected) in [
                (
                    "[x](/one)\n\n[a]: /one\n[a]: /other\n",
                    "[x][x]\n\n[a]: /one\n[a]: /other\n\n[x]: /one\n",
                ),
                (
                    "[x](/foo&amp;bar)\n\n[a]: /foo&amp;bar\n[a]: /other\n",
                    "[x][x]\n\n[a]: /foo&amp;bar\n[a]: /other\n\n[x]: /foo&bar\n",
                ),
                (
                    "[x](/one)\n\n[a]: /one\n\n<div>\n[a]: /other\n</div>\n",
                    "[x][x]\n\n[a]: /one\n\n<div>\n[a]: /other\n</div>\n\n[x]: /one\n",
                ),
                // A label defined once is reused.
                ("[x](/one)\n\n[a]: /one\n", "[x][a]\n\n[a]: /one\n"),
            ] {
                let ctx = LintContext::new(content, flavor, None);
                assert_eq!(inline_off.fix(&ctx).unwrap(), expected, "{flavor:?}: {content:?}");
            }
            // Nor is the first destination written into an inline link.
            let content = "[x][a]\n\n[a]: /one\n[a]: /other\n";
            let ctx = LintContext::new(content, flavor, None);
            assert_eq!(full_off.fix(&ctx).unwrap(), content, "{flavor:?}");
        }
    }

    #[test]
    fn fix_reuses_a_definition_only_under_a_label_every_reader_matches() {
        // Python-Markdown lowercases a whole label, so `ΟΣ` ends in a final sigma
        // and matches `ος`; kramdown lowercases each character, so `ΟΣ` matches `οσ`.
        let inline_off = rule_inline_disallowed();
        let collapsed = MD054LinkImageStyle::new(true, true, false, false, true, true);
        let fix = |rule: &MD054LinkImageStyle, content: &str, flavor| {
            rule.fix(&LintContext::new(content, flavor, None)).unwrap()
        };

        // A later definition either reader matches to the label shadows it there.
        for (flavor, definitions) in [
            (
                MarkdownFlavor::MkDocs,
                "[\u{3BF}\u{3C2}]: /p&amp;q\n[\u{39F}\u{3A3}]: /other\n",
            ),
            (
                MarkdownFlavor::Kramdown,
                "[\u{3BF}\u{3C3}]: /p&amp;q\n\n[\u{39F}\u{3A3}]: /other\n",
            ),
        ] {
            assert_eq!(
                fix(&inline_off, &format!("[text](/p&q)\n\n{definitions}"), flavor),
                format!("[text][text]\n\n{definitions}\n[text]: /p&q\n"),
                "{flavor:?}"
            );
        }
        // A definition alone under its label is reused, whichever sigma it ends in,
        // unless the readers lowercase it differently: the link gets the label
        // lowercased, `ος` for `ΟΣ`, which kramdown does not match to it. CommonMark
        // and MDX fold case fully, so `ος` and `ΟΣ` match there.
        for flavor in [
            MarkdownFlavor::Standard,
            MarkdownFlavor::MkDocs,
            MarkdownFlavor::Kramdown,
            MarkdownFlavor::Pandoc,
        ] {
            for label in ["\u{3BF}\u{3C2}", "\u{3BF}\u{3C3}", "\u{39F}\u{3C3}", "I\u{3A3}A"] {
                let lowercased = label.to_lowercase();
                assert_eq!(
                    fix(&inline_off, &format!("[text](/p&q)\n\n[{label}]: /p&amp;q\n"), flavor),
                    format!("[text][{lowercased}]\n\n[{label}]: /p&amp;q\n"),
                    "{flavor:?} {label:?}"
                );
            }
            let content = "[text](/p&q)\n\n[\u{39F}\u{3A3}]: /p&amp;q\n";
            let expected = if flavor == MarkdownFlavor::Standard {
                "[text][\u{3BF}\u{3C2}]\n\n[\u{39F}\u{3A3}]: /p&amp;q\n"
            } else {
                "[text][text]\n\n[\u{39F}\u{3A3}]: /p&amp;q\n\n[text]: /p&q\n"
            };
            assert_eq!(fix(&inline_off, content, flavor), expected, "{flavor:?}");
        }
        // MDX writes the label as micromark folds it, which matches every sigma.
        for label in ["\u{3BF}\u{3C2}", "\u{3BF}\u{3C3}", "\u{39F}\u{3A3}", "I\u{3A3}A"] {
            let content = format!("[text](/p&q)\n\n[{label}]: /p&amp;q\n");
            let ctx = LintContext::new(&content, MarkdownFlavor::MDX, None);
            assert!(ctx.has_mdx_parse(), "{label:?}");
            let fixed = inline_off.fix(&ctx).unwrap();
            assert!(
                fixed.starts_with("[text][") && fixed.ends_with(&format!("]\n\n[{label}]: /p&amp;q\n")),
                "{label:?} -> {fixed:?}"
            );
            assert!(!fixed.contains("[text][text]"), "{label:?} -> {fixed:?}");
        }
        // The label as written runs to its first unescaped bracket.
        for label in ["a\\]b", "a\\\\", "\\\\\\]"] {
            let content = format!("[text](/p)\n\n[{label}]: /p\n");
            assert_eq!(
                fix(&inline_off, &content, MarkdownFlavor::Standard),
                format!("[text][{label}]\n\n[{label}]: /p\n"),
                "{label:?}"
            );
        }
        // A label written as the link text is reused only when both readers match
        // it to the definition.
        for (flavor, content) in [
            (
                MarkdownFlavor::MkDocs,
                "[\u{3BF}\u{3C3}](/url)\n\n[\u{39F}\u{3A3}]: /url\n",
            ),
            (
                MarkdownFlavor::Kramdown,
                "[\u{39F}\u{3A3}](/url)\n\n[\u{3BF}\u{3C2}]: /url\n",
            ),
        ] {
            assert_eq!(fix(&collapsed, content, flavor), content, "{flavor:?}");
        }
        assert_eq!(
            fix(
                &collapsed,
                "[\u{3BF}\u{3C3}](/url)\n\n[\u{3BF}\u{3C3}]: /url\n",
                MarkdownFlavor::MkDocs
            ),
            "[\u{3BF}\u{3C3}][]\n\n[\u{3BF}\u{3C3}]: /url\n"
        );
        // A full reference collapses when the flavor's reader matches its label to
        // the text: CommonMark and MDX fold `ΟΣ` and `οσ` alike, Python-Markdown
        // lowercases `ΟΣ` to `ος`.
        let full_off = MD054LinkImageStyle::from_config_struct(md054_config::MD054Config {
            full: false,
            preferred_style: PreferredStyles::single(PreferredStyle::Collapsed),
            ..Default::default()
        });
        let content = "[\u{39F}\u{3A3}][\u{3BF}\u{3C3}]\n\n[\u{3BF}\u{3C3}]: /a\n";
        for flavor in [MarkdownFlavor::Standard, MarkdownFlavor::MDX] {
            assert_eq!(
                fix(&full_off, content, flavor),
                "[\u{39F}\u{3A3}][]\n\n[\u{3BF}\u{3C3}]: /a\n",
                "{flavor:?}"
            );
        }
        assert_eq!(fix(&full_off, content, MarkdownFlavor::MkDocs), content);
        // So does an inline link onto a definition whose label folds to its text.
        let collapsed_only = MD054LinkImageStyle::from_config_struct(md054_config::MD054Config {
            inline: false,
            full: false,
            shortcut: false,
            preferred_style: PreferredStyles::single(PreferredStyle::Collapsed),
            ..Default::default()
        });
        let content = "[STRASSE](/u)\n\n[stra\u{df}e]: /u\n";
        for flavor in [MarkdownFlavor::Standard, MarkdownFlavor::MDX] {
            assert_eq!(
                fix(&collapsed_only, content, flavor),
                "[STRASSE][]\n\n[stra\u{df}e]: /u\n",
                "{flavor:?}"
            );
        }
        assert_eq!(fix(&collapsed_only, content, MarkdownFlavor::MkDocs), content);
    }

    #[test]
    fn fix_ignores_a_definition_inside_a_fence_python_markdown_reads() {
        // autolink, collapsed, full, inline, shortcut, url_inline
        let rule = MD054LinkImageStyle::new(true, true, false, false, false, true);
        let fixed = |content: &str| {
            rule.fix(&LintContext::new(content, MarkdownFlavor::MkDocs, None))
                .unwrap()
        };
        let link = "[site](/url)\n\n[site]: /url\n\n";
        for example in [
            "```\n[site]: /example\n```\n",
            "~~~ python\n[site]: /example\n~~~\n",
            "- item\n\n```\n[site]: /example\n```\n",
            "```{.a}\n[site]: /example\n```\n",
            "``` hl_lines=\"1\"\n[site]: /example\n```\n",
            "```python hl_lines='1 2'\n[site]: /example\n```\n",
            "```.py hl_lines=\"1\" \n[site]: /example\n```\n",
            "```{ .a title=\"x}y\" }\n[site]: /example\n```\n",
            "```{a='x}y' }\n[site]: /example\n```\n",
            "```{.a data-x=1}\n[site]: /example\n```\n",
            "```{a=\"x}\n[site]: /example\n```\n",
            "```{=}\n[site]: /example\n```\n",
            "```{a=b c=\"}\"}\n[site]: /example\n```\n",
            "```{}\n[site]: /example\n```\n",
            // Python-Markdown expands tabs to spaces before it reads fences.
            "~~~\n[site]: /example\n~~~\t\n",
            "```\tpython\n[site]: /example\n```\n",
        ] {
            let content = format!("{link}{example}");
            assert_eq!(
                fixed(&content),
                format!("[site][]\n\n[site]: /url\n\n{example}"),
                "{example:?}"
            );
        }
        // Python-Markdown reads a definition after a fence it does not close,
        // one indented, or one whose info string `fenced_code` does not take,
        // such as braces that do not pair up as an attribute list.
        for example in [
            "```\n[site]: /example\n````\n",
            "   ```\n[site]: /example\n   ```\n",
            "   ```\n[site]: /example\n```\n",
            "```python title=\"x\"\n[site]: /example\n```\n",
            "```{.a}{.b}\n[site]: /example\n```\n",
            "```{.a} \n[site]: /example\n```\n",
            "```{.a b=}c}\n[site]: /example\n```\n",
            "```{a=\"x\" b}c}\n[site]: /example\n```\n",
            "```{ }}\n[site]: /example\n```\n",
            "```{a= c=\"}\"}\n[site]: /example\n```\n",
        ] {
            let content = format!("{link}{example}");
            assert_eq!(fixed(&content), content, "{example:?}");
        }
    }

    #[test]
    fn fix_reuses_only_the_definition_a_label_resolves_to() {
        let rule = rule_inline_disallowed();
        let fixed = |content: &str, flavor| rule.fix(&LintContext::new(content, flavor, None)).unwrap();

        // CommonMark resolves a label to its first definition, here one whose
        // label spans two lines, so the later one is not reused.
        for destination in ["/p", "/p&q"] {
            let written = destination.replace('&', "&amp;");
            assert_eq!(
                fixed(
                    &format!("[text]({destination})\n\n[multi\nword]: /other\n\n[multi word]: {written}\n"),
                    MarkdownFlavor::Standard
                ),
                format!("[text][text]\n\n[multi\nword]: /other\n\n[multi word]: {written}\n\n[text]: {destination}\n")
            );
        }
        // The two labels match by case folding, as CommonMark matches them.
        let definitions = "[STRASSE\nword]: /other\n\n[stra\u{df}e word]: /p\n";
        assert_eq!(
            fixed(&format!("[text](/p)\n\n{definitions}"), MarkdownFlavor::Standard),
            format!("[text][text]\n\n{definitions}\n[text]: /p\n")
        );
        // Nor is a label a definition on two lines holds written again.
        let collapsed = MD054LinkImageStyle::new(true, true, false, false, true, true);
        let content = "[multi word](/p)\n\n[multi\nword]: /other\n";
        assert_eq!(
            collapsed
                .fix(&LintContext::new(content, MarkdownFlavor::Standard, None))
                .unwrap(),
            content
        );
        assert_eq!(
            collapsed
                .fix(&LintContext::new("[multi word](/p)\n", MarkdownFlavor::Standard, None))
                .unwrap(),
            "[multi word][]\n\n[multi word]: /p\n"
        );
        // kramdown resolves a label to its last definition, Python-Markdown too,
        // which also reads a label closing on the next line.
        for (definitions, flavor) in [
            ("[u]: /p\n[u]: /other\n", MarkdownFlavor::Kramdown),
            ("[u]: /p\n[u\n]: /other\n", MarkdownFlavor::MkDocs),
            ("[u]: /p\n\n> [u\n> ]: /other\n", MarkdownFlavor::MkDocs),
        ] {
            assert_eq!(
                fixed(&format!("[text](/p)\n\n{definitions}"), flavor),
                format!("[text][text]\n\n{definitions}\n[text]: /p\n"),
                "{definitions:?}"
            );
        }
        // A label followed by more text on its line is no definition's.
        assert_eq!(
            fixed("[text](/p)\n\n[u]: /p\n\n[u] and\n]: more\n", MarkdownFlavor::MkDocs),
            "[text][u]\n\n[u]: /p\n\n[u] and\n]: more\n"
        );
        // A single definition is reused in each flavor.
        for flavor in [
            MarkdownFlavor::Standard,
            MarkdownFlavor::Kramdown,
            MarkdownFlavor::MkDocs,
        ] {
            assert_eq!(fixed("[text](/p)\n\n[u]: /p\n", flavor), "[text][u]\n\n[u]: /p\n");
        }
    }

    #[test]
    fn fix_falls_back_to_the_next_preferred_style_a_link_cannot_take() {
        let rule = MD054LinkImageStyle::from_config_struct(md054_config::MD054Config {
            url_inline: false,
            preferred_style: PreferredStyles::from_iter([PreferredStyle::Full, PreferredStyle::Autolink]),
            ..Default::default()
        });
        let fixed = |content: &str, flavor| rule.fix(&LintContext::new(content, flavor, None)).unwrap();

        // The definition would need an escape Python-Markdown keeps.
        let escaped = "[https://example.com/?a=1&b=2;c=3](https://example.com/?a=1&b=2;c=3)\n";
        assert_eq!(
            fixed(escaped, MarkdownFlavor::MkDocs),
            "<https://example.com/?a=1&b=2;c=3>\n"
        );
        // Python-Markdown reads no definition whose destination holds a space.
        let spaced = "[https://example.com/a\u{a0}b](https://example.com/a\u{a0}b)\n";
        assert_eq!(
            fixed(spaced, MarkdownFlavor::MkDocs),
            "<https://example.com/a\u{a0}b>\n"
        );
        // Other flavors read both definitions, so the first style still wins.
        for content in [escaped, spaced] {
            let standard = fixed(content, MarkdownFlavor::Standard);
            assert!(standard.contains("][") && standard.contains("\n["), "got:\n{standard}");
        }

        // A style the link cannot take at all gives way to the next as well: the
        // collapsed form would need the label `[text]`, which kramdown reads as a
        // different definition.
        let rule = MD054LinkImageStyle::from_config_struct(md054_config::MD054Config {
            inline: false,
            preferred_style: PreferredStyles::from_iter([PreferredStyle::Collapsed, PreferredStyle::Full]),
            ..Default::default()
        });
        let content = "# T\n\n[text](/url \"hello\")\n\n[text]: /url (hello)\n";
        let fixed = |flavor| rule.fix(&LintContext::new(content, flavor, None)).unwrap();
        assert_eq!(
            fixed(MarkdownFlavor::Kramdown),
            "# T\n\n[text][text-2]\n\n[text]: /url (hello)\n\n[text-2]: /url \"hello\"\n"
        );
        // CommonMark reads the parenthesized title as the same one.
        assert_eq!(
            fixed(MarkdownFlavor::Standard),
            "# T\n\n[text][]\n\n[text]: /url (hello)\n"
        );
    }

    #[test]
    fn fix_leaves_a_title_spanning_lines_inline_in_kramdown() {
        // kramdown reads no definition whose title spans lines, so neither an
        // existing one nor a new one can carry the title.
        let rule = MD054LinkImageStyle::from_config_struct(md054_config::MD054Config {
            inline: false,
            ..Default::default()
        });
        let fixed = |content: &str, flavor| rule.fix(&LintContext::new(content, flavor, None)).unwrap();
        for content in [
            "# T\n\n[a](/url \"a\nb\")\n\n[id]: /url \"a\nb\"\n",
            "# T\n\n[a](/url \"a\nb\")\n",
        ] {
            assert_eq!(fixed(content, MarkdownFlavor::Kramdown), content, "{content:?}");
        }
        // CommonMark reads both, so the link takes the definition there.
        assert_eq!(
            fixed(
                "# T\n\n[a](/url \"a\nb\")\n\n[id]: /url \"a\nb\"\n",
                MarkdownFlavor::Standard
            ),
            "# T\n\n[a][id]\n\n[id]: /url \"a\nb\"\n"
        );
        // A title on one line converts in kramdown too.
        assert_eq!(
            fixed("# T\n\n[a](/url \"a b\")\n", MarkdownFlavor::Kramdown),
            "# T\n\n[a][a]\n\n[a]: /url \"a b\"\n"
        );
    }

    #[test]
    fn mkdocs_keeps_inline_markup_in_destinations_and_titles_in_place() {
        let to_full = rule_inline_disallowed();
        let to_inline = rule_only_inline();
        for (prefix, target) in [
            ("", "u \"see `code`\""),
            ("!", "u \"see [a](v)\""),
            ("!", "u \"see [a [b]](v)\""),
            ("", "u \"see [a [b]][r]\""),
            ("", "u \"see [a] [r]\""),
            ("", "u \"see [a]\u{a0}[r]\""),
            ("!", "u \"a\tb\""),
            ("!", "u \"see [r][]\""),
            ("", "`path`"),
            ("!", "[a](v)"),
            ("", "[a][r]"),
        ] {
            let inline = format!("{prefix}[x]({target})\n\n[r]: v\n");
            let reference = format!("{prefix}[x][x]\n\n[x]: {target}\n[r]: v\n");
            for (rule, input) in [(&to_full, inline), (&to_inline, reference)] {
                let ctx = LintContext::new(&input, MarkdownFlavor::MkDocs, None);
                assert_eq!(rule.fix(&ctx).unwrap(), input);
            }
        }

        for input in [
            "[x](u \"see [a](v)\")\n",
            "![x](u \"see [a]\")\n",
            "[products](https://example.com/?filter[price][gte]=10)\n",
            "[x](u \"see \\[a\\]\\[r\\]\")\n\n[r]: v\n",
            "[x](u\t\"see \\[a\\]\")\n",
        ] {
            let ctx = LintContext::new(input, MarkdownFlavor::MkDocs, None);
            assert_ne!(to_full.fix(&ctx).unwrap(), input);
        }
    }

    #[test]
    fn fix_leaves_a_mkdocs_link_no_definition_can_carry_alone() {
        let rule = rule_inline_disallowed();
        let fixed = |content: &str, flavor| rule.fix(&LintContext::new(content, flavor, None)).unwrap();

        // Python-Markdown reads a definition only with a destination free of
        // whitespace and a title on one line.
        for content in [
            "[text](/url \"title&#10;more\")\n\n[u]: /url \"title\nmore\"\n",
            "[text](/url \"title\nmore\")\n",
            "[text](/url \"first&#13;second\")\n",
            "![alt](/image.png \"title\nmore\")\n",
            "[text](<one two>)\n",
            "[text](/one\u{a0}two)\n\n[other][u]\n\n[u]:\n  /one\u{a0}two\n",
            "![alt](<one two.png>)\n",
            "[text](/a\\z)\n\n[u]: /a\\z\n",
            "[text](/a&b>)\n\n[u]: /a&b>\n",
        ] {
            assert_eq!(fixed(content, MarkdownFlavor::MkDocs), content);
        }
        let standard = fixed(
            "[text](/url \"title&#10;more\")\n\n[u]: /url \"title\nmore\"\n",
            MarkdownFlavor::Standard,
        );
        assert!(standard.starts_with("[text][u]\n"), "got:\n{standard}");
        let image = fixed("![alt](/image.png \"title\nmore\")\n", MarkdownFlavor::Standard);
        assert!(image.starts_with("![alt][alt]\n"), "got:\n{image}");
        let spaced = fixed("[text](<one two>)\n", MarkdownFlavor::Standard);
        assert!(spaced.starts_with("[text][text]\n"), "got:\n{spaced}");
        let one_line = fixed("[text](/url \"title\")\n", MarkdownFlavor::MkDocs);
        assert!(one_line.starts_with("[text][text]\n"), "got:\n{one_line}");

        // Python-Markdown keeps a backslash escape in a definition, so a new one
        // needing it is withheld, and its label stays free for the next link.
        for content in [
            "[x](/p?a=1&b=2;c=3)\n",
            "[x](/p?a=1&b=2;c=3) and [y](/p?a=1&b=2;c=3)\n",
            "[x](/u \"a\\\\b\")\n",
            "![x](/p?a=1&b=2;c=3)\n",
        ] {
            assert_eq!(fixed(content, MarkdownFlavor::MkDocs), content);
        }
        // The freed label goes to the next destination and stays with it.
        assert_eq!(
            fixed(
                "[x](/p?a=1&b=2;c=3) [x](/other) [z](/p?a=1&b=2;c=3) [x](/third)\n",
                MarkdownFlavor::MkDocs
            ),
            "[x](/p?a=1&b=2;c=3) [x][x] [z](/p?a=1&b=2;c=3) [x][x-2]\n\n[x]: /other\n[x-2]: /third\n"
        );
        assert_eq!(
            fixed("[x](/p?a=1&b=2;c=3) [x](/other)\n", MarkdownFlavor::MkDocs),
            "[x](/p?a=1&b=2;c=3) [x][x]\n\n[x]: /other\n"
        );
        assert_eq!(
            fixed("[x](/p?a=1&b=2;c=3)\n", MarkdownFlavor::Standard),
            "[x][x]\n\n[x]: </p?a=1\\&b=2;c=3>\n"
        );
        let reused = "[x](/p?a=1&b=2;c=3)\n\n[u]: /p?a=1&b=2;c=3\n";
        assert_eq!(fixed(reused, MarkdownFlavor::MkDocs), "[x][u]\n\n[u]: /p?a=1&b=2;c=3\n");
    }

    #[test]
    fn fix_writes_no_backslash_escape_python_markdown_or_kramdown_keeps() {
        let fixed = |config: MD054Config, content: &str, flavor| {
            MD054LinkImageStyle::from_config_struct(config)
                .fix(&LintContext::new(content, flavor, None))
                .unwrap()
        };
        let to_inline = || MD054Config {
            full: false,
            preferred_style: PreferredStyles::from_iter([PreferredStyle::Collapsed, PreferredStyle::Inline]),
            ..Default::default()
        };
        let to_full = || MD054Config {
            inline: false,
            preferred_style: PreferredStyles::single(PreferredStyle::Full),
            ..Default::default()
        };
        // Python-Markdown and kramdown keep `\&` in a destination or title,
        // in an inline link and a definition alike.
        for flavor in [MarkdownFlavor::MkDocs, MarkdownFlavor::Kramdown] {
            for content in ["[a][b]\n\n[b]: /url \"A & B\"\n", "[a][b]\n\n[b]: </p?a=1&b=2;c=3>\n"] {
                assert_eq!(fixed(to_inline(), content, flavor), content, "{flavor:?}");
            }
            for content in ["[x](/url \"A & B\")\n", "[x](/p?a=1&b=2;c=3)\n"] {
                assert_eq!(fixed(to_full(), content, flavor), content, "{flavor:?}");
            }
            // Control: nothing to escape.
            assert_eq!(
                fixed(to_inline(), "[a][b]\n\n[b]: /url \"A B\"\n", flavor),
                "[a](/url \"A B\")\n\n[b]: /url \"A B\"\n",
                "{flavor:?}"
            );
            assert_eq!(
                fixed(to_full(), "[x](/url \"A B\")\n", flavor),
                "[x][x]\n\n[x]: /url \"A B\"\n",
                "{flavor:?}"
            );
        }
        // Pandoc and CommonMark drop the backslash.
        for flavor in [MarkdownFlavor::Standard, MarkdownFlavor::Pandoc] {
            assert_eq!(
                fixed(to_inline(), "[a][b]\n\n[b]: /url \"A & B\"\n", flavor),
                "[a](/url \"A \\& B\")\n\n[b]: /url \"A & B\"\n",
                "{flavor:?}"
            );
            assert_eq!(
                fixed(to_full(), "[x](/url \"A & B\")\n", flavor),
                "[x][x]\n\n[x]: /url \"A \\& B\"\n",
                "{flavor:?}"
            );
        }
    }

    #[test]
    fn fix_never_reuses_a_definition_in_front_matter() {
        let config = MD054Config {
            inline: false,
            preferred_style: PreferredStyles::single(PreferredStyle::Full),
            ..Default::default()
        };
        let rule = MD054LinkImageStyle::from_config_struct(config);
        for flavor in [MarkdownFlavor::Standard, MarkdownFlavor::MDX, MarkdownFlavor::MkDocs] {
            let content = "---\nnote: |\n  first\n\n  [r]: /p&amp;q\n---\n\n[x](/p&q)\n";
            assert_eq!(
                rule.fix(&LintContext::new(content, flavor, None)).unwrap(),
                "---\nnote: |\n  first\n\n  [r]: /p&amp;q\n---\n\n[x][x]\n\n[x]: /p&q\n",
                "{flavor:?}"
            );
        }
        // Control: the same definition in the body is reused.
        assert_eq!(
            rule.fix(&LintContext::new(
                "[x](/p&q)\n\n[r]: /p&amp;q\n",
                MarkdownFlavor::Standard,
                None
            ))
            .unwrap(),
            "[x][r]\n\n[r]: /p&amp;q\n"
        );
    }

    #[test]
    fn fix_writes_no_mkdocs_definition_with_a_label_python_markdown_misses() {
        let fixed = |preferred: &[PreferredStyle], content: &str, flavor| {
            MD054LinkImageStyle::from_config_struct(MD054Config {
                inline: false,
                preferred_style: preferred.iter().copied().collect(),
                ..Default::default()
            })
            .fix(&LintContext::new(content, flavor, None))
            .unwrap()
        };
        let shortcut_or_collapsed = [PreferredStyle::Shortcut, PreferredStyle::Collapsed];
        // Python-Markdown finds no definition whose label holds more than single
        // spaces between words.
        for content in [
            "[a  b](/one)\n",
            "[a  b](/one)(extra)\n",
            "[a\tb](/one)\n",
            "[ a](/one)\n",
        ] {
            assert_eq!(
                fixed(&shortcut_or_collapsed, content, MarkdownFlavor::MkDocs),
                content,
                "{content:?}"
            );
        }
        // A full reference takes a generated label instead.
        assert_eq!(
            fixed(&[PreferredStyle::Full], "[a  b](/one)\n", MarkdownFlavor::MkDocs),
            "[a  b][a-b]\n\n[a-b]: /one\n"
        );
        // Controls: a plain label in MkDocs, and the same label elsewhere.
        assert_eq!(
            fixed(&shortcut_or_collapsed, "[a b](/one)\n", MarkdownFlavor::MkDocs),
            "[a b]\n\n[a b]: /one\n"
        );
        assert_eq!(
            fixed(&shortcut_or_collapsed, "[a  b](/one)\n", MarkdownFlavor::Kramdown),
            "[a  b]\n\n[a  b]: /one\n"
        );
    }

    #[test]
    fn fix_never_reuses_a_definition_pandoc_gives_attributes() {
        let fixed = |config: MD054Config, content: &str, flavor| {
            MD054LinkImageStyle::from_config_struct(config)
                .fix(&LintContext::new(content, flavor, None))
                .unwrap()
        };
        let to_full = || MD054Config {
            inline: false,
            preferred_style: PreferredStyles::single(PreferredStyle::Full),
            ..Default::default()
        };
        let to_inline = || MD054Config {
            full: false,
            preferred_style: PreferredStyles::single(PreferredStyle::Inline),
            ..Default::default()
        };
        for flavor in [MarkdownFlavor::Pandoc, MarkdownFlavor::Quarto] {
            for definition in ["[id]: /p&amp;q\n{.red}\n", "[id]: /p&amp;q \"T\"\n  {#a}\n"] {
                // The link takes a definition of its own.
                let to_full_fixed = fixed(to_full(), &format!("[x](/p&q)\n\n{definition}"), flavor);
                assert!(!to_full_fixed.contains("[x][id]"), "{flavor:?} {to_full_fixed:?}");
                // A reference keeps its attributes.
                let content = format!("[x][id]\n\n{definition}");
                assert_eq!(fixed(to_inline(), &content, flavor), content, "{flavor:?}");
            }
            // Controls: a blank line between them.
            assert_eq!(
                fixed(to_full(), "[x](/p&q)\n\n[id]: /p&amp;q\n\n{.red}\n", flavor),
                "[x][id]\n\n[id]: /p&amp;q\n\n{.red}\n",
                "{flavor:?}"
            );
            assert_eq!(
                fixed(to_inline(), "[x][id]\n\n[id]: /p\n\n{.red}\n", flavor),
                "[x](/p)\n\n[id]: /p\n\n{.red}\n",
                "{flavor:?}"
            );
        }
        assert_eq!(
            fixed(to_inline(), "[x][id]\n\n[id]: /p\n{.red}\n", MarkdownFlavor::Standard),
            "[x](/p)\n\n[id]: /p\n{.red}\n"
        );
    }

    #[test]
    fn fix_leaves_a_link_alone_whose_destination_the_flavor_reads_differently() {
        let fixed = |config: MD054Config, content: &str, flavor| {
            MD054LinkImageStyle::from_config_struct(config)
                .fix(&LintContext::new(content, flavor, None))
                .unwrap()
        };
        let to_full = || MD054Config {
            inline: false,
            preferred_style: PreferredStyles::single(PreferredStyle::Full),
            ..Default::default()
        };
        let to_inline = || MD054Config {
            full: false,
            preferred_style: PreferredStyles::single(PreferredStyle::Inline),
            ..Default::default()
        };
        // Python-Markdown, kramdown and Pandoc read an inline title in
        // parentheses as part of the destination.
        for flavor in [
            MarkdownFlavor::MkDocs,
            MarkdownFlavor::Kramdown,
            MarkdownFlavor::Pandoc,
            MarkdownFlavor::Quarto,
        ] {
            for content in [
                "[x](url (title))\n\n[x]: /other\n",
                "![x](url (title))\n",
                // A bracket in a code span does not nest.
                "[`a[b`](url (title))\n",
            ] {
                assert_eq!(fixed(to_full(), content, flavor), content, "{flavor:?}");
            }
            // Control: a quoted title.
            assert_eq!(
                fixed(to_full(), "[x](url \"title\")\n", flavor),
                "[x][x]\n\n[x]: url \"title\"\n",
                "{flavor:?}"
            );
        }
        assert_eq!(
            fixed(to_full(), "[x](url (title))\n", MarkdownFlavor::Standard),
            "[x][x]\n\n[x]: url \"title\"\n"
        );
        // A reference resolves to its definition as the flavor reads it, which an
        // inline link written from CommonMark's reading would not repeat.
        for flavor in [MarkdownFlavor::MkDocs, MarkdownFlavor::Kramdown] {
            let content = "[x][u]\n\n[u]: /a\\*b\n";
            assert_eq!(fixed(to_inline(), content, flavor), content, "{flavor:?}");
        }
        let content = "[x][u]\n\n[u]: /url (title)\n";
        assert_eq!(fixed(to_inline(), content, MarkdownFlavor::Kramdown), content);
        // Controls: Python-Markdown reads a definition's title in parentheses,
        // and CommonMark drops the backslash.
        assert_eq!(
            fixed(to_inline(), content, MarkdownFlavor::MkDocs),
            "[x](/url \"title\")\n\n[u]: /url (title)\n"
        );
        assert_eq!(
            fixed(to_inline(), "[x][u]\n\n[u]: /a\\*b\n", MarkdownFlavor::Standard),
            "[x](/a*b)\n\n[u]: /a\\*b\n"
        );
        // Python-Markdown, kramdown and Pandoc read a title on the next line that
        // CommonMark leaves as paragraph text, so neither form reuses the
        // definition: a written-out link would drop the title, and a link that
        // has none would gain it.
        for title in ["\"A \"quoted\" title\"", "'it's'", "(a (b) c)"] {
            for flavor in [
                MarkdownFlavor::MkDocs,
                MarkdownFlavor::Kramdown,
                MarkdownFlavor::Pandoc,
                MarkdownFlavor::Quarto,
            ] {
                let content = format!("[x][u]\n\n[u]: /url\n{title}\n");
                assert_eq!(fixed(to_inline(), &content, flavor), content, "{flavor:?} {title}");
                let content = format!("[x](/url)\n\n[u]: /url\n{title}\n");
                assert!(
                    !fixed(to_full(), &content, flavor).starts_with("[x][u]"),
                    "{flavor:?} {title}"
                );
                // Control: a blank line ends the definition before the title.
                assert_eq!(
                    fixed(to_inline(), &format!("[x][u]\n\n[u]: /url\n\n{title}\n"), flavor),
                    format!("[x](/url)\n\n[u]: /url\n\n{title}\n"),
                    "{flavor:?} {title}"
                );
            }
            for flavor in [MarkdownFlavor::Pandoc, MarkdownFlavor::Quarto] {
                let content = format!("> [x][u]\n>\n> [u]: /url\n> {title}\n");
                assert_eq!(fixed(to_inline(), &content, flavor), content, "{flavor:?} {title}");
            }
            // Control: CommonMark reads no title there.
            assert_eq!(
                fixed(
                    to_inline(),
                    &format!("[x][u]\n\n[u]: /url\n{title}\n"),
                    MarkdownFlavor::Standard
                ),
                format!("[x](/url)\n\n[u]: /url\n{title}\n"),
                "{title}"
            );
        }
    }

    #[test]
    fn fix_keeps_the_definition_of_a_mkdocs_reference_it_restyles() {
        let fixed = |config: MD054Config, content: &str| {
            MD054LinkImageStyle::from_config_struct(config)
                .fix(&LintContext::new(content, MarkdownFlavor::MkDocs, None))
                .unwrap()
        };
        let to_full = || MD054Config {
            shortcut: false,
            collapsed: false,
            preferred_style: PreferredStyles::single(PreferredStyle::Full),
            ..Default::default()
        };
        let to_shortcut = || MD054Config {
            full: false,
            preferred_style: PreferredStyles::single(PreferredStyle::Shortcut),
            ..Default::default()
        };

        // A definition an inline link cannot reuse stays the definition of its own references.
        assert_eq!(
            fixed(to_full(), "See [u] and [u][].\n\n[u]: /a\\*b\n"),
            "See [u][u] and [u][u].\n\n[u]: /a\\*b\n"
        );
        assert_eq!(
            fixed(to_shortcut(), "[u][u]\n\n[u]: /url \"A&#10;B\"\n"),
            "[u]\n\n[u]: /url \"A&#10;B\"\n"
        );
        // Of two definitions for a label Python-Markdown reads the last, so neither is reused.
        let rule = rule_inline_disallowed();
        let content = "[text](/p&q)\n\n[u]: /p&q\n[u]: /other\n";
        let ctx = LintContext::new(content, MarkdownFlavor::MkDocs, None);
        assert_eq!(
            rule.fix(&ctx).unwrap(),
            "[text][text]\n\n[u]: /p&q\n[u]: /other\n\n[text]: /p&q\n"
        );
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        assert!(rule.fix(&ctx).unwrap().starts_with("[text][u]\n"));
        // Labels match trimmed and folded, and Python-Markdown also reads a
        // definition directly after a paragraph line.
        for content in [
            "[text](/p&q)\n\n[u]: /p&q\n[ U ]: /other\n",
            "[text](/p&q)\n\n[u]: /p&q\nText\n[u]: /other\n",
            "[text](/p&q)\n\n> [u]: /p&q\n> Text\n> [u]: /other\n",
            "[text](/p&q)\n\n[u]: /p&q\n\n- [u]: /other\n",
            "[text](/p&q)\n\n[u]: /p&q\n\n1. > [u]: /other\n",
            // Python-Markdown stores a label as written and looks it up with
            // whitespace collapsed, so `[a  b]` is never found.
            "[text](/p&q)\n\n[a  b]: /p&q\n",
            "[text](/p&q)\n\n[a\tb]: /p&q\n",
            "[text](/p&q)\n\n[ a ]: /p&q\n",
            // Python-Markdown knows no `1)` list marker, and reads no definition in HTML.
            "[text](/p&q)\n\n1) [u]: /p&amp;q\n",
            "[text](/p&q)\n\n> 1) [u]: /p&amp;q\n",
            "[text](/p&q)\n\n1) [u]: /p&amp;q\n\nText\n[u]: /other\n",
            // A marker after paragraph text opens no list, so a definition after a
            // marker is not reused.
            "[text](/p&q)\n\nHere is a list:\n- [u]: /p&amp;q\n",
            "[text](/p&q)\n\n1. [u]: /p&amp;q\n",
            "[text](/p&q)\n\n> [u]: /p&amp;q\n",
            "[text](/p&q)\n\n- a\n\n    [u]: /p&amp;q\n",
            // Python-Markdown may read a definition that CommonMark keeps in HTML
            // or a fence, so a second definition there makes the label ambiguous.
            "[text](/p&q)\n\n[u]: /p&amp;q\n\n<div markdown=\"1\">\n[u]: /other\n</div>\n",
            "[text](/p&q)\n\n[u]: /p&amp;q\n\n<DIV class=\"x\" Markdown>\n[u]: /other\n</DIV>\n",
            "[text](/p&q)\n\n[u]: /p&amp;q\n\n<span>\n[u]: /other\n</span>\n",
            "[text](/p&q)\n\n[u]: /p&amp;q\n\n  ~~~\n[u]: /other\n  ~~~\n",
            "[text](/p&q)\n\n[u]: /p&amp;q\n\n<!--\n[u]: /other\n-->\n",
            "[text](/p&q)\n\n[u]: /p&amp;q\n\n<div>\n[u]: /other\n</div>\n",
            // Python-Markdown keeps a `<div>` raw across blank lines.
            "[text](/p&q)\n\n<div>\n\n[u]: /p&amp;q\n\n</div>\n",
            // Python-Markdown reads no definition with a control character before its title.
            "[text](/p&q)\n\n[u]: /p&amp;q\u{b}\"ok\"\n",
            // Python-Markdown reads the whole next line as the title, inner quotes included.
            "[text](/p&q)\n\n[u]: /p&amp;q\n\"A \"quoted\" title\"\n",
        ] {
            let ctx = LintContext::new(content, MarkdownFlavor::MkDocs, None);
            let got = rule.fix(&ctx).unwrap();
            let rest = &content["[text](/p&q)".len()..];
            assert_eq!(got, format!("[text][text]{rest}\n[text]: /p&q\n"), "{content:?}");
        }
        let content = "[text](/p&q \"ok\")\n\n[u]: /p&amp;q\u{b}\"ok\"\n";
        let ctx = LintContext::new(content, MarkdownFlavor::MkDocs, None);
        assert_eq!(
            rule.fix(&ctx).unwrap(),
            "[text][text]\n\n[u]: /p&amp;q\u{b}\"ok\"\n\n[text]: /p&q \"ok\"\n"
        );
        let plain = LintContext::new("[text](/p&q)\n\n[a b]: /p&q\n", MarkdownFlavor::MkDocs, None);
        assert_eq!(rule.fix(&plain).unwrap(), "[text][a b]\n\n[a b]: /p&q\n");
        for content in [
            "[text](/p&q)\n\n   [u]: /p&amp;q\n",
            "[text](/p&q)\n\n[u]: /p&amp;q\n\"A\" title\n",
            "[text](/p&q)\n\n[u]: /p&amp;q\n\n<span>\n[v]: /other\n</span>\n",
            // A quote after the definition is a new block, not its title.
            "[text](/p&q)\n\n[u]: /p&amp;q\n> \"A quotation\"\n",
        ] {
            let ctx = LintContext::new(content, MarkdownFlavor::MkDocs, None);
            let rest = &content["[text](/p&q)".len()..];
            assert_eq!(rule.fix(&ctx).unwrap(), format!("[text][u]{rest}"), "{content:?}");
        }
        // Nor is a label defined only after paragraph text given to a new definition.
        let content = "[d]\n\n[d](/new)\n\nText\n[d]: /old\n";
        let ctx = LintContext::new(content, MarkdownFlavor::MkDocs, None);
        assert_eq!(
            rule.fix(&ctx).unwrap(),
            "[d]\n\n[d][d-2]\n\nText\n[d]: /old\n\n[d-2]: /new\n"
        );

        // A multi-line title on its own line is prose, and `[x]` keeps its definition.
        let rule = rule_inline_disallowed();
        let content = "[x]\n\n[x](/else)\n\n[x]: /u\n\"title\nmore\"\n";
        let ctx = LintContext::new(content, MarkdownFlavor::MkDocs, None);
        assert_eq!(
            rule.fix(&ctx).unwrap(),
            "[x]\n\n[x][x-2]\n\n[x]: /u\n\"title\nmore\"\n\n[x-2]: /else\n"
        );
        // So does a title line ending in a control character.
        let content = "[x]\n\n[x](/else)\n\n[x]: /u\n\"title\"\u{b}\n";
        let ctx = LintContext::new(content, MarkdownFlavor::MkDocs, None);
        assert_eq!(
            rule.fix(&ctx).unwrap(),
            "[x]\n\n[x][x-2]\n\n[x]: /u\n\"title\"\u{b}\n\n[x-2]: /else\n"
        );
    }
}

#[cfg(test)]
mod autolink_literal_tests {
    use super::*;
    fn rendered(source: &str) -> String {
        let mut output = String::new();
        pulldown_cmark::html::push_html(&mut output, pulldown_cmark::Parser::new(source));
        output
    }
    #[test]
    fn md054_autolink_conversions_preserve_literal_display_and_destination() {
        for rule in [
            MD054LinkImageStyle::new(false, false, false, true, false, true),
            MD054LinkImageStyle::new(false, false, true, false, false, false),
        ] {
            for value in [
                "https://example.org/a*b*c",
                "https://example.org/a`b`c",
                "https://example.org/a&copy;b",
                "https://example.org/a\\*b*c",
                "https://example.org/a\\(b)",
                "https://example.org/[b]",
                "a*b*c@example.org",
            ] {
                for ending in ["\n", "\r\n"] {
                    let source = format!("内容 <{value}>{ending}");
                    let ctx =
                        crate::lint_context::LintContext::new(&source, crate::config::MarkdownFlavor::Standard, None);
                    let fixed = rule.fix(&ctx).unwrap();
                    assert_ne!(fixed, source, "conversion remains available: {source}");
                    assert_eq!(rendered(&fixed), rendered(&source), "{source} -> {fixed}");
                    let ctx =
                        crate::lint_context::LintContext::new(&fixed, crate::config::MarkdownFlavor::Standard, None);
                    assert!(rule.check(&ctx).unwrap().is_empty(), "{fixed}");
                    assert_eq!(rule.fix(&ctx).unwrap(), fixed);
                }
            }
        }
    }
    #[test]
    fn md054_inline_url_style_round_trips_escaped_literal_labels() {
        let rule = MD054LinkImageStyle::new(false, false, false, false, false, true);
        let source = "<https://example.org/a*b*c>\n";
        let ctx = crate::lint_context::LintContext::new(source, crate::config::MarkdownFlavor::Standard, None);
        let fixed = rule.fix(&ctx).unwrap();
        assert_eq!(rendered(&fixed), rendered(source));
        let ctx = crate::lint_context::LintContext::new(&fixed, crate::config::MarkdownFlavor::Standard, None);
        assert!(rule.check(&ctx).unwrap().is_empty(), "{fixed}");
        assert_eq!(rule.fix(&ctx).unwrap(), fixed);
    }
    #[test]
    fn md054_preserves_authored_markdown_link_labels() {
        let rule = MD054LinkImageStyle::new(false, false, true, false, false, false);
        let source = "[*formatted* and `code`](https://example.org)\n";
        let ctx = crate::lint_context::LintContext::new(source, crate::config::MarkdownFlavor::Standard, None);
        let fixed = rule.fix(&ctx).unwrap();
        assert!(fixed.starts_with("[*formatted* and `code`]["));
        assert_eq!(rendered(&fixed), rendered(source));
    }
}

#[cfg(test)]
mod formatted_url_label_tests {
    use super::*;
    fn rendered(source: &str) -> String {
        let mut html = String::new();
        pulldown_cmark::html::push_html(
            &mut html,
            pulldown_cmark::Parser::new_ext(source, pulldown_cmark::Options::ENABLE_STRIKETHROUGH),
        );
        html
    }
    #[test]
    fn md054_formatted_url_labels_cannot_become_literal_autolinks() {
        let rule = MD054LinkImageStyle::new(true, false, false, false, false, false);
        for url in [
            "https://example.org/a*b*c",
            "https://example.org/a`b`c",
            "https://example.org/a~~b~~c",
            "https://example.org/?q=**bold**",
        ] {
            let source = format!("内容 [{url}]({url})\n");
            let ctx = crate::lint_context::LintContext::new(&source, crate::config::MarkdownFlavor::Standard, None);
            let warnings = rule.check(&ctx).unwrap();
            assert_eq!(warnings.len(), 1);
            assert!(warnings[0].fix.is_none(), "conversion would lose formatting: {source}");
            let fixed = rule.fix(&ctx).unwrap();
            assert_eq!(fixed, source);
            assert_eq!(rendered(&fixed), rendered(&source));
        }
    }
    #[test]
    fn md054_formatted_url_labels_use_inline_style() {
        let rule = MD054LinkImageStyle::new(false, false, false, true, false, false);
        let source = "[https://example.org/a*b*c](https://example.org/a*b*c)\n";
        let ctx = crate::lint_context::LintContext::new(source, crate::config::MarkdownFlavor::Standard, None);
        assert!(rule.check(&ctx).unwrap().is_empty());
        assert_eq!(rule.fix(&ctx).unwrap(), source);
    }
    #[test]
    fn md054_literal_url_labels_remain_convertible() {
        let rule = MD054LinkImageStyle::new(true, false, false, false, false, false);
        for (label, url) in [
            ("https://example.org/plain", "https://example.org/plain"),
            ("https://example.org/a_b_c", "https://example.org/a_b_c"),
            ("https://example.org/a*b", "https://example.org/a*b"),
            ("https://example.org/a\\*b\\*c", "https://example.org/a*b*c"),
        ] {
            let source = format!("[{label}]({url})\n");
            let ctx = crate::lint_context::LintContext::new(&source, crate::config::MarkdownFlavor::Standard, None);
            let fixed = rule.fix(&ctx).unwrap();
            assert_eq!(fixed, format!("<{url}>\n"));
            assert_eq!(rendered(&fixed), rendered(&source));
        }
    }
}

#[cfg(test)]
mod template_context_tests {
    use super::*;
    #[test]
    fn md054_template_strings_preserve_link_and_image_syntax() {
        let rule = MD054LinkImageStyle::new(false, false, true, false, false, false);
        for prefix in ["", "!"] {
            let literal = format!("{prefix}[literal](https://literal.example.org)");
            for (flavor, template) in [
                (
                    crate::config::MarkdownFlavor::Standard,
                    format!("{{{{ \"{literal}\" }}}}"),
                ),
                (
                    crate::config::MarkdownFlavor::Standard,
                    format!("{{% set value=\"{literal}\" %}}"),
                ),
                (
                    crate::config::MarkdownFlavor::Hugo,
                    format!("{{{{< note title=\"{literal}\" >}}}}"),
                ),
                (
                    crate::config::MarkdownFlavor::Hugo,
                    format!("{{{{% note title=`{literal}` %}}}}"),
                ),
                (
                    crate::config::MarkdownFlavor::Quarto,
                    format!("{{{{< note title=\"{literal}\" >}}}}"),
                ),
            ] {
                for ending in ["\n", "\r\n"] {
                    let source =
                        format!("Before {template} after {prefix}[visible](https://visible.example.org){ending}");
                    let ctx = crate::lint_context::LintContext::new(&source, flavor, None);
                    let warnings = rule.check(&ctx).unwrap();
                    assert_eq!(warnings.len(), 1, "{source}");
                    let fixed = rule.fix(&ctx).unwrap();
                    assert!(fixed.contains(&template), "{source} -> {fixed}");
                    assert!(!fixed.contains("[visible](https://visible.example.org)"));
                    assert!(
                        !fixed.contains("[literal]:"),
                        "literal-only references must not be appended: {fixed}"
                    );
                    let ctx = crate::lint_context::LintContext::new(&fixed, flavor, None);
                    assert!(rule.check(&ctx).unwrap().is_empty(), "{fixed}");
                    assert_eq!(rule.fix(&ctx).unwrap(), fixed);
                }
            }
        }
    }
    #[test]
    fn md054_template_code_inside_link_destinations_is_preserved() {
        let rule = MD054LinkImageStyle::new(false, false, true, false, false, false);
        for prefix in ["", "!"] {
            let source = format!(
                "{prefix}[literal](<{{{{ \"&amp;copy;\"|length }}}}>)\n\n[visible](https://visible.example.org)\n"
            );
            let ctx = crate::lint_context::LintContext::new(&source, crate::config::MarkdownFlavor::Standard, None);
            assert_eq!(rule.check(&ctx).unwrap().len(), 1);
            let fixed = rule.fix(&ctx).unwrap();
            assert!(fixed.starts_with(source.split("\n\n").next().unwrap()), "{fixed}");
            assert!(!fixed.contains("[literal]:"));
        }
    }
    #[test]
    fn md054_myst_comments_do_not_contribute_style_warnings_or_fixes() {
        let rule = MD054LinkImageStyle::new(false, false, true, false, false, false);
        for marker in ["%", "% ", "  %\t", "   % "] {
            for prefix in ["", "!"] {
                let comment = format!("{marker}{prefix}[literal](https://literal.example.org)");
                let source = format!("{comment}\n\n{prefix}[visible](https://visible.example.org)\n");
                let ctx = crate::lint_context::LintContext::new(&source, crate::config::MarkdownFlavor::MyST, None);
                assert_eq!(rule.check(&ctx).unwrap().len(), 1, "{source}");
                let fixed = rule.fix(&ctx).unwrap();
                assert!(fixed.starts_with(&comment), "{fixed}");
                assert!(!fixed.contains("[literal]:"));
                assert!(!fixed.contains("[visible](https://visible.example.org)"));
            }
        }
    }
    #[test]
    fn md054_disabled_rules_keep_framework_warning_filtering() {
        let rule = MD054LinkImageStyle::new(false, false, true, false, false, false);
        let source = "<!-- markdownlint-disable MD054 -->\n\n[text](https://example.org)\n";
        let ctx = crate::lint_context::LintContext::new(source, crate::config::MarkdownFlavor::Standard, None);
        assert!(ctx.is_rule_disabled("MD054", 3));
        // The framework filters disabled diagnostics; the planner withholds edits.
        let warnings = rule.check(&ctx).unwrap();
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].fix.is_none());
        assert_eq!(rule.fix(&ctx).unwrap(), source);
    }
}

#[cfg(test)]
mod template_reference_tests {
    use super::*;

    #[test]
    fn md054_template_reference_definitions_are_not_reused() {
        let rule = MD054LinkImageStyle::new(false, false, true, false, false, false);
        for prefix in ["", "!"] {
            for ending in ["\n", "\r\n"] {
                for hidden_url in ["https://example.org", "https://other.example.org"] {
                    for title in ["", " \"title\""] {
                        let template =
                            format!("{{% set unused=\"\n[reuse]: {hidden_url}\n\" %}}{{{{ unused|length }}}}")
                                .replace('\n', ending);
                        let source =
                            format!("{template}{ending}{ending}{prefix}[reuse](https://example.org{title}){ending}");
                        let ctx = crate::lint_context::LintContext::new(
                            &source,
                            crate::config::MarkdownFlavor::Standard,
                            None,
                        );
                        assert_eq!(rule.check(&ctx).unwrap().len(), 1);
                        let fixed = rule.fix(&ctx).unwrap();
                        assert!(fixed.starts_with(&template), "{fixed}");
                        assert!(
                            fixed.contains(&format!("{prefix}[reuse][reuse-2]")),
                            "{source} -> {fixed}"
                        );
                        assert!(
                            fixed.contains(&format!("[reuse-2]: https://example.org{title}")),
                            "{fixed}"
                        );
                        let ctx = crate::lint_context::LintContext::new(
                            &fixed,
                            crate::config::MarkdownFlavor::Standard,
                            None,
                        );
                        assert!(rule.check(&ctx).unwrap().is_empty(), "{fixed}");
                        assert_eq!(rule.fix(&ctx).unwrap(), fixed);
                    }
                }
            }
        }
    }

    #[test]
    fn md054_collapsed_and_shortcut_do_not_reuse_template_labels() {
        for rule in [
            MD054LinkImageStyle::new(false, true, false, false, false, false),
            MD054LinkImageStyle::new(false, false, false, false, true, false),
        ] {
            let source = "{% set unused=\"\n[reuse]: https://example.org\n\" %}{{ unused|length }}\n\n[reuse](https://example.org)\n";
            let ctx = crate::lint_context::LintContext::new(source, crate::config::MarkdownFlavor::Standard, None);
            // These styles cannot choose a different label without changing display text.
            assert!(rule.check(&ctx).unwrap()[0].fix.is_none());
            assert_eq!(rule.fix(&ctx).unwrap(), source);
        }
    }

    #[test]
    fn md054_real_prose_references_remain_reusable_after_templates() {
        let rule = MD054LinkImageStyle::new(false, false, true, false, false, false);
        let source = "{% set unused=\"\n[hidden]: https://example.org\n\" %}{{ unused|length }}\n\n[real]: https://example.org\n\n[reuse](https://example.org)\n";
        let ctx = crate::lint_context::LintContext::new(source, crate::config::MarkdownFlavor::Standard, None);
        assert_eq!(
            rule.fix(&ctx).unwrap(),
            source.replace("[reuse](https://example.org)", "[reuse][real]")
        );
    }
}

#[cfg(test)]
mod wrapped_reference_tests {
    use super::*;

    #[test]
    fn wrapped_definitions_do_not_retarget_links_or_add_titles() {
        let rule = MD054LinkImageStyle::new(false, false, true, false, false, false);
        for flavor in [
            crate::config::MarkdownFlavor::Standard,
            crate::config::MarkdownFlavor::MDX,
        ] {
            for source in [
                "[new](>)\n\n> [existing]:\n>   https://example.com\n",
                "[new](https://example.com)\n\n[existing]:\n  https://example.com \"Existing title\"\n",
                "[new](https://example.com)\n\n> [existing]:\n>   https://example.com\n>   \"Existing title\"\n",
            ] {
                let ctx = crate::lint_context::LintContext::new(source, flavor, None);
                let before = ctx.links().iter().find(|link| link.text == "new").unwrap();
                let fixed = rule.fix(&ctx).unwrap();
                let after = crate::lint_context::LintContext::new(&fixed, flavor, None);
                let link = after.links().iter().find(|link| link.text == "new").unwrap();
                assert_eq!(link.url, before.url, "{flavor:?}: {fixed}");
                assert_eq!(link.title, before.title, "{flavor:?}: {fixed}");
                assert!(rule.check(&after).unwrap().is_empty(), "{fixed}");
            }
        }
    }

    #[test]
    fn wrapped_definitions_can_be_reused_when_destination_and_title_match() {
        let rule = MD054LinkImageStyle::new(false, false, true, false, false, false);
        for prefix in ["", "> "] {
            for marker in ["", "!"] {
                let source = format!(
                    "{marker}[new](<a b.md> \"with title\")\n\n{prefix}[existing]:\n{prefix}  <a b.md>\n{prefix}  \"with title\"\n"
                );
                let ctx = crate::lint_context::LintContext::new(&source, crate::config::MarkdownFlavor::Standard, None);
                assert_eq!(
                    rule.fix(&ctx).unwrap(),
                    source.replace(
                        &format!("{marker}[new](<a b.md> \"with title\")"),
                        &format!("{marker}[new][existing]")
                    )
                );
            }
        }
    }
}
