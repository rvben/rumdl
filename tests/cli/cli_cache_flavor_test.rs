//! The lint cache answers for one flavor at a time.
//!
//! Cached reports are found by content, so two files with the same bytes
//! share an entry unless the key separates them. Flavor is resolved per file
//! (`per-file-flavor`, file names), and the same bytes can lint differently
//! under two flavors: a report cached for one must never be replayed for the
//! other.

use std::fs;
use std::path::Path;
use std::process::Command;

/// Run rumdl in `dir` with its cache and the user config pinned inside `dir`,
/// returning stdout. The run must complete its lint: a count taken from a run
/// that failed before linting would pass for "no warnings".
fn run(dir: &Path, args: &[&str]) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
        .current_dir(dir)
        .env("RUMDL_CACHE_DIR", dir.join(".rumdl_cache"))
        .env("HOME", dir.join(".home"))
        .env("XDG_CONFIG_HOME", dir.join(".home/.config"))
        .args(args)
        .output()
        .expect("failed to execute rumdl");
    assert!(
        matches!(output.status.code(), Some(0 | 1)),
        "rumdl {args:?} did not complete its lint: {output:?}"
    );
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn md077_lines(stdout: &str) -> usize {
    stdout.lines().filter(|line| line.contains("[MD077]")).count()
}

/// Whether the run replayed `file`'s report from the cache. `--verbose` names
/// the file by its canonical path.
fn cache_hit(dir: &Path, stdout: &str, file: &str) -> bool {
    let path = dir.canonicalize().unwrap().join(file);
    stdout
        .lines()
        .any(|line| line == format!("Cache hit for {}", path.display()))
}

/// A list continuation indented 4 spaces: Python-Markdown needs exactly that,
/// so the mkdocs flavor accepts it, while the standard flavor expects 2.
const CONTINUATION: &str = "# Title\n\n- item\n\n    continuation\n";

fn project() -> tempfile::TempDir {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(
        dir.join(".rumdl.toml"),
        "[global]\nenable = [\"MD077\"]\n\n[per-file-flavor]\n\"docs/**/*.md\" = \"mkdocs\"\n",
    )
    .unwrap();
    fs::create_dir(dir.join("docs")).unwrap();
    fs::write(dir.join("page.md"), CONTINUATION).unwrap();
    fs::write(dir.join("docs/page.md"), CONTINUATION).unwrap();
    temp
}

#[test]
fn identical_files_of_two_flavors_do_not_share_a_cached_report() {
    for (first, second) in [("page.md", "docs/page.md"), ("docs/page.md", "page.md")] {
        let temp = project();
        let dir = temp.path();
        // Control: without the cache the two files disagree.
        let expected = |file: &str| if file == "page.md" { 1 } else { 0 };
        for file in [first, second] {
            assert_eq!(
                md077_lines(&run(dir, &["check", "--no-cache", file])),
                expected(file),
                "{file} without the cache"
            );
        }

        let cold = run(dir, &["check", "--verbose", first]);
        assert_eq!(md077_lines(&cold), expected(first), "{first} cold");
        assert!(
            !cache_hit(dir, &cold, first),
            "{first} cold must be linted, not replayed"
        );

        // Same bytes, other flavor: the first file's report must not answer for it.
        let cross = run(dir, &["check", "--verbose", second]);
        assert_eq!(
            md077_lines(&cross),
            expected(second),
            "{second} after {first} was cached"
        );
        assert!(
            !cache_hit(dir, &cross, second),
            "{second} was answered by the report cached for {first}"
        );

        // Both entries now exist side by side; each answers for its own flavor.
        for file in [first, second] {
            let warm = run(dir, &["check", "--verbose", file]);
            assert!(
                cache_hit(dir, &warm, file),
                "{file} warm must come from the cache:\n{warm}"
            );
            assert_eq!(md077_lines(&warm), expected(file), "{file} warm");
        }
    }
}

/// The cross-file index answers for one flavor at a time too. A heading inside
/// an MkDocs admonition is code in standard Markdown, so after the flavor of an
/// unchanged file flips and flips back, its index entry must be the one built
/// for the flavor it is linted as now, not the last one written.
#[test]
fn the_cross_file_index_of_an_unchanged_file_follows_its_flavor() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::create_dir(dir.join("docs")).unwrap();
    fs::write(dir.join("docs/a.md"), "# A\n\nSee [inner](b.md#inner).\n").unwrap();
    fs::write(dir.join("docs/b.md"), "# B\n\n!!! note\n\n    ## Inner\n\n    Text.\n").unwrap();
    // Only the flavor differs between the runs.
    let lint_as = |flavor: &str| {
        fs::write(
            dir.join(".rumdl.toml"),
            format!("[global]\nenable = [\"MD051\"]\n\n[per-file-flavor]\n\"docs/**/*.md\" = \"{flavor}\"\n"),
        )
        .unwrap();
        run(dir, &["check", "docs"])
            .lines()
            .filter(|line| line.contains("[MD051]"))
            .count()
    };

    assert_eq!(lint_as("standard"), 1, "standard: the admonition is a code block");
    assert_eq!(lint_as("mkdocs"), 0, "mkdocs: the heading exists");
    assert_eq!(
        lint_as("standard"),
        1,
        "standard again, with both flavors' reports cached"
    );
}
