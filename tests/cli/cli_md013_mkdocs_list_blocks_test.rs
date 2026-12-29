//! `rumdl check --fix` with MD013 reflow on MkDocs list items holding more than
//! one block. Python-Markdown keeps a later block in the item only at four
//! columns of indentation, and reads a PyMdown block line by line.

use std::fs;
use std::process::Command;
use tempfile::tempdir;

fn fix(input: &str) -> String {
    let dir = tempdir().unwrap();
    let config = dir.path().join("rumdl.toml");
    let file = dir.path().join("test.md");
    fs::write(
        &config,
        "[global]\nflavor = \"mkdocs\"\n\n[MD013]\nreflow = true\nreflow-mode = \"semantic-line-breaks\"\n",
    )
    .unwrap();
    fs::write(&file, input).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
        .args(["check", "--no-cache", "--fix", "--config"])
        .arg(&config)
        .arg(&file)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    fs::read_to_string(&file).unwrap()
}

#[test]
fn paragraphs_after_a_table_or_code_block_stay_in_their_item() {
    let input = "\
# Example

- A list item with a table. Its first paragraph
  continues on a second line:

    | Column |
    | ------ |
    | Value  |

    A paragraph after the table.

- A list item with a code block. Its first paragraph
  continues on a second line:

    ```python
    print(\"Hello\")
    ```

    A paragraph after the code block.
";
    let expected = "\
# Example

- A list item with a table.
  Its first paragraph continues on a second line:

    | Column |
    | ------ |
    | Value  |

    A paragraph after the table.

- A list item with a code block.
  Its first paragraph continues on a second line:

    ```python
    print(\"Hello\")
    ```

    A paragraph after the code block.
";
    let fixed = fix(input);
    assert_eq!(fixed, expected);
    assert_eq!(fix(&fixed), fixed);
}

#[test]
fn a_figure_block_in_an_item_is_kept_as_written() {
    let input = "\
# Example

/// html | figure#top-level
![Top-level image](image.png)
*Figure 1: A figure at the top level.*
///

1. A list item with a figure. It has two sentences.

    /// html | figure#in-list
    ![Image in a list](image.png)
    *Figure 2: A figure in a list item.*
    ///
";
    let expected = input.replace("a figure. It has", "a figure.\n    It has");
    let fixed = fix(input);
    assert_eq!(fixed, expected);
    assert_eq!(fix(&fixed), fixed);
}

#[test]
fn a_block_opened_on_a_label_line_is_kept_as_written() {
    let body = "    /// details\n    text\n    ///\n    ///\n";
    for label in ["Ref[^a].\n\n[^a]:", "Term\n:  ", "-"] {
        let input = format!("# Example\n\n{label} /// html | pre\n{body}");
        assert_eq!(fix(&input), input);
    }
}

#[test]
fn a_block_header_on_a_label_line_is_not_split() {
    for (label, body) in [
        ("-", "  One. Two.\n  ///\n"),
        ("-", "\n    One. Two.\n    ///\n"),
        ("1.", "   One. Two.\n   ///\n"),
        ("- a\n    -", "\n        One. Two.\n        ///\n"),
        ("Ref[^a].\n\n[^a]:", "    One. Two.\n    ///\n"),
        ("Term\n:  ", "    One. Two.\n    ///\n"),
        ("-", ""),
    ] {
        let input = format!("# Example\n\n{label} /// details | Title. More.\n{body}");
        assert_eq!(fix(&input), input);
    }
}

#[test]
fn slashes_after_words_on_a_marker_line_are_text() {
    let input = "# Example\n\n- Use `the /// details\n    first. Second.` here.\n";
    assert_eq!(fix(input), input);
}

#[test]
fn a_block_right_below_a_list_is_kept_as_written() {
    for (list, margin) in [("- One.", ""), ("- Item.\n\n    - One.", "    ")] {
        let input =
            format!("# Example\n\n{list}\n{margin}/// details | Title. More.\n{margin}Three. Four.\n{margin}///\n");
        assert_eq!(fix(&input), input);
    }
}

#[test]
fn text_below_a_footnote_with_an_unclosed_block_is_checked() {
    let input = "# Example\n\nRef[^n].\n\n[^n]: /// html | pre\n    One. Two.\n\nThree. Four.\n";
    let expected = input.replace("Three. Four.", "Three.\nFour.");
    assert_eq!(fix(input), expected);
}

#[test]
fn a_code_sample_with_a_quote_marker_above_slashes_gains_no_blank_line() {
    let body = "\n    !!! note\n\n            >\n            /// comment\n            other\n";
    let input = format!("# Example\n\n- Item. More.\n{body}");
    let expected = format!("# Example\n\n- Item.\n    More.\n{body}");
    assert_eq!(fix(&input), expected);
    assert_eq!(fix(&expected), expected);
}

#[test]
fn a_footnote_in_an_admonition_is_reflowed() {
    let input = "\
# Example

Text.

!!! note

    [^a]: The first sentence. The second sentence has the same line. It is followed by a third.
";
    let expected = "\
# Example

Text.

!!! note

    [^a]: The first sentence.
    The second sentence has the same line.
    It is followed by a third.
";
    assert_eq!(fix(input), expected);
}
