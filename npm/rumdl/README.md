# rumdl

<div align="center">

<img alt="rumdl" src="https://raw.githubusercontent.com/rvben/rumdl/main/assets/logo.svg" width="420">

<strong>Clean Markdown. Fast.</strong>

One fast native binary for checking and formatting Markdown, with broad
markdownlint configuration compatibility and built-in support for modern
Markdown flavors.

[**Docs**](https://rumdl.dev) ·
[**Quickstart**](https://rumdl.dev/getting-started/quickstart/) ·
[**Rules**](https://rumdl.dev/rules/) ·
[**vs markdownlint**](https://rumdl.dev/markdownlint-comparison/)

</div>

## Installation

```bash
# npm
npm install -g rumdl

# yarn
yarn global add rumdl

# pnpm
pnpm add -g rumdl
```

Or as a dev dependency:

```bash
npm install --save-dev rumdl
```

## Usage

```bash
# Lint markdown files
rumdl check README.md

# Lint a directory
rumdl check docs/

# Lint with glob patterns
rumdl check "**/*.md"

# Auto-fix issues
rumdl check --fix README.md

# Show all available rules
rumdl rule

# Check specific rules only
rumdl check --rules MD013,MD032 README.md

# Output as JSON
rumdl check --output-format json README.md

# Get help
rumdl --help
```

## Configuration

rumdl reads configuration from `.rumdl.toml` in your project root:

```toml
[global]
line-length = 120

[MD013]
enabled = true
line-length = 120
code-blocks = false
tables = false

[MD033]
# Allow specific HTML elements
allowed-elements = ["br", "img", "a"]
```

Configuration can also be in `pyproject.toml`:

```toml
[tool.rumdl]
line-length = 120

[tool.rumdl.MD013]
enabled = true
```

## Supported Platforms

| Platform | Architecture          | Package                       |
| -------- | --------------------- | ----------------------------- |
| macOS    | Intel (x64)           | `@rumdl/cli-darwin-x64`       |
| macOS    | Apple Silicon (ARM64) | `@rumdl/cli-darwin-arm64`     |
| Linux    | x64 (glibc)           | `@rumdl/cli-linux-x64`        |
| Linux    | ARM64 (glibc)         | `@rumdl/cli-linux-arm64`      |
| Linux    | x64 (musl/Alpine)     | `@rumdl/cli-linux-x64-musl`   |
| Linux    | ARM64 (musl/Alpine)   | `@rumdl/cli-linux-arm64-musl` |
| Windows  | x64                   | `@rumdl/cli-win32-x64`        |
| Windows  | ARM64 (x64 emulation) | `@rumdl/cli-win32-x64`        |

With ARM64 Node.js on Windows 11 on Arm, npm installs the x64 binary.
It runs through [Windows x64 emulation](https://learn.microsoft.com/en-us/windows/arm/apps-on-arm-x86-emulation).
Windows 10 on Arm lacks x64 emulation.

## Troubleshooting

### Debug Mode

If you encounter issues, enable debug mode:

```bash
RUMDL_DEBUG=1 rumdl check README.md
```

### Custom Binary Path

Override the binary path:

```bash
RUMDL_BINARY=/path/to/rumdl rumdl check README.md
```

### Platform Package Not Found

If npm doesn't install the correct platform package:

```bash
# Install the platform package explicitly
npm install @rumdl/cli-darwin-arm64  # For Apple Silicon
npm install @rumdl/cli-linux-x64     # For Linux x64
```

### Yarn PnP

rumdl supports Yarn Plug'n'Play (PnP) out of the box. If you encounter issues:

```bash
# Ensure the package is unplugged
yarn unplug rumdl
```

## Documentation

For full documentation, visit [rumdl.dev](https://rumdl.dev).

## License

MIT
