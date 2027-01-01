//! MD073 TOC requirements through the binary on a temporary workspace.

use std::fs;
use std::io::Write;
use std::process::{Command, Stdio};
use tempfile::TempDir;

const EMBEDDED_MARKDOWN: &str = r#"[MD073]
enabled = true
required-over-lines = 20
required-over-headings = 1

[code-block-tools]
enabled = true

[code-block-tools.languages.markdown]
lint = ["rumdl"]
format = ["rumdl"]
"#;

fn workspace(config: &str, content: &str) -> TempDir {
    workspace_with("reference.md", config, content)
}

fn workspace_with(file: &str, config: &str, content: &str) -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join(".rumdl.toml"), config).unwrap();
    fs::write(dir.path().join(file), content).unwrap();
    dir
}

fn check(config: &str, content: &str) -> (Option<i32>, String) {
    check_in(&workspace(config, content), &[])
}

fn check_in(dir: &TempDir, options: &[&str]) -> (Option<i32>, String) {
    check_file_in(dir, "reference.md", options)
}

fn check_file_in(dir: &TempDir, file: &str, options: &[&str]) -> (Option<i32>, String) {
    run_in(dir, &[&["--no-cache", file], options].concat(), "")
}

fn run_in(dir: &TempDir, arguments: &[&str], stdin: &str) -> (Option<i32>, String) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_rumdl"))
        .current_dir(dir.path())
        .arg("check")
        .args(arguments)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(stdin.as_bytes()).unwrap();
    let output = child.wait_with_output().unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    (output.status.code(), text)
}

fn document_with_late_toc(stop_marker_line: &str) -> String {
    let introduction = "Text.\n".repeat(19);
    let body = "Text.\n".repeat(13);
    format!("# Title\n\n{introduction}\n<!-- toc -->\n- [Usage](#usage)\n{stop_marker_line}\n\n## Usage\n\n{body}")
}

fn document_with_no_toc() -> String {
    let content = format!("# Title\n\nText.\n\n## Usage\n\n{}", "Text.\n".repeat(34));
    assert_eq!(content.lines().count(), 40);
    content
}

fn md073_lines(output: &str) -> Vec<&str> {
    output.lines().filter(|line| line.contains("MD073")).collect()
}

#[test]
fn a_long_file_with_no_markers_is_clean_without_the_option() {
    let content = format!("# Title\n\n## Usage\n\n{}", "Text.\n".repeat(146));
    assert_eq!(content.lines().count(), 150);

    let (code, output) = check("[MD073]\nenabled = true\n", &content);

    assert_eq!(code, Some(0), "{output}");
    assert!(!output.contains("MD073"), "{output}");
}

#[test]
fn both_spellings_of_the_key_set_the_limit() {
    for key in ["required-over-lines", "required_over_lines"] {
        let config = format!("[MD073]\nenabled = true\n{key} = 20\n");

        let (code, output) = check(&config, &document_with_late_toc("<!-- tocstop -->"));

        assert_eq!(code, Some(1), "{key}: {output}");
        assert!(
            output.contains("TOC ends at line 25, but must end by line 20 (required-over-lines = 20)"),
            "{key}: {output}"
        );
        assert!(!output.contains("config warning"), "{key}: {output}");
        assert!(!output.contains("Unknown option"), "{key}: {output}");
    }
}

#[test]
fn a_start_marker_with_extra_spaces_is_reported() {
    let content = format!("# Title\n\n<!--  toc  -->\n\n## Usage\n\n{}", "Text.\n".repeat(30));

    let (code, output) = check("[MD073]\nenabled = true\nrequired-over-lines = 20\n", &content);

    assert_eq!(code, Some(1), "{output}");
    assert!(
        output.contains("TOC start marker at line 3 has no `<!-- tocstop -->`"),
        "{output}"
    );
}

#[test]
fn an_inline_disable_on_the_stop_marker_accepts_a_late_toc() {
    let (code, output) = check(
        "[MD073]\nenabled = true\nrequired-over-lines = 20\n",
        &document_with_late_toc("<!-- tocstop --> <!-- rumdl-disable-line MD073 -->"),
    );

    assert_eq!(code, Some(0), "{output}");
}

#[test]
fn a_generated_link_cannot_be_split_by_a_shortcut_reference_or_a_trailing_backslash() {
    let source = "# Ref\n\n<!-- toc -->\n<!-- tocstop -->\n\n## [1.0.0] release\n\n## Path C:\\\n\n[1.0.0]: https://example.com\n";
    let dir = workspace("[MD073]\nenabled = true\n", source);
    let (code, output) = check_in(&dir, &["--fix", "-e", "MD073"]);
    let fixed = fs::read_to_string(dir.path().join("reference.md")).unwrap();
    assert_eq!(code, Some(0), "{output}\n{fixed}");
    let destinations: Vec<_> = pulldown_cmark::Parser::new(&fixed)
        .filter_map(|event| match event {
            pulldown_cmark::Event::Start(pulldown_cmark::Tag::Link { dest_url, .. }) => Some(dest_url.to_string()),
            _ => None,
        })
        .collect();
    assert_eq!(
        destinations,
        ["#100-release", "#path-c", "https://example.com"],
        "{fixed}"
    );
    let (code, output) = check_in(&dir, &["-e", "MD073"]);
    assert_eq!(code, Some(0), "{output}");
}

#[test]
fn a_generated_link_handles_literal_brackets_and_code() {
    for markers in ["", "<!-- toc -->\n<!-- tocstop -->\n\n"] {
        let content = format!(
            "# Title\n\n{markers}## Type ] to finish\n\n## Options for `]`\n\n## Open [ here\n\n{}",
            "Text.\n".repeat(22)
        );
        let dir = workspace("[MD073]\nenabled = true\nrequired-over-lines = 20\n", &content);
        let read = || fs::read_to_string(dir.path().join("reference.md")).unwrap();
        let (code, output) = check_in(&dir, &["--fix", "-e", "MD073"]);
        let fixed = read();
        assert_eq!(code, Some(0), "{output}\n{fixed}");
        assert!(fixed.contains(r"- [Type \] to finish](#type--to-finish)"), "{fixed}");
        assert!(fixed.contains("- [Options for `]`](#options-for-)"), "{fixed}");
        assert!(fixed.contains(r"- [Open \[ here](#open--here)"), "{fixed}");
        let links = pulldown_cmark::Parser::new(&fixed)
            .filter(|event| matches!(event, pulldown_cmark::Event::Start(pulldown_cmark::Tag::Link { .. })))
            .count();
        assert_eq!(links, 3, "{fixed}");
        let (code, output) = check_in(&dir, &["--fix", "-e", "MD073"]);
        assert_eq!(code, Some(0), "{output}");
        assert_eq!(read(), fixed);
    }
}

#[test]
fn the_inserted_toc_is_clean_and_stable() {
    let content = format!(
        "# Title\n\nText.\n\n## Usage\n\n### Setup\n\n## License\n\n{}",
        "Text.\n".repeat(30)
    );
    assert_eq!(content.lines().count(), 40);
    let dir = workspace("[MD073]\nenabled = true\nrequired-over-lines = 20\n", &content);
    let read = || fs::read_to_string(dir.path().join("reference.md")).unwrap();

    let (code, output) = check_in(&dir, &["--fix"]);
    assert_eq!(code, Some(0), "{output}");
    let fixed = read();
    assert_eq!(
        fixed,
        content.replace(
            "## Usage\n",
            "<!-- toc -->\n- [Usage](#usage)\n  - [Setup](#setup)\n- [License](#license)\n<!-- tocstop -->\n\n## Usage\n"
        )
    );

    let (code, output) = check_in(&dir, &[]);
    assert_eq!(code, Some(0), "{output}");

    let (code, output) = check_in(&dir, &["--fix"]);
    assert_eq!(code, Some(0), "{output}");
    assert_eq!(read(), fixed);
}

#[test]
fn autofix_inserts_a_missing_toc_only_if_its_stop_marker_fits() {
    let content = format!(
        "# Title\n\n{}\n## Usage\n\n## License\n\nText.\n",
        "Intro text.\n".repeat(11)
    );
    for (limit, expected_code) in [(17, 1), (18, 0)] {
        let config = format!("[MD073]\nenabled = true\nrequired-over-lines = {limit}\n");
        let dir = workspace(&config, &content);

        let (code, output) = check_in(&dir, &["--fix", "-e", "MD073"]);
        let fixed = fs::read_to_string(dir.path().join("reference.md")).unwrap();
        assert_eq!(code, Some(expected_code), "{output}\n{fixed}");
        if expected_code == 1 {
            assert_eq!(fixed, content);
            assert!(output.contains("would end at line 18"), "{output}");
        } else {
            assert_eq!(fixed.lines().nth(17), Some("<!-- tocstop -->"), "{fixed}");
            let (code, output) = check_in(&dir, &["-e", "MD073"]);
            assert_eq!(code, Some(0), "{output}");
        }
    }
}

#[test]
fn a_heading_limit_counts_only_headings_that_would_be_listed() {
    let intro = format!("# Title\n\n{}\n", "Intro text.\n".repeat(110));
    let sections =
        "## Usage\n\nDetails.\n\n### Setup\n\nDetails.\n\n#### Deep detail\n\n```markdown\n## Example\n```\n";
    let config = "[MD073]\nenabled = true\nmin-level = 1\nmax-level = 3\nrequired-over-headings = 2\n";
    let (code, output) = check(config, &format!("{intro}{sections}"));
    assert_eq!(code, Some(0), "{output}");
    assert!(!output.contains("Unknown option"), "{output}");

    let content = format!("{intro}{sections}\n## License\n");
    let dir = workspace(config, &content);
    let (code, output) = check_in(&dir, &["-e", "MD073"]);
    assert_eq!(code, Some(1), "{output}");
    assert!(output.contains("required-over-headings = 2"), "{output}");

    let (code, output) = check_in(&dir, &["--fix", "-e", "MD073"]);
    let fixed = fs::read_to_string(dir.path().join("reference.md")).unwrap();
    assert_eq!(code, Some(0), "{output}\n{fixed}");
    assert!(fixed.starts_with(&format!(
        "{intro}<!-- toc -->\n- [Usage](#usage)\n  - [Setup](#setup)\n- [License](#license)\n<!-- tocstop -->\n"
    )));
    let (code, output) = check_in(&dir, &["-e", "MD073"]);
    assert_eq!(code, Some(0), "{output}");
}

#[test]
fn either_requirement_can_trigger_a_missing_toc() {
    let config = "[MD073]\nenabled = true\nrequired-over-lines = 20\nrequired-over-headings = 2\n";
    for (content, option) in [
        (
            "# Title\n\n## Usage\n\n## Setup\n\n## License\n".to_string(),
            "required-over-headings = 2",
        ),
        (document_with_no_toc(), "required-over-lines = 20"),
    ] {
        let (code, output) = check(config, &content);
        assert_eq!(code, Some(1), "{output}");
        assert_eq!(md073_lines(&output).len(), 1, "{output}");
        assert!(output.contains(option), "{output}");
    }

    let late = document_with_late_toc("<!-- tocstop -->");
    let (code, output) = check(config, &late);
    assert_eq!(code, Some(1), "{output}");
    assert!(
        output.contains("TOC ends at line 25, but must end by line 20"),
        "{output}"
    );
}

#[test]
fn heading_based_autofix_does_not_create_a_line_based_violation() {
    let content = "# Title\n\nIntro.\n\n## Usage\n\n## License\n";
    let dir = workspace(
        "[MD073]\nenabled = true\nrequired-over-headings = 1\nrequired-over-lines = 7\n",
        content,
    );
    let (code, output) = check_in(&dir, &["--fix", "-e", "MD073"]);
    assert_eq!(code, Some(1), "{output}");
    assert!(output.contains("would end at line 8"), "{output}");
    assert_eq!(fs::read_to_string(dir.path().join("reference.md")).unwrap(), content);
}

#[test]
fn the_inserted_toc_goes_above_a_link_target_with_the_default_rules() {
    let content = document_with_no_toc().replace("Text.\n\n## Usage", "<a id=\"old\"></a>\n## Usage");
    let dir = workspace("[MD073]\nenabled = true\nrequired-over-lines = 20\n", &content);
    check_in(&dir, &["--fix"]);

    let fixed = fs::read_to_string(dir.path().join("reference.md")).unwrap();
    let toc = "<!-- toc -->\n- [Usage](#usage)\n<!-- tocstop -->\n\n<a id=\"old\"></a>\n\n## Usage\n";
    assert!(fixed.contains(toc), "{fixed}");

    check_in(&dir, &["--fix"]);
    assert_eq!(fs::read_to_string(dir.path().join("reference.md")).unwrap(), fixed);
}

#[test]
fn the_inserted_toc_is_stable_with_plus_list_markers() {
    let content = format!("# Title\n\nText.\n\n## Usage\n\n### Setup\n\n{}", "Text.\n".repeat(32));
    assert_eq!(content.lines().count(), 40);
    let dir = workspace(
        "[MD004]\nstyle = \"plus\"\n\n[MD073]\nenabled = true\nrequired-over-lines = 20\n",
        &content,
    );
    let expected = content.replace(
        "## Usage\n",
        "<!-- toc -->\n+ [Usage](#usage)\n  + [Setup](#setup)\n<!-- tocstop -->\n\n## Usage\n",
    );

    for run in 1..=2 {
        let (code, output) = check_in(&dir, &["--fix"]);

        assert_eq!(code, Some(0), "run {run}: {output}");
        assert!(!output.to_lowercase().contains("conflict"), "run {run}: {output}");
        assert_eq!(
            fs::read_to_string(dir.path().join("reference.md")).unwrap(),
            expected,
            "run {run}"
        );
    }
}

#[test]
fn markers_in_place_of_the_toc_of_another_tool_get_the_toc() {
    let content = format!(
        "# Title\n\n<!-- toc -->\n<!-- tocstop -->\n\n## Usage\n\n## License\n\n{}",
        "Text.\n".repeat(31)
    );
    let dir = workspace("[MD073]\nenabled = true\nrequired-over-lines = 20\n", &content);
    let expected = content.replace(
        "<!-- toc -->\n",
        "<!-- toc -->\n- [Usage](#usage)\n- [License](#license)\n",
    );

    for _ in 0..2 {
        let (code, output) = check_in(&dir, &["--fix"]);
        assert_eq!(code, Some(0), "{output}");
        assert_eq!(fs::read_to_string(dir.path().join("reference.md")).unwrap(), expected);
    }
}

#[test]
fn the_fix_inserts_no_toc_in_an_mdx_file() {
    // MD022 adds a blank line below `<div markdown>`.
    let config = "[global]\ndisable = [\"MD022\"]\n\n[MD073]\nenabled = true\nrequired-over-lines = 20\n";
    for start in [
        "# Title\n\n## Usage\n\n",
        "# Title\n\n<div markdown>\n## Usage\n\n</div>\n\n",
    ] {
        let content = format!("{start}{}", "Text.\n".repeat(40 - start.lines().count()));
        let dir = workspace_with("a.mdx", config, &content);

        let (_, output) = check_file_in(&dir, "a.mdx", &["--fix"]);

        assert!(!output.contains("MD073"), "{output}");
        assert_eq!(fs::read_to_string(dir.path().join("a.mdx")).unwrap(), content);
    }
}

#[test]
fn the_inserted_toc_does_not_take_a_heading_from_its_next_line_directive() {
    let content = format!(
        "# Title\n\nText.\n\n<!-- rumdl-disable-next-line MD026 -->\n## What is it!\n\n{}",
        "Text.\n".repeat(33)
    );
    assert_eq!(content.lines().count(), 40);
    let dir = workspace("[MD073]\nenabled = true\nrequired-over-lines = 20\n", &content);

    let (code, output) = check_in(&dir, &["--fix"]);

    assert_eq!(code, Some(0), "{output}");
    assert_eq!(
        fs::read_to_string(dir.path().join("reference.md")).unwrap(),
        content.replace(
            "<!-- rumdl",
            "<!-- toc -->\n- [What is it!](#what-is-it)\n<!-- tocstop -->\n\n<!-- rumdl"
        )
    );
}

fn document_with_example(example: &str) -> String {
    format!("# Title\n\n<!-- toc -->\n- [Usage](#usage)\n<!-- tocstop -->\n\n## Usage\n\n```markdown\n{example}```\n")
}

#[test]
fn a_long_markdown_example_needs_no_toc() {
    let text = "Text.\n".repeat(23);
    for example in [
        format!("## Example\n\n### Details\n\n{text}"),
        // An inline option makes rumdl build the rule again from the configuration.
        format!(
            "<!-- rumdl-configure-file {{\"MD073\":{{\"min-level\":2}}}} -->\n\n## Example\n\n### Details\n\n{text}"
        ),
    ] {
        let content = document_with_example(&example);
        for lint_only in [true, false] {
            let config = if lint_only {
                EMBEDDED_MARKDOWN.replace("format = [\"rumdl\"]\n", "")
            } else {
                EMBEDDED_MARKDOWN.to_string()
            };
            let dir = workspace(&config, &content);

            for options in [&[][..], &["--fix"][..]] {
                let (code, output) = check_in(&dir, options);
                assert_eq!(code, Some(0), "{options:?}: {output}");
                assert!(!output.contains("MD073"), "{options:?}: {output}");
            }
            assert_eq!(fs::read_to_string(dir.path().join("reference.md")).unwrap(), content);
        }
    }
}

#[test]
fn a_stale_toc_in_a_markdown_example_is_reported() {
    let content = document_with_example("<!-- toc -->\n- [Old](#old)\n<!-- tocstop -->\n\n## Example\n");

    let (code, output) = check(EMBEDDED_MARKDOWN, &content);

    assert_eq!(code, Some(1), "{output}");
    assert!(
        output.contains("Table of Contents does not match document headings"),
        "{output}"
    );
}

#[test]
fn a_long_rust_doc_comment_needs_no_toc() {
    let text = format!("//! ### Details\n//!\n{}", "//! Text.\n".repeat(25));
    for first_line in [
        "Module.",
        // An inline option makes rumdl build the rule again from the configuration.
        "<!-- rumdl-configure-file {\"MD073\":{\"min-level\":2}} -->",
    ] {
        let content = format!("//! {first_line}\n//!\n//! ## Usage\n//!\n{text}pub fn f() {{}}\n");
        let dir = workspace_with(
            "lib.rs",
            "[MD073]\nenabled = true\nrequired-over-lines = 20\nrequired-over-headings = 1\n",
            &content,
        );

        for options in [&[][..], &["--fix"][..]] {
            let (code, output) = check_file_in(&dir, "lib.rs", options);
            assert_eq!(code, Some(0), "{options:?}: {output}");
            assert!(!output.contains("MD073"), "{options:?}: {output}");
        }
        assert_eq!(fs::read_to_string(dir.path().join("lib.rs")).unwrap(), content);
    }
}

#[test]
fn a_limit_from_an_extended_config_gives_the_same_output() {
    let limit = "[MD073]\nenabled = true\nrequired-over-lines = 20\n";
    let content = document_with_no_toc();
    let (_, direct) = check(limit, &content);
    let dir = workspace("extends = \"base.toml\"\n", &content);
    fs::write(dir.path().join("base.toml"), limit).unwrap();

    let (code, extended) = check_in(&dir, &[]);

    assert_eq!(code, Some(1), "{extended}");
    assert_eq!(md073_lines(&extended).len(), 1, "{extended}");
    assert_eq!(md073_lines(&extended), md073_lines(&direct));
}

#[test]
fn a_cached_result_agrees_with_the_limit_of_the_run() {
    let dir = workspace("", &document_with_no_toc());

    // Each limit runs with a cold cache and then with a warm cache.
    for limit in [20, 20, 30, 30, 40, 40, 20] {
        let config = format!("[MD073]\nenabled = true\nrequired-over-lines = {limit}\n");
        fs::write(dir.path().join(".rumdl.toml"), config).unwrap();

        let (code, output) = run_in(&dir, &["--cache-dir", "cache", "reference.md"], "");

        if limit == 40 {
            assert_eq!(code, Some(0), "{output}");
        } else {
            assert_eq!(code, Some(1), "{output}");
            assert!(output.contains(&format!("(required-over-lines = {limit})")), "{output}");
        }
    }
    assert!(dir.path().join("cache").is_dir());
}

#[test]
fn stdin_and_a_batch_give_the_output_of_the_file() {
    let content = document_with_no_toc();
    let dir = workspace("[MD073]\nenabled = true\nrequired-over-lines = 20\n", &content);
    let (_, file) = check_in(&dir, &[]);
    assert_eq!(md073_lines(&file).len(), 1, "{file}");

    for (arguments, stdin) in [
        (&["--stdin", "--stdin-filename", "reference.md"][..], content.clone()),
        (&["--stdin-batch"][..], format!("reference.md\0{content}\0")),
    ] {
        let (code, output) = run_in(&dir, arguments, &stdin);

        assert_eq!(code, Some(1), "{arguments:?}: {output}");
        assert_eq!(md073_lines(&output), md073_lines(&file), "{arguments:?}");
    }
}

#[test]
fn the_inserted_toc_has_the_crlf_line_endings_of_the_file() {
    let content = document_with_no_toc();
    let expected = content.replace(
        "## Usage\n",
        "<!-- toc -->\n- [Usage](#usage)\n<!-- tocstop -->\n\n## Usage\n",
    );
    let dir = workspace(
        "[MD073]\nenabled = true\nrequired-over-lines = 20\n",
        &content.replace('\n', "\r\n"),
    );

    for _ in 0..2 {
        let (code, output) = check_in(&dir, &["--fix"]);

        assert_eq!(code, Some(0), "{output}");
        assert_eq!(
            fs::read_to_string(dir.path().join("reference.md")).unwrap(),
            expected.replace('\n', "\r\n")
        );
    }
}
