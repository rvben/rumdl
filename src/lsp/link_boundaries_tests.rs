//! MD102 (`link-boundaries`) in the language server. The rule takes the
//! project root of the config that the server resolves for the document.
//! Each test sets up one way that the server finds its config.

use std::fs;
use std::path::{Path, PathBuf};

use tower_lsp::LspService;
use tower_lsp::lsp_types::{Diagnostic, NumberOrString, Url};

use crate::lsp::server::RumdlLanguageServer;
use crate::lsp::types::{ConfigurationPreference, LspRuleSettings};

const BOUNDARY: &str = "[[MD102.boundaries]]\nsource = [\"docs/user/**\"]\ndeny = [\"specs/**\"]\nreason = \"user docs must not reference specs\"\n";

const NO_PROJECT_ROOT: &str = "Link boundaries were not evaluated: no project config file gives them a project root. \
     Put the boundaries in a .rumdl.toml, pyproject.toml or markdownlint config in the project. \
     Do not use --no-config. Under editorOnly, set configPath to that file";

/// The directory `ws/` with `.git`, `specs/s.md` and the config `config` at
/// `ws/.rumdl.toml`. Beside it are an empty user-config directory and home, so
/// the machine's own configs cannot answer.
struct Workspace {
    _temp: tempfile::TempDir,
    parent: PathBuf,
    ws: PathBuf,
    user_config_dir: PathBuf,
    home_dir: PathBuf,
}

impl Workspace {
    fn new(config: &str) -> Self {
        let temp = tempfile::tempdir().unwrap();
        let parent = crate::lsp::resolve_workspace_root(temp.path());
        let ws = parent.join("ws");
        let user_config_dir = parent.join("userconfig");
        let home_dir = parent.join("home");
        for dir in [&ws.join(".git"), &user_config_dir, &home_dir] {
            fs::create_dir_all(dir).unwrap();
        }
        let workspace = Self {
            _temp: temp,
            parent,
            ws,
            user_config_dir,
            home_dir,
        };
        workspace.write(".rumdl.toml", config);
        workspace.write("specs/s.md", "# Spec\n");
        workspace
    }

    /// Writes `relative` (`/`-separated) under `ws/` and answers with its path.
    fn write(&self, relative: &str, content: &str) -> PathBuf {
        let path = relative.split('/').fold(self.ws.clone(), |path, part| path.join(part));
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, content).unwrap();
        path
    }

    /// A server with the workspace folder `root`, after `prepare` has set the
    /// editor settings, started the way `initialize` starts one.
    async fn server(
        &self,
        root: &Path,
        make: impl FnOnce(tower_lsp::Client) -> RumdlLanguageServer,
        prepare: impl FnOnce(&mut crate::lsp::types::RumdlLspConfig),
    ) -> RumdlLanguageServer {
        let (service, _socket) = LspService::new(make);
        let server = service.inner().clone();
        *server.workspace_roots.write().await = vec![root.to_path_buf()];
        prepare(&mut *server.config.write().await);
        server
            .load_configuration_impl(false, Some(&self.user_config_dir), Some(&self.home_dir))
            .await;
        server
    }
}

/// Editor settings that enable MD102 with one boundary.
fn editor_boundaries() -> LspRuleSettings {
    LspRuleSettings {
        enable: Some(vec!["MD102".to_string()]),
        rules: [(
            "MD102".to_string(),
            serde_json::json!({"boundaries": [{"source": ["docs/user/**"], "deny": ["specs/**"]}]}),
        )]
        .into_iter()
        .collect(),
        ..LspRuleSettings::default()
    }
}

/// The MD102 diagnostics of `text` at `uri`, as `line:column: message`.
async fn md102(server: &RumdlLanguageServer, uri: &Url, text: &str) -> Vec<String> {
    let diagnostics: Vec<Diagnostic> = server.lint_document(uri, text, false).await.unwrap();
    diagnostics
        .iter()
        .filter(|d| d.code == Some(NumberOrString::String("MD102".to_string())))
        .map(|d| {
            format!(
                "{}:{}: {}",
                d.range.start.line + 1,
                d.range.start.character + 1,
                d.message
            )
        })
        .collect()
}

fn file_uri(path: &Path) -> Url {
    Url::from_file_path(path).unwrap()
}

/// The same document and the same expected lines as the CLI test
/// `gives_the_same_result_from_the_workspace_and_from_its_parent`, without the
/// symlink.
#[tokio::test]
async fn reports_what_the_cli_reports_from_the_workspace_and_from_its_parent() {
    let config_for = |ws: &Path| {
        format!(
            "[global]\nextend-enable = [\"MD102\"]\n{BOUNDARY}\n[MD057]\nsearch-paths = [{}]\n",
            toml::Value::String(ws.join("specs").join("searched").display().to_string())
        )
    };
    let workspace = Workspace::new("");
    workspace.write(".rumdl.toml", &config_for(&workspace.ws));
    workspace.write("specs/searched/found.md", "# Found\n");
    let text = "# A\n\n[relative](../../specs/s.md)\n\n[dots](../../specs/../specs/./s.md)\n\n[searched](found.md)\n";
    let file = workspace.write("docs/user/a.md", text);
    let reason = "crosses boundary 'specs/**': user docs must not reference specs";
    let expected = [
        format!("3:12: Link to 'specs/s.md' {reason}"),
        format!("5:8: Link to 'specs/s.md' {reason}"),
        format!("7:12: Link to 'specs/searched/found.md' {reason}"),
    ];

    for root in [&workspace.ws, &workspace.parent] {
        let server = workspace
            .server(root, |client| RumdlLanguageServer::new(client, None), |_| {})
            .await;
        assert_eq!(
            md102(&server, &file_uri(&file), text).await,
            expected,
            "{}",
            root.display()
        );
    }
}

#[tokio::test]
async fn an_untitled_buffer_gives_one_not_evaluated_warning_when_it_has_local_links() {
    let workspace = Workspace::new(&format!("[global]\nextend-enable = [\"MD102\"]\n{BOUNDARY}"));
    let server = workspace
        .server(&workspace.ws, |client| RumdlLanguageServer::new(client, None), |_| {})
        .await;
    let untitled = Url::parse("untitled:Untitled-1").unwrap();

    assert_eq!(
        md102(&server, &untitled, "# A\n\n[s](specs/s.md) [t](other.md)\n").await,
        [
            "1:1: Link boundaries were not evaluated: the document has no file path, so no project config applies to it. \
          Give the path with --stdin-filename, or save the document in its project"
        ]
    );
    assert!(md102(&server, &untitled, "# A\n\nNo links.\n").await.is_empty());
}

/// `editorOnly` without a given config reads no config file. The project
/// config with its own boundaries does not apply. The boundaries from the
/// editor settings have no project root.
#[tokio::test]
async fn editor_only_gives_the_no_root_message_for_boundaries_from_the_editor() {
    let workspace = Workspace::new(&format!("[global]\nextend-enable = [\"MD102\"]\n{BOUNDARY}"));
    let text = "# A\n\n[s](../../specs/s.md)\n";
    let file = workspace.write("docs/user/a.md", text);
    let server = workspace
        .server(
            &workspace.ws,
            |client| RumdlLanguageServer::new(client, None),
            |config| {
                config.configuration_preference = ConfigurationPreference::EditorOnly;
                config.settings = Some(editor_boundaries());
            },
        )
        .await;

    assert_eq!(
        md102(&server, &file_uri(&file), text).await,
        [format!("1:1: {NO_PROJECT_ROOT}")]
    );
}

/// `rumdl server --no-config` reads no config file either.
#[tokio::test]
async fn no_config_gives_the_no_root_message_for_boundaries_from_the_editor() {
    let workspace = Workspace::new(&format!("[global]\nextend-enable = [\"MD102\"]\n{BOUNDARY}"));
    let text = "# A\n\n[s](../../specs/s.md)\n";
    let file = workspace.write("docs/user/a.md", text);
    let server = workspace
        .server(&workspace.ws, RumdlLanguageServer::without_config_files, |config| {
            config.settings = Some(editor_boundaries());
        })
        .await;

    assert_eq!(
        md102(&server, &file_uri(&file), text).await,
        [format!("1:1: {NO_PROJECT_ROOT}")]
    );
}

/// Under `editorOnly`, a config given with `--config` or `configPath` stays the
/// base. Its project root is the nearest directory with `.git` above the
/// config file, here `ws/`, not the directory of the config file.
#[tokio::test]
async fn a_given_config_under_editor_only_anchors_the_globs_at_its_project_root() {
    let workspace = Workspace::new("");
    let given = workspace.write(
        "config/rumdl.toml",
        &format!("[global]\nextend-enable = [\"MD102\"]\n{BOUNDARY}"),
    );
    let text = "# A\n\n[s](../../specs/s.md)\n";
    let file = workspace.write("docs/user/a.md", text);
    let expected = ["3:5: Link to 'specs/s.md' crosses boundary 'specs/**': user docs must not reference specs"];
    let given_path = given.to_string_lossy().into_owned();

    let with_cli_config = workspace
        .server(
            &workspace.ws,
            |client| RumdlLanguageServer::new(client, Some(&given_path)),
            |config| config.configuration_preference = ConfigurationPreference::EditorOnly,
        )
        .await;
    assert_eq!(
        md102(&with_cli_config, &file_uri(&file), text).await,
        expected,
        "--config"
    );

    let with_config_path = workspace
        .server(
            &workspace.ws,
            |client| RumdlLanguageServer::new(client, None),
            |config| {
                config.configuration_preference = ConfigurationPreference::EditorOnly;
                config.config_path = Some(given_path.clone());
            },
        )
        .await;
    assert_eq!(
        md102(&with_config_path, &file_uri(&file), text).await,
        expected,
        "configPath"
    );
}
