use std::{fs, process::Command};

fn assert_reflow(input: &str, expected: &str, mode: &str, extra: &[&str]) {
    assert_reflows(&[(input, expected)], mode, extra);
}

fn assert_reflows(cases: &[(impl AsRef<str>, impl AsRef<str>)], mode: &str, extra: &[&str]) {
    assert!(!cases.is_empty());
    for args in [vec!["fmt"], vec!["check", "--fix"]] {
        let dir = tempfile::tempdir().unwrap();
        let paths: Vec<_> = cases
            .iter()
            .enumerate()
            .map(|(i, (input, _))| {
                let path = dir.path().join(format!("doc{i}.md"));
                fs::write(&path, input.as_ref()).unwrap();
                path
            })
            .collect();
        for _ in 0..2 {
            let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
                .args(&args)
                .args([
                    "--isolated",
                    "--no-cache",
                    "--enable",
                    "MD013",
                    "-c",
                    "MD013.reflow=true",
                    "-c",
                    "MD013.line-length=0",
                    "-c",
                    &format!("MD013.reflow-mode=\"{mode}\""),
                ])
                .args(extra)
                .args(&paths)
                .output()
                .unwrap();
            assert!(output.status.success(), "{args:?}: {output:?}");
            for (path, (input, expected)) in paths.iter().zip(cases) {
                assert_eq!(
                    fs::read_to_string(path).unwrap(),
                    expected.as_ref(),
                    "{mode} {args:?} {:?}",
                    input.as_ref()
                );
            }
        }
    }
}

#[test]
fn common_abbreviations_survive_all_sentence_modes() {
    for mode in ["sentence-per-line", "sentence-pack", "semantic-line-breaks"] {
        let input = "Capt. Smith used approx. 6.5% of the material in eq. 4.\n";
        assert_reflow(input, input, mode, &[]);
    }
    assert_reflow(
        "Col. Smith reviewed it. Lt. Jones agreed.\n",
        "Col. Smith reviewed it.\nLt. Jones agreed.\n",
        "sentence-per-line",
        &[],
    );
    assert_reflow(
        "See approx.\n6.5% in eq. 4.\n",
        "See approx. 6.5% in eq. 4.\n",
        "sentence-per-line",
        &[],
    );
}

#[test]
fn sentence_final_units_and_custom_abbreviations_keep_their_meaning() {
    assert_reflow(
        "The font is 12 pt. We kept it.\n",
        "The font is 12 pt.\nWe kept it.\n",
        "sentence-per-line",
        &[],
    );
    let input = "Read pt. Four next.\n";
    assert_reflow(
        input,
        input,
        "sentence-per-line",
        &["-c", "MD013.abbreviations=[\"pt\"]"],
    );
}

#[test]
fn reference_abbreviations_share_sentence_spacing_semantics() {
    for (input, expected) in [
        (
            "See p.  12, approx.  6.5, and Col.  Smith.\n",
            "See p. 12, approx. 6.5, and Col. Smith.\n",
        ),
        (
            "The symbol is p.  Next sentence.\n",
            "The symbol is p.  Next sentence.\n",
        ),
        ("We are in CA.  Next sentence.\n", "We are in CA.  Next sentence.\n"),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("doc.md");
        fs::write(&path, input).unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
            .args([
                "check",
                "--fix",
                "--isolated",
                "--no-cache",
                "--enable",
                "MD064",
                "-c",
                "MD064.allow-sentence-double-space=true",
            ])
            .arg(&path)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        assert_eq!(fs::read_to_string(&path).unwrap(), expected);
    }
}

#[test]
fn numbered_abbreviations_keep_formatted_numbers_on_the_same_sentence() {
    let mut cases = Vec::new();
    for number in ["12", "*12*", "**12**", "`12`", "[12](https://example.com)"] {
        for separator in [" ", "\n"] {
            let input = format!("First sentence. See p.{separator}{number} for details.\n");
            let expected = format!("First sentence.\nSee p. {number} for details.\n");
            cases.push((input, expected));
        }
    }
    assert_reflows(&cases, "sentence-per-line", &[]);
}

/// Paragraph text with every soft break read as a space: reflow may move line
/// breaks but never changes this, so it is the structure oracle for the cases
/// below.
fn paragraph_texts(content: &str) -> Vec<String> {
    use pulldown_cmark::{Event, Parser, TagEnd};
    let mut paragraphs = Vec::new();
    let mut text = String::new();
    for event in Parser::new(content) {
        match event {
            Event::Text(t) | Event::Code(t) => text.push_str(&t),
            Event::SoftBreak => text.push(' '),
            Event::End(TagEnd::Paragraph) => paragraphs.push(std::mem::take(&mut text)),
            _ => {}
        }
    }
    paragraphs
}

const SENTENCE_MODES: [&str; 2] = ["sentence-per-line", "semantic-line-breaks"];

#[test]
fn all_caps_acronyms_do_not_match_default_abbreviations() {
    // MUST_KEEP: a sentence ending in an acronym that spells a default
    // abbreviation keeps its line break.
    let mut cases = Vec::new();
    for ending in ["MR", "MRs", "MRS", "NO", "DR", "ST", "VS", "AL", "FIG"] {
        let input = format!("Open an {ending}.\nThen wait for review.\n");
        cases.push((input.clone(), input));
    }
    let issue = "# Test\n\nOpen an MR.\nThen wait for review.\n\nI opened two MRs.\nBoth passed.\n";
    cases.push((issue.to_owned(), issue.to_owned()));
    for mode in SENTENCE_MODES {
        assert_reflows(&cases, mode, &[]);
    }
    // A sentence break after the acronym is a break when the source has a space too.
    assert_reflow(
        "Open an MR. Then wait.\n",
        "Open an MR.\nThen wait.\n",
        "sentence-per-line",
        &[],
    );
}

#[test]
fn mixed_case_and_lowercase_forms_still_match_default_abbreviations() {
    // MUST_FIX control: these are abbreviations, so the hard-wrapped
    // continuation is joined; if the acronym rule were too wide they would stay split.
    let cases = [
        ("Ask Mr.\nSmith about it.\n", "Ask Mr. Smith about it.\n"),
        ("Ask mr.\nsmith about it.\n", "Ask mr. smith about it.\n"),
        ("Ask Mrs.\nSmith about it.\n", "Ask Mrs. Smith about it.\n"),
        ("Ask Dr.\nSmith about it.\n", "Ask Dr. Smith about it.\n"),
        ("See Fig.\n3 for details.\n", "See Fig. 3 for details.\n"),
        ("Compare A vs.\nB here.\n", "Compare A vs. B here.\n"),
        ("Use e.g.\nthis one.\n", "Use e.g. this one.\n"),
        ("Use E.G.\nthis one.\n", "Use E.G. this one.\n"),
        ("Use I.E.\nthis one.\n", "Use I.E. this one.\n"),
    ];
    for mode in SENTENCE_MODES {
        assert_reflows(&cases, mode, &[]);
    }
}

#[test]
fn custom_abbreviations_keep_case_insensitive_matching() {
    // A user entry makes `MR.` an abbreviation again, so the next line is joined.
    let cases = [
        "Open an MR.\nThen wait.\n",
        "Open an mr.\nThen wait.\n",
        "Open an Mr.\nThen wait.\n",
    ]
    .map(|input| {
        let expected = input.replacen(".\n", ". ", 1);
        (input, expected)
    });
    for mode in SENTENCE_MODES {
        assert_reflows(&cases, mode, &["-c", "MD013.abbreviations=[\"MR\"]"]);
    }
    // A user entry restores the abbreviation reading of an all-caps title.
    assert_reflow(
        "Ask DR.\nSmith about it.\n",
        "Ask DR. Smith about it.\n",
        "sentence-per-line",
        &["-c", "MD013.abbreviations=[\"dr\"]"],
    );
    // `MR` does not turn the plural `MRs.` into an abbreviation.
    let input = "I opened two MRs.\nBoth passed.\n";
    assert_reflow(
        input,
        input,
        "sentence-per-line",
        &["-c", "MD013.abbreviations=[\"MR\"]"],
    );
}

#[test]
fn acronym_rule_only_moves_line_breaks() {
    let input = "Open an MR.\nThen wait for review. Ask Mr.\nSmith.\n";
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("doc.md");
    fs::write(&path, input).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
        .args([
            "fmt",
            "--isolated",
            "--no-cache",
            "--enable",
            "MD013",
            "-c",
            "MD013.reflow=true",
            "-c",
            "MD013.line-length=0",
            "-c",
            "MD013.reflow-mode=\"sentence-per-line\"",
        ])
        .arg(&path)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let fixed = fs::read_to_string(&path).unwrap();
    assert_eq!(fixed, "Open an MR.\nThen wait for review.\nAsk Mr. Smith.\n");
    assert_eq!(paragraph_texts(input), paragraph_texts(&fixed));
}

#[test]
fn all_caps_acronyms_in_containers_keep_their_break() {
    for (input, mode) in [
        ("- Open an MR.\n  Then wait.\n", "sentence-per-line"),
        ("> Open an MR.\n> Then wait.\n", "semantic-line-breaks"),
        ("1. Open an MR.\n   Then wait.\n", "sentence-per-line"),
    ] {
        assert_reflow(input, input, mode, &[]);
    }
}

#[test]
fn double_space_after_an_acronym_is_a_sentence_end_for_md064() {
    for (input, expected) in [
        ("Open an MR.  Then wait.\n", "Open an MR.  Then wait.\n"),
        ("I opened two MRs.  Both passed.\n", "I opened two MRs.  Both passed.\n"),
        ("Ask Mr.  Smith about it.\n", "Ask Mr. Smith about it.\n"),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("doc.md");
        fs::write(&path, input).unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
            .args([
                "check",
                "--fix",
                "--isolated",
                "--no-cache",
                "--enable",
                "MD064",
                "-c",
                "MD064.allow-sentence-double-space=true",
            ])
            .arg(&path)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        assert_eq!(fs::read_to_string(&path).unwrap(), expected);
    }
}

#[test]
fn all_caps_numbered_references_stay_joined_before_a_number() {
    // `FIG. 3`, `NO. 5` and `SEC. 230` are standard in patent and legal text,
    // also across a hard-wrapped line break.
    let cases = [
        "See FIG. 3 and SEC. 230 and VOL. 2 and CH. 4.\n",
        "Case NO. 5 was filed.\n",
        "See FIG.\n3 for details.\n",
    ]
    .map(|input| {
        let expected = input.replace('\n', " ").trim_end().to_string() + "\n";
        (input, expected)
    });
    for mode in SENTENCE_MODES {
        assert_reflows(&cases, mode, &[]);
    }
    // Without a number the acronym reading applies, and all-caps titles still split.
    assert_reflow(
        "I said NO. Then left.\n",
        "I said NO.\nThen left.\n",
        "sentence-per-line",
        &[],
    );
    assert_reflow(
        "See FIG. Three shows.\n",
        "See FIG.\nThree shows.\n",
        "sentence-per-line",
        &[],
    );
    assert_reflow("Ask DR. Smith.\n", "Ask DR.\nSmith.\n", "sentence-per-line", &[]);
    assert_reflow("In ST. Louis.\n", "In ST.\nLouis.\n", "sentence-per-line", &[]);
}
