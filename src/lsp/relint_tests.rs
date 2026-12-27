//! End-to-end tests for re-linting open documents after a workspace index change.
//!
//! These drive a real `LspService` over an in-memory duplex stream and read the
//! frames the server writes, because the defect they cover is the absence of a
//! message: the server can compute the right diagnostics and simply never tell
//! the editor. A test that calls a server method directly asks for the answer,
//! and so cannot see whether anything was ever sent.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader, DuplexStream, ReadHalf, WriteHalf};
use tokio::sync::Mutex;
use tower_lsp::lsp_types::Url;
use tower_lsp::{LspService, Server};

use crate::lsp::server::RumdlLanguageServer;
use crate::lsp::types::IndexState;

/// How long a test waits for a message that should arrive within a debounce
/// interval or two. Generous, because the failure it guards is a message that
/// never comes at all rather than one that comes late.
const WAIT_TIMEOUT: Duration = Duration::from_secs(10);

/// A client speaking LSP to a real server over an in-memory pipe.
struct LspTestClient {
    writer: Arc<Mutex<WriteHalf<DuplexStream>>>,
    received: Arc<Mutex<Vec<Value>>>,
    next_id: AtomicI64,
    /// The server itself, for the few assertions about state rather than
    /// messages (waiting for the index to finish building).
    server: RumdlLanguageServer,
}

impl LspTestClient {
    /// Start a server whose configuration is exactly `config_path`.
    ///
    /// Passed as the `--config` path rather than left to discovery so the test
    /// cannot pick up a config from the machine it runs on.
    fn start(config_path: &Path) -> Self {
        let config_path = config_path.to_string_lossy().into_owned();
        let (service, socket) =
            crate::lsp::build_service(move |client| RumdlLanguageServer::new(client, Some(&config_path)));
        let server = service.inner().clone();

        let (client_end, server_end) = tokio::io::duplex(1024 * 1024);
        let (server_read, server_write) = tokio::io::split(server_end);
        tokio::spawn(Server::new(server_read, server_write, socket).serve(service));

        let (client_read, client_write) = tokio::io::split(client_end);
        let writer = Arc::new(Mutex::new(client_write));
        let received = Arc::new(Mutex::new(Vec::new()));
        tokio::spawn(read_loop(BufReader::new(client_read), writer.clone(), received.clone()));

        Self {
            writer,
            received,
            next_id: AtomicI64::new(1),
            server,
        }
    }

    async fn notify(&self, method: &str, params: Value) {
        write_frame(
            &self.writer,
            &json!({"jsonrpc": "2.0", "method": method, "params": params}),
        )
        .await;
    }

    /// Send a request and wait for its response.
    async fn request(&self, method: &str, params: Value) -> Value {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        write_frame(
            &self.writer,
            &json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}),
        )
        .await;
        self.wait_for(&format!("a response to {method}"), |messages| {
            messages
                .iter()
                .find(|m| m.get("method").is_none() && m.get("id").and_then(Value::as_i64) == Some(id))
                .cloned()
        })
        .await
    }

    /// Poll the received messages until `predicate` answers, or fail the test.
    ///
    /// Reads the whole history each time rather than a stream position, so a
    /// message that arrived before the wait started still counts: these tests
    /// ask whether something was ever sent, not when.
    async fn wait_for<T>(&self, what: &str, mut predicate: impl FnMut(&[Value]) -> Option<T>) -> T {
        let deadline = Instant::now() + WAIT_TIMEOUT;
        loop {
            {
                let messages = self.received.lock().await;
                if let Some(found) = predicate(&messages) {
                    return found;
                }
                if Instant::now() >= deadline {
                    let seen: Vec<String> = messages
                        .iter()
                        .map(|m| match (m.get("method").and_then(Value::as_str), publish_uri(m)) {
                            (Some(method), Some(uri)) => format!("{method} {uri} {:?}", publish_messages(m)),
                            (Some(method), None) => method.to_string(),
                            (None, _) => "<response>".to_string(),
                        })
                        .collect();
                    panic!("timed out waiting for {what}; server sent: {seen:#?}");
                }
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    /// Block until the background index worker reports the workspace indexed.
    ///
    /// Panics rather than returning on timeout: every assertion after it is
    /// meaningless against a half-built index, so proceeding would turn a
    /// stalled worker into a confident wrong answer.
    async fn wait_for_index_ready(&self) {
        let deadline = Instant::now() + WAIT_TIMEOUT;
        while !matches!(*self.server.index_state.read().await, IndexState::Ready) {
            assert!(Instant::now() < deadline, "workspace index never became ready");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    /// Initialize the server for `root`, answering with its `InitializeResult`.
    async fn initialize(&self, root: &Path, capabilities: Value) -> Value {
        let root_uri = Url::from_directory_path(root).unwrap();
        self.request(
            "initialize",
            json!({
                "processId": Value::Null,
                "rootUri": root_uri,
                "capabilities": capabilities,
                "workspaceFolders": [{"uri": root_uri, "name": "test"}],
            }),
        )
        .await
    }

    async fn did_open(&self, path: &Path, text: &str) {
        self.notify(
            "textDocument/didOpen",
            json!({"textDocument": {
                "uri": Url::from_file_path(path).unwrap(),
                "languageId": "markdown",
                "version": 1,
                "text": text,
            }}),
        )
        .await;
    }

    async fn did_change(&self, path: &Path, version: i64, text: &str) {
        self.notify(
            "textDocument/didChange",
            json!({
                "textDocument": {"uri": Url::from_file_path(path).unwrap(), "version": version},
                "contentChanges": [{"text": text}],
            }),
        )
        .await;
    }

    /// Wait until the server has published diagnostics for `path` at least
    /// `count` times, and answer with every publish's messages in order.
    async fn wait_for_publishes(&self, path: &Path, count: usize) -> Vec<Vec<String>> {
        let uri = Url::from_file_path(path).unwrap().to_string();
        let what = format!("{count} publishDiagnostics for {}", path.display());
        self.wait_for(&what, |messages| {
            let publishes: Vec<Vec<String>> = messages
                .iter()
                .filter(|m| m.get("method").and_then(Value::as_str) == Some("textDocument/publishDiagnostics"))
                .filter(|m| publish_uri(m).as_deref() == Some(uri.as_str()))
                .map(publish_messages)
                .collect();
            (publishes.len() >= count).then_some(publishes)
        })
        .await
    }

    async fn did_save(&self, path: &Path) {
        self.notify(
            "textDocument/didSave",
            json!({"textDocument": {"uri": Url::from_file_path(path).unwrap()}}),
        )
        .await;
    }

    async fn did_close(&self, path: &Path) {
        self.notify(
            "textDocument/didClose",
            json!({"textDocument": {"uri": Url::from_file_path(path).unwrap()}}),
        )
        .await;
    }

    /// Block until the server holds `text` as the open content of a document,
    /// so a request sent next is answered against that text rather than racing
    /// the notification that carries it.
    async fn wait_for_stored_text(&self, text: &str) {
        let deadline = Instant::now() + WAIT_TIMEOUT;
        loop {
            {
                let documents = self.server.documents.read().await;
                if documents
                    .values()
                    .any(|entry| !entry.from_disk && entry.content == text)
                {
                    return;
                }
            }
            assert!(Instant::now() < deadline, "the server never stored the new text");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    /// Ask for `path`'s diagnostics the way a pull client does and answer with
    /// their rule codes, sorted.
    async fn pull_codes(&self, path: &Path) -> Vec<String> {
        let response = self
            .request(
                "textDocument/diagnostic",
                json!({"textDocument": {"uri": Url::from_file_path(path).unwrap()}}),
            )
            .await;
        let mut codes: Vec<String> = response
            .pointer("/result/items")
            .and_then(Value::as_array)
            .unwrap_or_else(|| panic!("a full diagnostic report was expected, got {response}"))
            .iter()
            .filter_map(|d| d.get("code").and_then(Value::as_str).map(str::to_string))
            .collect();
        codes.sort();
        codes
    }

    /// Every publish for `path` so far, as the rule codes each carried, sorted.
    async fn publishes_for(&self, path: &Path) -> Vec<Vec<String>> {
        let uri = Url::from_file_path(path).unwrap().to_string();
        let messages = self.received.lock().await;
        messages
            .iter()
            .filter(|m| m.get("method").and_then(Value::as_str) == Some("textDocument/publishDiagnostics"))
            .filter(|m| publish_uri(m).as_deref() == Some(uri.as_str()))
            .map(|m| {
                let mut codes: Vec<String> = m
                    .pointer("/params/diagnostics")
                    .and_then(Value::as_array)
                    .map_or_default(|items| {
                        items
                            .iter()
                            .filter_map(|d| d.get("code").and_then(Value::as_str).map(str::to_string))
                            .collect()
                    });
                codes.sort();
                codes
            })
            .collect()
    }

    async fn wait_for_refresh_request(&self) {
        self.wait_for("a workspace/diagnostic/refresh request", |messages| {
            messages
                .iter()
                .find(|m| m.get("method").and_then(Value::as_str) == Some("workspace/diagnostic/refresh"))
                .cloned()
        })
        .await;
    }

    /// Wait until a publish for `path` carries a diagnostic matching `needle`.
    async fn wait_for_diagnostic(&self, path: &Path, needle: &str) -> Vec<String> {
        let uri = Url::from_file_path(path).unwrap().to_string();
        let what = format!("a diagnostic matching {needle:?} for {}", path.display());
        self.wait_for(&what, |messages| {
            messages
                .iter()
                .filter(|m| m.get("method").and_then(Value::as_str) == Some("textDocument/publishDiagnostics"))
                .filter(|m| publish_uri(m).as_deref() == Some(uri.as_str()))
                .map(publish_messages)
                .find(|diagnostics| diagnostics.iter().any(|d| d.contains(needle)))
        })
        .await
    }
}

fn publish_uri(message: &Value) -> Option<String> {
    message
        .pointer("/params/uri")
        .and_then(Value::as_str)
        .map(str::to_string)
}

fn publish_messages(message: &Value) -> Vec<String> {
    message
        .pointer("/params/diagnostics")
        .and_then(Value::as_array)
        .map_or_default(|items| {
            items
                .iter()
                .filter_map(|d| d.get("message").and_then(Value::as_str))
                .map(str::to_string)
                .collect()
        })
}

async fn read_loop(
    mut reader: BufReader<ReadHalf<DuplexStream>>,
    writer: Arc<Mutex<WriteHalf<DuplexStream>>>,
    received: Arc<Mutex<Vec<Value>>>,
) {
    while let Some(message) = read_frame(&mut reader).await {
        // A server-to-client request blocks its sender until it is answered, and
        // the index worker's progress reporting is one of them: a client that
        // never answers stalls the very thing these tests measure.
        if let (Some(id), Some(method)) = (
            message.get("id").cloned(),
            message.get("method").and_then(Value::as_str),
        ) {
            let result = if method == "workspace/configuration" {
                let items = message.pointer("/params/items").and_then(Value::as_array);
                Value::Array(vec![Value::Null; items.map_or(1, Vec::len)])
            } else {
                Value::Null
            };
            write_frame(&writer, &json!({"jsonrpc": "2.0", "id": id, "result": result})).await;
        }
        received.lock().await.push(message);
    }
}

async fn read_frame(reader: &mut BufReader<ReadHalf<DuplexStream>>) -> Option<Value> {
    let mut length = 0usize;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).await.ok()? == 0 {
            return None;
        }
        let line = line.trim_end();
        if line.is_empty() {
            break;
        }
        if let Some(value) = line.strip_prefix("Content-Length:") {
            length = value.trim().parse().ok()?;
        }
    }
    let mut body = vec![0u8; length];
    reader.read_exact(&mut body).await.ok()?;
    serde_json::from_slice(&body).ok()
}

async fn write_frame(writer: &Arc<Mutex<WriteHalf<DuplexStream>>>, message: &Value) {
    let body = serde_json::to_vec(message).expect("a test message always serializes");
    let mut writer = writer.lock().await;
    writer
        .write_all(format!("Content-Length: {}\r\n\r\n", body.len()).as_bytes())
        .await
        .expect("the server end of the pipe is still open");
    writer.write_all(&body).await.expect("the server end is still open");
    writer.flush().await.expect("the server end is still open");
}

/// A client that takes diagnostics as they are published.
fn push_capabilities() -> Value {
    json!({"textDocument": {"publishDiagnostics": {}}})
}

/// A client that asks for diagnostics instead, as VS Code does.
fn pull_capabilities() -> Value {
    json!({
        "textDocument": {"publishDiagnostics": {}, "diagnostic": {"dynamicRegistration": false}},
        "workspace": {"diagnostic": {"refreshSupport": true}},
    })
}

/// Write a workspace and answer with its resolved root.
///
/// Resolved the way the server resolves it, because a document URI is matched
/// against index keys built from this root. On macOS the temp directory is
/// reached through a symlink, so the unresolved spelling names paths the index
/// never holds.
fn write_workspace(temp: &tempfile::TempDir, files: &[(&str, &str)]) -> PathBuf {
    for (name, content) in files {
        std::fs::write(temp.path().join(name), content).unwrap();
    }
    crate::lsp::resolve_workspace_root(temp.path())
}

const ENABLE_MD051: &str = "[global]\nenable = [\"MD051\"]\n";

/// Issue #792: a document opened while the workspace index is still building is
/// linted without any cross-file check, and nothing recomputes it once the
/// index is ready. The reporter saw a link diagnostic appear only after making
/// an unrelated edit.
///
/// The index is definitively still building here: the rescan is triggered by
/// `initialized`, which this test sends after the document is open and its
/// first diagnostics have arrived.
#[tokio::test]
async fn test_open_document_is_relinted_when_the_index_becomes_ready() {
    let temp = tempfile::tempdir().unwrap();
    let root = write_workspace(
        &temp,
        &[
            (".rumdl.toml", ENABLE_MD051),
            ("a.md", "# Heading\n"),
            ("b.md", "# B\n\nSee [target](./a.md#missing).\n"),
        ],
    );
    let b = root.join("b.md");

    let client = LspTestClient::start(&root.join(".rumdl.toml"));
    client.initialize(&root, push_capabilities()).await;
    client.did_open(&b, "# B\n\nSee [target](./a.md#missing).\n").await;

    let first = client.wait_for_publishes(&b, 1).await;
    assert!(
        !first[0].iter().any(|d| d.contains("Link fragment")),
        "control: with the index still building the cross-file answer is not available yet, \
         so a later one proves the index becoming ready produced it, got {first:?}"
    );

    client.notify("initialized", json!({})).await;

    let diagnostics = client.wait_for_diagnostic(&b, "Link fragment").await;
    assert!(
        diagnostics.iter().any(|d| d.contains("missing") && d.contains("a.md")),
        "unexpected diagnostics: {diagnostics:?}"
    );
}

/// A link's diagnostic answers a question about another file, so it goes stale
/// when that file changes. Editing the heading a link points at must update the
/// diagnostics of every open document linking to it, with no edit of their own.
#[tokio::test]
async fn test_dependent_document_is_relinted_when_its_target_changes() {
    let temp = tempfile::tempdir().unwrap();
    let root = write_workspace(
        &temp,
        &[
            (".rumdl.toml", ENABLE_MD051),
            ("a.md", "# Heading\n"),
            ("b.md", "# B\n\nSee [target](./a.md#heading).\n"),
        ],
    );
    let (a, b) = (root.join("a.md"), root.join("b.md"));

    let client = LspTestClient::start(&root.join(".rumdl.toml"));
    client.initialize(&root, push_capabilities()).await;
    client.notify("initialized", json!({})).await;
    client.wait_for_index_ready().await;

    client.did_open(&b, "# B\n\nSee [target](./a.md#heading).\n").await;
    let first = client.wait_for_publishes(&b, 1).await;
    assert!(
        !first[0].iter().any(|d| d.contains("Link fragment")),
        "control: the link resolves before the rename, got {first:?}"
    );

    client.did_open(&a, "# Heading\n").await;
    client.did_change(&a, 2, "# Renamed\n").await;

    let diagnostics = client.wait_for_diagnostic(&b, "Link fragment").await;
    assert!(
        diagnostics.iter().any(|d| d.contains("heading") && d.contains("a.md")),
        "unexpected diagnostics: {diagnostics:?}"
    );
}

/// Neither the partial nor its link changes during the edits below.
#[tokio::test]
async fn quarto_partial_is_relinted_when_a_sibling_or_the_main_document_changes() {
    let temp = tempfile::tempdir().unwrap();
    let slides = "{{< include _a.qmd >}}\n\n{{< include _b.qmd >}}\n";
    let link = "[Results](#results)\n";
    let root = write_workspace(
        &temp,
        &[
            (".rumdl.toml", ENABLE_MD051),
            ("slides.qmd", slides),
            ("_a.qmd", "# Results\n"),
            ("_b.qmd", link),
        ],
    );
    let (main, a, b) = (root.join("slides.qmd"), root.join("_a.qmd"), root.join("_b.qmd"));
    let client = LspTestClient::start(&root.join(".rumdl.toml"));
    client.initialize(&root, push_capabilities()).await;
    client.notify("initialized", json!({})).await;
    client.wait_for_index_ready().await;
    client.did_open(&b, link).await;
    assert!(client.wait_for_publishes(&b, 1).await[0].is_empty());

    client.did_open(&a, "# Results\n").await;
    client.did_change(&a, 2, "# Renamed\n").await;
    client.wait_for_diagnostic(&b, "#results").await;
    let count = client.publishes_for(&b).await.len();
    client.did_change(&a, 3, "# Results\n").await;
    assert!(client.wait_for_publishes(&b, count + 1).await[count].is_empty());

    client.did_open(&main, slides).await;
    client.did_change(&main, 2, "{{< include _a.qmd >}}\n").await;
    assert!(
        client.wait_for_publishes(&b, count + 2).await[count + 1]
            .iter()
            .any(|d| d.contains("#results"))
    );
    client.did_change(&main, 3, slides).await;
    assert!(client.wait_for_publishes(&b, count + 3).await[count + 2].is_empty());
}

#[tokio::test]
async fn quarto_duplicate_ids_change_when_a_sibling_heading_is_renamed() {
    let temp = tempfile::tempdir().unwrap();
    let link = "# Results\n\n[Second](#results-1)\n";
    let root = write_workspace(
        &temp,
        &[
            (".rumdl.toml", ENABLE_MD051),
            ("slides.qmd", "{{< include _a.qmd >}}\n\n{{< include _b.qmd >}}\n"),
            ("_a.qmd", "# Results\n"),
            ("_b.qmd", link),
        ],
    );
    let (a, b) = (root.join("_a.qmd"), root.join("_b.qmd"));
    let client = LspTestClient::start(&root.join(".rumdl.toml"));
    client.initialize(&root, push_capabilities()).await;
    client.notify("initialized", json!({})).await;
    client.wait_for_index_ready().await;
    client.did_open(&b, link).await;
    assert!(client.wait_for_publishes(&b, 1).await[0].is_empty());

    client.did_open(&a, "# Results\n").await;
    client.did_change(&a, 2, "# Different\n").await;
    client.wait_for_diagnostic(&b, "#results-1").await;
    let count = client.publishes_for(&b).await.len();
    client.did_change(&a, 3, "# Results\n").await;
    assert!(client.wait_for_publishes(&b, count + 1).await[count].is_empty());
}

#[tokio::test]
async fn quarto_nested_partial_is_relinted_when_its_parent_changes_directory_context() {
    let temp = tempfile::tempdir().unwrap();
    std::fs::create_dir(temp.path().join("sub")).unwrap();
    let link = "[Parent](#parent)\n";
    let root = write_workspace(
        &temp,
        &[
            (".rumdl.toml", ENABLE_MD051),
            ("sub/parent.qmd", "# Parent\n\n{{< include leaf.qmd >}}\n"),
            ("sub/leaf.qmd", link),
            ("leaf.qmd", "# Other\n"),
        ],
    );
    let leaf = root.join("sub/leaf.qmd");
    let main = root.join("main.qmd");
    let client = LspTestClient::start(&root.join(".rumdl.toml"));
    client.initialize(&root, push_capabilities()).await;
    client.notify("initialized", json!({})).await;
    client.wait_for_index_ready().await;
    client.did_open(&leaf, link).await;
    assert!(client.wait_for_publishes(&leaf, 1).await[0].is_empty());

    // The new main moves the nested include to the other leaf.qmd.
    let watched = |kind: i32| json!({"changes": [{"uri": Url::from_file_path(&main).unwrap(), "type": kind}]});
    std::fs::write(&main, "{{< include sub/parent.qmd >}}\n").unwrap();
    client.notify("workspace/didChangeWatchedFiles", watched(1)).await;
    client.wait_for_diagnostic(&leaf, "#parent").await;
    let count = client.publishes_for(&leaf).await.len();
    std::fs::remove_file(&main).unwrap();
    client.notify("workspace/didChangeWatchedFiles", watched(3)).await;
    assert!(client.wait_for_publishes(&leaf, count + 1).await[count].is_empty());
}

#[tokio::test]
async fn quarto_project_root_changes_refresh_pull_diagnostics_and_code_actions() {
    let temp = tempfile::tempdir().unwrap();
    let text = "[Slides](#slides)\n";
    let root = write_workspace(
        &temp,
        &[
            (".rumdl.toml", ENABLE_MD051),
            ("slides.qmd", "# Slides\n\n{{< include /_part.qmd >}}\n"),
            ("_part.qmd", text),
        ],
    );
    let part = root.join("_part.qmd");
    let client = LspTestClient::start(&root.join(".rumdl.toml"));
    client.initialize(&root, pull_capabilities()).await;
    client.notify("initialized", json!({})).await;
    client.wait_for_index_ready().await;
    client.did_open(&part, text).await;
    client.wait_for_stored_text(text).await;
    assert_eq!(client.pull_codes(&part).await, ["MD051"]);

    let marker = root.join("_quarto.yml");
    std::fs::write(&marker, "project:\n  type: default\n").unwrap();
    client
        .notify(
            "workspace/didChangeWatchedFiles",
            json!({
                "changes": [
                    {"uri": Url::from_file_path(&marker).unwrap(), "type": 1},
                    {"uri": Url::from_file_path(root.join(".rumdl.toml")).unwrap(), "type": 2}
                ]
            }),
        )
        .await;
    client.wait_for_refresh_request().await;
    assert!(client.pull_codes(&part).await.is_empty());

    // The current buffer, not the old position in the workspace, drives both.
    let moved = "New line\n\n[Slides](#slides)\n";
    client.did_change(&part, 2, moved).await;
    client.wait_for_stored_text(moved).await;
    assert!(client.pull_codes(&part).await.is_empty());
    let response = client
        .request(
            "textDocument/codeAction",
            json!({
                "textDocument": {"uri": Url::from_file_path(&part).unwrap()},
                "range": {"start": {"line": 2, "character": 0}, "end": {"line": 2, "character": 1}},
                "context": {"diagnostics": [], "only": ["quickfix"]}
            }),
        )
        .await;
    assert_eq!(response["result"], json!([]), "{response}");
}

/// MD102 reads the link target from disk, so its warning goes stale when the
/// target appears or disappears. The watched-file events for the target must
/// re-lint the open document that links to it.
#[tokio::test]
async fn test_a_boundary_warning_follows_its_target_appearing_and_disappearing() {
    let temp = tempfile::tempdir().unwrap();
    let root = crate::lsp::resolve_workspace_root(temp.path());
    for dir in [".git", "docs", "specs"] {
        std::fs::create_dir_all(root.join(dir)).unwrap();
    }
    let text = "# A\n\nSee [spec](../specs/s.md).\n";
    std::fs::write(
        root.join(".rumdl.toml"),
        "[global]\nenable = [\"MD102\"]\n\n[[MD102.boundaries]]\nsource = [\"docs/**\"]\ndeny = [\"specs/**\"]\n",
    )
    .unwrap();
    std::fs::write(root.join("docs/a.md"), text).unwrap();
    let (a, target) = (root.join("docs/a.md"), root.join("specs/s.md"));
    let crossing = "Link to 'specs/s.md' crosses boundary 'specs/**'";
    let watched = |kind: i32| json!({"changes": [{"uri": Url::from_file_path(&target).unwrap(), "type": kind}]});

    let client = LspTestClient::start(&root.join(".rumdl.toml"));
    client.initialize(&root, push_capabilities()).await;
    client.notify("initialized", json!({})).await;
    client.wait_for_index_ready().await;

    client.did_open(&a, text).await;
    let first = client.wait_for_publishes(&a, 1).await;
    assert!(
        !first[0].iter().any(|d| d.contains(crossing)),
        "control: a missing target is skipped, got {first:?}"
    );

    std::fs::write(&target, "# Spec\n").unwrap();
    client.notify("workspace/didChangeWatchedFiles", watched(1)).await;
    let appeared = client.wait_for_diagnostic(&a, crossing).await;
    assert_eq!(appeared, [crossing], "unexpected diagnostics: {appeared:?}");

    let seen = client.wait_for_publishes(&a, 1).await.len();
    std::fs::remove_file(&target).unwrap();
    client.notify("workspace/didChangeWatchedFiles", watched(3)).await;
    let after = client.wait_for_publishes(&a, seen + 1).await;
    let latest = after.last().unwrap();
    assert!(latest.is_empty(), "the warning must go with its target, got {latest:?}");
}

/// A document's own cross-file diagnostics are computed from the index entry it
/// had before the keystroke, so typing a link produced an answer about the text
/// as it was one edit ago. This is the most direct form of the reported
/// symptom: the diagnostic appears only on the next edit.
#[tokio::test]
async fn test_document_is_relinted_for_a_link_it_just_gained() {
    let temp = tempfile::tempdir().unwrap();
    let root = write_workspace(
        &temp,
        &[
            (".rumdl.toml", ENABLE_MD051),
            ("a.md", "# Heading\n"),
            ("b.md", "# B\n\nNothing here yet.\n"),
        ],
    );
    let b = root.join("b.md");

    let client = LspTestClient::start(&root.join(".rumdl.toml"));
    client.initialize(&root, push_capabilities()).await;
    client.notify("initialized", json!({})).await;
    client.wait_for_index_ready().await;

    client.did_open(&b, "# B\n\nNothing here yet.\n").await;
    let first = client.wait_for_publishes(&b, 1).await;
    assert!(
        !first[0].iter().any(|d| d.contains("Link fragment")),
        "control: the document holds no link before the edit, got {first:?}"
    );

    client.did_change(&b, 2, "# B\n\nSee [target](./a.md#missing).\n").await;

    let diagnostics = client.wait_for_diagnostic(&b, "Link fragment").await;
    assert!(
        diagnostics.iter().any(|d| d.contains("missing") && d.contains("a.md")),
        "unexpected diagnostics: {diagnostics:?}"
    );
}

/// A pull client is never sent diagnostics, so republishing says nothing to it.
/// The spec's mechanism for "the answers you hold may have changed" is a
/// `workspace/diagnostic/refresh` request, which is the only way an editor like
/// VS Code learns to ask again after the index finishes building.
#[tokio::test]
async fn test_pull_client_is_asked_to_refresh_when_the_index_becomes_ready() {
    let temp = tempfile::tempdir().unwrap();
    let root = write_workspace(
        &temp,
        &[
            (".rumdl.toml", ENABLE_MD051),
            ("a.md", "# Heading\n"),
            ("b.md", "# B\n\nSee [target](./a.md#missing).\n"),
        ],
    );
    let b = root.join("b.md");

    let client = LspTestClient::start(&root.join(".rumdl.toml"));
    client.initialize(&root, pull_capabilities()).await;
    client.did_open(&b, "# B\n\nSee [target](./a.md#missing).\n").await;

    // The open must be stored before `initialized` triggers the rescan, or the
    // rescan could finish with no open document to ask a refresh for. A pull
    // request answered against the stored text proves it is there.
    client
        .wait_for_stored_text("# B\n\nSee [target](./a.md#missing).\n")
        .await;
    client.pull_codes(&b).await;
    client.notify("initialized", json!({})).await;

    client.wait_for_refresh_request().await;
}

/// A document with a trailing-space line and no top-level heading, which trips
/// exactly MD009 and MD041 under the default rules.
const WARNING_TEXT: &str = "no heading   \n";
const WARNING_CODES: [&str; 2] = ["MD009", "MD041"];

/// How long to watch for a publish that must not come. Handlers run
/// concurrently, so no response orders itself after an earlier notification's
/// publish; the stored-text wait and this window are what bound the check. A
/// failure of the window can only hide a publish, never invent one.
const QUIET_WINDOW: Duration = Duration::from_millis(300);

async fn open_edit_save(client: &LspTestClient, path: &Path) {
    client.did_open(path, "# Fine\n").await;
    client.wait_for_stored_text("# Fine\n").await;
    client.did_change(path, 2, WARNING_TEXT).await;
    client.wait_for_stored_text(WARNING_TEXT).await;
    client.did_save(path).await;
}

/// A push client is told its diagnostics: the control that shows the harness
/// sees a publish when one is sent, which the pull test's silence relies on.
#[tokio::test]
async fn test_push_client_is_published_diagnostics_on_open_change_and_save() {
    let temp = tempfile::tempdir().unwrap();
    let root = write_workspace(&temp, &[(".rumdl.toml", ""), ("t.md", "# Fine\n")]);
    let t = root.join("t.md");

    let client = LspTestClient::start(&root.join(".rumdl.toml"));
    client.initialize(&root, push_capabilities()).await;
    open_edit_save(&client, &t).await;

    // open (clean), change (warnings), save (warnings)
    client.wait_for_publishes(&t, 3).await;
    let expected: Vec<String> = WARNING_CODES.iter().map(ToString::to_string).collect();
    assert_eq!(
        client.publishes_for(&t).await,
        vec![Vec::<String>::new(), expected.clone(), expected]
    );
}

/// A pull client must never be sent publishDiagnostics for an open
/// document. Clients that keep pushed and pulled results together (ALE) treat
/// an empty push as "no diagnostics" and nothing makes them pull again.
#[tokio::test]
async fn test_pull_client_is_not_published_diagnostics_on_open_change_and_save() {
    let temp = tempfile::tempdir().unwrap();
    let root = write_workspace(&temp, &[(".rumdl.toml", ""), ("t.md", "# Fine\n")]);
    let t = root.join("t.md");

    let client = LspTestClient::start(&root.join(".rumdl.toml"));
    client.initialize(&root, pull_capabilities()).await;
    open_edit_save(&client, &t).await;

    assert_eq!(
        client.pull_codes(&t).await,
        WARNING_CODES,
        "the pull must answer the warnings"
    );
    tokio::time::sleep(QUIET_WINDOW).await;
    let publishes = client.publishes_for(&t).await;
    assert!(
        publishes.is_empty(),
        "a pull client is asked, never told; the server published {publishes:?}"
    );
}

/// Closing still clears whatever the client holds for the document.
#[tokio::test]
async fn test_pull_client_still_has_its_diagnostics_cleared_on_close() {
    let temp = tempfile::tempdir().unwrap();
    let root = write_workspace(&temp, &[(".rumdl.toml", ""), ("t.md", "# Fine\n")]);
    let t = root.join("t.md");

    let client = LspTestClient::start(&root.join(".rumdl.toml"));
    client.initialize(&root, pull_capabilities()).await;
    open_edit_save(&client, &t).await;
    tokio::time::sleep(QUIET_WINDOW).await;
    assert!(
        client.publishes_for(&t).await.is_empty(),
        "control: nothing before close"
    );

    client.did_close(&t).await;
    let publishes = client.wait_for_publishes(&t, 1).await;
    assert_eq!(publishes, vec![Vec::<String>::new()], "close publishes one empty set");
}

/// A configuration change reaches a pull client as a refresh request through
/// the workspace rescan, and publishes nothing.
#[tokio::test]
async fn test_pull_client_is_asked_to_refresh_after_a_configuration_change() {
    let temp = tempfile::tempdir().unwrap();
    let root = write_workspace(&temp, &[(".rumdl.toml", ""), ("t.md", WARNING_TEXT)]);
    let t = root.join("t.md");

    let client = LspTestClient::start(&root.join(".rumdl.toml"));
    client.initialize(&root, pull_capabilities()).await;
    client.notify("initialized", json!({})).await;
    client.wait_for_index_ready().await;
    client.did_open(&t, WARNING_TEXT).await;
    client.wait_for_stored_text(WARNING_TEXT).await;

    // The initial scan may already have asked once; count from here.
    tokio::time::sleep(QUIET_WINDOW).await;
    let before = refresh_count(&client).await;

    client
        .notify(
            "workspace/didChangeConfiguration",
            json!({"settings": {"disable": ["MD009"]}}),
        )
        .await;
    client
        .wait_for("a refresh request after the configuration change", |messages| {
            (count_refreshes(messages) > before).then_some(())
        })
        .await;
    tokio::time::sleep(QUIET_WINDOW).await;
    assert!(client.publishes_for(&t).await.is_empty(), "nothing may be published");
    assert_eq!(
        client.pull_codes(&t).await,
        ["MD041"],
        "the new setting applies to the next pull"
    );
}

/// The same for a config file that changes on disk.
#[tokio::test]
async fn test_pull_client_is_asked_to_refresh_after_a_watched_config_file_changes() {
    let temp = tempfile::tempdir().unwrap();
    let root = write_workspace(&temp, &[(".rumdl.toml", ""), ("t.md", WARNING_TEXT)]);
    let t = root.join("t.md");

    let client = LspTestClient::start(&root.join(".rumdl.toml"));
    client.initialize(&root, pull_capabilities()).await;
    client.notify("initialized", json!({})).await;
    client.wait_for_index_ready().await;
    client.did_open(&t, WARNING_TEXT).await;
    client.wait_for_stored_text(WARNING_TEXT).await;
    tokio::time::sleep(QUIET_WINDOW).await;
    let before = refresh_count(&client).await;

    std::fs::write(root.join(".rumdl.toml"), "[global]\ndisable = [\"MD009\"]\n").unwrap();
    client
        .notify(
            "workspace/didChangeWatchedFiles",
            json!({"changes": [{"uri": Url::from_file_path(root.join(".rumdl.toml")).unwrap(), "type": 2}]}),
        )
        .await;
    client
        .wait_for("a refresh request after the config file changed", |messages| {
            (count_refreshes(messages) > before).then_some(())
        })
        .await;
    tokio::time::sleep(QUIET_WINDOW).await;
    assert!(client.publishes_for(&t).await.is_empty(), "nothing may be published");
    assert_eq!(
        client.pull_codes(&t).await,
        ["MD041"],
        "the new config applies to the next pull"
    );
}

fn count_refreshes(messages: &[Value]) -> usize {
    messages
        .iter()
        .filter(|m| m.get("method").and_then(Value::as_str) == Some("workspace/diagnostic/refresh"))
        .count()
}

async fn refresh_count(client: &LspTestClient) -> usize {
    count_refreshes(&client.received.lock().await)
}

/// Diagnostics belong to documents the editor has open. Files read from disk to
/// answer a request are cached beside the open ones, so a refresh that does not
/// tell the two apart puts diagnostics on screen for a file the user never
/// opened, and nothing clears them: there is no `didClose` for a document that
/// was never opened.
///
/// Hovering a link is the way an editor reaches this without the user doing
/// anything unusual, since the preview reads the link's target.
#[tokio::test]
async fn test_a_configuration_change_does_not_publish_for_a_file_read_from_disk() {
    let temp = tempfile::tempdir().unwrap();
    let root = write_workspace(
        &temp,
        &[
            (".rumdl.toml", ENABLE_MD051),
            ("a.md", "# A\n\nSee [target](./b.md#missing).\n"),
            ("b.md", "# B\n\nSee [other](./a.md#nope).\n"),
        ],
    );
    let (a, b) = (root.join("a.md"), root.join("b.md"));

    let client = LspTestClient::start(&root.join(".rumdl.toml"));
    client.initialize(&root, push_capabilities()).await;
    client.notify("initialized", json!({})).await;
    client.wait_for_index_ready().await;

    client.did_open(&a, "# A\n\nSee [target](./b.md#missing).\n").await;
    client.wait_for_publishes(&a, 1).await;

    // Hovering the link previews b.md, which reads and caches it. The cursor
    // sits inside the destination, which is where a link hover is answered.
    let hover = client
        .request(
            "textDocument/hover",
            json!({
                "textDocument": {"uri": Url::from_file_path(&a).unwrap()},
                "position": {"line": 2, "character": 16},
            }),
        )
        .await;
    assert!(
        hover.get("result").is_some_and(|result| !result.is_null()),
        "control: the hover must produce a preview, or b.md was never cached and \
         this test cannot observe the defect, got {hover}"
    );

    client
        .notify("workspace/didChangeConfiguration", json!({"settings": {}}))
        .await;

    // The refresh reaching a.md is the control: it proves the configuration
    // change did republish, so b.md's silence is the filter and not a no-op.
    client.wait_for_publishes(&a, 2).await;
    tokio::time::sleep(Duration::from_millis(500)).await;

    let published_for_b = {
        let messages = client.received.lock().await;
        let uri = Url::from_file_path(&b).unwrap().to_string();
        messages
            .iter()
            .filter(|m| m.get("method").and_then(Value::as_str) == Some("textDocument/publishDiagnostics"))
            .filter(|m| publish_uri(m).as_deref() == Some(uri.as_str()))
            .map(publish_messages)
            .collect::<Vec<_>>()
    };
    assert!(
        published_for_b.is_empty(),
        "b.md was never opened, so nothing may publish diagnostics for it, got {published_for_b:?}"
    );
}

/// The server's background tasks must not outlive the connection they serve.
///
/// Both of them hold what the other waits on: the index worker holds the
/// re-lint sender, and the re-lint task holds a server carrying the index
/// worker's sender. If either holds its side strongly the pair keeps itself,
/// and the whole server state, alive for the life of the process after the
/// editor is gone. A client that closes its connection without sending
/// `shutdown` is the case that reaches it.
#[tokio::test(flavor = "multi_thread")]
async fn test_dropping_the_server_stops_its_background_tasks() {
    let metrics = tokio::runtime::Handle::current().metrics();
    let before = metrics.num_alive_tasks();

    {
        let (service, _socket) = LspService::new(|client| RumdlLanguageServer::new(client, None));
        // Dropped without a `shutdown` request, as a disconnecting client does.
        drop(service);
    }

    // The worker notices on its next poll, so this is a wait rather than an
    // immediate assertion.
    let deadline = Instant::now() + WAIT_TIMEOUT;
    while metrics.num_alive_tasks() > before && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    assert_eq!(
        metrics.num_alive_tasks(),
        before,
        "background tasks outlived the server they belong to"
    );
}

/// A deletion is handled immediately and a change is debounced, so an edit made
/// shortly before a file is deleted is still queued when the deletion arrives.
/// Flushing it afterwards puts the file back in the index, and the cross-file
/// rules then keep answering questions about a file that is no longer there.
///
/// Renaming reaches this on every keystroke-then-rename: the editor reports a
/// rename as a deletion of the old path.
#[tokio::test]
async fn test_a_deleted_file_is_not_resurrected_by_a_pending_edit() {
    let temp = tempfile::tempdir().unwrap();
    let root = write_workspace(
        &temp,
        &[
            (".rumdl.toml", ENABLE_MD051),
            (
                "a.md",
                "# A\n\nSee [gone](./b.md#missing) and [kept](./c.md#missing).\n",
            ),
            ("b.md", "# B\n"),
            ("c.md", "# C\n"),
        ],
    );
    let (a, b) = (root.join("a.md"), root.join("b.md"));
    let a_text = "# A\n\nSee [gone](./b.md#missing) and [kept](./c.md#missing).\n";

    let client = LspTestClient::start(&root.join(".rumdl.toml"));
    client.initialize(&root, push_capabilities()).await;
    client.notify("initialized", json!({})).await;
    client.wait_for_index_ready().await;

    client.did_open(&a, a_text).await;
    let before = client.wait_for_publishes(&a, 1).await;
    assert!(
        before[0].iter().any(|d| d.contains("./b.md")),
        "control: b.md is indexed and lacks the anchor, so its fragment is reported \
         before the deletion, got {before:?}"
    );

    // The edit queues a debounced update for b.md; the deletion arrives while
    // that update is still waiting.
    client.did_open(&b, "# B\n").await;
    client.did_change(&b, 2, "# B\n\nEdited.\n").await;
    std::fs::remove_file(&b).unwrap();
    client
        .notify(
            "workspace/didChangeWatchedFiles",
            json!({"changes": [{"uri": Url::from_file_path(&b).unwrap(), "type": 3}]}),
        )
        .await;

    // Long enough for the pending edit to have been flushed if it survived the
    // deletion, which is the whole failure mode.
    tokio::time::sleep(Duration::from_millis(600)).await;
    let resurrected = {
        let index = client.server.workspace_index.read().await;
        index.get_file(&b).is_some()
    };
    assert!(!resurrected, "a deleted file must not be back in the workspace index");

    // What the editor shows: an edit of a.md re-lints it, and the link into the
    // deleted file no longer has an index entry to be judged against. Count the
    // publishes first, so this reads the lint that ran after the deletion rather
    // than the one from did_open.
    let seen = client.wait_for_publishes(&a, 1).await.len();
    let a_edited = "# A\n\nSee [gone](./b.md#missing) and [kept](./c.md#missing). Edited.\n";
    client.did_change(&a, 2, a_edited).await;
    let after = client.wait_for_publishes(&a, seen + 1).await;
    let latest = after.last().unwrap();
    assert!(
        latest.iter().any(|d| d.contains("./c.md")),
        "control: the surviving file is still judged, so a lint that simply went \
         quiet cannot pass for a fixed one, got {latest:?}"
    );
    assert!(
        !latest.iter().any(|d| d.contains("./b.md")),
        "the deleted file must stop answering fragment questions, got {latest:?}"
    );
}

/// A file an editor has open is not the filesystem's to take out of the index:
/// `did_open`/`did_change` index it whatever discovery says (`server.rs`), so a
/// watch event naming it is answered from the buffer rather than becoming an
/// eviction. Both ways an editor speaks for a document have to survive, so one
/// file here is opened and edited and the other only opened.
///
/// Their updates are still waiting out the debounce window when the event
/// arrives, and an eviction discards those along with the entry.
#[tokio::test]
async fn test_a_watcher_event_for_an_open_file_keeps_the_edit_that_was_still_waiting() {
    let temp = tempfile::tempdir().unwrap();
    let root = write_workspace(
        &temp,
        &[
            (
                ".rumdl.toml",
                "[global]\nenable = [\"MD051\"]\nexclude = [\"skipped.md\", \"opened.md\"]\n",
            ),
            ("skipped.md", "# Skipped\n"),
            ("opened.md", "# Opened\n"),
        ],
    );
    let skipped = root.join("skipped.md");
    let opened = root.join("opened.md");

    let client = LspTestClient::start(&root.join(".rumdl.toml"));
    client.initialize(&root, push_capabilities()).await;
    client.notify("initialized", json!({})).await;
    client.wait_for_index_ready().await;

    // Opening an excluded file indexes it even though discovery skips it.
    client.did_open(&skipped, "# Skipped\n").await;
    client.did_change(&skipped, 2, "# Skipped\n\nEdited.\n").await;
    client.did_open(&opened, "# Opened\n").await;

    // The watcher reports the saves while those updates are still debounced. The
    // files are excluded, so discovery is what would answer for them.
    client
        .notify(
            "workspace/didChangeWatchedFiles",
            json!({"changes": [
                {"uri": Url::from_file_path(&skipped).unwrap(), "type": 2},
                {"uri": Url::from_file_path(&opened).unwrap(), "type": 2},
            ]}),
        )
        .await;

    tokio::time::sleep(Duration::from_millis(500)).await;
    let (edited_indexed, opened_indexed) = {
        let index = client.server.workspace_index.read().await;
        (index.get_file(&skipped).is_some(), index.get_file(&opened).is_some())
    };
    assert!(
        edited_indexed,
        "an open file that discovery skips is still indexed through its own edits"
    );
    assert!(
        opened_indexed,
        "opening it is the editor speaking for it just as much as editing it is"
    );
}

/// The other half of that pair: an update the watcher read from disk is nobody
/// asking for the file, so an eviction has to throw it away.
///
/// Adding a pattern to `.gitignore` reloads no configuration and triggers no
/// rescan, so the eviction is the only thing that ever speaks for the file. A
/// disk read flushed after it puts a file the index no longer covers back in,
/// for good.
#[tokio::test]
async fn test_an_evicted_file_drops_the_disk_read_that_was_still_waiting() {
    let temp = tempfile::tempdir().unwrap();
    let root = write_workspace(
        &temp,
        &[
            (".rumdl.toml", ENABLE_MD051),
            ("generated.md", "# Generated\n"),
            ("decoy.md", "# Decoy\n"),
        ],
    );
    let generated = root.join("generated.md");
    let decoy = root.join("decoy.md");

    let client = LspTestClient::start(&root.join(".rumdl.toml"));
    client.initialize(&root, push_capabilities()).await;
    client.notify("initialized", json!({})).await;
    client.wait_for_index_ready().await;

    // A save no editor made: the watcher reads the file from disk while it is
    // still one discovery covers. The deletion riding along behind it is a
    // barrier, not part of the scenario: a change is debounced and a deletion is
    // not, so the decoy leaving the index proves the server got this far and
    // therefore that the read above is queued.
    std::fs::write(&generated, "# Generated\n\n## Added Anchor\n").unwrap();
    std::fs::remove_file(&decoy).unwrap();
    client
        .notify(
            "workspace/didChangeWatchedFiles",
            json!({"changes": [
                {"uri": Url::from_file_path(&generated).unwrap(), "type": 2},
                {"uri": Url::from_file_path(&decoy).unwrap(), "type": 3},
            ]}),
        )
        .await;

    // Both halves of what the eviction below has to contend with, proven rather
    // than assumed: the read is queued, and it is still waiting out its debounce
    // window. Without this the eviction could be removing an already-flushed
    // entry, or a file the server never read at all, and the assertion at the
    // end would pass having exercised nothing.
    let deadline = Instant::now() + WAIT_TIMEOUT;
    loop {
        let index = client.server.workspace_index.read().await;
        if index.get_file(&decoy).is_none() {
            assert_eq!(
                index.get_file(&generated).map(|file| file.headings.len()),
                Some(1),
                "the debounce window closed before the eviction, so this run proves nothing"
            );
            break;
        }
        drop(index);
        assert!(Instant::now() < deadline, "the watch notification was never processed");
        tokio::time::sleep(Duration::from_millis(1)).await;
    }

    // Now an ignore rule starts matching the file, and the next watch event
    // arrives as an eviction rather than an update.
    std::fs::write(root.join(".gitignore"), "generated.md\n").unwrap();
    client
        .notify(
            "workspace/didChangeWatchedFiles",
            json!({"changes": [{"uri": Url::from_file_path(&generated).unwrap(), "type": 2}]}),
        )
        .await;

    // Long enough for the waiting read to have been flushed if it survived.
    tokio::time::sleep(Duration::from_millis(500)).await;
    let resurrected = {
        let index = client.server.workspace_index.read().await;
        index.get_file(&generated).is_some()
    };
    assert!(
        !resurrected,
        "a file the index stopped covering must not be put back by a disk read that was already waiting"
    );
}

/// Anchors the index holds for `path`, for asserting what an edit reached.
async fn indexed_anchors(client: &LspTestClient, path: &Path) -> Vec<String> {
    let index = client.server.workspace_index.read().await;
    index.get_file(path).map_or_default(|file| {
        file.headings
            .iter()
            .map(|heading| heading.auto_anchor.clone())
            .collect()
    })
}

/// A rescan re-reads the workspace from disk, so an edit still waiting out its
/// debounce window has to outlive it: dropping the edit leaves the index holding
/// the saved copy of a file the editor has since changed.
#[tokio::test]
async fn test_a_rescan_keeps_the_edit_that_was_still_waiting() {
    let temp = tempfile::tempdir().unwrap();
    let root = write_workspace(&temp, &[(".rumdl.toml", ENABLE_MD051), ("a.md", "# A\n")]);
    let a = root.join("a.md");

    let client = LspTestClient::start(&root.join(".rumdl.toml"));
    client.initialize(&root, push_capabilities()).await;
    client.notify("initialized", json!({})).await;
    client.wait_for_index_ready().await;

    client.did_open(&a, "# A\n").await;
    client.did_change(&a, 2, "# A\n\n## Live Anchor\n").await;
    // The publish for that edit is the barrier: the handler queues the index
    // update before it lints, so the edit is with the worker by the time this
    // returns, and asserting the index has yet to see it proves it is still
    // waiting rather than already applied.
    client.wait_for_publishes(&a, 2).await;
    assert_eq!(
        indexed_anchors(&client, &a).await,
        vec!["a"],
        "the debounce window closed before the rescan, so this run proves nothing"
    );

    // A config change rebuilds the index from what is on disk, where the new
    // heading has never been written.
    std::fs::write(root.join(".rumdl.toml"), "[global]\nenable = [\"MD051\", \"MD047\"]\n").unwrap();
    client
        .notify(
            "workspace/didChangeWatchedFiles",
            json!({"changes": [{"uri": Url::from_file_path(root.join(".rumdl.toml")).unwrap(), "type": 2}]}),
        )
        .await;

    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(
        indexed_anchors(&client, &a).await,
        vec!["a", "live-anchor"],
        "the rescan must not cost the editor an edit that was already on its way to the index"
    );
}

/// The same requirement once the edit has landed: a rescan reads every file from
/// disk, so an open document with unsaved changes must be indexed from the
/// buffer the editor holds rather than the copy the filesystem still has.
#[tokio::test]
async fn test_a_rescan_indexes_an_open_buffer_rather_than_its_saved_copy() {
    let temp = tempfile::tempdir().unwrap();
    let root = write_workspace(&temp, &[(".rumdl.toml", ENABLE_MD051), ("a.md", "# A\n")]);
    let a = root.join("a.md");

    let client = LspTestClient::start(&root.join(".rumdl.toml"));
    client.initialize(&root, push_capabilities()).await;
    client.notify("initialized", json!({})).await;
    client.wait_for_index_ready().await;

    client.did_open(&a, "# A\n").await;
    client.did_change(&a, 2, "# A\n\n## Live Anchor\n").await;

    // Unlike the test above, this one waits for the edit to reach the index, so
    // what the rescan meets is a document whose buffer and saved copy differ.
    let deadline = Instant::now() + WAIT_TIMEOUT;
    while indexed_anchors(&client, &a).await != vec!["a", "live-anchor"] {
        assert!(Instant::now() < deadline, "the edit never reached the index");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }

    std::fs::write(root.join(".rumdl.toml"), "[global]\nenable = [\"MD051\", \"MD047\"]\n").unwrap();
    client
        .notify(
            "workspace/didChangeWatchedFiles",
            json!({"changes": [{"uri": Url::from_file_path(root.join(".rumdl.toml")).unwrap(), "type": 2}]}),
        )
        .await;

    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(
        indexed_anchors(&client, &a).await,
        vec!["a", "live-anchor"],
        "a rescan must not revert an open document to what was last saved"
    );
}

/// A watcher event is the filesystem speaking about a file the editor may be
/// holding unsaved changes to. The saved copy is what the user stopped looking
/// at, so it must not replace the buffer in the index.
#[tokio::test]
async fn test_a_watcher_event_does_not_replace_an_open_buffer_with_its_saved_copy() {
    let temp = tempfile::tempdir().unwrap();
    let root = write_workspace(&temp, &[(".rumdl.toml", ENABLE_MD051), ("a.md", "# A\n")]);
    let a = root.join("a.md");

    let client = LspTestClient::start(&root.join(".rumdl.toml"));
    client.initialize(&root, push_capabilities()).await;
    client.notify("initialized", json!({})).await;
    client.wait_for_index_ready().await;

    client.did_open(&a, "# A\n").await;
    client.did_change(&a, 2, "# A\n\n## Live Anchor\n").await;

    // Waiting for the edit to land is what makes the watcher event meet a
    // document whose buffer and saved copy differ.
    let deadline = Instant::now() + WAIT_TIMEOUT;
    while indexed_anchors(&client, &a).await != vec!["a", "live-anchor"] {
        assert!(Instant::now() < deadline, "the edit never reached the index");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }

    // Anything that touches the file reports here: a save, a branch switch, a
    // formatter. The heading was never written, so disk still holds `# A`.
    client
        .notify(
            "workspace/didChangeWatchedFiles",
            json!({"changes": [{"uri": Url::from_file_path(&a).unwrap(), "type": 2}]}),
        )
        .await;

    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(
        indexed_anchors(&client, &a).await,
        vec!["a", "live-anchor"],
        "a document the editor has open is answered for by its buffer, not by the filesystem"
    );
}

/// A watch event is the filesystem's wording of a path while the document store
/// is keyed by the editor's, and under a symlinked root those are two spellings
/// of one file. Compared literally the buffer goes unrecognized, and the saved
/// copy replaces it exactly as if the document were closed.
#[cfg(unix)]
#[tokio::test]
async fn test_a_watcher_event_finds_the_open_buffer_under_another_spelling() {
    let temp = tempfile::tempdir().unwrap();
    let base = crate::lsp::resolve_workspace_root(temp.path());
    let root = base.join("real");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join(".rumdl.toml"), ENABLE_MD051).unwrap();
    std::fs::write(root.join("a.md"), "# A\n").unwrap();
    let link = base.join("link");
    std::os::unix::fs::symlink(&root, &link).unwrap();
    let a = root.join("a.md");

    let client = LspTestClient::start(&root.join(".rumdl.toml"));
    client.initialize(&root, push_capabilities()).await;
    client.notify("initialized", json!({})).await;
    client.wait_for_index_ready().await;

    client.did_open(&a, "# A\n").await;
    client.did_change(&a, 2, "# A\n\n## Live Anchor\n").await;
    let deadline = Instant::now() + WAIT_TIMEOUT;
    while indexed_anchors(&client, &a).await != vec!["a", "live-anchor"] {
        assert!(Instant::now() < deadline, "the edit never reached the index");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }

    // The same file, named through the symlink the editor never used.
    client
        .notify(
            "workspace/didChangeWatchedFiles",
            json!({"changes": [{"uri": Url::from_file_path(link.join("a.md")).unwrap(), "type": 2}]}),
        )
        .await;

    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(
        indexed_anchors(&client, &a).await,
        vec!["a", "live-anchor"],
        "a spelling of the path the editor did not use still names a document it has open"
    );
}

/// Opening a file indexes it whether or not discovery would find it, so a rescan
/// of the workspace must not be the thing that takes it back out: the editor
/// still has it open, and nothing speaks for it again until the user types.
#[tokio::test]
async fn test_a_rescan_keeps_a_file_the_editor_opened_that_discovery_skips() {
    let temp = tempfile::tempdir().unwrap();
    let root = write_workspace(
        &temp,
        &[
            (
                ".rumdl.toml",
                "[global]\nenable = [\"MD051\"]\nexclude = [\"opened.md\"]\n",
            ),
            ("opened.md", "# Opened\n"),
            ("found.md", "# Found\n"),
        ],
    );
    let opened = root.join("opened.md");

    let client = LspTestClient::start(&root.join(".rumdl.toml"));
    client.initialize(&root, push_capabilities()).await;
    client.notify("initialized", json!({})).await;
    client.wait_for_index_ready().await;

    client.did_open(&opened, "# Opened\n").await;
    let deadline = Instant::now() + WAIT_TIMEOUT;
    while indexed_anchors(&client, &opened).await != vec!["opened"] {
        assert!(Instant::now() < deadline, "opening the file never indexed it");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }

    // The exclude is unchanged, so discovery still skips the file. Only the
    // rescan is new.
    std::fs::write(
        root.join(".rumdl.toml"),
        "[global]\nenable = [\"MD051\", \"MD047\"]\nexclude = [\"opened.md\"]\n",
    )
    .unwrap();
    client
        .notify(
            "workspace/didChangeWatchedFiles",
            json!({"changes": [{"uri": Url::from_file_path(root.join(".rumdl.toml")).unwrap(), "type": 2}]}),
        )
        .await;

    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(
        indexed_anchors(&client, &opened).await,
        vec!["opened"],
        "a rescan must not evict a document the editor still has open"
    );
}

/// Open `b.md`, wait for the index to hold it, delete it, let `replace` put
/// whatever comes next at that path, and rescan while the document is still
/// open. Answers whether the rescan put the path back in the index.
async fn rescan_after_deleting_an_open_file(replace: impl FnOnce(&Path)) -> bool {
    let temp = tempfile::tempdir().unwrap();
    let root = write_workspace(
        &temp,
        &[(".rumdl.toml", ENABLE_MD051), ("a.md", "# A\n"), ("b.md", "# B\n")],
    );
    let b = root.join("b.md");

    let client = LspTestClient::start(&root.join(".rumdl.toml"));
    client.initialize(&root, push_capabilities()).await;
    client.notify("initialized", json!({})).await;
    client.wait_for_index_ready().await;

    client.did_open(&b, "# B\n").await;
    let deadline = Instant::now() + WAIT_TIMEOUT;
    while indexed_anchors(&client, &b).await != vec!["b"] {
        assert!(Instant::now() < deadline, "control: opening the file never indexed it");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }

    std::fs::remove_file(&b).unwrap();
    client
        .notify(
            "workspace/didChangeWatchedFiles",
            json!({"changes": [{"uri": Url::from_file_path(&b).unwrap(), "type": 3}]}),
        )
        .await;
    let deadline = Instant::now() + WAIT_TIMEOUT;
    while client.server.workspace_index.read().await.get_file(&b).is_some() {
        assert!(Instant::now() < deadline, "the deletion never reached the index");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    replace(&b);

    // The document is still open, so the rescan sees a buffer for a path that no
    // longer names a file.
    std::fs::write(root.join(".rumdl.toml"), "[global]\nenable = [\"MD051\", \"MD047\"]\n").unwrap();
    client
        .notify(
            "workspace/didChangeWatchedFiles",
            json!({"changes": [{"uri": Url::from_file_path(root.join(".rumdl.toml")).unwrap(), "type": 2}]}),
        )
        .await;

    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(
        client
            .server
            .workspace_index
            .read()
            .await
            .get_file(&root.join("a.md"))
            .is_some(),
        "control: the rescan ran and indexed the file that is still there"
    );
    client.server.workspace_index.read().await.get_file(&b).is_some()
}

/// Where the editor's authority stops: a path the filesystem no longer has is
/// not the editor's to keep. A rename reaches the server as a deletion of the
/// old path and the document can still be open under it, so a rescan reading the
/// buffer would put the old name back and the cross-file rules would go on
/// answering for it.
#[tokio::test]
async fn test_a_rescan_does_not_restore_a_file_deleted_while_the_editor_had_it_open() {
    assert!(
        !rescan_after_deleting_an_open_file(|_| {}).await,
        "a rescan must not index a buffer whose file has been deleted"
    );
}

/// The same requirement where the path still answers: a directory taking the
/// deleted file's name exists, so asking only whether the path is there says yes
/// for something the workspace scan would never hand back.
#[tokio::test]
async fn test_a_rescan_does_not_restore_an_open_file_a_directory_has_replaced() {
    assert!(
        !rescan_after_deleting_an_open_file(|path| std::fs::create_dir(path).unwrap()).await,
        "a rescan must not index a buffer whose path is no longer a file"
    );
}

/// The same requirement with nothing in flight to explain it: an ignore rule
/// that starts matching an open document arrives long after the document's own
/// update has landed, so keeping the entry cannot be a waiting update putting it
/// back. Adding a pattern to `.gitignore` reloads no configuration and triggers
/// no rescan, so a watch event evicting the file here is the last word.
#[tokio::test]
async fn test_an_ignore_rule_does_not_evict_a_document_the_editor_has_open() {
    let temp = tempfile::tempdir().unwrap();
    let root = write_workspace(&temp, &[(".rumdl.toml", ENABLE_MD051), ("a.md", "# A\n")]);
    let a = root.join("a.md");

    let client = LspTestClient::start(&root.join(".rumdl.toml"));
    client.initialize(&root, push_capabilities()).await;
    client.notify("initialized", json!({})).await;
    client.wait_for_index_ready().await;

    client.did_open(&a, "# A\n").await;
    let deadline = Instant::now() + WAIT_TIMEOUT;
    while indexed_anchors(&client, &a).await != vec!["a"] {
        assert!(Instant::now() < deadline, "opening the file never indexed it");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    // Well past the debounce window, so nothing is left waiting to re-add it.
    tokio::time::sleep(Duration::from_millis(300)).await;

    std::fs::write(root.join(".gitignore"), "a.md\n").unwrap();
    client
        .notify(
            "workspace/didChangeWatchedFiles",
            json!({"changes": [{"uri": Url::from_file_path(&a).unwrap(), "type": 2}]}),
        )
        .await;

    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(
        indexed_anchors(&client, &a).await,
        vec!["a"],
        "an ignore rule must not take away a document the editor is showing"
    );
}

fn count_config_changed(messages: &[Value]) -> usize {
    messages
        .iter()
        .filter(|m| m.get("method").and_then(Value::as_str) == Some("rumdl/configChanged"))
        .inspect(|m| assert_eq!(m.get("params"), Some(&json!({})), "JSON-RPC params must be an object"))
        .count()
}

/// A pull client that asks to be told when `rumdl/configInfo` may change.
fn config_changed_capabilities() -> Value {
    let mut capabilities = pull_capabilities();
    capabilities["experimental"] = json!({"rumdl": {"configChanged": true}});
    capabilities
}

/// An editor asks the running server where a document's configuration came
/// from, through a request the server advertises; the answer is the config the
/// server was started with.
#[tokio::test]
async fn test_config_info_is_advertised_and_answered() {
    let temp = tempfile::tempdir().unwrap();
    let root = write_workspace(&temp, &[(".rumdl.toml", ""), ("t.md", WARNING_TEXT)]);
    let config = root.join(".rumdl.toml");

    let client = LspTestClient::start(&config);
    let initialized = client.initialize(&root, pull_capabilities()).await;
    assert_eq!(
        initialized.pointer("/result/capabilities/experimental/rumdl"),
        Some(&json!({"configInfo": true, "configChanged": true}))
    );

    let response = client
        .request(
            "rumdl/configInfo",
            json!({"textDocument": {"uri": Url::from_file_path(root.join("t.md")).unwrap()}}),
        )
        .await;
    assert_eq!(
        response.get("result"),
        Some(&json!({"kind": "explicit", "path": config.to_string_lossy()})),
        "{response}"
    );
}

/// A client that asked is told when a config file changes, so it can ask again.
#[tokio::test]
async fn test_client_that_asked_is_told_when_a_config_file_changes() {
    let temp = tempfile::tempdir().unwrap();
    let root = write_workspace(&temp, &[(".rumdl.toml", ""), ("t.md", WARNING_TEXT)]);

    let client = LspTestClient::start(&root.join(".rumdl.toml"));
    client.initialize(&root, config_changed_capabilities()).await;
    client.notify("initialized", json!({})).await;
    client.wait_for_index_ready().await;
    // Counted from here, so one sent at startup cannot stand in for the one
    // the change must send.
    let before = count_config_changed(&client.received.lock().await);

    client
        .notify(
            "workspace/didChangeWatchedFiles",
            json!({"changes": [{"uri": Url::from_file_path(root.join(".rumdl.toml")).unwrap(), "type": 2}]}),
        )
        .await;
    client
        .wait_for("rumdl/configChanged after the config file changed", |messages| {
            (count_config_changed(messages) == before + 1).then_some(())
        })
        .await;
}

/// A client that did not ask is not sent a notification it may not know.
/// The refresh that follows the same change shows the change was handled.
#[tokio::test]
async fn test_client_that_did_not_ask_is_not_told_when_a_config_file_changes() {
    let temp = tempfile::tempdir().unwrap();
    let root = write_workspace(&temp, &[(".rumdl.toml", ""), ("t.md", WARNING_TEXT)]);
    let t = root.join("t.md");

    let client = LspTestClient::start(&root.join(".rumdl.toml"));
    client.initialize(&root, pull_capabilities()).await;
    client.notify("initialized", json!({})).await;
    client.wait_for_index_ready().await;
    client.did_open(&t, WARNING_TEXT).await;
    client.wait_for_stored_text(WARNING_TEXT).await;
    tokio::time::sleep(QUIET_WINDOW).await;
    let before = refresh_count(&client).await;

    client
        .notify(
            "workspace/didChangeWatchedFiles",
            json!({"changes": [{"uri": Url::from_file_path(root.join(".rumdl.toml")).unwrap(), "type": 2}]}),
        )
        .await;
    client
        .wait_for("a refresh request after the config file changed", |messages| {
            (count_refreshes(messages) > before).then_some(())
        })
        .await;
    tokio::time::sleep(QUIET_WINDOW).await;
    assert_eq!(count_config_changed(&client.received.lock().await), 0);
}

/// The watchers the server registered with the client.
async fn registered_watchers(client: &LspTestClient) -> Vec<Value> {
    client
        .wait_for("the file watcher registration", |messages| {
            messages
                .iter()
                .find(|m| m.get("method").and_then(Value::as_str) == Some("client/registerCapability"))
                .map(|m| m["params"]["registrations"][0]["registerOptions"]["watchers"].clone())
        })
        .await
        .as_array()
        .cloned()
        .unwrap_or_default()
}

/// An explicit config is watched by its own path, whatever its name: relative
/// to its directory for a client that can watch that way (which also covers a
/// file outside the workspace), by its absolute path otherwise.
#[tokio::test]
async fn test_an_explicit_config_of_any_name_is_watched() {
    let temp = tempfile::tempdir().unwrap();
    let root = write_workspace(&temp, &[("lint-policy.toml", ""), ("t.md", WARNING_TEXT)]);
    let explicit = root.join("lint-policy.toml");

    for relative in [true, false] {
        let client = LspTestClient::start(&explicit);
        let mut capabilities = pull_capabilities();
        capabilities["workspace"]["didChangeWatchedFiles"] =
            json!({"dynamicRegistration": true, "relativePatternSupport": relative});
        client.initialize(&root, capabilities).await;
        client.notify("initialized", json!({})).await;

        let expected = if relative {
            json!({"baseUri": Url::from_directory_path(&root).unwrap(), "pattern": "lint-policy.toml"})
        } else {
            json!(explicit.to_string_lossy())
        };
        let watchers = registered_watchers(&client).await;
        assert!(
            watchers.iter().any(|w| w["globPattern"] == expected),
            "relative={relative}: {expected} not among {watchers:?}"
        );
    }
}
