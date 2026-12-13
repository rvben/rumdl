//! `ignore-patterns` option of MD057: a link destination matching a pattern is
//! not validated, any other missing link is still reported, and a pattern that
//! is not a regex is reported instead of dropped silently.

use std::fs;
use std::path::Path;
use std::process::Command;

fn run(dir: &Path) -> (bool, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
        .current_dir(dir)
        .env("RUMDL_CACHE_DIR", dir.join(".rumdl_cache"))
        .args(["check", "--no-cache", "a.md", "--enable", "MD057"])
        .output()
        .expect("failed to execute rumdl");
    let mut combined = String::from_utf8_lossy(&output.stdout).to_string();
    combined.push_str(&String::from_utf8_lossy(&output.stderr));
    (output.status.success(), combined)
}

fn workspace(config: &str, body: &str) -> tempfile::TempDir {
    let temp = tempfile::tempdir().unwrap();
    fs::write(temp.path().join(".rumdl.toml"), config).unwrap();
    fs::write(temp.path().join("a.md"), body).unwrap();
    temp
}

const DOC: &str =
    "# T\n\n[Posts]($site:posts/index.html)\n\n[Next]($ref:2024-01-20-second-post.md)\n\n[Gone](missing.md)\n";

#[test]
fn links_are_reported_without_the_option() {
    let temp = workspace("", DOC);
    let (ok, out) = run(temp.path());
    assert!(!ok, "{out}");
    assert!(out.contains("$site:posts/index.html"), "{out}");
    assert!(out.contains("$ref:2024-01-20-second-post.md"), "{out}");
    assert!(out.contains("missing.md"), "{out}");
}

#[test]
fn matching_destinations_are_skipped_and_others_still_reported() {
    let temp = workspace("[MD057]\nignore-patterns = ['^\\$(site|ref):']\n", DOC);
    let (ok, out) = run(temp.path());
    assert!(!ok, "the non-matching link must still fail the run:\n{out}");
    assert!(!out.contains("$site:"), "{out}");
    assert!(!out.contains("$ref:"), "{out}");
    assert!(
        out.contains("a.md:7:8: [MD057] Relative link 'missing.md' does not exist"),
        "{out}"
    );
}

#[test]
fn the_option_is_known_to_the_config_validator() {
    let temp = workspace("[MD057]\nignore-patterns = ['^x']\n", "# T\n");
    let (ok, out) = run(temp.path());
    assert!(ok, "{out}");
    assert!(!out.contains("Unknown option"), "{out}");
}

#[test]
fn an_invalid_pattern_is_reported_and_hides_nothing() {
    let temp = workspace("[MD057]\nignore-patterns = ['[', '^\\$site:']\n", DOC);
    let (ok, out) = run(temp.path());
    assert!(!ok, "{out}");
    assert!(out.contains("Invalid ignore-patterns for MD057"), "{out}");
    assert!(out.contains("config warning"), "reported at default verbosity:\n{out}");
    assert!(!out.contains("$site:posts"), "the valid pattern still applies:\n{out}");
    assert!(out.contains("$ref:2024-01-20-second-post.md"), "{out}");
}

#[test]
fn an_invalid_pattern_fails_the_run_under_deny_config_warnings() {
    // The document has no broken link, so only the config warning can fail it.
    let temp = workspace("[MD057]\nignore-patterns = ['[']\n", "# T\n");
    let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
        .current_dir(temp.path())
        .args([
            "check",
            "--no-cache",
            "--deny-config-warnings",
            "a.md",
            "--enable",
            "MD057",
        ])
        .output()
        .expect("failed to execute rumdl");
    assert!(!output.status.success(), "{output:?}");
}

#[test]
fn a_valid_pattern_passes_under_deny_config_warnings() {
    let temp = workspace("[MD057]\nignore-patterns = ['^x']\n", "# T\n");
    let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
        .current_dir(temp.path())
        .args([
            "check",
            "--no-cache",
            "--deny-config-warnings",
            "a.md",
            "--enable",
            "MD057",
        ])
        .output()
        .expect("failed to execute rumdl");
    assert!(output.status.success(), "{output:?}");
}

#[test]
fn an_invalid_pattern_from_an_extends_target_is_not_quoted() {
    const SECRET: &str = "hunter2secret";
    let temp = tempfile::tempdir().unwrap();
    fs::create_dir(temp.path().join("shared")).unwrap();
    fs::write(
        temp.path().join("shared/base.toml"),
        format!("[MD057]\nignore-patterns = ['[{SECRET}']\n"),
    )
    .unwrap();
    fs::write(temp.path().join(".rumdl.toml"), "extends = 'shared/base.toml'\n").unwrap();
    fs::write(temp.path().join("a.md"), "# T\n").unwrap();

    let (_, out) = run(temp.path());
    assert!(out.contains("Invalid ignore-patterns for MD057"), "{out}");
    assert!(!out.contains(SECRET), "{out}");

    // Positive control: the same file named directly is quoted.
    fs::write(
        temp.path().join(".rumdl.toml"),
        format!("[MD057]\nignore-patterns = ['[{SECRET}']\n"),
    )
    .unwrap();
    let (_, out) = run(temp.path());
    assert!(out.contains(SECRET), "{out}");
}
