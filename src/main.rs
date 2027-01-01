// Use jemalloc for better memory allocation performance on Unix-like systems
#[cfg(all(feature = "native", not(target_env = "msvc"), not(target_arch = "wasm32")))]
#[global_allocator]
static GLOBAL: tikv_jemallocator::Jemalloc = tikv_jemallocator::Jemalloc;

// Use mimalloc on Windows for better performance
#[cfg(all(feature = "native", target_env = "msvc"))]
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

mod cli_config_override;
pub use cli_config_override::{SingleConfigArgument, apply_inline_overrides, split_config_args};

mod cli_types;
pub use cli_types::{CheckArgs, CodeBlockToolsMode, FailOn, FixMode, FmtArgs};

mod cli_utils;
pub use cli_utils::{apply_cli_overrides, apply_runtime_cli_overrides, load_config_with_cli_error_handling_with_dir};

mod commands;

use clap::{Parser, Subcommand, ValueEnum};
use clap_complete::shells::Shell;
use core::error::Error;

use rumdl_lib::exit_codes::exit;

mod cache;
mod check_runner;
mod file_processor;
mod formatter;
mod resolution;
mod stdin_batch_processor;
mod stdin_processor;
mod watch;

#[derive(Parser)]
#[command(author, version, about, long_about = None, arg_required_else_help = true)]
struct Cli {
    #[command(subcommand)]
    command: Commands,

    /// Control colored output
    #[arg(long, global = true, default_value_t, value_enum)]
    color: Color,

    /// Path to a configuration file, or an inline TOML override.
    ///
    /// May be passed multiple times. Each value is either a path to a TOML
    /// configuration file or an inline `KEY = VALUE` snippet that overrides
    /// configuration options at the highest precedence:
    ///
    ///   - Rule option: `--config 'MD013.line-length = 20'`
    ///   - Global option: `--config 'line-length = 20'`
    ///   - Explicit global section: `--config 'global.line-length = 20'`
    ///
    /// At most one value may be a file path; the rest must be inline TOML.
    /// Inline overrides still apply with `--no-config` or `--isolated`, which
    /// reject only the file path.
    #[arg(
        verbatim_doc_comment,
        long,
        short = 'c',
        global = true,
        value_name = "CONFIG_OPTION",
        help = "Path to a configuration file, or an inline TOML override (e.g. `MD013.reflow=true`). Can be passed multiple times."
    )]
    config: Vec<SingleConfigArgument>,

    /// Ignore all configuration files and use built-in defaults
    #[arg(
        long,
        global = true,
        help = "Ignore all configuration files and use built-in defaults (--isolated is also accepted)"
    )]
    no_config: bool,

    /// Ignore all configuration files (alias for --no-config, Ruff-compatible)
    #[arg(
        long,
        global = true,
        hide = true,
        help = "Ignore all configuration files (alias for --no-config)",
        conflicts_with = "no_config"
    )]
    isolated: bool,
}

#[derive(Subcommand)]
pub enum SchemaAction {
    /// Generate/update the JSON schema file
    Generate,
    /// Check if the schema is up-to-date
    Check,
    /// Print the schema to stdout
    Print,
}

#[derive(Subcommand)]
pub enum CodeBlockToolsDocsAction {
    /// Generate/update the built-in tools table in docs/code-block-tools.md
    Generate,
    /// Check if the built-in tools docs are up-to-date
    Check,
    /// Print the generated table to stdout
    Print,
}

#[derive(Subcommand)]
enum Commands {
    /// Lint Markdown files and print warnings/errors
    Check(CheckArgs),
    /// Find assets unreferenced in complete Markdown source directories (report only)
    CheckAssets(commands::check_assets::CheckAssetsArgs),
    /// Experimental interfaces; compatibility is not guaranteed
    #[cfg(any(feature = "native", feature = "wasi"))]
    #[command(hide = true)]
    Experimental {
        #[command(subcommand)]
        action: commands::experimental::Action,
    },
    /// Format Markdown files and apply fixes with formatter-style exit codes
    ///
    /// Accepts `format` as an undocumented alias so the spelling used by other
    /// formatters works; `fmt` is the canonical name.
    #[command(alias = "format")]
    Fmt(FmtArgs),
    /// Initialize a new configuration file
    Init {
        /// Generate configuration for pyproject.toml instead of .rumdl.toml
        #[arg(long, conflicts_with = "output")]
        pyproject: bool,
        /// Use a style preset (default, google, relaxed)
        #[arg(long, value_enum)]
        preset: Option<Preset>,
        /// Output file path (default: .rumdl.toml)
        #[arg(long, short = 'o')]
        output: Option<String>,
        /// Append to an existing pyproject.toml without asking
        #[arg(long, short = 'y')]
        yes: bool,
    },
    /// Show information about a rule or list all rules
    Rule {
        /// Rule name or ID (optional, omit to list all rules)
        rule: Option<String>,
        /// Output format
        #[arg(long, short = 'o', value_name = "FORMAT", default_value_t, value_enum)]
        output_format: commands::rule::OutputFormat,
        /// Filter to only fixable rules
        #[arg(long, short = 'f')]
        fixable: bool,
        /// Filter by category (use --list-categories to see options)
        #[arg(long, value_name = "CATEGORY")]
        category: Option<String>,
        /// Include full Markdown documentation for one rule or each JSON/JSON Lines result
        #[arg(long)]
        explain: bool,
        /// List available categories and exit
        #[arg(long)]
        list_categories: bool,
    },
    /// Explain a rule with detailed information and examples
    Explain {
        /// Rule name or ID to explain
        rule: String,
    },
    /// Show configuration or query a specific key
    Config {
        #[command(subcommand)]
        subcmd: Option<ConfigSubcommand>,
        /// Show only the default configuration values
        #[arg(long, help = "Show only the default configuration values")]
        defaults: bool,
        /// Show only explicitly configured settings
        #[arg(long)]
        no_defaults: bool,
        #[arg(long, help = "Output format (e.g. toml, json)")]
        output: Option<String>,
    },
    /// Start the Language Server Protocol server
    #[cfg(feature = "native")]
    Server {
        /// Approve the startup code-block settings of a trusted absolute directory (repeatable)
        #[arg(long = "allow-code-block-tools", value_name = "ROOT")]
        tool_roots: Vec<std::path::PathBuf>,
        /// TCP port to listen on (for debugging)
        #[arg(long)]
        port: Option<u16>,
        /// Compatibility flag; stdio is the default when --port is not set
        #[arg(long, hide = true)]
        stdio: bool,
        /// Enable verbose logging
        #[arg(short, long)]
        verbose: bool,
    },
    /// Generate or check JSON schema for rumdl.toml
    Schema {
        #[command(subcommand)]
        action: SchemaAction,
    },
    /// Generate or check the built-in code-block-tools docs table
    CodeBlockToolsDocs {
        #[command(subcommand)]
        action: CodeBlockToolsDocsAction,
    },
    /// Import and convert markdownlint configuration files
    Import {
        /// Path to markdownlint config file (JSON/JSONC/YAML)
        file: String,
        /// Output file path (default: .rumdl.toml, or rumdl-config.json with --format json)
        #[arg(short, long)]
        output: Option<String>,
        /// Output format (default: the one that rumdl reads the output file as)
        #[arg(long, value_enum)]
        format: Option<commands::import::Format>,
        /// Show converted config without writing to file
        #[arg(long)]
        dry_run: bool,
    },
    /// Install the rumdl VS Code extension
    Vscode {
        /// Force reinstall the current version even if already installed
        #[arg(long)]
        force: bool,
        /// Update to the latest version (only if newer version available)
        #[arg(long)]
        update: bool,
        /// Show installation status without installing
        #[arg(long)]
        status: bool,
    },
    /// Generate shell completion scripts
    Completions {
        /// Shell to generate completions for (detected from $SHELL if omitted)
        shell: Option<Shell>,
        /// List available shells
        #[arg(long, short = 'l')]
        list: bool,
    },
    /// Clear the cache
    Clean,
    /// Show version information
    Version,
}

#[derive(Subcommand, Debug)]
pub enum ConfigSubcommand {
    /// Query a section or key (e.g. global, MD013, or MD013.line-length)
    ///
    /// TOML sections preserve explicit settings unless --defaults is given.
    /// A single key reports its effective value unless --no-defaults is given.
    Get { key: String },
    /// Show the absolute path of the configuration file that was loaded
    File {
        /// Print where rumdl looked for a configuration and why it chose what it did
        /// (add `--output json` to the `config` command for JSON)
        #[arg(long)]
        explain: bool,
    },
}

#[derive(Clone, ValueEnum)]
enum Preset {
    /// Default rumdl configuration
    Default,
    /// Google developer documentation style
    Google,
    /// Relaxed rules for existing projects
    Relaxed,
}

#[derive(Clone, Default, ValueEnum)]
enum Color {
    #[default]
    Auto,
    Always,
    Never,
}

fn main() -> Result<(), Box<dyn Error>> {
    // Skip mimalloc's cleanup at process exit. On Windows, ExitProcess
    // terminates every other thread before that cleanup runs; a thread stopped
    // while freeing memory owned by the main thread leaves the page marked as
    // being freed, and the cleanup then retries it forever, so the process
    // spins at 100% CPU instead of exiting. The cleanup only returns memory to
    // the OS, which reclaims it anyway. A `destroy_on_exit` value above 1 makes
    // mimalloc's exit hook return immediately (`_mi_auto_process_done` in
    // init.c). The bindings have no constant for this option: 22 is its
    // position in `mi_option_e` in the vendored mimalloc.h.
    #[cfg(all(feature = "native", target_env = "msvc"))]
    {
        const MI_OPTION_DESTROY_ON_EXIT: libmimalloc_sys::mi_option_t = 22;
        // SAFETY: sets a plain integer option; no memory is touched.
        unsafe { libmimalloc_sys::mi_option_set(MI_OPTION_DESTROY_ON_EXIT, 2) };
    }

    // Reset SIGPIPE to default behavior on Unix so piping to `head` etc. works correctly.
    // Without this, Rust ignores SIGPIPE and `println!` panics on broken pipe.
    #[cfg(unix)]
    {
        // SAFETY: Setting SIGPIPE to SIG_DFL is standard practice for CLI tools
        // that produce output meant to be piped. This is safe and idiomatic.
        unsafe {
            libc::signal(libc::SIGPIPE, libc::SIG_DFL);
        }
    }

    // Initialize logging from RUST_LOG environment variable
    // This allows users to debug config discovery with: RUST_LOG=debug rumdl check ...
    env_logger::Builder::from_default_env()
        .format_timestamp(None)
        .format_target(false)
        .init();

    let cli = Cli::parse();

    // Set color override globally based on --color flag
    match cli.color {
        Color::Always => colored::control::set_override(true),
        Color::Never => colored::control::set_override(false),
        Color::Auto => colored::control::unset_override(),
    }

    // Split --config args into at most one file path plus zero or more inline
    // overrides. The clap value parser already validated each item is either a
    // path or a TOML snippet; here we enforce single-path semantics, validate
    // that the path exists (matching pre-existing UX), and honor the
    // `--config` + `--no-config` mutual exclusion only for file paths.
    let (config_path, inline_overrides) = match split_config_args(&cli.config) {
        Ok(parts) => parts,
        Err(msg) => {
            eprintln!("error: {msg}");
            exit::tool_error();
        }
    };
    if let Some(ref path) = config_path {
        if (cli.no_config || cli.isolated)
            && !matches!(cli.command, Commands::Rule { .. } | Commands::Clean | Commands::Version)
        {
            eprintln!("error: the argument '--config <CONFIG_OPTION>' (file path) cannot be used with '--no-config'");
            exit::tool_error();
        }
        if !path.is_file() {
            eprintln!("error: config file not found: {}", path.display());
            if matches!(cli.command, Commands::Rule { .. }) {
                eprintln!("note: `-c` is the short alias for `--config`.");
                eprintln!(
                    "      To filter rules by category, use `--category {}`.",
                    path.display()
                );
            }
            exit::tool_error();
        }
    }
    #[cfg(any(feature = "native", feature = "wasi"))]
    if matches!(cli.command, Commands::Experimental { .. }) && (!cli.config.is_empty() || cli.no_config || cli.isolated)
    {
        eprintln!("error: experimental commands use explicit arguments and do not accept configuration flags");
        exit::tool_error();
    }
    let config_path: Option<String> = config_path.map(|p| p.to_string_lossy().into_owned());

    // Catch panics and print a message, exit 1
    let result = std::panic::catch_unwind(|| {
        match cli.command {
            Commands::Init {
                pyproject,
                preset,
                output,
                yes,
            } => {
                commands::init::handle_init(
                    pyproject,
                    preset.map(|p| match p {
                        Preset::Default => "default",
                        Preset::Google => "google",
                        Preset::Relaxed => "relaxed",
                    }),
                    output,
                    yes,
                );
            }
            #[cfg(any(feature = "native", feature = "wasi"))]
            Commands::Experimental { action } => commands::experimental::handle(action),
            Commands::CheckAssets(args) => {
                let config_path = if cli.no_config || cli.isolated {
                    None
                } else {
                    config_path.as_deref()
                };
                commands::check_assets::handle(args, config_path, cli.no_config || cli.isolated, &inline_overrides);
            }
            Commands::Check(mut args) => {
                args.fix_mode = if args.fix { FixMode::CheckFix } else { FixMode::Check };
                args.fail_on_mode = args.fail_on;

                let config_path = if cli.no_config || cli.isolated {
                    None
                } else {
                    config_path.as_deref()
                };
                commands::check::run_check(&args, config_path, cli.no_config || cli.isolated, &inline_overrides);
            }
            Commands::Fmt(args) => {
                let mut args: CheckArgs = args.into();
                args.fix_mode = FixMode::Format;
                args.fail_on_mode = args.fail_on;

                // --check mode enables diff (don't write files) and will exit 1 if changes needed
                if args.check {
                    args.diff = true;
                }

                let config_path = if cli.no_config || cli.isolated {
                    None
                } else {
                    config_path.as_deref()
                };
                commands::check::run_check(&args, config_path, cli.no_config || cli.isolated, &inline_overrides);
            }
            Commands::Rule {
                rule,
                output_format,
                fixable,
                category,
                explain,
                list_categories,
            } => {
                commands::rule::handle_rule(rule, output_format, fixable, category, explain, list_categories);
            }
            Commands::Explain { rule } => {
                commands::explain::handle_explain(&rule);
            }
            Commands::Config {
                subcmd,
                defaults,
                no_defaults,
                output,
            } => {
                commands::config::handle_config(
                    subcmd,
                    defaults,
                    no_defaults,
                    output,
                    config_path.as_deref(),
                    cli.no_config,
                    cli.isolated,
                    &inline_overrides,
                );
            }
            Commands::Schema { action } => {
                commands::schema::handle_schema(action);
            }
            Commands::CodeBlockToolsDocs { action } => {
                commands::code_block_tools_docs::handle_code_block_tools_docs(action);
            }
            #[cfg(feature = "native")]
            Commands::Server {
                port,
                stdio,
                verbose,
                tool_roots,
            } => {
                let no_config = cli.no_config || cli.isolated;
                let config_path = if no_config { None } else { config_path.clone() };
                commands::server::handle_server(port, stdio, verbose, config_path, no_config, tool_roots);
            }
            Commands::Import {
                file,
                output,
                format,
                dry_run,
            } => {
                commands::import::handle_import(file, output, format, dry_run);
            }
            Commands::Vscode { force, update, status } => {
                commands::vscode::handle_vscode(force, update, status);
            }
            Commands::Completions { shell, list } => {
                commands::completions::handle_completions(shell, list);
            }
            Commands::Clean => {
                commands::clean::handle_clean(config_path.as_deref(), cli.no_config || cli.isolated, &inline_overrides);
            }
            Commands::Version => {
                commands::version::handle_version();
            }
        }
    });
    if result.is_err() {
        eprintln!(
            "\n[rumdl panic handler] rumdl crashed unexpectedly (v{}). This is a bug -- please report it at https://github.com/rvben/rumdl/issues and include the panic message printed above.",
            env!("CARGO_PKG_VERSION")
        );
        exit::tool_error();
    } else {
        Ok(())
    }
}
