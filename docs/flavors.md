---
description: "Adjust rule behavior for MkDocs, MDX, Obsidian, Pandoc, Quarto, Hugo, and other systems whose Markdown differs from the standard."
---

# Markdown Flavors

rumdl supports multiple Markdown flavors to accommodate different documentation systems. Each flavor adjusts specific rule behavior where that system differs from standard Markdown.

## Quick Reference

| Flavor                                  | Use Case                             | Rules Affected                                                                                          |
| --------------------------------------- | ------------------------------------ | ------------------------------------------------------------------------------------------------------- |
| [standard](flavors/standard.md)         | Default Markdown with GFM extensions | Baseline behavior                                                                                       |
| [gfm](flavors/gfm.md)                   | GitHub Flavored Markdown             | MD033, MD034                                                                                            |
| [mkdocs](flavors/mkdocs.md)             | MkDocs / Material for MkDocs         | MD024, MD031, MD033, MD038, MD040, MD042, MD046, MD049, MD050, MD052, MD056                             |
| [mdx](flavors/mdx.md)                   | MDX (JSX in Markdown)                | MD013, MD033, MD037, MD039, MD044, MD049                                                                |
| [obsidian](flavors/obsidian.md)         | Obsidian knowledge base              | MD011, MD012, MD018, MD028, MD033, MD034, MD037, MD038, MD044, MD049, MD056, MD061, MD064, MD069, MD075 |
| [pandoc](flavors/pandoc.md)             | Pandoc Markdown                      | MD022, MD029, MD031, MD032, MD034, MD037, MD040, MD042, MD051, MD052                                    |
| [quarto](flavors/quarto.md)             | Quarto / RMarkdown                   | MD022, MD029, MD031, MD032, MD034, MD037, MD038, MD040, MD042, MD049, MD050, MD051, MD052               |
| [kramdown](flavors/kramdown.md)         | Jekyll / kramdown                    | MD022, MD041, MD051                                                                                     |
| [azure_devops](flavors/azure_devops.md) | Azure DevOps wikis                   | MD013, MD031, MD034, MD046, MD048                                                                       |
| [myst](flavors/myst.md)                 | MyST / Jupyter Book / Sphinx         | MD013, MD031, MD038, MD040, MD046, MD048                                                                |
| [hugo](flavors/hugo.md)                 | Hugo / Goldmark                      | MD022, MD031, MD058                                                                                     |
| [mdg](flavors/mdg.md)                   | Markdown with Gherkin                | MD003, MD013, MD022, MD026, MD034, MD040, MD046, MD048, MD055, MD060, MD063                             |
| [gh-aw](flavors/gh-aw.md)               | GitHub Agentic Workflows (preview)   | MD034, MD041, MD057                                                                                     |

## Configuration

### Global Flavor

Set the default flavor for all files:

```toml
[global]
flavor = "mkdocs"
```

### Per-File Flavor

Override flavor for specific file patterns:

```toml
[per-file-flavor]
"docs/**/*.md" = "mkdocs"
"**/*.mdx" = "mdx"
"**/*.qmd" = "quarto"
".github/workflows/**/*.md" = "gh-aw"
```

### Auto-Detection

When no flavor is configured, rumdl picks one for each file.

#### MkDocs and Zensical sites

A Markdown file under the docs directory of an MkDocs or Zensical site is
linted with the `mkdocs` flavor, because both build their pages with
Python-Markdown. rumdl finds the site config by walking up from the file, no
further than the root of the outermost repository around it or the home
directory, to the nearest `zensical.toml`, `mkdocs.yml` or `mkdocs.yaml` (in
that order of preference within one directory), so a submodule or a nested
checkout in the docs directory is part of the site, as it is to MkDocs. It
reads the site config's `docs_dir` (default `docs`):

- `mkdocs.yml` follows `INHERIT` and `!ENV` the way MkDocs does. A `docs_dir`
  may be absolute or outside the config's directory, but not the config's
  directory itself; an empty or null value means `docs`, and one that is not a
  string is rejected. Unquoted values are typed by the YAML 1.1 rules MkDocs
  reads them with, so `5`, `yes`, `1.5` or `2024-01-01` count as not a
  string, while `08`, `1e3` and `'5'` are directory names; the same holds for
  `!ENV` values and defaults, and for a value tagged `!`, quoted or not, as
  PyYAML reads it. An `INHERIT` may also be written
  `!relative $config_dir/<path>`, which names a file relative to the
  directory of `mkdocs.yml` itself, also in an inherited file. An `INHERIT`
  that is null, not a string, any other `!relative` form, or an `!ENV` with
  no value and no default is rejected too.
- `zensical.toml` reads `docs_dir` from `[project]` (or the top level), and it
  must be a relative path inside the config's directory, without `..`, the
  way Zensical requires.
- Files outside the docs directory, such as a `README.md` next to
  `mkdocs.yml`, keep the flavor they would otherwise get. So do files with a
  name the site does not build as a page, for which an unreadable site config
  is no warning: MkDocs builds `.md`, `.markdown`, `.mdown`, `.mkdn` and
  `.mkd` files, Zensical only `.md` ones.
- A page the site leaves out of the build, through `exclude_docs` or the
  files MkDocs excludes by default, is still linted with the `mkdocs` flavor:
  such files are usually drafts or snippets that other pages include, and
  are written for the site all the same.

A site config rumdl cannot read, or whose `docs_dir` its tool would reject, is
a config warning (`--deny-config-warnings` makes it fail the run), and its
pages are linted as standard Markdown. A site config that is a symlink to
nothing is one, unless another of the three names in its directory is a file,
which both tools then use. The warning quotes only what that site
config wrote itself: a value from an environment variable and the contents of
an inherited file show as `<withheld>` or are left out, as for a file reached
through `extends`. `--verbose` names the site config that chose a file's
flavor. A `docs_dir` that does not exist is no warning, though MkDocs rejects
it: no file is a page of it, so it decides no flavor until the directory
appears.

Detection is off when the flavor is chosen explicitly: a `flavor` setting in
the rumdl config (also `flavor = "standard"`), `--flavor`, `--no-config` or
`--isolated`. The language server follows the same rules (its `editorOnly`
configuration preference counts as `--no-config` unless the server was given a
config with `--config` or `configPath`) and picks up a new, edited or deleted
site config without a restart.

A page is only recognized from inside the site config's directory tree, so a
`docs_dir` such as `../shared` is not detected; use `per-file-flavor` for it.
A file reached through a symlink inside the docs directory is a page, as it is
to MkDocs, under either of its paths: a `README.md` that `docs/index.md` links
to is linted as a page also when rumdl reaches it as `README.md`. This holds
for a symlink target inside the site config's directory tree, also below a
nearer site config that does not build it or builds nothing, but not past the
outermost repository root;
a target outside that tree is a page when rumdl is given (or the editor
opens) its path in the docs directory. That path counts for the whole run it
is given to, also for the file named there by its own path, and in the editor
for the document opened by it only. The target's file
name does not count:
a `docs/index.md` that links to `source.txt` is a page. Zensical enters
no directory symlink below its docs directory, so in a `zensical.toml` site
only a symlink to a file leads to a page. A symlink removed from the docs
directory or pointed elsewhere is noticed at once, and so is a symlink on the
way to the docs directory (in the language server, only a symlink to a
Markdown file; after changing a directory symlink, reload the window); one
added to the docs directory is noticed at the next configuration change.

The language server notices edits to an `INHERIT` parent whose name ends in
`.yml` or `.yaml`, and the removal or renaming of a directory holding one when
the editor reports it; after editing one named otherwise, or pointing a
directory symlink on its path elsewhere, reload the window. Editors report
changes only inside the open workspace folders, so a site config read from
outside them, such as the site of a page opened through a symlink, is not
watched either: reload the window after changing one.
`rumdl check --watch` notices a site config created, edited or deleted in any
directory the lookup reads, and an `INHERIT` parent wherever it lives, also
one that does not exist yet, a directory removed with it, or a symlink to it
or on its path that is pointed elsewhere. Watch mode leaves the home directory alone, and
the directories of a lookup that reaches the filesystem root outside any
repository, since watching those would report every change below them; a
site config created there is read after the next configuration change.

#### File names

Otherwise rumdl detects the flavor from the file name:

| File name          | Detected Flavor |
| ------------------ | --------------- |
| `.feature.md`      | `mdg`           |
| `.mdx`             | `mdx`           |
| `.qmd`, `.Rmd`     | `quarto`        |
| `.kramdown`        | `kramdown`      |
| `.md`, `.markdown` | `standard`      |

`.feature.md` is a compound suffix rather than an extension: it is matched case-insensitively against the whole file name, ahead of the plain `.md` row. `.feature.markdown` is not matched.

A `per-file-flavor` pattern, or an explicit non-standard `[global] flavor`, still wins over any auto-detected flavor.
A page of an MkDocs or Zensical site is `mkdocs` whatever its file name.

## Specification Versions

rumdl uses [pulldown-cmark](https://github.com/pulldown-cmark/pulldown-cmark) for Markdown parsing, which implements [CommonMark 0.31.2](https://spec.commonmark.org/0.31.2/) (January 2024).

The `standard` flavor includes CommonMark plus widely-adopted GFM extensions (tables, task lists, strikethrough, autolinks). Other flavors build on this baseline with additional syntax support.

## Flavor Details

- **[Standard](flavors/standard.md)** - CommonMark 0.31.2 + GFM extensions (tables, task lists, strikethrough, autolinks)
- **[GFM](flavors/gfm.md)** - GitHub-specific features: security-sensitive HTML warnings, extended autolinks
- **[MkDocs](flavors/mkdocs.md)** - Admonitions, content tabs, autorefs, mkdocstrings, extended syntax
- **[MDX](flavors/mdx.md)** - JSX components, JSX attributes, expressions, ESM imports
- **[Obsidian](flavors/obsidian.md)** - Callouts, comments, highlights, Dataview queries, Templater syntax, tags, wikilinks in tables
- **[Pandoc](flavors/pandoc.md)** - Fenced divs, attribute lists, citations, footnotes, definition lists, math, raw format blocks, grid/multi-line tables, line blocks, sub/superscripts, example lists
- **[Quarto](flavors/quarto.md)** - Citations, shortcodes, div blocks, math blocks, executable code
- **[Kramdown](flavors/kramdown.md)** - IALs, ALDs, extension blocks, kramdown anchor generation
- **[Azure DevOps](flavors/azure_devops.md)** - Colon code fences (`:::mermaid … :::`) treated as opaque code blocks
- **[MyST](flavors/myst.md)** - Directives (`:::{name}`, `` ```{name} ``), roles (`{role}`content``), `%` comments, `(label)=` targets
- **[Hugo](flavors/hugo.md)** - Goldmark Markdown attributes (`{class="a" id="b"}`) attached to tables, headings, and code blocks
- **[Markdown with Gherkin](flavors/mdg.md)** - Structure headings, tag lines, Doc String fences, and indented Gherkin tables kept in the form Gherkin accepts
- **[GitHub Agentic Workflows](flavors/gh-aw.md)** - Frontmatter templates, runtime imports, and conditional control lines preserved safely (preview)

## Adding Flavor Support

If you encounter a pattern that rumdl doesn't handle correctly for your documentation system:

1. Check if the pattern is already supported in the flavor documentation
2. Try configuring the relevant rule to allow the pattern
3. Open an issue with:
    - The Markdown content that triggers a false positive
    - The documentation system and version you're using
    - The expected behavior

## See Also

- [Global Settings](global-settings.md) - Configure flavor globally
- [Per-File Configuration](global-settings.md#per-file-flavor) - Override flavor per file
- [Rules Reference](rules.md) - Complete rule documentation
