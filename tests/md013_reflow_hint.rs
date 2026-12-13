use assert_cmd::Command;
use std::{fs, path::Path};

const PROSE: &str = "This is a very long line with waaaaaay too many characters. It reaches more than 80 characters.\n";
const HINT: &str = "--config 'MD013.reflow=true'";

fn command(dir: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_rumdl"));
    cmd.current_dir(dir).env_remove("RUMDL_OUTPUT_FORMAT");
    cmd
}

#[test]
fn surviving_paragraphs_get_one_hint_per_run_and_the_suggested_override_wraps_them() {
    let dir = tempfile::tempdir().unwrap();
    for file in ["a.md", "b.md"] {
        fs::write(dir.path().join(file), PROSE).unwrap();
    }
    for (mode, code) in [(&["fmt"][..], 0), (&["check", "--fix"][..], 1)] {
        for _ in 0..2 {
            let result = command(dir.path())
                .args(mode)
                .args(["--isolated", "--enable", "MD013", "."])
                .assert()
                .code(code);
            let output = String::from_utf8_lossy(&result.get_output().stdout);
            assert_eq!(output.matches(HINT).count(), 1, "{output}");
            assert_eq!(fs::read_to_string(dir.path().join("a.md")).unwrap(), PROSE);
        }
    }
    let result = command(dir.path())
        .args([
            "check",
            "--fix",
            "--isolated",
            "--enable",
            "MD013",
            "--config",
            "MD013.reflow=true",
            ".",
        ])
        .assert()
        .success();
    assert!(!String::from_utf8_lossy(&result.get_output().stdout).contains(HINT));
    for file in ["a.md", "b.md"] {
        assert_eq!(
            fs::read_to_string(dir.path().join(file)).unwrap(),
            PROSE.replace("than 80", "than\n80")
        );
    }
}

#[test]
fn an_unresolved_warning_alone_does_not_warrant_the_hint() {
    let dir = tempfile::tempdir().unwrap();
    let url = format!("See https://example.org/{} for details.\n", "a".repeat(90));
    let fenced = format!("```text\n{PROSE}```\n");
    let inline_off = format!("<!-- rumdl-configure-file {{\"MD013\": {{\"reflow\": false}}}} -->\n\n{PROSE}");
    for (content, extra) in [
        (url.as_str(), vec!["-c", "MD013.strict=true"]),
        (fenced.as_str(), vec![]),
        (
            "export default value instanceof VeryLongClassNameForDomainObjects instanceof AnotherClassNameForDomainObjects\n",
            vec!["--flavor", "mdx", "-c", "MD013.strict=true"],
        ),
        (PROSE, vec!["--unfixable", "MD013"]),
        (PROSE, vec!["--fixable", "MD009"]),
        (PROSE, vec!["-c", "MD013.reflow=false"]),
        (&inline_off, vec![]),
    ] {
        let path = dir.path().join("doc.md");
        fs::write(&path, content).unwrap();
        let result = command(dir.path())
            .args(["check", "--fix", "--isolated", "--no-cache", "--enable", "MD013"])
            .args(extra)
            .arg(&path)
            .assert()
            .code(1);
        let output = String::from_utf8_lossy(&result.get_output().stdout);
        assert!(output.contains("[MD013]") && !output.contains(HINT), "{output}");
        assert_eq!(fs::read_to_string(path).unwrap(), content);
    }
    fs::write(dir.path().join(".rumdl.toml"), "[MD013]\nreflow = false\n").unwrap();
    fs::write(dir.path().join("doc.md"), PROSE).unwrap();
    let result = command(dir.path())
        .args(["fmt", "--config", ".rumdl.toml", "--enable", "MD013", "doc.md"])
        .assert()
        .success();
    assert!(!String::from_utf8_lossy(&result.get_output().stdout).contains(HINT));
}

#[test]
fn hint_follows_the_diagnostic_stream_and_output_mode() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("doc.md"), PROSE).unwrap();
    for mode in [vec!["fmt"], vec!["check", "--fix"]] {
        let code = if mode[0] == "fmt" { 0 } else { 1 };
        let result = command(dir.path())
            .args(&mode)
            .args(["--isolated", "--no-cache", "--enable", "MD013", "-"])
            .write_stdin(PROSE)
            .assert()
            .code(code);
        let output = result.get_output();
        assert_eq!(output.stdout, PROSE.as_bytes());
        assert_eq!(String::from_utf8_lossy(&output.stderr).matches(HINT).count(), 1);
    }
    for (mode, code) in [
        (vec!["fmt", "--silent"], 0),
        (vec!["fmt", "--diff"], 0),
        (vec!["fmt", "--check"], 0),
        (vec!["check"], 1),
        (vec!["check", "--fix", "--quiet"], 1),
        (vec!["fmt", "--output-format", "json"], 0),
    ] {
        let result = command(dir.path())
            .args(&mode)
            .args(["--no-cache", "--isolated", "--enable", "MD013", "doc.md"])
            .assert()
            .code(code);
        let output = result.get_output();
        for stream in [&output.stdout, &output.stderr] {
            assert!(!String::from_utf8_lossy(stream).contains(HINT), "{mode:?}: {output:?}");
        }
        if mode.contains(&"json") {
            assert!(
                serde_json::from_slice::<serde_json::Value>(&output.stdout)
                    .unwrap()
                    .is_array()
            );
        }
    }
}

#[test]
fn line_length_lookup_describes_conditional_wrapping() {
    let dir = tempfile::tempdir().unwrap();
    let result = command(dir.path())
        .args(["rule", "line-length", "--output-format", "json"])
        .assert()
        .success();
    let rule: serde_json::Value = serde_json::from_slice(&result.get_output().stdout).unwrap();
    assert_eq!(rule["fix_availability"], "Sometimes");
    assert!(rule["fix"].as_str().unwrap().contains("reflow = true"));
}

#[test]
fn hint_uses_the_committed_preflight_result() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("doc.md");
    let run = || {
        command(dir.path())
            .args([
                "fmt",
                "--isolated",
                "--no-cache",
                "--preflight",
                "--deny-config-warnings",
                "--enable",
                "MD013",
                "doc.md",
            ])
            .assert()
    };

    let invalid = format!("<!-- rumdl-disable MD999 -->\n\n{PROSE}");
    fs::write(&path, &invalid).unwrap();
    let result = run().code(2);
    assert!(!String::from_utf8_lossy(&result.get_output().stdout).contains(HINT));
    assert_eq!(fs::read_to_string(&path).unwrap(), invalid);

    fs::write(&path, PROSE).unwrap();
    let result = run().success();
    assert_eq!(
        String::from_utf8_lossy(&result.get_output().stdout)
            .matches(HINT)
            .count(),
        1
    );
}

#[test]
fn other_fixes_can_clear_the_last_overlong_line() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("doc.md");
    let clean = "This paragraph fits within the default limit after its trailing spaces are gone.";
    assert_eq!(clean.len(), 80);
    fs::write(&path, format!("{clean}     \n")).unwrap();
    let result = command(dir.path())
        .args([
            "check",
            "--fix",
            "--isolated",
            "--no-cache",
            "--enable",
            "MD009,MD013",
            "doc.md",
        ])
        .assert()
        .success();
    assert!(!String::from_utf8_lossy(&result.get_output().stdout).contains(HINT));
    assert_eq!(fs::read_to_string(path).unwrap(), format!("{clean}\n"));
}

#[test]
fn the_suggested_override_preserves_the_projects_config_and_wrap_width() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("pyproject.toml"),
        "[tool.rumdl.MD013]\nline-length = 40\n",
    )
    .unwrap();
    let path = dir.path().join("doc.md");
    fs::write(
        &path,
        "This paragraph fits in eighty columns but exceeds the project limit.\n",
    )
    .unwrap();
    let run = |extra: &[&str]| {
        command(dir.path())
            .args(["fmt", "--no-cache", "--enable", "MD013"])
            .args(extra)
            .arg("doc.md")
            .assert()
            .success()
    };
    let result = run(&[]);
    let stdout = String::from_utf8_lossy(&result.get_output().stdout);
    assert!(stdout.contains(HINT) && !stdout.contains(".rumdl.toml"), "{stdout}");
    run(&["--config", "MD013.reflow=true"]);
    let wrapped = fs::read_to_string(path).unwrap();
    assert_eq!(wrapped.lines().count(), 2);
    assert!(wrapped.lines().all(|line| line.len() <= 40));
}

#[test]
fn the_hint_does_not_run_md013_again() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("doc.md"), format!("# Sample\n\n{PROSE}")).unwrap();
    let run = |extra: &[&str]| {
        command(dir.path())
            .env("RUMDL_PROFILE_RULES", "1")
            .args(["fmt", "--isolated", "--no-cache", "--enable", "MD013"])
            .args(extra)
            .arg("doc.md")
            .assert()
            .success()
    };
    let shown = run(&[]);
    let hidden = run(&["--quiet"]);
    assert!(String::from_utf8_lossy(&shown.get_output().stdout).contains(HINT));
    assert!(!String::from_utf8_lossy(&hidden.get_output().stdout).contains(HINT));
    for marker in ["[RULE] MD013 ", "[FIX]  parse "] {
        let count = |stderr: &[u8]| String::from_utf8_lossy(stderr).matches(marker).count();
        let baseline = count(&hidden.get_output().stderr);
        assert!(baseline > 0, "the profiler must observe {marker}");
        assert_eq!(count(&shown.get_output().stderr), baseline, "{marker}");
    }
}

#[test]
fn advice_uses_the_surviving_paragraphs_source_position() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("doc.md");
    let run = |args: &[&str]| {
        command(dir.path())
            .args(["fmt", "--isolated", "--no-cache", "--enable", "MD013"])
            .args(args)
            .arg("doc.md")
            .assert()
            .success()
    };
    let protected = format!("# {PROSE}\n```text\n{PROSE}```\n\n> {PROSE}\n");
    for (doc, expected) in [
        (protected.clone(), false),
        (format!("{protected}{PROSE}"), true),
        (
            format!("# Sample\n\n<details>\n<summary>More</summary>\n\n{PROSE}\n</details>\n"),
            true,
        ),
        (
            format!("# Example\r\n\r\nÉén korte regel.\r\n{}", PROSE.replace('\n', "\r\n")),
            true,
        ),
        (format!("+++\ntitle = 'Sample'\n+++\n# Sample\n\n{PROSE}"), true),
        (format!("<!-- rumdl-disable-next-line MD009 -->\n{PROSE}"), false),
        (format!("$$\n\n{PROSE}\n$$\n"), false),
        (format!("{}\n{}\n", PROSE.trim_end(), "=".repeat(10)), false),
    ] {
        fs::write(&path, &doc).unwrap();
        let actual = run(&[]);
        let stdout = String::from_utf8_lossy(&actual.get_output().stdout);
        assert!(stdout.contains("[MD013]"), "{doc}: {stdout}");
        assert_eq!(stdout.contains(HINT), expected, "{doc}: {stdout}");
        assert_eq!(fs::read_to_string(&path).unwrap(), doc);
        if expected {
            let fixed = run(&["-c", "MD013.reflow=true"]);
            assert!(String::from_utf8_lossy(&fixed.get_output().stdout).contains("[fixed]"));
            let checked = command(dir.path())
                .args([
                    "check",
                    "--isolated",
                    "--no-cache",
                    "--enable",
                    "MD013",
                    "--output-format",
                    "json",
                    "doc.md",
                ])
                .output()
                .unwrap();
            assert!(matches!(checked.status.code(), Some(0 | 1)), "{checked:?}");
            let remaining: Vec<serde_json::Value> = serde_json::from_slice(&checked.stdout).unwrap();
            let reported = stdout
                .lines()
                .filter(|line| line.contains("[MD013] Line length"))
                .count();
            assert!(remaining.len() < reported, "{doc}: {remaining:?}");
        }
    }
}
