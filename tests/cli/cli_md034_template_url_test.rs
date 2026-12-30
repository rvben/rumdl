//! MD034 must not report a link destination that holds template markup.
//!
//! Hugo/Quarto shortcodes and Jinja regions contain spaces, which keeps the
//! Markdown parser from reading `[text](https://host/{{< meta slug >}})` as a
//! link even though the template is expanded before the document is parsed.
//! Every case runs the real binary on `.qmd` and `.md` input.

use std::fs;
use std::process::Command;
use tempfile::tempdir;

/// The MD034 lines of `rumdl check` (rule name, message), and the file after
/// `rumdl check --fix` run twice.
struct Run {
    findings: Vec<String>,
    fixed_once: String,
    fixed_twice: String,
}

fn rumdl(args: &[&str], path: &std::path::Path) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
        .args(["check", "--isolated", "--no-cache", "--enable", "MD034"])
        .args(args)
        .arg(path)
        .output()
        .expect("run rumdl");
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn run(extension: &str, content: &str) -> Run {
    let dir = tempdir().unwrap();
    let path = dir.path().join(format!("doc.{extension}"));
    fs::write(&path, content).unwrap();
    let findings = rumdl(&[], &path)
        .lines()
        .filter(|line| line.contains("[MD034]"))
        .map(|line| line.split_once("doc.").map_or(line, |(_, rest)| rest).to_string())
        .collect();
    rumdl(&["--fix"], &path);
    let fixed_once = fs::read_to_string(&path).unwrap();
    rumdl(&["--fix"], &path);
    let fixed_twice = fs::read_to_string(&path).unwrap();
    Run {
        findings,
        fixed_once,
        fixed_twice,
    }
}

const REPORTER_DOCUMENT: &str = "---
title: Doc
talk-slug: my-talk
---

- [Slides](https://example.org/{{< meta talk-slug >}})
- <https://example.org/{{< meta talk-slug >}}>
";

#[test]
fn formatted_template_links_need_only_the_source_parse() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("links.md");
    for (suffix, status, parses) in [
        ("", 0, 1),
        (" https://bare.example", 1, 2),
        (" user@example.org", 1, 2),
        (" www.example.org", 1, 2),
    ] {
        fs::write(
            &path,
            format!("{REPORTER_DOCUMENT}\n[Doc](https://example.org/{{{{ page }}}}){suffix}\n"),
        )
        .unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
            .env("RUMDL_PROFILE_QUADRATIC", "1")
            .args(["check", "--isolated", "--no-cache", "--enable", "MD034"])
            .arg(&path)
            .output()
            .unwrap();
        let log = String::from_utf8(output.stderr).unwrap();
        let report = String::from_utf8(output.stdout).unwrap();
        assert_eq!(output.status.code(), Some(status), "{report}\n{log}");
        assert_eq!(
            report.matches("[MD034]").count(),
            usize::from(!suffix.is_empty()),
            "{report}"
        );
        assert_eq!(
            log.matches("[PROFILE] Source lines & markers:").count(),
            parses,
            "{suffix}"
        );
    }
}

#[test]
fn reporter_document_has_no_findings_and_is_not_rewritten() {
    for extension in ["qmd", "md"] {
        let run = run(extension, REPORTER_DOCUMENT);
        assert!(run.findings.is_empty(), "{extension}: {:?}", run.findings);
        assert_eq!(run.fixed_once, REPORTER_DOCUMENT, "{extension}");
        assert_eq!(run.fixed_twice, REPORTER_DOCUMENT, "{extension}");
    }
}

const DESTINATIONS: &str = "# Doc

[Slides](https://example.org/{{< meta talk-slug >}})

[Ref](https://example.org/{{< meta slug >}}/page \"Title\")

![Img](https://example.org/{{< meta img >}}.png)

[ref]: https://example.org/{{< meta talk-slug >}}

[A](https://example.org/{{ page.slug }})

[C](https://example.org/{% raw %}x{% endraw %})

[Multi](https://example.org/{{< a x >}}/mid/{{< b y >}}.html)

> - [Quoted](https://example.org/{{< meta talk-slug >}})

1. [Ordered](https://example.org/{{% meta talk-slug %}})

- [Nested](https://example.org/{{< meta talk-slug >}})
  - [Deeper](https://example.org/{{< meta talk-slug >}})
";

#[test]
fn template_destinations_are_not_reported_or_rewritten() {
    for extension in ["qmd", "md"] {
        let run = run(extension, DESTINATIONS);
        assert!(run.findings.is_empty(), "{extension}: {:?}", run.findings);
        assert_eq!(run.fixed_once, DESTINATIONS, "{extension}");
        assert_eq!(run.fixed_twice, DESTINATIONS, "{extension}");
    }
}

#[test]
fn template_url_in_prose_is_reported_whole_and_left_alone() {
    let content = "# Doc

Text https://example.org/{{< meta x >}} bare.

Text https://example.org/{{ page.slug }}/a/{{ page.id }}.html bare.
";
    for extension in ["qmd", "md"] {
        let run = run(extension, content);
        assert_eq!(run.findings.len(), 2, "{extension}: {:?}", run.findings);
        assert!(
            run.findings[0].contains("'https://example.org/{{< meta x >}}'"),
            "{extension}: {:?}",
            run.findings
        );
        assert!(
            run.findings[1].contains("'https://example.org/{{ page.slug }}/a/{{ page.id }}.html'"),
            "{extension}: {:?}",
            run.findings
        );
        assert_eq!(run.fixed_once, content, "{extension}: a templated URL has no fix");
        assert_eq!(run.fixed_twice, content, "{extension}");
    }
}

#[test]
fn plain_bare_url_beside_a_template_is_still_reported_and_fixed() {
    let content = "# Doc

See https://example.org/plain and [Slides](https://example.org/{{< meta talk-slug >}}).
";
    for extension in ["qmd", "md"] {
        let run = run(extension, content);
        assert_eq!(run.findings.len(), 1, "{extension}: {:?}", run.findings);
        assert!(run.findings[0].contains("'https://example.org/plain'"), "{extension}");
        let expected = content.replace("See https://example.org/plain", "See <https://example.org/plain>");
        assert_eq!(run.fixed_once, expected, "{extension}");
        assert_eq!(run.fixed_twice, expected, "{extension}");
    }
}
