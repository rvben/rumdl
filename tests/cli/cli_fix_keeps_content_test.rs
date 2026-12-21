//! `rumdl fmt` must not change what a document says: a heading keeps a `#` that
//! is part of its text.

use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
use std::fs;
use std::process::Command;
use tempfile::tempdir;

fn fmt(content: &str, args: &[&str]) -> String {
    let dir = tempdir().unwrap();
    let path = dir.path().join("doc.md");
    fs::write(&path, content).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
        .args(["fmt", "--isolated", "--no-cache"])
        .args(args)
        .arg(&path)
        .output()
        .expect("run rumdl fmt");
    assert!(output.status.success(), "{output:?}");
    fs::read_to_string(&path).unwrap()
}

/// Format, and check that formatting the result again changes nothing.
fn stable(content: &str, args: &[&str]) -> String {
    let once = fmt(content, args);
    assert_eq!(fmt(&once, args), once, "not idempotent for {content:?}");
    once
}

/// The rendered text of each heading.
fn headings(content: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut inside = false;
    for event in Parser::new_ext(content, Options::empty()) {
        match event {
            Event::Start(Tag::Heading { .. }) => {
                inside = true;
                found.push(String::new());
            }
            Event::End(TagEnd::Heading(_)) => inside = false,
            Event::Text(text) | Event::Code(text) if inside => found.last_mut().unwrap().push_str(&text),
            _ => {}
        }
    }
    found
}

fn warnings(content: &str, rule: &str) -> usize {
    let dir = tempdir().unwrap();
    let path = dir.path().join("doc.md");
    fs::write(&path, content).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
        .args(["check", "--isolated", "--no-cache", "--enable", rule])
        .arg(&path)
        .output()
        .expect("run rumdl check");
    String::from_utf8_lossy(&output.stdout)
        .matches(&format!("[{rule}]"))
        .count()
}

#[test]
fn a_trailing_hash_in_heading_text_is_kept() {
    for heading in [
        "## C#",
        "# C#",
        "# Learn F#",
        "# ASP.NET/C#",
        "## Learn C#",
        "### C++ and C#",
        "## Issue#",
        "### C##",
        "## [C#](u) and C#",
        "## `x` C#",
        "### <a id=\"csharp\"></a>C#",
        "## C# {#csharp}",
    ] {
        let source = format!("{heading}\n");
        assert_eq!(warnings(&source, "MD020"), 0, "{heading}");
        let result = stable(&source, &["--enable", "MD020"]);
        assert_eq!(result, source, "{heading}");
        assert_eq!(headings(&result), headings(&source), "{heading}");
    }
    for source in ["> ## C#\n", "- x\n\n  ## C#\n"] {
        assert_eq!(stable(source, &["--enable", "MD020"]), source);
    }
}

#[test]
fn a_heading_missing_its_opening_space_keeps_a_trailing_hash() {
    for (source, expected) in [
        ("##Learn C#\n", "## Learn C#\n"),
        ("#Learn C#\n", "# Learn C#\n"),
        ("##Issue#\n", "## Issue#\n"),
    ] {
        assert_eq!(stable(source, &["--enable", "MD018,MD020"]), expected);
    }
}

#[test]
fn a_closing_sequence_without_its_space_is_still_fixed() {
    for (source, expected) in [
        ("# Heading 1#\n", "# Heading 1 #\n"),
        ("## C# language##\n", "## C# language ##\n"),
        ("### Heading 3###\n", "### Heading 3 ###\n"),
        ("##Heading 2##\n", "## Heading 2 ##\n"),
        ("## Appendix A##\n", "## Appendix A ##\n"),
        ("## Two## {#two}\n", "## Two ## {#two}\n"),
        ("> ## Quoted##\n", "> ## Quoted ##\n"),
    ] {
        assert_eq!(warnings(source, "MD020"), 1, "{source:?}");
        assert_eq!(stable(source, &["--enable", "MD020"]), expected);
    }
}
