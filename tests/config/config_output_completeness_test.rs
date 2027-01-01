//! `rumdl config` must show every part of the effective configuration.
//!
//! The human-readable printers in `src/formatter.rs` are hand-written: each
//! section and each global key is an explicit block. Nothing ties them to the
//! `Config` struct, so a field added to the configuration is invisible in
//! `rumdl config` until someone remembers to add a printing block for it. The
//! machine-readable forms also have to retain explicit settings when filtering
//! out defaults, including values that change rule selection on reload.
//!
//! These tests derive what the output must contain from `Config::default()`
//! itself, so adding a configuration section or a global key fails here until
//! the printers render it.
//!
//! Discovered while investigating #851: `[code-block-tools]` drove findings
//! while `rumdl config` claimed no such section existed.

use std::collections::BTreeSet;
use std::process::Command;

/// A configuration that sets every section to a non-default value, so the
/// `--no-defaults` printer has something to say about each of them.
///
/// When a new section is added to `Config`, add a non-default value for it here
/// as well; the coverage assertion below names it.
const FULL_CONFIG: &str = r#"
[global]
disable = ["MD013"]
line-length = 123
force-exclude = true
cache = false
editorconfig = true
fixable = ["MD009"]
unfixable = ["MD010"]
enable = ["MD001"]
exclude = ["vendor"]
include = ["docs"]
respect-gitignore = false
flavor = "mkdocs"
extend-enable = ["MD046"]
extend-disable = ["MD012"]

[per-file-ignores]
"CHANGELOG.md" = ["MD024"]

[per-file-flavor]
"docs/**/*.md" = "mkdocs"

[code-block-tools]
enabled = true
timeout = 4321

[code-block-tools.languages.python]
lint = ["ruff:check"]

[MD007]
indent = 3
"#;

fn run_config(dir: &std::path::Path, args: &[&str]) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
        .arg("config")
        .args(args)
        .current_dir(dir)
        .env("NO_COLOR", "1")
        .env("RUMDL_CACHE_DIR", dir.join(".cache"))
        .output()
        .expect("failed to run rumdl config");
    assert!(
        output.status.success(),
        "rumdl config {args:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    strip_ansi(&String::from_utf8_lossy(&output.stdout))
}

/// Provenance labels are dimmed even under `NO_COLOR`, so the escapes have to go
/// before the text can be matched.
fn strip_ansi(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' && chars.peek() == Some(&'[') {
            chars.next();
            for c in chars.by_ref() {
                if c.is_ascii_alphabetic() {
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn write_fixture() -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("failed to create temp dir");
    std::fs::write(dir.path().join(".rumdl.toml"), FULL_CONFIG).expect("failed to write config");
    dir
}

/// Serialize `Config::default()` and read back the sections it declares.
///
/// `extends` is `Option<String>` and skipped when unset, `rules` is flattened,
/// so what remains are exactly the named configuration sections.
fn declared_sections() -> BTreeSet<String> {
    let value = toml::Value::try_from(rumdl_lib::config::Config::default()).expect("Config must serialize to TOML");
    let table = value.as_table().expect("Config serializes to a table");
    table
        .iter()
        .filter(|(_, v)| v.is_table())
        .map(|(k, _)| k.to_string())
        .collect()
}

fn declared_global_keys() -> BTreeSet<String> {
    let value = toml::Value::try_from(rumdl_lib::config::Config::default()).expect("Config must serialize to TOML");
    value
        .get("global")
        .and_then(|g| g.as_table())
        .expect("Config declares a [global] section")
        .keys()
        .map(|k| k.to_string())
        .collect()
}

/// The lines the `[global]` section owns, up to the next section header.
///
/// Global keys have to be looked for here rather than anywhere in the output:
/// several rules carry an option of the same name (MD013 has `line-length`), so
/// a whole-output search reports a global key as present that is not.
fn global_section(output: &str) -> String {
    output
        .lines()
        .skip_while(|line| line.trim_end() != "[global]")
        .skip(1)
        .take_while(|line| !line.trim_start().starts_with('['))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The printers spell keys with underscores while configs are written with
/// hyphens; both spellings are accepted on input, so either satisfies this.
fn mentions_key(section: &str, key: &str) -> bool {
    section.contains(&format!("{key} =")) || section.contains(&format!("{} =", key.replace('-', "_")))
}

#[test]
fn test_config_output_shows_every_declared_section() {
    let dir = write_fixture();

    for (label, args) in [
        ("rumdl config", &[][..]),
        ("rumdl config --no-defaults", &["--no-defaults"]),
    ] {
        let output = run_config(dir.path(), args);
        let missing: Vec<String> = declared_sections()
            .into_iter()
            .filter(|section| !output.contains(&format!("[{section}]")))
            .collect();
        assert!(
            missing.is_empty(),
            "`{label}` does not render these configuration sections: {missing:?}\n\
             Every section of `Config` has to be printed, or the effective configuration is\n\
             reported incompletely. Add a block to the matching printer in src/formatter.rs\n\
             (and a non-default value to FULL_CONFIG in this test).\n\n\
             --- output ---\n{output}"
        );
    }
}

/// A section header with nothing under it does not distinguish "empty" from
/// "the printer had nothing to say", so `rumdl config` states the emptiness.
///
/// With no configuration file at all, every section is empty, which makes this
/// the case where a bare header would be most misleading.
#[test]
fn test_config_output_states_that_an_empty_section_is_empty() {
    let dir = tempfile::tempdir().expect("failed to create temp dir");
    let output = run_config(dir.path(), &[]);

    let lines: Vec<&str> = output.lines().map(|line| line.trim_end()).collect();
    let bare: Vec<&str> = lines
        .iter()
        .enumerate()
        .filter(|(index, line)| {
            line.starts_with('[')
                && lines
                    .get(index + 1)
                    .is_none_or(|next| next.is_empty() || next.starts_with('['))
        })
        .map(|(_, line)| *line)
        .collect();

    assert!(
        bare.is_empty(),
        "`rumdl config` prints these section headers with nothing under them: {bare:?}\n\
         Render an empty section's emptiness, the way an empty list prints as `enable = []`.\n\n\
         --- output ---\n{output}"
    );
}

/// The line length MD013 enforces in `dir`, read back from the rule's own
/// message.
///
/// Read from a lint run rather than from the configuration, because the point of
/// the comparison below is that the two are separate computations: a global
/// `line-length` reaches MD013 through the rule's construction, not by being
/// copied into the rule's section.
fn enforced_md013_limit(dir: &std::path::Path) -> usize {
    let probe = dir.join("probe.md");
    std::fs::write(&probe, format!("{}word\n", "word ".repeat(100))).expect("failed to write probe");
    let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
        .args(["check", "--no-cache", "probe.md"])
        .current_dir(dir)
        .env("NO_COLOR", "1")
        .env("RUMDL_CACHE_DIR", dir.join(".cache"))
        .output()
        .expect("failed to run rumdl check");
    let text = strip_ansi(&String::from_utf8_lossy(&output.stdout));
    text.split_once("exceeds ")
        .and_then(|(_, tail)| tail.split_whitespace().next())
        .and_then(|n| n.parse().ok())
        .unwrap_or_else(|| panic!("a 500-character line must exceed any limit, but MD013 said nothing:\n{text}"))
}

/// `rumdl config` has to report the limit MD013 enforces, not the option's
/// static default.
///
/// `line-length` is spelled twice, once in `[global]` and once as an MD013
/// option, and MD013 measures against the global when it sets no option of its
/// own. Nothing structural ties the reporting path to the rule, so the two are
/// compared here directly: the number `rumdl config get` prints against the
/// number the rule puts in its own message.
///
/// Found by review after `[tool.rumdl]` keys stopped being copied into MD013's
/// section at parse time: the lint went on enforcing the global's value while
/// `rumdl config get MD013.line-length` answered 80.
#[test]
fn test_config_reports_the_line_length_md013_enforces() {
    // The rows differ in which of the two spellings wins, so a reporting path
    // that always answers one of them fails on the other.
    //
    // The expected value is stated as well as compared, so a matrix that stopped
    // discriminating - both sides answering 80 everywhere - fails rather than
    // agreeing with itself.
    let cases: &[(&str, &str, &str, usize)] = &[
        (
            "a global in .rumdl.toml",
            ".rumdl.toml",
            "[global]\nline-length = 101\n",
            101,
        ),
        (
            "a flat [tool.rumdl]",
            "pyproject.toml",
            "[tool.rumdl]\nline-length = 102\n",
            102,
        ),
        (
            "a nested [tool.rumdl.global]",
            "pyproject.toml",
            "[tool.rumdl.global]\nline-length = 103\n",
            103,
        ),
        ("MD013's own option", ".rumdl.toml", "[MD013]\nline-length = 104\n", 104),
        (
            "MD013's own option beside a global",
            ".rumdl.toml",
            "[global]\nline-length = 105\n\n[MD013]\nline-length = 106\n",
            106,
        ),
        // MD013's option holding the option's own default is indistinguishable
        // from an unset one, so the global still wins: the reported value has to
        // follow the rule rather than the file.
        (
            "MD013's option set to the option's default",
            ".rumdl.toml",
            "[global]\nline-length = 107\n\n[MD013]\nline-length = 80\n",
            107,
        ),
        ("neither", ".rumdl.toml", "[global]\ndisable = []\n", 80),
    ];

    for (label, config_name, body, expected) in cases {
        let dir = tempfile::tempdir().expect("failed to create temp dir");
        std::fs::write(dir.path().join(config_name), body).expect("failed to write config");

        let enforced = enforced_md013_limit(dir.path());
        assert_eq!(
            enforced, *expected,
            "with {label}, MD013 enforces {enforced} where this test expects {expected}. Either the \
             fixture no longer says what it means to say, or MD013's resolution of `line-length` \
             changed.\n--- config ({config_name}) ---\n{body}"
        );

        let reported = run_config(dir.path(), &["get", "MD013.line-length"]);
        let reported_value = reported
            .split_once('=')
            .and_then(|(_, tail)| tail.split_whitespace().next())
            .and_then(|n| n.parse::<usize>().ok())
            .unwrap_or_else(|| panic!("could not read a number out of: {reported}"));

        assert_eq!(
            reported_value, enforced,
            "with {label}, `rumdl config get MD013.line-length` reports {reported_value} while MD013 \
             enforces {enforced}. Report the limit the rule uses, through \
             MD013Config::from_document_config.\n\
             --- config ({config_name}) ---\n{body}\n--- reported ---\n{reported}"
        );

        // The full listing is a second reporting path over the same question.
        let listing = run_config(dir.path(), &[]);
        let md013 = section_of(&listing, "MD013");
        let printed = md013
            .lines()
            .find(|line| {
                line.trim_start().starts_with("line-length =") || line.trim_start().starts_with("line_length =")
            })
            .and_then(|line| line.split_once('='))
            .and_then(|(_, tail)| tail.split_whitespace().next())
            .and_then(|n| n.parse::<usize>().ok())
            .unwrap_or_else(|| panic!("`rumdl config` prints no line-length under [MD013]:\n{md013}"));

        assert_eq!(
            printed, enforced,
            "with {label}, `rumdl config` prints line-length = {printed} under [MD013] while MD013 \
             enforces {enforced}.\n--- config ({config_name}) ---\n{body}\n--- [MD013] ---\n{md013}"
        );
    }
}

/// The lines a named section owns, up to the next section header.
fn section_of(output: &str, name: &str) -> String {
    output
        .lines()
        .skip_while(|line| line.trim_end() != format!("[{name}]"))
        .skip(1)
        .take_while(|line| !line.trim_start().starts_with('['))
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn test_config_output_shows_every_global_key() {
    let dir = write_fixture();

    for (label, args) in [
        ("rumdl config", &[][..]),
        ("rumdl config --no-defaults", &["--no-defaults"]),
    ] {
        let output = run_config(dir.path(), args);
        let section = global_section(&output);
        let missing: Vec<String> = declared_global_keys()
            .into_iter()
            .filter(|key| !mentions_key(&section, key))
            .collect();
        assert!(
            missing.is_empty(),
            "`{label}` does not render these [global] keys: {missing:?}\n\
             Add them to the matching printer in src/formatter.rs.\n\n\
             --- output ---\n{output}"
        );
    }
}

/// Every line of `rumdl config` is a section header or one whole setting.
///
/// The `[code-block-tools]` sections are the one part of the output that is not
/// built a line at a time: they are serialized back to TOML and then labelled
/// line by line. A pretty renderer breaks an array over several lines, so a
/// two-element `lint` printed as `lint = [`, an indented element per line, and a
/// bare `]`, each with the provenance label repeated beside it.
#[test]
fn test_config_output_prints_one_whole_setting_per_line() {
    let dir = tempfile::tempdir().expect("failed to create temp dir");
    // Arrays of two or more: a one-element array renders inline either way, so a
    // fixture built from those cannot tell the two renderers apart.
    std::fs::write(
        dir.path().join(".rumdl.toml"),
        "[code-block-tools]\n\
         enabled = true\n\n\
         [code-block-tools.languages.python]\n\
         lint = [\"ruff:check\", \"ruff:format\"]\n\n\
         [code-block-tools.tools.ruff]\n\
         command = [\"ruff\", \"check\", \"--no-cache\", \"-\"]\n",
    )
    .expect("failed to write config");

    for args in [&[][..], &["--no-defaults"][..]] {
        let label = if args.is_empty() {
            "rumdl config"
        } else {
            "rumdl config --no-defaults"
        };
        let output = run_config(dir.path(), args);

        let split: Vec<&str> = output
            .lines()
            .map(|line| {
                // The provenance label is appended after padding. No setting's own
                // text contains `[from `, so the last one starts the label.
                let text = match line.rfind("[from ") {
                    Some(index) => &line[..index],
                    None => line,
                };
                text.trim()
            })
            .filter(|text| !text.is_empty() && !text.starts_with('#'))
            .collect();

        let fragments: Vec<&str> = split
            .iter()
            .filter(|text| {
                let is_header = text.starts_with('[') && text.ends_with(']');
                let is_setting = text.contains(" = ");
                !is_header && !is_setting
            })
            .copied()
            .collect();

        assert!(
            fragments.is_empty(),
            "`{label}` prints these lines, which are neither a section header nor a \
             `key = value` setting: {fragments:?}\n\
             A setting spanning several lines gets the provenance label repeated on each \
             of them; render it on one line.\n\n\
             --- output ---\n{output}"
        );

        // A mute split would report no fragments for any output at all.
        assert!(
            split.iter().any(|text| text.starts_with("lint = [\"ruff:check\"")),
            "`{label}` did not print the two-element array this test discriminates on.\n\n\
             --- output ---\n{output}"
        );
    }
}

/// The assertions above are only as good as the fixture: a section or key the
/// fixture leaves at its default cannot appear in `--no-defaults` output, so it
/// would fail for the wrong reason. This states the coverage separately, so the
/// failure names the fixture rather than the printer.
#[test]
fn test_fixture_sets_every_declared_section_and_global_key() {
    let fixture: toml::Value = toml::from_str(FULL_CONFIG).expect("FULL_CONFIG must be valid TOML");
    let fixture_table = fixture.as_table().expect("FULL_CONFIG is a table");

    let uncovered: Vec<String> = declared_sections()
        .into_iter()
        .filter(|section| !fixture_table.contains_key(section))
        .collect();
    assert!(
        uncovered.is_empty(),
        "FULL_CONFIG in this test leaves these sections at their defaults: {uncovered:?}\n\
         Set each to a non-default value, or the printer tests pass vacuously."
    );

    let fixture_global = fixture_table
        .get("global")
        .and_then(|g| g.as_table())
        .expect("FULL_CONFIG has a [global] section");
    let uncovered: Vec<String> = declared_global_keys()
        .into_iter()
        .filter(|key| !fixture_global.contains_key(key))
        .collect();
    assert!(
        uncovered.is_empty(),
        "FULL_CONFIG in this test leaves these [global] keys at their defaults: {uncovered:?}\n\
         Set each to a non-default value, or `--no-defaults` has nothing to print for them."
    );
}

#[test]
fn explicit_export_keeps_sections_and_rule_severity() {
    let dir = tempfile::tempdir().unwrap();
    let config = format!("{FULL_CONFIG}\nseverity = \"error\"\n[MD001]\nseverity = \"warning\"\n");
    std::fs::write(dir.path().join(".rumdl.toml"), &config).unwrap();
    for format in ["json", "toml"] {
        let output = run_config(dir.path(), &["--no-defaults", "--output", format]);
        let data: serde_json::Value = if format == "json" {
            serde_json::from_str(&output).unwrap()
        } else {
            toml::from_str(&output).unwrap()
        };
        assert_eq!(data["global"]["extend-enable"], serde_json::json!(["MD046"]));
        assert_eq!(data["global"]["extend-disable"], serde_json::json!(["MD012"]));
        assert_eq!(data["per-file-ignores"]["CHANGELOG.md"], serde_json::json!(["MD024"]));
        assert_eq!(data["per-file-flavor"]["docs/**/*.md"], "mkdocs");
        assert_eq!(data["code-block-tools"]["enabled"], true);
        assert_eq!(data["code-block-tools"]["timeout"], 4321);
        assert_eq!(
            data["code-block-tools"]["languages"]["python"]["lint"],
            serde_json::json!(["ruff:check"])
        );
        assert_eq!(data["MD007"]["indent"], 3);
        assert_eq!(data["MD007"]["severity"], "error");
        assert_eq!(data["MD001"]["severity"], "warning");
    }
}

#[test]
fn explicit_export_omits_defaults_and_preserves_order_and_explicit_empty_enable() {
    let dir = tempfile::tempdir().unwrap();
    let config = r#"
[global]
enable = []
disable = []
flavor = "standard"
[MD012]
enabled = false
[per-file-flavor]
"docs/legacy/**" = "standard"
"docs/**" = "mkdocs"
"#;
    std::fs::write(dir.path().join(".rumdl.toml"), config).unwrap();
    for format in ["json", "toml"] {
        let output = run_config(dir.path(), &["--no-defaults", "--output", format]);
        assert!(!output.contains("line-length"), "{output}");
        assert!(!output.contains("code-block-tools"), "{output}");
        assert!(output.find("docs/legacy/**").unwrap() < output.find("docs/**").unwrap());
        let data: serde_json::Value = if format == "json" {
            serde_json::from_str(&output).unwrap()
        } else {
            toml::from_str(&output).unwrap()
        };
        assert_eq!(
            data["global"],
            serde_json::json!({"enable":[],"disable":[],"flavor":"standard"})
        );
        assert_eq!(data["MD012"], serde_json::json!({"enabled": false}));
    }
}

#[test]
fn explicit_export_keeps_extended_rules_active_when_reloaded() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("input.md"), "# Hello\n\n\nText\n").unwrap();
    std::fs::write(
        dir.path().join("source.toml"),
        "[global]\nenable = ['MD009']\nextend-enable = ['MD012']\n",
    )
    .unwrap();
    let exported = run_config(
        dir.path(),
        &["--config", "source.toml", "--no-defaults", "--output", "toml"],
    );
    std::fs::write(dir.path().join("export.toml"), exported).unwrap();
    for config in ["source.toml", "export.toml"] {
        let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
            .args(["check", "--no-cache", "--config", config, "input.md"])
            .current_dir(dir.path())
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1), "MD012 must remain active with {config}");
        assert!(String::from_utf8_lossy(&output.stdout).contains("[MD012]"));
    }
}

#[test]
fn explicit_severity_is_visible_in_text() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join(".rumdl.toml"), "[MD001]\nseverity = 'error'\n").unwrap();
    for args in [&["--no-defaults"][..], &[]] {
        let output = run_config(dir.path(), args);
        assert!(
            output.contains("[MD001]\nseverity = \"error\""),
            "missing severity for {args:?}"
        );
    }
}

#[test]
fn config_get_machine_output_uses_typed_values_and_distinguishes_unset() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join(".rumdl.toml"),
        "[global]\nline-length = 111\n[MD007]\nseverity = 'info'\nindent = 3\n",
    )
    .unwrap();
    let json = |key| {
        serde_json::from_str::<serde_json::Value>(&run_config(dir.path(), &["--output", "json", "get", key])).unwrap()
    };
    assert_eq!(json("line-length.line_length"), 111);
    assert_eq!(json("MD007.indent"), 3);
    assert_eq!(json("MD007.severity"), "info");
    assert_eq!(json("MD001.severity"), serde_json::Value::Null);
    assert_eq!(json("ul-indent")["indent"], 3);
    assert_eq!(json("global")["line-length"], 111);
    let toml = run_config(dir.path(), &["--output", "toml", "get", "ul-indent.indent"]);
    let table: toml::Table = toml::from_str(&toml).unwrap();
    assert_eq!(table["MD007"]["indent"].as_integer(), Some(3));
}

#[test]
fn toml_rule_queries_do_not_disable_a_globally_selected_rule() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(".rumdl.toml");
    let global = "[global]\nenable = ['MD060']\n";
    std::fs::write(&path, format!("{global}[MD060]\nstyle = 'aligned'\n")).unwrap();
    std::fs::write(
        dir.path().join("input.md"),
        "| A | Long heading |\n| --- | --- |\n| long text | B |\n",
    )
    .unwrap();
    let check = || {
        let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
            .current_dir(dir.path())
            .args(["check", "--no-cache", "input.md"])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1), "MD060 must remain active");
        assert!(String::from_utf8_lossy(&output.stdout).contains("[MD060]"));
    };
    check();
    let query = || run_config(dir.path(), &["--output", "toml", "get", "MD060"]);
    assert_eq!(
        run_config(dir.path(), &["--output", "json", "get", "MD060.enabled"]),
        "null\n"
    );
    assert_eq!(
        run_config(dir.path(), &["--defaults", "--output", "json", "get", "MD060.enabled"]),
        "false\n"
    );
    std::fs::write(&path, format!("{global}{}", query())).unwrap();
    check();
    std::fs::write(&path, "[MD060]\nenabled = false\n").unwrap();
    assert!(query().contains("enabled = false"));
}

#[test]
fn config_get_warns_when_an_inline_override_was_rejected() {
    let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
        .args([
            "config",
            "--isolated",
            "--config",
            "MD012.severity='error'",
            "--config",
            "MD012.severity='bad'",
            "--output",
            "json",
            "get",
            "MD012.severity",
        ])
        .output()
        .unwrap();
    assert!(output.status.success());
    assert_eq!(serde_json::from_slice::<String>(&output.stdout).unwrap(), "error");
    assert!(String::from_utf8_lossy(&output.stderr).contains("MD012.severity"));
}

#[test]
fn inline_severity_reaches_queries_and_overrides_a_file_on_export() {
    let dir = tempfile::tempdir().unwrap();
    let flags = ["--config", "MD012.severity='error'", "--no-defaults"];
    let get = |args: &[&str]| run_config(dir.path(), &[&flags[..], args].concat());
    assert_eq!(get(&["--output", "json", "get", "MD012.severity"]), "\"error\"\n");
    std::fs::write(dir.path().join(".rumdl.toml"), "[MD012]\nseverity = 'info'\n").unwrap();
    assert_eq!(
        get(&["get", "MD012.severity"]),
        "MD012.severity = \"error\" [from CLI]\n"
    );
    let section: serde_json::Value = serde_json::from_str(&get(&["--output", "json", "get", "MD012"])).unwrap();
    assert_eq!(section, serde_json::json!({"severity":"error"}));
    let config: toml::Table = toml::from_str(&get(&["--output", "toml"])).unwrap();
    assert_eq!(config["MD012"]["severity"].as_str(), Some("error"));
}

#[test]
fn inline_severity_changes_the_diagnostic_and_invalid_values_keep_the_file_setting() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join(".rumdl.toml"), "[MD012]\nseverity = 'info'\n").unwrap();
    std::fs::write(dir.path().join("input.md"), "# Title\n\n\nText.\n").unwrap();
    for (value, expected) in [("error", "error"), ("bogus", "info")] {
        let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
            .current_dir(dir.path())
            .args([
                "check",
                "--no-cache",
                "--config",
                &format!("MD012.severity='{value}'"),
                "--output-format",
                "json",
                "input.md",
            ])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1));
        let diagnostics: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(diagnostics[0]["rule"], "MD012");
        assert_eq!(diagnostics[0]["severity"], expected);
        if value == "bogus" {
            assert!(String::from_utf8_lossy(&output.stderr).contains("MD012.severity"));
        }
    }
}

#[test]
fn config_get_no_defaults_shows_the_explicit_settings_before_inheritance() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join(".rumdl.toml"),
        "[global]\ndisable = ['MD033']\nline-length = 111\n[MD012]\nenabled = false\n[MD013]\nfrontmatter = true\n",
    )
    .unwrap();
    let get = |key| {
        let output = run_config(dir.path(), &["--no-defaults", "--output", "json", "get", key]);
        serde_json::from_str::<serde_json::Value>(&output).unwrap()
    };
    assert_eq!(get("global.disable"), serde_json::json!(["MD033"]));
    assert_eq!(get("MD013"), serde_json::json!({"frontmatter": true}));
    assert_eq!(get("MD013.front_matter"), true);
    assert_eq!(get("MD012.enabled"), false);
    assert_eq!(
        run_config(dir.path(), &["--output", "json", "get", "MD013.line-length"]),
        "111\n"
    );
}

#[test]
fn config_get_rejects_unknown_and_unrepresentable_keys_without_output() {
    for (options, key, message) in [
        (
            &["--config", "MD007.no-such-key=12", "--output", "json"][..],
            "MD007.no-such-key",
            "Unknown config key",
        ),
        (&["--output", "toml"][..], "MD001.severity", "unset"),
        (
            &["--no-defaults", "--output", "json"][..],
            "MD007.indent",
            "No explicit value",
        ),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
            .args(["config", "--isolated"])
            .args(options)
            .args(["get", key])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2), "{key} should be rejected");
        assert!(output.stdout.is_empty(), "{key}");
        assert!(String::from_utf8_lossy(&output.stderr).contains(message), "{key}");
    }
}

#[test]
fn config_get_respects_defaults_and_isolation() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join(".rumdl.toml"),
        "[global]\ndisable = ['MD033']\n[MD013]\nline-length = 111\n",
    )
    .unwrap();
    let get = |args: &[&str]| run_config(dir.path(), args);
    assert!(get(&["get", "global"]).contains("global.disable = [\"MD033\"]"));
    assert_eq!(
        get(&["--isolated", "get", "global.disable"]),
        "global.disable = [] [from default]\n"
    );
    assert_eq!(
        get(&[
            "--defaults",
            "--config",
            "MD013.line-length=101",
            "get",
            "MD013.line-length"
        ]),
        "MD013.line-length = 80 [from default]\n"
    );
    assert_eq!(
        get(&["--defaults", "--output", "json", "get", "MD013.line-length"]),
        "80\n"
    );
    let explicit = get(&["--no-defaults", "--output", "json", "get", "MD013"]);
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&explicit).unwrap(),
        serde_json::json!({"line-length":111})
    );
}

#[test]
fn toml_rule_sections_preserve_implicit_behavior_on_reload() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(".rumdl.toml");
    for (rule, settings, markdown, expected) in [
        (
            "MD007",
            "indent = 4",
            "- first\n    - child\n\n1. second\n   - child\n",
            0,
        ),
        ("MD051", "", "# Test--Double\n\n[link](#test-double)\n", 0),
        ("MD080", "", "# Test--Double\n\n# Test-Double\n", 1),
    ] {
        let flavor = if rule == "MD007" { "" } else { "flavor = 'mkdocs'\n" };
        let global = format!("[global]\nenable = ['{rule}']\n{flavor}");
        std::fs::write(&path, format!("{global}[{rule}]\n{settings}\n")).unwrap();
        std::fs::write(dir.path().join("input.md"), markdown).unwrap();
        let check = || {
            let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
                .current_dir(dir.path())
                .args(["check", "--no-cache", "input.md"])
                .output()
                .unwrap();
            assert_eq!(output.status.code(), Some(expected), "{rule}: {output:?}");
            assert_eq!(String::from_utf8_lossy(&output.stdout).contains(rule), expected == 1);
        };
        check();
        let export = run_config(dir.path(), &["--output", "toml", "get", rule]);
        std::fs::write(&path, format!("{global}{export}")).unwrap();
        check();
        assert_eq!(
            export.parse::<toml::Table>().unwrap()[rule].as_table().unwrap(),
            &settings.parse::<toml::Table>().unwrap()
        );
    }
}

#[test]
fn config_get_published_defaults_preserve_inheritance() {
    let dir = tempfile::tempdir().unwrap();
    let section = run_config(dir.path(), &["--defaults", "--output", "toml", "get", "MD073"]);
    let table = section.parse::<toml::Table>().unwrap();
    assert_eq!(table["MD073"]["enabled"].as_bool(), Some(false));
    assert!(table["MD073"].get("indent").is_none());
}

#[test]
fn config_get_resolves_contextual_options_without_pinning_them() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(".rumdl.toml");
    let get = |key| run_config(dir.path(), &["--output", "json", "get", key]);
    std::fs::write(&path, "[MD007]\nindent = 4\n").unwrap();
    assert_eq!(get("MD007.style"), "null\n");
    assert!(run_config(dir.path(), &["get", "MD007.style"]).contains("parent"));
    std::fs::write(&path, "[global]\nflavor = 'mkdocs'\n[MD007]\nindent = 2\n").unwrap();
    assert_eq!(get("MD007.style"), "null\n");
    assert_eq!(get("MD007.indent"), "4\n");
    assert_eq!(get("MD051.anchor-style"), "\"python-markdown\"\n");
    assert_eq!(get("MD080.anchor-style"), "\"python-markdown\"\n");
    std::fs::write(&path, "[global]\nflavor = 'mkdocs'\n[MD051]\nanchor-style = 'github'\n").unwrap();
    assert_eq!(get("MD051.anchor-style"), "\"github\"\n");
}

#[test]
fn config_get_default_activation_uses_the_rule_registry() {
    let dir = tempfile::tempdir().unwrap();
    let opt_in = rumdl_lib::rules::opt_in_rules();
    for rule in ["MD001", "MD060", "MD080"] {
        let key = format!("{rule}.enabled");
        let value = run_config(dir.path(), &["--defaults", "--output", "json", "get", &key]);
        assert_eq!(value.trim(), (!opt_in.contains(rule)).to_string());
        assert_eq!(
            run_config(dir.path(), &["--isolated", "--output", "json", "get", &key]),
            "null\n"
        );
    }
}

#[test]
fn config_get_reports_flavor_requirements_and_keeps_raw_settings() {
    let dir = tempfile::tempdir().unwrap();
    for (flavor, key, configured, enforced) in [
        ("mdg", "MD003.style", "setext", "atx"),
        ("mdg", "MD026.punctuation", ":!", "!"),
        ("mdg", "MD046.style", "indented", "fenced"),
        ("mdx", "MD046.style", "indented", "fenced"),
        ("mdg", "MD048.style", "tilde", "backtick"),
        ("mdg", "MD055.style", "leading_only", "leading_and_trailing"),
    ] {
        let (rule, field) = key.split_once('.').unwrap();
        std::fs::write(
            dir.path().join(".rumdl.toml"),
            format!("[global]\nflavor='{flavor}'\n[{rule}]\n{field}='{configured}'\n"),
        )
        .unwrap();
        let query = |args: &[&str]| run_config(dir.path(), args);
        assert_eq!(
            query(&["--output", "json", "get", key]).trim(),
            format!("\"{enforced}\""),
            "{key}"
        );
        let table: toml::Table = query(&["--output", "toml", "get", key]).parse().unwrap();
        assert_eq!(table[rule][field].as_str(), Some(enforced));
        assert_eq!(
            query(&["--no-defaults", "--output", "json", "get", key]).trim(),
            format!("\"{configured}\"")
        );
    }
}

#[test]
fn config_get_invalid_rule_does_not_return_an_ignored_value() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join(".rumdl.toml"),
        "[MD007]\nindent=0\n[MD048]\nstyle='invalid'\n[MD004]\nstyle='invalid'\n[MD049]\nstyle='invalid'\n[MD076]\nallow-loose-continuation=12\n",
    )
    .unwrap();
    for (format, key) in [
        ("json", "MD007.indent"),
        ("toml", "MD007.indent"),
        ("json", "MD048"),
        ("json", "MD004.style"),
        ("json", "MD049.style"),
        ("json", "MD076.allow-loose-continuation"),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
            .current_dir(dir.path())
            .args(["config", "--output", format, "get", key])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2), "{output:?}");
        assert!(output.stdout.is_empty());
        assert!(String::from_utf8_lossy(&output.stderr).contains(&key[..5]));
    }
    assert_eq!(
        run_config(
            dir.path(),
            &["--no-defaults", "--output", "json", "get", "MD007.indent"]
        ),
        "0\n"
    );
    assert_eq!(
        run_config(dir.path(), &["--output", "json", "get", "MD013.line-length"]),
        "80\n"
    );
}

#[test]
fn config_get_mkdocs_implicit_style_is_parent_dependent() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join(".rumdl.toml");
    let settings = "[global]\nflavor='mkdocs'\nenable=['MD007']\n[MD007]\nindent=6\n";
    std::fs::write(&file, settings).unwrap();
    std::fs::write(dir.path().join("list.md"), "1. first\n    - child\n").unwrap();
    let check = || {
        Command::new(env!("CARGO_BIN_EXE_rumdl"))
            .current_dir(dir.path())
            .args(["check", "--no-cache", "list.md"])
            .output()
            .unwrap()
            .status
            .code()
    };
    assert_eq!(check(), Some(0));
    let query = || run_config(dir.path(), &["--output", "json", "get", "MD007.style"]);
    assert_eq!(query(), "null\n");
    std::fs::write(&file, format!("{settings}style='fixed'\n")).unwrap();
    assert_eq!(query(), "\"fixed\"\n");
    assert_eq!(check(), Some(1));
}

#[test]
fn config_get_uses_the_values_parsed_by_non_serde_rules() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join(".rumdl.toml"),
        "[MD073]\nmin-level=0\nmax-level=12\nrequired-over-lines=-5\nrequired-over-headings=-2\n",
    )
    .unwrap();
    let get = |key| run_config(dir.path(), &["--output", "json", "get", key]);
    assert_eq!(get("MD073.min-level"), "1\n");
    assert_eq!(get("MD073.max-level"), "6\n");
    assert_eq!(get("MD073.required-over-lines"), "0\n");
    assert_eq!(get("MD073.required-over-headings"), "0\n");
    for (key, value) in [
        ("MD073.max-level", "'invalid'"),
        ("MD073.required-over-lines", "'invalid'"),
        ("MD073.required-over-headings", "'invalid'"),
        ("MD001.enabled", "'yes'"),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
            .current_dir(dir.path())
            .args([
                "config",
                "--isolated",
                "--config",
                &format!("{key}={value}"),
                "--output",
                "json",
                "get",
                key,
            ])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2), "{output:?}");
        assert!(output.stdout.is_empty());
        assert!(String::from_utf8_lossy(&output.stderr).contains(key));
    }
}

#[test]
fn config_get_inherits_line_limits_and_distinguishes_explicit_zero() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(".rumdl.toml");
    let get = |key| run_config(dir.path(), &["--output", "json", "get", key]);
    std::fs::write(&path, "[global]\nline-length=10\n[MD013]\ntables=true\n").unwrap();
    for field in [
        "MD013.heading-line-length",
        "MD013.code-block-line-length",
        "MD060.max-width",
    ] {
        assert_eq!(get(field), "10\n", "{field}");
        assert!(run_config(dir.path(), &["get", field]).contains("10 [from project config]"));
    }
    std::fs::write(
        &path,
        "[MD013]\nline-length=20\nheading-line-length=0\ntables=true\n[MD060]\nmax-width=0\n",
    )
    .unwrap();
    assert_eq!(get("MD013.heading-line-length"), "0\n");
    assert_eq!(get("MD013.code-block-line-length"), "20\n");
    assert_eq!(get("MD060.max-width"), "20\n");
    let raw = run_config(dir.path(), &["--output", "toml", "get", "MD060"]);
    assert_eq!(
        raw.parse::<toml::Table>().unwrap()["MD060"]["max-width"].as_integer(),
        Some(0)
    );
    std::fs::write(&path, "[MD013]\ntables=false\n[MD060]\nmax-width=72\n").unwrap();
    assert_eq!(get("MD060.max-width"), "72\n");
}

#[test]
fn config_get_flavor_and_table_options_respect_explicit_overrides() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(".rumdl.toml");
    let get = |key| run_config(dir.path(), &["--output", "json", "get", key]);
    std::fs::write(
        &path,
        "[global]\nflavor='obsidian'\n[MD060]\ncolumn-align='right'\nstyle='tight'\n[MD033]\nallowed-elements=['br']\n",
    )
    .unwrap();
    assert_eq!(get("MD018.tags"), "true\n");
    assert_eq!(get("MD060.column-align-header"), "\"right\"\n");
    assert_eq!(get("MD060.column-align-body"), "\"right\"\n");
    assert_eq!(get("MD060.pad-width"), "0\n");
    assert_eq!(
        serde_json::from_str::<Vec<String>>(&get("MD033.table-allowed-elements")).unwrap(),
        ["br"]
    );
    std::fs::write(&path, "[global]\nflavor='obsidian'\n[MD018]\ntags=false\n[MD060]\ncolumn-align='center'\ncolumn-align-header='left'\n[MD033]\nallowed-elements=['br']\ntable-allowed-elements=[]\n").unwrap();
    assert_eq!(get("MD018.tags"), "false\n");
    assert_eq!(get("MD060.column-align-header"), "\"left\"\n");
    assert_eq!(get("MD060.column-align-body"), "\"center\"\n");
    assert_eq!(get("MD033.table-allowed-elements"), "[]\n");
}

#[test]
fn config_get_explains_unlimited_and_item_dependent_values() {
    let dir = tempfile::tempdir().unwrap();
    for (settings, key, reason) in [
        ("[global]\nflavor='mkdocs'\n[MD077]\nindent=2\n", "MD077.indent", "four"),
        ("[MD013]\ntables=false\n", "MD060.max-width", "unlimited"),
        ("[MD013]\ntables=true\nline-length=0\n", "MD060.max-width", "unlimited"),
        (
            "[global]\ndisable=['MD013']\n[MD013]\ntables=true\n",
            "MD060.max-width",
            "unlimited",
        ),
    ] {
        std::fs::write(dir.path().join(".rumdl.toml"), settings).unwrap();
        for (format, code, stdout) in [("json", 0, "null\n"), ("toml", 2, "")] {
            let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
                .current_dir(dir.path())
                .args(["config", "--output", format, "get", key])
                .output()
                .unwrap();
            assert_eq!(output.status.code(), Some(code), "{output:?}");
            assert_eq!(output.stdout, stdout.as_bytes());
            assert!(String::from_utf8_lossy(&output.stderr).contains(reason), "{output:?}");
        }
        assert!(run_config(dir.path(), &["get", key]).contains(reason));
    }
}

#[test]
fn config_json_rejects_non_finite_values_including_nested_exports() {
    let dir = tempfile::tempdir().unwrap();
    for invalid in ["nan", "+inf", "-inf", "[{nested=[nan]}]"] {
        std::fs::write(
            dir.path().join(".rumdl.toml"),
            format!("[MD013]\nline-length={invalid}\n"),
        )
        .unwrap();
        for args in [
            &[][..],
            &["--no-defaults"],
            &["--no-defaults", "get", "MD013"],
            &["--no-defaults", "get", "MD013.line-length"],
        ] {
            let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
                .current_dir(dir.path())
                .args(["config", "--output", "json"])
                .args(args)
                .output()
                .unwrap();
            assert_eq!(output.status.code(), Some(2), "{output:?}");
            assert!(output.stdout.is_empty());
            assert!(String::from_utf8_lossy(&output.stderr).contains("JSON"));
        }
        let raw = run_config(dir.path(), &["--no-defaults", "--output", "toml"]);
        assert!(raw.contains(if invalid.contains("nan") { "nan" } else { "inf" }));
    }
}

#[test]
fn config_get_keeps_independent_settings_when_one_option_is_invalid() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(".rumdl.toml");
    std::fs::write(
        &path,
        "[MD036]\nfix=true\nheading-level=9\n[MD007]\nindent=0\nenabled=true\nseverity='info'\n",
    )
    .unwrap();
    let get = |key| run_config(dir.path(), &["--output", "json", "get", key]);
    assert_eq!(get("MD036.fix"), "true\n");
    assert_eq!(get("MD036.heading-level"), "2\n");
    assert_eq!(get("MD007.severity"), "\"info\"\n");
    assert_eq!(get("MD007.enabled"), "true\n");
    assert!(run_config(dir.path(), &["get", "MD036"]).contains("heading-level = 2 [from default]"));
    assert_eq!(
        run_config(
            dir.path(),
            &["--no-defaults", "--output", "json", "get", "MD036.heading-level"]
        ),
        "9\n"
    );
}

#[test]
fn config_get_reports_ignored_regexes_without_echoing_patterns() {
    let dir = tempfile::tempdir().unwrap();
    for (rule, key) in [
        ("MD001", "front-matter-title-pattern"),
        ("MD025", "front-matter-title"),
        ("MD041", "front-matter-title-pattern"),
        ("MD041", "front-matter-title"),
        ("MD051", "ignored-pattern"),
        ("MD057", "ignore-patterns"),
    ] {
        let pattern = if rule == "MD057" {
            "['valid', 'hidden[']"
        } else {
            "'hidden['"
        };
        let field = format!("{rule}.{key}");
        std::fs::write(dir.path().join(".rumdl.toml"), format!("[{rule}]\n{key}={pattern}\n")).unwrap();
        for query in [rule, field.as_str()] {
            let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
                .current_dir(dir.path())
                .args(["config", "--output", "json", "get", query])
                .output()
                .unwrap();
            assert_eq!(output.status.code(), Some(2), "{field}: {output:?}");
            assert!(output.stdout.is_empty());
            let error = String::from_utf8_lossy(&output.stderr);
            assert!(
                error.contains(&field) && error.contains("ignore") && !error.contains("hidden"),
                "{error}"
            );
        }
        assert!(run_config(dir.path(), &["--no-defaults", "--output", "json", "get", &field]).contains("hidden["));
        assert_eq!(
            run_config(dir.path(), &["--output", "json", "get", &format!("{rule}.severity")]),
            "null\n"
        );
    }
    std::fs::write(
        dir.path().join(".rumdl.toml"),
        "[MD041]\nfront-matter-title='page_title'\n",
    )
    .unwrap();
    assert_eq!(
        run_config(dir.path(), &["--output", "json", "get", "MD041.front-matter-title"]),
        "\"page_title\"\n"
    );
}

#[test]
fn config_get_explains_implicit_standard_list_continuation_indent() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(".rumdl.toml");
    std::fs::write(&path, "[MD077]\nstyle='aligned'\n").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
        .current_dir(dir.path())
        .args(["config", "--output", "json", "get", "MD077.indent"])
        .output()
        .unwrap();
    assert!(output.status.success());
    assert_eq!(output.stdout, b"null\n");
    let reason = String::from_utf8_lossy(&output.stderr);
    assert!(reason.contains("list item") && !reason.contains("four"), "{reason}");
    std::fs::write(&path, "[MD077]\nindent=2\n").unwrap();
    assert_eq!(
        run_config(dir.path(), &["--output", "json", "get", "MD077.indent"]),
        "2\n"
    );
}

#[test]
fn config_get_raw_sections_preserve_unknown_options_with_a_warning() {
    for format in ["toml", "json"] {
        let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
            .args([
                "config",
                "--isolated",
                "--config",
                "MD013.line-lenght=42",
                "--no-defaults",
                "--output",
                format,
                "get",
                "MD013",
            ])
            .output()
            .unwrap();
        assert!(output.status.success());
        assert!(String::from_utf8_lossy(&output.stderr).contains("line-lenght"));
        if format == "toml" {
            let table: toml::Table = toml::from_str(&String::from_utf8(output.stdout).unwrap()).unwrap();
            assert_eq!(table["MD013"]["line-lenght"].as_integer(), Some(42));
        } else {
            assert_eq!(
                serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap(),
                serde_json::json!({"line-lenght":42})
            );
        }
    }
}

#[test]
fn config_get_uses_normalized_styles_and_empty_title_pattern_semantics() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(".rumdl.toml");
    std::fs::write(
        &path,
        "[MD001]\nfront-matter-title-pattern=''\n[MD007]\nstyle='text-aligned'\nindent=4\n",
    )
    .unwrap();
    let get = |key| run_config(dir.path(), &["--output", "json", "get", key]);
    let raw = |key| run_config(dir.path(), &["--no-defaults", "--output", "json", "get", key]);
    assert_eq!(get("MD001.front-matter-title-pattern"), "null\n");
    assert_eq!(raw("MD001.front-matter-title-pattern"), "\"\"\n");
    assert_eq!(get("MD007.indent"), "null\n");
    assert_eq!(raw("MD007.indent"), "4\n");
    assert!(run_config(dir.path(), &["get", "MD007.indent"]).contains("parent"));
    std::fs::write(&path,"[global]\nflavor='mkdocs'\n[MD049]\nstyle='Asterisk'\n[MD001]\nfront-matter-title-pattern='^id:'\n[MD007]\nstyle='text-aligned'\nindent=5\n").unwrap();
    assert_eq!(get("MD007.indent"), "5\n");
    assert_eq!(get("MD049.style"), "\"asterisk\"\n");
    assert_eq!(get("MD001.front-matter-title-pattern"), "\"^id:\"\n");
}

#[test]
fn config_get_rejects_boundaries_lint_cannot_apply() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(".rumdl.toml");
    let settings = |source, deny| format!("[[MD102.boundaries]]\nsource=['{source}']\ndeny={deny}\n");
    for cfg in [settings("docs/**", "[]"), settings("hidden[", "['other/**']")] {
        std::fs::write(&path, cfg).unwrap();
        for key in ["MD102", "MD102.boundaries"] {
            let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
                .current_dir(dir.path())
                .args(["config", "--output", "json", "get", key])
                .output()
                .unwrap();
            assert_eq!(output.status.code(), Some(2), "{output:?}");
            assert!(output.stdout.is_empty());
            let err = String::from_utf8_lossy(&output.stderr);
            assert!(
                err.contains("MD102") && err.contains("boundary 1") && !err.contains("hidden"),
                "{err}"
            );
        }
        let raw = run_config(
            dir.path(),
            &["--no-defaults", "--output", "json", "get", "MD102.boundaries"],
        );
        assert!(raw.contains("source"));
    }
    std::fs::write(&path, settings("docs/**", "['other/**']")).unwrap();
    assert!(run_config(dir.path(), &["--output", "json", "get", "MD102.boundaries"]).contains("other/**"));
}

#[test]
fn config_get_unlimited_main_limit_disables_explicit_context_limits() {
    let dir = tempfile::tempdir().unwrap();
    for limit in [0, 80] {
        std::fs::write(
            dir.path().join(".rumdl.toml"),
            format!("[MD013]\nline-length={limit}\nheading-line-length=10\ncode-block-line-length=10\n"),
        )
        .unwrap();
        for key in ["MD013.heading-line-length", "MD013.code-block-line-length"] {
            assert_eq!(
                run_config(dir.path(), &["--output", "json", "get", key]),
                if limit == 0 { "0\n" } else { "10\n" }
            );
            assert_eq!(
                run_config(dir.path(), &["--no-defaults", "--output", "json", "get", key]),
                "10\n"
            );
        }
    }
}

#[test]
fn config_get_hard_break_style_respects_flavor() {
    let dir = tempfile::tempdir().unwrap();
    for (flavor, style) in [("mkdocs", "preserve"), ("standard", "backslash")] {
        std::fs::write(
            dir.path().join(".rumdl.toml"),
            format!("[global]\nflavor='{flavor}'\n[MD009]\nhard-break-style='backslash'\n"),
        )
        .unwrap();
        let key = "MD009.hard-break-style";
        assert_eq!(
            run_config(dir.path(), &["--output", "json", "get", key]),
            format!("\"{style}\"\n")
        );
        assert_eq!(
            run_config(dir.path(), &["--no-defaults", "--output", "json", "get", key]),
            "\"backslash\"\n"
        );
    }
}

#[test]
fn config_get_validates_only_requested_fence_language_settings() {
    let dir = tempfile::tempdir().unwrap();
    for (field, invalid, valid, other) in [
        (
            "preferred-aliases",
            "{Python='ruby'}",
            "{Python='python'}",
            "custom-languages",
        ),
        (
            "custom-languages",
            "['no match']",
            "['local-lang']",
            "preferred-aliases",
        ),
    ] {
        let path = dir.path().join(".rumdl.toml");
        let key = format!("MD040.{field}");
        std::fs::write(&path, format!("[MD040]\n{field}={invalid}\nseverity='info'\n")).unwrap();
        for target in ["MD040", &key] {
            let proc = Command::new(env!("CARGO_BIN_EXE_rumdl"))
                .current_dir(dir.path())
                .args(["config", "--output", "json", "get", target])
                .output()
                .unwrap();
            assert_eq!(proc.status.code(), Some(2), "{proc:?}");
            assert!(proc.stdout.is_empty());
            let err = String::from_utf8_lossy(&proc.stderr);
            assert!(
                err.contains(field) && !err.contains("ruby") && !err.contains("no match"),
                "{err}"
            );
        }
        run_config(dir.path(), &["--output", "json", "get", &format!("MD040.{other}")]);
        assert_eq!(
            run_config(dir.path(), &["--output", "json", "get", "MD040.severity"]),
            "\"info\"\n"
        );
        run_config(dir.path(), &["--no-defaults", "--output", "json", "get", &key]);
        std::fs::write(&path, format!("[MD040]\n{field}={valid}\n")).unwrap();
        run_config(dir.path(), &["--output", "json", "get", &key]);
    }
}

#[test]
fn config_get_explicit_listing_omits_inherited_rule_settings() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join(".rumdl.toml"),
        "[global]\nline-length=111\n[MD007]\nindent=4\n[MD073]\nseverity='info'\n[MD013]\nseverity='info'\n",
    )
    .unwrap();
    let explicit = run_config(dir.path(), &["--no-defaults"]);
    let effective = run_config(dir.path(), &[]);
    for (section, setting) in [("MD073", "indent = 4"), ("MD013", "line-length = 111")] {
        assert!(section_of(&effective, section).contains(setting));
        let raw = section_of(&explicit, section);
        assert!(raw.contains("severity") && !raw.contains(setting), "{raw}");
    }
}

#[test]
fn config_get_warns_when_a_style_falls_back_to_default() {
    for (rule, key, spelling, fallback) in [
        ("MD036", "heading-style", "setext", true),
        ("MD036", "heading-style", "atx", false),
        ("MD049", "style", " Asterisk ", false),
        ("MD049", "style", "Consistent", false),
        ("MD076", "style", "tight", false),
    ] {
        let field = format!("{rule}.{key}");
        for format in ["text", "json"] {
            let mut command = Command::new(env!("CARGO_BIN_EXE_rumdl"));
            command.args(["config", "--isolated", "--config", &format!("{field}='{spelling}'")]);
            if format == "json" {
                command.args(["--output", "json"]);
            }
            let proc = command.args(["get", &field]).output().unwrap();
            assert!(proc.status.success(), "{proc:?}");
            assert_eq!(
                String::from_utf8_lossy(&proc.stderr).contains("falls back"),
                fallback,
                "{proc:?}"
            );
            if format == "text" {
                assert_eq!(
                    String::from_utf8_lossy(&proc.stdout).contains("[from default]"),
                    fallback,
                    "{proc:?}"
                );
            }
        }
    }
}

#[test]
fn config_get_checks_dependencies_only_when_inheriting() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(".rumdl.toml");
    for (input, key, override_setting, expected, other) in [
        (
            "[MD013]\ntables=true\nline-length='bad'\n[MD060]\n",
            "MD060.max-width",
            "max-width=90",
            "90",
            "MD060.style",
        ),
        (
            "[MD007]\nindent='bad'\n[MD073]\n",
            "MD073.indent",
            "indent=3",
            "3",
            "MD073.min-level",
        ),
    ] {
        std::fs::write(&path, input).unwrap();
        let section = key.split_once('.').unwrap().0;
        for target in [section, key] {
            let proc = Command::new(env!("CARGO_BIN_EXE_rumdl"))
                .current_dir(dir.path())
                .args(["config", "--output", "json", "get", target])
                .output()
                .unwrap();
            assert_eq!(proc.status.code(), Some(2), "{proc:?}");
            assert!(proc.stdout.is_empty());
            assert!(String::from_utf8_lossy(&proc.stderr).contains(key), "{proc:?}");
        }
        run_config(dir.path(), &["--output", "json", "get", other]);
        let raw = run_config(dir.path(), &["--no-defaults", "--output", "json", "get", section]);
        assert_eq!(raw.trim(), "{}");
        std::fs::write(&path, format!("{input}{override_setting}\n")).unwrap();
        assert_eq!(
            run_config(dir.path(), &["--output", "json", "get", key]).trim(),
            expected
        );
    }
    std::fs::write(
        &path,
        "[global]\ndisable=['MD013']\n[MD013]\nline-length='bad'\n[MD007]\nindent=12\n",
    )
    .unwrap();
    assert_eq!(
        run_config(dir.path(), &["--output", "json", "get", "MD060.max-width"]),
        "null\n"
    );
    assert_eq!(
        run_config(dir.path(), &["--output", "json", "get", "MD073.indent"]),
        "8\n"
    );
}

#[test]
fn config_get_labels_only_activation_lists_changed_by_rule_overrides_as_derived() {
    let dir = tempfile::tempdir().unwrap();
    let get = |args: &[&str]| run_config(dir.path(), args);
    let path = dir.path().join(".rumdl.toml");
    for (input, key, value) in [
        ("[MD013]\nenabled=false\n", "global.disable", "[\"MD013\"]"),
        ("[MD013]\nenabled=true\n", "global.extend-enable", "[\"MD013\"]"),
        (
            "[global]\nextend-disable=['MD013']\n[MD013]\nenabled=true\n",
            "global.extend-disable",
            "[]",
        ),
        (
            "[global]\ndisable=['MD013','MD033']\n[MD013]\nenabled=true\n",
            "global.disable",
            "[\"MD033\"]",
        ),
    ] {
        std::fs::write(&path, input).unwrap();
        let line = format!("{key} = {value} [derived from global and per-rule settings]");
        assert_eq!(get(&["get", key]).trim(), line);
        assert!(get(&["get", "global"]).lines().any(|entry| entry == line));
        assert_eq!(
            serde_json::from_str::<Vec<String>>(&get(&["--output", "json", "get", key])).unwrap(),
            serde_json::from_str::<Vec<String>>(value).unwrap()
        );
    }
    assert!(get(&["--no-defaults", "get", "global.disable"]).contains("[from project config]"));
    std::fs::write(&path, "[global]\ndisable=['no-inline-html']\n[MD013]\nenabled=true\n").unwrap();
    assert_eq!(
        get(&["get", "global.disable"]),
        "global.disable = [\"MD033\"] [from project config]\n"
    );
    assert_eq!(
        get(&["get", "global.extend-disable"]),
        "global.extend-disable = [] [from default]\n"
    );
}

#[test]
fn config_get_preserves_table_cell_container_allowances() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(".rumdl.toml");
    std::fs::write(
        dir.path().join("table.md"),
        "| Name |\n| --- |\n| <details><b>x</b></details> |\n",
    )
    .unwrap();
    let lint = || {
        Command::new(env!("CARGO_BIN_EXE_rumdl"))
            .current_dir(dir.path())
            .args(["check", "--no-cache", "--enable", "MD033", "table.md"])
            .output()
            .unwrap()
    };
    let diagnostics = |output: &[u8]| {
        String::from_utf8_lossy(output)
            .lines()
            .filter(|line| line.contains("[MD033]"))
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    let key = "MD033.table-allowed-elements";
    for (settings, expected, issues) in [
        ("allowed-inside=['details']", "null", 0),
        ("allowed-inside=['details']\ntable-allowed-elements=[]", "[]", 2),
        ("allowed-inside=['details']\ndisallowed-elements=['b']", "[]", 1),
        ("allowed-elements=['details','b']", r#"["details","b"]"#, 0),
    ] {
        std::fs::write(&path, format!("[MD033]\n{settings}\n")).unwrap();
        let before = lint();
        assert_eq!(before.status.code(), Some(i32::from(issues != 0)));
        assert_eq!(diagnostics(&before.stdout).len(), issues);
        let value = run_config(dir.path(), &["--output", "json", "get", key]);
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&value).unwrap(),
            serde_json::from_str::<serde_json::Value>(expected).unwrap()
        );
        if expected == "null" {
            assert!(run_config(dir.path(), &["get", key]).contains("allowed-inside"));
            let proc = Command::new(env!("CARGO_BIN_EXE_rumdl"))
                .current_dir(dir.path())
                .args(["config", "--output", "toml", "get", key])
                .output()
                .unwrap();
            assert_eq!(proc.status.code(), Some(2));
            assert!(proc.stdout.is_empty());
            assert!(String::from_utf8_lossy(&proc.stderr).contains("allowed-inside"));
        }
        let section = run_config(dir.path(), &["--output", "toml", "get", "MD033"]);
        std::fs::write(&path, section).unwrap();
        let after = lint();
        assert_eq!(after.status, before.status);
        assert_eq!(diagnostics(&after.stdout), diagnostics(&before.stdout));
    }
}

#[test]
fn config_json_rejects_toml_dates_and_times_before_writing_output() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(".rumdl.toml");
    for value in [
        "2026-01-01",
        "12:00:00",
        "2026-01-01T12:00:00",
        "2026-01-01T12:00:00Z",
        "[{nested=[2026-01-01]}]",
    ] {
        let config = format!("[MD013]\nline-length={value}\n");
        std::fs::write(&path, &config).unwrap();
        for args in [
            &[][..],
            &["--no-defaults"],
            &["--no-defaults", "get", "MD013"],
            &["--no-defaults", "get", "MD013.line-length"],
        ] {
            let proc = Command::new(env!("CARGO_BIN_EXE_rumdl"))
                .current_dir(dir.path())
                .args(["config", "--output", "json"])
                .args(args)
                .output()
                .unwrap();
            assert_eq!(proc.status.code(), Some(2), "{proc:?}");
            assert!(proc.stdout.is_empty());
            assert!(String::from_utf8_lossy(&proc.stderr).contains("--output toml"));
            let exported = run_config(dir.path(), &[&["--output", "toml"][..], args].concat());
            let actual: toml::Table = toml::from_str(&exported).unwrap();
            assert_eq!(
                actual["MD013"]["line-length"],
                config.parse::<toml::Table>().unwrap()["MD013"]["line-length"]
            );
        }
    }
    std::fs::write(&path, "[MD013]\nline-length='2026-01-01'\n").unwrap();
    assert_eq!(
        run_config(
            dir.path(),
            &["--no-defaults", "--output", "json", "get", "MD013.line-length"]
        ),
        "\"2026-01-01\"\n"
    );
}

#[test]
fn check_warns_about_a_misspelled_list_or_emphasis_style() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.md"), "# Title\n\n* one\n* two\n").unwrap();
    for rule in ["MD004", "MD049", "MD076"] {
        for (style, warns) in [("consistent", false), ("consistant", true)] {
            std::fs::write(
                dir.path().join(".rumdl.toml"),
                format!("[{rule}]\nstyle = \"{style}\"\n"),
            )
            .unwrap();
            let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
                .current_dir(dir.path())
                .args(["check", "--no-cache", "a.md"])
                .output()
                .unwrap();
            assert!(output.status.success(), "{output:?}");
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert_eq!(
                stderr.contains(&format!("Invalid configuration for rule {rule}")),
                warns,
                "{rule} {style}: {stderr}"
            );
        }
    }
}
