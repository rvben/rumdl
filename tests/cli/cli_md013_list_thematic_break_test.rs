//! MD013 reflow must keep a thematic break written inside a list item.
//!
//! A break under an item's paragraph (`- text` then `  ***`) ends that
//! paragraph. Joined onto it, the rule becomes literal asterisks.
//!
//! The oracle renders the document before and after the fix with pulldown-cmark
//! and compares the sequence of block events, so a rule or an item that appears
//! or disappears fails the comparison.

use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
use std::fs;
use std::process::Command;
use tempfile::tempdir;

/// The block structure of a rendering: container and rule events in order, with
/// the text of each paragraph, whitespace collapsed (reflow moves soft breaks).
fn blocks(content: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut text = String::new();
    let flush = |out: &mut Vec<String>, text: &mut String| {
        let joined = text.split_whitespace().collect::<Vec<_>>().join(" ");
        if !joined.is_empty() {
            out.push(format!("text:{joined}"));
        }
        text.clear();
    };
    for event in Parser::new_ext(content, Options::empty()) {
        match event {
            Event::Text(t) | Event::Code(t) => text.push_str(&t),
            Event::SoftBreak | Event::HardBreak => text.push(' '),
            Event::Rule => {
                flush(&mut out, &mut text);
                out.push("rule".to_string());
            }
            Event::Start(Tag::List(_)) => {
                flush(&mut out, &mut text);
                out.push("list(".to_string());
            }
            Event::End(TagEnd::List(_)) => {
                flush(&mut out, &mut text);
                out.push(")".to_string());
            }
            Event::Start(Tag::Item) => {
                flush(&mut out, &mut text);
                out.push("item(".to_string());
            }
            Event::End(TagEnd::Item) => {
                flush(&mut out, &mut text);
                out.push(")".to_string());
            }
            Event::Start(Tag::CodeBlock(_)) => {
                flush(&mut out, &mut text);
                out.push("code(".to_string());
            }
            Event::End(TagEnd::CodeBlock) => {
                flush(&mut out, &mut text);
                out.push(")".to_string());
            }
            Event::Start(Tag::Heading { .. }) => {
                flush(&mut out, &mut text);
                out.push("heading(".to_string());
            }
            Event::End(TagEnd::Heading(_)) => {
                flush(&mut out, &mut text);
                out.push(")".to_string());
            }
            Event::Start(Tag::BlockQuote(_)) => out.push("quote(".to_string()),
            Event::End(TagEnd::BlockQuote(_)) => {
                flush(&mut out, &mut text);
                out.push(")".to_string());
            }
            Event::End(TagEnd::Paragraph) => flush(&mut out, &mut text),
            _ => {}
        }
    }
    flush(&mut out, &mut text);
    out
}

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

const REFLOW: &str = "[MD013]\nreflow = true\nline-length = 30\n";

#[test]
fn md013_reflow_keeps_a_thematic_break_inside_a_list_item() {
    let cases = [
        (
            "- Text that is long enough to need wrapping here\n  ***\n- b\n",
            "- Text that is long enough to\n  need wrapping here\n  ***\n- b\n",
        ),
        (
            "- Text that is long enough to need wrapping here\n  * * *\n  tail\n",
            "- Text that is long enough to\n  need wrapping here\n  * * *\n  tail\n",
        ),
        (
            "1. Text that is long enough to need wrapping here\n   ___\n",
            "1. Text that is long enough to\n   need wrapping here\n   ___\n",
        ),
        (
            "- Text that is long enough to need wrapping here\n     ***\n",
            "- Text that is long enough to\n  need wrapping here\n     ***\n",
        ),
        (
            "- a\n  - Nested text that is long enough to need wrapping\n    ***\n    after text\n",
            "- a\n  - Nested text that is long\n    enough to need wrapping\n    ***\n    after text\n",
        ),
        // A spaced break opens with what looks like a nested bullet.
        (
            "- Item text\n    * * *\n    Following text that is long enough to need wrapping here\n",
            "- Item text\n    * * *\n  Following text that is long\n  enough to need wrapping here\n",
        ),
        // Under a marker line that opens an inner item the break is measured
        // from the inner item's column, and the item is left as written.
        (
            "- - Text that is long enough to need wrapping here\n      ***\n",
            "- - Text that is long enough to need wrapping here\n      ***\n",
        ),
        (
            "- - Text that is long enough to need wrapping here\n    ***\n    tail\n",
            "- - Text that is long enough to need wrapping here\n    ***\n    tail\n",
        ),
        // Marker groups of uneven length are a break as well.
        (
            "- Text that is long enough to need wrapping here\n  ** *\n- b\n",
            "- Text that is long enough to\n  need wrapping here\n  ** *\n- b\n",
        ),
        // A tab after the marker puts the content at column four, so six
        // spaces are two columns past it.
        (
            "-\tText that is long enough to need wrapping here\n      ***\n",
            "-\tText that is long enough\n    to need wrapping here\n      ***\n",
        ),
        (
            "> Text that is long enough to need wrapping here yes\n> ** *\n> tail\n",
            "> Text that is long enough to\n> need wrapping here yes\n> ** *\n> tail\n",
        ),
        (
            "> - Text that is long enough to need wrapping here\n>   ** *\n",
            "> - Text that is long enough to need wrapping here\n>   ** *\n",
        ),
    ];
    for (source, expected) in cases {
        let fixed = fmt(REFLOW, "MD013", source);
        assert_eq!(fixed, expected, "for {source:?}");
        assert!(
            blocks(source).contains(&"rule".to_string()),
            "control: {source:?} has a rule"
        );
        assert_eq!(blocks(&fixed), blocks(source), "structure changed for {source:?}");
    }
}

/// Four columns past the item's content column a run of asterisks cannot start
/// a block, so it is text of the paragraph above and is reflowed with it.
#[test]
fn md013_reflow_still_joins_a_run_indented_too_far_to_be_a_break() {
    for source in [
        "- Text that is long enough to need wrapping here\n      ***\n",
        "- a\n  - Nested text that is long enough to need wrapping\n        ***\n",
        "- Text that is long enough to need wrapping here\n  *** not a break\n",
        "-\tText that is long enough to need wrapping here\n        ***\n",
    ] {
        let fixed = fmt(REFLOW, "MD013", source);
        assert!(
            !blocks(source).contains(&"rule".to_string()),
            "control: {source:?} has no rule"
        );
        assert!(
            fixed
                .lines()
                .any(|line| line.trim_end().ends_with("***") && line.trim() != "***")
                || fixed.contains("*** not a"),
            "the run stays in the paragraph for {source:?}, got {fixed:?}"
        );
        assert_eq!(blocks(&fixed), blocks(source), "structure changed for {source:?}");
    }
}

/// Python-Markdown ends a list at a break indented less than its four-column
/// continuation indent, so the line after it is a paragraph of the document.
/// Collected into the item it would be written at four columns, as code. A
/// break at four columns is the item's.
#[test]
fn md013_reflow_ends_a_mkdocs_item_at_a_break_short_of_its_indent() {
    let config = "[global]\nflavor = \"mkdocs\"\n\n[MD013]\nreflow = true\nline-length = 30\n";
    let cases = [
        (
            "- item text that is long enough to need wrapping\n  * * *\n  tail\n",
            "- item text that is long\n    enough to need wrapping\n  * * *\n  tail\n",
        ),
        (
            "- item text that is long enough to need wrapping\n  ***\n  tail\n",
            "- item text that is long\n    enough to need wrapping\n  ***\n  tail\n",
        ),
        (
            "- item text that is long enough to need wrapping\n    * * *\n    tail\n",
            "- item text that is long\n    enough to need wrapping\n    * * *\n    tail\n",
        ),
    ];
    for (source, expected) in cases {
        assert_eq!(fmt(config, "MD013", source), expected, "for {source:?}");
    }
}

/// A marker run inside an HTML block of the item is that block's text. Read
/// as a break it would end the block for reflow, which then wraps the
/// preformatted lines after it.
#[test]
fn md013_reflow_leaves_a_marker_run_inside_an_html_block_of_an_item() {
    let cases = [
        "- item\n  <pre>\n  ** **\n  this is a long preformatted line that must stay as it is written\n  </pre>\n",
        "- item\n  <div>\n  ***\n  this is a long line of the block that must stay as it is written\n  </div>\n",
    ];
    for source in cases {
        assert_eq!(fmt(REFLOW, "MD013", source), source, "for {source:?}");
    }
}

/// A marker run ending in a no-break space is paragraph text, since only
/// spaces and tabs may follow a break's markers, so it is reflowed.
#[test]
fn md013_reflow_joins_a_marker_run_ending_in_a_no_break_space() {
    let source = "- Text that is long enough to need wrapping here\n  __ __ __\u{a0}\n";
    let fixed = fmt(REFLOW, "MD013", source);
    assert!(!blocks(source).contains(&"rule".to_string()), "control: no rule");
    assert_eq!(
        fixed,
        "- Text that is long enough to\n  need wrapping here __ __ __\u{a0}\n"
    );
    assert_eq!(blocks(&fixed), blocks(source));
}
