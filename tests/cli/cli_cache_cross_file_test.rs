//! Regression tests for cross-file rule suppression (inline disable +
//! per-file-ignores), especially across the lint-cache fast path.
//!
//! When `rumdl` gets a lint-cache hit but the workspace-index cache is absent
//! or stale, it rebuilds the cross-file index via `build_file_index_only`. That
//! rebuild must honor the same suppression the normal lint path applies:
//! inline `<!-- rumdl-disable -->` blocks. Separately, `per-file-ignores` must
//! suppress cross-file rules for the ignored file on every path.
//!
//! MD051 (cross-file link-fragment validation) is the live cross-file rule used
//! to exercise these paths.

use std::fs;
use std::path::Path;
use std::process::Command;

/// Run the rumdl binary in `dir` with `args`, returning combined stdout+stderr.
///
/// Pins `RUMDL_CACHE_DIR` to `dir/.rumdl_cache` so the cache location is
/// deterministic regardless of any ambient `RUMDL_CACHE_DIR` in the test
/// environment (which would otherwise redirect or share the workspace index).
fn run(dir: &Path, args: &[&str]) -> String {
    run_with_status(dir, args).1
}

fn run_with_status(dir: &Path, args: &[&str]) -> (bool, String) {
    let exe = env!("CARGO_BIN_EXE_rumdl");
    let output = Command::new(exe)
        .current_dir(dir)
        .env("RUMDL_CACHE_DIR", dir.join(".rumdl_cache"))
        .args(args)
        .output()
        .expect("failed to execute rumdl");
    let mut combined = String::from_utf8_lossy(&output.stdout).to_string();
    combined.push_str(&String::from_utf8_lossy(&output.stderr));
    (output.status.success(), combined)
}

/// Delete only the workspace-index cache, leaving the lint cache intact, so the
/// next run takes the lint-cache-hit + index-rebuild path.
fn delete_workspace_index(dir: &Path) {
    let path = dir.join(".rumdl_cache").join("workspace_index.bin");
    assert!(
        path.exists(),
        "expected workspace index cache at {} after first run",
        path.display()
    );
    fs::remove_file(&path).expect("failed to remove workspace_index.bin");
}

/// b.md provides a heading anchor; a.md links to a *missing* fragment in b.md,
/// which is what MD051's cross-file check flags.
fn write_target(dir: &Path) {
    fs::write(dir.join("b.md"), "# Target\n\n## Real Heading\n").unwrap();
}

#[test]
fn fixable_all_rechecks_inline_md057_when_the_target_changes() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(
        root.join(".rumdl.toml"),
        "[global]\nenable = [\"MD057\"]\nfixable = [\"all\"]\n",
    )
    .unwrap();
    let source = root.join("a.md");
    let original = "<!-- rumdl-configure-file {\"MD057\":{\"self-referential-links\":true}} -->\n\n[link](a#top)\n";
    fs::write(&source, original).unwrap();
    fs::write(root.join("a"), "other").unwrap();
    let format = || {
        let (success, output) = run_with_status(root, &["fmt", "--silent", "a.md"]);
        assert!(success, "{output}");
        fs::read_to_string(&source).unwrap()
    };
    assert_eq!(format(), original);

    // With no exact match, the extensionless link resolves to a.md itself.
    fs::remove_file(root.join("a")).unwrap();
    let expected = original.replace("a#top", "#top");
    assert_eq!(format(), expected);
    assert_eq!(format(), expected);
}

#[test]
fn md057_cache_misses_when_a_missing_target_appears() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();

    fs::write(dir.join(".rumdl.toml"), "").unwrap();
    fs::write(dir.join("a.md"), "# Source\n\n[link](b.md)\n").unwrap();

    let (first_success, first) = run_with_status(dir, &["check", "a.md", "--enable", "MD057"]);
    assert!(!first_success, "missing target must fail on the first run:\n{first}");
    assert!(first.contains("Relative link 'b.md' does not exist"), "got:\n{first}");

    fs::write(dir.join("b.md"), "# Target\n").unwrap();

    let (second_success, second) = run_with_status(dir, &["check", "a.md", "b.md", "--enable", "MD057"]);
    assert!(
        second_success,
        "creating the target must invalidate the cached MD057 warning:\n{second}"
    );
    assert!(!second.contains("MD057"), "got:\n{second}");
}

#[test]
fn md057_cache_misses_when_an_existing_target_disappears() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();

    fs::write(dir.join(".rumdl.toml"), "").unwrap();
    fs::write(dir.join("a.md"), "# Source\n\n[link](b.md)\n").unwrap();
    fs::write(dir.join("b.md"), "# Target\n").unwrap();

    let (first_success, first) = run_with_status(dir, &["check", "a.md", "b.md", "--enable", "MD057"]);
    assert!(first_success, "existing target must pass on the first run:\n{first}");

    fs::remove_file(dir.join("b.md")).unwrap();

    let (second_success, second) = run_with_status(dir, &["check", "a.md", "--enable", "MD057"]);
    assert!(!second_success, "removing the target must invalidate the cached pass");
    assert!(second.contains("Relative link 'b.md' does not exist"), "got:\n{second}");
}

#[test]
fn md057_file_without_relative_links_keeps_hitting_the_cache() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();

    fs::write(dir.join(".rumdl.toml"), "").unwrap();
    fs::write(dir.join("a.md"), "# Source\n").unwrap();

    let (first_success, first) = run_with_status(dir, &["check", "a.md", "--enable", "MD057"]);
    assert!(first_success, "first run must populate a clean cache entry:\n{first}");

    let (second_success, second) = run_with_status(dir, &["check", "a.md", "--enable", "MD057", "--verbose"]);
    assert!(second_success, "second run must remain clean:\n{second}");
    assert!(
        second.contains("Cache hit for"),
        "expected a measured cache hit:\n{second}"
    );
    assert!(!second.contains("Cache miss for"), "unexpected cache miss:\n{second}");
}

#[test]
fn md057_cache_misses_when_workspace_link_data_is_unavailable() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();

    fs::write(dir.join(".rumdl.toml"), "").unwrap();
    fs::write(dir.join("a.md"), "# Source\n\n[link](b.md)\n").unwrap();
    fs::write(dir.join("b.md"), "# Target\n").unwrap();

    let (first_success, first) = run_with_status(dir, &["check", "a.md", "b.md", "--enable", "MD057"]);
    assert!(first_success, "first run must populate both caches:\n{first}");
    delete_workspace_index(dir);

    let (second_success, second) = run_with_status(dir, &["check", "a.md", "b.md", "--enable", "MD057", "--verbose"]);
    assert!(
        second_success,
        "fallback lint must preserve the clean verdict:\n{second}"
    );
    assert!(
        second.contains("cross-file dependency state is unavailable"),
        "missing workspace data must force a cache miss:\n{second}"
    );
}

#[test]
fn cache_hit_does_not_require_workspace_data_when_md057_is_disabled() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();

    fs::write(dir.join(".rumdl.toml"), "").unwrap();
    fs::write(dir.join("a.md"), "# Source\n").unwrap();

    let (first_success, first) = run_with_status(dir, &["check", "a.md", "--enable", "MD013"]);
    assert!(first_success, "first run must populate a clean cache entry:\n{first}");
    assert!(!dir.join(".rumdl_cache/workspace_index.bin").exists());

    let (second_success, second) = run_with_status(dir, &["check", "a.md", "--enable", "MD013", "--verbose"]);
    assert!(second_success, "second run must remain clean:\n{second}");
    assert!(
        second.contains("Cache hit for"),
        "MD057-disabled run must hit:\n{second}"
    );
}

#[test]
fn cache_hit_does_not_require_workspace_data_when_per_file_ignores_remove_md057() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();

    fs::write(dir.join(".rumdl.toml"), "[per-file-ignores]\n\"a.md\" = [\"MD057\"]\n").unwrap();
    fs::write(dir.join("a.md"), "# Source\n\n[link](b.md)\n").unwrap();
    fs::write(dir.join("b.md"), "# Target\n").unwrap();

    let (first_success, first) = run_with_status(dir, &["check", "a.md", "b.md", "--enable", "MD057"]);
    assert!(first_success, "first run must populate both caches:\n{first}");
    delete_workspace_index(dir);

    let (second_success, second) = run_with_status(dir, &["check", "a.md", "--enable", "MD057", "--verbose"]);
    assert!(second_success, "second run must remain clean:\n{second}");
    assert!(
        second.contains("Cache hit for"),
        "a file that per-file-ignores remove MD057 from must hit:\n{second}"
    );
    assert!(
        !second.contains("cross-file dependency state is unavailable"),
        "got:\n{second}"
    );
}

#[test]
fn md057_cache_misses_when_target_changes_from_file_to_directory() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();

    fs::write(dir.join(".rumdl.toml"), "").unwrap();
    fs::write(dir.join("a.md"), "# Source\n\n[link](b.md)\n").unwrap();
    fs::write(dir.join("b.md"), "# Target\n").unwrap();

    let (first_success, first) = run_with_status(dir, &["check", "a.md", "b.md", "--enable", "MD057"]);
    assert!(first_success, "file target must pass:\n{first}");

    fs::remove_file(dir.join("b.md")).unwrap();
    fs::create_dir(dir.join("b.md")).unwrap();

    let (second_success, second) = run_with_status(dir, &["check", "a.md", "--enable", "MD057", "--verbose"]);
    assert!(second_success, "directory target is also valid:\n{second}");
    assert!(
        second.contains("cross-file dependency state changed"),
        "target kind change must invalidate the cached identity:\n{second}"
    );
}

/// A link resolves only to the spelling the filesystem stores, so renaming the
/// target to the case the link uses turns a reported link into a working one.
/// On a case-insensitive volume nothing about the file changes except its
/// spelling, which is exactly what the cached verdict has to notice.
#[test]
fn md057_cache_misses_after_a_case_only_rename() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();

    fs::write(dir.join(".rumdl.toml"), "").unwrap();
    fs::write(dir.join("a.md"), "# Source\n\n[link](B.md)\n").unwrap();
    fs::write(dir.join("b.md"), "# Target\n").unwrap();

    let (first_success, first) = run_with_status(dir, &["check", "a.md", "b.md", "--enable", "MD057"]);
    assert!(
        !first_success,
        "a link naming a spelling the filesystem does not store must fail:\n{first}"
    );
    assert!(first.contains("Relative link 'B.md' does not exist"), "got:\n{first}");

    fs::rename(dir.join("b.md"), dir.join("B.md")).unwrap();

    let (second_success, second) = run_with_status(dir, &["check", "a.md", "B.md", "--enable", "MD057", "--verbose"]);
    assert!(
        second_success,
        "renaming the target to the spelling the link uses must invalidate the cached warning:\n{second}"
    );
    assert!(!second.contains("[MD057]"), "got:\n{second}");
    assert!(
        second.contains("cross-file dependency state changed"),
        "a case-only rename must invalidate the cached identity:\n{second}"
    );
}

#[test]
fn md057_cache_tracks_configured_search_paths() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();

    fs::write(dir.join(".rumdl.toml"), "[MD057]\nsearch-paths = [\"assets\"]\n").unwrap();
    fs::write(dir.join("a.md"), "# Source\n\n![image](photo.png)\n").unwrap();

    let (first_success, first) = run_with_status(dir, &["check", "a.md", "--enable", "MD057"]);
    assert!(!first_success, "missing search-path target must fail:\n{first}");

    fs::create_dir(dir.join("assets")).unwrap();
    fs::write(dir.join("assets/photo.png"), "image").unwrap();

    let (second_success, second) = run_with_status(dir, &["check", "a.md", "--enable", "MD057"]);
    assert!(
        second_success,
        "search-path target must invalidate the warning:\n{second}"
    );
}

#[test]
fn md057_cache_tracks_obsidian_attachment_folder() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();

    fs::write(dir.join(".rumdl.toml"), "").unwrap();
    fs::create_dir(dir.join(".obsidian")).unwrap();
    fs::write(
        dir.join(".obsidian/app.json"),
        r#"{"attachmentFolderPath":"Attachments"}"#,
    )
    .unwrap();
    fs::write(dir.join("a.md"), "# Source\n\n![image](photo.png)\n").unwrap();

    let (first_success, first) = run_with_status(dir, &["check", "a.md", "--enable", "MD057", "--flavor", "obsidian"]);
    assert!(!first_success, "missing attachment must fail:\n{first}");

    fs::create_dir(dir.join("Attachments")).unwrap();
    fs::write(dir.join("Attachments/photo.png"), "image").unwrap();

    let (second_success, second) =
        run_with_status(dir, &["check", "a.md", "--enable", "MD057", "--flavor", "obsidian"]);
    assert!(
        second_success,
        "attachment target must invalidate the warning:\n{second}"
    );
}

#[test]
fn md057_cache_tracks_absolute_link_roots() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();

    fs::write(
        dir.join(".rumdl.toml"),
        "[MD057]\nabsolute-links = \"relative_to_roots\"\nroots = [\"content\"]\n",
    )
    .unwrap();
    fs::write(dir.join("a.md"), "# Source\n\n[guide](/guide.md)\n").unwrap();

    let (first_success, first) = run_with_status(dir, &["check", "a.md", "--enable", "MD057"]);
    assert!(!first_success, "missing absolute target must fail:\n{first}");

    fs::create_dir(dir.join("content")).unwrap();
    fs::write(dir.join("content/guide.md"), "# Guide\n").unwrap();

    let (second_success, second) = run_with_status(dir, &["check", "a.md", "--enable", "MD057"]);
    assert!(second_success, "root target must invalidate the warning:\n{second}");
}

#[test]
fn md057_cache_tracks_mkdocs_docs_dir() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();

    fs::write(
        dir.join(".rumdl.toml"),
        "[MD057]\nabsolute-links = \"relative_to_docs\"\n",
    )
    .unwrap();
    fs::write(dir.join("mkdocs.yml"), "site_name: Test\ndocs_dir: docs\n").unwrap();
    fs::create_dir(dir.join("docs")).unwrap();
    fs::write(dir.join("a.md"), "# Source\n\n[guide](/guide.md)\n").unwrap();

    let (first_success, first) = run_with_status(dir, &["check", "a.md", "--enable", "MD057"]);
    assert!(!first_success, "missing docs-dir target must fail:\n{first}");

    fs::write(dir.join("docs/guide.md"), "# Guide\n").unwrap();

    let (second_success, second) = run_with_status(dir, &["check", "a.md", "--enable", "MD057"]);
    assert!(second_success, "docs-dir target must invalidate the warning:\n{second}");
}

#[test]
fn md057_cache_tracks_reference_definition_targets() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();

    fs::write(dir.join(".rumdl.toml"), "").unwrap();
    fs::write(
        dir.join("a.md"),
        "# Source\n\n[download][asset]\n\n[asset]: artifact.zip\n",
    )
    .unwrap();

    let (first_success, first) = run_with_status(dir, &["check", "a.md", "--enable", "MD057"]);
    assert!(!first_success, "missing reference target must fail:\n{first}");

    fs::write(dir.join("artifact.zip"), "archive").unwrap();

    let (second_success, second) = run_with_status(dir, &["check", "a.md", "--enable", "MD057"]);
    assert!(
        second_success,
        "reference target must invalidate the warning:\n{second}"
    );
}

#[test]
fn md057_cache_tracks_checked_frontmatter_targets() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();

    fs::write(dir.join(".rumdl.toml"), "[MD057]\ncheck-frontmatter = true\n").unwrap();
    fs::write(dir.join("a.md"), "---\nmanual: docs/guide.pdf\n---\n\n# Source\n").unwrap();

    let (first_success, first) = run_with_status(dir, &["check", "a.md", "--enable", "MD057"]);
    assert!(!first_success, "missing frontmatter target must fail:\n{first}");

    fs::create_dir(dir.join("docs")).unwrap();
    fs::write(dir.join("docs/guide.pdf"), "guide").unwrap();

    let (second_success, second) = run_with_status(dir, &["check", "a.md", "--enable", "MD057"]);
    assert!(
        second_success,
        "frontmatter target must invalidate the warning:\n{second}"
    );
}

#[test]
fn md057_fmt_does_not_replay_a_stale_warning() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();

    fs::write(dir.join(".rumdl.toml"), "").unwrap();
    fs::write(dir.join("a.md"), "# Source\n\n[link](b.md)\n").unwrap();

    let (first_success, first) = run_with_status(dir, &["check", "a.md", "--enable", "MD057"]);
    assert!(
        !first_success,
        "missing target must warm a failing cache entry:\n{first}"
    );

    fs::write(dir.join("b.md"), "# Target\n").unwrap();

    let (_, formatted) = run_with_status(dir, &["fmt", "a.md", "b.md", "--enable", "MD057"]);
    assert!(
        !formatted.contains("MD057"),
        "fmt must not replay the stale warning:\n{formatted}"
    );
}

#[test]
fn cache_hit_respects_inline_disable_for_cross_file_rule() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();

    fs::write(dir.join(".rumdl.toml"), "").unwrap();
    write_target(dir);
    fs::write(
        dir.join("a.md"),
        "# Source\n\n\
         <!-- rumdl-disable MD051 -->\n\
         [link](b.md#nonexistent)\n\
         <!-- rumdl-enable MD051 -->\n",
    )
    .unwrap();

    // First run: populate caches. MD051 is suppressed by the inline block.
    let first = run(dir, &["check", "."]);
    assert!(
        !first.contains("MD051"),
        "baseline: inline disable should suppress MD051, got:\n{first}"
    );

    // Drop only the workspace-index cache, forcing the index-rebuild path.
    delete_workspace_index(dir);

    // Second run: lint-cache hit + index rebuild must still honor the disable.
    let second = run(dir, &["check", "."]);
    assert!(
        !second.contains("MD051"),
        "MD051 must stay suppressed on a cache hit (inline disable), got:\n{second}"
    );
}

/// The severity a document gives a cross-file rule holds without a cache, when the
/// index is built, when it is rebuilt after a lint-cache hit, and when it is read back.
#[test]
fn an_inline_severity_applies_to_a_cross_file_rule_with_and_without_cache() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    write_target(dir);
    let severities = |args: &[&str]| {
        let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
            .current_dir(dir)
            .env("RUMDL_CACHE_DIR", dir.join(".rumdl_cache"))
            .args(["check", ".", "--output-format", "json"])
            .args(args)
            .output()
            .unwrap();
        let findings: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        let mut found: Vec<_> = findings
            .as_array()
            .unwrap()
            .iter()
            .map(|finding| {
                [&finding["file"], &finding["rule"], &finding["severity"]].map(|v| v.as_str().unwrap().to_string())
            })
            .collect();
        found.sort_unstable();
        found
    };
    let source = |comment: &str| format!("# Source\n\n{comment}[fragment](b.md#nonexistent), [file](missing.md)\n");
    let comment = r#"<!-- rumdl-configure-file { "MD051": { "severity": "info" }, "existing-relative-links": { "severity": "WARNING" } } -->

"#;
    fs::write(dir.join("a.md"), source(comment)).unwrap();
    fs::write(dir.join("c.md"), source("")).unwrap();
    // A finding of MD057 counts on files that only the index knows, so the lint cache
    // does not answer for a document without an index. Without MD057, it does.
    for (config, elsewhere) in [
        ("", vec![["MD051", "error"], ["MD057", "error"]]),
        (
            "[MD051]\nseverity = \"warning\"\n",
            vec![["MD051", "warning"], ["MD057", "error"]],
        ),
        ("disable = [\"MD057\"]\n", vec![["MD051", "error"]]),
    ] {
        fs::write(dir.join(".rumdl.toml"), config).unwrap();
        let own = [["MD051", "info"], ["MD057", "warning"]];
        let expected: Vec<_> = [("a.md", &own[..elsewhere.len()]), ("c.md", &elsewhere)]
            .into_iter()
            .flat_map(|(file, findings)| findings.iter().map(move |[rule, severity]| [file, rule, severity]))
            .collect();
        assert_eq!(severities(&["--no-cache"]), expected, "without a cache: {config}");
        assert_eq!(severities(&[]), expected, "filling the cache: {config}");
        assert_eq!(severities(&[]), expected, "reading the index: {config}");
        delete_workspace_index(dir);
        assert_eq!(severities(&[]), expected, "rebuilding the index: {config}");
    }
}

/// The fragment of a reference definition, used or not, is checked against the
/// file it names, and the warning sits on the definition's destination.
#[test]
fn md051_checks_reference_definition_fragments_without_cache() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();

    write_target(dir);
    fs::write(
        dir.join("a.md"),
        "# Source\n\n## Local\n\nSee [the target][t].\n\n\
         [t]: b.md#nonexistent\n[unused]: #locl\n[fine]: b.md#real-heading\n[here]: #local\n",
    )
    .unwrap();

    let (success, out) = run_with_status(dir, &["check", ".", "--no-cache", "--isolated"]);
    assert!(!success, "broken definition fragments must fail:\n{out}");
    let mut md051: Vec<&str> = out.lines().filter(|line| line.contains("[MD051]")).collect();
    md051.sort_unstable();
    assert_eq!(
        md051,
        [
            "a.md:7:6: [MD051] Link fragment 'nonexistent' not found in 'b.md'",
            "a.md:8:11: [MD051] Link anchor '#locl' does not exist in document headings (did you mean '#local'?)",
        ],
        "{out}"
    );
}

/// A reference definition's fragment is cached in the index like an inline
/// link's: the rebuilt index after a lint-cache hit still reports it, and a
/// target gaining the heading clears it.
#[test]
fn md051_reference_definition_fragment_survives_the_cache() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();

    fs::write(dir.join(".rumdl.toml"), "").unwrap();
    write_target(dir);
    fs::write(dir.join("a.md"), "# Source\n\nSee [later][t].\n\n[t]: b.md#later\n").unwrap();

    let first = run(dir, &["check", "."]);
    assert!(first.contains("Link fragment 'later' not found in 'b.md'"), "{first}");

    delete_workspace_index(dir);
    let second = run(dir, &["check", "."]);
    assert!(
        second.contains("Link fragment 'later' not found in 'b.md'"),
        "a lint-cache hit must rebuild the definition's index entry:\n{second}"
    );

    fs::write(dir.join("b.md"), "# Target\n\n## Later\n").unwrap();
    let (third_success, third) = run_with_status(dir, &["check", "."]);
    assert!(third_success, "the new heading must clear the warning:\n{third}");
}

#[test]
fn per_file_ignores_suppresses_cross_file_rule_without_cache() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();

    fs::write(dir.join(".rumdl.toml"), "[per-file-ignores]\n\"a.md\" = [\"MD051\"]\n").unwrap();
    write_target(dir);
    fs::write(dir.join("a.md"), "# Source\n\n[link](b.md#nonexistent)\n").unwrap();

    // --no-cache isolates this from the lint cache: per-file-ignores alone must
    // suppress the cross-file rule for a.md.
    let out = run(dir, &["check", ".", "--no-cache"]);
    assert!(
        !out.contains("MD051"),
        "per-file-ignores must suppress cross-file MD051 for a.md, got:\n{out}"
    );
}

#[test]
fn per_file_ignores_suppresses_cross_file_rule_on_cache_hit() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();

    fs::write(dir.join(".rumdl.toml"), "[per-file-ignores]\n\"a.md\" = [\"MD051\"]\n").unwrap();
    write_target(dir);
    fs::write(dir.join("a.md"), "# Source\n\n[link](b.md#nonexistent)\n").unwrap();

    // First run populates caches.
    let _ = run(dir, &["check", "."]);
    delete_workspace_index(dir);

    // Cache-hit + index rebuild must still honor per-file-ignores.
    let out = run(dir, &["check", "."]);
    assert!(
        !out.contains("MD051"),
        "per-file-ignores must suppress cross-file MD051 on a cache hit, got:\n{out}"
    );
}

/// The index cache is replaced by an atomic rename, so a rewrite gives the
/// file a new inode.
#[cfg(unix)]
fn workspace_index_inode(dir: &Path) -> u64 {
    use std::os::unix::fs::MetadataExt;
    fs::metadata(dir.join(".rumdl_cache").join("workspace_index.bin"))
        .expect("workspace index cache must exist")
        .ino()
}

#[cfg(unix)]
#[test]
fn workspace_index_cache_is_kept_when_no_file_changed() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();

    fs::write(dir.join(".rumdl.toml"), "").unwrap();
    write_target(dir);
    fs::write(dir.join("a.md"), "# Source\n\n[link](b.md#nonexistent)\n").unwrap();

    let first = run(dir, &["check", "."]);
    assert!(first.contains("MD051"), "broken fragment must be reported:\n{first}");
    let saved = workspace_index_inode(dir);

    // Every file hits both caches: the cross-file verdict comes from the
    // loaded index alone, and that index is left as it was.
    let second = run(dir, &["check", "."]);
    assert_eq!(
        second.matches("MD051").count(),
        first.matches("MD051").count(),
        "got:\n{second}"
    );
    assert_eq!(
        workspace_index_inode(dir),
        saved,
        "an unchanged workspace must not rewrite the index cache"
    );
}

#[cfg(unix)]
#[test]
fn workspace_index_cache_is_saved_when_files_change() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();

    fs::write(dir.join(".rumdl.toml"), "").unwrap();
    write_target(dir);
    fs::write(dir.join("a.md"), "# Source\n\n[link](b.md#added-heading)\n").unwrap();
    fs::write(dir.join("c.md"), "# Other\n").unwrap();

    let first = run(dir, &["check", "."]);
    assert!(first.contains("MD051"), "missing heading must be reported:\n{first}");
    let saved = workspace_index_inode(dir);

    // An edited target updates the index, and the next fully cached run
    // reads the saved update.
    fs::write(dir.join("b.md"), "# Target\n\n## Added Heading\n").unwrap();
    let edited = run(dir, &["check", "."]);
    assert!(!edited.contains("MD051"), "the added heading must resolve:\n{edited}");
    let after_edit = workspace_index_inode(dir);
    assert_ne!(after_edit, saved, "an edited file must be saved to the index cache");
    let cached = run(dir, &["check", "."]);
    assert!(
        !cached.contains("MD051"),
        "the saved index must hold the edit:\n{cached}"
    );

    // A deleted file is pruned from the index, which is then saved too.
    fs::remove_file(dir.join("c.md")).unwrap();
    let pruned = run(dir, &["check", "."]);
    assert!(!pruned.contains("MD051"), "got:\n{pruned}");
    assert_ne!(
        workspace_index_inode(dir),
        after_edit,
        "a pruned file must be saved to the index cache"
    );
}

#[test]
fn md057_cache_tracks_html_comment_targets_when_the_option_is_on() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();

    fs::write(dir.join(".rumdl.toml"), "[MD057]\nhtml-comments = true\n").unwrap();
    fs::write(dir.join("a.md"), "# Source\n\n<!-- [link](b.md) -->\n").unwrap();

    let (first_success, first) = run_with_status(dir, &["check", "a.md", "--enable", "MD057"]);
    assert!(!first_success, "missing comment target must fail:\n{first}");
    assert!(first.contains("Relative link 'b.md' does not exist"), "got:\n{first}");

    fs::write(dir.join("b.md"), "# Target\n").unwrap();
    let (second_success, second) = run_with_status(dir, &["check", "a.md", "b.md", "--enable", "MD057"]);
    assert!(
        second_success,
        "creating the target must invalidate the cached warning:\n{second}"
    );

    fs::remove_file(dir.join("b.md")).unwrap();
    let (third_success, third) = run_with_status(dir, &["check", "a.md", "--enable", "MD057"]);
    assert!(
        !third_success,
        "removing the target must invalidate the cached pass:\n{third}"
    );
    assert!(third.contains("Relative link 'b.md' does not exist"), "got:\n{third}");
}

#[test]
fn md057_cache_tracks_comment_targets_when_only_the_inline_directive_enables_the_option() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();

    fs::write(
        dir.join("a.md"),
        "<!-- rumdl-configure-file { \"MD057\": { \"html-comments\": true } } -->\n\n<!-- [link](b.md) -->\n",
    )
    .unwrap();

    let (first_success, first) = run_with_status(dir, &["check", "a.md", "--enable", "MD057"]);
    assert!(!first_success, "missing comment target must fail:\n{first}");
    assert!(first.contains("Relative link 'b.md' does not exist"), "got:\n{first}");

    fs::write(dir.join("b.md"), "# Target\n").unwrap();
    let (second_success, second) = run_with_status(dir, &["check", "a.md", "b.md", "--enable", "MD057"]);
    assert!(
        second_success,
        "creating the target must invalidate the cached warning:\n{second}"
    );
}

#[test]
fn md057_toggling_html_comments_with_a_warm_cache_changes_the_result() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();

    fs::write(dir.join("a.md"), "# Source\n\n<!-- [link](missing.md) -->\n").unwrap();

    fs::write(dir.join(".rumdl.toml"), "").unwrap();
    let (off_success, off) = run_with_status(dir, &["check", "a.md", "--enable", "MD057"]);
    assert!(off_success, "option off must pass:\n{off}");

    fs::write(dir.join(".rumdl.toml"), "[MD057]\nhtml-comments = true\n").unwrap();
    let (on_success, on) = run_with_status(dir, &["check", "a.md", "--enable", "MD057"]);
    assert!(!on_success, "option on must report despite the warm cache:\n{on}");

    fs::write(dir.join(".rumdl.toml"), "").unwrap();
    let (again_success, again) = run_with_status(dir, &["check", "a.md", "--enable", "MD057"]);
    assert!(again_success, "option off again must pass:\n{again}");
}

#[test]
fn md051_toggling_html_comments_reuses_the_index_but_follows_the_option() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();

    fs::write(dir.join("a.md"), "# Source\n\n<!-- [link](b.md#nope) -->\n").unwrap();
    write_target(dir);

    fs::write(dir.join(".rumdl.toml"), "").unwrap();
    let (off_success, off) = run_with_status(dir, &["check", "a.md", "b.md", "--enable", "MD051"]);
    assert!(off_success, "option off must pass:\n{off}");

    fs::write(dir.join(".rumdl.toml"), "[MD051]\nhtml-comments = true\n").unwrap();
    let (on_success, on) = run_with_status(dir, &["check", "a.md", "b.md", "--enable", "MD051"]);
    assert!(!on_success, "option on must report from the cached index:\n{on}");
    assert!(on.contains("Link fragment 'nope' not found in 'b.md'"), "got:\n{on}");

    fs::write(dir.join(".rumdl.toml"), "").unwrap();
    let (again_success, again) = run_with_status(dir, &["check", "a.md", "b.md", "--enable", "MD051"]);
    assert!(again_success, "option off again must pass:\n{again}");
}

#[test]
fn fixes_refresh_cached_link_positions_and_ignored_target_anchors() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(root.join(".rumdl.toml"), "[per-file-ignores]\n\"b.md\" = [\"MD051\"]\n").unwrap();
    fs::write(root.join("a.md"), "# Source\n[Good](b.md#target) [Bad](b.md#missing)\n").unwrap();
    fs::write(root.join("b.md"), "#Target\n").unwrap();
    let mut args = vec![
        "check",
        "--enable",
        "MD018,MD022,MD051",
        "--output-format",
        "json",
        "a.md",
        "b.md",
    ];
    // A preview primes the fix-mode cache while leaving both files untouched.
    args.push("--diff");
    let (success, before) = run_with_status(root, &args);
    assert!(!success, "{before}");
    let preview: Vec<serde_json::Value> = serde_json::from_str(&before).unwrap();
    let links: Vec<_> = preview.iter().filter(|w| w["rule"] == "MD051").collect();
    assert_eq!(links.len(), 2, "{before}");
    assert!(links.iter().all(|w| w["line"] == 2));
    assert!(root.join(".rumdl_cache/workspace_index.bin").exists());

    args.pop();
    args.push("--fix");
    let (success, fixed) = run_with_status(root, &args);
    assert!(!success, "{fixed}");
    assert_eq!(
        fs::read_to_string(root.join("a.md")).unwrap(),
        "# Source\n\n[Good](b.md#target) [Bad](b.md#missing)\n"
    );
    assert_eq!(fs::read_to_string(root.join("b.md")).unwrap(), "# Target\n");
    args.pop();
    args.push("--no-cache");
    let (success, fresh) = run_with_status(root, &args);
    assert!(!success, "{fresh}");
    let findings: Vec<serde_json::Value> = serde_json::from_str(&fresh).unwrap();
    assert_eq!(findings.len(), 1, "{fresh}");
    assert_eq!(findings[0]["rule"], "MD051");
    assert_eq!(findings[0]["line"], 3);
    assert_eq!(fixed, fresh);
}

#[test]
fn fix_reports_a_newly_broken_link_when_a_heading_loses_its_anchor() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(root.join(".rumdl.toml"), "[MD026]\npunctuation = \"-\"\n").unwrap();
    fs::write(root.join("a.md"), "# Source\n\n[Jump](b.md#target-)\n").unwrap();
    fs::write(root.join("b.md"), "# Target-\n").unwrap();
    let mut args = vec![
        "check",
        "--no-cache",
        "--enable",
        "MD026,MD051",
        "--output-format",
        "json",
        "a.md",
        "b.md",
    ];
    let (_, before) = run_with_status(root, &args);
    assert!(before.contains("MD026") && !before.contains("MD051"), "{before}");

    args.push("--fix");
    let (success, fixed) = run_with_status(root, &args);
    assert_eq!(fs::read_to_string(root.join("b.md")).unwrap(), "# Target\n");
    assert!(!success, "{fixed}");
    let findings: Vec<serde_json::Value> = serde_json::from_str(&fixed).unwrap();
    assert_eq!(findings.len(), 1, "{fixed}");
    assert_eq!(findings[0]["rule"], "MD051");
    assert_eq!(findings[0]["file"], "a.md");
    assert_eq!(findings[0]["line"], 3);
}

#[test]
fn cached_link_checks_require_the_rules_that_built_the_index() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let source = root.join("a.md");
    let target = root.join("b.md");
    fs::write(root.join(".rumdl.toml"), "").unwrap();
    fs::write(&source, "# Source\n\n[Jump](b.md#target)\n").unwrap();
    fs::write(&target, "# Target\n").unwrap();
    let links = ["check", "--enable", "MD051", "a.md", "b.md"];
    assert!(run_with_status(root, &links).0);

    // Restore the original bytes with a selection that does not index headings.
    fs::write(&target, "#Target\n").unwrap();
    assert!(run_with_status(root, &["check", "--fix", "--enable", "MD018,MD057", "b.md"]).0);
    assert_eq!(fs::read_to_string(&target).unwrap(), "# Target\n");
    let (success, output) = run_with_status(root, &links);
    assert!(success, "a repaired anchor must resolve on a cache hit: {output}");

    // The same cache hit must still validate links when no file was fixed.
    assert!(run_with_status(root, &["check", "--enable", "MD057", "b.md"]).0);
    let (success, output) = run_with_status(root, &links);
    assert!(success, "an unchanged anchor must resolve on a cache hit: {output}");
}

#[test]
fn alternating_check_and_fix_reuses_the_document_index() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(root.join(".rumdl.toml"), "").unwrap();
    fs::write(root.join("a.md"), "# Source\n\n[Jump](b.md#target)\n").unwrap();
    fs::write(root.join("b.md"), "# Target\n").unwrap();
    // Warm both lint modes. MD057 requires a matching index even on a hit.
    for pass in 0..4 {
        let mut args = vec!["check", "--enable", "MD051,MD057", "--verbose", "a.md", "b.md"];
        if pass % 2 == 1 {
            args.push("--fix");
        }
        let (success, output) = run_with_status(root, &args);
        assert!(success, "{output}");
        if pass >= 2 {
            assert_eq!(output.matches("Cache hit for").count(), 2, "{output}");
            assert!(output.contains("Workspace index: 0 updated, 2 unchanged"), "{output}");
        }
    }
}

#[test]
fn a_conflict_exposed_by_fixing_a_target_prevents_anchor_resolution() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(root.join("a.md"), "# Source\n\n[Jump](b.md#target)\n").unwrap();
    fs::write(root.join(".rumdl.toml"), "[MD084]\nallow = [\"U+FEFF\"]\n").unwrap();
    let mut args = vec![
        "check",
        "--no-cache",
        "--enable",
        "MD018,MD051,MD084,MD092",
        "--output-format",
        "json",
        "a.md",
        "b.md",
    ];
    // Removing the zero-width space can also expose a new leading BOM.
    // Exactly one leading mark is metadata. A second one is document text.
    for (prefix, fixed_prefix, conflicted) in [
        ("\u{200b}", "", true),
        ("\u{200b}\u{feff}", "\u{feff}", true),
        ("\u{feff}\u{200b}\u{feff}", "\u{feff}\u{feff}", false),
    ] {
        fs::write(root.join("b.md"), format!("{prefix}<<<<<<< HEAD\n\n#Target\n")).unwrap();
        args.push("--fix");
        let (success, fixed) = run_with_status(root, &args);
        assert_eq!(
            fs::read_to_string(root.join("b.md")).unwrap(),
            format!("{fixed_prefix}<<<<<<< HEAD\n\n# Target\n")
        );
        args.pop();
        let (fresh_success, fresh) = run_with_status(root, &args);
        assert_eq!(fresh_success, !conflicted, "{fresh}");
        assert_eq!(fresh.contains("MD051"), conflicted, "{fresh}");
        assert_eq!(fresh.contains("MD092"), conflicted, "{fresh}");
        assert_eq!(fixed, fresh, "prefix {prefix:?}");
        assert_eq!(success, fresh_success);
    }
}

#[test]
fn identical_files_after_fix_keep_their_own_per_file_ignores() {
    for ignored in ["a.md", "b.md"] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::write(
            root.join(".rumdl.toml"),
            format!("[per-file-ignores]\n\"{ignored}\" = [\"MD051\"]\n"),
        )
        .unwrap();
        let fixed = "# Title\n\n[link](#missing)\n";
        fs::write(root.join("a.md"), fixed).unwrap();
        fs::write(root.join("b.md"), "#Title\n\n[link](#missing)\n").unwrap();
        let args = [
            "check",
            "--fix",
            "--enable",
            "MD018,MD051,MD057",
            "--verbose",
            "a.md",
            "b.md",
        ];
        let (success, first) = run_with_status(root, &args);
        assert!(!success && first.contains("[MD051]"), "{first}");
        assert_eq!(fs::read_to_string(root.join("b.md")).unwrap(), fixed);

        // The first repeat checks the fixed bytes. The next one must hit
        // both reports even though the files have identical content.
        let reported = if ignored == "a.md" { "b.md" } else { "a.md" };
        for pass in 0..2 {
            let (success, report) = run_with_status(root, &args);
            assert!(!success, "{report}");
            assert_eq!(report.matches("[MD051]").count(), 1, "{report}");
            assert!(report.contains(&format!("{reported}:3:1: [MD051]")), "{report}");
            if pass == 1 {
                assert_eq!(report.matches("Cache hit for").count(), 2, "{report}");
            }
        }
    }
}

#[test]
fn fixes_do_not_hide_mkdocs_navigation_changes() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let docs = root.join("docs");
    fs::create_dir(&docs).unwrap();
    fs::write(
        root.join("mkdocs.yml"),
        "site_name: Test\nnav:\n  - Home: index.md\n  - Guide: guide.md\n",
    )
    .unwrap();
    let page = docs.join("index.md");
    let guide = docs.join("guide.md");
    fs::write(&page, "# Title\n").unwrap();
    fs::write(&guide, "# Guide\n").unwrap();
    let mut args = vec![
        "check",
        "--flavor",
        "mkdocs",
        "--enable",
        "MD018,MD057,MD074",
        "--output-format",
        "json",
        "docs/index.md",
    ];
    assert!(run_with_status(root, &args).0);

    fs::remove_file(&guide).unwrap();
    fs::write(&page, "#Title\n").unwrap();
    args.push("--fix");
    let fixed = run_with_status(root, &args);
    assert_eq!(fs::read_to_string(&page).unwrap(), "# Title\n");
    args.pop();
    let cached = run_with_status(root, &args);
    args.push("--no-cache");
    let fresh = run_with_status(root, &args);
    assert!(
        !fresh.0 && fresh.1.contains("MD074") && fresh.1.contains("guide.md"),
        "{fresh:?}"
    );
    assert_eq!(cached, fresh);
    assert_eq!(fixed, fresh);
    fs::write(guide, "# Guide\n").unwrap();
    args.pop();
    assert!(run_with_status(root, &args).0);
}

#[test]
fn cached_heading_fix_uses_the_current_filename_after_an_edit() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(
        root.join(".rumdl.toml"),
        "[global]\nfixable = [\"MD047\"]\n[MD041]\nfix = true\n",
    )
    .unwrap();
    let note = "!!! note\n    This is a note.\n";
    fs::write(root.join("setup-guide.md"), note).unwrap();
    fs::write(root.join("install.md"), note.trim_end()).unwrap();
    let mut args = vec![
        "check",
        "--flavor",
        "mkdocs",
        "--enable",
        "MD041,MD047,MD057",
        "--output-format",
        "json",
        "setup-guide.md",
    ];
    let (_, first) = run_with_status(root, &args);
    assert!(first.contains("# Setup Guide"), "{first}");
    args.pop();
    args.extend(["install.md", "--fix"]);
    run(root, &args);
    assert_eq!(fs::read_to_string(root.join("install.md")).unwrap(), note);
    args.pop();
    let cached = run_with_status(root, &args);
    args.push("--no-cache");
    let fresh = run_with_status(root, &args);
    assert!(!fresh.0 && fresh.1.contains("# Install"), "{fresh:?}");
    assert_eq!(cached, fresh);
}
