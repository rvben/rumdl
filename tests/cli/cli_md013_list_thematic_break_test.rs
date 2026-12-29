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
            "- [x] Text that is long enough\n  to need wrapping here\n  * * *\n  tail\n",
        ),
        (
            "- [x] Text that is long enough to need wrapping here\n  # Head\n  tail\n",
            "- [x] Text that is long enough\n  to need wrapping here\n  # Head\n  tail\n",
        ),
        (
            "- [x] Text that is long enough to need wrapping here\n  ```\n  code\n  ```\n  tail\n",
            "- [x] Text that is long enough\n  to need wrapping here\n  ```\n  code\n  ```\n  tail\n",
        ),
        (
            "1. [x] Text that is long enough to need wrapping here\n   ***\n   tail\n",
            "1. [x] Text that is long\n   enough to need wrapping\n   here\n   ***\n   tail\n",
        ),
        // A semantic line after the break is such text as well.
        (
            "- [x] Text that is long enough to need wrapping here\n  * * *\n  NOTE: words here\n",
            "- [x] Text that is long enough\n  to need wrapping here\n  * * *\n  NOTE: words here\n",
        ),
        // A wide marker keeps its spacing, which is where the item's blocks sit.
        (
            "-   [x] One two three four five six seven eight nine ten.\n    # Head\n    tail words go here and on and on\n",
            "-   [x] One two three four\n    five six seven eight nine\n    ten.\n    # Head\n    tail words go here and on\n    and on\n",
        ),
        (
            "1.  [x] One two three four five six seven eight nine ten.\n    # Head\n    tail words go here and on and on\n",
            "1.  [x] One two three four\n    five six seven eight nine\n    ten.\n    # Head\n    tail words go here and on\n    and on\n",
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
            "- [x] Text that is long enough\n  to need wrapping here\n  # Head\n  | x |\n      ***\n",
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
            "-   [x] Text that is long\n    enough to need wrapping\n    here\n\n  tail\n",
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

#[test]
fn reflow_resumes_after_a_raw_text_end_tag_in_an_item() {
    let prose = "this is a line of text long enough to need wrapping after raw HTML";
    for html in [
        "<pre>raw</PRE>",
        "<script>\n  raw</ScrIPt>tail",
        "<textarea>raw</TEXTAREA>",
    ] {
        let prefix = format!("- item\n  {html}\n  ");
        let source = format!("{prefix}{prose}\n");
        let fixed = fmt(REFLOW, "MD013", &source);
        assert_ne!(fixed, source, "{source}");
        assert!(fixed.starts_with(&prefix), "{fixed}");
        assert_eq!(blocks(&fixed), blocks(&source));
        assert_eq!(fmt(REFLOW, "MD013", &fixed), fixed);
    }
    for html in [
        "<pre>\n  </presto>",
        "<script />",
        "<textarea>",
        "<textarea/>",
        "<textarea>raw</pre>",
        "<script>\n  const t = \"</style>\";",
        "<pre title=\"</pre>\">",
        "<pre><textarea>\n  </pre>",
        "<pre>\n  <textarea>\n  </pre>",
        "<pre>\n  <!-- </pre> -->",
    ] {
        let source = format!("- item\n  {html}\n  {prose}\n");
        assert_eq!(fmt(REFLOW, "MD013", &source), source);
    }
}

#[test]
fn reflow_keeps_the_contents_of_raw_elements_literal() {
    let literal = "  this is a line of text long enough to need wrapping after raw HTML";
    for (open, close) in [
        ("<pre>\n  <textarea>\n  </pre>", "</textarea>\n  </pre>"),
        ("<script>\n  const t = \"</style>\";", "</script>"),
        ("<pre title=\"</pre>\">", "</pre>"),
        ("<textarea/>", "</textarea>"),
        ("<pre>\n  </pre><script>", "</script>"),
    ] {
        for leader in ["", "- ", "- item\n  "] {
            let prefix = format!("{leader}{open}\n{literal}\n  {close}\n");
            let source = format!("{prefix}\n{literal}\n");
            let fixed = fmt(REFLOW, "MD013", &source);
            assert!(fixed.starts_with(&prefix), "{fixed}");
        }
    }
}

#[test]
fn markdown_that_escapes_an_end_tag_does_not_close_a_raw_element() {
    let long = "this is a line of text long enough to need wrapping after raw HTML";
    for (open, hidden, end) in [
        ("<pre>x</style>", "`</pre>`", "</pre>"),
        ("<pre>x</style>", "    </pre>", "</pre>"),
        ("<pre>x</style>", "![</pre>](img.png)", "</pre>"),
        ("<pre>x</style>", "![</pre>][img]\n\n[img]: img.png", "</pre>"),
        (
            "<textarea/>",
            "[^1]: Note mentioning </textarea> in a footnote.",
            "</textarea>",
        ),
        ("<pre>x</style>", "[^1]: A note\n    </pre> and more", "</pre>"),
        (r#"<pre title="</pre>">"#, "[^1]: note\n\n    </pre> more", "</pre>"),
        (
            "<textarea/>",
            "[^two words]: Note mentioning </textarea> here.",
            "</textarea>",
        ),
        ("<pre>x</style>", "[^two words]: A note\n    </pre> more", "</pre>"),
        ("<pre>x</style>", "A $ sign and $x </pre> y$", "</pre>"),
        ("<pre>x</style>", "$x\n</pre>\ny$", "</pre>"),
        ("<pre>x</style>", r"Price $x \$ and </pre> y$", "</pre>"),
        ("<textarea/>x", r"A $5 before \$x and </textarea> y$", "</textarea>"),
        ("<textarea/>", "Price $5 and $x </textarea> y$", "</textarea>"),
        ("<pre>x</style>", "$$\n</pre>\n$$", "</pre>"),
        (r#"<script title="</script>">"#, "$a </script> b$", "</script>"),
        ("<script>x</style>", "[label](</script>)", "</script>"),
        ("<style>x</pre>", "[x](u \"a </style>\")", "</style>"),
        ("<textarea>x</pre>", "[label]: </textarea>", "</textarea>"),
    ] {
        let prefix = format!("{open}\n\n{hidden}\n\n{long}\n\n{end}\n\n");
        let source = format!("{prefix}{long}\n");
        let fixed = fmt(REFLOW, "MD013", &source);
        assert!(fixed.starts_with(&prefix), "{fixed}");
        assert_ne!(fixed, source, "prose after the real end tag should wrap");
    }
}

#[test]
fn dollars_in_separate_paragraphs_do_not_hide_a_raw_end_tag() {
    let long = "this is a line of text long enough to need wrapping after raw HTML";
    for body in [
        "Price $5.\n\n</pre>\n\nA price of 5$.",
        "`$x`\n\n</pre>\n\nMath y$.",
        "$x\n  \n</pre>\ny$",
        "Price $5\n\n</pre> and y$",
    ] {
        let source = format!("<pre>x</style>\n\n{body}\n\n{long}\n");
        let fixed = fmt(REFLOW, "MD013", &source);
        assert!(fixed.contains("</pre>"));
        assert!(!fixed.contains(long), "{fixed}");
    }
}

#[test]
fn a_dollar_inside_an_html_block_cannot_pair_with_later_prose() {
    let long = "this is a line of text long enough to need wrapping after raw HTML";
    for body in ["$x", "Price $5"] {
        let prefix = format!("<pre>\n\n{body}\n</pre>\ny$\n\n");
        let source = format!("{prefix}{long}\n");
        let fixed = fmt(REFLOW, "MD013", &source);
        assert!(fixed.starts_with(&prefix), "{fixed}");
        assert!(!fixed.contains(long), "{fixed}");
    }
}

#[test]
fn display_math_in_lists_and_quotes_can_hide_an_end_tag() {
    let long = "this is a line of text long enough to need wrapping after raw HTML";
    for body in [r"\[x </textarea> y\]", r"\begin{equation}x </textarea> y\end{equation}"] {
        for prefix in [
            format!("> <textarea/>x\n>\n> {body}\n>\n> {long}\n>\n> </textarea>\n\n"),
            format!("- <textarea/>x\n- {body}\n\n{long}\n\n</textarea>\n\n"),
        ] {
            let source = format!("{prefix}{long}\n");
            let fixed = fmt(REFLOW, "MD013", &source);
            assert!(fixed.starts_with(&prefix), "{fixed}");
            assert_ne!(fixed, source);
        }
    }
}

#[test]
fn dollars_across_quote_paragraphs_or_list_items_do_not_pair() {
    let long = "this is a line of text long enough to need wrapping after raw HTML";
    for prefix in [
        "> <textarea/>x\n>\n> Price $5\n>\n> </textarea> tail y$\n\n",
        "- <textarea/>x\n- Price $5\n- </textarea> tail y$\n\n",
    ] {
        let source = format!("{prefix}{long}\n");
        let fixed = fmt(REFLOW, "MD013", &source);
        assert!(fixed.starts_with(prefix), "{fixed}");
        assert!(!fixed.contains(long), "{fixed}");
    }
}

#[test]
fn arithmetic_in_a_raw_element_can_hide_an_end_tag_without_dollars() {
    let long = "this is a line of text long enough to need wrapping after raw HTML";
    for body in [
        r"A \(x </textarea> y\)",
        "A $x\n- </textarea> y$",
        r"\[x </textarea> y\]",
        "\\[x\n</textarea>\ny\\]",
        r"\begin{equation}x </textarea> y\end{equation}",
    ] {
        let prefix = format!("<textarea/>x\n\n{body}\n\n{long}\n\n</textarea>\n\n");
        let source = format!("{prefix}{long}\n");
        let fixed = fmt(REFLOW, "MD013", &source);
        assert!(fixed.starts_with(&prefix), "{fixed}");
        assert_ne!(fixed, source);
    }
}

#[test]
fn a_dollar_in_literal_text_cannot_open_math_around_an_end_tag() {
    let long = "this is a line of text long enough to need wrapping after raw HTML";
    for body in [r"Price \$x and </pre> y$", "Price `$x` and </pre> y$"] {
        let prefix = format!("<pre>x</style>\n\n{body}\n\n");
        let source = format!("{prefix}{long}\n");
        let fixed = fmt(REFLOW, "MD013", &source);
        assert!(fixed.starts_with(&prefix), "{fixed}");
        assert!(!fixed.contains(long), "{fixed}");
    }
}

#[test]
fn an_inline_raw_element_protects_the_paragraphs_before_its_end() {
    let long = "this is a line of text long enough to need wrapping after raw HTML";
    for tag in ["textarea", "pre", "script", "style"] {
        for opener in [format!("x <{tag}/>"), format!("x <{tag}>"), format!("$$\n<{tag}>\n$$")] {
            let prefix = format!("{opener}\n\n{long}\n\n</{tag}>\n\n");
            let source = format!("{prefix}{long}\n");
            let fixed = fmt(REFLOW, "MD013", &source);
            assert!(fixed.starts_with(&prefix), "{fixed}");
            assert_ne!(fixed, source, "{source}");
        }
        let source = format!("x `<{tag}/>`\n\n{long}\n\n</{tag}>\n");
        assert_ne!(fmt(REFLOW, "MD013", &source), source);
    }
}

#[test]
fn an_apparent_second_opener_inside_raw_text_cannot_steal_the_close() {
    let long = "alpha beta gamma delta epsilon zeta eta theta";
    for tag in ["textarea", "script", "style"] {
        let prefix = format!("x <{tag}> {long}\n\nThe <{tag}> tag is discussed here.\n\n</{tag}>\n\n");
        let source = format!("{prefix}{long}\n");
        let fixed = fmt(REFLOW, "MD013", &source);
        assert!(fixed.starts_with(&prefix), "{fixed}");
        assert_ne!(fixed, source, "{source}");
    }
}

#[test]
fn inline_pre_can_enclose_a_separate_pre_block() {
    let long = "this is a line of text long enough to need wrapping after raw HTML";
    let prefix = format!("x <pre>\n\n{long}\n\n<pre>inner</pre>\n\n{long}\n\n</pre>\n\n");
    let source = format!("{prefix}{long}\n");
    let fixed = fmt(REFLOW, "MD013", &source);
    assert!(fixed.starts_with(&prefix), "{fixed}");
    assert_ne!(fixed, source);
}

#[test]
fn a_display_after_a_fence_can_hide_the_end_of_an_element() {
    let long = "this is a line of text long enough to need wrapping after raw HTML";
    for before in ["```\nf\n```", "~~~py\nx\n~~~", "    code", "# Heading", "---"] {
        let prefix = format!("<textarea/>x\n\n{before}\n\\[a </textarea> b\\]\n\n{long}\n\n</textarea>\n\n");
        let source = format!("{prefix}{long}\n");
        let fixed = fmt(REFLOW, "MD013", &source);
        assert!(fixed.starts_with(&prefix), "{fixed}");
        assert_ne!(fixed, source);
    }
    let source = format!("<textarea/>x\n\ntext\n\\[a </textarea> b\\]\n\n{long}\n");
    assert_ne!(fmt(REFLOW, "MD013", &source), source);
}

#[test]
fn a_backslash_before_a_mkdocs_html_tag_is_visible_text() {
    let long = "this is a line of text long enough to need wrapping after raw HTML";
    for tag in ["textarea", "pre", "style", "script"] {
        let prefix = format!("\\<{tag}/>\n\n{long}\n\n</{tag}>\n\n");
        let source = format!("{prefix}{long}\n");
        let mkdocs = format!("[global]\nflavor = \"mkdocs\"\n{REFLOW}");
        let fixed = fmt(&mkdocs, "MD013", &source);
        assert!(fixed.starts_with(&prefix), "{fixed}");
        assert_ne!(fixed, source);
        let standard = fmt(REFLOW, "MD013", &source);
        assert!(!standard.contains(long), "{standard}");
    }
}

#[test]
fn a_pandoc_equation_following_prose_can_hide_a_closing_tag() {
    let long = "this is a line of text long enough to need wrapping after raw HTML";
    let config = format!("[global]\nflavor = \"pandoc\"\n{REFLOW}");
    let prefix = format!(
        "<textarea/>x\n\nText\n\\begin{{equation}}a </textarea> b\\end{{equation}}\n\n{long}\n\n</textarea>\n\n"
    );
    let source = format!("{prefix}{long}\n");
    let fixed = fmt(&config, "MD013", &source);
    assert!(fixed.starts_with(&prefix), "{fixed}");
    assert_ne!(fixed, source);
}

#[test]
fn a_raw_opener_in_a_dollar_block_can_reach_an_html_reader() {
    let long = "this is a line of text long enough to need wrapping after raw HTML";
    for tag in ["pre", "textarea", "script", "style"] {
        for body in [format!("$$\n<{tag}/>\n$$"), format!("$$x\n<{tag}/>\ny$$")] {
            let prefix = format!("{body}\n\n{long}\n\n</{tag}>\n\n");
            let source = format!("{prefix}{long}\n");
            let fixed = fmt(REFLOW, "MD013", &source);
            assert!(fixed.starts_with(&prefix), "{fixed}");
            assert_ne!(fixed, source, "{fixed}");
        }
        let fenced = format!("```html\n<{tag}/>\n```\n\n");
        let source = format!("{fenced}{long}\n\n</{tag}>\n");
        let fixed = fmt(REFLOW, "MD013", &source);
        assert!(fixed.starts_with(&fenced), "{fixed}");
        assert!(!fixed.contains(long), "{fixed}");
    }
}

#[test]
fn two_bracketed_formulas_cannot_hide_the_closing_tag_between_them() {
    let long = "this is a line of text long enough to need wrapping after raw HTML";
    let prefix = "<textarea/>x\n\n\\[a\\] </textarea> \\[b\\]\n\n";
    let source = format!("{prefix}{long}\n");
    let fixed = fmt(REFLOW, "MD013", &source);
    assert!(fixed.starts_with(prefix), "{fixed}");
    assert!(!fixed.contains(long), "{fixed}");

    for body in [
        r"\[x \\] </textarea> y\]",
        r"\begin{equation}a\end{equation} </textarea> \begin{equation}b\end{equation}",
    ] {
        let prefix = format!("<textarea/>x\n\n{body}\n\n{long}\n\n</textarea>\n\n");
        let source = format!("{prefix}{long}\n");
        let fixed = fmt(REFLOW, "MD013", &source);
        assert!(fixed.starts_with(&prefix), "{fixed}");
        assert_ne!(fixed, source);
    }
}

#[test]
fn a_formula_in_raw_html_cannot_hide_a_closing_tag_after_a_mismatched_end() {
    let long = "this is a line of text long enough to need wrapping after raw HTML";
    for body in [
        r"\[a </pre> b\]",
        r"\begin{equation}a\end{equation} </pre> \begin{equation}b\end{equation}",
    ] {
        let prefix = format!("<pre>x</style>\n\n{body}\n\n");
        let source = format!("{prefix}{long}\n");
        let fixed = fmt(REFLOW, "MD013", &source);
        assert!(fixed.starts_with(&prefix), "{fixed}");
        assert!(!fixed.contains(long), "{fixed}");
    }
}

#[test]
fn a_display_math_opener_inside_raw_html_cannot_hide_its_closing_tag() {
    let long = "this is a line of text long enough to need wrapping after raw HTML";
    for body in ["\\[x\n</pre>\ny\\]", "\\begin{equation}\nx </pre> y\n\\end{equation}"] {
        let prefix = format!("<pre>\n\n{body}\n\n");
        let source = format!("{prefix}{long}\n");
        let fixed = fmt(REFLOW, "MD013", &source);
        assert!(fixed.starts_with(&prefix), "{fixed}");
        assert!(!fixed.contains(long), "{fixed}");
    }
}

#[test]
fn a_raw_tag_in_a_tex_example_cannot_claim_following_prose() {
    let long = "this is a line of text long enough to need wrapping after raw HTML";
    let config = "[global]\nflavor = \"pandoc\"\n\n[MD013]\nreflow = true\nline-length = 30\n";
    for tag in ["<div><pre>", r#"<pre title="</pre>">"#] {
        for example in ["plain", "[^1]: Example footnote"] {
            let prefix = format!("\\begin{{verbatim}}\n\n{tag}\n\n{example}\n\n\\end{{verbatim}}\n\n");
            let source = format!("{prefix}{long}\n");
            let fixed = fmt(config, "MD013", &source);
            assert!(fixed.starts_with(&prefix), "{fixed}");
            assert_ne!(fixed, source, "prose after the environment should wrap");
        }
    }
}

#[test]
fn adjacent_raw_elements_in_a_quote_keep_their_contents() {
    let long = "this is a line of text long enough to need wrapping after raw HTML";
    let prefix = format!("> <pre></pre><script/>\n> {long}\n> </script>\n\n");
    let source = format!("{prefix}{long}\n");
    let fixed = fmt(REFLOW, "MD013", &source);
    assert!(fixed.starts_with(&prefix), "{fixed}");
    assert_ne!(fixed, source);
}

#[test]
fn a_slash_does_not_close_a_textarea_after_list_or_quote_markers() {
    let long = "this is a line of text long enough to need wrapping after raw HTML";
    for (marker, blank, margin) in [("> ", ">", "> "), ("1. ", "", "   "), ("> - ", ">", ">   ")] {
        let prefix = format!("{marker}<textarea/>x\n{blank}\n{margin}{long}\n{margin}</textarea>\n\n");
        let source = format!("{prefix}{long}\n");
        let fixed = fmt(REFLOW, "MD013", &source);
        assert!(fixed.starts_with(&prefix), "{fixed}");
        assert_ne!(fixed, source);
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

const NORMALIZE_80: &str = "[MD013]\nreflow = true\nreflow-mode = \"normalize\"\n";

/// Whether `rumdl check` reports MD013 for `content` under `config`.
fn md013_warnings(config: &str, content: &str) -> String {
    let dir = tempdir().unwrap();
    let file = dir.path().join("doc.md");
    let config_file = dir.path().join(".rumdl.toml");
    fs::write(&file, content).unwrap();
    fs::write(&config_file, config).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
        .args(["check", "--no-cache", "--enable", "MD013", "--config"])
        .arg(&config_file)
        .arg(&file)
        .output()
        .unwrap();
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter(|line| line.contains("MD013"))
        .collect::<Vec<_>>()
        .join("\n")
}

const TASK_PROSE: &str = "Given a request missing first name, last name, username, or password, when the request is submitted, then the request is rejected with an error response:";

/// A task item that fits and owns a nested code block is already normalized,
/// and one that does not fit is wrapped so that no line passes the limit.
#[test]
fn md013_normalize_fits_a_task_item_that_holds_a_code_block() {
    let fitting = "- [ ] Given a request missing first name, last name, username, or password, when\n      the request is submitted, then the request is rejected with an error\n      response:\n\n    ```json\n    {}\n    ```\n";
    assert_eq!(
        md013_warnings(NORMALIZE_80, fitting),
        "",
        "an item that fits is flagged"
    );
    assert_eq!(fmt(NORMALIZE_80, "MD013", fitting), fitting);

    // The same item hand-wrapped at two columns is rewritten to fit.
    let narrow = "- [ ] Given a request missing first name, last name, username, or password, when the\n  request is submitted, then the request is rejected with an error response:\n\n    ```json\n    {}\n    ```\n";
    assert!(md013_warnings(NORMALIZE_80, narrow).contains("MD013"));
    assert_eq!(fmt(NORMALIZE_80, "MD013", narrow), fitting);
}

/// Whatever follows the paragraph of a task item, the wrapped first line, which
/// carries the checkbox, stays within the limit and the item keeps its structure.
#[test]
fn md013_normalize_never_overflows_the_first_line_of_a_task_item() {
    let tails = [
        "\n    ```json\n    {}\n    ```\n",
        "\n  ```json\n  {}\n  ```\n",
        "\n  | a | b |\n  |---|---|\n  | 1 | 2 |\n",
        "  - sub\n",
        "\n  <div>\n  x\n  </div>\n",
        "\n  second paragraph here.\n",
        "\n  # Head\n",
    ];
    for marker in ["- [ ] ", "* [x] ", "+ [X] ", "-   [ ] "] {
        for tail in tails {
            let source = format!("{marker}{TASK_PROSE}\n{tail}");
            let fixed = fmt(NORMALIZE_80, "MD013", &source);
            for line in fixed.lines() {
                assert!(
                    line.chars().count() <= 80,
                    "overlong {line:?} for {source:?} -> {fixed:?}"
                );
            }
            assert_eq!(
                blocks(&fixed),
                blocks(&source),
                "structure changed for {source:?}: {fixed:?}"
            );
            assert_eq!(md013_warnings(NORMALIZE_80, &fixed), "", "still flagged for {source:?}");
        }
    }
    for tail in ["\n   ```json\n   {}\n   ```\n", "   - sub\n"] {
        let source = format!("1. [ ] {TASK_PROSE}\n{tail}");
        let fixed = fmt(NORMALIZE_80, "MD013", &source);
        assert!(fixed.lines().all(|line| line.chars().count() <= 80), "{fixed:?}");
        assert_eq!(blocks(&fixed), blocks(&source), "structure changed for {source:?}");
    }
}

/// The wrapped shapes that differ by their continuation column.
#[test]
fn md013_normalize_task_item_wrap_shapes() {
    let cases = [
        // Code blocks keep their own column; the paragraph aligns under the checkbox text.
        (
            format!("* [x] {TASK_PROSE}\n\n    ```json\n    {{}}\n    ```\n"),
            "* [x] Given a request missing first name, last name, username, or password, when\n      the request is submitted, then the request is rejected with an error\n      response:\n\n    ```json\n    {}\n    ```\n",
        ),
        // A padded marker keeps its column, so the paragraph stays at the item's content.
        (
            format!("-   [ ] {TASK_PROSE}\n\n    ```json\n    {{}}\n    ```\n"),
            "-   [ ] Given a request missing first name, last name, username, or password,\n    when the request is submitted, then the request is rejected with an error\n    response:\n\n    ```json\n    {}\n    ```\n",
        ),
        // An ordered marker is one column wider.
        (
            format!("1. [ ] {TASK_PROSE}\n\n   ```json\n   {{}}\n   ```\n"),
            "1. [ ] Given a request missing first name, last name, username, or password,\n       when the request is submitted, then the request is rejected with an error\n       response:\n\n   ```json\n   {}\n   ```\n",
        ),
    ];
    for (source, expected) in cases {
        assert_eq!(fmt(NORMALIZE_80, "MD013", &source), expected, "for {source:?}");
    }
}

/// An item without a checkbox is untouched by the width handling.
#[test]
fn md013_normalize_plain_item_with_a_code_block_keeps_its_wrap() {
    let source = format!("- {TASK_PROSE}\n\n  ```json\n  {{}}\n  ```\n");
    let expected = "- Given a request missing first name, last name, username, or password, when the\n  request is submitted, then the request is rejected with an error response:\n\n  ```json\n  {}\n  ```\n";
    assert_eq!(fmt(NORMALIZE_80, "MD013", &source), expected);
}

/// The first line of a task item that cannot hold the marker's extra width
/// still fits, in every mode that wraps a sentence by width.
#[test]
fn md013_task_item_first_line_fits_in_every_wrapping_mode() {
    for mode in ["default", "normalize", "semantic-line-breaks"] {
        let config = format!("[MD013]\nreflow = true\nline-length = 40\nreflow-mode = \"{mode}\"\n");
        let source = "- [ ] Alpha beta gamma delta epsilon zeta eta theta iota.\n\n  ```\n  x\n  ```\n";
        let fixed = fmt(&config, "MD013", source);
        for line in fixed.lines() {
            assert!(line.chars().count() <= 40, "overlong {line:?} in {mode}: {fixed:?}");
        }
        assert_eq!(blocks(&fixed), blocks(source), "structure changed in {mode}");
    }
}

/// The first line of a padded task item lands exactly on the limit, one more
/// column wraps, and a continuation line may reach the limit too.
#[test]
fn md013_normalize_task_item_first_line_boundary() {
    let config = "[MD013]\nreflow = true\nline-length = 30\n";
    let code = "\n    ```\n    x\n    ```\n";
    let cases = [
        // `-   [ ] ` is 8 columns, so 22 columns of text fill the first line.
        (
            format!("-   [ ] aaaaaaaaaaa bbbbbbbbbb ccc dddd\n{code}"),
            format!("-   [ ] aaaaaaaaaaa bbbbbbbbbb\n    ccc dddd\n{code}"),
        ),
        (
            format!("-   [ ] aaaaaaaaaaa bbbbbbbbbbb ccc dddd\n{code}"),
            format!("-   [ ] aaaaaaaaaaa\n    bbbbbbbbbbb ccc dddd\n{code}"),
        ),
        // A continuation line is 4 + 26 columns, exactly the limit.
        (
            format!("-   [ ] aaaaaaaaaaa bbbbbbbbbb ccccccccccc dddddddddddddd e\n{code}"),
            format!("-   [ ] aaaaaaaaaaa bbbbbbbbbb\n    ccccccccccc dddddddddddddd\n    e\n{code}"),
        ),
    ];
    for (source, expected) in cases {
        assert_eq!(fmt(config, "MD013", &source), expected, "for {source:?}");
    }
}
