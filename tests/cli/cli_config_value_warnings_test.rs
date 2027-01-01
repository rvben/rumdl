//! A config file value that rumdl cannot use is dropped, and the run goes on as
//! if the setting were absent. These tests check that the run says so.

use std::fs;
use std::process::{Command, Output};
use tempfile::tempdir;

/// Runs rumdl on `doc.md` beside the given config file. `RUST_LOG` is removed, so
/// only what every user sees counts.
fn run(command: &str, extra: &[&str], config_name: &str, config: &str, doc: &str) -> (Output, String) {
    let dir = tempdir().unwrap();
    fs::write(dir.path().join(config_name), config).unwrap();
    fs::write(dir.path().join("doc.md"), doc).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
        .current_dir(dir.path())
        .env_remove("RUST_LOG")
        .args([command, "--no-cache"])
        .args(extra)
        .arg("doc.md")
        .output()
        .unwrap();
    let doc = fs::read_to_string(dir.path().join("doc.md")).unwrap();
    (output, doc)
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// `(rumdl.toml, pyproject.toml, text that names the problem)`
const UNUSABLE: &[(&str, &str, &[&str])] = &[
    (
        "[global]\nflavor = \"mkdoks\"\n",
        "[tool.rumdl.global]\nflavor = \"mkdoks\"\n",
        &["'flavor'", "'mkdoks'", "Valid values: standard, mkdocs"],
    ),
    (
        "[global.flavor]\nname = \"mkdocs\"\n",
        "[tool.rumdl.global.flavor]\nname = \"mkdocs\"\n",
        &["'flavor'", "found table"],
    ),
    (
        "line-length = \"bogus\"\n",
        "[tool.rumdl]\nline-length = \"bogus\"\n",
        &["Expected integer", "'line-length'", "found string"],
    ),
    (
        "[global]\ndisable = \"MD013\"\n",
        "[tool.rumdl]\ndisable = \"MD013\"\n",
        &["Expected array", "'disable'", "found string"],
    ),
    (
        "[per-file-flavor]\n\"*.md\" = \"mkdoks\"\n",
        "[tool.rumdl.per-file-flavor]\n\"*.md\" = \"mkdoks\"\n",
        &["Invalid flavor 'mkdoks'", "'*.md'", "Valid values: standard, mkdocs"],
    ),
    (
        "[per-file-flavor]\n\"*.md\" = 3\n",
        "[tool.rumdl.per-file-flavor]\n\"*.md\" = 3\n",
        &["Expected string", "per-file-flavor", "'*.md'", "found integer"],
    ),
    (
        "[per-file-ignores]\n\"*.md\" = \"MD013\"\n",
        "[tool.rumdl.per-file-ignores]\n\"*.md\" = \"MD013\"\n",
        &["Expected array", "per-file-ignores", "'*.md'", "found string"],
    ),
    (
        "[per-file-ignores]\n\"[oops\" = [\"MD013\"]\n",
        "[tool.rumdl.per-file-ignores]\n\"[oops\" = [\"MD013\"]\n",
        &["Invalid glob pattern in per-file-ignores", "[oops"],
    ),
    (
        "[per-file-flavor]\n\"[oops\" = \"mkdocs\"\n",
        "[tool.rumdl.per-file-flavor]\n\"[oops\" = \"mkdocs\"\n",
        &["Invalid glob pattern in per-file-flavor", "[oops"],
    ),
    (
        "[MD013]\nseverity = \"fatal\"\n",
        "[tool.rumdl.MD013]\nseverity = \"fatal\"\n",
        &["Invalid severity 'fatal'", "MD013", "error, warning, info"],
    ),
    (
        "[MD013]\nseverity = 3\n",
        "[tool.rumdl.MD013]\nseverity = 3\n",
        &["Expected string for severity", "MD013", "found integer"],
    ),
    (
        "MD013 = 3\n",
        "[tool.rumdl]\nMD013 = 3\n",
        &["Expected", "table", "MD013"],
    ),
    (
        "[rules]\nMD013 = 3\n",
        "[tool.rumdl.rules]\nMD013 = 3\n",
        &["Expected table for rule 'MD013'", "rules] section", "found integer"],
    ),
    (
        "global = 3\n",
        "[tool.rumdl]\nglobal = 3\n",
        &["Expected a [", "global] section", "found integer"],
    ),
    (
        "per-file-ignores = 3\n",
        "[tool.rumdl]\nper-file-ignores = 3\n",
        &["Expected a [", "per-file-ignores] section", "found integer"],
    ),
    (
        "per-file-flavor = 3\n",
        "[tool.rumdl]\nper_file_flavor = 3\n",
        &["Expected a [", "] section", "found integer"],
    ),
    (
        "rules = 3\n",
        "[tool.rumdl]\nrules = 3\n",
        &["Expected a [", "rules] section", "found integer"],
    ),
    (
        "disable = [\"MD013\", 3]\n",
        "[tool.rumdl]\ndisable = [\"MD013\", 3]\n",
        &["Expected only strings", "'disable'", "found integer"],
    ),
    (
        "[per-file-ignores]\n\"*.md\" = [\"MD013\", 3]\n",
        "[tool.rumdl.per-file-ignores]\n\"*.md\" = [\"MD013\", 3]\n",
        &["Expected", "per-file-ignores pattern '*.md'", "integer"],
    ),
    (
        "[per-file-ignores]\n\"a.md,b.md\" = [\"MD013\"]\n",
        "[tool.rumdl.per-file-ignores]\n\"a.md,b.md\" = [\"MD013\"]\n",
        &["Pattern \"a.md,b.md\"", "contains a comma but no braces"],
    ),
];

/// An inline table is a section in `pyproject.toml` and is not read in `.rumdl.toml`.
#[test]
fn an_inline_table_section_is_reported_where_it_is_not_read() {
    for section in [
        "global",
        "per-file-ignores",
        "per-file-flavor",
        "code-block-tools",
        "rules",
    ] {
        let line = format!("{section} = {{}}\n");
        let (output, _) = run("check", &[], ".rumdl.toml", &line, "# Title\n");
        assert_eq!(
            stderr(&output).trim(),
            format!("[config warning] Expected a [{section}] section in .rumdl.toml, found inline table")
        );

        let pyproject = format!("[tool.rumdl]\n{line}");
        let (output, _) = run("check", &[], "pyproject.toml", &pyproject, "# Title\n");
        assert_eq!(stderr(&output), "", "{section}");
    }
}

/// `line-length` names the global setting and is an alias of MD013. As a table it is
/// the rule section, so the global setting has nothing to complain about.
#[test]
fn a_rule_section_that_shares_its_name_with_a_global_key_reports_nothing() {
    let doc = format!("# Title\n\n{}\n", "word ".repeat(18).trim_end());
    for (name, config) in [
        (".rumdl.toml", "[line-length]\nline-length = 100\n"),
        ("pyproject.toml", "[tool.rumdl.line-length]\nline-length = 100\n"),
    ] {
        let (output, _) = run("check", &["--deny-config-warnings"], name, config, &doc);
        assert_eq!(stderr(&output), "", "{name}");
        assert!(
            output.status.success(),
            "{name}: the section sets the limit of 100: {}",
            String::from_utf8_lossy(&output.stdout)
        );
    }
}

#[test]
fn an_unusable_value_is_reported_once_and_by_name() {
    for (rumdl_toml, pyproject, expected) in UNUSABLE {
        for (name, config) in [(".rumdl.toml", rumdl_toml), ("pyproject.toml", pyproject)] {
            let (output, _) = run("check", &[], name, config, "# Title\n");
            let stderr = stderr(&output);
            let warnings: Vec<&str> = stderr.lines().filter(|l| l.contains("[config warning]")).collect();
            assert_eq!(warnings.len(), 1, "{name}: {config}\n{stderr}");
            assert_eq!(stderr.trim().lines().count(), 1, "{name}: {config}\n{stderr}");
            for text in expected.iter().chain([&name]) {
                assert!(warnings[0].contains(text), "{name} should say {text:?}: {stderr}");
            }
            assert!(
                output.status.success(),
                "a warning leaves the exit code alone: {stderr}"
            );
        }
    }
}

/// `enabled` holds true or false. Any other type leaves the rule as it was.
#[test]
fn a_rule_switch_that_is_no_boolean_is_reported() {
    for (name, config) in [
        (".rumdl.toml", "[MD013]\nenabled = \"false\"\n"),
        ("pyproject.toml", "[tool.rumdl.MD013]\nenabled = \"false\"\n"),
    ] {
        let (output, _) = run("check", &[], name, config, "# Title\n");
        assert_eq!(
            stderr(&output).trim(),
            "[config warning] Type mismatch for MD013.enabled: expected boolean, got string"
        );
    }
}

#[test]
fn an_unusable_value_counts_for_deny_config_warnings_and_hides_under_silent() {
    let config = "[global]\nflavor = \"mkdoks\"\n";
    let (denied, _) = run("check", &["--deny-config-warnings"], ".rumdl.toml", config, "# Title\n");
    assert!(!denied.status.success(), "{}", stderr(&denied));

    let (silent, _) = run("check", &["--silent"], ".rumdl.toml", config, "# Title\n");
    assert_eq!(stderr(&silent), "");
}

#[test]
fn a_usable_config_reports_nothing() {
    let config = "[global]\nflavor = \"mkdocs\"\nline-length = 90\n\n[per-file-flavor]\n\"a.md\" = \"MkDocs\"\n\
                  \"b.md\" = \"\"\n\"c.md\" = \"NONE\"\n\n[per-file-ignores]\n\"d.md\" = [\"MD013\"]\n\n\
                  [MD013]\nseverity = \"Info\"\n\n[MD035]\nstyle = \"*****\"\n";
    let (output, _) = run("check", &["--deny-config-warnings"], ".rumdl.toml", config, "# Title\n");
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(stderr(&output), "");
}

#[test]
fn a_number_outside_the_range_of_an_md073_option_is_reported() {
    for (option, expected) in [
        (
            "required-over-lines = -1",
            "Invalid required-over-lines for MD073: -1 (expected 0 or more)",
        ),
        ("indent = -1", "Invalid indent for MD073: -1 (expected 1 to 8)"),
        ("indent = 0", "Invalid indent for MD073: 0 (expected 1 to 8)"),
        ("indent = 9", "Invalid indent for MD073: 9 (expected 1 to 8)"),
        ("min-level = 0", "Invalid min-level for MD073: 0 (expected 1 to 6)"),
        ("max-level = 9", "Invalid max-level for MD073: 9 (expected 1 to 6)"),
    ] {
        for (name, section) in [(".rumdl.toml", "MD073"), ("pyproject.toml", "tool.rumdl.MD073")] {
            let config = format!("[{section}]\nenabled = true\n{option}\n");
            let (output, _) = run("check", &[], name, &config, "# Title\n");
            assert_eq!(stderr(&output).trim(), format!("[config warning] {expected}"), "{name}");
        }
    }
}

#[test]
fn numbers_at_the_ends_of_the_md073_ranges_report_nothing() {
    for config in [
        "[MD073]\nrequired-over-lines = 0\nindent = 1\nmin-level = 1\nmax-level = 6\n",
        "[MD073]\nrequired-over-lines = 100\nindent = 8\nmin-level = 6\nmax-level = 6\n",
    ] {
        let (output, _) = run("check", &["--deny-config-warnings"], ".rumdl.toml", config, "# Title\n");
        assert!(output.status.success(), "{}", stderr(&output));
        assert_eq!(stderr(&output), "");
    }
}

/// The project only points at the file that `extends` names, so its text is not shown.
#[test]
fn an_unusable_number_from_an_extends_file_is_withheld() {
    let dir = tempdir().unwrap();
    fs::write(dir.path().join(".rumdl.toml"), "extends = \"base.toml\"\n").unwrap();
    fs::write(dir.path().join("base.toml"), "[MD073]\nrequired-over-lines = -1\n").unwrap();
    fs::write(dir.path().join("doc.md"), "# Title\n").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
        .current_dir(dir.path())
        .env_remove("RUST_LOG")
        .args(["check", "--no-cache", "doc.md"])
        .output()
        .unwrap();
    let stderr = stderr(&output);
    assert_eq!(stderr.matches("[config warning]").count(), 1, "{stderr}");
    assert!(
        stderr.contains("MD073") && stderr.contains("required-over-lines"),
        "{stderr}"
    );
    assert!(!stderr.contains("-1"), "{stderr}");
}

/// `fmt` writes the MD035 style into the document, so text that is no divider must
/// never get that far.
#[test]
fn md035_writes_only_a_divider_into_the_document() {
    let doc = "# Title\n\nOne\n\n---\n\nTwo\n\n---\n\nThree\n";
    for style in ["bogus", "dash", "--", "---- ------"] {
        let (output, after) = run(
            "fmt",
            &[],
            ".rumdl.toml",
            &format!("[MD035]\nstyle = \"{style}\"\n"),
            doc,
        );
        let stderr = stderr(&output);
        assert_eq!(after, doc, "{style}");
        assert!(
            stderr.contains("Invalid configuration for rule MD035") && stderr.contains(style),
            "{stderr}"
        );
    }

    let (output, after) = run("fmt", &[], ".rumdl.toml", "[MD035]\nstyle = \"*****\"\n", doc);
    assert_eq!(after, doc.replace("---", "*****"));
    assert_eq!(stderr(&output), "");
}

/// A problem inside a rule's section, `(config, extra arguments, text that names it)`.
/// The rule itself finds it, and it is reported like any other config problem.
const RULE_PROBLEMS: &[(&str, &[&str], &str)] = &[
    (
        "[MD035]\nstyle = \"dash\"\n",
        &[],
        "Invalid configuration for rule MD035",
    ),
    (
        "[MD003]\nstyle = \"bogus\"\n",
        &[],
        "Invalid configuration for rule MD003",
    ),
    (
        "flavor = \"mkdocs\"\n[MD007]\nindent = 2\n",
        &[],
        "MD007: MkDocs flavor requires indent >= 4",
    ),
    (
        "[MD007]\nindent = 2\n",
        &["--flavor", "mkdocs"],
        "MD007: MkDocs flavor requires indent >= 4",
    ),
    (
        "[per-file-flavor]\n\"docs/**\" = \"mkdocs\"\n[MD007]\nindent = 2\n",
        &[],
        "MD007: MkDocs flavor requires indent >= 4",
    ),
    (
        "flavor = \"mkdocs\"\n[MD007]\nstyle = \"text-aligned\"\n",
        &[],
        "MD007: MkDocs flavor requires style=\"fixed\"",
    ),
    (
        "[MD007]\nindent = 3\nstyle = \"text-aligned\"\n",
        &[],
        "MD007: 'indent' has no effect when 'style = \"text-aligned\"'",
    ),
    (
        "[MD036]\nheading-level = 9\n",
        &[],
        "Using the default value of 'heading-level'.",
    ),
    (
        "[per-file-ignores]\n\"a.md,b.md\" = [\"MD013\"]\n",
        &[],
        "contains a comma but no braces",
    ),
];

#[test]
fn a_problem_in_a_rule_section_is_reported_once_counted_and_silenced() {
    for (config, extra, expected) in RULE_PROBLEMS {
        let check = |more: &[&str]| run("check", &[*extra, more].concat(), ".rumdl.toml", config, "# Title\n").0;

        let shown = check(&[]);
        assert!(shown.status.success(), "{config}\n{}", stderr(&shown));
        let text = stderr(&shown);
        assert_eq!(text.matches(expected).count(), 1, "{config}\n{text}");
        assert!(text.lines().all(|line| line.starts_with("[config warning]")), "{text}");

        let denied = check(&["--deny-config-warnings"]);
        assert_eq!(denied.status.code(), Some(2), "{config}\n{}", stderr(&denied));

        let silent = check(&["--silent"]);
        assert!(silent.status.success(), "{config}");
        assert_eq!(stderr(&silent), "", "{config}");
    }
}

/// The report of a pattern that is no regular expression.
fn pattern_problem(option: &str, rule: &str, pattern: &str) -> String {
    let error = regex::Regex::new(pattern).unwrap_err();
    format!("[config warning] Invalid {option} for {rule}: {error}. The pattern is ignored.\n")
}

/// `(rule, option, the option as it is written, its patterns that are none)`
const PATTERN_PROBLEMS: &[(&str, &str, &str, &[&str])] = &[
    ("MD001", "front-matter-title-pattern", "'[a'", &["[a"]),
    ("MD025", "front-matter-title", "'[a'", &["[a"]),
    ("MD041", "front-matter-title", "'[a'", &["[a"]),
    ("MD041", "front-matter-title-pattern", "'[a'", &["[a"]),
    ("MD051", "ignored-pattern", "'[a'", &["[a"]),
    ("MD057", "ignore-patterns", "['[a', '^b', '(c']", &["[a", "(c"]),
];

#[test]
fn a_pattern_that_is_no_regular_expression_is_reported_once_counted_and_silenced() {
    for (rule, option, written, patterns) in PATTERN_PROBLEMS {
        let config = format!("[{rule}]\n{option} = {written}\n");
        let check = |extra: &[&str]| run("check", extra, ".rumdl.toml", &config, "# Title\n").0;

        let shown = check(&[]);
        assert!(shown.status.success(), "{config}\n{}", stderr(&shown));
        let expected: String = patterns
            .iter()
            .map(|pattern| pattern_problem(option, rule, pattern))
            .collect();
        assert_eq!(stderr(&shown), expected, "{config}");

        let denied = check(&["--deny-config-warnings"]);
        assert_eq!(denied.status.code(), Some(2), "{config}\n{}", stderr(&denied));

        let silent = check(&["--silent"]);
        assert!(silent.status.success(), "{config}");
        assert_eq!(stderr(&silent), "", "{config}");
    }
}

/// A pattern is quoted when the project wrote it, whatever an extended config sets
/// beside it, and an extended one never is, however its option is spelled.
#[test]
fn a_pattern_is_quoted_unless_it_comes_from_an_extended_config() {
    let withheld = |option: &str, rule: &str| {
        format!("[config warning] Invalid {option} for {rule}: <withheld>. The pattern is ignored.\n")
    };
    for (base, own, expected) in [
        (
            "[MD057]\nhtml-comments = true\n",
            "[MD057]\nignore-patterns = ['[own']\n",
            pattern_problem("ignore-patterns", "MD057", "[own"),
        ),
        (
            "[MD041]\nfront-matter-title = '[hunter2secret'\n",
            "[MD041]\nfront-matter-title-pattern = '[own'\n",
            withheld("front-matter-title", "MD041") + &pattern_problem("front-matter-title-pattern", "MD041", "[own"),
        ),
        (
            "[MD025]\nfront-matter-title-pattern = '[hunter2secret'\n",
            "[MD025]\nlevel = 1\n",
            withheld("front-matter-title", "MD025"),
        ),
        (
            "[MD001]\nfront_matter_title_pattern = '[hunter2secret'\n",
            "",
            withheld("front-matter-title-pattern", "MD001"),
        ),
    ] {
        let dir = tempdir().unwrap();
        fs::write(dir.path().join("base.toml"), base).unwrap();
        fs::write(
            dir.path().join(".rumdl.toml"),
            format!("extends = \"base.toml\"\n{own}"),
        )
        .unwrap();
        fs::write(dir.path().join("doc.md"), "# Title\n").unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
            .current_dir(dir.path())
            .env_remove("RUST_LOG")
            .args(["check", "--no-cache", "doc.md"])
            .output()
            .unwrap();
        assert_eq!(stderr(&output), expected, "{base}{own}");
    }
}

/// MD036 reads its options one by one, so a bad one leaves the others in effect,
/// and the report says so.
#[test]
fn md036_reports_the_option_it_cannot_use_and_applies_the_others() {
    let doc = "# Title\n\n**Not a heading**\n\nText.\n";
    let config = "[MD036]\nfix = true\nheading-level = 9\npunctuation = 5\n";
    let (output, after) = run("fmt", &[], ".rumdl.toml", config, doc);
    assert_eq!(after, doc.replace("**Not a heading**", "## Not a heading"));
    let text = stderr(&output);
    for option in ["heading-level", "punctuation"] {
        let expected = format!("Using the default value of '{option}'.");
        assert_eq!(text.matches(&expected).count(), 1, "{text}");
    }
    assert!(
        !text.contains("'fix'") && !text.contains("Using default values"),
        "{text}"
    );
}

/// The indent can come from `.editorconfig`, which is read per file. It then is as
/// much of a problem as one from the rumdl config, for the files MD007 runs on.
#[test]
fn an_indent_from_editorconfig_is_checked_as_well() {
    let mkdocs = "flavor = \"mkdocs\"\neditorconfig = true\n";
    let aligned = "editorconfig = true\n[MD007]\nstyle = \"text-aligned\"\n";
    let ignored = "[per-file-ignores]\n\"**/*.md\" = [\"MD007\"]\n";
    let rows = [
        (mkdocs.to_string(), 2, Some("MkDocs flavor requires indent >= 4")),
        (mkdocs.to_string(), 4, None),
        (aligned.to_string(), 4, Some("'indent' has no effect")),
        (aligned.replace("true", "false"), 4, None),
        (format!("disable = [\"MD007\"]\n{mkdocs}"), 2, None),
        (format!("{mkdocs}{ignored}"), 2, None),
    ];
    for (config, indent, expected) in &rows {
        let dir = tempdir().unwrap();
        fs::write(dir.path().join(".rumdl.toml"), config).unwrap();
        fs::write(
            dir.path().join(".editorconfig"),
            format!("root = true\n[*]\nindent_size = {indent}\n"),
        )
        .unwrap();
        for file in ["a.md", "b.md"] {
            fs::write(dir.path().join(file), "# Title\n").unwrap();
        }
        for input in [&["."][..], &["--stdin-filename", "a.md", "-"]] {
            let check = |extra: &[&str]| {
                Command::new(env!("CARGO_BIN_EXE_rumdl"))
                    .current_dir(dir.path())
                    .env_remove("RUST_LOG")
                    .stdin(fs::File::open(dir.path().join("a.md")).unwrap())
                    .args(["check", "--no-cache"])
                    .args(extra)
                    .args(input)
                    .output()
                    .unwrap()
            };
            let text = stderr(&check(&[]));
            let lines = text.lines().filter(|line| line.starts_with("[config warning]")).count();
            assert_eq!(lines, usize::from(expected.is_some()), "{config}{input:?}\n{text}");
            if let Some(expected) = expected {
                assert!(text.contains(expected) && text.contains(".editorconfig"), "{text}");
            }
            let silent = check(&["--silent"]);
            assert_eq!(stderr(&silent), "", "{config}{input:?}");
            let code = if expected.is_some() { 2 } else { 0 };
            let denied = check(&["--deny-config-warnings"]);
            assert_eq!(denied.status.code(), Some(code), "{config}{input:?}");
        }
    }
}

/// A project can lint some of its files as MkDocs. An indent only those cannot use is
/// a problem when one of them is linted, whichever other file is.
#[test]
fn an_indent_from_editorconfig_is_checked_with_the_flavor_of_the_file() {
    for config in [
        "editorconfig = true\n[per-file-flavor]\n\"guide.md\" = \"mkdocs\"\n",
        "editorconfig = true\nflavor = \"mkdocs\"\n[per-file-flavor]\n\"notes.md\" = \"standard\"\n",
    ] {
        let dir = tempdir().unwrap();
        fs::write(dir.path().join(".rumdl.toml"), config).unwrap();
        fs::write(dir.path().join(".editorconfig"), "root = true\n[*]\nindent_size = 2\n").unwrap();
        for file in ["guide.md", "notes.md"] {
            fs::write(dir.path().join(file), "# Title\n").unwrap();
        }
        for (input, expected) in [
            (&["guide.md"][..], 1),
            (&["notes.md"], 0),
            (&["."], 1),
            (&["--stdin-filename", "guide.md", "-"], 1),
            (&["--stdin-filename", "notes.md", "-"], 0),
        ] {
            let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
                .current_dir(dir.path())
                .env_remove("RUST_LOG")
                .stdin(fs::File::open(dir.path().join("notes.md")).unwrap())
                .args(["check", "--no-cache", "--deny-config-warnings"])
                .args(input)
                .output()
                .unwrap();
            let text = stderr(&output);
            assert_eq!(
                text.matches("MkDocs flavor requires indent >= 4").count(),
                expected,
                "{config}{input:?}\n{text}"
            );
            let code = if expected == 0 { 0 } else { 2 };
            assert_eq!(output.status.code(), Some(code), "{config}{input:?}\n{text}");
        }
    }
}

/// A pattern in the config is relative to the project. It applies to the same files
/// however the command line names them, and from whichever directory.
#[test]
fn an_indent_from_editorconfig_is_checked_alike_however_a_file_is_named() {
    let flavor = "editorconfig = true\n[per-file-flavor]\n\"docs/guide/*.md\" = \"mkdocs\"\n";
    let ignores = "editorconfig = true\nflavor = \"mkdocs\"\n[per-file-ignores]\n\"docs/notes/*.md\" = [\"MD007\"]\n";
    for config in [flavor, ignores] {
        let dir = tempdir().unwrap();
        fs::write(dir.path().join(".rumdl.toml"), config).unwrap();
        fs::write(dir.path().join(".editorconfig"), "root = true\n[*]\nindent_size = 2\n").unwrap();
        for (folder, expected) in [("guide", 1), ("notes", 0)] {
            let pages = dir.path().join("docs").join(folder);
            fs::create_dir_all(&pages).unwrap();
            fs::write(pages.join("page.md"), "# Title\n").unwrap();
            for (cwd, input) in [
                (dir.path(), &[&format!("docs/{folder}/page.md")[..]][..]),
                (dir.path(), &[&format!("docs/../docs/{folder}/page.md")]),
                (dir.path(), &[&format!("docs/{folder}")]),
                (&dir.path().join("docs"), &[folder]),
                (&pages, &["page.md"]),
                (&pages, &["./page.md"]),
                (&pages, &["."]),
                (&pages, &["--stdin-filename", "page.md", "-"]),
            ] {
                let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
                    .current_dir(cwd)
                    .env_remove("RUST_LOG")
                    .stdin(fs::File::open(pages.join("page.md")).unwrap())
                    .args(["check", "--no-cache", "--deny-config-warnings"])
                    .args(input)
                    .output()
                    .unwrap();
                let text = stderr(&output);
                let case = format!("{config}{input:?} in {}\n{text}", cwd.display());
                let warnings = text.matches("MkDocs flavor requires indent >= 4").count();
                assert_eq!(warnings, expected, "{case}");
                assert_eq!(output.status.code(), Some(if expected == 0 { 0 } else { 2 }), "{case}");
            }
        }
    }
}

/// MkDocs builds a page that a symlink in the docs directory leads to, wherever the
/// file lies. It is linted as MkDocs under that name, so its indent is checked so too.
#[cfg(unix)]
#[test]
fn an_indent_from_editorconfig_is_checked_for_a_page_behind_a_symlink() {
    let dir = tempdir().unwrap();
    let site = dir.path().join("site");
    fs::create_dir_all(site.join("docs")).unwrap();
    fs::write(site.join("mkdocs.yml"), "site_name: x\n").unwrap();
    fs::write(
        dir.path().join(".rumdl.toml"),
        "editorconfig = true\n[per-file-flavor]\n\"other.md\" = \"mkdocs\"\n",
    )
    .unwrap();
    fs::write(dir.path().join(".editorconfig"), "root = true\n[*]\nindent_size = 2\n").unwrap();
    fs::write(dir.path().join("page.md"), "# Title\n").unwrap();
    std::os::unix::fs::symlink("../../page.md", site.join("docs/page.md")).unwrap();
    for (input, expected) in [
        (&["docs/page.md"][..], 1),
        (&["docs/page.md", "../page.md"], 1),
        (&["../page.md", "docs/page.md"], 1),
        (&["--stdin-filename", "docs/page.md", "-"], 1),
        (&["../page.md"], 0),
        (&["--stdin-filename", "../page.md", "-"], 0),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
            .current_dir(&site)
            .env_remove("RUST_LOG")
            .stdin(fs::File::open(dir.path().join("page.md")).unwrap())
            .args(["check", "--no-cache", "--deny-config-warnings"])
            .args(input)
            .output()
            .unwrap();
        let text = stderr(&output);
        let warnings = text.matches("MkDocs flavor requires indent >= 4").count();
        assert_eq!(warnings, expected, "{input:?}\n{text}");
        let code = if expected == 0 { 0 } else { 2 };
        assert_eq!(output.status.code(), Some(code), "{input:?}\n{text}");
    }
}

/// A project that says nothing about MkDocs is not told how its indent differs from
/// it, also when rumdl recognizes the site by itself.
#[test]
fn an_indent_from_editorconfig_is_no_problem_for_a_site_that_rumdl_recognizes() {
    for (flavor, expected) in [("", 0), ("flavor = \"mkdocs\"\n", 1)] {
        let dir = tempdir().unwrap();
        fs::write(dir.path().join(".rumdl.toml"), format!("editorconfig = true\n{flavor}")).unwrap();
        fs::write(dir.path().join(".editorconfig"), "root = true\n[*]\nindent_size = 2\n").unwrap();
        fs::write(dir.path().join("mkdocs.yml"), "site_name: x\n").unwrap();
        fs::create_dir(dir.path().join("docs")).unwrap();
        fs::write(dir.path().join("docs/index.md"), "# Title\n").unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
            .current_dir(dir.path())
            .env_remove("RUST_LOG")
            .args(["check", "--no-cache", "docs"])
            .output()
            .unwrap();
        let text = stderr(&output);
        assert!(output.status.success(), "{text}");
        assert_eq!(
            text.matches("MkDocs flavor requires indent >= 4").count(),
            expected,
            "{flavor}: {text}"
        );
    }
}

/// What the rumdl config itself gets wrong is reported as that, and `.editorconfig`
/// only answers for what it adds.
#[test]
fn editorconfig_is_not_blamed_for_a_problem_of_the_rumdl_config() {
    let dir = tempdir().unwrap();
    let config = "flavor = \"mkdocs\"\neditorconfig = true\n[MD007]\nstyle = \"text-aligned\"\n";
    fs::write(dir.path().join(".rumdl.toml"), config).unwrap();
    fs::write(dir.path().join(".editorconfig"), "root = true\n[*]\nindent_size = 4\n").unwrap();
    fs::write(dir.path().join("a.md"), "# Title\n").unwrap();
    for input in [&["a.md"][..], &["--stdin-filename", "a.md", "-"]] {
        let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
            .current_dir(dir.path())
            .env_remove("RUST_LOG")
            .stdin(fs::File::open(dir.path().join("a.md")).unwrap())
            .args(["check", "--no-cache"])
            .args(input)
            .output()
            .unwrap();
        let text = stderr(&output);
        let (from_editorconfig, own): (Vec<&str>, Vec<&str>) = text
            .lines()
            .filter(|line| line.starts_with("[config warning]"))
            .partition(|line| line.contains(".editorconfig"));
        assert_eq!((from_editorconfig.len(), own.len()), (1, 1), "{input:?}\n{text}");
        assert!(from_editorconfig[0].contains("'indent' has no effect"), "{text}");
        assert!(own[0].contains("MkDocs flavor requires style=\"fixed\""), "{text}");
    }
}

/// Without the flavor the option is fine, so the flag alone decides.
#[test]
fn md007_indent_is_only_a_problem_under_mkdocs() {
    let config = "[MD007]\nindent = 2\n";
    let (output, _) = run("check", &["--deny-config-warnings"], ".rumdl.toml", config, "# Title\n");
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(stderr(&output), "");
}

#[test]
fn a_nested_config_with_a_bad_rule_section_is_reported() {
    let dir = tempdir().unwrap();
    fs::create_dir(dir.path().join("sub")).unwrap();
    fs::write(dir.path().join(".rumdl.toml"), "[MD003]\nstyle = \"atx\"\n").unwrap();
    fs::write(dir.path().join("sub/.rumdl.toml"), "[MD035]\nstyle = \"dash\"\n").unwrap();
    fs::write(dir.path().join("sub/doc.md"), "# Title\n").unwrap();
    let check = |extra: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_rumdl"))
            .current_dir(dir.path())
            .env_remove("RUST_LOG")
            .args(["check", "--no-cache"])
            .args(extra)
            .arg(".")
            .output()
            .unwrap()
    };
    let shown = check(&[]);
    assert_eq!(
        stderr(&shown).matches("Invalid configuration for rule MD035").count(),
        1,
        "{}",
        stderr(&shown)
    );
    assert_eq!(stderr(&check(&["--silent"])), "");
    assert_eq!(check(&["--deny-config-warnings"]).status.code(), Some(2));

    // Whether this one is a problem depends on the flavor the run uses.
    fs::write(dir.path().join("sub/.rumdl.toml"), "[MD007]\nindent = 2\n").unwrap();
    assert_eq!(stderr(&check(&[])), "");
    let shown = check(&["--flavor", "mkdocs"]);
    assert_eq!(
        stderr(&shown).matches("MkDocs flavor requires indent >= 4").count(),
        1,
        "{}",
        stderr(&shown)
    );
}

/// A setting that has no value to print is an error, and the output says why.
#[test]
fn config_get_explains_a_section_that_cannot_be_read() {
    let dir = tempdir().unwrap();
    fs::write(
        dir.path().join(".rumdl.toml"),
        "[MD035]\nstyle = \"dash\"\n[MD013]\nreflow-mode = \"bogus\"\n",
    )
    .unwrap();
    for (key, problem, refusal) in [
        ("MD035.style", "rule MD035", "Cannot resolve settings for MD035"),
        ("MD060.max-width", "rule MD013", "Cannot resolve MD060.max-width"),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
            .current_dir(dir.path())
            .env_remove("RUST_LOG")
            .args(["config", "get", key])
            .output()
            .unwrap();
        let text = stderr(&output);
        assert_eq!(output.status.code(), Some(2), "{key}\n{text}");
        assert!(output.stdout.is_empty(), "{key}");
        let expected = format!("[config warning] Invalid configuration for {problem}");
        assert_eq!(text.matches(&expected).count(), 1, "{key}\n{text}");
        assert!(text.contains(refusal), "{key}\n{text}");
    }
}

#[test]
fn a_bad_value_in_an_inline_comment_is_reported_with_its_line() {
    for (options, expected) in [
        (
            r#""MD035": { "style": "dash" }"#,
            "Invalid configuration for rule MD035",
        ),
        (
            r#""MD051": { "ignored_pattern": "[a" }"#,
            "Invalid ignored-pattern for MD051: regex parse error",
        ),
    ] {
        let doc = format!("# Title\n\n<!-- rumdl-configure-file {{ {options} }} -->\n");
        let check = |extra: &[&str]| run("check", extra, ".rumdl.toml", "", &doc).0;

        let text = stderr(&check(&[]));
        assert_eq!(text.matches(expected).count(), 1, "{text}");
        assert!(text.starts_with("[inline config warning] doc.md:3:"), "{text}");

        assert_eq!(stderr(&check(&["--silent"])), "", "{options}");
        let denied = check(&["--deny-config-warnings"]);
        assert_eq!(denied.status.code(), Some(2), "{options}");
    }
}

/// An inline option is read together with the options the config sets for the rule,
/// and with the flavor of the document, wherever the document comes from.
#[test]
fn an_inline_option_is_checked_together_with_the_config() {
    let aligned = "[MD007]\nstyle = \"text-aligned\"\n";
    let page_is = |flavor: &str| format!("flavor = \"mkdocs\"\n[per-file-flavor]\n\"doc.md\" = \"{flavor}\"\n");
    let broken = "[MD007]\nindent = \"config-typo\"\n";
    let rows: [(String, &str, &[&str]); 11] = [
        (aligned.into(), r#""indent": 4"#, &["'indent' has no effect"]),
        (aligned.into(), r#""indent": 4, "style": "fixed""#, &[]),
        (
            "flavor = \"mkdocs\"\n".into(),
            r#""indent": 2"#,
            &["MkDocs flavor requires indent >= 4"],
        ),
        (page_is("standard"), r#""indent": 2"#, &[]),
        (
            "[per-file-flavor]\n\"other.md\" = \"mkdocs\"\n".into(),
            r#""indent": 2"#,
            &[],
        ),
        (
            page_is("mkdocs"),
            r#""indent": 2"#,
            &["MkDocs flavor requires indent >= 4"],
        ),
        // What the config gets wrong is not the comment's problem.
        (broken.into(), r#""style": "fixed""#, &[]),
        (broken.into(), r#""indent": 4"#, &[]),
        // The value of the config is the first one a section fails on.
        (broken.into(), r#""style": "comment-typo""#, &["comment-typo"]),
        (
            "flavor = \"mkdocs\"\n[MD007]\nstyle = \"config-typo\"\n".into(),
            r#""indent": 2"#,
            &["MkDocs flavor requires indent >= 4"],
        ),
        (
            format!("flavor = \"mkdocs\"\n{aligned}"),
            r#""indent": 2"#,
            &["'indent' has no effect", "MkDocs flavor requires indent >= 4"],
        ),
    ];
    for (config, options, expected) in &rows {
        let dir = tempdir().unwrap();
        let doc = format!("# Title\n\n<!-- rumdl-configure-file {{ \"MD007\": {{ {options} }} }} -->\n");
        fs::write(dir.path().join(".rumdl.toml"), config).unwrap();
        fs::write(dir.path().join("batch"), format!("doc.md\0{doc}\0")).unwrap();
        fs::write(dir.path().join("doc.md"), doc).unwrap();
        for (stdin, input) in [
            ("batch", &["doc.md"][..]),
            ("doc.md", &["--stdin-filename", "doc.md", "-"]),
            ("batch", &["--stdin-batch"]),
        ] {
            let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
                .current_dir(dir.path())
                .env_remove("RUST_LOG")
                .stdin(fs::File::open(dir.path().join(stdin)).unwrap())
                .args(["check", "--no-cache"])
                .args(input)
                .output()
                .unwrap();
            let text = stderr(&output);
            let told: Vec<_> = text
                .lines()
                .filter(|line| line.starts_with("[inline config warning] doc.md:3:"))
                .collect();
            assert_eq!(told.len(), expected.len(), "{config}{options} {input:?}\n{text}");
            for (line, expected) in told.iter().zip(*expected) {
                assert!(line.contains(expected), "{config}{options} {input:?}\n{text}");
            }
        }
    }
}

/// A rule in a comment takes `true`, `false` or options. Anything else sets
/// nothing, and neither does an option that is `null`.
#[test]
fn an_inline_value_that_sets_nothing_is_reported() {
    let long = format!("{}\n", "word ".repeat(30).trim_end());
    let check = |comments: &str| {
        let dir = tempdir().unwrap();
        fs::write(dir.path().join("doc.md"), format!("# Title\n\n{comments}\n\n{long}")).unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
            .current_dir(dir.path())
            .env_remove("RUST_LOG")
            .args(["check", "--no-cache", "doc.md"])
            .output()
            .unwrap();
        (stderr(&output), String::from_utf8_lossy(&output.stdout).into_owned())
    };
    let comment = |rules: &str| format!("<!-- rumdl-configure-file {{ {rules} }} -->");
    let expected = "Expected true, false or a table of options for rule";
    for (rules, message) in [
        (r#""MD013": 200"#, format!("{expected} MD013, found 200. ")),
        (r#""line-length": "off""#, format!("{expected} MD013, found \"off\". ")),
        (r#""MD013": null"#, format!("{expected} MD013, found null. ")),
        (r#""MD013": [200]"#, format!("{expected} MD013, found an array. ")),
        (
            r#""MD013": { "line-length": null }"#,
            "Ignoring null in option 'line-length' for rule MD013\n".to_string(),
        ),
        (
            r#""MD044": { "names": ["rumdl", null] }"#,
            "Ignoring null in option 'names' for rule MD044\n".to_string(),
        ),
        (
            r#""MD040": { "preferred-aliases": { "Rust": null } }"#,
            "Ignoring null in option 'preferred-aliases' for rule MD040\n".to_string(),
        ),
    ] {
        let (told, issues) = check(&comment(rules));
        assert_eq!(told.matches("[inline config warning]").count(), 1, "{rules}\n{told}");
        assert!(
            told.contains(&format!("[inline config warning] doc.md:3: {message}")),
            "{rules}\n{told}"
        );
        assert!(issues.contains("MD013"), "{rules}\n{issues}");
    }
    for rules in [r#""MD013": true"#, r#""MD013": { "line-length": 80 }"#] {
        let (told, _) = check(&comment(rules));
        assert!(!told.contains("[inline config warning]"), "{rules}\n{told}");
    }

    // A value that sets nothing leaves what an earlier comment set.
    let options = comment(r#""MD013": { "line-length": 200 }"#);
    let (_, issues) = check(&format!("{options}\n{}", comment(r#""MD013": 80"#)));
    assert!(!issues.contains("MD013"), "{issues}");
}

/// A later comment replaces the options of an earlier one, so the rule does not
/// run with the defaults that the message would speak of. A value that sets nothing
/// is reported all the same.
#[test]
fn an_inline_problem_counts_until_a_later_comment_replaces_it() {
    let bad = r#"<!-- rumdl-configure-file { "MD035": { "style": "dash" } } -->"#;
    let good = r#"<!-- rumdl-configure-file { "hr-style": { "style": "***" } } -->"#;
    let other = r#"<!-- rumdl-configure-file { "MD013": { "line-length": 90 } } -->"#;
    let fenced = format!("```html\n{good}\n```");
    let twice = |first: &str, second: &str| {
        format!(
            "<!-- rumdl-configure-file {{ \"MD035\": {{ \"style\": \"{first}\" }}, \"hr-style\": {{ \"style\": \"{second}\" }} }} -->\n"
        )
    };
    for (doc, expected) in [
        (twice("dash", "***"), 0),
        (twice("***", "dash"), 1),
        (twice("dash", "stars"), 1),
        (format!("{bad}\n\n{good}\n"), 0),
        (format!("{good}\n\n{bad}\n"), 1),
        (format!("{bad}\n\n{other}\n"), 1),
        (format!("{bad}\n\n{fenced}\n"), 1),
        (format!("{}\n\n{good}\n", bad.replace("\"dash\"", "null")), 1),
        (
            format!("{}\n\n{good}\n", bad.replace("{ \"style\": \"dash\" }", "\"dash\"")),
            1,
        ),
    ] {
        let dir = tempdir().unwrap();
        fs::write(dir.path().join("doc.md"), format!("# Title\n\n{doc}")).unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
            .current_dir(dir.path())
            .env_remove("RUST_LOG")
            .args(["check", "--no-cache", "doc.md"])
            .output()
            .unwrap();
        let text = stderr(&output);
        let told = text.matches("[inline config warning] doc.md:").count();
        assert_eq!(told, expected, "{doc}\n{text}");
    }
}

/// The document may be told about its own text, and not about that of a config
/// that is only pointed at.
#[test]
fn an_inline_problem_quotes_the_document_and_not_the_extended_config() {
    let dir = tempdir().unwrap();
    fs::create_dir(dir.path().join("shared")).unwrap();
    fs::write(dir.path().join(".rumdl.toml"), "extends = \"shared/base.toml\"\n").unwrap();
    let check = |extended: &str, options: &str| {
        fs::write(dir.path().join("shared/base.toml"), format!("[MD007]\n{extended}\n")).unwrap();
        let doc = format!("# Title\n\n<!-- rumdl-configure-file {{ \"MD007\": {{ {options} }} }} -->\n");
        fs::write(dir.path().join("doc.md"), doc).unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
            .current_dir(dir.path())
            .env_remove("RUST_LOG")
            .args(["check", "--no-cache", "doc.md"])
            .output()
            .unwrap();
        stderr(&output)
    };
    let aligned = "style = \"text-aligned\"";
    let unusable = format!("{aligned}\nindent = \"hunter2secret\"");
    for (extended, options, expected) in [
        (unusable.as_str(), r#""start_indent": "comment-typo""#, "comment-typo"),
        (&unusable, r#""indent": 3"#, "'indent' has no effect"),
        // Nothing is wrong with the extended config here.
        (aligned, r#""indent": "comment-typo""#, "comment-typo"),
    ] {
        let text = check(extended, options);
        assert!(!text.contains("hunter2secret"), "{text}");
        let told: Vec<_> = text.lines().filter(|line| line.contains("doc.md:3:")).collect();
        assert_eq!(told.len(), 1, "{extended} {options}\n{text}");
        assert!(told[0].contains(expected), "{extended} {options}\n{text}");
    }
}

#[test]
fn a_markdownlint_config_reports_what_it_cannot_use() {
    for (config, expected) in [
        (
            r#"{"MD003": {"style": "bogus"}}"#,
            "Invalid configuration for rule MD003",
        ),
        (
            r#"{"MD003": {"style": null}}"#,
            "Ignoring option 'style' for rule MD003 in .markdownlint.json",
        ),
        (
            r#"{"MD003": {"severity": "loud"}}"#,
            "Invalid severity 'loud' for rule MD003 in .markdownlint.json",
        ),
        (
            r#"{"MD003": "yes"}"#,
            "for rule MD003 in .markdownlint.json, found \"yes\"",
        ),
        (r#"{"MD003": null}"#, "found null. The rule is disabled"),
        (r#"{"default": 1}"#, "for 'default' in .markdownlint.json, found 1"),
        (
            r#"{"MD003": {"enabled": 0}}"#,
            "for option 'enabled' of rule MD003 in .markdownlint.json, found 0. The rule is disabled",
        ),
        (
            r#"{"MD054": {"style": "inline"}}"#,
            "Unknown option for rule MD054: style",
        ),
        (
            r#"{"no-trailing-space": false}"#,
            "Unknown rule in .markdownlint.json: no-trailing-space (did you mean: no-trailing-spaces?)",
        ),
        (
            r#"{"whitespace": 0}"#,
            "for tag 'whitespace' in .markdownlint.json, found 0",
        ),
        (
            r#"{"headings": {"style": "atx"}}"#,
            "Ignoring option 'style' for tag 'headings' in .markdownlint.json",
        ),
        (
            r#"{"extends": "./base.json"}"#,
            "Ignoring 'extends' in .markdownlint.json: rumdl does not apply the settings of './base.json'",
        ),
    ] {
        let check = |extra: &[&str]| run("check", extra, ".markdownlint.json", config, "# Title\n").0;
        let text = stderr(&check(&[]));
        assert_eq!(text.matches(expected).count(), 1, "{config}\n{text}");
        assert_eq!(text.lines().count(), 1, "{text}");
        assert_eq!(stderr(&check(&["--silent"])), "", "{config}");
        assert_eq!(check(&["--deny-config-warnings"]).status.code(), Some(2), "{config}");
    }
}

#[test]
fn a_usable_markdownlint_config_reports_nothing() {
    let config = r#"{
        "$schema": "https://example.com/schema.json", "extends": null, "default": true,
        "MD001": "error", "MD003": {"style": "atx", "severity": "warning"}, "MD009": false,
        "links": true, "Table": "warning", "html": {"allowed_elements": ["br"]},
        "MD013": {"line_length": 90, "heading_line_length": 60, "code_block_line_length": 100, "stern": false}
    }"#;
    let (output, _) = run(
        "check",
        &["--deny-config-warnings"],
        ".markdownlint.json",
        config,
        "# Title\n",
    );
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(stderr(&output), "");
}

/// The settings do in rumdl what they do in markdownlint.
#[test]
fn a_markdownlint_config_applies_severities_and_length_limits() {
    let doc = "# A heading that is quite long\n\nA paragraph that is just as long\n";
    let rows = [
        (
            r#"{"default": false, "MD013": {"line_length": 80, "heading_line_length": 20}}"#,
            1,
        ),
        (r#"{"default": false, "MD013": {"line_length": 80}}"#, 0),
    ];
    for (config, expected) in rows {
        let (output, _) = run("check", &[], ".markdownlint.json", config, doc);
        let found = String::from_utf8_lossy(&output.stdout).matches("[MD013]").count();
        assert_eq!(found, expected, "{config}");
    }

    for (severity, code) in [("error", 1), ("warning", 0)] {
        for setting in [format!("\"{severity}\""), format!("{{\"severity\": \"{severity}\"}}")] {
            let config = format!("{{\"default\": false, \"MD009\": {setting}}}");
            let (output, _) = run(
                "check",
                &["--fail-on", "error"],
                ".markdownlint.json",
                &config,
                "# Title\n\nText \n",
            );
            assert!(String::from_utf8_lossy(&output.stdout).contains("MD009"), "{config}");
            assert_eq!(output.status.code(), Some(code), "{config}");
        }
    }
}

/// markdownlint applies the entries from top to bottom, and a tag stands for each
/// of its rules.
#[test]
fn a_tag_in_a_markdownlint_config_sets_all_its_rules() {
    let doc = "# Title\n\n\nTrailing \n\nA\ttab\n\n<b>x</b>\n";
    for (config, expected) in [
        (
            r#"{"default": false, "whitespace": true}"#,
            &["MD009", "MD010", "MD012"][..],
        ),
        (
            r#"{"default": false, "WhiteSpace": true}"#,
            &["MD009", "MD010", "MD012"],
        ),
        (r#"{"whitespace": false}"#, &["MD033"]),
        (r#"{"whitespace": false, "MD010": true}"#, &["MD010", "MD033"]),
        (r#"{"MD010": true, "whitespace": false}"#, &["MD033"]),
        (
            r#"{"no-inline-html": true, "html": false, "code": false, "whitespace": false}"#,
            &[],
        ),
        (
            r#"{"default": false, "blank_lines": true, "whitespace": false, "hard_tab": "warning"}"#,
            &["MD010"],
        ),
    ] {
        let (output, _) = run("check", &[], ".markdownlint.json", config, doc);
        let text = String::from_utf8_lossy(&output.stdout);
        let mut found: Vec<&str> = text
            .split('[')
            .filter_map(|part| part.split(']').next())
            .filter(|name| name.starts_with("MD"))
            .collect();
        found.sort_unstable();
        found.dedup();
        assert_eq!(found, expected, "{config}\n{text}");
        assert_eq!(stderr(&output), "", "{config}");
    }
}

/// A file with only settings of markdownlint-cli2 itself names no rules.
#[test]
fn the_options_of_markdownlint_cli2_are_no_unknown_rules() {
    let config = r#"{
        "$schema": "https://example.com/schema.json", "customRules": [], "fix": true, "frontMatter": "x",
        "gitignore": true, "globs": ["*.md"], "ignores": [], "markdownItPlugins": [], "modulePaths": [],
        "noBanner": true, "noInlineConfig": false, "noProgress": true, "outputFormatters": [],
        "overrides": [], "showFound": true
    }"#;
    let (output, _) = run(
        "check",
        &["--deny-config-warnings"],
        ".markdownlint-cli2.jsonc",
        config,
        "# Title\n",
    );
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(stderr(&output), "");
}

#[test]
fn import_reports_what_it_leaves_out_and_keeps_severities() {
    let dir = tempdir().unwrap();
    let config = r#"{"MD001": "warning", "MD003": {"style": null}, "MD009": {"strict": true, "severity": "error"}}"#;
    fs::write(dir.path().join("in.json"), config).unwrap();
    let import = |format: &str| {
        let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
            .current_dir(dir.path())
            .env_remove("RUST_LOG")
            .args(["import", "--dry-run", "--format", format, "in.json"])
            .output()
            .unwrap();
        assert!(output.status.success());
        assert_eq!(
            stderr(&output).trim(),
            "[config warning] Ignoring option 'style' for rule MD003 in in.json: its value is or contains null"
        );
        String::from_utf8(output.stdout).unwrap()
    };
    let parsed: toml::Table = import("toml").parse().unwrap();
    assert_eq!(parsed["MD001"]["severity"].as_str(), Some("warning"));
    assert_eq!(parsed["MD009"]["severity"].as_str(), Some("error"));
    assert_eq!(parsed["MD009"]["strict"].as_bool(), Some(true));
    let parsed: serde_json::Value = serde_json::from_str(&import("json")).unwrap();
    assert_eq!(parsed["MD001"]["severity"], "warning");
    assert_eq!(parsed["MD009"]["severity"], "error");
}

/// `clean` empties the cache that `check` fills under the same config, and says
/// what in that config it could not use.
#[test]
fn clean_reports_a_config_value_it_cannot_use() {
    for (config, expected) in [
        ("cache-dir = 2026\n", "'cache-dir'"),
        ("[MD035]\nstyle = \"dash\"\n", "Invalid configuration for rule MD035"),
        ("cach-dir = \"other\"\n", "cach-dir"),
    ] {
        let dir = tempdir().unwrap();
        fs::write(dir.path().join(".rumdl.toml"), config).unwrap();
        fs::write(dir.path().join("doc.md"), "# Title\n").unwrap();
        let run = |args: &[&str]| {
            Command::new(env!("CARGO_BIN_EXE_rumdl"))
                .current_dir(dir.path())
                .env_remove("RUST_LOG")
                .env_remove("RUMDL_CACHE_DIR")
                .args(args)
                .output()
                .unwrap()
        };
        run(&["check", "."]);
        assert!(dir.path().join(".rumdl_cache").exists(), "{config}");
        let output = run(&["clean"]);
        let text = stderr(&output);
        assert!(output.status.success(), "{config}\n{text}");
        assert_eq!(text.matches("[config warning]").count(), 1, "{config}\n{text}");
        assert!(text.contains(expected), "{config}\n{text}");
        assert!(!dir.path().join(".rumdl_cache").exists(), "{config}");
    }
}

/// A value that `--config` replaces is not in use, and one that it sets is.
#[test]
fn clean_reads_the_config_together_with_the_inline_values() {
    for (style, inline, expected) in [
        ("dash", "---", 0),
        ("---", "dash", 1),
        ("dash", "consistent", 0),
        ("---", "***", 0),
    ] {
        let dir = tempdir().unwrap();
        fs::write(
            dir.path().join(".rumdl.toml"),
            format!("[MD035]\nstyle = \"{style}\"\n"),
        )
        .unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
            .current_dir(dir.path())
            .env_remove("RUST_LOG")
            .env_remove("RUMDL_CACHE_DIR")
            .args(["clean", "--config", &format!("MD035.style = \"{inline}\"")])
            .output()
            .unwrap();
        let text = stderr(&output);
        assert!(output.status.success(), "{style} {inline}\n{text}");
        assert_eq!(
            text.matches("Invalid configuration for rule MD035").count(),
            expected,
            "{style} {inline}\n{text}"
        );
    }
}

/// A language server and what it sends to the client.
struct Server {
    child: std::process::Child,
    stdin: std::process::ChildStdin,
    messages: std::sync::mpsc::Receiver<serde_json::Value>,
    /// The warnings in the client's log that [`Self::warnings`] has not returned.
    warnings: Vec<String>,
}

impl Server {
    /// Starts the server for the workspace folder `root`.
    fn start(root: &std::path::Path, options: serde_json::Value) -> Self {
        Self::start_for(&[root], options)
    }

    /// Starts the server in the first of `roots`, with all of them as workspace
    /// folders, and sends it `initialize` and `initialized`. `RUST_LOG` is removed,
    /// so only what every client receives counts.
    fn start_for(roots: &[&std::path::Path], options: serde_json::Value) -> Self {
        Self::start_with_args(roots, options, &[])
    }

    fn start_with_args(roots: &[&std::path::Path], options: serde_json::Value, args: &[&str]) -> Self {
        use std::io::{BufRead, BufReader, Read};
        use std::process::Stdio;

        let mut child = Command::new(env!("CARGO_BIN_EXE_rumdl"))
            .arg("server")
            .args(args)
            .current_dir(roots[0])
            .env_remove("RUST_LOG")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let mut output = BufReader::new(child.stdout.take().unwrap());
        let (sender, messages) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut length = 0;
            let mut header = String::new();
            while output.read_line(&mut header).is_ok_and(|read| read > 0) {
                if let Some(value) = header.trim().strip_prefix("Content-Length:") {
                    length = value.trim().parse().unwrap();
                } else if header.trim().is_empty() {
                    let mut body = vec![0; length];
                    if output.read_exact(&mut body).is_err()
                        || sender.send(serde_json::from_slice(&body).unwrap()).is_err()
                    {
                        break;
                    }
                }
                header.clear();
            }
        });
        let stdin = child.stdin.take().unwrap();
        let mut server = Self {
            child,
            stdin,
            messages,
            warnings: Vec::new(),
        };
        let folders: Vec<_> = roots
            .iter()
            .map(|root| serde_json::json!({"uri": url::Url::from_directory_path(root).unwrap(), "name": "folder"}))
            .collect();
        server.send(
            &serde_json::json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
                "capabilities": {}, "processId": null, "rootUri": folders[0]["uri"],
                "workspaceFolders": folders, "initializationOptions": options,
            }}),
        );
        // The server refuses every other message until it has answered `initialize`.
        server.receive_until(|message, _| message["id"] == 1);
        server.send(&serde_json::json!({"jsonrpc": "2.0", "method": "initialized", "params": {}}));
        server
    }

    fn send(&mut self, message: &serde_json::Value) {
        use std::io::Write;
        let body = message.to_string();
        write!(self.stdin, "Content-Length: {}\r\n\r\n{body}", body.len()).unwrap();
        self.stdin.flush().unwrap();
    }

    /// Opens `path` as a document and waits for its diagnostics.
    fn open(&mut self, path: &std::path::Path) {
        self.open_text(path, "# Title\n");
    }

    fn open_text(&mut self, path: &std::path::Path, text: &str) {
        self.open_uri(url::Url::from_file_path(path).unwrap(), text);
    }

    fn open_uri(&mut self, uri: url::Url, text: &str) {
        self.send(
            &serde_json::json!({"jsonrpc": "2.0", "method": "textDocument/didOpen", "params": {
                "textDocument": {"uri": uri, "languageId": "markdown", "version": 1, "text": text},
            }}),
        );
        self.receive_until(|message, _| {
            message["method"] == "textDocument/publishDiagnostics" && message["params"]["uri"] == uri.as_str()
        });
    }

    /// The warnings in the client's log since the last call. The server sends them
    /// apart from the diagnostics, so this waits for `expected` of them, and then
    /// a moment for any that should not come.
    fn warnings(&mut self, expected: usize) -> Vec<String> {
        if self.warnings.len() < expected {
            self.receive_until(|_, warnings| warnings.len() == expected);
        }
        while let Ok(message) = self.messages.recv_timeout(std::time::Duration::from_millis(300)) {
            self.keep_warning(&message);
        }
        std::mem::take(&mut self.warnings)
    }

    /// Receives messages up to the first one that `is_last` accepts, given the
    /// warnings so far, which has to come within a minute.
    fn receive_until(&mut self, is_last: impl Fn(&serde_json::Value, &[String]) -> bool) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        loop {
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            let Ok(message) = self.messages.recv_timeout(left) else {
                panic!("the message did not come after {:?}", self.warnings);
            };
            self.keep_warning(&message);
            if is_last(&message, &self.warnings) {
                return;
            }
        }
    }

    fn keep_warning(&mut self, message: &serde_json::Value) {
        const WARNING: i64 = 2;
        if message["method"] == "window/logMessage" && message["params"]["type"] == WARNING {
            self.warnings
                .push(message["params"]["message"].as_str().unwrap().to_string());
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

const TOOL_DOCUMENT: &str = "# Title\n\n```python\nbad\n```\n";

/// Each project records launches beside its own executable, independent of the server cwd.
fn tool_project(root: &std::path::Path, settings: &str, command: &str) -> std::path::PathBuf {
    fs::create_dir_all(root).unwrap();
    fs::write(root.join("doc.md"), TOOL_DOCUMENT).unwrap();
    fs::write(root.join("pyproject.toml"), "").unwrap();
    fs::write(
        root.join(".rumdl.toml"),
        format!(
            r#"
[code-block-tools]
enabled = true
{settings}
binary-preferences = {{ rumdl-policy-test = "only-project" }}
[code-block-tools.tools.test]
command = {command}
[code-block-tools.languages.python]
lint = ["test"]
"#
        ),
    )
    .unwrap();
    let tool = crate::native_tool::install(root, "finding");
    fs::write(tool.with_extension("record"), "").unwrap();
    tool.with_extension("calls")
}

#[test]
fn the_server_requires_startup_permission_for_external_tools() {
    let dir = tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let doc = root.join("doc.md");
    let calls = tool_project(&root, "allow-code-block-tools = true", r#"["rumdl-policy-test"]"#);
    let mut server = Server::start(&root, serde_json::json!({"allowCodeBlockTools": true}));
    server.open_text(&doc, TOOL_DOCUMENT);
    assert!(!calls.exists(), "opening a document ran an external tool");
    assert!(
        server
            .warnings(1)
            .iter()
            .any(|w| w.contains("--allow-code-block-tools"))
    );
    drop(server);

    let args = ["--allow-code-block-tools", root.to_str().unwrap()];
    let mut trusted = Server::start_with_args(&[&root], serde_json::Value::Null, &args);
    trusted.open_text(&root.join("missing.md"), TOOL_DOCUMENT);
    trusted.open_uri(url::Url::parse("untitled:Untitled-1").unwrap(), TOOL_DOCUMENT);
    assert!(!calls.exists(), "a buffer without a file ran the tool");
    trusted.open_text(&doc, TOOL_DOCUMENT);
    assert!(calls.exists(), "authorized tool did not run");
}

#[test]
fn the_server_limits_tools_to_explicit_folders_and_their_startup_settings() {
    let dir = tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    let first = base.join("project");
    let second = base.join("project-other");
    let nested = first.join("nested");
    let first_calls = tool_project(&first, "", r#"["rumdl-policy-test"]"#);
    let second_calls = tool_project(&second, "", r#"["rumdl-policy-test"]"#);
    let nested_calls = tool_project(&nested, "", r#"["rumdl-policy-test", "finding"]"#);
    let roots = [first.as_path(), second.as_path()];
    let args = [
        "--allow-code-block-tools",
        first.to_str().unwrap(),
        "--allow-code-block-tools",
        second.to_str().unwrap(),
        "--allow-code-block-tools",
        nested.to_str().unwrap(),
    ];
    let mut server = Server::start_with_args(&roots, serde_json::Value::Null, &args[..2]);
    server.open_text(&second.join("doc.md"), TOOL_DOCUMENT);
    server.open_text(&nested.join("doc.md"), TOOL_DOCUMENT);
    assert!(!second_calls.exists(), "an unapproved sibling ran the tool");
    assert!(!nested_calls.exists(), "a different nested command ran the tool");
    assert!(!first_calls.exists(), "a denied document ran the first folder's tool");
    server.open_text(&first.join("doc.md"), TOOL_DOCUMENT);
    assert!(first_calls.exists(), "first approved folder was skipped");
    drop(server);

    // Both other folders must run with their own explicit approvals.
    let mut server = Server::start_with_args(&roots, serde_json::Value::Null, &args);
    server.open_text(&second.join("doc.md"), TOOL_DOCUMENT);
    server.open_text(&nested.join("doc.md"), TOOL_DOCUMENT);
    assert!(second_calls.exists(), "second approved folder was skipped");
    assert!(nested_calls.exists(), "nested folder's own approval was skipped");
}

#[test]
fn the_server_accepts_inherited_settings_only_when_they_match() {
    let dir = tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let calls = tool_project(&root, "", r#"["rumdl-policy-test"]"#);
    // Both child configs use the executable installed at the repository root.
    fs::create_dir(root.join(".git")).unwrap();
    let inherited = root.join("inherited");
    let changed = root.join("changed");
    for folder in [&inherited, &changed] {
        fs::create_dir(folder).unwrap();
        fs::write(folder.join("doc.md"), TOOL_DOCUMENT).unwrap();
    }
    fs::write(inherited.join(".rumdl.toml"), r#"extends = "../.rumdl.toml""#).unwrap();
    let original = fs::read_to_string(root.join(".rumdl.toml")).unwrap();
    fs::write(
        root.join("other.toml"),
        original.replace("enabled = true", "enabled = true\ntimeout = 5000"),
    )
    .unwrap();
    fs::write(changed.join(".rumdl.toml"), r#"extends = "../other.toml""#).unwrap();
    let args = ["--allow-code-block-tools", root.to_str().unwrap()];
    let mut server = Server::start_with_args(&[&root], serde_json::Value::Null, &args);
    server.open_text(&changed.join("doc.md"), TOOL_DOCUMENT);
    assert!(!calls.exists(), "inherited timeout change must require approval");
    server.open_text(&inherited.join("doc.md"), TOOL_DOCUMENT);
    assert!(calls.exists(), "inheriting approved settings must preserve approval");
}

#[test]
fn the_server_uses_the_approved_folder_for_commands_and_probes() {
    let dir = tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    let root = base.join("approved");
    let fixture = crate::native_tool::install(&root, "quiet");
    let tool = root.join(format!("ruff{}", std::env::consts::EXE_SUFFIX));
    crate::native_tool::copy_executable(&fixture, &tool);
    fs::write(tool.with_extension("record-cwd"), "").unwrap();
    fs::write(tool.with_extension("version"), "ruff 0.11.2\n").unwrap();
    fs::write(tool.with_extension("mode"), "finding").unwrap();
    fs::write(
        root.join("uv.lock"),
        "version = 1\n[[package]]\nname = \"ruff\"\nversion = \"0.11.2\"\n",
    )
    .unwrap();
    fs::write(root.join("doc.md"), TOOL_DOCUMENT).unwrap();
    fs::write(
        root.join(".rumdl.toml"),
        r#"
[code-block-tools]
enabled = true
tool-version-definition = "uv.lock"
on-tool-version-mismatch = "fail-fast"
[code-block-tools.tools.test]
command = ["./ruff"]
[code-block-tools.languages.python]
lint = ["test"]
"#,
    )
    .unwrap();
    let args = ["--allow-code-block-tools", root.to_str().unwrap()];
    let mut server = Server::start_with_args(&[&base, &root], serde_json::Value::Null, &args);
    server.open_text(&root.join("doc.md"), TOOL_DOCUMENT);
    for marker in ["probe-cwd", "tool-cwd"] {
        let cwd = fs::read_to_string(tool.with_extension(marker)).unwrap_or_else(|e| panic!("{marker}: {e}"));
        assert_eq!(std::path::Path::new(&cwd).canonicalize().unwrap(), root);
    }
}

#[test]
fn the_server_rejects_missing_or_invalid_tool_folders() {
    let dir = tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let file = root.join("doc.md");
    fs::write(&file, TOOL_DOCUMENT).unwrap();
    for folder in [
        None,
        Some(std::path::PathBuf::from(".")),
        Some(root.join("missing")),
        Some(file),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
            .current_dir(&root)
            .args(["server", "--allow-code-block-tools"])
            .args(&folder)
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2), "{folder:?}: {output:?}");
        assert!(
            stderr(&output).contains("--allow-code-block-tools"),
            "{folder:?}: {output:?}"
        );
    }
}

/// The server resolves the config nearest to each document on its own, after the
/// workspace config, and tells the client what either one dropped, once.
#[test]
fn the_server_tells_what_it_drops_from_each_config() {
    let dir = tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    fs::write(root.join(".rumdl.toml"), "flavor = \"rootbogus\"\n").unwrap();
    for (folder, config) in [
        ("sub", "flavor = \"subbogus\"\n"),
        ("rule", "[MD035]\nstyle = \"dash\"\n"),
        ("pattern", "[MD051]\nignored-pattern = \"[\"\n"),
        ("broken", "[global\nbroken"),
    ] {
        fs::create_dir(root.join(folder)).unwrap();
        fs::write(root.join(folder).join(".rumdl.toml"), config).unwrap();
    }

    let mut server = Server::start(&root, serde_json::Value::Null);
    for page in [
        "a.md",
        "sub/a.md",
        "sub/b.md",
        "rule/a.md",
        "rule/b.md",
        "pattern/a.md",
        "pattern/b.md",
        "broken/a.md",
        "broken/b.md",
    ] {
        server.open(&root.join(page));
    }
    let warnings = server.warnings(5);
    for expected in [
        "rootbogus",
        "subbogus",
        "Invalid configuration for rule MD035",
        "Invalid ignored-pattern for MD051",
        "Failed to load rumdl config: Failed to parse config: broken",
    ] {
        let told = warnings.iter().filter(|text| text.contains(expected)).count();
        assert_eq!(told, 1, "{expected}: {warnings:#?}");
    }
    assert_eq!(warnings.len(), 5, "{warnings:#?}");
}

/// A config that lies outside the workspace is not found from the document: the
/// editor names it, or it lies above a workspace folder.
#[test]
fn the_server_tells_what_it_drops_from_a_config_outside_the_workspace() {
    let dir = tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let first = root.join("first");
    let second = root.join("outer/second");
    fs::create_dir(&first).unwrap();
    fs::create_dir_all(&second).unwrap();
    fs::write(root.join("outer/.rumdl.toml"), "flavor = \"outerbogus\"\n").unwrap();
    let named = root.join("named.toml");
    fs::write(&named, "flavor = \"namedbogus\"\n").unwrap();
    let broken = root.join("broken.toml");
    fs::write(&broken, "[global\n").unwrap();

    for (options, expected) in [
        (serde_json::json!({"configPath": named}), "namedbogus"),
        (serde_json::json!({"configPath": broken}), "Failed to load rumdl config"),
        (serde_json::Value::Null, "outerbogus"),
    ] {
        let mut server = Server::start_for(&[&first, &second], options);
        server.open(&first.join("a.md"));
        server.open(&second.join("a.md"));
        let warnings = server.warnings(1);
        assert_eq!(warnings.len(), 1, "{expected}: {warnings:#?}");
        assert!(warnings[0].contains(expected), "{expected}: {warnings:#?}");
    }
}

/// What is wrong with a config the server loads is told then, not once a document
/// is opened.
#[test]
fn the_server_tells_what_it_drops_before_a_document_is_opened() {
    let dir = tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    fs::write(root.join(".rumdl.toml"), "flavor = \"mkdoks\"\n").unwrap();
    fs::write(root.join("other.toml"), "flavor = \"other\"\n").unwrap();
    let mut server = Server::start(&root, serde_json::Value::Null);
    let warnings = server.warnings(1);
    assert_eq!(warnings.len(), 1, "{warnings:#?}");
    assert!(warnings[0].contains("mkdoks"), "{warnings:#?}");

    server.send(
        &serde_json::json!({"jsonrpc": "2.0", "method": "workspace/didChangeConfiguration", "params": {
            "settings": {"rumdl": {"configPath": root.join("other.toml")}},
        }}),
    );
    let warnings = server.warnings(1);
    assert_eq!(warnings.len(), 1, "{warnings:#?}");
    assert!(warnings[0].contains("'other'"), "{warnings:#?}");
}

/// Rule settings reach the server from the editor as well, at the start and on
/// every change.
#[test]
fn the_server_tells_what_it_drops_from_the_editor_settings() {
    let dir = tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let options = serde_json::json!({"settings": {"MD035": {"style": "dash"}}});
    let mut server = Server::start(&root, options);
    server.open(&root.join("a.md"));
    let warnings = server.warnings(1);
    assert_eq!(warnings.len(), 1, "{warnings:#?}");
    assert!(
        warnings[0].contains("Invalid configuration for rule MD035"),
        "{warnings:#?}"
    );

    server.send(
        &serde_json::json!({"jsonrpc": "2.0", "method": "workspace/didChangeConfiguration", "params": {
            "settings": {"rumdl": {"MD003": {"style": "bogus"}, "MD013": {"severity": "fatal"}}},
        }}),
    );
    server.open(&root.join("b.md"));
    let warnings = server.warnings(2);
    for expected in [
        "Invalid configuration for rule MD003",
        "Invalid severity \"fatal\" for rule MD013",
    ] {
        let told = warnings.iter().filter(|text| text.contains(expected)).count();
        assert_eq!(told, 1, "{expected}: {warnings:#?}");
    }
}

#[test]
fn the_server_tells_which_editor_setting_is_no_table_of_options() {
    let dir = tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    // `null` is how an editor sends a setting that is not set.
    let options = serde_json::json!({"settings": {
        "MD013": 100, "MD009": false, "MD003": null, "MD004": {"style": null, "severity": null},
    }});
    let mut server = Server::start(&root, options);
    server.open(&root.join("a.md"));
    let warnings = server.warnings(2);
    assert_eq!(warnings.len(), 2, "{warnings:#?}");
    for expected in [
        "rule MD009 in the editor settings, found false.",
        "rule MD013 in the editor settings, found 100.",
    ] {
        assert!(warnings.iter().any(|text| text.contains(expected)), "{warnings:#?}");
    }
}

/// A rule that does not exist is told wherever the editor's settings name it, before
/// a document is opened, and also by a server that reads no config file.
#[test]
fn the_server_tells_which_rules_in_the_editor_settings_it_does_not_know() {
    let dir = tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    for preference in ["editorFirst", "filesystemFirst", "editorOnly"] {
        // An alias names a rule, "all" in a list stands for every rule, and `null` is a
        // setting that is not set.
        let mut server = Server::start(
            &root,
            serde_json::json!({
                "configurationPreference": preference,
                "enableRules": ["MD013", "ul-indent", "all", "asdfqwer-1"],
                "disableRules": ["no-inline-html", "asdfqwer-2"],
                "settings": {
                    "enable": ["md007", "MD013", "asdfqwer-3"],
                    "disable": ["ALL", "no_bare_urls", "asdfqwer-4"],
                    "lineLength": 100,
                    "line-lenght": {"lineLength": 90},
                    "ul-style": {"style": "dash"},
                    "asdfqwer-5": {"style": "dash"},
                    "asdfqwer-6": false,
                    "asdfqwer-7": null,
                    "all": false,
                },
            }),
        );
        let expected = [
            "Unknown rule in 'enableRules' of the editor settings: asdfqwer-1",
            "Unknown rule in 'disableRules' of the editor settings: asdfqwer-2",
            "Unknown rule in 'enable' of the editor settings: asdfqwer-3",
            "Unknown rule in 'disable' of the editor settings: asdfqwer-4",
            "Unknown rule in the editor settings: all",
            "Unknown rule in the editor settings: asdfqwer-5",
            "Unknown rule in the editor settings: asdfqwer-6",
            "Unknown rule in the editor settings: line-lenght (did you mean: line-length?)",
        ];
        assert_eq!(server.warnings(expected.len()), expected, "{preference}");

        // Linting a document tells none of them again.
        server.open(&root.join("a.md"));
        assert_eq!(server.warnings(0), Vec::<String>::new(), "{preference}");
    }
}

/// Settings that arrive later are told about in the same words, each name once, in
/// every form in which an editor can send them.
#[test]
fn the_server_tells_which_rules_in_changed_editor_settings_it_does_not_know() {
    let dir = tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let mut server = Server::start(&root, serde_json::json!({}));
    let forms = [
        (
            serde_json::json!({"disable": ["asdfqwer-1"], "enable": ["MD013", "asdfqwer-2"], "asdfqwer-3": {}}),
            vec![
                "Unknown rule in 'enable' of the editor settings: asdfqwer-2",
                "Unknown rule in 'disable' of the editor settings: asdfqwer-1",
                "Unknown configuration key: asdfqwer-3",
            ],
        ),
        (
            serde_json::json!({"MD013": {"lineLength": 100}, "MDASDFQWER": {"style": "dash"}}),
            vec!["Unknown rule in the editor settings: MDASDFQWER"],
        ),
        // A value of the wrong type has a message of its own.
        (
            serde_json::json!({"disable": ["asdfqwer-4"], "enable": ["asdfqwer-5"], "lineLength": -1}),
            vec![
                "Unknown rule in 'enable' of the editor settings: asdfqwer-5",
                "Unknown rule in 'disable' of the editor settings: asdfqwer-4",
                "Invalid 'lineLength' value: expected non-negative whole number, got -1",
            ],
        ),
        (
            serde_json::json!({
                "enableRules": ["asdfqwer-6"], "disableRules": ["asdfqwer-7"], "settings": {"asdfqwer-8": {}},
            }),
            vec![
                "Unknown rule in 'enableRules' of the editor settings: asdfqwer-6",
                "Unknown rule in 'disableRules' of the editor settings: asdfqwer-7",
                "Unknown rule in the editor settings: asdfqwer-8",
            ],
        ),
        (
            serde_json::json!({"enableRules": null, "disableRules": ["MD013"], "settings": null}),
            vec![],
        ),
    ];
    let change = |settings: &serde_json::Value| {
        serde_json::json!({"jsonrpc": "2.0", "method": "workspace/didChangeConfiguration", "params": {
            "settings": {"rumdl": settings},
        }})
    };
    for (settings, expected) in forms {
        server.send(&change(&settings));
        // No document is open, whose diagnostics would bring the warnings along.
        assert_eq!(server.warnings(expected.len()), expected, "{settings}");
    }
    server.open(&root.join("a.md"));
    assert_eq!(server.warnings(0), [""; 0]);

    // Next to a name that is no rule, an alias still sets the options of its rule, also
    // the one that names an option as well. What is wrong with those is told when a
    // document is linted, which can be before the name is.
    server.send(&change(&serde_json::json!({
        "ul-style": {"style": "asdfqwer"}, "line-length": {"severity": "asdfqwer"}, "md9asdfqwer": {},
    })));
    let mut warnings = server.warnings(3);
    warnings.sort();
    assert_eq!(
        warnings,
        [
            "Invalid configuration for rule MD004: unknown variant `asdfqwer`, expected one of `asterisk`, \
             `plus`, `dash`, `consistent`, `sublist` in `style`. Using default values for rule MD004.",
            "Invalid severity \"asdfqwer\" for rule MD013. Valid values: error, warning, info",
            "Unknown rule in the editor settings: md9asdfqwer",
        ]
    );
}

/// A setting that cannot be used is told by its name, at the start as after a change,
/// also if nothing else in the message can be used.
#[test]
fn the_server_tells_which_editor_settings_it_cannot_use() {
    let dir = tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let cases = [
        (
            serde_json::json!({
                "enableLinting": "no",
                "disableRules": "MD018",
                "configurationPreference": "asdfqwer",
                "settings": {"lineLength": "wide", "enable": "MD013"},
                "disable": [18],
                "asdfqwer-1": true,
                "asdfqwer-2": null,
                "enableRules": ["asdfqwer-3"],
            }),
            vec![
                "Unknown rule in 'enableRules' of the editor settings: asdfqwer-3",
                "Invalid 'lineLength' value: expected non-negative whole number, got \"wide\"",
                "Invalid 'enable' value: expected array of strings, got \"MD013\"",
                "Invalid 'enableLinting' value: invalid type: string \"no\", expected a boolean",
                "Invalid 'disableRules' value: invalid type: string \"MD018\", expected a sequence",
                "Invalid 'configurationPreference' value: unknown variant `asdfqwer`, expected one of \
                 `editorFirst`, `filesystemFirst`, `editorOnly`",
                "Invalid 'disable' value: expected array of strings, got [18]",
                "Unknown configuration key: asdfqwer-1",
            ],
        ),
        (
            serde_json::json!({"settings": ["MD018"]}),
            vec!["Invalid 'settings' value: expected a table, got [\"MD018\"]"],
        ),
        (
            serde_json::json!({"lineLength": 80.5}),
            vec!["Invalid 'lineLength' value: expected non-negative whole number, got 80.5"],
        ),
        (
            serde_json::json!("MD018"),
            vec!["Expected a table of editor settings, got \"MD018\""],
        ),
        (serde_json::json!({}), vec![]),
        (serde_json::json!(null), vec![]),
    ];
    for (settings, expected) in cases {
        for settings in [settings.clone(), serde_json::json!({ "rumdl": settings })] {
            let mut server = Server::start(&root, settings.clone());
            assert_eq!(server.warnings(expected.len()), expected, "at the start: {settings}");

            let mut server = Server::start(&root, serde_json::Value::Null);
            server.send(
                &serde_json::json!({"jsonrpc": "2.0", "method": "workspace/didChangeConfiguration", "params": {
                    "settings": settings,
                }}),
            );
            assert_eq!(server.warnings(expected.len()), expected, "changed: {settings}");
        }
    }
}

/// `enabled` is no option of the rule itself, and has its message in the words of the
/// one for a config file.
#[test]
fn the_server_tells_which_enabled_it_cannot_use() {
    let dir = tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let cases = [
        (serde_json::json!({"enabled": "false"}), Some("string")),
        (serde_json::json!({"enabled": 0}), Some("integer")),
        (serde_json::json!({"enabled": {"a": 1}}), Some("table")),
        (serde_json::json!({"enabled": false}), None),
        (serde_json::json!({"enabled": null}), None),
    ];
    for (options, found) in cases {
        let expected: Vec<_> = found
            .map(|found| format!("Type mismatch for MD018.enabled: expected boolean, got {found}"))
            .into_iter()
            .collect();
        let mut server = Server::start(&root, serde_json::json!({"no-missing-space-atx": options}));
        server.open(&root.join("a.md"));
        assert_eq!(server.warnings(expected.len()), expected, "{options}");
    }
}

/// The user reads about the text in their own settings, and an unusable value that
/// the project's config took from another one does not stand in for it.
#[test]
fn the_server_quotes_the_editor_and_not_an_extended_config() {
    // An indent that is no number is a value of the wrong type as well.
    for (extended, expected) in [("style = \"hunter2secret\"", 2), ("indent = \"hunter2secret\"", 3)] {
        let dir = tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        fs::create_dir(root.join("shared")).unwrap();
        fs::write(root.join("shared/base.toml"), format!("[MD007]\n{extended}\n")).unwrap();
        fs::write(root.join(".rumdl.toml"), "extends = \"shared/base.toml\"\n").unwrap();
        // The setting names the rule by its alias.
        let mut server = Server::start(
            &root,
            serde_json::json!({"settings": {"ul-indent": {"style": "editor-typo"}}}),
        );
        server.open(&root.join("a.md"));
        let warnings = server.warnings(expected);
        assert_eq!(warnings.len(), expected, "{extended}: {warnings:#?}");
        let quoted = warnings.iter().filter(|text| text.contains("editor-typo")).count();
        assert_eq!(quoted, 1, "{extended}: {warnings:#?}");
        assert!(
            warnings.iter().all(|text| !text.contains("hunter2secret")),
            "{extended}: {warnings:#?}"
        );
    }
}

/// A setting that the config overrules is not in use, and a setting can name its
/// rule by an alias.
#[test]
fn the_server_checks_the_editor_settings_that_are_in_use() {
    let usable = "[MD035]\nstyle = \"---\"\n";
    let broken = "[MD035]\nstyle = \"file-typo\"\n";
    let own_severity = "[MD035]\nseverity = \"warning\"\n";
    let rows: [(&str, &str, &[&str]); 6] = [
        ("", "filesystemFirst", &["editor-typo"]),
        (own_severity, "filesystemFirst", &["editor-typo"]),
        (usable, "filesystemFirst", &[]),
        (broken, "filesystemFirst", &["file-typo"]),
        (usable, "editorFirst", &["editor-typo"]),
        (broken, "editorFirst", &["editor-typo", "file-typo"]),
    ];
    for (config, preference, expected) in rows {
        let dir = tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        fs::write(root.join(".rumdl.toml"), config).unwrap();
        let options = serde_json::json!({
            "configurationPreference": preference,
            "settings": {"hr-style": {"style": "editor-typo", "severity": "error"}},
        });
        let mut server = Server::start(&root, options);
        server.open(&root.join("a.md"));
        let warnings = server.warnings(expected.len());
        assert_eq!(warnings.len(), expected.len(), "{preference} {config}: {warnings:#?}");
        for typo in expected {
            assert!(
                warnings.iter().any(|text| text.contains(typo)),
                "{preference} {config}: {warnings:#?}"
            );
        }
    }
}

/// The editor's settings are read without the text of an extended config, and
/// still for the flavors that the project gives its files.
#[test]
fn the_server_checks_editor_settings_over_an_extended_config_for_every_flavor() {
    let dir = tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    fs::write(root.join("base.toml"), "[MD007]\nstart-indented = true\n").unwrap();
    fs::write(
        root.join(".rumdl.toml"),
        "extends = \"base.toml\"\n[per-file-flavor]\n\"docs/**\" = \"mkdocs\"\n",
    )
    .unwrap();
    let options = serde_json::json!({"settings": {
        "MD007": {"indent": 2},
        "ul-indent": {"indent": 4, "style": "text-aligned"},
    }});
    let mut server = Server::start(&root, options);
    server.open(&root.join("a.md"));
    let warnings = server.warnings(3);
    assert_eq!(warnings.len(), 3, "{warnings:#?}");
    for expected in [
        "'indent' has no effect",
        "MkDocs flavor requires indent >= 4",
        "MkDocs flavor requires style=\"fixed\"",
    ] {
        assert!(
            warnings.iter().any(|text| text.contains(expected)),
            "{expected}: {warnings:#?}"
        );
    }
}

/// Whether an indent is a problem depends on the flavor, which is the project's
/// unless the file has its own.
#[test]
fn the_server_checks_an_indent_with_the_flavor_of_the_file() {
    let editor = serde_json::json!({"settings": {"MD007": {"indent": 2}}});
    let nothing = serde_json::Value::Null;
    for (config, indent_size, options, expected) in [
        ("flavor = \"mkdocs\"\n", 4, &editor, 1),
        ("flavor = \"mkdocs\"\neditorconfig = true\n", 2, &nothing, 1),
        ("flavor = \"mkdocs\"\neditorconfig = true\n", 4, &nothing, 0),
        (
            "editorconfig = true\n[per-file-flavor]\n\"b.md\" = \"mkdocs\"\n",
            2,
            &nothing,
            1,
        ),
        (
            "flavor = \"mkdocs\"\neditorconfig = true\n[per-file-flavor]\n\"*.md\" = \"standard\"\n",
            2,
            &nothing,
            0,
        ),
        (
            "flavor = \"mkdocs\"\neditorconfig = true\ndisable = [\"MD007\"]\n",
            2,
            &nothing,
            0,
        ),
    ] {
        let dir = tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        fs::write(root.join(".rumdl.toml"), config).unwrap();
        fs::write(
            root.join(".editorconfig"),
            format!("root = true\n[*]\nindent_size = {indent_size}\n"),
        )
        .unwrap();
        let mut server = Server::start(&root, options.clone());
        server.open(&root.join("a.md"));
        server.open(&root.join("b.md"));
        let warnings = server.warnings(expected);
        assert_eq!(warnings.len(), expected, "{config}{indent_size}: {warnings:#?}");
        assert!(
            warnings
                .iter()
                .all(|text| text.contains("MkDocs flavor requires indent >= 4")),
            "{warnings:#?}"
        );
    }
}

/// A problem of the editor's settings is theirs, also when `.editorconfig` adds one.
#[test]
fn the_server_does_not_blame_editorconfig_for_the_editor_settings() {
    let dir = tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    fs::write(root.join(".rumdl.toml"), "flavor = \"mkdocs\"\neditorconfig = true\n").unwrap();
    fs::write(root.join(".editorconfig"), "root = true\n[*]\nindent_size = 4\n").unwrap();
    let editor = serde_json::json!({"settings": {"MD007": {"style": "text-aligned"}}});
    let mut server = Server::start(&root, editor);
    server.open(&root.join("a.md"));
    let (from_editorconfig, own): (Vec<String>, Vec<String>) = server
        .warnings(2)
        .into_iter()
        .partition(|text| text.contains(".editorconfig"));
    assert_eq!(
        (from_editorconfig.len(), own.len()),
        (1, 1),
        "{from_editorconfig:#?} {own:#?}"
    );
    assert!(
        from_editorconfig[0].contains("'indent' has no effect"),
        "{from_editorconfig:#?}"
    );
    assert!(own[0].contains("MkDocs flavor requires style=\"fixed\""), "{own:#?}");
}

/// The asset scan reads the config for its flavor, so a flavor it dropped matters.
#[test]
fn the_asset_scan_reports_an_unusable_value() {
    let dir = tempdir().unwrap();
    let config = "[per-file-flavor]\n\"*.md\" = \"mkdoks\"\n";
    fs::create_dir_all(dir.path().join("docs/sub")).unwrap();
    fs::write(dir.path().join("docs/.rumdl.toml"), config).unwrap();
    fs::write(
        dir.path().join("docs/sub/.rumdl.toml"),
        config.replace("mkdoks", "nested"),
    )
    .unwrap();
    fs::write(dir.path().join("docs/index.md"), "# Title\n").unwrap();
    fs::write(dir.path().join("docs/sub/page.md"), "# Title\n").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
        .current_dir(dir.path())
        .env_remove("RUST_LOG")
        .args(["check-assets", "--include", "**/*.png", "docs"])
        .output()
        .unwrap();
    let stderr = stderr(&output);
    assert!(output.status.success(), "{stderr}");
    assert_eq!(stderr.matches("[config warning]").count(), 2, "{stderr}");
    assert!(stderr.contains("'mkdoks'") && stderr.contains("'nested'"), "{stderr}");
}

/// Kills the process it holds, so that a failed assertion leaves none behind.
struct KillOnDrop(std::process::Child);

impl Drop for KillOnDrop {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Watch mode clears the screen before each run, which erases what came before it.
#[test]
fn watch_mode_reports_an_unusable_value_after_clearing_the_screen() {
    use std::time::{Duration, Instant};

    let dir = tempdir().unwrap();
    let config = dir.path().join(".rumdl.toml");
    let log = dir.path().join("log.txt");
    fs::write(&config, "flavor = \"first\"\n").unwrap();
    fs::write(dir.path().join("doc.md"), "# Title\n").unwrap();
    // One file for both streams keeps their order.
    let sink = fs::File::create(&log).unwrap();
    let _child = KillOnDrop(
        Command::new(env!("CARGO_BIN_EXE_rumdl"))
            .current_dir(dir.path())
            .env_remove("RUST_LOG")
            .args(["check", "--watch", "--no-cache", "doc.md"])
            .stdout(sink.try_clone().unwrap())
            .stderr(sink)
            .spawn()
            .unwrap(),
    );

    // What the last run left on the screen, once it says `text`. The config is
    // written again while waiting, because a write can come before the watcher.
    let screen_with = |text: &str, value: Option<&str>| {
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            if let Some(value) = value {
                fs::write(&config, value).unwrap();
            }
            std::thread::sleep(Duration::from_millis(500));
            let all = String::from_utf8_lossy(&fs::read(&log).unwrap()).into_owned();
            let screen = all.rsplit("\x1b[2J").next().unwrap();
            if screen.contains(text) {
                return screen.to_string();
            }
            assert!(Instant::now() < deadline, "no {text:?} on the screen: {all}");
        }
    };
    assert!(screen_with("Watching for file changes", None).contains("'first'"));
    let screen = screen_with("'second'", Some("flavor = \"second\"\n"));
    assert!(!screen.contains("'first'"), "{screen}");
}

#[test]
fn watch_approves_only_the_initial_documents_and_tool_settings() {
    use std::io::BufRead;
    use std::time::{Duration, Instant};

    let dir = tempdir().unwrap();
    let root = dir.path();
    let calls = tool_project(root, "", r#"["rumdl-policy-test"]"#);
    let config = root.join(".rumdl.toml");
    let original = fs::read_to_string(&config).unwrap();
    let edited = original.replace(r#"["rumdl-policy-test"]"#, r#"["rumdl-policy-test", "count-finding"]"#);
    assert_ne!(original, edited);
    fs::write(root.join("common.toml"), &original).unwrap();
    let log = root.join("run.log");
    let mut child = KillOnDrop(
        Command::new(env!("CARGO_BIN_EXE_rumdl"))
            .current_dir(root)
            .env_remove("RUST_LOG")
            .args(["check", "--watch", "--allow-code-block-tools", "--no-cache", "."])
            .stdout(std::process::Stdio::piped())
            .stderr(fs::File::create(&log).unwrap())
            .spawn()
            .unwrap(),
    );
    let stdout = child.0.stdout.take().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for line in std::io::BufReader::new(stdout).lines().map_while(Result::ok) {
            if line.contains("Watching for file changes") && tx.send(()).is_err() {
                break;
            }
        }
    });
    let count = || fs::read_to_string(&calls).unwrap().lines().count();
    let wait = |expected: &dyn Fn(&str) -> bool| {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            rx.recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .expect("watch run did not complete");
            let errors = fs::read_to_string(&log).unwrap();
            if expected(&errors) {
                break;
            }
        }
    };
    wait(&|_| calls.exists());
    let notice = "restart with --allow-code-block-tools";
    let initial = count();
    fs::write(&config, r#"extends = "common.toml""#).unwrap();
    wait(&|errors| errors.contains(notice) || count() > initial);
    assert!(count() > initial, "inherited settings must keep the original approval");
    let before = count();
    fs::write(&config, edited).unwrap();
    wait(&|errors| errors.contains(notice));
    assert_eq!(count(), before);
    fs::write(&config, original).unwrap();
    wait(&|_| count() > before);
    let after = count();
    let warnings = fs::read_to_string(&log).unwrap().matches(notice).count();
    fs::write(root.join("new.md"), TOOL_DOCUMENT).unwrap();
    wait(&|errors| errors.matches(notice).count() > warnings);
    assert_eq!(count(), after);
}
