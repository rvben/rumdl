//! Table fixes keep a table inside the list item it was written in.
//!
//! Python-Markdown reads a table as part of an item only from four columns, so
//! moving its rows to the item's content column takes the table out of the list.

use std::fs;
use std::process::Command;

fn fmt(content: &str, flavor: &str, rule: &str) -> String {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("doc.md");
    fs::write(&file, content).unwrap();
    let config = dir.path().join("rumdl.toml");
    let mut settings = format!("[global]\nenable = [\"{rule}\"]\nflavor = \"{flavor}\"\n");
    if rule == "MD060" {
        settings.push_str("\n[MD060]\nenabled = true\nstyle = \"aligned\"\n");
    }
    fs::write(&config, settings).unwrap();
    let run = || {
        let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
            .args(["fmt", "--no-cache", "--config", "rumdl.toml", "doc.md"])
            .current_dir(dir.path())
            .output()
            .unwrap();
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        fs::read_to_string(&file).unwrap()
    };
    let first = run();
    assert_eq!(run(), first, "a second run changes nothing");
    first
}

#[test]
fn md060_aligns_a_mkdocs_list_table_at_its_own_indentation() {
    for item in ["1. Item:", "- Item:"] {
        let before = format!("# T\n\n{item}\n\n    | a | b |\n    |---|---|\n    | long | c |\n");
        let after = format!("# T\n\n{item}\n\n    | a    | b   |\n    | ---- | --- |\n    | long | c   |\n");
        assert_eq!(fmt(&before, "mkdocs", "MD060"), after);
    }
}

#[test]
fn md060_keeps_a_quoted_and_a_nested_mkdocs_list_table_in_place() {
    assert_eq!(
        fmt(
            "> 1. Item:\n>\n>     | a | b |\n>     |---|---|\n>     | long | c |\n",
            "mkdocs",
            "MD060"
        ),
        "> 1. Item:\n>\n>     | a    | b   |\n>     | ---- | --- |\n>     | long | c   |\n"
    );
    assert_eq!(
        fmt(
            "- A\n\n    1. B\n\n        | a | b |\n        |---|---|\n        | long | c |\n",
            "mkdocs",
            "MD060"
        ),
        "- A\n\n    1. B\n\n        | a    | b   |\n        | ---- | --- |\n        | long | c   |\n"
    );
}

#[test]
fn md060_keeps_the_rows_of_a_table_opened_on_the_marker_line() {
    assert_eq!(
        fmt("1. | a | b |\n    |---|---|\n    | long | c |\n", "mkdocs", "MD060"),
        "1. | a    | b   |\n    | ---- | --- |\n    | long | c   |\n"
    );
}

#[test]
fn md060_still_aligns_to_the_content_column_elsewhere() {
    assert_eq!(
        fmt(
            "1. Item:\n\n    | a | b |\n    |---|---|\n    | long | c |\n",
            "standard",
            "MD060"
        ),
        "1. Item:\n\n   | a    | b   |\n   | ---- | --- |\n   | long | c   |\n"
    );
}

#[test]
fn md055_keeps_the_indentation_of_the_row_it_changes() {
    for flavor in ["mkdocs", "standard"] {
        assert_eq!(
            fmt(
                "1. Item:\n\n    | a | b |\n    |---|---|\n    | c | d\n",
                flavor,
                "MD055"
            ),
            "1. Item:\n\n    | a | b |\n    |---|---|\n    | c | d |\n",
            "{flavor}"
        );
        assert_eq!(
            fmt(
                "> 1. Item:\n>\n>     | a | b |\n>     |---|---|\n>     | c | d\n",
                flavor,
                "MD055"
            ),
            "> 1. Item:\n>\n>     | a | b |\n>     |---|---|\n>     | c | d |\n",
            "{flavor}"
        );
    }
}

#[test]
fn md056_keeps_the_indentation_of_the_row_it_changes() {
    for flavor in ["mkdocs", "standard"] {
        assert_eq!(
            fmt("- Item:\n\n    | a | b |\n    |---|---|\n    | c |\n", flavor, "MD056"),
            "- Item:\n\n    | a | b |\n    |---|---|\n    | c |  |\n",
            "{flavor}"
        );
        assert_eq!(
            fmt(
                "> - Item:\n>\n>     | a | b |\n>     |---|---|\n>     | c |\n",
                flavor,
                "MD056"
            ),
            "> - Item:\n>\n>     | a | b |\n>     |---|---|\n>     | c |  |\n",
            "{flavor}"
        );
    }
}

/// A space before a row without a leading pipe would make it a code block.
#[test]
fn md056_adds_no_indentation_to_a_row_without_a_leading_pipe() {
    for flavor in ["mkdocs", "standard"] {
        assert_eq!(
            fmt(
                "- Item:\n\n    a | b | c\n    ---|---|---\n    x | y\n",
                flavor,
                "MD056"
            )
            .lines()
            .last(),
            Some("    x | y |  |"),
            "{flavor}"
        );
    }
}
