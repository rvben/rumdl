//! MD102 (`link-boundaries`) through the binary on a temporary workspace.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const BOUNDARY: &str = r#"
[[MD102.boundaries]]
source = ["docs/user/**"]
deny = ["specs/**"]
reason = "user docs must not reference specs"
"#;

const ENABLE: &str = "[global]\nextend-enable = [\"MD102\"]\n";

struct Run {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

impl From<std::process::Output> for Run {
    fn from(output: std::process::Output) -> Self {
        Self {
            code: output.status.code(),
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        }
    }
}

impl Run {
    /// The MD102 lines of stdout, with the path prefix `prefix` removed.
    fn md102(&self, prefix: &str) -> Vec<String> {
        let mut lines: Vec<String> = self
            .stdout
            .lines()
            .filter(|line| line.contains("[MD102]"))
            .map(|line| line.strip_prefix(prefix).unwrap_or(line).to_string())
            .collect();
        lines.sort();
        lines
    }
}

/// Runs `rumdl check --no-cache <args>` in `cwd`.
fn check(cwd: &Path, args: &[&str]) -> Run {
    rumdl(cwd, &[&["check", "--no-cache"], args].concat())
}

fn workspace_command(cwd: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_rumdl"));
    command
        .current_dir(cwd)
        .env("RUMDL_CACHE_DIR", cwd.join(".rumdl_cache"));
    command
}

/// Runs `rumdl <args>` in `cwd`, with the cache in `cwd`.
fn rumdl(cwd: &Path, args: &[&str]) -> Run {
    workspace_command(cwd)
        .args(args)
        .output()
        .expect("failed to execute rumdl")
        .into()
}

/// Runs `rumdl check --no-cache <args>` in `cwd` with `input` on stdin.
fn check_stdin(cwd: &Path, args: &[&str], input: &[u8]) -> Run {
    let mut child = Command::new(env!("CARGO_BIN_EXE_rumdl"))
        .current_dir(cwd)
        .args([&["check", "--no-cache"], args].concat())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("failed to execute rumdl");
    child.stdin.take().unwrap().write_all(input).unwrap();
    child.wait_with_output().unwrap().into()
}

/// A `--stdin-batch` input: each path and content NUL-terminated.
fn batch(entries: &[(&str, &str)]) -> Vec<u8> {
    let mut input = Vec::new();
    for (path, content) in entries {
        for part in [path, content] {
            input.extend_from_slice(part.as_bytes());
            input.push(0);
        }
    }
    input
}

/// Writes `files` (path, content) under `root`.
fn write(root: &Path, files: &[(&str, &str)]) {
    for (path, content) in files {
        let path = root.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }
}

/// A temporary directory that holds the workspace `ws/`, with `.git` and
/// `.rumdl.toml` in the workspace. Returns the directory and the workspace.
fn workspace(config: &str, files: &[(&str, &str)]) -> (tempfile::TempDir, PathBuf) {
    let temp = tempfile::tempdir().unwrap();
    let ws = temp.path().canonicalize().unwrap().join("ws");
    fs::create_dir_all(ws.join(".git")).unwrap();
    write(&ws, &[(".rumdl.toml", config)]);
    write(&ws, files);
    (temp, ws)
}

#[test]
fn is_opt_in_and_reports_a_crossing_with_its_reason() {
    let files = [
        ("specs/sync/spec.md", "# Spec\n"),
        (
            "docs/user/install.md",
            "# Install\n\nSee [spec](../../specs/sync/spec.md).\n",
        ),
    ];

    let (_temp, ws) = workspace(BOUNDARY, &files);
    let run = check(&ws, &["."]);
    assert_eq!(run.code, Some(0), "{}{}", run.stdout, run.stderr);
    assert!(run.md102("").is_empty(), "{}", run.stdout);

    let (_temp, ws) = workspace(&format!("{ENABLE}{BOUNDARY}"), &files);
    let run = check(&ws, &["."]);
    assert_eq!(run.code, Some(1), "{}{}", run.stdout, run.stderr);
    assert_eq!(
        run.md102(""),
        [
            "docs/user/install.md:3:12: [MD102] Link to 'specs/sync/spec.md' crosses boundary 'specs/**': user docs must not reference specs"
        ]
    );
    assert_eq!(run.stderr, "");
}

#[test]
fn is_quiet_when_enabled_without_boundaries() {
    let (_temp, ws) = workspace(
        ENABLE,
        &[
            ("specs/s.md", "# Spec\n"),
            ("docs/user/a.md", "# A\n\n[s](../../specs/s.md)\n"),
        ],
    );

    let run = check(&ws, &["."]);

    assert_eq!(run.code, Some(0), "{}{}", run.stdout, run.stderr);
    assert_eq!(run.stderr, "");
}

#[test]
fn globs_anchor_at_the_project_root_of_the_config() {
    // `.git` is above the config, so the project root is the parent of `ws/`.
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    fs::create_dir(root.join(".git")).unwrap();
    let ws = root.join("ws");
    let content = "# A\n\n[s](../../specs/s.md)\n";
    write(&ws, &[("specs/s.md", "# Spec\n"), ("docs/user/a.md", content)]);

    for (source, crosses) in [("docs/user/**", false), ("ws/docs/user/**", true)] {
        write(
            &ws,
            &[(
                ".rumdl.toml",
                &format!("{ENABLE}[[MD102.boundaries]]\nsource = [\"{source}\"]\ndeny = [\"ws/specs/**\"]\n"),
            )],
        );
        let run = check(&ws, &["docs"]);
        assert_eq!(
            run.md102(""),
            if crosses {
                vec![
                    "ws/docs/user/a.md:3:5: [MD102] Link to 'ws/specs/s.md' crosses boundary 'ws/specs/**'".to_string(),
                ]
            } else {
                vec![]
            },
            "{source}"
        );
    }
}

#[cfg(unix)]
#[test]
fn gives_the_same_result_from_the_workspace_and_from_its_parent() {
    let temp = tempfile::tempdir().unwrap();
    let ws = temp.path().canonicalize().unwrap().join("ws");
    let config = format!(
        "{ENABLE}{BOUNDARY}\n[MD057]\nsearch-paths = [{}]\n",
        toml::Value::String(ws.join("specs").join("searched").display().to_string())
    );
    fs::create_dir_all(ws.join(".git")).unwrap();
    write(
        &ws,
        &[
            (".rumdl.toml", &config),
            ("specs/s.md", "# Spec\n"),
            ("specs/searched/found.md", "# Found\n"),
            (
                "docs/user/a.md",
                "# A\n\n[relative](../../specs/s.md)\n\n[dots](../../specs/../specs/./s.md)\n\n[alias](alias/s.md)\n\n[searched](found.md)\n",
            ),
        ],
    );
    std::os::unix::fs::symlink(ws.join("specs"), ws.join("docs/user/alias")).unwrap();
    let reason = "crosses boundary 'specs/**': user docs must not reference specs";
    let expected = [
        format!("docs/user/a.md:3:12: [MD102] Link to 'specs/s.md' {reason}"),
        format!("docs/user/a.md:5:8: [MD102] Link to 'specs/s.md' {reason}"),
        format!("docs/user/a.md:7:9: [MD102] Link to 'specs/s.md' {reason}"),
        format!("docs/user/a.md:9:12: [MD102] Link to 'specs/searched/found.md' {reason}"),
    ];

    let from_workspace = check(&ws, &["docs"]);
    let from_parent = check(ws.parent().unwrap(), &["ws/docs"]);

    assert_eq!(from_workspace.md102(""), expected, "{}", from_workspace.stderr);
    assert_eq!(from_parent.md102("ws/"), expected, "{}", from_parent.stderr);
}

/// MD057 takes a relative search path from the project root that it finds
/// from the working directory. From the parent of the workspace that is the
/// parent, so the target is missing there and MD102 skips the link.
#[test]
fn a_relative_search_path_follows_the_project_root_of_the_run() {
    let config = format!("{ENABLE}{BOUNDARY}\n[MD057]\nsearch-paths = [\"specs\"]\n");
    let (_temp, ws) = workspace(
        &config,
        &[
            ("specs/found.md", "# Found\n"),
            ("docs/user/a.md", "# A\n\n[searched](found.md)\n"),
        ],
    );

    let from_workspace = check(&ws, &["docs"]);
    let from_parent = check(ws.parent().unwrap(), &["ws/docs"]);

    assert_eq!(
        from_workspace.md102(""),
        [
            "docs/user/a.md:3:12: [MD102] Link to 'specs/found.md' crosses boundary 'specs/**': user docs must not reference specs"
        ]
    );
    assert!(from_parent.md102("ws/").is_empty(), "{}", from_parent.stdout);
}

#[test]
fn checks_comment_and_frontmatter_links_when_mdzerofiveseven_is_disabled() {
    let config = format!(
        "[global]\nextend-enable = [\"MD102\"]\ndisable = [\"MD057\"]\n{BOUNDARY}\n[MD057]\nhtml-comments = true\ncheck-frontmatter = true\n"
    );
    let (_temp, ws) = workspace(
        &config,
        &[
            ("specs/s.md", "# Spec\n"),
            ("docs/user/comment.md", "# Comment\n\n<!-- [s](../../specs/s.md) -->\n"),
            ("docs/user/front.md", "---\nrelated: ../../specs/s.md\n---\n\n# Front\n"),
        ],
    );

    let run = check(&ws, &["docs"]);

    let reason = "crosses boundary 'specs/**': user docs must not reference specs";
    assert_eq!(
        run.md102(""),
        [
            format!("docs/user/comment.md:3:10: [MD102] Link to 'specs/s.md' {reason}"),
            format!("docs/user/front.md:2:10: [MD102] Link to 'specs/s.md' {reason}"),
        ]
    );
    assert!(!run.stdout.contains("[MD057]"), "{}", run.stdout);
}

/// With MD057 disabled and its toggles at their defaults (off), links in HTML
/// comments and front matter stay out of the check.
#[test]
fn skips_comment_and_frontmatter_links_by_default_when_mdzerofiveseven_is_disabled() {
    let config = format!("[global]\nextend-enable = [\"MD102\"]\ndisable = [\"MD057\"]\n{BOUNDARY}");
    let (_temp, ws) = workspace(
        &config,
        &[
            ("specs/s.md", "# Spec\n"),
            ("docs/user/comment.md", "# Comment\n\n<!-- [s](../../specs/s.md) -->\n"),
            ("docs/user/front.md", "---\nrelated: ../../specs/s.md\n---\n\n# Front\n"),
            ("docs/user/link.md", "# Link\n\n[s](../../specs/s.md)\n"),
        ],
    );

    let run = check(&ws, &["docs"]);

    assert_eq!(
        run.md102(""),
        [
            "docs/user/link.md:3:5: [MD102] Link to 'specs/s.md' crosses boundary 'specs/**': user docs must not reference specs"
        ],
        "{}",
        run.stderr
    );
}

/// A root-relative link that an MD057 root resolves to a file outside the
/// project root is skipped. This applies to an absolute root and to a
/// relative root that leaves the workspace.
#[test]
fn skips_a_target_that_an_mdzerofiveseven_root_puts_outside_the_project_root() {
    let boundary = "[[MD102.boundaries]]\nsource = [\"docs/**\"]\ndeny = [\"**\"]\n";
    let config =
        |roots: &str| format!("{ENABLE}{boundary}\n[MD057]\nabsolute-links = \"relative-to-roots\"\nroots = {roots}\n");
    let (_temp, ws) = workspace(
        &config(r#"[".", "../other"]"#),
        &[
            ("specs/s.md", "# Spec\n"),
            ("docs/a.md", "# A\n\n[in](/specs/s.md) [out](/specs/o.md)\n"),
        ],
    );
    let other = ws.parent().unwrap().join("other");
    write(&other, &[("specs/o.md", "# Outside\n")]);
    let expected = ["docs/a.md:3:6: [MD102] Link to 'specs/s.md' crosses boundary '**'"];

    let relative = check(&ws, &["docs"]);
    write(
        &ws,
        &[(
            ".rumdl.toml",
            &config(&format!(
                "[{:?}, {:?}]",
                ws.display().to_string(),
                other.display().to_string()
            )),
        )],
    );
    let absolute = check(&ws, &["docs"]);

    // MD057 finds both targets, so the outside target is not a missing one.
    for run in [&relative, &absolute] {
        assert_eq!(run.md102(""), expected, "{}", run.stderr);
        assert!(!run.stdout.contains("[MD057]"), "{}", run.stdout);
    }
}

#[test]
fn reports_a_config_error_in_every_checked_file_and_applies_the_other_boundaries() {
    let config = format!("{ENABLE}{BOUNDARY}\n[[MD102.boundaries]]\nsource = [\"docs/**\"]\ndeny = [\"/abs/**\"]\n");
    let (_temp, ws) = workspace(
        &config,
        &[
            ("specs/s.md", "# Spec\n"),
            ("docs/user/a.md", "# A\n\n[s](../../specs/s.md)\n"),
            ("docs/plain.md", "# Plain\n"),
        ],
    );

    let run = check(&ws, &["docs"]);

    let error = "[MD102] [config error] boundary 2 is not applied: absolute pattern '/abs/**' (patterns are relative to the project root)";
    assert_eq!(
        run.md102(""),
        [
            format!("docs/plain.md:1:1: {error}"),
            format!("docs/user/a.md:1:1: {error}"),
            "docs/user/a.md:3:5: [MD102] Link to 'specs/s.md' crosses boundary 'specs/**': user docs must not reference specs"
                .to_string(),
        ]
    );
    assert_eq!(run.code, Some(1));
}

/// A workspace whose `.rumdl.toml` reaches its MD102 settings through
/// `extends`. The settings have a valid boundary with a reason, and a boundary
/// with an invalid glob.
fn extends_workspace() -> (tempfile::TempDir, PathBuf) {
    let shared = format!(
        "{ENABLE}{BOUNDARY}\n[[MD102.boundaries]]\nsource = [\"docs/[secret-glob\"]\ndeny = [\"internal/**\"]\n"
    );
    workspace(
        "extends = \"shared/md102.toml\"\n",
        &[
            ("shared/md102.toml", &shared),
            ("specs/s.md", "# Spec\n"),
            ("docs/user/a.md", "# A\n\n[s](../../specs/s.md)\n"),
        ],
    )
}

const DIRECT_CONFIG: [&str; 2] = ["--config", "shared/md102.toml"];

/// Asserts that `run` reports the findings of [`extends_workspace`] with the
/// text of the settings withheld.
fn assert_withheld(run: &Run) {
    assert_eq!(
        run.md102(""),
        [
            "docs/user/a.md:1:1: [MD102] [config error] boundary 2 is not applied: invalid glob <withheld>",
            "docs/user/a.md:3:5: [MD102] Link to 'specs/s.md' crosses boundary <withheld>",
        ],
        "{}",
        run.stderr
    );
    for text in ["specs/**", "user docs must not reference specs", "secret-glob"] {
        assert!(
            !run.stdout.contains(text) && !run.stderr.contains(text),
            "the run shows {text:?}:\n{}{}",
            run.stdout,
            run.stderr
        );
    }
}

/// Asserts that `run` reports the findings of [`extends_workspace`] with the
/// text of the settings.
fn assert_quoted(run: &Run) {
    let findings = run.md102("");
    assert_eq!(findings.len(), 2, "{}", run.stdout);
    assert!(
        findings[0].starts_with(
            "docs/user/a.md:1:1: [MD102] [config error] boundary 2 is not applied: invalid glob 'docs/[secret-glob': "
        ),
        "{}",
        findings[0]
    );
    assert_eq!(
        findings[1],
        "docs/user/a.md:3:5: [MD102] Link to 'specs/s.md' crosses boundary 'specs/**': user docs must not reference specs"
    );
}

/// A config reached through `extends` is a file that the project only points
/// at, so its text stays out of the diagnostics. The same boundaries give the
/// same findings, with the deny pattern, the reason and the invalid glob
/// withheld.
#[test]
fn boundaries_through_extends_give_the_same_findings_without_their_text() {
    let (_temp, ws) = extends_workspace();

    let directly = check(&ws, &[&DIRECT_CONFIG[..], &["docs"]].concat());
    let through_extends = check(&ws, &["docs"]);

    assert_quoted(&directly);
    assert_withheld(&through_extends);
    assert_eq!(through_extends.code, directly.code);
}

/// The lint cache keeps the warnings of a run. A run through `extends` does
/// not get the quoted warnings of a direct run of the same settings from the
/// cache, and the reverse.
#[test]
fn the_lint_cache_keeps_the_withheld_and_the_quoted_findings_apart() {
    let (_temp, ws) = extends_workspace();
    let direct_args = [&["check"], &DIRECT_CONFIG[..], &["docs"]].concat();

    assert_quoted(&rumdl(&ws, &direct_args));
    assert_withheld(&rumdl(&ws, &["check", "docs"]));
    assert_quoted(&rumdl(&ws, &direct_args));
}

#[test]
fn an_unknown_key_in_a_boundary_gives_a_config_warning_and_the_boundary_applies() {
    let config =
        format!("{ENABLE}[[MD102.boundaries]]\nsource = [\"docs/**\"]\ndeny = [\"specs/**\"]\nreasn = \"typo\"\n");
    let (_temp, ws) = workspace(
        &config,
        &[("specs/s.md", "# Spec\n"), ("docs/a.md", "# A\n\n[s](../specs/s.md)\n")],
    );

    let run = check(&ws, &["docs"]);

    assert_eq!(
        run.stderr,
        "[config warning] Unknown option for rule MD102: boundaries.reasn (did you mean: reason?)\n"
    );
    assert_eq!(
        run.md102(""),
        ["docs/a.md:3:5: [MD102] Link to 'specs/s.md' crosses boundary 'specs/**'"]
    );
    assert_eq!(run.code, Some(1));
}

#[test]
fn a_per_file_ignored_source_gives_no_warning() {
    let config = format!("{ENABLE}{BOUNDARY}\n[per-file-ignores]\n\"docs/user/ignored.md\" = [\"MD102\"]\n");
    let (_temp, ws) = workspace(
        &config,
        &[
            ("specs/s.md", "# Spec\n"),
            ("docs/user/ignored.md", "# Ignored\n\n[s](../../specs/s.md)\n"),
            ("docs/user/checked.md", "# Checked\n\n[s](../../specs/s.md)\n"),
        ],
    );

    let run = check(&ws, &["docs"]);

    assert_eq!(
        run.md102(""),
        [
            "docs/user/checked.md:3:5: [MD102] Link to 'specs/s.md' crosses boundary 'specs/**': user docs must not reference specs"
        ]
    );
}

/// MD102 alone: MD057 is disabled, so its own fingerprint and index entry
/// play no part in the cache results below.
const MD102_ONLY: &str = "[global]\nextend-enable = [\"MD102\"]\ndisable = [\"MD057\"]\n";

/// Runs `rumdl check --verbose docs` in `ws` with the cache in `ws`.
fn cached_check(ws: &Path) -> Run {
    rumdl(ws, &["check", "--verbose", "docs"])
}

/// The cache result of each file in a verbose run, sorted: `hit <path>` or
/// `miss <path>: <reason>`, with the workspace prefix `ws/` removed.
fn cache_results(run: &Run, ws: &Path) -> Vec<String> {
    let prefix = format!("{}{}", ws.display(), std::path::MAIN_SEPARATOR);
    let mut results: Vec<String> = run
        .stdout
        .lines()
        .filter_map(|line| {
            line.strip_prefix("Cache hit for ")
                .map(|rest| format!("hit {rest}"))
                .or_else(|| line.strip_prefix("Cache miss for ").map(|rest| format!("miss {rest}")))
        })
        .map(|line| line.replacen(&prefix, "", 1).replace(std::path::MAIN_SEPARATOR, "/"))
        .collect();
    results.sort();
    results
}

/// A cold run has no workspace index. One file can write the shared entry
/// before the other looks it up, in which case the second must decline it.
/// Warm runs have both fingerprints, whichever file wrote the entry last.
fn assert_shared_cache_results(ws: &Path, expected: &[&str], check: impl Fn(&Path) -> Run) {
    for run in 1..=3 {
        let result = check(ws);
        assert_eq!(result.code, Some(1), "run {run}: {}", result.stderr);
        assert_eq!(result.md102(""), expected, "run {run}");
        let cache = cache_results(&result, ws);
        assert_eq!(cache.len(), 2, "run {run}: {cache:?}");
        for file in ["docs/dev/a.md", "docs/user/a.md"] {
            let valid = if run == 1 {
                cache
                    .iter()
                    .any(|line| line.starts_with(&format!("miss {file}: no cache entry at ")))
                    || cache.contains(&format!("miss {file}: cross-file dependency state is unavailable"))
            } else {
                cache.contains(&format!("hit {file}"))
                    || cache.contains(&format!("miss {file}: cross-file dependency state changed"))
            };
            assert!(valid, "run {run}: {cache:?}");
        }
        if run == 1 {
            assert!(
                cache.iter().any(|line| line.contains(": no cache entry at ")),
                "{cache:?}"
            );
        } else {
            // The one shared entry cannot match both source paths.
            assert!(
                cache
                    .iter()
                    .any(|line| line.ends_with(": cross-file dependency state changed")),
                "run {run}: {cache:?}"
            );
        }
    }
}

/// Files with the same bytes and the same flavor share one cache entry. MD102
/// hashes the source path into the dependency fingerprint, so a warm run never
/// gives one file the result of the other. Both files are under `docs/`, so
/// they have the same flavor and only the source path tells them apart.
#[test]
fn the_same_bytes_inside_and_outside_source_give_different_results_cold_and_warm() {
    check_inside_and_outside_source(cached_check);
}

#[test]
fn identical_files_validate_the_shared_cache_with_one_worker() {
    check_inside_and_outside_source(|ws| {
        workspace_command(ws)
            .env("RAYON_NUM_THREADS", "1")
            .args(["check", "--verbose", "docs"])
            .output()
            .unwrap()
            .into()
    });
}

fn check_inside_and_outside_source(check: impl Fn(&Path) -> Run) {
    let content = "# A\n\n[s](../../specs/s.md)\n";
    let (_temp, ws) = workspace(
        &format!("{MD102_ONLY}{BOUNDARY}"),
        &[
            ("specs/s.md", "# Spec\n"),
            ("docs/user/a.md", content),
            ("docs/dev/a.md", content),
        ],
    );
    let expected = [
        "docs/user/a.md:3:5: [MD102] Link to 'specs/s.md' crosses boundary 'specs/**': user docs must not reference specs",
    ];

    assert_shared_cache_results(&ws, &expected, check);
}

/// Both files are in the `source` of a boundary, and their link selects the
/// same target. Only the source path tells their fingerprints apart, so a
/// warm run that gave one file the result of the other shows the wrong reason.
#[test]
fn the_same_bytes_in_the_source_of_two_boundaries_give_different_results_cold_and_warm() {
    let content = "# A\n\n[s](../../specs/s.md)\n";
    let config = format!(
        "{MD102_ONLY}{}{}",
        "[[MD102.boundaries]]\nsource = [\"docs/user/**\"]\ndeny = [\"specs/**\"]\nreason = \"user docs\"\n",
        "[[MD102.boundaries]]\nsource = [\"docs/dev/**\"]\ndeny = [\"specs/**\"]\nreason = \"dev docs\"\n",
    );
    let (_temp, ws) = workspace(
        &config,
        &[
            ("specs/s.md", "# Spec\n"),
            ("docs/user/a.md", content),
            ("docs/dev/a.md", content),
        ],
    );
    let expected = [
        "docs/dev/a.md:3:5: [MD102] Link to 'specs/s.md' crosses boundary 'specs/**': dev docs",
        "docs/user/a.md:3:5: [MD102] Link to 'specs/s.md' crosses boundary 'specs/**': user docs",
    ];

    assert_shared_cache_results(&ws, &expected, cached_check);
}

#[test]
fn an_unchanged_workspace_stays_a_cache_hit() {
    let (_temp, ws) = workspace(
        &format!("{MD102_ONLY}{BOUNDARY}"),
        &[
            ("specs/s.md", "# Spec\n"),
            ("docs/user/a.md", "# A\n\n[s](../../specs/s.md)\n"),
            ("docs/user/b.md", "# B\n\n[m](../../specs/missing.md)\n"),
            ("docs/dev/c.md", "# C\n\n[s](../../specs/s.md)\n"),
        ],
    );

    let cold = cached_check(&ws);
    let warm = cached_check(&ws);

    assert_eq!(
        cache_results(&warm, &ws),
        ["hit docs/dev/c.md", "hit docs/user/a.md", "hit docs/user/b.md"]
    );
    assert_eq!(warm.md102(""), cold.md102(""));
    assert_eq!(warm.md102("").len(), 1, "{}", warm.stdout);
}

/// With MD057 enabled, the file's cache state combines the fingerprints of
/// both rules.
#[test]
fn with_mdzerofiveseven_enabled_an_unchanged_workspace_stays_a_cache_hit() {
    let (_temp, ws) = workspace(
        &format!("{ENABLE}{BOUNDARY}"),
        &[
            ("specs/s.md", "# Spec\n"),
            ("docs/user/a.md", "# A\n\n[s](../../specs/s.md)\n"),
            ("docs/user/b.md", "# B\n\n[m](../../specs/missing.md)\n"),
        ],
    );

    let cold = cached_check(&ws);
    let warm = cached_check(&ws);

    assert_eq!(cache_results(&warm, &ws), ["hit docs/user/a.md", "hit docs/user/b.md"]);
    assert_eq!(
        warm.stdout.lines().filter(|line| line.contains("[MD057]")).count(),
        1,
        "{}",
        warm.stdout
    );
    assert_eq!(warm.md102(""), cold.md102(""));
    assert_eq!(warm.md102("").len(), 1, "{}", warm.stdout);

    write(&ws, &[("specs/missing.md", "# Now here\n")]);
    let appeared = cached_check(&ws);
    assert_eq!(
        cache_results(&appeared, &ws),
        [
            "hit docs/user/a.md",
            "miss docs/user/b.md: cross-file dependency state changed"
        ]
    );
    assert_eq!(appeared.md102("").len(), 2, "{}", appeared.stdout);
}

#[test]
fn a_target_that_appears_or_disappears_invalidates_the_cache_entry() {
    let (_temp, ws) = workspace(
        &format!("{MD102_ONLY}{BOUNDARY}"),
        &[("docs/user/a.md", "# A\n\n[s](../../specs/s.md)\n")],
    );
    let crossing = [
        "docs/user/a.md:3:5: [MD102] Link to 'specs/s.md' crosses boundary 'specs/**': user docs must not reference specs",
    ];
    let changed = ["miss docs/user/a.md: cross-file dependency state changed"];

    assert!(cached_check(&ws).md102("").is_empty(), "control: the target is missing");

    write(&ws, &[("specs/s.md", "# Spec\n")]);
    let appeared = cached_check(&ws);
    assert_eq!(appeared.md102(""), crossing);
    assert_eq!(cache_results(&appeared, &ws), changed);

    fs::remove_file(ws.join("specs/s.md")).unwrap();
    let disappeared = cached_check(&ws);
    assert!(disappeared.md102("").is_empty(), "{}", disappeared.stdout);
    assert_eq!(cache_results(&disappeared, &ws), changed);
}

/// MD057 selects `specs/s` when it exists, else `specs/s.md`. Only
/// `specs/s.md` is denied.
#[test]
fn a_target_that_changes_the_selected_file_invalidates_the_cache_entry() {
    let (_temp, ws) = workspace(
        &format!("{MD102_ONLY}[[MD102.boundaries]]\nsource = [\"docs/**\"]\ndeny = [\"specs/s.md\"]\n"),
        &[("specs/s.md", "# Spec\n"), ("docs/a.md", "# A\n\n[s](../specs/s)\n")],
    );
    let crossing = ["docs/a.md:3:5: [MD102] Link to 'specs/s.md' crosses boundary 'specs/s.md'"];

    assert_eq!(
        cached_check(&ws).md102(""),
        crossing,
        "control: the link selects specs/s.md"
    );

    write(&ws, &[("specs/s", "plain file\n")]);
    let selects_other = cached_check(&ws);
    assert!(selects_other.md102("").is_empty(), "{}", selects_other.stdout);
    assert_eq!(
        cache_results(&selects_other, &ws),
        ["miss docs/a.md: cross-file dependency state changed"]
    );

    fs::remove_file(ws.join("specs/s")).unwrap();
    assert_eq!(cached_check(&ws).md102(""), crossing);
}

/// The project config has no boundaries. The document sets them in an inline
/// `rumdl-configure-file` comment, so its cache state must come from them.
#[test]
fn a_target_that_appears_invalidates_the_cache_entry_with_inline_boundaries() {
    let content = concat!(
        r#"<!-- rumdl-configure-file { "MD102": { "boundaries": [ { "source": ["docs/**"], "deny": ["specs/**"] } ] } } -->"#,
        "\n\n# A\n\n[s](../specs/s.md)\n"
    );
    let (_temp, ws) = workspace(MD102_ONLY, &[("docs/a.md", content)]);
    let crossing = ["docs/a.md:5:5: [MD102] Link to 'specs/s.md' crosses boundary 'specs/**'"];

    assert!(cached_check(&ws).md102("").is_empty(), "control: the target is missing");

    write(&ws, &[("specs/s.md", "# Spec\n")]);
    let appeared = cached_check(&ws);
    assert_eq!(appeared.md102(""), crossing, "{}", appeared.stdout);
    assert_eq!(
        cache_results(&appeared, &ws),
        ["miss docs/a.md: cross-file dependency state changed"]
    );

    let unchanged = cached_check(&ws);
    assert_eq!(unchanged.md102(""), crossing);
    assert_eq!(cache_results(&unchanged, &ws), ["hit docs/a.md"]);
}

/// The project config has boundaries, but none of them applies to the
/// source. The inline boundary applies to it, so the cache state must come
/// from the inline boundary.
#[test]
fn inline_boundaries_replace_the_configured_ones_in_the_cache_state() {
    let content = concat!(
        r#"<!-- rumdl-configure-file { "MD102": { "boundaries": [ { "source": ["docs/**"], "deny": ["specs/**"] } ] } } -->"#,
        "\n\n# A\n\n[s](../specs/s.md)\n"
    );
    let (_temp, ws) = workspace(&format!("{MD102_ONLY}{BOUNDARY}"), &[("docs/a.md", content)]);

    assert!(cached_check(&ws).md102("").is_empty(), "control: the target is missing");

    write(&ws, &[("specs/s.md", "# Spec\n")]);
    let appeared = cached_check(&ws);
    assert_eq!(
        appeared.md102(""),
        ["docs/a.md:5:5: [MD102] Link to 'specs/s.md' crosses boundary 'specs/**'"],
        "{}",
        appeared.stdout
    );
}

#[test]
fn stdin_without_a_filename_gives_one_not_evaluated_warning_for_a_document_with_local_links() {
    let (_temp, ws) = workspace(&format!("{ENABLE}{BOUNDARY}"), &[("specs/s.md", "# Spec\n")]);

    let with_links = check_stdin(&ws, &["--stdin"], b"# A\n\n[s](specs/s.md) [t](other.md)\n");
    assert_eq!(
        with_links.md102(""),
        [
            "<stdin>:1:1: [MD102] Link boundaries were not evaluated: the document has no file path, so no project config applies to it. Give the path with --stdin-filename, or save the document in its project"
        ],
        "{}",
        with_links.stderr
    );
    assert_eq!(with_links.code, Some(1));

    let without_links = check_stdin(&ws, &["--stdin"], b"# A\n\n[e](https://example.com/s.md)\n");
    assert!(without_links.md102("").is_empty(), "{}", without_links.stdout);
    assert_eq!(
        without_links.code,
        Some(0),
        "{}{}",
        without_links.stdout,
        without_links.stderr
    );
}

#[test]
fn stdin_with_a_filename_reports_a_crossing_from_the_workspace_and_from_its_parent() {
    // The saved copy has no link: the piped text is what is checked.
    let (_temp, ws) = workspace(
        &format!("{ENABLE}{BOUNDARY}"),
        &[("specs/s.md", "# Spec\n"), ("docs/user/a.md", "# Saved\n")],
    );
    let input = b"# A\n\n[s](../../specs/s.md)\n";
    let expected = |name: &str| {
        vec![format!(
            "{name}:3:5: [MD102] Link to 'specs/s.md' crosses boundary 'specs/**': user docs must not reference specs"
        )]
    };

    let from_workspace = check_stdin(&ws, &["--stdin", "--stdin-filename", "docs/user/a.md"], input);
    let from_parent = check_stdin(
        ws.parent().unwrap(),
        &["--stdin", "--stdin-filename", "ws/docs/user/a.md"],
        input,
    );

    assert_eq!(
        from_workspace.md102(""),
        expected("docs/user/a.md"),
        "{}",
        from_workspace.stderr
    );
    assert_eq!(
        from_parent.md102(""),
        expected("ws/docs/user/a.md"),
        "{}",
        from_parent.stderr
    );
}

/// A target that exists only in the closed-world batch has no canonical path.
/// It is matched by its supplied path, made absolute against the working
/// directory and relative to the project root.
#[test]
fn a_closed_world_batch_checks_a_supplied_only_target_by_its_workspace_path() {
    let (_temp, ws) = workspace(&format!("{ENABLE}{BOUNDARY}"), &[]);
    let source = ("docs/user/a.md", "# A\n\n[s](../../specs/batch.md)\n");
    let args = ["--stdin-batch", "--stdin-batch-closed-world"];

    let with_target = check_stdin(&ws, &args, &batch(&[source, ("specs/batch.md", "# Batch\n")]));
    assert_eq!(
        with_target.md102(""),
        [
            "docs/user/a.md:3:5: [MD102] Link to 'specs/batch.md' crosses boundary 'specs/**': user docs must not reference specs"
        ],
        "{}{}",
        with_target.stdout,
        with_target.stderr
    );
    assert!(
        !ws.join("specs/batch.md").exists(),
        "control: the target is not on disk"
    );

    let without_target = check_stdin(&ws, &args, &batch(&[source]));
    assert!(without_target.md102("").is_empty(), "{}", without_target.stdout);
    assert!(
        without_target
            .stdout
            .contains("[MD057] Relative link '../../specs/batch.md' target not in the supplied document set"),
        "{}",
        without_target.stdout
    );
}

const DOCS_TO_SPECS: &str = "[[MD102.boundaries]]\nsource = [\"docs/**\"]\ndeny = [\"specs/**\"]\n";

/// A directory that only the supplied paths imply is a directory for the
/// globs, as it is for MD057.
#[test]
fn a_closed_world_batch_matches_a_supplied_only_directory_as_a_directory() {
    let (_temp, ws) = workspace(&format!("{ENABLE}{DOCS_TO_SPECS}"), &[]);
    let args = ["--stdin-batch", "--stdin-batch-closed-world"];

    let run = check_stdin(
        &ws,
        &args,
        &batch(&[("docs/a.md", "# A\n\n[dir](../specs/)\n"), ("specs/b.md", "# B\n")]),
    );

    assert_eq!(
        run.md102(""),
        ["docs/a.md:3:7: [MD102] Link to 'specs' crosses boundary 'specs/**'"],
        "{}{}",
        run.stdout,
        run.stderr
    );
    assert!(!ws.join("specs").exists(), "control: the directory is not on disk");
}

/// A target that only the batch supplies is matched by its supplied path. A
/// symlink on disk at the same path does not change it.
#[cfg(unix)]
#[test]
fn a_closed_world_batch_matches_a_supplied_only_target_through_a_disk_symlink_by_its_supplied_path() {
    let (_temp, ws) = workspace(&format!("{ENABLE}{DOCS_TO_SPECS}"), &[("public/p.md", "# P\n")]);
    let args = ["--stdin-batch", "--stdin-batch-closed-world"];
    let input = batch(&[("docs/a.md", "# A\n\n[file](../specs/b.md)\n"), ("specs/b.md", "# B\n")]);
    let expected = ["docs/a.md:3:8: [MD102] Link to 'specs/b.md' crosses boundary 'specs/**'"];

    let without_symlink = check_stdin(&ws, &args, &input);
    std::os::unix::fs::symlink(ws.join("public"), ws.join("specs")).unwrap();
    let with_symlink = check_stdin(&ws, &args, &input);

    assert_eq!(without_symlink.md102(""), expected, "{}", without_symlink.stdout);
    assert_eq!(with_symlink.md102(""), expected, "{}", with_symlink.stdout);
}

/// In an open-world batch, a supplied target that is also on disk is matched
/// by its canonical path, as in a run from disk. A symlink on disk thus does
/// not hide a crossing from the batch run.
#[cfg(unix)]
#[test]
fn an_open_world_batch_matches_a_supplied_target_on_disk_by_its_canonical_path() {
    let doc = "# A\n\n[p](../public/p.md)\n";
    let (_temp, ws) = workspace(
        &format!("{ENABLE}{DOCS_TO_SPECS}"),
        &[("specs/p.md", "# P\n"), ("docs/a.md", doc)],
    );
    std::os::unix::fs::symlink(ws.join("specs"), ws.join("public")).unwrap();
    let expected = ["docs/a.md:3:5: [MD102] Link to 'specs/p.md' crosses boundary 'specs/**'"];

    let disk = check(&ws, &["docs"]);
    let open_world = check_stdin(
        &ws,
        &["--stdin-batch"],
        &batch(&[("docs/a.md", doc), ("public/p.md", "# P\n")]),
    );

    assert_eq!(disk.md102(""), expected, "{}", disk.stdout);
    assert_eq!(
        open_world.md102(""),
        expected,
        "{}{}",
        open_world.stdout,
        open_world.stderr
    );
}

/// In an open-world batch, a supplied target that is not on disk yet is
/// matched through its deepest directory on disk, as a disk run matches it
/// after the save. A disk symlink above the target thus does not hide a
/// crossing.
#[cfg(unix)]
#[test]
fn an_open_world_batch_matches_an_unsaved_target_under_a_disk_symlink_through_the_symlink() {
    let doc = "# A\n\n[n](../public/new.md)\n";
    let (_temp, ws) = workspace(
        &format!("{ENABLE}{DOCS_TO_SPECS}"),
        &[("specs/p.md", "# P\n"), ("docs/a.md", doc)],
    );
    std::os::unix::fs::symlink(ws.join("specs"), ws.join("public")).unwrap();

    let open_world = check_stdin(
        &ws,
        &["--stdin-batch"],
        &batch(&[("docs/a.md", doc), ("public/new.md", "# New\n")]),
    );

    assert_eq!(
        open_world.md102(""),
        ["docs/a.md:3:5: [MD102] Link to 'specs/new.md' crosses boundary 'specs/**'"],
        "{}{}",
        open_world.stdout,
        open_world.stderr
    );
    assert!(!ws.join("specs/new.md").exists(), "control: the target is not on disk");
}

/// In an open-world batch, a directory that only the supplied paths imply is
/// a directory for the globs, as in a closed-world batch.
#[test]
fn an_open_world_batch_matches_a_supplied_only_directory_as_a_directory() {
    let (_temp, ws) = workspace(&format!("{ENABLE}{DOCS_TO_SPECS}"), &[]);

    let run = check_stdin(
        &ws,
        &["--stdin-batch"],
        &batch(&[("docs/a.md", "# A\n\n[dir](../specs/)\n"), ("specs/b.md", "# B\n")]),
    );

    assert_eq!(
        run.md102(""),
        ["docs/a.md:3:7: [MD102] Link to 'specs' crosses boundary 'specs/**'"],
        "{}{}",
        run.stdout,
        run.stderr
    );
    assert!(!ws.join("specs").exists(), "control: the directory is not on disk");
}

/// A disk run follows the symlink of `sub/../s.md` to `s.md` next to the
/// directory that `sub` points to. When the batch supplies `s.md` next to the
/// document, the rule matches that file, the one a browser opens, also when it
/// is on disk.
#[cfg(unix)]
#[test]
fn an_open_world_batch_matches_dot_dot_after_a_symlinked_directory_as_a_browser_reads_it() {
    let doc = "# A\n\n[s](sub/../s.md)\n";
    let (_temp, ws) = workspace(
        &format!("{ENABLE}{DOCS_TO_SPECS}"),
        &[
            ("specs/s.md", "# Spec\n"),
            ("specs/sub/x.md", "# X\n"),
            ("docs/s.md", "# Doc\n"),
            ("docs/a.md", doc),
        ],
    );
    std::os::unix::fs::symlink(ws.join("specs/sub"), ws.join("docs/sub")).unwrap();

    let disk = check(&ws, &["docs"]);
    let open_world = check_stdin(
        &ws,
        &["--stdin-batch"],
        &batch(&[("docs/a.md", doc), ("docs/s.md", "# Doc\n")]),
    );

    assert_eq!(
        disk.md102(""),
        ["docs/a.md:3:5: [MD102] Link to 'specs/s.md' crosses boundary 'specs/**'"],
        "{}",
        disk.stdout
    );
    assert!(
        open_world.md102("").is_empty(),
        "{}{}",
        open_world.stdout,
        open_world.stderr
    );
}

/// Absolute supplied paths can reach the workspace through a symlinked
/// ancestor, as `/var` reaches `/private/var` on macOS. The source and the
/// targets are then matched as for the paths through the workspace itself.
#[cfg(unix)]
#[test]
fn a_closed_world_batch_matches_supplied_targets_through_a_symlinked_ancestor_of_the_workspace() {
    let doc = "# A\n\n[dir](../specs/)\n\n[file](../specs/b.md)\n";
    let (temp, ws) = workspace(&format!("{ENABLE}{DOCS_TO_SPECS}"), &[]);
    let link = temp.path().canonicalize().unwrap().join("link");
    std::os::unix::fs::symlink(&ws, &link).unwrap();
    let expected = [
        "docs/a.md:3:7: [MD102] Link to 'specs' crosses boundary 'specs/**'",
        "docs/a.md:5:8: [MD102] Link to 'specs/b.md' crosses boundary 'specs/**'",
    ];

    for base in [&ws, &link] {
        let source = base.join("docs/a.md");
        let target = base.join("specs/b.md");
        let run = check_stdin(
            &ws,
            &["--stdin-batch", "--stdin-batch-closed-world"],
            &batch(&[(source.to_str().unwrap(), doc), (target.to_str().unwrap(), "# B\n")]),
        );
        let prefix = format!("{}/", base.display());
        assert_eq!(run.md102(&prefix), expected, "{}{}", run.stdout, run.stderr);
    }
}

/// Through a symlinked ancestor of the workspace, the rule follows the
/// symlink only up to the root. The supplied part below the root stays as
/// supplied, so a disk symlink `public -> specs` does not make `public/b.md` a
/// crossing. The link to `specs/c.md` shows that the boundary applies.
#[cfg(unix)]
#[test]
fn a_closed_world_batch_keeps_the_part_below_the_root_as_supplied_through_a_symlinked_ancestor() {
    let doc = "# A\n\n[p](../public/b.md)\n\n[c](../specs/c.md)\n";
    let (temp, ws) = workspace(&format!("{ENABLE}{DOCS_TO_SPECS}"), &[("specs/p.md", "# P\n")]);
    let link = temp.path().canonicalize().unwrap().join("link");
    std::os::unix::fs::symlink(&ws, &link).unwrap();
    std::os::unix::fs::symlink(ws.join("specs"), ws.join("public")).unwrap();
    let expected = ["docs/a.md:5:5: [MD102] Link to 'specs/c.md' crosses boundary 'specs/**'"];

    for base in [&ws, &link] {
        let source = base.join("docs/a.md");
        let public = base.join("public/b.md");
        let specs = base.join("specs/c.md");
        let run = check_stdin(
            &ws,
            &["--stdin-batch", "--stdin-batch-closed-world"],
            &batch(&[
                (source.to_str().unwrap(), doc),
                (public.to_str().unwrap(), "# B\n"),
                (specs.to_str().unwrap(), "# C\n"),
            ]),
        );
        let prefix = format!("{}/", base.display());
        assert_eq!(run.md102(&prefix), expected, "{}{}", run.stdout, run.stderr);
    }
}

/// In a closed-world batch, the source matches the `source` globs by its
/// supplied path, as a target does. A disk symlink at the source directory
/// does not change the result: not to an empty directory, not to a directory
/// at another depth, and not to a directory out of the project root. Each
/// directory is empty: a file `a.md` there makes MD057 resolve the link from
/// that directory, which is a separate limit.
#[cfg(unix)]
#[test]
fn a_closed_world_batch_matches_the_source_by_its_supplied_path_through_a_disk_symlink() {
    let args = ["--stdin-batch", "--stdin-batch-closed-world"];
    let input = batch(&[("docs/a.md", "# A\n\n[spec](../specs/b.md)\n"), ("specs/b.md", "# B\n")]);
    let expected = ["docs/a.md:3:8: [MD102] Link to 'specs/b.md' crosses boundary 'specs/**'"];
    let outside = tempfile::tempdir().unwrap();
    let symlinks: [(&str, Option<PathBuf>); 4] = [
        ("no symlink", None),
        ("docs -> public", Some(PathBuf::from("public"))),
        ("docs -> x/y", Some(PathBuf::from("x/y"))),
        ("docs -> out of the root", Some(outside.path().canonicalize().unwrap())),
    ];

    for (case, symlink) in symlinks {
        let (_temp, ws) = workspace(&format!("{ENABLE}{DOCS_TO_SPECS}"), &[]);
        if let Some(target) = symlink {
            let target = ws.join(target);
            fs::create_dir_all(&target).unwrap();
            std::os::unix::fs::symlink(&target, ws.join("docs")).unwrap();
        }

        let run = check_stdin(&ws, &args, &input);

        assert_eq!(run.md102(""), expected, "{case}: {}{}", run.stdout, run.stderr);
    }
}

/// A run from disk and an open-world batch match the source by its canonical
/// path. Through a disk symlink `docs -> public`, the source `docs/a.md` thus
/// matches `public/**`. A closed-world batch matches the supplied path, which
/// does not match.
#[cfg(unix)]
#[test]
fn an_open_world_batch_matches_the_source_by_its_canonical_path_as_a_disk_run_does() {
    let doc = "# A\n\n[spec](../specs/b.md)\n";
    let config = "[[MD102.boundaries]]\nsource = [\"public/**\"]\ndeny = [\"specs/**\"]\n";
    let (_temp, ws) = workspace(
        &format!("{ENABLE}{config}"),
        &[("public/a.md", doc), ("specs/b.md", "# B\n")],
    );
    std::os::unix::fs::symlink(ws.join("public"), ws.join("docs")).unwrap();
    let input = batch(&[("docs/a.md", doc), ("specs/b.md", "# B\n")]);
    // Both runs show the file by its canonical path.
    let expected = ["public/a.md:3:8: [MD102] Link to 'specs/b.md' crosses boundary 'specs/**'"];

    let disk = check(&ws, &["docs/a.md"]);
    let open_world = check_stdin(&ws, &["--stdin-batch"], &input);
    let closed_world = check_stdin(&ws, &["--stdin-batch", "--stdin-batch-closed-world"], &input);

    assert_eq!(disk.md102(""), expected, "{}{}", disk.stdout, disk.stderr);
    assert_eq!(
        open_world.md102(""),
        expected,
        "{}{}",
        open_world.stdout,
        open_world.stderr
    );
    assert!(
        closed_world.md102("").is_empty(),
        "{}{}",
        closed_world.stdout,
        closed_world.stderr
    );
}

/// Boundaries that the document supplies through `configure-file` are the
/// document's own text, so the rule shows them also when `extends` supplies
/// the configured MD102 settings.
#[test]
fn inline_boundaries_show_their_text_when_the_configured_ones_come_through_extends() {
    let shared = format!("{ENABLE}[[MD102.boundaries]]\nsource = [\"docs/**\"]\ndeny = [\"other/**\"]\n");
    let doc = "<!-- rumdl-configure-file { \"MD102\": { \"boundaries\": [ { \"source\": [\"docs/**\"], \"deny\": [\"specs/**\"], \"reason\": \"inline reason\" } ] } } -->\n\n# A\n\n[f](../specs/b.md)\n";
    let (_temp, ws) = workspace(
        "extends = \"shared/md102.toml\"\n",
        &[
            ("shared/md102.toml", &shared),
            ("specs/b.md", "# B\n"),
            ("docs/a.md", doc),
        ],
    );
    let expected = ["docs/a.md:5:5: [MD102] Link to 'specs/b.md' crosses boundary 'specs/**': inline reason"];

    let through_extends = check(&ws, &["docs"]);
    let directly = check(&ws, &[&DIRECT_CONFIG[..], &["docs"]].concat());

    assert_eq!(through_extends.md102(""), expected, "{}", through_extends.stdout);
    assert_eq!(directly.md102(""), expected, "{}", directly.stdout);
}

/// Markdown linted inside another file is not a document for MD102, as for
/// MD057: no boundary warning and no not-evaluated warning.
#[test]
fn an_embedded_markdown_block_gives_no_warning() {
    let (_temp, ws) = workspace(
        &format!(
            "{ENABLE}{BOUNDARY}\n[code-block-tools]\nenabled = true\n\n[code-block-tools.languages.markdown]\nlint = [\"rumdl\"]\n"
        ),
        &[
            ("specs/s.md", "# Spec\n"),
            (
                "docs/user/a.md",
                "# A\n\n```markdown\n#Heading\n\n[s](../../specs/s.md)\n```\n",
            ),
        ],
    );

    let run = check(&ws, &["docs/user/a.md"]);

    assert!(
        run.stdout.contains("[MD018]"),
        "control: the block is linted\n{}{}",
        run.stdout,
        run.stderr
    );
    assert!(run.md102("").is_empty(), "{}", run.stdout);
}

#[test]
fn a_rust_doc_comment_gives_no_warning() {
    let (_temp, ws) = workspace(
        &format!("{ENABLE}[[MD102.boundaries]]\nsource = [\"**\"]\ndeny = [\"specs/**\"]\n"),
        &[
            ("specs/s.md", "# Spec\n"),
            ("src/lib.rs", "//! #Heading\n//!\n//! See [s](../specs/s.md).\n"),
        ],
    );

    let run = check(&ws, &["src/lib.rs"]);

    assert!(
        run.stdout.contains("[MD018]"),
        "control: the doc comment is linted\n{}{}",
        run.stdout,
        run.stderr
    );
    assert!(run.md102("").is_empty(), "{}", run.stdout);
}

/// No `.git` and no project config: the boundaries come from the user config
/// alone and have no project root. The user config is found through
/// `XDG_CONFIG_HOME`, which Windows does not read.
#[cfg(unix)]
#[test]
fn boundaries_from_a_user_config_alone_give_one_no_project_root_message() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().canonicalize().unwrap();
    write(
        &dir,
        &[
            (".home/.config/rumdl/rumdl.toml", &format!("{ENABLE}{BOUNDARY}")),
            ("specs/s.md", "# Spec\n"),
            ("docs/user/a.md", "# A\n\n[s](../../specs/s.md) [t](../../specs/t.md)\n"),
        ],
    );

    let run: Run = Command::new(env!("CARGO_BIN_EXE_rumdl"))
        .current_dir(&dir)
        .env("HOME", dir.join(".home"))
        .env("XDG_CONFIG_HOME", dir.join(".home/.config"))
        .args(["check", "--no-cache", "docs/user/a.md"])
        .output()
        .expect("failed to execute rumdl")
        .into();

    assert_eq!(
        run.md102(""),
        [
            "docs/user/a.md:1:1: [MD102] Link boundaries were not evaluated: no project config file gives them a project root. Put the boundaries in a .rumdl.toml, pyproject.toml or markdownlint config in the project. Do not use --no-config. Under editorOnly, set configPath to that file"
        ],
        "{}",
        run.stderr
    );
    assert_eq!(run.code, Some(1));
}

/// The project root of a config given with `--config` is the nearest `.git`
/// above the config file. A file outside it gets one message that names it.
#[test]
fn a_source_outside_the_project_root_gives_one_outside_root_message() {
    let (_temp, ws) = workspace(&format!("{ENABLE}{BOUNDARY}"), &[("specs/s.md", "# Spec\n")]);
    let parent = ws.parent().unwrap();
    write(parent, &[("outside/a.md", "# A\n\n[s](../ws/specs/s.md)\n")]);

    let run = check(parent, &["--config", "ws/.rumdl.toml", "outside/a.md"]);

    assert_eq!(
        run.md102(""),
        [format!(
            "outside/a.md:1:1: [MD102] Link boundaries were not evaluated: the file is outside the project root '{}'. Lint it with a .rumdl.toml, pyproject.toml or markdownlint config in its own project",
            ws.display()
        )],
        "{}",
        run.stderr
    );
}

/// A markdownlint config with the boundaries of `source` and `deny`.
fn markdownlint_config(source: &str, deny: &str) -> String {
    format!(r#"{{"MD102": {{"boundaries": [{{"source": ["{source}"], "deny": ["{deny}"]}}]}}}}"#)
}

/// A discovered markdownlint config has no `project_root` (CLI2 semantics).
/// The globs anchor at the nearest `.git` above the config file.
#[test]
fn a_markdownlint_config_next_to_git_anchors_the_globs_at_its_directory() {
    let temp = tempfile::tempdir().unwrap();
    let ws = temp.path().canonicalize().unwrap().join("ws");
    fs::create_dir_all(ws.join(".git")).unwrap();
    write(
        &ws,
        &[
            (".markdownlint.json", &markdownlint_config("docs/user/**", "specs/**")),
            ("specs/s.md", "# Spec\n"),
            ("docs/user/a.md", "# A\n\n[s](../../specs/s.md)\n"),
        ],
    );

    let run = check(&ws, &["--enable", "MD102", "docs/user/a.md"]);

    assert_eq!(
        run.md102(""),
        ["docs/user/a.md:3:5: [MD102] Link to 'specs/s.md' crosses boundary 'specs/**'"],
        "{}",
        run.stderr
    );
}

/// `.git` is above the directory of the markdownlint config. The globs anchor
/// at the `.git` directory, from the config directory and from below it.
#[test]
fn a_markdownlint_config_below_git_anchors_the_globs_at_git_from_every_working_directory() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    fs::create_dir(root.join(".git")).unwrap();
    let ws = root.join("ws");
    write(
        &ws,
        &[
            ("specs/s.md", "# Spec\n"),
            ("docs/user/a.md", "# A\n\n[s](../../specs/s.md)\n"),
        ],
    );
    let crossing = ":3:5: [MD102] Link to 'ws/specs/s.md' crosses boundary 'ws/specs/**'";

    for (source, crosses) in [("docs/user/**", false), ("ws/docs/user/**", true)] {
        write(
            &ws,
            &[(".markdownlint.json", &markdownlint_config(source, "ws/specs/**"))],
        );
        let expected = |path: &str| -> Vec<String> {
            if crosses {
                vec![format!("{path}{crossing}")]
            } else {
                vec![]
            }
        };

        let from_config_dir = check(&ws, &["--enable", "MD102", "docs/user/a.md"]);
        let from_below = check(&ws.join("docs"), &["--enable", "MD102", "user/a.md"]);

        assert_eq!(
            from_config_dir.md102(""),
            expected("docs/user/a.md"),
            "{source}: {}",
            from_config_dir.stderr
        );
        assert_eq!(
            from_below.md102(""),
            expected("user/a.md"),
            "{source}: {}",
            from_below.stderr
        );
    }
}
