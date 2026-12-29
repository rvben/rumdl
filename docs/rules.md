---
description: "Every lint rule rumdl implements, grouped by headings, lists, whitespace, links, tables, and code blocks, each with its severity."
---

# rumdl Rules Reference

## A comprehensive reference of all Markdown linting rules

## Introduction

rumdl implements <!-- RULE_COUNT -->96<!-- /RULE_COUNT --> rules for checking Markdown files. This document provides a comprehensive reference of all available rules, organized by category.
Each rule has a brief description and a link to its detailed documentation.

For information on global configuration settings (file selection, rule enablement, etc.), see the [Global Settings Reference](global-settings.md).

For flavor-specific behavior (MkDocs, MDX, Quarto), see the [Markdown Flavors Reference](flavors.md).

## Rule Categories

- [Severity Levels](#severity-levels) - Understanding Error vs Warning severities
- [Heading Rules](#heading-rules) - Rules related to heading structure and formatting
- [List Rules](#list-rules) - Rules for list formatting and structure
- [Whitespace Rules](#whitespace-rules) - Rules for spacing, indentation, and line length
- [Formatting Rules](#formatting-rules) - Rules for general Markdown formatting
- [HTML and Comment Rules](#html-and-comment-rules) - Rules for inline HTML and comment syntax
- [Code Block Rules](#code-block-rules) - Rules specific to code blocks and fences
- [Link and Image Rules](#link-and-image-rules) - Rules for links, references, and images
- [Table Rules](#table-rules) - Rules for table formatting and structure
- [Footnote Rules](#footnote-rules) - Rules for footnote validation and formatting
- [Frontmatter Rules](#frontmatter-rules) - Rules for YAML/TOML/JSON frontmatter
- [Other Rules](#other-rules) - Miscellaneous rules that don't fit the other categories
- [Opt-in Rules](#opt-in-rules) - Rules disabled by default

## Opt-in Rules

The following rules are **disabled by default** because they enforce opinionated style choices that may not suit all projects. Enable them explicitly if your project requires these checks.

| Rule              | Description                   | Why opt-in                                                                |
| ----------------- | ----------------------------- | ------------------------------------------------------------------------- |
| [MD060](md060.md) | Table formatting              | Makes significant formatting changes to existing tables                   |
| [MD063](md063.md) | Heading capitalization        | Style varies by guide (AP, Chicago, APA)                                  |
| [MD070](md070.md) | Nested code fence             | Auto-fix modifies document structure, false positives on docs             |
| [MD072](md072.md) | Frontmatter key sort          | Many projects prefer semantic ordering over alphabetical                  |
| [MD073](md073.md) | TOC validation                | Checks TOCs between TOC markers; can require a TOC in long files          |
| [MD074](md074.md) | MkDocs nav validation         | Requires `flavor = "mkdocs"` to activate                                  |
| [MD080](md080.md) | Heading anchor collision      | Collisions are functional under platform auto-suffixing                   |
| [MD082](md082.md) | No empty sections             | Empty sections are sometimes intentional stubs                            |
| [MD083](md083.md) | Detect Mojibake               | Turn it on once you encounter encoding issues                             |
| [MD084](md084.md) | Invisible characters          | May trigger false positives in languages that use direction marks         |
| [MD085](md085.md) | Paragraph continuation indent | Some authors indent continuation lines deliberately                       |
| [MD087](md087.md) | Unused disable comment        | Reports on the comments a project wrote, which is a review choice         |
| [MD088](md088.md) | Quotes and dashes             | Whether ASCII or typographic punctuation is correct is a style choice     |
| [MD089](md089.md) | CJK spacing                   | Whether CJK and Latin text are spaced is a project convention             |
| [MD090](md090.md) | No HR before heading          | Slide decks use a horizontal rule before a heading as the slide separator |
| [MD091](md091.md) | No markdown in HTML           | Some processors do parse markdown inside block HTML                       |
| [MD093](md093.md) | No formatting in headings     | A code span or emphasis in a heading is normal practice in many projects  |
| [MD095](md095.md) | Link confusables              | Detect confusable non-ASCII characters in link destinations               |
| [MD096](md096.md) | Table sort                    | Row order can be intentional; requires an explicitly named sort column    |
| [MD097](md097.md) | Plain table headers           | Inline code and emphasis can be intentional in column labels              |
| [MD098](md098.md) | Blanket disable               | Some projects deliberately allow blanket disable comments                 |
| [MD099](md099.md) | Literal Unicode               | Projects may prefer explicit character references                         |
| [MD100](md100.md) | Unnecessary escape            | Projects may intentionally retain escapes                                 |
| [MD102](md102.md) | Link boundaries               | Does nothing until the project configures its boundaries                  |

### Enabling Opt-in Rules

Use `extend-enable` in the `[global]` section to enable opt-in rules:

**.rumdl.toml:**

```toml
[global]
extend-enable = ["MD060", "MD063", "MD072"]

# Configure enabled rules as needed
[MD060]
style = "aligned"

[MD063]
style = "title-case"
```

**pyproject.toml:**

```toml
[tool.rumdl]
extend-enable = ["MD060", "MD063", "MD072"]

[tool.rumdl.MD060]
style = "aligned"

[tool.rumdl.MD063]
style = "title-case"
```

See each rule's documentation for available configuration options.

## Note on Missing Rule Numbers

Some rule numbers are not implemented in rumdl:

- **MD002** - Deprecated and removed from markdownlint v0.13.0 (replaced by MD041); removed from rumdl for compatibility
- **MD006** - Not implemented in DavidAnson/markdownlint (JavaScript version); removed from rumdl for compatibility
- **MD008** - Originally intended for "Unordered list spacing" but not implemented in modern markdownlint
- **MD015, MD016, MD017** - These rule numbers were never assigned in either the Ruby or Node.js versions of markdownlint

These gaps in numbering are maintained for compatibility with markdownlint rule numbering.

## Severity Levels

Rules are categorized into three severity levels based on their impact on document functionality:

### Error Severity

Rules with Error severity flag issues that break document functionality:

- **MD001** - Broken heading hierarchy prevents screen reader navigation
- **MD011** - Reversed link syntax makes links non-functional
- **MD024** - Duplicate headings create ID collisions, anchors point to wrong sections
- **MD025** - Multiple H1 elements break document outline structure
- **MD042** - Empty links have no destination and don't work
- **MD045** - Missing alt text violates WCAG accessibility requirements
- **MD051** - Invalid link fragments point to non-existent sections
- **MD057** - Links to non-existent files are broken
- **MD066** - Undefined footnote references are broken
- **MD068** - Empty footnote definitions have no content

### Warning Severity

Most rules use Warning severity by default. These flag style, formatting, and convention issues that don't break document functionality but affect readability, consistency, or best practices.

### Info Severity

Info severity is available for rules you want to track but not treat as warnings. Useful for:

- Style issues that automatic formatting will fix
- Low-priority suggestions
- Rules you're gradually adopting

### Configuring Severity

You can override default severities for any rule in your configuration file:

**.rumdl.toml:**

```toml
[MD013]
severity = "info"     # Downgrade to info (formatting will fix this)

[MD004]
severity = "error"    # Upgrade from warning to error
```

**pyproject.toml:**

```toml
[tool.rumdl.MD013]
severity = "info"

[tool.rumdl.MD004]
severity = "error"
```

Valid severity values: `"error"`, `"warning"`, `"info"` (case-insensitive)

A document can set the severity of a rule for itself, in a
[`configure-file` comment](inline-configuration.md#configure-rules-for-file):

```markdown
<!-- rumdl-configure-file { "MD013": { "severity": "info" } } -->
```

Severity affects:

- Exit codes: Use `--fail-on` to control which severities cause exit code 1
- Output formatting: Different severities are visually distinct in console output
- LSP: Error → Error, Warning → Warning, Info → Information in your editor
- CI/CD: severity controls whether linting failures block builds

## Heading Rules

| Rule ID           | Rule Name                 | Description                                               |
| ----------------- | ------------------------- | --------------------------------------------------------- |
| [MD001](md001.md) | Heading increment         | Headings should only increment by one level at a time     |
| [MD003](md003.md) | Heading style             | Heading style should be consistent                        |
| [MD018](md018.md) | No space atx              | No space after hash on atx style heading                  |
| [MD019](md019.md) | Multiple space atx        | Multiple spaces after hash on atx style heading           |
| [MD020](md020.md) | No space closed atx       | No space inside hashes on closed atx style heading        |
| [MD021](md021.md) | Multiple space closed atx | Multiple spaces inside hashes on closed atx style heading |
| [MD022](md022.md) | Blanks around headings    | Headings should be surrounded by blank lines              |
| [MD023](md023.md) | Heading start left        | Headings must start at the beginning of the line          |
| [MD024](md024.md) | Multiple headings         | Multiple headings with the same content                   |
| [MD025](md025.md) | Single title              | Multiple top-level headings in the same document          |
| [MD036](md036.md) | No emphasis as heading    | Emphasis used instead of a heading                        |
| [MD041](md041.md) | First line h1             | First line in a file should be a top-level heading        |
| [MD043](md043.md) | Required headings         | Required heading structure                                |
| [MD063](md063.md) | Heading capitalization    | Heading text capitalization style                         |
| [MD080](md080.md) | Heading anchor collision  | Heading anchors (slugs) must be unique                    |
| [MD082](md082.md) | No empty sections         | Headings must have content before the next heading        |
| [MD090](md090.md) | No HR before heading      | Horizontal rules should not precede headings              |
| [MD093](md093.md) | No formatting in headings | Headings should not contain inline formatting             |

## List Rules

| Rule ID           | Rule Name                 | Description                                               |
| ----------------- | ------------------------- | --------------------------------------------------------- |
| [MD004](md004.md) | UL style                  | Unordered list style                                      |
| [MD005](md005.md) | List indent               | Inconsistent indentation for list items at the same level |
| [MD007](md007.md) | UL indent                 | Unordered list indentation                                |
| [MD029](md029.md) | OL prefix                 | Ordered list item prefix                                  |
| [MD030](md030.md) | List marker space         | Spaces after list markers                                 |
| [MD032](md032.md) | Blanks around lists       | Lists should be surrounded by blank lines                 |
| [MD069](md069.md) | No duplicate list markers | Duplicate markers like `- - text` from copy-paste         |
| [MD076](md076.md) | List item spacing         | List item spacing should be consistent                    |
| [MD077](md077.md) | List continuation indent  | List continuation content indentation                     |

## Whitespace Rules

| Rule ID           | Rule Name                      | Description                                                            |
| ----------------- | ------------------------------ | ---------------------------------------------------------------------- |
| [MD009](md009.md) | No trailing spaces             | No trailing spaces                                                     |
| [MD010](md010.md) | No hard tabs                   | No hard tabs                                                           |
| [MD012](md012.md) | No multiple blanks             | No multiple consecutive blank lines                                    |
| [MD013](md013.md) | Line length                    | Line length                                                            |
| [MD027](md027.md) | Multiple spaces blockquote     | Multiple spaces after blockquote symbol                                |
| [MD028](md028.md) | Blanks blockquote              | Blank line inside blockquote                                           |
| [MD031](md031.md) | Blanks around fences           | Fenced code blocks should be surrounded by blank lines                 |
| [MD047](md047.md) | File end newline               | Files should end with a single newline character                       |
| [MD064](md064.md) | No multiple consecutive spaces | Multiple consecutive spaces in content                                 |
| [MD065](md065.md) | Blanks around HR               | Horizontal rules should be surrounded by blank lines                   |
| [MD084](md084.md) | Invisible characters           | Invisible or discouraged Unicode characters should be intentional      |
| [MD085](md085.md) | Paragraph continuation indent  | Paragraph continuation lines should not be indented                    |
| [MD089](md089.md) | CJK spacing                    | CJK letters and Latin letters or digits should be separated by a space |

## Formatting Rules

| Rule ID           | Rule Name               | Description                                                 |
| ----------------- | ----------------------- | ----------------------------------------------------------- |
| [MD026](md026.md) | No trailing punctuation | Trailing punctuation in heading                             |
| [MD035](md035.md) | HR style                | Horizontal rule style                                       |
| [MD037](md037.md) | Spaces around emphasis  | Spaces inside emphasis markers                              |
| [MD038](md038.md) | No space in code        | Spaces inside code span elements                            |
| [MD044](md044.md) | Proper names            | Proper names should have consistent capitalization          |
| [MD049](md049.md) | Emphasis style          | Emphasis style should be consistent                         |
| [MD050](md050.md) | Strong style            | Strong style should be consistent                           |
| [MD081](md081.md) | No excessive emphasis   | Excessive bold/italic emphasis in prose                     |
| [MD088](md088.md) | Quotes and dashes       | Quotes and dashes should be replaced with ASCII equivalents |

## HTML and Comment Rules

| Rule ID           | Rule Name              | Description                                 |
| ----------------- | ---------------------- | ------------------------------------------- |
| [MD033](md033.md) | No inline HTML         | Inline HTML                                 |
| [MD086](md086.md) | No unclosed comments   | Comment openers should have a closer        |
| [MD087](md087.md) | Unused disable comment | Disable comments should suppress something  |
| [MD098](md098.md) | Blanket disable        | Disable comments should name explicit rules |
| [MD091](md091.md) | No markdown in HTML    | Markdown in an HTML block renders as text   |
| [MD092](md092.md) | Merge conflict markers | Unresolved conflicts prevent formatting     |

## Code Block Rules

| Rule ID           | Rule Name            | Description                                              |
| ----------------- | -------------------- | -------------------------------------------------------- |
| [MD014](md014.md) | Commands show output | Code blocks should show output when appropriate          |
| [MD040](md040.md) | Fenced code language | Fenced code blocks should have a language specified      |
| [MD046](md046.md) | Code block style     | Code block style                                         |
| [MD048](md048.md) | Code fence style     | Code fence style                                         |
| [MD070](md070.md) | Nested code fence    | Nested code fences should use a longer outer fence       |
| [MD078](md078.md) | Missing chunk labels | Executable Quarto chunks should have a label             |
| [MD079](md079.md) | Chunk label spaces   | Quarto chunk labels must not contain whitespace          |
| [MD101](md101.md) | Closing fence indent | Closing code fences should be indented like their opener |

## Link and Image Rules

| Rule ID           | Rule Name              | Description                                           |
| ----------------- | ---------------------- | ----------------------------------------------------- |
| [MD011](md011.md) | Reversed link          | Reversed link syntax                                  |
| [MD034](md034.md) | No bare URLs           | Bare URL used                                         |
| [MD039](md039.md) | No space in links      | Spaces inside link text                               |
| [MD042](md042.md) | No empty links         | No empty links                                        |
| [MD045](md045.md) | No alt text            | Images should have alternate text                     |
| [MD051](md051.md) | Link fragments         | Link fragments should be valid heading IDs            |
| [MD052](md052.md) | Reference links images | References should be defined                          |
| [MD053](md053.md) | Link image definitions | Link and image reference definitions should be needed |
| [MD054](md054.md) | Link image style       | Link and image style                                  |
| [MD057](md057.md) | Relative links         | Relative links should exist                           |
| [MD059](md059.md) | Link text              | Link text should be descriptive                       |
| [MD062](md062.md) | Link destination space | No whitespace in link destinations                    |
| [MD095](md095.md) | Link confusables       | Confusable non-ASCII characters in link destinations  |
| [MD102](md102.md) | Link boundaries        | Links should not cross a configured boundary          |

## Table Rules

| Rule ID           | Rule Name           | Description                                    |
| ----------------- | ------------------- | ---------------------------------------------- |
| [MD055](md055.md) | Table pipe style    | Table pipe style should be consistent          |
| [MD056](md056.md) | Table column count  | Table column count should be consistent        |
| [MD058](md058.md) | Table spacing       | Tables should be surrounded by blank lines     |
| [MD060](md060.md) | Table format        | Table formatting should be consistent          |
| [MD075](md075.md) | Orphaned table rows | Orphaned table rows or headerless pipe content |
| [MD096](md096.md) | Table sort          | Table rows should be sorted by a named column  |
| [MD097](md097.md) | Plain table headers | Table header cells should use plain text       |

## Footnote Rules

| Rule ID           | Rule Name                  | Description                                                |
| ----------------- | -------------------------- | ---------------------------------------------------------- |
| [MD066](md066.md) | Footnote validation        | Footnote references should have definitions and vice versa |
| [MD067](md067.md) | Footnote definition order  | Footnote definitions should appear in order of reference   |
| [MD068](md068.md) | Empty footnote definitions | Footnote definitions should not be empty                   |

## Frontmatter Rules

| Rule ID           | Rule Name                    | Description                                        |
| ----------------- | ---------------------------- | -------------------------------------------------- |
| [MD071](md071.md) | Blank line after frontmatter | Frontmatter should be followed by a blank line     |
| [MD072](md072.md) | Frontmatter key sort         | Frontmatter keys should be sorted (YAML/TOML/JSON) |

## Other Rules

| Rule ID           | Rule Name             | Description                                             |
| ----------------- | --------------------- | ------------------------------------------------------- |
| [MD061](md061.md) | Forbidden terms       | Certain terms should not be used                        |
| [MD073](md073.md) | TOC validation        | Table of Contents should match headings                 |
| [MD074](md074.md) | MkDocs nav validation | Nav entries should point to existing files              |
| [MD083](md083.md) | Mojibake              | Detect mojibake due to encoding issues                  |
| [MD094](md094.md) | Invalid encoding      | File content should be valid UTF-8                      |
| [MD099](md099.md) | Literal Unicode       | Prefer visible Unicode to character references          |
| [MD100](md100.md) | Unnecessary escape    | Flag likely redundant or unintended punctuation escapes |

## Using Rules

Rules can be enabled, disabled, or configured in your rumdl configuration file:

```toml
# Global configuration options
[global]
# List of rules to disable
disable = ["MD013", "MD033"]

# Rule-specific configurations
[MD003]
style = "atx"  # Heading style (atx, atx-closed, setext)

[MD004]
style = "consistent"  # List style (asterisk, plus, dash, consistent)
```

For more information on configuring rumdl, see the [Configuration](#configuration) section.

## Rule Severities

Each rule has a default severity level:

- **error**: Critical issues (broken links, accessibility violations)
- **warning**: Style and convention issues (default for most rules)
- **info**: Low-priority suggestions or issues that formatting will fix

You can customize rule severities in your configuration file:

```toml
[MD013]
severity = "info"  # Downgrade to info (formatting will fix this)
```

Use `--fail-on` to control which severities cause exit code 1:

- `--fail-on any` (default): Exit 1 on any violation
- `--fail-on warning`: Exit 1 on warning or error only
- `--fail-on error`: Exit 1 only on errors
- `--fail-on never`: Always exit 0

## Configuration

You can configure rumdl using a TOML configuration file. Create a default configuration file using:

```bash
rumdl init
```

This generates a `.rumdl.toml` file with default settings that you can customize.
