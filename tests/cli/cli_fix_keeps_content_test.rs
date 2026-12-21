//! `rumdl fmt` must not change what a document says: a heading keeps a `#` that
//! is part of its text, and a badge in a heading keeps its link.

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

#[test]
fn a_linked_image_in_a_heading_keeps_its_destination() {
    let config = &["--enable", "MD063"];
    for (source, expected) in [
        (
            "# my tool [![Build Status](https://t.example/a-b.svg)](https://t.example/a-b) usage\n",
            "# My Tool [![Build Status](https://t.example/a-b.svg)](https://t.example/a-b) Usage\n",
        ),
        (
            "# [![build status](a-b.svg)](https://t.example/a-b)\n",
            "# [![build status](a-b.svg)](https://t.example/a-b)\n",
        ),
        (
            "# my tool [![build][img]][some-target]\n\n[img]: a.svg\n[some-target]: u\n",
            "# My Tool [![build][img]][some-target]\n\n[img]: a.svg\n[some-target]: u\n",
        ),
        // Controls: link text is still recased, around its own brackets too.
        ("# see [the docs](a-b.md) now\n", "# See [The Docs](a-b.md) Now\n"),
        (
            "# see [the [old] docs](a-b.md) now\n",
            "# See [The [Old] Docs](a-b.md) Now\n",
        ),
        // A reference in a label holds no destination, but its id stays as written.
        (
            "# [using arr[i][j] in loops](https://t.example/a-b)\n",
            "# [Using Arr[i][j] in Loops](https://t.example/a-b)\n",
        ),
        (
            "# see [the [old docs][some-ref] now](a-b.md) here\n\n[some-ref]: c-d.md\n",
            "# See [The [Old Docs][some-ref] Now](a-b.md) Here\n\n[some-ref]: c-d.md\n",
        ),
        (
            "# see [the [a [b][c-d] e][f-g] now](a-b.md) here\n",
            "# See [The [A [B][c-d] E][f-g] Now](a-b.md) Here\n",
        ),
        (
            "# see [the [old][docs](c-d.md) now](a-b.md) here\n",
            "# See [the [old][docs](c-d.md) now](a-b.md) Here\n",
        ),
        (
            "# see [the [a [b](c-d.md) e][f] now](a-b.md) here\n",
            "# See [the [a [b](c-d.md) e][f] now](a-b.md) Here\n",
        ),
        (
            "# a [broken [the docs](a-b.md) now\n",
            "# A [Broken [The Docs](a-b.md) Now\n",
        ),
        ("# [ı `X` ɪ](a)\n", "# [I `X` Ɪ](a)\n"),
        (
            "# [use ``Foo`bar`` here](foo) and `bar`\n",
            "# [Use ``Foo`bar`` Here](foo) And `bar`\n",
        ),
        ("# <div>a</div> `b c` d\n", "# <div>a</div> `b c` D\n"),
        // The parts of a destination that hold a parenthesis or a space.
        (
            "# see [![badge](img.svg)](docs\\)more.md) now\n",
            "# See [![badge](img.svg)](docs\\)more.md) Now\n",
        ),
        (
            "# see [the docs](<my docs)/a b.md>) now\n",
            "# See [The Docs](<my docs)/a b.md>) Now\n",
        ),
        (
            "# see [the docs](a(b(c)d)e.md \"a title) or \\\" so\") now\n",
            "# See [The Docs](a(b(c)d)e.md \"a title) or \\\" so\") Now\n",
        ),
        (
            "# see [the docs](a.md (a \\) title)) now\n",
            "# See [The Docs](a.md (a \\) title)) Now\n",
        ),
        // Not a link, but written like one.
        (
            "# see [the docs](my docs.md) now\n",
            "# See [The Docs](my docs.md) Now\n",
        ),
        (
            "# [docs](release(candidate )/quick-start.md) now\n",
            "# [Docs](release(candidate )/quick-start.md) Now\n",
        ),
        // The second label is a link of its own unless a definition names it. Its
        // text and destination are safe either way when both are kept.
        (
            "# [release [beta]][docs](quick-start.md)\n",
            "# [Release [Beta]][docs](quick-start.md)\n",
        ),
        (
            "# [see][docs](quick-start.md)\n\n[docs]: u\n",
            "# [See][docs](quick-start.md)\n\n[docs]: u\n",
        ),
        (
            "# [![a b](c-d.svg)][docs](quick-start.md) now\n",
            "# [![a b](c-d.svg)][docs](quick-start.md) Now\n",
        ),
        (
            "# ![my caption][ı](extra) more\n\n[ı]: badge.svg\n",
            "# ![my caption][ı](extra) More\n\n[ı]: badge.svg\n",
        ),
        (
            "# [see][the ![a b](c-d.svg)](quick-start.md) now\n",
            "# [See][the ![a b](c-d.svg)](quick-start.md) Now\n",
        ),
        ("# [see][docs] (some text)\n", "# [See][docs] (Some Text)\n"),
        // A reference holds no bracket that is not escaped.
        (
            "# [beta][release [v2] notes](<release-notes>)\n",
            "# [Beta][Release [V2] Notes](<release-notes>)\n",
        ),
        (
            "# [see][a \\] b c](quick-start.md) now\n\n[a \\] b c]: u\n",
            "# [See][a \\] b c](quick-start.md) Now\n\n[a \\] b c]: u\n",
        ),
        (
            "# [use <b>a `x y` b</b> and `c d` now](u)\n",
            "# [Use <b>a `x y` b</b> and `c d` Now](u)\n",
        ),
        (
            "# [use \u{e000}0\u{e000} and `c d` now](u)\n",
            "# [Use \u{e000}0\u{e000} and `c d` Now](u)\n",
        ),
        // Code and HTML in link text are kept, and a bracket in one pairs with
        // nothing.
        (
            "# use [the `arr[i] is` method](a-b.md) now\n",
            "# Use [The `arr[i] is` Method](a-b.md) Now\n",
        ),
        (
            "# [custom <!-- [ --> name](my-link)\n",
            "# [Custom <!-- [ --> Name](my-link)\n",
        ),
        (
            "# [custom <b title=\"a ]\">x y</b> name](my-link)\n",
            "# [Custom <b title=\"a ]\">x y</b> Name](my-link)\n",
        ),
    ] {
        assert_eq!(stable(source, config), expected);
    }
}

/// A tag in a link's destination or title is part of the link, so it starts no
/// element that would reach into the next one.
#[test]
fn a_tag_in_a_link_title_is_no_element() {
    for (source, expected) in [
        (
            "# [open](open-tag.md \"<div>\") [close](close-tag.md \"</div>\")\n",
            "# [Open](open-tag.md \"<div>\") [Close](close-tag.md \"</div>\")\n",
        ),
        (
            "# [open](<open-tag.md?<b>) some text [close](close-tag.md \"</b>\")\n",
            "# [Open](<open-tag.md?<b>) Some Text [Close](close-tag.md \"</b>\")\n",
        ),
        // A `](` in the attribute of a real tag starts no destination.
        (
            "# [a <b title=\"](\">keep this</b> (some text) [close](close-tag.md)\n",
            "# [A <b title=\"](\">keep this</b> (Some Text) [Close](close-tag.md)\n",
        ),
    ] {
        assert_eq!(stable(source, &["--enable", "MD063"]), expected);
    }
}
