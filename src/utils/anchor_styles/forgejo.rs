//! Forgejo uses the Markdown source of each heading for its ID. Its
//! `CleanValue` keeps Unicode letters, numbers and underscores, folding
//! runs of other characters into a single separator.

use std::collections::HashMap;
use std::sync::LazyLock;

use regex::Regex;

use super::common::{MAX_INPUT_LENGTH, truncate_at_char_boundary};

// Go's `unicode.IsLetter` is General Category L and `unicode.IsNumber` is N.
// The regex crate's Unicode classes are those categories exactly; unlike them,
// `char::is_alphabetic()` also includes `Other_Alphabetic` marks, which Go
// turns into a separator instead.
static SEPARATOR_RUN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[^\p{L}\p{N}_]+").unwrap());

/// Generate a Forgejo style anchor fragment from heading text.
///
/// # Examples
/// ```
/// use rumdl_lib::utils::anchor_styles::forgejo;
///
/// assert_eq!(forgejo::heading_to_fragment("1.2 Foo bar"), "1-2-foo-bar");
/// assert_eq!(forgejo::heading_to_fragment("CI/CD Migration"), "ci-cd-migration");
/// assert_eq!(forgejo::heading_to_fragment("The End - yay"), "the-end-yay");
/// ```
pub fn heading_to_fragment(heading: &str) -> String {
    let input = truncate_at_char_boundary(heading, MAX_INPUT_LENGTH);
    let slugged = SEPARATOR_RUN.replace_all(input, "-");
    let trimmed = slugged.trim_matches('-');
    if trimmed.is_empty() {
        return "heading".to_owned();
    }
    // Go lowercases each kept rune with `unicode.ToLower`, a simple mapping.
    // Rust's `char::to_lowercase()` can expand one char (e.g. `İ` -> `i` +
    // combining dot), so take its first char to keep a one-rune mapping.
    let slug: String = trimmed.chars().map(|c| c.to_lowercase().next().unwrap_or(c)).collect();
    // Forgejo prefixes the HTML ID exactly once before checking uniqueness.
    match slug.strip_prefix("user-content-") {
        Some(fragment) => fragment.to_owned(),
        None => slug,
    }
}

/// Reserve every emitted ID, including those with generated suffixes.
/// Each base remembers the next suffix to try for repeated headings.
pub(crate) fn unique_fragment(base: String, counts: &mut HashMap<String, usize>) -> String {
    let Some(mut next) = counts.get(&base).copied() else {
        counts.insert(base.clone(), 1);
        return base;
    };
    loop {
        let candidate = format!("{base}-{next}");
        next += 1;
        if !counts.contains_key(&candidate) {
            counts.insert(base, next);
            counts.insert(candidate.clone(), 1);
            return candidate;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn issue_1109_examples() {
        for (heading, expected) in [
            ("1.2 Foo bar", "1-2-foo-bar"),
            ("CI/CD Migration", "ci-cd-migration"),
            ("The End - yay", "the-end-yay"),
        ] {
            assert_eq!(heading_to_fragment(heading), expected, "{heading:?}");
        }
    }

    #[test]
    fn separator_runs_collapse_and_edge_separators_are_dropped() {
        assert_eq!(heading_to_fragment("Hello World"), "hello-world");
        assert_eq!(heading_to_fragment("Hello   World"), "hello-world");
        assert_eq!(heading_to_fragment("  Hello  "), "hello");
        assert_eq!(heading_to_fragment("Alpha "), "alpha");
        assert_eq!(heading_to_fragment(" Beta"), "beta");
        assert_eq!(
            heading_to_fragment("Test---with---multiple---hyphens"),
            "test-with-multiple-hyphens"
        );
        assert_eq!(heading_to_fragment("A --> B"), "a-b");
        assert_eq!(heading_to_fragment("A 🎉 B"), "a-b");
        assert_eq!(heading_to_fragment("🎉 Party"), "party");
    }

    #[test]
    fn underscores_are_kept_but_hyphen_separators_are_not() {
        assert_eq!(heading_to_fragment("foo_bar"), "foo_bar");
        assert_eq!(heading_to_fragment("_leading_"), "_leading_");
        assert_eq!(heading_to_fragment("Update login_type"), "update-login_type");
        assert_eq!(heading_to_fragment("_"), "_");
        assert_eq!(heading_to_fragment("-a-"), "a");
    }

    #[test]
    fn empty_slugs_use_heading() {
        for heading in ["", "   ", "!!!", "---", "-.-", "🎉"] {
            assert_eq!(heading_to_fragment(heading), "heading", "{heading:?}");
        }
    }

    #[test]
    fn unicode_letters_and_numbers_are_kept() {
        assert_eq!(heading_to_fragment("你好世界"), "你好世界");
        assert_eq!(heading_to_fragment("日本語 見出し"), "日本語-見出し");
        assert_eq!(heading_to_fragment("Café au Lait"), "café-au-lait");
        assert_eq!(heading_to_fragment("Привет Мир"), "привет-мир");
        assert_eq!(heading_to_fragment("١٢٣"), "١٢٣");
        assert_eq!(heading_to_fragment("½ Price"), "½-price");
        assert_eq!(heading_to_fragment("Ⅻ Century"), "ⅻ-century");
    }

    #[test]
    fn other_alphabetic_marks_are_separators_not_letters() {
        // U+0345 is `Other_Alphabetic` (so `char::is_alphabetic()` is true) but
        // its general category is Mn, which Go's `unicode.IsLetter` excludes.
        assert_eq!(heading_to_fragment("a\u{0345}b"), "a-b");
    }

    #[test]
    fn simple_lowercase_mapping_matches_go() {
        // Go's `unicode.ToLower('İ')` is `i`; Rust's full mapping adds a
        // combining dot, which must not become a separator.
        assert_eq!(heading_to_fragment("İstanbul"), "istanbul");
    }

    #[test]
    fn inline_markup_contributes_to_the_fragment() {
        assert_eq!(heading_to_fragment("**Bold** and *italic*"), "bold-and-italic");
        assert_eq!(
            heading_to_fragment("Using `foo_bar` and **bold**"),
            "using-foo_bar-and-bold"
        );
        assert_eq!(
            heading_to_fragment("See [the docs](https://example.com)"),
            "see-the-docs-https-example-com"
        );
        assert_eq!(heading_to_fragment("![alt](img.png) Caption"), "alt-img-png-caption");
        assert_eq!(heading_to_fragment("Foo <span>bar</span>"), "foo-span-bar-span");
        assert_eq!(heading_to_fragment("`import <FILE>`"), "import-file");
        assert_eq!(heading_to_fragment("Hello <!-- world -->"), "hello-world");
        assert_eq!(heading_to_fragment("<!-- hidden --> Title"), "hidden-title");
        assert_eq!(heading_to_fragment("Gamma <!-- note -->"), "gamma-note");
    }

    #[test]
    fn oversized_input_is_truncated_at_a_char_boundary() {
        let heading = "é".repeat(MAX_INPUT_LENGTH);
        assert_eq!(heading_to_fragment(&heading), "é".repeat(MAX_INPUT_LENGTH / 2));
    }
}
