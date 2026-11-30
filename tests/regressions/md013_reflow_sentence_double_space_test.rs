//! MD013 `reflow-sentence-double-space`: keeping two spaces after sentences.
//!
//! Two spaces after a sentence mark its end apart from an abbreviation, a
//! convention some editors and authors rely on (see issue #294, which added
//! MD064's `allow-sentence-double-space` for the same convention). Reflow
//! used to rejoin every gap with one space, so wrapping a paragraph lost the
//! spacing. With `reflow-sentence-double-space = true`, reflow keeps two
//! spaces after the end of a sentence and writes two where a line break that
//! ends a sentence is joined; every other gap is still one space. Every test
//! here re-runs `check` on the formatted output with MD064's
//! `allow-sentence-double-space` on, so the two rules agree on the result.

use indoc::indoc;
use std::fs;
use std::path::Path;
use tempfile::TempDir;

/// Settings that reflow at 80 columns with the option on
const ON: &[&str] = &["MD013.reflow=true", "MD013.reflow-sentence-double-space=true"];

/// Run `rumdl fmt` on `content` with MD013 and MD064 enabled and the given
/// settings, then assert that `check` with the same settings is clean and
/// that formatting again changes nothing. Returns the formatted file.
fn fmt(dir: &Path, content: &str, settings: &[&str]) -> String {
    fmt_with_rules(dir, content, settings, "MD013,MD064")
}

fn fmt_with_rules(dir: &Path, content: &str, settings: &[&str], rules: &str) -> String {
    let file_path = dir.join("example.md");
    fs::write(&file_path, content).unwrap();

    let run = |args: &[&str]| {
        let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_rumdl"));
        command
            .args(args)
            .arg("--no-config")
            .arg("--no-cache")
            .arg("--enable")
            .arg(rules)
            .arg("-c")
            .arg("MD064.allow-sentence-double-space=true");
        for setting in settings {
            command.arg("-c").arg(setting);
        }
        command.arg(&file_path).output().expect("Failed to execute rumdl")
    };

    let output = run(&["fmt"]);
    let status = output.status.code();
    assert!(
        status == Some(0) || status == Some(1),
        "rumdl fmt should succeed, got status {status:?}; stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!stderr.contains("rule conflict loop"), "{stderr}");
    let formatted = fs::read_to_string(&file_path).unwrap();

    let output = run(&["check"]);
    assert_eq!(
        output.status.code(),
        Some(0),
        "fmt output must be clean under the same check settings; violations:\n{}\nformatted:\n{formatted}",
        String::from_utf8_lossy(&output.stdout)
    );

    let second = run(&["check", "--fix"]);
    assert!(second.status.success(), "{}", String::from_utf8_lossy(&second.stderr));
    assert_eq!(
        fs::read_to_string(&file_path).unwrap(),
        formatted,
        "a second fix pass must change nothing"
    );
    formatted
}

#[test]
fn test_two_spaces_after_a_sentence_stay_when_reflow_wraps_the_line() {
    let dir = TempDir::new().unwrap();
    let input = "The first sentence of this paragraph runs on for quite a while.  The second sentence follows two spaces later, and the line goes well past eighty columns.\n";
    let expected = indoc! {"
        The first sentence of this paragraph runs on for quite a while.  The second
        sentence follows two spaces later, and the line goes well past eighty columns.
    "};
    assert_eq!(fmt(dir.path(), input, ON), expected);
}

#[test]
fn test_a_line_break_that_ends_a_sentence_joins_with_two_spaces() {
    let dir = TempDir::new().unwrap();
    let input = indoc! {"
        A short first sentence.
        The second sentence is long enough that the whole paragraph needs to be reflowed to fit.
    "};
    let expected = indoc! {"
        A short first sentence.  The second sentence is long enough that the whole
        paragraph needs to be reflowed to fit.
    "};
    assert_eq!(fmt(dir.path(), input, ON), expected);
}

#[test]
fn test_other_gaps_still_become_one_space() {
    let dir = TempDir::new().unwrap();
    // A break after an abbreviation, two spaces mid-sentence, and two spaces
    // after an abbreviation are no sentence ends
    let input = indoc! {"
        Ask e.g.
        the maintainers about the  plan, and write  Dr.  Smith a note that runs well past the limit.
    "};
    let expected = indoc! {"
        Ask e.g. the maintainers about the plan, and write Dr. Smith a note that runs
        well past the limit.
    "};
    assert_eq!(fmt(dir.path(), input, ON), expected);
}

#[test]
fn test_every_gap_becomes_one_space_without_the_option() {
    let dir = TempDir::new().unwrap();
    let input = indoc! {"
        A short first sentence.
        The second sentence is long enough that the whole paragraph needs to be reflowed.  To fit.
    "};
    let expected = indoc! {"
        A short first sentence. The second sentence is long enough that the whole
        paragraph needs to be reflowed. To fit.
    "};
    assert_eq!(fmt(dir.path(), input, &["MD013.reflow=true"]), expected);
}

#[test]
fn test_a_sentence_that_ends_at_the_wrap_point_leaves_no_trailing_spaces() {
    let dir = TempDir::new().unwrap();
    // Trailing spaces would turn the line break into a hard break
    let input = "This line is built so that its first sentence ends right at the limit here.  Then a second sentence starts and keeps going for a good while longer.\n";
    let expected = indoc! {"
        This line is built so that its first sentence ends right at the limit here.
        Then a second sentence starts and keeps going for a good while longer.
    "};
    let formatted = fmt(dir.path(), input, ON);
    assert_eq!(formatted, expected);
    assert!(formatted.lines().all(|line| !line.ends_with(' ')));
}

#[test]
fn test_two_spaces_stay_before_a_link_that_follows_a_sentence() {
    let dir = TempDir::new().unwrap();
    let input = "Read the guide first.  [The guide](https://example.com/guide) explains everything you need to know about it.\n";
    let expected = indoc! {"
        Read the guide first.  [The guide](https://example.com/guide) explains
        everything you need to know about it.
    "};
    assert_eq!(fmt(dir.path(), input, ON), expected);
}

#[test]
fn test_sentence_pack_separates_packed_sentences_with_two_spaces() {
    let dir = TempDir::new().unwrap();
    let input = indoc! {"
        First sentence here.
        Second one.
        Third sentence that makes the paragraph longer than eighty columns, surely.
    "};
    let expected = indoc! {"
        First sentence here.  Second one.
        Third sentence that makes the paragraph longer than eighty columns, surely.
    "};
    let settings = [ON, &["MD013.reflow-mode=\"sentence-pack\""]].concat();
    assert_eq!(fmt(dir.path(), input, &settings), expected);
}

#[test]
fn test_normalize_mode_joins_sentences_with_two_spaces() {
    let dir = TempDir::new().unwrap();
    // Normalize joins short paragraphs and list items even when they fit, so
    // every sentence break is joined: kept two-space gaps stay two, broken
    // sentence ends become two, and a gap that ends no sentence stays one
    let input = indoc! {"
        Short one.  Short two.
        Short three, with e.g.
        an abbreviation.

        - First item sentence.
          Second item sentence.
    "};
    let expected = indoc! {"
        Short one.  Short two.  Short three, with e.g. an abbreviation.

        - First item sentence.  Second item sentence.
    "};
    let settings = [ON, &["MD013.reflow-mode=\"normalize\""]].concat();
    assert_eq!(fmt(dir.path(), input, &settings), expected);
}

#[test]
fn test_two_spaces_stay_after_a_sentence_that_ends_inside_emphasis() {
    let dir = TempDir::new().unwrap();
    let input = "**Built not to stall.**  The sounds of the next cue are opened and decoded early, so nothing ever waits on the disk.\n";
    let expected = indoc! {"
        **Built not to stall.**  The sounds of the next cue are opened and decoded
        early, so nothing ever waits on the disk.
    "};
    assert_eq!(fmt(dir.path(), input, ON), expected);
}

#[test]
fn test_a_line_break_after_a_sentence_that_ends_inside_emphasis_joins_with_two_spaces() {
    let dir = TempDir::new().unwrap();
    let input = indoc! {"
        **Built not to stall.**
        The sounds of the next cue are opened and decoded early, so nothing ever waits on the disk.
    "};
    let expected = indoc! {"
        **Built not to stall.**  The sounds of the next cue are opened and decoded
        early, so nothing ever waits on the disk.
    "};
    assert_eq!(fmt(dir.path(), input, ON), expected);
}

#[test]
fn test_emphasis_that_ends_no_sentence_still_takes_one_space() {
    let dir = TempDir::new().unwrap();
    // Italic, strong and strikethrough spans each end a sentence, while the
    // colon inside the last one ends none
    let input = "*First.*  Then __second!__  And ~~third?~~  Then **a note:**  this one runs on past the limit of eighty columns.\n";
    let expected = indoc! {"
        *First.*  Then __second!__  And ~~third?~~  Then **a note:** this one runs on
        past the limit of eighty columns.
    "};
    assert_eq!(fmt(dir.path(), input, ON), expected);
}

#[test]
fn sentence_spacing_uses_parsed_delimiters_on_one_line_and_across_breaks() {
    let dir = TempDir::new().unwrap();
    let settings = [ON, &["MD013.line-length=45"]].concat();
    for (first, second, expected) in [
        (
            "Use log.*",
            "to match backups.",
            "Use log.* to match backups. The paragraph\nmust wrap because of the configured narrow\nline length.\n",
        ),
        (
            "Ask John **A.**",
            "Smith for a copy.",
            "Ask John **A.** Smith for a copy. The\nparagraph must wrap because of the configured\nnarrow line length.\n",
        ),
        (
            "**Built\nto last.**",
            "The next sentence.",
            "**Built to last.**  The next sentence. The\nparagraph must wrap because of the configured\nnarrow line length.\n",
        ),
    ] {
        for gap in ["  ", "\n"] {
            let input =
                format!("{first}{gap}{second} The paragraph must wrap because of the configured narrow line length.\n");
            let output = fmt_with_rules(dir.path(), &input, &settings, "MD013");
            assert_eq!(output, expected, "{input}");
            let spans = |s: &str| {
                pulldown_cmark::Parser::new(s)
                    .filter_map(|e| match e {
                        pulldown_cmark::Event::End(
                            tag @ (pulldown_cmark::TagEnd::Strong | pulldown_cmark::TagEnd::Emphasis),
                        ) => Some(tag),
                        _ => None,
                    })
                    .collect::<Vec<_>>()
            };
            assert_eq!(spans(&input), spans(&output));
        }
    }
}

#[test]
fn sentence_spacing_md064_checks_literal_markers_and_formatted_initials() {
    let dir = TempDir::new().unwrap();
    let input = "Use log.*  to match. Ask John **A.**   Smith. **Built\nto last.**   Next.\n";
    let expected = "Use log.* to match. Ask John **A.** Smith. **Built\nto last.**  Next.\n";
    assert_eq!(fmt_with_rules(dir.path(), input, &[], "MD064"), expected);
}

#[test]
fn sentence_spacing_in_container_bodies() {
    let dir = TempDir::new().unwrap();
    for (flavor, before, after) in [("mkdocs", "!!! note\n\n", ""), ("mdx", "<Callout>\n", "</Callout>\n")] {
        let input = format!("{before}    **Built\n    to last.**   Next. Use log.*  to match.\n{after}");
        let expected = format!("{before}    **Built\n    to last.**  Next. Use log.* to match.\n{after}");
        let setting = format!("global.flavor=\"{flavor}\"");
        assert_eq!(fmt_with_rules(dir.path(), &input, &[&setting], "MD064"), expected);
    }
}

#[test]
fn sentence_spacing_across_a_wrap_preserves_emphasis_and_cjk_boundaries() {
    let dir = TempDir::new().unwrap();
    let long = "**This sentence is very long and wraps on the output lines until it ends.**  Next. The paragraph must wrap because of the configured narrow line length.\n";
    let settings = [ON, &["MD013.line-length=45"]].concat();
    let expected = "**This sentence is very long and wraps on the\noutput lines until it ends.**  Next. The\nparagraph must wrap because of the configured\nnarrow line length.\n";
    assert_eq!(fmt_with_rules(dir.path(), long, &settings, "MD013"), expected);
    for mode in ["normalize", "sentence-pack"] {
        let mode = format!("MD013.reflow-mode=\"{mode}\"");
        let settings = [ON, &["MD013.cjk-soft-break=\"join\"", &mode]].concat();
        let output = fmt_with_rules(dir.path(), "**完了。**\n次の文です。\n", &settings, "MD013");
        assert_eq!(output, "**完了。** 次の文です。\n");
        assert!(
            pulldown_cmark::Parser::new(&output)
                .any(|e| matches!(e, pulldown_cmark::Event::End(pulldown_cmark::TagEnd::Strong)))
        );
    }
}

#[test]
fn sentence_spacing_in_mdx_does_not_pair_delimiters_across_a_fence() {
    let dir = TempDir::new().unwrap();
    let input = "<Callout>\n    **unfinished\n\n    ```text\n    literal\n    ```\n\n    Done.**   Next. Two  words.\n</Callout>\n";
    let expected = input.replace("Done.**   Next. Two  words.", "Done.** Next. Two words.");
    assert_eq!(
        fmt_with_rules(dir.path(), input, &["global.flavor=\"mdx\""], "MD064"),
        expected
    );
}

#[test]
fn sentence_spacing_packs_markup_with_the_same_spelling_more_than_once() {
    let dir = TempDir::new().unwrap();
    let input = "**Done.**\nNext. Ask John **A.**\nSmith. **Done.**\nNext.\n";
    let settings = [ON, &["MD013.reflow-mode=\"sentence-pack\""]].concat();
    assert_eq!(
        fmt_with_rules(dir.path(), input, &settings, "MD013"),
        "**Done.**  Next.  Ask John **A.** Smith.  **Done.**  Next.\n"
    );
}

#[test]
fn sentence_spacing_limits_mkdocs_emphasis_to_its_container() {
    let dir = TempDir::new().unwrap();
    let settings = ["global.flavor=\"mkdocs\""];
    for (input, expected) in [
        (
            "!!! note \"~Use\"\n    log.~  to match backups.\n",
            "!!! note \"~Use\"\n    log.~ to match backups.\n",
        ),
        (
            "!!! note \"*Use\"\n    log.*  to match backups.\n",
            "!!! note \"*Use\"\n    log.* to match backups.\n",
        ),
        (
            "=== \"*Use\"\n    log.*  to match backups.\n",
            "=== \"*Use\"\n    log.* to match backups.\n",
        ),
        (
            "!!! note \"Use\"\n    *unfinished\nOutside.*  follows.\n",
            "!!! note \"Use\"\n    *unfinished\nOutside.* follows.\n",
        ),
        (
            "!!! note \"**Done.**   Next\"\n    **Built\n    to last.**   Next.\n",
            "!!! note \"**Done.**  Next\"\n    **Built\n    to last.**  Next.\n",
        ),
        (
            "!!! note \"Top\"\n    !!! tip \"Nested\"\n        **Inner.**   Next.\n    Shallow item.\n",
            "!!! note \"Top\"\n    !!! tip \"Nested\"\n        **Inner.**  Next.\n    Shallow item.\n",
        ),
    ] {
        assert_eq!(fmt_with_rules(dir.path(), input, &settings, "MD064"), expected);
    }
}

#[test]
fn sentence_spacing_respects_markdown_beside_jsx_tags() {
    let dir = TempDir::new().unwrap();
    let input = "<Callout>**Done.**   Next. Two  words.</Callout>\n\n<Callout>\n<Inner/> **Done.**   Next. Use log.*  to match.\n</Callout>\n";
    let expected = "<Callout>**Done.**  Next. Two words.</Callout>\n\n<Callout>\n<Inner/> **Done.**  Next. Use log.* to match.\n</Callout>\n";
    assert_eq!(
        fmt_with_rules(dir.path(), input, &["global.flavor=\"mdx\""], "MD064"),
        expected
    );
}

#[test]
fn sentence_spacing_follows_inline_jsx_across_a_soft_break() {
    let dir = TempDir::new().unwrap();
    let input = "<Callout>**Built\nto last.**   Next.</Callout>\n";
    let expected = "<Callout>**Built\nto last.**  Next.</Callout>\n";
    assert_eq!(
        fmt_with_rules(dir.path(), input, &["global.flavor=\"mdx\""], "MD064"),
        expected
    );
}

#[test]
fn sentence_spacing_uses_reference_definitions_during_wrapping() {
    let dir = TempDir::new().unwrap();
    for (mode, expected) in [
        (
            "default",
            "*Use [log.*] and finish.*  Next. The\nparagraph must wrap at the configured line\nlength.\n\n[log.*]: /help\n",
        ),
        (
            "sentence-pack",
            "*Use [log.*] and finish.*  Next.\nThe paragraph must wrap at the configured line length.\n\n[log.*]: /help\n",
        ),
    ] {
        let mode = format!("MD013.reflow-mode=\"{mode}\"");
        let settings = [ON, &["MD013.line-length=45", &mode]].concat();
        for gap in ["  ", "\n"] {
            let input = format!(
                "*Use [log.*] and finish.*{gap}Next. The paragraph must wrap at the configured line length.\n\n[log.*]: /help\n"
            );
            assert_eq!(fmt_with_rules(dir.path(), &input, &settings, "MD013"), expected);
        }
    }
}

#[test]
fn sentence_spacing_respects_delimiters_in_inline_extensions() {
    let dir = TempDir::new().unwrap();
    for mode in ["default", "normalize", "sentence-pack"] {
        let mode = format!("MD013.reflow-mode=\"{mode}\"");
        let settings = [ON, &["MD013.line-length=45", &mode]].concat();
        for (item, definitions, expected_gap) in [
            ("$log.*$", "", "  "),
            ("[[log.*]]", "", "  "),
            ("[^log.*]", "\n[^log.*]: A footnote.\n", "  "),
            ("$`$ [^log.*] $`$", "\n[^log.*]: A footnote.\n", "  "),
            ("[^log.*]", "", " "),
            (
                "[^a\u{00a0}b.*]",
                "\nA real reference [^a b.*].\n\n[^a b.*]: Footnote.\n",
                " ",
            ),
            ("[a\u{00a0}b.*]", "\n[a b.*]: /help\n", " "),
            ("~log.*~", "", " "),
        ] {
            for gap in ["  ", "\n"] {
                let input = format!(
                    "*Use {item} and finish.*{gap}Next. The paragraph must wrap at the configured line length.\n{definitions}"
                );
                let output = fmt_with_rules(dir.path(), &input, &settings, "MD013");
                assert!(
                    output.contains(&format!("finish.*{expected_gap}Next.")),
                    "{input:?}: {output:?}"
                );
            }
        }
    }
}

#[test]
fn sentence_spacing_preserves_inline_jsx_in_recovery() {
    let dir = TempDir::new().unwrap();
    for (input, expected) in [
        (
            "<Callout>\n*Use [log.*] and finish.*   Next.\n</Callout>\n\n> [log.*]:\n> /help\n\n<Unclosed>\n",
            "<Callout>\n*Use [log.*] and finish.*  Next.\n</Callout>\n\n> [log.*]:\n> /help\n\n<Unclosed>\n",
        ),
        (
            "<Callout>\n*Use [a\\] log.*] and finish.*   Next.\n</Callout>\n\n> [A\\] LOG.*]:\n> /help\n\n<Unclosed>\n",
            "<Callout>\n*Use [a\\] log.*] and finish.*  Next.\n</Callout>\n\n> [A\\] LOG.*]:\n> /help\n\n<Unclosed>\n",
        ),
        (
            "<Callout>\n*Use [log.*] and finish.*   Next.\n</Callout>\n\n[log.*]: /help\n\n<Unclosed>\n",
            "<Callout>\n*Use [log.*] and finish.*  Next.\n</Callout>\n\n[log.*]: /help\n\n<Unclosed>\n",
        ),
        (
            "<Callout>\n*Use [^log.*] and finish.*   Next.\n</Callout>\n\n[^log.*]: A footnote.\n\n<Unclosed>\n",
            "<Callout>\n*Use [^log.*] and finish.*  Next.\n</Callout>\n\n[^log.*]: A footnote.\n\n<Unclosed>\n",
        ),
        (
            "<Callout>\n*Use [log.*][STRASSE] and finish.*   Next.\n</Callout>\n\n[Straße]: /help\n\n<Unclosed>\n",
            "<Callout>\n*Use [log.*][STRASSE] and finish.*  Next.\n</Callout>\n\n[Straße]: /help\n\n<Unclosed>\n",
        ),
        (
            "<Tabs>\n<Tab>**Start</Tab>\ndone.**   Next.\n</Tabs>\n\n<Unclosed>\n",
            "<Tabs>\n<Tab>**Start</Tab>\ndone.** Next.\n</Tabs>\n\n<Unclosed>\n",
        ),
        (
            "<Tabs>\n<Tab>\n**Start\n</Tab><Tab>\ndone.**   Next.\n</Tab>\n</Tabs>\n\n<Unclosed>\n",
            "<Tabs>\n<Tab>\n**Start\n</Tab><Tab>\ndone.** Next.\n</Tab>\n</Tabs>\n\n<Unclosed>\n",
        ),
        (
            "<Tabs>\n<Tab>\n**Start\n</Tab><Tab>more\ndone.**   Next.\n</Tab>\n</Tabs>\n\n<Unclosed>\n",
            "<Tabs>\n<Tab>\n**Start\n</Tab><Tab>more\ndone.** Next.\n</Tab>\n</Tabs>\n\n<Unclosed>\n",
        ),
        (
            "<Callout>\n<Inner/> **Done.**   Next. Use log.*  here.\n</Callout>\n\n<Unclosed>\n",
            "<Callout>\n<Inner/> **Done.**  Next. Use log.* here.\n</Callout>\n\n<Unclosed>\n",
        ),
        (
            "<Callout>**Built\nto last.**   Next.</Callout>\n\n<Unclosed>\n",
            "<Callout>**Built\nto last.**  Next.</Callout>\n\n<Unclosed>\n",
        ),
    ] {
        assert_eq!(
            fmt_with_rules(dir.path(), input, &["global.flavor=\"mdx\""], "MD064"),
            expected
        );
    }
}

#[test]
fn sentence_spacing_keeps_a_sentence_ending_in_a_symbol() {
    let dir = TempDir::new().unwrap();
    let cases = [
        ("**Use C++.**", "  "),
        ("Use C++.", "  "),
        ("Learn C#.", "  "),
        ("It reached 95%.", "  "),
        ("Use ++.", "  "),
        ("See src/.", "  "),
        ("It shipped 🎉.", "  "),
        ("Try cafe\u{301}.", "  "),
        (r"Use a literal backslash\\.", "  "),
        ("Use .", " "),
        ("Use ..", " "),
        (r"Use **C++\.**", " "),
    ];
    let mut input = String::new();
    let mut expected = String::new();
    for (sentence, gap) in cases {
        if !input.is_empty() {
            input.push('\n');
            expected.push('\n');
        }
        input.push_str(&format!("{sentence}\nNext sentence.\n"));
        expected.push_str(&format!("{sentence}{gap}Next sentence.\n"));
    }
    for mode in ["sentence-pack", "normalize"] {
        let mode = format!("MD013.reflow-mode=\"{mode}\"");
        let settings = [ON, &[mode.as_str()]].concat();
        for rules in ["MD013,MD064", "MD013"] {
            assert_eq!(
                fmt_with_rules(dir.path(), &input, &settings, rules),
                expected,
                "{rules}, {mode}"
            );
        }
    }
}

#[test]
fn sentence_spacing_keeps_mkdocs_continuation_indent() {
    let dir = TempDir::new().unwrap();
    let input = "!!! note\n      **Built\n    to last.**   Next. Two  words.\n";
    let expected = "!!! note\n      **Built\n    to last.**  Next. Two words.\n";
    assert_eq!(
        fmt_with_rules(dir.path(), input, &["global.flavor=\"mkdocs\""], "MD064"),
        expected
    );
}

#[test]
fn sentence_spacing_resumes_list_prose_after_a_mkdocs_fence() {
    let dir = TempDir::new().unwrap();
    for header in ["!!! note", "=== \"Tab\""] {
        let source = format!(
            "{header}\n    - item\n\n        ```text\n        !!! tip\n        **In code.**   Keep.\n        ```\n\n        **Done.**   Next.\n\n    Outer **para.**   More.\n"
        );
        let expected = source
            .replace("Done.**   Next.", "Done.**  Next.")
            .replace("para.**   More.", "para.**  More.");
        assert_eq!(
            fmt_with_rules(dir.path(), &source, &["global.flavor=\"mkdocs\""], "MD064"),
            expected
        );
    }
}
