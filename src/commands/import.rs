//! Handler for the `import` command.

use colored::*;
use std::fs;
use std::path::Path;

use clap::ValueEnum;
use indexmap::IndexMap;

use rumdl_lib::config::{ConfigFileKind, ConfigSource, SourcedConfigFragment};
use rumdl_lib::exit_codes::exit;
use rumdl_lib::rule::Severity;

#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum Format {
    Toml,
    Json,
}

/// The format to write in: the one asked for, else the one that rumdl reads `output` as.
///
/// The result is an error when rumdl could not read the file back.
fn output_format(output: Option<&str>, asked: Option<Format>) -> Result<Format, String> {
    let Some(output) = output else {
        return Ok(asked.unwrap_or(Format::Toml));
    };
    match (ConfigFileKind::of(Path::new(output)), asked) {
        (ConfigFileKind::Toml, None | Some(Format::Toml)) => Ok(Format::Toml),
        (ConfigFileKind::Json, None | Some(Format::Json)) => Ok(Format::Json),
        (ConfigFileKind::Toml, Some(Format::Json)) => Err(format!(
            "rumdl reads '{output}' as TOML, not as JSON. Leave out '--format json', or choose a name that ends in .json"
        )),
        (ConfigFileKind::Json, Some(Format::Toml)) => Err(format!(
            "rumdl reads '{output}' as JSON, not as TOML. Leave out '--format toml', or choose a name that ends in .toml"
        )),
        (ConfigFileKind::Markdownlint, _) => Err(format!(
            "rumdl reads '{output}' as a markdownlint config, not as its own. Choose a name such as .rumdl.toml or \
             rumdl-config.json"
        )),
    }
}

/// Handle the import command: convert markdownlint config to rumdl format.
pub fn handle_import(file: String, output: Option<String>, format: Option<Format>, dry_run: bool) {
    use rumdl_lib::markdownlint_config;

    let format = output_format(output.as_deref(), format).unwrap_or_else(|e| {
        eprintln!("{}: {e}", "Error".red().bold());
        exit::tool_error();
    });

    // Load the markdownlint config file
    let ml_config = match markdownlint_config::load_markdownlint_config(&file) {
        Ok(config) => config,
        Err(e) => {
            eprintln!("{}: {}", "Import error".red().bold(), e);
            exit::tool_error();
        }
    };

    // Convert to rumdl config format
    let mut fragment = ml_config.map_to_sourced_rumdl_config_fragment(Some(&file));

    // The patterns of markdownlint-cli2 do not mean the same as those of `exclude`.
    if markdownlint_config::read_cli2_ignores(&file)
        .map_or(true, |ignores| ignores.is_some_and(|list| !list.is_empty()))
    {
        fragment.load_warnings.push(format!(
            "Not importing 'ignores' from {file}: use the 'exclude' setting of rumdl to skip files"
        ));
    }

    for warning in &fragment.load_warnings {
        eprintln!("{} {warning}", rumdl_lib::utils::warning_label("config warning"));
    }

    // Determine if we're outputting to pyproject.toml
    let is_pyproject = output
        .as_ref()
        .is_some_and(|p| Path::new(p).file_name().is_some_and(|name| name == "pyproject.toml"));

    // Generate the output
    let output_content = match format {
        Format::Toml => generate_toml_output(&fragment, is_pyproject),
        Format::Json => generate_json_output(&fragment),
    };

    if dry_run {
        // Content already ends with a single newline; use print! to avoid adding another
        print!("{output_content}");
    } else {
        // Write to output file
        let output_path = output.as_deref().unwrap_or(match format {
            Format::Json => "rumdl-config.json",
            Format::Toml => ".rumdl.toml",
        });

        if Path::new(output_path).exists() {
            eprintln!("{}: Output file '{}' already exists", "Error".red().bold(), output_path);
            exit::tool_error();
        }

        match fs::write(output_path, output_content) {
            Ok(()) => {
                println!("Converted markdownlint config from '{file}' to '{output_path}'");
                println!("You can now use: rumdl check --config {output_path} .");
            }
            Err(e) => {
                eprintln!("{}: Failed to write to '{}': {}", "Error".red().bold(), output_path, e);
                exit::tool_error();
            }
        }
    }
}

/// The sections of the rumdl config, in the order in which they are written.
type Sections = IndexMap<String, IndexMap<String, toml::Value>>;

fn sections(fragment: &SourcedConfigFragment) -> Sections {
    let mut sections = Sections::new();

    // An empty list that was set has a meaning of its own: `enable = []` turns every rule off.
    let lists = [
        ("enable", &fragment.global.enable),
        ("disable", &fragment.global.disable),
    ];
    for (name, list) in lists {
        if list.source != ConfigSource::Default {
            let global = sections.entry("global".to_string()).or_default();
            global.insert(name.to_string(), list.value.clone().into());
        }
    }

    for (rule, config) in &fragment.rules {
        let mut section = IndexMap::new();
        if let Some(severity) = &config.severity {
            section.insert("severity".to_string(), severity_text(severity.value).into());
        }
        for (option, value) in &config.values {
            section.insert(option.clone(), value.value.clone());
        }
        if !section.is_empty() {
            let name = fragment.rule_display_names.get(rule).unwrap_or(rule);
            sections.insert(name.clone(), section);
        }
    }
    sections
}

fn severity_text(severity: Severity) -> &'static str {
    match severity {
        Severity::Error => "error",
        Severity::Warning => "warning",
        Severity::Info => "info",
    }
}

fn generate_toml_output(fragment: &SourcedConfigFragment, is_pyproject: bool) -> String {
    let sections = sections(fragment);
    let output = if is_pyproject {
        toml::to_string(&IndexMap::from([("tool", IndexMap::from([("rumdl", sections)]))]))
    } else {
        toml::to_string(&sections)
    };
    output.unwrap_or_else(|e| {
        eprintln!("{}: Failed to serialize to TOML: {}", "Error".red().bold(), e);
        exit::tool_error();
    })
}

fn generate_json_output(fragment: &SourcedConfigFragment) -> String {
    let mut sections = sections(fragment);
    // This table is what tells a rumdl config in JSON from a markdownlint config.
    if !sections.contains_key("global") {
        sections.shift_insert(0, "global".to_string(), IndexMap::new());
    }
    let mut json = serde_json::to_string_pretty(&sections).unwrap_or_else(|e| {
        eprintln!("{}: Failed to serialize to JSON: {}", "Error".red().bold(), e);
        exit::tool_error();
    });
    json.push('\n');
    json
}

#[cfg(test)]
mod tests {
    use super::*;
    use rumdl_lib::markdownlint_config::MarkdownlintConfig;

    #[test]
    fn test_generate_toml_output_with_display_names() {
        let mut config_map = IndexMap::new();
        config_map.insert(
            "line-length".to_string(),
            serde_json::Value::Object({
                let mut map = serde_json::Map::new();
                map.insert(
                    "line_length".to_string(),
                    serde_json::Value::Number(serde_json::Number::from(120)),
                );
                map
            }),
        );

        let mdl_config = MarkdownlintConfig(config_map);
        let fragment = mdl_config.map_to_sourced_rumdl_config_fragment(Some("test.json"));

        let toml_output = generate_toml_output(&fragment, false);
        assert!(
            toml_output.contains("[line-length]"),
            "TOML output should use alias 'line-length', got:\n{toml_output}"
        );
        assert!(
            !toml_output.contains("[MD013]"),
            "TOML output should NOT contain canonical ID 'MD013', got:\n{toml_output}"
        );
    }

    #[test]
    fn test_generate_toml_output_with_canonical_ids() {
        let mut config_map = IndexMap::new();
        config_map.insert(
            "MD013".to_string(),
            serde_json::Value::Object({
                let mut map = serde_json::Map::new();
                map.insert(
                    "line_length".to_string(),
                    serde_json::Value::Number(serde_json::Number::from(120)),
                );
                map
            }),
        );

        let mdl_config = MarkdownlintConfig(config_map);
        let fragment = mdl_config.map_to_sourced_rumdl_config_fragment(Some("test.json"));

        let toml_output = generate_toml_output(&fragment, false);
        assert!(
            toml_output.contains("[MD013]"),
            "TOML output should use canonical ID 'MD013', got:\n{toml_output}"
        );
    }

    #[test]
    fn test_generate_toml_output_pyproject_with_display_names() {
        let mut config_map = IndexMap::new();
        config_map.insert(
            "line-length".to_string(),
            serde_json::Value::Object({
                let mut map = serde_json::Map::new();
                map.insert(
                    "line_length".to_string(),
                    serde_json::Value::Number(serde_json::Number::from(120)),
                );
                map
            }),
        );

        let mdl_config = MarkdownlintConfig(config_map);
        let fragment = mdl_config.map_to_sourced_rumdl_config_fragment(Some("test.json"));

        let toml_output = generate_toml_output(&fragment, true);
        assert!(
            toml_output.contains("[tool.rumdl.line-length]"),
            "pyproject TOML output should use alias with prefix, got:\n{toml_output}"
        );
    }

    #[test]
    fn test_generate_json_output_with_display_names() {
        let mut config_map = IndexMap::new();
        config_map.insert(
            "line-length".to_string(),
            serde_json::Value::Object({
                let mut map = serde_json::Map::new();
                map.insert(
                    "line_length".to_string(),
                    serde_json::Value::Number(serde_json::Number::from(120)),
                );
                map
            }),
        );

        let mdl_config = MarkdownlintConfig(config_map);
        let fragment = mdl_config.map_to_sourced_rumdl_config_fragment(Some("test.json"));

        let json_output = generate_json_output(&fragment);
        assert!(
            json_output.contains("\"line-length\""),
            "JSON output should use alias 'line-length', got:\n{json_output}"
        );
        assert!(
            !json_output.contains("\"MD013\""),
            "JSON output should NOT contain canonical ID 'MD013', got:\n{json_output}"
        );
    }

    #[test]
    fn test_generate_toml_output_disable_list_with_aliases() {
        let mut config_map = IndexMap::new();
        config_map.insert("line-length".to_string(), serde_json::Value::Bool(false));
        config_map.insert("no-bare-urls".to_string(), serde_json::Value::Bool(false));

        let mdl_config = MarkdownlintConfig(config_map);
        let fragment = mdl_config.map_to_sourced_rumdl_config_fragment(Some("test.json"));

        let toml_output = generate_toml_output(&fragment, false);
        assert!(
            toml_output.contains("line-length") && toml_output.contains("no-bare-urls"),
            "TOML disable list should use aliases, got:\n{toml_output}"
        );
        assert!(
            !toml_output.contains("MD013") && !toml_output.contains("MD034"),
            "TOML disable list should NOT contain canonical IDs, got:\n{toml_output}"
        );
    }

    #[test]
    fn test_generate_json_output_disable_list_with_aliases() {
        let mut config_map = IndexMap::new();
        config_map.insert("line-length".to_string(), serde_json::Value::Bool(false));
        config_map.insert("no-bare-urls".to_string(), serde_json::Value::Bool(false));

        let mdl_config = MarkdownlintConfig(config_map);
        let fragment = mdl_config.map_to_sourced_rumdl_config_fragment(Some("test.json"));

        let json_output = generate_json_output(&fragment);
        assert!(
            json_output.contains("line-length") && json_output.contains("no-bare-urls"),
            "JSON disable list should use aliases, got:\n{json_output}"
        );
        assert!(
            !json_output.contains("MD013") && !json_output.contains("MD034"),
            "JSON disable list should NOT contain canonical IDs, got:\n{json_output}"
        );
    }

    /// rumdl knows no rule by the name of a tag, so an import writes the IDs of its rules.
    #[test]
    fn a_tag_is_imported_as_the_ids_of_its_rules() {
        let config: MarkdownlintConfig =
            serde_json::from_str(r#"{"blockquote": false, "html": {"allowed_elements": ["br"]}}"#).unwrap();
        let fragment = config.map_to_sourced_rumdl_config_fragment(Some("test.json"));

        let toml: toml::Value = toml::from_str(&generate_toml_output(&fragment, false)).unwrap();
        assert_eq!(toml["global"]["disable"], toml::Value::from(vec!["MD027", "MD028"]));
        assert_eq!(toml["MD033"]["allowed-elements"], toml::Value::from(vec!["br"]));

        let json: serde_json::Value = serde_json::from_str(&generate_json_output(&fragment)).unwrap();
        assert_eq!(json["global"]["disable"], serde_json::json!(["MD027", "MD028"]));
        assert_eq!(json["MD033"]["allowed-elements"], serde_json::json!(["br"]));
    }

    #[test]
    fn a_rule_without_settings_gets_no_section() {
        let config: MarkdownlintConfig = serde_json::from_str(r#"{"MD013": {}, "MD009": false}"#).unwrap();
        let fragment = config.map_to_sourced_rumdl_config_fragment(Some("test.json"));

        assert_eq!(
            generate_toml_output(&fragment, false),
            "[global]\ndisable = [\"MD009\"]\n"
        );
    }

    /// Without the empty list, every rule would be on.
    #[test]
    fn default_false_is_imported_as_an_empty_enable_list() {
        let config: MarkdownlintConfig = serde_json::from_str(r#"{"default": false}"#).unwrap();
        let fragment = config.map_to_sourced_rumdl_config_fragment(Some("test.json"));

        assert_eq!(generate_toml_output(&fragment, false), "[global]\nenable = []\n");
        assert_eq!(
            generate_toml_output(&fragment, true),
            "[tool.rumdl.global]\nenable = []\n"
        );
        let json: serde_json::Value = serde_json::from_str(&generate_json_output(&fragment)).unwrap();
        assert_eq!(json, serde_json::json!({"global": {"enable": []}}));
    }
}
