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
fn md064_preserves_code_for_readers_without_math() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("doc.md");
    let input = "> - $x `a  b` y$ end  prose\n\n$x`a$  b` end  prose\n";
    let before = code_texts(input);
    assert_eq!(before, ["a  b", "a$  b"]);
    fs::write(&path, input).unwrap();
    for _ in 0..2 {
        let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
            .args(["check", "--fix", "--no-cache", "--isolated", "--enable", "MD064"])
            .arg(&path)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        let fixed = fs::read_to_string(&path).unwrap();
        assert_eq!(code_texts(&fixed), before);
        assert_eq!(fixed, input.replace("end  prose", "end prose"));
    }
}
