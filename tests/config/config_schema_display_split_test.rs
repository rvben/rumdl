//! `Rule::default_config_section()` (what a user is shown) and `Rule::config_schema()`
//! (what the validator accepts) answer different questions, and for an `Option` field
//! defaulting to `None` they answer them oppositely: the listing omits the key, the
//! schema keeps it as a sentinel. These tests pin both halves of that split.
//!
//! Fusing them back together breaks in one of two directions, and each has a test
//! here: the validator rejecting a key the rule honors (a working setting reported as
//! "Unknown option"), or a sentinel reaching output (`rumdl config --defaults`
//! emitting a config its own binary cannot load).

use std::fs;
use std::process::Command;

use rumdl_lib::config::{RuleRegistry, SourcedConfig, validate_config_sourced};
use rumdl_lib::rule::Rule;
use tempfile::tempdir;

fn rumdl_bin() -> &'static str {
    env!("CARGO_BIN_EXE_rumdl")
}

fn all_rules() -> Vec<Box<dyn Rule>> {
    rumdl_lib::rules::all_rules(&rumdl_lib::config::Config::default())
}

/// A sentinel is a NUL-prefixed marker, which is what makes it unwritable as TOML and
/// therefore recognizable wherever it does not belong. Matched structurally rather
/// than by name so a sentinel added later is covered without editing this test.
fn sentinel_keys(value: &toml::Value) -> Vec<String> {
    let toml::Value::Table(table) = value else {
        return Vec::new();
    };
    table
        .iter()
        .filter(|(_, v)| matches!(v, toml::Value::String(s) if s.contains('\0')))
        .map(|(k, _)| k.clone())
        .collect()
}

#[test]
fn no_rule_shows_a_sentinel_in_its_user_facing_defaults() {
    let rules = all_rules();

    // Control: the probe must be able to see a sentinel, or "none found" means
    // nothing. The schema half is where they legitimately live.
    let schemas_with_sentinels: Vec<String> = rules
        .iter()
        .filter_map(|rule| rule.config_schema())
        .filter(|(_, value)| !sentinel_keys(value).is_empty())
        .map(|(name, _)| name)
        .collect();
    assert!(
        !schemas_with_sentinels.is_empty(),
        "control failed: no rule schema carries a sentinel, so this probe proves nothing"
    );

    let leaks: Vec<String> = rules
        .iter()
        .filter_map(|rule| rule.default_config_section())
        .flat_map(|(name, value)| {
            sentinel_keys(&value)
                .into_iter()
                .map(move |key| format!("{name}.{key}"))
        })
        .collect();
    assert!(
        leaks.is_empty(),
        "default_config_section() is user-facing output and must never carry a sentinel \
         (it is not writable as TOML): {leaks:?}"
    );
}

#[test]
fn every_key_a_rule_publishes_as_a_default_is_accepted_by_the_validator() {
    // The direction PR #794 reported, seen from the display side: a key shown in
    // `rumdl config` that the validator does not know is a key the user will copy
    // and then be warned about.
    let rules = all_rules();
    let registry = RuleRegistry::from_rules(&rules);

    let mut checked = 0;
    let mut unaccepted = Vec::new();
    for rule in &rules {
        let Some((name, toml::Value::Table(defaults))) = rule.default_config_section() else {
            continue;
        };
        for key in defaults.keys() {
            checked += 1;
            if registry.canonical_config_key(&name, key).is_none() {
                unaccepted.push(format!("{name}.{key}"));
            }
        }
    }

    assert!(checked > 100, "control failed: only {checked} default keys probed");
    assert!(
        unaccepted.is_empty(),
        "these keys are shown as defaults but rejected by the validator: {unaccepted:?}"
    );
}

/// Set every key of every rule's schema in one config, then run the production
/// load-and-validate path over it.
fn validation_warnings_for(config_body: &str) -> Vec<String> {
    let dir = tempdir().unwrap();
    let path = dir.path().join("rumdl.toml");
    fs::write(&path, config_body).unwrap();

    let sourced = SourcedConfig::load_with_discovery(Some(path.to_str().unwrap()), None, true).unwrap();
    let rules = all_rules();
    let registry = RuleRegistry::from_rules(&rules);
    validate_config_sourced(&sourced, &registry)
        .into_iter()
        .map(|w| w.message)
        .collect()
}

/// Build a config setting every schema key, using the schema's own value so the type
/// is right by construction. A sentinel carries no type, so those keys get an
/// arbitrary value: the validator skips the type check for them, and it is the key
/// name this test is about.
fn config_with_every_schema_key() -> (String, usize) {
    let mut document = toml::map::Map::new();
    let mut keys = 0;
    for rule in all_rules() {
        let Some((name, toml::Value::Table(schema))) = rule.config_schema() else {
            continue;
        };
        let mut section = toml::map::Map::new();
        for (key, value) in &schema {
            let value = match value {
                toml::Value::String(s) if s.contains('\0') => toml::Value::String("rumdl-probe".to_string()),
                other => other.clone(),
            };
            section.insert(key.clone(), value);
            keys += 1;
        }
        if section.is_empty() {
            continue;
        }
        document.insert(name, toml::Value::Table(section));
    }
    (toml::to_string(&toml::Value::Table(document)).unwrap(), keys)
}

#[test]
fn every_key_a_rule_declares_in_its_schema_is_accepted_by_the_validator() {
    let (body, keys) = config_with_every_schema_key();
    assert!(keys > 100, "control failed: only {keys} schema keys probed");

    let unknown: Vec<String> = validation_warnings_for(&body)
        .into_iter()
        .filter(|m| m.contains("Unknown option"))
        .collect();
    assert!(
        unknown.is_empty(),
        "a key the rule deserializes must not be reported as unknown: {unknown:?}"
    );

    // Control: the same path must still catch a key no rule declares, so the clean
    // result above is not the harness failing to look.
    assert!(
        validation_warnings_for("[MD013]\nline-lengthh = 80\n")
            .iter()
            .any(|m| m.contains("Unknown option")),
        "control failed: a misspelled key went unreported"
    );
}

#[test]
fn the_published_defaults_load_back_without_warnings() {
    // The end-to-end shape of the same class: `rumdl config --defaults` is documented
    // as a starting point to copy, so what it prints must be a config rumdl accepts.
    // A sentinel here made five rules fall back to their defaults with an "Invalid
    // configuration" warning apiece.
    let defaults = Command::new(rumdl_bin())
        .args(["config", "--defaults", "--output", "toml"])
        .output()
        .unwrap();
    assert!(defaults.status.success(), "`rumdl config --defaults` failed");
    let defaults = String::from_utf8(defaults.stdout).unwrap();
    assert!(
        !defaults.contains('\0') && !defaults.contains("\\u0000"),
        "the published defaults contain a sentinel"
    );

    let dir = tempdir().unwrap();
    fs::write(dir.path().join(".rumdl.toml"), &defaults).unwrap();
    fs::write(dir.path().join("test.md"), "# Title\n\nTrailing spaces.   \n").unwrap();

    let output = Command::new(rumdl_bin())
        .current_dir(dir.path())
        .args(["check", "--no-cache", "test.md"])
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    for complaint in ["Invalid configuration", "Unknown option", "Unknown global option"] {
        assert!(
            !stderr.contains(complaint),
            "rumdl rejects its own published defaults with a `{complaint}` warning:\n{stderr}"
        );
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(output.status.code(), Some(1), "{stdout}\n{stderr}");
    assert!(
        stdout.contains("MD009"),
        "the published defaults disabled MD009: {stdout}"
    );

    fs::write(dir.path().join(".rumdl.toml"), "[global]\nenable = []\n").unwrap();
    let output = Command::new(rumdl_bin())
        .current_dir(dir.path())
        .args(["check", "--no-cache", "test.md"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "an explicit empty enable list must disable MD009"
    );
}

#[test]
fn config_display_distinguishes_unset_enable_from_an_empty_list() {
    let dir = tempdir().unwrap();
    let path = dir.path().join(".rumdl.toml");
    for (input, explicit) in [("[global]\n", false), ("[global]\nenable = []\n", true)] {
        fs::write(&path, input).unwrap();
        let run = |args: &[&str]| -> String {
            let output = Command::new(rumdl_bin())
                .current_dir(dir.path())
                .arg("config")
                .args(args)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{args:?}: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            String::from_utf8(output.stdout).unwrap()
        };

        let text = run(&[]);
        assert_eq!(text.lines().any(|line| line.starts_with("enable = []")), explicit);
        let json: serde_json::Value = serde_json::from_str(&run(&["--output", "json"])).unwrap();
        let expected_json = explicit.then(|| serde_json::json!([]));
        assert_eq!(json["global"].get("enable"), expected_json.as_ref());
        let toml: toml::Value = toml::from_str(&run(&["--no-defaults", "--output", "toml"])).unwrap();
        assert_eq!(
            toml.get("global").and_then(|global| global.get("enable")),
            explicit.then(|| toml::Value::Array(Vec::new())).as_ref()
        );
        let queried = run(&["get", "global.enable"]);
        assert!(queried.starts_with(if explicit {
            "global.enable = []"
        } else {
            "global.enable = <unset> [no default]"
        }));
    }
    let json = Command::new(rumdl_bin())
        .args(["config", "--defaults", "--output", "json"])
        .output()
        .unwrap();
    assert!(json.status.success());
    let json: serde_json::Value = serde_json::from_slice(&json.stdout).unwrap();
    assert!(json["global"].get("enable").is_none());
}

#[test]
fn enable_has_no_schema_default() {
    let schema = rumdl_lib::config::config_schema_json();
    for properties in [&schema["properties"], &schema["$defs"]["GlobalConfig"]["properties"]] {
        assert_eq!(properties["enable"]["type"], "array");
        assert!(properties["enable"].get("default").is_none());
    }
    let global_default = &schema["properties"]["global"]["default"];
    assert_eq!(global_default["disable"], serde_json::json!([]));
    assert!(global_default.get("enable").is_none());
}

#[test]
fn per_file_examples_from_the_schema_load_as_toml() {
    let schema = rumdl_lib::config::config_schema_json();
    let dir = tempdir().unwrap();
    let path = dir.path().join(".rumdl.toml");
    let mut examples = String::new();
    for key in ["per-file-ignores", "per-file-flavor"] {
        let description = schema["properties"][key]["description"].as_str().unwrap();
        let example = description
            .split_once("```toml\n")
            .and_then(|(_, fenced)| fenced.split_once("\n```"))
            .unwrap_or_else(|| panic!("{key} should have a fenced TOML example"));
        examples.push_str(example.0);
        examples.push_str("\n\n");
    }
    fs::write(&path, examples).unwrap();

    let sourced = SourcedConfig::load_with_discovery(path.to_str(), None, false).unwrap();
    assert_eq!(sourced.per_file_ignores.value["README.md"], ["MD033"]);
    assert_eq!(sourced.per_file_ignores.value["docs/**/*.md"], ["MD013"]);
    assert_eq!(sourced.per_file_flavor.value["docs/**/*.md"].to_string(), "mkdocs");
    assert_eq!(sourced.per_file_flavor.value["**/*.mdx"].to_string(), "mdx");
}

#[test]
fn config_export_preserves_first_match_flavor_order() {
    let dir = tempdir().unwrap();
    let config = "[per-file-flavor]\n\"docs/legacy/**\" = \"standard\"\n\"docs/**\" = \"mkdocs\"\n";
    fs::write(dir.path().join(".rumdl.toml"), config).unwrap();
    for format in ["json", "toml"] {
        let output = Command::new(rumdl_bin())
            .current_dir(dir.path())
            .args(["config", "--output", format])
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{format}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let stdout = String::from_utf8(output.stdout).unwrap();
        let specific = stdout.find("\"docs/legacy/**\"").unwrap();
        let broad = stdout.find("\"docs/**\"").unwrap();
        assert!(
            specific < broad,
            "{format} reordered the overlapping patterns:\n{stdout}"
        );
    }
}

#[test]
fn frontmatter_exclusions_have_an_empty_list_default_and_a_string_array_schema() {
    let rules = all_rules();
    let schema = rumdl_lib::config::config_schema_json();
    let key = "ignore-frontmatter-fields";
    for rule_name in ["MD044", "MD051", "MD057"] {
        let rule = rules.iter().find(|rule| rule.name() == rule_name).unwrap();
        let (_, defaults) = rule.default_config_section().unwrap();
        assert_eq!(
            defaults.get(key).and_then(toml::Value::as_array).map(Vec::is_empty),
            Some(true),
            "{rule_name} should display an empty exclusion list"
        );

        let property = &schema["$defs"][rule_name]["properties"][key];
        assert_eq!(property["type"], "array", "{rule_name}");
        assert_eq!(property["items"]["type"], "string", "{rule_name}");
        assert_eq!(property["default"], serde_json::json!([]), "{rule_name}");
    }
}

#[test]
fn md013_frontmatter_defaults_and_schema_use_the_canonical_name() {
    let rules = all_rules();
    let registry = RuleRegistry::from_rules(&rules);
    for key in ["frontmatter", "front-matter", "front_matter"] {
        assert_eq!(registry.canonical_config_key("MD013", key), Some("frontmatter"));
    }
    let rule = rules.iter().find(|rule| rule.name() == "MD013").unwrap();
    let (_, defaults) = rule.default_config_section().unwrap();
    assert_eq!(defaults.get("frontmatter").and_then(toml::Value::as_bool), Some(false));
    assert!(defaults.get("front-matter").is_none());
    assert!(defaults.get("front_matter").is_none());

    let schema = rumdl_lib::config::config_schema_json();
    for key in ["frontmatter", "front-matter", "front_matter"] {
        assert_eq!(schema["$defs"]["MD013"]["properties"][key]["type"], "boolean");
    }
}

#[test]
fn frontmatter_config_value_accessor_accepts_alias_queries() {
    let mut config = rumdl_lib::config::Config::default();
    let rule = config.rules.entry("MD013".into()).or_default();
    rule.values.insert("frontmatter".into(), toml::Value::Boolean(true));
    for key in ["frontmatter", "front-matter", "front_matter", "Front-Matter"] {
        assert_eq!(
            rumdl_lib::config::get_rule_config_value::<bool>(&config, "MD013", key),
            Some(true),
            "{key}"
        );
    }
}

#[test]
fn exported_defaults_preserve_md073_indent_inheritance() {
    let dir = tempdir().unwrap();
    let run = |args: &[&str]| {
        Command::new(rumdl_bin())
            .current_dir(dir.path())
            .args(args)
            .output()
            .unwrap()
    };
    let defaults = run(&["config", "--defaults", "--output", "toml"]);
    assert!(defaults.status.success());
    fs::write(dir.path().join("rumdl.toml"), defaults.stdout).unwrap();
    fs::write(
        dir.path().join("toc.md"),
        "# Contents\n\n<!-- toc -->\n\n- [Parent](#parent)\n    - [Child](#child)\n\n<!-- tocstop -->\n\n## Parent\n\n### Child\n",
    )
    .unwrap();
    let args = [
        "check",
        "--enable",
        "MD073",
        "--no-cache",
        "--config",
        "MD073.enabled=true",
        "--config",
        "MD007.style='fixed'",
        "--config",
        "MD007.indent=4",
        "toc.md",
    ];
    let result = run(&args);
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stdout));
    let mut args = args.to_vec();
    args.extend(["--config", "MD073.indent=2"]);
    let overridden = run(&args);
    assert_eq!(overridden.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&overridden.stdout).contains("has 4 spaces, expected 2 spaces"));
}

#[test]
fn config_get_reports_effective_toc_indent() {
    let dir = tempdir().unwrap();
    for (config, expected) in [
        ("", "2 [from default]"),
        ("[MD007]\nindent = 4\n", "4 [from project config]"),
        ("[MD007]\nindent = 4\n[MD073]\nindent = 2\n", "2 [from project config]"),
    ] {
        fs::write(dir.path().join(".rumdl.toml"), config).unwrap();
        for field in ["MD073.indent", "MD073"] {
            let output = Command::new(rumdl_bin())
                .current_dir(dir.path())
                .args(["config", "get", field])
                .output()
                .unwrap();
            assert!(output.status.success());
            let stdout = String::from_utf8(output.stdout).unwrap();
            assert!(
                stdout.lines().any(|line| line == format!("MD073.indent = {expected}")),
                "{stdout}"
            );
        }
    }
}

#[test]
fn config_listing_shows_effective_toc_indent() {
    let dir = tempdir().unwrap();
    let section = |args: &[&str]| {
        let output = Command::new(rumdl_bin())
            .current_dir(dir.path())
            .args(args)
            .output()
            .unwrap();
        assert!(output.status.success());
        let stdout = String::from_utf8(output.stdout).unwrap();
        stdout
            .lines()
            .skip_while(|line| *line != "[MD073]")
            .skip(1)
            .take_while(|line| !line.is_empty())
            .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
            .collect::<Vec<_>>()
    };
    let unset = [
        "enabled = false [from default]",
        "enforce-order = true [from default]",
        "indent = 2 [from default]",
        "max-level = 4 [from default]",
        "min-level = 2 [from default]",
        "required-over-headings = 0 [from default]",
        "required-over-lines = 0 [from default]",
    ];
    for (config, full, non_default) in [
        ("", &unset[..], &[][..]),
        (
            "[MD007]\nindent = 4\n",
            &[
                unset[0],
                unset[1],
                "indent = 4 [from .rumdl.toml]",
                unset[3],
                unset[4],
                unset[5],
                unset[6],
            ][..],
            &[][..],
        ),
        (
            "[MD073]\nenabled = true\n",
            &["enabled = true [from .rumdl.toml]"][..],
            &["enabled = true [from .rumdl.toml]"][..],
        ),
        (
            "[MD007]\nindent = 4\n[MD073]\nenabled = true\n",
            &["enabled = true [from .rumdl.toml]", "indent = 4 [from .rumdl.toml]"][..],
            &["enabled = true [from .rumdl.toml]"][..],
        ),
        (
            "[MD007]\nindent = 4\n[MD073]\nindent = 3\n",
            &["indent = 3 [from .rumdl.toml]"][..],
            &["indent = 3 [from .rumdl.toml]"][..],
        ),
        (
            "[MD073]\nindent = 12\n",
            &["indent = 8 [from .rumdl.toml]"][..],
            &["indent = 12 [from .rumdl.toml]"][..],
        ),
    ] {
        fs::write(dir.path().join(".rumdl.toml"), config).unwrap();
        assert_eq!(section(&["config"]), full, "full listing for {config:?}");
        assert_eq!(
            section(&["config", "--no-defaults"]),
            non_default,
            "non-default listing for {config:?}"
        );
    }
}
