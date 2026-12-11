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

/// A task item's checkbox is text of its first paragraph. A paragraph that
/// follows another block of the item is written at the item's content column:
/// under the checkbox text it would be four columns in, an indented code block.
#[test]
fn md013_reflow_keeps_text_after_a_block_in_a_task_item_a_paragraph() {
    let cases = [
        (
            "- [x] Text that is long enough to need wrapping here\n  * * *\n  tail\n",
            "- [x] Text that is long enough to\n  need wrapping here\n  * * *\n  tail\n",
        ),
        (
            "- [x] Text that is long enough to need wrapping here\n  # Head\n  tail\n",
            "- [x] Text that is long enough to\n  need wrapping here\n  # Head\n  tail\n",
        ),
        (
            "- [x] Text that is long enough to need wrapping here\n  ```\n  code\n  ```\n  tail\n",
            "- [x] Text that is long enough to\n  need wrapping here\n  ```\n  code\n  ```\n  tail\n",
        ),
        (
            "1. [x] Text that is long enough to need wrapping here\n   ***\n   tail\n",
            "1. [x] Text that is long enough to\n   need wrapping here\n   ***\n   tail\n",
        ),
        // A semantic line after the break is such text as well.
        (
            "- [x] Text that is long enough to need wrapping here\n  * * *\n  NOTE: words here\n",
            "- [x] Text that is long enough to\n  need wrapping here\n  * * *\n  NOTE: words here\n",
        ),
        // A wide marker keeps its spacing, which is where the item's blocks sit.
        (
            "-   [x] One two three four five six seven eight nine ten.\n    # Head\n    tail words go here and on and on\n",
            "-   [x] One two three four five\n    six seven eight nine ten.\n    # Head\n    tail words go here and on\n    and on\n",
        ),
        (
            "1.  [x] One two three four five six seven eight nine ten.\n    # Head\n    tail words go here and on and on\n",
            "1.  [x] One two three four five\n    six seven eight nine ten.\n    # Head\n    tail words go here and on\n    and on\n",
        ),
        // With one paragraph only, its lines align under the checkbox text.
        (
            "- [x] Text that is long enough to need wrapping here\n  second line of it\n",
            "- [x] Text that is long enough\n      to need wrapping here\n      second line of it\n",
        ),
    ];
    for (source, expected) in cases {
        let fixed = fmt(REFLOW, "MD013", source);
        assert_eq!(fixed, expected, "for {source:?}");
        assert_eq!(blocks(&fixed), blocks(source), "structure changed for {source:?}");
    }
}

/// Sentence-per-line reflow keeps the indentation the source has, and takes
/// the marker's width where no line gives one. That width is under the
/// checkbox text, so the same rule applies there.
#[test]
fn md013_sentence_reflow_keeps_text_after_a_block_in_a_task_item_a_paragraph() {
    let config = "[MD013]\nreflow = true\nreflow-mode = \"sentence-per-line\"\n";
    let cases = [
        (
            "- [x] One. Two.\n  * * *\n  NOTE: words here\n",
            "- [x] One.\n  Two.\n  * * *\n  NOTE: words here\n",
        ),
        (
            "- [x] One. Two.\n  # Head\n  NOTE: words here\n",
            "- [x] One.\n  Two.\n  # Head\n  NOTE: words here\n",
        ),
        (
            "- [x] One. Two.\n  NOTE: words here\n",
            "- [x] One.\n      Two.\n      NOTE: words here\n",
        ),
    ];
    for (source, expected) in cases {
        let fixed = fmt(config, "MD013", source);
        assert_eq!(fixed, expected, "for {source:?}");
        assert_eq!(blocks(&fixed), blocks(source), "structure changed for {source:?}");
    }
}

/// A semantic line (`NOTE:`) keeps its own line and continues the paragraph
/// it is written in. Nothing ends that paragraph, so the item is still one
/// paragraph: aligned under the checkbox text, with the marker spacing MD030
/// is configured for.
#[test]
fn md013_reflow_aligns_a_task_item_whose_paragraph_holds_a_semantic_line() {
    let source = "- [x] Here are words enough to make this line wrap now.\n  NOTE: note\n  tail prose\n";
    let cases = [
        (
            REFLOW.to_string(),
            "- [x] Here are words enough to\n      make this line wrap now.\n      NOTE: note\n      tail prose\n",
        ),
        (
            format!("{REFLOW}\n[MD030]\nul-multi = 3\n"),
            "-   [x] Here are words enough\n        to make this line wrap\n        now.\n        NOTE: note\n        tail prose\n",
        ),
    ];
    for (config, expected) in cases {
        let fixed = fmt(&config, "MD013", source);
        assert_eq!(fixed, expected, "for {config:?}");
        assert_eq!(blocks(&fixed), blocks(source), "structure changed for {config:?}");
    }
}

/// A task item's lines are collected up to the checkbox text, which is four
/// columns past the content the item has for CommonMark. A line that deep
/// with no paragraph open above it is code, or text only its indentation
/// keeps from opening a block, so it stays where it is written.
#[test]
fn md013_reflow_keeps_a_deep_line_of_a_task_item_as_written() {
    let cases = [
        // Indented code after a heading.
        (
            "- [x] Text that is long enough to need wrapping here\n  # Head\n      tail that is long enough to need wrapping too\n",
            "- [x] Text that is long enough\n      to need wrapping here\n  # Head\n      tail that is long enough to need wrapping too\n",
        ),
        // Literal stars, which would be a break four columns to the left.
        (
            "- [x] Text that is long enough to need wrapping here\n  # Head\n  | x |\n      ***\n",
            "- [x] Text that is long enough to\n  need wrapping here\n  # Head\n  | x |\n      ***\n",
        ),
        // A pipe-bordered line no table holds leaves the paragraph open too.
        (
            "- [x] Intro text\n  | x |\n      prose after the pipe line that is long enough to wrap\n",
            "- [x] Intro text\n  | x |\n      prose after the pipe\n      line that is long enough\n      to wrap\n",
        ),
        // Under an open paragraph the same depth is that paragraph's text.
        (
            "- [x] Text that is long enough to need wrapping here\n      NOTE: note\n      tail that is long enough to need wrapping too\n",
            "- [x] Text that is long enough\n      to need wrapping here\n      NOTE: note\n      tail that is long enough\n      to need wrapping too\n",
        ),
    ];
    for (source, expected) in cases {
        let fixed = fmt(REFLOW, "MD013", source);
        assert_eq!(fixed, expected, "for {source:?}");
        assert_eq!(blocks(&fixed), blocks(source), "structure changed for {source:?}");
    }
}

/// A pipe-bordered line with no delimiter row under it is paragraph text, so
/// the item around it is still one paragraph and aligns under the checkbox.
#[test]
fn md013_reflow_aligns_a_task_item_whose_paragraph_holds_a_pipe_line() {
    let source = "- [x] Text that is long enough to need wrapping here\n  | x |\n  tail\n";
    let expected = "- [x] Text that is long enough\n      to need wrapping here\n  | x |\n      tail\n";
    let fixed = fmt(REFLOW, "MD013", source);
    assert_eq!(fixed, expected);
    assert_eq!(blocks(&fixed), blocks(source));
}

/// A tab after the marker puts the item's content at the next tab stop.
/// Where no line of the item gives an indent to keep, sentence-per-line
/// reflow writes at that column, so a paragraph after a block stays in the
/// item.
#[test]
fn md013_sentence_reflow_indents_to_the_content_column_a_tab_reaches() {
    let config = "[MD013]\nreflow = true\nreflow-mode = \"sentence-per-line\"\n";
    let cases = [
        (
            "-\tFirst. Second.\n\n    # Head\n\n    NOTE: hi\n",
            "-\tFirst.\n    Second.\n\n    # Head\n\n    NOTE: hi\n",
        ),
        (
            "-\tFirst. Second.\n\n     ***\n\n    NOTE: hi\n",
            "-\tFirst.\n    Second.\n\n     ***\n\n    NOTE: hi\n",
        ),
    ];
    for (source, expected) in cases {
        let fixed = fmt(config, "MD013", source);
        assert_eq!(fixed, expected, "for {source:?}");
        assert_eq!(blocks(&fixed), blocks(source), "structure changed for {source:?}");
    }
}

/// MkDocs indents an item's continuation by four columns whatever the marker
/// is. That is less than four past the item's content, so it stays.
#[test]
fn md013_reflow_keeps_the_mkdocs_indent_of_a_task_item_holding_a_block() {
    let cases = [
        (
            "[global]\nflavor = \"mkdocs\"\n\n[MD013]\nreflow = true\nline-length = 30\n",
            "- [x] One two three four five six seven eight nine ten.\n    # Head\n    tail words go here and on and on\n",
            "- [x] One two three four five\n    six seven eight nine ten.\n    # Head\n    tail words go here and on\n    and on\n",
        ),
        (
            "[global]\nflavor = \"mkdocs\"\n\n[MD013]\nreflow = true\nreflow-mode = \"sentence-per-line\"\n",
            "- [x] One. Two.\n    # Head\n    NOTE: words here. More.\n",
            "- [x] One.\n    Two.\n    # Head\n    NOTE: words here. More.\n",
        ),
    ];
    for (config, source, expected) in cases {
        let fixed = fmt(config, "MD013", source);
        assert_eq!(fixed, expected, "for {source:?}");
        assert_eq!(blocks(&fixed), blocks(source), "structure changed for {source:?}");
    }
}

/// Narrowing the spacing of a task marker moves the item's content column
/// left. A paragraph after the item that the narrower column would reach stays
/// outside the list, so the marker keeps its spacing then.
#[test]
fn md013_reflow_keeps_a_paragraph_after_a_task_item_outside_the_list() {
    let cases = [
        (
            "-   [x] Text that is long enough to need wrapping here\n\n  tail\n",
            "-   [x] Text that is long enough\n    to need wrapping here\n\n  tail\n",
        ),
        // At the margin the paragraph is outside either way, and the marker
        // takes its normal spacing.
        (
            "-   [x] Text that is long enough to need wrapping here\n\ntail\n",
            "- [x] Text that is long enough\n      to need wrapping here\n\ntail\n",
        ),
    ];
    for (source, expected) in cases {
        let fixed = fmt(REFLOW, "MD013", source);
        assert_eq!(fixed, expected, "for {source:?}");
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
