//! `rumdl/configInfo` answered by a server, for every source a document's
//! configuration can come from. Each case resolves the configuration and its
//! source in one call, so the answer describes the config the document is
//! actually linted under.

use std::fs;
use std::path::{Path, PathBuf};

use tower_lsp::LspService;

use super::{ConfigInfo, ConfigKind};
use crate::lsp::server::RumdlLanguageServer;

struct Workspace {
    _temp: tempfile::TempDir,
    root: PathBuf,
    user_config_dir: PathBuf,
    home_dir: PathBuf,
}

impl Workspace {
    /// A workspace beside an empty user-config directory and home, so the
    /// machine's own configs cannot answer.
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let base = crate::lsp::resolve_workspace_root(temp.path());
        let root = base.join("project");
        let user_config_dir = base.join("userconfig");
        let home_dir = base.join("home");
        for dir in [&root, &user_config_dir, &home_dir] {
            fs::create_dir_all(dir).unwrap();
        }
        Self {
            _temp: temp,
            root,
            user_config_dir,
            home_dir,
        }
    }

    /// Writes `relative` (`/`-separated) under the workspace root. The path is
    /// joined one component at a time, as discovery builds the paths it
    /// reports, so the two compare equal on Windows too.
    fn write(&self, relative: &str, content: &str) -> PathBuf {
        let path = relative
            .split('/')
            .fold(self.root.clone(), |path, part| path.join(part));
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, content).unwrap();
        path
    }

    fn write_user_config(&self, content: &str) -> PathBuf {
        let path = self.user_config_dir.join("rumdl").join("rumdl.toml");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, content).unwrap();
        path
    }

    /// A server for this workspace, started the way `initialize` starts one.
    async fn server(&self, make: impl FnOnce(tower_lsp::Client) -> RumdlLanguageServer) -> RumdlLanguageServer {
        let (service, _socket) = LspService::new(make);
        let server = service.inner().clone();
        *server.workspace_roots.write().await = vec![self.root.clone()];
        server
            .load_configuration_impl(false, Some(&self.user_config_dir), Some(&self.home_dir))
            .await;
        server
    }

    async fn discovering_server(&self) -> RumdlLanguageServer {
        self.server(|client| RumdlLanguageServer::new(client, None)).await
    }

    async fn info(&self, server: &RumdlLanguageServer, file: &Path) -> ConfigInfo {
        server
            .config_resolver
            .resolve_with_info_impl(file, Some(&self.user_config_dir), Some(&self.home_dir))
            .await
            .1
    }
}

fn info(kind: ConfigKind, path: &Path) -> ConfigInfo {
    ConfigInfo {
        kind,
        path: Some(path.to_string_lossy().into_owned()),
    }
}

#[tokio::test]
async fn a_rumdl_config_is_project() {
    let ws = Workspace::new();
    let config = ws.write(".rumdl.toml", "");
    let file = ws.write("docs/a.md", "# A\n");
    let server = ws.discovering_server().await;

    assert_eq!(ws.info(&server, &file).await, info(ConfigKind::Project, &config));
    // The second answer comes from the cache and must not differ.
    assert_eq!(ws.info(&server, &file).await, info(ConfigKind::Project, &config));
}

#[tokio::test]
async fn a_markdownlint_config_is_markdownlint_even_over_a_user_config() {
    let ws = Workspace::new();
    ws.write_user_config("[global]\ndisable = [\"MD013\"]\n");
    let config = ws.write("docs/.markdownlint.yaml", "MD013: false\n");
    let file = ws.write("docs/a.md", "# A\n");
    let server = ws.discovering_server().await;

    assert_eq!(ws.info(&server, &file).await, info(ConfigKind::Markdownlint, &config));
}

#[tokio::test]
async fn a_user_config_alone_is_user() {
    let ws = Workspace::new();
    let config = ws.write_user_config("[global]\ndisable = [\"MD013\"]\n");
    let file = ws.write("a.md", "# A\n");
    let server = ws.discovering_server().await;

    assert_eq!(ws.info(&server, &file).await, info(ConfigKind::User, &config));
}

#[tokio::test]
async fn a_second_workspace_root_answers_for_its_own_scope() {
    let ws = Workspace::new();
    ws.write(".rumdl.toml", "");
    let user = ws.write_user_config("");
    let other = ws.root.parent().unwrap().join("other");
    fs::create_dir_all(&other).unwrap();
    let file = other.join("a.md");
    fs::write(&file, "# A\n").unwrap();
    let server = ws.discovering_server().await;
    server.workspace_roots.write().await.push(other);

    // The primary root's project config is not this root's.
    assert_eq!(ws.info(&server, &file).await, info(ConfigKind::User, &user));
}

#[tokio::test]
async fn no_config_file_is_none() {
    let ws = Workspace::new();
    let file = ws.write("a.md", "# A\n");
    let server = ws.discovering_server().await;

    assert_eq!(ws.info(&server, &file).await, ConfigInfo::none());
}

#[tokio::test]
async fn a_config_the_server_was_given_is_explicit_over_a_discovered_one() {
    let ws = Workspace::new();
    let given = ws.root.parent().unwrap().join("shared.toml");
    fs::write(&given, "").unwrap();
    ws.write(".rumdl.toml", "");
    let file = ws.write("a.md", "# A\n");
    let given_str = given.to_string_lossy().into_owned();
    let server = ws
        .server(move |client| RumdlLanguageServer::new(client, Some(&given_str)))
        .await;

    assert_eq!(ws.info(&server, &file).await, info(ConfigKind::Explicit, &given));
}

#[tokio::test]
async fn a_server_that_reads_no_config_file_is_none_beside_a_project_config() {
    let ws = Workspace::new();
    ws.write(".rumdl.toml", "");
    let file = ws.write("a.md", "# A\n");
    let server = ws.server(RumdlLanguageServer::without_config_files).await;

    assert_eq!(ws.info(&server, &file).await, ConfigInfo::none());
}

#[tokio::test]
async fn an_unreadable_user_config_is_unknown_not_none() {
    let ws = Workspace::new();
    ws.write_user_config("[global\n");
    let server = ws.discovering_server().await;

    // Under a markdownlint config, which is loaded over the user config.
    let markdownlint = ws.write("docs/.markdownlint.json", "{}");
    let file = ws.write("docs/a.md", "# A\n");
    assert_eq!(ws.info(&server, &file).await, ConfigInfo::unknown());
    // And with no project config at all, where the startup load failed.
    fs::remove_file(markdownlint).unwrap();
    let file = ws.write("elsewhere/a.md", "# A\n");
    assert_eq!(ws.info(&server, &file).await, ConfigInfo::unknown());
}

/// A watched-file event for `path`, sent the way a client sends one.
async fn file_changed(server: &RumdlLanguageServer, path: &Path) {
    use tower_lsp::LanguageServer;
    use tower_lsp::lsp_types::{DidChangeWatchedFilesParams, FileChangeType, FileEvent, Url};

    server
        .did_change_watched_files(DidChangeWatchedFilesParams {
            changes: vec![FileEvent {
                uri: Url::from_file_path(path).unwrap(),
                typ: FileChangeType::CHANGED,
            }],
        })
        .await;
}

fn cache_epoch(server: &RumdlLanguageServer) -> u64 {
    server
        .config_resolver
        .config_cache_epoch
        .load(std::sync::atomic::Ordering::SeqCst)
}

/// Repairing an explicit config with a name discovery never reads applies
/// without a restart: the server reloads it when it changes.
#[tokio::test]
async fn repairing_an_explicit_config_of_any_name_applies_without_a_restart() {
    let ws = Workspace::new();
    let explicit = ws.write("lint-policy.toml", "[global\n");
    let file = ws.write("docs/a.md", "# A\n");
    let explicit_arg = explicit.to_string_lossy().into_owned();
    let server = ws
        .server(|client| RumdlLanguageServer::new(client, Some(&explicit_arg)))
        .await;
    assert_eq!(
        ws.info(&server, &file).await,
        ConfigInfo::unknown(),
        "control: unreadable"
    );

    fs::write(&explicit, "[global]\n").unwrap();
    file_changed(&server, &explicit).await;
    assert_eq!(ws.info(&server, &file).await, info(ConfigKind::Explicit, &explicit));
}

/// Under an explicit config, discovery reads no other rumdl or markdownlint
/// config, so editing one changes nothing and reloads nothing.
#[tokio::test]
async fn under_an_explicit_config_a_discoverable_config_is_not_a_config_change() {
    let ws = Workspace::new();
    let explicit = ws.write("lint-policy.toml", "[global]\n");
    let markdownlint = ws.write("docs/.markdownlint.jsonc", "{}");
    let explicit_arg = explicit.to_string_lossy().into_owned();
    let server = ws
        .server(|client| RumdlLanguageServer::new(client, Some(&explicit_arg)))
        .await;

    let before = cache_epoch(&server);
    file_changed(&server, &markdownlint).await;
    assert_eq!(cache_epoch(&server), before, "the markdownlint edit reloaded");
    file_changed(&server, &explicit).await;
    assert_ne!(
        cache_epoch(&server),
        before,
        "control: the explicit config's edit reloads"
    );
}
