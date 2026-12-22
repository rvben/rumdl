//! `rumdl check --fix` with MD013 reflow on MkDocs list items holding more than
//! one block. Python-Markdown keeps a later block in the item only at four
//! columns of indentation.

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
