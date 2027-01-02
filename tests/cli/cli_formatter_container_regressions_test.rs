use std::{fs, process::Command};
use tempfile::tempdir;

fn format(extension: &str, rule: &str, options: &[&str], input: &str) -> String {
    let dir = tempdir().unwrap();
    let file = dir.path().join(format!("test.{extension}"));
    fs::write(&file, input).unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_rumdl"));
    command.args(["fmt", "--no-config", "--no-cache", "--enable", rule]);
    for option in options {
        command.args(["-c", option]);
    }
    let result = command.arg(&file).output().unwrap();
    assert!(
        result.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
    fs::read_to_string(file).unwrap()
}

#[test]
fn md013_does_not_reflow_list_continuations_across_jsx() {
    let input = "# Title\n\n- **First**: Placeholder text.\n- **Second**: Placeholder text.\n\n    <Tip>\n    Some tip text here.\n\n    - Item one.\n    - Item two.\n    </Tip>\n";
    let options = [
        "MD013.line-length = 0",
        "MD013.reflow = true",
        "MD013.reflow-mode = 'normalize'",
    ];
    assert_eq!(format("mdx", "MD013", &options, input), input);
    let prose = "- A paragraph\n  on two lines.\n";
    assert_eq!(format("mdx", "MD013", &options, prose), "- A paragraph on two lines.\n");
}

#[test]
fn blank_lines_before_a_list_keep_the_column_before_a_tab() {
    for flavor in ["pandoc", "quarto", "mkdocs"] {
        let option = format!("global.flavor='{flavor}'");
        for eol in ["\n", "\r\n"] {
            let input = format!("# Title{eol}- One\t{eol}  next.{eol}");
            let expected = format!("# Title{eol}{eol}- One\t{eol}  next.{eol}");
            assert_eq!(format("md", "MD032", &[&option], &input), expected);
        }
    }
}

#[test]
fn list_fixes_keep_tabs_in_multiline_code_spans() {
    for (rule, input) in [
        ("MD007", "- a\n   - `x\n     c\td\n     y`\n"),
        ("MD030", "-   `x\n    c\td\n    y`\n"),
    ] {
        for flavor in ["pandoc", "quarto", "mkdocs"] {
            let option = format!("global.flavor='{flavor}'");
            assert_eq!(format("md", rule, &[&option], input), input);
        }
    }
    assert_eq!(
        format("md", "MD030", &["global.flavor='pandoc'"], "-   `x\n    c d\n    y`\n"),
        "- `x\n  c d\n  y`\n"
    );
}

#[test]
fn list_fixes_keep_tabs_inside_code_spans() {
    for (rule, prefix) in [
        ("MD005", "- First\n - "),
        ("MD007", "- First\n    - "),
        ("MD027", ">   "),
        ("MD029", "1. First\n10. "),
        ("MD030", "-   "),
    ] {
        let input = format!("{prefix}One `a\tb` then more words follow.\n");
        for flavor in ["pandoc", "quarto", "mkdocs"] {
            let option = format!("global.flavor='{flavor}'");
            assert_eq!(format("md", rule, &[&option], &input), input, "{rule} {flavor}");
        }
    }
}

#[test]
fn list_fixes_keep_the_column_before_a_trailing_tab() {
    for (rule, input) in [
        ("MD005", "- First\n - a\t\n   next.\n"),
        ("MD007", "- First\n    - a\t\n      next.\n"),
        ("MD029", "1. First\n10. abc\t\n    next.\n"),
        ("MD030", "-   One\t\n    next.\n"),
        ("MD030", "-   First.\n\n    One\t\n    next.\n"),
    ] {
        for flavor in ["pandoc", "quarto", "mkdocs"] {
            // MkDocs content stays put when its marker narrows, and so does the tab.
            let expected = if flavor == "mkdocs" && input.starts_with("-   First") {
                input.replacen("-   ", "- ", 1)
            } else {
                input.to_string()
            };
            let option = format!("global.flavor='{flavor}'");
            assert_eq!(format("md", rule, &[&option], input), expected, "{rule} {flavor}");
        }
    }
}

#[test]
fn list_fixes_isolate_tab_sensitive_items() {
    for flavor in ["pandoc", "quarto", "mkdocs"] {
        let option = format!("global.flavor='{flavor}'");
        for (input, expected) in [
            (
                "-   First.\n-   One\t\n    next.\n-   Last.\n",
                "- First.\n-   One\t\n    next.\n- Last.\n",
            ),
            (
                "-   Parent\n    - One\t\n      next.\n-   Last.\n",
                "-   Parent\n    - One\t\n      next.\n- Last.\n",
            ),
        ] {
            // A MkDocs parent can narrow alone: its nested item does not move.
            let expected = if flavor == "mkdocs" {
                expected.replace("-   Parent", "- Parent")
            } else {
                expected.to_string()
            };
            for source in [input, &expected] {
                assert_eq!(format("md", "MD030", &[&option], source), expected, "{flavor}");
            }
        }
    }
}

#[test]
fn list_fixes_leave_independent_edits_and_reflow_available() {
    let options = ["global.flavor='pandoc'", "MD013.reflow=true", "MD013.line-length=20"];
    let input = "-   One\t\n    next.\n\n    This is another paragraph that needs wrapping.\n\n# Else\n\n-   Plain\n";
    let expected =
        "-   One\t\n    next.\n\n    This is another\n    paragraph that\n    needs wrapping.\n\n# Else\n\n- Plain\n";
    for source in [input, expected] {
        assert_eq!(format("md", "MD013,MD030", &options, source), expected);
    }
    for (input, expected) in [
        ("-   One\t\n\nNext.\n", "- One\t\n\nNext.\n"),
        ("-   One\t\n", "- One\t\n"),
        (
            "-   Intro.\n\n    ~~~\n    code\t\n    ~~~\n",
            "- Intro.\n\n  ~~~\n  code\t\n  ~~~\n",
        ),
        ("1. First\n6. abc\t\n   next.\n", "1. First\n2. abc\t\n   next.\n"),
        (
            "1. First\n10000. abc\t\n       next.\n",
            "1. First\n2. abc\t\n   next.\n",
        ),
    ] {
        assert_eq!(format("md", "MD029,MD030", &options, input), expected);
    }
    assert_eq!(
        format("md", "MD030", &[], "-   One\t\n    next.\n"),
        "- One\t\n  next.\n"
    );
}

#[test]
fn md030_moves_the_jsx_closer_back_with_its_owner() {
    let input = "*   First item\n\n    <Tip>\n    Some tip text:\n\n    - Nested item\n    </Tip>\n";
    let expected = "* First item\n\n  <Tip>\n  Some tip text:\n\n  - Nested item\n  </Tip>\n";
    assert_eq!(format("mdx", "MD030", &[], input), expected);
}

#[test]
fn md031_exempts_both_fence_boundaries_inside_items() {
    let options = ["MD031.list-items = false"];
    for extension in ["md", "mdx"] {
        let inside = "- Install the SDK:\n  ```bash\n  pip install example\n  ```\n- Next item\n";
        let outside = "- Install the SDK:\n```bash\npip install example\n```\n- Next item\n";
        let spaced = "- Install the SDK:\n\n```bash\npip install example\n```\n\n- Next item\n";
        assert_eq!(format(extension, "MD031", &options, inside), inside);
        assert_eq!(format(extension, "MD031", &options, outside), spaced);

        let nested = "> - Install the SDK:\n>\n>   ```bash\n>   pip install example\n>   ```\n> - Next item\n";
        assert_eq!(format(extension, "MD031", &options, nested), nested);
    }
}

#[test]
fn md046_never_converts_indented_text_or_fences_to_indented_code_in_mdx() {
    let indent =
        "Provide details:\n\n    - The **endpoint ID**:\n\n<Frame>\n  ![Endpoint ID](/images/endpoint.png)\n</Frame>\n";
    let fenced = "Provide details:\n\n```\n- The **endpoint ID**:\n```\n\n<Frame>\n  ![Endpoint ID](/images/endpoint.png)\n</Frame>\n";
    let options = ["MD046.style = 'fenced'"];
    assert_eq!(format("mdx", "MD046", &options, indent), indent);
    assert_eq!(format("md", "MD046", &options, indent), fenced);
    assert_eq!(format("mdx", "MD046", &["MD046.style = 'indented'"], fenced), fenced);
}

#[test]
fn mdx_jsx_fence_closer_is_not_a_second_opener() {
    let input = "<Accordion title=\"Example\">\n  ```python\n\n  x = 1\n  ```\n</Accordion>\n";
    assert_eq!(format("mdx", "MD046", &["MD046.style = 'fenced'"], input), input);
    assert_eq!(format("mdx", "MD040", &[], input), input);
}

#[test]
fn mdx_jsx_fence_body_is_literal_to_html_comment_detection() {
    let dir = tempdir().unwrap();
    let file = dir.path().join("comment.mdx");
    let check = |input: &str| {
        fs::write(&file, input).unwrap();
        Command::new(env!("CARGO_BIN_EXE_rumdl"))
            .args(["check", "--no-config", "--no-cache", "--enable", "MD086"])
            .arg(&file)
            .output()
            .unwrap()
    };
    let jsx = "<Accordion>\n  ```text\n\n  <!-- literal\n  ```\n</Accordion>\n";
    for input in [jsx, &format!("{jsx}\n{{\"<!-- JavaScript string\"}}\n")] {
        let literal = check(input);
        assert!(literal.status.success(), "{}", String::from_utf8_lossy(&literal.stdout));
    }
    let unclosed = check("<!-- unclosed\n");
    assert_eq!(unclosed.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&unclosed.stdout).contains("Unclosed HTML comment"));
}

#[test]
fn mdx_jsx_fence_language_fix_uses_the_opener() {
    let input = "<Accordion>\n  ~~~\n\n  x = 1\n  ~~~\n</Accordion>\n";
    let expected = "<Accordion>\n  ~~~text\n\n  x = 1\n  ~~~\n</Accordion>\n";
    let fixed = format("mdx", "MD040", &[], input);
    assert_eq!(fixed, expected);
    assert_eq!(format("mdx", "MD040", &[], &fixed), expected);
}

#[test]
fn mdx_jsx_fence_fix_still_closes_a_genuine_eof_opener() {
    let mdx_example = "<Accordion>\n  ~~~markdown\n  # Example\n  ~~~\n</Accordion>\n\n";
    for prefix in ["", mdx_example] {
        for (input, expected) in [
            ("```python\n\nx = 1\n", "```python\n\nx = 1\n```\n"),
            ("```python\n\nx = 1", "```python\n\nx = 1\n```"),
        ] {
            let options = ["MD046.style = 'fenced'"];
            let fixed = format("mdx", "MD046", &options, &format!("{prefix}{input}"));
            assert_eq!(fixed, format!("{prefix}{expected}"));
            assert_eq!(format("mdx", "MD046", &options, &fixed), fixed);
        }
    }
}

#[test]
fn md055_skips_jsx_comment_rows_and_fixes_visible_tables() {
    let input = "# Title\n\n{/*\n| Column | Description |\n| ------ | ----------- |\n| foo | Placeholder |\n| bar | Placeholder | */}\n\n| Column | Description |\n| ------ | ----------- |\n| baz | Visible {/* note */}\n";
    let expected = format!("{} |\n", input.trim_end());
    assert_eq!(
        format("mdx", "MD055", &["MD055.style = 'leading_and_trailing'"], input),
        expected
    );
}

#[test]
fn md058_list_items_option_preserves_tight_lists_and_checks_top_level_tables() {
    let inside = "1. Step:\n   | Team | Visibility |\n   | ---- | ---------- |\n   | Docs | Public     |\n2. Done.\n";
    let outside = "Available teams:\n| Team | Visibility |\n| ---- | ---------- |\n| Docs | Public     |\n";
    let spaced = "Available teams:\n\n| Team | Visibility |\n| ---- | ---------- |\n| Docs | Public     |\n";
    let options = ["MD058.list-items = false"];
    assert_eq!(format("md", "MD058", &options, inside), inside);
    let quoted = "- intro\n  > | a | b |\n  > |---|---|\n- next\n";
    assert_eq!(format("md", "MD058", &options, quoted), quoted);
    assert_ne!(format("md", "MD058", &[], quoted), quoted);
    assert_eq!(format("md", "MD058", &options, outside), spaced);
    assert_eq!(
        format("md", "MD058", &[], inside),
        inside
            .replace("Step:\n", "Step:\n\n")
            .replace("|\n2. Done.", "|\n\n2. Done.")
    );
}

#[test]
fn md088_reports_opted_in_literal_regions_without_fixing_them() {
    let input = concat!(
        "---\r\n",
        "title: \"It’s a “test”\"\r\n",
        "end: trailing\u{a0}\r\n",
        "---\r\n\r\n",
        "It’s prose with `code ’text’`.\r\n\r\n",
        "```text\r\n“fenced”\r\n```\r\n\r\n",
        "    indented ’code’\r\n",
    );
    let expected = input.replace("It’s prose", "It's prose");
    let dir = tempdir().unwrap();
    let file = dir.path().join("scope.md");
    fs::write(&file, input).unwrap();
    let check = |options: &[&str]| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_rumdl"));
        command.args([
            "check",
            "--no-config",
            "--no-cache",
            "--enable",
            "MD088",
            "--output-format",
            "json",
        ]);
        for option in options {
            command.args(["-c", option]);
        }
        let result = command.arg(&file).output().unwrap();
        assert_eq!(
            result.status.code(),
            Some(1),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        serde_json::from_slice::<Vec<serde_json::Value>>(&result.stdout).unwrap()
    };
    let lines = |warnings: &[serde_json::Value]| {
        warnings
            .iter()
            .map(|warning| warning["line"].as_u64().unwrap())
            .collect::<Vec<_>>()
    };
    assert_eq!(lines(&check(&[])), [6]);
    let frontmatter = "MD088.check-frontmatter = true";
    let code = "MD088.code-blocks = true";
    assert_eq!(lines(&check(&[frontmatter])), [2, 2, 2, 6]);
    assert_eq!(lines(&check(&[code])), [6, 6, 6, 9, 9, 12, 12]);
    let options = [frontmatter, code, "MD088.normalize-spaces = true"];
    let opted_in = check(&options);
    assert_eq!(lines(&opted_in), [2, 2, 2, 3, 6, 6, 6, 9, 9, 12, 12]);
    let fixable: Vec<_> = opted_in
        .iter()
        .filter(|warning| warning["fixable"] == true)
        .map(|warning| warning["line"].as_u64().unwrap())
        .collect();
    assert_eq!(fixable, [6]);
    assert_eq!(format("md", "MD088", &options, input), expected);
}

#[test]
fn mdx_table_fixes_stop_at_flow_expressions() {
    let header = "| A | B |\n| --- | --- |\n";
    for (boundary, prefix) in [("{/* | x | y | */}", ""), ("{\"x | y\"}", "> ")] {
        let input = format!("{header}a | b\n{boundary}\n");
        let expected = format!("{header}| a | b |\n{boundary}\n");
        let prefix_lines = |text: &str| {
            text.split_inclusive('\n')
                .map(|line| format!("{prefix}{line}"))
                .collect::<String>()
        };
        let input = prefix_lines(&input);
        let expected = prefix_lines(&expected);
        for (rule, options) in [
            ("MD055", &["MD055.style = 'leading_and_trailing'"][..]),
            ("MD060", &["MD060.enabled = true", "MD060.style = 'compact'"][..]),
        ] {
            let fixed = format("mdx", rule, options, &input);
            assert_eq!(fixed, expected, "{rule} reformatted an MDX flow expression");
            assert_eq!(
                format("mdx", rule, options, &fixed),
                expected,
                "{rule} must be idempotent"
            );
        }
    }
}

#[test]
fn md056_counts_invalid_table_rows_but_ignores_following_mdx_comments() {
    let dir = tempdir().unwrap();
    let file = dir.path().join("test.mdx");
    fs::write(&file, "| A | B |\n| --- | --- |\n| a | b | c |\n{/* | x | y | */}\n").unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_rumdl"))
        .args([
            "check",
            "--no-config",
            "--no-cache",
            "--enable",
            "MD056",
            "--output-format",
            "json",
        ])
        .arg(&file)
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(1));
    let diagnostics: Vec<serde_json::Value> = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    assert_eq!(diagnostics[0]["line"], 3);
}

#[test]
fn mdx_table_fixes_protect_recovered_standalone_expressions() {
    for boundary in ["{/* | x | y | */}", "{/* | x | y | */ }", "{\"x | y\"}"] {
        let source = format!(
            "| A | B |\n| --- | --- |\n| a | b |\n{boundary}\n\n| C | D |\n| --- | --- |\nc | d\n\n<Unclosed>\n"
        );
        let expected = source.replace("\nc | d\n", "\n| c | d |\n");
        assert_eq!(
            format("mdx", "MD055", &["MD055.style = 'leading_and_trailing'"], &source),
            expected,
            "{boundary}"
        );
    }
}

#[test]
fn mdx_table_fixes_ignore_braces_in_front_matter_during_recovery() {
    let source = "---\nexcerpt: |\n  {\n---\n\n| A | B |\n| --- | --- |\na | b\n\n    }\n\n<Unclosed>\n";
    let expected = source.replace("\na | b\n", "\n| a | b |\n");
    assert_eq!(
        format("mdx", "MD055", &["MD055.style = 'leading_and_trailing'"], source),
        expected
    );
}

#[test]
fn mdx_table_fixes_keep_expression_cells_during_recovery() {
    for (row, next_row) in [("{/([{])/.test(\"x\")} | b", "c | d"), ("{/* note */ value} | b", "")] {
        let source = format!("| A | B |\n| --- | --- |\n{row}\n{next_row}\n\n    }}\n\n<Unclosed>\n");
        let mut expected = source.replace(&format!("\n{row}\n"), &format!("\n| {row} |\n"));
        if !next_row.is_empty() {
            expected = expected.replace(&format!("\n{next_row}\n"), &format!("\n| {next_row} |\n"));
        }
        assert_eq!(
            format("mdx", "MD055", &["MD055.style = 'leading_and_trailing'"], &source),
            expected,
            "{row}"
        );
    }
}

#[test]
fn mdx_table_fixes_preserve_list_tracking_after_a_flow_expression() {
    let source = "- {/* note */}\n\n  | A | B |\n  | --- | --- |\n  a | b\n";
    let expected = "- {/* note */}\n\n  | A | B |\n  | --- | --- |\n  | a | b |\n";
    assert_eq!(
        format(
            "mdx",
            "MD060",
            &["MD060.enabled = true", "MD060.style = 'compact'"],
            source
        ),
        expected
    );
}

#[test]
fn mdx_table_fixes_skip_table_shaped_esm_content() {
    let source = "export const value = 1 /*\nA | B\n--- | ---\nx | y | z\n*/\n";
    assert_eq!(
        format(
            "mdx",
            "MD060",
            &["MD060.enabled = true", "MD060.style = 'compact'"],
            source
        ),
        source
    );
}

#[test]
fn mdx_jsx_fenced_example_preserves_following_list() {
    let options = [
        "MD013.line-length = 0",
        "MD013.reflow = true",
        "MD013.reflow-mode = 'normalize'",
    ];
    let prefix = "<Accordion title=\"Example\">\n  ```text\n  first\n\n  second\n  ```\n</Accordion>\n\nSome text:\n\n";
    for (items, expected) in [
        ("- one\n- two\n", "- one\n- two\n"),
        ("1. one\n   continued\n2. two\n", "1. one continued\n2. two\n"),
        (
            "- one\n  - nested\n  - next\n- two\n",
            "- one\n  - nested\n  - next\n- two\n",
        ),
    ] {
        assert_eq!(
            format("mdx", "MD013", &options, &format!("{prefix}{items}")),
            format!("{prefix}{expected}")
        );
    }
}

#[test]
fn mdx_jsx_table_styles_preserve_indentation() {
    for (open, close) in [("<Note>", "</Note>"), ("<Tabs>\n<Tab>", "</Tab>\n</Tabs>")] {
        let input = format!("{open}\n  | A | B |\n  | --- | --- |\n  | a | b |\n{close}\n");
        for style in ["any", "compact", "aligned"] {
            let option = format!("MD060.style = '{style}'");
            let expected = if style == "aligned" {
                input
                    .replace("| A | B |", "| A   | B   |")
                    .replace("| a | b |", "| a   | b   |")
            } else {
                input.clone()
            };
            assert_eq!(
                format("mdx", "MD060", &["MD060.enabled = true", &option], &input),
                expected,
                "{style}"
            );
        }
    }
}

#[test]
fn mdx_jsx_table_prefix_belongs_to_each_row() {
    let options = ["MD060.enabled = true", "MD060.style = 'compact'"];
    let nested = "- item\n\n  <Note>\n    | A | B |\n     | --- | --- |\n    |a|b|\n  </Note>\n";
    assert_eq!(
        format("mdx", "MD060", &options, nested),
        nested.replace("|a|b|", "| a | b |")
    );

    let uneven = "<Note>\n    | A | B |\n  | --- | --- |\n  prose\n   |a|b|\n</Note>\n";
    assert_eq!(
        format("mdx", "MD060", &options, uneven),
        uneven.replace("|a|b|", "| a | b |")
    );

    let top_level = "  | <Tag /> | B |\n  | --- | --- |\n  | a | b |\n";
    assert_eq!(
        format("mdx", "MD060", &options, top_level),
        top_level.replace("  |", "|")
    );
}

#[test]
fn list_rules_format_markdown_after_a_fenced_jsx_example() {
    let prefix = "<Note>\n  ```text\n  first\n\n  second\n  ```\n</Note>\n\n";
    for (rule, options, tail, expected) in [
        (
            "MD029",
            &["MD029.style='ordered'"][..],
            "> 1. one\n> 3. two\n",
            "> 1. one\n> 2. two\n",
        ),
        (
            "MD029",
            &["MD029.style='ordered'"][..],
            "1. one\n 3. two\n",
            "1. one\n 2. two\n",
        ),
        (
            "MD029",
            &["MD029.style='ordered'"][..],
            "1. 1. nested\n   3. next\n3. outer\n",
            "1. 1. nested\n   2. next\n2. outer\n",
        ),
        ("MD029", &["MD029.style='one'"], "4. one\n6. two\n", "1. one\n1. two\n"),
        ("MD005", &[][..], "- one\n - two\n", "- one\n- two\n"),
        ("MD007", &[], "- one\n    - two\n", "- one\n  - two\n"),
        (
            "MD029",
            &["MD029.style='ordered'"],
            "1. one\n   1. nested\n   8. next\n9. two\n",
            "1. one\n   1. nested\n   2. next\n2. two\n",
        ),
        ("MD030", &[], "-   one\n-   two\n", "- one\n- two\n"),
        ("MD032", &[], "para\n- one\n- two\n", "para\n\n- one\n- two\n"),
    ] {
        for metadata in ["", "---\ntitle: '{literal'\n---\n\n"] {
            assert_eq!(
                format("mdx", rule, options, &format!("{metadata}{prefix}{tail}")),
                format!("{metadata}{prefix}{expected}"),
                "{rule}"
            );
        }
    }
}

#[test]
fn table_rules_preserve_each_jsx_row_prefix() {
    for (open, indent, close) in [("<Note>", "  ", "</Note>"), ("- item\n\n  <Note>", "    ", "  </Note>")] {
        for (rule, options, before, after) in [
            (
                "MD055",
                &["MD055.style='leading_and_trailing'"][..],
                ["A | B", "--- | ---", "a | b"],
                ["| A | B |", "| --- | --- |", "| a | b |"],
            ),
            (
                "MD056",
                &[][..],
                ["| A | B |", "| --- | --- |", "| a |"],
                ["| A | B |", "| --- | --- |", "| a |  |"],
            ),
        ] {
            let wrap = |rows: [&str; 3]| {
                format!(
                    "{open}\n{indent}{}\n{indent}{}\n{indent} {}\n{close}\n",
                    rows[0], rows[1], rows[2]
                )
            };
            assert_eq!(format("mdx", rule, options, &wrap(before)), wrap(after), "{rule}");
        }
    }
}

#[test]
fn table_format_uses_each_quoted_rows_own_prefix_after_passthrough() {
    let input = "- > |A|B|\n  > |---|---|\n  > plain\n  >  |x|y|\n";
    let expected = "- > | A | B |\n  > | --- | --- |\n  > plain\n  >  | x | y |\n";
    assert_eq!(
        format("md", "MD060", &["MD060.enabled=true", "MD060.style='compact'"], input),
        expected
    );
}

#[test]
fn mdx_list_indent_keeps_an_independent_fix_beside_an_unsafe_one() {
    let source = "- good\n    - fix\n\nParagraph.\n\n- a\n   - b\n    - c\n";
    let fixed = format("mdx", "MD007", &[], source);
    assert_eq!(fixed, "- good\n  - fix\n\nParagraph.\n\n- a\n   - b\n    - c\n");
    assert_eq!(format("mdx", "MD007", &[], &fixed), fixed);
}

#[test]
fn mdx_ordered_items_inside_jsx_include_the_first_child() {
    let source = "<Steps>\n1. a\n\n2. b\n3. c\n</Steps>\n";
    let options = ["MD029.style='ordered'"];
    assert_eq!(format("mdx", "MD029", &options, source), source);
    assert_eq!(
        format("mdx", "MD029", &options, &source.replace("3. c", "5. c")),
        source
    );
}

#[test]
fn jsx_table_repairs_keep_list_markers_on_the_header() {
    let source = "<Note>\n  - A | B\n    --- | ---\n     a | b\n</Note>\n";
    let bordered = "<Note>\n  - | A | B |\n    | --- | --- |\n     | a | b |\n</Note>\n";
    assert_eq!(
        format("mdx", "MD055", &["MD055.style='leading_and_trailing'"], source),
        bordered
    );
    let short = bordered.replace("a | b |", "a |");
    assert_eq!(
        format("mdx", "MD056", &[], &short),
        bordered.replace("a | b |", "a |  |")
    );
}

#[test]
fn ordered_lists_number_each_marker_on_a_shared_line() {
    for extension in ["md", "mdx"] {
        let source = "1. 1. a\n   3. b\n3. c\n";
        let expected = "1. 1. a\n   2. b\n2. c\n";
        assert_eq!(format(extension, "MD029", &["MD029.style='ordered'"], source), expected);
        let wide = "100. 10. x\n         cont\n     11. y\n101. z\n";
        let narrow = "1. 1. x\n      cont\n   1. y\n1. z\n";
        assert_eq!(format(extension, "MD029", &["MD029.style='one'"], wide), narrow);
    }
}

#[test]
fn ordered_lists_keep_indented_restarts_separate_and_aligned_siblings_together() {
    use rumdl_lib::{config::MarkdownFlavor, lint_context::LintContext, rule::Rule, rules::MD029OrderedListPrefix};

    for prefix in ["", "> "] {
        for source in [
            "1. a\n  1. x\n  2. y\n2. b\n  1. z\n",
            " 8. a\n 9. b\n10. c\n",
            "1. a\n 2. b\n3. c\n",
            "3. a\n  1. x\n  2. y\n4. b\n",
            "99. a\n  1. x\n100. b\n",
            "1. a\n  1. x\n  2. x\n  3. x\n  4. x\n  5. x\n  6. x\n  7. x\n  8. x\n  9. x\n 10. x\n2. b\n",
        ] {
            let input: String = source.lines().map(|line| format!("{prefix}{line}\n")).collect();
            let context = LintContext::new(&input, MarkdownFlavor::Standard, None);
            let warnings = MD029OrderedListPrefix::default().check(&context).unwrap();
            assert!(warnings.is_empty(), "{input}: {warnings:?}");
            assert_eq!(format("md", "MD029", &[], &input), input);
        }
    }
}

#[test]
fn md060_padded_empty_cells_preserve_the_jsx_container() {
    let source = "<Note>\n  | A | B |\n  | --- | --- |\n  | x | |\n</Note>\n";
    let expected = source.replace("| x | |", "| x |  |");
    let options = [
        "MD060.enabled=true",
        "MD060.style='compact'",
        "MD060.empty-cell='padded'",
    ];
    assert_eq!(format("mdx", "MD060", &options, source), expected);
    assert_eq!(format("mdx", "MD060", &options, &expected), expected);
}

// Expected outputs follow @mdx-js/mdx, where a list or thematic break indented
// four or more spaces under a paragraph line is a block, not paragraph text.
#[test]
fn mdx_md013_keeps_blocks_indented_under_a_paragraph() {
    let options = [
        "MD013.line-length = 0",
        "MD013.reflow = true",
        "MD013.reflow-mode = 'normalize'",
    ];
    for input in [
        "Text:\n    - a\n    - b\n",
        "Text:\n    - a\n    - b\n    - c\n",
        "Text:\n    * a\n    * b\n",
        "Text:\n    1. a\n    2. b\n",
        "Text:\n        - a\n        - b\n",
        "- Text:\n      - a\n      - b\n",
        "Text:\n    ***\n",
        "Text:\n    ***\nAfter\n",
        "Text:\n    - a\n    ***\nAfter\n",
        "Text:\n\n    ** *\nAfter\n",
        "Text:\n   - a\n   - b\n",
        "Text:\n\n    - a\n    - b\n",
        "<div />\nText:\n    - a\n    - b\n",
    ] {
        let once = format("mdx", "MD013", &options, input);
        assert_eq!(once, input, "{input:?}");
        assert_eq!(format("mdx", "MD013", &options, &once), once, "idempotence {input:?}");
    }
    // `7.` cannot interrupt a paragraph, so it stays text and is joined.
    assert_eq!(
        format("mdx", "MD013", &options, "Text:\n    7. a\n    8. b\n"),
        "Text: 7. a 8. b\n"
    );
    // Wrapped item text inside the block is still reflowed.
    assert_eq!(
        format("mdx", "MD013", &options, "Text:\n    - a\n      wrapped\n    - b\n"),
        "Text:\n    - a wrapped\n    - b\n"
    );
    // Positive control: plain paragraph lines are joined.
    assert_eq!(format("mdx", "MD013", &options, "Text\nwrapped\n"), "Text wrapped\n");
}

#[test]
fn standard_md013_still_reads_indented_markers_as_paragraph_text() {
    let options = [
        "MD013.line-length = 0",
        "MD013.reflow = true",
        "MD013.reflow-mode = 'normalize'",
    ];
    assert_eq!(
        format("md", "MD013", &options, "Text:\n    - a\n    - b\n"),
        "Text:\n    - a - b\n"
    );
}

#[test]
fn mdx_md090_keeps_a_footnote_whose_body_is_a_break() {
    let input = "See [^a].\n\n[^a]: ***\n\n# Next\n";
    assert_eq!(format("mdx", "MD090", &[], input), input);
}

// MDX has no footnotes and no indented code, so an indented break after a
// definition is a top-level break and MD090 removes it before the heading.
#[test]
fn mdx_md090_removes_an_indented_break_before_a_heading() {
    assert_eq!(
        format("mdx", "MD090", &[], "o\n\n        ***\n\n# Next\n"),
        "o\n\n# Next\n"
    );
}

#[test]
fn mdx_fixes_leave_text_the_bundled_tree_reads_as_blocks() {
    // @mdx-js/mdx has no footnotes: this line is paragraph text.
    let input = "[^a]: *   foo\n";
    assert_eq!(format("mdx", "MD004", &["MD004.style = 'dash'"], input), input);
    assert_eq!(format("mdx", "MD004", &["MD004.style = 'dash'"], "* foo\n"), "- foo\n");
    // The break belongs to the tab-indented item, so MD090 keeps it.
    let input = "Text:\n\t- a\n\n      ***\n\n# Next\n";
    assert_eq!(format("mdx", "MD090", &[], input), input);
}

#[test]
fn mdx_md004_leaves_a_list_holding_a_tab_indented_item_whole() {
    let options = ["MD004.style = 'dash'"];
    // @mdx-js/mdx reads each of these as one list, so rewriting only the
    // space-indented markers would split it in two.
    for input in [
        "Text:\n    * foo\n\t* b\n",
        "Text:\n\t* b\n    * foo\n",
        "Text:\n    * foo\n\t\t* b\n",
    ] {
        assert_eq!(format("mdx", "MD004", &options, input), input, "{input:?}");
    }
    // Control: the same list without a tab is rewritten.
    assert_eq!(
        format("mdx", "MD004", &options, "Text:\n    * foo\n    * b\n"),
        "Text:\n    - foo\n    - b\n"
    );
}

fn run_default(subcommand: &str, input: &str) -> (String, String) {
    let dir = tempdir().unwrap();
    let file = dir.path().join("test.mdx");
    fs::write(&file, input).unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_rumdl"))
        .args([subcommand, "--isolated", "--no-cache"])
        .arg(&file)
        .output()
        .unwrap();
    (
        String::from_utf8_lossy(&result.stdout).into_owned(),
        fs::read_to_string(file).unwrap(),
    )
}

/// The Markdown a JSX element holds, as the structure oracle sees it: the tag
/// lines dropped and the rest dedented by the indentation common to all of it.
fn markdown_projection(source: &str) -> String {
    let body: Vec<&str> = source
        .lines()
        .filter(|line| !line.trim_start().starts_with('<'))
        .collect();
    let common = body
        .iter()
        .filter(|line| !line.trim().is_empty())
        .map(|line| line.len() - line.trim_start().len())
        .min()
        .unwrap_or(0);
    body.iter()
        .map(|line| line.get(common..).unwrap_or("").trim_end().to_string() + "\n")
        .collect()
}

fn structure(markdown: &str) -> Vec<String> {
    pulldown_cmark::Parser::new(markdown)
        .map(|event| format!("{event:?}"))
        .collect()
}

/// Each document has its own file. Run each command on the original bytes,
/// including when another command would have changed a file.
fn run_mdx_files(args: &[&str], inputs: &[String]) -> (String, Vec<String>) {
    use rumdl_lib::exit_codes::{SUCCESS, VIOLATIONS_FOUND};
    assert!(!inputs.is_empty());
    let dir = tempdir().unwrap();
    let paths: Vec<_> = inputs
        .iter()
        .enumerate()
        .map(|(i, input)| {
            let path = dir.path().join(format!("test{i}.mdx"));
            fs::write(&path, input).unwrap();
            path
        })
        .collect();
    let result = Command::new(env!("CARGO_BIN_EXE_rumdl"))
        .args(args)
        // Keep the command short even when the temporary directory has a long path.
        .current_dir(dir.path())
        .args(paths.iter().map(|path| path.file_name().unwrap()))
        .output()
        .unwrap();
    if args[0] == "check" {
        assert!(
            matches!(result.status.code(), Some(SUCCESS | VIOLATIONS_FOUND)),
            "{args:?}: {result:?}"
        );
    } else {
        assert!(result.status.success(), "{args:?}: {result:?}");
    }
    let contents = paths.iter().map(|path| fs::read_to_string(path).unwrap()).collect();
    (String::from_utf8_lossy(&result.stdout).into_owned(), contents)
}

fn assert_mdx_lists_unchanged(inputs: &[String], include_default_fmt: bool) {
    let (check, _) = run_mdx_files(&["check", "--isolated", "--no-cache"], inputs);
    assert!(!check.contains("MD005") && !check.contains("MD007"), "{check}");
    let assert_unchanged = |args: &[&str]| {
        let (_, fixed) = run_mdx_files(args, inputs);
        assert_eq!(fixed.len(), inputs.len());
        for (input, output) in inputs.iter().zip(fixed) {
            assert_eq!(input, &output, "{args:?}: {input:?}");
        }
    };
    for rule in ["MD005", "MD007"] {
        assert_unchanged(&["fmt", "--no-config", "--no-cache", "--enable", rule]);
    }
    if include_default_fmt {
        assert_unchanged(&["fmt", "--isolated", "--no-cache"]);
    }
}

#[test]
fn mdx_batch_checks_and_formats_a_list_between_components() {
    let component = "<Note>\n\n  - item\n\n</Note>\n".to_owned();
    let inputs = [
        component.clone(),
        "Text.\n\n  - one\n  - two\n".to_owned(),
        component.clone(),
    ];
    let (check, _) = run_mdx_files(&["check", "--isolated", "--no-cache"], &inputs);
    assert!(
        check
            .lines()
            .any(|line| line.contains("test1.mdx") && line.contains("MD007")),
        "{check}"
    );
    let (_, fixed) = run_mdx_files(&["fmt", "--no-config", "--no-cache", "--enable", "MD007"], &inputs);
    assert_eq!(
        fixed,
        [component.as_str(), "Text.\n\n- one\n- two\n", component.as_str()]
    );
}

#[test]
fn mdx_jsx_list_indent_matches_the_component() {
    let reporter = "# Title\n\n<Steps>\n  <Step title=\"Install\">\n    Choose one:\n\n    - one\n    - two\n    - three\n  </Step>\n</Steps>\n";
    let (check, _) = run_default("check", reporter);
    assert!(!check.contains("MD005") && !check.contains("MD007"), "{check}");
    assert_eq!(run_default("fmt", reporter).1, reporter);

    // Indent 2..8, zero to two paragraphs before the list, bullets and numbers,
    // with a nested list: every consistently indented list is left alone.
    let mut inputs = Vec::new();
    for indent in [2, 3, 4, 6, 8] {
        let pad = " ".repeat(indent);
        for before in ["", "Choose one:\n\n", "First.\n\nSecond.\n\n"] {
            let before: String = before
                .lines()
                .map(|line| {
                    if line.is_empty() {
                        "\n".to_string()
                    } else {
                        format!("{pad}{line}\n")
                    }
                })
                .collect();
            for items in [
                "- one\n- two\n- three\n",
                "* one\n* two\n",
                "1. one\n2. two\n3. three\n",
                "- one\n  - nested\n  - nested\n- two\n",
                "1. one\n   - nested\n2. two\n",
            ] {
                let items: String = items.lines().map(|line| format!("{pad}{line}\n")).collect();
                for (open, close) in [("<Note>", "</Note>"), ("<A>\n<B>", "</B>\n</A>")] {
                    let input = format!("{open}\n\n{before}{items}{close}\n");
                    inputs.push(input);
                }
            }
        }
    }
    assert_mdx_lists_unchanged(&inputs, true);

    // Control: the same list outside a component is still measured from column 0.
    let outside = "Text.\n\n  - one\n  - two\n";
    let (check, _) = run_default("check", outside);
    assert!(check.contains("MD007"), "{check}");
    assert_eq!(run_default("fmt", outside).1, "Text.\n\n- one\n- two\n");

    // Control: an inline element on the item's own line is not a component, so
    // the indented list is still measured from column 0.
    let inline = "Text.\n\n  - <Badge /> a\n  - b\n";
    let (check, _) = run_default("check", inline);
    assert_eq!(check.matches("MD007").count(), 2, "{check}");
    assert_eq!(run_default("fmt", inline).1, "Text.\n\n- <Badge /> a\n- b\n");

    // A component inside a list item starts its own list: a nested list inside
    // it is consistent with itself and is not judged against the outer item.
    let in_item = "- item\n\n  <Note>\n\n      - nested\n      - nested2\n  </Note>\n";
    let (check, _) = run_default("check", in_item);
    assert!(!check.contains("MD007") && !check.contains("MD005"), "{check}");
    assert_eq!(run_default("fmt", in_item).1, in_item);
}

#[test]
fn mdx_items_with_inline_jsx_on_consecutive_lines_keep_their_nested_lists() {
    // An element that opens and closes on its own line holds no other line, so
    // items below such lines are nested in the item above them as usual. The
    // unclosed expression in the last ending leaves the file without an MDX parse.
    let mut inputs = Vec::new();
    for ending in ["", "\n{unclosed\n"] {
        for element in ["<Pic />", "<Pic>a</Pic>", "text <Pic /> text", "<i>a</i>", "<br />"] {
            for template in [
                "- @\n- @\n  - c\n",
                "- @\n- @\n- @\n  - c\n    - d\n  - e\n- f\n",
                "- p\n  - @\n  - @\n  - c\n",
                "- p\n  - @\n  - @\n    - c\n  - d\n",
                "1. @\n2. @\n   - c\n",
                "> - @\n> - @\n>   - c\n",
                "<Note>\n\n  - @\n  - @\n    - c\n  - d\n\n</Note>\n",
                // The outer element has the name of one of the inline ones.
                "<Pic>\n\n  - @\n  - @\n    - c\n  - d\n\n</Pic>\n",
            ] {
                let input = format!("{}{ending}", template.replace('@', element));
                inputs.push(input);
            }
        }
    }
    assert_mdx_lists_unchanged(&inputs, false);

    // Controls: a wrong indentation between such items is still found and fixed.
    for (input, expected) in [
        ("- <i>a</i>\n- <i>b</i>\n    - c\n", "- <i>a</i>\n- <i>b</i>\n  - c\n"),
        (
            "- p\n   - <i>a</i>\n   - <i>b</i>\n",
            "- p\n  - <i>a</i>\n  - <i>b</i>\n",
        ),
        ("  - <i>a</i>\n  - <i>b</i>\n", "- <i>a</i>\n- <i>b</i>\n"),
    ] {
        assert_eq!(format("mdx", "MD007", &[], input), expected, "{input:?}");
        assert_eq!(format("mdx", "MD007", &[], expected), expected, "{expected:?}");
    }
}

#[test]
fn mdx_items_after_a_component_keep_the_parents_around_it() {
    // The item that holds the component is still open after it.
    let mut inputs = Vec::new();
    for ending in ["", "\n{unclosed\n"] {
        for body in [
            "- a\n\n  <Note>\n\n  - x\n\n  </Note>\n\n  - c\n",
            "- a\n\n  <Note>\n\n  - x\n    - y\n\n  </Note>\n\n  - c\n    - d\n- e\n  - f\n",
            "- a\n  - b\n\n    <Note>\n\n    - x\n\n    </Note>\n\n    - c\n  - d\n",
            "- a\n\n  <Note>\n\n  - x\n\n  </Note>\n\n  <Note>\n\n  - y\n\n  </Note>\n\n  - c\n",
            "- a\n\n  <Note>\n\n  1. x\n     - y\n\n  </Note>\n\n  - c\n",
            "1. a\n\n   <Note>\n\n   - x\n\n   </Note>\n\n   - c\n",
            "> - a\n>\n>   <Note>\n>\n>   - x\n>\n>   </Note>\n>\n>   - c\n",
            // Lines around a component in another component are in one list.
            "<A>\n\n- a\n\n  <B>\n  text\n  </B>\n\n  - b\n    - c\n\n- d\n  - e\n\n</A>\n",
            "<A>\n\n- a\n\n  <B>\n\n  - x\n\n  </B>\n\n  - b\n\n- d\n  - e\n\n</A>\n",
            "<A>\n\n1. a\n\n   <B>\n\n   - x\n\n   </B>\n\n   1. b\n     - c\n\n</A>\n",
            "<A>\n\n1. a\n\n   {value}\n\n   1. b\n     - c\n\n</A>\n",
            "<A>\n\n- a\n\n  {value}\n\n  - b\n\n- d\n\n</A>\n",
            "<A>\n\n<B>\n\n  - x\n\n</B>\n<B>\n\n    - y\n\n</B>\n\n- z\n\n</A>\n",
            // A component or expression that ends the list starts the next one anew.
            "<A>\n\n- a\n\n<B>\ntext\n</B>\n\n - b\n - c\n\n</A>\n",
            "<A>\n\n- a\n\n{value}\n\n - b\n\n</A>\n",
            "<A>\n\n-   a\n<B>\ntext\n</B>\n\n - b\n - c\n\n</A>\n",
            // `<B>` starts left of the content of the item above it, not of the first item.
            "<A>\n\n- a\n-   b\n\n  <B>\n  x\n  </B>\n\n - c\n\n</A>\n",
            "<A>\n\n-   a\n- b\n  - c\n\n  <B>\n  x\n  </B>\n\n- d\n  - e\n\n</A>\n",
            "<A>\n\n- a\n  - n\n\n  <B>\n  x\n  </B>\n\n  - m\n    - k\n\n- c\n\n</A>\n",
            // Another marker or a thematic break starts a list with a column of its own.
            "<A>\n\n  - a\n\n   + b\n     - c\n\n</A>\n",
            "<A>\n\n-   a\n\n  ---\n - b\n - c\n\n</A>\n",
            "<A>\n\n-   a\n\n  text\n\n - b\n - c\n\n</A>\n",
            // A tag in a code span opens no component.
            "<Tab>\n\n  text `<Tab>`\n\n  - x\n    - y\n\n</Tab>\n",
            "<Tab>\n  text ``<Tab> ` ``\n\n  - x\n    - y\n\n</Tab>\n",
            "<Tab>\n\n  text `a\n  <Tab>`\n\n  - x\n    - y\n\n</Tab>\n",
            // The `>` of an arrow function or of a string does not end the tag.
            "<Note filter={x => x}>\n\n  - x\n    - y\n\n</Note>\n",
            "<Note a={\"\\\"}>\"} b='>' c={() => ({})}>\n\n  - x\n    - y\n\n</Note>\n",
            // Neither do tags in the comments and strings of an expression count.
            "<Note>\n\n  {/* don't <Note> */}\n\n  - x\n    - y\n\n</Note>\n",
            "<Note>\n\n  {\"\\\"<Note>\"}\n\n  - x\n    - y\n\n</Note>\n",
            "<Note>\n\n  {1 // <Note>\n  }\n\n  - x\n    - y\n\n</Note>\n",
            "<Note a={/* it's } > */ 1}>\n\n  - x\n    - y\n\n</Note>\n",
            "<Note a={<B>it's http://a.b</B>}>\n\n  - x\n    - y\n\n</Note>\n",
            "<Note>\n\n  {\n    // <Note>\n    /*\n    <Note> */\n    `\n    <Note>`\n  }\n\n  - x\n    - y\n\n</Note>\n",
            "<Note a={{\n  b: 1 > 0,\n}}>\n\n  - x\n    - y\n\n</Note>\n",
            "<Note a={/}>/.test(b)}>\n\n  - x\n    - y\n\n</Note>\n",
            "<Note>\n\n  {a.map(b => /\\/}<Note>/.test(b))}\n\n  - x\n    - y\n\n</Note>\n",
            "<Note a={b / 2 > 1} c=\"/\">\n\n  - x\n    - y\n\n</Note>\n",
            "<Note>\n\n  {\n    // } </Note>\n    1\n  }\n\n  - x\n    - y\n\n</Note>\n",
            "<Note>\n\n  {1 /* } </Note> */}\n\n  - x\n    - y\n\n</Note>\n",
            "<Note>\n\n  {`\n\n    } </Note>\n\n  `}\n\n  - x\n    - y\n\n</Note>\n",
            "<Note>\n\n  {<b>it's</b> /* <Note> */}\n\n  it's\n\n  - x\n    - y\n\n</Note>\n",
            "<Note>\n\n  it's {\"<Note>\"} it's\n\n  - x\n    - y\n\n</Note>\n",
            "<Note>\n\n  a \\<Note>\n\n  - x\n    - y\n\n</Note>\n",
            "<Note>\n\n  a \\{ it's {\"<Note>\"} isn't\n\n  - x\n    - y\n\n</Note>\n",
            "<Note>\n\n  {\n\n      f({b: 1})\n\n  /* <Note> */\n  }\n\n  - x\n    - y\n\n</Note>\n",
            "<Note>\n\n  - x\n    - y\n\n{\"<B\"}</Note>\n",
            "<div><Note>\n\n  - x\n    - y\n\n</Note></div>\n",
            "<Note a={\n  \"<Note>\"\n}>\n\n  - x\n    - y\n\n</Note>\n",
            "```js\nif (a < b) {\n```\n\n<Note>\n\n  - x <Note>it's</Note> isn't\n    - y\n\n</Note>\n\n```js\n}\n```\n",
            // The tags in an expression pair up with each other only.
            "<Note>\n\n  {a ? <Note>b : c}\n\n  - x\n    - y\n\n</Note>\n",
            "<Note>\n\n  {a ? </Note> : c}\n\n  - x\n    - y\n\n</Note>\n",
            // A quote in an item leaves the items after it nested in that item.
            "> <A>\n>\n> - a\n>\n>   > quote\n>\n>   - x\n>     - y\n>\n> - b\n>\n> </A>\n",
            // Expressions between tags are no text.
            "<A>{value}<B>\n\n  - x\n\n</B>\n\n  - y\n    - z\n\n</A>\n",
            // One component closes on the line where the next one opens.
            "<A>\n\n<B>\n\n  - x\n\n</B><B>\n\n    - y\n\n</B>\n\n- z\n  - w\n\n</A>\n",
            // Both elements that open on a line hold the lists below it.
            "<A><B>\n\n  - x\n\n</B>\n\n  - y\n    - z\n\n</A>\n",
            // An element in a line of text ends without ending the paragraph.
            "- a <B>x\n  y</B>\nlazy\n\n  - b\n",
            "- <B>x\n  y</B>\nlazy\n\n  - b\n",
            "- <Pic /> a <B>\n  x</B>\nlazy\n\n  - b\n",
            "- <i>a</i> <B>\n  x</B>\nlazy\n\n  - b\n",
            "- <B><C>x\n  y</C></B>\nlazy\n\n  - b\n",
            // A component in an item of another component starts its own list too.
            "<A>\n\n  - x\n\n    <B>\n\n       - y\n       - z\n\n    </B>\n\n</A>\n",
        ] {
            let input = format!("{body}{ending}");
            inputs.push(input);
        }
    }
    assert_mdx_lists_unchanged(&inputs, false);

    // Control: a quote indented with the component measures its own list from
    // the quote, not from where the list starts.
    let (check, _) = run_default("check", "<Note>\n\n  >   - a\n  >   - b\n\n</Note>\n");
    assert_eq!(
        check.matches("Expected 0 spaces for indent depth 0, found 2").count(),
        2,
        "{check}"
    );

    // Controls: a wrong indentation after the component is measured from the item
    // around it, and an item that a component, a paragraph or a fence closed is no parent.
    for (input, expected) in [
        (
            "- a\n\n  <Note>\n\n  - x\n\n  </Note>\n\n    - c\n",
            "- a\n\n  <Note>\n\n  - x\n\n  </Note>\n\n  - c\n",
        ),
        (
            "- a\n\n<Note>\n\n  - x\n\n</Note>\n\n  - c\n",
            "- a\n\n<Note>\n\n  - x\n\n</Note>\n\n- c\n",
        ),
        (
            "- a\n\n  <Note>\n\n  - x\n\n  </Note>\n\ntext\n\n  - c\n",
            "- a\n\n  <Note>\n\n  - x\n\n  </Note>\n\ntext\n\n- c\n",
        ),
        (
            "- a\n\n  <Note>\n\n  - x\n\n  </Note>\nText\n\n  - c\n",
            "- a\n\n  <Note>\n\n  - x\n\n  </Note>\nText\n\n- c\n",
        ),
        (
            "- a\n<Note>\n\n- x\n\n</Note>\n\n  - c\n",
            "- a\n<Note>\n\n- x\n\n</Note>\n\n- c\n",
        ),
        (
            "- a\n<Note>\n\n- x\n\n</Note>\n\n  - c\n\n{unclosed\n",
            "- a\n<Note>\n\n- x\n\n</Note>\n\n- c\n\n{unclosed\n",
        ),
        (
            // An item without text is left of that content too.
            "-   a\n\n    <Note>\n    text\n    </Note>\n\n  -\n",
            "-   a\n\n    <Note>\n    text\n    </Note>\n\n-\n",
        ),
        (
            // Four spaces around the component, but the item starts at three.
            "-   a\n\n    <Note>\n\n    - x\n\n    </Note>\n\n   - c\n",
            "-   a\n\n    <Note>\n\n    - x\n\n    </Note>\n\n- c\n",
        ),
        (
            "- a\n\n  <Note>\n\n  - x\n\n  </Note>\nText\n\n  - c\n\n{unclosed\n",
            "- a\n\n  <Note>\n\n  - x\n\n  </Note>\nText\n\n- c\n\n{unclosed\n",
        ),
        (
            "- a\nlazy\n\n  <Note />\nText\n\n  - c\n",
            "- a\nlazy\n\n  <Note />\nText\n\n- c\n",
        ),
        (
            "- a\n\n  <Note>\n\n  - x\n\n  </Note>\n\n```text\ncode\n```\n\n  - c\n",
            "- a\n\n  <Note>\n\n  - x\n\n  </Note>\n\n```text\ncode\n```\n\n- c\n",
        ),
    ] {
        assert_eq!(format("mdx", "MD007", &[], input), expected, "{input:?}");
        assert_eq!(format("mdx", "MD007", &[], expected), expected, "{expected:?}");
    }
}

#[test]
fn mdx_flow_lines_close_items_by_the_columns_as_written() {
    // The nested item moves from column 2 to 4, but its content starts at 4 where
    // the tag or expression stands, so that and the last item are in it.
    for element in ["<Note />", "{value}"] {
        for blank in ["", "\n"] {
            let input = format!("- p\n  - a\n{blank}    {element}\n\n    - c\n");
            let expected = format!("- p\n    - a\n{blank}      {element}\n\n        - c\n");
            let indent = ["MD007.indent = 4"];
            assert_eq!(format("mdx", "MD007", &indent, &input), expected, "{input:?}");
            assert_eq!(format("mdx", "MD007", &indent, &expected), expected, "{expected:?}");
        }
    }
}

#[test]
fn mdx_items_with_another_marker_start_a_list_of_their_own() {
    // Each of the two lists is measured from its own first item.
    let input = "<Note>\n\n      * x\n    - y\n\n</Note>\n";
    for rule in ["MD005", "MD007"] {
        assert_eq!(format("mdx", rule, &[], input), input, "{rule}");
    }
}

#[test]
fn mdx_jsx_list_fixes_stay_inside_the_component() {
    // A nested item off the grid is moved relative to the list's own column,
    // and no tag line moves with it.
    let input = "<Steps>\n  <Step>\n\n    - one\n        - nested\n    - two\n  </Step>\n</Steps>\n";
    let expected = "<Steps>\n  <Step>\n\n    - one\n      - nested\n    - two\n  </Step>\n</Steps>\n";
    assert_eq!(format("mdx", "MD007", &[], input), expected);
    assert_eq!(run_default("fmt", input).1, expected);
    assert_eq!(run_default("fmt", expected).1, expected);
    assert_eq!(
        structure(&markdown_projection(&run_default("fmt", input).1)),
        structure(&markdown_projection(input))
    );

    // A list after the component is not nested under the component's items.
    let after = "<Note>\n\n  - one\n  - two\n</Note>\n\n    - out a\n    - out b\n";
    let (check, _) = run_default("check", after);
    assert_eq!(check.matches("MD007").count(), 2, "{check}");
    assert!(check.contains(":7:1: [MD007] Expected 0 spaces"), "{check}");

    // A list in a component nested after an ordered item is measured from its own column.
    let nested = "# T\n\n<Note>\n\n    2) two\n\n    <Card>\n      - c2\n    </Card>\n</Note>\n";
    let (check, _) = run_default("check", nested);
    assert!(!check.contains("MD007") && !check.contains("MD005"), "{check}");
    assert_eq!(run_default("fmt", nested).1, nested);

    // A self-closing tag between items does not start a new list: the top-level
    // item after it is still measured from the first item's column.
    for input in [
        "<Note>\n\n  - a\n    - b\n      <Tag />\n    - c\n  - d\n</Note>\n",
        "<Note>\n\n  - a\n\n    <Tag />\n\n    - b\n  - c\n</Note>\n",
        "<Note>\n\n  1. a\n     <Tag />\n     - b\n  2. c\n</Note>\n",
    ] {
        let (check, _) = run_default("check", input);
        assert!(
            !check.contains("MD007") && !check.contains("MD005"),
            "{input:?}\n{check}"
        );
        for rule in ["MD005", "MD007"] {
            assert_eq!(format("mdx", rule, &[], input), input, "{rule} {input:?}");
        }
    }

    // A ragged list is aligned to its first item; the closing tags stay put.
    let ragged = "<Steps>\n  <Step>\n\n    - one\n  - two\n  </Step>\n</Steps>\n";
    let aligned = "<Steps>\n  <Step>\n\n    - one\n    - two\n  </Step>\n</Steps>\n";
    assert_eq!(run_default("fmt", ragged).1, aligned);
    assert_eq!(run_default("fmt", aligned).1, aligned);
}

/// The node kinds of the MDX tree, nested by indentation, without positions.
fn mdx_tree(source: &str) -> String {
    fn walk(node: &markdown::mdast::Node, depth: usize, out: &mut String) {
        let debug = format!("{node:?}");
        let kind = debug.split(['(', ' ']).next().unwrap_or("");
        out.push_str(&format!("{}{kind}\n", "  ".repeat(depth)));
        for child in node.children().into_iter().flatten() {
            walk(child, depth + 1, out);
        }
    }
    let tree = markdown::to_mdast(source, &markdown::ParseOptions::mdx()).unwrap();
    let mut out = String::new();
    walk(&tree, 0, &mut out);
    out
}

#[test]
fn mdx_tab_indented_nested_list_fix_keeps_the_mdx_tree() {
    // MDX has no indented code, so the tab-indented items are a nested list
    // whose items nest further; fixing one item at a time must not rebuild it.
    let input = "<Note>\n\n  - one\n  - two\n\n\t\t- a\n\t\t- b\n\t\t- c\n</Note>\n";
    let fixed = format("mdx", "MD007", &[], input);
    assert_ne!(fixed, input);
    assert_eq!(mdx_tree(&fixed), mdx_tree(input), "{fixed:?}");
    assert!(
        fixed.ends_with("</Note>\n") && fixed.starts_with("<Note>\n"),
        "{fixed:?}"
    );
}

#[test]
fn mdx_jsx_blockquote_list_keeps_the_component_indentation_and_tags() {
    // A blockquote's indentation inside a component is the component's own.
    let clean = "<Steps>\n  <Step>\n\n    > - one\n    > - two\n  </Step>\n</Steps>\n";
    let (check, _) = run_default("check", clean);
    assert!(!check.contains("MD005") && !check.contains("MD007"), "{check}");
    assert_eq!(run_default("fmt", clean).1, clean);

    // A misaligned quoted item is fixed in place; the closing tag does not move.
    let ragged = "<Steps>\n  <Step>\n\n    > - one\n    >  - two\n  </Step>\n</Steps>\n";
    let fixed = "<Steps>\n  <Step>\n\n    > - one\n    > - two\n  </Step>\n</Steps>\n";
    assert_eq!(run_default("fmt", ragged).1, fixed);
    for rule in ["MD005", "MD007"] {
        let out = format("mdx", rule, &[], ragged);
        assert!(
            out.contains("\n  </Step>\n</Steps>\n") && out.contains("\n    > - one\n"),
            "{rule} {out:?}"
        );
    }
}

#[test]
fn mdx_jsx_lists_next_to_quotes_and_outside_lists_keep_their_own_indentation() {
    // A list right after a quoted line is still a list in the component.
    // A list after the component is measured from the margin, not from the
    // component's list.
    for input in [
        "<Note>\n\n    > q\n    1. y\n</Note>\n",
        "<Note>\n\n    > - a\n    > - b\n    - y\n</Note>\n",
        "<Note>\n\n  - x\n</Note>\n\n- a\n  - b\n  - c\n",
    ] {
        let (check, _) = run_default("check", input);
        assert!(
            !check.contains("MD005") && !check.contains("MD007"),
            "{input:?}\n{check}"
        );
        assert_eq!(run_default("fmt", input).1, input);
    }
}
#[test]
fn mdx_jsx_list_in_a_component_inside_a_quote_is_measured_after_the_quote_prefix() {
    let clean = "> <Note>\n>\n>     - a\n>       - b\n>     - c\n> </Note>\n";
    let (check, _) = run_default("check", clean);
    assert!(!check.contains("MD005") && !check.contains("MD007"), "{check}");
    assert_eq!(run_default("fmt", clean).1, clean);

    // A tab after the quote marker is a prefix like a space.
    let tabbed = ">\t<Note>\n>\n>\t- a\n>\t- b\n>\t</Note>\n";
    let (check, _) = run_default("check", tabbed);
    assert!(!check.contains("MD005") && !check.contains("MD007"), "{check}");

    // A misaligned item is fixed in place; the quoted closing tag stays put.
    let ragged = "> <Note>\n>\n>     - a\n>      - b\n> </Note>\n";
    let fixed = run_default("fmt", ragged).1;
    assert!(
        fixed.starts_with("> <Note>\n>\n>     - a\n") && fixed.ends_with("\n> </Note>\n"),
        "{fixed:?}"
    );
    assert_eq!(run_default("fmt", &fixed).1, fixed);
}

#[test]
fn mdx_indented_break_in_a_component_is_a_break_for_the_blank_line_and_heading_rules() {
    // Four columns of indentation do not make code in MDX, so the break is a
    // break: MD065 wants a blank line after it, and MD090 removes it before a heading.
    let missing_blank = "<Note>\n\n  Intro\n\n    ---\n  Para\n</Note>\n";
    let (check, _) = run_default("check", missing_blank);
    assert!(
        check.contains("[MD065] Missing blank line after horizontal rule"),
        "{check}"
    );
    assert_eq!(
        format("mdx", "MD065", &[], missing_blank),
        "<Note>\n\n  Intro\n\n    ---\n\n  Para\n</Note>\n"
    );

    let before_heading = "<Note>\n\n  Intro\n\n    ---\n  ## Head\n</Note>\n";
    assert_eq!(
        format("mdx", "MD090", &[], before_heading),
        "<Note>\n\n  Intro\n\n  ## Head\n</Note>\n"
    );
}
#[test]
fn mdx_component_breaks_keep_the_component_indentation() {
    // MD035 restyles a break without pulling it out of the component, and sees
    // the break indented four columns as well.
    let input = "<Note>\n\n  ---\n\n  ***\n\n    ___\n\n</Note>\n";
    let (check, _) = run_default("check", input);
    assert!(
        check.contains(":5:1: [MD035]") && check.contains(":7:1: [MD035]"),
        "{check}"
    );
    assert!(!check.contains("should not be indented"), "{check}");
    let fixed = "<Note>\n\n  ---\n\n  ---\n\n    ---\n\n</Note>\n";
    assert_eq!(format("mdx", "MD035", &[], input), fixed);
    assert_eq!(
        structure(&markdown_projection(fixed)),
        structure(&markdown_projection(input))
    );

    // Outside a component the indentation of a break is still an error.
    assert_eq!(
        format("md", "MD035", &[], "# T\n\n---\n\n  ***\n"),
        "# T\n\n---\n\n---\n"
    );
}
#[test]
fn mdx_component_headings_keep_the_component_indentation() {
    // MD023 leaves a heading indented with its component's content.
    let headings = "<Note>\n\n  # One\n\n  Two\n  ---\n\n</Note>\n";
    let (check, _) = run_default("check", headings);
    assert!(!check.contains("MD023"), "{check}");
    assert_eq!(format("mdx", "MD023", &[], headings), headings);
    assert_eq!(format("md", "MD023", &[], "# T\n\n  ## Two\n"), "# T\n\n## Two\n");
}
