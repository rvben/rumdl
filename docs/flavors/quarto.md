---
description: "Lint Quarto and R Markdown files with rumdl while preserving executable cells, citations, shortcodes, divs, and Pandoc syntax."
---

# Lint Quarto and R Markdown with rumdl

rumdl automatically selects its `quarto` flavor for `.qmd` and `.Rmd` files.
The flavor recognizes executable cells, citations, shortcodes, callout divs,
math, and the underlying Pandoc syntax while keeping normal Markdown checks
active.

```bash
rumdl check manuscript.qmd
```

> **Built on Pandoc.** The Quarto flavor includes all
> [Pandoc-flavor](pandoc.md) syntax: fenced divs, attribute lists,
> citations, footnotes, definition lists, math, raw format blocks, grid
> and multi-line tables, line blocks, sub/superscripts, example lists,
> and bracketed spans. The sections below describe what Quarto adds on
> top of Pandoc: executable code blocks, shortcodes, and Quarto-specific
> div patterns.

## Supported Patterns

### Cell Options

Quarto code cell options using `#|` syntax:

````markdown
```{python}
#| label: fig-example
#| fig-cap: "Example figure"
import matplotlib.pyplot as plt
plt.plot([1, 2, 3])
```
````

**Affected rules**: MD038 (code spans), MD040 (fenced code language)

### Executable Code Blocks

Code blocks with language in braces:

````markdown
```{r}
summary(data)
```

```{python}
print("Hello")
```
````

**Affected rules**: MD040 (fenced code language)

### Pandoc Citations

Quarto supports Pandoc citation syntax:

```markdown
According to @smith2020, the results show...

Multiple citations [@smith2020; @jones2021] confirm this.

Suppress author: [-@smith2020] showed...

In-text: @smith2020 [p. 42] argues that...
```

**Affected rules**: MD042 (empty links), MD051 (link fragments), MD052 (reference links)

### Shortcodes

Quarto/Hugo shortcodes are recognized:

```markdown
{{< video https://youtube.com/watch?v=xxx >}}

{{< include _content.qmd >}}

{{% callout note %}}
This is a callout.
{{% /callout %}}
```

**Affected rules**: MD034 (bare URLs - URLs in shortcodes not flagged), MD042, MD051, MD052

### Links between included files

Run `rumdl check .` with the main document and its partials in the same
scan. For example, `slides.qmd` can assemble two sections with
[Quarto includes](https://quarto.org/docs/authoring/includes.html).

```markdown
{{< include _results.qmd >}}

{{< include _summary.qmd >}}
```

If `_results.qmd` contains `## Results {#sec-results}`, [MD051](../md051.md)
accepts `[the results](#sec-results)` in `_summary.qmd` and in `slides.qmd`.
A partial can also link back to a heading in the main document. When several
documents include the same partial, an anchor in any of them satisfies a link
in that partial. The main documents still have separate sets of anchors.

Put each include on its own line and separate it from surrounding prose with
blank lines. Consecutive includes can share a block. Includes inside code
blocks, HTML comments or other shortcodes do not contribute Markdown anchors.
Nested paths are relative to the main document's directory. A leading `/`
starts at the nearest `_quarto.yml` above the main document.

Only files in the scan contribute anchors. For a link in a `.md` partial to
use this lookup, select the Quarto flavor for that file too. Checking
`_summary.qmd` alone still reports the missing anchor. So does checking a
partial that no document includes. A link with a file path, such as
`other.qmd#results`, keeps its usual cross-file checks.

Automatic heading IDs are numbered in the order Quarto assembles the
document. If both partials contain `## Results` without an explicit ID, the
first heading is `#results` and the second is `#results-1`. Including the
same partial twice also introduces a second occurrence. An explicit heading
ID keeps its name and reserves it for subsequent automatic IDs. For example,
if `#results-1` is already taken, the next duplicate uses `#results-2`.

MD051 uses the indexed source and does not run Quarto filters. An ID created
or changed by a filter can differ from the ID seen by the linter. Give a
heading that contains a shortcode an explicit ID if other files link to it.
Quarto uses internal placeholders when generating IDs for such headings.

### Div Blocks and Callouts

Quarto div syntax with attributes:

```markdown
::: {.callout-note}
This is a note callout.
:::

::: {.column-margin}
Marginal content here.
:::

::: {#fig-layout layout-ncol=2}
![Caption A](imageA.png)

![Caption B](imageB.png)
:::
```

**Affected rules**: MD031 (blanks around fences)

### Math Blocks

LaTeX math blocks are recognized and excluded from emphasis checking:

```markdown
$$
E = mc^2
$$

Inline math $\alpha + \beta$ is also recognized.
```

**Affected rules**: MD037 (no space in emphasis), MD049 (emphasis style), MD050 (strong style)

## Rule Behavior Changes

| Rule  | Standard Behavior           | Quarto Behavior                          |
| ----- | --------------------------- | ---------------------------------------- |
| MD034 | Flag all bare URLs          | Skip URLs inside shortcodes              |
| MD037 | Check emphasis spacing      | Skip math blocks                         |
| MD038 | Check all code spans        | Handle Quarto-specific syntax            |
| MD040 | Standard language detection | Recognize `{language}` exec chunks, `{=format}` raw blocks, and `{.class …}` code attributes |
| MD042 | Flag empty links            | Skip citations and shortcodes            |
| MD049 | Check emphasis consistency  | Skip math blocks                         |
| MD050 | Check strong consistency    | Skip math blocks                         |
| MD051 | Validate link fragments     | Resolve fragments across includes and skip citations and shortcodes |
| MD052 | Flag undefined references   | Skip citations and shortcodes            |

## Limitations

- Complex Pandoc filter syntax may not be fully recognized
- YAML front matter extensions are parsed as standard YAML

## Configuration

```toml
[global]
flavor = "quarto"
```

Or auto-detect by file extension:

```toml
[per-file-flavor]
"**/*.qmd" = "quarto"
"**/*.Rmd" = "quarto"
```

Note: `.qmd` and `.Rmd` files are auto-detected as Quarto flavor by default.

## When to Use

Use the Quarto flavor when:

- Writing Quarto documents (`.qmd`)
- Writing RMarkdown documents (`.Rmd`)
- Creating scientific publications with citations
- Using Jupyter notebooks converted to Quarto

## See Also

- [Flavors Overview](../flavors.md) - Compare all flavors
- [Quarto Documentation](https://quarto.org/)
