use regex::Regex;
use std::cell::LazyCell;
use std::collections::BTreeSet;
/// MkDocs Admonitions detection utilities
///
/// The Admonitions extension provides specially-styled content blocks for
/// notes, warnings, tips, and other callouts using `!!!` and `???` markers.
///
/// Common patterns:
/// - `!!! note "Title"` - Standard admonition
/// - `??? warning "Title"` - Collapsible admonition (closed by default)
/// - `???+ tip "Title"` - Collapsible admonition (open by default)
/// - `!!! note` - Admonition without title (uses type as title)
/// - `!!! type inline` - Inline admonition (left-aligned)
/// - `!!! type inline end` - Inline admonition (right-aligned)
use std::sync::LazyLock;

/// Pattern to match admonition start markers
/// Matches: !!! type, ??? type, ???+ type, with optional "title" and modifiers
/// Type must be alphanumeric with optional dashes/underscores (no special chars)
/// Lenient: accepts unclosed quotes for real-world markdown handling
static ADMONITION_START: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"^(\s*)(?:!!!|\?\?\?\+?)\s+([a-zA-Z][a-zA-Z0-9_-]*)(?:\s+(?:inline(?:\s+end)?))?.*$"#).unwrap()
});

/// Pattern to match just the admonition marker without capturing groups
static ADMONITION_MARKER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(\s*)(?:!!!|\?\?\?\+?)\s+").unwrap());

/// Pattern to validate admonition type characters
static VALID_TYPE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[a-zA-Z][a-zA-Z0-9_-]*$").unwrap());

// Python-Markdown and PyMdown allow adjacent type words, separated classes and a quoted title.
// Tabs are expanded before the extensions match the header.
static COMPACT_SUFFIX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"^[\p{L}\p{N}_-]+(?:[ \t]+[\p{L}\p{N}_-]+)*(?:[ \t]+".*")?[ \t]*\z"#).unwrap());

/// PyMdown details can have only a title.
static UNTYPED_DETAILS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"^\s*\?\?\?\+? +".*" *\r?$"#).unwrap());

fn suffix(line: &str) -> Option<&str> {
    let text = line.trim_start();
    text.strip_prefix("!!!")
        .or_else(|| text.strip_prefix("???+"))
        .or_else(|| text.strip_prefix("???"))
}

fn is_compact(suffix: &str) -> bool {
    COMPACT_SUFFIX.is_match(suffix.trim_end_matches('\r'))
}

pub(crate) fn is_compact_admonition_start(line: &str) -> bool {
    suffix(line).is_some_and(is_compact)
}

/// Check whether a line has an admonition header, independent of its containing block.
pub fn is_admonition_start(line: &str) -> bool {
    let Some(suffix) = suffix(line) else { return false };
    if !suffix.starts_with(char::is_whitespace) {
        return is_compact(suffix);
    }
    if UNTYPED_DETAILS.is_match(line) {
        return true;
    }
    // Retain lenient spaced headers, including an unfinished title.
    suffix
        .split_whitespace()
        .next()
        .is_some_and(|kind| VALID_TYPE.is_match(kind))
        && ADMONITION_START.is_match(line)
}

/// Whether the renderer opens an admonition with a line, at whatever indent it has.
/// Unlike `is_admonition_start`, this accepts no unfinished title or other text.
pub(crate) fn opens_admonition(line: &str) -> bool {
    UNTYPED_DETAILS.is_match(line)
        || suffix(line).is_some_and(|suffix| is_compact(suffix.strip_prefix([' ', '\t']).unwrap_or(suffix)))
}

/// Check if a line contains any admonition marker.
pub fn is_admonition_marker(line: &str) -> bool {
    ADMONITION_MARKER.is_match(line) || is_compact_admonition_start(line)
}

pub(crate) fn indent_columns(line: &str) -> usize {
    crate::lint_context::column_at(line, line.len() - line.trim_start_matches([' ', '\t']).len())
}

/// Extract the indentation level of an admonition (for tracking nested content).
pub fn get_admonition_indent(line: &str) -> Option<usize> {
    (ADMONITION_START.is_match(line) || is_compact_admonition_start(line) || UNTYPED_DETAILS.is_match(line))
        .then(|| indent_columns(line))
}

/// Which lines open an admonition.
pub(crate) fn opener_lines(lines: &[&str], in_fence: &[bool]) -> Vec<bool> {
    header_lines(lines, in_fence, is_admonition_start)
}

/// Which lines open an admonition or a content tab.
pub(crate) fn container_opener_lines(lines: &[&str], in_fence: &[bool]) -> Vec<bool> {
    use super::mkdocs_tabs::{is_tab_marker, opens_tab};
    header_lines(lines, in_fence, |line| {
        is_admonition_start(line) || is_tab_marker(line) || opens_tab(line)
    })
}

/// Which of the lines that look like a header are one.
///
/// An indented header is structural only at the margin of a Markdown container.
/// Defer the block model until the first candidate with indentation.
fn header_lines(lines: &[&str], in_fence: &[bool], is_header: impl Fn(&str) -> bool) -> Vec<bool> {
    let fences = LazyCell::new(|| {
        let mut openers = BTreeSet::new();
        let mut inside = BTreeSet::new();
        for (i, &fenced) in in_fence.iter().enumerate() {
            if fenced {
                if i == 0 || !in_fence[i - 1] {
                    openers.insert(i);
                } else {
                    inside.insert(i);
                }
            }
        }
        super::pymdown_blocks::add_nested_fences(lines, &mut openers, &mut inside);
        (openers, inside)
    });
    let html = LazyCell::new(|| {
        lines.iter().any(|line| line.trim_start().starts_with('<')).then(|| {
            super::mkdocs_html_markdown::block_html_lines(
                lines,
                &fences.1,
                super::mkdocs_html_markdown::HtmlBlockReader::PythonMarkdown,
            )
        })
    });
    let nested = LazyCell::new(|| {
        let visible = match html.as_ref() {
            Some(html) => super::mkdocs_html_markdown::stash_html(lines, html),
            None => lines.to_vec(),
        };
        super::python_markdown_lists::directive_lines(&super::python_markdown_lists::Source {
            lines: &visible,
            fence_openers: &fences.0,
            fence_inside: &fences.1,
        })
    });
    lines
        .iter()
        .enumerate()
        .map(|(i, &line)| {
            is_header(line)
                && !html.as_ref().is_some_and(|html| html.raw[i])
                && !fences.1.contains(&i)
                && (line.starts_with(['!', '?', '=']) || nested.as_ref().is_some_and(|open| open[i]))
        })
        .collect()
}

/// Check if a line is part of admonition content (based on indentation)
pub fn is_admonition_content(line: &str, base_indent: usize) -> bool {
    // Admonition content must be indented at least 4 spaces more than the marker
    let line_indent = indent_columns(line);

    // Empty lines within admonitions are allowed
    if line.trim().is_empty() {
        return true;
    }

    // Content must be indented at least 4 spaces from the admonition marker
    line_indent >= base_indent + 4
}

/// Whether the byte position belongs to a rendered MkDocs admonition.
pub fn is_within_admonition(content: &str, position: usize) -> bool {
    if position > content.len() || (position == content.len() && content.ends_with('\n')) {
        return false;
    }
    let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::MkDocs, None);
    let line = ctx.lines.partition_point(|line| line.byte_offset <= position);
    ctx.line_info(line).is_some_and(|info| info.in_admonition)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A closing tag at the end of its line ends the paragraph, so a list can start
    /// right below it and hold an admonition.
    #[test]
    fn a_list_below_the_closing_tag_of_an_element_holds_an_admonition() {
        for above in ["<div markdown>\nText\n</div>\n", "<div markdown>\nText</div>\n"] {
            let content = format!("{above}- Item\n\n    !!! note\n        Text\n");
            let lines: Vec<&str> = content.lines().collect();
            let expected: Vec<bool> = lines.iter().map(|line| line.contains("!!!")).collect();
            assert_eq!(opener_lines(&lines, &vec![false; lines.len()]), expected, "{content:?}");
        }
    }

    /// The text of a footnote is a container with a margin of its own.
    #[test]
    fn a_footnote_holds_an_admonition() {
        let cases = [
            ("[^a]: Note\n\n    !!! note\n        Text\n", true),
            ("[^a]:\n    !!! note\n        Text\n", true),
            ("[^a]: Note\n\n    - Item\n\n        !!! note\n            Text\n", true),
            ("[^a]: Note\n\n        !!! note\n            Text\n", false),
            ("Text\n\n    !!! note\n        Text\n", false),
        ];
        for (content, opens) in cases {
            let lines: Vec<&str> = content.lines().collect();
            let expected: Vec<bool> = lines.iter().map(|line| opens && line.contains("!!!")).collect();
            assert_eq!(opener_lines(&lines, &vec![false; lines.len()]), expected, "{content:?}");
        }
    }

    /// The text of a container goes on in its last item or definition as far as it is
    /// indented, and a list in a definition is looked for as well.
    #[test]
    fn an_item_at_the_end_of_a_container_holds_an_admonition() {
        let cases = [
            ("!!! a\n\n    - Item\n\n        !!! note\n            Text\n", true),
            (
                "!!! a\n\n    - Item\n\n        Term\n        :   Text\n\n            !!! note\n                Text\n",
                true,
            ),
            (
                "!!! a\n\n    Term\n    :   Text\n\n        - Item\n\n            !!! note\n                Text\n",
                true,
            ),
            (
                "!!! a\n\n    1. Item\n\n        - Item\n\n            !!! note\n                Text\n",
                true,
            ),
            (
                "!!! a\n\n    - Item\n\n            !!! note\n                Text\n",
                false,
            ),
            (
                "!!! a\n\n    - Item\n\n        Text\n\n                !!! note\n                    Text\n",
                false,
            ),
        ];
        for (content, opens) in cases {
            let lines: Vec<&str> = content.lines().collect();
            let expected: Vec<bool> = lines
                .iter()
                .map(|line| line.starts_with("!!!") || opens && line.contains("!!! note"))
                .collect();
            assert_eq!(opener_lines(&lines, &vec![false; lines.len()]), expected, "{content:?}");
        }
    }

    #[test]
    fn details_can_have_only_a_title() {
        for line in ["??? \"Title\"", "???+ \"Title\"", "    ??? \"A \"b\" c\" \r"] {
            assert!(is_admonition_start(line), "{line:?}");
            assert_eq!(get_admonition_indent(line), Some(indent_columns(line)), "{line:?}");
        }
        for line in ["!!! \"Title\"", "???\"Title\"", "??? \"Title", "??? \"Title\" text"] {
            assert!(!is_admonition_start(line), "{line:?}");
        }
    }

    #[test]
    fn marker_prefilter_preserves_whitespace_and_prefix_boundaries() {
        let prefixes = [
            "", " \t ", "\r\n", "\u{000b}", "\u{000c}", "\u{0085}", "\u{00a0}", "\u{1680}", "\u{2000}", "\u{2001}",
            "\u{2002}", "\u{2003}", "\u{2004}", "\u{2005}", "\u{2006}", "\u{2007}", "\u{2008}", "\u{2009}", "\u{200a}",
            "\u{2028}", "\u{2029}", "\u{202f}", "\u{205f}", "\u{3000}",
        ];
        for marker in ["!!!", "???", "???+"] {
            for prefix in prefixes {
                let source = format!("{prefix}{marker} note");
                assert!(ADMONITION_MARKER.is_match(&source), "{source:?}");
                assert!(is_admonition_start(&source), "{source:?}");
            }
            for prefix in ["> ", "- ", "1. ", "text ", "\u{200b}"] {
                let source = format!("{prefix}{marker} note");
                assert!(!ADMONITION_MARKER.is_match(&source), "{source:?}");
                assert!(!is_admonition_start(&source), "{source:?}");
            }
        }
    }

    #[test]
    fn compact_admonition_headers_match_complete_type_and_title() {
        for marker in ["!!!", "???", "???+"] {
            for suffix in [
                "note",
                "1st",
                "x²",
                "custom-type inline end",
                "détail_2 \"A title\"",
                "warning\t\"\"",
            ] {
                let line = format!("    {marker}{suffix}");
                assert!(is_admonition_start(&line), "{line:?}");
                assert_eq!(get_admonition_indent(&line), Some(4), "{line:?}");
                assert!(is_admonition_marker(&line), "{line:?}");
            }
            for suffix in [
                "",
                "cafe\u{0301}",
                "क\u{093e}",
                "a\u{200c}b",
                "!",
                "+!",
                "note!",
                "note extra!",
                "note \"unterminated",
            ] {
                let line = format!("{marker}{suffix}");
                assert!(!is_admonition_start(&line), "{line:?}");
                assert_eq!(get_admonition_indent(&line), None, "{line:?}");
            }
        }
    }

    #[test]
    fn test_admonition_start_detection() {
        // Valid admonition starts
        assert!(is_admonition_start("!!! note"));
        assert!(is_admonition_start("!!! warning \"Custom Title\""));
        assert!(is_admonition_start("??? tip"));
        assert!(is_admonition_start("???+ danger \"Expanded\""));
        assert!(is_admonition_start("    !!! note")); // Indented
        assert!(is_admonition_start("!!! note inline"));
        assert!(is_admonition_start("!!! note inline end"));

        // Invalid patterns
        assert!(!is_admonition_start("!! note")); // Wrong number of !
        assert!(!is_admonition_start("!!!")); // No type
        assert!(!is_admonition_start("Regular text"));
        assert!(!is_admonition_start("# Heading"));
    }

    #[test]
    fn test_admonition_indent() {
        assert_eq!(get_admonition_indent("!!! note"), Some(0));
        assert_eq!(get_admonition_indent("  !!! note"), Some(2));
        assert_eq!(get_admonition_indent("    !!! warning \"Title\""), Some(4));
        assert_eq!(get_admonition_indent("Regular text"), None);
    }

    #[test]
    fn test_admonition_content() {
        // Base indent 0, content must be indented 4+
        assert!(is_admonition_content("    Content", 0));
        assert!(is_admonition_content("        More indented", 0));
        assert!(is_admonition_content("", 0)); // Empty lines allowed
        assert!(!is_admonition_content("Not indented", 0));
        assert!(!is_admonition_content("  Only 2 spaces", 0));

        // Base indent 4, content must be indented 8+
        assert!(is_admonition_content("        Content", 4));
        assert!(!is_admonition_content("    Not enough", 4));
    }

    #[test]
    fn compact_admonition_position_uses_rendered_container_context() {
        for (source, expected) in [
            ("    !!!note\n        body", false),
            ("```\n!!!note\n    body", false),
            ("!!!note\n    body", true),
        ] {
            assert_eq!(
                is_within_admonition(source, source.find("body").unwrap()),
                expected,
                "{source:?}"
            );
        }
    }

    #[test]
    fn test_within_admonition() {
        let content = r#"# Document

!!! note "Test Note"
    This is content inside the admonition.
    More content here.

Regular text outside.

??? warning
    Collapsible content.

    Still inside.

Not inside anymore."#;

        // Find positions
        let inside_pos = content.find("inside the admonition").unwrap();
        let outside_pos = content.find("Regular text").unwrap();
        let collapsible_pos = content.find("Collapsible").unwrap();
        let still_inside_pos = content.find("Still inside").unwrap();
        let not_inside_pos = content.find("Not inside anymore").unwrap();

        assert!(is_within_admonition(content, inside_pos));
        assert!(!is_within_admonition(content, outside_pos));
        assert!(is_within_admonition(content, collapsible_pos));
        assert!(is_within_admonition(content, still_inside_pos));
        assert!(!is_within_admonition(content, not_inside_pos));
    }

    #[test]
    fn test_nested_admonitions() {
        let content = r#"!!! note "Outer"
    Content of outer.

    !!! warning "Inner"
        Content of inner.
        More inner content.

    Back to outer.

Outside."#;

        let outer_pos = content.find("Content of outer").unwrap();
        let inner_pos = content.find("Content of inner").unwrap();
        let back_outer_pos = content.find("Back to outer").unwrap();
        let outside_pos = content.find("Outside").unwrap();

        assert!(is_within_admonition(content, outer_pos));
        assert!(is_within_admonition(content, inner_pos));
        // Stack-based approach properly handles returning to outer admonition
        assert!(is_within_admonition(content, back_outer_pos));
        assert!(!is_within_admonition(content, outside_pos));
    }

    #[test]
    fn test_deeply_nested_admonitions() {
        let content = r#"!!! note "Level 1"
    Level 1 content.

    !!! warning "Level 2"
        Level 2 content.

        !!! tip "Level 3"
            Level 3 content.

        Back to level 2.

    Back to level 1.

Outside all."#;

        let level1_pos = content.find("Level 1 content").unwrap();
        let level2_pos = content.find("Level 2 content").unwrap();
        let level3_pos = content.find("Level 3 content").unwrap();
        let back_level2_pos = content.find("Back to level 2").unwrap();
        let back_level1_pos = content.find("Back to level 1").unwrap();
        let outside_pos = content.find("Outside all").unwrap();

        assert!(
            is_within_admonition(content, level1_pos),
            "Level 1 content should be in admonition"
        );
        assert!(
            is_within_admonition(content, level2_pos),
            "Level 2 content should be in admonition"
        );
        assert!(
            is_within_admonition(content, level3_pos),
            "Level 3 content should be in admonition"
        );
        assert!(
            is_within_admonition(content, back_level2_pos),
            "Back to level 2 should be in admonition"
        );
        assert!(
            is_within_admonition(content, back_level1_pos),
            "Back to level 1 should be in admonition"
        );
        assert!(
            !is_within_admonition(content, outside_pos),
            "Outside should not be in admonition"
        );
    }

    #[test]
    fn test_sibling_admonitions() {
        let content = r#"!!! note "First"
    First content.

!!! warning "Second"
    Second content.

Outside."#;

        let first_pos = content.find("First content").unwrap();
        let second_pos = content.find("Second content").unwrap();
        let outside_pos = content.find("Outside").unwrap();

        assert!(is_within_admonition(content, first_pos));
        assert!(is_within_admonition(content, second_pos));
        assert!(!is_within_admonition(content, outside_pos));
    }

    fn openers_of(doc: &str) -> Vec<bool> {
        let lines: Vec<&str> = doc.lines().collect();
        opener_lines(&lines, &vec![false; lines.len()])
    }

    #[test]
    fn indented_comment_above_an_opener_in_a_list_item_keeps_the_item() {
        // Python-Markdown leaves a comment indented four spaces inside the list
        // item, so the admonition below it is still the item's.
        for marker in ["!!!", "???", "???+"] {
            for construct in ["<!-- c -->", "<![CDATA[ x ]]>", "<?php x ?>"] {
                for between in ["", "\n"] {
                    let doc = format!("- foo\n\n    {construct}\n{between}    {marker} foo\n\n        body\n");
                    let openers = openers_of(&doc);
                    let line = doc.lines().position(|line| line.contains(marker)).unwrap();
                    assert!(openers[line], "{marker} after {construct}:\n{doc}");
                }
            }
        }
    }

    #[test]
    fn stashed_comment_still_ends_the_list_item() {
        // Control: a comment at the margin is stashed as a column-0 block, so an
        // admonition indented under it has no list item to belong to.
        assert!(!openers_of("- foo\n\n<!-- c -->\n    !!! foo\n\n        body\n")[3]);
        // Control: the same item without a comment owns the admonition.
        assert!(openers_of("- foo\n\n    !!! foo\n\n        body\n")[2]);
    }

    #[test]
    fn raw_html_above_a_list_does_not_join_its_paragraph() {
        // Python-Markdown sets the tag apart, so the item below it is a list
        // item and owns the admonition.
        for html in ["<div markdown>", "text\n<div>raw</div>", "<hr>"] {
            let doc = format!("{html}\n- foo\n\n    !!! foo\n\n        body\n");
            let line = doc.lines().position(|line| line.contains("!!!")).unwrap();
            assert!(openers_of(&doc)[line], "{doc}");
        }
    }
}
