use pulldown_cmark::{Event, Parser};
use std::fs;
use std::process::Command;
use tempfile::tempdir;

fn code_texts(content: &str) -> Vec<String> {
    Parser::new(content)
        .filter_map(|event| match event {
            Event::Code(text) => Some(text.into_string()),
            _ => None,
        })
        .collect()
}

#[test]
fn md039_preserves_literal_labels_for_readers_without_math() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("doc.md");
    let input = "> - $x`a$ [ label ](u) ![ alt ](i)`\n\n[ `real` ](v) and ![ a ` ]` b ](p)\n";
    let before = code_texts(input);
    assert_eq!(before, ["a$ [ label ](u) ![ alt ](i)", "real", " ]"]);
    fs::write(&path, input).unwrap();
    for _ in 0..2 {
        let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
            .args(["check", "--fix", "--no-cache", "--isolated", "--enable", "MD039"])
            .arg(&path)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        let fixed = fs::read_to_string(&path).unwrap();
        assert_eq!(code_texts(&fixed), before);
        assert_eq!(
            fixed,
            "> - $x`a$ [ label ](u) ![ alt ](i)`\n\n[`real`](v) and ![ a ` ]` b ](p)\n"
        );
    }
}
