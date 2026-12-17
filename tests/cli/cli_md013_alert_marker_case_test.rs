//! MD013 reflow keeps a callout marker line (`> [!note]`) apart from its body,
//! whatever case the type is written in and whichever type or fold marker it has.
//!
//! The oracle parses the document before and after `fmt` with pulldown-cmark
//! (GFM alerts on): the block skeleton, blockquote kinds included, must be equal,
//! and the marker line must survive byte for byte, which also covers the
//! Obsidian types pulldown-cmark does not classify.

use pulldown_cmark::{BlockQuoteKind, Event, Options, Parser, Tag, TagEnd};
use std::fs;
use std::process::Command;
use tempfile::tempdir;

fn skeleton(content: &str) -> Vec<String> {
    let mut path: Vec<String> = Vec::new();
    let mut blocks = Vec::new();
    let mut text = String::new();
    for event in Parser::new_ext(content, Options::ENABLE_GFM) {
        match event {
            Event::Start(Tag::BlockQuote(kind)) => path.push(match kind {
                Some(BlockQuoteKind::Note) => "note".into(),
                Some(BlockQuoteKind::Tip) => "tip".into(),
                Some(BlockQuoteKind::Important) => "important".into(),
                Some(BlockQuoteKind::Warning) => "warning".into(),
                Some(BlockQuoteKind::Caution) => "caution".into(),
                None => "quote".into(),
            }),
            Event::Start(Tag::List(_)) => path.push("list".into()),
            Event::Start(Tag::Item) => path.push("item".into()),
            Event::End(TagEnd::BlockQuote(_) | TagEnd::List(_) | TagEnd::Item) => {
                path.pop();
            }
            Event::Text(t) | Event::Code(t) => text.push_str(&t),
            Event::SoftBreak => text.push('\n'),
            Event::End(TagEnd::Paragraph) => {
                blocks.push(format!("{} > {}", path.join(" "), text));
                text.clear();
            }
            _ => {}
        }
    }
    blocks
}

fn fmt(content: &str, mode: &str) -> String {
    let dir = tempdir().unwrap();
    let path = dir.path().join("doc.md");
    fs::write(&path, content).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
        .args([
            "fmt",
            "--isolated",
            "--no-cache",
            "--enable",
            "MD013",
            "-c",
            "MD013.reflow=true",
            "-c",
            "MD013.line-length=0",
            "-c",
        ])
        .arg(format!("MD013.reflow-mode=\"{mode}\""))
        .arg(&path)
        .output()
        .expect("run rumdl fmt");
    assert!(output.status.success(), "{output:?}");
    fs::read_to_string(&path).unwrap()
}

const MODES: &[&str] = &["semantic-line-breaks", "sentence-per-line", "sentence-pack", "default"];

/// Marker lines that must stay alone on their line, each followed by a body.
const MARKERS: &[&str] = &[
    "[!NOTE]",
    "[!note]",
    "[!Note]",
    "[!nOtE]",
    "[!tip]",
    "[!important]",
    "[!warning]",
    "[!caution]",
    "[!note]-",
    "[!note]+",
    "[!note]- Folded title",
    "[!NOTE]+ Title",
    "[!my-type]",
    "[!my_type]",
    "[!bug2]",
    "[!INFO]",
];

/// Containers around the marker and body, as `(first-line prefix, other-line prefix)`.
const CONTAINERS: &[(&str, &str)] = &[("> ", "> "), ("> > ", "> > "), ("- > ", "  > "), ("> - ", ">   ")];

#[test]
fn marker_line_stays_apart_from_its_body() {
    let mut checked = 0;
    for mode in MODES {
        for marker in MARKERS {
            for (first, rest) in CONTAINERS {
                // The list-in-quote shape has no marker line of its own.
                if *first == "> - " {
                    continue;
                }
                let input = format!("# T\n\n{first}{marker}\n{rest}Body of the callout.\n{rest}Second line here.\n");
                let output = fmt(&input, mode);
                assert!(
                    output.lines().any(|l| l == format!("{first}{marker}")),
                    "{mode} {first:?}{marker}: marker line changed\n{output}"
                );
                assert_eq!(
                    skeleton(&input).len(),
                    skeleton(&output).len(),
                    "{mode} {marker}\n{output}"
                );
                let marker_blocks: Vec<_> = skeleton(&output).into_iter().filter(|b| b.contains("Body")).collect();
                assert_eq!(marker_blocks.len(), 1, "{mode} {marker}\n{output}");
                // Idempotent.
                assert_eq!(fmt(&output, mode), output, "{mode} {marker}: not idempotent");
                checked += 1;
            }
        }
    }
    // Positive control: the loop really ran over the full matrix.
    assert_eq!(checked, MODES.len() * MARKERS.len() * (CONTAINERS.len() - 1));
}

#[test]
fn issue_example_is_unchanged() {
    let input =
        "# Test\n\n> [!NOTE]\n> Upper case stays as it is.\n\n> [!note]\n> Lower case is joined onto the marker.\n";
    for mode in ["semantic-line-breaks", "sentence-per-line"] {
        assert_eq!(fmt(input, mode), input, "{mode}");
    }
}

#[test]
fn the_alert_kind_survives() {
    let input = "> [!note]\n> Body text.\n";
    let output = fmt(input, "semantic-line-breaks");
    assert_eq!(skeleton(input), skeleton(&output));
    assert_eq!(skeleton(&output), vec!["note > Body text.".to_string()]);
}

#[test]
fn plain_blockquote_still_reflows() {
    // Negative control: text that is not a marker is joined as before, so the
    // tests above cannot pass by reflow having stopped.
    for text in [
        "> [note]\n> body\n",
        "> note\n> body\n",
        "> [!] x\n> body\n",
        "> text [!note]\n> body\n",
    ] {
        let output = fmt(text, "semantic-line-breaks");
        assert_eq!(output.lines().count(), 1, "{text:?} -> {output:?}");
    }
}
