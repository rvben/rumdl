//! CLI rule-list flags must apply to subdirectory config groups too.

use std::fs;
use std::process::Command;
use tempfile::tempdir;

fn rumdl_bin() -> &'static str {
    env!("CARGO_BIN_EXE_rumdl")
}

fn assert_heading_is_reported_in_both_groups(args: &[&str]) {
    let dir = tempdir().unwrap();
    fs::create_dir(dir.path().join(".git")).unwrap();
    fs::create_dir(dir.path().join("sub")).unwrap();
    let config = "[global]\nenable = [\"MD018\"]\n";
    let content = "##Heading without space\n";
    for path in [dir.path().to_path_buf(), dir.path().join("sub")] {
        fs::write(path.join(".rumdl.toml"), config).unwrap();
        fs::write(path.join("doc.md"), content).unwrap();
    }

    let output = Command::new(rumdl_bin())
        .current_dir(dir.path())
        .args(["check", "--no-cache", "--fix"])
        .args(args)
        .arg(".")
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let stdout = String::from_utf8_lossy(&output.stdout).replace('\\', "/");
    for path in ["doc.md", "sub/doc.md"] {
        let diagnostic = format!("{path}:1:3: [MD018]");
        assert!(stdout.lines().any(|line| line.starts_with(&diagnostic)), "{stdout}");
        assert_eq!(fs::read_to_string(dir.path().join(path)).unwrap(), content, "{path}");
    }
}

#[test]
fn unfixable_flag_applies_to_subdirectory_config_groups() {
    assert_heading_is_reported_in_both_groups(&["--unfixable", "MD018"]);
}

#[test]
fn fixable_flag_applies_to_subdirectory_config_groups() {
    assert_heading_is_reported_in_both_groups(&["--fixable", "MD019"]);
}

#[test]
fn inline_config_override_applies_to_subdirectory_config_groups() {
    assert_heading_is_reported_in_both_groups(&["--config", "global.unfixable = [\"MD018\"]"]);
}

/// A flag overrides a configured list even when the file has an invalid value.
/// Validation still reports the underlying problem once across identical groups.
#[test]
fn nested_fix_lists_follow_cli_precedence_without_hiding_warnings() {
    let dir = tempdir().unwrap();
    fs::create_dir(dir.path().join(".git")).unwrap();
    let paths = ["doc.md", "sub/doc.md", "other/doc.md"];
    for name in ["sub", "other"] {
        let sub = dir.path().join(name);
        fs::create_dir(&sub).unwrap();
        fs::write(
            sub.join(".rumdl.toml"),
            "[global]\nenable = [\"MD018\"]\nfixable = [\"MD018\", \"UNKNOWN_RULE_X\"]\n",
        )
        .unwrap();
    }
    fs::write(dir.path().join(".rumdl.toml"), "[global]\nenable = [\"MD018\"]\n").unwrap();
    for (fixable, unfixable, expected, code) in [
        ("MD019", "MD019", "##Heading\n", 1),
        ("MD018", "MD018", "##Heading\n", 1),
        ("MD018", "MD019", "## Heading\n", 0),
    ] {
        for path in paths {
            fs::write(dir.path().join(path), "##Heading\n").unwrap();
        }
        let output = Command::new(rumdl_bin())
            .current_dir(dir.path())
            .args([
                "check",
                "--no-cache",
                "--fix",
                "--config",
                "global.unfixable = [\"MD018\"]",
                "--fixable",
                fixable,
                "--unfixable",
                unfixable,
                ".",
            ])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(code), "{output:?}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(stderr.matches("Unknown rule in global.fixable").count(), 1, "{stderr}");
        for path in paths {
            assert_eq!(fs::read_to_string(dir.path().join(path)).unwrap(), expected, "{path}");
        }
    }
}
