//! Prefer visible literal Unicode characters over character references in prose.
use super::prose_guard;
use crate::config::MarkdownFlavor;
use crate::lint_context::LintContext;
use crate::rule::{Fix, FixCapability, LintError, LintResult, LintWarning, Rule, RuleCategory, Severity};
use crate::rule_config_serde::RuleConfig;
use crate::utils::parser_options::{document_events, rumdl_parser_options_for};
use pulldown_cmark::{Event, Options, Tag, TagEnd};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
struct MD099Config {
    /// Also report numeric character references.
    #[serde(default = "default_true")]
    pub(super) numeric: bool,
    /// Character references allowed as written, including the ampersand and semicolon.
    #[serde(default)]
    pub(super) allow: Vec<String>,
}

impl Default for MD099Config {
    fn default() -> Self {
        Self {
            numeric: true,
            allow: Vec::new(),
        }
    }
}

impl RuleConfig for MD099Config {
    const RULE_NAME: &'static str = "MD099";
}

#[derive(Debug, Clone, Default)]
pub struct MD099LiteralUnicode {
    config: MD099Config,
}

impl MD099LiteralUnicode {
    fn from_config_struct(config: MD099Config) -> Self {
        Self { config }
    }
}

/// The rule only suggests visible single characters. Combining marks, format
/// characters, controls, spaces, ASCII syntax and replacement characters remain
/// explicit in the source.
fn visible_character(decoded: &str) -> Option<char> {
    let mut chars = decoded.chars();
    let c = chars.next()?;
    if chars.next().is_some()
        || c.is_ascii()
        || matches!(c, '\u{fffd}' | '\u{2800}')
        || crate::utils::unicode::is_invisible_char(c)
    {
        return None;
    }
    static VISIBLE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^[\p{L}\p{N}\p{P}\p{S}]$").expect("valid Unicode category pattern"));
    VISIBLE.is_match(c.encode_utf8(&mut [0; 4])).then_some(c)
}

/// Compare actual rendered structure, not source offsets or event fragmentation:
/// reading a character reference can produce several adjacent text events.
fn rendered(content: &str, options: Options) -> String {
    let mut html = String::new();
    pulldown_cmark::html::push_html(&mut html, document_events(content, options).map(|(event, _)| event));
    html
}

/// Only isolated references receive fixes. A reference adjacent to punctuation
/// or an unbroken word can affect delimiter flanking or reference labels.
fn isolated(content: &str, start: usize, end: usize) -> bool {
    content[..start]
        .chars()
        .next_back()
        .is_none_or(|c| c.is_ascii_whitespace())
        && content[end..].chars().next().is_none_or(|c| c.is_ascii_whitespace())
}

impl Rule for MD099LiteralUnicode {
    fn name(&self) -> &'static str {
        "MD099"
    }

    fn description(&self) -> &'static str {
        "Prefer literal Unicode characters to character references"
    }

    fn category(&self) -> RuleCategory {
        RuleCategory::Other
    }

    fn should_skip(&self, ctx: &LintContext) -> bool {
        ctx.flavor != MarkdownFlavor::Standard || !ctx.content.contains('&')
    }

    fn check(&self, ctx: &LintContext) -> LintResult {
        if self.should_skip(ctx) {
            return Ok(Vec::new());
        }
        let content = ctx.content;
        let mut warnings = Vec::new();
        let protected = prose_guard::reference_ranges(ctx);
        let mut url_ranges = Vec::new();
        let mut offset = 0;
        for token in content.split_whitespace() {
            let start = offset + content[offset..].find(token).expect("token belongs to the document");
            offset = start + token.len();
            if prose_guard::url_like(token) {
                url_ranges.push(start..offset);
            }
        }
        let mut in_code = false;
        let options = rumdl_parser_options_for(content);
        for (event, span) in document_events(ctx.parser_input(), options) {
            match event {
                Event::Start(Tag::CodeBlock(_)) => in_code = true,
                Event::End(TagEnd::CodeBlock) => in_code = false,
                Event::Text(decoded) if !in_code => {
                    let raw = &content[span.clone()];
                    if !raw.starts_with('&') || !raw.ends_with(';') || raw == decoded.as_ref() {
                        continue;
                    }
                    if !self.config.numeric && raw.starts_with("&#")
                        || self.config.allow.iter().any(|entity| entity == raw)
                    {
                        continue;
                    }
                    let Some(c) = visible_character(&decoded) else { continue };
                    let (line, column) = ctx.offset_to_line_col(span.start);
                    if ctx
                        .line_info(line)
                        .is_some_and(|info| info.in_front_matter || info.in_html_block)
                        || prose_guard::in_ranges(&protected, span.start)
                        || prose_guard::in_ranges(&url_ranges, span.start)
                        || ctx.is_in_link(span.start)
                        || ctx.is_in_bare_url(span.start)
                        || ctx.is_in_html_tag(span.start)
                        || ctx.is_in_math_span(span.start)
                        || ctx.is_in_code_span_byte_with_or_without_math(span.start)
                    {
                        continue;
                    }
                    let (_, end_column) = ctx.offset_to_line_col(span.end);
                    let fix = isolated(content, span.start, span.end).then(|| Fix::new(span, c.to_string()));
                    warnings.push(LintWarning {
                        rule_name: Some(self.name().to_owned()),
                        severity: Severity::Warning,
                        line,
                        column,
                        end_line: line,
                        end_column,
                        message: format!("Use literal Unicode character '{c}' instead of {raw}"),
                        fix,
                    });
                }
                _ => {}
            }
        }
        // Perform one linear batch validation in both the standard parser and
        // CommonMark. If either reader changes, keep the diagnostics but clear
        // the fixes. Isolated references cannot change a neighboring delimiter's
        // flanking; non-isolated references never carry an edit.
        if warnings.iter().any(|w| w.fix.is_some()) {
            let fixed =
                crate::utils::fix_utils::apply_warning_fixes(content, &warnings).map_err(LintError::FixFailed)?;
            if rendered(content, Options::empty()) != rendered(&fixed, Options::empty())
                || rendered(content, options) != rendered(&fixed, rumdl_parser_options_for(&fixed))
            {
                for warning in &mut warnings {
                    warning.fix = None;
                }
            }
        }
        Ok(warnings)
    }

    fn fix_capability(&self) -> FixCapability {
        FixCapability::ConditionallyFixable
    }

    fn fix(&self, ctx: &LintContext) -> Result<String, LintError> {
        let warnings = crate::utils::fix_utils::filter_warnings_by_inline_config(
            self.check(ctx)?,
            ctx.inline_config(),
            self.name(),
        );
        crate::utils::fix_utils::apply_warning_fixes(ctx.content, &warnings).map_err(LintError::FixFailed)
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    crate::impl_rule_config_methods!(MD099Config);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(content: &str) -> (Vec<LintWarning>, String) {
        let rule = MD099LiteralUnicode::default();
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        (rule.check(&ctx).unwrap(), rule.fix(&ctx).unwrap())
    }

    #[test]
    fn fix_honors_inline_disable_on_an_individual_entity() {
        let content = "Keep &copy; as written. <!-- rumdl-disable-line MD099 -->\n\nAlso &uarr; here.\n";
        let (warnings, fixed) = check(content);
        assert_eq!(warnings.len(), 2);
        assert_eq!(
            fixed,
            "Keep &copy; as written. <!-- rumdl-disable-line MD099 -->\n\nAlso ↑ here.\n"
        );
    }

    #[test]
    fn visible_named_numeric_and_hex_references_are_fixed() {
        let (warnings, fixed) = check("Press &uarr; or &#8595; or &#x2192; now.\n");
        assert_eq!(warnings.len(), 3);
        assert_eq!(fixed, "Press ↑ or ↓ or → now.\n");
    }

    #[test]
    fn syntax_and_invisible_characters_are_not_reported() {
        let content =
            "&lt; &amp; &nbsp; &shy; &zwj; &#42; &#x200b; &NotEqualTilde; &#xFE0F; &#x3164; &#x2800; &unknown;\n";
        let (warnings, fixed) = check(content);
        assert!(warnings.is_empty());
        assert_eq!(fixed, content);
    }

    #[test]
    fn delimiter_flanking_changes_are_report_only() {
        let content = "*&eacute;*x and &copy; copyright.\n";
        let (warnings, fixed) = check(content);
        assert_eq!(warnings.len(), 2);
        assert!(warnings[0].fix.is_none());
        assert_eq!(fixed, "*&eacute;*x and © copyright.\n");
        assert_eq!(rendered(content, Options::empty()), rendered(&fixed, Options::empty()));
    }

    #[test]
    fn display_math_is_not_prose() {
        let source = "$$\n&copy;\n$$\n\nOutside &copy; here.\n";
        let (warnings, fixed) = check(source);
        assert_eq!(warnings.len(), 1);
        assert_eq!(warnings[0].line, 5);
        assert_eq!(fixed, "$$\n&copy;\n$$\n\nOutside © here.\n");
    }

    #[test]
    fn ignores_code_urls_link_labels_html_and_metadata() {
        let content = "---\nname: &copy;\n---\n\n`&copy;`\n\n```\n&copy;\n```\n\n    &copy;\n\n[&copy;](https://example.com/&copy;)\n\nhttps://example.com/&copy;\n\n<div>&copy;</div>\n\nVisible &copy; here.\n";
        let (warnings, fixed) = check(content);
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert_eq!(fixed, content.replace("Visible &copy; here.", "Visible © here."));
    }

    #[test]
    fn unresolved_labels_cannot_become_links_with_an_individual_fix() {
        let content = "[a &copy; &uarr; b]\n\n[a © &uarr; b]: /u\n\nPlain &copy; text.\n";
        let (warnings, fixed) = check(content);
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert_eq!(fixed, content.replace("Plain &copy; text.", "Plain © text."));
        assert_eq!(rendered(content, Options::empty()), rendered(&fixed, Options::empty()));
    }

    #[test]
    fn excludes_www_autolinks_and_escaped_ampersands() {
        let content = "www.example.com/&copy; WWW.example.com/&copy; \\&copy;\n";
        assert!(check(content).0.is_empty());
    }

    #[test]
    fn honors_numeric_and_allow_configuration() {
        let rule = MD099LiteralUnicode::from_config_struct(MD099Config {
            numeric: false,
            allow: vec!["&copy;".to_owned()],
        });
        let ctx = LintContext::new("&copy; &#8595; &uarr;\n", MarkdownFlavor::Standard, None);
        assert_eq!(rule.fix(&ctx).unwrap(), "&copy; &#8595; ↑\n");
    }
}
