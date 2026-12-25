//! `--config` reads a JSON file with a `global` table as a rumdl config. Every other
//! JSON file is a markdownlint config.

use std::fs;
use std::process::Command;
use tempfile::tempdir;

/// Has a problem for MD009 (line 3) and MD033 (line 5).
const DOC: &str = "# Title\n\nTrailing \n\n<b>x</b>\n";

/// Runs `check` with the config file `name`. Returns the exit status, the rules that
/// report a problem in [`DOC`], and what stderr says.
fn check(name: &str, config: &str) -> (Option<i32>, Vec<String>, String) {
    let dir = tempdir().unwrap();
    fs::write(dir.path().join("doc.md"), DOC).unwrap();
    fs::write(dir.path().join("base.toml"), "[global]\ndisable = [\"MD009\"]\n").unwrap();
    fs::write(dir.path().join(name), config).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
        .current_dir(dir.path())
        .env_remove("RUST_LOG")
        .args([
            "check",
            "--no-cache",
            "--output-format",
            "json",
            "--config",
            name,
            "doc.md",
        ])
        .output()
        .unwrap();
    let found: Vec<serde_json::Value> = serde_json::from_slice(&output.stdout).unwrap_or_default();
    let rules = found
        .iter()
        .map(|problem| problem["rule"].as_str().unwrap().to_string());
    (
        output.status.code(),
        rules.collect(),
        String::from_utf8(output.stderr).unwrap(),
    )
}

/// The rules that report a problem under a config that rumdl reads without complaint.
fn rules(name: &str, config: &str) -> Vec<String> {
    let (_, rules, stderr) = check(name, config);
    assert_eq!(stderr, "", "{name}: {config}");
    rules
}

#[test]
fn a_json_file_with_a_global_table_is_a_rumdl_config() {
    for name in ["config.json", "config.jsonc"] {
        assert_eq!(rules(name, r#"{"global": {"disable": ["MD009"]}}"#), ["MD033"]);
        assert_eq!(rules(name, r#"{"global": {"enable": []}}"#), [""; 0]);
        assert_eq!(rules(name, r#"{"global": {}}"#), ["MD009", "MD033"]);
        assert_eq!(
            rules(
                name,
                r#"{"MD033": {"allowed-elements": ["b"]}, "global": {"exclude": ["x"]}}"#
            ),
            ["MD009"]
        );
        // The same settings as in a TOML file: a key outside `global`, a base config, comments.
        assert_eq!(
            rules(name, r#"{"global": {"exclude": ["x"]}, "disable": ["MD033"]}"#),
            ["MD009"]
        );
        assert_eq!(rules(name, r#"{"global": {}, "extends": "base.toml"}"#), ["MD033"]);
        assert_eq!(
            rules(name, "{\n  // off\n  \"global\": {\"disable\": [\"MD033\"]}\n}"),
            ["MD009"]
        );
    }
}

#[test]
fn any_other_json_file_is_a_markdownlint_config() {
    assert_eq!(rules("config.json", r#"{"default": false, "MD033": true}"#), ["MD033"]);
    assert_eq!(rules("config.json", r#"{"config": {"MD009": false}}"#), ["MD033"]);
    // Files that have nothing before the extension are no exception.
    assert_eq!(rules(".json", r#"{"MD009": false}"#), ["MD033"]);
    assert_eq!(rules(".yaml", "MD009: false\n"), ["MD033"]);
    // `global` means nothing to markdownlint, which has files of its own names, and it is a
    // rumdl config only in a JSON file.
    for (name, config) in [
        ("config.yaml", r#"{"global": {"enable": []}, "MD009": false}"#),
        ("config.json", r#"{"global": true, "MD009": false}"#),
        (".markdownlint.json", r#"{"global": {"enable": []}, "MD009": false}"#),
        (".markdownlint.jsonc", r#"{"global": {"enable": []}, "MD009": false}"#),
    ] {
        let (_, rules, stderr) = check(name, config);
        assert_eq!(rules, ["MD033"], "{name}");
        assert_eq!(
            stderr.trim(),
            format!("[config warning] Unknown rule in {name}: global")
        );
    }
}

#[test]
fn a_problem_in_a_rumdl_json_config_is_reported() {
    let (_, rules, stderr) = check("config.json", r#"{"global": {"disabel": ["MD009"]}, "MD999": {}}"#);
    assert_eq!(rules, ["MD009", "MD033"]);
    assert!(stderr.contains("disabel"), "{stderr}");
    assert!(stderr.contains("MD999"), "{stderr}");

    for (config, problem) in [
        (
            r#"{"global": {"disable": ["MD009", null]}}"#,
            "'global.disable' contains null",
        ),
        (
            r#"{"global": {}, "MD013": {"line-length": 9223372036854775808}}"#,
            "'MD013.line-length' is a number that is too large",
        ),
    ] {
        let (status, _, stderr) = check("config.json", config);
        assert_eq!(status, Some(2), "{config}");
        assert_eq!(
            stderr.trim(),
            format!("Config error: Failed to parse config: config.json: {problem}")
        );
    }
}

/// A setting that is `null` is not set. `rumdl config` prints one that way.
#[test]
fn null_in_a_rumdl_json_config_means_not_set() {
    assert_eq!(
        rules(
            "config.json",
            r#"{"global": {"enable": null, "disable": ["MD009"]}, "extends": null}"#
        ),
        ["MD033"]
    );
    assert_eq!(
        rules("config.json", r#"{"global": {}, "MD033": {"allowed-elements": null}}"#),
        ["MD009", "MD033"]
    );
    assert_eq!(
        rules("config.json", r#"{"global": {}, "MD033": null}"#),
        ["MD009", "MD033"]
    );
}

/// `extends` names a TOML file, whatever kind of file the setting is in.
#[test]
fn a_json_file_cannot_be_extended() {
    let base = r#"{"global": {"disable": ["MD009"]}}"#;
    for name in ["base.json", ".markdownlint.json"] {
        let dir = tempdir().unwrap();
        fs::write(dir.path().join("doc.md"), DOC).unwrap();
        fs::write(dir.path().join(name), base).unwrap();
        fs::write(dir.path().join("rumdl.toml"), format!("extends = \"{name}\"\n")).unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
            .current_dir(dir.path())
            .env_remove("RUST_LOG")
            .args(["check", "--no-cache", "doc.md"])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2), "{name}");
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(stderr.contains(name) && !stderr.contains("MD009"), "{stderr}");
    }
}

/// `rumdl config --output json` prints the settings that rumdl uses, so another run can
/// read them back.
#[test]
fn the_json_that_the_config_command_prints_is_a_rumdl_config() {
    let dir = tempdir().unwrap();
    // The first pattern for a file decides its flavor, so their order has to survive.
    let settings = "[global]\ndisable = [\"MD009\"]\nline-length = 20\n\n[MD013]\nstrict = true\n\n\
                    [per-file-ignores]\n\"docs/*.md\" = [\"MD033\"]\n\n\
                    [per-file-flavor]\n\"z/*.md\" = \"mkdocs\"\n\"**/*.md\" = \"gfm\"\n\n\
                    [code-block-tools]\nenabled = true\n\n\
                    [code-block-tools.languages.python]\nlint = [\"ruff:check\"]\n";
    fs::write(dir.path().join("rumdl.toml"), settings).unwrap();
    let print = |config: &str, options: &[&str]| {
        let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
            .current_dir(dir.path())
            .env_remove("RUST_LOG")
            .args(["config", "--config", config, "--output", "json"])
            .args(options)
            .output()
            .unwrap();
        assert_eq!(String::from_utf8(output.stderr).unwrap(), "", "{config} {options:?}");
        String::from_utf8(output.stdout).unwrap()
    };
    for options in [&[][..], &["--no-defaults"]] {
        let printed = print("rumdl.toml", options);
        fs::write(dir.path().join("printed.json"), &printed).unwrap();
        assert_eq!(print("printed.json", &[]), print("rumdl.toml", &[]), "{printed}");
    }
}
