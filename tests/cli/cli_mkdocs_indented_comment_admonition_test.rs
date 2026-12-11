//! MkDocs: a comment, CDATA section or processing instruction indented four or
//! more columns inside a list item stays in that item, so an admonition or
//! collapsible block directly below it is still the item's and its body is not
//! an indented code block.
//!
//! pulldown-cmark is CommonMark and cannot judge MkDocs structure, so the
//! expectations are exact outputs. Each document was rendered with
//! Python-Markdown 3.11.4 (extensions `admonition`, `fenced_code`,
//! `pymdownx.details`): for every document in the matrix below the rendering is
//! `<li>...<!-- comment --><div class="admonition foo">...<p>asdfasdf</p></div></li>`
//! (or `<details>`), the body being a paragraph. The leading empty fence makes
//! fenced the document's consistent code block style, which is what lets MD046
//! report an indented block at all.

use rumdl_lib::config::MarkdownFlavor;
use rumdl_lib::lint_context::LintContext;
use std::fs;
use std::process::Command;
use tempfile::tempdir;

const FENCE: &str = "```py\n```\n\n";

/// The document from the report.
const REPORTED: &str = "```py\n```\n\n- foo\n\n    <!-- dprint-ignore -->\n    !!! foo\n\n        asdfasdf\n";

/// Run `rumdl <args> doc.md` under `--isolated --no-cache` and return the exit
/// code, stdout and the document afterwards.
fn run(doc: &str, args: &[&str]) -> (i32, String, String) {
    let dir = tempdir().unwrap();
    let path = dir.path().join("doc.md");
    fs::write(&path, doc).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
        .current_dir(dir.path())
        .args(args)
        .args(["--isolated", "--no-cache"])
        .arg(&path)
        .output()
        .expect("run rumdl");
    let code = output.status.code().unwrap();
    assert!(
        matches!(code, 0 | 1),
        "rumdl {args:?} failed ({code}): {}",
        String::from_utf8_lossy(&output.stderr)
    );
    (
        code,
        String::from_utf8_lossy(&output.stdout).into_owned(),
        fs::read_to_string(&path).unwrap(),
    )
}

/// MD046 findings (`line:column`) of `rumdl check --enable MD046`.
fn md046(doc: &str, flavor: &str) -> Vec<String> {
    let (_, stdout, _) = run(doc, &["check", "--flavor", flavor, "--enable", "MD046"]);
    stdout
        .lines()
        .filter(|line| line.contains("[MD046]"))
        .map(|line| {
            line.split(": [MD046]")
                .next()
                .unwrap()
                .rsplit("doc.md:")
                .next()
                .unwrap()
                .to_string()
        })
        .collect()
}

fn fmt(doc: &str) -> String {
    run(doc, &["fmt", "--flavor", "mkdocs"]).2
}

#[test]
fn reported_document_has_no_md046_finding() {
    assert_eq!(md046(REPORTED, "mkdocs"), Vec::<String>::new());
}

#[test]
fn reported_document_is_unchanged_by_fmt_and_fmt_is_idempotent() {
    // The MD046 fix used to rewrite the admonition body into a fence and
    // MD077 then reported the result.
    let once = fmt(REPORTED);
    assert_eq!(once, REPORTED);
    assert_eq!(fmt(&once), once);
}

#[test]
fn standard_flavor_still_reads_the_indented_block_as_code() {
    // CommonMark has no admonitions: the body under the unindented `!!!` line is code.
    assert_eq!(md046(REPORTED, "standard"), vec!["9:1"]);
}

#[test]
fn indented_code_after_a_comment_is_still_reported() {
    // Python-Markdown: `<ul><li><p>a</p><!-- c --><pre><code>code</code></pre></li></ul>`.
    let doc = format!("{FENCE}- a\n\n    <!-- c -->\n\n        code\n");
    assert_eq!(md046(&doc, "mkdocs"), vec!["8:1"]);
}

#[test]
fn comment_at_the_margin_above_an_unindented_admonition_is_unchanged() {
    // Python-Markdown: `<!-- c -->` then a top-level admonition holding `<p>asdfasdf</p>`.
    let doc = format!("{FENCE}<!-- c -->\n!!! foo\n\n    asdfasdf\n");
    assert_eq!(md046(&doc, "mkdocs"), Vec::<String>::new());
}

#[test]
fn body_of_the_reported_admonition_is_admonition_content() {
    let ctx = LintContext::new(REPORTED, MarkdownFlavor::MkDocs, None);
    let body = REPORTED.lines().position(|line| line.contains("asdfasdf")).unwrap();
    assert!(
        ctx.lines[body].in_admonition,
        "body line {} is admonition content",
        body + 1
    );
    let standard = LintContext::new(REPORTED, MarkdownFlavor::Standard, None);
    assert!(!standard.lines[body].in_admonition);
}

/// Every construct that Python-Markdown stashes only at the margin, below an
/// opener, in every list shape, adjacent and separated by a blank line.
#[test]
fn matrix_of_constructs_openers_and_list_items_has_no_md046_finding() {
    let constructs: [&[&str]; 4] = [
        &["<!-- c -->"],
        &["<!--", "c", "-->"],
        &["<![CDATA[ x ]]>"],
        &["<?php x ?>"],
    ];
    // (list prefix, indent of the comment line)
    let containers = [
        ("- foo\n\n", "    "),
        ("1. foo\n\n", "    "),
        ("- a\n\n    - b\n\n", "    "),
        ("- a\n\n    - b\n\n", "        "),
    ];
    let mut rows = 0;
    for construct in constructs {
        for (prefix, indent) in containers {
            for opener in ["!!! foo", "??? foo", "???+ foo"] {
                for between in ["", "\n"] {
                    let comment: String = construct.iter().map(|line| format!("{indent}{line}\n")).collect();
                    let doc = format!("{FENCE}{prefix}{comment}{between}{indent}{opener}\n\n{indent}    asdfasdf\n");
                    assert_eq!(md046(&doc, "mkdocs"), Vec::<String>::new(), "{doc}");
                    rows += 1;
                }
            }
        }
    }
    assert_eq!(rows, 96);
}
