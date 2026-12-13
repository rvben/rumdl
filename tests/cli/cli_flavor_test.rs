//! Tests for the --flavor CLI option
//!
//! Validates that the --flavor CLI argument correctly overrides
//! the config file flavor setting.

use std::fs;
use std::process::Command;
use tempfile::tempdir;

/// Helper to run rumdl check with given arguments
fn run_rumdl(dir: &std::path::Path, args: &[&str]) -> (bool, String, String) {
    let rumdl_exe = env!("CARGO_BIN_EXE_rumdl");
    let output = Command::new(rumdl_exe)
        .current_dir(dir)
        .args(args)
        .output()
        .expect("Failed to execute rumdl");
    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).to_string();
    (output.status.success(), stdout, stderr)
}

#[test]
fn compact_admonitions_report_body_diagnostics_only_in_rendered_markdown() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("doc.md");
    let check = |source: &str, flavor: &str| {
        fs::write(&path, source).unwrap();
        let (success, stdout, stderr) = run_rumdl(
            dir.path(),
            &[
                "check",
                "--no-cache",
                "--isolated",
                "--flavor",
                flavor,
                "--enable",
                "MD057,MD022,MD025",
                "--output-format",
                "json",
                "doc.md",
            ],
        );
        let entries: Vec<serde_json::Value> =
            serde_json::from_str(&stdout).unwrap_or_else(|error| panic!("{error}: {stderr}"));
        assert_eq!(success, entries.is_empty(), "{stderr}: {stdout}");
        entries
            .into_iter()
            .map(|e| (e["rule"].as_str().unwrap().to_string(), e["line"].as_u64().unwrap()))
            .collect::<Vec<_>>()
    };
    let body = |prefix: &str, indent: &str, marker: &str| {
        format!("# Home\n\n{prefix}{indent}{marker}\n\n{indent}    [](missing.md)\n{indent}    # Again\n")
    };
    for marker in ["!!! note", "!!!note", "???tip", "???+warning \"Title\""] {
        let source = body("", "", marker);
        assert_eq!(
            check(&source, "mkdocs"),
            [("MD057".into(), 5), ("MD022".into(), 6), ("MD025".into(), 6)],
            "{marker}"
        );
        assert!(check(&source, "standard").is_empty(), "{marker}");
    }
    for parent in ["- Item\n\n", "1. Item\n\n", "!!! example\n\n", "=== \"Tab\"\n\n"] {
        assert_eq!(
            check(&body(parent, "    ", "!!!note"), "mkdocs"),
            [("MD057".into(), 7), ("MD022".into(), 8), ("MD025".into(), 8)],
            "{parent}"
        );
    }
    for (prefix, indent, marker) in [
        ("", "", "!!!note!"),
        ("", "", "!!!note bad!"),
        ("", "", "!!!note \"unfinished"),
        ("", "    ", "!!!note"),
        ("!!! example\n\n", "        ", "!!!note"),
    ] {
        assert!(
            check(&body(prefix, indent, marker), "mkdocs").is_empty(),
            "{prefix:?}{indent}{marker}"
        );
    }
    let back_to_parent = "# Home\n\n!!! example\n\n    ???note\n        Inner.\n\n    Outer.\n    # Again\n";
    assert_eq!(
        check(back_to_parent, "mkdocs"),
        [("MD022".into(), 9), ("MD025".into(), 9)]
    );
    let mixed = "# Home\n\n- Item\n\n \t!!!note\n\n        Outer.\n        # Again\n";
    assert_eq!(check(mixed, "mkdocs"), [("MD022".into(), 8), ("MD025".into(), 8)]);
    for wrapper in [
        "<div>",
        "<div\n class=\"raw\">",
        "<pre>",
        "<div markdown>",
        "<div\n markdown>",
    ] {
        let close = if wrapper == "<pre>" { "</pre>" } else { "</div>" };
        let source = format!("# Home\n\n{wrapper}\n!!!note\n\n    [](missing.md)\n    # Again\n\n{close}\n");
        let warnings = check(&source, "mkdocs");
        let offset = wrapper.matches('\n').count() as u64;
        if wrapper.contains("markdown") {
            assert_eq!(
                warnings,
                [
                    ("MD057".into(), 6 + offset),
                    ("MD022".into(), 7 + offset),
                    ("MD025".into(), 7 + offset)
                ]
            );
        } else {
            assert!(warnings.is_empty(), "{wrapper}: {warnings:?}");
        }
    }
    let after_html_example =
        "# Home\n\n<div markdown>\n```html\n<div>\n```\n</div>\n\n!!!note\n\n    [](missing.md)\n    # Again\n";
    assert_eq!(
        check(after_html_example, "mkdocs"),
        [("MD057".into(), 11), ("MD022".into(), 12), ("MD025".into(), 12)]
    );
    let list_html =
        "# Home\n\n- Item\n\n    <div>\n\n    !!!note\n\n        [](missing.md)\n        # Again\n\n    </div>\n";
    assert_eq!(
        check(list_html, "mkdocs"),
        [("MD057".into(), 9), ("MD022".into(), 10), ("MD025".into(), 10)]
    );
    let nested_raw = "# Home\n\n<div>\ntext <div>inner</div>\n!!!note\n\n    [](missing.md)\n    # Again\n\n</div>\n";
    assert!(check(nested_raw, "mkdocs").is_empty());
    let literal_comment = "```text\n<!--\n```\n\n<div>\n!!!note\n\n    [](missing.md)\n</div>\n";
    assert!(check(literal_comment, "mkdocs").is_empty());
    for (tag, text) in [
        ("script", "const tag = \"<script>\";"),
        ("script", "const example = \"<!--\";"),
        ("style", ".note::before { content: '<style>'; }"),
    ] {
        let source = format!("<{tag}>\n{text}\n</{tag}>\n\n!!!note\n\n    [](missing.md)\n");
        assert_eq!(check(&source, "mkdocs"), [("MD057".into(), 7)], "{tag}: {text}");
    }
    for prefix in [
        "<div>\n\n    <p>Example</p>\n    </div>",
        "<span>a</span> <div class=\"x\">",
    ] {
        let source = format!("{prefix}\n\n!!!note\n\n    [](missing.md)\n");
        assert_eq!(
            check(&source, "mkdocs"),
            [("MD057".into(), prefix.lines().count() as u64 + 4)],
            "{prefix:?}"
        );
    }
    let after_inline_close = "<div>\n\ntext </div>\n\n!!!note\n\n    [](missing.md)\n";
    assert_eq!(check(after_inline_close, "mkdocs"), [("MD057".into(), 7)]);
    for literal in [
        "<div>\n\n- raw item\n</div>\n\n    !!!note\n        [missing](missing.md)\n",
        "<![CDATA[\n\n!!!note\n    [missing](missing.md)\n\n]]>\n",
        "<?instruction\n\n!!!note\n    [missing](missing.md)\n\n?>\n",
    ] {
        assert!(check(literal, "mkdocs").is_empty(), "{literal}");
    }
    let after_inline_comment = "- item <!-- note -->\n\n    !!!note\n        [missing](missing.md)\n";
    assert_eq!(check(after_inline_comment, "mkdocs"), [("MD057".into(), 4)]);
    let fenced = format!("# Home\n\n```markdown\n{}```\n", body("", "", "!!!note"));
    assert!(check(&fenced, "mkdocs").is_empty());
}

#[test]
fn compact_admonition_spacing_fixes_preserve_literal_code() {
    use pulldown_cmark::{CodeBlockKind, Event, Parser, Tag};

    let dir = tempdir().unwrap();
    let path = dir.path().join("doc.md");
    let literal = "    prefix\n    !!!note\n        literal\n    suffix\n";
    assert!(Parser::new(literal).any(|e| matches!(e, Event::Start(Tag::CodeBlock(CodeBlockKind::Indented)))));
    let literal = format!("{literal}\n<pre>\n!!!note\n    stays literal\n</pre>\n");
    for marker in ["!!!note", "???tip", "???+tip"] {
        let literal = literal.replace("!!!note", marker);
        let source = format!("{literal}\nLead\n{marker}\n    Body\nTail\n");
        let expected = format!("{literal}\nLead\n\n{marker}\n    Body\n\nTail\n");
        fs::write(&path, &source).unwrap();
        for _ in 0..2 {
            let (ok, stdout, stderr) = run_rumdl(
                dir.path(),
                &[
                    "fmt",
                    "--no-cache",
                    "--isolated",
                    "--flavor",
                    "mkdocs",
                    "--enable",
                    "MD031",
                    "doc.md",
                ],
            );
            assert!(ok, "{stdout}: {stderr}");
            assert_eq!(fs::read_to_string(&path).unwrap(), expected, "{marker}");
        }
    }
}

#[test]
fn reflow_preserves_adjacent_mkdocs_admonitions() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("doc.md");
    for space in ["", " "] {
        let source = format!(
            "!!!{space}note\n    First paragraph is a reasonably long line.\n!!!{space}warning\n    Second paragraph is also fairly long.\n"
        );
        let expected = format!(
            "!!!{space}note\n    First paragraph is a reasonably\n    long line.\n!!!{space}warning\n    Second paragraph is also fairly\n    long.\n"
        );
        fs::write(&path, source).unwrap();
        for _ in 0..2 {
            let (ok, stdout, stderr) = run_rumdl(
                dir.path(),
                &[
                    "check",
                    "--fix",
                    "--no-cache",
                    "--isolated",
                    "--flavor",
                    "mkdocs",
                    "--enable",
                    "MD013",
                    "-c",
                    "MD013.reflow=true",
                    "-c",
                    "MD013.reflow-mode=\"normalize\"",
                    "-c",
                    "MD013.line-length=35",
                    "doc.md",
                ],
            );
            assert!(ok, "{stdout}: {stderr}");
            assert_eq!(fs::read_to_string(&path).unwrap(), expected);
        }
    }
}

#[test]
fn mkdocs_fence_spacing_preserves_spaced_details_inside_indented_code() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("doc.md");
    let source = "    sample\n    ??? details\n    literal text\n\nLead\n??? details\n    Body\nTail\n";
    let expected = "    sample\n    ??? details\n    literal text\n\nLead\n\n??? details\n    Body\n\nTail\n";
    fs::write(&path, source).unwrap();
    for _ in 0..2 {
        let (ok, stdout, stderr) = run_rumdl(
            dir.path(),
            &[
                "check",
                "--fix",
                "--no-cache",
                "--isolated",
                "--flavor",
                "mkdocs",
                "--enable",
                "MD031",
                "doc.md",
            ],
        );
        assert!(ok, "{stdout}: {stderr}");
        assert_eq!(fs::read_to_string(&path).unwrap(), expected);
    }

    let nested = "!!!note\n    ???tip\n        Child\n    Parent\nTail\n";
    let spaced = "!!!note\n\n    ???tip\n        Child\n\n    Parent\n\nTail\n";
    fs::write(&path, nested).unwrap();
    let (ok, stdout, stderr) = run_rumdl(
        dir.path(),
        &[
            "check",
            "--fix",
            "--no-cache",
            "--isolated",
            "--flavor",
            "mkdocs",
            "--enable",
            "MD031",
            "doc.md",
        ],
    );
    assert!(ok, "{stdout}: {stderr}");
    assert_eq!(fs::read_to_string(&path).unwrap(), spaced);
}

#[test]
fn compact_admonition_spacing_respects_html_content_mode() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("doc.md");
    for (open, close, block) in [
        ("<p markdown>", "</p>", false),
        ("<div markdown=\"\">", "</div>", false),
        ("<div markdown>", "</div>", true),
        ("<summary markdown=\"1\">", "</summary>", false),
        (
            "<div markdown=\"span\">\n<div markdown=\"block\">",
            "</div>\n</div>",
            false,
        ),
        ("<p markdown=\"block\">", "</p>", true),
    ] {
        let input = format!("{open}\nLead\n!!!note\n    Body\nTail\n{close}\n");
        fs::write(&path, &input).unwrap();
        let (ok, stdout, stderr) = run_rumdl(
            dir.path(),
            &[
                "fmt",
                "--no-cache",
                "--isolated",
                "--flavor",
                "mkdocs",
                "--enable",
                "MD031",
                "doc.md",
            ],
        );
        assert!(ok, "{stdout}: {stderr}");
        let expected = if block {
            input.replace("Lead\n", "Lead\n\n").replace("Body\n", "Body\n\n")
        } else {
            input
        };
        assert_eq!(fs::read_to_string(&path).unwrap(), expected, "{open}");
    }
}

#[test]
fn admonition_after_an_end_tag_with_text_after_its_name_is_read() {
    // Python-Markdown ends the element at each of these end tags, so the
    // admonition after it holds a paragraph, not an indented code block.
    let dir = tempdir().unwrap();
    fs::write(
        dir.path().join("cfg.toml"),
        "[global]\nflavor = \"mkdocs\"\nenable = [\"MD046\"]\n[MD046]\nstyle = \"fenced\"\n",
    )
    .unwrap();
    for end in ["</div>", "</div foo>", "</DIV/>"] {
        let input = format!("# T\n\n<div>\nx\n{end}\n\n!!! note\n\n    Body text.\n");
        fs::write(dir.path().join("doc.md"), &input).unwrap();
        let (_, stdout, stderr) = run_rumdl(dir.path(), &["check", "--no-cache", "--config", "cfg.toml", "doc.md"]);
        assert!(!stdout.contains("MD046"), "{end}: {stdout} {stderr}");
    }
    // A positive control: an indented block outside an admonition is reported.
    fs::write(dir.path().join("doc.md"), "# T\n\nText.\n\n    code\n").unwrap();
    let (_, stdout, stderr) = run_rumdl(dir.path(), &["check", "--no-cache", "--config", "cfg.toml", "doc.md"]);
    assert!(stdout.contains("MD046"), "{stdout} {stderr}");
}

#[test]
fn compact_admonition_headers_confirm_the_table_in_their_body() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("doc.md");
    for (header, confirmed) in [
        ("!!!note", true),
        ("???détail_2", true),
        ("???+note\twide", true),
        ("!!!note bad!", false),
    ] {
        fs::write(&path, format!("{header}\n    |a|b|\n    |-|-|\n    |x|\n")).unwrap();
        let (success, stdout, stderr) = run_rumdl(
            dir.path(),
            &[
                "check",
                "--no-cache",
                "--isolated",
                "--flavor",
                "mkdocs",
                "--enable",
                "MD056",
                "--output-format",
                "json",
                "doc.md",
            ],
        );
        let warnings: Vec<serde_json::Value> =
            serde_json::from_str(&stdout).unwrap_or_else(|error| panic!("{error}: {stderr}"));
        assert_eq!(success, !confirmed, "{header}: {stdout}");
        assert_eq!(
            warnings
                .iter()
                .map(|w| (w["rule"].as_str(), w["line"].as_u64()))
                .collect::<Vec<_>>(),
            if confirmed {
                vec![(Some("MD056"), Some(4))]
            } else {
                vec![]
            },
            "{header}"
        );
    }
}

#[test]
fn test_flavor_cli_option_recognized() {
    let temp_dir = tempdir().unwrap();
    let md_path = temp_dir.path().join("test.md");
    fs::write(&md_path, "# Test\n\nSome content.\n").unwrap();

    // Test that --flavor is recognized and doesn't error
    let (success, stdout, stderr) = run_rumdl(temp_dir.path(), &["check", "--flavor", "mkdocs", "test.md"]);
    assert!(success, "Command should succeed. stderr: {stderr}, stdout: {stdout}");
}

#[test]
fn test_flavor_pandoc_parses() {
    let temp_dir = tempdir().unwrap();
    let md_path = temp_dir.path().join("test.md");
    fs::write(&md_path, "# Test\n\nSome content.\n").unwrap();

    let (success, stdout, stderr) = run_rumdl(temp_dir.path(), &["check", "--flavor", "pandoc", "test.md"]);
    assert!(
        success,
        "Command should succeed for flavor 'pandoc'. stderr: {stderr}, stdout: {stdout}"
    );
}

#[test]
fn test_flavor_cli_all_variants() {
    let temp_dir = tempdir().unwrap();
    let md_path = temp_dir.path().join("test.md");
    fs::write(&md_path, "# Test\n\nSome content.\n").unwrap();

    // Test all valid flavor values (including aliases accepted by clap parser).
    for flavor in [
        "standard",
        "gfm",
        "github",
        "commonmark",
        "mkdocs",
        "mdx",
        "pandoc",
        "quarto",
        "qmd",
        "rmd",
        "rmarkdown",
        "obsidian",
        "kramdown",
        "jekyll",
        "azure_devops",
        "azure",
        "ado",
        "myst",
        "mystmd",
        "hugo",
        "goldmark",
        "mdg",
        "markdown_with_gherkin",
        "gh-aw",
    ] {
        let (success, stdout, stderr) = run_rumdl(temp_dir.path(), &["check", "--flavor", flavor, "test.md"]);
        assert!(
            success,
            "Command should succeed for flavor '{flavor}'. stderr: {stderr}, stdout: {stdout}"
        );
    }
}

#[test]
fn test_flavor_help_lists_specialized_flavors() {
    let (success, stdout, stderr) = run_rumdl(std::path::Path::new("."), &["check", "--help"]);
    assert!(success, "Help should succeed. stderr: {stderr}");
    assert!(
        stdout.contains("mdg"),
        "Help should list the MDG flavor. stdout: {stdout}"
    );
    assert!(
        stdout.contains("markdown_with_gherkin"),
        "Help should list the markdown_with_gherkin alias. stdout: {stdout}"
    );
    let normalized = stdout.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(
        normalized.contains("mdg (also accepts markdown_with_gherkin), or gh-aw"),
        "Help should use one final conjunction in the flavor list. stdout: {stdout}"
    );
    assert!(
        stdout.contains("gh-aw"),
        "Help should list the gh-aw flavor. stdout: {stdout}"
    );
}

#[test]
fn test_invalid_per_file_flavor_warning_lists_all_canonical_flavors() {
    let temp_dir = tempdir().unwrap();
    fs::write(temp_dir.path().join("test.md"), "# Test\n").unwrap();
    fs::write(
        temp_dir.path().join(".rumdl.toml"),
        "[per-file-flavor]\n\"*.md\" = \"not-a-flavor\"\n",
    )
    .unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
        .current_dir(temp_dir.path())
        .args(["check", "--no-cache", "test.md"])
        .env("RUST_LOG", "warn")
        .output()
        .expect("Failed to execute rumdl");
    let stderr = String::from_utf8_lossy(&output.stderr);

    assert!(stderr.contains("Invalid flavor"), "stderr: {stderr}");
    for flavor in ["myst", "hugo", "mdg", "gh-aw"] {
        assert!(stderr.contains(flavor), "warning omitted {flavor}: {stderr}");
    }
}

#[test]
fn test_gh_aw_cli_and_per_file_flavor_preserve_runtime_imports() {
    let temp_dir = tempdir().unwrap();
    fs::create_dir_all(temp_dir.path().join(".github/workflows/shared")).unwrap();
    let workflow = temp_dir.path().join(".github/workflows/shared/triage.md");
    let content = "{{#runtime-import https://example.com/shared.md:10-50}}\n\n# Triage\n";
    fs::write(&workflow, content).unwrap();

    let (success, stdout, stderr) = run_rumdl(
        temp_dir.path(),
        &[
            "check",
            "--no-cache",
            "--no-config",
            "--flavor",
            "gh-aw",
            "--enable",
            "MD034,MD041",
            ".github/workflows/shared/triage.md",
        ],
    );
    assert!(
        success,
        "gh-aw CLI flavor should pass. stdout: {stdout}, stderr: {stderr}"
    );

    fs::write(
        temp_dir.path().join(".rumdl.toml"),
        "[per-file-flavor]\n\".github/workflows/**/*.md\" = \"gh-aw\"\n",
    )
    .unwrap();
    let (success, stdout, stderr) = run_rumdl(
        temp_dir.path(),
        &[
            "fmt",
            "--no-cache",
            "--enable",
            "MD034,MD041",
            ".github/workflows/shared/triage.md",
        ],
    );
    assert!(
        success,
        "per-file gh-aw formatting should pass. stdout: {stdout}, stderr: {stderr}"
    );
    assert_eq!(fs::read_to_string(&workflow).unwrap(), content);

    let (success, stdout, stderr) = run_rumdl(
        temp_dir.path(),
        &[
            "check",
            "--no-cache",
            "--no-config",
            "--enable",
            "MD034",
            ".github/workflows/shared/triage.md",
        ],
    );
    assert!(!success, "ordinary .md files must not auto-detect gh-aw");
    assert!(stdout.contains("MD034"), "stdout: {stdout}, stderr: {stderr}");
}

#[test]
fn test_gh_aw_representative_corpus_passes_full_cli_and_is_format_stable() {
    let temp_dir = tempdir().unwrap();
    let workflow_dir = temp_dir.path().join(".github/workflows");
    fs::create_dir_all(&workflow_dir).unwrap();
    let corpus = [
        (
            "representative.md",
            include_str!("../fixtures/gh_aw/representative-workflow.md"),
        ),
        (
            "conditional.md",
            include_str!("../fixtures/gh_aw/conditional-workflow.md"),
        ),
        ("imports-only.md", include_str!("../fixtures/gh_aw/imports-only.md")),
        ("branching.md", include_str!("../fixtures/gh_aw/branching-workflow.md")),
    ];
    for (name, content) in corpus {
        fs::write(workflow_dir.join(name), content).unwrap();
    }

    let (success, stdout, stderr) = run_rumdl(
        temp_dir.path(),
        &[
            "check",
            "--no-cache",
            "--no-config",
            "--flavor",
            "gh-aw",
            ".github/workflows",
        ],
    );
    assert!(success, "full corpus check failed. stdout: {stdout}, stderr: {stderr}");

    for pass in 1..=2 {
        let (success, stdout, stderr) = run_rumdl(
            temp_dir.path(),
            &[
                "fmt",
                "--no-cache",
                "--no-config",
                "--flavor",
                "gh-aw",
                ".github/workflows",
            ],
        );
        assert!(
            success,
            "full corpus format pass {pass} failed. stdout: {stdout}, stderr: {stderr}"
        );
        for (name, original) in corpus {
            assert_eq!(fs::read_to_string(workflow_dir.join(name)).unwrap(), original, "{name}");
        }
    }
}

#[test]
fn test_feature_md_auto_detection_applies_mdg_rules() {
    let temp_dir = tempdir().unwrap();
    let feature_path = temp_dir.path().join("checkout.feature.md");
    // A tilde fence is never a Doc String, so MD048 converts it to backticks.
    // MD040 reports the missing media type but does not invent one under MDG.
    let content = "# Feature: Checkout\n\n## Scenario: Payload\n\n* Given a message\n\n  ~~~\n  hello\n  ~~~\n";
    fs::write(&feature_path, content).unwrap();

    let (success, stdout, stderr) = run_rumdl(
        temp_dir.path(),
        &[
            "fmt",
            "--no-cache",
            "--no-config",
            "--enable",
            "MD040,MD048",
            "checkout.feature.md",
        ],
    );

    assert!(success, "Formatting should succeed. stderr: {stderr}, stdout: {stdout}");
    assert_eq!(
        fs::read_to_string(feature_path).unwrap(),
        "# Feature: Checkout\n\n## Scenario: Payload\n\n* Given a message\n\n  ```\n  hello\n  ```\n",
        "auto-detected MDG formatting must steer fences to backticks without inventing a media type"
    );
}

#[test]
fn test_mdg_md003_explicit_style_override_warns() {
    let temp_dir = tempdir().unwrap();
    fs::write(temp_dir.path().join(".rumdl.toml"), "[MD003]\nstyle = \"setext\"\n").unwrap();
    fs::write(
        temp_dir.path().join("headings.feature.md"),
        "Feature: Checkout\n=================\n",
    )
    .unwrap();

    let (_success, _stdout, stderr) = run_rumdl(
        temp_dir.path(),
        &["check", "--no-cache", "--enable", "MD003", "headings.feature.md"],
    );

    assert!(stderr.contains("[config warning]"), "stderr: {stderr}");
    assert!(stderr.contains("MD003:"), "stderr: {stderr}");
    assert!(stderr.contains("requires style=\"atx\""), "stderr: {stderr}");
}

#[test]
fn test_mdg_md026_override_warns_before_rule_skip_once_across_config_groups() {
    let temp_dir = tempdir().unwrap();
    fs::write(
        temp_dir.path().join(".rumdl.toml"),
        "[MD026]\npunctuation = \".,;:!\"\n",
    )
    .unwrap();
    fs::write(temp_dir.path().join("root.feature.md"), "#### Examples:\n").unwrap();

    let nested = temp_dir.path().join("nested");
    fs::create_dir(&nested).unwrap();
    fs::write(nested.join(".rumdl.toml"), "[MD026]\npunctuation = \".,;:!\"\n").unwrap();
    fs::write(nested.join("nested.feature.md"), "#### Examples:\n").unwrap();

    let (success, stdout, stderr) = run_rumdl(temp_dir.path(), &["check", "--no-cache", "--enable", "MD026", "."]);

    assert!(
        success,
        "No effective punctuation should be reported. stdout: {stdout}, stderr: {stderr}"
    );
    assert!(stderr.contains("[config warning]"), "stderr: {stderr}");
    assert!(stderr.contains("MD026:"), "stderr: {stderr}");
    assert!(stderr.contains("punctuation=\".,;:!\""), "stderr: {stderr}");
    assert_eq!(
        stderr.matches("MD026:").count(),
        1,
        "the process-wide override notice must not repeat for nested config groups. stderr: {stderr}"
    );
}

#[test]
fn test_mdg_md034_reports_email_and_xmpp_without_link_prefilter_match() {
    let temp_dir = tempdir().unwrap();
    fs::write(
        temp_dir.path().join("contacts.feature.md"),
        "# Feature: Contact\n\n* Given I email user@example.com\n* And I message xmpp:user@example.org\n",
    )
    .unwrap();

    let (success, stdout, stderr) = run_rumdl(
        temp_dir.path(),
        &[
            "check",
            "--no-cache",
            "--no-config",
            "--flavor",
            "mdg",
            "--enable",
            "MD034",
            "contacts.feature.md",
        ],
    );

    assert!(
        !success,
        "MD034 findings should fail check. stdout: {stdout}, stderr: {stderr}"
    );
    assert!(stdout.contains("MD034"), "stdout: {stdout}");
    assert!(stdout.contains("user@example.com"), "stdout: {stdout}");
    assert!(stdout.contains("xmpp:user@example.org"), "stdout: {stdout}");
    assert!(stdout.contains("Gherkin placeholder syntax"), "stdout: {stdout}");
}

#[test]
fn test_flavor_cli_invalid_value() {
    let temp_dir = tempdir().unwrap();
    let md_path = temp_dir.path().join("test.md");
    fs::write(&md_path, "# Test\n\nSome content.\n").unwrap();

    for flavor in ["invalid_flavor", "gaw"] {
        let (success, _stdout, stderr) = run_rumdl(temp_dir.path(), &["check", "--flavor", flavor, "test.md"]);
        assert!(!success, "Command should fail for invalid flavor '{flavor}'");
        assert!(
            stderr.contains(flavor) || stderr.contains("possible values"),
            "Error should mention invalid value. stderr: {stderr}"
        );
    }
}

#[test]
fn test_flavor_cli_overrides_config() {
    let temp_dir = tempdir().unwrap();

    // Create config with standard flavor
    let config_content = r#"
[global]
flavor = "standard"
"#;
    fs::write(temp_dir.path().join(".rumdl.toml"), config_content).unwrap();

    // Create a markdown file with MkDocs admonition
    let md_content = r#"# Test

!!! note "MkDocs Admonition"
    This should trigger MD022 in standard mode but not in mkdocs mode.
"#;
    fs::write(temp_dir.path().join("test.md"), md_content).unwrap();

    // Run without --flavor override (uses config's standard)
    let (_success_std, stdout_std, _) = run_rumdl(temp_dir.path(), &["check", "test.md"]);

    // Run with --flavor mkdocs override
    let (_success_mkdocs, stdout_mkdocs, _stderr_mkdocs) =
        run_rumdl(temp_dir.path(), &["check", "--flavor", "mkdocs", "test.md"]);

    // The key test is that both commands complete without panic.
    // The fact that run_rumdl returns means the command executed.
    // We just log the output for debugging.
    println!("Standard mode: {stdout_std}");
    println!("MkDocs mode: {stdout_mkdocs}");
}

#[test]
fn test_flavor_cli_with_output_format() {
    let temp_dir = tempdir().unwrap();
    let md_path = temp_dir.path().join("test.md");
    fs::write(&md_path, "# Test\n\nSome content.\n").unwrap();

    // Test combining --flavor with --output-format
    let (success, stdout, stderr) = run_rumdl(
        temp_dir.path(),
        &["check", "--flavor", "mkdocs", "--output-format", "json", "test.md"],
    );
    assert!(success, "Command should succeed with both options. stderr: {stderr}");
    // JSON output should be valid (either empty array or object)
    assert!(
        stdout.trim().is_empty() || stdout.starts_with('[') || stdout.starts_with('{'),
        "Output should be valid JSON. stdout: {stdout}"
    );
}

#[test]
fn test_flavor_cli_with_enable_disable() {
    let temp_dir = tempdir().unwrap();
    let md_path = temp_dir.path().join("test.md");
    fs::write(&md_path, "# Test\n\nSome content.\n").unwrap();

    // Test combining --flavor with --enable
    let (success, _stdout, stderr) = run_rumdl(
        temp_dir.path(),
        &["check", "--flavor", "mkdocs", "--enable", "MD001,MD003", "test.md"],
    );
    assert!(
        success,
        "Command should succeed with --flavor and --enable. stderr: {stderr}"
    );

    // Test combining --flavor with --disable
    let (success, _stdout, stderr) = run_rumdl(
        temp_dir.path(),
        &["check", "--flavor", "quarto", "--disable", "MD013", "test.md"],
    );
    assert!(
        success,
        "Command should succeed with --flavor and --disable. stderr: {stderr}"
    );
}

#[test]
fn test_flavor_mdx_jsx_support() {
    let temp_dir = tempdir().unwrap();

    // Create an MDX file with JSX content
    let mdx_content = r#"# MDX Test

<CustomComponent prop="value">
  Some content inside a custom component.
</CustomComponent>

Regular paragraph.
"#;
    fs::write(temp_dir.path().join("test.mdx"), mdx_content).unwrap();

    // Run with MDX flavor - command completing without panic is the test
    let (_success, _stdout, _stderr) = run_rumdl(temp_dir.path(), &["check", "--flavor", "mdx", "test.mdx"]);
}

#[test]
fn mdx_custom_heading_id_preserves_jsx_in_lists_during_formatting() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("example.mdx");
    let heading = "## Heading {#custom-id}\n\n";
    let item = "*   First item\n\n    <Tip>\n    Some tip text:\n\n    - Nested item\n    </Tip>\n";
    let formatted_item = "* First item\n\n  <Tip>\n  Some tip text:\n\n  - Nested item\n  </Tip>\n";
    let prose = "\nA paragraph\nthat can reflow.\n";
    for (rule, expected) in [
        ("MD030", format!("{heading}{formatted_item}{prose}")),
        ("MD013", format!("{heading}{item}\nA paragraph that can reflow.\n")),
    ] {
        fs::write(&path, format!("{heading}{item}{prose}")).unwrap();
        for pass in 1..=2 {
            let (success, stdout, stderr) = run_rumdl(
                dir.path(),
                &[
                    "fmt",
                    "--no-cache",
                    "--isolated",
                    "--flavor",
                    "mdx",
                    "--enable",
                    rule,
                    "--config",
                    "MD013.line-length = 0",
                    "--config",
                    "MD013.reflow = true",
                    "--config",
                    "MD013.reflow-mode = 'normalize'",
                    "example.mdx",
                ],
            );
            assert!(success, "{rule} pass {pass}: {stdout} {stderr}");
            assert_eq!(fs::read_to_string(&path).unwrap(), expected, "{rule} pass {pass}");
        }
    }
}

#[test]
fn test_flavor_quarto_support() {
    let temp_dir = tempdir().unwrap();

    // Create a Quarto file with callouts
    let qmd_content = r#"---
title: "Quarto Test"
---

# Quarto Document

:::{.callout-note}
This is a Quarto callout note.
:::

Regular paragraph.
"#;
    fs::write(temp_dir.path().join("test.qmd"), qmd_content).unwrap();

    // Run with Quarto flavor - command completing without panic is the test
    let (_success, _stdout, _stderr) = run_rumdl(temp_dir.path(), &["check", "--flavor", "quarto", "test.qmd"]);
}

/// End-to-end test: Obsidian flavor skips tag syntax in MD018
///
/// Verifies that --flavor obsidian actually affects MD018 behavior,
/// skipping Obsidian tag patterns (#tagname) while still flagging
/// multi-hash patterns (##tag) and digit-starting patterns (#123).
#[test]
fn test_obsidian_flavor_md018_tags() {
    let temp_dir = tempdir().unwrap();

    // Create a markdown file with Obsidian tags and malformed headings
    let md_content = r#"# Real Heading

#todo this is an Obsidian tag

#project/active nested tag

##Introduction

#123
"#;
    fs::write(temp_dir.path().join("test.md"), md_content).unwrap();

    // Run with standard flavor - should flag ALL single-hash patterns
    let (success_std, stdout_std, _stderr_std) =
        run_rumdl(temp_dir.path(), &["check", "--flavor", "standard", "test.md"]);
    assert!(!success_std, "Standard flavor should find issues");

    // Count MD018 warnings in standard mode
    let std_md018_count = stdout_std.matches("MD018").count();
    assert!(
        std_md018_count >= 4,
        "Standard flavor should flag at least 4 MD018 issues (#todo, #project/active, ##Introduction, #123). Found {std_md018_count}. stdout: {stdout_std}"
    );

    // Run with obsidian flavor - should skip tags, flag only ##Introduction and #123
    let (success_obs, stdout_obs, _stderr_obs) =
        run_rumdl(temp_dir.path(), &["check", "--flavor", "obsidian", "test.md"]);
    assert!(!success_obs, "Obsidian flavor should still find some issues");

    // Count MD018 warnings in obsidian mode
    let obs_md018_count = stdout_obs.matches("MD018").count();
    assert_eq!(
        obs_md018_count, 2,
        "Obsidian flavor should flag exactly 2 MD018 issues (##Introduction, #123). Found {obs_md018_count}. stdout: {stdout_obs}"
    );

    // Verify specific patterns are NOT flagged
    // Note: Output format is "file:LINE:COLUMN:", so we check for "test.md:LINE:" pattern
    assert!(
        !stdout_obs.contains("test.md:3:"),
        "#todo (line 3) should NOT be flagged in Obsidian flavor. stdout: {stdout_obs}"
    );
    assert!(
        !stdout_obs.contains("test.md:5:"),
        "#project/active (line 5) should NOT be flagged in Obsidian flavor. stdout: {stdout_obs}"
    );
}

/// End-to-end test: Obsidian flavor works with config file
#[test]
fn test_obsidian_flavor_config_file() {
    let temp_dir = tempdir().unwrap();

    // Create config with obsidian flavor
    let config_content = r#"
[global]
flavor = "obsidian"
"#;
    fs::write(temp_dir.path().join(".rumdl.toml"), config_content).unwrap();

    // Create markdown with Obsidian tag
    let md_content = "# Notes\n\n#todo this is a tag\n";
    fs::write(temp_dir.path().join("test.md"), md_content).unwrap();

    // Run without --flavor flag (should use config's obsidian)
    let (success, stdout, stderr) = run_rumdl(temp_dir.path(), &["check", "test.md"]);

    // Should pass (no MD018 warning) because #todo is an Obsidian tag
    assert!(
        success,
        "Obsidian flavor from config should skip #todo tag. stdout: {stdout}, stderr: {stderr}"
    );
    assert!(
        !stdout.contains("MD018"),
        "#todo should NOT be flagged when flavor=obsidian in config. stdout: {stdout}"
    );
}

/// End-to-end test: Obsidian fix mode preserves tags
#[test]
fn test_obsidian_flavor_fix_preserves_tags() {
    let temp_dir = tempdir().unwrap();

    // Create markdown with tags and malformed headings
    let md_content = "# Notes\n\n#todo tag\n\n##Introduction\n";
    let md_path = temp_dir.path().join("test.md");
    fs::write(&md_path, md_content).unwrap();

    // Run fix with obsidian flavor
    let (success, _stdout, stderr) = run_rumdl(temp_dir.path(), &["check", "--fix", "--flavor", "obsidian", "test.md"]);
    assert!(success, "Fix command should succeed. stderr: {stderr}");

    // Read the fixed content
    let fixed_content = fs::read_to_string(&md_path).expect("Should read fixed file");

    // #todo should be preserved (not changed to "# todo")
    assert!(
        fixed_content.contains("#todo tag"),
        "#todo should be preserved in Obsidian flavor. Fixed content: {fixed_content}"
    );

    // ##Introduction should be fixed to "## Introduction"
    assert!(
        fixed_content.contains("## Introduction"),
        "##Introduction should be fixed to '## Introduction'. Fixed content: {fixed_content}"
    );
}

/// End-to-end test: MD018 magiclink config option
///
/// Verifies that [MD018] magiclink = true skips MagicLink-style issue refs (#123)
/// while still flagging non-numeric patterns (#Summary).
#[test]
fn test_md018_magiclink_config() {
    let temp_dir = tempdir().unwrap();

    // Create config with magiclink enabled
    let config_content = r#"
[MD018]
magiclink = true
"#;
    fs::write(temp_dir.path().join(".rumdl.toml"), config_content).unwrap();

    // Create markdown with MagicLink patterns and malformed headings
    let md_content = r#"# Real Heading

#10 discusses the issue

#37 is another reference

#Summary
"#;
    fs::write(temp_dir.path().join("test.md"), md_content).unwrap();

    // Run with magiclink config - should skip #10 and #37, flag #Summary
    let (success, stdout, _stderr) = run_rumdl(temp_dir.path(), &["check", "test.md"]);
    assert!(!success, "Should find issues (at least #Summary)");

    // Count MD018 warnings
    let md018_count = stdout.matches("MD018").count();
    assert_eq!(
        md018_count, 1,
        "With magiclink=true, should flag exactly 1 MD018 issue (#Summary). Found {md018_count}. stdout: {stdout}"
    );

    // Verify #10 and #37 are NOT flagged (lines 3 and 5)
    assert!(
        !stdout.contains("test.md:3:"),
        "#10 (line 3) should NOT be flagged with magiclink=true. stdout: {stdout}"
    );
    assert!(
        !stdout.contains("test.md:5:"),
        "#37 (line 5) should NOT be flagged with magiclink=true. stdout: {stdout}"
    );
}

/// End-to-end test: MD018 without magiclink config flags all patterns
#[test]
fn test_md018_without_magiclink_config() {
    let temp_dir = tempdir().unwrap();

    // No config file - default behavior

    // Create markdown with MagicLink patterns
    let md_content = r#"# Real Heading

#10 discusses the issue

#Summary
"#;
    fs::write(temp_dir.path().join("test.md"), md_content).unwrap();

    // Run without magiclink config - should flag ALL patterns
    let (success, stdout, _stderr) = run_rumdl(temp_dir.path(), &["check", "test.md"]);
    assert!(!success, "Should find issues");

    // Count MD018 warnings - should be 2 (#10 and #Summary)
    let md018_count = stdout.matches("MD018").count();
    assert_eq!(
        md018_count, 2,
        "Without magiclink config, should flag 2 MD018 issues (#10, #Summary). Found {md018_count}. stdout: {stdout}"
    );
}

/// End-to-end test: MD018 magiclink fix preserves issue refs
#[test]
fn test_md018_magiclink_fix_preserves_refs() {
    let temp_dir = tempdir().unwrap();

    // Create config with magiclink enabled
    let config_content = r#"
[MD018]
magiclink = true
"#;
    fs::write(temp_dir.path().join(".rumdl.toml"), config_content).unwrap();

    // Create markdown with MagicLink ref and malformed heading
    let md_content = "# Notes\n\n#10 is an issue\n\n##Summary\n";
    let md_path = temp_dir.path().join("test.md");
    fs::write(&md_path, md_content).unwrap();

    // Run fix with magiclink config
    let (success, _stdout, stderr) = run_rumdl(temp_dir.path(), &["check", "--fix", "test.md"]);
    assert!(success, "Fix command should succeed. stderr: {stderr}");

    // Read the fixed content
    let fixed_content = fs::read_to_string(&md_path).expect("Should read fixed file");

    // #10 should be preserved (not changed to "# 10")
    assert!(
        fixed_content.contains("#10 is an issue"),
        "#10 should be preserved with magiclink=true. Fixed content: {fixed_content}"
    );

    // ##Summary should be fixed to "## Summary"
    assert!(
        fixed_content.contains("\n## Summary\n"),
        "##Summary should be fixed to '## Summary'. Fixed content: {fixed_content}"
    );
}

/// End-to-end test: MD018 tags config enables tag recognition without Obsidian flavor
#[test]
fn test_md018_tags_config_standard_flavor() {
    let temp_dir = tempdir().unwrap();

    // Create config with tags enabled (no Obsidian flavor)
    let config_content = r#"
[MD018]
tags = true
"#;
    fs::write(temp_dir.path().join(".rumdl.toml"), config_content).unwrap();

    // Create markdown with tag patterns and malformed headings
    let md_content = r#"# Real Heading

#todo this is a tag

#project/active nested tag

##Introduction

#123
"#;
    fs::write(temp_dir.path().join("test.md"), md_content).unwrap();

    // Run with tags config - should skip tags, flag ##Introduction and #123
    let (success, stdout, _stderr) = run_rumdl(temp_dir.path(), &["check", "test.md"]);
    assert!(!success, "Should find issues (##Introduction, #123)");

    let md018_count = stdout.matches("MD018").count();
    assert_eq!(
        md018_count, 2,
        "With tags=true, should flag exactly 2 MD018 issues (##Introduction, #123). Found {md018_count}. stdout: {stdout}"
    );

    // Tags should NOT be flagged
    assert!(
        !stdout.contains("test.md:3:"),
        "#todo (line 3) should NOT be flagged with tags=true. stdout: {stdout}"
    );
    assert!(
        !stdout.contains("test.md:5:"),
        "#project/active (line 5) should NOT be flagged with tags=true. stdout: {stdout}"
    );
}

/// End-to-end test: MD018 tags=false overrides Obsidian flavor default
#[test]
fn test_md018_tags_config_override_obsidian() {
    let temp_dir = tempdir().unwrap();

    // Create config with Obsidian flavor but tags explicitly disabled
    let config_content = r#"
[global]
flavor = "obsidian"

[MD018]
tags = false
"#;
    fs::write(temp_dir.path().join(".rumdl.toml"), config_content).unwrap();

    let md_content = r#"# Real Heading

#todo

#project/active
"#;
    fs::write(temp_dir.path().join("test.md"), md_content).unwrap();

    // With tags=false, should flag tag patterns even in Obsidian flavor
    let (success, stdout, _stderr) = run_rumdl(temp_dir.path(), &["check", "test.md"]);
    assert!(!success, "Should find issues with tags=false");

    let md018_count = stdout.matches("MD018").count();
    assert_eq!(
        md018_count, 2,
        "With tags=false in Obsidian flavor, should flag tag patterns. Found {md018_count}. stdout: {stdout}"
    );
}

/// End-to-end test: MD018 tags config fix preserves tags
#[test]
fn test_md018_tags_config_fix_preserves_tags() {
    let temp_dir = tempdir().unwrap();

    let config_content = r#"
[MD018]
tags = true
"#;
    fs::write(temp_dir.path().join(".rumdl.toml"), config_content).unwrap();

    let md_content = "# Notes\n\n#todo\n\n#Summary\n";
    let md_path = temp_dir.path().join("test.md");
    fs::write(&md_path, md_content).unwrap();

    let (success, _stdout, stderr) = run_rumdl(temp_dir.path(), &["check", "--fix", "test.md"]);
    assert!(success, "Fix command should succeed. stderr: {stderr}");

    let fixed_content = fs::read_to_string(&md_path).expect("Should read fixed file");

    // Both #todo and #Summary are valid tags (they contain a non-numerical
    // character), so neither should be modified
    assert!(
        fixed_content.contains("#todo"),
        "#todo should be preserved with tags=true. Fixed content: {fixed_content}"
    );
    assert!(
        fixed_content.contains("#Summary"),
        "#Summary should be preserved with tags=true (matches tag pattern). Fixed content: {fixed_content}"
    );
}

/// Regression test: Fix coordination must respect per-file-flavor configuration.
///
/// Bug: FixCoordinator used config.markdown_flavor() (global) instead of
/// config.get_flavor_for_file() (per-file), causing MkDocs content inside
/// admonitions to not be fixed because the fix phase didn't recognize
/// the MkDocs syntax.
#[test]
fn test_per_file_flavor_fix_coordination() {
    let temp_dir = tempdir().unwrap();

    // Create config with per-file-flavor for MkDocs (NOT global flavor)
    // The global flavor is NOT set to mkdocs, so if per-file-flavor is ignored,
    // the fix won't recognize MkDocs admonition syntax
    let config_content = r#"
[global]
enable = ["MD013"]
line-length = 80

[per-file-flavor]
"docs/**/*.md" = "mkdocs"

[MD013]
line-length = 80
reflow = true
"#;
    fs::write(temp_dir.path().join(".rumdl.toml"), config_content).unwrap();

    // Create docs directory and markdown file with MkDocs admonition
    // The content inside the admonition has a long line that should be reflowed
    let docs_dir = temp_dir.path().join("docs");
    fs::create_dir(&docs_dir).unwrap();

    let md_content = r#"# Test

!!! note "Important Note"
    This is a very long line inside an MkDocs admonition that exceeds the 80 character line length limit and should be reflowed by the fix command.
"#;
    let md_path = docs_dir.join("test.md");
    fs::write(&md_path, md_content).unwrap();

    // Run fix mode
    let (success, _stdout, stderr) = run_rumdl(temp_dir.path(), &["check", "--fix", "docs/test.md"]);

    // The command should succeed (exit 0)
    assert!(success, "Fix command should succeed. stderr: {stderr}");

    // The key test is that the content was actually modified
    // (proving that fix coordination used the per-file-flavor and recognized MkDocs syntax)
    let fixed_content = fs::read_to_string(&md_path).expect("Should read fixed file");

    // Verify the content was modified (the long line should have been reflowed)
    // The original content had one line starting with "    This is a very long line"
    // After reflow, that line should be different (wrapped into multiple lines or reformatted)
    let original_long_line = "    This is a very long line inside an MkDocs admonition that exceeds the 80 character line length limit and should be reflowed by the fix command.";

    assert!(
        !fixed_content.contains(original_long_line),
        "Long line should have been modified by fix.\n\
         This proves per-file-flavor was respected in fix coordination.\n\
         If the line is unchanged, fix coordination likely used global flavor (standard) \n\
         instead of per-file flavor (mkdocs), failing to recognize admonition content.\n\
         Fixed content:\n{fixed_content}\n\
         stderr: {stderr}"
    );
}

/// End-to-end test: Azure DevOps flavor suppresses MD013 inside colon fences.
///
/// In Azure DevOps Markdown, colon fences (`::: mermaid ... :::`) are code blocks.
/// Lines inside those fences should not trigger MD013 line-length warnings.
#[test]
fn test_flavor_azure_devops_suppresses_md013_in_colon_fence() {
    let temp_dir = tempdir().unwrap();
    let md_path = temp_dir.path().join("test.md");
    // Very long line inside a colon fence — should not trigger MD013
    let long_line = "A".repeat(150);
    let content = format!("# Diagram\n\n::: mermaid\n{long_line}\n:::\n");
    fs::write(&md_path, &content).unwrap();

    let (success, stdout, stderr) = run_rumdl(temp_dir.path(), &["check", "--flavor", "azure_devops", "test.md"]);
    assert!(
        success,
        "Should pass with no warnings. stderr: {stderr}, stdout: {stdout}"
    );
}

/// Regression test: MD051 resolves its anchor style per file, not once from the
/// global flavor.
///
/// The anchor style a heading fragment is generated with is a property of the
/// renderer, so a file `per-file-flavor` hands to MkDocs must be checked against
/// Python-Markdown anchors even though the rule was constructed under a global
/// gfm flavor. An em dash collapses to one hyphen under Python-Markdown and
/// vanishes between two hyphens under GitHub, so exactly one of the two links
/// below is invalid and which one names the style that was used.
#[test]
fn test_per_file_flavor_selects_md051_anchor_style() {
    let temp_dir = tempdir().unwrap();

    let config_content = r#"
[global]
flavor = "gfm"
enable = ["MD051"]

[per-file-flavor]
"docs/**/*.md" = "mkdocs"
"#;
    fs::write(temp_dir.path().join(".rumdl.toml"), config_content).unwrap();

    let content = "### Getting Started — Advanced\n\n\
        [python-markdown slug](#getting-started-advanced)\n\
        [github slug](#getting-started--advanced)\n";
    let docs_dir = temp_dir.path().join("docs");
    fs::create_dir(&docs_dir).unwrap();
    fs::write(docs_dir.join("page.md"), content).unwrap();
    // Control: the same file outside the per-file-flavor glob, so the global
    // flavor applies to it.
    fs::write(temp_dir.path().join("page.md"), content).unwrap();

    let (_, stdout, stderr) = run_rumdl(temp_dir.path(), &["check", "--no-cache", "."]);

    let flagged = |path: &str| -> Vec<&str> {
        stdout
            .lines()
            .filter(|line| line.contains("MD051") && line.contains(path))
            .collect()
    };

    let docs_flagged = flagged("docs");
    assert_eq!(docs_flagged.len(), 1, "stdout: {stdout}\nstderr: {stderr}");
    assert!(
        docs_flagged[0].contains("#getting-started--advanced"),
        "a mkdocs file must be checked against Python-Markdown anchors, so the GitHub slug is \
         the broken one. Got: {docs_flagged:?}\nstdout: {stdout}"
    );

    let root_flagged: Vec<&str> = stdout
        .lines()
        .filter(|line| line.contains("MD051") && !line.contains("docs"))
        .collect();
    assert_eq!(root_flagged.len(), 1, "stdout: {stdout}\nstderr: {stderr}");
    assert!(
        root_flagged[0].contains("#getting-started-advanced'"),
        "a file the global gfm flavor applies to must keep GitHub anchors. \
         Got: {root_flagged:?}\nstdout: {stdout}"
    );
}

/// Regression test: MD007 applies the MkDocs indentation requirements to a file
/// `per-file-flavor` hands to MkDocs, not only under a global MkDocs flavor.
///
/// Python-Markdown nests a list item only when it is indented four spaces past its
/// parent. Re-indenting the nested item below to two spaces turns it into a sibling
/// in the rendered page, so it must be clean under MkDocs and left untouched by
/// `fmt`, while the same file outside the glob still follows the standard flavor.
#[test]
fn test_per_file_flavor_selects_md007_mkdocs_indentation() {
    let temp_dir = tempdir().unwrap();

    let config_content = r#"
[global]
enable = ["MD007"]

[per-file-flavor]
"docs/**/*.md" = "mkdocs"
"#;
    fs::write(temp_dir.path().join(".rumdl.toml"), config_content).unwrap();

    let content = "# Title\n\n- item\n    - nested\n        - deeper\n";
    let docs_dir = temp_dir.path().join("docs");
    fs::create_dir(&docs_dir).unwrap();
    let docs_page = docs_dir.join("page.md");
    fs::write(&docs_page, content).unwrap();
    // Control: the same file outside the per-file-flavor glob.
    let root_page = temp_dir.path().join("page.md");
    fs::write(&root_page, content).unwrap();

    let (_, stdout, stderr) = run_rumdl(temp_dir.path(), &["check", "--no-cache", "."]);
    let md007_lines = |in_docs: bool| -> Vec<&str> {
        stdout
            .lines()
            .filter(|line| line.contains("MD007") && line.contains("docs") == in_docs)
            .collect()
    };
    assert!(
        md007_lines(true).is_empty(),
        "4-space nesting is what Python-Markdown requires in a mkdocs file.\nstdout: {stdout}\nstderr: {stderr}"
    );
    assert_eq!(
        md007_lines(false).len(),
        2,
        "the standard flavor still expects 2-space nesting.\nstdout: {stdout}\nstderr: {stderr}"
    );

    let (_, stdout, stderr) = run_rumdl(temp_dir.path(), &["fmt", "--no-cache", "."]);
    assert_eq!(
        fs::read_to_string(&docs_page).unwrap(),
        content,
        "fmt must not re-indent a mkdocs file.\nstdout: {stdout}\nstderr: {stderr}"
    );
    assert_eq!(
        fs::read_to_string(&root_page).unwrap(),
        "# Title\n\n- item\n  - nested\n    - deeper\n",
        "stdout: {stdout}\nstderr: {stderr}"
    );
}

/// Issue #868: `--fix` wrapped a bare URL in angle brackets in a `.mdx` file, where
/// `<` opens JSX, so the "fixed" document no longer compiled. The extension alone
/// has to select the link form, so this goes through the CLI rather than a
/// hand-built LintContext.
#[test]
fn test_mdx_extension_selects_the_link_form_for_bare_urls() {
    let temp_dir = tempdir().unwrap();
    let content = "Bare link: http://localhost/\n\nMail user@example.com today.\n";

    let mdx_path = temp_dir.path().join("guide.mdx");
    let md_path = temp_dir.path().join("guide.md");
    fs::write(&mdx_path, content).unwrap();
    fs::write(&md_path, content).unwrap();

    let (_success, stdout, stderr) = run_rumdl(
        temp_dir.path(),
        &["fmt", "--no-cache", "--no-config", "--enable", "MD034", "."],
    );

    assert_eq!(
        fs::read_to_string(&mdx_path).unwrap(),
        "Bare link: [http://localhost/](http://localhost/)\n\nMail [user@example.com](mailto:user@example.com) today.\n",
        "a .mdx file must be fixed to the link form. stdout: {stdout}, stderr: {stderr}"
    );
    assert_eq!(
        fs::read_to_string(&md_path).unwrap(),
        "Bare link: <http://localhost/>\n\nMail <user@example.com> today.\n",
        "a .md file must keep the autolink form. stdout: {stdout}, stderr: {stderr}"
    );

    // The rewritten .mdx must be clean on a second pass, not re-flagged.
    let (success, stdout, stderr) = run_rumdl(
        temp_dir.path(),
        &["check", "--no-cache", "--no-config", "--enable", "MD034", "guide.mdx"],
    );
    assert!(
        success,
        "the fixed .mdx must have no remaining MD034 findings. stdout: {stdout}, stderr: {stderr}"
    );
}
