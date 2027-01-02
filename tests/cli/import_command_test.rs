use assert_cmd::cargo::cargo_bin_cmd;
use std::fs;
use std::path::Path;
use std::process::{Command, Output};
use tempfile::tempdir;

/// Test that `rumdl import` does not generate a trailing blank line in the output file.
/// Regression test for https://github.com/rvben/rumdl/issues/433
#[test]
fn test_import_no_trailing_blank_line_in_file() {
    let temp_dir = tempdir().expect("Failed to create temporary directory");

    let input = temp_dir.path().join("input.json");
    fs::write(&input, r#"{"MD003": {"style": "atx"}, "MD046": {"style": "fenced"}}"#).expect("Failed to write input");

    let output = temp_dir.path().join("output.toml");

    let mut cmd = cargo_bin_cmd!("rumdl");
    cmd.arg("import")
        .arg(input.to_str().unwrap())
        .arg("--output")
        .arg(output.to_str().unwrap());

    cmd.assert().success();

    let content = fs::read_to_string(&output).expect("Failed to read output");

    // File must end with exactly one newline, not a blank line
    assert!(
        content.ends_with('\n'),
        "Output file should end with a newline, got: {content:?}"
    );
    assert!(
        !content.ends_with("\n\n"),
        "Output file should not have a trailing blank line, got: {content:?}"
    );
}

/// Test that `rumdl import --dry-run` does not produce a trailing blank line.
#[test]
fn test_import_dry_run_no_trailing_blank_line() {
    let temp_dir = tempdir().expect("Failed to create temporary directory");

    let input = temp_dir.path().join("input.json");
    fs::write(&input, r#"{"MD003": {"style": "atx"}, "MD046": {"style": "fenced"}}"#).expect("Failed to write input");

    let mut cmd = cargo_bin_cmd!("rumdl");
    cmd.arg("import").arg(input.to_str().unwrap()).arg("--dry-run");

    let output = cmd.output().expect("Failed to execute command");
    let stdout = String::from_utf8_lossy(&output.stdout);

    assert!(
        stdout.ends_with('\n'),
        "Dry-run output should end with a newline, got: {stdout:?}"
    );
    assert!(
        !stdout.ends_with("\n\n"),
        "Dry-run output should not have a trailing blank line, got: {stdout:?}"
    );
}

/// Test that `rumdl import --format json --dry-run` does not produce a trailing blank line.
/// Regression: changing println! to print! in dry-run broke JSON output (no trailing newline).
#[test]
fn test_import_json_dry_run_no_trailing_blank_line() {
    let temp_dir = tempdir().expect("Failed to create temporary directory");

    let input = temp_dir.path().join("input.json");
    fs::write(&input, r#"{"MD003": {"style": "atx"}}"#).expect("Failed to write input");

    let mut cmd = cargo_bin_cmd!("rumdl");
    cmd.arg("import")
        .arg(input.to_str().unwrap())
        .arg("--format")
        .arg("json")
        .arg("--dry-run");

    let output = cmd.output().expect("Failed to execute command");
    let stdout = String::from_utf8_lossy(&output.stdout);

    assert!(
        stdout.ends_with('\n'),
        "JSON dry-run output should end with a newline, got: {stdout:?}"
    );
    assert!(
        !stdout.ends_with("\n\n"),
        "JSON dry-run output should not have a trailing blank line, got: {stdout:?}"
    );
}

/// Test that sections are still separated by blank lines (formatting preserved).
#[test]
fn test_import_sections_separated_by_blank_lines() {
    let temp_dir = tempdir().expect("Failed to create temporary directory");

    let input = temp_dir.path().join("input.json");
    fs::write(&input, r#"{"MD003": {"style": "atx"}, "MD046": {"style": "fenced"}}"#).expect("Failed to write input");

    let mut cmd = cargo_bin_cmd!("rumdl");
    cmd.arg("import").arg(input.to_str().unwrap()).arg("--dry-run");

    let output = cmd.output().expect("Failed to execute command");
    let stdout = String::from_utf8_lossy(&output.stdout);

    // Both rule sections should appear
    assert!(stdout.contains("[MD003]"), "Output should contain [MD003] section");
    assert!(stdout.contains("[MD046]"), "Output should contain [MD046] section");

    // There should be a blank line between sections (before each non-first header)
    assert!(
        stdout.contains("\n\n[MD046]"),
        "Output should have blank lines between sections, got: {stdout:?}"
    );
}

#[test]
fn test_import_jsonc_with_comments() {
    let temp_dir = tempdir().expect("Failed to create temporary directory");

    let input = temp_dir.path().join("input.jsonc");
    fs::write(
        &input,
        r#"{
  // markdownlint-style comment
  "MD013": false
}"#,
    )
    .expect("Failed to write input");

    let mut cmd = cargo_bin_cmd!("rumdl");
    cmd.arg("import").arg(input.to_str().unwrap()).arg("--dry-run");

    cmd.assert()
        .success()
        .stdout(predicates::str::contains("disable = [\"MD013\"]"));
}

/// Has a problem for MD009 (line 3), MD033 (line 5), MD010 (line 7) and, once `"` counts
/// as punctuation, MD026 (line 9).
const DOC: &str = "# Title\n\nTrailing \n\n<b>x</b>\n\nA\ttab\n\n## Say \"x\"\n\nEnd.\n";

fn run(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_rumdl"))
        .current_dir(dir)
        .env_remove("RUST_LOG")
        .args(args)
        .output()
        .unwrap()
}

fn rumdl(dir: &Path, args: &[&str]) -> Output {
    let output = run(dir, args);
    assert_ne!(output.status.code(), Some(2), "{args:?}: {output:?}");
    output
}

/// The rules that report a problem in [`DOC`].
fn rules_that_report(dir: &Path, config: &[&str]) -> Vec<String> {
    fs::write(dir.join("doc.md"), DOC).unwrap();
    let mut args = vec!["check", "--no-cache", "--output-format", "json", "doc.md"];
    args.extend(config);
    let found: serde_json::Value = serde_json::from_slice(&rumdl(dir, &args).stdout).unwrap();
    let rules = found.as_array().unwrap().iter();
    rules
        .map(|problem| problem["rule"].as_str().unwrap().to_string())
        .collect()
}

/// A markdownlint config, and the rules that report a problem in [`DOC`] under it.
const CONFIGS: &[(&str, &[&str])] = &[
    ("{}", &["MD009", "MD033", "MD010"]),
    // Without `default`, a rule is on unless the file turns it off.
    (r#"{"MD009": false}"#, &["MD033", "MD010"]),
    (r#"{"default": true, "MD009": {"enabled": false}}"#, &["MD033", "MD010"]),
    (r#"{"whitespace": false}"#, &["MD033"]),
    (r#"{"extends": "./base.json", "MD010": false}"#, &["MD009", "MD033"]),
    // With `default` off, only the rules that the file turns on are.
    (r#"{"default": false}"#, &[]),
    (r#"{"default": false, "MD009": false}"#, &[]),
    (r#"{"default": false, "MD009": {"enabled": false}}"#, &[]),
    (r#"{"default": false, "MD009": true}"#, &["MD009"]),
    (r#"{"default": false, "no-hard-tabs": "warning"}"#, &["MD010"]),
    (r#"{"default": false, "whitespace": true, "MD010": false}"#, &["MD009"]),
    (r#"{"default": false, "html": {"allowed_elements": ["b"]}}"#, &[]),
    // Text that has to be escaped, and an option name that has to be quoted.
    (r#"{"default": false, "MD026": {"punctuation": "\"\\"}}"#, &["MD026"]),
    (
        r#"{"default": false, "MD044": {"names": ["\"X\"", "\\T"]}}"#,
        &["MD044"],
    ),
    (
        r#"{"MD041": {"front_matter_title": "^\\s*title\\s*[:=]"}}"#,
        &["MD009", "MD033", "MD010"],
    ),
    (
        r#"{"default": false, "MD009": {"an option": 1, "group": {"a": "\"", "b": 2}}}"#,
        &["MD009"],
    ),
];

/// Imports each of [`CONFIGS`] and compares it with its source.
fn assert_import_keeps_the_meaning(import: &[&str], check: &[&str]) {
    for (config, expected) in CONFIGS {
        let source = tempdir().unwrap();
        fs::write(source.path().join(".markdownlint.json"), config).unwrap();
        assert_eq!(rules_that_report(source.path(), &[]), *expected, "source: {config}");

        let imported = tempdir().unwrap();
        fs::write(imported.path().join("source.json"), config).unwrap();
        let mut args = vec!["import", "source.json"];
        args.extend(import);
        assert!(rumdl(imported.path(), &args).status.success(), "{config}");
        assert_eq!(
            rules_that_report(imported.path(), check),
            *expected,
            "imported with {import:?}: {config}"
        );
    }
}

#[test]
fn an_import_as_rumdl_toml_keeps_the_meaning() {
    assert_import_keeps_the_meaning(&[], &[]);
}

#[test]
fn an_import_into_pyproject_toml_keeps_the_meaning() {
    assert_import_keeps_the_meaning(&["--output", "pyproject.toml"], &[]);
}

/// A file name that merely ends in `pyproject.toml` is a standalone rumdl config,
/// not a pyproject.toml, so it must not get `[tool.rumdl.*]` tables.
#[test]
fn an_output_path_ending_in_pyproject_toml_is_a_standalone_config() {
    let dir = tempdir().unwrap();
    fs::write(
        dir.path().join("source.json"),
        r#"{"default": false, "MD013": {"line_length": 100}}"#,
    )
    .unwrap();

    let output = rumdl(
        dir.path(),
        &["import", "source.json", "--output", "my-pyproject.toml", "--dry-run"],
    );
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(
        stdout.contains("[global]"),
        "expected a standalone [global] section, got: {stdout}"
    );
    assert!(
        stdout.contains("[MD013]"),
        "expected a standalone [MD013] section, got: {stdout}"
    );
    assert!(
        !stdout.contains("[tool.rumdl"),
        "a standalone config must not be nested under [tool.rumdl], got: {stdout}"
    );
}

/// Absolute or relative paths whose file name is exactly `pyproject.toml` still get the prefix.
#[test]
fn an_output_path_to_pyproject_toml_is_detected_by_file_name() {
    let dir = tempdir().unwrap();
    fs::write(
        dir.path().join("source.json"),
        r#"{"default": false, "MD013": {"line_length": 100}}"#,
    )
    .unwrap();

    let output = rumdl(
        dir.path(),
        &["import", "source.json", "--output", "dir/pyproject.toml", "--dry-run"],
    );
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(
        stdout.contains("[tool.rumdl.global]"),
        "expected pyproject [tool.rumdl.global] section, got: {stdout}"
    );
    assert!(
        stdout.contains("[tool.rumdl.MD013]"),
        "expected pyproject [tool.rumdl.MD013] section, got: {stdout}"
    );
}

#[test]
fn an_import_as_json_keeps_the_meaning() {
    assert_import_keeps_the_meaning(&["--format", "json"], &["--config", "rumdl-config.json"]);
}

/// rumdl skips the files in `ignores` as long as it reads the markdownlint-cli2 file itself.
#[test]
fn an_import_reports_ignores_it_leaves_out() {
    let import = |name: &str, config: &str| {
        let dir = tempdir().unwrap();
        fs::write(dir.path().join(name), config).unwrap();
        let output = rumdl(dir.path(), &["import", "--dry-run", name]);
        assert!(output.status.success());
        String::from_utf8(output.stderr).unwrap()
    };
    assert_eq!(
        import(".markdownlint-cli2.jsonc", r#"{"ignores": ["vendor/**"]}"#),
        "[config warning] Not importing 'ignores' from .markdownlint-cli2.jsonc: use the 'exclude' setting of rumdl \
         to skip files\n"
    );
    assert!(import(".markdownlint-cli2.yaml", "ignores: vendor\n").contains("Not importing 'ignores'"));
    assert_eq!(import(".markdownlint-cli2.jsonc", r#"{"ignores": []}"#), "");
    assert_eq!(import(".markdownlint-cli2.yaml", "globs: ['**/*.md']\n"), "");
}

/// Without the table, rumdl would take the file for a markdownlint config.
#[test]
fn an_import_as_json_always_has_a_global_table() {
    let dir = tempdir().unwrap();
    for (config, expected) in [
        ("{}", serde_json::json!({"global": {}})),
        (
            r#"{"MD013": {"tables": false}}"#,
            serde_json::json!({"global": {}, "MD013": {"tables": false}}),
        ),
        (
            r#"{"MD009": false}"#,
            serde_json::json!({"global": {"disable": ["MD009"]}}),
        ),
    ] {
        fs::write(dir.path().join("source.json"), config).unwrap();
        let output = rumdl(dir.path(), &["import", "--dry-run", "--format", "json", "source.json"]);
        let written: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(written, expected, "{config}");
        assert_eq!(written.as_object().unwrap().keys().next().unwrap(), "global");
    }
}

const TOML: &str = "[global]\ndisable = [\"MD009\"]\n";
const PYPROJECT: &str = "[tool.rumdl.global]\ndisable = [\"MD009\"]\n";
const JSON: &str = "{\n  \"global\": {\n    \"disable\": [\n      \"MD009\"\n    ]\n  }\n}\n";

/// Imports a config that turns MD009 off.
fn import_to(dir: &Path, output: &str, options: &[&str]) -> Output {
    fs::write(dir.join("source.json"), r#"{"MD009": false}"#).unwrap();
    let mut args = vec!["import", "source.json", "--output", output];
    args.extend(options);
    run(dir, &args)
}

/// The name of the output file says how rumdl reads it, so that is what an import writes.
#[test]
fn an_import_writes_what_rumdl_reads_under_that_name() {
    let toml: &[&str] = &["--format", "toml"];
    let json: &[&str] = &["--format", "json"];
    for (output, format, expected) in [
        ("config.toml", None, TOML),
        ("config.toml", Some(toml), TOML),
        ("rumdl.conf", None, TOML),
        ("rumdl-config", None, TOML),
        ("config.json", None, JSON),
        ("config.json", Some(json), JSON),
        ("config.jsonc", None, JSON),
        ("CONFIG.JSON", None, JSON),
        ("./sub.toml/config.json", None, JSON),
        ("pyproject.toml", None, PYPROJECT),
        ("./sub.toml/pyproject.toml", Some(toml), PYPROJECT),
        ("my-pyproject.toml", None, TOML),
    ] {
        let dir = tempdir().unwrap();
        fs::create_dir(dir.path().join("sub.toml")).unwrap();
        let case = format!("{output} {format:?}");
        let format = format.unwrap_or_default();

        let shown = import_to(dir.path(), output, &[format, &["--dry-run"]].concat());
        assert!(shown.status.success(), "{case}: {shown:?}");
        assert_eq!(String::from_utf8(shown.stdout).unwrap(), expected, "{case}");
        assert!(!dir.path().join(output).exists(), "{case}");

        let written = import_to(dir.path(), output, format);
        assert!(written.status.success(), "{case}: {written:?}");
        assert_eq!(fs::read_to_string(dir.path().join(output)).unwrap(), expected, "{case}");
        assert_eq!(
            rules_that_report(dir.path(), &["--config", output]),
            ["MD033", "MD010"],
            "{case}"
        );
    }
}

/// A file that rumdl reads as something else is of no use, so an import does not write it.
#[test]
fn an_import_refuses_an_output_that_rumdl_could_not_read_back() {
    let as_toml: &[&str] = &["reads", "as TOML, not as JSON", "'--format json'", ".json"];
    let as_json: &[&str] = &["reads", "as JSON, not as TOML", "'--format toml'", ".toml"];
    let as_markdownlint: &[&str] = &["reads", "as a markdownlint config", ".rumdl.toml", "rumdl-config.json"];
    for (output, format, expected) in [
        ("config.toml", Some("json"), as_toml),
        ("pyproject.toml", Some("json"), as_toml),
        ("rumdl-config", Some("json"), as_toml),
        ("config.json", Some("toml"), as_json),
        ("config.jsonc", Some("toml"), as_json),
        ("config.yaml", None, as_markdownlint),
        ("config.yml", Some("toml"), as_markdownlint),
        ("config.yaml", Some("json"), as_markdownlint),
        (".markdownlint.json", None, as_markdownlint),
        (".markdownlint-cli2.jsonc", Some("json"), as_markdownlint),
        // The same file as the one in small letters, on many systems.
        (".MarkdownLint.JSON", None, as_markdownlint),
    ] {
        for dry_run in [false, true] {
            let dir = tempdir().unwrap();
            let case = format!("{output} {format:?} dry run: {dry_run}");
            let mut options: Vec<&str> = format.into_iter().flat_map(|format| ["--format", format]).collect();
            options.extend(dry_run.then_some("--dry-run"));

            let refused = import_to(dir.path(), output, &options);
            assert_eq!(refused.status.code(), Some(2), "{case}: {refused:?}");
            assert!(refused.stdout.is_empty(), "{case}: {refused:?}");
            let message = String::from_utf8(refused.stderr).unwrap();
            for text in [&[output], expected].concat() {
                assert!(message.contains(text), "{case}: no {text:?} in {message}");
            }
            assert!(!dir.path().join(output).exists(), "{case}");
        }
    }
}

/// Capitals in the name of a config change nothing in how it is read.
#[test]
fn a_config_is_read_the_same_under_a_name_in_capitals() {
    for name in [".markdownlint-cli2.jsonc", ".MarkdownLint-CLI2.JSONC"] {
        let dir = tempdir().unwrap();
        fs::write(
            dir.path().join(name),
            r#"{"config": {"MD033": false}, "ignores": ["skip.md"]}"#,
        )
        .unwrap();
        assert_eq!(
            rules_that_report(dir.path(), &["--config", name]),
            ["MD009", "MD010"],
            "{name}"
        );
        fs::write(dir.path().join("skip.md"), "# Title\n\ttab\n").unwrap();
        let ignored = run(dir.path(), &["check", "--no-cache", "--config", name, "skip.md"]);
        assert!(ignored.status.success(), "{name}: {ignored:?}");
    }
    // As YAML, this would turn every rule off.
    for name in ["config.json", "CONFIG.JSON", "config.jsonc", "Config.JsonC"] {
        let dir = tempdir().unwrap();
        fs::write(dir.path().join(name), "{default: false}").unwrap();
        fs::write(dir.path().join("a.md"), "# Title\n").unwrap();
        let refused = run(dir.path(), &["check", "--no-cache", "--config", name, "a.md"]);
        assert_eq!(refused.status.code(), Some(2), "{name}: {refused:?}");
        let message = String::from_utf8(refused.stderr).unwrap();
        assert!(
            message.contains(&format!("Failed to parse JSON {name}")),
            "{name}: {message}"
        );
    }
}

#[test]
fn an_import_without_an_output_goes_to_the_default_file_of_its_format() {
    for (options, output, expected) in [
        (&[][..], ".rumdl.toml", TOML),
        (&["--format", "toml"], ".rumdl.toml", TOML),
        (&["--format", "json"], "rumdl-config.json", JSON),
    ] {
        let dir = tempdir().unwrap();
        fs::write(dir.path().join("source.json"), r#"{"MD009": false}"#).unwrap();
        rumdl(dir.path(), &[&["import", "source.json"], options].concat());
        assert_eq!(
            fs::read_to_string(dir.path().join(output)).unwrap(),
            expected,
            "{options:?}"
        );
    }
}
