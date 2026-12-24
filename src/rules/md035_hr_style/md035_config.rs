use crate::rule_config_serde::RuleConfig;
use crate::utils::thematic_break::is_thematic_break;
use serde::{Deserialize, Serialize};

const CONSISTENT: &str = "consistent";

/// Configuration for MD035 (Horizontal rule style)
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct MD035Config {
    /// The divider to use throughout, written as it appears in the document, or
    /// `consistent` (default) for the one the document already uses most.
    #[serde(default = "default_style", deserialize_with = "deserialize_style")]
    #[schemars(schema_with = "style_schema")]
    pub style: String,
}

/// "consistent" adopts whichever style the document already uses most, which is what
/// an unconfigured MD035 has always enforced. A concrete style here would silently
/// turn the rule into "every document must use this marker".
fn default_style() -> String {
    CONSISTENT.to_string()
}

/// The fix writes the style into the document, so only text that is a divider there
/// may pass. An empty style means `consistent`.
fn deserialize_style<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let style = String::deserialize(deserializer)?;
    let trimmed = style.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case(CONSISTENT) {
        Ok(default_style())
    } else if is_thematic_break(trimmed) {
        Ok(trimmed.to_string())
    } else {
        Err(serde::de::Error::custom(format!(
            "Invalid horizontal rule style: {style}. Valid options: consistent, or a divider such as ---, ***, ___, - - -, * * *, _ _ _"
        )))
    }
}

/// The dividers people use are listed for completion. The pattern beside them covers
/// everything else `deserialize_style` accepts, such as a longer divider.
fn style_schema(_generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({
        "type": "string",
        "anyOf": [
            { "enum": ["consistent", "---", "***", "___", "- - -", "* * *", "_ _ _"] },
            { "pattern": "^\\s*(?:[Cc][Oo][Nn][Ss][Ii][Ss][Tt][Ee][Nn][Tt]|-{3,}|\\*{3,}|_{3,}|-(?:[ \\t]+-){2,}|\\*(?:[ \\t]+\\*){2,}|_(?:[ \\t]+_){2,})?\\s*$" }
        ]
    })
}

impl Default for MD035Config {
    fn default() -> Self {
        Self { style: default_style() }
    }
}

impl RuleConfig for MD035Config {
    const RULE_NAME: &'static str = "MD035";
}

#[cfg(test)]
mod tests {
    use super::*;

    fn load(style: &str) -> Result<String, toml::de::Error> {
        let section = toml::Value::Table([("style".to_string(), style.into())].into_iter().collect());
        section.try_into::<MD035Config>().map(|config| config.style)
    }

    #[test]
    fn style_holds_consistent_or_a_divider() {
        for (style, loaded) in [
            ("consistent", "consistent"),
            ("Consistent", "consistent"),
            ("", "consistent"),
            ("---", "---"),
            ("* * *", "* * *"),
            ("*****", "*****"),
            ("- - - -", "- - - -"),
            ("_\t_\t_", "_\t_\t_"),
            (" *** ", "***"),
        ] {
            assert_eq!(load(style).unwrap(), loaded, "{style:?}");
        }
    }

    #[test]
    fn schema_accepts_exactly_the_styles_that_load() {
        let schema = crate::config::schema_gen::config_schema_json();
        let style = &schema["$defs"]["MD035"]["properties"]["style"];
        assert!(
            style["anyOf"][0]["enum"].as_array().is_some_and(|list| list.len() == 7),
            "{style}"
        );
        let validator = jsonschema::validator_for(style).unwrap();

        let mut rejected = 0;
        for candidate in [
            "consistent",
            "CONSISTENT",
            " consistent ",
            "",
            " ",
            "---",
            "***",
            "___",
            "- - -",
            "* * *",
            "_ _ _",
            "*****",
            "- - - -",
            "-  -  -",
            "-\t-\t-",
            " --- ",
            "--",
            "- -",
            "-*-",
            "-- --",
            "---- ------",
            "--- -",
            "- - --",
            "===",
            "bogus",
            "dash",
            "--- text",
            "---\n---",
            "-\n-\n-",
        ] {
            let loads = load(candidate).is_ok();
            rejected += usize::from(!loads);
            assert_eq!(validator.is_valid(&candidate.into()), loads, "{candidate:?}");
        }
        assert!(rejected >= 8, "the list has to hold styles that do not load");
    }
}
