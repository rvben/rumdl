//! A config file value that rumdl cannot use is dropped, and the run goes on as
//! if the setting were absent. These tests check that the run says so.

use std::fs;
use std::process::{Command, Output};
use tempfile::tempdir;

/// Runs rumdl on `doc.md` beside the given config file. `RUST_LOG` is removed, so
/// only what every user sees counts.
fn run(command: &str, extra: &[&str], config_name: &str, config: &str, doc: &str) -> (Output, String) {
    let dir = tempdir().unwrap();
    fs::write(dir.path().join(config_name), config).unwrap();
    fs::write(dir.path().join("doc.md"), doc).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
        .current_dir(dir.path())
        .env_remove("RUST_LOG")
        .args([command, "--no-cache"])
        .args(extra)
        .arg("doc.md")
        .output()
        .unwrap();
    let doc = fs::read_to_string(dir.path().join("doc.md")).unwrap();
    (output, doc)
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// `(rumdl.toml, pyproject.toml, text that names the problem)`
const UNUSABLE: &[(&str, &str, &[&str])] = &[
    (
        "[global]\nflavor = \"mkdoks\"\n",
        "[tool.rumdl.global]\nflavor = \"mkdoks\"\n",
        &["'flavor'", "'mkdoks'", "Valid values: standard, mkdocs"],
    ),
    (
        "[global.flavor]\nname = \"mkdocs\"\n",
        "[tool.rumdl.global.flavor]\nname = \"mkdocs\"\n",
        &["'flavor'", "found table"],
    ),
    (
        "line-length = \"bogus\"\n",
        "[tool.rumdl]\nline-length = \"bogus\"\n",
        &["Expected integer", "'line-length'", "found string"],
    ),
    (
        "[global]\ndisable = \"MD013\"\n",
        "[tool.rumdl]\ndisable = \"MD013\"\n",
        &["Expected array", "'disable'", "found string"],
    ),
    (
        "[per-file-flavor]\n\"*.md\" = \"mkdoks\"\n",
        "[tool.rumdl.per-file-flavor]\n\"*.md\" = \"mkdoks\"\n",
        &["Invalid flavor 'mkdoks'", "'*.md'", "Valid values: standard, mkdocs"],
    ),
    (
        "[per-file-flavor]\n\"*.md\" = 3\n",
        "[tool.rumdl.per-file-flavor]\n\"*.md\" = 3\n",
        &["Expected string", "per-file-flavor", "'*.md'", "found integer"],
    ),
    (
        "[per-file-ignores]\n\"*.md\" = \"MD013\"\n",
        "[tool.rumdl.per-file-ignores]\n\"*.md\" = \"MD013\"\n",
        &["Expected array", "per-file-ignores", "'*.md'", "found string"],
    ),
    (
        "[per-file-ignores]\n\"[oops\" = [\"MD013\"]\n",
        "[tool.rumdl.per-file-ignores]\n\"[oops\" = [\"MD013\"]\n",
        &["Invalid glob pattern in per-file-ignores", "[oops"],
    ),
    (
        "[per-file-flavor]\n\"[oops\" = \"mkdocs\"\n",
        "[tool.rumdl.per-file-flavor]\n\"[oops\" = \"mkdocs\"\n",
        &["Invalid glob pattern in per-file-flavor", "[oops"],
    ),
    (
        "[MD013]\nseverity = \"fatal\"\n",
        "[tool.rumdl.MD013]\nseverity = \"fatal\"\n",
        &["Invalid severity 'fatal'", "MD013", "error, warning, info"],
    ),
    (
        "[MD013]\nseverity = 3\n",
        "[tool.rumdl.MD013]\nseverity = 3\n",
        &["Expected string for severity", "MD013", "found integer"],
    ),
    (
        "MD013 = 3\n",
        "[tool.rumdl]\nMD013 = 3\n",
        &["Expected", "table", "MD013"],
    ),
    (
        "[rules]\nMD013 = 3\n",
        "[tool.rumdl.rules]\nMD013 = 3\n",
        &["Expected table for rule 'MD013'", "rules] section", "found integer"],
    ),
    (
        "global = 3\n",
        "[tool.rumdl]\nglobal = 3\n",
        &["Expected a [", "global] section", "found integer"],
    ),
    (
        "per-file-ignores = 3\n",
        "[tool.rumdl]\nper-file-ignores = 3\n",
        &["Expected a [", "per-file-ignores] section", "found integer"],
    ),
    (
        "per-file-flavor = 3\n",
        "[tool.rumdl]\nper_file_flavor = 3\n",
        &["Expected a [", "] section", "found integer"],
    ),
    (
        "rules = 3\n",
        "[tool.rumdl]\nrules = 3\n",
        &["Expected a [", "rules] section", "found integer"],
    ),
    (
        "disable = [\"MD013\", 3]\n",
        "[tool.rumdl]\ndisable = [\"MD013\", 3]\n",
        &["Expected only strings", "'disable'", "found integer"],
    ),
    (
        "[per-file-ignores]\n\"*.md\" = [\"MD013\", 3]\n",
        "[tool.rumdl.per-file-ignores]\n\"*.md\" = [\"MD013\", 3]\n",
        &["Expected", "per-file-ignores pattern '*.md'", "integer"],
    ),
];

/// An inline table is a section in `pyproject.toml` and is not read in `.rumdl.toml`.
#[test]
fn an_inline_table_section_is_reported_where_it_is_not_read() {
    for section in [
        "global",
        "per-file-ignores",
        "per-file-flavor",
        "code-block-tools",
        "rules",
    ] {
        let line = format!("{section} = {{}}\n");
        let (output, _) = run("check", &[], ".rumdl.toml", &line, "# Title\n");
        assert_eq!(
            stderr(&output).trim(),
            format!("[config warning] Expected a [{section}] section in .rumdl.toml, found inline table")
        );

        let pyproject = format!("[tool.rumdl]\n{line}");
        let (output, _) = run("check", &[], "pyproject.toml", &pyproject, "# Title\n");
        assert_eq!(stderr(&output), "", "{section}");
    }
}

/// `line-length` names the global setting and is an alias of MD013. As a table it is
/// the rule section, so the global setting has nothing to complain about.
#[test]
fn a_rule_section_that_shares_its_name_with_a_global_key_reports_nothing() {
    let doc = format!("# Title\n\n{}\n", "word ".repeat(18).trim_end());
    for (name, config) in [
        (".rumdl.toml", "[line-length]\nline-length = 100\n"),
        ("pyproject.toml", "[tool.rumdl.line-length]\nline-length = 100\n"),
    ] {
        let (output, _) = run("check", &["--deny-config-warnings"], name, config, &doc);
        assert_eq!(stderr(&output), "", "{name}");
        assert!(
            output.status.success(),
            "{name}: the section sets the limit of 100: {}",
            String::from_utf8_lossy(&output.stdout)
        );
    }
}

#[test]
fn an_unusable_value_is_reported_once_and_by_name() {
    for (rumdl_toml, pyproject, expected) in UNUSABLE {
        for (name, config) in [(".rumdl.toml", rumdl_toml), ("pyproject.toml", pyproject)] {
            let (output, _) = run("check", &[], name, config, "# Title\n");
            let stderr = stderr(&output);
            let warnings: Vec<&str> = stderr.lines().filter(|l| l.contains("[config warning]")).collect();
            assert_eq!(warnings.len(), 1, "{name}: {config}\n{stderr}");
            assert_eq!(stderr.trim().lines().count(), 1, "{name}: {config}\n{stderr}");
            for text in expected.iter().chain([&name]) {
                assert!(warnings[0].contains(text), "{name} should say {text:?}: {stderr}");
            }
            assert!(
                output.status.success(),
                "a warning leaves the exit code alone: {stderr}"
            );
        }
    }
}

/// `enabled` holds true or false. Any other type leaves the rule as it was.
#[test]
fn a_rule_switch_that_is_no_boolean_is_reported() {
    for (name, config) in [
        (".rumdl.toml", "[MD013]\nenabled = \"false\"\n"),
        ("pyproject.toml", "[tool.rumdl.MD013]\nenabled = \"false\"\n"),
    ] {
        let (output, _) = run("check", &[], name, config, "# Title\n");
        assert_eq!(
            stderr(&output).trim(),
            "[config warning] Type mismatch for MD013.enabled: expected boolean, got string"
        );
    }
}

#[test]
fn an_unusable_value_counts_for_deny_config_warnings_and_hides_under_silent() {
    let config = "[global]\nflavor = \"mkdoks\"\n";
    let (denied, _) = run("check", &["--deny-config-warnings"], ".rumdl.toml", config, "# Title\n");
    assert!(!denied.status.success(), "{}", stderr(&denied));

    let (silent, _) = run("check", &["--silent"], ".rumdl.toml", config, "# Title\n");
    assert_eq!(stderr(&silent), "");
}

#[test]
fn a_usable_config_reports_nothing() {
    let config = "[global]\nflavor = \"mkdocs\"\nline-length = 90\n\n[per-file-flavor]\n\"a.md\" = \"MkDocs\"\n\
                  \"b.md\" = \"\"\n\"c.md\" = \"NONE\"\n\n[per-file-ignores]\n\"d.md\" = [\"MD013\"]\n\n\
                  [MD013]\nseverity = \"Info\"\n\n[MD035]\nstyle = \"*****\"\n";
    let (output, _) = run("check", &["--deny-config-warnings"], ".rumdl.toml", config, "# Title\n");
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(stderr(&output), "");
}

/// `fmt` writes the MD035 style into the document, so text that is no divider must
/// never get that far.
#[test]
fn md035_writes_only_a_divider_into_the_document() {
    let doc = "# Title\n\nOne\n\n---\n\nTwo\n\n---\n\nThree\n";
    for style in ["bogus", "dash", "--", "---- ------"] {
        let (output, after) = run(
            "fmt",
            &[],
            ".rumdl.toml",
            &format!("[MD035]\nstyle = \"{style}\"\n"),
            doc,
        );
        let stderr = stderr(&output);
        assert_eq!(after, doc, "{style}");
        assert!(
            stderr.contains("Invalid configuration for rule MD035") && stderr.contains(style),
            "{stderr}"
        );
    }

    let (output, after) = run("fmt", &[], ".rumdl.toml", "[MD035]\nstyle = \"*****\"\n", doc);
    assert_eq!(after, doc.replace("---", "*****"));
    assert_eq!(stderr(&output), "");
}

/// The server resolves the config nearest to each document on its own, after the
/// workspace config, and its log has to name what either one dropped.
#[test]
fn the_server_logs_an_unusable_value_from_a_nested_config() {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::process::Stdio;
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    let dir = tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    fs::create_dir(root.join("sub")).unwrap();
    fs::write(root.join(".rumdl.toml"), "flavor = \"rootbogus\"\n").unwrap();
    fs::write(root.join("sub/.rumdl.toml"), "flavor = \"subbogus\"\n").unwrap();
    fs::write(root.join("sub/doc.md"), "# Title\n").unwrap();

    let mut child = Command::new(env!("CARGO_BIN_EXE_rumdl"))
        .arg("server")
        .current_dir(&root)
        .env("RUST_LOG", "warn")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();

    let (sender, lines) = mpsc::channel();
    let log = BufReader::new(child.stderr.take().unwrap());
    std::thread::spawn(move || {
        for line in log.lines().map_while(Result::ok) {
            if sender.send(line).is_err() {
                break;
            }
        }
    });

    let root_uri = url::Url::from_directory_path(&root).unwrap();
    let doc_uri = url::Url::from_file_path(root.join("sub/doc.md")).unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut send = |message: serde_json::Value| {
        let body = message.to_string();
        write!(stdin, "Content-Length: {}\r\n\r\n{body}", body.len()).unwrap();
        stdin.flush().unwrap();
    };
    send(
        serde_json::json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
            "capabilities": {}, "processId": null, "rootUri": root_uri,
        }}),
    );
    // The server refuses every other message until it has answered `initialize`.
    let mut replies = child.stdout.take().unwrap();
    replies.read_exact(&mut [0]).unwrap();
    std::thread::spawn(move || std::io::copy(&mut replies, &mut std::io::sink()));
    for message in [
        serde_json::json!({"jsonrpc": "2.0", "method": "initialized", "params": {}}),
        serde_json::json!({"jsonrpc": "2.0", "method": "textDocument/didOpen", "params": {
            "textDocument": {"uri": doc_uri, "languageId": "markdown", "version": 1, "text": "# Title\n"},
        }}),
    ] {
        send(message);
    }

    let deadline = Instant::now() + Duration::from_secs(60);
    let mut seen = String::new();
    while !(seen.contains("rootbogus") && seen.contains("subbogus")) {
        let Ok(line) = lines.recv_timeout(deadline.saturating_duration_since(Instant::now())) else {
            break;
        };
        seen.push_str(&line);
        seen.push('\n');
    }
    let _ = child.kill();
    let _ = child.wait();
    assert!(seen.contains("rootbogus") && seen.contains("subbogus"), "{seen}");
}

/// The asset scan reads the config for its flavor, so a flavor it dropped matters.
#[test]
fn the_asset_scan_reports_an_unusable_value() {
    let dir = tempdir().unwrap();
    let config = "[per-file-flavor]\n\"*.md\" = \"mkdoks\"\n";
    fs::create_dir_all(dir.path().join("docs/sub")).unwrap();
    fs::write(dir.path().join("docs/.rumdl.toml"), config).unwrap();
    fs::write(
        dir.path().join("docs/sub/.rumdl.toml"),
        config.replace("mkdoks", "nested"),
    )
    .unwrap();
    fs::write(dir.path().join("docs/index.md"), "# Title\n").unwrap();
    fs::write(dir.path().join("docs/sub/page.md"), "# Title\n").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
        .current_dir(dir.path())
        .env_remove("RUST_LOG")
        .args(["check-assets", "--include", "**/*.png", "docs"])
        .output()
        .unwrap();
    let stderr = stderr(&output);
    assert!(output.status.success(), "{stderr}");
    assert_eq!(stderr.matches("[config warning]").count(), 2, "{stderr}");
    assert!(stderr.contains("'mkdoks'") && stderr.contains("'nested'"), "{stderr}");
}

/// Kills the process it holds, so that a failed assertion leaves none behind.
struct KillOnDrop(std::process::Child);

impl Drop for KillOnDrop {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Watch mode clears the screen before each run, which erases what came before it.
#[test]
fn watch_mode_reports_an_unusable_value_after_clearing_the_screen() {
    use std::time::{Duration, Instant};

    let dir = tempdir().unwrap();
    let config = dir.path().join(".rumdl.toml");
    let log = dir.path().join("log.txt");
    fs::write(&config, "flavor = \"first\"\n").unwrap();
    fs::write(dir.path().join("doc.md"), "# Title\n").unwrap();
    // One file for both streams keeps their order.
    let sink = fs::File::create(&log).unwrap();
    let _child = KillOnDrop(
        Command::new(env!("CARGO_BIN_EXE_rumdl"))
            .current_dir(dir.path())
            .env_remove("RUST_LOG")
            .args(["check", "--watch", "--no-cache", "doc.md"])
            .stdout(sink.try_clone().unwrap())
            .stderr(sink)
            .spawn()
            .unwrap(),
    );

    // What the last run left on the screen, once it says `text`. The config is
    // written again while waiting, because a write can come before the watcher.
    let screen_with = |text: &str, value: Option<&str>| {
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            if let Some(value) = value {
                fs::write(&config, value).unwrap();
            }
            std::thread::sleep(Duration::from_millis(500));
            let all = String::from_utf8_lossy(&fs::read(&log).unwrap()).into_owned();
            let screen = all.rsplit("\x1b[2J").next().unwrap();
            if screen.contains(text) {
                return screen.to_string();
            }
            assert!(Instant::now() < deadline, "no {text:?} on the screen: {all}");
        }
    };
    assert!(screen_with("Watching for file changes", None).contains("'first'"));
    let screen = screen_with("'second'", Some("flavor = \"second\"\n"));
    assert!(!screen.contains("'first'"), "{screen}");
}
