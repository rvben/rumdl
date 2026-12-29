//! Test that LSP properly handles initialization options for configuration
//! This verifies that VSCode extension settings are properly passed through

use tower_lsp::lsp_types::*;
use tower_lsp::{LanguageServer, LspService};

use rumdl_lib::lsp::RumdlLspConfig;
use rumdl_lib::lsp::server::RumdlLanguageServer;

/// Test that initialization options are properly handled
#[tokio::test]
async fn test_lsp_initialization_options() {
    let (service, _socket) = LspService::new(|client| RumdlLanguageServer::new(client, None));

    // Create initialization options that would come from VSCode
    let lsp_config = RumdlLspConfig {
        config_path: Some("/path/to/config.toml".to_string()),
        enable_linting: true,
        enable_auto_fix: false,
        enable_rules: Some(vec!["MD001".to_string(), "MD002".to_string()]),
        disable_rules: Some(vec!["MD013".to_string()]),
        ..Default::default()
    };

    let init_params = InitializeParams {
        process_id: None,
        root_path: None,
        root_uri: Some(Url::parse("file:///test").unwrap()),
        initialization_options: Some(serde_json::to_value(lsp_config).unwrap()),
        capabilities: ClientCapabilities::default(),
        trace: None,
        workspace_folders: None,
        client_info: None,
        locale: None,
    };

    let result = service.inner().initialize(init_params).await;
    assert!(result.is_ok(), "Initialization with options should succeed");

    // The server should now be configured with the provided options
    service.inner().initialized(InitializedParams {}).await;
}

/// Test that enable_rules properly filters rules
#[tokio::test]
async fn test_enable_rules_filtering() {
    let (service, _socket) = LspService::new(|client| RumdlLanguageServer::new(client, None));

    // Only enable MD001 and MD018
    let lsp_config = RumdlLspConfig {
        config_path: None,
        enable_linting: true,
        enable_auto_fix: false,
        enable_rules: Some(vec!["MD001".to_string(), "MD018".to_string()]),
        disable_rules: None,
        ..Default::default()
    };

    let init_params = InitializeParams {
        process_id: None,
        root_path: None,
        root_uri: Some(Url::parse("file:///test").unwrap()),
        initialization_options: Some(serde_json::to_value(lsp_config).unwrap()),
        capabilities: ClientCapabilities::default(),
        trace: None,
        workspace_folders: None,
        client_info: None,
        locale: None,
    };

    service.inner().initialize(init_params).await.unwrap();
    service.inner().initialized(InitializedParams {}).await;

    // Open a document with multiple issues
    let uri = Url::parse("file:///test/select.md").unwrap();
    let text = r#"#Missing space after hash (MD018)

## Heading 2

This line is way too long and should trigger MD013 but it's not in enable_rules so it should be ignored completely."#;

    service
        .inner()
        .did_open(DidOpenTextDocumentParams {
            text_document: TextDocumentItem {
                uri: uri.clone(),
                language_id: "markdown".to_string(),
                version: 1,
                text: text.to_string(),
            },
        })
        .await;

    // Request diagnostics
    let diag_params = DocumentDiagnosticParams {
        text_document: TextDocumentIdentifier { uri: uri.clone() },
        identifier: None,
        previous_result_id: None,
        work_done_progress_params: WorkDoneProgressParams::default(),
        partial_result_params: PartialResultParams::default(),
    };

    let result = service.inner().diagnostic(diag_params).await;
    assert!(result.is_ok(), "Diagnostic request should succeed");

    if let Ok(DocumentDiagnosticReportResult::Report(report)) = result {
        match report {
            DocumentDiagnosticReport::Full(full_report) => {
                let diagnostics = full_report.full_document_diagnostic_report.items;

                // Should only have MD018 diagnostic, not MD013
                assert!(
                    diagnostics
                        .iter()
                        .any(|d| d.code == Some(NumberOrString::String("MD018".to_string()))),
                    "Should have MD018 diagnostic"
                );
                assert!(
                    !diagnostics
                        .iter()
                        .any(|d| d.code == Some(NumberOrString::String("MD013".to_string()))),
                    "Should NOT have MD013 diagnostic as it's not in enable_rules"
                );
            }
            _ => panic!("Expected full diagnostic report"),
        }
    }
}

/// Test that disable_rules properly filters out rules
#[tokio::test]
async fn test_disable_rules_filtering() {
    let (service, _socket) = LspService::new(|client| RumdlLanguageServer::new(client, None));

    // Ignore MD013 (line length) and MD018 (no space after hash)
    let lsp_config = RumdlLspConfig {
        config_path: None,
        enable_linting: true,
        enable_auto_fix: false,
        enable_rules: None,
        disable_rules: Some(vec!["MD013".to_string(), "MD018".to_string()]),
        ..Default::default()
    };

    let init_params = InitializeParams {
        process_id: None,
        root_path: None,
        root_uri: Some(Url::parse("file:///test").unwrap()),
        initialization_options: Some(serde_json::to_value(lsp_config).unwrap()),
        capabilities: ClientCapabilities::default(),
        trace: None,
        workspace_folders: None,
        client_info: None,
        locale: None,
    };

    service.inner().initialize(init_params).await.unwrap();
    service.inner().initialized(InitializedParams {}).await;

    // Open a document with issues that should be ignored
    let uri = Url::parse("file:///test/ignore.md").unwrap();
    let text = r#"#Missing space (MD018 - should be ignored)

This line is way too long and would normally trigger MD013 but it should be ignored due to disable_rules configuration."#;

    service
        .inner()
        .did_open(DidOpenTextDocumentParams {
            text_document: TextDocumentItem {
                uri: uri.clone(),
                language_id: "markdown".to_string(),
                version: 1,
                text: text.to_string(),
            },
        })
        .await;

    // Request diagnostics
    let diag_params = DocumentDiagnosticParams {
        text_document: TextDocumentIdentifier { uri },
        identifier: None,
        previous_result_id: None,
        work_done_progress_params: WorkDoneProgressParams::default(),
        partial_result_params: PartialResultParams::default(),
    };

    let result = service.inner().diagnostic(diag_params).await;
    assert!(result.is_ok(), "Diagnostic request should succeed");

    if let Ok(DocumentDiagnosticReportResult::Report(report)) = result {
        match report {
            DocumentDiagnosticReport::Full(full_report) => {
                let diagnostics = full_report.full_document_diagnostic_report.items;

                // Should not have MD013 or MD018 diagnostics as they're ignored
                assert!(
                    !diagnostics
                        .iter()
                        .any(|d| d.code == Some(NumberOrString::String("MD013".to_string()))),
                    "Should NOT have MD013 diagnostic as it's in disable_rules"
                );
                assert!(
                    !diagnostics
                        .iter()
                        .any(|d| d.code == Some(NumberOrString::String("MD018".to_string()))),
                    "Should NOT have MD018 diagnostic as it's in disable_rules"
                );
            }
            _ => panic!("Expected full diagnostic report"),
        }
    }
}

/// Test that both enable_rules and disable_rules work together
#[tokio::test]
async fn test_select_and_disable_rules_together() {
    let (service, _socket) = LspService::new(|client| RumdlLanguageServer::new(client, None));

    // Select MD001, MD013, MD018 but ignore MD013
    // Result: only MD001 and MD018 should be active
    let lsp_config = RumdlLspConfig {
        config_path: None,
        enable_linting: true,
        enable_auto_fix: false,
        enable_rules: Some(vec!["MD001".to_string(), "MD013".to_string(), "MD018".to_string()]),
        disable_rules: Some(vec!["MD013".to_string()]),
        ..Default::default()
    };

    let init_params = InitializeParams {
        process_id: None,
        root_path: None,
        root_uri: Some(Url::parse("file:///test").unwrap()),
        initialization_options: Some(serde_json::to_value(lsp_config).unwrap()),
        capabilities: ClientCapabilities::default(),
        trace: None,
        workspace_folders: None,
        client_info: None,
        locale: None,
    };

    service.inner().initialize(init_params).await.unwrap();
    service.inner().initialized(InitializedParams {}).await;

    // Open a document with various issues
    let uri = Url::parse("file:///test/combined.md").unwrap();
    let text = r#"#Missing space (MD018)

This line is way too long and would trigger MD013 but it's in disable_rules so should be filtered out even though it's in enable_rules."#;

    service
        .inner()
        .did_open(DidOpenTextDocumentParams {
            text_document: TextDocumentItem {
                uri: uri.clone(),
                language_id: "markdown".to_string(),
                version: 1,
                text: text.to_string(),
            },
        })
        .await;

    // Request diagnostics
    let diag_params = DocumentDiagnosticParams {
        text_document: TextDocumentIdentifier { uri },
        identifier: None,
        previous_result_id: None,
        work_done_progress_params: WorkDoneProgressParams::default(),
        partial_result_params: PartialResultParams::default(),
    };

    let result = service.inner().diagnostic(diag_params).await;
    assert!(result.is_ok(), "Diagnostic request should succeed");

    if let Ok(DocumentDiagnosticReportResult::Report(report)) = result {
        match report {
            DocumentDiagnosticReport::Full(full_report) => {
                let diagnostics = full_report.full_document_diagnostic_report.items;

                // Should have MD018 but not MD013
                assert!(
                    diagnostics
                        .iter()
                        .any(|d| d.code == Some(NumberOrString::String("MD018".to_string()))),
                    "Should have MD018 diagnostic as it's in enable_rules and not ignored"
                );
                assert!(
                    !diagnostics
                        .iter()
                        .any(|d| d.code == Some(NumberOrString::String("MD013".to_string()))),
                    "Should NOT have MD013 diagnostic as it's in disable_rules (even though also in enable_rules)"
                );
            }
            _ => panic!("Expected full diagnostic report"),
        }
    }
}

/// Test that workspace/didChangeConfiguration properly updates settings
#[tokio::test]
async fn test_did_change_configuration_neovim_style() {
    let (service, _socket) = LspService::new(|client| RumdlLanguageServer::new(client, None));

    // Initialize with default config - but USE initializationOptions to disable MD018
    // This tests that the initialization path works correctly
    let lsp_config = RumdlLspConfig {
        config_path: None,
        enable_linting: true,
        enable_auto_fix: false,
        enable_rules: None,
        disable_rules: Some(vec!["MD018".to_string()]),
        ..Default::default()
    };

    let init_params = InitializeParams {
        process_id: None,
        root_path: None,
        root_uri: Some(Url::parse("file:///test").unwrap()),
        initialization_options: Some(serde_json::to_value(lsp_config).unwrap()),
        capabilities: ClientCapabilities::default(),
        trace: None,
        workspace_folders: None,
        client_info: None,
        locale: None,
    };

    service.inner().initialize(init_params).await.unwrap();
    service.inner().initialized(InitializedParams {}).await;

    // Open a document with MD018 issue (missing space after #)
    let uri = Url::parse("file:///test/config_change.md").unwrap();
    let text = r#"#Missing space after hash (MD018)

Some content here."#;

    service
        .inner()
        .did_open(DidOpenTextDocumentParams {
            text_document: TextDocumentItem {
                uri: uri.clone(),
                language_id: "markdown".to_string(),
                version: 1,
                text: text.to_string(),
            },
        })
        .await;

    // Request diagnostics - MD018 should be disabled from initialization
    let diag_params = DocumentDiagnosticParams {
        text_document: TextDocumentIdentifier { uri: uri.clone() },
        identifier: None,
        previous_result_id: None,
        work_done_progress_params: WorkDoneProgressParams::default(),
        partial_result_params: PartialResultParams::default(),
    };

    let result = service.inner().diagnostic(diag_params).await;
    assert!(result.is_ok(), "Diagnostic request should succeed");

    if let Ok(DocumentDiagnosticReportResult::Report(report)) = result {
        match report {
            DocumentDiagnosticReport::Full(full_report) => {
                let diagnostics = full_report.full_document_diagnostic_report.items;

                // Should NOT have MD018 diagnostic because it was disabled in initialization
                assert!(
                    !diagnostics
                        .iter()
                        .any(|d| d.code == Some(NumberOrString::String("MD018".to_string()))),
                    "Should NOT have MD018 diagnostic after disabling via initializationOptions"
                );
            }
            _ => panic!("Expected full diagnostic report"),
        }
    }
}

/// Test that workspace/didChangeConfiguration can dynamically update settings
#[tokio::test]
async fn test_did_change_configuration_dynamic_update() {
    let (service, _socket) = LspService::new(|client| RumdlLanguageServer::new(client, None));

    // Initialize with default config (no rules disabled)
    let init_params = InitializeParams {
        process_id: None,
        root_path: None,
        root_uri: Some(Url::parse("file:///test").unwrap()),
        initialization_options: None,
        capabilities: ClientCapabilities::default(),
        trace: None,
        workspace_folders: None,
        client_info: None,
        locale: None,
    };

    service.inner().initialize(init_params).await.unwrap();
    service.inner().initialized(InitializedParams {}).await;

    // Open a document with MD018 issue (missing space after #)
    let uri = Url::parse("file:///test/config_change2.md").unwrap();
    let text = r#"#Missing space after hash (MD018)

Some content here."#;

    service
        .inner()
        .did_open(DidOpenTextDocumentParams {
            text_document: TextDocumentItem {
                uri: uri.clone(),
                language_id: "markdown".to_string(),
                version: 1,
                text: text.to_string(),
            },
        })
        .await;

    // First verify MD018 is reported BEFORE configuration change
    let diag_params = DocumentDiagnosticParams {
        text_document: TextDocumentIdentifier { uri: uri.clone() },
        identifier: None,
        previous_result_id: None,
        work_done_progress_params: WorkDoneProgressParams::default(),
        partial_result_params: PartialResultParams::default(),
    };

    let result = service.inner().diagnostic(diag_params.clone()).await;
    assert!(result.is_ok(), "Diagnostic request should succeed");

    if let Ok(DocumentDiagnosticReportResult::Report(report)) = result {
        match report {
            DocumentDiagnosticReport::Full(full_report) => {
                let diagnostics = full_report.full_document_diagnostic_report.items;

                // SHOULD have MD018 diagnostic initially
                assert!(
                    diagnostics
                        .iter()
                        .any(|d| d.code == Some(NumberOrString::String("MD018".to_string()))),
                    "Should have MD018 diagnostic before configuration change"
                );
            }
            _ => panic!("Expected full diagnostic report"),
        }
    }

    // Now send a configuration change to disable MD018 (Neovim style)
    // Format: { "rumdl": { "disable": ["MD018"] } }
    let settings = serde_json::json!({
        "rumdl": {
            "disable": ["MD018"]
        }
    });

    service
        .inner()
        .did_change_configuration(DidChangeConfigurationParams { settings })
        .await;

    // Request diagnostics again - MD018 should now be disabled
    let result = service.inner().diagnostic(diag_params).await;
    assert!(result.is_ok(), "Diagnostic request should succeed");

    if let Ok(DocumentDiagnosticReportResult::Report(report)) = result {
        match report {
            DocumentDiagnosticReport::Full(full_report) => {
                let diagnostics = full_report.full_document_diagnostic_report.items;

                // Should NOT have MD018 diagnostic after disabling it via config change
                assert!(
                    !diagnostics
                        .iter()
                        .any(|d| d.code == Some(NumberOrString::String("MD018".to_string()))),
                    "Should NOT have MD018 diagnostic after disabling via didChangeConfiguration"
                );
            }
            _ => panic!("Expected full diagnostic report"),
        }
    }
}

/// Test that workspace/didChangeConfiguration handles rule-specific settings
#[tokio::test]
async fn test_did_change_configuration_rule_settings() {
    let (service, _socket) = LspService::new(|client| RumdlLanguageServer::new(client, None));

    // Initialize
    let init_params = InitializeParams {
        process_id: None,
        root_path: None,
        root_uri: Some(Url::parse("file:///test").unwrap()),
        initialization_options: None,
        capabilities: ClientCapabilities::default(),
        trace: None,
        workspace_folders: None,
        client_info: None,
        locale: None,
    };

    service.inner().initialize(init_params).await.unwrap();
    service.inner().initialized(InitializedParams {}).await;

    // Send configuration with rule-specific settings (Neovim style)
    // Format: { "rumdl": { "MD013": { "lineLength": 200 } } }
    let settings = serde_json::json!({
        "rumdl": {
            "MD013": {
                "lineLength": 200
            }
        }
    });

    service
        .inner()
        .did_change_configuration(DidChangeConfigurationParams { settings })
        .await;

    // The config should now have the rule settings stored
    // (We can't easily verify the internal state, but we verify it doesn't crash)
}

/// Test that workspace/didChangeConfiguration handles direct settings (no rumdl wrapper)
#[tokio::test]
async fn test_did_change_configuration_direct_settings() {
    let (service, _socket) = LspService::new(|client| RumdlLanguageServer::new(client, None));

    // Initialize
    let init_params = InitializeParams {
        process_id: None,
        root_path: None,
        root_uri: Some(Url::parse("file:///test").unwrap()),
        initialization_options: None,
        capabilities: ClientCapabilities::default(),
        trace: None,
        workspace_folders: None,
        client_info: None,
        locale: None,
    };

    service.inner().initialize(init_params).await.unwrap();
    service.inner().initialized(InitializedParams {}).await;

    // Send configuration directly without "rumdl" wrapper
    // Some editors might send settings this way
    let settings = serde_json::json!({
        "disable": ["MD009", "MD010"],
        "lineLength": 100
    });

    service
        .inner()
        .did_change_configuration(DidChangeConfigurationParams { settings })
        .await;

    // Should handle gracefully without crashing
}

/// Which of MD012, MD013, MD018, MD041 and the opt-in MD060 a server started with
/// `options` reports for a document that breaks all of them (MD013 only with a line
/// length under 4), in a project with `config` as its `.rumdl.toml`.
async fn reported_rules(config: &str, options: serde_json::Value) -> Vec<String> {
    reported_rules_after_change(config, options, None).await
}

/// The same after the editor also sent `change` as `workspace/didChangeConfiguration`.
async fn reported_rules_after_change(
    config: &str,
    options: serde_json::Value,
    change: Option<serde_json::Value>,
) -> Vec<String> {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    std::fs::write(root.join(".rumdl.toml"), config).unwrap();
    let (service, _socket) = LspService::new(|client| RumdlLanguageServer::new(client, None));
    let server = service.inner();
    let params = InitializeParams {
        root_uri: Some(Url::from_file_path(&root).unwrap()),
        initialization_options: Some(options),
        ..Default::default()
    };
    server.initialize(params).await.unwrap();
    server.initialized(InitializedParams {}).await;
    if let Some(settings) = change {
        server
            .did_change_configuration(DidChangeConfigurationParams { settings })
            .await;
    }

    let uri = Url::from_file_path(root.join("a.md")).unwrap();
    let text = "#No space\n\n| a | b |\n|---|---|\n|1|2|\n\n\n\nEnd\n";
    let text_document = TextDocumentItem::new(uri.clone(), "markdown".to_string(), 1, text.to_string());
    server.did_open(DidOpenTextDocumentParams { text_document }).await;
    let params = DocumentDiagnosticParams {
        text_document: TextDocumentIdentifier { uri },
        identifier: None,
        previous_result_id: None,
        work_done_progress_params: WorkDoneProgressParams::default(),
        partial_result_params: PartialResultParams::default(),
    };
    let Ok(DocumentDiagnosticReportResult::Report(DocumentDiagnosticReport::Full(report))) =
        server.diagnostic(params).await
    else {
        panic!("expected a full diagnostic report");
    };
    let mut rules: Vec<_> = report
        .full_document_diagnostic_report
        .items
        .into_iter()
        .filter_map(|diagnostic| match diagnostic.code {
            Some(NumberOrString::String(rule)) => Some(rule),
            _ => None,
        })
        .filter(|rule| ["MD012", "MD013", "MD018", "MD041", "MD060"].contains(&rule.as_str()))
        .collect();
    rules.sort();
    rules.dedup();
    rules
}

/// The rule lists of the editor select rules as those of a config file do: "all" is
/// every rule, and a list can name an opt-in rule. Each case: the options, and the
/// rules that run.
#[tokio::test]
async fn the_rule_lists_of_the_editor_select_as_those_of_a_config_file() {
    let every = ["MD012", "MD018", "MD041", "MD060"];
    let cases: [(serde_json::Value, &[&str]); 16] = [
        (serde_json::json!({}), &["MD012", "MD018", "MD041"]),
        (
            serde_json::json!({"enableRules": [], "disableRules": [], "settings": {"enable": [], "disable": []}}),
            &["MD012", "MD018", "MD041"],
        ),
        (serde_json::json!({"enableRules": ["all"]}), &every),
        (serde_json::json!({"enableRules": ["ALL"]}), &every),
        (serde_json::json!({"settings": {"enable": ["All"]}}), &every),
        (serde_json::json!({"disableRules": ["all"]}), &[]),
        (serde_json::json!({"settings": {"disable": ["ALL"]}}), &[]),
        (serde_json::json!({"enableRules": ["MD060"]}), &["MD060"]),
        (
            serde_json::json!({"enableRules": ["MD012"], "settings": {"enable": ["table-format"]}}),
            &["MD012", "MD060"],
        ),
        (
            serde_json::json!({"enableRules": ["MD018"], "disableRules": ["all"]}),
            &["MD018"],
        ),
        (
            serde_json::json!({"disableRules": ["ALL"], "settings": {"enable": ["no-missing-space-atx"]}}),
            &["MD018"],
        ),
        (
            serde_json::json!({"enableRules": ["all"], "disableRules": ["all"]}),
            &every,
        ),
        (
            serde_json::json!({"enableRules": ["all"], "disableRules": ["MD018"]}),
            &["MD012", "MD041", "MD060"],
        ),
        (
            serde_json::json!({"enableRules": ["all"], "settings": {"disable": ["no-missing-space-atx"]}}),
            &["MD012", "MD041", "MD060"],
        ),
        // A rule that the editor disables by name does not run, whatever else is listed.
        (
            serde_json::json!({"enableRules": ["MD012", "MD018"], "disableRules": ["all", "MD018"]}),
            &["MD012"],
        ),
        (
            serde_json::json!({"disableRules": ["MD012"], "settings": {"disable": ["MD041"]}}),
            &["MD018"],
        ),
    ];
    for preference in ["editorFirst", "filesystemFirst", "editorOnly"] {
        for (options, expected) in &cases {
            let mut options = options.clone();
            options["configurationPreference"] = preference.into();
            assert_eq!(reported_rules("", options.clone()).await, *expected, "{options}");
        }
    }
}

/// What the lists of the editor and of the project's config come to together. Each
/// case: the config, the options, and the rules that run.
#[tokio::test]
async fn the_rule_lists_of_the_editor_go_over_those_of_the_config() {
    let cases: [(&str, serde_json::Value, &[&str]); 12] = [
        // An `enable` list of the editor replaces what the config selects.
        (
            "enable = [\"MD018\"]",
            serde_json::json!({"enableRules": ["MD012"]}),
            &["MD012"],
        ),
        (
            "enable = [\"MD018\"]",
            serde_json::json!({"settings": {"enable": ["MD012"]}}),
            &["MD012"],
        ),
        (
            "extend-enable = [\"MD060\"]",
            serde_json::json!({"enableRules": ["MD012"]}),
            &["MD012"],
        ),
        ("enable = []", serde_json::json!({"enableRules": ["MD012"]}), &["MD012"]),
        (
            "disable = [\"ALL\"]",
            serde_json::json!({"enableRules": ["MD012"]}),
            &["MD012"],
        ),
        // A rule that the config disables stays off.
        (
            "disable = [\"MD018\"]",
            serde_json::json!({"enableRules": ["all"]}),
            &["MD012", "MD041", "MD060"],
        ),
        (
            "extend-disable = [\"MD018\"]",
            serde_json::json!({"enableRules": ["MD012", "MD018"]}),
            &["MD012"],
        ),
        (
            "disable = [\"MD018\"]",
            serde_json::json!({"enableRules": ["MD012", "MD018"], "disableRules": ["all"]}),
            &["MD012"],
        ),
        // A `disable` list of the editor takes rules out of what the config selects.
        (
            "disable = [\"ALL\"]\nenable = [\"MD012\", \"MD018\"]",
            serde_json::json!({"disableRules": ["MD018"]}),
            &["MD012"],
        ),
        // "all" spares the rules that the config enables by name, as `--disable all` does.
        (
            "enable = [\"MD018\"]",
            serde_json::json!({"disableRules": ["all"]}),
            &["MD018"],
        ),
        (
            "disable = [\"all\"]\nenable = [\"MD018\"]",
            serde_json::json!({"disableRules": ["all"]}),
            &["MD018"],
        ),
        // In a config, a name next to "all" in `disable` has no effect.
        (
            "disable = [\"all\", \"MD018\"]",
            serde_json::json!({"enableRules": ["MD018"], "disableRules": ["all"]}),
            &["MD018"],
        ),
    ];
    for preference in ["editorFirst", "filesystemFirst"] {
        for (config, options, expected) in &cases {
            let mut options = options.clone();
            options["configurationPreference"] = preference.into();
            let rules = reported_rules(&format!("[global]\n{config}\n"), options.clone()).await;
            assert_eq!(rules, *expected, "{config} {options}");
        }
    }
}

/// `enabled` in the options of a rule switches that rule on or off, as it does in a
/// config file. Each case: the options, and the rules that run.
#[tokio::test]
async fn enabled_in_the_options_of_a_rule_selects_it() {
    let default = ["MD012", "MD018", "MD041"];
    let cases: [(serde_json::Value, &[&str]); 15] = [
        (serde_json::json!({"MD018": {"enabled": false}}), &["MD012", "MD041"]),
        // `all` is a word for the lists, and no rule.
        (serde_json::json!({"settings": {"all": {"enabled": false}}}), &default),
        (serde_json::json!({"MD018": {"enabled": true}}), &default),
        (
            serde_json::json!({"settings": {"table-format": {"enabled": true}}}),
            &["MD012", "MD018", "MD041", "MD060"],
        ),
        // Next to the lists of the editor.
        (
            serde_json::json!({"enableRules": ["MD012"], "MD060": {"enabled": true}}),
            &["MD012", "MD060"],
        ),
        (
            serde_json::json!({"enableRules": ["MD012", "MD018"], "MD018": {"enabled": false}}),
            &["MD012"],
        ),
        (
            serde_json::json!({"enableRules": ["all"], "disableRules": ["all"], "MD018": {"enabled": false}}),
            &["MD012", "MD041", "MD060"],
        ),
        (
            serde_json::json!({"disableRules": ["no-missing-space-atx"], "MD018": {"enabled": true}}),
            &default,
        ),
        (
            serde_json::json!({"disable": ["MD012", "MD018"], "no-missing-space-atx": {"enabled": true}}),
            &["MD018", "MD041"],
        ),
        (
            serde_json::json!({"disableRules": ["all"], "MD018": {"enabled": true}}),
            &[],
        ),
        // What is said under the ID of the rule counts.
        (
            serde_json::json!({"MD018": {"enabled": true}, "no-missing-space-atx": {"enabled": false}}),
            &default,
        ),
        (
            serde_json::json!({"MD018": {"enabled": false}, "no-missing-space-atx": {"enabled": true}}),
            &["MD012", "MD041"],
        ),
        (serde_json::json!({"MD018": {"enabled": null}}), &default),
        (serde_json::json!({"MD018": {"enabled": "false"}}), &default),
        // Other options say nothing about whether the rule runs.
        (serde_json::json!({"MD060": {"style": "aligned"}}), &default),
    ];
    for preference in ["editorFirst", "filesystemFirst", "editorOnly"] {
        for (options, expected) in &cases {
            let mut options = options.clone();
            options["configurationPreference"] = preference.into();
            assert_eq!(reported_rules("", options.clone()).await, *expected, "{options}");
        }
    }
}

/// Each case: the config, the options, and the rules that run if the editor goes
/// first and if the config does.
#[tokio::test]
async fn enabled_in_the_options_of_a_rule_goes_over_the_config() {
    let default = ["MD012", "MD018", "MD041"];
    let without_md012 = ["MD018", "MD041"];
    let without_md018 = ["MD012", "MD041"];
    let every = ["MD012", "MD018", "MD041", "MD060"];
    let cases: [(&str, serde_json::Value, &[&str], &[&str]); 9] = [
        // A rule that the config disables stays off.
        (
            "[global]\ndisable = [\"MD018\"]",
            serde_json::json!({"MD018": {"enabled": true}}),
            &without_md018,
            &without_md018,
        ),
        (
            "[global]\nextend-disable = [\"MD018\"]",
            serde_json::json!({"disableRules": ["MD018"], "MD018": {"enabled": true}}),
            &without_md018,
            &without_md018,
        ),
        (
            "[MD018]\nenabled = false",
            serde_json::json!({"MD018": {"enabled": true}}),
            &without_md018,
            &without_md018,
        ),
        (
            "[global]\nextend-enable = [\"MD060\"]",
            serde_json::json!({"MD060": {"enabled": false}}),
            &default,
            &default,
        ),
        (
            "[global]\nenable = [\"MD012\", \"MD018\"]",
            serde_json::json!({"MD018": {"enabled": false}, "MD060": {"enabled": true}}),
            &["MD012", "MD060"],
            &["MD012", "MD060"],
        ),
        // A severity is none of the options that a config can have for a rule.
        (
            "[MD018]\nseverity = \"error\"",
            serde_json::json!({"MD018": {"enabled": false}}),
            &without_md018,
            &without_md018,
        ),
        // Where the config goes first, its options for a rule replace those of the editor.
        (
            "[MD012]\nmaximum = 1",
            serde_json::json!({"MD012": {"enabled": false}}),
            &without_md012,
            &default,
        ),
        (
            "[MD060]\nstyle = \"aligned\"",
            serde_json::json!({"MD060": {"enabled": true}}),
            &every,
            &default,
        ),
        (
            "[MD060]\nenabled = true",
            serde_json::json!({"MD060": {"enabled": false}}),
            &default,
            &every,
        ),
    ];
    for (config, options, editor_first, config_first) in &cases {
        for (preference, expected) in [("editorFirst", editor_first), ("filesystemFirst", config_first)] {
            let mut options = options.clone();
            options["configurationPreference"] = preference.into();
            let rules = reported_rules(config, options.clone()).await;
            assert_eq!(rules, **expected, "{config} {options}");
        }
    }
}

/// Server options and rule settings work side by side, in the options at the start as
/// in a change, with or without a `rumdl` section around them. Each case: what the
/// editor sends, and the rules that run.
#[tokio::test]
async fn server_options_and_rule_settings_apply_together() {
    let cases: [(serde_json::Value, &[&str]); 16] = [
        (
            serde_json::json!({"disableRules": ["MD018"], "MD012": {"maximum": 5}}),
            &["MD041"],
        ),
        (
            serde_json::json!({"MD012": {"maximum": 5}, "enableRules": ["MD012", "MD018"]}),
            &["MD018"],
        ),
        (
            serde_json::json!({"lineLength": 3, "disableRules": ["MD018"]}),
            &["MD012", "MD013", "MD041"],
        ),
        (
            serde_json::json!({"enableRules": ["MD012", "MD018"], "disable": ["MD018"]}),
            &["MD012"],
        ),
        (serde_json::json!({"enableLinting": false, "disable": ["MD018"]}), &[]),
        // Rule settings can stand under `settings`, next to it, or in both places.
        (
            serde_json::json!({"settings": {"MD012": {"maximum": 5}}, "disable": ["MD018"]}),
            &["MD041"],
        ),
        (
            serde_json::json!({"disable": ["MD018"], "settings": {"disable": ["MD012"]}}),
            &["MD041"],
        ),
        // The options of a rule come together, in whatever spelling each place has them.
        (
            serde_json::json!({"MD012": {"maximum": null}, "settings": {"MD012": {"maximum": 5}}}),
            &["MD018", "MD041"],
        ),
        (
            serde_json::json!({"MD013": {"lineLength": 3}, "settings": {"MD013": {"line-length": 100}}}),
            &["MD012", "MD013", "MD018", "MD041"],
        ),
        (
            serde_json::json!({
                "MD013": {"line_length": 3},
                "settings": {"MD013": {"line_length": 90, "lineLength": 100}},
            }),
            &["MD012", "MD013", "MD018", "MD041"],
        ),
        // What cannot be used takes nothing else along.
        (
            serde_json::json!({"enableLinting": "no", "disableRules": ["MD018"], "MD012": {"maximum": 5}}),
            &["MD041"],
        ),
        (
            serde_json::json!({"disableRules": "MD012", "disable": ["MD018"]}),
            &["MD012", "MD041"],
        ),
        (
            serde_json::json!({"settings": {"lineLength": "wide", "disable": ["MD018"]}}),
            &["MD012", "MD041"],
        ),
        (
            serde_json::json!({"settings": 5, "disable": ["MD018"]}),
            &["MD012", "MD041"],
        ),
        (
            serde_json::json!({"asdfqwer": 1, "disableRules": ["MD018"], "MD012": {"maximum": 5}}),
            &["MD041"],
        ),
        // `null` is a setting that is not set.
        (
            serde_json::json!({
                "enableLinting": null, "enableRules": null, "settings": null, "enable": null,
                "lineLength": null, "MD041": null, "disable": ["MD018"],
            }),
            &["MD012", "MD041"],
        ),
    ];
    let none = serde_json::json!({});
    for (settings, expected) in &cases {
        for settings in [settings.clone(), serde_json::json!({ "rumdl": settings })] {
            let rules = reported_rules("", settings.clone()).await;
            assert_eq!(rules, *expected, "at the start: {settings}");
            let rules = reported_rules_after_change("", none.clone(), Some(settings.clone())).await;
            assert_eq!(rules, *expected, "changed: {settings}");
        }
    }
}
