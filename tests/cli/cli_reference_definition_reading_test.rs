//! A link reference definition is read the way the parser reads it: trailing
//! whitespace, a title that closes on a later line, an indented `>` run as the
//! destination, and what an inline link's text does or does not use.
//!
//! Every fixture is checked against pulldown-cmark first, and the expectation
//! for the binary is derived from what the parser read, so a fixture the parser
//! disagrees with fails before the binary runs.

use pulldown_cmark::{Event, LinkType, Parser, Tag};
use std::fs;
use std::process::Command;
use tempfile::tempdir;

/// Wrap `body` (lines) in a container; every line gets the container prefix.
fn wrap(kind: &str, body: &str) -> String {
    let lines: Vec<&str> = body.split('\n').collect();
    let (first, rest) = match kind {
        "plain" => ("", ""),
        "list" => ("- ", "  "),
        "ordered" => ("1. ", "   "),
        "quote" => ("> ", "> "),
        "nested" => ("> - ", ">   "),
        other => panic!("unknown container {other}"),
    };
    lines
        .iter()
        .enumerate()
        .map(|(i, line)| {
            let prefix = if i == 0 { first } else { rest };
            if line.is_empty() && !prefix.trim().is_empty() {
                prefix.trim_end().to_string()
            } else {
                format!("{prefix}{line}")
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

const KINDS: &[&str] = &["plain", "list", "ordered", "quote", "nested"];

/// (destination, title) of every definition the parser lists, by label.
fn oracle(document: &str) -> Vec<(String, String, Option<String>)> {
    let options = rumdl_lib::utils::rumdl_parser_options_for(document);
    let parser = Parser::new_ext(document, options);
    let mut found: Vec<(String, String, Option<String>)> = parser
        .reference_definitions()
        .iter()
        .map(|(label, def)| {
            (
                label.to_string(),
                def.dest.to_string(),
                def.title.as_ref().map(|t| t.to_string()),
            )
        })
        .collect();
    found.sort();
    found
}

fn run(args: &[&str], document: &str, config: Option<&str>) -> (String, String, Option<i32>) {
    let dir = tempdir().unwrap();
    let path = dir.path().join("doc.md");
    fs::write(&path, document).unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_rumdl"));
    command.current_dir(dir.path());
    if let Some(config) = config {
        fs::write(dir.path().join(".rumdl.toml"), config).unwrap();
        command.args(args).args(["--no-cache"]);
    } else {
        command.args(args).args(["--isolated", "--no-cache"]);
    }
    let output = command.arg("doc.md").output().expect("run rumdl");
    (
        String::from_utf8(output.stdout).unwrap(),
        fs::read_to_string(&path).unwrap(),
        output.status.code(),
    )
}

/// Lines of MD053 warnings.
fn md053_lines(document: &str) -> Vec<usize> {
    let (stdout, _, code) = run(&["check", "--enable", "MD053"], document, None);
    assert!(matches!(code, Some(0 | 1)), "rumdl failed on {document:?}");
    let mut lines: Vec<usize> = stdout
        .lines()
        .filter_map(|l| {
            let (_, rest) = l.split_once("doc.md:")?;
            let (pos, msg) = rest.split_once(": [MD053] ")?;
            msg.starts_with("Unused link/image reference")
                .then(|| pos.split(':').next().unwrap().parse().ok())
                .flatten()
        })
        .collect();
    lines.sort();
    lines
}

/// Definition bodies the parser reads; each is unused and must warn once.
const READ: &[&str] = &[
    "[u]: /url  ",
    "[u]: /url\t",
    "[u]: /url \"t\"  ",
    "[u]: <a b>  ",
    "[u]: /url \"title\nmore\"",
    "[u]: /url\n\"title\nmore\"",
    "[u]: /url\n\"title\nmore\"  ",
    "[u]:\n    >>",
    "[u]:\n    >",
    "[u]:\n    >> \"t\"",
];

/// Bodies the parser does not read as a definition; no warning.
const NOT_READ: &[&str] = &["[u]:\n>>", "[u]:\n >>", "[u]: /url \"t\"\u{a0}"];

#[test]
fn definitions_the_parser_reads_are_judged_in_every_container() {
    let mut failures = Vec::new();
    for kind in KINDS {
        for body in READ {
            let document = format!("# T\n\n{}\n", wrap(kind, body));
            let defs = oracle(&document);
            if defs.len() != 1 {
                failures.push(format!("oracle disagrees with the fixture {document:?}: {defs:?}"));
                continue;
            }
            let got = md053_lines(&document);
            if got != vec![3] {
                failures.push(format!("{document:?}: expected one warning at line 3, got {got:?}"));
            }
        }
    }
    assert!(
        failures.is_empty(),
        "{} failures:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

#[test]
fn text_the_parser_does_not_read_as_a_definition_is_not_judged() {
    let mut failures = Vec::new();
    for kind in KINDS {
        for body in NOT_READ {
            let document = format!("# T\n\n{}\n", wrap(kind, body));
            let defs = oracle(&document);
            // A definition-looking line that is paragraph text in the oracle
            // must not warn; the one NBSP row is a definition in no container.
            if !defs.is_empty() {
                continue;
            }
            let got = md053_lines(&document);
            if !got.is_empty() {
                failures.push(format!("{document:?}: expected no warning, got {got:?}"));
            }
        }
    }
    assert!(
        failures.is_empty(),
        "{} failures:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

#[test]
fn harness_sees_a_warning_and_its_absence() {
    assert_eq!(md053_lines("# T\n\n[u]: /url\n"), vec![3]);
    assert!(md053_lines("# T\n\n[u]: /url\n\nSee [u].\n").is_empty());
}

#[test]
fn a_shortcut_inside_an_inline_link_text_is_not_a_usage() {
    for kind in KINDS {
        let body = wrap(kind, "See [foo](/else).");
        let document = format!("# T\n\n{body}\n\n[foo]: /target\n");
        let defs = oracle(&document);
        assert_eq!(defs.len(), 1, "{document:?}");
        let links = Parser::new_ext(&document, rumdl_lib::utils::rumdl_parser_options_for(&document))
            .filter(|e| matches!(e, Event::Start(Tag::Link { link_type: LinkType::Inline, dest_url, .. }) if &**dest_url == "/else"))
            .count();
        assert_eq!(links, 1, "the parser reads one inline link: {document:?}");
        assert_eq!(md053_lines(&document).len(), 1, "[foo] is unused: {document:?}");
    }
    for usage in ["See [foo] (x).", "See [foo](not closed", "See [foo](a b)."] {
        let document = format!("# T\n\n{usage}\n\n[foo]: /target\n");
        assert!(md053_lines(&document).is_empty(), "{document:?} is a usage");
    }
}

#[test]
fn md009_still_reports_and_fixes_trailing_spaces_on_a_definition() {
    let document = "# T\n\n[u]: /url   \n\nSee [u].\n";
    let (stdout, _, _) = run(&["check", "--enable", "MD009"], document, None);
    assert!(stdout.contains("[MD009]") && stdout.contains("doc.md:3:"), "{stdout}");
    let (_, fixed, _) = run(&["check", "--fix", "--enable", "MD009"], document, None);
    assert_eq!(fixed, "# T\n\n[u]: /url\n\nSee [u].\n");
}

fn md054_inline_false(document: &str) -> String {
    let (_, fixed, _) = run(
        &["check", "--fix", "--enable", "MD054"],
        document,
        Some("[MD054]\ninline = false\n"),
    );
    fixed
}

/// (destination, title) of every link in the document, in order.
fn links(document: &str) -> Vec<(String, String)> {
    Parser::new_ext(document, rumdl_lib::utils::rumdl_parser_options_for(document))
        .filter_map(|e| match e {
            Event::Start(Tag::Link { dest_url, title, .. }) => Some((dest_url.to_string(), title.to_string())),
            _ => None,
        })
        .collect()
}

#[test]
fn md057_compacts_image_destinations_and_keeps_reference_labels() {
    let input = concat!(
        "![./doc.md](./doc.md \"./doc.md\")\n\n",
        "![alt][./doc.md] ![./doc.md] ![./doc.md][]\n\n",
        "[./doc.md]: ./doc.md\n"
    );
    let expected = input
        .replace("](./doc.md ", "](doc.md ")
        .replace("]: ./doc.md", "]: doc.md");
    for args in [
        &["fmt", "--enable", "MD057"][..],
        &["check", "--fix", "--enable", "MD057"][..],
    ] {
        let mut source = input.to_owned();
        for _ in 0..2 {
            let (_, fixed, status) = run(args, &source, Some("[MD057]\ncompact-paths = true\n"));
            assert_eq!(status, Some(0), "{args:?} {fixed}");
            assert_eq!(fixed, expected);
            assert_eq!(
                Parser::new(&fixed)
                    .filter(|e| matches!(e, Event::Start(Tag::Image { .. })))
                    .count(),
                4
            );
            source = fixed;
        }
    }
}

#[test]
fn md054_keeps_literal_brackets_in_commonmark_and_extended_markdown() {
    let input = "[a](guide.md) and [[a]] and $[A-2]$ and `[a-3]`.\n";
    let expected = "[a][a-3] and [[a]] and $[A-2]$ and `[a-3]`.\n\n[a-3]: guide.md\n";
    for args in [
        &["fmt", "--enable", "MD054"][..],
        &["check", "--fix", "--enable", "MD054"][..],
    ] {
        let mut source = input.to_owned();
        for _ in 0..2 {
            let (_, fixed, status) = run(args, &source, Some("[MD054]\ninline = false\n"));
            assert_eq!(status, Some(0), "{args:?} {fixed}");
            assert_eq!(links(&fixed), links(input));
            assert_eq!(
                Parser::new(&fixed)
                    .filter(|e| matches!(e, Event::Start(Tag::Link { .. })))
                    .count(),
                1,
                "{fixed}"
            );
            assert_eq!(fixed, expected);
            source = fixed;
        }
    }
}

#[test]
fn md054_keeps_code_brackets_in_image_descriptions() {
    for bracket in ["[", "]"] {
        let input = format!("![see `{bracket}`](img.png)\n");
        let expected = format!("![see `{bracket}`][see]\n\n[see]: img.png\n");
        assert_eq!(code_literals(&input), [bracket]);
        for args in [
            &["fmt", "--enable", "MD054"][..],
            &["check", "--fix", "--enable", "MD054"][..],
        ] {
            let mut source = input.clone();
            for _ in 0..2 {
                let (_, fixed, status) = run(args, &source, Some("[MD054]\ninline = false\n"));
                assert_eq!(status, Some(0), "{args:?} {fixed}");
                assert_eq!(code_literals(&fixed), [bracket], "{fixed}");
                assert_eq!(fixed, expected);
                source = fixed;
            }
        }
    }
}

fn code_literals(source: &str) -> Vec<String> {
    Parser::new(source)
        .filter_map(|event| match event {
            Event::Code(code) => Some(code.into_string()),
            _ => None,
        })
        .collect()
}

#[test]
fn md054_keeps_code_examples_without_reserving_their_labels() {
    let settings = "[MD054]\ninline = false\npreferred-style = \"full\"\n";
    for prefix in ["", "!"] {
        let example = format!("> - $x`a$ {prefix}[a](u)`");
        let input = format!("{example} and [a](v)\n");
        let expected = format!("{example} and [a][a]\n\n[a]: v\n");
        let code = code_literals(&input);
        assert_eq!(code, [format!("a$ {prefix}[a](u)")]);
        for args in [
            &["fmt", "--enable", "MD054"][..],
            &["check", "--fix", "--enable", "MD054"][..],
        ] {
            let mut source = input.clone();
            for _ in 0..2 {
                let (_, fixed, status) = run(args, &source, Some(settings));
                assert_eq!(status, Some(0), "{args:?} {fixed}");
                assert_eq!(code_literals(&fixed), code);
                assert_eq!(fixed, expected);
                source = fixed;
            }
        }
    }
}

#[test]
fn md054_mkdocs_preserves_literal_images_and_converts_prose() {
    for (before, after) in [
        ("<div markdown=\"1\">\n`![a](u)` and ", "\n</div>"),
        ("!!! note\n\n    [x]( u 'see ![a](u)') and ", ""),
        ("=== \"Tab\"\n\n    [x]( u 'see ![a](u)') and ", ""),
    ] {
        let input = format!("{before}![a](v){after}\n");
        let expected = format!("{before}![a][a]{after}\n\n[a]: v\n");
        for args in [
            &["fmt", "--flavor", "mkdocs", "--enable", "MD054"][..],
            &["check", "--fix", "--flavor", "mkdocs", "--enable", "MD054"][..],
        ] {
            let mut source = input.clone();
            for _ in 0..2 {
                let (_, fixed, status) = run(args, &source, Some("[MD054]\ninline = false\n"));
                assert_eq!(status, Some(0), "{args:?} {fixed}");
                assert_eq!(fixed, expected, "{args:?}");
                source = fixed;
            }
        }
    }
}

#[test]
fn md054_mkdocs_keeps_nested_parentheses_in_the_destination() {
    for (input, expected) in [
        ("[x](foo![other](u))", "[x][x]\n\n[x]: foo![other](u)"),
        ("![x](a(b))", "![x][x]\n\n[x]: a(b)"),
    ] {
        let (_, fixed, status) = run(
            &["fmt", "--flavor", "mkdocs", "--enable", "MD054"],
            &format!("!!! note\n\n    {input}\n"),
            Some("[MD054]\ninline = false\n"),
        );
        assert_eq!(status, Some(0));
        assert_eq!(fixed, format!("!!! note\n\n    {expected}\n"));
    }
}

#[test]
fn md054_fix_keeps_every_link_destination_and_title() {
    let cases = [
        // A multi-line titled definition must not attach its title to an untitled link.
        "[u]: /url \"title\n  more\"\n\nSee [text](/url).\n",
        "[u]: /url\n  \"title\n  more\"\n\nSee [text](/url).\n",
        // Decoded destinations differ although the spellings nest.
        "[a]: /one&amp;two\n\nSee [x](/one&amp;amp;two).\n",
        // Decoded destinations are equal: reuse is allowed and must stay faithful.
        "[a]: /one&amp;two\n\nSee [x](/one&two).\n",
        // The identical title is reused.
        "[u]: /url\n  \"title\n  more\"\n\nSee [text](/url \"title\nmore\").\n",
    ];
    for kind in ["plain", "quote", "list"] {
        for case in cases {
            let (def, rest) = case.split_once("\n\n").unwrap();
            let document = format!("{}\n\n{}", wrap(kind, def), rest);
            let before = links(&document);
            let fixed = md054_inline_false(&document);
            let after = links(&fixed);
            assert_eq!(
                before, after,
                "link targets changed.\nbefore: {document:?}\nafter: {fixed:?}"
            );
            assert_eq!(md054_inline_false(&fixed), fixed, "not idempotent: {document:?}");
        }
    }
}

#[test]
fn md054_fix_reuses_a_definition_with_the_same_decoded_destination() {
    let fixed = md054_inline_false("[a]: /one&amp;two\n\nSee [x](/one&two).\n");
    assert_eq!(fixed, "[a]: /one&amp;two\n\nSee [x][a].\n");
}
