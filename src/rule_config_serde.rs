/// Serde-based configuration system for rules
///
/// This module provides a modern, type-safe configuration system inspired by Ruff's approach.
/// It eliminates manual TOML construction and provides automatic serialization/deserialization.
use serde::Serialize;
use serde::de::DeserializeOwned;
use std::sync::atomic::{AtomicBool, Ordering};

/// Trait for rule configurations
pub trait RuleConfig: Serialize + DeserializeOwned + Default + Clone {
    /// The rule name (e.g., "MD009")
    const RULE_NAME: &'static str;

    /// Read settings as linting does, including any field-level fallbacks.
    fn for_query(config: &crate::config::Config, _field: Option<&str>) -> Option<Self> {
        try_load_rule_config(config)
    }

    /// What this rule's section gets wrong, or cannot have as written, one
    /// message per problem. Each message names the rule.
    fn config_problems(config: &crate::config::Config) -> Vec<String> {
        match read_rule_config::<Self>(config) {
            Ok(settings) => pattern_problems(config, &settings),
            Err(problem) => vec![problem],
        }
    }

    /// The settings that the rule compiles as regular expressions, as
    /// (option, pattern). The rule runs without one that does not compile, which
    /// [`Self::config_problems`] reports.
    fn patterns(&self) -> Vec<(&'static str, &str)> {
        Vec::new()
    }
}

/// Reports what is wrong with one rule's section of a config.
/// See [`RuleConfig::config_problems`].
pub type ConfigCheck = fn(&crate::config::Config) -> Vec<String>;

/// Load a rule's section, or its defaults when the section is unusable.
///
/// Loading is silent: a rule is built once per config group and again for every
/// file with inline configuration. Whoever takes in the settings reports them,
/// through [`RuleRegistry::section_problems`](crate::config::RuleRegistry::section_problems).
pub fn load_rule_config<T: RuleConfig>(config: &crate::config::Config) -> T {
    read_rule_config(config).unwrap_or_default()
}

/// Return None when linting has to discard a malformed rule section.
pub fn try_load_rule_config<T: RuleConfig>(config: &crate::config::Config) -> Option<T> {
    read_rule_config(config).ok()
}

/// Read a rule's section, or explain why it is unusable.
pub(crate) fn read_rule_config<T: RuleConfig>(config: &crate::config::Config) -> Result<T, String> {
    let Some(rule_config) = config.rules.get(T::RULE_NAME) else {
        return Ok(T::default());
    };
    let options = rule_config
        .values
        .iter()
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    read_options(config, options).map_err(|detail| {
        format!(
            "Invalid configuration for rule {rule}: {detail}. Using default values for rule {rule}.",
            rule = T::RULE_NAME
        )
    })
}

/// Explain which options in a rule's section are unusable, one message for each.
///
/// For a rule that reads its options one by one, so that an option it cannot read
/// leaves the others in effect.
pub(crate) fn option_problems<T: RuleConfig>(config: &crate::config::Config) -> Vec<String> {
    let Some(rule_config) = config.rules.get(T::RULE_NAME) else {
        return Vec::new();
    };
    rule_config
        .values
        .iter()
        .filter_map(|(option, value)| {
            let detail = read_options::<T>(config, toml::Table::from_iter([(option.clone(), value.clone())])).err()?;
            Some(format!(
                "Invalid configuration for rule {}: {detail}. Using the default value of '{option}'.",
                T::RULE_NAME
            ))
        })
        .collect()
}

/// Explain which patterns in a rule's settings do not compile, one message for each.
fn pattern_problems<T: RuleConfig>(config: &crate::config::Config, settings: &T) -> Vec<String> {
    settings
        .patterns()
        .into_iter()
        .filter_map(|(option, pattern)| {
            let error = regex::Regex::new(pattern).err()?;
            // The error prints the pattern, which a message may not always quote.
            let detail = if config.withholds_rule_value(T::RULE_NAME, option) {
                crate::config::WITHHELD.to_string()
            } else {
                error.to_string()
            };
            Some(format!(
                "Invalid {option} for {}: {detail}. The pattern is ignored.",
                T::RULE_NAME
            ))
        })
        .collect()
}

/// Read options of `T`'s rule out of `config`, or return what is wrong with them.
fn read_options<T: RuleConfig>(config: &crate::config::Config, options: toml::Table) -> Result<T, String> {
    let withheld = options
        .keys()
        .any(|option| config.withholds_rule_value(T::RULE_NAME, option));
    // Deserializing from TOML honors the serde aliases of the struct.
    toml::Value::Table(options).try_into::<T>().map_err(|error| {
        // The error quotes the value it could not read, which is text out of
        // whichever file supplied it; a file reached through `extends` is one this
        // project only pointed at, so its text is left out. The error does not say
        // which option it is about, so one such option withholds them all.
        if withheld {
            crate::config::WITHHELD.to_string()
        } else {
            error
                .to_string()
                .lines()
                .map(str::trim)
                .filter(|line| !line.is_empty())
                .collect::<Vec<_>>()
                .join(" ")
        }
    })
}

/// Whether `option` was set in the configuration for `rule` rather than defaulted.
///
/// A rule reads this once, in `from_config`, because it is the only place that still
/// sees the raw config: [`load_rule_config`] fills the gaps with defaults, after which
/// a configured value and a defaulted one are indistinguishable. The answer only ever
/// decides what the user is told, never what the rule enforces.
pub fn option_is_explicit(config: &crate::config::Config, rule: &str, option: &str) -> bool {
    config
        .rules
        .get(rule)
        .is_some_and(|rule_config| rule_config.values.contains_key(option))
}

/// Reports, at most once per process, that a flavor did not adopt a configured value.
///
/// The report belongs in `from_config` with the rest of the house style, but a flavor
/// is also auto-detected per file (MDG for `*.feature.md`), so the override is only
/// knowable at check/fix time. That makes it reachable once per matching file rather
/// than once per run, and a repository of feature files would bury the terminal in
/// repeats. Each rule holds one notice in a `static`, so process-wide state keeps it
/// to a single line per rule.
///
/// A caller reports only what it cannot satisfy: it decides which configured values
/// are incompatible and supplies the reason, and calls [`report`](Self::report) only
/// for those. Reaching `report` is what marks the notice as spent.
///
/// MD007 warns in the same voice but does not fit here: its overrides follow from
/// the configured flavors alone, so its [`RuleConfig::config_problems`] reports them.
pub struct FlavorOverrideNotice(AtomicBool);

impl FlavorOverrideNotice {
    pub const fn new() -> Self {
        Self(AtomicBool::new(false))
    }

    /// Report that `rule`'s `option` was configured as `configured` but the flavor
    /// enforces `enforced`, because of `reason` — a bare clause, without the
    /// surrounding parentheses or trailing punctuation.
    pub fn report(&self, rule: &str, option: &str, configured: &str, enforced: &str, reason: &str) {
        if self.0.swap(true, Ordering::Relaxed) {
            return;
        }
        eprintln!("{}", Self::message(rule, option, configured, enforced, reason));
    }

    /// The reported line. Separate from [`report`](Self::report) so a test can read
    /// the text that only a spent notice would otherwise print.
    ///
    /// MDG is the only flavor that overrides a configured value this way, so it is the
    /// only one the line can name; taking the name from the enum keeps the two in step.
    /// A second such flavor would have to be passed in.
    fn message(rule: &str, option: &str, configured: &str, enforced: &str, reason: &str) -> String {
        format!(
            "{} {rule}: {flavor} flavor requires {option}=\"{enforced}\" \
             ({reason}). Overriding {option}=\"{configured}\" to {option}=\"{enforced}\".",
            crate::utils::warning_label("config warning"),
            flavor = crate::config::MarkdownFlavor::MDG.name()
        )
    }
}

impl Default for FlavorOverrideNotice {
    fn default() -> Self {
        Self::new()
    }
}

/// Sentinel value used in config schema tables to represent nullable (Option) fields.
/// When a rule config field is `Option<T>` with default `None`, JSON serialization produces
/// `null`, which `json_to_toml_value` drops. This sentinel preserves the key in the schema
/// so config validation recognizes it as valid.
const NULLABLE_SENTINEL: &str = "\0__nullable__";

/// Sentinel value used in config schema tables to mark fields that accept multiple TOML
/// types (e.g. a custom deserializer that takes either a scalar or a list). The schema
/// is derived from a serialized default which can only encode one type, so without a
/// sentinel the validator would reject the documented alternative form. Marking the key
/// polymorphic tells the validator to accept any value type for that key while still
/// preserving key-name validation and alias resolution.
const POLYMORPHIC_SENTINEL: &str = "\0__polymorphic__";

/// Returns true if the TOML value is a nullable sentinel placeholder.
pub fn is_nullable_sentinel(value: &toml::Value) -> bool {
    matches!(value, toml::Value::String(s) if s == NULLABLE_SENTINEL)
}

/// Returns true if the TOML value is a polymorphic sentinel placeholder.
pub fn is_polymorphic_sentinel(value: &toml::Value) -> bool {
    matches!(value, toml::Value::String(s) if s == POLYMORPHIC_SENTINEL)
}

/// Returns true if the TOML value is any sentinel placeholder.
///
/// The loader skips type checking for these placeholders. A nullable key can
/// still declare a concrete schema for its value when present.
pub fn is_sentinel(value: &toml::Value) -> bool {
    is_nullable_sentinel(value) || is_polymorphic_sentinel(value)
}

/// Construct a polymorphic sentinel TOML value. Used by the `RuleRegistry` to overwrite
/// schema entries for keys returned by `Rule::polymorphic_config_keys()`, so the validator
/// skips the type check rather than flagging the alternative form as invalid. Rules must
/// not call this from `default_config_section()`: a sentinel belongs to `config_schema()`
/// and would leak into user-facing output (e.g. `rumdl config --defaults`).
pub fn polymorphic_sentinel_value() -> toml::Value {
    toml::Value::String(POLYMORPHIC_SENTINEL.to_string())
}

/// Build a TOML schema table from a rule config struct, preserving nullable (Option) keys.
///
/// Unlike the standard JSON→TOML path (which drops null keys), this function inserts a
/// sentinel value for null JSON fields so the key still appears in the schema. The sentinel
/// is filtered out by `RuleRegistry::expected_value_for()` to skip type checking for those keys.
pub fn config_schema_table<T: RuleConfig>(config: &T) -> Option<toml::map::Map<String, toml::Value>> {
    let json_value = serde_json::to_value(config).ok()?;
    let obj = json_value.as_object()?;
    let mut table = toml::map::Map::new();
    for (k, v) in obj {
        if v.is_null() {
            table.insert(k.clone(), toml::Value::String(NULLABLE_SENTINEL.to_string()));
        } else {
            // Use the converted value, or fall back to a sentinel if conversion fails.
            // Every field in the config struct should appear in the schema for key validation.
            let toml_v = json_to_toml_value(v).unwrap_or_else(|| toml::Value::String(NULLABLE_SENTINEL.to_string()));
            table.insert(k.clone(), toml_v);
        }
    }
    Some(table)
}

/// User-facing default config section for a rule backed by a serde `RuleConfig` struct.
///
/// Serializes `T::default()` through the JSON→TOML path, which drops nullable
/// (`None`) fields: an unset `Option` has no default a user could write down, and
/// inventing one (an empty string, a zero) would read as a real setting. Returns
/// `None` when no fields remain. Config validation reads [`config_schema_for`], which
/// keeps those keys.
pub fn default_config_section_for<T: RuleConfig>() -> Option<(String, toml::Value)> {
    let json_value = serde_json::to_value(T::default()).ok()?;
    let toml_value = json_to_toml_value(&json_value)?;
    match toml_value {
        toml::Value::Table(table) if !table.is_empty() => Some((T::RULE_NAME.to_string(), toml::Value::Table(table))),
        _ => None,
    }
}

/// Validation schema for a rule backed by a serde `RuleConfig` struct: every field the
/// struct will deserialize, with nullable (`None`) fields kept as sentinels so key
/// validation recognizes `Option`-typed settings. Returns `None` when the struct has no
/// serialized fields, like [`default_config_section_for`].
pub fn config_schema_for<T: RuleConfig>() -> Option<(String, toml::Value)> {
    let table = config_schema_table(&T::default())?;
    if table.is_empty() {
        return None;
    }
    Some((T::RULE_NAME.to_string(), toml::Value::Table(table)))
}

/// JSON Schema for a rule config struct, derived from the struct's own serde shape.
///
/// Where [`config_schema_for`] reports one sample value per key, this reports the type,
/// the doc comment and the enum variants the struct actually declares, which is what an
/// editor needs to complete and explain an option. The struct that deserializes a rule
/// section is therefore also the one that describes it: there is no second list of option
/// metadata to keep in sync.
///
/// The returned object carries `properties` only. `required` is dropped because rumdl
/// accepts a section with any subset of its keys; a schema that demanded them would be
/// stricter than the loader. Nested types are inlined so every `$ref` that reaches the
/// published schema points into the document's own `$defs`, which this module owns.
pub fn config_json_schema_for<T: RuleConfig + schemars::JsonSchema>() -> Option<(String, serde_json::Value)> {
    config_json_schema_named::<T>(T::RULE_NAME)
}

/// Same as [`config_json_schema_for`], for a config struct that is not a full
/// [`RuleConfig`].
///
/// A handful of rules read their options field by field instead of deserializing a
/// `RuleConfig`, so their config struct carries the doc comments without implementing the
/// trait. They name themselves here instead, which keeps one derivation path.
pub fn config_json_schema_named<T: schemars::JsonSchema>(name: &str) -> Option<(String, serde_json::Value)> {
    let settings = schemars::generate::SchemaSettings::draft2020_12().with(|settings| {
        settings.inline_subschemas = true;
        // The document declares its meta-schema once, at the root.
        settings.meta_schema = None;
    });

    let schema = settings.into_generator().into_root_schema_for::<T>();
    let mut value = serde_json::to_value(schema).ok()?;
    {
        let object = value.as_object_mut()?;
        object.remove("required");
        object.remove("title");
        object.get("properties")?;
    }
    strip_nonstandard_formats(&mut value);

    Some((name.to_string(), value))
}

/// What a rule's own deserializer says about one spelling of an option value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpellingProbe {
    /// Whether the rule's config section loads with this spelling.
    pub accepted: bool,
    /// The variants the option declares, `#[serde(alias)]` spellings included, when
    /// a derived `Deserialize` reads the value. A hand-written parser reads a string
    /// and declares nothing.
    pub variants: Option<&'static [&'static str]>,
}

/// Loads `T` from a section that holds only `key = spelling`.
///
/// The published schema asks the loader which spellings it takes instead of keeping a
/// second list. An option that wants a list receives one with `spelling` as its only
/// entry.
pub fn probe_spelling<T: RuleConfig>(key: &str, spelling: &str) -> SpellingProbe {
    let variants = std::cell::Cell::new(None);
    let value = ProbeValue {
        spelling,
        variants: &variants,
    };
    let section = serde::de::value::MapDeserializer::new(std::iter::once((key, value)));
    let accepted = T::deserialize(section).is_ok();
    SpellingProbe {
        accepted,
        variants: variants.get(),
    }
}

/// The deserializer behind [`probe_spelling`]: a string that notes the variants a
/// derived enum asks for.
#[derive(Clone, Copy)]
struct ProbeValue<'a> {
    spelling: &'a str,
    variants: &'a std::cell::Cell<Option<&'static [&'static str]>>,
}

impl<'de> serde::de::IntoDeserializer<'de, serde::de::value::Error> for ProbeValue<'_> {
    type Deserializer = Self;

    fn into_deserializer(self) -> Self {
        self
    }
}

impl<'de> serde::Deserializer<'de> for ProbeValue<'_> {
    type Error = serde::de::value::Error;

    fn deserialize_any<V: serde::de::Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
        visitor.visit_str(self.spelling)
    }

    fn deserialize_option<V: serde::de::Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
        visitor.visit_some(self)
    }

    fn deserialize_newtype_struct<V: serde::de::Visitor<'de>>(
        self,
        _name: &'static str,
        visitor: V,
    ) -> Result<V::Value, Self::Error> {
        visitor.visit_newtype_struct(self)
    }

    fn deserialize_seq<V: serde::de::Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
        visitor.visit_seq(serde::de::value::SeqDeserializer::new(std::iter::once(self)))
    }

    fn deserialize_enum<V: serde::de::Visitor<'de>>(
        self,
        _name: &'static str,
        variants: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Self::Error> {
        self.variants.set(Some(variants));
        visitor.visit_enum(serde::de::value::StrDeserializer::new(self.spelling))
    }

    serde::forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string bytes byte_buf
        unit unit_struct tuple tuple_struct map struct identifier ignored_any
    }
}

/// Removes `format` values that JSON Schema does not define.
///
/// `schemars` writes `format: "uint"` for a `usize` and `format: "uint8"` for a `u8`.
/// Neither is a JSON Schema format — draft 2020-12 has no unsigned integer formats — and
/// publishing them once already had to be undone (#368 was "Remove non-standard `uint`
/// format", because editors reported validation errors). The bound the format stood in
/// for comes through as `minimum`/`maximum`, so dropping it loses nothing.
fn strip_nonstandard_formats(value: &mut serde_json::Value) {
    /// The formats the specification defines, which an editor may act on.
    const STANDARD_FORMATS: [&str; 26] = [
        "date-time",
        "date",
        "time",
        "duration",
        "email",
        "idn-email",
        "hostname",
        "idn-hostname",
        "ipv4",
        "ipv6",
        "uuid",
        "uri",
        "uri-reference",
        "uri-template",
        "iri",
        "iri-reference",
        "json-pointer",
        "relative-json-pointer",
        "regex",
        "int32",
        "int64",
        "float",
        "double",
        "password",
        "binary",
        "byte",
    ];

    match value {
        serde_json::Value::Object(map) => {
            let nonstandard = match map.get("format") {
                Some(serde_json::Value::String(format)) => !STANDARD_FORMATS.contains(&format.as_str()),
                _ => false,
            };
            if nonstandard {
                map.remove("format");
            }
            for nested in map.values_mut() {
                strip_nonstandard_formats(nested);
            }
        }
        serde_json::Value::Array(items) => {
            for item in items {
                strip_nonstandard_formats(item);
            }
        }
        _ => {}
    }
}

/// Implements `config_schema` for a rule backed by a serde `RuleConfig` struct, so the
/// set of keys config validation accepts is derived from the same struct `from_config`
/// deserializes and cannot drift from it. Use inside the rule's `impl Rule` block.
///
/// Rules that also want the derived user-facing defaults use
/// [`impl_rule_config_sections`](crate::impl_rule_config_sections!); this macro
/// alone is for a rule that presents its defaults differently (ordering,
/// commentary) but still deserializes through serde.
#[macro_export]
macro_rules! impl_rule_config_schema {
    ($config_ty:ty) => {
        fn parsed_config(&self, config: &$crate::config::Config, field: Option<&str>) -> Option<toml::Table> {
            let parsed = <$config_ty as $crate::rule_config_serde::RuleConfig>::for_query(config, field)?;
            toml::Table::try_from(parsed).ok()
        }

        fn config_check(&self) -> Option<$crate::rule_config_serde::ConfigCheck> {
            Some(<$config_ty as $crate::rule_config_serde::RuleConfig>::config_problems)
        }

        fn config_schema(&self) -> Option<(String, toml::Value)> {
            $crate::rule_config_serde::config_schema_for::<$config_ty>()
        }

        fn config_json_schema(&self) -> Option<(String, serde_json::Value)> {
            $crate::rule_config_serde::config_json_schema_for::<$config_ty>()
        }

        fn probe_config_spelling(&self, key: &str, spelling: &str) -> Option<$crate::rule_config_serde::SpellingProbe> {
            Some($crate::rule_config_serde::probe_spelling::<$config_ty>(
                key, spelling,
            ))
        }
    };
}

/// Implements `default_config_section` and `config_schema` for a rule backed by a serde
/// `RuleConfig` struct. Use inside the rule's `impl Rule` block. Rules that also want
/// the derived `from_config` use [`impl_rule_config_methods`](crate::impl_rule_config_methods!).
#[macro_export]
macro_rules! impl_rule_config_sections {
    ($config_ty:ty) => {
        fn default_config_section(&self) -> Option<(String, toml::Value)> {
            $crate::rule_config_serde::default_config_section_for::<$config_ty>()
        }

        $crate::impl_rule_config_schema!($config_ty);
    };
}

/// Implements `default_config_section`, `config_schema` and `from_config` for a rule
/// backed by a serde `RuleConfig` struct. Use inside the rule's `impl Rule` block; the
/// rule must provide a `from_config_struct(config)` constructor.
#[macro_export]
macro_rules! impl_rule_config_methods {
    ($config_ty:ty) => {
        $crate::impl_rule_config_sections!($config_ty);

        fn from_config(config: &$crate::config::Config) -> Box<dyn $crate::rule::Rule>
        where
            Self: Sized,
        {
            Box::new(Self::from_config_struct(
                $crate::rule_config_serde::load_rule_config::<$config_ty>(config),
            ))
        }
    };
}

/// Convert JSON value to TOML value for default config generation
pub fn json_to_toml_value(json_val: &serde_json::Value) -> Option<toml::Value> {
    match json_val {
        serde_json::Value::Null => None,
        serde_json::Value::Bool(b) => Some(toml::Value::Boolean(*b)),
        serde_json::Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                Some(toml::Value::Integer(i))
            } else {
                n.as_f64().map(toml::Value::Float)
            }
        }
        serde_json::Value::String(s) => Some(toml::Value::String(s.clone())),
        serde_json::Value::Array(arr) => {
            let toml_arr: Vec<_> = arr.iter().filter_map(json_to_toml_value).collect();
            Some(toml::Value::Array(toml_arr))
        }
        serde_json::Value::Object(obj) => {
            let mut toml_table = toml::map::Map::new();
            for (k, v) in obj {
                if let Some(toml_v) = json_to_toml_value(v) {
                    toml_table.insert(k.clone(), toml_v);
                }
            }
            Some(toml::Value::Table(toml_table))
        }
    }
}

/// Check if a key looks like a rule name (MD### format)
///
/// Rule names must start with "MD" (case-insensitive) followed by digits.
pub fn is_rule_name(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    upper.starts_with("MD") && upper.len() >= 4 && upper[2..].chars().all(|c| c.is_ascii_digit())
}

/// Result of converting JSON to RuleConfig, with any warnings
#[derive(Debug, Default)]
pub struct RuleConfigConversion {
    /// The converted rule configuration
    pub config: Option<crate::config::RuleConfig>,
    /// Warnings about invalid or ignored values
    pub warnings: Vec<String>,
}

/// Convert a JSON rule configuration to an internal RuleConfig
///
/// Supports all rule configuration options including:
/// - `severity`: "error", "warning", or "info"
/// - Any rule-specific options (converted from JSON to TOML values)
///
/// Returns `None` if the JSON value is not an object.
pub fn json_to_rule_config(json_value: &serde_json::Value) -> Option<crate::config::RuleConfig> {
    json_to_rule_config_with_warnings(json_value).config
}

/// Convert a JSON rule configuration to an internal RuleConfig, collecting warnings
///
/// Like `json_to_rule_config`, but also returns warnings for invalid values.
/// Use this when you want to report configuration issues to the user.
pub fn json_to_rule_config_with_warnings(json_value: &serde_json::Value) -> RuleConfigConversion {
    use std::collections::BTreeMap;

    let mut result = RuleConfigConversion::default();

    let Some(obj) = json_value.as_object() else {
        result.warnings.push(format!(
            "Expected object for rule config, got {}",
            json_type_name(json_value)
        ));
        return result;
    };

    let mut values = BTreeMap::new();
    let mut severity = None;

    for (key, val) in obj {
        // Handle severity specially
        if key == "severity" {
            if let Some(s) = val.as_str() {
                match s.to_lowercase().as_str() {
                    "error" => severity = Some(crate::rule::Severity::Error),
                    "warning" => severity = Some(crate::rule::Severity::Warning),
                    "info" => severity = Some(crate::rule::Severity::Info),
                    _ => {
                        result.warnings.push(format!(
                            "Invalid severity '{s}', expected 'error', 'warning', or 'info'"
                        ));
                    }
                }
            } else {
                result
                    .warnings
                    .push(format!("Severity must be a string, got {}", json_type_name(val)));
            }
            continue;
        }

        // Convert JSON value to TOML value
        if let Some(toml_val) = json_to_toml_value(val) {
            values.insert(key.clone(), toml_val);
        } else if !val.is_null() {
            result
                .warnings
                .push(format!("Could not convert '{key}' value to config format"));
        }
    }

    result.config = Some(crate::config::RuleConfig { severity, values });
    result
}

/// Get a human-readable type name for a JSON value
fn json_type_name(val: &serde_json::Value) -> &'static str {
    match val {
        serde_json::Value::Null => "null",
        serde_json::Value::Bool(_) => "boolean",
        serde_json::Value::Number(_) => "number",
        serde_json::Value::String(_) => "string",
        serde_json::Value::Array(_) => "array",
        serde_json::Value::Object(_) => "object",
    }
}

/// Convert TOML value to JSON value
pub fn toml_value_to_json(toml_val: &toml::Value) -> Option<serde_json::Value> {
    match toml_val {
        toml::Value::String(s) => Some(serde_json::Value::String(s.clone())),
        toml::Value::Integer(i) => Some(serde_json::json!(i)),
        toml::Value::Float(f) => Some(serde_json::json!(f)),
        toml::Value::Boolean(b) => Some(serde_json::Value::Bool(*b)),
        toml::Value::Array(arr) => {
            let json_arr: Vec<_> = arr.iter().filter_map(toml_value_to_json).collect();
            Some(serde_json::Value::Array(json_arr))
        }
        toml::Value::Table(table) => {
            let mut json_obj = serde_json::Map::new();
            for (k, v) in table {
                if let Some(json_v) = toml_value_to_json(v) {
                    json_obj.insert(k.clone(), json_v);
                }
            }
            Some(serde_json::Value::Object(json_obj))
        }
        toml::Value::Datetime(_) => None, // JSON doesn't have a native datetime type
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::{Deserialize, Serialize};
    use std::collections::BTreeMap;

    // Test configuration struct
    #[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
    #[serde(default)]
    struct TestRuleConfig {
        #[serde(default)]
        enabled: bool,
        #[serde(default)]
        indent: i64,
        #[serde(default)]
        style: String,
        #[serde(default)]
        items: Vec<String>,
    }

    impl RuleConfig for TestRuleConfig {
        const RULE_NAME: &'static str = "TEST001";
    }

    /// Config struct with nullable (Option) fields for testing sentinel behavior.
    /// Mirrors the pattern used by MD072Config: no `skip_serializing_if`, so
    /// `serde_json::to_value` produces `null` for None fields (which we convert to sentinels).
    #[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
    #[serde(default)]
    struct NullableTestConfig {
        #[serde(default)]
        enabled: bool,
        #[serde(default, alias = "key-order")]
        key_order: Option<Vec<String>>,
        #[serde(default, alias = "title-pattern")]
        title_pattern: Option<String>,
    }

    impl RuleConfig for NullableTestConfig {
        const RULE_NAME: &'static str = "TEST_NULLABLE";
    }

    #[test]
    fn test_is_nullable_sentinel() {
        let sentinel = toml::Value::String(NULLABLE_SENTINEL.to_string());
        assert!(is_nullable_sentinel(&sentinel));

        let regular = toml::Value::String("normal".to_string());
        assert!(!is_nullable_sentinel(&regular));

        let integer = toml::Value::Integer(42);
        assert!(!is_nullable_sentinel(&integer));
    }

    #[test]
    fn test_is_polymorphic_sentinel() {
        let sentinel = polymorphic_sentinel_value();
        assert!(is_polymorphic_sentinel(&sentinel));

        // Polymorphic and nullable sentinels are distinct
        let nullable = toml::Value::String(NULLABLE_SENTINEL.to_string());
        assert!(!is_polymorphic_sentinel(&nullable));
        assert!(!is_nullable_sentinel(&sentinel));

        let regular = toml::Value::String("normal".to_string());
        assert!(!is_polymorphic_sentinel(&regular));
    }

    #[test]
    fn test_config_schema_table_preserves_nullable_keys() {
        let config = NullableTestConfig::default();
        let table = config_schema_table(&config).unwrap();

        // All keys should be present, including the Option fields
        assert!(table.contains_key("enabled"), "enabled key missing");
        assert!(table.contains_key("key_order"), "key_order key missing");
        assert!(table.contains_key("title_pattern"), "title_pattern key missing");

        // Option fields should have sentinel values
        assert!(is_nullable_sentinel(table.get("key_order").unwrap()));
        assert!(is_nullable_sentinel(table.get("title_pattern").unwrap()));

        // Non-option field should have real value
        assert_eq!(table.get("enabled"), Some(&toml::Value::Boolean(false)));
    }

    #[test]
    fn test_config_schema_table_non_null_option_uses_real_value() {
        let config = NullableTestConfig {
            enabled: true,
            key_order: Some(vec!["title".to_string(), "date".to_string()]),
            title_pattern: Some("pattern".to_string()),
        };
        let table = config_schema_table(&config).unwrap();

        // Non-null Option fields should have real TOML values
        let key_order = table.get("key_order").unwrap();
        assert!(!is_nullable_sentinel(key_order));
        assert!(matches!(key_order, toml::Value::Array(_)));

        let title_pattern = table.get("title_pattern").unwrap();
        assert!(!is_nullable_sentinel(title_pattern));
        assert_eq!(title_pattern, &toml::Value::String("pattern".to_string()));
    }

    #[test]
    fn test_json_to_toml_value_still_drops_null() {
        // The existing json_to_toml_value behavior is preserved
        assert!(json_to_toml_value(&serde_json::Value::Null).is_none());
    }

    #[test]
    fn test_config_schema_table_all_keys_present() {
        let config = NullableTestConfig::default();
        let table = config_schema_table(&config).unwrap();
        assert_eq!(table.len(), 3, "Expected 3 keys: enabled, key_order, title_pattern");
    }

    #[test]
    fn test_config_schema_table_never_drops_keys() {
        // Every field in a config struct must appear in the schema table,
        // even if json_to_toml_value would fail for its value type.
        // Build a JSON object manually with a value that json_to_toml_value drops (null).
        let mut obj = serde_json::Map::new();
        obj.insert("real_key".to_string(), serde_json::json!(42));
        obj.insert("null_key".to_string(), serde_json::Value::Null);
        let json = serde_json::Value::Object(obj);

        // Simulate config_schema_table logic directly
        let obj = json.as_object().unwrap();
        let mut table = toml::map::Map::new();
        for (k, v) in obj {
            if v.is_null() {
                table.insert(k.clone(), toml::Value::String(NULLABLE_SENTINEL.to_string()));
            } else {
                let toml_v =
                    json_to_toml_value(v).unwrap_or_else(|| toml::Value::String(NULLABLE_SENTINEL.to_string()));
                table.insert(k.clone(), toml_v);
            }
        }

        assert_eq!(table.len(), 2, "Both keys must be present");
        assert!(table.contains_key("real_key"));
        assert!(table.contains_key("null_key"));
    }

    #[test]
    fn test_toml_value_to_json_basic_types() {
        // String
        let toml_str = toml::Value::String("hello".to_string());
        let json_str = toml_value_to_json(&toml_str).unwrap();
        assert_eq!(json_str, serde_json::Value::String("hello".to_string()));

        // Integer
        let toml_int = toml::Value::Integer(42);
        let json_int = toml_value_to_json(&toml_int).unwrap();
        assert_eq!(json_int, serde_json::json!(42));

        // Float
        let toml_float = toml::Value::Float(1.234);
        let json_float = toml_value_to_json(&toml_float).unwrap();
        assert_eq!(json_float, serde_json::json!(1.234));

        // Boolean
        let toml_bool = toml::Value::Boolean(true);
        let json_bool = toml_value_to_json(&toml_bool).unwrap();
        assert_eq!(json_bool, serde_json::Value::Bool(true));
    }

    #[test]
    fn test_toml_value_to_json_complex_types() {
        // Array
        let toml_arr = toml::Value::Array(vec![
            toml::Value::String("a".to_string()),
            toml::Value::String("b".to_string()),
        ]);
        let json_arr = toml_value_to_json(&toml_arr).unwrap();
        assert_eq!(json_arr, serde_json::json!(["a", "b"]));

        // Table
        let mut toml_table = toml::map::Map::new();
        toml_table.insert("key1".to_string(), toml::Value::String("value1".to_string()));
        toml_table.insert("key2".to_string(), toml::Value::Integer(123));
        let toml_tbl = toml::Value::Table(toml_table);
        let json_tbl = toml_value_to_json(&toml_tbl).unwrap();

        let expected = serde_json::json!({
            "key1": "value1",
            "key2": 123
        });
        assert_eq!(json_tbl, expected);
    }

    #[test]
    fn test_toml_value_to_json_datetime() {
        // Datetime should return None
        let toml_dt = toml::Value::Datetime("2023-01-01T00:00:00Z".parse().unwrap());
        assert!(toml_value_to_json(&toml_dt).is_none());
    }

    #[test]
    fn test_json_to_toml_value_basic_types() {
        // Null
        assert!(json_to_toml_value(&serde_json::Value::Null).is_none());

        // Bool
        let json_bool = serde_json::Value::Bool(false);
        let toml_bool = json_to_toml_value(&json_bool).unwrap();
        assert_eq!(toml_bool, toml::Value::Boolean(false));

        // Integer
        let json_int = serde_json::json!(42);
        let toml_int = json_to_toml_value(&json_int).unwrap();
        assert_eq!(toml_int, toml::Value::Integer(42));

        // Float
        let json_float = serde_json::json!(1.234);
        let toml_float = json_to_toml_value(&json_float).unwrap();
        assert_eq!(toml_float, toml::Value::Float(1.234));

        // String
        let json_str = serde_json::Value::String("test".to_string());
        let toml_str = json_to_toml_value(&json_str).unwrap();
        assert_eq!(toml_str, toml::Value::String("test".to_string()));
    }

    #[test]
    fn test_json_to_toml_value_complex_types() {
        // Array
        let json_arr = serde_json::json!(["x", "y", "z"]);
        let toml_arr = json_to_toml_value(&json_arr).unwrap();
        if let toml::Value::Array(arr) = toml_arr {
            assert_eq!(arr.len(), 3);
            assert_eq!(arr[0], toml::Value::String("x".to_string()));
            assert_eq!(arr[1], toml::Value::String("y".to_string()));
            assert_eq!(arr[2], toml::Value::String("z".to_string()));
        } else {
            panic!("Expected array");
        }

        // Object
        let json_obj = serde_json::json!({
            "name": "test",
            "count": 10,
            "active": true
        });
        let toml_obj = json_to_toml_value(&json_obj).unwrap();
        if let toml::Value::Table(table) = toml_obj {
            assert_eq!(table.get("name"), Some(&toml::Value::String("test".to_string())));
            assert_eq!(table.get("count"), Some(&toml::Value::Integer(10)));
            assert_eq!(table.get("active"), Some(&toml::Value::Boolean(true)));
        } else {
            panic!("Expected table");
        }
    }

    #[test]
    fn test_load_rule_config_default() {
        // Create empty config
        let config = crate::config::Config::default();

        // Load config for test rule - should return default
        let rule_config: TestRuleConfig = load_rule_config(&config);
        assert_eq!(rule_config, TestRuleConfig::default());
    }

    #[test]
    fn test_load_rule_config_with_values() {
        // Create config with rule values
        let mut config = crate::config::Config::default();
        let mut rule_values = BTreeMap::new();
        rule_values.insert("enabled".to_string(), toml::Value::Boolean(true));
        rule_values.insert("indent".to_string(), toml::Value::Integer(4));
        rule_values.insert("style".to_string(), toml::Value::String("consistent".to_string()));
        rule_values.insert(
            "items".to_string(),
            toml::Value::Array(vec![
                toml::Value::String("item1".to_string()),
                toml::Value::String("item2".to_string()),
            ]),
        );

        config.rules.insert(
            "TEST001".to_string(),
            crate::config::RuleConfig {
                severity: None,
                values: rule_values,
            },
        );

        // Load config
        let rule_config: TestRuleConfig = load_rule_config(&config);
        assert!(rule_config.enabled);
        assert_eq!(rule_config.indent, 4);
        assert_eq!(rule_config.style, "consistent");
        assert_eq!(rule_config.items, vec!["item1", "item2"]);
    }

    #[test]
    fn test_load_rule_config_partial() {
        // Create config with partial rule values
        let mut config = crate::config::Config::default();
        let mut rule_values = BTreeMap::new();
        rule_values.insert("enabled".to_string(), toml::Value::Boolean(true));
        rule_values.insert("style".to_string(), toml::Value::String("custom".to_string()));

        config.rules.insert(
            "TEST001".to_string(),
            crate::config::RuleConfig {
                severity: None,
                values: rule_values,
            },
        );

        // Load config - missing fields should use defaults from TestRuleConfig::default()
        let rule_config: TestRuleConfig = load_rule_config(&config);
        assert!(rule_config.enabled); // from config
        assert_eq!(rule_config.indent, 0); // default i64
        assert_eq!(rule_config.style, "custom"); // from config
        assert_eq!(rule_config.items, Vec::<String>::new()); // default empty vec
    }

    #[test]
    fn test_conversion_roundtrip() {
        // Test that we can convert TOML -> JSON -> TOML
        let original = toml::Value::Table({
            let mut table = toml::map::Map::new();
            table.insert("string".to_string(), toml::Value::String("test".to_string()));
            table.insert("number".to_string(), toml::Value::Integer(42));
            table.insert("bool".to_string(), toml::Value::Boolean(true));
            table.insert(
                "array".to_string(),
                toml::Value::Array(vec![
                    toml::Value::String("a".to_string()),
                    toml::Value::String("b".to_string()),
                ]),
            );
            table
        });

        let json = toml_value_to_json(&original).unwrap();
        let back_to_toml = json_to_toml_value(&json).unwrap();

        assert_eq!(original, back_to_toml);
    }

    #[test]
    fn test_edge_cases() {
        // Empty array
        let empty_arr = toml::Value::Array(vec![]);
        let json_arr = toml_value_to_json(&empty_arr).unwrap();
        assert_eq!(json_arr, serde_json::json!([]));

        // Empty table
        let empty_table = toml::Value::Table(toml::map::Map::new());
        let json_table = toml_value_to_json(&empty_table).unwrap();
        assert_eq!(json_table, serde_json::json!({}));

        // Nested structures
        let nested = toml::Value::Table({
            let mut outer = toml::map::Map::new();
            outer.insert(
                "inner".to_string(),
                toml::Value::Table({
                    let mut inner = toml::map::Map::new();
                    inner.insert("value".to_string(), toml::Value::Integer(123));
                    inner
                }),
            );
            outer
        });
        let json_nested = toml_value_to_json(&nested).unwrap();
        assert_eq!(
            json_nested,
            serde_json::json!({
                "inner": {
                    "value": 123
                }
            })
        );
    }

    #[test]
    fn test_float_edge_cases() {
        // NaN and infinity are not valid JSON numbers
        let nan = serde_json::Number::from_f64(f64::NAN);
        assert!(nan.is_none());

        let inf = serde_json::Number::from_f64(f64::INFINITY);
        assert!(inf.is_none());

        // Valid float
        let valid_float = toml::Value::Float(1.23);
        let json_float = toml_value_to_json(&valid_float).unwrap();
        assert_eq!(json_float, serde_json::json!(1.23));
    }

    #[test]
    fn test_invalid_config_returns_default() {
        // Create config with unknown field
        let mut config = crate::config::Config::default();
        let mut rule_values = BTreeMap::new();
        rule_values.insert("unknown_field".to_string(), toml::Value::Boolean(true));
        // Use a table value for items, which expects an array
        rule_values.insert("items".to_string(), toml::Value::Table(toml::map::Map::new()));

        config.rules.insert(
            "TEST001".to_string(),
            crate::config::RuleConfig {
                severity: None,
                values: rule_values,
            },
        );

        // Load config - should return default and print warning
        let rule_config: TestRuleConfig = load_rule_config(&config);
        // Should use default values since deserialization failed
        assert_eq!(rule_config, TestRuleConfig::default());
    }

    #[test]
    fn test_invalid_field_type() {
        // Create config with wrong type for field
        let mut config = crate::config::Config::default();
        let mut rule_values = BTreeMap::new();
        // indent should be i64, but we're providing a string
        rule_values.insert("indent".to_string(), toml::Value::String("not_a_number".to_string()));

        config.rules.insert(
            "TEST001".to_string(),
            crate::config::RuleConfig {
                severity: None,
                values: rule_values,
            },
        );

        // Load config - should return default and print warning
        let rule_config: TestRuleConfig = load_rule_config(&config);
        assert_eq!(rule_config, TestRuleConfig::default());
    }

    // ========== Tests for is_rule_name ==========

    #[test]
    fn test_is_rule_name_valid() {
        // Standard rule names
        assert!(is_rule_name("MD001"));
        assert!(is_rule_name("MD060"));
        assert!(is_rule_name("MD123"));
        assert!(is_rule_name("MD999"));

        // Case insensitive
        assert!(is_rule_name("md001"));
        assert!(is_rule_name("Md060"));
        assert!(is_rule_name("mD123"));

        // Longer numbers
        assert!(is_rule_name("MD0001"));
        assert!(is_rule_name("MD12345"));
    }

    #[test]
    fn test_is_rule_name_invalid() {
        // Too short
        assert!(!is_rule_name("MD"));
        assert!(!is_rule_name("MD1"));
        assert!(!is_rule_name("M"));
        assert!(!is_rule_name(""));

        // Non-rule identifiers
        assert!(!is_rule_name("disable"));
        assert!(!is_rule_name("enable"));
        assert!(!is_rule_name("flavor"));
        assert!(!is_rule_name("line-length"));
        assert!(!is_rule_name("global"));

        // Invalid format
        assert!(!is_rule_name("MDA01")); // non-digit after MD
        assert!(!is_rule_name("XD001")); // doesn't start with MD
        assert!(!is_rule_name("MD00A")); // non-digit in number
        assert!(!is_rule_name("1MD001")); // starts with number
        assert!(!is_rule_name("MD-001")); // hyphen in number
    }

    // ========== Tests for json_to_rule_config ==========

    #[test]
    fn test_json_to_rule_config_simple() {
        let json = serde_json::json!({
            "enabled": true,
            "style": "aligned"
        });

        let rule_config = json_to_rule_config(&json).unwrap();

        assert_eq!(rule_config.values.get("enabled"), Some(&toml::Value::Boolean(true)));
        assert_eq!(
            rule_config.values.get("style"),
            Some(&toml::Value::String("aligned".to_string()))
        );
        assert!(rule_config.severity.is_none());
    }

    #[test]
    fn test_json_to_rule_config_with_numbers() {
        let json = serde_json::json!({
            "line-length": 120,
            "max-width": 0,
            "indent": 4
        });

        let rule_config = json_to_rule_config(&json).unwrap();

        assert_eq!(rule_config.values.get("line-length"), Some(&toml::Value::Integer(120)));
        assert_eq!(rule_config.values.get("max-width"), Some(&toml::Value::Integer(0)));
        assert_eq!(rule_config.values.get("indent"), Some(&toml::Value::Integer(4)));
    }

    #[test]
    fn test_json_to_rule_config_with_arrays() {
        let json = serde_json::json!({
            "names": ["JavaScript", "TypeScript", "React"],
            "exclude-patterns": ["*.test.md", "draft-*"]
        });

        let rule_config = json_to_rule_config(&json).unwrap();

        let expected_names = toml::Value::Array(vec![
            toml::Value::String("JavaScript".to_string()),
            toml::Value::String("TypeScript".to_string()),
            toml::Value::String("React".to_string()),
        ]);
        assert_eq!(rule_config.values.get("names"), Some(&expected_names));

        let expected_patterns = toml::Value::Array(vec![
            toml::Value::String("*.test.md".to_string()),
            toml::Value::String("draft-*".to_string()),
        ]);
        assert_eq!(rule_config.values.get("exclude-patterns"), Some(&expected_patterns));
    }

    #[test]
    fn test_json_to_rule_config_with_severity() {
        // Error severity
        let json = serde_json::json!({
            "severity": "error",
            "style": "aligned"
        });
        let rule_config = json_to_rule_config(&json).unwrap();
        assert_eq!(rule_config.severity, Some(crate::rule::Severity::Error));
        assert!(!rule_config.values.contains_key("severity")); // severity should not be in values

        // Warning severity
        let json = serde_json::json!({
            "severity": "warning",
            "enabled": true
        });
        let rule_config = json_to_rule_config(&json).unwrap();
        assert_eq!(rule_config.severity, Some(crate::rule::Severity::Warning));

        // Info severity
        let json = serde_json::json!({
            "severity": "info"
        });
        let rule_config = json_to_rule_config(&json).unwrap();
        assert_eq!(rule_config.severity, Some(crate::rule::Severity::Info));

        // Case insensitive severity
        let json = serde_json::json!({
            "severity": "ERROR"
        });
        let rule_config = json_to_rule_config(&json).unwrap();
        assert_eq!(rule_config.severity, Some(crate::rule::Severity::Error));
    }

    #[test]
    fn test_json_to_rule_config_invalid_severity() {
        // Invalid severity string
        let json = serde_json::json!({
            "severity": "critical",
            "style": "aligned"
        });
        let rule_config = json_to_rule_config(&json).unwrap();
        assert!(rule_config.severity.is_none()); // invalid severity is ignored
        assert_eq!(
            rule_config.values.get("style"),
            Some(&toml::Value::String("aligned".to_string()))
        );

        // Non-string severity
        let json = serde_json::json!({
            "severity": 1,
            "enabled": true
        });
        let rule_config = json_to_rule_config(&json).unwrap();
        assert!(rule_config.severity.is_none()); // non-string severity is ignored
    }

    #[test]
    fn test_json_to_rule_config_non_object() {
        // Non-object values should return None
        assert!(json_to_rule_config(&serde_json::json!(42)).is_none());
        assert!(json_to_rule_config(&serde_json::json!("string")).is_none());
        assert!(json_to_rule_config(&serde_json::json!(true)).is_none());
        assert!(json_to_rule_config(&serde_json::json!([1, 2, 3])).is_none());
        assert!(json_to_rule_config(&serde_json::Value::Null).is_none());
    }

    #[test]
    fn test_json_to_rule_config_empty_object() {
        let json = serde_json::json!({});
        let rule_config = json_to_rule_config(&json).unwrap();
        assert!(rule_config.values.is_empty());
        assert!(rule_config.severity.is_none());
    }

    #[test]
    fn test_json_to_rule_config_nested_objects() {
        // Nested objects should be converted to TOML tables
        let json = serde_json::json!({
            "options": {
                "nested-key": "nested-value",
                "nested-number": 42
            }
        });

        let rule_config = json_to_rule_config(&json).unwrap();

        let options = rule_config.values.get("options").unwrap();
        if let toml::Value::Table(table) = options {
            assert_eq!(
                table.get("nested-key"),
                Some(&toml::Value::String("nested-value".to_string()))
            );
            assert_eq!(table.get("nested-number"), Some(&toml::Value::Integer(42)));
        } else {
            panic!("options should be a table");
        }
    }

    #[test]
    fn test_json_to_rule_config_md060_example() {
        // Real-world MD060 config example
        let json = serde_json::json!({
            "enabled": true,
            "style": "aligned",
            "max-width": 120,
            "column-align": "auto",
            "loose-last-column": false
        });

        let rule_config = json_to_rule_config(&json).unwrap();

        assert_eq!(rule_config.values.get("enabled"), Some(&toml::Value::Boolean(true)));
        assert_eq!(
            rule_config.values.get("style"),
            Some(&toml::Value::String("aligned".to_string()))
        );
        assert_eq!(rule_config.values.get("max-width"), Some(&toml::Value::Integer(120)));
        assert_eq!(
            rule_config.values.get("column-align"),
            Some(&toml::Value::String("auto".to_string()))
        );
        assert_eq!(
            rule_config.values.get("loose-last-column"),
            Some(&toml::Value::Boolean(false))
        );
    }

    #[test]
    fn test_json_to_rule_config_md044_example() {
        // Real-world MD044 config example
        let json = serde_json::json!({
            "names": ["JavaScript", "TypeScript", "GitHub", "macOS"],
            "code-blocks": false,
            "html-elements": false
        });

        let rule_config = json_to_rule_config(&json).unwrap();

        let expected_names = toml::Value::Array(vec![
            toml::Value::String("JavaScript".to_string()),
            toml::Value::String("TypeScript".to_string()),
            toml::Value::String("GitHub".to_string()),
            toml::Value::String("macOS".to_string()),
        ]);
        assert_eq!(rule_config.values.get("names"), Some(&expected_names));
        assert_eq!(
            rule_config.values.get("code-blocks"),
            Some(&toml::Value::Boolean(false))
        );
        assert_eq!(
            rule_config.values.get("html-elements"),
            Some(&toml::Value::Boolean(false))
        );
    }

    // ========== Tests for json_to_rule_config_with_warnings ==========

    #[test]
    fn test_json_to_rule_config_with_warnings_valid() {
        let json = serde_json::json!({
            "severity": "error",
            "enabled": true
        });

        let result = json_to_rule_config_with_warnings(&json);

        assert!(result.config.is_some());
        assert!(
            result.warnings.is_empty(),
            "Expected no warnings, got: {:?}",
            result.warnings
        );
        assert_eq!(result.config.unwrap().severity, Some(crate::rule::Severity::Error));
    }

    #[test]
    fn test_json_to_rule_config_with_warnings_invalid_severity() {
        let json = serde_json::json!({
            "severity": "critical",
            "style": "aligned"
        });

        let result = json_to_rule_config_with_warnings(&json);

        assert!(result.config.is_some());
        assert_eq!(result.warnings.len(), 1);
        assert!(result.warnings[0].contains("Invalid severity 'critical'"));
        // Config should still be created, just without severity
        assert!(result.config.unwrap().severity.is_none());
    }

    #[test]
    fn test_json_to_rule_config_with_warnings_wrong_severity_type() {
        let json = serde_json::json!({
            "severity": 123,
            "enabled": true
        });

        let result = json_to_rule_config_with_warnings(&json);

        assert!(result.config.is_some());
        assert_eq!(result.warnings.len(), 1);
        assert!(result.warnings[0].contains("Severity must be a string"));
    }

    #[test]
    fn test_json_to_rule_config_with_warnings_non_object() {
        let json = serde_json::json!("not an object");

        let result = json_to_rule_config_with_warnings(&json);

        assert!(result.config.is_none());
        assert_eq!(result.warnings.len(), 1);
        assert!(result.warnings[0].contains("Expected object"));
    }

    // ========== Integration tests for Config population ==========

    #[test]
    fn test_rule_config_integration_with_config() {
        // Test that converted rule configs work with the main Config struct
        let mut config = crate::config::Config::default();

        // Simulate what WASM API does: convert JSON to RuleConfig and add to config
        let md060_json = serde_json::json!({
            "enabled": true,
            "style": "aligned",
            "max-width": 120
        });
        let md013_json = serde_json::json!({
            "line-length": 100,
            "code-blocks": false
        });

        if let Some(md060_config) = json_to_rule_config(&md060_json) {
            config.rules.insert("MD060".to_string(), md060_config);
        }
        if let Some(md013_config) = json_to_rule_config(&md013_json) {
            config.rules.insert("MD013".to_string(), md013_config);
        }

        // Verify the configs are in place
        assert!(config.rules.contains_key("MD060"));
        assert!(config.rules.contains_key("MD013"));

        // Verify values can be retrieved
        let md060 = config.rules.get("MD060").unwrap();
        assert_eq!(md060.values.get("enabled"), Some(&toml::Value::Boolean(true)));
        assert_eq!(
            md060.values.get("style"),
            Some(&toml::Value::String("aligned".to_string()))
        );
        assert_eq!(md060.values.get("max-width"), Some(&toml::Value::Integer(120)));
    }

    #[test]
    fn test_rule_config_integration_with_severity() {
        let mut config = crate::config::Config::default();

        let json = serde_json::json!({
            "severity": "error",
            "enabled": true
        });

        if let Some(rule_config) = json_to_rule_config(&json) {
            config.rules.insert("MD041".to_string(), rule_config);
        }

        let md041 = config.rules.get("MD041").unwrap();
        assert_eq!(md041.severity, Some(crate::rule::Severity::Error));
    }

    #[test]
    fn test_rule_config_integration_case_normalization() {
        // Test that rule names are handled correctly (caller should normalize)
        let mut config = crate::config::Config::default();

        let json = serde_json::json!({ "enabled": true });

        // Test various case inputs - caller is responsible for normalization
        for rule_name in ["md060", "MD060", "Md060"] {
            if is_rule_name(rule_name)
                && let Some(rule_config) = json_to_rule_config(&json)
            {
                config.rules.insert(rule_name.to_ascii_uppercase(), rule_config);
            }
        }

        // All should normalize to MD060
        assert!(config.rules.contains_key("MD060"));
        assert_eq!(config.rules.len(), 1); // Only one entry after normalization
    }

    #[test]
    fn test_rule_config_integration_filters_non_rules() {
        // Test that is_rule_name correctly filters non-rule keys
        let keys = ["MD060", "disable", "enable", "flavor", "line-length", "global"];

        let rule_keys: Vec<_> = keys.iter().filter(|k| is_rule_name(k)).collect();

        assert_eq!(rule_keys, vec![&"MD060"]);
    }

    #[test]
    fn test_multiple_rule_configs_with_mixed_validity() {
        // Test handling multiple rules where some have warnings
        let rules = vec![
            ("MD060", serde_json::json!({ "severity": "error", "style": "aligned" })),
            (
                "MD013",
                serde_json::json!({ "severity": "invalid", "line-length": 100 }),
            ),
            ("MD041", serde_json::json!({ "enabled": true })),
        ];

        let mut config = crate::config::Config::default();
        let mut all_warnings = Vec::new();

        for (name, json) in rules {
            let result = json_to_rule_config_with_warnings(&json);
            all_warnings.extend(result.warnings);
            if let Some(rule_config) = result.config {
                config.rules.insert(name.to_string(), rule_config);
            }
        }

        // All rules should be added
        assert_eq!(config.rules.len(), 3);

        // Should have one warning about invalid severity
        assert_eq!(all_warnings.len(), 1);
        assert!(all_warnings[0].contains("Invalid severity"));

        // MD060 should have severity, MD013 should not
        assert_eq!(
            config.rules.get("MD060").unwrap().severity,
            Some(crate::rule::Severity::Error)
        );
        assert!(config.rules.get("MD013").unwrap().severity.is_none());
    }

    #[test]
    fn test_option_is_explicit() {
        let mut values = BTreeMap::new();
        values.insert("style".to_string(), toml::Value::String("indented".to_string()));
        let mut config = crate::config::Config::default();
        config.rules.insert(
            "MD046".to_string(),
            crate::config::RuleConfig { severity: None, values },
        );

        assert!(option_is_explicit(&config, "MD046", "style"));
        // A rule with a section but not this option, and a rule with no section at all.
        assert!(!option_is_explicit(&config, "MD046", "language_required"));
        assert!(!option_is_explicit(&config, "MD048", "style"));
    }

    #[test]
    fn test_flavor_override_notice_reports_once() {
        let notice = FlavorOverrideNotice::new();
        notice.report("MD046", "style", "indented", "fenced", "reason");
        assert!(notice.0.load(Ordering::Relaxed));

        // Spent: a second report is a no-op, and a fresh notice is untouched by it.
        notice.report("MD046", "style", "indented", "fenced", "reason");
        assert!(!FlavorOverrideNotice::new().0.load(Ordering::Relaxed));
    }

    /// The reported lines are user-facing text this refactor must not have changed.
    #[test]
    fn test_flavor_override_notice_message_text() {
        assert_eq!(
            FlavorOverrideNotice::message(
                "MD046",
                "style",
                "indented",
                "fenced",
                "a Gherkin Doc String is only ever a backtick fence"
            ),
            format!(
                "{} MD046: Markdown with Gherkin flavor requires style=\"fenced\" \
                 (a Gherkin Doc String is only ever a backtick fence). \
                 Overriding style=\"indented\" to style=\"fenced\".",
                crate::utils::warning_label("config warning")
            )
        );
        assert_eq!(
            FlavorOverrideNotice::message(
                "MD048",
                "style",
                "tilde",
                "backtick",
                "a Gherkin Doc String is only ever a backtick fence"
            ),
            format!(
                "{} MD048: Markdown with Gherkin flavor requires style=\"backtick\" \
                 (a Gherkin Doc String is only ever a backtick fence). \
                 Overriding style=\"tilde\" to style=\"backtick\".",
                crate::utils::warning_label("config warning")
            )
        );
        assert_eq!(
            FlavorOverrideNotice::message(
                "MD055",
                "style",
                "no_leading_or_trailing",
                "leading_and_trailing",
                "a Gherkin table row is an indent followed directly by a pipe"
            ),
            format!(
                "{} MD055: Markdown with Gherkin flavor requires \
                 style=\"leading_and_trailing\" \
                 (a Gherkin table row is an indent followed directly by a pipe). \
                 Overriding style=\"no_leading_or_trailing\" to style=\"leading_and_trailing\".",
                crate::utils::warning_label("config warning")
            )
        );
    }

    // ========== End-to-end integration tests ==========
    // These tests verify the full flow: JSON config -> RuleConfig -> Config -> actual linting

    #[test]
    fn test_end_to_end_md013_line_length_config() {
        // Test that MD013 line-length config actually affects linting behavior
        let content = "# Test\n\nThis is a line that is exactly 50 characters long.\n";

        // Create config with line-length = 40 (should trigger warning)
        let mut config = crate::config::Config::default();
        let json = serde_json::json!({
            "line-length": 40
        });
        if let Some(rule_config) = json_to_rule_config(&json) {
            config.rules.insert("MD013".to_string(), rule_config);
        }

        // Only enable MD013 for this test
        config.global.enable = vec!["MD013".to_string()];

        let rules = crate::rules::all_rules(&config);
        let filtered = crate::rules::filter_rules(&rules, &config.global);

        let result = crate::lint(
            content,
            &filtered,
            false,
            crate::config::MarkdownFlavor::Standard,
            None,
            Some(&config),
        );

        let warnings = result.expect("Linting should succeed");

        // Should have MD013 warning because line exceeds 40 chars
        let has_md013 = warnings.iter().any(|w| w.rule_name.as_deref() == Some("MD013"));
        assert!(has_md013, "Should have MD013 warning with line-length=40");
    }

    #[test]
    fn test_end_to_end_md013_line_length_no_warning() {
        // Same content but with higher line-length limit - no warning
        let content = "# Test\n\nThis is a line that is exactly 50 characters long.\n";

        // Create config with line-length = 100 (should NOT trigger warning)
        let mut config = crate::config::Config::default();
        let json = serde_json::json!({
            "line-length": 100
        });
        if let Some(rule_config) = json_to_rule_config(&json) {
            config.rules.insert("MD013".to_string(), rule_config);
        }

        // Only enable MD013 for this test
        config.global.enable = vec!["MD013".to_string()];

        let rules = crate::rules::all_rules(&config);
        let filtered = crate::rules::filter_rules(&rules, &config.global);

        let result = crate::lint(
            content,
            &filtered,
            false,
            crate::config::MarkdownFlavor::Standard,
            None,
            Some(&config),
        );

        let warnings = result.expect("Linting should succeed");

        // Should NOT have MD013 warning because line is under 100 chars
        let has_md013 = warnings.iter().any(|w| w.rule_name.as_deref() == Some("MD013"));
        assert!(!has_md013, "Should NOT have MD013 warning with line-length=100");
    }

    #[test]
    fn test_end_to_end_md044_proper_names() {
        // Test that MD044 proper names config actually affects linting
        let content = "# Test\n\nWe use javascript and typescript.\n";

        // Create config with proper names
        let mut config = crate::config::Config::default();
        let json = serde_json::json!({
            "names": ["JavaScript", "TypeScript"],
            "code-blocks": false
        });
        if let Some(rule_config) = json_to_rule_config(&json) {
            config.rules.insert("MD044".to_string(), rule_config);
        }

        // Only enable MD044 for this test
        config.global.enable = vec!["MD044".to_string()];

        let rules = crate::rules::all_rules(&config);
        let filtered = crate::rules::filter_rules(&rules, &config.global);

        let result = crate::lint(
            content,
            &filtered,
            false,
            crate::config::MarkdownFlavor::Standard,
            None,
            Some(&config),
        );

        let warnings = result.expect("Linting should succeed");

        // Should have MD044 warnings for improper casing
        let md044_warnings: Vec<_> = warnings
            .iter()
            .filter(|w| w.rule_name.as_deref() == Some("MD044"))
            .collect();

        assert!(
            md044_warnings.len() >= 2,
            "Should have MD044 warnings for 'javascript' and 'typescript', got {}",
            md044_warnings.len()
        );
    }

    #[test]
    fn test_end_to_end_severity_config() {
        // Test that severity config is respected
        let content = "test\n"; // Missing heading, triggers MD041

        let mut config = crate::config::Config::default();
        let json = serde_json::json!({
            "severity": "info"
        });
        if let Some(rule_config) = json_to_rule_config(&json) {
            config.rules.insert("MD041".to_string(), rule_config);
        }

        // Only enable MD041 for this test
        config.global.enable = vec!["MD041".to_string()];

        let rules = crate::rules::all_rules(&config);
        let filtered = crate::rules::filter_rules(&rules, &config.global);

        let result = crate::lint(
            content,
            &filtered,
            false,
            crate::config::MarkdownFlavor::Standard,
            None,
            Some(&config),
        );

        let warnings = result.expect("Linting should succeed");

        // Find MD041 warning and verify severity
        let md041 = warnings.iter().find(|w| w.rule_name.as_deref() == Some("MD041"));
        assert!(md041.is_some(), "Should have MD041 warning");
        assert_eq!(
            md041.unwrap().severity,
            crate::rule::Severity::Info,
            "MD041 should have Info severity from config"
        );
    }
}
