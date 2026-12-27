use rumdl_lib::exit_codes::{SUCCESS, VIOLATIONS_FOUND};
use std::fs;
use std::process::Command;

/// Run one fix pass on independent documents with identical settings.
/// Every input gets its own file and the results follow input order.
pub(super) fn fix_files(inputs: &[impl AsRef<str>], extra: &[&str], config: Option<&str>) -> Vec<String> {
    assert!(!inputs.is_empty());
    let dir = tempfile::tempdir().unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_rumdl"));
    command.args(["check", "--no-cache", "--fix"]);
    if let Some(config) = config {
        let path = dir.path().join("rumdl.toml");
        fs::write(&path, config).unwrap();
        command.arg("--config").arg(path);
    } else {
        command.arg("--isolated");
    }
    let paths: Vec<_> = inputs
        .iter()
        .enumerate()
        .map(|(index, input)| {
            let path = dir.path().join(format!("doc{index}.md"));
            fs::write(&path, input.as_ref()).unwrap();
            path
        })
        .collect();
    let output = command.args(extra).args(&paths).output().unwrap();
    // Unfixed lint findings are allowed. A failed invocation is never a clean pass.
    assert!(
        matches!(output.status.code(), Some(SUCCESS | VIOLATIONS_FOUND)),
        "{command:?}: {output:?}"
    );
    paths
        .into_iter()
        .map(|path| fs::read_to_string(path).unwrap())
        .collect()
}

#[test]
fn fixes_every_file_in_input_order_across_unchanged_documents() {
    let inputs = ["a\tb\n", "unchanged\n", "inside\ttab\n", "plain\n", "c\td\n"];
    let fixed = fix_files(&inputs, &["--enable", "MD010"], Some("[MD010]\nspaces-per-tab = 2\n"));
    assert_eq!(fixed, ["a  b\n", "unchanged\n", "inside  tab\n", "plain\n", "c  d\n"]);
}
