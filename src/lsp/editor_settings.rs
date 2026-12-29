//! The settings that an editor sends.
//!
//! They come as `initializationOptions` when the server starts, and as
//! `workspace/didChangeConfiguration` after that. An editor can send the same object
//! in both, so both are read here.

use serde_json::Value;

use crate::config::resolve_rule_name_alias;
use crate::inline_config::normalize_rule_name;

use super::types::{LspRuleSettings, RumdlLspConfig};

/// What came of one message.
#[derive(Debug, Default, PartialEq)]
pub(super) struct Outcome {
    /// Whether the message named a setting that can be used.
    pub(super) applied: bool,
    /// What in the message cannot be used, as the client gets to read it.
    pub(super) problems: Vec<String>,
}

/// Put the settings that an editor sent into `config`.
///
/// They can stand in a `rumdl` section, next to those of other tools. Rule settings
/// can stand next to the server options as well as under `settings`. Every setting is
/// read by itself, so one that cannot be used leaves the others alone.
///
/// Presence decides what changes, not value, and `null` is a setting that is not set.
/// A server option that the message does not name keeps its value. The rule settings
/// are replaced as a whole by a message that names one that can be used: one that the
/// user removed is only recognized by its absence.
pub(super) fn apply(config: &mut RumdlLspConfig, sent: &Value) -> Outcome {
    let mut outcome = Outcome::default();
    let sent = match sent.get("rumdl").unwrap_or(sent) {
        Value::Object(sent) => sent,
        Value::Null => return outcome,
        other => {
            let problem = format!("Expected a table of editor settings, got {other}");
            outcome.problems.push(problem);
            return outcome;
        }
    };

    let mut rules = LspRuleSettings::default();
    let mut names_rule_settings = false;
    // First, so that what stands next to `settings` goes over what stands in it.
    match sent.get("settings") {
        None => {}
        Some(Value::Null) => names_rule_settings = true,
        Some(Value::Object(settings)) => {
            names_rule_settings = settings.is_empty();
            for (key, value) in settings {
                match set_rule_setting(&mut rules, key, value) {
                    Ok(()) => names_rule_settings = true,
                    Err(problem) => outcome.problems.push(problem),
                }
            }
        }
        Some(other) => {
            let problem = format!("Invalid 'settings' value: expected a table, got {other}");
            outcome.problems.push(problem);
        }
    }

    let defaults = serde_json::to_value(RumdlLspConfig::default()).unwrap_or_default();
    for (key, value) in sent.iter().filter(|(key, _)| *key != "settings") {
        if let Some(default) = defaults.get(key) {
            let value = if value.is_null() { default } else { value };
            match with_option(config, key, value) {
                Ok(changed) => {
                    *config = changed;
                    outcome.applied = true;
                }
                Err(error) => outcome.problems.push(format!("Invalid '{key}' value: {error}")),
            }
        } else if is_rule_setting(key) {
            match set_rule_setting(&mut rules, key, value) {
                Ok(()) => names_rule_settings = true,
                Err(problem) => outcome.problems.push(problem),
            }
        } else if !value.is_null() {
            outcome.problems.push(format!("Unknown configuration key: {key}"));
        }
    }

    if names_rule_settings {
        config.settings = Some(rules);
        outcome.applied = true;
    }
    outcome
}

/// `config` with one server option changed.
fn with_option(config: &RumdlLspConfig, key: &str, value: &Value) -> serde_json::Result<RumdlLspConfig> {
    let mut fields = serde_json::to_value(config)?;
    fields[key] = value.clone();
    serde_json::from_value(fields)
}

/// Whether a key that stands next to the server options is a rule setting. An ID that
/// does not exist counts, and is reported with the other names that are no rule.
fn is_rule_setting(key: &str) -> bool {
    // The lowercase letters begin the names of other tools as well.
    let lowercase_id = key
        .strip_prefix("md")
        .is_some_and(|number| number.starts_with(|c: char| c.is_ascii_digit()));
    matches!(key, "enable" | "disable" | "lineLength")
        || key.starts_with("MD")
        || lowercase_id
        || resolve_rule_name_alias(key).is_some()
}

/// Add one rule setting to `settings`, or say why its value cannot be used. What
/// `settings` has under another spelling of the same key stays unless `value` says
/// otherwise.
fn set_rule_setting(settings: &mut LspRuleSettings, key: &str, value: &Value) -> Result<(), String> {
    if value.is_null() {
        return Ok(());
    }
    let invalid = |expected: &str| format!("Invalid '{key}' value: expected {expected}, got {value}");
    match key {
        "enable" | "disable" => {
            let names: Vec<String> = serde_json::from_value(value.clone()).map_err(|_| invalid("array of strings"))?;
            let list = if key == "enable" {
                &mut settings.enable
            } else {
                &mut settings.disable
            };
            list.get_or_insert_default().extend(names);
        }
        // The last two are aliases of a rule as well, whose options are a table.
        "lineLength" | "line_length" | "line-length" if key == "lineLength" || !value.is_object() => {
            let line_length =
                serde_json::from_value(value.clone()).map_err(|_| invalid("non-negative whole number"))?;
            settings.line_length = Some(line_length);
        }
        _ => {
            // The names that stand for the same settings: the spellings of the ID of a rule,
            // or those of its aliases. The ID goes over an alias, wherever they stand.
            let identity = |key: &str| {
                let rule = normalize_rule_name(key);
                let is_id = rule.eq_ignore_ascii_case(key);
                (rule, is_id)
            };
            let same_key = settings.rules.keys().find(|known| identity(known) == identity(key));
            let key = same_key.map_or(key, String::as_str).to_string();
            match (settings.rules.get_mut(&key), value) {
                (Some(Value::Object(options)), Value::Object(more)) => {
                    for (option, value) in more.iter().filter(|(_, value)| !value.is_null()) {
                        // Of the spellings of one option, the last in the table counts.
                        options.shift_remove(option);
                        options.insert(option.clone(), value.clone());
                    }
                }
                _ => {
                    settings.rules.insert(key, value.clone());
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// The config as an editor would send it, without what has its default value.
    fn changed(config: &RumdlLspConfig) -> Value {
        let defaults = serde_json::to_value(RumdlLspConfig::default()).unwrap();
        let mut fields = serde_json::to_value(config).unwrap();
        let fields = fields.as_object_mut().unwrap();
        fields.retain(|key, value| *value != defaults[key]);
        if let Some(Value::Object(settings)) = fields.get_mut("settings") {
            settings.retain(|_, value| !value.is_null());
        }
        Value::Object(fields.clone())
    }

    /// The config that `sent` makes of the one that `current` made.
    fn after(current: &Value, sent: &Value) -> (Value, Outcome) {
        let mut config = RumdlLspConfig::default();
        assert_eq!(apply(&mut config, current).problems, [""; 0], "{current}");
        let outcome = apply(&mut config, sent);
        (changed(&config), outcome)
    }

    #[test]
    fn a_message_changes_what_it_names() {
        let current = json!({
            "enableSymbols": false,
            "configPath": "a.toml",
            "disableRules": ["MD001"],
            "settings": {"lineLength": 90, "disable": ["MD009"], "MD013": {"tables": false}},
        });
        // Each case: the message, and the fields that are different after it.
        let cases = [
            (json!({"enableSymbols": true}), json!({"enableSymbols": null})),
            (json!({"enableSymbols": null}), json!({"enableSymbols": null})),
            (
                json!({"enableAutoFix": true, "configPath": "b.toml"}),
                json!({"enableAutoFix": true, "configPath": "b.toml"}),
            ),
            (
                json!({"configPath": null, "disableRules": null}),
                json!({"configPath": null, "disableRules": null}),
            ),
            (json!({"disableRules": []}), json!({"disableRules": []})),
            // Rule settings, in either place, replace those before them.
            (
                json!({"MD013": {"code": false}}),
                json!({"settings": {"MD013": {"code": false}}}),
            ),
            (
                json!({"settings": {"MD013": {"code": false}}}),
                json!({"settings": {"MD013": {"code": false}}}),
            ),
            (
                json!({"enable": ["MD001"], "lineLength": 0}),
                json!({"settings": {"enable": ["MD001"], "lineLength": 0}}),
            ),
            (json!({"settings": {}}), json!({"settings": {}})),
            (json!({"settings": null}), json!({"settings": {}})),
            (json!({"disable": null}), json!({"settings": {}})),
            (json!({"MD013": null}), json!({"settings": {}})),
        ];
        for (sent, expected) in cases {
            let mut after_it = current.clone();
            for (key, value) in expected.as_object().unwrap() {
                after_it[key] = value.clone();
            }
            after_it.as_object_mut().unwrap().retain(|_, value| !value.is_null());
            for sent in [sent.clone(), json!({"rumdl": sent, "enableLinting": false})] {
                let (config, outcome) = after(&current, &sent);
                assert_eq!(config, after_it, "{sent}");
                assert!(outcome.applied, "{sent}");
                assert_eq!(outcome.problems, [""; 0], "{sent}");
            }
        }
    }

    /// Settings that stand in two places come together, and what stands next to
    /// `settings` counts where they contradict each other.
    #[test]
    fn rule_settings_in_two_places_come_together() {
        let cases = [
            (
                json!({"disable": ["MD001"], "settings": {"disable": ["MD009"]}}),
                json!({"disable": ["MD009", "MD001"]}),
            ),
            (
                json!({"enable": ["MD001"], "settings": {"disable": ["MD009"]}}),
                json!({"enable": ["MD001"], "disable": ["MD009"]}),
            ),
            (
                json!({"lineLength": 90, "settings": {"lineLength": 100}}),
                json!({"lineLength": 90}),
            ),
            (
                json!({"lineLength": null, "settings": {"lineLength": 100}}),
                json!({"lineLength": 100}),
            ),
            (
                json!({"MD013": {"code": false, "tables": false}, "settings": {"MD013": {"code": true, "headings": false}}}),
                json!({"MD013": {"code": false, "tables": false, "headings": false}}),
            ),
            (
                json!({"MD013": {"code": null, "tables": null}, "settings": {"MD013": {"code": true}}}),
                json!({"MD013": {"code": true}}),
            ),
            (
                json!({"MD013": null, "settings": {"MD013": {"code": true}}}),
                json!({"MD013": {"code": true}}),
            ),
            (
                json!({"MD013": {"code": false}, "settings": {"md013": {"code": true, "tables": false}}}),
                json!({"md013": {"code": false, "tables": false}}),
            ),
            (
                json!({"no_bare_urls": {"b": 1}, "settings": {"No-Bare-URLs": {"a": 2, "b": 2}}}),
                json!({"No-Bare-URLs": {"a": 2, "b": 1}}),
            ),
            // Two names of one rule.
            (
                json!({"single-h1": {"level": 2}, "settings": {"single-title": {"level": 1, "a": 1}}}),
                json!({"single-title": {"level": 2, "a": 1}}),
            ),
            // What is under the ID of a rule counts before what is under a name of it.
            (
                json!({"single-h1": {"level": 2}, "settings": {"MD025": {"level": 1}}}),
                json!({"MD025": {"level": 1}, "single-h1": {"level": 2}}),
            ),
            // The two other ways to write `lineLength` name a rule if they have options.
            (json!({"line-length": 90}), json!({"lineLength": 90})),
            (json!({"line_length": 90}), json!({"lineLength": 90})),
            (json!({"settings": {"line-length": 90}}), json!({"lineLength": 90})),
            (
                json!({"line-length": {"code": false}}),
                json!({"line-length": {"code": false}}),
            ),
            (
                json!({"ul-style": {"style": "dash"}, "md077": {}, "MDASDFQWER": 1}),
                json!({"ul-style": {"style": "dash"}, "md077": {}, "MDASDFQWER": 1}),
            ),
            // Every key in `settings` is a rule setting, so an unknown one is a rule.
            (
                json!({"settings": {"asdfqwer": 1, "asdfqwer-2": null}}),
                json!({"asdfqwer": 1}),
            ),
        ];
        for (sent, expected) in cases {
            let expected = (
                json!({ "settings": expected }),
                Outcome {
                    applied: true,
                    problems: vec![],
                },
            );
            assert_eq!(after(&json!({}), &sent), expected, "{sent}");
        }
    }

    #[test]
    fn a_message_without_a_usable_setting_changes_nothing() {
        let current = json!({"enableSymbols": false, "settings": {"disable": ["MD009"]}});
        let cases = [
            (json!(null), vec![]),
            (json!({}), vec![]),
            (json!({"rumdl": null}), vec![]),
            (json!({"asdfqwer": null}), vec![]),
            (json!([]), vec!["Expected a table of editor settings, got []"]),
            (
                json!({"rumdl": true}),
                vec!["Expected a table of editor settings, got true"],
            ),
            (
                json!({"asdfqwer": {"MD013": {}}}),
                vec!["Unknown configuration key: asdfqwer"],
            ),
            (
                json!({"mdx": {"lineLength": 1}}),
                vec!["Unknown configuration key: mdx"],
            ),
            (
                json!({"enableSymbols": 1}),
                vec!["Invalid 'enableSymbols' value: invalid type: integer `1`, expected a boolean"],
            ),
            (
                json!({"settings": []}),
                vec!["Invalid 'settings' value: expected a table, got []"],
            ),
            (
                json!({"settings": {"lineLength": "wide"}}),
                vec!["Invalid 'lineLength' value: expected non-negative whole number, got \"wide\""],
            ),
            (
                json!({"enable": "all", "disable": [1], "lineLength": {"MD013": 1}}),
                vec![
                    "Invalid 'enable' value: expected array of strings, got \"all\"",
                    "Invalid 'disable' value: expected array of strings, got [1]",
                    "Invalid 'lineLength' value: expected non-negative whole number, got {\"MD013\":1}",
                ],
            ),
        ];
        for (sent, problems) in cases {
            let (config, outcome) = after(&current, &sent);
            assert_eq!(config, current, "{sent}");
            assert!(!outcome.applied, "{sent}");
            assert_eq!(outcome.problems, problems, "{sent}");
        }
    }

    #[test]
    fn a_value_that_cannot_be_used_leaves_the_others_alone() {
        let current = json!({"configPath": "a.toml", "settings": {"disable": ["MD009"]}});
        let sent = json!({
            "configPath": 1,
            "enableRules": ["MD001"],
            "settings": {"lineLength": "wide", "MD013": {"code": false}},
            "disable": "MD010",
            "asdfqwer": 1,
            "enableSymbols": false,
        });
        let (config, outcome) = after(&current, &sent);
        let expected = json!({
            "configPath": "a.toml",
            "enableRules": ["MD001"],
            "settings": {"MD013": {"code": false}},
            "enableSymbols": false,
        });
        assert_eq!(config, expected);
        assert!(outcome.applied);
        let problems = [
            "Invalid 'lineLength' value: expected non-negative whole number, got \"wide\"",
            "Invalid 'configPath' value: invalid type: integer `1`, expected a string",
            "Invalid 'disable' value: expected array of strings, got \"MD010\"",
            "Unknown configuration key: asdfqwer",
        ];
        assert_eq!(outcome.problems, problems);
    }
}
