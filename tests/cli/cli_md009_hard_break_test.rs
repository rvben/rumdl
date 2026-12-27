use pulldown_cmark::{Parser, html};
use std::fs;
use std::path::Path;
use std::process::{Command, Output};
use tempfile::tempdir;

const BACKSLASH: &str = "MD009.hard-break-style=\"backslash\"";
const CONSISTENT: &str = "MD009.hard-break-style=\"consistent\"";

fn rumdl(command: &str, file: &Path, config: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_rumdl"))
        .current_dir(file.parent().unwrap())
        .args([command, "--isolated", "--no-cache", "--enable", "MD009"])
        .args(config)
        .arg(file)
        .output()
        .unwrap()
}

fn render(source: &str) -> String {
    let mut output = String::new();
    html::push_html(&mut output, Parser::new(source));
    output
}

#[test]
fn md009_backslash_mode_checks_formats_and_stays_clean() {
    let dir = tempdir().unwrap();
    let file = dir.path().join("doc.md");
    let source = "First line  \nSecond line\n";
    fs::write(&file, source).unwrap();

    let default = rumdl("fmt", &file, &[]);
    assert!(default.status.success(), "{default:?}");
    assert_eq!(fs::read_to_string(&file).unwrap(), source);

    let config = ["--config", BACKSLASH];
    let checked = rumdl("check", &file, &config);
    assert_eq!(checked.status.code(), Some(1), "{checked:?}");
    assert!(String::from_utf8_lossy(&checked.stdout).contains("Use a backslash for this hard line break"));
    let formatted = rumdl("fmt", &file, &config);
    assert!(formatted.status.success(), "{formatted:?}");
    let expected = "First line\\\nSecond line\n";
    assert_eq!(fs::read_to_string(&file).unwrap(), expected);
    let rerun = rumdl("fmt", &file, &config);
    assert!(rerun.status.success(), "{rerun:?}");
    assert_eq!(fs::read_to_string(file).unwrap(), expected);
}

#[test]
fn md009_backslash_mode_preserves_crlf_unicode_and_literal_backslashes() {
    let dir = tempdir().unwrap();
    let file = dir.path().join("doc.md");
    let source = concat!(
        "éclair\u{a0}  \r\n",
        "one\\   \r\n",
        "three\\\\\\  \r\n",
        "four\\\\\\\\  \r\n",
        "tab\t  \r\n",
        "already\\\r\n",
        "last\r\n",
    );
    let expected = concat!(
        "éclair\u{a0}\\\r\n",
        "one\\\\\\\r\n",
        "three\\\\\\\\\\\r\n",
        "four\\\\\\\\\\\r\n",
        "tab\\\r\n",
        "already\\\r\n",
        "last\r\n",
    );
    fs::write(&file, source).unwrap();
    let config = ["--config", BACKSLASH, "--config", "MD009.br-spaces=0"];
    let formatted = rumdl("fmt", &file, &config);
    assert!(formatted.status.success(), "{formatted:?}");
    assert_eq!(fs::read_to_string(file).unwrap(), expected);
    let before = render(source);
    assert_eq!(before.matches("<br").count(), 6);
    assert_eq!(render(expected), before);
}

#[test]
fn md009_backslash_mode_discounts_non_breaks_and_keeps_literal_whitespace() {
    let dir = tempdir().unwrap();
    let file = dir.path().join("doc.md");
    let literal = concat!(
        "`code  \nspan`\n\n",
        "Text <a title=\"long  \ntitle\">link</a>.\n\n",
        "[link](/url \"long  \ntitle\")\n\n",
        "![image](/url \"long  \ntitle\")\n\n",
        "[ref]: /url \"long  \ntitle\"\n\n[ref]\n\n",
        "```text\nraw  \n```\n",
    );
    let source = format!("# Heading  \n\n{literal}\nFinal line  \n");
    let expected = format!("# Heading\n\n{literal}\nFinal line\n");
    fs::write(&file, &source).unwrap();
    let formatted = rumdl("fmt", &file, &["--config", BACKSLASH]);
    assert!(formatted.status.success(), "{formatted:?}");
    assert_eq!(fs::read_to_string(file).unwrap(), expected);
    assert_eq!(render(&expected), render(&source));
}

#[test]
fn md009_backslash_mode_reports_unsupported_mkdocs_without_removing_its_hard_break() {
    let dir = tempdir().unwrap();
    let file = dir.path().join("doc.md");
    let source = "First line  \nSecond line\n";
    fs::write(&file, source).unwrap();
    let config = ["--flavor", "mkdocs", "--config", BACKSLASH];
    let checked = rumdl("check", &file, &config);
    assert_eq!(checked.status.code(), Some(1), "{checked:?}");
    assert!(String::from_utf8_lossy(&checked.stdout).contains("hard-break-style = \"backslash\""));
    let formatted = rumdl("fmt", &file, &config);
    assert!(formatted.status.success(), "{formatted:?}");
    assert_eq!(fs::read_to_string(file).unwrap(), source);
}

#[test]
fn md009_backslash_mode_formats_breaks_in_labels_and_containers() {
    let dir = tempdir().unwrap();
    let file = dir.path().join("doc.md");
    let source = concat!(
        "[soft \nhard  \nlabel](/url \"long  \ntitle\")\n\n",
        "[ref]: /url  \n  \"long  \ntitle\"  \n\n[ref]\n\n",
        "> quote  \n> continued\n\n",
        "- list  \n  continued\n",
    );
    let expected = concat!(
        "[soft\nhard\\\nlabel](/url \"long  \ntitle\")\n\n",
        "[ref]: /url\n  \"long  \ntitle\"\n\n[ref]\n\n",
        "> quote\\\n> continued\n\n",
        "- list\\\n  continued\n",
    );
    fs::write(&file, source).unwrap();
    let formatted = rumdl("fmt", &file, &["--config", BACKSLASH]);
    assert!(formatted.status.success(), "{formatted:?}");
    assert_eq!(fs::read_to_string(file).unwrap(), expected);
    assert_eq!(render(expected), render(source));
}

#[test]
fn md009_backslash_mode_keeps_hard_breaks_that_determine_reference_labels() {
    let dir = tempdir().unwrap();
    let file = dir.path().join("doc.md");
    let references = concat!(
        "[shortcut  \nlink]\n\n",
        "![collapsed  \nimage][]\n\n",
        "[unresolved  \nlabel]\n\n",
        "[other][unresolved  \nlabel]\n\n",
        "[shortcut link]: /shortcut\n",
        "[collapsed image]: /image\n",
        "[unresolved\\ label]: /another\n\n",
    );
    let source = format!("{references}[safe  \nlabel][shortcut link]\n");
    let expected = format!("{references}[safe\\\nlabel][shortcut link]\n");
    fs::write(&file, &source).unwrap();
    let formatted = rumdl("fmt", &file, &["--config", BACKSLASH]);
    assert!(formatted.status.success(), "{formatted:?}");
    let output = fs::read_to_string(file).unwrap();
    assert_eq!(output, expected);
    let rendered = render(&source);
    assert!(rendered.contains("href=\"/shortcut\"") && rendered.contains("src=\"/image\""));
    assert!(!rendered.contains("/another"));
    assert_eq!(render(&output), rendered);
    let diagnostics = String::from_utf8_lossy(&formatted.stdout);
    assert!(
        diagnostics.contains("would change the reference label"),
        "{formatted:?}"
    );
}

#[test]
fn md009_consistent_keeps_breaks_at_the_selected_width() {
    let dir = tempdir().unwrap();
    let file = dir.path().join("breaks.md");
    for width in [0usize, 1, 2, 3] {
        let config = format!("MD009.br-spaces={width}");
        let args = ["--config", CONSISTENT, "--config", &config];
        for source in ["a  \nb\\\nc   \nd\n", "a   \nb\\\nc  \nd\n"] {
            fs::write(&file, source).unwrap();
            let formatted = rumdl("fmt", &file, &args);
            assert!(formatted.status.success(), "{formatted:?}");
            let output = fs::read_to_string(&file).unwrap();
            let spaces = " ".repeat(width.max(2));
            assert_eq!(output, format!("a{spaces}\nb{spaces}\nc{spaces}\nd\n"), "{config}");
            assert_eq!(render(&output), render(source));
            let checked = rumdl("check", &file, &args);
            assert!(checked.status.success(), "{checked:?}");
        }
    }
}

#[test]
fn md009_consistent_uses_the_effective_flavor_in_config_get() {
    let dir = tempdir().unwrap();
    for (flavor, expected) in [("standard", "consistent"), ("mkdocs", "preserve")] {
        fs::write(
            dir.path().join(".rumdl.toml"),
            format!("[global]\nflavor = \"{flavor}\"\n[MD009]\nhard-break-style = \"consistent\"\n"),
        )
        .unwrap();
        let result = Command::new(env!("CARGO_BIN_EXE_rumdl"))
            .current_dir(dir.path())
            .args(["config", "get", "MD009.hard-break-style"])
            .output()
            .unwrap();
        assert!(result.status.success(), "{result:?}");
        let output = String::from_utf8(result.stdout).unwrap();
        assert!(
            output.starts_with(&format!("MD009.hard-break-style = \"{expected}\"")),
            "{output}"
        );
    }
}

#[test]
fn md009_consistent_mode_preserves_rendered_output_in_both_directions() {
    let dir = tempdir().unwrap();
    let config = ["--config", CONSISTENT];

    // Backslash-first direction
    let backslash_file = dir.path().join("backslash.md");
    let backslash_source = "First\\\nSecond  \nThird\\  \nFourth\n";
    let backslash_expected = "First\\\nSecond\\\nThird\\\\\\\nFourth\n";
    fs::write(&backslash_file, backslash_source).unwrap();
    let formatted = rumdl("fmt", &backslash_file, &config);
    assert!(formatted.status.success(), "{formatted:?}");
    let output = fs::read_to_string(&backslash_file).unwrap();
    assert_eq!(output, backslash_expected);
    assert_eq!(render(&output), render(backslash_source));
    let recheck = rumdl("check", &backslash_file, &config);
    assert!(recheck.status.success(), "{recheck:?}");

    // The safe conversion and the literal space are in the same paragraph.
    let spaces_file = dir.path().join("spaces.md");
    let spaces_source = "First  \nSecond\\\nThird \\\nFourth\n";
    let spaces_expected = "First  \nSecond  \nThird \\\nFourth\n";
    fs::write(&spaces_file, spaces_source).unwrap();
    let formatted = rumdl("fmt", &spaces_file, &config);
    assert!(formatted.status.success(), "{formatted:?}");
    let output = fs::read_to_string(&spaces_file).unwrap();
    assert_eq!(output, spaces_expected);
    assert_eq!(render(&output), render(spaces_source));
    let recheck = rumdl("check", &spaces_file, &config);
    assert_eq!(recheck.status.code(), Some(1), "{recheck:?}");
    assert!(
        String::from_utf8_lossy(&recheck.stdout).contains("literal whitespace"),
        "{recheck:?}"
    );
    let again = rumdl("fmt", &spaces_file, &config);
    assert!(again.status.success(), "{again:?}");
    assert_eq!(fs::read_to_string(&spaces_file).unwrap(), output);

    // Spaces-first direction withholds fixes that would change block structure
    let block_file = dir.path().join("block.md");
    let block_source = "a  \n---\\\nb\n\na  \n\\\nb\n";
    fs::write(&block_file, block_source).unwrap();
    let formatted = rumdl("fmt", &block_file, &config);
    assert!(formatted.status.success(), "{formatted:?}");
    let output = fs::read_to_string(&block_file).unwrap();
    assert_eq!(output, block_source);
    assert_eq!(render(&output), render(block_source));
}
