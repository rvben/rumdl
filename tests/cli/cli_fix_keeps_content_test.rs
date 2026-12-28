//! `rumdl fmt` must not change what a document says: a heading keeps a `#` that
//! is part of its text, a badge in a heading keeps its link, and the body of a
//! Hugo `highlight` shortcode, which Hugo passes to its code renderer, keeps
//! every byte.

use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
use std::fs;
use std::process::Command;
use tempfile::tempdir;

fn fmt(content: &str, args: &[&str]) -> String {
    let dir = tempdir().unwrap();
    let path = dir.path().join("doc.md");
    fs::write(&path, content).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
        .args(["fmt", "--isolated", "--no-cache"])
        .args(args)
        .arg(&path)
        .output()
        .expect("run rumdl fmt");
    assert!(output.status.success(), "{output:?}");
    fs::read_to_string(&path).unwrap()
}

/// Format, and check that formatting the result again changes nothing.
fn stable(content: &str, args: &[&str]) -> String {
    let once = fmt(content, args);
    assert_eq!(fmt(&once, args), once, "not idempotent for {content:?}");
    once
}

/// The rendered text of each heading.
fn headings(content: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut inside = false;
    for event in Parser::new_ext(content, Options::empty()) {
        match event {
            Event::Start(Tag::Heading { .. }) => {
                inside = true;
                found.push(String::new());
            }
            Event::End(TagEnd::Heading(_)) => inside = false,
            Event::Text(text) | Event::Code(text) if inside => found.last_mut().unwrap().push_str(&text),
            _ => {}
        }
    }
    found
}

fn warnings(content: &str, rule: &str) -> usize {
    let dir = tempdir().unwrap();
    let path = dir.path().join("doc.md");
    fs::write(&path, content).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
        .args(["check", "--isolated", "--no-cache", "--enable", rule])
        .arg(&path)
        .output()
        .expect("run rumdl check");
    String::from_utf8_lossy(&output.stdout)
        .matches(&format!("[{rule}]"))
        .count()
}

#[test]
fn a_trailing_hash_in_heading_text_is_kept() {
    for heading in [
        "## C#",
        "# C#",
        "# Learn F#",
        "# ASP.NET/C#",
        "## Learn C#",
        "### C++ and C#",
        "## Issue#",
        "### C##",
        "## [C#](u) and C#",
        "## `x` C#",
        "### <a id=\"csharp\"></a>C#",
        "## C# {#csharp}",
    ] {
        let source = format!("{heading}\n");
        assert_eq!(warnings(&source, "MD020"), 0, "{heading}");
        let result = stable(&source, &["--enable", "MD020"]);
        assert_eq!(result, source, "{heading}");
        assert_eq!(headings(&result), headings(&source), "{heading}");
    }
    for source in ["> ## C#\n", "- x\n\n  ## C#\n"] {
        assert_eq!(stable(source, &["--enable", "MD020"]), source);
    }
}

#[test]
fn a_heading_missing_its_opening_space_keeps_a_trailing_hash() {
    for (source, expected) in [
        ("##Learn C#\n", "## Learn C#\n"),
        ("#Learn C#\n", "# Learn C#\n"),
        ("##Issue#\n", "## Issue#\n"),
    ] {
        assert_eq!(stable(source, &["--enable", "MD018,MD020"]), expected);
    }
}

#[test]
fn a_closing_sequence_without_its_space_is_still_fixed() {
    for (source, expected) in [
        ("# Heading 1#\n", "# Heading 1 #\n"),
        ("## C# language##\n", "## C# language ##\n"),
        ("### Heading 3###\n", "### Heading 3 ###\n"),
        ("##Heading 2##\n", "## Heading 2 ##\n"),
        ("## Appendix A##\n", "## Appendix A ##\n"),
        ("## Two## {#two}\n", "## Two ## {#two}\n"),
        ("> ## Quoted##\n", "> ## Quoted ##\n"),
    ] {
        assert_eq!(warnings(source, "MD020"), 1, "{source:?}");
        assert_eq!(stable(source, &["--enable", "MD020"]), expected);
    }
}

#[test]
fn a_linked_image_in_a_heading_keeps_its_destination() {
    let config = &["--enable", "MD063"];
    for (source, expected) in [
        (
            "# my tool [![Build Status](https://t.example/a-b.svg)](https://t.example/a-b) usage\n",
            "# My Tool [![Build Status](https://t.example/a-b.svg)](https://t.example/a-b) Usage\n",
        ),
        (
            "# [![build status](a-b.svg)](https://t.example/a-b)\n",
            "# [![build status](a-b.svg)](https://t.example/a-b)\n",
        ),
        (
            "# my tool [![build][img]][some-target]\n\n[img]: a.svg\n[some-target]: u\n",
            "# My Tool [![build][img]][some-target]\n\n[img]: a.svg\n[some-target]: u\n",
        ),
        // Controls: link text is still recased, around its own brackets too.
        ("# see [the docs](a-b.md) now\n", "# See [The Docs](a-b.md) Now\n"),
        (
            "# see [the [old] docs](a-b.md) now\n",
            "# See [The [Old] Docs](a-b.md) Now\n",
        ),
        // A reference in a label holds no destination, but its id stays as written.
        (
            "# [using arr[i][j] in loops](https://t.example/a-b)\n",
            "# [Using Arr[i][j] in Loops](https://t.example/a-b)\n",
        ),
        (
            "# see [the [old docs][some-ref] now](a-b.md) here\n\n[some-ref]: c-d.md\n",
            "# See [The [Old Docs][some-ref] Now](a-b.md) Here\n\n[some-ref]: c-d.md\n",
        ),
        (
            "# see [the [a [b][c-d] e][f-g] now](a-b.md) here\n",
            "# See [The [A [B][c-d] E][f-g] Now](a-b.md) Here\n",
        ),
        (
            "# see [the [old][docs](c-d.md) now](a-b.md) here\n",
            "# See [the [old][docs](c-d.md) now](a-b.md) Here\n",
        ),
        (
            "# see [the [a [b](c-d.md) e][f] now](a-b.md) here\n",
            "# See [the [a [b](c-d.md) e][f] now](a-b.md) Here\n",
        ),
        (
            "# a [broken [the docs](a-b.md) now\n",
            "# A [Broken [The Docs](a-b.md) Now\n",
        ),
        ("# [ı `X` ɪ](a)\n", "# [I `X` Ɪ](a)\n"),
        (
            "# [use ``Foo`bar`` here](foo) and `bar`\n",
            "# [Use ``Foo`bar`` Here](foo) And `bar`\n",
        ),
        ("# <div>a</div> `b c` d\n", "# <div>a</div> `b c` D\n"),
        (
            "# use `{{< highlight go >}}` before code and `{{< /highlight >}}` after it\n",
            "# Use `{{< highlight go >}}` Before Code and `{{< /highlight >}}` After It\n",
        ),
        // The parts of a destination that hold a parenthesis or a space.
        (
            "# see [![badge](img.svg)](docs\\)more.md) now\n",
            "# See [![badge](img.svg)](docs\\)more.md) Now\n",
        ),
        (
            "# see [the docs](<my docs)/a b.md>) now\n",
            "# See [The Docs](<my docs)/a b.md>) Now\n",
        ),
        (
            "# see [the docs](a(b(c)d)e.md \"a title) or \\\" so\") now\n",
            "# See [The Docs](a(b(c)d)e.md \"a title) or \\\" so\") Now\n",
        ),
        (
            "# see [the docs](a.md (a \\) title)) now\n",
            "# See [The Docs](a.md (a \\) title)) Now\n",
        ),
        // Not a link, but written like one.
        (
            "# see [the docs](my docs.md) now\n",
            "# See [The Docs](my docs.md) Now\n",
        ),
        (
            "# [docs](release(candidate )/quick-start.md) now\n",
            "# [Docs](release(candidate )/quick-start.md) Now\n",
        ),
        // The second label is a link of its own unless a definition names it. Its
        // text and destination are safe either way when both are kept.
        (
            "# [release [beta]][docs](quick-start.md)\n",
            "# [Release [Beta]][docs](quick-start.md)\n",
        ),
        (
            "# [see][docs](quick-start.md)\n\n[docs]: u\n",
            "# [See][docs](quick-start.md)\n\n[docs]: u\n",
        ),
        (
            "# [![a b](c-d.svg)][docs](quick-start.md) now\n",
            "# [![a b](c-d.svg)][docs](quick-start.md) Now\n",
        ),
        (
            "# ![my caption][ı](extra) more\n\n[ı]: badge.svg\n",
            "# ![my caption][ı](extra) More\n\n[ı]: badge.svg\n",
        ),
        (
            "# [see][the ![a b](c-d.svg)](quick-start.md) now\n",
            "# [See][the ![a b](c-d.svg)](quick-start.md) Now\n",
        ),
        ("# [see][docs] (some text)\n", "# [See][docs] (Some Text)\n"),
        // A reference holds no bracket that is not escaped.
        (
            "# [beta][release [v2] notes](<release-notes>)\n",
            "# [Beta][Release [V2] Notes](<release-notes>)\n",
        ),
        (
            "# [see][a \\] b c](quick-start.md) now\n\n[a \\] b c]: u\n",
            "# [See][a \\] b c](quick-start.md) Now\n\n[a \\] b c]: u\n",
        ),
        // One of two tags is an example.
        (
            "# use `{{< highlight go >}}` before code and {{< /highlight >}} after it\n",
            "# Use `{{< highlight go >}}` Before Code and {{< /highlight >}} After It\n",
        ),
        (
            "# use {{< highlight go >}} before code and `{{< /highlight >}}` after it\n",
            "# Use {{< highlight go >}} Before Code and `{{< /highlight >}}` After It\n",
        ),
        (
            "# [use <b>a `x y` b</b> and `c d` now](u)\n",
            "# [Use <b>a `x y` b</b> and `c d` Now](u)\n",
        ),
        (
            "# [use \u{e000}0\u{e000} and `c d` now](u)\n",
            "# [Use \u{e000}0\u{e000} and `c d` Now](u)\n",
        ),
        // Code and HTML in link text are kept, and a bracket in one pairs with
        // nothing.
        (
            "# use [the `arr[i] is` method](a-b.md) now\n",
            "# Use [The `arr[i] is` Method](a-b.md) Now\n",
        ),
        (
            "# [custom <!-- [ --> name](my-link)\n",
            "# [Custom <!-- [ --> Name](my-link)\n",
        ),
        (
            "# [custom <b title=\"a ]\">x y</b> name](my-link)\n",
            "# [Custom <b title=\"a ]\">x y</b> Name](my-link)\n",
        ),
    ] {
        assert_eq!(stable(source, config), expected);
    }
}

#[test]
fn math_in_a_heading_is_kept() {
    let config = &["--enable", "MD063"];
    for (source, expected) in [
        (
            "# the interval $a_n + b$ is here\n",
            "# The Interval $a_n + b$ Is Here\n",
        ),
        ("# the sum $$a + b$$ of it\n", "# The Sum $$a + b$$ of It\n"),
        ("# $x$ of the thing\n", "# $x$ of the Thing\n"),
        ("# the $n$th element\n", "# The $n$th Element\n"),
        ("# where $a<b$ and $c>d$ hold\n", "# Where $a<b$ and $c>d$ Hold\n"),
        (
            "# see [the $a b$ docs](a-b.md) now\n",
            "# See [The $a b$ Docs](a-b.md) Now\n",
        ),
        // A bracket in math pairs with nothing.
        (
            "# ![interval $[a,b)$ on the left](plot.png)\n",
            "# ![interval $[a,b)$ on the left](plot.png)\n",
        ),
        (
            "# see [the $]a,b]$ docs](a-b.md) now\n",
            "# See [The $]a,b]$ Docs](a-b.md) Now\n",
        ),
        ("# all $f[a](b)$ of $x_y$\n", "# All $f[a](b)$ of $x_y$\n"),
        ("# $2x$ and $3 to-$4 big\n", "# $2x$ and $3 to-$4 Big\n"),
        // Controls: a price is no math, and code before the text is no word of it.
        ("# from $5 up to $10 total\n", "# From $5 up to $10 Total\n"),
        ("# `x` of the thing\n", "# `x` Of the Thing\n"),
    ] {
        assert_eq!(stable(source, config), expected);
    }
}

/// A `$` in a link target, a URL, code or HTML ends no math that a price before it
/// would open, so the words between are recased and the target is not.
#[test]
fn a_dollar_in_a_target_or_code_ends_no_math() {
    let config = &["--enable", "MD063"];
    for (source, expected) in [
        (
            "# save $5 with [guide](promo-$5-code.md)\n",
            "# Save $5 with [Guide](promo-$5-code.md)\n",
        ),
        (
            "# save $5 [see][p-$q_r] go\n\n[p-$q_r]: u\n",
            "# Save $5 [See][p-$q_r] Go\n\n[p-$q_r]: u\n",
        ),
        (
            "# save $5 [promo$](quick-start.md) x\n",
            "# Save $5 [Promo$](quick-start.md) X\n",
        ),
        (
            "# save $5 with ![a$ b](promo-$5-code.png) now\n",
            "# Save $5 with ![a$ b](promo-$5-code.png) Now\n",
        ),
        (
            "# save $5 with `$discount_code` now\n",
            "# Save $5 with `$discount_code` Now\n",
        ),
        (
            "# save $5 with <a href=\"$x_y\"> now\n",
            "# Save $5 with <a href=\"$x_y\"> Now\n",
        ),
        (
            "# cost $5 or <HTTPS://x.y/$foo_bar>\n",
            "# Cost $5 or <HTTPS://x.y/$foo_bar>\n",
        ),
        (
            "# cost $5 or HTTPS://x.y/$foo_bar now\n",
            "# Cost $5 or HTTPS://x.y/$foo_bar Now\n",
        ),
        (
            "# save $5 here <MAILTO:a$b@C.EXAMPLE> now\n",
            "# Save $5 Here <MAILTO:a$b@C.EXAMPLE> Now\n",
        ),
        // Math right after a target that holds a `$`.
        (
            "# see [docs][c$d]$[a,b)$ now\n\n[c$d]: u\n",
            "# See [Docs][c$d]$[a,b)$ Now\n\n[c$d]: u\n",
        ),
        // A digit after the second `$` makes it a price.
        ("# save $5 with promo-$5-code\n", "# Save $5 with Promo-$5-Code\n"),
        // Code between the brackets of a wikilink is code.
        ("# use [[`get_user`]] now\n", "# Use [[`get_user`]] Now\n"),
    ] {
        assert_eq!(stable(source, config), expected);
    }
}

#[test]
fn an_autolink_in_a_heading_is_kept() {
    for link in [
        "<https://example.org/`quick-start`>",
        "<https://example.org/a_b/quick-start>",
        "<first.last@example.org>",
    ] {
        for (style, before, after) in [
            ("title_case", "Go to", "Right Now"),
            ("sentence_case", "Go to", "right now"),
            ("all_caps", "GO TO", "RIGHT NOW"),
        ] {
            let dir = tempdir().unwrap();
            let config = dir.path().join("rumdl.toml");
            fs::write(
                &config,
                format!("[global]\nenable = [\"MD063\"]\n[MD063]\nstyle = \"{style}\"\n"),
            )
            .unwrap();
            let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
                .args(["fmt", "--no-cache", "--stdin", "--config"])
                .arg(&config)
                .stdin(fs::File::open(write(&dir, &format!("# go to {link} right now\n"))).unwrap())
                .output()
                .expect("run rumdl fmt");
            assert_eq!(
                String::from_utf8_lossy(&output.stdout),
                format!("# {before} {link} {after}\n")
            );
        }
    }
    // It is the first word of a heading it opens.
    assert_eq!(
        stable("# <https://example.org> of the thing\n", &["--enable", "MD063"]),
        "# <https://example.org> of the Thing\n"
    );
}

/// The end of a word that starts in code, math or markup is not a word of its own.
#[test]
fn the_end_of_a_word_in_a_heading_is_not_capitalized() {
    let config = ["--enable", "MD063"];
    for start in [
        "`vec`",
        "$x$",
        "<b>x</b>",
        "<https://example.org>",
        "[Name](x)",
        "![x](y)",
    ] {
        for end in ["'s", "\u{2019}s", "'ll,"] {
            assert_eq!(
                stable(&format!("# the {start}{end} derivative\n"), &config),
                format!("# The {start}{end} Derivative\n")
            );
        }
    }
    for start in ["`vec`", "$x$", "[Name](x)"] {
        assert_eq!(
            stable(&format!("# the {start}s of old\n"), &config),
            format!("# The {start}s of Old\n")
        );
    }
    // What follows the end of a word, or stands apart from it, is a word of its own.
    for (before, after) in [
        ("<a id=\"x\"></a>name of it", "<a id=\"x\"></a>Name of It"),
        ("the `x`'small' one", "The `x`'Small' One"),
        ("the `x` 's one", "The `x` 'S One"),
        ("`x`'s of the thing", "`x`'s of the Thing"),
        ("the [api](x)AI's tools", "The [Api](x)AI's Tools"),
        ("the `x`es' and `x`s'll", "The `x`es' and `x`s'll"),
        ("intro<br>'hello world'", "Intro<br>'Hello World'"),
        // A link's label is read the same way.
        ("[using `API`s today](x.md)", "[Using `API`s Today](x.md)"),
        ("[the `x`'s name](x.md)", "[The `x`'s Name](x.md)"),
        ("[the $x$'s name](x.md)", "[The $x$'s Name](x.md)"),
        ("[a `x`<b>y</b>'s name](x.md)", "[A `x`<b>y</b>'s Name](x.md)"),
        ("[the <b>x</b>name of](x.md)", "[The <b>x</b>Name Of](x.md)"),
        ("[the `x`'small' one](x.md)", "[The `x`'Small' One](x.md)"),
    ] {
        assert_eq!(stable(&format!("# {before}\n"), &config), format!("# {after}\n"));
    }
}

/// A tag in a link's destination or title is part of the link, so it starts no
/// element that would reach into the next one.
#[test]
fn a_tag_in_a_link_title_is_no_element() {
    for (source, expected) in [
        (
            "# [open](open-tag.md \"<div>\") [close](close-tag.md \"</div>\")\n",
            "# [Open](open-tag.md \"<div>\") [Close](close-tag.md \"</div>\")\n",
        ),
        (
            "# [open](<open-tag.md?<b>) some text [close](close-tag.md \"</b>\")\n",
            "# [Open](<open-tag.md?<b>) Some Text [Close](close-tag.md \"</b>\")\n",
        ),
        // A `](` in the attribute of a real tag starts no destination.
        (
            "# [a <b title=\"](\">keep this</b> (some text) [close](close-tag.md)\n",
            "# [A <b title=\"](\">keep this</b> (Some Text) [Close](close-tag.md)\n",
        ),
    ] {
        assert_eq!(stable(source, &["--enable", "MD063"]), expected);
    }
}

/// Text that the default rules would rewrite if it were Markdown.
const BODY: &str = "#include <stdio.h>\n#define X 1\n\n\n/* http://example.com/x */\nint  a[] = {1};\n* p = 3;\n    call();\n***bold***\n| a|b |\n|-|-|\n<b>x</b>\n[t]( u )\n1) one\n3) two\ntrailing   \n";

#[test]
fn a_highlight_shortcode_body_is_code() {
    for (open, close) in [
        ("{{< highlight c >}}", "{{< /highlight >}}"),
        ("{{% highlight c %}}", "{{% /highlight %}}"),
        ("{{<highlight c \"linenos=table\">}}", "{{</highlight>}}"),
        ("{{< highlight c\n  linenos=table >}}", "{{< /highlight >}}"),
    ] {
        for before in ["Text.\n\n", "- item\n\n"] {
            let source = format!("# Title\n\n{before}{open}\n{BODY}{close}\n\nAfter.\n");
            assert_eq!(stable(&source, &[]), source);
        }
    }
}

#[test]
fn markdown_around_a_highlight_shortcode_is_still_formatted() {
    let source = format!(
        "# Title\n\n*  one\n\n{{{{< highlight c >}}}}\n{BODY}{{{{< /highlight >}}}}\n\n##After  text\n\n+  two\n"
    );
    let result = stable(&source, &[]);
    assert!(result.contains(BODY), "{result}");
    assert!(result.contains("\n## After text\n"), "{result}");
    assert!(result.contains("\n* one\n"), "{result}");
    assert!(result.contains("\n* two\n") || result.contains("\n+ two\n"), "{result}");
}

#[test]
fn a_fence_inside_a_highlight_body_does_not_reach_past_it() {
    let source = "# Title\n\n{{< highlight md >}}\n```\n#x\n~~~\n{{< /highlight >}}\n\n#After\n";
    let expected = "# Title\n\n{{< highlight md >}}\n```\n#x\n~~~\n{{< /highlight >}}\n\n# After\n";
    assert_eq!(stable(source, &["--enable", "MD018,MD031,MD040,MD046,MD048"]), expected);
}

#[test]
fn a_shortcode_hidden_by_an_open_fence_in_an_earlier_body_is_still_code() {
    let source = "# Title\n\n{{< highlight md >}}\n```\n{{< /highlight >}}\n\n##Between\n\n{{< highlight c >}}\n#include <a.h>\n* p = 3;\n{{< /highlight >}}\n";
    assert_eq!(stable(source, &[]), source.replace("##Between", "## Between"));
}

/// The line scan reads the first body's fence as open to the end of the document,
/// which puts the later closing tag in it. The tag is no example.
#[test]
fn code_on_one_line_after_a_body_that_opens_a_fence_is_code() {
    let body = "{{< highlight md >}}\n```\ncode\n{{< /highlight >}}";
    let source =
        format!("# T\n\n{body}\n\ntext {{{{< highlight js >}}}}const s = \"a  b\";{{{{< /highlight >}}}} end\n");
    assert_eq!(stable(&source, &[]), source);
    // Control: the same tag closed only by an example in a real fence, which the
    // first body's fence would close.
    let source = format!(
        "# T\n\n{body}\n\nName {{{{< highlight js >}}}} here.\n\n##After\n\n```text\n{{{{< /highlight >}}}}\n```\n"
    );
    assert_eq!(stable(&source, &[]), source.replace("##After", "## After"));
}

#[test]
fn every_body_that_opens_a_fence_is_code() {
    for count in 1..10 {
        let blocks: Vec<String> = (0..count)
            .map(|n| format!("{{{{< highlight c >}}}}\n```\n#x{n}\n{{{{< /highlight >}}}}\n"))
            .collect();
        let source = format!("# Title\n\n{}", blocks.join("\n"));
        assert_eq!(stable(&source, &[]), source, "{count} shortcodes");
    }
}

#[test]
fn a_shortcode_in_a_real_fence_after_a_body_that_opens_one_is_an_example() {
    let source = "# Title\n\n{{< highlight c >}}\n```\n#x\n{{< /highlight >}}\n\n```text\n{{< highlight c >}}\n```\n\n##Between\n\n```text\n{{< /highlight >}}\n```\n";
    assert_eq!(stable(source, &[]), source.replace("##Between", "## Between"));
}

/// An opening tag that nothing closes shows no second body.
#[test]
fn a_fence_that_shows_an_unclosed_tag_is_an_example() {
    let source = "# Title\n\n{{< highlight sh >}}\n\n```md\n{{< /highlight >}}\n#Comment\n{{< highlight python >}}\n```\n\n##After\n";
    assert_eq!(stable(source, &[]), source.replace("##After", "## After"));
}

#[test]
fn a_shortcode_in_a_code_span_that_wraps_opens_nothing() {
    let source = "# Title\n\nWrite `an opening\n{{< highlight c >}}` tag first.\n\n##Text\n\nEnd it with `{{< /highlight >}}`.\n";
    assert_eq!(stable(source, &[]), source.replace("##Text", "## Text"));
}

#[test]
fn a_highlight_body_in_a_container_is_code() {
    for source in [
        "# Title\n\n> {{< highlight c >}}\n> #include <a.h>\n> int  a;\n>\n>\n> * p = 3;\n> {{< /highlight >}}\n",
        "# Title\n\n1. one\n\n   {{< highlight yaml >}}\n   #comment\n   * a:  1\n\n\n     - b\n   {{< /highlight >}}\n\n2. two\n",
        "# Title\n\n- one\n  {{< highlight sh >}}\n#comment\n* b\n  {{< /highlight >}}\n- two\n",
    ] {
        assert_eq!(stable(source, &[]), source);
    }
}

#[test]
fn text_that_is_not_a_highlight_body_is_still_formatted() {
    for (source, expected) in [
        // Never closed.
        ("{{< highlight c >}}\n\n##Text\n", "{{< highlight c >}}\n\n## Text\n"),
        // Closed by a tag whose own delimiters do not match.
        (
            "{{< highlight c >}}\n\n##Text\n\n{{< /highlight %}}\n",
            "{{< highlight c >}}\n\n## Text\n\n{{< /highlight %}}\n",
        ),
        // Another shortcode, whose body can hold Markdown.
        (
            "{{< note >}}\n\n##Text\n\n{{< /note >}}\n",
            "{{< note >}}\n\n## Text\n\n{{< /note >}}\n",
        ),
        // Named in a code span, not opened.
        (
            "`{{< highlight c >}}`\n\n##Text\n\n`{{< /highlight >}}`\n",
            "`{{< highlight c >}}`\n\n## Text\n\n`{{< /highlight >}}`\n",
        ),
        // Escaped, as Hugo's own documentation writes it.
        (
            "{{</* highlight c */>}}\n\n##Text\n\n{{</* /highlight */>}}\n",
            "{{</* highlight c */>}}\n\n## Text\n\n{{</* /highlight */>}}\n",
        ),
    ] {
        assert_eq!(stable(source, &["--enable", "MD018"]), expected);
    }
}

#[test]
fn a_highlight_shortcode_on_one_line_is_code() {
    let config = &["--enable", "MD038,MD044,MD049,MD050,MD063,MD064"];
    for body in [
        "`foo  bar`",
        "` a `",
        "int  *a = f(\"http://example.com/x\");  __b__ <b>",
        "*a* _b_ __c__ **d** * e *",
    ] {
        for (before, after) in [("Before ", " after."), ("", ""), ("- ", ""), ("## A ", "")] {
            let line = format!("{before}{{{{< highlight c >}}}}{body}{{{{< /highlight >}}}}{after}");
            let source = format!("# Title\n\n{line}\n");
            assert_eq!(stable(&source, &[]), source);
            assert_eq!(stable(&source, config), source);
        }
    }
    let split_tag = "# Title\n\n{{< highlight js\n  linenos=table >}}const msg = `a  b`{{< /highlight >}}\n";
    assert_eq!(stable(split_tag, &[]), split_tag);
    // Prose beside it is still formatted.
    assert_eq!(
        stable(
            "# Title\n\nA  b {{< highlight c >}}x  y{{< /highlight >}} c  d\n",
            &["--enable", "MD064"]
        ),
        "# Title\n\nA b {{< highlight c >}}x  y{{< /highlight >}} c d\n"
    );
}

/// Each rule rewrites the text beside the shortcode and leaves the same text in it.
#[test]
fn a_rule_reads_no_code_on_one_line_as_prose() {
    for (config, text, fixed) in [
        (
            "[global]\nenable = [\"MD011\"]\n",
            "(the docs)[https://example.com/x]",
            "[the docs](https://example.com/x)",
        ),
        (
            "[global]\nenable = [\"MD088\"]\n[MD088]\nnormalize-dashes = true\n",
            "a \u{2014} b",
            "a - b",
        ),
        (
            "[global]\nenable = [\"MD089\"]\n",
            "`x` \u{4f60}World",
            "`x` \u{4f60} World",
        ),
    ] {
        let dir = tempdir().unwrap();
        let path = dir.path().join("rumdl.toml");
        fs::write(&path, config).unwrap();
        for (open, close) in [
            ("{{< highlight c >}}", "{{< /highlight >}}"),
            ("{{% highlight c %}}", "{{% /highlight %}}"),
        ] {
            let nested = format!("{open}a {open}{text}{close} b {text} c{close}");
            let document = |prose: &str| {
                format!("# Title\n\n{prose} then {open}{text}{close} then {prose} and {nested} then {prose}\n")
            };
            let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
                .args(["fmt", "--no-cache", "--stdin", "--config"])
                .arg(&path)
                .stdin(fs::File::open(write(&dir, &document(text))).unwrap())
                .output()
                .expect("run rumdl fmt");
            assert_eq!(String::from_utf8_lossy(&output.stdout), document(fixed), "{config}");
        }
    }
}

fn write(dir: &tempfile::TempDir, content: &str) -> std::path::PathBuf {
    let path = dir.path().join("doc.md");
    fs::write(&path, content).unwrap();
    path
}

#[test]
fn a_shortcode_is_kept_whole_when_sentences_are_split() {
    let dir = tempdir().unwrap();
    let config = dir.path().join("rumdl.toml");
    fs::write(&config, "[MD013]\nreflow = true\nreflow-mode = \"sentence-per-line\"\n").unwrap();
    for shortcode in [
        "{{% note \"A. B! C\" %}}",
        "{{< note \"A. B! C\" >}}",
        "{{% highlight c %}}a. B! C? D{{% /highlight %}}",
        "{{< highlight c >}}a. B! C? D{{< /highlight >}}",
    ] {
        let path = write(&dir, &format!("# Title\n\nSee {shortcode} here. Next one.\n"));
        let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
            .args(["fmt", "--no-cache", "--config"])
            .arg(&config)
            .arg(&path)
            .output()
            .expect("run rumdl fmt");
        assert!(output.status.success(), "{output:?}");
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            format!("# Title\n\nSee {shortcode} here.\nNext one.\n")
        );
    }
}

#[test]
fn an_indented_block_after_a_highlight_body_is_still_code() {
    let source =
        "# Title\n\n{{< highlight c >}}\n\n    a  b\n    {{< /highlight >}}\n\n    x  =  2;\n    #y\n\n##After\n";
    assert_eq!(stable(source, &[]), source.replace("##After", "## After"));
}

#[test]
fn a_shortcode_in_a_fence_does_not_close_one_in_prose() {
    let source = "# Title\n\nStray {{< highlight go >}} here.\n\n```text\n{{< highlight c >}}\na\n{{< /highlight >}}\n#code\n```\n\n##After\n";
    assert_eq!(stable(source, &[]), source.replace("##After", "## After"));
}

#[test]
fn a_closing_tag_shown_as_an_example_closes_nothing() {
    for source in [
        "# Title\n\nWrite {{< highlight sh >}} here.\n\n```markdown\n{{< /highlight >}}\n#Heading\n```\n\n##After\n",
        "# Title\n\n{{< highlight sh >}} opens the block.\n\n```markdown\n{{< /highlight >}}\n#Heading\n```\n\n##After\n",
        "# Title\n\nStart with {{< highlight sh >}}\n\n```markdown\n{{< /highlight >}}\n#Heading\n```\n\n##After\n",
        "# Title\n\nWrite {{< highlight sh >}} here.\n\nThen `{{< /highlight >}}` and `a  b` too.\n\n##After\n",
        "# Title\n\nUse {{< highlight c >}} and `close {{< /highlight >}} int  x` here.\n\n##After\n",
        "# Title\n\n{{< highlight c >}}\n\nType `{{< /highlight >}} https://example.com` to close it.\n\n##After\n",
    ] {
        assert_eq!(stable(source, &[]), source.replace("##After", "## After"));
    }
}

/// A complete fence after an opening tag shows the closing tag as an example. A
/// fence left open in the code of a shortcode does not, wherever its tag stands.
#[test]
fn a_complete_fence_is_told_from_one_a_body_leaves_open() {
    for source in [
        "# Title\n\n{{< highlight c >}}\n\n```text\n{{< /highlight >}}\n#comment\n```\n\n##After\n",
        "# Title\n\n> {{< highlight c >}}\n>\n> ~~~text\n> {{< /highlight >}}\n> #comment\n> ~~~\n\n##After\n",
        "# Title\n\n{{< highlight c >}}\n\n```md\n{{< /highlight >}}\n#highlight\n```\n\n##After\n",
        "# Title\n\n{{< highlight c >}}\n\n```text\n{{< /highlight >}}\n#include <a.h>\n{{% /highlight %}}\n```\n\n##After\n",
        "# Title\n\n{{< highlight c >}}\n\n```md\n{{< /highlight >}}\n{{< highlight sh >}}echo{{< /highlight >}}\n#x\n```\n\n##After\n",
        "# Title\n\n{{< highlight c >}}\n\n```text\n```c\n{{< /highlight >}}\n#x\n```\n\n##After\n",
        "# Title\n\n{{< highlight c >}}\n```\n{{< /highlight >}}\n{{< highlight c >}}x{{< /highlight >}}\n{{< highlight c >}}\n#y\n```\n{{< /highlight >}}\n\n##After\n",
        "# Title\n\nSee {{< highlight md >}}\n#test\n```\nx\n{{< /highlight >}}\n\n##After\n",
        "# Title\n\n> See {{< highlight md >}}\n> #test\n> ```\n> x\n> {{< /highlight >}}\n\n##After\n",
        "# Title\n\n{{< highlight md >}}\n```\n#x\n{{< /highlight >}}\n\n```text\n#y\n```\n\n##After\n",
        "# Title\n\n{{< highlight md >}}\n```\n#x\n{{< /highlight >}}\n\n{{< highlight md >}}\n#y\n```\n{{< /highlight >}}\n\n##After\n",
        "# Title\n\nSee {{< highlight md >}}\n#test\n````\nx\n{{< /highlight >}}\n\n##After\n\n```text\n#y\n```\n",
    ] {
        assert_eq!(stable(source, &[]), source.replace("##After", "## After"));
    }
    assert_eq!(
        stable(
            "# Title\n\n{{< highlight md >}}\n```\n#x\n{{< /highlight >}}\n\n##After\n\n```\n#y\n```\n",
            &[]
        ),
        "# Title\n\n{{< highlight md >}}\n```\n#x\n{{< /highlight >}}\n\n## After\n\n```text\n#y\n```\n"
    );
    // An indented example.
    assert_eq!(
        stable(
            "# Title\n\nWrite {{< highlight c >}} here.\n\n##Between\n\n    {{< /highlight >}}\n",
            &["--disable", "MD046"]
        ),
        "# Title\n\nWrite {{< highlight c >}} here.\n\n## Between\n\n    {{< /highlight >}}\n"
    );
}

/// The underline makes the shortcode part of a heading, whose text no `#` form
/// can hold on one line.
#[test]
fn fixes_around_a_highlight_shortcode_write_no_other_text() {
    let body = "\nfoo\n{{< /highlight >}}\n";
    assert_eq!(
        stable(&format!("#Title {{{{< highlight c >}}}}  {body}"), &[]),
        format!("# Title {{{{< highlight c >}}}}  {body}")
    );
    let code = "{{< highlight c >}}foo{{< /highlight >}}";
    let percent = "{{% highlight c %}}foo{{% /highlight %}}";
    // A shortcode in a footnote's name does not keep the definitions from being ordered.
    assert_eq!(
        stable(
            &format!("# T\n\nA[^{code}] b[^2]\n\n[^2]: two\n[^{code}]: one\n"),
            &["--enable", "MD067"]
        ),
        format!("# T\n\nA[^{code}] b[^2]\n\n[^{code}]: one\n[^2]: two\n")
    );
    let config = ["--config", "MD054.full=false"];
    let definition = format!("[r]: <{percent}> \"the {code}\"\n");
    assert_eq!(
        stable(&format!("# T\n\n[a][r]\n\n{definition}"), &config),
        format!("# T\n\n[a](<{percent}> \"the {code}\")\n\n{definition}")
    );
    let title = format!("the {code} {{{{< mark >}}}}xxx{{{{< /mark >}}}}");
    assert_eq!(
        stable(&format!("# T\n\n[a][r]\n\n[r]: /u \"{title}\"\n"), &config),
        format!("# T\n\n[a](/u \"{title}\")\n\n[r]: /u \"{title}\"\n")
    );
    // The reference ends the argument for a reader of the title, though not for Hugo.
    let title = "{{< highlight c \"a &quot; >}} b\" >}}foo{{< /highlight >}}";
    let fixed = stable(&format!("# T\n\n[a][r]\n\n[r]: /u '{title}'\n"), &config);
    assert_eq!(fixed.matches("foo{{< /highlight >}}").count(), 2, "{fixed}");
    // Writing this code in another place would escape it.
    for code in ["C:\\temp", "C:\\\\temp", "a &amp; b"] {
        let source = format!("# T\n\n[a][r]\n\n[r]: /u \"{{{{< highlight c >}}}}{code}{{{{< /highlight >}}}}\"\n");
        assert_eq!(stable(&source, &config), source);
    }
}

#[test]
fn only_the_quotes_around_a_highlight_shortcode_are_markers() {
    for source in [
        "# T\n\n{{< highlight c >}}\nabc\n>>{{< /highlight >}}\n",
        "# T\n\n> {{< highlight c >}}\n> abc\n> >>{{< /highlight >}}\n",
        "# T\n\n> {{< highlight c >}}\n>>#abc\n>\n>>- a\n> {{< /highlight >}}\n",
        "# T\n\n- > {{< highlight c >}}\n  > #abc\n  >>*   a\n  > {{< /highlight >}}\n",
    ] {
        assert_eq!(stable(source, &[]), source);
    }
}

#[test]
fn blank_space_after_a_highlight_tag_is_kept() {
    let config = ["--config", "MD063.enabled=true"];
    for space in ["  ", "\u{a0}", "\u{3000} "] {
        for source in [
            format!("# My Title {{{{< highlight c >}}}}{space}\nfoo\n{{{{< /highlight >}}}}\n"),
            format!("# My Title\n\n{{{{< highlight c >}}}}\nfoo\n{space}{{{{< /highlight >}}}} and text\n"),
        ] {
            assert_eq!(stable(&source, &config), source);
        }
    }
}

/// Neither a marker of the other kind in the fence nor a fence left open that
/// cannot come from it says that the fence is made of two bodies.
#[test]
fn a_complete_fence_can_show_another_marker() {
    let fence = "{{< highlight c >}}\n\n```text\n{{< /highlight >}}\n#code\n~~~\n```\n";
    for source in [
        format!("# T\n\n{fence}\n##After\n"),
        format!(
            "# T\n\n{}\n##After\n",
            fence.replace("```", "%").replace("~~~", "```").replace('%', "~~~")
        ),
        format!("# T\n\n{fence}\n##After\n\n~~~text\nopen\n~~~\n"),
        format!("# T\n\n- a\n\n  ```text\n  open\n\n{fence}\n##After\n"),
        format!("# T\n\n{fence}\n##After\n\n~~~text\nopen\n"),
        // A shorter fence of the same marker, and one with text after it.
        format!("# T\n\n{}\n##After\n", fence.replace("```", "~~~~")),
        format!(
            "# T\n\n{}\n##After\n",
            fence.replace("```", "~~~~").replace("\n~~~\n", "\n~~~\nx\n~~~\n")
        ),
    ] {
        let fixed = stable(&source, &[]);
        assert!(fixed.contains("\n{{< /highlight >}}\n#code\n"), "{source:?}: {fixed}");
        assert_eq!(headings(&fixed), ["T", "After"], "{source:?}: {fixed}");
    }
}

#[test]
fn a_line_indented_as_code_does_not_make_a_complete_fence_an_example() {
    let body = "{{< highlight c >}}\n```text\n{{< /highlight >}}\n#include <a.h>\n    ```\nmore\n```\n";
    let nest = |first: &str, prefix: &str| {
        let lines: Vec<String> = body.lines().map(|line| format!("{prefix}{line}\n")).collect();
        format!("# T\n\n{first}{}", lines.concat())
    };
    for source in [
        nest("", ""),
        nest("- a\n\n", "  "),
        nest("> a\n>\n", "> "),
        nest("", "").replace("    ```\n", "\t```\n"),
        // With text after it, only its indentation tells it from a fence.
        nest("", "").replace("    ```\n", "    ```c\n"),
        nest("- a\n\n", "  ").replace("    ```\n", "    ```c\n"),
        nest("> a\n>\n", "> ").replace("    ```\n", "    ```c\n"),
        nest("", "").replace("    ```\n", "\t```c\n"),
        nest("", "")
            .replace("```text", "   ```text")
            .replace("    ```\n", "     ```c\n"),
        nest("", "")
            .replace("    ```\n", "     ```c\n")
            .replace("more\n```\n", "more\n   ```\n"),
        // The fences of the block need not be flush with its container.
        nest("", "")
            .replace("```text", "   ```text")
            .replace("    ```\n", "     ```\n"),
        nest("", "")
            .replace("    ```\n", "     ```\n")
            .replace("more\n```\n", "more\n   ```\n"),
    ] {
        // Another rule rewrites a tab, so this one is asked on its own too.
        assert_eq!(warnings(&source, "MD018"), 0, "{source:?}");
        let fixed = stable(&source, &[]);
        assert!(fixed.contains("#include <a.h>\n"), "{source:?}: {fixed}");
        assert!(!fixed.contains("# include"), "{source:?}: {fixed}");
    }
}

#[test]
fn a_code_fence_is_converted_without_its_highlight_body() {
    let config = &["--config", "MD048.style = \"backtick\""];
    let block = |fence: &str, code: &str| {
        format!("# T\n\n<div>\n{fence}text {{{{< highlight c >}}}}{code}{{{{< /highlight >}}}}\nabc\n{fence}\n</div>\n")
    };
    assert_eq!(stable(&block("~~~", "foo"), config), block("```", "foo"));
    // A backtick fence cannot have a backtick after it, code or not.
    let source = block("~~~", "a`b");
    assert_eq!(stable(&source, config), source);
}

#[test]
fn a_delimiter_written_as_a_character_reference_hides_no_highlight_body() {
    let config = &["--config", "MD054.full = false"];
    let tag = "{{< highlight c >}}foo{{< /highlight >}}";
    for (title, decoded) in [
        (format!("{{{{&lt; {tag}"), format!("{{{{< {tag}")),
        (format!("{{{{&lt; ` {tag}"), format!("{{{{< ` {tag}")),
        (format!("{{{{&percnt; {tag} {tag}"), format!("{{{{% {tag} {tag}")),
    ] {
        let fixed = fmt(&format!("# T\n\n[a][r]\n\n[r]: /u '{title}'\n"), config);
        assert!(fixed.contains(&format!("[a](/u \"{decoded}\")")), "{title}: {fixed}");
    }
}

/// A heading that shares a line with code spanning lines is left as written, but the
/// headings after it are still below it.
#[test]
fn a_heading_that_shares_its_line_with_a_highlight_body_has_its_level() {
    for heading in [
        "## Sample {{< highlight c >}}one\ntwo{{< /highlight >}}",
        "Sample {{< highlight c >}}\none\n{{< /highlight >}}\n---",
        "> ## Sample {{< highlight c >}}one\n> two{{< /highlight >}}",
        "> Sample {{< highlight c >}}\n> one\n> {{< /highlight >}}\n> ---",
        "- ## Sample {{< highlight c >}}one\n  two{{< /highlight >}}",
    ] {
        let source = format!("# Title\n\n{heading}\n\n### Usage\n");
        assert_eq!(stable(&source, &["--enable", "MD001"]), source);
        // Control: the level counts, so a heading two levels down is too deep.
        let source = format!("# Title\n\n{heading}\n\n##### Usage\n");
        assert_eq!(
            stable(&source, &["--enable", "MD001"]),
            source.replace("##### Usage", "### Usage")
        );
    }
    // A heading whose line only opens the code is fixed like any other.
    let source = "# Title\n\n#### Sample {{< highlight c >}}\none\n{{< /highlight >}}\n";
    assert_eq!(
        stable(source, &["--enable", "MD001"]),
        source.replace("#### Sample", "## Sample")
    );
    // A heading in the code has no level.
    let source = "# Title\n\nText {{< highlight md >}}one\n## two\n{{< /highlight >}}\n\n### Usage\n";
    assert_eq!(
        stable(source, &["--enable", "MD001"]),
        source.replace("### Usage", "## Usage")
    );
}

/// The label is matched without the quote markers its lines start with.
#[test]
fn a_definition_whose_label_wraps_in_a_quote_keeps_its_code() {
    for definition in [
        "> [foo\n> bar]: /u \"{{< highlight c >}}hello{{< /highlight >}}\"",
        "> > [foo\n> > bar]: /u \"{{< highlight c >}}hello{{< /highlight >}}\"",
        "> > [foo\n> bar]: /u \"{{< highlight c >}}hello{{< /highlight >}}\"",
        "> - [foo\n>   bar]: /u \"{{< highlight c >}}hello{{< /highlight >}}\"",
        "[foo\nbar]: /u \"{{< highlight c >}}hello{{< /highlight >}}\"",
    ] {
        let source = format!("# Title\n\n[a][foo bar]\n\n{definition}\n");
        let result = stable(&source, &["--config", "MD054.full=false"]);
        assert!(result.ends_with(&format!("{definition}\n")), "{result}");
        assert!(!result.contains("xxxxx"), "{result}");
        assert!(
            result.contains("[a](/u \"{{< highlight c >}}hello{{< /highlight >}}\")"),
            "{result}"
        );
    }
}

/// A link whose definition is not found again is left as written.
#[test]
fn a_link_whose_code_cannot_be_restored_is_not_rewritten() {
    for definition in [
        "[^1]: > [foo\n    > bar]: /u \"{{< highlight c >}}hello{{< /highlight >}}\"",
        "Term\n: > [foo\n  > bar]: /u \"{{< highlight c >}}hello{{< /highlight >}}\"",
    ] {
        let source = format!("# Title\n\n[a][foo bar] [^1]\n\n{definition}\n");
        assert_eq!(stable(&source, &["--config", "MD054.full=false"]), source);
    }
}

#[test]
fn an_underline_after_a_highlight_body_leaves_the_shortcode_whole() {
    for style in ["atx", "atx_closed", "setext", "consistent"] {
        let style = format!("MD003.style = \"{style}\"");
        for source in [
            "# Title\n\nExample {{< highlight c >}}\nfoo\n{{< /highlight >}}\n---\n\nText.\n",
            "# Title\n\n{{< highlight c >}}\n#foo\n{{< /highlight >}}\n---\n\nText.\n",
            "# Title\n\n{{< highlight c >}}\n#foo\n{{< /highlight >}}\ntext\n===\n\nText.\n",
            "# Title\n\n{{< highlight c >}}\n{{< highlight c >}}\n#foo\n{{< /highlight >}}\n{{< /highlight >}}\n---\n\nText.\n",
            "# Title\n\n> Example {{< highlight c >}}\n> foo\n> {{< /highlight >}}\n> ---\n\nText.\n",
            "# Title\n\n- Example {{< highlight c >}}\n  foo\n  {{< /highlight >}}\n  ---\n\nText.\n",
        ] {
            let kept = |text: &str| {
                let start = text.find("Example").or(text.find("{{<")).unwrap();
                text[start..].to_string()
            };
            assert_eq!(kept(&stable(source, &["--config", &style])), kept(source), "{style}");
        }
    }
}

#[test]
fn an_indented_closing_tag_is_not_made_code() {
    for source in [
        "# Title\n\n```c\nx\n```\n\n{{< highlight c >}}\n\n    a\n    {{< /highlight >}}\n\nText.\n",
        "# Title\n\n```c\nx\n```\n\n{{< highlight c >}}\n\n    a\n    {{< /highlight >}}\n    more\n\nText.\n",
    ] {
        assert_eq!(stable(source, &[]), source);
    }
    // Code after a blank line is a block that can be fenced.
    assert_eq!(
        stable(
            "# Title\n\n```c\nx\n```\n\n{{< highlight c >}}\n\n    a\n    {{< /highlight >}}\n\n    b\n",
            &[]
        ),
        "# Title\n\n```c\nx\n```\n\n{{< highlight c >}}\n\n    a\n    {{< /highlight >}}\n\n```text\nb\n```\n"
    );
}

#[test]
fn a_highlight_tag_named_in_front_matter_opens_nothing() {
    let source = "---\ndescription: \"{{< highlight c >}}\"\n---\n\n# Title\n\n##Text\n\n{{< /highlight >}}\n";
    assert_eq!(stable(source, &[]), source.replace("##Text", "## Text"));
}

#[test]
fn reflow_keeps_a_highlight_shortcode_on_one_line_whole() {
    let dir = tempdir().unwrap();
    let config = dir.path().join("reflow.toml");
    for mode in ["normal", "sentence-per-line", "semantic-line-breaks"] {
        fs::write(
            &config,
            format!("[MD013]\nreflow = true\nline-length = 40\nreflow-mode = \"{mode}\"\n"),
        )
        .unwrap();
        for code in ["a = f(b);  c = d. E = f, and *g = h; i = j; k = l", "x $a. B$ `y. Z"] {
            let shortcode = format!("{{{{< highlight c >}}}}{code}{{{{< /highlight >}}}}");
            let source = format!("# Title\n\nSome words come before {shortcode} and some words come after it.\n");
            let dir = tempdir().unwrap();
            let path = dir.path().join("doc.md");
            fs::write(&path, &source).unwrap();
            let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
                .args(["fmt", "--no-cache", "--config"])
                .args([&config, &path])
                .output()
                .expect("run rumdl fmt");
            assert!(output.status.success(), "{output:?}");
            let result = fs::read_to_string(&path).unwrap();
            assert!(result.contains(&shortcode), "{mode}: {result}");
            // A `$` before the code pairs with none in it, and a link between them
            // is still a link.
            let link = "[a link text of several words](https://example.com/some/long/path)";
            for code in ["x $a. B$ `y. Z", "[[a. B]] $$c d$$ -->"] {
                let shortcode = format!("{{{{< highlight c >}}}}{code}{{{{< /highlight >}}}}");
                let source =
                    format!("# Title\n\nIt costs $5, $$ or [[ or <!-- as {link} says, not {shortcode} at all.\n");
                fs::write(&path, &source).unwrap();
                let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
                    .args(["fmt", "--no-cache", "--config"])
                    .args([&config, &path])
                    .output()
                    .expect("run rumdl fmt");
                assert!(output.status.success(), "{output:?}");
                let result = fs::read_to_string(&path).unwrap();
                assert!(result.contains(&shortcode), "{mode}: {result}");
                assert!(result.contains(link), "{mode}: {result}");
            }
            // A `{{<` in a code span opens no shortcode.
            for lead in ["`{{<`", "[a {{<](u)"] {
                let shortcode = "{{< ref \"a b. C d e\" >}}";
                for words in 1..20 {
                    let source = format!(
                        "# Title\n\nUse {lead} {}{shortcode} at the end.\n",
                        "word ".repeat(words)
                    );
                    fs::write(&path, &source).unwrap();
                    let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
                        .args(["fmt", "--no-cache", "--config"])
                        .args([&config, &path])
                        .output()
                        .expect("run rumdl fmt");
                    assert!(output.status.success(), "{output:?}");
                    let result = fs::read_to_string(&path).unwrap();
                    assert!(result.contains(shortcode), "{mode}: {result}");
                }
            }
        }
    }
}

/// Hugo replaces the shortcode with one word before it reads the Markdown, so
/// the code may begin in the middle of a table row or a heading, and the line
/// after the closing tag continues that row or heading.
#[test]
fn a_highlight_body_that_touches_other_markdown_is_code() {
    for source in [
        // In a footnote definition.
        "Text[^1].\n\n[^1]: Note.\n\n    {{< highlight c >}}\n    #define  A\n    * b\n    {{< /highlight >}}\n",
        // Right after a list.
        "# T\n\n- item\n{{< highlight c >}}\n#define  A\n+ b\n{{< /highlight >}}\n",
        // In a table cell.
        "| a | b |\n| - | - |\n| x | {{< highlight c >}}\n#define  A\n* b\n{{< /highlight >}} |\n| y | z |\n",
        // In a heading.
        "# T {{< highlight c >}}\n#define  A\n* b\n{{< /highlight >}}\n\nText.\n",
        // Control: a table after it, separated by a blank line.
        "{{< highlight c >}}\n#define  A\n{{< /highlight >}}\n\n| a | b |\n| - | - |\n| x | y |\n",
    ] {
        assert_eq!(stable(source, &[]), source);
    }
}

/// Markup opened before the code and closed in it is no markup, so the line may
/// break there; markup after the code is still kept whole.
#[test]
fn reflow_pairs_nothing_with_the_code_of_a_highlight_shortcode() {
    let dir = tempdir().unwrap();
    let config = dir.path().join("reflow.toml");
    let path = dir.path().join("doc.md");
    fs::write(&config, "[MD013]\nreflow = true\nline-length = 30\n").unwrap();
    for (source, expected) in [
        (
            "a **word {{< highlight c >}}`** b{{< /highlight >}} word some more words\n",
            "a **word\n{{< highlight c >}}`** b{{< /highlight >}}\nword some more words\n",
        ),
        (
            "x [w v . {{< highlight c >}}](u){{< /highlight >}} some more words here\n",
            "x [w v .\n{{< highlight c >}}](u){{< /highlight >}}\nsome more words here\n",
        ),
        (
            "some $$x$$$a b {{< highlight c >}}c d$ e{{< /highlight >}} and more words\n",
            "some $$x$$$a b\n{{< highlight c >}}c d$ e{{< /highlight >}}\nand more words\n",
        ),
        (
            "a $5 {{< highlight c >}}x$ y{{< /highlight >}} words that wrap here $a + b + c + d$ text\n",
            "a $5\n{{< highlight c >}}x$ y{{< /highlight >}}\nwords that wrap here\n$a + b + c + d$ text\n",
        ),
    ] {
        fs::write(&path, format!("# T\n\n{source}")).unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
            .args(["fmt", "--no-cache", "--config"])
            .args([&config, &path])
            .output()
            .expect("run rumdl fmt");
        assert!(output.status.success(), "{output:?}");
        assert_eq!(fs::read_to_string(&path).unwrap(), format!("# T\n\n{expected}"));
    }
}

/// Hugo reads a one-line shortcode as one word, so a pipe in its code is no cell
/// boundary, and an example of a directive in it configures nothing.
#[test]
fn code_on_one_line_is_no_table_or_directive_syntax() {
    let dir = tempdir().unwrap();
    let config = dir.path().join("tables.toml");
    let path = dir.path().join("doc.md");
    fs::write(
        &config,
        "[MD055]\nstyle = \"leading-and-trailing\"\n[MD060]\nenabled = true\nstyle = \"aligned\"\n\
         [MD096]\nenabled = true\ncolumn = \"n\"\n",
    )
    .unwrap();
    let code = "{{< highlight js >}}a||`b{{< /highlight >}}";
    for (source, expected) in [
        (
            format!("|{code}|b|\n|---|---|\n|c|ddd|\n"),
            format!(
                "| {code} | b   |\n| {} | --- |\n| c{} | ddd |\n",
                "-".repeat(43),
                " ".repeat(42)
            ),
        ),
        (
            format!("|a|n|\n|---|---|\n|{code}|2|\n|c|1|\n"),
            format!(
                "| a{0} | n   |\n| {1} | --- |\n| c{0} | 1   |\n| {code} | 2   |\n",
                " ".repeat(42),
                "-".repeat(43)
            ),
        ),
    ] {
        fs::write(&path, format!("# T\n\n{source}")).unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_rumdl"))
            .args(["fmt", "--no-cache", "--config"])
            .args([&config, &path])
            .output()
            .expect("run rumdl fmt");
        assert!(output.status.success(), "{output:?}");
        assert_eq!(fs::read_to_string(&path).unwrap(), format!("# T\n\n{expected}"));
    }

    let example = "# T\n\nx {{< highlight md >}}`<!-- rumdl-disable MD018 -->`{{< /highlight >}} y\n\n##After\n";
    assert_eq!(stable(example, &[]), example.replace("##After", "## After"));
}

#[test]
fn a_footnote_definition_is_not_moved_off_the_code_it_opens() {
    for source in [
        // The parser ends the definition at the blank line in the code.
        "See [^b] then [^a].\n\n[^a]: A. {{< highlight md >}}\n> quote\n\ntwo\n{{< /highlight >}}\n\n[^b]: B.\n",
        "See [^b] then [^a].\n\n[^a]: A.\n\n[^b]: B. {{< highlight md >}}\n> quote\n\ntwo\n{{< /highlight >}}\n",
    ] {
        assert_eq!(warnings(source, "MD067"), 1, "{source:?}");
        assert_eq!(stable(source, &["--enable", "MD067"]), source);
    }
    // Control: a definition moves with all of its code.
    let source = "See [^b] then [^a].\n\n[^a]: A. {{< highlight c >}}one\n    two{{< /highlight >}}\n\n[^b]: B.\n";
    let expected = "See [^b] then [^a].\n\n[^b]: B.\n\n[^a]: A. {{< highlight c >}}one\n    two{{< /highlight >}}\n";
    assert_eq!(stable(source, &["--enable", "MD067"]), expected);
}

#[test]
fn a_footnote_beside_code_that_spans_lines_counts() {
    let code = "{{< highlight c >}}one\ntwo{{< /highlight >}}";
    for source in [
        format!("See [^a] {code}\n\n[^a]: A.\n"),
        format!("See [^a] {code}\n\nThen [^b] and [^a].\n\n[^a]: A.\n\n[^b]: B.\n"),
        format!("{code} [^a]\n\nThen [^b] and [^a].\n\n[^a]: A.\n\n[^b]: B.\n"),
        format!("See [^a] and [^b].\n\n[^a]: A. {code}\n\n[^b]: B.\n"),
        "> See [^a].\n>\n> [^a]: A. {{< highlight c >}}one\n> two{{< /highlight >}}\n".to_string(),
    ] {
        assert_eq!(warnings(&source, "MD066"), 0, "{source:?}");
        assert_eq!(warnings(&source, "MD067"), 0, "{source:?}");
    }
    // Control: a footnote in the code is none.
    let source = "See {{< highlight c >}}[^a]\n[^a]: x{{< /highlight >}}\n\n[^a]: A.\n";
    assert_eq!(warnings(source, "MD066"), 1);
}

/// The parser drops the indentation of a title's lines, which can be code here.
#[test]
fn a_title_with_lines_and_code_is_not_rewritten() {
    let open = "{{< highlight python >}}";
    let close = "{{< /highlight >}}";
    let code = format!("{open}\nif ready:\n    print(1)\n{close}");
    for (source, style) in [
        (format!("# T\n\nSee [a][r].\n\n[r]: /u \"x {code}\"\n"), "full"),
        (format!("# T\n\nSee ![a][r].\n\n[r]: /u \"x {code}\"\n"), "full"),
        (format!("# T\n\nSee [a](/u \"x {code}\").\n"), "inline"),
        // Hugo runs a shortcode in backticks too.
        (format!("# T\n\nSee [a][r].\n\n[r]: /u \"`{code}`\"\n"), "full"),
        // The title ends in the code.
        (
            format!("# T\n\nSee [a][r].\n\n[r]: /u \"`{open}a\n    b\"\n{close}`\n"),
            "full",
        ),
    ] {
        let config = format!("MD054.{style}=false");
        assert_eq!(stable(&source, &["--config", &config, "--disable", "MD053"]), source);
    }
    // Controls: a title on one line keeps its code, and one without code is rewritten.
    for title in [format!("x {open}a    b{close}"), "x\ny".to_string()] {
        assert_eq!(
            stable(
                &format!("# T\n\nSee [a][r].\n\n[r]: /u \"{title}\"\n"),
                &["--config", "MD054.full=false", "--disable", "MD053"]
            ),
            format!("# T\n\nSee [a](/u \"{title}\").\n\n[r]: /u \"{title}\"\n")
        );
    }
}

/// A hard-wrapped line starting with an issue reference or a hashtag continues
/// its paragraph. A heading may interrupt a paragraph, so adding a space would
/// split it and hand the rest to the heading rules.
#[test]
fn a_paragraph_line_starting_with_a_hash_stays_in_its_paragraph() {
    for source in [
        "# Release notes\n\nThis release fixes the crash reported in\n#123 and the leak from #124.\n",
        "# Notes\n\nSee the discussion in\n#todo-list later.\n",
        "# Notes\n\n- An item whose text wraps\n  #onto-a-tag here.\n",
    ] {
        assert_eq!(stable(source, &[]), source);
    }
    // Control: a malformed heading that starts its own block is still fixed.
    assert_eq!(
        stable("# Release notes\n\nText.\n\n#Changes\n", &[]),
        "# Release notes\n\nText.\n\n## Changes\n"
    );
}

/// The body of an HTML block opened on a list item's marker line is raw HTML: a
/// `#` line in it is text, not a heading, and a list-like line opens no list.
#[test]
fn an_html_block_opened_on_a_marker_line_keeps_its_body() {
    for source in [
        "# Doc\n\n1. <div>\n   # gamma\n   </div>\n",
        "# Doc\n\n- <div>\n  # gamma\n  </div>\n",
        "# Doc\n\n- <div>\n  - not an item\n  #tag\n  </div>\n\nText.\n",
    ] {
        assert_eq!(stable(source, &[]), source);
        for rule in ["MD018", "MD022", "MD025", "MD032"] {
            assert_eq!(warnings(source, rule), 0, "{rule} in {source:?}");
        }
    }
}

/// The spaces after a nested marker on one line (`- -  foo`) set the column the
/// inner item's content starts at, so a code block indented under it keeps its
/// text only while they stay.
#[test]
fn the_spaces_after_a_nested_marker_keep_the_code_below_it() {
    for source in [
        "# T\n\n- -  foo\n\n         code\n",
        "# T\n\n> - -  foo\n>\n>          code\n",
        "# T\n\n- > 1.  foo\n  >\n  >         code\n",
    ] {
        assert_eq!(stable(source, &[]), source);
    }
    // MD030 moves the content and the lines below it together.
    assert_eq!(
        stable("# T\n\n1. -  foo\n\n          code\n", &[]),
        "# T\n\n1. - foo\n\n         code\n"
    );
}

/// A `<pre>` block that opens after a quote or list marker keeps the spaces in
/// its text, on its opening line too.
#[test]
fn a_pre_block_on_a_marker_line_keeps_its_spaces() {
    for source in [
        "# T\n\n> <pre>x   =  1</pre>\n",
        "# T\n\n- <pre>x   =  1</pre>\n",
        "# T\n\n1. <pre>x   =  1\n   y  =  2</pre>\n",
    ] {
        assert_eq!(stable(source, &[]), source);
    }
}
