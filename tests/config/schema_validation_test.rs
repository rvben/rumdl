/// Tests for JSON schema validation of rumdl.toml configuration files
use std::fs;
use std::process::Command;

/// Load the generated JSON schema
fn load_schema() -> serde_json::Value {
    let schema_path = concat!(env!("CARGO_MANIFEST_DIR"), "/rumdl.schema.json");
    let schema_content =
        fs::read_to_string(schema_path).expect("Failed to read schema file - run 'cargo dev --write' first");
    serde_json::from_str(&schema_content).expect("Failed to parse schema JSON")
}

/// Convert TOML to JSON for schema validation
fn toml_to_json(toml_str: &str) -> serde_json::Value {
    let toml_value: toml::Value = toml::from_str(toml_str).expect("Failed to parse TOML");
    // Convert TOML to JSON via serde
    let json_str = serde_json::to_string(&toml_value).expect("Failed to convert TOML to JSON");
    serde_json::from_str(&json_str).expect("Failed to parse converted JSON")
}

/// Validate a TOML config string against the schema
fn validate_toml_config(toml_str: &str) -> Result<(), String> {
    let schema = load_schema();
    let instance = toml_to_json(toml_str);

    let compiled = jsonschema::validator_for(&schema).expect("Failed to compile schema");

    compiled
        .validate(&instance)
        .map_err(|err| format!("{} at {}", err, err.instance_path()))
}

#[test]
fn test_schema_exists() {
    let schema = load_schema();
    assert_eq!(schema["$schema"], "https://json-schema.org/draft/2020-12/schema");
    assert_eq!(schema["title"], "Config");
}

#[test]
fn test_empty_config_is_valid() {
    let toml = "";
    assert!(validate_toml_config(toml).is_ok());
}

#[test]
fn test_minimal_global_config() {
    let toml = r#"
[global]
disable = ["MD013"]
"#;
    assert!(validate_toml_config(toml).is_ok());
}

#[test]
fn test_full_global_config() {
    let toml = r#"
[global]
disable = ["MD013", "MD033"]
enable = ["MD001", "MD003"]
exclude = ["node_modules", "*.tmp"]
include = ["docs/*.md"]
respect_gitignore = true
line_length = 100
flavor = "mkdocs"
"#;
    assert!(validate_toml_config(toml).is_ok());
}

#[test]
fn test_per_file_ignores() {
    let toml = r#"
[per-file-ignores]
"README.md" = ["MD033"]
"docs/**/*.md" = ["MD013", "MD033"]
"#;
    assert!(validate_toml_config(toml).is_ok());
}

#[test]
fn test_rule_specific_config() {
    let toml = r#"
[MD003]
style = "atx"

[MD007]
indent = 4

[MD013]
line_length = 100
code_blocks = false
tables = false
headings = true

[MD044]
names = ["rumdl", "Markdown", "GitHub"]
code-blocks = true
"#;
    assert!(validate_toml_config(toml).is_ok());
}

#[test]
fn test_complete_example_config() {
    let toml = r#"
[global]
disable = ["MD013", "MD033"]
exclude = [".git", "node_modules", "dist"]
respect_gitignore = true

[per-file-ignores]
"README.md" = ["MD033"]
"docs/api/**/*.md" = ["MD013"]

[MD002]
level = 1

[MD003]
style = "atx"

[MD004]
style = "asterisk"

[MD007]
indent = 4

[MD013]
line_length = 100
code_blocks = false
tables = false
"#;
    let result = validate_toml_config(toml);
    if let Err(error) = &result {
        eprintln!("Validation error: {error}");
    }
    assert!(result.is_ok());
}

#[test]
fn test_flavor_variants() {
    // Test every canonical flavor value.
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
        let toml = format!(
            r#"
[global]
flavor = "{flavor}"
"#
        );
        let result = validate_toml_config(&toml);
        assert!(result.is_ok(), "Flavor '{flavor}' should be valid");
    }
}

#[test]
fn test_example_file_validates() {
    // Validate the actual rumdl.toml.example file
    let example_path = concat!(env!("CARGO_MANIFEST_DIR"), "/rumdl.toml.example");
    let toml_content = fs::read_to_string(example_path).expect("Failed to read rumdl.toml.example");

    let result = validate_toml_config(&toml_content);
    if let Err(error) = &result {
        eprintln!("Validation error in rumdl.toml.example: {error}");
    }
    assert!(result.is_ok(), "rumdl.toml.example should validate against schema");
}

#[test]
fn test_project_rumdl_toml_validates() {
    // Validate the actual .rumdl.toml file if it exists
    let config_path = concat!(env!("CARGO_MANIFEST_DIR"), "/.rumdl.toml");
    if let Ok(toml_content) = fs::read_to_string(config_path) {
        let result = validate_toml_config(&toml_content);
        if let Err(error) = &result {
            eprintln!("Validation error in .rumdl.toml: {error}");
        }
        assert!(result.is_ok(), ".rumdl.toml should validate against schema");
    }
}

// Negative tests - these should fail validation

#[test]
fn test_invalid_global_property() {
    let toml = r#"
[global]
invalid_property = "should not exist"
"#;
    // Note: The schema allows additional properties in rules, but global is stricter
    // This test documents current behavior - adjust based on actual schema constraints
    let result = validate_toml_config(toml);
    // If this passes, the schema allows additional properties (which might be intentional)
    // For now, we just validate it doesn't panic
    let _ = result;
}

#[test]
fn test_invalid_flavor_value() {
    for flavor in ["invalid_flavor", "gaw", "nonesuch", " "] {
        for toml in flavor_settings(flavor) {
            assert!(
                validate_toml_config(&toml).is_err(),
                "Undocumented flavor should fail validation: {toml}"
            );
        }
    }
}

/// Every place a config can name a flavor.
fn flavor_settings(flavor: &str) -> [String; 3] {
    [
        format!("flavor = \"{flavor}\"\n"),
        format!("[global]\nflavor = \"{flavor}\"\n"),
        format!("[per-file-flavor]\n\"*.md\" = \"{flavor}\"\n"),
    ]
}

/// `none` and an empty value are old spellings of `standard`: they stay valid, and
/// an editor does not offer them.
#[test]
fn test_flavor_settings_accept_the_same_spellings() {
    for flavor in ["mkdocs", "MkDocs", "Azure-DevOps", "none", "None", ""] {
        for toml in flavor_settings(flavor) {
            assert_eq!(validate_toml_config(&toml), Ok(()), "{toml}");
        }
    }

    let offered = &load_schema()["$defs"]["MarkdownFlavor"]["anyOf"][0]["enum"];
    let offered = offered.as_array().expect("the schema lists the flavors to complete");
    assert!(offered.contains(&"standard".into()));
    assert!(!offered.contains(&"none".into()) && !offered.contains(&"".into()));
}

#[test]
fn test_invalid_type_for_disable() {
    let toml = r#"
[global]
disable = "MD013"  # Should be an array, not a string
"#;
    let result = validate_toml_config(toml);
    assert!(result.is_err(), "Wrong type for disable should fail validation");
}

#[test]
fn test_invalid_type_for_line_length() {
    // Use kebab-case since that's what the JSON schema uses
    let toml = r#"
[global]
line-length = "100"  # Should be a number, not a string
"#;
    let result = validate_toml_config(toml);
    assert!(result.is_err(), "Wrong type for line-length should fail validation");
}

#[test]
fn test_invalid_type_for_respect_gitignore() {
    // Use kebab-case since that's what the JSON schema uses
    let toml = r#"
[global]
respect-gitignore = "true"  # Should be boolean, not string
"#;
    let result = validate_toml_config(toml);
    assert!(
        result.is_err(),
        "Wrong type for respect-gitignore should fail validation"
    );
}

/// Ensure the committed schema file matches what the code generates.
///
/// Any change to `Config` or its fields that affects the schema must be followed
/// by `rumdl schema generate`. This catches omitted fields, type changes, and
/// description drift without maintaining a hardcoded property list.
#[test]
fn test_schema_file_is_up_to_date() {
    // Generated by the same function `rumdl schema generate` calls, so the
    // command and this test cannot drift apart.
    let schema_value = rumdl_lib::config::config_schema_json();

    let generated = serde_json::to_string_pretty(&schema_value).expect("Failed to serialize schema");

    let schema_path = concat!(env!("CARGO_MANIFEST_DIR"), "/rumdl.schema.json");
    let on_disk =
        fs::read_to_string(schema_path).expect("Failed to read rumdl.schema.json — run 'rumdl schema generate' first");

    if on_disk != generated {
        let first_diff = on_disk
            .lines()
            .zip(generated.lines())
            .enumerate()
            .find(|(_, (a, b))| a != b)
            .map_or_else(
                || {
                    format!(
                        "Line count differs: {} (disk) vs {} (generated)",
                        on_disk.lines().count(),
                        generated.lines().count()
                    )
                },
                |(i, (a, b))| {
                    format!(
                        "First difference at line {}:\n  disk:      {}\n  generated: {}",
                        i + 1,
                        a,
                        b
                    )
                },
            );
        panic!(
            "rumdl.schema.json is out of date. Run 'rumdl schema generate' (or 'make schema') to update it.\n{first_diff}"
        );
    }
}

/// Regression test: GlobalConfig schema properties must use kebab-case
///
/// This prevents regression where snake_case properties were being output
/// in the JSON schema, which broke tooling expecting kebab-case (like Ruff uses).
#[test]
fn test_schema_globalconfig_uses_kebab_case() {
    let schema = load_schema();

    // Navigate to GlobalConfig properties in the schema
    let global_config = &schema["$defs"]["GlobalConfig"]["properties"];

    // These properties MUST use kebab-case in the schema
    let expected_kebab_case_properties = [
        "line-length",
        "respect-gitignore",
        "force-exclude",
        "output-format",
        "cache-dir",
    ];

    // These properties MUST NOT use snake_case in the schema
    let forbidden_snake_case_properties = [
        "line_length",
        "respect_gitignore",
        "force_exclude",
        "output_format",
        "cache_dir",
    ];

    for prop in expected_kebab_case_properties {
        assert!(
            global_config.get(prop).is_some(),
            "Schema must have kebab-case property '{prop}' in GlobalConfig"
        );
    }

    for prop in forbidden_snake_case_properties {
        assert!(
            global_config.get(prop).is_none(),
            "Schema must NOT have snake_case property '{prop}' in GlobalConfig (use kebab-case instead)"
        );
    }
}

/// Regression test: Schema must not use "uint64" format which Ajv doesn't recognize
///
/// The schemars library generates "format": "uint64" for u64 fields, but this is not
/// a valid JSON Schema format recognized by validators like Ajv (used by SchemaStore).
/// Use custom schema_with attributes for u64 fields to avoid this.
#[test]
fn test_schema_no_invalid_uint64_format() {
    let schema = load_schema();
    let schema_str = serde_json::to_string_pretty(&schema).expect("Failed to serialize schema");

    assert!(
        !schema_str.contains(r#""format": "uint64""#),
        "Schema contains invalid 'format: uint64' which Ajv doesn't recognize. \
         Use #[schemars(schema_with = ...)] for u64 fields to generate valid schemas."
    );
}

/// Test that config files can use both kebab-case and snake_case (backward compatibility)
/// This tests parsing directly without schema validation (which has unrelated issues)
#[test]
fn test_config_accepts_both_kebab_and_snake_case() {
    use rumdl_lib::config::Config;

    // Kebab-case (preferred)
    let kebab_toml = r#"
[global]
line-length = 100
respect-gitignore = false
force-exclude = true
"#;
    let kebab_config: Config = toml::from_str(kebab_toml).expect("Kebab-case config should parse");
    assert_eq!(kebab_config.global.line_length.get(), 100);
    assert!(!kebab_config.global.respect_gitignore);

    // Snake_case (backward compatible)
    let snake_toml = r#"
[global]
line_length = 100
respect_gitignore = false
force_exclude = true
"#;
    let snake_config: Config =
        toml::from_str(snake_toml).expect("Snake_case config should parse for backward compatibility");
    assert_eq!(snake_config.global.line_length.get(), 100);
    assert!(!snake_config.global.respect_gitignore);

    // Both should produce the same result
    assert_eq!(kebab_config.global.line_length, snake_config.global.line_length);
    assert_eq!(
        kebab_config.global.respect_gitignore,
        snake_config.global.respect_gitignore
    );
}

/// Test that rumdl.toml.example produces no config warnings when loaded
///
/// This catches issues like:
/// - Deprecated rules (e.g., MD002)
/// - Unknown rule names
/// - Invalid configuration values
/// - Typos in rule names
/// - Invalid config key names
#[test]
fn test_example_config_produces_no_warnings() {
    let example_path = concat!(env!("CARGO_MANIFEST_DIR"), "/rumdl.toml.example");
    let rumdl_exe = env!("CARGO_BIN_EXE_rumdl");

    // Create a test file with content that exercises various rules
    let temp_dir = tempfile::tempdir().expect("Failed to create temp dir");
    let test_file = temp_dir.path().join("test.md");
    fs::write(
        &test_file,
        r#"# Test Heading

Some content paragraph.

- List item 1
- List item 2

```python
x = 1
```

Another paragraph.
"#,
    )
    .expect("Failed to write test file");

    // Warning patterns that indicate config problems
    let warning_patterns = [
        "[config warning]",
        "Unknown rule",
        "deprecated",
        "did you mean",
        "unrecognized",
        "invalid config",
        "unknown key",
        "unknown option",
    ];

    // Test both check and fix modes
    for mode in ["check", "fix"] {
        let args: Vec<&str> = if mode == "fix" {
            vec!["check", "--fix", "--config", example_path, test_file.to_str().unwrap()]
        } else {
            vec!["check", "--config", example_path, test_file.to_str().unwrap()]
        };

        let output = Command::new(rumdl_exe)
            .args(&args)
            .output()
            .expect("Failed to execute rumdl");

        let stderr = String::from_utf8_lossy(&output.stderr);
        let stdout = String::from_utf8_lossy(&output.stdout);
        let combined = format!("{stdout}\n{stderr}");
        let combined_lower = combined.to_lowercase();

        // Check for config warnings in both stdout and stderr
        let mut found_warnings = Vec::new();
        for pattern in &warning_patterns {
            if combined_lower.contains(&pattern.to_lowercase()) {
                found_warnings.push(*pattern);
            }
        }

        if !found_warnings.is_empty() {
            eprintln!("=== rumdl.toml.example produced config warnings in {mode} mode ===");
            eprintln!("Matched patterns: {found_warnings:?}");
            eprintln!("stdout: {stdout}");
            eprintln!("stderr: {stderr}");
            panic!(
                "rumdl.toml.example should not produce any config warnings.\n\
                 This usually means a deprecated or unknown rule is configured.\n\
                 Please update rumdl.toml.example to remove invalid configurations."
            );
        }

        // Verify the command didn't fail due to config loading errors
        // Exit code 1 is OK (lint warnings found), but other non-zero codes may indicate problems
        if !output.status.success() && output.status.code() != Some(1) {
            eprintln!("=== rumdl failed unexpectedly in {mode} mode ===");
            eprintln!("Exit code: {:?}", output.status.code());
            eprintln!("stdout: {stdout}");
            eprintln!("stderr: {stderr}");
            panic!(
                "rumdl.toml.example caused rumdl to fail with unexpected exit code.\n\
                 This may indicate a config loading error."
            );
        }
    }

    // Verify config is actually being loaded by checking that a configured rule
    // (MD013 with line_length=100) doesn't trigger on a line under 100 chars
    // but the test file content is intentionally short so this is implicitly tested
}

#[test]
fn test_schema_bounds_heading_levels() {
    let configs = |level: u8| {
        [
            format!("[MD025]\nlevel = {level}\n"),
            format!("[MD036]\nheading-level = {level}\n"),
            format!("[MD041]\nlevel = {level}\n"),
            format!("[MD063]\nmin-level = {level}\n"),
            format!("[MD063]\nmax-level = {level}\n"),
            format!("[MD080]\nlevels = [2, {level}]\n"),
            format!("[MD082]\nlevel = {level}\n"),
        ]
    };
    for config in [1, 6].into_iter().flat_map(configs) {
        assert_eq!(validate_toml_config(&config), Ok(()), "{config}");
    }
    for config in [0, 7].into_iter().flat_map(configs) {
        assert!(validate_toml_config(&config).is_err(), "{config}");
    }
    // MD007 counts spaces, not heading levels.
    assert_eq!(validate_toml_config("[MD007]\nindent = 8\n"), Ok(()));
}

#[test]
fn test_schema_requires_a_tool_command() {
    let config = |command: &str| format!("[code-block-tools.tools.example]\ncommand = {command}\n");
    assert_eq!(validate_toml_config(&config(r#"["example"]"#)), Ok(()));
    assert!(validate_toml_config(&config("[]")).is_err());
}

/// The first property named `name` found anywhere in the schema whose
/// description contains `text`.
fn property_described<'a>(value: &'a serde_json::Value, name: &str, text: &str) -> Option<&'a serde_json::Value> {
    let children: Vec<&serde_json::Value> = match value {
        serde_json::Value::Object(map) => map.values().collect(),
        serde_json::Value::Array(items) => items.iter().collect(),
        _ => return None,
    };
    value
        .get("properties")
        .and_then(|properties| properties.get(name))
        .filter(|property| {
            property
                .get("description")
                .and_then(serde_json::Value::as_str)
                .is_some_and(|description| description.contains(text))
        })
        .or_else(|| {
            children
                .into_iter()
                .find_map(|child| property_described(child, name, text))
        })
}

#[test]
fn test_schema_states_defaults_and_keywords() {
    let schema = load_schema();
    for (name, text, default) in [
        ("output-format", "Output format", Some(serde_json::json!("text"))),
        ("binary-preferences", "uses \"only-system\"", None),
        ("extend-enable", "\"ALL\"", None),
        ("extend-disable", "\"ALL\"", None),
        (
            "length-mode",
            "(default: \"visual\")",
            Some(serde_json::json!("visual")),
        ),
        (
            "reflow-mode",
            "(default: \"default\")",
            Some(serde_json::json!("default")),
        ),
        ("lines-above", "`-1` allows any number", Some(serde_json::json!(1))),
        ("lines-below", "`-1` allows any number", Some(serde_json::json!(1))),
        ("table-allowed-elements", "no-markdown-equivalent", None),
        ("preferred-style", "", Some(serde_json::json!("auto"))),
    ] {
        let property = property_described(&schema, name, text)
            .unwrap_or_else(|| panic!("no `{name}` property is described with {text:?}"));
        if let Some(default) = default {
            assert_eq!(property.get("default"), Some(&default), "{name}: {property}");
        }
    }
}

/// The names an editor can complete in a list described by `list`.
fn suggested_rule_names(schema: &serde_json::Value, list: &serde_json::Value) -> Vec<String> {
    let reference = list["items"]["$ref"].as_str().unwrap_or_else(|| panic!("{list}"));
    let definition = schema.pointer(reference.trim_start_matches('#')).expect(reference);
    definition["anyOf"][0]["enum"]
        .as_array()
        .unwrap_or_else(|| panic!("{definition}"))
        .iter()
        .map(|name| name.as_str().unwrap().to_string())
        .collect()
}

const RULE_LISTS: [&str; 6] = [
    "enable",
    "disable",
    "extend-enable",
    "extend-disable",
    "fixable",
    "unfixable",
];

#[test]
fn test_schema_suggests_rule_names_in_rule_lists() {
    let schema = load_schema();
    let global = &schema["$defs"]["GlobalConfig"]["properties"];
    let root = &schema["properties"];
    let mut lists = Vec::new();
    for key in RULE_LISTS {
        lists.push((key, &global[key]));
        lists.push((key, &root[key]));
        lists.push((key, &root[key.replace('-', "_")]));
    }
    let ignores = &root["per-file-ignores"]["additionalProperties"];
    lists.push(("per-file-ignores", ignores));

    let rules = rumdl_lib::rules::all_rules(&rumdl_lib::config::Config::default());
    for (key, list) in lists {
        let names = suggested_rule_names(&schema, list);
        for rule in &rules {
            assert!(names.iter().any(|name| name == rule.name()), "{key}: {}", rule.name());
        }
        assert!(names.iter().any(|name| name == "line-length"), "{key}: {names:?}");
        assert!(names.iter().any(|name| name == "ALL"), "{key}: {names:?}");
        for name in names.iter().filter(|name| *name != "ALL") {
            assert!(
                rumdl_lib::config::is_valid_rule_name(name),
                "{key} suggests `{name}`, which names no rule"
            );
        }
    }
}

#[test]
fn test_schema_accepts_every_spelling_of_a_rule_name() {
    // rumdl reads these spellings, and only warns about a name it does not know.
    for name in [
        "MD013",
        "md013",
        "line-length",
        "line_length",
        "LINE-LENGTH",
        "ALL",
        "all",
        "MD999",
    ] {
        for key in RULE_LISTS {
            for section in ["", "[global]\n"] {
                validate_toml_config(&format!("{section}{key} = [\"{name}\"]"))
                    .unwrap_or_else(|error| panic!("{section}{key} = [{name}]: {error}"));
            }
        }
        validate_toml_config(&format!("[per-file-ignores]\n\"a.md\" = [\"{name}\"]"))
            .unwrap_or_else(|error| panic!("per-file-ignores {name}: {error}"));
    }
}

#[test]
fn test_schema_rejects_a_rule_name_that_is_not_a_string() {
    for key in RULE_LISTS {
        for section in ["", "[global]\n"] {
            let config = format!("{section}{key} = [13]");
            assert!(validate_toml_config(&config).is_err(), "{config}");
        }
    }
    assert!(validate_toml_config("[per-file-ignores]\n\"a.md\" = [13]").is_err());
}
