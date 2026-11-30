//! Fixtures for issue #1023: ExDoc admonition blocks.
//!
//! ExDoc renders a blockquote as an admonition only when its first child is an
//! H3 or H4 whose `{: ...}` attribute list contains at least one of the classes
//! `warning`, `error`, `info`, `tip` or `neutral`, in any position and
//! alongside any other classes or an id. The heading level and the recognized
//! class together make the construct.
//!
//! With `MD001.exdoc-headings = true`, MD001 leaves those headings alone. Every
//! other blockquote heading is ordinary to ExDoc and stays subject to MD001: no
//! attribute, an unrecognized class, or a level other than H3 or H4. By default
//! the setting is off and MD001 treats every blockquote heading as ordinary.
//!
//! Fixtures are in `tests/fixtures/exdoc/`. Line numbers are looked up in the
//! fixture text, so editing a fixture does not break the expectations.
//! `scripts/exdoc_render_check.sh` shows the rendered result of the same fixtures.

use super::exdoc_support::{Mode, format_md001, line_of, md001_lines};

const MIXED: &str = include_str!("../fixtures/exdoc/admonition.md");
const ADMONITION_ONLY: &str = include_str!("../fixtures/exdoc/admonition_only.md");

// admonition.md: two admonitions followed by two ordinary blockquote headings.

#[test]
fn exdoc_mode_reports_only_the_plain_headings_in_the_mixed_fixture() {
    let expected = vec![line_of(MIXED, "Not an admonition"), line_of(MIXED, "Neither is this")];
    assert_eq!(md001_lines(MIXED, Mode::ExDoc), expected);
}

#[test]
fn exdoc_mode_rewrites_only_the_plain_headings_in_the_mixed_fixture() {
    // Admonition headings do not take part in level tracking, so both plain
    // headings are measured against the H1 alone.
    let expected = MIXED
        .replace("> ### Not an admonition", "> ## Not an admonition")
        .replace("> #### Neither is this", "> ### Neither is this");
    assert_ne!(expected, MIXED);
    assert_eq!(format_md001(MIXED, Mode::ExDoc), expected);
}

#[test]
fn default_mode_rewrites_the_admonition_heading_in_the_mixed_fixture() {
    let after = format_md001(MIXED, Mode::Default);
    assert!(after.contains("> ## Some error {: .error}"), "{after}");
    assert!(md001_lines(MIXED, Mode::Default).contains(&line_of(MIXED, "Some error")));
}

// admonition_only.md: every heading is a recognized admonition.

#[test]
fn exdoc_mode_leaves_the_admonition_only_fixture_alone() {
    assert_eq!(md001_lines(ADMONITION_ONLY, Mode::ExDoc), Vec::<usize>::new());
    assert_eq!(format_md001(ADMONITION_ONLY, Mode::ExDoc), ADMONITION_ONLY);
}

#[test]
fn default_mode_changes_the_admonition_only_fixture() {
    assert!(!md001_lines(ADMONITION_ONLY, Mode::Default).is_empty());
    assert_ne!(format_md001(ADMONITION_ONLY, Mode::Default), ADMONITION_ONLY);
}
