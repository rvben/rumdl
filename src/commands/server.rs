//! Handler for the `server` command.

use colored::*;

use rumdl_lib::exit_codes::exit;

/// Handle the server command: start the LSP server. `no_config` is set by
/// `--no-config` and `--isolated`, under which the server reads no config file.
pub fn handle_server(
    port: Option<u16>,
    stdio: bool,
    verbose: bool,
    config: Option<String>,
    no_config: bool,
    tool_roots: Vec<std::path::PathBuf>,
) {
    // If verbose flag is set, increase log level to Debug
    // (logging is already initialized in main() via RUST_LOG)
    if verbose {
        log::set_max_level(log::LevelFilter::Debug);
    }

    // Start the LSP server
    let runtime = tokio::runtime::Runtime::new().unwrap_or_else(|e| {
        eprintln!("{}: Failed to create Tokio runtime: {}", "Error".red().bold(), e);
        exit::tool_error();
    });

    runtime.block_on(async {
        if let Some(port) = port {
            // TCP mode for debugging
            if let Err(e) =
                rumdl_lib::lsp::start_tcp_server_with_tools(port, config.as_deref(), no_config, &tool_roots).await
            {
                eprintln!("Failed to start LSP server on port {port}: {e}");
                exit::tool_error();
            }
        } else {
            // Standard LSP mode over stdio (default behavior)
            // Note: stdio flag is for explicit documentation, behavior is the same
            let _ = stdio; // Suppress unused variable warning
            if let Err(e) = rumdl_lib::lsp::start_server_with_tools(config.as_deref(), no_config, &tool_roots).await {
                eprintln!("Failed to start LSP server: {e}");
                exit::tool_error();
            }
        }
    });

    // Tokio cannot cancel a blocking stdin read. Dropping the runtime would
    // wait for that read even after the client sent `exit`.
    if port.is_none() {
        runtime.shutdown_background();
    }
}
