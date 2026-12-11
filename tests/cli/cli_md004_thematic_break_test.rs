//! MD004 must not rewrite a list marker into a thematic break.
//!
//! `* - -` is a list item holding nested empty items. With its first marker
//! rewritten to a dash the line reads `- - -`, which is a thematic break, so
//! the list would be replaced by a rule. The marker is still reported.

use std::fs;
use std::process::Command;
use tempfile::tempdir;

/// Runs `rumdl fmt` with `config` on `content` and returns the result, checking
/// that a second run changes nothing.
fn fmt(config: &str, rule: &str, content: &str) -> String {
    let dir = tempdir().unwrap();
    let file = dir.path().join("doc.md");
    let config_file = dir.path().join(".rumdl.toml");
    fs::write(&file, content).unwrap();
    fs::write(&config_file, config).unwrap();
    let run = || {
        let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
            .args(["fmt", "--no-cache", "--enable", rule, "--config"])
            .arg(&config_file)
            .arg(&file)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "fmt failed for {content:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        fs::read_to_string(&file).unwrap()
    };
    let first = run();
    let second = run();
    assert_eq!(first, second, "fmt is not idempotent for {content:?}");
    first
}

const DASH: &str = "[MD004]\nstyle = \"dash\"\n";
const ASTERISK: &str = "[MD004]\nstyle = \"asterisk\"\n";

#[test]
fn md004_leaves_a_marker_whose_rewrite_would_make_a_thematic_break() {
    let cases = [
        (DASH, "* - -\n"),
        (DASH, "* - - -\n"),
        (DASH, "+ - -\n- a\n"),
        (DASH, "- a\n    * - -\n"),
        (DASH, "> * - -\n"),
        (DASH, "* -\t-  \n"),
        // A bare carriage return ends the line the break would be on.
        (DASH, "* - -\r- foo\n"),
        (ASTERISK, "- * *\n"),
        (ASTERISK, "+ * * *\n"),
    ];
    for (config, source) in cases {
        let fixed = fmt(config, "MD004", source);
        assert_eq!(fixed, source, "for {source:?}");
    }
}

#[test]
fn md004_still_reports_the_marker_it_cannot_rewrite() {
    let dir = tempdir().unwrap();
    let file = dir.path().join("doc.md");
    let config_file = dir.path().join(".rumdl.toml");
    fs::write(&file, "* - -\n").unwrap();
    fs::write(&config_file, DASH).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
        .args(["check", "--no-cache", "--enable", "MD004", "--config"])
        .arg(&config_file)
        .arg(&file)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("doc.md:1:1: [MD004]"), "got {stdout}");
}

#[test]
fn md004_still_rewrites_markers_that_stay_list_markers() {
    let cases = [
        (DASH, "* - x\n", "- - x\n"),
        (DASH, "* -\n", "- -\n"),
        (DASH, "* a\n+ b\n", "- a\n- b\n"),
        (DASH, "* * *\n\n+ a\n", "* * *\n\n- a\n"),
        (ASTERISK, "- + +\n", "* + +\n"),
        (ASTERISK, "- - x\n", "* - x\n"),
    ];
    for (config, source, expected) in cases {
        let fixed = fmt(config, "MD004", source);
        assert_eq!(fixed, expected, "for {source:?}");
    }
}
