use super::*;
use crate::config::MarkdownFlavor;
use crate::lint_context::LintContext;
use indoc::indoc;

#[test]
fn sentence_pack_keeps_non_prose_length_checks() {
    let rule = MD013LineLength::from_config_struct(MD013Config {
        reflow: true,
        reflow_mode: ReflowMode::SentencePack,
        line_length: crate::types::LineLength::new(15),
        code_blocks: true,
        headings: true,
        tables: true,
        strict: true,
        ..Default::default()
    });
    for input in [
        "# This heading is longer than the configured budget.\n",
        "```\nThis code block is longer than the configured budget.\n```\n",
        "| This table cell is longer than the budget. |\n| --- |\n",
    ] {
        let ctx = LintContext::new(input, MarkdownFlavor::Standard, None);
        let warnings = rule.check(&ctx).unwrap();
        assert!(!warnings.is_empty(), "non-prose must still be checked: {input:?}");
        assert!(warnings.iter().all(|warning| warning.fix.is_none()));
        assert_eq!(rule.fix(&ctx).unwrap(), input);
    }
}

#[test]
fn sentence_pack_requires_reflow_to_be_enabled() {
    let rule = MD013LineLength::from_config_struct(MD013Config {
        reflow: false,
        reflow_mode: ReflowMode::SentencePack,
        line_length: crate::types::LineLength::new(15),
        strict: true,
        ..Default::default()
    });
    let input = "This sentence is longer than the configured budget.\n";
    let ctx = LintContext::new(input, MarkdownFlavor::Standard, None);
    assert!(!rule.check(&ctx).unwrap().is_empty());
    assert_eq!(rule.fix(&ctx).unwrap(), input);
}

#[test]
fn sentence_pack_inline_configuration() {
    let rule = MD013LineLength::from_config_struct(MD013Config::default());
    let input = "<!-- rumdl-configure-file {\"MD013\": {\"reflow\": true, \"reflow_mode\": \"sentence-pack\", \"line_length\": 80}} -->\n\nFirst one.\nSecond one.\n";
    let expected = input.replace("First one.\nSecond one.", "First one. Second one.");
    let ctx = LintContext::new(input, MarkdownFlavor::Standard, None);
    assert!(!rule.check(&ctx).unwrap().is_empty());
    assert_eq!(rule.fix(&ctx).unwrap(), expected);
    let fixed = LintContext::new(&expected, MarkdownFlavor::Standard, None);
    assert!(rule.check(&fixed).unwrap().is_empty());
}

#[test]
fn inline_reflow_mode_accepts_all_spellings() {
    let rule = MD013LineLength::from_config_struct(MD013Config::default());
    for key in ["reflow_mode", "reflow-mode"] {
        for spelling in ["sentence-per-line", "sentence_per_line"] {
            let input = format!(
                "<!-- rumdl-configure-file {{\"MD013\": {{\"reflow\": true, \"{key}\": \"{spelling}\"}}}} -->\n\nFirst one. Second one.\n"
            );
            let ctx = LintContext::new(&input, MarkdownFlavor::Standard, None);
            let warnings = rule.check(&ctx).unwrap();
            assert!(
                warnings.iter().any(|w| w.message.contains("one sentence per line")),
                "{key}={spelling}: {warnings:?}"
            );
        }
    }
}

#[test]
fn test_code_spans_false_exempts_unbreakable_inline_code() {
    use crate::types::LineLength;

    // Issue #677: after reflow, a paragraph can leave a line that is a single long
    // inline code span (which cannot be wrapped). With code-spans = false it is not
    // reported; by default (true) it still is.
    let span =
        "a slkdjfhal ksdhflka sdhf alksdjh falksdjhf alksjdhf alksdj fhalksdj falksdj flaksdjh flaksdjh flaksdjf";
    let content = format!("`{span}`"); // single inline code span, with internal spaces
    assert!(content.chars().count() > 90);

    let checked = MD013Config {
        line_length: LineLength::new(90),
        code_spans: true,
        ..Default::default()
    };
    let ctx = LintContext::new(&content, MarkdownFlavor::Standard, None);
    let warnings = MD013LineLength::from_config_struct(checked).check(&ctx).unwrap();
    assert_eq!(warnings.len(), 1, "flagged by default: {warnings:?}");

    let exempt = MD013Config {
        line_length: LineLength::new(90),
        code_spans: false,
        ..Default::default()
    };
    let ctx = LintContext::new(&content, MarkdownFlavor::Standard, None);
    let warnings = MD013LineLength::from_config_struct(exempt).check(&ctx).unwrap();
    assert!(warnings.is_empty(), "exempt when code-spans = false: {warnings:?}");
}

#[test]
fn test_code_spans_false_still_flags_long_prose() {
    use crate::types::LineLength;

    // A line that is too long because of prose (not just a code span) is still
    // flagged even with code-spans = false.
    let content = "This is ordinary prose that runs well past the configured line length limit `x` here.";
    assert!(content.chars().count() > 80);
    let config = MD013Config {
        line_length: LineLength::new(80),
        code_spans: false,
        ..Default::default()
    };
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let warnings = MD013LineLength::from_config_struct(config).check(&ctx).unwrap();
    assert_eq!(warnings.len(), 1, "prose overflow is still flagged: {warnings:?}");
}

#[test]
fn test_default_config() {
    let rule = MD013LineLength::default();
    assert_eq!(rule.config.line_length.get(), 80);
    assert!(rule.config.code_blocks); // Default is true
    assert!(!rule.config.tables); // Default is false (changed to prevent conflicts with MD060)
    assert!(rule.config.headings); // Default is true
    assert!(!rule.config.strict);
}

#[test]
fn test_custom_config() {
    let rule = MD013LineLength::new(100, true, true, false, true);
    assert_eq!(rule.config.line_length.get(), 100);
    assert!(rule.config.code_blocks);
    assert!(rule.config.tables);
    assert!(!rule.config.headings);
    assert!(rule.config.strict);
}

#[test]
fn test_basic_line_length_violation() {
    let rule = MD013LineLength::new(50, false, false, false, false);
    let content = "This is a line that is definitely longer than fifty characters and should trigger a warning.";
    let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    assert_eq!(result.len(), 1);
    assert!(result[0].message.contains("Line length"));
    assert!(result[0].message.contains("exceeds 50 characters"));
}

#[test]
fn test_no_violation_under_limit() {
    let rule = MD013LineLength::new(100, false, false, false, false);
    let content = "Short line.\nAnother short line.";
    let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    assert_eq!(result.len(), 0);
}

#[test]
fn test_multiple_violations() {
    let rule = MD013LineLength::new(30, false, false, false, false);
    let content =
        "This line is definitely longer than thirty chars.\nThis is also a line that exceeds the limit.\nShort line.";
    let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    assert_eq!(result.len(), 2);
    assert_eq!(result[0].line, 1);
    assert_eq!(result[1].line, 2);
}

#[test]
fn test_no_lint_front_matter() {
    let rule = MD013LineLength::new(80, false, false, false, false);

    // YAML front matter with long lines should NOT be flagged
    let content = "---\ntitle: This is a very long title that exceeds eighty characters and should not trigger MD013\nauthor: Another very long line in YAML front matter that exceeds the eighty character limit\n---\n\n# Heading\n\nThis is a very long line in actual content that exceeds eighty characters and SHOULD trigger MD013.\n";

    let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    // Should only flag the content line, not front matter lines
    assert_eq!(result.len(), 1);
    assert_eq!(result[0].line, 8); // The actual content line

    // Also test with TOML front matter
    let content_toml = "+++\ntitle = \"This is a very long title in TOML that exceeds eighty characters and should not trigger MD013\"\nauthor = \"Another very long line in TOML front matter that exceeds the eighty character limit\"\n+++\n\n# Heading\n\nThis is a very long line in actual content that exceeds eighty characters and SHOULD trigger MD013.\n";

    let ctx_toml = LintContext::new(content_toml, crate::config::MarkdownFlavor::Standard, None);
    let result_toml = rule.check(&ctx_toml).unwrap();

    // Should only flag the content line, not TOML front matter lines
    assert_eq!(result_toml.len(), 1);
    assert_eq!(result_toml[0].line, 8); // The actual content line
}

#[test]
fn test_code_blocks_exemption() {
    // With code_blocks = false, code blocks should be skipped
    let rule = MD013LineLength::new(30, false, false, false, false);
    let content = "```\nThis is a very long line inside a code block that should be ignored.\n```";
    let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    assert_eq!(result.len(), 0);
}

#[test]
fn test_code_blocks_not_exempt_when_configured() {
    // With code_blocks = true, code blocks should be checked
    let rule = MD013LineLength::new(30, true, false, false, false);
    let content = "```\nThis is a very long line inside a code block that should NOT be ignored.\n```";
    let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    assert!(!result.is_empty());
}

#[test]
fn test_heading_checked_when_enabled() {
    let rule = MD013LineLength::new(30, false, false, true, false);
    let content = "# This is a very long heading that would normally exceed the limit";
    let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    assert_eq!(result.len(), 1);
}

#[test]
fn test_heading_exempt_when_disabled() {
    let rule = MD013LineLength::new(30, false, false, false, false);
    let content = "# This is a very long heading that should trigger a warning";
    let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    assert_eq!(result.len(), 0);
}

#[test]
fn test_table_checked_when_enabled() {
    let rule = MD013LineLength::new(30, false, true, false, false);
    let content = "| This is a very long table header | Another long column header |\n|-----------------------------------|-------------------------------|";
    let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    // Header row has spaces and prefix exceeds limit → flagged.
    // Delimiter row has no spaces (one continuous token) → trailing-word forgiveness applies.
    assert_eq!(result.len(), 1);
    assert_eq!(result[0].line, 1);
}

#[test]
fn test_issue_78_tables_after_fenced_code_blocks() {
    // Test for GitHub issue #78 - tables with tables=false after fenced code blocks
    let rule = MD013LineLength::new(20, false, false, false, false); // tables=false
    let content = r#"# heading

```plain
some code block longer than 20 chars length
```

this is a very long line

| column A | column B |
| -------- | -------- |
| `var` | `val` |
| value 1 | value 2 |

correct length line"#;
    let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    // Should only flag line 7 ("this is a very long line"), not the table lines
    assert_eq!(result.len(), 1, "Should only flag 1 line (the non-table long line)");
    assert_eq!(result[0].line, 7, "Should flag line 7");
    assert!(result[0].message.contains("24 exceeds 20"));
}

#[test]
fn test_issue_78_tables_with_inline_code() {
    // Test that tables with inline code (backticks) are properly detected as tables
    let rule = MD013LineLength::new(20, false, false, false, false); // tables=false
    let content = r#"| column A | column B |
| -------- | -------- |
| `var with very long name` | `val exceeding limit` |
| value 1 | value 2 |

This line has extra words that exceed the limit even after trailing-word forgiveness"#;
    let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    // Should only flag the last line, not the table lines
    assert_eq!(result.len(), 1, "Should only flag the non-table line");
    assert_eq!(result[0].line, 6, "Should flag line 6");
}

#[test]
fn test_issue_78_indented_code_blocks() {
    // Test with indented code blocks instead of fenced
    // Indented code blocks require 4 spaces of indentation (CommonMark spec)
    let rule = MD013LineLength::new(20, false, false, false, false); // tables=false, code_blocks=false
    // Use raw string with actual 4 spaces for indented code block on line 3
    let content = "# heading

    some code block longer than 20 chars length

this is a very long line

| column A | column B |
| -------- | -------- |
| value 1 | value 2 |

correct length line";
    let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    // Should only flag line 5 ("this is a very long line"), not the table lines
    // Line 3 is an indented code block (4 spaces) so it's skipped when code_blocks=false
    assert_eq!(result.len(), 1, "Should only flag 1 line (the non-table long line)");
    assert_eq!(result[0].line, 5, "Should flag line 5");
}

#[test]
fn test_url_exemption() {
    let rule = MD013LineLength::new(30, false, false, false, false);
    let content = "https://example.com/this/is/a/very/long/url/that/exceeds/the/limit";
    let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    assert_eq!(result.len(), 0);
}

#[test]
fn test_image_reference_exemption() {
    let rule = MD013LineLength::new(30, false, false, false, false);
    let content = "![This is a very long image alt text that exceeds limit][reference]";
    let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    assert_eq!(result.len(), 0);
}

#[test]
fn test_link_reference_exemption() {
    let rule = MD013LineLength::new(30, false, false, false, false);
    let content = "[reference]: https://example.com/very/long/url/that/exceeds/limit";
    let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    assert_eq!(result.len(), 0);
}

#[test]
fn test_strict_mode() {
    let rule = MD013LineLength::new(30, false, false, false, true);
    let content = "https://example.com/this/is/a/very/long/url/that/exceeds/the/limit";
    let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    // In strict mode, even URLs trigger warnings
    assert_eq!(result.len(), 1);
}

#[test]
fn test_blockquote_wrappable_text_is_flagged() {
    let rule = MD013LineLength::new(30, false, false, false, false);
    // Blockquote with wrappable text — the text before the last word exceeds the limit
    let content = "> This is a very long line inside a blockquote that should be flagged.";
    let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    // Blockquotes with wrappable text should be flagged (matches markdownlint behavior)
    assert_eq!(result.len(), 1);
}

#[test]
fn test_setext_heading_underline_exemption() {
    let rule = MD013LineLength::new(30, false, false, false, false);
    let content = "Heading\n========================================";
    let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    // The underline should be exempt
    assert_eq!(result.len(), 0);
}

#[test]
fn test_no_fix_without_reflow() {
    let rule = MD013LineLength::new(60, false, false, false, false);
    let content = "This line has trailing whitespace that makes it too long      ";
    let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    assert_eq!(result.len(), 1);
    // Without reflow, no fix is provided
    assert!(result[0].fix.is_none());

    // Fix method returns content unchanged
    let fixed = rule.fix(&ctx).unwrap();
    assert_eq!(fixed, content);
}

#[test]
fn test_character_vs_byte_counting() {
    // Use strict mode to test pure character counting without trailing-word forgiveness
    let rule = MD013LineLength::new(10, false, false, false, true);
    // Unicode characters should count as 1 character each
    let content = "你好世界这是测试文字超过限制"; // 14 characters
    let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    assert_eq!(result.len(), 1);
    assert_eq!(result[0].line, 1);
}

#[test]
fn test_empty_content() {
    let rule = MD013LineLength::default();
    let ctx = LintContext::new("", crate::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    assert_eq!(result.len(), 0);
}

#[test]
fn test_excess_range_calculation() {
    // Use strict mode to test range calculation without trailing-word forgiveness
    let rule = MD013LineLength::new(10, false, false, false, true);
    let content = "12345678901234567890"; // 20 chars, limit is 10
    let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    assert_eq!(result.len(), 1);
    // The warning should highlight from character 11 onwards
    assert_eq!(result[0].column, 11);
    assert_eq!(result[0].end_column, 21);
}

#[test]
fn test_html_block_exemption() {
    let rule = MD013LineLength::new(30, false, false, false, false);
    let content = "<div>\nThis is a very long line inside an HTML block that should be ignored.\n</div>";
    let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    // HTML blocks should be exempt
    assert_eq!(result.len(), 0);
}

#[test]
fn test_mixed_content() {
    // code_blocks=false, tables=false, headings=false (all skipped/exempt)
    let rule = MD013LineLength::new(30, false, false, false, false);
    let content = r#"# This heading is very long but should be exempt

This regular paragraph line is too long and should trigger.

```
Code block line that is very long but exempt.
```

| Table | With very long content |
|-------|------------------------|

Another long line that should trigger a warning."#;

    let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    // Should have warnings for the two regular paragraph lines only
    assert_eq!(result.len(), 2);
    assert_eq!(result[0].line, 3);
    assert_eq!(result[1].line, 12);
}

#[test]
fn test_fix_without_reflow_preserves_content() {
    let rule = MD013LineLength::new(50, false, false, false, false);
    let content = "Line 1\nThis line has trailing spaces and is too long      \nLine 3";
    let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);

    // Without reflow, content is unchanged
    let fixed = rule.fix(&ctx).unwrap();
    assert_eq!(fixed, content);
}

#[test]
fn test_content_detection() {
    let rule = MD013LineLength::default();

    // Use a line longer than default line_length (80) to ensure it's not skipped
    let long_line = "a".repeat(100);
    let ctx = LintContext::new(&long_line, crate::config::MarkdownFlavor::Standard, None);
    assert!(!rule.should_skip(&ctx)); // Should not skip processing when there's long content

    let empty_ctx = LintContext::new("", crate::config::MarkdownFlavor::Standard, None);
    assert!(rule.should_skip(&empty_ctx)); // Should skip processing when content is empty
}

#[test]
fn test_rule_metadata() {
    let rule = MD013LineLength::default();
    assert_eq!(rule.name(), "MD013");
    assert_eq!(rule.description(), "Line length should not be excessive");
    assert_eq!(rule.category(), RuleCategory::Whitespace);
}

#[test]
fn test_url_embedded_in_text() {
    let rule = MD013LineLength::new(50, false, false, false, false);

    // 79 chars, limit 50 — flagged (actual length used, no URL stripping)
    let content = "Check the docs at https://example.com/very/long/url/that/exceeds/limit for info";
    let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    assert_eq!(result.len(), 1);
}

#[test]
fn test_multiple_urls_in_line() {
    let rule = MD013LineLength::new(50, false, false, false, false);

    // 77 chars, limit 50 — flagged (actual length used, no URL stripping)
    let content = "See https://first-url.com/long and https://second-url.com/also/very/long here";
    let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);

    let result = rule.check(&ctx).unwrap();

    assert_eq!(result.len(), 1);
}

#[test]
fn test_markdown_link_with_long_url() {
    let rule = MD013LineLength::new(50, false, false, false, false);

    // 95 chars, limit 50. Text-only: "Check the [documentation] for details" = 38 chars.
    // Since URL removal brings line within limit, the warning is suppressed.
    let content = "Check the [documentation](https://example.com/very/long/path/to/documentation/page) for details";
    let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    assert_eq!(result.len(), 0);
}

#[test]
fn test_line_too_long_even_without_urls() {
    let rule = MD013LineLength::new(50, false, false, false, false);

    // Line that's too long even after URL exclusion
    let content = "This is a very long line with lots of text and https://url.com that still exceeds the limit";
    let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    // Should flag because even with URL placeholder, line is too long
    assert_eq!(result.len(), 1);
}

#[test]
fn test_strict_mode_counts_urls() {
    let rule = MD013LineLength::new(50, false, false, false, true); // strict=true

    // Same line that passes in non-strict mode
    let content = "Check the docs at https://example.com/very/long/url/that/exceeds/limit for info";
    let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    // In strict mode, should flag because full URL is counted
    assert_eq!(result.len(), 1);
}

#[test]
fn test_trailing_link_forgiven_in_non_strict() {
    let rule = MD013LineLength::new(80, false, false, false, false);

    // 119 chars, but the text before the trailing link token fits within 80 chars.
    // "For more information, see the [CommonMark " = 42 chars → under 80
    let content = r#"For more information, see the [CommonMark specification](https://spec.commonmark.org/0.30/#link-reference-definitions)."#;
    let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    // Not flagged: the trailing token is what pushes it over the limit
    assert_eq!(result.len(), 0);
}

#[test]
fn test_trailing_link_flagged_in_strict() {
    let rule = MD013LineLength::new(80, false, false, false, true); // strict=true

    let content = r#"For more information, see the [CommonMark specification](https://spec.commonmark.org/0.30/#link-reference-definitions)."#;
    let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    // In strict mode, the full line length is checked — flagged
    assert_eq!(result.len(), 1);
}

#[test]
fn test_warning_reports_actual_length() {
    // Verify that the warning message reports the actual line length, not a reduced URL-stripped length
    let rule = MD013LineLength::new(50, false, false, false, false);
    let content = "This line has a URL https://example.com/long/url and trailing text here";
    let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    assert_eq!(result.len(), 1);
    // Should report actual length (71), not a URL-stripped length
    assert!(
        result[0].message.contains("71"),
        "Expected actual length 71 in message: {}",
        result[0].message
    );
}

// =============================================================================
// Trailing-word forgiveness tests (issue #393, markdownlint non-strict parity)
// =============================================================================

#[test]
fn test_issue_393_list_item_with_link_chain() {
    // Original issue: list item with chained markdown links has no breakable position
    let rule = MD013LineLength::new(99, false, false, false, false);
    let content =
        "- [@kevinsuttle](https://kevinsuttle.com/)/[macOS-Defaults](https://github.com/kevinSuttle/macOS-Defaults)";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    // 106 chars, but everything after "- " is a single non-whitespace token.
    // After trailing-word replacement: "- #" = 3 chars → under 99
    assert_eq!(result.len(), 0);
}

#[test]
fn test_single_long_token_no_spaces() {
    let rule = MD013LineLength::new(50, false, false, false, false);
    let content = "ThisIsASingleVeryLongTokenWithNoSpacesAtAllThatExceedsLimit";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    // No whitespace at all → entire line is one token → check_length = 1
    assert_eq!(result.len(), 0);
}

#[test]
fn test_single_long_token_in_strict_mode() {
    let rule = MD013LineLength::new(50, false, false, false, true); // strict
    let content = "ThisIsASingleVeryLongTokenWithNoSpacesAtAllThatExceedsLimit";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    // In strict mode, no trailing-word forgiveness
    assert_eq!(result.len(), 1);
}

#[test]
fn test_list_item_with_single_long_token() {
    let rule = MD013LineLength::new(50, false, false, false, false);
    let content = "- ThisIsAVeryLongListItemTokenThatExceedsTheLimitButCannotBeBroken";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    // After "- " the rest is a single token → "- #" = 3 chars
    assert_eq!(result.len(), 0);
}

#[test]
fn test_trailing_url_forgiven() {
    let rule = MD013LineLength::new(50, false, false, false, false);
    let content = "short text https://github.com/kevinSuttle/macOS-Defaults/really/long/path";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    // "short text " = 11 chars → check_length = 12 → under 50
    assert_eq!(result.len(), 0);
}

#[test]
fn test_trailing_url_flagged_when_prefix_exceeds_limit() {
    let rule = MD013LineLength::new(50, false, false, false, false);
    let content = "This text is already very long before the URL even starts here https://example.com";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    // "This text is already very long before the URL even starts here " = 63 chars
    // check_length = 63 + 1 = 64 → over 50 → flagged
    assert_eq!(result.len(), 1);
}

#[test]
fn test_bold_link_forgiven() {
    let rule = MD013LineLength::new(50, false, false, false, false);
    let content = "**[Bold link text](https://github.com/kevinSuttle/macOS-Defaults/really/long/path)**";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    // Last whitespace is before "text](...)**"
    // "**[Bold link " = 13 chars → check_length = 14 → under 50
    assert_eq!(result.len(), 0);
}

#[test]
fn test_links_with_text_between_suppressed_when_text_short() {
    let rule = MD013LineLength::new(50, false, false, false, false);
    let content =
        "See [Link One](https://example.com/long/path) and also [Link Two](https://example.com/long/path) here";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    // Text-only: "See [Link One] and also [Link Two] here" = 40 chars, under 50.
    // URLs account for the excess, so the warning is suppressed.
    assert_eq!(result.len(), 0);
}

#[test]
fn test_blockquote_ending_with_url_forgiven() {
    let rule = MD013LineLength::new(50, false, false, false, false);
    let content = "> See https://github.com/kevinSuttle/macOS-Defaults/really/long/path";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    // "> See " = 6 chars → check_length = 7 → under 50
    assert_eq!(result.len(), 0);
}

#[test]
fn test_blockquote_with_wrappable_text_flagged() {
    let rule = MD013LineLength::new(50, false, false, false, false);
    let content = "> This is a very long blockquote line with lots of wrappable text that exceeds the limit easily";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    // Even after trailing-word replacement, the prefix exceeds 50 → flagged
    assert_eq!(result.len(), 1);
}

#[test]
fn test_link_ref_definition_exempt_in_strict_mode() {
    let rule = MD013LineLength::new(50, false, false, false, true); // strict=true
    let content = "[reference]: https://example.com/very/long/url/that/exceeds/the/configured/limit";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    // Reference definitions are always exempt, even in strict mode
    assert_eq!(result.len(), 0);
}

#[test]
fn test_link_ref_definition_exempt_in_non_strict_mode() {
    let rule = MD013LineLength::new(50, false, false, false, false);
    let content = "[reference]: https://example.com/very/long/url/that/exceeds/the/configured/limit";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    assert_eq!(result.len(), 0);
}

// =============================================================================
// Issue #528: link reference definitions with titles should be exempt
// =============================================================================

#[test]
fn test_link_ref_definition_with_double_quoted_title_exempt() {
    let rule = MD013LineLength::new(50, false, false, false, false);
    let content = r#"[polars.expr.qcut]: https://docs.pola.rs/api/python/stable/reference/expressions/api/polars.Expr.qcut.html "Bin continuous values into discrete categories based on their quantiles.""#;
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    assert!(
        result.is_empty(),
        "Link ref definition with double-quoted title should be exempt, got: {result:?}"
    );
}

#[test]
fn test_link_ref_definition_with_single_quoted_title_exempt() {
    let rule = MD013LineLength::new(50, false, false, false, false);
    let content = "[reference]: https://example.com/very/long/url/that/exceeds/the/configured/limit 'A single-quoted title that makes the line even longer'";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    assert!(
        result.is_empty(),
        "Link ref definition with single-quoted title should be exempt, got: {result:?}"
    );
}

#[test]
fn test_link_ref_definition_with_parenthesized_title_exempt() {
    let rule = MD013LineLength::new(50, false, false, false, false);
    let content = "[reference]: https://example.com/very/long/url/that/exceeds/the/configured/limit (A parenthesized title that makes the line even longer)";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    assert!(
        result.is_empty(),
        "Link ref definition with parenthesized title should be exempt, got: {result:?}"
    );
}

#[test]
fn test_link_ref_definition_non_http_url_exempt() {
    let rule = MD013LineLength::new(50, false, false, false, false);
    let content = "[reference]: /very/long/relative/path/to/some/document/that/exceeds/the/limit/by/far.md";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    assert!(
        result.is_empty(),
        "Link ref definition with non-HTTP URL should be exempt, got: {result:?}"
    );
}

#[test]
fn test_link_ref_definition_non_http_url_with_title_exempt() {
    let rule = MD013LineLength::new(50, false, false, false, false);
    let content =
        "[reference]: /very/long/relative/path/to/some/document/that/exceeds.md \"A long title for the reference\"";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    assert!(
        result.is_empty(),
        "Link ref definition with non-HTTP URL and title should be exempt, got: {result:?}"
    );
}

#[test]
fn test_link_ref_definition_angle_bracket_url_exempt() {
    let rule = MD013LineLength::new(50, false, false, false, false);
    let content = "[reference]: <https://example.com/very/long/url/that/exceeds/the/configured/limit>";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    assert!(
        result.is_empty(),
        "Link ref definition with angle-bracket URL should be exempt, got: {result:?}"
    );
}

#[test]
fn test_link_ref_definition_with_title_in_list_item_exempt() {
    let rule = MD013LineLength::new(50, false, false, false, false);
    let content = r#"- [polars.expr.qcut]: https://docs.pola.rs/api/python/stable/reference/api/polars.Expr.qcut.html "Bin continuous values""#;
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    assert!(
        result.is_empty(),
        "Link ref definition with title inside list item should be exempt, got: {result:?}"
    );
}

#[test]
fn test_link_ref_definition_with_title_exempt_in_strict_mode() {
    let rule = MD013LineLength::new(50, false, false, false, true); // strict=true
    let content = r#"[reference]: https://example.com/very/long/url/that/exceeds/the/configured/limit "Title""#;
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    assert!(
        result.is_empty(),
        "Link ref definition with title should be exempt even in strict mode, got: {result:?}"
    );
}

#[test]
fn test_link_ref_definition_no_space_after_colon_exempt() {
    let rule = MD013LineLength::new(50, false, false, false, true); // strict=true
    let content = "[reference]:https://example.com/very/long/url/that/exceeds/the/configured/limit";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    assert!(
        result.is_empty(),
        "Link ref definition with no space after colon should be exempt, got: {result:?}"
    );
}

#[test]
fn test_bracket_colon_non_link_ref_not_exempt() {
    let rule = MD013LineLength::new(50, false, false, false, true); // strict=true
    let content = "[WARNING]: Do not use this deprecated API in production code or any other environment because it will cause severe data loss";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    assert!(
        !result.is_empty(),
        "Non-link-ref-def text starting with [WORD]: should NOT be exempt from MD013"
    );
}

#[test]
fn test_trailing_word_replacement_preserves_warning_length() {
    // The warning message should report ACTUAL line length, not the check_length
    let rule = MD013LineLength::new(50, false, false, false, false);
    // 87 chars total. After trailing-word replacement:
    // "This line is already very long before the trailing " = 51 chars → check_length = 52 → over 50
    let content = "This line is already very long before the trailing https://example.com/long/url/path";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    assert_eq!(result.len(), 1);
    // Warning must report the actual 84 chars, not 52
    assert!(
        result[0].message.contains("84"),
        "Expected actual length in message: {}",
        result[0].message
    );
}

#[test]
fn test_image_ref_without_spaces_forgiven() {
    let rule = MD013LineLength::new(50, false, false, false, false);
    let content = "![very-long-image-alt-text-that-exceeds-the-line-limit-by-a-lot][ref]";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    // No whitespace → check_length = 1
    assert_eq!(result.len(), 0);
}

#[test]
fn test_markdownlint_documentation_examples() {
    // From markdownlint docs, assuming limit = 40 ("IF THIS LINE IS THE MAXIMUM LENGTH")
    let rule = MD013LineLength::new(40, false, false, false, false);

    // "This line is okay because there are-no-spaces-beyond-that-length"
    // Last whitespace before "are-no-spaces-beyond-that-length"
    // "This line is okay because there " = 32 chars → check_length = 33 → under 40
    let content = "This line is okay because there are-no-spaces-beyond-that-length";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    assert_eq!(
        rule.check(&ctx).unwrap().len(),
        0,
        "should pass: no spaces beyond limit"
    );

    // "This line is a violation because there are spaces beyond that length"
    // Last word "length" → prefix = "This line is a violation because there are spaces beyond that " = 62 chars
    // check_length = 63 → over 40 → flagged
    let content = "This line is a violation because there are spaces beyond that length";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    assert_eq!(rule.check(&ctx).unwrap().len(), 1, "should flag: spaces beyond limit");

    // "This-line-is-okay-because-there-are-no-spaces-anywhere-within"
    // No whitespace → check_length = 1 → passes
    let content = "This-line-is-okay-because-there-are-no-spaces-anywhere-within";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    assert_eq!(rule.check(&ctx).unwrap().len(), 0, "should pass: no spaces anywhere");
}

#[test]
fn test_issue_384_reflow_with_urls() {
    // Reproduces the exact scenario from issue #384: list items with markdown links
    // that exceed the line limit should be reflowed
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(120),
        reflow: true,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = "- Use [`pre-commit`](https://pre-commit.com) (with [`prek`](https://prek.j178.dev)) to format and lint code. to format and lint code.";
    let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    // Should have a warning (133 chars > 120 limit)
    assert!(!result.is_empty(), "Should flag: 133 chars > 120");

    // The fix should reflow the line to fit within the limit
    let fixed = rule.fix(&ctx).unwrap();
    for line in fixed.lines() {
        let len = line.chars().count();
        assert!(len <= 120, "Line still too long after reflow: {line} ({len} chars)");
    }
}

#[test]
fn test_text_reflow_simple() {
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(30),
        reflow: true,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = "This is a very long line that definitely exceeds thirty characters and needs to be wrapped.";
    let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);

    let fixed = rule.fix(&ctx).unwrap();

    // Verify all lines are under 30 chars
    for line in fixed.lines() {
        assert!(
            line.chars().count() <= 30,
            "Line too long: {} (len={})",
            line,
            line.chars().count()
        );
    }

    // Verify content is preserved
    let fixed_words: Vec<&str> = fixed.split_whitespace().collect();
    let original_words: Vec<&str> = content.split_whitespace().collect();
    assert_eq!(fixed_words, original_words);
}

#[test]
fn test_text_reflow_preserves_markdown_elements() {
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(40),
        reflow: true,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = "This paragraph has **bold text** and *italic text* and [a link](https://example.com) that should be preserved.";
    let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);

    let fixed = rule.fix(&ctx).unwrap();

    // Verify markdown elements are preserved
    assert!(fixed.contains("**bold text**"), "Bold text not preserved in: {fixed}");
    assert!(fixed.contains("*italic text*"), "Italic text not preserved in: {fixed}");
    assert!(
        fixed.contains("[a link](https://example.com)"),
        "Link not preserved in: {fixed}"
    );

    // Verify all lines are under 40 chars
    for line in fixed.lines() {
        assert!(line.len() <= 40, "Line too long: {line}");
    }
}

#[test]
fn test_text_reflow_preserves_code_blocks() {
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(30),
        reflow: true,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = r#"Here is some text.

```python
def very_long_function_name_that_exceeds_limit():
return "This should not be wrapped"
```

More text after code block."#;
    let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);

    let fixed = rule.fix(&ctx).unwrap();

    // Verify code block is preserved
    assert!(fixed.contains("def very_long_function_name_that_exceeds_limit():"));
    assert!(fixed.contains("```python"));
    assert!(fixed.contains("```"));
}

#[test]
fn test_text_reflow_preserves_lists() {
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(30),
        reflow: true,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = r#"Here is a list:

1. First item with a very long line that needs wrapping
2. Second item is short
3. Third item also has a long line that exceeds the limit

And a bullet list:

- Bullet item with very long content that needs wrapping
- Short bullet"#;
    let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);

    let fixed = rule.fix(&ctx).unwrap();

    // Verify list structure is preserved
    assert!(fixed.contains("1. "));
    assert!(fixed.contains("2. "));
    assert!(fixed.contains("3. "));
    assert!(fixed.contains("- "));

    // Verify proper indentation for wrapped lines
    let lines: Vec<&str> = fixed.lines().collect();
    for (i, line) in lines.iter().enumerate() {
        if line.trim().starts_with("1.") || line.trim().starts_with("2.") || line.trim().starts_with("3.") {
            // Check if next line is a continuation (should be indented with 3 spaces for numbered lists)
            if i + 1 < lines.len()
                && !lines[i + 1].trim().is_empty()
                && !lines[i + 1].trim().starts_with(char::is_numeric)
                && !lines[i + 1].trim().starts_with('-')
            {
                // Numbered list continuation lines should have 3 spaces
                assert!(lines[i + 1].starts_with("   ") || lines[i + 1].trim().is_empty());
            }
        } else if line.trim().starts_with('-') {
            // Check if next line is a continuation (should be indented with 2 spaces for dash lists)
            if i + 1 < lines.len()
                && !lines[i + 1].trim().is_empty()
                && !lines[i + 1].trim().starts_with(char::is_numeric)
                && !lines[i + 1].trim().starts_with('-')
            {
                // Dash list continuation lines should have 2 spaces
                assert!(lines[i + 1].starts_with("  ") || lines[i + 1].trim().is_empty());
            }
        }
    }
}

#[test]
fn test_reflow_paragraph_following_nested_list() {
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(80),
        reflow: true,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = indoc! {"
        -   Parent Item

            1.  Sub-item 1
            2.  Sub-item 2

            This paragraph is at the parent item level (indented by 4 spaces). It is a long paragraph that should be wrapped to stay within the 80-character limit, but the formatter fails to reflow it.
    "};

    let expected = indoc! {"
        -   Parent Item

            1.  Sub-item 1
            2.  Sub-item 2

            This paragraph is at the parent item level (indented by 4 spaces). It is a
            long paragraph that should be wrapped to stay within the 80-character limit,
            but the formatter fails to reflow it.
    "};

    let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let fixed = rule.fix(&ctx).unwrap();
    assert_eq!(fixed, expected);
}

#[test]
fn test_issue_83_numbered_list_with_backticks() {
    // Test for issue #83: enable_reflow was incorrectly handling numbered lists
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(100),
        reflow: true,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    // The exact case from issue #83
    let content = "1. List `manifest` to find the manifest with the largest ID. Say it's `00000000000000000002.manifest` in this example.";
    let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);

    let fixed = rule.fix(&ctx).unwrap();

    // The expected output: properly wrapped at 100 chars with correct list formatting
    // After the fix, it correctly accounts for "1. " (3 chars) leaving 97 for content
    let expected = "1. List `manifest` to find the manifest with the largest ID. Say it's\n   `00000000000000000002.manifest` in this example.";

    assert_eq!(
        fixed, expected,
        "List should be properly reflowed with correct marker and indentation.\nExpected:\n{expected}\nGot:\n{fixed}"
    );
}

#[test]
fn test_text_reflow_disabled_by_default() {
    let rule = MD013LineLength::new(30, false, false, false, false);

    let content = "This is a very long line that definitely exceeds thirty characters.";
    let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);

    let fixed = rule.fix(&ctx).unwrap();

    // Without reflow enabled, it should only trim whitespace (if any)
    // Since there's no trailing whitespace, content should be unchanged
    assert_eq!(fixed, content);
}

#[test]
fn test_reflow_with_hard_line_breaks() {
    // Test that lines with exactly 2 trailing spaces are preserved as hard breaks
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(40),
        reflow: true,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    // Test with exactly 2 spaces (hard line break)
    let content = "This line has a hard break at the end  \nAnd this continues on the next line that is also quite long and needs wrapping";
    let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let fixed = rule.fix(&ctx).unwrap();

    // Should preserve the hard line break (2 spaces)
    assert!(
        fixed.contains("  \n"),
        "Hard line break with exactly 2 spaces should be preserved"
    );
}

#[test]
fn test_reflow_preserves_reference_links() {
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(40),
        reflow: true,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content =
        "This is a very long line with a [reference link][ref] that should not be broken apart when reflowing the text.

[ref]: https://example.com";
    let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let fixed = rule.fix(&ctx).unwrap();

    // Reference link should remain intact
    assert!(fixed.contains("[reference link][ref]"));
    assert!(!fixed.contains("[ reference link]"));
    assert!(!fixed.contains("[ref ]"));
}

#[test]
fn test_reflow_with_nested_markdown_elements() {
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(35),
        reflow: true,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = "This text has **bold with `code` inside** and should handle it properly when wrapping";
    let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let fixed = rule.fix(&ctx).unwrap();

    // Nested elements should be preserved
    assert!(fixed.contains("**bold with `code` inside**"));
}

/// Config from issue #748: normalize-mode reflow with `atomic-spans` enabled.
fn issue_748_config() -> MD013Config {
    MD013Config {
        line_length: crate::types::LineLength::from_const(80),
        atomic_spans: true,
        code_blocks: false,
        headings: false,
        reflow: true,
        reflow_mode: ReflowMode::Normalize,
        ..Default::default()
    }
}

#[test]
fn test_overlong_emphasis_with_nested_code_span_is_fixable() {
    // An emphasis span containing a nested code span is longer than the line
    // budget. It must be reported as a fixable normalize warning, not as a
    // bare "line too long" the fixer refuses to touch.
    let rule = MD013LineLength::from_config_struct(issue_748_config());

    let content = "_This is a very, very, very, very, very, very, very long line that exceeds 80 characters with some `code` inside._\n";
    let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);

    let warnings = rule.check(&ctx).unwrap();
    assert_eq!(warnings.len(), 1, "expected one warning, got {warnings:?}");
    assert!(
        warnings[0].fix.is_some(),
        "warning must carry a fix, got {:?}",
        warnings[0].message
    );

    let fixed = rule.fix(&ctx).unwrap();
    assert_eq!(
        fixed,
        "_This is a very, very, very, very, very, very, very long line that exceeds 80\ncharacters with some `code` inside._\n"
    );
}

#[test]
fn test_wrapped_emphasis_with_nested_code_span_stays_wrapped() {
    // The already-compliant hand-wrapped form must survive `fix` untouched and
    // check clean. Re-joining it would make `rumdl fmt` emit output that
    // `rumdl check` then rejects.
    let rule = MD013LineLength::from_config_struct(issue_748_config());

    let content = "_This is a very, very, very, very, very, very, very long line that exceeds 80\ncharacters with some `code` inside._\n";
    let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);

    assert_eq!(rule.fix(&ctx).unwrap(), content);
    assert!(
        rule.check(&ctx).unwrap().is_empty(),
        "compliant wrapped input must be clean: {:?}",
        rule.check(&ctx).unwrap()
    );
}

#[test]
fn test_overlong_emphasis_with_nested_markup_is_fixable_for_every_marker() {
    // Not specific to code spans: any nested inline span inside an over-long
    // emphasis span must still allow wrapping.
    let rule = MD013LineLength::from_config_struct(issue_748_config());

    for nested in ["`code`", "**bold**", "_under_", "~~strike~~"] {
        let content = format!(
            "_This is a very, very, very, very, very, very, very long line that exceeds 80 characters with some {nested} inside._\n"
        );
        let ctx = LintContext::new(&content, crate::config::MarkdownFlavor::Standard, None);

        let fixed = rule.fix(&ctx).unwrap();
        assert!(
            fixed.contains(nested),
            "nested {nested} must be preserved, got {fixed:?}"
        );
        for line in fixed.lines() {
            assert!(
                line.chars().count() <= 80,
                "line over budget after fix with nested {nested}: {line:?}"
            );
        }
    }
}

#[test]
fn test_reflow_with_unbalanced_markdown() {
    // Test edge case with unbalanced markdown
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(30),
        reflow: true,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = "This has **unbalanced bold that goes on for a very long time without closing";
    let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let fixed = rule.fix(&ctx).unwrap();

    // Should handle gracefully without panic
    // The text reflow handles unbalanced markdown by treating it as a bold element
    // Check that the content is properly reflowed without panic
    assert!(!fixed.is_empty());
    // Verify the content is wrapped to 30 chars
    for line in fixed.lines() {
        assert!(line.len() <= 30 || line.starts_with("**"), "Line exceeds limit: {line}");
    }
}

#[test]
fn test_reflow_italic_paragraph() {
    // Issue #441: full-paragraph italic was not reflowed
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(80),
        reflow: true,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = "# Lorem\n\n*Lorem ipsum dolor sit amet, consectetur adipiscing elit. Sed quam leo, rhoncus sodales erat sed. Lorem ipsum dolor sit amet, consectetur adipiscing elit. Sed quam leo, rhoncus sodales erat sed.*\n";
    let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);

    let fixed = rule.fix(&ctx).unwrap();

    // Every non-empty line must fit within 80 chars
    for line in fixed.lines() {
        assert!(
            line.len() <= 80,
            "Line still exceeds limit after reflow: {:?} ({} chars)",
            line,
            line.len()
        );
    }
    // Opening and closing markers must be preserved
    assert!(fixed.contains('*'), "Italic markers lost after reflow: {fixed}");
}

#[test]
fn test_reflow_bold_paragraph() {
    // Issue #441: full-paragraph bold was not reflowed
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(80),
        reflow: true,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = "**Lorem ipsum dolor sit amet, consectetur adipiscing elit. Sed quam leo, rhoncus sodales erat sed. Lorem ipsum dolor sit amet, consectetur adipiscing elit. Sed quam leo, rhoncus sodales erat sed.**\n";
    let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);

    let fixed = rule.fix(&ctx).unwrap();

    for line in fixed.lines() {
        assert!(
            line.len() <= 80,
            "Line still exceeds limit after reflow: {:?} ({} chars)",
            line,
            line.len()
        );
    }
    assert!(fixed.contains("**"), "Bold markers lost after reflow: {fixed}");
}

#[test]
fn test_reflow_underscore_italic_paragraph() {
    // Underscore italic variant should also reflow
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(40),
        reflow: true,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = "_Lorem ipsum dolor sit amet, consectetur adipiscing elit. Sed quam leo rhoncus._\n";
    let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);

    let fixed = rule.fix(&ctx).unwrap();

    for line in fixed.lines() {
        assert!(
            line.len() <= 40,
            "Line still exceeds limit after reflow: {:?} ({} chars)",
            line,
            line.len()
        );
    }
    assert!(
        fixed.contains('_'),
        "Underscore italic markers lost after reflow: {fixed}"
    );
}

#[test]
fn test_reflow_inline_italic_not_broken() {
    // Inline italic (short) embedded in a longer line must remain intact
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(60),
        reflow: true,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    // Line is 62 chars; the italic span is short and should stay intact
    let content = "This paragraph has some *italic text* that should stay intact.\n";
    let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);

    let fixed = rule.fix(&ctx).unwrap();

    assert!(fixed.contains("*italic text*"), "Short inline italic broken: {fixed}");
}

#[test]
fn test_reflow_fix_indicator() {
    // Test that reflow provides fix indicators
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(30),
        reflow: true,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = "This is a very long line that definitely exceeds the thirty character limit";
    let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let warnings = rule.check(&ctx).unwrap();

    // Should have a fix indicator when reflow is true
    assert!(!warnings.is_empty());
    assert!(
        warnings[0].fix.is_some(),
        "Should provide fix indicator when reflow is true"
    );
}

#[test]
fn test_no_fix_indicator_without_reflow() {
    // Test that without reflow, no fix is provided
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(30),
        reflow: false,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = "This is a very long line that definitely exceeds the thirty character limit";
    let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let warnings = rule.check(&ctx).unwrap();

    // Should NOT have a fix indicator when reflow is false
    assert!(!warnings.is_empty());
    assert!(warnings[0].fix.is_none(), "Should not provide fix when reflow is false");
}

#[test]
fn test_reflow_preserves_all_reference_link_types() {
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(40),
        reflow: true,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = "Test [full reference][ref] and [collapsed][] and [shortcut] reference links in a very long line.

[ref]: https://example.com
[collapsed]: https://example.com
[shortcut]: https://example.com";

    let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let fixed = rule.fix(&ctx).unwrap();

    // All reference link types should be preserved
    assert!(fixed.contains("[full reference][ref]"));
    assert!(fixed.contains("[collapsed][]"));
    assert!(fixed.contains("[shortcut]"));
}

#[test]
fn test_reflow_handles_images_correctly() {
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(40),
        reflow: true,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content =
        "This line has an ![image alt text](https://example.com/image.png) that should not be broken when reflowing.";
    let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let fixed = rule.fix(&ctx).unwrap();

    // Image should remain intact
    assert!(fixed.contains("![image alt text](https://example.com/image.png)"));
}

#[test]
fn test_normalize_mode_flags_short_lines() {
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(100),
        reflow: true,
        reflow_mode: ReflowMode::Normalize,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    // Content with short lines that could be combined
    let content = "This is a short line.\nAnother short line.\nA third short line that could be combined.";
    let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let warnings = rule.check(&ctx).unwrap();

    // Should flag the paragraph as needing normalization
    assert!(!warnings.is_empty(), "Should flag paragraph for normalization");
    assert!(warnings[0].message.contains("normalized"));
}

#[test]
fn test_normalize_mode_combines_short_lines() {
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(100),
        reflow: true,
        reflow_mode: ReflowMode::Normalize,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    // Content with short lines that should be combined
    let content =
        "This is a line with\nmanual line breaks at\n80 characters that should\nbe combined into longer lines.";
    let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let fixed = rule.fix(&ctx).unwrap();

    // Should combine into a single line since it's under 100 chars total
    let lines: Vec<&str> = fixed.lines().collect();
    assert_eq!(lines.len(), 1, "Should combine into single line");
    assert!(lines[0].len() > 80, "Should use more of the 100 char limit");
}

#[test]
fn test_normalize_mode_preserves_paragraph_breaks() {
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(100),
        reflow: true,
        reflow_mode: ReflowMode::Normalize,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = "First paragraph with\nshort lines.\n\nSecond paragraph with\nshort lines too.";
    let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let fixed = rule.fix(&ctx).unwrap();

    // Should preserve paragraph breaks (empty lines)
    assert!(fixed.contains("\n\n"), "Should preserve paragraph breaks");

    let paragraphs: Vec<&str> = fixed.split("\n\n").collect();
    assert_eq!(paragraphs.len(), 2, "Should have two paragraphs");
}

#[test]
fn test_default_mode_only_fixes_violations() {
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(100),
        reflow: true,
        reflow_mode: ReflowMode::Default, // Default mode
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    // Content with short lines that are NOT violations
    let content = "This is a short line.\nAnother short line.\nA third short line.";
    let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let warnings = rule.check(&ctx).unwrap();

    // Should NOT flag anything in default mode
    assert!(warnings.is_empty(), "Should not flag short lines in default mode");

    // Fix should preserve the short lines
    let fixed = rule.fix(&ctx).unwrap();
    assert_eq!(fixed.lines().count(), 3, "Should preserve line breaks in default mode");
}

#[test]
fn test_normalize_mode_with_lists() {
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(80),
        reflow: true,
        reflow_mode: ReflowMode::Normalize,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = r#"A paragraph with
short lines.

1. List item with
   short lines
2. Another item"#;
    let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let fixed = rule.fix(&ctx).unwrap();

    // Should normalize the paragraph but preserve list structure
    let lines: Vec<&str> = fixed.lines().collect();
    assert!(lines[0].len() > 20, "First paragraph should be normalized");
    assert!(fixed.contains("1. "), "Should preserve list markers");
    assert!(fixed.contains("2. "), "Should preserve list markers");
}

#[test]
fn test_normalize_mode_with_code_blocks() {
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(100),
        reflow: true,
        reflow_mode: ReflowMode::Normalize,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = r#"A paragraph with
short lines.

```
code block should not be normalized
even with short lines
```

Another paragraph with
short lines."#;
    let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let fixed = rule.fix(&ctx).unwrap();

    // Code block should be preserved as-is
    assert!(fixed.contains("code block should not be normalized\neven with short lines"));
    // But paragraphs should be normalized
    let lines: Vec<&str> = fixed.lines().collect();
    assert!(lines[0].len() > 20, "First paragraph should be normalized");
}

#[test]
fn test_issue_76_use_case() {
    // This tests the exact use case from issue #76
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(999999), // Set absurdly high
        reflow: true,
        reflow_mode: ReflowMode::Normalize,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    // Content with manual line breaks at 80 characters (typical markdown)
    let content = "We've decided to eliminate line-breaks in paragraphs. The obvious solution is\nto disable MD013, and call it good. However, that doesn't deal with the\nexisting content's line-breaks. My initial thought was to set line_length to\n999999 and enable_reflow, but realised after doing so, that it never triggers\nthe error, so nothing happens.";

    let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);

    // Should flag for normalization even though no lines exceed limit
    let warnings = rule.check(&ctx).unwrap();
    assert!(!warnings.is_empty(), "Should flag paragraph for normalization");

    // Should combine into a single line
    let fixed = rule.fix(&ctx).unwrap();
    let lines: Vec<&str> = fixed.lines().collect();
    assert_eq!(lines.len(), 1, "Should combine into single line with high limit");
    assert!(!fixed.contains('\n'), "Should remove all line breaks within paragraph");
}

#[test]
fn test_normalize_mode_single_line_unchanged() {
    // Short single lines should not be flagged or changed
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(100),
        reflow: true,
        reflow_mode: ReflowMode::Normalize,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = "This is a single line that should not be changed.";
    let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);

    let warnings = rule.check(&ctx).unwrap();
    assert!(warnings.is_empty(), "Single line should not be flagged");

    let fixed = rule.fix(&ctx).unwrap();
    assert_eq!(fixed, content, "Single line should remain unchanged");
}

#[test]
fn test_normalize_mode_reflows_overlong_single_line() {
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(80),
        reflow: true,
        reflow_mode: ReflowMode::Normalize,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = "Lorem ipsum dolor sit amet, consectetur adipiscing elit. Sed quam leo, rhoncus sodales erat sed. Lorem ipsum dolor sit amet, consectetur adipiscing elit. Sed quam leo, rhoncus sodales erat sed.";
    let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);

    let warnings = rule.check(&ctx).unwrap();
    assert_eq!(
        warnings.len(),
        1,
        "Overlong single line should produce one paragraph warning"
    );
    assert!(
        warnings[0].message.contains("normalized"),
        "Expected normalize warning, got: {:?}",
        warnings[0]
    );
    assert!(warnings[0].fix.is_some(), "Normalize warning should include a fix");

    let fixed = rule.fix(&ctx).unwrap();
    let lines: Vec<&str> = fixed.lines().collect();
    assert!(lines.len() > 1, "Overlong single line should be reflowed");
    assert!(
        lines.iter().all(|line| line.len() <= 80),
        "Reflowed lines should respect the limit: {lines:?}"
    );
}

#[test]
fn test_normalize_mode_with_inline_code() {
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(80),
        reflow: true,
        reflow_mode: ReflowMode::Normalize,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content =
        "This paragraph has `inline code` and\nshould still be normalized properly\nwithout breaking the code.";
    let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);

    let warnings = rule.check(&ctx).unwrap();
    assert!(!warnings.is_empty(), "Multi-line paragraph should be flagged");

    let fixed = rule.fix(&ctx).unwrap();
    assert!(fixed.contains("`inline code`"), "Inline code should be preserved");
    assert!(fixed.lines().count() < 3, "Lines should be combined");
}

#[test]
fn test_normalize_mode_with_emphasis() {
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(100),
        reflow: true,
        reflow_mode: ReflowMode::Normalize,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = "This has **bold** and\n*italic* text that\nshould be preserved.";
    let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);

    let fixed = rule.fix(&ctx).unwrap();
    assert!(fixed.contains("**bold**"), "Bold should be preserved");
    assert!(fixed.contains("*italic*"), "Italic should be preserved");
    assert_eq!(fixed.lines().count(), 1, "Should be combined into one line");
}

#[test]
fn test_normalize_mode_respects_hard_breaks() {
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(100),
        reflow: true,
        reflow_mode: ReflowMode::Normalize,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    // Two spaces at end of line = hard break
    let content = "First line with hard break  \nSecond line after break\nThird line";
    let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);

    let fixed = rule.fix(&ctx).unwrap();
    // Hard break should be preserved
    assert!(fixed.contains("  \n"), "Hard break should be preserved");
    // But lines without hard break should be combined
    assert!(
        fixed.contains("Second line after break Third line"),
        "Lines without hard break should combine"
    );
}

#[test]
fn test_normalize_mode_with_links() {
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(100),
        reflow: true,
        reflow_mode: ReflowMode::Normalize,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = "This has a [link](https://example.com) that\nshould be preserved when\nnormalizing the paragraph.";
    let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);

    let fixed = rule.fix(&ctx).unwrap();
    assert!(
        fixed.contains("[link](https://example.com)"),
        "Link should be preserved"
    );
    assert_eq!(fixed.lines().count(), 1, "Should be combined into one line");
}

#[test]
fn test_normalize_mode_empty_lines_between_paragraphs() {
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(100),
        reflow: true,
        reflow_mode: ReflowMode::Normalize,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = "First paragraph\nwith multiple lines.\n\n\nSecond paragraph\nwith multiple lines.";
    let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);

    let fixed = rule.fix(&ctx).unwrap();
    // Multiple empty lines should be preserved
    assert!(fixed.contains("\n\n\n"), "Multiple empty lines should be preserved");
    // Each paragraph should be normalized
    let parts: Vec<&str> = fixed.split("\n\n\n").collect();
    assert_eq!(parts.len(), 2, "Should have two parts");
    assert_eq!(parts[0].lines().count(), 1, "First paragraph should be one line");
    assert_eq!(parts[1].lines().count(), 1, "Second paragraph should be one line");
}

#[test]
fn test_normalize_mode_mixed_list_types() {
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(80),
        reflow: true,
        reflow_mode: ReflowMode::Normalize,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = r#"Paragraph before list
with multiple lines.

- Bullet item
* Another bullet
+ Plus bullet

1. Numbered item
2. Another number

Paragraph after list
with multiple lines."#;

    let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let fixed = rule.fix(&ctx).unwrap();

    // Lists should be preserved
    assert!(fixed.contains("- Bullet item"), "Dash list should be preserved");
    assert!(fixed.contains("* Another bullet"), "Star list should be preserved");
    assert!(fixed.contains("+ Plus bullet"), "Plus list should be preserved");
    assert!(fixed.contains("1. Numbered item"), "Numbered list should be preserved");

    // But paragraphs should be normalized
    assert!(
        fixed.starts_with("Paragraph before list with multiple lines."),
        "First paragraph should be normalized"
    );
    assert!(
        fixed.ends_with("Paragraph after list with multiple lines."),
        "Last paragraph should be normalized"
    );
}

#[test]
fn test_normalize_mode_with_horizontal_rules() {
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(100),
        reflow: true,
        reflow_mode: ReflowMode::Normalize,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = "Paragraph before\nhorizontal rule.\n\n---\n\nParagraph after\nhorizontal rule.";
    let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);

    let fixed = rule.fix(&ctx).unwrap();
    assert!(fixed.contains("---"), "Horizontal rule should be preserved");
    assert!(
        fixed.contains("Paragraph before horizontal rule."),
        "First paragraph normalized"
    );
    assert!(
        fixed.contains("Paragraph after horizontal rule."),
        "Second paragraph normalized"
    );
}

#[test]
fn test_normalize_mode_with_indented_code() {
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(100),
        reflow: true,
        reflow_mode: ReflowMode::Normalize,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = "Paragraph before\nindented code.\n\n    This is indented code\n    Should not be normalized\n\nParagraph after\nindented code.";
    let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);

    let fixed = rule.fix(&ctx).unwrap();
    assert!(
        fixed.contains("    This is indented code\n    Should not be normalized"),
        "Indented code preserved"
    );
    assert!(
        fixed.contains("Paragraph before indented code."),
        "First paragraph normalized"
    );
    assert!(
        fixed.contains("Paragraph after indented code."),
        "Second paragraph normalized"
    );
}

#[test]
fn test_normalize_mode_disabled_without_reflow() {
    // Normalize mode should have no effect if reflow is disabled
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(100),
        reflow: false, // Disabled
        reflow_mode: ReflowMode::Normalize,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = "This is a line\nwith breaks that\nshould not be changed.";
    let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);

    let warnings = rule.check(&ctx).unwrap();
    assert!(warnings.is_empty(), "Should not flag when reflow is disabled");

    let fixed = rule.fix(&ctx).unwrap();
    assert_eq!(fixed, content, "Content should be unchanged when reflow is disabled");
}

#[test]
fn test_default_mode_with_long_lines() {
    // Default mode should fix paragraphs that contain lines exceeding limit
    // The paragraph-based approach treats consecutive lines as a unit
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(50),
        reflow: true,
        reflow_mode: ReflowMode::Default,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = "Short line.\nThis is a very long line that definitely exceeds the fifty character limit and needs wrapping.\nAnother short line.";
    let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);

    let warnings = rule.check(&ctx).unwrap();
    assert_eq!(warnings.len(), 1, "Should flag the paragraph with long line");
    // The warning reports the line that violates in default mode
    assert_eq!(warnings[0].line, 2, "Should flag line 2 that exceeds limit");

    let fixed = rule.fix(&ctx).unwrap();
    // The paragraph gets reflowed as a unit
    assert!(
        fixed.contains("Short line. This is"),
        "Should combine and reflow the paragraph"
    );
    assert!(
        fixed.contains("wrapping. Another short"),
        "Should include all paragraph content"
    );
}

#[test]
fn test_normalize_vs_default_mode_same_content() {
    let content = "This is a paragraph\nwith multiple lines\nthat could be combined.";
    let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);

    // Test default mode
    let default_config = MD013Config {
        line_length: crate::types::LineLength::from_const(100),
        reflow: true,
        reflow_mode: ReflowMode::Default,
        ..Default::default()
    };
    let default_rule = MD013LineLength::from_config_struct(default_config);
    let default_warnings = default_rule.check(&ctx).unwrap();
    let default_fixed = default_rule.fix(&ctx).unwrap();

    // Test normalize mode
    let normalize_config = MD013Config {
        line_length: crate::types::LineLength::from_const(100),
        reflow: true,
        reflow_mode: ReflowMode::Normalize,
        ..Default::default()
    };
    let normalize_rule = MD013LineLength::from_config_struct(normalize_config);
    let normalize_warnings = normalize_rule.check(&ctx).unwrap();
    let normalize_fixed = normalize_rule.fix(&ctx).unwrap();

    // Verify different behavior
    assert!(default_warnings.is_empty(), "Default mode should not flag short lines");
    assert!(
        !normalize_warnings.is_empty(),
        "Normalize mode should flag multi-line paragraphs"
    );

    assert_eq!(
        default_fixed, content,
        "Default mode should not change content without violations"
    );
    assert_ne!(
        normalize_fixed, content,
        "Normalize mode should change multi-line paragraphs"
    );
    assert_eq!(
        normalize_fixed.lines().count(),
        1,
        "Normalize should combine into single line"
    );
}

#[test]
fn test_normalize_mode_with_reference_definitions() {
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(100),
        reflow: true,
        reflow_mode: ReflowMode::Normalize,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = "This paragraph uses\na reference [link][ref]\nacross multiple lines.\n\n[ref]: https://example.com";
    let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);

    let fixed = rule.fix(&ctx).unwrap();
    assert!(fixed.contains("[link][ref]"), "Reference link should be preserved");
    assert!(
        fixed.contains("[ref]: https://example.com"),
        "Reference definition should be preserved"
    );
    assert!(
        fixed.starts_with("This paragraph uses a reference [link][ref] across multiple lines."),
        "Paragraph should be normalized"
    );
}

#[test]
fn test_normalize_mode_with_html_comments() {
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(100),
        reflow: true,
        reflow_mode: ReflowMode::Normalize,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = "Paragraph before\nHTML comment.\n\n<!-- This is a comment -->\n\nParagraph after\nHTML comment.";
    let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);

    let fixed = rule.fix(&ctx).unwrap();
    assert!(
        fixed.contains("<!-- This is a comment -->"),
        "HTML comment should be preserved"
    );
    assert!(
        fixed.contains("Paragraph before HTML comment."),
        "First paragraph normalized"
    );
    assert!(
        fixed.contains("Paragraph after HTML comment."),
        "Second paragraph normalized"
    );
}

#[test]
fn test_normalize_mode_line_starting_with_number() {
    // Regression test for the bug we fixed where "80 characters" was treated as a list
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(100),
        reflow: true,
        reflow_mode: ReflowMode::Normalize,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = "This line mentions\n80 characters which\nshould not break the paragraph.";
    let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);

    let fixed = rule.fix(&ctx).unwrap();
    assert_eq!(fixed.lines().count(), 1, "Should be combined into single line");
    assert!(
        fixed.contains("80 characters"),
        "Number at start of line should be preserved"
    );
}

#[test]
fn test_default_mode_preserves_list_structure() {
    // In default mode, list continuation lines should be preserved
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(80),
        reflow: true,
        reflow_mode: ReflowMode::Default,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = r#"- This is a bullet point that has
  some text on multiple lines
  that should stay separate

1. Numbered list item with
   multiple lines that should
   also stay separate"#;

    let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let fixed = rule.fix(&ctx).unwrap();

    // In default mode, the structure should be preserved
    let lines: Vec<&str> = fixed.lines().collect();
    assert_eq!(
        lines[0], "- This is a bullet point that has",
        "First line should be unchanged"
    );
    assert_eq!(
        lines[1], "  some text on multiple lines",
        "Continuation should be preserved"
    );
    assert_eq!(
        lines[2], "  that should stay separate",
        "Second continuation should be preserved"
    );
}

#[test]
fn test_normalize_mode_actual_numbered_list() {
    // Ensure actual numbered lists are still detected correctly
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(100),
        reflow: true,
        reflow_mode: ReflowMode::Normalize,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = "Paragraph before list\nwith multiple lines.\n\n1. First item\n2. Second item\n10. Tenth item";
    let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);

    let fixed = rule.fix(&ctx).unwrap();
    assert!(fixed.contains("1. First item"), "Numbered list 1 should be preserved");
    assert!(fixed.contains("2. Second item"), "Numbered list 2 should be preserved");
    assert!(fixed.contains("10. Tenth item"), "Numbered list 10 should be preserved");
    assert!(
        fixed.starts_with("Paragraph before list with multiple lines."),
        "Paragraph should be normalized"
    );
}

#[test]
fn test_sentence_per_line_detection() {
    let config = MD013Config {
        reflow: true,
        reflow_mode: ReflowMode::SentencePerLine,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config.clone());

    // Test detection of multiple sentences
    let content = "This is sentence one. This is sentence two. And sentence three!";
    let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);

    // Debug: check if should_skip returns false
    assert!(!rule.should_skip(&ctx), "Should not skip for sentence-per-line mode");

    let result = rule.check(&ctx).unwrap();

    assert!(!result.is_empty(), "Should detect multiple sentences on one line");
    assert_eq!(
        result[0].message,
        "Line contains 3 sentences (one sentence per line required)"
    );
}

#[test]
fn test_sentence_per_line_fix() {
    let config = MD013Config {
        reflow: true,
        reflow_mode: ReflowMode::SentencePerLine,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = "First sentence. Second sentence.";
    let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    assert!(!result.is_empty(), "Should detect violation");
    assert!(result[0].fix.is_some(), "Should provide a fix");

    let fix = result[0].fix.as_ref().unwrap();
    assert_eq!(fix.replacement.trim(), "First sentence.\nSecond sentence.");
}

#[test]
fn test_sentence_per_line_abbreviations() {
    let config = MD013Config {
        reflow: true,
        reflow_mode: ReflowMode::SentencePerLine,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    // Should NOT trigger on abbreviations
    let content = "Mr. Smith met Dr. Jones at 3:00 PM.";
    let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    assert!(
        result.is_empty(),
        "Should not detect abbreviations as sentence boundaries"
    );
}

#[test]
fn test_sentence_per_line_st_abbreviation() {
    let config = MD013Config {
        reflow: true,
        reflow_mode: ReflowMode::SentencePerLine,
        line_length: crate::types::LineLength::from_const(0),
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    // Hyphenated form: "Wrangell-St." must not split at the period
    let content = "Wrangell-St. Elias National Park and Preserve breaks sentence-per-line.";
    let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    assert!(
        result.is_empty(),
        "Wrangell-St. should not be treated as a sentence boundary; got: {result:?}"
    );

    // Plain form: "St. Name" also must not split
    let content = "St. Elias is the name of a mountain range.";
    let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    assert!(
        result.is_empty(),
        "St. should not be treated as a sentence boundary; got: {result:?}"
    );

    // Two actual sentences must still be detected even when one contains "St."
    let content = "Visit Wrangell-St. Elias. It is the largest national park.";
    let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    assert!(
        !result.is_empty(),
        "Two sentences separated by a real period after 'Elias' should still be detected"
    );
    let fix = result[0].fix.as_ref().unwrap();
    let lines: Vec<&str> = fix.replacement.trim_end_matches('\n').lines().collect();
    assert_eq!(lines.len(), 2, "Expected fix to split into 2 lines: {lines:?}");
    assert_eq!(lines[0], "Visit Wrangell-St. Elias.");
    assert_eq!(lines[1], "It is the largest national park.");
}

#[test]
fn test_sentence_per_line_with_markdown() {
    let config = MD013Config {
        reflow: true,
        reflow_mode: ReflowMode::SentencePerLine,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = "# Heading\n\nSentence with **bold**. Another with [link](url).";
    let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    assert!(!result.is_empty(), "Should detect multiple sentences with markdown");
    assert_eq!(result[0].line, 3); // Third line has the violation
}

#[test]
fn test_sentence_per_line_questions_exclamations() {
    let config = MD013Config {
        reflow: true,
        reflow_mode: ReflowMode::SentencePerLine,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = "Is this a question? Yes it is! And a statement.";
    let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    assert!(!result.is_empty(), "Should detect sentences with ? and !");

    let fix = result[0].fix.as_ref().unwrap();
    let lines: Vec<&str> = fix.replacement.trim().lines().collect();
    assert_eq!(lines.len(), 3);
    assert_eq!(lines[0], "Is this a question?");
    assert_eq!(lines[1], "Yes it is!");
    assert_eq!(lines[2], "And a statement.");
}

#[test]
fn test_sentence_per_line_nested_list_continuation_indentation() {
    // Continuation lines of an outer list item that follow a nested list must
    // keep their indentation when sentence-per-line reflow runs a fix.
    let config = MD013Config {
        reflow: true,
        reflow_mode: ReflowMode::SentencePerLine,
        line_length: crate::types::LineLength::from_const(0),
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    // The exact reproduction from issue #563
    let content = "- Start long list item.\n  Continuation line.\n\n  - Nested list.\n\n  More lines.\n  Even more.\n";
    let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    // The two continuation lines after the nested list are each a single sentence:
    // no reflow fix should be produced that strips their 2-space indent.
    for warning in &result {
        if let Some(fix) = &warning.fix {
            // If a fix touches "More lines." / "Even more.", it must preserve their indent
            if fix.replacement.contains("More lines.") || fix.replacement.contains("Even more.") {
                assert!(
                    !fix.replacement.contains("\nMore lines."),
                    "Fix must not strip indent from 'More lines.': {:?}",
                    fix.replacement
                );
                assert!(
                    !fix.replacement.contains("\nEven more."),
                    "Fix must not strip indent from 'Even more.': {:?}",
                    fix.replacement
                );
            }
        }
    }

    // Stronger: applying the fix must produce output that still places the
    // continuation lines at 2-space indent (inside the outer list item).
    let all_fixes_preserve_indent = result.iter().all(|w| {
        w.fix.as_ref().is_none_or(|f| {
            // Any replacement touching the continuation lines must keep them indented
            !f.replacement.contains("More lines.") || f.replacement.contains("  More lines.")
        })
    });
    assert!(
        all_fixes_preserve_indent,
        "All fixes must preserve 2-space indent on continuation lines after nested list"
    );
}

#[test]
fn test_sentence_per_line_nested_list_continuation_two_sentences() {
    // When the continuation lines after a nested list contain two sentences on
    // one line, the fix must split them AND preserve the indent.
    let config = MD013Config {
        reflow: true,
        reflow_mode: ReflowMode::SentencePerLine,
        line_length: crate::types::LineLength::from_const(0),
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = "- Item.\n\n  - Nested.\n\n  First sentence. Second sentence.\n";
    let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    // Should detect the two sentences on one line
    assert!(
        !result.is_empty(),
        "Should detect two sentences on the continuation line"
    );

    let fix = result
        .iter()
        .find(|w| {
            w.fix
                .as_ref()
                .is_some_and(|f| f.replacement.contains("First sentence."))
        })
        .expect("should have a fix for the two-sentence line");

    let replacement = fix.fix.as_ref().unwrap().replacement.as_str();
    // Both output lines must carry the 2-space indent
    assert!(
        replacement.contains("  First sentence."),
        "First sentence must be indented: {replacement:?}"
    );
    assert!(
        replacement.contains("  Second sentence."),
        "Second sentence must be indented: {replacement:?}"
    );
}

#[test]
fn test_normalize_mode_nested_list_continuation_indentation() {
    // Same structural bug in normalize mode: continuation lines after a nested
    // list must keep their indent when the fixer runs.
    let config = MD013Config {
        reflow: true,
        reflow_mode: ReflowMode::Normalize,
        line_length: crate::types::LineLength::from_const(0),
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    // Two continuation lines after a nested list that normalize mode would want
    // to join. If a fix is produced, it must stay at 2-space indent.
    let content = "- Item.\n\n  - Nested.\n\n  First continuation.\n  Second continuation.\n";
    let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    for warning in &result {
        if let Some(fix) = &warning.fix
            && fix.replacement.contains("continuation")
        {
            assert!(
                !fix.replacement.contains("\nFirst continuation.")
                    && !fix.replacement.contains("\nSecond continuation."),
                "Normalize fix must not strip indent from continuation lines: {:?}",
                fix.replacement
            );
        }
    }
}

#[test]
fn test_indented_top_level_paragraph_not_affected() {
    // Top-level paragraphs with incidental leading spaces are NOT inside a list
    // block. The fixer must not inject or preserve those leading spaces —
    // leading spaces on top-level paragraph lines are insignificant in Markdown.
    let config = MD013Config {
        reflow: true,
        reflow_mode: ReflowMode::SentencePerLine,
        line_length: crate::types::LineLength::from_const(0),
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = "  First sentence. Second sentence.\n";
    let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    assert!(
        !result.is_empty(),
        "Should detect two sentences on indented top-level line"
    );

    let fix = result[0].fix.as_ref().unwrap();
    let lines: Vec<&str> = fix.replacement.trim_end_matches('\n').lines().collect();
    assert_eq!(lines.len(), 2, "Fix should split into 2 lines: {lines:?}");
    // Spurious top-level indent must not be injected into the output
    assert_eq!(lines[0], "First sentence.");
    assert_eq!(lines[1], "Second sentence.");
}

#[test]
fn test_sentence_per_line_nested_list_continuation_line_length_boundary() {
    // When a single sentence spanning multiple indented continuation lines would
    // fit within line_length only if the indent is NOT counted, the fixer must
    // not join them. The effective_length check must include the common indent.
    //
    // Concretely: "one two three four five six." = 28 chars stripped.
    // With 2-space indent the output would be 30 chars.
    // line_length = 29: stripped fits (28 ≤ 29) but indented does not (30 > 29).
    // Without the indent correction the fixer would incorrectly join the lines.
    let config = MD013Config {
        reflow: true,
        reflow_mode: ReflowMode::SentencePerLine,
        line_length: crate::types::LineLength::from_const(29),
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    // Two continuation lines after a nested list forming ONE sentence (28 stripped chars).
    // Joined + re-indented = "  one two three four five six." = 30 chars > line_length.
    let content = "- Item.\n\n  - Nested.\n\n  one two three\n  four five six.\n";
    let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    // No fix should join these lines: the indented output would exceed line_length.
    for warning in &result {
        if let Some(fix) = &warning.fix {
            assert!(
                !fix.replacement.contains("one two three four five six"),
                "Fixer must not join continuation lines when the indented output exceeds line_length: {:?}",
                fix.replacement
            );
        }
    }
}

#[test]
fn test_semantic_line_breaks_nested_list_continuation_indentation() {
    // In semantic-line-breaks mode, continuation lines after a nested list must
    // keep their 2-space indent both when they are already correctly formatted
    // and when a fix is applied.
    let config = MD013Config {
        reflow: true,
        reflow_mode: ReflowMode::SemanticLineBreaks,
        line_length: crate::types::LineLength::from_const(0),
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    // Already-correct: one sentence per line, each indented. No fix should strip indent.
    let content = "- Item.\n\n  - Nested.\n\n  More lines.\n  Even more.\n";
    let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    for warning in &result {
        if let Some(fix) = &warning.fix
            && (fix.replacement.contains("More lines.") || fix.replacement.contains("Even more."))
        {
            assert!(
                fix.replacement.contains("  More lines."),
                "SemanticLineBreaks fix must preserve 2-space indent: {:?}",
                fix.replacement
            );
        }
    }

    // Two sentences on one indented line: fix must split AND preserve indent.
    let content = "- Item.\n\n  - Nested.\n\n  First sentence. Second sentence.\n";
    let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    let fix = result
        .iter()
        .find(|w| {
            w.fix
                .as_ref()
                .is_some_and(|f| f.replacement.contains("First sentence."))
        })
        .and_then(|w| w.fix.as_ref())
        .expect("Should produce a fix for two sentences on one line");

    assert!(
        fix.replacement.contains("  First sentence."),
        "SemanticLineBreaks fix must indent first sentence: {:?}",
        fix.replacement
    );
    assert!(
        fix.replacement.contains("  Second sentence."),
        "SemanticLineBreaks fix must indent second sentence: {:?}",
        fix.replacement
    );
}

#[test]
fn test_sentence_per_line_in_lists() {
    let config = MD013Config {
        reflow: true,
        reflow_mode: ReflowMode::SentencePerLine,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = "- List item one. With two sentences.\n- Another item.";
    let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    assert!(!result.is_empty(), "Should detect sentences in list items");
    // The fix should preserve list formatting
    let fix = result[0].fix.as_ref().unwrap();
    assert!(fix.replacement.starts_with("- "), "Should preserve list marker");
}

#[test]
fn test_reflow_preserves_code_blocks_in_list_items() {
    let rule = MD013LineLength::from_config_struct(MD013Config {
        reflow: true,
        reflow_mode: ReflowMode::Normalize,
        line_length: crate::types::LineLength::from_const(80),
        ..Default::default()
    });
    for code in [
        "       code_block()\n       more_code()",
        "   ```rust\n   fn foo() {}\n   let x = 1;\n   ```",
        "   ~~~markdown\n   This shows ```python\n   code = True\n   ```\n   ~~~",
        "   ````markdown\n   Shows ```python in code\n   ```\n   text here\n   ````",
    ] {
        let suffix = format!("\n\n{code}\n\n   Second paragraph.");
        let content = format!(
            "1. This paragraph contains enough prose to exceed the configured line limit and require wrapping before the code block.{suffix}"
        );
        let ctx = crate::lint_context::LintContext::new(&content, crate::config::MarkdownFlavor::Standard, None);
        let warnings = rule.check(&ctx).unwrap();
        assert!(!warnings.is_empty(), "Fixture must require reflow: {content:?}");
        let fixed = rule.fix(&ctx).unwrap();
        assert_ne!(fixed, content, "The test must exercise a real fix");
        assert!(
            fixed.ends_with(&suffix),
            "Code and following paragraph must be preserved exactly: {fixed:?}"
        );
        let fixed_ctx = crate::lint_context::LintContext::new(&fixed, crate::config::MarkdownFlavor::Standard, None);
        assert!(
            rule.check(&fixed_ctx).unwrap().is_empty(),
            "Reflow must resolve the warning: {fixed:?}"
        );
        assert_eq!(rule.fix(&fixed_ctx).unwrap(), fixed, "Reflow must be idempotent");
    }
}

#[test]
fn test_nested_list_in_multi_paragraph_item() {
    // Nested list items break out of the parent and are processed independently.
    // The parent item should only contain its own content.
    let config = MD013Config {
        reflow: true,
        reflow_mode: ReflowMode::Normalize,
        line_length: crate::types::LineLength::from_const(999999),
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = "1. First paragraph.\n\n   - Nested item\n     continuation\n\n   Second paragraph.";
    let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    // Parent is single-line "First paragraph." — nothing to normalize, no parent warning.
    // The nested item "- Nested item\n     continuation" has multi-line content,
    // so it gets a normalize warning at line 3 (the nested item).
    let parent_warnings: Vec<_> = result.iter().filter(|w| w.line == 1).collect();
    assert!(
        parent_warnings.is_empty(),
        "Parent single-line item should not produce a warning: {:?}",
        parent_warnings.iter().map(|w| (&w.message, w.line)).collect::<Vec<_>>()
    );

    assert_eq!(result.len(), 1, "Fixture must produce a reflow warning: {result:?}");
    let fixed = rule.fix(&ctx).unwrap();
    assert_eq!(
        fixed,
        "1. First paragraph.\n\n   - Nested item continuation\n\n   Second paragraph."
    );
    let fixed_ctx = crate::lint_context::LintContext::new(&fixed, crate::config::MarkdownFlavor::Standard, None);
    assert!(rule.check(&fixed_ctx).unwrap().is_empty());
}

#[test]
fn test_sibling_list_item_breaks_parent() {
    let config = MD013Config {
        reflow: true,
        reflow_mode: ReflowMode::Normalize,
        line_length: crate::types::LineLength::from_const(999999),
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    // Sibling list item (at indent 0, before parent marker at 3)
    let content = "1. First item\n   continuation.\n2. Second item";
    let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    assert_eq!(result.len(), 1, "Fixture must produce a reflow warning: {result:?}");
    let fixed = rule.fix(&ctx).unwrap();
    assert_eq!(fixed, "1. First item continuation.\n2. Second item");
    let fixed_ctx = crate::lint_context::LintContext::new(&fixed, crate::config::MarkdownFlavor::Standard, None);
    assert!(rule.check(&fixed_ctx).unwrap().is_empty());
}

#[test]
fn test_nested_list_at_continuation_indent_preserved() {
    // Nested list items break out of the parent and are processed independently.
    // The parent collects its own paragraph content; nested items are separate.
    let config = MD013Config {
        reflow: true,
        reflow_mode: ReflowMode::Normalize,
        line_length: crate::types::LineLength::from_const(999999),
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    // Parent "1. Parent paragraph\n   with continuation." has two content lines → normalize merges them.
    // Nested items break out and are processed independently.
    let content = "1. Parent paragraph\n   with continuation.\n\n   - Nested at 3 spaces\n   - Another nested\n\n   After nested.";
    let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    assert_eq!(result.len(), 1, "Fixture must produce a reflow warning: {result:?}");
    let fixed = rule.fix(&ctx).unwrap();
    assert_eq!(
        fixed,
        "1. Parent paragraph with continuation.\n\n   - Nested at 3 spaces\n   - Another nested\n\n   After nested."
    );
    let fixed_ctx = crate::lint_context::LintContext::new(&fixed, crate::config::MarkdownFlavor::Standard, None);
    assert!(rule.check(&fixed_ctx).unwrap().is_empty());
}

#[test]
fn test_paragraphs_false_skips_regular_text() {
    // Test that paragraphs=false skips checking regular text
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(50),
        paragraphs: false, // Don't check paragraphs
        blockquotes: true,
        code_blocks: true,
        code_spans: true,
        tables: true,
        headings: true,
        strict: false,
        stern: false,
        heading_line_length: None,
        code_block_line_length: None,
        reflow: false,
        reflow_mode: ReflowMode::default(),
        length_mode: LengthMode::default(),
        abbreviations: Vec::new(),
        require_sentence_capital: true,
        ignore_link_urls: true,
        atomic_spans: true,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content =
        "This is a very long line of regular text that exceeds fifty characters and should not trigger a warning.";
    let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    // Should not report any warnings when paragraphs=false
    assert_eq!(
        result.len(),
        0,
        "Should not warn about long paragraph text when paragraphs=false"
    );
}

#[test]
fn test_paragraphs_false_still_checks_code_blocks() {
    // Test that paragraphs=false still checks code blocks
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(50),
        paragraphs: false, // Don't check paragraphs
        blockquotes: true,
        code_blocks: true, // But DO check code blocks
        code_spans: true,
        tables: true,
        headings: true,
        strict: false,
        stern: false,
        heading_line_length: None,
        code_block_line_length: None,
        reflow: false,
        reflow_mode: ReflowMode::default(),
        length_mode: LengthMode::default(),
        abbreviations: Vec::new(),
        require_sentence_capital: true,
        ignore_link_urls: true,
        atomic_spans: true,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = r#"```
This is a very long line in a code block that exceeds fifty characters.
```"#;
    let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    // SHOULD report warnings for code blocks even when paragraphs=false
    assert_eq!(
        result.len(),
        1,
        "Should warn about long lines in code blocks even when paragraphs=false"
    );
}

#[test]
fn test_paragraphs_false_still_checks_headings() {
    // Test that paragraphs=false still checks headings
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(50),
        paragraphs: false, // Don't check paragraphs
        blockquotes: true,
        code_blocks: true,
        code_spans: true,
        tables: true,
        headings: true, // But DO check headings
        strict: false,
        stern: false,
        heading_line_length: None,
        code_block_line_length: None,
        reflow: false,
        reflow_mode: ReflowMode::default(),
        length_mode: LengthMode::default(),
        abbreviations: Vec::new(),
        require_sentence_capital: true,
        ignore_link_urls: true,
        atomic_spans: true,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = "# This is a very long heading that exceeds fifty characters and should trigger a warning";
    let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    // SHOULD report warnings for headings even when paragraphs=false
    assert_eq!(
        result.len(),
        1,
        "Should warn about long headings even when paragraphs=false"
    );
}

#[test]
fn test_paragraphs_false_with_reflow_sentence_per_line() {
    // Test issue #121 use case: paragraphs=false with sentence-per-line reflow
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(80),
        paragraphs: false,
        blockquotes: true,
        code_blocks: true,
        code_spans: true,
        tables: true,
        headings: false,
        strict: false,
        stern: false,
        heading_line_length: None,
        code_block_line_length: None,
        reflow: true,
        reflow_mode: ReflowMode::SentencePerLine,
        length_mode: LengthMode::default(),
        abbreviations: Vec::new(),
        require_sentence_capital: true,
        ignore_link_urls: true,
        atomic_spans: true,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = "This is a very long sentence that exceeds eighty characters and contains important information that should not be flagged.";
    let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    // Should NOT warn when paragraphs=false
    assert_eq!(
        result.len(),
        0,
        "Should not warn about long sentences when paragraphs=false"
    );
}

#[test]
fn test_paragraphs_true_checks_regular_text() {
    // Test that paragraphs=true (default) checks regular text
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(50),
        paragraphs: true, // Default: DO check paragraphs
        blockquotes: true,
        code_blocks: true,
        code_spans: true,
        tables: true,
        headings: true,
        strict: false,
        stern: false,
        heading_line_length: None,
        code_block_line_length: None,
        reflow: false,
        reflow_mode: ReflowMode::default(),
        length_mode: LengthMode::default(),
        abbreviations: Vec::new(),
        require_sentence_capital: true,
        ignore_link_urls: true,
        atomic_spans: true,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = "This is a very long line of regular text that exceeds fifty characters.";
    let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    // SHOULD report warnings when paragraphs=true
    assert_eq!(
        result.len(),
        1,
        "Should warn about long paragraph text when paragraphs=true"
    );
}

#[test]
fn test_line_length_zero_disables_all_checks() {
    // Test that line_length = 0 disables all line length checks
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(0), // 0 = no limit
        paragraphs: true,
        blockquotes: true,
        code_blocks: true,
        code_spans: true,
        tables: true,
        headings: true,
        strict: false,
        stern: false,
        heading_line_length: None,
        code_block_line_length: None,
        reflow: false,
        reflow_mode: ReflowMode::default(),
        length_mode: LengthMode::default(),
        abbreviations: Vec::new(),
        require_sentence_capital: true,
        ignore_link_urls: true,
        atomic_spans: true,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = "This is a very very very very very very very very very very very very very very very very very very very very very very very very long line that would normally trigger MD013.";
    let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    // Should NOT warn when line_length = 0
    assert_eq!(
        result.len(),
        0,
        "Should not warn about any line length when line_length = 0"
    );
}

#[test]
fn test_line_length_zero_with_headings() {
    // Test that line_length = 0 disables checks even for headings
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(0), // 0 = no limit
        paragraphs: true,
        blockquotes: true,
        code_blocks: true,
        code_spans: true,
        tables: true,
        headings: true, // Even with headings enabled
        strict: false,
        stern: false,
        heading_line_length: None,
        code_block_line_length: None,
        reflow: false,
        reflow_mode: ReflowMode::default(),
        length_mode: LengthMode::default(),
        abbreviations: Vec::new(),
        require_sentence_capital: true,
        ignore_link_urls: true,
        atomic_spans: true,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = "# This is a very very very very very very very very very very very very very very very very very very very very very long heading";
    let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    // Should NOT warn when line_length = 0
    assert_eq!(
        result.len(),
        0,
        "Should not warn about heading line length when line_length = 0"
    );
}

#[test]
fn test_line_length_zero_with_code_blocks() {
    // Test that line_length = 0 disables checks even for code blocks
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(0), // 0 = no limit
        paragraphs: true,
        blockquotes: true,
        code_blocks: true, // Even with code_blocks enabled
        code_spans: true,
        tables: true,
        headings: true,
        strict: false,
        stern: false,
        heading_line_length: None,
        code_block_line_length: None,
        reflow: false,
        reflow_mode: ReflowMode::default(),
        length_mode: LengthMode::default(),
        abbreviations: Vec::new(),
        require_sentence_capital: true,
        ignore_link_urls: true,
        atomic_spans: true,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = "```\nThis is a very very very very very very very very very very very very very very very very very very very very very long code line\n```";
    let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    // Should NOT warn when line_length = 0
    assert_eq!(
        result.len(),
        0,
        "Should not warn about code block line length when line_length = 0"
    );
}

#[test]
fn test_line_length_zero_with_sentence_per_line_reflow() {
    // Test issue #121 use case: line_length = 0 with sentence-per-line reflow
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(0), // 0 = no limit
        paragraphs: true,
        blockquotes: true,
        code_blocks: true,
        code_spans: true,
        tables: true,
        headings: true,
        strict: false,
        stern: false,
        heading_line_length: None,
        code_block_line_length: None,
        reflow: true,
        reflow_mode: ReflowMode::SentencePerLine,
        length_mode: LengthMode::default(),
        abbreviations: Vec::new(),
        require_sentence_capital: true,
        ignore_link_urls: true,
        atomic_spans: true,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = "This is sentence one. This is sentence two. This is sentence three.";
    let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    // Should have warnings with fixes (reflow enabled)
    assert_eq!(result.len(), 1, "Should provide reflow fix for multiple sentences");
    assert!(result[0].fix.is_some(), "Should have a fix available");
}

#[test]
fn test_line_length_zero_config_parsing() {
    // Test that line_length = 0 can be parsed from TOML config
    let toml_str = r#"
        line-length = 0
        paragraphs = true
        reflow = true
        reflow-mode = "sentence-per-line"
    "#;
    let config: MD013Config = toml::from_str(toml_str).unwrap();
    assert_eq!(config.line_length.get(), 0, "Should parse line_length = 0");
    assert!(config.line_length.is_unlimited(), "Should be unlimited");
    assert!(config.paragraphs);
    assert!(config.reflow);
    assert_eq!(config.reflow_mode, ReflowMode::SentencePerLine);
}

#[test]
fn test_template_directives_as_paragraph_boundaries() {
    // mdBook template tags should act as paragraph boundaries
    let content = r#"Some regular text here.

{{#tabs }}
{{#tab name="Tab 1" }}

More text in the tab.

{{#endtab }}
{{#tabs }}

Final paragraph.
"#;

    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(80),
        code_blocks: true,
        code_spans: true,
        tables: true,
        headings: true,
        paragraphs: true,
        blockquotes: true,
        strict: false,
        stern: false,
        heading_line_length: None,
        code_block_line_length: None,
        reflow: true,
        reflow_mode: ReflowMode::SentencePerLine,
        length_mode: LengthMode::default(),
        abbreviations: Vec::new(),
        require_sentence_capital: true,
        ignore_link_urls: true,
        atomic_spans: true,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);
    let result = rule.check(&ctx).unwrap();

    // Template directives should not be flagged as "multiple sentences"
    // because they act as paragraph boundaries
    for warning in &result {
        assert!(
            !warning.message.contains("multiple sentences"),
            "Template directives should not trigger 'multiple sentences' warning. Got: {}",
            warning.message
        );
    }
}

#[test]
fn test_template_directive_detection() {
    // Handlebars/mdBook/Mustache syntax
    assert!(is_template_directive_only("{{#tabs }}"));
    assert!(is_template_directive_only("{{#endtab }}"));
    assert!(is_template_directive_only("{{variable}}"));
    assert!(is_template_directive_only("  {{#tabs }}  "));

    // Jinja2/Liquid syntax
    assert!(is_template_directive_only("{% for item in items %}"));
    assert!(is_template_directive_only("{%endfor%}"));
    assert!(is_template_directive_only("  {% if condition %}  "));

    // Not template directives
    assert!(!is_template_directive_only("This is {{variable}} in text"));
    assert!(!is_template_directive_only("{{incomplete"));
    assert!(!is_template_directive_only("incomplete}}"));
    assert!(!is_template_directive_only(""));
    assert!(!is_template_directive_only("   "));
    assert!(!is_template_directive_only("Regular text"));
}

#[test]
fn test_mixed_content_with_templates() {
    // Lines with mixed content should NOT be treated as template directives
    let content = "This has {{variable}} in the middle.";
    assert!(!is_template_directive_only(content));

    let content2 = "Start {{#something}} end";
    assert!(!is_template_directive_only(content2));
}

#[test]
fn test_reflow_preserves_mkdocstrings_autodoc_block() {
    // Issue #396: mkdocstrings autodoc blocks with indented YAML options must not be reflowed
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(80),
        paragraphs: true,
        blockquotes: true,
        code_blocks: true,
        code_spans: true,
        tables: true,
        headings: true,
        strict: false,
        stern: false,
        heading_line_length: None,
        code_block_line_length: None,
        reflow: true,
        reflow_mode: ReflowMode::SemanticLineBreaks,
        length_mode: LengthMode::default(),
        abbreviations: Vec::new(),
        require_sentence_capital: true,
        ignore_link_urls: true,
        atomic_spans: true,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = "::: path.to.module\n    options:\n      group_by_category: false\n      members:\n";
    let ctx = LintContext::new(content, MarkdownFlavor::MkDocs, None);
    let result = rule.check(&ctx).unwrap();

    let reflow_fixes: Vec<_> = result.iter().filter(|w| w.fix.is_some()).collect();
    assert!(
        reflow_fixes.is_empty(),
        "mkdocstrings autodoc blocks should not be reflowed, got {reflow_fixes:?}"
    );
}

#[test]
fn test_reflow_preserves_mkdocstrings_with_identifier() {
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(80),
        paragraphs: true,
        blockquotes: true,
        code_blocks: true,
        code_spans: true,
        tables: true,
        headings: true,
        strict: false,
        stern: false,
        heading_line_length: None,
        code_block_line_length: None,
        reflow: true,
        reflow_mode: ReflowMode::SentencePerLine,
        length_mode: LengthMode::default(),
        abbreviations: Vec::new(),
        require_sentence_capital: true,
        ignore_link_urls: true,
        atomic_spans: true,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content =
        "::: my_module.MyClass\n    handler: python\n    options:\n      show_source: true\n      heading_level: 3\n";
    let ctx = LintContext::new(content, MarkdownFlavor::MkDocs, None);
    let result = rule.check(&ctx).unwrap();

    let reflow_fixes: Vec<_> = result.iter().filter(|w| w.fix.is_some()).collect();
    assert!(
        reflow_fixes.is_empty(),
        "mkdocstrings autodoc blocks should not produce reflow fixes, got {reflow_fixes:?}"
    );
}

#[test]
fn test_reflow_preserves_mkdocstrings_surrounded_by_paragraphs() {
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(40),
        paragraphs: true,
        blockquotes: true,
        code_blocks: true,
        code_spans: true,
        tables: true,
        headings: true,
        strict: false,
        stern: false,
        heading_line_length: None,
        code_block_line_length: None,
        reflow: true,
        reflow_mode: ReflowMode::SemanticLineBreaks,
        length_mode: LengthMode::default(),
        abbreviations: Vec::new(),
        require_sentence_capital: true,
        ignore_link_urls: true,
        atomic_spans: true,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = "This is a long paragraph that exceeds the forty character line length limit.\n\n::: my_module.MyClass\n    handler: python\n    options:\n      show_source: true\n\nAnother long paragraph that also exceeds the forty character line length limit.\n";
    let ctx = LintContext::new(content, MarkdownFlavor::MkDocs, None);
    let result = rule.check(&ctx).unwrap();

    for warning in &result {
        if let Some(ref fix) = warning.fix {
            let fixed = &fix.replacement;
            assert!(
                !fixed.contains("handler:") && !fixed.contains("show_source:"),
                "mkdocstrings YAML options should not appear in reflow fixes: {fixed}"
            );
        }
    }
}

#[test]
fn test_reflow_mkdocstrings_not_detected_in_standard_flavor() {
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(80),
        paragraphs: true,
        blockquotes: true,
        code_blocks: true,
        code_spans: true,
        tables: true,
        headings: true,
        strict: false,
        stern: false,
        heading_line_length: None,
        code_block_line_length: None,
        reflow: true,
        reflow_mode: ReflowMode::SemanticLineBreaks,
        length_mode: LengthMode::default(),
        abbreviations: Vec::new(),
        require_sentence_capital: true,
        ignore_link_urls: true,
        atomic_spans: true,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    // In standard flavor, this content is not treated as mkdocstrings
    let content = "::: my_module.MyClass\n    handler: python\n    options:\n      show_source: true\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let _result = rule.check(&ctx).unwrap();
    // Just verify it doesn't panic — behavior differs per flavor
}

#[test]
fn test_reflow_preserves_mkdocstrings_with_blank_line_in_block() {
    // Blank lines within an autodoc block should not break preservation
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(80),
        paragraphs: true,
        blockquotes: true,
        code_blocks: true,
        code_spans: true,
        tables: true,
        headings: true,
        strict: false,
        stern: false,
        heading_line_length: None,
        code_block_line_length: None,
        reflow: true,
        reflow_mode: ReflowMode::SemanticLineBreaks,
        length_mode: LengthMode::default(),
        abbreviations: Vec::new(),
        require_sentence_capital: true,
        ignore_link_urls: true,
        atomic_spans: true,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = "::: path.to.module\n    handler: python\n\n    options:\n      show_source: true\n";
    let ctx = LintContext::new(content, MarkdownFlavor::MkDocs, None);
    let result = rule.check(&ctx).unwrap();

    let reflow_fixes: Vec<_> = result.iter().filter(|w| w.fix.is_some()).collect();
    assert!(
        reflow_fixes.is_empty(),
        "mkdocstrings blocks with blank lines should not be reflowed, got {reflow_fixes:?}"
    );
}

// ─── Semantic link understanding tests ───

#[test]
fn test_semantic_link_basic_suppression() {
    // Line is 70 chars. With limit 40, it exceeds.
    // But text without URL is: "Click [here] now." = 18 chars, well under 40.
    let rule = MD013LineLength::new(40, false, false, false, false);
    let content = "Click [here](https://example.com/very/long/path/to/resource/page) now.";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    assert!(
        result.is_empty(),
        "Should suppress warning when URL removal brings line within limit"
    );
}

#[test]
fn test_semantic_link_text_still_too_long() {
    // Even removing URLs, the text content itself exceeds the limit
    let rule = MD013LineLength::new(30, false, false, false, false);
    let content = "This is very long text that exceeds the limit [link](https://example.com) more text here";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    assert!(!result.is_empty(), "Should warn when text alone exceeds limit");
}

#[test]
fn test_semantic_link_multiple_links() {
    // Two inline links on one line. Text-only: "See [foo] and [bar] here." = 26 chars
    let rule = MD013LineLength::new(40, false, false, false, false);
    let content = "See [foo](https://example.com/foo/path) and [bar](https://example.com/bar/path) here.";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    assert!(
        result.is_empty(),
        "Should suppress when multiple links' URLs account for the excess"
    );
}

#[test]
fn test_semantic_link_image_suppression() {
    // Image: ![photo](long-url) → text-only is "![photo]" (8 chars)
    let rule = MD013LineLength::new(40, false, false, false, false);
    let content = "See ![photo](https://example.com/images/very/long/path/photo.jpg) here.";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    assert!(
        result.is_empty(),
        "Should suppress when image URL accounts for the excess"
    );
}

#[test]
fn test_semantic_link_reference_links_no_savings() {
    // Reference links have no inline URL to strip — no savings possible.
    let rule = MD013LineLength::new(30, false, false, false, false);
    let content = "This is a line with a [reference link][ref] that is quite long and exceeds the limit.\n\n[ref]: https://example.com";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    // Line 1 has no inline URLs, so semantic link check can't help
    let line1_warnings: Vec<_> = result.iter().filter(|w| w.line == 1).collect();
    assert!(!line1_warnings.is_empty(), "Reference links provide no URL savings");
}

#[test]
fn test_semantic_link_strict_mode_no_suppression() {
    // In strict mode, semantic link understanding is disabled
    let rule = MD013LineLength::new(40, false, false, false, true);
    let content = "Click [here](https://example.com/very/long/path/to/resource/page) now.";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    assert!(
        !result.is_empty(),
        "Strict mode should not suppress even when URL accounts for excess"
    );
}

#[test]
fn test_semantic_link_with_title() {
    // Link with title: [text](url "title") — entire construct is savings
    let rule = MD013LineLength::new(40, false, false, false, false);
    let content = "Click [here](https://example.com/path \"A helpful title\") now.";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    assert!(
        result.is_empty(),
        "Should suppress when link with title URL accounts for excess"
    );
}

#[test]
fn test_semantic_link_nested_badge() {
    // Nested: [![badge](img-url)](link-url) — outer construct contains inner
    let rule = MD013LineLength::new(40, false, false, false, false);
    let content =
        "Status [![build](https://img.shields.io/badge/build-passing-green)](https://ci.example.com/builds/latest)";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    assert!(result.is_empty(), "Should suppress for nested badge constructs");
}

#[test]
fn test_semantic_link_no_links_on_line() {
    // No links at all — should behave exactly as before (warning)
    let rule = MD013LineLength::new(30, false, false, false, false);
    let content = "This is a very long line without any links that definitely exceeds thirty chars.";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    assert!(!result.is_empty(), "Should warn when no links to strip");
}

#[test]
fn test_semantic_link_autolinks_no_savings() {
    // Autolinks <url> can't be shortened — they display the URL itself.
    // Autolinks are LinkType::Autolink, not Inline — they don't contribute savings.
    // This test verifies autolinks don't interfere with the semantic link check.
    let rule = MD013LineLength::new(40, false, false, false, false);
    let content = "Visit <https://example.com/very/long/path/to/resource/page> for details.";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let _result = rule.check(&ctx).unwrap();
}

#[test]
fn test_semantic_link_mixed_inline_and_reference() {
    // One inline link and one reference link — only the inline link provides savings
    let rule = MD013LineLength::new(50, false, false, false, false);
    let content = "See [docs](https://example.com/long/docs/path) and [more][ref] for details and info.\n\n[ref]: https://example.com";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    let line1_warnings: Vec<_> = result.iter().filter(|w| w.line == 1).collect();
    assert!(
        line1_warnings.is_empty(),
        "Inline link savings should bring line within limit"
    );
}

#[test]
fn test_semantic_link_bold_text_in_link() {
    // Bold formatting inside link text: [**bold**](url)
    // link.text is raw source "**bold**", so text_only_len correctly includes the ** markers
    let rule = MD013LineLength::new(40, false, false, false, false);
    let content = "Click [**important docs**](https://example.com/very/long/path/docs) now.";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    // text-only: "Click [**important docs**] now." = 31 chars, under 40
    assert!(result.is_empty(), "Should handle markdown formatting inside link text");
}

#[test]
fn test_semantic_link_code_span_in_link() {
    // Code span inside link text: [`code`](url)
    let rule = MD013LineLength::new(30, false, false, false, false);
    let content = "See [`Config`](https://example.com/long/api/Config) here.";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    // text-only: "See [`Config`] here." = 20 chars, under 30
    assert!(result.is_empty(), "Should handle code spans inside link text");
}

#[test]
fn test_semantic_link_url_with_parentheses() {
    // URL with parentheses (e.g., Wikipedia links)
    let rule = MD013LineLength::new(40, false, false, false, false);
    let content = "See [article](https://en.wikipedia.org/wiki/Rust_(programming_language)) here.";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    // text-only: "See [article] here." = 19 chars, under 40
    assert!(result.is_empty(), "Should handle URLs with parentheses");
}

#[test]
fn test_semantic_link_only_partial_savings() {
    // Link provides some savings but not enough
    let rule = MD013LineLength::new(50, false, false, false, false);
    // 75 chars raw. Link construct is [link](https://x.co) = 21 chars. text-only = [link] = 6 chars.
    // savings = 15. text_only_length = 75 - 15 = 60, still over 50.
    let content = "This is quite a long line of text with a short [link](https://x.co) and more text after it.";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    assert!(
        !result.is_empty(),
        "Should warn when savings aren't enough to bring under limit"
    );
}

#[test]
fn test_semantic_link_boundary_exactly_at_limit() {
    // Text-only length is exactly equal to the limit — should suppress (<=)
    // "X [t](https://example.com/path1234)" = 37 chars raw
    // Text-only: "X [t]" = 5 chars
    // We need text-only == limit. Let's construct carefully:
    // limit=20, text-only should be exactly 20
    let rule = MD013LineLength::new(20, false, false, false, false);
    // "abcdefghijklm [xy](https://example.com/long)" = text-only is "abcdefghijklm [xy]" = 19 chars
    // Need exactly 20: "abcdefghijklmnop [x](https://example.com/long/path)" text-only = "abcdefghijklmnop [x]" = 20
    let content = "abcdefghijklmnop [x](https://example.com/long/path)";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    assert!(
        result.is_empty(),
        "Should suppress when text-only length equals limit exactly"
    );
}

#[test]
fn test_semantic_link_boundary_one_over_limit() {
    // Text-only length is one over the limit — should warn.
    // Must also fail the trailing-word check to reach the semantic check.
    // Content: two links close together so trailing-word replacement doesn't help.
    let rule = MD013LineLength::new(40, false, false, false, false);
    // text-only = "abcdefghijklmnopqrstuvwxyz0123456789ab [x] [y]" = 47 chars, over 40
    // trailing-word check: last word is "[y](url2)" → replacement still over 40
    let content = "abcdefghijklmnopqrstuvwxyz0123456789ab [x](https://a.co/1) [y](https://b.co/2)";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    assert!(!result.is_empty(), "Should warn when text-only length exceeds limit");
}

#[test]
fn test_semantic_link_empty_link_text() {
    // Empty link text: [](url) is valid — text-only is "[]" (2 chars)
    let rule = MD013LineLength::new(20, false, false, false, false);
    let content = "See [](https://example.com/very/long/path/to/resource) here.";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    assert!(result.is_empty(), "Should handle empty link text correctly");
}

#[test]
fn test_semantic_link_empty_image_alt() {
    // Empty alt text: ![](url) is valid — text-only is "![]" (3 chars)
    let rule = MD013LineLength::new(20, false, false, false, false);
    let content = "See ![](https://example.com/very/long/path/to/resource) here.";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    assert!(result.is_empty(), "Should handle empty image alt text correctly");
}

#[test]
fn test_semantic_link_entire_line_is_link() {
    // The entire line is a single link
    let rule = MD013LineLength::new(30, false, false, false, false);
    let content = "[documentation](https://example.com/very/long/path/to/documentation/page/section)";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    // Text-only: "[documentation]" = 15 chars, under 30
    assert!(
        result.is_empty(),
        "Should suppress when entire line is a link with short text"
    );
}

#[test]
fn test_semantic_link_in_blockquote() {
    // Blockquote with inline link
    let rule = MD013LineLength::new(40, false, false, false, false);
    let content = "> See the [guide](https://example.com/very/long/path/to/guide) for details.";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    // Text-only: "> See the [guide] for details." = ~31 chars, under 40
    assert!(result.is_empty(), "Should suppress link URL excess in blockquotes");
}

#[test]
fn test_semantic_link_long_text_short_url() {
    // Long link text but short URL — savings are tiny, won't help
    let rule = MD013LineLength::new(40, false, false, false, false);
    let content = "See the [very long descriptive link text that explains everything](https://x.co) here.";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    // Text-only: "See the [very long descriptive link text that explains everything] here." = 72 chars
    // Still well over 40
    assert!(!result.is_empty(), "Should warn when link text itself is long");
}

#[test]
fn test_semantic_link_multiple_images() {
    // Multiple images on one line
    let rule = MD013LineLength::new(40, false, false, false, false);
    let content = "![a](https://example.com/img/long1.png) ![b](https://example.com/img/long2.png)";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    // Text-only: "![a] ![b]" = 9 chars, well under 40
    assert!(
        result.is_empty(),
        "Should suppress when multiple image URLs account for excess"
    );
}

#[test]
fn test_semantic_link_in_list_item() {
    // List item with inline link
    let rule = MD013LineLength::new(40, false, false, false, false);
    let content = "- Click [here](https://example.com/very/long/path/to/resource/page) now.";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    // Text-only: "- Click [here] now." = 19 chars, under 40
    assert!(result.is_empty(), "Should suppress link URL excess in list items");
}

#[test]
fn test_standalone_link_exempt_when_text_exceeds_limit() {
    // Even when the link text itself exceeds the limit, standalone links are exempt
    // because there's no way to shorten them without breaking the markdown structure.
    let rule = MD013LineLength::new(30, false, false, false, false);
    let content = "[some article with a very long title for demonstration](https://example.com/long-path)";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    assert!(
        result.is_empty(),
        "Standalone link should be exempt even with long text"
    );
}

#[test]
fn test_standalone_link_in_list_exempt() {
    let rule = MD013LineLength::new(30, false, false, false, false);
    let content = "- [some article with a very long title for demonstration](https://example.com/path)";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    assert!(result.is_empty(), "Standalone link in list item should be exempt");
}

#[test]
fn test_standalone_link_in_blockquote_exempt() {
    let rule = MD013LineLength::new(30, false, false, false, false);
    let content = "> [some article with a very long title for demonstration](https://example.com/path)";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    assert!(result.is_empty(), "Standalone link in blockquote should be exempt");
}

#[test]
fn test_standalone_image_exempt() {
    let rule = MD013LineLength::new(30, false, false, false, false);
    let content = "![very long alt text description that exceeds the limit](https://example.com/image.png)";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    assert!(result.is_empty(), "Standalone image should be exempt");
}

#[test]
fn test_standalone_link_with_emphasis_exempt() {
    let rule = MD013LineLength::new(30, false, false, false, false);
    let content = "**[some article with a very long title for demonstration](https://example.com/path)**";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    assert!(result.is_empty(), "Bold standalone link should be exempt");
}

#[test]
fn test_standalone_link_not_exempt_in_strict_mode() {
    let rule = MD013LineLength::new(30, false, false, false, true);
    let content = "[some article with a very long title for demonstration](https://example.com/long-path)";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    assert!(
        !result.is_empty(),
        "Standalone link should NOT be exempt in strict mode"
    );
}

#[test]
fn test_text_before_link_not_exempt() {
    // Lines with text before the link should still be flagged when text alone exceeds limit
    let rule = MD013LineLength::new(30, false, false, false, false);
    let content = "Some text before the actual link here [title](https://example.com)";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    // text-only: "Some text before the actual link here [title]" = 45 chars > 30
    assert!(
        !result.is_empty(),
        "Line with text before link should be flagged when text exceeds limit"
    );
}

#[test]
fn test_standalone_reference_link_exempt() {
    let rule = MD013LineLength::new(30, false, false, false, false);
    let content = "[some article with a very long title for demonstration][ref1]\n\n[ref1]: https://example.com";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    assert!(result.is_empty(), "Standalone reference-style link should be exempt");
}

#[test]
fn test_blockquote_reflow_generates_fix_for_explicit_quote() {
    let config = MD013Config {
        line_length: crate::types::LineLength::new(40),
        reflow: true,
        reflow_mode: ReflowMode::Default,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = "> This is a very long blockquote line that should be reflowed by MD013 when reflow is enabled.";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    assert_eq!(result.len(), 1);
    assert!(result[0].fix.is_some(), "Expected a blockquote reflow fix");

    let fixed = rule.fix(&ctx).unwrap();
    assert_ne!(fixed, content);
    assert!(fixed.lines().all(|line| line.starts_with("> ")));
}

#[test]
fn test_blockquote_normalize_reflows_overlong_single_line() {
    let config = MD013Config {
        line_length: crate::types::LineLength::new(60),
        reflow: true,
        reflow_mode: ReflowMode::Normalize,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = "> This is a very long blockquote line that should be reflowed by MD013 in normalize mode when it exceeds the configured line length by a meaningful margin for testing.";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);

    let warnings = rule.check(&ctx).unwrap();
    assert_eq!(warnings.len(), 1, "Expected a single normalize warning");
    assert!(warnings[0].fix.is_some(), "Normalize warning should include a fix");

    let fixed = rule.fix(&ctx).unwrap();
    let lines: Vec<&str> = fixed.lines().collect();
    assert!(lines.len() > 1, "Expected blockquote to be wrapped");
    assert!(
        lines.iter().all(|line| line.starts_with("> ")),
        "Expected blockquote prefix to be preserved: {lines:?}"
    );
    assert!(
        lines.iter().all(|line| line.chars().count() <= 60),
        "Wrapped blockquote lines should respect the limit: {lines:?}"
    );
}

#[test]
fn test_blockquote_reflow_preserves_lazy_style() {
    let config = MD013Config {
        line_length: crate::types::LineLength::new(42),
        reflow: true,
        reflow_mode: ReflowMode::Default,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = "> This opening quoted line is long enough that reflow must wrap it to multiple lines and preserve style.\nthis lazy continuation should remain lazy when safe to do so.";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let fixed = rule.fix(&ctx).unwrap();
    let fixed_lines: Vec<&str> = fixed.lines().collect();

    assert!(!fixed_lines.is_empty());
    assert!(fixed_lines[0].starts_with("> "));
    assert!(
        fixed_lines.iter().skip(1).any(|line| !line.starts_with('>')),
        "Expected at least one lazy continuation line: {fixed}"
    );
}

#[test]
fn test_blockquote_reflow_mixed_style_tie_resolves_explicit() {
    let config = MD013Config {
        line_length: crate::types::LineLength::new(44),
        reflow: true,
        reflow_mode: ReflowMode::Default,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = "> This is an explicit quoted line that is intentionally long for wrapping behavior.\nlazy continuation text that participates in the same quote paragraph.\n> Another explicit continuation line to create a style tie for continuations.";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let fixed = rule.fix(&ctx).unwrap();
    let fixed_lines: Vec<&str> = fixed.lines().collect();

    assert!(!fixed_lines.is_empty());
    assert!(
        fixed_lines.iter().all(|line| line.starts_with("> ")),
        "Tie should resolve to explicit continuation style: {fixed}"
    );
}

#[test]
fn test_blockquote_reflow_preserves_nested_prefix_style() {
    let config = MD013Config {
        line_length: crate::types::LineLength::new(40),
        reflow: true,
        reflow_mode: ReflowMode::Default,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = "> > This nested quote paragraph is very long and should be wrapped while preserving the spaced nested prefix style.";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let fixed = rule.fix(&ctx).unwrap();

    assert!(
        fixed.lines().all(|line| line.starts_with("> > ")),
        "Expected spaced nested blockquote prefix to be preserved: {fixed}"
    );
}

#[test]
fn test_blockquote_reflow_preserves_hard_break_markers() {
    let config = MD013Config {
        line_length: crate::types::LineLength::new(36),
        reflow: true,
        reflow_mode: ReflowMode::Default,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    // Line 0 ends with backslash hard break; line 1 is a lazy continuation but
    // follows a hard-break segment, so it becomes a separate paragraph.
    let content = "> This quoted line ends with a hard break marker and should keep it after wrapping.\\\nsecond sentence that should remain in the same quote paragraph and be wrapped.";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let fixed = rule.fix(&ctx).unwrap();

    // The backslash marker must appear on a blockquote line (with "> " prefix),
    // not on an unwrapped or lazy continuation line.
    assert!(
        fixed.lines().any(|line| line.starts_with("> ") && line.ends_with('\\')),
        "Expected hard break marker on a '> '-prefixed blockquote line: {fixed}"
    );

    // There should be exactly one hard-break marker in the output.
    let backslash_count = fixed.lines().filter(|l| l.ends_with('\\')).count();
    assert_eq!(
        backslash_count, 1,
        "Expected exactly one hard break marker in output, got {backslash_count}: {fixed}"
    );

    // All lines before the marker line must NOT end with '\' (marker is at segment boundary).
    let lines: Vec<&str> = fixed.lines().collect();
    let marker_pos = lines.iter().position(|l| l.ends_with('\\')).unwrap();
    for line in &lines[..marker_pos] {
        assert!(
            !line.ends_with('\\'),
            "Found unexpected backslash before segment boundary in: {line:?}\nFull output: {fixed}"
        );
    }
}

/// Issue #676: a long list item inside a blockquote should reflow the same way
/// a top-level list item does, instead of being silently left over-long.
#[test]
fn test_blockquote_list_item_reflows_in_normalize_mode() {
    let config = MD013Config {
        line_length: crate::types::LineLength::new(90),
        reflow: true,
        reflow_mode: ReflowMode::Normalize,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = "> - asdfkasjdhfla ksdjfhla ksdfhalksd jfhlaksdjf halksjdf akljsdh flkasjdhflkasjdhflka jshflk ajshf lkajsflkajsd flkaj dflkaj sdflkaj hdsfklja hsdlfkj ahsdfkh";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);

    let warnings = rule.check(&ctx).unwrap();
    assert_eq!(warnings.len(), 1, "Expected a single reflow warning: {warnings:?}");
    assert!(
        warnings[0].fix.is_some(),
        "Blockquote list item should get a reflow fix"
    );

    let fixed = rule.fix(&ctx).unwrap();
    let lines: Vec<&str> = fixed.lines().collect();
    assert_eq!(
        lines.len(),
        2,
        "Expected the long list item to wrap to two lines: {fixed:?}"
    );
    assert!(
        lines[0].starts_with("> - "),
        "First line keeps the list marker: {fixed:?}"
    );
    assert_eq!(
        &lines[1][..4],
        ">   ",
        "Continuation aligns under the list content: {fixed:?}"
    );
    assert!(
        lines.iter().all(|line| line.chars().count() <= 90),
        "Wrapped lines should respect the limit: {fixed:?}"
    );
}

/// An ordered list item in a blockquote wraps with the marker width (`1. ` = 3)
/// reflected in the continuation indent.
#[test]
fn test_blockquote_ordered_list_item_reflows() {
    let config = MD013Config {
        line_length: crate::types::LineLength::new(50),
        reflow: true,
        reflow_mode: ReflowMode::Normalize,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = "> 1. This ordered blockquote list item is long enough that it must wrap across multiple lines.";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let fixed = rule.fix(&ctx).unwrap();
    let lines: Vec<&str> = fixed.lines().collect();

    assert!(lines.len() > 1, "Expected wrapping: {fixed:?}");
    assert!(
        lines[0].starts_with("> 1. "),
        "First line keeps ordered marker: {fixed:?}"
    );
    assert!(
        lines.iter().skip(1).all(|line| line.starts_with(">    ")),
        "Continuation aligns under ordered content (3-space indent): {fixed:?}"
    );
    assert!(
        lines.iter().all(|line| line.chars().count() <= 50),
        "Wrapped lines respect the limit: {fixed:?}"
    );
}

/// Multiple sibling list items in one blockquote each reflow independently.
#[test]
fn test_blockquote_multiple_list_items_each_reflow() {
    let config = MD013Config {
        line_length: crate::types::LineLength::new(60),
        reflow: true,
        reflow_mode: ReflowMode::Normalize,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = "> - First sibling item that is quite long and needs to be wrapped onto a second line here.\n> - Second sibling item that is also long enough to require wrapping across two lines as well.";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);

    let warnings = rule.check(&ctx).unwrap();
    assert_eq!(
        warnings.len(),
        2,
        "Each sibling item should produce its own fix: {warnings:?}"
    );

    let fixed = rule.fix(&ctx).unwrap();
    let lines: Vec<&str> = fixed.lines().collect();
    assert_eq!(lines.len(), 4, "Two items, each wrapped to two lines: {fixed:?}");
    assert!(lines[0].starts_with("> - "), "Item 1 marker preserved: {fixed:?}");
    assert!(lines[1].starts_with(">   "), "Item 1 continuation indented: {fixed:?}");
    assert!(lines[2].starts_with("> - "), "Item 2 marker preserved: {fixed:?}");
    assert!(lines[3].starts_with(">   "), "Item 2 continuation indented: {fixed:?}");
    assert!(
        lines.iter().all(|line| line.chars().count() <= 60),
        "All wrapped lines respect the limit: {fixed:?}"
    );
}

/// An already-wrapped blockquote list item is re-collected across its continuation
/// line and the fix is idempotent (running it again is a no-op).
#[test]
fn test_blockquote_list_item_reflow_is_idempotent() {
    let config = MD013Config {
        line_length: crate::types::LineLength::new(50),
        reflow: true,
        reflow_mode: ReflowMode::Normalize,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = "> - This blockquote list item already spans two lines\n>   but should normalize cleanly to the configured width.";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let fixed = rule.fix(&ctx).unwrap();

    let lines: Vec<&str> = fixed.lines().collect();
    assert!(lines[0].starts_with("> - "), "Marker preserved: {fixed:?}");
    assert!(
        lines.iter().skip(1).all(|line| line.starts_with(">   ")),
        "Continuations stay indented under content: {fixed:?}"
    );
    assert!(
        lines.iter().all(|line| line.chars().count() <= 50),
        "All lines respect the limit: {fixed:?}"
    );

    // Second pass must be a no-op.
    let ctx2 = LintContext::new(&fixed, MarkdownFlavor::Standard, None);
    let fixed2 = rule.fix(&ctx2).unwrap();
    assert_eq!(fixed, fixed2, "Reflow should be idempotent");
}

/// A blockquote list item that embeds a fenced code block is left untouched: the
/// fence and code must never be reflowed as prose.
#[test]
fn test_blockquote_list_item_with_code_block_preserved() {
    let config = MD013Config {
        line_length: crate::types::LineLength::new(50),
        reflow: true,
        reflow_mode: ReflowMode::Normalize,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = "> - Item intro that is long enough to exceed the configured limit by a good margin here.\n>   ```\n>   some code line that is also intentionally very long but must be preserved verbatim\n>   ```";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let fixed = rule.fix(&ctx).unwrap();

    assert_eq!(
        fixed, content,
        "Item with embedded code block must be preserved verbatim"
    );
}

/// A blockquote list item with a lazy continuation line (no `>` marker) is left
/// untouched as a whole, rather than partially reflowing only the continuation
/// and leaving the marker line over-long.
#[test]
fn test_blockquote_list_item_with_lazy_continuation_preserved() {
    let config = MD013Config {
        line_length: crate::types::LineLength::new(50),
        reflow: true,
        reflow_mode: ReflowMode::Normalize,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = "> - This is a long blockquote list item that exceeds the limit aaaa bbbb cccc\n  lazy continuation line for the item dddd eeee ffff gggg hhhh";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);

    assert_eq!(
        rule.fix(&ctx).unwrap(),
        content,
        "A lazy-continuation list item must be preserved as a whole, not partially reflowed"
    );
}

/// A link reference definition inside a blockquote list item cannot be wrapped,
/// so it must be preserved verbatim rather than split after the colon/URL.
#[test]
fn test_blockquote_list_item_link_reference_definition_preserved() {
    let config = MD013Config {
        line_length: crate::types::LineLength::new(60),
        reflow: true,
        reflow_mode: ReflowMode::Normalize,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = "> - [foo]: https://example.com/some/really/long/url/that/exceeds/limit \"A long enough title here\"";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);

    let warnings = rule.check(&ctx).unwrap();
    assert!(
        warnings.iter().all(|w| w.fix.is_none()),
        "A link reference definition must not get a reflow fix: {warnings:?}"
    );
    assert_eq!(
        rule.fix(&ctx).unwrap(),
        content,
        "Link reference definition item must be preserved verbatim"
    );
}

/// An over-long standalone link inside a blockquote list item cannot be shortened,
/// so it is left untouched (no spurious reflow fix) in non-strict mode.
#[test]
fn test_blockquote_list_item_standalone_link_preserved() {
    let config = MD013Config {
        line_length: crate::types::LineLength::new(50),
        reflow: true,
        reflow_mode: ReflowMode::Normalize,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = "> - [a link with text](https://example.com/some/very/long/path/that/exceeds/the/limit/abc)";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);

    let warnings = rule.check(&ctx).unwrap();
    assert!(
        warnings.iter().all(|w| w.fix.is_none()),
        "An unshortenable standalone link must not get a reflow fix: {warnings:?}"
    );
    assert_eq!(
        rule.fix(&ctx).unwrap(),
        content,
        "Standalone link item must be unchanged"
    );
}

/// A line that looks like a blockquote list item but lives inside a fenced code
/// block must never be reflowed: code content is literal.
#[test]
fn test_blockquote_list_item_inside_code_block_preserved() {
    let config = MD013Config {
        line_length: crate::types::LineLength::new(50),
        reflow: true,
        reflow_mode: ReflowMode::Normalize,
        code_blocks: true,
        code_spans: true,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = "```\n> - first long line inside the code block aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa cccc\n> - second long line inside the code block bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb dddd\n```";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);

    assert_eq!(
        rule.fix(&ctx).unwrap(),
        content,
        "Blockquote-looking list lines inside a code block must be preserved verbatim"
    );
}

/// A blockquote list item that embeds a GFM table is left untouched: the table
/// rows must never be reflowed as prose.
#[test]
fn test_blockquote_list_item_with_table_preserved() {
    let config = MD013Config {
        line_length: crate::types::LineLength::new(40),
        reflow: true,
        reflow_mode: ReflowMode::Normalize,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = "> - Intro text long enough to exceed the configured limit by a fair margin.\n>   | Column A | Column B |\n>   | -------- | -------- |\n>   | value aa | value bb |";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);

    assert_eq!(
        rule.fix(&ctx).unwrap(),
        content,
        "Item with an embedded table must be preserved verbatim"
    );
}

/// A GitHub-style alert (`> [!NOTE]`) nested inside a list item reflows with its
/// blockquote prefix preserved on every line, exactly like the same alert at the
/// top level. The blank `>` continuation must keep its marker (not collapse to a
/// blank line that splits the blockquote) and wrapped lines must keep `>`.
#[test]
fn test_blockquote_alert_in_list_item_preserves_marker() {
    let config = MD013Config {
        line_length: crate::types::LineLength::new(80),
        reflow: true,
        reflow_mode: ReflowMode::Normalize,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = "1. A list item:\n\n   > [!NOTE]\n   >\n   > A blockquote line inside a list that is long enough that reflow will try to wrap it.\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);

    let expected = "1. A list item:\n\n   > [!NOTE]\n   >\n   > A blockquote line inside a list that is long enough that reflow will try to\n   > wrap it.\n";
    assert_eq!(
        rule.fix(&ctx).unwrap(),
        expected,
        "Nested blockquote must keep its `>` prefix on every line"
    );
}

/// A blockquote nested in an unordered list item reflows with the list-aligned
/// blockquote prefix (`  > `, two-space marker width) preserved on every line.
#[test]
fn test_blockquote_in_unordered_list_item_preserves_marker() {
    let config = MD013Config {
        line_length: crate::types::LineLength::new(80),
        reflow: true,
        reflow_mode: ReflowMode::Normalize,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content =
        "- A list item:\n\n  > A blockquote line inside a list that is long enough that reflow will try to wrap it.\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let fixed = rule.fix(&ctx).unwrap();
    let lines: Vec<&str> = fixed.lines().collect();

    assert!(
        lines
            .iter()
            .filter(|l| l.contains("blockquote") || l.contains("wrap"))
            .count()
            >= 2,
        "Expected the long quoted line to wrap: {fixed:?}"
    );
    assert!(
        lines
            .iter()
            .filter(|l| !l.trim().is_empty() && !l.starts_with("- "))
            .all(|l| l.starts_with("  > ")),
        "Every quoted line keeps the list-aligned `  > ` prefix: {fixed:?}"
    );
    assert!(
        lines.iter().all(|l| l.chars().count() <= 80),
        "Wrapped lines respect the limit: {fixed:?}"
    );
}

/// Reflowing a blockquote nested in a list item is idempotent: the already-wrapped
/// output is a fixpoint.
#[test]
fn test_blockquote_in_list_item_reflow_is_idempotent() {
    let config = MD013Config {
        line_length: crate::types::LineLength::new(80),
        reflow: true,
        reflow_mode: ReflowMode::Normalize,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let already_wrapped = "1. A list item:\n\n   > [!NOTE]\n   >\n   > A blockquote line inside a list that is long enough that reflow will try to\n   > wrap it.\n";
    let ctx = LintContext::new(already_wrapped, MarkdownFlavor::Standard, None);
    assert_eq!(
        rule.fix(&ctx).unwrap(),
        already_wrapped,
        "Already-wrapped nested blockquote must be a fixpoint"
    );
}

/// A short blockquote nested in a list item that already fits is left untouched -
/// no spurious reflow that would strip or rewrite the `>` markers.
#[test]
fn test_short_blockquote_in_list_item_unchanged() {
    let config = MD013Config {
        line_length: crate::types::LineLength::new(80),
        reflow: true,
        reflow_mode: ReflowMode::Normalize,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = "1. A list item:\n\n   > [!NOTE]\n   >\n   > A short note.\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    assert_eq!(
        rule.fix(&ctx).unwrap(),
        content,
        "A fitting nested blockquote must be preserved verbatim"
    );
}

/// A sibling list item following a nested blockquote is still reflowed: ending the
/// item at the blockquote must not swallow or skip later siblings.
#[test]
fn test_sibling_list_item_after_nested_blockquote_reflows() {
    let config = MD013Config {
        line_length: crate::types::LineLength::new(80),
        reflow: true,
        reflow_mode: ReflowMode::Normalize,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = "1. First item:\n\n   > A quoted line inside the first item that is plainly long enough that reflow has to wrap it onto a second line.\n\n2. Second item that is itself long enough to exceed the eighty character limit and wrap.\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let fixed = rule.fix(&ctx).unwrap();
    let lines: Vec<&str> = fixed.lines().collect();

    // The quote wraps to more than one line, and every quoted line keeps `   > `.
    let quoted: Vec<&&str> = lines.iter().filter(|l| l.starts_with("   > ")).collect();
    assert!(quoted.len() >= 2, "The long quote must wrap, keeping `>`: {fixed:?}");
    // The second item must still be reflowed independently (continuation indented to 3).
    let second_idx = lines
        .iter()
        .position(|l| l.starts_with("2. "))
        .expect("second item present");
    assert!(
        lines[second_idx + 1].starts_with("   ") && !lines[second_idx + 1].starts_with("   > "),
        "Sibling item 2 still wraps as plain list prose: {fixed:?}"
    );
    assert!(
        lines.iter().all(|l| l.chars().count() <= 80),
        "All wrapped lines respect the limit: {fixed:?}"
    );
}

/// A plain (non-admonition) multi-line blockquote nested in a list item reflows
/// with `>` preserved on every line, just like an alert. Regression for the
/// follow-up to #683: the `>` markers must not be pulled into the prose
/// (stranded mid-line) and continuation lines must keep their leading `>` when
/// the quote's words are rejoined and rewrapped.
#[test]
fn test_plain_blockquote_in_list_item_preserves_markers() {
    let config = MD013Config {
        line_length: crate::types::LineLength::new(80),
        reflow: true,
        reflow_mode: ReflowMode::Normalize,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = "1. Do the setup step:\n\n   > **Why both?** This is a plain blockquote that is not a `[!NOTE]` admonition.\n   > It spans several source lines, and reflow strands the `>` marker at the end\n   > of each line when it rewraps them together.\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);

    let expected = "1. Do the setup step:\n\n   > **Why both?** This is a plain blockquote that is not a `[!NOTE]`\n   > admonition. It spans several source lines, and reflow strands the `>`\n   > marker at the end of each line when it rewraps them together.\n";
    let fixed = rule.fix(&ctx).unwrap();
    assert_eq!(fixed, expected, "Plain nested blockquote must keep `>` on every line");

    // Idempotent: the rewrapped output is a fixpoint.
    let ctx2 = LintContext::new(&fixed, MarkdownFlavor::Standard, None);
    assert_eq!(rule.fix(&ctx2).unwrap(), expected, "Reflow must be idempotent");
}

/// A nested blockquote list item (`> > - ...`) reflows with the spaced nested
/// prefix preserved on both the marker and continuation lines.
#[test]
fn test_nested_blockquote_list_item_reflows() {
    let config = MD013Config {
        line_length: crate::types::LineLength::new(50),
        reflow: true,
        reflow_mode: ReflowMode::Normalize,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = "> > - This doubly nested blockquote list item is long enough to require wrapping here.";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let fixed = rule.fix(&ctx).unwrap();
    let lines: Vec<&str> = fixed.lines().collect();

    assert!(lines.len() > 1, "Expected wrapping: {fixed:?}");
    assert!(lines[0].starts_with("> > - "), "Nested marker preserved: {fixed:?}");
    assert!(
        lines.iter().skip(1).all(|line| line.starts_with("> >   ")),
        "Continuation keeps nested prefix and list indent: {fixed:?}"
    );
    assert!(
        lines.iter().all(|line| line.chars().count() <= 50),
        "Wrapped lines respect the limit: {fixed:?}"
    );
}

/// A thematic break inside a blockquote is not a bullet list, whichever
/// whitespace separates its markers. Reflowing it as list prose destroys it.
#[test]
fn test_blockquote_thematic_break_is_not_reflowed() {
    let config = MD013Config {
        line_length: crate::types::LineLength::new(40),
        reflow: true,
        reflow_mode: ReflowMode::Normalize,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    for separator in [" ", "\t"] {
        let body = std::iter::repeat_n("-", 41).collect::<Vec<_>>().join(separator);
        let content = format!("> {body}\n");
        let ctx = LintContext::new(&content, MarkdownFlavor::Standard, None);
        assert_eq!(
            rule.fix(&ctx).unwrap(),
            content,
            "thematic break separated by {separator:?} was rewritten"
        );
    }
}

/// A GFM task-list checkbox item in a blockquote wraps with continuation lines
/// aligned under the content (the checkbox is part of the marker, not the body).
#[test]
fn test_blockquote_task_list_item_reflows() {
    let config = MD013Config {
        line_length: crate::types::LineLength::new(50),
        reflow: true,
        reflow_mode: ReflowMode::Normalize,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = "> - [ ] This task list item inside a blockquote is long enough to need wrapping.";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let fixed = rule.fix(&ctx).unwrap();
    let lines: Vec<&str> = fixed.lines().collect();

    assert!(lines.len() > 1, "Expected wrapping: {fixed:?}");
    assert!(lines[0].starts_with("> - [ ] "), "Checkbox marker preserved: {fixed:?}");

    let prefix_len = "> - [ ] ".len();
    for cont in lines.iter().skip(1) {
        assert_eq!(&cont[..2], "> ", "Continuation keeps blockquote marker: {fixed:?}");
        assert!(
            cont[2..prefix_len].chars().all(|c| c == ' '),
            "Continuation indent fills under the checkbox marker: {fixed:?}"
        );
        assert!(
            !cont[prefix_len..].starts_with(' '),
            "Continuation content aligns under the item content: {fixed:?}"
        );
    }
    assert!(
        lines.iter().all(|line| line.chars().count() <= 50),
        "Wrapped lines respect the limit: {fixed:?}"
    );
}

/// A parent item with a nested list item in a blockquote: each list item reflows
/// independently, the nested item keeping its deeper indentation.
#[test]
fn test_blockquote_nested_list_items_each_reflow() {
    let config = MD013Config {
        line_length: crate::types::LineLength::new(50),
        reflow: true,
        reflow_mode: ReflowMode::Normalize,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = "> - Parent item text that is long enough to wrap across two display lines.\n>   - Nested item text that is also long enough to wrap across two display lines.";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let fixed = rule.fix(&ctx).unwrap();
    let lines: Vec<&str> = fixed.lines().collect();

    assert!(lines[0].starts_with("> - "), "Parent marker preserved: {fixed:?}");
    assert!(
        lines.iter().any(|line| line.starts_with(">   - ")),
        "Nested marker keeps its deeper indent: {fixed:?}"
    );
    assert!(
        lines.iter().all(|line| line.chars().count() <= 50),
        "All wrapped lines respect the limit: {fixed:?}"
    );

    // Idempotent across the nested structure.
    let ctx2 = LintContext::new(&fixed, MarkdownFlavor::Standard, None);
    assert_eq!(fixed, rule.fix(&ctx2).unwrap(), "Nested reflow should be idempotent");
}

/// In Default mode, a multi-line blockquote list item that already fits the limit
/// is left as-is (line breaks are only changed when a line is too long).
#[test]
fn test_blockquote_list_item_default_mode_preserves_fitting_item() {
    let config = MD013Config {
        line_length: crate::types::LineLength::new(80),
        reflow: true,
        reflow_mode: ReflowMode::Default,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = "> - short first line\n>   short continuation line";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);

    let warnings = rule.check(&ctx).unwrap();
    assert!(
        warnings.is_empty(),
        "No reflow expected when nothing exceeds the limit: {warnings:?}"
    );
    assert_eq!(
        rule.fix(&ctx).unwrap(),
        content,
        "Fitting item must be preserved in Default mode"
    );
}

/// A short single-line blockquote list item under the limit produces no warning.
#[test]
fn test_blockquote_list_item_under_limit_no_warning() {
    let config = MD013Config {
        line_length: crate::types::LineLength::new(80),
        reflow: true,
        reflow_mode: ReflowMode::Normalize,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = "> - a short item";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);

    let warnings = rule.check(&ctx).unwrap();
    assert!(warnings.is_empty(), "Short item should not warn: {warnings:?}");
    assert_eq!(rule.fix(&ctx).unwrap(), content, "Short item must be unchanged");
}

/// In Normalize mode, a multi-line blockquote list item whose content fits on one
/// line is collapsed back to a single line.
#[test]
fn test_blockquote_list_item_normalize_collapses_to_single_line() {
    let config = MD013Config {
        line_length: crate::types::LineLength::new(80),
        reflow: true,
        reflow_mode: ReflowMode::Normalize,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = "> - short bit\n>   more text";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let fixed = rule.fix(&ctx).unwrap();

    assert_eq!(
        fixed, "> - short bit more text",
        "Fitting content should collapse: {fixed:?}"
    );
}

/// With `blockquotes = false`, blockquote list items are not reflowed at all.
#[test]
fn test_blockquote_list_item_not_reflowed_when_blockquotes_disabled() {
    let config = MD013Config {
        line_length: crate::types::LineLength::new(50),
        reflow: true,
        reflow_mode: ReflowMode::Normalize,
        blockquotes: false,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = "> - This blockquote list item is long enough that it would otherwise be wrapped here.";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);

    assert_eq!(
        rule.fix(&ctx).unwrap(),
        content,
        "blockquotes=false must leave the item untouched"
    );
}

/// Sentence-per-line mode splits a multi-sentence blockquote list item, with each
/// continuation sentence aligned under the list content.
#[test]
fn test_blockquote_list_item_sentence_per_line() {
    let config = MD013Config {
        line_length: crate::types::LineLength::new(80),
        reflow: true,
        reflow_mode: ReflowMode::SentencePerLine,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = "> - First sentence inside the item. Second sentence inside the item.";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let fixed = rule.fix(&ctx).unwrap();
    let lines: Vec<&str> = fixed.lines().collect();

    assert_eq!(lines.len(), 2, "Two sentences should land on two lines: {fixed:?}");
    assert_eq!(
        lines[0], "> - First sentence inside the item.",
        "First sentence keeps marker: {fixed:?}"
    );
    assert_eq!(
        lines[1], ">   Second sentence inside the item.",
        "Second sentence aligns under content: {fixed:?}"
    );
}

/// Verify that reflow does not introduce double blank lines between blocks.
/// Tests the dedup guard on all block types (Paragraph, Html, SemanticLine).
#[test]
fn test_reflow_no_double_blanks_between_blocks() {
    use crate::fix_coordinator::FixCoordinator;
    use crate::rules::Rule;
    use crate::rules::md013_line_length::MD013LineLength;

    // Case 1: HTML block followed by a code block inside a list item.
    // The HTML block may capture a trailing blank, and the paragraph after-blank
    // logic should not add a second blank.
    let content = "\
* `debug`: Enables you to set up a debugger. Currently, VS Code supports debugging Node.js and Python MCP servers.

    <details>
    <summary>Node.js MCP server</summary>

    To debug a Node.js MCP server, set the property to `node`.

    ```json
    {\"servers\": {}}
    ```

    </details>
";
    let rule: Box<dyn Rule> = Box::new(MD013LineLength::new(80, false, false, false, true));
    let rules = vec![rule];
    let mut fixed = content.to_string();
    let coordinator = FixCoordinator::new();
    coordinator
        .apply_fixes_iterative(&rules, &[], &mut fixed, &Default::default(), 10, None)
        .expect("fix should not fail");

    // No double blank lines should appear in the output.
    let lines: Vec<&str> = fixed.lines().collect();
    for i in 0..lines.len().saturating_sub(1) {
        assert!(
            !(lines[i].is_empty() && lines[i + 1].is_empty()),
            "Double blank at lines {},{} in:\n{fixed}",
            i + 1,
            i + 2
        );
    }

    // Case 2: Nested list followed by a paragraph.
    let content2 = "\
1. Review the workflow configuration

    1. Select **Models** > **Conversion** in the sidebar

    The workflow will always execute the conversion step. This step cannot be disabled because it transforms the model.
";
    let rule2: Box<dyn Rule> = Box::new(MD013LineLength::new(80, false, false, false, true));
    let rules2 = vec![rule2];
    let mut fixed2 = content2.to_string();
    let coordinator2 = FixCoordinator::new();
    coordinator2
        .apply_fixes_iterative(&rules2, &[], &mut fixed2, &Default::default(), 10, None)
        .expect("fix should not fail");

    let lines2: Vec<&str> = fixed2.lines().collect();
    for i in 0..lines2.len().saturating_sub(1) {
        assert!(
            !(lines2[i].is_empty() && lines2[i + 1].is_empty()),
            "Double blank at lines {},{} in:\n{fixed2}",
            i + 1,
            i + 2
        );
    }
}

#[test]
fn test_issue_439_overindented_continuation_normalized() {
    // Regression test for issue #439:
    // When a list item has a continuation line with incorrect (over-indented) indentation,
    // reflow should normalize it to marker_len spaces, not preserve the wrong indent.
    let config = MD013Config {
        reflow: true,
        reflow_mode: ReflowMode::Normalize,
        line_length: crate::types::LineLength::from_const(80),
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    // Bullet list: marker "- " (marker_len=2), continuation has 4-space indent (wrong)
    // Expected: reflow produces 2-space continuation
    let content = "- Lorem ipsum dolor sit amet, consectetur adipiscing elit. Sed quam leo, rhoncus sodales erat sed. Lorem ipsum dolor sit amet, consectetur adipiscing\n    elit. Sed quam leo, rhoncus sodales erat sed.";
    let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    assert!(!result.is_empty(), "Should detect line exceeding 80 chars");
    let fix = result[0].fix.as_ref().expect("Should have a fix");

    // All continuation lines should use 2-space indent (marker_len for "- ")
    for line in fix.replacement.lines().skip(1) {
        if !line.is_empty() {
            assert!(
                line.starts_with("  ") && !line.starts_with("   "),
                "Continuation line should have exactly 2-space indent (marker_len), got: {line:?}"
            );
        }
    }

    // Ordered list: marker "1. " (marker_len=3), continuation has 4-space indent (wrong)
    // Expected: reflow produces 3-space continuation
    let content2 = "1. Lorem ipsum dolor sit amet, consectetur adipiscing elit. Sed quam leo, rhoncus sodales erat sed. Lorem ipsum dolor sit amet, consectetur adipiscing\n    elit. Sed quam leo, rhoncus sodales erat sed.";
    let ctx2 = crate::lint_context::LintContext::new(content2, crate::config::MarkdownFlavor::Standard, None);
    let result2 = rule.check(&ctx2).unwrap();

    assert!(!result2.is_empty(), "Should detect line exceeding 80 chars");
    let fix2 = result2[0].fix.as_ref().expect("Should have a fix");

    // All continuation lines should use 3-space indent (marker_len for "1. ")
    for line in fix2.replacement.lines().skip(1) {
        if !line.is_empty() {
            assert!(
                line.starts_with("   ") && !line.starts_with("    "),
                "Continuation line should have exactly 3-space indent (marker_len), got: {line:?}"
            );
        }
    }
}

#[test]
fn test_overindented_continuation_all_list_types() {
    // Verify that over-indented continuations are normalized for all common list marker types
    let config = MD013Config {
        reflow: true,
        reflow_mode: ReflowMode::Normalize,
        line_length: crate::types::LineLength::from_const(80),
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    // Test cases: (content, expected_continuation_indent, description)
    let cases = [
        (
            "- Item text that is long enough to be reflowed when reaching the limit here\n    over-indented continuation",
            2,
            "bullet '- '",
        ),
        (
            "* Item text that is long enough to be reflowed when reaching the limit here\n    over-indented continuation",
            2,
            "bullet '* '",
        ),
        (
            "+ Item text that is long enough to be reflowed when reaching the limit here\n    over-indented continuation",
            2,
            "bullet '+ '",
        ),
        (
            "1. Item text that is long enough to be reflowed when reaching the limit here\n      over-indented continuation",
            3,
            "ordered '1. '",
        ),
        (
            "10. Item text that is long enough to be reflowed when reaching the limit here\n       over-indented continuation",
            4,
            "ordered '10. '",
        ),
    ];

    for (content, expected_indent, description) in &cases {
        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        if !result.is_empty() {
            let fix = result[0].fix.as_ref().expect("Should have a fix");
            for line in fix.replacement.lines().skip(1) {
                if !line.is_empty() {
                    let leading_spaces = line.len() - line.trim_start_matches(' ').len();
                    assert_eq!(
                        leading_spaces, *expected_indent,
                        "For {description}: continuation should have {expected_indent} spaces, got {leading_spaces} in line {:?}\nFull fix: {}",
                        line, fix.replacement
                    );
                }
            }
        }
    }
}

#[cfg(test)]
mod test_task_list_reflow {
    use super::*;
    use crate::config::MarkdownFlavor;
    use crate::lint_context::LintContext;

    fn make_rule(line_length: usize) -> MD013LineLength {
        MD013LineLength::from_config_struct(MD013Config {
            reflow: true,
            reflow_mode: ReflowMode::Normalize,
            line_length: crate::types::LineLength::from_const(line_length),
            ..Default::default()
        })
    }

    #[test]
    fn test_task_item_long_url_no_warning() {
        // Regression test for issue #436: task item with a long URL should not be flagged
        let rule = make_rule(80);
        let content = "- [ ] [some article](https://stackoverflow.blog/2020/11/25/how-to-write-an-effective-developer-resume-advice-from-a-hiring-manager/)\n";
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "Task item with long URL should not trigger MD013 (URL exemption): {result:?}"
        );
    }

    #[test]
    fn test_task_item_checked_long_url_no_warning() {
        // Checked tasks ([x] and [X]) should also be exempt for long URLs
        let rule = make_rule(80);
        for checkbox in ["[x]", "[X]"] {
            let content = format!(
                "- {checkbox} [some article](https://stackoverflow.blog/2020/11/25/how-to-write-an-effective-developer-resume-advice-from-a-hiring-manager/)\n"
            );
            let ctx = LintContext::new(&content, MarkdownFlavor::Standard, None);
            let result = rule.check(&ctx).unwrap();
            assert!(
                result.is_empty(),
                "Task item with {checkbox} and long URL should not trigger MD013: {result:?}"
            );
        }
    }

    #[test]
    fn test_task_item_long_text_wraps_correctly() {
        // Task item with wrappable long text should wrap with correct 6-space continuation
        let rule = make_rule(80);
        let content = "- [ ] This task has a really long description that exceeds the line limit and should be wrapped at the boundary\n";
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(!result.is_empty(), "Long-text task item should trigger MD013");
        let fix = result[0].fix.as_ref().expect("Should have fix");
        // Continuation should be indented 6 spaces (matching "- [ ] " prefix)
        for line in fix.replacement.lines().skip(1) {
            if !line.is_empty() {
                assert!(
                    line.starts_with("      ") && !line.starts_with("       "),
                    "Continuation should have exactly 6-space indent for '- [ ] ' prefix, got: {line:?}"
                );
            }
        }
    }

    #[test]
    fn test_task_item_fix_does_not_corrupt_checkbox() {
        // The fix should never produce "[]" from "[ ]"
        let rule = make_rule(80);
        let content = "- [ ] This task has a really long description that exceeds the line limit and should be wrapped at the boundary\n";
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        if let Some(warning) = result.first()
            && let Some(fix) = &warning.fix
        {
            assert!(
                !fix.replacement.contains("[]"),
                "Fix must not corrupt '[ ]' to '[]': {}",
                fix.replacement
            );
            assert!(
                fix.replacement.starts_with("- [ ] "),
                "Fix must preserve task checkbox: {}",
                fix.replacement
            );
        }
    }

    #[test]
    fn test_task_item_wide_marker_spacing_does_not_corrupt_checkbox() {
        // Padding between the list marker and the checkbox is marker spacing,
        // not content. Reflow must still recognize the task item; handing
        // "[ ]" to the reflow engine as prose collapses it to "[]" and the
        // item silently stops being a task item.
        let rule = make_rule(80);
        let tail = "This task has a really long description that exceeds the line limit and should wrap";
        for marker in ["-  ", "-   ", "*  ", "+   ", "1.  ", "10.   ", "- \t", "-\t", "1.\t"] {
            let content = format!("{marker}[ ] {tail}\n");
            let ctx = LintContext::new(&content, MarkdownFlavor::Standard, None);
            let fixed = rule.fix(&ctx).unwrap();
            assert!(
                !fixed.contains("[]"),
                "marker {marker:?} corrupted the checkbox: {fixed:?}"
            );
            assert!(
                fixed.contains("[ ] "),
                "marker {marker:?} dropped the checkbox: {fixed:?}"
            );
        }
    }

    #[test]
    fn test_tab_padded_item_stays_a_list_item() {
        // rumdl's parser accepts a tab as marker padding. When MD013's own
        // heuristic did not, the item was reflowed as a plain paragraph and its
        // continuation landed at column 0, dissolving the list. Implementations
        // disagree on where a tab-padded item's content starts, so the marker
        // keeps its tab and the continuation goes to the tab stop.
        let rule = make_rule(40);
        let ctx = LintContext::new(
            "-\tAlpha beta gamma delta epsilon zeta eta theta\n",
            MarkdownFlavor::Standard,
            None,
        );
        let fixed = rule.fix(&ctx).unwrap();
        assert_eq!(fixed, "-\tAlpha beta gamma delta epsilon zeta\n    eta theta\n");
    }

    #[test]
    fn test_task_item_wide_marker_spacing_wraps_at_content_column() {
        // The rebuilt marker is normalized to MD030's single space, so the
        // continuation aligns under the checkbox content column, exactly as it
        // does for a single-space source marker.
        let rule = make_rule(40);
        let content = "-   [ ] Alpha beta gamma delta epsilon zeta eta theta\n";
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let fixed = rule.fix(&ctx).unwrap();
        assert_eq!(fixed, "- [ ] Alpha beta gamma delta epsilon\n      zeta eta theta\n");
    }

    #[test]
    fn test_task_item_all_bullet_markers() {
        // All bullet markers (-, *, +) should handle task checkboxes correctly
        let rule = make_rule(80);
        let url = "https://stackoverflow.blog/2020/11/25/how-to-write-an-effective-developer-resume-advice-from-a-hiring-manager/";
        for bullet in ["-", "*", "+"] {
            let content = format!("{bullet} [ ] [article]({url})\n");
            let ctx = LintContext::new(&content, MarkdownFlavor::Standard, None);
            let result = rule.check(&ctx).unwrap();
            assert!(
                result.is_empty(),
                "'{bullet} [ ]' task item with long URL should not trigger MD013: {result:?}"
            );
        }
    }
}

mod test_github_alert_reflow {
    use super::*;

    fn make_rule_reflow(line_length: usize) -> MD013LineLength {
        let config = MD013Config {
            line_length: crate::types::LineLength::from_const(line_length),
            reflow: true,
            reflow_mode: ReflowMode::Normalize,
            ..Default::default()
        };
        MD013LineLength::from_config_struct(config)
    }

    #[test]
    fn test_github_alert_marker_not_merged_with_content() {
        // [!NOTE] on its own line must never be merged with the following content line
        let content = "\
# Heading

> [!NOTE]
> This is alert content that should stay on its own line and not be merged with the NOTE marker above.
";
        let rule = make_rule_reflow(80);
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let result = rule.fix(&ctx).unwrap();
        assert!(
            result.contains("> [!NOTE]\n"),
            "[!NOTE] line must remain on its own line; got:\n{result}"
        );
        assert!(
            !result.contains("[!NOTE] This"),
            "[!NOTE] must not be merged with content; got:\n{result}"
        );
    }

    #[test]
    fn test_all_standard_alert_types_preserved() {
        for alert_type in ["NOTE", "TIP", "WARNING", "CAUTION", "IMPORTANT"] {
            let content = format!(
                "# Heading\n\n> [!{alert_type}]\n> Content for the {alert_type} alert that is quite long and tests wrapping behavior.\n"
            );
            let rule = make_rule_reflow(80);
            let ctx = LintContext::new(&content, MarkdownFlavor::Standard, None);
            let result = rule.fix(&ctx).unwrap();
            assert!(
                result.contains(&format!("> [!{alert_type}]\n")),
                "[!{alert_type}] must remain on its own line; got:\n{result}"
            );
        }
    }

    #[test]
    fn test_alert_idempotent() {
        // Applying the fix twice must produce the same result
        let content = "\
# Heading

> [!NOTE]
> This is a note with content that is long enough to potentially cause issues if the alert marker gets merged with this line.

Regular paragraph after the alert block.
";
        let rule = make_rule_reflow(80);
        let ctx1 = LintContext::new(content, MarkdownFlavor::Standard, None);
        let first = rule.fix(&ctx1).unwrap();

        let ctx2 = LintContext::new(&first, MarkdownFlavor::Standard, None);
        let second = rule.fix(&ctx2).unwrap();

        assert_eq!(first, second, "Fix must be idempotent for GitHub alert blocks");
    }

    #[test]
    fn test_regular_blockquote_still_reflowed() {
        // Non-alert blockquotes with long content spanning multiple lines
        // should still be normalized when in normalize mode
        let content = "\
# Heading

> This is a long line in a regular blockquote that
> continues on the next line and together exceeds eighty characters.
";
        let rule = make_rule_reflow(80);
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let result = rule.fix(&ctx).unwrap();
        // The two lines get merged and re-wrapped - content is still there
        assert!(
            result.contains("> This is a long line"),
            "Regular blockquote content should be preserved; got:\n{result}"
        );
        // Should not contain alert markers
        assert!(!result.contains("[!"), "No alert markers should appear in result");
    }
}

/// Tests for link reference definition and standalone link exemptions in the reflow path.
/// The reflow path for list items must exempt link reference definitions and standalone
/// link lines from line-length warnings and preserve them verbatim during reflow output.
mod reflow_link_exemption_tests {
    use super::*;

    /// Helper: create a rule with reflow=true and ReflowMode::Default
    fn make_rule_reflow_default(line_length: usize) -> MD013LineLength {
        let config = MD013Config {
            line_length: crate::types::LineLength::from_const(line_length),
            reflow: true,
            reflow_mode: ReflowMode::Default,
            ..Default::default()
        };
        MD013LineLength::from_config_struct(config)
    }

    /// Helper: create a rule with reflow=true and ReflowMode::Default and strict=true
    fn make_rule_reflow_default_strict(line_length: usize) -> MD013LineLength {
        let config = MD013Config {
            line_length: crate::types::LineLength::from_const(line_length),
            reflow: true,
            reflow_mode: ReflowMode::Default,
            strict: true,
            ..Default::default()
        };
        MD013LineLength::from_config_struct(config)
    }

    #[test]
    fn test_multi_paragraph_list_item_with_link_ref_definition() {
        // A list item with a short text paragraph and a link reference definition.
        // The link ref definition is 81 chars (with 4-space indent) but should be exempt.
        let content = "\
- This is short text.

    [very-long-reference-id]: https://example.com/very/long/path/to/some/resource/page
";
        let rule = make_rule_reflow_default(80);
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "Link reference definition in list item should be exempt; got: {result:?}"
        );
    }

    #[test]
    fn test_multi_paragraph_list_item_with_standalone_link() {
        // A list item with a short text paragraph and a standalone inline link.
        // The standalone link line is long but should be exempt.
        let content = "\
- This is short text.

    [A very long title for a resource article](https://example.com/very/long/path/to/some/resource)
";
        let rule = make_rule_reflow_default(80);
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "Standalone link in list item should be exempt; got: {result:?}"
        );
    }

    #[test]
    fn test_list_item_with_actual_long_text_still_warns() {
        // A list item where the actual text exceeds the limit should still warn.
        let content = "\
- This is a very long paragraph line that definitely exceeds the eighty character limit for this test case right here.
";
        let rule = make_rule_reflow_default(80);
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            !result.is_empty(),
            "Long text in list item should still trigger a warning"
        );
        // The warning message should report the actual line length, not some combined length
        let msg = &result[0].message;
        assert!(
            msg.contains("exceeds 80 characters"),
            "Warning should mention the 80 char limit; got: {msg}"
        );
    }

    #[test]
    fn test_multi_paragraph_list_item_long_text_and_link_ref() {
        // A list item with BOTH a long text line AND a link reference definition.
        // Should warn about the long text, not the link ref.
        let content = "\
- This is a very long paragraph line that definitely exceeds the eighty character limit for this test case and more.

    [ref]: https://example.com/very/long/path/to/some/resource/page/that/is/also/very/long
";
        let rule = make_rule_reflow_default(80);
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            !result.is_empty(),
            "Long text line should trigger a warning even with exempt link ref"
        );
        // The message should report the length of the actual long text line,
        // not the combined length of text + link ref.
        let msg = &result[0].message;
        // The first line is ~113 chars ("- This is a very long...")
        // It should NOT report the combined length (~200+) of all content joined
        let reported_length: usize = msg.split_whitespace().find_map(|w| w.parse().ok()).unwrap_or(0);
        assert!(
            reported_length < 150,
            "Warning should report actual line length (~113), not combined content; got: {msg}"
        );
    }

    #[test]
    fn test_single_paragraph_list_item_with_long_link_ref() {
        // A list item where the content is a link reference definition.
        // The is_exempt_line helper strips the list marker and detects the link ref def.
        let content = "\
- [very-long-reference-identifier]: https://example.com/very/long/path/to/some/resource/page
";
        let rule = make_rule_reflow_default(80);
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "List item with link ref definition content should be exempt; got: {result:?}"
        );
    }

    #[test]
    fn test_link_ref_outside_list_item_exempt() {
        // Regression test: link reference definitions outside list items should remain exempt.
        let content = "\
[very-long-reference-identifier]: https://example.com/very/long/path/to/some/resource/page
";
        let rule = make_rule_reflow_default(80);
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "Link ref definition outside list should be exempt; got: {result:?}"
        );
    }

    #[test]
    fn test_standalone_link_exempt_not_in_strict_mode() {
        // In strict mode, standalone links are NOT exempt.
        let content = "\
- This is short text.

    [A very long title for a resource article](https://example.com/very/long/path/to/some/resource)
";
        let rule = make_rule_reflow_default_strict(80);
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            !result.is_empty(),
            "Standalone link in strict mode should NOT be exempt"
        );
    }

    #[test]
    fn test_link_ref_exempt_even_in_strict_mode() {
        // Link reference definitions are always exempt, even in strict mode.
        let content = "\
- This is short text.

    [very-long-reference-id]: https://example.com/very/long/path/to/some/resource/page
";
        let rule = make_rule_reflow_default_strict(80);
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "Link ref definition should be exempt even in strict mode; got: {result:?}"
        );
    }

    #[test]
    fn test_reflow_default_message_reports_actual_line_length() {
        // Verify the warning message reports the actual longest line, not combined content.
        let content = "\
- First paragraph with some reasonably long text that goes over eighty characters for testing purposes.

    Second paragraph that is also quite long and exceeds the limit by a fair amount for this test.
";
        let rule = make_rule_reflow_default(80);
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(!result.is_empty(), "Should have a warning for long lines");
        let msg = &result[0].message;
        let reported_length: usize = msg.split_whitespace().find_map(|w| w.parse().ok()).unwrap_or(0);
        // The first line is ~102 chars, combined would be ~200+.
        // The message should report the individual max, not the combined.
        assert!(
            reported_length < 150,
            "Message should report individual line length, not combined; got: {msg}"
        );
    }

    /// Helper: create a rule with reflow=true and ReflowMode::Normalize
    fn make_rule_reflow_normalize(line_length: usize) -> MD013LineLength {
        let config = MD013Config {
            line_length: crate::types::LineLength::from_const(line_length),
            reflow: true,
            reflow_mode: ReflowMode::Normalize,
            ..Default::default()
        };
        MD013LineLength::from_config_struct(config)
    }

    #[test]
    fn test_normalize_mode_list_item_with_link_ref_def_no_warning() {
        // In Normalize mode, a list item with one text paragraph and one link ref def
        // paragraph should NOT trigger normalization. The link ref def paragraph should
        // not count toward the paragraph_count that triggers should_normalize().
        let content = "\
- This is short text.

    [very-long-reference-id]: https://example.com/very/long/path/to/some/resource/page
";
        let rule = make_rule_reflow_normalize(80);
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "Normalize mode should not trigger for list item with only one text paragraph and a link ref def; got: {result:?}"
        );
    }

    #[test]
    fn test_normalize_mode_list_item_with_standalone_link_no_warning() {
        // In Normalize mode, a list item with one text paragraph and a standalone link
        // paragraph should NOT trigger normalization.
        let content = "\
- This is short text.

    [A very long title for a resource](https://example.com/very/long/path/to/some/resource)
";
        let rule = make_rule_reflow_normalize(80);
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "Normalize mode should not trigger for standalone link paragraph; got: {result:?}"
        );
    }

    #[test]
    fn test_reflow_output_preserves_link_ref_def_when_long_text_triggers() {
        // When a list item has long text AND a link ref def, the reflow should fix the
        // long text but preserve the link ref def verbatim.
        let content = "\
- This is a very long paragraph line that definitely exceeds the eighty character limit for this test case and more words.

    [ref]: https://example.com/very/long/path/to/some/resource/page/that/is/also/very/long
";
        let rule = make_rule_reflow_default(80);
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(!result.is_empty(), "Long text should trigger warning");
        // Verify the fix preserves the link ref def intact
        let fix = result[0].fix.as_ref().expect("Should have a fix");
        let replacement = &fix.replacement;
        assert!(
            replacement
                .contains("[ref]: https://example.com/very/long/path/to/some/resource/page/that/is/also/very/long"),
            "Fix should preserve link ref def verbatim; got:\n{replacement}"
        );
    }

    #[test]
    fn test_reflow_output_preserves_standalone_link_when_long_text_triggers() {
        // When a list item has long text AND a standalone link, the reflow should fix the
        // long text but preserve the standalone link verbatim.
        let content = "\
- This is a very long paragraph line that definitely exceeds the eighty character limit for this test case and more words.

    [A very long title for a resource article](https://example.com/very/long/path/to/some/resource)
";
        let rule = make_rule_reflow_default(80);
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(!result.is_empty(), "Long text should trigger warning");
        // Verify the fix preserves the standalone link intact
        let fix = result[0].fix.as_ref().expect("Should have a fix");
        let replacement = &fix.replacement;
        assert!(
            replacement.contains(
                "[A very long title for a resource article](https://example.com/very/long/path/to/some/resource)"
            ),
            "Fix should preserve standalone link verbatim; got:\n{replacement}"
        );
    }
}

// ─── Issue #469: MkDocs admonitions inside list items ───

#[test]
fn test_reflow_admonition_in_list_item_basic() {
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(80),
        paragraphs: true,
        blockquotes: true,
        code_blocks: true,
        code_spans: true,
        tables: true,
        headings: true,
        strict: false,
        stern: false,
        heading_line_length: None,
        code_block_line_length: None,
        reflow: true,
        reflow_mode: ReflowMode::Default,
        length_mode: LengthMode::default(),
        abbreviations: Vec::new(),
        require_sentence_capital: true,
        ignore_link_urls: true,
        atomic_spans: true,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = concat!(
        "# Test\n",
        "\n",
        "- Lorem ipsum dolor sit amet, consectetur adipiscing elit, sed do eiusmod tempor incididunt ut labore et dolore magna aliqua.\n",
        "\n",
        "    !!! note\n",
        "\n",
        "        Ut enim ad minim veniam, quis nostrud exercitation ullamco laboris nisi ut aliquip ex ea commodo consequat.\n",
    );

    let ctx = LintContext::new(content, MarkdownFlavor::MkDocs, None);
    let result = rule.check(&ctx).unwrap();
    let fixes: Vec<_> = result.iter().filter(|w| w.fix.is_some()).collect();
    assert!(!fixes.is_empty(), "Should have a reflow fix");

    let fix = fixes[0].fix.as_ref().unwrap();
    let replacement = &fix.replacement;

    // Header must preserve its 4-space indent
    assert!(
        replacement.contains("    !!! note"),
        "Admonition header should keep 4-space indent; got:\n{replacement}"
    );

    // Body must be reflowed at 8-space indent and wrapped
    assert!(
        replacement.contains("        Ut enim ad minim veniam"),
        "Admonition body should have 8-space indent; got:\n{replacement}"
    );

    // Body should be wrapped (not a single long line)
    let body_lines: Vec<&str> = replacement
        .lines()
        .filter(|l| l.starts_with("        ") && !l.trim().starts_with("!!!"))
        .collect();
    assert!(
        body_lines.len() > 1,
        "Admonition body should be wrapped into multiple lines; got:\n{replacement}"
    );
}

#[test]
fn test_reflow_collapsible_admonition_in_list_item() {
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(80),
        paragraphs: true,
        blockquotes: true,
        code_blocks: true,
        code_spans: true,
        tables: true,
        headings: true,
        strict: false,
        stern: false,
        heading_line_length: None,
        code_block_line_length: None,
        reflow: true,
        reflow_mode: ReflowMode::Default,
        length_mode: LengthMode::default(),
        abbreviations: Vec::new(),
        require_sentence_capital: true,
        ignore_link_urls: true,
        atomic_spans: true,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = concat!(
        "# Test\n",
        "\n",
        "- Lorem ipsum dolor sit amet, consectetur adipiscing elit, sed do eiusmod tempor incididunt ut labore et dolore magna aliqua.\n",
        "\n",
        "    ??? warning \"Custom Title\"\n",
        "\n",
        "        Ut enim ad minim veniam, quis nostrud exercitation ullamco laboris nisi ut aliquip ex ea commodo consequat.\n",
    );

    let ctx = LintContext::new(content, MarkdownFlavor::MkDocs, None);
    let result = rule.check(&ctx).unwrap();
    let fixes: Vec<_> = result.iter().filter(|w| w.fix.is_some()).collect();
    assert!(!fixes.is_empty(), "Should have a reflow fix");

    let fix = fixes[0].fix.as_ref().unwrap();
    let replacement = &fix.replacement;

    assert!(
        replacement.contains("    ??? warning \"Custom Title\""),
        "Collapsible admonition header should keep indent; got:\n{replacement}"
    );

    let body_lines: Vec<&str> = replacement
        .lines()
        .filter(|l| l.starts_with("        ") && !l.trim().starts_with("???"))
        .collect();
    assert!(
        body_lines.len() > 1,
        "Collapsible admonition body should be wrapped; got:\n{replacement}"
    );
}

#[test]
fn test_reflow_multiple_admonitions_in_list_item() {
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(80),
        paragraphs: true,
        blockquotes: true,
        code_blocks: true,
        code_spans: true,
        tables: true,
        headings: true,
        strict: false,
        stern: false,
        heading_line_length: None,
        code_block_line_length: None,
        reflow: true,
        reflow_mode: ReflowMode::Default,
        length_mode: LengthMode::default(),
        abbreviations: Vec::new(),
        require_sentence_capital: true,
        ignore_link_urls: true,
        atomic_spans: true,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = concat!(
        "# Test\n",
        "\n",
        "- Lorem ipsum dolor sit amet, consectetur adipiscing elit, sed do eiusmod tempor incididunt ut labore et dolore magna aliqua.\n",
        "\n",
        "    !!! note\n",
        "\n",
        "        First admonition body that is long enough to exceed the eighty character line length limit for testing purposes.\n",
        "\n",
        "    !!! warning\n",
        "\n",
        "        Second admonition body that is also long enough to exceed the eighty character line length limit for testing here.\n",
    );

    let ctx = LintContext::new(content, MarkdownFlavor::MkDocs, None);
    let result = rule.check(&ctx).unwrap();
    let fixes: Vec<_> = result.iter().filter(|w| w.fix.is_some()).collect();
    assert!(!fixes.is_empty(), "Should have a reflow fix");

    let fix = fixes[0].fix.as_ref().unwrap();
    let replacement = &fix.replacement;

    assert!(
        replacement.contains("    !!! note"),
        "First admonition header should be present; got:\n{replacement}"
    );
    assert!(
        replacement.contains("    !!! warning"),
        "Second admonition header should be present; got:\n{replacement}"
    );

    let note_idx = replacement.find("    !!! note").unwrap();
    let warning_idx = replacement.find("    !!! warning").unwrap();
    let first_body = &replacement[note_idx..warning_idx];
    let second_body = &replacement[warning_idx..];

    let first_body_lines: Vec<&str> = first_body
        .lines()
        .filter(|l| l.starts_with("        ") && !l.trim().is_empty())
        .collect();
    let second_body_lines: Vec<&str> = second_body
        .lines()
        .filter(|l| l.starts_with("        ") && !l.trim().is_empty())
        .collect();

    assert!(
        first_body_lines.len() > 1,
        "First admonition body should be wrapped; got:\n{first_body}"
    );
    assert!(
        second_body_lines.len() > 1,
        "Second admonition body should be wrapped; got:\n{second_body}"
    );
}

#[test]
fn test_reflow_admonition_short_content_preserved() {
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(80),
        paragraphs: true,
        blockquotes: true,
        code_blocks: true,
        code_spans: true,
        tables: true,
        headings: true,
        strict: false,
        stern: false,
        heading_line_length: None,
        code_block_line_length: None,
        reflow: true,
        reflow_mode: ReflowMode::Default,
        length_mode: LengthMode::default(),
        abbreviations: Vec::new(),
        require_sentence_capital: true,
        ignore_link_urls: true,
        atomic_spans: true,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = concat!(
        "# Test\n",
        "\n",
        "- Lorem ipsum dolor sit amet, consectetur adipiscing elit, sed do eiusmod tempor incididunt ut labore et dolore magna aliqua.\n",
        "\n",
        "    !!! note\n",
        "\n",
        "        Short content.\n",
    );

    let ctx = LintContext::new(content, MarkdownFlavor::MkDocs, None);
    let result = rule.check(&ctx).unwrap();
    let fixes: Vec<_> = result.iter().filter(|w| w.fix.is_some()).collect();
    assert!(!fixes.is_empty(), "Should have a fix for the long list item text");

    let fix = fixes[0].fix.as_ref().unwrap();
    let replacement = &fix.replacement;

    assert!(
        replacement.contains("        Short content."),
        "Short admonition body should be preserved; got:\n{replacement}"
    );
}

#[test]
fn test_reflow_admonition_with_multiple_paragraphs() {
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(80),
        paragraphs: true,
        blockquotes: true,
        code_blocks: true,
        code_spans: true,
        tables: true,
        headings: true,
        strict: false,
        stern: false,
        heading_line_length: None,
        code_block_line_length: None,
        reflow: true,
        reflow_mode: ReflowMode::Default,
        length_mode: LengthMode::default(),
        abbreviations: Vec::new(),
        require_sentence_capital: true,
        ignore_link_urls: true,
        atomic_spans: true,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = concat!(
        "# Test\n",
        "\n",
        "- Lorem ipsum dolor sit amet, consectetur adipiscing elit, sed do eiusmod tempor incididunt ut labore et dolore magna aliqua.\n",
        "\n",
        "    !!! note\n",
        "\n",
        "        First paragraph that is long enough to exceed the eighty character line length limit for testing purposes here.\n",
        "\n",
        "        Second paragraph that is also long enough to exceed the eighty character line length limit for proper verification.\n",
    );

    let ctx = LintContext::new(content, MarkdownFlavor::MkDocs, None);
    let result = rule.check(&ctx).unwrap();
    let fixes: Vec<_> = result.iter().filter(|w| w.fix.is_some()).collect();
    assert!(!fixes.is_empty(), "Should have a fix");

    let fix = fixes[0].fix.as_ref().unwrap();
    let replacement = &fix.replacement;

    assert!(
        replacement.contains("        First paragraph"),
        "First paragraph should be present; got:\n{replacement}"
    );
    assert!(
        replacement.contains("        Second paragraph"),
        "Second paragraph should be present; got:\n{replacement}"
    );

    // Check that paragraphs are separated by a blank line
    let lines: Vec<&str> = replacement.lines().collect();
    let blank_after_first = lines.iter().enumerate().any(|(i, line)| {
        line.contains("First paragraph") && {
            let mut j = i + 1;
            while j < lines.len() && lines[j].starts_with("        ") && !lines[j].trim().is_empty() {
                j += 1;
            }
            j < lines.len() && lines[j].trim().is_empty()
        }
    });
    assert!(
        blank_after_first,
        "Paragraphs in admonition body should be separated by blank lines; got:\n{replacement}"
    );
}

#[test]
fn test_reflow_admonition_not_in_standard_flavor() {
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(80),
        paragraphs: true,
        blockquotes: true,
        code_blocks: true,
        code_spans: true,
        tables: true,
        headings: true,
        strict: false,
        stern: false,
        heading_line_length: None,
        code_block_line_length: None,
        reflow: true,
        reflow_mode: ReflowMode::Default,
        length_mode: LengthMode::default(),
        abbreviations: Vec::new(),
        require_sentence_capital: true,
        ignore_link_urls: true,
        atomic_spans: true,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = concat!(
        "# Test\n",
        "\n",
        "- Lorem ipsum dolor sit amet, consectetur adipiscing elit, sed do eiusmod tempor incididunt ut labore et dolore magna aliqua.\n",
        "\n",
        "    !!! note\n",
        "\n",
        "        Ut enim ad minim veniam, quis nostrud exercitation ullamco laboris nisi ut aliquip ex ea commodo consequat.\n",
    );

    // In Standard flavor, in_admonition is not set, so admonition syntax
    // is treated as regular content or code blocks
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    let fixes: Vec<_> = result.iter().filter(|w| w.fix.is_some()).collect();
    assert!(!fixes.is_empty(), "Should still have a fix in standard mode");

    let fix = fixes[0].fix.as_ref().unwrap();
    let replacement = &fix.replacement;

    assert!(
        !replacement.is_empty(),
        "Should produce non-empty replacement in standard flavor"
    );
}

#[test]
fn test_reflow_admonition_idempotent() {
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(80),
        paragraphs: true,
        blockquotes: true,
        code_blocks: true,
        code_spans: true,
        tables: true,
        headings: true,
        strict: false,
        stern: false,
        heading_line_length: None,
        code_block_line_length: None,
        reflow: true,
        reflow_mode: ReflowMode::Default,
        length_mode: LengthMode::default(),
        abbreviations: Vec::new(),
        require_sentence_capital: true,
        ignore_link_urls: true,
        atomic_spans: true,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = concat!(
        "# Test\n",
        "\n",
        "- Lorem ipsum dolor sit amet, consectetur adipiscing elit, sed do eiusmod tempor incididunt ut labore et dolore magna aliqua.\n",
        "\n",
        "    !!! note\n",
        "\n",
        "        Ut enim ad minim veniam, quis nostrud exercitation ullamco laboris nisi ut aliquip ex ea commodo consequat.\n",
    );

    // First pass
    let ctx = LintContext::new(content, MarkdownFlavor::MkDocs, None);
    let result = rule.check(&ctx).unwrap();
    let fixes: Vec<_> = result.iter().filter(|w| w.fix.is_some()).collect();
    assert!(!fixes.is_empty(), "First pass should have a fix");

    // Apply the fix
    let fix = fixes[0].fix.as_ref().unwrap();
    let mut fixed_content = content.to_string();
    fixed_content.replace_range(fix.range.clone(), &fix.replacement);

    // Second pass on the fixed content
    let ctx2 = LintContext::new(&fixed_content, MarkdownFlavor::MkDocs, None);
    let result2 = rule.check(&ctx2).unwrap();
    let fixes2: Vec<_> = result2.iter().filter(|w| w.fix.is_some()).collect();
    assert!(
        fixes2.is_empty(),
        "Second pass should produce no fixes (idempotent); fixed content:\n{fixed_content}"
    );
}

#[test]
fn test_reflow_admonition_only_in_list_no_long_text() {
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(80),
        paragraphs: true,
        blockquotes: true,
        code_blocks: true,
        code_spans: true,
        tables: true,
        headings: true,
        strict: false,
        stern: false,
        heading_line_length: None,
        code_block_line_length: None,
        reflow: true,
        reflow_mode: ReflowMode::Default,
        length_mode: LengthMode::default(),
        abbreviations: Vec::new(),
        require_sentence_capital: true,
        ignore_link_urls: true,
        atomic_spans: true,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = concat!(
        "# Test\n",
        "\n",
        "- Short list item text.\n",
        "\n",
        "    !!! note\n",
        "\n",
        "        Ut enim ad minim veniam, quis nostrud exercitation ullamco laboris nisi ut aliquip ex ea commodo consequat.\n",
    );

    let ctx = LintContext::new(content, MarkdownFlavor::MkDocs, None);
    let result = rule.check(&ctx).unwrap();

    // The admonition body line (with its 8-space indent) exceeds 80 chars,
    // which should trigger a reflow warning for the list item
    let fixes: Vec<_> = result.iter().filter(|w| w.fix.is_some()).collect();
    assert!(!fixes.is_empty(), "Should have a fix for the long admonition body line");

    let fix = fixes[0].fix.as_ref().unwrap();
    let replacement = &fix.replacement;

    assert!(
        replacement.contains("    !!! note"),
        "Header should be preserved; got:\n{replacement}"
    );

    let body_lines: Vec<&str> = replacement
        .lines()
        .filter(|l| l.starts_with("        ") && !l.trim().is_empty())
        .collect();
    assert!(body_lines.len() > 1, "Body should be wrapped; got:\n{replacement}");
}

#[test]
fn test_reflow_content_after_admonition_in_list_item() {
    // Content following an admonition in the same list item must be preserved.
    // Previously, the admonition block was not flushed when transitioning to
    // regular content, causing the trailing paragraph to be silently dropped.
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(80),
        paragraphs: true,
        blockquotes: true,
        code_blocks: true,
        code_spans: true,
        tables: true,
        headings: true,
        strict: false,
        stern: false,
        heading_line_length: None,
        code_block_line_length: None,
        reflow: true,
        reflow_mode: ReflowMode::Default,
        length_mode: LengthMode::default(),
        abbreviations: Vec::new(),
        require_sentence_capital: true,
        ignore_link_urls: true,
        atomic_spans: true,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = concat!(
        "# Test\n",
        "\n",
        "- Short item.\n",
        "\n",
        "    !!! note\n",
        "\n",
        "        Body of the admonition that is long enough to need wrapping for testing purposes here in the body.\n",
        "\n",
        "    This paragraph after the admonition should be preserved and not silently dropped.\n",
    );

    let ctx = LintContext::new(content, MarkdownFlavor::MkDocs, None);
    let result = rule.check(&ctx).unwrap();
    let fixes: Vec<_> = result.iter().filter(|w| w.fix.is_some()).collect();
    assert!(!fixes.is_empty(), "Should have a reflow fix");

    let fix = fixes[0].fix.as_ref().unwrap();
    let replacement = &fix.replacement;

    // The admonition header must be present
    assert!(
        replacement.contains("    !!! note"),
        "Admonition header should be preserved; got:\n{replacement}"
    );

    // The admonition body must be present (reflowed)
    assert!(
        replacement.contains("        Body of the admonition"),
        "Admonition body should be preserved; got:\n{replacement}"
    );

    // The trailing paragraph must be present (not dropped)
    assert!(
        replacement.contains("This paragraph after the admonition should be preserved"),
        "Trailing paragraph after admonition must not be dropped; got:\n{replacement}"
    );
}

#[test]
fn test_reflow_content_after_admonition_short_lines() {
    // When all lines are short enough, no reflow is needed, but content must
    // still not be dropped if a fix IS generated for other reasons.
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(80),
        paragraphs: true,
        blockquotes: true,
        code_blocks: true,
        code_spans: true,
        tables: true,
        headings: true,
        strict: false,
        stern: false,
        heading_line_length: None,
        code_block_line_length: None,
        reflow: true,
        reflow_mode: ReflowMode::Default,
        length_mode: LengthMode::default(),
        abbreviations: Vec::new(),
        require_sentence_capital: true,
        ignore_link_urls: true,
        atomic_spans: true,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    // All lines are short - no reflow needed
    let content = concat!(
        "# Test\n",
        "\n",
        "- Short item.\n",
        "\n",
        "    !!! note\n",
        "\n",
        "        Short body.\n",
        "\n",
        "    Trailing paragraph.\n",
    );

    let ctx = LintContext::new(content, MarkdownFlavor::MkDocs, None);
    let result = rule.check(&ctx).unwrap();

    // No lines exceed 80 chars, so no warnings expected
    let long_line_warnings: Vec<_> = result.iter().filter(|w| w.message.contains("Line length")).collect();
    assert!(
        long_line_warnings.is_empty(),
        "Short lines should not trigger warnings; got: {long_line_warnings:?}"
    );
}

#[test]
fn test_reflow_multiple_blocks_after_admonition() {
    // Verify that admonition followed by another block type (e.g., code) is handled
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(80),
        paragraphs: true,
        blockquotes: true,
        code_blocks: true,
        code_spans: true,
        tables: true,
        headings: true,
        strict: false,
        stern: false,
        heading_line_length: None,
        code_block_line_length: None,
        reflow: true,
        reflow_mode: ReflowMode::Default,
        length_mode: LengthMode::default(),
        abbreviations: Vec::new(),
        require_sentence_capital: true,
        ignore_link_urls: true,
        atomic_spans: true,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = concat!(
        "# Test\n",
        "\n",
        "- Lorem ipsum dolor sit amet, consectetur adipiscing elit, sed do eiusmod tempor incididunt ut labore et dolore magna aliqua.\n",
        "\n",
        "    !!! note\n",
        "\n",
        "        Ut enim ad minim veniam, quis nostrud exercitation ullamco laboris nisi ut aliquip ex ea commodo consequat.\n",
        "\n",
        "    After the admonition, this paragraph text should still be present in the reflowed output and not silently removed.\n",
    );

    let ctx = LintContext::new(content, MarkdownFlavor::MkDocs, None);
    let result = rule.check(&ctx).unwrap();
    let fixes: Vec<_> = result.iter().filter(|w| w.fix.is_some()).collect();
    assert!(!fixes.is_empty(), "Should have a reflow fix");

    let fix = fixes[0].fix.as_ref().unwrap();
    let replacement = &fix.replacement;

    // Both the admonition and the trailing paragraph must be present
    assert!(
        replacement.contains("    !!! note"),
        "Admonition header should be preserved; got:\n{replacement}"
    );
    assert!(
        replacement.contains("After the admonition"),
        "Trailing paragraph must be preserved; got:\n{replacement}"
    );
}

#[test]
fn test_reflow_admonition_empty_body() {
    // An admonition with only a header and no body content should be preserved
    // without crashing or producing invalid output.
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(80),
        paragraphs: true,
        blockquotes: true,
        code_blocks: true,
        code_spans: true,
        tables: true,
        headings: true,
        strict: false,
        stern: false,
        heading_line_length: None,
        code_block_line_length: None,
        reflow: true,
        reflow_mode: ReflowMode::Default,
        length_mode: LengthMode::default(),
        abbreviations: Vec::new(),
        require_sentence_capital: true,
        ignore_link_urls: true,
        atomic_spans: true,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = concat!(
        "# Test\n",
        "\n",
        "- Lorem ipsum dolor sit amet, consectetur adipiscing elit, sed do eiusmod tempor incididunt ut labore et dolore magna aliqua.\n",
        "\n",
        "    !!! note\n",
    );

    let ctx = LintContext::new(content, MarkdownFlavor::MkDocs, None);
    let result = rule.check(&ctx).unwrap();
    let fixes: Vec<_> = result.iter().filter(|w| w.fix.is_some()).collect();
    assert!(!fixes.is_empty(), "Should have a reflow fix for the long line");

    let fix = fixes[0].fix.as_ref().unwrap();
    let replacement = &fix.replacement;

    // The admonition header must be preserved
    assert!(
        replacement.contains("!!! note"),
        "Empty-body admonition header should be preserved; got:\n{replacement}"
    );
}

#[test]
fn test_reflow_admonition_no_blank_line_before_body() {
    // MkDocs supports admonitions without a blank line between the header and body:
    //   !!! note
    //       content here
    // The parser should handle this correctly.
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(80),
        paragraphs: true,
        blockquotes: true,
        code_blocks: true,
        code_spans: true,
        tables: true,
        headings: true,
        strict: false,
        stern: false,
        heading_line_length: None,
        code_block_line_length: None,
        reflow: true,
        reflow_mode: ReflowMode::Default,
        length_mode: LengthMode::default(),
        abbreviations: Vec::new(),
        require_sentence_capital: true,
        ignore_link_urls: true,
        atomic_spans: true,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = concat!(
        "# Test\n",
        "\n",
        "- Lorem ipsum dolor sit amet, consectetur adipiscing elit, sed do eiusmod tempor incididunt ut labore.\n",
        "\n",
        "    !!! note\n",
        "        Body content immediately following the admonition header without a blank line separator between them.\n",
    );

    let ctx = LintContext::new(content, MarkdownFlavor::MkDocs, None);
    let result = rule.check(&ctx).unwrap();
    let fixes: Vec<_> = result.iter().filter(|w| w.fix.is_some()).collect();
    assert!(!fixes.is_empty(), "Should have a reflow fix");

    let fix = fixes[0].fix.as_ref().unwrap();
    let replacement = &fix.replacement;

    // Both header and body must be present
    assert!(
        replacement.contains("!!! note"),
        "Admonition header should be preserved; got:\n{replacement}"
    );
    assert!(
        replacement.contains("Body content immediately"),
        "Admonition body should be preserved; got:\n{replacement}"
    );
}

#[test]
fn test_reflow_admonition_body_indent_preserved() {
    // Verify that the body indent is derived from actual content lines, not
    // hardcoded as header_indent + 4. This matters for nested admonitions
    // or non-standard indent widths.
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(80),
        paragraphs: true,
        blockquotes: true,
        code_blocks: true,
        code_spans: true,
        tables: true,
        headings: true,
        strict: false,
        stern: false,
        heading_line_length: None,
        code_block_line_length: None,
        reflow: true,
        reflow_mode: ReflowMode::Default,
        length_mode: LengthMode::default(),
        abbreviations: Vec::new(),
        require_sentence_capital: true,
        ignore_link_urls: true,
        atomic_spans: true,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    // Standard 4-indent body: header at col 4, body at col 8
    let content = concat!(
        "# Test\n",
        "\n",
        "- Short item.\n",
        "\n",
        "    !!! note\n",
        "\n",
        "        This body line at indent 8 is long enough to exceed the eighty character column limit for testing purposes here.\n",
    );

    let ctx = LintContext::new(content, MarkdownFlavor::MkDocs, None);
    let result = rule.check(&ctx).unwrap();
    let fixes: Vec<_> = result.iter().filter(|w| w.fix.is_some()).collect();
    assert!(!fixes.is_empty(), "Should have a reflow fix");

    let fix = fixes[0].fix.as_ref().unwrap();
    let replacement = &fix.replacement;

    // All body lines should start with exactly 8 spaces (not more, not less)
    for line in replacement.lines() {
        if !line.is_empty() && !line.contains("!!!") && !line.starts_with("- ") && !line.starts_with("  ") {
            continue;
        }
        // Check actual body lines (indented content under the admonition)
        if line.starts_with("        ") && !line.trim().is_empty() && !line.contains("!!!") {
            assert!(
                line.starts_with("        ") && !line.starts_with("         "),
                "Body lines should have exactly 8 spaces of indent; got: '{line}'"
            );
        }
    }
}

#[test]
fn test_reflow_admonition_with_code_block_in_list_item() {
    // Code blocks inside admonitions within list items must be preserved
    // verbatim. The closing fence must not be merged with subsequent text.
    // Regression test for https://github.com/rvben/rumdl/issues/485
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(88),
        paragraphs: true,
        blockquotes: true,
        code_blocks: true,
        code_spans: true,
        tables: true,
        headings: true,
        strict: false,
        stern: false,
        heading_line_length: None,
        code_block_line_length: None,
        reflow: true,
        reflow_mode: ReflowMode::Default,
        length_mode: LengthMode::default(),
        abbreviations: Vec::new(),
        require_sentence_capital: true,
        ignore_link_urls: true,
        atomic_spans: true,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = concat!(
        "# Test\n",
        "\n",
        "- Lorem ipsum dolor sit amet.\n",
        "\n",
        "    !!! example\n",
        "\n",
        "        ```yaml\n",
        "        hello: world\n",
        "        ```\n",
        "\n",
        "    Lorem ipsum dolor sit amet, consectetur adipiscing elit, sed do eiusmod tempor incididunt ut labore et dolore magna aliqua.\n",
    );

    let ctx = LintContext::new(content, MarkdownFlavor::MkDocs, None);
    let result = rule.check(&ctx).unwrap();
    let fixes: Vec<_> = result.iter().filter(|w| w.fix.is_some()).collect();
    assert!(!fixes.is_empty(), "Should have a reflow fix");

    let fix = fixes[0].fix.as_ref().unwrap();
    let replacement = &fix.replacement;

    // The code block must be preserved intact
    assert!(
        replacement.contains("        ```yaml\n        hello: world\n        ```"),
        "Code block inside admonition must be preserved verbatim; got:\n{replacement}"
    );

    // The closing fence must NOT be merged with paragraph text
    assert!(
        !replacement.contains("``` Lorem"),
        "Closing fence must not be merged with paragraph text; got:\n{replacement}"
    );

    // The trailing paragraph must be reflowed
    assert!(
        replacement.contains("    Lorem ipsum dolor sit amet, consectetur adipiscing elit, sed do eiusmod tempor\n    incididunt ut labore et dolore magna aliqua."),
        "Trailing paragraph should be reflowed; got:\n{replacement}"
    );
}

#[test]
fn test_reflow_admonition_with_tilde_fence_in_list_item() {
    // Tilde fences (~~~) inside admonitions must be handled the same as backtick fences.
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(88),
        paragraphs: true,
        blockquotes: true,
        code_blocks: true,
        code_spans: true,
        tables: true,
        headings: true,
        strict: false,
        stern: false,
        heading_line_length: None,
        code_block_line_length: None,
        reflow: true,
        reflow_mode: ReflowMode::Default,
        length_mode: LengthMode::default(),
        abbreviations: Vec::new(),
        require_sentence_capital: true,
        ignore_link_urls: true,
        atomic_spans: true,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = concat!(
        "# Test\n",
        "\n",
        "- Lorem ipsum dolor sit amet.\n",
        "\n",
        "    !!! example\n",
        "\n",
        "        ~~~python\n",
        "        def hello():\n",
        "            pass\n",
        "        ~~~\n",
        "\n",
        "    Lorem ipsum dolor sit amet, consectetur adipiscing elit, sed do eiusmod tempor incididunt ut labore et dolore magna aliqua.\n",
    );

    let ctx = LintContext::new(content, MarkdownFlavor::MkDocs, None);
    let result = rule.check(&ctx).unwrap();
    let fixes: Vec<_> = result.iter().filter(|w| w.fix.is_some()).collect();
    assert!(!fixes.is_empty(), "Should have a reflow fix");

    let fix = fixes[0].fix.as_ref().unwrap();
    let replacement = &fix.replacement;

    // Tilde-fenced code block must be preserved intact
    assert!(
        replacement.contains("        ~~~python\n        def hello():\n            pass\n        ~~~"),
        "Tilde-fenced code block must be preserved; got:\n{replacement}"
    );

    assert!(
        !replacement.contains("~~~ Lorem") && !replacement.contains("~~~Lorem"),
        "Closing tilde fence must not be merged with text; got:\n{replacement}"
    );
}

#[test]
fn test_reflow_admonition_with_multiple_code_blocks_in_list_item() {
    // Multiple code blocks inside an admonition must all be preserved.
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(88),
        paragraphs: true,
        blockquotes: true,
        code_blocks: true,
        code_spans: true,
        tables: true,
        headings: true,
        strict: false,
        stern: false,
        heading_line_length: None,
        code_block_line_length: None,
        reflow: true,
        reflow_mode: ReflowMode::Default,
        length_mode: LengthMode::default(),
        abbreviations: Vec::new(),
        require_sentence_capital: true,
        ignore_link_urls: true,
        atomic_spans: true,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = concat!(
        "# Test\n",
        "\n",
        "- Lorem ipsum dolor sit amet.\n",
        "\n",
        "    !!! example\n",
        "\n",
        "        ```yaml\n",
        "        hello: world\n",
        "        ```\n",
        "\n",
        "        ```python\n",
        "        print(\"hello\")\n",
        "        ```\n",
        "\n",
        "    Lorem ipsum dolor sit amet, consectetur adipiscing elit, sed do eiusmod tempor incididunt ut labore et dolore magna aliqua.\n",
    );

    let ctx = LintContext::new(content, MarkdownFlavor::MkDocs, None);
    let result = rule.check(&ctx).unwrap();
    let fixes: Vec<_> = result.iter().filter(|w| w.fix.is_some()).collect();
    assert!(!fixes.is_empty(), "Should have a reflow fix");

    let fix = fixes[0].fix.as_ref().unwrap();
    let replacement = &fix.replacement;

    // Both code blocks must be preserved
    assert!(
        replacement.contains("```yaml"),
        "First code block opening fence must be preserved; got:\n{replacement}"
    );
    assert!(
        replacement.contains("```python"),
        "Second code block opening fence must be preserved; got:\n{replacement}"
    );

    // No fence markers merged with text
    assert!(
        !replacement.contains("``` Lorem") && !replacement.contains("``` print"),
        "Fence markers must not be merged with other content; got:\n{replacement}"
    );
}

#[test]
fn test_reflow_admonition_code_block_idempotent() {
    // After fixing, running again should produce no changes.
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(88),
        paragraphs: true,
        blockquotes: true,
        code_blocks: true,
        code_spans: true,
        tables: true,
        headings: true,
        strict: false,
        stern: false,
        heading_line_length: None,
        code_block_line_length: None,
        reflow: true,
        reflow_mode: ReflowMode::Default,
        length_mode: LengthMode::default(),
        abbreviations: Vec::new(),
        require_sentence_capital: true,
        ignore_link_urls: true,
        atomic_spans: true,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    // This is already the correctly-formatted output
    let content = concat!(
        "# Test\n",
        "\n",
        "- Lorem ipsum dolor sit amet.\n",
        "\n",
        "    !!! example\n",
        "\n",
        "        ```yaml\n",
        "        hello: world\n",
        "        ```\n",
        "\n",
        "    Lorem ipsum dolor sit amet, consectetur adipiscing elit, sed do eiusmod tempor\n",
        "    incididunt ut labore et dolore magna aliqua.\n",
    );

    let ctx = LintContext::new(content, MarkdownFlavor::MkDocs, None);
    let result = rule.check(&ctx).unwrap();
    let fixes: Vec<_> = result.iter().filter(|w| w.fix.is_some()).collect();
    assert!(
        fixes.is_empty(),
        "Already correctly formatted content should not produce fixes; got {} fix(es)",
        fixes.len()
    );
}

#[test]
fn test_reflow_tab_container_in_list_item() {
    // MkDocs tab containers (=== "Tab Title") inside list items should not
    // cause crashes or data loss. They are treated as regular content since
    // tab containers in list items are an unusual edge case.
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(80),
        paragraphs: true,
        blockquotes: true,
        code_blocks: true,
        code_spans: true,
        tables: true,
        headings: true,
        strict: false,
        stern: false,
        heading_line_length: None,
        code_block_line_length: None,
        reflow: true,
        reflow_mode: ReflowMode::Default,
        length_mode: LengthMode::default(),
        abbreviations: Vec::new(),
        require_sentence_capital: true,
        ignore_link_urls: true,
        atomic_spans: true,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = concat!(
        "# Test\n",
        "\n",
        "- Lorem ipsum dolor sit amet, consectetur adipiscing elit, sed do eiusmod tempor incididunt ut labore et dolore magna aliqua.\n",
        "\n",
        "    === \"Tab One\"\n",
        "\n",
        "        Tab content here.\n",
    );

    let ctx = LintContext::new(content, MarkdownFlavor::MkDocs, None);
    let result = rule.check(&ctx).unwrap();
    // The long list item line should trigger a warning; the tab container should not crash
    let fixes: Vec<_> = result.iter().filter(|w| w.fix.is_some()).collect();
    assert!(!fixes.is_empty(), "Should have a reflow fix for the long line");

    let fix = fixes[0].fix.as_ref().unwrap();
    let replacement = &fix.replacement;

    // The tab container should appear in the output (preserved as-is)
    assert!(
        replacement.contains("=== \"Tab One\"") || replacement.contains("Tab content here"),
        "Tab container content should not be silently dropped; got:\n{replacement}"
    );
}

/// Regression test: inline link URL subtraction must work even when regex-fallback
/// reference links from earlier lines are present. Without proper sorting, binary
/// search in length_without_inline_link_urls misses the inline link.
#[test]
fn test_md013_url_subtraction_with_earlier_reference_links() {
    // Line 7 is ~95 chars raw, but text-only (without URL) is ~35 chars.
    // The undefined references on lines 3 and 5 are picked up by regex fallback.
    let content = "\
# Document

See [undefined-ref] for details.

Some text with [another-undef-ref] here.

Short text [link](https://github.com/example/repo/blob/master/keps/sig-node/very-long-name).
";
    let rule = MD013LineLength::new(80, true, true, true, false);
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    // Line 7 should NOT produce a warning because the text-only length (excluding URL)
    // is well under 80 characters.
    let line7_warnings: Vec<_> = result.iter().filter(|w| w.line == 7).collect();
    assert!(
        line7_warnings.is_empty(),
        "Line 7 should not trigger MD013 — text-only length (excluding URL) is <= 80; got: {:?}",
        line7_warnings.iter().map(|w| &w.message).collect::<Vec<_>>()
    );
}

// ───────────────────────────────────────────────────────────────────────
// Issue #530: Nested unordered list items must be reflowed
// ───────────────────────────────────────────────────────────────────────

#[test]
fn test_reflow_nested_unordered_list_items() {
    // Nested unordered items under a "- " parent should be reflowed when they exceed line length.
    let config = MD013Config {
        reflow: true,
        reflow_mode: ReflowMode::Normalize,
        line_length: crate::types::LineLength::from_const(80),
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = "- Short parent.\n\n  - This is a very long nested unordered list item that definitely exceeds the eighty character line length limit and should be reflowed.";
    let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    // The nested item exceeds 80 chars, so it should produce a warning with a fix
    let nested_warnings: Vec<_> = result.iter().filter(|w| w.line == 3).collect();
    assert!(
        !nested_warnings.is_empty(),
        "Nested unordered list item exceeding 80 chars should trigger a warning"
    );
    let fix = nested_warnings[0]
        .fix
        .as_ref()
        .expect("Should have a fix for nested item");
    // The fix should contain reflowed text with continuation indent
    assert!(
        fix.replacement.contains('\n'),
        "Fix should reflow the long nested item across multiple lines"
    );
}

#[test]
fn test_reflow_nested_unordered_matches_ordered() {
    // Nested unordered items should be reflowed the same way nested ordered items are.
    let config = MD013Config {
        reflow: true,
        reflow_mode: ReflowMode::Normalize,
        line_length: crate::types::LineLength::from_const(80),
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let unordered = "- parent\n\n  - This is a very long nested unordered list item that definitely exceeds the eighty character line length limit and should be reflowed properly.";
    let ordered = "1. parent\n\n   1. This is a very long nested ordered list item that definitely exceeds the eighty character line length limit and should be reflowed properly.";

    let ctx_u = crate::lint_context::LintContext::new(unordered, crate::config::MarkdownFlavor::Standard, None);
    let ctx_o = crate::lint_context::LintContext::new(ordered, crate::config::MarkdownFlavor::Standard, None);
    let result_u = rule.check(&ctx_u).unwrap();
    let result_o = rule.check(&ctx_o).unwrap();

    // Both nested items should trigger warnings
    let nested_u: Vec<_> = result_u.iter().filter(|w| w.line == 3).collect();
    let nested_o: Vec<_> = result_o.iter().filter(|w| w.line == 3).collect();

    assert!(!nested_u.is_empty(), "Nested unordered item should trigger a warning");
    assert!(!nested_o.is_empty(), "Nested ordered item should trigger a warning");

    // Both should have fixes
    assert!(nested_u[0].fix.is_some(), "Nested unordered should have a fix");
    assert!(nested_o[0].fix.is_some(), "Nested ordered should have a fix");
}

#[test]
fn test_reflow_nested_unordered_multiple_items() {
    // Multiple nested unordered items should all be reflowed.
    let config = MD013Config {
        reflow: true,
        reflow_mode: ReflowMode::Normalize,
        line_length: crate::types::LineLength::from_const(80),
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = "- Parent item\n\n  - First nested item that is very long and exceeds the eighty character line length limit and needs to be reflowed.\n\n  - Second nested item that is also very long and exceeds the eighty character line length limit and needs reflowing too.";
    let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    // Both nested items should trigger warnings (lines 3 and 5)
    let warn_3: Vec<_> = result.iter().filter(|w| w.line == 3).collect();
    let warn_5: Vec<_> = result.iter().filter(|w| w.line == 5).collect();
    assert!(!warn_3.is_empty(), "First nested item should trigger a warning");
    assert!(!warn_5.is_empty(), "Second nested item should trigger a warning");
}

#[test]
fn test_reflow_nested_unordered_without_blank_line() {
    // Nested items without a blank line between parent and child should also be reflowed.
    let config = MD013Config {
        reflow: true,
        reflow_mode: ReflowMode::Normalize,
        line_length: crate::types::LineLength::from_const(80),
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = "- parent\n  - This is a very long nested unordered list item that definitely exceeds the eighty character line length limit and should be reflowed.";
    let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    let nested_warnings: Vec<_> = result.iter().filter(|w| w.line == 2).collect();
    assert!(
        !nested_warnings.is_empty(),
        "Nested unordered item without blank line should trigger a warning"
    );
    assert!(
        nested_warnings[0].fix.is_some(),
        "Should have a fix for the long nested item"
    );
}

#[test]
fn test_reflow_deeply_nested_unordered() {
    // Deeply nested items (grandchild) should also be reflowed.
    let config = MD013Config {
        reflow: true,
        reflow_mode: ReflowMode::Normalize,
        line_length: crate::types::LineLength::from_const(80),
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = "- parent\n  - child\n    - This is a deeply nested grandchild item that is very long and exceeds the eighty character line length limit.";
    let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    let nested_warnings: Vec<_> = result.iter().filter(|w| w.line == 3).collect();
    assert!(
        !nested_warnings.is_empty(),
        "Deeply nested grandchild item should trigger a warning"
    );
    assert!(
        nested_warnings[0].fix.is_some(),
        "Should have a fix for the long deeply nested item"
    );
}

// ───────────────────────────────────────────────────────────────────────
// Issue #529: Checkbox continuation not recognized
// ───────────────────────────────────────────────────────────────────────

#[test]
fn test_reflow_checkbox_with_continuation_at_base_indent() {
    // "- [ ] text\n  continuation" (2-space) should be recognized as continuation
    let config = MD013Config {
        reflow: true,
        reflow_mode: ReflowMode::Normalize,
        line_length: crate::types::LineLength::from_const(80),
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    // Content where the combined text exceeds 80 chars and continuation is at 2-space indent
    let content = "- [ ] This is a checkbox item with a very long description that needs to be reflowed properly across lines.\n  And this is a continuation line at 2-space indent that should be recognized.";
    let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    // Should detect the long line and provide a fix that merges both lines
    assert!(!result.is_empty(), "Should detect long checkbox item");
    let fix = result[0].fix.as_ref().expect("Should have a fix");
    // The fix should include content from both lines (merged and reflowed)
    assert!(
        fix.replacement.contains("continuation"),
        "Fix should include the continuation text: {:?}",
        fix.replacement
    );
}

#[test]
fn test_reflow_checkbox_with_continuation_at_4_spaces() {
    // "- [ ] text\n    continuation" (4-space) should be recognized as continuation
    let config = MD013Config {
        reflow: true,
        reflow_mode: ReflowMode::Normalize,
        line_length: crate::types::LineLength::from_const(80),
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = "- [ ] This is a checkbox item with a very long description that needs to be reflowed properly across lines.\n    And this is a continuation line at 4-space indent that should be recognized.";
    let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    assert!(!result.is_empty(), "Should detect long checkbox item");
    let fix = result[0].fix.as_ref().expect("Should have a fix");
    assert!(
        fix.replacement.contains("continuation"),
        "Fix should include the continuation text: {:?}",
        fix.replacement
    );
}

#[test]
fn test_reflow_checkbox_output_aligns_with_content() {
    // Verify that reflow output uses 6-space continuation (aligning with content after "- [ ] ")
    let config = MD013Config {
        reflow: true,
        reflow_mode: ReflowMode::Normalize,
        line_length: crate::types::LineLength::from_const(80),
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = "- [ ] This is a checkbox item with a very long description that definitely exceeds the eighty character line length limit and should be reflowed.";
    let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    assert!(!result.is_empty(), "Should detect long checkbox item");
    let fix = result[0].fix.as_ref().expect("Should have a fix");

    // Continuation lines should be indented to align with content after "- [ ] " (6 spaces)
    for line in fix.replacement.lines().skip(1) {
        if !line.is_empty() {
            assert!(
                line.starts_with("      ") && !line.starts_with("       "),
                "Continuation line should have exactly 6-space indent (marker_len for '- [ ] '), got: {line:?}"
            );
        }
    }
}

#[test]
fn test_reflow_checkbox_mkdocs_continuation() {
    // MkDocs flavor should also handle checkbox continuation properly
    let config = MD013Config {
        reflow: true,
        reflow_mode: ReflowMode::Normalize,
        line_length: crate::types::LineLength::from_const(80),
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = "- [ ] This is a checkbox item with a very long description that needs to be reflowed properly across multiple lines.\n  And this continuation at 2-space indent should be collected.";
    let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::MkDocs, None);
    let result = rule.check(&ctx).unwrap();

    assert!(!result.is_empty(), "Should detect long checkbox item in MkDocs mode");
    let fix = result[0].fix.as_ref().expect("Should have a fix");
    assert!(
        fix.replacement.contains("continuation"),
        "Fix should include the continuation text in MkDocs mode: {:?}",
        fix.replacement
    );
    // MkDocs requires 4-space continuation indent, not 6-space (content-aligned past checkbox)
    for line in fix.replacement.lines().skip(1) {
        if !line.is_empty() {
            let indent = line.len() - line.trim_start().len();
            assert_eq!(
                indent, 4,
                "MkDocs checkbox continuation should use 4-space indent, got {indent} in: {line:?}"
            );
        }
    }
}

#[test]
fn test_reflow_ordered_checkbox_continuation() {
    // "1. [ ] text\n   continuation" should work too
    let config = MD013Config {
        reflow: true,
        reflow_mode: ReflowMode::Normalize,
        line_length: crate::types::LineLength::from_const(80),
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = "1. [ ] This is an ordered checkbox item with a very long description that needs to be reflowed properly across lines.\n   And this continuation at 3-space indent should be collected.";
    let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    assert!(!result.is_empty(), "Should detect long ordered checkbox item");
    let fix = result[0].fix.as_ref().expect("Should have a fix");
    assert!(
        fix.replacement.contains("continuation"),
        "Fix should include the continuation text: {:?}",
        fix.replacement
    );
}

#[test]
fn test_reflow_checkbox_standard_uses_content_aligned_indent() {
    // Standard flavor should use content-aligned indent (6 spaces for "- [ ] ")
    let config = MD013Config {
        reflow: true,
        reflow_mode: ReflowMode::Normalize,
        line_length: crate::types::LineLength::from_const(80),
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = "- [ ] This is a checkbox item with a very long description that needs to be reflowed properly across multiple lines.";
    let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    assert!(!result.is_empty(), "Should detect long checkbox item in Standard mode");
    let fix = result[0].fix.as_ref().expect("Should have a fix");
    // Standard flavor uses content-aligned indent: 6 spaces for "- [ ] "
    for line in fix.replacement.lines().skip(1) {
        if !line.is_empty() {
            let indent = line.len() - line.trim_start().len();
            assert_eq!(
                indent, 6,
                "Standard checkbox continuation should use 6-space (content-aligned) indent, got {indent} in: {line:?}"
            );
        }
    }
}

#[test]
fn test_reflow_checkbox_mkdocs_semantic_line_breaks() {
    // MkDocs + semantic line breaks + checkbox should still use 4-space indent
    let config = MD013Config {
        reflow: true,
        reflow_mode: ReflowMode::SemanticLineBreaks,
        line_length: crate::types::LineLength::from_const(80),
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = "- [ ] This is a checkbox item with a very long description that needs to be reflowed properly. And another sentence here.";
    let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::MkDocs, None);
    let result = rule.check(&ctx).unwrap();

    assert!(
        !result.is_empty(),
        "Should detect long checkbox item in MkDocs semantic mode"
    );
    let fix = result[0].fix.as_ref().expect("Should have a fix");
    for line in fix.replacement.lines().skip(1) {
        if !line.is_empty() {
            let indent = line.len() - line.trim_start().len();
            assert_eq!(
                indent, 4,
                "MkDocs checkbox continuation in semantic mode should use 4-space indent, got {indent} in: {line:?}"
            );
        }
    }
}

#[test]
fn test_reflow_ordered_checkbox_mkdocs_continuation() {
    // MkDocs ordered list checkbox: "1. [ ] item" should use 4-space continuation
    let config = MD013Config {
        reflow: true,
        reflow_mode: ReflowMode::Normalize,
        line_length: crate::types::LineLength::from_const(80),
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = "1. [ ] This is an ordered checkbox item with a very long description that needs to be reflowed properly across multiple lines.";
    let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::MkDocs, None);
    let result = rule.check(&ctx).unwrap();

    assert!(
        !result.is_empty(),
        "Should detect long ordered checkbox item in MkDocs mode"
    );
    let fix = result[0].fix.as_ref().expect("Should have a fix");
    // MkDocs caps continuation indent at 4 spaces, even for ordered lists with checkbox
    for line in fix.replacement.lines().skip(1) {
        if !line.is_empty() {
            let indent = line.len() - line.trim_start().len();
            assert_eq!(
                indent, 4,
                "MkDocs ordered checkbox continuation should use 4-space indent, got {indent} in: {line:?}"
            );
        }
    }
}

#[test]
fn test_reflow_nested_checkbox_mkdocs_continuation() {
    // Nested checkbox items should use nesting_indent + 4 for continuation.
    // For "    - [ ] text" (4-space nesting), continuation should be 8 spaces.
    let config = MD013Config {
        reflow: true,
        reflow_mode: ReflowMode::Normalize,
        line_length: crate::types::LineLength::from_const(80),
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = "- Parent item\n    - [ ] Nested checkbox item that is very long and needs to wrap across multiple lines properly with correct indentation.";
    let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::MkDocs, None);
    let result = rule.check(&ctx).unwrap();

    assert!(
        !result.is_empty(),
        "Should detect long nested checkbox item in MkDocs mode"
    );
    let fix = result[0].fix.as_ref().expect("Should have a fix");
    // Continuation lines should be at 8 spaces (4 nesting + 4 mkdocs)
    for line in fix.replacement.lines().skip(1) {
        if !line.is_empty() {
            let indent = line.len() - line.trim_start().len();
            assert_eq!(
                indent, 8,
                "Nested MkDocs checkbox continuation should use 8-space indent (4 nesting + 4 mkdocs), got {indent} in: {line:?}"
            );
        }
    }
}

#[test]
fn test_reflow_checkbox_mkdocs_idempotent() {
    // Reflowing a mkdocs checkbox twice should produce identical output
    let config = MD013Config {
        reflow: true,
        reflow_mode: ReflowMode::Normalize,
        line_length: crate::types::LineLength::from_const(80),
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    // First pass: reflow a long checkbox item
    let content =
        "- [ ] This checkbox item has a long description that definitely needs to be reflowed across multiple lines.\n";
    let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::MkDocs, None);
    let first_fix = rule.fix(&ctx).unwrap();

    // Verify first fix uses 4-space indent
    for line in first_fix.lines().skip(1) {
        if !line.is_empty() {
            let indent = line.len() - line.trim_start().len();
            assert_eq!(
                indent, 4,
                "First fix should use 4-space indent, got {indent} in: {line:?}"
            );
        }
    }

    // Second pass: the fixed output should not trigger further warnings
    let ctx2 = crate::lint_context::LintContext::new(&first_fix, crate::config::MarkdownFlavor::MkDocs, None);
    let second_fix = rule.fix(&ctx2).unwrap();
    assert_eq!(
        first_fix, second_fix,
        "MkDocs checkbox reflow should be idempotent.\nFirst:  {first_fix:?}\nSecond: {second_fix:?}"
    );
}

#[test]
fn test_reflow_nested_checkbox_standard_uses_content_aligned() {
    // Standard flavor nested checkbox should use content-aligned indent (10 for "    - [ ] ")
    let config = MD013Config {
        reflow: true,
        reflow_mode: ReflowMode::Normalize,
        line_length: crate::types::LineLength::from_const(80),
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = "- Parent item\n    - [ ] Nested checkbox item that is very long and needs to wrap across multiple lines properly with content alignment.";
    let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    assert!(
        !result.is_empty(),
        "Should detect long nested checkbox in standard mode"
    );
    let fix = result[0].fix.as_ref().expect("Should have a fix");
    // Standard uses content-aligned: "    - [ ] " = 10 chars
    for line in fix.replacement.lines().skip(1) {
        if !line.is_empty() {
            let indent = line.len() - line.trim_start().len();
            assert_eq!(
                indent, 10,
                "Standard nested checkbox should use 10-space content-aligned indent, got {indent} in: {line:?}"
            );
        }
    }
}

#[test]
fn test_reflow_mixed_checkbox_and_regular_mkdocs() {
    // A list with both checkbox and regular items should handle each correctly
    let config = MD013Config {
        reflow: true,
        reflow_mode: ReflowMode::Normalize,
        line_length: crate::types::LineLength::from_const(80),
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    // Regular item followed by checkbox item, both long enough to wrap
    let content = "- This regular item is long enough to need wrapping across multiple lines so we can verify indent.\n- [ ] This checkbox item is also long enough to need wrapping across multiple lines to verify indent.\n";
    let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::MkDocs, None);

    let fixed = rule.fix(&ctx).unwrap();

    // Check each list item's continuation indent
    let mut in_checkbox_item = false;
    for line in fixed.lines() {
        if line.starts_with("- [ ] ") {
            in_checkbox_item = true;
        } else if line.starts_with("- ") && !line.starts_with("- [") {
            in_checkbox_item = false;
        } else if !line.is_empty() && line.starts_with(' ') {
            let indent = line.len() - line.trim_start().len();
            if in_checkbox_item {
                assert_eq!(
                    indent, 4,
                    "MkDocs checkbox continuation should be 4-space, got {indent} in: {line:?}"
                );
            }
            // Regular items may use 2-space or 4-space depending on mode; just verify they're indented
            assert!(
                indent >= 2,
                "Continuation should be indented at least 2, got {indent} in: {line:?}"
            );
        }
    }
}

#[test]
fn test_paragraphs_false_skips_blockquote_content() {
    // When paragraphs=false, blockquote content should also be skipped
    // because blockquote content IS paragraph text
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(50),
        paragraphs: false,
        blockquotes: true,
        code_blocks: true,
        code_spans: true,
        tables: true,
        headings: true,
        strict: false,
        stern: false,
        heading_line_length: None,
        code_block_line_length: None,
        reflow: false,
        reflow_mode: ReflowMode::default(),
        length_mode: LengthMode::default(),
        abbreviations: Vec::new(),
        require_sentence_capital: true,
        ignore_link_urls: true,
        atomic_spans: true,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content =
        "> This is a very long blockquote line that exceeds fifty characters and should not trigger a warning.";
    let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    assert_eq!(
        result.len(),
        0,
        "Should not warn about long blockquote text when paragraphs=false"
    );
}

#[test]
fn test_blockquotes_false_skips_blockquote_content() {
    // When blockquotes=false, blockquote lines should be skipped
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(50),
        paragraphs: true,
        blockquotes: false,
        code_blocks: true,
        code_spans: true,
        tables: true,
        headings: true,
        strict: false,
        stern: false,
        heading_line_length: None,
        code_block_line_length: None,
        reflow: false,
        reflow_mode: ReflowMode::default(),
        length_mode: LengthMode::default(),
        abbreviations: Vec::new(),
        require_sentence_capital: true,
        ignore_link_urls: true,
        atomic_spans: true,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content =
        "> This is a very long blockquote line that exceeds fifty characters and should not trigger a warning.";
    let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    assert_eq!(
        result.len(),
        0,
        "Should not warn about long blockquote text when blockquotes=false"
    );
}

#[test]
fn test_blockquotes_true_paragraphs_true_checks_blockquotes() {
    // Default behavior: both true, blockquotes should be checked
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(50),
        paragraphs: true,
        blockquotes: true,
        code_blocks: true,
        code_spans: true,
        tables: true,
        headings: true,
        strict: false,
        stern: false,
        heading_line_length: None,
        code_block_line_length: None,
        reflow: false,
        reflow_mode: ReflowMode::default(),
        length_mode: LengthMode::default(),
        abbreviations: Vec::new(),
        require_sentence_capital: true,
        ignore_link_urls: true,
        atomic_spans: true,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = "> This is a very long blockquote line that exceeds fifty characters and should trigger a warning.";
    let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    assert_eq!(
        result.len(),
        1,
        "Should warn about long blockquote text when both blockquotes and paragraphs are true"
    );
}

#[test]
fn test_blockquotes_false_still_checks_regular_paragraphs() {
    // blockquotes=false should only skip blockquotes, not regular paragraphs
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(50),
        paragraphs: true,
        blockquotes: false,
        code_blocks: true,
        code_spans: true,
        tables: true,
        headings: true,
        strict: false,
        stern: false,
        heading_line_length: None,
        code_block_line_length: None,
        reflow: false,
        reflow_mode: ReflowMode::default(),
        length_mode: LengthMode::default(),
        abbreviations: Vec::new(),
        require_sentence_capital: true,
        ignore_link_urls: true,
        atomic_spans: true,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = "This is a very long paragraph line that exceeds fifty characters and should trigger a warning.";
    let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    assert_eq!(
        result.len(),
        1,
        "Should still warn about long regular paragraph text when only blockquotes=false"
    );
}

#[test]
fn test_blockquotes_false_paragraphs_false_skips_blockquotes() {
    // Both false: blockquotes should definitely be skipped
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(50),
        paragraphs: false,
        blockquotes: false,
        code_blocks: true,
        code_spans: true,
        tables: true,
        headings: true,
        strict: false,
        stern: false,
        heading_line_length: None,
        code_block_line_length: None,
        reflow: false,
        reflow_mode: ReflowMode::default(),
        length_mode: LengthMode::default(),
        abbreviations: Vec::new(),
        require_sentence_capital: true,
        ignore_link_urls: true,
        atomic_spans: true,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content =
        "> This is a very long blockquote line that exceeds fifty characters and should not trigger a warning.";
    let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    assert_eq!(
        result.len(),
        0,
        "Should not warn about long blockquote text when both paragraphs and blockquotes are false"
    );
}

#[test]
fn test_blockquotes_default_is_true() {
    let config = MD013Config::default();
    assert!(config.blockquotes, "blockquotes should default to true");
}

#[test]
fn test_blockquotes_deserialization() {
    let toml_str = r#"
        blockquotes = false
    "#;
    let config: MD013Config = toml::from_str(toml_str).unwrap();
    assert!(!config.blockquotes);
}

#[test]
fn test_nested_blockquote_skipped_when_blockquotes_false() {
    // Nested blockquotes should also be skipped
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(50),
        paragraphs: true,
        blockquotes: false,
        code_blocks: true,
        code_spans: true,
        tables: true,
        headings: true,
        strict: false,
        stern: false,
        heading_line_length: None,
        code_block_line_length: None,
        reflow: false,
        reflow_mode: ReflowMode::default(),
        length_mode: LengthMode::default(),
        abbreviations: Vec::new(),
        require_sentence_capital: true,
        ignore_link_urls: true,
        atomic_spans: true,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = ">> This is a very long nested blockquote line that exceeds fifty characters and should not trigger.";
    let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    assert_eq!(
        result.len(),
        0,
        "Should not warn about long nested blockquote text when blockquotes=false"
    );
}

#[test]
fn test_paragraphs_false_skips_nested_blockquote() {
    // Nested blockquotes should also be skipped when paragraphs=false
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(50),
        paragraphs: false,
        blockquotes: true,
        code_blocks: true,
        code_spans: true,
        tables: true,
        headings: true,
        strict: false,
        stern: false,
        heading_line_length: None,
        code_block_line_length: None,
        reflow: false,
        reflow_mode: ReflowMode::default(),
        length_mode: LengthMode::default(),
        abbreviations: Vec::new(),
        require_sentence_capital: true,
        ignore_link_urls: true,
        atomic_spans: true,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = ">> This is a very long nested blockquote line that exceeds fifty characters and should not trigger.";
    let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    assert_eq!(
        result.len(),
        0,
        "Should not warn about long nested blockquote text when paragraphs=false"
    );
}

#[test]
fn test_blockquotes_false_skips_reflow_warnings() {
    // When blockquotes=false and reflow is enabled, reflow should NOT generate
    // warnings for blockquote content
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(80),
        paragraphs: true,
        blockquotes: false,
        code_blocks: true,
        code_spans: true,
        tables: true,
        headings: true,
        strict: false,
        stern: false,
        heading_line_length: None,
        code_block_line_length: None,
        reflow: true,
        reflow_mode: ReflowMode::SentencePerLine,
        length_mode: LengthMode::default(),
        abbreviations: Vec::new(),
        require_sentence_capital: true,
        ignore_link_urls: true,
        atomic_spans: true,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = "> This is a long blockquote with multiple sentences. This second sentence makes the line exceed the limit significantly.";
    let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    assert_eq!(
        result.len(),
        0,
        "Reflow should not generate warnings for blockquotes when blockquotes=false"
    );
}

#[test]
fn test_paragraphs_false_skips_blockquote_reflow_warnings() {
    // When paragraphs=false and reflow is enabled, reflow should NOT generate
    // warnings for blockquote content
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(80),
        paragraphs: false,
        blockquotes: true,
        code_blocks: true,
        code_spans: true,
        tables: true,
        headings: true,
        strict: false,
        stern: false,
        heading_line_length: None,
        code_block_line_length: None,
        reflow: true,
        reflow_mode: ReflowMode::SentencePerLine,
        length_mode: LengthMode::default(),
        abbreviations: Vec::new(),
        require_sentence_capital: true,
        ignore_link_urls: true,
        atomic_spans: true,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = "> This is a long blockquote with multiple sentences. This second sentence makes the line exceed the limit significantly.";
    let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    assert_eq!(
        result.len(),
        0,
        "Reflow should not generate warnings for blockquotes when paragraphs=false"
    );
}

#[test]
fn test_blockquotes_true_with_reflow_still_warns() {
    // When blockquotes=true (default) and reflow is enabled, blockquote
    // reflow warnings should still be generated
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(80),
        paragraphs: true,
        blockquotes: true,
        code_blocks: true,
        code_spans: true,
        tables: true,
        headings: true,
        strict: false,
        stern: false,
        heading_line_length: None,
        code_block_line_length: None,
        reflow: true,
        reflow_mode: ReflowMode::SentencePerLine,
        length_mode: LengthMode::default(),
        abbreviations: Vec::new(),
        require_sentence_capital: true,
        ignore_link_urls: true,
        atomic_spans: true,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = "> This is a long blockquote with multiple sentences. This second sentence makes the line exceed the limit significantly.";
    let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    assert!(
        !result.is_empty(),
        "Reflow should generate warnings for blockquotes when both blockquotes and paragraphs are true"
    );
}

#[test]
fn test_blockquotes_false_skips_lazy_continuation() {
    // Lazy continuations (lines without `>` prefix that belong to a blockquote)
    // should also be skipped when blockquotes=false
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(50),
        paragraphs: true,
        blockquotes: false,
        code_blocks: true,
        code_spans: true,
        tables: true,
        headings: true,
        strict: false,
        stern: false,
        heading_line_length: None,
        code_block_line_length: None,
        reflow: false,
        reflow_mode: ReflowMode::default(),
        length_mode: LengthMode::default(),
        abbreviations: Vec::new(),
        require_sentence_capital: true,
        ignore_link_urls: true,
        atomic_spans: true,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = "> This is a blockquote that starts with an explicit marker.\nThis lazy continuation also exceeds fifty characters and should not trigger a warning.";
    let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    assert_eq!(
        result.len(),
        0,
        "Should not warn about lazy continuation lines when blockquotes=false"
    );
}

#[test]
fn test_blockquotes_false_reflow_skips_lazy_continuation() {
    // Reflow path should also skip lazy continuations when blockquotes=false
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(80),
        paragraphs: true,
        blockquotes: false,
        code_blocks: true,
        code_spans: true,
        tables: true,
        headings: true,
        strict: false,
        stern: false,
        heading_line_length: None,
        code_block_line_length: None,
        reflow: true,
        reflow_mode: ReflowMode::SentencePerLine,
        length_mode: LengthMode::default(),
        abbreviations: Vec::new(),
        require_sentence_capital: true,
        ignore_link_urls: true,
        atomic_spans: true,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = "> This is sentence one in a blockquote. This is sentence two that makes it long.\nThis lazy continuation also has two sentences. It should be skipped when blockquotes is false.";
    let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    assert_eq!(
        result.len(),
        0,
        "Reflow should not warn about lazy continuation in blockquote when blockquotes=false"
    );
}

#[test]
fn test_blockquotes_false_paragraph_after_blockquote_still_warns() {
    // Regular paragraphs after a blockquote (separated by blank line)
    // should still be checked when blockquotes=false
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(50),
        paragraphs: true,
        blockquotes: false,
        code_blocks: true,
        code_spans: true,
        tables: true,
        headings: true,
        strict: false,
        stern: false,
        heading_line_length: None,
        code_block_line_length: None,
        reflow: false,
        reflow_mode: ReflowMode::default(),
        length_mode: LengthMode::default(),
        abbreviations: Vec::new(),
        require_sentence_capital: true,
        ignore_link_urls: true,
        atomic_spans: true,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content =
        "> Short blockquote.\n\nThis regular paragraph exceeds the fifty character line length limit and should warn.";
    let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    assert_eq!(
        result.len(),
        1,
        "Regular paragraph after blockquote should still warn when blockquotes=false"
    );
}

// --- HTML-only line exemption tests (issue #535) ---

#[test]
fn test_html_only_badge_line_exempt() {
    let rule = MD013LineLength::new(80, false, false, false, false);
    let content = r#"# Demo

<a href="https://dotfyle.com/plugins/chrisgrieser/nvim-rulebook"><img alt="badge" src="https://dotfyle.com/plugins/chrisgrieser/nvim-rulebook/shield"/></a>"#;
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    assert!(
        result.is_empty(),
        "HTML-only badge line should be exempt in non-strict mode, got: {result:?}"
    );
}

#[test]
fn test_html_only_img_with_attributes_exempt() {
    let rule = MD013LineLength::new(80, false, false, false, false);
    let content = r#"<img src="https://example.com/very-long-path/to/image.png" alt="screenshot of the application" width="1286" height="185"/>"#;
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    assert!(
        result.is_empty(),
        "HTML-only img tag should be exempt in non-strict mode, got: {result:?}"
    );
}

#[test]
fn test_html_only_multiple_badges_exempt() {
    let rule = MD013LineLength::new(80, false, false, false, false);
    let content = r#"<a href="https://example.com/first"><img src="https://img.shields.io/badge/first-blue"/></a> <a href="https://example.com/second"><img src="https://img.shields.io/badge/second-green"/></a>"#;
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    assert!(
        result.is_empty(),
        "Multiple HTML badge tags on one line should be exempt, got: {result:?}"
    );
}

#[test]
fn test_html_only_not_exempt_in_strict_mode() {
    let rule = MD013LineLength::new(80, false, false, false, true);
    let content = r#"<a href="https://dotfyle.com/plugins/chrisgrieser/nvim-rulebook"><img alt="badge" src="https://dotfyle.com/plugins/chrisgrieser/nvim-rulebook/shield"/></a>"#;
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    assert!(
        !result.is_empty(),
        "HTML-only lines should NOT be exempt in strict mode"
    );
}

#[test]
fn test_html_with_text_outside_tags_not_exempt() {
    let rule = MD013LineLength::new(80, false, false, false, false);
    let content = r#"Check out this badge: <a href="https://dotfyle.com/plugins/chrisgrieser/nvim-rulebook"><img alt="badge" src="https://dotfyle.com/plugins/chrisgrieser/nvim-rulebook/shield"/></a>"#;
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    assert!(
        !result.is_empty(),
        "Lines with text outside HTML tags should still be flagged"
    );
}

#[test]
fn test_html_link_with_text_exempt_like_markdown_link() {
    // <a href="url">text</a> is functionally identical to [text](url)
    // which is already exempt — HTML links should be exempt too
    let rule = MD013LineLength::new(30, false, false, false, false);
    let content = r#"<a href="https://example.com/very-long-path">Click here for more information about this topic and read the docs</a>"#;
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    assert!(
        result.is_empty(),
        "HTML link with text should be exempt (consistent with markdown link exemption), got: {result:?}"
    );
}

#[test]
fn test_html_formatting_tags_without_urls_not_exempt() {
    // <b>, <p>, <em> etc. without URL attributes should still be flagged
    let rule = MD013LineLength::new(30, false, false, false, false);
    let content = r#"<b>This is very long bold text that definitely exceeds the thirty char limit easily</b>"#;
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    assert!(
        !result.is_empty(),
        "Formatting tags without URL attributes should still be flagged"
    );
}

#[test]
fn test_html_link_with_target_blank_exempt() {
    // HTML used because markdown can't do target="_blank"
    let rule = MD013LineLength::new(80, false, false, false, false);
    let content =
        r#"<a href="https://example.com/very-long-path/to/documentation/page" target="_blank">Documentation</a>"#;
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    assert!(
        result.is_empty(),
        "HTML link with target=_blank should be exempt, got: {result:?}"
    );
}

#[test]
fn test_html_only_in_list_exempt() {
    let rule = MD013LineLength::new(80, false, false, false, false);
    let content = r#"- <a href="https://dotfyle.com/plugins/chrisgrieser/nvim-rulebook"><img alt="badge" src="https://dotfyle.com/plugins/chrisgrieser/nvim-rulebook/shield"/></a>"#;
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    assert!(
        result.is_empty(),
        "HTML-only line in list item should be exempt, got: {result:?}"
    );
}

#[test]
fn test_html_only_in_blockquote_exempt() {
    let rule = MD013LineLength::new(80, false, false, false, false);
    let content = r#"> <a href="https://dotfyle.com/plugins/chrisgrieser/nvim-rulebook"><img alt="badge" src="https://dotfyle.com/plugins/chrisgrieser/nvim-rulebook/shield"/></a>"#;
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    assert!(
        result.is_empty(),
        "HTML-only line in blockquote should be exempt, got: {result:?}"
    );
}

#[test]
fn test_html_only_in_blockquote_inside_list_item_exempt() {
    let rule = MD013LineLength::new(80, false, false, false, false);
    let content = r#"- > <a href="https://dotfyle.com/plugins/chrisgrieser/nvim-rulebook"><img alt="badge" src="https://dotfyle.com/plugins/chrisgrieser/nvim-rulebook/shield"/></a>"#;
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    assert!(
        result.is_empty(),
        "HTML-only line in a blockquote inside a list item should be exempt, got: {result:?}"
    );
}

#[test]
fn test_html_only_in_list_item_inside_blockquote_exempt() {
    let rule = MD013LineLength::new(80, false, false, false, false);
    let content = r#"> - <a href="https://dotfyle.com/plugins/chrisgrieser/nvim-rulebook"><img alt="badge" src="https://dotfyle.com/plugins/chrisgrieser/nvim-rulebook/shield"/></a>"#;
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    assert!(
        result.is_empty(),
        "HTML-only line in a list item inside a blockquote should be exempt, got: {result:?}"
    );
}

#[test]
fn test_html_only_media_elements_exempt() {
    let rule = MD013LineLength::new(80, false, false, false, false);
    let content = r#"<video src="https://example.com/very-long-path/to/video.mp4" poster="https://example.com/very-long-path/thumb.jpg" controls></video>"#;
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    assert!(
        result.is_empty(),
        "HTML-only media element should be exempt, got: {result:?}"
    );
}

#[test]
fn test_html_only_with_quoted_angle_brackets_exempt() {
    let rule = MD013LineLength::new(80, false, false, false, false);
    let content = r#"<img alt="comparison: value_a > value_b shows the difference clearly in this long alt text" src="https://example.com/image.png"/>"#;
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    assert!(
        result.is_empty(),
        "HTML tag with > in quoted attribute should be exempt, got: {result:?}"
    );
}

#[test]
fn test_html_only_reflow_mode_not_merged_into_paragraph() {
    // With reflow enabled, HTML-only lines should NOT be merged into adjacent paragraphs.
    // This was the actual bug: the reflow path didn't recognize HTML-only lines as
    // paragraph boundaries, causing them to be absorbed and flagged.
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(80),
        reflow: true,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = "Some paragraph text.\n\n<a href=\"https://dotfyle.com/plugins/chrisgrieser/nvim-rulebook\"><img alt=\"badge\" src=\"https://dotfyle.com/plugins/chrisgrieser/nvim-rulebook/shield\"/></a>";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    assert!(
        result.is_empty(),
        "HTML-only line should not generate warnings in reflow mode, got: {result:?}"
    );
}

#[test]
fn test_html_only_reflow_mode_preserves_html_line() {
    // Fix mode should not modify HTML-only lines
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(80),
        reflow: true,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = "Some paragraph text.\n\n<a href=\"https://dotfyle.com/plugins/chrisgrieser/nvim-rulebook\"><img alt=\"badge\" src=\"https://dotfyle.com/plugins/chrisgrieser/nvim-rulebook/shield\"/></a>\n\nMore text after.";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let fixed = rule.fix(&ctx).unwrap();
    assert!(
        fixed.contains(r#"<a href="https://dotfyle.com/plugins/chrisgrieser/nvim-rulebook"><img alt="badge" src="https://dotfyle.com/plugins/chrisgrieser/nvim-rulebook/shield"/></a>"#),
        "Fix should preserve HTML-only line unchanged, got:\n{fixed}"
    );
}

#[test]
fn test_html_link_with_text_reflow_mode_exempt() {
    // <a href="url">text</a> should also be exempt in reflow mode
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(80),
        reflow: true,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = "<a href=\"https://example.com/very-long-path/to/documentation/page\" target=\"_blank\">Click here for documentation</a>";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    assert!(
        result.is_empty(),
        "HTML link with text should be exempt in reflow mode, got: {result:?}"
    );
}

#[test]
fn test_html_only_adjacent_to_paragraph_not_absorbed() {
    // An HTML-only line adjacent to a long paragraph should not be merged
    // into that paragraph during reflow
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(80),
        reflow: true,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = "This is paragraph text that is quite long and exceeds the eighty character limit set for this test case.\n<a href=\"https://example.com\"><img src=\"https://example.com/badge.svg\" alt=\"badge\"/></a>";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let fixed = rule.fix(&ctx).unwrap();

    // The paragraph should be reflowed but the HTML line should be preserved
    assert!(
        fixed.contains(r#"<a href="https://example.com"><img src="https://example.com/badge.svg" alt="badge"/></a>"#),
        "HTML-only line should be preserved during adjacent paragraph reflow, got:\n{fixed}"
    );
}

// ─── Issue #582: MD013 must not report joined-paragraph length on under-limit list items ───

fn make_normalize_rule(line_length: usize) -> MD013LineLength {
    MD013LineLength::from_config_struct(MD013Config {
        line_length: crate::types::LineLength::from_const(line_length),
        reflow: true,
        reflow_mode: ReflowMode::Normalize,
        ..Default::default()
    })
}

/// (a) The exact reproducer from issue #582. Physical lines are 78 and 15 chars;
/// the joined paragraph would be 92 chars. MD013 must not warn — no physical
/// line exceeds the 80-char limit.
#[test]
fn test_no_warning_when_list_item_physical_lines_under_limit() {
    let rule = make_normalize_rule(80);
    // `- [ ] ` (6) + 72-char body = 78 chars, under 80.
    let content = "- [ ] @holdex/hr-payroll-operations: post additional costs in own payout issue\n  and link here\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    assert!(
        result.is_empty(),
        "MD013 must not warn on an under-limit list item; got: {result:?}"
    );
}

/// (b) When at least one physical line does exceed the limit, the message must
/// report that physical line's length, not the joined-paragraph length.
#[test]
fn test_length_warning_uses_physical_line_length_not_joined() {
    let rule = make_normalize_rule(80);
    // Build a first line that is exactly 84 characters:
    //   "- [ ] " (6) + 78-char body = 84.
    let first = format!("- [ ] {}", "x".repeat(78));
    assert_eq!(first.chars().count(), 84);
    let content = format!("{first}\n  and link here\n");
    let ctx = LintContext::new(&content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    let over_limit_warnings: Vec<_> = result.iter().filter(|w| w.message.starts_with("Line length")).collect();
    assert!(
        !over_limit_warnings.is_empty(),
        "Expected a length warning; got: {result:?}"
    );
    let msg = &over_limit_warnings[0].message;
    assert!(
        msg.contains("Line length 84 exceeds 80 characters"),
        "Expected physical-line length 84, got: {msg:?}"
    );
    assert!(
        !msg.contains("98"),
        "Message must not report the joined-paragraph length (98); got: {msg:?}"
    );
}

/// (c) Same semantics for an ordered-list item.
#[test]
fn test_no_warning_when_under_limit_ordered_list_item() {
    let rule = make_normalize_rule(80);
    // "1. " (3) + 75-char body = 78 chars.
    let content = format!("1. {}\n   and tail\n", "x".repeat(75));
    let ctx = LintContext::new(&content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    assert!(
        result.is_empty(),
        "MD013 must not warn on an under-limit ordered list item; got: {result:?}"
    );
}

/// (d) Same semantics when the item is nested under an outer list.
#[test]
fn test_no_warning_when_under_limit_nested_list_item() {
    let rule = make_normalize_rule(80);
    // Outer item line is short; nested item's marker+body = "  - " (4) + 74 = 78.
    let nested_body = "x".repeat(74);
    let content = format!("- outer\n  - {nested_body}\n    tail\n");
    let ctx = LintContext::new(&content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    assert!(
        result.is_empty(),
        "MD013 must not warn on an under-limit nested list item; got: {result:?}"
    );
}

/// (e) Task-list variants. All three checkbox states (`- [ ] `, `- [x] `, `- [X] `)
/// must be handled identically.
#[test]
fn test_no_warning_when_under_limit_task_list_item() {
    let rule = make_normalize_rule(80);
    for marker in &["- [ ] ", "- [x] ", "- [X] "] {
        // marker (6) + 72-char body = 78 chars.
        let content = format!("{marker}{}\n  and tail\n", "y".repeat(72));
        let ctx = LintContext::new(&content, MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "MD013 must not warn on under-limit task-list item with marker {marker:?}; got: {result:?}"
        );
    }
}

/// (f) When a list item contains a short paragraph plus an admonition whose body
/// line is over the limit, the warning still fires and reports the admonition
/// body's physical length.
#[test]
fn test_mixed_content_list_item_admonition_body_over_limit() {
    let rule = MD013LineLength::from_config_struct(MD013Config {
        line_length: crate::types::LineLength::from_const(80),
        reflow: true,
        reflow_mode: ReflowMode::Normalize,
        ..Default::default()
    });
    // Admonition header at 4-space indent (standard for admonition nested under
    // "- " marker); body at 8-space indent. Body line is 8 + 82 = 90 chars.
    let body = "z".repeat(82);
    let content = format!("- short head\n\n    !!! note\n        {body}\n");
    let ctx = LintContext::new(&content, MarkdownFlavor::MkDocs, None);
    let result = rule.check(&ctx).unwrap();

    let length_warnings: Vec<_> = result.iter().filter(|w| w.message.starts_with("Line length")).collect();
    assert!(
        !length_warnings.is_empty(),
        "Expected a length warning for over-limit admonition body; got: {result:?}"
    );
    let expected_len = 8 + body.chars().count();
    let expected = format!("Line length {expected_len} exceeds 80 characters");
    let any_match = length_warnings.iter().any(|w| w.message.contains(&expected));
    assert!(
        any_match,
        "Expected admonition body physical length ({expected_len}); got messages: {:?}",
        length_warnings.iter().map(|w| &w.message).collect::<Vec<_>>()
    );
}

/// (g) A list item whose only over-limit line is inside a fenced code block:
/// the per-line warning on the code line surfaces (since `code_blocks=true` by
/// default), and NO paragraph-level warning fires — the new gate excludes
/// `in_code_block` lines from its physical-line scan. The code body uses
/// whitespace so MD013's non-strict "last token forgiveness" heuristic does
/// not silence the per-line check.
#[test]
fn test_mixed_content_list_item_preserved_block_over_limit() {
    let rule = make_normalize_rule(80);
    // Code body line inside fenced code block, indented 2 spaces (list-item
    // continuation). Use multiple short tokens separated by spaces so the line
    // registers as over-limit for MD013 even in non-strict mode. Total length
    // = 2 indent + 85 body = 87 chars.
    let code_body = ["alpha beta gamma delta epsilon"; 4].join(" ");
    assert!(
        code_body.chars().count() >= 78,
        "code body must exceed 78 chars to trigger with 2-space indent; got {}",
        code_body.chars().count()
    );
    let content = format!("- short head\n\n  ```\n  {code_body}\n  ```\n");
    let ctx = LintContext::new(&content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    // The per-line path should flag the code line at its physical length.
    let code_line_warnings: Vec<_> = result.iter().filter(|w| w.line == 4).collect();
    assert!(
        !code_line_warnings.is_empty(),
        "Expected per-line warning for over-limit code block line at line 4; got: {result:?}"
    );

    // No paragraph-level warning should fire on the list-item head.
    let paragraph_warnings: Vec<_> = result.iter().filter(|w| w.line == 1).collect();
    assert!(
        paragraph_warnings.is_empty(),
        "Expected NO paragraph-level warning on the list-item head; got: {paragraph_warnings:?}"
    );
}

/// (h) MkDocs-strict flavor: continuation indent differs, but MD013 must still
/// not warn when physical lines are all under limit.
#[test]
fn test_mkdocs_strict_flavor_under_limit_list_item() {
    let rule = make_normalize_rule(80);
    // MkDocs prefers 4-space continuation indent. Head = "- " (2) + 76 = 78 chars.
    let head_body = "m".repeat(76);
    let content = format!("- {head_body}\n    and tail\n");
    let ctx = LintContext::new(&content, MarkdownFlavor::MkDocs, None);
    let result = rule.check(&ctx).unwrap();
    assert!(
        result.is_empty(),
        "MD013 must not warn on an under-limit list item under MkDocs flavor; got: {result:?}"
    );
}

/// (i) Idempotency: running check() twice on an under-limit list item yields
/// zero warnings both times. Reproduces the "persistent warning" symptom from
/// the issue.
#[test]
fn test_idempotent_under_limit_list_item_with_unfixable() {
    let rule = make_normalize_rule(80);
    let content = "- [ ] @holdex/hr-payroll-operations: post additional costs in own payout issue\n  and link here\n";
    let ctx1 = LintContext::new(content, MarkdownFlavor::Standard, None);
    let run1 = rule.check(&ctx1).unwrap();
    assert!(run1.is_empty(), "First check() must be clean; got: {run1:?}");

    let ctx2 = LintContext::new(content, MarkdownFlavor::Standard, None);
    let run2 = rule.check(&ctx2).unwrap();
    assert!(run2.is_empty(), "Second check() must be clean; got: {run2:?}");
}

/// (j) Regression guard for #579: a list item with a genuinely long single
/// physical line still triggers reflow and reports the physical length.
#[test]
fn test_reflow_still_wraps_when_physical_line_over_limit() {
    let rule = make_normalize_rule(80);
    // "- [ ] " (6) + 123 chars = 129 chars. Use a repeated wrappable token so
    // the reflow has break points to wrap at.
    let body = "word ".repeat(24).trim_end().to_string(); // 24 * 5 - 1 = 119 chars
    let first = format!("- [ ] {body} xxxxx"); // 6 + 119 + 1 + 5 = 131 — adjust below
    let first_len = first.chars().count();
    assert!(first_len > 80, "test setup: first line must exceed 80 chars");
    let content = format!("{first}\n");

    let ctx = LintContext::new(&content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    let length_warnings: Vec<_> = result.iter().filter(|w| w.message.starts_with("Line length")).collect();
    assert!(
        !length_warnings.is_empty(),
        "Expected a length warning for a 129-char line; got: {result:?}"
    );
    let msg = &length_warnings[0].message;
    let expected = format!("Line length {first_len} exceeds 80 characters");
    assert!(
        msg.contains(&expected),
        "Expected physical-line length {first_len}; got: {msg:?}"
    );

    // And the reflow fix must actually produce a wrapped output.
    let fix = length_warnings[0].fix.as_ref().expect("Expected a fix");
    assert!(
        fix.replacement.contains('\n'),
        "Fix must wrap the long line; got: {:?}",
        fix.replacement
    );
    assert!(
        fix.replacement.starts_with("- [ ] "),
        "Fix must preserve the task-list marker; got: {:?}",
        fix.replacement
    );
}

/// (k) A list item whose only over-limit line is inside an HTML block. The per-line
/// path excludes `in_html_block` lines from length checks unconditionally, so no
/// warning fires at all. The new paragraph gate must not re-introduce a warning
/// via the joined-length path.
#[test]
fn test_mixed_content_list_item_preserved_html_over_limit() {
    let rule = make_normalize_rule(80);
    // HTML block body line, indented 2 spaces: 2 + 85 chars = 87 chars.
    let html_payload = "a".repeat(85);
    let content = format!("- short head\n\n  <div>\n  {html_payload}\n  </div>\n");
    let ctx = LintContext::new(&content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    assert!(
        result.is_empty(),
        "MD013 must not warn on any line of a list item whose only over-limit line is inside an HTML block; got: {result:?}"
    );
}

/// (l) With `line-length = 0` (documented "no limit"), normalize mode joins a
/// hard-wrapped list item onto one line, exactly as it already does for
/// paragraphs (issue #639: list items behave like paragraphs). Because no
/// length limit applies, the warning is the structural "could be normalized"
/// advisory, never a length violation.
#[test]
fn test_normalize_mode_list_item_line_length_zero_joins_like_paragraph() {
    let rule = make_normalize_rule(0);

    // List item: two physical lines that should collapse into one.
    let list_content = "- Short first line\n  continued here\n";
    let list_ctx = LintContext::new(list_content, MarkdownFlavor::Standard, None);
    let list_result = rule.check(&list_ctx).unwrap();
    assert_eq!(
        list_result.len(),
        1,
        "line-length = 0 must join a hard-wrapped list item, like a paragraph; got: {list_result:?}"
    );
    let list_warning = &list_result[0];
    assert!(
        list_warning.message.contains("could be normalized") && !list_warning.message.contains("exceeds"),
        "at line-length = 0 the warning is a structural join, not a length violation; got: {:?}",
        list_warning.message
    );
    let list_fix = list_warning.fix.as_ref().expect("join warning must carry a fix");
    assert_eq!(
        list_fix.replacement, "- Short first line continued here\n",
        "fix must join the list item onto one line; got: {:?}",
        list_fix.replacement
    );

    // Paragraph with the same shape: confirm the list-item behavior mirrors it.
    let para_content = "Short first line\ncontinued here\n";
    let para_ctx = LintContext::new(para_content, MarkdownFlavor::Standard, None);
    let para_result = rule.check(&para_ctx).unwrap();
    assert_eq!(
        para_result.len(),
        1,
        "paragraph baseline must also join at line-length = 0; got: {para_result:?}"
    );
}

/// The normalize gate distinguishes a prose rewrap (issue #639: join hard-wrapped
/// list items) from a pure continuation-indent change (issue #582: leave
/// already-fitting items alone, owned by MD077). With the same rule and a
/// generous limit, an item that only needs re-indenting must stay silent while a
/// joinable item must warn.
#[test]
fn test_normalize_gate_warns_on_prose_join_but_not_indent_only() {
    let rule = make_normalize_rule(80);

    // Indent-only: the first line is 78 chars, so even the first continuation
    // word ("and") cannot be pulled up (78 + 1 + 3 > 80). No word ever moves;
    // the only possible change is re-indenting the 2-space continuation to the
    // task-content column. Must not warn (MD077 owns continuation indentation).
    let indent_only = format!("- [ ] {}\n  and more here\n", "a".repeat(72));
    let indent_ctx = LintContext::new(&indent_only, MarkdownFlavor::Standard, None);
    let indent_result = rule.check(&indent_ctx).unwrap();
    assert!(
        indent_result.is_empty(),
        "a pure continuation-indent change must not warn (MD077 owns indentation); got: {indent_result:?}"
    );

    // Prose join: a plain bullet whose continuation is correctly aligned and
    // whose joined text (64 chars) fits the limit, so the only change is joining
    // the two lines into one.
    let joinable = "- a hard-wrapped bullet that has been\n  split across two lines here\n";
    let join_ctx = LintContext::new(joinable, MarkdownFlavor::Standard, None);
    let join_result = rule.check(&join_ctx).unwrap();
    assert_eq!(
        join_result.len(),
        1,
        "a joinable list item must warn so normalize can rejoin it; got: {join_result:?}"
    );
    let fix = join_result[0].fix.as_ref().expect("join warning must carry a fix");
    assert_eq!(
        fix.replacement, "- a hard-wrapped bullet that has been split across two lines here\n",
        "fix must join the bullet onto one line; got: {:?}",
        fix.replacement
    );
}

#[test]
fn test_normalize_gate_ignores_trailing_whitespace_only_change() {
    let rule = make_normalize_rule(80);

    // The first line is 78 chars, so the first continuation word ("and") cannot be
    // pulled up (78 + 1 + 3 > 80); no word ever moves. The continuation is already
    // at the correct task-content column (6 spaces), so the only difference between
    // the source and a reflow is the trailing space on the continuation line.
    // Trailing whitespace is MD009's responsibility, not a prose change, so MD013
    // must stay silent.
    let trailing_ws = format!("- [ ] {}\n      and more here \n", "a".repeat(72));
    let ctx = LintContext::new(&trailing_ws, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    assert!(
        result.is_empty(),
        "a trailing-whitespace-only change must not warn (MD009 owns trailing whitespace); got: {result:?}"
    );
}

// -----------------------------------------------------------------------------
// markdownlint parity: heading_line_length, code_block_line_length, stern
// -----------------------------------------------------------------------------

fn make_rule(config: MD013Config) -> MD013LineLength {
    MD013LineLength::from_config_struct(config)
}

#[test]
fn test_md013_heading_line_length_loosens_for_headings_only() {
    // heading_line_length = 200 means headings get a 200-char budget
    // even though body lines still use line_length = 50.
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(50),
        heading_line_length: Some(crate::types::LineLength::from_const(200)),
        strict: true,
        ..MD013Config::default()
    };
    let rule = make_rule(config);
    let long_heading = format!("# {}", "h".repeat(120));
    let long_body = "x".repeat(120);
    let content = format!("{long_heading}\n\n{long_body}\n");
    let ctx = LintContext::new(&content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    assert_eq!(
        result.len(),
        1,
        "heading_line_length should permit the heading and only flag the body line, got {result:?}"
    );
    assert_eq!(result[0].line, 3, "violation must be on the body line");
}

#[test]
fn test_md013_heading_line_length_tightens_for_headings_only() {
    // heading_line_length stricter than line_length: the heading is flagged
    // even though it would be fine under the document-wide budget.
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(200),
        heading_line_length: Some(crate::types::LineLength::from_const(20)),
        strict: true,
        ..MD013Config::default()
    };
    let rule = make_rule(config);
    let content = "# This heading is way too long for the heading budget\n\nshort body line\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    assert_eq!(
        result.len(),
        1,
        "stricter heading_line_length should flag the heading, got {result:?}"
    );
    assert_eq!(result[0].line, 1);
    assert!(
        result[0].message.contains("exceeds 20 characters"),
        "warning should reference the heading-specific limit, got {:?}",
        result[0].message
    );
}

#[test]
fn test_md013_code_block_line_length_loosens_for_code_only() {
    // code_block_line_length = 300 lets code blocks have very long lines
    // (URLs, tokens, etc.) while body text stays at 50.
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(50),
        code_block_line_length: Some(crate::types::LineLength::from_const(300)),
        strict: true,
        ..MD013Config::default()
    };
    let rule = make_rule(config);
    let long_code = "x".repeat(120);
    let long_body = "y".repeat(120);
    let content = format!("```\n{long_code}\n```\n\n{long_body}\n");
    let ctx = LintContext::new(&content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    assert_eq!(
        result.len(),
        1,
        "code_block_line_length should exempt the fenced code line and only flag the body, got {result:?}"
    );
    assert_eq!(result[0].line, 5, "violation must be on the body line");
}

#[test]
fn test_md013_code_block_line_length_tightens_for_code_only() {
    // code_block_line_length stricter than line_length: code blocks flagged
    // even though body lines of the same length pass.
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(200),
        code_block_line_length: Some(crate::types::LineLength::from_const(20)),
        strict: true,
        ..MD013Config::default()
    };
    let rule = make_rule(config);
    let content = "```\nthis line in the code block is way past twenty\n```\n\nshort body\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    assert_eq!(
        result.len(),
        1,
        "stricter code_block_line_length should flag the code line, got {result:?}"
    );
    assert_eq!(result[0].line, 2);
    assert!(
        result[0].message.contains("exceeds 20 characters"),
        "warning should reference the code-block-specific limit, got {:?}",
        result[0].message
    );
}

#[test]
fn test_md013_stern_flags_wrappable_long_lines() {
    // stern mode: a line that has whitespace before the limit is "wrappable"
    // and gets flagged, even though default mode would forgive the trailing
    // long token.
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(20),
        stern: true,
        ..MD013Config::default()
    };
    let rule = make_rule(config);
    // 24 chars, has a space — wrappable. Default mode would forgive the
    // trailing token; stern mode flags it.
    let content = "this line is wrappable here\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    assert_eq!(
        result.len(),
        1,
        "stern should flag wrappable long lines that default mode forgives, got {result:?}"
    );
}

#[test]
fn test_md013_stern_allows_unwrappable_lines() {
    // stern mode: a line that is a single non-whitespace token (no spaces
    // anywhere) cannot be wrapped, so stern allows it even when long.
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(20),
        stern: true,
        ..MD013Config::default()
    };
    let rule = make_rule(config);
    let content = "supercalifragilisticexpialidocious-and-then-some\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    assert!(
        result.is_empty(),
        "stern must permit single-token lines that cannot be wrapped, got {result:?}"
    );
}

#[test]
fn test_md013_stern_allows_unwrappable_heading_and_blockquote() {
    // The notWrappableRe pattern also matches "# token" and "> token" —
    // headings/blockquotes whose content is one solid token.
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(20),
        stern: true,
        ..MD013Config::default()
    };
    let rule = make_rule(config);
    let content = "# supercalifragilisticexpialidocious\n\n> looooooooooooooooooooong-quote-token\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    assert!(
        result.is_empty(),
        "stern must permit unwrappable heading/blockquote single-token lines, got {result:?}"
    );
}

#[test]
fn test_md013_stern_strict_takes_precedence() {
    // When both strict and stern are true, strict semantics win (no
    // exceptions whatsoever).
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(20),
        strict: true,
        stern: true,
        ..MD013Config::default()
    };
    let rule = make_rule(config);
    let content = "supercalifragilisticexpialidocious-and-then-some\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    assert_eq!(
        result.len(),
        1,
        "strict must override stern's unwrappable exemption, got {result:?}"
    );
}

// A long URL that pushes the line past 80 on its own; the visible text is short.
const LONG_URL: &str = "https://example.com/an/extremely/long/url/path/that/keeps/going/well/past/eighty/columns";

#[test]
fn test_md013_ignore_link_urls_on_forgives_wrappable_link_line() {
    // Default: ignore_link_urls = true. A line over the limit only because of an
    // inline link's URL is forgiven, even in stern mode.
    let config = MD013Config {
        stern: true,
        ..MD013Config::default()
    };
    let rule = make_rule(config);
    let content = format!("Some lead text here [x]({LONG_URL}) and trailing words.\n");
    let ctx = LintContext::new(&content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    assert!(
        result.is_empty(),
        "with ignore_link_urls on, a URL-only-over link line is forgiven, got {result:?}"
    );
}

#[test]
fn test_md013_ignore_link_urls_off_flags_wrappable_link_line() {
    // stern + ignore_link_urls = false: count the URL toward the line length, so a
    // link line with wrappable text around it is flagged (what strict also does).
    let config = MD013Config {
        stern: true,
        ignore_link_urls: false,
        ..MD013Config::default()
    };
    let rule = make_rule(config);
    let content = format!("Some lead text here [x]({LONG_URL}) and trailing words.\n");
    let ctx = LintContext::new(&content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    assert_eq!(
        result.len(),
        1,
        "with ignore_link_urls off, the link line must be flagged, got {result:?}"
    );
}

#[test]
fn test_md013_ignore_link_urls_off_still_exempts_unbreakable_link() {
    // The key difference from strict: a standalone link (a single unbreakable
    // token) stays exempt under stern even with tolerance off, because stern's
    // single-token exemption is independent of ignore_link_urls.
    let config = MD013Config {
        stern: true,
        ignore_link_urls: false,
        ..MD013Config::default()
    };
    let rule = make_rule(config);
    for content in [format!("[x]({LONG_URL})\n"), format!("- [x]({LONG_URL})\n")] {
        let ctx = LintContext::new(&content, MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "stern + tolerance off must still exempt an unbreakable standalone link, got {result:?} for {content:?}"
        );
    }

    // strict, by contrast, flags even the unbreakable standalone link.
    let strict = make_rule(MD013Config {
        strict: true,
        ..MD013Config::default()
    });
    let content = format!("[x]({LONG_URL})\n");
    let ctx = LintContext::new(&content, MarkdownFlavor::Standard, None);
    assert_eq!(
        strict.check(&ctx).unwrap().len(),
        1,
        "strict flags the standalone link that stern + tolerance off exempts"
    );
}

#[test]
fn test_md013_stern_exempts_atomic_link_in_list_item_with_spaces() {
    // Test Case 1 from bug fix prompt
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(80),
        stern: true,
        ignore_link_urls: false,
        ..MD013Config::default()
    };
    let rule = make_rule(config);
    // Link text has spaces, URL is long. Total line is ~110 chars.
    let content =
        "-   [Link Text](http://a-very-long-url-that-exceeds-eighty-characters-on-its-own-1234567890.com/path)\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    assert!(
        result.is_empty(),
        "Expected no warnings for standalone long link (with spaces in text) in list item even with ignore_link_urls=false and stern=true, got {result:?}"
    );
}

#[test]
fn test_md013_stern_exempts_blockquote_in_list_item_with_long_link() {
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(80),
        stern: true,
        ignore_link_urls: false,
        ..MD013Config::default()
    };
    let rule = make_rule(config);
    let content =
        "-   > [Link Text](http://a-very-long-url-that-exceeds-eighty-characters-on-its-own-1234567890.com/path)\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    assert!(
        result.is_empty(),
        "Expected no warnings for blockquote in list item with long link, got {result:?}"
    );
}

#[test]
fn test_md013_reflow_paragraph_with_long_link() {
    // Test Case 2 from bug fix prompt
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(80),
        stern: true,
        ignore_link_urls: false,
        reflow: true,
        ..MD013Config::default()
    };
    let rule = make_rule(config);
    let content = "This is some text that should be wrapped before the long link [Link Text](http://a-very-long-url-that-exceeds-eighty-characters-on-its-own-1234567890.com/path) and some text after.\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);

    let fixed = rule.fix(&ctx).unwrap();
    let expected = "This is some text that should be wrapped before the long link\n[Link Text](http://a-very-long-url-that-exceeds-eighty-characters-on-its-own-1234567890.com/path)\nand some text after.\n";
    assert_eq!(fixed, expected);

    let ctx_fixed = LintContext::new(&fixed, MarkdownFlavor::Standard, None);
    let warnings_fixed = rule.check(&ctx_fixed).unwrap();
    assert!(
        warnings_fixed.is_empty(),
        "Expected no warnings after fix, got {warnings_fixed:?}"
    );
}

#[test]
fn test_md013_reflow_list_item_with_long_link() {
    // Test Case 3 from bug fix prompt
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(80),
        stern: true,
        ignore_link_urls: false,
        reflow: true,
        ..MD013Config::default()
    };
    let rule = make_rule(config);
    let content = "-   Some text that should be wrapped before the link [Link Text](http://a-very-long-url-that-exceeds-eighty-characters-on-its-own-1234567890.com/path)\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);

    let fixed = rule.fix(&ctx).unwrap();
    let expected = "- Some text that should be wrapped before the link\n  [Link Text](http://a-very-long-url-that-exceeds-eighty-characters-on-its-own-1234567890.com/path)\n";
    assert_eq!(fixed, expected);

    let ctx_fixed = LintContext::new(&fixed, MarkdownFlavor::Standard, None);
    let warnings_fixed = rule.check(&ctx_fixed).unwrap();
    assert!(
        warnings_fixed.is_empty(),
        "Expected no warnings after fix, got {warnings_fixed:?}"
    );
}

#[test]
fn test_md013_reflow_list_item_with_long_link_followed_by_text() {
    // Test Case: Link followed by text
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(80),
        stern: true,
        ignore_link_urls: false,
        reflow: true,
        ..MD013Config::default()
    };
    let rule = make_rule(config);
    let content = "-   [Link Text](http://a-very-long-url-that-exceeds-eighty-characters-on-its-own-1234567890.com/path) and some text after\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);

    let fixed = rule.fix(&ctx).unwrap();
    let expected = "- [Link Text](http://a-very-long-url-that-exceeds-eighty-characters-on-its-own-1234567890.com/path)\n  and some text after\n";
    assert_eq!(fixed, expected);

    let ctx_fixed = LintContext::new(&fixed, MarkdownFlavor::Standard, None);
    let warnings_fixed = rule.check(&ctx_fixed).unwrap();
    assert!(
        warnings_fixed.is_empty(),
        "Expected no warnings after fix, got {warnings_fixed:?}"
    );
}

#[test]
fn test_md013_ignore_link_urls_off_default_mode() {
    // ignore_link_urls is orthogonal to stern: it also disables the forgiveness
    // in default mode (the trailing-token rule does not save a mid-line link).
    let config = MD013Config {
        ignore_link_urls: false,
        ..MD013Config::default()
    };
    let rule = make_rule(config);
    let content = format!("Some lead text here [x]({LONG_URL}) and trailing words.\n");
    let ctx = LintContext::new(&content, MarkdownFlavor::Standard, None);
    assert_eq!(
        rule.check(&ctx).unwrap().len(),
        1,
        "ignore_link_urls off flags the link line in default mode too"
    );
}

#[test]
fn test_md013_heading_line_length_unset_falls_back_to_line_length() {
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(20),
        heading_line_length: None,
        strict: true,
        ..MD013Config::default()
    };
    let rule = make_rule(config);
    let content = "# This heading is well past twenty chars\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    assert_eq!(
        result.len(),
        1,
        "unset heading_line_length must fall back to line_length, got {result:?}"
    );
    assert!(result[0].message.contains("exceeds 20 characters"));
}

#[test]
fn test_md013_code_block_line_length_unset_falls_back_to_line_length() {
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(20),
        code_block_line_length: None,
        strict: true,
        ..MD013Config::default()
    };
    let rule = make_rule(config);
    let content = "```\nthis fenced code line is way too long for twenty\n```\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    assert_eq!(
        result.len(),
        1,
        "unset code_block_line_length must fall back to line_length, got {result:?}"
    );
    assert!(result[0].message.contains("exceeds 20 characters"));
}

#[test]
fn test_md013_combined_three_distinct_limits() {
    // Headings 100, code 200, body 50 — three distinct budgets.
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(50),
        heading_line_length: Some(crate::types::LineLength::from_const(100)),
        code_block_line_length: Some(crate::types::LineLength::from_const(200)),
        strict: true,
        ..MD013Config::default()
    };
    let rule = make_rule(config);
    let heading = format!("# {}", "h".repeat(80)); // 82 chars, under 100
    let code = "c".repeat(150); // 150 chars, under 200
    let body = "b".repeat(80); // 80 chars, over 50
    let content = format!("{heading}\n\n```\n{code}\n```\n\n{body}\n");
    let ctx = LintContext::new(&content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    assert_eq!(
        result.len(),
        1,
        "only the body line should violate when each context has its own budget, got {result:?}"
    );
    assert_eq!(result[0].line, 7);
    assert!(result[0].message.contains("exceeds 50 characters"));
}

#[test]
fn test_md013_stern_kebab_case_parses() {
    let toml_str = "stern = true\n";
    let config: MD013Config = toml::from_str(toml_str).unwrap();
    assert!(config.stern);
}

#[test]
fn test_md013_heading_line_length_kebab_case_parses() {
    let toml_str = "heading-line-length = 120\n";
    let config: MD013Config = toml::from_str(toml_str).unwrap();
    assert_eq!(config.heading_line_length.map(crate::types::LineLength::get), Some(120));
}

#[test]
fn test_md013_code_block_line_length_kebab_case_parses() {
    let toml_str = "code-block-line-length = 120\n";
    let config: MD013Config = toml::from_str(toml_str).unwrap();
    assert_eq!(
        config.code_block_line_length.map(crate::types::LineLength::get),
        Some(120)
    );
}

#[test]
fn test_md013_heading_line_length_snake_case_alias_parses() {
    let toml_str = "heading_line_length = 120\n";
    let config: MD013Config = toml::from_str(toml_str).unwrap();
    assert_eq!(config.heading_line_length.map(crate::types::LineLength::get), Some(120));
}

#[test]
fn test_md013_code_block_line_length_snake_case_alias_parses() {
    let toml_str = "code_block_line_length = 120\n";
    let config: MD013Config = toml::from_str(toml_str).unwrap();
    assert_eq!(
        config.code_block_line_length.map(crate::types::LineLength::get),
        Some(120)
    );
}

#[test]
fn test_md013_new_options_default_to_unset_or_false() {
    let config = MD013Config::default();
    assert!(config.heading_line_length.is_none());
    assert!(config.code_block_line_length.is_none());
    assert!(!config.stern);
}

#[test]
fn test_issue_125_tables_false_exempts_table_after_two_crlf_code_blocks() {
    // Issue #125: with CRLF line endings, `tables = false` failed to exempt a
    // table that appeared after two fenced code blocks. Table detection computed
    // line byte offsets as `line.len() + 1`, but `str::lines()` strips `\r`, so on
    // CRLF input the offset drifts one byte short per line. The drift eventually
    // pushed the second table's header byte position inside the preceding code
    // block's byte range, so the table was dropped from `ctx.table_blocks` and its
    // long rows were flagged despite `tables = false`. The first table (before any
    // code block) was unaffected, matching the reporter's "only the second table
    // fails".
    let long_cell = "Contrary to popular belief, Lorem Ipsum is not simply random text. It has roots in a piece of classical Latin literature from 45 BC, making it over 2000 years old.";
    let wide_table =
        format!("| 1 | 2 | 3 | 4 |\n| --- | --- | --- | --- |\n| {long_cell} | 123 | 456 | 789 |\n|  |  |  |  |\n");
    let content_lf = format!(
        "# Test rumdl linting in VScode\n\n## Wide table 1\n\n{wide_table}\n### Running the Command\n\nSome code\n\n```bash\necho \"First code block\"\n```\n\nMore code\n\n```bash\necho \"Second code block\"\n```\n\n## Wide table 2\n\n{wide_table}"
    );
    let content = content_lf.replace('\n', "\r\n");

    let ctx = LintContext::new(&content, MarkdownFlavor::Standard, None);

    // Both wide tables must be detected; the byte-offset bug dropped the second.
    assert_eq!(
        ctx.table_blocks.len(),
        2,
        "both wide tables should be detected in CRLF content; found {} table block(s)",
        ctx.table_blocks.len()
    );

    // line_length=120, code_blocks=false, tables=false, headings=true, strict=false
    let rule = MD013LineLength::new(120, false, false, true, false);
    let result = rule.check(&ctx).unwrap();
    assert!(
        result.is_empty(),
        "`tables = false` must exempt every table row, including the second table after two CRLF code blocks; got warnings at lines {:?}",
        result.iter().map(|w| w.line).collect::<Vec<_>>()
    );
}

// ---------------------------------------------------------------------------
// MyST directive reflow (issues #672, #673)
// ---------------------------------------------------------------------------

/// Issue #673: a `{figure}` directive whose body is only options (`:key: value`)
/// must not have its option lines or closing fence reflowed/joined. `figure` is a
/// content-bearing directive (its caption is prose), but the option lines and fences
/// are structural and must be preserved verbatim.
#[test]
fn test_myst_figure_directive_options_only_preserved() {
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(80),
        reflow: true,
        reflow_mode: ReflowMode::SemanticLineBreaks,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = "```{figure} my-figure.svg\n:align: center\n:width: 75%\n:class: only-light\n```\n";
    let ctx = LintContext::new(content, MarkdownFlavor::MyST, None);

    let fixed = rule.fix(&ctx).unwrap();
    assert_eq!(
        fixed, content,
        "options-only `{{figure}}` directive must be preserved verbatim, got:\n{fixed}"
    );
}

/// Issue #673 (companion): the fix must preserve the content-directive feature.
/// A `{figure}` caption is markdown prose and should still reflow under
/// semantic-line-breaks, while the option lines and fences stay verbatim.
#[test]
fn test_myst_figure_directive_caption_still_reflows() {
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(40),
        reflow: true,
        reflow_mode: ReflowMode::SemanticLineBreaks,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content =
        "```{figure} my-figure.svg\n:align: center\n\nFirst sentence of the caption. Second sentence is here.\n```\n";
    let ctx = LintContext::new(content, MarkdownFlavor::MyST, None);

    let fixed = rule.fix(&ctx).unwrap();

    // Structural lines preserved verbatim.
    assert!(
        fixed.contains("```{figure} my-figure.svg\n:align: center\n"),
        "opener and option line must be preserved, got:\n{fixed}"
    );
    assert!(
        fixed.ends_with("```\n"),
        "closing fence must be preserved, got:\n{fixed}"
    );
    // Caption prose reflowed onto separate sentence lines.
    assert!(
        fixed.contains("First sentence of the caption.\nSecond sentence is here."),
        "caption prose should reflow to semantic line breaks, got:\n{fixed}"
    );
}

/// Issue #672: a MyST inline role (`` {cite:p}`ref` ``) must not be broken at the
/// colon inside the role name. The whole `` {role}`content` `` unit is atomic; the
/// reflow break must land at the space before it.
#[test]
fn test_myst_role_not_broken_at_colon() {
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(80),
        reflow: true,
        reflow_mode: ReflowMode::SemanticLineBreaks,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = "This is a line that is longer then 80 characters {cite:p}`aReferenceToAnArticleThatProvesThatThisLineIsLongerThan80Characters`.\n";
    let ctx = LintContext::new(content, MarkdownFlavor::MyST, None);

    let fixed = rule.fix(&ctx).unwrap();

    assert!(
        !fixed.contains("{cite:\n") && !fixed.contains("\np}"),
        "role `{{cite:p}}` must not be split at the colon, got:\n{fixed}"
    );
    // The role unit stays intact on its own line.
    assert!(
        fixed.contains("{cite:p}`aReferenceToAnArticleThatProvesThatThisLineIsLongerThan80Characters`."),
        "the `{{role}}`content`` unit must remain intact, got:\n{fixed}"
    );
}

/// Issue #672 (edge): a `{...}` that is NOT a role (no trailing code span) must be
/// treated as ordinary text, not absorbed as an atomic unit. A non-MyST flavor must
/// be unaffected by role handling entirely.
#[test]
fn test_myst_role_only_when_followed_by_code_span() {
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(40),
        reflow: true,
        reflow_mode: ReflowMode::SemanticLineBreaks,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    // `{cite:p}` with no backtick content is not a role; it is plain text and may
    // wrap normally. Just assert content words are preserved (no corruption).
    let content = "A sentence mentioning {cite:p} without any backticks here at all today.\n";
    let ctx = LintContext::new(content, MarkdownFlavor::MyST, None);
    let fixed = rule.fix(&ctx).unwrap();
    let fixed_words: Vec<&str> = fixed.split_whitespace().collect();
    let orig_words: Vec<&str> = content.split_whitespace().collect();
    assert_eq!(fixed_words, orig_words, "words must be preserved, got:\n{fixed}");
}

/// Issue #673 (colon-fence variant): the `:::{figure}` directive form must also
/// preserve its option lines. MyST supports both ```` ```{figure} ```` and
/// `:::{figure}`; reflow must not join the option lines in either.
#[test]
fn test_myst_colon_figure_directive_options_only_preserved() {
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(80),
        reflow: true,
        reflow_mode: ReflowMode::SemanticLineBreaks,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = ":::{figure} my-figure.svg\n:align: center\n:width: 75%\n:class: only-light\n:::\n";
    let ctx = LintContext::new(content, MarkdownFlavor::MyST, None);

    let fixed = rule.fix(&ctx).unwrap();
    assert_eq!(
        fixed, content,
        "options-only `:::{{figure}}` directive must be preserved verbatim, got:\n{fixed}"
    );
}
// ---------------------------------------------------------------------------
// MD030/MD007-aware list reflow
//
// Reflow rewrites list items with the post-marker spacing configured via MD030
// (`ul-single`/`ul-multi`/`ol-single`/`ol-multi`/`ol-align-column`) and aligns
// continuation lines to the resulting content column, instead of hard-coding a
// single space and a marker-width continuation indent. With default MD030 (a
// single space) the output is unchanged.
// ---------------------------------------------------------------------------

/// Number of leading spaces on a line.
fn leading_spaces(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

/// Spaces between the bullet/number marker and the following content on a list
/// item's first line (e.g. 1 for `- x`, 3 for `-   x`, 2 for `1.  x`).
fn marker_spaces(line: &str) -> usize {
    let after_indent = line.trim_start();
    let marker_end = if after_indent.starts_with(|c: char| c.is_ascii_digit()) {
        after_indent.find('.').map_or(0, |p| p + 1)
    } else {
        1 // single-char bullet
    };
    after_indent[marker_end..].len() - after_indent[marker_end..].trim_start().len()
}

fn reflow_config(line_length: usize) -> MD013Config {
    MD013Config {
        line_length: crate::types::LineLength::from_const(line_length),
        reflow: true,
        ..Default::default()
    }
}

/// Maximum list-nesting depth an actual CommonMark parser sees in `md`: 1 for a
/// flat list, 2 for a list nested inside a list item. Used to assert that reflow
/// preserves list structure rather than flattening a child into a sibling.
fn commonmark_max_list_depth(md: &str) -> usize {
    use pulldown_cmark::{Event, Parser, Tag, TagEnd};
    let (mut depth, mut max) = (0usize, 0usize);
    for event in Parser::new(md) {
        match event {
            Event::Start(Tag::List(_)) => {
                depth += 1;
                max = max.max(depth);
            }
            Event::End(TagEnd::List(_)) => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    max
}

/// Whether a CommonMark parser sees a blockquote nested inside a list item in
/// `md` (rather than as a top-level sibling of the list).
fn commonmark_blockquote_nested_in_list(md: &str) -> bool {
    use pulldown_cmark::{Event, Parser, Tag, TagEnd};
    let mut item_depth = 0usize;
    for event in Parser::new(md) {
        match event {
            Event::Start(Tag::Item) => item_depth += 1,
            Event::End(TagEnd::Item) => item_depth = item_depth.saturating_sub(1),
            Event::Start(Tag::BlockQuote(_)) if item_depth > 0 => return true,
            _ => {}
        }
    }
    false
}

fn normalize_reflow_config(line_length: usize) -> MD013Config {
    MD013Config {
        line_length: crate::types::LineLength::from_const(line_length),
        reflow: true,
        reflow_mode: ReflowMode::Normalize,
        ..Default::default()
    }
}

/// Build an MD030 spacing config from a TOML snippet (kebab keys, e.g.
/// `"ul-multi = 3"`), exercising the same serde path MD013 uses at runtime.
fn md030_spacing(toml_snippet: &str) -> crate::rules::md030_list_marker_space::MD030Config {
    toml::from_str(toml_snippet).expect("valid MD030 config")
}

/// Apply MD030 with `ul-multi = 3` to MD013's output, as `rumdl fmt` does when
/// both rules are enabled.
fn then_md030_ul_multi_3(content: &str) -> String {
    let md030 = crate::rules::md030_list_marker_space::MD030ListMarkerSpace::new(1, 3, 1, 1);
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    md030.fix(&ctx).unwrap()
}

#[test]
fn list_reflow_preserves_html_comments_and_wraps_following_prose() {
    let rule = MD013LineLength::from_config_struct(reflow_config(36));
    let prose = "The brown dog followed the trail to the wide field where it found its favorite toy.";
    for html in [
        "  <!-- note -->\n  <!-- <br/>\n  This comment is long enough to wrap but must stay intact.\n  -->",
        "  <!-- note --> trailing text",
        "  <!-- first --> <!-- next\n  This comment is long enough to wrap but must stay intact.\n  -->",
        "  <!-- first\n  --> <!-- next\n  This comment is long enough to wrap but must stay intact.\n  -->",
        "  <!-- note\n  <div>\n  -->",
        "  <div>\n  <!-- note -->\n  </div>",
    ] {
        let prefix = format!("- Title\n\n{html}\n\n");
        let input = format!("{prefix}  {prose}\n");
        let fixed = rule
            .fix(&LintContext::new(&input, MarkdownFlavor::Standard, None))
            .unwrap();
        let body = fixed
            .strip_prefix(&prefix)
            .unwrap_or_else(|| panic!("HTML changed: {fixed:?}"));
        assert!(body.lines().count() > 1, "{fixed:?}");
        assert!(body.lines().all(|line| line.starts_with("  ") && line.len() <= 36));
        assert_eq!(body.split_whitespace().collect::<Vec<_>>().join(" "), prose);
    }
}

#[test]
fn test_reflow_list_default_spacing_unchanged() {
    // Regression guard: with default MD030 (1 space), a wrapped bullet keeps a
    // single space after the marker and a 2-space continuation indent.
    let rule = MD013LineLength::from_config_struct(reflow_config(40));
    let content = "- This is a fairly long bullet item that needs to wrap onto at least one more line.";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let fixed = rule.fix(&ctx).unwrap();
    let lines: Vec<&str> = fixed.lines().collect();

    assert!(lines.len() > 1, "should wrap: {fixed:?}");
    assert_eq!(marker_spaces(lines[0]), 1, "first line keeps 1 space: {:?}", lines[0]);
    for cont in &lines[1..] {
        if cont.is_empty() {
            continue;
        }
        assert_eq!(
            leading_spaces(cont),
            2,
            "continuation aligns at content column 2: {cont:?}"
        );
    }
    for line in &lines {
        assert!(line.chars().count() <= 40, "line too long: {line:?}");
    }
}

#[test]
fn test_reflow_unordered_respects_md030_ul_multi() {
    // ul-multi = 3: a wrapped (multi-line) bullet gets 3 spaces after the marker
    // and a 4-space continuation indent.
    let mut rule = MD013LineLength::from_config_struct(reflow_config(40));
    rule.list_spacing = md030_spacing("ul-multi = 3");
    let content = "- This is a fairly long bullet item that needs to wrap onto at least one more line.";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let fixed = rule.fix(&ctx).unwrap();
    let lines: Vec<&str> = fixed.lines().collect();

    assert!(lines.len() > 1, "should wrap: {fixed:?}");
    assert_eq!(
        marker_spaces(lines[0]),
        3,
        "first line uses ul-multi spaces: {:?}",
        lines[0]
    );
    for cont in &lines[1..] {
        if cont.is_empty() {
            continue;
        }
        assert_eq!(
            leading_spaces(cont),
            4,
            "continuation aligns at content column 4: {cont:?}"
        );
    }
    for line in &lines {
        assert!(line.chars().count() <= 40, "line too long: {line:?}");
    }
}

#[test]
fn test_reflow_ordered_respects_md030_ol_multi() {
    // ol-multi = 2: a wrapped ordered item gets 2 spaces after `1.` (content at
    // column 4) and a 4-space continuation indent.
    let mut rule = MD013LineLength::from_config_struct(reflow_config(40));
    rule.list_spacing = md030_spacing("ol-multi = 2");
    let content = "1. This is a fairly long numbered item that wraps onto at least one more line here.";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let fixed = rule.fix(&ctx).unwrap();
    let lines: Vec<&str> = fixed.lines().collect();

    assert!(lines.len() > 1, "should wrap: {fixed:?}");
    assert!(
        lines[0].starts_with("1.  "),
        "ordered marker gets 2 spaces: {:?}",
        lines[0]
    );
    assert_eq!(marker_spaces(lines[0]), 2, "exactly 2 spaces: {:?}", lines[0]);
    for cont in &lines[1..] {
        if cont.is_empty() {
            continue;
        }
        assert_eq!(
            leading_spaces(cont),
            4,
            "continuation aligns at content column 4: {cont:?}"
        );
    }
}

#[test]
fn test_reflow_ordered_respects_ol_align_column() {
    // ol-align-column = 4 aligns ordered text to column 4 measured from the marker
    // start, regardless of marker width: `10.` (width 3) gets a single space so
    // content still lands at column 4, with a 4-space continuation indent.
    let mut rule = MD013LineLength::from_config_struct(reflow_config(40));
    rule.list_spacing = md030_spacing("ol-align-column = 4");
    let content = "10. This is a fairly long numbered item that wraps onto at least one more line ok.";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let fixed = rule.fix(&ctx).unwrap();
    let lines: Vec<&str> = fixed.lines().collect();

    assert!(lines.len() > 1, "should wrap: {fixed:?}");
    assert!(
        lines[0].starts_with("10. "),
        "content aligned to column 4: {:?}",
        lines[0]
    );
    assert_eq!(
        marker_spaces(lines[0]),
        1,
        "two-digit marker gets 1 space: {:?}",
        lines[0]
    );
    for cont in &lines[1..] {
        if cont.is_empty() {
            continue;
        }
        assert_eq!(
            leading_spaces(cont),
            4,
            "continuation aligns at content column 4: {cont:?}"
        );
    }
}

#[test]
fn test_reflow_nested_list_aligns_continuation_to_content_column() {
    // Nesting: a nested bullet's continuation lines align to that item's own
    // content column (4), not the outer item's. Default spacing (1 space).
    let rule = MD013LineLength::from_config_struct(reflow_config(40));
    let content = indoc! {"
        - Outer bullet that is itself long enough to wrap across multiple lines for sure here.
          - Nested bullet that is also quite long and must wrap onto another line as well here.
    "};
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let fixed = rule.fix(&ctx).unwrap();
    let lines: Vec<&str> = fixed.lines().collect();

    // Outer marker keeps 1 space at column 0.
    assert!(
        lines[0].starts_with("- ") && marker_spaces(lines[0]) == 1,
        "outer marker: {:?}",
        lines[0]
    );

    // The nested marker line is at indent 2 with a single space after the dash.
    let nested_idx = lines
        .iter()
        .position(|l| l.starts_with("  - "))
        .unwrap_or_else(|| panic!("nested marker not found in:\n{fixed}"));
    assert_eq!(
        marker_spaces(lines[nested_idx]),
        1,
        "nested marker: {:?}",
        lines[nested_idx]
    );

    // The nested item's continuation line aligns to column 4 (its content column).
    let nested_cont = lines[nested_idx + 1];
    assert_eq!(
        leading_spaces(nested_cont),
        4,
        "nested continuation aligns at content column 4: {nested_cont:?}"
    );
    assert!(!nested_cont[4..].starts_with(' '), "no extra indent: {nested_cont:?}");

    for line in &lines {
        assert!(line.chars().count() <= 40, "line too long: {line:?}");
    }
}

#[test]
fn test_reflow_nested_list_respects_md030_ul_multi() {
    // Nesting + ul-multi = 3. The nested bullet owns only its own lines, so MD013
    // re-spaces it; the parent owns the nested bullet, so MD013 leaves the parent's
    // marker alone and MD030 widens it, moving the nested bullet to the parent's
    // new content column (4) with its continuation at column 8.
    let mut rule = MD013LineLength::from_config_struct(reflow_config(44));
    rule.list_spacing = md030_spacing("ul-multi = 3");
    let content = indoc! {"
        - Outer bullet that is itself long enough to wrap across multiple lines for sure here.
          - Nested bullet that is also quite long and must wrap onto another line as well here.
    "};
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let fixed = rule.fix(&ctx).unwrap();

    assert_eq!(
        fixed,
        indoc! {"
            - Outer bullet that is itself long enough to
              wrap across multiple lines for sure here.
              -   Nested bullet that is also quite long
                  and must wrap onto another line as
                  well here.
        "}
    );
    assert_eq!(commonmark_max_list_depth(&fixed), 2, "child stays nested:\n{fixed}");

    let formatted = then_md030_ul_multi_3(&fixed);
    assert_eq!(
        commonmark_max_list_depth(&formatted),
        2,
        "child stays nested:\n{formatted}"
    );
    let lines: Vec<&str> = formatted.lines().collect();
    assert_eq!(marker_spaces(lines[0]), 3, "parent ul-multi: {:?}", lines[0]);
    let nested_idx = lines
        .iter()
        .position(|l| l.trim_start().starts_with('-') && leading_spaces(l) == 4)
        .unwrap_or_else(|| panic!("nested marker not at the parent's content column:\n{formatted}"));
    assert_eq!(
        marker_spaces(lines[nested_idx]),
        3,
        "nested ul-multi: {:?}",
        lines[nested_idx]
    );
    assert_eq!(
        leading_spaces(lines[nested_idx + 1]),
        8,
        "nested continuation:\n{formatted}"
    );
}

#[test]
fn test_reflow_nested_list_not_flattened_under_widened_parent() {
    // Under a non-default MD030 a wrapping parent's marker would widen and push its
    // content column right, past the independently-reflowed nested child, which a
    // CommonMark parser then reads as a sibling. Compares the parsed nesting depth
    // of source vs fixed output so it fails if flattening returns, independent of
    // the exact wrap columns.
    let mut rule = MD013LineLength::from_config_struct(reflow_config(44));
    rule.list_spacing = md030_spacing("ul-multi = 3");
    let content = indoc! {"
        - Outer bullet that is itself long enough to wrap across multiple lines for sure here.
          - Nested bullet that is also quite long and must wrap onto another line as well here.
    "};
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let fixed = rule.fix(&ctx).unwrap();

    assert_eq!(commonmark_max_list_depth(content), 2, "source is nested");
    assert_eq!(
        commonmark_max_list_depth(&fixed),
        2,
        "fixed output must remain nested, not flattened:\n{fixed}"
    );

    // Idempotent: a second fix is a no-op.
    let ctx2 = LintContext::new(&fixed, MarkdownFlavor::Standard, None);
    assert_eq!(rule.fix(&ctx2).unwrap(), fixed, "reflow must be idempotent");
}

#[test]
fn test_reflow_nested_blockquote_not_flattened_under_widened_parent() {
    // Same flattening regression as nested lists, but for a blockquote child (reflowed
    // by the blockquote path). The quote must stay inside the list item rather than
    // detaching into a top-level sibling quote.
    let mut rule = MD013LineLength::from_config_struct(reflow_config(60));
    rule.list_spacing = md030_spacing("ul-multi = 3");
    let content = indoc! {"
        - Outer bullet that is itself long enough to wrap across multiple lines here.
          > quoted child line that is also quite long and should wrap here too.
    "};
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let fixed = rule.fix(&ctx).unwrap();

    assert!(
        commonmark_blockquote_nested_in_list(content),
        "source quote is nested inside the list item"
    );
    assert!(
        commonmark_blockquote_nested_in_list(&fixed),
        "fixed quote must stay nested in the list item, not flatten to a sibling:\n{fixed}"
    );

    let ctx2 = LintContext::new(&fixed, MarkdownFlavor::Standard, None);
    assert_eq!(rule.fix(&ctx2).unwrap(), fixed, "reflow must be idempotent");
}

#[test]
fn test_reflow_list_reads_md030_from_global_config() {
    // End-to-end: MD013 reads MD030's ul-multi from the global config in from_config.
    use crate::config::{Config, RuleConfig};

    let mut config = Config::default();
    let parsed: toml::Table = toml::from_str(indoc! {"
        [MD013]
        reflow = true
        line-length = 40

        [MD030]
        ul-multi = 3
    "})
    .expect("valid TOML");
    for (key, value) in parsed {
        let mut values = std::collections::BTreeMap::new();
        if let toml::Value::Table(table) = value {
            for (k, v) in table {
                values.insert(k, v);
            }
        }
        config.rules.insert(key, RuleConfig { severity: None, values });
    }

    let rule = MD013LineLength::from_config(&config);
    let content = "- This is a fairly long bullet item that needs to wrap onto at least one more line.";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let fixed = rule.fix(&ctx).unwrap();
    let first = fixed.lines().next().unwrap();
    assert_eq!(marker_spaces(first), 3, "ul-multi read from global config: {first:?}");
}

#[test]
fn test_reflow_blockquote_list_respects_md030_ul_multi() {
    // A list item nested in a blockquote also picks up MD030 spacing: with
    // ul-multi = 3 the marker gets 3 spaces and continuation lines align under the
    // content column (4) after the blockquote prefix.
    let mut rule = MD013LineLength::from_config_struct(reflow_config(50));
    rule.list_spacing = md030_spacing("ul-multi = 3");
    let content = "> - This is a fairly long bullet inside a blockquote that needs to wrap onto another line.";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let fixed = rule.fix(&ctx).unwrap();
    let lines: Vec<&str> = fixed.lines().collect();

    assert!(lines.len() > 1, "should wrap: {fixed:?}");
    assert!(
        lines[0].starts_with("> -   ") && !lines[0].starts_with("> -    "),
        "blockquote marker gets 3 spaces: {:?}",
        lines[0]
    );
    for cont in &lines[1..] {
        if cont.trim().is_empty() {
            continue;
        }
        let after_bq = cont
            .strip_prefix("> ")
            .unwrap_or_else(|| panic!("missing blockquote prefix: {cont:?}"));
        assert_eq!(
            leading_spaces(after_bq),
            4,
            "continuation aligns at content column 4: {cont:?}"
        );
    }
    for line in &lines {
        assert!(line.chars().count() <= 50, "line too long: {line:?}");
    }
}

#[test]
fn test_reflow_normalize_collapsed_bullet_uses_single_spacing() {
    // Regression: in normalize mode a plain two-line bullet collapses to a single
    // physical line under a large line length. The emitted item is then single-line,
    // so it must use MD030's `ul-single` (1), not `ul-multi` (3) — otherwise MD013
    // produces output that MD030 immediately rewrites (a self-disagreement that the
    // full formatter only papers over). The multi-line decision must follow the
    // rewritten shape, not the collapsible multi-line source.
    let mut rule = MD013LineLength::from_config_struct(normalize_reflow_config(200));
    rule.list_spacing = md030_spacing("ul-single = 1\nul-multi = 3");
    let content = indoc! {"
        - first
          second
    "};
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let fixed = rule.fix(&ctx).unwrap();
    let lines: Vec<&str> = fixed.lines().collect();

    assert_eq!(lines.len(), 1, "two-line bullet should collapse to one line: {fixed:?}");
    assert_eq!(
        lines[0], "- first second",
        "collapsed bullet uses single-line spacing: {:?}",
        lines[0]
    );
    assert_eq!(marker_spaces(lines[0]), 1, "single space after marker: {:?}", lines[0]);
}

#[test]
fn test_reflow_item_owning_a_nested_list_keeps_its_source_marker() {
    // The nested list is reflowed on its own, so re-spacing the parent's marker
    // would move the parent's content column out from under it. The parent keeps
    // its source spacing and MD030 re-spaces it, moving the nested list along.
    let mut rule = MD013LineLength::from_config_struct(normalize_reflow_config(200));
    rule.list_spacing = md030_spacing("ul-single = 1\nul-multi = 3");
    let content = indoc! {"
        - first
          second
          - nested
    "};
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let fixed = rule.fix(&ctx).unwrap();

    assert_eq!(fixed, "- first second\n  - nested\n");
    assert_eq!(then_md030_ul_multi_3(&fixed), "-   first second\n    - nested\n");
}

#[test]
fn test_reflow_normalize_blockquote_collapsed_bullet_uses_single_spacing() {
    // The blockquote-nested list reflow shares the same rewritten-shape rule: a
    // two-line prose bullet that collapses under a large line length uses single-line
    // spacing rather than the multi-line value implied by its multi-line source.
    let mut rule = MD013LineLength::from_config_struct(normalize_reflow_config(200));
    rule.list_spacing = md030_spacing("ul-single = 1\nul-multi = 3");
    let content = indoc! {"
        > - first
        >   second
    "};
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let fixed = rule.fix(&ctx).unwrap();
    let lines: Vec<&str> = fixed.lines().collect();

    assert_eq!(
        lines.len(),
        1,
        "blockquote bullet should collapse to one line: {fixed:?}"
    );
    assert_eq!(
        lines[0], "> - first second",
        "collapsed blockquote bullet uses single-line spacing: {:?}",
        lines[0]
    );
}

#[test]
fn test_md013_reflow_standalone_link_boundary() {
    let long_url = "a".repeat(100);
    // Two short lines that will be merged by reflow, plus the standalone link.
    let content = format!("Line one.\nLine two.\n[link]({long_url})\n");

    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(30),
        reflow: true,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);
    let ctx = LintContext::new(&content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    assert!(
        result.is_empty(),
        "Expected no warnings for standalone link in reflow, got: {result:?}"
    );
}

#[test]
fn test_md013_reflow_standalone_link_boundary_in_blockquote() {
    // A standalone link between two wrapping blockquote prose lines must stay on
    // its own line, not be absorbed into the following paragraph during reflow
    // (mirroring the top-level standalone-link boundary).
    let content = "> This first quoted sentence is quite long and definitely needs to wrap somewhere.\n> [link](https://example.com/x)\n> And this trailing quoted sentence is also long enough that it must wrap as well.\n";

    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(40),
        reflow: true,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let fixed = rule.fix(&ctx).unwrap();

    assert!(
        fixed.lines().any(|l| l.trim() == "> [link](https://example.com/x)"),
        "standalone link must remain on its own blockquote line, got:\n{fixed}"
    );
    assert!(
        !fixed.contains("[link](https://example.com/x) And"),
        "standalone link must not be absorbed into the following paragraph, got:\n{fixed}"
    );

    // The reflow must be idempotent.
    let ctx2 = LintContext::new(&fixed, MarkdownFlavor::Standard, None);
    let twice = rule.fix(&ctx2).unwrap();
    assert_eq!(fixed, twice, "blockquote standalone-link reflow must be idempotent");
}

#[test]
fn test_md013_reflow_blockquote_inline_link_not_boundary() {
    // An inline link inside blockquote prose is NOT a standalone link, so it must
    // not act as a paragraph boundary: a long blockquote line with an inline link
    // is still flagged for reflow (the boundary change must not over-reach).
    let content = "> See [the docs](https://example.com/page) for the full configuration reference right here.\n";

    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(40),
        reflow: true,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    assert!(
        !result.is_empty(),
        "blockquote line with an inline link should still be flagged for reflow"
    );
}

#[test]
fn test_md013_standalone_link_with_trailing_punctuation() {
    let long_url = "https://www.example.com/some/very/long/path/that/exceeds/forty/characters";

    let cases = vec![
        format!("[a b c d e f g h i j k l m n o p]({long_url}),\n"),
        format!("(something\n[a b c d e f g h i j k l m n o p]({long_url}))\n"),
        format!("[something\n[a b c d e f g h i j k l m n o p]({long_url})]\n"),
        format!("([a b c d e f g h i j k l m n o p]({long_url}))\n"),
        format!("[[a b c d e f g h i j k l m n o p]({long_url})]\n"),
        format!("[a b c d e f g h i j k l m n o p]({long_url})]\n"),
        format!("([a b c d e f g h i j k l m n o p]({long_url})\n"),
        // Reverse cases (unbalanced leading wrappers)
        format!("([a b c d e f g h i j k l m n o p]({long_url})\nsomething)\n"),
        format!("[[a b c d e f g h i j k l m n o p]({long_url})\nsomething]\n"),
        format!("{{[a b c d e f g h i j k l m n o p]({long_url})\nsomething}}\n"),
        format!("\"[a b c d e f g h i j k l m n o p]({long_url})\nsomething\"\n"),
    ];

    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(30),
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    for content in cases {
        let ctx = LintContext::new(&content, MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "should exempt standalone link in content: {content:?}, got {result:?}"
        );
    }
}

#[test]
fn test_md013_reflow_consecutive_long_lines() {
    // Two consecutive long lines in a paragraph.
    // Limit is 30.
    let content = indoc::indoc! {"
        This is line one which is very long.
        This is line two which is also very long.
    "};

    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(30),
        reflow: true,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    // We expect 2 warnings, and BOTH should have a fix.
    assert_eq!(result.len(), 2, "Expected 2 warnings, got: {result:?}");
    assert!(result[0].fix.is_some(), "First warning should have a fix");
    assert!(result[1].fix.is_some(), "Second warning should have a fix");
}

#[test]
fn test_text_reflow_preserves_nested_code_blocks_in_lists() {
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(40),
        reflow: true,
        ..Default::default()
    };
    let mut rule = MD013LineLength::from_config_struct(config);
    rule.list_spacing = MD030Config {
        ul_single: crate::types::PositiveUsize::from_const(3),
        ul_multi: crate::types::PositiveUsize::from_const(3),
        ..Default::default()
    };

    let content = indoc! {"
        -   This is a very long list item text that will definitely exceed the forty character limit and force a reflow.

            ```
            code block line 1
            code block line 2
            ```
    "};

    let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
    let fixed = rule.fix(&ctx).unwrap();

    let expected = indoc! {"
        -   This is a very long list item text
            that will definitely exceed the
            forty character limit and force a
            reflow.

            ```
            code block line 1
            code block line 2
            ```
    "};

    assert_eq!(fixed, expected);
}

#[test]
fn test_md013_link_with_nested_code_span_exemption() {
    let url = "/proposals/p004682-the-core-array-type-for-direct-storage-immutably-sized-buffers.md#t-n-builtin-syntax";
    let content_simple = format!("-   [T; N builtin syntax]({url})\n");
    let content_nested_brackets = format!("-   [[T; N] builtin syntax]({url})\n");
    let content_nested_code = format!("-   [`T; N` builtin syntax]({url})\n");
    let content_nested_code_brackets = format!("-   [`[T; N]` builtin syntax]({url})\n");

    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(80),
        stern: true,
        ignore_link_urls: false,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    // 1. Simple link should be exempt
    let ctx_simple = LintContext::new(&content_simple, MarkdownFlavor::Standard, None);
    let result_simple = rule.check(&ctx_simple).unwrap();
    assert!(
        result_simple.is_empty(),
        "Simple link should be exempt, got: {result_simple:?}"
    );

    // 2. Link with nested brackets (no backticks)
    let ctx_nested_brackets = LintContext::new(&content_nested_brackets, MarkdownFlavor::Standard, None);
    let result_nested_brackets = rule.check(&ctx_nested_brackets).unwrap();
    assert!(
        result_nested_brackets.is_empty(),
        "Link with nested brackets should be exempt"
    );

    // 3. Link with nested code (no brackets)
    let ctx_nested_code = LintContext::new(&content_nested_code, MarkdownFlavor::Standard, None);
    let result_nested_code = rule.check(&ctx_nested_code).unwrap();
    assert!(result_nested_code.is_empty(), "Link with nested code should be exempt");

    // 4. Link with nested code and brackets (the bug)
    let ctx_nested_code_brackets = LintContext::new(&content_nested_code_brackets, MarkdownFlavor::Standard, None);
    let result_nested_code_brackets = rule.check(&ctx_nested_code_brackets).unwrap();
    assert!(
        result_nested_code_brackets.is_empty(),
        "Link with nested code and brackets should be exempt"
    );
}

#[test]
fn test_md013_link_followed_by_parenthetical_is_not_exempt() {
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(80),
        stern: true,
        ignore_link_urls: false,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    // A complete link or image followed by a parenthesized aside is prose. The line can be
    // wrapped, so the standalone exemption must not cover it.
    let reported = [
        "- [ripgrep](https://github.com/BurntSushi/ripgrep) (a line-oriented search tool that recursively searches)\n",
        "[the docs](https://example.com/d) (updated for 2026, including the new configuration guide)\n",
        "[NOTE] (this applies only when the feature flag is enabled and the server runs in cluster mode)\n",
        "![screenshot](img/s.png) (captured on a retina display at 2x scaling with the sidebar hidden)\n",
        "[the docs](https://example.com/d)(a parenthetical stuck right onto the end of the link here)\n",
    ];
    for content in reported {
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert_eq!(result.len(), 1, "line should be reported: {content:?}");
    }

    // A destination that genuinely holds a space still exempts the line.
    let exempt = [
        "![Placeholder Screenshot Here](images/1_<release number>/screenshot-main-window.png)\n",
        "* [Front Matter Defaults]({{ '/assets/img/very-long-image-name.png' | relative_url }})\n",
    ];
    for content in exempt {
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(result.is_empty(), "line should stay exempt: {content:?}");
    }
}

/// MD013 skips a line that looks like a table row, and under Obsidian a paragraph
/// whose only pipe sits in a wikilink alias is prose. Reading that test in the GFM
/// flavor left such a paragraph unwrapped for good.
#[test]
fn test_reflow_wraps_a_paragraph_holding_an_obsidian_wikilink() {
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(80),
        reflow: true,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = indoc! {"
        She saw [[White Rabbit|the Rabbit]] run past her and went straight down the rabbit hole after him without a second thought.
    "};
    let expected = indoc! {"
        She saw [[White Rabbit|the Rabbit]] run past her and went straight down the
        rabbit hole after him without a second thought.
    "};

    let ctx = LintContext::new(content, MarkdownFlavor::Obsidian, None);
    assert_eq!(
        rule.fix(&ctx).unwrap(),
        expected,
        "the paragraph should wrap under Obsidian"
    );

    // Under Standard the pipe is a cell delimiter, so the line really does read as
    // a table row and MD013 leaves it alone.
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    assert_eq!(
        rule.fix(&ctx).unwrap(),
        content,
        "the line is a table row under Standard and must not be rewrapped"
    );

    // Positive control: the same paragraph without a wikilink wraps in both flavors,
    // so a fix that simply stopped running would fail here.
    let plain = indoc! {"
        She saw the White Rabbit run past her and went straight down the rabbit hole after him without a second thought.
    "};
    for flavor in [MarkdownFlavor::Obsidian, MarkdownFlavor::Standard] {
        let ctx = LintContext::new(plain, flavor, None);
        assert_ne!(
            rule.fix(&ctx).unwrap(),
            plain,
            "plain prose should wrap under {flavor:?}"
        );
    }
}

/// A blockquoted paragraph reaches a different call site in MD013's structural
/// detection, so it needs its own guard.
#[test]
fn test_reflow_wraps_a_blockquoted_paragraph_holding_an_obsidian_wikilink() {
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(80),
        reflow: true,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    let content = indoc! {"
        > She saw [[White Rabbit|the Rabbit]] run past her and went straight down the rabbit hole after him.
    "};

    let ctx = LintContext::new(content, MarkdownFlavor::Obsidian, None);
    let fixed = rule.fix(&ctx).unwrap();
    assert_ne!(fixed, content, "the quoted paragraph should wrap under Obsidian");
    for line in fixed.lines() {
        assert!(line.starts_with("> "), "the blockquote prefix must survive: {fixed:?}");
        assert!(line.chars().count() <= 80, "line still too long: {line:?}");
    }
    assert!(
        fixed.contains("[[White Rabbit|the Rabbit]]"),
        "the wikilink must survive: {fixed:?}"
    );
}

#[test]
fn test_mdg_reports_long_step_without_reflowing_it() {
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(50),
        strict: true,
        reflow: true,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);
    let content = "* Given a customer with a completed order and an active account requests a detailed receipt\n";

    let standard_ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let standard_warnings = rule.check(&standard_ctx).unwrap();
    assert!(standard_warnings.iter().any(|warning| warning.fix.is_some()));
    assert_ne!(rule.fix(&standard_ctx).unwrap(), content);

    let mdg_ctx = LintContext::new(content, MarkdownFlavor::MDG, None);
    let mdg_warnings = rule.check(&mdg_ctx).unwrap();
    assert!(!mdg_warnings.is_empty(), "the long MDG step should still be reported");
    assert!(
        mdg_warnings.iter().all(|warning| warning.fix.is_none()),
        "MDG step warnings must not offer destructive reflow: {mdg_warnings:?}"
    );
    let fixed = rule.fix(&mdg_ctx).unwrap();
    assert_eq!(fixed, content);

    let fixed_ctx = LintContext::new(&fixed, MarkdownFlavor::MDG, None);
    assert_eq!(rule.fix(&fixed_ctx).unwrap(), fixed, "MDG fix should be idempotent");
}

#[test]
fn test_mdg_preserves_all_unordered_step_markers() {
    let config = MD013Config {
        line_length: crate::types::LineLength::from_const(50),
        strict: true,
        reflow: true,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);

    for marker in ['*', '-', '+'] {
        let content = format!(
            "{marker} Given a customer with a completed order and an active account requests a detailed receipt\n"
        );
        let ctx = LintContext::new(&content, MarkdownFlavor::MDG, None);

        let warnings = rule.check(&ctx).unwrap();
        assert!(!warnings.is_empty(), "long {marker}-marker step should be reported");
        assert!(warnings.iter().all(|warning| warning.fix.is_none()));
        assert_eq!(rule.fix(&ctx).unwrap(), content);
    }
}

#[test]
fn test_md013_require_sentence_capital_false_reaches_the_check() {
    // `require-sentence-capital = false` decides where a sentence ends, so the
    // check has to read it as well as the fix: a rule that reads it only in the
    // fix never raises the warning the fix runs on. Leaving it at the default is
    // the control on every row, where the same text is one sentence.
    let content = "This lives in x for now. rumdl reads it.\n";
    let expected_fix = "This lives in x for now.\nrumdl reads it.\n";

    for (mode, fragment) in [
        (ReflowMode::SentencePerLine, "Line contains 2 sentences"),
        (ReflowMode::SemanticLineBreaks, "semantic line breaks (2 sentences)"),
    ] {
        // 0 is unlimited and 80 leaves the line well inside the limit, so no row
        // can be carried by a width violation.
        for line_length in [0, 80] {
            let config = |require_sentence_capital| MD013Config {
                line_length: crate::types::LineLength::new(line_length),
                reflow: true,
                reflow_mode: mode,
                require_sentence_capital,
                ..Default::default()
            };
            let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);

            let relaxed = MD013LineLength::from_config_struct(config(false));
            let warnings = relaxed.check(&ctx).unwrap();
            assert_eq!(
                warnings.len(),
                1,
                "{mode:?} at line-length {line_length}: expected one warning, got {warnings:?}"
            );
            assert!(
                warnings[0].message.contains(fragment),
                "{mode:?} at line-length {line_length}: message was {:?}",
                warnings[0].message
            );
            assert_eq!(
                relaxed.fix(&ctx).unwrap(),
                expected_fix,
                "{mode:?} at line-length {line_length}"
            );

            let strict = MD013LineLength::from_config_struct(config(true));
            assert!(
                strict.check(&ctx).unwrap().is_empty(),
                "{mode:?} at line-length {line_length}: a capital is required, so this is one sentence"
            );
            assert_eq!(
                strict.fix(&ctx).unwrap(),
                content,
                "{mode:?} at line-length {line_length}: one sentence, so the fix is a no-op"
            );
        }
    }
}

/// The paragraph-collection paths a standalone link or image line can end, each
/// reached through its own code: top level, blockquote and list item.
///
/// `joined` is what the one-sentence-per-line modes must produce, where the link
/// line is a fragment of the sentence above it. `packed` is the corresponding
/// sentence-pack output. `wrapped_at_30` is what the width-driven default must
/// produce at a width the prose exceeds: the prose rewraps and the link line
/// stays exactly where the author put it.
const LINK_LINE_CONTINUES_A_SENTENCE: [(&str, &str, &str, &str, &str); 5] = [
    (
        "inline link",
        "A repository to train policies on\n[Craftax](https://example.com).\n",
        "A repository to train policies on [Craftax](https://example.com).\n",
        "A repository to train policies on [Craftax](https://example.com).\n",
        "A repository to train policies\non\n[Craftax](https://example.com).\n",
    ),
    (
        "image",
        "A repository to train policies on\n![Craftax](https://example.com/i.png).\n",
        "A repository to train policies on ![Craftax](https://example.com/i.png).\n",
        "A repository to train policies on ![Craftax](https://example.com/i.png).\n",
        "A repository to train policies\non\n![Craftax](https://example.com/i.png).\n",
    ),
    (
        "reference link",
        "A repository to train policies on\n[Craftax][c].\n\n[c]: https://example.com\n",
        "A repository to train policies on [Craftax][c].\n\n[c]: https://example.com\n",
        "A repository to train policies on [Craftax][c].\n\n[c]: https://example.com\n",
        "A repository to train policies\non\n[Craftax][c].\n\n[c]: https://example.com\n",
    ),
    (
        "blockquote",
        "> A repository to train policies on\n> [Craftax](https://example.com).\n",
        "> A repository to train policies on [Craftax](https://example.com).\n",
        "> A repository to train policies on [Craftax](https://example.com).\n",
        "> A repository to train\n> policies on\n> [Craftax](https://example.com).\n",
    ),
    // The list item needs a second sentence for the sentence modes to have work
    // to do: its reflow trigger counts the sentences of the joined body, and a
    // single sentence spread over several lines does not move it (a separate
    // gap from this one, which the top-level paragraph path does not share).
    // With the link line excluded the body reads as one sentence, so this row
    // only reports once the line counts as content.
    (
        "list item",
        "- Train policies on\n  [Craftax](https://example.com).\n  It is fast.\n",
        "- Train policies on [Craftax](https://example.com).\n  It is fast.\n",
        "- Train policies on [Craftax](https://example.com). It is fast.\n",
        "- Train policies on\n  [Craftax](https://example.com).\n  It is fast.\n",
    ),
];

#[test]
fn test_md013_sentence_modes_join_a_sentence_wrapped_onto_a_link_line() {
    // A line holding nothing but a link is exempt from the width check, because a
    // link cannot be shortened, and in the width-driven modes that exemption also
    // ends the paragraph so the line is left where the author put it. The
    // sentence-driven modes shape a paragraph by its sentences instead, so there
    // the link line is a fragment of the sentence above it and belongs on that
    // sentence's line.
    for (label, content, joined, packed, _wrapped_at_30) in LINK_LINE_CONTINUES_A_SENTENCE {
        for (mode, expected) in [
            (ReflowMode::SentencePerLine, joined),
            (ReflowMode::SentencePack, packed),
            (ReflowMode::SemanticLineBreaks, joined),
        ] {
            // 0 is unlimited and the joined line fits inside 80, so neither row
            // can be carried by a width violation.
            for line_length in [0, 80] {
                let config = MD013Config {
                    line_length: crate::types::LineLength::new(line_length),
                    reflow: true,
                    reflow_mode: mode,
                    ..Default::default()
                };
                let rule = MD013LineLength::from_config_struct(config);
                let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);

                assert!(
                    !rule.check(&ctx).unwrap().is_empty(),
                    "{label} in {mode:?} at line-length {line_length}: the sentence spans two lines and must be reported"
                );
                assert_eq!(
                    rule.fix(&ctx).unwrap(),
                    expected,
                    "{label} in {mode:?} at line-length {line_length}"
                );
            }
        }
    }
}

#[test]
fn test_md013_standalone_link_line_is_left_alone_where_it_should_be() {
    // Control for both halves of the boundary the test above narrows.

    // A link that is its own paragraph is not a fragment of anything, so no mode
    // touches it. This is the case the exemption was written for.
    let own_paragraph = "Intro sentence.\n\n[Craftax](https://example.com)\n\nAnother sentence.\n";
    for mode in [
        ReflowMode::Default,
        ReflowMode::Normalize,
        ReflowMode::SentencePerLine,
        ReflowMode::SentencePack,
        ReflowMode::SemanticLineBreaks,
    ] {
        let config = MD013Config {
            line_length: crate::types::LineLength::new(80),
            reflow: true,
            reflow_mode: mode,
            ..Default::default()
        };
        let rule = MD013LineLength::from_config_struct(config);
        let ctx = LintContext::new(own_paragraph, MarkdownFlavor::Standard, None);
        assert_eq!(
            rule.fix(&ctx).unwrap(),
            own_paragraph,
            "{mode:?}: a link that is its own paragraph must stay one"
        );
    }

    // In the width-driven default the link line still ends the paragraph above
    // it. The width is one the prose exceeds, so every row that can reflow does,
    // and the expected output pins where the rewrapped prose stops.
    for (label, content, _joined, _packed, wrapped_at_30) in LINK_LINE_CONTINUES_A_SENTENCE {
        let config = MD013Config {
            line_length: crate::types::LineLength::new(30),
            reflow: true,
            ..Default::default()
        };
        let rule = MD013LineLength::from_config_struct(config);
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        assert_eq!(
            rule.fix(&ctx).unwrap(),
            wrapped_at_30,
            "{label} in Default mode: the link line must keep its own line"
        );
    }
}

/// MD013 with one sentence per line and no line-length limit, which is the
/// configuration the CJK sentence cases below are reported under.
fn sentence_per_line_rule() -> MD013LineLength {
    MD013LineLength::from_config_struct(MD013Config {
        line_length: crate::types::LineLength::new(0),
        reflow: true,
        reflow_mode: ReflowMode::SentencePerLine,
        ..Default::default()
    })
}

#[test]
fn sentence_reflow_preserves_common_reference_abbreviations_and_titles() {
    let rule = sentence_per_line_rule();
    for input in [
        "The tool fails for approx. 6.5% of the inputs.\n",
        "All services, incl. Kafka consumers, read this file.\n",
        "See the setup guide, esp. Docker and the dev container.\n",
        "Compare the old format (cf. Table 2) with the new one.\n",
        "The solution is in eq. 4 on p. 12, derived on pp. 8–11.\n",
        "Col. Smith and Lt. Jones signed the report.\n",
        "Capt. Smith, Gov. Jones, Sgt. Brown and Rev. Green arrived.\n",
        "The alternatives, viz. Alpha and Beta, date from ca. 1950.\n",
    ] {
        let ctx = LintContext::new(input, MarkdownFlavor::Standard, None);
        assert!(rule.check(&ctx).unwrap().is_empty(), "{input:?}");
        assert_eq!(rule.fix(&ctx).unwrap(), input);
    }
}

#[test]
fn numbered_abbreviations_require_a_following_number() {
    let rule = sentence_per_line_rule();
    for (input, expected) in [
        (
            "We are based in Sacramento, CA. We ship worldwide.\n",
            "We are based in Sacramento, CA.\nWe ship worldwide.\n",
        ),
        (
            "We compare the value to p. We then retry.\n",
            "We compare the value to p.\nWe then retry.\n",
        ),
        ("The font is 12 pt. We kept it.\n", "The font is 12 pt.\nWe kept it.\n"),
        ("Read pt. 4 next.\n", "Read pt. 4 next.\n"),
        ("See p.\n12 for details.\n", "See p. 12 for details.\n"),
    ] {
        let ctx = LintContext::new(input, MarkdownFlavor::Standard, None);
        assert_eq!(rule.fix(&ctx).unwrap(), expected, "{input:?}");
    }
}

/// The same configuration with `require_sentence_capital` off, under which a
/// sentence may open with any character.
fn relaxed_sentence_per_line_rule() -> MD013LineLength {
    MD013LineLength::from_config_struct(MD013Config {
        line_length: crate::types::LineLength::new(0),
        reflow: true,
        reflow_mode: ReflowMode::SentencePerLine,
        require_sentence_capital: false,
        ..Default::default()
    })
}

/// The sentence-per-line rule with `cjk-soft-break = "join"`, under which a line
/// break between two CJK characters renders as nothing.
fn joined_sentence_per_line_rule() -> MD013LineLength {
    MD013LineLength::from_config_struct(MD013Config {
        line_length: crate::types::LineLength::new(0),
        reflow: true,
        reflow_mode: ReflowMode::SentencePerLine,
        cjk_soft_break: CjkSoftBreak::Join,
        ..Default::default()
    })
}

/// Format `content` the way `rumdl fmt` does under `rule`.
fn fix_under(rule: &MD013LineLength, content: &str) -> String {
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    rule.fix(&ctx).unwrap()
}

/// The MD013 messages `rumdl check` prints for `content` under `rule`.
fn messages_under(rule: &MD013LineLength, content: &str) -> Vec<String> {
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    rule.check(&ctx).unwrap().into_iter().map(|w| w.message).collect()
}

/// The MD013 messages `rumdl check` prints for `content` under it.
fn sentence_per_line_messages(content: &str) -> Vec<String> {
    messages_under(&sentence_per_line_rule(), content)
}

/// The message `check` prints for a line holding `n` sentences.
fn sentence_message(n: usize) -> String {
    format!("Line contains {n} sentences (one sentence per line required)")
}

/// Rewrite `content` and assert the result renders to the same HTML, then
/// return it.
///
/// Moving a line break is a layout change, so the rendering is the invariant
/// every case below holds: what the reflow produces has to mean what the author
/// wrote. Each run of ASCII whitespace in both renderings reads as one space,
/// because a browser shows a soft line break the way it shows a space. Under
/// `cjk-soft-break = "join"` a run holding a line break between two characters
/// that join reads as nothing, as a CJK-aware renderer shows it. The parse
/// reads wider than the one `text_reflow` consults, since it enables definition
/// lists as well, so a rewrite that changes what a reader's parser sees is
/// caught even where the reflow's own parse says nothing.
///
/// Strikethrough and definition lists are enabled because the reflow reads both
/// as markup. Plain CommonMark renders a definition-list marker as text, which
/// hides a marker the rewrite moved or absorbed.
fn sentence_per_line_fix_preserving_rendering(content: &str) -> String {
    fix_preserving_rendering_under(&sentence_per_line_rule(), content)
}

/// [`sentence_per_line_fix_preserving_rendering`] under `rule`.
fn fix_preserving_rendering_under(rule: &MD013LineLength, content: &str) -> String {
    let render = |text: &str| {
        let mut options = pulldown_cmark::Options::empty();
        options.insert(pulldown_cmark::Options::ENABLE_STRIKETHROUGH);
        options.insert(pulldown_cmark::Options::ENABLE_DEFINITION_LIST);
        let mut html = String::new();
        pulldown_cmark::html::push_html(&mut html, pulldown_cmark::Parser::new_ext(text, options));
        let chars: Vec<char> = html.chars().collect();
        let mut shown = String::with_capacity(html.len());
        let mut i = 0;
        while i < chars.len() {
            if !chars[i].is_ascii_whitespace() {
                shown.push(chars[i]);
                i += 1;
                continue;
            }
            let start = i;
            while i < chars.len() && chars[i].is_ascii_whitespace() {
                i += 1;
            }
            let joined = rule.config.cjk_soft_break == CjkSoftBreak::Join
                && chars[start..i].contains(&'\n')
                && start > 0
                && i < chars.len()
                && crate::utils::unicode::joins_cjk_soft_break(chars[start - 1])
                && crate::utils::unicode::joins_cjk_soft_break(chars[i]);
            if !joined {
                shown.push(' ');
            }
        }
        shown
    };
    let fixed = fix_under(rule, content);
    assert_eq!(
        render(content),
        render(&fixed),
        "rendering changed for input: {content:?}"
    );
    fixed
}

/// A bracket closing a CJK sentence belongs to the sentence it ends, so the
/// break lands after it. The ASCII rows pin that the ASCII branch is untouched:
/// it still needs a space after the terminator, so `(Done.)` ends nothing.
#[test]
fn cjk_sentence_keeps_its_closing_bracket() {
    let cases = [
        ("（已经完成。） Next sentence.", "（已经完成。）\nNext sentence."),
        ("(已经完成。) Next sentence.", "(已经完成。)\nNext sentence."),
        ("（“已经完成。”） Next sentence.", "（“已经完成。”）\nNext sentence."),
        ("「已经完成。」 Next sentence.", "「已经完成。」\nNext sentence."),
        ("【已经完成。】 继续执行。", "【已经完成。】\n继续执行。"),
        ("[已经完成。] Next sentence.", "[已经完成。]\nNext sentence."),
        ("（已经完成。） 后句开始。", "（已经完成。）\n后句开始。"),
        // The halfwidth corner bracket and the two vertical presentation forms
        // enclose an aside the same way their fullwidth spellings do.
        (
            "\u{FF62}已经完成。\u{FF63} Next sentence.",
            "\u{FF62}已经完成。\u{FF63}\nNext sentence.",
        ),
        (
            "\u{FE41}已经完成。\u{FE42} Next sentence.",
            "\u{FE41}已经完成。\u{FE42}\nNext sentence.",
        ),
        (
            "\u{FE43}已经完成。\u{FE44} Next sentence.",
            "\u{FE43}已经完成。\u{FE44}\nNext sentence.",
        ),
        // A remainder holding nothing but the closer is not a sentence.
        ("（已经完成。）", "（已经完成。）"),
        // Correct already: a closing quote is consumed the same way.
        ("“已经完成。” Next sentence.", "“已经完成。”\nNext sentence."),
        ("(Done.) Next sentence.", "(Done.) Next sentence."),
        // Two source lines: the part builder ends the first one on its closer,
        // and neither line is joined into the other.
        ("（已经完成。）\n后句开始。", "（已经完成。）\n后句开始。"),
    ];

    for (input, expected) in cases {
        assert_eq!(
            sentence_per_line_fix_preserving_rendering(input),
            expected,
            "input: {input}"
        );
    }

    // With no space after the closer the break is written into the text, which
    // keeps the rendering only where `cjk-soft-break = "join"` drops it.
    let joined = joined_sentence_per_line_rule();
    for (input, expected) in [
        ("【已经完成。】继续执行。", "【已经完成。】\n继续执行。"),
        ("（已经完成。）后句开始。", "（已经完成。）\n后句开始。"),
    ] {
        assert_eq!(
            fix_preserving_rendering_under(&joined, input),
            expected,
            "input: {input}"
        );
    }
}

/// `check` counts the same sentences the rewrite produces, so a closer does not
/// open a sentence of its own. Every one-line input above is counted here.
#[test]
fn cjk_closing_bracket_does_not_open_a_sentence() {
    let cases = [
        ("（已经完成。） Next sentence.", 2),
        ("(已经完成。) Next sentence.", 2),
        ("（“已经完成。”） Next sentence.", 2),
        ("「已经完成。」 Next sentence.", 2),
        ("【已经完成。】 继续执行。", 2),
        ("[已经完成。] Next sentence.", 2),
        ("（已经完成。） 后句开始。", 2),
        ("\u{FF62}已经完成。\u{FF63} Next sentence.", 2),
        ("\u{FE41}已经完成。\u{FE42} Next sentence.", 2),
        ("\u{FE43}已经完成。\u{FE44} Next sentence.", 2),
        ("“已经完成。” Next sentence.", 2),
        // One sentence each, so nothing is reported.
        ("（已经完成。）", 1),
        ("(Done.) Next sentence.", 1),
    ];

    for (input, sentences) in cases {
        let expected = if sentences > 1 {
            vec![sentence_message(sentences)]
        } else {
            Vec::new()
        };
        assert_eq!(sentence_per_line_messages(input), expected, "input: {input}");
    }

    let joined = joined_sentence_per_line_rule();
    for input in ["【已经完成。】继续执行。", "（已经完成。）后句开始。"] {
        assert_eq!(
            messages_under(&joined, input),
            vec![sentence_message(2)],
            "input: {input}"
        );
    }
}

/// A colon alone on a line is a definition-list marker, so the text that
/// trails the closer stays on the line it came from, byte for byte. The closer
/// still travels with the sentence it ends.
///
/// A CJK sentence runs into the next one with no whitespace between them, so a
/// break here is written into the text rather than over a space. Folding the
/// marker back would write a space the author never typed, which leaves
/// refusing the break as the only way back to the source.
#[test]
fn a_sentence_boundary_leaves_no_definition_list_marker_alone() {
    for input in [
        "- 使用例を見られます (ヒント: この方法です！):",
        "右寄せ文字列を意味する。):",
    ] {
        assert_eq!(
            sentence_per_line_fix_preserving_rendering(input),
            input,
            "input: {input}"
        );
    }
}

/// A colon alone on a line the author wrote is a definition-list marker with an
/// empty definition, and the reflow leaves it where it is.
///
/// The fold that keeps a marker off the start of a line only ever repairs a
/// break the split itself made, so it has to be blind to a marker that opens a
/// block of its own. Absorbing one into the term above it turns a definition
/// list into a plain paragraph.
#[test]
fn a_definition_list_marker_the_author_wrote_stays_on_its_own_line() {
    for input in ["文章です。\n:", "Done!\n:", "完成。\n:"] {
        assert_eq!(
            sentence_per_line_fix_preserving_rendering(input),
            input,
            "input: {input}"
        );
    }
}

/// An indented marker is a marker up to the indentation a parse allows it, and
/// prose past that.
///
/// A definition may be indented three columns; the fourth makes the line a lazy
/// continuation of the paragraph above it, which is prose and reflows as prose.
/// Inside a list item the count runs from the item's content, so a marker two
/// columns into a `- ` item may itself be indented three more.
#[test]
fn an_indented_definition_list_marker_stays_on_its_own_line() {
    for input in [
        "文章です。\n :",
        "文章です。\n  :",
        "文章です。\n   :",
        "- 項目です。\n  :",
        "- 項目です。\n     :",
        "Term\n  : definition",
    ] {
        assert_eq!(
            sentence_per_line_fix_preserving_rendering(input),
            input,
            "input: {input}"
        );
    }

    // Four columns of indentation is past the marker, so the colon is prose the
    // paragraph takes back. Clause punctuation opens no sentence, so the colon
    // joins the sentence in front of it, and its indentation renders as nothing.
    assert_eq!(
        sentence_per_line_fix_preserving_rendering("文章です。\n    :"),
        "文章です。 :"
    );

    // Four columns past a list item's content is prose as well, and the item
    // keeps the line where the author put it.
    assert_eq!(
        sentence_per_line_fix_preserving_rendering("- 項目です。\n      :"),
        "- 項目です。\n      :"
    );
}

/// A colon opening a line is a definition-list marker whether or not a space
/// follows it.
///
/// The definition-list extensions read the colon, not the space: `:text` opens
/// a definition exactly as `: text` does. So a line the author opened with one
/// is a block of its own, and a line the split would open with one is a cut the
/// rewrite must not make. A colon anywhere else on the line is ordinary text.
#[test]
fn a_line_opening_with_a_colon_is_a_definition_list_marker() {
    for input in [
        // Splitting here would turn the second sentence into a definition.
        "（完成。）:次の文。",
        // Written as a definition list, joined into a paragraph before.
        "Term\n:definition without a space",
        "Look at this.\n:smile: nice one.",
        // A colon inside a line defines nothing.
        "First one. :smile: second one.",
    ] {
        assert_eq!(
            sentence_per_line_fix_preserving_rendering(input),
            input,
            "input: {input}"
        );
    }
}

/// Semantic line breaks take sentence boundaries first, so they land after the
/// closer too.
#[test]
fn cjk_closing_bracket_under_semantic_line_breaks() {
    let config = MD013Config {
        line_length: crate::types::LineLength::new(40),
        reflow: true,
        reflow_mode: ReflowMode::SemanticLineBreaks,
        ..Default::default()
    };
    let rule = MD013LineLength::from_config_struct(config);
    let content = "（已经完成。） Next sentence.";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    assert_eq!(rule.fix(&ctx).unwrap(), "（已经完成。）\nNext sentence.");
    assert_eq!(
        sentence_per_line_fix_preserving_rendering(content),
        "（已经完成。）\nNext sentence."
    );
}

/// A delimiter run glued between a CJK sentence ender and a character that is
/// neither whitespace nor the end of the text is markup the parse cannot place:
/// CommonMark reads `**已经完成。**继续执行。` as literal asterisks. A line
/// break after such a run makes it right-flanking and turns the text into strong
/// emphasis, so the reflow moves it to neither side of a break and the paragraph
/// stays as written.
#[test]
fn cjk_sentence_with_a_non_closing_emphasis_run_is_left_alone() {
    let cases = [
        "1. **已经完成。**继续执行。",
        "**已经完成。**继续执行。",
        "__已经完成。__继续执行。",
        "~~已经完成。~~继续执行。",
        // A zero-width joiner follows the run. It is not whitespace, and the
        // parse matches the run to nothing.
        "**已经完成。**\u{200D}继续执行。",
        // Nothing opens a span anywhere, so the run closes nothing even though
        // a comma follows it.
        "已经完成。**，继续执行。",
    ];

    for input in cases {
        assert_eq!(
            sentence_per_line_fix_preserving_rendering(input),
            input,
            "input: {input}"
        );
    }
}

/// A run the parse reads as closing a span travels with the sentence it ends,
/// whatever follows it, and a run that opens one stays with the sentence that
/// follows. The ASCII rows pin that the ASCII branch is untouched.
#[test]
fn cjk_sentence_with_a_closing_emphasis_run_still_splits() {
    let cases = [
        // The parse matches the run, so what follows it decides nothing.
        // Clause punctuation opens no sentence, so it stays with the ender.
        ("**已经完成。**，继续执行。", "**已经完成。**，继续执行。"),
        ("**已经完成。** ·继续执行。", "**已经完成。**\n·继续执行。"),
        ("**已经完成。** 💜继续执行。", "**已经完成。**\n💜继续执行。"),
        // U+FE57, a CJK compatibility form.
        ("**已经完成。** ﹗继续执行。", "**已经完成。**\n﹗继续执行。"),
        // A guillemet is a closing quote, so it goes with the sentence too.
        ("**已经完成。**» 继续执行。", "**已经完成。**»\n继续执行。"),
        ("1. **已经完成。** 继续执行。", "1. **已经完成。**\n   继续执行。"),
        // A closing run of one delimiter character followed by an opening run
        // of another. `**_` is two delimiter runs, not one.
        ("**已经完成。** _继续_", "**已经完成。**\n_继续_"),
        ("**完成。** _继续。_", "**完成。**\n_继续。_"),
        ("*完成。* _继续。_", "*完成。*\n_继续。_"),
        // Two closers stacked, consumed together.
        ("_*完成。*_ 继续。", "_*完成。*_\n继续。"),
        // The run after the ender opens a span the parse matched, so the
        // sentence before it ends and the span moves to the next line whole.
        ("已经完成。 **继续执行。**", "已经完成。\n**继续执行。**"),
        ("已经完成。 *继续*执行。", "已经完成。\n*继续*执行。"),
        ("name__Important.__Next", "name__Important.__Next"),
        ("Done.**Next sentence.**", "Done.**Next sentence.**"),
    ];

    for (input, expected) in cases {
        assert_eq!(
            sentence_per_line_fix_preserving_rendering(input),
            expected,
            "input: {input}"
        );
    }

    // With nothing between the sentences, the break is written in beside a
    // character that is not CJK, where it renders as a space whether or not
    // `cjk-soft-break = "join"` is set. So neither setting splits the line.
    let joined = joined_sentence_per_line_rule();
    for input in [
        "**已经完成。**·继续执行。",
        "**已经完成。**💜继续执行。",
        "**已经完成。**»继续执行。",
        "**已经完成。**_继续_",
        "*完成。*_继续。_",
        "已经完成。**继续执行。**",
        "已经完成。*继续*执行。",
    ] {
        assert_eq!(
            sentence_per_line_fix_preserving_rendering(input),
            input,
            "input: {input}"
        );
        assert_eq!(fix_preserving_rendering_under(&joined, input), input, "input: {input}");
    }
}

/// Which delimiter run opens a span and which closes one is read off the whole
/// paragraph, not off the part of it still waiting to be split.
///
/// `*第一句。 第二句。* ·*（第三句。）*` holds two sibling spans. Once the
/// first sentence is on its own line the rest carries the run closing the first
/// span with nothing left to open it, and read on its own that rest parses
/// differently, which would put the break on the wrong side of the closer.
#[test]
fn a_sentence_boundary_reads_the_delimiter_roles_of_the_whole_paragraph() {
    let input = "*第一句。 第二句。* ·*（第三句。）*";
    assert_eq!(
        sentence_per_line_fix_preserving_rendering(input),
        "*第一句。\n第二句。*\n·*（第三句。）*"
    );
    assert_eq!(sentence_per_line_messages(input), vec![sentence_message(3)]);

    // Unspaced, only the break between the two CJK sentences is dropped under
    // `cjk-soft-break = "join"`; the one in front of `·` would render a space.
    let joined = joined_sentence_per_line_rule();
    assert_eq!(
        fix_preserving_rendering_under(&joined, "*第一句。第二句。*·*（第三句。）*"),
        "*第一句。\n第二句。*·*（第三句。）*"
    );

    // A comma in the same place opens no sentence, and the closer stays with
    // the sentence it closes.
    assert_eq!(
        fix_preserving_rendering_under(&joined, "*第一句。第二句。*，*（第三句。）*"),
        "*第一句。\n第二句。*，*（第三句。）*"
    );
}

/// A sentence boundary falling inside a delimiter run is no boundary.
///
/// `***` is one delimiter run of three asterisks, which the parse divides
/// between the span it closes and the span it opens. Whether a run matches at
/// all depends on its whole length: `**（完成。）***（继续）**。` renders as
/// strong text followed by emphasis, and a break between the two halves leaves
/// an opening run of one facing a closing run of two, which sum to three and so
/// match nothing, turning the markup into literal asterisks. No cut inside such
/// a run keeps that arithmetic, so the line stays whole and holds one sentence.
#[test]
fn a_sentence_boundary_inside_a_delimiter_run_is_not_a_split_point() {
    for input in ["**（完成。）***（继续）**。", "*完成。***（继续。）**"] {
        assert_eq!(
            sentence_per_line_fix_preserving_rendering(input),
            input,
            "input: {input}"
        );
        assert!(sentence_per_line_messages(input).is_empty(), "input: {input}");
    }
}

/// A cut in front of a delimiter run is taken only where the emphasis survives
/// it.
///
/// Whether a run opens a span, closes one or does both is decided by the
/// characters on either side of it, and a line break is one of them. The run in
/// `（完成。）**(foo*)**` follows a bracket and precedes a letter, so it can do
/// both jobs, and the rule of three is what keeps the inner asterisk from
/// pairing; opening a line the run could only open, and the text would turn
/// into nested emphasis. A break there would also render as a space, so the
/// line stays whole. Where the author typed a space the break replaces it, the
/// run is preceded by whitespace either way, and every row splits.
#[test]
fn a_cut_in_front_of_a_delimiter_run_keeps_the_emphasis_it_had() {
    let input = "（完成。）**(foo*)**";
    assert_eq!(sentence_per_line_fix_preserving_rendering(input), input);
    assert!(sentence_per_line_messages(input).is_empty());

    for (input, expected) in [
        ("（完成。） **(foo*)**", "（完成。）\n**(foo*)**"),
        ("（完成。） **「次」**", "（完成。）\n**「次」**"),
        ("（完成。） *（次。）*", "（完成。）\n*（次。）*"),
        ("**Done.** Next one.", "**Done.**\nNext one."),
        ("Done. **Next one.** End here.", "Done.\n**Next one.**\nEnd here."),
    ] {
        assert_eq!(
            sentence_per_line_fix_preserving_rendering(input),
            expected,
            "input: {input}"
        );
    }
}

/// `check` reads the same boundaries the rewrite does, so a paragraph the
/// rewrite leaves alone is not reported either.
#[test]
fn a_non_closing_emphasis_run_reports_no_sentence_warning() {
    for input in [
        "1. **已经完成。**继续执行。",
        "**已经完成。**继续执行。",
        "**已经完成。**\u{200D}继续执行。",
        "已经完成。**，继续执行。",
    ] {
        assert!(sentence_per_line_messages(input).is_empty(), "input: {input}");
    }

    for input in [
        "已经完成。 **继续执行。**",
        "**已经完成。** _继续_",
        "**已经完成。** 💜继续执行。",
    ] {
        assert_eq!(
            sentence_per_line_messages(input),
            vec![sentence_message(2)],
            "input: {input}"
        );
    }
}

/// Whatever whitespace stands between two sentences, the line being assembled
/// stays the paragraph's own bytes.
///
/// Which delimiter runs open a span and which close one is read off a single
/// parse of the paragraph and found again by position. A line built any other
/// way would be missed there and read on its own, where a run that closes a
/// span opened in an already emitted sentence reads as opening one, and the
/// break lands on the wrong side of it.
#[test]
fn a_line_being_assembled_is_the_paragraphs_own_text() {
    for (input, expected) in [
        (
            "*第一句。 第二句。* ·  *（第三句。）*",
            "*第一句。\n第二句。*\n·  *（第三句。）*",
        ),
        ("One. Two.  *Three. Four.*  Five.", "One.\nTwo.\n*Three.\nFour.*\nFive."),
        ("One.\tTwo.\t*Three. Four.*", "One.\tTwo.\n*Three.\nFour.*"),
    ] {
        assert_eq!(
            sentence_per_line_fix_preserving_rendering(input),
            expected,
            "input: {input:?}"
        );
    }
}

/// The cut a CJK sentence ends at is read once, footnote references included,
/// and the reflow takes the cut the boundary check validated.
///
/// A footnote reference glued to the ender belongs to the sentence, and so does
/// whatever closes the sentence after it: a bracket, or a delimiter run the
/// parse reads as a closer. Two asterisks after `[^1]` in the first row close
/// the span with their first character and leave the second literal, a run no
/// cut can move, so the line stays whole.
#[test]
fn a_cjk_sentence_ending_in_a_footnote_takes_the_cut_that_was_checked() {
    for input in ["*完成。[^1]**\n\n[^1]: note\n", "*完成。[^1]*\n\n[^1]: note\n"] {
        assert_eq!(
            sentence_per_line_fix_preserving_rendering(input),
            input,
            "input: {input:?}"
        );
        assert!(
            sentence_per_line_messages(input).is_empty(),
            "one sentence reported as more: {input:?}"
        );
    }
    let joined = joined_sentence_per_line_rule();
    for (rule, input, expected) in [
        (
            &joined,
            "*完成。次の文。[^1]*\n\n[^1]: note\n",
            "*完成。\n次の文。[^1]*\n\n[^1]: note\n",
        ),
        // A control: the bracket after the footnote closes the sentence, so the
        // cut lands after it.
        (
            &joined,
            "（完成。[^1]）次の文。\n\n[^1]: note\n",
            "（完成。[^1]）\n次の文。\n\n[^1]: note\n",
        ),
        (
            &sentence_per_line_rule(),
            "（完成。[^1]） 次の文。\n\n[^1]: note\n",
            "（完成。[^1]）\n次の文。\n\n[^1]: note\n",
        ),
    ] {
        assert_eq!(
            fix_preserving_rendering_under(rule, input),
            expected,
            "input: {input:?}"
        );
        assert_eq!(
            messages_under(rule, input),
            vec![sentence_message(2)],
            "input: {input:?}"
        );
    }
}

/// A bracket after a CJK ender opens a footnote reference only when the parse
/// reads one there. `[^1](url)` is an inline link whose text happens to read
/// like a label, and a link opens the next sentence whole, so the cut lands in
/// front of it. A footnote reference stays glued to the sentence it follows.
/// Glued to the closer with no space, the link stays on the line: a break in
/// front of `[` would render as a space. `normalize` at 40 columns leaves every
/// line alone, since each fits.
#[test]
fn a_link_after_a_cjk_ender_is_not_read_as_a_footnote_reference() {
    let normalize = MD013LineLength::from_config_struct(MD013Config {
        line_length: crate::types::LineLength::new(40),
        reflow: true,
        reflow_mode: ReflowMode::Normalize,
        ..Default::default()
    });
    for (label, input, expected) in [
        (
            "an inline link whose text reads like a label",
            "（完成。） [^1](url)继续。\n",
            "（完成。）\n[^1](url)继续。\n",
        ),
        (
            "a footnote reference, the control",
            "（完成。）[^1] 继续。\n",
            "（完成。）[^1]\n继续。\n",
        ),
    ] {
        assert_eq!(
            sentence_per_line_fix_preserving_rendering(input),
            expected,
            "{label}: {input:?}"
        );
        assert_eq!(
            sentence_per_line_messages(input),
            vec![sentence_message(2)],
            "{label}: {input:?}"
        );
        assert_eq!(
            fix_under(&normalize, input),
            input,
            "{label} under normalize: {input:?}"
        );
    }
    let glued = "（完成。）[^1](url)继续。\n";
    assert_eq!(sentence_per_line_fix_preserving_rendering(glued), glued);
    assert!(sentence_per_line_messages(glued).is_empty());
    assert_eq!(fix_under(&normalize, glued), glued);
}

/// A line under construction is split with the structure of its paragraph,
/// never with a parse of the line on its own.
///
/// A tail opening with three backticks is a fenced code block in a document
/// of its own, and the link after them is gone from that parse: the sentence
/// ender inside the link reads as a sentence end, and the cut lands inside the
/// link. In the paragraph's parse the backticks are text and the link is a
/// link, so the ender is atomic and the line stays whole, both when the cut in
/// front of the backticks is refused (CJK, strict mode) and when it is taken
/// and the tail folds back onto the line above (ASCII, relaxed mode).
#[test]
fn a_tail_is_split_with_the_structure_of_its_paragraph() {
    let input = "（完成。） ```[下一句。](url)";
    assert_eq!(
        sentence_per_line_fix_preserving_rendering(input),
        input,
        "input: {input:?}"
    );
    assert!(
        sentence_per_line_messages(input).is_empty(),
        "one sentence reported as more: {input:?}"
    );
    let relaxed = relaxed_sentence_per_line_rule();
    for input in ["Done. ```[Read this. Now](url) more.", "Done. ```[Read this. Now](url)"] {
        assert_eq!(
            fix_preserving_rendering_under(&relaxed, input),
            input,
            "input: {input:?}"
        );
        assert!(
            messages_under(&relaxed, input).is_empty(),
            "one sentence reported as more: {input:?}"
        );
    }
    // A control: with a closed code span between the closer and the link, a
    // parse of the tail on its own reads the link as a link too.
    let control = "（完成。） `x` [下一句。](url)";
    assert_eq!(
        sentence_per_line_fix_preserving_rendering(control),
        "（完成。）\n`x` [下一句。](url)"
    );
    assert_eq!(sentence_per_line_messages(control), vec![sentence_message(2)]);
}

/// A definition needs a term on the line before it in the same block, so the
/// first line of a paragraph, of a list item's content or of a blockquote's
/// content is prose whatever it starts with: it is split like any prose, and
/// the colon leading it stays at the head of the block's first emitted line.
/// That holds whichever way a parser reads the block, since a loose
/// definition after a paragraph and a blank line keeps its own paragraph and
/// only whitespace inside it moves. A colon-led line with a line of its block
/// before it opens a definition, and the block is left as the author wrote
/// it, because joining its lines would flatten the definition list into prose.
#[test]
fn a_colon_leading_the_first_line_of_a_block_is_prose() {
    for (input, expected) in [
        (
            ":warning: First sentence. Second sentence.",
            ":warning: First sentence.\nSecond sentence.",
        ),
        (
            "- :warning: First sentence. Second sentence.",
            "- :warning: First sentence.\n  Second sentence.",
        ),
        (
            "> :warning: First sentence. Second sentence.",
            "> :warning: First sentence.\n> Second sentence.",
        ),
        (
            "Term\n\n:warning: First sentence. Second sentence.",
            "Term\n\n:warning: First sentence.\nSecond sentence.",
        ),
        (
            "# Heading\n\n:warning: First sentence. Second sentence.",
            "# Heading\n\n:warning: First sentence.\nSecond sentence.",
        ),
        (
            "- item\n\n:warning: First sentence. Second sentence.",
            "- item\n\n:warning: First sentence.\nSecond sentence.",
        ),
    ] {
        assert_eq!(
            sentence_per_line_fix_preserving_rendering(input),
            expected,
            "input: {input:?}"
        );
        assert_eq!(
            sentence_per_line_messages(input),
            vec![sentence_message(2)],
            "input: {input:?}"
        );
    }
    // The first line of a later paragraph inside a list item is prose too. The
    // item's message counts the item's lines, so only its presence is checked.
    let later_paragraph = "- term\n\n  :warning: First sentence. Second sentence.";
    assert_eq!(
        sentence_per_line_fix_preserving_rendering(later_paragraph),
        "- term\n\n  :warning: First sentence.\n  Second sentence."
    );
    assert_eq!(sentence_per_line_messages(later_paragraph).len(), 1);
    for input in [
        "Term\n:warning: First sentence. Second sentence.",
        ":warning: First sentence.\n:note: Second sentence.",
        "- term\n  :warning: First sentence. Second sentence.",
        "> Term\n> :warning: First sentence. Second sentence.",
        "Term\n:definition without a space",
        "Look at this.\n:smile: nice one.",
        // The split never leaves a colon at the head of a later line.
        "（完成。）:次の文。",
    ] {
        assert_eq!(
            sentence_per_line_fix_preserving_rendering(input),
            input,
            "input: {input:?}"
        );
        assert!(
            sentence_per_line_messages(input).is_empty(),
            "a definition list reported as prose: {input:?}"
        );
    }
}

/// A line break beside a delimiter run is taken only where it replaces
/// whitespace. A space and a line break are both whitespace to the flanking
/// rule, so such a break leaves every run what it was. A break written in
/// between a closer and a run, with nothing for it to replace, would render as
/// a space whatever `cjk-soft-break` says, since a delimiter is not CJK text,
/// and it could also change what the run pairs with: at the head of a line
/// `**(foo*)**` loses the rule of three that keeps its inner asterisk from
/// pairing. So those lines stay whole under either setting.
#[test]
fn a_break_beside_a_delimiter_run_only_replaces_whitespace() {
    for (input, expected) in [
        ("*完成。* 次", "*完成。*\n次"),
        ("（完成。） **次**", "（完成。）\n**次**"),
        ("（完成。） _「次」_", "（完成。）\n_「次」_"),
        ("（完成。） **(foo*)**", "（完成。）\n**(foo*)**"),
        ("（完成。） __(foo_)__", "（完成。）\n__(foo_)__"),
    ] {
        assert_eq!(
            sentence_per_line_fix_preserving_rendering(input),
            expected,
            "input: {input:?}"
        );
        assert_eq!(
            sentence_per_line_messages(input),
            vec![sentence_message(2)],
            "input: {input:?}"
        );
    }
    let joined = joined_sentence_per_line_rule();
    for input in [
        "（完成。）**次**",
        "（完成。）**「次」**",
        "（完成。）_「次」_",
        "（完成。）**(foo*)**",
        "（完成。）__(foo_)__",
    ] {
        for rule in [&sentence_per_line_rule(), &joined] {
            assert_eq!(fix_preserving_rendering_under(rule, input), input, "input: {input:?}");
            assert!(
                messages_under(rule, input).is_empty(),
                "a refused cut reported as a sentence boundary: {input:?}"
            );
        }
    }
}

/// A `$` inside a code span neither opens nor closes a math span. The
/// structure a line is split with is read off its whole paragraph, so two
/// code spans each holding a `$`, or a `$` in prose followed by one in a code
/// span, would otherwise fold the prose between them into one math span and
/// hide every sentence end inside it. A real math span keeps its ender atomic.
#[test]
fn a_dollar_sign_inside_a_code_span_opens_no_math_span() {
    for (input, expected) in [
        (
            "Lines all start with `$`. You need the `$` character. Done.",
            "Lines all start with `$`.\nYou need the `$` character.\nDone.",
        ),
        (
            "Set `$x` first. Then `$y` next. Done.",
            "Set `$x` first.\nThen `$y` next.\nDone.",
        ),
        (
            "Pass $2 as the second argument. Then run `echo $x` to see it. Done.",
            "Pass $2 as the second argument.\nThen run `echo $x` to see it.\nDone.",
        ),
    ] {
        assert_eq!(
            sentence_per_line_fix_preserving_rendering(input),
            expected,
            "input: {input:?}"
        );
        assert_eq!(
            sentence_per_line_messages(input),
            vec![sentence_message(3)],
            "input: {input:?}"
        );
    }
    let quoted = "> Lines all start with `$`. You need the `$` character. Done.";
    assert_eq!(
        sentence_per_line_fix_preserving_rendering(quoted),
        "> Lines all start with `$`.\n> You need the `$` character.\n> Done.",
        "input: {quoted:?}"
    );
    assert_eq!(sentence_per_line_messages(quoted).len(), 1, "input: {quoted:?}");
    // Control: a math span holds its own ender, whichever text the structure
    // is read off.
    let math = "Solve $a. b$ first. Done.";
    assert_eq!(
        sentence_per_line_fix_preserving_rendering(math),
        "Solve $a. b$ first.\nDone.",
        "input: {math:?}"
    );
    assert_eq!(
        sentence_per_line_messages(math),
        vec![sentence_message(2)],
        "input: {math:?}"
    );
}

/// The established reflow modes a whole-line display-math expression has to
/// survive: no line-length limit for the two one-sentence-per-line modes, and
/// 40 columns for `normalize`, which is narrow enough that the prose around
/// the expression joins. Sentence-pack has its own matrix below.
fn display_math_reflow_rules() -> Vec<(&'static str, MD013LineLength)> {
    vec![
        (
            "sentence-per-line",
            MD013LineLength::from_config_struct(MD013Config {
                line_length: crate::types::LineLength::new(0),
                reflow: true,
                reflow_mode: ReflowMode::SentencePerLine,
                ..Default::default()
            }),
        ),
        (
            "normalize at 40",
            MD013LineLength::from_config_struct(MD013Config {
                line_length: crate::types::LineLength::new(40),
                reflow: true,
                reflow_mode: ReflowMode::Normalize,
                ..Default::default()
            }),
        ),
        (
            "semantic-line-breaks",
            MD013LineLength::from_config_struct(MD013Config {
                line_length: crate::types::LineLength::new(0),
                reflow: true,
                reflow_mode: ReflowMode::SemanticLineBreaks,
                ..Default::default()
            }),
        ),
    ]
}

/// A source line that is one whole `$$ ... $$` expression renders as a display
/// block: centred, on a line of its own. The same expression sharing a line
/// with prose renders inline, or is not read as math at all. Reflow therefore
/// keeps such a line on its own line, in every mode and in every container,
/// and reflows the prose around it within its own paragraph.
///
/// Each row gives the expected output per mode, so a row where the prose does
/// move is a positive control that the reflow ran at all.
#[test]
fn a_whole_line_display_math_expression_keeps_its_own_line() {
    for (label, input, expected) in [
        (
            "between two sentences",
            "Before.\n$$ x = 1 $$\nAfter.\n",
            ["Before.\n$$ x = 1 $$\nAfter.\n"; 3],
        ),
        (
            "on the paragraph's first line",
            "$$ x = 1 $$\nAfter one.\nAfter two.\n",
            [
                "$$ x = 1 $$\nAfter one.\nAfter two.\n",
                "$$ x = 1 $$\nAfter one. After two.\n",
                "$$ x = 1 $$\nAfter one.\nAfter two.\n",
            ],
        ),
        (
            "on the paragraph's last line",
            "Before one.\nBefore two.\n$$ x = 1 $$\n",
            [
                "Before one.\nBefore two.\n$$ x = 1 $$\n",
                "Before one. Before two.\n$$ x = 1 $$\n",
                "Before one.\nBefore two.\n$$ x = 1 $$\n",
            ],
        ),
        (
            "two expressions in a row",
            "Before.\n$$ x = 1 $$\n$$ y = 2 $$\nAfter.\n",
            ["Before.\n$$ x = 1 $$\n$$ y = 2 $$\nAfter.\n"; 3],
        ),
        (
            "in a list item",
            "- Before.\n  $$ x = 1 $$\n  After.\n",
            ["- Before.\n  $$ x = 1 $$\n  After.\n"; 3],
        ),
        (
            "in a nested list item",
            "- Outer.\n  - Before.\n    $$ x = 1 $$\n    After.\n",
            ["- Outer.\n  - Before.\n    $$ x = 1 $$\n    After.\n"; 3],
        ),
        (
            "in a blockquote",
            "> Before.\n> $$ x = 1 $$\n> After.\n",
            ["> Before.\n> $$ x = 1 $$\n> After.\n"; 3],
        ),
        (
            "in a list item, with prose that moves",
            "- Before.\n  $$ x = 1 $$\n  After one. After two.\n",
            [
                "- Before.\n  $$ x = 1 $$\n  After one.\n  After two.\n",
                "- Before.\n  $$ x = 1 $$\n  After one. After two.\n",
                "- Before.\n  $$ x = 1 $$\n  After one.\n  After two.\n",
            ],
        ),
        (
            "in a nested list item, with prose that moves",
            "- Outer.\n  - Before.\n    $$ x = 1 $$\n    After one. After two.\n",
            [
                "- Outer.\n  - Before.\n    $$ x = 1 $$\n    After one.\n    After two.\n",
                "- Outer.\n  - Before.\n    $$ x = 1 $$\n    After one. After two.\n",
                "- Outer.\n  - Before.\n    $$ x = 1 $$\n    After one.\n    After two.\n",
            ],
        ),
        (
            "in a blockquote, with prose that moves",
            "> Before.\n> $$ x = 1 $$\n> After one. After two.\n",
            [
                "> Before.\n> $$ x = 1 $$\n> After one.\n> After two.\n",
                "> Before.\n> $$ x = 1 $$\n> After one. After two.\n",
                "> Before.\n> $$ x = 1 $$\n> After one.\n> After two.\n",
            ],
        ),
        (
            "on a list marker line",
            "- $$ x = 1 $$\n  After one. After two.\n",
            [
                "- $$ x = 1 $$\n  After one.\n  After two.\n",
                "- $$ x = 1 $$\n  After one. After two.\n",
                "- $$ x = 1 $$\n  After one.\n  After two.\n",
            ],
        ),
        (
            "on an ordered list marker line",
            "1. $$ x = 1 $$\n   After one. After two.\n",
            [
                "1. $$ x = 1 $$\n   After one.\n   After two.\n",
                "1. $$ x = 1 $$\n   After one. After two.\n",
                "1. $$ x = 1 $$\n   After one.\n   After two.\n",
            ],
        ),
        (
            "in a list item inside a blockquote",
            "> - Before.\n>   $$ x = 1 $$\n>   After one. After two.\n",
            [
                "> - Before.\n>   $$ x = 1 $$\n>   After one.\n>   After two.\n",
                "> - Before.\n>   $$ x = 1 $$\n>   After one. After two.\n",
                "> - Before.\n>   $$ x = 1 $$\n>   After one.\n>   After two.\n",
            ],
        ),
        (
            "in an ordered list item inside a blockquote",
            "> 1. Before.\n>    $$ x = 1 $$\n>    After one. After two.\n",
            [
                "> 1. Before.\n>    $$ x = 1 $$\n>    After one.\n>    After two.\n",
                "> 1. Before.\n>    $$ x = 1 $$\n>    After one. After two.\n",
                "> 1. Before.\n>    $$ x = 1 $$\n>    After one.\n>    After two.\n",
            ],
        ),
        (
            "on a marker line inside a blockquote",
            "> - $$ x = 1 $$\n>   After one. After two.\n",
            [
                "> - $$ x = 1 $$\n>   After one.\n>   After two.\n",
                "> - $$ x = 1 $$\n>   After one. After two.\n",
                "> - $$ x = 1 $$\n>   After one.\n>   After two.\n",
            ],
        ),
        (
            "on the last line of a list item inside a blockquote",
            "> - Before one. Before two.\n>   $$ x = 1 $$\n",
            [
                "> - Before one.\n>   Before two.\n>   $$ x = 1 $$\n",
                "> - Before one. Before two.\n>   $$ x = 1 $$\n",
                "> - Before one.\n>   Before two.\n>   $$ x = 1 $$\n",
            ],
        ),
        (
            "carrying a two-space hard break",
            "Before.\n$$ x = 1 $$  \nAfter.\n",
            ["Before.\n$$ x = 1 $$  \nAfter.\n"; 3],
        ),
        (
            "carrying a backslash hard break",
            "Before.\n$$ x = 1 $$\\\nAfter.\n",
            ["Before.\n$$ x = 1 $$\\\nAfter.\n"; 3],
        ),
        (
            "with CRLF line endings",
            "Before.\r\n$$ x = 1 $$\r\nAfter.\r\n",
            ["Before.\r\n$$ x = 1 $$\r\nAfter.\r\n"; 3],
        ),
        (
            "with CRLF line endings, with prose that moves",
            "Before one. Before two.\r\n$$ x = 1 $$\r\nAfter one. After two.\r\n",
            [
                "Before one.\r\nBefore two.\r\n$$ x = 1 $$\r\nAfter one.\r\nAfter two.\r\n",
                "Before one. Before two.\r\n$$ x = 1 $$\r\nAfter one. After two.\r\n",
                "Before one.\r\nBefore two.\r\n$$ x = 1 $$\r\nAfter one.\r\nAfter two.\r\n",
            ],
        ),
        (
            "on a marker line padded with two spaces",
            "-  $$ x = 1 $$\n   After one. After two.\n",
            [
                "-  $$ x = 1 $$\n   After one.\n   After two.\n",
                "-  $$ x = 1 $$\n   After one. After two.\n",
                "-  $$ x = 1 $$\n   After one.\n   After two.\n",
            ],
        ),
        (
            "on a marker line padded with three spaces",
            "-   $$ x = 1 $$\n    After one. After two.\n",
            [
                "-   $$ x = 1 $$\n    After one.\n    After two.\n",
                "-   $$ x = 1 $$\n    After one. After two.\n",
                "-   $$ x = 1 $$\n    After one.\n    After two.\n",
            ],
        ),
        (
            "on an ordered marker line padded with two spaces",
            "1.  $$ x = 1 $$\n    After one. After two.\n",
            [
                "1.  $$ x = 1 $$\n    After one.\n    After two.\n",
                "1.  $$ x = 1 $$\n    After one. After two.\n",
                "1.  $$ x = 1 $$\n    After one.\n    After two.\n",
            ],
        ),
        (
            "on a marker line padded with two spaces, with prose that joins",
            "-  $$ x = 1 $$\n   After one.\n   After two.\n",
            [
                "-  $$ x = 1 $$\n   After one.\n   After two.\n",
                "- $$ x = 1 $$\n  After one. After two.\n",
                "-  $$ x = 1 $$\n   After one.\n   After two.\n",
            ],
        ),
        (
            "prose on a marker line padded with two spaces, the control",
            "-  Before. Also here.\n",
            [
                "-  Before.\n   Also here.\n",
                "-  Before. Also here.\n",
                "-  Before.\n   Also here.\n",
            ],
        ),
        (
            "prose on a marker line padded with two spaces that joins, the control",
            "-  Before.\n   Also here.\n",
            [
                "-  Before.\n   Also here.\n",
                "- Before. Also here.\n",
                "-  Before.\n   Also here.\n",
            ],
        ),
        (
            "on a marker line padded with two spaces, carrying a two-space hard break",
            "-  $$ x = 1 $$  \n   After one. After two.\n",
            [
                "-  $$ x = 1 $$  \n   After one.\n   After two.\n",
                "-  $$ x = 1 $$  \n   After one. After two.\n",
                "-  $$ x = 1 $$  \n   After one.\n   After two.\n",
            ],
        ),
        (
            "on a marker line padded with two spaces, carrying a backslash hard break",
            "-  $$ x = 1 $$\\\n   After one. After two.\n",
            [
                "-  $$ x = 1 $$\\\n   After one.\n   After two.\n",
                "-  $$ x = 1 $$\\\n   After one. After two.\n",
                "-  $$ x = 1 $$\\\n   After one.\n   After two.\n",
            ],
        ),
        (
            "on a marker line padded with two spaces, with CRLF line endings",
            "-  $$ x = 1 $$\r\n   After one. After two.\r\n",
            [
                "-  $$ x = 1 $$\r\n   After one.\r\n   After two.\r\n",
                "-  $$ x = 1 $$\r\n   After one. After two.\r\n",
                "-  $$ x = 1 $$\r\n   After one.\r\n   After two.\r\n",
            ],
        ),
    ] {
        for ((mode, rule), expected) in display_math_reflow_rules().iter().zip(expected) {
            assert_eq!(fix_under(rule, input), expected, "{label} in {mode}: {input:?}");
            assert_eq!(
                fix_under(rule, expected),
                expected,
                "{label} in {mode} moves again: {expected:?}"
            );
        }
    }
}

#[test]
fn sentence_pack_keeps_whole_line_display_math_in_its_container() {
    let rule = MD013LineLength::from_config_struct(MD013Config {
        line_length: crate::types::LineLength::new(80),
        reflow: true,
        reflow_mode: ReflowMode::SentencePack,
        ..Default::default()
    });
    for (label, input, expected) in [
        (
            "top level",
            "Before one.\nBefore two.\n$$ x = 1 $$\nAfter one.\nAfter two.\n",
            "Before one. Before two.\n$$ x = 1 $$\nAfter one. After two.\n",
        ),
        (
            "list item",
            "- Before one.\n  Before two.\n  $$ x = 1 $$\n  After one.\n  After two.\n",
            "- Before one. Before two.\n  $$ x = 1 $$\n  After one. After two.\n",
        ),
        (
            "blockquote",
            "> Before one.\n> Before two.\n> $$ x = 1 $$\n> After one.\n> After two.\n",
            "> Before one. Before two.\n> $$ x = 1 $$\n> After one. After two.\n",
        ),
        (
            "CRLF",
            "Before one.\r\nBefore two.\r\n$$ x = 1 $$\r\nAfter one.\r\nAfter two.\r\n",
            "Before one. Before two.\r\n$$ x = 1 $$\r\nAfter one. After two.\r\n",
        ),
    ] {
        assert_eq!(fix_under(&rule, input), expected, "{label}: {input:?}");
        assert_eq!(
            fix_under(&rule, expected),
            expected,
            "{label} moves again: {expected:?}"
        );
    }
}

/// `check` reports what `fmt` rewrites and reports nothing when `fmt` leaves the
/// content alone, in the containers where a display-math line needs its own
/// handling: the marker line of a list item, and a list item inside a
/// blockquote.
#[test]
fn display_math_in_a_container_reports_exactly_what_the_fix_rewrites() {
    for (label, input, expected) in [
        (
            "on a list marker line, prose to split",
            "- $$ x = 1 $$\n  After one. After two.\n",
            vec![sentence_message(2)],
        ),
        (
            "on a list marker line, nothing to split",
            "- $$ x = 1 $$\n  After one.\n",
            Vec::new(),
        ),
        (
            "in a list item inside a blockquote, prose to split",
            "> - Before.\n>   $$ x = 1 $$\n>   After one. After two.\n",
            vec!["List item should have one sentence per line (found 2 sentences)".to_string()],
        ),
        (
            "in a list item inside a blockquote, nothing to split",
            "> - Before.\n>   $$ x = 1 $$\n>   After one.\n",
            Vec::new(),
        ),
        (
            "on a marker line inside a blockquote, nothing to split",
            "> - $$ x = 1 $$\n>   After one.\n",
            Vec::new(),
        ),
    ] {
        assert_eq!(sentence_per_line_messages(input), expected, "{label}: {input:?}");
    }
}

/// A three-line paragraph whose middle line is a whole display-math expression
/// is already one sentence per line, so `check` reports nothing to fix.
#[test]
fn a_whole_line_display_math_expression_reports_no_sentence_warning() {
    assert_eq!(
        sentence_per_line_messages("Before.\n$$ x = 1 $$\nAfter.\n"),
        Vec::<String>::new()
    );
}

/// Only a line that is the whole expression is pulled out. An expression
/// sharing its line with prose renders inline, wherever on the line it sits,
/// so the line reflows as ordinary prose, and so does a line that opens with
/// one expression and closes with another, since the prose between them is
/// outside both. A multi-line `$$` block keeps the lines it already has. A
/// whole-line expression may end in a hard break or sit in a blockquote and
/// is still the whole line.
#[test]
fn display_math_sharing_a_line_with_prose_reflows_as_prose() {
    for (label, input, expected) in [
        (
            "expression embedded in a sentence",
            "Before. $$ x = 1 $$ After.\n",
            [
                "Before. $$ x = 1 $$ After.\n",
                "Before. $$ x = 1 $$ After.\n",
                "Before.\n$$ x = 1 $$ After.\n",
            ],
        ),
        (
            "expression at the head of a prose line",
            "$$ x $$ First sentence. Second sentence.\n",
            [
                "$$ x $$ First sentence.\nSecond sentence.\n",
                "$$ x $$ First sentence. Second sentence.\n",
                "$$ x $$ First sentence.\nSecond sentence.\n",
            ],
        ),
        (
            "expression at the head of the first line, prose on both lines",
            "$$ x $$ y\nAfter one. After two.\n",
            [
                "$$ x $$ y After one.\nAfter two.\n",
                "$$ x $$ y After one. After two.\n",
                "$$ x $$ y After one.\nAfter two.\n",
            ],
        ),
        (
            "expression at the head of a list item's prose",
            "- $$ x $$ First one. Second one.\n",
            [
                "- $$ x $$ First one.\n  Second one.\n",
                "- $$ x $$ First one. Second one.\n",
                "- $$ x $$ First one.\n  Second one.\n",
            ],
        ),
        (
            "multi-line block between two sentences",
            "Before.\n$$\nx = 1\n$$\nAfter.\n",
            ["Before.\n$$\nx = 1\n$$\nAfter.\n"; 3],
        ),
        (
            "whole-line expression in a blockquote, the control",
            "> $$ x $$\n> After one. After two.\n",
            [
                "> $$ x $$\n> After one.\n> After two.\n",
                "> $$ x $$\n> After one. After two.\n",
                "> $$ x $$\n> After one.\n> After two.\n",
            ],
        ),
        (
            "whole-line expression ending in a backslash hard break, the control",
            "$$ x $$\\\nAfter one. After two.\n",
            [
                "$$ x $$\\\nAfter one.\nAfter two.\n",
                "$$ x $$\\\nAfter one. After two.\n",
                "$$ x $$\\\nAfter one.\nAfter two.\n",
            ],
        ),
        (
            "whole-line expression ending in a two-space hard break, the control",
            "$$ x $$  \nAfter one. After two.\n",
            [
                "$$ x $$  \nAfter one.\nAfter two.\n",
                "$$ x $$  \nAfter one. After two.\n",
                "$$ x $$  \nAfter one.\nAfter two.\n",
            ],
        ),
        (
            "prose between two expressions",
            "$$x$$ First sentence. Second sentence. $$y$$\n",
            [
                "$$x$$ First sentence.\nSecond sentence.\n$$y$$\n",
                "$$x$$ First sentence. Second sentence.\n$$y$$\n",
                "$$x$$ First sentence.\nSecond sentence.\n$$y$$\n",
            ],
        ),
        (
            "two expressions joined by prose, the control",
            "$$ x $$ and $$ y $$\n",
            ["$$ x $$ and $$ y $$\n"; 3],
        ),
        (
            "a run of three delimiters before prose, the control",
            "$$x$$y$$ First one. Second one.\n",
            [
                "$$x$$y$$ First one.\nSecond one.\n",
                "$$x$$y$$ First one. Second one.\n",
                "$$x$$y$$ First one.\nSecond one.\n",
            ],
        ),
        (
            "whole-line expression alone, the control",
            "$$ x $$\n",
            ["$$ x $$\n"; 3],
        ),
    ] {
        for ((mode, rule), expected) in display_math_reflow_rules().iter().zip(expected) {
            assert_eq!(fix_under(rule, input), expected, "{label} in {mode}: {input:?}");
            assert_eq!(
                fix_under(rule, expected),
                expected,
                "{label} in {mode} moves again: {expected:?}"
            );
        }
    }
}

/// A `$$ ... $$` line that sits inside a code span opened on an earlier line
/// is code, whatever it looks like: a renderer shows it verbatim, inline, as
/// part of the span. So it is no display block and no paragraph boundary,
/// and the paragraph runs through it and joins as one. Cutting the paragraph
/// in front of it leaves the span's opener without its closer in the first
/// piece, and the sentence reflow then writes line breaks (and, in semantic
/// line breaks mode, a space) inside the span, which changes the rendered
/// code. The same holds when the `$$` line is the one that OPENS the span: a
/// span that closes on a later line still joins the two lines into one code
/// run, whichever line it starts on.
///
/// The shape is covered in every container the reflow handles on its own
/// path: a paragraph, a list item, a quoted paragraph, a quoted list item,
/// trailing spaces inside the span (code, so no hard break), an ordered item
/// whose marker cannot interrupt a paragraph and so sits inside the span, a
/// `$$` line that opens the span itself (plain, CJK, list item, blockquote),
/// and a `$$` line whose own expression holds the unclosed backtick. The last
/// two rows are controls: a span closed before the `$$` line leaves the line a
/// display block, and a span opened and closed on the `$$` line itself does
/// too.
#[test]
fn a_math_line_inside_a_code_span_is_code_not_a_display_block() {
    for (label, input, expected, warnings) in [
        (
            "paragraph, CJK sentences inside the span",
            "Use `第一句。第二句。\n$$ x $$\nend`.\n",
            ["Use `第一句。第二句。 $$ x $$ end`.\n"; 3],
            [1, 1, 1],
        ),
        (
            "paragraph, ASCII sentences inside the span",
            "Use `first one. second one.\n$$ x $$\nend`.\n",
            [
                "Use `first one. second one. $$ x $$ end`.\n",
                "Use\n`first one. second one. $$ x $$ end`.\n",
                "Use `first one. second one. $$ x $$ end`.\n",
            ],
            [1, 1, 1],
        ),
        (
            "list item",
            "- Use `第一句。第二句。\n  $$ x $$\n  end`.\n",
            ["- Use `第一句。第二句。 $$ x $$ end`.\n"; 3],
            [1, 1, 1],
        ),
        (
            "quoted paragraph",
            "> Use `第一句。第二句。\n> $$ x $$\n> end`.\n",
            ["> Use `第一句。第二句。 $$ x $$ end`.\n"; 3],
            [1, 1, 1],
        ),
        (
            "quoted list item",
            "> - Use `第一句。第二句。\n>   $$ x $$\n>   end`.\n",
            ["> - Use `第一句。第二句。 $$ x $$ end`.\n"; 3],
            [1, 1, 1],
        ),
        (
            "trailing spaces inside the span, which make no hard break",
            "Use `one  \n$$ x $$\nend`.\n",
            ["Use `one   $$ x $$ end`.\n"; 3],
            [1, 1, 1],
        ),
        (
            "ordered item that cannot interrupt the paragraph holding the span",
            "Use `one\n2. $$ x $$\nend`.\n",
            ["Use `one 2. $$ x $$ end`.\n"; 3],
            [1, 1, 1],
        ),
        (
            "span closed before the line, the control",
            "Use `code`.\n$$ x $$\n第一句。 第二句。\n",
            [
                "Use `code`.\n$$ x $$\n第一句。\n第二句。\n",
                "Use `code`.\n$$ x $$\n第一句。 第二句。\n",
                "Use `code`.\n$$ x $$\n第一句。\n第二句。\n",
            ],
            [1, 0, 1],
        ),
        (
            "the $$ line opens the span, CJK sentences after it closes",
            "$$ `a $$\n第一句。第二句。 more` end.\n",
            ["$$ `a $$ 第一句。第二句。 more` end.\n"; 3],
            [1, 1, 1],
        ),
        (
            "the $$ line opens the span, ASCII sentences after it closes",
            "$$ `a $$\nfirst one. second one. more` end.\n",
            [
                "$$ `a $$ first one. second one. more` end.\n",
                "$$ `a $$ first one. second one. more`\nend.\n",
                "$$ `a $$ first one. second one. more` end.\n",
            ],
            [1, 1, 1],
        ),
        (
            "the $$ line opens the span, inside a list item",
            "- Before one. Before two.\n  $$ `a $$\n  第一句。第二句。 more` end.\n",
            [
                "- Before one.\n  Before two.\n  $$ `a $$ 第一句。第二句。 more` end.\n",
                "- Before one. Before two. $$ `a $$\n  第一句。第二句。 more` end.\n",
                "- Before one.\n  Before two.\n  $$ `a $$ 第一句。第二句。 more` end.\n",
            ],
            [1, 1, 1],
        ),
        (
            "the $$ line opens the span, inside a blockquote",
            "> Before one. Before two.\n> $$ `a $$\n> 第一句。第二句。 more` end.\n",
            [
                "> Before one.\n> Before two.\n> $$ `a $$ 第一句。第二句。 more` end.\n",
                "> Before one. Before two. $$ `a $$\n> 第一句。第二句。 more` end.\n",
                "> Before one.\n> Before two.\n> $$ `a $$ 第一句。第二句。 more` end.\n",
            ],
            [1, 1, 1],
        ),
        (
            "the $$ line's own expression holds the unclosed backtick",
            "Intro one. Intro two.\n$$ \\text{see `code} $$\nmore` here. Another one.\n",
            [
                "Intro one.\nIntro two.\n$$ \\text{see `code} $$ more` here.\nAnother one.\n",
                "Intro one. Intro two.\n$$ \\text{see `code} $$ more` here.\nAnother one.\n",
                "Intro one.\nIntro two.\n$$ \\text{see `code} $$ more` here.\nAnother one.\n",
            ],
            [1, 1, 1],
        ),
        (
            "span opened and closed on the $$ line itself, the control",
            "Intro one. Intro two.\n$$ \\text{see `code`} $$\nMore here. Another one.\n",
            [
                "Intro one.\nIntro two.\n$$ \\text{see `code`} $$\nMore here.\nAnother one.\n",
                "Intro one. Intro two.\n$$ \\text{see `code`} $$\nMore here. Another one.\n",
                "Intro one.\nIntro two.\n$$ \\text{see `code`} $$\nMore here.\nAnother one.\n",
            ],
            [2, 0, 2],
        ),
    ] {
        for (((mode, rule), expected), warnings) in display_math_reflow_rules().iter().zip(expected).zip(warnings) {
            assert_eq!(
                messages_under(rule, input).len(),
                warnings,
                "{label} in {mode} warnings: {input:?}"
            );
            assert_eq!(fix_under(rule, input), expected, "{label} in {mode}: {input:?}");
            assert_eq!(
                fix_under(rule, expected),
                expected,
                "{label} in {mode} moves again: {expected:?}"
            );
        }
    }
}

/// `check` counts the sentences of a line an expression shares with prose the
/// way it counts any prose line, since the fix reflows that line as prose.
#[test]
fn display_math_sharing_a_line_with_prose_reports_its_sentences() {
    let across_two_lines = "Paragraph should have one sentence per line (found 2 sentences across 2 lines)".to_string();
    for (label, input, expected) in [
        (
            "expression at the head of a prose line",
            "$$ x $$ First sentence. Second sentence.\n",
            vec![sentence_message(2)],
        ),
        (
            "expression at the head of the first line, prose on both lines",
            "$$ x $$ y\nAfter one. After two.\n",
            vec![across_two_lines.clone()],
        ),
        (
            "expression at the head of a list item's prose",
            "- $$ x $$ First one. Second one.\n",
            vec![sentence_message(2)],
        ),
        (
            "whole-line expression in a blockquote, the control",
            "> $$ x $$\n> After one. After two.\n",
            vec![across_two_lines.clone()],
        ),
        (
            "whole-line expression ending in a backslash hard break, the control",
            "$$ x $$\\\nAfter one. After two.\n",
            vec![sentence_message(2)],
        ),
        (
            "prose between two expressions",
            "$$x$$ First sentence. Second sentence. $$y$$\n",
            vec![sentence_message(2)],
        ),
        (
            "two expressions joined by prose, the control",
            "$$ x $$ and $$ y $$\n",
            Vec::new(),
        ),
        (
            "a run of three delimiters before prose, the control",
            "$$x$$y$$ First one. Second one.\n",
            vec![sentence_message(2)],
        ),
        ("whole-line expression alone, the control", "$$ x $$\n", Vec::new()),
    ] {
        assert_eq!(sentence_per_line_messages(input), expected, "{label}: {input:?}");
    }
}

/// A single trailing space at the end of a source line is a soft break: a
/// renderer shows one space there, so the line the fix joins carries one space
/// too, whatever the next line starts with. Two or more trailing spaces, or a
/// backslash, are a hard break and stay as written.
#[test]
fn a_soft_break_after_a_trailing_space_joins_with_one_space() {
    let rule = sentence_per_line_rule();
    for (label, input, expected) in [
        (
            "a plain word after the break",
            "First done. Matches \nare possible here.\n",
            "First done.\nMatches are possible here.\n",
        ),
        (
            "an emphasis span after the break",
            "First done. Matches \n_are possible_ here.\n",
            "First done.\nMatches _are possible_ here.\n",
        ),
        (
            "a code span after the break",
            "First done. Matches \n`are` possible here.\n",
            "First done.\nMatches `are` possible here.\n",
        ),
        (
            "CRLF, a plain word after the break",
            "First done. Matches \r\nare possible here.\r\n",
            "First done.\r\nMatches are possible here.\r\n",
        ),
        (
            "CRLF, an emphasis span after the break",
            "First done. Matches \r\n_are possible_ here.\r\n",
            "First done.\r\nMatches _are possible_ here.\r\n",
        ),
        (
            "a two-space hard break",
            "First done. Matches  \nare possible here.\n",
            "First done.\nMatches  \nare possible here.\n",
        ),
        (
            "a backslash hard break",
            "First done. Matches\\\nare possible here.\n",
            "First done.\nMatches\\\nare possible here.\n",
        ),
    ] {
        assert_eq!(fix_under(&rule, input), expected, "{label}: {input:?}");
    }
}

/// What a renderer shows for the whitespace at a soft break depends on where
/// the break sits. Outside a code span it drops the ASCII spaces and tabs
/// ending the line and shows the break as one space, so the join writes one
/// space there. Inside a code span it keeps every character and shows the
/// break itself as one space, so the line's own trailing space stays and the
/// join adds the one for the break. A no-break space is content to a renderer
/// wherever it sits, and stays too. The sentence modes then cut the joined
/// line and `normalize` at 40 columns keeps it whole, so every mode writes the
/// same joined bytes.
#[test]
fn a_soft_break_keeps_the_whitespace_a_renderer_shows() {
    for (label, input, expected) in [
        (
            "a trailing space inside a code span",
            "Use `a \nb` here. Another sentence.\n",
            [
                "Use `a  b` here.\nAnother sentence.\n",
                "Use `a  b` here. Another sentence.\n",
                "Use `a  b` here.\nAnother sentence.\n",
            ],
        ),
        (
            "a no-break space before the break",
            "Use a\u{00A0}\nb here. Second one.\n",
            [
                "Use a\u{00A0} b here.\nSecond one.\n",
                "Use a\u{00A0} b here. Second one.\n",
                "Use a\u{00A0} b here.\nSecond one.\n",
            ],
        ),
        (
            "a no-break space inside a code span",
            "Use `a\u{00A0}\nb` here. Second one.\n",
            [
                "Use `a\u{00A0} b` here.\nSecond one.\n",
                "Use `a\u{00A0} b` here. Second one.\n",
                "Use `a\u{00A0} b` here.\nSecond one.\n",
            ],
        ),
        (
            "an ideographic space before the break",
            "Use a\u{3000}\nb here. Second one.\n",
            [
                "Use a\u{3000} b here.\nSecond one.\n",
                "Use a\u{3000} b here. Second one.\n",
                "Use a\u{3000} b here.\nSecond one.\n",
            ],
        ),
        (
            "a trailing space outside a code span, the control",
            "Use a \nb here. Second one.\n",
            [
                "Use a b here.\nSecond one.\n",
                "Use a b here. Second one.\n",
                "Use a b here.\nSecond one.\n",
            ],
        ),
        (
            "a trailing tab outside a code span",
            "Use a\t\nb here. Second one.\n",
            [
                "Use a b here.\nSecond one.\n",
                "Use a b here. Second one.\n",
                "Use a b here.\nSecond one.\n",
            ],
        ),
        (
            "a trailing space after a backtick that opens no code span",
            "Use `a \nb here. Second one.\n",
            [
                "Use `a b here.\nSecond one.\n",
                "Use `a b here. Second one.\n",
                "Use `a b here.\nSecond one.\n",
            ],
        ),
    ] {
        for ((mode, rule), expected) in display_math_reflow_rules().iter().zip(expected) {
            assert_eq!(fix_under(rule, input), expected, "{label} in {mode}: {input:?}");
            assert_eq!(
                fix_under(rule, expected),
                expected,
                "{label} in {mode} moves again: {expected:?}"
            );
        }
    }
}

/// Reflow at 40 columns in `mode`.
fn definition_list_rule(mode: ReflowMode) -> MD013LineLength {
    MD013LineLength::from_config_struct(MD013Config {
        line_length: crate::types::LineLength::new(40),
        reflow: true,
        reflow_mode: mode,
        ..Default::default()
    })
}

const ALL_REFLOW_MODES: [ReflowMode; 5] = [
    ReflowMode::Default,
    ReflowMode::Normalize,
    ReflowMode::SentencePerLine,
    ReflowMode::SemanticLineBreaks,
    ReflowMode::SentencePack,
];

/// A definition list inside a container is left as written. The container
/// paths join and re-indent their lines as prose: a definition's later
/// paragraph lost the indentation that holds it in the definition, and a
/// definition under a blank line had its marker spacing collapsed.
#[test]
fn definition_list_in_a_container_is_left_as_written() {
    for (label, input) in [
        (
            "list item",
            "- Item\n\n  Term\n\n  :   Aliquam metus eros, pretium sed nulla venenatis.\n",
        ),
        (
            "blockquote, blank line under the term",
            "> Term\n>\n> :   Aliquam metus eros, pretium sed nulla venenatis.\n",
        ),
        (
            "list item in a blockquote",
            "> - Term\n>   :   Aliquam metus eros, pretium sed nulla venenatis.\n",
        ),
        (
            "footnote",
            "Text[^1].\n\n[^1]: Note.\n\n    Term\n\n    :   Aliquam metus eros, pretium sed nulla venenatis.\n",
        ),
    ] {
        for mode in ALL_REFLOW_MODES {
            let rule = definition_list_rule(mode);
            assert_eq!(
                fix_preserving_rendering_under(&rule, input),
                input,
                "{label} in {mode:?}: {input:?}"
            );
        }
    }
}

/// A definition reflows inside its definition: the marker line keeps the
/// marker and the spacing after it, and every other line of the text, a later
/// paragraph's included, sits at the definition's content column. The
/// paragraph after the list reflows at column 0 and joins nothing in it.
#[test]
fn a_definition_reflows_at_its_content_column() {
    for (label, input, expected) in [
        (
            "two paragraphs",
            "Term\n:   Aliquam metus eros, pretium sed nulla venenatis.\n\n    Duis mollis est eget nibh volutpat, fermentum.\n",
            "Term\n:   Aliquam metus eros, pretium sed\n    nulla venenatis.\n\n    Duis mollis est eget nibh volutpat,\n    fermentum.\n",
        ),
        (
            "blank line under the term",
            "Term\n\n:   Aliquam metus eros, pretium sed nulla venenatis.\n",
            "Term\n\n:   Aliquam metus eros, pretium sed\n    nulla venenatis.\n",
        ),
        (
            "tab after the marker",
            "Term\n:\tAliquam metus eros, pretium sed nulla venenatis.\n",
            "Term\n:\tAliquam metus eros, pretium sed\n    nulla venenatis.\n",
        ),
        (
            "tab after an indented marker",
            "Term\n   :\tAliquam metus eros, pretium sed nulla venenatis.\n: Duis mollis.\n",
            "Term\n   :\tAliquam metus eros, pretium sed\n        nulla venenatis.\n: Duis mollis.\n",
        ),
        (
            "one space after the marker, another definition after it",
            "Term\n: Aliquam metus eros, pretium sed nulla venenatis.\n: Duis mollis.\n",
            "Term\n: Aliquam metus eros, pretium sed\n    nulla venenatis.\n: Duis mollis.\n",
        ),
        (
            "indented marker",
            "Term\n  :  Aliquam metus eros, pretium sed nulla venenatis.\n",
            "Term\n  :  Aliquam metus eros, pretium sed\n     nulla venenatis.\n",
        ),
        (
            "lazy continuation",
            "Term\n:   Aliquam metus eros,\npretium sed nulla venenatis. Duis mollis.\n",
            "Term\n:   Aliquam metus eros, pretium sed\n    nulla venenatis. Duis mollis.\n",
        ),
        (
            "hard break",
            "Term\n:   Aliquam metus eros.  \n    Pretium sed nulla venenatis, duis mollis.\n",
            "Term\n:   Aliquam metus eros.  \n    Pretium sed nulla venenatis, duis\n    mollis.\n",
        ),
        (
            "two definitions of one term",
            "Term\n:   Aliquam metus eros, pretium sed nulla venenatis.\n:   Duis mollis est eget nibh volutpat, fermentum.\n",
            "Term\n:   Aliquam metus eros, pretium sed\n    nulla venenatis.\n:   Duis mollis est eget nibh volutpat,\n    fermentum.\n",
        ),
        (
            "hard break after one space after the marker",
            "Term\n: Aliquam metus eros.  \n    Pretium sed nulla venenatis, duis mollis.\n",
            "Term\n: Aliquam metus eros.  \n    Pretium sed nulla venenatis, duis\n    mollis.\n",
        ),
        (
            "nested definition list",
            "Outer\n:   Outer.\n\n    Inner\n    :   Aliquam metus eros, pretium sed nulla venenatis.\n",
            "Outer\n:   Outer.\n\n    Inner\n    :   Aliquam metus eros, pretium sed\n        nulla venenatis.\n",
        ),
        (
            "paragraph after the list",
            "Term\n:   Aliquam metus eros, pretium sed nulla venenatis.\n\nA paragraph after the list that is long enough to wrap.\n",
            "Term\n:   Aliquam metus eros, pretium sed\n    nulla venenatis.\n\nA paragraph after the list that is long\nenough to wrap.\n",
        ),
    ] {
        let rule = definition_list_rule(ReflowMode::Default);
        assert_eq!(fix_preserving_rendering_under(&rule, input), expected, "{label}");
        assert_eq!(
            fix_under(&rule, expected),
            expected,
            "{label}: a second pass changed it"
        );
    }
}

/// Normalize joins a definition's short lines, as it joins a paragraph's.
#[test]
fn normalize_joins_the_short_lines_of_a_definition() {
    let rule = definition_list_rule(ReflowMode::Normalize);
    let input = "Term\n:   Aliquam metus.\n    Pretium sed.\n";
    assert_eq!(
        fix_preserving_rendering_under(&rule, input),
        "Term\n:   Aliquam metus. Pretium sed.\n"
    );
}

/// Sentence-per-line joins a sentence's lines only when the joined line fits,
/// and a definition's text is written after its marker, so the marker counts.
#[test]
fn sentence_per_line_counts_the_marker_when_joining_a_definition() {
    let rule = definition_list_rule(ReflowMode::SentencePerLine);
    let input = "Term\n:   Aliquam metus\n    eros, pretium sed nulla.\n";
    assert_eq!(fix_preserving_rendering_under(&rule, input), input);
    let fits = "Term\n:   Aliquam metus\n    eros, pretium sed.\n";
    assert_eq!(
        fix_preserving_rendering_under(&rule, fits),
        "Term\n:   Aliquam metus eros, pretium sed.\n"
    );
    // The joined sentence follows the two-column marker, not the four-column
    // continuation indent, so 39 columns fit.
    let narrow_marker = "Term\n: This sentence has thirty seven\n    chars.\n";
    assert_eq!(
        fix_preserving_rendering_under(&rule, narrow_marker),
        "Term\n: This sentence has thirty seven chars.\n"
    );
    let too_long = "Term\n: This sentence has thirty seven\n    letters.\n";
    assert_eq!(fix_preserving_rendering_under(&rule, too_long), too_long);
}

/// Every reflow mode rewrites a definition's text without moving it out of
/// the definition, and a second pass changes nothing.
#[test]
fn every_reflow_mode_keeps_a_definition_in_its_definition() {
    let input = "Term\n:   Aliquam metus eros, pretium sed nulla venenatis. Nunc ligula ante.\n\n    Duis mollis est eget nibh volutpat, fermentum. Nam vulputate.\n";
    for mode in ALL_REFLOW_MODES {
        let rule = definition_list_rule(mode);
        let fixed = fix_preserving_rendering_under(&rule, input);
        assert_ne!(fixed, input, "{mode:?} left the definition unchanged");
        let mut lines = fixed.lines();
        assert_eq!(lines.next(), Some("Term"), "{mode:?}: {fixed:?}");
        assert!(
            lines.next().is_some_and(|line| line.starts_with(":   ")),
            "{mode:?}: {fixed:?}"
        );
        for line in lines {
            assert!(
                line.is_empty() || line.starts_with("    "),
                "{mode:?}: {line:?} in {fixed:?}"
            );
        }
        assert_eq!(fix_under(&rule, &fixed), fixed, "{mode:?}: a second pass changed it");
    }
}

/// A term is one line of its own and is never reflowed, and a marker line
/// holding none of the definition's text, only a block the definition opens,
/// is left as written. So is a text a hard break splits with a lazy line
/// after the break: its parts would end up indented differently, which
/// Python-Markdown reads as the end of the definition.
#[test]
fn a_definition_term_and_a_marker_line_without_text_are_left_as_written() {
    for (label, input) in [
        ("long term", "Term far longer than the forty column limit\n:   Short.\n"),
        (
            "list in the definition",
            "Term\n:   - Aliquam metus eros, pretium sed nulla venenatis.\n",
        ),
        (
            "quote in the definition",
            "Term\n:   > Aliquam metus eros, pretium sed nulla venenatis.\n",
        ),
        (
            "lazy line after a hard break",
            "Term\n: Aliquam metus eros, pretium sed nulla venenatis.\\\nDuis mollis est eget nibh volutpat, fermentum.\n",
        ),
    ] {
        for mode in ALL_REFLOW_MODES {
            let rule = definition_list_rule(mode);
            assert_eq!(
                fix_preserving_rendering_under(&rule, input),
                input,
                "{label} in {mode:?}"
            );
        }
    }
}

/// A paragraph whose would-be definition touches its colon (`:x`) is prose,
/// and reflows even when kept definition items sit on both sides of it.
#[test]
fn a_paragraph_between_definition_items_still_reflows() {
    let item_a = "A\n:   Aliquam metus eros, pretium sed nulla venenatis.\n";
    let item_c = "C\n:   Duis mollis est eget nibh volutpat, fermentum.\n";
    let input = format!("{item_a}\nB is a paragraph long enough to wrap at forty.\n\n:x\n\n{item_c}");
    let expected = "A\n:   Aliquam metus eros, pretium sed\n    nulla venenatis.\n\nB is a paragraph long enough to wrap at\nforty.\n\n:x\n\nC\n:   Duis mollis est eget nibh volutpat,\n    fermentum.\n";
    let rule = definition_list_rule(ReflowMode::Default);
    assert_eq!(fix_preserving_rendering_under(&rule, &input), expected);
}

/// A definition's later paragraph in a blockquote is prose at the
/// definition's indentation, and reflows keeping it.
#[test]
fn definition_paragraph_in_a_blockquote_reflows_at_its_indentation() {
    let input = "> Term\n> :   Short.\n>\n>     Duis mollis est eget nibh volutpat, fermentum.\n";
    let expected = "> Term\n> :   Short.\n>\n>     Duis mollis est eget nibh\n>     volutpat, fermentum.\n";
    let rule = definition_list_rule(ReflowMode::Default);
    assert_eq!(fix_preserving_rendering_under(&rule, input), expected);
    assert_eq!(fix_under(&rule, expected), expected);
}

/// MkDocs marks definition lists on its own, and a definition reflows there
/// exactly as it does in every other flavor.
#[test]
fn a_definition_reflows_at_its_content_column_under_mkdocs() {
    let input = "Term\n:   Aliquam metus eros, pretium sed nulla venenatis.\n\n    Duis mollis est eget nibh volutpat, fermentum.\n";
    let ctx = LintContext::new(input, MarkdownFlavor::MkDocs, None);
    assert_eq!(
        definition_list_rule(ReflowMode::Default).fix(&ctx).unwrap(),
        "Term\n:   Aliquam metus eros, pretium sed\n    nulla venenatis.\n\n    Duis mollis est eget nibh volutpat,\n    fermentum.\n"
    );
}

fn spl_rule(line_length: usize) -> MD013LineLength {
    MD013LineLength::from_config_struct(MD013Config {
        reflow: true,
        reflow_mode: ReflowMode::SentencePerLine,
        line_length: crate::types::LineLength::from_const(line_length),
        ..Default::default()
    })
}

/// Asserts that `input` is flagged, fixed to exactly `expected`, and that the
/// fixed text is clean and unchanged by a second fix.
fn assert_spl_fix(rule: &MD013LineLength, input: &str, expected: &str) {
    let ctx = LintContext::new(input, MarkdownFlavor::Standard, None);
    assert!(!rule.check(&ctx).unwrap().is_empty(), "should be flagged: {input:?}");
    let fixed = rule.fix(&ctx).unwrap();
    assert_eq!(fixed, expected, "fix output for {input:?}");
    let ctx = LintContext::new(&fixed, MarkdownFlavor::Standard, None);
    assert!(
        rule.check(&ctx).unwrap().is_empty(),
        "fixed text must be clean: {fixed:?}"
    );
    assert_eq!(rule.fix(&ctx).unwrap(), fixed, "fix must be idempotent");
}

/// Asserts that `input` produces no warnings and is left untouched.
fn assert_spl_untouched(rule: &MD013LineLength, input: &str) {
    let ctx = LintContext::new(input, MarkdownFlavor::Standard, None);
    let warnings = rule.check(&ctx).unwrap();
    assert!(warnings.is_empty(), "should not be flagged: {input:?}: {warnings:?}");
    assert_eq!(rule.fix(&ctx).unwrap(), input);
}

#[test]
fn sentence_per_line_joins_single_sentence_wrapped_in_list_item() {
    let rule = spl_rule(0);
    assert_spl_fix(
        &rule,
        "- An item that spans\n  two lines.\n- Another item.\n",
        "- An item that spans two lines.\n- Another item.\n",
    );
    assert_spl_fix(&rule, "* star item\n  wrapped.\n", "* star item wrapped.\n");
    assert_spl_fix(&rule, "+ plus item\n  wrapped.\n", "+ plus item wrapped.\n");
    assert_spl_fix(
        &rule,
        "1. First item\n   wrapped.\n2. Second item\n   wrapped.\n",
        "1. First item wrapped.\n2. Second item wrapped.\n",
    );
    assert_spl_fix(&rule, "10. Tenth item\n    wrapped.\n", "10. Tenth item wrapped.\n");
    assert_spl_fix(&rule, "- [ ] task item\n  wrapped.\n", "- [ ] task item wrapped.\n");
    assert_spl_fix(
        &rule,
        "- three lines\n  of a single\n  sentence.\n",
        "- three lines of a single sentence.\n",
    );
}

#[test]
fn sentence_per_line_joins_wrapped_item_in_loose_nested_and_lazy_lists() {
    let rule = spl_rule(0);
    assert_spl_fix(
        &rule,
        "- First wrapped\n  item.\n\n- Second wrapped\n  item.\n",
        "- First wrapped item.\n\n- Second wrapped item.\n",
    );
    assert_spl_fix(
        &rule,
        "- Outer.\n  - Inner item that\n    wraps.\n",
        "- Outer.\n  - Inner item that wraps.\n",
    );
    assert_spl_fix(
        &rule,
        "- Outer item that\n  wraps\n  - Nested one.\n  - Nested two.\n",
        "- Outer item that wraps\n  - Nested one.\n  - Nested two.\n",
    );
    assert_spl_fix(
        &rule,
        "- Lazy continuation\ncontinues here.\n",
        "- Lazy continuation continues here.\n",
    );
}

#[test]
fn sentence_per_line_still_splits_and_joins_multi_sentence_list_items() {
    let rule = spl_rule(0);
    assert_spl_fix(
        &rule,
        "- First one that spans\n  two lines. Second one.\n",
        "- First one that spans two lines.\n  Second one.\n",
    );
    assert_spl_fix(
        &rule,
        "- Paragraph one that\n  wraps.\n\n  Paragraph two that\n  wraps.\n",
        "- Paragraph one that wraps.\n\n  Paragraph two that wraps.\n",
    );
}

#[test]
fn sentence_per_line_list_item_join_respects_line_length_with_marker() {
    // "- " + "one two three four five." is 2 + 24 = 26 columns.
    let text = "one two three\n  four five.";
    let input = format!("- {text}\n");
    assert_spl_fix(&spl_rule(26), &input, "- one two three four five.\n");
    assert_spl_untouched(&spl_rule(25), &input);

    // A two digit ordered marker is 4 columns wide: 4 + 24 = 28.
    let input = "10. one two three\n    four five.\n";
    assert_spl_fix(&spl_rule(28), input, "10. one two three four five.\n");
    assert_spl_untouched(&spl_rule(27), input);

    // The task checkbox is part of the emitted first line: 6 + 24 = 30.
    let input = "- [ ] one two three\n  four five.\n";
    assert_spl_fix(&spl_rule(30), input, "- [ ] one two three four five.\n");
    assert_spl_untouched(&spl_rule(29), input);

    // Nested item: 2 indent + 2 marker + 24 = 28.
    let input = "- Outer.\n  - one two three\n    four five.\n";
    assert_spl_fix(&spl_rule(28), input, "- Outer.\n  - one two three four five.\n");
    assert_spl_untouched(&spl_rule(27), input);
}

#[test]
fn sentence_per_line_list_item_keeps_hard_breaks_and_structure() {
    let rule = spl_rule(0);
    assert_spl_untouched(&rule, "- first part  \n  second part.\n");
    assert_spl_untouched(&rule, "- first part\\\n  second part.\n");
    assert_spl_fix(
        &rule,
        "- first part  \n  second part that\n  wraps.\n",
        "- first part  \n  second part that wraps.\n",
    );
    // Each run between hard breaks is measured on its own against the limit.
    assert_spl_fix(
        &spl_rule(30),
        "- aaaa bbbb cccc dddd  \n  second part that\n  wraps.\n",
        "- aaaa bbbb cccc dddd  \n  second part that wraps.\n",
    );
    assert_spl_untouched(&rule, "- Item.\n\n  ```text\n  code that\n  wraps\n  ```\n");
    assert_spl_untouched(&rule, "- Item.\n\n  | a | b |\n  |---|---|\n  | 1 | 2 |\n");
    assert_spl_untouched(&rule, "- Outer.\n  - Nested.\n  - Another.\n");
    assert_spl_untouched(&rule, "- One line item.\n- Another one-line item.\n");
}

#[test]
fn sentence_per_line_list_item_join_leaves_unrelated_shapes_alone() {
    let rule = spl_rule(0);
    // A paragraph and a blockquote list item behave as before.
    assert_spl_fix(&rule, "A sentence that\nwraps.\n", "A sentence that wraps.\n");
    assert_spl_fix(&rule, "> - quoted item\n>   wraps.\n", "> - quoted item wraps.\n");
}

#[test]
fn sentence_per_line_list_item_joins_only_runs_that_fit() {
    // Each paragraph is judged on its own: the short one joins, the long one
    // (joined it would be 36 columns) stays wrapped as written.
    let input = "- short\n  run\n\n  aaaa bbbb cccc dddd\n  eeee ffff gggg\n";
    assert_spl_fix(
        &spl_rule(30),
        input,
        "- short run\n\n  aaaa bbbb cccc dddd\n  eeee ffff gggg\n",
    );
    // The same text as plain paragraphs behaves identically.
    assert_spl_fix(
        &spl_rule(30),
        "short\nrun\n\naaaa bbbb cccc dddd\neeee ffff gggg\n",
        "short run\n\naaaa bbbb cccc dddd\neeee ffff gggg\n",
    );
    // Runs between hard breaks are judged on their own as well.
    assert_spl_fix(
        &spl_rule(30),
        "- ab\n  cd  \n  aaaa bbbb cccc dddd\n  eeee ffff gggg\n",
        "- ab cd  \n  aaaa bbbb cccc dddd\n  eeee ffff gggg\n",
    );
    // A list item with only an over-long run is not flagged at all.
    assert_spl_untouched(&spl_rule(30), "- aaaa bbbb cccc dddd\n  eeee ffff gggg\n");
}

#[test]
fn sentence_per_line_list_item_join_counts_the_preserved_hard_break() {
    // "- one two three four five" is 25 columns; the two space hard break
    // that stays on the line makes it 27.
    let input = "- one two three\n  four five  \n  continuation\n";
    assert_spl_fix(&spl_rule(27), input, "- one two three four five  \n  continuation\n");
    assert_spl_untouched(&spl_rule(26), input);
    assert_spl_untouched(&spl_rule(25), input);

    // The backslash is one column.
    let input = "- one two three\n  four five\\\n  continuation\n";
    assert_spl_fix(&spl_rule(26), input, "- one two three four five\\\n  continuation\n");
    assert_spl_untouched(&spl_rule(25), input);

    // The paragraph control.
    let input = "one two three\nfour five  \ncontinuation\n";
    assert_spl_untouched(&spl_rule(23), input);
}

#[test]
fn sentence_per_line_list_item_keeps_over_long_sentence_beside_split_sentences() {
    // The multi-sentence paragraph is split; the other paragraph is one
    // sentence that would be 36 columns joined, so it stays wrapped.
    assert_spl_fix(
        &spl_rule(30),
        "- One. Two.\n\n  aaaa bbbb cccc dddd\n  eeee ffff gggg\n",
        "- One.\n  Two.\n\n  aaaa bbbb cccc dddd\n  eeee ffff gggg\n",
    );
}

#[test]
fn sentence_per_line_list_item_keeps_structure_on_the_marker_line() {
    let rule = spl_rule(80);
    // The marker line holds a heading, a thematic break or a reference
    // definition: it is not prose, so the lines after it never join it.
    for input in [
        "- # Heading\n  Following paragraph\n",
        "- ---\n  Following paragraph\n",
        "- ***\n  Following paragraph\n",
        "- ___\n  Following paragraph\n",
        "- - - -\n  Following paragraph\n",
        "- [ref]: /url\n  text\n",
        "- - [ref]: /url\n    text\n",
        "- 1. [ref]: /url\n     text\n",
        "- > [ref]: /url\n  > text\n",
        "- > # Heading\n  Following paragraph\n",
        "- > [ref]: /url\n  text\n",
        "1. # Heading\n   Following paragraph\n",
    ] {
        assert_spl_untouched(&rule, input);
    }
    // The prose after it is still reflowed on its own.
    for (input, expected) in [
        ("- # Heading\n  One. Two.\n", "- # Heading\n  One.\n  Two.\n"),
        ("- ***\n  One. Two.\n", "- ***\n  One.\n  Two.\n"),
        // `- ---` is a thematic break, not an item holding one, so the text
        // below it is a paragraph of the document and takes no item indent.
        ("- ---\n  One. Two.\n", "- ---\nOne.\nTwo.\n"),
        ("- [ref]: /url\n  One. Two.\n", "- [ref]: /url\n  One.\n  Two.\n"),
        (
            "- - [ref]: /url\n    One. Two.\n",
            "- - [ref]: /url\n    One.\n    Two.\n",
        ),
        (
            "- # Heading\n  A wrapped\n  sentence.\n",
            "- # Heading\n  A wrapped sentence.\n",
        ),
    ] {
        assert_spl_fix(&rule, input, expected);
    }
}

#[test]
fn sentence_per_line_list_item_keeps_other_blocks_on_the_marker_line() {
    let rule = spl_rule(80);
    for input in [
        "- ```\n  code that\n  wraps\n  ```\n",
        "- ```text\n  code\n  ```\n  Following paragraph\n",
        "- <div>\n  text that\n  wraps\n",
        "- | a | b |\n  |---|---|\n  | 1 | 2 |\n",
        "- Title\n  ---\n",
        "- Title\n  ===\n",
        "- Title\n  that wraps\n  ---\n",
    ] {
        assert_spl_untouched(&rule, input);
    }
}

#[test]
fn sentence_per_line_task_item_text_is_a_paragraph_whatever_it_looks_like() {
    let rule = spl_rule(80);
    // A checkbox is inline text, so what follows it cannot open a block.
    for (input, expected) in [
        ("- [ ] # One. Two.\n", "- [ ] # One.\n      Two.\n"),
        ("- [ ] --- One. Two.\n", "- [ ] --- One.\n      Two.\n"),
        ("1. [x] # One. Two.\n", "1. [x] # One.\n       Two.\n"),
        ("- [ ] [ref]: /url is\n  wrapped.\n", "- [ ] [ref]: /url is wrapped.\n"),
        (
            "- [x] --- starts\n  wrapped here.\n",
            "- [x] --- starts wrapped here.\n",
        ),
        ("- [ ] # Heading\n  wrapped.\n", "- [ ] # Heading wrapped.\n"),
        ("- - [ ] # One. Two.\n", "- - [ ] # One.\n  Two.\n"),
        (
            "- - [ ] [ref]: /url is\n    wrapped.\n",
            "- - [ ] [ref]: /url is wrapped.\n",
        ),
    ] {
        assert_spl_fix(&rule, input, expected);
    }
    // Without a checkbox the same text is still a block.
    for input in ["- [ref]: /url\n  wrapped.\n", "- # Heading\n  wrapped.\n"] {
        assert_spl_untouched(&rule, input);
    }
}

#[test]
fn sentence_per_line_item_text_indented_past_the_marker_is_code_not_structure() {
    let rule = spl_rule(80);
    // Five spaces after the marker make the text an indented code block,
    // so a `#` or `---` there is code and opens nothing.
    for input in [
        "-     # code\n  wrapped.\n",
        "-     ---\n  wrapped.\n",
        "- -     # code\n    wrapped.\n",
        "-     # code. Two.\n",
    ] {
        assert_spl_untouched(&rule, input);
    }
}

/// Reflow `input` at width 40 through `MD013::fix`.
fn bare_marker_reflow(input: &str) -> String {
    let rule = MD013LineLength::from_config_struct(MD013Config {
        line_length: crate::types::LineLength::new(40),
        reflow: true,
        ..Default::default()
    });
    let ctx = crate::lint_context::LintContext::new(input, crate::config::MarkdownFlavor::Standard, None);
    rule.fix(&ctx).unwrap()
}

#[test]
fn reflow_leaves_text_under_a_quoted_bare_marker_outside_the_item() {
    // `1.` alone is an empty item and a text line indented short of its content
    // column is a paragraph beside it, so the text is not joined onto the marker.
    assert_eq!(
        bare_marker_reflow("> 1.\n>   This is not in the list at all. It is a long sentence that wraps.\n"),
        "> 1.\n>   This is not in the list at all. It\n>   is a long sentence that wraps.\n"
    );
}

#[test]
fn reflow_keeps_a_nested_bare_marker_apart_from_the_text_below() {
    for (input, expected) in [
        (
            "- 1.\n  This is not in the list at all. It is a long sentence that wraps.\n",
            "- 1.\n  This is not in the list at all. It is\n  a long sentence that wraps.\n",
        ),
        (
            "> - 1.\n>   This is not in the list at all. It is a long sentence that wraps.\n",
            "> - 1.\n>   This is not in the list at all. It\n>   is a long sentence that wraps.\n",
        ),
    ] {
        assert_eq!(bare_marker_reflow(input), expected, "{input:?}");
    }
}

#[test]
fn reflow_does_not_absorb_a_sibling_bare_marker_into_the_paragraph_above() {
    assert_eq!(
        bare_marker_reflow("1.\n   This is not in the list at all. It is a long sentence.\n2.\n"),
        "1.\n   This is not in the list at all. It is\n   a long sentence.\n2.\n"
    );
}

#[test]
fn reflow_keeps_the_first_line_prefix_of_a_quoted_paragraph_under_a_bare_marker() {
    // The first line sits inside the item (three columns past the quote marker);
    // the two lazy lines below it carry the quote's own prefix. Rewrapping under
    // the prefix most lines share would move the first line out of the item.
    let input = "> -\n>    This is not in the list at all. It is a long sentence.\n> tail one\n> tail two\n";
    let output = bare_marker_reflow(input);
    assert_eq!(
        output,
        "> -\n>    This is not in the list at all. It\n>    is a long sentence. tail one tail\n>    two\n"
    );
}

#[test]
fn reflow_keeps_the_first_line_indent_of_a_paragraph_in_a_nested_bare_item() {
    // The first line is inside the inner item; the two lazy lines sit at the outer
    // item's indentation. A shared indent taken from them would move the first
    // line out of the inner item and leave it empty.
    let output = bare_marker_reflow(
        "- 1.\n     This is a long sentence that stays in the inner item.\n  Tail words here.\n  More tail words here.\n",
    );
    assert_eq!(
        output,
        "- 1.\n     This is a long sentence that stays\n     in the inner item. Tail words here.\n     More tail words here.\n"
    );
}

#[test]
fn front_matter_is_skipped_by_default_and_checked_when_enabled() {
    let input = indoc! { r#"---
        title: short
        description: this front matter line is much longer than the limit
        ---

        # Title
    "# };
    let ctx = LintContext::new(input, MarkdownFlavor::Standard, None);

    let default_rule = MD013LineLength::from_config_struct(MD013Config {
        line_length: crate::types::LineLength::new(30),
        ..Default::default()
    });
    assert!(default_rule.check(&ctx).unwrap().is_empty());

    let rule = MD013LineLength::from_config_struct(MD013Config {
        line_length: crate::types::LineLength::new(30),
        front_matter: true,
        ..Default::default()
    });
    let warnings = rule.check(&ctx).unwrap();
    assert_eq!(warnings.len(), 1);
    assert_eq!(warnings[0].line, 3);
    // Wrapping front matter needs `reflow`; without it the line is only reported.
    assert!(warnings[0].fix.is_none());
    assert_eq!(rule.fix(&ctx).unwrap(), input);
}

fn front_matter_rule(limit: usize) -> MD013LineLength {
    MD013LineLength::from_config_struct(MD013Config {
        line_length: crate::types::LineLength::new(limit),
        front_matter: true,
        reflow: true,
        ..Default::default()
    })
}

#[test]
fn front_matter_checks_and_wraps_the_last_word_without_markdown_forgiveness() {
    for (input, limit) in [
        ("---\ntitle: alpha beta gamma delta\n---\n", 25),
        ("+++\ntitle = \"alpha beta gamma delta\"\n+++\n", 30),
        (
            "---\ntitle: short abcdefghijklmnopqrstuvwxyzabcdefghijklmnopqrstuvwxyz\n---\n",
            30,
        ),
    ] {
        let rule = front_matter_rule(limit);
        let ctx = LintContext::new(input, MarkdownFlavor::Standard, None);
        let warnings = rule.check(&ctx).unwrap();
        assert_eq!(warnings.len(), 1, "missing front matter warning for {input:?}");
        assert!(warnings[0].fix.is_some(), "missing wrapping fix for {input:?}");
        let fixed = rule.fix(&ctx).unwrap();
        assert_ne!(fixed, input);
        if input.starts_with("---") {
            let before: serde_json::Value = serde_saphyr::from_str(&front_matter_body(input)).unwrap();
            let after: serde_json::Value = serde_saphyr::from_str(&front_matter_body(&fixed)).unwrap();
            assert_eq!(before, after);
        } else {
            let before: toml::Value = toml::from_str(&front_matter_body(input)).unwrap();
            let after: toml::Value = toml::from_str(&front_matter_body(&fixed)).unwrap();
            assert_eq!(before, after);
        }
        assert_front_matter_idempotent(&rule, &fixed);
    }
}

#[test]
fn front_matter_reports_unwrappable_lines_in_default_and_stern_modes() {
    let input = "---\nabcdefghijklmnopqrstuvwxyzabcdefghijklmnopqrstuvwxyz\n---\n";
    let ctx = LintContext::new(input, MarkdownFlavor::Standard, None);
    for stern in [false, true] {
        let rule = MD013LineLength::from_config_struct(MD013Config {
            line_length: crate::types::LineLength::new(30),
            front_matter: true,
            reflow: true,
            stern,
            ..Default::default()
        });
        let warnings = rule.check(&ctx).unwrap();
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].fix.is_none());
        assert_eq!(rule.fix(&ctx).unwrap(), input);
    }
}

fn fix_front_matter(rule: &MD013LineLength, input: &str) -> String {
    let ctx = LintContext::new(input, MarkdownFlavor::Standard, None);
    rule.fix(&ctx).unwrap()
}

/// The text between the front matter delimiters.
fn front_matter_body(doc: &str) -> String {
    let mut lines = doc.lines();
    let open = lines.next().unwrap();
    let close = if open == "---" { "---" } else { "+++" };
    lines.take_while(|l| *l != close).collect::<Vec<_>>().join("\n")
}

fn assert_front_matter_idempotent(rule: &MD013LineLength, fixed: &str) {
    assert_eq!(fix_front_matter(rule, fixed), fixed, "second pass changed the output");
}

#[test]
fn front_matter_yaml_scalars_are_wrapped_without_changing_values() {
    let input = indoc! {r#"
        ---
        title: a plain scalar that is certainly longer than the limit of forty
        quoted: "a double quoted \"scalar\" that is certainly longer than forty"
        single: 'a single quoted it''s scalar that is certainly longer than forty'
        tags:
          - a list item that is certainly longer than the limit of forty chars
          - name: a mapping inside an item that is longer than the limit of forty
            other: kept
        nested:
          key: a nested value that is certainly longer than the limit of forty
        ---

        # Title
    "#};
    let rule = front_matter_rule(40);
    let fixed = fix_front_matter(&rule, input);
    assert_ne!(fixed, input);

    let before: serde_json::Value = serde_saphyr::from_str(&front_matter_body(input)).unwrap();
    let after: serde_json::Value = serde_saphyr::from_str(&front_matter_body(&fixed)).unwrap();
    assert_eq!(before, after);
    assert!(fixed.ends_with("---\n\n# Title\n"));
    for line in fixed.lines().take_while(|l| *l != "# Title") {
        assert!(line.chars().count() <= 40, "line too long: {line:?}");
    }
    assert_front_matter_idempotent(&rule, &fixed);
}

#[test]
fn front_matter_yaml_leaves_unsafe_values_alone() {
    let input = indoc! {r#"
        ---
        literal: |
          a literal block scalar line that is certainly longer than the limit
        note: |
          key: a literal block line that is certainly longer than the limit of forty
        flow: [a long flow sequence item, another long flow sequence item, third]
        # a comment line that is certainly longer than the limit of forty chars
        unbreakable: https://example.com/a/very/long/url/without/any/spaces/at/all
        ---
    "#};
    let rule = front_matter_rule(40);
    let ctx = LintContext::new(input, MarkdownFlavor::Standard, None);
    let warnings = rule.check(&ctx).unwrap();
    assert!(!warnings.is_empty());
    assert!(warnings.iter().all(|w| w.fix.is_none()));
    assert_eq!(rule.fix(&ctx).unwrap(), input);
}

#[test]
fn front_matter_yaml_wraps_other_values_the_parser_confirms_are_unchanged() {
    let input = indoc! {r#"
        ---
        folded: >
          a folded block scalar line that is certainly longer than the limit
        multi: a plain scalar that already
          continues here and is certainly longer than the limit
        commented: a plain value that is certainly longer than the limit # note
        anchored: &anchor a value that is certainly longer than the limit
        ---
    "#};
    let rule = front_matter_rule(40);
    let fixed = fix_front_matter(&rule, input);
    assert_ne!(fixed, input);
    assert!(
        fixed.contains("limit # note\n"),
        "comment must stay at the end: {fixed}"
    );

    let before: serde_json::Value = serde_saphyr::from_str(&front_matter_body(input)).unwrap();
    let after: serde_json::Value = serde_saphyr::from_str(&front_matter_body(&fixed)).unwrap();
    assert_eq!(before, after);
    assert_front_matter_idempotent(&rule, &fixed);
}

#[test]
fn front_matter_yaml_never_breaks_inside_a_space_run_or_before_an_indicator() {
    let input = "---\nkey: aaaa bbbb  cccc dddd #eeee ffff gggg - hhhh iiii jjjj kkkk llll mmmm\n---\n";
    let rule = front_matter_rule(30);
    let fixed = fix_front_matter(&rule, input);
    // The double space and the comment-looking `#eeee` keep their neighbours.
    let before: serde_json::Value = serde_saphyr::from_str(&front_matter_body(input)).unwrap();
    let after: serde_json::Value = serde_saphyr::from_str(&front_matter_body(&fixed)).unwrap();
    assert_eq!(before, after);
}

#[test]
fn front_matter_toml_strings_and_arrays_are_wrapped_without_changing_values() {
    let input = indoc! {r#"
        +++
        title = "a basic string that is certainly longer than the limit of forty"
        escaped = "tab\there \"quoted\" and a longer tail that goes past the limit"
        tags = ["alpha", "beta", "gamma", "delta", "epsilon", "zeta", "eta", "theta"]
        commented = "a basic string that is certainly longer than the limit" # note
        nested = [[1, 2, 3], [4, 5, 6], ["seven", "eight"], ["nine", "ten", "eleven"]]

        [extra]
        note = "a basic string in a table that is certainly longer than forty chars"
        +++

        # Title
    "#};
    let rule = front_matter_rule(40);
    let fixed = fix_front_matter(&rule, input);
    assert_ne!(fixed, input);
    assert!(
        fixed.contains("\"\"\" # note\n"),
        "comment must stay at the end: {fixed}"
    );

    let before: toml::Value = toml::from_str(&front_matter_body(input)).unwrap();
    let after: toml::Value = toml::from_str(&front_matter_body(&fixed)).unwrap();
    assert_eq!(before, after);
    for line in fixed.lines().take_while(|l| *l != "# Title") {
        assert!(line.chars().count() <= 40, "line too long: {line:?}");
    }
    assert_front_matter_idempotent(&rule, &fixed);
}

#[test]
fn front_matter_toml_leaves_unsafe_values_alone() {
    let input = indoc! {r#"
        +++
        literal = 'a literal string that is certainly longer than the limit of forty'
        inline = { first = "a long inline table value", second = "another long value" }
        multi = """
        a multi-line string whose line is certainly longer than the limit of forty
        """
        open = [
          "a multi-line array element that is certainly longer than the limit",
        ]
        unbreakable = "https://example.com/a/very/long/url/without/any/spaces/at/all"
        +++
    "#};
    let rule = front_matter_rule(40);
    let ctx = LintContext::new(input, MarkdownFlavor::Standard, None);
    let warnings = rule.check(&ctx).unwrap();
    assert!(!warnings.is_empty());
    assert!(warnings.iter().all(|w| w.fix.is_none()));
    assert_eq!(rule.fix(&ctx).unwrap(), input);
}

#[test]
fn front_matter_wrapping_keeps_crlf_line_endings() {
    let input =
        "---\r\ntitle: a plain scalar that is certainly longer than the limit of forty\r\n---\r\n\r\n# Title\r\n";
    let rule = front_matter_rule(40);
    let fixed = fix_front_matter(&rule, input);
    assert_ne!(fixed, input);
    assert!(!fixed.replace("\r\n", "").contains('\n'), "bare LF in {fixed:?}");
    assert!(fixed.ends_with("---\r\n\r\n# Title\r\n"));
}

#[test]
fn front_matter_toml_is_checked_but_not_wrapped_without_reflow() {
    let input = "+++\ndescription = \"this front matter line is much longer than the limit\"\n+++\n\n# Title\n";
    let ctx = LintContext::new(input, MarkdownFlavor::Standard, None);
    let rule = MD013LineLength::from_config_struct(MD013Config {
        line_length: crate::types::LineLength::new(30),
        front_matter: true,
        ..Default::default()
    });
    let warnings = rule.check(&ctx).unwrap();
    assert_eq!(warnings.len(), 1);
    assert_eq!(warnings[0].line, 2);
    assert!(warnings[0].fix.is_none());
    assert_eq!(rule.fix(&ctx).unwrap(), input);

    let default_rule = MD013LineLength::from_config_struct(MD013Config {
        line_length: crate::types::LineLength::new(30),
        ..Default::default()
    });
    assert!(default_rule.check(&ctx).unwrap().is_empty());
}

#[test]
fn frontmatter_direct_inline_config_accepts_all_spellings() {
    for key in ["frontmatter", "front-matter", "front_matter"] {
        for enabled in [false, true] {
            let rule = MD013LineLength::from_config_struct(MD013Config {
                line_length: crate::types::LineLength::new(40),
                front_matter: !enabled,
                ..Default::default()
            });
            let input = format!(
                "---\ndescription: This description is deliberately longer than forty characters.\n---\n\n<!-- rumdl-configure-file {{\"MD013\": {{\"{key}\": {enabled}}}}} -->\n"
            );
            let ctx = LintContext::new(&input, MarkdownFlavor::Standard, None);
            let warnings = rule.check(&ctx).unwrap();
            assert_eq!(warnings.len(), usize::from(enabled), "{key}={enabled}: {warnings:?}");
            if enabled {
                assert_eq!(warnings[0].line, 2);
            }
        }
    }
}

#[test]
fn frontmatter_direct_inline_config_prefers_the_canonical_spelling() {
    for enabled in [false, true] {
        let rule = MD013LineLength::from_config_struct(MD013Config {
            line_length: crate::types::LineLength::new(40),
            front_matter: !enabled,
            ..Default::default()
        });
        let input = format!(
            "---\ndescription: This description is deliberately longer than forty characters.\n---\n\n<!-- rumdl-configure-file {{\"MD013\": {{\"frontmatter\": {enabled}, \"front-matter\": {}, \"front_matter\": {}}}}} -->\n",
            !enabled, !enabled
        );
        let ctx = LintContext::new(&input, MarkdownFlavor::Standard, None);
        assert_eq!(rule.check(&ctx).unwrap().len(), usize::from(enabled));
    }
}

#[test]
fn front_matter_non_finite_numbers_do_not_disable_wrapping() {
    let rule = front_matter_rule(30);
    for number in [".inf", "-.inf", ".nan", ".Inf", ".NaN"] {
        let input = format!("---\nscore: {number}\ntitle: alpha beta gamma delta epsilon zeta eta theta\n---\n");
        let ctx = LintContext::new(&input, MarkdownFlavor::Standard, None);
        let fixed = rule.fix(&ctx).unwrap();
        assert_ne!(fixed, input, "{number} must not disable wrapping unrelated titles");
        assert!(fixed.contains(&format!("score: {number}\n")), "{fixed}");
        assert!(fixed.contains("title: alpha beta gamma delta\n"), "{fixed}");
        assert_front_matter_idempotent(&rule, &fixed);
    }
}

/// Fix `input` in the MkDocs flavor, and require the result to be stable.
fn mkdocs_reflow(input: &str, mode: ReflowMode, line_length: usize) -> String {
    let rule = MD013LineLength::from_config_struct(MD013Config {
        line_length: crate::types::LineLength::new(line_length),
        reflow: true,
        reflow_mode: mode,
        ..Default::default()
    });
    let fix = |text: &str| {
        let ctx = LintContext::new(text, MarkdownFlavor::MkDocs, None);
        rule.fix(&ctx).unwrap()
    };
    let fixed = fix(input);
    assert_eq!(fix(&fixed), fixed, "{mode:?} is not stable for {input:?}");
    fixed
}

/// PyMdown reads this header, so the line stays whole and its body stays below it.
#[test]
fn a_details_header_with_only_a_title_keeps_its_body() {
    for header in ["??? \"Title\"", "???+ \"Title\""] {
        for mode in [ReflowMode::SemanticLineBreaks, ReflowMode::SentencePerLine] {
            assert_eq!(
                mkdocs_reflow(&format!("{header}\n    One. Two.\n"), mode, 80),
                format!("{header}\n    One.\n    Two.\n"),
                "{mode:?}"
            );
            let block = format!("{header}\n\n    /// html | pre\n    One. Two.\n    ///\n");
            assert_eq!(mkdocs_reflow(&block, mode, 80), block, "{mode:?}");
        }
    }
}

/// The HTML block that holds a PyMdown block goes on below it, and its lines are kept.
#[test]
fn html_in_a_list_item_goes_on_below_a_pymdown_block() {
    for (open, close) in [("<pre>", "</pre>"), ("<div>", "</div>"), ("<div markdown>", "</div>")] {
        let block = "    /// details | Info\n    One. Two.\n    ///\n";
        let html = format!("    {open}\n{block}    left\n    right\n    {close}\n");
        assert_eq!(
            mkdocs_reflow(&format!("- One. Two.\n\n{html}"), ReflowMode::SemanticLineBreaks, 80),
            format!("- One.\n    Two.\n\n{html}"),
        );
    }
}

/// Every kind of block a content tab in a list item can hold, and nested tabs.
const TAB_BODIES: [&str; 11] = [
    "One. Two.\nThree.",
    "/// details | One. Two.\nOne. Two.\n///",
    "/// caption\nOne. Two.\n///\n\nOne. Two.",
    "!!! note \"One. Two.\"\n    One. Two.\n\nOne. Two.",
    "One. Two.\n\n| a. B. | b |\n| --- | --- |\n| One. Two. | c |",
    "- One. Two.\n\n    One. Two.\n- Three. Four.\n\nOne. Two.",
    "``` { .py title=\"One. Two.\" }\none. Two.  \n\nthree. Four.\n```",
    "$$\nx. Y.\n$$\n\n> One. Two.\n> Three.",
    "--8<--\none.md\n--8<--\n\n--8<-- \"one.md\"",
    "[one]: https://example.com \"One. Two.\"\n*[A]: One. Two.\n\n{: .one }  ",
    "=== \"One. Two.\"\n\n    One. Two.\n\n=== \"Three. Four.\"\n\n    Three. Four.",
];

fn indented(text: &str, columns: usize) -> String {
    let mut out = String::new();
    for line in text.lines() {
        if !line.is_empty() {
            out.push_str(&" ".repeat(columns));
            out.push_str(line);
        }
        out.push('\n');
    }
    out
}

const TAB_MODES: [ReflowMode; 4] = [
    ReflowMode::Default,
    ReflowMode::Normalize,
    ReflowMode::SemanticLineBreaks,
    ReflowMode::SentencePerLine,
];

/// A content tab in a list item is kept as written, and the text of the item around
/// it is still reflowed.
#[test]
fn a_content_tab_in_a_list_item_is_kept_as_written() {
    for header in ["===", "===!", "===+", "===+!"] {
        for body in TAB_BODIES {
            for gap in ["", "\n"] {
                let tab = format!("    {header} \"One. Two! Three\"\n{gap}{}", indented(body, 8));
                for mode in TAB_MODES {
                    let fix = |first: &str, last: &str| format!("- {first}\n\n{tab}\n    {last}\n- Next.\n");
                    let one = fix("First text. Second text.", "Third text. Fourth text.");
                    let split = fix("First text.\n    Second text.", "Third text.\n    Fourth text.");
                    let expected = match mode {
                        ReflowMode::SemanticLineBreaks | ReflowMode::SentencePerLine => &split,
                        _ => &one,
                    };
                    assert_eq!(&mkdocs_reflow(&one, mode, 80), expected, "{mode:?}");
                }
            }
        }
    }
}

/// The same for lines in HTML that look like a tab. The HTML goes on below them.
#[test]
fn html_in_a_list_item_goes_on_below_a_content_tab() {
    for (open, close) in [("<pre>", "</pre>"), ("<div>", "</div>"), ("<div markdown>", "</div>")] {
        for tab in [
            "    === \"Tab\"\n",
            "    === \"Tab\"\n        One. Two.\n",
            "    === \"Tab\"\n\n        One. Two.\n\n",
            "     === \"Tab\"\n",
            "     === \"Tab\"\n        One. Two.\n",
        ] {
            let html = format!("    {open}\n{tab}    left\n    right\n    {close}\n");
            assert_eq!(
                mkdocs_reflow(&format!("- One. Two.\n\n{html}"), ReflowMode::SemanticLineBreaks, 80),
                format!("- One.\n    Two.\n\n{html}"),
            );
        }
    }
}

/// The same for a tab right below the text, in a nested item, in an admonition and
/// on the line of the marker.
#[test]
fn a_content_tab_is_kept_wherever_the_list_item_holds_it() {
    let tab = "=== \"One. Two\"\n    One. Two.\n    Three.\n=== \"Three. Four\"\n\n    Three. Four.\n";
    for mode in TAB_MODES {
        for source in [
            format!("- Text.\n{}", indented(tab, 4)),
            format!("1. Text.\n    - Text.\n\n{}\n    Text.\n", indented(tab, 8)),
            format!(
                "- Text.\n\n    !!! note\n        Text.\n\n{}\n        Text.\n",
                indented(tab, 8)
            ),
            "- === \"One. Two\"\n\n        One. Two.\n        Three.\n\n    Text.\n".to_string(),
            "- - === \"One. Two\"\n\n            One. Two.\n            Three.\n".to_string(),
        ] {
            assert_eq!(mkdocs_reflow(&source, mode, 80), source, "{mode:?}");
        }
    }
}

/// A tab in an admonition is kept as written, and the text around it is still reflowed.
#[test]
fn text_around_a_content_tab_in_an_admonition_is_reflowed() {
    let tab = "        === \"One. Two\"\n\n            First. Second.\n";
    assert_eq!(
        mkdocs_reflow(
            &format!("- Item. One.\n\n    !!! note\n\n{tab}\n        After. Tab.\n"),
            ReflowMode::SentencePerLine,
            80
        ),
        format!("- Item.\n    One.\n\n    !!! note\n\n{tab}\n        After.\n        Tab.\n"),
    );
}

/// The body of a tab on the line of the marker starts one level past the item, and two
/// levels past it below a blank line. Text short of that is outside the tab.
#[test]
fn text_below_a_content_tab_on_the_marker_line_stays_outside_it() {
    for mode in TAB_MODES {
        for source in [
            "- === \"Tab\"\n    Inside\n  Outside.\n",
            "1. === \"Tab\"\n    Inside\n   Outside.\n",
            "- === \"Tab\"\n    Inside\n\n    Outside.\n",
            "- === \"Tab\"\n\n        Inside\n    Outside.\n",
        ] {
            assert_eq!(mkdocs_reflow(source, mode, 20), source, "{mode:?}");
        }
        assert_eq!(
            mkdocs_reflow("- === \"Tab\"\n\n    Outside.\n    More\n", ReflowMode::Normalize, 20),
            "- === \"Tab\"\n\n    Outside. More\n",
        );
    }
}

/// Text that ends a tab on the line of the marker keeps its indent when it is wrapped, as
/// it would be in the tab any further in.
#[test]
fn wrapped_text_below_a_content_tab_on_the_marker_line_stays_outside_it() {
    for mode in [
        ReflowMode::Default,
        ReflowMode::Normalize,
        ReflowMode::SemanticLineBreaks,
    ] {
        for body in ["<div>text</div>", "Inside", "```\n    x\n    ```"] {
            for (marker, indent) in [("-", "  "), ("1.", "   ")] {
                let head = format!("{marker} === \"Tab\"\n    {body}\n{indent}");
                assert_eq!(
                    mkdocs_reflow(&format!("{head}Text that belongs outside\n"), mode, 20),
                    format!("{head}Text that belongs\n{indent}outside\n"),
                    "{mode:?}"
                );
            }
        }
    }
}

/// A line that is kept on its own below such a tab stays outside it too, and the
/// paragraph after it is wrapped.
#[test]
fn a_kept_line_below_a_content_tab_on_the_marker_line_stays_outside_it() {
    for mode in [
        ReflowMode::Default,
        ReflowMode::Normalize,
        ReflowMode::SemanticLineBreaks,
    ] {
        for line in ["NOTE: Outside.", "::: name", "--8<--"] {
            for (marker, indent) in [("-", "  "), ("1.", "   ")] {
                let head = format!("{marker} === \"Tab\"\n    > Inside\n{indent}{line}\n\n    ");
                assert_eq!(
                    mkdocs_reflow(&format!("{head}Words words words words\n"), mode, 20),
                    format!("{head}Words words\n    words words\n"),
                    "{mode:?} {line}"
                );
            }
        }
    }
}

/// A PyMdown block in a content tab is kept as written, whatever modifiers the tab has.
#[test]
fn a_block_in_a_content_tab_in_html_is_kept_as_written() {
    for header in ["===", "===!", "===+"] {
        for gap in ["", "\n"] {
            let source = format!(
                "<div markdown>\n{header} \"Tab\"\n{gap}    /// html | pre\n\n    One. Two.\n\n    ///\n</div>\n"
            );
            for mode in TAB_MODES {
                assert_eq!(mkdocs_reflow(&source, mode, 80), source, "{mode:?}");
            }
        }
    }
}

/// Text that is no tab header is reflowed.
#[test]
fn text_that_looks_like_a_content_tab_is_reflowed_as_text() {
    assert_eq!(
        mkdocs_reflow("- Text.\n    === Tab\n    More text.\n", ReflowMode::Normalize, 80),
        "- Text. === Tab More text.\n"
    );
}

/// A code span goes on across a line that looks like a tab header, and is not split
/// around it. A backtick in the title of a tab opens no span that hides the tab.
#[test]
fn a_code_span_across_a_line_like_a_content_tab_is_not_split() {
    for indent in ["  ", "    "] {
        for source in [
            format!("- This is `code. More.\n{indent}=== \"Tab\"\n{indent}end` here. Done.\n"),
            format!("- Text.\n\n    A `code. More.\n{indent}=== \"Tab\"\n{indent}end` here. Done.\n"),
        ] {
            for mode in TAB_MODES {
                let fixed = mkdocs_reflow(&source, mode, 80);
                let span = |text: &str| -> String {
                    let words: Vec<_> = text.split('`').nth(1).unwrap().split_whitespace().collect();
                    words.join(" ")
                };
                assert_eq!(span(&fixed), span(&source), "{mode:?}");
                assert!(!fixed.contains("`code.\n"), "{mode:?}: {source:?} became {fixed:?}");
            }
        }
    }
    let tab = "- Text.\n\n    === \"One ` Two\"\n        One. Two ` three. Four.\n";
    for mode in TAB_MODES {
        assert_eq!(mkdocs_reflow(tab, mode, 80), tab, "{mode:?}");
    }
}

/// The header of a tab right below text is not joined into that text outside a list
/// item either.
#[test]
fn a_content_tab_header_right_below_text_is_not_joined() {
    for header in ["===", "===!", "===+"] {
        for (before, indent) in [
            ("", 0),
            ("!!! note\n\n    ", 4),
            ("=== \"Outer\"\n\n    ", 4),
            (": ", 4),
        ] {
            let below = indented(&format!("{header} \"Tab\"\nMore text."), indent);
            let source = format!("{before}Some text.\n{below}");
            for width in [23, 80] {
                assert_eq!(mkdocs_reflow(&source, ReflowMode::Normalize, width), source, "{width}");
            }
        }
    }
}

/// The modes that keep the indentation the author gave the lines under the
/// marker.
const INDENT_KEEPING_MODES: [ReflowMode; 3] = [
    ReflowMode::SemanticLineBreaks,
    ReflowMode::SentencePerLine,
    ReflowMode::SentencePack,
];

/// Python-Markdown ends an item at a paragraph after a blank line that is
/// indented less than four columns, whatever the lines under the marker use.
#[test]
fn mkdocs_list_paragraph_after_a_blank_line_keeps_its_four_column_indent() {
    for between in [
        "",
        "    | A |\n    | - |\n    | b |\n\n",
        "    ```text\n    code\n    ```\n\n",
    ] {
        for (marker, indent) in [("- ", "  "), ("1. ", "   ")] {
            let input = format!(
                "{marker}First paragraph. It\n{indent}continues here.\n\n{between}    Second paragraph. It\n    goes on.\n"
            );
            for mode in [ReflowMode::SemanticLineBreaks, ReflowMode::SentencePerLine] {
                assert_eq!(
                    mkdocs_reflow(&input, mode, 80),
                    format!(
                        "{marker}First paragraph.\n{indent}It continues here.\n\n{between}    Second paragraph.\n    It goes on.\n"
                    ),
                    "{mode:?}"
                );
            }
        }
    }
}

/// A paragraph wraps, and is judged to fit, at the indentation it is written
/// with.
#[test]
fn mkdocs_list_paragraph_wraps_at_the_indent_it_is_written_with() {
    // Two sentences of 14 and 15 columns are 30 joined: they share a line of
    // 32 columns at an indentation of two and not at four.
    assert_eq!(
        mkdocs_reflow(
            "- One two\n  three.\n\n    Aaaa bbbb ccc. Dddd eeee ffff.\n",
            ReflowMode::SentencePack,
            32
        ),
        "- One two three.\n\n    Aaaa bbbb ccc.\n    Dddd eeee ffff.\n"
    );
    // A sentence of 30 columns that does not fit on a line keeps the author's
    // lines, and one of 28 is joined.
    assert_eq!(
        mkdocs_reflow(
            "- One two\n  three.\n\n    Aaaa bbbb cccc dddd eeee\n    ffff.\n",
            ReflowMode::SentencePerLine,
            32
        ),
        "- One two three.\n\n    Aaaa bbbb cccc dddd eeee\n    ffff.\n"
    );
    assert_eq!(
        mkdocs_reflow(
            "- One two\n  three.\n\n    Aaaa bbbb cccc dddd eeee\n    f.\n",
            ReflowMode::SentencePerLine,
            32
        ),
        "- One two three.\n\n    Aaaa bbbb cccc dddd eeee f.\n"
    );
}

/// The lines kept on their own move with the block they open, not with the
/// first paragraph.
#[test]
fn mkdocs_list_marker_lines_after_a_blank_line_keep_their_four_column_indent() {
    for line in ["NOTE: read this.", "--8<-- \"part.md\"", "::: package.module"] {
        for mode in INDENT_KEEPING_MODES {
            let input = format!("- First paragraph\n  goes on.\n\n    {line}\n");
            assert_eq!(
                mkdocs_reflow(&input, mode, 80),
                format!("- First paragraph goes on.\n\n    {line}\n"),
                "{mode:?}"
            );
        }
    }
}

/// Outside the strict flavors a later paragraph is written at the indentation
/// of the first one's lines, where it is the item's as well.
#[test]
fn standard_list_paragraphs_share_the_first_paragraph_indent() {
    let rule = MD013LineLength::from_config_struct(MD013Config {
        reflow: true,
        reflow_mode: ReflowMode::SemanticLineBreaks,
        ..Default::default()
    });
    let input = "- First paragraph. It\n  continues here.\n\n    Second paragraph. More.\n";
    let ctx = LintContext::new(input, MarkdownFlavor::Standard, None);
    assert_eq!(
        rule.fix(&ctx).unwrap(),
        "- First paragraph.\n  It continues here.\n\n  Second paragraph.\n  More.\n"
    );
}

/// A PyMdown block's markers and options are read only on lines of their own,
/// so a block in a list item is kept as written while the prose around it is
/// still reflowed.
#[test]
fn mkdocs_pymdown_block_in_a_list_item_is_kept_as_written() {
    for block in [
        "    /// html | figure#id\n    ![Image](image.png)\n    *Figure 1. A caption.*\n    ///\n",
        "    /// caption\n        attrs: {id: my-id}\n\n    One line  \n    two lines. More.\n    ///\n",
        "    //// details | Title\n    > quote. More.\n\n    - nested\n      item. More.\n\n    /// html | div\n    in. ner.\n    ///\n    ////\n",
        "    /// admonition | Title\n\n    !!! note\n        Body one\n        two. More.\n\n    ///\n",
        "    /// details | Title\n    ---\n    Body one\n    two. More.\n    ///\n",
        "    /// html | pre\n    /// details | Title\n    Body one\n    two. More.\n    ///\n",
    ] {
        for mode in [ReflowMode::SemanticLineBreaks, ReflowMode::SentencePerLine] {
            let input = format!("1. First paragraph. It\n   goes on.\n\n{block}\n    After it. More.\n");
            assert_eq!(
                mkdocs_reflow(&input, mode, 80),
                format!("1. First paragraph.\n   It goes on.\n\n{block}\n    After it.\n    More.\n"),
                "{mode:?}"
            );
        }
        let input = format!("1. First paragraph\n    goes on.\n\n{block}\n    After\n    it.\n");
        assert_eq!(
            mkdocs_reflow(&input, ReflowMode::Normalize, 80),
            format!("1. First paragraph goes on.\n\n{block}\n    After it.\n")
        );
    }
}

/// The renderer reads a block marker less than four columns into an item before it
/// reads the list, so the item ends there. Text below the block is not moved to four
/// columns, where it would be a code sample.
#[test]
fn mkdocs_pymdown_marker_short_of_four_columns_ends_the_list_item() {
    let block = "  /// details | Info\n  Body\n  two.\n  ///\n";
    for (list, fixed) in [
        ("- First\n  paragraph.\n", "- First paragraph.\n"),
        ("1. First\n   paragraph.\n", "1. First paragraph.\n"),
    ] {
        for block in [block.to_string(), block.replace("  ", "   ")] {
            let after = if block.starts_with("   ") {
                "   After."
            } else {
                "  After."
            };
            assert_eq!(
                mkdocs_reflow(&format!("{list}{block}{after}\n"), ReflowMode::Normalize, 80),
                format!("{fixed}{block}{after}\n")
            );
        }
    }
    // The container of a nested item starts at four columns.
    let nested = block.replace("  ", "      ");
    assert_eq!(
        mkdocs_reflow(
            &format!("- a\n\n    - First\n      paragraph.\n{nested}      After.\n"),
            ReflowMode::Normalize,
            80
        ),
        format!("- a\n\n    - First paragraph.\n{nested}      After.\n")
    );
    // A block opened in the item does not end it with its closing marker, nor does
    // a marker in a code sample.
    for own in [
        "- /// details | Info\n  Body\n  two.\n  ///\n\n    After\n    it.\n",
        "- /// details | Info\n  ```\n  /// details\n  ```\n  ///\n\n    After\n    it.\n",
    ] {
        assert_eq!(
            mkdocs_reflow(own, ReflowMode::Normalize, 80),
            own.replace("After\n    it.", "After it.")
        );
    }
}

/// A PyMdown block in a footnote is kept as written, wherever the note's own
/// text starts, and that text is still reflowed.
#[test]
fn mkdocs_pymdown_block_in_a_footnote_is_kept_as_written() {
    for block in [
        "    /// details | Title\n    Body one\n    two. More.\n    ///\n",
        "    /// html | pre\n    # Body one\n    two. More.\n    ///\n",
        "    /// caption\n        attrs: {id: my-id}\n\n    One line  \n    two lines. More.\n\n    Three. Four.\n\n    ///\n",
    ] {
        for mode in [ReflowMode::SemanticLineBreaks, ReflowMode::SentencePerLine] {
            for (note, fixed) in [
                ("\n", "\n"),
                (" Note. It\n    goes on.\n", " Note.\n    It goes on.\n"),
                (" Note. It\n    goes on.\n\n", " Note.\n    It goes on.\n\n"),
            ] {
                assert_eq!(
                    mkdocs_reflow(
                        &format!("Text[^a].\n\n[^a]:{note}{block}\n    After it. More.\n\nEnd. More.\n"),
                        mode,
                        80
                    ),
                    format!("Text[^a].\n\n[^a]:{fixed}{block}\n    After it.\n    More.\n\nEnd.\nMore.\n"),
                    "{mode:?}"
                );
            }
        }
    }
}

/// A PyMdown block in an admonition's body is kept as written too, and the
/// text around it stays in the admonition.
#[test]
fn mkdocs_pymdown_block_in_an_admonition_is_kept_as_written() {
    let block =
        "    /// html | figure#id\n    ![Image](image.png)  \n    *Figure 1. A caption.*\n\n    More. Text.\n    ///\n";
    let nested = block.replace("    ", "        ");
    for mode in [ReflowMode::SemanticLineBreaks, ReflowMode::SentencePerLine] {
        assert_eq!(
            mkdocs_reflow(
                &format!(
                    "- Item. It\n  goes on.\n\n    !!! note\n\n        Body. More.\n\n{nested}\n        Tail. End.\n"
                ),
                mode,
                80
            ),
            format!(
                "- Item.\n  It goes on.\n\n    !!! note\n\n        Body.\n        More.\n\n{nested}\n        Tail.\n        End.\n"
            ),
            "{mode:?}"
        );
        // Text between two blocks stays between them.
        assert_eq!(
            mkdocs_reflow(
                &format!("- Item. It\n  goes on.\n\n    !!! note\n\n{nested}\n        Mid. Text.\n\n{nested}"),
                mode,
                80
            ),
            format!("- Item.\n  It goes on.\n\n    !!! note\n\n{nested}\n        Mid.\n        Text.\n\n{nested}"),
            "{mode:?}"
        );
        // The block's edges get no blank line that the source does not have.
        assert_eq!(
            mkdocs_reflow(
                &format!("- Item. It\n  goes on.\n\n    !!! note\n{nested}        Tail. End.\n"),
                mode,
                80
            ),
            format!("- Item.\n  It goes on.\n\n    !!! note\n{nested}        Tail.\n        End.\n"),
            "{mode:?}"
        );
        // A marker inside an indented code sample is code.
        let code = "            mod m {\n            /// details\n            fn f() {}\n";
        assert_eq!(
            mkdocs_reflow(&format!("- Item. It\n  goes on.\n\n    !!! note\n\n{code}"), mode, 80),
            format!("- Item.\n  It goes on.\n\n    !!! note\n\n{code}"),
            "{mode:?}"
        );
        // Python-Markdown reads text that touches the block as one paragraph with
        // it, so that text is left as written.
        assert_eq!(
            mkdocs_reflow(
                &format!("!!! note\n\n    Body. More.\n{block}\n    Tail. End.\n"),
                mode,
                80
            ),
            format!("!!! note\n\n    Body. More.\n{block}\n    Tail.\n    End.\n"),
            "{mode:?}"
        );
    }
}

/// `///` marks a block in the MkDocs flavor only.
#[test]
fn slashes_in_a_list_item_are_prose_outside_mkdocs() {
    let rule = MD013LineLength::from_config_struct(MD013Config {
        reflow: true,
        reflow_mode: ReflowMode::SemanticLineBreaks,
        ..Default::default()
    });
    let ctx = LintContext::new("- Item.\n\n  /// html\n  text\n  ///\n", MarkdownFlavor::Standard, None);
    assert_eq!(rule.fix(&ctx).unwrap(), "- Item.\n\n  /// html text ///\n");
}

/// A line holding only `>` is code, or an empty line of a quote. It is not a
/// blank line, so reflowing the item keeps it.
#[test]
fn a_lone_quote_marker_in_an_item_is_kept() {
    let code = "    ```text\n    > first\n    >\n    > last\n\n    >\n    end\n    ```\n";
    let indented = "        > first\n        >\n        > last\n";
    let admonition = format!("    !!! note\n\n{indented}");
    for mode in [ReflowMode::SemanticLineBreaks, ReflowMode::SentencePerLine] {
        for body in [code, indented, &admonition] {
            assert_eq!(
                mkdocs_reflow(&format!("- Item. It\n  goes on.\n\n{body}\n    Tail. End.\n"), mode, 80),
                format!("- Item.\n  It goes on.\n\n{body}\n    Tail.\n    End.\n"),
                "{mode:?}"
            );
        }
        let rule = MD013LineLength::from_config_struct(MD013Config {
            reflow: true,
            reflow_mode: mode,
            ..Default::default()
        });
        for body in [
            "\n  ```text\n  > first\n  >\n  > last\n  ```\n",
            // An empty quote ends the paragraph, inside the item or below it.
            "  >\n\n  Tail.\n",
            ">\n\n  Tail.\n",
        ] {
            let source = format!("- Item. It\n  goes on.\n{body}");
            let ctx = LintContext::new(&source, MarkdownFlavor::Standard, None);
            assert_eq!(
                rule.fix(&ctx).unwrap(),
                format!("- Item.\n  It goes on.\n{body}"),
                "{mode:?}"
            );
        }
    }
}

/// An empty quote in an admonition or a tab ends the paragraph above it.
#[test]
fn a_lone_quote_marker_in_a_container_body_is_kept() {
    for mode in [
        ReflowMode::Normalize,
        ReflowMode::SemanticLineBreaks,
        ReflowMode::SentencePerLine,
        ReflowMode::SentencePack,
    ] {
        for header in ["!!! note", "??? note", "=== \"Tab\""] {
            for body in [
                "    Other. More.\n    >\n",
                "    Other.\n    More.\n    >\n    Next. Last.\n",
            ] {
                let source = format!("{header}\n\n{body}");
                assert_eq!(mkdocs_reflow(&source, mode, 80), source, "{mode:?}");
            }
        }
    }
    let body = "    !!! note\n\n        Other. More.\n        >\n";
    assert_eq!(
        mkdocs_reflow(&format!("- One. Two.\n\n{body}"), ReflowMode::SemanticLineBreaks, 80),
        format!("- One.\n    Two.\n\n{body}")
    );
}

#[test]
fn a_no_break_space_on_a_code_line_in_an_item_is_kept() {
    let code = "    ```text\n    a\n    \u{a0}\n    b\n    ```\n";
    for mode in [ReflowMode::SemanticLineBreaks, ReflowMode::SentencePerLine] {
        assert_eq!(
            mkdocs_reflow(&format!("- Item. It\n  goes on.\n\n{code}"), mode, 80),
            format!("- Item.\n  It goes on.\n\n{code}"),
            "{mode:?}"
        );
    }
}

/// The same line inside a PyMdown block belongs to the block.
#[test]
fn a_lone_quote_marker_in_a_pymdown_block_in_an_item_is_kept() {
    let block = "    /// html | pre\n    > first\n    >\n    > last\n    ///\n";
    for mode in [ReflowMode::SemanticLineBreaks, ReflowMode::SentencePerLine] {
        assert_eq!(
            mkdocs_reflow(&format!("- Item. It\n  goes on.\n\n{block}"), mode, 80),
            format!("- Item.\n  It goes on.\n\n{block}"),
            "{mode:?}"
        );
    }
}

/// Prose that starts with slashes is not made a PyMdown block marker, neither by
/// joining the rest of a marker to them nor by ending the line after one.
#[test]
fn mkdocs_reflow_keeps_pymdown_markers_below_text() {
    for text in [
        // A block right below text, which joining the lines would dissolve.
        "/// Example text\n/// details\nOne. Two.\n///\n",
        "Example text\n/// details\nOne. Two.\n///\n",
        // Text for its indent, which a smaller one would turn into a block.
        "/// simple text\n    /// details\n\nBody. Text.\n\n///\n",
        "Simple text here\n    /// details\n\nBody. Text.\n\n///\n",
    ] {
        let item: String = std::iter::once("- Item\n\n".to_string())
            .chain(text.split_inclusive('\n').map(|line| match line {
                "\n" => line.to_string(),
                _ => format!("    {line}"),
            }))
            .collect();
        for input in [text.to_string(), item] {
            let markers = |text: &str| -> Vec<String> {
                text.lines()
                    .filter(|line| {
                        let line = line.trim();
                        crate::utils::pymdown_blocks::is_block_open(line)
                            || crate::utils::pymdown_blocks::is_block_close(line)
                    })
                    .map(str::to_string)
                    .collect()
            };
            for width in [15, 80] {
                let fixed = mkdocs_reflow(&input, ReflowMode::Normalize, width);
                assert_eq!(markers(&fixed), markers(&input), "{input:?} became {fixed:?}");
            }
        }
    }
}

/// The renderer reads a marker in front of a closing tag, so joining it to the text above
/// would dissolve the block.
#[test]
fn a_pymdown_marker_before_a_closing_tag_is_kept_below_text() {
    for source in [
        "<div markdown>\n\nFirst line\n/// details</div>\n\nOne. Two.\n\n///\n",
        "<div markdown>\n\n/// details\n\nFirst line\n///</div>\n",
        "- Item\n\n    <div markdown>\n\n    First line\n    /// details</div>\n\n    One.\n\n    ///\n",
    ] {
        for width in [15, 80] {
            assert_eq!(mkdocs_reflow(source, ReflowMode::Normalize, width), source);
        }
    }
}

#[test]
fn mkdocs_prose_with_slashes_does_not_become_a_pymdown_block() {
    for (text, mode, width) in [
        ("/// html\n| pre\n\nOne.\n", ReflowMode::Normalize, 80),
        ("/// details about this topic.\n", ReflowMode::Normalize, 14),
        ("Some text and /// details about it here.\n", ReflowMode::Normalize, 14),
        ("Some text and ///\nmore of it here now.\n", ReflowMode::Normalize, 13),
    ] {
        for indent in ["", "    "] {
            let item = if indent.is_empty() { "" } else { "- Item\n\n" };
            let body: String = text
                .split_inclusive('\n')
                .map(|line| {
                    if line == "\n" {
                        line.to_string()
                    } else {
                        format!("{indent}{line}")
                    }
                })
                .collect();
            let input = format!("{item}{body}");
            let fixed = mkdocs_reflow(&input, mode, width + indent.len());
            assert!(
                !fixed.lines().any(|line| {
                    crate::utils::pymdown_blocks::is_block_open(line)
                        || crate::utils::pymdown_blocks::is_block_close(line)
                }),
                "{input:?} became {fixed:?}"
            );
        }
    }
    // Prose around the same words is still wrapped.
    assert_eq!(
        mkdocs_reflow("Some text /// and more of it.\n", ReflowMode::Normalize, 18),
        "Some text /// and\nmore of it.\n"
    );
}

#[test]
fn reflow_keeps_a_paragraph_after_code_in_an_outer_item() {
    let rule = MD013LineLength::from_config_struct(MD013Config {
        reflow: true,
        reflow_mode: ReflowMode::SemanticLineBreaks,
        ..Default::default()
    });
    for flavor in [
        MarkdownFlavor::Standard,
        MarkdownFlavor::MkDocs,
        MarkdownFlavor::MDX,
        MarkdownFlavor::Pandoc,
        MarkdownFlavor::Quarto,
        MarkdownFlavor::Obsidian,
        MarkdownFlavor::Kramdown,
        MarkdownFlavor::MyST,
    ] {
        let item = "1.  Step:\n    - first\n    - second\n\n    ```sh\n    echo hi\n    ```\n\n";
        let content = format!("{item}    After the code:\n    it continues.\n");
        let ctx = LintContext::new(&content, flavor, None);
        let fixed = rule.fix(&ctx).unwrap();
        assert_eq!(
            fixed,
            format!("{item}    After the code: it continues.\n"),
            "{flavor:?}"
        );

        // Already one sentence per line, so there is nothing to report.
        let content = format!("{item}    One sentence.\n    Another one.\n");
        let ctx = LintContext::new(&content, flavor, None);
        assert!(rule.check(&ctx).unwrap().is_empty(), "{flavor:?}");
    }
}
