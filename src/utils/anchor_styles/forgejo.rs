//! Forgejo heading anchor generation
//!
//! This implements `CleanValue` from Forgejo's
//! `modules/markup/common/footnote.go`, the function Forgejo applies to the
//! rendered text of a heading to build its `id`.
//!
//! Algorithm:
//! 1. Strip markup that never reaches the rendered heading text (HTML comments
//!    and tags, code span markers, image and link syntax), keeping the text a
//!    reader sees.
//! 2. Keep `_` and Unicode General Category `L` (letters) and `N` (numbers),
//!    which are exactly Go's `unicode.IsLetter` and `unicode.IsNumber`, and
//!    fold each run of every other character (spaces, punctuation, emoji...)
//!    into one `-`, dropping leading and trailing separators.
//! 3. Lowercase each kept rune with a simple case mapping, like Go's
//!    `unicode.ToLower`.
//!
//! The issue #1109 cases are `1.2 Foo bar` -> `1-2-foo-bar`,
//! `CI/CD Migration` -> `ci-cd-migration`, and `The End - yay` ->
//! `the-end-yay`.

use regex::Regex;
use std::sync::LazyLock;

use super::common::{MAX_INPUT_LENGTH, truncate_at_char_boundary};

// Markup a renderer never puts into the heading's text. These mirror the
// patterns the other styles use, without their symbol and arrow replacements.
static HTML_COMMENT_PATTERN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<!--.*?-->").unwrap());
static HTML_TAG_PATTERN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)</?[a-z][^>]*>").unwrap());
static CODE_PATTERN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"`+([^`]*?)`+").unwrap());
static IMAGE_PATTERN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"!\[([^\]]*)\]\([^)]*\)").unwrap());
static LINK_PATTERN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\[([^\[\]]*(?:\[[^\[\]]*\][^\[\]]*)*)\](?:\([^)]*\)|\[[^\]]*\])").unwrap());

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
    let text = rendered_text(input);
    // Classify before lowercasing, as `CleanValue` does: a mark with a lower-
    // case mapping is still a mark, not a letter. `CleanValue` emits a
    // separator only once the output is non-empty and trims the trailing one;
    // trimming both ends here is equivalent, since none of the kept characters
    // is a hyphen.
    let slugged = SEPARATOR_RUN.replace_all(&text, "-");
    let trimmed = slugged.trim_matches('-');
    // Go lowercases each kept rune with `unicode.ToLower`, a simple mapping.
    // Rust's `char::to_lowercase()` can expand one char (e.g. `İ` -> `i` +
    // combining dot), so take its first char to keep a one-rune mapping.
    trimmed.chars().map(|c| c.to_lowercase().next().unwrap_or(c)).collect()
}

/// The heading text a renderer gives `CleanValue`: markup removed, its content
/// kept. Code span content is held aside so stripping tags cannot eat angle
/// brackets that were literal text inside the span.
fn rendered_text(heading: &str) -> String {
    let mut code_extracts: Vec<String> = Vec::new();
    let held = CODE_PATTERN
        .replace_all(heading, |caps: &regex::Captures| {
            let idx = code_extracts.len();
            code_extracts.push(caps.get(1).map_or("", |m| m.as_str()).to_string());
            format!("\x00CODE{idx}\x00")
        })
        .into_owned();
    let stripped = if held.contains("<!--") {
        HTML_COMMENT_PATTERN.replace_all(&held, "").into_owned()
    } else {
        held
    };
    let stripped = HTML_TAG_PATTERN.replace_all(&stripped, "");
    let mut text = stripped.to_string();
    for (idx, content) in code_extracts.into_iter().enumerate() {
        text = text.replace(&format!("\x00CODE{idx}\x00"), &content);
    }
    let text = IMAGE_PATTERN.replace_all(&text, "$1");
    let text = LINK_PATTERN.replace_all(&text, "$1");
    text.into_owned()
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
    fn punctuation_only_headings_have_no_fragment() {
        for heading in ["", "   ", "!!!", "---", "-.-", "🎉"] {
            assert_eq!(heading_to_fragment(heading), "", "{heading:?}");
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
    fn markup_that_never_renders_does_not_enter_the_fragment() {
        assert_eq!(heading_to_fragment("**Bold** and *italic*"), "bold-and-italic");
        assert_eq!(
            heading_to_fragment("Using `foo_bar` and **bold**"),
            "using-foo_bar-and-bold"
        );
        assert_eq!(
            heading_to_fragment("See [the docs](https://example.com)"),
            "see-the-docs"
        );
        assert_eq!(heading_to_fragment("![alt](img.png) Caption"), "alt-caption");
        assert_eq!(heading_to_fragment("Foo <span>bar</span>"), "foo-bar");
        assert_eq!(heading_to_fragment("`import <FILE>`"), "import-file");
        assert_eq!(heading_to_fragment("Hello <!-- world -->"), "hello");
        assert_eq!(heading_to_fragment("<!-- hidden --> Title"), "title");
        assert_eq!(heading_to_fragment("Gamma <!-- note -->"), "gamma");
    }

    #[test]
    fn oversized_input_is_truncated_at_a_char_boundary() {
        let heading = "é".repeat(MAX_INPUT_LENGTH);
        assert_eq!(heading_to_fragment(&heading), "é".repeat(MAX_INPUT_LENGTH / 2));
    }
}
