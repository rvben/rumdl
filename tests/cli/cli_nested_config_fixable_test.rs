//! CLI rule-list flags must apply to subdirectory config groups too.

use std::fs;
use std::process::Command;
use tempfile::tempdir;

fn rumdl_bin() -> &'static str {
    env!("CARGO_BIN_EXE_rumdl")
}

#[test]
fn unfixable_flag_applies_to_subdirectory_config_groups() {
    let dir = tempdir().unwrap();
    fs::create_dir_all(dir.path().join(".git")).unwrap();
    fs::create_dir_all(dir.path().join("sub")).unwrap();
    let config = "[global]\nenable = [\"MD018\"]\n";
    let content = "##Heading without space\n";
    fs::write(dir.path().join(".rumdl.toml"), config).unwrap();
    fs::write(dir.path().join("sub/.rumdl.toml"), config).unwrap();
    fs::write(dir.path().join("doc.md"), content).unwrap();
    fs::write(dir.path().join("sub/doc.md"), content).unwrap();

    let output = Command::new(rumdl_bin())
        .current_dir(dir.path())
        .args(["check", "--no-cache", "--unfixable", "MD018", "--fix", "."])
        .output()
        .unwrap();

    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("doc.md:1:3: [MD018]"), "{stdout}");
    assert!(stdout.contains("sub/doc.md:1:3: [MD018]"), "{stdout}");

    let root = fs::read_to_string(dir.path().join("doc.md")).unwrap();
    let nested = fs::read_to_string(dir.path().join("sub/doc.md")).unwrap();
    assert_eq!(root, content, "root group must honor --unfixable");
    assert_eq!(
        nested, content,
        "subdirectory group must honor --unfixable; stdout: {stdout}"
    );
}

/// An inline `--config` override is layered onto subdirectory configs before the
/// CLI overlay, so it survives when no CLI rule-list flag is given.
#[test]
fn inline_config_override_applies_to_subdirectory_config_groups() {
    let dir = tempdir().unwrap();
    fs::create_dir_all(dir.path().join(".git")).unwrap();
    fs::create_dir_all(dir.path().join("sub")).unwrap();
    let config = "[global]\nenable = [\"MD018\"]\n";
    let content = "##Heading without space\n";
    fs::write(dir.path().join(".rumdl.toml"), config).unwrap();
    fs::write(dir.path().join("sub/.rumdl.toml"), config).unwrap();
    fs::write(dir.path().join("doc.md"), content).unwrap();
    fs::write(dir.path().join("sub/doc.md"), content).unwrap();

    let output = Command::new(rumdl_bin())
        .current_dir(dir.path())
        .args([
            "check",
            "--no-cache",
            "--config",
            "global.unfixable = [\"MD018\"]",
            "--fix",
            ".",
        ])
        .output()
        .unwrap();

    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("doc.md:1:3: [MD018]"), "{stdout}");
    assert!(stdout.contains("sub/doc.md:1:3: [MD018]"), "{stdout}");
    assert_eq!(fs::read_to_string(dir.path().join("doc.md")).unwrap(), content);
    assert_eq!(fs::read_to_string(dir.path().join("sub/doc.md")).unwrap(), content);
}
