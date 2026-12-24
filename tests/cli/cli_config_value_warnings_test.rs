//! A config file value that rumdl cannot use is dropped, and the run goes on as
//! if the setting were absent. These tests check that the run says so.

use std::fs;
use std::process::{Command, Output};
use tempfile::tempdir;

/// Runs rumdl on `doc.md` beside the given config file. `RUST_LOG` is removed, so
/// only what every user sees counts.
fn run(command: &str, extra: &[&str], config_name: &str, config: &str, doc: &str) -> (Output, String) {
    let dir = tempdir().unwrap();
    fs::write(dir.path().join(config_name), config).unwrap();
    fs::write(dir.path().join("doc.md"), doc).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
        .current_dir(dir.path())
        .env_remove("RUST_LOG")
        .args([command, "--no-cache"])
        .args(extra)
        .arg("doc.md")
        .output()
        .unwrap();
    let doc = fs::read_to_string(dir.path().join("doc.md")).unwrap();
    (output, doc)
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// `fmt` writes the MD035 style into the document, so text that is no divider must
/// never get that far.
#[test]
fn md035_writes_only_a_divider_into_the_document() {
    let doc = "# Title\n\nOne\n\n---\n\nTwo\n\n---\n\nThree\n";
    for style in ["bogus", "dash", "--", "---- ------"] {
        let (output, after) = run(
            "fmt",
            &[],
            ".rumdl.toml",
            &format!("[MD035]\nstyle = \"{style}\"\n"),
            doc,
        );
        let stderr = stderr(&output);
        assert_eq!(after, doc, "{style}");
        assert!(
            stderr.contains("Invalid configuration for rule MD035") && stderr.contains(style),
            "{stderr}"
        );
    }

    let (output, after) = run("fmt", &[], ".rumdl.toml", "[MD035]\nstyle = \"*****\"\n", doc);
    assert_eq!(after, doc.replace("---", "*****"));
    assert_eq!(stderr(&output), "");
}
