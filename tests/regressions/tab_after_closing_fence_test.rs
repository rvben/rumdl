//! CommonMark lets spaces and tabs follow a closing code fence, so a document reads
//! the same whichever of the two stands there.

use rumdl_lib::config::{Config, MarkdownFlavor};
use rumdl_lib::rules::all_rules;
use std::process::{Command, Stdio};

/// Problems for many rules, outside code and in it.
const PROSE: &str = "\
# Second title

Visit https://example.com and [x][missing] or [gone](missing.md)  or ![](a.png) $a_b$ [^n].
#No space
<b>raw</b> *a* _b_ Some text.

[^n]: A note
[used]: https://example.com
[used]: https://example.org

* one
- two
   * three

| a | b |
|--|--|
| 1 | 2 | 3 |

{{< highlight go >}}
x
{{< /highlight >}}

```
a
```
## End.
";

/// Constructs that single rules look at, one document each so that they do not hide
/// one another.
const SPECIAL: [&str; 11] = [
    "Text[^2] and[^1].\n\n[^1]: First\n\n[^2]: Second\n",
    "\
Copyright &copy; 2026 &amp; later, $a &copy; b$ and [a &rarr; b](b.md).

## Heading. <!-- c. -->

## \u{201c}Quoted\u{201d}\u{a0}title. ##

<p title='x'>It\u{2019}s \u{201c}raw\u{201d}</p>
<script>let a = \u{201c}b\u{201d};</script>
#\u{a0}Not a heading and $f\u{2019}(x)$ it\u{2019}s
",
    "\
<!-- [a](missing-one.md) and ![b](missing.png) -->

Text <!-- [c](missing-two.md) --> more.

<!--
[d](missing-three.md)

~~~go
[e](missing-four.md)
~~~\t
-->
",
    "\
Text[^b] and[^a].

[^a]: First

    para  \ttext

        indented

[^b]: Second [^c]
    1. one
    lazy

[^c]: Third
",
    "\
{% if x %}
[one]: https://example.com/a
{% endif %}
[two]: https://example.com/b
    'title
    continued &amp; more'
[two]: https://example.com/c 'dup
title'
[ONE]: <https://example.com/d> \"dup &copy;\"

[one][] [two][] [three]

paragraph
[three]: https://example.com
",
    "\
<!-- tabs-open -->

### One

text

### Two

<!-- tabs-close -->

> #### Tip {: .tip}
>
> text

# Top

### Skipped
",
    "\
one line  \nsecond line  \nthird   \n\n\
<b>raw  \nhtml</b>  \nlast $a  \nb$
",
    "\
??? note \"T\"

    [a](b(c.md) `x` <script>a = \u{201c}b\u{201d}</script>

    | a [b](c | d) `e` |
    |---|
    | f |

{: .x }
<div markdown>
*a*

<span>*b*
</span>
</div>
",
    "\
- a very long line that goes on well beyond the width of eighty characters which this rule allows by default
lazy continuation of the item

      more text of the item that is much longer than the width of eighty characters allowed by default here

> - # Heading in an item in a quote that is much longer than the eighty characters allowed by default here
> 1. item
> lazy
",
    "\
a | b
--|--
`x | y` | [z](q.md)

text
| c |
| - |
| <b> |

\u{4e2d}$\u{6587}a$b\u{4e2d}`c`d ==a `b` c== [^z] <!-- x -->
",
    "\
**Use C++.**  Next sentence. ~~Drop it.~~  Another one.

<img src=\"https://\u{435}xample.com/p.png\">

https://\u{435}xample.com and [a]: <https://\u{435}xample.com>
",
];

/// `@` is the whitespace after a closing fence.
const FENCED: [&str; 12] = [
    "# One\n\n```go\na\n```@\n",
    "# One\n\n```go\na\n```@\n```go\nb\n```@\n",
    "# One\n\n~~~go\na\n~~~~~@\n\n",
    "# One\n\n````md\n```\na\n```\n````@\n\n",
    "# One\n\n> ```go\n> a\n> ```@\n>\n> text\n\n",
    "# One\n\n- ```go\n  a\n  ```@\n\n  text\n\n",
    "# One\n\n1. > - ```go\n   >   a\n   >   ```@\n\n",
    "# One\n\nNote[^1].\n\n[^1]: Text\n\n    ```go\n    a\n    ```@\n\n",
    "---\ntitle: x\n---\n\n# One\n\n   ```go\n   a\n   ```@\n\n",
    "# One\n\n```@\na\n```@\n\n",
    "# One\n\n!!! note\n\n    ```go\n    a\n    ```@\n\n    text\n\n",
    "# One\n\n<div markdown=\"1\">\n\n```go\na\n```@\n\n</div>\n\n",
];

/// The defaults, then the options that make rules parse more.
const CONFIGS: [&str; 2] = [
    "",
    "[MD001]\nexdoc-headings = true\n[MD009]\nhard-break-style = \"backslash\"\n[MD013]\nreflow = true\nreflow-mode = \"normalize\"\n[MD054]\ninline = false\nshortcut = false\n[MD064]\nallow-sentence-double-space = true\n",
];

/// Every finding, except those of the two rules about whitespace on the fence itself.
fn findings(content: &str, flavor: MarkdownFlavor, options: &str) -> Vec<String> {
    let mut config: Config = toml::from_str(options).unwrap();
    config.global.flavor = flavor;
    let lines: Vec<&str> = content.lines().collect();
    let on_fence = |line: usize| lines[line - 1].trim_end().ends_with(['`', '~']);
    // Relative links are only checked in a document that has a place.
    let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/tabbed.md");
    let result = rumdl_lib::lint(content, &all_rules(&config), false, flavor, Some(source), Some(&config)).unwrap();
    let mut found: Vec<String> = result
        .iter()
        .filter(|warning| !matches!(warning.rule_name.as_deref(), Some("MD009" | "MD010")) || !on_fence(warning.line))
        .map(|warning| {
            // A replacement can hold the closing fence's line. What it writes around the
            // whitespace has to agree.
            let fix = warning
                .fix
                .as_ref()
                .map(|fix| (fix.range.clone(), fix.replacement.replace('\t', " ")));
            format!(
                "{:?} {}:{}-{}:{} {} {fix:?}",
                warning.rule_name, warning.line, warning.column, warning.end_line, warning.end_column, warning.message
            )
        })
        .collect();
    found.sort();
    found
}

macro_rules! tab_reading_per_flavor {
    ($($name:ident: $flavor:ident,)*) => {
        const _: fn(MarkdownFlavor) = |flavor| match flavor {
            $(MarkdownFlavor::$flavor => (),)*
        };

        mod every_rule_reads_a_tab_after_a_closing_fence_as_a_space {
            use super::*;
            $(#[test]
            fn $name() {
                check_every_rule_reads_a_tab_as_a_space(MarkdownFlavor::$flavor);
            })*
        }
    };
}

tab_reading_per_flavor! {
    standard: Standard,
    hugo: Hugo,
    kramdown: Kramdown,
    obsidian: Obsidian,
    mkdocs: MkDocs,
    pandoc: Pandoc,
    quarto: Quarto,
    myst: MyST,
    azure_devops: AzureDevOps,
    mdx: MDX,
    mdg: MDG,
    gh_aw: GhAw,
}

fn check_every_rule_reads_a_tab_as_a_space(flavor: MarkdownFlavor) {
    let compare = |document: &dyn Fn(&str) -> String, spaced: &str, tabbed: &str, flavor, options| {
        let expected = findings(&document(spaced), flavor, options);
        assert_eq!(
            findings(&document(tabbed), flavor, options),
            expected,
            "{flavor:?} {options:?} {:?}",
            document(tabbed)
        );
        expected
    };
    for template in FENCED {
        for (tabbed, spaced) in [("\t", " "), (" \t", "  "), ("\t \t", "   ")] {
            for newline in ["\n", "\r\n"] {
                let document = |blank: &str| format!("{template}{PROSE}").replace('@', blank).replace('\n', newline);
                let expected = compare(&document, spaced, tabbed, flavor, "");
                assert!(
                    expected.iter().any(|finding| finding.contains("MD034")),
                    "the prose is read in {flavor:?}: {template:?}"
                );
            }
        }
    }
    for special in SPECIAL {
        for options in CONFIGS {
            let document = |blank: &str| format!("# One\n\n```go\na\n```{blank}\n\n{special}");
            compare(&document, " ", "\t", flavor, options);
        }
    }
}

#[test]
fn exported_nodes_end_at_a_tabbed_closer() {
    let nodes = |blank: &str| {
        let source = format!("# One\n\n```go\na\n```{blank}\n\ntext\n\n## Two\n");
        let nodes = rumdl_lib::custom_rules::export("a.md", &source).unwrap().nodes;
        nodes.iter().map(|node| (node.kind, node.range)).collect::<Vec<_>>()
    };
    assert_eq!(nodes("\t"), nodes(" "));
    assert_eq!(nodes("\t").iter().filter(|(kind, _)| *kind == "heading").count(), 2);
}

#[test]
fn a_paragraph_after_a_tabbed_closer_reflows() {
    let long = "word ".repeat(20);
    let content = format!("```\n{long}\n```\t\n\n{}\n", long.trim_end());
    let reflow = |line| rumdl_lib::utils::text_reflow::reflow_paragraph_at_line(&content, line, 40);
    let result = reflow(5).unwrap();
    assert_eq!(result.start_byte, content.find("\n\n").unwrap() + 2);
    assert!(result.reflowed_text.lines().count() > 1);
    // The long line of the code itself stays.
    assert!(reflow(2).is_none());
}

fn fmt(content: &str) -> String {
    use std::io::Write;
    let mut child = Command::new(env!("CARGO_BIN_EXE_rumdl"))
        .args(["fmt", "--isolated", "--no-cache", "--silent", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(content.as_bytes()).unwrap();
    String::from_utf8(child.wait_with_output().unwrap().stdout).unwrap()
}

#[test]
fn formatting_adds_no_fence_after_a_tabbed_closer() {
    let closed = "# Title\n\n```go\na\n```\t\n\nVisit <https://example.com>\nnow.\n";
    assert_eq!(fmt(closed), closed);
    // The block really is open here, and stays the control for the case above.
    assert_eq!(fmt("# Title\n\n```go\na\n"), "# Title\n\n```go\na\n```\n");
}
