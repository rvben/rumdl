//! Fragment-only links in the document assembled by Quarto (issue #1103).

use std::fs;
use std::path::Path;
use std::process::Command;

fn check(dir: &Path, args: &[&str], expected: i32) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
        .current_dir(dir)
        .env("RUMDL_CACHE_DIR", dir.join(".rumdl_cache"))
        .arg("check")
        .args(args)
        .output()
        .unwrap();
    let report = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(output.status.code(), Some(expected), "{report}");
    report
}

#[test]
fn quarto_sibling_anchor_in_the_reported_presentation() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(dir.join(".rumdl.toml"), "[global]\nflavor = \"quarto\"\n").unwrap();
    fs::write(
        dir.join("slides.qmd"),
        "---\ntitle: Doc\n---\n\n{{< include _a.qmd >}}\n{{< include _b.qmd >}}\n",
    )
    .unwrap();
    fs::write(dir.join("_a.qmd"), "## Results {#sec-results}\n\nText.\n").unwrap();
    fs::write(dir.join("_b.qmd"), "## Summary\n\nSee [the results](#sec-results).\n").unwrap();

    let report = check(dir, &["."], 1); // Both partials still start with a level-two heading.
    assert!(!report.contains("[MD051]"), "{report}");
    assert_eq!(report.matches("[MD041]").count(), 2, "{report}");
    let isolated = check(dir, &["--enable", "MD051", "_b.qmd"], 1);
    assert!(
        isolated.contains("_b.qmd:3:5: [MD051] Link anchor '#sec-results'"),
        "{isolated}"
    );
}

#[test]
fn quarto_reads_a_plain_markdown_partial_without_changing_its_own_links() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(dir.join("_part.md"), "## Intro\n{#specific}\n\n[Back](#title)\n").unwrap();
    fs::write(
        dir.join("main.qmd"),
        "# Title\n\n{{< include _part.md >}}\n\n{{< include _part.md >}}\n\n\
         [Missing](#specific) [First](#intro) [Second](#intro-1) [File](_part.md#specific)\n",
    )
    .unwrap();

    // The same attribute is text in the assembled document and an ID in Standard Markdown.
    for _ in 0..2 {
        let report = check(dir, &["--enable", "MD051", "."], 1);
        assert_eq!(report.matches("[MD051]").count(), 2, "{report}");
        assert!(
            report.contains("main.qmd:7:1: [MD051] Link anchor '#specific'"),
            "{report}"
        );
        assert!(
            report.contains("_part.md:4:1: [MD051] Link anchor '#title'"),
            "{report}"
        );
    }
}

#[test]
fn quarto_cache_keeps_the_local_finding_when_the_document_changes() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let main = dir.join("slides.qmd");
    let partial = dir.join("_part.qmd");
    let link = "[See](#target)\n";
    fs::write(&main, "# Target\n\n{{< include _part.qmd >}}\n").unwrap();
    fs::write(&partial, link).unwrap();
    let args = ["--enable", "MD051", "."];
    check(dir, &args, 0);
    // The same local lint result can belong to an unrelated document.
    fs::write(dir.join("_alone.qmd"), link).unwrap();
    let report = check(dir, &args, 1);
    assert_eq!(report.matches("[MD051]").count(), 1, "{report}");
    assert!(report.contains("_alone.qmd:1:1: [MD051]"), "{report}");

    fs::write(&main, "# Target\n").unwrap();
    let report = check(dir, &args, 1);
    assert_eq!(report.matches("[MD051]").count(), 2, "{report}");

    fs::write(&main, "# Target\n\n{{< include _part.qmd >}}\n").unwrap();
    fs::remove_file(dir.join(".rumdl_cache/workspace_index.bin")).unwrap();
    let report = check(dir, &args, 1);
    assert_eq!(report.matches("[MD051]").count(), 1, "{report}");
    assert!(report.contains("_alone.qmd:1:1: [MD051]"), "{report}");
}

#[test]
fn quarto_nested_includes_use_the_main_directory_and_project_root() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::create_dir_all(dir.join("talk/parts")).unwrap();
    fs::write(dir.join("_quarto.yml"), "project:\n  type: default\n").unwrap();
    fs::write(
        dir.join("talk/slides.qmd"),
        "# Slides\n\n{{< include parts/_section.qmd >}}\n\n[Results](#results) [Intro](#intro)\n",
    )
    .unwrap();
    fs::write(
        dir.join("talk/parts/_section.qmd"),
        "{{< include _results.qmd >}}\n\n{{< include /_intro.qmd >}}\n\n[Wrong](#wrong-base)\n",
    )
    .unwrap();
    fs::write(dir.join("talk/_results.qmd"), "# Results\n\n[Intro](#intro)\n").unwrap();
    fs::write(dir.join("_intro.qmd"), "# Intro\n\n[Slides](#slides)\n").unwrap();
    fs::write(dir.join("talk/parts/_results.qmd"), "# Wrong base\n").unwrap();

    let report = check(&dir.join("talk"), &["--enable", "MD051", ".."], 1);
    assert_eq!(report.matches("[MD051]").count(), 1, "{report}");
    assert!(report.contains("Link anchor '#wrong-base'"), "{report}");
}

#[test]
fn a_shortcode_in_another_flavor_does_not_join_documents() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(dir.join("main.md"), "# Title\n\n{{< include _part.md >}}\n").unwrap();
    fs::write(dir.join("_part.md"), "[Link](#title)\n").unwrap();
    let report = check(dir, &["--flavor", "hugo", "--enable", "MD051", "."], 1);
    assert!(report.contains("_part.md:1:1: [MD051]"), "{report}");
}

#[test]
fn quarto_without_includes_preserves_the_order_and_fixability_of_findings() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(dir.join("main.qmd"), "# Title\n").unwrap();
    fs::write(dir.join("_orphan.qmd"), "[Link](#title)\n\nTrailing    \n").unwrap();

    let args = |file: &'static str| ["--enable", "MD051,MD009", "--quiet", file];
    let isolated = check(dir, &args("_orphan.qmd"), 1);
    assert!(
        isolated.contains("[MD051]") && isolated.contains("[MD009]") && isolated.contains("[*]"),
        "{isolated}"
    );
    assert_eq!(check(dir, &args("."), 1), isolated);
}

#[test]
fn quarto_format_preview_keeps_fragment_diagnostics_out_of_the_patch() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(dir.join("main.qmd"), "# Title\n").unwrap();
    fs::write(dir.join("_part.qmd"), "# Part\n\n[Missing](#missing)\n").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
        .current_dir(dir)
        .args(["fmt", "--diff", "--quiet", "--enable", "MD051", "--no-cache", "."])
        .output()
        .unwrap();
    assert!(output.status.success() && output.stdout.is_empty(), "{output:?}");
}

#[test]
fn quarto_fix_reports_only_real_missing_fragments_at_their_final_positions() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(dir.join(".rumdl.toml"), "[MD036]\nfix = true\n").unwrap();
    fs::write(
        dir.join("main.qmd"),
        "# Title\n\n{{< include _part.qmd >}}\n\n{{< include _headings.md >}}\n",
    )
    .unwrap();
    fs::write(dir.join("_headings.md"), "# Heading\n\n**Results**\n").unwrap();
    fs::write(
        dir.join("_part.qmd"),
        "# Part\n\n\n[Ok](#title) [Bad](#absent) [New](#results)\n",
    )
    .unwrap();

    let rules = "MD012,MD036,MD051";
    let preview = check(dir, &["--diff", "--enable", rules, "."], 1);
    assert_eq!(preview.matches("[MD051]").count(), 1, "{preview}");
    assert!(
        preview.contains("_part.qmd:4:14: [MD051] Link anchor '#absent'"),
        "{preview}"
    );

    let report = check(dir, &["--fix", "--preflight", "--enable", rules, "."], 1);
    assert_eq!(report.matches("[MD051]").count(), 1, "{report}");
    assert!(
        report.contains("_part.qmd:3:14: [MD051] Link anchor '#absent'"),
        "{report}"
    );
}

#[test]
fn quarto_credits_a_heading_fix_only_when_the_original_link_was_broken() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(dir.join(".rumdl.toml"), "[MD036]\nfix = true\n").unwrap();
    let original = "# Doc\n\n**Results**\n\n[See](#results)\n";
    let part = dir.join("part.qmd");
    fs::write(&part, original).unwrap();
    fs::write(dir.join("main.qmd"), "# Other\n").unwrap();

    let preview = check(dir, &["--diff", "--enable", "MD036,MD051", "."], 1);
    assert!(
        preview.contains("+## Results") && !preview.contains("[MD051]"),
        "{preview}"
    );
    let fix = ["--fix", "--enable", "MD036,MD051", "."];
    let report = check(dir, &fix, 0);
    assert!(report.contains("[MD051]") && report.contains("Fixed: 2/2"), "{report}");

    fs::write(&part, original).unwrap();
    fs::write(dir.join("main.qmd"), "# Results\n\n{{< include part.qmd >}}\n").unwrap();
    let report = check(dir, &fix, 0);
    assert!(!report.contains("[MD051]") && report.contains("Fixed: 1/1"), "{report}");
}

#[test]
fn quarto_duplicate_headings_follow_the_assembled_document_and_the_cached_selection() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let main = dir.join("slides.qmd");
    let a = dir.join("_a.qmd");
    let b = dir.join("_b.qmd");
    fs::write(&a, "## Results\n").unwrap();
    fs::write(&b, "## Results\n\n[Second](#results-1)\n").unwrap();
    fs::write(
        &main,
        "{{< include _a.qmd >}}\n\n{{< include _b.qmd >}}\n\n[Second](#results-1) [Missing](#results-2)\n",
    )
    .unwrap();

    let args = ["--enable", "MD051", "."];
    let report = check(dir, &args, 1);
    assert_eq!(report.matches("[MD051]").count(), 1, "{report}");
    assert!(report.contains("Link anchor '#results-2'"), "{report}");

    // Only one cached file still contributes the heading. Both links to
    // the second occurrence must become invalid, even on a warm cache.
    fs::write(&a, "## Other\n").unwrap();
    let report = check(dir, &args, 1);
    assert_eq!(report.matches("Link anchor '#results-1'").count(), 2, "{report}");

    // The same file contributes a new heading each time it is included.
    fs::write(&main, "{{< include _b.qmd >}}\n\n{{< include _b.qmd >}}\n").unwrap();
    check(dir, &args, 0);
    let isolated = check(dir, &["--enable", "MD051", "_b.qmd"], 1);
    assert!(isolated.contains("Link anchor '#results-1'"), "{isolated}");
}

#[test]
fn quarto_duplicate_heading_created_by_a_fix_is_credited_in_the_assembled_document() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(dir.join(".rumdl.toml"), "[MD036]\nfix = true\n").unwrap();
    fs::write(dir.join("slides.qmd"), "# Results\n\n{{< include _part.qmd >}}\n").unwrap();
    fs::write(dir.join("_part.qmd"), "# Part\n\n**Results**\n\n[Second](#results-1)\n").unwrap();
    let preview = check(dir, &["--diff", "--enable", "MD036,MD051", "."], 1);
    assert!(
        preview.contains("+## Results") && !preview.contains("[MD051]"),
        "{preview}"
    );
    let report = check(dir, &["--fix", "--enable", "MD036,MD051", "."], 0);
    assert!(report.contains("[MD051]") && report.contains("Fixed: 2/2"), "{report}");
}

#[test]
fn quarto_preview_resolves_links_in_an_unchanged_partial_against_all_heading_fixes() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(dir.join(".rumdl.toml"), "[MD036]\nfix = true\n").unwrap();
    fs::write(
        dir.join("slides.qmd"),
        "# Slides\n\n{{< include _a.qmd >}}\n\n{{< include _b.qmd >}}\n\n{{< include _links.qmd >}}\n",
    )
    .unwrap();
    let first = "# A\n\n**Results**\n";
    fs::write(dir.join("_a.qmd"), first).unwrap();
    fs::write(dir.join("_b.qmd"), "# B\n\n**Results**\n").unwrap();
    fs::write(
        dir.join("_links.qmd"),
        "[Missing](#absent) [First](#results) [Second](#results-1)\n",
    )
    .unwrap();

    let preview = check(dir, &["--diff", "--enable", "MD036,MD051", "."], 1);
    assert_eq!(preview.matches("+## Results").count(), 2, "{preview}");
    assert_eq!(preview.matches("[MD051]").count(), 1, "{preview}");
    assert!(preview.contains("Link anchor '#absent'"), "{preview}");
    for format in ["json", "json-lines"] {
        let findings = check(
            dir,
            &["--diff", "--output-format", format, "--enable", "MD036,MD051", "."],
            1,
        );
        assert!(
            findings.find("'#absent'").unwrap() < findings.find("'#results'").unwrap(),
            "{findings}"
        );
    }
    assert_eq!(fs::read_to_string(dir.join("_a.qmd")).unwrap(), first);

    let report = check(dir, &["--fix", "--enable", "MD036,MD051", "."], 1);
    assert!(report.contains("Fixed: 4/5"), "{report}");
    let remaining = check(dir, &["--enable", "MD036,MD051", "."], 1);
    assert_eq!(remaining.matches("[MD051]").count(), 1, "{remaining}");
    assert!(remaining.contains("Link anchor '#absent'"), "{remaining}");
}
