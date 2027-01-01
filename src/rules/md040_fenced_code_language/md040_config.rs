use crate::linguist_data::{get_aliases, is_valid_alias, resolve_canonical};
use crate::rule_config_serde::RuleConfig;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Style for language label normalization
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum LanguageStyle {
    /// No normalization, only check for missing language (default)
    #[default]
    Disabled,
    /// Normalize to most prevalent alias per canonical language
    Consistent,
}

/// Action to take for unknown language labels
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum UnknownLanguageAction {
    /// Silently ignore unknown languages (default)
    #[default]
    Ignore,
    /// Emit a warning for unknown languages
    Warn,
    /// Treat unknown languages as errors
    Error,
}

/// Configuration for MD040 (Fenced code language)
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct MD040Config {
    /// Language normalization style
    #[serde(default)]
    pub style: LanguageStyle,

    /// Override preferred label for specific languages
    /// Keys: Linguist canonical names (case-insensitive), Values: preferred alias
    #[serde(default, alias = "preferred_aliases")]
    pub preferred_aliases: HashMap<String, String>,

    /// Only allow these languages (empty = allow all)
    /// Uses Linguist canonical language names (case-insensitive)
    #[serde(default, alias = "allowed_languages")]
    pub allowed_languages: Vec<String>,

    /// Block these languages (ignored if allowed_languages is non-empty)
    /// Uses Linguist canonical language names (case-insensitive)
    #[serde(default, alias = "disallowed_languages")]
    pub disallowed_languages: Vec<String>,

    /// Action for unknown language labels not in Linguist
    #[serde(default, alias = "unknown_language_action")]
    pub unknown_language_action: UnknownLanguageAction,

    /// Languages Linguist does not know that this project uses anyway
    /// Matched against fence labels case-insensitively
    #[serde(default)]
    pub custom_languages: Vec<String>,
}

impl MD040Config {
    /// Whether `allowed-languages` and `disallowed-languages` permit `language`,
    /// a Linguist canonical name or a declared custom language. A non-empty
    /// allowlist decides alone; the denylist applies only without one.
    pub fn permits(&self, language: &str) -> bool {
        if self.allowed_languages.is_empty() {
            !self
                .disallowed_languages
                .iter()
                .any(|d| d.eq_ignore_ascii_case(language))
        } else {
            self.allowed_languages.iter().any(|a| a.eq_ignore_ascii_case(language))
        }
    }

    /// The spelling `custom-languages` declares for `label`, if it declares one.
    pub fn custom_language(&self, label: &str) -> Option<&str> {
        self.custom_languages
            .iter()
            .find(|declared| declared.eq_ignore_ascii_case(label))
            .map(String::as_str)
    }

    /// Why `preferred-aliases` cannot make `alias` stand for `language`, when it cannot.
    ///
    /// This is the single definition of a usable entry: it both phrases the
    /// configuration error and decides whether the entry is honored, so a label
    /// the user is told is invalid is never one that gets suggested or written.
    pub fn preferred_alias_problem(&self, language: &str, alias: &str) -> Option<String> {
        if let Some(canonical) = resolve_canonical(language) {
            // Labels are looked up by canonical name, so an alias-shaped key
            // could never be honored even when its value is a valid alias.
            if !canonical.eq_ignore_ascii_case(language) {
                return Some(format!(
                    "'{language}' is an alias of '{canonical}'; use the canonical language name as the preferred-aliases key."
                ));
            }
            if is_valid_alias(canonical, alias) {
                return None;
            }
            let examples = get_aliases(canonical).map_or_else(String::new, |valid_aliases| {
                let valid_str = valid_aliases
                    .iter()
                    .take(5)
                    .map(|s| format!("'{s}'"))
                    .collect::<Vec<_>>()
                    .join(", ");
                let suffix = if valid_aliases.len() > 5 { ", ..." } else { "" };
                format!(" Valid aliases include: {valid_str}{suffix}")
            });
            return Some(format!("Invalid alias '{alias}' for language '{canonical}'.{examples}"));
        }

        // A custom language has no alias list, so the only label that can stand
        // for it is another spelling of its own name.
        let Some(declared) = self.custom_language(language) else {
            return Some(format!(
                "Unknown language '{language}' in preferred-aliases. Use GitHub Linguist canonical names, or declare it in custom-languages."
            ));
        };
        if alias.eq_ignore_ascii_case(declared) {
            return None;
        }
        Some(format!(
            "Invalid alias '{alias}' for custom language '{declared}'. A custom language has no aliases, so only a spelling of '{declared}' can be preferred."
        ))
    }

    /// Keep the option name separate so queries can identify the rejected
    /// setting without repeating values from an inherited config file.
    pub(super) fn language_errors(&self) -> impl Iterator<Item = (&'static str, String)> + '_ {
        let custom = self.custom_languages.iter().filter_map(|declared| {
            // A fence label is the first whitespace-separated word of the info string.
            let message = if declared.trim().is_empty() {
                "Empty entry in custom-languages.".to_string()
            } else if declared.chars().any(char::is_whitespace) {
                format!("Custom language '{declared}' contains whitespace, so no fence label can match it.")
            } else {
                return None;
            };
            Some(("custom-languages", message))
        });
        // TOML keys are case-sensitive, but preferred labels are looked up
        // case-insensitively. Report a conflict once per folded language.
        let mut seen = HashMap::new();
        let conflicts = self.preferred_aliases.iter().filter_map(move |(language, alias)| {
            let folded = language.to_ascii_lowercase();
            let first = seen.entry(folded.clone()).or_insert(Some(alias));
            if first.is_some_and(|previous| previous != alias) {
                *first = None;
                return Some((
                    "preferred-aliases",
                    format!("Found conflicting preferred aliases for '{folded}'."),
                ));
            }
            None
        });
        let aliases = self.preferred_aliases.iter().filter_map(|(language, alias)| {
            self.preferred_alias_problem(language, alias)
                .map(|message| ("preferred-aliases", message))
        });
        custom.chain(aliases).chain(conflicts)
    }

    /// The label `preferred-aliases` sets for `language`, when it sets a usable one.
    pub fn preferred_label(&self, language: &str) -> Option<&str> {
        let mut matches = self
            .preferred_aliases
            .iter()
            .filter(|(configured, _)| configured.eq_ignore_ascii_case(language))
            .map(|(_, alias)| alias.as_str());
        let first = matches.next()?;
        // Never let HashMap iteration order decide which spelling gets written.
        if matches.any(|alias| alias != first) {
            return None;
        }
        self.preferred_alias_problem(language, first).is_none().then_some(first)
    }
}

impl RuleConfig for MD040Config {
    const RULE_NAME: &'static str = "MD040";

    fn for_query(config: &crate::config::Config, field: Option<&str>) -> Option<Self> {
        let parsed = crate::rule_config_serde::try_load_rule_config::<Self>(config)?;
        if let Some((name, _)) = parsed
            .language_errors()
            .find(|(name, _)| field.is_none_or(|key| key == *name))
        {
            eprintln!("Invalid entry in MD040.{name}.");
            return None;
        }
        Some(parsed)
    }
}
