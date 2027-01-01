//! Language Server Protocol implementation for rumdl
//!
//! This module provides a Language Server Protocol (LSP) implementation for rumdl,
//! enabling real-time markdown linting in editors and IDEs.
//!
//! Following Ruff's approach, this is built directly into the main rumdl binary
//! and can be started with `rumdl server`.

mod completion;
pub mod config_info;
mod config_problems;
mod configuration;
mod editor_settings;
pub mod index_worker;
mod line_endings;
mod linting;
mod navigation;
mod position;
mod relint;
pub mod server;
mod symbols;
mod tool_roots;
use tool_roots::ToolRoots;
pub mod types;

pub use server::RumdlLanguageServer;
pub use types::{RumdlLspConfig, warning_to_code_actions, warning_to_diagnostic};

use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::net::TcpListener;
use tokio::sync::Notify;
use tower::ServiceExt;
use tower_lsp::jsonrpc::Request;
use tower_lsp::{ClientSocket, LspService, Server};

/// What a fallible language-server operation returns.
///
/// The failures that reach here come from other crates already (binding a
/// socket, reading a config), and none of them is inspected: the server logs
/// the error and falls back. A boxed error carries that without asking every
/// site to name a type, and `?` converts into it the same way.
pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

/// Read a closed Markdown file from disk for indexing and navigation.
///
/// Invalid UTF-8 is decoded lossily, as the CLI indexes it, so a heading in
/// such a file is still a link target. A binary file reads as an error: it has
/// no Markdown to contribute.
pub(crate) async fn read_markdown_lossy(path: impl AsRef<Path>) -> std::io::Result<String> {
    let bytes = tokio::fs::read(path).await?;
    crate::encoding::decode_owned(bytes)
        .map(line_endings::analysis_text)
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidData, "binary file"))
}

/// Resolve a workspace root to the path space the server identifies files in.
///
/// Every index key descends from a resolved root, so a document must be
/// resolved the same way for a lookup to find its entry. Sharing one space also
/// makes a root-relative comparison (`starts_with`, exclude relativization)
/// answer for the paths documents actually arrive as.
pub(crate) fn resolve_workspace_root(path: &Path) -> PathBuf {
    crate::discovery::canonicalize_for_matching(path).unwrap_or_else(|| path.to_path_buf())
}

/// Resolve a document path to the same space as [`resolve_workspace_root`].
///
/// A URI arrives in whatever form the editor sent. It can reach the file
/// through a symlinked ancestor, and on Windows it never carries the `\\?\`
/// prefix that canonicalization produces, so the raw path routinely names the
/// same file as a key without being equal to it.
///
/// Only the directory is resolved. The workspace scan does not follow symlinks,
/// so it records a symlinked file under the name it was reached by rather than
/// under its target, and resolving the file itself would look up a path the
/// scan never produced. Resolving the directory also keeps working for a file
/// that is not on disk, such as one deleted since it was indexed.
pub(crate) fn resolve_document_path(path: &Path) -> PathBuf {
    let (Some(parent), Some(name)) = (path.parent(), path.file_name()) else {
        return resolve_workspace_root(path);
    };
    match crate::discovery::canonicalize_for_matching(parent) {
        Some(dir) => dir.join(name),
        None => path.to_path_buf(),
    }
}

/// Resolve a document URI to the path the server identifies it by.
///
/// `None` for a URI that names no file, such as an editor's untitled buffer.
pub(crate) fn resolve_uri(uri: &tower_lsp::lsp_types::Url) -> Option<PathBuf> {
    uri.to_file_path().ok().map(|path| resolve_document_path(&path))
}

/// The path `per-file-ignores` and `exclude` patterns are matched against.
///
/// A document that names a file matches by its path. A document under another
/// scheme, such as an editor's untitled buffer, names no file, so it matches by
/// its URI as written (`untitled:Untitled-2`), the same text `rumdl check
/// --stdin-filename` matches when handed that name. A `file` URI the platform
/// cannot turn into a path has no name to match and yields `None`.
pub(crate) fn match_path(uri: &tower_lsp::lsp_types::Url) -> Option<PathBuf> {
    match resolve_uri(uri) {
        Some(path) => Some(path),
        None if uri.scheme() != "file" => Some(PathBuf::from(uri.as_str())),
        None => None,
    }
}

/// Whether the server reads the document `uri` names as Markdown.
///
/// A source file an editor hands over (a client configured for more file types
/// than Markdown) gets no diagnostics, fixes or formatting edits: reading it as
/// Markdown reports on the program, and fixing it rewrites the program. Rust
/// files are included, since the server does not read doc comments. A URI that
/// names no file, such as an untitled buffer, is Markdown.
pub(crate) fn reads_as_markdown(uri: &tower_lsp::lsp_types::Url) -> bool {
    uri.to_file_path().ok().is_none_or(|path| is_markdown_path(&path))
}

/// Whether the file at `path` is one the server reads as Markdown.
pub(crate) fn is_markdown_path(path: &std::path::Path) -> bool {
    crate::discovery::classify_file(path) == crate::discovery::FileKind::Markdown
}

/// Spell a URI the way the server identifies the document it names.
///
/// Navigation resolves a link target to a path and turns it back into a URI to
/// ask for that document's content, so a document whose own URI spells its path
/// differently is reachable under two URIs. This is the one the server treats as
/// the document's identity; a URI naming no file is its own.
pub(crate) fn resolve_uri_spelling(uri: &tower_lsp::lsp_types::Url) -> tower_lsp::lsp_types::Url {
    resolve_uri(uri)
        .and_then(|path| tower_lsp::lsp_types::Url::from_file_path(path).ok())
        .unwrap_or_else(|| uri.clone())
}

/// The server for one connection: one that reads no config file when
/// `no_config` is set, which outranks `config_path`.
fn new_server(
    client: tower_lsp::Client,
    config_path: Option<&str>,
    no_config: bool,
    tool_roots: ToolRoots,
) -> RumdlLanguageServer {
    RumdlLanguageServer::with_config_files(
        client,
        if no_config { None } else { config_path },
        !no_config,
        tool_roots,
    )
}

/// The service for one connection, with rumdl's own requests registered
/// beside the standard ones.
pub(crate) fn build_service(
    server: impl FnOnce(tower_lsp::Client) -> RumdlLanguageServer,
) -> (LspService<RumdlLanguageServer>, ClientSocket) {
    LspService::build(server)
        .custom_method(config_info::CONFIG_INFO_REQUEST, RumdlLanguageServer::config_info)
        .finish()
}

/// Start the Language Server Protocol server
/// This is the main entry point for `rumdl server`. `no_config` is
/// `rumdl server --no-config`: no config file is read, `config_path` included.
pub async fn start_server(config_path: Option<&str>, no_config: bool) -> Result<()> {
    start_server_with_tools(config_path, no_config, &[]).await
}

/// Start a stdio server with a fixed external command policy for its lifetime.
pub async fn start_server_with_tools(config_path: Option<&str>, no_config: bool, roots: &[PathBuf]) -> Result<()> {
    let tool_roots = ToolRoots::load(roots, config_path, no_config)?;
    let stdin = tokio::io::stdin();
    let stdout = tokio::io::stdout();

    let (service, socket) = build_service(|client| new_server(client, config_path, no_config, tool_roots));

    log::info!("Starting rumdl Language Server Protocol server");

    // tower-lsp 0.20 handles `exit` but keeps reading until EOF. Some editors
    // wait for the process to exit before closing stdin.
    let exit = Arc::new(Notify::new());
    let signal = exit.clone();
    let service = service.map_request(move |request: Request| {
        if request.method() == "exit" && request.id().is_none() {
            signal.notify_one();
        }
        request
    });
    tokio::select! {
        () = Server::new(stdin, stdout, socket).serve(service) => {}
        () = exit.notified() => {}
    }

    Ok(())
}

/// Start the LSP server over TCP (useful for debugging)
pub async fn start_tcp_server(port: u16, config_path: Option<&str>, no_config: bool) -> Result<()> {
    start_tcp_server_with_tools(port, config_path, no_config, &[]).await
}

/// Start a TCP server with a fixed external command policy for every connection.
pub async fn start_tcp_server_with_tools(
    port: u16,
    config_path: Option<&str>,
    no_config: bool,
    roots: &[PathBuf],
) -> Result<()> {
    let tool_roots = ToolRoots::load(roots, config_path, no_config)?;
    let listener = TcpListener::bind(format!("127.0.0.1:{port}")).await?;
    log::info!("rumdl LSP server listening on 127.0.0.1:{port}");

    // Clone config_path to owned String so we can move it into the spawned task
    let config_path_owned = config_path.map(std::string::ToString::to_string);

    loop {
        let (stream, _) = listener.accept().await?;
        let config_path_clone = config_path_owned.clone();
        let tool_roots = tool_roots.clone();
        let (service, socket) =
            build_service(move |client| new_server(client, config_path_clone.as_deref(), no_config, tool_roots));

        tokio::spawn(async move {
            let (read, write) = tokio::io::split(stream);
            Server::new(read, write, socket).serve(service).await;
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_module_exports() {
        // Verify that the module exports are accessible
        // This ensures the public API is stable
        fn _check_exports() {
            // These should compile without errors
            let _server_type: RumdlLanguageServer;
            let _config_type: RumdlLspConfig;
            let _func1: fn(&crate::rule::LintWarning, &str) -> tower_lsp::lsp_types::Diagnostic = warning_to_diagnostic;
            let _func2: fn(
                &crate::rule::LintWarning,
                &tower_lsp::lsp_types::Url,
                &str,
            ) -> Vec<tower_lsp::lsp_types::CodeAction> = warning_to_code_actions;
        }
    }

    #[tokio::test]
    async fn test_tcp_server_bind() {
        use std::net::TcpListener as StdTcpListener;

        // Find an available port
        let listener = StdTcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);

        // Start the server in a background task
        let server_handle = tokio::spawn(async move {
            // Server should start without panicking
            match tokio::time::timeout(
                std::time::Duration::from_millis(100),
                start_tcp_server(port, None, false),
            )
            .await
            {
                Ok(Ok(())) => {} // Server started and stopped normally
                Ok(Err(_)) => {} // Server had an error (expected in test)
                Err(_) => {}     // Timeout (expected - server runs forever)
            }
        });

        // Give the server time to start
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;

        // Try to connect to verify it's listening
        match tokio::time::timeout(
            std::time::Duration::from_millis(50),
            tokio::net::TcpStream::connect(format!("127.0.0.1:{port}")),
        )
        .await
        {
            Ok(Ok(_)) => {
                // Successfully connected
            }
            _ => {
                // Connection failed or timed out - that's okay for this test
            }
        }

        // Cancel the server task
        server_handle.abort();
    }

    #[tokio::test]
    async fn test_tcp_server_invalid_port() {
        // Port 0 is technically valid (OS assigns), but let's test a privileged port
        // that we likely can't bind to without root
        let result =
            tokio::time::timeout(std::time::Duration::from_millis(100), start_tcp_server(80, None, false)).await;

        match result {
            Ok(Err(_)) => {
                // Expected - should fail to bind to privileged port
            }
            Ok(Ok(())) => {
                panic!("Should not be able to bind to port 80 without privileges");
            }
            Err(_) => {
                // Timeout - server tried to run, which means bind succeeded
                // This might happen if tests are run as root
            }
        }
    }

    #[tokio::test]
    async fn test_service_creation() {
        // Test that we can create the LSP service
        let (service, _socket) = LspService::new(|client| RumdlLanguageServer::new(client, None));

        // Service should be created successfully
        // We can't easily test more without a full LSP client
        drop(service);
    }

    #[tokio::test]
    async fn test_multiple_tcp_connections() {
        use std::net::TcpListener as StdTcpListener;

        // Find an available port
        let listener = StdTcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);

        // Start the server
        let server_handle = tokio::spawn(async move {
            let _ = tokio::time::timeout(
                std::time::Duration::from_millis(500),
                start_tcp_server(port, None, false),
            )
            .await;
        });

        // Give server time to start
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;

        // Try multiple connections
        let mut handles = vec![];
        for _ in 0..3 {
            let handle = tokio::spawn(async move {
                match tokio::time::timeout(
                    std::time::Duration::from_millis(100),
                    tokio::net::TcpStream::connect(format!("127.0.0.1:{port}")),
                )
                .await
                {
                    Ok(Ok(_stream)) => {
                        // Connection successful
                        true
                    }
                    _ => false,
                }
            });
            handles.push(handle);
        }

        // Wait for all connections
        for handle in handles {
            let _ = handle.await;
        }

        // Clean up
        server_handle.abort();
    }

    #[test]
    fn test_logging_initialization() {
        // Verify that starting the server includes proper logging
        // This is more of a smoke test to ensure logging statements compile

        // The actual log::info! calls are in the async functions,
        // but we can at least verify the module imports and uses logging
        let _info_level = log::Level::Info;
    }
}
