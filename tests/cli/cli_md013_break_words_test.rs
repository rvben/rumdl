//! Project-specific semantic break words extend the built-in English list.

use std::{collections::BTreeMap, fs, path::Path, process::Command};

fn run(command: &str, dir: &Path) -> std::process::Output {
    run_with(command, dir, &[])
}

fn run_with(command: &str, dir: &Path, overrides: &[&str]) -> std::process::Output {
    configured_command(command, dir, overrides)
        .arg("doc.md")
        .output()
        .unwrap()
}

fn configured_command(command: &str, dir: &Path, overrides: &[impl AsRef<std::ffi::OsStr>]) -> Command {
    let mut process = Command::new(env!("CARGO_BIN_EXE_rumdl"));
    process.current_dir(dir).args([
        command,
        "--no-cache",
        "--enable",
        "MD013",
        "--deny-config-warnings",
        "--output-format",
        "concise",
        "--config",
        ".rumdl.toml",
    ]);
    for setting in overrides {
        process.arg("-c").arg(setting);
    }
    process
}

type Examples = Vec<(String, String)>;

/// Group examples within one test by the settings and commands they exercise.
/// Separate files keep document boundaries and line endings observable.
#[derive(Default)]
struct ReflowCases {
    semantic: BTreeMap<(String, Vec<String>), Examples>,
    footnotes: BTreeMap<(String, usize), Examples>,
}

impl ReflowCases {
    fn inline_reflow(&mut self, flavor: &str, examples: &[(&str, &str)]) {
        self.reflow_with(flavor, examples, &[]);
    }

    fn reflow_with(&mut self, flavor: &str, examples: &[(&str, &str)], overrides: &[&str]) {
        let key = (flavor.to_owned(), overrides.iter().map(|s| (*s).to_owned()).collect());
        self.semantic.entry(key).or_default().extend(
            examples
                .iter()
                .map(|&(input, expected)| (input.to_owned(), expected.to_owned())),
        );
    }

    fn narrow_footnote(&mut self, flavor: &str, input: &str, expected: &str) {
        self.footnote_width(flavor, input, expected, 20);
    }

    fn footnote_width(&mut self, flavor: &str, input: &str, expected: &str, width: usize) {
        self.footnotes
            .entry((flavor.to_owned(), width))
            .or_default()
            .push((input.to_owned(), expected.to_owned()));
    }

    fn pandoc_example(&mut self, example: &str) {
        let input = format!("{example}\n\n[^2]: Separate footnote\n");
        let expected = format!("{example}\n\n[^2]: Separate\n    footnote\n");
        for flavor in ["pandoc", "quarto"] {
            self.narrow_footnote(flavor, &input, &expected);
        }
    }

    fn run(self) {
        assert!(!self.semantic.is_empty() || !self.footnotes.is_empty());
        for ((flavor, overrides), examples) in self.semantic {
            let config = format!(
                "[global]\nflavor = \"{flavor}\"\n\n[MD013]\nreflow = true\nline-length = 80\nreflow-mode = \"semantic-line-breaks\"\n"
            );
            run_examples(&config, &overrides, &examples, ["fmt", "check"]);
        }
        // Literal examples can retain an advisory at narrow widths. Check
        // convergence independently of the remaining warnings.
        for ((flavor, width), examples) in self.footnotes {
            let config = format!("[global]\nflavor='{flavor}'\n[MD013]\nreflow=true\nline-length={width}\n");
            run_examples(&config, &[], &examples, ["fmt", "fmt"]);
        }
    }
}

fn write_inputs(dir: &Path, inputs: impl IntoIterator<Item = impl AsRef<str>>) -> Vec<String> {
    inputs
        .into_iter()
        .enumerate()
        .map(|(i, input)| {
            let file = format!("doc{i}.md");
            fs::write(dir.join(&file), input.as_ref()).unwrap();
            file
        })
        .collect()
}

fn run_examples<const N: usize>(
    config: &str,
    overrides: &[String],
    examples: &[(String, String)],
    commands: [&str; N],
) -> (tempfile::TempDir, Vec<String>) {
    assert!(!commands.is_empty());
    assert!(!examples.is_empty());
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join(".rumdl.toml"), config).unwrap();
    let files = write_inputs(dir.path(), examples.iter().map(|(input, _)| input));
    assert_eq!(files.len(), examples.len());
    for command in commands {
        let output = configured_command(command, dir.path(), overrides)
            .args(&files)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{command} {config} {overrides:?}: {output:?}\nInputs: {:?}",
            files
                .iter()
                .zip(examples)
                .map(|(file, (input, _))| (file, input))
                .collect::<Vec<_>>(),
        );
        for (file, (input, expected)) in files.iter().zip(examples) {
            let actual = fs::read_to_string(dir.path().join(file)).unwrap();
            assert_eq!(&actual, expected, "{command} {config} {overrides:?} {file}: {input:?}");
        }
    }
    (dir, files)
}

#[test]
fn semantic_reflow_can_break_at_an_ideographic_comma_without_adding_space() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join(".rumdl.toml"),
        "[MD013]\nreflow = true\nreflow-mode = \"semantic-line-breaks\"\nline-length = 36\n",
    )
    .unwrap();
    let path = dir.path().join("doc.md");
    let first = "この文章には説明が含まれており、";
    let rest = "後半には追加の情報が続きます。";
    for (mode, separator, break_line) in [
        ("join", "", true),
        ("space", "", false),
        ("space", " ", true),
        ("join", " ", false),
        ("join", "\u{a0}", false),
    ] {
        let input = format!("{first}{separator}{rest}\n");
        fs::write(&path, &input).unwrap();
        let setting = format!("MD013.cjk-soft-break=\"{mode}\"");
        let expected = if break_line {
            format!("{first}\n{rest}\n")
        } else {
            input
        };
        for _ in 0..2 {
            let output = run_with("fmt", dir.path(), &[&setting]);
            assert!(output.status.success(), "{mode}: {output:?}");
            assert_eq!(fs::read_to_string(&path).unwrap(), expected, "{mode}: {separator:?}");
        }
    }
    let input = format!("{first}{rest}\n");
    fs::write(&path, &input).unwrap();
    let output = run_with(
        "fmt",
        dir.path(),
        &[
            "MD013.cjk-soft-break=\"join\"",
            "MD013.reflow-mode=\"sentence-per-line\"",
        ],
    );
    assert!(output.status.success(), "{output:?}");
    assert_eq!(fs::read_to_string(path).unwrap(), input);
}

/// A sentence whose first comma lies beyond the line length has its first line
/// word-wrapped. The lines after it still break at clause punctuation and
/// break-words.
#[test]
fn semantic_reflow_resumes_at_later_split_points_after_a_forced_wrap() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join(".rumdl.toml"),
        "[global]\nline-length = 80\n\n[line-length]\nstrict = false\nreflow = true\nreflow-mode = \"semantic-line-breaks\"\ncode-blocks = false\n",
    )
    .unwrap();
    let path = dir.path().join("doc.md");
    fs::write(
        &path,
        "Create a full plan for changes to the overall system to transition from the bitter lesson, fragile version that tells you how to do your job, to moving the harness to only being about exactly what the users want done and what the ideal output looks like, combined with which tools you have available to use.\n",
    )
    .unwrap();
    let expected = "Create a full plan for changes to the overall system to transition from the\n\
                    bitter lesson, fragile version that tells you how to do your job,\n\
                    to moving the harness to only being about exactly what the users want done\n\
                    and what the ideal output looks like,\n\
                    combined with which tools you have available to use.\n";

    for pass in ["first", "second"] {
        let output = run("format", dir.path());
        assert!(output.status.success(), "{pass} pass: {output:?}");
        assert_eq!(fs::read_to_string(&path).unwrap(), expected, "{pass} pass");
    }
    let check = run("check", dir.path());
    assert!(check.status.success(), "{check:?}");
}

/// An editor applies a single diagnostic, even when the CLI formatter
/// would otherwise be able to run another pass.
#[test]
fn semantic_reflow_fixes_equivalent_gaps_in_one_edit() {
    check_prose_edits("standard");
    for flavor in ["pandoc", "quarto", "mkdocs"] {
        check_prose_edits(flavor);
    }
}

fn check_prose_edits(flavor: &str) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("doc.md");
    let check = || {
        Command::new(env!("CARGO_BIN_EXE_rumdl"))
            .current_dir(dir.path())
            .args([
                "check",
                "--isolated",
                "--flavor",
                flavor,
                "--no-cache",
                "--enable",
                "MD013",
                "--output-format",
                "json",
                "-c",
                "MD013.line-length=20",
                "-c",
                "MD013.reflow=true",
                "-c",
                "MD013.reflow-mode=\"semantic-line-breaks\"",
                "doc.md",
            ])
            .output()
            .unwrap()
    };
    let apply_once = |mut input: String, sentences: usize| {
        fs::write(&path, &input).unwrap();
        let first = check();
        assert_eq!(first.status.code(), Some(1), "{first:?}");
        let diagnostics: Vec<serde_json::Value> = serde_json::from_slice(&first.stdout).unwrap();
        assert_eq!(diagnostics.len(), 1);
        assert_eq!(diagnostics[0]["rule"], "MD013");
        assert_eq!(
            diagnostics[0]["message"],
            format!("Paragraph should use semantic line breaks ({sentences} sentences)")
        );
        let fix = &diagnostics[0]["fix"];
        let offset = |key: &str| fix["range"][key].as_u64().unwrap() as usize;
        input.replace_range(offset("start")..offset("end"), fix["replacement"].as_str().unwrap());
        fs::write(&path, &input).unwrap();
        let next = check();
        assert!(next.status.success(), "{input:?}: {next:?}");
        input
    };
    assert_eq!(
        apply_once("After many attempts today, we all went home!\t\n".to_string(), 1),
        "After many attempts\ntoday,\nwe all went home!\n",
        "{flavor}"
    );
    if flavor != "standard" {
        return;
    }
    for gap in [" ", "  ", "\t"] {
        let input = format!("After{gap}many attempts today, we all came through!\n");
        assert_eq!(
            apply_once(input, 1),
            "After many attempts\ntoday,\nwe all came through!\n",
            "{gap:?}"
        );
    }
    assert_eq!(
        apply_once("After many attempts today, we all came through!\r\n".to_string(), 1),
        "After many attempts\r\ntoday,\r\nwe all came through!\r\n"
    );
    assert_eq!(
        apply_once(
            "First step here.\tAfter many attempts today, we all came through!\n".to_string(),
            2
        ),
        "First step here.\nAfter many attempts\ntoday,\nwe all came through!\n"
    );
    assert_eq!(
        apply_once("After many attempts today, we came.\tEveryone won.\n".to_string(), 2),
        "After many attempts\ntoday, we came.\nEveryone won.\n"
    );
    for (input, expected, count) in [
        ("First.\tSecond word.\nThird.\n", "First.\nSecond word.\nThird.\n", 3),
        (
            "After many attempts\n today, we all came through!\n",
            "After many attempts\ntoday,\nwe all came through!\n",
            1,
        ),
        (
            "Ready.\tWe arrived and so\twe all went home.\n",
            "Ready.\nWe arrived and\nso we all went home.\n",
            2,
        ),
        (
            "Ready.\tStudy hard  and play, then go home.\n",
            "Ready.\nStudy hard and play,\nthen go home.\n",
            2,
        ),
        (
            "Aaaa bbbb cccccc,  x, eeee ffff gggg hhhhh, iiii jjjj kkkk last.\n",
            "Aaaa bbbb cccccc, x,\neeee ffff gggg\nhhhhh,\niiii jjjj kkkk last.\n",
            1,
        ),
    ] {
        assert_eq!(apply_once(input.to_string(), count), expected, "{input:?}");
    }
}

/// Identical lines can be prose, literal text or cells in a multiline
/// table. Any markup anywhere keeps the entire file on ordinary wrapping.
#[test]
fn semantic_reflow_resumes_only_in_prose_files_in_every_flavor() {
    let dir = tempfile::tempdir().unwrap();
    let prose = "After many attempts\ntoday, we all came\nthrough!\n";
    let expected = "After many attempts\ntoday,\nwe all came through!\n";
    let mixed = [
        format!("# Heading\n\n{prose}"),
        format!("title: Hello world\n\n{prose}"),
        "id: introductionpage\ntitle: Introduction\nauthor: Test\n\nBody text.\n".to_string(),
        "١. we tried our best\ntoday, we succeeded\n٢. we tried again\n".to_string(),
        "١. we tried our best\ntoday, ٢. we won the\nrace!\n".to_string(),
        format!("{prose}\n- Item\n"),
        format!("{prose}\n1. Item\n"),
        format!("{prose}\nA.  Item\n"),
        format!("**Bold**\n\n{prose}"),
        format!("First  \nNext\n\n{prose}"),
        format!("~~~\ncode\n~~~\n\n{prose}"),
        format!("<dialog open><pre>\n\n{prose}\n</pre></dialog>\n"),
        format!("<div><textarea>\n\n{prose}\n</textarea></div>\n"),
        format!("[text][x]\n\n[x]: url \"Title\n\u{00a0}\n{prose}\u{3000}\nend\"\n"),
        format!("{{% set msg = \"BEGIN\n\n{prose}\nEND\" %}}\n"),
        format!("\\begin{{verbatim}}\n\n{prose}\n\\end{{verbatim}}\n"),
        format!("{{{{< highlight text >}}}}\n\n{prose}\n{{{{< /highlight >}}}}\n"),
        format!("%%\n\n{prose}\n%%\n"),
        "--------------------\nDepartment Task\n---------- ---------\nDesign     Mockups\n\n\
         Operations review\nMarketing, analysis\nHR\n\nFinance    Reports\n--------------------\n"
            .to_string(),
    ];
    let path = dir.path().join("plain.md");
    for flavor in [
        "standard",
        "mkdocs",
        "mdx",
        "pandoc",
        "quarto",
        "obsidian",
        "kramdown",
        "azure_devops",
        "myst",
        "hugo",
        "mdg",
        "gh-aw",
    ] {
        fs::write(&path, format!("First paragraph.\n\n{prose}")).unwrap();
        let indented = dir.path().join("indented.md");
        fs::write(&indented, format!("    code\n\n{prose}")).unwrap();
        for (i, input) in mixed.iter().enumerate() {
            fs::write(dir.path().join(format!("mixed-{i}.md")), input).unwrap();
        }
        let run = |cmd: &str| {
            Command::new(env!("CARGO_BIN_EXE_rumdl"))
                .current_dir(dir.path())
                .args([
                    cmd,
                    "--isolated",
                    "--no-cache",
                    "--enable",
                    "MD013",
                    "--flavor",
                    flavor,
                    "-c",
                    "MD013.line-length=20",
                    "-c",
                    "MD013.reflow=true",
                    "-c",
                    "MD013.reflow-mode=\"semantic-line-breaks\"",
                    ".",
                ])
                .output()
                .unwrap()
        };
        let fmt = run("fmt");
        assert!(fmt.status.success(), "{flavor}: {fmt:?}");
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            format!("First paragraph.\n\n{expected}"),
            "{flavor}"
        );
        // MDX has no indented code blocks. The same bytes in that
        // flavor are two plain paragraphs.
        let tail = if flavor == "mdx" { expected } else { prose };
        assert_eq!(
            fs::read_to_string(&indented).unwrap(),
            format!("    code\n\n{tail}"),
            "{flavor}"
        );
        for (i, input) in mixed.iter().enumerate() {
            let actual = fs::read_to_string(dir.path().join(format!("mixed-{i}.md"))).unwrap();
            assert_eq!(&actual, input, "{flavor}, fixture {i}");
        }
        let check = run("check");
        assert!(check.status.success(), "{flavor}: {check:?}");
    }
}

#[test]
fn semantic_reflow_keeps_the_column_before_a_trailing_tab() {
    let mut cases = ReflowCases::default();
    // Wrapping before See loses a hard break. Wrapping before First creates one.
    for flavor in ["pandoc", "quarto", "mkdocs"] {
        for word in ["First", "See", "猫猫猫"] {
            for gap in ["\t", " \t", "\t ", "\t\t"] {
                let input = format!("One. Two. {word}{gap}\nSecond.\n");
                cases.inline_reflow(flavor, &[(&input, &input)]);
            }
        }
    }
    cases.inline_reflow("standard", &[("First\t\nSecond.\n", "First Second.\n")]);
    cases.run();
}

#[test]
fn semantic_reflow_preserves_pandoc_abbreviation_spacing() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("doc.md");
    for flavor in ["pandoc", "quarto"] {
        let config = format!(
            "[global]\nflavor = \"{flavor}\"\n\n[MD013]\nreflow = true\nreflow-mode = \"semantic-line-breaks\"\nline-length = 20\n"
        );
        fs::write(dir.path().join(".rumdl.toml"), &config).unwrap();
        let mut examples = Vec::new();
        for title in ["Dr.", "Prof.", "Mr.", "Jan.", "No."] {
            for gap in [" ", "\n", "\t"] {
                let input = format!("After many attempts\ntoday, I talked to\n{title}{gap}Smith today.\n");
                let expected = if gap == "\n" {
                    format!("After many attempts\ntoday,\nI talked to {title}\nSmith today.\n")
                } else {
                    format!("After many attempts\ntoday,\nI talked to\n{title} Smith today.\n")
                };
                examples.push((input, expected));
            }
        }
        run_examples(&config, &[], &examples, ["fmt", "check"]);
        fs::write(&path, "After many attempts today, I talked to Jan. Smith today.\n").unwrap();
        let setting = &["MD013.reflow-sentence-double-space=true"];
        let fmt = run_with("fmt", dir.path(), setting);
        assert!(fmt.status.success(), "{flavor}: {fmt:?}");
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "After many attempts\ntoday,\nI talked to\nJan. Smith today.\n"
        );
        let check = run_with("check", dir.path(), setting);
        assert!(check.status.success(), "{flavor}: {check:?}");

        for title in ["कीDr.", "a\u{05b0}Dr."] {
            let input = format!("After many attempts\ntoday, I met {title}\nvan Dyke.\n");
            fs::write(&path, &input).unwrap();
            let fmt = run("fmt", dir.path());
            assert!(fmt.status.success(), "{flavor}: {fmt:?}");
            assert_eq!(fs::read_to_string(&path).unwrap(), input, "{flavor}: {title}");
            assert!(run("check", dir.path()).status.success(), "{flavor}: {title}");
        }
        for title in ["ex-Dr.", "then-Gov.", "d'Jan.", "o’Dr.", "ex-c."] {
            let input = format!("After many attempts today, met {title}\nSmith again.\n");
            let expected = format!("After many attempts\ntoday, met {title}\nSmith again.\n");
            fs::write(&path, input).unwrap();
            let fmt = run("fmt", dir.path());
            assert!(fmt.status.success(), "{flavor}: {fmt:?}");
            assert_eq!(fs::read_to_string(&path).unwrap(), expected, "{flavor}: {title}");
        }

        let ordinary = "After many attempts today, we all came through! More news.\n";
        fs::write(&path, ordinary).unwrap();
        let fmt = run("fmt", dir.path());
        assert!(fmt.status.success(), "{flavor}: {fmt:?}");
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "After many attempts\ntoday,\nwe all came through!\nMore news.\n"
        );
    }
}

#[test]
fn semantic_reflow_keeps_visible_whitespace_after_terminal_abbreviations() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("doc.md");
    for flavor in ["pandoc", "quarto"] {
        fs::write(
            dir.path().join(".rumdl.toml"),
            format!("[global]\nflavor = \"{flavor}\"\n\n[MD013]\nreflow = true\nreflow-mode = \"semantic-line-breaks\"\nline-length = 20\n"),
        )
        .unwrap();
        for end in [" \n", "\t\n", " \r\n", " ", " \nMore people arrived.\n"] {
            let input = format!("Hello.\tAcme Inc.{end}");
            fs::write(&path, &input).unwrap();
            let fmt = run("fmt", dir.path());
            assert!(fmt.status.success(), "{flavor}: {fmt:?}");
            assert_eq!(fs::read_to_string(&path).unwrap(), input, "{flavor}: {end:?}");
            assert!(run("check", dir.path()).status.success());
        }
        fs::write(&path, "Hello.\tAcme Inc.\n").unwrap();
        assert!(run("fmt", dir.path()).status.success());
        assert_eq!(fs::read_to_string(&path).unwrap(), "Hello.\nAcme Inc.\n");
    }
}

#[test]
fn semantic_reflow_counts_sentences_across_pandoc_gaps() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("doc.md");
    for flavor in ["pandoc", "quarto"] {
        fs::write(
            dir.path().join(".rumdl.toml"),
            format!("[global]\nflavor = \"{flavor}\"\n\n[MD013]\nreflow = true\nreflow-mode = \"semantic-line-breaks\"\nline-length = 20\n"),
        )
        .unwrap();
        for gap in ["\n", " "] {
            fs::write(
                &path,
                format!("The font is 12 pt.{gap}We kept it for the second draft.\n"),
            )
            .unwrap();
            let check = run("check", dir.path());
            assert_eq!(check.status.code(), Some(1), "{check:?}");
            assert!(
                String::from_utf8_lossy(&check.stdout).contains("(2 sentences)"),
                "{flavor}: {check:?}"
            );
            let fmt = run("fmt", dir.path());
            assert!(fmt.status.success(), "{flavor}: {fmt:?}");
            assert!(fs::read_to_string(&path).unwrap().contains(&format!("pt.{gap}We")));
            assert!(run("check", dir.path()).status.success());
        }
    }
}

#[test]
fn semantic_reflow_matches_break_words_before_pandoc_gaps() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("doc.md");
    for flavor in ["pandoc", "quarto"] {
        fs::write(
            dir.path().join(".rumdl.toml"),
            format!("[global]\nflavor = \"{flavor}\"\n\n[MD013]\nreflow = true\nreflow-mode = \"semantic-line-breaks\"\nline-length = 26\nbreak-words = [\"vs.\"]\n"),
        )
        .unwrap();
        fs::write(&path, "The standard model vs. the basic model.\n").unwrap();
        let fmt = run("fmt", dir.path());
        assert!(fmt.status.success(), "{flavor}: {fmt:?}");
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "The standard model\nvs. the basic model.\n"
        );
        assert!(run("check", dir.path()).status.success());
    }
}

#[test]
fn semantic_reflow_keeps_pandoc_and_sentence_spacing_independent() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("doc.md");
    for flavor in ["pandoc", "quarto"] {
        fs::write(
            dir.path().join(".rumdl.toml"),
            format!("[global]\nflavor = \"{flavor}\"\n\n[MD013]\nreflow = true\nreflow-mode = \"semantic-line-breaks\"\nline-length = 30\nreflow-sentence-double-space = true\n"),
        )
        .unwrap();
        for (phrase, expected) in [
            ("Inc.  iOS", "Inc.  iOS"),
            ("Inc.   iOS", "Inc.  iOS"),
            ("Dr.  Smith", "Dr. Smith"),
            ("ex-Inc.  iOS", "ex-Inc.  iOS"),
            ("Inc. iOS", "Inc. iOS"),
        ] {
            fs::write(&path, format!("We hired Acme {phrase}\ndevelopers joined.\n")).unwrap();
            let fmt = run("fmt", dir.path());
            assert!(fmt.status.success(), "{flavor}: {fmt:?}");
            assert_eq!(
                fs::read_to_string(&path).unwrap(),
                format!("We hired Acme {expected}\ndevelopers joined.\n"),
                "{flavor}: {phrase:?}"
            );
            assert!(run("check", dir.path()).status.success(), "{flavor}: {phrase:?}");
        }
    }
}

#[test]
fn semantic_reflow_keeps_configured_spacing_inside_a_sentence() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join(".rumdl.toml"),
        "[MD013]\nreflow = true\nreflow-mode = \"semantic-line-breaks\"\nline-length = 20\nreflow-sentence-double-space = true\n",
    )
    .unwrap();
    let path = dir.path().join("doc.md");
    fs::write(&path, "After many attempts today, it ran.  iOS works too.\n").unwrap();
    let fmt = run("fmt", dir.path());
    assert!(fmt.status.success(), "{fmt:?}");
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        "After many attempts\ntoday, it ran.  iOS\nworks too.\n"
    );
    let check = run("check", dir.path());
    assert!(check.status.success(), "{check:?}");
    fs::write(&path, "After many attempts today, we all came through!\n").unwrap();
    let fmt = run("fmt", dir.path());
    assert!(fmt.status.success(), "{fmt:?}");
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        "After many attempts\ntoday,\nwe all came through!\n"
    );
    let check = run("check", dir.path());
    assert!(check.status.success(), "{check:?}");
}

#[test]
fn semantic_reflow_keeps_mdx_module_boundaries() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join(".rumdl.toml"),
        "[global]\nflavor = \"mdx\"\n\n[MD013]\nreflow = true\nreflow-mode = \"semantic-line-breaks\"\nline-length = 20\n",
    )
    .unwrap();
    let path = dir.path().join("doc.md");
    for input in [
        "export default true;\n\nAfter many attempts\ntoday, we all came\nthrough!\n",
        "After many attempts\ntoday, export\ndefault true;\n",
        "After many attempts\ntoday, import the\nfiles once more.\n",
    ] {
        fs::write(&path, input).unwrap();
        let fmt = run("fmt", dir.path());
        assert!(fmt.status.success(), "{fmt:?}");
        assert_eq!(fs::read_to_string(&path).unwrap(), input);
        let check = run("check", dir.path());
        assert!(check.status.success(), "{check:?}");
    }
}

#[test]
fn custom_break_words_extend_the_semantic_reflow_defaults() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join(".rumdl.toml"),
        "[MD013]\nreflow = true\nreflow-mode = \"semantic-line-breaks\"\nline-length = 60\nbreak-words = [\"parce\"]\n",
    )
    .unwrap();
    let path = dir.path().join("doc.md");
    fs::write(
        &path,
        "Cette explication donne assez de contexte parce que la suite explique les conséquences.\n\nThis explanation gives enough background and the remaining words describe the details.\n",
    )
    .unwrap();
    let output = run("fmt", dir.path());
    assert!(output.status.success(), "{output:?}");
    let expected = "Cette explication donne assez de contexte\nparce que la suite explique les conséquences.\n\nThis explanation gives enough background\nand the remaining words describe the details.\n";
    assert_eq!(fs::read_to_string(&path).unwrap(), expected);
    let check = run("check", dir.path());
    assert!(check.status.success(), "{check:?}");
    let repeated = run("fmt", dir.path());
    assert!(repeated.status.success(), "{repeated:?}");
    assert_eq!(fs::read_to_string(&path).unwrap(), expected);
}

#[test]
fn break_words_accept_aliases_and_unicode_case_without_changing_source_bytes() {
    for (key, words, input, expected) in [
        (
            "break_words",
            "[\"über\", \"\", \"über\"]",
            "İstanbul erklärt zuerst die wichtigsten Grundlagen ÜBER die wir später ausführlich sprechen.\n",
            "İstanbul erklärt zuerst die wichtigsten Grundlagen\nÜBER die wir später ausführlich sprechen.\n",
        ),
        (
            "break-words",
            "[\"straße\"]",
            "Diese Erklärung gibt genügend Kontext STRASSE und folgt dem vereinbarten Beispiel.\n",
            "Diese Erklärung gibt genügend Kontext\nSTRASSE und folgt dem vereinbarten Beispiel.\n",
        ),
    ] {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join(".rumdl.toml"),
            format!(
                "[MD013]\nreflow = true\nreflow-mode = \"semantic-line-breaks\"\nline-length = 60\n{key} = {words}\n"
            ),
        )
        .unwrap();
        let path = dir.path().join("doc.md");
        fs::write(&path, input).unwrap();
        let output = run("fmt", dir.path());
        assert!(output.status.success(), "{key}: {output:?}");
        assert_eq!(fs::read_to_string(&path).unwrap(), expected);
        let check = run("check", dir.path());
        assert!(check.status.success(), "{key}: {check:?}");
        let repeated = run("fmt", dir.path());
        assert!(repeated.status.success(), "{repeated:?}");
        assert_eq!(fs::read_to_string(&path).unwrap(), expected);
    }
}

#[test]
fn inline_break_words_override_file_settings() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join(".rumdl.toml"),
        "[MD013]\nreflow = true\nreflow-mode = \"semantic-line-breaks\"\nline-length = 60\nbreak-words = [\"puisque\"]\n",
    )
    .unwrap();
    let path = dir.path().join("doc.md");
    fs::write(
        &path,
        "Cette explication donne assez de contexte PARCE que la suite explique les conséquences.\n",
    )
    .unwrap();
    let output = run_with("fmt", dir.path(), &["MD013.break-words=[\"parce\"]"]);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        "Cette explication donne assez de contexte\nPARCE que la suite explique les conséquences.\n"
    );
}

#[test]
fn custom_words_respect_whole_words_and_inline_protection() {
    for input in [
        "This explanation supplies sufficient context parceled into several additional sections for readers.\n",
        "This explanation supplies sufficient context `words parce more words` followed by details.\n",
        "This explanation supplies sufficient context [words parce more words](https://example.com) followed by details.\n",
        "Notes (this explanation supplies sufficient context parce que more words) followed by the details.\n",
    ] {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join(".rumdl.toml"),
            "[MD013]\nreflow = true\nreflow-mode = \"semantic-line-breaks\"\nline-length = 60\nbreak-words = [\"parce\"]\n",
        ).unwrap();
        let path = dir.path().join("doc.md");
        fs::write(&path, input).unwrap();
        let baseline = run_with("fmt", dir.path(), &["MD013.break-words=[]"]);
        assert!(baseline.status.success(), "{baseline:?}");
        let expected = fs::read_to_string(&path).unwrap();
        fs::write(&path, input).unwrap();
        let custom = run("fmt", dir.path());
        assert!(custom.status.success(), "{input:?}: {custom:?}");
        assert_eq!(fs::read_to_string(&path).unwrap(), expected, "{input:?}");
        let check = run("check", dir.path());
        assert!(check.status.success(), "{input:?}: {check:?}");
    }
}

#[test]
fn custom_break_words_do_not_change_other_reflow_modes() {
    for mode in ["default", "normalize", "sentence-per-line", "sentence-pack"] {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join(".rumdl.toml"),
            format!("[MD013]\nreflow = true\nreflow-mode = {mode:?}\nline-length = 60\nbreak-words = [\"parce\"]\n"),
        )
        .unwrap();
        let path = dir.path().join("doc.md");
        let input = "Cette explication donne assez de contexte parce que la suite explique les conséquences.\n";
        fs::write(&path, input).unwrap();
        let baseline = run_with("fmt", dir.path(), &["MD013.break-words=[]"]);
        assert!(baseline.status.success(), "{mode}: {baseline:?}");
        let expected = fs::read_to_string(&path).unwrap();
        fs::write(&path, input).unwrap();
        let custom = run("fmt", dir.path());
        assert!(custom.status.success(), "{mode}: {custom:?}");
        assert_eq!(fs::read_to_string(&path).unwrap(), expected, "{mode}");
    }
}

#[test]
fn semantic_reflow_keeps_tabs_inside_markup_and_formats_independent_prose() {
    let mut cases = ReflowCases::default();
    for flavor in ["pandoc", "quarto", "mkdocs"] {
        let mut protected = String::new();
        for fragment in [
            "[x](url~\" title\")",
            "[x](url~\"Title \" )",
            "[x](<file~name>)",
            "[a](x [b](y~\"title\") z",
            "[x][annual~report]",
            "[x](url \"My title~here\")",
            "[x]{title=\"a~b\"}",
            "[see @a;~.@b]",
            "[see @a;~a_@b]",
            r"[see @a, \verb+a;b+;~@b]",
            "x^2^[unit]{#id~.foo}",
            "[x](url~'the dog's bone')",
            "[text](url)~next",
            "`a~b`",
        ] {
            for gap in ["\t\n", "\t\t\n"] {
                protected.push_str(&format!("One. Two. {} done. More.\n\n", fragment.replace('~', gap)));
            }
        }
        let input = format!("First. Second.\n\n{protected}Third. Fourth.\n");
        let expected = format!("First.\nSecond.\n\n{protected}Third.\nFourth.\n");
        cases.inline_reflow(
            flavor,
            &[
                (&input, &expected),
                (&input.replace('\n', "\r\n"), &expected.replace('\n', "\r\n")),
            ],
        );
    }
    cases.run();
}

#[test]
fn semantic_reflow_preserves_tabbed_mkdocs_containers() {
    let mut cases = ReflowCases::default();
    for (marker, indent) in [
        ("!!! note", "    "),
        ("=== \"Tab\"", "    "),
        ("!!! note\n\n    !!! warning", "        "),
    ] {
        for body in [
            "One. Two. See\t\nnext.",
            "One. Two. [text](a b\t\t\n\"title\") done. More.",
        ] {
            let input = format!("{marker}\n\n{indent}{}\n", body.replace('\n', &format!("\n{indent}")));
            cases.inline_reflow("mkdocs", &[(&input, &input)]);
        }
    }
    cases.run();
}

#[test]
fn semantic_reflow_keeps_real_tab_breaks_in_containers_and_notes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("doc.md");
    for flavor in ["pandoc", "quarto"] {
        fs::write(
            dir.path().join(".rumdl.toml"),
            format!("[global]\nflavor = \"{flavor}\"\n\n[MD013]\nreflow = true\nline-length = 80\nreflow-mode = \"semantic-line-breaks\"\n"),
        ).unwrap();
        for input in [
            "Text^[See @smith2020\t\t\nfor details.] continues.\n",
            "# Notes [draft\nAsk @editor\t\t\nfor review]\n",
            "- [see @key\t\t\n  more\n- end]\n",
            "- [a](foo\t\t\n  bar\n- baz)\n",
            "- First\t\t\n  second.\n",
            "> First\t\t\n> second.\n",
            "[^a]: First\t\t\n    second.\n\nSee [^a].\n",
            "One. Two. text[^1]{.a\t\t\n.b} done. More.\n\n[^1]: note\n",
            "Hello [see @key\t\t\ntext]{.foo} world.\n",
        ] {
            fs::write(&path, format!("{input}\nAnother sentence. And another.\n")).unwrap();
            let fmt = run("fmt", dir.path());
            assert!(fmt.status.success(), "{flavor}: {fmt:?}");
            assert_eq!(
                fs::read_to_string(&path).unwrap(),
                format!("{input}\nAnother sentence.\nAnd another.\n"),
                "{flavor}: {input:?}"
            );
            assert!(run("check", dir.path()).status.success(), "{flavor}: {input:?}");
        }
    }
}

fn length_warnings(dir: &Path) -> Vec<serde_json::Value> {
    length_warnings_for(dir, &["doc.md"])
}

fn length_warnings_for(dir: &Path, files: &[impl AsRef<std::ffi::OsStr>]) -> Vec<serde_json::Value> {
    let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
        .current_dir(dir)
        .args([
            "check",
            "--enable",
            "MD013",
            "--no-cache",
            "--output-format",
            "json",
            "--config",
            ".rumdl.toml",
        ])
        .args(files)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    serde_json::from_slice::<Vec<serde_json::Value>>(&output.stdout).unwrap()
}

#[test]
fn semantic_reflow_keeps_the_link_budget_after_a_plain_footnote_paragraph() {
    let mut cases = ReflowCases::default();
    let start = "Text.[^longer-label]\n\n[^longer-label]: Hi.\n\n";
    let prose = "    Good morning here comes another longer line of prose.";
    let link = "    [some more fancy words here xyz](url \"title aa\") and more.";
    let input = format!("{start}{prose}\n\n{link}\n");
    let expected = format!(
        "{start}    Good morning here comes\n    another longer line of prose.\n\n    [some more fancy\n    words here\n    xyz](url \"title aa\")\n    and more.\n"
    );
    cases.reflow_with(
        "standard",
        &[(&input, &expected)],
        &["MD013.line-length=33", "MD013.reflow-break-link-text=true"],
    );
    cases.run();
}

#[test]
fn reflow_charges_a_long_footnote_label_to_the_first_line_only() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("doc.md");
    for mode in ["default", "normalize", "semantic-line-breaks"] {
        fs::write(
            dir.path().join(".rumdl.toml"),
            format!("[global]\nflavor='pandoc'\n[MD013]\nreflow=true\nline-length=20\nreflow-mode='{mode}'\n"),
        )
        .unwrap();
        let input = "Text[^longer-label]\n\n[^longer-label]: The rest of the text fits on two lines.\n";
        fs::write(&path, input).unwrap();
        assert!(run("fmt", dir.path()).status.success());
        let fixed = fs::read_to_string(&path).unwrap();
        assert_eq!(
            fixed,
            "Text[^longer-label]\n\n[^longer-label]: The\n    rest of the text\n    fits on two\n    lines.\n"
        );
        assert!(run("check", dir.path()).status.success());
    }
}

#[test]
fn reflow_does_not_expose_a_definition_at_a_footnote_break() {
    let mut cases = ReflowCases::default();
    for flavor in ["pandoc", "quarto"] {
        let input = "Text[^1]\n\n[^1]: The cost is ~ 50  \n    More text.\n";
        let primary = "Text[^1]\n\n[^1]: The estimated costs ~ 50 today.\n";
        cases.reflow_with(flavor, &[(input, input), (primary, primary)], &["MD013.line-length=20"]);
    }
    cases.run();
}

#[test]
fn reflow_counts_footnote_prefixes_within_short_line_limits() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("doc.md");
    for mode in ["default", "normalize", "semantic-line-breaks"] {
        fs::write(
            dir.path().join(".rumdl.toml"),
            format!("[global]\nflavor='pandoc'\n[MD013]\nreflow=true\nline-length=20\nreflow-mode='{mode}'\n"),
        )
        .unwrap();
        let link = "[link](https://example.com/averylongpath)";
        fs::write(
            &path,
            format!("Text[^x]\n\n[^x]: See {link} Good afternoon x  \n    Next.\n"),
        )
        .unwrap();
        assert!(run("fmt", dir.path()).status.success());
        let fixed = fs::read_to_string(&path).unwrap();
        assert!(
            fixed.contains(link) && fixed.contains("x  \n    Next."),
            "{mode} {fixed:?}"
        );
        assert!(
            fixed.lines().filter(|l| !l.contains(link)).all(|l| l.len() <= 20),
            "{mode} {fixed:?}"
        );
        for marker in ["  ", "\\"] {
            let hard_break =
                format!("Text[^x]\n\n[^x]: Good afternoon{marker}\n    There is more text that will wrap.\n");
            fs::write(&path, hard_break).unwrap();
            assert!(run("fmt", dir.path()).status.success());
            let fixed = fs::read_to_string(&path).unwrap();
            assert!(
                fixed.contains(&format!("afternoon{marker}\n    There")),
                "{mode} {fixed:?}"
            );
            assert!(fixed.lines().all(|l| l.len() <= 20), "{mode} {fixed:?}");
            assert!(run("check", dir.path()).status.success(), "{mode} {fixed:?}");
        }
        for start in ["Text[^x]\n\n[^x]: ", "Text[^x]\n\n[^x]: One.\t\n    next.\n\n    "] {
            let text = "Good morning here comes another longer line of prose.\n";
            fs::write(&path, format!("{start}{text}")).unwrap();
            assert!(run("fmt", dir.path()).status.success());
            let formatted = fs::read_to_string(&path).unwrap();
            assert!(formatted.starts_with(start), "{formatted:?}");
            assert!(formatted.lines().all(|l| l.len() <= 20), "{mode} {formatted:?}");
            assert_eq!(
                formatted[start.len()..].split_whitespace().collect::<Vec<_>>(),
                text.split_whitespace().collect::<Vec<_>>()
            );
            assert!(run("check", dir.path()).status.success(), "{mode} {formatted:?}");
            assert!(run("fmt", dir.path()).status.success());
            assert_eq!(fs::read_to_string(&path).unwrap(), formatted);
        }
    }
}

#[test]
fn reflow_checks_for_tables_before_the_first_overlong_line() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("doc.md");
    fs::write(dir.path().join(".rumdl.toml"), "[MD013]\nreflow=true\nline-length=32\n").unwrap();
    let input = "Text[^x]\n\n[^x]: Hello.\n\n    Header |\n    --- |\n    First |\n    Second |\n\n    A very long paragraph of ordinary text that should wrap here.\n";
    fs::write(&path, input).unwrap();
    let warnings = length_warnings(dir.path());
    assert_eq!(warnings.len(), 1);
    assert_eq!(warnings[0]["fixable"], true);
    assert!(run("fmt", dir.path()).status.success());
    let expected = input.replace(
        "A very long paragraph of ordinary text that should wrap here.",
        "A very long paragraph of\n    ordinary text that should\n    wrap here.",
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), expected);
    assert!(run("check", dir.path()).status.success());
}

#[test]
fn reflow_preserves_a_deferred_marker_before_a_heading() {
    let mut cases = ReflowCases::default();
    for flavor in ["pandoc", "quarto", "mkdocs", "standard"] {
        for prefix in ["[^x]:\n    ", "[^x]: "] {
            let input = format!("Text[^x]\n\n{prefix}Header\n    ===\n\n    Short. More.\n");
            let expected = input.replace("Short. More.", "Short.\n    More.");
            cases.reflow_with(flavor, &[(&input, &expected)], &["MD013.line-length=20"]);
        }
    }
    cases.run();
}

#[test]
fn reflow_keeps_simple_table_rows_aligned_in_footnotes() {
    let mut cases = ReflowCases::default();
    for flavor in ["pandoc", "quarto"] {
        let start = "Text[^x]\n\n[^x]: Foo.\n\n    Category Earnings\n    -------- --------\n    Software Millions\n\n";
        let input = format!("{start}    A very long paragraph of ordinary text that should wrap here.\n");
        let expected =
            format!("{start}    A very long\n    paragraph of\n    ordinary text\n    that should wrap\n    here.\n");
        cases.reflow_with(
            flavor,
            &[(&input, &expected)],
            &["MD013.line-length=20", "MD013.reflow-mode='default'"],
        );
    }
    cases.run();
}

#[test]
fn reflow_keeps_multiline_table_rows_in_a_footnote() {
    let mut cases = ReflowCases::default();
    let table = "    -----------------\n    Category Earnings\n    -------- --------\n    Software Millions\n\n    Hardware Billions\n\n    Gameplay Hundreds\n    -----------------";
    let input = format!("Text[^x]\n\n[^x]: Foo.\n\n{table}\n\n    Short. More.\n");
    let expected = input.replace("Short. More.", "Short.\n    More.");
    cases.reflow_with("pandoc", &[(&input, &expected)], &["MD013.line-length=20"]);
    cases.run();
}

#[test]
fn reflow_fits_multiple_sentences_in_narrow_footnotes_with_double_spacing_enabled() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("doc.md");
    for mode in ["default", "normalize"] {
        fs::write(
            dir.path().join(".rumdl.toml"),
            format!("[MD013]\nreflow=true\nline-length=20\nreflow-mode='{mode}'\nreflow-sentence-double-space=true\n"),
        )
        .unwrap();
        let input = "[^1]: One two three. Four five six seven eight.\n";
        fs::write(&path, input).unwrap();
        assert!(run("fmt", dir.path()).status.success());
        let fixed = fs::read_to_string(&path).unwrap();
        assert!(fixed.lines().all(|l| l.len() <= 20), "{mode} {fixed:?}");
        assert_eq!(
            fixed.split_whitespace().collect::<Vec<_>>(),
            input.split_whitespace().collect::<Vec<_>>()
        );
        assert!(run("check", dir.path()).status.success());
        assert!(run("fmt", dir.path()).status.success());
        assert_eq!(fs::read_to_string(&path).unwrap(), fixed);
    }
}

#[test]
fn reflow_keeps_a_double_sentence_gap_in_a_narrow_footnote() {
    let mut cases = ReflowCases::default();
    let input = "Text[^x]\n\n[^x]: Hello there.  This is a long sentence with many words in it.\n";
    let expected = "Text[^x]\n\n[^x]: Hello there.  This\n    is a long sentence\n    with many words in\n    it.\n";
    for mode in ["default", "normalize"] {
        cases.reflow_with(
            "standard",
            &[(input, expected)],
            &[
                "MD013.line-length=24",
                "MD013.reflow-sentence-double-space=true",
                &format!("MD013.reflow-mode='{mode}'"),
            ],
        );
    }
    cases.run();
}

#[test]
fn reflow_wraps_before_the_thematic_break_in_a_footnote() {
    let mut cases = ReflowCases::default();
    let input = "Text[^x]\n\n[^x]: A very long sentence that should wrap before the thematic break.\n    - - -\n";
    let expected =
        "Text[^x]\n\n[^x]: A very long sentence\n    that should wrap before\n    the thematic break.\n    - - -\n";
    for flavor in ["standard", "pandoc", "quarto"] {
        cases.reflow_with(
            flavor,
            &[(input, expected)],
            &["MD013.line-length=30", "MD013.reflow-mode='default'"],
        );
    }
    cases.run();
}

#[test]
fn reflow_keeps_pandoc_fenced_examples_outside_notes() {
    let mut cases = ReflowCases::default();
    cases.pandoc_example("> ~~~markdown\n[^1]: Example footnote\n> ~~~");
    cases.pandoc_example("- ~~~\n[^1]: Example footnote\n  ~~~");
    cases.run();
}

#[test]
fn reflow_resolves_enclosing_fences_in_combined_edits() {
    let mut cases = ReflowCases::default();
    let source = "> ~~~\n[^1]: sample\n~~~\n\n[^2]: This footnote has enough ordinary words to exceed the limit.\n\n[^3]: Note\n";
    for tail in ["\n    # Title - one\n", "\n    A | B\n    - | -\n    a | b\n", ""] {
        let input = format!("{source}{tail}");
        let expected = input.replace("ordinary words", "ordinary\n    words");
        for flavor in ["pandoc", "quarto"] {
            cases.footnote_width(flavor, &input, &expected, 40);
        }
    }
    cases.run();
}

#[test]
fn reflow_keeps_competing_list_fences_opaque() {
    let mut cases = ReflowCases::default();
    for marker in ["-", "1."] {
        let block = format!("{marker} ~~~\n[^1]: Example footnote\n~~~\n\nprint('hello    world')\n\n~~~");
        cases.pandoc_example(&block);
        cases.footnote_width("pandoc", &block, &block, 20);
        let input = format!("{block}\n[^2]: Separate footnote\n");
        cases.footnote_width(
            "pandoc",
            &input,
            &input.replace("Separate footnote", "Separate\n    footnote"),
            20,
        );
    }
    cases.run();
}

#[test]
fn reflow_keeps_unicode_spaces_in_list_text() {
    let mut cases = ReflowCases::default();
    for gap in ['\u{a0}', '\u{202f}', '\u{3000}'] {
        let input = format!("- Item\n  > quote\n\n  {gap}Hello\n   words here\n");
        cases.footnote_width("standard", &input, &input, 80);
        let input = format!("- Item\n  > quote\n\n  {gap}Hello there nice people\n   words here\n");
        let expected = format!("- Item\n  > quote\n\n  {gap}Hello there nice\n  people words here\n");
        cases.footnote_width("standard", &input, &expected, 20);
    }
    cases.run();
}

#[test]
fn reflow_keeps_lazy_fence_closers_in_pandoc_notes() {
    let mut cases = ReflowCases::default();
    for opener in ["> ~~~sh", "- ~~~sh"] {
        for lead in ["", "    Foo\nlazy prose\n\n"] {
            let code = format!("See[^x].\n\n[^x]: Hello.\n\n{lead}    {opener}\n    echo hello everybody\n~~~");
            cases.pandoc_example(&code);
        }
    }
    let unmatched = "See[^x].\n\n[^x]: Hello.\n\n    > ~~~sh\n    echo hello everybody\n";
    cases.footnote_width(
        "pandoc",
        unmatched,
        &unmatched.replace("hello everybody", "hello\n    everybody"),
        20,
    );
    cases.run();
}

#[test]
fn reflow_keeps_lazy_table_rows_in_pandoc_notes() {
    let mut cases = ReflowCases::default();
    for lead in ["", "Hello.\n\n    ", "Hello.\n\n    Foo\nlazy prose\n\n    "] {
        cases.pandoc_example(&format!(
            "See[^x].\n\n[^x]: {lead}Category Earnings\n    -------- --------\nSoftware Millions"
        ));
    }
    cases.run();
}

#[test]
fn reflow_preserves_mkdocs_lazy_continuation_headings_and_terms() {
    let mut cases = ReflowCases::default();
    for marker in ["===", ": A definition", "    : A definition", "\n    : A definition"] {
        let input = format!("See[^1].\n\n[^1]: First.\n\n    Installation tips\n{marker}\n\n[^2]: Separate footnote\n");
        cases.footnote_width(
            "mkdocs",
            &input,
            &input.replace("Separate footnote", "Separate\n    footnote"),
            20,
        );
    }
    cases.run();
}

#[test]
fn reflow_keeps_complete_multiline_reference_definitions() {
    let mut cases = ReflowCases::default();
    for indent in ["", "    "] {
        let definition = format!("[link]:\n{indent}/url \"{}end\"\n", "word ".repeat(16));
        let input = format!("{definition}Read [link] here.\n");
        cases.footnote_width("standard", &input, &input, 80);
        let input = format!("{definition}Read [link] here. This is a long paragraph which needs to wrap.\n");
        let expected = format!("{definition}Read [link] here. This is a long\nparagraph which needs to wrap.\n");
        cases.footnote_width("standard", &input, &expected, 34);
    }
    cases.run();
}

#[test]
fn reflow_keeps_indented_pandoc_table_headers_outside_notes() {
    let mut cases = ReflowCases::default();
    cases.pandoc_example("    X Meaning\n----- -----------------\n[^1]: Example footnote");
    cases.run();
}

#[test]
fn reflow_keeps_pandoc_inline_examples_across_apparent_headings() {
    let mut cases = ReflowCases::default();
    for line in ["# Heading", "---", "<div>"] {
        cases.pandoc_example(&format!("See `\n{line}\n[^1]: Example footnote\n`."));
    }
    cases.run();
}

#[test]
fn reflow_keeps_pandoc_inline_math_across_note_labels() {
    let mut cases = ReflowCases::default();
    cases.pandoc_example("Use $x\n[^1%]: Example footnote\ny$ today.");
    cases.pandoc_example("> Use $x\n[^1%]: Example footnote\n> y$ today.");
    let input = "Use $4\n[^1]: Example footnote\nMy $2.\n";
    cases.footnote_width("pandoc", input, &input.replace("Example ", "Example\n    "), 20);
    cases.run();
}

#[test]
fn reflow_keeps_standalone_breaks_in_lists_and_notes() {
    let mut cases = ReflowCases::default();
    let note = "See[^x].\n\n[^x]: \\\n\n    # Heading\n";
    for mode in ["semantic-line-breaks", "sentence-per-line"] {
        cases.reflow_with("pandoc", &[(note, note)], &[&format!("MD013.reflow-mode=\"{mode}\"")]);
    }
    for (first, margin) in [
        ("- \\", "  "),
        ("1. \\", "   "),
        ("- First  \n  \\", "  "),
        ("[^x]: \\", "    "),
    ] {
        let input = format!(
            "{first}\n{margin}This is an example of a long paragraph which is very long and should wrap normally into two lines.\n"
        );
        let expected = input.replace("wrap normally", &format!("wrap\n{margin}normally"));
        cases.footnote_width("standard", &input, &expected, 80);
    }
    cases.run();
}

#[test]
fn reflow_preserves_mkdocs_indented_note_examples() {
    let mut cases = ReflowCases::default();
    let example = "Text\n  - Item\n\n    [^1]: We live in New York.\n";
    let input = format!("{example}\n[^2]: Separate footnote\n");
    let expected = format!("{example}\n[^2]: Separate\n    footnote\n");
    cases.footnote_width("mkdocs", &input, &expected, 20);
    cases.footnote_width(
        "mkdocs",
        "- Item\n\n    [^1]: We live in New York.\n",
        "- Item\n\n    [^1]: We live in\n    New York.\n",
        20,
    );
    cases.run();
}

#[test]
fn reflow_keeps_mkdocs_item_counts() {
    let mut cases = ReflowCases::default();
    for prefix in ["- ", "> - "] {
        let item = format!("{prefix}Please see example 2. Then continue reading.\n");
        cases.footnote_width("mkdocs", &item, &item, 22);
    }
    let input = "- Please see example a. Then continue reading.\n";
    let expected = "- Please see example\n    a. Then continue\n    reading.\n";
    cases.footnote_width("mkdocs", input, expected, 22);
    cases.run();
}

#[test]
fn reflow_preserves_footnote_examples_in_mkdocs_html_containers() {
    let mut cases = ReflowCases::default();
    for wrapper in ["div", "section", "article"] {
        for tag in ["pre", "textarea", "script", "style"] {
            let outer =
                format!("<{wrapper}>\n\n    <{tag}>\n\n[^1]: Example footnote\n\n    </{tag}>\n\n</{wrapper}>\n\n");
            let input = format!("{outer}[^2]: Example footnote\n");
            let expected = format!("{outer}[^2]: Example\n    footnote\n");
            cases.narrow_footnote("mkdocs", &input, &expected);
        }
    }
    cases.run();
}

#[test]
fn reflow_preserves_nested_pandoc_fences_with_lazy_content() {
    let mut cases = ReflowCases::default();
    for (open, close) in [
        ("- ~~~", "~~~"),
        ("- ~~~txt", "~~~~"),
        ("1. ~~~", "~~~"),
        ("- > ~~~", "> ~~~"),
        ("a. ~~~", "~~~"),
        ("> ~~~", "~~~"),
        ("> ```text", "```"),
        ("- ~~~~", "~~~~"),
        ("> ~~~", "> ~~~"),
        ("- ~~~", "  ~~~"),
    ] {
        let input = format!(
            "See[^x].\n\n[^x]: Hi.\n\n    {open}\n    echo Hello everybody\n    {close}\n\n    This is quite long\n"
        );
        let expected = input.replace("This is quite long", "This is quite\n    long");
        cases.narrow_footnote("pandoc", &input, &expected);
    }
    cases.run();
}

#[test]
fn reflow_keeps_both_fences_when_a_lazy_closer_can_open_another_block() {
    let mut cases = ReflowCases::default();
    for tail in [
        "      second long line here\n\n",
        "    second long line here\n\n    ~~~~~\n\n",
        "      second long line here\n\n    ~~~~~\n\n",
    ] {
        let input = format!(
            "See[^x].\n\n[^x]: Hi.\n\n    - ~~~\n    echo Hello everybody\n    ~~~\n\n{tail}    This is quite long\n"
        );
        let expected = input.replace("This is quite long", "This is quite\n    long");
        cases.narrow_footnote("pandoc", &input, &expected);
    }
    cases.run();
}

#[test]
fn reflow_keeps_the_payload_between_ambiguous_fences() {
    let mut cases = ReflowCases::default();
    for opener in ["- ~~~", "> ~~~", "- > ~~~"] {
        let mut input = format!("See[^x].\n\n[^x]: Hi.\n\n    {opener}\n    echo Hello everybody\n    ~~~\n");
        for _ in 0..4 {
            input.push_str("\n    another long line here\n\n    ~~~\n");
            cases.narrow_footnote("pandoc", &input, &input);
        }
    }
    cases.run();
}

#[test]
fn reflow_avoids_exposing_pandoc_list_markers_in_item_prose() {
    let mut cases = ReflowCases::default();
    for flavor in ["pandoc", "quarto"] {
        for marker in ["(a)", "(1)", "a.", "(i)", "i)", "(b)", "(iv)", "(@x)"] {
            let item = format!("- Consider this case {marker} before choosing an answer.");
            let input = format!("{item}\n\n  This is a separate paragraph here.\n");
            let expected = format!("{item}\n\n  This is a separate\n  paragraph here.\n");
            cases.footnote_width(flavor, &input, &expected, 20);
        }
        for word in ["(a):", "(and)"] {
            let input = format!("- Consider this case {word} before choosing an answer.\n");
            let expected = format!("- Consider this case\n  {word} before\n  choosing an\n  answer.\n");
            cases.footnote_width(flavor, &input, &expected, 20);
        }
        let nested = "- Intro\n  (a) before choosing an answer.\n";
        cases.footnote_width(flavor, nested, nested, 20);
        cases.footnote_width(
            flavor,
            "- Consider this case\n  (a) before choosing an answer.\n",
            "- Consider this case\n  (a) before\n  choosing an\n  answer.\n",
            20,
        );
        cases.footnote_width(
            flavor,
            "- Consider this case #. before choosing an answer.\n",
            "- Consider this\n  case #. before\n  choosing an\n  answer.\n",
            20,
        );
        cases.footnote_width(
            flavor,
            "- Consider this case A. before choosing an answer.\n",
            "- Consider this case\n  A. before choosing\n  an answer.\n",
            20,
        );
    }
    cases.footnote_width(
        "standard",
        "- Consider this case (a) before choosing an answer.\n",
        "- Consider this case\n  (a) before\n  choosing an\n  answer.\n",
        20,
    );
    cases.run();
}

#[test]
fn reflow_preserves_pandoc_markers_in_quotes_and_list_continuations() {
    let mut cases = ReflowCases::default();
    for flavor in ["pandoc", "quarto"] {
        for mode in ["default", "normalize"] {
            let config =
                format!("[global]\nflavor='{flavor}'\n[MD013]\nreflow=true\nline-length=26\nreflow-mode='{mode}'\n");
            let mut examples = Vec::new();
            for (start, margin) in [
                ("- Outer\n\n  - Nested\n\n  ", "  "),
                ("> - ", ">   "),
                ("- Outer\n\n  > ", "  > "),
                ("> - Outer\n>\n>   ", ">   "),
            ] {
                for body in [
                    "alpha beta gamma delta (a) before".to_owned(),
                    format!("Intro\n{margin}(a) before and after the long afternoon."),
                    format!("alpha beta gamma delta (a) hi\n{margin}(a) bye"),
                ] {
                    let paragraph = format!("{start}{body}\n\n");
                    let input = format!("{paragraph}A separate line of prose that still wraps.\n");
                    let expected = format!("{paragraph}A separate line of prose\nthat still wraps.\n");
                    examples.push((input, expected));
                }
            }
            let (dir, files) = run_examples(&config, &[], &examples, ["fmt", "fmt"]);
            let warnings = length_warnings_for(dir.path(), &files);
            assert_eq!(warnings.len(), files.len(), "{warnings:?}");
            for file in &files {
                let warning = warnings
                    .iter()
                    .find(|w| w["file"] == *file)
                    .unwrap_or_else(|| panic!("missing MD013 warning for {file}: {warnings:?}"));
                assert_eq!(warning["rule"], "MD013", "{warning:?}");
                assert_eq!(warning["fixable"], false, "{warning:?}");
            }
        }
        let nested = "> > - Intro\n> >   (a) before and after the long afternoon.\n";
        cases.footnote_width(flavor, nested, nested, 26);
        cases.footnote_width(
            flavor,
            "> > - alpha beta gamma delta (a) before\n",
            "> > - alpha beta gamma\n> >   delta (a) before\n",
            26,
        );
        cases.footnote_width(
            flavor,
            "> alpha beta gamma delta (a) before\n",
            "> alpha beta gamma delta\n> (a) before\n",
            26,
        );
    }
    cases.footnote_width(
        "standard",
        "> - alpha beta gamma delta (a) before\n",
        "> - alpha beta gamma delta\n>   (a) before\n",
        26,
    );
    cases.run();
}

#[test]
fn reflow_respects_marker_indentation_when_reflowing_siblings() {
    let mut cases = ReflowCases::default();
    for flavor in ["pandoc", "quarto"] {
        for marker in ["-   ", "1.  "] {
            let input = format!("{marker}Choose option\n        (a) today\n\n    A longer paragraph here.\n");
            let expected = input.replace("paragraph here.", "paragraph\n    here.");
            cases.footnote_width(flavor, &input, &expected, 24);
        }
        for (start, margin) in [("- ", "      "), ("> - ", ">       "), ("- ", "\t  ")] {
            let input = format!("{start}Consider this case\n{margin}(a) today and tomorrow.\n");
            cases.footnote_width(flavor, &input, &input, start.len() + 18);
        }
        let nested = "> - Outer\n>\n>   > Intro\n>   > (a) before and after the long afternoon.\n";
        cases.footnote_width(flavor, nested, nested, 26);
    }
    cases.run();
}

#[test]
fn reflow_checks_list_ancestry_across_nested_quotes() {
    let mut cases = ReflowCases::default();
    let nested = "> - Outer\n>\n>   > alpha beta gamma delta (a) hi\n>   > (a) bye\n";
    cases.footnote_width("pandoc", nested, nested, 26);
    cases.run();
}

#[test]
fn reflow_respects_definition_term_boundaries_across_blanks() {
    let mut cases = ReflowCases::default();
    for flavor in ["pandoc", "quarto"] {
        for marker in [": term", "   ~ term", "    ~ term", "    : term"] {
            for (prefix, gap) in [
                ("", "\n\n"),
                ("", "\n\n\n"),
                ("Note.\n\n    ", "\n\n"),
                ("Note.\n\n    ", "\n\n\n\n"),
            ] {
                let input = format!("See[^1].\n\n[^1]: {prefix}This is quite long{gap}{marker}\n");
                let expected = if marker.starts_with("    ") || (prefix.is_empty() && gap == "\n\n") {
                    input.clone()
                } else {
                    input.replace("quite long", "quite\n    long")
                };
                cases.narrow_footnote(flavor, &input, &expected);
            }
        }
    }
    cases.run();
}

#[test]
fn reflow_protects_lazy_footnote_terms_and_titles() {
    let mut cases = ReflowCases::default();
    for flavor in ["pandoc", "quarto"] {
        for marker in ["===", "---", ": term", "   : term", "~ term", " ===", ":term"] {
            let input = format!(
                "See[^1].\n\n[^1]: Note.\n\n    This is quite long\n{marker}\n\nThis is independent prose that should wrap.\n"
            );
            let mut expected = input.replace(
                "independent prose that should wrap.",
                "independent\nprose that should\nwrap.",
            );
            if matches!(marker, " ===" | ":term") {
                expected = expected.replace("quite long", "quite\n    long");
            }
            cases.narrow_footnote(flavor, &input, &expected);
        }
    }
    cases.run();
}

#[test]
fn reflow_preserves_multiline_titles_in_narrow_footnotes() {
    let mut cases = ReflowCases::default();
    for opener in ["[a]", "![a]"] {
        for (start, end) in [("\"", "\""), ("'", "'"), ("(", ")"), ("\n    \"", "\"")] {
            let input = format!(
                "Text[^x].\n\n[^x]: {opener}(foo{space}{start}Start  \n    this is quite long  \n    end{end})\n\n    This is quite long\n",
                space = if start.starts_with('\n') { "" } else { " " }
            );
            let expected = input.replace("This is quite long", "This is quite\n    long");
            cases.narrow_footnote("standard", &input, &expected);
        }
    }
    cases.run();
}

#[test]
fn reflow_finds_mkdocs_abbreviations_after_headings_and_rules() {
    let mut cases = ReflowCases::default();
    for prefix in [
        "Heading\n---\n- ",
        "Heading\n===\n- ",
        "Heading\n-=--\n- ",
        "text\n*  *  *\n- ",
        "***\n- ",
        "   ___\n- ",
        "---\n- First\n\n    ",
        "Heading\n---\n- First\n\n    ",
        "> Heading\n> ===\n> - ",
        "***\nHeading\n===\n- ",
        "- a\nb\n---\n- ",
        "# Hello\n:   ",
        "Heading\n---\n:   ",
        "***\n:   ",
    ] {
        let input = format!("{prefix}*[New York]: NYC\n\nText[^x].\n\n[^x]: I visited New York\n");
        let expected = input.replace("visited New", "visited\n    New");
        cases.narrow_footnote("mkdocs", &input, &expected);
    }
    for prefix in [
        "Heading\n ===\n- ",
        "Heading\nother\n===\n- ",
        "text\n*   *   *\n- ",
        "text\n    ---\n- ",
        "Heading\n---\nText\n- ",
    ] {
        let input = format!("{prefix}*[New York]: NYC\n\nText[^x].\n\n[^x]: I visited New York\n");
        let expected = input.replace("visited New York", "visited New\n    York");
        cases.narrow_footnote("mkdocs", &input, &expected);
    }
    cases.run();
}

#[test]
fn reflow_uses_python_word_boundaries_for_mkdocs_abbreviations() {
    let mut cases = ReflowCases::default();
    // Some combining marks have the Unicode Alphabetic property, but
    // Python treats only letters, numbers and underscores as word characters.
    for (prose, wrapped) in [
        ("I saw कीNew York", "I saw\n    कीNew York"),
        ("We love New York\u{940}", "We love\n    New York\u{940}"),
        ("Very good New York\u{5b0}", "Very good\n    New York\u{5b0}"),
        ("We love New YorkⒶ", "We love\n    New YorkⒶ"),
        ("We love New York_today", "We love New\n    York_today"),
        ("I saw e\u{301}New York today", "I saw e\u{301}New York\n    today"),
        ("We love New York.", "We love\n    New York."),
        ("We love New Yorké", "We love New\n    Yorké"),
        ("We love New York²", "We love New\n    York²"),
    ] {
        for name in ["New York", "New\nYork"] {
            let input = format!("Text[^x].\n\n[^x]: {prose}\n\n*[{name}]: name\n");
            cases.narrow_footnote("mkdocs", &input, &input.replace(prose, wrapped));
        }
    }
    cases.run();
}

#[test]
fn reflow_recognizes_mkdocs_definition_list_bodies() {
    let mut cases = ReflowCases::default();
    for prefix in [
        "term\n: ",
        "term\n   :   ",
        "term\n\n: ",
        "term\n:   One\n\n    ",
        "term\n:   One\n    ",
        "term\n:   - ",
        "term\n:   > ",
        "> term\n> : ",
    ] {
        let input = format!("{prefix}*[New York]: NYC\n\nSee[^1].\n\n[^1]: Visit the New York office.\n");
        let expected = input.replace("the New", "the\n    New");
        cases.narrow_footnote("mkdocs", &input, &expected);
    }
    for prefix in [": ", "term\n:", "term\n    : ", "term\n~ ", "- term\n    : "] {
        let input = format!("{prefix}*[New York]: NYC\n\nSee[^1].\n\n[^1]: Visit the New York office.\n");
        let expected = input.replace("New York office.", "New\n    York office.");
        cases.narrow_footnote("mkdocs", &input, &expected);
    }
    cases.run();
}

#[test]
fn reflow_requires_a_compatible_multiline_table_closer() {
    let mut cases = ReflowCases::default();
    for gap in ["", ">\n", "> >\n", "\n"] {
        let input = format!("> > ---- ----\n[^1]: Example footnote\n{gap}---- ----\n");
        let expected = if matches!(gap, ">\n" | "\n") {
            input.replace("Example footnote", "Example\n    footnote")
        } else {
            input.clone()
        };
        cases.narrow_footnote("pandoc", &input, &expected);
    }
    for flavor in ["pandoc", "quarto"] {
        for closer in ["> - - -", "> > - - -", "- - -", "> - - -\n\n- - -"] {
            let input = format!(
                "See[^1].\n\n-----\nHere is a paragraph that should wrap.\n\n[^1]: This footnote has a number of words.\n\n{closer}\n"
            );
            let expected = if closer.ends_with("\n- - -") || closer == "- - -" {
                input.clone()
            } else {
                input
                    .replace("that should", "that\nshould")
                    .replace("a number", "a\n    number")
            };
            cases.footnote_width(flavor, &input, &expected, 30);
        }
    }
    cases.run();
}

#[test]
fn reflow_preserves_a_table_immediately_after_the_first_heading() {
    let mut cases = ReflowCases::default();
    for flavor in ["pandoc", "quarto"] {
        let table = "# Heading\nKey   Meaning\n----- -------------------\n[^1]: Example footnote\n";
        cases.narrow_footnote(flavor, table, table);
    }
    cases.run();
}

#[test]
fn reflow_recognizes_a_headerless_table_opening_a_quote() {
    let mut cases = ReflowCases::default();
    for (open, close) in [("> ", "> "), ("> > ", "> "), ("> ", "")] {
        let input =
            format!("{open}----- -------------------\n[^1]: Example footnote\n{close}----- -------------------\n");
        cases.narrow_footnote("pandoc", &input, &input);
    }
    for end in ["", "\n> ----- -------------------\n", "> > ----- -------------------\n"] {
        let input = format!("> ----- -------------------\n[^1]: Example footnote\n{end}");
        let expected = input.replace("Example footnote", "Example\n    footnote");
        cases.narrow_footnote("pandoc", &input, &expected);
    }
    cases.run();
}

#[test]
fn reflow_preserves_tables_after_nested_thematic_breaks() {
    let mut cases = ReflowCases::default();
    for rule in ["> ***", "- ***", "1. ___", "> ---", "> > _ _ _", "> * * *", "- > * * *"] {
        let input = format!(
            "Text[^x]\n\n[^x]: Hi.\n\n    {rule}\n    Category Earnings\n    -------- --------\n    Software Millions\n\n    This is quite long\n"
        );
        let expected = input.replace("This is quite long", "This is quite\n    long");
        cases.narrow_footnote("pandoc", &input, &expected);
    }
    cases.run();
}

#[test]
fn reflow_ends_mkdocs_abbreviation_names_at_the_first_delimiter() {
    let mut cases = ReflowCases::default();
    for delimiter in ["] : [US]:1", "]: [US] :1", "]  : [US]:1"] {
        let input = format!("Text[^x].\n\n[^x]: Hello you New York city.\n\n*[New York{delimiter}\n");
        let expected = if delimiter.starts_with("]  ") {
            input.replace("New York city", "New\n    York city")
        } else {
            input.replace("you New", "you\n    New")
        };
        cases.narrow_footnote("mkdocs", &input, &expected);
    }
    cases.run();
}

#[test]
fn reflow_resolves_kramdown_fences_after_extension_blocks() {
    let mut cases = ReflowCases::default();
    for prefix in ["", "---\nexample: |\n  ~~~\n---\n\n"] {
        for gap in ["", "\n"] {
            for fence in ["~~~", "```"] {
                let input = format!(
                    "{prefix}{{::comment}}\n{fence}\n{{:/comment}}\n{gap}{fence}\nHere is a long line of code.\n{fence}\n{gap}A separate line of prose that still wraps.\n"
                );
                let expected = input.replace("prose that", "prose\nthat");
                cases.footnote_width("kramdown", &input, &expected, 26);
            }
        }
    }
    cases.run();
}

#[test]
fn reflow_keeps_the_footnote_list_after_a_literal_marker() {
    let mut cases = ReflowCases::default();
    for flavor in ["pandoc", "quarto"] {
        let input = "See[^1].\n\n[^1]: \\verb+x+\n\n    - Consider case (a) before choosing an answer.\n\n    This is quite long\n";
        let expected = input.replace("This is quite long", "This is quite\n    long");
        cases.narrow_footnote(flavor, input, &expected);
    }
    cases.run();
}

#[test]
fn reflow_preserves_math_around_an_apparent_fence() {
    let mut cases = ReflowCases::default();
    for flavor in ["pandoc", "quarto"] {
        for (body, math) in [
            (
                "$$\n    > ~~~\n    > code\n    ~~~\n    one two three four five six\n    $$",
                true,
            ),
            (
                "$$\n\n    > ~~~\n    > code\n    ~~~\n    one two three four five six\n    $$",
                false,
            ),
            (
                "> ~~~\n    > $$\n    ~~~\n\n    one two three four five six\n    $$",
                false,
            ),
        ] {
            let input = format!("See[^1].\n\n[^1]: Intro\n\n    {body}\n\n    This is quite long\n");
            let mut expected = input.replace("This is quite long", "This is quite\n    long");
            if !math {
                expected = expected.replace("four five six\n    $$", "four\n    five six $$");
            }
            cases.narrow_footnote(flavor, &input, &expected);
        }
    }
    cases.run();
}

#[test]
fn reflow_keeps_list_continuations_that_start_footnote_definitions() {
    let mut cases = ReflowCases::default();
    for flavor in ["standard", "mkdocs"] {
        for (start, end) in [
            ("Example[^x].", ""),
            ("Use this syntax: `", "  `.\n"),
            ("See [a](<url", "  >)\n"),
            ("See ![a](<url", "  >)\n"),
            ("See [a](<url", "  end\n"),
        ] {
            let input = format!("- {start}\n  [^x]: alpha beta gamma\n{end}\nSee[^y].\n\n[^y]: This is quite long\n");
            let expected = input.replace("This is quite long", "This is quite\n    long");
            cases.narrow_footnote(flavor, &input, &expected);
        }
    }
    cases.run();
}

#[test]
fn reflow_keeps_the_mkdocs_term_before_an_extracted_note() {
    let mut cases = ReflowCases::default();
    for suffix in ["", "\n\n    More.", "\n\n    ~~~\n    sample\n    ~~~"] {
        let input = format!(
            "Term[^1]\n\n[^1]: We like Alpha Beta people always.{suffix}\n\n: More text.\n\n    *[Alpha Beta]: AB\n"
        );
        let expected = input.replace(
            "We like Alpha Beta people always.",
            "We like\n    Alpha Beta\n    people always.",
        );
        cases.narrow_footnote("mkdocs", &input, &expected);
    }
    let input = "[^1]: We like Alpha Beta people always.\n\n: More text.\n\n    *[Alpha Beta]: AB\n";
    let expected = input.replace(
        "We like Alpha Beta people always.",
        "We like Alpha\n    Beta people\n    always.",
    );
    cases.narrow_footnote("mkdocs", input, &expected);
    cases.run();
}

#[test]
fn reflow_preserves_mkdocs_container_blocks_and_wraps_independent_prose() {
    let mut cases = ReflowCases::default();
    for (header, indent, wrapped) in [
        ("!!! note", "    ", "This sentence wraps onto\n    two lines."),
        (
            "- Item\n\n    !!! note",
            "        ",
            "This sentence wraps\n        onto two lines.",
        ),
    ] {
        for body in [
            "This sentence wraps onto two lines.  \nNext.",
            "This sentence wraps onto two lines.\\\nNext.",
            "This sentence wraps onto two lines.\n: Description",
            "- First\n- Second item wraps onto two lines.",
            "## This sentence wraps onto two lines.",
            "This sentence wraps onto two lines.\n---",
            "A | B\n--- | ---\nThis sentence wraps onto two lines. | code",
            "<pre>This sentence wraps onto two lines.</pre>",
            "    code",
        ] {
            let block = format!(
                "{header}\n{indent}{}\n\n{indent}",
                body.replace('\n', &format!("\n{indent}"))
            );
            let input = format!("{block}This sentence wraps onto two lines.\n");
            let expected = format!("{block}{wrapped}\n");
            cases.footnote_width("mkdocs", &input, &expected, 28);
        }
    }
    cases.run();
}

#[test]
fn reflow_preserves_indented_code_in_mkdocs_admonitions() {
    let mut cases = ReflowCases::default();
    for (header, indent) in [("!!! note", "        "), ("- List\n\n    !!! note", "            ")] {
        let input = format!(
            "{header}\n{indent}code with  needed    spaces here\n\nThis separate paragraph also needs to wrap correctly.\n"
        );
        let expected = input.replace(
            "This separate paragraph also needs to wrap correctly.",
            "This separate\nparagraph also needs\nto wrap correctly.",
        );
        cases.narrow_footnote("mkdocs", &input, &expected);
    }
    let input = "!!! note\n    Some ordinary words here.\n";
    cases.narrow_footnote("mkdocs", input, "!!! note\n    Some ordinary\n    words here.\n");
    cases.run();
}

#[test]
fn reflow_does_not_expose_numeric_markers_in_pandoc_lists() {
    let mut cases = ReflowCases::default();
    for flavor in ["pandoc", "quarto"] {
        for marker in ["2.", "2)", "(2)", "2.0", "2nd"] {
            let input = format!("-  See panel (a) in figure {marker} More follows.\n\n- Next.\n");
            let expected = if matches!(marker, "2.0" | "2nd") {
                input.replace("figure ", "figure\n   ")
            } else {
                input.clone()
            };
            cases.footnote_width(flavor, &input, &expected, 28);
        }
    }
    cases.run();
}

#[test]
fn reflow_keeps_the_list_column_when_restoring_an_ordered_marker() {
    let mut cases = ReflowCases::default();
    for flavor in ["pandoc", "quarto"] {
        let input = "-   alpha beta gamma delta 3. before choosing answer.\n\n    Here is a long second paragraph that needs wrapping.\n";
        let expected = input.replace(
            "second paragraph that needs wrapping.",
            "second\n    paragraph that needs\n    wrapping.",
        );
        cases.footnote_width(flavor, input, &expected, 26);
        cases.footnote_width(
            flavor,
            "1.  in 2024. Then we should read and repeat the exercise.\n",
            "1.  in 2024. Then we\n    should read and repeat\n    the exercise.\n",
            26,
        );
    }
    cases.run();
}

#[test]
fn reflow_keeps_nested_footnote_headings_and_wraps_list_and_quote_text() {
    let mut cases = ReflowCases::default();
    for marker in ["- # ", "> # ", "- > ## ", "> - ### ", "- ", "> "] {
        let input = format!(
            "See[^x].\n\n[^x]: {marker}one two three four five six seven eight nine ten\n\n    Header |\n    --- |\n    First |\n\n    This is quite long\n"
        );
        let mut expected = input.replace("This is quite long", "This is quite\n    long");
        if !marker.contains('#') {
            expected = expected
                .replace("four five", "four\n    five")
                .replace("eight nine", "eight\n    nine");
        }
        cases.narrow_footnote("standard", &input, &expected);
    }
    cases.run();
}

#[test]
fn reflow_keeps_apparent_footnotes_inside_pandoc_inline_literals() {
    let mut cases = ReflowCases::default();
    for flavor in ["pandoc", "quarto"] {
        for (start, end) in [
            ("Use this syntax: `", "`."),
            ("Use this syntax: ``", "``."),
            ("See [a](<url", ">)"),
            ("See ![a](<url", ">)"),
        ] {
            for eol in ["\n", "\r\n"] {
                let input = format!("{start}\n[^x]: alpha beta gamma\n{end}\n\nSee[^y].\n\n[^y]: This is quite long\n");
                let expected = input.replace("This is quite long", "This is quite\n    long");
                cases.narrow_footnote(flavor, &input.replace('\n', eol), &expected.replace('\n', eol));
            }
        }
        for start in ["Use this syntax: `", "See [a](<url"] {
            let input = format!("{start}\n[^x]: alpha beta gamma\nend.\n");
            let expected = input.replace("alpha beta gamma", "alpha beta\n    gamma");
            cases.narrow_footnote(flavor, &input, &expected);
        }
    }
    cases.run();
}

#[test]
fn reflow_keeps_apparent_footnotes_inside_display_math() {
    let mut cases = ReflowCases::default();
    for flavor in ["standard", "pandoc"] {
        for (start, end) in [("$$", "$$"), (r"\[", r"\]")] {
            let input = format!("{start}\n[^x]: alpha beta gamma\n{end}\n\nSee[^y].\n\n[^y]: This is quite long\n");
            let expected = input.replace("This is quite long", "This is quite\n    long");
            cases.reflow_with(
                flavor,
                &[(&input, &expected)],
                &[
                    "MD013.line-length=20",
                    "MD013.bracket-display-math=true",
                    "MD013.math-blocks=false",
                ],
            );
            if start == "$$" {
                cases.narrow_footnote(flavor, &input, &expected);
            } else {
                cases.narrow_footnote(
                    flavor,
                    &input,
                    &expected.replace("alpha beta gamma", "alpha beta\n    gamma"),
                );
            }
        }
        for start in ["$$", "prose $$"] {
            let input =
                format!("See[^x].\n\n[^x]: {start}\n    alpha beta gamma delta\n    $$\n\n    This is quite long\n");
            let expected = input.replace("This is quite long", "This is quite\n    long");
            cases.narrow_footnote(flavor, &input, &expected);
        }
    }
    cases.run();
}

#[test]
fn reflow_preserves_marker_line_code_and_headings_beside_a_table() {
    let mut cases = ReflowCases::default();
    for first in [
        "    code goes here and more    code",
        "     code goes here and more    code\n        code   continuation",
        "\t code goes here and more    code",
        " # Heading here and more words",
        " ## Title\n    Here is a long example.",
    ] {
        let input =
            format!("See[^x].\n\n[^x]:{first}\n\n    Header |\n    --- |\n    First |\n\n    This is quite long\n");
        let expected = input
            .replace("This is quite long", "This is quite\n    long")
            .replace("a long example.", "a long\n    example.");
        cases.footnote_width("standard", &input, &expected, 20);
    }
    cases.run();
}

#[test]
fn reflow_preserves_mkdocs_container_headers_beside_a_footnote_table() {
    let mut cases = ReflowCases::default();
    for header in [
        "!!! warning \"Warning for many people\"",
        "??? warning \"Warning for many people\"",
        "???+ tip \"An expanded title\"",
        "=== \"An example Tab title\"",
        "!!!\n    warning \"Title\"",
    ] {
        let input = format!(
            "See[^x].\n\n[^x]: Intro\n\n    Header |\n    --- |\n    First |\n\n    {header}\n        Body.\n\n    This is quite long\n"
        );
        let expected = input.replace("This is quite long", "This is quite\n    long");
        cases.footnote_width("mkdocs", &input, &expected, 20);
    }
    cases.run();
}

#[test]
fn reflow_preserves_raw_elements_until_their_closing_tag_or_end_of_file() {
    let mut cases = ReflowCases::default();
    let prose = "This ordinary paragraph is much longer than forty columns and should wrap.";
    for tag in ["script", "textarea", "pre", "style"] {
        for suffix in ["", "\n[^1]: Short note.\n"] {
            let input = format!("The <{tag}> tag is discussed here.\n\n{prose}\n{suffix}");
            // The browser reads the following paragraph as part of the element.
            cases.footnote_width("standard", &input, &input, 40);
            for mention in [format!("`<{tag}>`"), format!("\\<{tag}>")] {
                let plain = format!("The {mention} tag is discussed here.\n\n{prose}\n{suffix}");
                let expected = plain.replace("longer than", "longer\nthan");
                cases.footnote_width("standard", &plain, &expected, 40);
            }
            let block = format!("<{tag}>\n\n{prose}\n{suffix}");
            cases.footnote_width("standard", &block, &block, 40);
        }
        let input = format!(
            "The <{tag}> tag is discussed here.\n\n{prose}\n\n[^1]: Short note.\n\n<{tag}>\n    Very long   raw text with trailing whitespace.   \n</{tag}>\n"
        );
        cases.footnote_width("standard", &input, &input, 40);
    }
    cases.run();
}

#[test]
fn a_raw_element_can_continue_into_another_rendered_footnote() {
    let mut cases = ReflowCases::default();
    let long = "alpha beta gamma delta epsilon zeta eta theta";
    for flavor in ["standard", "mkdocs", "pandoc"] {
        for tag in ["textarea", "script", "style"] {
            for slash in ["", "/"] {
                let open = format!("[^1]: x <{tag}{slash}> {long}");
                let other = format!("[^2]: {long}");
                // The second definition can be the first note in the output.
                for input in [
                    format!("A.[^1] B.[^2]\n\n{open}\n\n{other}\n"),
                    format!("A.[^1] B.[^2]\n\n{other}\n\n{open}\n"),
                ] {
                    cases.footnote_width(flavor, &input, &input, 40);
                }
                let closed = format!("A.[^1] B.[^2]\n\n{open} </{tag}>\n\n{other}\n");
                let expected = closed.replace(&other, "[^2]: alpha beta gamma delta epsilon\n    zeta eta theta");
                cases.footnote_width(flavor, &closed, &expected, 40);
            }
        }
    }
    cases.run();
}

#[test]
fn a_raw_text_child_of_pre_can_swallow_the_next_footnote() {
    let mut cases = ReflowCases::default();
    let long = "[^2]: alpha beta gamma delta epsilon zeta eta theta";
    let wrapped = "[^2]: alpha beta gamma delta epsilon\n    zeta eta theta";
    for tag in ["textarea", "script", "style"] {
        for parent in ["<pre>", "<pre><pre>"] {
            let open = format!("[^1]: {parent}<{tag}>");
            for input in [
                format!("A.[^1] B.[^2]\n\n{open}\n{long}\n"),
                format!("A.[^1] B.[^2]\n\n{long}\n{open}\n"),
                format!("A.[^1] B.[^2]\n\n{open}</pre>\n{long}\n"),
            ] {
                cases.footnote_width("pandoc", &input, &input, 40);
            }
            // Only a pre element remains when the first note ends.
            let closed = format!("A.[^1] B.[^2]\n\n{open}</{tag}>\n{long}\n");
            cases.footnote_width("pandoc", &closed, &closed.replace(long, wrapped), 40);
        }
    }
    cases.run();
}

#[test]
fn a_tag_in_inline_code_inside_a_pre_does_not_claim_another_note() {
    let mut cases = ReflowCases::default();
    let long = "[^2]: alpha beta gamma delta epsilon zeta eta theta";
    let wrapped = "[^2]: alpha beta gamma delta epsilon\n    zeta eta theta";
    let input = format!("A.[^1] B.[^2]\n\n[^1]: x <pre>`<textarea>`\n\n{long}\n");
    cases.footnote_width("pandoc", &input, &input.replace(long, wrapped), 40);
    cases.run();
}

#[test]
fn an_outer_raw_element_cannot_hide_a_tag_in_a_moved_note() {
    let mut cases = ReflowCases::default();
    let note = "[^2]: alpha beta gamma delta epsilon zeta eta theta";
    for flavor in ["standard", "mkdocs", "pandoc"] {
        for (start, end) in [("<textarea>", "</textarea>"), ("<!--", "-->")] {
            if flavor == "pandoc" && start == "<!--" {
                // A Pandoc comment can include the apparent definition.
                continue;
            }
            let input = format!("A.[^1] B.[^2]\n\nx {start}\n\n[^1]: x <textarea>\n\ny {end}\n\n{note}\n");
            cases.footnote_width(flavor, &input, &input, 40);
        }
    }
    cases.run();
}

#[test]
fn a_quote_in_a_list_does_not_join_math_across_items() {
    let mut cases = ReflowCases::default();
    let long = "this is a line of text long enough to need wrapping after raw HTML";
    for flavor in ["standard", "mkdocs"] {
        for indent in ["  ", "    "] {
            let input = format!("x <textarea>\n\n- a\n{indent}> Price $5\n- </textarea> tail y$\n\n{long}\n");
            cases.footnote_width(flavor, &input, &input.replace("to need", "to\nneed"), 40);
        }
    }
    cases.run();
}

#[test]
fn a_reader_without_footnotes_can_render_an_opening_tag_in_place() {
    let mut cases = ReflowCases::default();
    let long = "this is a line of text long enough to need wrapping after raw HTML";
    for flavor in ["standard", "mkdocs"] {
        for tag in ["pre", "textarea", "style", "script"] {
            let input = format!("A.[^1]\n\n[^1]: x <{tag}>\n\n{long}\n");
            cases.footnote_width(flavor, &input, &input, 40);
        }
    }
    cases.run();
}

#[test]
fn a_container_end_can_close_pre_but_cannot_close_a_textarea() {
    let mut cases = ReflowCases::default();
    let long = "this is a line of text long enough to need wrapping after raw HTML";
    for prefix in ["# x ", "> x ", "- x ", "## ", "> A\n>\n> ", "- A\n\n    "] {
        for tag in ["pre", "textarea", "style", "script"] {
            let input = format!("{prefix}<{tag}>\n\n{long}\n");
            let expected = if tag == "pre" {
                input.replace("to need", "to\nneed")
            } else {
                input.clone()
            };
            cases.footnote_width("standard", &input, &expected, 40);
        }
    }
    // The textarea consumes the closing blockquote as text.
    let nested = format!("> x <pre><textarea>\n\n</textarea>\n\n{long}\n");
    cases.footnote_width("standard", &nested, &nested, 40);
    let outside = format!("> A\n>\n<pre>\n\n{long}\n");
    cases.footnote_width("standard", &outside, &outside, 40);
    let input = format!("# x <pre>\n\n{long}\n");
    cases.footnote_width("pandoc", &input, &input, 40);
    cases.run();
}

#[test]
fn a_new_quote_separates_math_on_either_side_of_its_marker() {
    let mut cases = ReflowCases::default();
    let long = "this is a line of text long enough to need wrapping after raw HTML";
    for body in [
        "text\n> \\[a </textarea> b\\]",
        "\\[a </textarea> b\\]\n> quote",
        "> text\n> > \\[a </textarea> b\\]",
        "text\n> \\[a\n> </textarea> b\\]",
        "> \\[a\n> > </textarea> b\\]",
        "text\n> \\begin{a}foo </textarea> bar\\end{a}",
    ] {
        let prefix = format!("<textarea/>x\n\n{body}\n\n{long}\n\n</textarea>\n\n");
        let input = format!("{prefix}{long}\n");
        let expected = format!("{prefix}{}\n", long.replace("to need", "to\nneed"));
        cases.footnote_width("mkdocs", &input, &expected, 40);
    }
    for body in ["Price $5\n> </textarea> tail y$", "> Price $5\n> > </textarea> tail y$"] {
        let input = format!("<textarea/>x\n\n{body}\n\n{long}\n");
        let expected = input.replace("to need", "to\nneed");
        cases.footnote_width("mkdocs", &input, &expected, 40);
        cases.footnote_width("pandoc", &input, &input, 40);
    }
    cases.run();
}

#[test]
fn reflow_keeps_quoted_blocks_independent_of_footnotes() {
    let mut cases = ReflowCases::default();
    let prose = "This is an example of a long paragraph which is very long and should wrap normally into two lines.";
    let note = "Text.[^1]\n\n[^1]: Note.\n";
    for flavor in ["standard", "pandoc"] {
        for (before, after) in [("", ""), (note, ""), ("", note)] {
            let input = format!(
                "{before}\n> - # {prose}\n\n> - <pre>{prose}</pre>\n\n> - <div>{prose}</div>\n\n> - {prose}\n\n{after}"
            );
            let expected = input.replace(
                &format!("> - {prose}"),
                &format!("> - {}", prose.replace("wrap normally", "wrap\n>   normally")),
            );
            cases.footnote_width(flavor, &input, &expected, 80);
        }
        let nested = format!("{note}\n    > - <pre>{prose}</pre>\n\n    > - ## {prose}\n");
        cases.footnote_width(flavor, &nested, &nested, 80);
    }
    cases.run();
}

#[test]
fn reflow_keeps_raw_html_inside_quoted_lists() {
    let mut cases = ReflowCases::default();
    let prose = "This is an example of a long paragraph which is very long and should wrap normally into two lines.";
    for prefix in ["> ", "> - ", "- Outer\n\n  > - "] {
        for (start, end) in [
            ("<pre>", "</pre>"),
            ("<textarea>", "</textarea>"),
            ("<script>", "</script>"),
            ("<!-- ", " -->"),
        ] {
            let input = format!("{prefix}{start}{prose}{end}\n");
            cases.footnote_width("standard", &input, &input, 80);
        }
    }
    let input = format!("> - {prose}\n");
    cases.footnote_width(
        "standard",
        &input,
        &input.replace("wrap normally", "wrap\n>   normally"),
        80,
    );
    cases.run();
}

#[test]
fn reflow_protects_only_the_note_paragraph_with_an_indented_span() {
    let mut cases = ReflowCases::default();
    for marker in ["[^x]: ", "[^x]:\n    "] {
        let input = format!("Text[^x].\n\n{marker}The `foo\n      bar` here.\n\n    Three. Four.\n");
        let expected = input.replace("Three. Four.", "Three.\n    Four.");
        cases.inline_reflow("pandoc", &[(&input, &expected)]);
    }
    cases.run();
}

#[test]
fn reflow_keeps_pandoc_blocks_and_inline_spans_after_a_lazy_closer() {
    let mut cases = ReflowCases::default();
    for flavor in ["pandoc", "quarto"] {
        for fence in ["", "    > ~~~\n    > code\n    ~~~\n\n"] {
            for block in [
                "::: note\n    a b c d\n    :::",
                ":::: {.note}\n    One. Two.\n    ::::",
                "(a) red\n    (b) blue",
                "The `foo\n      bar` here.",
                "Text here\n    [link](foo \"start\n      end\")",
            ] {
                let input = format!("See[^1].\n\n[^1]: Intro\n\n{fence}    {block}\n\n    Three. Four.\n");
                let expected = input
                    .replace("Three. Four.", "Three.\n    Four.")
                    .replace("One. Two.", "One.\n    Two.");
                cases.inline_reflow(flavor, &[(&input, &expected)]);
            }
        }
    }
    cases.run();
}

#[test]
fn reflow_preserves_mkdocs_headings_and_terms_that_resemble_notes() {
    let mut cases = ReflowCases::default();
    for marker in [
        "===",
        "---",
        "===-",
        ": definition",
        "   : definition",
        " ===",
        ":term",
        "~ definition",
        "\n: definition",
    ] {
        let input = format!("See[^x].\n\n[^x]: Hello world dear\n{marker}\n\nAnother sentence needs wrapping.\n");
        let mut expected = input.replace("sentence needs", "sentence\nneeds");
        if matches!(marker, " ===" | ":term" | "~ definition" | "\n: definition") {
            expected = expected.replace("world dear", "world\n    dear");
        }
        cases.narrow_footnote("mkdocs", &input, &expected);
    }
    cases.run();
}

#[test]
fn reflow_classifies_raw_blocks_after_a_lazy_fence_closer() {
    let mut cases = ReflowCases::default();
    for flavor in ["pandoc", "quarto"] {
        for (start, end) in [("<pre>", "</pre>"), ("\\begin{verbatim}", "\\end{verbatim}")] {
            let input = format!(
                "See[^1].\n\n[^1]: Intro\n\n    > ~~~\n    > code\n    ~~~\n\n    {start}\n    one two three four five six\n    {end}\n\n    This is quite long\n"
            );
            let expected = input.replace("This is quite long", "This is quite\n    long");
            cases.narrow_footnote(flavor, &input, &expected);
        }
    }
    cases.run();
}

#[test]
fn reflow_resolves_mkdocs_definitions_at_the_parsed_margin() {
    let mut cases = ReflowCases::default();
    for prefix in [
        "- Title\n\n    ",
        "!!! note\n    ",
        "> - Title\n>\n>     ",
        "- Title\n\n\t",
        "See[^x].\n\n[^x]: Marker\n\n    - List\n\n        ",
    ] {
        let input = format!("{prefix}*[New York]: NYC\n\nSee[^1].\n\n[^1]: Visit the New York office.\n");
        let expected = input.replace("the New", "the\n    New");
        cases.narrow_footnote("mkdocs", &input, &expected);
    }
    for prefix in [
        "    ",
        "- Title\n\n        ",
        ">     ",
        "!!! note\n        ",
        "- Title\n\n     ",
    ] {
        let input = format!("{prefix}*[New York]: NYC\n\nSee[^1].\n\n[^1]: Visit the New York office.\n");
        let expected = input.replace("New York office.", "New\n    York office.");
        cases.narrow_footnote("mkdocs", &input, &expected);
    }
    cases.run();
}

#[test]
fn reflow_distinguishes_inline_examples_from_mkdocs_definition_starts() {
    let mut cases = ReflowCases::default();
    for (first, name) in [
        ("A *[link](url)*", true),
        ("*[\\link](url)*", true),
        ("*[link](url)*", false),
    ] {
        let input = format!("{first}\n*[New York]: NYC\n\nSee[^1].\n\n[^1]: Visit the New York office.\n");
        let expected = if name {
            input.replace("the New", "the\n    New")
        } else {
            input.replace("New York office.", "New\n    York office.")
        };
        cases.narrow_footnote("mkdocs", &input, &expected);
    }
    cases.run();
}

#[test]
fn reflow_moves_a_table_with_its_list_marker_even_with_a_separate_note() {
    let mut cases = ReflowCases::default();
    let source = "-   This list item has prose that is clearly longer than forty columns.";
    let fixed = "- This list item has prose that is\n  clearly longer than forty columns.";
    let sibling = "This separate paragraph also needs to wrap correctly.\n";
    let wrapped = "This separate paragraph also needs to\nwrap correctly.\n";
    for flavor in ["pandoc", "quarto"] {
        for note in ["\n", "\nText.[^1]\n\n[^1]: Note.\n\n"] {
            for (prefix, indent, padding) in [("", "", ""), ("", "", " "), ("- One\n\n  ", "  ", "")] {
                let table = |margin: &str| {
                    let col = format!("{indent}{margin}{padding}");
                    format!("{col}| A | B |\n{col}|---|---|\n{col}| 1 | 2 |\n")
                };
                let input = format!("{prefix}{source}\n\n{}{note}{sibling}", table("    "));
                let body = fixed.replace('\n', &format!("\n{indent}"));
                let expected = format!("{prefix}{body}\n\n{}{note}{wrapped}", table("  "));
                cases.footnote_width(flavor, &input, &expected, 40);
            }
            let marker_table = "-   | A | B |\n    |---|---|\n    | 1 | 2 |\n\n";
            let input = format!(
                "{marker_table}    This list item has prose that is clearly longer than forty columns.\n{note}{sibling}"
            );
            let expected = format!(
                "{marker_table}    This list item has prose that is\n    clearly longer than forty columns.\n{note}{wrapped}"
            );
            cases.footnote_width(flavor, &input, &expected, 40);
            let input = format!("{source}\n\n    ~~~txt\n    a    b\n    ~~~\n{note}{sibling}");
            let expected = format!("{fixed}\n\n  ~~~txt\n  a    b\n  ~~~\n{note}{wrapped}");
            cases.footnote_width(flavor, &input, &expected, 40);
        }
        let note = format!(
            "Text.[^2]\n\n[^2]: Item\n\n    {source}\n\n        | A | B |\n        |---|---|\n        | 1 | 2 |\n\n"
        );
        cases.footnote_width(flavor, &format!("{note}{sibling}"), &format!("{note}{wrapped}"), 40);
    }
    cases.run();
}

#[test]
fn reflow_distinguishes_pandoc_table_cells_from_notes() {
    let mut cases = ReflowCases::default();
    for table in [
        "Key   Meaning\n----- -------------------\n[^1]: Example footnote\n",
        "----- -------------------\n[^1]: Example footnote\n----- -------------------\n",
        "-------------------------------------\nKey   Meaning\n----- -------------------\n[^1]: Example footnote\n-------------------------------------\n",
    ] {
        let input = format!("{table}\n[^2]: Example footnote\n");
        let expected = format!("{table}\n[^2]: Example\n    footnote\n");
        for flavor in ["pandoc", "quarto"] {
            cases.narrow_footnote(flavor, &input, &expected);
        }
    }
    cases.run();
}

#[test]
fn reflow_preserves_the_whole_mkdocs_span_around_abbreviation_examples() {
    let mut cases = ReflowCases::default();
    let span = "Run `echo \"a    b\" and some more words\n  then *[ABC]: title`\n";
    let input = format!("{span}\nThis is quite long indeed.\n");
    let expected = format!("{span}\nThis is quite long\nindeed.\n");
    cases.narrow_footnote("mkdocs", &input, &expected);
    cases.run();
}

#[test]
fn reflow_preserves_soft_breaks_in_multiline_mkdocs_names() {
    let mut cases = ReflowCases::default();
    for definition in [
        "*[New\nYork]: NYC",
        "    *[New\n    York]: NYC",
        "> *[New\n> York]: NYC",
    ] {
        let input = format!("See[^x].\n\n[^x]: We saw New York today.\n\n{definition}\n");
        let expected = input.replace("saw New", "saw\n    New");
        cases.narrow_footnote("mkdocs", &input, &expected);
        let matching = input.replace("New York today.", "New\n    York today.");
        cases.narrow_footnote("mkdocs", &matching, &matching);
    }
    cases.run();
}

#[test]
fn reflow_preserves_quoted_table_dividers_with_lazy_footnote_rows() {
    let mut cases = ReflowCases::default();
    for (header, rule) in [
        ("> ", "> "),
        (">> ", ">> "),
        ("> > ", "> "),
        ("- > ", "  > "),
        ("> ", ""),
    ] {
        let input = format!(
            "See[^x].\n\n[^x]: Hi.\n\n    {header}Category Earnings\n    {rule}-------- --------\n    Software Millions\n\n    This is quite long\n"
        );
        let expected = input.replace("This is quite long", "This is quite\n    long");
        cases.narrow_footnote("pandoc", &input, &expected);
    }
    for rule in [">> -------- --------", "> ---", "---", "> - | -"] {
        let input = format!("See[^x].\n\n[^x]: Hi.\n\n    > Name Cost\n    {rule}\n    Software Millions\n");
        let expected = input.replace("Software Millions", "Software\n    Millions");
        cases.narrow_footnote("pandoc", &input, &expected);
    }
    cases.run();
}

#[test]
fn reflow_preserves_mkdocs_destinations_across_apparent_hard_breaks() {
    let mut cases = ReflowCases::default();
    for (start, end) in [
        ("[x](/a", "end)"),
        ("![x](/a", "end)"),
        ("[x](/a(x)", "end)"),
        (r"[x](/a\)", "end)"),
        ("[x](<a)b", "end>)"),
        (r#"[x](url "a"#, r#"end")"#),
    ] {
        let input =
            format!("Text[^x].\n\n[^x]: {start}  \n    some words here  \n    {end}\n\n    This is quite long\n");
        let expected = input.replace("This is quite long", "This is quite\n    long");
        cases.narrow_footnote("mkdocs", &input, &expected);
    }
    cases.run();
}

#[test]
fn reflow_keeps_defined_mkdocs_phrases_together_in_footnotes() {
    let mut cases = ReflowCases::default();
    for (body, wrapped) in [
        ("This is Open Source", "This is\n    Open Source"),
        ("This is Open Source Tools", "This is\n    Open Source Tools"),
        ("This is Open\n    Source", "This is Open\n    Source"),
        ("This is Open SourceX", "This is Open\n    SourceX"),
        ("This is OPEN SOURCE", "This is OPEN\n    SOURCE"),
    ] {
        let input = format!(
            "Text[^x].\n\n[^x]: {body}\n\n    This is quite long\n\n*[Open Source]: OSS\n*[Source Tools]: tools\n"
        );
        let expected = input
            .replace(body, wrapped)
            .replace("This is quite long", "This is quite\n    long");
        cases.narrow_footnote("mkdocs", &input, &expected);
    }
    cases.run();
}

#[test]
fn reflow_ignores_only_structural_quote_markers_before_mkdocs_phrases() {
    let mut cases = ReflowCases::default();
    let tail = "\n\n[^1]: Note.\n\n*[Hyper Text]: Title\n*[Text appears]: Overlap\n";
    for (prefix, continuation) in [("> ", "> "), ("> > ", "> > "), ("> - ", ">   ")] {
        let input = format!("{prefix}Several words come before the name Hyper Text appears here.{tail}");
        let expected =
            format!("{prefix}Several words come before the name\n{continuation}Hyper Text appears here.{tail}");
        cases.footnote_width("mkdocs", &input, &expected, 40);
        let input = format!("{prefix}An example. Here is Hyper Text.{tail}");
        let expected = format!("{prefix}An example.\n{continuation}Here is Hyper Text.{tail}");
        cases.reflow_with(
            "mkdocs",
            &[(&input, &expected)],
            &["MD013.reflow-mode=\"sentence-per-line\""],
        );
    }
    let input = format!("> Several words come > before the name Hyper Text appears here.{tail}");
    let expected = input.replace("name Hyper", "name\n> Hyper");
    cases.footnote_width("mkdocs", &input, &expected, 40);
    let split = format!("> Several words come before a name Hyper Text appears here.{tail}");
    cases.footnote_width("mkdocs", &split, &split, 40);
    cases.run();
}

#[test]
fn reflow_recognizes_container_relative_mkdocs_abbreviations() {
    let mut cases = ReflowCases::default();
    for prefix in [
        "    ",
        "    > ",
        "    - ",
        "> ",
        "- ",
        "-     ",
        "1.     ",
        "    -     ",
    ] {
        let input = format!(
            "Text[^1].\n\n[^1]: We saw New York today.\n\n{prefix}*[New York]: New York City is a beautiful city.\n\n[^2]: Example footnote\n"
        );
        let expected = input
            .replace("saw New", "saw\n    New")
            .replace("Example footnote", "Example\n    footnote");
        cases.narrow_footnote("mkdocs", &input, &expected);
    }
    for prefix in ["        ", "  ", "1) ", "~~~\n-     "] {
        let input = format!("Text[^1].\n\n[^1]: We saw New York today.\n\n{prefix}*[New York]: NYC\n");
        let expected = input.replace("New York today.", "New\n    York today.");
        cases.narrow_footnote("mkdocs", &input, &expected);
    }
    cases.run();
}

#[test]
fn reflow_does_not_create_mkdocs_abbreviations_by_dedenting() {
    let mut cases = ReflowCases::default();
    for spaces in ["  ", "      "] {
        let input = format!(
            "Text[^1].\n\n[^1]: We saw New York today.\n\n{spaces}*[New York]: NYC\n\n[^2]: Example footnote\n"
        );
        cases.reflow_with(
            "mkdocs",
            &[(&input, &input)],
            &["MD013.reflow-mode=\"sentence-pack\"", "MD013.line-length=20"],
        );
    }
    cases.run();
}

#[test]
fn reflow_preserves_mkdocs_abbreviation_examples_without_footnotes() {
    let mut cases = ReflowCases::default();
    for prefix in [" ", "  ", "   ", ">  ", "This is quite long ", "> This is quite long "] {
        let input = format!("{prefix}*[New York]: NYC\n\nNew York\n\nThis is quite long indeed.\n");
        let expected = input.replace("long indeed.", "long\nindeed.");
        cases.footnote_width("mkdocs", &input, &expected, 20);
    }
    let input = "We saw New York today.\n\n  *[New York]: NYC\n";
    cases.reflow_with("mkdocs", &[(input, input)], &["MD013.reflow-mode=\"sentence-pack\""]);
    cases.run();
}

#[test]
fn reflow_keeps_split_mkdocs_abbreviation_names_split() {
    let mut cases = ReflowCases::default();
    for prefix in ["", "> ", "This is quite long ", "Use *[one] or "] {
        let input = format!("{prefix}*[New\nYork]: NYC\n\nNew York\n");
        cases.reflow_with("mkdocs", &[(&input, &input)], &["MD013.line-length=20"]);
    }
    cases.run();
}

#[test]
fn reflow_excludes_inline_mkdocs_html_from_footnote_wrapping() {
    let mut cases = ReflowCases::default();
    for (tag, mode) in [("div", "span"), ("p", "1"), ("summary", "span")] {
        let input = format!(
            "<{tag} markdown=\"{mode}\">\nUsage: `\n\n[^1]: Example footnote\n\n`\n</{tag}>\n\n[^2]: Example footnote\n"
        );
        let expected = input.replace("[^2]: Example footnote", "[^2]: Example\n    footnote");
        cases.narrow_footnote("mkdocs", &input, &expected);
    }
    let input = "<div markdown=\"block\">\n\n[^1]: Example footnote\n\n</div>\n";
    cases.narrow_footnote(
        "mkdocs",
        input,
        &input.replace("Example footnote", "Example\n    footnote"),
    );
    cases.run();
}

#[test]
fn reflow_matches_tex_closers_across_comments_and_blank_lines() {
    let mut cases = ReflowCases::default();
    for closer in ["%\n", " % close\n", "% a\n% b\n", "\n% note\n ", "\n\n"] {
        let input =
            format!("\\begin{{alltt}}\n\n[^1]: Example footnote\n\n\\end{closer}{{alltt}}\n\n[^2]: Example footnote\n");
        let expected = input.replace("[^2]: Example footnote", "[^2]: Example\n    footnote");
        cases.narrow_footnote("pandoc", &input, &expected);
    }
    for end in ["\\end\\%\n{alltt}", "\\end%\n{other}", "plain"] {
        let input = format!("\\begin{{alltt}}\n\n[^1]: Example footnote\n\n{end}\n");
        cases.narrow_footnote(
            "pandoc",
            &input,
            &input.replace("Example footnote", "Example\n    footnote"),
        );
    }
    cases.run();
}

#[test]
fn reflow_preserves_mkdocs_abbreviation_definitions() {
    let mut cases = ReflowCases::default();
    for title in [" Open source software is open", "\n    Open source software is open"] {
        let input = format!("Text[^x].\n\n[^x]: Open Source\n\n    This is quite long\n\n*[Open Source]:{title}\n");
        let expected = input.replace("This is quite long", "This is quite\n    long");
        cases.narrow_footnote("mkdocs", &input, &expected);
    }
    cases.run();
}

#[test]
fn reflow_preserves_tables_after_nested_pandoc_headings() {
    let mut cases = ReflowCases::default();
    for heading in [
        "> # Heading",
        ">> # Heading",
        "- # Heading",
        "> > ### H",
        "- > # Heading",
    ] {
        let input = format!(
            "See[^x].\n\n[^x]: Hi.\n\n    {heading}\n    Category Earnings\n    -------- --------\n    Software Millions\n\n    This is quite long\n"
        );
        let expected = input.replace("This is quite long", "This is quite\n    long");
        cases.narrow_footnote("pandoc", &input, &expected);
    }
    cases.run();
}

#[test]
fn reflow_keeps_list_continuations_after_footnote_tables() {
    let mut cases = ReflowCases::default();
    for (marker, pad) in [("- item", "  "), ("1. item", "   ")] {
        let input = format!(
            "See[^x].\n\n[^x]: Title |\n    ---|---\n    Row | Data\n\n    {marker}\n\n    {pad}This is a long second paragraph in the list.\n\n    This last paragraph is long enough to need a break.\n"
        );
        let expected = input.replace(
            "This last paragraph is long enough to need a break.",
            "This last paragraph is\n    long enough to need a\n    break.",
        );
        cases.footnote_width("pandoc", &input, &expected, 30);
    }
    cases.run();
}

#[test]
fn reflow_preserves_footnote_examples_in_outer_html() {
    let mut cases = ReflowCases::default();
    for flavor in ["standard", "pandoc", "quarto", "mkdocs"] {
        for tag in ["pre", "script", "textarea", "style"] {
            let outer =
                format!("<div><{tag}>\n\n[^1]: Example footnote\n\n[^2]: Example footnote\n\n</{tag}></div>\n\n");
            let input = format!("{outer}[^3]: Example footnote\n");
            let expected = format!("{outer}[^3]: Example\n    footnote\n");
            cases.narrow_footnote(flavor, &input, &expected);
        }
        for prefix in [
            "<div><pre></pre></div>",
            "~~~\n<pre>\n~~~",
            "Use `<pre>` here.",
            "<div><span>",
        ] {
            let input = format!("{prefix}\n\n[^1]: Example footnote\n");
            // Python-Markdown keeps an unclosed raw element through EOF.
            let expected = if flavor == "mkdocs" && prefix == "<div><span>" {
                input.clone()
            } else {
                format!("{prefix}\n\n[^1]: Example\n    footnote\n")
            };
            cases.narrow_footnote(flavor, &input, &expected);
        }
    }
    cases.run();
}

#[test]
fn reflow_preserves_footnote_examples_in_outer_tex() {
    let mut cases = ReflowCases::default();
    for flavor in ["pandoc", "quarto"] {
        for (start, end) in [
            (r"\begin{verbatim}", r"\end{verbatim}"),
            (r"\begin{quote}", r"\end{quote}"),
            (r"\parbox{3cm}{", "}"),
            (r"\starttyping", r"\stoptyping"),
            ("\\begin{verbatim}\n<div><pre>", r"\end{verbatim}"),
            ("<div><pre>\n\\begin{verbatim}", "</pre></div>"),
            ("<div><PRE>", "</pre></div>"),
        ] {
            let outer = format!("{start}\n\n[^1]: Example footnote\n\n{end}\n\n");
            let input = format!("{outer}[^2]: Example footnote\n");
            let expected = format!("{outer}[^2]: Example\n    footnote\n");
            cases.narrow_footnote(flavor, &input, &expected);
        }
    }
    cases.run();
}

#[test]
fn reflow_follows_the_outer_literal_across_footnote_examples() {
    let mut cases = ReflowCases::default();
    for (first, nested, close, extra) in [
        ("<div><pre>", r"\begin{verbatim}", "</pre></div>", r"\end{verbatim}"),
        (r"\begin{verbatim}", "<div><pre>", r"\end{verbatim}", "</pre></div>"),
        (r"\begin{verbatim}", "Intro", r"[^a]: \end{verbatim}", "After"),
    ] {
        let outer = format!("{first}\n\n{nested}\n\n[^1]: Example footnote\n\n{close}\n\n");
        let input = format!("{outer}[^2]: Example footnote\n\n{extra}\n");
        let expected = format!("{outer}[^2]: Example\n    footnote\n\n{extra}\n");
        cases.narrow_footnote("pandoc", &input, &expected);
    }
    cases.run();
}

#[test]
fn reflow_ignores_literal_openers_in_metadata_code_and_separate_notes() {
    let mut cases = ReflowCases::default();
    for (open, close) in [
        ("---\ntitle: \"<pre>\"\n---", "other"),
        (r"`\begin{x}`", r"\end{x}"),
        (r"[^a]: \begin{x}", r"[^z]: \end{x}"),
    ] {
        let input = format!("{open}\n\n[^1]: Example footnote\n\n{close}\n");
        let expected = input.replace("Example footnote", "Example\n    footnote");
        cases.narrow_footnote("pandoc", &input, &expected);
    }
    cases.run();
}

#[test]
fn reflow_counts_lazy_list_continuations_as_prose() {
    let mut cases = ReflowCases::default();
    cases.reflow_with(
        "standard",
        &[(
            "- First line\nNOTE: This line is very long and should wrap normally.\n",
            "- First line NOTE: This line\n  is very long and should wrap\n  normally.\n",
        )],
        &["MD013.line-length=30", "MD013.reflow-mode='default'"],
    );
    cases.run();
}

#[test]
fn reflow_keeps_indented_pandoc_table_headers_with_their_rows() {
    let mut cases = ReflowCases::default();
    let table = "Table[^x]\n\n[^x]: Hello.\n\n        Item    Price\n    -------- --------\n    Software Millions\n";
    let input = format!("{table}\n    This is quite long\n");
    let expected = format!("{table}\n    This is quite\n    long\n");
    cases.narrow_footnote("pandoc", &input, &expected);
    cases.run();
}

#[test]
fn reflow_keeps_pandoc_tables_after_standalone_tex() {
    let mut cases = ReflowCases::default();
    for header in [
        "\\vspace{3mm}\n    Category Earnings",
        "\\foo{hi}\n    Category Earnings",
        "\\section{Title text}\n    Category Earnings",
        "\\par\n    Category Earnings",
        "\\par\n    \\foo{hi}\n    Category Earnings",
        "\\par \\foo{hi}\n    Category Earnings",
        "\\par\n    [Table]  Price",
        "\\par\n    \\foo{hi}\n        Item    Price",
        "### Title\n        Item    Price",
    ] {
        let table =
            format!("Table[^x]\n\n[^x]: Hello.\n\n    {header}\n    -------- --------\n    Software Millions\n");
        let input = format!("{table}\n    This is quite long\n");
        let expected = format!("{table}\n    This is quite\n    long\n");
        cases.narrow_footnote("pandoc", &input, &expected);
    }
    cases.run();
}

#[test]
fn reflow_distinguishes_tex_headers_from_inline_commands() {
    let mut cases = ReflowCases::default();
    for (prefix, body) in [
        ("\\foo{Header}", "Software Millions"),
        ("\\textbf{Hey}\n    Category Earnings", "Software\n    Millions"),
        ("    Line one\n        Item    Price", "Software\n    Millions"),
        ("    Line one\n\n        Item    Price", "Software\n    Millions"),
        ("\\par\n    [Table]", "Software\n    Millions"),
        ("\\par\n    \\foo{hi}", "Software\n    Millions"),
        ("<!-- foo\n        -->", "Software\n    Millions"),
        ("$$\n        $$", "Software\n    Millions"),
    ] {
        let header = format!("Table[^x]\n\n[^x]: Hello.\n\n    {prefix}\n    -------- --------");
        let input = format!("{header}\n    Software Millions\n");
        let expected = format!("{header}\n    {body}\n");
        cases.narrow_footnote("pandoc", &input, &expected);
    }
    cases.run();
}

#[test]
fn reflow_keeps_pandoc_table_rows_after_a_tex_environment() {
    let mut cases = ReflowCases::default();
    for rule in ["-------- --------", "-----------------"] {
        let table = format!(
            "Table[^x]\n\n[^x]: Hello.\n\n    \\begin{{custom}}hi\\end{{custom}}\n    {rule}\n    Software Millions\n"
        );
        let input = format!("{table}\n    This is quite long\n");
        let expected = format!("{table}\n    This is quite\n    long\n");
        cases.narrow_footnote("pandoc", &input, &expected);
    }
    cases.run();
}

#[test]
fn reflow_distinguishes_math_and_multiline_tex_from_table_headers() {
    let mut cases = ReflowCases::default();
    for (header, rule, body) in [
        (
            "\\begin{equation}x\\end{equation}",
            "-------- --------",
            "Software Millions",
        ),
        (
            "\\begin{equation}x\\end{equation}",
            "-----------------",
            "Software\n    Millions",
        ),
        (
            "\\begin{custom}hi\\end{custom} text",
            "-----------------",
            "Software Millions",
        ),
        (
            "\\begin{custom}\n    hi\n    \\end{custom}",
            "-------- --------",
            "Software\n    Millions",
        ),
        (
            "\\begin{custom}\n    hi\n    \\end{custom}",
            "-----------------",
            "Software\n    Millions",
        ),
    ] {
        let start = format!("Table[^x]\n\n[^x]: Hello.\n\n    {header}\n    {rule}\n");
        let input = format!("{start}    Software Millions\n");
        let expected = format!("{start}    {body}\n");
        cases.narrow_footnote("pandoc", &input, &expected);
    }
    cases.run();
}

#[test]
fn reflow_resolves_tex_arguments_before_a_table_header() {
    let mut cases = ReflowCases::default();
    for (command, header, table) in [
        (r"\par", "[Table]", false),
        (r"\par", "[Table]  Price", true),
        (r"\par", "{b}", true),
        (r"\foo{a}", "[Table]", true),
        (r"\section{Text}", "[Table]", true),
        (r"\foo[hi]{a}", "{b}", true),
        (r"\foo{a}[hi]", "Price", false),
        (r"\only<2> {Report}", "Price", false),
        (r"\foo 10quux", "Price", false),
        (r"\foo{a} 3pt", "Price", false),
        (r"\foo 3pt more", "Price", false),
        (r"\foo*", "Price", false),
        (r"\foo[hi]", "Price", false),
        (r"\textit{Hey}", "Price", false),
    ] {
        let start = format!("Table[^x]\n\n[^x]: Hello.\n\n    {command}\n    {header}\n    -------- --------\n");
        let input = format!("{start}    Software Millions\n");
        let expected = if table {
            input.clone()
        } else {
            format!("{start}    Software\n    Millions\n")
        };
        cases.narrow_footnote("pandoc", &input, &expected);
    }
    cases.run();
}

#[test]
fn reflow_does_not_create_a_table_by_joining_footnote_lines() {
    let mut cases = ReflowCases::default();
    for prefix in ["", "    \\par\n"] {
        let input = format!(
            "Table[^x]\n\n[^x]: Hello.\n\n{prefix}    A title\n    Price\n    -------- --------\n    Software Millions\n"
        );
        let expected = input.replace("Software Millions", "Software\n    Millions");
        cases.narrow_footnote("pandoc", &input, &expected);
    }
    let input = "Table[^x]\n\n[^x]: Hello.\n\n    This text should wrap across several lines\n    {b}\n    -------- --------\n    Software Millions\n";
    let expected = "Table[^x]\n\n[^x]: Hello.\n\n    This text should\n    wrap across several\n    lines {b}\n    -------- --------\n    Software\n    Millions\n";
    cases.narrow_footnote("pandoc", input, expected);
    cases.run();
}

#[test]
fn reflow_preserves_pandoc_line_blocks_and_following_tables() {
    let mut cases = ReflowCases::default();
    for block in [
        "|",
        "| Total earnings",
        "| hi |",
        "|\thi",
        "| hello\n    | more",
        "| hello\n      next",
    ] {
        let input = format!(
            "See[^x].\n\n[^x]: Hello.\n\n    {block}\n    Category Earnings\n    -------- --------\n    Software Millions\n\n    Short. More.\n"
        );
        let expected = input.replace("Short. More.", "Short.\n    More.");
        cases.reflow_with("pandoc", &[(&input, &expected)], &["MD013.line-length=20"]);
    }
    let input = "See[^x].\n\n[^x]: Hello.\n\n     | name\n\n    Short. More.\n";
    let expected = input.replace("Short. More.", "Short.\n    More.");
    cases.inline_reflow("pandoc", &[(input, &expected)]);
    cases.run();
}

#[test]
fn reflow_keeps_the_thematic_break_on_the_footnote_marker_line() {
    let mut cases = ReflowCases::default();
    for marker in ["---", "    ---", "\t---", "----", "***", "___", "- - -", "* * *"] {
        let input = format!("See[^x].\n\n[^x]: {marker}\n    Hello. Again.\n\n    Short. More.\n");
        let expected = input
            .replace("Hello. Again.", "Hello.\n    Again.")
            .replace("Short. More.", "Short.\n    More.");
        let heading = format!("See[^x].\n\n[^x]: {marker}\n    Hello. Again.\n    ---\n\n    Short. More.\n");
        let wrapped = heading.replace("Short. More.", "Short.\n    More.");
        for flavor in ["standard", "pandoc", "quarto", "mkdocs"] {
            cases.inline_reflow(flavor, &[(&input, &expected), (&heading, &wrapped)]);
        }
    }
    for marker in ["--", "==="] {
        let input = format!("See[^x].\n\n[^x]: {marker}\n    Hello. Again.\n");
        let expected = format!("See[^x].\n\n[^x]: {marker} Hello.\n    Again.\n");
        cases.inline_reflow("pandoc", &[(&input, &expected)]);
    }
    cases.run();
}

#[test]
fn reflow_preserves_pandoc_metadata_inside_a_footnote() {
    let mut cases = ReflowCases::default();
    for block in [
        "title: Hello World\n\n    ...",
        "title: Hello World\n    ...",
        "title: Hello World\n    ---",
        "# comment\n    tags: [a, b]\n    ...",
        "title: >\n      Hello World\n    ---",
    ] {
        let input = format!("See[^x].\n\n[^x]: Hi.\n\n    ---\n    {block}\n\n    Short. More.\n");
        let expected = input.replace("Short. More.", "Short.\n    More.");
        cases.reflow_with("pandoc", &[(&input, &expected)], &["MD013.line-length=20"]);
    }
    let first = "See[^x].\n\n[^x]: ---\n    title: Hello World\n    ...\n\n    Short. More.\n";
    let expected = first.replace("Short. More.", "Short.\n    More.");
    cases.reflow_with("pandoc", &[(first, &expected)], &["MD013.line-length=20"]);
    let input = "See[^x].\n\n[^x]: Hi.\n\n    ---\n\n    One. Two.\n\n    ---\n";
    let expected = input.replace("One. Two.", "One.\n    Two.");
    cases.inline_reflow("pandoc", &[(input, &expected)]);
    cases.run();
}

#[test]
fn reflow_preserves_tables_after_tex_overlays_and_dimensions() {
    let mut cases = ReflowCases::default();
    for command in [
        r"\only<1>{Report}",
        r"\foo<2>",
        r"\itemsep 0pt",
        r"\kern2px",
        r"\foo=3cm",
        r"\foo 3pt{x}",
    ] {
        let input = format!(
            "See[^x].\n\n[^x]: Hello.\n\n    {command}\n    Category Earnings\n    -------- --------\n    Software Millions\n\n    Short. More.\n"
        );
        let expected = input.replace("Short. More.", "Short.\n    More.");
        cases.reflow_with("pandoc", &[(&input, &expected)], &["MD013.line-length=20"]);
    }
    cases.run();
}

#[test]
fn reflow_finds_independent_tex_after_unmatched_arguments() {
    let mut cases = ReflowCases::default();
    for fragment in [
        r"\TeX [0,1)",
        r"\box [x",
        r"\box{",
        r"\newcommand{\foo}[",
        r"\foo{\bar[",
    ] {
        let input = format!(
            "See[^x].\n\n[^x]: {fragment}\n\n    \\parbox{{3cm}}{{\\obeylines\n\n    This is quite long\n\n    }}\n\n    Short. More.\n"
        );
        let expected = input.replace("Short. More.", "Short.\n    More.");
        cases.reflow_with("pandoc", &[(&input, &expected)], &["MD013.line-length=20"]);
    }
    cases.run();
}

#[test]
fn reflow_preserves_raw_tex_after_a_pixel_dimension() {
    let mut cases = ReflowCases::default();
    for command in [r"\kern2px{\obeylines", r"\raise10px{", r"\foo 10px{"] {
        let input =
            format!("See[^x].\n\n[^x]: {command}\n\n    Software Millions\n\n    }}\n\n    This is quite long\n");
        let expected = input.replace("This is quite long", "This is quite\n    long");
        cases.narrow_footnote("pandoc", &input, &expected);
    }
    cases.run();
}

#[test]
fn reflow_keeps_literal_brackets_in_tex_options() {
    let mut cases = ReflowCases::default();
    for command in [
        r"\newcommand{\x}[1][[]{",
        r"\mybox[title=[]{",
        r"\foo[{a]b}]{",
        r"\foo[a\]b]{",
        r"\foo[a } b]{",
        r"\foo[a { b]{",
        r"\foo[{{]{",
    ] {
        let input =
            format!("See[^x].\n\n[^x]: {command}\n\n    Software Millions\n\n    }}\n\n    This is quite long\n");
        let expected = input.replace("This is quite long", "This is quite\n    long");
        cases.narrow_footnote("pandoc", &input, &expected);
    }
    cases.run();
}

#[test]
fn reflow_keeps_tex_comments_between_arguments() {
    let mut cases = ReflowCases::default();
    for command in [
        r"\newcommand{\foo}",
        r"\renewcommand{\foo}[2]",
        r"\providecommand{\foo}",
        r"\newcommand\foo",
        r"\newcommand*{\foo}",
        "\\newcommand{\\foo}% first\n    ",
        r"\newenvironment{demo}{hello}",
        r"\parbox{3cm}",
        r"\parbox{3cm} ",
        r"\foo[xx]",
        r"\foo*",
    ] {
        let input = format!(
            "See[^x].\n\n[^x]: {command}% comment\n    {{\n\n    Software Millions\n\n    }}\n\n    This is quite long\n"
        );
        let expected = input.replace("This is quite long", "This is quite\n    long");
        cases.narrow_footnote("pandoc", &input, &expected);
    }
    cases.run();
}

#[test]
fn reflow_leaves_prose_after_completed_tex_commands_editable() {
    let mut cases = ReflowCases::default();
    for command in [
        r"\foo[xx]\%",
        r"\foo[xx]\{",
        r"\foo[xx]\}",
        r"\foo[xx]\[",
        r"\foo[xx]\]",
        r"\foo{a}%",
        r"\parbox{3cm}{x}%",
    ] {
        let input = format!("See[^x].\n\n[^x]: {command}\n    {{\n\n    Software Millions\n\n    }}\n");
        let expected = format!("See[^x].\n\n[^x]: {command} {{\n\n    Software\n    Millions\n\n    }}\n");
        cases.narrow_footnote("pandoc", &input, &expected);
    }
    for command in [r"\foo[xx]\\", r"\newcommand{\x}{y}%"] {
        let input = format!("See[^x].\n\n[^x]: {command}\n    {{\n\n    Software Millions\n\n    }}\n");
        let expected = input.replace("Software Millions", "Software\n    Millions");
        cases.narrow_footnote("pandoc", &input, &expected);
    }
    cases.run();
}

#[test]
fn reflow_keeps_consecutive_multiline_tex_arguments() {
    let mut cases = ReflowCases::default();
    for args in ["{first\n}{", "{first\n} {", "{first\n}{second\n}{", "{first}{"] {
        let command = format!("\\newenvironment{{demo}}{args}\n\n[^1]: Example footnote\n\n}}\n");
        let input = format!("{command}\n[^2]: Example footnote\n");
        let expected = format!("{command}\n[^2]: Example\n    footnote\n");
        cases.narrow_footnote("pandoc", &input, &expected);
    }
    cases.run();
}

#[test]
fn reflow_stops_at_the_last_balanced_tex_argument() {
    let mut cases = ReflowCases::default();
    let source = "\\foo{a}{first\n} {unfinished\n\n[^1]: Example footnote\n";
    let expected = source.replace("Example footnote", "Example\n    footnote");
    cases.narrow_footnote("pandoc", source, &expected);
    cases.run();
}

#[test]
fn reflow_matches_the_outer_raw_tex_environment() {
    let mut cases = ReflowCases::default();
    for env in ["verbatim*", "custom", "quote"] {
        let start = format!("\\begin{{{env}}}");
        let end = format!("\\end{{{env}}}");
        let outer = format!("{start}\n\n[^1]: Example footnote\n\n{start}\n{end}\n");
        let input = format!("{outer}\n[^2]: Example footnote\n\n{start}\n{end}\n");
        let expected = if env == "quote" {
            input.replace("Example footnote", "Example\n    footnote")
        } else {
            format!("{outer}\n[^2]: Example\n    footnote\n\n{start}\n{end}\n")
        };
        cases.narrow_footnote("pandoc", &input, &expected);
    }
    cases.run();
}

#[test]
fn reflow_prefers_the_full_starred_environment_match() {
    let mut cases = ReflowCases::default();
    for inner in [r"\begin{verbatim*}\end{verbatim*}", r"\verb|\end{verbatim*}|"] {
        let outer = format!("\\begin{{verbatim*}}\n{inner}\n\n[^1]: Example footnote\n\n\\end{{verbatim*}}\n");
        let input = format!("{outer}\n[^2]: Example footnote\n");
        let expected = format!("{outer}\n[^2]: Example\n    footnote\n");
        cases.narrow_footnote("pandoc", &input, &expected);
    }
    cases.run();
}

#[test]
fn reflow_preserves_a_whole_code_span_touching_a_literal_line() {
    let mut cases = ReflowCases::default();
    for lines in [
        "See `one   two   three  four five\n    end` and \\verb+x+.",
        "Try \\verb+x+ and `one\n    two   three  four five end`.",
        "See `one   two   three\n    four   five\n    end` and \\verb+x+.",
    ] {
        let input = format!("ref[^x]\n\n[^x]: {lines}\n\n    This is quite long\n");
        let expected = input.replace("This is quite long", "This is quite\n    long");
        cases.narrow_footnote("pandoc", &input, &expected);
    }
    cases.run();
}

#[test]
fn reflow_counts_tab_stops_before_a_tilde_definition() {
    let mut cases = ReflowCases::default();
    for prefix in ["\t", " \t", "   \t", "\t   ", "       ", "\t\t", "\t    ", "        "] {
        let input =
            format!("ref[^x]\n\n[^x]: Software licenses\n\n{prefix}~ A definition.\n\n    This is quite long\n");
        let mut expected = input.replace("This is quite long", "This is quite\n    long");
        if matches!(prefix, "\t\t" | "\t    " | "        ") {
            expected = expected.replace("Software licenses", "Software\n    licenses");
        }
        cases.narrow_footnote("pandoc", &input, &expected);
    }
    cases.run();
}

#[test]
fn reflow_does_not_expose_an_ordered_marker_in_a_footnote_list() {
    let mut cases = ReflowCases::default();
    for marker in ["c.", "d.", "f.", "n.", "p."] {
        let input = format!(
            "ref[^x]\n\n[^x]: History.\n\n    - Artwork\n      Dates from {marker} 1900\n\n    This is quite long\n"
        );
        let expected = input
            .replace("This is quite long", "This is quite\n    long")
            .replace("      Dates from", "    Dates\n    from");
        cases.narrow_footnote("pandoc", &input, &expected);
    }
    cases.run();
}

#[test]
fn reflow_keeps_pandoc_terms_with_tilde_definitions() {
    let mut cases = ReflowCases::default();
    for flavor in ["pandoc", "quarto"] {
        for marker in ["~ Definition.", "~\tDefinition.", "~"] {
            for gap in ["\n", "\n\n"] {
                let input = format!("Term[^x]\n\n[^x]: Example paragraph{gap}    {marker}\n\n    This is quite long\n");
                let expected = input.replace("This is quite long", "This is quite\n    long");
                cases.narrow_footnote(flavor, &input, &expected);
            }
        }
    }
    cases.run();
}

#[test]
fn reflow_does_not_create_a_term_by_joining_its_lines() {
    let mut cases = ReflowCases::default();
    let input = "Term[^x]\n\n[^x]: Here\n    too\n\n    ~ Definition.\n\n    This is quite long\n";
    let expected = input.replace("This is quite long", "This is quite\n    long");
    cases.narrow_footnote("pandoc", input, &expected);
    cases.run();
}

#[test]
fn reflow_preserves_tables_after_standalone_comments_and_references() {
    let mut cases = ReflowCases::default();
    for block in [
        "<!-- hi -->",
        "<!-- a -->\n    <!-- b -->",
        "<?a?>",
        "[ref]: /url",
        "[ref]: /url \"some title\"",
        "[ref]: /url\n    [ref2]: /url",
        "[ref]:\n        /url",
        "[ref]: /url\n    <!-- hi -->",
        "[ref]: /url\n    \"title\"",
        "[ref]: /url \"some really long title\"",
        "[ref]: a b",
        "[]: something",
    ] {
        let input = format!(
            "Table[^x]\n\n[^x]: Hello.\n\n    {block}\n    Category Earnings\n    -------- --------\n    Software Millions\n\n    This is quite long\n"
        );
        let expected = input.replace("This is quite long", "This is quite\n    long");
        cases.narrow_footnote("pandoc", &input, &expected);
    }
    for block in ["<!-- hi -->", "[ref]: /url"] {
        let input = format!(
            "Table[^x]\n\n[^x]: Hello.\n\n    Prose\n    {block}\n    Category Earnings\n    -------- --------\n    Software Millions\n"
        );
        let prose = input
            .replace("Category Earnings", "Category\n    Earnings")
            .replace("Software Millions", "Software\n    Millions");
        cases.narrow_footnote("pandoc", &input, &prose);
    }
    let input = "Table[^x]\n\n[^x]: Hello.\n\n    [foo] Other\n    Category Earnings\n    -------- --------\n    Software Millions\n";
    let prose = "Table[^x]\n\n[^x]: Hello.\n\n    [foo] Other Category\n    Earnings\n    -------- --------\n    Software\n    Millions\n";
    cases.narrow_footnote("pandoc", input, prose);
    cases.run();
}

#[test]
fn reflow_resumes_after_a_simple_table_with_a_closing_rule() {
    let mut cases = ReflowCases::default();
    for heading in ["***", "[ref]: /url", "Item     Cost"] {
        for closer in ["-------- --------", "-----------------"] {
            let input = format!(
                "Table[^x]\n\n[^x]: Hello.\n\n    {heading}\n    -------- --------\n    Category Earnings\n    {closer}\n    Software Millions\n"
            );
            let expected = input.replace("Software Millions", "Software\n    Millions");
            cases.narrow_footnote("pandoc", &input, &expected);
        }
    }
    cases.run();
}

#[test]
fn reflow_preserves_tables_after_consecutive_blocks() {
    let mut cases = ReflowCases::default();
    for block in [
        "***\n    ***",
        "___\n    ___\n    ___",
        "***\n    # Prices",
        "***\n    <!-- hi -->",
        "***\n    [ref]: /url",
        "***\n    ::: special",
        "[ref]: /url\n    ---",
    ] {
        for prefix in ["", "Hello.\n\n    "] {
            let input = format!(
                "Table[^x]\n\n[^x]: {prefix}{block}\n    Category Earnings\n    -------- --------\n    Software Millions\n\n    This is quite long\n"
            );
            let expected = input.replace("This is quite long", "This is quite\n    long");
            cases.narrow_footnote("pandoc", &input, &expected);
        }
    }
    cases.run();
}

#[test]
fn reflow_keeps_examples_inside_hugo_highlight_shortcodes() {
    let mut cases = ReflowCases::default();
    for (open, close) in [
        ("{{< highlight markdown >}}", "{{< /highlight >}}"),
        ("{{% highlight markdown %}}", "{{% /highlight %}}"),
    ] {
        for gap in ["\n", "\n\n"] {
            let input = format!("{open}{gap}[^1]: Example footnote{gap}{close}\n\n[^2]: Example footnote\n");
            let expected = input.replace("[^2]: Example footnote", "[^2]: Example\n    footnote");
            cases.narrow_footnote("hugo", &input, &expected);
        }
    }
    cases.run();
}

#[test]
fn reflow_keeps_dash_headers_above_a_spaced_table_divider() {
    let mut cases = ReflowCases::default();
    for header in ["---", "-----------------", "-------- --------"] {
        let input = format!(
            "Text[^x]\n\n[^x]: Hello.\n\n    {header}\n    -------- --------\n    Software Millions\n\n    This is quite long\n"
        );
        let expected = input.replace("This is quite long", "This is quite\n    long");
        cases.narrow_footnote("pandoc", &input, &expected);
    }
    cases.run();
}

#[test]
fn reflow_counts_semantic_markers_in_list_admonition_text() {
    let mut cases = ReflowCases::default();
    let input = "- item\n\n    !!! note\n\n        NOTE: This is a very long line in the middle of a list that should normally wrap.\n";
    let expected = "- item\n\n    !!! note\n\n        NOTE: This is a very\n        long line in the\n        middle of a list that\n        should normally wrap.\n";
    cases.reflow_with(
        "mkdocs",
        &[(input, expected)],
        &["MD013.line-length=30", "MD013.reflow-mode='default'"],
    );
    cases.run();
}

#[test]
fn reflow_distinguishes_verb_commands_from_code_and_longer_names() {
    let mut cases = ReflowCases::default();
    for word in [r"`\verbose`", r"\verbose", r"`\verb|x|`"] {
        let input = format!("Text[^x]\n\n[^x]: Use {word} to print the details of the current selection.\n");
        let expected =
            format!("Text[^x]\n\n[^x]: Use {word} to print the\n    details of the current\n    selection.\n");
        cases.reflow_with(
            "pandoc",
            &[(&input, &expected)],
            &["MD013.line-length=36", "MD013.reflow-mode='default'"],
        );
    }
    cases.run();
}

#[test]
fn reflow_writes_the_footnote_marker_once_before_a_heading_or_table() {
    let mut cases = ReflowCases::default();
    for block in [
        "Heading\n    ===",
        "Heading\n    ---",
        "Category Earnings\n    -------- --------\n    Software Millions",
        "-------- --------\n    Software Millions\n    -------- --------",
    ] {
        let input = format!("Text[^x]\n\n[^x]: {block}\n\n    This is quite long\n");
        let expected = input.replace("This is quite long", "This is quite\n    long");
        cases.reflow_with(
            "pandoc",
            &[(&input, &expected)],
            &["MD013.line-length=20", "MD013.reflow-mode='default'"],
        );
    }
    cases.run();
}

#[test]
fn reflow_preserves_footnote_tables_and_wraps_following_prose() {
    let mut cases = ReflowCases::default();
    for table in [
        "    A B C\n    - - -\n    a b c",
        "    -------- --------\n    Software Millions\n    -------- --------",
        "    -----------------\n    Category Earnings\n    -------- --------\n    Software Millions\n\n\n    Hardware Billions\n\n    Gameplay Hundreds\n    -----------------",
    ] {
        let input = format!("Text[^x]\n\n[^x]: Foo.\n\n{table}\n\n    Short. More.\n");
        let expected = input.replace("Short. More.", "Short.\n    More.");
        cases.reflow_with("pandoc", &[(&input, &expected)], &["MD013.line-length=20"]);
    }
    cases.run();
}

#[test]
fn reflow_ignores_dashes_in_code_when_checking_footnotes_for_tables() {
    let mut cases = ReflowCases::default();
    for flavor in ["pandoc", "quarto"] {
        let input = "Text[^x]\n\n[^x]: Hello. World.\n\n    ~~~yaml\n    ---\n    title: Example\n    ---\n    ~~~\n\n    One. Two.\n";
        let expected = input
            .replace("Hello. World.", "Hello.\n    World.")
            .replace("One. Two.", "One.\n    Two.");
        cases.inline_reflow(flavor, &[(input, &expected)]);
    }
    cases.run();
}

#[test]
fn reflow_keeps_headerless_multiline_table_rows_in_a_footnote() {
    let mut cases = ReflowCases::default();
    for rows in [
        "-------- --------\n    Software Millions\n\n    Hardware Billions\n\n    Academic Billions\n    -------- --------",
        "----- -----\n    one   alpha\n          beta\n\n    two   gamma\n          delta\n\n    three eps\n          zeta\n    ----- -----",
        "-----------------\n    Category Earnings\n    -------- --------\n    Hardware Billions\n\n    Software Millions\n    -----------------",
        "-------- --------\n    Software Millions\n    -------- --------\n\n    Short. More.\n\n    Heading\n    ---",
    ] {
        let input = format!("Text[^x]\n\n[^x]: Hello. World.\n\n    {rows}\n\n    One. Two.\n");
        let expected = input
            .replace("Hello. World.", "Hello.\n    World.")
            .replace("One. Two.", "One.\n    Two.")
            .replace("Short. More.", "Short.\n    More.");
        cases.reflow_with("pandoc", &[(&input, &expected)], &["MD013.line-length=20"]);
    }
    cases.run();
}

#[test]
fn reflow_preserves_blank_lines_in_table_headers() {
    let mut cases = ReflowCases::default();
    for gap in ["\n\n", "\n\n\n"] {
        let input = format!(
            "Text[^x]\n\n[^x]: Hello.\n\n    -----------------\n    Category Earnings{gap}    -------- --------\n    Software Millions\n\n    Hardware Billions\n    -----------------\n\n    Short. More.\n"
        );
        let expected = input.replace("Short. More.", "Short.\n    More.");
        cases.reflow_with("pandoc", &[(&input, &expected)], &["MD013.line-length=20"]);
    }
    cases.run();
}

#[test]
fn reflow_wraps_prose_between_a_table_and_a_setext_heading() {
    let mut cases = ReflowCases::default();
    let input = "Text[^x]\n\n[^x]: Hello.\n\n    -----------------\n    Category Earnings\n    -------- --------\n\n    Hardware Billions\n\n    Software Millions\n    -----------------\n";
    let expected = input.replace("Hardware Billions", "Hardware\n    Billions");
    cases.reflow_with("pandoc", &[(input, &expected)], &["MD013.line-length=20"]);
    cases.run();
}

#[test]
fn reflow_measures_footnote_table_rows_from_the_container() {
    let mut cases = ReflowCases::default();
    for (padding, indent) in [("     ", "    "), ("       ", "    "), ("    ", "\t"), (" \t ", " \t")] {
        let input = format!("See[^a]\n\n[^a]: Header\n{padding}:---\n{indent}First. Second.\n\n    Third. Fourth.\n");
        let expected = input.replace("Third. Fourth.", "Third.\n    Fourth.");
        cases.inline_reflow("standard", &[(&input, &expected)]);
    }
    for header in [
        "- Header",
        "Hi.\n\n    - Header",
        "Hi.\n\n    - Paragraph\n\n      Header",
    ] {
        let input = format!("See[^a]\n\n[^a]: {header}\n      :---\n    First. Second.\n");
        let expected = input.replace("First. Second.", "First.\n    Second.");
        cases.inline_reflow("standard", &[(&input, &expected)]);
    }
    cases.run();
}

#[test]
fn reflow_preserves_visible_whitespace_at_footnote_content_edges() {
    let mut cases = ReflowCases::default();
    for space in ['\u{a0}', '\u{2003}', '\u{202f}'] {
        for tail in ["===", "===  ", "words"] {
            let input = format!("See[^a]\n\n[^a]: A rather long line\n    {space}{tail}\n");
            let expected = format!("See[^a]\n\n[^a]: A rather long\n    line {space}{tail}\n");
            cases.narrow_footnote("standard", &input, &expected);
        }
    }
    cases.run();
}

#[test]
fn reflow_counts_visible_spaces_without_wrapping_at_them_in_narrow_footnotes() {
    let mut cases = ReflowCases::default();
    for space in ['\u{a0}', '\u{2003}'] {
        for token in [format!("10{space}000"), format!("word{space}"), space.to_string()] {
            for suffix in ["", "  \n    More text."] {
                let input = format!("See[^a]\n\n[^a]: A rather long line\n    {token}{suffix}\n");
                let expected = format!("See[^a]\n\n[^a]: A rather long\n    line {token}{suffix}\n");
                cases.narrow_footnote("standard", &input, &expected);
            }
        }
        let input = format!("See[^a]\n\n[^a]: 12345678901234\n    {space}\n");
        cases.narrow_footnote("standard", &input, &input);
    }
    cases.run();
}

#[test]
fn reflow_retains_mkdocs_footnote_code_after_blank_lines() {
    let mut cases = ReflowCases::default();
    for gap in ["\n\n", "\n\n\n", "\n   \n  \n", "\n\n\n\n"] {
        let input = format!("Text[^x]\n\n[^x]: Hi.{gap}    One. Two.\n\n    Three. Four.\n\nShort. More.\n");
        let mut expected = input.replace("Short. More.", "Short.\nMore.");
        if gap == "\n\n" {
            expected = expected
                .replace("One. Two.", "One.\n    Two.")
                .replace("Three. Four.", "Three.\n    Four.");
        }
        cases.inline_reflow("mkdocs", &[(&input, &expected)]);
    }
    cases.run();
}

#[test]
fn reflow_recognizes_mixed_indentation_after_mkdocs_footnotes() {
    let mut cases = ReflowCases::default();
    for indent in [" \t", "  \t", "   \t", "  \t "] {
        for prior in ["", "    Earlier. Text.\n\n"] {
            let input =
                format!("Text[^x]\n\n[^x]: Hi.\n\n\n{prior}{indent}One. Two.\n\n    Three. Four.\n\nShort. More.\n");
            let expected = input.replace("Short. More.", "Short.\nMore.");
            cases.inline_reflow("mkdocs", &[(&input, &expected)]);
        }
        let input = format!("Text[^x]\n\n[^x]: Hi.\n\n{indent}One. Two.\n");
        let expected = "Text[^x]\n\n[^x]: Hi.\n\n    One.\n    Two.\n";
        cases.inline_reflow("mkdocs", &[(&input, expected)]);
    }
    cases.run();
}

#[test]
fn reflow_retains_mkdocs_footnote_code_span_newlines() {
    let mut cases = ReflowCases::default();
    for start in [
        "Hello.\n  ",
        "Hi.\n\n    ",
        "Hi.\n\n\n    ",
        "~~~\n    code\n    ~~~\n\n    ",
    ] {
        let input = format!("Text[^x]\n\n[^x]: {start}See `alpha\n    beta` here. Other.\n\nShort. More.\n");
        let expected = input.replace("Short. More.", "Short.\nMore.");
        cases.inline_reflow("mkdocs", &[(&input, &expected)]);
    }
    cases.run();
}

#[test]
fn reflow_preserves_multiline_html_attributes() {
    let mut cases = ReflowCases::default();
    for (before, after) in [
        (
            "See <!-- note --> <a\n    href=\"some file.html\">link</a>",
            "See <!-- note -->\n    <a href=\"some file.html\">link</a>",
        ),
        (
            "See <?note?> <a\n    href=\"some file.html\">link</a>",
            "See <?note?>\n    <a href=\"some file.html\">link</a>",
        ),
        (
            "See <!-- this is a long and important note --> plus some long words in a footnote.",
            "See <!-- this is a long and important note -->\n    plus some long words\n    in a footnote.",
        ),
        (
            "1 <a\n    and 2 > 1 then a lot of text is here.",
            "1 <a and 2 > 1 then\n    a lot of text is\n    here.",
        ),
    ] {
        let input = format!("Text[^x]\n\n[^x]: {before}\n\n    Short. More.\n");
        let expected = format!("Text[^x]\n\n[^x]: {after}\n\n    Short.\n    More.\n");
        cases.reflow_with("pandoc", &[(&input, &expected)], &["MD013.line-length=20"]);
    }
    cases.run();
}

#[test]
fn reflow_keeps_html_attribute_values_intact() {
    let mut cases = ReflowCases::default();
    for opener in [
        "<!-- x\n    --> <a\n    href=\"some file.html\"",
        "<pre>foo</pre> <a\n    href=\"some file.html\"",
        "<a href=\"some\n    file.html\"",
        "<a title=\"> test\"\n    href=\"some file.html\"",
    ] {
        let input = format!("Text[^x]\n\n[^x]: See {opener}>link</a>\n\n    Short. More.\n");
        let expected = input.replace("Short. More.", "Short.\n    More.");
        cases.reflow_with("pandoc", &[(&input, &expected)], &["MD013.line-length=20"]);
    }
    cases.run();
}

#[test]
fn reflow_recognizes_raw_html_after_comments() {
    let mut cases = ReflowCases::default();
    for comment in ["<!-- note\n    -->", "<!--note-->", "<?note?>"] {
        let input = format!(
            "Text[^x]\n\n[^x]: Hello.\n\n    <div>{comment}<pre>\n\n    An example phrase\n\n    </pre></div>\n\n    Short. More.\n"
        );
        let expected = input.replace("Short. More.", "Short.\n    More.");
        cases.reflow_with("pandoc", &[(&input, &expected)], &["MD013.line-length=20"]);
    }
    cases.run();
}

#[test]
fn reflow_protects_raw_html_inside_footnotes() {
    let mut cases = ReflowCases::default();
    for flavor in ["standard", "pandoc", "mkdocs"] {
        for tag in ["pre", "textarea", "script", "style"] {
            let input = format!(
                "Text[^x]\n\n[^x]: Hello.\n\n    <div><{tag}>\n\n    Software Millions\n\n    </{tag}></div>\n\n    Short. More.\n"
            );
            let expected = input.replace("Short. More.", "Short.\n    More.");
            cases.reflow_with(flavor, &[(&input, &expected)], &["MD013.line-length=20"]);
        }
    }
    cases.run();
}

#[test]
fn reflow_preserves_multiline_table_cells_with_either_closing_rule() {
    let mut cases = ReflowCases::default();
    for opener in [
        "-----------------\n    Category Earnings\n    -------- --------",
        "-------- --------\n    Category Earnings\n    -------- --------",
        "-------- --------",
    ] {
        for closer in [
            "-----------------",
            "-------- --------",
            "-",
            "--",
            "---\n    Final. More.",
        ] {
            let input = format!(
                "Text[^x]\n\n[^x]: Note.\n\n    {opener}\n    Software Millions\n\n    Hardware Billions\n\n    Gameplay Hundreds\n    {closer}\n\n    Short. More.\n"
            );
            let expected = input
                .replace("Short. More.", "Short.\n    More.")
                .replace("Final. More.", "Final.\n    More.");
            cases.reflow_with("pandoc", &[(&input, &expected)], &["MD013.line-length=20"]);
        }
    }
    cases.run();
}

#[test]
fn reflow_preserves_empty_cells_in_multiline_footnote_tables() {
    let mut cases = ReflowCases::default();
    for row in ["         Millions", "Software Millions\n\n             Billions"] {
        let input = format!(
            "Text[^x]\n\n[^x]: Note.\n\n    -----------------\n    Category Earnings\n    -------- --------\n    {row}\n\n    Hardware Billions\n\n    Gameplay Hundreds\n    -----------------\n\n    Short. More.\n"
        );
        let expected = input.replace("Short. More.", "Short.\n    More.");
        cases.reflow_with("pandoc", &[(&input, &expected)], &["MD013.line-length=20"]);
    }
    cases.run();
}

#[test]
fn reflow_keeps_single_column_table_alignment_in_footnotes() {
    let mut cases = ReflowCases::default();
    for rule in ["----------------", "-----------------"] {
        for header in [String::new(), format!("Title\n    {rule}\n    ")] {
            let input = format!(
                "Text[^x]\n\n[^x]: Hello.\n\n    {rule}\n    {header}Software Millions\n\n    Hardware Billions\n\n    Customer Relations\n    {rule}\n    Short. More.\n"
            );
            let expected = input.replace("Short. More.", "Short.\n    More.");
            cases.reflow_with("pandoc", &[(&input, &expected)], &["MD013.line-length=20"]);
        }
    }
    cases.run();
}

#[test]
fn reflow_resumes_after_a_one_row_footnote_table() {
    let mut cases = ReflowCases::default();
    for rule in ["-----------------", "-------- --------"] {
        let input =
            format!("Text[^x]\n\n[^x]: Hello.\n\n    {rule}\n    Software Millions\n    {rule}\n    Short. More.\n");
        let expected = input.replace("Short. More.", "Short.\n    More.");
        cases.reflow_with("pandoc", &[(&input, &expected)], &["MD013.line-length=20"]);
    }
    cases.run();
}

#[test]
fn reflow_recognizes_tex_delimiters_after_text_and_with_spaces() {
    let mut cases = ReflowCases::default();
    for prefix in ["", "word ", "{", "a"] {
        for (begin, end) in [(" ", ""), ("", " "), ("\t", ""), ("", "\n    "), ("", "")] {
            let input = format!(
                "Text[^x]\n\n[^x]: {prefix}\\begin{begin}{{verbatim}}\n\n    The price is high.\n\n    \\end{end}{{verbatim}}\n\n    Short. More.\n"
            );
            let expected = input.replace("Short. More.", "Short.\n    More.");
            cases.reflow_with("pandoc", &[(&input, &expected)], &["MD013.line-length=20"]);
        }
    }
    cases.run();
}

#[test]
fn reflow_ignores_escaped_and_quoted_tex_examples() {
    let mut cases = ReflowCases::default();
    for opener in [r"\\begin{quote}", r"`\begin{quote}`", "\\begin\n    {quote}"] {
        let input = format!("Text[^x]\n\n[^x]: {opener}\n\n    Short. More.\n\n    \\end{{quote}}\n");
        let expected = input.replace("Short. More.", "Short.\n    More.");
        cases.reflow_with("pandoc", &[(&input, &expected)], &["MD013.line-length=20"]);
    }
    cases.run();
}

#[test]
fn reflow_keeps_matched_tex_after_an_unclosed_example() {
    let mut cases = ReflowCases::default();
    for env in ["verbatim", "lstlisting", "quote"] {
        let input = format!(
            "Text[^x]\n\n[^x]: \\begin{{{env}}}\n\n    \\begin{{quote}}\n\n    The price is high.\n\n    \\end{{quote}}\n\n    Short. More.\n"
        );
        let expected = input.replace("Short. More.", "Short.\n    More.");
        cases.reflow_with("pandoc", &[(&input, &expected)], &["MD013.line-length=20"]);
    }
    cases.run();
}

#[test]
fn reflow_keeps_examples_and_untagged_html_inside_a_footnote() {
    let mut cases = ReflowCases::default();
    for (open, close) in [
        ("<pre>\n    <!-- </pre> -->", "</pre>"),
        ("<script>\n    <!--", "</script>"),
        ("<pre>\n    [^z]: Something", "</pre>"),
        ("<pre>\n\n    [^z]: Something", "</pre>"),
        ("<!--", "-->"),
        ("<?php", "?>"),
        ("<![CDATA[", "]]>"),
        ("<!DOCTYPE", ">"),
    ] {
        let input = format!(
            "Text[^x]\n\n[^x]: Hello.\n\n    <div>{open}\n\n    This is quite long\n\n    {close}</div>\n\n    Short. More.\n"
        );
        let expected = input.replace("Short. More.", "Short.\n    More.");
        cases.reflow_with("pandoc", &[(&input, &expected)], &["MD013.line-length=20"]);
    }
    cases.run();
}

#[test]
fn reflow_keeps_marker_examples_in_multiline_literals() {
    let mut cases = ReflowCases::default();
    for (open, close) in [
        ("<div><!--", "--></div>"),
        (r"\begin{verbatim}", r"\end{verbatim}"),
        (r"\foo{", "}"),
    ] {
        let input = format!(
            "Text[^x]\n\n[^x]: Hello.\n\n    {open}\n\n    [^z]: Something\n\n    This is quite long\n\n    {close}\n\n    Short. More.\n"
        );
        let expected = input.replace("Short. More.", "Short.\n    More.");
        cases.reflow_with("pandoc", &[(&input, &expected)], &["MD013.line-length=20"]);
    }
    cases.run();
}

#[test]
fn reflow_keeps_adjacent_footnote_definitions_independent() {
    let mut cases = ReflowCases::default();
    for separator in [
        "\n",
        "\n\n",
        "\n\n    <div><pre>\n\n",
        "\n\n    <div><pre>\n\n    This is quite long\n\n",
    ] {
        let input = format!("Text[^x] Text[^z]\n\n[^x]: Hello.{separator}[^z]: One. Two.\n");
        let expected = input.replace("One. Two.", "One.\n    Two.");
        cases.reflow_with("pandoc", &[(&input, &expected)], &["MD013.line-length=20"]);
    }
    cases.run();
}

#[test]
fn reflow_keeps_escaped_and_commented_tex_delimiters() {
    let mut cases = ReflowCases::default();
    for (opener, example, closer) in [
        (r"\begin{verbatim}", r"\\end{verbatim}", r"\end{verbatim}"),
        (r"\begin{quote}", r"% \end{quote}", r"\end{quote}"),
        (r"\begin{quote}", r"\verb|\end{quote}|", r"\end{quote}"),
        (r"\def\foo{", "% }", "}"),
    ] {
        let input = format!(
            "Text[^x]\n\n[^x]: Hello.\n\n    {opener}\n    {example}\n\n    This is quite long\n\n    {closer}\n\n    Short. More.\n"
        );
        let expected = input.replace("Short. More.", "Short.\n    More.");
        cases.reflow_with("pandoc", &[(&input, &expected)], &["MD013.line-length=20"]);
    }
    cases.run();
}

#[test]
fn reflow_keeps_multiline_tex_arguments_after_prose() {
    let mut cases = ReflowCases::default();
    for (command, end) in [
        (r"\foo{", "}"),
        (r"\foo[", "]"),
        (r"\foo {", "}"),
        (r"\foo[a]{", "}"),
        (r"\only<2>{", "}"),
        (r"\foo<alert@2>{", "}"),
        (r"\foo<beamer>{", "}"),
        (r"\über{", "}"),
        (r"\文{", "}"),
        (r"\scalebox2{", "}"),
        (r"\scalebox 3.1{", "}"),
        (r"\scalebox.5{", "}"),
        (r"\foo20pt{", "}"),
        (r"\foo<a b>{", "}"),
        (r"\foo<+->[*]{", "}"),
        (r"\foo[xx]<2>{", "}"),
        (r"\newcommand{\foo}{", "}"),
    ] {
        let input =
            format!("Text[^x]\n\n[^x]: Try {command}\n\n    This is quite long\n\n    {end}\n\n    Short. More.\n");
        let expected = input.replace("Short. More.", "Short.\n    More.");
        cases.reflow_with("pandoc", &[(&input, &expected)], &["MD013.line-length=20"]);
    }
    cases.run();
}

#[test]
fn reflow_wraps_ordinary_prose_near_literal_examples() {
    let mut cases = ReflowCases::default();
    for (open, close) in [
        ("<span>", "</span>"),
        ("<div>", "</div>"),
        ("<div><!--", ""),
        (r"Try \foo bar {", "}"),
        (r"\foo 1 word {", "}"),
        ("costs 3.1{", "}"),
        (r"\foo<abc>{", "}"),
        (r"\foo{a}<2>{", "}"),
        (r"\foo <2-> {", "}"),
        (r"\starttyping", r"\stopquote"),
        (r"\textbf{", "}"),
        (r"\textit{", "}"),
        (r"\section{", "}"),
    ] {
        let input = format!("Text[^x]\n\n[^x]: Hello.\n\n    {open}\n\n    Short. More.\n\n    {close}\n");
        let expected = input.replace("Short. More.", "Short.\n    More.");
        cases.reflow_with("pandoc", &[(&input, &expected)], &["MD013.line-length=20"]);
    }
    cases.run();
}

#[test]
fn reflow_ignores_environment_examples_in_literal_tex() {
    let mut cases = ReflowCases::default();
    for env in [
        "verbatim",
        "lstlisting",
        "Verbatim",
        "minted",
        "verbatim*",
        "BVerbatim",
        "code",
        "comment",
    ] {
        for inner in [r"\begin{align}", &format!("\\begin{{{env}}}")] {
            let input = format!(
                "Text[^x]\n\n[^x]: \\begin{{{env}}}\n\n    {inner}\n\n    The price is high.\n\n    \\end{{{env}}}\n\n    Short. More.\n"
            );
            let expected = input.replace("Short. More.", "Short.\n    More.");
            cases.reflow_with("pandoc", &[(&input, &expected)], &["MD013.line-length=20"]);
        }
    }
    cases.run();
}

#[test]
fn reflow_keeps_context_environments_in_footnotes() {
    let mut cases = ReflowCases::default();
    for (open, close) in [
        (r"\starttyping", r"\stoptyping"),
        (r"\startexample", r"\stopexample"),
        (r"\start[foo]", r"\stop[foo]"),
        (r"\startfoo2", r"\stopfoo"),
        (r"\startfoo \startbar", r"\stopbar \stopfoo"),
        (r"\starttyping \startfoo", r"\stoptyping"),
        (r"Try \starttyping[a]", r"\stoptyping"),
    ] {
        let input = format!(
            "Text[^x]\n\n[^x]: Hello.\n\n    {open}\n\n    The price is high.\n\n    {close}\n\n    Short. More.\n"
        );
        let expected = input.replace("Short. More.", "Short.\n    More.");
        cases.reflow_with("pandoc", &[(&input, &expected)], &["MD013.line-length=20"]);
    }
    cases.run();
}

#[test]
fn reflow_keeps_tex_with_an_inline_closing_delimiter() {
    let mut cases = ReflowCases::default();
    for env in ["quote", "verbatim"] {
        let input = format!(
            "Text[^x]\n\n[^x]: \\begin{{{env}}}\n\n    The price is high.\n\n    text\\end{{{env}}}\n\n    Short. More.\n"
        );
        let expected = input.replace("Short. More.", "Short.\n    More.");
        cases.reflow_with("pandoc", &[(&input, &expected)], &["MD013.line-length=20"]);
    }
    cases.run();
}

#[test]
fn reflow_keeps_blank_lines_before_uncollected_footnote_blocks() {
    let mut cases = ReflowCases::default();
    for block in ["# Heading", "[^s]: Hi."] {
        let input = format!("Text[^x]\n\n[^x]: Hello. More.\n\n    {block}\n\n    Short. More.\n");
        let expected = input.replace(". More.", ".\n    More.");
        cases.reflow_with("pandoc", &[(&input, &expected)], &["MD013.line-length=20"]);
    }
    cases.run();
}

#[test]
fn reflow_preserves_footnote_call_arguments() {
    let mut cases = ReflowCases::default();
    for flavor in ["standard", "mkdocs", "pandoc"] {
        for tag in [
            "call(user) render()",
            "call(user, value) render()",
            "call (user) render()",
            "callout(user)",
        ] {
            let input = format!(
                "Text[^x]\n\n[^x]: Hello.\n\n    {{% {tag} %}}\n\n    One. Two.\n\n    {{% endcall %}}\n\n    Short. More.\n"
            );
            let mut expected = input.replace("Short. More.", "Short.\n    More.");
            if tag == "callout(user)" {
                expected = expected.replace("One. Two.", "One.\n    Two.");
            }
            cases.inline_reflow(flavor, &[(&input, &expected)]);
        }
    }
    cases.run();
}

#[test]
fn reflow_preserves_footnote_template_values() {
    let mut cases = ReflowCases::default();
    for (flavor, open, close) in [
        ("mkdocs", r#"{{ "BEGIN"#, r#"END" | tojson }}"#),
        ("mkdocs", r#"{% set msg = "BEGIN"#, r#"END" %}"#),
        ("mkdocs", "{% set msg %}", "{% endset %}"),
        ("mkdocs", "{% set msg | indent(width=2) %}", "{% endset %}"),
        ("mkdocs", r#"{% set msg | replace("=", "-") %}"#, "{% endset %}"),
        ("mkdocs", "{% macro msg() %}", "{% endmacro %}"),
        ("mkdocs", "{% call capture() %}", "{% endcall %}"),
        ("mkdocs", "{% filter tojson %}", "{% endfilter %}"),
        ("mkdocs", "{% raw %}", "{% endraw %}"),
        ("mdx", "{String.raw`", "`}"),
    ] {
        let input = format!(
            "Text[^x]\n\n[^x]: Hello.\n\n    {open}\n\n    Software Millions\n\n    {close}\n\n    Short. More.\n"
        );
        let expected = input.replace("Short. More.", "Short.\n    More.");
        cases.reflow_with(flavor, &[(&input, &expected)], &["MD013.line-length=20"]);
    }
    cases.run();
}

#[test]
fn reflow_preserves_table_indentation_after_an_html_tag() {
    let mut cases = ReflowCases::default();
    for indent in ["\t", "  \t", "    "] {
        let input = format!(
            "Text[^x]\n\n[^x]: Hello.\n\n{indent}<hr />\n{indent}-------- --------\n{indent}Software Millions\n\n{indent}Hardware Billions\n{indent}-------- --------\n\n    Short. More.\n"
        );
        let expected = input.replace("Short. More.", "Short.\n    More.");
        cases.reflow_with("pandoc", &[(&input, &expected)], &["MD013.line-length=20"]);
    }
    cases.run();
}

#[test]
fn reflow_keeps_simple_tables_after_a_thematic_break_or_heading() {
    let mut cases = ReflowCases::default();
    for block in ["***", "* * *", "___", "_ _ _", "# Heading", "## Heading"] {
        let input = format!(
            "Text[^x]\n\n[^x]: Hello.\n\n    {block}\n    Product  Revenue\n    -------- --------\n    Software Millions\n\n    Short. More.\n"
        );
        let expected = input.replace("Short. More.", "Short.\n    More.");
        cases.reflow_with("pandoc", &[(&input, &expected)], &["MD013.line-length=20"]);
    }
    cases.run();
}

#[test]
fn reflow_keeps_pandoc_tables_after_empty_containers() {
    let mut cases = ReflowCases::default();
    for marker in [
        "-", "- -", "- +", "*", "+", "1.", "(1)", "iv.", "mix.", "a)", "#.", "(@tag)", "@tag.", ">>", "> -", "- + *",
    ] {
        let input = format!(
            "Text[^x]\n\n[^x]: Hello.\n\n    {marker}\n    Category Earnings\n    -------- --------\n    Software Millions\n\n    Short. More.\n"
        );
        let expected = input.replace("Short. More.", "Short.\n    More.");
        cases.reflow_with("pandoc", &[(&input, &expected)], &["MD013.line-length=20"]);
    }
    cases.run();
}

#[test]
fn reflow_does_not_consume_a_pandoc_table_header_as_a_marker() {
    let mut cases = ReflowCases::default();
    for marker in ["1.", "i.", "(#)", ">>"] {
        let input = format!("Text[^x]\n\n[^x]: Hello.\n\n    {marker}\n    -------- --------\n    Software Millions\n");
        cases.narrow_footnote("pandoc", &input, &input);
    }
    for prefix in ["qq.", "im.", "iX.", "**", "- Hello", "> hello", "- [ ]"] {
        let input = format!(
            "Text[^x]\n\n[^x]: Hello.\n\n    {prefix}\n    Name Cost\n    -------- --------\n    Software Millions\n"
        );
        let expected = input.replace("Software Millions", "Software\n    Millions");
        cases.narrow_footnote("pandoc", &input, &expected);
    }
    cases.run();
}

#[test]
fn reflow_preserves_a_multiline_table_after_a_block() {
    let mut cases = ReflowCases::default();
    for block in [
        "Heading\n    ===",
        "Heading\n    ---",
        "# Heading",
        "~~~\n    xx\n    ~~~",
        "::: block",
        "<hr />",
        "<button>",
        "<ins>",
        "<div>",
        "</div>",
    ] {
        let input = format!(
            "Text[^x]\n\n[^x]: Hello.\n\n    {block}\n    -------- --------\n    Software Millions\n\n    Hardware Billions\n    -------- --------\n\n    Short. More.\n"
        );
        let expected = input.replace("Short. More.", "Short.\n    More.");
        cases.reflow_with("pandoc", &[(&input, &expected)], &["MD013.line-length=20"]);
    }
    cases.run();
}

#[test]
fn reflow_distinguishes_a_table_after_a_heading_from_setext_text() {
    let mut cases = ReflowCases::default();
    let input =
        "Text[^x]\n\n[^x]: Hello.\n\n    # Heading\n    ---\n    Software Millions\n\n    Hardware Billions\n    ---\n";
    let prose = input.replace("Software Millions", "Software\n    Millions");
    let table = input.replace("# Heading", "Heading\n    ===");
    cases.reflow_with(
        "pandoc",
        &[(input, &prose), (&table, &table)],
        &["MD013.line-length=20", "MD013.reflow-mode='default'"],
    );
    cases.run();
}

#[test]
fn reflow_wraps_after_a_footnote_heading_without_a_blank_line() {
    let mut cases = ReflowCases::default();
    let input = "Text[^x]\n\n[^x]: Hello.\n\n    Heading\n    ---\n    Here is a longer paragraph that should wrap correctly.\n";
    let expected = input
        .replace("paragraph that should wrap", "paragraph that should\n    wrap")
        .replace("longer paragraph", "longer\n    paragraph");
    cases.reflow_with(
        "pandoc",
        &[(input, &expected)],
        &["MD013.line-length=30", "MD013.reflow-mode='default'"],
    );
    cases.run();
}

#[test]
fn reflow_uses_the_full_continuation_after_a_long_footnote_label() {
    let mut cases = ReflowCases::default();
    let input = "Text[^longer-label]\n\n[^longer-label]: The rest of the text.  It fits on two lines.\n";
    let expected =
        "Text[^longer-label]\n\n[^longer-label]: The\n    rest of the\n    text.  It fits\n    on two lines.\n";
    cases.reflow_with(
        "standard",
        &[(input, expected)],
        &[
            "MD013.line-length=20",
            "MD013.reflow-mode='default'",
            "MD013.reflow-sentence-double-space=true",
        ],
    );
    cases.run();
}

#[test]
fn reflow_preserves_a_tex_document_through_the_end_of_the_note() {
    let mut cases = ReflowCases::default();
    let input = "Text[^x]\n\n[^x]: Hello.\n\n    \\begin{document}\n\n    Software Millions\n\n    \\end{document}\n\n    Short. More.\n\nNext. Note.\n";
    let expected = input.replace("Next. Note.", "Next.\nNote.");
    cases.reflow_with("pandoc", &[(input, &expected)], &["MD013.line-length=20"]);
    cases.run();
}

#[test]
fn reflow_recovers_an_outer_match_before_an_independent_tex_block() {
    let mut cases = ReflowCases::default();
    for opener in [r"\begin{x}", r"\begin{x}\verb|\end{x}|", r"\begin{x} % \end{x}"] {
        let input = format!(
            "Text[^x]\n\n[^x]: Hello.\n\n    \\begin{{outer}}\n    {opener}\n\n    keep these spaces\n\n    \\end{{outer}}\n\n    Short. More.\n\n    \\begin{{x}}\n    \\end{{x}}\n"
        );
        let expected = input.replace("Short. More.", "Short.\n    More.");
        cases.reflow_with("pandoc", &[(&input, &expected)], &["MD013.line-length=20"]);
    }
    cases.run();
}

#[test]
fn reflow_keeps_independent_blocks_after_an_unmatched_tex_example() {
    let mut cases = ReflowCases::default();
    let input = "Text[^x]\n\n[^x]: Hello.\n\n    \\begin{outer}\n    \\begin{verbatim}\n\n    keep these spaces\n\n    \\end{outer}\n\n    Short. More.\n\n    \\begin{foo}\n\n    other text to keep\n\n    \\end{foo}\n\n    \\begin{verbatim}\n    \\end{verbatim}\n";
    let expected = input.replace("Short. More.", "Short.\n    More.");
    cases.reflow_with("pandoc", &[(input, &expected)], &["MD013.line-length=20"]);
    cases.run();
}

#[test]
fn reflow_ignores_outer_closers_in_nested_tex() {
    let mut cases = ReflowCases::default();
    for env in ["verbatim", "SaveVerbatim", "custom"] {
        let input = format!(
            "Text[^x]\n\n[^x]: Hello.\n\n    \\begin{{quote}}\n    \\begin{{{env}}}\n    \\end{{quote}}\n\n    keep these spaces\n\n    \\end{{{env}}}\n    \\end{{quote}}\n\n    Short. More.\n"
        );
        let expected = input.replace("Short. More.", "Short.\n    More.");
        cases.reflow_with("pandoc", &[(&input, &expected)], &["MD013.line-length=20"]);
    }
    cases.run();
}

#[test]
fn reflow_keeps_prose_after_a_literal_tex_closer() {
    let mut cases = ReflowCases::default();
    for (env, args) in [
        ("verbatim", ""),
        ("BVerbatim", ""),
        ("minted", "{python}"),
        ("tikzpicture", ""),
    ] {
        let input = format!(
            "Text[^x]\n\n[^x]: Hello.\n\n    \\begin{{{env}}}{args}\n    \\verb|\\end{{{env}}}|\n\n    Short. More.\n\n    \\end{{{env}}}\n"
        );
        let expected = input.replace("Short. More.", "Short.\n    More.");
        cases.reflow_with("pandoc", &[(&input, &expected)], &["MD013.line-length=20"]);
    }
    cases.run();
}

#[test]
fn reflow_ignores_quoted_closers_in_tex() {
    let mut cases = ReflowCases::default();
    for env in [
        "SaveVerbatim",
        "listing",
        "minted",
        "code",
        "tt",
        "LVerbatim",
        "Verbatim*",
    ] {
        let input = format!(
            "Text[^x]\n\n[^x]: Hello.\n\n    \\begin{{{env}}}\n    \\verb|\\end{{{env}}}|\n\n    keep these spaces\n\n    \\end{{{env}}}\n\n    Short. More.\n"
        );
        let expected = input.replace("Short. More.", "Short.\n    More.");
        cases.reflow_with("pandoc", &[(&input, &expected)], &["MD013.line-length=20"]);
    }
    cases.run();
}

#[test]
fn reflow_keeps_raw_tex_next_to_html_and_unmatched_examples() {
    let mut cases = ReflowCases::default();
    for (open, close) in [
        ("<div>\n    \\begin{verbatim}", "\\end{verbatim}\n    </div>"),
        (
            "\\begin{VerbatimOut}{example.tex}\n    \\begin{document}",
            r"\end{VerbatimOut}",
        ),
        ("\\begin{custom}\n    \\begin{document}", r"\end{custom}"),
        ("\\begin{custom}\n    \\begin{custom}", r"\end{custom}"),
    ] {
        let input = format!(
            "Text[^x]\n\n[^x]: Hello.\n\n    {open}\n\n    Software Millions\n\n    {close}\n\n    Short. More.\n"
        );
        let expected = input.replace("Short. More.", "Short.\n    More.");
        cases.reflow_with("pandoc", &[(&input, &expected)], &["MD013.line-length=20"]);
    }
    cases.run();
}

#[test]
fn reflow_protects_raw_tex_around_apparent_markdown_blocks() {
    let mut cases = ReflowCases::default();
    for inner in ["    x", "<div>foo</div>", "~~~\n    code\n    ~~~"] {
        let input = format!(
            "Text[^x]\n\n[^x]: Note.\n\n    \\begin{{verbatim}}\n\n    {inner}\n\n    Software Millions\n\n    \\end{{verbatim}}\n\n    Short. More.\n"
        );
        let expected = input.replace("Short. More.", "Short.\n    More.");
        cases.reflow_with("pandoc", &[(&input, &expected)], &["MD013.line-length=20"]);
    }
    cases.run();
}

#[test]
fn reflow_protects_raw_tex_inside_footnotes() {
    let mut cases = ReflowCases::default();
    for flavor in ["pandoc", "quarto"] {
        for env in ["verbatim", "lstlisting", "quote"] {
            let input = format!(
                "Text[^x]\n\n[^x]: Hello.\n\n    \\begin{{{env}}}\n\n    Software Millions\n\n    \\end{{{env}}}\n\n    Short. More.\n"
            );
            let expected = input.replace("Short. More.", "Short.\n    More.");
            cases.reflow_with(flavor, &[(&input, &expected)], &["MD013.line-length=20"]);
        }
    }
    cases.run();
}

#[test]
fn reflow_wraps_abbreviations_with_double_spacing_in_a_narrow_footnote() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("doc.md");
    fs::write(
        dir.path().join(".rumdl.toml"),
        "[MD013]\nreflow=true\nline-length=24\nreflow-mode='semantic-line-breaks'\nreflow-sentence-double-space=true\n",
    )
    .unwrap();
    let input = "Text[^x]\n\n[^x]: We asked Dr. Smith to talk about the challenges and solve them.\n";
    fs::write(&path, input).unwrap();
    assert!(run("fmt", dir.path()).status.success());
    let fixed = fs::read_to_string(&path).unwrap();
    assert!(fixed.lines().all(|l| l.len() <= 24), "{fixed:?}");
    assert_eq!(
        fixed.split_whitespace().collect::<Vec<_>>(),
        input.split_whitespace().collect::<Vec<_>>()
    );
    assert!(run("check", dir.path()).status.success());
}

#[test]
fn reflow_preserves_a_table_after_two_blank_lines_in_a_footnote() {
    let mut cases = ReflowCases::default();
    for flavor in ["pandoc", "quarto"] {
        let input =
            "Hi[^1].\n\n[^1]: Hello.\n\n\n    Category Earnings\n    -------- --------\n    Software Millions\n";
        cases.reflow_with(flavor, &[(input, input)], &["MD013.line-length=20"]);
    }
    cases.run();
}

#[test]
fn reflow_protects_definitions_after_a_fence_on_the_footnote_marker() {
    let mut cases = ReflowCases::default();
    for flavor in ["pandoc", "quarto"] {
        let input = "Text[^x]\n\n[^x]: ~~~\n    code\n    ~~~\n    The cost is here ~ 50\n\n    Short. More.\n";
        let expected = input.replace("Short. More.", "Short.\n    More.");
        cases.reflow_with(flavor, &[(input, &expected)], &["MD013.line-length=20"]);
    }
    cases.run();
}

#[test]
fn reflow_preserves_braced_tex_commands_and_wraps_sibling_prose() {
    let mut cases = ReflowCases::default();
    for opener in [
        r"\newcommand{\foo}{",
        r"\providecommand{\bar}[1]{",
        r"\newcommand{\bar}[1]{",
        r"\renewcommand{\bar}[1]{",
        r"\DeclareRobustCommand{\bar}[1]{",
        r"\def\myexample{",
        r"\def\foo#1,#2{",
        r"\gdef\foo#1.#2{",
        r"\edef\foo#1abc#2{",
        r"\xdef\foo[#1]{",
        r"\foo{",
        r"\def\myexample#1{{#1} \{",
        "\\newcommand{\\foo}\n    {",
    ] {
        let input = format!(
            "Text[^x]\n\n[^x]: Hello.\n\n    {opener}\n\n    The price is high.\n\n    }}\n\n    Short. More.\n"
        );
        let expected = input.replace("Short. More.", "Short.\n    More.");
        cases.reflow_with("pandoc", &[(&input, &expected)], &["MD013.line-length=20"]);
    }
    cases.run();
}

#[test]
fn reflow_does_not_extend_a_footnote_reference_into_a_later_label() {
    let mut cases = ReflowCases::default();
    let input = "[^1] explains [the rule]: wrap long lines at forty columns when possible.\nMore words follow here on the next line.\n\n[^1]: Note.\n";
    let expected = input.replace("long lines", "long\nlines");
    for flavor in ["pandoc", "quarto"] {
        cases.reflow_with(
            flavor,
            &[(input, &expected)],
            &["MD013.line-length=40", "MD013.reflow-mode='default'"],
        );
    }
    cases.run();
}

#[test]
fn reflow_skips_pandoc_reference_labels_with_spaces() {
    let mut cases = ReflowCases::default();
    for flavor in ["pandoc", "quarto"] {
        for label in ["my note", "my\tnote", "a [b] c", "a[b]c", "a ` b", "a `]` b", r"a\] b"] {
            let input = format!("Text[^{label}]\n\n[^{label}]: Example second part.\n\nShort. More.\n");
            let expected = input.replace("Short. More.", "Short.\nMore.");
            cases.reflow_with(flavor, &[(&input, &expected)], &["MD013.line-length=20"]);
        }
    }
    cases.run();
}

#[test]
fn reflow_wraps_ambiguous_gaps_when_a_hard_break_segment_needs_wrapping() {
    let mut cases = ReflowCases::default();
    for start in ["Today  we met Dr. Jones.", "Today we met Dr.  Jones."] {
        let input = format!("[^1]: {start} We talked about the coming year.  \n    Next.\n");
        let expected = "[^1]: Today we met Dr.\n    Jones.\n    We talked about the\n    coming year.  \n    Next.\n";
        cases.reflow_with(
            "standard",
            &[(&input, expected)],
            &["MD013.line-length=24", "MD013.reflow-sentence-double-space=true"],
        );
    }
    cases.run();
}

#[test]
fn reflow_preserves_tex_after_a_percentage_in_prose() {
    let mut cases = ReflowCases::default();
    for command in [r"\parbox{3cm}{", r"\foo[abc]{"] {
        let input =
            format!("Text[^x]\n\n[^x]: 50% {command}\n\n    This is quite long\n\n    }}\n\n    Short. More.\n");
        let expected = input.replace("Short. More.", "Short.\n    More.");
        cases.reflow_with("pandoc", &[(&input, &expected)], &["MD013.line-length=20"]);
    }
    cases.run();
}

#[test]
fn reflow_distinguishes_a_thematic_break_from_a_table_divider() {
    let mut cases = ReflowCases::default();
    let prose = "This is quite a long paragraph that should wrap in this note.";
    let rule = format!("Text[^x]\n\n[^x]: Hello.\n\n    - - -\n    {prose}\n");
    let wrapped = rule.replace(
        prose,
        "This is quite a long\n    paragraph that should\n    wrap in this note.",
    );
    let headed = rule.replace("    - - -", "    Heading\n    - - -");
    let closed = format!("{rule}\n    Postscript\n    ---\n");
    cases.reflow_with(
        "pandoc",
        &[(&rule, &wrapped), (&headed, &headed), (&closed, &closed)],
        &["MD013.line-length=30"],
    );
    cases.run();
}

#[test]
fn reflow_wraps_after_a_double_sentence_gap_before_a_hard_break() {
    let mut cases = ReflowCases::default();
    let input = "[^x]: We are here.  iOS works well with our existing setup.  \n    Next.\n";
    let expected = "[^x]: We are here.  iOS\n    works well with our\n    existing setup.  \n    Next.\n";
    cases.reflow_with(
        "standard",
        &[(input, expected)],
        &["MD013.line-length=24", "MD013.reflow-sentence-double-space=true"],
    );
    cases.run();
}

#[test]
fn reflow_keeps_double_space_before_a_footnote_break_stable() {
    let mut cases = ReflowCases::default();
    let input = "[^x]: Hello!\n    See Dr.  Miller  \n    Next.\n";
    cases.reflow_with(
        "standard",
        &[(input, input)],
        &["MD013.line-length=20", "MD013.reflow-sentence-double-space=true"],
    );
    cases.run();
}

#[test]
fn reflow_preserves_raw_tex_before_a_footnote_break() {
    let mut cases = ReflowCases::default();
    for flavor in ["pandoc", "quarto"] {
        let input = "Text[^x]\n\n[^x]: Try \\verb+x y+  \n    More text.\n";
        cases.reflow_with(flavor, &[(input, input)], &["MD013.line-length=20"]);
    }
    cases.run();
}

#[test]
fn reflow_keeps_literal_braces_with_the_preceding_text() {
    let mut cases = ReflowCases::default();
    let input = "Text[^x]\n\n[^x]: The cost is {#foobar}  \n    More text.\n";
    cases.reflow_with("mkdocs", &[(input, input)], &["MD013.line-length=20"]);
    cases.run();
}

#[test]
fn reflow_keeps_literal_attributes_at_footnote_breaks() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("doc.md");
    fs::write(
        dir.path().join(".rumdl.toml"),
        "[global]\nflavor='mkdocs'\n[MD013]\nreflow=true\nline-length=20\n",
    )
    .unwrap();
    for attr in ["{#tag}", "{.tag}", "{k=v}", "{word}"] {
        let input = format!("Text[^x]\n\n[^x]: The cost is {attr}  \n    More text.\n");
        fs::write(&path, &input).unwrap();
        assert!(run("fmt", dir.path()).status.success());
        assert_eq!(fs::read_to_string(&path).unwrap(), input);
        assert_eq!(length_warnings(dir.path())[0]["fixable"], false);
    }
}

#[test]
fn reflow_keeps_setext_heading_text_in_narrow_footnotes() {
    let mut cases = ReflowCases::default();
    for flavor in ["pandoc", "quarto", "mkdocs"] {
        let start = "Text[^x]\n\n[^x]: Note.\n\n    Hello world friend\n    ===\n\n";
        let input = format!("{start}    Short. More.\n");
        let expected = format!("{start}    Short.\n    More.\n");
        cases.reflow_with(flavor, &[(&input, &expected)], &["MD013.line-length=20"]);
    }
    cases.run();
}

#[test]
fn reflow_keeps_dotted_pandoc_abbreviations_before_hard_breaks() {
    let mut cases = ReflowCases::default();
    for flavor in ["pandoc", "quarto"] {
        for word in ["e.g.", "i.e.", "M.D.", "M.A.", "n.b.", "q.v.", "s.v.", "Ph.D.", "s.vv."] {
            let input = format!("Text[^x]\n\n[^x]: Take {word} apples  \n    Read more.\n");
            let expected = input.replace("Take ", "Take\n    ");
            cases.reflow_with(flavor, &[(&input, &expected)], &["MD013.line-length=20"]);
        }
    }
    cases.run();
}

#[test]
fn reflow_keeps_protected_footnote_warnings_separate() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("doc.md");
    let protected = "Text[^x]\n\n[^x]: Several words make this protected line too long.\t\n    next.\n\n";
    for mode in ["default", "normalize"] {
        fs::write(
            dir.path().join(".rumdl.toml"),
            format!("[global]\nflavor='pandoc'\n[MD013]\nreflow=true\nline-length=30\nreflow-mode='{mode}'\n"),
        )
        .unwrap();
        let two_long_lines = "[^1]: alpha beta gamma delta one two\n    alpha beta gamma delta epsilon zeta\n";
        fs::write(&path, two_long_lines).unwrap();
        let warnings = length_warnings(dir.path());
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert_eq!(warnings[0]["line"], 1);
        assert_eq!(warnings[0]["message"], "Line length 39 exceeds 30 characters");
        assert_eq!(warnings[0]["fixable"], true);
        assert!(run("fmt", dir.path()).status.success());
        assert!(run("check", dir.path()).status.success());
        let short = format!("{protected}    Good\n    news.\n");
        fs::write(&path, &short).unwrap();
        let warnings = length_warnings(dir.path());
        assert_eq!(warnings.len(), 1);
        assert_eq!(warnings[0]["fixable"], false);
        assert!(run("fmt", dir.path()).status.success());
        assert_eq!(fs::read_to_string(&path).unwrap(), short);

        fs::write(
            &path,
            format!("{protected}    Good morning here comes another longer line of prose.\n"),
        )
        .unwrap();
        let warnings = length_warnings(dir.path());
        assert_eq!(warnings.len(), 2, "{warnings:?}");
        assert_eq!(warnings[0]["line"], 3);
        assert_eq!(warnings[0]["fixable"], false);
        assert_eq!(warnings[1]["line"], 6);
        assert_eq!(warnings[1]["fixable"], true);
        assert_eq!(warnings[1]["message"], "Line length 57 exceeds 30 characters");
        assert!(run("fmt", dir.path()).status.success());
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            format!("{protected}    Good morning here comes\n    another longer line of\n    prose.\n")
        );
        assert_eq!(length_warnings(dir.path()), warnings[..1]);
    }
}

#[test]
fn reflow_keeps_pandoc_abbreviation_space_in_default_mode() {
    let dir = tempfile::tempdir().unwrap();
    let input = "Yesterday we met Dr. Smith.\n";
    let path = dir.path().join("doc.md");
    fs::write(
        dir.path().join(".rumdl.toml"),
        "[global]\nflavor='pandoc'\n[MD013]\nreflow=true\nline-length=20\n",
    )
    .unwrap();
    fs::write(&path, input).unwrap();
    let warnings = length_warnings(dir.path());
    assert_eq!(warnings.len(), 1);
    assert_eq!(warnings[0]["fixable"], true);
    assert!(run("fmt", dir.path()).status.success());
    assert_eq!(fs::read_to_string(&path).unwrap(), "Yesterday we met\nDr. Smith.\n");
    assert!(run("check", dir.path()).status.success());
}

#[test]
fn semantic_reflow_keeps_internal_tabs_in_markup() {
    let mut cases = ReflowCases::default();
    for flavor in ["pandoc", "quarto", "mkdocs"] {
        for prefix in ["", "- ", "> ", "Text[^x]\n\n[^x]: "] {
            for literal in [
                "`a\tb`",
                "`first\na\tb\nlast`",
                "[x](<a\tb>)",
                "$a\tb$",
                "<span title=\"a\tb\">hi</span>",
            ] {
                let input = format!("{prefix}Some words for testing and One {literal} then more words follow.\n");
                cases.reflow_with(flavor, &[(&input, &input)], &["MD013.line-length=20"]);
            }
        }
        cases.inline_reflow(flavor, &[("One.\tTwo.\n", "One.\nTwo.\n")]);
    }
    cases.run();
}

#[test]
fn semantic_reflow_keeps_inline_tabs_in_lazy_footnotes() {
    let mut cases = ReflowCases::default();
    for flavor in ["pandoc", "quarto"] {
        for literal in ["[x](<a\tb>)", "`a\tb`"] {
            let input = format!("Text[^x]\n\n[^x]: Hello.\n  Before.\nRun {literal} now.\n");
            cases.inline_reflow(flavor, &[(&input, &input)]);
        }
    }
    cases.run();
}

#[test]
fn reflow_leaves_short_prose_alone_beside_long_code_and_html() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("doc.md");
    fs::write(
        dir.path().join(".rumdl.toml"),
        "[global]\nflavor='pandoc'\n[MD013]\nreflow=true\nline-length=20\n",
    )
    .unwrap();
    for input in [
        "- Hi\n  dear\n\n  ~~~\n  this code line has very many words\n  ~~~\n",
        "- Hi\n  dear\n\n  <div>too long too long too long</div>\n",
        "Text[^x]\n\n[^x]: Hi\n    dear\n\n    ~~~\n    this code line has very many words\n    ~~~\n",
    ] {
        fs::write(&path, input).unwrap();
        assert!(run("fmt", dir.path()).status.success());
        assert_eq!(fs::read_to_string(&path).unwrap(), input);
    }
}

#[test]
fn reflow_does_not_offer_an_indent_change_for_a_protected_list_warning() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("doc.md");
    for mode in ["default", "normalize"] {
        fs::write(
            dir.path().join(".rumdl.toml"),
            format!("[global]\nflavor='pandoc'\n[MD013]\nreflow=true\nline-length=20\nreflow-mode='{mode}'\n"),
        )
        .unwrap();
        for input in [
            "- Overlong paragraph with tab at end.\t\n  next.\n\n    Good.\n",
            "- One.\t\n  Overlong continuation without a tab.\n\n    Good.\n",
        ] {
            fs::write(&path, input).unwrap();
            let warnings = length_warnings(dir.path());
            assert_eq!(warnings.len(), 1);
            assert_eq!(warnings[0]["fixable"], false, "{mode} {warnings:?}");
            let output = run("fmt", dir.path());
            assert!(output.status.success(), "{mode} {output:?}");
            assert_eq!(fs::read_to_string(&path).unwrap(), input);
        }
        let protected = "- Overlong paragraph with tab at end.\t\n  next.\n\n";
        fs::write(&path, format!("{protected}    Some more words go here.\n")).unwrap();
        let warnings = length_warnings(dir.path());
        assert_eq!(warnings.len(), 2, "{warnings:?}");
        assert_eq!(warnings[0]["line"], 1);
        assert_eq!(warnings[0]["fixable"], false);
        assert_eq!(warnings[1]["line"], 4);
        assert_eq!(warnings[1]["fixable"], true);
        assert_eq!(warnings[1]["message"], "Line length 28 exceeds 20 characters");
        for _ in 0..2 {
            assert!(run("fmt", dir.path()).status.success());
            assert_eq!(
                fs::read_to_string(&path).unwrap(),
                format!("{protected}  Some more words go\n  here.\n")
            );
            let warnings = length_warnings(dir.path());
            assert_eq!(warnings.len(), 1);
            assert_eq!(warnings[0]["fixable"], false);
        }
    }
}

#[test]
fn semantic_reflow_preserves_footnote_abbreviation_gaps() {
    let mut cases = ReflowCases::default();
    for flavor in ["pandoc", "quarto"] {
        let soft = "Text[^x]\n\n[^x]: Hello.\n  I spoke to Dr.\n  Smith today.\n";
        let markup = "Text[^x]\n\n[^x]: Hello.\n  I *spoke* to Dr. Smith today.\n";
        let trailing = "Text[^x]\n\n[^x]: Hello.\n  I spoke to Dr. \n  Smith today.\n";
        let marker = "Text[^x]\n\n[^x]: See Dr.\n  Smith today.\n";
        let repeated = "Text[^x]\r\n\r\n[^x]: See Dr.\r\n  I spoke to Dr. Smith today.\r\n";
        cases.reflow_with(
            flavor,
            &[
                (marker, marker),
                (
                    repeated,
                    "Text[^x]\r\n\r\n[^x]: See Dr.\r\n  I spoke to\r\n  Dr. Smith today.\r\n",
                ),
                (
                    "Text[^x]\n\n[^x]: Hello.\n  I spoke to Dr. Smith today.\n",
                    "Text[^x]\n\n[^x]: Hello.\n  I spoke to\n  Dr. Smith today.\n",
                ),
                (soft, soft),
                (markup, markup),
                (trailing, trailing),
            ],
            &["MD013.line-length=20"],
        );
        for prefix in ["", "- ", "> ", "Text[^x]\n\n[^x]: "] {
            let input = format!("{prefix}I *spoke* to Dr. Smith today.\n");
            cases.reflow_with(flavor, &[(&input, &input)], &["MD013.line-length=19"]);
        }
    }
    cases.run();
}

#[test]
fn semantic_reflow_skips_indented_code_after_a_fence_in_a_footnote() {
    let mut cases = ReflowCases::default();
    let prefix = "Text[^x]\n\n[^x]: ~~~\n    text\n    ~~~\n\n";
    let ticks = format!("{prefix}        echo `\n    `code` follows.\n");
    let plain = format!("{prefix}        echo foo\n    Three. Four.\n");
    let expected = plain.replace("Three. Four.", "Three.\n    Four.");
    for flavor in ["pandoc", "quarto", "mkdocs"] {
        cases.inline_reflow(flavor, &[(&ticks, &ticks), (&plain, &expected)]);
    }
    cases.run();
}

#[test]
fn reflow_retains_the_item_column_when_a_tab_keeps_a_paragraph_in_place() {
    let mut cases = ReflowCases::default();
    for flavor in ["pandoc", "quarto"] {
        for mode in ["default", "normalize"] {
            let protected = "One\t\n    next.";
            let prose = "This is another paragraph that needs wrapping.";
            let wrapped = "This is another\n    paragraph that\n    needs wrapping.";
            let first = format!("-   {protected}\n\n    {prose}\n");
            let second = format!("-   {prose}\n\n    {protected}\n");
            cases.reflow_with(
                flavor,
                &[
                    (&first, &first.replace(prose, wrapped)),
                    (&second, &second.replace(prose, wrapped)),
                ],
                &["MD013.line-length=20", &format!("MD013.reflow-mode=\"{mode}\"")],
            );
        }
    }
    cases.run();
}

#[test]
fn semantic_reflow_leaves_literal_indentation_in_lazy_footnote_code_spans() {
    let mut cases = ReflowCases::default();
    for flavor in ["pandoc", "quarto", "mkdocs"] {
        let lazy = "Text[^x]\n\n[^x]: Hello.\n  Run `a\n  b` now.\n";
        let fenced = "Text[^x]\n\n[^x]: ~~~\n    code\n    ~~~\n\n    Run `a\n      b` now.\n";
        cases.inline_reflow(flavor, &[(lazy, lazy), (fenced, fenced)]);
    }
    cases.run();
}

#[test]
fn semantic_reflow_keeps_nonbreaking_spaces_in_dedented_footnote_lines() {
    let mut cases = ReflowCases::default();
    for flavor in ["pandoc", "quarto", "mkdocs"] {
        for prefix in [
            "Text[^x]\n\n[^x]: Hello.\n  ",
            "Text[^x]\n\n[^x]: ~~~\n    code\n    ~~~\n\n    ",
        ] {
            let input = format!("{prefix}First\n\u{a0}second.\n");
            let expected = format!("{prefix}First \u{a0}second.\n");
            cases.inline_reflow(flavor, &[(&input, &expected)]);
        }
    }
    cases.run();
}

#[test]
fn semantic_reflow_separates_tabbed_list_definitions_from_prose() {
    let mut cases = ReflowCases::default();
    let source = "- Intro.\n\n  [x]: /a\t\n  Third. Fourth.\n\n[x]\n";
    let expected = source.replace("Third. Fourth.", "Third.\n  Fourth.");
    for flavor in ["pandoc", "quarto"] {
        cases.inline_reflow(flavor, &[(source, &expected)]);
    }
    cases.run();
}

#[test]
fn all_reflow_modes_keep_tab_breaks_and_format_independent_prose() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("doc.md");
    let protected = "One. Two. See\t\nnext.\n\n";
    for flavor in ["pandoc", "quarto", "mkdocs"] {
        for mode in [
            "default",
            "normalize",
            "sentence-per-line",
            "sentence-pack",
            "semantic-line-breaks",
        ] {
            fs::write(
                dir.path().join(".rumdl.toml"),
                format!("[global]\nflavor = \"{flavor}\"\n\n[MD013]\nreflow = true\nline-length = 12\nreflow-mode = \"{mode}\"\n"),
            ).unwrap();
            let rest = match mode {
                "sentence-per-line" | "semantic-line-breaks" => "Three.\nFour.\nFive.\n",
                _ => "Three. Four.\nFive.\n",
            };
            fs::write(&path, format!("{protected}Three. Four. Five.\n")).unwrap();
            for _ in 0..2 {
                let output = run("fmt", dir.path());
                assert!(output.status.success(), "{flavor} {mode}: {output:?}");
                assert_eq!(
                    fs::read_to_string(&path).unwrap(),
                    format!("{protected}{rest}"),
                    "{flavor} {mode}"
                );
            }
            if mode == "default" {
                let output = run("check", dir.path());
                let warnings = String::from_utf8(output.stdout).unwrap();
                assert_eq!(output.status.code(), Some(1), "{flavor}: {warnings}");
                assert!(warnings.contains("[MD013] Line length"), "{flavor}: {warnings}");
            }
        }
    }
}

#[test]
fn semantic_reflow_preserves_only_the_paragraph_with_a_tab_break() {
    let mut cases = ReflowCases::default();
    for flavor in ["pandoc", "quarto", "mkdocs"] {
        for prefix in ["- ", "Text[^a]\n\n[^a]: "] {
            for body in [
                "First\t\t\n    second.\n\n    One. Two. Three.\n",
                "One. Two. Three.\n\n    First\t\t\n    second.\n",
                "One. Two. Three.\n\n    First\t\t\n    second.\n\n    One. Two. Three.\n",
            ] {
                let input = format!("{prefix}{body}");
                let expected = input.replace("One. Two. Three.", "One.\n    Two.\n    Three.");
                cases.inline_reflow(
                    flavor,
                    &[
                        (&input, &expected),
                        (&input.replace('\n', "\r\n"), &expected.replace('\n', "\r\n")),
                    ],
                );
            }
        }
    }
    cases.run();
}

#[test]
fn semantic_reflow_keeps_a_separate_footnote_marker_around_tabbed_paragraphs() {
    let mut cases = ReflowCases::default();
    for flavor in ["pandoc", "quarto", "mkdocs"] {
        for body in [
            "One. Two.\n\n    First\t\n    second.",
            "First\t\n    second.\n\n    One. Two.",
        ] {
            for eol in ["\n", "\r\n"] {
                let input = format!("Text[^a]\n\n[^a]:\n\n    {body}\n");
                let expected = input.replace("One. Two.", "One.\n    Two.");
                cases.inline_reflow(flavor, &[(&input.replace('\n', eol), &expected.replace('\n', eol))]);
            }
        }
    }
    cases.run();
}

#[test]
fn semantic_reflow_distinguishes_verbatim_tabs_from_prose_in_containers() {
    let mut cases = ReflowCases::default();
    for flavor in ["pandoc", "quarto", "mkdocs"] {
        for marker in ["- Intro.", "Text[^x]\n\n[^x]: Intro."] {
            for fence in ["~~~", "```"] {
                let code = format!("{marker}\n\n    {fence}\n    code\t\n    {fence}\n");
                let input = format!("{code}    One. Two.\n");
                let expected = format!("{code}    One.\n    Two.\n");
                let protected = format!("{code}    One. Two.\t\n    next.\n");
                cases.inline_reflow(flavor, &[(&input, &expected), (&protected, &protected)]);
            }
        }
    }
    cases.run();
}

#[test]
fn semantic_reflow_uses_footnote_paragraphs_beside_indented_code() {
    let mut cases = ReflowCases::default();
    for flavor in ["pandoc", "quarto", "mkdocs"] {
        let intro = "Text[^x]\n\n[^x]: Intro.\n\n";
        let code = format!("{intro}        code\t\n    One. Two.\n");
        let expected = format!("{intro}        code\t\n    One.\n    Two.\n");
        let prose = format!("{intro}    code\t\n    One. Two.\n");
        let mixed = format!("{intro}        code\t\n    One. Two.\t\n    next.\n\n    Three. Four.\n");
        let formatted = mixed.replace("Three. Four.", "Three.\n    Four.");
        cases.inline_reflow(flavor, &[(&code, &expected), (&prose, &prose), (&mixed, &formatted)]);
    }
    cases.run();
}

#[test]
fn semantic_reflow_keeps_prose_inside_footnotes_starting_with_a_fence() {
    let mut cases = ReflowCases::default();
    for flavor in ["pandoc", "quarto", "mkdocs"] {
        for fence in ["~~~", "```"] {
            for (info, suffix) in [("", "\t"), ("rust", "")] {
                let input =
                    format!("Text[^x]\n\n[^x]: {fence}{info}\n    code{suffix}\n    {fence}\n\n    Three. Four.\n");
                let expected = input.replace("Three. Four.", "Three.\n    Four.");
                cases.inline_reflow(flavor, &[(&input, &expected)]);
            }
        }
    }
    cases.run();
}

#[test]
fn semantic_reflow_preserves_structure_after_a_footnote_fence() {
    let mut cases = ReflowCases::default();
    let code = "Text[^x]\n\n[^x]: ~~~rust\n\t\tcode\n    ~~~\n\n";
    for flavor in ["pandoc", "quarto", "mkdocs"] {
        let input = format!("{code}    Three. Four.\n");
        let expected = format!("{code}    Three.\n    Four.\n");
        let heading = format!("{code}    More. Text.\n    ====\n");
        cases.inline_reflow(flavor, &[(&input, &expected), (&heading, &heading)]);
    }
    for flavor in ["pandoc", "quarto"] {
        let div = format!("{code}    ::: warning\n    danger\n    :::\n");
        let input = format!("{code}    ::: warning\n    Three. Four.\n    :::\n");
        let expected = format!("{code}    ::: warning\n    Three.\n    Four.\n    :::\n");
        let list = format!("{code}    - Item\n\n      Details.\n");
        let heading = format!("{code}    Some prose.\n\n    # Header\n");
        let literal = "Text[^x]\n\n[^x]: ~~~\n\tcode\n\t~~~\n";
        cases.inline_reflow(
            flavor,
            &[
                (&div, &div),
                (&input, &expected),
                (&list, &list),
                (&heading, &heading),
                (literal, literal),
            ],
        );
    }
    cases.run();
}

#[test]
fn semantic_reflow_protects_only_tabbed_prose_in_a_list_admonition() {
    let mut cases = ReflowCases::default();
    let header = "- Intro. Hi.\n\n    !!! note\n";
    for gap in ["", "\n"] {
        for body in ["One. Two. See\t\n        next.", "~~~\n        code\t\n        ~~~"] {
            let input = format!("{header}{gap}        {body}\n\n        Three. Four.\n");
            let expected =
                format!("- Intro.\n    Hi.\n\n    !!! note\n\n        {body}\n\n        Three.\n        Four.\n");
            cases.inline_reflow("mkdocs", &[(&input, &expected)]);
        }
    }
    cases.run();
}

#[test]
fn semantic_reflow_keeps_independent_paragraphs_with_cjk_join() {
    let mut cases = ReflowCases::default();
    for flavor in ["pandoc", "quarto", "mkdocs"] {
        cases.reflow_with(
            flavor,
            &[(
                "- 中文\t\t\n    测试。\n\n    One. Two. Three.\n",
                "- 中文\t\t\n    测试。\n\n    One.\n    Two.\n    Three.\n",
            )],
            &["MD013.cjk-soft-break=\"join\""],
        );
    }
    cases.run();
}

/// A leading reference ends the note, so Pandoc reads the indented blocks
/// below it as code. Only a reference in the note's own content keeps them
/// in the note, where they still wrap.
#[test]
fn reflow_keeps_code_below_a_pandoc_note_that_a_reference_ended() {
    let mut cases = ReflowCases::default();
    let code = "iota eta iota gamma nu gamma alpha beta beta epsilon";
    for flavor in ["pandoc", "quarto"] {
        for mode in ["default", "normalize", "semantic-line-breaks"] {
            let options = [&format!("MD013.reflow-mode=\"{mode}\""), "MD013.line-length=30"];
            let config = format!("[global]\nflavor = \"{flavor}\"\n\n[MD013]\nreflow = true\n");
            let examples = [
                format!("[^1]: alpha gamma\n[^2] eta xi\n\n    {code}\n\n    {code}\n"),
                format!("> [^1]: alpha gamma\n> [^2] eta xi\n>\n>     {code}\n"),
                format!("- a\n\n  [^1]: alpha gamma\n  [^2] eta xi\n\n      {code}\n"),
                format!("[^1]: alpha gamma\n [^2] eta xi\n[^3]: nu iota\n\n    {code}\n"),
            ]
            .map(|input| (input.clone(), input));
            run_examples(&config, &options.map(str::to_owned), &examples, ["fmt"]);
            for first in ["[^2] eta xi nu", "alpha [^2] eta"] {
                let input = format!("[^1]: {first}\n\n    iota eta iota gamma nu gamma alpha beta beta\n");
                let output = format!("[^1]: {first}\n\n    iota eta iota gamma nu\n    gamma alpha beta beta\n");
                cases.reflow_with(flavor, &[(&input, &output)], &options);
            }
        }
    }
    cases.run();
}

/// A list can start on the note's marker line or, outside Pandoc, right below
/// text. A later paragraph of its item keeps the indentation that holds it there.
#[test]
fn reflow_keeps_item_paragraphs_in_a_note_whose_list_has_no_blank_line_above() {
    let text = "eta omicron iota kappa iota omicron beta kappa";
    for flavor in ["standard", "gfm", "pandoc", "quarto"] {
        for mode in ["default", "normalize"] {
            let options = [
                format!("MD013.reflow-mode=\"{mode}\""),
                "MD013.line-length=30".to_owned(),
            ];
            let config = format!("[global]\nflavor = \"{flavor}\"\n\n[MD013]\nreflow = true\n");
            let mut examples = Vec::new();
            for input in [
                format!("[^1]: - alpha gamma\n    - beta\n\n      {text}\n"),
                format!("[^1]: 10. alpha gamma\n    - beta\n\n      {text}\n"),
                format!("[^1]: - alpha gamma\n\n       {text}\n"),
                format!("[^1]: - - alpha gamma\n\n       {text}\n"),
                format!("[^1]: alpha\n\n    - - gamma\n\n      {text}\n"),
                format!("[^1]: - alpha gamma\n\n       - theta\n\n       {text}\n"),
                format!("[^1]: alpha\n\n    - gamma\n\n      - theta\n\n      {text}\n"),
            ] {
                examples.push((input.clone(), input));
            }
            // In Pandoc and Quarto a list cannot start immediately below the note text.
            let below_text = format!("[^1]: alpha\n    - beta\n\n      {text}\n");
            let expected = if matches!(flavor, "pandoc" | "quarto") {
                "[^1]: alpha\n    - beta\n\n    eta omicron iota kappa\n    iota omicron beta kappa\n".to_owned()
            } else {
                below_text.clone()
            };
            examples.push((below_text, expected));
            // An item on the marker line owns text from its own column on, so
            // this paragraph belongs to the note and wraps.
            examples.push((
                format!("[^1]: - alpha\n\n      {text}\n"),
                "[^1]: - alpha\n\n    eta omicron iota kappa\n    iota omicron beta kappa\n".to_owned(),
            ));
            // The first item still wraps, whatever follows it.
            examples.push((
                "[^1]: - alpha gamma beta omicron iota\n    - beta\n\n      eta `a\n      b` nu\n".to_owned(),
                "[^1]: - alpha gamma beta\n    omicron iota\n    - beta\n\n      eta `a\n      b` nu\n".to_owned(),
            ));
            run_examples(&config, &options, &examples, ["fmt"]);
        }
    }
}

/// A code span can carry a deeply indented paragraph on into a line that is
/// itself no more than the note's text. Both lines stay as written.
#[test]
fn reflow_keeps_a_code_span_leaving_deeply_indented_text_in_a_note() {
    for flavor in ["standard", "gfm", "mkdocs"] {
        let input = "[^1]: - alpha\n\n        epsilon delta beta `a\n        b` epsilon beta kappa gamma epsilon\n";
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("doc.md");
        fs::write(
            dir.path().join(".rumdl.toml"),
            format!("[global]\nflavor = \"{flavor}\"\n\n[MD013]\nreflow = true\nreflow-mode = \"normalize\"\n"),
        )
        .unwrap();
        fs::write(&path, input).unwrap();
        run_with("fmt", dir.path(), &["MD013.line-length=24"]);
        assert_eq!(fs::read_to_string(&path).unwrap(), input, "{flavor}");
    }
}

/// Python-Markdown reads a heading without a space after the number sign.
#[test]
fn reflow_keeps_an_mkdocs_heading_on_the_note_marker_line() {
    for input in [
        "[^1]: #tag alpha beta gamma delta epsilon zeta\n",
        "[^1]: > - #tag alpha beta gamma delta epsilon zeta\n",
    ] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("doc.md");
        fs::write(
            dir.path().join(".rumdl.toml"),
            "[global]\nflavor = \"mkdocs\"\n\n[MD013]\nreflow = true\nreflow-mode = \"normalize\"\n",
        )
        .unwrap();
        fs::write(&path, input).unwrap();
        run_with("fmt", dir.path(), &["MD013.line-length=24"]);
        assert_eq!(fs::read_to_string(&path).unwrap(), input);
    }
}

/// A bullet in an earlier note closes with that note. The list item around
/// both still decides how far the later note's text has to be indented.
#[test]
fn reflow_keeps_text_in_a_list_item_note_below_a_note_with_a_bullet() {
    let text = "eta omicron iota kappa iota omicron beta kappa";
    for flavor in ["standard", "gfm", "pandoc", "quarto", "mkdocs"] {
        let pad = if flavor == "mkdocs" { "    " } else { "  " };
        for mode in ["default", "normalize", "semantic-line-breaks"] {
            let earlier = format!("r[^1] [^3]\n\n- a\n\n{pad}[^1]: eta kappa\n\n{pad}    - alpha gamma\n\n{pad}[^3]:");
            let mut inputs = vec![format!("{earlier} iota kappa\n\n{pad}    {text}\n")];
            if matches!(flavor, "pandoc" | "quarto") {
                inputs.push(format!("{earlier} iota kappa kappa eta [^1] mu nu\n"));
            }
            for input in inputs {
                let dir = tempfile::tempdir().unwrap();
                let path = dir.path().join("doc.md");
                fs::write(
                    dir.path().join(".rumdl.toml"),
                    format!("[global]\nflavor = \"{flavor}\"\n\n[MD013]\nreflow = true\n"),
                )
                .unwrap();
                fs::write(&path, &input).unwrap();
                run_with(
                    "fmt",
                    dir.path(),
                    &[&format!("MD013.reflow-mode=\"{mode}\""), "MD013.line-length=26"],
                );
                assert_eq!(fs::read_to_string(&path).unwrap(), input, "{flavor} {mode}");
            }
        }
    }
}

/// Pandoc ends a note at a line that starts with a note reference and is
/// indented less than the note's content. Wrapping must not create such
/// a line, and joining must not remove one.
#[test]
fn reflow_keeps_pandoc_note_text_on_its_side_of_a_leading_reference() {
    let mut cases = ReflowCases::default();
    let tail = "\nText[^1] more[^n].\n\n[^n]: Other.\n";
    for flavor in ["pandoc", "quarto"] {
        for mode in ["default", "normalize", "semantic-line-breaks"] {
            let mode = format!("MD013.reflow-mode=\"{mode}\"");
            let mut examples = Vec::new();
            for body in [
                "[^1]: omega phi lambda\n delta omicron kappa [^n] and more words follow here.\n",
                "[^1]: omega phi lambda\ndelta omicron kappa [^n] and more words follow here.\n",
                "[^1]: omega phi lambda\n delta omicron alpha kappa\n [^n] and more words follow here.\n",
                "  [^1]: omega phi lambda\n  delta omicron kappa [^n] and more words follow here.\n",
                "-   [^1]: omega phi lambda\n    delta omicron kappa [^n] and more words follow here.\n",
                "- item\n\n  [^1]: omega phi lambda\n  delta omicron kappa [^n] and more words follow here.\n",
                "> - item\n>\n>   [^1]: omega phi lambda\n>   delta omicron kappa [^n] and more words follow here.\n",
                "> [^1]: omega phi lambda\n> delta omicron kappa [^n] and more words follow here.\n",
                "- [^1]: omega phi lambda\n  delta omicron kappa [^n] and more words follow here.\n",
            ] {
                for ending in ["\n", "\r\n"] {
                    let input = format!("{body}{tail}").replace('\n', ending);
                    examples.push((body, input));
                }
            }
            let dir = tempfile::tempdir().unwrap();
            fs::write(
                dir.path().join(".rumdl.toml"),
                format!("[global]\nflavor = \"{flavor}\"\n\n[MD013]\nreflow = true\nline-length = 24\n"),
            )
            .unwrap();
            let files = write_inputs(dir.path(), examples.iter().map(|(_, input)| input));
            let fmt = configured_command("fmt", dir.path(), &[&mode])
                .args(&files)
                .output()
                .unwrap();
            assert!(fmt.status.success(), "{flavor} {mode}: {fmt:?}");
            for (i, (body, input)) in examples.iter().enumerate() {
                let output = fs::read_to_string(dir.path().join(&files[i]))
                    .unwrap()
                    .replace("\r\n", "\n");
                let text = output.split("\nText[^1]").next().unwrap();
                let exposed = |text: &str| {
                    text.lines()
                        .find_map(|line| line.trim_start_matches(['>', ' ']).strip_prefix("[^n]"))
                        .is_some()
                };
                assert_eq!(exposed(text), exposed(body), "{flavor} {mode}: {input:?}\n{output}");
            }
        }
        // Text indented four columns stays in the note wherever it wraps, and
        // a lazy line still wraps when its reference stays inside a line.
        cases.reflow_with(
            flavor,
            &[
                (
                    "[^1]: omega phi lambda\n    delta omicron kappa and [^n] more words follow.\n",
                    "[^1]: omega phi lambda\n    delta omicron kappa\n    and [^n] more words\n    follow.\n",
                ),
                (
                    "[^1]: omega phi lambda\n delta kappa [^n] and more words follow here.\n",
                    "[^1]: omega phi lambda\n delta kappa [^n] and\n more words follow here.\n",
                ),
                (
                    "-   [^1]: omega phi\n        delta omicron kappa and [^n] more words.\n",
                    "- [^1]: omega phi delta\n  omicron kappa and [^n]\n  more words.\n",
                ),
                (
                    "[^1]: Alpha beta.\n\n    Plain text lambda delta omicron kappa [^n] and more.\n",
                    "[^1]: Alpha beta.\n\n    Plain text lambda\n    delta omicron kappa\n    [^n] and more.\n",
                ),
            ],
            &["MD013.reflow-mode=\"normalize\"", "MD013.line-length=24"],
        );
    }
    cases.run();
}
