use assert_cmd::cargo::cargo_bin_cmd;
use predicates::prelude::*;
use std::fs;
use std::path::Path;
use std::process::Command;
use tempfile::tempdir;

use super::fixtures;

fn setup_test_files() -> tempfile::TempDir {
    let temp_dir = tempfile::tempdir().unwrap();
    fixtures::create_test_files(temp_dir.path(), "basic").unwrap();
    temp_dir
}

fn create_config(dir: &Path, content: &str) {
    fs::write(dir.join(".rumdl.toml"), content).unwrap();
}

#[test]
fn test_cli_include_exclude() {
    let temp_dir = setup_test_files();
    let base_path = temp_dir.path();
    let rumdl_exe = env!("CARGO_BIN_EXE_rumdl");

    // Helper to run command and get stdout/stderr
    let run_cmd = |args: &[&str]| -> (bool, String, String) {
        let output = Command::new(rumdl_exe)
            .current_dir(base_path)
            .args(args)
            .output()
            .expect("Failed to execute command");
        let stdout = String::from_utf8_lossy(&output.stdout).to_string();
        let stderr = String::from_utf8_lossy(&output.stderr).to_string();
        (output.status.success(), stdout, stderr)
    };
    let normalize = |s: &str| s.replace('\\', "/");

    // Test include via CLI - should only process docs/doc1.md
    println!("--- Running CLI Include Test ---");
    let (success_incl, stdout_incl, _) = run_cmd(&["check", ".", "--include", "docs/doc1.md", "--verbose"]);
    assert!(success_incl, "CLI Include Test failed");
    let norm_stdout_incl = normalize(&stdout_incl);
    assert!(
        norm_stdout_incl.contains("Processing file: docs/doc1.md"),
        "CLI Include: docs/doc1.md missing"
    );
    assert!(
        !norm_stdout_incl.contains("Processing file: README.md"),
        "CLI Include: README.md should be excluded"
    );
    assert!(
        !norm_stdout_incl.contains("Processing file: docs/temp/temp.md"),
        "CLI Include: temp.md should be excluded"
    );

    // Test exclude via CLI - exclude the temp directory
    println!("--- Running CLI Exclude Test ---");
    let (success_excl, stdout_excl, _) = run_cmd(&["check", ".", "--exclude", "docs/temp", "--verbose"]);
    assert!(success_excl, "CLI Exclude Test failed");
    let norm_stdout_excl = normalize(&stdout_excl);
    assert!(
        norm_stdout_excl.contains("Processing file: README.md"),
        "CLI Exclude: README.md missing"
    );
    assert!(
        norm_stdout_excl.contains("Processing file: docs/doc1.md"),
        "CLI Exclude: docs/doc1.md missing"
    );
    assert!(
        norm_stdout_excl.contains("Processing file: src/test.md"),
        "CLI Exclude: src/test.md missing"
    );
    assert!(
        !norm_stdout_excl.contains("Processing file: docs/temp/temp.md"),
        "CLI Exclude: temp.md should be excluded"
    );

    // Test combined include and exclude via CLI - include *.md in docs, exclude temp
    println!("--- Running CLI Include/Exclude Test ---");
    let (success_comb, stdout_comb, _) = run_cmd(&[
        "check",
        ".",
        "--include",
        "docs/*.md",
        "--exclude",
        "docs/temp",
        "--verbose",
    ]);
    assert!(success_comb, "CLI Include/Exclude Test failed");
    let norm_stdout_comb = normalize(&stdout_comb);
    assert!(
        norm_stdout_comb.contains("Processing file: docs/doc1.md"),
        "CLI Combo: docs/doc1.md missing"
    );
    assert!(
        !norm_stdout_comb.contains("Processing file: docs/temp/temp.md"),
        "CLI Combo: temp.md should be excluded"
    );
    assert!(
        !norm_stdout_comb.contains("Processing file: README.md"),
        "CLI Combo: README.md should be excluded"
    );
}

#[test]
fn test_config_include_exclude() {
    let temp_dir = setup_test_files();
    let base_path = temp_dir.path();
    let rumdl_exe = env!("CARGO_BIN_EXE_rumdl");

    // Helper
    let run_cmd = |args: &[&str]| -> (bool, String, String) {
        let output = Command::new(rumdl_exe)
            .current_dir(base_path)
            .args(args)
            .output()
            .expect("Failed to execute command");
        let stdout = String::from_utf8_lossy(&output.stdout).to_string();
        let stderr = String::from_utf8_lossy(&output.stderr).to_string();
        (output.status.success(), stdout, stderr)
    };
    let normalize = |s: &str| s.replace('\\', "/");

    // Test include via config - only include docs/doc1.md specifically
    println!("--- Running Config Include Test ---");
    let config_incl = r#"
[global]
include = ["docs/doc1.md"]
"#;
    create_config(base_path, config_incl);

    let (success_incl, stdout_incl, _) = run_cmd(&["check", ".", "--verbose"]);
    assert!(success_incl, "Config Include Test failed");
    let norm_stdout_incl = normalize(&stdout_incl);
    assert!(
        norm_stdout_incl.contains("Processing file: docs/doc1.md"),
        "Config Include: docs/doc1.md missing"
    );
    assert!(
        !norm_stdout_incl.contains("Processing file: README.md"),
        "Config Include: README.md should be excluded"
    );
    assert!(
        !norm_stdout_incl.contains("Processing file: docs/temp/temp.md"),
        "Config Include: temp.md should be excluded"
    );

    // Test combined include and exclude via config
    println!("--- Running Config Include/Exclude Test ---");
    let config_comb = r#"
[global]
include = ["docs/**/*.md"] # Include all md in docs recursively
exclude = ["docs/temp"]
"#;
    create_config(base_path, config_comb);

    let (success_comb, stdout_comb, _) = run_cmd(&["check", ".", "--verbose"]);
    assert!(success_comb, "Config Include/Exclude Test failed");
    let norm_stdout_comb = normalize(&stdout_comb);
    assert!(
        norm_stdout_comb.contains("Processing file: docs/doc1.md"),
        "Config Combo: docs/doc1.md missing"
    );
    assert!(
        !norm_stdout_comb.contains("Processing file: docs/temp/temp.md"),
        "Config Combo: temp.md should be excluded"
    );
    assert!(
        !norm_stdout_comb.contains("Processing file: README.md"),
        "Config Combo: README.md should be excluded"
    );
}

#[test]
fn test_cli_override_config() {
    let temp_dir = setup_test_files();
    let base_path = temp_dir.path();
    let rumdl_exe = env!("CARGO_BIN_EXE_rumdl");

    // Helper
    let run_cmd = |args: &[&str]| -> (bool, String, String) {
        let output = Command::new(rumdl_exe)
            .current_dir(base_path)
            .args(args)
            .output()
            .expect("Failed to execute command");
        let stdout = String::from_utf8_lossy(&output.stdout).to_string();
        let stderr = String::from_utf8_lossy(&output.stderr).to_string();
        (output.status.success(), stdout, stderr)
    };
    let normalize = |s: &str| s.replace('\\', "/");

    // Set up config with one pattern
    let config = r#"
[global]
include = ["src/**/*.md"] # Config includes only src/test.md
"#;
    create_config(base_path, config);

    // Override with CLI pattern - should only process docs/doc1.md
    println!("--- Running CLI Override Config Test ---");
    let (success, stdout, _) = run_cmd(&["check", ".", "--include", "docs/doc1.md", "--verbose"]);
    assert!(success, "CLI Override Config Test failed");
    let norm_stdout = normalize(&stdout);

    assert!(
        norm_stdout.contains("Processing file: docs/doc1.md"),
        "CLI Override: docs/doc1.md missing"
    );
    assert!(
        !norm_stdout.contains("Processing file: src/test.md"),
        "CLI Override: src/test.md should be excluded due to CLI override"
    );
    assert!(
        !norm_stdout.contains("Processing file: README.md"),
        "CLI Override: README.md should be excluded"
    );
}

#[test]
fn test_readme_pattern_scope() {
    let temp_dir = setup_test_files();
    let base_path = temp_dir.path();
    let rumdl_exe = env!("CARGO_BIN_EXE_rumdl");

    // Helper
    let run_cmd = |args: &[&str]| -> (bool, String, String) {
        let output = Command::new(rumdl_exe)
            .current_dir(base_path)
            .args(args)
            .output()
            .expect("Failed to execute command");
        let stdout = String::from_utf8_lossy(&output.stdout).to_string();
        let stderr = String::from_utf8_lossy(&output.stderr).to_string();
        (output.status.success(), stdout, stderr)
    };
    let normalize = |s: &str| s.replace('\\', "/");

    // Test include pattern for README.md should only match the root README.md file
    println!("--- Running README Pattern Scope Test ---");
    let config = r#"
[global]
include = ["README.md"] # Reverted pattern
"#;
    create_config(base_path, config);

    let (success, stdout, _) = run_cmd(&["check", ".", "--verbose"]);
    assert!(success, "README Pattern Scope Test failed");
    let norm_stdout = normalize(&stdout);

    assert!(
        norm_stdout.contains("Processing file: README.md"),
        "README Scope: Root README.md missing"
    );
    assert!(
        norm_stdout.contains("Processing file: subfolder/README.md"),
        "README Scope: Subfolder README.md ALSO included (known behavior)"
    );
    assert!(
        !norm_stdout.contains("Processing file: docs/doc1.md"),
        "README Scope: docs/doc1.md should be excluded"
    );
}

#[test]
fn test_cli_filter_behavior() -> Result<(), Box<dyn std::error::Error>> {
    let temp_dir = tempdir()?;
    let base_path = temp_dir.path();

    // Create test structure using fixtures
    fixtures::create_test_files(base_path, "basic")?;

    // Helper to run command and get stdout/stderr
    let run_cmd = |args: &[&str]| -> (bool, String, String) {
        let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
            .current_dir(temp_dir.path())
            .args(args)
            .output()
            .expect("Failed to execute command");
        let stdout = String::from_utf8_lossy(&output.stdout).to_string();
        let stderr = String::from_utf8_lossy(&output.stderr).to_string();
        (output.status.success(), stdout, stderr)
    };

    // Normalize paths in output for consistent matching
    let normalize = |s: &str| s.replace('\\', "/");

    // --- Test Case 1: Exclude directory ---
    println!("--- Running Test Case 1: Exclude directory ---");
    let (success1, stdout1, stderr1) = run_cmd(&["check", ".", "--exclude", "docs/temp", "--verbose"]);
    println!("Test Case 1 Stdout:\\n{stdout1}");
    println!("Test Case 1 Stderr:\\n{stderr1}");
    assert!(success1, "Test Case 1 failed");
    let norm_stdout1 = normalize(&stdout1);
    assert!(
        norm_stdout1.contains("Processing file: README.md"),
        "Expected file README.md missing in Test Case 1"
    );
    assert!(
        norm_stdout1.contains("Processing file: docs/doc1.md"),
        "Expected file docs/doc1.md missing in Test Case 1"
    );
    assert!(
        norm_stdout1.contains("Processing file: src/test.md"),
        "Expected file src/test.md missing in Test Case 1"
    );
    assert!(
        norm_stdout1.contains("Processing file: subfolder/README.md"),
        "Expected file subfolder/README.md missing in Test Case 1"
    );

    // --- Test Case 2: Include specific file ---
    println!("--- Running Test Case 2: Include specific file ---");
    let (success2, stdout2, stderr2) = run_cmd(&["check", ".", "--include", "docs/doc1.md", "--verbose"]);
    println!("Test Case 2 Stdout:\\n{stdout2}");
    println!("Test Case 2 Stderr:\\n{stderr2}");
    assert!(success2, "Test Case 2 failed");
    let norm_stdout2 = normalize(&stdout2);
    assert!(
        norm_stdout2.contains("Processing file: docs/doc1.md"),
        "Expected file docs/doc1.md missing in Test Case 2"
    );
    assert!(
        !norm_stdout2.contains("Processing file: README.md"),
        "File README.md should not be processed in Test Case 2"
    );
    assert!(
        !norm_stdout2.contains("Processing file: docs/temp/temp.md"),
        "File docs/temp/temp.md should not be processed in Test Case 2"
    );
    assert!(
        !norm_stdout2.contains("Processing file: src/test.md"),
        "File src/test.md should not be processed in Test Case 2"
    );
    assert!(
        !norm_stdout2.contains("Processing file: subfolder/README.md"),
        "File subfolder/README.md should not be processed in Test Case 2"
    );

    // --- Test Case 3: Exclude glob pattern (original failing case) ---
    // This should exclude README.md in root AND subfolder/README.md
    println!("--- Running Test Case 3: Exclude glob pattern ---");
    let (success3, stdout3, stderr3) = run_cmd(&["check", ".", "--exclude", "**/README.md", "--verbose"]);
    println!("Test Case 3 Stdout:\\n{stdout3}");
    println!("Test Case 3 Stderr:\\n{stderr3}");
    assert!(success3, "Test Case 3 failed");
    let norm_stdout3 = normalize(&stdout3);
    assert!(
        !norm_stdout3.contains("Processing file: README.md"),
        "Root README.md should be excluded in Test Case 3"
    );
    assert!(
        !norm_stdout3.contains("Processing file: subfolder/README.md"),
        "Subfolder README.md should be excluded in Test Case 3"
    );
    assert!(
        norm_stdout3.contains("Processing file: docs/doc1.md"),
        "Expected file docs/doc1.md missing in Test Case 3"
    );
    assert!(
        norm_stdout3.contains("Processing file: docs/temp/temp.md"),
        "Expected file docs/temp/temp.md missing in Test Case 3"
    );
    assert!(
        norm_stdout3.contains("Processing file: src/test.md"),
        "Expected file src/test.md missing in Test Case 3"
    );

    // --- Test Case 4: Include glob pattern ---
    // Should only include docs/doc1.md (not docs/temp/temp.md)
    println!("--- Running Test Case 4: Include glob pattern ---");
    let (success4, stdout4, stderr4) = run_cmd(&["check", ".", "--include", "docs/*.md", "--verbose"]);
    println!("Test Case 4 Stdout:\\n{stdout4}");
    println!("Test Case 4 Stderr:\\n{stderr4}");
    assert!(success4, "Test Case 4 failed");
    let norm_stdout4 = normalize(&stdout4);
    assert!(
        norm_stdout4.contains("Processing file: docs/doc1.md"),
        "Expected file docs/doc1.md missing in Test Case 4"
    );
    assert!(
        !norm_stdout4.contains("Processing file: docs/temp/temp.md"),
        "File docs/temp/temp.md should not be processed in Test Case 4"
    );
    assert!(
        !norm_stdout4.contains("Processing file: README.md"),
        "File README.md should not be processed in Test Case 4"
    );
    assert!(
        !norm_stdout4.contains("Processing file: src/test.md"),
        "File src/test.md should not be processed in Test Case 4"
    );
    assert!(
        !norm_stdout4.contains("Processing file: subfolder/README.md"),
        "File subfolder/README.md should not be processed in Test Case 4"
    );

    // --- Test Case 5: Glob Include + Specific Exclude ---
    // Should include docs/doc1.md but exclude docs/temp/temp.md
    println!("--- Running Test Case 5: Glob Include + Specific Exclude ---");
    let (success5, stdout5, stderr5) = run_cmd(&[
        "check",
        ".",
        "--include",
        "docs/**/*.md",
        "--exclude",
        "docs/temp/temp.md",
        "--verbose",
    ]);
    println!("Test Case 5 Stdout:\\n{stdout5}");
    println!("Test Case 5 Stderr:\\n{stderr5}");
    assert!(success5, "Test Case 5 failed");
    let norm_stdout5 = normalize(&stdout5);
    assert!(
        norm_stdout5.contains("Processing file: docs/doc1.md"),
        "Expected file docs/doc1.md missing in Test Case 5"
    );
    assert!(
        !norm_stdout5.contains("Processing file: docs/temp/temp.md"),
        "File docs/temp/temp.md should be excluded in Test Case 5"
    );
    assert!(
        !norm_stdout5.contains("Processing file: README.md"),
        "File README.md should not be processed in Test Case 5"
    );
    assert!(
        !norm_stdout5.contains("Processing file: src/test.md"),
        "File src/test.md should not be processed in Test Case 5"
    );
    assert!(
        !norm_stdout5.contains("Processing file: subfolder/README.md"),
        "File subfolder/README.md should not be processed in Test Case 5"
    );

    // --- Test Case 6: Specific Exclude Overrides Broader Include ---
    println!("--- Running Test Case 6: Specific Exclude Overrides Broader Include ---");
    let (success6, stdout6, stderr6) = run_cmd(&[
        "check",
        ".",
        "--include",
        "subfolder/*.md",
        "--exclude",
        "subfolder/README.md",
    ]); // Pass only the args slice
    println!("Test Case 6 Stdout:\n{stdout6}");
    println!("Test Case 6 Stderr:{stderr6}");
    assert!(success6, "Case 6: Command failed"); // Use success6
    assert!(
        stderr6.contains("No markdown files left to check"),
        "Case 6: Should report every candidate as filtered out. stderr: {stderr6}"
    );
    assert!(
        !stdout6.contains("No markdown files"),
        "Case 6: The notice must not reach stdout. stdout: {stdout6}"
    );
    assert!(
        !stdout6.contains("Processing file: subfolder/README.md"),
        "File subfolder/README.md should be excluded in Test Case 6"
    );

    // --- Test Case 7: Root Exclude ---
    println!("--- Running Test Case 7: Root Exclude ---");
    let (success7, stdout7, stderr7) = run_cmd(&["check", ".", "--exclude", "README.md", "--verbose"]); // No globstar
    println!("Test Case 7 Stdout:\\n{stdout7}");
    println!("Test Case 7 Stderr:{stderr7}");
    assert!(success7, "Test Case 7 failed");
    let norm_stdout7 = normalize(&stdout7);
    assert!(
        !norm_stdout7.contains("Processing file: README.md"),
        "Root README.md should be excluded in Test Case 7"
    );
    assert!(
        !norm_stdout7.contains("Processing file: subfolder/README.md"),
        "Subfolder README.md should ALSO be excluded in Test Case 7"
    );
    assert!(
        norm_stdout7.contains("Processing file: docs/doc1.md"),
        "File docs/doc1.md should be included in Test Case 7"
    );

    // --- Test Case 8: Deep Glob Exclude ---
    // Should exclude everything
    println!("--- Running Test Case 8: Deep Glob Exclude ---");
    let (success8, stdout8, stderr8) = run_cmd(&["check", ".", "--exclude", "**/*", "--verbose"]);
    println!("Test Case 8 Stdout:\\n{stdout8}");
    println!("Test Case 8 Stderr:\\n{stderr8}");
    assert!(success8, "Test Case 8 failed");
    let norm_stdout8 = normalize(&stdout8);
    // Check that *none* of the files were processed
    assert!(
        !norm_stdout8.contains("Processing file:"),
        "No files should be processed in Test Case 8"
    );

    // --- Test Case 9: Exclude multiple patterns ---
    println!("--- Running Test Case 9: Exclude multiple patterns ---");
    let (success9, stdout9, stderr9) = run_cmd(&["check", ".", "--exclude", "README.md,src/*", "--verbose"]);
    println!("Test Case 9 Stdout:\n{stdout9}");
    println!("Test Case 9 Stderr:{stderr9}\n");
    assert!(success9, "Test Case 9 failed");
    let norm_stdout9 = normalize(&stdout9);
    assert!(
        !norm_stdout9.contains("Processing file: README.md"),
        "Root README.md should be excluded in Test Case 9"
    );
    assert!(
        !norm_stdout9.contains("Processing file: subfolder/README.md"),
        "Subfolder README.md should be excluded in Test Case 9"
    );
    assert!(
        !norm_stdout9.contains("Processing file: src/test.md"),
        "File src/test.md should be excluded in Test Case 9"
    );
    assert!(
        norm_stdout9.contains("Processing file: docs/doc1.md"),
        "Expected file docs/doc1.md missing in Test Case 9"
    );

    // --- Test Case 10: Include multiple patterns ---
    println!("--- Running Test Case 10: Include multiple patterns ---");
    let (success10, stdout10, stderr10) = run_cmd(&["check", ".", "--include", "README.md,src/*", "--verbose"]);
    println!("Test Case 10 Stdout:\n{stdout10}");
    println!("Test Case 10 Stderr:{stderr10}\n");
    assert!(success10, "Test Case 10 failed");
    let norm_stdout10 = normalize(&stdout10);
    assert!(
        norm_stdout10.contains("Processing file: README.md"),
        "Root README.md should be included in Test Case 10"
    );
    assert!(
        norm_stdout10.contains("Processing file: src/test.md"),
        "File src/test.md should be included in Test Case 10"
    );
    assert!(
        !norm_stdout10.contains("Processing file: docs/doc1.md"),
        "File docs/doc1.md should not be processed in Test Case 10"
    );
    assert!(
        norm_stdout10.contains("Processing file: subfolder/README.md"),
        "File subfolder/README.md SHOULD be processed in Test Case 10"
    );

    // --- Test Case 11: Explicit Path (File) Ignores Config Include ---
    println!("--- Running Test Case 11: Explicit Path (File) Ignores Config Include ---");
    let config11 = r#"[global]
include=["src/*.md"]
"#;
    create_config(temp_dir.path(), config11);
    let (success11, stdout11, _) = run_cmd(&["check", "docs/doc1.md", "--verbose"]);
    assert!(success11, "Test Case 11 failed");
    let norm_stdout11 = normalize(&stdout11);
    assert!(
        norm_stdout11.contains("Processing file: docs/doc1.md"),
        "Explicit path docs/doc1.md should be processed in Test Case 11"
    );
    assert!(
        !norm_stdout11.contains("Processing file: src/test.md"),
        "src/test.md should not be processed in Test Case 11"
    );
    fs::remove_file(temp_dir.path().join(".rumdl.toml"))?; // Clean up config

    // --- Test Case 12: Explicit Path (Dir) Ignores Config Include ---
    println!("--- Running Test Case 12: Explicit Path (Dir) Ignores Config Include ---");
    let config12 = r#"[global]
include=["src/*.md"]
"#;
    create_config(temp_dir.path(), config12);
    let (success12, stdout12, _) = run_cmd(&["check", "docs", "--verbose"]); // Process everything in docs/
    assert!(success12, "Test Case 12 failed");
    let norm_stdout12 = normalize(&stdout12);
    assert!(
        norm_stdout12.contains("Processing file: docs/doc1.md"),
        "docs/doc1.md should be processed in Test Case 12"
    );
    assert!(
        norm_stdout12.contains("Processing file: docs/temp/temp.md"),
        "docs/temp/temp.md should be processed in Test Case 12"
    );
    assert!(
        !norm_stdout12.contains("Processing file: src/test.md"),
        "src/test.md should not be processed in Test Case 12"
    );
    fs::remove_file(temp_dir.path().join(".rumdl.toml"))?; // Clean up config

    // --- Test Case 13: Explicit Path (Dir) Respects Config Exclude ---
    println!("--- Running Test Case 13: Explicit Path (Dir) Respects Config Exclude ---");
    let config13 = r#"[global]
exclude=["docs/temp"]
"#;
    create_config(temp_dir.path(), config13);
    let (success13, stdout13, _) = run_cmd(&["check", "docs", "--verbose"]); // Process docs/, exclude temp via config
    assert!(success13, "Test Case 13 failed");
    let norm_stdout13 = normalize(&stdout13);
    assert!(
        norm_stdout13.contains("Processing file: docs/doc1.md"),
        "docs/doc1.md should be processed in Test Case 13"
    );
    assert!(
        !norm_stdout13.contains("Processing file: docs/temp/temp.md"),
        "docs/temp/temp.md should be excluded by config in Test Case 13"
    );
    fs::remove_file(temp_dir.path().join(".rumdl.toml"))?; // Clean up config

    // --- Test Case 14: Explicit Path (Dir) Respects CLI Exclude ---
    println!("--- Running Test Case 14: Explicit Path (Dir) Respects CLI Exclude ---");
    let (success14, stdout14, _) = run_cmd(&["check", "docs", "--exclude", "docs/temp", "--verbose"]); // Process docs/, exclude temp via CLI
    assert!(success14, "Test Case 14 failed");
    let norm_stdout14 = normalize(&stdout14);
    assert!(
        norm_stdout14.contains("Processing file: docs/doc1.md"),
        "docs/doc1.md should be processed in Test Case 14"
    );
    assert!(
        !norm_stdout14.contains("Processing file: docs/temp/temp.md"),
        "docs/temp/temp.md should be excluded by CLI in Test Case 14"
    );

    // --- Test Case 15: Multiple Explicit Paths ---
    println!("--- Running Test Case 15: Multiple Explicit Paths ---");
    let (success15, stdout15, _) = run_cmd(&["check", "docs/doc1.md", "src/test.md", "--verbose"]); // Process specific files
    assert!(success15, "Test Case 15 failed");
    let norm_stdout15 = normalize(&stdout15);
    assert!(
        norm_stdout15.contains("Processing file: docs/doc1.md"),
        "docs/doc1.md was not processed in Test Case 15"
    );
    assert!(
        norm_stdout15.contains("Processing file: src/test.md"),
        "src/test.md was not processed in Test Case 15"
    );
    assert!(
        !norm_stdout15.contains("Processing file: README.md"),
        "README.md should not be processed in Test Case 15"
    );
    assert!(
        !norm_stdout15.contains("Processing file: docs/temp/temp.md"),
        "docs/temp/temp.md should not be processed in Test Case 15"
    );

    // --- Test Case 16: CLI Exclude Overrides Config Include (Discovery Mode) ---
    println!("--- Running Test Case 16: CLI Exclude Overrides Config Include ---");
    let config16 = r#"[global]
include=["docs/**/*.md"]
"#;
    create_config(temp_dir.path(), config16);
    let (success16, stdout16, _) = run_cmd(&["check", ".", "--exclude", "docs/temp/temp.md", "--verbose"]); // Discover ., exclude specific file via CLI
    assert!(success16, "Test Case 16 failed");
    let norm_stdout16 = normalize(&stdout16);
    assert!(
        norm_stdout16.contains("Processing file: docs/doc1.md"),
        "docs/doc1.md should be included by config in Test Case 16"
    );
    assert!(
        !norm_stdout16.contains("Processing file: docs/temp/temp.md"),
        "docs/temp/temp.md should be excluded by CLI in Test Case 16"
    );
    assert!(
        !norm_stdout16.contains("Processing file: README.md"),
        "README.md should not be included by config in Test Case 16"
    );
    fs::remove_file(temp_dir.path().join(".rumdl.toml"))?; // Clean up config

    // --- Test Case 17: Exclude wins over include in discovery mode ---
    // This matches the industry-standard model (ruff, eslint, markdownlint-cli):
    // exclude always takes precedence in discovery mode. To lint an excluded file,
    // pass it explicitly or use --no-exclude.
    println!("--- Running Test Case 17: Exclude Wins Over Include in Discovery Mode ---");
    fs::write(
        temp_dir.path().join(".rumdl.toml"),
        r#"
exclude = ["docs/*"]
"#,
    )?;
    let (success17, stdout17, stderr17) = run_cmd(&["check", ".", "--include", "docs/doc1.md", "--verbose"]);
    println!("Test Case 17 Stdout:\n{stdout17}");
    println!("Test Case 17 Stderr:{stderr17}\n");
    assert!(success17, "Test Case 17 failed");
    let norm_stdout17 = normalize(&stdout17);
    // Exclude takes precedence: docs/doc1.md is excluded despite --include
    assert!(
        !norm_stdout17.contains("Processing file: docs/doc1.md"),
        "docs/doc1.md should be excluded by config in Test Case 17 (exclude wins over include)"
    );
    assert!(
        !norm_stdout17.contains("Processing file: docs/temp/temp.md"),
        "docs/temp/temp.md should be excluded by config in Test Case 17"
    );
    assert!(
        !norm_stdout17.contains("Processing file: README.md"),
        "README.md should NOT be included in Test Case 17"
    );
    assert!(
        !norm_stdout17.contains("Processing file: src/test.md"),
        "src/test.md should NOT be included in Test Case 17"
    );
    assert!(
        !norm_stdout17.contains("Processing file: subfolder/README.md"),
        "subfolder/README.md should NOT be included in Test Case 17"
    );

    Ok(())
}

#[test]
fn test_force_exclude() -> Result<(), Box<dyn std::error::Error>> {
    let temp_dir = tempfile::tempdir()?;
    let dir_path = temp_dir.path();
    let rumdl_exe = env!("CARGO_BIN_EXE_rumdl");

    // Create test files
    fs::create_dir_all(dir_path.join("excluded"))?;
    fs::write(dir_path.join("included.md"), "# Included\n")?;
    fs::write(dir_path.join("excluded.md"), "# Should be excluded\n")?;
    fs::write(dir_path.join("excluded/test.md"), "# In excluded dir\n")?;

    // Helper to run command
    let run_cmd = |args: &[&str]| -> (bool, String, String) {
        let output = Command::new(rumdl_exe)
            .current_dir(dir_path)
            .args(args)
            .output()
            .expect("Failed to execute command");
        let stdout = String::from_utf8_lossy(&output.stdout).to_string();
        let stderr = String::from_utf8_lossy(&output.stderr).to_string();
        (output.status.success(), stdout, stderr)
    };
    let normalize = |s: &str| s.replace('\\', "/");

    // Create config with exclude pattern
    let config = r#"[global]
exclude = ["excluded.md", "excluded/**"]
"#;
    fs::write(dir_path.join(".rumdl.toml"), config)?;

    // Test 1: Default behavior - explicitly provided files ARE excluded (new behavior as of v0.0.156)
    println!("--- Test 1: Default behavior (always respect excludes) ---");
    let (success1, stdout1, stderr1) = run_cmd(&["check", "excluded.md", "--verbose"]);
    assert!(success1, "Test 1 failed");
    let norm_stdout1 = normalize(&stdout1);
    let norm_stderr1 = normalize(&stderr1);
    assert!(
        norm_stderr1.contains("excluded.md") && norm_stderr1.contains("ignored because of exclude pattern"),
        "Default behavior with --verbose: excluded.md should show an exclusion notice. stderr: {norm_stderr1}"
    );
    assert!(
        !norm_stdout1.contains("Processing file: excluded.md"),
        "Default behavior: excluded.md should NOT be processed"
    );

    // Test 2: included.md should still be processed
    println!("--- Test 2: Non-excluded files are processed ---");
    let (success2, stdout2, _) = run_cmd(&["check", "included.md", "--verbose"]);
    assert!(success2, "Test 2 failed");
    let norm_stdout2 = normalize(&stdout2);
    assert!(
        norm_stdout2.contains("Processing file: included.md"),
        "included.md should be processed"
    );

    // Test 3: Multiple files - only non-excluded are processed
    println!("--- Test 3: Multiple files with excludes ---");
    let (success3, stdout3, stderr3) = run_cmd(&["check", "included.md", "excluded.md", "--verbose"]);
    assert!(success3, "Test 3 failed");
    let norm_stdout3 = normalize(&stdout3);
    let norm_stderr3 = normalize(&stderr3);
    assert!(
        norm_stdout3.contains("Processing file: included.md"),
        "included.md should be processed"
    );
    assert!(
        norm_stderr3.contains("excluded.md") && norm_stderr3.contains("ignored because of exclude pattern"),
        "excluded.md should show an exclusion notice under --verbose. stderr: {norm_stderr3}"
    );
    assert!(
        !norm_stdout3.contains("Processing file: excluded.md"),
        "excluded.md should NOT be processed"
    );

    // Test 4: Directory patterns work
    println!("--- Test 4: Directory patterns with excludes ---");
    let (success4, stdout4, stderr4) = run_cmd(&["check", "excluded/test.md", "--verbose"]);
    assert!(success4, "Test 4 failed");
    let norm_stdout4 = normalize(&stdout4);
    let norm_stderr4 = normalize(&stderr4);
    assert!(
        norm_stderr4.contains("excluded/test.md") && norm_stderr4.contains("ignored because of exclude pattern"),
        "Files in excluded dir should show an exclusion notice under --verbose. stderr: {norm_stderr4}"
    );
    assert!(
        !norm_stdout4.contains("Processing file: excluded/test.md"),
        "excluded/test.md should NOT be processed"
    );

    Ok(())
}

#[test]
fn test_default_discovery_includes_only_markdown() -> Result<(), Box<dyn std::error::Error>> {
    let temp_dir = tempfile::tempdir()?;
    let dir_path = temp_dir.path();

    // Create a markdown file
    fs::write(dir_path.join("test.md"), "# Valid Markdown\n")?;
    // Create a non-markdown file
    fs::write(dir_path.join("test.txt"), "This is a text file.")?;

    let mut cmd = cargo_bin_cmd!("rumdl");
    cmd.arg("check")
        .arg(".")
        .arg("--verbose") // Need verbose to see "Processing file:" messages
        .current_dir(dir_path);

    cmd.assert()
        .success() // Should succeed as test.md is valid
        .stdout(predicates::str::contains("Processing file: test.md"))
        .stdout(predicates::str::contains("Processing file: test.txt").not());

    Ok(())
}

#[test]
fn test_markdown_extension_handling() -> Result<(), Box<dyn std::error::Error>> {
    let temp_dir = tempdir()?;
    let dir_path = temp_dir.path();

    // Create files with both extensions
    fs::write(dir_path.join("test.md"), "# MD File\n")?;
    fs::write(dir_path.join("test.markdown"), "# MARKDOWN File\n")?;
    fs::write(dir_path.join("other.txt"), "Text file")?;

    // Test 1: Default discovery should find both .md and .markdown
    let mut cmd1 = cargo_bin_cmd!("rumdl");
    cmd1.arg("check").arg(".").arg("--verbose").current_dir(dir_path);
    cmd1.assert()
        .success()
        .stdout(predicates::str::contains("Processing file: test.md"))
        .stdout(predicates::str::contains("Processing file: test.markdown"))
        .stdout(predicates::str::contains("Processing file: other.txt").not());

    // Test 2: Explicit include for .markdown should only find that file
    let mut cmd2 = cargo_bin_cmd!("rumdl");
    cmd2.arg("check")
        .arg(".")
        .arg("--include")
        .arg("*.markdown")
        .arg("--verbose")
        .current_dir(dir_path);
    cmd2.assert()
        .success()
        .stdout(predicates::str::contains("Processing file: test.markdown"))
        .stdout(predicates::str::contains("Processing file: test.md").not());

    Ok(())
}

#[test]
fn test_type_filter_precedence() -> Result<(), Box<dyn std::error::Error>> {
    let temp_dir = tempdir()?;
    let dir_path = temp_dir.path();

    // Create files
    fs::write(dir_path.join("test.md"), "# MD File\n")?;
    fs::write(dir_path.join("test.txt"), "Text file")?;

    // Test 1: --include allows checking non-markdown files (e.g., .txt)
    let mut cmd1 = cargo_bin_cmd!("rumdl");
    cmd1.arg("check")
        .arg(".")
        .arg("--include")
        .arg("*.txt")
        .arg("--verbose")
        .current_dir(dir_path);
    cmd1.assert()
        .code(1) // Should fail because test.txt has linting issues
        .stdout(predicates::str::contains("Processing file: test.txt"))
        .stdout(predicates::str::contains("MD041")) // First line should be heading
        .stdout(predicates::str::contains("MD047")); // Should end with newline

    // Test 2: Excluding all .md files when only .md files exist
    let mut cmd2 = cargo_bin_cmd!("rumdl");
    cmd2.arg("check")
        .arg(".")
        .arg("--exclude")
        .arg("*.md")
        .arg("--verbose")
        .current_dir(dir_path);
    cmd2.assert()
        .success()
        .stderr(predicates::str::contains(
            "No markdown files left to check: 1 file found was filtered out.",
        ))
        .stderr(predicates::str::contains("1 by exclude patterns"))
        .stdout(predicates::str::contains("Processing file:").not());

    // Test 3: Excluding both markdown types
    fs::write(dir_path.join("test.markdown"), "# MARKDOWN File\n")?;
    let mut cmd3 = cargo_bin_cmd!("rumdl");
    cmd3.arg("check")
        .arg(".")
        .arg("--exclude")
        .arg("*.md,*.markdown")
        .arg("--verbose")
        .current_dir(dir_path);
    cmd3.assert()
        .success()
        .stderr(predicates::str::contains(
            "No markdown files left to check: 2 files found were filtered out.",
        ))
        .stderr(predicates::str::contains("2 by exclude patterns"))
        .stdout(predicates::str::contains("Processing file:").not());

    Ok(())
}

#[test]
fn test_check_subcommand_works() {
    let temp_dir = setup_test_files();
    let base_path = temp_dir.path();
    let rumdl_exe = env!("CARGO_BIN_EXE_rumdl");

    let output = std::process::Command::new(rumdl_exe)
        .current_dir(base_path)
        .args(["check", "README.md"])
        .output()
        .expect("Failed to execute command");
    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).to_string();

    assert!(output.status.success(), "check subcommand failed: {stderr}");
    assert!(
        stdout.contains("Success:") || stdout.contains("Issues:"),
        "Output missing summary"
    );
    assert!(
        !stderr.contains("Deprecation warning"),
        "Should not print deprecation warning for subcommand"
    );
}

#[test]
fn test_legacy_cli_works_and_warns() {
    let temp_dir = setup_test_files();
    let base_path = temp_dir.path();
    let rumdl_exe = env!("CARGO_BIN_EXE_rumdl");

    // Test that direct file path doesn't work anymore
    let output = std::process::Command::new(rumdl_exe)
        .current_dir(base_path)
        .args(["README.md"])
        .output()
        .expect("Failed to execute command");
    let stderr = String::from_utf8_lossy(&output.stderr).to_string();

    // Should fail and show help because "README.md" is not a valid subcommand
    assert!(!output.status.success(), "legacy CLI should fail");
    assert!(
        stderr.contains("error:") || stderr.contains("Usage:"),
        "Should show error or usage for invalid subcommand"
    );

    // Test that new syntax with 'check' works
    let output = std::process::Command::new(rumdl_exe)
        .current_dir(base_path)
        .args(["check", "README.md"])
        .output()
        .expect("Failed to execute command");
    let stdout = String::from_utf8_lossy(&output.stdout).to_string();

    assert!(output.status.success(), "new CLI with check should work");
    assert!(
        stdout.contains("Success:") || stdout.contains("Issues:"),
        "Output missing summary"
    );
}

#[test]
fn test_rule_command_lists_all_rules() {
    let rumdl_exe = env!("CARGO_BIN_EXE_rumdl");
    let output = Command::new(rumdl_exe)
        .arg("rule")
        .output()
        .expect("Failed to execute 'rumdl rule'");
    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    assert!(output.status.success(), "'rumdl rule' did not exit successfully");
    assert!(stdout.contains("Available rules:"), "Output missing 'Available rules:'");
    assert!(stdout.contains("MD013"), "Output missing rule MD013");
}

#[test]
fn test_rule_command_shows_specific_rule() {
    let rumdl_exe = env!("CARGO_BIN_EXE_rumdl");
    let output = Command::new(rumdl_exe)
        .args(["rule", "MD013"])
        .output()
        .expect("Failed to execute 'rumdl rule MD013'");
    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    assert!(output.status.success(), "'rumdl rule MD013' did not exit successfully");
    assert!(stdout.contains("MD013"), "Output missing rule name MD013");
    // Updated to match new output format
    assert!(
        stdout.contains("Name:") || stdout.contains("Description"),
        "Output missing expected field"
    );
}

#[test]
fn test_rule_command_accepts_rule_alias() {
    let rumdl_exe = env!("CARGO_BIN_EXE_rumdl");
    let output = Command::new(rumdl_exe)
        .args(["rule", "line-length"])
        .output()
        .expect("Failed to execute 'rumdl rule line-length'");
    let stdout = String::from_utf8_lossy(&output.stdout).to_string();

    assert!(
        output.status.success(),
        "'rumdl rule line-length' did not exit successfully"
    );
    assert!(stdout.contains("MD013"), "Alias should resolve to MD013");
    assert!(stdout.contains("Line length"), "Output should describe MD013");
}

#[test]
fn test_fmt_help_is_formatter_focused() {
    let rumdl_exe = env!("CARGO_BIN_EXE_rumdl");
    let output = Command::new(rumdl_exe)
        .args(["fmt", "--help"])
        .output()
        .expect("Failed to execute 'rumdl fmt --help'");
    let stdout = String::from_utf8_lossy(&output.stdout).to_string();

    assert!(output.status.success(), "'rumdl fmt --help' did not exit successfully");
    assert!(
        stdout.contains("Files or directories to format"),
        "fmt help should describe formatting targets"
    );
    assert!(
        !stdout.contains("-f, --fix"),
        "fmt help should not expose the implementation-detail --fix flag"
    );
    assert!(
        !stdout.contains("--fail-on"),
        "fmt help should not expose irrelevant fail-on behavior"
    );
}

#[test]
fn test_check_help_prefers_canonical_lint_flags() {
    let rumdl_exe = env!("CARGO_BIN_EXE_rumdl");
    let output = Command::new(rumdl_exe)
        .args(["check", "--help"])
        .output()
        .expect("Failed to execute 'rumdl check --help'");
    let stdout = String::from_utf8_lossy(&output.stdout).to_string();

    assert!(
        output.status.success(),
        "'rumdl check --help' did not exit successfully"
    );
    assert!(
        stdout.contains("Files or directories to check"),
        "check help should describe lint targets"
    );
    assert!(
        !stdout.contains("Files or directories to check or format"),
        "check help should no longer describe formatting targets"
    );
    assert!(
        !stdout.contains("-o, --output <OUTPUT>"),
        "check help should hide the legacy --output alias"
    );
    assert!(
        !stdout.contains("--check"),
        "check help should hide the formatter-style compatibility flag"
    );
    assert!(
        !stdout.contains("\n      --isolated"),
        "check help should not expose --isolated as its own option line"
    );
}

#[test]
fn test_server_with_config_flag_does_not_panic() {
    // Regression test for #607. Before the fix, the Server subcommand
    // declared its own `config: Option<String>` arg which collided with
    // the global `config: Vec<SingleConfigArgument>` introduced for
    // inline TOML overrides. clap stored the value under the global
    // definition, then panicked when the Server destructure asked for
    // it as Option<String>.
    let rumdl_exe = env!("CARGO_BIN_EXE_rumdl");
    let output = Command::new(rumdl_exe)
        .args(["server", "-c", "/nonexistent/path/that/should/not/exist/.rumdl.toml"])
        .output()
        .expect("Failed to execute 'rumdl server -c <path>'");
    let stderr = String::from_utf8_lossy(&output.stderr).to_string();

    assert!(
        !stderr.contains("Mismatch between definition and access"),
        "rumdl server -c <path> panicked due to clap argument name collision: {stderr}"
    );
    assert!(
        !output.status.success(),
        "rumdl server with non-existent config should exit non-zero, stderr: {stderr}"
    );
    assert!(
        stderr.to_lowercase().contains("config file not found")
            || stderr.to_lowercase().contains("configuration file not found"),
        "expected a 'config file not found' error, got: {stderr}"
    );
}

#[test]
fn test_server_exits_with_stdin_open() {
    use std::io::Write;
    use std::process::Stdio;
    use std::time::{Duration, Instant};

    // #1131: some editors wait for the server to exit before closing stdin.
    let mut child = Command::new(env!("CARGO_BIN_EXE_rumdl"))
        .args(["server", "--no-config"])
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    let body = r#"{"jsonrpc":"2.0","method":"exit"}"#;
    let stdin = child.stdin.as_mut().unwrap();
    write!(stdin, "Content-Length: {}\r\n\r\n{body}", body.len()).unwrap();

    // Child::wait closes stdin, which would mask the hang.
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            assert!(status.success(), "rumdl server exited with {status}");
            return;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("rumdl server did not exit while stdin was open");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn test_server_loads_config_passed_via_short_c_flag() {
    // Regression test for the v0.1.85 silent-drop variant of #607: even when the
    // Server subcommand declared its own `--config` alongside the global one
    // (both `Option<String>`), clap could route the parsed value to the global
    // slot, leaving the subcommand-level `config` unset. handle_server then
    // received `None` and the LSP started without honouring the user's file.
    //
    // After the fix, the global flag is the single source of truth, so
    // `rumdl server -c <path>` must end up loading <path>. We assert this by
    // spawning the binary with verbose logging, sending an LSP `initialize`,
    // and looking for the "Loaded rumdl config from: <path>" message that
    // `load_configuration` emits when an explicit config_path is honored.
    use std::io::Write;
    use std::process::Stdio;

    let temp = tempdir().unwrap();
    let config_path = temp.path().join("custom.rumdl.toml");
    fs::write(
        &config_path,
        "[global]\ndisable = [\"MD013\"]\n\n[MD060]\nenabled = true\n",
    )
    .unwrap();

    let rumdl_exe = env!("CARGO_BIN_EXE_rumdl");
    let mut child = Command::new(rumdl_exe)
        .args(["server", "-v", "-c"])
        .arg(&config_path)
        .env("RUST_LOG", "info")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("Failed to spawn 'rumdl server -c <path>'");

    // Send a minimal LSP initialize so load_configuration runs. rootUri is null on
    // purpose: load_configuration honours the `-c` path independently of the
    // workspace root, and embedding a Windows path (with `\`) into a JSON string
    // would produce invalid JSON escape sequences and break parsing.
    let init = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"capabilities":{},"rootUri":null,"processId":null}}"#.to_string();
    let frame = format!("Content-Length: {}\r\n\r\n{}", init.len(), init);
    let stdin = child.stdin.as_mut().expect("stdin should be piped");
    stdin.write_all(frame.as_bytes()).unwrap();
    stdin.flush().unwrap();

    // Give the server time to initialize and emit the load log.
    std::thread::sleep(std::time::Duration::from_millis(1500));

    let _ = child.kill();
    let output = child.wait_with_output().expect("child should be reapable");
    let stderr = String::from_utf8_lossy(&output.stderr).to_string();

    // The logged path representation can vary by platform (separators,
    // canonicalization), so assert on the load message plus the unique config file
    // name rather than the full path string.
    let config_file_name = config_path.file_name().unwrap().to_string_lossy().to_string();
    assert!(
        stderr.contains("Loaded rumdl config from:") && stderr.contains(&config_file_name),
        "rumdl server -c <path> did not honour the config file. \
         Expected stderr to mention loading '{config_file_name}', got:\n{stderr}"
    );
    assert!(
        !stderr.contains("Mismatch between definition and access"),
        "rumdl server -c <path> panicked due to clap argument name collision: {stderr}"
    );
}

#[test]
fn test_server_help_hides_stdio_compat_flag() {
    let rumdl_exe = env!("CARGO_BIN_EXE_rumdl");
    let output = Command::new(rumdl_exe)
        .args(["server", "--help"])
        .output()
        .expect("Failed to execute 'rumdl server --help'");
    let stdout = String::from_utf8_lossy(&output.stdout).to_string();

    assert!(
        output.status.success(),
        "'rumdl server --help' did not exit successfully"
    );
    assert!(
        !stdout.contains("--stdio"),
        "server help should not expose the default stdio compatibility flag"
    );
    assert!(stdout.contains("--port"), "server help should still expose TCP mode");
}

#[test]
fn test_rule_command_json_output_all_rules() {
    let rumdl_exe = env!("CARGO_BIN_EXE_rumdl");
    let output = Command::new(rumdl_exe)
        .args(["rule", "--output-format", "json"])
        .output()
        .expect("Failed to execute 'rumdl rule --output-format json'");
    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    assert!(
        output.status.success(),
        "'rumdl rule --output-format json' did not exit successfully"
    );

    // Parse the JSON output
    let rules: serde_json::Value = serde_json::from_str(&stdout).expect("Failed to parse JSON output");
    assert!(rules.is_array(), "Expected JSON array");
    let rules_array = rules.as_array().unwrap();
    assert!(!rules_array.is_empty(), "Expected at least one rule");

    // Check structure of first rule
    let first_rule = &rules_array[0];
    assert!(first_rule.get("code").is_some(), "Missing 'code' field");
    assert!(first_rule.get("name").is_some(), "Missing 'name' field");
    assert!(first_rule.get("aliases").is_some(), "Missing 'aliases' field");
    assert!(first_rule.get("summary").is_some(), "Missing 'summary' field");
    assert!(first_rule.get("category").is_some(), "Missing 'category' field");
    assert!(first_rule.get("fix").is_some(), "Missing 'fix' field");
    assert!(
        first_rule.get("fix_availability").is_some(),
        "Missing 'fix_availability' field"
    );
    assert!(first_rule.get("url").is_some(), "Missing 'url' field");

    // Verify MD001 is present
    let md001 = rules_array
        .iter()
        .find(|r| r.get("code").and_then(|c| c.as_str()) == Some("MD001"));
    assert!(md001.is_some(), "MD001 not found in rules");
    let md001 = md001.unwrap();
    assert_eq!(md001.get("name").and_then(|n| n.as_str()), Some("heading-increment"));
    assert_eq!(md001.get("category").and_then(|c| c.as_str()), Some("heading"));
    assert!(
        md001.get("url").and_then(|u| u.as_str()).unwrap().contains("rumdl.dev"),
        "URL should contain rumdl.dev"
    );
}

#[test]
fn test_rule_command_json_output_single_rule() {
    let rumdl_exe = env!("CARGO_BIN_EXE_rumdl");
    let output = Command::new(rumdl_exe)
        .args(["rule", "MD041", "--output-format", "json"])
        .output()
        .expect("Failed to execute 'rumdl rule MD041 --output-format json'");
    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    assert!(
        output.status.success(),
        "'rumdl rule MD041 --output-format json' did not exit successfully"
    );

    // Parse the JSON output (single object, not array)
    let rule: serde_json::Value = serde_json::from_str(&stdout).expect("Failed to parse JSON output");
    assert!(rule.is_object(), "Expected JSON object for single rule");

    assert_eq!(rule.get("code").and_then(|c| c.as_str()), Some("MD041"));
    // MD041 answers to two names; the reported one is the name its documentation
    // leads with, and the other is listed as an alias.
    assert_eq!(rule.get("name").and_then(|n| n.as_str()), Some("first-line-heading"));
    let aliases = rule.get("aliases").and_then(|a| a.as_array()).unwrap();
    assert!(aliases.iter().any(|a| a.as_str() == Some("first-line-h1")));
    assert!(
        !aliases.iter().any(|a| a.as_str() == Some("first-line-heading")),
        "the reported name is not repeated among the aliases: {aliases:?}"
    );
    assert_eq!(
        rule.get("url").and_then(|u| u.as_str()),
        Some("https://rumdl.dev/md041/")
    );
}

#[test]
fn test_rule_command_json_fix_availability_values() {
    let rumdl_exe = env!("CARGO_BIN_EXE_rumdl");
    let output = Command::new(rumdl_exe)
        .args(["rule", "--output-format", "json"])
        .output()
        .expect("Failed to execute 'rumdl rule --output-format json'");
    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    let rules: Vec<serde_json::Value> = serde_json::from_str(&stdout).expect("Failed to parse JSON");

    // Verify fix_availability values are one of the expected values
    for rule in &rules {
        let fix_avail = rule.get("fix_availability").and_then(|f| f.as_str()).unwrap();
        assert!(
            matches!(fix_avail, "Always" | "Sometimes" | "None"),
            "Unexpected fix_availability value: {} for rule {}",
            fix_avail,
            rule.get("code").and_then(|c| c.as_str()).unwrap_or("unknown")
        );
    }

    // Verify at least one unfixable rule exists (MD033 - no-inline-html)
    let md033 = rules
        .iter()
        .find(|r| r.get("code").and_then(|c| c.as_str()) == Some("MD033"));
    assert!(md033.is_some(), "MD033 not found");
    assert_eq!(
        md033.unwrap().get("fix_availability").and_then(|f| f.as_str()),
        Some("None")
    );
}

#[test]
fn test_rule_command_fixable_filter() {
    let rumdl_exe = env!("CARGO_BIN_EXE_rumdl");
    let output = Command::new(rumdl_exe)
        .args(["rule", "--fixable", "--output-format", "json"])
        .output()
        .expect("Failed to execute 'rumdl rule --fixable'");
    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    let rules: Vec<serde_json::Value> = serde_json::from_str(&stdout).expect("Failed to parse JSON");

    // All returned rules should be fixable (Always or Sometimes)
    for rule in &rules {
        let fix_avail = rule.get("fix_availability").and_then(|f| f.as_str()).unwrap();
        assert!(
            matches!(fix_avail, "Always" | "Sometimes"),
            "Non-fixable rule {} returned with --fixable filter",
            rule.get("code").and_then(|c| c.as_str()).unwrap_or("unknown")
        );
    }

    // Should not include MD033 (no-inline-html) which has fix_availability = None
    let has_md033 = rules
        .iter()
        .any(|r| r.get("code").and_then(|c| c.as_str()) == Some("MD033"));
    assert!(!has_md033, "MD033 should not be included with --fixable filter");
}

#[test]
fn test_rule_command_category_filter() {
    let rumdl_exe = env!("CARGO_BIN_EXE_rumdl");
    let output = Command::new(rumdl_exe)
        .args(["rule", "--category", "heading", "--output-format", "json"])
        .output()
        .expect("Failed to execute 'rumdl rule --category heading'");
    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    let rules: Vec<serde_json::Value> = serde_json::from_str(&stdout).expect("Failed to parse JSON");

    assert!(!rules.is_empty(), "Should return at least one heading rule");

    // All returned rules should have category "heading"
    for rule in &rules {
        let category = rule.get("category").and_then(|c| c.as_str()).unwrap();
        assert_eq!(
            category,
            "heading",
            "Rule {} has category {} instead of heading",
            rule.get("code").and_then(|c| c.as_str()).unwrap_or("unknown"),
            category
        );
    }

    // Should include MD001 (heading-increment)
    let has_md001 = rules
        .iter()
        .any(|r| r.get("code").and_then(|c| c.as_str()) == Some("MD001"));
    assert!(has_md001, "MD001 should be included with --category heading");
}

#[test]
fn test_rule_command_combined_filters() {
    let rumdl_exe = env!("CARGO_BIN_EXE_rumdl");
    let output = Command::new(rumdl_exe)
        .args(["rule", "--fixable", "--category", "heading", "--output-format", "json"])
        .output()
        .expect("Failed to execute 'rumdl rule --fixable --category heading'");
    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    let rules: Vec<serde_json::Value> = serde_json::from_str(&stdout).expect("Failed to parse JSON");

    assert!(!rules.is_empty(), "Should return at least one fixable heading rule");

    // All returned rules should be fixable AND have category heading
    for rule in &rules {
        let fix_avail = rule.get("fix_availability").and_then(|f| f.as_str()).unwrap();
        let category = rule.get("category").and_then(|c| c.as_str()).unwrap();

        assert!(
            matches!(fix_avail, "Always" | "Sometimes"),
            "Rule {} should be fixable",
            rule.get("code").and_then(|c| c.as_str()).unwrap_or("unknown")
        );
        assert_eq!(
            category,
            "heading",
            "Rule {} should have category heading",
            rule.get("code").and_then(|c| c.as_str()).unwrap_or("unknown")
        );
    }
}

#[test]
fn test_rule_command_json_lines_format() {
    let rumdl_exe = env!("CARGO_BIN_EXE_rumdl");
    let output = Command::new(rumdl_exe)
        .args(["rule", "--output-format", "json-lines"])
        .output()
        .expect("Failed to execute 'rumdl rule --output-format json-lines'");
    let stdout = String::from_utf8_lossy(&output.stdout).to_string();

    // Each line should be valid JSON
    let lines: Vec<&str> = stdout.lines().collect();
    assert!(!lines.is_empty(), "Should output at least one line");

    for (i, line) in lines.iter().enumerate() {
        let rule: serde_json::Value =
            serde_json::from_str(line).unwrap_or_else(|e| panic!("Line {i} is not valid JSON: {e}"));
        assert!(rule.get("code").is_some(), "Line {i} missing 'code' field");
        assert!(rule.get("name").is_some(), "Line {i} missing 'name' field");
    }

    // First line should be MD001
    let first: serde_json::Value = serde_json::from_str(lines[0]).unwrap();
    assert_eq!(
        first.get("code").and_then(|c| c.as_str()),
        Some("MD001"),
        "First line should be MD001"
    );
}

#[test]
fn test_rule_command_explain_flag() {
    let dir = tempdir().unwrap();
    let json = |args: &[&str]| {
        let result = cargo_bin_cmd!("rumdl")
            .current_dir(dir.path())
            .args(args)
            .assert()
            .success();
        serde_json::from_slice::<serde_json::Value>(&result.get_output().stdout).unwrap()
    };

    let summary = json(&["rule", "--output-format", "json", "MD007"]);
    assert_eq!(summary["code"], "MD007");
    assert!(summary.get("explanation").is_none());

    let mut full = json(&["rule", "--output-format", "json", "--explain", "MD007"]);
    let explanation = full
        .as_object_mut()
        .unwrap()
        .remove("explanation")
        .expect("missing MD007 explanation");
    assert_eq!(explanation, include_str!("../../docs/md007.md"));
    assert_eq!(full, summary);
}

#[test]
fn rule_explain_ignores_local_docs() {
    let dir = tempdir().unwrap();
    fs::create_dir(dir.path().join("docs")).unwrap();
    fs::write(dir.path().join("docs/md007.md"), "# Local page\n\nUnrelated text").unwrap();

    cargo_bin_cmd!("rumdl")
        .current_dir(dir.path())
        .args(["rule", "--explain", "ul-indent"])
        .assert()
        .success()
        .stdout(predicate::str::contains(include_str!("../../docs/md007.md")));
}

#[test]
fn rule_explain_json_lines_includes_every_rule_page() {
    let dir = tempdir().unwrap();
    let result = cargo_bin_cmd!("rumdl")
        .current_dir(dir.path())
        .args(["rule", "--output-format", "json-lines", "--explain"])
        .assert()
        .success();
    let output = std::str::from_utf8(&result.get_output().stdout).unwrap();
    let rules = rumdl_lib::rules::all_rules(&rumdl_lib::config::Config::default());
    assert_eq!(output.lines().count(), rules.len());
    for (line, expected) in output.lines().zip(rules) {
        let rule: serde_json::Value = serde_json::from_str(line).unwrap();
        let code = rule["code"].as_str().unwrap();
        assert_eq!(code, expected.name());
        let page = fs::read_to_string(format!("docs/{}.md", code.to_ascii_lowercase())).unwrap();
        assert_eq!(rule["explanation"], page, "wrong explanation for {code}");
    }
}

#[test]
fn rule_and_explain_require_a_valid_rule_identifier() {
    for command in ["rule", "explain"] {
        for query in ["md007", "007", "UL_INDENT"] {
            cargo_bin_cmd!("rumdl")
                .args([command, query])
                .assert()
                .success()
                .stdout(predicate::str::starts_with("MD007 - "));
        }
        for query in ["MDMD007", "0MD07", "007md"] {
            cargo_bin_cmd!("rumdl")
                .args([command, query])
                .assert()
                .code(2)
                .stdout("")
                .stderr(predicate::str::contains(format!("Rule '{query}' not found")));
        }
    }
}

#[test]
fn rule_reports_when_filters_exclude_a_named_rule() {
    for format in ["text", "json", "json-lines"] {
        cargo_bin_cmd!("rumdl")
            .args([
                "rule",
                "MD007",
                "--fixable",
                "--category",
                "list",
                "--output-format",
                format,
            ])
            .assert()
            .success()
            .stdout(predicate::str::contains("MD007"));
        for (query, filter, description) in [
            ("MD007", &["--category", "heading"][..], "category=heading"),
            ("MD024", &["--fixable"][..], "fixable"),
        ] {
            cargo_bin_cmd!("rumdl")
                .args(["rule", query, "--output-format", format])
                .args(filter)
                .assert()
                .code(2)
                .stdout("")
                .stderr(predicate::str::contains(query))
                .stderr(predicate::str::contains(description));
        }
    }
}

#[test]
fn test_rule_command_text_output_with_filters() {
    let rumdl_exe = env!("CARGO_BIN_EXE_rumdl");
    let output = Command::new(rumdl_exe)
        .args(["rule", "--fixable", "--category", "heading"])
        .output()
        .expect("Failed to execute 'rumdl rule --fixable --category heading'");
    let stdout = String::from_utf8_lossy(&output.stdout).to_string();

    // Should show filter info in header
    assert!(stdout.contains("fixable"), "Output should mention fixable filter");
    assert!(stdout.contains("heading"), "Output should mention category filter");

    // Should show total count
    assert!(stdout.contains("Total:"), "Output should show total count");

    // Should include MD001
    assert!(stdout.contains("MD001"), "Should include MD001 in output");
}

#[test]
fn test_rule_command_list_categories() {
    let rumdl_exe = env!("CARGO_BIN_EXE_rumdl");
    let output = Command::new(rumdl_exe)
        .args(["rule", "--list-categories"])
        .output()
        .expect("Failed to execute 'rumdl rule --list-categories'");
    let stdout = String::from_utf8_lossy(&output.stdout).to_string();

    assert!(output.status.success(), "Should exit successfully");
    assert!(stdout.contains("Available categories:"), "Should show header");
    assert!(stdout.contains("heading"), "Should list heading category");
    assert!(stdout.contains("whitespace"), "Should list whitespace category");
    assert!(stdout.contains("rules)"), "Should show rule counts");
}

#[test]
fn test_rule_command_invalid_category_error() {
    let rumdl_exe = env!("CARGO_BIN_EXE_rumdl");
    let output = Command::new(rumdl_exe)
        .args(["rule", "--category", "nonexistent"])
        .output()
        .expect("Failed to execute 'rumdl rule --category nonexistent'");
    let stderr = String::from_utf8_lossy(&output.stderr).to_string();

    assert!(!output.status.success(), "Should exit with error");
    assert!(stderr.contains("Invalid category"), "Should mention invalid category");
    assert!(stderr.contains("Valid categories:"), "Should list valid categories");
    assert!(stderr.contains("heading"), "Should show heading as valid option");
}

#[test]
fn test_rule_command_short_flags() {
    let rumdl_exe = env!("CARGO_BIN_EXE_rumdl");

    // -f is the short form of --fixable. --category has no short form because
    // -c is reserved for the global --config flag.
    let output = Command::new(rumdl_exe)
        .args(["rule", "-f", "--category", "heading", "-o", "json"])
        .output()
        .expect("Failed to execute 'rumdl rule -f --category heading -o json'");
    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    let rules: Vec<serde_json::Value> = serde_json::from_str(&stdout).expect("Failed to parse JSON");

    assert!(!rules.is_empty(), "Should return at least one rule");

    for rule in &rules {
        let fix_avail = rule.get("fix_availability").and_then(|f| f.as_str()).unwrap();
        let category = rule.get("category").and_then(|c| c.as_str()).unwrap();

        assert!(matches!(fix_avail, "Always" | "Sometimes"), "Rule should be fixable");
        assert_eq!(category, "heading", "Rule should be in heading category");
    }
}

#[test]
fn test_config_short_flag_loads_file() {
    // -c is the short alias for --config. This is the conventional short flag
    // in the wider ecosystem (markdownlint-cli, ruff, etc.) and tools like
    // MegaLinter pass it by default.
    let temp_dir = tempfile::tempdir().expect("Failed to create temp dir");
    let config_path = temp_dir.path().join("custom.toml");
    std::fs::write(&config_path, "[global]\ndisable = [\"MD013\"]\n").expect("Failed to write config");

    let md_path = temp_dir.path().join("long.md");
    std::fs::write(
        &md_path,
        "# Heading\n\nThis line is deliberately much longer than eighty characters to trigger MD013 when it is enabled by default.\n",
    )
    .expect("Failed to write markdown file");

    let rumdl_exe = env!("CARGO_BIN_EXE_rumdl");
    let output = Command::new(rumdl_exe)
        .args(["check", "-c"])
        .arg(&config_path)
        .arg(&md_path)
        .output()
        .expect("Failed to execute 'rumdl check -c <path> <file>'");

    assert!(
        output.status.success(),
        "rumdl check -c <path> should succeed when MD013 is disabled in config; stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn test_rule_short_c_with_bogus_path_errors_with_category_hint() {
    // `-c` is the global short alias for `--config`. On the `rule` subcommand,
    // passing a value that isn't a file must fail non-zero so that old
    // invocations like `rumdl rule -c heading` (which used to mean
    // `--category heading`) surface loudly rather than returning unfiltered
    // output. The error must also point users to `--category`.
    let rumdl_exe = env!("CARGO_BIN_EXE_rumdl");
    let output = Command::new(rumdl_exe)
        .args(["rule", "-c", "heading", "-o", "json"])
        .output()
        .expect("Failed to execute 'rumdl rule -c heading -o json'");

    assert!(
        !output.status.success(),
        "rumdl rule -c heading must not succeed when 'heading' is not a config file"
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("config file not found"),
        "stderr should explain the missing path; got: {stderr}"
    );
    assert!(
        stderr.contains("--category"),
        "stderr should hint at --category on the rule subcommand; got: {stderr}"
    );
}

#[test]
fn test_check_with_missing_config_path_exits_non_zero() {
    // A missing --config path must be fatal. Historically `rumdl check`
    // printed "Config error" but still exited 0, silently linting with
    // defaults instead of honoring the user's explicit config choice.
    let temp_dir = tempfile::tempdir().expect("Failed to create temp dir");
    let md_path = temp_dir.path().join("sample.md");
    std::fs::write(&md_path, "# Heading\n").expect("Failed to write markdown file");
    let missing_config = temp_dir.path().join("does-not-exist.toml");

    let rumdl_exe = env!("CARGO_BIN_EXE_rumdl");
    let output = Command::new(rumdl_exe)
        .args(["check", "-c"])
        .arg(&missing_config)
        .arg(&md_path)
        .output()
        .expect("Failed to execute 'rumdl check -c <missing> <file>'");

    assert!(
        !output.status.success(),
        "rumdl check with a missing --config path must exit non-zero"
    );
}

#[test]
fn test_rule_with_valid_config_path_succeeds() {
    // A valid --config path on the rule subcommand should be accepted even
    // though rule currently ignores config contents. Validation is about
    // catching user error, not about requiring every subcommand to consume
    // the config.
    let temp_dir = tempfile::tempdir().expect("Failed to create temp dir");
    let config_path = temp_dir.path().join("ok.toml");
    std::fs::write(&config_path, "[global]\n").expect("Failed to write config");

    let rumdl_exe = env!("CARGO_BIN_EXE_rumdl");
    let output = Command::new(rumdl_exe)
        .args(["rule", "-c"])
        .arg(&config_path)
        .args(["-o", "json"])
        .output()
        .expect("Failed to execute 'rumdl rule -c <valid> -o json'");

    assert!(
        output.status.success(),
        "rumdl rule with a valid --config path should succeed; stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn test_config_command_lists_options() {
    let rumdl_exe = env!("CARGO_BIN_EXE_rumdl");
    let output = Command::new(rumdl_exe)
        .arg("config")
        .output()
        .expect("Failed to execute 'rumdl config'");
    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    assert!(output.status.success(), "'rumdl config' did not exit successfully");
    assert!(stdout.contains("[global]"), "Output missing [global] section");
    assert!(
        stdout.contains("enable =") || stdout.contains("disable =") || stdout.contains("exclude ="),
        "Output missing expected config keys"
    );
}

#[test]
fn test_version_command_prints_version() {
    let rumdl_exe = env!("CARGO_BIN_EXE_rumdl");
    let output = Command::new(rumdl_exe)
        .arg("version")
        .output()
        .expect("Failed to execute 'rumdl version'");
    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    assert!(output.status.success(), "'rumdl version' did not exit successfully");
    assert!(stdout.contains("rumdl"), "Output missing 'rumdl' in version output");
    assert!(stdout.contains('.'), "Output missing version number");
}

#[test]
fn test_config_get_subcommand() {
    use std::fs;
    use std::process::Command;
    use tempfile::tempdir;

    let temp_dir = tempdir().unwrap();
    let config_path = temp_dir.path().join(".rumdl.toml");
    let config_content = r#"
[global]
exclude = ["docs/temp", "node_modules"]

[MD013]
line_length = 123
"#;
    fs::write(&config_path, config_content).unwrap();

    let rumdl_exe = env!("CARGO_BIN_EXE_rumdl");
    let run_cmd = |args: &[&str]| -> (bool, String, String) {
        let output = Command::new(rumdl_exe)
            .current_dir(temp_dir.path())
            .args(args)
            .output()
            .expect("Failed to execute command");
        let stdout = String::from_utf8_lossy(&output.stdout).to_string();
        let stderr = String::from_utf8_lossy(&output.stderr).to_string();
        (output.status.success(), stdout, stderr)
    };

    // Test global.exclude
    let (success, stdout, stderr) = run_cmd(&["config", "get", "global.exclude"]);
    assert!(success, "config get global.exclude should succeed, stderr: {stderr}");
    assert!(
        stdout.contains("global.exclude = [\"docs/temp\", \"node_modules\"] [from project config]"),
        "Unexpected output: {stdout}. Stderr: {stderr}"
    );

    // Test MD013.line_length
    let (success, stdout, stderr) = run_cmd(&["config", "get", "MD013.line_length"]);
    assert!(success, "config get MD013.line_length should succeed, stderr: {stderr}");
    assert!(
        stdout.contains("MD013.line-length = 123 [from project config]"),
        "Unexpected output: {stdout}. Stderr: {stderr}"
    );

    // Test unknown key
    let (success, _stdout, stderr) = run_cmd(&["config", "get", "global.unknown"]);
    assert!(!success, "config get global.unknown should fail");
    assert!(
        stderr.contains("Unknown global key: unknown"),
        "Unexpected stderr: {stderr}"
    );

    let (success, _stdout, stderr) = run_cmd(&["config", "get", "MD999.line_length"]);
    assert!(!success, "config get MD999.line_length should fail");
    assert!(
        stderr.contains("Unknown config key: MD999.line-length"),
        "Unexpected stderr: {stderr}"
    );

    let (success, _stdout, stderr) = run_cmd(&["config", "get", "notavalidkey"]);
    assert!(!success, "config get notavalidkey should fail");
    assert!(stderr.contains("notavalidkey"), "Unexpected stderr: {stderr}");
}

#[test]
fn test_config_command_defaults_prints_only_defaults() {
    let temp_dir = setup_test_files();
    let base_path = temp_dir.path();
    let rumdl_exe = env!("CARGO_BIN_EXE_rumdl");

    // Write a .rumdl.toml with non-defaults to ensure it is ignored
    let config_content = r#"
[global]
enable = ["MD013"]
exclude = ["docs/temp"]
"#;
    create_config(base_path, config_content);

    // Run 'rumdl config --defaults' (should ignore .rumdl.toml)
    let output = Command::new(rumdl_exe)
        .current_dir(base_path)
        .args(["config", "--defaults"])
        .output()
        .expect("Failed to execute 'rumdl config --defaults'");
    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).to_string();
    assert!(
        output.status.success(),
        "'rumdl config --defaults' did not exit successfully: {stderr}"
    );
    // [global] should be at the top
    assert!(
        stdout.trim_start().starts_with("[global]"),
        "Output should start with [global], got: {}",
        &stdout[..stdout.find('\n').unwrap_or(stdout.len())]
    );
    // Should contain provenance annotation [from default]
    assert!(
        stdout.contains("[from default]"),
        "Output should contain provenance annotation [from default]"
    );
    // Should not mention .rumdl.toml
    assert!(!stdout.contains(".rumdl.toml"), "Output should not mention .rumdl.toml");
    assert!(stdout.lines().any(|line| line.starts_with("disable = []")));
    assert!(!stdout.lines().any(|line| line.starts_with("enable =")));
    // Output is NOT valid TOML (annotated), so do not parse as TOML
}

#[test]
fn test_config_command_defaults_output_toml_is_valid() {
    use toml::Value;
    let temp_dir = setup_test_files();
    let base_path = temp_dir.path();
    let rumdl_exe = env!("CARGO_BIN_EXE_rumdl");

    // Write a .rumdl.toml with non-defaults to ensure it is ignored
    let config_content = r#"
[global]
enable = ["MD013"]
exclude = ["docs/temp"]
"#;
    create_config(base_path, config_content);

    // Run 'rumdl config --defaults --output toml' (should ignore .rumdl.toml)
    let output = Command::new(rumdl_exe)
        .current_dir(base_path)
        .args(["config", "--defaults", "--output", "toml"])
        .output()
        .expect("Failed to execute 'rumdl config --defaults --output toml'");
    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).to_string();
    assert!(
        output.status.success(),
        "'rumdl config --defaults --output toml' did not exit successfully: {stderr}"
    );
    // [global] should be at the top
    assert!(
        stdout.trim_start().starts_with("[global]"),
        "Output should start with [global], got: {}",
        &stdout[..stdout.find('\n').unwrap_or(stdout.len())]
    );
    // Should NOT contain provenance annotation [from default]
    assert!(
        !stdout.contains("[from default]"),
        "Output should NOT contain provenance annotation [from default] in TOML output"
    );
    // Should not mention .rumdl.toml
    assert!(!stdout.contains(".rumdl.toml"), "Output should not mention .rumdl.toml");
    let config: Value = toml::from_str(&stdout).expect("defaults must be valid TOML");
    assert!(config["global"]["disable"].as_array().is_some_and(Vec::is_empty));
    assert!(config["global"].get("enable").is_none());
}

#[test]
fn test_config_command_defaults_provenance_annotation_colored() {
    let temp_dir = setup_test_files();
    let base_path = temp_dir.path();
    let rumdl_exe = env!("CARGO_BIN_EXE_rumdl");

    // Write a .rumdl.toml with non-defaults to ensure it is ignored
    let config_content = r#"
[global]
enable = ["MD013"]
exclude = ["docs/temp"]
"#;
    create_config(base_path, config_content);

    // Run 'rumdl config --defaults --color always'
    let output = Command::new(rumdl_exe)
        .current_dir(base_path)
        .args(["config", "--defaults", "--color", "always"])
        .output()
        .expect("Failed to execute 'rumdl config --defaults --color always'");
    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).to_string();
    assert!(
        output.status.success(),
        "'rumdl config --defaults --color always' did not exit successfully: {stderr}"
    );
    // Should contain provenance annotation [from default]
    assert!(
        stdout.contains("[from default]"),
        "Output should contain provenance annotation [from default]"
    );
    // Should contain ANSI color codes for provenance annotation (e.g., dim/gray: \x1b[2m...\x1b[0m)
    let provenance_colored = "\x1b[2m[from default]\x1b[0m";
    assert!(
        stdout.contains(provenance_colored),
        "Provenance annotation [from default] should be colored dim/gray (found: {stdout:?})"
    );
}

#[test]
fn test_stdin_formatting() {
    let rumdl_exe = env!("CARGO_BIN_EXE_rumdl");

    // Test case 1: Format markdown with trailing spaces
    let input = "# Test   \n\nTest paragraph   ";
    let mut cmd = Command::new(rumdl_exe);
    cmd.arg("check").arg("--stdin").arg("--fix").arg("--quiet");
    cmd.stdin(std::process::Stdio::piped());
    cmd.stdout(std::process::Stdio::piped());
    cmd.stderr(std::process::Stdio::piped());

    let mut child = cmd.spawn().expect("Failed to spawn command");

    // Write input to stdin
    use std::io::Write;
    let mut stdin = child.stdin.take().expect("Failed to open stdin");
    stdin.write_all(input.as_bytes()).expect("Failed to write to stdin");
    drop(stdin);

    let output = child.wait_with_output().expect("Failed to wait for command");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);

    // Fixed content should be on stdout
    // Note: MD009 removes all trailing spaces from headings, but preserves 2 spaces
    // for line breaks in regular text (br_spaces: 2)
    // Note: Output will have a trailing newline even if input doesn't
    assert_eq!(stdout, "# Test\n\nTest paragraph\n");
    // --quiet suppresses the summary, not the diagnostics: what was fixed is
    // still reported, exactly as it is when the same document is fixed in place.
    assert!(
        stderr.contains("[MD009] 3 trailing spaces found [fixed]"),
        "quiet mode must still report what was fixed. stderr: {stderr}"
    );
    assert!(
        stderr.contains("[MD047] File should end with a single newline character [fixed]"),
        "quiet mode must still report what was fixed. stderr: {stderr}"
    );
    assert!(
        !stderr.contains(" remaining"),
        "quiet mode must suppress the summary line. stderr: {stderr}"
    );
    assert!(output.status.success());
}

#[test]
fn test_stdin_formatting_with_remaining_issues() {
    let rumdl_exe = env!("CARGO_BIN_EXE_rumdl");

    // Test case with fixable issues (trailing spaces) and unfixable issues (duplicate heading)
    let input = "# Test   \n## Test\n# Test";
    let mut cmd = Command::new(rumdl_exe);
    cmd.arg("check").arg("--stdin").arg("--fix");
    cmd.stdin(std::process::Stdio::piped());
    cmd.stdout(std::process::Stdio::piped());
    cmd.stderr(std::process::Stdio::piped());

    let mut child = cmd.spawn().expect("Failed to spawn command");

    // Write input to stdin
    use std::io::Write;
    let mut stdin = child.stdin.take().expect("Failed to open stdin");
    stdin.write_all(input.as_bytes()).expect("Failed to write to stdin");
    drop(stdin);

    let output = child.wait_with_output().expect("Failed to wait for command");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);

    // Fixed content should be on stdout
    // Note: MD009 removes all trailing spaces from headings
    // MD001 and MD003 add blank lines around headings
    // Note: Output will have a trailing newline even if input doesn't
    assert_eq!(stdout, "# Test\n\n## Test\n\n## Test\n");
    // Stderr should show [fixed] labels for fixed issues in text mode
    assert!(
        stderr.contains("[fixed]"),
        "Stdin text fix mode must show [fixed] labels on stderr. stderr: {stderr}"
    );
    // Should report remaining issues on stderr
    assert!(stderr.contains("MD024"));
    assert!(stderr.contains("remaining"));
    // Should exit with error due to remaining issues
    assert!(!output.status.success());
}

#[test]
fn test_stdin_fix_with_json_output_format() {
    let rumdl_exe = env!("CARGO_BIN_EXE_rumdl");

    // Stdin with fixable (MD009 trailing spaces) and unfixable (MD024 duplicate heading) issues
    let input = "# Test   \n## Test\n# Test";
    let mut cmd = Command::new(rumdl_exe);
    cmd.args(["check", "--stdin", "--fix", "--output-format", "json"]);
    cmd.stdin(std::process::Stdio::piped());
    cmd.stdout(std::process::Stdio::piped());
    cmd.stderr(std::process::Stdio::piped());

    let mut child = cmd.spawn().expect("Failed to spawn command");

    use std::io::Write;
    let mut stdin = child.stdin.take().expect("Failed to open stdin");
    stdin.write_all(input.as_bytes()).expect("Failed to write to stdin");
    drop(stdin);

    let output = child.wait_with_output().expect("Failed to wait for command");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);

    // Fixed content on stdout (not JSON — stdout is the fixed document)
    assert!(!stdout.is_empty(), "Fixed content should appear on stdout");
    assert!(
        !stdout.starts_with('['),
        "Stdout should be fixed markdown, not JSON. Got: {stdout}"
    );

    // Remaining warnings on stderr should be valid JSON array
    // Parse just the JSON portion (ignore the summary line)
    let json_part = stderr
        .lines()
        .take_while(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join("\n");
    if !json_part.is_empty() {
        let parsed: Result<serde_json::Value, _> = serde_json::from_str(&json_part);
        assert!(
            parsed.is_ok(),
            "Remaining warnings on stderr should be valid JSON. Got: {stderr}"
        );
        let arr = parsed.unwrap();
        assert!(arr.is_array(), "JSON output should be an array");
        // Only remaining (unfixable) warnings should appear
        let warnings = arr.as_array().unwrap();
        for w in warnings {
            let rule = w["rule"].as_str().unwrap_or("");
            assert_ne!(
                rule, "MD009",
                "Fixed rule MD009 should not appear in remaining JSON output"
            );
        }
    }

    // Should exit with error due to remaining issues
    assert!(!output.status.success());
}

#[test]
fn test_stdin_check_without_fix() {
    let rumdl_exe = env!("CARGO_BIN_EXE_rumdl");

    // Test that check mode without --fix reports issues but doesn't output fixed content
    let input = "# Test   \n\nTest   ";
    let mut cmd = Command::new(rumdl_exe);
    cmd.arg("check").arg("--stdin");
    cmd.stdin(std::process::Stdio::piped());
    cmd.stdout(std::process::Stdio::piped());
    cmd.stderr(std::process::Stdio::piped());

    let mut child = cmd.spawn().expect("Failed to spawn command");

    // Write input to stdin
    use std::io::Write;
    let mut stdin = child.stdin.take().expect("Failed to open stdin");
    stdin.write_all(input.as_bytes()).expect("Failed to write to stdin");
    drop(stdin);

    let output = child.wait_with_output().expect("Failed to wait for command");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);

    // The findings are the answer, so they are on stdout as they are for a run
    // over file arguments.
    assert!(stdout.contains("MD009"), "got stdout:\n{stdout}");
    assert!(stdout.contains("trailing spaces"));
    // MD047 is also triggered since input doesn't end with newline
    assert!(stdout.contains("Found 3 issues in <stdin>"));
    assert_eq!(stderr, "", "check mode leaves stderr for problems");
    // Check mode never rewrites the document, so the fixed form must not appear.
    assert!(
        !stdout.contains("# Test\n"),
        "check mode must not emit fixed content, got stdout:\n{stdout}"
    );
    // Should exit with error due to issues
    assert!(!output.status.success());
}

/// Run rumdl with `args`, piping `input` to stdin, and return (stdout, stderr).
fn run_piped(args: &[&str], input: &str) -> (String, String) {
    use std::io::Write;
    use std::process::Stdio;

    let mut child = Command::new(env!("CARGO_BIN_EXE_rumdl"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("failed to spawn rumdl");
    child
        .stdin
        .take()
        .expect("stdin was piped")
        .write_all(input.as_bytes())
        .expect("failed to write to stdin");
    let output = child.wait_with_output().expect("failed to wait for rumdl");
    (
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

#[test]
fn stdin_check_writes_machine_readable_output_to_stdout() {
    // Redirecting stdout is how a machine-readable format is consumed, so the
    // document a caller pipes in must not change which stream carries it.
    let (stdout, stderr) = run_piped(
        &[
            "check",
            "--no-cache",
            "--no-config",
            "--stdin",
            "--output-format",
            "json",
        ],
        "# Test   \n",
    );

    let parsed: serde_json::Value = serde_json::from_str(stdout.trim())
        .unwrap_or_else(|e| panic!("stdout must be the JSON document: {e}, got stdout:\n{stdout}"));
    assert_eq!(
        parsed.as_array().map(Vec::len),
        Some(1),
        "the trailing-space finding is the whole document, got:\n{stdout}"
    );
    assert_eq!(parsed[0]["rule"], "MD009");
    assert_eq!(stderr, "", "nothing is left on stderr to be lost");
}

#[test]
fn stdin_check_keeps_prose_out_of_a_streaming_machine_format() {
    // A batch format writes one document and stops, but a streaming format ends
    // wherever the last finding did, so a trailing summary lands inside the
    // output a caller redirects. Every line of it has to stay machine-readable.
    for format in ["json-lines", "github", "azure", "pylint"] {
        let (stdout, stderr) = run_piped(
            &[
                "check",
                "--no-cache",
                "--no-config",
                "--stdin",
                "--output-format",
                format,
            ],
            "# Test   \n",
        );

        assert!(
            stdout.contains("MD009"),
            "{format} must still report the finding, got stdout:\n{stdout}"
        );
        assert!(
            !stdout.contains("Found 1 issue"),
            "{format} carries no summary prose, got stdout:\n{stdout}"
        );
        assert_eq!(stderr, "", "{format} leaves stderr for problems");
    }

    // json-lines is the one whose whole contract is per-line parseability, so
    // check that rather than trusting the absence of one sentence.
    let (stdout, _) = run_piped(
        &[
            "check",
            "--no-cache",
            "--no-config",
            "--stdin",
            "--output-format",
            "json-lines",
        ],
        "# Test   \n",
    );
    for line in stdout.lines().filter(|l| !l.trim().is_empty()) {
        serde_json::from_str::<serde_json::Value>(line)
            .unwrap_or_else(|e| panic!("every json-lines line is a JSON object: {e}, got line:\n{line}"));
    }

    // The control: a human format still gets the sentence, so the suppression
    // tracks the format rather than switching the summary off everywhere.
    let (human_stdout, _) = run_piped(&["check", "--no-cache", "--no-config", "--stdin"], "# Test   \n");
    assert!(
        human_stdout.contains("Found 1 issue"),
        "the default format keeps its summary, got stdout:\n{human_stdout}"
    );
}

#[test]
fn stdin_check_moves_findings_to_stderr_on_request() {
    // The control for the default above: --stderr is what redirects them, and
    // it means the stream choice is a decision rather than an accident.
    let args = ["check", "--no-cache", "--no-config", "--stdin", "--quiet"];
    let (default_out, default_err) = run_piped(&args, "# Test   \n");
    let (moved_out, moved_err) = run_piped(&[args.as_slice(), ["--stderr"].as_slice()].concat(), "# Test   \n");

    assert!(default_out.contains("MD009"), "got stdout:\n{default_out}");
    assert_eq!(default_err, "");
    assert_eq!(moved_out, "");
    assert_eq!(
        moved_err, default_out,
        "--stderr moves the same text rather than producing different text"
    );
}

fn obsidian_fmt(rules: &str) -> assert_cmd::Command {
    let mut cmd = cargo_bin_cmd!("rumdl");
    cmd.args([
        "fmt",
        "--isolated",
        "--no-cache",
        "--flavor",
        "obsidian",
        "--enable",
        rules,
    ]);
    cmd
}

#[test]
fn obsidian_hidden_examples_do_not_control_visible_formatting() {
    for (rules, config, hidden, visible, expected) in [
        (
            "MD011",
            None,
            "%% (name)[target] %% ",
            "(label)[url]\n",
            "[url](label)\n",
        ),
        (
            "MD044",
            Some("MD044.names = [\"Python\"]"),
            "%% python %% ",
            "python\n",
            "Python\n",
        ),
        ("MD064", None, "%% a   b %% ", "a   b\n", "a b\n"),
        ("MD089", None, "%% 中文abc中文 %% ", "中文abc中文\n", "中文 abc 中文\n"),
        (
            "MD009,MD010",
            None,
            "%%\n  \na\tb   \n\t \n%%\n\nx %% h\t  \ntext %%",
            " v\tv   \n",
            " v    v\n",
        ),
        ("MD018", None, "%%\n##Heading\n%%\n\n", "##Title\n", "## Title\n"),
        (
            "MD020",
            None,
            "> %% [example\n> #title#\n> ](url) %%\n\n> %%\n> #hidden#\n> %%\n\n",
            "> #visible#\n",
            "> # visible #\n",
        ),
        ("MD027", None, "%%\n>   hidden\n%%\n\n", ">   visible\n", "> visible\n"),
        (
            "MD028",
            Some("MD028.fix = true"),
            "%%\n> one\n\n> two\n%%\n\n",
            "> a\n\n> b\n",
            "> a\n>\n> b\n",
        ),
        ("MD035", None, "%%\n***\n\n---\n%%\n\n", "___\n\n***\n", "___\n\n___\n"),
        (
            "MD039",
            None,
            "%% [ test ](x) ![ image ](v) %% ",
            "[ ok ](c)\n",
            "[ok](c)\n",
        ),
        (
            "MD050",
            None,
            "%% __hidden__ **test** %% ",
            "**visible** __next__\n",
            "**visible** **next**\n",
        ),
        (
            "MD033",
            Some("MD033.fix = true"),
            "%% <b>bold</b> %% ",
            "See <b>visible</b>.\n",
            "See **visible**.\n",
        ),
        (
            "MD038",
            None,
            "%% keep ` spaced` %% ",
            "keep ` code` here.\n",
            "keep `code` here.\n",
        ),
        (
            "MD088",
            None,
            "%% \u{201c}hidden\u{201d} %% ",
            "\u{201c}visible\u{201d}\n",
            "\"visible\"\n",
        ),
    ] {
        let mut cmd = obsidian_fmt(rules);
        if let Some(config) = config {
            cmd.args(["--config", config]);
        }
        cmd.arg("-")
            .write_stdin(format!("{hidden}{visible}"))
            .assert()
            .success()
            .stdout(format!("{hidden}{expected}"));
    }
}

#[test]
fn md014_shell_prompts_follow_the_fence_and_flavor() {
    for (flavor, input) in [
        ("standard", "~~~console\n$ echo real\n~~~\n"),
        (
            "azure_devops",
            "```markdown\n::: mermaid\n```\n\n```bash\n$ echo real\n```\n",
        ),
        (
            "mkdocs",
            "<div markdown=\"span\">\n~~~bash\n$ echo literal\n~~~\n</div>\n",
        ),
        (
            "mkdocs",
            "```markdown\n=== \"Linux\"\n\n    ~~~console\n    $ echo literal\n    ~~~\n```\n",
        ),
        (
            "mkdocs",
            "!!! note\n\n    ~~~\n\n!!! warning\n\n    ```bash\n    $ echo real\n    ```\n",
        ),
        ("azure_devops", "::: markdown\n~~~console\n$ echo literal\n~~~\n:::\n"),
        (
            "standard",
            "```~bash\n$ echo literal\n```\n\n```shell\n$ echo real\n```\n",
        ),
        (
            "standard",
            "~~~markdown\n```console\n$ echo literal\n```\n~~~\n\n~~~console\r\n\t$ echo real\r\n~~~\r\n",
        ),
        ("mkdocs", "!!! note\n\n    ```bash\n    $ echo real\n    ```\n"),
        ("mkdocs", "=== \"Linux\"\n\n    ```bash\n    $ echo real\n    ```\n"),
        ("mdx", "<Pane>\n```bash\n$ echo real\n```\n</Pane>\n"),
    ] {
        cargo_bin_cmd!("rumdl")
            .args([
                "fmt",
                "--isolated",
                "--no-cache",
                "--flavor",
                flavor,
                "--enable",
                "MD014",
                "-",
            ])
            .write_stdin(input)
            .assert()
            .success()
            .stdout(input.replace("$ echo real", "echo real"));
    }
}

#[test]
fn obsidian_hidden_links_are_not_diagnostic_targets() {
    let dir = tempdir().unwrap();
    let example = "[empty]() ![](missing.png) [click here](x) [ref][nope] ![alt][missing]";
    let hidden = format!("%% {example} %%\n\n%%\n{example}\n\n[unused]: page.md\n\n%%\n");
    let check = |text: &str| {
        fs::write(dir.path().join("a.md"), text).unwrap();
        cargo_bin_cmd!("rumdl")
            .current_dir(dir.path())
            .args([
                "check",
                "--isolated",
                "--no-cache",
                "--flavor",
                "obsidian",
                "--enable",
                "MD042,MD045,MD052,MD053,MD057,MD059",
                "a.md",
            ])
            .assert()
    };
    check(&hidden).success();
    let result = check(&format!("{hidden}\n{example}\n\n[unused]: page.md\n")).code(1);
    let report = String::from_utf8_lossy(&result.get_output().stdout);
    for rule in ["MD042", "MD045", "MD052", "MD053", "MD057", "MD059"] {
        assert!(report.contains(rule), "{rule} missing from {report}");
    }
    let visible_line = hidden.lines().count() + 2;
    assert!(report.contains(&format!("a.md:{visible_line}:44: [MD052]")), "{report}");
    assert!(
        report.contains(&format!("a.md:{}:1: [MD053]", visible_line + 2)),
        "{report}"
    );
}

#[test]
fn obsidian_hidden_closing_tags_cannot_end_a_visible_html_fix() {
    let input = "See <b>visible %% hidden</b> %% end</b>.\n";
    obsidian_fmt("MD033")
        .args(["--config", "MD033.fix = true", "-"])
        .write_stdin(input)
        .assert()
        .success()
        .stdout(input);
}

#[test]
fn obsidian_hidden_footnotes_do_not_escape_or_affect_order() {
    cargo_bin_cmd!("rumdl")
        .args([
            "check",
            "--isolated",
            "--no-cache",
            "--flavor",
            "obsidian",
            "--enable",
            "MD067",
            "-",
        ])
        .write_stdin("ref [^hidden] [^a]\n\n%%\n[^hidden]: hidden\n%%\n\n[^a]: alpha\n")
        .assert()
        .success();
    for hidden in [
        "%%\nref [^2] and [^1]\n\n[^1]: first\n[^2]: next\n%%\n\n",
        "%% [^a] %% ",
    ] {
        obsidian_fmt("MD067")
            .arg("-")
            .write_stdin(format!("{hidden}ref [^b] [^a]\n\n[^a]: alpha\n[^b]: beta\n"))
            .assert()
            .success()
            .stdout(format!("{hidden}ref [^b] [^a]\n\n[^b]: beta\n[^a]: alpha\n"));
    }
    let continuation = "ref [^b] [^a]\n\n[^a]: alpha\n[^b]: beta\n%%\nsecret\n%%\n";
    obsidian_fmt("MD067")
        .arg("-")
        .write_stdin(continuation)
        .assert()
        .success()
        .stdout(continuation);
}

#[test]
fn obsidian_hidden_footnotes_are_excluded_from_validation() {
    cargo_bin_cmd!("rumdl")
        .args([
            "check",
            "--isolated",
            "--no-cache",
            "--flavor",
            "obsidian",
            "--enable",
            "MD066,MD068",
            "-",
        ])
        .write_stdin("Text %% [^z] %% end.\n\n%%\nmissing [^z]\n\n[^a]: unused\n[^b]:\n%%\n")
        .assert()
        .success();
}

#[test]
fn obsidian_hidden_command_examples_keep_their_prompts() {
    for hidden in [
        "%%\n```console\n$ echo hidden\n```\n%%\n\n",
        "---\nexample: |\n  ```console\n  $ echo hidden\n  ```\n---\n\n",
        "~~~markdown\n```console\n$ echo hidden\n```\n~~~\n\n",
    ] {
        obsidian_fmt("MD014")
            .arg("-")
            .write_stdin(format!("{hidden}```console\n$ echo visible\n```\n"))
            .assert()
            .success()
            .stdout(format!("{hidden}```console\necho visible\n```\n"));
    }
}

#[test]
fn obsidian_hidden_text_is_a_reflow_boundary() {
    for hidden in [
        "%%\none two three four five six seven eight\n%%",
        "Start %% one two three four five six seven eight %% end.",
    ] {
        obsidian_fmt("MD013")
            .args([
                "--config",
                "MD013.reflow = true",
                "--config",
                "MD013.line-length = 20",
                "-",
            ])
            .write_stdin(format!("{hidden}\n\nHere are several words for a long sentence.\n"))
            .assert()
            .success()
            .stdout(format!("{hidden}\n\nHere are several\nwords for a long\nsentence.\n"));
    }
}

#[test]
fn obsidian_directives_apply_only_outside_comments() {
    let args = [
        "--isolated",
        "--no-cache",
        "--flavor",
        "obsidian",
        "--enable",
        "MD040,MD087,MD098",
        "-",
    ];
    let hidden = "%%\n<!-- rumdl-disable MD998 -->\n<!-- rumdl-disable-file -->\n%%";
    let source = format!("{hidden}\n\n~~~\ncode\n~~~\n");
    let result = cargo_bin_cmd!("rumdl")
        .arg("check")
        .args(args)
        .write_stdin(source)
        .assert()
        .code(1);
    let output = result.get_output();
    let report = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(report.contains("MD040"), "{report}");
    for inactive in ["MD998", "MD098", "MD087"] {
        assert!(!report.contains(inactive), "{report}");
    }

    for prefix in [
        hidden,
        "x %% <!-- rumdl-disable MD040 --> %% y",
        "%%\n<!-- rumdl-disable\nMD040 -->\n%%",
        "%% <!-- rumdl-configure-file {\"MD040\":false} --> %%",
    ] {
        cargo_bin_cmd!("rumdl")
            .arg("fmt")
            .args(args)
            .write_stdin(format!("{prefix}\n\n~~~\ncode\n~~~\n"))
            .assert()
            .success()
            .stdout(format!("{prefix}\n\n~~~text\ncode\n~~~\n"));
    }
    let visible = "%% <!-- rumdl-disable MD040 --> %% <!-- rumdl-disable MD040 -->\n\n~~~\ncode\n~~~\n";
    cargo_bin_cmd!("rumdl")
        .arg("fmt")
        .args(args)
        .write_stdin(visible)
        .assert()
        .success()
        .stdout(visible);
}

#[test]
fn fmt_preserves_hidden_obsidian_links_and_images() {
    obsidian_fmt("MD062")
        .arg("-")
        .write_stdin("%% [hidden]( a ) ![hidden]( b ) %% [real %%note%%]( c )\n")
        .assert()
        .success()
        .stdout("%% [hidden]( a ) ![hidden]( b ) %% [real %%note%%](c)\n");

    let hidden = "%%\n[hidden](hidden.md)\n%%\n\n";
    obsidian_fmt("MD054")
        .args(["--config", "MD054.inline = false"])
        .arg("-")
        .write_stdin(format!("{hidden}[real %%note%%](real.md)\n"))
        .assert()
        .success()
        .stdout(format!("{hidden}[real %%note%%][real-note]\n\n[real-note]: real.md\n"));
}

#[test]
fn fmt_preserves_hidden_obsidian_tables() {
    obsidian_fmt("MD060")
        .arg("-")
        .write_stdin("%% note %% A | B\n---|---\na|b\n")
        .assert()
        .success()
        .stdout("| %% note %% A | B   |\n| ------------ | --- |\n| a            | b   |\n");

    for comment in [
        "%%\nA | B\n---|---\na|b\n%%",
        "> %%\n> A | B\n> ---|---\n> a|b\n> %%",
        "%%\n| A | B |\n| --- | --- |\n| a |\n%%",
    ] {
        obsidian_fmt("MD055,MD056,MD058,MD060")
            .arg("-")
            .write_stdin(format!("{comment}\n\nReal\nA | B\n---|---\na|b\n"))
            .assert()
            .success()
            .stdout(format!(
                "{comment}\n\nReal\n\n| A   | B   |\n| --- | --- |\n| a   | b   |\n"
            ));
    }
}

#[test]
fn fmt_keeps_hidden_obsidian_lists_out_of_visible_list_formatting() {
    for comment in [
        "%%\n-   hidden item\n%%",
        "%%\n1. one\n7. seven\n%%",
        "%%\n+ outer\n   * inner\n%%",
        "%%\n-   hidden %% visible",
        "> %%\n> -   hidden\n> %%",
    ] {
        let prefix = format!("# Page\n\n{comment}\n\nText.\n");
        cargo_bin_cmd!("rumdl")
            .args(["fmt", "--isolated", "--no-cache", "--flavor", "obsidian", "-"])
            .write_stdin(format!("{prefix}-   real item\n"))
            .assert()
            .success()
            .stdout(format!("{prefix}\n- real item\n"));
    }
}

#[test]
fn fmt_keeps_obsidian_comment_fences_separate_from_body_code() {
    for comment in [
        "%%\n~~~\n%%",
        "%%\n```\n-   literal\n```\n%%",
        "> %%\n> ~~~\n> %%",
        "Text %% hidden\n~~~\n%% visible.",
        "%%\n~~~\n<!-- rumdl-disable MD040 -->\n%%",
    ] {
        let prefix = format!("# Page\n\n{comment}\n\n");
        for (input, expected) in [
            ("Body.\n", "Body.\n"),
            ("~~~\nreal\n~~~\n", "~~~text\nreal\n~~~\n"),
            ("~~~text\nreal\n~~~\n", "~~~text\nreal\n~~~\n"),
        ] {
            cargo_bin_cmd!("rumdl")
                .args(["fmt", "--isolated", "--no-cache", "--flavor", "obsidian", "-"])
                .write_stdin(format!("{prefix}{input}"))
                .assert()
                .success()
                .stdout(format!("{prefix}{expected}"));
        }
    }
}

#[test]
fn fmt_keeps_yaml_document_separators_in_code_after_a_thematic_break() {
    for (intro, fence) in [
        ("# Example", "~~~"),
        ("# Example", "```"),
        ("Use this configuration:", "  ~~~"),
    ] {
        let input = format!("---\n\n{intro}\n\n{fence}yaml\n---\nkey: value\n{fence}\n\nBody.\n");
        cargo_bin_cmd!("rumdl")
            .args(["fmt", "--isolated", "--no-cache", "--enable", "MD040,MD046,MD071", "-"])
            .write_stdin(input.clone())
            .assert()
            .success()
            .stdout(input);
    }
}

#[test]
fn fmt_keeps_literal_fences_in_front_matter_separate_from_body_code() {
    for metadata in [
        "---\nexample: |\n  ~~~\n---\n",
        "---\nexample: >-\n\n  literal\n  ~~~\n---\n",
        "---\nexample: &snippet |\n  ~~~\n---\n",
        "---\nexample: !!str |\n  ~~~\n---\n",
        "---\nexample:\n  ~~~\n---\n",
        "---\nexample:\n\n  ~~~\n---\n",
        "---\nog:description: |\n  ~~~\n---\n",
        "---\nexample: plain\n  ~~~\n---\n",
        "---\nexample: |\n  ~~~\n  <!-- rumdl-disable MD040 -->\n  ~~~\n---\n",
        "+++\nexample = '''\n~~~\n'''\n+++\n",
        "---\nexample: |\n  ```\n  code\n  ```\n---\n",
    ] {
        for (body, expected) in [("Body.\n", "Body.\n"), ("~~~\nexample\n", "~~~text\nexample\n~~~\n")] {
            let expected = format!("{metadata}\n# Page\n\n{expected}");
            for input in [format!("{metadata}\n# Page\n\n{body}"), expected.clone()] {
                cargo_bin_cmd!("rumdl")
                    .args(["fmt", "--isolated", "--no-cache", "-"])
                    .write_stdin(input)
                    .assert()
                    .success()
                    .stdout(expected.clone());
            }
        }
    }
}

#[test]
fn stdin_fmt_keeps_stdout_for_the_document() {
    // Fix and format modes are the reason the check-mode stream was ever in
    // question: there stdout carries the rewritten document.
    let (stdout, stderr) = run_piped(&["fmt", "--no-cache", "--no-config", "--stdin"], "#Heading\n");

    assert_eq!(stdout, "# Heading\n", "got stderr:\n{stderr}");
}

#[test]
fn stdin_fix_keeps_prose_out_of_a_machine_format() {
    // In fix mode the rewritten document owns stdout, so stderr is where a
    // machine-readable format is read from and the same rule applies to it.
    // MD009 is fixable and MD045 is not, so a summary has something to report.
    let input = "# Test   \n\n![](img.png)\n";

    let (stdout, stderr) = run_piped(
        &[
            "check",
            "--fix",
            "--no-cache",
            "--no-config",
            "--stdin",
            "--output-format",
            "json",
        ],
        input,
    );
    assert_eq!(stdout, "# Test\n\n![](img.png)\n", "stdout is the fixed document");
    let parsed: serde_json::Value = serde_json::from_str(stderr.trim())
        .unwrap_or_else(|e| panic!("stderr must be the JSON document: {e}, got stderr:\n{stderr}"));
    assert_eq!(parsed[0]["rule"], "MD045", "the unfixable finding remains");

    let (_, stderr) = run_piped(
        &[
            "fmt",
            "--no-cache",
            "--no-config",
            "--stdin",
            "--output-format",
            "json-lines",
        ],
        input,
    );
    for line in stderr.lines().filter(|l| !l.trim().is_empty()) {
        serde_json::from_str::<serde_json::Value>(line)
            .unwrap_or_else(|e| panic!("every json-lines line is a JSON object: {e}, got line:\n{line}"));
    }

    // The control: the default format still reports what the fix did.
    let (_, human_stderr) = run_piped(&["fmt", "--no-cache", "--no-config", "--stdin"], input);
    assert!(
        human_stderr.contains(" remaining"),
        "the default format keeps its summary, got stderr:\n{human_stderr}"
    );
}

#[test]
fn stdin_fix_emits_an_empty_json_document_when_everything_is_fixed() {
    let (stdout, stderr) = run_piped(
        &[
            "check",
            "--fix",
            "--no-cache",
            "--no-config",
            "--stdin",
            "--output-format",
            "json",
        ],
        "# Title   \n",
    );

    assert_eq!(stdout, "# Title\n", "stdout is the fixed document");
    let parsed: serde_json::Value = serde_json::from_str(stderr.trim())
        .unwrap_or_else(|error| panic!("stderr must remain a JSON document: {error}, got {stderr:?}"));
    assert_eq!(parsed, serde_json::json!([]));
}

#[test]
fn test_stdin_formatting_no_issues() {
    let rumdl_exe = env!("CARGO_BIN_EXE_rumdl");

    // Test that formatting mode outputs the original content when there are no issues
    // This was a bug where it would output "No issues found in stdin" instead
    let input = "# Clean Markdown\n\nThis markdown has no issues.\n";
    let mut cmd = Command::new(rumdl_exe);
    cmd.arg("fmt").arg("-").arg("--quiet");
    cmd.stdin(std::process::Stdio::piped());
    cmd.stdout(std::process::Stdio::piped());
    cmd.stderr(std::process::Stdio::piped());

    let mut child = cmd.spawn().expect("Failed to spawn command");

    // Write input to stdin
    use std::io::Write;
    let mut stdin = child.stdin.take().expect("Failed to open stdin");
    stdin.write_all(input.as_bytes()).expect("Failed to write to stdin");
    drop(stdin);

    let output = child.wait_with_output().expect("Failed to wait for command");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);

    // Should output the original content unchanged
    assert_eq!(stdout, input, "fmt should output original content when no issues found");
    // No errors should be on stderr in quiet mode
    assert_eq!(stderr, "");
    assert!(output.status.success());
}

#[test]
fn test_stdin_dash_syntax() {
    let rumdl_exe = env!("CARGO_BIN_EXE_rumdl");

    // Test that '-' works as stdin indicator
    let input = "# Test   \n\nTest   ";
    let mut cmd = Command::new(rumdl_exe);
    cmd.arg("check").arg("-");
    cmd.stdin(std::process::Stdio::piped());
    cmd.stdout(std::process::Stdio::piped());
    cmd.stderr(std::process::Stdio::piped());

    let mut child = cmd.spawn().expect("Failed to spawn command");

    // Write input to stdin
    use std::io::Write;
    let mut stdin = child.stdin.take().expect("Failed to open stdin");
    stdin.write_all(input.as_bytes()).expect("Failed to write to stdin");
    drop(stdin);

    let output = child.wait_with_output().expect("Failed to wait for command");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);

    assert!(stdout.contains("MD009"), "got stdout:\n{stdout}");
    assert!(stdout.contains("trailing spaces"));
    assert!(stdout.contains("Found 3 issues in <stdin>"));
    assert_eq!(stderr, "", "check mode leaves stderr for problems");
}

#[test]
fn test_stdin_filename_flag() {
    let rumdl_exe = env!("CARGO_BIN_EXE_rumdl");

    // Test that --stdin-filename changes the displayed filename in error messages
    let input = "# Test   \n\nTest paragraph   ";
    let mut cmd = Command::new(rumdl_exe);
    cmd.arg("check").arg("-").arg("--stdin-filename").arg("test-file.md");
    cmd.stdin(std::process::Stdio::piped());
    cmd.stdout(std::process::Stdio::piped());
    cmd.stderr(std::process::Stdio::piped());

    let mut child = cmd.spawn().expect("Failed to spawn command");

    // Write input to stdin
    use std::io::Write;
    let mut stdin = child.stdin.take().expect("Failed to open stdin");
    stdin.write_all(input.as_bytes()).expect("Failed to write to stdin");
    drop(stdin);

    let output = child.wait_with_output().expect("Failed to wait for command");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);

    // Should show the custom filename in error messages
    assert!(
        stdout.contains("test-file.md:1:"),
        "Error message should contain custom filename, got stdout:\n{stdout}"
    );
    assert!(
        stdout.contains("test-file.md:3:"),
        "Error message should contain custom filename for line 3"
    );
    assert!(stdout.contains("in test-file.md"), "Summary should use custom filename");
    // Should still detect the issues
    assert!(stdout.contains("MD009"));
    assert_eq!(stderr, "", "check mode leaves stderr for problems");
}

#[test]
fn test_stdin_filename_in_fmt_mode() {
    let rumdl_exe = env!("CARGO_BIN_EXE_rumdl");

    // Test that --stdin-filename also works in fmt mode
    let input = "# Clean Markdown\n\nNo issues here.\n";
    let mut cmd = Command::new(rumdl_exe);
    cmd.arg("fmt")
        .arg("-")
        .arg("--stdin-filename")
        .arg("custom-file.md")
        .arg("--quiet");
    cmd.stdin(std::process::Stdio::piped());
    cmd.stdout(std::process::Stdio::piped());
    cmd.stderr(std::process::Stdio::piped());

    let mut child = cmd.spawn().expect("Failed to spawn command");

    // Write input to stdin
    use std::io::Write;
    let mut stdin = child.stdin.take().expect("Failed to open stdin");
    stdin.write_all(input.as_bytes()).expect("Failed to write to stdin");
    drop(stdin);

    let output = child.wait_with_output().expect("Failed to wait for command");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);

    // In fmt mode with no issues, should output the original content
    assert_eq!(stdout, input, "Should output original content");
    // No errors should be on stderr in quiet mode
    assert_eq!(stderr, "");
    assert!(output.status.success());
}

#[test]
fn test_fmt_dash_syntax() {
    let rumdl_exe = env!("CARGO_BIN_EXE_rumdl");

    // Test that 'fmt -' works for formatting
    let input = "# Test   \n\nTest   ";
    let mut cmd = Command::new(rumdl_exe);
    cmd.arg("fmt").arg("-");
    cmd.stdin(std::process::Stdio::piped());
    cmd.stdout(std::process::Stdio::piped());
    cmd.stderr(std::process::Stdio::piped());

    let mut child = cmd.spawn().expect("Failed to spawn command");

    // Write input to stdin
    use std::io::Write;
    let mut stdin = child.stdin.take().expect("Failed to open stdin");
    stdin.write_all(input.as_bytes()).expect("Failed to write to stdin");
    drop(stdin);

    let output = child.wait_with_output().expect("Failed to wait for command");
    let stdout = String::from_utf8_lossy(&output.stdout);

    // Should output formatted content
    assert_eq!(stdout, "# Test\n\nTest\n");
    // Should exit successfully
    assert!(output.status.success());
}

#[test]
fn test_fmt_command() {
    let rumdl_exe = env!("CARGO_BIN_EXE_rumdl");

    // Test that fmt command works as an alias for check --fix
    let input = "# Test   \n\nTest paragraph   ";
    let mut cmd = Command::new(rumdl_exe);
    cmd.arg("fmt").arg("--stdin").arg("--quiet");
    cmd.stdin(std::process::Stdio::piped());
    cmd.stdout(std::process::Stdio::piped());
    cmd.stderr(std::process::Stdio::piped());

    let mut child = cmd.spawn().expect("Failed to spawn command");

    // Write input to stdin
    use std::io::Write;
    let mut stdin = child.stdin.take().expect("Failed to open stdin");
    stdin.write_all(input.as_bytes()).expect("Failed to write to stdin");
    drop(stdin);

    let output = child.wait_with_output().expect("Failed to wait for command");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);

    // Should output formatted content to stdout (same as check --fix)
    assert_eq!(stdout, "# Test\n\nTest paragraph\n");
    // Quiet drops the summary and keeps the diagnostics, so `fmt` still says what
    // it rewrote rather than changing the document silently.
    assert!(
        stderr.contains("[fixed]"),
        "quiet mode must still report what was fixed. stderr: {stderr}"
    );
    assert!(
        !stderr.contains(" remaining"),
        "quiet mode must suppress the summary line. stderr: {stderr}"
    );
    assert!(output.status.success());
}

#[test]
fn test_fmt_vs_check_fix_exit_codes() {
    let rumdl_exe = env!("CARGO_BIN_EXE_rumdl");

    // Test content with an unfixable violation (MD041 - first line heading)
    // and fixable violations (missing blank line before heading - MD022)
    let input = "Some text\n# Title\n";

    // Test 1: fmt should exit 0 even if unfixable violations remain
    let mut cmd = Command::new(rumdl_exe);
    cmd.arg("fmt").arg("-").arg("--quiet");
    cmd.stdin(std::process::Stdio::piped());
    cmd.stdout(std::process::Stdio::piped());
    cmd.stderr(std::process::Stdio::piped());

    let mut child = cmd.spawn().expect("Failed to spawn fmt command");
    use std::io::Write;
    let mut stdin = child.stdin.take().expect("Failed to open stdin");
    stdin.write_all(input.as_bytes()).expect("Failed to write to stdin");
    drop(stdin);

    let output = child.wait_with_output().expect("Failed to wait for fmt command");
    let stdout = String::from_utf8_lossy(&output.stdout);

    // Should output formatted content (blank line added before heading)
    assert_eq!(stdout, "Some text\n\n# Title\n");
    // fmt should exit 0 even though MD041 violation remains
    assert!(output.status.success(), "fmt should exit 0 on successful formatting");

    // Test 2: check --fix should exit 1 if unfixable violations remain
    let mut cmd = Command::new(rumdl_exe);
    cmd.arg("check").arg("--fix").arg("-").arg("--quiet");
    cmd.stdin(std::process::Stdio::piped());
    cmd.stdout(std::process::Stdio::piped());
    cmd.stderr(std::process::Stdio::piped());

    let mut child = cmd.spawn().expect("Failed to spawn check --fix command");
    let mut stdin = child.stdin.take().expect("Failed to open stdin");
    stdin.write_all(input.as_bytes()).expect("Failed to write to stdin");
    drop(stdin);

    let output = child
        .wait_with_output()
        .expect("Failed to wait for check --fix command");
    let stdout = String::from_utf8_lossy(&output.stdout);

    // Should output formatted content (same as fmt)
    assert_eq!(stdout, "Some text\n\n# Title\n");
    // check --fix should exit 1 because MD041 violation remains
    assert!(
        !output.status.success(),
        "check --fix should exit 1 when unfixable violations remain"
    );
    assert_eq!(output.status.code(), Some(1), "check --fix should exit with code 1");
}

#[test]
fn test_fmt_check_reports_would_fix_without_modifying_file() {
    let temp_dir = tempdir().unwrap();
    let test_file = temp_dir.path().join("test.md");
    fs::write(&test_file, "#Title\n").unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
        .args(["fmt", "--check", test_file.to_str().unwrap(), "--color", "never"])
        .output()
        .expect("Failed to execute rumdl");

    let stdout = String::from_utf8_lossy(&output.stdout);
    let content = fs::read_to_string(&test_file).unwrap();

    assert_eq!(
        output.status.code(),
        Some(1),
        "fmt --check should exit 1 when changes are needed"
    );
    // `#Title` is paragraph text until the space is added, so MD041 reports it
    // as well, and adding the space resolves both
    assert!(
        stdout.contains("Would fix: 2/2 issues in 1 file"),
        "Dry-run formatting should report 'Would fix: 2/2 issues in 1 file'. Got:\n{stdout}"
    );
    assert_eq!(content, "#Title\n", "fmt --check should not modify the file");
}

#[test]
fn test_fmt_dry_run_alias_is_accepted() {
    let temp_dir = tempdir().unwrap();
    let test_file = temp_dir.path().join("test.md");
    fs::write(&test_file, "#Title\n").unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
        .args(["fmt", "--dry-run", test_file.to_str().unwrap(), "--color", "never"])
        .output()
        .expect("Failed to execute rumdl");

    let stdout = String::from_utf8_lossy(&output.stdout);
    let content = fs::read_to_string(&test_file).unwrap();

    assert!(
        output.status.success(),
        "fmt --dry-run should be accepted and complete successfully"
    );
    assert!(
        stdout.contains("---") && stdout.contains("+++"),
        "fmt --dry-run should show a diff. Got:\n{stdout}"
    );
    assert_eq!(content, "#Title\n", "fmt --dry-run should not modify the file");
}

/// Test that --include allows checking files with non-standard extensions (issue #127)
#[test]
fn test_include_nonstandard_extensions() -> Result<(), Box<dyn std::error::Error>> {
    let temp_dir = tempdir()?;
    let dir_path = temp_dir.path();

    // Create files with both standard and non-standard extensions
    fs::write(
        dir_path.join("template.md.jinja"),
        "# Template\n\nThis is a Jinja2 template.\n",
    )?;
    fs::write(
        dir_path.join("regular.md"),
        "# Regular\n\nThis is a regular markdown file.\n",
    )?;
    fs::write(dir_path.join("config.yml.j2"), "# Not markdown\n\nThis is YAML.\n")?;

    // Test 1: Default behavior should only find regular.md
    let mut cmd = cargo_bin_cmd!("rumdl");
    cmd.arg("check").arg(".").arg("--verbose").current_dir(dir_path);

    cmd.assert()
        .success()
        .stdout(predicates::str::contains("Processing file: regular.md"))
        .stdout(predicates::str::contains("template.md.jinja").not())
        .stdout(predicates::str::contains("config.yml.j2").not());

    // Test 2: --include with *.md.jinja should find template.md.jinja
    let mut cmd = cargo_bin_cmd!("rumdl");
    cmd.arg("check")
        .arg(".")
        .arg("--include")
        .arg("**/*.md.jinja")
        .arg("--verbose")
        .current_dir(dir_path);

    cmd.assert()
        .success()
        .stdout(predicates::str::contains("Processing file: template.md.jinja"));

    // Test 3: --include should still respect patterns (not find yml.j2)
    let mut cmd = cargo_bin_cmd!("rumdl");
    cmd.arg("check")
        .arg(".")
        .arg("--include")
        .arg("**/*.md.jinja")
        .arg("--verbose")
        .current_dir(dir_path);

    cmd.assert()
        .success()
        .stdout(predicates::str::contains("config.yml.j2").not());

    Ok(())
}

/// Test that explicit file paths work with non-standard extensions (issue #127)
#[test]
fn test_explicit_path_nonstandard_extensions() -> Result<(), Box<dyn std::error::Error>> {
    let temp_dir = tempdir()?;
    let dir_path = temp_dir.path();

    // Create a file with non-standard extension
    let jinja_file = dir_path.join("template.md.jinja");
    fs::write(&jinja_file, "# Jinja Template\n\nThis should be checked.\n")?;

    // Test: Explicitly providing the file path should work
    let mut cmd = cargo_bin_cmd!("rumdl");
    cmd.arg("check").arg(&jinja_file).arg("--verbose");

    cmd.assert()
        .success()
        .stdout(predicates::str::contains("Processing file:"))
        .stdout(predicates::str::contains("template.md.jinja"));

    Ok(())
}

/// Test that --include works with multiple non-standard extensions
#[test]
fn test_include_multiple_nonstandard_extensions() -> Result<(), Box<dyn std::error::Error>> {
    let temp_dir = tempdir()?;
    let dir_path = temp_dir.path();

    // Create files with various extensions
    fs::write(dir_path.join("template.md.jinja"), "# Jinja\n")?;
    fs::write(dir_path.join("readme.md.tmpl"), "# Template\n")?;
    fs::write(dir_path.join("doc.md.erb"), "# ERB\n")?;
    fs::write(dir_path.join("regular.md"), "# Regular\n")?;

    // Test: Include multiple non-standard extensions
    let mut cmd = cargo_bin_cmd!("rumdl");
    cmd.arg("check")
        .arg(".")
        .arg("--include")
        .arg("**/*.md.jinja,**/*.md.tmpl,**/*.md.erb")
        .arg("--verbose")
        .current_dir(dir_path);

    let output = cmd.output()?;
    let stdout = String::from_utf8_lossy(&output.stdout);

    // Should find all three non-standard extension files
    assert!(stdout.contains("template.md.jinja"), "Should find .md.jinja file");
    assert!(stdout.contains("readme.md.tmpl"), "Should find .md.tmpl file");
    assert!(stdout.contains("doc.md.erb"), "Should find .md.erb file");
    // Should NOT find regular.md (not in include pattern)
    assert!(
        !stdout.contains("regular.md"),
        "Should not find regular.md when using specific --include"
    );

    Ok(())
}

/// Config-file `include` patterns that explicitly name a non-standard
/// extension must reach the same files as the equivalent CLI --include
/// (issue #127: the original fix only covered the CLI flag).
mod config_include_nonstandard_extensions {
    use super::*;

    #[test]
    fn config_include_finds_explicitly_named_extension() {
        let temp_dir = tempdir().unwrap();
        let dir = temp_dir.path();
        create_config(dir, "[global]\ninclude = [\"**/*.md.jinja\"]\n");
        fs::write(dir.join("template.md.jinja"), "#Heading\n").unwrap();
        fs::write(dir.join("config.yml.j2"), "#Not markdown\n").unwrap();

        let mut cmd = cargo_bin_cmd!("rumdl");
        cmd.args(["check", ".", "--no-cache"]).current_dir(dir);
        cmd.assert()
            .failure()
            .stdout(predicates::str::contains("template.md.jinja"))
            .stdout(predicates::str::contains("MD018"))
            .stdout(predicates::str::contains("config.yml.j2").not());
    }

    #[test]
    fn config_include_finds_nested_files() {
        let temp_dir = tempdir().unwrap();
        let dir = temp_dir.path();
        create_config(dir, "[global]\ninclude = [\"**/*.md.jinja\"]\n");
        fs::create_dir_all(dir.join("docs/sub")).unwrap();
        fs::write(dir.join("docs/sub/page.md.jinja"), "#Heading\n").unwrap();

        let mut cmd = cargo_bin_cmd!("rumdl");
        cmd.args(["check", ".", "--no-cache"]).current_dir(dir);
        cmd.assert()
            .failure()
            .stdout(predicates::str::contains("docs/sub/page.md.jinja"));
    }

    #[test]
    fn config_include_mixes_markdown_and_explicit_patterns() {
        let temp_dir = tempdir().unwrap();
        let dir = temp_dir.path();
        create_config(dir, "[global]\ninclude = [\"**/*.md\", \"**/*.md.jinja\"]\n");
        fs::write(dir.join("regular.md"), "#Heading\n").unwrap();
        fs::write(dir.join("template.md.jinja"), "#Heading\n").unwrap();
        fs::write(dir.join("notes.txt"), "#Heading\n").unwrap();

        let mut cmd = cargo_bin_cmd!("rumdl");
        cmd.args(["check", ".", "--no-cache"]).current_dir(dir);
        cmd.assert()
            .failure()
            .stdout(predicates::str::contains("regular.md"))
            .stdout(predicates::str::contains("template.md.jinja"))
            .stdout(predicates::str::contains("notes.txt").not());
    }

    #[test]
    fn config_include_directory_pattern_stays_markdown_only() {
        let temp_dir = tempdir().unwrap();
        let dir = temp_dir.path();
        create_config(dir, "[global]\ninclude = [\"docs/**\"]\n");
        fs::create_dir_all(dir.join("docs")).unwrap();
        fs::write(dir.join("docs/guide.md"), "#Heading\n").unwrap();
        fs::write(dir.join("docs/notes.txt"), "#Heading\n").unwrap();
        fs::write(dir.join("docs/data.json"), "{}\n").unwrap();

        let mut cmd = cargo_bin_cmd!("rumdl");
        cmd.args(["check", ".", "--no-cache"]).current_dir(dir);
        cmd.assert()
            .failure()
            .stdout(predicates::str::contains("docs/guide.md"))
            .stdout(predicates::str::contains("notes.txt").not())
            .stdout(predicates::str::contains("data.json").not());
    }

    #[test]
    fn config_include_bare_wildcard_stays_markdown_only() {
        let temp_dir = tempdir().unwrap();
        let dir = temp_dir.path();
        create_config(dir, "[global]\ninclude = [\"**/*\"]\n");
        fs::write(dir.join("guide.md"), "#Heading\n").unwrap();
        fs::write(dir.join("notes.txt"), "#Heading\n").unwrap();

        let mut cmd = cargo_bin_cmd!("rumdl");
        cmd.args(["check", ".", "--no-cache"]).current_dir(dir);
        cmd.assert()
            .failure()
            .stdout(predicates::str::contains("guide.md"))
            .stdout(predicates::str::contains("notes.txt").not());
    }

    #[test]
    fn config_include_literal_file_name_lints_exactly_that_file() {
        let temp_dir = tempdir().unwrap();
        let dir = temp_dir.path();
        create_config(dir, "[global]\ninclude = [\"templates/NOTES.tmpl\"]\n");
        fs::create_dir_all(dir.join("templates")).unwrap();
        fs::write(dir.join("templates/NOTES.tmpl"), "#Heading\n").unwrap();
        fs::write(dir.join("templates/OTHER.tmpl"), "#Heading\n").unwrap();

        let mut cmd = cargo_bin_cmd!("rumdl");
        cmd.args(["check", ".", "--no-cache"]).current_dir(dir);
        cmd.assert()
            .failure()
            .stdout(predicates::str::contains("templates/NOTES.tmpl"))
            .stdout(predicates::str::contains("OTHER.tmpl").not());
    }

    #[test]
    fn directory_include_does_not_inherit_sibling_explicit_file_names() {
        let temp_dir = tempdir().unwrap();
        let dir = temp_dir.path();
        create_config(dir, "[global]\ninclude = [\"docs/**\", \"templates/NOTES.tmpl\"]\n");
        fs::create_dir_all(dir.join("docs")).unwrap();
        fs::create_dir_all(dir.join("templates")).unwrap();
        fs::write(dir.join("docs/guide.md"), "#Heading\n").unwrap();
        fs::write(dir.join("docs/NOTES.tmpl"), "#Heading\n").unwrap();
        fs::write(dir.join("templates/NOTES.tmpl"), "#Heading\n").unwrap();

        let mut cmd = cargo_bin_cmd!("rumdl");
        cmd.args(["check", ".", "--no-cache"]).current_dir(dir);
        cmd.assert()
            .failure()
            .stdout(predicates::str::contains("docs/guide.md"))
            .stdout(predicates::str::contains("templates/NOTES.tmpl"))
            .stdout(predicates::str::contains("docs/NOTES.tmpl").not());
    }

    #[test]
    fn config_exclude_still_wins_over_explicit_include() {
        let temp_dir = tempdir().unwrap();
        let dir = temp_dir.path();
        create_config(dir, "[global]\ninclude = [\"**/*.md.jinja\"]\nexclude = [\"drafts\"]\n");
        fs::create_dir_all(dir.join("drafts")).unwrap();
        fs::write(dir.join("keep.md.jinja"), "#Heading\n").unwrap();
        fs::write(dir.join("drafts/skip.md.jinja"), "#Heading\n").unwrap();

        let mut cmd = cargo_bin_cmd!("rumdl");
        cmd.args(["check", ".", "--no-cache"]).current_dir(dir);
        cmd.assert()
            .failure()
            .stdout(predicates::str::contains("keep.md.jinja"))
            .stdout(predicates::str::contains("skip.md.jinja").not());
    }

    #[test]
    fn cli_include_still_overrides_config_include() {
        let temp_dir = tempdir().unwrap();
        let dir = temp_dir.path();
        create_config(dir, "[global]\ninclude = [\"**/*.md.jinja\"]\n");
        fs::write(dir.join("template.md.jinja"), "#Heading\n").unwrap();
        fs::write(dir.join("regular.md"), "#Heading\n").unwrap();

        let mut cmd = cargo_bin_cmd!("rumdl");
        cmd.args(["check", ".", "--no-cache", "--include", "**/*.md"])
            .current_dir(dir);
        cmd.assert()
            .failure()
            .stdout(predicates::str::contains("regular.md"))
            .stdout(predicates::str::contains("template.md.jinja").not());
    }

    #[test]
    fn pyproject_include_finds_explicitly_named_extension() {
        let temp_dir = tempdir().unwrap();
        let dir = temp_dir.path();
        fs::write(
            dir.join("pyproject.toml"),
            "[tool.rumdl]\ninclude = [\"**/*.md.jinja\"]\n",
        )
        .unwrap();
        fs::write(dir.join("template.md.jinja"), "#Heading\n").unwrap();

        let mut cmd = cargo_bin_cmd!("rumdl");
        cmd.args(["check", ".", "--no-cache"]).current_dir(dir);
        cmd.assert()
            .failure()
            .stdout(predicates::str::contains("template.md.jinja"));
    }

    #[test]
    fn fmt_fixes_config_included_nonstandard_extension() {
        let temp_dir = tempdir().unwrap();
        let dir = temp_dir.path();
        create_config(dir, "[global]\ninclude = [\"**/*.md.jinja\"]\n");
        fs::write(dir.join("template.md.jinja"), "#Heading\n").unwrap();

        let mut cmd = cargo_bin_cmd!("rumdl");
        cmd.args(["fmt", ".", "--no-cache"]).current_dir(dir);
        cmd.assert().success();

        let fixed = fs::read_to_string(dir.join("template.md.jinja")).unwrap();
        assert_eq!(fixed, "# Heading\n", "fmt should fix the config-included file");
    }
}

/// A rule whose fix is opt-in must be reported as fixable once it is turned on.
///
/// The CLI decides what to mark `[*]`, what to count in `Fixed N/M`, and what to
/// offer in the "run `rumdl fmt`" hint from the rule's declared fix capability.
/// MD041 rewrote the heading level under `fix = true` while still declaring itself
/// unfixable, so the repair happened and the report denied it.
mod md041_opt_in_fix_reporting {
    use std::fs;
    use std::process::Command;
    use tempfile::tempdir;

    fn run(config: &str) -> (String, String) {
        let dir = tempdir().unwrap();
        fs::write(dir.path().join(".rumdl.toml"), config).unwrap();
        fs::write(dir.path().join("test.md"), "## Wrong Level\n\nContent.\n").unwrap();

        let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
            .args(["fmt", "--no-cache", "test.md"])
            .current_dir(dir.path())
            .output()
            .expect("Failed to execute rumdl");

        let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
        let content = fs::read_to_string(dir.path().join("test.md")).unwrap();
        (stdout, content)
    }

    #[test]
    fn test_enabled_fix_is_applied_and_counted() {
        let (stdout, content) = run("[MD041]\nfix = true\n");

        assert_eq!(content, "# Wrong Level\n\nContent.\n", "MD041 should rewrite the level");
        assert!(
            stdout.contains("Fixed: 1/1 issue in 1 file"),
            "the applied fix must be counted, got: {stdout}"
        );
        assert!(
            stdout.contains("[fixed]"),
            "the fixed warning must be marked, got: {stdout}"
        );
    }

    #[test]
    fn test_default_leaves_the_document_alone() {
        let (stdout, content) = run("[MD041]\nlevel = 1\n");

        assert_eq!(
            content, "## Wrong Level\n\nContent.\n",
            "MD041 must not fix without the opt-in"
        );
        assert!(
            !stdout.contains("[fixed]") && !stdout.contains("Fixed: "),
            "nothing was fixed, so nothing should be reported as fixed, got: {stdout}"
        );
    }
}

#[test]
fn md041_configured_front_matter_key_controls_check_and_fmt() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("page.md");
    for (metadata, supplies_title) in [
        ("---\npage-title: Metadata title\n---", true),
        ("+++\npage-title = \"Metadata title\"\n+++", true),
        ("{\n\"page-title\": \"Metadata title\"\n}", true),
        ("---\ntitle: Metadata title\nsummary: page-title\n---", false),
        ("---\npage-title-extra: Metadata title\n---", false),
    ] {
        let source = format!("{metadata}\n\n## Body heading\n");
        std::fs::write(&file, &source).unwrap();
        let run = |command| {
            std::process::Command::new(env!("CARGO_BIN_EXE_rumdl"))
                .args([
                    command,
                    "--isolated",
                    "--no-cache",
                    "--enable",
                    "MD041",
                    "--config",
                    "MD041.front-matter-title = 'page-title'",
                    "--config",
                    "MD041.fix = true",
                ])
                .arg(&file)
                .output()
                .unwrap()
        };

        let check = run("check");
        assert_eq!(
            check.status.code(),
            Some(i32::from(!supplies_title)),
            "{metadata}: {check:?}"
        );
        assert_eq!(
            String::from_utf8_lossy(&check.stdout).contains("[MD041]"),
            !supplies_title
        );

        let fmt = run("fmt");
        assert!(fmt.status.success(), "{metadata}: {fmt:?}");
        let formatted = std::fs::read_to_string(&file).unwrap();
        if supplies_title {
            assert_eq!(formatted, source);
        } else {
            assert!(formatted.starts_with(metadata), "{formatted}");
            assert!(formatted.lines().any(|line| line == "# Body heading"), "{formatted}");
        }
        assert!(run("check").status.success(), "{formatted}");
    }
}

#[test]
fn md041_configured_front_matter_regex_precedence() {
    use std::io::Write;
    use std::process::{Command, Stdio};

    for (selector, pattern, metadata, supplies_title) in [
        ("^page-title:", None, "page-title: Metadata title", true),
        ("title|heading", None, "summary: heading", true),
        ("page-title", Some("^alternate:"), "alternate: Metadata title", true),
        ("page-title", Some("^alternate:"), "page-title: Metadata title", false),
        ("page-title", Some("["), "page-title: Metadata title", true),
        ("[", None, "title: Metadata title", true),
        ("", Some("^page-title:"), "page-title: Metadata title", false),
        ("page-title", Some(""), "summary: Metadata title", true),
    ] {
        let mut command = Command::new(env!("CARGO_BIN_EXE_rumdl"));
        command.args([
            "check",
            "--isolated",
            "--no-cache",
            "--enable",
            "MD041",
            "--config",
            &format!("MD041.front-matter-title = '{selector}'"),
        ]);
        if let Some(pattern) = pattern {
            command.args(["--config", &format!("MD041.front-matter-title-pattern = '{pattern}'")]);
        }
        let mut process = command
            .arg("-")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        write!(process.stdin.take().unwrap(), "---\n{metadata}\n---\n\nBody text.\n").unwrap();
        let output = process.wait_with_output().unwrap();
        assert_eq!(
            output.status.code(),
            Some(i32::from(!supplies_title)),
            "{selector:?}, {pattern:?}, {metadata}: {output:?}"
        );
    }
}

/// A rule whose fix a document turns on for itself must be reported as fixable.
///
/// An inline `rumdl-configure-file` comment reconfigures a rule for one file, and
/// the fixer runs that reconfigured rule. Reading the fix capability from the
/// unconfigured instance instead made the CLI apply the fix and then report it as
/// not applied.
mod inline_configure_file_fix_reporting {
    use std::fs;
    use std::io::Write;
    use std::process::{Command, Stdio};
    use tempfile::tempdir;

    const OPT_IN: &str = "<!-- rumdl-configure-file { \"MD033\": { \"fix\": true } } -->\n\n";
    const BODY: &str = "# Title\n\nSome <b>bold</b> text.\n";

    fn run(args: &[&str], content: &str) -> (String, String) {
        let dir = tempdir().unwrap();
        fs::write(dir.path().join("test.md"), content).unwrap();

        let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
            .args(args)
            .arg("test.md")
            .current_dir(dir.path())
            .output()
            .expect("Failed to execute rumdl");

        let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
        let fixed = fs::read_to_string(dir.path().join("test.md")).unwrap();
        (stdout, fixed)
    }

    #[test]
    fn obsidian_per_file_flavor_keeps_hidden_fix_opt_in_inactive() {
        let hidden = format!("%%\n{OPT_IN}%%\n\n{BODY}");
        for mode in ["check", "fmt"] {
            let args = [
                mode,
                "--no-cache",
                "--isolated",
                "--enable",
                "MD033",
                "--config",
                "per-file-flavor.\"test.md\" = \"obsidian\"",
            ];
            let (report, content) = run(&args, &hidden);
            assert!(report.contains("[MD033]"), "{report}");
            assert!(!report.contains("[*]") && !report.contains("[fixed]"), "{report}");
            assert_eq!(content, hidden);

            let (report, _) = run(&args, &format!("{OPT_IN}{BODY}"));
            assert!(
                report.contains(if mode == "check" { "[*]" } else { "[fixed]" }),
                "{report}"
            );
        }
    }

    #[test]
    fn test_inline_opt_in_fix_is_counted() {
        let (stdout, content) = run(&["fmt", "--no-cache", "--no-config"], &format!("{OPT_IN}{BODY}"));

        assert_eq!(
            content,
            format!("{OPT_IN}# Title\n\nSome **bold** text.\n"),
            "MD033 should replace the inline HTML"
        );
        assert!(
            stdout.contains("Fixed: 1/1 issue in 1 file"),
            "the applied fix must be counted, got: {stdout}"
        );
        assert!(
            stdout.contains("[fixed]"),
            "the fixed warning must be marked, got: {stdout}"
        );
    }

    #[test]
    fn test_without_the_inline_opt_in_nothing_is_fixed() {
        let (stdout, content) = run(&["fmt", "--no-cache", "--no-config"], BODY);

        assert_eq!(content, BODY, "MD033 must not fix without the opt-in");
        assert!(
            !stdout.contains("[fixed]") && !stdout.contains("Fixed: "),
            "nothing was fixed, so nothing should be reported as fixed, got: {stdout}"
        );
    }

    #[test]
    fn test_check_offers_the_inline_opt_in_fix() {
        let (opted_in, _) = run(&["check", "--no-cache", "--no-config"], &format!("{OPT_IN}{BODY}"));
        let (plain, _) = run(&["check", "--no-cache", "--no-config"], BODY);

        assert!(
            opted_in.contains("[*]") && opted_in.contains("automatically fix it"),
            "the opt-in makes the violation fixable, so check should offer it, got: {opted_in}"
        );
        assert!(
            !plain.contains("[*]") && !plain.contains("automatically fix"),
            "without the opt-in there is nothing to offer, got: {plain}"
        );
    }

    #[test]
    fn test_stdin_counts_the_inline_opt_in_fix() {
        // A violation the fix cannot touch keeps warnings on the report, which is
        // the path that labels each one as fixed or not.
        let content = format!("{OPT_IN}Not a heading.\n\nSome <b>bold</b> text.\n");

        let mut child = Command::new(env!("CARGO_BIN_EXE_rumdl"))
            .args(["check", "--fix", "--stdin", "--no-cache", "--no-config"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("Failed to execute rumdl");
        child
            .stdin
            .take()
            .expect("stdin")
            .write_all(content.as_bytes())
            .expect("write stdin");
        let output = child.wait_with_output().expect("Failed to read rumdl output");

        let fixed = String::from_utf8_lossy(&output.stdout).into_owned();
        let report = String::from_utf8_lossy(&output.stderr).into_owned();

        assert!(
            fixed.contains("**bold**"),
            "MD033 should replace the inline HTML, got: {fixed}"
        );
        assert!(
            report.contains("1 issue fixed"),
            "the applied fix must be counted, got: {report}"
        );
        assert!(
            report.contains("MD033") && report.contains("[fixed]"),
            "the fixed warning must be marked, got: {report}"
        );
    }
}

mod self_referential_links {
    use std::fs;
    use std::process::Command;
    use tempfile::tempdir;

    const CONFIG: &str = "[MD057]\nself-referential-links = true\n";
    const DOC: &str = "# Markdown file heading\n\nSome text with a [self-referential link](test.md) and another\n[self-referential link to a heading](test.md#level-2-heading).\n\nAnd a [link elsewhere](other.md).\n\n## Level 2 heading\n\nSub-section content.\n";

    fn run(args: &[&str], config: Option<&str>) -> (String, String) {
        let dir = tempdir().unwrap();
        fs::write(dir.path().join("test.md"), DOC).unwrap();
        fs::write(dir.path().join("other.md"), "# Other\n").unwrap();
        if let Some(config) = config {
            fs::write(dir.path().join(".rumdl.toml"), config).unwrap();
        }

        let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
            .args(args)
            .arg("test.md")
            .current_dir(dir.path())
            .output()
            .expect("Failed to execute rumdl");

        let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
        let content = fs::read_to_string(dir.path().join("test.md")).unwrap();
        (stdout, content)
    }

    #[test]
    fn test_check_reports_both_forms_and_leaves_other_links_alone() {
        let (stdout, _) = run(&["check", "--no-cache"], Some(CONFIG));

        assert!(
            stdout.contains("Relative link 'test.md' points to the file it is in"),
            "the whole-file link should be reported, got: {stdout}"
        );
        assert!(
            stdout.contains(
                "Relative link 'test.md#level-2-heading' points to the file it is in and can be simplified to '#level-2-heading'"
            ),
            "the fragment link should suggest the fragment, got: {stdout}"
        );
        assert!(
            !stdout.contains("other.md"),
            "a link to another file is not self-referential, got: {stdout}"
        );
        assert!(
            stdout.contains("automatically fix 1 of the 2 issues"),
            "only the fragment form is fixable, got: {stdout}"
        );
    }

    #[test]
    fn test_the_check_is_off_without_the_opt_in() {
        let (stdout, content) = run(&["fmt", "--no-cache", "--no-config"], None);

        assert_eq!(content, DOC, "nothing should change without the opt-in");
        assert!(
            !stdout.contains("points to the file it is in"),
            "the check is opt-in, got: {stdout}"
        );
    }

    #[test]
    fn test_fmt_rewrites_only_the_fragment_form() {
        let (stdout, content) = run(&["fmt", "--no-cache"], Some(CONFIG));

        assert!(
            content.contains("[self-referential link to a heading](#level-2-heading)"),
            "the fragment form should lose its redundant path, got: {content}"
        );
        assert!(
            content.contains("[self-referential link](test.md)"),
            "the whole-file link has no fix and must be left as written, got: {content}"
        );
        assert!(
            stdout.contains("Fixed: 1/2 issues in 1 file"),
            "one of the two findings is fixable, got: {stdout}"
        );
    }
}

// Tests for Issue #197: Exit code behavior with --fix
// These tests verify that rumdl check --fix returns the correct exit code
mod issue197_exit_code {
    use std::fs;
    use std::process::Command;
    use tempfile::tempdir;

    #[test]
    fn test_exit_code_after_all_fixes() {
        let temp_dir = tempdir().unwrap();
        let test_file = temp_dir.path().join("test.md");

        // Create a file with a fixable issue (MD007 - list indentation)
        // This will be fixed by --fix
        fs::write(
            &test_file,
            "# Heading\n\n- list item\n    - nested item (4 spaces, should be 2)\n",
        )
        .unwrap();

        // Create config to set MD007 indent to 2
        let config_file = temp_dir.path().join(".rumdl.toml");
        fs::write(&config_file, "[MD007]\nindent = 2\n").unwrap();

        // Run rumdl check --fix
        let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
            .arg("check")
            .arg("--fix")
            .arg(test_file.to_str().unwrap())
            .current_dir(temp_dir.path())
            .output()
            .expect("Failed to execute rumdl");

        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        let exit_code = output.status.code().unwrap_or(-1);

        // Verify the fix was applied
        assert!(
            stdout.contains("[fixed]") || stdout.contains("Fixed:"),
            "Should show that issues were fixed. stdout: {stdout}\nstderr: {stderr}"
        );

        // Verify exit code is 0 when all issues are fixed
        assert_eq!(
            exit_code, 0,
            "Exit code should be 0 when all issues are fixed. stdout: {stdout}\nstderr: {stderr}\nexit_code: {exit_code}"
        );

        // Verify the message shows all issues were fixed
        assert!(
            stdout.contains("Fixed: 1/1 issue in 1 file"),
            "Should show 'Fixed: 1/1 issue in 1 file'. stdout: {stdout}"
        );
    }

    #[test]
    fn test_exit_code_with_remaining_issues() {
        let temp_dir = tempdir().unwrap();
        let test_file = temp_dir.path().join("test.md");

        // Create a file with both fixable and unfixable issues
        // MD007 (fixable) and MD041 (unfixable - first line must be heading)
        fs::write(
            &test_file,
            "This is not a heading (MD041 violation - unfixable)\n\n- list item\n    - nested item (MD007 violation - fixable)\n",
        )
        .unwrap();

        // Create config to set MD007 indent to 2
        let config_file = temp_dir.path().join(".rumdl.toml");
        fs::write(&config_file, "[MD007]\nindent = 2\n").unwrap();

        // Run rumdl check --fix
        let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
            .arg("check")
            .arg("--fix")
            .arg(test_file.to_str().unwrap())
            .current_dir(temp_dir.path())
            .output()
            .expect("Failed to execute rumdl");

        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        let exit_code = output.status.code().unwrap_or(-1);

        // Verify exit code is 1 when some issues remain (unfixable)
        assert_eq!(
            exit_code, 1,
            "Exit code should be 1 when unfixable issues remain. stdout: {stdout}\nstderr: {stderr}\nexit_code: {exit_code}"
        );
    }

    /// Test that verifies the fix implementation re-lints after applying fixes.
    ///
    /// This addresses a concern raised by @martimlobao on issue #197:
    /// If --fix creates NEW issues while fixing existing ones (e.g., MD005/MD007 conflict),
    /// the exit code should still be 1.
    ///
    /// The implementation in file_processor.rs:668-740 handles this by:
    /// 1. Applying all fixes to the content
    /// 2. Re-linting the fixed content with all rules
    /// 3. Returning exit code based on remaining_warnings (which includes ANY issues, new or old)
    ///
    /// This test verifies that behavior by checking that:
    /// - The fix is applied (issue count decreases)
    /// - But exit code is 1 if ANY issues remain after fixing
    #[test]
    fn test_relint_after_fix_catches_remaining_issues() {
        let temp_dir = tempdir().unwrap();
        let test_file = temp_dir.path().join("test.md");

        // Create a file where:
        // - MD007 will fix the indentation
        // - But MD041 (first line not heading) remains unfixable
        // This verifies the re-lint catches issues that weren't part of the original fix
        fs::write(&test_file, "Not a heading\n\n- item\n    - nested\n").unwrap();

        let config_file = temp_dir.path().join(".rumdl.toml");
        fs::write(&config_file, "[MD007]\nindent = 2\n").unwrap();

        // First, verify the file has multiple issues
        let check_output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
            .arg("check")
            .arg(test_file.to_str().unwrap())
            .current_dir(temp_dir.path())
            .output()
            .expect("Failed to execute rumdl");

        let check_stdout = String::from_utf8_lossy(&check_output.stdout);
        assert!(
            check_stdout.contains("MD007") && check_stdout.contains("MD041"),
            "File should have both MD007 and MD041 issues. stdout: {check_stdout}"
        );

        // Now run --fix
        let fix_output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
            .arg("check")
            .arg("--fix")
            .arg(test_file.to_str().unwrap())
            .current_dir(temp_dir.path())
            .output()
            .expect("Failed to execute rumdl");

        let fix_stdout = String::from_utf8_lossy(&fix_output.stdout);
        let fix_stderr = String::from_utf8_lossy(&fix_output.stderr);
        let exit_code = fix_output.status.code().unwrap_or(-1);

        // MD007 should be shown with [fixed] label (it was fixed)
        assert!(
            fix_stdout.contains("MD007"),
            "MD007 should appear in output. stdout: {fix_stdout}"
        );
        if let Some(md007_line) = fix_stdout.lines().find(|l| l.contains("MD007")) {
            assert!(
                md007_line.contains("[fixed]"),
                "MD007 should have [fixed] label. line: {md007_line}"
            );
        }
        // MD041 should remain without [fixed] (unfixable)
        assert!(
            fix_stdout.contains("MD041"),
            "MD041 should remain in output (unfixable). stdout: {fix_stdout}"
        );
        if let Some(md041_line) = fix_stdout.lines().find(|l| l.contains("MD041")) {
            assert!(
                !md041_line.contains("[fixed]"),
                "MD041 should NOT have [fixed] label. line: {md041_line}"
            );
        }

        // Verify exit code is 1 because MD041 still remains
        // This proves the implementation re-lints after fixing and catches remaining issues
        assert_eq!(
            exit_code, 1,
            "Exit code should be 1 when issues remain after fix (re-lint catches them). \
             stdout: {fix_stdout}\nstderr: {fix_stderr}"
        );

        // Verify the content was actually modified (fix was applied)
        let fixed_content = fs::read_to_string(&test_file).unwrap();
        assert!(
            fixed_content.contains("  - nested"),
            "Content should be fixed (2 spaces). Got: {fixed_content}"
        );
    }
}

/// Test that `rumdl fmt` correctly reports the number of files that were actually fixed
/// (GitHub issue #347: summary underreported changed files)
///
/// This test verifies that when all issues in a file are fixed (leaving no remaining issues),
/// the file is still counted in the "Fixed X issues in Y files" summary.
#[test]
fn test_fmt_files_fixed_count_reports_actual_modified_files() {
    let temp_dir = tempdir().unwrap();

    // Create file A with fixable issues (no space after # in heading)
    let file_a = temp_dir.path().join("file_a.md");
    fs::write(
        &file_a,
        r#"# Heading A

#Bad heading A1

#Bad heading A2
"#,
    )
    .unwrap();

    // Create file B with fixable issues
    let file_b = temp_dir.path().join("file_b.md");
    fs::write(
        &file_b,
        r#"# Heading B

#Bad heading B1
"#,
    )
    .unwrap();

    // Create file C with NO issues (clean file)
    let file_c = temp_dir.path().join("file_c.md");
    fs::write(
        &file_c,
        r#"# Clean file

This file has no issues.
"#,
    )
    .unwrap();

    // Create file D with fixable issues
    let file_d = temp_dir.path().join("file_d.md");
    fs::write(
        &file_d,
        r#"# Heading D

#Bad heading D1

#Bad heading D2

#Bad heading D3
"#,
    )
    .unwrap();

    // Run rumdl fmt
    let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
        .args(["fmt", "--no-cache", "."])
        .current_dir(temp_dir.path())
        .output()
        .expect("Failed to execute rumdl");

    let stdout = String::from_utf8_lossy(&output.stdout);

    // The summary should report 3 files fixed (A, B, D), NOT 0 or 4
    // Before the fix, it would show "in 0 files" because no remaining issues
    assert!(
        stdout.contains("in 3 files") || stdout.contains("in 3 file"),
        "Summary should report 3 files fixed (not 0 or 4). Got:\n{stdout}"
    );

    // Verify files were actually modified
    let content_a = fs::read_to_string(&file_a).unwrap();
    assert!(
        content_a.contains("## Bad heading A1"),
        "File A should be modified. Got:\n{content_a}"
    );

    let content_c = fs::read_to_string(&file_c).unwrap();
    assert!(
        content_c.contains("# Clean file"),
        "File C should not be modified. Got:\n{content_c}"
    );
}

/// Test that files_fixed count is correct when some files have unfixable issues
#[test]
fn test_fmt_files_fixed_count_with_unfixable_issues() {
    let temp_dir = tempdir().unwrap();

    // Create file A with fixable issues only
    let file_a = temp_dir.path().join("file_a.md");
    fs::write(
        &file_a,
        r#"# Heading A

#Bad heading A1
"#,
    )
    .unwrap();

    // Create file B with unfixable issue (MD041 - first line should be heading)
    let file_b = temp_dir.path().join("file_b.md");
    fs::write(
        &file_b,
        r#"This file starts with text, not a heading.

# Later heading
"#,
    )
    .unwrap();

    // Create file C with NO issues
    let file_c = temp_dir.path().join("file_c.md");
    fs::write(
        &file_c,
        r#"# Clean file

This file has no issues.
"#,
    )
    .unwrap();

    // Run rumdl fmt
    let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
        .args(["fmt", "--no-cache", "."])
        .current_dir(temp_dir.path())
        .output()
        .expect("Failed to execute rumdl");

    let stdout = String::from_utf8_lossy(&output.stdout);

    // Only file A should be counted as fixed (file B has unfixable issues)
    assert!(
        stdout.contains("in 1 file"),
        "Summary should report 1 file fixed (only file_a). Got:\n{stdout}"
    );

    // Verify file A was modified
    let content_a = fs::read_to_string(&file_a).unwrap();
    assert!(
        content_a.contains("## Bad heading A1"),
        "File A should be modified. Got:\n{content_a}"
    );
}

/// Test that files_fixed is 0 when no files are actually modified
#[test]
fn test_fmt_files_fixed_count_zero_when_no_changes() {
    let temp_dir = tempdir().unwrap();

    // Create clean files only
    let file_a = temp_dir.path().join("file_a.md");
    fs::write(
        &file_a,
        r#"# Clean file A

This file has no issues.
"#,
    )
    .unwrap();

    let file_b = temp_dir.path().join("file_b.md");
    fs::write(
        &file_b,
        r#"# Clean file B

This file also has no issues.
"#,
    )
    .unwrap();

    // Run rumdl fmt
    let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
        .args(["fmt", "--no-cache", "."])
        .current_dir(temp_dir.path())
        .output()
        .expect("Failed to execute rumdl");

    let stdout = String::from_utf8_lossy(&output.stdout);

    // Should show success with no issues found
    assert!(
        stdout.contains("No issues found") || stdout.contains("Success"),
        "Summary should indicate no issues found. Got:\n{stdout}"
    );
}

/// Test that MD033 warnings are NOT counted as fixable (issue #349)
/// MD033 has LSP-only fixes (for VS Code quick actions) but declares FixCapability::Unfixable
#[test]
fn test_md033_not_counted_as_fixable() {
    let temp_dir = tempdir().unwrap();

    // Create file with MD033 violation (inline HTML)
    let file = temp_dir.path().join("test.md");
    fs::write(
        &file,
        r#"# Test

This has <b>inline HTML</b> which triggers MD033.
"#,
    )
    .unwrap();

    // Run rumdl check - should report issue but NOT as fixable
    let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
        .args(["check", "--no-cache", "."])
        .current_dir(temp_dir.path())
        .output()
        .expect("Failed to execute rumdl");

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);

    // Should find MD033 issue
    assert!(
        stdout.contains("MD033") || stderr.contains("MD033"),
        "Should detect MD033 violation. Got stdout:\n{stdout}\nstderr:\n{stderr}"
    );

    // Should NOT show fixable count (MD033 is not CLI-fixable)
    assert!(
        !stdout.contains("fixable"),
        "MD033 should NOT be counted as fixable. Got:\n{stdout}"
    );

    // Run rumdl fmt - should report 0 fixes
    let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
        .args(["fmt", "--no-cache", "."])
        .current_dir(temp_dir.path())
        .output()
        .expect("Failed to execute rumdl");

    let stdout = String::from_utf8_lossy(&output.stdout);

    // Should NOT report any fixes
    assert!(!stdout.contains("Fixed"), "MD033 should NOT be fixed. Got:\n{stdout}");

    // File content should be unchanged
    let content = fs::read_to_string(&file).unwrap();
    assert!(
        content.contains("<b>inline HTML</b>"),
        "File should not be modified. Got:\n{content}"
    );
}

/// Test that capability-based fix counting works correctly with mixed rule types
/// Tests that only truly CLI-fixable rules are counted as fixable
#[test]
fn test_capability_based_fixable_count() {
    let temp_dir = tempdir().unwrap();

    // Create file with both fixable (MD018) and unfixable (MD033) issues
    let file = temp_dir.path().join("test.md");
    fs::write(
        &file,
        r#"# Document

##Missing space after hash

This has <b>inline HTML</b> which triggers MD033.
"#,
    )
    .unwrap();

    // Run rumdl check
    let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
        .args(["check", "--no-cache", "."])
        .current_dir(temp_dir.path())
        .output()
        .expect("Failed to execute rumdl");

    let stdout = String::from_utf8_lossy(&output.stdout);

    // Should detect both issues
    assert!(
        stdout.contains("MD018") || stdout.contains("no-missing-space-atx"),
        "Should detect MD018 violation. Got:\n{stdout}"
    );
    assert!(
        stdout.contains("MD033") || stdout.contains("no-inline-html"),
        "Should detect MD033 violation. Got:\n{stdout}"
    );

    // Should show 1 fixable (MD018 only, not MD033)
    // Output format: "Run `rumdl fmt` to automatically fix 1 of the 2 issues"
    assert!(
        stdout.contains("automatically fix 1 of the 2 issues"),
        "Should report 1 fixable issue (MD018 only). Got:\n{stdout}"
    );

    // Run rumdl fmt
    let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
        .args(["fmt", "--no-cache", "."])
        .current_dir(temp_dir.path())
        .output()
        .expect("Failed to execute rumdl");

    let stdout = String::from_utf8_lossy(&output.stdout);

    // Should report 1 fix (MD018 only)
    // Output format: "Fixed: 1/2 issues in 1 file"
    assert!(
        stdout.contains("Fixed: 1/2 issues in 1 file"),
        "Should report 1 issue fixed. Got:\n{stdout}"
    );

    // Verify MD018 was fixed but HTML remains
    let content = fs::read_to_string(&file).unwrap();
    assert!(
        content.contains("## Missing space"),
        "MD018 should be fixed. Got:\n{content}"
    );
    assert!(
        content.contains("<b>inline HTML</b>"),
        "HTML should remain unchanged. Got:\n{content}"
    );
}

// =============================================================================
// Shell completions tests
// =============================================================================

#[test]
fn test_completions_list_shells() {
    let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
        .args(["completions", "--list"])
        .output()
        .expect("Failed to execute rumdl");

    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "Command should succeed");
    assert!(stdout.contains("bash"), "Should list bash");
    assert!(stdout.contains("zsh"), "Should list zsh");
    assert!(stdout.contains("fish"), "Should list fish");
    assert!(stdout.contains("powershell"), "Should list powershell");
    assert!(stdout.contains("elvish"), "Should list elvish");
}

#[test]
fn test_completions_bash_generates_script() {
    let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
        .args(["completions", "bash"])
        .output()
        .expect("Failed to execute rumdl");

    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "Command should succeed");
    assert!(stdout.contains("_rumdl()"), "Should generate bash completion function");
    assert!(stdout.contains("COMPREPLY"), "Should use COMPREPLY for completions");
}

#[test]
fn test_completions_zsh_generates_script() {
    let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
        .args(["completions", "zsh"])
        .output()
        .expect("Failed to execute rumdl");

    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "Command should succeed");
    assert!(stdout.contains("#compdef rumdl"), "Should have zsh compdef directive");
    assert!(stdout.contains("_rumdl()"), "Should generate zsh completion function");
}

#[test]
fn test_completions_fish_generates_script() {
    let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
        .args(["completions", "fish"])
        .output()
        .expect("Failed to execute rumdl");

    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "Command should succeed");
    assert!(
        stdout.contains("complete -c rumdl"),
        "Should generate fish complete commands"
    );
}

#[test]
fn test_completions_powershell_generates_script() {
    let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
        .args(["completions", "powershell"])
        .output()
        .expect("Failed to execute rumdl");

    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "Command should succeed");
    assert!(
        stdout.contains("Register-ArgumentCompleter"),
        "Should register argument completer"
    );
}

#[test]
fn test_completions_elvish_generates_script() {
    let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
        .args(["completions", "elvish"])
        .output()
        .expect("Failed to execute rumdl");

    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "Command should succeed");
    assert!(
        stdout.contains("set edit:completion:arg-completer[rumdl]"),
        "Should set elvish completion handler"
    );
}

#[test]
fn test_completions_auto_detect_from_shell_env() {
    let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
        .args(["completions"])
        .env("SHELL", "/bin/bash")
        .output()
        .expect("Failed to execute rumdl");

    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "Command should succeed with SHELL=bash");
    assert!(
        stdout.contains("_rumdl()"),
        "Should auto-detect bash and generate bash completions"
    );
}

#[test]
fn test_completions_unknown_shell_error() {
    let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
        .args(["completions"])
        .env("SHELL", "/bin/unknown")
        .output()
        .expect("Failed to execute rumdl");

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "Command should fail with unknown shell");
    assert!(
        stderr.contains("Could not detect shell"),
        "Should show helpful error message"
    );
    assert!(
        stderr.contains("rumdl completions bash"),
        "Should suggest explicit shell argument"
    );
}

#[test]
fn test_completions_short_list_flag() {
    let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
        .args(["completions", "-l"])
        .output()
        .expect("Failed to execute rumdl");

    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "Command should succeed with -l flag");
    assert!(stdout.contains("bash"), "Should list shells with short flag");
}

#[test]
fn test_completions_clean_piping_stdout_only_has_script() {
    // Verify stdout contains only the script (no extra output)
    // This ensures `eval "$(rumdl completions zsh)"` works cleanly
    let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
        .args(["completions", "zsh"])
        .output()
        .expect("Failed to execute rumdl");

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);

    // stdout should have the script only
    assert!(
        stdout.contains("#compdef rumdl"),
        "stdout should contain the zsh script"
    );
    assert!(
        !stdout.contains("Installation"),
        "stdout should NOT contain installation instructions"
    );

    // stderr should be empty (no noise for eval usage)
    assert!(stderr.is_empty(), "stderr should be empty for clean eval usage");
}

#[test]
fn test_stdin_inline_disable_suppresses_warnings() {
    let rumdl_exe = env!("CARGO_BIN_EXE_rumdl");

    // Input with trailing spaces that would trigger MD009, but a rumdl-disable
    // comment disables the rule for the entire document.
    let input = "# Heading\n\n<!-- rumdl-disable MD009 -->\n\nTrailing spaces   \nMore trailing   \n";
    let mut cmd = Command::new(rumdl_exe);
    cmd.arg("check").arg("--stdin").arg("--quiet");
    cmd.stdin(std::process::Stdio::piped());
    cmd.stdout(std::process::Stdio::piped());
    cmd.stderr(std::process::Stdio::piped());

    let mut child = cmd.spawn().expect("Failed to spawn command");

    use std::io::Write;
    let mut stdin = child.stdin.take().expect("Failed to open stdin");
    stdin.write_all(input.as_bytes()).expect("Failed to write to stdin");
    drop(stdin);

    let output = child.wait_with_output().expect("Failed to wait for command");
    let stderr = String::from_utf8_lossy(&output.stderr);

    assert!(
        !stderr.contains("MD009"),
        "MD009 should be suppressed by inline disable directive, but got: {stderr}"
    );
}

#[test]
fn test_stdin_inline_disable_next_line_is_scoped() {
    let rumdl_exe = env!("CARGO_BIN_EXE_rumdl");

    // disable-next-line suppresses only the immediately following line.
    // Line 4 is suppressed; line 5 still fires.
    let input =
        "# Heading\n\n<!-- rumdl-disable-next-line MD009 -->\nSuppressed trailing   \nUnsuppressed trailing   \n";
    let mut cmd = Command::new(rumdl_exe);
    cmd.arg("check").arg("--stdin").arg("--quiet");
    cmd.stdin(std::process::Stdio::piped());
    cmd.stdout(std::process::Stdio::piped());
    cmd.stderr(std::process::Stdio::piped());

    let mut child = cmd.spawn().expect("Failed to spawn command");

    use std::io::Write;
    let mut stdin = child.stdin.take().expect("Failed to open stdin");
    stdin.write_all(input.as_bytes()).expect("Failed to write to stdin");
    drop(stdin);

    let output = child.wait_with_output().expect("Failed to wait for command");
    let stdout = String::from_utf8_lossy(&output.stdout);

    let md009_warnings: Vec<&str> = stdout.lines().filter(|l| l.contains("MD009")).collect();

    assert_eq!(
        md009_warnings.len(),
        1,
        "Expected exactly 1 MD009 warning (line 5 only), got {}: {stdout}",
        md009_warnings.len()
    );
    assert!(
        md009_warnings[0].contains(":5:"),
        "MD009 warning should be for line 5, but got: {}",
        md009_warnings[0]
    );
}

#[test]
fn test_stdin_inline_markdownlint_disable_compat() {
    let rumdl_exe = env!("CARGO_BIN_EXE_rumdl");

    // rumdl supports markdownlint-disable syntax for compatibility.
    // Verify it suppresses warnings when linting via stdin.
    let input = "# Heading\n\n<!-- markdownlint-disable MD009 -->\n\nTrailing spaces   \n";
    let mut cmd = Command::new(rumdl_exe);
    cmd.arg("check").arg("--stdin").arg("--quiet");
    cmd.stdin(std::process::Stdio::piped());
    cmd.stdout(std::process::Stdio::piped());
    cmd.stderr(std::process::Stdio::piped());

    let mut child = cmd.spawn().expect("Failed to spawn command");

    use std::io::Write;
    let mut stdin = child.stdin.take().expect("Failed to open stdin");
    stdin.write_all(input.as_bytes()).expect("Failed to write to stdin");
    drop(stdin);

    let output = child.wait_with_output().expect("Failed to wait for command");
    let stderr = String::from_utf8_lossy(&output.stderr);

    assert!(
        !stderr.contains("MD009"),
        "MD009 should be suppressed by markdownlint-disable directive, but got: {stderr}"
    );
}

// ─── Config include discovers non-markdown files ────────────────

#[test]
fn test_config_include_discovers_rs_files() {
    let temp_dir = tempdir().unwrap();
    let base_path = temp_dir.path();
    let rumdl_exe = env!("CARGO_BIN_EXE_rumdl");

    // Create a .rs file with doc comments
    fs::write(
        base_path.join("lib.rs"),
        "/// # Example\n///\n/// Clean doc comment.\npub fn example() {}\n",
    )
    .unwrap();

    // Create a .md file
    fs::write(base_path.join("test.md"), "# Test\n\nSome text.\n").unwrap();

    // Create config that includes both .md and .rs files
    fs::write(
        base_path.join(".rumdl.toml"),
        "[global]\ninclude = [\"**/*.md\", \"**/*.rs\"]\n",
    )
    .unwrap();

    let output = Command::new(rumdl_exe)
        .current_dir(base_path)
        .args(["check", "--no-cache", ".", "--verbose"])
        .output()
        .expect("Failed to execute command");
    let stdout = String::from_utf8_lossy(&output.stdout).to_string();

    assert!(
        stdout.contains("Processing file: lib.rs"),
        "Config include should discover .rs files, stdout: {stdout}"
    );
    assert!(
        stdout.contains("Processing file: test.md"),
        "Config include should still discover .md files, stdout: {stdout}"
    );
    assert!(stdout.contains("2 file"), "Should process 2 files, stdout: {stdout}");
}

#[test]
fn test_config_include_directory_pattern_does_not_discover_non_lintable_files() {
    let temp_dir = tempdir().unwrap();
    let base_path = temp_dir.path();
    let rumdl_exe = env!("CARGO_BIN_EXE_rumdl");

    // Create a docs directory with mixed file types
    fs::create_dir_all(base_path.join("docs")).unwrap();
    fs::write(base_path.join("docs/guide.md"), "# Guide\n\nSome text.\n").unwrap();
    fs::write(base_path.join("docs/script.py"), "print('hello')\n").unwrap();
    fs::write(base_path.join("docs/image.png"), [0u8; 8]).unwrap();

    // Config with directory pattern (no explicit extension)
    fs::write(base_path.join(".rumdl.toml"), "[global]\ninclude = [\"docs/**\"]\n").unwrap();

    let output = Command::new(rumdl_exe)
        .current_dir(base_path)
        .args(["check", "--no-cache", ".", "--verbose"])
        .output()
        .expect("Failed to execute command");
    let stdout = String::from_utf8_lossy(&output.stdout).to_string();

    assert!(
        stdout.contains("Processing file: docs/guide.md") || stdout.contains("1 file"),
        "Should discover markdown file in docs/, stdout: {stdout}"
    );
    assert!(
        !stdout.contains("script.py"),
        "Should NOT discover .py files, stdout: {stdout}"
    );
    assert!(
        !stdout.contains("image.png"),
        "Should NOT discover .png files, stdout: {stdout}"
    );
}

#[test]
fn test_config_include_with_rs_and_directory_pattern() {
    let temp_dir = tempdir().unwrap();
    let base_path = temp_dir.path();
    let rumdl_exe = env!("CARGO_BIN_EXE_rumdl");

    // Create files in a src directory
    fs::create_dir_all(base_path.join("src")).unwrap();
    fs::write(
        base_path.join("src/lib.rs"),
        "/// # Example\n///\n/// Clean doc.\npub fn example() {}\n",
    )
    .unwrap();
    fs::write(base_path.join("src/notes.md"), "# Notes\n\nSome notes.\n").unwrap();
    fs::write(base_path.join("src/data.json"), "{}\n").unwrap();

    // Config that includes both .md and .rs explicitly
    fs::write(
        base_path.join(".rumdl.toml"),
        "[global]\ninclude = [\"**/*.md\", \"**/*.rs\"]\n",
    )
    .unwrap();

    let output = Command::new(rumdl_exe)
        .current_dir(base_path)
        .args(["check", "--no-cache", ".", "--verbose"])
        .output()
        .expect("Failed to execute command");
    let stdout = String::from_utf8_lossy(&output.stdout).to_string();

    assert!(stdout.contains("lib.rs"), "Should discover .rs files, stdout: {stdout}");
    assert!(
        stdout.contains("notes.md"),
        "Should discover .md files, stdout: {stdout}"
    );
    assert!(
        !stdout.contains("data.json"),
        "Should NOT discover .json files, stdout: {stdout}"
    );
    assert!(
        stdout.contains("2 file"),
        "Should process exactly 2 files, stdout: {stdout}"
    );
}

#[test]
fn test_default_discovery_does_not_include_rs_files() {
    let temp_dir = tempdir().unwrap();
    let base_path = temp_dir.path();
    let rumdl_exe = env!("CARGO_BIN_EXE_rumdl");

    // Create a .rs file
    fs::write(base_path.join("lib.rs"), "/// Some doc.\npub fn example() {}\n").unwrap();

    // Create a .md file
    fs::write(base_path.join("test.md"), "# Test\n\nSome text.\n").unwrap();

    // No config — default behavior should only find .md files
    let output = Command::new(rumdl_exe)
        .current_dir(base_path)
        .args(["check", "--no-cache", ".", "--verbose"])
        .output()
        .expect("Failed to execute command");
    let stdout = String::from_utf8_lossy(&output.stdout).to_string();

    assert!(
        !stdout.contains("Processing file: lib.rs"),
        "Default discovery should NOT include .rs files, stdout: {stdout}"
    );
    assert!(
        stdout.contains("Processing file: test.md"),
        "Default discovery should include .md files, stdout: {stdout}"
    );
    assert!(
        stdout.contains("1 file"),
        "Should process only 1 file, stdout: {stdout}"
    );
}

#[test]
fn md001_preserves_exdoc_rendering_roles_when_enabled() {
    let cases = [
        (
            "# Guide\n\n> #### Note {: .error}\n",
            "# Guide\n\n> #### Note {: .error}\n",
        ),
        (
            "# Guide\n\n> > ### Note\n> > {: .tip}\n",
            "# Guide\n\n> > ### Note\n> > {: .tip}\n",
        ),
        (
            "# Guide\n\n> #### Other {: .unknown}\n",
            "# Guide\n\n> ## Other {: .unknown}\n",
        ),
        (
            "# Guide\n\n> Before.\n>\n> #### Late {: .error}\n",
            "# Guide\n\n> Before.\n>\n> ## Late {: .error}\n",
        ),
        (
            "# Guide\n\n<!-- tabs-open -->\n\n### One\n\n#### Detail\n\n### Two\n\n<!-- tabs-close -->\n",
            "# Guide\n\n<!-- tabs-open -->\n\n### One\n\n#### Detail\n\n### Two\n\n<!-- tabs-close -->\n",
        ),
        (
            "# Guide\n\n<!-- tabs-open -->\n\n### Ordinary\n",
            "# Guide\n\n<!-- tabs-open -->\n\n## Ordinary\n",
        ),
        (
            "# Guide\n\n```html\n<!-- tabs-open -->\n```\n\n### Ordinary\n\n<!-- tabs-close -->\n",
            "# Guide\n\n```html\n<!-- tabs-open -->\n```\n\n## Ordinary\n\n<!-- tabs-close -->\n",
        ),
        (
            "# Guide\n\n> #### Title\n>\n> {: .error}\n",
            "# Guide\n\n> #### Title\n>\n> {: .error}\n",
        ),
        (
            "# Guide\n\n> #### Title {: class='custom error'}\n",
            "# Guide\n\n> #### Title {: class='custom error'}\n",
        ),
        (
            "# Guide\n\n> #### Title {: title='some .error text'}\n",
            "# Guide\n\n> ## Title {: title='some .error text'}\n",
        ),
        (
            "# Guide\n\n> #### Note {: .error}\n\n#### After\n",
            "# Guide\n\n> #### Note {: .error}\n\n## After\n",
        ),
        (
            "# Guide\n\n<!-- tabs-open -->\n\n### One\n\n<!-- tabs-close -->\n\n#### After\n",
            "# Guide\n\n<!-- tabs-open -->\n\n### One\n\n<!-- tabs-close -->\n\n## After\n",
        ),
    ];
    for (source, expected) in cases {
        for input in [source, expected] {
            cargo_bin_cmd!("rumdl")
                .args([
                    "fmt",
                    "--isolated",
                    "--enable",
                    "MD001",
                    "--config",
                    "MD001.exdoc-headings=true",
                    "-",
                ])
                .write_stdin(input)
                .assert()
                .success()
                .stdout(expected);
        }
    }
    cargo_bin_cmd!("rumdl")
        .args(["fmt", "--isolated", "--enable", "MD001", "-"])
        .write_stdin(cases[0].0)
        .assert()
        .success()
        .stdout("# Guide\n\n> ## Note {: .error}\n");
}

#[test]
fn md001_reports_skips_without_converting_ordinary_headings_to_exdoc_widgets() {
    for source in [
        "## Context\n\n> ##### Ordinary {: .error}\n",
        "## Context\n\n<!-- tabs-open -->\n\n##### Deep\n\n<!-- tabs-close -->\n",
    ] {
        cargo_bin_cmd!("rumdl")
            .args([
                "check",
                "--isolated",
                "--enable",
                "MD001",
                "--config",
                "MD001.exdoc-headings=true",
                "--fix",
                "-",
            ])
            .write_stdin(source)
            .assert()
            .code(1)
            .stdout(source)
            .stderr(predicate::str::contains("Expected heading level 3"));
    }
}

#[test]
fn azure_devops_hyphen_alias_selects_the_configured_flavor() {
    let dir = tempdir().unwrap();
    create_config(dir.path(), "[global]\nflavor = \"azure-devops\"\n");
    cargo_bin_cmd!("rumdl")
        .current_dir(dir.path())
        .args(["config", "get", "global.flavor"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"azure_devops\" [from project config]"));
    cargo_bin_cmd!("rumdl")
        .current_dir(dir.path())
        .args(["check", "--isolated", "--no-cache", "--flavor", "azure-devops", "-"])
        .write_stdin("# Title\n")
        .assert()
        .success();
}

#[test]
fn md057_hyphen_aliases_resolve_absolute_links() {
    let dir = tempdir().unwrap();
    fs::create_dir(dir.path().join("docs")).unwrap();
    fs::write(dir.path().join("mkdocs.yml"), "site_name: Test\n").unwrap();
    fs::write(dir.path().join("docs/test.md"), "[broken](/missing.md)\n").unwrap();
    for (value, diagnostic) in [
        ("relative-to-docs", "does not exist"),
        ("relative-to-roots", "was not found under the project root"),
    ] {
        create_config(
            dir.path(),
            &format!("[global]\nenable = [\"MD057\"]\n[MD057]\nabsolute-links = \"{value}\"\n"),
        );
        cargo_bin_cmd!("rumdl")
            .current_dir(dir.path())
            .args(["check", "--no-cache", "--deny-config-warnings", "docs/test.md"])
            .assert()
            .code(1)
            .stdout(predicate::str::contains(diagnostic))
            .stderr(predicate::str::is_empty());
    }
}

#[test]
fn md025_front_matter_title_pattern_alias_applies_the_regex() {
    let dir = tempdir().unwrap();
    create_config(
        dir.path(),
        "[global]\nenable = [\"MD025\"]\n[MD025]\nfront-matter-title-pattern = '^heading:'\n",
    );
    for (field, status) in [("heading", 1), ("title", 0)] {
        cargo_bin_cmd!("rumdl")
            .current_dir(dir.path())
            .args(["check", "--no-cache", "--deny-config-warnings", "-"])
            .write_stdin(format!("---\n{field}: Example\n---\n\n# Body\n"))
            .assert()
            .code(status)
            .stderr(predicate::str::is_empty());
    }
}

#[test]
fn md051_indexes_pymdown_html_ids_for_both_fragment_paths() {
    let dir = tempdir().unwrap();
    let target = "# Target\n\n[local](#Chart)\n\n/// html | figure.plot#Chart.wide\nPlot.\n///\n\n```md\n/// html | div#example\n///\n```\n";
    fs::write(dir.path().join("target.md"), target).unwrap();
    fs::write(
        dir.path().join("index.md"),
        "# Index\n\n[chart](target.md#Chart)\n\n[missing](target.md#example)\n",
    )
    .unwrap();
    cargo_bin_cmd!("rumdl")
        .current_dir(dir.path())
        .args([
            "check",
            "--isolated",
            "--no-cache",
            "--enable",
            "MD051",
            "--flavor",
            "mkdocs",
            "index.md",
            "target.md",
        ])
        .assert()
        .code(1)
        .stdout(predicate::str::contains("[MD051]").count(1))
        .stdout(predicate::str::contains("fragment 'example'"));
    cargo_bin_cmd!("rumdl")
        .current_dir(dir.path())
        .args(["check", "--isolated", "--no-cache", "--enable", "MD051", "target.md"])
        .assert()
        .code(1)
        .stdout(predicate::str::contains("#Chart"));
}

#[test]
fn md051_pymdown_list_figures_use_python_markdown_indentation() {
    let dir = tempdir().unwrap();
    let mut target = String::new();
    let mut index = String::new();
    for (container, opener, margin) in [("plain", "", ""), ("quote", "", "> "), ("note", "!!! note\n", "    ")] {
        for indent in [4, 6, 7, 8] {
            let pad = " ".repeat(indent);
            let id = format!("{container}-{indent}");
            target.push_str(&format!(
                "[local](#{id})\n\n{opener}{margin}- item\n{margin}\n{margin}{pad}/// html | figure#{id}\n{margin}{pad}Plot.\n{margin}{pad}///\n\n"
            ));
            index.push_str(&format!("[figure](target.md#{id})\n\n"));
        }
    }
    fs::write(dir.path().join("target.md"), target).unwrap();
    fs::write(dir.path().join("index.md"), index).unwrap();
    let result = cargo_bin_cmd!("rumdl")
        .current_dir(dir.path())
        .args([
            "check",
            "--isolated",
            "--no-cache",
            "--enable",
            "MD051",
            "--flavor",
            "mkdocs",
            "index.md",
            "target.md",
        ])
        .assert()
        .code(1)
        .stdout(predicate::str::contains("[MD051]").count(6));
    let output = std::str::from_utf8(&result.get_output().stdout).unwrap();
    for id in ["plain-8", "quote-8", "note-8"] {
        assert!(output.contains(&format!("Link anchor '#{id}'")), "{output}");
        assert!(output.contains(&format!("Link fragment '{id}'")), "{output}");
    }
}

#[test]
fn table_header_formatting_is_opt_in_and_configurable_independently_of_headings() {
    let dir = tempdir().unwrap();
    fs::write(
        dir.path().join("table.md"),
        "# Catalog\n\n| **Name** | `Type` | *Description* |\n| --- | --- | --- |\n",
    )
    .unwrap();
    cargo_bin_cmd!("rumdl")
        .current_dir(dir.path())
        .args(["check", "--isolated", "--no-cache", "table.md"])
        .assert()
        .success()
        .stdout(predicate::str::contains("[MD097]").count(0))
        .stderr(predicate::str::is_empty());
    create_config(
        dir.path(),
        "[global]\nenable = [\"no-formatting-in-table-headers\"]\n[MD097]\ncode = false\nemphasis = false\n[MD093]\nstrong = false\n",
    );
    cargo_bin_cmd!("rumdl")
        .current_dir(dir.path())
        .args(["check", "--no-cache", "--deny-config-warnings", "table.md"])
        .assert()
        .code(1)
        .stdout(predicate::str::contains("[MD097]").count(1))
        .stdout(predicate::str::contains("Strong emphasis in table header: **Name**"))
        .stderr(predicate::str::is_empty());
}

#[test]
fn blanket_disable_is_opt_in_and_not_suppressed_by_inline_comments() {
    let dir = tempdir().unwrap();
    fs::write(
        dir.path().join("test.md"),
        "<!-- rumdl-configure-file {\"MD098\":false} -->\n<!-- rumdl-disable-file -->\n<!-- markdownlint-disable-line -->\n",
    )
    .unwrap();
    cargo_bin_cmd!("rumdl")
        .current_dir(dir.path())
        .args(["check", "--isolated", "--no-cache", "test.md"])
        .assert()
        .success()
        .stdout(predicate::str::contains("[MD098]").count(0));
    cargo_bin_cmd!("rumdl")
        .current_dir(dir.path())
        .args([
            "check",
            "--isolated",
            "--no-cache",
            "--enable",
            "blanket-disable",
            "test.md",
        ])
        .assert()
        .code(1)
        .stdout(predicate::str::contains("[MD098]").count(2));
}

#[test]
fn entity_and_escape_rules_preserve_rendering_and_technical_strings() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("test.md");
    let source = "Press &uarr; now.\n\n*&eacute;*x stays literal.\n\nUse foo\\.bar or a\\/b.\n";
    fs::write(&path, source).unwrap();
    cargo_bin_cmd!("rumdl")
        .current_dir(dir.path())
        .args([
            "check",
            "--isolated",
            "--no-cache",
            "--enable",
            "MD099,MD100",
            "test.md",
        ])
        .assert()
        .code(1)
        .stdout(predicate::str::contains("[MD099]").count(2))
        .stdout(predicate::str::contains("[MD100]").count(2));
    cargo_bin_cmd!("rumdl")
        .current_dir(dir.path())
        .args(["fmt", "--isolated", "--no-cache", "--enable", "MD099,MD100", "test.md"])
        .assert()
        .success();
    let fixed = fs::read_to_string(path).unwrap();
    assert_eq!(fixed, source.replace("&uarr;", "↑"));
    let render = |markdown: &str| {
        let mut html = String::new();
        pulldown_cmark::html::push_html(&mut html, pulldown_cmark::Parser::new(markdown));
        html
    };
    assert_eq!(render(&fixed), render(source));
}

#[test]
fn closing_fence_indent_fix_preserves_rendering_and_never_edits_the_opener() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("test.md");
    let source = "```rust\nlet a = 1;\n  ```\n\n  ```\n  indented\n```\n\n- item\n\n  ```sh\n  make\n   ```\n\n> ```\n> quoted\n>   ```\n";
    fs::write(&path, source).unwrap();
    cargo_bin_cmd!("rumdl")
        .current_dir(dir.path())
        .args(["check", "--isolated", "--no-cache", "--enable", "MD101", "test.md"])
        .assert()
        .code(1)
        .stdout(predicate::str::contains("[MD101]").count(4));
    cargo_bin_cmd!("rumdl")
        .current_dir(dir.path())
        .args(["fmt", "--isolated", "--no-cache", "--enable", "MD101", "test.md"])
        .assert()
        .success();
    let fixed = fs::read_to_string(&path).unwrap();
    assert_eq!(
        fixed,
        "```rust\nlet a = 1;\n```\n\n  ```\n  indented\n  ```\n\n- item\n\n  ```sh\n  make\n  ```\n\n> ```\n> quoted\n> ```\n"
    );
    let render = |markdown: &str| {
        let mut html = String::new();
        pulldown_cmark::html::push_html(&mut html, pulldown_cmark::Parser::new(markdown));
        html
    };
    assert_eq!(render(&fixed), render(source));
}

#[test]
fn mdx_setext_punctuation_fix_keeps_indented_text_and_custom_id() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("guide.mdx");
    fs::write(&path, "Values\n    > 10\nonly. ||id||\n===\n").unwrap();
    cargo_bin_cmd!("rumdl")
        .current_dir(dir.path())
        .args(["fmt", "--isolated", "--no-cache", "--enable", "MD026", "guide.mdx"])
        .assert()
        .success();
    assert_eq!(
        fs::read_to_string(path).unwrap(),
        "Values\n    > 10\nonly ||id||\n===\n"
    );
}

#[test]
fn mdx_heading_capitalization_preserves_case_sensitive_links() {
    let dir = tempdir().unwrap();
    create_config(
        dir.path(),
        "[MD051]\nignore-case = false\n[MD063]\nstyle = \"title-case\"\n",
    );
    let path = dir.path().join("guide.mdx");
    let run = |command: &str, rule: &str| {
        cargo_bin_cmd!("rumdl")
            .current_dir(dir.path())
            .args([command, "--no-cache", "--enable", rule, "guide.mdx"])
            .assert()
            .success();
    };
    for suffix in [
        "||custom-id||",
        r"\{#custom-id\}",
        r#"||custom-id|| <a id="alias"></a>"#,
        r#"||custom<a id="alias"></a>-id||"#,
    ] {
        let source = format!("## my heading {suffix}\n\n[link](#custom-id)\n");
        fs::write(&path, &source).unwrap();
        run("check", "MD051");
        run("fmt", "MD063");
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            source.replace("my heading", "My Heading")
        );
        run("check", "MD051,MD063");
    }
}

#[test]
fn closing_fence_indent_checks_standalone_myst_directives() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("test.md");
    let source = "# Title\n\n:::{note}\ntext\n  :::\n";
    let expected = "# Title\n\n:::{note}\ntext\n:::\n";
    fs::write(&path, source).unwrap();
    let run = |command: &str| {
        cargo_bin_cmd!("rumdl")
            .current_dir(dir.path())
            .args([
                command,
                "--isolated",
                "--no-cache",
                "--flavor",
                "myst",
                "--enable",
                "MD101",
                "test.md",
            ])
            .assert()
    };
    run("check")
        .code(1)
        .stdout(predicate::str::contains("test.md:5:1: [MD101]"));
    for _ in 0..2 {
        run("fmt").success();
        assert_eq!(fs::read_to_string(&path).unwrap(), expected);
    }
    run("check").success();
    let render = |markdown: &str| {
        let mut html = String::new();
        pulldown_cmark::html::push_html(&mut html, pulldown_cmark::Parser::new(markdown));
        html
    };
    assert_eq!(render(source), render(expected));
}

#[test]
fn closing_fence_left_of_list_content_is_reported_but_not_fixed() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("test.md");
    let source = "- item\n\n  ```bash\n  run\n```\n\nafter\n";
    fs::write(&path, source).unwrap();
    cargo_bin_cmd!("rumdl")
        .current_dir(dir.path())
        .args(["fmt", "--isolated", "--no-cache", "--enable", "MD101", "test.md"])
        .assert()
        .success();
    assert_eq!(fs::read_to_string(&path).unwrap(), source);
    cargo_bin_cmd!("rumdl")
        .current_dir(dir.path())
        .args(["check", "--isolated", "--no-cache", "--enable", "MD101", "test.md"])
        .assert()
        .code(1)
        .stdout(predicate::str::contains("[MD101]").count(1));
}
