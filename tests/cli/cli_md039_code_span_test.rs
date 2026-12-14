use pulldown_cmark::{Event, LinkType, Parser, Tag};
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
fn md039_preserves_destinations_and_quoted_label_text() {
    fn inline_targets(content: &str) -> Vec<String> {
        let options = rumdl_lib::utils::rumdl_parser_options_for(content);
        Parser::new_ext(content, options)
            .filter_map(|event| match event {
                Event::Start(
                    Tag::Link {
                        link_type: LinkType::Inline,
                        dest_url,
                        ..
                    }
                    | Tag::Image {
                        link_type: LinkType::Inline,
                        dest_url,
                        ..
                    },
                ) => Some(dest_url.into_string()),
                _ => None,
            })
            .collect()
    }

    let dir = tempdir().unwrap();
    let path = dir.path().join("doc.md");
    for example in ["> ![\n> alt ](u)", "[ [alt] ](u)", "![ foo $ ](u) x$"] {
        let input = format!("{example}\n\n[ ok ](v)\n");
        let expected = input.replace("[ ok ]", "[ok]");
        assert_eq!(inline_targets(&input), ["u", "v"]);
        for args in [&["fmt"][..], &["check", "--fix"][..]] {
            fs::write(&path, &input).unwrap();
            for _ in 0..2 {
                let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
                    .args(args)
                    .args(["--no-cache", "--isolated", "--enable", "MD039"])
                    .arg(&path)
                    .output()
                    .unwrap();
                let fixed = fs::read_to_string(&path).unwrap();
                assert_eq!(inline_targets(&fixed), ["u", "v"], "{input:?}");
                assert_eq!(fixed, expected);
                if args[0] == "check" {
                    assert_eq!(output.status.code(), Some(1), "{output:?}");
                    assert!(String::from_utf8_lossy(&output.stdout).contains("[MD039]"));
                } else {
                    assert!(output.status.success(), "{output:?}");
                }
            }
        }
    }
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
