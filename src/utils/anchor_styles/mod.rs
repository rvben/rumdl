//! Anchor generation styles for different Markdown platforms
//!
//! This module provides different anchor generation implementations that match
//! the behavior of various Markdown platforms:
//!
//! - **GitHub**: GitHub.com's official anchor generation algorithm
//! - **Forgejo**: Forgejo's `CleanValue` anchor generation
//! - **KramdownGfm**: Kramdown with GFM input (used by Jekyll/GitHub Pages)
//! - **Kramdown**: Pure kramdown without GFM extensions
//!
//! Each style is implemented in a separate module with comprehensive tests
//! verified against the official tools/platforms.
//!
//! Common utilities are shared via the `common` module to avoid duplication.

pub mod common;
pub mod forgejo;
pub mod github;
pub mod kramdown;
pub mod kramdown_gfm; // Renamed from jekyll for clarity
pub mod python_markdown;

use serde::{Deserialize, Serialize};

/// Anchor generation style for heading fragments
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
#[derive(Default)]
pub enum AnchorStyle {
    /// GitHub/GFM style (default): preserves underscores, removes punctuation
    #[default]
    #[serde(rename = "github")]
    GitHub,
    /// Forgejo style: Unicode letters and numbers, folded separators, keeps underscores
    #[serde(rename = "forgejo")]
    Forgejo,
    /// Kramdown with GFM input: matches Jekyll/GitHub Pages behavior
    /// Accepts "kramdown-gfm", "kramdown_gfm", and "jekyll" (for backward compatibility)
    #[serde(rename = "kramdown-gfm", alias = "kramdown_gfm", alias = "jekyll")]
    KramdownGfm,
    /// Pure kramdown style: removes underscores and punctuation
    #[serde(rename = "kramdown")]
    Kramdown,
    /// Python-Markdown style: used by MkDocs (NFKD → ASCII, collapse separators)
    #[serde(rename = "python-markdown", alias = "python_markdown", alias = "mkdocs")]
    PythonMarkdown,
}

impl AnchorStyle {
    /// The anchor generation a flavor's renderer performs natively.
    ///
    /// Used when the user has not pinned `anchor-style`, so a document is
    /// checked against the anchors its own platform emits. `per-file-flavor`
    /// makes this a per-document answer, so resolve it from the flavor the file
    /// is parsed with rather than from the global one.
    pub fn for_flavor(flavor: crate::config::MarkdownFlavor) -> Self {
        match flavor {
            crate::config::MarkdownFlavor::MkDocs => AnchorStyle::PythonMarkdown,
            crate::config::MarkdownFlavor::Kramdown => AnchorStyle::KramdownGfm,
            _ => AnchorStyle::GitHub,
        }
    }

    /// Forgejo reads the heading source, including inline HTML anchors.
    /// Python-Markdown reads `[text][id]` as a link only if the document defines `id`.
    pub(crate) fn heading_fragment(
        self,
        parsed: &crate::lint_context::ParsedHeading<'_>,
        ctx: &crate::lint_context::LintContext<'_>,
    ) -> String {
        let heading = parsed.heading;
        if self == Self::PythonMarkdown {
            return python_markdown::heading_to_fragment_with_references(&heading.slug_text, |id| {
                ctx.reference_definition(id).is_some()
            });
        }
        self.generate_fragment(match self {
            // Goldmark passes the last content line of a Setext heading to its ID generator.
            Self::Forgejo if heading.text_lines > 1 => parsed.line_info.content(ctx.content),
            Self::Forgejo => &heading.raw_text,
            _ => &heading.slug_text,
        })
    }

    /// Generate an anchor fragment using the specified style
    pub fn generate_fragment(&self, heading: &str) -> String {
        match self {
            AnchorStyle::GitHub => github::heading_to_fragment(heading),
            AnchorStyle::Forgejo => forgejo::heading_to_fragment(heading),
            AnchorStyle::KramdownGfm => kramdown_gfm::heading_to_fragment(heading),
            AnchorStyle::Kramdown => kramdown::heading_to_fragment(heading),
            AnchorStyle::PythonMarkdown => python_markdown::heading_to_fragment(heading),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_the_whitespace_an_anchor_element_leaves_is_slugged_per_style() {
        // GitHub and kramdown-GFM turn every space into a hyphen.
        // Python-Markdown and Forgejo trim and collapse separators.
        // Forgejo also includes words from HTML comments in the ID.
        let cases = [
            ("Alpha ", "alpha-", "alpha-", "alpha", "alpha"),
            (" Beta", "-beta", "-beta", "beta", "beta"),
            ("Foo  Bar", "foo--bar", "foo--bar", "foo-bar", "foo-bar"),
            ("Foo Bar", "foo-bar", "foo-bar", "foo-bar", "foo-bar"),
            ("Gamma <!-- note -->", "gamma-", "gamma-", "gamma", "gamma-note"),
            ("<!-- hidden --> Title", "-title", "-title", "title", "hidden-title"),
        ];
        for (slug_text, github, kramdown_gfm, python_markdown, forgejo) in cases {
            assert_eq!(
                AnchorStyle::GitHub.generate_fragment(slug_text),
                github,
                "github {slug_text:?}"
            );
            assert_eq!(
                AnchorStyle::KramdownGfm.generate_fragment(slug_text),
                kramdown_gfm,
                "kramdown-gfm {slug_text:?}"
            );
            assert_eq!(
                AnchorStyle::PythonMarkdown.generate_fragment(slug_text),
                python_markdown,
                "python-markdown {slug_text:?}"
            );
            assert_eq!(
                AnchorStyle::Forgejo.generate_fragment(slug_text),
                forgejo,
                "forgejo {slug_text:?}"
            );
        }
    }

    #[test]
    fn test_anchor_style_serde() {
        // Test serialization (uses primary names)
        assert_eq!(serde_json::to_string(&AnchorStyle::GitHub).unwrap(), "\"github\"");
        assert_eq!(serde_json::to_string(&AnchorStyle::Forgejo).unwrap(), "\"forgejo\"");
        assert_eq!(
            serde_json::to_string(&AnchorStyle::KramdownGfm).unwrap(),
            "\"kramdown-gfm\""
        );
        assert_eq!(serde_json::to_string(&AnchorStyle::Kramdown).unwrap(), "\"kramdown\"");
        assert_eq!(
            serde_json::to_string(&AnchorStyle::PythonMarkdown).unwrap(),
            "\"python-markdown\""
        );

        // Test deserialization with primary names (kebab-case)
        assert_eq!(
            serde_json::from_str::<AnchorStyle>("\"github\"").unwrap(),
            AnchorStyle::GitHub
        );
        assert_eq!(
            serde_json::from_str::<AnchorStyle>("\"forgejo\"").unwrap(),
            AnchorStyle::Forgejo
        );
        assert_eq!(
            serde_json::from_str::<AnchorStyle>("\"kramdown-gfm\"").unwrap(),
            AnchorStyle::KramdownGfm
        );
        assert_eq!(
            serde_json::from_str::<AnchorStyle>("\"kramdown\"").unwrap(),
            AnchorStyle::Kramdown
        );
        assert_eq!(
            serde_json::from_str::<AnchorStyle>("\"python-markdown\"").unwrap(),
            AnchorStyle::PythonMarkdown
        );

        // Test snake_case alias
        assert_eq!(
            serde_json::from_str::<AnchorStyle>("\"kramdown_gfm\"").unwrap(),
            AnchorStyle::KramdownGfm
        );
        assert_eq!(
            serde_json::from_str::<AnchorStyle>("\"python_markdown\"").unwrap(),
            AnchorStyle::PythonMarkdown
        );

        // Test backward compatibility aliases
        assert_eq!(
            serde_json::from_str::<AnchorStyle>("\"jekyll\"").unwrap(),
            AnchorStyle::KramdownGfm
        );
        assert_eq!(
            serde_json::from_str::<AnchorStyle>("\"mkdocs\"").unwrap(),
            AnchorStyle::PythonMarkdown
        );
    }

    #[test]
    fn test_forgejo_issue_1109_examples() {
        for (heading, expected) in [
            ("1.2 Foo bar", "1-2-foo-bar"),
            ("CI/CD Migration", "ci-cd-migration"),
            ("The End - yay", "the-end-yay"),
        ] {
            assert_eq!(AnchorStyle::Forgejo.generate_fragment(heading), expected, "{heading:?}");
        }
    }

    #[test]
    fn test_anchor_style_differences() {
        let test_cases = [
            "cbrown --> sbrown: --unsafe-paths",
            "Update login_type",
            "Test---with---multiple---hyphens",
            "API::Response > Error--Handling",
        ];

        for case in test_cases {
            let github = AnchorStyle::GitHub.generate_fragment(case);
            let forgejo = AnchorStyle::Forgejo.generate_fragment(case);
            let kramdown_gfm = AnchorStyle::KramdownGfm.generate_fragment(case);
            let kramdown = AnchorStyle::Kramdown.generate_fragment(case);
            let python_md = AnchorStyle::PythonMarkdown.generate_fragment(case);

            // Each style should produce a valid non-empty result
            assert!(!github.is_empty(), "GitHub style failed for: {case}");
            assert!(!forgejo.is_empty(), "Forgejo style failed for: {case}");
            assert!(!kramdown_gfm.is_empty(), "KramdownGfm style failed for: {case}");
            assert!(!kramdown.is_empty(), "Kramdown style failed for: {case}");
            assert!(!python_md.is_empty(), "PythonMarkdown style failed for: {case}");
        }
    }
}
