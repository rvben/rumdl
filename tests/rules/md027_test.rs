use rumdl_lib::lint_context::LintContext;
use rumdl_lib::rule::Rule;
use rumdl_lib::rules::MD027MultipleSpacesBlockquote;

#[test]
fn test_md027_valid() {
    let rule = MD027MultipleSpacesBlockquote::default();
    let content = "> Quote\n> Another line\n> Third line\n";
    let ctx = LintContext::new(content, rumdl_lib::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    assert!(result.is_empty());
}

#[test]
fn test_md027_invalid() {
    let rule = MD027MultipleSpacesBlockquote::default();
    let content = ">  Quote\n>   Another line\n>    Third line\n";
    let ctx = LintContext::new(content, rumdl_lib::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    assert_eq!(result.len(), 3);
    assert_eq!(result[0].line, 1);
    assert_eq!(result[1].line, 2);
    assert_eq!(result[2].line, 3);
}

#[test]
fn test_md027_mixed() {
    let rule = MD027MultipleSpacesBlockquote::default();
    let content = "> Quote\n>  Another line\n> Third line\n";
    let ctx = LintContext::new(content, rumdl_lib::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    assert_eq!(result.len(), 1);
    assert_eq!(result[0].line, 2);
}

#[test]
fn test_md027_fix() {
    let rule = MD027MultipleSpacesBlockquote::default();
    let content = ">  Quote\n>   Another line\n>    Third line\n";
    let ctx = LintContext::new(content, rumdl_lib::config::MarkdownFlavor::Standard, None);
    let result = rule.fix(&ctx).unwrap();
    assert_eq!(result, "> Quote\n> Another line\n> Third line\n");
}

// =============================================================================
// HTML Block Edge Cases - CommonMark spec compliance
// =============================================================================
// Per CommonMark spec: HTML blocks (type 6) continue until a blank line.
// Content immediately following closing tags (without blank line) is still
// part of the HTML block and should NOT be parsed as markdown.

/// Test: Content immediately after closing div tag (no blank line)
/// Per CommonMark: HTML block continues until blank line
#[test]
fn test_md027_html_block_no_blank_after_closing_div() {
    let rule = MD027MultipleSpacesBlockquote::default();
    let content = "<div>\ncontent\n</div>\n>  After div no blank\n";
    let ctx = LintContext::new(content, rumdl_lib::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    // Should NOT flag - line 4 is still in HTML block (no blank line after </div>)
    assert!(
        result.is_empty(),
        "Content after closing tag (no blank line) should be in HTML block, got {} warnings",
        result.len()
    );
}

/// Test: Content after closing div with blank line separation
/// The blank line terminates the HTML block, so the blockquote IS markdown
#[test]
fn test_md027_html_block_with_blank_after_closing_div() {
    let rule = MD027MultipleSpacesBlockquote::default();
    let content = "<div>\ncontent\n</div>\n\n>  After div with blank\n";
    let ctx = LintContext::new(content, rumdl_lib::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    // SHOULD flag - line 5 is a real blockquote (blank line terminated HTML block)
    assert_eq!(result.len(), 1, "Blockquote after blank line should be flagged");
    assert_eq!(result[0].line, 5);
}

/// Test: Table with blockquote-like content in cells
#[test]
fn test_md027_table_with_gt_symbols() {
    let rule = MD027MultipleSpacesBlockquote::default();
    let content = "<table>\n<tr>\n<td>>  Cell content</td>\n</tr>\n</table>\n>  After table\n";
    let ctx = LintContext::new(content, rumdl_lib::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    // Neither should flag - both are in HTML block context
    assert!(
        result.is_empty(),
        "Content in table and after (no blank) should not be flagged, got {} warnings",
        result.len()
    );
}

/// Test: Nested HTML blocks with blockquote-like content
#[test]
fn test_md027_nested_html_blocks() {
    let rule = MD027MultipleSpacesBlockquote::default();
    let content = "<div>\n<table>\n>  In nested HTML\n</table>\n>  Still in div\n</div>\n>  After div\n";
    let ctx = LintContext::new(content, rumdl_lib::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    // All lines should be in HTML block
    assert!(
        result.is_empty(),
        "All lines should be in HTML block, got {} warnings",
        result.len()
    );
}

/// Test: Multiple HTML blocks with varying blank line patterns
#[test]
fn test_md027_multiple_html_blocks() {
    let rule = MD027MultipleSpacesBlockquote::default();
    let content = r#"<div>
content
</div>
>  No blank after div1

<article>
more
</article>

>  Blank after article - should flag
"#;
    let ctx = LintContext::new(content, rumdl_lib::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    // Only the last one (after blank line) should flag
    assert_eq!(result.len(), 1, "Only blockquote after blank line should flag");
    assert_eq!(result[0].line, 10);
}

/// Test: HTML5 media elements (figure, video, audio, picture)
#[test]
fn test_md027_html5_media_elements() {
    let rule = MD027MultipleSpacesBlockquote::default();
    let content = r#"<figure>
>  Figure caption
</figure>
>  After figure

<video>
>  Video description
</video>
>  After video
"#;
    let ctx = LintContext::new(content, rumdl_lib::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    // All should be in HTML blocks (no blank lines)
    assert!(
        result.is_empty(),
        "Content in HTML5 media elements should not flag, got {} warnings",
        result.len()
    );
}

/// Test: A tag alone on a line opens an HTML block (CommonMark start
/// condition 7) that runs to the next blank line, so a `>` line under it is
/// HTML text, not a blockquote.
#[test]
fn test_md027_self_closing_tags() {
    let rule = MD027MultipleSpacesBlockquote::default();
    let content = "<br/>\n>  Inside the HTML block\n";
    let ctx = LintContext::new(content, rumdl_lib::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    assert!(result.is_empty(), "HTML text must not flag: {result:?}");

    // After the blank line that ends the block, the same line is a blockquote.
    let content = "<br/>\n\n>  After the HTML block\n";
    let ctx = LintContext::new(content, rumdl_lib::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    assert_eq!(result.len(), 1, "a blockquote after the block should flag");
}

/// Test: HTML block with style tag (can contain blank lines)
#[test]
fn test_md027_style_tag_allows_blanks() {
    let rule = MD027MultipleSpacesBlockquote::default();
    let content = "<style>\n.class {\n  color: red;\n}\n\n>  Inside style\n.other {\n  color: blue;\n}\n</style>\n>  After style\n";
    let ctx = LintContext::new(content, rumdl_lib::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    // Style tag context should continue through blank lines, so line 6 is CSS text.
    // The block ends with its `</style>` line (CommonMark example 172), so the
    // line after it is a blockquote.
    let lines: Vec<usize> = result.iter().map(|w| w.line).collect();
    assert_eq!(
        lines,
        vec![11],
        "only the blockquote after </style> should flag: {result:?}"
    );
}

// =============================================================================
// Roundtrip safety: fix(check()) must produce identical results to fix()
// =============================================================================

/// Verify fix() produces the same result when applied twice (idempotency)
#[test]
fn test_md027_fix_idempotent() {
    let rule = MD027MultipleSpacesBlockquote::default();
    let cases = vec![
        ">  Two spaces\n>   Three spaces\n",
        ">  Two spaces\n> Normal\n>    Four spaces\n",
        "  >  Indented with multiple spaces\n",
        "> - Item\n>   continuation\n",
        ">  \n",
        "> Normal content\n",
    ];

    for content in cases {
        let ctx = LintContext::new(content, rumdl_lib::config::MarkdownFlavor::Standard, None);
        let fixed_once = rule.fix(&ctx).unwrap();
        let ctx2 = LintContext::new(&fixed_once, rumdl_lib::config::MarkdownFlavor::Standard, None);
        let fixed_twice = rule.fix(&ctx2).unwrap();
        assert_eq!(fixed_once, fixed_twice, "fix() not idempotent for input: {content:?}");
    }
}

/// Verify that every warning from check() has a Fix struct
#[test]
fn test_md027_all_warnings_have_fixes() {
    let rule = MD027MultipleSpacesBlockquote::default();
    let cases = vec![
        ">  Two spaces\n",
        ">   Three spaces\n",
        ">    Four spaces\n",
        "  >  Indented\n",
        ">  \n",
    ];

    for content in cases {
        let ctx = LintContext::new(content, rumdl_lib::config::MarkdownFlavor::Standard, None);
        let warnings = rule.check(&ctx).unwrap();
        for w in &warnings {
            let line = w.line;
            let column = w.column;
            assert!(
                w.fix.is_some(),
                "Warning at line {line} col {column} has no fix for input: {content:?}"
            );
        }
    }
}

/// Verify that applying fixes from check() produces the same result as fix()
#[test]
fn test_md027_check_fix_roundtrip() {
    use rumdl_lib::utils::fix_utils::apply_warning_fixes;

    let rule = MD027MultipleSpacesBlockquote::default();
    let cases = vec![
        ">  Two spaces\n>   Three spaces\n",
        ">  Two spaces\n> Normal\n>    Four spaces\n",
        "  >  Indented with multiple spaces\n",
        ">  \n",
        "> Normal content\n",
        ">  Two spaces",
    ];

    for content in cases {
        let ctx = LintContext::new(content, rumdl_lib::config::MarkdownFlavor::Standard, None);
        let warnings = rule.check(&ctx).unwrap();
        let fix_result = rule.fix(&ctx).unwrap();
        let check_then_fix = apply_warning_fixes(content, &warnings).unwrap();
        assert_eq!(
            fix_result, check_then_fix,
            "fix() and apply_warning_fixes(check()) differ for input: {content:?}"
        );
    }
}

#[test]
fn test_md027_script_tag_allows_blanks() {
    let rule = MD027MultipleSpacesBlockquote::default();
    let content = "<script>\nfunction test() {\n  return true;\n}\n\n>  Inside script\nconsole.log();\n</script>\n>  After script\n";
    let ctx = LintContext::new(content, rumdl_lib::config::MarkdownFlavor::Standard, None);
    let result = rule.check(&ctx).unwrap();
    // Script tag context should continue through blank lines, so line 6 is script text.
    // The block ends with its `</script>` line (CommonMark example 170), so the
    // line after it is a blockquote.
    let lines: Vec<usize> = result.iter().map(|w| w.line).collect();
    assert_eq!(
        lines,
        vec![9],
        "only the blockquote after </script> should flag: {result:?}"
    );
}

#[test]
fn test_md027_template_quote_literals_preserve_spacing() {
    let rule = MD027MultipleSpacesBlockquote::default();
    for (flavor, template) in [
        (
            rumdl_lib::config::MarkdownFlavor::Standard,
            "{% set unused=\"first\n>  Literal\nlast\" %}{{ unused|length }}",
        ),
        (
            rumdl_lib::config::MarkdownFlavor::Standard,
            "{{ \"first\n>  Literal\nlast\" }}",
        ),
        (
            rumdl_lib::config::MarkdownFlavor::Hugo,
            "{{< note title=`first\n>  Literal\nlast` >}}",
        ),
    ] {
        for ending in ["\n", "\r\n"] {
            let template = template.replace('\n', ending);
            let source = format!("{template}{ending}{ending}>  Visible{ending}");
            let expected = format!("{template}{ending}{ending}> Visible{ending}");
            let ctx = LintContext::new(&source, flavor, None);
            assert_eq!(rule.check(&ctx).unwrap().len(), 1, "{source}");
            assert_eq!(rule.fix(&ctx).unwrap(), expected, "{source}");
            let fixed_ctx = LintContext::new(&expected, flavor, None);
            assert!(rule.check(&fixed_ctx).unwrap().is_empty());
            assert_eq!(rule.fix(&fixed_ctx).unwrap(), expected);
        }
    }
}

#[test]
fn test_md027_native_mdx_literals_preserve_spacing() {
    let rule = MD027MultipleSpacesBlockquote::default();
    for code in [
        "export const text = `\n>  Literal\n`",
        "{`\n>  Literal\n`}",
        "<span title={`\n>  Literal\n`} />",
        "<span title=\"first\n>  Literal\nlast\" />",
    ] {
        for ending in ["\n", "\r\n"] {
            let code = code.replace('\n', ending);
            let source = format!("{code}{ending}{ending}>  Visible{ending}");
            let expected = format!("{code}{ending}{ending}> Visible{ending}");
            let ctx = LintContext::new(&source, rumdl_lib::config::MarkdownFlavor::MDX, None);
            assert_eq!(rule.check(&ctx).unwrap().len(), 1, "{source}");
            assert_eq!(rule.fix(&ctx).unwrap(), expected, "{source}");
        }
    }
}

#[test]
fn test_md027_visible_dynamic_quote_spacing_still_fixes() {
    let rule = MD027MultipleSpacesBlockquote::default();
    for (flavor, source, expected) in [
        (
            rumdl_lib::config::MarkdownFlavor::Standard,
            ">  {{ title }}\n",
            "> {{ title }}\n",
        ),
        (rumdl_lib::config::MarkdownFlavor::MDX, ">  {title}\n", "> {title}\n"),
    ] {
        let ctx = LintContext::new(source, flavor, None);
        assert_eq!(rule.check(&ctx).unwrap().len(), 1);
        assert_eq!(rule.fix(&ctx).unwrap(), expected);
    }
}

fn md027_lines(content: &str, flavor: rumdl_lib::config::MarkdownFlavor) -> Vec<usize> {
    let ctx = LintContext::new(content, flavor, None);
    MD027MultipleSpacesBlockquote::default()
        .check(&ctx)
        .unwrap()
        .iter()
        .map(|w| w.line)
        .collect()
}

/// The indentation of a definition's later paragraph is the definition's own
/// structure, not spacing after the quote marker.
#[test]
fn test_definition_continuation_paragraph_indent_is_structure() {
    use rumdl_lib::config::MarkdownFlavor;

    for content in [
        "> Term\n> : def\n>\n>     indented para\n",
        "> Term\n>\n> : def\n>\n>     indented para\n",
        "> Term\n> : def\n>\n>     first\n>\n>     second\n",
    ] {
        for flavor in [MarkdownFlavor::Standard, MarkdownFlavor::MkDocs] {
            assert_eq!(
                md027_lines(content, flavor),
                Vec::<usize>::new(),
                "{flavor:?}: {content:?}"
            );
        }
    }
}

/// Controls: the same shape without a definition, and a tight definition
/// continuation, are still reported.
#[test]
fn test_definition_exemption_leaves_ordinary_spacing_reported() {
    use rumdl_lib::config::MarkdownFlavor;

    for flavor in [MarkdownFlavor::Standard, MarkdownFlavor::MkDocs] {
        assert_eq!(md027_lines("> Para\n>\n>   text\n", flavor), vec![3], "{flavor:?}");
        assert_eq!(
            md027_lines("> Term\n> : def\n>     indented\n", flavor),
            vec![3],
            "{flavor:?}"
        );
    }
}
