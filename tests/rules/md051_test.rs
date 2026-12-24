use rumdl_lib::lint_context::LintContext;
use rumdl_lib::rule::Rule;
use rumdl_lib::rules::MD051LinkFragments;
use rumdl_lib::utils::anchor_styles::AnchorStyle;

#[test]
fn test_valid_link_fragment() {
    // Test internal link (fragment only) - should validate against current document
    let ctx = LintContext::new(
        "# Test Heading\n\nThis is a [link](#test-heading) to the heading.",
        rumdl_lib::config::MarkdownFlavor::Standard,
        None,
    );
    let rule = MD051LinkFragments::new();
    let result = rule.check(&ctx).unwrap();
    assert!(result.is_empty());
}

#[test]
fn test_heading_below_front_matter_holding_a_tag_is_a_target() {
    // A tag inside front matter opens no HTML block over the document below it,
    // so the setext heading after the front matter is a link target.
    let rule = MD051LinkFragments::new();
    let content = "---\nhtml: |\n\n  <span>\n---\nTitle\n===\n\n[link](#title) and [other](#missing)\n";
    let ctx = LintContext::new(content, rumdl_lib::config::MarkdownFlavor::Standard, None);
    let messages: Vec<_> = rule.check(&ctx).unwrap().into_iter().map(|w| w.message).collect();
    assert_eq!(messages.len(), 1, "{messages:?}");
    assert!(messages[0].contains("#missing"), "{messages:?}");
}

#[test]
fn test_invalid_link_fragment() {
    // Test internal link with wrong fragment - should flag as invalid
    let ctx = LintContext::new(
        "# Test Heading\n\nThis is a [link](#wrong-heading) to the heading.",
        rumdl_lib::config::MarkdownFlavor::Standard,
        None,
    );
    let rule = MD051LinkFragments::new();
    let result = rule.check(&ctx).unwrap();
    assert_eq!(result.len(), 1);
}

#[test]
fn test_multiple_headings() {
    // Test internal links to multiple headings
    let ctx = LintContext::new(
        "# First Heading\n\n## Second Heading\n\n[Link 1](#first-heading)\n[Link 2](#second-heading)",
        rumdl_lib::config::MarkdownFlavor::Standard,
        None,
    );
    let rule = MD051LinkFragments::new();
    let result = rule.check(&ctx).unwrap();
    assert!(result.is_empty());
}

#[test]
fn test_special_characters() {
    // Test internal link with special characters in heading
    let ctx = LintContext::new(
        "# Test & Heading!\n\nThis is a [link](#test--heading) to the heading.",
        rumdl_lib::config::MarkdownFlavor::Standard,
        None,
    );
    let rule = MD051LinkFragments::new();
    let result = rule.check(&ctx).unwrap();
    // "Test & Heading!" should become "test--heading" (& becomes -- per GitHub spec, ! removed)
    // So the link to #test--heading should be VALID and no warnings should be generated
    assert_eq!(result.len(), 0);
}

#[test]
fn test_no_fragments() {
    let ctx = LintContext::new(
        "# Test Heading\n\nThis is a [link](https://example.com) without fragment.",
        rumdl_lib::config::MarkdownFlavor::Standard,
        None,
    );
    let rule = MD051LinkFragments::new();
    let result = rule.check(&ctx).unwrap();
    assert!(result.is_empty());
}

#[test]
fn test_empty_content() {
    let ctx = LintContext::new("", rumdl_lib::config::MarkdownFlavor::Standard, None);
    let rule = MD051LinkFragments::new();
    let result = rule.check(&ctx).unwrap();
    assert!(result.is_empty());
}

#[test]
fn test_multiple_invalid_fragments() {
    // Test multiple internal links with invalid fragments
    let ctx = LintContext::new(
        "# Test Heading\n\n[Link 1](#wrong1)\n[Link 2](#wrong2)",
        rumdl_lib::config::MarkdownFlavor::Standard,
        None,
    );
    let rule = MD051LinkFragments::new();
    let result = rule.check(&ctx).unwrap();
    assert_eq!(result.len(), 2);
}

#[test]
fn test_case_sensitivity() {
    let ctx = LintContext::new(
        r#"
# My Heading

[Valid Link](#my-heading)
[Valid Link Different Case](#MY-HEADING)
"#,
        rumdl_lib::config::MarkdownFlavor::Standard,
        None,
    );

    let rule = MD051LinkFragments::new();
    let result = rule.check(&ctx);
    assert!(result.is_ok());
    let warnings = result.unwrap();

    // Our implementation performs case-insensitive matching for fragments
    assert_eq!(0, warnings.len());

    // Note: this behavior is consistent with most Markdown parsers including
    // GitHub and CommonMark, which treat fragments as case-insensitive
}

#[test]
fn test_complex_heading_structures() {
    // Test internal links with various heading styles (ATX and Setext)
    let ctx = LintContext::new(
        "# Heading 1\n\nSome text\n\nHeading 2\n-------\n\n### Heading 3\n\n[Link to 1](#heading-1)\n[Link to 2](#heading-2)\n[Link to 3](#heading-3)\n[Link to missing](#heading-4)",
        rumdl_lib::config::MarkdownFlavor::Standard,
        None,
    );
    let rule = MD051LinkFragments::new();

    let result = rule.check(&ctx).unwrap();

    // Only the missing heading should be flagged
    assert_eq!(result.len(), 1);

    // Test with special characters in headings/links
    let ctx = LintContext::new(
        "# Heading & Special! Characters\n\n[Link](#heading--special-characters)\n[Bad Link](#heading-special-characters-bad)",
        rumdl_lib::config::MarkdownFlavor::Standard,
        None,
    );
    let result = rule.check(&ctx).unwrap();

    // Only the invalid fragment should fail
    assert_eq!(result.len(), 1);
}

#[test]
fn test_heading_id_generation() {
    let ctx = LintContext::new(
        r#"
# Heading 1

[Link with space](#heading-1)
[Link with underscore](#heading-1)
[Link with multiple hyphens](#heading-1)
"#,
        rumdl_lib::config::MarkdownFlavor::Standard,
        None,
    );

    let rule = MD051LinkFragments::new();
    let result = rule.check(&ctx);
    assert!(result.is_ok());
    let warnings = result.unwrap();

    // All links are valid with our improved heading ID generation,
    // which now follows GitHub's algorithm more closely
    assert_eq!(0, warnings.len());
}

#[test]
fn test_heading_to_fragment_edge_cases() {
    let ctx = LintContext::new(
        "# Heading\n\n# Heading\n\n[Link 1](somepath#heading)\n[Link 2](somepath#heading-1)",
        rumdl_lib::config::MarkdownFlavor::Standard,
        None,
    );
    let rule = MD051LinkFragments::new();

    let result = rule.check(&ctx).unwrap();
    // Cross-file links should be ignored, so no warnings expected
    assert_eq!(result.len(), 0);

    // Test headings with only special characters
    let ctx = LintContext::new(
        "# @#$%^\n\n[Link](somepath#)",
        rumdl_lib::config::MarkdownFlavor::Standard,
        None,
    );
    let result = rule.check(&ctx).unwrap();
    assert_eq!(result.len(), 0);

    // Test mixed internal/external links
    let ctx = LintContext::new(
        "# Heading\n\n[Internal](somepath#heading)\n[External](https://example.com#heading)",
        rumdl_lib::config::MarkdownFlavor::Standard,
        None,
    );
    let result = rule.check(&ctx).unwrap();
    assert_eq!(result.len(), 0);
}

#[test]
fn test_fragment_in_code_blocks() {
    let ctx = LintContext::new(
        "# Real Heading\n\n```markdown\n# Fake Heading\n[Link](somepath#fake-heading)\n```\n\n[Link](somepath#real-heading)",
        rumdl_lib::config::MarkdownFlavor::Standard,
        None,
    );
    let rule = MD051LinkFragments::new();

    let result = rule.check(&ctx).unwrap();
    println!("Result has {} warnings", result.len());
    for (i, warning) in result.iter().enumerate() {
        println!("Warning {}: line {}, message: {}", i, warning.line, warning.message);
    }

    // With our improved implementation, code blocks are ignored
    assert_eq!(result.len(), 0);

    // Test headings in code blocks (should be ignored)
    let ctx = LintContext::new(
        "```markdown\n# Code Heading\n```\n\n[Link](#code-heading)",
        rumdl_lib::config::MarkdownFlavor::Standard,
        None,
    );
    let result = rule.check(&ctx).unwrap();
    println!("Second test has {} warnings", result.len());
    for (i, warning) in result.iter().enumerate() {
        println!("Warning {}: line {}, message: {}", i, warning.line, warning.message);
    }

    // Headings in code blocks should be ignored and the link should fail
    assert_eq!(result.len(), 1);
}

#[test]
fn test_fragment_with_complex_content() {
    let ctx = LintContext::new(
        r#"
# Heading with **bold** and *italic*

[Link to heading](#heading-with-bold-and-italic)
"#,
        rumdl_lib::config::MarkdownFlavor::Standard,
        None,
    );

    let rule = MD051LinkFragments::new();
    let result = rule.check(&ctx);
    assert!(result.is_ok());
    let warnings = result.unwrap();

    // The implementation correctly handles formatting in headings
    // by stripping it when generating fragments, so the link should match
    assert_eq!(
        0,
        warnings.len(),
        "Link should correctly match the heading with stripped formatting"
    );
}

#[test]
fn test_nested_formatting_in_fragments() {
    let ctx = LintContext::new(
        r#"
# Heading with **bold *italic* text**

[Link to heading](#heading-with-bold-italic-text)
"#,
        rumdl_lib::config::MarkdownFlavor::Standard,
        None,
    );

    let rule = MD051LinkFragments::new();
    let result = rule.check(&ctx);
    assert!(result.is_ok());
    let warnings = result.unwrap();

    // Test that nested formatting is correctly handled
    assert_eq!(
        0,
        warnings.len(),
        "Link should match heading with nested bold and italic formatting"
    );
}

#[test]
fn test_multiple_formatting_styles() {
    let ctx = LintContext::new(
        r#"
# Heading with _underscores_ and **asterisks** mixed

[Link to heading](#heading-with-underscores-and-asterisks-mixed)
"#,
        rumdl_lib::config::MarkdownFlavor::Standard,
        None,
    );

    let rule = MD051LinkFragments::new();
    let result = rule.check(&ctx);
    assert!(result.is_ok());
    let warnings = result.unwrap();

    // Test that different styles of formatting are handled correctly
    assert_eq!(
        0,
        warnings.len(),
        "Link should match heading with mixed formatting styles"
    );
}

#[test]
fn test_complex_nested_formatting() {
    let ctx = LintContext::new(
        r#"
# **Bold** with *italic* and `code` and [link](https://example.com)

[Link to heading](#bold-with-italic-and-code-and-link)
"#,
        rumdl_lib::config::MarkdownFlavor::Standard,
        None,
    );

    let rule = MD051LinkFragments::with_anchor_style(AnchorStyle::KramdownGfm);
    let result = rule.check(&ctx);
    assert!(result.is_ok());
    let warnings = result.unwrap();

    // Test that complex mixed formatting is handled correctly
    assert_eq!(0, warnings.len(), "Link should match heading with complex formatting");
}

#[test]
fn test_formatting_edge_cases() {
    let ctx = LintContext::new(
        r#"
# Heading with a**partial**bold and *italic with **nested** formatting*

[Link to partial bold](#heading-with-apartialbold-and-italic-with-nested-formatting)
[Link to nested formatting](#heading-with-apartialbold-and-italic-with-nested-formatting)
"#,
        rumdl_lib::config::MarkdownFlavor::Standard,
        None,
    );

    let rule = MD051LinkFragments::new();
    let result = rule.check(&ctx);
    assert!(result.is_ok());
    let warnings = result.unwrap();

    // This test may require adjustments based on expected behavior
    // The implementation should consistently generate the same fragment ID
    // Note: first link should be correct when partial bold is properly stripped
    assert!(
        warnings.len() <= 1,
        "At least one link should match the heading with partial formatting"
    );
}

#[test]
fn test_performance_md051() {
    let mut content = String::with_capacity(50_000);

    // Add 50 headings
    for i in 0..50 {
        content.push_str(&format!("# Heading {i}\n\n"));
        content.push_str("Some content paragraph with details about this section.\n\n");

        // Add some subheadings
        if i % 3 == 0 {
            content.push_str(&format!("## Subheading {i}.1\n\n"));
            content.push_str("Subheading content with more details.\n\n");
            content.push_str(&format!("## Subheading {i}.2\n\n"));
            content.push_str("More subheading content here.\n\n");
        }
    }

    // Add links section
    content.push_str("# Links Section\n\n");

    // Add 100 links, some valid, some invalid. MD051 only validates fragment-only
    // links (those starting with `#`); links with a path component are treated as
    // external and skipped, so the test URLs must omit the path.
    for i in 0..100 {
        if i % 3 == 0 {
            content.push_str(&format!("[Link to invalid heading](#heading-{})\n", i + 100));
        } else {
            content.push_str(&format!("[Link to heading {}](#heading-{})\n", i % 50, i % 50));
        }
    }

    // Measure performance
    let start = std::time::Instant::now();
    let rule = MD051LinkFragments::new();
    let ctx = LintContext::new(&content, rumdl_lib::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    let duration = start.elapsed();

    println!(
        "MD051 check duration: {:?} for content length {}",
        duration,
        content.len()
    );
    println!("Found {} invalid fragments", result.len());

    // We expect about 1/3 of the 100 links to be invalid (those where i % 3 == 0)
    assert!(result.len() >= 30);
    assert!(result.len() <= 40);
}

#[test]
fn test_inline_code_spans() {
    let ctx = LintContext::new(
        "# Real Heading\n\nThis is a real link: [Link](somepath#real-heading)\n\nThis is a code example: `[Example](#missing-section)`",
        rumdl_lib::config::MarkdownFlavor::Standard,
        None,
    );
    let rule = MD051LinkFragments::new();

    let result = rule.check(&ctx).unwrap();

    // We should only have 0 warnings - the link in inline code should be ignored
    assert_eq!(result.len(), 0, "Link in inline code span should be ignored");

    // Test with multiple code spans and mix of valid and invalid links
    let ctx = LintContext::new(
        "# Heading One\n\n`[Invalid](#missing)` and [Valid](#heading-one) and `[Another Invalid](#nowhere)`",
        rumdl_lib::config::MarkdownFlavor::Standard,
        None,
    );
    let result = rule.check(&ctx).unwrap();

    // Only the valid link should be checked, the ones in code spans should be ignored
    assert_eq!(result.len(), 0, "Only links outside code spans should be checked");

    // Test with a fragment link in inline code followed by a real invalid link
    let ctx = LintContext::new(
        "# Heading One\n\n`[Example](#missing-section)` and [Invalid Link](#section-two)",
        rumdl_lib::config::MarkdownFlavor::Standard,
        None,
    );

    // Debug: Let's check what the LintContext contains
    println!("=== Test 3 Debug ===");
    println!("Content: {:?}", ctx.content);
    println!("Line count: {}", ctx.lines.len());
    for (i, line_info) in ctx.lines.iter().enumerate() {
        println!(
            "Line {}: content='{}', in_code_block={}, byte_offset={}",
            i,
            line_info.content(ctx.content),
            line_info.in_code_block,
            line_info.byte_offset
        );
        if let Some(heading) = &line_info.heading {
            println!("  Has heading: level={}, text='{}'", heading.level, heading.text);
        }
    }

    let result = rule.check(&ctx).unwrap();

    // Debug output
    println!("Test 3 - Result count: {}", result.len());
    for (i, warning) in result.iter().enumerate() {
        println!(
            "Warning {}: line {}, col {}, message: {}",
            i, warning.line, warning.column, warning.message
        );
    }

    // Only the real invalid link should be caught
    assert_eq!(result.len(), 1, "Only real invalid links should be caught");
    assert_eq!(result[0].line, 3, "Warning should be on line 3");
    assert!(
        result[0].message.contains("section-two"),
        "Warning should be about 'section-two'"
    );
}

#[test]
fn test_readme_fragments() {
    let content = r#"# rumdl - A high-performance Markdown linter, written in Rust

## Table of Contents

- [rumdl - A high-performance Markdown linter, written in Rust](#rumdl---a-high-performance-markdown-linter-written-in-rust)
  - [Table of Contents](#table-of-contents)
"#;

    let rule = MD051LinkFragments::new();
    let ctx = LintContext::new(content, rumdl_lib::config::MarkdownFlavor::Standard, None);

    let result = rule.check(&ctx).unwrap();
    assert!(
        result.is_empty(),
        "README-like fragments should match their headings; got warnings: {:?}",
        result.iter().map(|w| &w.message).collect::<Vec<_>>()
    );
}

#[test]
fn test_md051_fragment_generation_regression() {
    // Regression test for the MD051 fragment generation bug
    // This test ensures that the GitHub-compatible fragment generation algorithm works correctly

    let rule = MD051LinkFragments::new();

    // Test cases that were previously failing - now tested through actual rule behavior
    let test_cases = vec![
        // Basic cases that should work
        ("Simple Heading", "simple-heading"),
        ("1. Numbered Heading", "1-numbered-heading"),
        ("Heading with Spaces", "heading-with-spaces"),
        // Ampersand cases (& becomes -- per GitHub spec)
        ("Test & Example", "test--example"),
        ("A&B", "ab"), // Fixed: & without spaces is removed
        ("A & B", "a--b"),
        ("Multiple & Ampersands & Here", "multiple--ampersands--here"),
        // Special characters
        ("Test. Period", "test-period"),
        ("Test: Colon", "test-colon"),
        ("Test! Exclamation", "test-exclamation"),
        ("Test? Question", "test-question"),
        ("Test (Parentheses)", "test-parentheses"),
        ("Test [Brackets]", "test-brackets"),
        // Complex cases
        ("1. Heading with Numbers & Symbols!", "1-heading-with-numbers--symbols"),
        (
            "Multiple!!! Exclamations & Symbols???",
            "multiple-exclamations--symbols",
        ),
        (
            "Heading with (Parentheses) & [Brackets]",
            "heading-with-parentheses--brackets",
        ),
        ("Special Characters: @#$%^&*()", "special-characters-"),
        // Edge cases
        ("Only!!! Symbols!!!", "only-symbols"),
        ("   Spaces   ", "spaces"), // Leading/trailing spaces
        ("Already-hyphenated", "already-hyphenated"),
        ("Multiple---hyphens", "multiple---hyphens"), // GitHub preserves consecutive hyphens
    ];

    for (heading, expected_fragment) in test_cases {
        // Create a test document with the heading and a link to it
        let content = format!("# {heading}\n\n[Link](#{expected_fragment})");
        let ctx = LintContext::new(&content, rumdl_lib::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        // If the fragment generation is correct, there should be no warnings
        assert_eq!(
            result.len(),
            0,
            "Fragment generation failed for heading '{}': expected fragment '{}' should be found, but got {} warnings: {:?}",
            heading,
            expected_fragment,
            result.len(),
            result.iter().map(|w| &w.message).collect::<Vec<_>>()
        );
    }
}

#[test]
fn test_md051_real_world_scenarios() {
    // Test real-world scenarios that should work with the fixed algorithm

    let content = r#"
# Main Title

## 1. Getting Started & Setup
[Link to setup](#1-getting-started--setup)

## 2. Configuration & Options
[Link to config](#2-configuration--options)

## 3. Advanced Usage (Examples)
[Link to advanced](#3-advanced-usage-examples)

## 4. FAQ & Troubleshooting
[Link to FAQ](#4-faq--troubleshooting)

## 5. API Reference: Methods & Properties
[Link to API](#5-api-reference-methods--properties)
"#;

    let rule = MD051LinkFragments::new();
    let ctx = LintContext::new(content, rumdl_lib::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    // All links should be valid with the fixed algorithm
    assert_eq!(
        result.len(),
        0,
        "Expected no warnings, but got: {:?}",
        result.iter().map(|w| &w.message).collect::<Vec<_>>()
    );
}

#[test]
fn test_md051_ampersand_variations() {
    // Specific test for ampersand handling variations

    let content = r#"
# Test & Example
[Link 1](#test--example)

# A&B
[Link 2](#ab)

# Multiple & Symbols & Here
[Link 3](#multiple--symbols--here)

# Test&End
[Link 4](#testend)

# &Start
[Link 5](#start)
"#;

    let rule = MD051LinkFragments::new();
    let ctx = LintContext::new(content, rumdl_lib::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    // All ampersand cases should be handled correctly
    assert_eq!(
        result.len(),
        0,
        "Expected no warnings for ampersand cases, but got: {:?}",
        result.iter().map(|w| &w.message).collect::<Vec<_>>()
    );
}

// All MD051 tests are now complete and use integration testing approach
// rather than relying on debug methods that expose internal implementation

#[test]
fn test_cross_file_fragment_links() {
    // Test that cross-file fragment links are not validated by MD051
    // This addresses the bug where [bug](ISSUE_POLICY.md#bug-reports) was incorrectly flagged

    let content = r#"
# Main Heading

## Internal Section

This document has some internal links:
- [Valid internal link](#main-heading)
- [Another valid internal link](#internal-section)
- [Invalid internal link](#missing-section)

And some cross-file links that should be ignored by MD051:
- [Link to other file](README.md#installation)
- [Bug reports](ISSUE_POLICY.md#bug-reports)
- [Triage process](ISSUE_TRIAGE.rst#triage-section)
- [External file fragment](../docs/config.md#settings)
- [YAML config](config.yml#database)
- [JSON settings](app.json#server-config)
"#;

    let rule = MD051LinkFragments::new();
    let ctx = LintContext::new(content, rumdl_lib::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    // Should only have one warning for the missing internal fragment
    assert_eq!(
        result.len(),
        1,
        "Expected exactly 1 warning for missing internal fragment"
    );

    // Verify it's the correct warning
    assert!(
        result[0].message.contains("missing-section"),
        "Warning should be about the missing internal section, got: {}",
        result[0].message
    );

    // Verify that cross-file links are not flagged
    for warning in &result {
        assert!(
            !warning.message.contains("installation")
                && !warning.message.contains("bug-reports")
                && !warning.message.contains("triage-section")
                && !warning.message.contains("settings"),
            "Cross-file fragment should not be flagged: {}",
            warning.message
        );
    }
}

#[test]
fn test_fragment_only_vs_cross_file_links() {
    // Test to distinguish between fragment-only links (#section) and cross-file links (file.md#section)

    let content = r#"
# Existing Heading

## Another Section

Test various link types:
- [Fragment only - valid](#existing-heading)
- [Fragment only - invalid](#nonexistent-heading)
- [Cross-file with fragment](other.md#some-section)
- [Cross-file no fragment](other.md)
- [Fragment only - valid 2](#another-section)
"#;

    let rule = MD051LinkFragments::new();
    let ctx = LintContext::new(content, rumdl_lib::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    // Should only flag the invalid fragment-only link
    assert_eq!(
        result.len(),
        1,
        "Expected exactly 1 warning for invalid fragment-only link"
    );

    assert!(
        result[0].message.contains("nonexistent-heading"),
        "Warning should be about the nonexistent heading, got: {}",
        result[0].message
    );
}

#[test]
fn test_file_extension_edge_cases() {
    // Test various file extension cases that should be treated as cross-file links
    let content = r#"
# Main Heading

## Test Section

Cross-file links with various extensions (should be ignored by MD051):
- [Case insensitive](README.MD#section)
- [Upper case extension](file.HTML#heading)
- [Mixed case](doc.Rst#title)
- [Markdown variants](guide.markdown#intro)
- [Markdown short](notes.mkdn#summary)
- [Markdown extended](README.mdx#component)
- [Text file](data.txt#line)
- [XML file](config.xml#database)
- [YAML file](settings.yaml#server)
- [YAML short](app.yml#config)
- [JSON file](package.json#scripts)
- [PDF document](manual.pdf#chapter)
- [Word document](report.docx#results)
- [HTML page](index.htm#navbar)
- [Programming file](script.py#function)
- [Config file](settings.toml#section)
- [Generic extension](file.abc#section)

Fragment-only links (should be validated):
- [Valid fragment](#main-heading)
- [Another valid](#test-section)
- [Invalid fragment](#missing-section)
"#;

    let rule = MD051LinkFragments::new();
    let ctx = LintContext::new(content, rumdl_lib::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    // Should only flag the invalid fragment-only link
    assert_eq!(
        result.len(),
        1,
        "Expected exactly 1 warning for invalid fragment-only link"
    );
    assert!(
        result[0].message.contains("missing-section"),
        "Warning should be about missing-section, got: {}",
        result[0].message
    );
}

#[test]
fn test_complex_url_patterns() {
    // Test complex URL patterns that might confuse the parser
    let content = r#"
# Main Heading

## Documentation

Cross-file links (should be ignored):
- [Query params](file.md?version=1.0#section)
- [Relative path](../docs/readme.md#installation)
- [Deep relative](../../other/file.md#content)
- [Current dir](./local.md#section)
- [Encoded spaces](file%20name.md#section)
- [Complex path](path/to/deep/file.md#heading)
- [Windows style](folder\file.md#section)
- [Double hash](file.md#section#subsection)
- [Empty fragment](file.md#)
- [Archive file](data.tar.gz#section)
- [Backup file](config.ini.backup#settings)
- [No extension with dot](.gitignore#rules)
- [Hidden no extension](.hidden#section)
- [No extension](somefile#section)

Fragment-only tests:
- [Valid](#main-heading)
- [Invalid](#nonexistent)
"#;

    let rule = MD051LinkFragments::new();
    let ctx = LintContext::new(content, rumdl_lib::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    // Should flag only the invalid fragment-only link:
    // - `#nonexistent` - invalid fragment-only link
    // NOT flagged (all treated as cross-file links):
    // - `somefile#section` - GitHub-style extension-less cross-file link
    // - `.gitignore#rules` - hidden dotfile with extension
    // - `.hidden#section` - hidden file reference
    assert_eq!(result.len(), 1, "Expected 1 warning for invalid fragment-only link");

    // Check that we get warning for the invalid fragment
    let warning_messages: Vec<&str> = result.iter().map(|w| w.message.as_str()).collect();
    let contains_nonexistent = warning_messages.iter().any(|msg| msg.contains("nonexistent"));

    assert!(contains_nonexistent, "Should warn about #nonexistent fragment");
}

#[test]
fn test_edge_case_file_extensions() {
    // Test edge cases with file extensions
    let content = r#"
# Valid Heading

Cross-file links (should be ignored):
- [Multiple dots](file.name.ext#section)
- [Just extension](.md#section)
- [URL with port](http://example.com:8080/file.md#section)
- [Network path](//server/file.md#section)
- [Absolute path](/absolute/file.md#section)
- [No extension](somefile#section)
- [Hidden file](.hidden#section)

Paths ending in a dot (another file, not this document):
- [Dot but no extension](file.#section)
- [Trailing dot](file.#section)

Fragment-only (should be validated):
- [Valid fragment](#valid-heading)
- [Invalid fragment](#invalid-heading)
"#;

    let rule = MD051LinkFragments::new();
    let ctx = LintContext::new(content, rumdl_lib::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    // Only `#invalid-heading` names an anchor of this document. Every
    // destination with a path, `file.#section` included, leads to another
    // file, so its fragment is not looked up here.
    assert_eq!(
        result.len(),
        1,
        "Expected only the invalid fragment-only link: {result:?}"
    );
    assert!(
        result[0].message.contains("invalid-heading"),
        "Should warn about #invalid-heading fragment, got: {}",
        result[0].message
    );
}

#[test]
fn test_malformed_and_boundary_cases() {
    // Test malformed links and boundary cases
    let content = r#"
# Test Heading

Boundary cases:
- [Empty URL]()
- [Just hash](#)
- [Hash no content](file.md#)
- [Multiple hashes](file.md##double)
- [Fragment with symbols](file.md#section-with-symbols!)
- [Very long filename](very-long-filename-that-exceeds-normal-length.md#section)

Reference links:
[ref1]: other.md#section
[ref2]: #test-heading
[ref3]: missing.md#section

- [Reference to cross-file][ref1]
- [Reference to valid fragment][ref2]
- [Reference to another cross-file][ref3]

Fragment validation:
- [Valid](#test-heading)
- [Invalid](#missing)
"#;

    let rule = MD051LinkFragments::new();
    let ctx = LintContext::new(content, rumdl_lib::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    // Should only flag the invalid fragment-only link
    assert_eq!(result.len(), 1, "Expected 1 warning for invalid fragment");
    assert!(
        result[0].message.contains("missing"),
        "Warning should be about missing fragment, got: {}",
        result[0].message
    );
}

#[test]
fn test_performance_stress_case() {
    // Test performance with many links
    let mut content = String::from("# Main\n\n## Section\n\n");

    // Add many cross-file links (should be ignored)
    for i in 0..100 {
        content.push_str(&format!("- [Link {i}](file{i}.md#section)\n"));
    }

    // Add some fragment-only links
    content.push_str("- [Valid](#main)\n");
    content.push_str("- [Valid 2](#section)\n");
    content.push_str("- [Invalid](#missing)\n");

    let rule = MD051LinkFragments::new();
    let ctx = LintContext::new(&content, rumdl_lib::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    // Should only flag the one invalid fragment
    assert_eq!(result.len(), 1, "Expected 1 warning even with many cross-file links");
    assert!(
        result[0].message.contains("missing"),
        "Warning should be about missing fragment, got: {}",
        result[0].message
    );
}

#[test]
fn test_unicode_and_special_characters() {
    // Test Unicode characters in filenames and fragments
    let content = r#"
# Test Heading

## Café & Restaurant

Cross-file links with Unicode/special chars (should be ignored):
- [Unicode filename](文档.md#section)
- [Spaces in filename](my file.md#section)
- [Numbers in extension](file.md2#section)
- [Mixed case extension](FILE.Md#section)
- [Unicode no extension](文档#section)

Paths with special chars (another file, not this document):
- [Special chars no extension](file@name#section)

Fragment tests:
- [Valid unicode](#café--restaurant)
- [Valid heading](#test-heading)
- [Invalid](#missing-heading)
"#;

    let rule = MD051LinkFragments::new();
    let ctx = LintContext::new(content, rumdl_lib::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    // Should flag:
    // - `#missing-heading` → invalid fragment
    // NOT flagged:
    // - `file@name#section` → a path leads to another document, so its
    //   fragment is not an anchor of this one
    // - `文档#section` → Unicode chars are alphanumeric, treated as extension-less cross-file link
    // - `#café--restaurant` → matches "Café & Restaurant" heading
    // Note: [Spaces no extension](my file#section) is NOT detected because pulldown-cmark
    // correctly rejects URLs with unencoded spaces per CommonMark spec
    assert_eq!(result.len(), 1, "Expected only the invalid fragment: {result:?}");

    let warning_messages: Vec<&str> = result.iter().map(|w| w.message.as_str()).collect();
    let contains_section = warning_messages.iter().any(|msg| msg.contains("section"));
    let contains_missing = warning_messages.iter().any(|msg| msg.contains("missing-heading"));
    let contains_cafe = warning_messages.iter().any(|msg| msg.contains("café-restaurant"));

    assert!(
        !contains_section,
        "Should NOT warn about #section, which belongs to the file file@name"
    );
    assert!(contains_missing, "Should warn about #missing-heading fragment");
    assert!(
        !contains_cafe,
        "Should NOT warn about #café-restaurant fragment (matches heading per GitHub spec)"
    );
}

#[test]
fn test_edge_case_regressions() {
    // Test specific edge cases that could cause regressions
    let content = r#"
# Documentation

## Setup Guide

Links without fragments (should be ignored):
- [No extension no hash](filename)
- [Extension no hash](file.md)

Cross-file links (should be ignored):
- [Extension and hash](file.md#section)
- [Multiple dots in name](config.local.json#settings)
- [Extension in path](path/file.ext/sub.md#section)
- [Query with fragment](file.md?v=1#section)
- [Anchor with query](file.md#section?param=value)
- [Multiple extensions](archive.tar.gz#section)
- [Case sensitive](FILE.MD#section)
- [Generic extension](data.abc#section)

Paths with potential extensions (treated as cross-file links):
- [Dot in middle](my.file#section)
- [Custom extension](data.custom#section)

Fragment-only validation tests:
- [Hash only](#setup-guide)
- [Valid](#documentation)
- [Valid 2](#setup-guide)
- [Invalid](#nonexistent)
"#;

    let rule = MD051LinkFragments::new();
    let ctx = LintContext::new(content, rumdl_lib::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    // Should flag only 1 invalid fragment - ambiguous paths are now treated as cross-file links
    // because they have valid-looking extensions ("file" and "custom")
    assert_eq!(result.len(), 1, "Expected 1 warning: 1 invalid fragment");

    let warning_messages: Vec<&str> = result.iter().map(|w| w.message.as_str()).collect();
    let contains_nonexistent = warning_messages.iter().any(|msg| msg.contains("nonexistent"));

    assert!(contains_nonexistent, "Should warn about #nonexistent fragment");
}

#[test]
fn test_url_protocol_edge_cases() {
    // Test URLs with protocols that should be treated as cross-file links
    let content = r#"
# Main Heading

## Setup

Protocol-based URLs (should be ignored as external links):
- [HTTP URL](http://example.com/page.html#section)
- [HTTPS URL](https://example.com/docs.md#heading)
- [FTP URL](ftp://server.com/file.txt#anchor)
- [File protocol](file:///path/to/doc.md#section)
- [Mailto with fragment](mailto:user@example.com#subject)

Fragment-only tests:
- [Valid](#main-heading)
- [Invalid](#missing)
"#;

    let rule = MD051LinkFragments::new();
    let ctx = LintContext::new(content, rumdl_lib::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    // Should only flag the invalid fragment
    assert_eq!(result.len(), 1, "Expected 1 warning for invalid fragment");
    assert!(
        result[0].message.contains("missing"),
        "Warning should be about missing fragment, got: {}",
        result[0].message
    );
}

#[test]
fn test_fragment_normalization_edge_cases() {
    // Test various fragment formats and their normalization
    let content = r#"
# Test Heading

## Special Characters & Symbols

## Code `inline` Example

## Multiple   Spaces

Fragment tests with normalization:
- [Valid basic](#test-heading)
- [Valid special](#special-characters--symbols)
- [Valid code](#code-inline-example)
- [Valid spaces](#multiple---spaces)
- [Valid case insensitive](#Test-Heading)
- [Invalid symbols](#special-characters-&-symbols)
- [Invalid spacing](#multiple   spaces)
"#;

    let rule = MD051LinkFragments::new();
    let ctx = LintContext::new(content, rumdl_lib::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    // Should flag only the invalid symbol fragment
    // Note: [Invalid spacing](#multiple   spaces) is NOT detected because pulldown-cmark
    // correctly rejects URLs with unencoded spaces per CommonMark spec
    assert_eq!(
        result.len(),
        1,
        "Expected 1 warning for invalid fragment with unencoded &"
    );

    let warning_messages: Vec<&str> = result.iter().map(|w| w.message.as_str()).collect();
    let contains_symbols = warning_messages
        .iter()
        .any(|msg| msg.contains("special-characters-&-symbols"));

    assert!(
        contains_symbols,
        "Should warn about & symbol in fragment (should be --)"
    );
}

#[test]
fn test_edge_case_file_paths() {
    // Test edge cases in file path detection
    let content = r#"
# Main Heading

Cross-file links with tricky paths (should be ignored):
- [Relative current](./README.md#section)
- [Relative parent](../docs/guide.md#intro)
- [Deep relative](../../other/project/file.md#content)
- [Absolute path](/usr/local/docs/manual.md#chapter)
- [Windows path](C:\Users\docs\readme.md#section)
- [Network path](\\server\share\file.md#section)
- [URL with port](http://localhost:8080/docs.md#api)

Fragment-only (should be validated):
- [Valid](#main-heading)
- [Invalid](#nonexistent)
"#;

    let rule = MD051LinkFragments::new();
    let ctx = LintContext::new(content, rumdl_lib::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    // Should only flag the invalid fragment
    assert_eq!(result.len(), 1, "Expected 1 warning for invalid fragment");
    assert!(
        result[0].message.contains("nonexistent"),
        "Warning should be about nonexistent fragment, got: {}",
        result[0].message
    );
}

#[test]
fn test_malformed_link_edge_cases() {
    // Test malformed links and edge cases in link parsing
    let content = r#"
# Valid Heading

## Test Section

Malformed and edge case links:
- [Empty fragment](file.md#)
- [Just hash](#)
- [Multiple hashes](file.md#section#subsection)
- [Hash in middle](file.md#section?param=value)
- [No closing bracket](file.md#section
- [Valid file](document.pdf#page)
- [Valid fragment](#valid-heading)
- [Invalid fragment](#missing-heading)
"#;

    let rule = MD051LinkFragments::new();
    let ctx = LintContext::new(content, rumdl_lib::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    // Should flag the invalid fragment and potentially malformed links
    // (depends on how the parser handles malformed syntax)
    assert!(!result.is_empty(), "Expected at least 1 warning for invalid fragment");

    let warning_messages: Vec<&str> = result.iter().map(|w| w.message.as_str()).collect();
    let contains_missing = warning_messages.iter().any(|msg| msg.contains("missing-heading"));

    assert!(contains_missing, "Should warn about missing-heading fragment");
}

#[test]
fn test_performance_with_many_links() {
    // Test performance with a large number of links
    let mut content = String::from("# Main Heading\n\n## Section One\n\n");

    // Add many cross-file links (should be ignored)
    for i in 0..100 {
        content.push_str(&format!("- [Link {i}](file{i}.md#section)\n"));
    }

    // Add some fragment-only links
    content.push_str("- [Valid](#main-heading)\n");
    content.push_str("- [Valid 2](#section-one)\n");
    content.push_str("- [Invalid](#nonexistent)\n");

    let rule = MD051LinkFragments::new();
    let ctx = LintContext::new(&content, rumdl_lib::config::MarkdownFlavor::Standard, None);

    let start = std::time::Instant::now();
    let result = rule.check(&ctx).unwrap();
    let duration = start.elapsed();

    // Should only flag the invalid fragment
    assert_eq!(result.len(), 1, "Expected 1 warning for invalid fragment");
    assert!(
        result[0].message.contains("nonexistent"),
        "Warning should be about nonexistent fragment"
    );

    // Performance should be reasonable (less than 100ms for 100+ links)
    assert!(
        duration.as_millis() < 100,
        "Performance test failed: took {}ms",
        duration.as_millis()
    );

    println!(
        "MD051 performance test: {}ms for {} links",
        duration.as_millis(),
        ctx.links().len()
    );
}

#[test]
fn test_custom_header_id_formats() {
    // Test all supported custom header ID formats
    let content = r#"# Kramdown Style {#kramdown-id}

Some content here.

## Python-markdown with spaces { #spaced-id }

More content.

### Python-markdown with colon {:#colon-id}

Even more content.

#### Python-markdown full format {: #full-format }

Final content.

Links to test all formats:
- [Link to kramdown](#kramdown-id)
- [Link to spaced](#spaced-id)
- [Link to colon](#colon-id)
- [Link to full format](#full-format)

Links that should fail:
- [Link to nonexistent](#nonexistent-id)
"#;

    let ctx = LintContext::new(content, rumdl_lib::config::MarkdownFlavor::Standard, None);
    let rule = MD051LinkFragments::new();
    let result = rule.check(&ctx).unwrap();

    // Should only flag the nonexistent fragment
    assert_eq!(result.len(), 1, "Expected 1 warning for nonexistent fragment");
    assert!(
        result[0].message.contains("nonexistent-id"),
        "Warning should be about nonexistent fragment, got: {}",
        result[0].message
    );

    // All valid custom ID formats should be recognized
    for warning in &result {
        assert!(
            !warning.message.contains("kramdown-id")
                && !warning.message.contains("spaced-id")
                && !warning.message.contains("colon-id")
                && !warning.message.contains("full-format"),
            "Valid custom ID format should not be flagged as missing: {}",
            warning.message
        );
    }
}

#[test]
fn test_extended_attr_list_support() {
    // Test attr-list with classes and other attributes alongside IDs
    let content = r#"# Simple ID { #simple-id }

## ID with single class {: #with-class .highlight }

### ID with multiple classes {: #multi-class .class1 .class2 }

#### ID with key-value attributes {: #with-attrs data-test="value" style="color: red" }

##### Complex combination {: #complex .highlight .important data-role="button" title="Test" }

###### Edge case with quotes {: #quotes title="Has \"nested\" quotes" }

Links to test extended attr-list support:
- [Simple ID](#simple-id)
- [With class](#with-class)
- [Multiple classes](#multi-class)
- [With attributes](#with-attrs)
- [Complex](#complex)
- [Quotes](#quotes)

Links that should fail:
- [Nonexistent](#nonexistent)
"#;

    let ctx = LintContext::new(content, rumdl_lib::config::MarkdownFlavor::Standard, None);
    let rule = MD051LinkFragments::new();
    let result = rule.check(&ctx).unwrap();

    // Should only flag the nonexistent fragment
    assert_eq!(result.len(), 1, "Expected 1 warning for nonexistent fragment");
    assert!(
        result[0].message.contains("nonexistent"),
        "Warning should be about nonexistent fragment, got: {}",
        result[0].message
    );

    // All valid attr-list IDs should be recognized
    for warning in &result {
        assert!(
            !warning.message.contains("simple-id")
                && !warning.message.contains("with-class")
                && !warning.message.contains("multi-class")
                && !warning.message.contains("with-attrs")
                && !warning.message.contains("complex")
                && !warning.message.contains("quotes"),
            "Valid attr-list ID should not be flagged as missing: {}",
            warning.message
        );
    }
}

#[test]
fn test_jekyll_kramdown_next_line_attr_list() {
    // Test Jekyll/kramdown style attr-list on the line following the header
    let content = r#"# Main Title

## ATX Header
{#atx-next-line}

### Another ATX
{ #atx-spaced }

#### ATX with Class
{: #atx-with-class .highlight}

##### ATX Complex
{: #atx-complex .class1 .class2 data-test="value"}

Links to test next-line attr-list:
- [ATX Next Line](#atx-next-line)
- [ATX Spaced](#atx-spaced)
- [ATX with Class](#atx-with-class)
- [ATX Complex](#atx-complex)

Links that should fail:
- [Nonexistent](#nonexistent-next-line)
"#;

    let ctx = LintContext::new(content, rumdl_lib::config::MarkdownFlavor::Standard, None);
    let rule = MD051LinkFragments::new();
    let result = rule.check(&ctx).unwrap();

    // Should only flag the nonexistent fragment
    assert_eq!(result.len(), 1, "Expected 1 warning for nonexistent fragment");
    assert!(
        result[0].message.contains("nonexistent-next-line"),
        "Warning should be about nonexistent fragment, got: {}",
        result[0].message
    );

    // All valid next-line attr-list IDs should be recognized
    for warning in &result {
        assert!(
            !warning.message.contains("atx-next-line")
                && !warning.message.contains("atx-spaced")
                && !warning.message.contains("atx-with-class")
                && !warning.message.contains("atx-complex"),
            "Valid next-line attr-list ID should not be flagged as missing: {}",
            warning.message
        );
    }
}

#[test]
fn test_mixed_inline_and_next_line_attr_list() {
    // Test mixing inline and next-line attr-list in the same document
    let content = r#"# Mixed Styles

## Inline Style {#inline-id}

### Next Line Style
{#next-line-id}

#### Inline with Class {: #inline-class .highlight }

##### Next Line with Class
{: #next-line-class .important }

Links:
- [Inline](#inline-id)
- [Next Line](#next-line-id)
- [Inline Class](#inline-class)
- [Next Line Class](#next-line-class)
"#;

    let ctx = LintContext::new(content, rumdl_lib::config::MarkdownFlavor::Standard, None);
    let rule = MD051LinkFragments::new();
    let result = rule.check(&ctx).unwrap();

    // Should have no warnings - all IDs should be found
    assert_eq!(result.len(), 0, "Expected no warnings, got: {result:?}");
}

/// Regression tests for Issue #39: Two bugs in Links [MD051]
/// These tests ensure that the complex punctuation handling bugs are fixed and won't regress

#[test]
fn test_issue_39_duplicate_headings() {
    // Test case from issue 39: links to the second of repeated headers
    let content = r#"
# Title

## Section

This is a [reference](#section-1) to the second section.

## Section

There will be another section.
"#;

    let rule = MD051LinkFragments::new();
    let ctx = LintContext::new(content, rumdl_lib::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    // Should have no errors - link to second section should work
    assert_eq!(result.len(), 0, "Link to duplicate heading should work");
}

#[test]
fn test_issue_39_complex_punctuation_arrows() {
    // Test case from issue 39: complex arrow punctuation patterns
    let content = r#"
## cbrown --> sbrown: --unsafe-paths

## cbrown -> sbrown

## Arrow Test <-> bidirectional

## Double Arrow ==> Test

Links to test:
- [Complex unsafe](#cbrown----sbrown---unsafe-paths)
- [Simple arrow](#cbrown---sbrown)
- [Bidirectional](#arrow-test---bidirectional)
- [Double arrow](#double-arrow--test)
"#;

    let rule = MD051LinkFragments::new();
    let ctx = LintContext::new(content, rumdl_lib::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    // Should have no errors - all complex punctuation should be handled correctly
    assert_eq!(
        result.len(),
        0,
        "Complex arrow patterns should work: {:?}",
        result.iter().map(|r| &r.message).collect::<Vec<_>>()
    );
}

#[test]
fn test_issue_39_ampersand_and_colons() {
    // Test case from issue 39: headers with ampersands and colons
    let content = r#"
# Testing & Coverage

## API Reference: Methods & Properties

## Config: Database & Cache Settings

Links to test:
- [Testing coverage](#testing--coverage)
- [API reference](#api-reference-methods--properties)
- [Config settings](#config-database--cache-settings)
"#;

    let rule = MD051LinkFragments::new();
    let ctx = LintContext::new(content, rumdl_lib::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    // Should have no errors - ampersands and colons should be handled correctly
    assert_eq!(
        result.len(),
        0,
        "Ampersand and colon patterns should work: {:?}",
        result.iter().map(|r| &r.message).collect::<Vec<_>>()
    );
}

#[test]
fn test_issue_39_mixed_punctuation_clusters() {
    // Test edge cases with multiple types of punctuation in clusters
    let content = r#"
## Step 1: Setup (Prerequisites)

## Error #404 - Not Found!

## FAQ: What's Next?

## Version 2.0.1 - Release Notes

Links to test:
- [Setup guide](#step-1-setup-prerequisites)
- [Error page](#error-404---not-found)
- [FAQ section](#faq-whats-next)
- [Release notes](#version-201---release-notes)
"#;

    let rule = MD051LinkFragments::new();
    let ctx = LintContext::new(content, rumdl_lib::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    // Should have no errors - mixed punctuation should be handled correctly
    assert_eq!(
        result.len(),
        0,
        "Mixed punctuation clusters should work: {:?}",
        result.iter().map(|r| &r.message).collect::<Vec<_>>()
    );
}

#[test]
fn test_issue_39_consecutive_hyphens_and_spaces() {
    // Test that consecutive hyphens are collapsed properly
    let content = r#"
## Test --- Multiple Hyphens

## Test  --  Spaced Hyphens

## Test - Single - Hyphen

Links to test:
- [Multiple](#test-----multiple-hyphens)
- [Spaced](#test------spaced-hyphens)
- [Single](#test---single---hyphen)
"#;

    let rule = MD051LinkFragments::new();
    let ctx = LintContext::new(content, rumdl_lib::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    // Should have no errors - consecutive hyphens should be collapsed
    assert_eq!(
        result.len(),
        0,
        "Consecutive hyphens should be collapsed: {:?}",
        result.iter().map(|r| &r.message).collect::<Vec<_>>()
    );
}

#[test]
fn test_issue_39_edge_cases_from_comments() {
    // Test specific patterns mentioned in issue 39 comments
    let content = r#"
### PHP $_REQUEST

### sched_debug

#### Add ldap_monitor to delegator$

### cbrown --> sbrown: --unsafe-paths

Links to test:
- [PHP request](#php-_request)
- [Sched debug](#sched_debug)
- [LDAP monitor](#add-ldap_monitor-to-delegator)
- [Complex path](#cbrown----sbrown---unsafe-paths)
"#;

    let rule = MD051LinkFragments::new();
    let ctx = LintContext::new(content, rumdl_lib::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    // Should have no errors - all edge cases should work
    assert_eq!(
        result.len(),
        0,
        "Edge cases from issue comments should work: {:?}",
        result.iter().map(|r| &r.message).collect::<Vec<_>>()
    );
}

#[test]
fn test_html_anchor_tags() {
    // Test HTML anchor tags with id attribute
    let content = r#"# Regular Heading

## Heading with anchor<a id="custom-id"></a>

## Another heading<a name="old-style"></a>

Links to test:
- [Regular heading](#regular-heading) - should work
- [Custom ID](#custom-id) - should work
- [Old style name](#old-style) - should work
- [Missing anchor](#missing) - should fail
"#;

    let rule = MD051LinkFragments::new();
    let ctx = LintContext::new(content, rumdl_lib::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    // Should only have 1 error for #missing
    assert_eq!(result.len(), 1, "Should only flag missing anchor");
    assert!(result[0].message.contains("#missing"));
}

#[test]
fn test_html_span_div_anchors() {
    // Test various HTML elements with id attributes
    let content = r#"# Document Title

## Section with span <span id="span-anchor">text</span>

<div id="div-anchor">
Some content in a div
</div>

<section id="section-anchor">
A section element
</section>

<h3 id="h3-anchor">HTML heading</h3>

Links to test:
- [Span anchor](#span-anchor) - should work
- [Div anchor](#div-anchor) - should work
- [Section anchor](#section-anchor) - should work
- [H3 anchor](#h3-anchor) - should work
- [Non-existent](#does-not-exist) - should fail
"#;

    let rule = MD051LinkFragments::new();
    let ctx = LintContext::new(content, rumdl_lib::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    // Should only have 1 error for #does-not-exist
    assert_eq!(result.len(), 1, "Should only flag non-existent anchor");
    assert!(result[0].message.contains("#does-not-exist"));
}

#[test]
fn test_html_anchors_in_code_blocks() {
    // HTML anchors in code blocks should be ignored
    let content = r#"# Test Document

```html
<a id="code-anchor">This is in a code block</a>
```

Links to test:
- [Code anchor](#code-anchor) - should fail (anchor is in code block)
"#;

    let rule = MD051LinkFragments::new();
    let ctx = LintContext::new(content, rumdl_lib::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    // Should have 1 error - anchors in code blocks don't count
    assert_eq!(result.len(), 1, "Anchors in code blocks should be ignored");
}

#[test]
fn test_multiple_ids_on_same_element() {
    // Test edge case: multiple id attributes (only first should be used per HTML spec)
    let content = r#"# Test Document

<div id="first-id" id="second-id">Content</div>

Links to test:
- [First ID](#first-id) - should work
- [Second ID](#second-id) - should fail (HTML only uses first id)
"#;

    let rule = MD051LinkFragments::new();
    let ctx = LintContext::new(content, rumdl_lib::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    // Should have 1 error for second-id
    assert_eq!(result.len(), 1, "Only first id attribute should be recognized");
    assert!(result[0].message.contains("#second-id"));
}

#[test]
fn test_mixed_markdown_and_html_anchors() {
    // Test document with both Markdown headings and HTML anchors
    let content = r#"# Main Title

## Regular Markdown Heading

## Heading with custom ID {#custom-markdown-id}

## Heading with HTML anchor<a id="html-anchor"></a>

<div id="standalone-div">Content</div>

Links to test:
- [Main title](#main-title) - Markdown auto-generated
- [Regular heading](#regular-markdown-heading) - Markdown auto-generated
- [Custom Markdown ID](#custom-markdown-id) - Markdown custom ID
- [HTML anchor](#html-anchor) - HTML anchor on heading
- [Div anchor](#standalone-div) - Standalone HTML element
- [Wrong link](#wrong) - Should fail
"#;

    let rule = MD051LinkFragments::new();
    let ctx = LintContext::new(content, rumdl_lib::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    // Should only have 1 error for #wrong
    assert_eq!(result.len(), 1, "Should support both Markdown and HTML anchors");
    assert!(result[0].message.contains("#wrong"));
}

#[test]
fn test_case_sensitivity_html_anchors() {
    // Under `ignore_case = false` (markdownlint strict parity), HTML id
    // attributes are matched case-sensitively, so wrong-case links are flagged.
    let content = r#"# Test Document

<div id="CamelCase">Content</div>
<span id="lowercase">Content</span>

Links to test:
- [Exact match CamelCase](#CamelCase) - should work
- [Wrong case camelcase](#camelcase) - should fail
- [Exact match lowercase](#lowercase) - should work
- [Wrong case LOWERCASE](#LOWERCASE) - should fail
"#;

    let rule = MD051LinkFragments::from_config_struct(rumdl_lib::rules::md051_link_fragments::MD051Config {
        ignore_case: false,
        ..rumdl_lib::rules::md051_link_fragments::MD051Config::default()
    });
    let ctx = LintContext::new(content, rumdl_lib::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    assert_eq!(
        result.len(),
        2,
        "HTML anchors should be case-sensitive when ignore_case=false"
    );
}

#[test]
fn test_case_insensitivity_html_anchors_default_ignore_case() {
    // Under the default `ignore_case = true`, HTML anchors match
    // case-insensitively, consistent with cross-file lookups and markdownlint's
    // `ignoreCase = true` mode.
    let content = r#"# Test Document

<div id="CamelCase">Content</div>
<span id="lowercase">Content</span>

Links to test:
- [Exact match CamelCase](#CamelCase) - should work
- [Different case camelcase](#camelcase) - should also work
- [Exact match lowercase](#lowercase) - should work
- [Different case LOWERCASE](#LOWERCASE) - should also work
"#;

    let rule = MD051LinkFragments::new();
    let ctx = LintContext::new(content, rumdl_lib::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    assert!(
        result.is_empty(),
        "All HTML anchor links must resolve under ignore_case=true, got {result:?}"
    );
}

#[test]
fn test_html_anchors_parity_with_markdownlint() {
    // This test ensures parity with markdownlint-cli behavior
    // Based on actual test case from ruff repository
    let content = r#"# Getting Started<a id="getting-started"></a>

## Configuration<a id="configuration"></a>

## Rules<a id="rules"></a>

## Contributing<a id="contributing"></a>

## Support<a id="support"></a>

## Acknowledgements<a id="acknowledgements"></a>

## Who's Using Ruff?<a id="whose-using-ruff"></a>

## License<a id="license"></a>

Table of contents:
1. [Getting Started](#getting-started)
1. [Configuration](#configuration)
1. [Rules](#rules)
1. [Contributing](#contributing)
1. [Support](#support)
1. [Acknowledgements](#acknowledgements)
1. [Who's Using Ruff?](#whose-using-ruff)
1. [License](#license)
"#;

    let rule = MD051LinkFragments::new();
    let ctx = LintContext::new(content, rumdl_lib::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    // All links should be valid - no errors
    assert_eq!(result.len(), 0, "All HTML anchor links should be valid");
}

#[test]
fn test_issue_82_arrow_patterns() {
    // Test for issue #82 - headers with arrows should generate correct anchors
    let content = r#"# Document

## Table of Contents
- [WAL->L0 Compaction](#wal-l0-compaction)
- [foo->bar->baz](#foo-bar-baz)
- [Header->with->Arrows](#header-with-arrows)

## WAL->L0 Compaction

Content about WAL to L0 compaction.

## foo->bar->baz

Content about foo bar baz.

## Header->with->Arrows

Content with arrows.
"#;

    let rule = MD051LinkFragments::new();
    let ctx = LintContext::new(content, rumdl_lib::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();

    // All links should be valid with the fixed arrow pattern handling
    assert_eq!(
        result.len(),
        0,
        "Arrow patterns in headers should generate correct anchors (issue #82)"
    );
}

// Extension-less cross-file link tests
// These tests verify that MD051 correctly recognizes and validates
// extension-less markdown links like `[link](page#section)` that resolve to `page.md#section`.
// Note: Due to file size, comprehensive edge case tests are in separate modules below.
mod extensionless_links {
    use rumdl_lib::config::{Config, MarkdownFlavor};
    use rumdl_lib::rule::Rule;
    use rumdl_lib::rules::MD051LinkFragments;
    use rumdl_lib::workspace_index::WorkspaceIndex;
    use std::fs;
    use tempfile::tempdir;

    /// Test the exact scenario from REMAINING-ISSUES.md
    ///
    /// Pattern: `[b#header1](b#header1)` where `b.md` exists
    /// Expected: Should recognize as cross-file link and validate fragment exists in b.md
    #[test]
    fn test_extensionless_link_exact_reproduction() {
        let temp_dir = tempdir().unwrap();
        let base_path = temp_dir.path();

        // Create target file with heading
        let target_file = base_path.join("b.md");
        fs::write(&target_file, "# header1\n\nContent here.\n").unwrap();

        // Create source file with extension-less link
        let source_file = base_path.join("a.md");
        let source_content = r#"# Source Document

This links to [header1 in b](b#header1).
"#;
        fs::write(&source_file, source_content).unwrap();

        // Get all rules
        let rules = rumdl_lib::rules::all_rules(&Config::default());

        // Lint and index both files
        let source_content_str = fs::read_to_string(&source_file).unwrap();
        let target_content_str = fs::read_to_string(&target_file).unwrap();

        let (_, source_index) = rumdl_lib::lint_and_index(
            &source_content_str,
            &rules,
            false,
            MarkdownFlavor::default(),
            None,
            None,
        );
        let (_, target_index) = rumdl_lib::lint_and_index(
            &target_content_str,
            &rules,
            false,
            MarkdownFlavor::default(),
            None,
            None,
        );

        // Build workspace index
        let mut workspace_index = WorkspaceIndex::new();
        workspace_index.insert_file(source_file.clone(), source_index.clone());
        workspace_index.insert_file(target_file.clone(), target_index.clone());

        // Verify target file has the heading indexed
        let target_file_index = workspace_index.get_file(&target_file).unwrap();
        assert!(
            target_file_index.has_anchor("header1"),
            "Target file should have 'header1' anchor indexed"
        );

        // Verify extension-less link is recognized as cross-file
        let has_cross_file_link = source_index
            .cross_file_links
            .iter()
            .any(|link| link.target_path == "b" && link.fragment == "header1");

        assert!(
            has_cross_file_link,
            "Extension-less link 'b#header1' should be recognized as cross-file link.\n\
             Cross-file links found: {:?}",
            source_index.cross_file_links
        );

        // Run cross-file validation
        let md051 = MD051LinkFragments::default();
        let warnings = md051
            .cross_file_check(&source_file, &source_index, &workspace_index)
            .unwrap();

        // Should have NO warnings because the fragment exists
        assert_eq!(
            warnings.len(),
            0,
            "Extension-less link to existing fragment should have no warnings.\n\
             Current warnings: {warnings:?}",
        );
    }

    /// Test extension-less link to non-existent fragment
    #[test]
    fn test_extensionless_link_missing_fragment() {
        let temp_dir = tempdir().unwrap();
        let base_path = temp_dir.path();

        // Create target file WITHOUT the heading
        let target_file = base_path.join("page.md");
        fs::write(&target_file, "# Other Heading\n\nContent.\n").unwrap();

        // Create source file with extension-less link to missing fragment
        let source_file = base_path.join("index.md");
        let source_content = r#"# Index

Link to [missing section](page#missing-section).
"#;
        fs::write(&source_file, source_content).unwrap();

        let rules = rumdl_lib::rules::all_rules(&Config::default());

        let source_content_str = fs::read_to_string(&source_file).unwrap();
        let target_content_str = fs::read_to_string(&target_file).unwrap();

        let (_, source_index) = rumdl_lib::lint_and_index(
            &source_content_str,
            &rules,
            false,
            MarkdownFlavor::default(),
            None,
            None,
        );
        let (_, target_index) = rumdl_lib::lint_and_index(
            &target_content_str,
            &rules,
            false,
            MarkdownFlavor::default(),
            None,
            None,
        );

        let mut workspace_index = WorkspaceIndex::new();
        workspace_index.insert_file(source_file.clone(), source_index.clone());
        workspace_index.insert_file(target_file.clone(), target_index.clone());

        // Verify link is recognized as cross-file
        let has_cross_file_link = source_index
            .cross_file_links
            .iter()
            .any(|link| link.target_path == "page" && link.fragment == "missing-section");

        assert!(
            has_cross_file_link,
            "Extension-less link 'page#missing-section' should be recognized as cross-file"
        );

        // Run validation - should warn about missing fragment
        let md051 = MD051LinkFragments::default();
        let warnings = md051
            .cross_file_check(&source_file, &source_index, &workspace_index)
            .unwrap();

        assert_eq!(
            warnings.len(),
            1,
            "Should warn about missing fragment in extension-less link"
        );
        assert!(
            warnings[0].message.contains("missing-section"),
            "Warning should mention the missing fragment"
        );
        assert!(
            warnings[0].message.contains("page"),
            "Warning should mention the target file"
        );
    }

    /// Test extension-less links in subdirectories
    #[test]
    fn test_extensionless_link_subdirectory() {
        let temp_dir = tempdir().unwrap();
        let base_path = temp_dir.path();

        // Create subdirectory structure
        let docs_dir = base_path.join("docs");
        fs::create_dir_all(&docs_dir).unwrap();

        let target_file = docs_dir.join("guide.md");
        fs::write(&target_file, "# Getting Started\n\n## Installation\n\n## Usage\n").unwrap();

        let source_file = base_path.join("README.md");
        let source_content = r#"# Main README

See the [installation guide](docs/guide#installation).
"#;
        fs::write(&source_file, source_content).unwrap();

        let rules = rumdl_lib::rules::all_rules(&Config::default());

        let source_content_str = fs::read_to_string(&source_file).unwrap();
        let target_content_str = fs::read_to_string(&target_file).unwrap();

        let (_, source_index) = rumdl_lib::lint_and_index(
            &source_content_str,
            &rules,
            false,
            MarkdownFlavor::default(),
            None,
            None,
        );
        let (_, target_index) = rumdl_lib::lint_and_index(
            &target_content_str,
            &rules,
            false,
            MarkdownFlavor::default(),
            None,
            None,
        );

        let mut workspace_index = WorkspaceIndex::new();
        workspace_index.insert_file(source_file.clone(), source_index.clone());
        workspace_index.insert_file(target_file.clone(), target_index.clone());

        // Verify link is recognized
        let has_cross_file_link = source_index
            .cross_file_links
            .iter()
            .any(|link| link.target_path == "docs/guide" && link.fragment == "installation");

        assert!(
            has_cross_file_link,
            "Extension-less link in subdirectory should be recognized"
        );

        // Should validate successfully
        let md051 = MD051LinkFragments::default();
        let warnings = md051
            .cross_file_check(&source_file, &source_index, &workspace_index)
            .unwrap();

        assert_eq!(
            warnings.len(),
            0,
            "Extension-less link to existing fragment in subdirectory should be valid"
        );
    }

    /// Test that extension-less links are distinguished from fragment-only links
    #[test]
    fn test_extensionless_vs_fragment_only() {
        let temp_dir = tempdir().unwrap();
        let base_path = temp_dir.path();

        let target_file = base_path.join("other.md");
        fs::write(&target_file, "# Target Heading\n").unwrap();

        let source_file = base_path.join("main.md");
        let source_content = r#"# Main Document

## Local Section

- [Fragment only](#local-section) - should validate against THIS file
- [Extension-less cross-file](other#target-heading) - should validate against other.md
- [Extension-less missing](other#missing) - should warn about missing fragment
"#;
        fs::write(&source_file, source_content).unwrap();

        let rules = rumdl_lib::rules::all_rules(&Config::default());

        let source_content_str = fs::read_to_string(&source_file).unwrap();
        let target_content_str = fs::read_to_string(&target_file).unwrap();

        let (_, source_index) = rumdl_lib::lint_and_index(
            &source_content_str,
            &rules,
            false,
            MarkdownFlavor::default(),
            None,
            None,
        );
        let (_, target_index) = rumdl_lib::lint_and_index(
            &target_content_str,
            &rules,
            false,
            MarkdownFlavor::default(),
            None,
            None,
        );

        let mut workspace_index = WorkspaceIndex::new();
        workspace_index.insert_file(source_file.clone(), source_index.clone());
        workspace_index.insert_file(target_file.clone(), target_index.clone());

        // Fragment-only link should NOT be in cross_file_links
        let has_fragment_only = source_index
            .cross_file_links
            .iter()
            .any(|link| link.target_path.is_empty() || link.target_path == "#");

        assert!(
            !has_fragment_only,
            "Fragment-only link should NOT be in cross_file_links"
        );

        // Extension-less link SHOULD be in cross_file_links
        let has_extensionless = source_index
            .cross_file_links
            .iter()
            .any(|link| link.target_path == "other");

        assert!(
            has_extensionless,
            "Extension-less link 'other#target-heading' should be in cross_file_links"
        );

        // Run validation
        let md051 = MD051LinkFragments::default();
        let warnings = md051
            .cross_file_check(&source_file, &source_index, &workspace_index)
            .unwrap();

        // Should only warn about the missing fragment in other.md
        assert_eq!(
            warnings.len(),
            1,
            "Should only warn about missing fragment in extension-less link"
        );
        assert!(
            warnings[0].message.contains("missing"),
            "Warning should be about missing fragment"
        );
    }

    /// Test edge case: extension-less link where file doesn't exist
    #[test]
    fn test_extensionless_link_file_not_exists() {
        let temp_dir = tempdir().unwrap();
        let base_path = temp_dir.path();

        // Don't create the target file - it doesn't exist
        let source_file = base_path.join("index.md");
        let source_content = r#"# Index

Link to [non-existent](nonexistent#section).
"#;
        fs::write(&source_file, source_content).unwrap();

        let rules = rumdl_lib::rules::all_rules(&Config::default());

        let source_content_str = fs::read_to_string(&source_file).unwrap();
        let (_, source_index) = rumdl_lib::lint_and_index(
            &source_content_str,
            &rules,
            false,
            MarkdownFlavor::default(),
            None,
            None,
        );

        let mut workspace_index = WorkspaceIndex::new();
        workspace_index.insert_file(source_file.clone(), source_index.clone());

        // Link should still be recognized as cross-file (even if file doesn't exist)
        let has_cross_file_link = source_index
            .cross_file_links
            .iter()
            .any(|link| link.target_path == "nonexistent");

        assert!(
            has_cross_file_link,
            "Extension-less link should be recognized even if file doesn't exist yet"
        );

        // Validation should skip (file not in workspace index)
        let md051 = MD051LinkFragments::default();
        let warnings = md051
            .cross_file_check(&source_file, &source_index, &workspace_index)
            .unwrap();

        // No warnings because file isn't in workspace index
        assert_eq!(
            warnings.len(),
            0,
            "No warnings for files not in workspace (expected behavior)"
        );
    }

    /// Test that extension-less links work with various markdown extensions
    #[test]
    fn test_extensionless_link_markdown_variants() {
        let temp_dir = tempdir().unwrap();
        let base_path = temp_dir.path();

        // Test .markdown extension
        let target1 = base_path.join("page.markdown");
        fs::write(&target1, "# Page Markdown\n").unwrap();

        // Test .md extension
        let target2 = base_path.join("doc.md");
        fs::write(&target2, "# Doc MD\n").unwrap();

        let source_file = base_path.join("index.md");
        let source_content = r#"# Index

- [Page](page#page-markdown)
- [Doc](doc#doc-md)
"#;
        fs::write(&source_file, source_content).unwrap();

        let rules = rumdl_lib::rules::all_rules(&Config::default());

        let source_content_str = fs::read_to_string(&source_file).unwrap();
        let target1_content = fs::read_to_string(&target1).unwrap();
        let target2_content = fs::read_to_string(&target2).unwrap();

        let (_, source_index) = rumdl_lib::lint_and_index(
            &source_content_str,
            &rules,
            false,
            MarkdownFlavor::default(),
            None,
            None,
        );
        let (_, target1_index) =
            rumdl_lib::lint_and_index(&target1_content, &rules, false, MarkdownFlavor::default(), None, None);
        let (_, target2_index) =
            rumdl_lib::lint_and_index(&target2_content, &rules, false, MarkdownFlavor::default(), None, None);

        let mut workspace_index = WorkspaceIndex::new();
        workspace_index.insert_file(source_file.clone(), source_index.clone());
        workspace_index.insert_file(target1.clone(), target1_index.clone());
        workspace_index.insert_file(target2.clone(), target2_index.clone());

        // Both links should be recognized
        let has_page_link = source_index
            .cross_file_links
            .iter()
            .any(|link| link.target_path == "page");
        let has_doc_link = source_index
            .cross_file_links
            .iter()
            .any(|link| link.target_path == "doc");

        assert!(
            has_page_link && has_doc_link,
            "Both extension-less links should be recognized"
        );

        // Both should validate successfully
        let md051 = MD051LinkFragments::default();
        let warnings = md051
            .cross_file_check(&source_file, &source_index, &workspace_index)
            .unwrap();

        assert_eq!(
            warnings.len(),
            0,
            "Extension-less links to .md and .markdown files should both work"
        );
    }
}

// =============================================================================
// URL-Encoded CJK Fragment Tests
// =============================================================================
// When documentation tools, browsers, or CI/CD systems generate markdown links
// with CJK fragments, they often URL-encode non-ASCII characters. Both forms
// should work: raw CJK (#インストール) and URL-encoded (#%E3%82%A4...).

mod url_encoded_cjk_tests {
    use super::*;
    use rumdl_lib::config::{Config, MarkdownFlavor};
    use rumdl_lib::rules::MD051LinkFragments;
    use rumdl_lib::workspace_index::WorkspaceIndex;
    use std::fs;
    use tempfile::tempdir;

    /// Test: Raw CJK fragment should work (baseline)
    #[test]
    fn test_raw_cjk_fragment_works() {
        let temp_dir = tempdir().unwrap();
        let base_path = temp_dir.path();

        // Target file with Japanese heading
        let target_file = base_path.join("target.md");
        fs::write(&target_file, "# Target\n\n## インストール\n\nContent here.\n").unwrap();

        // Source file with raw CJK link
        let source_file = base_path.join("source.md");
        fs::write(&source_file, "# Source\n\n[Install](target.md#インストール)\n").unwrap();

        let rules = rumdl_lib::rules::all_rules(&Config::default());
        let target_content = fs::read_to_string(&target_file).unwrap();
        let source_content = fs::read_to_string(&source_file).unwrap();

        let (_, target_index) =
            rumdl_lib::lint_and_index(&target_content, &rules, false, MarkdownFlavor::default(), None, None);
        let (_, source_index) =
            rumdl_lib::lint_and_index(&source_content, &rules, false, MarkdownFlavor::default(), None, None);

        let mut workspace_index = WorkspaceIndex::new();
        workspace_index.insert_file(target_file.clone(), target_index);
        workspace_index.insert_file(source_file.clone(), source_index.clone());

        let md051 = MD051LinkFragments::default();
        let warnings = md051
            .cross_file_check(&source_file, &source_index, &workspace_index)
            .unwrap();

        assert!(warnings.is_empty(), "Raw CJK fragment should work: {warnings:?}");
    }

    /// Test: URL-encoded Japanese fragment should work
    /// "インストール" URL-encoded = "%E3%82%A4%E3%83%B3%E3%82%B9%E3%83%88%E3%83%BC%E3%83%AB"
    #[test]
    fn test_url_encoded_japanese_fragment() {
        let temp_dir = tempdir().unwrap();
        let base_path = temp_dir.path();

        let target_file = base_path.join("target.md");
        fs::write(&target_file, "# Target\n\n## インストール\n\nContent here.\n").unwrap();

        // Source file with URL-encoded CJK link
        let source_file = base_path.join("source.md");
        fs::write(
            &source_file,
            "# Source\n\n[Install](target.md#%E3%82%A4%E3%83%B3%E3%82%B9%E3%83%88%E3%83%BC%E3%83%AB)\n",
        )
        .unwrap();

        let rules = rumdl_lib::rules::all_rules(&Config::default());
        let target_content = fs::read_to_string(&target_file).unwrap();
        let source_content = fs::read_to_string(&source_file).unwrap();

        let (_, target_index) =
            rumdl_lib::lint_and_index(&target_content, &rules, false, MarkdownFlavor::default(), None, None);
        let (_, source_index) =
            rumdl_lib::lint_and_index(&source_content, &rules, false, MarkdownFlavor::default(), None, None);

        let mut workspace_index = WorkspaceIndex::new();
        workspace_index.insert_file(target_file.clone(), target_index);
        workspace_index.insert_file(source_file.clone(), source_index.clone());

        let md051 = MD051LinkFragments::default();
        let warnings = md051
            .cross_file_check(&source_file, &source_index, &workspace_index)
            .unwrap();

        assert!(
            warnings.is_empty(),
            "URL-encoded Japanese fragment should match raw anchor: {warnings:?}"
        );
    }

    /// Test: URL-encoded Korean fragment should work
    /// "한국어" URL-encoded = "%ED%95%9C%EA%B5%AD%EC%96%B4"
    #[test]
    fn test_url_encoded_korean_fragment() {
        let temp_dir = tempdir().unwrap();
        let base_path = temp_dir.path();

        let target_file = base_path.join("target.md");
        fs::write(&target_file, "# Target\n\n## 한국어\n\nKorean content.\n").unwrap();

        let source_file = base_path.join("source.md");
        fs::write(
            &source_file,
            "# Source\n\n[Korean](target.md#%ED%95%9C%EA%B5%AD%EC%96%B4)\n",
        )
        .unwrap();

        let rules = rumdl_lib::rules::all_rules(&Config::default());
        let target_content = fs::read_to_string(&target_file).unwrap();
        let source_content = fs::read_to_string(&source_file).unwrap();

        let (_, target_index) =
            rumdl_lib::lint_and_index(&target_content, &rules, false, MarkdownFlavor::default(), None, None);
        let (_, source_index) =
            rumdl_lib::lint_and_index(&source_content, &rules, false, MarkdownFlavor::default(), None, None);

        let mut workspace_index = WorkspaceIndex::new();
        workspace_index.insert_file(target_file.clone(), target_index);
        workspace_index.insert_file(source_file.clone(), source_index.clone());

        let md051 = MD051LinkFragments::default();
        let warnings = md051
            .cross_file_check(&source_file, &source_index, &workspace_index)
            .unwrap();

        assert!(
            warnings.is_empty(),
            "URL-encoded Korean fragment should match raw anchor: {warnings:?}"
        );
    }

    /// Test: URL-encoded Chinese fragment should work
    /// "中文" URL-encoded = "%E4%B8%AD%E6%96%87"
    #[test]
    fn test_url_encoded_chinese_fragment() {
        let temp_dir = tempdir().unwrap();
        let base_path = temp_dir.path();

        let target_file = base_path.join("target.md");
        fs::write(&target_file, "# Target\n\n## 中文\n\nChinese content.\n").unwrap();

        let source_file = base_path.join("source.md");
        fs::write(&source_file, "# Source\n\n[Chinese](target.md#%E4%B8%AD%E6%96%87)\n").unwrap();

        let rules = rumdl_lib::rules::all_rules(&Config::default());
        let target_content = fs::read_to_string(&target_file).unwrap();
        let source_content = fs::read_to_string(&source_file).unwrap();

        let (_, target_index) =
            rumdl_lib::lint_and_index(&target_content, &rules, false, MarkdownFlavor::default(), None, None);
        let (_, source_index) =
            rumdl_lib::lint_and_index(&source_content, &rules, false, MarkdownFlavor::default(), None, None);

        let mut workspace_index = WorkspaceIndex::new();
        workspace_index.insert_file(target_file.clone(), target_index);
        workspace_index.insert_file(source_file.clone(), source_index.clone());

        let md051 = MD051LinkFragments::default();
        let warnings = md051
            .cross_file_check(&source_file, &source_index, &workspace_index)
            .unwrap();

        assert!(
            warnings.is_empty(),
            "URL-encoded Chinese fragment should match raw anchor: {warnings:?}"
        );
    }

    /// Test: Mixed encoding (ASCII + URL-encoded CJK)
    /// "mixed-テスト" with テスト URL-encoded = "mixed-%E3%83%86%E3%82%B9%E3%83%88"
    #[test]
    fn test_mixed_encoding_fragment() {
        let temp_dir = tempdir().unwrap();
        let base_path = temp_dir.path();

        let target_file = base_path.join("target.md");
        fs::write(&target_file, "# Target\n\n## Mixed テスト\n\nMixed content.\n").unwrap();

        let source_file = base_path.join("source.md");
        // GitHub generates: #mixed-テスト, URL-encoded: #mixed-%E3%83%86%E3%82%B9%E3%83%88
        fs::write(
            &source_file,
            "# Source\n\n[Mixed](target.md#mixed-%E3%83%86%E3%82%B9%E3%83%88)\n",
        )
        .unwrap();

        let rules = rumdl_lib::rules::all_rules(&Config::default());
        let target_content = fs::read_to_string(&target_file).unwrap();
        let source_content = fs::read_to_string(&source_file).unwrap();

        let (_, target_index) =
            rumdl_lib::lint_and_index(&target_content, &rules, false, MarkdownFlavor::default(), None, None);
        let (_, source_index) =
            rumdl_lib::lint_and_index(&source_content, &rules, false, MarkdownFlavor::default(), None, None);

        let mut workspace_index = WorkspaceIndex::new();
        workspace_index.insert_file(target_file.clone(), target_index);
        workspace_index.insert_file(source_file.clone(), source_index.clone());

        let md051 = MD051LinkFragments::default();
        let warnings = md051
            .cross_file_check(&source_file, &source_index, &workspace_index)
            .unwrap();

        assert!(
            warnings.is_empty(),
            "Mixed ASCII + URL-encoded CJK should work: {warnings:?}"
        );
    }

    /// Test: Invalid URL encoding falls back gracefully
    #[test]
    fn test_invalid_url_encoding_fallback() {
        let temp_dir = tempdir().unwrap();
        let base_path = temp_dir.path();

        let target_file = base_path.join("target.md");
        fs::write(&target_file, "# Target\n\n## Valid Heading\n\nContent.\n").unwrap();

        // Invalid URL encoding: %ZZ is not valid
        let source_file = base_path.join("source.md");
        fs::write(&source_file, "# Source\n\n[Bad](target.md#%ZZ%invalid)\n").unwrap();

        let rules = rumdl_lib::rules::all_rules(&Config::default());
        let target_content = fs::read_to_string(&target_file).unwrap();
        let source_content = fs::read_to_string(&source_file).unwrap();

        let (_, target_index) =
            rumdl_lib::lint_and_index(&target_content, &rules, false, MarkdownFlavor::default(), None, None);
        let (_, source_index) =
            rumdl_lib::lint_and_index(&source_content, &rules, false, MarkdownFlavor::default(), None, None);

        let mut workspace_index = WorkspaceIndex::new();
        workspace_index.insert_file(target_file.clone(), target_index);
        workspace_index.insert_file(source_file.clone(), source_index.clone());

        let md051 = MD051LinkFragments::default();
        let warnings = md051
            .cross_file_check(&source_file, &source_index, &workspace_index)
            .unwrap();

        // Should still warn (invalid encoding doesn't match any anchor)
        assert_eq!(warnings.len(), 1, "Invalid URL encoding should warn");
    }

    /// Test: Case-insensitive URL encoding (%E3 vs %e3)
    #[test]
    fn test_url_encoding_case_insensitive() {
        let temp_dir = tempdir().unwrap();
        let base_path = temp_dir.path();

        let target_file = base_path.join("target.md");
        fs::write(&target_file, "# Target\n\n## テスト\n\nContent.\n").unwrap();

        // Use lowercase hex: %e3%83%86%e3%82%b9%e3%83%88 instead of %E3%83%86%E3%82%B9%E3%83%88
        let source_file = base_path.join("source.md");
        fs::write(
            &source_file,
            "# Source\n\n[Test](target.md#%e3%83%86%e3%82%b9%e3%83%88)\n",
        )
        .unwrap();

        let rules = rumdl_lib::rules::all_rules(&Config::default());
        let target_content = fs::read_to_string(&target_file).unwrap();
        let source_content = fs::read_to_string(&source_file).unwrap();

        let (_, target_index) =
            rumdl_lib::lint_and_index(&target_content, &rules, false, MarkdownFlavor::default(), None, None);
        let (_, source_index) =
            rumdl_lib::lint_and_index(&source_content, &rules, false, MarkdownFlavor::default(), None, None);

        let mut workspace_index = WorkspaceIndex::new();
        workspace_index.insert_file(target_file.clone(), target_index);
        workspace_index.insert_file(source_file.clone(), source_index.clone());

        let md051 = MD051LinkFragments::default();
        let warnings = md051
            .cross_file_check(&source_file, &source_index, &workspace_index)
            .unwrap();

        assert!(warnings.is_empty(), "Lowercase URL encoding should work: {warnings:?}");
    }

    /// Test: CJK heading with spaces becomes hyphenated anchor
    /// "한국어 테스트" -> "#한국어-테스트" URL-encoded = "#%ED%95%9C%EA%B5%AD%EC%96%B4-%ED%85%8C%EC%8A%A4%ED%8A%B8"
    #[test]
    fn test_url_encoded_cjk_with_spaces() {
        let temp_dir = tempdir().unwrap();
        let base_path = temp_dir.path();

        let target_file = base_path.join("target.md");
        fs::write(&target_file, "# Target\n\n## 한국어 테스트\n\nContent.\n").unwrap();

        // GitHub converts spaces to hyphens: 한국어-테스트
        let source_file = base_path.join("source.md");
        fs::write(
            &source_file,
            "# Source\n\n[Test](target.md#%ED%95%9C%EA%B5%AD%EC%96%B4-%ED%85%8C%EC%8A%A4%ED%8A%B8)\n",
        )
        .unwrap();

        let rules = rumdl_lib::rules::all_rules(&Config::default());
        let target_content = fs::read_to_string(&target_file).unwrap();
        let source_content = fs::read_to_string(&source_file).unwrap();

        let (_, target_index) =
            rumdl_lib::lint_and_index(&target_content, &rules, false, MarkdownFlavor::default(), None, None);
        let (_, source_index) =
            rumdl_lib::lint_and_index(&source_content, &rules, false, MarkdownFlavor::default(), None, None);

        let mut workspace_index = WorkspaceIndex::new();
        workspace_index.insert_file(target_file.clone(), target_index);
        workspace_index.insert_file(source_file.clone(), source_index.clone());

        let md051 = MD051LinkFragments::default();
        let warnings = md051
            .cross_file_check(&source_file, &source_index, &workspace_index)
            .unwrap();

        assert!(
            warnings.is_empty(),
            "URL-encoded CJK with spaces->hyphens should work: {warnings:?}"
        );
    }
}

mod code_span_slug_tests {
    use rumdl_lib::config::MarkdownFlavor;
    use rumdl_lib::lint_context::LintContext;
    use rumdl_lib::rule::Rule;
    use rumdl_lib::rules::MD051LinkFragments;

    #[test]
    fn test_code_span_preserves_underscores_in_slug() {
        // Heading with code span: underscores are literal, not emphasis
        // GitHub generates anchor "__hello__" (preserving underscores)
        let content = "## Introduction\n\n### `__hello__`\n\nThe `__hello__` module\n\n## Summary\n\n- This should match: [`__hello__`](#__hello__)\n- This should NOT match: [`hello`](#hello)\n";
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let rule = MD051LinkFragments::new();
        let result = rule.check(&ctx).unwrap();
        // #__hello__ should match the heading, #hello should NOT match
        assert_eq!(
            result.len(),
            1,
            "Should have exactly 1 warning for #hello, got: {result:?}"
        );
        assert!(
            result[0].message.contains("#hello"),
            "Should flag #hello as non-existent, got: {}",
            result[0].message
        );
    }

    #[test]
    fn test_bare_emphasis_underscores_stripped() {
        // Heading without code span: underscores are emphasis, should be stripped
        // GitHub generates anchor "hello" (stripping emphasis underscores)
        let content =
            "### __hello__\n\n- This should match: [hello](#hello)\n- This should NOT match: [__hello__](#__hello__)\n";
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let rule = MD051LinkFragments::new();
        let result = rule.check(&ctx).unwrap();
        // #hello should match the heading, #__hello__ should NOT match
        assert_eq!(
            result.len(),
            1,
            "Should have exactly 1 warning for #__hello__, got: {result:?}"
        );
        assert!(
            result[0].message.contains("#__hello__"),
            "Should flag #__hello__ as non-existent, got: {}",
            result[0].message
        );
    }

    #[test]
    fn test_mixed_code_and_emphasis() {
        // Mixed: code span preserves underscores, emphasis strips them
        let content = "### `__init__` method for __MyClass__\n\n- [correct](#__init__-method-for-myclass)\n";
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let rule = MD051LinkFragments::new();
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "Link #__init__-method-for-myclass should match, got: {result:?}"
        );
    }

    #[test]
    fn test_multiple_code_spans_in_heading() {
        // Two code spans in one heading: each preserves its underscore content
        let content = "## `__a__` and `__b__`\n\n- [link](#__a__-and-__b__)\n";
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let rule = MD051LinkFragments::new();
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "Link #__a__-and-__b__ should match heading with two code spans, got: {result:?}"
        );
    }

    #[test]
    fn test_multiple_code_spans_wrong_slug() {
        // Wrong slug that strips underscores should NOT match
        let content = "## `__a__` and `__b__`\n\n- [link](#a-and-b)\n";
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let rule = MD051LinkFragments::new();
        let result = rule.check(&ctx).unwrap();
        assert_eq!(
            result.len(),
            1,
            "Link #a-and-b should NOT match heading with code spans, got: {result:?}"
        );
    }

    #[test]
    fn test_code_span_with_parentheses() {
        // Parentheses are stripped by the character filter, spaces become hyphens
        let content = "## `__init__(self, name)`\n\n- [link](#__init__self-name)\n";
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let rule = MD051LinkFragments::new();
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "Link #__init__self-name should match heading with parens in code span, got: {result:?}"
        );
    }

    #[test]
    fn test_digit_starting_custom_id_on_non_heading() {
        // Custom anchor IDs starting with a digit on non-heading lines
        let content = "Third-Party Library { #3rd-party }\n\n:   Some definition.\n\n[link](#3rd-party)\n";
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let rule = MD051LinkFragments::new();
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "Link #3rd-party should match non-heading anchor {{ #3rd-party }}, got: {result:?}"
        );
    }

    #[test]
    fn test_digit_starting_custom_id_on_heading() {
        // Custom anchor IDs starting with a digit on headings (regression test)
        let content = "# Third-Party Library { #3rd-party }\n\n[link](#3rd-party)\n";
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let rule = MD051LinkFragments::new();
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "Link #3rd-party should match heading anchor {{ #3rd-party }}, got: {result:?}"
        );
    }

    #[test]
    fn test_various_digit_starting_ids() {
        // Multiple digit-starting IDs with different formats
        let content = "\
Section One { #1 }\n\
\n\
Section Two { #123-foo }\n\
\n\
Section Three { #1st-section }\n\
\n\
Section Four { #2nd_item }\n\
\n\
[one](#1)\n\
[two](#123-foo)\n\
[three](#1st-section)\n\
[four](#2nd_item)\n";
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let rule = MD051LinkFragments::new();
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "All digit-starting anchor links should resolve, got: {result:?}"
        );
    }

    #[test]
    fn test_digit_starting_id_with_class() {
        // Digit-starting ID combined with a class in attr_list syntax
        let content = "Term { #3rd-party .glossary }\n\n[link](#3rd-party)\n";
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let rule = MD051LinkFragments::new();
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "Link #3rd-party should match anchor with class, got: {result:?}"
        );
    }

    #[test]
    fn test_digit_starting_id_invalid_link_still_warns() {
        // A digit-starting anchor exists but the link points elsewhere
        let content = "Term { #3rd-party }\n\n[link](#nonexistent)\n";
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let rule = MD051LinkFragments::new();
        let result = rule.check(&ctx).unwrap();
        assert_eq!(
            result.len(),
            1,
            "Link #nonexistent should still be flagged even with digit-starting anchors present, got: {result:?}"
        );
    }
}

/// Regression tests for rvben/rumdl-vscode#113: HTML comments in headings were
/// being baked into the anchor (e.g. `hello----world---`) instead of being
/// stripped, so links that match the actually-rendered anchor (`hello-` on
/// GitHub, `title` on MkDocs) were flagged as missing.
mod html_comment_in_heading_regression {
    use super::*;

    #[test]
    fn github_style_accepts_post_comment_trailing_hyphen() {
        // Verified against GitHub.com: `# Hello <!-- world -->` renders with
        // anchor `hello-` (the trailing space before the comment becomes a
        // single hyphen; the comment itself contributes nothing).
        let content = "# Hello <!-- world -->\n\n[link](#hello-)\n";
        let ctx = LintContext::new(content, rumdl_lib::config::MarkdownFlavor::Standard, None);
        let rule = MD051LinkFragments::with_anchor_style(AnchorStyle::GitHub);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "#hello- must match GitHub-rendered anchor, got: {result:?}"
        );
    }

    #[test]
    fn github_style_rejects_pre_fix_leaky_anchor() {
        // Before the fix, rumdl generated `hello----world---` for the same
        // heading. Any link that previously validated against that leaky
        // anchor must now be flagged.
        let content = "# Hello <!-- world -->\n\n[link](#hello----world---)\n";
        let ctx = LintContext::new(content, rumdl_lib::config::MarkdownFlavor::Standard, None);
        let rule = MD051LinkFragments::with_anchor_style(AnchorStyle::GitHub);
        let result = rule.check(&ctx).unwrap();
        assert_eq!(
            result.len(),
            1,
            "leaky anchor containing comment text must be flagged, got: {result:?}"
        );
    }

    #[test]
    fn kramdown_gfm_style_accepts_leading_comment_hyphen() {
        // Verified against kramdown 2.5.1 with GFM input: the space between a
        // stripped leading comment and the heading text becomes a leading hyphen.
        let content = "# <!-- hidden --> Title\n\n[link](#-title)\n";
        let ctx = LintContext::new(content, rumdl_lib::config::MarkdownFlavor::Standard, None);
        let rule = MD051LinkFragments::with_anchor_style(AnchorStyle::KramdownGfm);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "#-title must match kramdown-GFM anchor for leading comment, got: {result:?}"
        );
    }

    #[test]
    fn python_markdown_style_accepts_collapsed_anchor() {
        // Verified against Python-Markdown 3.x TOC extension: comments never
        // enter the anchor, surrounding whitespace collapses via `[-\s]+`.
        let content = "# Hello <!-- world -->\n\n[link](#hello)\n";
        let ctx = LintContext::new(content, rumdl_lib::config::MarkdownFlavor::Standard, None);
        let rule = MD051LinkFragments::with_anchor_style(AnchorStyle::PythonMarkdown);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "#hello must match Python-Markdown TOC anchor, got: {result:?}"
        );
    }
}

mod ignored_pattern_tests {
    use rumdl_lib::lint_context::LintContext;
    use rumdl_lib::rule::Rule;
    use rumdl_lib::rules::MD051LinkFragments;
    use rumdl_lib::rules::md051_link_fragments::MD051Config;

    #[test]
    fn test_ignored_pattern_skips_matching_fragment() {
        // ignored_pattern matches on the fragment text (without the leading #).
        // A fragment that matches the pattern should never produce a warning,
        // even when the heading does not exist.
        let config = MD051Config {
            ignored_pattern: Some("^section-".to_string()),
            ..MD051Config::default()
        };
        let rule = MD051LinkFragments::from_config_struct(config);
        let content = "# Real heading\n\n[link](#section-missing)\n";
        let ctx = LintContext::new(content, rumdl_lib::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "fragment matching ignored_pattern must be skipped, got {result:?}"
        );
    }

    #[test]
    fn test_ignored_pattern_does_not_skip_non_matching_fragment() {
        let config = MD051Config {
            ignored_pattern: Some("^section-".to_string()),
            ..MD051Config::default()
        };
        let rule = MD051LinkFragments::from_config_struct(config);
        let content = "# Real heading\n\n[link](#other-missing)\n";
        let ctx = LintContext::new(content, rumdl_lib::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert_eq!(result.len(), 1, "non-matching fragment must still warn, got {result:?}");
    }

    #[test]
    fn test_ignored_pattern_default_unset_skips_nothing() {
        let rule = MD051LinkFragments::from_config_struct(MD051Config::default());
        let content = "# Real heading\n\n[link](#anything-missing)\n";
        let ctx = LintContext::new(content, rumdl_lib::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert_eq!(
            result.len(),
            1,
            "default empty pattern must not skip anything, got {result:?}"
        );
    }

    #[test]
    fn test_ignored_pattern_invalid_regex_is_treated_as_no_filter() {
        // Defensive: an invalid regex should not crash; treat as if unset.
        let config = MD051Config {
            ignored_pattern: Some("[unterminated".to_string()),
            ..MD051Config::default()
        };
        let rule = MD051LinkFragments::from_config_struct(config);
        let content = "# Real heading\n\n[link](#missing)\n";
        let ctx = LintContext::new(content, rumdl_lib::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert_eq!(
            result.len(),
            1,
            "invalid regex must not silently swallow violations, got {result:?}"
        );
    }

    #[test]
    fn test_ignored_pattern_kebab_case_parses() {
        let toml_str = "ignored-pattern = \"^x-\"\n";
        let config: MD051Config = toml::from_str(toml_str).unwrap();
        assert_eq!(config.ignored_pattern.as_deref(), Some("^x-"));
    }

    #[test]
    fn test_ignored_pattern_snake_case_alias_parses() {
        let toml_str = "ignored_pattern = \"^x-\"\n";
        let config: MD051Config = toml::from_str(toml_str).unwrap();
        assert_eq!(config.ignored_pattern.as_deref(), Some("^x-"));
    }
}

mod ignore_case_tests {
    use rumdl_lib::lint_context::LintContext;
    use rumdl_lib::rule::Rule;
    use rumdl_lib::rules::MD051LinkFragments;
    use rumdl_lib::rules::md051_link_fragments::MD051Config;

    #[test]
    fn test_ignore_case_default_true_accepts_case_mismatch() {
        // rumdl's default differs from markdownlint: ignore_case defaults to true,
        // so case-mismatched fragments are accepted. This preserves the long-standing
        // rumdl behavior; users seeking strict markdownlint parity must opt in
        // with ignore_case = false.
        let rule = MD051LinkFragments::from_config_struct(MD051Config::default());
        let content = "# My Heading\n\n[link](#MY-HEADING)\n";
        let ctx = LintContext::new(content, rumdl_lib::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "default ignore_case=true must accept case-only mismatches, got {result:?}"
        );
    }

    #[test]
    fn test_ignore_case_false_warns_on_case_mismatch() {
        // Opt-in markdownlint-strict mode: case-only mismatches are reported.
        let config = MD051Config {
            ignore_case: false,
            ..MD051Config::default()
        };
        let rule = MD051LinkFragments::from_config_struct(config);
        let content = "# My Heading\n\n[link](#MY-HEADING)\n";
        let ctx = LintContext::new(content, rumdl_lib::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert_eq!(
            result.len(),
            1,
            "ignore_case=false must flag case-only mismatch, got {result:?}"
        );
    }

    #[test]
    fn test_ignore_case_false_accepts_exact_match() {
        let config = MD051Config {
            ignore_case: false,
            ..MD051Config::default()
        };
        let rule = MD051LinkFragments::from_config_struct(config);
        let content = "# My Heading\n\n[link](#my-heading)\n";
        let ctx = LintContext::new(content, rumdl_lib::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "ignore_case=false must accept exact-case match, got {result:?}"
        );
    }

    #[test]
    fn test_ignore_case_false_warns_on_unknown_fragment() {
        let config = MD051Config {
            ignore_case: false,
            ..MD051Config::default()
        };
        let rule = MD051LinkFragments::from_config_struct(config);
        let content = "# My Heading\n\n[link](#totally-different)\n";
        let ctx = LintContext::new(content, rumdl_lib::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert_eq!(result.len(), 1, "unknown fragment must always warn, got {result:?}");
    }

    #[test]
    fn test_ignore_case_kebab_case_parses() {
        let toml_str = "ignore-case = false\n";
        let config: MD051Config = toml::from_str(toml_str).unwrap();
        assert!(!config.ignore_case);
    }

    #[test]
    fn test_ignore_case_snake_case_alias_parses() {
        let toml_str = "ignore_case = false\n";
        let config: MD051Config = toml::from_str(toml_str).unwrap();
        assert!(!config.ignore_case);
    }

    #[test]
    fn test_ignore_case_default_is_true() {
        let config = MD051Config::default();
        assert!(
            config.ignore_case,
            "rumdl default ignore_case is true to preserve permissive behavior"
        );
    }
}

#[test]
fn test_an_attribute_merely_ending_in_id_or_name_is_not_an_anchor() {
    // `data-id` and `data-name` name different attributes; the element has no id.
    let ctx = LintContext::new(
        "<a data-id=\"tracking\" data-name=\"pixel\"></a>\n\n[a](#tracking)\n[b](#pixel)\n",
        rumdl_lib::config::MarkdownFlavor::Standard,
        None,
    );
    let rule = MD051LinkFragments::new();
    let result = rule.check(&ctx).unwrap();
    assert_eq!(result.len(), 2, "{result:?}");
}

#[test]
fn test_both_the_id_and_the_name_of_one_element_are_anchors() {
    // Browsers navigate to either attribute, so both fragments reach the element.
    let ctx = LintContext::new(
        "<a name=\"legacy\" id=\"modern\"></a>\n\n[old](#legacy)\n[new](#modern)\n",
        rumdl_lib::config::MarkdownFlavor::Standard,
        None,
    );
    let rule = MD051LinkFragments::new();
    let result = rule.check(&ctx).unwrap();
    assert!(result.is_empty(), "{result:?}");
}

#[test]
fn test_a_name_attribute_is_an_anchor_only_on_an_a_element() {
    // Fragment navigation matches `id` on any element but `name` only on `<a>`.
    let ctx = LintContext::new(
        "<div id=\"modern\" name=\"legacy\"></div>\n<A NAME=\"upper\"></A>\n\n[a](#modern)\n[b](#legacy)\n[c](#upper)\n",
        rumdl_lib::config::MarkdownFlavor::Standard,
        None,
    );
    let rule = MD051LinkFragments::new();
    let result = rule.check(&ctx).unwrap();
    assert_eq!(result.len(), 1, "{result:?}");
    assert!(result[0].message.contains("'#legacy'"), "{}", result[0].message);
}

#[test]
fn test_anchor_markup_inside_a_code_span_or_comment_is_not_a_target() {
    // None of the three elements is rendered, so none is a target.
    let ctx = LintContext::new(
        "Use `<a id=\"literal\"></a>` here.\n\n<!-- <a id=\"ghost\"></a> -->\n\n<!--\n<div id=\"hidden\"></div>\n-->\n\n[a](#literal)\n[b](#ghost)\n[c](#hidden)\n",
        rumdl_lib::config::MarkdownFlavor::Standard,
        None,
    );
    let rule = MD051LinkFragments::new();
    let result = rule.check(&ctx).unwrap();
    assert_eq!(result.len(), 3, "{result:?}");
}

#[test]
fn test_a_backslash_escaped_tag_is_not_a_target() {
    // `\<` is a literal `<`, so the markup is text in the rendered page.
    let ctx = LintContext::new(
        "Write \\<a id=\"literal\"></a> to show the syntax.\n\n[a](#literal)\n",
        rumdl_lib::config::MarkdownFlavor::Standard,
        None,
    );
    let rule = MD051LinkFragments::new();
    let result = rule.check(&ctx).unwrap();
    assert_eq!(result.len(), 1, "{result:?}");
}

#[test]
fn test_a_backslash_inside_an_html_block_escapes_nothing() {
    // CommonMark processes no escapes inside an HTML block, so the browser receives
    // a literal backslash followed by a real anchor element.
    let ctx = LintContext::new(
        "<div>\n\\<a id=\"inside\"></a>\n</div>\n\n[go](#inside)\n",
        rumdl_lib::config::MarkdownFlavor::Standard,
        None,
    );
    let rule = MD051LinkFragments::new();
    let result = rule.check(&ctx).unwrap();
    assert!(result.is_empty(), "{result:?}");
}

#[test]
fn test_markup_inside_an_image_description_defines_no_target() {
    // An image description is alt text, so the span never becomes an element.
    // The same markup in link text is rendered and does.
    let ctx = LintContext::new(
        "![<span id=\"ghost\"></span>](image.png)\n\n[<span id=\"real\"></span>](other.md)\n\n[go](#ghost) [go](#real)\n",
        rumdl_lib::config::MarkdownFlavor::Standard,
        None,
    );
    let rule = MD051LinkFragments::new();
    let result = rule.check(&ctx).unwrap();
    assert_eq!(result.len(), 1, "{result:?}");
    assert!(result[0].message.contains("ghost"), "{result:?}");
}

#[test]
fn test_a_tag_name_inside_an_html_block_follows_the_browser() {
    // Inside raw HTML the browser reads a tag name up to the next whitespace, `/`
    // or `>`, so `<x-élément>` is an element there. Inline, CommonMark's stricter
    // grammar makes the same text prose.
    let ctx = LintContext::new(
        "<div>\n<x-élément id=\"target\"></x-élément>\n</div>\n\nInline <x-élément id=\"inline\"></x-élément> text.\n\n[go](#target) [go](#inline)\n",
        rumdl_lib::config::MarkdownFlavor::Standard,
        None,
    );
    let rule = MD051LinkFragments::new();
    let result = rule.check(&ctx).unwrap();
    assert_eq!(result.len(), 1, "{result:?}");
    assert!(result[0].message.contains("inline"), "{result:?}");
}

#[test]
fn test_a_quoted_attribute_value_may_contain_a_closing_angle_bracket() {
    let ctx = LintContext::new(
        "<a title=\"a > b\" id=\"quoted\"></a>\n\n[a](#quoted)\n",
        rumdl_lib::config::MarkdownFlavor::Standard,
        None,
    );
    let rule = MD051LinkFragments::new();
    let result = rule.check(&ctx).unwrap();
    assert!(result.is_empty(), "{result:?}");
}

#[test]
fn test_an_escaped_tag_does_not_hide_the_element_written_inside_it() {
    // `\<span` is text, so the `<a>` where its attribute value would be is a
    // real element.
    let ctx = LintContext::new(
        "Text \\<span title='<a id=\"real\"></a>'> text\n\n[go](#real)\n",
        rumdl_lib::config::MarkdownFlavor::Standard,
        None,
    );
    let rule = MD051LinkFragments::new();
    let result = rule.check(&ctx).unwrap();
    assert!(result.is_empty(), "{result:?}");
}

mod cross_file_options_tests {
    use rumdl_lib::config::{Config, MarkdownFlavor};
    use rumdl_lib::rule::Rule;
    use rumdl_lib::rules::MD051LinkFragments;
    use rumdl_lib::rules::md051_link_fragments::MD051Config;
    use rumdl_lib::workspace_index::WorkspaceIndex;
    use std::fs;
    use tempfile::tempdir;

    /// Helper: index two files (`source.md` linking to `target.md`) into a workspace.
    fn build_two_file_workspace(
        source_content: &str,
        target_content: &str,
    ) -> (
        std::path::PathBuf,
        rumdl_lib::workspace_index::FileIndex,
        WorkspaceIndex,
        tempfile::TempDir,
    ) {
        let temp_dir = tempdir().unwrap();
        let base = temp_dir.path();
        let source_file = base.join("source.md");
        let target_file = base.join("target.md");
        fs::write(&source_file, source_content).unwrap();
        fs::write(&target_file, target_content).unwrap();

        let rules = rumdl_lib::rules::all_rules(&Config::default());
        let (_, source_index) =
            rumdl_lib::lint_and_index(source_content, &rules, false, MarkdownFlavor::default(), None, None);
        let (_, target_index) =
            rumdl_lib::lint_and_index(target_content, &rules, false, MarkdownFlavor::default(), None, None);

        let mut workspace_index = WorkspaceIndex::new();
        workspace_index.insert_file(source_file.clone(), source_index.clone());
        workspace_index.insert_file(target_file, target_index);

        (source_file, source_index, workspace_index, temp_dir)
    }

    #[test]
    fn test_cross_file_ignored_pattern_skips_matching_fragment() {
        let (source_file, source_index, workspace_index, _td) =
            build_two_file_workspace("[missing](target.md#fn:1)\n", "# Real heading\n");

        let rule = MD051LinkFragments::from_config_struct(MD051Config {
            ignored_pattern: Some("^fn:".to_string()),
            ..MD051Config::default()
        });
        let warnings = rule
            .cross_file_check(&source_file, &source_index, &workspace_index)
            .unwrap();
        assert!(
            warnings.is_empty(),
            "cross-file fragment matching ignored_pattern must be skipped, got {warnings:?}"
        );
    }

    #[test]
    fn test_cross_file_ignored_pattern_does_not_skip_non_matching_fragment() {
        let (source_file, source_index, workspace_index, _td) =
            build_two_file_workspace("[missing](target.md#other-missing)\n", "# Real heading\n");

        let rule = MD051LinkFragments::from_config_struct(MD051Config {
            ignored_pattern: Some("^fn:".to_string()),
            ..MD051Config::default()
        });
        let warnings = rule
            .cross_file_check(&source_file, &source_index, &workspace_index)
            .unwrap();
        assert_eq!(
            warnings.len(),
            1,
            "non-matching cross-file fragment must still warn, got {warnings:?}"
        );
    }

    #[test]
    fn test_cross_file_ignore_case_default_true_accepts_case_mismatch() {
        let (source_file, source_index, workspace_index, _td) =
            build_two_file_workspace("[link](target.md#MY-HEADING)\n", "# My Heading\n");

        let rule = MD051LinkFragments::from_config_struct(MD051Config::default());
        let warnings = rule
            .cross_file_check(&source_file, &source_index, &workspace_index)
            .unwrap();
        assert!(
            warnings.is_empty(),
            "default ignore_case=true must accept cross-file case-only mismatches, got {warnings:?}"
        );
    }

    #[test]
    fn test_cross_file_ignore_case_false_warns_on_case_mismatch() {
        let (source_file, source_index, workspace_index, _td) =
            build_two_file_workspace("[link](target.md#MY-HEADING)\n", "# My Heading\n");

        let rule = MD051LinkFragments::from_config_struct(MD051Config {
            ignore_case: false,
            ..MD051Config::default()
        });
        let warnings = rule
            .cross_file_check(&source_file, &source_index, &workspace_index)
            .unwrap();
        assert_eq!(
            warnings.len(),
            1,
            "ignore_case=false must flag cross-file case-only mismatch, got {warnings:?}"
        );
    }

    #[test]
    fn test_cross_file_ignore_case_false_accepts_exact_match() {
        let (source_file, source_index, workspace_index, _td) =
            build_two_file_workspace("[link](target.md#my-heading)\n", "# My Heading\n");

        let rule = MD051LinkFragments::from_config_struct(MD051Config {
            ignore_case: false,
            ..MD051Config::default()
        });
        let warnings = rule
            .cross_file_check(&source_file, &source_index, &workspace_index)
            .unwrap();
        assert!(
            warnings.is_empty(),
            "ignore_case=false must accept cross-file exact-case match, got {warnings:?}"
        );
    }

    #[test]
    fn test_cross_file_ignore_case_false_accepts_html_anchor_exact_case() {
        let (source_file, source_index, workspace_index, _td) =
            build_two_file_workspace("[link](target.md#MyAnchor)\n", "<a id=\"MyAnchor\">target</a>\n");

        let rule = MD051LinkFragments::from_config_struct(MD051Config {
            ignore_case: false,
            ..MD051Config::default()
        });
        let warnings = rule
            .cross_file_check(&source_file, &source_index, &workspace_index)
            .unwrap();
        assert!(
            warnings.is_empty(),
            "ignore_case=false must accept cross-file HTML anchor with matching original case, got {warnings:?}"
        );
    }

    #[test]
    fn test_cross_file_anchor_attributes_are_matched_by_whole_name() {
        let (source_file, source_index, workspace_index, _td) = build_two_file_workspace(
            "[a](target.md#tracking)\n[b](target.md#legacy)\n[c](target.md#modern)\n",
            "<a data-id=\"tracking\" name=\"legacy\" id=\"modern\">target</a>\n",
        );

        let rule = MD051LinkFragments::from_config_struct(MD051Config::default());
        let warnings = rule
            .cross_file_check(&source_file, &source_index, &workspace_index)
            .unwrap();
        assert_eq!(warnings.len(), 1, "only #tracking names no attribute, got {warnings:?}");
        assert!(warnings[0].message.contains("'tracking'"), "{}", warnings[0].message);
    }

    #[test]
    fn test_cross_file_name_attribute_is_an_anchor_only_on_an_a_element() {
        let (source_file, source_index, workspace_index, _td) = build_two_file_workspace(
            "[a](target.md#modern)\n[b](target.md#legacy)\n",
            "<div id=\"modern\" name=\"legacy\">target</div>\n",
        );

        let rule = MD051LinkFragments::from_config_struct(MD051Config::default());
        let warnings = rule
            .cross_file_check(&source_file, &source_index, &workspace_index)
            .unwrap();
        assert_eq!(warnings.len(), 1, "a div has no name anchor, got {warnings:?}");
        assert!(warnings[0].message.contains("'legacy'"), "{}", warnings[0].message);
    }

    #[test]
    fn test_cross_file_anchor_markup_inside_a_comment_or_code_span_is_not_a_target() {
        let (source_file, source_index, workspace_index, _td) = build_two_file_workspace(
            "[a](target.md#ghost)\n[b](target.md#literal)\n",
            "<!-- <a id=\"ghost\"></a> -->\n\nUse `<a id=\"literal\"></a>` here.\n",
        );

        let rule = MD051LinkFragments::from_config_struct(MD051Config::default());
        let warnings = rule
            .cross_file_check(&source_file, &source_index, &workspace_index)
            .unwrap();
        assert_eq!(warnings.len(), 2, "neither element is rendered, got {warnings:?}");
    }

    #[test]
    fn test_cross_file_a_backslash_inside_an_html_block_escapes_nothing() {
        let (source_file, source_index, workspace_index, _td) =
            build_two_file_workspace("[a](target.md#inside)\n", "<div>\n\\<a id=\"inside\"></a>\n</div>\n");

        let rule = MD051LinkFragments::from_config_struct(MD051Config::default());
        let warnings = rule
            .cross_file_check(&source_file, &source_index, &workspace_index)
            .unwrap();
        assert!(
            warnings.is_empty(),
            "the element inside the HTML block is a target, got {warnings:?}"
        );
    }

    #[test]
    fn test_cross_file_targets_are_read_as_the_browser_creates_them() {
        // The indexed file defines `inside` through a tag name only raw HTML
        // allows, and nothing at all through the span in an image description.
        let (source_file, source_index, workspace_index, _td) = build_two_file_workspace(
            "[a](target.md#inside) [b](target.md#ghost)\n",
            "<div>\n<x-élément id=\"inside\"></x-élément>\n</div>\n\n![<span id=\"ghost\"></span>](x.png)\n",
        );

        let rule = MD051LinkFragments::from_config_struct(MD051Config::default());
        let warnings = rule
            .cross_file_check(&source_file, &source_index, &workspace_index)
            .unwrap();
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert!(warnings[0].message.contains("ghost"), "{warnings:?}");
    }

    #[test]
    fn test_cross_file_ignore_case_false_warns_on_html_anchor_case_mismatch() {
        let (source_file, source_index, workspace_index, _td) =
            build_two_file_workspace("[link](target.md#myanchor)\n", "<a id=\"MyAnchor\">target</a>\n");

        let rule = MD051LinkFragments::from_config_struct(MD051Config {
            ignore_case: false,
            ..MD051Config::default()
        });
        let warnings = rule
            .cross_file_check(&source_file, &source_index, &workspace_index)
            .unwrap();
        assert_eq!(
            warnings.len(),
            1,
            "ignore_case=false must flag cross-file HTML anchor case mismatch, got {warnings:?}"
        );
    }

    #[test]
    fn test_cross_file_ignore_case_true_accepts_html_anchor_case_mismatch() {
        let (source_file, source_index, workspace_index, _td) =
            build_two_file_workspace("[link](target.md#myanchor)\n", "<a id=\"MyAnchor\">target</a>\n");

        let rule = MD051LinkFragments::from_config_struct(MD051Config::default());
        let warnings = rule
            .cross_file_check(&source_file, &source_index, &workspace_index)
            .unwrap();
        assert!(
            warnings.is_empty(),
            "default ignore_case=true must accept cross-file HTML anchor case-only mismatches, got {warnings:?}"
        );
    }

    #[test]
    fn test_cross_file_ignore_case_false_accepts_attribute_anchor_exact_case() {
        let (source_file, source_index, workspace_index, _td) =
            build_two_file_workspace("[link](target.md#MyAttr)\n", "Some text { #MyAttr }\n");

        let rule = MD051LinkFragments::from_config_struct(MD051Config {
            ignore_case: false,
            ..MD051Config::default()
        });
        let warnings = rule
            .cross_file_check(&source_file, &source_index, &workspace_index)
            .unwrap();
        assert!(
            warnings.is_empty(),
            "ignore_case=false must accept cross-file attribute anchor with matching original case, got {warnings:?}"
        );
    }

    #[test]
    fn test_cross_file_ignore_case_false_warns_on_attribute_anchor_case_mismatch() {
        let (source_file, source_index, workspace_index, _td) =
            build_two_file_workspace("[link](target.md#myattr)\n", "Some text { #MyAttr }\n");

        let rule = MD051LinkFragments::from_config_struct(MD051Config {
            ignore_case: false,
            ..MD051Config::default()
        });
        let warnings = rule
            .cross_file_check(&source_file, &source_index, &workspace_index)
            .unwrap();
        assert_eq!(
            warnings.len(),
            1,
            "ignore_case=false must flag cross-file attribute anchor case mismatch, got {warnings:?}"
        );
    }

    #[test]
    fn test_cross_file_ignore_case_false_accepts_custom_heading_id_exact_case() {
        let (source_file, source_index, workspace_index, _td) =
            build_two_file_workspace("[link](target.md#CustomID)\n", "## Heading {#CustomID}\n");

        let rule = MD051LinkFragments::from_config_struct(MD051Config {
            ignore_case: false,
            ..MD051Config::default()
        });
        let warnings = rule
            .cross_file_check(&source_file, &source_index, &workspace_index)
            .unwrap();
        assert!(
            warnings.is_empty(),
            "ignore_case=false must accept cross-file custom heading ID exact-case, got {warnings:?}"
        );
    }

    #[test]
    fn test_cross_file_ignore_case_false_warns_on_custom_heading_id_case_mismatch() {
        let (source_file, source_index, workspace_index, _td) =
            build_two_file_workspace("[link](target.md#customid)\n", "## Heading {#CustomID}\n");

        let rule = MD051LinkFragments::from_config_struct(MD051Config {
            ignore_case: false,
            ..MD051Config::default()
        });
        let warnings = rule
            .cross_file_check(&source_file, &source_index, &workspace_index)
            .unwrap();
        assert_eq!(
            warnings.len(),
            1,
            "ignore_case=false must flag cross-file custom heading ID case mismatch, got {warnings:?}"
        );
    }

    #[test]
    fn test_invalid_ignored_pattern_falls_back_gracefully() {
        // An unterminated character class like "[unterminated" must not panic and
        // must not silently swallow violations — fragments are validated normally.
        let (source_file, source_index, workspace_index, _td) =
            build_two_file_workspace("[broken](target.md#missing)\n", "# Real\n");

        let rule = MD051LinkFragments::from_config_struct(MD051Config {
            ignored_pattern: Some("[unterminated".to_string()),
            ..MD051Config::default()
        });
        let warnings = rule
            .cross_file_check(&source_file, &source_index, &workspace_index)
            .unwrap();
        assert_eq!(
            warnings.len(),
            1,
            "invalid ignored_pattern must fall back to no filter and still warn on missing fragments, got {warnings:?}"
        );
    }
}

mod same_doc_html_anchor_consistency_tests {
    //! Same-document HTML anchor matching must honor `ignore_case` identically
    //! to cross-file lookups, so users get the same behavior whether linking
    //! within a file or across files.

    use rumdl_lib::config::MarkdownFlavor;
    use rumdl_lib::lint_context::LintContext;
    use rumdl_lib::rule::Rule;
    use rumdl_lib::rules::MD051LinkFragments;
    use rumdl_lib::rules::md051_link_fragments::MD051Config;

    fn check(content: &str, ignore_case: bool) -> Vec<rumdl_lib::rule::LintWarning> {
        let rule = MD051LinkFragments::from_config_struct(MD051Config {
            ignore_case,
            ..MD051Config::default()
        });
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        rule.check(&ctx).unwrap()
    }

    #[test]
    fn test_same_doc_ignore_case_true_accepts_html_anchor_case_mismatch() {
        let content = "<a id=\"MyAnchor\">target</a>\n\n[link](#myanchor)\n";
        let warnings = check(content, true);
        assert!(
            warnings.is_empty(),
            "ignore_case=true must accept same-doc HTML anchor case-only mismatches, got {warnings:?}"
        );
    }

    #[test]
    fn test_same_doc_ignore_case_false_warns_on_html_anchor_case_mismatch() {
        let content = "<a id=\"MyAnchor\">target</a>\n\n[link](#myanchor)\n";
        let warnings = check(content, false);
        assert_eq!(
            warnings.len(),
            1,
            "ignore_case=false must flag same-doc HTML anchor case mismatch, got {warnings:?}"
        );
    }

    #[test]
    fn test_same_doc_ignore_case_false_accepts_html_anchor_exact_match() {
        let content = "<a id=\"MyAnchor\">target</a>\n\n[link](#MyAnchor)\n";
        let warnings = check(content, false);
        assert!(
            warnings.is_empty(),
            "ignore_case=false must accept same-doc HTML anchor exact-case match, got {warnings:?}"
        );
    }

    #[test]
    fn test_same_doc_ignore_case_true_accepts_html_anchor_exact_match() {
        let content = "<a id=\"MyAnchor\">target</a>\n\n[link](#MyAnchor)\n";
        let warnings = check(content, true);
        assert!(
            warnings.is_empty(),
            "ignore_case=true must accept same-doc HTML anchor exact-case match, got {warnings:?}"
        );
    }
}

/// A setext underline makes a heading of the whole paragraph above it, so the
/// anchor comes from the joined text of every line. A link to the last line
/// alone has no target.
#[test]
fn test_multi_line_setext_heading_anchors_its_joined_text() {
    let content = "First line\nsecond line\n===\n\n[a](#first-line-second-line)\n[b](#second-line)\n";
    let ctx = LintContext::new(content, rumdl_lib::config::MarkdownFlavor::Standard, None);
    let rule = MD051LinkFragments::new();
    let result = rule.check(&ctx).unwrap();
    assert_eq!(
        result.len(),
        1,
        "only the link to the last line alone is broken: {result:?}"
    );
    assert_eq!(result[0].line, 6);
}

/// `{#id}` written inside a heading's text is literal text on every line but
/// the last, where it is the heading's custom id. A line of the paragraph a
/// setext underline ends is heading text, not a paragraph carrying an
/// attribute anchor, so it defines no anchor of its own.
#[test]
fn test_attribute_anchor_inside_setext_heading_text_is_not_a_target() {
    let content = "First {#id}\nsecond line\n===\n\n[x](#id)\n";
    let ctx = LintContext::new(content, rumdl_lib::config::MarkdownFlavor::Standard, None);
    let rule = MD051LinkFragments::new();
    let result = rule.check(&ctx).unwrap();
    assert_eq!(result.len(), 1, "the heading defines no `#id` anchor: {result:?}");
    assert_eq!(result[0].line, 5);
}

/// GitHub builds a heading's anchor from the rendered text, where a character
/// reference stands for its character and a backslash escape for the literal
/// punctuation after it, so the anchors spelled from the source are broken.
#[test]
fn test_github_anchor_reads_character_references_and_escapes() {
    let content = "# Guide\n\n## Vec&lt;T&gt;\n\n## Tom &amp; Jerry\n\n## The \\_\\_init\\_\\_ method\n\n\
        ## Box&#60;U&#x3E;\n\n## Tom &foo; Jerry\n\n\
        [a](#vect) [b](#tom--jerry) [c](#the-__init__-method) [d](#boxu) [e](#tom-foo-jerry)\n\n\
        [f](#veclttgt) [g](#tom-amp-jerry)\n";
    let ctx = LintContext::new(content, rumdl_lib::config::MarkdownFlavor::Standard, None);
    let rule = MD051LinkFragments::new();
    let result = rule.check(&ctx).unwrap();
    let messages: Vec<_> = result.iter().map(|w| w.message.as_str()).collect();
    assert_eq!(messages.len(), 2, "{messages:?}");
    assert!(messages[0].contains("'#veclttgt'"), "{messages:?}");
    assert!(messages[1].contains("'#tom-amp-jerry'"), "{messages:?}");
}

// Percent-encoded fragments in same-document links. A browser tries the
// fragment as written, then percent-decoded once, and the cross-file path
// already does the same.

mod percent_encoded_fragments {
    use rumdl_lib::config::MarkdownFlavor;
    use rumdl_lib::lint_context::LintContext;
    use rumdl_lib::rule::Rule;
    use rumdl_lib::rules::MD051LinkFragments;
    use rumdl_lib::rules::md051_link_fragments::MD051Config;

    fn flagged_with(rule: &MD051LinkFragments, content: &str, flavor: MarkdownFlavor) -> Vec<String> {
        let ctx = LintContext::new(content, flavor, None);
        rule.check(&ctx).unwrap().into_iter().map(|w| w.message).collect()
    }

    fn flagged(content: &str) -> Vec<String> {
        flagged_with(&MD051LinkFragments::new(), content, MarkdownFlavor::Standard)
    }

    fn resolves(content: &str) {
        let messages = flagged(content);
        assert!(messages.is_empty(), "expected every fragment to resolve: {messages:?}");
    }

    fn flags(content: &str, fragment: &str) {
        let messages = flagged(content);
        assert_eq!(messages.len(), 1, "expected one warning: {messages:?}");
        assert!(
            messages[0].contains(&format!("'#{fragment}'")),
            "expected '#{fragment}' to be flagged: {messages:?}"
        );
    }

    #[test]
    fn encoded_latin_heading_resolves() {
        resolves("# Héllo Wörld\n\n[a](#h%C3%A9llo-w%C3%B6rld)\n");
    }

    #[test]
    fn encoded_cjk_heading_resolves() {
        resolves("# 日本語 見出し\n\n[a](#%E6%97%A5%E6%9C%AC%E8%AA%9E-%E8%A6%8B%E5%87%BA%E3%81%97)\n");
    }

    #[test]
    fn lowercase_hex_resolves() {
        resolves("# Héllo\n\n[a](#h%c3%a9llo)\n");
    }

    #[test]
    fn mixed_encoded_and_raw_resolves() {
        resolves("# Héllo Wörld\n\n[a](#h%C3%A9llo-wörld)\n");
    }

    #[test]
    fn encoded_punctuation_in_html_id_resolves() {
        resolves("# T\n\n<a id=\"$defs/S3Config\"></a>\n\n[a](#%24defs/S3Config)\n");
    }

    #[test]
    fn encoded_space_in_html_id_resolves() {
        resolves("# T\n\n<div id=\"my id\">x</div>\n\n[a](#my%20id)\n");
    }

    #[test]
    fn encoded_unreserved_characters_resolve() {
        resolves("# Hello World\n\n[a](#hello%2Dworld) [b](#%68ello-world)\n");
    }

    #[test]
    fn encoded_parentheses_and_ampersand_resolve() {
        resolves("# T\n\n<a id=\"foo(bar)&baz\"></a>\n\n[a](#foo%28bar%29%26baz)\n");
    }

    #[test]
    fn encoded_custom_heading_id_resolves() {
        resolves("# Title {#my-id}\n\n[a](#my%2Did)\n");
    }

    #[test]
    fn raw_match_wins_for_an_id_that_contains_a_percent_escape() {
        resolves("# T\n\n<a id=\"caf%C3%A9\"></a>\n\n[a](#caf%C3%A9)\n");
    }

    #[test]
    fn encoded_fragment_with_no_matching_anchor_is_flagged() {
        flags("# Héllo\n\n[a](#%C3%A9nope)\n", "%C3%A9nope");
    }

    #[test]
    fn malformed_escape_is_flagged() {
        flags("# Hello\n\n[a](#%G1)\n", "%G1");
    }

    #[test]
    fn trailing_percent_is_flagged() {
        flags("# Hello\n\n[a](#hello%)\n", "hello%");
    }

    #[test]
    fn truncated_escape_is_flagged() {
        flags("# Hello\n\n[a](#hello%2)\n", "hello%2");
    }

    #[test]
    fn invalid_utf8_escape_is_flagged() {
        flags("# Hello\n\n[a](#%FF)\n", "%FF");
        flags("# Hello World\n\n[a](#hello-world%FF)\n", "hello-world%FF");
    }

    #[test]
    fn fragment_is_decoded_only_once() {
        // `%2568` decodes to `%68`, which is not `h`.
        flags("# H\n\n[a](#%2568)\n", "%2568");
    }

    #[test]
    fn case_sensitive_mode_compares_the_decoded_fragment_exactly() {
        let rule = MD051LinkFragments::from_config_struct(MD051Config {
            ignore_case: false,
            ..MD051Config::default()
        });
        let content = "# T\n\n<div id=\"Caf\u{e9}\">x</div>\n\n[ok](#Caf%C3%A9) [bad](#caf%C3%A9)\n";
        let messages = flagged_with(&rule, content, MarkdownFlavor::Standard);
        assert_eq!(messages.len(), 1, "{messages:?}");
        assert!(messages[0].contains("'#caf%C3%A9'"), "{messages:?}");
    }

    #[test]
    fn case_insensitive_mode_ignores_case_of_the_decoded_fragment() {
        resolves("# T\n\n<div id=\"Caf\u{e9}\">x</div>\n\n[a](#caf%C3%A9)\n");
    }

    #[test]
    fn encoded_fragment_resolves_under_other_anchor_styles() {
        for flavor in [MarkdownFlavor::MkDocs, MarkdownFlavor::Kramdown] {
            let messages = flagged_with(
                &MD051LinkFragments::new(),
                "# Héllo Wörld\n\n[a](#h%C3%A9llo-w%C3%B6rld)\n",
                flavor,
            );
            assert!(messages.is_empty(), "{flavor:?}: {messages:?}");
        }
    }

    #[test]
    fn pandoc_slug_resolves_when_its_punctuation_is_encoded() {
        let content = "# 5. Five things\n\n[a](#5%2E-five-things) [b](#5.-five-things)\n";
        for flavor in [MarkdownFlavor::Quarto, MarkdownFlavor::Pandoc] {
            let messages = flagged_with(&MD051LinkFragments::new(), content, flavor);
            assert!(messages.is_empty(), "{flavor:?}: {messages:?}");
        }
    }

    #[test]
    fn pandoc_slug_is_still_flagged_when_nothing_matches() {
        let content = "# 5. Five things\n\n[a](#6%2E-five-things)\n";
        let messages = flagged_with(&MD051LinkFragments::new(), content, MarkdownFlavor::Quarto);
        assert_eq!(messages.len(), 1, "{messages:?}");
    }

    #[test]
    fn frontmatter_fragment_resolves_when_encoded() {
        let rule = MD051LinkFragments::from_config_struct(MD051Config {
            check_frontmatter: true,
            ..MD051Config::default()
        });
        let content = "---\nok: '#h%C3%A9llo'\nbad: '#%C3%A9nope'\n---\n\n# Héllo\n";
        let messages = flagged_with(&rule, content, MarkdownFlavor::Standard);
        assert_eq!(messages.len(), 1, "{messages:?}");
        assert!(messages[0].contains("'#%C3%A9nope'"), "{messages:?}");
    }

    #[test]
    fn frontmatter_pandoc_slug_resolves_when_encoded() {
        let rule = MD051LinkFragments::from_config_struct(MD051Config {
            check_frontmatter: true,
            ..MD051Config::default()
        });
        let content = "---\nok: '#5%2E-five-things'\n---\n\n# 5. Five things\n";
        let messages = flagged_with(&rule, content, MarkdownFlavor::Quarto);
        assert!(messages.is_empty(), "{messages:?}");
    }
}

/// The warning names the anchor that does exist when the link is a near miss.
mod anchor_hint {
    use super::*;
    use rumdl_lib::config::MarkdownFlavor;

    fn messages(content: &str) -> Vec<String> {
        messages_with(&MD051LinkFragments::new(), content)
    }

    fn messages_with(rule: &MD051LinkFragments, content: &str) -> Vec<String> {
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        rule.check(&ctx).unwrap().into_iter().map(|w| w.message).collect()
    }

    #[test]
    fn heading_ending_in_a_comment_points_at_the_trailing_hyphen_anchor() {
        let content = "## Purpose <!-- note -->\n\n[Purpose](#purpose)\n";
        assert_eq!(
            messages(content),
            ["Link anchor '#purpose' does not exist in document headings (did you mean '#purpose-'?)"]
        );
    }

    #[test]
    fn the_anchor_the_hint_names_is_accepted() {
        assert!(messages("## Purpose <!-- note -->\n\n[Purpose](#purpose-)\n").is_empty());
    }

    #[test]
    fn the_comment_text_variants_from_the_report_point_at_the_same_anchor() {
        for fragment in ["purpose-note", "purpose----note---", "purpose--note--"] {
            let content = format!("## Purpose <!-- note -->\n\n[Purpose](#{fragment})\n");
            assert_eq!(
                messages(&content),
                [format!("Link anchor '#{fragment}' does not exist in document headings")],
                "{fragment} is not within reach of the real anchor and gets no hint"
            );
        }
    }

    #[test]
    fn a_typo_points_at_the_closest_heading() {
        let content = "# Installation\n\n[Install](#instalation)\n";
        assert_eq!(
            messages(content),
            ["Link anchor '#instalation' does not exist in document headings (did you mean '#installation'?)"]
        );
    }

    #[test]
    fn adjacent_transposition_counts_as_one_edit() {
        let content = "# Installation\n\n[Install](#instlalation)\n";
        assert_eq!(
            messages(content),
            ["Link anchor '#instlalation' does not exist in document headings (did you mean '#installation'?)"]
        );
    }

    #[test]
    fn an_unrelated_fragment_keeps_the_original_message() {
        let content = "# Installation\n\n## Usage\n\n[Other](#completely-different)\n";
        assert_eq!(
            messages(content),
            ["Link anchor '#completely-different' does not exist in document headings"]
        );
    }

    #[test]
    fn a_short_fragment_is_never_matched_by_edit_distance() {
        let content = "# FAQ\n\n[Q](#faz)\n";
        assert_eq!(
            messages(content),
            ["Link anchor '#faz' does not exist in document headings"]
        );
    }

    #[test]
    fn each_typo_points_at_its_own_heading() {
        let content = "# Setup one\n\n# Setup two\n\n[Go](#setup-ona)\n[Go](#setup-twa)\n[Go](#setup-xxx)\n";
        assert_eq!(
            messages(content),
            [
                "Link anchor '#setup-ona' does not exist in document headings (did you mean '#setup-one'?)",
                "Link anchor '#setup-twa' does not exist in document headings (did you mean '#setup-two'?)",
                "Link anchor '#setup-xxx' does not exist in document headings",
            ]
        );
    }

    #[test]
    fn the_nearest_of_several_candidates_wins_and_a_tie_gives_no_hint() {
        let content = "# Alpha one\n\n# Alpha two\n\n[Go](#alpha-xne)\n";
        // `alpha-xne` is one substitution from `alpha-one` and two from `alpha-two`.
        assert_eq!(
            messages(content),
            ["Link anchor '#alpha-xne' does not exist in document headings (did you mean '#alpha-one'?)"]
        );
        let tied = "# Alpha one\n\n# Alpha owe\n\n[Go](#alpha-ose)\n";
        assert_eq!(
            messages(tied),
            ["Link anchor '#alpha-ose' does not exist in document headings"],
            "alpha-one and alpha-owe are both one edit from alpha-ose"
        );
    }

    #[test]
    fn several_anchors_with_the_same_trimmed_form_give_no_hint() {
        let content = "# Purpose\n\n## Purpose <!-- a -->\n\n[Go](#-purpose)\n";
        // `purpose` and `purpose-` both trim to `purpose`.
        assert_eq!(
            messages(content),
            ["Link anchor '#-purpose' does not exist in document headings"]
        );
    }

    #[test]
    fn a_case_only_miss_is_named_when_matching_is_case_sensitive() {
        let rule =
            MD051LinkFragments::from_config_struct(serde_json::from_str(r#"{"ignore-case": false}"#).expect("config"));
        assert_eq!(
            messages_with(&rule, "# faq\n\n[Q](#FAQ)\n"),
            ["Link anchor '#FAQ' does not exist in document headings (did you mean '#faq'?)"]
        );
    }

    #[test]
    fn a_case_sensitive_hint_is_spelled_as_the_anchor_is_defined() {
        let rule =
            MD051LinkFragments::from_config_struct(serde_json::from_str(r#"{"ignore-case": false}"#).expect("config"));
        assert_eq!(
            messages_with(&rule, "# Title {#Custom-Id}\n\n[A](#Custom-Idd)\n"),
            ["Link anchor '#Custom-Idd' does not exist in document headings (did you mean '#Custom-Id'?)"]
        );
        assert!(messages_with(&rule, "# Title {#Custom-Id}\n\n[A](#Custom-Id)\n").is_empty());
    }

    #[test]
    fn custom_ids_and_html_anchors_are_candidates() {
        let content = "# Title {#custom-section}\n\n<a id=\"manual-anchor\"></a>\n\n\
                       [A](#custom-secton)\n[B](#manual-anchr)\n";
        assert_eq!(
            messages(content),
            [
                "Link anchor '#custom-secton' does not exist in document headings (did you mean '#custom-section'?)",
                "Link anchor '#manual-anchr' does not exist in document headings (did you mean '#manual-anchor'?)",
            ]
        );
    }

    #[test]
    fn a_frontmatter_fragment_gets_the_hint() {
        let rule = MD051LinkFragments::from_config_struct(
            serde_json::from_str(r#"{"check-frontmatter": true}"#).expect("config"),
        );
        let content = "---\nanchor: '#purpose'\n---\n\n## Purpose <!-- note -->\n";
        assert_eq!(
            messages_with(&rule, content),
            ["Link anchor '#purpose' does not exist in document headings (did you mean '#purpose-'?)"]
        );
    }
}

mod reference_definition_fragments {
    use rumdl_lib::config::{Config, MarkdownFlavor};
    use rumdl_lib::lint_context::LintContext;
    use rumdl_lib::rule::{LintWarning, Rule};
    use rumdl_lib::rules::MD051LinkFragments;
    use rumdl_lib::workspace_index::WorkspaceIndex;

    fn check(rule: &MD051LinkFragments, flavor: MarkdownFlavor, content: &str) -> Vec<LintWarning> {
        rule.check(&LintContext::new(content, flavor, None)).unwrap()
    }

    fn rule(config: &str) -> MD051LinkFragments {
        MD051LinkFragments::from_config_struct(serde_json::from_str(config).expect("config"))
    }

    /// A definition's fragment is held to exactly the rules an inline link's
    /// is: the same fragments resolve, the same are exempt, and the same
    /// messages report the rest.
    #[test]
    fn a_definition_fragment_is_checked_like_an_inline_one() {
        let fragments = [
            "setup",
            "SETUP",
            "Setup",
            "setpu",
            "set%75p",
            "skip-me",
            "fn:note",
            "+toc.slugify",
            "",
        ];
        let configs = [
            r#"{}"#,
            r#"{"ignore-case": true}"#,
            r#"{"ignore-case": false}"#,
            r#"{"ignored-pattern": "^skip-"}"#,
        ];
        for config in configs {
            let rule = rule(config);
            for flavor in [MarkdownFlavor::Standard, MarkdownFlavor::MkDocs] {
                for fragment in fragments {
                    let messages = |link: String| -> Vec<String> {
                        check(&rule, flavor, &format!("# Doc\n\n## Setup\n\n{link}\n"))
                            .into_iter()
                            .map(|w| w.message)
                            .collect()
                    };
                    let inline = messages(format!("[x](#{fragment})"));
                    let definition = messages(format!("[x]: #{fragment}"));
                    assert_eq!(definition, inline, "{config} {flavor:?} #{fragment}");
                }
            }
        }
        // The comparison is not vacuous: some fragments are reported.
        let reported = check(&rule("{}"), MarkdownFlavor::Standard, "## Setup\n\n[x]: #setpu\n");
        assert_eq!(
            reported.iter().map(|w| w.message.as_str()).collect::<Vec<_>>(),
            ["Link anchor '#setpu' does not exist in document headings (did you mean '#setup'?)"]
        );
    }

    /// Used and unused definitions are both checked, once each, and each
    /// warning covers the definition's destination.
    #[test]
    fn each_definition_is_reported_once_at_its_destination() {
        let content = "# Doc\n\n## Setup\n\nSee [the setup][used] and [again][used].\n\n\
                       [used]: #setpu\n[unused]:   <#nowhere> \"#nowhere\"\n[fine]: #setup\n";
        let warnings = check(&rule("{}"), MarkdownFlavor::Standard, content);
        let found: Vec<_> = warnings
            .iter()
            .map(|w| (w.line, w.column, w.end_line, w.end_column))
            .collect();
        assert_eq!(found, [(7, 9, 7, 15), (8, 14, 8, 22)], "{warnings:#?}");
    }

    /// Text that is not a definition of the body is not checked: frontmatter,
    /// code blocks and HTML comments.
    #[test]
    fn definitions_outside_the_body_are_not_checked() {
        let content = "---\ntitle: x\n[fm]: #nowhere\n---\n\n# Doc\n\n\
                       ```\n[code]: #nowhere\n```\n\n    [indented]: #nowhere\n\n\
                       <!--\n[comment]: #nowhere\n-->\n";
        let warnings = check(&rule("{}"), MarkdownFlavor::Standard, content);
        assert!(warnings.is_empty(), "{warnings:#?}");
    }

    /// A definition naming another file's fragment is checked against that
    /// file, by MD051 alone: the index entry does not depend on MD057.
    #[test]
    fn a_cross_file_definition_fragment_is_checked() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("a.md");
        let target = dir.path().join("b.md");
        let source_content = "# Source\n\n[gone]: b.md#missing\n[ok]: b.md#real-heading\n";
        let target_content = "# Target\n\n## Real Heading\n";
        std::fs::write(&source, source_content).unwrap();
        std::fs::write(&target, target_content).unwrap();

        let rules: Vec<_> = rumdl_lib::rules::all_rules(&Config::default())
            .into_iter()
            .filter(|rule| rule.name() != "MD057")
            .collect();
        let mut workspace = WorkspaceIndex::new();
        let mut source_index = None;
        for (path, content) in [(&source, source_content), (&target, target_content)] {
            let (_, index) = rumdl_lib::lint_and_index(
                content,
                &rules,
                false,
                MarkdownFlavor::Standard,
                Some(path.clone()),
                None,
            );
            if path == &source {
                source_index = Some(index.clone());
            }
            workspace.insert_file(path.clone(), index);
        }

        let warnings = MD051LinkFragments::default()
            .cross_file_check(&source, &source_index.unwrap(), &workspace)
            .unwrap();
        let found: Vec<_> = warnings
            .iter()
            .map(|w| (w.line, w.column, w.end_column, w.message.as_str()))
            .collect();
        assert_eq!(
            found,
            [(3, 9, 21, "Link fragment 'missing' not found in 'b.md'")],
            "{warnings:#?}"
        );
    }
}

/// Every CommonMark spelling of an inline link's destination and title is
/// checked, by the same-file check and by the cross-file one alike.
mod inline_link_forms {
    use rumdl_lib::config::{Config, MarkdownFlavor};
    use rumdl_lib::lint_context::LintContext;
    use rumdl_lib::rule::Rule;
    use rumdl_lib::rules::MD051LinkFragments;
    use rumdl_lib::workspace_index::WorkspaceIndex;

    /// Inline links with the path written as `P` and the fragment as `F`.
    const FORMS: &[&str] = &[
        "[x](P#F)",
        "[x](P#F \"#F\")",
        "[x](P#F '#F')",
        "[x](P#F (#F))",
        "[x](<P#F>)",
        "[x](<P#F> '#F')",
        "[x](P#F\n  '#F')",
        "[x](  P#F\t)",
        "[x](\nP#F\n)",
    ];

    fn link(form: &str, path: &str, fragment: &str) -> String {
        form.replace('P', path).replace('F', fragment)
    }

    #[test]
    fn every_form_of_a_same_file_link_is_checked() {
        for form in FORMS {
            for (fragment, expected) in [("missing", 1), ("setup", 0)] {
                let content = format!("# Setup\n\n{}\n", link(form, "", fragment));
                let ctx = LintContext::new(&content, MarkdownFlavor::Standard, None);
                let warnings = MD051LinkFragments::default().check(&ctx).unwrap();
                assert_eq!(warnings.len(), expected, "{content:?}: {warnings:#?}");
            }
        }
    }

    #[test]
    fn every_form_of_a_cross_file_link_is_checked() {
        let rules: Vec<_> = rumdl_lib::rules::all_rules(&Config::default())
            .into_iter()
            .filter(|rule| rule.name() != "MD057")
            .collect();
        for form in FORMS {
            // Bare destinations cannot hold a space; angle brackets can.
            let paths: &[&str] = if form.contains('<') {
                &["t.md", "f(1).md", "t x.md"]
            } else {
                &["t.md", "f(1).md", "f((1)).md"]
            };
            for path in paths {
                for (fragment, expected) in [("missing", 1), ("setup", 0)] {
                    let dir = tempfile::tempdir().unwrap();
                    let source = dir.path().join("s.md");
                    let target = dir.path().join(path);
                    let source_content = format!("{}\n", link(form, path, fragment));
                    let target_content = "# Setup\n";
                    let mut workspace = WorkspaceIndex::new();
                    let mut source_index = None;
                    for (file, content) in [(&source, source_content.as_str()), (&target, target_content)] {
                        std::fs::write(file, content).unwrap();
                        let (_, index) = rumdl_lib::lint_and_index(
                            content,
                            &rules,
                            false,
                            MarkdownFlavor::Standard,
                            Some(file.clone()),
                            None,
                        );
                        if file == &source {
                            source_index = Some(index.clone());
                        }
                        workspace.insert_file(file.clone(), index);
                    }
                    let warnings = MD051LinkFragments::default()
                        .cross_file_check(&source, &source_index.unwrap(), &workspace)
                        .unwrap();
                    assert_eq!(warnings.len(), expected, "{source_content:?}: {warnings:#?}");
                }
            }
        }
    }

    /// Containers as the prefix of a link's first line and of its
    /// continuation lines.
    const CONTAINERS: &[(&str, &str)] = &[
        ("", ""),
        ("> ", "> "),
        ("> > ", "> > "),
        (">> ", ">>"),
        ("- ", "  "),
        ("- > ", "  > "),
        ("> - ", ">   "),
        ("- ", "\t"),
        ("> -\t", ">\t  "),
    ];

    /// Inline links with the destination written as `D` and continuation
    /// lines opening with `C`: destination, title, or both on a later line.
    const WRAPPED_FORMS: &[&str] = &["[x](\nCD)", "[x](D\nC\"title\")", "[x](\nCD\nC'title')", "[x](\nC<D>)"];

    #[test]
    fn cross_file_links_wrapped_inside_containers_are_checked() {
        let rules = rumdl_lib::rules::all_rules(&Config::default());
        for (first, continuation) in CONTAINERS {
            for form in WRAPPED_FORMS {
                for (fragment, expected) in [("missing", 1), ("setup", 0)] {
                    let dir = tempfile::tempdir().unwrap();
                    let source = dir.path().join("s.md");
                    let target = dir.path().join("t.md");
                    let link = form
                        .replace('C', continuation)
                        .replace('D', &format!("t.md#{fragment}"));
                    let source_content = format!("# S\n\n{first}{link}\n");
                    let files = [(&source, source_content.as_str()), (&target, "# Setup\n")];
                    for (file, content) in files {
                        std::fs::write(file, content).unwrap();
                    }
                    let mut workspace = WorkspaceIndex::new();
                    let mut source_index = None;
                    for (file, content) in files {
                        let (warnings, index) = rumdl_lib::lint_and_index(
                            content,
                            &rules,
                            false,
                            MarkdownFlavor::Standard,
                            Some(file.clone()),
                            None,
                        );
                        assert!(
                            warnings
                                .as_ref()
                                .unwrap()
                                .iter()
                                .all(|warning| warning.rule_name.as_deref() != Some("MD057")),
                            "{content:?}: {warnings:#?}"
                        );
                        if file == &source {
                            source_index = Some(index.clone());
                        }
                        workspace.insert_file(file.clone(), index);
                    }
                    let source_index = source_index.unwrap();
                    let indexed: Vec<_> = source_index
                        .cross_file_links
                        .iter()
                        .map(|link| (link.target_path.as_str(), link.fragment.as_str(), link.line))
                        .collect();
                    assert_eq!(indexed, [("t.md", fragment, 3)], "{source_content:?}");
                    let warnings = MD051LinkFragments::default()
                        .cross_file_check(&source, &source_index, &workspace)
                        .unwrap();
                    assert_eq!(warnings.len(), expected, "{source_content:?}: {warnings:#?}");
                }
            }
        }
    }
}

/// Forgejo slugs rendered heading text with `CleanValue`: punctuation, spaces
/// and markup fold into one hyphen, while Unicode letters, numbers and `_`
/// survive.
mod forgejo_anchor_style {
    use super::*;
    use rumdl_lib::rules::md051_link_fragments::MD051Config;

    fn rule() -> MD051LinkFragments {
        MD051LinkFragments::from_config_struct(
            toml::from_str::<MD051Config>("anchor-style = \"forgejo\"").expect("forgejo config"),
        )
    }

    fn messages(content: &str) -> Vec<String> {
        let ctx = LintContext::new(content, rumdl_lib::config::MarkdownFlavor::Standard, None);
        rule().check(&ctx).unwrap().into_iter().map(|w| w.message).collect()
    }

    #[test]
    fn config_selects_the_forgejo_style() {
        let config: MD051Config = toml::from_str("anchor-style = \"forgejo\"").unwrap();
        assert_eq!(config.anchor_style, AnchorStyle::Forgejo);
    }

    #[test]
    fn issue_1109_headings_are_reachable() {
        let content = "# 1.2 Foo bar\n\n# CI/CD Migration\n\n# The End - yay\n\n\
                       [one](#1-2-foo-bar) [two](#ci-cd-migration) [three](#the-end-yay)\n";
        let found = messages(content);
        assert!(found.is_empty(), "{found:?}");
    }

    #[test]
    fn github_spellings_are_not_forgejo_anchors() {
        let content = "# 1.2 Foo bar\n\n# CI/CD Migration\n\n# The End - yay\n\n\
                       [one](#12-foo-bar) [two](#cicd-migration) [three](#the-end---yay)\n";
        let found = messages(content);
        assert_eq!(found.len(), 3, "{found:?}");
    }

    #[test]
    fn inline_markup_contributes_to_ids() {
        let content = "# Using `foo_bar` and **bold**\n\n## See [the docs](https://example.com)\n\n\
                       ### ![alt](img.png) Caption\n\n\
                       [a](#using-foo_bar-and-bold) [b](#see-the-docs-https-example-com) [c](#alt-img-png-caption)\n";
        let found = messages(content);
        assert!(found.is_empty(), "{found:?}");
    }

    #[test]
    fn unicode_and_underscores_survive() {
        let content = "# 你好世界\n\n# Café au Lait\n\n# Привет Мир\n\n# foo_bar\n\n# _leading_\n\n\
                       [a](#你好世界) [b](#café-au-lait) [c](#привет-мир) [d](#foo_bar) [e](#_leading_)\n";
        let found = messages(content);
        assert!(found.is_empty(), "{found:?}");
    }

    #[test]
    fn empty_slugs_share_the_heading_namespace() {
        assert!(messages("# !!!\n\n# ???\n\n# Heading\n\n[a](#heading) [b](#heading-1) [c](#heading-2)\n").is_empty());
    }

    #[test]
    fn setext_ids_use_the_last_content_line() {
        let found =
            messages("First line\nsecond line\n===========\n\n[a](#second-line) [bad](#first-line-second-line)\n");
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].contains("#first-line-second-line"), "{found:?}");
    }

    #[test]
    fn prefixed_and_unprefixed_ids_share_one_namespace() {
        let content = "# Foo\n\n# User content foo\n\n[a](#foo) [b](#foo-1) [c](#user-content-foo-1)\n";
        assert!(messages(content).is_empty());
    }

    #[test]
    fn literal_and_generated_suffixes_are_reserved() {
        let content = "# A-1\n\n# A\n\n# A\n\n# B\n\n# B\n\n# B-1\n\n[a](#a-2) [b](#b-1-1) [missing](#b-2)\n";
        let found = messages(content);
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].contains("#b-2"), "{found:?}");
    }

    #[test]
    fn html_markup_contributes_to_ids() {
        let content = "# Alpha <a id=\"x\"></a>\n\n# Beta <!-- note -->\n\n\
                       # <!-- hidden --> Gamma <a id=\"y\"></a>\n\n\
                       [a](#alpha-a-id-x-a) [b](#beta-note) [c](#hidden-gamma-a-id-y-a)\n";
        let found = messages(content);
        assert!(found.is_empty(), "{found:?}");
    }

    #[test]
    fn repeated_headings_get_numeric_suffixes() {
        let content = "# Repeat\n\n# Repeat\n\n# Repeat\n\n\
                       [a](#repeat) [b](#repeat-1) [c](#repeat-2) [d](#repeat-3)\n";
        let found = messages(content);
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].contains("#repeat-3"), "{found:?}");
    }

    #[test]
    fn did_you_mean_points_at_the_forgejo_anchor() {
        let content = "## Purpose <!-- note -->\n\n[Purpose](#purpose-not)\n";
        assert_eq!(
            messages(content),
            ["Link anchor '#purpose-not' does not exist in document headings (did you mean '#purpose-note'?)"]
        );
        assert!(messages("## Purpose <!-- note -->\n\n[Purpose](#purpose-note)\n").is_empty());
    }

    #[test]
    fn a_typo_points_at_the_forgejo_anchor() {
        let content = "# CI/CD Migration\n\n[CI](#ci-cd-migraton)\n";
        assert_eq!(
            messages(content),
            ["Link anchor '#ci-cd-migraton' does not exist in document headings (did you mean '#ci-cd-migration'?)"]
        );
    }
}

/// Issue #1142: Python-Markdown makes a heading's ID from its rendered text, so
/// the destination of a link and the markers of underscore emphasis are not in it.
#[test]
fn mkdocs_heading_anchors_use_the_rendered_text() {
    let headings = "\
# Title

## The [parser](https://example.com) module

## The _core_ module

## The [linter][ref] module

## The matrix[i][j] value

[ref]: https://example.com

";
    let rule = MD051LinkFragments::with_anchor_style(AnchorStyle::PythonMarkdown);
    let check = |fragment: &str| {
        let content = format!("{headings}[link](#{fragment})\n");
        let ctx = LintContext::new(&content, rumdl_lib::config::MarkdownFlavor::MkDocs, None);
        rule.check(&ctx).unwrap().len()
    };
    for fragment in [
        "the-parser-module",
        "the-core-module",
        "the-linter-module",
        "the-matrixij-value",
    ] {
        assert_eq!(check(fragment), 0, "{fragment}");
    }
    for fragment in [
        "the-parserhttpsexamplecom-module",
        "the-_core_-module",
        "the-linterref-module",
    ] {
        assert_eq!(check(fragment), 1, "{fragment}");
    }
}
