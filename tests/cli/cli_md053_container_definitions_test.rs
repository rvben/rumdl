//! MD053 must judge a link reference definition the same way inside a container
//! (blockquote, list item, nested list, tab-indented item) as at the top level.
//!
//! Every fixture is checked against pulldown-cmark first: the number of links it
//! resolves and the definition labels it reads. A fixture whose oracle answer is
//! wrong would make the expectations below meaningless, so the oracle runs
//! before the binary does.

use pulldown_cmark::{Event, Parser, Tag};
use std::fs;
use std::process::Command;
use tempfile::tempdir;

struct Case {
    /// Document body, placed after `# T\n\n` (so body line 1 is document line 3).
    body: &'static str,
    /// Links the parser resolves in the document.
    links: usize,
    /// Definition labels the parser lists (only the first of a repeated label).
    labels: &'static [&'static str],
    /// Expected MD053 warnings as (document line, message), in document order.
    warnings: &'static [(usize, &'static str)],
}

fn unused(label: &str) -> String {
    format!("Unused link/image reference: [{label}]")
}

const CASES: &[Case] = &[
    // Blockquote rows.
    Case {
        body: "> [unused]: https://example.com",
        links: 0,
        labels: &["unused"],
        warnings: &[(3, "Unused link/image reference: [unused]")],
    },
    Case {
        body: "> [unused]:\n>   https://example.com",
        links: 0,
        labels: &["unused"],
        warnings: &[(3, "Unused link/image reference: [unused]")],
    },
    Case {
        body: "> > [unused]: https://example.com",
        links: 0,
        labels: &["unused"],
        warnings: &[(3, "Unused link/image reference: [unused]")],
    },
    Case {
        body: "> [unused]: https://example.com \"Title\"",
        links: 0,
        labels: &["unused"],
        warnings: &[(3, "Unused link/image reference: [unused]")],
    },
    Case {
        body: "> [unused]:\n>   https://example.com\n>   \"Title\"",
        links: 0,
        labels: &["unused"],
        warnings: &[(3, "Unused link/image reference: [unused]")],
    },
    // A list inside a quote and a quote inside a list.
    Case {
        body: "> - a\n>\n>   [unused]: https://example.com",
        links: 0,
        labels: &["unused"],
        warnings: &[(5, "Unused link/image reference: [unused]")],
    },
    Case {
        body: "- a\n\n  > [unused]: https://example.com",
        links: 0,
        labels: &["unused"],
        warnings: &[(5, "Unused link/image reference: [unused]")],
    },
    // Nested lists: the definition sits four or more columns in.
    Case {
        body: "- a\n  - b\n\n    [unused]: https://example.com",
        links: 0,
        labels: &["unused"],
        warnings: &[(6, "Unused link/image reference: [unused]")],
    },
    Case {
        body: "- a\n  - b\n\n    [unused]:\n    https://example.com",
        links: 0,
        labels: &["unused"],
        warnings: &[(6, "Unused link/image reference: [unused]")],
    },
    Case {
        body: "1. a\n   - b\n\n     [unused]: https://example.com",
        links: 0,
        labels: &["unused"],
        warnings: &[(6, "Unused link/image reference: [unused]")],
    },
    Case {
        body: "- a\n\n\t[unused]: https://example.com",
        links: 0,
        labels: &["unused"],
        warnings: &[(5, "Unused link/image reference: [unused]")],
    },
    Case {
        body: "- a\n  - b\n\n    [unused]: https://example.com\n    \"Title\"",
        links: 0,
        labels: &["unused"],
        warnings: &[(6, "Unused link/image reference: [unused]")],
    },
    // A definition on the list-marker line.
    Case {
        body: "- [unused]: https://example.com",
        links: 0,
        labels: &["unused"],
        warnings: &[(3, "Unused link/image reference: [unused]")],
    },
    Case {
        body: "> - [unused]: https://example.com",
        links: 0,
        labels: &["unused"],
        warnings: &[(3, "Unused link/image reference: [unused]")],
    },
    Case {
        body: "- > [unused]: https://example.com",
        links: 0,
        labels: &["unused"],
        warnings: &[(3, "Unused link/image reference: [unused]")],
    },
    // Controls the baseline already got right.
    Case {
        body: "- a\n\n  [unused]: https://example.com",
        links: 0,
        labels: &["unused"],
        warnings: &[(5, "Unused link/image reference: [unused]")],
    },
    Case {
        body: "1. a\n\n   [unused]:\n   https://example.com",
        links: 0,
        labels: &["unused"],
        warnings: &[(5, "Unused link/image reference: [unused]")],
    },
    // Used definitions stay silent in every container.
    Case {
        body: "See [used].\n\n> [used]: https://example.com",
        links: 1,
        labels: &["used"],
        warnings: &[],
    },
    Case {
        body: "See [used].\n\n- a\n  - b\n\n    [used]: https://example.com",
        links: 1,
        labels: &["used"],
        warnings: &[],
    },
    Case {
        body: "See [used].\n\n- a\n  - b\n\n    [used]:\n    https://example.com",
        links: 1,
        labels: &["used"],
        warnings: &[],
    },
    Case {
        body: "See [used].\n\n- [used]: https://example.com",
        links: 1,
        labels: &["used"],
        warnings: &[],
    },
    Case {
        body: "See [used].\n\n> - [used]: https://example.com",
        links: 1,
        labels: &["used"],
        warnings: &[],
    },
    Case {
        body: "See [used].\n\n- a\n\n\t[used]: https://example.com",
        links: 1,
        labels: &["used"],
        warnings: &[],
    },
    Case {
        body: "See [used].\n\n> - a\n>\n>   [used]: https://example.com",
        links: 1,
        labels: &["used"],
        warnings: &[],
    },
    Case {
        body: "Use [text][used].\n\n- a\n  - b\n\n    [used]: https://example.com",
        links: 1,
        labels: &["used"],
        warnings: &[],
    },
    // A reference written inside another definition's title is not a usage.
    Case {
        body: "> [unused]: https://example.com \"[text][unused]\"",
        links: 0,
        labels: &["unused"],
        warnings: &[(3, "Unused link/image reference: [unused]")],
    },
    Case {
        body: "- a\n  - b\n\n    [unused]: https://example.com \"[text][unused]\"",
        links: 0,
        labels: &["unused"],
        warnings: &[(6, "Unused link/image reference: [unused]")],
    },
    // A definition-shaped line the parser does not read as a definition
    // (a footnote definition) is not scanned for usages of other labels.
    Case {
        body: "> [^1]: [foo](/else)\n\n[foo]: /unused",
        links: 1,
        labels: &["foo"],
        warnings: &[(5, "Unused link/image reference: [foo]")],
    },
    // Text that only looks like a definition keeps counting as a usage.
    Case {
        body: "Options are\n[foo]:\n\n[foo]: https://example.com",
        links: 1,
        labels: &["foo"],
        warnings: &[],
    },
    Case {
        body: "[foo]:\n\n[foo]: https://example.com",
        links: 1,
        labels: &["foo"],
        warnings: &[],
    },
    Case {
        body: "- a\n  - b\n\n    Options are\n    [foo]: https://example.com\n\n    [foo]: https://example.org",
        links: 1,
        labels: &["foo"],
        warnings: &[],
    },
    // A blank label is no definition, and must not turn a neighbour into one.
    Case {
        body: "- a\n\n  [ ]: /a\n    [unused]: /b",
        links: 0,
        labels: &[],
        warnings: &[],
    },
    // Duplicates inside containers.
    Case {
        body: "See [dup].\n\n> [dup]: /a\n> [dup]: /b",
        links: 1,
        labels: &["dup"],
        warnings: &[(6, "Duplicate link or image reference definition: [dup]")],
    },
    Case {
        body: "See [dup].\n\n- a\n  - b\n\n    [dup]: /a\n\n    [dup]: /b",
        links: 1,
        labels: &["dup"],
        warnings: &[(10, "Duplicate link or image reference definition: [dup]")],
    },
];

fn oracle(body_document: &str) -> (usize, Vec<String>) {
    let options = rumdl_lib::utils::rumdl_parser_options_for(body_document);
    let parser = Parser::new_ext(body_document, options);
    let mut labels: Vec<String> = parser
        .reference_definitions()
        .iter()
        .map(|(label, _)| label.to_string())
        .collect();
    labels.sort();
    let links = parser
        .filter(|event| matches!(event, Event::Start(Tag::Link { .. } | Tag::Image { .. })))
        .count();
    (links, labels)
}

/// The MD053 warnings of `document` as (line, column, message).
fn md053(document: &str) -> Vec<(usize, usize, String)> {
    let dir = tempdir().unwrap();
    let path = dir.path().join("doc.md");
    fs::write(&path, document).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
        .args(["check", "--isolated", "--no-cache", "--enable", "MD053"])
        .arg(&path)
        .output()
        .expect("run rumdl check");
    assert!(
        matches!(output.status.code(), Some(0 | 1)),
        "rumdl failed on {document:?}: {output:?}"
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    let mut warnings: Vec<(usize, usize, String)> = stdout
        .lines()
        .filter_map(|line| {
            let (_, rest) = line.split_once("doc.md:")?;
            let (position, message) = rest.split_once(": [MD053] ")?;
            let (line_no, column) = position.split_once(':')?;
            Some((line_no.parse().ok()?, column.parse().ok()?, message.to_string()))
        })
        .collect();
    warnings.sort();
    warnings
}

#[test]
fn definitions_in_containers_are_judged_like_top_level_ones() {
    let mut failures = Vec::new();
    for case in CASES {
        let document = format!("# T\n\n{}\n", case.body);
        let mut expected_labels: Vec<String> = case.labels.iter().map(|label| (*label).to_string()).collect();
        expected_labels.sort();
        let (links, labels) = oracle(&document);
        assert_eq!(
            (links, labels),
            (case.links, expected_labels),
            "the parser disagrees with the fixture, which makes it meaningless: {document:?}"
        );

        let expected: Vec<(usize, usize, String)> = case
            .warnings
            .iter()
            .map(|&(line, message)| (line, 1, message.to_string()))
            .collect();
        let actual = md053(&document);
        if actual != expected {
            failures.push(format!("{document:?}\n  expected {expected:?}\n  actual   {actual:?}"));
        }
    }
    assert!(
        failures.is_empty(),
        "{} of {} fixtures differ:\n{}",
        failures.len(),
        CASES.len(),
        failures.join("\n")
    );
}

/// The harness can see a warning: an unused top-level definition is reported
/// with the exact position the container fixtures expect.
#[test]
fn harness_reports_a_top_level_unused_definition() {
    assert_eq!(
        md053("# T\n\n[unused]: https://example.com\n"),
        vec![(3, 1, unused("unused"))]
    );
    assert!(md053("# T\n\nSee [used].\n\n[used]: https://example.com\n").is_empty());
}
