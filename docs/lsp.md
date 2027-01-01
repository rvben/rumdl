---
description: "Run rumdl as a language server for diagnostics, quick fixes, and formatting in any editor that speaks the protocol."
---

# Language server protocol (LSP)

rumdl includes a built-in LSP server for real-time Markdown linting in your editor.

## Starting the server

```bash
# Default: use stdio (for editor integration)
rumdl server

# With custom config
rumdl server --config .rumdl.toml

# Verbose logging (for debugging)
rumdl server --verbose

# TCP mode (for debugging)
rumdl server --port 9257
```

The server skips [external code-block tools](code-block-tools.md) by default.
Markdown diagnostics and language-tag checks still run. To permit commands,
review the folder, installed tools and configuration first. Pass the absolute
path of each trusted folder at startup. For example, on macOS or Linux:

```bash
rumdl server --stdio --allow-code-block-tools "$PWD"
```

The server records each folder's effective code-block tool settings at startup.
It runs external checks only for existing local files inside that folder with
matching settings. A nested folder with different settings needs its own
`--allow-code-block-tools <ROOT>`. The closest approved folder takes precedence.
Unsaved edits to an existing file are supported. Untitled buffers, missing files
and links outside the approved folder cannot use external tools.

Adding an editor workspace or changing client settings cannot grant permission.
An editor-only `configPath` cannot approve different tools. To use them, put
their settings in the trusted folder's configuration or pass a reviewed
`--config` at server startup. A folder whose configuration could not load
at startup needs a restart after repair.

If tool settings change, review them and restart to approve the changes. Restoring
the approved settings also resumes checks. Restart without the flag to revoke
access. For TCP, the same startup approvals apply to every connection.

Tools run with your permissions and can change files. Approval covers the
folder's tools, including local installations and their own configuration.
It does not pin executable contents or sandbox their behavior.

## Capabilities

The rumdl LSP server provides:

- **Diagnostics**: Real-time linting as you type
- **Code actions**: Quick fixes for auto-fixable issues
- **Document formatting**: Format entire document (`rumdl fmt`)
- **Range formatting**: Format selected text
- **Completion**: Language suggestions for fenced code blocks, plus file paths and heading anchors inside link targets
- **Link navigation**: Hover preview, go-to-definition, find-references, and rename for Markdown links

### Ignoring a single line

The "Ignore *name* (MDxxx) for this line" action appends a comment naming the rule.

```markdown
A line you want to keep as it is. <!-- rumdl-disable-line line-length -->
```

The comment uses the rule's readable name, so it says what is being ignored without
a lookup. Rule IDs work in the same place, so an existing
`<!-- rumdl-disable-line MD013 -->` keeps working.

The editor skips this action in front matter and code blocks, including the
opening and closing fences. It also skips lines that end inside a multiline
code span or already have a line suppression comment. On the line that closes
a code span, the editor can append the comment after the backticks.

### Inline config diagnostics

An inline directive that names a rule rumdl does not know does nothing, and neither
does an inline `enable` for a rule your configuration disabled. Both are reported as
warnings on the line holding the comment, under the diagnostic code `inline-config`:

```markdown
Some text.<!-- rumdl-disable-line asdf -->
```

> Unknown rule in inline disable-line comment: asdf

These are the same problems `rumdl check` prints as `[inline config warning]`, and
[`--deny-config-warnings`](usage/cli.md#exit-codes) makes them fail a run.

Problems in a config *file* (an unknown rule or option, a value that cannot be used,
a config that could not be loaded) are not attached to a document. The server sends
each one once to the editor's log for language servers instead, together with the
rules in the editor's own settings that it does not know and the values there that it
cannot use.

### Code block language completion

When typing a fenced code block, rumdl provides intelligent completions for language labels.
Type `` ```py `` and completions will appear for languages starting with "py" (Python, etc.).

The completion uses GitHub Linguist data (799+ languages) and respects your MD040 configuration:

```toml
[MD040]
# Only suggest these languages
allowed-languages = ["Python", "JavaScript", "Rust"]

# Or exclude specific languages
disallowed-languages = ["HTML"]

# Prefer specific aliases
preferred-aliases = { Python = "py", JavaScript = "js" }
```

Features:

- Triggers after `` ``` `` or `~~~` fence markers
- Supports extended fences (4+ backticks for nested blocks)
- Filters by `allowed-languages` and `disallowed-languages`
- Prioritizes `preferred-aliases` in results
- Shows canonical language name in completion details

### Link path and anchor completion

Inside a Markdown link target, rumdl suggests workspace file paths after `](`
and heading anchors after `#` (for example `](../guide.md#` lists the headings
in `guide.md`). This is driven by a workspace index of Markdown files and their
headings.

If you use another language server for link completion (for example a PKM/notes
LSP) and do not want rumdl's suggestions, disable it with the
`enableLinkCompletions` setting (see [LSP settings](#lsp-settings)). When
disabled, rumdl returns no link suggestions and does not register the
link-target trigger characters (`(`, `#`, `/`, `.`, `-`), so it is not invoked on
them; fenced code-block language completion still works. Linting, formatting,
and code actions are unaffected. The related navigation features (hover,
go-to-definition, references, rename) are controlled separately by
`enableLinkNavigation`.

### Heading references and rename

Find-references on a heading lists the links to it from inline links and
reference definitions (`[label]: guide.md#setup`) across the workspace. Text
that only looks like a link, in a code span, a code block or an HTML comment,
is not a reference.

Renaming a heading rewrites its text and the fragment of every link to it. A
link counts when it leads to the heading's file and its fragment names the
heading's anchor, ignoring ASCII case and percent-encoding, the way
[MD051](md051.md) resolves it. Only the fragment is edited, so link text and
titles stay as written, and a link to `#setup-guide` or to another file's
`#setup` is left alone when `Setup` is renamed. When several headings share the renamed text, the numbered
anchors of the later ones (`#setup-1`, `#setup-2`) can move, and links to them
are updated too. A rename is refused when the new name gives the heading the
anchor of another heading.

### Where a document's configuration comes from

An editor integration can ask which configuration a document is linted under,
for example to lint a project that never set rumdl up less prominently. The
server advertises this under `experimental.rumdl.configInfo` in its
capabilities and answers the `rumdl/configInfo` request:

```json
{"textDocument": {"uri": "file:///project/docs/guide.md"}}
```

```json
{"kind": "markdownlint", "path": "/project/.markdownlint.yaml"}
```

`kind` is one of:

| Kind           | Meaning                                                                     |
| -------------- | --------------------------------------------------------------------------- |
| `explicit`     | a config named with `rumdl server --config` or the `configPath` setting     |
| `project`      | a rumdl config file found for the document                                  |
| `markdownlint` | a markdownlint config file found for the document                           |
| `user`         | only a [user-level config](configuration/index.md#user-level-configuration) |
| `none`         | no config file: the defaults, `--no-config`, or `editorOnly` without a path |
| `unknown`      | the configuration could not be resolved (a config rumdl cannot read)        |

`path` names the file for the first four kinds. The answer is the one
discovery gives when the document is linted, so it accounts for configs above
the workspace folder and for user-level configs.

`editorOnly` keeps a config named with `--config` or `configPath`, so a
document is `explicit` then.

A client that also sets `experimental.rumdl.configChanged` to `true` in its own
capabilities receives a `rumdl/configChanged` notification, with empty
parameters (`{}`), whenever a config file or the settings change, and can ask
again.

## Editor configuration

### Neovim (nvim-lspconfig)

Add to your Neovim configuration:

```lua
-- if you do not use nvim-lspconfig, add this rumdl config
vim.lsp.config("rumdl", {
  cmd = { "rumdl", "server" },
  filetypes = { "markdown" },
  root_markers = { ".git", ".rumdl.toml" },
  settings = {
    rumdl = {
      lineLength = 100,
    },
  },
})

vim.lsp.enable("rumdl")
```

### Helix

Add to `languages.toml`:

```toml
[language-server.rumdl]
command = "rumdl"
args = ["server"]

[[language]]
name = "markdown"
language-servers = ["rumdl"]
formatter = { command = "rumdl", args = ["check", "--fix", "--stdin"] }
```

> **Note:** The `[[language]]` block replaces the Helix defaults. Add any other
> language servers you use (e.g., `marksman`) to the `language-servers` list.
> rumdl was merged into Helix's built-in config after the 25.07.1 release,
> so manual configuration will not be needed once the next Helix version ships.

### VS Code

Install the [rumdl VS Code extension](https://marketplace.visualstudio.com/items?itemName=rvben.rumdl) from the marketplace.

The extension automatically manages the LSP server.

### Zed

Add to your Zed settings:

```json
{
  "lsp": {
    "rumdl": {
      "binary": {
        "path": "rumdl",
        "arguments": ["server"]
      }
    }
  },
  "languages": {
    "Markdown": {
      "language_servers": ["rumdl"]
    }
  }
}
```

### Sublime Text

For information on configuring Sublime Text with rumdl as a language server, see the
[LSP for Sublime Text documentation](https://lsp.sublimetext.io/language_servers/#rumdl).

### Emacs (lsp-mode)

Add to your Emacs configuration:

```elisp
(with-eval-after-load 'lsp-mode
  (add-to-list 'lsp-language-id-configuration '(markdown-mode . "markdown"))
  (lsp-register-client
   (make-lsp-client
    :new-connection (lsp-stdio-connection '("rumdl" "server"))
    :major-modes '(markdown-mode)
    :server-id 'rumdl)))
```

### Emacs (eglot)

Add to your Emacs configuration:

```elisp
(with-eval-after-load 'eglot
  (add-to-list 'eglot-server-programs
               '(markdown-mode . ("rumdl" "server"))))
```

## Configuration

The LSP server uses the same configuration as the CLI, resolved per file: it searches upward from the file's directory for a project config (`.rumdl.toml`, `rumdl.toml`, `.config/rumdl.toml`,
`pyproject.toml`, or a `.markdownlint.*` file) and falls back to your user configuration when there is none. A file resolves to the same configuration in your editor as it does under `rumdl check`.

You can override the config path:

```bash
rumdl server --config /path/to/.rumdl.toml
```

Or use built-in defaults only:

```bash
rumdl server --no-config
```

The server then reads no config file at all, as `rumdl check --no-config`
does: no discovered config, no `configPath` from the editor, and no MkDocs or
Zensical site config choosing a flavor. Editor rule settings still apply.
`--isolated` does the same.

### LSP settings

Beyond the config file, editors can pass settings to the server as LSP
initialization options (or `workspace/didChangeConfiguration`). These are
top-level keys in camelCase, following Ruff's LSP convention:

| Setting                        | Default  | Description                                                                                                                                                                                          |
| ------------------------------ | -------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `enableLinting`                | `true`   | Real-time diagnostics as you type                                                                                                                                                                    |
| `enableAutoFix`                | `false`  | Apply auto-fixes on save                                                                                                                                                                             |
| `enableLinkCompletions`        | `true`   | File-path and heading-anchor completions inside link targets. Set to `false` to keep linting while letting another LSP own link completion.                                                          |
| `enableLinkNavigation`         | `true`   | Hover, go-to-definition, find-references, and rename for links. Set to `false` to avoid conflicts with another LSP that provides these.                                                              |
| `enableSymbols`                | `true`   | Document outline (`documentSymbol`) and workspace heading search (`workspace/symbol`). Set to `false` to avoid duplicate headings when another LSP provides the outline.                             |
| `linkCompletionContentRoots`   | `[]`     | Roots for absolute-style link completion (e.g. `/img/01.webp`); defaults to the workspace roots.                                                                                                     |
| `configPath`                   | (auto)   | Explicit path to a rumdl config file                                                                                                                                                                 |
| `disableRules` / `enableRules` | (config) | Rules not to run / the only rules to run. Both take rule IDs, aliases, and `"all"` for every rule.                                                                                                   |
| `settings`                     | (config) | Rule overrides. `lineLength` sets the global line length; a rule key such as `MD013` sets per-rule options (e.g. `settings = { lineLength = 100 }` or `settings = { MD013 = { lineLength = 120 } }`) |

The rule lists work like [those of a config file](global-settings.md#rule-selection-model).
`enableRules` replaces the rules that the config file selects, and can name an
[opt-in rule](global-settings.md#opt-in-rules). A rule that `disableRules` or the
config file disables by name does not run. `disableRules = ["all"]` turns off every
rule except those named in `enableRules`, or without it, in `enable` of the config
file. `enabled` in the options of a rule adds that rule to the ones that run
(`true`), even if `disableRules` names it, or takes it out (`false`). A rule that
the config file disables stays off.

The settings reach the server two ways, and mean the same in both:

- **Initialization options** (`init_options` in `vim.lsp.config`), sent once when
  the server starts.
- **Workspace configuration** (`settings` in `vim.lsp.config`), sent via
  `workspace/didChangeConfiguration` at any time.

Use whichever your client makes easier. In both, a `rumdl` section around the
settings is optional, and rule overrides can stand under `settings` or directly next
to the other keys. These two are the same:

```lua
init_options = { enableSymbols = false, settings = { lineLength = 100 } }
settings = { rumdl = { enableSymbols = false, lineLength = 100 } }
```

A change keeps the settings it does not name, except that the rule overrides in it
replace all earlier ones. A setting that the server cannot use is reported in the
editor's log for language servers, and the others still apply.

For example, to run rumdl alongside a navigation-focused Markdown LSP (such as
marksman or markdown-oxide) as a pure linter/formatter - keeping its diagnostics,
fixes, and formatting while letting the other server own completion, navigation,
and the heading outline - in Neovim:

```lua
vim.lsp.config("rumdl", {
  cmd = { "rumdl", "server" },
  filetypes = { "markdown" },
  root_markers = { ".git", ".rumdl.toml" },
  init_options = {
    enableLinkCompletions = false,
    enableLinkNavigation = false,
    enableSymbols = false,
  },
})
```

Any editor that can pass `initializationOptions` to a language server can set these.
Capability flags like `enableSymbols` are negotiated when the server starts, so
changes take effect after the server (re)starts.

## Troubleshooting

### Enable verbose logging

```bash
rumdl server --verbose
```

This outputs detailed logs to stderr, which most editors capture in their LSP logs.

### Check server is working

Test the server manually:

```bash
echo '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"capabilities":{}}}' | rumdl server
```

You should see a JSON response with server capabilities.

### Common issues

**Diagnostics not appearing:**

- Ensure the file is recognized as Markdown (check file extension)
- Check that rumdl is in your PATH
- Look at your editor's LSP logs for errors

**Wrong config being used:**

- Use `--verbose` to see which config file is loaded
- Use `--config` to specify an explicit path
- Use `--no-config` to ignore all config files

## See also

- [Configuration guide](global-settings.md)
- [Rules reference](rules.md)
- [VS Code extension](https://marketplace.visualstudio.com/items?itemName=rvben.rumdl)
