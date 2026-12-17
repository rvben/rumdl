//! MD004 `style = "sublist"` picks a marker from the item's list nesting depth,
//! whatever width the nesting is written with.
//!
//! The oracle is pulldown-cmark: for every unordered item it reports how many
//! lists enclose the item's own list. A document whose markers are the cycle
//! `* + -` of that depth is correct by construction; one with every marker
//! shifted by one is wrong everywhere, and its fix has to land on the correct
//! document.

use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
use std::fs;
use std::process::{Command, Output};
use tempfile::tempdir;

const CYCLE: [char; 3] = ['*', '+', '-'];

/// The byte offset and list depth of every unordered item, in document order.
fn unordered_items(content: &str) -> Vec<(usize, usize)> {
    let mut open = 0usize;
    let mut items = Vec::new();
    for (event, range) in Parser::new_ext(content, Options::empty()).into_offset_iter() {
        match event {
            Event::Start(Tag::List(_)) => open += 1,
            Event::End(TagEnd::List(_)) => open -= 1,
            Event::Start(Tag::Item) => {
                // An item's range may start in the indent before its marker.
                let marker = range.start
                    + content[range.start..]
                        .find(|c: char| !matches!(c, ' ' | '\t' | '>'))
                        .unwrap_or(0);
                if matches!(content.as_bytes()[marker], b'*' | b'+' | b'-') {
                    items.push((marker, open - 1));
                }
            }
            _ => {}
        }
    }
    items
}

/// The template with each `@` replaced by the marker `pick(depth)` for the
/// unordered item the oracle finds at that place.
fn render(template: &str, pick: impl Fn(usize) -> char) -> String {
    let probe = template.replace('@', "*");
    let items = unordered_items(&probe);
    assert_eq!(
        items.len(),
        template.matches('@').count(),
        "oracle must read every @ as an unordered item: {template:?}"
    );
    let mut out = probe.into_bytes();
    for (offset, depth) in items {
        out[offset] = pick(depth) as u8;
    }
    String::from_utf8(out).unwrap()
}

fn correct(template: &str) -> String {
    render(template, |depth| CYCLE[depth % 3])
}

fn shifted(template: &str) -> String {
    render(template, |depth| CYCLE[(depth + 1) % 3])
}

fn run(content: &str, fix: bool, extra: &[&str]) -> (Output, String) {
    let dir = tempdir().unwrap();
    fs::write(dir.path().join(".rumdl.toml"), "[MD004]\nstyle = \"sublist\"\n").unwrap();
    let path = dir.path().join("doc.md");
    fs::write(&path, content).unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_rumdl"));
    command
        .current_dir(dir.path())
        .args(["check", "--no-cache", "--enable", "MD004"])
        .args(extra);
    if fix {
        command.arg("--fix");
    }
    let output = command.arg("doc.md").output().expect("run rumdl");
    let after = fs::read_to_string(&path).unwrap();
    (output, after)
}

/// Nesting written with every indent width and under every kind of parent.
const TEMPLATES: &[&str] = &[
    // The report: two and four columns, and the odd three.
    "@ a\n    @ b\n        @ c\n",
    "@ a\n  @ b\n    @ c\n",
    "@ a\n   @ b\n      @ c\n",
    // Ordered parents: the content column is three, four or more.
    "1. a\n   @ b\n      @ c\n",
    "1. a\n    @ b\n        @ c\n",
    "10. a\n    @ b\n        @ c\n",
    "@ a\n  1. b\n     @ c\n",
    "@ a\n    1. b\n        @ c\n",
    // More levels than the cycle.
    "@ a\n    @ b\n        @ c\n            @ d\n                @ e\n",
    // Siblings, a return to a shallower level, siblings at odd indents.
    "@ a\n    @ b\n    @ c\n@ d\n    @ e\n",
    "@ a\n  @ b\n    @ c\n  @ d\n",
    "@ a\n    @ b\n  @ c\n",
    "  @ a\n@ b\n",
    " @ a\n   @ b\n",
    // Loose lists and items with their own paragraphs.
    "@ a\n\n    @ b\n\n        @ c\n",
    "@ a\n\n  para\n\n  @ b\n\n    para\n\n    @ c\n",
    "@ a\n\n    para\n\n    @ b\n",
    // Blockquotes: around the list, and in an item.
    "> @ a\n>     @ b\n>         @ c\n",
    "> @ a\n>   @ b\n",
    "> 1. a\n>    @ b\n",
    "@ a\n  > @ b\n  >     @ c\n",
    "@ a\n    > @ b\n",
    // Separate lists: a marker change, a blank line and a paragraph between.
    "@ a\n\ntext\n\n@ b\n    @ c\n",
    "1. a\n@ b\n    @ c\n",
    // A line indented four columns or more opens no block, so the item goes on.
    "@ a\n    <!-- c -->\n    @ b\n",
    " 10. item\n    <!-- c -->\n      @ item\n",
    // The block tracker ends a block before the list nested in its last item.
    "  10. a\n> 1. b\n1. c\n   @ d\n",
    "1. item\n   <div>\n@ item\nlazy text\n   @ item\n",
    "@ a\n</pre>\n  @ c\n",
    "@ a\n</pre>\nfoo\n  @ c\n",
    // Code that only looks like a list.
    "@ a\n    @ b\n\n```\n* x\n```\n\n@ c\n",
];

#[test]
fn a_correct_document_has_no_finding_and_the_fix_changes_no_byte() {
    for template in TEMPLATES {
        let doc = correct(template);
        let (output, after) = run(&doc, false, &[]);
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(!stdout.contains("MD004"), "{doc:?} reported:\n{stdout}");
        let (_, fixed) = run(&doc, true, &[]);
        assert_eq!(fixed, doc, "{doc:?} was rewritten");
        assert_eq!(after, doc);
    }
}

#[test]
fn a_shifted_document_is_reported_and_the_fix_restores_the_correct_one() {
    for template in TEMPLATES {
        let wrong = shifted(template);
        let right = correct(template);
        let (output, _) = run(&wrong, false, &[]);
        let stdout = String::from_utf8_lossy(&output.stdout);
        let expected = template.matches('@').count();
        assert_eq!(
            stdout.matches("MD004").count(),
            expected,
            "{wrong:?} has {expected} wrong markers:\n{stdout}"
        );
        let (_, fixed) = run(&wrong, true, &[]);
        assert_eq!(fixed, right, "{wrong:?}");
        // The fix is idempotent and keeps the structure the oracle sees.
        let (_, again) = run(&fixed, true, &[]);
        assert_eq!(again, fixed, "{wrong:?} is not stable");
        assert_eq!(
            unordered_items(&fixed).iter().map(|(_, d)| *d).collect::<Vec<_>>(),
            unordered_items(&wrong).iter().map(|(_, d)| *d).collect::<Vec<_>>()
        );
    }
}

/// The report, as written.
#[test]
fn nesting_by_four_columns_passes_and_the_fix_leaves_it_alone() {
    for flavor in [None, Some("mkdocs")] {
        let extra: Vec<&str> = flavor.iter().flat_map(|f| ["--flavor", *f]).collect();
        let four = "* a\n    + b\n        - c\n";
        let two = "* a\n  + b\n    - c\n";
        for doc in [four, two] {
            let (output, _) = run(doc, false, &extra);
            let stdout = String::from_utf8_lossy(&output.stdout);
            assert!(!stdout.contains("MD004"), "{doc:?} ({flavor:?}) reported:\n{stdout}");
            let (_, fixed) = run(doc, true, &extra);
            assert_eq!(fixed, doc, "{doc:?} ({flavor:?})");
        }
    }
}

#[test]
fn the_message_names_the_list_depth() {
    let (output, _) = run("* a\n    * b\n        * c\n", false, &[]);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("'*' does not match expected style '+' for nesting level 1"),
        "{stdout}"
    );
    assert!(
        stdout.contains("'*' does not match expected style '-' for nesting level 2"),
        "{stdout}"
    );
    assert!(!stdout.contains("nesting level 4"), "{stdout}");
}

/// pulldown-cmark reads a tab-indented grandchild differently from the
/// reference implementation (`cmark` nests all three), so this case is
/// written out instead of derived from the oracle.
#[test]
fn nesting_by_tabs_is_read_by_depth() {
    let (output, _) = run("* a\n\t+ b\n\t\t- c\n", false, &[]);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(!stdout.contains("MD004"), "{stdout}");
    let (_, fixed) = run("* a\n\t* b\n\t\t* c\n", true, &[]);
    assert_eq!(fixed, "* a\n\t+ b\n\t\t- c\n");
}

#[test]
fn a_quote_line_between_an_item_and_its_nested_list_does_not_detach_it() {
    for doc in [
        "  10. a\n\t> q\n        + c\n",
        "  10. a\n> 1. b\n     + x\n1. c\n   + d\n",
    ] {
        let (output, _) = run(doc, false, &[]);
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(!stdout.contains("MD004"), "{doc:?}: {stdout}");
    }
}
