//! The JSON Schema published for `rumdl.toml`.
//!
//! [`config_schema_json`] is the single entry point used by `rumdl schema
//! generate|print|check` and by the test that keeps the committed
//! `rumdl.schema.json` in step with the code, so the two paths cannot drift.
//!
//! Rule sections are invisible to `schemars`: they live in a
//! `#[serde(flatten)]` map, which erases them from `properties`. Everything
//! below puts them back, using the same [`RuleRegistry`](super::registry::RuleRegistry) the config loader
//! validates a file with. That sharing is the invariant worth keeping: the
//! schema must never reject a key rumdl accepts, so every "is this key valid?"
//! answer comes from the registry rather than from a list maintained here.
//!
//! What this covers, and what it deliberately does not:
//!
//! * Covered: the value of every documented option is typed, so
//!   `[MD013] line-length = "eighty"` is caught in the editor instead of at
//!   load time.
//! * Covered as well: every option carries the doc comment of its field and the
//!   default the loader falls back to, because the rule config structs derive
//!   `schemars::JsonSchema`. The struct that deserializes a section is the one
//!   that describes it ([`Rule::config_json_schema`]),
//!   so the keys an editor offers and the keys the loader takes cannot drift
//!   apart. Options are still typed from the rule's own registry entry when a
//!   struct does not derive the trait.
//! * An option with a fixed set of values lists them, so `[MD003] style = "atxx"` is an
//!   error in the editor. The rule's own deserializer decides which spellings are valid
//!   (`publish_spellings`): `schemars` reports neither a `#[serde(alias)]` nor what a
//!   hand-written parser normalizes, and a list without them would reject input rumdl
//!   takes.
//! * TOML has no null, so a nullable option publishes only the schema of its value.
//! * `MD102` boundaries need a non-empty `source` and `deny`. The loader reads a
//!   boundary without them, and then reports that it is not applied.
//! * Not covered: a misspelled *key*. rumdl matches option keys case- and
//!   separator-insensitively (`RuleRegistry::canonical_config_key`,
//!   [`super::flavor::normalize_key`]), so the spellings it takes for one key
//!   are an open set (`LINE_LENGTH`, `line_length`, `Line-Length`, …) and no
//!   finite `properties` list can be closed with `additionalProperties: false`
//!   without rejecting input the loader accepts. The schema names what it knows
//!   and leaves the set open. Flagging unknown keys is a loader question rather
//!   than a schema one: rumdl warns instead of failing (`validation.rs`), so an
//!   editor error would overstate it.
//! * One place where the schema *is* stricter than the loader, on purpose: a
//!   rule section has to be a table. `MD013 = false`, at the root or under
//!   `[rules]`, is warned about and then dropped (`parsers.rs`, "Expected table
//!   for rule …; ignoring"), so the rule keeps running with its defaults while
//!   the file reads as if it had switched the rule off. The schema rejects it
//!   (`$defs/MD013` is an object) because nothing here is a guess: the name is
//!   one the schema models, the shape it accepts is total, and the intent has
//!   one spelling — `[MD013] enabled = false`, or `disable = ["MD013"]` in
//!   `[global]`. The open-set argument above is about *names* the schema cannot
//!   rule in or out; this is the *shape* of a name it does model.
//! * Heading levels are bounded to 1-6 for every rule, and a tool's `command` to
//!   at least one element. MD063, MD080 and MD082 load a level outside that range
//!   and an empty command only fails when the tool runs, but no heading or
//!   program can match either value.
//! * Two more values are rejected although the file loads, because rumdl does not
//!   use them as written: an `MD073` `indent` above 8 is clamped, and any `MD036`
//!   `heading-style` other than `atx` is ignored.
//! * An `output-format` is judged by the parser that resolves it, not by
//!   the loader, which stores any string.
//! * Where a parser ignores case or surrounding whitespace, the pattern covers ASCII
//!   letters and the whitespace of ECMAScript's `\s`. Rust folds and trims a few other
//!   Unicode characters, such as the Kelvin sign.
//! * The lists of rule names (`enable`, `disable`, `per-file-ignores`, …) offer
//!   every ID and name alias for completion and accept any other string next to
//!   them (see `rule_selector_definition`). rumdl only warns about a rule name it
//!   does not know (`validation.rs`) and reads names in any case and with either
//!   separator, so a closed list would be stricter than the loader. Same argument
//!   as the misspelled key above.
//! * The markdownlint-style wrapper the parser also accepts, `[rules.MD013]`,
//!   gets the same properties as the root (see `rules_wrapper_schema`).
//!   Without it the wrapper would still validate — it lands on the root
//!   `additionalProperties` — but nothing inside it would be typed or completed.
//! * `$defs/GlobalConfig` stays open as well. Closing it would mean listing the
//!   snake_case aliases there, and `test_schema_globalconfig_uses_kebab_case`
//!   requires the definition to stay kebab-only. The `[global]` spellings rumdl
//!   takes are accepted, untyped, inside the section and typed at the root
//!   (see `global_shorthand_properties`).

use std::collections::{BTreeMap, HashMap};

use serde_json::{Map, Value, json};

use super::flavor::MarkdownFlavor;
use super::registry::{RULE_ALIAS_MAP, default_registry};
use super::types::Config;
use crate::output_format::OutputFormat;
use crate::rule::{Rule, Severity};
use crate::rule_config_serde::{SpellingProbe, is_sentinel};

/// Build the JSON Schema document for `rumdl.toml` / `.rumdl.toml`.
pub fn config_schema_json() -> Value {
    let mut schema = serde_json::to_value(schemars::schema_for!(Config)).expect("the Config schema serializes");

    // The serialized GlobalConfig default uses an empty backing vector for
    // enable. A config with that key present selects an empty base rule set.
    if let Some(Value::Object(global_default)) = schema.pointer_mut("/properties/global/default") {
        global_default.shift_remove("enable");
    }

    let root = schema.as_object_mut().expect("schemars emits an object for Config");

    // Rule sections arrive through the flatten map, so any root key that is not
    // one of the known sections is a rule section.
    root.insert(
        "additionalProperties".to_string(),
        json!({ "$ref": "#/$defs/RuleConfig" }),
    );

    let global_properties = root
        .get_mut("$defs")
        .and_then(|defs| defs.get_mut("GlobalConfig"))
        .and_then(|global| global.get_mut("properties"))
        .and_then(Value::as_object_mut)
        .expect("schemars emits $defs/GlobalConfig.properties");
    for key in RULE_LIST_KEYS {
        global_properties
            .get_mut(key)
            .expect("`RULE_LIST_KEYS` and `GlobalConfig` agree on the rule lists")["items"] =
            json!({ "$ref": "#/$defs/RuleSelector" });
    }
    publish_global_values(global_properties);
    let global_properties = global_properties.clone();

    let defs = root
        .get_mut("$defs")
        .and_then(Value::as_object_mut)
        .expect("schemars emits $defs");
    add_rule_config_keys(defs);
    publish_severity(defs);
    defs.extend(rule_section_definitions());
    defs.insert("RuleSelector".to_string(), rule_selector_definition());

    root.get_mut("properties")
        .and_then(|properties| properties.get_mut("per-file-ignores"))
        .and_then(|ignores| ignores.get_mut("additionalProperties"))
        .expect("schemars emits the rule lists of `per-file-ignores`")["items"] =
        json!({ "$ref": "#/$defs/RuleSelector" });

    if let Some(properties) = root.get_mut("properties").and_then(Value::as_object_mut) {
        let sections = rule_section_properties();
        let mut merged = global_shorthand_properties(&global_properties);

        // Global shorthand includes snake_case spellings too. Resolve each
        // spelling through the registry so a name such as `line_length`
        // retains its meaning as a rule section as well as a global value.
        for (key, value) in &mut merged {
            if let Some(canonical) = default_registry().resolve_rule_name(key) {
                *value = json!({ "anyOf": [value.clone(), rule_ref(&canonical)] });
            }
        }

        for (key, section) in &sections {
            // Preserve any global-or-rule union assembled above.
            merged.entry(key.clone()).or_insert_with(|| section.clone());
        }

        properties.extend(merged);
        properties.insert("rules".to_string(), rules_wrapper_schema(sections));
    }

    schema
}

/// The `GlobalConfig` properties that list rules.
const RULE_LIST_KEYS: [&str; 6] = [
    "enable",
    "disable",
    "extend-enable",
    "extend-disable",
    "fixable",
    "unfixable",
];

/// An entry of a rule list: a rule's ID or name, or `ALL`. The names are
/// suggestions: an editor completes them, and the plain string beside them keeps
/// every other spelling valid.
fn rule_selector_definition() -> Value {
    let mut names = vec!["ALL".to_string()];
    names.extend(rule_section_properties().into_iter().map(|(name, _)| name));
    json!({
        "description": "A rule ID such as `MD013`, its name such as `line-length`, or `ALL` for every rule.",
        "anyOf": [{ "type": "string", "enum": names }, { "type": "string" }]
    })
}

/// Root-level shorthand: rumdl reads the global keys from the document root as
/// well as from `[global]`, through one dispatch table
/// ([`is_global_value_key`](super::global_keys::is_global_value_key) and
/// `parse_global_key`). Without these entries the root properties would miss
/// `line-length = 100`, and `additionalProperties` — which holds the rule
/// section schema — would reject it.
fn global_shorthand_properties(global: &Map<String, Value>) -> Map<String, Value> {
    let mut properties = Map::new();

    for key in super::global_keys::GLOBAL_VALUE_KEYS {
        let snake_case = key.replace('-', "_");
        // A key listed as a global value key but missing from `GlobalConfig` would
        // otherwise land here as an untyped `{}` — the silent downgrade this module
        // exists to remove — so the invariant fails loudly instead.
        let schema = global
            .get(&snake_case)
            .or_else(|| global.get(*key))
            .cloned()
            .expect("`GLOBAL_VALUE_KEYS` and `GlobalConfig` agree on the global keys");
        // Both separators are accepted at the root too (`normalize_key`).
        properties.insert((*key).to_string(), schema.clone());
        properties.insert(snake_case, schema);
    }

    properties
}

/// One `$defs` entry per rule, named by its canonical ID (`MD013`).
fn rule_section_definitions() -> BTreeMap<String, Value> {
    let registry = default_registry();
    let rules = crate::rules::all_rules(&Config::default());

    registry
        .rule_schemas
        .iter()
        .map(|(name, options)| {
            let definition = rule_section_definition(
                rules
                    .iter()
                    .find(|rule| rule.name() == name)
                    .expect("the registry is built from the same rules")
                    .as_ref(),
                options,
                registry.rule_json_schemas.get(name),
                registry.rule_descriptions.get(name).map(String::as_str),
                registry.rule_aliases.get(name),
            );
            (name.clone(), definition)
        })
        .collect()
}

/// The definition of one rule section: `severity`, `enabled`, and every option
/// the rule reports, `description` taken from the rule itself.
///
/// `derived` is the JSON Schema the rule's config struct produces through
/// `schemars` (see [`Rule::config_json_schema`]).
/// Where it has an entry for a key, that entry is used: it carries the doc comment
/// of the field and the variants of any enum behind it, which a value read off a
/// serialized default cannot express.
fn rule_section_definition(
    rule: &dyn Rule,
    options: &toml::map::Map<String, toml::Value>,
    derived: Option<&Value>,
    description: Option<&str>,
    aliases: Option<&HashMap<String, String>>,
) -> Value {
    let mut properties = Map::new();
    let derived_properties = derived
        .and_then(|schema| schema.get("properties"))
        .and_then(Value::as_object);

    // One schema per option key, reused for the key itself, its other separator and
    // every alias that names it.
    let typed_option = |key: &str, value: &toml::Value| -> Value {
        let derived = derived_properties.and_then(|properties| properties.get(key));

        let Some(derived) = derived else {
            return option_schema(value);
        };
        let mut schema = derived.clone();
        drop_null(&mut schema);
        publish_spellings(&mut schema, &|spelling| {
            rule.probe_config_spelling(key, spelling)
                .unwrap_or_else(|| panic!("{}.{key} lists its values but has no typed config section", rule.name()))
        });
        schema
    };

    for (key, value) in options {
        let schema = typed_option(key, value);
        properties.insert(key.clone(), schema.clone());
        // The loader accepts either separator for every option key
        // ([`super::registry::RuleRegistry::canonical_config_key`]), so both
        // spellings get a type. Case variants stay valid through the open
        // property set; they just carry no type here.
        let snake_case = key.replace('-', "_");
        if snake_case != *key {
            properties.insert(snake_case, schema);
        }
    }

    // An alias names the same option, so it carries the same schema. Only the
    // spelling the rule declares is listed; the case and separator variants the
    // loader also accepts stay valid through the open property set.
    //
    // Sorted, because the rule hands them over in a `HashMap` and the schema is
    // compared against the committed file byte for byte.
    let mut alias_pairs: Vec<(&String, &String)> = aliases.into_iter().flatten().collect();
    alias_pairs.sort();
    for (alias, canonical) in alias_pairs {
        if let Some(value) = options.get(canonical) {
            properties.insert(alias.clone(), typed_option(canonical, value));
        }
    }

    // Inserted last: a few rules publish `severity`/`enabled` as part of their
    // own defaults, and the documented form of both belongs here, not the
    // inferred one.
    properties.insert("severity".to_string(), json!({ "$ref": "#/$defs/Severity" }));
    properties.insert("enabled".to_string(), enabled_schema());

    let mut definition = Map::new();
    if let Some(description) = description {
        definition.insert("description".to_string(), Value::String(description.to_string()));
    }
    definition.insert("type".to_string(), Value::String("object".to_string()));
    definition.insert("properties".to_string(), Value::Object(properties));
    Value::Object(definition)
}

/// Root properties: every canonical rule ID plus every name alias, each
/// pointing at that rule's definition, so editors complete and document both
/// `[MD013]` and `[line-length]`.
fn rule_section_properties() -> Map<String, Value> {
    let mut properties = Map::new();

    for name in default_registry().rule_schemas.keys() {
        properties.insert(name.clone(), rule_ref(name));
    }

    for (alias, canonical) in RULE_ALIAS_MAP.entries() {
        // The table also lists each ID as its own alias. `md013` needs no entry
        // of its own — `normalize_key` uppercases it to `MD013`, which is
        // already a property — so an entry here would only duplicate the name.
        if alias.eq_ignore_ascii_case(canonical) {
            continue;
        }
        // The table is keyed by the normalized form (uppercase, hyphens); users
        // write kebab-case, which is what completion should offer.
        properties
            .entry(alias.to_ascii_lowercase())
            .or_insert_with(|| rule_ref(canonical));
    }

    properties
}

fn rule_ref(name: &str) -> Value {
    json!({ "$ref": format!("#/$defs/{name}") })
}

/// Calls `visit` on every direct subschema of `schema`.
fn for_each_subschema(schema: &mut Map<String, Value>, visit: &mut dyn FnMut(&mut Value)) {
    for key in ["properties", "patternProperties"] {
        if let Some(Value::Object(named)) = schema.get_mut(key) {
            named.values_mut().for_each(&mut *visit);
        }
    }
    for key in ["items", "additionalProperties", "propertyNames", "contains"] {
        if let Some(nested) = schema.get_mut(key) {
            visit(nested);
        }
    }
    for key in ["anyOf", "oneOf", "allOf", "prefixItems"] {
        if let Some(Value::Array(subschemas)) = schema.get_mut(key) {
            subschemas.iter_mut().for_each(&mut *visit);
        }
    }
}

/// Removes the null that `schemars` adds for an `Option`, and a null default.
fn drop_null(schema: &mut Value) {
    let Some(map) = schema.as_object_mut() else {
        return;
    };

    if map.get("default").is_some_and(Value::is_null) {
        map.remove("default");
    }
    if let Some(Value::Array(types)) = map.get_mut("type") {
        types.retain(|kind| kind != "null");
        if let [kind] = types.as_slice() {
            let kind = kind.clone();
            map.insert("type".to_string(), kind);
        }
    }
    if let Some(Value::Array(values)) = map.get_mut("enum") {
        values.retain(|value| !value.is_null());
    }
    for key in ["anyOf", "oneOf"] {
        let Some(Value::Array(alternatives)) = map.get_mut(key) else {
            continue;
        };
        let before = alternatives.len();
        alternatives.retain(|alternative| alternative.get("type").is_none_or(|kind| kind != "null"));
        if alternatives.len() < before
            && let [Value::Object(only)] = alternatives.as_slice()
        {
            let only = only.clone();
            map.remove(key);
            for (key, value) in only {
                // The option's own description and default win over those of its type.
                map.entry(key).or_insert(value);
            }
        }
    }

    for_each_subschema(map, &mut drop_null);
}

/// Publishes the spellings an option value accepts, for every subschema that
/// enumerates strings.
///
/// `probe` is the parser that reads the value. The spellings `schemars` reports go into
/// the description, and into a list that an editor completes from. Every other spelling
/// the parser takes stays valid: the aliases of a derived enum join the list, and what a
/// hand-written parser normalizes (case, `-` for `_`, surrounding space) becomes a
/// pattern beside it.
fn publish_spellings(schema: &mut Value, probe: &dyn Fn(&str) -> SpellingProbe) {
    let Some(map) = schema.as_object_mut() else {
        return;
    };
    let Some(spellings) = enumerated_spellings(map) else {
        for_each_subschema(map, &mut |nested| publish_spellings(nested, probe));
        return;
    };

    let mut listed: Vec<String> = Vec::new();
    let mut patterns: Vec<String> = Vec::new();
    for spelling in &spellings {
        let result = probe(spelling);
        assert!(result.accepted, "the schema offers `{spelling}`, which does not load");

        let accepted: Vec<String> = match (result.variants, spelling_pattern(spelling, probe)) {
            (Some(variants), _) => variants.iter().map(ToString::to_string).collect(),
            (None, Some(pattern)) => {
                patterns.push(pattern);
                Vec::new()
            }
            (None, None) => other_separator(spelling)
                .filter(|other| probe(other).accepted)
                .into_iter()
                .collect(),
        };
        for spelling in std::iter::once(spelling.clone()).chain(accepted) {
            if !listed.contains(&spelling) {
                listed.push(spelling);
            }
        }
    }

    for keyword in ["enum", "oneOf", "anyOf", "const"] {
        map.remove(keyword);
    }
    map.insert("type".to_string(), json!("string"));
    if patterns.is_empty() {
        map.insert("enum".to_string(), json!(listed));
    } else {
        let pattern = format!("^(?:{})$", patterns.join("|"));
        map.insert("anyOf".to_string(), json!([{ "enum": listed }, { "pattern": pattern }]));
    }

    let sentence = format!("One of `{}`.", spellings.join("`, `"));
    let description = match map.get("description").and_then(Value::as_str) {
        Some(description) if description.ends_with("```") => format!("{description}\n\n{sentence}"),
        Some(description) if description.ends_with('.') => format!("{description} {sentence}"),
        Some(description) => format!("{description}. {sentence}"),
        None => sentence,
    };
    map.insert("description".to_string(), Value::String(description));
}

/// The pattern for the spellings that a normalizing parser reads as `spelling`, or
/// `None` for a parser that takes the exact text. JSON Schema has no `(?i)`, so
/// character classes express the case.
fn spelling_pattern(spelling: &str, probe: &dyn Fn(&str) -> SpellingProbe) -> Option<String> {
    let any_case = probe(&spelling.to_ascii_uppercase()).accepted;
    let any_space = probe(&format!(" {spelling}\t")).accepted;
    if !any_case && !any_space {
        return None;
    }
    let any_separator = other_separator(spelling).is_some_and(|other| probe(&other).accepted);

    let mut pattern = String::new();
    for character in spelling.chars() {
        match character {
            '-' | '_' if any_separator => pattern.push_str("[_-]"),
            letter if letter.is_ascii_alphabetic() && any_case => {
                pattern.extend(['[', letter.to_ascii_uppercase(), letter.to_ascii_lowercase(), ']']);
            }
            other => {
                assert!(
                    other.is_ascii_alphanumeric() || matches!(other, '-' | '_'),
                    "`{spelling}` needs escaping in a pattern"
                );
                pattern.push(other);
            }
        }
    }
    Some(if any_space {
        format!("\\s*{pattern}\\s*")
    } else {
        pattern
    })
}

/// `spelling` with `-` and `_` exchanged, or `None` when it has neither.
fn other_separator(spelling: &str) -> Option<String> {
    spelling.contains(['-', '_']).then(|| {
        spelling
            .chars()
            .map(|character| match character {
                '-' => '_',
                '_' => '-',
                other => other,
            })
            .collect()
    })
}

/// The strings an enumerated subschema lists. `None` when it is not one, or when it
/// lists numbers, which have one spelling.
///
/// `schemars` writes a variant with a doc comment as a `const` of its own, and collects
/// the others in one `enum`, so the alternatives can be of both kinds.
fn enumerated_spellings(map: &Map<String, Value>) -> Option<Vec<String>> {
    let text = |value: &Value| value.as_str().map(str::to_string);

    if let Some(value) = map.get("const") {
        return Some(vec![text(value)?]);
    }
    if let Some(values) = map.get("enum") {
        return values.as_array()?.iter().map(text).collect();
    }
    let mut spellings = Vec::new();
    for alternative in map.get("oneOf").or_else(|| map.get("anyOf"))?.as_array()? {
        spellings.extend(enumerated_spellings(alternative.as_object()?)?);
    }
    Some(spellings)
}

/// A probe for a value that a plain parser reads, outside any rule section.
fn parses_with(accepts: impl Fn(&str) -> bool) -> impl Fn(&str) -> SpellingProbe {
    move |spelling| SpellingProbe {
        accepted: accepts(spelling),
        variants: None,
    }
}

/// `flavor` and `output-format` load through `FromStr`, which matches in any case.
///
/// `$defs/MarkdownFlavor` stays exact, because `[per-file-flavor]` reads its values with
/// the derived `Deserialize`.
fn publish_global_values(properties: &mut Map<String, Value>) {
    let output_format = properties
        .get_mut("output-format")
        .expect("schemars emits `output-format`");
    drop_null(output_format);
    output_format["enum"] = json!(OutputFormat::SPELLINGS);
    publish_spellings(
        output_format,
        &parses_with(|value| value.parse::<OutputFormat>().is_ok()),
    );

    let flavor = properties
        .get_mut("flavor")
        .and_then(Value::as_object_mut)
        .expect("schemars emits `flavor`");
    flavor.remove("$ref");
    let mut spellings = serde_json::to_value(schemars::schema_for!(MarkdownFlavor))
        .expect("the flavor schema serializes")["enum"]
        .take();
    spellings
        .as_array_mut()
        .expect("the flavor schema lists its values")
        .push(json!("none"));
    flavor.insert("enum".to_string(), spellings);
    let mut schema = Value::Object(std::mem::take(flavor));
    publish_spellings(
        &mut schema,
        &parses_with(|value| value.parse::<MarkdownFlavor>().is_ok()),
    );
    // An empty flavor loads as the default one. It is valid, but not worth completing.
    schema["anyOf"]
        .as_array_mut()
        .expect("the flavor is matched in any case")
        .push(json!({ "maxLength": 0 }));
    properties.insert("flavor".to_string(), schema);
}

/// `[rules.MD013]` is accepted as an alias for `[MD013]` (`parsers.rs`), which is
/// how configs ported from markdownlint keep their shape. The wrapper carries the
/// same properties as the root, so it gets the same completion and the same option
/// types; `additionalProperties` stays open for the same parity reason as `[global]`.
fn rules_wrapper_schema(sections: Map<String, Value>) -> Value {
    json!({
        "description": "Rule sections under a `[rules]` heading: `[rules.MD013]` is the same as `[MD013]`.",
        "type": "object",
        "properties": Value::Object(sections),
        "additionalProperties": { "$ref": "#/$defs/RuleConfig" },
    })
}

/// `severity` and `enabled` are valid in every rule section. `schemars` sees
/// only `severity`, because `enabled` is read off the raw config map instead of
/// being deserialized into [`RuleConfig`](super::types::RuleConfig).
fn add_rule_config_keys(defs: &mut Map<String, Value>) {
    let properties = defs
        .get_mut("RuleConfig")
        .and_then(Value::as_object_mut)
        .and_then(|definition| definition.get_mut("properties"))
        .and_then(Value::as_object_mut)
        .expect("schemars emits $defs/RuleConfig.properties");

    properties.insert("enabled".to_string(), enabled_schema());
}

/// The `enabled` entry, shared by every rule definition and by `RuleConfig`, so
/// the two cannot describe the same key differently.
fn enabled_schema() -> Value {
    json!({
        "type": "boolean",
        "description": "Enables or disables this rule."
    })
}

/// Lets `severity` load in any case, as its hand-written `Deserialize` does.
fn publish_severity(defs: &mut Map<String, Value>) {
    let mut schema = json!({
        "description": "Severity of the findings a rule reports, in any case.",
        "enum": [Severity::Error, Severity::Warning, Severity::Info],
    });
    publish_spellings(
        &mut schema,
        &parses_with(|value| serde_json::from_value::<Severity>(json!(value)).is_ok()),
    );
    defs.insert("Severity".to_string(), schema);
}

/// Schema for one option, inferred from the value the rule reports for it.
///
/// Those values are the rule's default config serialized to TOML, which is the
/// same table the loader type-checks user values against, so the inferred type
/// matches what rumdl enforces. A placeholder leaves the value unconstrained, as
/// the loader does.
fn option_schema(value: &toml::Value) -> Value {
    if is_sentinel(value) {
        return json!({});
    }

    match value {
        toml::Value::String(_) => json!({ "type": "string" }),
        toml::Value::Integer(_) => json!({ "type": "integer" }),
        toml::Value::Float(_) => json!({ "type": "number" }),
        toml::Value::Boolean(_) => json!({ "type": "boolean" }),
        toml::Value::Array(items) => array_schema(items),
        toml::Value::Table(_) => json!({ "type": "object" }),
        // No rule has a datetime option today. Should one appear, the value
        // stays unconstrained rather than guessed: the same rule as the
        // sentinels above, and consistent with the loader, which has no JSON
        // form for a datetime to type-check against.
        toml::Value::Datetime(_) => json!({}),
    }
}

/// Arrays hold strings in every rule today; an empty default says nothing about
/// the element type, so in that case only the container is constrained.
fn array_schema(items: &[toml::Value]) -> Value {
    let Some(first) = items.first() else {
        return json!({ "type": "array" });
    };

    let first_schema = option_schema(first);
    if items.iter().all(|item| option_schema(item) == first_schema) {
        json!({ "type": "array", "items": first_schema })
    } else {
        json!({ "type": "array" })
    }
}

/// The spellings a generated description offers for `rule.key`: the words after
/// "One of " in, for example, `MD046.style`.
///
/// Test-only, and deliberately read back out of the generated schema: the guard tests
/// assert that every spelling parses, and they have to check the list an editor shows
/// rather than a list assembled next to it. A description that stops enumerating its
/// spellings therefore fails here instead of quietly shrinking what is covered.
#[cfg(test)]
pub(crate) fn published_spellings(rule: &str, key: &str) -> Vec<String> {
    let schema = config_schema_json();
    let description = schema["$defs"][rule]["properties"][key]["description"]
        .as_str()
        .unwrap_or_else(|| panic!("{rule}.{key} wants a description naming its spellings"));
    let (_, spellings) = description
        .rsplit_once("One of ")
        .unwrap_or_else(|| panic!("{rule}.{key} wants its spellings after \"One of\""));

    spellings
        .trim_end_matches('.')
        .split(", ")
        .map(|spelling| spelling.trim().trim_matches('\u{60}').to_string())
        .collect()
}
