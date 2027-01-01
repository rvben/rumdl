use crate::rule_config_serde::RuleConfig;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, schemars::JsonSchema)]
pub struct MD044Config {
    /// Names with the capitalization they should always have, e.g.
    /// `["JavaScript", "GitHub", "Node.js"]`. Every other spelling of the same name
    /// in the document is reported.
    #[serde(default)]
    pub names: Vec<String>,

    /// Check fenced and indented code blocks too. Off by default, because code
    /// often contains identifiers that intentionally differ from the prose spelling.
    #[serde(default = "default_code_blocks", rename = "code-blocks", alias = "code_blocks")]
    pub code_blocks: bool,

    /// Check the text inside HTML elements.
    #[serde(default = "default_html_elements", rename = "html-elements", alias = "html_elements")]
    pub html_elements: bool,

    /// Check the text inside HTML comments.
    #[serde(default = "default_html_comments", rename = "html-comments", alias = "html_comments")]
    pub html_comments: bool,

    /// Require configured names to occupy a whole prose token. In addition to
    /// Unicode letters and numbers, internal runs of `-` and `_` join the
    /// surrounding identifier components unless parsed as Markdown emphasis.
    #[serde(default, rename = "whole-words", alias = "whole_words")]
    pub whole_words: bool,

    /// Also match joined spellings of names containing spaces, e.g. `VSCode`
    /// for `VS Code`, and fix them to the configured spelling. Off by default,
    /// because a lowercase joined spelling can also be a legitimate identifier.
    #[serde(default, rename = "joined-variants", alias = "joined_variants")]
    pub joined_variants: bool,

    /// Top-level frontmatter keys whose values are not checked. Matched
    /// case-insensitively. A parent key excludes its whole subtree.
    #[serde(default, rename = "ignore-frontmatter-fields", alias = "ignore_frontmatter_fields")]
    pub ignore_frontmatter_fields: Vec<String>,
}

impl Default for MD044Config {
    fn default() -> Self {
        Self {
            names: Vec::new(),
            code_blocks: default_code_blocks(),
            html_elements: default_html_elements(),
            html_comments: default_html_comments(),
            whole_words: false,
            joined_variants: false,
            ignore_frontmatter_fields: Vec::new(),
        }
    }
}

fn default_code_blocks() -> bool {
    false
}

fn default_html_elements() -> bool {
    true
}

fn default_html_comments() -> bool {
    true
}

impl RuleConfig for MD044Config {
    const RULE_NAME: &'static str = "MD044";
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_kebab_case_canonical_format() {
        let toml_str = r#"
            names = ["JavaScript", "TypeScript"]
            code-blocks = false
            html-comments = false
        "#;
        let config: MD044Config = toml::from_str(toml_str).unwrap();
        assert_eq!(config.names, vec!["JavaScript", "TypeScript"]);
        assert!(!config.code_blocks);
        assert!(!config.html_comments);
    }

    #[test]
    fn test_snake_case_backwards_compatibility() {
        let toml_str = r#"
            names = ["Python", "Rust"]
            code_blocks = false
            html_comments = false
        "#;
        let config: MD044Config = toml::from_str(toml_str).unwrap();
        assert_eq!(config.names, vec!["Python", "Rust"]);
        assert!(!config.code_blocks);
        assert!(!config.html_comments);
    }

    #[test]
    fn test_mixed_formats() {
        // Test that kebab-case and snake_case can be mixed
        let toml_str = r#"
            names = ["Node.js"]
            code-blocks = true
            html_comments = false
        "#;
        let config: MD044Config = toml::from_str(toml_str).unwrap();
        assert_eq!(config.names, vec!["Node.js"]);
        assert!(config.code_blocks);
        assert!(!config.html_comments);
    }

    #[test]
    fn test_default_values() {
        let config = MD044Config::default();
        assert!(config.names.is_empty());
        assert!(!config.code_blocks);
        assert!(config.html_elements);
        assert!(config.html_comments);
        assert!(!config.whole_words);
        assert!(!config.joined_variants);
    }

    #[test]
    fn test_ignore_frontmatter_fields_kebab_and_snake() {
        let kebab: MD044Config = toml::from_str(r#"ignore-frontmatter-fields = ["link"]"#).unwrap();
        assert_eq!(kebab.ignore_frontmatter_fields, ["link"]);

        let snake: MD044Config = toml::from_str(r#"ignore_frontmatter_fields = ["link"]"#).unwrap();
        assert_eq!(snake.ignore_frontmatter_fields, ["link"]);
    }

    #[test]
    fn test_ignore_frontmatter_fields_defaults_to_empty() {
        let omitted: MD044Config = toml::from_str("").unwrap();
        let empty: MD044Config = toml::from_str("ignore-frontmatter-fields = []").unwrap();
        assert_eq!(omitted, empty);
        assert_eq!(omitted, MD044Config::default());
        assert!(omitted.ignore_frontmatter_fields.is_empty());
    }

    #[test]
    fn test_whole_words_kebab_and_snake() {
        let kebab: MD044Config = toml::from_str("whole-words = true").unwrap();
        assert!(kebab.whole_words);

        let snake: MD044Config = toml::from_str("whole_words = true").unwrap();
        assert!(snake.whole_words);
    }

    #[test]
    fn test_joined_variants_kebab_and_snake() {
        let kebab: MD044Config = toml::from_str("joined-variants = true").unwrap();
        assert!(kebab.joined_variants);

        let snake: MD044Config = toml::from_str("joined_variants = true").unwrap();
        assert!(snake.joined_variants);

        let omitted: MD044Config = toml::from_str(r#"names = ["VS Code"]"#).unwrap();
        assert!(!omitted.joined_variants);
    }
}
