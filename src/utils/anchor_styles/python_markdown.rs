//! Python-Markdown anchor generation (used by MkDocs)
//!
//! This module implements the exact slugify algorithm from Python-Markdown's
//! `toc` extension, which is the default used by MkDocs.
//!
//! The ID is made from the rendered text of the heading, so link destinations,
//! images and emphasis markers are removed first.
//!
//! Algorithm (from markdown/extensions/toc.py):
//! 1. NFKD Unicode normalization, then encode to ASCII (ignore errors)
//! 2. Remove all characters except `\w`, `\s`, and `-`
//! 3. Lowercase and strip leading/trailing whitespace
//! 4. Collapse consecutive hyphens and whitespace into a single separator
//!
//! Verified against Python-Markdown 3.x via:
//! ```bash
//! uv run --with markdown python3 -c "
//! from markdown.extensions.toc import slugify
//! print(slugify('Your Heading', '-'))
//! "
//! ```

use fancy_regex::Regex as FancyRegex;
use regex::Regex;
use std::borrow::Cow;
use std::sync::LazyLock;
use unicode_normalization::UnicodeNormalization;

use super::common::MAX_INPUT_LENGTH;

// HTML/JSX tag stripping - strip entire HTML tags from heading text before anchor generation
static HTML_TAG_PATTERN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)</?[a-z][^>]*>").unwrap());

// HTML comment stripping. Matches what Python-Markdown's TOC treeprocessor does
// effectively: HTML comments in headings become Comment nodes in the element
// tree, so `itertext()` never sees the inner text and the surrounding
// whitespace collapses via the final `[-\s]+` separator pass.
// Non-greedy `.*?` keeps this ReDoS-safe on any single-line heading.
static HTML_COMMENT_PATTERN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<!--.*?-->").unwrap());

// Code span pattern for extracting content from backtick-delimited spans
static CODE_PATTERN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"`+([^`]*?)`+").unwrap());

// Backslash escapes of the characters that `strip_inline_markup` reads as markup
static ESCAPE_PATTERN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\\([\\\[\]()!_])").unwrap());

// Links and images: inline `[text](dest)`, reference `[text][id]` and collapsed `[text][]`
static LINK_PATTERN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?P<image>!)?\[(?P<text>(?:[^\[\]]|\[[^\[\]]*\])*)\](?:\((?:[^()]|\([^()]*\))*\)|\s?\[(?P<id>[^\[\]]*)\])",
    )
    .unwrap()
});

// Emphasis written with underscores. Python-Markdown ignores underscores inside
// a word, so `snake_case_name` and `_private` keep theirs.
static UNDERSCORE_EMPHASIS: LazyLock<FancyRegex> =
    LazyLock::new(|| FancyRegex::new(r"(?<!\w)(_{1,3})(?![_\s])(.+?)(?<![_\s])\1(?!\w)").unwrap());

static STRIP_NON_WORD: LazyLock<Regex> = LazyLock::new(|| {
    // Matches anything that is NOT a word character, whitespace, or hyphen.
    // `\w` in Rust's regex (with Unicode enabled) matches [a-zA-Z0-9_] plus Unicode letters/digits.
    // Python-Markdown operates on ASCII-only text at this point, but we replicate the
    // intent: keep alphanumeric, underscore, whitespace, and hyphen.
    Regex::new(r"[^\w\s-]").unwrap()
});

static COLLAPSE_SEPARATORS: LazyLock<Regex> = LazyLock::new(|| {
    // Collapse one or more hyphens/whitespace into the separator
    Regex::new(r"[-\s]+").unwrap()
});

/// Generate a Python-Markdown style anchor fragment from heading text.
///
/// This matches the behavior of `markdown.extensions.toc.slugify(value, '-')`.
///
/// # Examples
/// ```
/// use rumdl_lib::utils::anchor_styles::python_markdown;
///
/// assert_eq!(python_markdown::heading_to_fragment("Hello World"), "hello-world");
/// assert_eq!(
///     python_markdown::heading_to_fragment("Cross-references to other projects / inventories"),
///     "cross-references-to-other-projects-inventories"
/// );
/// assert_eq!(python_markdown::heading_to_fragment("test_with_underscores"), "test_with_underscores");
/// ```
///
/// Without the document, `[text][id]` counts as an undefined reference, which
/// Python-Markdown renders as plain text.
pub fn heading_to_fragment(heading: &str) -> String {
    heading_to_fragment_with_references(heading, |_| false)
}

/// Like [`heading_to_fragment`], for a heading in a document. `is_defined` tells
/// whether the document defines a link reference.
pub(crate) fn heading_to_fragment_with_references(heading: &str, is_defined: impl Fn(&str) -> bool) -> String {
    if heading.is_empty() {
        return String::new();
    }

    // Enforce input size limit
    let input = if heading.len() > MAX_INPUT_LENGTH {
        let mut end = MAX_INPUT_LENGTH;
        while end < heading.len() && !heading.is_char_boundary(end) {
            end += 1;
        }
        &heading[..end.min(heading.len())]
    } else {
        heading
    };

    // Extract code span content to protect from HTML tag stripping
    let mut held: Vec<String> = Vec::new();
    let input = CODE_PATTERN
        .replace_all(input, |caps: &regex::Captures| hold(&mut held, caps[1].to_string()))
        .to_string();
    // Strip HTML comments before tag stripping. The later separator-collapse
    // step folds the surrounding whitespace, matching Python-Markdown's TOC
    // behavior where comments never enter the anchor text.
    let input = if input.contains("<!--") {
        HTML_COMMENT_PATTERN.replace_all(&input, "").into_owned()
    } else {
        input
    };
    let input = HTML_TAG_PATTERN.replace_all(&input, "");
    let input = ESCAPE_PATTERN.replace_all(&input, |caps: &regex::Captures| hold(&mut held, caps[1].to_string()));
    let mut input = strip_inline_markup(&input, &is_defined, &mut held);
    // Held text can contain earlier placeholders, so restore the latest first
    for (idx, content) in held.iter().enumerate().rev() {
        input = input.replace(&placeholder(idx), content);
    }

    // Step 1: NFKD normalization, then ASCII-only
    // Python-Markdown: unicodedata.normalize('NFKD', value).encode('ascii', 'ignore').decode()
    let nfkd: String = input.nfkd().collect();
    let ascii_only: String = nfkd.chars().filter(char::is_ascii).collect();

    // Step 2: Remove non-word, non-whitespace, non-hyphen characters
    // Python-Markdown: re.sub(r'[^\w\s-]', '', value)
    let cleaned = STRIP_NON_WORD.replace_all(&ascii_only, "");

    // Step 3: Lowercase and strip
    let lowered = cleaned.to_lowercase();
    let stripped = lowered.trim();

    // Step 4: Collapse consecutive hyphens and whitespace into single separator
    // Python-Markdown: re.sub(r'[-\s]+', separator, value)
    let result = COLLAPSE_SEPARATORS.replace_all(stripped, "-");

    result.into_owned()
}

fn placeholder(idx: usize) -> String {
    format!("\x00HELD{idx}\x00")
}

/// Set finished text aside, so that no later step reads it as markup.
fn hold(held: &mut Vec<String>, text: String) -> String {
    held.push(text);
    placeholder(held.len() - 1)
}

/// Reduce links to their text, and remove images and underscore emphasis markers.
/// Asterisks need no handling: the slug drops them as non-word characters.
fn strip_inline_markup(text: &str, is_defined: &impl Fn(&str) -> bool, held: &mut Vec<String>) -> String {
    let mut output = String::with_capacity(text.len());
    let mut copied = 0;
    let mut search_from = 0;
    while let Some(caps) = LINK_PATTERN.captures_at(text, search_from) {
        let whole = caps.get(0).expect("group 0 is the whole match");
        let link_text = &caps["text"];
        if let Some(id) = caps.name("id") {
            let id = if id.is_empty() { link_text } else { id.as_str() };
            if !is_defined(id) {
                // Plain text, but a link can still start inside it
                search_from = whole.start() + 1;
                continue;
            }
        }
        output.push_str(&text[copied..whole.start()]);
        // An image has no text: its alt text is an attribute
        let rendered = if caps.name("image").is_some() {
            String::new()
        } else {
            strip_inline_markup(link_text, is_defined, held)
        };
        output.push_str(&hold(held, rendered));
        copied = whole.end();
        search_from = whole.end();
    }
    output.push_str(&text[copied..]);
    strip_underscore_emphasis(&output).into_owned()
}

fn strip_underscore_emphasis(text: &str) -> Cow<'_, str> {
    if !text.contains('_') {
        return Cow::Borrowed(text);
    }
    UNDERSCORE_EMPHASIS
        .try_replacen(text, 0, |caps: &fancy_regex::Captures<'_, str>| {
            strip_underscore_emphasis(&caps[2]).into_owned()
        })
        // Only a pathological heading reaches the backtracking limit
        .unwrap_or(Cow::Borrowed(text))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_basic() {
        assert_eq!(heading_to_fragment("Hello World"), "hello-world");
    }

    #[test]
    fn test_slash_collapsing() {
        // The `/` is removed, consecutive spaces collapsed into single `-`
        assert_eq!(
            heading_to_fragment("Cross-references to other projects / inventories"),
            "cross-references-to-other-projects-inventories"
        );
    }

    #[test]
    fn test_underscores_preserved() {
        assert_eq!(heading_to_fragment("test_with_underscores"), "test_with_underscores");
    }

    #[test]
    fn test_hyphens_preserved() {
        assert_eq!(heading_to_fragment("well-known"), "well-known");
    }

    #[test]
    fn test_consecutive_hyphens_collapsed() {
        // Unlike GitHub, Python-Markdown collapses consecutive hyphens
        assert_eq!(heading_to_fragment("test--double"), "test-double");
        assert_eq!(heading_to_fragment("test---triple"), "test-triple");
    }

    #[test]
    fn test_html_jsx_tag_stripping() {
        // HTML/JSX tags should be stripped from headings for anchor generation
        assert_eq!(heading_to_fragment("retentionPolicy<Component />"), "retentionpolicy");
        assert_eq!(heading_to_fragment("Test <span>extra</span>"), "test-extra");
        assert_eq!(heading_to_fragment("Generic<T>"), "generic");
        // Code span content with angle brackets should be preserved
        assert_eq!(heading_to_fragment("`import <FILE>`"), "import-file");
    }

    #[test]
    fn test_html_comment_stripping() {
        // Verified against Python-Markdown 3.x TOC extension:
        //   import markdown
        //   md = markdown.Markdown(extensions=["toc"])
        //   md.convert("# Hello <!-- world -->")
        // HTML comments never contribute to the anchor, and the later `[-\s]+`
        // collapse folds any surrounding whitespace.
        assert_eq!(heading_to_fragment("Hello <!-- world -->"), "hello");
        assert_eq!(heading_to_fragment("A <!-- c --> B"), "a-b");
        assert_eq!(heading_to_fragment("<!-- hidden --> Title"), "title");
        assert_eq!(heading_to_fragment("Title<!-- no space -->"), "title");
        assert_eq!(heading_to_fragment("Hello<!-- x --><!-- y -->"), "hello");
        assert_eq!(heading_to_fragment("Hello <!-- --> World"), "hello-world");
        assert_eq!(heading_to_fragment("Arrow <!-- --> Test"), "arrow-test");
        assert_eq!(heading_to_fragment("Has <!-- arrow --> inside"), "has-inside");
        // Real `-->` outside the comment remains literal text; Python-Markdown
        // filters the `>` out and the hyphens collapse with surrounding spaces.
        assert_eq!(heading_to_fragment("Has <!-- --> and --> outside"), "has-and-outside");
        // Unclosed comments are not stripped - left as literal text
        assert_eq!(heading_to_fragment("Unclosed <!-- comment"), "unclosed-comment");
    }

    #[test]
    fn test_special_characters_removed() {
        assert_eq!(heading_to_fragment("Hello & World"), "hello-world");
        assert_eq!(heading_to_fragment("C++ Guide"), "c-guide");
        assert_eq!(heading_to_fragment("Q&A"), "qa");
    }

    #[test]
    fn test_unicode_decomposed() {
        // NFKD decomposes accented chars, then ASCII filter removes combining marks
        // é (U+00E9) → e + combining acute (U+0301), acute is non-ASCII → removed
        assert_eq!(heading_to_fragment("café"), "cafe");
        assert_eq!(heading_to_fragment("résumé"), "resume");
    }

    #[test]
    fn test_non_ascii_removed() {
        // Non-decomposable Unicode chars are removed entirely
        assert_eq!(heading_to_fragment("日本語 Test"), "test");
    }

    #[test]
    fn test_empty() {
        assert_eq!(heading_to_fragment(""), "");
    }

    #[test]
    fn test_whitespace_only() {
        assert_eq!(heading_to_fragment("   "), "");
    }

    #[test]
    fn test_numbers() {
        assert_eq!(heading_to_fragment("Step 1: Setup"), "step-1-setup");
    }

    #[test]
    fn test_arrows() {
        // Arrows are just punctuation to Python-Markdown, removed and collapsed
        assert_eq!(heading_to_fragment("A --> B"), "a-b");
        assert_eq!(heading_to_fragment("A -> B"), "a-b");
    }

    #[test]
    fn test_leading_trailing_stripped() {
        assert_eq!(heading_to_fragment("  Hello  "), "hello");
    }

    #[test]
    fn test_mixed_separators() {
        // Spaces, hyphens all collapsed into single `-`
        assert_eq!(heading_to_fragment("a - b - c"), "a-b-c");
        assert_eq!(heading_to_fragment("a  -  b"), "a-b");
    }

    #[test]
    fn test_links_and_underscore_emphasis_use_rendered_text() {
        // IDs from Python-Markdown 3.10.3 with the `toc` extension, in a
        // document that defines `ref` but not `nope`
        let cases = [
            ("The [parser](https://example.com) module", "the-parser-module"),
            ("The _core_ module", "the-core-module"),
            ("The __core__ module", "the-core-module"),
            ("___a___ b", "a-b"),
            ("_a_,_b_ (_c_)", "ab-c"),
            ("Foo __bar_baz__ q", "foo-bar_baz-q"),
            ("**_a_** b", "a-b"),
            // Underscores that are not emphasis
            ("snake_case_name x", "snake_case_name-x"),
            ("a _b_c d", "a-_b_c-d"),
            ("_private and trailing_ x", "private-and-trailing-x"),
            ("_a", "_a"),
            ("`a_b` and `_c_`", "a_b-and-_c_"),
            (r"\_a\_ b", "_a_-b"),
            // Links
            (r#"[a](u "t") b"#, "a-b"),
            ("[a](u_(b)) c", "a-c"),
            ("[a [b] c](u) d", "a-b-c-d"),
            ("[_a_](u) b", "a-b"),
            ("[`a_b`](u) c", "a_b-c"),
            ("_[a](u_v)_ b", "a-b"),
            (r"\[a](b) c", "ab-c"),
            ("`[x](y)` z", "xy-z"),
            // Images have no text
            ("![alt](x.png) Logo", "logo"),
            ("[![alt](x.png)](u) Logo", "logo"),
            // References
            ("[Core][ref] x", "core-x"),
            ("[ref][] x", "ref-x"),
            ("[Core][nope] x", "corenope-x"),
            ("matrix[i][j] x", "matrixij-x"),
            ("[[a](u)][nope] x", "anope-x"),
        ];
        for (heading, expected) in cases {
            assert_eq!(
                heading_to_fragment_with_references(heading, |id| id == "ref"),
                expected,
                "{heading:?}"
            );
        }
    }
}
