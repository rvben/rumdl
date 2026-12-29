//! `severity` and `enabled` in the options that a `configure-file` comment gives a
//! rule, against the real binary.
//!
//! Every rule section of a config file takes both, so a document can set them too.

use std::fs;
use std::path::Path;
use std::process::{Command, Output};
use tempfile::tempdir;

fn long() -> String {
    format!("{}\n", "word ".repeat(30).trim_end())
}

fn comment(rules: &str) -> String {
    format!("<!-- rumdl-configure-file {{ {rules} }} -->\n\n")
}

fn check_in(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_rumdl"))
        .current_dir(dir)
        .env_remove("RUST_LOG")
        .args(["check", "--no-cache", "--output-format", "json", "doc.md"])
        .args(args)
        .output()
        .unwrap()
}

/// Checks `doc` as the only document of a project with `config`.
fn check(config: &str, doc: &str, args: &[&str]) -> Output {
    let dir = tempdir().unwrap();
    fs::write(dir.path().join(".rumdl.toml"), config).unwrap();
    fs::write(dir.path().join("doc.md"), doc).unwrap();
    check_in(dir.path(), args)
}

/// Each finding of `rule`, as its line and its severity.
fn found(output: &Output, rule: &str) -> Vec<(u64, String)> {
    let findings: serde_json::Value =
        serde_json::from_slice(&output.stdout).unwrap_or_else(|error| panic!("{error}: {output:?}"));
    findings
        .as_array()
        .unwrap()
        .iter()
        .filter(|finding| finding["rule"] == rule)
        .map(|finding| {
            let severity = finding["severity"].as_str().unwrap().to_string();
            (finding["line"].as_u64().unwrap(), severity)
        })
        .collect()
}

fn severities(output: &Output, rule: &str) -> Vec<String> {
    found(output, rule).into_iter().map(|(_, severity)| severity).collect()
}

fn told(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn an_inline_severity_applies_to_its_rule() {
    let error = "[MD013]\nseverity = \"error\"\n";
    for (config, comments, expected) in [
        ("", vec![], "warning"),
        ("", vec![r#""MD013": { "severity": "info" }"#], "info"),
        ("", vec![r#""MD013": { "severity": "ERROR" }"#], "error"),
        ("", vec![r#""line-length": { "severity": "error" }"#], "error"),
        (
            "",
            vec![r#""MD013": { "severity": "error", "line-length": 90 }"#],
            "error",
        ),
        // The document is more specific than the config file.
        (error, vec![r#""MD013": { "severity": "info" }"#], "info"),
        (error, vec![r#""MD013": { "line-length": 90 }"#], "error"),
        (error, vec![r#""MD009": { "severity": "info" }"#], "error"),
        // A later comment replaces what an earlier one gave the rule.
        (
            "",
            vec![
                r#""MD013": { "severity": "info" }"#,
                r#""MD013": { "severity": "error" }"#,
            ],
            "error",
        ),
        (
            error,
            vec![
                r#""MD013": { "severity": "info" }"#,
                r#""MD013": { "line-length": 90 }"#,
            ],
            "error",
        ),
        // What is no severity sets none.
        (error, vec![r#""MD013": { "severity": "fatal" }"#], "error"),
        (error, vec![r#""MD013": { "severity": null }"#], "error"),
    ] {
        let doc = format!(
            "# Title\n\n{}trailing \n\n{}",
            comments.iter().map(|rules| comment(rules)).collect::<String>(),
            long()
        );
        let output = check(config, &doc, &["--disable", "MD012"]);
        assert_eq!(severities(&output, "MD013"), [expected], "{config}{doc}");
        if !doc.contains("MD009") {
            assert_eq!(severities(&output, "MD009"), ["warning"], "{config}{doc}");
        }
    }
}

#[test]
fn an_inline_severity_counts_for_the_exit_code() {
    for (severity, code) in [("info", 0), ("warning", 0), ("error", 1)] {
        let options = format!(r#""MD013": {{ "severity": "{severity}" }}"#);
        let doc = format!("# Title\n\n{}{}", comment(&options), long());
        let output = check("", &doc, &["--fail-on", "error"]);
        assert_eq!(output.status.code(), Some(code), "{severity}: {output:?}");
    }
}

/// A Markdown example is checked with the options of the project and its own, not
/// with those of the document that shows it.
#[test]
fn an_embedded_document_has_its_own_inline_severity() {
    let info = comment(r#""MD013": { "severity": "info" }"#);
    let error = comment(r#""MD013": { "severity": "error" }"#);
    let long = long();
    let project = "severity = \"error\"\n";
    for (config, outer, inner, expected) in [
        ("", "", "", ["warning", "warning"]),
        ("", "", &*info, ["info", "warning"]),
        ("", &*info, "", ["warning", "info"]),
        ("", &info, &error, ["error", "info"]),
        (project, "", "", ["error", "error"]),
        (project, "", &info, ["info", "error"]),
        (project, &info, "", ["error", "info"]),
    ] {
        let doc = format!("# Title\n\n{outer}```markdown\n# Example\n\n{inner}{long}```\n\n{long}");
        let config = format!(
            "[MD013]\ncode-blocks = false\n{config}\n\
             [code-block-tools]\nenabled = true\n[code-block-tools.languages.markdown]\nlint = [\"rumdl\"]\n"
        );
        let output = check(&config, &doc, &[]);
        assert_eq!(severities(&output, "MD013"), expected, "{config}{doc}");
    }
}

#[test]
fn an_inline_severity_applies_to_a_merge_conflict() {
    let conflict = "<<<<<<< HEAD\nours\n=======\ntheirs\n>>>>>>> other\n";
    let project = "[MD092]\nseverity = \"warning\"\n";
    for (config, options, expected) in [
        ("", None, "error"),
        ("", Some(r#""MD092": { "severity": "info" }"#), "info"),
        ("", Some(r#""merge-conflict": { "severity": "warning" }"#), "warning"),
        (project, None, "warning"),
        (project, Some(r#""MD092": { "severity": "info" }"#), "info"),
    ] {
        let doc = format!("# Title\n\n{}{conflict}", options.map(comment).unwrap_or_default());
        let output = check(config, &doc, &[]);
        assert_eq!(severities(&output, "MD092"), [expected], "{config}{doc}");
    }
}

#[test]
fn an_inline_enabled_turns_its_rule_off_and_back_on() {
    let off = r#""MD013": { "enabled": false }"#;
    let on = r#""MD013": { "enabled": true }"#;
    let options = r#""MD013": { "line-length": 90 }"#;
    for (comments, reported) in [
        (vec![off], false),
        (vec![r#""line-length": { "enabled": false }"#], false),
        (vec![r#""MD013": { "enabled": false, "line-length": 90 }"#], false),
        (vec![on], true),
        (vec![off, on], true),
        (vec![on, off], false),
        (vec![r#""MD013": false"#, on], true),
        (vec![off, r#""MD013": true"#], true),
        // Options alone do not turn a rule on.
        (vec![off, options], false),
        (vec![r#""MD013": false"#, options], false),
        // What is no boolean changes nothing.
        (vec![r#""MD013": { "enabled": 0 }"#], true),
        (vec![r#""MD013": { "enabled": null }"#], true),
        (vec![off, r#""MD013": { "enabled": "yes" }"#], false),
    ] {
        let doc = format!(
            "# Title\n\n{}{}",
            comments.iter().map(|rules| comment(rules)).collect::<String>(),
            long()
        );
        let output = check("", &doc, &[]);
        assert_eq!(!found(&output, "MD013").is_empty(), reported, "{doc}");
    }
}

/// The two options that rumdl reads for every rule are reported when they set
/// nothing, like any other value.
#[test]
fn an_unusable_inline_severity_or_enabled_is_reported_once() {
    let severity = |found: &str, rule: &str| {
        format!("Invalid severity {found} for rule {rule}. Valid values: error, warning, info")
    };
    let enabled = |found: &str, rule: &str| {
        format!("Expected true or false in option 'enabled' for rule {rule}, found {found}. It is ignored")
    };
    for (rules, expected) in [
        (
            r#""MD013": { "severity": "fatal" }"#,
            vec![severity("\"fatal\"", "MD013")],
        ),
        (r#""line-length": { "severity": 1 }"#, vec![severity("1", "MD013")]),
        (
            r#""MD013": { "severity": ["error"] }"#,
            vec![severity("an array", "MD013")],
        ),
        (r#""MD013": { "enabled": "yes" }"#, vec![enabled("\"yes\"", "MD013")]),
        (r#""MD013": { "enabled": 0 }"#, vec![enabled("0", "MD013")]),
        // Rules with an `enabled` among their own options.
        (r#""MD038": { "enabled": "yes" }"#, vec![enabled("\"yes\"", "MD038")]),
        (
            r#""MD013": { "enabled": "no", "severity": "loud" }"#,
            vec![enabled("\"no\"", "MD013"), severity("\"loud\"", "MD013")],
        ),
        (
            r#""MD013": { "severity": null }"#,
            vec!["Ignoring null in option 'severity' for rule MD013".to_string()],
        ),
        (
            r#""MD013": { "enabled": null }"#,
            vec!["Ignoring null in option 'enabled' for rule MD013".to_string()],
        ),
        (r#""MD013": { "severity": "Info", "enabled": true }"#, vec![]),
        (r#""MD013": { "enabled": false }"#, vec![]),
    ] {
        let output = check("", &format!("# Title\n\n{}Text\n", comment(rules)), &[]);
        let told = told(&output);
        let lines: Vec<_> = told
            .lines()
            .filter_map(|line| line.strip_prefix("[inline config warning] doc.md:3: "))
            .collect();
        assert_eq!(lines, expected, "{rules}\n{told}");
    }
}

/// Rule selection in the configuration is final, however a comment asks for the rule.
#[test]
fn an_inline_enabled_does_not_bring_back_a_rule_that_configuration_leaves_out() {
    let disabled = "[global]\ndisable = [\"MD013\"]\n";
    let ignored = "[per-file-ignores]\n\"doc.md\" = [\"MD013\"]\n";
    for (config, rules, expected) in [
        (disabled, r#""MD013": { "enabled": true }"#, 1),
        (disabled, r#""line-length": { "enabled": true, "line-length": 90 }"#, 1),
        (ignored, r#""MD013": { "enabled": true }"#, 1),
        (disabled, r#""MD013": { "line-length": 90 }"#, 0),
        (disabled, r#""MD013": { "enabled": false }"#, 0),
        (disabled, r#""MD013": { "enabled": "true" }"#, 0),
        ("", r#""MD013": { "enabled": true }"#, 0),
    ] {
        let doc = format!("# Title\n\n{}{}", comment(rules), long());
        let output = check(config, &doc, &[]);
        let told = told(&output);
        let count = told
            .matches("so the inline configure-file comment enabling it has no effect")
            .count();
        assert_eq!(count, expected, "{config}{rules}\n{told}");
        assert_eq!(
            found(&output, "MD013").is_empty(),
            !config.is_empty(),
            "{config}{rules}"
        );
    }
}

/// MD087 judges a rule turned off by `enabled` as it judges one given `false`.
#[test]
fn a_rule_turned_off_by_enabled_is_a_disable_comment() {
    let config = "[global]\nextend-enable = [\"MD087\"]\n";
    // MD038 has an `enabled` among its own options, and has to report what is suppressed.
    for (rule, finding) in [("MD013", long()), ("MD038", "Some ` code` here\n".to_string())] {
        for value in ["false", r#"{ "enabled": false }"#] {
            for (text, expected) in [(finding.as_str(), 0), ("Text\n", 1)] {
                let doc = format!("# Title\n\n{}{text}", comment(&format!(r#""{rule}": {value}"#)));
                let output = check(config, &doc, &[]);
                assert_eq!(found(&output, "MD087").len(), expected, "{doc}\n{output:?}");
                assert_eq!(found(&output, rule).len(), 0, "{doc}");
            }
        }
    }
}

#[test]
fn an_inline_severity_applies_to_the_rule_about_the_comments_themselves() {
    let config = "[global]\nextend-enable = [\"MD087\"]\n";
    for (options, expected) in [("{}", "warning"), (r#"{ "severity": "info" }"#, "info")] {
        let rules = format!(r#""MD013": false, "MD087": {options}"#);
        let output = check(config, &format!("# Title\n\n{}Text\n", comment(&rules)), &[]);
        assert_eq!(severities(&output, "MD087"), [expected], "{options}: {output:?}");
    }
}
