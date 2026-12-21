use assert_cmd::cargo::cargo_bin_cmd;
use predicates::prelude::*;

#[test]
fn test_explain_command_with_valid_rule_outside_checkout() {
    let dir = tempfile::tempdir().unwrap();
    let mut cmd = cargo_bin_cmd!("rumdl");
    cmd.current_dir(dir.path()).arg("explain").arg("MD045");

    cmd.assert()
        .success()
        .stdout(predicate::str::contains("MD045 - Images should have alternate text"))
        .stdout(predicate::str::contains("What this rule does"))
        .stdout(predicate::str::contains("Examples"))
        .stdout(predicate::str::contains("Configuration"))
        .stdout(predicate::str::contains("Default Configuration:"));
}

#[test]
fn test_explain_command_with_lowercase_rule() {
    let mut cmd = cargo_bin_cmd!("rumdl");
    cmd.arg("explain").arg("md045");

    cmd.assert()
        .success()
        .stdout(predicate::str::contains("MD045 - Images should have alternate text"));
}

#[test]
fn test_explain_command_without_md_prefix() {
    let mut cmd = cargo_bin_cmd!("rumdl");
    cmd.arg("explain").arg("045");

    cmd.assert()
        .success()
        .stdout(predicate::str::contains("MD045 - Images should have alternate text"));
}

#[test]
fn test_explain_command_with_rule_alias() {
    let mut cmd = cargo_bin_cmd!("rumdl");
    cmd.arg("explain").arg("line-length");

    cmd.assert()
        .success()
        .stdout(predicate::str::contains("MD013 - Line length"));
}

#[test]
fn test_explain_command_with_invalid_rule() {
    let mut cmd = cargo_bin_cmd!("rumdl");
    cmd.arg("explain").arg("MD999");

    cmd.assert()
        .failure()
        .stderr(predicate::str::contains("Error: Rule 'MD999' not found"))
        .stderr(predicate::str::contains("Use 'rumdl rule' to see all available rules"));
}

#[test]
fn test_explain_command_without_argument() {
    let mut cmd = cargo_bin_cmd!("rumdl");
    cmd.arg("explain");

    cmd.assert()
        .failure()
        .stderr(predicate::str::contains("required arguments were not provided"));
}

#[test]
fn test_explain_command_shows_configuration() {
    let mut cmd = cargo_bin_cmd!("rumdl");
    cmd.arg("explain").arg("MD013");

    cmd.assert()
        .success()
        .stdout(predicate::str::contains("MD013 - Line length"))
        .stdout(predicate::str::contains("[MD013]"))
        .stdout(predicate::str::contains("line-length = "));
}

#[test]
fn test_explain_command_rule_with_no_config() {
    let mut cmd = cargo_bin_cmd!("rumdl");
    cmd.arg("explain").arg("MD001");

    cmd.assert().success().stdout(predicate::str::contains(
        "MD001 - Heading levels should only increment by one level at a time",
    ));
}

#[test]
fn test_explain_command_shows_examples() {
    let mut cmd = cargo_bin_cmd!("rumdl");
    cmd.arg("explain").arg("MD032");

    cmd.assert()
        .success()
        .stdout(predicate::str::contains("✅ Correct"))
        .stdout(predicate::str::contains("❌ Incorrect"))
        .stdout(predicate::str::contains("🔧 Fixed"));
}

#[test]
fn test_explain_command_different_rules() {
    // Test a few different rules to ensure the command works for various rule types
    let rules = vec!["MD001", "MD013", "MD022", "MD045", "MD058"];

    for rule in rules {
        let mut cmd = cargo_bin_cmd!("rumdl");
        cmd.arg("explain").arg(rule);

        cmd.assert().success().stdout(predicate::str::contains(rule));
    }
}

#[test]
fn explain_preserves_heading_markers_inside_examples() {
    cargo_bin_cmd!("rumdl")
        .args(["explain", "MD001", "--color", "never"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\nExamples\n"))
        .stdout(predicate::str::contains("# Title\n## Chapter 1\n### Section 1.1\n"));
}

#[test]
fn explain_preserves_nested_fences_and_indentation() {
    cargo_bin_cmd!("rumdl")
        .args(["explain", "MD031", "--color", "never"])
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "````markdown\nHere's some text explaining the code.\n```python\ndef hello():\n    print(\"Hello, world!\")\n```\nAnd here's more text after the code.\n````\n",
        ));
}

#[test]
fn explain_nests_default_tables_under_the_rule() {
    let result = cargo_bin_cmd!("rumdl")
        .args(["explain", "MD040", "--color", "never"])
        .assert()
        .success();
    let output = std::str::from_utf8(&result.get_output().stdout).unwrap();
    let (_, defaults) = output.rsplit_once("Default Configuration:\n").unwrap();
    let config: toml::Table = toml::from_str(defaults).unwrap();
    assert!(
        config["MD040"]
            .get("preferred-aliases")
            .is_some_and(toml::Value::is_table)
    );
    assert_eq!(config.len(), 1);
}
