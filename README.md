# rumdl

<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/rvben/rumdl/main/assets/logo-dark.svg">
  <img alt="rumdl Logo" src="https://raw.githubusercontent.com/rvben/rumdl/main/assets/logo.svg" width="400">
</picture>

[![Build Status](https://img.shields.io/github/actions/workflow/status/rvben/rumdl/ci.yml)](https://github.com/rvben/rumdl/actions)
[![License: MIT](https://img.shields.io/badge/License-MIT-yellow.svg)](https://opensource.org/licenses/MIT)
[![Crates.io](https://img.shields.io/crates/v/rumdl)](https://crates.io/crates/rumdl)
[![PyPI](https://img.shields.io/pypi/v/rumdl)](https://pypi.org/project/rumdl/)
[![GitHub release (latest by date)](https://img.shields.io/github/v/release/rvben/rumdl)](https://github.com/rvben/rumdl/releases/latest)
[![GitHub stars](https://img.shields.io/github/stars/rvben/rumdl)](https://github.com/rvben/rumdl/stargazers)
[![Discord](https://img.shields.io/badge/Discord-Join%20us-5865F2?logo=discord&logoColor=white)](https://discord.gg/ADTJFSFUyn)
[![Sponsor](https://img.shields.io/badge/Sponsor-%E2%9D%A4-pink?logo=github-sponsors)](https://github.com/sponsors/rvben)

<!-- rumdl-disable-next-line MD026 -->
## Clean Markdown. Fast.

One fast native binary for checking and formatting Markdown, with broad
markdownlint configuration compatibility and built-in support for modern
Markdown flavors.

| [**Get Started**](docs/getting-started/installation.md)
| [**Docs**](https://rumdl.dev)
| [**Rules**](https://rumdl.dev/rules)
| [**Configuration**](https://rumdl.dev/global-settings)
| [**Markdown Flavors**](https://rumdl.dev/flavors)
| [**vs markdownlint**](https://rumdl.dev/markdownlint-comparison) |

</div>

## Quick Start

```bash
# Run once without installing
uvx rumdl check .

# After installing with Homebrew, Cargo, npm, pip, uv, or another package manager
rumdl check .

# Format files (exits 0 on success, even if unfixable violations remain)
rumdl fmt .

# Auto-fix and report unfixable violations (exits 0 if all fixed, 1 if violations remain)
rumdl check --fix .

# Create a default configuration file
rumdl init
```

To wrap long paragraphs at word boundaries, run `rumdl fmt --config 'MD013.reflow=true' .`.
The default width is 80 characters. See [MD013](https://rumdl.dev/md013/) to enable wrapping in your project configuration.

Already use markdownlint? Keep the existing configuration for the first run.
rumdl discovers common markdownlint and markdownlint-cli2 configuration files
automatically, so you can compare results before changing your workflow.

Projects using rumdl include Firefox, Docker Docs, Apache Lucene, Carbon,
Crystal, PyO3, and Rustlings. See the complete [public adopter list](#used-by).

## Overview

rumdl helps authors and maintainers keep Markdown consistent without pulling
slow feedback out of the editor and CI loop. Inspired by
[Ruff](https://github.com/astral-sh/ruff), it combines linting, formatting,
caching, and editor integration in a single tool.

> Questions or feedback? Join us on [Discord](https://discord.gg/ADTJFSFUyn).

It offers:

- ⚡️ **Built for fast feedback** with a native Rust binary and result caching
- 🔍 **<!-- RULE_COUNT -->96<!-- /RULE_COUNT --> lint rules** covering common Markdown issues
- 🛠️ **Automatic formatting** with `--fix` for files and stdin/stdout
- 🦀 **[Rust doc comments](https://rumdl.dev/rust-doc-comments/)** - lint and fix the Markdown in `///` and `//!` comments
- 📦 **Zero dependencies** - single binary with no runtime requirements
- 🔧 **Highly configurable** with TOML-based config files
- 🎯 **Built-in Markdown flavors** - [GFM, MkDocs, MDX, Quarto, MyST, and more](docs/flavors.md), with auto-detection for supported file names
- 🌐 **Multiple installation options** - Rust, Python, standalone binaries
- 🐍 **Installable via pip** for Python users
- 📏 **Modern CLI** with detailed error reporting
- 🔄 **CI/CD friendly** with non-zero exit code on errors

### Performance

rumdl is designed for speed. See the [benchmark methodology](https://rumdl.dev/benchmarks/) for the dated Rust Book results, scope, and limitations:

![Cold start benchmark comparison](assets/benchmark.svg)

With intelligent caching, subsequent runs are even faster - rumdl only re-lints files that have changed, making it ideal for watch mode and editor integration.

## Table of Contents

- [Installation](#installation)
  - [Using Homebrew (macOS/Linux)](#using-homebrew-macoslinux)
  - [Using Cargo (Rust)](#using-cargo-rust)
  - [Using npm](#using-npm)
  - [Using pip (Python)](#using-pip-python)
  - [Using uv](#using-uv)
  - [Using mise](#using-mise)
  - [Using Nix (macOS/Linux)](#using-nix-macoslinux)
  - [Using Termux User Repository (TUR) (Android)](#using-termux-user-repository-tur-android)
  - [Using pacman (Arch Linux)](#using-pacman-arch-linux)
  - [Download binary](#download-binary)
  - [Editor Plugins](#editor-plugins)
  - [Shell Completions](#shell-completions)
- [Usage](#usage)
  - [Stdin/Stdout Formatting](#stdinstdout-formatting)
  - [Editor Integration](#editor-integration)
- [Pre-commit Integration](#pre-commit-integration)
  - [Excluding Files in Pre-commit](#excluding-files-in-pre-commit)
- [CI/CD Integration](#cicd-integration)
  - [GitHub Actions](#github-actions)
    - [Inputs](#inputs)
    - [Examples](#examples)
  - [MegaLinter](#megalinter)
- [Rules](#rules)
- [Flavors](#flavors)
  - [Supported Flavors](#supported-flavors)
  - [Configuring Flavors](#configuring-flavors)
- [Command-line Interface](#command-line-interface)
  - [Commands](#commands)
    - [`check [PATHS...]`](#check-paths)
    - [`check-assets`](#check-assets)
    - [`fmt [PATHS...]`](#fmt-paths)
    - [`init [OPTIONS]`](#init-options)
    - [`import <FILE> [OPTIONS]`](#import-file-options)
    - [`rule [<rule>]`](#rule-rule)
    - [`config [OPTIONS] [COMMAND]`](#config-options-command)
    - [`server [OPTIONS]`](#server-options)
    - [`vscode [OPTIONS]`](#vscode-options)
    - [`completions [SHELL]`](#completions-shell)
    - [`version`](#version)
  - [Global Options](#global-options)
  - [Exit Codes](#exit-codes)
  - [Usage Examples](#usage-examples)
- [LSP](#lsp)
- [Configuration](#configuration)
  - [Configuration Discovery](#configuration-discovery)
  - [Editor Support (JSON Schema)](#editor-support-json-schema)
  - [Global Configuration](#global-configuration)
  - [Markdownlint Migration](#markdownlint-migration)
  - [Inline Configuration](#inline-configuration)
  - [Configuration File Example](#configuration-file-example)
  - [Style Guide Presets](#style-guide-presets)
  - [Initializing Configuration](#initializing-configuration)
  - [Configuration in pyproject.toml](#configuration-in-pyprojecttoml)
  - [Configuration Output](#configuration-output)
    - [Effective Configuration (`rumdl config`)](#effective-configuration-rumdl-config)
    - [Example output](#example-output)
  - [Defaults Only (`rumdl config --defaults`)](#defaults-only-rumdl-config---defaults)
  - [Non-Defaults Only (`rumdl config --no-defaults`)](#non-defaults-only-rumdl-config---no-defaults)
- [Output Style](#output-style)
  - [Output Format](#output-format)
    - [Text Output (Default)](#text-output-default)
    - [JSON Output](#json-output)
- [Stability](#stability)
- [Development](#development)
  - [Prerequisites](#prerequisites)
  - [Building](#building)
  - [Testing](#testing)
  - [JSON Schema Generation](#json-schema-generation)
- [Used By](#used-by)
- [Sponsors](#sponsors)
- [License](#license)

## Installation

Choose the installation method that works best for you:

### Using winget (Windows)

```powershell
winget install --id rvben.rumdl --exact
```

### Using Homebrew (macOS/Linux)

```bash
brew install rumdl
```

### Using Cargo (Rust)

```bash
cargo install rumdl
```

### Using npm

```bash
npm install -g rumdl
```

Or as a dev dependency:

```bash
npm install --save-dev rumdl
```

### Using pip (Python)

```bash
pip install rumdl
```

### Using uv

For faster installation and better dependency management with [uv](https://github.com/astral-sh/uv):

```bash
# Install directly
uv tool install rumdl

# Or run without installing
uvx rumdl check .
```

### Using mise

For dependency management with [mise](https://github.com/jdx/mise). rumdl is in mise's tool registry, so no plugin or backend setup is needed:

```bash
# List available versions
mise ls-remote rumdl

# Install the latest version
mise install rumdl

# Use a specific version for the project
mise use rumdl@0.5.0
```

### Using Nix (macOS/Linux)

```bash
nix-channel --update
nix-env --install --attr nixpkgs.rumdl
```

Alternatively, you can use flakes to run it without installation.

```bash
nix run --extra-experimental-features 'flakes nix-command' nixpkgs/nixpkgs-unstable#rumdl -- --version
```

### Using Termux User Repository (TUR) (Android)

After enabling the TUR repo using

```bash
pkg install tur-repo
```

```bash
pkg install rumdl
```

### Using pacman (Arch Linux)

rumdl is available in the [official Arch Linux repositories](https://archlinux.org/packages/extra/x86_64/rumdl/):

```bash
pacman -S rumdl
```

### Download binary

```bash
# Linux/macOS
curl -LsSf https://github.com/rvben/rumdl/releases/latest/download/rumdl-linux-x86_64.tar.gz | tar xzf - -C /usr/local/bin

# Windows PowerShell
Invoke-WebRequest -Uri "https://github.com/rvben/rumdl/releases/latest/download/rumdl-windows-x86_64.zip" -OutFile "rumdl.zip"
Expand-Archive -Path "rumdl.zip" -DestinationPath "$env:USERPROFILE\.rumdl"
```

### Using Docker

Multi-arch images (amd64, arm64) are published to the GitHub Container Registry on every release. Mount your project at `/data` (the working directory inside the container):

```bash
docker run --rm --user "$(id -u):$(id -g)" -v "$PWD:/data" ghcr.io/rvben/rumdl:latest check .

# Pin a specific version
docker run --rm --user "$(id -u):$(id -g)" -v "$PWD:/data" ghcr.io/rvben/rumdl:0.5.0 check .
```

The image runs as a non-root user by default, so it never writes root-owned files into your project.
Passing `--user` runs rumdl as your own user, which lets the lint cache (`.rumdl_cache`) be written into the mounted project with your ownership; without it the cache is skipped gracefully.
The image contains only the static rumdl binary, so there is no shell to enter; pass rumdl arguments directly.

For environments that need a shell inside the image, such as GitLab CI job containers, use `ghcr.io/rvben/rumdl:alpine` or pin `ghcr.io/rvben/rumdl:0.5.0-alpine`.
It has no rumdl entrypoint; invoke the binary by name:

```bash
docker run --rm -v "$PWD:/data" ghcr.io/rvben/rumdl:alpine rumdl check .
```

```yaml
# .gitlab-ci.yml
lint-markdown:
  image: ghcr.io/rvben/rumdl:alpine
  script:
    - rumdl check .
```

### Editor Plugins

| Editor                              | Install                                                                                          |
| ----------------------------------- | ------------------------------------------------------------------------------------------------ |
| VS Code / Cursor / Windsurf         | `rumdl vscode` or [Marketplace](https://marketplace.visualstudio.com/items?itemName=rvben.rumdl) |
| JetBrains (PyCharm, IntelliJ, etc.) | [JetBrains Marketplace](https://plugins.jetbrains.com/plugin/29943-rumdl)                        |

All plugins provide real-time linting, formatting on save, hover documentation, and automatic configuration discovery.

### Shell Completions

rumdl can generate tab-completion scripts via `rumdl completions [SHELL]`. Supported shells: `bash`, `zsh`, `fish`, `powershell`, `elvish`.

When `SHELL` is omitted, rumdl auto-detects it from `$SHELL`. Run `rumdl completions --list` to see all supported shells.

**Bash** — add to `~/.bashrc`:

```bash
source <(rumdl completions bash)
```

**Zsh** — add to `~/.zshrc`:

```bash
source <(rumdl completions zsh)
```

Or install system-wide for `zsh`:

```bash
rumdl completions zsh > "${fpath[1]}/_rumdl"
```

**Fish** — write the completion file once:

```fish
rumdl completions fish > ~/.config/fish/completions/rumdl.fish
```

**PowerShell** — add to your `$PROFILE`:

```powershell
rumdl completions powershell | Out-String | Invoke-Expression
```

**Elvish** — add to `~/.config/elvish/rc.elv`:

```elvish
eval (rumdl completions elvish | slurp)
```

## Usage

Getting started with rumdl is simple:

```bash
# Lint a single file
rumdl check README.md

# Lint all Markdown files in current directory and subdirectories
rumdl check .

# Format a specific file
rumdl fmt README.md

# Create a default configuration file
rumdl init
```

Common usage examples:

```bash
# Lint with custom configuration
rumdl check --config my-config.toml docs/

# Override config inline without touching any file (Ruff-compatible syntax)
rumdl check --config 'MD013.line-length=120' --config 'MD013.reflow=true' docs/
# See docs/cli-config-overrides.md for the full reference.

# Disable specific rules
rumdl check --disable MD013,MD033 README.md

# Enable only specific rules
rumdl check --enable MD001,MD003 README.md

# Exclude specific files/directories
rumdl check --exclude "node_modules,dist" .

# Include only specific files/directories
rumdl check --include "docs/*.md,README.md" .

# Watch mode for continuous linting
rumdl check --watch docs/

# Combine include and exclude patterns
rumdl check --include "docs/**/*.md" --exclude "docs/temp,docs/drafts" .

# Don't respect gitignore files (note: --respect-gitignore defaults to true)
rumdl check --respect-gitignore=false .

# Disable all exclude patterns from config
rumdl check excluded.md --no-exclude
```

### Stdin/Stdout Formatting

rumdl supports formatting via stdin/stdout, making it ideal for editor integrations and CI pipelines:

```bash
# Format content from stdin and output to stdout
cat README.md | rumdl fmt --silent - > README_formatted.md
# Alternative: cat README.md | rumdl fmt --silent --stdin > README_formatted.md

# Use in a pipeline
echo "# Title   " | rumdl fmt --silent -
# Output: # Title

# Format clipboard content (macOS example)
pbpaste | rumdl fmt --silent - | pbcopy

# Provide filename context for better error messages (useful for editor integrations)
cat README.md | rumdl check - --stdin-filename README.md

# Check two in-memory documents in one process (the stream must end in NUL)
printf 'docs/a.md\0# A\n\0docs/b.md\0# B\n\0' | rumdl check --stdin-batch
```

Use `--silent` whenever stdout should contain only formatted Markdown. Plain `rumdl fmt -` may also emit remaining diagnostics.

### Editor Integration

For editor integration, use stdin/stdout mode with the `--silent` flag when you want pure formatted output on stdout.
Use `--quiet` if you still want diagnostics but want to suppress summary lines:

```bash
# Format selection in editor (example for vim)
:'<,'>!rumdl fmt - --silent

# Format entire buffer
:%!rumdl fmt - --silent
```

## Pre-commit Integration

You can use `rumdl` as a pre-commit hook to check and format your Markdown files.

The recommended way is to use the official pre-commit hook repository:

[rumdl-pre-commit repository](https://github.com/rvben/rumdl-pre-commit)

Add the following to your `.pre-commit-config.yaml`:

```yaml
repos:
  - repo: https://github.com/rvben/rumdl-pre-commit
    rev: v0.5.0
    hooks:
      - id: rumdl      # Lint only; add args [--fix] to auto-fix
      - id: rumdl-fmt  # Applies fixes in place, exits 0 on violations
```

Two hooks are available:

- **`rumdl`** - Lints files and exits 1 if violations are found; non-destructive by default (recommended as the primary hook)
- **`rumdl-fmt`** - Formats files in place and exits 0 whether or not violations remain; relies on pre-commit's file-change detection

Both `rumdl fmt` and `rumdl check --fix` apply every enabled rule's fixes. Most only change whitespace or style, but some
change how the document renders, for example by turning `#Title` into a heading or joining two adjacent lists. Review the
diff, or disable the rules whose fixes you do not want.

The hook split mirrors `ruff` + `ruff-format`: the linter hook reports by default and never rewrites your files unless you opt in. To auto-fix violations in place, add `args: [--fix]`:

```yaml
repos:
  - repo: https://github.com/rvben/rumdl-pre-commit
    rev: v0.5.0
    hooks:
      - id: rumdl
        args: [--fix]  # Auto-fix violations in place
```

When you run `pre-commit install` or `pre-commit run`, pre-commit will automatically install `rumdl` in an isolated Python environment using pip. You do **not** need to install rumdl manually.

### Excluding Files in Pre-commit

By default, when pre-commit explicitly passes files to rumdl, the exclude patterns defined in your `.rumdl.toml` configuration file are respected.

However, for pre-commit workflows where you want to include all files, even when they're excluded in the config, you can use the `--no-exclude` flag in your pre-commit config, e.g.:

```yaml
repos:
  - repo: https://github.com/rvben/rumdl-pre-commit
    rev: v0.5.0
    hooks:
      - id: rumdl
        args: [--no-exclude]  # Disable all exclude patterns
```

## CI/CD Integration

### GitHub Actions

We have a companion Action you can use to integrate rumdl directly in your workflow:

```yaml
jobs:
  rumdl-check:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v6
      - uses: rvben/rumdl@v0
```

The `v0` tag always points to the latest stable release, following GitHub Actions conventions.

The action always adds rumdl to `PATH`, so any later step in the same job can
call `rumdl` directly.

#### Inputs

| Input           | Description                                             | Default        |
| --------------- | ------------------------------------------------------- | -------------- |
| `version`       | Version of rumdl to install                             | latest         |
| `command`       | `check`, `fmt-check`, or `fmt`                          | `check`        |
| `path`          | Path(s) to lint, space-separated                        | workspace root |
| `config`        | Path to config file                                     | auto-detected  |
| `report-type`   | Output format: `logs` or `annotations`                  | `logs`         |
| `fail-on-error` | Fail the workflow when violations are found             | `true`         |
| `output-file`   | Also write the results to this file                     | none           |
| `args`          | Extra CLI arguments passed to the selected command      | none           |
| `install-only`  | Install rumdl and skip linting; ignores the lint inputs | `false`        |

#### Outputs

| Output          | Description                                  |
| --------------- | -------------------------------------------- |
| `rumdl-version` | Version of rumdl that was installed          |
| `rumdl-path`    | Absolute path to the installed rumdl binary  |

#### Examples

**Lint specific directory with pinned version:**

```yaml
- uses: rvben/rumdl@v0
  with:
    version: "0.5.0"
    path: docs/
```

**Use custom config and show annotations in PR:**

```yaml
- uses: rvben/rumdl@v0
  with:
    config: .rumdl.toml
    report-type: annotations
```

**Fail the build when files are not formatted:**

```yaml
- uses: rvben/rumdl@v0
  with:
    command: fmt-check
```

**Install only, then drive rumdl yourself:**

```yaml
- uses: rvben/rumdl@v0
  with:
    install-only: true
- run: make lint
```

`command` selects what the action runs. `check` lints. `fmt-check` runs
`rumdl fmt --check`: it prints a diff of what would be reformatted and fails the
workflow if anything would change, without touching the files. `fmt` runs
`rumdl fmt`, which rewrites the files in the workspace and succeeds; pair it with
a step that commits or uploads the result, since nothing else preserves it.

The `annotations` report type displays issues directly in the PR's "Files changed" tab with error/warning severity levels and precise locations.
The action ref (`rvben/rumdl@v0`) selects the GitHub Action version, while the optional `version` input pins the `rumdl` CLI version installed inside the workflow.

### MegaLinter

rumdl is also embedded out of the box in [MegaLinter](https://megalinter.io/), an open-source linters aggregator for CI. See its
[rumdl documentation page](https://megalinter.io/latest/descriptors/markdown_rumdl/) for setup details.

## Rules

rumdl implements <!-- RULE_COUNT -->96<!-- /RULE_COUNT --> lint rules for Markdown files. Here are some key rule categories:

| Category       | Description                              | Example Rules       |
| -------------- | ---------------------------------------- | ------------------- |
| **Headings**   | Proper heading structure and formatting  | MD001, MD002, MD003 |
| **Lists**      | Consistent list formatting and structure | MD004, MD005, MD007 |
| **Whitespace** | Proper spacing and line length           | MD009, MD010, MD012 |
| **Code**       | Code block formatting and language tags  | MD040, MD046, MD048 |
| **Links**      | Proper link and reference formatting     | MD034, MD039, MD042 |
| **Images**     | Image alt text and references            | MD045, MD052        |
| **Style**      | Consistent style across document         | MD031, MD032, MD035 |

For a complete list of rules and their descriptions, see our [documentation](https://rumdl.dev/rules/) or run:

```bash
rumdl rule
```

## Flavors

rumdl supports multiple Markdown flavors to accommodate different documentation systems. Each flavor adjusts rule behavior for syntax specific to that system, reducing false positives.

### Supported Flavors

| Flavor                                       | Use Case                           | Key Features                                        |
| -------------------------------------------- | ---------------------------------- | --------------------------------------------------- |
| [standard](docs/flavors/standard.md)         | Default Markdown                   | CommonMark + GFM extensions (tables, task lists)    |
| [gfm](docs/flavors/gfm.md)                   | GitHub Flavored Markdown           | Extended autolinks, security-sensitive HTML         |
| [mkdocs](docs/flavors/mkdocs.md)             | MkDocs / Material for MkDocs       | Admonitions, content tabs, mkdocstrings             |
| [mdx](docs/flavors/mdx.md)                   | MDX (JSX in Markdown)              | JSX components, ESM imports, expressions            |
| [quarto](docs/flavors/quarto.md)             | Quarto / RMarkdown                 | Citations, shortcodes, executable code blocks       |
| [pandoc](docs/flavors/pandoc.md)             | Pandoc Markdown                    | Fenced divs, attribute lists, citations, math       |
| [obsidian](docs/flavors/obsidian.md)         | Obsidian                           | Tag syntax (#tagname treated as tags, not headings) |
| [kramdown](docs/flavors/kramdown.md)         | Jekyll / kramdown                  | IALs, ALDs, extension blocks                        |
| [azure_devops](docs/flavors/azure_devops.md) | Azure DevOps Wiki                  | Colon code fences (:::lang ... :::)                 |
| [myst](docs/flavors/myst.md)                 | MyST / Jupyter Book / Sphinx       | Directives, roles, `%` comments                     |
| [hugo](docs/flavors/hugo.md)                 | Hugo / Goldmark                    | Block attribute lists                               |
| [mdg](docs/flavors/mdg.md)                   | Markdown with Gherkin              | Gherkin-safe headings, tags, Doc Strings, tables    |
| [gh-aw](docs/flavors/gh-aw.md)               | GitHub Agentic Workflows (preview) | Runtime imports and conditional directives          |

### Configuring Flavors

Set a global flavor in your configuration:

```toml
[global]
flavor = "mkdocs"
```

Or configure per-file patterns:

```toml
[per-file-flavor]
"docs/**/*.md" = "mkdocs"
"**/*.mdx" = "mdx"
"**/*.qmd" = "quarto"
".github/workflows/**/*.md" = "gh-aw"
```

When no flavor is configured, rumdl auto-detects from the file name: `.mdx` → mdx, `.qmd`/`.Rmd` → quarto, `.kramdown` → kramdown, and `.md` → standard.
A name ending in `.feature.md` matches that compound suffix before the plain `.md` rule, so those files are linted as mdg.

For complete flavor documentation, see the [Flavors Guide](docs/flavors.md).

## Command-line Interface

```bash
rumdl <command> [options] [file or directory...]
```

### Commands

#### `check [PATHS...]`

Lint Markdown files and print warnings/errors (main subcommand)

**Arguments:**

- `[PATHS...]`: Files or directories to lint. If provided, these paths take precedence over include patterns

**Options:**

- `-f, --fix`: Automatically fix issues where possible
- `--diff`: Show diff of what would be fixed instead of fixing files
- `-w, --watch`: Run in watch mode by re-running whenever files change
- `-d, --disable <rules>`: Disable specific rules (comma-separated)
- `-e, --enable <rules>`: Enable only specific rules (comma-separated)
- `--exclude <patterns>` replaces configured exclusions with comma-separated glob patterns.
- `--extend-exclude <patterns>` adds patterns to the configured exclusions or to `--exclude`.
- `--include <patterns>`: Include only specific files or directories (comma-separated glob patterns)
- `--respect-gitignore`: Respect .gitignore, .ignore and git exclude files when scanning directories (.markdownlintignore always applies; neither applies to explicitly named files)
- `--no-exclude` disables both configured and command-line exclude patterns.
- `-v, --verbose`: Show detailed output
- `--profile`: Show profiling information
- `--statistics`: Show rule violation statistics summary
- `-q, --quiet`: Print diagnostics, but suppress summary lines
- `--output-format <format>`: Output format for diagnostics
- `--allow-code-block-tools`: Permit external code-block commands for this run (trusted projects only)
- `--no-code-block-tools`: Skip configured code-block tools while checking the outer Markdown
- `--only-code-block-tools`: Run configured code-block tools without checking the outer Markdown
- `--stdin`: Read from stdin instead of files
- `--stdin-batch`: Read repeated UTF-8 `path\0content\0` pairs from stdin
- `--stdin-batch-closed-world`: Resolve relative links only within the supplied batch
- `--stdin-batch-targets <FILE>`: Read NUL-terminated paths that exist as link targets but are not linted

#### `check-assets`

Scan a documentation directory for unreferenced assets. Exclude assets used by
templates or CSS with globs relative to that directory.

```bash
rumdl check-assets docs --exclude 'overrides/**' --exclude 'stylesheets/**'
```

Markdown in excluded directories still supplies references. For separate
source and asset directories, use `--root`, `--source`, and `--assets`.
See [the asset scan documentation](docs/check-assets.md) for examples and JSON output.

#### `fmt [PATHS...]`

Format Markdown files and apply fixes. Unlike `check --fix`, `fmt` keeps formatter-style exit codes and exits 0 after successful formatting, making it ideal for editor integration.

**Arguments:**

- `[PATHS...]`: Files or directories to format. If provided, these paths take precedence over include patterns

**Options:**

All the same options as `check` are available (except `--fix` which is always enabled), including:

- `--stdin`: Format content from stdin and output to stdout
- `--allow-code-block-tools`: Permit external code-block commands for this run (trusted projects only)
- `--no-code-block-tools`: Format the outer Markdown without running configured code-block tools
- `--only-code-block-tools`: Format configured fenced blocks without formatting the outer Markdown
- `-d, --disable <rules>`: Disable specific rules during formatting
- `-e, --enable <rules>`: Format using only specific rules
- `--include`, `--exclude`, `--extend-exclude` and `--no-exclude` control which files to format.
- `-q, --quiet`: Print diagnostics, but suppress summary lines
- `-s, --silent`: Suppress diagnostics and summaries for pure formatter output

**Examples:**

```bash
# Format all Markdown files in current directory
rumdl fmt

# Format specific file
rumdl fmt README.md

# Format from stdin (using dash syntax)
cat README.md | rumdl fmt --silent - > formatted.md
# Alternative: cat README.md | rumdl fmt --silent --stdin > formatted.md
```

#### `init [OPTIONS]`

Create a default configuration file in the current directory

**Options:**

- `--pyproject`: Generate configuration for `pyproject.toml` instead of `.rumdl.toml`

#### `import <FILE> [OPTIONS]`

Import and convert markdownlint configuration files to rumdl format

**Arguments:**

- `<FILE>`: Path to markdownlint config file (JSON/JSONC/YAML)

**Options:**

- `-o, --output <path>`: Output file path (default: `.rumdl.toml`)
- `--format <format>`: Output format: `toml` or `json` (default: `toml`)
- `--dry-run`: Show converted config without writing to file

#### `rule [<rule>]`

Show information about a rule or list all rules

**Arguments:**

- `[rule]`: Rule name or ID (optional). If provided, shows details for that rule. If omitted, lists all available rules

**Useful options:**

- `--list-categories`: List available rule categories and exit
- `--category <name>`: Filter rules by category when listing
- `--output-format <format>`: Emit structured output such as `json` or `json-lines`
- `--explain`: Include the Markdown page for a single rule or for each result in `json` and `json-lines` output

#### `config [OPTIONS] [COMMAND]`

Show configuration or query a specific key

**Options:**

- `--defaults`: Show only the default configuration values
- `--no-defaults`: Show only non-default configuration values (exclude defaults)
- `--output <format>`: Output format (e.g. `toml`, `json`)

**Subcommands:**

- `get <key>`: Query a specific config key (e.g. `global.exclude` or `MD013.line_length`)
- `file`: Show the absolute path of the configuration file that was loaded

#### `server [OPTIONS]`

Start the Language Server Protocol server for editor integration

**Options:**

- `--port <PORT>`: TCP port to listen on (for debugging)
- `-v, --verbose`: Enable verbose logging

#### `vscode [OPTIONS]`

Install the rumdl VS Code extension

**Options:**

- `--force`: Force reinstall even if already installed
- `--update`: Update to the latest version (only if newer version is available)
- `--status`: Show installation status without installing

#### `completions [SHELL]`

Print a shell completion script for `rumdl` to stdout. See [Shell Completions](#shell-completions) for installation snippets.

**Arguments:**

- `[SHELL]`: One of `bash`, `zsh`, `fish`, `powershell`, `elvish`. Auto-detected from `$SHELL` when omitted.

**Options:**

- `-l, --list`: List available shells and exit

#### `version`

Show version information

### Global Options

These options are available for all commands:

- `--color <mode>`: Control colored output: `auto` (default), `always`, `never`
- `--config <file>`: Path to configuration file
- `--no-config`: Ignore all configuration files and use built-in defaults
- `--isolated`: Hidden compatibility alias for `--no-config`

### Exit Codes

- `0`: Success (no violations found, or all violations were fixed)
- `1`: Violations found (or remain after `--fix`)
- `2`: Tool error

**Note:** `rumdl fmt` exits 0 on successful formatting (even if unfixable violations remain), making it compatible with editor integrations. `rumdl check --fix` exits 0 if all violations are fixed, or
1 if violations remain after fixing (useful for pre-commit hooks and CI/CD).

### Usage Examples

```bash
# Lint all Markdown files in the current directory
rumdl check .

# Format files (exits 0 on success, even if unfixable violations remain)
rumdl fmt .

# Auto-fix and report unfixable violations (exits 0 if all fixed, 1 if violations remain)
rumdl check --fix .

# Preview what would be fixed without modifying files
rumdl check --diff .

# Create a default configuration file
rumdl init

# Create or update a pyproject.toml file with rumdl configuration
rumdl init --pyproject

# Import a markdownlint config file
rumdl import .markdownlint.json

# Convert markdownlint config to JSON format
rumdl import .markdownlint.yaml --output rumdl-config.json

# Preview conversion without writing file
rumdl import --dry-run .markdownlint.json

# Show information about a specific rule
rumdl rule MD013

# List all available rules
rumdl rule

# Query a specific config key
rumdl config get global.exclude

# Read the built-in line length as a JSON number
rumdl config --defaults --output json get MD013.line-length

# Show the path of the loaded configuration file
rumdl config file

# Show where rumdl looked for configuration and why it picked that file
rumdl config file --explain

# Show configuration as JSON instead of the default format
rumdl config --output json

# Show only non-default configuration values
rumdl config --no-defaults

# Lint content from stdin
echo "# My Heading" | rumdl check --stdin

# Get JSON output for integration with other tools
rumdl check --output-format json README.md

# Show statistics summary of rule violations
rumdl check --statistics .

# Disable colors in output
rumdl check --color never README.md

# Use built-in defaults, ignoring all config files
rumdl check --no-config README.md

# Show version information
rumdl version
```

## LSP

rumdl is also available as an LSP server for editor integration.

For editors that support generic LSP configuration, the minimal stdio setup is:

```toml
command = ["rumdl", "server"]
```

For editor-specific information on setting up the LSP, refer to our [LSP documentation](https://rumdl.dev/lsp/)

## Configuration

rumdl can be configured in several ways:

1. Using a `.rumdl.toml` or `rumdl.toml` file in your project directory or parent directories
2. Using a `<project>/.config/rumdl.toml` file (following the [config-dir convention](https://github.com/pi0/config-dir))
3. Using the `[tool.rumdl]` section in your project's `pyproject.toml` file (for Python projects)
4. Using command-line arguments
5. Using a **global user config** at `~/.config/rumdl/rumdl.toml` or a home-directory dotfile at `~/.rumdl.toml` (see [Global Configuration](#global-configuration) below)
6. **Automatic markdownlint compatibility**: rumdl automatically discovers and loads existing markdownlint config files (`.markdownlint.json`, `.markdownlint.yaml`, etc.)

### Configuration Discovery

rumdl automatically searches for configuration files by traversing up the directory tree from the current working directory, similar to tools like `git` , `ruff` , and `eslint` . This means you can
run rumdl from any subdirectory of your project and it will find the configuration file at the project root.

The search follows these rules:

- Searches upward for `.rumdl.toml`, `rumdl.toml`, `<dir>/.config/rumdl.toml`, or `pyproject.toml` (with `[tool.rumdl]` section)
- Precedence order: `.rumdl.toml` > `rumdl.toml` > `<dir>/.config/rumdl.toml` > `pyproject.toml`
- Stops at the first configuration file found
- Warns when more than one of these files exists in the same directory, so you can tell which is winning (`rumdl config file` prints the loaded config's path)
- Stops searching when it encounters a `.git` directory (project boundary)
- Maximum traversal depth of 100 directories
- Falls back to markdownlint config files (`.markdownlint.yaml`, etc.) using the same upward traversal
- Falls back to user configuration if no project configuration is found (see Global Configuration below)

#### Per-Directory Configuration

When running `rumdl check .` from the project root, rumdl resolves configuration
on a **per-directory** basis. Files in subdirectories with their own `.rumdl.toml`
use that config instead of the root config. This matches the behavior of
[Ruff](https://docs.astral.sh/ruff/) and
[markdownlint-cli2](https://github.com/DavidAnson/markdownlint-cli2).

Subdirectory configs are **standalone** by default. Use `extends` to inherit from a parent config:

```toml
# docs/.rumdl.toml — inherits root config, overrides line-length
extends = "../.rumdl.toml"

[global]
line-length = 120
```

`extends` paths support `~/`, absolute, and relative paths, plus `$VAR` / `${VAR}`
environment-variable expansion (e.g. `extends = "$GEM_PATH/gems/my-style/.rumdl.toml"`)
for a base config delivered at a machine-dependent location. See
[Config inheritance](docs/global-settings.md#extends) for details.

Per-directory resolution is disabled when `--config` or `--no-config` is used (`--isolated` is still accepted as a compatibility alias).

To disable all configuration discovery and use only built-in defaults, use the `--no-config` flag:

```bash
# Use discovered configuration (default behavior)
rumdl check .

# Ignore all configuration files
rumdl check --no-config .
```

### Editor Support (JSON Schema)

rumdl provides a JSON Schema for `.rumdl.toml` configuration files, enabling autocomplete, validation, and inline documentation in supported editors like VS Code, IntelliJ IDEA, and others.

The schema is available at `https://raw.githubusercontent.com/rvben/rumdl/main/rumdl.schema.json`.

**Automatic Setup (via SchemaStore):**

The schema is registered with [SchemaStore](https://www.schemastore.org/), so editors with TOML support will automatically provide autocomplete and validation for `.rumdl.toml` and `rumdl.toml` files.

**VS Code:** Install the "Even Better TOML" extension - schema association is automatic.

**Schema directive:**

A `.rumdl.toml` created by `rumdl init` starts with a `#:schema` comment naming this schema. Tools that read the directive, such as `taplo lint`, validate the file without further setup.

Add the same line to the top of an existing config to get the same result:

```toml
#:schema https://raw.githubusercontent.com/rvben/rumdl/main/rumdl.schema.json
```

**Manual Schema Association:**

If your editor doesn't support SchemaStore, associate this schema URL with `.rumdl.toml` or `rumdl.toml` in the editor's TOML schema settings:

`https://raw.githubusercontent.com/rvben/rumdl/main/rumdl.schema.json`

### Global Configuration

When no project configuration is found, rumdl looks for a user-level configuration file in these locations, in this order (the first file found wins; run `rumdl config file --explain` to see exactly
where rumdl looked):

**1. Platform user-config directory** (preferred):

- **Linux/macOS**: `~/.config/rumdl/` (respects `XDG_CONFIG_HOME` if set)
- **Windows**: `%APPDATA%\rumdl\`

Files checked (in order): `.rumdl.toml`, `rumdl.toml`, `pyproject.toml` (must contain `[tool.rumdl]` section).

**2. Windows only: `~\.config\rumdl\`** (same file names, same order). On Windows `~` is `HOME` when it is a native Windows path (not an MSYS-style `/c/Users/...` one), otherwise your user profile
directory.

**3. Home-directory dotfile** (fallback):

If nothing is found above, rumdl also checks for `~/.rumdl.toml`, then `~/rumdl.toml`. This honors the classic Unix dotfile convention used by tools like `git` and `npm`.

**4. Windows only: the profile fallback.** When `HOME` names a different directory than your user profile, the same
locations under the profile directory (`%USERPROFILE%\.config\rumdl\`, then `%USERPROFILE%\.rumdl.toml`, then
`%USERPROFILE%\rumdl.toml`) are checked last, so a config found there before `HOME` was honored keeps applying. The project search
does not climb into that profile directory either, so its dotfile is never mistaken for a project config.

This allows you to set personal preferences that apply to all projects without local configuration.

**Example:** Create `~/.config/rumdl/rumdl.toml` (preferred) or `~/.rumdl.toml`:

```toml
[global]
line-length = 100
disable = ["MD013", "MD041"]

[MD007]
indent = 2
```

**Note:** User configuration is only used when no project configuration exists.
Project configurations always take precedence. When both a platform user-config
file and a home-directory dotfile exist, the platform user-config file wins.

### Markdownlint Migration

rumdl provides seamless compatibility with existing markdownlint configurations:

**Automatic Discovery**: rumdl automatically detects and loads markdownlint config files by traversing up the directory tree (just like `.rumdl.toml`):

- `.markdownlint.json` / `.markdownlint.jsonc`
- `.markdownlint.yaml` / `.markdownlint.yml`
- `markdownlint.json` / `markdownlint.yaml`

This means you can place a `.markdownlint.yaml` at your project root and run rumdl from any subdirectory - it will find and use the config automatically.

**Explicit Import**: Convert markdownlint configs to rumdl format:

```bash
# Convert to .rumdl.toml
rumdl import .markdownlint.json

# Convert to JSON format
rumdl import .markdownlint.yaml --output config.json

# Preview conversion
rumdl import --dry-run .markdownlint.json
```

For comprehensive documentation on global settings (file selection, rule enablement, etc.), see our [Global Settings Reference](docs/global-settings.md).

### Inline Configuration

rumdl supports inline HTML comments to disable or configure rules for specific sections of your Markdown files. This is useful for making exceptions without changing global configuration:

```markdown
<!-- rumdl-disable MD013 -->
This line can be as long as needed without triggering the line length rule.
<!-- rumdl-enable MD013 -->
```

Note: `markdownlint-disable`/`markdownlint-enable` comments are also supported for compatibility with existing markdownlint configurations.

For complete documentation on inline configuration options, see our [Inline Configuration Reference](docs/inline-configuration.md).

### Configuration File Example

Here's an example `.rumdl.toml` configuration file:

```toml
[global]
line-length = 100
exclude = ["node_modules", "build", "dist"]
respect-gitignore = true
flavor = "mkdocs"  # Use MkDocs flavor (see Flavors section)
disable = ["MD013", "MD033"]

# Per-file flavor overrides
[per-file-flavor]
"**/*.mdx" = "mdx"

# Disable specific rules for specific files
[per-file-ignores]
"README.md" = ["MD033"]  # Allow HTML in README
"SUMMARY.md" = ["MD025"]  # Allow multiple H1 in table of contents
"docs/api/**/*.md" = ["MD013", "MD041"]  # Relax rules for generated docs

# Configure individual rules
[MD007]
indent = 2

[MD013]
line-length = 100
code-blocks = false
tables = false
reflow = true  # Enable automatic line wrapping (required for --fix)

[MD025]
level = 1
front-matter-title = "title"

[MD044]
names = ["rumdl", "Markdown", "GitHub"]

[MD048]
code-fence-style = "backtick"

# External code block tools also require --allow-code-block-tools on the command line
[code-block-tools]
enabled = true
normalize-language = "linguist"
on-error = "warn"
timeout = 30000

[code-block-tools.language-aliases]
py = "python"
bash = "shell"

[code-block-tools.languages.python]
lint = ["ruff:check"]
format = ["ruff:format"]
```

### Using `.editorconfig`

Set `editorconfig = true` to let the `.editorconfig` files in your project supply
settings that your rumdl config does not:

```toml
[global]
editorconfig = true
```

`max_line_length` becomes rumdl's `line-length` and `indent_size` becomes MD007's
`indent`. Anything your rumdl config sets wins, and properties are resolved per
file so section globs and nested `.editorconfig` files apply as written.
Properties rumdl cannot act on (`indent_style = tab`, for instance) are reported
once, naming the rule that contradicts them. See
[`editorconfig`](docs/global-settings.md#editorconfig) for the full mapping.

### Style Guide Presets

Ready-to-use configurations for popular style guides are available in the [`examples/`](examples/) directory:

- **[Google Style](examples/google-style.rumdl.toml)** - Google's Markdown style guide
- **[Prettier-compatible](examples/prettier-compatible.rumdl.toml)** - Aligns with Prettier's markdown formatting

Copy one to your project as `.rumdl.toml` to use it.

### Initializing Configuration

To create a configuration file, use the `init` command:

```bash
# Create a .rumdl.toml file (for any project)
rumdl init

# Create or update a pyproject.toml file with rumdl configuration (for Python projects)
rumdl init --pyproject

# Append to an existing pyproject.toml without being asked (scripts, CI)
rumdl init --pyproject --yes
```

Run from a script, `init` never offers to install an editor extension, and
appending to an existing `pyproject.toml` needs `--yes` (or a `y` on stdin).

### Configuration in pyproject.toml

For Python projects, you can include rumdl configuration in your `pyproject.toml` file, keeping all project configuration in one place. Example:

```toml
[tool.rumdl]
# Global options at root level
line-length = 100
disable = ["MD033"]
include = ["docs/*.md", "README.md"]
exclude = [".git", "node_modules"]
respect-gitignore = true

# Rule-specific configuration
[tool.rumdl.MD013]
code_blocks = false
tables = false

[tool.rumdl.MD044]
names = ["rumdl", "Markdown", "GitHub"]
```

Both kebab-case (`line-length`, `respect-gitignore`) and snake_case (`line_length`, `respect_gitignore`) formats are supported for compatibility with different Python tooling conventions.

### Configuration Output

#### Effective Configuration (`rumdl config`)

The `rumdl config` command prints the **full effective configuration** (defaults + all overrides), showing every key and its value, annotated with the source of each value. The output is colorized and
the `[from ...]` annotation is globally aligned for easy scanning.

#### Example output

```text
[global]
  enable             = []                             [from default]
  disable            = ["MD033"]                      [from .rumdl.toml]
  include            = ["README.md"]                  [from .rumdl.toml]
  respect_gitignore  = true                           [from .rumdl.toml]

[MD013]
  line_length        = 200                            [from .rumdl.toml]
  code_blocks        = true                           [from .rumdl.toml]
  ...
```

- ** Keys** are cyan, **values** are yellow, and the `[from ...]` annotation is colored by source:
  - Green: CLI
  - Blue: `.rumdl.toml`
  - Magenta: `pyproject.toml`
  - Yellow: default
- The `[from ...]` column is aligned across all sections.

### Defaults Only (`rumdl config --defaults`)

The `rumdl config --defaults` command shows built-in defaults. Use `rumdl config --defaults --output toml` for a configuration you can copy. This output omits `enable` so rumdl uses the default
rule set. An explicit `enable = []` starts with an empty rule set. This excerpt shows some global and MD013 defaults.

```toml
[global]
disable = []
exclude = []
include = []
respect-gitignore = true

[MD013]
line-length = 80
code-blocks = true
```

### Non-Defaults Only (`rumdl config --no-defaults`)

`rumdl config --no-defaults` shows explicitly configured settings. This includes
values set to their built-in defaults, such as `flavor = "standard"`. Use
`--output toml` or `--output json` to export those settings without the source
annotations. The `code-block-tools` section is tracked and exported as a unit.

**Example:**

```bash
$ rumdl config --no-defaults
[global]
disable = ["MD013"]                    [from project config]
line_length = 100                      [from pyproject.toml]

[MD004]
style = "asterisk"                     [from project config]
```

This helps you quickly identify what customizations you've made to the default configuration.

## Output Style

rumdl produces clean, colorized output similar to modern linting tools:

```text
README.md:5:10: [MD037] Spaces inside emphasis markers: "* incorrect *"
README.md:7:81: [MD013] Line length 97 exceeds 80 characters
README.md:9:1: [MD032] List should be followed by blank line [*]
README.md:9:2: [MD010] Found tab for alignment, use spaces instead [*]
README.md:10:1: [MD022] Expected 1 blank line above heading [*]

Issues: Found 5 issues in 1 file (54ms)
Run `rumdl fmt` to automatically fix 3 of the 5 issues
```

When running with `--fix`, rumdl shows which issues were fixed:

```text
README.md:5:10: [MD037] Spaces inside emphasis markers: "* incorrect *"
README.md:7:81: [MD013] Line length 97 exceeds 80 characters
README.md:9:1: [MD032] List should be followed by blank line [fixed]
README.md:9:2: [MD010] Found tab for alignment, use spaces instead [fixed]
README.md:10:1: [MD022] Expected 1 blank line above heading [fixed]

Fixed: 3/5 issues in 1 file (58ms)
```

For a more detailed view, use the `--verbose` option, which also lists the
enabled rules and each file as it is processed:

```text
Processing file: CONTRIBUTING.md
Processing file: README.md
README.md:5:10: [MD037] Spaces inside emphasis markers: "* incorrect *"
README.md:7:81: [MD013] Line length 97 exceeds 80 characters
README.md:9:1: [MD032] List should be followed by blank line [*]
README.md:9:2: [MD010] Found tab for alignment, use spaces instead [*]
README.md:10:1: [MD022] Expected 1 blank line above heading [*]

Issues: Found 5 issues in 1/2 files (47ms)
Run `rumdl fmt` to automatically fix 3 of the 5 issues
```

### Output Format

#### Text Output (Default)

rumdl uses a consistent output format for all issues:

```text
{file}:{line}:{column}: [{rule_id}] {message} [{fix_indicator}]
```

The output is colorized by default:

- Filenames appear in blue and underlined
- Line and column numbers appear in cyan
- Rule IDs appear in yellow
- Error messages appear in white
- Fixable issues are marked with `[*]` in green
- Fixed issues are marked with `[fixed]` in green

#### JSON Output

For integration with other tools and automation, use `--output-format json`:

```bash
rumdl check --output-format json README.md
```

This produces a flat JSON array of warning objects, one per issue. Fixable issues
include a `fix` object with the byte `range` to replace and the `replacement` text:

```json
[
  {
    "file": "README.md",
    "line": 12,
    "column": 1,
    "rule": "MD022",
    "message": "Headings should be surrounded by blank lines",
    "severity": "warning",
    "fixable": true,
    "fix": {
      "range": { "start": 142, "end": 142 },
      "replacement": "\n"
    }
  }
]
```

## Stability

rumdl is currently **Beta** while its compatibility policy and 1.0 exit criteria are formalized. The core CLI, configuration model, and rule set are already intended for production use.

See [Stability and Compatibility](docs/stability.md) for the compatibility guarantees, versioning, deprecation, and MSRV policies, and a dateless checklist of what remains before 1.0.

If a release breaks something documented as stable, that is a bug.

## Development

### Prerequisites

- Rust 1.98 or higher
- Make (for development commands)

### Building

```bash
make build
```

#### Building for WebAssembly / WASI

The CLI can be compiled for WASI (e.g. to run under [wasmtime](https://wasmtime.dev/))
using the `wasi` feature, which excludes the host-only language server, jemalloc,
and tokio stack:

```bash
rustup target add wasm32-wasip1-threads
cargo build --target wasm32-wasip1-threads --no-default-features --features wasi
# Or simply: make build-wasi
```

WASI cannot preserve host file permissions during replacement. Use
`rumdl fmt -` for stdin or `rumdl fmt --diff PATH` to preview changes.
In-place fixes that would replace a file exit with code 2.

The browser/npm package uses a separate `wasm` feature (via `wasm-bindgen`)
targeting `wasm32-unknown-unknown`:

```bash
make build-wasm
# Equivalent to: wasm-pack build --target web --no-default-features --features wasm
```

Always pass `--no-default-features` for wasm targets: the default `native`
feature pulls in tokio and the language server, neither of which builds for wasm.
Both wasm builds are exercised on every push in CI (`make build-wasi` /
`make build-wasm`).

### Testing

```bash
make test
```

### JSON Schema Generation

If you modify the configuration structures in `src/config/`, regenerate the JSON schema:

```bash
# Generate/update the schema
make schema
# Or: rumdl schema generate

# Check if schema is up-to-date (useful in CI)
make check-schema
# Or: rumdl schema check

# Print schema to stdout
rumdl schema print
```

The schema is automatically generated from the Rust types using `schemars` and should be kept in sync with the configuration structures.

## Used By

rumdl is used by these notable open source projects:

| Project                                                                                                                   | Stars                                                                                                             |
| ------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------- |
| [aio-libs/aiobotocore](https://github.com/aio-libs/aiobotocore)                                                           | ![stars](https://img.shields.io/github/stars/aio-libs/aiobotocore?style=flat-square)                              |
| [apache/lucene](https://github.com/apache/lucene)                                                                         | ![stars](https://img.shields.io/github/stars/apache/lucene?style=flat-square)                                     |
| [beeware/beeware.github.io](https://github.com/beeware/beeware.github.io)                                                 | ![stars](https://img.shields.io/github/stars/beeware/beeware.github.io?style=flat-square)                         |
| [beeware/briefcase](https://github.com/beeware/briefcase)                                                                 | ![stars](https://img.shields.io/github/stars/beeware/briefcase?style=flat-square)                                 |
| [beeware/toga](https://github.com/beeware/toga)                                                                           | ![stars](https://img.shields.io/github/stars/beeware/toga?style=flat-square)                                      |
| [BrowserWorks/waterfox](https://github.com/BrowserWorks/waterfox)                                                         | ![stars](https://img.shields.io/github/stars/BrowserWorks/waterfox?style=flat-square)                             |
| [callowayproject/bump-my-version](https://github.com/callowayproject/bump-my-version)                                     | ![stars](https://img.shields.io/github/stars/callowayproject/bump-my-version?style=flat-square)                   |
| [carbon-language/carbon-lang](https://github.com/carbon-language/carbon-lang)                                             | ![stars](https://img.shields.io/github/stars/carbon-language/carbon-lang?style=flat-square)                       |
| [chrisgrieser/nvim-scissors](https://github.com/chrisgrieser/nvim-scissors)                                               | ![stars](https://img.shields.io/github/stars/chrisgrieser/nvim-scissors?style=flat-square)                        |
| [chrisgrieser/nvim-spider](https://github.com/chrisgrieser/nvim-spider)                                                   | ![stars](https://img.shields.io/github/stars/chrisgrieser/nvim-spider?style=flat-square)                          |
| [chrisgrieser/nvim-various-textobjs](https://github.com/chrisgrieser/nvim-various-textobjs)                               | ![stars](https://img.shields.io/github/stars/chrisgrieser/nvim-various-textobjs?style=flat-square)                |
| [chrisgrieser/shimmering-focus](https://github.com/chrisgrieser/shimmering-focus)                                         | ![stars](https://img.shields.io/github/stars/chrisgrieser/shimmering-focus?style=flat-square)                     |
| [chrisgrieser/shimmering-obsidian](https://github.com/chrisgrieser/shimmering-obsidian)                                   | ![stars](https://img.shields.io/github/stars/chrisgrieser/shimmering-obsidian?style=flat-square)                  |
| [copier-org/copier](https://github.com/copier-org/copier)                                                                 | ![stars](https://img.shields.io/github/stars/copier-org/copier?style=flat-square)                                 |
| [crystal-lang/crystal](https://github.com/crystal-lang/crystal)                                                           | ![stars](https://img.shields.io/github/stars/crystal-lang/crystal?style=flat-square)                              |
| [DeterminateSystems/zero-to-nix](https://github.com/DeterminateSystems/zero-to-nix)                                       | ![stars](https://img.shields.io/github/stars/DeterminateSystems/zero-to-nix?style=flat-square)                    |
| [docker/docs](https://github.com/docker/docs)                                                                             | ![stars](https://img.shields.io/github/stars/docker/docs?style=flat-square)                                       |
| [ferronweb/ferron](https://github.com/ferronweb/ferron)                                                                   | ![stars](https://img.shields.io/github/stars/ferronweb/ferron?style=flat-square)                                  |
| [gechr/WhichSpace](https://github.com/gechr/WhichSpace)                                                                   | ![stars](https://img.shields.io/github/stars/gechr/WhichSpace?style=flat-square)                                  |
| [git-town/git-town](https://github.com/git-town/git-town)                                                                 | ![stars](https://img.shields.io/github/stars/git-town/git-town?style=flat-square)                                 |
| [grafana/docker-otel-lgtm](https://github.com/grafana/docker-otel-lgtm)                                                   | ![stars](https://img.shields.io/github/stars/grafana/docker-otel-lgtm?style=flat-square)                          |
| [Hexlet/ru-test-assignments](https://github.com/Hexlet/ru-test-assignments)                                               | ![stars](https://img.shields.io/github/stars/Hexlet/ru-test-assignments?style=flat-square)                        |
| [integrations/terraform-provider-github](https://github.com/integrations/terraform-provider-github)                       | ![stars](https://img.shields.io/github/stars/integrations/terraform-provider-github?style=flat-square)            |
| [lra/mackup](https://github.com/lra/mackup)                                                                               | ![stars](https://img.shields.io/github/stars/lra/mackup?style=flat-square)                                        |
| [matrix-org/matrix-rust-sdk](https://github.com/matrix-org/matrix-rust-sdk)                                               | ![stars](https://img.shields.io/github/stars/matrix-org/matrix-rust-sdk?style=flat-square)                        |
| [matrix-org/matrix.org](https://github.com/matrix-org/matrix.org)                                                         | ![stars](https://img.shields.io/github/stars/matrix-org/matrix.org?style=flat-square)                             |
| [mikavilpas/yazi.nvim](https://github.com/mikavilpas/yazi.nvim)                                                           | ![stars](https://img.shields.io/github/stars/mikavilpas/yazi.nvim?style=flat-square)                              |
| [modular/modular](https://github.com/modular/modular)                                                                     | ![stars](https://img.shields.io/github/stars/modular/modular?style=flat-square)                                   |
| [mopidy/mopidy](https://github.com/mopidy/mopidy)                                                                         | ![stars](https://img.shields.io/github/stars/mopidy/mopidy?style=flat-square)                                     |
| [mozilla-firefox/firefox](https://github.com/mozilla-firefox/firefox)                                                     | ![stars](https://img.shields.io/github/stars/mozilla-firefox/firefox?style=flat-square)                           |
| [obss/sahi](https://github.com/obss/sahi)                                                                                 | ![stars](https://img.shields.io/github/stars/obss/sahi?style=flat-square)                                         |
| [open-quantum-safe/liboqs](https://github.com/open-quantum-safe/liboqs)                                                   | ![stars](https://img.shields.io/github/stars/open-quantum-safe/liboqs?style=flat-square)                          |
| [open-telemetry/opentelemetry-java-instrumentation](https://github.com/open-telemetry/opentelemetry-java-instrumentation) | ![stars](https://img.shields.io/github/stars/open-telemetry/opentelemetry-java-instrumentation?style=flat-square) |
| [prometheus/client_java](https://github.com/prometheus/client_java)                                                       | ![stars](https://img.shields.io/github/stars/prometheus/client_java?style=flat-square)                            |
| [PyO3/pyo3](https://github.com/PyO3/pyo3)                                                                                 | ![stars](https://img.shields.io/github/stars/PyO3/pyo3?style=flat-square)                                         |
| [Ravencentric/awesome-arr](https://github.com/Ravencentric/awesome-arr)                                                   | ![stars](https://img.shields.io/github/stars/Ravencentric/awesome-arr?style=flat-square)                          |
| [ruma/ruma](https://github.com/ruma/ruma)                                                                                 | ![stars](https://img.shields.io/github/stars/ruma/ruma?style=flat-square)                                         |
| [rust-lang/rustlings](https://github.com/rust-lang/rustlings)                                                             | ![stars](https://img.shields.io/github/stars/rust-lang/rustlings?style=flat-square)                               |
| [scaleway/scaleway-cli](https://github.com/scaleway/scaleway-cli)                                                         | ![stars](https://img.shields.io/github/stars/scaleway/scaleway-cli?style=flat-square)                             |
| [scop/bash-completion](https://github.com/scop/bash-completion)                                                           | ![stars](https://img.shields.io/github/stars/scop/bash-completion?style=flat-square)                              |
| [sherifabdlnaby/elastdocker](https://github.com/sherifabdlnaby/elastdocker)                                               | ![stars](https://img.shields.io/github/stars/sherifabdlnaby/elastdocker?style=flat-square)                        |
| [simple-icons/simple-icons](https://github.com/simple-icons/simple-icons)                                                 | ![stars](https://img.shields.io/github/stars/simple-icons/simple-icons?style=flat-square)                         |
| [sirius-db/sirius](https://github.com/sirius-db/sirius)                                                                   | ![stars](https://img.shields.io/github/stars/sirius-db/sirius?style=flat-square)                                  |
| [tailscale-dev/ScaleTail](https://github.com/tailscale-dev/ScaleTail)                                                     | ![stars](https://img.shields.io/github/stars/tailscale-dev/ScaleTail?style=flat-square)                           |
| [Ulauncher/Ulauncher](https://github.com/Ulauncher/Ulauncher)                                                             | ![stars](https://img.shields.io/github/stars/Ulauncher/Ulauncher?style=flat-square)                               |
| [vzhd1701/evernote-backup](https://github.com/vzhd1701/evernote-backup)                                                   | ![stars](https://img.shields.io/github/stars/vzhd1701/evernote-backup?style=flat-square)                          |
| [vzhd1701/gridplayer](https://github.com/vzhd1701/gridplayer)                                                             | ![stars](https://img.shields.io/github/stars/vzhd1701/gridplayer?style=flat-square)                               |
| [WeblateOrg/weblate](https://github.com/WeblateOrg/weblate)                                                               | ![stars](https://img.shields.io/github/stars/WeblateOrg/weblate?style=flat-square)                                |
| [wfxr/forgit](https://github.com/wfxr/forgit)                                                                             | ![stars](https://img.shields.io/github/stars/wfxr/forgit?style=flat-square)                                       |

*Using rumdl? [Let us know!](https://github.com/rvben/rumdl/issues/307)*

## Sponsors

rumdl is free and open source. If it saves you time, consider [sponsoring the project](https://github.com/sponsors/rvben).

<!-- sponsors -->
- [David Hewitt](https://github.com/davidhewitt)
<!-- sponsors -->

## License

rumdl is licensed under the MIT License. See the [LICENSE](LICENSE) file for details.
