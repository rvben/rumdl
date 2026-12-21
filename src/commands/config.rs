//! Handler for the `config` command.

use colored::*;

use rumdl_lib::config as rumdl_config;
use rumdl_lib::exit_codes::exit;

use rumdl_config::ConfigSource;
use rumdl_config::normalize_key;
use rumdl_lib::rules::md007_ul_indent::md007_config::MD007Config;
use rumdl_lib::rules::{
    self, MD003HeadingStyle, MD007ULIndent, MD013Config, MD026NoTrailingPunctuation, MD046CodeBlockStyle,
    MD048CodeFenceStyle, MD055TablePipeStyle, MD073TocValidation,
};
use rumdl_lib::utils::anchor_styles::AnchorStyle;

use crate::ConfigSubcommand;
use crate::cli_utils::load_config_with_cli_error_handling;
use crate::formatter;

/// Handle the config command: show or query configuration.
#[allow(clippy::too_many_arguments)]
pub fn handle_config(
    subcmd: Option<ConfigSubcommand>,
    defaults: bool,
    no_defaults: bool,
    output: Option<String>,
    config_path: Option<&str>,
    no_config: bool,
    isolated: bool,
    inline_overrides: &[toml::Table],
) {
    // Validate mutual exclusivity of --defaults and --no-defaults
    if defaults && no_defaults {
        eprintln!(
            "{}: Cannot use both --defaults and --no-defaults flags together",
            "Error".red().bold()
        );
        exit::tool_error();
    }

    // Handle config subcommands
    if let Some(ConfigSubcommand::Get { key }) = subcmd {
        let sourced = if defaults {
            rumdl_config::SourcedConfig::default()
        } else {
            let mut sourced = load_config_with_cli_error_handling(config_path, no_config || isolated);
            crate::cli_config_override::apply_inline_overrides(&mut sourced, inline_overrides);
            sourced
        };
        for warning in &sourced.discovery_warnings {
            eprintln!("{} {warning}", rumdl_lib::utils::warning_label("config warning"));
        }
        handle_config_get(&key, sourced, output.as_deref(), defaults, no_defaults);
    } else if let Some(ConfigSubcommand::File { explain }) = subcmd {
        handle_config_file(config_path, no_config, isolated, explain, output.as_deref());
    } else {
        // No subcommand: display full config
        handle_config_display(
            defaults,
            no_defaults,
            output,
            config_path,
            no_config,
            isolated,
            inline_overrides,
        );
    }
}

/// Stands in for the value of a key rumdl accepts that is neither set nor backed by a
/// default it could show (an unset `Option`). Deliberately not valid TOML, so it can
/// never be read back as a real setting.
const UNSET_DISPLAY: &str = "<unset>";

fn print_config_value(rule: &str, field: &str, value: &toml::Value, source: ConfigSource) {
    println!(
        "{}.{} = {} [from {}]",
        rule,
        field,
        formatter::format_toml_value(value),
        formatter::format_provenance(source)
    );
}

/// Reports a key as accepted but carrying no value, which is a different answer from
/// "unknown key" and must not be collapsed into one.
fn print_unset_config_value(rule: &str, field: &str) {
    println!("{rule}.{field} = {UNSET_DISPLAY} [no default]");
}

/// The defaults a rule publishes for display, which is where a shown value comes from.
/// Distinct from the validation schema in [`rumdl_config::RuleRegistry`]: that one
/// carries sentinels for keys whose type cannot be checked, and a sentinel must never
/// reach output.
fn rule_query_settings(
    rule_name: &str,
    field: Option<&str>,
    effective: Option<&rumdl_config::Config>,
) -> (toml::Table, Option<toml::Table>) {
    let rules = rules::all_rules(&rumdl_config::Config::default());
    let Some(rule) = rules.iter().find(|rule| rule.name() == rule_name) else {
        eprintln!("Unknown rule: {rule_name}");
        exit::tool_error();
    };
    // Severity and activation are applied independently of the rule's parser.
    let parsed = effective
        .filter(|_| !matches!(field, Some("severity" | "enabled")))
        .filter(|config| config.rules.contains_key(rule_name))
        .map(|config| {
            let canonical = field.map(|name| {
                rumdl_config::default_registry()
                    .canonical_config_key(rule_name, name)
                    .unwrap_or(name)
            });
            let Some(parsed) = rule.parsed_config(config, canonical) else {
                eprintln!("Cannot resolve settings for {rule_name}. Use --no-defaults to see the raw values.");
                exit::tool_error();
            };
            validate_query_patterns(rule_name, canonical, config);
            parsed
        });
    let defaults = match rule.default_config_section() {
        Some((_, toml::Value::Table(table))) => table,
        _ => toml::Table::new(),
    };
    (defaults, parsed)
}

/// Linting ignores an invalid pattern after deserialization. Refuse to
/// return it as effective or to silently drop entries from a list.
fn validate_query_patterns(section: &str, field: Option<&str>, config: &rumdl_config::Config) {
    let Some(rule) = config.rules.get(section) else { return };
    let mut invalid = false;
    for (name, value) in &rule.values {
        if field.is_some_and(|field| field != name) {
            continue;
        }
        let compiles =
            |pattern: &str| rumdl_lib::rule_config_serde::compile_config_regex(pattern, section, name, true).is_some();
        let valid = match (section, name.as_str()) {
            ("MD001" | "MD041", "front-matter-title-pattern")
            | ("MD025" | "MD041", "front-matter-title")
            | ("MD051", "ignored-pattern") => value.as_str().is_none_or(compiles),
            ("MD057", "ignore-patterns") => value
                .as_array()
                .is_none_or(|patterns| patterns.iter().filter_map(toml::Value::as_str).all(compiles)),
            _ => continue,
        };
        if !valid {
            eprintln!(
                "Invalid pattern for {section}.{name}. Linting ignores the invalid pattern. Use --no-defaults to inspect it."
            );
            invalid = true;
        }
    }
    if invalid {
        exit::tool_error();
    }
}

/// Resolve inherited options through the same configuration paths used for linting.
fn effective_rule_option(
    rule_name: &str,
    field: &str,
    final_config: &rumdl_config::Config,
    sourced: &rumdl_config::SourcedConfig,
) -> Option<(toml::Value, ConfigSource)> {
    let written = final_config
        .rules
        .get(rule_name)
        .and_then(|rule| rule.values.get(field));
    let flavor = final_config.global.flavor;
    let required = match (rule_name, field) {
        ("MD003", "style") => MD003HeadingStyle::required_style(flavor).map(|style| style.to_string()),
        ("MD009", "hard-break-style")
            if written.and_then(toml::Value::as_str) == Some("backslash")
                && !rules::MD009TrailingSpaces::supports_backslash(flavor) =>
        {
            Some("preserve".to_owned())
        }
        ("MD046", "style") => MD046CodeBlockStyle::required_style(flavor).map(|style| style.to_string()),
        ("MD048", "style") => MD048CodeFenceStyle::required_style(flavor).map(|style| style.to_string()),
        ("MD055", "style") => MD055TablePipeStyle::required_style(flavor).map(str::to_owned),
        ("MD026", "punctuation") if flavor == rumdl_config::MarkdownFlavor::MDG => {
            let rule = MD026NoTrailingPunctuation::new(written.and_then(toml::Value::as_str).map(str::to_owned));
            Some(rule.effective_punctuation(flavor).to_owned())
        }
        _ => None,
    };
    if let Some(value) = required
        && written.and_then(toml::Value::as_str) != Some(&value)
    {
        return Some((toml::Value::String(value), sourced.global.flavor.source));
    }
    if matches!(rule_name, "MD051" | "MD080") && field == "anchor-style" && written.is_none() {
        let style = AnchorStyle::for_flavor(final_config.global.flavor);
        return Some((toml::Value::try_from(style).ok()?, sourced.global.flavor.source));
    }
    if rule_name == "MD007"
        && (field == "indent" || (field == "style" && written.is_some()))
        && final_config.is_mkdocs_flavor()
    {
        let config = MD007ULIndent::mkdocs_config(rumdl_lib::rule_config_serde::load_rule_config::<MD007Config>(
            final_config,
        ));
        let value = if field == "style" {
            toml::Value::try_from(config.style).ok()?
        } else {
            toml::Value::Integer(i64::from(config.indent.get()))
        };
        if written != Some(&value) {
            return Some((value, sourced.global.flavor.source));
        }
    }
    if rule_name == "MD073" && field == "indent" {
        // The TOC rule reads this integer directly, even if other MD007
        // options would prevent the full list configuration from loading.
        if written.is_none()
            && final_config
                .rules
                .get("MD007")
                .and_then(|rule| rule.values.get("indent"))
                .is_some_and(|indent| !indent.is_integer())
        {
            eprintln!("Cannot resolve MD073.indent because MD007.indent is not an integer.");
            exit::tool_error();
        }
        let (indent, rule) = MD073TocValidation::effective_indent(final_config);
        let source = rule
            .and_then(|rule| sourced.rules.get(rule))
            .and_then(|section| section.values.get(field))
            .map_or(ConfigSource::Default, |value| value.source);
        return Some((toml::Value::Integer(indent), source));
    }
    if rule_name != "MD013" {
        return None;
    }
    let resolved = MD013Config::from_document_config(final_config);
    let limit = match field {
        "line-length" => resolved.line_length,
        "heading-line-length" | "code-block-line-length" if resolved.line_length.is_unlimited() => resolved.line_length,
        "heading-line-length" if written.is_none() => resolved.effective_heading_line_length(),
        "code-block-line-length" if written.is_none() => resolved.effective_code_block_line_length(),
        _ => return None,
    };
    Some((
        toml::Value::Integer(i64::try_from(limit.get()).ok()?),
        line_length_source(final_config, sourced),
    ))
}

/// An option with no single representable value needs an explanation even
/// when a machine-readable query has to use JSON null.
enum QueryValue {
    Set(toml::Value, ConfigSource),
    DerivedRuleList(toml::Value),
    Unset,
    Context(&'static str),
}

impl QueryValue {
    fn into_value(self, section: &str, name: &str) -> Option<toml::Value> {
        match self {
            Self::Set(value, _) | Self::DerivedRuleList(value) => Some(value),
            Self::Unset => None,
            Self::Context(reason) => {
                eprintln!("{section}.{name} is {reason}.");
                None
            }
        }
    }
}

fn line_length_source(config: &rumdl_config::Config, sourced: &rumdl_config::SourcedConfig) -> ConfigSource {
    if !rumdl_lib::rule_config_serde::load_rule_config::<MD013Config>(config).line_length_is_default()
        && let Some(value) = sourced
            .rules
            .get("MD013")
            .and_then(|rule| rule.values.get("line-length"))
    {
        return value.source;
    }
    sourced.global.line_length.source
}

fn table_width(config: &rumdl_config::Config, sourced: &rumdl_config::SourcedConfig) -> QueryValue {
    if let Some(width) = sourced
        .rules
        .get("MD060")
        .and_then(|rule| rule.values.get("max-width"))
        .filter(|value| value.value.as_integer().is_some_and(|width| width > 0))
    {
        return QueryValue::Set(width.value.clone(), width.source);
    }
    if rules::MD060TableFormat::md013_disabled(config) {
        return QueryValue::Context("unlimited");
    }
    if rumdl_lib::rule_config_serde::try_load_rule_config::<MD013Config>(config).is_none() {
        eprintln!("Cannot resolve MD060.max-width because MD013 settings are invalid.");
        exit::tool_error();
    }
    let width = rules::MD060TableFormat::from_document_config(config).effective_max_width();
    if width == usize::MAX {
        return QueryValue::Context("unlimited");
    }
    QueryValue::Set(toml::Value::Integer(width as i64), line_length_source(config, sourced))
}

fn check_json_value(value: &toml::Value) {
    match value {
        toml::Value::Datetime(_) => {
            eprintln!("JSON cannot preserve TOML date and time types. Use --output toml to preserve them.");
            exit::tool_error();
        }
        toml::Value::Float(n) if !n.is_finite() => {
            eprintln!("JSON cannot represent non-finite numbers. Use --output toml to preserve them.");
            exit::tool_error();
        }
        toml::Value::Array(items) => items.iter().for_each(check_json_value),
        toml::Value::Table(table) => table.values().for_each(check_json_value),
        _ => {}
    }
}

fn query_rule_field(
    section: &str,
    field: &str,
    effective: Option<&rumdl_config::Config>,
    sourced: &rumdl_config::SourcedConfig,
    defaults: &toml::Table,
    parsed: Option<&toml::Table>,
    show_defaults: bool,
) -> QueryValue {
    let written = sourced.rules.get(section);
    if field == "severity" {
        return written
            .and_then(|rule| rule.severity.as_ref())
            .map_or(QueryValue::Unset, |sv| {
                QueryValue::Set(
                    toml::Value::try_from(sv.value).expect("Severity serializes to a TOML string"),
                    sv.source,
                )
            });
    }

    let canonical = rumdl_config::default_registry().canonical_config_key(section, field);
    if canonical.is_none() && field != "enabled" {
        eprintln!("Unknown config key: {section}.{field}");
        exit::tool_error();
    }
    let lookup = canonical.unwrap_or(field);
    let Some(config) = effective else {
        return written
            .and_then(|rule| rule.values.get(lookup))
            .map_or(QueryValue::Unset, |sv| QueryValue::Set(sv.value.clone(), sv.source));
    };
    // These options are parsed individually, outside the serde rule parser.
    if let Some(value) = written.and_then(|rule| rule.values.get(lookup)) {
        let valid = match (section, lookup) {
            (_, "enabled") | ("MD073", "enforce-order") | ("MD076", "allow-loose-continuation") => {
                value.value.is_bool()
            }
            ("MD073", "min-level" | "max-level" | "indent") => value.value.is_integer(),
            ("MD076", "style") => value.value.is_str(),
            _ => true,
        };
        if !valid {
            eprintln!("Invalid value for {section}.{lookup}.");
            exit::tool_error();
        }
    }
    let explicit = |key| written.and_then(|rule| rule.values.get(key));
    let source = |key| explicit(key).map_or(ConfigSource::Default, |value| value.source);
    let omitted = explicit(lookup).is_none();
    match (section, lookup) {
        ("MD001", "front-matter-title-pattern") if explicit(lookup).and_then(|v| v.value.as_str()) == Some("") => {
            return QueryValue::Unset;
        }
        ("MD007", "indent")
            if !config.is_mkdocs_flavor()
                && explicit("style").is_some()
                && parsed
                    .and_then(|table| table.get("style"))
                    .and_then(toml::Value::as_str)
                    == Some("text-aligned") =>
        {
            return QueryValue::Context("dependent on the parent list's text column");
        }
        ("MD007", "style") if omitted && !show_defaults => return QueryValue::Context("dependent on the parent list"),
        ("MD077", "indent") if config.global.flavor.requires_strict_list_indent() => {
            return QueryValue::Context("dependent on the list item, with a minimum of four columns per level");
        }
        ("MD077", "indent") if omitted => return QueryValue::Context("dependent on the list item's content column"),
        ("MD018", "tags") if omitted => {
            let tags = rules::MD018NoMissingSpaceAtx::default().tags_enabled(config.global.flavor);
            return QueryValue::Set(toml::Value::Boolean(tags), sourced.global.flavor.source);
        }
        ("MD060", "max-width") => return table_width(config, sourced),
        ("MD060", "pad-width") if omitted => {
            let table = rumdl_lib::rule_config_serde::load_rule_config::<rules::MD060Config>(config);
            if table.style == "any" {
                return QueryValue::Context("dependent on the detected table style");
            }
            let pad = rules::MD060TableFormat::default_pad_width(&table.style);
            return QueryValue::Set(toml::Value::Integer(pad as i64), source("style"));
        }
        ("MD060", "column-align-header" | "column-align-body") | ("MD033", "table-allowed-elements") if omitted => {
            let base = if section == "MD060" {
                "column-align"
            } else {
                let html = rules::MD033NoInlineHtml::from_config_struct(
                    rumdl_lib::rule_config_serde::load_rule_config(config),
                );
                if html.table_uses_allowed_inside() {
                    return QueryValue::Context("dependent on the surrounding HTML and allowed-inside");
                }
                "allowed-elements"
            };
            if let Some(value) = parsed
                .and_then(|table| table.get(base))
                .or_else(|| explicit(base).map(|v| &v.value))
                .or_else(|| defaults.get(base))
            {
                return QueryValue::Set(value.clone(), source(base));
            }
        }
        _ => {}
    }
    if let Some((value, source)) = effective_rule_option(section, lookup, config, sourced) {
        return QueryValue::Set(value, source);
    }
    if let Some(value) = config.rules.get(section).and_then(|rule| rule.values.get(lookup)) {
        let source = written
            .and_then(|rule| rule.values.get(lookup))
            .map_or(ConfigSource::Default, |sv| sv.source);
        if lookup != "enabled"
            && let Some(normalized) = parsed.and_then(|table| table.get(lookup))
        {
            let fallback = match (section, lookup) {
                ("MD004" | "MD036", _) => normalized != value,
                ("MD049", "style") => value.as_str().is_some_and(|style| {
                    normalized
                        .as_str()
                        .is_some_and(|parsed| !style.trim().eq_ignore_ascii_case(parsed))
                }),
                _ => false,
            };
            if fallback {
                eprintln!("{section}.{lookup} falls back to its default.");
                return QueryValue::Set(normalized.clone(), ConfigSource::Default);
            }
            return QueryValue::Set(normalized.clone(), source);
        }
        let parsed = match (section, lookup, value) {
            ("MD073", "min-level" | "max-level", toml::Value::Integer(level)) => {
                toml::Value::Integer(i64::from(MD073TocValidation::heading_level(*level)))
            }
            ("MD076", "style", toml::Value::String(style)) => {
                let parsed = rules::ListItemSpacingStyle::from_spelling(style);
                if parsed.as_str() != style {
                    eprintln!("{section}.{lookup} falls back to its default.");
                    return QueryValue::Set(toml::Value::String(parsed.as_str().to_owned()), ConfigSource::Default);
                }
                value.clone()
            }
            _ => value.clone(),
        };
        return QueryValue::Set(parsed, source);
    }
    defaults
        .get(lookup)
        .cloned()
        .map_or(QueryValue::Unset, |value| QueryValue::Set(value, ConfigSource::Default))
}

/// A per-rule enabled flag can add or remove a rule. Compare canonical
/// membership so aliases and list order do not change the reported source.
fn derived_rule_list(
    name: &str,
    global: &rumdl_config::GlobalConfig,
    sourced: &rumdl_config::SourcedGlobalConfig,
) -> bool {
    let (effective, written) = match name {
        "disable" => (&global.disable, &sourced.disable.value),
        "extend-enable" => (&global.extend_enable, &sourced.extend_enable.value),
        "extend-disable" => (&global.extend_disable, &sourced.extend_disable.value),
        _ => return false,
    };
    if effective == written {
        return false;
    }
    let mut canonical = written.clone();
    rumdl_config::registry::canonicalize_rule_list_in_place(&mut canonical);
    let original: std::collections::HashSet<_> = canonical.iter().collect();
    original.len() != effective.len() || effective.iter().any(|rule| !original.contains(rule))
}

fn handle_config_get(
    key: &str,
    sourced: rumdl_config::SourcedConfig,
    output: Option<&str>,
    show_defaults: bool,
    no_defaults: bool,
) {
    let (section, field) = key
        .split_once('.')
        .map_or((key, None), |(s, f)| (s, Some(normalize_key(f))));
    let section = rumdl_config::resolve_rule_name(section);
    // A reusable section must preserve omissions. Copying an inherited value
    // into the section can override another rule or a per-file flavor.
    let export_section = output == Some("toml") && field.is_none();
    let no_defaults = no_defaults || (export_section && !show_defaults);
    let effective = (!no_defaults).then(|| rumdl_config::Config::from(sourced.clone().into_validated_unchecked()));
    let mut values = std::collections::BTreeMap::new();

    if section == "global" {
        let global = effective
            .map(|config| config.global)
            .unwrap_or_else(|| sourced.global.clone().into());
        let fields = field.as_deref().map_or_else(
            || rumdl_config::global_keys::GLOBAL_VALUE_KEYS.to_vec(),
            |field| vec![field],
        );
        for name in fields {
            let value = match rumdl_config::read_global_key(&global, &sourced.global, name) {
                Some(rumdl_config::GlobalKeyValue::Set(value, _))
                    if !no_defaults && derived_rule_list(name, &global, &sourced.global) =>
                {
                    QueryValue::DerivedRuleList(value)
                }
                Some(rumdl_config::GlobalKeyValue::Set(value, source)) => QueryValue::Set(value, source),
                Some(rumdl_config::GlobalKeyValue::Unset) => QueryValue::Unset,
                None => {
                    eprintln!("Unknown global key: {name}");
                    exit::tool_error();
                }
            };
            values.insert(name.to_string(), value);
        }
    } else {
        let Some(schema) = rumdl_config::default_registry().rule_schemas.get(&section) else {
            if let Some(name) = &field {
                eprintln!("Unknown config key: {section}.{name}");
            } else {
                eprintln!("Unknown key: {key}. Expected global or a rule name.");
            }
            exit::tool_error();
        };
        let (mut defaults, parsed) = rule_query_settings(&section, field.as_deref(), effective.as_ref());
        if show_defaults && !export_section {
            defaults.insert(
                "enabled".to_owned(),
                toml::Value::Boolean(!rules::opt_in_rules().contains(section.as_str())),
            );
        } else if !show_defaults {
            // A rule's default activation is not a per-rule override. Writing
            // it back would take precedence over the global selection.
            defaults.remove("enabled");
        }
        if no_defaults && field.is_none() {
            // A raw export includes unrecognized keys so a typo survives a round trip.
            if let Some(rule) = sourced.rules.get(&section) {
                for warn in rumdl_config::validate_config_sourced(&sourced, rumdl_config::default_registry()) {
                    if warn.rule.as_deref() == Some(section.as_str()) {
                        eprintln!("{} {}", rumdl_lib::utils::warning_label("config warning"), warn.message);
                    }
                }
                for (key, sv) in &rule.values {
                    values.insert(key.clone(), QueryValue::Set(sv.value.clone(), sv.source));
                }
                if let Some(sv) = &rule.severity {
                    let value = toml::Value::try_from(sv.value).expect("Severity serializes to a TOML string");
                    values.insert("severity".to_owned(), QueryValue::Set(value, sv.source));
                }
            }
        } else if export_section && show_defaults {
            values.extend(
                defaults
                    .into_iter()
                    .map(|(name, value)| (name, QueryValue::Set(value, ConfigSource::Default))),
            );
        } else if let Some(name) = &field {
            values.insert(
                name.clone(),
                query_rule_field(
                    &section,
                    name,
                    effective.as_ref(),
                    &sourced,
                    &defaults,
                    parsed.as_ref(),
                    show_defaults,
                ),
            );
        } else {
            for name in schema.keys().map(String::as_str).chain(["enabled", "severity"]) {
                let value = query_rule_field(
                    &section,
                    name,
                    effective.as_ref(),
                    &sourced,
                    &defaults,
                    parsed.as_ref(),
                    show_defaults,
                );
                values.insert(normalize_key(name), value);
            }
        }
    }

    if no_defaults {
        values.retain(|_, entry| matches!(entry, QueryValue::Set(_, source) if *source != ConfigSource::Default));
        if values.is_empty() && field.is_some() {
            eprintln!("No explicit value for {key}.");
            exit::tool_error();
        }
    }

    match output {
        Some("json") => {
            let entries: std::collections::BTreeMap<_, _> = values
                .into_iter()
                .map(|(name, entry)| {
                    let value = entry.into_value(&section, &name);
                    if let Some(value) = &value {
                        check_json_value(value);
                    }
                    (name, value)
                })
                .collect();
            let json = if let Some(name) = field {
                serde_json::to_string_pretty(&entries[&name])
            } else {
                serde_json::to_string_pretty(&entries)
            };
            print_serialized(json);
        }
        Some("toml") => {
            let entries: toml::Table = values
                .into_iter()
                .filter_map(|(name, entry)| entry.into_value(&section, &name).map(|value| (name, value)))
                .collect();
            if entries.is_empty() && field.is_some() {
                eprintln!("{key} is unset and cannot be represented in TOML.");
                exit::tool_error();
            }
            let mut document = toml::Table::new();
            document.insert(section, toml::Value::Table(entries));
            print_serialized(toml::to_string_pretty(&document));
        }
        _ => {
            if values.is_empty() {
                println!("No explicit settings for {section}.");
            }
            for (name, entry) in values {
                match entry {
                    QueryValue::Set(value, source) => print_config_value(&section, &name, &value, source),
                    QueryValue::DerivedRuleList(value) => println!(
                        "{section}.{name} = {} [derived from global and per-rule settings]",
                        formatter::format_toml_value(&value)
                    ),
                    QueryValue::Context(reason) => println!("{section}.{name} = <{reason}>"),
                    QueryValue::Unset => print_unset_config_value(&section, &name),
                }
            }
        }
    }
}

fn print_serialized(result: Result<String, impl std::fmt::Display>) {
    match result {
        Ok(text) => println!("{text}"),
        Err(error) => {
            eprintln!("Failed to serialize config: {error}");
            exit::tool_error();
        }
    }
}

fn handle_config_file(config_path: Option<&str>, no_config: bool, isolated: bool, explain: bool, output: Option<&str>) {
    let sourced = load_config_with_cli_error_handling(config_path, no_config || isolated);

    if explain {
        // The trace is the answer, so it replaces the bare path. Warnings still go to stderr.
        for warning in &sourced.discovery_warnings {
            eprintln!("{} {warning}", rumdl_lib::utils::warning_label("config warning"));
        }
        if output == Some("json") {
            println!("{}", sourced.discovery_trace.to_json());
        } else {
            print!("{}", sourced.discovery_trace.render_text());
        }
        return;
    }

    // Warn to stderr (keeping stdout the bare path) when a sibling config is shadowed,
    // so `rumdl config file` shows both the winner and what it overrides.
    for warning in &sourced.discovery_warnings {
        eprintln!("{} {warning}", rumdl_lib::utils::warning_label("config warning"));
    }

    if sourced.loaded_files.is_empty() {
        if no_config || isolated {
            println!("No configuration file loaded (--no-config/--isolated specified)");
        } else {
            println!("No configuration file found (using defaults)");
            // stderr, so a script comparing stdout sees the same single line as before.
            eprintln!("Run `rumdl config file --explain` to see where rumdl looked.");
        }
    } else {
        // Convert relative paths to absolute paths
        for file_path in &sourced.loaded_files {
            match std::fs::canonicalize(file_path) {
                Ok(absolute_path) => {
                    println!("{}", absolute_path.display());
                }
                Err(_) => {
                    // If canonicalize fails, it might be a file that doesn't exist anymore
                    // or a relative path that can't be resolved. Just print as-is.
                    println!("{file_path}");
                }
            }
        }
    }
}

fn handle_config_display(
    defaults: bool,
    no_defaults: bool,
    output: Option<String>,
    config_path: Option<&str>,
    no_config: bool,
    isolated: bool,
    inline_overrides: &[toml::Table],
) {
    let registry = rumdl_config::default_registry();
    let all_rules_reg = rumdl_lib::rules::all_rules(&rumdl_config::Config::default());
    let mut sourced_reg = if defaults {
        // For defaults, create a SourcedConfig that includes all rule defaults
        let mut default_sourced = rumdl_config::SourcedConfig::default();

        // Add default configurations from all rules
        for rule in &all_rules_reg {
            if let Some((rule_name, toml::Value::Table(table))) = rule.default_config_section() {
                let mut rule_config = rumdl_config::SourcedRuleConfig::default();
                for (key, value) in table {
                    rule_config.values.insert(
                        key.clone(),
                        rumdl_config::SourcedValue::new(value.clone(), rumdl_config::ConfigSource::Default),
                    );
                }
                default_sourced.rules.insert(rule_name.to_uppercase(), rule_config);
            }
        }

        default_sourced
    } else {
        load_config_with_cli_error_handling(config_path, no_config || isolated)
    };
    if !defaults {
        crate::cli_config_override::apply_inline_overrides(&mut sourced_reg, inline_overrides);
    }
    for warning in &sourced_reg.discovery_warnings {
        eprintln!("{} {warning}", rumdl_lib::utils::warning_label("config warning"));
    }
    let validation_warnings = rumdl_config::validate_config_sourced(&sourced_reg, registry);
    if !validation_warnings.is_empty() {
        for warn in &validation_warnings {
            eprintln!("{} {}", rumdl_lib::utils::warning_label("config warning"), warn.message);
        }
    }

    // Decide which config to print based on --defaults and --no-defaults
    let final_sourced_to_print = sourced_reg;

    // Handle output format (toml, json, or smart output)
    match output.as_deref() {
        Some(format @ ("toml" | "json")) => {
            if format == "json" {
                for rule in final_sourced_to_print.rules.values() {
                    for setting in rule.values.values() {
                        check_json_value(&setting.value);
                    }
                }
            }
            if no_defaults {
                let explicit = explicit_config(&final_sourced_to_print);
                if format == "json" {
                    print_serialized(serde_json::to_string_pretty(&explicit));
                } else {
                    print_serialized(toml::to_string_pretty(&explicit));
                }
                return;
            }
            let config_to_print = if defaults {
                let mut default_config = rumdl_config::Config::default();
                for rule in &all_rules_reg {
                    if let Some((rule_name, toml::Value::Table(table))) = rule.default_config_section() {
                        let rule_config = rumdl_config::RuleConfig {
                            severity: None,
                            values: table.into_iter().collect(),
                        };
                        default_config.rules.insert(rule_name.to_uppercase(), rule_config);
                    }
                }
                default_config
            } else {
                final_sourced_to_print.into_validated_unchecked().into()
            };
            print_serialized(serialize_config(&config_to_print, format));
        }
        _ => {
            // `.editorconfig` resolves per file, so no single value can be shown
            // here. Say so rather than print a settled-looking number that the
            // next `rumdl check` overrides.
            let editorconfig_enabled = final_sourced_to_print.global.editorconfig.value;

            // Otherwise, print the smart output with provenance annotations
            if no_defaults {
                formatter::print_config_with_provenance_no_defaults(&final_sourced_to_print, &all_rules_reg);
            } else {
                formatter::print_config_with_provenance(&final_sourced_to_print, &all_rules_reg);
            }

            if editorconfig_enabled {
                println!(
                    "\nNote: editorconfig = true. Settings that a `.editorconfig` supplies are resolved \
                     per file and are not shown above."
                );
            }
        }
    }
}

/// Serialize a config without turning an unset enable list into an explicit one.
fn serialize_config(config: &rumdl_config::Config, format: &str) -> Result<String, String> {
    if format == "json" {
        let mut document = serde_json::to_value(config).map_err(|error| error.to_string())?;
        if !config.global.has_enable_list() {
            document["global"]
                .as_object_mut()
                .expect("global config is an object")
                .shift_remove("enable");
        }
        serde_json::to_string_pretty(&document).map_err(|error| error.to_string())
    } else {
        let text = toml::to_string_pretty(config).map_err(|error| error.to_string())?;
        if config.global.has_enable_list() {
            return Ok(text);
        }

        // Keep table order: per-file flavor selects the first matching pattern.
        let mut document = text
            .parse::<toml_edit::DocumentMut>()
            .map_err(|error| error.to_string())?;
        document["global"]
            .as_table_mut()
            .expect("global config is a table")
            .remove("enable");
        Ok(document.to_string())
    }
}

/// Serialize settings at the granularity where their source is tracked. In
/// particular the tools section has one source, and flavor patterns are ordered.
#[derive(serde::Serialize)]
#[serde(rename_all = "kebab-case")]
struct ExplicitConfig<'a> {
    #[serde(skip_serializing_if = "toml::Table::is_empty")]
    global: toml::Table,
    #[serde(skip_serializing_if = "Option::is_none")]
    per_file_ignores: Option<&'a std::collections::BTreeMap<String, Vec<String>>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    per_file_flavor: Option<&'a indexmap::IndexMap<String, rumdl_config::MarkdownFlavor>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    code_block_tools: Option<&'a rumdl_lib::code_block_tools::CodeBlockToolsConfig>,
    #[serde(flatten)]
    rules: std::collections::BTreeMap<&'a str, rumdl_config::RuleConfig>,
}

fn explicit<T>(setting: &rumdl_config::SourcedValue<T>) -> Option<&T> {
    (setting.source != ConfigSource::Default).then_some(&setting.value)
}

fn explicit_config(sourced: &rumdl_config::SourcedConfig) -> ExplicitConfig<'_> {
    // Read the lists before per-rule enabled flags are folded into them.
    // The exported rule sections carry those flags themselves.
    let written = rumdl_config::GlobalConfig::from(sourced.global.clone());
    let mut global = toml::Table::new();
    for &key in rumdl_config::global_keys::GLOBAL_VALUE_KEYS {
        if let Some(rumdl_config::GlobalKeyValue::Set(value, source)) =
            rumdl_config::read_global_key(&written, &sourced.global, key)
            && source != ConfigSource::Default
        {
            global.insert(key.to_string(), value);
        }
    }

    let mut rules = std::collections::BTreeMap::new();
    for (name, rule) in &sourced.rules {
        let severity = rule.severity.as_ref().and_then(explicit).copied();
        let values: std::collections::BTreeMap<_, _> = rule
            .values
            .iter()
            .filter_map(|(key, setting)| explicit(setting).map(|value| (key.clone(), value.clone())))
            .collect();
        if severity.is_some() || !values.is_empty() {
            rules.insert(name.as_str(), rumdl_config::RuleConfig { severity, values });
        }
    }
    ExplicitConfig {
        global,
        per_file_ignores: explicit(&sourced.per_file_ignores),
        per_file_flavor: explicit(&sourced.per_file_flavor),
        code_block_tools: explicit(&sourced.code_block_tools),
        rules,
    }
}
