//! Tests for unfixable rules functionality (Issue #56)

use rumdl_lib::config::Config;
use rumdl_lib::fix_coordinator::config_allows_fix;
use rumdl_lib::rule::{FixCapability, Rule};
use rumdl_lib::rules::MD018NoMissingSpaceAtx;
use rumdl_lib::rules::MD033NoInlineHtml;
use rumdl_lib::rules::MD041FirstLineHeading;
use rumdl_lib::rules::MD045NoAltText;
use rumdl_lib::rules::MD054LinkImageStyle;

#[test]
fn test_inherently_unfixable_rules_declare_capability() {
    // MD033 is inherently unfixable
    let rule = MD033NoInlineHtml::new();
    assert_eq!(rule.fix_capability(), FixCapability::Unfixable);

    // MD045 is diagnostic-only (alt text requires human judgment)
    let rule = MD045NoAltText::new();
    assert_eq!(rule.fix_capability(), FixCapability::Unfixable);
}

#[test]
fn test_md054_is_conditionally_fixable() {
    // MD054 supports auto-fix for a defined set of style conversions, but
    // some sources/targets are intentionally out of scope (e.g. renaming a
    // ref def). It declares ConditionallyFixable so callers know fixes may
    // not cover every warning.
    let rule = MD054LinkImageStyle::new(true, true, true, true, true, true);
    assert_eq!(rule.fix_capability(), FixCapability::ConditionallyFixable);
}

#[test]
fn test_md041_capability_tracks_its_opt_in() {
    // MD041 fixes only when `fix = true`, and the capability has to say so: the
    // CLI reads it to decide whether a warning is fixable, so a rule that reports
    // Unfixable while fixing gets its repairs left out of the `[*]` marker and the
    // `Fixed N/M` count.
    let default = MD041FirstLineHeading::default();
    assert_eq!(default.fix_capability(), FixCapability::Unfixable);

    let enabled = MD041FirstLineHeading::with_pattern(1, true, None, true);
    assert_eq!(enabled.fix_capability(), FixCapability::ConditionallyFixable);
}

#[test]
fn test_fixable_rules_declare_capability() {
    // MD018 is fixable
    let rule = MD018NoMissingSpaceAtx::new();
    assert_eq!(rule.fix_capability(), FixCapability::FullyFixable);
}

#[test]
fn test_unfixable_config_prevents_fixing() {
    let _content = "##Heading without space\n[empty link]()\n";

    // Create config with MD018 marked as unfixable
    let mut config = Config::default();
    config.global.unfixable = vec!["MD018".to_string()];

    // The helper function should identify MD018 as unfixable
    assert!(!config_allows_fix(&config, "MD018"));
    assert!(config_allows_fix(&config, "MD042"));
}

#[test]
fn test_fixable_list_restricts_fixing() {
    let _content = "##Heading without space\n[empty link]()\n";

    // Create config with only MD042 in fixable list
    let mut config = Config::default();
    config.global.fixable = vec!["MD042".to_string()];

    // Only MD042 should be fixable
    assert!(!config_allows_fix(&config, "MD018"));
    assert!(config_allows_fix(&config, "MD042"));
    assert!(!config_allows_fix(&config, "MD047"));
}

#[test]
fn test_unfixable_takes_precedence_over_fixable() {
    // If a rule is in both lists, unfixable takes precedence
    let mut config = Config::default();
    config.global.unfixable = vec!["MD018".to_string()];
    config.global.fixable = vec!["MD018".to_string(), "MD042".to_string()];

    // MD018 should be unfixable (unfixable takes precedence)
    assert!(!config_allows_fix(&config, "MD018"));
    // MD042 should be fixable (only in fixable list)
    assert!(config_allows_fix(&config, "MD042"));
}

#[test]
fn test_case_insensitive_rule_names() {
    let mut config = Config::default();
    config.global.unfixable = vec!["md018".to_string()]; // lowercase

    // Should match regardless of case
    assert!(!config_allows_fix(&config, "MD018"));
    assert!(!config_allows_fix(&config, "md018"));
    assert!(!config_allows_fix(&config, "Md018"));
}

#[test]
fn test_empty_config_allows_all_fixes() {
    let config = Config::default();

    // Everything should be fixable with empty config
    assert!(config_allows_fix(&config, "MD018"));
    assert!(config_allows_fix(&config, "MD042"));
    assert!(config_allows_fix(&config, "MD047"));
}

#[test]
fn test_fix_count_excludes_unfixable() {
    let mut config = Config::default();
    config.global.unfixable = vec!["MD042".to_string()]; // Mark MD042 as unfixable

    // Simulate warnings that would be detected from markdown content
    // Each tuple represents (rule_name, has_fix_available)
    let warnings = [
        ("MD018", true), // Missing space after ## - fixable
        ("MD012", true), // Multiple blank lines - fixable
        ("MD042", true), // Empty link - has fix but unfixable by config
        ("MD047", true), // No final newline - fixable
    ];

    // Count fixable warnings (should exclude MD042)
    let fixable_count = warnings
        .iter()
        .filter(|(rule, has_fix)| *has_fix && config_allows_fix(&config, rule))
        .count();

    assert_eq!(fixable_count, 3); // Should be 3, not 4 (MD042 excluded)
}

#[test]
fn unfixable_all_overrides_an_explicit_allowlist() {
    let mut config = Config::default();
    config.global.fixable = vec!["MD009".into()];
    config.global.unfixable = vec!["ALL".into()];
    assert!(!config_allows_fix(&config, "MD009"));
}

#[test]
fn all_keyword_fix_markers_match_the_edits() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("doc.md");
    let original = "# Title   \n";
    for (flag, expected) in [("--fixable", true), ("--unfixable", false)] {
        std::fs::write(&file, original).unwrap();
        let check = || {
            let mut cmd = std::process::Command::new(env!("CARGO_BIN_EXE_rumdl"));
            cmd.current_dir(dir.path()).args([
                "check",
                "--isolated",
                "--no-cache",
                "--enable",
                "MD009",
                flag,
                "AlL",
                "doc.md",
            ]);
            cmd
        };
        let report = check().output().unwrap();
        let stdout = String::from_utf8(report.stdout).unwrap();
        assert_eq!(report.status.code(), Some(1), "{stdout}");
        assert!(stdout.contains("[MD009]"), "{stdout}");
        assert_eq!(stdout.contains("[*]"), expected, "{flag} all: {stdout}");
        assert_eq!(stdout.contains("automatically fix"), expected, "{flag} all: {stdout}");
        for _ in 0..2 {
            let result = check().arg("--fix").output().unwrap();
            assert_eq!(result.status.code(), Some(i32::from(!expected)), "{result:?}");
            assert_eq!(
                std::fs::read_to_string(&file).unwrap(),
                if expected { "# Title\n" } else { original }
            );
        }
    }
}
