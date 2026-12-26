use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    process::Command,
};

const SPLITTING_MODES: [&str; 2] = ["sentence-per-line", "semantic-line-breaks"];
const SENTENCE_MODES: [&str; 3] = ["sentence-per-line", "semantic-line-breaks", "sentence-pack"];

/// Share a CLI invocation only among files with the same configuration.
/// Each input has its own file so block boundaries and front matter stay intact.
#[derive(Default)]
struct SentenceCases {
    by_config: BTreeMap<String, Vec<(String, String)>>,
}

impl SentenceCases {
    fn sentences(&mut self, mode: &str, dollar_math: &str, input: &str, expected: &str) {
        let config = format!(
            "[global]\nenable = [\"MD013\"]\n{dollar_math}\n[MD013]\nreflow = true\nreflow-mode = \"{mode}\"\nline-length = 80\n"
        );
        self.by_config
            .entry(config)
            .or_default()
            .push((input.to_owned(), expected.to_owned()));
    }

    fn policy(&mut self, modes: &[&str], flavor: &str, policy: &str, input: &str, expected: &str) {
        let settings = format!("flavor = \"{flavor}\"\ndollar-math = \"{policy}\"");
        for mode in modes {
            self.sentences(mode, &settings, input, expected);
        }
    }

    fn guarded(&mut self, flavor: &str, input: &str, expected: &str) {
        for policy in ["pandoc", "arithmatex"] {
            self.policy(&SPLITTING_MODES, flavor, policy, input, expected);
        }
    }

    fn kept(&mut self, flavor: &str, input: &str) {
        for policy in ["pandoc", "arithmatex"] {
            self.policy(&SENTENCE_MODES, flavor, policy, input, input);
        }
    }

    fn run(self) {
        assert!(!self.by_config.is_empty());
        for (settings, cases) in self.by_config {
            let dir = tempfile::tempdir().unwrap();
            fs::write(dir.path().join("rumdl.toml"), &settings).unwrap();
            let files: Vec<_> = (0..cases.len()).map(|i| format!("doc{i}.md")).collect();
            let mut changed = BTreeSet::new();
            for (file, (input, expected)) in files.iter().zip(&cases) {
                fs::write(dir.path().join(file), input).unwrap();
                if input != expected {
                    changed.insert(file.as_str());
                }
            }

            let run = |command: &str| {
                Command::new(env!("CARGO_BIN_EXE_rumdl"))
                    .current_dir(dir.path())
                    .args([
                        command,
                        "--no-cache",
                        "--config",
                        "rumdl.toml",
                        "--output-format",
                        "json",
                    ])
                    .args(&files)
                    .output()
                    .unwrap()
            };
            // A nonzero group exit alone could hide a missed or spurious finding.
            let check = run("check");
            assert_eq!(
                check.status.code(),
                Some(i32::from(!changed.is_empty())),
                "{settings} {check:?}"
            );
            let diagnostics: Vec<serde_json::Value> = serde_json::from_slice(&check.stdout).unwrap();
            let reported: BTreeSet<_> = diagnostics
                .iter()
                .map(|d| {
                    assert_eq!(d["rule"], "MD013", "{settings} {d}");
                    d["file"].as_str().unwrap()
                })
                .collect();
            assert_eq!(reported, changed, "{settings} {cases:?}");

            for _ in 0..2 {
                let output = run("fmt");
                assert!(output.status.success(), "{settings} {output:?}");
                for (file, (input, expected)) in files.iter().zip(&cases) {
                    let actual = fs::read_to_string(dir.path().join(file)).unwrap();
                    assert_eq!(&actual, expected, "{settings} {file} {input:?}");
                }
            }
            let check = run("check");
            assert!(check.status.success(), "{settings} {check:?}");
        }
    }
}

/// `sentence-per-line` reports the length of the sentence in `input`, which
/// has no place to split, and leaves the text as written.
fn assert_too_long(flavor: &str, policy: &str, input: &str) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("doc.md");
    let config = dir.path().join("rumdl.toml");
    fs::write(
        &config,
        format!(
            "[global]\nenable = [\"MD013\"]\nflavor = \"{flavor}\"\ndollar-math = \"{policy}\"\n[MD013]\nreflow = true\nreflow-mode = \"sentence-per-line\"\nline-length = 80\n"
        ),
    )
    .unwrap();
    fs::write(&path, input).unwrap();
    let run = |command: &str| {
        let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
            .args([command, "--no-cache", "--config"])
            .arg(&config)
            .arg(&path)
            .output()
            .unwrap();
        String::from_utf8(output.stdout).unwrap()
    };
    let check = run("check");
    let length = input.trim_end().chars().count();
    assert!(
        check.contains(&format!("Line length {length} exceeds 80 characters")),
        "{flavor} {policy} {check}"
    );
    assert!(check.contains("Found 1 issue "), "{flavor} {policy} {check}");
    run("fmt");
    assert_eq!(fs::read_to_string(&path).unwrap(), input, "{flavor} {policy}");
}

#[test]
fn dollar_math_controls_sentence_boundaries() {
    let mut cases = SentenceCases::default();
    let prices = "It costs $5. Then it costs $10 more.\n";
    let math = "Evaluate $x. Then y$ here.\n\nEvaluate $[f](x) = n! A$ here.\n\nEvaluate $n! A = [f](x)$ here.\n";
    for mode in ["sentence-per-line", "semantic-line-breaks"] {
        cases.sentences(mode, "", prices, prices);
        for policy in ["dollar-math = \"pandoc\"", "dollar-math = \"arithmatex\""] {
            cases.sentences(mode, policy, prices, "It costs $5.\nThen it costs $10 more.\n");
            cases.sentences(mode, policy, math, math);
        }
    }
    cases.run();
}

/// An attribute line no other recognizer knows, such as a bare word, still
/// stays out of the paragraph it governs, at either edge.
#[test]
fn strict_dollar_math_splits_beside_bare_attribute_lines() {
    let mut cases = SentenceCases::default();
    for (flavor, groups) in [
        ("mkdocs", &["{ hidden }", "{}", "{ }"][..]),
        ("kramdown", &["{:toc}", "{: toc}", "{: ref}", "{:ref: .a}", "{:}"][..]),
    ] {
        for group in groups {
            cases.guarded(
                flavor,
                &format!("One here. Two here.\n{group}\n"),
                &format!("One here.\nTwo here.\n{group}\n"),
            );
            cases.guarded(
                flavor,
                &format!("{group}\nOne here. Two here.\n"),
                &format!("{group}\nOne here.\nTwo here.\n"),
            );
        }
    }
    cases.run();
}

#[test]
fn strict_dollar_math_still_splits_prose_beside_attributes() {
    let mut cases = SentenceCases::default();
    for (flavor, group) in [("mkdocs", "{ .card }"), ("kramdown", "{: .warning }")] {
        cases.guarded(
            flavor,
            &format!("Text one. Text two.\n{group}\n"),
            &format!("Text one.\nText two.\n{group}\n"),
        );
        cases.guarded(
            flavor,
            &format!("{group}\nOne here. Two here.\n"),
            &format!("{group}\nOne here.\nTwo here.\n"),
        );
        // Prose beside an attribute paragraph is not held by it.
        let attributed = format!("See [it](x){group} here.\n");
        let plain = format!("One here. Two here.\n\nThree here. Four here.\n\n{attributed}");
        cases.guarded(
            flavor,
            &plain,
            &format!("One here.\nTwo here.\n\nThree here.\nFour here.\n\n{attributed}"),
        );
        for prose in [
            "Set `{a}` first. Then go on.\n",
            "Call `/users/{id}` now. Then go on.\n",
            "Open with `{title=\"` first. Then close with `\"}` here.\n",
            "Read the ``{: .x}`` text. Then go on.\n",
            "See `*x*{: title=\"Start` first. Then go on.\n",
        ] {
            // In kramdown a code span does not hide a `{:` (see
            // `strict_dollar_math_keeps_blocks_holding_attributes`).
            if flavor == "kramdown" && prose.contains("{:") {
                cases.kept(flavor, prose);
                continue;
            }
            let split = prose.replacen(". ", ".\n", 1);
            cases.guarded(flavor, prose, &split);
            cases.guarded(flavor, &split, &split);
        }
    }
    // Python-Markdown leaves a placeholder for fenced code in the paragraph
    // around it, so a code span pairs across a fence with no blank line
    // between. Past a blank line the span is the renderer's again.
    cases.kept(
        "mkdocs",
        "See `x\n~~~\ncode\n~~~\ny`, see [plans](x){title=\"Use ` for $5! Then pay $10\"}.\n",
    );
    cases.guarded(
        "mkdocs",
        "~~~\ncode\n~~~\n\nSet `{a}` first. Then go on.\n",
        "~~~\ncode\n~~~\n\nSet `{a}` first.\nThen go on.\n",
    );
    // So does a blank line after an element with a `markdown` attribute.
    cases.guarded(
        "mkdocs",
        "<p markdown=\"span\">x</p>\n\nSet `{a}` first. Then go on.\n",
        "<p markdown=\"span\">x</p>\n\nSet `{a}` first.\nThen go on.\n",
    );
    // An element rumdl's parser does not see ends at its end tag too, and an
    // attribute that only ends in `markdown` opens no such element.
    for tag in [
        "<p class=\"x\"\n   markdown=\"span\">x</p>",
        "<p class=\"x\"\n   data-markdown=\"span\">x",
    ] {
        cases.guarded(
            "mkdocs",
            &format!("{tag}\n\nSet `{{a}}` first. Then go on.\n"),
            &format!("{tag}\n\nSet `{{a}}` first.\nThen go on.\n"),
        );
    }
    // A tag `md_in_html` reads as no block opens none: one in prose, or a
    // void element.
    for tag in ["Start with `<div markdown>`.", "<hr markdown>", "    <p markdown>x"] {
        cases.guarded(
            "mkdocs",
            &format!("{tag}\n\nSet `{{a}}` first. Then go on.\n"),
            &format!("{tag}\n\nSet `{{a}}` first.\nThen go on.\n"),
        );
    }
    // Nor does an example in a code span or a fence, before or after
    // another example.
    for example in [
        "Use `<p>` or `<p markdown>`.",
        "```html\n<div markdown>\n```",
        "~~~\n<p>\n~~~\n\n<p markdown>x</p>",
        "~~~{.html}\n<div markdown>\n~~~",
        "Use `</div>` after `<div markdown>`.",
    ] {
        cases.guarded(
            "mkdocs",
            &format!("{example}\n\nSet `{{a}}` first. Then go on.\n"),
            &format!("{example}\n\nSet `{{a}}` first.\nThen go on.\n"),
        );
    }
    // It starts at its start tag, so a paragraph before it is not in it.
    cases.guarded(
        "mkdocs",
        "Set `{a}` first. Then go on.\n\n<p class=\"x\"\n   markdown=\"span\">x</p>\n",
        "Set `{a}` first.\nThen go on.\n\n<p class=\"x\"\n   markdown=\"span\">x</p>\n",
    );
    // Without its end tag it may hold the paragraph, so the span may not be
    // the renderer's.
    cases.kept(
        "mkdocs",
        "<p class=\"x\"\n   markdown=\"span\">x\n\nSet `{a}` first. Then go on.\n",
    );
    // Fenced code and front matter beside a paragraph do not hold it. A
    // kramdown fence does not interrupt a paragraph, so there it comes first.
    for fence in [
        "```text",
        "~~~ .py",
        "~~~ .py  ",
        "~~~\t.py",
        "~~~ {.py hl_lines=\"1\"}",
        "~~~{.python linenums=\"1\" title=\"Demo\"}",
    ] {
        let close = &fence[..3];
        cases.guarded(
            "mkdocs",
            &format!("```\nx\n```\n\nOne here. Two here.\n{fence}\n{{ .card }}\n{close}\n"),
            &format!("```\nx\n```\n\nOne here.\nTwo here.\n{fence}\n{{ .card }}\n{close}\n"),
        );
    }
    // Python-Markdown's attribute lists end at their line, and rumdl leaves a
    // line it skips as it is, so a brace there holds nothing in MkDocs, even
    // where the renderer reads the line as paragraph text, as SuperFences
    // does a fence with `linenums` and no value.
    for skipped in [
        "~~~{.python linenums}\n{ .card }\n~~~",
        "~~~\n[a](x){title=\"p. Q\"}\n~~~",
        "> ~~~\n> { .card }\n> ~~~",
        "~~~\n{: .card }\n~~~",
    ] {
        cases.guarded(
            "mkdocs",
            &format!("```\nx\n```\n\nOne here. Two here.\n{skipped}\n"),
            &format!("```\nx\n```\n\nOne here.\nTwo here.\n{skipped}\n"),
        );
    }
    cases.guarded(
        "kramdown",
        "~~~ text\n{: .warning }\n~~~\nOne here. Two here.\n",
        "~~~ text\n{: .warning }\n~~~\nOne here.\nTwo here.\n",
    );
    // An attribute list closed before a fence leaves the fence alone.
    cases.guarded(
        "kramdown",
        "{: .lead }\nIntro.\n\n~~~ text\n{: .warning }\n~~~\nOne here. Two here.\n",
        "{: .lead }\nIntro.\n\n~~~ text\n{: .warning }\n~~~\nOne here.\nTwo here.\n",
    );
    // So does an HTML line inside an earlier fence, which is code to kramdown.
    cases.guarded(
        "kramdown",
        "~~~\n<div>\n~~~\n\n~~~ text\n{: .warning }\n~~~\nOne here. Two here.\n",
        "~~~\n<div>\n~~~\n\n~~~ text\n{: .warning }\n~~~\nOne here.\nTwo here.\n",
    );
    // An attribute list closed on a skipped line holds nothing past a blank line.
    cases.guarded(
        "kramdown",
        "Pricing\n~~~\n{: .warning }\n~~~\n\nOne here. Two here.\n",
        "Pricing\n~~~\n{: .warning }\n~~~\n\nOne here.\nTwo here.\n",
    );
    for (flavor, group) in [("mkdocs", "{ .card }"), ("kramdown", "{: .warning }")] {
        cases.guarded(
            flavor,
            &format!("---\ntitle: \"{group}\"\n---\nOne here. Two here.\n"),
            &format!("---\ntitle: \"{group}\"\n---\nOne here.\nTwo here.\n"),
        );
        // MkDocs and Jekyll remove YAML front matter only, so TOML or JSON
        // front matter is paragraph text there. A kramdown span on it may
        // run on into the paragraph; a Python-Markdown attribute list ends
        // at its line, which rumdl leaves as it is.
        for front in [
            format!("+++\ntitle = \"{group}\"\n+++\n"),
            format!("{{\n\"title\": \"{group}\"\n}}\n"),
        ] {
            let input = format!("{front}One here. Two here.\n");
            if flavor == "kramdown" {
                cases.kept(flavor, &input);
            } else {
                cases.guarded(flavor, &input, &format!("{front}One here.\nTwo here.\n"));
            }
        }
    }
    // Kramdown lists start at `{:`; a lone brace is prose there.
    cases.guarded(
        "kramdown",
        "Use {a} first. Then go on.\n",
        "Use {a} first.\nThen go on.\n",
    );
    // `sentence-pack` packs the body beside an attribute line as well.
    let long = "The first sentence here is long enough to matter for packing.";
    let more = "The second sentence also adds to the length of this paragraph.";
    for (flavor, group) in [("mkdocs", "{ .card }"), ("kramdown", "{: .warning }")] {
        for policy in ["pandoc", "arithmatex"] {
            cases.policy(
                &["sentence-pack"],
                flavor,
                policy,
                &format!("{long} {more}\n{group}\n"),
                &format!("{long}\n{more}\n{group}\n"),
            );
        }
    }
    // A closed extension leaves the blocks after it free.
    cases.guarded(
        "kramdown",
        "{::comment}\nHidden.\n{:/comment}\n\nOne here. Two here.\n",
        "{::comment}\nHidden.\n{:/comment}\n\nOne here.\nTwo here.\n",
    );
    cases.run();
}

#[test]
fn strict_dollar_math_keeps_blocks_holding_attributes() {
    let mut cases = SentenceCases::default();
    for (flavor, prefix) in [("mkdocs", "{"), ("kramdown", "{: ")] {
        for value in [
            r#""Today's price is $5! Then pay $10""#,
            r#"'Say "yes" for $5! Then pay $10'"#,
        ] {
            cases.kept(flavor, &format!("See [plans](x){prefix}title={value}}} today.\n"));
        }
        let link = format!("See [plans](x){prefix}title=\"Pay $5! Then pay $10\"}} today.");
        cases.kept(flavor, &format!("{link} It costs $5! Then pay $10.\n"));
        cases.kept(flavor, &format!("{link}\nIt costs $5! Then pay $10.\n"));
        cases.kept(flavor, &format!("[Go](x){prefix}.md-button }} now. Then more.\n"));
        cases.kept(flavor, &format!("Press `a`{prefix}.x }} now. Then go on.\n"));
        // A backtick that delimits no span leaves every brace in its block live.
        cases.kept(flavor, &format!("Use `{prefix}.x }}` and ` here. Then go on.\n"));
        // Only a span on one line hides its braces.
        cases.kept(flavor, &format!("Use `{prefix}.x\n}}` here. Then go on.\n"));
        // Math does not hide an attribute value from the guard, except under
        // arithmatex in mkdocs (see `arithmatex_math_hides_its_own_braces`).
        let math = format!("Use $\\text{prefix}key=\"}}$ one. Two \"}} here.\n");
        cases.policy(&SENTENCE_MODES, flavor, "pandoc", &math, &math);
        if flavor == "kramdown" {
            cases.policy(&SENTENCE_MODES, flavor, "arithmatex", &math, &math);
        }
        // A body line that could open a construct freezes its block.
        for body in [
            "^ Mark one. Two.",
            "- Item one. Two.",
            "1. Item one. Two.",
            "1234567890. Item one. Two.",
            "> Quote one. Two.",
        ] {
            cases.kept(flavor, &format!("Lead one.\n{body}\n{prefix}.x }}\n"));
        }
        // Two attribute lines are not one edge group.
        cases.kept(
            flavor,
            &format!("{prefix}.label }}\n{prefix}.warning }}\nOne here. Two here.\n"),
        );
        // A group with more than its own braces is not an edge group.
        cases.kept(flavor, &format!("One here. Two here.\n{prefix}.x }} {{y}}\n"));
    }
    // An unclosed extension reaches the end of the document.
    cases.kept("kramdown", "{::comment}\nOne here. Two here.\n\nThree. Four.\n");
    // An escaped closer sends the list on to a later brace.
    cases.kept(
        "kramdown",
        "One here. Two here.\n{: title=\"x\\}\n\nThree here. Four here. }\n",
    );
    // An unclosed list reaches the end of its block.
    cases.kept("kramdown", "Text {: .a one here. Two here.\n");
    // kramdown pairs backticks unlike CommonMark: a lone one between spaces
    // is text, and inline HTML and link syntax consume them. So no code span
    // hides a `{:` from the guard in kramdown.
    cases.kept("kramdown", "See ` *x*{: title=\"Start` $5! Then pay $10\"} now.\n");
    for (before, after) in [("\x0b", " "), ("\x0c", " "), (" ", "\x0b"), (" ", "\x0c")] {
        let input = format!("See{before}`{after}*x*{{: title=\"Start` $5! Then pay $10\"}} now.\n");
        cases.kept("kramdown", &input);
    }
    for tag in ["kbd", "code"] {
        let input =
            format!("Press <{tag}>`</{tag}> for *plans*{{: title=\"Press ` to save $5! Then pay $10\"}} now.\n");
        cases.kept("kramdown", &input);
    }
    cases.kept(
        "kramdown",
        "See [key] [`] for *plans*{: title=\"Press ` to save $5! Then pay $10\"} now.\n\n[`]: /url\n",
    );
    cases.kept(
        "kramdown",
        "See [key](keyboard shortcuts.html \"Press `\") for *plans*{: title=\"Press ` to save $5! Then pay $10\"} now.\n",
    );
    cases.kept("kramdown", "Use `{: .x}` here. Then go on.\n");
    // kramdown keeps an indented line after a heading in the paragraph that
    // follows, so an attribute rumdl reads as indented code still holds it.
    cases.kept(
        "kramdown",
        "Pricing\n## Details\n    *plans*{: title=\"Offer\nPay $5! Then pay $10\"} now.\n",
    );
    // So does a fence kramdown does not accept: an indented one, one that
    // would interrupt a paragraph, a backtick one and one with two words.
    for kept in [
        "Pricing\n ~~~\n *plans*{: title=\"Offer\n ~~~\nPay $5! Then pay $10\"} now.\n",
        "Pricing\n\n ~~~\n{: title=\"Member offer\n~~~\nPay $5! Then pay $10\"}\nTerms apply.\n",
        "Pricing\n~~~\n{: title=\"Member offer\n~~~\nPay $5! Then pay $10\"}\nTerms apply.\n",
        "Pricing\n\n~~~ a b\n{: title=\"Member offer\n~~~\nPay $5! Then pay $10\"}\nTerms apply.\n",
        // kramdown closes a fence at a line of as many `~` or more and
        // whitespace, a tab too.
        "~~~\nx\n~~~\t\n{: title=\"Member offer\n~~~\nPay $5! Then pay $10\"}\nTerms apply.\n",
        // It reads a lone carriage return as a line end, so it closes this
        // fence after `x`.
        "~~~\nx\r~~~\n{: title=\"Member offer\n~~~\nPay $5! Then pay $10\"}\nTerms apply.\n",
        // A raw HTML or math block runs on to its end, holding the fence
        // line rumdl reads as an opening one, also after up to three spaces.
        "<div>\n\n~~~\n</div>\n\nOptions\n{: title=\"Member offer\n~~~\nPay $5! Then pay $10\"}\nTerms apply.\n",
        "$$\n\n~~~\n$$\n\nOptions\n{: title=\"Member offer\n~~~\nPay $5! Then pay $10\"}\nTerms apply.\n",
        " <div>\n\n~~~\n </div>\n\nOptions\n{: title=\"Member offer\n~~~\nPay $5! Then pay $10\"}\nTerms apply.\n",
        // An attribute list across a blank line holds a fence's opening line.
        "Pricing\n{: title=\"Example\n\n~~~\nDetails\"}\n\nOptions\n{: title=\"Member offer\n~~~\nPay $5! Then pay $10\"}\nTerms apply.\n",
        // The attribute list on such a fence line reads on across a blank line.
        "Pricing\n~~~\n{: title=\"Member offer\n~~~\n\nPay $5! Then pay $10\"}\nTerms apply.\n",
        "Pricing\n\n```\n{: title=\"Member offer\n```\nPay $5! Then pay $10\"}\nTerms apply.\n",
        // A margin fence kramdown reads where rumdl reads none, here in TOML
        // front matter, runs on to its closing fence.
        "+++\nexample = \"\"\"\n\n~~~ text\n\"\"\"\n+++\n\n~~~\n{: title=\"Member offer\n~~~\nPay $5! Then pay $10\"}\nTerms apply.\n",
        // kramdown pairs the first two `~~~`, so the third is paragraph text.
        "```\n\n~~~\n\n```\n\n~~~\n*plans*{: title=\"Offer\n~~~\nPay $5! Then pay $10\"} now.\n",
    ] {
        cases.kept("kramdown", kept);
    }
    // Both renderers read a lone `\r` as a line end, so their block may be a
    // part of rumdl's and an attribute line at its edge belong to another.
    cases.kept("mkdocs", "One here.\r# two. Three.\n{ .a }\n");
    cases.kept("kramdown", "{: .a }\nOne here. Two here.\r====\n");
    // No sentence ends inside a complete attribute list, also one kramdown
    // reads as text: rumdl may end a fence at a `~~~` that is code to
    // kramdown, and the list is then a line of that code.
    let code = |indent: &str, inner: &str| {
        format!("~~~toml\na = \"\"\"\n{inner}  ~~~\n\"\"\"\n\nb = {{title=\"Pay $5 now! Then pay $10\"}}\n~~~\n")
            .split_inclusive('\n')
            .map(|line| {
                if line == "\n" {
                    line.to_string()
                } else {
                    format!("{indent}{line}")
                }
            })
            .collect::<String>()
    };
    for (before, indent, inner) in [
        ("", "", ""),
        ("- Item\n\n", "  ", ""),
        ("- Item\n\n", "  ", "\n> text\n"),
        ("-\tItem\n\n", "    ", ""),
        ("<pre>\n~~~\n</pre>\n\n", "", ""),
        ("", "", "~~~\u{a0}\n"),
        // kramdown opens no fence inside a paragraph or another block.
        ("<div>\n\n~~~\n\n</div>\n\n", "", ""),
        ("$$\n~~~\nb\n$$\n\n", "", ""),
        ("| a |\n~~~\n\n", "", ""),
        ("Example:\n~~~\necho hi\n\n~~~\n\n", "", ""),
    ] {
        cases.kept("kramdown", &format!("{before}{}", code(indent, inner)));
    }
    for flavor in ["kramdown", "hugo"] {
        cases.guarded(
            flavor,
            "Set {title=\"One. Two\"} here. Then go.\n",
            "Set {title=\"One. Two\"} here.\nThen go.\n",
        );
        // So does one right after a code span, or one whose start a brace in
        // an earlier code span would pair across.
        for list in ["`a`{title=\"One. Two\"}", "`{a=\"` and {b=\".c }. Go\"}"] {
            let text = |end: &str| format!("Set {list} here.{end}Then go.\n");
            cases.guarded(flavor, &text(" "), &text("\n"));
        }
        // Other braces are text.
        cases.guarded(flavor, "Set {one. Two} here.\n", "Set {one.\nTwo} here.\n");
    }
    // Prose between two fences is split.
    cases.guarded(
        "kramdown",
        "- Item\n\n  ~~~markdown\n  Example\n\n  > Quote\n  ~~~\n\n  One here. Two here.\n\n  ~~~markdown\n  Example\n  ~~~\n",
        "- Item\n\n  ~~~markdown\n  Example\n\n  > Quote\n  ~~~\n\n  One here.\n  Two here.\n\n  ~~~markdown\n  Example\n  ~~~\n",
    );
    // Python-Markdown takes any tag that closes itself out of the text with
    // the raw HTML before it, so the `$` in it pairs with none after it.
    for tag in ["svg", "b"] {
        let kept = format!(
            "<hr><{tag} a=\"Offer\n\nPay $5\"/> See [plans](x){{title=\"Use {{code}} for USD$5! Then pay $10\"}}.\n"
        );
        cases.policy(&SENTENCE_MODES, "mkdocs", "arithmatex", &kept, &kept);
    }
    // A code span is not trusted where the renderer's paragraph may run past
    // the block: Python-Markdown pairs the first two backticks here.
    cases.kept(
        "mkdocs",
        "- Type `\n    >\n` for [plans](x){title=\"Press ` to save $5! Then pay $10\"} now.\n",
    );
    // SuperFences puts a fence back as text where its block starts with
    // indented code, so the blank lines in it separate no paragraphs, and
    // `$x` pairs with `y$` here.
    let plans = "[plans](x){title=\"Use {code} for USD$5! Then pay $10\"}";
    for before in [
        "    code",
        "\tcode",
        "    code\n<br>",
        "Intro.\n\n\tcode",
        "> a\n\n    ~~~\n</div>",
    ] {
        let text = |closer: &str, end: &str| {
            format!("{before}\n~~~\nx\n{closer}\nSolve $x\n\n+y$, see {plans} now.{end}Then go on.\n\n~~~\n")
        };
        let mut policy = |input: &str, expected: &str| {
            cases.policy(&["sentence-per-line"], "mkdocs", "arithmatex", input, expected);
        };
        policy(&text(" ~~~", " "), &text(" ~~~", " "));
        // Where the fence ends before `Solve`, the blank line after it does
        // separate two paragraphs, and `$, see ... USD$` is math. The list
        // stays whole, and the prose after it splits.
        policy(&text("~~~", " "), &text("~~~", "\n"));
    }
    // Python-Markdown drops what an end tag holds after its first `>`, so the
    // `$` or backtick there pairs with nothing.
    for mark in ["$", "`"] {
        let text = format!(
            "a </b c=\"> Pay {mark}5\"> [plans](x){{title=\"Use {{code}} for USD{mark}5! Then pay {mark}10\"}} now.\n"
        );
        cases.policy(&["sentence-per-line"], "mkdocs", "arithmatex", &text, &text);
    }
    // A fence joins nothing outside it, whatever options it has.
    for header in [
        "",
        "py",
        "py title=\"a.py\"",
        "py hl_lines=\"1 2\"",
        "py title=\"a.py\" title_mode=\"html\"",
        " py title=\"a.py\" linenums=\"1\"",
        " { .py .annotate title=\"a.py\" }",
    ] {
        let fence = format!("```{header}\ndef x():\n    y\n\n    z\n```");
        for braces in ["`{x}`", "$a {b} c$"] {
            let text = |end: &str| format!("{fence}\n\nSee {braces} now.{end}Then go on.\n\n{fence}\n");
            cases.policy(&["sentence-per-line"], "mkdocs", "arithmatex", &text(" "), &text("\n"));
        }
    }
    // Indented code after a blank line is code, and holds nothing outside it.
    cases.guarded(
        "kramdown",
        "Intro.\n\n    *plans*{: title=\"Offer\n\nPay $5! Then pay $10.\n",
        "Intro.\n\n    *plans*{: title=\"Offer\n\nPay $5!\nThen pay $10.\n",
    );
    // Nor does code in an element with a `markdown` attribute hold the text
    // around it: a `{:` reaches across a blank line only forwards, up to its
    // closer.
    for code in ["```\n{: .x}\n```", "    {: .x}"] {
        let around = |text: &str| format!("<div markdown=\"1\">\n\n{text}\n\n{code}\n\n{text}\n\n</div>\n");
        cases.guarded(
            "kramdown",
            &around("One here. Two here."),
            &around("One here.\nTwo here."),
        );
    }
    cases.kept(
        "kramdown",
        "<div markdown=\"1\">\n\n```\n{: title=\"Offer\n```\n\nPay $5! Then pay $10\"} now.\n\n</div>\n",
    );
    // Without an attribute, such a block still splits, and in mkdocs a code
    // span still hides its braces.
    cases.guarded(
        "kramdown",
        "Press <kbd>x</kbd> and `y` now. Then go on.\n",
        "Press <kbd>x</kbd> and `y` now.\nThen go on.\n",
    );
    cases.guarded(
        "mkdocs",
        "Press <kbd>x</kbd> and `{.y}` now. Then go on.\n",
        "Press <kbd>x</kbd> and `{.y}` now.\nThen go on.\n",
    );
    // A long sentence holding an attribute list is left alone as well, and
    // `sentence-per-line` reports its length like that of any other sentence.
    for (flavor, prefix) in [("mkdocs", "{"), ("kramdown", "{: ")] {
        let long = format!(
            "See [plans](x){prefix}title=\"Pay $5! Then pay $10 for each additional account you create\"}} today.\n"
        );
        for policy in ["pandoc", "arithmatex"] {
            cases.policy(&["semantic-line-breaks", "sentence-pack"], flavor, policy, &long, &long);
            assert_too_long(flavor, policy, &long);
        }
    }
    cases.run();
}

#[test]
fn complete_attribute_lists_in_misread_fences_stay_whole() {
    let mut cases = SentenceCases::default();
    // kramdown reads all of these fences as code, and rumdl ends them at the
    // indented `~~~`.
    for list in [
        "{title=\"Pay $5 now! Then it's $10.\"}",
        "{title=\"It's 5 now! Then pay 10\"}",
        "{title='Say \"hi\" now! Then go'}",
        "'Pay $5 for {title=\"USD$5! Then pay $10.\"}'",
        "{title=\"Use `x` now! Then it's $10.\"}",
        "{title=\"See [a](b) now! Then it's $10.\"}",
        // A list in a list's value may run on past that list.
        "{a=\"{b='`x` \"} One. Two'}",
    ] {
        let code = format!("~~~toml\na = \"\"\"\n  ~~~\n\"\"\"\n\nb = {list}\n~~~\n");
        for policy in ["pandoc", "arithmatex"] {
            cases.policy(&SPLITTING_MODES, "kramdown", policy, &code, &code);
        }
    }
    // A line break such a list already has is part of the code as well.
    for list in [
        "[Buy](x){title=\"Use `x` now!\nThen it's $10.\"}",
        "[Buy](x){title=\"See [a](b) now!\nThen it's $10.\"}",
        "[Buy](x){title=\"Use `x`\nnow!\nThen it's $10.\"}",
        // A break anywhere in the list counts, not only at a sentence end.
        "[Buy](x){.c\ntitle=\"Use it, e.g.\nnow! Then `a\nb` or [a\nb](c)\nfor $10.\"\n.d}",
        "{.c\ntitle=\"word\"}",
        "[Buy](x){title=\"Use [x] now!\nThen it's $10.\"}",
        "[Buy](x){title=\"Use ![x] now!\nThen it's $10.\"}",
        "[Buy](x){title=\"Use it now!\nThen it's $10.\"}",
        // Too long for one line, so packing has a break to place.
        "{title=\"Use `x` for the first payment of the plan now!\nThen it is 10 for every later month. More then\"}",
        // The whitespace around the break is content too.
        "{env='A=1 and some more words in this value here\n    B=2'} and this plain text makes the joined line wide",
        "{env='A=1 \nB=2 and some more words'} and this text makes the joined line wide",
        "{k='one\t\ntwo'} and this plain text makes the whole of the joined line too wide",
        // A hard break in a list, with other breaks after it.
        "{k='one \\\ntwo'\n.d} and {\ntitle='this value is long enough to make the whole of the joined line too wide'}",
        "{k='one  \ntwo'\n.d} and {\ntitle='this value is long enough to make the whole of the joined line too wide'}",
        "{k='one \\\nx. Y end'\n.d}",
        // The text around a list with a break in it is code as well.
        "\nand {\ntitle='this value makes the whole of the joined line too wide for it'}",
        // A list in another list's value counts on its own.
        "{a=\"{b='\" .c}\n.d' .e} One. Two",
        "`{a=\"b\"\n.c}` One. Two",
    ] {
        let code = format!("~~~toml\na = \"\"\"\n  ~~~\n\"\"\"\n\nmsg = \"\"\"{list}\"\"\"\n~~~\n");
        for policy in ["pandoc", "arithmatex"] {
            cases.policy(&SENTENCE_MODES, "kramdown", policy, &code, &code);
        }
    }
    // Without a list, a line break the splitter does not end a sentence at
    // stays as it does under the default rule.
    let code = "~~~toml\na = \"\"\"\n  ~~~\n\"\"\"\n\nx = [[1] go!\nb][c]\n~~~\n";
    for policy in ["any-pair-of-dollar-signs", "pandoc", "arithmatex"] {
        cases.policy(&["sentence-per-line"], "kramdown", policy, code, code);
    }
    // `fenced_code` reads the indented `~~~` as text and the two after it as
    // a fence; SuperFences reads the first two as one.
    let code = "Use three tildes:\n\n ~~~\n\n~~~\n\nmsg = 'Offer $5: [Buy](x){title=\"Use {code} for US$5! Get started.\"}'\n\n~~~\n";
    for policy in ["pandoc", "arithmatex"] {
        cases.policy(&SPLITTING_MODES, "mkdocs", policy, code, code);
    }
    cases.run();
}

#[test]
fn a_line_break_in_an_attribute_list_is_a_soft_break() {
    let mut cases = SentenceCases::default();
    // The join and the split have to agree on what a list is: a break kept by
    // the join alone loses the quote marker. In hugo nothing else reads the
    // text, so a list is joined like any other text.
    let lists = [
        ("See [it](u){:title=\"An [x] now!", "Then it's $10.\"} here."),
        ("See [it](u){:title=\"An `x` now!", "Then it's $10.\"} here."),
        ("He (see [it](u){:title=\"An `x` now!", "Then it's $10.\"} here) left."),
        ("He (see [it](u){:title=\"An x now!", "Then it's $10.\"} here) left."),
        ("See [it](u){:title=\"An x, e.g.", "this for $10.\"} here."),
        ("See [it](u){:title=\"An `x", "y` for $10.\"} here."),
        ("See [it](u){:title=\"An [x", "y](z) for $10.\"} here."),
        ("See [it](u){:.c", ".d} here."),
        // Brackets with no definition are no link, so the list in them counts.
        ("See [no {k='x] now!", "then'} here."),
    ];
    for (first, second) in lists {
        for (open, next) in [("", ""), ("> ", "> "), ("- ", "  "), ("> - ", ">   ")] {
            let input = format!("{open}Pay $5. {first}\n{next}{second} End.\n");
            let expected = format!("{open}Pay $5.\n{next}{first} {second}\n{next}End.\n");
            for policy in ["pandoc", "arithmatex"] {
                cases.policy(&SPLITTING_MODES, "hugo", policy, &input, &expected);
            }
        }
    }
    cases.run();
}

#[test]
fn no_sentence_ends_in_front_of_an_element_in_an_attribute_list() {
    let mut cases = SentenceCases::default();
    for (flavor, open) in [("mkdocs", "{"), ("kramdown", "{:")] {
        for element in ["`x`", "[a](b)", "<b>x</b>"] {
            let text = |end: &str| {
                format!(
                    "Pay $5 for [it](x){open}title='Say \"hi\"! {element} now. {element} Go.'}} here.{end}Then pay $10.\n"
                )
            };
            for policy in ["pandoc", "arithmatex"] {
                cases.policy(&SPLITTING_MODES, "hugo", policy, &text(" "), &text("\n"));
                // The guard leaves the block alone where the list may count.
                cases.policy(&SPLITTING_MODES, flavor, policy, &text(" "), &text(" "));
            }
        }
    }
    cases.run();
}

#[test]
fn no_sentence_ends_together_with_an_attribute_list() {
    let mut cases = SentenceCases::default();
    // A CJK sentence needs no space behind it, so one could end at the last
    // character of a value and take the list's end with it.
    for list in ["{k=\"你好。\"}", "{k=\"a 你好。\"}"] {
        let expected = format!("看 {list} 然后走。\n");
        for gap in ["\n", " "] {
            let text = format!("看 {list}{gap}然后走。\n");
            for policy in ["pandoc", "arithmatex"] {
                cases.policy(&SPLITTING_MODES, "hugo", policy, &text, &expected);
            }
        }
    }
    // One can end right behind a list.
    let (input, expected) = ("See this {.a}. Then go.\n", "See this {.a}.\nThen go.\n");
    cases.policy(&SPLITTING_MODES, "hugo", "pandoc", input, expected);
    // No sentence ends between a link and its list.
    let link = "看[你好。](x){k=\"b\"}然后走。\n";
    cases.policy(&SENTENCE_MODES, "hugo", "pandoc", link, link);
    cases.run();
}

#[test]
fn an_attribute_list_in_brackets_is_joined() {
    let mut cases = SentenceCases::default();
    // Brackets that are no link do not hide the list in them.
    let input = "See [the {k=\"a\"\n.d} part] here. Go on.\n";
    let expected = "See [the {k=\"a\" .d} part] here.\nGo on.\n";
    for policy in ["pandoc", "arithmatex"] {
        cases.policy(&SPLITTING_MODES, "hugo", policy, input, expected);
    }
    cases.run();
}

#[test]
fn prices_in_two_attribute_lists_are_not_math() {
    let mut cases = SentenceCases::default();
    let input = "A {k=\"$5\"} is here. Then {k=\"6$\"} comes. Go on.\n";
    let expected = "A {k=\"$5\"} is here.\nThen {k=\"6$\"} comes.\nGo on.\n";
    for policy in ["pandoc", "arithmatex"] {
        cases.policy(&SPLITTING_MODES, "hugo", policy, input, expected);
    }
    cases.run();
}

#[test]
fn attribute_lists_are_held_whole_only_under_a_strict_rule() {
    let mut cases = SentenceCases::default();
    let input = "Set {title=\"One. Two\"} here. Then go.\n";
    for flavor in ["mkdocs", "kramdown", "hugo"] {
        // The default rule reads a list outside a link as text.
        for mode in SPLITTING_MODES {
            cases.sentences(
                mode,
                &format!("flavor = \"{flavor}\""),
                input,
                "Set {title=\"One.\nTwo\"} here.\nThen go.\n",
            );
        }
    }
    // So does a strict rule in a flavor without attribute lists.
    cases.guarded("standard", input, "Set {title=\"One.\nTwo\"} here.\nThen go.\n");
    cases.run();
}

#[test]
fn arithmatex_math_hides_its_own_braces() {
    let mut cases = SentenceCases::default();
    // Arithmatex takes `$\text{...}$` as math before attr_list reads the text.
    let math = "Use $\\text{key}$ first. Then $\\text{b}$ next.\n";
    let split = "Use $\\text{key}$ first.\nThen $\\text{b}$ next.\n";
    cases.policy(&SPLITTING_MODES, "mkdocs", "arithmatex", math, split);
    cases.policy(&SPLITTING_MODES, "mkdocs", "pandoc", math, math);
    let single = "Use $\\text{key}$ one. Two \"} here.\n";
    cases.policy(
        &SPLITTING_MODES,
        "mkdocs",
        "arithmatex",
        single,
        &single.replacen(". ", ".\n", 1),
    );
    // A brace in math that starts a complete attribute list is held to the
    // list's end: the text may be code the renderer reads and rumdl does not.
    cases.policy(
        &SPLITTING_MODES,
        "mkdocs",
        "arithmatex",
        "Use $\\text{key=\"}$ one. Two \"} here. Then go.\n",
        "Use $\\text{key=\"}$ one. Two \"} here.\nThen go.\n",
    );
    // Where the dollars may pair differently, or the brace closes outside
    // the math, the block stays frozen.
    for kept in [
        "Use $a{$ b} first. Then go on.\n",
        "Use `x` and $\\text{a}$ first. Then go on.\n",
        "Use \\$ and $\\text{a}$ first. Then go on.\n",
        "Use $a\nb\\text{c}$ first. Then go on.\n",
        "> Use $\\text{a}$ first. Then go on.\n",
        // Arithmatex reads `$$x$` and `\(x$\)` as math, so the dollars after
        // them pair up differently than a naive scan would pair them.
        "See $$x${.a}$ one. Two } here.\n",
        "A \\(x$\\)*b*{.x}$ one. Two } here.\n",
        "Use \\(x$y\\) [plans](x){title=\"Plan {tier}:$5! Then pay $10\"} now.\n",
        "Use $$x$z [plans](x){title=\"Plan {tier}:$5! Then pay $10\"} now.\n",
        // Arithmatex scans each table cell on its own, so `$20` does not pair
        // with the `$` in the next cell.
        "1. Price | 2. Plan\n   --- | ---\n$20 | [plans](x){title=\"Use {code} for USD$5! Then pay $10\"} now.\n",
        // A footnote definition's marker is removed before arithmatex scans
        // the text, so `$20` in it pairs with nothing.
        "See pricing.[^$20]\n\n[^$20]: [plans](x){title=\"Use {code} for USD$5! Then pay $10\"} now.\n",
        "See pricing.[^$20]\n\n- [^$20]: [plans](x){title=\"Use {code} for USD$5! Then pay $10\"} now.\n",
        // `md_in_html` removes a block tag before arithmatex scans its
        // content, so the `$` in its attribute pairs with nothing.
        "<output markdown=\"span\" title=\"$5\">Use {code} *a*{title=\"b}$6! Then c\"} now.</output>\n",
        // Python-Markdown keeps an indented `>` line in the paragraph, so the
        // math runs across the line rumdl reads as a quote marker.
        "If $x\n    >\ny$, see [plans](x){title=\"Use {code} for USD$5! Then pay $10\"} now.\n",
        // So it does a fence it does not accept: one in a list item, one
        // indented, one with a spaced info string or a longer closing fence.
        "- If $x\n  ~~~\n  ~~~\n  y$, see [plans](x){title=\"Use {code} for USD$5! Then pay $10\"} now.\n",
        "If $x\n ~~~\n ~~~\ny$, see [plans](x){title=\"Use {code} for USD$5! Then pay $10\"} now.\n",
        "If $x\n ~~~=\n ~~~\ny$, see [plans](x){title=\"Use {code} for USD$5! Then pay $10\"} now.\n",
        "If $x\n ~~~\n~~~\ny$, see [plans](x){title=\"Use {code} for USD$5! Then pay $10\"} now.\n",
        "If $x\n~~~ a b\n~~~\ny$, see [plans](x){title=\"Use {code} for USD$5! Then pay $10\"} now.\n",
        "If $x\n~~~\n~~~~\ny$, see [plans](x){title=\"Use {code} for USD$5! Then pay $10\"} now.\n",
        // And a line holding only a form feed, which is not blank to it.
        "If $x\n\x0c\ny$, see [plans](x){title=\"Use {code} for USD$5! Then pay $10\"} now.\n",
        // Python-Markdown reads a lone `\r` as a line end, so its lines and
        // blocks are not rumdl's.
        "Save $5\r\rSee [plans](x){title=\"Use {code} for USD$5! Then pay $10\"} now.\n",
        // MkDocs keeps a `---` block whose YAML is not a mapping, and that
        // block runs on into the lines after it.
        "---\n<p markdown=\"span\">\nIf $x\n---\ny$, see [plans](x){title=\"Use {code} for USD$5! Then pay $10\"} now.\n\n</p>\n",
        // Python-Markdown reads `markdown="span"`, and `markdown="1"` on a
        // `p`, as one inline text, so the math runs across the blank line.
        "<p markdown=\"span\">Solve $x\n\n+y$, see [plans](x){title=\"Use {code}:$5! Then pay $10\"}.\n\n</p>\n",
        "<p markdown=\"1\">Solve $x\n\n+y$, see [plans](x){title=\"Use {code}:$5! Then pay $10\"}.\n\n</p>\n",
        // So it does where rumdl's parser sees no such element: an opening
        // tag across lines, one with a bare or uppercase attribute, or one in
        // a fence SuperFences rejects.
        "<p class=\"offer\"\n   markdown=\"span\">Solve $x\n\n+y$, see [plans](x){title=\"Use {code} for USD$5! Then pay $10\"}.\n\n</p>\n",
        "<p class=\"offer\"\n   markdown>Solve $x\n\n+y$, see [plans](x){title=\"Use {code} for USD$5! Then pay $10\"}.\n\n</p>\n",
        "<p class=\"offer\"\n   MARKDOWN=\"1\">Solve $x\n\n+y$, see [plans](x){title=\"Use {code} for USD$5! Then pay $10\"}.\n\n</p>\n",
        "~~~{.python linenums=}\n<p markdown=\"span\">Solve $x\n~~~\n\n+y$, see [plans](x){title=\"Use {code} for USD$5! Then pay $10\"}.\n\n</p>\n",
        // A quote left open in a fence does not hide the tag: Python-Markdown
        // stashes the fence before it reads HTML.
        "```\n<a title=\"x\n```\n\n<p\n   markdown=\"span\" class=\"o\">Solve $x\n\n+y$, see [plans](x){title=\"Use {code} for USD$5! Then pay $10\"}.\n\n</p>\n",
        "~~~\n<a title='x\n~~~\n\n<p\n   markdown='span'>Solve $x\n\n+y$, see [plans](x){title=\"Use {code} for USD$5! Then pay $10\"}.\n\n</p>\n",
        // An end tag `html.parser` does not read ends no element, and `==`
        // is a value with an attribute after it.
        "<p markdown=\"span\">Solve $x <!-- </p> -->\n\n+y$, see [plans](x){title=\"Use {code} for USD$5! Then pay $10\"}.\n",
        "<p\n   markdown><!-- </p> --> Solve $x\n\n+y$, see [plans](x){title=\"Use {code} for USD$5! Then pay $10\"}.\n",
        "<p markdown=\"span\">Solve $x <? a > </p> ?>\n\n+y$, see [plans](x){title=\"Use {code} for USD$5! Then pay $10\"}.\n",
        "<p markdown=\"span\">Solve $x <?php </p> ?>\n\n+y$, see [plans](x){title=\"Use {code} for USD$5! Then pay $10\"}.\n",
        "<p markdown title=\"</p>\">Solve $x\n\n+y$, see [plans](x){title=\"Use {code} for USD$5! Then pay $10\"}.\n",
        "<p data-symbol==\n   markdown=\"span\">Solve $x\n\n+y$, see [plans](x){title=\"Use {code} for USD$5! Then pay $10\"}.\n\n</p>\n",
        // An end tag `html.parser` does not complete is text, and an inner
        // element of the name takes the first end tag.
        "<p\n   markdown>Show `</p `. Solve $x\n\n+y$, see [plans](x){title=\"Use {code} for USD$5! Then pay $10\"}.\n",
        "<div\n   markdown=\"span\"><div>Inner.</div> Solve $x\n\n+y$, see [plans](x){title=\"Use {code} for USD$5! Then pay $10\"}.\n",
        // `md_in_html` starts an element after a block that ends on its line,
        // wherever that block started.
        "<hr\n/><p markdown=\"span\">Solve $x\n\n+y$, see [plans](x){title=\"Use {code} for USD$5! Then pay $10\"}.\n\n</p>\n",
        "<!--\nnote\n--><p\nmarkdown=\"span\">Solve $x\n\n+y$, see [plans](x){title=\"Use {code} for USD$5! Then pay $10\"}.\n\n</p>\n",
        // Fenced code is gone before the HTML is read, so tags in it end
        // nothing and hide nothing.
        "<div markdown=\"span\">\n~~~html\n</div>\n<!--\n~~~\nSolve $x\n\n+y$, see [plans](x){title=\"Use {code} for USD$5! Then pay $10\"}.\n\n</div>\n",
        // The parser reads no end tag but its own in a script and the like.
        "<div markdown=\"span\">\n<script>const tag = \"</div>\";</script>\nSolve $x\n\n+y$, see [plans](x){title=\"Use {code} for USD$5! Then pay $10\"}.\n\n</div>\n",
        "<div markdown=\"span\">\n<style>\n</div>\n</style>\nSolve $x\n\n+y$, see [plans](x){title=\"Use {code} for USD$5! Then pay $10\"}.\n\n</div>\n",
        // In raw HTML it does so for a script inside a line too.
        "<div>\nHello <script>const s = \"</div>\";</script>\nGoodbye</div><div markdown=\"span\">\nSolve $x\n\n+y$, see [plans](x){title=\"Use {code} for USD$5! Then pay $10\"}.\n\n</div>\n",
        // The parser lowercases names with Unicode rules, under which the
        // Kelvin sign is a `k`.
        "<div mar\u{212a}down=\"span\">\nSolve $x\n\n+y$, see [plans](x){title=\"Use {code} for USD$5! Then pay $10\"}.\n\n</div>\n",
        // It deletes STX and ETX before it reads the tag.
        "<div mar\x02kdown=\"span\">\nSolve $x\n\n+y$, see [plans](x){title=\"Use {code} for USD$5! Then pay $10\"}.\n\n</div>\n",
        "<div mar\x03kdown=\"span\">\nSolve $x\n\n+y$, see [plans](x){title=\"Use {code} for USD$5! Then pay $10\"}.\n\n</div>\n",
        // With `pymdownx.quotes` a line at another quote level drops the
        // quoted fence, so the comment in it is one.
        "<div markdown=\"span\">\n  ```\n```\n> ~~~\n> <!--\n  ~~~\n```\n</div>\n-->\nSolve $x\n\n+y$, see [plans](x){title=\"Use {code} for USD$5! Then pay $10\"}.\n\n</div>\n",
        // Raw HTML is taken out of the text, so what follows it on its line
        // is a paragraph of its own, and no math pairs across it.
        "<div>\n\nPay $5</div> [plans](x){title=\"Use {code} for USD$5! Then pay $10\"}.\n",
        "<div>\n\nPay \\(5</div> [plans](x){title=\"Use {code} for \\)5! Then pay\"}.\n",
        "<div>\n\nx\n\nPay $5</div><hr> [plans](x){title=\"Use {code} for USD$5! Then pay $10\"}.\n",
        "<div markdown=\"1\">\n\nPay $5</div> [plans](x){title=\"Use {code} for USD$5! Then pay $10\"}.\n",
        "<div a=\"x\n\nPay $5\"></div> [plans](x){title=\"Use {code} for USD$5! Then pay $10\"}.\n",
        "<hr a=\"\n\nPay $5\"> [plans](x){title=\"Use {code} for USD$5! Then pay $10\"}.\n",
        "<hr a=\"\n~~~\n\">\n~~~\n\nPay $5\"> [plans](x){title=\"Use {code} for USD$5! Then pay $10\"}.\n",
        "<div>\n\nx</div a=\"\n\nPay $5\"> [plans](x){title=\"Use {code} for USD$5! Then pay $10\"}.\n",
        "<div a=\"\n\nPay $5\"/> [plans](x){title=\"Use {code} for USD$5! Then pay $10\"}.\n",
        // Nor does a code span.
        "<div>\n\nPay `x</div> [plans](x){title=\"Use {code} for `5! Then pay 10\"}.\n",
        "<div>\n\na\n`x</div> [plans](x){title=\"Use {code} for `5! Then pay 10\"}.\n",
        "<hr a=\"\n\nPay `x\"> [plans](x){title=\"Use {code} for `5! Then pay 10\"}.\n",
    ] {
        cases.policy(&SENTENCE_MODES, "mkdocs", "arithmatex", kept, kept);
    }
    // Python reads no number of over 4,300 digits, and SuperFences drops the
    // block then.
    let long = format!(
        "~~~{{.html hl_lines=\"{}\"}}\n<p markdown=\"span\">\n~~~\nSolve $x\n\n+y$, see [plans](x){{title=\"Use {{code}} for USD$5! Then pay $10\"}}.\n\n</p>\n",
        "1".repeat(4301)
    );
    cases.policy(&SENTENCE_MODES, "mkdocs", "arithmatex", &long, &long);
    // The text after an element is free, whatever its content: a tag in a
    // code span starts nothing, and the end tag of an element closes what is
    // left open in it.
    for element in [
        "<div markdown=\"1\">\n\nUse `<script>` here.\n\n</div>",
        "<div markdown=\"1\">\n\nUse `<div>` here.\n\n</div>",
        "<section markdown=\"1\">\n\nUse `<section>` here.\n\n</section>",
        "<div markdown=\"1\">\n\n<div/>\n\ntext\n\n</div>",
        "<div markdown=\"1\">\n<p markdown=\"1\">\ntext\n</div>",
        "<ul markdown=\"1\">\n<li markdown=\"1\">one\n</ul>",
        "<div>\n<p markdown=\"1\">one\n</div>",
        "<p>one</p><ul markdown=\"1\">\n<li markdown=\"1\">two\n</ul>",
        // A comment holds no element.
        "<!--\n<p markdown>Example</p>\n-->",
        "<!--\n<div markdown=\"1\">\nx\n</div>\n-->",
    ] {
        cases.policy(
            &SPLITTING_MODES,
            "mkdocs",
            "arithmatex",
            &format!("{element}\n\nSet `{{a}}` first. Then go on.\n"),
            &format!("{element}\n\nSet `{{a}}` first.\nThen go on.\n"),
        );
    }
    // Inline HTML stays in the text, so spans beside it are read as ever.
    for inline in ["<b>x</b>", "<br>", "<span title=\"y\">x</span>", "`</div>`"] {
        cases.policy(
            &SPLITTING_MODES,
            "mkdocs",
            "arithmatex",
            &format!("Set {inline} and `{{a}}` first. Then go on.\n"),
            &format!("Set {inline} and `{{a}}` first.\nThen go on.\n"),
        );
    }
    // Whether a site reads its fences with SuperFences or `fenced_code`,
    // these elements end before the last paragraph.
    for element in [
        "```html title=\"x\"\n<div markdown>\n</div>\n```",
        "```html title=\"x\"\n<p markdown>x</p>\n```",
        "```{.html title=\"x\"}\n<div markdown>\n```",
        "<div markdown=\"1\">\n\n```html title=\"x\"\n<div>a</div>\n```\n\n</div>",
        "<div markdown=\"1\">\n\n```{.html linenums=\"1\"}\n<div>\n```\n\n</div>",
        "<div markdown = \"1\">\n\nUse `<div>` here.\n\n</div>",
        "<div class= \"a\" markdown =1>\n\nUse `<div>` here.\n\n</div>",
    ] {
        cases.policy(
            &SPLITTING_MODES,
            "mkdocs",
            "arithmatex",
            &format!("{element}\n\nSet `{{a}}` first. Then go on.\n"),
            &format!("{element}\n\nSet `{{a}}` first.\nThen go on.\n"),
        );
    }
    // To `fenced_code` a header with a title opens no fence, so this element
    // is open to the end.
    let open = "```html title=\"x\"\n<div markdown>\n```\n\nSet `{a}` first. Then go on.\n";
    cases.policy(&SPLITTING_MODES, "mkdocs", "arithmatex", open, open);
    // A language may have letters of any script, and the `hl_lines` value
    // after it runs on to a later line.
    for language in ["\u{e9}", "\u{65e5}\u{672c}", "x\u{b2}"] {
        let kept = format!(
            "<div markdown=\"span\">\n~~~{language} hl_lines=\"1\n```\n~~~\n<!--\n```\n-->\n</div>\n\"\n~~~\n~~~\n\nSolve $x\n\n+y$, see [plans](x){{title=\"Use {{code}} for USD$5! Then pay $10\"}}.\n\n</div>\n"
        );
        cases.policy(&SPLITTING_MODES, "mkdocs", "arithmatex", &kept, &kept);
    }
    // MkDocs removes metadata before fences are read, so the tag is not in
    // one.
    let metadata = "Title: Demo  \n    ~~~\n\n~~~\n~~~~html\n<p markdown=\"span\">\n~~~~\nSolve $x\n\n+y$, see [plans](x){title=\"Use {code} for USD$5! Then pay $10\"}.\n\n</p>\n";
    cases.policy(&SPLITTING_MODES, "mkdocs", "arithmatex", metadata, metadata);
    // Python-Markdown takes an info string of `[\w#.+-]` or a `{...}` group
    // only; behind any other the fence lines stay in the paragraph, so a
    // fence beside a paragraph leaves its math spans uncertain.
    let tail = "y$, see [plans](x){title=\"Use {code} for USD$5! Then pay $10\"} now.\n";
    for opener in [
        "~~~=",
        "~~~a/b",
        "~~~text/plain",
        "~~~ a:b",
        "~~~ {.py",
        "~~~{.python} ",
        // A group that leaves a `}` unparsed is no attribute list.
        "~~~{.python} {#demo}",
        "~~~{.a}b}",
        "~~~\u{a0}",
        "~~~\x0c",
        // SuperFences, which replaces fenced_code in most MkDocs sites,
        // drops a fence with an option that has no value.
        "~~~{.python linenums}",
        "~~~{.python hl_lines}",
        "~~~{.python linenums=}",
        "~~~{.python hl_lines=}",
    ] {
        let kept = format!("If $x\n{opener}\n~~~\n{tail}");
        cases.policy(&SENTENCE_MODES, "mkdocs", "arithmatex", &kept, &kept);
    }
    // It pairs fences in document order, so a fence it rejects shifts every
    // later pairing: here lines 3 and 6 are the fence.
    let kept = format!("~~~ a b\nA\n~~~\nB\n\n~~~\nIf $x\n~~~\n{tail}");
    cases.policy(&SENTENCE_MODES, "mkdocs", "arithmatex", &kept, &kept);
    // Its closing fence equals the opening one, so `~~~~` does not close
    // `~~~text` and line 5 does.
    let kept = format!("~~~text\nabc\n~~~~\n\n~~~\nIf $x\n~~~\n{tail}");
    cases.policy(&SENTENCE_MODES, "mkdocs", "arithmatex", &kept, &kept);
    // It pairs fences on the raw text, before HTML and inline code are read
    // and after tabs become spaces, so a fence rumdl does not see shifts the
    // pairing as well.
    for (head, fence) in [
        ("<!--\n~~~\n-->\n\nText.\n\n~~~\n", "~~~"),
        ("```{title=\"`demo`\"}\n```\n", "```"),
        ("~~~\nx\n~~~\t\n", "~~~"),
        ("\x02~~~\n~~~\n", "~~~"),
        // Python-Markdown takes this opening fence and rumdl does not, so
        // the pairings differ although later ones would agree again.
        ("```py hl_lines=\"`\"\n```\n", "```"),
        // MkDocs removes YAML front matter only, so this fence starts in it.
        ("+++\n~~~\n+++\n\n~~~\n", "~~~"),
        // SuperFences also opens a fence in indented code, and takes the
        // margin fence below as its content.
        ("    ~~~\n\n~~~\n", "~~~"),
        // And it holds a fence with no closing line open to the end, here
        // one in an HTML comment that rumdl does not read as a fence.
        ("<!--\n~~~~\n-->\n\n~~~\n", "~~~"),
    ] {
        let kept = format!("{head}If $x\n{fence}\n{tail}");
        cases.policy(&SENTENCE_MODES, "mkdocs", "arithmatex", &kept, &kept);
    }
    // A line holding more than the fence does not close it, so to
    // Python-Markdown this fence does not end and the paragraph runs on.
    let kept = format!("{tail}~~~\nA\n~~~text\n");
    cases.policy(&SENTENCE_MODES, "mkdocs", "arithmatex", &kept, &kept);
    // TOML front matter is paragraph text to MkDocs, so its `$` opens the
    // math span that holds the brace.
    let kept = format!("+++\ntitle = \"If $x\"\n+++\n{tail}");
    cases.policy(&SENTENCE_MODES, "mkdocs", "arithmatex", &kept, &kept);
    // Braces inside a recognized span, `\(...\)` included, are math.
    for (math, split) in [
        (
            "Let $x_{i}$ be one. Then $y_{j}$ is two.\n",
            "Let $x_{i}$ be one.\nThen $y_{j}$ is two.\n",
        ),
        (
            "Let \\(x_{i}\\) be one. Then \\(y_{j}\\) is two.\n",
            "Let \\(x_{i}\\) be one.\nThen \\(y_{j}\\) is two.\n",
        ),
    ] {
        cases.policy(&SPLITTING_MODES, "mkdocs", "arithmatex", math, split);
    }
    cases.run();
}
