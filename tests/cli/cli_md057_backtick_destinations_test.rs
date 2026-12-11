//! MD057 reads a destination wholly wrapped in backticks, such as an ExDoc
//! auto-link (`` [text](`m:Mod#fun/1`) ``), as a documentation-tool reference
//! rather than a file, in every link form. A destination that only contains a
//! backtick is still a path and is still checked.

use pulldown_cmark::{Event, Parser, Tag};
use std::fs;
use std::path::Path;
use std::process::Command;

fn run(dir: &Path, args: &[&str]) -> (Option<i32>, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
        .current_dir(dir)
        .env("RUMDL_CACHE_DIR", dir.join(".rumdl_cache"))
        .args(args)
        .output()
        .expect("failed to execute rumdl");
    let mut combined = String::from_utf8_lossy(&output.stdout).to_string();
    combined.push_str(&String::from_utf8_lossy(&output.stderr));
    (output.status.code(), combined)
}

fn check(content: &str, rule_args: &[&str]) -> (Option<i32>, String) {
    let temp = tempfile::tempdir().unwrap();
    fs::write(temp.path().join("a.md"), content).unwrap();
    let mut args = vec!["check", "--no-cache", "--no-config", "--output-format", "text", "a.md"];
    args.extend_from_slice(rule_args);
    run(temp.path(), &args)
}

/// Every link and image destination in `content`, per pulldown-cmark.
fn destinations(content: &str) -> Vec<String> {
    Parser::new(content)
        .filter_map(|event| match event {
            Event::Start(Tag::Link { dest_url, .. } | Tag::Image { dest_url, .. }) => Some(dest_url.to_string()),
            _ => None,
        })
        .collect()
}

const EXDOC: &str = "# Title

[timeout values](`m:Enviable#fetch_env_as_timeout/1-timeout-values`)
[timeout values][timeout]

[timeout]: `m:Enviable#fetch_env_as_timeout/1-timeout-values`
";

#[test]
fn exdoc_destinations_are_links_to_the_parser() {
    let found = destinations(EXDOC);
    assert_eq!(found.len(), 2, "{found:?}");
    assert!(
        found
            .iter()
            .all(|d| d == "`m:Enviable#fetch_env_as_timeout/1-timeout-values`"),
        "{found:?}"
    );
}

#[test]
fn exdoc_destinations_pass_under_default_rules() {
    let (code, out) = check(EXDOC, &[]);
    assert_eq!(code, Some(0), "{out}");
    assert!(!out.contains("MD057"), "{out}");
}

#[test]
fn exdoc_destinations_pass_with_md057_enabled() {
    let (code, out) = check(EXDOC, &["--enable", "MD057"]);
    assert_eq!(code, Some(0), "{out}");
    assert!(!out.contains("MD057"), "{out}");
}

#[test]
fn the_reported_issue_input_has_no_md057_warning() {
    let input = "[timeout values](`m:Enviable#fetch_env_as_timeout/1-timeout-values`)\n\
                 [timeout values][timeout]\n\n\
                 timeout: `m:Enviable#fetch_env_as_timeout/1-timeout-values`\n";
    let (code, out) = check(input, &[]);
    // The input has no heading and `timeout:` is plain text, so other rules
    // report; the run must have reached them and still have no MD057 report.
    assert_eq!(code, Some(1), "{out}");
    assert!(out.contains("MD052"), "{out}");
    assert!(!out.contains("MD057"), "{out}");
}

#[test]
fn exdoc_destinations_pass_inside_containers() {
    let content = "# Title

- item [a](`m:Mod#frag`)
  - nested ![i](`m:Mod#frag`)

> quote [b](`m:Mod#frag`)

1. step [c](<`m:Mod#frag`>)
";
    assert_eq!(destinations(content).len(), 4);
    let (code, out) = check(content, &["--enable", "MD057"]);
    assert_eq!(code, Some(0), "{out}");
    assert!(!out.contains("MD057"), "{out}");
}

#[test]
fn partial_backtick_destinations_and_missing_files_are_still_reported() {
    let content = "# Title

[a](`m:Mod#frag`)
[b](`a`.md)
[c](docs/`a`)
[d](`m:Mod)
[e](missing.md)
[f][r]

[r]: `a`.md

[g](`a`.md#`b`)

[h]: `a`/`b`
";
    let (code, out) = check(content, &["--enable", "MD057"]);
    assert_eq!(code, Some(1), "{out}");
    let lines: Vec<&str> = out.lines().filter(|l| l.contains("MD057")).collect();
    let expected = [
        "a.md:4:5: [MD057] Relative link '`a`.md' does not exist",
        "a.md:5:5: [MD057] Relative link 'docs/`a`' does not exist",
        "a.md:6:5: [MD057] Relative link '`m:Mod' does not exist",
        "a.md:7:5: [MD057] Relative link 'missing.md' does not exist",
        "a.md:10:6: [MD057] Relative link '`a`.md' does not exist",
        "a.md:12:5: [MD057] Relative link '`a`.md' does not exist",
        "a.md:14:6: [MD057] Relative link '`a`/`b`' does not exist",
    ];
    assert_eq!(lines, expected, "{out}");
}
