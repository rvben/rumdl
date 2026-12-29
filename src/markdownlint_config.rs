//!
//! This module handles parsing and mapping markdownlint config files (JSON/YAML) to rumdl's internal config format.
//! It provides mapping from markdownlint rule keys to rumdl rule keys and provenance tracking for configuration values.

use crate::config::{
    ConfigOrigin, ConfigRef, ConfigSource, RULE_ALIAS_MAP, SourcedConfig, SourcedConfigFragment, SourcedValue,
    suggest_similar_key,
};
use crate::rule::Severity;
use indexmap::IndexMap;
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use std::fs;

/// A markdownlint config: rule names, aliases and tags with their values. The
/// order counts, because a later entry overrides an earlier one for the same rule.
#[derive(Debug, Deserialize)]
pub struct MarkdownlintConfig(pub IndexMap<String, serde_json::Value>);

/// The rules each tag of markdownlint stands for.
const TAGS: &[(&str, &[&str])] = &[
    ("accessibility", &["MD045", "MD059"]),
    ("atx", &["MD018", "MD019"]),
    ("atx_closed", &["MD020", "MD021"]),
    ("blank_lines", &["MD012", "MD022", "MD031", "MD032", "MD047"]),
    ("blockquote", &["MD027", "MD028"]),
    ("bullet", &["MD004", "MD005", "MD007", "MD032"]),
    ("code", &["MD014", "MD031", "MD038", "MD040", "MD046", "MD048"]),
    ("emphasis", &["MD036", "MD037", "MD049", "MD050"]),
    ("hard_tab", &["MD010"]),
    (
        "headings",
        &[
            "MD001", "MD003", "MD018", "MD019", "MD020", "MD021", "MD022", "MD023", "MD024", "MD025", "MD026", "MD036",
            "MD041", "MD043",
        ],
    ),
    ("hr", &["MD035"]),
    ("html", &["MD033"]),
    ("images", &["MD045", "MD052", "MD053", "MD054"]),
    ("indentation", &["MD005", "MD007", "MD027"]),
    ("language", &["MD040"]),
    ("line_length", &["MD013"]),
    (
        "links",
        &[
            "MD011", "MD034", "MD039", "MD042", "MD051", "MD052", "MD053", "MD054", "MD059",
        ],
    ),
    ("ol", &["MD029", "MD030", "MD032"]),
    ("spaces", &["MD018", "MD019", "MD020", "MD021", "MD023"]),
    ("spelling", &["MD044"]),
    ("table", &["MD055", "MD056", "MD058", "MD060"]),
    ("ul", &["MD004", "MD005", "MD007", "MD030", "MD032"]),
    ("url", &["MD034"]),
    (
        "whitespace",
        &[
            "MD009", "MD010", "MD012", "MD027", "MD028", "MD030", "MD037", "MD038", "MD039",
        ],
    ),
];

/// Names that set no rule: those of markdownlint itself, and the options of
/// markdownlint-cli2, which stand beside `config` in its files and are read as
/// entries where such a file has no `config`.
const OTHER_NAMES: &[&str] = &[
    "$schema",
    "config",
    "customRules",
    "extends",
    "fix",
    "frontMatter",
    "gitignore",
    "globs",
    "ignores",
    "markdownItPlugins",
    "modulePaths",
    "noBanner",
    "noInlineConfig",
    "noProgress",
    "outputFormatters",
    "overrides",
    "showFound",
];

/// Drop JSONC comments and the trailing comma allowed after the last
/// member of an object or element of an array.
pub(crate) fn strip_jsonc_comments(content: &str) -> String {
    let mut result = String::with_capacity(content.len());
    let mut chars = content.chars().peekable();
    let mut in_string = false;
    let mut escape = false;
    let mut line_comment = false;
    let mut block_comment = false;

    while let Some(ch) = chars.next() {
        if line_comment {
            if matches!(ch, '\r' | '\n') {
                line_comment = false;
                result.push(ch);
            }
            continue;
        }

        if block_comment {
            if ch == '*' && matches!(chars.peek(), Some('/')) {
                chars.next();
                block_comment = false;
            } else if matches!(ch, '\r' | '\n') {
                result.push(ch);
            }
            continue;
        }

        if in_string {
            result.push(ch);
            if escape {
                escape = false;
            } else if ch == '\\' {
                escape = true;
            } else if ch == '"' {
                in_string = false;
            }
            continue;
        }

        if ch == '"' {
            in_string = true;
            result.push(ch);
            continue;
        }

        if ch == '/' {
            match chars.peek() {
                Some('/') => {
                    chars.next();
                    line_comment = true;
                    continue;
                }
                Some('*') => {
                    chars.next();
                    // A comment separates tokens. In particular 1/*...*/2
                    // must not become the valid number 12.
                    if !result.is_empty() && !result.ends_with(char::is_whitespace) {
                        result.push(' ');
                    }
                    block_comment = true;
                    continue;
                }
                _ => {}
            }
        }

        if matches!(ch, '}' | ']') {
            const WS: [char; 4] = [' ', '\t', '\n', '\r'];
            if let Some(prefix) = result.trim_end_matches(WS).strip_suffix(',')
                && let Some(previous) = prefix.trim_end_matches(WS).chars().next_back()
                && !matches!(previous, '[' | '{' | ',' | ':')
            {
                result.remove(prefix.len());
            }
        }

        result.push(ch);
    }

    if block_comment {
        // Leave the opener for the JSON parser to reject even after a complete value.
        result.push_str("/*");
    }
    result
}

/// Load a markdownlint config file (JSON or YAML) from the given path.
/// Supports both flat markdownlint format and markdownlint-cli2 format
/// where rules are nested under a top-level `config:` key.
/// Parse with insertion order intact: CLI2 uses JavaScript object spread, then
/// markdownlint resolves aliases in property order. Resolving aliases before
/// spreading would change precedence when an existing property is overwritten.
fn read_markdownlint_options(path: &str) -> Result<IndexMap<String, serde_json::Value>, String> {
    let content = fs::read_to_string(path).map_err(|e| format!("Failed to read config file {path}: {e}"))?;
    let name = path.to_ascii_lowercase();
    if name.ends_with(".json") || name.ends_with(".jsonc") {
        serde_json::from_str(&strip_jsonc_comments(&content)).map_err(|e| format!("Failed to parse JSON {path}: {e}"))
    } else if name.ends_with(".yaml") || name.ends_with(".yml") {
        serde_saphyr::from_str_with_options(&content, crate::utils::yaml::options())
            .map_err(|e| format!("Failed to parse YAML {path}: {e}"))
    } else {
        serde_json::from_str(&strip_jsonc_comments(&content))
            .or_else(|_| serde_saphyr::from_str_with_options(&content, crate::utils::yaml::options()))
            .map_err(|e| format!("Failed to parse config {path}: {e}"))
    }
}

pub fn load_markdownlint_config(path: &str) -> Result<MarkdownlintConfig, String> {
    load_markdownlint_cli2_chain(&[path])
}

/// Whether a CLI2 options file supplies rule configuration.
pub(crate) fn declares_cli2_config(path: &str) -> bool {
    read_markdownlint_options(path).is_ok_and(|options| options.get("config").is_some_and(|config| !config.is_null()))
}

/// Read the CLI2 file-selection option without treating it as a lint rule.
pub fn read_cli2_ignores(path: &str) -> Result<Option<Vec<String>>, String> {
    let options = read_markdownlint_options(path)?;
    options
        .get("ignores")
        .map(|value| serde_json::from_value(value.clone()).map_err(|e| format!("Invalid CLI2 ignores in {path}: {e}")))
        .transpose()
}

/// Merge the files in order, a later one overwriting the entries it repeats.
/// Also returns the file each entry comes from.
fn resolve_markdownlint_chain(paths: &[&str]) -> Result<(MarkdownlintConfig, HashMap<String, String>), String> {
    let mut entries = IndexMap::new();
    let mut origins = HashMap::new();
    for path in paths {
        let options = read_markdownlint_options(path)?;
        let rules = if let Some(mapping) = options.get("config").and_then(|v| v.as_object()) {
            mapping.iter().map(|(k, v)| (k.clone(), v.clone())).collect()
        } else {
            options
        };
        for (key, value) in rules {
            origins.insert(key.clone(), (*path).to_string());
            entries.insert(key, value);
        }
    }
    Ok((MarkdownlintConfig(entries), origins))
}

/// Load CLI2 rule maps using shallow, ordered JavaScript object-spread semantics.
pub fn load_markdownlint_cli2_chain(paths: &[&str]) -> Result<MarkdownlintConfig, String> {
    resolve_markdownlint_chain(paths).map(|(config, _)| config)
}

pub(crate) fn load_sourced_markdownlint_chain(paths: &[&str]) -> Result<SourcedConfigFragment, String> {
    let (config, origins) = resolve_markdownlint_chain(paths)?;
    Ok(config.map_to_fragment(paths.last().copied(), &origins))
}

/// Mapping table from markdownlint rule keys/aliases to rumdl rule keys
/// Convert a rule name (which may be an alias like "line-length") to the canonical rule ID (like "MD013").
/// Returns None if the rule name is not recognized.
pub fn markdownlint_to_rumdl_rule_key(key: &str) -> Option<&'static str> {
    // Use the shared alias resolution function from config module
    crate::config::resolve_rule_name_alias(key)
}

/// The rules an entry of a markdownlint config sets: the one it names, or all
/// rules of the tag it names.
fn rules_set_by(key: &str) -> Vec<&'static str> {
    match markdownlint_to_rumdl_rule_key(key) {
        Some(rule) => vec![rule],
        None => TAGS
            .iter()
            .find(|(tag, _)| key.eq_ignore_ascii_case(tag))
            .map_or_else(Vec::new, |(_, rules)| rules.to_vec()),
    }
}

/// The warning about an entry that names no rule and no tag.
fn unknown_rule_warning(key: &str, file: &str) -> String {
    let warning = format!("Unknown rule in {file}: {key}");
    // IDs that look alike belong to unrelated rules. MD002, for one, is a rule that
    // markdownlint has removed, not a misspelled MD001.
    if let Some((prefix, number)) = key.split_at_checked(2)
        && prefix.eq_ignore_ascii_case("MD")
        && number.bytes().all(|byte| byte.is_ascii_digit())
    {
        return warning;
    }
    // Any short name is within two edits of a tag like `ol`.
    let tags = TAGS.iter().map(|(tag, _)| *tag).filter(|tag| tag.len() > 3);
    let names: Vec<String> = RULE_ALIAS_MAP
        .keys()
        .map(|name| {
            if name.starts_with("MD") {
                (*name).to_string()
            } else {
                name.to_lowercase()
            }
        })
        .chain(tags.chain(["default"]).map(str::to_string))
        .collect();
    match suggest_similar_key(key, &names) {
        Some(name) => format!("{warning} (did you mean: {name}?)"),
        None => warning,
    }
}

fn normalize_toml_table_keys(val: toml::Value) -> toml::Value {
    match val {
        toml::Value::Table(table) => {
            let mut new_table = toml::map::Map::new();
            for (k, v) in table {
                let norm_k = crate::config::normalize_key(&k);
                new_table.insert(norm_k, normalize_toml_table_keys(v));
            }
            toml::Value::Table(new_table)
        }
        toml::Value::Array(arr) => toml::Value::Array(arr.into_iter().map(normalize_toml_table_keys).collect()),
        other => other,
    }
}

/// Whether markdownlint reads a value as "on": it tests a rule's setting and
/// `default` for being truthy in the JavaScript sense.
fn is_truthy(value: &serde_json::Value) -> bool {
    match value {
        serde_json::Value::Null => false,
        serde_json::Value::Bool(value) => *value,
        serde_json::Value::Number(value) => value.as_f64() != Some(0.0),
        serde_json::Value::String(value) => !value.is_empty(),
        serde_json::Value::Array(_) | serde_json::Value::Object(_) => true,
    }
}

const SOURCE: ConfigSource = ConfigSource::ProjectConfig;

/// A value the file at `origin` sets.
fn sourced<T>(value: T, origin: &Option<String>) -> SourcedValue<T> {
    SourcedValue {
        value,
        source: SOURCE,
        origin: origin.clone(),
    }
}

/// The severity a rule or `default` is set to when it is given a severity
/// instead of `true`.
fn severity_name(value: &serde_json::Value) -> Option<Severity> {
    match value.as_str() {
        Some("error") => Some(Severity::Error),
        Some("warning") => Some(Severity::Warning),
        _ => None,
    }
}

/// What one entry of a markdownlint config sets for each of its rules.
struct Setting {
    enabled: bool,
    severity: Option<Severity>,
    /// The options with their rumdl names, or `None` when the entry only turns its
    /// rules on or off.
    options: Option<Vec<(String, toml::Value)>>,
}

impl Setting {
    /// Read `value`, the entry `key` in `file`, whose rules are `rules`.
    fn read(key: &str, value: &serde_json::Value, rules: &[&str], file: &str, warnings: &mut Vec<String>) -> Self {
        // An option belongs to one rule, so a tag of several rules takes none.
        let single = match rules {
            [rule] => Some(*rule),
            _ => None,
        };
        let subject = single.map_or_else(|| format!("tag '{key}'"), |rule| format!("rule {rule}"));
        let state = |enabled: bool| {
            let subject = if single.is_some() {
                "The rule is"
            } else {
                "Its rules are"
            };
            format!("{subject} {}", if enabled { "enabled" } else { "disabled" })
        };

        let table = match value {
            serde_json::Value::Bool(_) => None,
            serde_json::Value::Object(table) => Some(table.clone()),
            // A bare number for MD013 is its line length.
            serde_json::Value::Number(number) if single == Some("MD013") && number.is_i64() => {
                Some(serde_json::Map::from_iter([("line-length".to_string(), value.clone())]))
            }
            // A severity on its own is short for a table that has only a severity.
            _ if severity_name(value).is_some() => {
                Some(serde_json::Map::from_iter([("severity".to_string(), value.clone())]))
            }
            _ => {
                let (expected, defaults) = match single {
                    Some(_) => (
                        "true, false, \"error\", \"warning\" or a table of options",
                        " with its default options",
                    ),
                    None => ("true, false, \"error\" or \"warning\"", " with their default options"),
                };
                let enabled = is_truthy(value);
                warnings.push(format!(
                    "Expected {expected} for {subject} in {file}, found {}. {}{}, as in markdownlint",
                    describe(value),
                    state(enabled),
                    if enabled { defaults } else { "" }
                ));
                None
            }
        };
        let Some(table) = table else {
            return Self {
                enabled: is_truthy(value),
                severity: None,
                options: None,
            };
        };

        let mut enabled = true;
        let mut severity = None;
        let mut options = Vec::new();
        for (option, value) in table {
            if option == "enabled" {
                enabled = is_truthy(&value);
                if !value.is_boolean() {
                    warnings.push(format!(
                        "Expected true or false for option 'enabled' of {subject} in {file}, found {}. {}, as in \
                         markdownlint",
                        describe(&value),
                        state(enabled)
                    ));
                }
                options.push((option, toml::Value::Boolean(enabled)));
                continue;
            }
            let Ok(toml_value) = serde_json::from_value::<toml::Value>(value.clone()) else {
                warnings.push(format!(
                    "Ignoring option '{option}' for {subject} in {file}: its value is or contains {}",
                    if value.is_number() {
                        "a number that is too large"
                    } else {
                        "null"
                    }
                ));
                continue;
            };
            let normalized = crate::config::normalize_key(&option);
            if normalized == "severity" {
                match Severity::deserialize(value) {
                    Ok(value) => severity = Some(value),
                    Err(_) => warnings.push(crate::config::severity_warning(
                        &subject,
                        toml_value.as_str(),
                        toml_value.type_str(),
                        ConfigRef::new(file, ConfigOrigin::Direct),
                    )),
                }
                continue;
            }
            let Some(rule) = single else {
                warnings.push(format!(
                    "Ignoring option '{option}' for {subject} in {file}: set it for the rule it belongs to"
                ));
                continue;
            };
            let option = crate::config::validation_registry()
                .canonical_config_key(rule, &normalized)
                .unwrap_or(&normalized)
                .to_string();
            options.push((option, normalize_toml_table_keys(toml_value)));
        }
        Self {
            enabled,
            severity,
            options: Some(options),
        }
    }
}

/// Map a MarkdownlintConfig to rumdl's internal Config format
impl MarkdownlintConfig {
    /// Map to a SourcedConfig, tracking provenance as Markdownlint for all values.
    pub fn map_to_sourced_rumdl_config(&self, file_path: Option<&str>) -> SourcedConfig {
        let mut fragment = self.map_to_sourced_rumdl_config_fragment(file_path);
        // The fragment keeps the spelling of the file, for `rumdl import`.
        for list in [&mut fragment.global.enable, &mut fragment.global.disable] {
            for name in &mut list.value {
                if let Some(rule) = markdownlint_to_rumdl_rule_key(name) {
                    *name = rule.to_string();
                }
            }
        }
        let mut sourced = SourcedConfig::default();
        sourced.global = fragment.global;
        sourced.rules = fragment.rules;
        sourced.discovery_warnings = fragment.load_warnings;
        sourced.loaded_files.extend(file_path.map(str::to_string));
        sourced
    }

    /// Map to a SourcedConfigFragment, for use in config loading.
    pub fn map_to_sourced_rumdl_config_fragment(&self, file_path: Option<&str>) -> SourcedConfigFragment {
        self.map_to_fragment(file_path, &HashMap::new())
    }

    /// The `default` setting, whose name markdownlint reads in any case.
    fn default_entry(&self) -> Option<(&String, &serde_json::Value)> {
        self.0.iter().find(|(key, _)| key.eq_ignore_ascii_case("default"))
    }

    /// Map the settings, attributing each to the file `origins` has for its entry
    /// and otherwise to `file_path`.
    fn map_to_fragment(&self, file_path: Option<&str>, origins: &HashMap<String, String>) -> SourcedConfigFragment {
        let mut fragment = SourcedConfigFragment::default();
        let origin_of = |key: &str| origins.get(key).cloned().or_else(|| file_path.map(str::to_string));
        let display = |origin: &Option<String>| match origin {
            Some(path) => crate::config::to_relative_display_path(path),
            None => "the markdownlint config".to_string(),
        };

        // `default` decides whether a rule that is not mentioned is on. When it is
        // off, only the rules the file turns on or configures are enabled.
        let default_enabled = match self.default_entry() {
            None => true,
            Some((key, value)) => {
                let enabled = is_truthy(value);
                let file = display(&origin_of(key));
                match (value, severity_name(value)) {
                    // `true` gives every rule the severity "error" as well.
                    (serde_json::Value::Bool(_), _) | (_, Some(Severity::Error)) => {}
                    (_, Some(_)) => fragment.load_warnings.push(format!(
                        "Ignoring the severity {value} for 'default' in {file}: rumdl sets a severity per rule. \
                         All rules are enabled"
                    )),
                    _ => fragment.load_warnings.push(format!(
                        "Expected true or false for 'default' in {file}, found {}. Rules are {} by default, as in \
                         markdownlint",
                        describe(value),
                        if enabled { "enabled" } else { "disabled" }
                    )),
                }
                enabled
            }
        };

        // The last entry that sets a rule decides about it.
        let mut deciding = HashMap::new();
        for key in self.0.keys() {
            for rule in rules_set_by(key) {
                deciding.insert(rule, key);
            }
        }

        let mut disabled_rules = Vec::new();
        let mut disabled_by = HashSet::new();
        let mut enabled_rules = Vec::new();

        for (key, value) in &self.0 {
            let origin = origin_of(key);
            let file = display(&origin);
            let rules = rules_set_by(key);
            if rules.is_empty() {
                if key == "extends" && is_truthy(value) {
                    fragment.load_warnings.push(format!(
                        "Ignoring 'extends' in {file}: rumdl does not apply the settings of {}",
                        value
                            .as_str()
                            .map_or_else(|| describe(value), |target| format!("'{target}'"))
                    ));
                } else if !key.eq_ignore_ascii_case("default") && !OTHER_NAMES.contains(&key.as_str()) {
                    fragment.load_warnings.push(unknown_rule_warning(key, &file));
                }
                continue;
            }

            let own_rules: Vec<_> = rules.iter().filter(|rule| deciding[*rule] == key).collect();
            if own_rules.is_empty() {
                continue;
            }
            let setting = Setting::read(key, value, &rules, &file, &mut fragment.load_warnings);

            for rule in own_rules {
                // Keep the spelling of the file for the output of `rumdl import`: a
                // rule the user calls "line-length" is written as [line-length].
                let display_name = if markdownlint_to_rumdl_rule_key(key).is_none() || key.eq_ignore_ascii_case(rule) {
                    rule.to_string()
                } else {
                    key.to_lowercase().replace('_', "-")
                };
                fragment
                    .rule_display_names
                    .insert(rule.to_string(), display_name.clone());

                if let Some(options) = &setting.options {
                    let rule_config = fragment.rules.entry(rule.to_string()).or_default();
                    rule_config.severity = setting.severity.map(|severity| sourced(severity, &origin));
                    for (option, value) in options {
                        rule_config
                            .values
                            .insert(option.clone(), sourced(value.clone(), &origin));
                    }
                    // markdownlint indents by a fixed amount, which is not rumdl's default.
                    // An entry without options of the rule means the same as `true`, which
                    // leaves the default in place.
                    if *rule == "MD007" && options.iter().any(|(option, _)| option != "enabled") {
                        rule_config
                            .values
                            .entry("style".to_string())
                            .or_insert_with(|| sourced(toml::Value::String("fixed".to_string()), &origin));
                    }
                }

                // A setting that repeats `default` adds nothing to either list.
                match (default_enabled, setting.enabled) {
                    (true, false) if !value.is_object() => {
                        disabled_rules.push(display_name);
                        disabled_by.insert(origin.clone());
                    }
                    (false, true) => enabled_rules.push(display_name),
                    _ => {}
                }
            }
        }

        if !disabled_rules.is_empty() {
            // The list belongs to a file only when all its entries do.
            let origin = match disabled_by.len() {
                1 => disabled_by.into_iter().next().flatten(),
                _ => None,
            };
            fragment.global.disable.push_override(disabled_rules, SOURCE, origin);
        }

        // When rules are off by default, always push the enable override (even if
        // empty) so the source changes from Default to ProjectConfig, signaling
        // that the enable list is authoritative. It is there because of `default`,
        // whichever files add rules to it.
        if let Some((key, _)) = self.default_entry()
            && !default_enabled
        {
            fragment
                .global
                .enable
                .push_override(enabled_rules, SOURCE, origin_of(key));
        }
        fragment
    }
}

/// A value as a warning about it names it.
pub(crate) fn describe(value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::Array(_) => "an array".to_string(),
        serde_json::Value::Object(_) => "a table".to_string(),
        value => value.to_string(),
    }
}

// NOTE: 'code-block-style' (MD046) and 'code-fence-style' (MD048) are distinct and must not be merged. See markdownlint docs for details.

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use tempfile::NamedTempFile;

    // ---- strip_jsonc_comments unit tests ----

    #[test]
    fn strip_jsonc_line_comment_removed() {
        let input = r#"{ "key": 1 } // trailing comment"#;
        assert_eq!(strip_jsonc_comments(input), r#"{ "key": 1 } "#);
    }

    #[test]
    fn strip_jsonc_block_comment_removed() {
        let input = r#"{ /* comment */ "key": 1 }"#;
        assert_eq!(strip_jsonc_comments(input), r#"{  "key": 1 }"#);
    }

    #[test]
    fn strip_jsonc_preserves_slash_slash_in_string() {
        // `//` inside a string literal must not be treated as a comment
        let input = r#"{ "url": "https://example.com" }"#;
        assert_eq!(strip_jsonc_comments(input), input);
    }

    #[test]
    fn strip_jsonc_preserves_block_comment_markers_in_string() {
        // `/*` and `*/` inside a string literal must not start/end a block comment
        let input = r#"{ "regex": "/* not a comment */" }"#;
        assert_eq!(strip_jsonc_comments(input), input);
    }

    #[test]
    fn strip_jsonc_slash_slash_inside_block_comment_is_ignored() {
        // `//` appearing inside a block comment must not end the block comment prematurely
        let input = "{ /* // still in block */ \"k\": 1 }";
        assert_eq!(strip_jsonc_comments(input), "{  \"k\": 1 }");
    }

    #[test]
    fn strip_jsonc_block_comment_newlines_preserved() {
        // Newlines inside block comments are kept so line numbers remain intact
        let input = "{\n/* line1\nline2 */\n\"k\": 1\n}";
        let result = strip_jsonc_comments(input);
        assert_eq!(result.lines().count(), input.lines().count());
    }

    #[test]
    fn strip_jsonc_unterminated_block_comment_drops_to_eof() {
        // Unterminated `/* ...` silently drops everything from the opener to EOF.
        // This produces invalid JSON, which the caller will detect and report.
        let input = r#"{ "k": 1 /* unclosed"#;
        let result = strip_jsonc_comments(input);
        assert!(
            !result.contains("unclosed"),
            "trailing content after /* should be dropped"
        );
        assert!(
            result.starts_with("{ \"k\": 1 "),
            "content before /* should be preserved"
        );
    }

    #[test]
    fn strip_jsonc_escaped_quote_in_string() {
        // Escaped `\"` inside a string must not end the string prematurely
        let input = r#"{ "msg": "say \"hi\" // still string" }"#;
        assert_eq!(strip_jsonc_comments(input), input);
    }

    #[test]
    fn jsonc_does_not_repair_invalid_values() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(".markdownlint.jsonc");
        for input in [
            "{,}",
            "{ /* comment */ , }",
            r#"{"MD033":{"allowed_elements":[ /* comment */ , ]}}"#,
            r#"{"MD013": false,,}"#,
            r#"{"MD013": ,}"#,
            r#"{"MD013": tr/* comment */ue,}"#,
            r#"{"MD013":{"line_length": 8/* comment */0,},}"#,
            r#"{"MD013": false,} /* unfinished"#,
            "{\"MD013\": false,\u{00a0}}",
        ] {
            fs::write(&path, input).unwrap();
            let error = load_markdownlint_config(path.to_str().unwrap()).unwrap_err();
            assert!(error.contains("Failed to parse JSON"), "{input}: {error}");
        }
    }

    #[test]
    fn jsonc_keeps_string_contents_and_line_endings() {
        let input = r#"{"names": ["\uD83C\uDF31", "\u0022,]", "\\", "\/\/",],}"#;
        let parsed: serde_json::Value = serde_json::from_str(&strip_jsonc_comments(input)).unwrap();
        assert_eq!(parsed["names"], serde_json::json!(["\u{1f331}", "\",]", "\\", "//"]));

        for newline in ["\r", "\r\n", "\n"] {
            let input = format!("{{// rules{newline}\"names\": [\"a,]\", \"b\\\" /* c */,}}\",], /* end */ }}");
            let result = strip_jsonc_comments(&input);
            assert!(result.contains(newline));
            let parsed: serde_json::Value = serde_json::from_str(&result).unwrap();
            assert_eq!(parsed["names"], serde_json::json!(["a,]", "b\" /* c */,}"]));
        }
    }

    #[test]
    fn strip_jsonc_trailing_commas_removed() {
        let input = "{ \"a\": [1, 2, ], \"b\": { \"c\": \",]\", // note\n }, /* end */ }";
        let result = strip_jsonc_comments(input);
        assert_eq!(result, "{ \"a\": [1, 2 ], \"b\": { \"c\": \",]\" \n }  }");
        // Only one comma may follow the last element.
        assert!(serde_json::from_str::<serde_json::Value>(&strip_jsonc_comments("[1,,]")).is_err());
    }

    // ---- markdownlint_to_rumdl_rule_key tests ----

    #[test]
    fn test_markdownlint_to_rumdl_rule_key() {
        // Test direct rule names
        assert_eq!(markdownlint_to_rumdl_rule_key("MD001"), Some("MD001"));
        assert_eq!(markdownlint_to_rumdl_rule_key("MD058"), Some("MD058"));

        // Test aliases with hyphens
        assert_eq!(markdownlint_to_rumdl_rule_key("heading-increment"), Some("MD001"));
        assert_eq!(markdownlint_to_rumdl_rule_key("HEADING-INCREMENT"), Some("MD001"));
        assert_eq!(markdownlint_to_rumdl_rule_key("ul-style"), Some("MD004"));
        assert_eq!(markdownlint_to_rumdl_rule_key("no-trailing-spaces"), Some("MD009"));
        assert_eq!(markdownlint_to_rumdl_rule_key("line-length"), Some("MD013"));
        assert_eq!(markdownlint_to_rumdl_rule_key("single-title"), Some("MD025"));
        assert_eq!(markdownlint_to_rumdl_rule_key("single-h1"), Some("MD025"));
        assert_eq!(markdownlint_to_rumdl_rule_key("no-bare-urls"), Some("MD034"));
        assert_eq!(markdownlint_to_rumdl_rule_key("code-block-style"), Some("MD046"));
        assert_eq!(markdownlint_to_rumdl_rule_key("code-fence-style"), Some("MD048"));

        // Test aliases with underscores (should also work)
        assert_eq!(markdownlint_to_rumdl_rule_key("heading_increment"), Some("MD001"));
        assert_eq!(markdownlint_to_rumdl_rule_key("HEADING_INCREMENT"), Some("MD001"));
        assert_eq!(markdownlint_to_rumdl_rule_key("ul_style"), Some("MD004"));
        assert_eq!(markdownlint_to_rumdl_rule_key("no_trailing_spaces"), Some("MD009"));
        assert_eq!(markdownlint_to_rumdl_rule_key("line_length"), Some("MD013"));
        assert_eq!(markdownlint_to_rumdl_rule_key("single_title"), Some("MD025"));
        assert_eq!(markdownlint_to_rumdl_rule_key("single_h1"), Some("MD025"));
        assert_eq!(markdownlint_to_rumdl_rule_key("no_bare_urls"), Some("MD034"));
        assert_eq!(markdownlint_to_rumdl_rule_key("code_block_style"), Some("MD046"));
        assert_eq!(markdownlint_to_rumdl_rule_key("code_fence_style"), Some("MD048"));

        // Test case insensitivity
        assert_eq!(markdownlint_to_rumdl_rule_key("md001"), Some("MD001"));
        assert_eq!(markdownlint_to_rumdl_rule_key("Md001"), Some("MD001"));
        assert_eq!(markdownlint_to_rumdl_rule_key("Line-Length"), Some("MD013"));
        assert_eq!(markdownlint_to_rumdl_rule_key("Line_Length"), Some("MD013"));

        // Test invalid keys
        assert_eq!(markdownlint_to_rumdl_rule_key("MD999"), None);
        assert_eq!(markdownlint_to_rumdl_rule_key("invalid-rule"), None);
        assert_eq!(markdownlint_to_rumdl_rule_key(""), None);
    }

    #[test]
    fn test_normalize_toml_table_keys() {
        use toml::map::Map;

        // Test table normalization
        let mut table = Map::new();
        table.insert("snake_case".to_string(), toml::Value::String("value1".to_string()));
        table.insert("kebab-case".to_string(), toml::Value::String("value2".to_string()));
        table.insert("MD013".to_string(), toml::Value::Integer(100));

        let normalized = normalize_toml_table_keys(toml::Value::Table(table));

        if let toml::Value::Table(norm_table) = normalized {
            assert!(norm_table.contains_key("snake-case"));
            assert!(norm_table.contains_key("kebab-case"));
            assert!(norm_table.contains_key("MD013"));
            assert_eq!(
                norm_table.get("snake-case").unwrap(),
                &toml::Value::String("value1".to_string())
            );
            assert_eq!(
                norm_table.get("kebab-case").unwrap(),
                &toml::Value::String("value2".to_string())
            );
        } else {
            panic!("Expected normalized value to be a table");
        }

        // Test array normalization
        let array = toml::Value::Array(vec![toml::Value::String("test".to_string()), toml::Value::Integer(42)]);
        let normalized_array = normalize_toml_table_keys(array.clone());
        assert_eq!(normalized_array, array);

        // Test simple value passthrough
        let simple = toml::Value::String("simple".to_string());
        assert_eq!(normalize_toml_table_keys(simple.clone()), simple);
    }

    #[test]
    fn test_load_markdownlint_config_json() {
        let mut temp_file = NamedTempFile::new().unwrap();
        writeln!(
            temp_file,
            r#"{{
            "MD013": {{ "line_length": 100 }},
            "MD025": true,
            "MD026": false,
            "heading-style": {{ "style": "atx" }}
        }}"#
        )
        .unwrap();

        let config = load_markdownlint_config(temp_file.path().to_str().unwrap()).unwrap();
        assert_eq!(config.0.len(), 4);
        assert!(config.0.contains_key("MD013"));
        assert!(config.0.contains_key("MD025"));
        assert!(config.0.contains_key("MD026"));
        assert!(config.0.contains_key("heading-style"));
    }

    #[test]
    fn test_load_markdownlint_config_with_trailing_commas() {
        let dir = tempfile::tempdir().unwrap();
        for filename in [".markdownlint.jsonc", ".markdownlint.json", ".markdownlint-cli2.jsonc"] {
            let path = dir.path().join(filename);
            fs::write(
                &path,
                "{\n  \"MD013\": false,\n  \"MD033\": { \"allowed_elements\": [\"br\", \"kbd\",], },\n}\n",
            )
            .unwrap();
            let config = load_markdownlint_config(path.to_str().unwrap()).unwrap();
            assert_eq!(config.0["MD013"], serde_json::json!(false), "{filename}");
            assert_eq!(
                config.0["MD033"],
                serde_json::json!({ "allowed_elements": ["br", "kbd"] }),
                "{filename}"
            );
        }
    }

    #[test]
    fn yaml_preserves_numeric_looking_names() {
        let dir = tempfile::tempdir().unwrap();
        for filename in [".markdownlint.yaml", ".markdownlint.yml", ".markdownlint"] {
            let path = dir.path().join(filename);
            std::fs::write(&path, "MD044:\n  names: [007, 1_000]\n").unwrap();
            let loaded = load_markdownlint_config(path.to_str().unwrap()).unwrap();
            let config = loaded.map_to_sourced_rumdl_config_fragment(None);
            assert_eq!(
                config.rules["MD044"].values["names"].value,
                toml::Value::Array(vec![
                    toml::Value::String("007".into()),
                    toml::Value::String("1_000".into())
                ]),
                "numeric-looking names must remain strings in {filename}"
            );
        }
    }

    #[test]
    fn test_load_markdownlint_config_yaml() {
        let mut temp_file = NamedTempFile::new().unwrap();
        writeln!(
            temp_file,
            r#"MD013:
  line_length: 120
MD025: true
MD026: false
ul-style:
  style: dash"#
        )
        .unwrap();

        let path = temp_file.path().with_extension("yaml");
        std::fs::rename(temp_file.path(), &path).unwrap();

        let config = load_markdownlint_config(path.to_str().unwrap()).unwrap();
        assert_eq!(config.0.len(), 4);
        assert!(config.0.contains_key("MD013"));
        assert!(config.0.contains_key("ul-style"));
    }

    #[test]
    fn test_load_markdownlint_config_invalid() {
        let mut temp_file = NamedTempFile::new().unwrap();
        writeln!(temp_file, "invalid json/yaml content {{").unwrap();

        let result = load_markdownlint_config(temp_file.path().to_str().unwrap());
        assert!(result.is_err());
    }

    #[test]
    fn test_load_markdownlint_config_nonexistent() {
        let result = load_markdownlint_config("/nonexistent/file.json");
        assert!(result.is_err());
        assert!(result.unwrap_err().contains("Failed to read config file"));
    }

    #[test]
    fn test_map_to_sourced_rumdl_config() {
        let mut config_map = IndexMap::new();
        config_map.insert(
            "MD013".to_string(),
            serde_json::Value::Object({
                let mut map = serde_json::Map::new();
                map.insert(
                    "line_length".to_string(),
                    serde_json::Value::Number(serde_json::Number::from(100)),
                );
                map
            }),
        );
        config_map.insert("MD025".to_string(), serde_json::Value::Bool(true));
        config_map.insert("MD026".to_string(), serde_json::Value::Bool(false));

        let mdl_config = MarkdownlintConfig(config_map);
        let sourced_config = mdl_config.map_to_sourced_rumdl_config(Some("test.json"));

        // Check MD013 mapping
        assert!(sourced_config.rules.contains_key("MD013"));
        let md013_config = &sourced_config.rules["MD013"];
        assert!(md013_config.values.contains_key("line-length"));
        assert_eq!(md013_config.values["line-length"].value, toml::Value::Integer(100));
        assert_eq!(md013_config.values["line-length"].source, ConfigSource::ProjectConfig);

        // Check that loaded_files is tracked
        assert_eq!(sourced_config.loaded_files.len(), 1);
        assert_eq!(sourced_config.loaded_files[0], "test.json");
    }

    #[test]
    fn test_fragment_reads_null_as_a_disabled_rule() {
        let mut config_map = IndexMap::new();
        config_map.insert("MD013".to_string(), serde_json::Value::Null);

        let mdl_config = MarkdownlintConfig(config_map);
        let fragment = mdl_config.map_to_sourced_rumdl_config_fragment(None);

        // markdownlint reads null as "off". No empty RuleConfig is left behind.
        assert_eq!(fragment.global.disable.value, ["MD013"]);
        assert!(
            !fragment.rules.contains_key("MD013"),
            "unconvertible MD013 value should not create a rules entry, got {:?}",
            fragment.rules.get("MD013")
        );
    }

    #[test]
    fn test_map_reads_null_as_a_disabled_rule() {
        let mut config_map = IndexMap::new();
        config_map.insert("MD013".to_string(), serde_json::Value::Null);

        let mdl_config = MarkdownlintConfig(config_map);
        let sourced = mdl_config.map_to_sourced_rumdl_config(None);
        assert!(sourced.rules.get("MD013").is_none_or(|r| r.values.is_empty()));
    }

    #[test]
    fn test_map_to_sourced_rumdl_config_fragment() {
        let mut config_map = IndexMap::new();

        // Test line-length alias for MD013 with numeric value
        config_map.insert(
            "line-length".to_string(),
            serde_json::Value::Number(serde_json::Number::from(120)),
        );

        // Test rule disable (false)
        config_map.insert("MD025".to_string(), serde_json::Value::Bool(false));

        // Test rule enable (true)
        config_map.insert("MD026".to_string(), serde_json::Value::Bool(true));

        // Test another rule with configuration
        config_map.insert(
            "MD003".to_string(),
            serde_json::Value::Object({
                let mut map = serde_json::Map::new();
                map.insert("style".to_string(), serde_json::Value::String("atx".to_string()));
                map
            }),
        );

        let mdl_config = MarkdownlintConfig(config_map);
        let fragment = mdl_config.map_to_sourced_rumdl_config_fragment(Some("test.yaml"));

        // Check that line-length (MD013) was properly configured
        assert!(fragment.rules.contains_key("MD013"));
        let md013_config = &fragment.rules["MD013"];
        assert!(md013_config.values.contains_key("line-length"));
        assert_eq!(md013_config.values["line-length"].value, toml::Value::Integer(120));

        // Check disabled rule
        assert!(fragment.global.disable.value.contains(&"MD025".to_string()));

        // When default is absent (= true), boolean true is no-op — no enable list
        assert!(
            !fragment.global.enable.value.contains(&"MD026".to_string()),
            "Boolean true should be no-op when default is absent (treated as true)"
        );
        assert!(fragment.global.enable.value.is_empty());

        // Check rule configuration
        assert!(fragment.rules.contains_key("MD003"));
        let md003_config = &fragment.rules["MD003"];
        assert!(md003_config.values.contains_key("style"));
    }

    #[test]
    fn test_edge_cases() {
        let mut config_map = IndexMap::new();

        // Test empty config
        let empty_config = MarkdownlintConfig(IndexMap::new());
        let sourced = empty_config.map_to_sourced_rumdl_config(None);
        assert!(sourced.rules.is_empty());

        // An unknown rule sets nothing, and is reported
        config_map.insert("unknown-rule".to_string(), serde_json::Value::Bool(true));
        config_map.insert("MD999".to_string(), serde_json::Value::Bool(true));

        let config = MarkdownlintConfig(config_map);
        let sourced = config.map_to_sourced_rumdl_config(None);
        assert!(sourced.rules.is_empty());
        assert_eq!(sourced.discovery_warnings.len(), 2, "{:?}", sourced.discovery_warnings);
    }

    #[test]
    fn test_complex_rule_configurations() {
        let mut config_map = IndexMap::new();

        // Test MD044 with array configuration
        config_map.insert(
            "MD044".to_string(),
            serde_json::Value::Object({
                let mut map = serde_json::Map::new();
                map.insert(
                    "names".to_string(),
                    serde_json::Value::Array(vec![
                        serde_json::Value::String("JavaScript".to_string()),
                        serde_json::Value::String("GitHub".to_string()),
                    ]),
                );
                map
            }),
        );

        // Test nested configuration
        config_map.insert(
            "MD003".to_string(),
            serde_json::Value::Object({
                let mut map = serde_json::Map::new();
                map.insert("style".to_string(), serde_json::Value::String("atx".to_string()));
                map
            }),
        );

        let mdl_config = MarkdownlintConfig(config_map);
        let sourced = mdl_config.map_to_sourced_rumdl_config(None);

        // Verify MD044 configuration
        assert!(sourced.rules.contains_key("MD044"));
        let md044_config = &sourced.rules["MD044"];
        assert!(md044_config.values.contains_key("names"));

        // Verify MD003 configuration
        assert!(sourced.rules.contains_key("MD003"));
        let md003_config = &sourced.rules["MD003"];
        assert!(md003_config.values.contains_key("style"));
        assert_eq!(
            md003_config.values["style"].value,
            toml::Value::String("atx".to_string())
        );
    }

    #[test]
    fn test_value_types() {
        let mut config_map = IndexMap::new();

        // Test different value types
        config_map.insert(
            "MD007".to_string(),
            serde_json::Value::Number(serde_json::Number::from(4)),
        ); // Simple number
        config_map.insert(
            "MD009".to_string(),
            serde_json::Value::Object({
                let mut map = serde_json::Map::new();
                map.insert(
                    "br_spaces".to_string(),
                    serde_json::Value::Number(serde_json::Number::from(2)),
                );
                map.insert("strict".to_string(), serde_json::Value::Bool(true));
                map
            }),
        );

        let mdl_config = MarkdownlintConfig(config_map);
        let sourced = mdl_config.map_to_sourced_rumdl_config(None);

        // A bare number is no setting for MD007, which stays on
        assert!(!sourced.rules.contains_key("MD007"));
        assert!(sourced.global.disable.value.is_empty());
        assert_eq!(
            sourced.discovery_warnings,
            [
                "Expected true, false, \"error\", \"warning\" or a table of options for rule MD007 in the markdownlint \
                 config, found 4. The rule is enabled with its default options, as in markdownlint"
            ]
        );

        // Check complex configuration
        assert!(sourced.rules.contains_key("MD009"));
        let md009_config = &sourced.rules["MD009"];
        assert!(md009_config.values.contains_key("br-spaces"));
        assert!(md009_config.values.contains_key("strict"));
    }

    #[test]
    fn test_all_rule_aliases() {
        // Test that all documented aliases map correctly
        let aliases = vec![
            ("heading-increment", "MD001"),
            ("heading-style", "MD003"),
            ("ul-style", "MD004"),
            ("list-indent", "MD005"),
            ("ul-indent", "MD007"),
            ("no-trailing-spaces", "MD009"),
            ("no-hard-tabs", "MD010"),
            ("no-reversed-links", "MD011"),
            ("no-multiple-blanks", "MD012"),
            ("line-length", "MD013"),
            ("commands-show-output", "MD014"),
            // MD015-017 don't exist in markdownlint
            ("no-missing-space-atx", "MD018"),
            ("no-multiple-space-atx", "MD019"),
            ("no-missing-space-closed-atx", "MD020"),
            ("no-multiple-space-closed-atx", "MD021"),
            ("blanks-around-headings", "MD022"),
            ("heading-start-left", "MD023"),
            ("no-duplicate-heading", "MD024"),
            ("single-title", "MD025"),
            ("single-h1", "MD025"),
            ("no-trailing-punctuation", "MD026"),
            ("no-multiple-space-blockquote", "MD027"),
            ("no-blanks-blockquote", "MD028"),
            ("ol-prefix", "MD029"),
            ("list-marker-space", "MD030"),
            ("blanks-around-fences", "MD031"),
            ("blanks-around-lists", "MD032"),
            ("no-inline-html", "MD033"),
            ("no-bare-urls", "MD034"),
            ("hr-style", "MD035"),
            ("no-emphasis-as-heading", "MD036"),
            ("no-space-in-emphasis", "MD037"),
            ("no-space-in-code", "MD038"),
            ("no-space-in-links", "MD039"),
            ("fenced-code-language", "MD040"),
            ("first-line-heading", "MD041"),
            ("first-line-h1", "MD041"),
            ("no-empty-links", "MD042"),
            ("required-headings", "MD043"),
            ("proper-names", "MD044"),
            ("no-alt-text", "MD045"),
            ("code-block-style", "MD046"),
            ("single-trailing-newline", "MD047"),
            ("code-fence-style", "MD048"),
            ("emphasis-style", "MD049"),
            ("strong-style", "MD050"),
            ("link-fragments", "MD051"),
            ("reference-links-images", "MD052"),
            ("link-image-reference-definitions", "MD053"),
            ("link-image-style", "MD054"),
            ("table-pipe-style", "MD055"),
            ("table-column-count", "MD056"),
            ("existing-relative-links", "MD057"),
            ("blanks-around-tables", "MD058"),
            ("descriptive-link-text", "MD059"),
            ("table-cell-alignment", "MD060"),
            ("table-column-style", "MD060"),
            ("table-format", "MD060"),
            ("forbidden-terms", "MD061"),
            ("nested-code-fence", "MD070"),
            ("blank-line-after-frontmatter", "MD071"),
            ("frontmatter-key-sort", "MD072"),
        ];

        for (alias, expected) in aliases {
            assert_eq!(
                markdownlint_to_rumdl_rule_key(alias),
                Some(expected),
                "Alias {alias} should map to {expected}"
            );
        }
    }

    #[test]
    fn test_default_true_with_boolean_rules() {
        // default: true + MD001: true + MD013: { line_length: 120 }
        // Expected: no enable list (all rules already on), no disable list, MD013 config preserved
        let mut config_map = IndexMap::new();
        config_map.insert("default".to_string(), serde_json::Value::Bool(true));
        config_map.insert("MD001".to_string(), serde_json::Value::Bool(true));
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
        let fragment = mdl_config.map_to_sourced_rumdl_config_fragment(Some("test.yaml"));

        // No enable list: boolean true is no-op when default is true
        assert!(
            fragment.global.enable.value.is_empty(),
            "Enable list should be empty when default: true"
        );
        // No disable list
        assert!(fragment.global.disable.value.is_empty(), "Disable list should be empty");
        // MD013 config preserved
        assert!(fragment.rules.contains_key("MD013"));
        assert_eq!(
            fragment.rules["MD013"].values["line-length"].value,
            toml::Value::Integer(120)
        );
    }

    #[test]
    fn test_default_false_with_boolean_and_config_rules() {
        // default: false + MD001: true + MD013: { line_length: 120 }
        // Expected: enable list contains both MD001 and MD013
        let mut config_map = IndexMap::new();
        config_map.insert("default".to_string(), serde_json::Value::Bool(false));
        config_map.insert("MD001".to_string(), serde_json::Value::Bool(true));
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
        let fragment = mdl_config.map_to_sourced_rumdl_config_fragment(Some("test.yaml"));

        let mut enabled_sorted = fragment.global.enable.value.clone();
        enabled_sorted.sort();
        assert_eq!(
            enabled_sorted,
            vec!["MD001", "MD013"],
            "Both boolean-true and config-object rules should be in enable list"
        );
        assert!(fragment.global.disable.value.is_empty(), "No rules should be disabled");
        // MD013 config preserved
        assert!(fragment.rules.contains_key("MD013"));
        assert_eq!(
            fragment.rules["MD013"].values["line-length"].value,
            toml::Value::Integer(120)
        );
    }

    #[test]
    fn test_default_absent_with_boolean_rules() {
        // No `default` key + MD001: true → same as default: true (no enable list)
        let mut config_map = IndexMap::new();
        config_map.insert("MD001".to_string(), serde_json::Value::Bool(true));
        config_map.insert("MD009".to_string(), serde_json::Value::Bool(false));

        let mdl_config = MarkdownlintConfig(config_map);
        let fragment = mdl_config.map_to_sourced_rumdl_config_fragment(Some("test.yaml"));

        // No enable list: true is no-op when default is absent (treated as true)
        assert!(
            fragment.global.enable.value.is_empty(),
            "Enable list should be empty when default is absent"
        );
        // MD009 should be disabled
        assert_eq!(fragment.global.disable.value, vec!["MD009"]);
    }

    #[test]
    fn test_default_false_only_booleans() {
        // default: false + MD001: true + MD009: false
        // Expected: enable list = [MD001], no disable list (false is no-op when default: false)
        let mut config_map = IndexMap::new();
        config_map.insert("default".to_string(), serde_json::Value::Bool(false));
        config_map.insert("MD001".to_string(), serde_json::Value::Bool(true));
        config_map.insert("MD009".to_string(), serde_json::Value::Bool(false));

        let mdl_config = MarkdownlintConfig(config_map);
        let fragment = mdl_config.map_to_sourced_rumdl_config_fragment(Some("test.yaml"));

        assert_eq!(fragment.global.enable.value, vec!["MD001"]);
        assert!(
            fragment.global.disable.value.is_empty(),
            "Disable list should be empty when default: false (false is no-op)"
        );
    }

    #[test]
    fn test_default_true_with_boolean_rules_legacy() {
        // Test the legacy map_to_sourced_rumdl_config path
        let mut config_map = IndexMap::new();
        config_map.insert("default".to_string(), serde_json::Value::Bool(true));
        config_map.insert("MD001".to_string(), serde_json::Value::Bool(true));
        config_map.insert("MD009".to_string(), serde_json::Value::Bool(false));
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
        let sourced = mdl_config.map_to_sourced_rumdl_config(Some("test.yaml"));

        // No enable list: boolean true is no-op when default is true
        assert!(sourced.global.enable.value.is_empty());
        // MD009 should be disabled
        assert_eq!(sourced.global.disable.value, vec!["MD009"]);
        // MD013 config preserved
        assert!(sourced.rules.contains_key("MD013"));
        assert_eq!(
            sourced.rules["MD013"].values["line-length"].value,
            toml::Value::Integer(120)
        );
    }

    #[test]
    fn test_default_false_with_config_rules_legacy() {
        // Test the legacy path with default: false
        let mut config_map = IndexMap::new();
        config_map.insert("default".to_string(), serde_json::Value::Bool(false));
        config_map.insert("MD001".to_string(), serde_json::Value::Bool(true));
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
        let sourced = mdl_config.map_to_sourced_rumdl_config(Some("test.yaml"));

        let mut enabled_sorted = sourced.global.enable.value.clone();
        enabled_sorted.sort();
        assert_eq!(enabled_sorted, vec!["MD001", "MD013"]);
        assert!(sourced.global.disable.value.is_empty());
    }

    #[test]
    fn test_default_false_no_rules_disables_everything() {
        // default: false with no other rules should result in an empty-but-explicit enable list
        let mut config_map = IndexMap::new();
        config_map.insert("default".to_string(), serde_json::Value::Bool(false));

        let mdl_config = MarkdownlintConfig(config_map);
        let fragment = mdl_config.map_to_sourced_rumdl_config_fragment(Some("test.yaml"));

        // Enable list is empty but was explicitly set (source should be ProjectConfig, not Default)
        assert!(fragment.global.enable.value.is_empty());
        assert_eq!(
            fragment.global.enable.source,
            crate::config::ConfigSource::ProjectConfig,
            "Enable source should be ProjectConfig when default: false"
        );
    }

    #[test]
    fn test_default_false_only_false_rules_disables_everything() {
        // default: false + MD001: false → no rules enabled, enable list is explicit
        let mut config_map = IndexMap::new();
        config_map.insert("default".to_string(), serde_json::Value::Bool(false));
        config_map.insert("MD001".to_string(), serde_json::Value::Bool(false));

        let mdl_config = MarkdownlintConfig(config_map);
        let fragment = mdl_config.map_to_sourced_rumdl_config_fragment(Some("test.yaml"));

        assert!(fragment.global.enable.value.is_empty());
        assert_eq!(
            fragment.global.enable.source,
            crate::config::ConfigSource::ProjectConfig,
        );
    }

    #[test]
    fn test_import_preserves_aliases_in_rules() {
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
        config_map.insert("no-bare-urls".to_string(), serde_json::Value::Bool(false));

        let mdl_config = MarkdownlintConfig(config_map);
        let fragment = mdl_config.map_to_sourced_rumdl_config_fragment(Some("test.json"));

        assert_eq!(fragment.rule_display_names.get("MD013").unwrap(), "line-length");
        assert_eq!(fragment.rule_display_names.get("MD034").unwrap(), "no-bare-urls");
    }

    #[test]
    fn test_import_preserves_canonical_ids() {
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
        config_map.insert("MD034".to_string(), serde_json::Value::Bool(false));

        let mdl_config = MarkdownlintConfig(config_map);
        let fragment = mdl_config.map_to_sourced_rumdl_config_fragment(Some("test.json"));

        assert_eq!(fragment.rule_display_names.get("MD013").unwrap(), "MD013");
        assert_eq!(fragment.rule_display_names.get("MD034").unwrap(), "MD034");
        assert!(fragment.global.disable.value.contains(&"MD034".to_string()));
    }

    #[test]
    fn test_import_mixed_aliases_and_ids() {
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
        config_map.insert("MD034".to_string(), serde_json::Value::Bool(false));

        let mdl_config = MarkdownlintConfig(config_map);
        let fragment = mdl_config.map_to_sourced_rumdl_config_fragment(Some("test.json"));

        // Alias is preserved
        assert_eq!(fragment.rule_display_names.get("MD013").unwrap(), "line-length");
        // Canonical ID is preserved
        assert_eq!(fragment.rule_display_names.get("MD034").unwrap(), "MD034");
    }

    #[test]
    fn test_import_disable_list_uses_aliases() {
        let mut config_map = IndexMap::new();
        config_map.insert("line-length".to_string(), serde_json::Value::Bool(false));
        config_map.insert("no-bare-urls".to_string(), serde_json::Value::Bool(false));

        let mdl_config = MarkdownlintConfig(config_map);
        let fragment = mdl_config.map_to_sourced_rumdl_config_fragment(Some("test.json"));

        let mut disable_sorted = fragment.global.disable.value.clone();
        disable_sorted.sort();
        assert_eq!(disable_sorted, vec!["line-length", "no-bare-urls"]);
    }

    #[test]
    fn test_import_enable_list_uses_aliases_when_default_false() {
        let mut config_map = IndexMap::new();
        config_map.insert("default".to_string(), serde_json::Value::Bool(false));
        config_map.insert("line-length".to_string(), serde_json::Value::Bool(true));
        config_map.insert("no-bare-urls".to_string(), serde_json::Value::Bool(true));

        let mdl_config = MarkdownlintConfig(config_map);
        let fragment = mdl_config.map_to_sourced_rumdl_config_fragment(Some("test.json"));

        let mut enable_sorted = fragment.global.enable.value.clone();
        enable_sorted.sort();
        assert_eq!(enable_sorted, vec!["line-length", "no-bare-urls"]);
    }

    #[test]
    fn test_import_underscore_aliases_normalized_to_kebab() {
        let mut config_map = IndexMap::new();
        config_map.insert("no_bare_urls".to_string(), serde_json::Value::Bool(false));

        let mdl_config = MarkdownlintConfig(config_map);
        let fragment = mdl_config.map_to_sourced_rumdl_config_fragment(Some("test.json"));

        // Underscores in the original key are normalized to kebab-case
        assert_eq!(fragment.rule_display_names.get("MD034").unwrap(), "no-bare-urls");
        assert!(fragment.global.disable.value.contains(&"no-bare-urls".to_string()));
    }

    #[test]
    fn test_load_markdownlint_cli2_yaml_with_config_key() {
        let mut temp_file = NamedTempFile::new().unwrap();
        writeln!(
            temp_file,
            r#"config:
  MD013:
    line_length: 120
  MD025: true
  MD026: false
  ul-style:
    style: dash"#
        )
        .unwrap();

        let path = temp_file.path().with_extension("yaml");
        std::fs::rename(temp_file.path(), &path).unwrap();

        let config = load_markdownlint_config(path.to_str().unwrap()).unwrap();
        assert_eq!(config.0.len(), 4);
        assert!(config.0.contains_key("MD013"));
        assert!(config.0.contains_key("MD025"));
        assert!(config.0.contains_key("MD026"));
        assert!(config.0.contains_key("ul-style"));
    }

    #[test]
    fn test_load_markdownlint_cli2_json_with_config_key() {
        let mut temp_file = NamedTempFile::new().unwrap();
        writeln!(
            temp_file,
            r#"{{
            "config": {{
                "MD049": {{ "style": "asterisk" }},
                "MD013": {{ "line_length": 100 }}
            }}
        }}"#
        )
        .unwrap();

        let path = temp_file.path().with_extension("json");
        std::fs::rename(temp_file.path(), &path).unwrap();

        let config = load_markdownlint_config(path.to_str().unwrap()).unwrap();
        assert_eq!(config.0.len(), 2);
        assert!(config.0.contains_key("MD049"));
        assert!(config.0.contains_key("MD013"));
    }

    #[test]
    fn test_load_markdownlint_cli2_with_config_and_other_keys() {
        let mut temp_file = NamedTempFile::new().unwrap();
        writeln!(
            temp_file,
            r#"globs:
  - "**/*.md"
ignores:
  - "vendor/**"
config:
  MD013:
    line_length: 80
  MD049:
    style: underscore"#
        )
        .unwrap();

        let path = temp_file.path().with_extension("yaml");
        std::fs::rename(temp_file.path(), &path).unwrap();

        let config = load_markdownlint_config(path.to_str().unwrap()).unwrap();
        // Only rules from the config: key should be present, not globs/ignores
        assert_eq!(config.0.len(), 2);
        assert!(config.0.contains_key("MD013"));
        assert!(config.0.contains_key("MD049"));
        assert!(!config.0.contains_key("globs"));
        assert!(!config.0.contains_key("ignores"));
    }

    #[test]
    fn test_flat_format_still_works_with_config_as_rule() {
        // Flat format without a config: wrapper should continue to work
        let mut temp_file = NamedTempFile::new().unwrap();
        writeln!(
            temp_file,
            r#"MD013:
  line_length: 100
MD049:
  style: asterisk"#
        )
        .unwrap();

        let path = temp_file.path().with_extension("yaml");
        std::fs::rename(temp_file.path(), &path).unwrap();

        let config = load_markdownlint_config(path.to_str().unwrap()).unwrap();
        assert_eq!(config.0.len(), 2);
        assert!(config.0.contains_key("MD013"));
        assert!(config.0.contains_key("MD049"));
    }

    #[test]
    fn test_load_markdownlint_cli2_empty_config_mapping() {
        let mut temp_file = NamedTempFile::new().unwrap();
        writeln!(temp_file, "config: {{}}").unwrap();

        let path = temp_file.path().with_extension("yaml");
        std::fs::rename(temp_file.path(), &path).unwrap();

        let config = load_markdownlint_config(path.to_str().unwrap()).unwrap();
        assert!(
            config.0.is_empty(),
            "Empty config: mapping should produce empty rule set"
        );
    }

    #[test]
    fn test_scalar_config_key_not_treated_as_cli2_wrapper() {
        // A scalar `config: true` should NOT be treated as a cli2 wrapper
        let mut temp_file = NamedTempFile::new().unwrap();
        writeln!(
            temp_file,
            r#"config: true
MD013:
  line_length: 100"#
        )
        .unwrap();

        let path = temp_file.path().with_extension("yaml");
        std::fs::rename(temp_file.path(), &path).unwrap();

        let config = load_markdownlint_config(path.to_str().unwrap()).unwrap();
        // Both keys preserved — scalar "config" is not unwrapped
        assert_eq!(config.0.len(), 2);
        assert!(config.0.contains_key("config"));
        assert!(config.0.contains_key("MD013"));
    }

    #[test]
    fn test_import_case_insensitive_alias_preserved_lowercase() {
        let mut config_map = IndexMap::new();
        config_map.insert("Line-Length".to_string(), serde_json::Value::Bool(false));

        let mdl_config = MarkdownlintConfig(config_map);
        let fragment = mdl_config.map_to_sourced_rumdl_config_fragment(Some("test.json"));

        // Display name is lowercased
        assert_eq!(fragment.rule_display_names.get("MD013").unwrap(), "line-length");
    }

    #[test]
    fn frontmatter_import_spellings_use_the_canonical_key() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(".markdownlint.yaml");
        for key in ["frontmatter", "front-matter", "front_matter", "Front-Matter"] {
            let input = format!("MD013:\n  {key}: true\n");
            std::fs::write(&path, input).unwrap();
            let config = load_markdownlint_config(path.to_str().unwrap()).unwrap();
            let sourced = config.map_to_sourced_rumdl_config(None);
            let fragment = config.map_to_sourced_rumdl_config_fragment(None);
            for values in [&sourced.rules["MD013"].values, &fragment.rules["MD013"].values] {
                assert_eq!(values.len(), 1, "{key}");
                assert_eq!(values["frontmatter"].value.as_bool(), Some(true));
            }
        }
    }

    fn map(json: serde_json::Value) -> SourcedConfigFragment {
        let config: MarkdownlintConfig = serde_json::from_value(json).unwrap();
        config.map_to_sourced_rumdl_config_fragment(Some("test.json"))
    }

    #[test]
    fn a_severity_turns_a_rule_on_and_sets_its_severity() {
        let fragment = map(serde_json::json!({
            "default": false,
            "MD001": "warning",
            "MD003": {"style": "atx", "severity": "error"},
            "MD004": {"enabled": false, "severity": "warning"},
        }));
        assert_eq!(fragment.load_warnings, Vec::<String>::new());
        assert_eq!(fragment.global.enable.value, ["MD001", "MD003"]);
        let severity = |rule: &str| fragment.rules[rule].severity.as_ref().map(|s| s.value);
        assert_eq!(severity("MD001"), Some(Severity::Warning));
        assert_eq!(severity("MD003"), Some(Severity::Error));
        assert_eq!(severity("MD004"), Some(Severity::Warning));
        assert_eq!(
            fragment.rules["MD003"].values.keys().collect::<Vec<_>>(),
            ["style"],
            "the severity is not an option"
        );
    }

    #[test]
    fn a_value_that_cannot_be_used_is_reported_in_file_order() {
        let fragment = map(serde_json::json!({
            "MD009": "yes",
            "MD003": {"style": null, "severity": "loud"},
            "MD001": 0,
            "MD004": {"severity": 3},
        }));
        assert_eq!(
            fragment.load_warnings,
            [
                "Expected true, false, \"error\", \"warning\" or a table of options for rule MD009 in test.json, found \
                 \"yes\". The rule is enabled with its default options, as in markdownlint",
                "Ignoring option 'style' for rule MD003 in test.json: its value is or contains null",
                "Invalid severity 'loud' for rule MD003 in test.json. Valid values: error, warning, info",
                "Expected true, false, \"error\", \"warning\" or a table of options for rule MD001 in test.json, found 0. \
                 The rule is disabled, as in markdownlint",
                "Expected string for severity of rule MD004 in test.json, found integer",
            ]
        );
        assert_eq!(fragment.global.disable.value, ["MD001"]);
    }

    /// A severity on its own is the table with only that severity, so it brings the
    /// indentation of markdownlint along.
    #[test]
    fn a_severity_on_its_own_equals_a_table_with_that_severity() {
        for (severity, expected) in [("error", Severity::Error), ("warning", Severity::Warning)] {
            let short = map(serde_json::json!({"MD007": severity}));
            let table = map(serde_json::json!({"MD007": {"severity": severity}}));
            for fragment in [short, table] {
                assert_eq!(fragment.load_warnings, Vec::<String>::new());
                let rule = &fragment.rules["MD007"];
                assert_eq!(rule.severity.as_ref().unwrap().value, expected);
                assert!(rule.values.is_empty(), "{:?}", rule.values);
            }
        }
    }

    /// markdownlint has one meaning for all entries that turn MD007 on without an
    /// option of its own, so none of them may choose an indentation style.
    #[test]
    fn only_an_option_of_md007_brings_the_indentation_of_markdownlint() {
        for (config, style) in [
            (serde_json::json!({"MD007": true}), None),
            (serde_json::json!({"MD007": "error"}), None),
            (serde_json::json!({"MD007": {}}), None),
            (
                serde_json::json!({"MD007": {"enabled": true, "severity": "warning"}}),
                None,
            ),
            (serde_json::json!({"ul": "error"}), None),
            (serde_json::json!({"MD007": {"indent": 2}}), Some("fixed")),
            (
                serde_json::json!({"ul-indent": {"start_indented": true}}),
                Some("fixed"),
            ),
            (
                serde_json::json!({"MD007": {"indent": 2, "style": "text-aligned"}}),
                Some("text-aligned"),
            ),
        ] {
            let fragment = map(config.clone());
            let set = fragment.rules.get("MD007").and_then(|rule| rule.values.get("style"));
            assert_eq!(set.and_then(|style| style.value.as_str()), style, "{config}");
        }
    }

    #[test]
    fn enabled_is_read_the_way_markdownlint_reads_it() {
        for (value, enabled, warning) in [
            (serde_json::json!(true), true, None),
            (serde_json::json!(false), false, None),
            (serde_json::json!(null), false, Some("found null. The rule is disabled")),
            (serde_json::json!(0), false, Some("found 0. The rule is disabled")),
            (serde_json::json!(""), false, Some("found \"\". The rule is disabled")),
            (serde_json::json!("no"), true, Some("found \"no\". The rule is enabled")),
        ] {
            let fragment = map(serde_json::json!({"default": false, "MD009": {"enabled": value}}));
            let expected: &[&str] = if enabled { &["MD009"] } else { &[] };
            assert_eq!(fragment.global.enable.value, expected, "{value}");
            assert_eq!(
                fragment.rules["MD009"].values["enabled"].value.as_bool(),
                Some(enabled),
                "{value}"
            );
            assert_eq!(fragment.load_warnings.len(), usize::from(warning.is_some()), "{value}");
            for found in &fragment.load_warnings {
                assert!(found.contains("option 'enabled' of rule MD009 in test.json"), "{found}");
                assert!(found.contains(warning.unwrap()), "{found}");
            }
        }
    }

    #[test]
    fn default_is_read_the_way_markdownlint_reads_it() {
        for (value, enabled, warning) in [
            (serde_json::json!(true), true, None),
            (serde_json::json!("error"), true, None),
            (serde_json::json!(false), false, None),
            (
                serde_json::json!("warning"),
                true,
                Some("Ignoring the severity \"warning\""),
            ),
            (serde_json::json!(1), true, Some("found 1. Rules are enabled")),
            (serde_json::json!(null), false, Some("found null. Rules are disabled")),
        ] {
            for key in ["default", "Default"] {
                let fragment = map(serde_json::json!({key: value, "MD001": true}));
                let expected: &[&str] = if enabled { &[] } else { &["MD001"] };
                assert_eq!(fragment.global.enable.value, expected, "{key}: {value}");
                assert_eq!(fragment.load_warnings.len(), usize::from(warning.is_some()), "{value}");
                for found in &fragment.load_warnings {
                    assert!(found.contains(warning.unwrap()), "{found}");
                }
            }
        }
    }

    #[test]
    fn md013_lengths_and_stern_keep_their_meaning() {
        let fragment = map(serde_json::json!({
            "MD013": {"heading_line_length": 60, "code_block_line_length": 100, "stern": true},
        }));
        let values = &fragment.rules["MD013"].values;
        assert_eq!(values["heading-line-length"].value.as_integer(), Some(60));
        assert_eq!(values["code-block-line-length"].value.as_integer(), Some(100));
        assert_eq!(values["stern"].value.as_bool(), Some(true));
        assert!(!values.contains_key("strict"));
    }

    #[test]
    fn the_last_entry_for_a_rule_wins_over_a_tag_or_name_before_it() {
        for (config, enabled) in [
            (
                serde_json::json!({"default": false, "blockquote": true}),
                &["MD027", "MD028"][..],
            ),
            (
                serde_json::json!({"default": false, "BlockQuote": true, "no-blanks-blockquote": false}),
                &["MD027"],
            ),
            (
                serde_json::json!({"default": false, "MD028": false, "blockquote": true}),
                &["MD027", "MD028"],
            ),
            (
                serde_json::json!({"default": false, "whitespace": true, "blockquote": false, "MD028": "error"}),
                &["MD009", "MD010", "MD012", "MD030", "MD037", "MD038", "MD039", "MD028"],
            ),
            // `hard_tab` has one rule, and is not a name rumdl knows that rule by.
            (serde_json::json!({"default": false, "hard_tab": true}), &["MD010"]),
        ] {
            let fragment = map(config.clone());
            assert_eq!(fragment.global.enable.value, enabled, "{config}");
            assert_eq!(fragment.load_warnings, Vec::<String>::new(), "{config}");
        }
        let fragment = map(serde_json::json!({"blockquote": false, "MD028": true}));
        assert_eq!(fragment.global.disable.value, ["MD027"]);
    }

    /// Options an earlier entry sets for a rule are gone once a later one sets the
    /// rule, and so are the warnings about them.
    #[test]
    fn an_overridden_entry_sets_and_reports_nothing() {
        let fragment = map(serde_json::json!({"MD009": {"br_spaces": null, "strict": true}, "whitespace": true}));
        assert!(fragment.rules.is_empty(), "{:?}", fragment.rules);
        assert_eq!(fragment.load_warnings, Vec::<String>::new());
        let fragment = map(serde_json::json!({"hard_tab": 0, "MD010": true}));
        assert_eq!(fragment.load_warnings, Vec::<String>::new());
    }

    #[test]
    fn a_tag_sets_the_severity_of_its_rules() {
        for value in [serde_json::json!("warning"), serde_json::json!({"severity": "warning"})] {
            let fragment = map(serde_json::json!({"default": false, "table": value}));
            assert_eq!(fragment.global.enable.value, ["MD055", "MD056", "MD058", "MD060"]);
            for rule in &fragment.global.enable.value {
                let config = &fragment.rules[rule];
                assert_eq!(config.severity.as_ref().unwrap().value, Severity::Warning);
                assert!(config.values.is_empty(), "{:?}", config.values);
            }
            assert_eq!(fragment.load_warnings, Vec::<String>::new());
        }
    }

    #[test]
    fn a_tag_of_one_rule_takes_the_options_of_that_rule() {
        let fragment = map(serde_json::json!({"html": {"allowed_elements": ["br"]}, "Line_Length": {"tables": false}}));
        assert_eq!(fragment.load_warnings, Vec::<String>::new());
        assert!(fragment.rules["MD033"].values.contains_key("allowed-elements"));
        assert_eq!(fragment.rules["MD013"].values["tables"].value.as_bool(), Some(false));
        // rumdl has no rule named "html", so `rumdl import` writes the ID.
        assert_eq!(fragment.rule_display_names["MD033"], "MD033");
    }

    #[test]
    fn a_tag_of_several_rules_reports_each_problem_once() {
        let expected = |found: &str, state: &str| {
            format!(
                "Expected true, false, \"error\" or \"warning\" for tag 'Bullet' in test.json, found {found}. Its rules \
                 are {state}, as in markdownlint"
            )
        };
        for (value, enabled, warnings) in [
            (serde_json::json!(null), false, vec![expected("null", "disabled")]),
            (
                serde_json::json!(1),
                true,
                vec![expected("1", "enabled with their default options")],
            ),
            (
                serde_json::json!({"style": "dash", "indent": 4}),
                true,
                ["style", "indent"]
                    .map(|option| {
                        format!(
                            "Ignoring option '{option}' for tag 'Bullet' in test.json: set it for the rule it belongs to"
                        )
                    })
                    .to_vec(),
            ),
            (
                serde_json::json!({"enabled": 0, "severity": "loud"}),
                false,
                vec![
                    "Expected true or false for option 'enabled' of tag 'Bullet' in test.json, found 0. Its rules are \
                     disabled, as in markdownlint"
                        .to_string(),
                    "Invalid severity 'loud' for tag 'Bullet' in test.json. Valid values: error, warning, info"
                        .to_string(),
                ],
            ),
        ] {
            let fragment = map(serde_json::json!({"default": false, "Bullet": value}));
            assert_eq!(fragment.load_warnings, warnings, "{value}");
            let rules: &[&str] = if enabled { &["MD004", "MD005", "MD007", "MD032"] } else { &[] };
            assert_eq!(fragment.global.enable.value, rules, "{value}");
            assert!(!fragment.rules.contains_key("MD004") || fragment.rules["MD004"].values.keys().all(|k| k == "enabled"));
        }
        // Without `default`, a table that turns its rules off does so in their sections only.
        let fragment = map(serde_json::json!({"blockquote": {"enabled": false}}));
        for rule in ["MD027", "MD028"] {
            assert_eq!(fragment.rules[rule].values["enabled"].value.as_bool(), Some(false));
        }
        assert!(fragment.global.disable.value.is_empty());
    }

    #[test]
    fn a_name_that_means_nothing_is_reported() {
        for (key, suggestion) in [
            ("no-trailing-space", " (did you mean: no-trailing-spaces?)"),
            // A rule that markdownlint has removed, and a number that no rule has.
            ("MD002", ""),
            ("md0013", ""),
            ("MD03x", " (did you mean: MD030?)"),
            ("blank-lines", " (did you mean: blank_lines?)"),
            ("defualt", " (did you mean: default?)"),
            // Two edits away from the tag `ol`, as is any name this short.
            ("foo", ""),
            ("extended-ascii-only", ""),
            ("Extends", ""),
            ("", ""),
        ] {
            let fragment = map(serde_json::json!({key: false}));
            assert_eq!(
                fragment.load_warnings,
                [format!("Unknown rule in test.json: {key}{suggestion}")]
            );
            assert!(fragment.global.disable.value.is_empty());
        }
        let known =
            map(serde_json::json!({"$schema": "x", "DEFAULT": true, "extends": "", "globs": [], "config": null}));
        assert_eq!(known.load_warnings, Vec::<String>::new());
    }

    #[test]
    fn a_config_to_extend_is_reported_as_not_applied() {
        for (value, target) in [
            (
                serde_json::json!("markdownlint/style/relaxed"),
                "'markdownlint/style/relaxed'",
            ),
            (serde_json::json!(["a", "b"]), "an array"),
        ] {
            assert_eq!(
                map(serde_json::json!({"extends": value})).load_warnings,
                [format!(
                    "Ignoring 'extends' in test.json: rumdl does not apply the settings of {target}"
                )]
            );
        }
    }

    /// The entries of all files count as one config, in which each entry and each
    /// warning still belongs to the file it comes from.
    #[test]
    fn a_merged_config_attributes_entries_and_warnings_to_their_file() {
        let dir = tempfile::tempdir().unwrap();
        let write = |name: &str, config: serde_json::Value| {
            let path = dir.path().join(name);
            fs::write(&path, serde_json::json!({"config": config}).to_string()).unwrap();
            path.to_str().unwrap().to_string()
        };
        let parent = write("parent.jsonc", serde_json::json!({"blockquote": false, "headng": true}));
        let child = write("child.jsonc", serde_json::json!({"MD028": true, "MD001": false}));
        let same = write("same.jsonc", serde_json::json!({"MD028": true}));
        let off = write("off.jsonc", serde_json::json!({"default": false}));

        let load = |paths: &[&str]| load_sourced_markdownlint_chain(paths).unwrap();
        let fragment = load(&[&parent, &child]);
        assert_eq!(fragment.global.disable.value, ["MD027", "MD001"]);
        assert_eq!(
            fragment.global.disable.origin, None,
            "the list has entries of two files"
        );
        assert_eq!(fragment.load_warnings.len(), 1);
        assert!(
            fragment.load_warnings[0].contains("parent.jsonc: headng (did you mean: headings?)"),
            "{:?}",
            fragment.load_warnings
        );

        let fragment = load(&[&parent, &same]);
        assert_eq!(fragment.global.disable.value, ["MD027"]);
        assert_eq!(fragment.global.disable.origin, Some(parent));

        // Only `default` makes the enable list count, so the list belongs to its file.
        let fragment = load(&[&off, &same]);
        assert_eq!(fragment.global.enable.value, ["MD028"]);
        assert_eq!(fragment.global.enable.origin, Some(off));
    }
}
