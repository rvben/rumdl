//! End-to-end tests for MD044's opt-in `joined-variants` option, loaded from a
//! config file and applied through `rumdl check --fix`.

use std::fs;
use std::process::Command;
use tempfile::tempdir;

fn run(config: &str, content: &str, fix: bool) -> (String, String) {
    let dir = tempdir().unwrap();
    let config_path = dir.path().join("rumdl.toml");
    let doc = dir.path().join("doc.md");
    fs::write(&config_path, config).unwrap();
    fs::write(&doc, content).unwrap();

    let mut command = Command::new(env!("CARGO_BIN_EXE_rumdl"));
    command.current_dir(dir.path()).args([
        "check",
        "--no-cache",
        "--enable",
        "MD044",
        "--config",
        config_path.to_str().unwrap(),
    ]);
    if fix {
        command.arg("--fix");
    }
    let output = command.arg("doc.md").output().unwrap();

    (
        String::from_utf8_lossy(&output.stdout).into_owned(),
        fs::read_to_string(&doc).unwrap(),
    )
}

const DOC: &str = "Open the workspace in VSCode.\n\nThe stylesheet is built with TailwindCSS.\n\nInstall the `tailwindcss` package.\n";

#[test]
fn joined_variants_true_reports_and_fixes_joined_spellings() {
    let config = "[MD044]\nnames = [\"VS Code\", \"Tailwind CSS\"]\ncode-blocks = false\njoined-variants = true\n";
    let (stdout, _) = run(config, DOC, false);
    assert!(stdout.contains("MD044"), "expected MD044 warnings, got:\n{stdout}");
    assert!(stdout.contains("VSCode") && stdout.contains("TailwindCSS"));

    let (_, fixed) = run(config, DOC, true);
    assert_eq!(
        fixed,
        "Open the workspace in VS Code.\n\nThe stylesheet is built with Tailwind CSS.\n\nInstall the `tailwindcss` package.\n"
    );

    let (second_pass, unchanged) = run(config, &fixed, true);
    assert!(!second_pass.contains("MD044"), "fix is not idempotent:\n{second_pass}");
    assert_eq!(unchanged, fixed);
}

#[test]
fn joined_variants_default_off_keeps_existing_results() {
    let config = "[MD044]\nnames = [\"VS Code\", \"Tailwind CSS\"]\ncode-blocks = false\n";
    let (stdout, _) = run(config, DOC, false);
    assert!(!stdout.contains("MD044"), "unexpected MD044 warnings, got:\n{stdout}");
    let (_, result) = run(config, DOC, true);
    assert_eq!(result, DOC);
}

#[test]
fn joined_variants_accept_explicitly_listed_spelling_and_skip_code_span() {
    let config = "[MD044]\nnames = [\"Tailwind CSS\", \"tailwindcss\"]\njoined-variants = true\n";
    let content = "Use tailwindcss and `tailwindcss` with Tailwind CSS.\n";
    let (stdout, _) = run(config, content, false);
    assert!(!stdout.contains("MD044"), "unexpected MD044 warnings, got:\n{stdout}");
    let (_, result) = run(config, content, true);
    assert_eq!(result, content);
}
