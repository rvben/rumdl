use crate::rule_config_serde::RuleConfig;
use serde::{Deserialize, Serialize};

/// How to handle absolute links (paths starting with /)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AbsoluteLinksOption {
    /// Ignore absolute links (don't validate them) - this is the default
    #[default]
    Ignore,
    /// Warn about absolute links (they can't be validated as local paths)
    Warn,
    /// Resolve absolute links relative to MkDocs docs_dir and validate
    #[serde(alias = "relative-to-docs")]
    RelativeToDocs,
    /// Resolve absolute links relative to one or more explicit root directories.
    /// First match wins; reports broken only when all roots miss.
    #[serde(alias = "relative-to-roots")]
    RelativeToRoots,
}

/// Configuration for MD057 (relative link validation)
///
/// This rule validates that relative links point to existing files.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default, schemars::JsonSchema)]
#[serde(default, rename_all = "kebab-case")]
pub struct MD057Config {
    /// How to handle absolute links (paths starting with /)
    /// - "ignore" (default): Skip validation for absolute links
    /// - "warn": Report a warning for absolute links
    /// - "relative-to-docs" or "relative_to_docs": Resolve relative to MkDocs docs_dir and validate
    /// - "relative-to-roots" or "relative_to_roots": Resolve relative to one or more configured root directories
    #[serde(alias = "absolute_links")]
    pub absolute_links: AbsoluteLinksOption,

    /// Warn when relative links contain unnecessary path traversal.
    /// When enabled, `../sub_dir/file.md` from within `sub_dir/` warns
    /// and suggests the shorter equivalent `file.md`.
    #[serde(alias = "compact_paths")]
    pub compact_paths: bool,

    /// Warn when a relative link points at the file it is written in.
    ///
    /// Following such a link reloads the page the reader is already on. When
    /// the link carries a fragment, `file.md#section` from within `file.md`
    /// warns and suggests `#section`, which reaches the same heading without
    /// the reload. A link to the whole file has no equivalent shorter form, so
    /// it is reported without a fix.
    #[serde(alias = "self_referential_links")]
    pub self_referential_links: bool,

    /// Additional directories to search when a relative link is not found
    /// relative to the file's directory.
    ///
    /// Paths are resolved relative to the project root (where `.rumdl.toml` or
    /// `pyproject.toml` is found), or relative to the current working directory.
    ///
    /// For Obsidian users: the attachment folder is auto-detected from
    /// `.obsidian/app.json` when `flavor = "obsidian"` is set, so this option
    /// is typically not needed. Use it for custom setups or non-Obsidian tools.
    ///
    /// Example:
    /// ```toml
    /// [MD057]
    /// search-paths = ["assets", "images", "attachments"]
    /// ```
    #[serde(alias = "search_paths")]
    pub search_paths: Vec<String>,

    /// Root directories used when `absolute-links = "relative_to_roots"`.
    ///
    /// Absolute links are resolved against each configured root in order, then
    /// against the project root as an implicit fallback. The first root under
    /// which the target file exists passes the check. A warning is emitted only
    /// when no resolution finds the file.
    ///
    /// The implicit project-root fallback supports both link styles in the same
    /// project without extra configuration: `/foo.md` (relative to a configured
    /// root) and `/content/en/foo.md` (literal path from the project root).
    ///
    /// Paths are resolved relative to the project root when not absolute.
    /// Trailing slashes are normalized automatically.
    ///
    /// When `roots` is empty, absolute links are validated against the project
    /// root only — useful for single-root projects where every absolute link
    /// resolves directly from the project root.
    ///
    /// Example:
    /// ```toml
    /// [MD057]
    /// absolute-links = "relative_to_roots"
    /// roots = ["content/en", "content/zh-cn"]
    /// ```
    pub roots: Vec<String>,

    /// Also check path-shaped values in the document's frontmatter.
    ///
    /// Off by default, because frontmatter has no syntax marking a value as a
    /// link: a path-shaped value is only a guess at one. Static-site generators
    /// also resolve frontmatter paths from the site root rather than the
    /// document's own directory, so checking them like body links reports
    /// working paths as broken.
    ///
    /// Enable it for projects whose frontmatter paths really are relative to
    /// the document, and use `ignore-frontmatter-fields` for the keys that are
    /// not.
    ///
    /// Example:
    /// ```toml
    /// [MD057]
    /// check-frontmatter = true
    /// ignore-frontmatter-fields = ["image", "cover"]
    /// ```
    #[serde(alias = "check_frontmatter")]
    pub check_frontmatter: bool,

    /// Also check inline links written inside HTML comments.
    ///
    /// Off by default: a comment is not rendered, so a link in one is not a
    /// link the reader can follow. Enable it for projects that keep links in
    /// comments to bring back later or to hand to another tool, and want them
    /// kept valid. Only inline links are read (`[text](path)`); images,
    /// autolinks, reference links and linter directive comments are not.
    /// Nothing inside a comment is ever rewritten.
    ///
    /// Example:
    /// ```toml
    /// [MD057]
    /// html-comments = true
    /// ```
    #[serde(alias = "html_comments")]
    pub html_comments: bool,

    /// Top-level frontmatter keys whose values are not checked. Matched
    /// case-insensitively. A parent key excludes its whole subtree. Applies
    /// only when `check-frontmatter` is enabled.
    #[serde(alias = "ignore_frontmatter_fields")]
    pub ignore_frontmatter_fields: Vec<String>,

    /// Regular expressions for link destinations that are not validated.
    ///
    /// A destination matching any pattern is skipped: it is never reported as
    /// missing, and `compact-paths` and `self-referential-links` do not read
    /// it. Use it for destinations a site generator or extension resolves
    /// itself, such as `$site:posts/index.html` or `$ref:second-post.md`.
    ///
    /// A pattern is matched anywhere in the destination (anchor it with `^`
    /// and `$`), against the destination as written: after Markdown escapes
    /// are resolved, but before percent-decoding, and with any `?query` and
    /// `#fragment` still attached. It applies to inline links, images,
    /// reference definitions, and to HTML-comment links and frontmatter
    /// values when those are checked. A pattern that is not a valid regular
    /// expression is reported and ignored, so it never hides a link.
    ///
    /// Example:
    /// ```toml
    /// [MD057]
    /// ignore-patterns = ['^\$(site|ref):']
    /// ```
    pub ignore_patterns: Vec<String>,
}

impl RuleConfig for MD057Config {
    const RULE_NAME: &'static str = "MD057";

    fn patterns(&self) -> Vec<(&'static str, &str)> {
        self.ignore_patterns
            .iter()
            .map(|pattern| ("ignore-patterns", pattern.as_str()))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn html_comments_is_off_by_default_and_reads_both_spellings() {
        assert!(!MD057Config::default().html_comments);
        let kebab: MD057Config = toml::from_str("html-comments = true").unwrap();
        let snake: MD057Config = toml::from_str("html_comments = true").unwrap();
        assert!(kebab.html_comments && snake.html_comments);
        let unrelated: MD057Config = toml::from_str("check-frontmatter = true").unwrap();
        assert!(!unrelated.html_comments);
    }

    #[test]
    fn check_frontmatter_and_ignore_frontmatter_fields_read_both_spellings() {
        assert!(!MD057Config::default().check_frontmatter);
        assert!(MD057Config::default().ignore_frontmatter_fields.is_empty());
        let kebab: MD057Config = toml::from_str("check-frontmatter = true").unwrap();
        let snake: MD057Config = toml::from_str("check_frontmatter = true").unwrap();
        assert!(kebab.check_frontmatter && snake.check_frontmatter);
        let kebab_fields: MD057Config = toml::from_str("ignore-frontmatter-fields = [\"cover\"]").unwrap();
        let snake_fields: MD057Config = toml::from_str("ignore_frontmatter_fields = [\"cover\"]").unwrap();
        assert_eq!(kebab_fields.ignore_frontmatter_fields, vec!["cover"]);
        assert_eq!(snake_fields.ignore_frontmatter_fields, vec!["cover"]);
    }
}
