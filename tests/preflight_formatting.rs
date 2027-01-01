use std::{
    fs,
    path::Path,
    process::{Command, Output},
};
#[path = "support/native_tool.rs"]
mod native_tool;

fn run(root: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_rumdl"))
        .current_dir(root)
        .args(args)
        .output()
        .unwrap()
}
fn assert_unchanged(root: &Path, content: &[u8]) {
    assert_eq!(fs::read(root.join("a.md")).unwrap(), content);
}

#[test]
fn invalid_encoding_aborts_entire_batch_even_when_encoding_rule_disabled() {
    for bytes in [&[0xff, 0xfe, 0xff][..], &[b'a', 0xff][..], &[0, 0xff][..]] {
        let dir = tempfile::tempdir().unwrap();
        let original = b"#  Title  \r\n";
        fs::write(dir.path().join("a.md"), original).unwrap();
        fs::write(dir.path().join("b.md"), bytes).unwrap();
        let output = run(
            dir.path(),
            &[
                "fmt",
                "--preflight",
                "--disable",
                "MD094",
                "--output-format",
                "json",
                "a.md",
                "b.md",
            ],
        );
        assert_eq!(output.status.code(), Some(2), "{output:?}");
        let diagnostics: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert!(diagnostics[0]["message"].as_str().unwrap().contains("UTF-8"));
        assert_unchanged(dir.path(), original);
        assert_eq!(fs::read(dir.path().join("b.md")).unwrap(), bytes);
    }
}

#[test]
fn successful_batch_preserves_encoding_line_endings_and_is_idempotent() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("a.md"), "#  Héllo\r\n\r\nText.\r\n").unwrap();
    fs::write(dir.path().join("b.md"), "#  World\n").unwrap();
    for command in ["fmt", "check"] {
        let mut args = vec![command, "--preflight", "--output-format", "json", "a.md", "b.md"];
        if command == "check" {
            args.push("--fix");
        }
        let output = run(dir.path(), &args);
        assert!(output.status.success(), "{output:?}");
        assert_eq!(
            fs::read_to_string(dir.path().join("a.md")).unwrap(),
            "# Héllo\r\n\r\nText.\r\n"
        );
        assert_eq!(fs::read_to_string(dir.path().join("b.md")).unwrap(), "# World\n");
    }
}

#[test]
fn ordinary_fixes_refuse_readonly_outputs_but_still_format_writable_files() {
    for command in ["fmt", "check"] {
        let dir = tempfile::tempdir().unwrap();
        let writable = dir.path().join("a.md");
        let protected = dir.path().join("b.md");
        let original = "#  Title\r\n";
        let fixed = "# Title\r\n";
        fs::write(&writable, original).unwrap();
        fs::write(&protected, original).unwrap();
        let permissions = fs::metadata(&protected).unwrap().permissions();
        let mut readonly = permissions.clone();
        readonly.set_readonly(true);
        fs::set_permissions(&protected, readonly.clone()).unwrap();

        let mut args = vec![command, "--isolated", "--no-cache", "a.md", "b.md"];
        if command == "check" {
            args.push("--fix");
        }
        let output = run(dir.path(), &args);
        fs::set_permissions(&protected, permissions.clone()).unwrap();
        assert_eq!(fs::read_to_string(&protected).unwrap(), original, "{command}");
        assert_eq!(output.status.code(), Some(2), "{output:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("read-only"),
            "{output:?}"
        );
        let formatted = fs::read_to_string(&writable).unwrap();
        assert_eq!(formatted, fixed);
        assert!(pulldown_cmark::Parser::new(original).eq(pulldown_cmark::Parser::new(&formatted)));

        fs::write(&protected, fixed).unwrap();
        fs::set_permissions(&protected, readonly).unwrap();
        let output = run(dir.path(), &args);
        fs::set_permissions(&protected, permissions).unwrap();
        assert!(output.status.success(), "{output:?}");
        assert_eq!(fs::read_to_string(&protected).unwrap(), fixed);
        assert_eq!(fs::read_to_string(&writable).unwrap(), fixed);
    }
}

#[cfg(unix)]
#[test]
fn write_access_is_checked_for_the_current_user() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().unwrap();
    let original = b"#  Title\n";
    let path = dir.path().join("b.md");
    fs::write(&path, original).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o466)).unwrap();
    // A privileged process can still write this file.
    if fs::OpenOptions::new().write(true).open(&path).is_ok() {
        return;
    }

    for preflight in [false, true] {
        fs::write(dir.path().join("a.md"), original).unwrap();
        let mut args = vec!["fmt", "--isolated", "--no-cache", "a.md", "b.md"];
        if preflight {
            args.push("--preflight");
        }
        let output = run(dir.path(), &args);
        assert_eq!(output.status.code(), Some(2), "{output:?}");
        assert_eq!(fs::read(&path).unwrap(), original);
        assert_unchanged(dir.path(), if preflight { original } else { b"# Title\n" });
    }
}

#[test]
fn readonly_output_is_detected_before_any_write() {
    let dir = tempfile::tempdir().unwrap();
    let original = b"#  Title\n";
    for name in ["a.md", "b.md"] {
        fs::write(dir.path().join(name), original).unwrap();
    }
    let path = dir.path().join("b.md");
    let permissions = fs::metadata(&path).unwrap().permissions();
    let mut readonly = permissions.clone();
    readonly.set_readonly(true);
    fs::set_permissions(&path, readonly).unwrap();
    let output = run(
        dir.path(),
        &["fmt", "--preflight", "--output-format", "json", "a.md", "b.md"],
    );
    fs::set_permissions(&path, permissions).unwrap();
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert_unchanged(dir.path(), original);
    assert_eq!(fs::read(path).unwrap(), original);
}

fn tool_config(root: &Path, mode: &str) {
    native_tool::install(root, mode);
    fs::write(root.join("pyproject.toml"), "").unwrap();
    fs::write(
        root.join(".rumdl.toml"),
        r#"
[code-block-tools]
enabled = true
binary-preferences = { rumdl-policy-test = "project" }
on-error = "fail"
[code-block-tools.tools.test]
command = ["rumdl-policy-test"]
stdin = true
stdout = true
[code-block-tools.languages]
python = { format = ["test"] }
"#,
    )
    .unwrap();
}

#[test]
fn formatter_failure_discards_other_files_planned_changes() {
    for mode in ["fail", "invalid-utf8"] {
        let dir = tempfile::tempdir().unwrap();
        tool_config(dir.path(), mode);
        let original = b"#  Title\n";
        fs::write(dir.path().join("a.md"), original).unwrap();
        let block = "```python\nx\n```\n";
        fs::write(dir.path().join("b.md"), block).unwrap();
        let output = run(
            dir.path(),
            &[
                "fmt",
                "--allow-code-block-tools",
                "--preflight",
                "--no-cache",
                "--output-format",
                "json",
                "a.md",
                "b.md",
            ],
        );
        assert_eq!(output.status.code(), Some(2), "{mode}: {output:?}");
        assert_unchanged(dir.path(), original);
        assert_eq!(fs::read_to_string(dir.path().join("b.md")).unwrap(), block);
    }
}

#[test]
fn external_tools_run_once_during_planning_and_are_not_rerun_to_apply() {
    let dir = tempfile::tempdir().unwrap();
    tool_config(dir.path(), "count-echo");
    fs::write(dir.path().join("a.md"), "#  Title\n\n```python\nx\n```\n").unwrap();
    let output = run(
        dir.path(),
        &["fmt", "--allow-code-block-tools", "--preflight", "--no-cache", "a.md"],
    );
    assert!(output.status.success(), "{output:?}");
    assert_eq!(fs::read_to_string(dir.path().join("calls")).unwrap(), "ran\n");
    assert!(
        fs::read_to_string(dir.path().join("a.md"))
            .unwrap()
            .starts_with("# Title\n")
    );
}

#[test]
fn edits_during_planning_are_preserved_and_stop_rumdl_writes() {
    let dir = tempfile::tempdir().unwrap();
    tool_config(dir.path(), "edit-input");
    let original = b"#  Title\n\n```python\nx\n```\n";
    fs::write(dir.path().join("a.md"), original).unwrap();
    fs::write(dir.path().join("b.md"), "#  Another\n").unwrap();
    let output = run(
        dir.path(),
        &[
            "fmt",
            "--allow-code-block-tools",
            "--preflight",
            "--no-cache",
            "--output-format",
            "json",
            "a.md",
            "b.md",
        ],
    );
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert_unchanged(dir.path(), original);
    assert_eq!(fs::read_to_string(dir.path().join("b.md")).unwrap(), "external edit\n");
}

#[test]
fn unsupported_modes_fail_before_processing() {
    for args in [
        vec!["check", "--preflight"],
        vec!["fmt", "--preflight", "--diff"],
        vec!["fmt", "--preflight", "--check"],
        vec!["fmt", "--preflight", "--stdin"],
        vec!["fmt", "--preflight", "--watch"],
        vec!["fmt", "--preflight", "-"],
    ] {
        let dir = tempfile::tempdir().unwrap();
        let original = b"#  Title\n";
        fs::write(dir.path().join("a.md"), original).unwrap();
        let output = run(dir.path(), &args);
        assert_eq!(output.status.code(), Some(2), "{args:?}: {output:?}");
        assert_unchanged(dir.path(), original);
    }
}

#[test]
fn protected_merge_conflict_aborts_other_planned_changes() {
    let dir = tempfile::tempdir().unwrap();
    let original = b"#  Title\n";
    fs::write(dir.path().join("a.md"), original).unwrap();
    let conflict = "<<<<<<< ours\n# Ours\n=======\n# Theirs\n>>>>>>> theirs\n";
    fs::write(dir.path().join("b.md"), conflict).unwrap();
    let output = run(dir.path(), &["fmt", "--preflight", "a.md", "b.md"]);
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert_unchanged(dir.path(), original);
    assert_eq!(fs::read_to_string(dir.path().join("b.md")).unwrap(), conflict);
}

#[test]
fn denied_coverage_warning_discards_changes_while_warn_policy_allows_them() {
    let dir = tempfile::tempdir().unwrap();
    tool_config(dir.path(), "echo");
    let config = dir.path().join(".rumdl.toml");
    fs::write(
        &config,
        fs::read_to_string(&config)
            .unwrap()
            .replace("enabled = true", "enabled = true\non-unknown-language-tag = \"warn\""),
    )
    .unwrap();
    let original = "#  Title\n\n```pyhton\nx\n```\n";
    fs::write(dir.path().join("a.md"), original).unwrap();
    let output = run(
        dir.path(),
        &[
            "fmt",
            "--allow-code-block-tools",
            "--preflight",
            "--deny-config-warnings",
            "a.md",
        ],
    );
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert_unchanged(dir.path(), original.as_bytes());
    let output = run(dir.path(), &["fmt", "--allow-code-block-tools", "--preflight", "a.md"]);
    assert!(output.status.success(), "{output:?}");
    assert!(
        fs::read_to_string(dir.path().join("a.md"))
            .unwrap()
            .starts_with("# Title\n")
    );
}

#[cfg(unix)]
#[test]
fn preflight_preserves_symlinks_and_permissions() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("target.md");
    fs::write(&path, "#  Title\n").unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();
    symlink(&path, dir.path().join("link.md")).unwrap();
    let output = run(dir.path(), &["fmt", "--preflight", "link.md"]);
    assert!(output.status.success(), "{output:?}");
    assert!(
        fs::symlink_metadata(dir.path().join("link.md"))
            .unwrap()
            .file_type()
            .is_symlink()
    );
    assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o640);
    assert_eq!(fs::read_to_string(path).unwrap(), "# Title\n");
}

#[test]
fn combined_cli_pipeline_preserves_rendered_content_across_flavors_and_endings() {
    fn render(source: &str, flavor: &str) -> String {
        if flavor == "mdx" {
            // MDX reads four-space indentation as paragraph or list content.
            // Compare its tree independently of positions and fence language.
            fn normalize(node: &mut markdown::mdast::Node) {
                node.position_set(None);
                if let markdown::mdast::Node::Code(code) = node
                    && matches!(code.lang.as_deref(), Some("text" | "plaintext"))
                {
                    code.lang = None;
                }
                if let Some(children) = node.children_mut() {
                    for child in children {
                        normalize(child);
                    }
                }
            }
            let mut root = markdown::to_mdast(source, &markdown::ParseOptions::mdx()).unwrap();
            normalize(&mut root);
            return format!("{root:?}");
        }
        let mut html = String::new();
        pulldown_cmark::html::push_html(&mut html, pulldown_cmark::Parser::new(source));
        html
    }
    let source = "# Visible\n\n## Another\n\nTitle ###\n---\n\n- Alpha with [a link](https://example.com).\n- Beta with <span>HTML</span> and *literal space *.\n\n> Quote with **strong** text.\n\n```text\n- literal code\n> still code\n```\n\n    indented code\n    - literal list marker\n";
    for flavor in [
        "standard",
        "gfm",
        "mkdocs",
        "mdx",
        "pandoc",
        "quarto",
        "obsidian",
        "kramdown",
        "azure_devops",
        "myst",
        "hugo",
        "mdg",
    ] {
        for ending in ["\n", "\r\n", "mixed"] {
            let input = if ending == "mixed" {
                source
                    .split_inclusive('\n')
                    .enumerate()
                    .map(|(i, line)| {
                        if i % 2 == 0 {
                            line.replace('\n', "\r\n")
                        } else {
                            line.into()
                        }
                    })
                    .collect::<String>()
            } else {
                source.replace('\n', ending)
            };
            let dir = tempfile::tempdir().unwrap();
            fs::write(dir.path().join("a.md"), &input).unwrap();
            let output = run(dir.path(), &["fmt", "--preflight", "--flavor", flavor, "a.md"]);
            assert!(output.status.success(), "{flavor}/{ending}: {output:?}");
            let once = fs::read_to_string(dir.path().join("a.md")).unwrap();
            // MD046's documented conversion may add an explicit fence language.
            assert_eq!(
                render(&once, flavor)
                    .replace(" class=\"language-text\"", "")
                    .replace(" class=\"language-plaintext\"", ""),
                render(&input, flavor).replace(" class=\"language-text\"", ""),
                "{flavor}/{ending}: {once}"
            );
            let output = run(dir.path(), &["fmt", "--preflight", "--flavor", flavor, "a.md"]);
            assert!(output.status.success(), "{flavor}/{ending}: {output:?}");
            assert_eq!(
                fs::read_to_string(dir.path().join("a.md")).unwrap(),
                once,
                "{flavor}/{ending}"
            );
        }
    }
}

#[test]
fn aborted_preflight_reports_original_findings_and_never_claims_unchecked_files_passed() {
    let dir = tempfile::tempdir().unwrap();
    let original = "#  Title\n";
    fs::write(dir.path().join("a.md"), original).unwrap();
    fs::write(dir.path().join("b.md"), [0xff]).unwrap();
    let output = run(
        dir.path(),
        &["fmt", "--preflight", "--output-format", "junit", "a.md", "b.md"],
    );
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    let junit = String::from_utf8(output.stdout).unwrap();
    assert!(!junit.contains("a.md"), "file was not linted: {junit}");
    assert!(
        junit.contains("b.md") && junit.contains("type=\"preflight\""),
        "{junit}"
    );
    fs::write(dir.path().join("b.md"), original).unwrap();
    let path = dir.path().join("b.md");
    let permissions = fs::metadata(&path).unwrap().permissions();
    let mut readonly = permissions.clone();
    readonly.set_readonly(true);
    fs::set_permissions(&path, readonly).unwrap();
    let output = run(
        dir.path(),
        &["fmt", "--preflight", "--output-format", "json", "a.md", "b.md"],
    );
    fs::set_permissions(path, permissions).unwrap();
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    let diagnostics: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        diagnostics
            .as_array()
            .unwrap()
            .iter()
            .filter(|d| d["rule"] == "MD018" || d["rule"] == "MD019")
            .count(),
        2,
        "{diagnostics}"
    );
    assert_unchanged(dir.path(), original.as_bytes());
}

#[test]
fn denied_static_tool_configuration_discards_preflight_changes() {
    let dir = tempfile::tempdir().unwrap();
    tool_config(dir.path(), "echo");
    let config = dir.path().join(".rumdl.toml");
    fs::write(
        &config,
        fs::read_to_string(&config)
            .unwrap()
            .replace("format = [\"test\"]", "format = [\"unknown-id\"]"),
    )
    .unwrap();
    let original = b"#  Title\n";
    fs::write(dir.path().join("a.md"), original).unwrap();
    let output = run(
        dir.path(),
        &[
            "fmt",
            "--allow-code-block-tools",
            "--preflight",
            "--deny-config-warnings",
            "--enable",
            "MD019",
            "--output-format",
            "json",
            "a.md",
        ],
    );
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("Unknown tool"));
    assert_unchanged(dir.path(), original);
}

#[test]
fn cross_file_findings_follow_only_successful_writes() {
    for preflight in [false, true] {
        for readonly in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let source = dir.path().join("a.md");
            let target = dir.path().join("b.md");
            let original = "# Source\n[Jump](b.md#target)\n";
            let fixed = "# Source\n\n[Jump](b.md#target)\n";
            fs::write(&source, original).unwrap();
            fs::write(&target, "\u{feff}#Target\r\n").unwrap();
            let permissions = fs::metadata(&target).unwrap().permissions();
            if readonly {
                let mut protected = permissions.clone();
                protected.set_readonly(true);
                fs::set_permissions(&target, protected).unwrap();
            }

            let mut args = vec![
                "check",
                "--fix",
                "--isolated",
                "--no-cache",
                "--enable",
                "MD018,MD022,MD051",
                "--output-format",
                "json",
                "a.md",
                "b.md",
            ];
            if preflight {
                args.push("--preflight");
            }
            let output = run(dir.path(), &args);
            if readonly {
                fs::set_permissions(&target, permissions).unwrap();
            }

            let discarded = preflight && readonly;
            assert_eq!(
                fs::read_to_string(source).unwrap(),
                if discarded { original } else { fixed }
            );
            assert_eq!(
                fs::read_to_string(target).unwrap(),
                if readonly {
                    "\u{feff}#Target\r\n"
                } else {
                    "\u{feff}# Target\r\n"
                }
            );
            let findings: Vec<serde_json::Value> = serde_json::from_slice(&output.stdout).unwrap();
            if readonly {
                assert_eq!(output.status.code(), Some(2), "{output:?}");
                let links: Vec<_> = findings.iter().filter(|w| w["rule"] == "MD051").collect();
                assert_eq!(links.len(), 1, "{findings:?}");
                assert_eq!(links[0]["line"], if discarded { 2 } else { 3 });
            } else {
                assert!(output.status.success(), "{output:?}");
                assert!(findings.is_empty(), "{findings:?}");
            }
        }
    }
}

#[test]
fn cross_file_positions_include_external_formatter_edits() {
    for heading in ["# Source", "#Source"] {
        let dir = tempfile::tempdir().unwrap();
        tool_config(dir.path(), "fmt");
        let source = dir.path().join("a.md");
        fs::write(
            &source,
            format!("{heading}\n\n```python\nx\ny\n```\n\n[Jump](b.md#missing)\n"),
        )
        .unwrap();
        fs::write(dir.path().join("b.md"), "# Target\n").unwrap();
        let output = run(
            dir.path(),
            &[
                "check",
                "--allow-code-block-tools",
                "--fix",
                "--no-cache",
                "--enable",
                "MD018,MD051",
                "--output-format",
                "json",
                "a.md",
                "b.md",
            ],
        );
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        assert_eq!(
            fs::read_to_string(source).unwrap(),
            "# Source\n\n```python\nincorrect output\n```\n\n[Jump](b.md#missing)\n"
        );
        let findings: Vec<serde_json::Value> = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(findings.len(), 1, "{findings:?}");
        assert_eq!(findings[0]["rule"], "MD051");
        assert_eq!(findings[0]["line"], 7);
    }
}
