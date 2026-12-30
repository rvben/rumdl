//! Per-language code block linting and formatting using external tools.
//!
//! This module provides infrastructure for running external formatters and linters
//! on fenced code blocks in markdown files, based on their language tags.
//!
//! # Overview
//!
//! When enabled, rumdl can process code blocks using external tools:
//! - **Lint mode** (`rumdl check`): Run linters and report diagnostics
//! - **Format mode** (`rumdl check --fix` / `rumdl fmt`): Run formatters and update content
//!
//! # Configuration
//!
//! Code block tools are disabled by default. For trusted projects, pass
//! `--allow-code-block-tools` to permit commands selected by the configuration.
//! Library callers grant permission through [`run_state::RunState::with_external_tools`].
//!
//! ```toml
//! [code-block-tools]
//! enabled = true
//! normalize-language = "linguist"  # Resolve aliases like "py" -> "python"
//! on-error = "fail"                # or "skip" / "warn"
//! timeout = 30000                  # ms per tool
//!
//! [code-block-tools.languages.python]
//! lint = ["ruff:check"]
//! format = ["ruff:format"]
//!
//! [code-block-tools.languages.shell]
//! lint = ["shellcheck"]
//! format = ["shfmt"]
//!
//! [code-block-tools.language-aliases]
//! py = "python"
//! bash = "shell"
//! ```
//!
//! # Built-in Tools
//!
//! Common tools are pre-configured:
//! - `ruff:check`, `ruff:format` - Python
//! - `prettier`, `prettier:json`, etc. - JavaScript, JSON, YAML, etc.
//! - `shellcheck`, `shfmt` - Shell scripts
//! - `rustfmt` - Rust
//! - `gofmt`, `goimports` - Go
//! - And many more (see [`registry`] module)
//!
//! # Custom Tools
//!
//! Define custom tools in configuration:
//!
//! ```toml
//! [code-block-tools.tools.my-formatter]
//! command = ["my-tool", "--format"]
//! stdin = true
//! stdout = true
//! ```
//!
//! # Language Resolution
//!
//! With `normalize-language = "linguist"` (default), common aliases are resolved:
//! - `py`, `python3` → `python`
//! - `bash`, `sh`, `zsh` → `shell`
//! - `js`, `node` → `javascript`
//!
//! See [`linguist`] module for the full list.

pub mod binary;
pub mod config;
pub mod executor;
pub mod fingerprint;
pub mod linguist;
pub mod lookup;
pub mod processor;
pub mod registry;
pub mod run_state;
mod spawn;
mod versions;
mod wait;

pub use config::{
    BinaryPreference, CodeBlockToolsConfig, FormatMode, LanguageToolConfig, NormalizeLanguage, OnError, OnMissing,
    ToolDefinition, ToolVersionDefinition,
};
pub use executor::{ExecutorError, ToolExecutor, ToolOutput};
pub use fingerprint::{lint_tools_fingerprint, lint_tools_fingerprint_for_path};
pub use linguist::LinguistResolver;
pub use processor::{
    CodeBlockDiagnostic, CodeBlockResult, CodeBlockToolProcessor, DiagnosticSeverity, FencedCodeBlockInfo,
    FormatOutput, LintOutput, ProcessorError, RUMDL_BUILTIN_TOOL, WriteBack, extract_fenced_code_blocks,
    is_rumdl_builtin, write_back_verified,
};
pub use registry::{
    BuiltinLintMode, DocsError, ToolRegistry, ToolSlot, builtin_lint_mode, builtin_tool_formats, builtin_tool_ids,
    render_builtin_tools_table, splice_builtin_tools_docs,
};
