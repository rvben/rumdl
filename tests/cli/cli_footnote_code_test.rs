//! `rumdl fmt` against the code in a footnote: a sample stays as its author wrote it,
//! while the text around it is formatted.

use std::fs;
use std::process::Command;
use tempfile::tempdir;

const DOCUMENT: &str = "\
# Title

Text[^a].

[^a]: Run this against https://example.com/text  now:

        curl  https://example.com/code
        # Done  with  it

    More  text at https://example.com/more
";

const FORMATTED: &str = "\
# Title

Text[^a].

[^a]: Run this against <https://example.com/text> now:

        curl  https://example.com/code
        # Done  with  it

    More text at <https://example.com/more>
";

#[test]
fn a_quoted_footnote_example_needs_no_definition_pass() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("doc.md");
    for (definition, passes) in [("", 0), ("[^a]: A footnote.\n", 1)] {
        fs::write(&path, format!("# Example\n\n> `[^a]: text`\n\n{definition}")).unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
            .env("RUMDL_PROFILE_QUADRATIC", "1")
            .args(["check", "--isolated", "--no-cache", "--enable", "MD034"])
            .arg(&path)
            .output()
            .unwrap();
        let log = String::from_utf8(output.stderr).unwrap();
        assert!(output.status.success(), "{log}");
        assert_eq!(log.matches("[PROFILE] Source lines & markers:").count(), 1);
        assert_eq!(log.matches("[PROFILE] Footnote definitions:").count(), passes, "{log}");
    }
}

#[test]
fn fmt_leaves_the_code_in_a_footnote_alone() {
    for flavor in ["standard", "mkdocs", "pandoc", "azure-devops"] {
        let dir = tempdir().unwrap();
        let path = dir.path().join("doc.md");
        fs::write(&path, DOCUMENT).unwrap();
        for _ in 0..2 {
            let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
                .args(["fmt", "--isolated", "--no-cache", "--flavor", flavor])
                .arg(&path)
                .output()
                .expect("run rumdl");
            assert!(output.status.success(), "{flavor}: {output:?}");
            assert_eq!(fs::read_to_string(&path).unwrap(), FORMATTED, "{flavor}");
        }
    }
}

/// A footnote that starts with a fence is defined, in the body of a directive as well.
#[test]
fn a_footnote_that_starts_with_code_is_defined() {
    let footnote = "[^a]: ~~~\n    code\n    ~~~\n";
    for (flavor, document, defined) in [
        ("standard", format!("Text[^a].\n\n{footnote}"), true),
        (
            "myst",
            format!("Text[^a].\n\n```{{topic}} Details\n{footnote}```\n"),
            true,
        ),
        (
            "myst",
            format!("Text[^a].\n\n````{{note}}\n:class: tip\n\nText\n\n{footnote}````\n"),
            true,
        ),
        // A sample defines nothing.
        (
            "myst",
            format!("Text[^a].\n\n````{{code-block}} md\n{footnote}````\n"),
            false,
        ),
        (
            "myst",
            format!("Text[^a].\n\n````{{note}}\n:::{{code-block}} md\n{footnote}:::\n````\n"),
            false,
        ),
        (
            "myst",
            format!("Text[^a].\n\n:::{{code-block}} md\n{footnote}:::\n"),
            false,
        ),
        (
            "myst",
            format!("Text[^a].\n\n:::{{code-block}} md\nText\n:::\n\n{footnote}"),
            true,
        ),
        (
            "myst",
            format!("Text[^a].\n\n{footnote}\n:::{{code-block}} md\nText\n:::\n"),
            true,
        ),
        // A directive that the sample shows does not end it.
        (
            "myst",
            format!("Text[^a].\n\n::::{{code-block}} md\n{footnote}\n:::{{note}}\nText\n:::\n::::\n"),
            false,
        ),
        (
            "myst",
            format!("Text[^a].\n\n::::{{code-block}} md\n:::{{note}}\nText\n:::\n\n{footnote}::::\n"),
            false,
        ),
        ("myst", format!("Text[^a].\n\n:::{{note}}\n{footnote}:::\n"), true),
        (
            "myst",
            format!("Text[^a].\n\n`````{{note}}\n````\n{footnote}````\n`````\n"),
            false,
        ),
        (
            "azure-devops",
            format!("Text[^a].\n\n::: mermaid\n{footnote}:::\n"),
            false,
        ),
        (
            "azure-devops",
            format!("Text[^a].\n\n::: mermaid\ngraph TD\n:::\n\n{footnote}"),
            true,
        ),
    ] {
        let dir = tempdir().unwrap();
        let path = dir.path().join("doc.md");
        fs::write(&path, &document).unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
            .args([
                "check",
                "--isolated",
                "--no-cache",
                "--enable",
                "MD066",
                "--flavor",
                flavor,
            ])
            .arg(&path)
            .output()
            .expect("run rumdl");
        assert_eq!(output.status.success(), defined, "{flavor} {document:?}: {output:?}");
    }
}
