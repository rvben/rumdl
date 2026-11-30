//! Shared helpers for the ExDoc fixture tests (issue #1023).
//!
//! Documents go to `rumdl` on stdin and results come back on stdout, so nothing
//! is written to disk. Every call checks the exit status first: `check` and
//! `fmt` exit 0 or 1 when they ran, and anything else (a crash, a usage error)
//! fails the test instead of reading as "no diagnostics" or "unchanged output".

use serde_json::Value;
use std::io::Write;
use std::process::{Command, Output, Stdio};

/// How MD001 is configured for a run.
#[derive(Clone, Copy, Debug)]
pub enum Mode {
    /// Built-in defaults: `exdoc-headings` is off.
    Default,
    /// `MD001.exdoc-headings = true`.
    ExDoc,
}

pub const MODES: [Mode; 2] = [Mode::Default, Mode::ExDoc];

impl Mode {
    fn args(self) -> &'static [&'static str] {
        match self {
            Mode::Default => &[],
            Mode::ExDoc => &["--config", "MD001.exdoc-headings=true"],
        }
    }
}

/// Run `rumdl <subcommand> --isolated <args> <mode args> -` with `input` on stdin.
fn run(subcommand: &str, args: &[&str], mode: Mode, input: &str) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_rumdl"))
        .args([subcommand, "--no-cache", "--isolated"])
        .args(args)
        .args(mode.args())
        .arg("-")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("rumdl starts");
    child
        .stdin
        .take()
        .expect("stdin is piped")
        .write_all(input.as_bytes())
        .expect("rumdl reads stdin");
    let output = child.wait_with_output().expect("rumdl finishes");

    assert!(
        matches!(output.status.code(), Some(0 | 1)),
        "rumdl {subcommand} exited with {:?}\nstderr:\n{}",
        output.status.code(),
        String::from_utf8_lossy(&output.stderr)
    );
    output
}

/// Lines MD001 reports for `input`, from the JSON diagnostics.
pub fn md001_lines(input: &str, mode: Mode) -> Vec<usize> {
    rule_lines(input, mode, "MD001")
}

/// Lines reported by the selected rule.
pub fn rule_lines(input: &str, mode: Mode, rule: &str) -> Vec<usize> {
    let output = run("check", &["--enable", rule, "--output-format", "json"], mode, input);
    let stdout = String::from_utf8(output.stdout).expect("stdout is UTF-8");
    let diagnostics: Value = serde_json::from_str(&stdout).unwrap_or_else(|e| panic!("not JSON ({e}):\n{stdout}"));
    diagnostics
        .as_array()
        .unwrap_or_else(|| panic!("diagnostics are not an array:\n{stdout}"))
        .iter()
        .filter(|d| d["rule"] == rule)
        .map(|d| d["line"].as_u64().expect("diagnostic has a line") as usize)
        .collect()
}

/// `input` as `rumdl fmt` leaves it, with `args` choosing the rules.
pub fn format(input: &str, mode: Mode, args: &[&str]) -> String {
    let output = run("fmt", args, mode, input);
    String::from_utf8(output.stdout).expect("stdout is UTF-8")
}

/// `input` formatted by MD001 alone.
pub fn format_md001(input: &str, mode: Mode) -> String {
    format(input, mode, &["--enable", "MD001"])
}

/// The 1-based line holding `needle`; exactly one line must contain it.
pub fn line_of(text: &str, needle: &str) -> usize {
    let mut found = text
        .lines()
        .enumerate()
        .filter(|(_, line)| line.contains(needle))
        .map(|(index, _)| index + 1);
    let line = found.next().unwrap_or_else(|| panic!("no line contains {needle:?}"));
    assert!(found.next().is_none(), "more than one line contains {needle:?}");
    line
}

/// The lines that carry content, which is all a tabset depends on.
pub fn non_blank_lines(text: &str) -> Vec<&str> {
    text.lines().filter(|line| !line.trim().is_empty()).collect()
}
