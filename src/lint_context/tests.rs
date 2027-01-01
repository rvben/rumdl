use super::*;

#[test]
fn inline_preparation_is_lazy_and_bound_to_the_source_and_flavor() {
    let text = String::from("<!-- rumdl-disable MD013 -->\n\n# Title\n");
    let flavor = MarkdownFlavor::Standard;
    let prepare = || {
        let document = InlineDocument::new(&text, flavor);
        document.structure();
        document
    };
    assert!(
        InlineDocument::new(&text, flavor)
            .into_context(&text, flavor, None)
            .is_none()
    );
    assert!(prepare().into_context(&text[1..], flavor, None).is_none());
    assert!(prepare().into_context(&text, MarkdownFlavor::MkDocs, None).is_none());
    let path = Path::new("docs/page.md");
    let ctx = prepare().into_context(&text, flavor, Some(path)).unwrap();
    assert_eq!(ctx.source_file(), Some(path));
    assert!(ctx.inline_config().is_rule_disabled("MD013", 3));
}

mod secondary_parse_plan {
    use super::*;

    const FLAVORS: [MarkdownFlavor; 12] = crate::format_proof::ALL_FLAVORS;

    fn verify_context(ctx: &LintContext<'_>) {
        // The oracle always performs the independent no-math parse when the
        // old query did, regardless of the primary parser's recorded facts.
        let legacy = if ctx.content.contains('$') {
            crate::utils::parser_options::code_span_ranges_without_math(ctx.content)
        } else {
            Vec::new()
        };
        for byte in 0..=ctx.content.len() + 1 {
            let expected =
                ctx.is_in_code_span_byte(byte) || legacy.iter().any(|&(start, end)| start <= byte && byte < end);
            assert_eq!(
                ctx.is_in_code_span_byte_with_or_without_math(byte),
                expected,
                "{:?} at {byte}: {:?}",
                ctx.flavor,
                ctx.content
            );
        }
        if !ctx.parser_has_math && ctx.flavor != MarkdownFlavor::MDX {
            assert!(ctx.code_spans_without_math_cache.get().is_none());
        }
    }

    #[test]
    fn secondary_parse_plan_preserves_every_reading_and_flavor() {
        for content in [
            "$a`b\n",
            "`$`$`\n",
            "$$unclosed\n",
            "| left | right |\n| --- | --- |\n| $x ` y | z` |\n",
            "Costs $10 and `code` with é.\n",
            "A $x `y$ and z` end.\n\nThen `w` code.\n",
            "$$a `b`$$ and `c`\n",
            "`$` and `$unclosed`, and escaped \\$ text\n",
            "<!-- $ -->\n\n<div title=\"$\">`x`</div>\n",
            "[link $ `x`](dest/$) and ![$](image)\n\n[ref]: /$\n",
            "```sh\necho $x `expr`\n```\n",
            "!!! note\n\n    `$x` and `y`\n",
            "<Card title={\"$\"}>\n`x` and $12\n</Card>\n",
            "<span>\n    `$a`\n</span>\n",
            "> $ no math\r\n> `a`\r\n\r\n- `$b`\r",
            "Term\n: $x and `y`\n",
        ] {
            for flavor in FLAVORS {
                for ending in ["\n", "\r\n", "\r"] {
                    let source = content.replace('\n', ending);
                    verify_context(&LintContext::new(&source, flavor, None));
                }
            }
        }
    }

    #[test]
    fn secondary_parse_plan_carries_math_facts_through_handoff() {
        for content in ["- costs $10 and `x`\n", "- $a `b$ and c`\n", "- plain `x`\n"] {
            for flavor in FLAVORS {
                let (parsed, _) = document_parser::ParsedDocument::parse_for_guard(content);
                let actual = LintContext::new_with_handoff(content, flavor, None, Some(parsed.into_handoff()));
                let fresh = LintContext::new(content, flavor, None);
                assert_eq!(actual.parser_has_math, fresh.parser_has_math);
                verify_context(&actual);
            }
        }
    }

    proptest::proptest! {
        #![proptest_config(proptest::test_runner::Config::with_cases(64))]
        #[test]
        fn secondary_parse_plan_matches_generated_legacy_queries(
            pieces in proptest::collection::vec(
                proptest::sample::select(vec![
                    "$", "$$", "`", "``", "```", "{", "}", "[", "]", "(", ")", "<", ">", "\\",
                    "*", "_", "&", "a", " ", "\n", "\r", "\t", "é", "!!! note\n", "1. ", ": x\n",
                    "[a]: x\n", "<!--", "-->", "\"", "\n- ", "+ ",
                ]),
                0..55,
            ),
        ) {
            let content = pieces.concat();
            for flavor in FLAVORS {
                for ending in ["\n", "\r\n", "\r"] {
                    let source = content.replace('\n', ending);
                    verify_context(&LintContext::new(&source, flavor, None));
                }
            }
        }
    }
}

#[test]
fn cached_tag_queries_match_owned_public_views() {
    let source = "# Heading\n\n<span title=\"é\">text</span>\n\n<Card\n title=\"value\">body</Card>\n\n`<tag>`\n\n<!-- <hidden> -->\n\n{::comment}\n<span>hidden</span>\n{:/comment}\n";
    for flavor in [MarkdownFlavor::Standard, MarkdownFlavor::MDX, MarkdownFlavor::Kramdown] {
        // Exercise both first-access orders of the shared lazy parse.
        for jsx_first in [false, true] {
            let ctx = LintContext::new(source, flavor, None);
            if jsx_first {
                let _ = ctx.is_in_jsx_component_tag(0);
            } else {
                let _ = ctx.is_in_html_tag(0);
            }
            let html = ctx.html_tags();
            let jsx = ctx.jsx_component_tags();
            for byte in 0..=source.len() + 1 {
                let contains = |tags: &[HtmlTag]| tags.iter().any(|t| t.byte_offset <= byte && byte < t.byte_end);
                assert_eq!(ctx.is_in_html_tag(byte), contains(&html), "{flavor:?} HTML {byte}");
                assert_eq!(
                    ctx.is_in_jsx_component_tag(byte),
                    contains(&jsx),
                    "{flavor:?} JSX {byte}"
                );
            }
            assert!(Arc::ptr_eq(&html, &ctx.html_tags()));
            assert!(Arc::ptr_eq(&jsx, &ctx.jsx_component_tags()));
        }
    }
}

#[test]
fn link_target_policy_accepts_canonical_working_directory_paths() {
    let base = std::env::current_dir().expect("test process should have a working directory");
    let working_root = base.join("workspace");
    let canonical_root = base.join("canonical-workspace");
    let roots = [working_root.as_path(), canonical_root.as_path()];
    let canonical_target = canonical_root.join("docs").join("b.md");
    let canonical_extensionless_target = canonical_root.join("docs").join("b");

    let policy = LinkTargetPolicy::from_paths_with_roots(["docs/b.md"], true, roots);

    assert_eq!(
        policy.resolve_supplied(&canonical_target),
        Some(canonical_target.clone())
    );
    assert_eq!(
        policy.resolve_supplied(&canonical_extensionless_target),
        Some(canonical_target.clone())
    );

    let working_target = working_root.join("docs").join("b.md");
    let absolute_policy = LinkTargetPolicy::from_paths_with_roots([working_target], true, roots);
    assert!(absolute_policy.contains(&canonical_target));
}

/// The working directory is reported canonically, while a document can be
/// supplied through a symlinked ancestor of it (`/var` for `/private/var`).
/// That document is still the one a relatively supplied document's link names.
#[cfg(unix)]
#[test]
fn link_target_policy_reads_an_absolute_path_through_a_symlinked_ancestor() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    std::fs::create_dir_all(root.join("real/docs")).unwrap();
    std::fs::write(root.join("real/docs/b.md"), "").unwrap();
    std::os::unix::fs::symlink(root.join("real"), root.join("alias")).unwrap();

    let supplied = root.join("alias/docs/b.md");
    let policy = LinkTargetPolicy::from_paths_with_roots([&supplied], true, [root.join("real")]);

    assert!(policy.contains(&supplied), "the spelling as supplied");
    assert!(
        policy.contains(Path::new("docs/b.md")),
        "the working-directory-relative spelling of the same file"
    );
}

#[test]
fn link_target_policy_resolves_directories_implied_by_supplied_paths() {
    let base = std::env::current_dir().expect("test process should have a working directory");
    let root = base.join("workspace");
    let policy = LinkTargetPolicy::from_paths_with_roots(["docs/sub/x.md"], false, [root.as_path()]);

    for dir in ["docs", "docs/", "./docs", "docs/sub", "docs/sub/"] {
        assert_eq!(
            policy.resolve_supplied(Path::new(dir)),
            Some(PathBuf::from(dir.trim_start_matches("./").trim_end_matches('/'))),
            "{dir} holds a supplied path"
        );
    }
    assert_eq!(
        policy.resolve_supplied(&root.join("docs")),
        Some(root.join("docs")),
        "the root-joined spelling of a directory resolves like the relative one"
    );

    assert_eq!(
        policy.resolve_supplied(&root),
        Some(root.clone()),
        "the working root holds every supplied path"
    );
    assert_eq!(
        policy.resolve_supplied(&base),
        None,
        "the working root's parent holds the batch but is not part of it"
    );

    for missing in ["doc", "doc/", "docs/su", "nope", "docs/sub/x.md/extra"] {
        assert_eq!(policy.resolve_supplied(Path::new(missing)), None, "{missing}");
    }
    assert!(
        !policy.contains(Path::new("docs")),
        "a directory resolves as a link target but is not a supplied document"
    );
}

#[test]
fn link_target_policy_bounds_directories_of_paths_outside_the_working_root() {
    let base = std::env::current_dir().expect("test process should have a working directory");
    let root = base.join("workspace");
    let outside = base.join("elsewhere").join("site");
    let policy = LinkTargetPolicy::from_paths_with_roots(
        [outside.join("a.md"), outside.join("docs").join("x.md")],
        false,
        [root.as_path()],
    );

    assert_eq!(
        policy.resolve_supplied(&outside.join("docs")),
        Some(outside.join("docs"))
    );
    assert_eq!(
        policy.resolve_supplied(&outside),
        Some(outside.clone()),
        "the deepest directory holding every outside path is their root"
    );
    assert_eq!(policy.resolve_supplied(&base.join("elsewhere")), None);
    assert_eq!(policy.resolve_supplied(&base), None);
}

#[test]
fn link_target_policy_bounds_directories_of_relative_paths_above_the_working_root() {
    let base = std::env::current_dir().expect("test process should have a working directory");
    let root = base.join("workspace");
    let policy = LinkTargetPolicy::from_paths_with_roots(
        ["../elsewhere/site/a.md", "../elsewhere/site/docs/x.md"],
        false,
        [root.as_path()],
    );

    assert_eq!(
        policy.resolve_supplied(Path::new("../elsewhere/site/docs")),
        Some(PathBuf::from("../elsewhere/site/docs"))
    );
    assert_eq!(
        policy.resolve_supplied(Path::new("../elsewhere/site")),
        Some(PathBuf::from("../elsewhere/site"))
    );
    assert_eq!(policy.resolve_supplied(Path::new("../elsewhere")), None);
    assert_eq!(policy.resolve_supplied(Path::new("..")), None);
    assert_eq!(policy.resolve_supplied(&base.join("elsewhere")), None);
    assert_eq!(policy.resolve_supplied(&base), None);
}

#[test]
fn link_target_policy_prefers_a_supplied_document_over_a_same_named_directory() {
    let policy = LinkTargetPolicy::from_paths_with_roots(["docs.md", "docs/b.md"], false, Vec::<PathBuf>::new());

    assert_eq!(
        policy.resolve_supplied(Path::new("docs")),
        Some(PathBuf::from("docs.md"))
    );
}

#[test]
fn test_empty_content() {
    let ctx = LintContext::new("", MarkdownFlavor::Standard, None);
    assert_eq!(ctx.content, "");
    assert_eq!(ctx.line_offsets, vec![0]);
    assert_eq!(ctx.offset_to_line_col(0), (1, 1));
    assert_eq!(ctx.lines.len(), 0);
}

#[test]
fn test_single_line() {
    let ctx = LintContext::new("# Hello", MarkdownFlavor::Standard, None);
    assert_eq!(ctx.content, "# Hello");
    assert_eq!(ctx.line_offsets, vec![0]);
    assert_eq!(ctx.offset_to_line_col(0), (1, 1));
    assert_eq!(ctx.offset_to_line_col(3), (1, 4));
}

/// CommonMark 4.2: one to six `#`s open an ATX heading only when a space, a tab
/// or the end of the line follows them. Anything else is paragraph text, and
/// the parser records the missing space for the ATX-spacing rules alone.
#[test]
fn only_a_commonmark_atx_opening_records_a_heading() {
    let heading_level = |content: &str| {
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let line = &ctx.lines[0];
        (
            line.heading.as_ref().map(|heading| heading.level),
            line.atx_missing_space,
        )
    };
    let missing = |level| Some(AtxMissingSpace { level });

    assert_eq!(heading_level("# Title\n"), (Some(1), None));
    assert_eq!(heading_level("#\tTitle\n"), (Some(1), None));
    assert_eq!(heading_level("#\n"), (Some(1), None));
    assert_eq!(heading_level("###### Six\n"), (Some(6), None));
    assert_eq!(heading_level("#Title\n"), (None, missing(1)));
    assert_eq!(heading_level("#title\n"), (None, missing(1)));
    assert_eq!(heading_level("##x\n"), (None, missing(2)));
    // NBSP is not the space CommonMark requires, after the `#`s or before them
    assert_eq!(heading_level("#\u{a0}Title\n"), (None, missing(1)));
    assert_eq!(heading_level("\u{a0}# Title\n"), (None, None));
    // Seven `#`s are paragraph text with no heading to repair
    assert_eq!(heading_level("#######\n"), (None, None));
    assert_eq!(heading_level("#######x\n"), (None, None));
}

#[test]
fn a_blockquote_atx_heading_may_be_empty() {
    for (content, level) in [("> #\n", 1), (">> ##\n", 2), ("> #  \n", 1)] {
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let heading = ctx.heading_on_line(1).map(|parsed| parsed.heading);
        assert_eq!(heading.map(|heading| heading.level), Some(level), "{content:?}");
        assert_eq!(heading.map(|heading| heading.text.as_str()), Some(""), "{content:?}");
    }
    let ctx = LintContext::new("> #x\n", MarkdownFlavor::Standard, None);
    assert!(ctx.heading_on_line(1).is_none());
}

/// A no-space `#` line is paragraph text, so a setext underline below it makes
/// it (and every line of its paragraph) setext heading text.
#[test]
fn a_no_space_line_is_setext_heading_text() {
    let ctx = LintContext::new("#hashtag\n---\n", MarkdownFlavor::Standard, None);
    let heading = ctx.lines[0].heading.as_deref().expect("setext heading");
    assert_eq!((heading.level, heading.text.as_str()), (2, "#hashtag"));
    assert!(matches!(heading.style, HeadingStyle::Setext2));
    assert_eq!(ctx.lines[0].atx_missing_space, None);

    let ctx = LintContext::new("#Hashtag\nmore\n===\n", MarkdownFlavor::Standard, None);
    let heading = ctx.lines[1].heading.as_deref().expect("setext heading");
    assert_eq!((heading.level, heading.text_lines), (1, 2));
    assert!(ctx.lines[0].is_setext_heading_text);
    assert_eq!(ctx.lines[0].atx_missing_space, None);
}

/// A no-space `#` line under a list item is lazy paragraph continuation, not a
/// heading that ends the list.
#[test]
fn a_no_space_line_continues_a_list_item() {
    let ctx = LintContext::new("- a\n#Todo\n- b\n", MarkdownFlavor::Standard, None);
    assert!(ctx.lines[1].heading.is_none());
    assert_eq!(ctx.list_blocks.len(), 1, "{:?}", ctx.list_blocks);
    let control = LintContext::new("- a\n# todo\n- b\n", MarkdownFlavor::Standard, None);
    assert_eq!(control.list_blocks.len(), 2, "{:?}", control.list_blocks);
}

#[test]
fn parsed_headings_cover_document_and_blockquote_semantics() {
    let content = "# Top\nSetext {#setext}\n=====\n> ## Quoted ## {#quoted}\n>> ### Nested\n#lowercase\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);

    let headings: Vec<_> = ctx.headings().collect();
    assert_eq!(headings.len(), 4);
    assert_eq!(
        headings
            .iter()
            .map(|parsed| (parsed.line_num, parsed.heading.text.as_str(), parsed.blockquote_depth))
            .collect::<Vec<_>>(),
        vec![(1, "Top", 0), (2, "Setext", 0), (4, "Quoted", 1), (5, "Nested", 2),]
    );

    assert!(headings[1].is_setext());
    assert!(headings[2].is_blockquote());
    assert_eq!(headings[2].heading.custom_id.as_deref(), Some("quoted"));
    assert!(headings[2].heading.has_closing_sequence);
    assert_eq!(headings[2].heading.closing_sequence, "##");
    assert_eq!(headings[2].text_byte_range(content), 34..40);
    assert_eq!(&content[headings[2].text_byte_range(content)], "Quoted");
    assert_eq!(&content[headings[1].text_byte_range(content)], "Setext");
    assert!(ctx.lines[5].heading.is_none());
    assert_eq!(ctx.lines[5].atx_missing_space, Some(AtxMissingSpace { level: 1 }));
    assert!(
        headings
            .iter()
            .all(|heading| heading.heading.text_lines == 1 && heading.first_line_num() == heading.line_num)
    );
    assert!(std::ptr::eq(headings[0].first_line_info(), headings[0].line_info));

    let top_level_valid_lines: Vec<_> = ctx.valid_headings().map(|heading| heading.line_num).collect();
    assert_eq!(top_level_valid_lines, vec![1, 2]);
    assert_eq!(ctx.heading_on_line(4).map(|heading| heading.blockquote_depth), Some(1));
    assert!(ctx.heading_on_line(3).is_none());
    assert!(ctx.heading_on_line(0).is_none());
}

#[test]
fn parsed_headings_exclude_non_markdown_regions() {
    let content =
        "---\ntitle: '# Front matter'\n---\n\n```md\n> ## Code\n```\n\n<div>\n> ## Raw HTML\n</div>\n\n# Visible\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);

    let headings: Vec<_> = ctx
        .headings()
        .map(|heading| (heading.line_num, heading.heading.text.as_str()))
        .collect();
    assert_eq!(headings, vec![(13, "Visible")]);
}

#[test]
fn parsed_blockquote_headings_include_markdown_enabled_html() {
    let content = "<div markdown>\n> ## Rendered\n</div>\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);

    let headings: Vec<_> = ctx
        .headings()
        .map(|heading| {
            (
                heading.line_num,
                heading.heading.text.as_str(),
                heading.blockquote_depth,
            )
        })
        .collect();
    assert_eq!(headings, vec![(2, "Rendered", 1)]);
}

#[test]
fn parsed_blockquote_headings_respect_mkdocs_snippet_markers() {
    let content = "> # -8<- [start:section]\n> # Actual\n";
    let ctx = LintContext::new(content, MarkdownFlavor::MkDocs, None);

    let headings: Vec<_> = ctx
        .headings()
        .map(|heading| (heading.line_num, heading.heading.text.as_str()))
        .collect();
    assert_eq!(headings, vec![(2, "Actual")]);
}

/// A quoted line inside a block whose body is not Markdown holds no heading.
#[test]
fn parsed_blockquote_headings_exclude_opaque_bodies_and_comments() {
    for (content, flavor) in [
        ("$$\n> # Equation\n$$\n", MarkdownFlavor::Standard),
        ("%%\n> # Hidden\n%%\n", MarkdownFlavor::Obsidian),
        ("> <!--\n> # Hidden\n> -->\n", MarkdownFlavor::Standard),
        ("Text <!--\n> # Hidden\n-->\n", MarkdownFlavor::Standard),
    ] {
        let ctx = LintContext::new(content, flavor, None);
        assert_eq!(ctx.headings().count(), 0, "{flavor:?} {content:?}");
    }
    // Paired control: the same quoted line outside those blocks is a heading.
    let ctx = LintContext::new("> # Shown\n", MarkdownFlavor::Standard, None);
    assert_eq!(ctx.headings().count(), 1);
}

/// Indented four columns past the quote's edge under a running paragraph, a
/// marker line is text that paragraph continues, as it is at the top level.
#[test]
fn parsed_blockquote_headings_exclude_indented_paragraph_continuations() {
    for content in [
        "> paragraph\n>     ## B\n",
        ">> paragraph\n>>     ## B\n",
        "- item\n\n  > paragraph\n  >     ## B\n",
        "> o\n>     > # x\n",
        "> > o\n> >     > # x\n",
    ] {
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        assert_eq!(ctx.headings().count(), 0, "{content:?}");
    }
    // Controls: one column less is a heading, and without a paragraph the
    // indented line is code, not a heading either way.
    for content in ["> paragraph\n>    ## B\n", "> paragraph\n>\n> ## B\n"] {
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        assert_eq!(ctx.headings().count(), 1, "{content:?}");
    }
    let ctx = LintContext::new("> paragraph\n>\n>     ## B\n", MarkdownFlavor::Standard, None);
    assert_eq!(ctx.headings().count(), 0);
}

/// Every setext heading `ctx.headings()` reports, as `(line, text, level,
/// blockquote depth)`.
fn setext_headings(content: &str, flavor: MarkdownFlavor) -> Vec<(usize, String, u8, usize)> {
    LintContext::new(content, flavor, None)
        .headings()
        .filter(super::types::ParsedHeading::is_setext)
        .map(|heading| {
            (
                heading.line_num,
                heading.heading.text.clone(),
                heading.heading.level,
                heading.blockquote_depth,
            )
        })
        .collect()
}

/// A setext text line is any paragraph text, whatever character it opens with.
/// Each row's expectation is the CommonMark reference renderer's.
#[test]
fn setext_text_line_is_any_paragraph_text() {
    for (content, text, level) in [
        ("*Label*\n===\n", "*Label*", 1),
        ("**Practice**\n---\n", "**Practice**", 2),
        ("+x\n===\n", "+x", 1),
        ("-x\n---\n", "-x", 2),
        ("2024 plans\n===\n", "2024 plans", 1),
        ("<span>Title</span>\n===\n", "<span>Title</span>", 1),
        ("<https://example.com>\n---\n", "<https://example.com>", 2),
        // A `=` run with nothing above it is paragraph text, which a `-` run
        // then underlines.
        ("===\n---\n", "===", 2),
    ] {
        assert_eq!(
            setext_headings(content, MarkdownFlavor::Standard),
            vec![(1, text.to_string(), level, 0)],
            "{content:?}"
        );
    }

    // `2.` cannot interrupt a paragraph, so it is the paragraph's second line
    // and the heading's text is both lines, recorded on the line the underline
    // sits under.
    assert_eq!(
        setext_headings("Intro\n2. foo\n===\n", MarkdownFlavor::Standard),
        vec![(2, "Intro 2. foo".to_string(), 1, 0)]
    );
    // A run that underlines a heading ends its paragraph, so the break below it
    // underlines nothing.
    assert_eq!(
        setext_headings("Title\n===\n---\n", MarkdownFlavor::Standard),
        vec![(1, "Title".to_string(), 1, 0)]
    );
}

/// The lines of an HTML block are raw HTML rather than a paragraph, so a run
/// written inside one underlines nothing. A tag alone on its line opens a block
/// where no paragraph runs into it, and the block runs to a blank line or to the
/// end of the container holding it. Each row's expectation is the CommonMark
/// reference renderer's, and pandoc's CommonMark reader agrees.
#[test]
fn setext_underline_inside_an_html_block_is_html() {
    for content in [
        "<span>\n===\n",
        "Intro\n\n<span class=\"x\">\n---\n",
        "</span>\n===\n",
        "<span/>\n===\n",
        "  <a href=\"x\">\n===\n",
        "<span>\nTitle\n===\n",
        "<span>\n> Title\n> ===\n",
        "> <span>\n> Title\n> ===\n",
        "> <div>\n> Title\n> ===\n",
        "> <pre>\n> Title\n> ===\n",
        "- <span>\n  Title\n  ===\n",
        "- <div>\n  Title\n  ===\n",
        "[^a]: <span>\n    Title\n    ===\n\nRef[^a]\n",
    ] {
        assert!(
            setext_headings(content, MarkdownFlavor::Standard).is_empty(),
            "{content:?}"
        );
    }
    for (content, line, text, depth) in [
        // Text after the tag on its line makes it inline content.
        ("<span> x\n===\n", 1, "<span> x", 0),
        // A blank line ends the block.
        ("<span>\n\nTitle\n===\n", 3, "Title", 0),
        ("> <span>\n\n> Title\n> ===\n", 3, "Title", 1),
        // The text of an HTML block opens no list item, so the heading below the
        // block sits at the top level rather than in a lazy item paragraph.
        ("<div>\n- a\n\n  Title\n===\n", 4, "Title", 0),
        // Front matter is not Markdown, so a tag written in it opens no block
        // over the lines after it ends.
        ("---\nhtml: |\n\n  <span>\n---\nTitle\n===\n", 6, "Title", 0),
        // A block opening on the line after another one ends can open containers
        // of its own, so the item holds the heading written inside it.
        ("<pre>\n</pre>\n10. <div>\n\n    Title\n    ===\n", 5, "Title", 0),
        // A tag naming no block-level element reads like paragraph text, yet it
        // opens an HTML block, which ends with the container holding it. So the
        // text below the container starts a paragraph of its own rather than
        // continuing one lazily.
        ("> <span>\nTitle\n===\n", 2, "Title", 0),
        ("- <span>\nTitle\n===\n", 2, "Title", 0),
        ("[^a]: <span>\nTitle\n===\n\nRef[^a]\n", 2, "Title", 0),
    ] {
        assert_eq!(
            setext_headings(content, MarkdownFlavor::Standard),
            vec![(line, text.to_string(), 1, depth)],
            "{content:?}"
        );
    }
    // A tag cannot interrupt a paragraph, so the paragraph runs on through it
    // into the heading.
    assert_eq!(
        setext_headings("Intro\n<span>\n===\n", MarkdownFlavor::Standard).len(),
        1
    );

    // An Obsidian comment is not Markdown either, while elsewhere `%%` is text
    // and the tag below it opens a block running through the underline.
    let content = "%%\n\n<span>\n%%\nTitle\n===\n";
    assert_eq!(
        setext_headings(content, MarkdownFlavor::Obsidian),
        vec![(5, "Title".to_string(), 1, 0)]
    );
    assert!(setext_headings(content, MarkdownFlavor::Standard).is_empty());

    // A flavor's own fence holds code, so a tag written inside it opens no
    // block over the lines below the fence. Where the same bytes carry no
    // fence, the tag is Markdown and opens a block running through the
    // underline.
    let content = "::: note\n\n<span>\n:::\nTitle\n===\n";
    assert_eq!(
        setext_headings(content, MarkdownFlavor::AzureDevOps),
        vec![(5, "Title".to_string(), 1, 0)]
    );
    assert!(setext_headings(content, MarkdownFlavor::Standard).is_empty());
}

/// A list item's text is not the paragraph a run below the item could
/// underline: the run is a lazy continuation of the item's paragraph.
#[test]
fn setext_underline_below_a_list_item_is_paragraph_text() {
    for content in [
        "- item\n===\n",
        "* * x\n===\n",
        "1) item\n===\n",
        "Intro\n1. foo\n===\n",
    ] {
        assert!(
            setext_headings(content, MarkdownFlavor::Standard).is_empty(),
            "{content:?}"
        );
    }
}

/// CommonMark 5.2: a list item starting with a blank line cannot interrupt a
/// paragraph, so a bare `-` under prose is the paragraph's underline and a bare
/// `*`, `+`, `1.` or `1)` is its text. Each row's expectation is pulldown-cmark's,
/// and pandoc's CommonMark reader agrees.
#[test]
fn empty_list_item_under_a_paragraph_opens_nothing() {
    for (content, line, depth) in [
        ("Title\n- \n", 1, 0),
        ("Title\n-\t\n", 1, 0),
        ("Title\n  -   \n", 1, 0),
        ("Title\n- \n  x\n", 1, 0),
        ("> Title\n> - \n", 1, 1),
        ("- a\n\n  Title\n  - \n", 3, 0),
        ("[^a]: intro\n\n    Title\n    - \n\nRef[^a]\n", 3, 0),
    ] {
        assert_eq!(
            setext_headings(content, MarkdownFlavor::Standard),
            vec![(line, "Title".to_string(), 2, depth)],
            "{content:?}"
        );
    }
    for content in [
        "Title\n* \n",
        "Title\n+ \n",
        "Title\n1. \n",
        "Title\n1) \n",
        // The first `-` has content, an empty item of its own, so it opens a list.
        "Title\n- - \n",
        // A blank line ends the paragraph, so the item below it opens.
        "Title\n\n- \n",
        // A sibling item interrupts no paragraph, and sits outside the first.
        "- Title\n- \n",
    ] {
        assert!(
            setext_headings(content, MarkdownFlavor::Standard).is_empty(),
            "{content:?}"
        );
    }
    // The bare `*` continues the paragraph, and the underline below makes a
    // heading of both lines, recorded on the line the underline sits under.
    assert_eq!(
        setext_headings("Title\n* \n===\n", MarkdownFlavor::Standard),
        vec![(2, "Title *".to_string(), 1, 0)]
    );
}

/// A setext underline makes a heading of the whole paragraph above it. The
/// heading is recorded on the paragraph's last line with the text of every
/// line, joined at the soft breaks by the space each renders as, and every text
/// line is marked as holding heading text.
#[test]
fn setext_heading_text_is_the_whole_paragraph() {
    let content = "Intro.\n\nFirst line\nsecond line\n===\n\nBody.\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let headings: Vec<_> = ctx.headings().collect();
    assert_eq!(headings.len(), 1);
    let heading = &headings[0];
    assert_eq!((heading.first_line_num(), heading.line_num), (3, 4));
    assert_eq!(heading.heading.text_lines, 2);
    assert_eq!(heading.heading.text, "First line second line");
    assert_eq!(heading.heading.raw_text, "First line second line");
    assert_eq!(heading.heading.slug_text, "First line second line");
    assert_eq!(heading.heading.content_column, 0);
    assert_eq!(heading.first_line_info().byte_offset, 8);
    assert_eq!(heading.line_info.byte_offset, 19);
    assert_eq!(&content[heading.text_byte_range(content)], "First line\nsecond line");
    let text_lines: Vec<bool> = ctx.lines.iter().map(|line| line.is_setext_heading_text).collect();
    assert_eq!(text_lines, vec![false, false, true, true, false, false, false]);
    assert!(
        ctx.lines[2].heading.is_none(),
        "the heading is recorded on the last line"
    );
    assert!(ctx.heading_on_line(3).is_none());
    assert_eq!(ctx.heading_on_line(4).map(|heading| heading.first_line_num()), Some(3));
    let valid: Vec<_> = ctx
        .valid_headings()
        .map(|heading| {
            (
                heading.first_line_num(),
                heading.line_num,
                heading.first_line_info().byte_offset,
            )
        })
        .collect();
    assert_eq!(valid, vec![(3, 4, 8)]);

    // Three lines, a level 2 underline.
    assert_eq!(
        setext_headings("One\ntwo\nthree\n---\n", MarkdownFlavor::Standard),
        vec![(3, "One two three".to_string(), 2, 0)]
    );
    // A hard line break renders as a break, not as text: the backslash goes
    // with the line ending, and two trailing spaces are trimmed with it. An
    // escaped backslash pair is text and stays.
    assert_eq!(
        setext_headings("Foo\\\nBar\n===\n", MarkdownFlavor::Standard),
        vec![(2, "Foo Bar".to_string(), 1, 0)]
    );
    assert_eq!(
        setext_headings("Foo  \nBar\n===\n", MarkdownFlavor::Standard),
        vec![(2, "Foo Bar".to_string(), 1, 0)]
    );
    assert_eq!(
        setext_headings("Foo\\\\\nBar\n===\n", MarkdownFlavor::Standard),
        vec![(2, "Foo\\\\ Bar".to_string(), 1, 0)]
    );
    // A lazy continuation line is part of the paragraph a list item holds, and
    // the underline indented into the item makes a heading of the whole of it.
    assert_eq!(
        setext_headings("1. a\n\n   First\nsecond\n   ===\n", MarkdownFlavor::Standard),
        vec![(4, "First second".to_string(), 1, 0)]
    );

    // The text starts where the first line's does and ends before the
    // attribute list a custom ID sits in.
    let content = "  First\nsecond {#custom}\n===\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let heading = ctx.heading_on_line(2).expect("a heading on the last text line");
    assert_eq!(heading.heading.text, "First second");
    assert_eq!(heading.heading.custom_id.as_deref(), Some("custom"));
    assert_eq!(heading.heading.content_column, 2);
    assert_eq!(&content[heading.text_byte_range(content)], "First\nsecond");
}

/// The link reference definitions a paragraph opens with are not its text
/// (CommonMark 4.7), so the heading an underline makes starts below them, and a
/// run under definitions alone underlines nothing: it is the text of the
/// paragraph they open, however it reads. Each row's expectation is the
/// CommonMark reference renderer's.
#[test]
fn link_reference_definitions_above_the_text_stay_outside_the_heading() {
    let content = "[ref]: /url\nHeading\n=======\n\n[ref]\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let headings: Vec<_> = ctx.headings().collect();
    assert_eq!(headings.len(), 1);
    assert_eq!((headings[0].first_line_num(), headings[0].line_num), (2, 2));
    assert_eq!(headings[0].heading.text, "Heading");
    assert_eq!(headings[0].heading.text_lines, 1);
    assert_eq!(&content[headings[0].text_byte_range(content)], "Heading");
    let text_lines: Vec<bool> = ctx.lines.iter().map(|line| line.is_setext_heading_text).collect();
    assert_eq!(text_lines, vec![false, true, false, false, false]);

    for (content, expected) in [
        // Several definitions: one with a title, one indented.
        (
            "[a]: /a\n[b]: /b \"t\"\nHeading\n===\n",
            vec![(3, "Heading".to_string(), 1, 0)],
        ),
        (
            "[a]: /a\n    [b]: /b\nHeading\n===\n",
            vec![(3, "Heading".to_string(), 1, 0)],
        ),
        // A title on the line below a definition belongs to it; a line that
        // merely starts with one is paragraph text.
        (
            "[foo]: /url\n\"title\"\nHeading\n===\n",
            vec![(3, "Heading".to_string(), 1, 0)],
        ),
        (
            "[foo]: /url\n\"title\" ok\nHeading\n===\n",
            vec![(3, "\"title\" ok Heading".to_string(), 1, 0)],
        ),
        // The destination, and the title after it, may follow the label on
        // the lines below it, indented or not. A label whose destination line
        // reads as no destination defines nothing, and it all stays text.
        ("[foo]:\n/url\nTitle\n===\n", vec![(3, "Title".to_string(), 1, 0)]),
        ("[foo]:\n/url \"t\"\nTitle\n===\n", vec![(3, "Title".to_string(), 1, 0)]),
        (
            "[foo]:\n/url\n\"t\"\nTitle\n===\n",
            vec![(4, "Title".to_string(), 1, 0)],
        ),
        (
            "[foo]:\n  /url\n  \"t\"\nTitle\n===\n",
            vec![(4, "Title".to_string(), 1, 0)],
        ),
        ("[foo]:\n<a b>\nTitle\n===\n", vec![(3, "Title".to_string(), 1, 0)]),
        ("[a]: /a\n[b]:\n/b\nTitle\n===\n", vec![(4, "Title".to_string(), 1, 0)]),
        (
            "[foo]:\n/url\n\"t\" ok\nTitle\n===\n",
            vec![(4, "\"t\" ok Title".to_string(), 1, 0)],
        ),
        (
            "[foo]:\n/url \"t\" ok\nTitle\n===\n",
            vec![(3, "[foo]: /url \"t\" ok Title".to_string(), 1, 0)],
        ),
        ("[foo]:\n===\n", vec![(1, "[foo]:".to_string(), 1, 0)]),
        ("[foo]:\n/url\n\"t\"\n===\n", vec![]),
        ("[foo]:\n/url\n===\nBar\n---\n", vec![(4, "=== Bar".to_string(), 2, 0)]),
        // Definitions written inside a list item or a blockquote.
        (
            "- [foo]: /url\n  Heading\n  ===\n",
            vec![(2, "Heading".to_string(), 1, 0)],
        ),
        (
            "> [ref]: /url\n> Heading\n> ===\n",
            vec![(2, "Heading".to_string(), 1, 1)],
        ),
        // A run under definitions alone is paragraph text, whatever it reads,
        // and the paragraph runs on below it.
        ("[foo]: /url\n===\n[foo]\n", vec![]),
        ("[foo]: /url\n---\n", vec![]),
        ("[foo]: /url\n===\nBar\n---\n", vec![(3, "=== Bar".to_string(), 2, 0)]),
        ("[foo]: /url\n---\nBar\n===\n", vec![(3, "--- Bar".to_string(), 1, 0)]),
        // A footnote definition holds its body, and its label line is not
        // the text of a heading.
        ("[^a]: note\nHeading\n===\n", vec![]),
    ] {
        assert_eq!(
            setext_headings(content, MarkdownFlavor::Standard),
            expected,
            "{content:?}"
        );
    }
}

/// A backslash ending a line before the last is a hard line break, which
/// renders as the break rather than as text, so it goes with the line ending
/// it marks. A backslash inside a code span is code, and a backslash followed
/// by a space is text, since the space is what ends the line. Each row's
/// expectation is the CommonMark reference renderer's.
#[test]
fn a_hard_break_backslash_goes_with_the_line_ending_it_marks() {
    for (content, text) in [
        ("Foo\\\nBar\n===\n", "Foo Bar"),
        ("Foo\\\r\nBar\r\n===\r\n", "Foo Bar"),
        ("Foo `a\\\nb` tail\n===\n", "Foo `a\\ b` tail"),
        ("Foo\\ \nBar\n===\n", "Foo\\ Bar"),
    ] {
        assert_eq!(
            setext_headings(content, MarkdownFlavor::Standard),
            vec![(2, text.to_string(), 1, 0)],
            "{content:?}"
        );
    }
}

/// The text range of a heading ends where its display text ends: before the
/// attribute list a custom ID sits in and before an anchor element, on an
/// earlier line when the last line holds nothing else, and for an ATX heading
/// before its closing sequence. An anchor element written inside the text keeps
/// the range on the source, so it ends on a character boundary whatever the
/// anchor holds.
#[test]
fn the_text_range_ends_where_the_display_text_ends() {
    for (content, text, source_text) in [
        ("Title.\n{#id}\n===\n", "Title.", "Title."),
        ("Title.\n<a name=\"x\"></a>\n===\n", "Title.", "Title."),
        ("Title.\nmore {#id}\n===\n", "Title. more", "Title.\nmore"),
        ("> Title.\n> {#id}\n> ===\n", "Title.", "Title."),
        ("# Foo. ##\n", "Foo.", "Foo."),
        ("# Foo ## {#id}\n", "Foo", "Foo"),
        ("# Title. <a id=\"y\"></a>\n", "Title.", "Title."),
        ("# Foo <a id=\"x\"></a> ##\n", "Foo", "Foo"),
        ("# <a id=\"x\"></a> Foo\n", "Foo", "Foo"),
        (
            "# Foo <a id=\"\u{1f4a5}\"></a> bar.\n",
            "Foo bar.",
            "Foo <a id=\"\u{1f4a5}\"></a> bar.",
        ),
    ] {
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let heading = ctx.headings().next().expect("a heading");
        assert_eq!(heading.heading.text, text, "{content:?}");
        assert_eq!(&content[heading.text_byte_range(content)], source_text, "{content:?}");
    }
}

/// A code block, an HTML block or indented code written inside a list item, a
/// footnote or a blockquote leaves the container open below it, so an underline
/// indented to the container's edge makes a heading there. Each row's
/// expectation is pulldown-cmark's.
#[test]
fn setext_headings_below_a_block_inside_a_container() {
    for (content, line, depth) in [
        ("10. item\n\n    ```\n    code\n    ```\n\n    Title\n    ===\n", 7, 0),
        ("10. item\n    ```\n    code\n    ```\n    Title\n    ===\n", 5, 0),
        ("10. ```\n    code\n    ```\n\n    Title\n    ===\n", 5, 0),
        ("10. item\n\n        code\n\n    Title\n    ===\n", 5, 0),
        ("10. item\n\n    <div>\n    x\n    </div>\n\n    Title\n    ===\n", 7, 0),
        ("- item\n\n  ```\n  code\n  ```\n\n  Title\n  ===\n", 7, 0),
        (
            "[^a]: intro\n\n    ```\n    code\n    ```\n\n    Title\n    ===\n\nRef[^a]\n",
            7,
            0,
        ),
        (
            "> 10. a\n>\n>     ```\n>     c\n>     ```\n>\n>     Title\n>     ===\n",
            7,
            1,
        ),
        // The text of a code block opens no list item, so the heading below the
        // block sits at the top level rather than in a lazy item paragraph.
        ("```\n- a\n  ```\n\n  Title\n===\n", 5, 0),
        // A code block starting on the line after another one ends can open
        // containers of its own, so the item holds the heading written inside it.
        ("~~~\nx\n~~~\n10. ```\n    c\n    ```\n\n    Title\n    ===\n", 8, 0),
        ("~~~\nx\n~~~\n10. ```\n    - a\n    ```\n\n    Title\n    ===\n", 8, 0),
        ("    x\n10. ```\n    c\n    ```\n\n    Title\n    ===\n", 6, 0),
        (
            "~~~\nx\n~~~\n> 10. ```\n>     c\n>     ```\n>\n>     Title\n>     ===\n",
            8,
            1,
        ),
    ] {
        assert_eq!(
            setext_headings(content, MarkdownFlavor::Standard),
            vec![(line, "Title".to_string(), 1, depth)],
            "{content:?}"
        );
    }
    for content in [
        // An underline outside the item is lazy.
        "10. item\n\n    ```\n    code\n    ```\n\n    Title\n===\n",
        "~~~\nx\n~~~\n- ```\n  c\n  ```\n\n  Title\n===\n",
        // Four columns past the item's edge are indented code.
        "10. item\n\n    ```\n    code\n    ```\n\n        Title\n        ===\n",
    ] {
        assert!(
            setext_headings(content, MarkdownFlavor::Standard).is_empty(),
            "{content:?}"
        );
    }
}

/// CommonMark 4.3 lets a setext underline be indented three spaces. A fourth
/// makes it paragraph text, except where indentation means something else.
#[test]
fn setext_underline_indent_is_limited_to_three_spaces() {
    let heading = vec![(1, "Foo".to_string(), 1, 0)];
    assert_eq!(setext_headings("Foo\n   ===\n", MarkdownFlavor::Standard), heading);
    assert!(setext_headings("Foo\n    ===\n", MarkdownFlavor::Standard).is_empty());
    // The tab reaches column eight, six past the item's content.
    assert!(setext_headings("- item\n\n  Heading\n\t    ===\n", MarkdownFlavor::Standard).is_empty());
    // MDX has no indented code, and markdown-rs lifts the limit with it.
    assert_eq!(setext_headings("Foo\n    ===\n", MarkdownFlavor::MDX), heading);
    // An admonition body is indented four columns, and its headings with it.
    assert_eq!(
        setext_headings("!!! note\n    Foo\n    ===\n", MarkdownFlavor::MkDocs),
        vec![(2, "Foo".to_string(), 1, 0)]
    );
}

/// A container's marker line is structure, so the paragraph below it is the
/// container's own, and a heading made of that paragraph holds no marker text.
/// Each row's expectation is the flavor's own renderer's reading: the opener of
/// a MkDocs admonition or content tab, a PyMdown block fence and a MyST colon
/// fence are no part of the body they hold, like a Pandoc div fence.
#[test]
fn container_marker_lines_hold_no_setext_text() {
    for (content, flavor, line, text, text_lines) in [
        ("!!! note\n    Foo\n    ===\n", MarkdownFlavor::MkDocs, 2, "Foo", 1),
        (
            "!!! note\n    First\n    second\n    ===\n",
            MarkdownFlavor::MkDocs,
            3,
            "First second",
            2,
        ),
        (
            "!!! note\n    !!! tip\n        Foo\n        ===\n",
            MarkdownFlavor::MkDocs,
            3,
            "Foo",
            1,
        ),
        ("=== \"Tab\"\n    Foo\n    ===\n", MarkdownFlavor::MkDocs, 2, "Foo", 1),
        ("/// note\nFoo\n===\n///\n", MarkdownFlavor::MkDocs, 2, "Foo", 1),
        (
            "/// outer\n/// inner\nFoo\n///\nBar\n===\n///\n",
            MarkdownFlavor::MkDocs,
            5,
            "Bar",
            1,
        ),
        (":::{note}\nFoo\n===\n:::\n", MarkdownFlavor::MyST, 2, "Foo", 1),
        (
            "::::{note}\n:::{tip}\nFoo\n:::\nBar\n===\n::::\n",
            MarkdownFlavor::MyST,
            5,
            "Bar",
            1,
        ),
        ("::: {.note}\nFoo\n===\n:::\n", MarkdownFlavor::Pandoc, 2, "Foo", 1),
    ] {
        let ctx = LintContext::new(content, flavor, None);
        let headings: Vec<_> = ctx
            .headings()
            .filter(super::types::ParsedHeading::is_setext)
            .map(|heading| {
                (
                    heading.line_num,
                    heading.heading.text.clone(),
                    heading.heading.text_lines,
                )
            })
            .collect();
        assert_eq!(headings, vec![(line, text.to_string(), text_lines)], "{content:?}");
    }
    for (content, flavor, markers) in [
        (
            "!!! note\n    Foo\n    ===\n",
            MarkdownFlavor::MkDocs,
            vec![true, false, false],
        ),
        ("=== \"Tab\"\n    Foo\n", MarkdownFlavor::MkDocs, vec![true, false]),
        ("/// note\nFoo\n///\n", MarkdownFlavor::MkDocs, vec![true, false, true]),
        (":::{note}\nFoo\n:::\n", MarkdownFlavor::MyST, vec![true, false, true]),
        // A fence inside a code block is code, and a `:::` div fence is
        // `is_div_marker`.
        (
            "/// note\n```\n///\n```\n",
            MarkdownFlavor::MkDocs,
            vec![true, false, false, false],
        ),
        (
            "::: {.note}\nFoo\n:::\n",
            MarkdownFlavor::Pandoc,
            vec![false, false, false],
        ),
        ("!!! note\n    Foo\n", MarkdownFlavor::Standard, vec![false, false]),
    ] {
        let ctx = LintContext::new(content, flavor, None);
        let flags: Vec<bool> = ctx.lines.iter().map(|line| line.is_container_marker).collect();
        assert_eq!(flags, markers, "{content:?}");
    }
}

/// A footnote definition's body is a container whose edge sits four columns
/// past the container holding the definition, re-entered by indentation. Each
/// row's expectation is pulldown-cmark's, and pandoc's CommonMark reader agrees.
#[test]
fn setext_headings_inside_footnote_definitions() {
    for (content, line, level) in [
        ("[^a]: intro\n\n    Heading\n    ===\n", 3, 1),
        ("[^a]: intro\n\n    Heading\n       ===\n", 3, 1),
        ("[^a]: intro\n\n    Heading\n    ---\n", 3, 2),
        ("[^a]: intro\n\n\tHeading\n\t===\n", 3, 1),
        // A tab reaches the next multiple of four, which is the body's edge.
        ("[^a]: intro\n\n    Heading\n\t===\n", 3, 1),
        // The edge is measured from the definition's container, not its label.
        ("  [^a]: intro\n\n    Heading\n     ===\n", 3, 1),
        ("- [^a]: intro\n\n      Heading\n      ===\n", 3, 1),
        // A definition interrupts a paragraph.
        ("Para\n[^a]: intro\n\n    Heading\n    ===\n", 4, 1),
        // A label written inside a body starts a body with the same edge.
        ("[^a]: intro\n\n    [^b]: x\n\n    Heading\n    ===\n", 5, 1),
    ] {
        assert_eq!(
            setext_headings(content, MarkdownFlavor::Standard),
            vec![(line, "Heading".to_string(), level, 0)],
            "{content:?}"
        );
    }

    // A label cannot hold an unescaped bracket, so this line opens no definition
    // and is the text of the heading.
    assert_eq!(
        setext_headings("[^a[b]: Heading\n===\n", MarkdownFlavor::Standard),
        vec![(1, "[^a[b]: Heading".to_string(), 1, 0)]
    );

    // The `>` takes one column of the tab after it, so a body opened in this
    // quote starts four columns past the quote's edge, at column 6.
    for content in [
        ">\t[^a]: intro\n>\n>\t  Heading\n>\t  ===\n",
        ">\t[^a]: intro\n>\n>\t     Heading\n>\t     ===\n",
    ] {
        assert_eq!(
            setext_headings(content, MarkdownFlavor::Standard),
            vec![(3, "Heading".to_string(), 1, 1)],
            "{content:?}"
        );
    }

    for content in [
        // A heading starting on the label line sits inside the body the label
        // opens, where no ATX marker can be written, so none is recorded.
        "[^a]: Heading\n    ===\n",
        "> [^a]: Heading\n>     ===\n",
        // An underline that does not reach the body's edge is lazy.
        "[^a]: Heading\n===\n",
        "[^a]: intro\n\n    Heading\n===\n",
        "[^a]: intro\n\n    Heading\n   ===\n",
        "  [^a]: intro\n\n    Heading\n   ===\n",
        // Four columns past the body's edge make it paragraph text.
        "[^a]: intro\n\n    Heading\n        ===\n",
        "[^a]: intro\n\n\tHeading\n\t    ===\n",
        // Four columns past the edge of a body opened in a tab-indented quote
        // are indented code.
        ">\t[^a]: intro\n>\n>\t      Heading\n>\t      ===\n",
        // The body of an indented label shares the edge of the body holding it,
        // so four columns further in are paragraph text or indented code.
        "[^a]: intro\n\n    [^b]: x\n        Heading\n        ===\n",
        "[^a]: intro\n\n    [^b]: x\n\n        Heading\n        ===\n",
        // An unindented line closes the body.
        "[^a]: intro\n\nHeading\n    ===\n",
    ] {
        assert!(
            setext_headings(content, MarkdownFlavor::Standard).is_empty(),
            "{content:?}"
        );
    }
}

/// A `>` alone is a blank line inside its blockquote: it closes the blockquotes
/// it does not re-enter and leaves the list items and footnotes around it open,
/// which the reference renderer and pandoc agree on.
#[test]
fn setext_headings_after_a_blank_line_inside_a_blockquote() {
    for (content, line, depth) in [
        ("> - intro\n>\n>     Heading\n>     ===\n", 3, 1),
        ("> [^a]: intro\n>\n>     Heading\n>     ===\n", 3, 1),
        // The blank line closes the blockquote nested in the item, which holds on.
        ("> - a\n>   > b\n>\n>     Heading\n>     ===\n", 4, 1),
        ("> - a\n>   > b\n>\n>   > Heading\n>   > ===\n", 4, 2),
    ] {
        assert_eq!(
            setext_headings(content, MarkdownFlavor::Standard),
            vec![(line, "Heading".to_string(), 1, depth)],
            "{content:?}"
        );
    }
    // Four columns past the item's edge are indented code.
    assert!(
        setext_headings(
            "> - intro\n>\n>         Heading\n>         ===\n",
            MarkdownFlavor::Standard
        )
        .is_empty()
    );
}

/// A setext heading inside a blockquote is reported at its depth, with columns
/// that locate its text on the quoted line.
#[test]
fn setext_headings_inside_blockquotes() {
    let content = "> Title\n> ===\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let headings: Vec<_> = ctx.headings().collect();
    assert_eq!(headings.len(), 1);
    let heading = &headings[0];
    assert_eq!((heading.line_num, heading.blockquote_depth), (1, 1));
    assert_eq!(heading.heading.style, HeadingStyle::Setext1);
    assert_eq!(heading.heading.text, "Title");
    assert_eq!(heading.heading.marker, "===");
    assert_eq!((heading.heading.marker_column, heading.heading.content_column), (2, 2));
    assert_eq!(heading.text_byte_range(content), 2..7);
    assert!(
        ctx.lines[0].heading.is_none(),
        "a quoted heading is not a top-level one"
    );

    // The heading is the whole quoted paragraph, a lazy continuation line
    // included, recorded on its last line at the paragraph's depth.
    assert_eq!(
        setext_headings("> First\n> second\n> ===\n", MarkdownFlavor::Standard),
        vec![(2, "First second".to_string(), 1, 1)]
    );
    assert_eq!(
        setext_headings("> First\nmiddle\n> last\n> ===\n", MarkdownFlavor::Standard),
        vec![(3, "First middle last".to_string(), 1, 1)]
    );
    let content = "> First\n> second\n> ===\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let heading = ctx.heading_on_line(2).expect("a heading on the last text line");
    assert_eq!((heading.first_line_num(), heading.heading.text_lines), (1, 2));
    assert_eq!(&content[heading.text_byte_range(content)], "First\n> second");
    assert!(
        ctx.lines.iter().all(|line| !line.is_setext_heading_text),
        "a quoted heading is reported through headings(), not per line"
    );

    // A heading whose first line carries a list marker is recorded at the
    // depth its text sits at.
    assert_eq!(
        setext_headings("> - item\n>   ---\n", MarkdownFlavor::Standard),
        vec![(1, "item".to_string(), 2, 1)]
    );
    assert_eq!(
        setext_headings("- First\n  second\n  ===\n", MarkdownFlavor::Standard),
        vec![(2, "First second".to_string(), 1, 0)]
    );
    assert_eq!(
        setext_headings("> > Deep\n> > ---\n", MarkdownFlavor::Standard),
        vec![(1, "Deep".to_string(), 2, 2)]
    );
    assert_eq!(
        setext_headings("> Title\n>    ===\n", MarkdownFlavor::Standard),
        vec![(1, "Title".to_string(), 1, 1)]
    );
    // The `>` takes one column of a tab after it as its space, and the rest of
    // the tab indents the text, so these underlines sit three columns or fewer
    // past the quote's edge.
    for content in [">\tTitle\n>\t ===\n", " > Title\n >\t ===\n"] {
        assert_eq!(
            setext_headings(content, MarkdownFlavor::Standard),
            vec![(1, "Title".to_string(), 1, 1)],
            "{content:?}"
        );
    }
    assert_eq!(
        setext_headings("> > Title\n> >\t  ===\n", MarkdownFlavor::Standard),
        vec![(1, "Title".to_string(), 1, 2)]
    );

    for content in [
        // The two columns of the tab the `>` leaves over, and the two spaces,
        // put the underline four columns past the quote's edge.
        "> Title\n>\t  ===\n",
        ">\t> Title\n>\t>\t  ===\n",
        "> Title\n>\t\t===\n",
        // `> ---` re-enters only the outer quote, so it is a break there.
        "> > Deep\n> ---\n",
        // An underline cannot be a lazy continuation line.
        "> Quoted\n===\n",
        "> Quoted\n---\n",
        // Four spaces past the quote's edge make it paragraph text.
        "> Title\n>     ===\n",
        // Indented code is no paragraph to underline.
        ">     Foo\n> ===\n",
        // These are headings in CommonMark, and none is modeled: a lazy text
        // line carries fewer `>` than the paragraph it continues, so its own
        // depth is not the heading's.
        "> First\nsecond\n> ===\n",
        "> > First\n> second\n> > ===\n",
        "> - a\nb\n>   ---\n",
        "- > a\n  b\n  > ---\n",
    ] {
        assert!(
            setext_headings(content, MarkdownFlavor::Standard).is_empty(),
            "{content:?}"
        );
    }
}

/// A JSX flow element ends the paragraph above it; a JSX text element is part
/// of the paragraph holding it.
#[test]
fn setext_underline_and_mdx_jsx_elements() {
    assert!(setext_headings("Text\n<Card />\n===\n", MarkdownFlavor::MDX).is_empty());
    assert_eq!(
        setext_headings("Para\n<Card />\nText\n===\n", MarkdownFlavor::MDX),
        vec![(3, "Text".to_string(), 1, 0)]
    );
    assert_eq!(
        setext_headings("Heading <Badge>new</Badge>\n---\n", MarkdownFlavor::MDX),
        vec![(1, "Heading <Badge>new</Badge>".to_string(), 2, 0)]
    );

    // A flow element's children are Markdown blocks of their own, while its tag
    // lines end the paragraph beside them. Each row's expectation is markdown-rs's,
    // and remark-mdx agrees.
    assert_eq!(
        setext_headings("<Card>\ntext\n===\n</Card>\n", MarkdownFlavor::MDX),
        vec![(2, "text".to_string(), 1, 0)]
    );
    assert_eq!(
        setext_headings("<Card\n  title=\"x\"\n>\ntext\n===\n</Card>\n", MarkdownFlavor::MDX),
        vec![(4, "text".to_string(), 1, 0)]
    );
    for content in [
        "<Card>{x}\ntext\n===\n</Card>\n",
        "<Card><Inner />\ntext\n===\n</Card>\n",
    ] {
        assert_eq!(
            setext_headings(content, MarkdownFlavor::MDX),
            vec![(2, "text".to_string(), 1, 0)],
            "{content:?}"
        );
    }
    for content in [
        "<Outer>\n<Inner>\ntext\n</Inner>\n===\n</Outer>\n",
        "<Outer>\ntext\n<Inner />\n===\n</Outer>\n",
        "<Card>{x}\n===\n</Card>\n",
        // The element ends no container, so an underline outside the item is a
        // lazy continuation of the item's text.
        "- <Card />\n  text\n===\n",
    ] {
        assert!(setext_headings(content, MarkdownFlavor::MDX).is_empty(), "{content:?}");
    }
    assert_eq!(
        setext_headings("- <Card />\n  text\n  ===\n", MarkdownFlavor::MDX),
        vec![(2, "text".to_string(), 1, 0)]
    );
}

/// An expression alone on its lines is a flow block of its own in MDX, so the
/// `===` below it opens a paragraph, while an expression sharing its line with
/// text is inline content of the heading. Each row's expectation is
/// remark-mdx's.
#[test]
fn setext_underline_below_an_mdx_flow_expression() {
    for content in [
        "{x}\n===\n",
        "  {x}\n===\n",
        "Intro\n\n{\n  x\n}\n===\n",
        "{[\n  1,\n]}\n===\n",
        "{/* c */}\n===\n",
        "text\n{x}\n===\n",
        "> {x}\n> ===\n",
        "<Card>\n{x}\n===\n</Card>\n",
        "{x}<Card />\n===\n",
        // The expression ends no container, so an underline outside the item is
        // a lazy continuation of the item's text.
        "- {x}\n  text\n===\n",
    ] {
        assert!(setext_headings(content, MarkdownFlavor::MDX).is_empty(), "{content:?}");
    }
    for (content, line, text) in [
        ("{x}\ntext\n===\n", 2, "text"),
        ("<Card>\n{x}\ntext\n===\n</Card>\n", 3, "text"),
        ("<Card>{x}\n{y}</Card>\ntext\n===\n", 3, "text"),
        ("- {x}\n  text\n  ===\n", 2, "text"),
        ("{x} and text\n===\n", 1, "{x} and text"),
        ("{x} {y}\n===\n", 1, "{x} {y}"),
    ] {
        assert_eq!(
            setext_headings(content, MarkdownFlavor::MDX),
            vec![(line, text.to_string(), 1, 0)],
            "{content:?}"
        );
    }
}

/// `:::` opens a div in Pandoc, and is paragraph text where nothing gives it
/// a meaning.
#[test]
fn setext_underline_below_a_colon_fence_depends_on_the_flavor() {
    let content = "::: note\n---\n\n# H\n";
    assert!(setext_headings(content, MarkdownFlavor::Pandoc).is_empty());
    assert_eq!(
        setext_headings(content, MarkdownFlavor::Standard),
        vec![(1, "::: note".to_string(), 2, 0)]
    );
}

#[test]
fn test_multi_line() {
    let content = "# Title\n\nSecond line\nThird line";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    assert_eq!(ctx.line_offsets, vec![0, 8, 9, 21]);
    // Test offset to line/col
    assert_eq!(ctx.offset_to_line_col(0), (1, 1)); // start
    assert_eq!(ctx.offset_to_line_col(8), (2, 1)); // start of blank line
    assert_eq!(ctx.offset_to_line_col(9), (3, 1)); // start of 'Second line'
    assert_eq!(ctx.offset_to_line_col(15), (3, 7)); // middle of 'Second line'
    assert_eq!(ctx.offset_to_line_col(21), (4, 1)); // start of 'Third line'
}

#[test]
fn test_is_blank_follows_commonmark_blank_line() {
    // A blank line holds only spaces and tabs. Unicode spaces are paragraph text.
    let content = "a\n \t \n\u{a0}\n\u{2003}\n> \n> \u{a0}\n\u{3000}b\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let blank: Vec<bool> = ctx.lines.iter().map(|l| l.is_blank).collect();
    assert_eq!(blank[..7], [false, true, false, false, true, false, false]);
}

#[test]
fn test_line_info() {
    let content = "# Title\n    indented\n\ncode:\n```rust\nfn main() {}\n```";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);

    // Test line info
    assert_eq!(ctx.lines.len(), 7);

    // Line 1: "# Title"
    let line1 = &ctx.lines[0];
    assert_eq!(line1.content(ctx.content), "# Title");
    assert_eq!(line1.byte_offset, 0);
    assert_eq!(line1.indent, 0);
    assert!(!line1.is_blank);
    assert!(!line1.in_code_block);
    assert!(line1.list_item.is_none());

    // Line 2: "    indented"
    let line2 = &ctx.lines[1];
    assert_eq!(line2.content(ctx.content), "    indented");
    assert_eq!(line2.byte_offset, 8);
    assert_eq!(line2.indent, 4);
    assert!(!line2.is_blank);

    // Line 3: "" (blank)
    let line3 = &ctx.lines[2];
    assert_eq!(line3.content(ctx.content), "");
    assert!(line3.is_blank);

    // Test helper methods
    assert_eq!(ctx.line_info(1).map(|l| l.indent), Some(0));
    assert_eq!(ctx.line_info(2).map(|l| l.indent), Some(4));
    assert_eq!(ctx.line_info(1).map(|l| l.byte_offset), Some(0));
    assert_eq!(ctx.line_info(2).map(|l| l.byte_offset), Some(8));
}

#[test]
fn list_markers_follow_their_lines_across_skipped_regions() {
    for newline in ["\n", "\r\n"] {
        let text = [
            "- 1. nested",
            "",
            "<!--",
            "- hidden",
            "-->",
            "",
            "$$",
            "- math",
            "$$",
            "",
            "> 2. - quoted",
            "",
            "    ",
            "   >\t",
            "   >\u{a0}",
            "",
            "- last",
        ]
        .join(newline);
        let ctx = LintContext::new(&text, MarkdownFlavor::Standard, None);
        let items: Vec<_> = ctx
            .lines
            .iter()
            .enumerate()
            .filter_map(|(idx, line)| line.list_item.as_ref().map(|item| (idx, item.marker.as_str())))
            .collect();
        assert_eq!(items, [(0, "-"), (10, "2."), (16, "-")]);
        assert!(ctx.lines[12].is_blank);
        assert!(ctx.lines[13].is_blank);
        assert!(!ctx.lines[14].is_blank);
    }
}

#[test]
fn test_list_item_detection() {
    let content = "- Unordered item\n  * Nested item\n1. Ordered item\n   2) Nested ordered\n\nNot a list";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);

    // Line 1: "- Unordered item"
    let line1 = &ctx.lines[0];
    assert!(line1.list_item.is_some());
    let list1 = line1.list_item.as_ref().unwrap();
    assert_eq!(list1.marker, "-");
    assert!(!list1.is_ordered);
    assert_eq!(list1.marker_column, 0);
    assert_eq!(list1.content_column, 2);

    // Line 2: "  * Nested item"
    let line2 = &ctx.lines[1];
    assert!(line2.list_item.is_some());
    let list2 = line2.list_item.as_ref().unwrap();
    assert_eq!(list2.marker, "*");
    assert_eq!(list2.marker_column, 2);

    // Line 3: "1. Ordered item"
    let line3 = &ctx.lines[2];
    assert!(line3.list_item.is_some());
    let list3 = line3.list_item.as_ref().unwrap();
    assert_eq!(list3.marker, "1.");
    assert!(list3.is_ordered);
    assert_eq!(list3.number, Some(1));

    // Line 6: "Not a list"
    let line6 = &ctx.lines[5];
    assert!(line6.list_item.is_none());
}

#[test]
fn parsed_list_views_preserve_existing_cache_semantics() {
    let fixtures = [
        (
            MarkdownFlavor::Standard,
            "- root\n  1. ordered child\n     continuation\n  * sibling\n\n> 10. quoted\n>     - nested\n\nparagraph\n\t- tabbed\n\n    - indented code\n",
        ),
        (
            MarkdownFlavor::MkDocs,
            "!!! note\n    - item\n        + nested\n\n=== tab\n    1. ordered\n       - child\n",
        ),
        (
            MarkdownFlavor::Kramdown,
            "{::nomarkdown}\n- hidden\n{:/nomarkdown}\n\n- visible\n  - child\n",
        ),
        (MarkdownFlavor::AzureDevOps, ":::python\n- code\n:::\n\n> - visible\n"),
    ];

    for (flavor, content) in fixtures {
        let ctx = LintContext::new(content, flavor, None);
        let raw_items: Vec<_> = ctx
            .lines
            .iter()
            .enumerate()
            .filter_map(|(idx, line)| {
                line.list_item.as_deref().map(|item| {
                    (
                        idx + 1,
                        item.marker.as_str(),
                        item.is_ordered,
                        item.number,
                        item.marker_column,
                        item.content_column,
                        line.blockquote.as_ref().map_or(0, |bq| bq.nesting_level),
                        line.blockquote.as_ref().map_or(0, |bq| bq.prefix.len()),
                    )
                })
            })
            .collect();
        let parsed_items: Vec<_> = ctx
            .list_items()
            .map(|item| {
                (
                    item.line_num(),
                    item.marker(),
                    item.is_ordered(),
                    item.number(),
                    item.marker_column(),
                    item.content_column(),
                    item.blockquote_depth(),
                    item.blockquote_prefix_len(),
                )
            })
            .collect();
        assert_eq!(parsed_items, raw_items, "list item view drifted for {flavor:?}");

        for line_num in 0..=ctx.lines.len() + 1 {
            let raw = line_num
                .checked_sub(1)
                .and_then(|idx| ctx.lines.get(idx))
                .and_then(|line| line.list_item.as_deref());
            let parsed = ctx.list_item_on_line(line_num);
            assert_eq!(parsed.is_some(), raw.is_some(), "lookup drifted at line {line_num}");
            if let (Some(parsed), Some(raw)) = (parsed, raw) {
                assert_eq!(parsed.marker(), raw.marker);
                assert_eq!(
                    parsed.marker_byte_offset(),
                    parsed.line_info().byte_offset + raw.marker_column
                );
            }
        }

        let parsed_blocks = ctx.parsed_list_blocks();
        assert_eq!(parsed_blocks.len(), ctx.list_blocks.len());
        assert_eq!(parsed_blocks.is_empty(), ctx.list_blocks.is_empty());
        for (index, (parsed, raw)) in parsed_blocks.into_iter().zip(&ctx.list_blocks).enumerate() {
            assert_eq!(
                parsed_blocks.get(index).map(ParsedListBlock::start_line),
                Some(raw.start_line)
            );
            assert_eq!(parsed.start_line(), raw.start_line);
            assert_eq!(parsed.end_line(), raw.end_line);
            assert_eq!(parsed.is_ordered(), raw.is_ordered);
            assert_eq!(parsed.marker(), raw.marker.as_deref());
            assert_eq!(parsed.blockquote_prefix(), raw.blockquote_prefix);
            assert_eq!(parsed.nesting_level(), raw.nesting_level);
            assert_eq!(parsed.max_marker_width(), raw.max_marker_width);
            assert_eq!(
                parsed.items().map(ParsedListItem::line_num).collect::<Vec<_>>(),
                raw.item_lines
                    .iter()
                    .copied()
                    .filter(|line| ctx.list_item_on_line(*line).is_some())
                    .collect::<Vec<_>>()
            );
        }
        assert!(parsed_blocks.get(parsed_blocks.len()).is_none());
        assert_eq!(ctx.has_list_items(), !raw_items.is_empty());
        assert_eq!(ctx.has_unordered_list_items(), raw_items.iter().any(|item| !item.2));
    }
}

#[test]
fn parsed_list_block_items_keep_source_order_and_container_depth() {
    let content = "- root\n  - child\n> 1. quoted\n>    + nested\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);

    assert_eq!(
        ctx.list_items()
            .map(|item| (item.line_num(), item.marker(), item.blockquote_depth()))
            .collect::<Vec<_>>(),
        vec![(1, "-", 0), (2, "-", 0), (3, "1.", 1), (4, "+", 1)]
    );
    let block_lines: Vec<Vec<_>> = ctx
        .parsed_list_blocks()
        .into_iter()
        .map(|block| block.items().map(ParsedListItem::line_num).collect())
        .collect();
    assert_eq!(block_lines, vec![vec![1, 2, 3, 4]]);
}

#[test]
fn list_item_depths_count_enclosing_lists_not_indent_columns() {
    let depths = |content: &str| -> Vec<(usize, usize)> {
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let mut depths = ctx.list_item_depths();
        depths.sort_unstable();
        depths
    };
    // Two, three and four columns per level give the same depths.
    for content in [
        "- a\n  - b\n    - c\n",
        "- a\n   - b\n      - c\n",
        "- a\n    - b\n        - c\n",
    ] {
        assert_eq!(depths(content), vec![(1, 0), (2, 1), (3, 2)], "{content:?}");
    }
    // An ordered parent counts, and siblings at odd indents share a depth.
    assert_eq!(depths("10. a\n    - b\n"), vec![(1, 0), (2, 1)]);
    assert_eq!(
        depths(" - a\n- b\n    - c\n  - d\n"),
        vec![(1, 0), (2, 0), (3, 1), (4, 1)]
    );
    // A list in a quote nested in an item is inside that item's list.
    assert_eq!(depths("- a\n  > - b\n"), vec![(1, 0), (2, 1)]);
    // A line indented four or more columns from its container opens no block,
    // so an HTML comment there continues the paragraph and the nested list
    // stays inside the item.
    assert_eq!(
        depths(" 10. item\n    <!-- c -->\n      + item\n"),
        vec![(1, 0), (3, 1)]
    );
    // The block tracker may end a block before an item's own nested list; the
    // depth still counts the lists around it.
    assert_eq!(
        depths("  10. a\n> 1. b\n     + x\n1. c\n   + d\n"),
        vec![(1, 0), (2, 0), (4, 0), (5, 1)]
    );
    // A tab-indented quote line between the item and its nested list does not
    // detach the nested list from the item.
    assert_eq!(depths("  10. a\n\t> q\n        + c\n"), vec![(1, 0), (3, 1)]);
    // An HTML block the line parser keeps open across a later item does not
    // make the text after that item an HTML line.
    assert_eq!(
        depths("1. item\n   <div>\n* item\nlazy text\n   + item\n"),
        vec![(1, 0), (3, 0), (5, 1)]
    );
    // A closing raw-text tag after a paragraph is lazy text, not a block.
    assert_eq!(depths("* a\n</pre>\n  + c\n"), vec![(1, 0), (3, 1)]);
    assert_eq!(depths("* a\n</pre>\nfoo\n  + c\n"), vec![(1, 0), (4, 1)]);
    // Separate lists restart.
    assert_eq!(depths("- a\n    - b\n\ntext\n\n- c\n"), vec![(1, 0), (2, 1), (6, 0)]);
}

#[test]
fn list_block_item_groups_split_a_block_into_its_lists() {
    // One block holds every level; the groups are the lists inside it, one
    // per run of items at a level, closed by the next shallower item, so the
    // children of `a` and the children of `b` are different lists even though
    // they sit at the same level. A tab and two spaces put `b1x` on column
    // 6, level 3, as six spaces would, and the level skipped on the way down
    // still closes on the way back up.
    let content = "- a\n  - a1\n  - a2\n- b\n  - b1\n\t  - b1x\n  - b2\n- c\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    assert_eq!(ctx.list_blocks.len(), 1, "{:?}", ctx.list_blocks);
    let groups: Vec<Vec<usize>> = ctx
        .list_blocks
        .iter()
        .flat_map(|block| ctx.list_block_item_groups(block))
        .collect();
    assert_eq!(groups, vec![vec![1, 4, 8], vec![2, 3], vec![5, 7], vec![6]]);
}

#[test]
fn list_block_item_groups_split_on_a_marker_type_change() {
    // Two items at one level are in the same list only when their markers
    // are of one type: the same bullet character, or ordered markers with
    // the same delimiter. A change starts a new list at that level, nested
    // or not, even though the tracker keeps consecutive items of both kinds
    // in one block. Ordered markers may count up freely.
    let groups = |content: &str| -> Vec<Vec<usize>> {
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        assert_eq!(ctx.list_blocks.len(), 1, "{content:?}: {:?}", ctx.list_blocks);
        ctx.list_blocks
            .iter()
            .flat_map(|block| ctx.list_block_item_groups(block))
            .collect()
    };
    for content in [
        "- p\n  - a\n  - b\n  * c\n\n  * d\n",
        "- p\n  - a\n  - b\n  + c\n\n  + d\n",
        "- p\n  1. a\n  2. b\n  1) c\n\n  2) d\n",
        "- p\n  - a\n  - b\n  1. c\n\n  2. d\n",
        "- p\n  1. a\n  2. b\n  - c\n\n  - d\n",
    ] {
        assert_eq!(groups(content), vec![vec![1], vec![2, 3], vec![4, 6]], "{content:?}");
    }
    assert_eq!(groups("- a\n- b\n* c\n\n* d\n"), vec![vec![1, 2], vec![3, 5]]);
    assert_eq!(groups("1. a\n2. b\n1) c\n\n2) d\n"), vec![vec![1, 2], vec![3, 5]]);
    // Controls: one type throughout is one list.
    for content in [
        "- p\n  - a\n  - b\n  - c\n\n  - d\n",
        "- p\n  1. a\n  2. b\n  7. c\n\n  4. d\n",
        "- p\n  1) a\n  2) b\n  3) c\n\n  4) d\n",
    ] {
        assert_eq!(groups(content), vec![vec![1], vec![2, 3, 4, 6]], "{content:?}");
    }
    assert_eq!(groups("- a\n- b\n- c\n\n- d\n"), vec![vec![1, 2, 3, 5]]);
}

#[test]
fn list_block_item_groups_read_ancestry_from_columns() {
    // An item is nested in the open list's latest item when it starts at or
    // right of that item's content column, and a sibling when it starts left
    // of it but not left of the column the list lives in. Siblings may sit at
    // different indents, so a sibling and a nested list can share a marker
    // column and still be different lists; the level is not the column.
    let groups = |content: &str| -> Vec<Vec<usize>> {
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        assert_eq!(ctx.list_blocks.len(), 1, "{content:?}: {:?}", ctx.list_blocks);
        ctx.list_blocks
            .iter()
            .flat_map(|block| ctx.list_block_item_groups(block))
            .collect()
    };
    // The siblings at column 2 sit left of the parent's content column 3, so
    // they are the parent's siblings, not more items of the child list at
    // column 3.
    assert_eq!(
        groups(" - parent\n   - child a\n   - child b\n\n  - sibling a\n\n  - sibling b\n"),
        vec![vec![1, 5, 7], vec![2, 3]]
    );
    // Siblings at indents 0 to 3 are one list, at the top and nested.
    assert_eq!(groups("  - first\n- second\n"), vec![vec![1, 2]]);
    assert_eq!(groups("- a\n - b\n  - c\n   - d\n"), vec![vec![1, 2, 3, 4]]);
    assert_eq!(groups("- a\n    - b\n  - c\n"), vec![vec![1], vec![2, 3]]);
    // Ordered markers of different widths are siblings when the wider one
    // starts left of the content column.
    assert_eq!(groups("9. a\n10. b\n\n11. c\n"), vec![vec![1, 2, 4]]);
    // An item at or right of the content column is nested, however deep.
    assert_eq!(groups("- a\n\n    - b\n"), vec![vec![1], vec![3]]);
    assert_eq!(
        groups("* parent\n    - child a\n    - child b\n  * sibling\n"),
        vec![vec![1], vec![2, 3], vec![4]]
    );
    // A blockquote starting inside the item's content nests its list there;
    // one starting left of the content column ends the list, and an item
    // after it starts another.
    assert_eq!(groups("- a\n  > - b\n  > - c\n- d\n"), vec![vec![1, 4], vec![2, 3]]);
    assert_eq!(groups("> - a\n>   > - b\n> - c\n"), vec![vec![1, 3], vec![2]]);
    assert_eq!(groups("1. a\n> - b\n2. c\n"), vec![vec![1], vec![2], vec![3]]);
    assert_eq!(groups("> - a\n>> - b\n"), vec![vec![1], vec![2]]);
    // Columns inside a blockquote count from the quote's content, so the
    // indent before the `>` and the space after it change nothing: the child
    // items at quote-relative column 2 are nested in a parent whose content
    // starts at 2, and an item at column 1 is the parent's sibling.
    assert_eq!(
        groups(" > - parent\n>   - child a\n>\n>   - child b\n"),
        vec![vec![1], vec![2, 4]]
    );
    assert_eq!(groups("  > - a\n>   - b\n>  - c\n"), vec![vec![1, 3], vec![2]]);
    assert_eq!(groups(">- a\n> - b\n"), vec![vec![1, 2]]);
    assert_eq!(groups("> - a\n>- b\n"), vec![vec![1, 2]]);
    assert_eq!(groups("> - a\n>\t- b\n"), vec![vec![1], vec![2]]);
    assert_eq!(groups("- a\n  > - b\n   > - c\n- e\n"), vec![vec![1, 4], vec![2, 3]]);
}

#[test]
fn list_block_item_groups_close_a_nested_list_on_ancestor_content() {
    // Content that belongs to the parent item, sitting left of the nested
    // items' content column, ends the nested list; a later nested list under
    // the same parent is a different list. A paragraph line directly under
    // an item continues it lazily wherever it starts, so it closes nothing.
    let groups = |content: &str| -> Vec<Vec<usize>> {
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        assert_eq!(ctx.list_blocks.len(), 1, "{content:?}: {:?}", ctx.list_blocks);
        ctx.list_blocks
            .iter()
            .flat_map(|block| ctx.list_block_item_groups(block))
            .collect()
    };
    // Paragraph at the parent's content column between two nested lists.
    assert_eq!(
        groups("- p\n  - a\n  - b\n\n  With:\n\n  - c\n\n  - d\n"),
        vec![vec![1], vec![2, 3], vec![7, 9]]
    );
    // Content indented to the nested items' content column continues them.
    assert_eq!(
        groups("- p\n  - a\n\n    More about a.\n\n  - b\n"),
        vec![vec![1], vec![2, 6]]
    );
    // A lazy continuation line starts wherever it likes.
    assert_eq!(groups("- p\n  - a\nlazy tail of a\n  - b\n"), vec![vec![1], vec![2, 4]]);
    // Ancestor content also closes every list deeper than the one it ends.
    assert_eq!(
        groups("- p\n  - a\n    - a1\n\n  With:\n\n  - b\n    - b1\n"),
        vec![vec![1], vec![2], vec![3], vec![7], vec![8]]
    );
    // Inside a blockquote the same columns are measured after the marker.
    assert_eq!(
        groups("> - p\n>   - a\n>   - b\n>\n>   With:\n>\n>   - c\n>   - d\n"),
        vec![vec![1], vec![2, 3], vec![7, 8]]
    );
    // What interrupts a paragraph needs no blank line before it to end the
    // nested list: an HTML comment or instruction opener, and a blockquote
    // (a `>` with nothing after it opens one under an unquoted list; it is
    // a blank line only to a list at its own quote depth).
    assert_eq!(
        groups("- p\n  - a\n  - b\n  <!-- parent comment -->\n  - c\n\n  - d\n"),
        vec![vec![1], vec![2, 3], vec![5, 7]]
    );
    assert_eq!(
        groups("- p\n  - a\n  - b\n  <?php echo 1; ?>\n  - c\n\n  - d\n"),
        vec![vec![1], vec![2, 3], vec![5, 7]]
    );
    assert_eq!(
        groups("- p\n  - a\n  - b\n  >\n  - c\n\n  - d\n"),
        vec![vec![1], vec![2, 3], vec![5, 7]]
    );
    assert_eq!(
        groups("> - p\n>   - a\n>   - b\n>   >\n>   - c\n>\n>   - d\n"),
        vec![vec![1], vec![2, 3], vec![5, 7]]
    );
    // A comment that opens inside an item's paragraph continues that
    // paragraph across the lines it covers; only an opener at line start
    // is a block.
    assert_eq!(
        groups("- p\n  - a\n  - b <!-- start\n  continues\n  -->\n  - c\n\n  - d\n"),
        vec![vec![1], vec![2, 3, 6, 8]]
    );
    // Lazy continuation needs an open paragraph. A bare `>` inside the
    // nested item and an empty item leave none, so the dedented text after
    // them is the parent's and ends the nested list; a quoted paragraph is
    // one, and the text continues it.
    assert_eq!(
        groups("- p\n  - a\n    >\n  parent\n  - c\n\n  - d\n"),
        vec![vec![1], vec![2], vec![5, 7]]
    );
    assert_eq!(
        groups("- p\n  - a\n  -\n  text\n  - c\n\n  - d\n"),
        vec![vec![1], vec![2, 3], vec![5, 7]]
    );
    assert_eq!(
        groups("- p\n  - a\n    > quote\n  parent\n  - c\n\n  - d\n"),
        vec![vec![1], vec![2, 5, 7]]
    );
    // An item whose own text opens a block (a fence, a heading, a thematic
    // break, an HTML block, indented code) opens no paragraph either, so
    // dedented text after it ends the nested list; a nested item's text is a
    // paragraph and continues.
    for (content, second_list) in [
        ("- p\n  - a\n  - ```\n  more\n  - c\n\n  - d\n", vec![5, 7]),
        ("- p\n  - a\n  - # h\n  more\n  - c\n\n  - d\n", vec![5, 7]),
        ("- p\n  - a\n  - ***\n  more\n  - c\n\n  - d\n", vec![5, 7]),
        ("- p\n  - a\n  -     code\n  more\n  - c\n\n  - d\n", vec![5, 7]),
        ("- p\n  - a\n  - <div>\n  more\n  - c\n\n  - d\n", vec![5, 7]),
        ("- p\n  - a\n  - - # h\n  more\n  - c\n\n  - d\n", vec![5, 7]),
        ("- p\n  - a\n  - -\n  more\n  - c\n\n  - d\n", vec![5, 7]),
        ("- p\n  - a\n  - >\n  more\n  - c\n\n  - d\n", vec![5, 7]),
        ("- p\n  - a\n  - >     code\n  more\n  - c\n\n  - d\n", vec![5, 7]),
        ("- p\n  - a\n  - 1. ```\n  more\n  - c\n\n  - d\n", vec![5, 7]),
        (
            "- p\n  - a\n  - | h |\n    | --- |\n  more\n  - c\n\n  - d\n",
            vec![6, 8],
        ),
        ("- p\n  - a\n  - <!-- c\n  more\n  -->\n  - c\n\n  - d\n", vec![6, 8]),
    ] {
        assert_eq!(groups(content), vec![vec![1], vec![2, 3], second_list], "{content:?}");
    }
    for content in [
        "- p\n  - a\n  - - b1\n  more\n  - c\n\n  - d\n",
        "- p\n  - a\n  -    text\n  more\n  - c\n\n  - d\n",
        "- p\n  - a\n  - #tag\n  more\n  - c\n\n  - d\n",
        "- p\n  - a\n  - ```lang`bad\n  more\n  - c\n\n  - d\n",
        "- p\n  - a\n  - > text\n  more\n  - c\n\n  - d\n",
        "- p\n  - a\n  - - text\n  more\n  - c\n\n  - d\n",
        "- p\n  - a\n  - 1234567890. x\n  more\n  - c\n\n  - d\n",
    ] {
        assert_eq!(groups(content), vec![vec![1], vec![2, 3, 5, 7]], "{content:?}");
    }
}

#[test]
fn list_block_item_groups_end_with_the_item_that_holds_their_blockquote() {
    // A list inside a blockquote inside an item lives in that item: a line
    // whose `>` sits left of the item's content is not in the item, so it
    // ends the item and every list nested in it, however the columns inside
    // the quote compare. A line with fewer quote markers than the list ends
    // its blockquote unless it lazily continues a paragraph, a blank line
    // included, and items in the next blockquote are another list. A blank
    // line or bare `>` at the list's own depth is only the spacing between
    // its items.
    let groups = |content: &str| -> Vec<Vec<usize>> {
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        assert_eq!(ctx.list_blocks.len(), 1, "{content:?}: {:?}", ctx.list_blocks);
        ctx.list_blocks
            .iter()
            .flat_map(|block| ctx.list_block_item_groups(block))
            .collect()
    };
    // The `>` at column 0 leaves `p`; the quote inside `p` measured its
    // items from column 0 too, so the columns alone would read `c` as a
    // sibling of `b2`.
    assert_eq!(
        groups("- p\n  >- b1\n  >\n  >- b2\n>- c\n>- d\n"),
        vec![vec![1], vec![2, 4], vec![5, 6]]
    );
    assert_eq!(groups("- p\n  >- b   x\n>- c   x\n"), vec![vec![1], vec![2], vec![3]]);
    assert_eq!(groups("- p\n  > - b1\n>\n  > - b2\n"), vec![vec![1], vec![2], vec![4]]);
    // A blank line ends the blockquote; a bare `>` at its depth does not.
    assert_eq!(groups("- p\n  > - b1\n\n  > - b2\n"), vec![vec![1], vec![2], vec![4]]);
    assert_eq!(
        groups("- p\n  > - b1\n  > - b2\n\n  > - b3\n"),
        vec![vec![1], vec![2, 3], vec![5]]
    );
    assert_eq!(
        groups("> - a\n>   - b\n>   - c\n\n>   - d\n"),
        vec![vec![1], vec![2, 3], vec![5]]
    );
    assert_eq!(groups("> - a\n>   - b\n>\n>   - c\n"), vec![vec![1], vec![2, 4]]);
    assert_eq!(
        groups("- p\n  > > - x\n  >\n  > > - y\n"),
        vec![vec![1], vec![2], vec![4]]
    );
    assert_eq!(groups("- p\n  > > - x\n  > >\n  > > - y\n"), vec![vec![1], vec![2, 4]]);
    // Paragraph text with fewer markers continues the quoted item lazily.
    assert_eq!(groups("- p\n  > - b1\n  lazy\n  > - b2\n"), vec![vec![1], vec![2, 4]]);
    assert_eq!(groups("- p\n  >- b1\ntext\n  >- b2\n"), vec![vec![1], vec![2, 4]]);
    // After the blockquote, an item at the holding item's content column
    // starts a new list in that item; a deeper `>` left of the quoted item's
    // content starts a blockquote beside it, and its list is nested in `p`.
    assert_eq!(groups("- p\n  > - b1\n  - q\n"), vec![vec![1], vec![2], vec![3]]);
    assert_eq!(groups("- p\n  > - a\n  >> - b\n"), vec![vec![1], vec![2], vec![3]]);
}

#[test]
fn list_block_item_groups_close_the_list_at_the_block_level_too() {
    // A fence, an HTML block or a blank line that ends a blockquote closes
    // the list at the block's own level the way it closes a nested one; the
    // tracker keeps the items on both sides in one block, so a later item
    // starts a new list at that level instead of nesting in the item the
    // line ended, and an item that would nest in the ended item is a
    // sibling of the item after it. A lazy paragraph line and content at
    // the item's content column continue the item.
    let groups = |content: &str| -> Vec<Vec<usize>> {
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        assert_eq!(ctx.list_blocks.len(), 1, "{content:?}: {:?}", ctx.list_blocks);
        ctx.list_blocks
            .iter()
            .flat_map(|block| ctx.list_block_item_groups(block))
            .collect()
    };
    assert_eq!(groups("- p\n```\n```\n- q\n"), vec![vec![1], vec![4]]);
    assert_eq!(groups("- p\n<!-- x -->\n- q\n"), vec![vec![1], vec![3]]);
    assert_eq!(groups("- p\n```\n```\n  - b\n- c\n"), vec![vec![1], vec![4, 5]]);
    assert_eq!(groups("- p\n<!-- x -->\n  - b\n- c\n"), vec![vec![1], vec![3, 4]]);
    assert_eq!(
        groups("- p\n```\n```\n  > - b\n  lazy\n> - c\n"),
        vec![vec![1], vec![4, 6]]
    );
    assert_eq!(groups("> - a\n> - b\n\n> - c\n"), vec![vec![1, 2], vec![4]]);
    // Controls: the item continues through a lazy line and indented content.
    assert_eq!(groups("- p\nlazy\n- q\n"), vec![vec![1, 3]]);
    assert_eq!(groups("- p\n\n  more\n- q\n"), vec![vec![1, 4]]);
    assert_eq!(groups("- p\n\n  ```\n  ```\n- q\n"), vec![vec![1, 5]]);
}

#[test]
fn commonmark_ordered_lists_preserve_raw_membership_and_start_values() {
    let fixtures = [
        (
            MarkdownFlavor::Standard,
            "11. outer\n     1. nested\n     2. nested\n12. outer\n\nparagraph\n\n1. restart\n2. restart\n\n> 7. quoted\n> 8. quoted\n",
        ),
        (
            MarkdownFlavor::MkDocs,
            "1. outer\n    9. nested\n    10. nested\n2. outer\n\n!!! note\n    4. inside\n    5. inside\n",
        ),
        (
            MarkdownFlavor::Pandoc,
            "(@example) example marker\n\n3) parenthesized\n4) parenthesized\n\n1. ordinary\n",
        ),
    ];

    for (flavor, content) in fixtures {
        let ctx = LintContext::new(content, flavor, None);
        assert!(ctx.commonmark_ordered_lists_cache.get().is_none());
        let raw = crate::utils::code_block_utils::CodeBlockUtils::detect_code_blocks_and_spans(content);
        let mut groups: std::collections::HashMap<usize, Vec<usize>> = std::collections::HashMap::new();

        for line_num in 1..=ctx.lines.len() {
            if ctx.list_item_on_line(line_num).is_some_and(ParsedListItem::is_ordered)
                && let Some(&list_id) = raw.line_to_list.get(&line_num)
            {
                groups.entry(list_id).or_default().push(line_num);
            }
        }

        let mut expected: Vec<_> = groups
            .into_iter()
            .map(|(list_id, mut item_lines)| {
                item_lines.sort_unstable();
                (raw.list_start_values.get(&list_id).copied().unwrap_or(1), item_lines)
            })
            .collect();
        expected.sort_by_key(|(_, lines)| lines.first().copied().unwrap_or(0));

        let lists = ctx.commonmark_ordered_lists();
        assert!(ctx.commonmark_ordered_lists_cache.get().is_some());
        let actual: Vec<_> = lists
            .into_iter()
            .map(|list| {
                (
                    list.start_value(),
                    list.items().map(ParsedListItem::line_num).collect::<Vec<_>>(),
                )
            })
            .collect();
        assert_eq!(actual, expected, "CommonMark grouping drifted for {flavor:?}");
        assert_eq!(lists.len(), expected.len());
        assert_eq!(lists.is_empty(), expected.is_empty());
        for (index, expected_list) in expected.iter().enumerate() {
            let list = lists.get(index).expect("index comes from expected list collection");
            assert_eq!(list.start_value(), expected_list.0);
        }
        assert!(lists.get(lists.len()).is_none());
    }
}

#[test]
fn commonmark_ordered_lists_keep_nested_groups_source_ordered() {
    let content = "11. outer\n     1. nested\n     2. nested\n12. outer\n\ntext\n\n1. restart\n2. restart\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);

    let groups: Vec<_> = ctx
        .commonmark_ordered_lists()
        .into_iter()
        .map(|list| {
            (
                list.start_value(),
                list.items().map(ParsedListItem::line_num).collect::<Vec<_>>(),
            )
        })
        .collect();

    assert_eq!(groups, vec![(11, vec![1, 4]), (1, vec![2, 3]), (1, vec![8, 9])]);
}

#[test]
fn test_offset_to_line_col_edge_cases() {
    let content = "a\nb\nc";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    // line_offsets: [0, 2, 4]
    assert_eq!(ctx.offset_to_line_col(0), (1, 1)); // 'a'
    assert_eq!(ctx.offset_to_line_col(1), (1, 2)); // after 'a'
    assert_eq!(ctx.offset_to_line_col(2), (2, 1)); // 'b'
    assert_eq!(ctx.offset_to_line_col(3), (2, 2)); // after 'b'
    assert_eq!(ctx.offset_to_line_col(4), (3, 1)); // 'c'
    assert_eq!(ctx.offset_to_line_col(5), (3, 2)); // after 'c'
}

#[test]
fn test_offset_to_line_col_non_ascii() {
    // Issue #670: the column is a character offset, not a byte offset.
    // "你好x": 你=bytes 0-2, 好=bytes 3-5, x=byte 6.
    let content = "你好x";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    assert_eq!(ctx.offset_to_line_col(0), (1, 1)); // 你 -> char column 1
    assert_eq!(ctx.offset_to_line_col(3), (1, 2)); // 好 -> char column 2
    assert_eq!(ctx.offset_to_line_col(6), (1, 3)); // x  -> char column 3 (not byte 7)
}

#[test]
fn source_location_queries_define_utf8_crlf_and_eof_boundaries() {
    let content = "éx\r\n中\nlast";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);

    assert_eq!(ctx.line_start_byte(1), Some(0));
    assert_eq!(ctx.line_start_byte(2), Some(5));
    assert_eq!(ctx.line_start_byte(3), Some(9));
    assert_eq!(ctx.line_start_byte(0), None);
    assert_eq!(ctx.line_start_byte(4), None);

    assert_eq!(ctx.line_column_byte_range(1, 2), 2..2);
    assert_eq!(ctx.line_column_byte_range_with_length(1, 1, 2), 0..3);
    assert_eq!(ctx.line_text_byte_range(2, 1, 2), 5..8);

    assert_eq!(ctx.line_content_byte_range(1), 0..3);
    assert_eq!(ctx.whole_line_byte_range(1), 0..5);
    assert_eq!(ctx.line_span_byte_range(1, 2), 0..9);
    assert_eq!(ctx.line_content_byte_range(3), 9..13);
    assert_eq!(ctx.whole_line_byte_range(3), 9..13);

    let eof = content.len();
    assert_eq!(ctx.line_column_byte_range(99, 99), eof..eof);
    assert_eq!(ctx.line_content_byte_range(99), eof..eof);
}

#[test]
fn test_mdx_esm_blocks() {
    let content = r##"import {Chart} from './snowfall.js'
export const year = 2023

# Last year's snowfall

In {year}, the snowfall was above average.
It was followed by a warm spring which caused
flood conditions in many of the nearby rivers.

<Chart color="#fcb32c" year={year} />
"##;

    let ctx = LintContext::new(content, MarkdownFlavor::MDX, None);

    // Check that lines 1 and 2 are marked as ESM blocks
    assert_eq!(ctx.lines.len(), 10);
    assert!(ctx.lines[0].in_esm_block, "Line 1 (import) should be in_esm_block");
    assert!(ctx.lines[1].in_esm_block, "Line 2 (export) should be in_esm_block");
    assert!(!ctx.lines[2].in_esm_block, "Line 3 (blank) should NOT be in_esm_block");
    assert!(
        !ctx.lines[3].in_esm_block,
        "Line 4 (heading) should NOT be in_esm_block"
    );
    assert!(!ctx.lines[4].in_esm_block, "Line 5 (blank) should NOT be in_esm_block");
    assert!(!ctx.lines[5].in_esm_block, "Line 6 (text) should NOT be in_esm_block");
}

#[test]
fn test_mdx_esm_blocks_not_detected_in_standard_flavor() {
    let content = r#"import {Chart} from './snowfall.js'
export const year = 2023

# Last year's snowfall
"#;

    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);

    // ESM blocks should NOT be detected in Standard flavor
    assert!(
        !ctx.lines[0].in_esm_block,
        "Line 1 should NOT be in_esm_block in Standard flavor"
    );
    assert!(
        !ctx.lines[1].in_esm_block,
        "Line 2 should NOT be in_esm_block in Standard flavor"
    );
}

#[test]
fn test_blockquote_with_indented_content() {
    // Lines with `>` followed by heavily-indented content should be detected as blockquotes.
    // The content inside the blockquote may also be detected as a code block (which is correct),
    // but for MD046 purposes, we need to know the line is inside a blockquote.
    let content = r#"# Heading

>      -S socket-path
>                    More text
"#;
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);

    // Line 3 (index 2) should be detected as blockquote
    assert!(
        ctx.lines.get(2).is_some_and(|l| l.blockquote.is_some()),
        "Line 3 should be a blockquote"
    );
    // Line 4 (index 3) should also be blockquote
    assert!(
        ctx.lines.get(3).is_some_and(|l| l.blockquote.is_some()),
        "Line 4 should be a blockquote"
    );

    // Verify blockquote content is correctly parsed
    // Note: spaces_after includes the spaces between `>` and content
    let bq3 = ctx.lines.get(2).unwrap().blockquote.as_ref().unwrap();
    assert_eq!(bq3.content, "-S socket-path");
    assert_eq!(bq3.nesting_level, 1);
    // 6 spaces after the `>` marker
    assert!(bq3.has_multiple_spaces_after_marker);

    let bq4 = ctx.lines.get(3).unwrap().blockquote.as_ref().unwrap();
    assert_eq!(bq4.content, "More text");
    assert_eq!(bq4.nesting_level, 1);
}

#[test]
fn test_blockquote_spaced_nested_markers_are_detected() {
    let content = r#"> > Nested quote content
> > Additional line
"#;
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);

    let bq1 = ctx.lines.first().unwrap().blockquote.as_ref().unwrap();
    assert_eq!(bq1.nesting_level, 2);
    assert_eq!(bq1.prefix, "> > ");
    assert_eq!(bq1.content, "Nested quote content");

    let bq2 = ctx.lines.get(1).unwrap().blockquote.as_ref().unwrap();
    assert_eq!(bq2.nesting_level, 2);
    assert_eq!(bq2.prefix, "> > ");
    assert_eq!(bq2.content, "Additional line");
}

#[test]
fn test_ref_def_with_angle_bracket_destination_containing_space() {
    // CommonMark §6.6 admits <...>-form destinations that contain spaces.
    // Without this, the auto-fix output `[id]: <./has space.md>` (which
    // `format_url_destination` chooses for whitespace-bearing URLs) silently
    // disappears from `ctx.reference_definitions()` on the next parse, breaking
    // dedup in MD054 and ref-def discovery in MD053/MD057.
    let content = "[docs]: <./has space.md>\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    assert_eq!(
        ctx.reference_definitions().len(),
        1,
        "angle-bracket destination must parse"
    );
    assert_eq!(ctx.reference_definitions()[0].id, "docs");
    assert_eq!(
        ctx.reference_definitions()[0].url,
        "./has space.md",
        "URL should be the destination content, not the angle-bracketed form"
    );
    assert_eq!(ctx.reference_definitions()[0].title, None);
}

#[test]
fn test_ref_def_with_angle_bracket_destination_and_title() {
    // The optional title still parses after an angle-bracket destination.
    let content = "[docs]: <./has space.md> \"Help me\"\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    assert_eq!(ctx.reference_definitions().len(), 1);
    assert_eq!(ctx.reference_definitions()[0].url, "./has space.md");
    assert_eq!(ctx.reference_definitions()[0].title.as_deref(), Some("Help me"));
}

#[test]
fn test_ref_def_multiline_title_on_next_line() {
    // CommonMark §4.7: a reference definition's title may sit on the line
    // immediately after the destination. The whole definition - including the
    // title line - is one reference definition.
    let content = "[ref]: https://example.com\n  \"the title\"\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    assert_eq!(ctx.reference_definitions().len(), 1);
    assert_eq!(ctx.reference_definitions()[0].title.as_deref(), Some("the title"));
    // The byte range and is_in_reference_def cover the continuation title line.
    let quote = content.find('"').unwrap();
    assert!(
        ctx.is_in_reference_def(quote),
        "title line should be inside the ref def"
    );
    // The title byte range spans the delimiters exactly, and byte_end reaches
    // the end of the continuation line (the byte before its newline).
    let def = &ctx.reference_definitions()[0];
    assert_eq!(
        def.title_byte_start,
        Some(quote),
        "title_byte_start is the opening quote"
    );
    assert_eq!(
        def.title_byte_end,
        Some(quote + "\"the title\"".len()),
        "title_byte_end is one past the closing quote"
    );
    assert_eq!(
        def.byte_end,
        content.trim_end_matches('\n').len(),
        "byte_end reaches end of title line"
    );
}

#[test]
fn test_ref_def_single_quote_and_paren_title_on_next_line() {
    for content in [
        "[ref]: https://example.com\n  'the title'\n",
        "[ref]: https://example.com\n  (the title)\n",
    ] {
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        assert_eq!(ctx.reference_definitions().len(), 1, "input: {content:?}");
        assert_eq!(
            ctx.reference_definitions()[0].title.as_deref(),
            Some("the title"),
            "input: {content:?}"
        );
    }
}

#[test]
fn test_ref_def_blank_line_breaks_multiline_title() {
    // A blank line between the destination and a quoted line means the quoted
    // line is a separate paragraph, not the definition's title.
    let content = "[ref]: https://example.com\n\n\"not a title\"\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    assert_eq!(ctx.reference_definitions().len(), 1);
    assert_eq!(ctx.reference_definitions()[0].title, None);
    let quote = content.find('"').unwrap();
    assert!(
        !ctx.is_in_reference_def(quote),
        "a blank-separated quoted line is not part of the ref def"
    );
}

#[test]
fn test_ref_def_non_title_next_line_not_consumed() {
    // The line after the destination is only a title if it is *only* a quoted
    // or parenthesised title; ordinary prose is a separate paragraph.
    let content = "[ref]: https://example.com\nordinary paragraph text\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    assert_eq!(ctx.reference_definitions().len(), 1);
    assert_eq!(ctx.reference_definitions()[0].title, None);
    let para = content.find("ordinary").unwrap();
    assert!(
        !ctx.is_in_reference_def(para),
        "a following paragraph is not part of the ref def"
    );
}

#[test]
fn test_ref_def_inline_title_unaffected_by_lookahead() {
    // A definition that already has its title on the destination line is
    // unchanged; the next line is not pulled in.
    let content = "[ref]: https://example.com \"inline\"\n\"separate\"\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    assert_eq!(ctx.reference_definitions().len(), 1);
    assert_eq!(ctx.reference_definitions()[0].title.as_deref(), Some("inline"));
    let sep = content.find("\"separate\"").unwrap();
    assert!(
        !ctx.is_in_reference_def(sep),
        "the inline-title def must not absorb the next line"
    );
}

#[test]
fn test_ref_def_multiline_title_in_blockquote() {
    // A reference definition inside a blockquote may also carry its title on
    // the following (still blockquoted) line.
    let content = "> [ref]: https://example.com\n>  \"the title\"\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    assert_eq!(ctx.reference_definitions().len(), 1);
    assert_eq!(ctx.reference_definitions()[0].title.as_deref(), Some("the title"));
}

#[test]
fn test_ref_def_paren_title_with_escaped_parens() {
    // CommonMark §4.7 paren-form titles may contain `(`/`)` only when
    // backslash-escaped. Both pulldown-cmark and the rumdl ref-def regex
    // unescape the captured title (per CommonMark §6.1) so downstream rules
    // see the same value regardless of which path produced it.
    let content = "[docs]: https://example.com (title \\(x\\))\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    assert_eq!(ctx.reference_definitions().len(), 1);
    assert_eq!(ctx.reference_definitions()[0].url, "https://example.com");
    assert_eq!(
        ctx.reference_definitions()[0].title.as_deref(),
        Some("title (x)"),
        "title must be unescaped to match pulldown-cmark's parsed value"
    );
}

#[test]
fn mkdocs_html_keeps_code_spans_and_real_image_offsets() {
    for (open, close) in [
        ("<div markdown=\"1\">\r\n", "\r\n</div>"),
        ("<p markdown=\"1\">", "</p>"),
        ("<p markdown=\"1\">    ", "</p>"),
        ("<div markdown=\"1\"><div markdown=\"1\">", "</div></div>"),
        ("<details markdown=\"1\">\n<summary>More</summary>\n", "\n</details>"),
        ("<div title=\"a>b\" markdown=\"span\">\n", "\n</div>"),
    ] {
        let input = format!("{open}é `` ` ![a](u) [x](v) `` and ![real](w){close}\n");
        let ctx = LintContext::new(&input, MarkdownFlavor::MkDocs, None);
        let spans = ctx.code_spans();
        assert_eq!(spans.len(), 1, "{input}");
        assert_eq!(
            &input[spans[0].byte_offset..spans[0].byte_end],
            "`` ` ![a](u) [x](v) ``"
        );
        assert!(ctx.links().is_empty(), "{input}");
        assert_eq!(ctx.images().len(), 1, "{input}");
        let image = &ctx.images()[0];
        assert_eq!(&input[image.byte_offset..image.byte_end], "![real](w)");
    }
}

#[test]
fn mkdocs_multiline_code_stays_within_one_html_element() {
    let input =
        "!!! note\n\n    <div markdown=\"1\">\n\n    `start\n    <span>\n    ![a](u)` and ![b](v)\n\n    </div>\n";
    for markup in [
        input.to_owned(),
        input.replace("span", "picture"),
        "<div markdown=\"1\">\n<span>\n`![a](u)` and ![b](v)\n</span>\n</div>\n".to_owned(),
    ] {
        let ctx = LintContext::new(&markup, MarkdownFlavor::MkDocs, None);
        assert_eq!(ctx.images().len(), 1, "{markup}");
        assert_eq!(ctx.images()[0].alt_text, "b");
    }

    for adjacent in [
        "<p markdown=\"1\">one `</p>\n<p markdown=\"1\">![real](v) `</p>\n",
        "<p markdown=\"1\">one `</p><p markdown=\"1\">![real](v) `</p>\n",
        "<div markdown=\"1\">\n<p>one `</p>\n![real](v) `\n</div>\n",
    ] {
        let ctx = LintContext::new(adjacent, MarkdownFlavor::MkDocs, None);
        assert!(ctx.code_spans().is_empty(), "{adjacent}");
        assert_eq!(ctx.images()[0].alt_text, "real");
    }
}

#[test]
fn mkdocs_table_pipe_inside_code_does_not_expose_an_image() {
    let input = "!!! note\n\n    | A | B |\n    |---|---|\n    | `x|![a](u)` | ![real](v) |\n";
    let ctx = LintContext::new(input, MarkdownFlavor::MkDocs, None);
    assert_eq!(ctx.images().len(), 1);
    assert_eq!(ctx.images()[0].alt_text, "real");
    let excess = "!!! note\n\n    | A | B |\n    |---|---|\n    | x | y | `![a](u)` |\n";
    let ctx = LintContext::new(excess, MarkdownFlavor::MkDocs, None);
    assert!(ctx.images().is_empty());
}

#[test]
fn mkdocs_fallback_keeps_the_complete_parenthesized_destination() {
    let input = "!!! note\n\n    ![](diagram_(v2).png) and [ Rust ](wiki/Rust_(language) \"title\")\n";
    let ctx = LintContext::new(input, MarkdownFlavor::MkDocs, None);
    let image = &ctx.images()[0];
    assert_eq!(image.url, "diagram_(v2).png");
    assert_eq!(&input[image.byte_offset..image.byte_end], "![](diagram_(v2).png)");
    let link = &ctx.links()[0];
    assert_eq!(link.url, "wiki/Rust_(language)");
    assert_eq!(link.title.as_deref(), Some("title"));
    assert_eq!(
        &input[link.byte_offset..link.byte_end],
        "[ Rust ](wiki/Rust_(language) \"title\")"
    );
}

#[test]
fn mkdocs_link_targets_cannot_supply_fallback_links_or_images() {
    for (open, close) in [
        ("!!! note\n\n    ", ""),
        ("=== \"Tab\"\n\n    ", ""),
        ("<div markdown=\"1\">\n", "\n</div>"),
    ] {
        for sample in [
            "[x]( u 'see ![a](u)')",
            "[x](<foo![a](u)>)",
            "[x ![nested](v)]( u 'see ![a](u)')",
            "[]( u \"see ![a](u)\")",
            "![x]( u 'see [a](u)')",
            "[x]( u 'see ![a][missing]')",
            "[x]( u 'see [a][missing]')",
        ] {
            let input = format!("{open}{sample} and ![real](w){close}\n");
            let ctx = LintContext::new(&input, MarkdownFlavor::MkDocs, None);
            if sample.contains("nested") {
                assert!(ctx.images().iter().any(|i| i.alt_text == "nested"), "{input}");
            }
            assert!(ctx.links().iter().all(|l| l.text != "a"), "{input}");
            assert!(ctx.unresolved_links().is_empty(), "{input}");
            assert!(ctx.unresolved_images().is_empty(), "{input}");
            assert!(ctx.images().iter().all(|i| i.alt_text != "a"), "{input}");
            assert!(ctx.images().iter().any(|i| i.alt_text == "real"), "{input}");
        }
    }
}

#[test]
fn test_mkdocs_admonition_link_with_paren_title() {
    // pulldown-cmark treats indented MkDocs admonition content as a code block,
    // so the inline link is recovered by the regex fallback in
    // `parse_links_images_pulldown`. The fallback must recognize all three
    // CommonMark §6.7 title delimiter forms — including `(...)` — otherwise
    // a link like `[doc](url (title))` is parsed with title=None and MD054
    // auto-fix silently strips the title when rewriting the link.
    let content = "!!! note\n    See [doc](https://example.com (paren title)) here.\n";
    let ctx = LintContext::new(content, MarkdownFlavor::MkDocs, None);
    let link = ctx
        .links()
        .iter()
        .find(|l| l.url == "https://example.com")
        .expect("MkDocs fallback must surface the link");
    assert_eq!(
        link.title.as_deref(),
        Some("paren title"),
        "paren-form title must be captured by the MkDocs link fallback"
    );
}

#[test]
fn test_mkdocs_admonition_image_with_paren_title() {
    // Mirror of the link test for images.
    let content = "!!! note\n    See ![alt](https://example.com/x.png (paren title)) here.\n";
    let ctx = LintContext::new(content, MarkdownFlavor::MkDocs, None);
    let img = ctx
        .images()
        .iter()
        .find(|i| i.url == "https://example.com/x.png")
        .expect("MkDocs fallback must surface the image");
    assert_eq!(
        img.title.as_deref(),
        Some("paren title"),
        "paren-form title must be captured by the MkDocs image fallback"
    );
}

#[test]
fn parsed_link_queries_preserve_document_order_and_half_open_ranges() {
    let content = "[one](a)\n![pic](b) and [two](c)\n\n[Docs]: ./guide.md\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);

    assert_eq!(
        ctx.links_on_line(1)
            .iter()
            .map(|link| link.text.as_ref())
            .collect::<Vec<_>>(),
        ["one"]
    );
    assert_eq!(
        ctx.links_on_line(2)
            .iter()
            .map(|link| link.text.as_ref())
            .collect::<Vec<_>>(),
        ["two"]
    );
    assert!(ctx.links_on_line(3).is_empty());
    assert_eq!(
        ctx.images_on_line(2)
            .iter()
            .map(|image| image.alt_text.as_ref())
            .collect::<Vec<_>>(),
        ["pic"]
    );

    let first_link_start = content.find("[one]").unwrap();
    let second_link_start = content.find("[two]").unwrap();
    let image_start = content.find("![pic]").unwrap();

    let first_link = ctx.link_starting_at(first_link_start).unwrap();
    assert!(std::ptr::eq(ctx.link_containing(first_link_start).unwrap(), first_link));
    assert!(std::ptr::eq(
        ctx.link_containing(first_link.byte_end - 1).unwrap(),
        first_link
    ));
    assert!(ctx.link_containing(first_link.byte_end).is_none());
    assert_eq!(ctx.links_starting_before_or_at(second_link_start).len(), 2);

    let image = ctx.image_starting_at(image_start).unwrap();
    assert!(std::ptr::eq(ctx.image_containing(image_start).unwrap(), image));
    assert!(std::ptr::eq(ctx.image_containing(image.byte_end - 1).unwrap(), image));
    assert!(ctx.image_containing(image.byte_end).is_none());

    let definition = ctx.reference_definition("DOCS").unwrap();
    assert_eq!(definition.url, "./guide.md");
    assert_eq!(ctx.get_reference_url("docs"), Some("./guide.md"));
}

#[test]
fn parsed_links_remain_ordered_after_regex_fallbacks() {
    // Undefined reference links are appended after the pulldown-cmark pass.
    // Queries rely on the final collections being restored to document order.
    let content = "\
# Document

See [undefined-ref] for details.

Some text with [another-undef-ref] here.

Short text [link](https://example.com/a-very-long-destination).
";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);

    assert!(
        ctx.links()
            .windows(2)
            .all(|pair| { (pair[0].line, pair[0].byte_offset) <= (pair[1].line, pair[1].byte_offset) })
    );
    assert!(
        ctx.images()
            .windows(2)
            .all(|pair| { (pair[0].line, pair[0].byte_offset) <= (pair[1].line, pair[1].byte_offset) })
    );
}

#[test]
fn test_wiki_embed_has_no_alt_text() {
    // A wiki embed has no alt-text slot: `![[note]]` transcludes the target and
    // the pipe in `![[image.png|300]]` sets the rendered dimensions. Reading the
    // pipe portion as alt text made MD045 accept `![[a.png|300]]` and report
    // `![[a.png]]`, neither of which the author can act on.
    for (content, url) in [
        ("![[image.png]]\n", "image.png"),
        ("![[image.png|300]]\n", "image.png"),
        ("![[image.png|Some description]]\n", "image.png"),
        ("![[subfolder/image.png|640x480]]\n", "subfolder/image.png"),
    ] {
        for flavor in [MarkdownFlavor::Obsidian, MarkdownFlavor::Standard] {
            let ctx = LintContext::new(content, flavor, None);
            assert_eq!(ctx.images().len(), 1, "{flavor:?}: {content:?}");
            assert_eq!(ctx.images()[0].url, url, "{flavor:?}: {content:?}");
            assert_eq!(
                ctx.images()[0].alt_text,
                "",
                "{flavor:?}: {content:?} has no alt-text slot"
            );
        }
    }
}

/// The text of the first link in `content`, parsed with the standard flavor.
fn first_link_text(content: &str) -> String {
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    ctx.links()
        .first()
        .unwrap_or_else(|| panic!("the link must be parsed: {content:?}"))
        .text
        .to_string()
}

#[test]
fn image_descriptions_follow_the_parsed_label_boundary() {
    for label in [
        "`[`",
        "a ``]`` b",
        r#"<i title="[">x</i>"#,
        "a `]( other` b",
        "a $[$ b",
        r"a \[ b \] c",
        "a [link](u]v)",
        "a ![inner](u]v)",
        "前 [r][]",
        "前 ![r][]",
        r"前 [r]\[]",
        r"前 ![r]\[]",
        "a `]`\r\n   ",
        "plain",
        "",
    ] {
        for (suffix, destination) in [("(u]v)", "u]v"), ("[r]", "/target")] {
            let source = format!("![{label}]{suffix}\n\n[r]: /target\n");
            let ctx = LintContext::new(&source, MarkdownFlavor::Standard, None);
            let outer = ctx.images().iter().find(|image| image.byte_offset == 0).unwrap();
            assert_eq!(outer.alt_text, label, "{source:?}");
            assert_eq!(outer.url, destination, "{source:?}");
            assert_eq!(outer.byte_end, 3 + label.len() + suffix.len(), "{source:?}");
        }
    }
}

#[test]
fn wiki_display_text_requires_a_complete_image_before_reporting_its_source() {
    for tail in ["", "中", "![]"] {
        let content = format!("[[a ![x](u|{tail})]]");
        let ctx = LintContext::new(&content, MarkdownFlavor::Obsidian, None);
        assert_eq!(ctx.links()[0].text, "x");
        assert!(ctx.images().is_empty(), "{content}");
    }
    for content in ["[[a ![](u|![](v))]]", "[[a ![](u|![foo](v))]]"] {
        let ctx = LintContext::new(content, MarkdownFlavor::Obsidian, None);
        assert!(ctx.images().is_empty(), "{content}");
    }
    let ctx = LintContext::new("[[a ![x|![y](u)](v)]]", MarkdownFlavor::Obsidian, None);
    assert_eq!(ctx.images().len(), 1);
    assert_eq!(ctx.images()[0].url, "u");
    assert_eq!(ctx.images()[0].alt_text, "y");
    let ctx = LintContext::new("[[a|![](url)]]", MarkdownFlavor::Obsidian, None);
    assert_eq!(ctx.images()[0].alt_text, "");
    let ctx = LintContext::new("[[a|![x](url)]]", MarkdownFlavor::Obsidian, None);
    assert_eq!(ctx.links()[0].text, "x");
    assert_eq!(ctx.images()[0].alt_text, "x");
    assert_eq!(ctx.images()[0].byte_offset, 4);
}

#[test]
fn clipped_wiki_images_protect_only_the_reported_span() {
    for (source, clipped) in [
        ("[[a ![x|y](path)]] [[a|![z](url)]]", "y](path)"),
        ("[[a ![](u|![](v))]] [[a|![z](url)]]", "![](v))"),
    ] {
        let ctx = LintContext::new(source, MarkdownFlavor::Obsidian, None);
        let start = source.find(clipped).unwrap();
        for pos in 0..=source.len() {
            assert_eq!(
                ctx.clipped_label_containing(pos).is_some(),
                (start..start + clipped.len()).contains(&pos),
                "{source} at {pos}"
            );
        }
        assert_eq!(ctx.images().len(), 1);
        assert_eq!(ctx.images()[0].url, "url");
    }
}

#[test]
fn rejected_wiki_image_ranges_do_not_become_reference_images() {
    let input = "[[a ![x]( u|![fake][missing])]]\n\n![other][unknown]\n";
    let ctx = LintContext::new(input, MarkdownFlavor::Obsidian, None);
    assert!(ctx.images().is_empty());
    assert_eq!(ctx.unresolved_images().len(), 1);
    assert_eq!(ctx.unresolved_images()[0].alt_text, "other");
}

#[test]
fn empty_images_in_wiki_displays_keep_their_container_context() {
    for (source, url) in [
        ("> [[a|![](\n> url)]]", "url"),
        ("> [[a ![](u)|![](\n> url|v)]]", "url|v"),
        ("[[a|![](url&#124;)]]", "url|"),
        ("[[a|![](url&vert;)]]", "url|"),
    ] {
        let ctx = LintContext::new(source, MarkdownFlavor::Obsidian, None);
        assert_eq!(ctx.images().len(), 1, "{source}");
        assert_eq!(ctx.images()[0].alt_text, "");
        assert_eq!(ctx.images()[0].url, url);
    }
}

#[test]
fn test_label_holding_an_unmatched_backtick_reads_to_its_bracket() {
    // One backtick opens nothing, because no second run closes it. A scan that
    // toggles a code-span flag per backtick reads the rest of the link as code
    // and finds no bracket at all.
    let content = "[literal `](missing.md \"See ](./existing.md)\")\n";
    assert_eq!(first_link_text(content), "literal `");
}

#[test]
fn test_label_holding_inline_html_reads_to_its_bracket() {
    // The bracket inside the attribute is HTML, not the opener of a nested
    // label, so it must not raise the depth a bracket scan counts.
    let content = "[<i title=\"[\">text</i>](missing.md)\n";
    assert_eq!(first_link_text(content), "<i title=\"[\">text</i>");
}

#[test]
fn test_label_holding_a_two_backtick_code_span_reads_to_its_bracket() {
    // The code span holds a bracket and a paren of its own, and it wraps onto
    // another line. Neither ends the label.
    let content = "[``a\n](./exists.md)``](exists.md)\n";
    assert_eq!(first_link_text(content), "``a\n](./exists.md)``");
}

#[test]
fn test_label_holding_an_escaped_bracket_reads_to_its_bracket() {
    // An escaped bracket is text. The label ends at the next unescaped one, and
    // the text keeps the backslash as written.
    let content = "[a\\]b](url)\n";
    assert_eq!(first_link_text(content), "a\\]b");
}

#[test]
fn test_label_holding_a_nested_image_reads_to_its_bracket() {
    let content = "[![alt](x.png)](y.md)\n";
    assert_eq!(first_link_text(content), "![alt](x.png)");
}

#[test]
fn test_label_holding_a_collapsed_reference_image_reads_to_its_bracket() {
    // The parse's range for a collapsed image stops at the bracket closing its
    // description and leaves out the `[]` after it, so the label's own bracket
    // lies past where the image's events reach.
    let content = "[![alt][]](target1.md)\n\n[alt]: exists.png\n";
    assert_eq!(first_link_text(content), "![alt][]");
}

#[test]
fn test_label_holding_a_collapsed_reference_image_between_text_reads_to_its_bracket() {
    // A control for test_label_holding_a_collapsed_reference_image_reads_to_its_bracket:
    // the text after the image reaches past the image's own range, so the
    // label's end is found from that text and holds whatever the collapsed
    // image's range covers. A failure here is in the bracket scan rather than
    // in how far a collapsed image reaches.
    let content = "[before ![alt][] after](target4.md)\n\n[alt]: exists.png\n";
    assert_eq!(first_link_text(content), "before ![alt][] after");
}

#[test]
fn test_label_ending_in_whitespace_after_a_collapsed_reference_image_reads_to_its_bracket() {
    // A control for test_label_holding_a_collapsed_reference_image_reads_to_its_bracket:
    // the space after the image is text that reaches past the image's own
    // range, so the label's end is found from it and holds whatever the
    // collapsed image's range covers. A failure here is in the bracket scan
    // rather than in how far a collapsed image reaches.
    let content = "[![alt][] ](t.md)\n\n[alt]: exists.png\n";
    assert_eq!(first_link_text(content), "![alt][] ");
}

#[test]
fn test_reference_label_holding_a_collapsed_reference_image_reads_to_its_bracket() {
    let content = "[![alt][]][ref]\n\n[alt]: exists.png\n[ref]: target5.md\n";
    assert_eq!(first_link_text(content), "![alt][]");
}

#[test]
fn test_an_empty_label_reads_as_empty() {
    let content = "[](url)\n";
    assert_eq!(first_link_text(content), "");
}

#[test]
fn test_a_label_wrapping_onto_an_indented_line_keeps_the_break_and_the_indent() {
    // The text is the source between the brackets, so the newline and the
    // continuation line's indent are part of it.
    let content = "- [wrapped\n  text](./gone.md)\n";
    assert_eq!(first_link_text(content), "wrapped\n  text");
}

#[test]
fn test_a_label_ending_in_whitespace_reads_to_its_bracket() {
    // The inline events stop at the last content, so the trailing spaces on the
    // continuation line lie between the last event and the bracket.
    let content = "[   \n  ](url)\n";
    assert_eq!(first_link_text(content), "   \n  ");
}

#[test]
fn test_a_label_wrapping_inside_a_blockquote_keeps_the_marker() {
    // The continuation line's blockquote marker sits in the label's source span
    // and no event covers it.
    let content = "> [a\n>   ](url)\n";
    assert_eq!(first_link_text(content), "a\n>   ");
}

#[test]
fn simple_wiki_and_unresolved_labels_borrow_their_source() {
    let wiki = LintContext::new("[[here|details]]", MarkdownFlavor::Obsidian, None);
    assert!(matches!(wiki.links()[0].text, std::borrow::Cow::Borrowed("details")));

    let ctx = LintContext::new("[label][missing] ![alt][missing]", MarkdownFlavor::Standard, None);
    assert!(matches!(
        ctx.unresolved_links()[0].text,
        std::borrow::Cow::Borrowed("label")
    ));
    assert!(matches!(
        ctx.unresolved_images()[0].alt_text,
        std::borrow::Cow::Borrowed("alt")
    ));
}

#[test]
fn explicitly_empty_wikilink_display_is_not_the_target() {
    let input = "[[here|]] [[here|details]] [[here]]";
    let ctx = LintContext::new(input, MarkdownFlavor::Obsidian, None);
    let displays: Vec<_> = ctx.links().iter().map(|link| link.text.as_ref()).collect();
    assert_eq!(displays, ["", "details", "here"]);
}

#[test]
fn test_wikilink_text_survives_a_nested_image() {
    // A wikilink is the only link whose text is the concatenation of its parse
    // events rather than the source between its brackets, so the nested image's
    // events must leave the text accumulated so far in place.
    let content = "[[Target|Display ![alt](x.png) more]]\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Obsidian, None);
    let link = ctx
        .links()
        .iter()
        .find(|l| l.url == "Target")
        .expect("the wikilink must be parsed");
    assert_eq!(link.text, "Display alt more");
}

#[test]
fn test_ref_def_angle_bracket_destination_with_escaped_brackets() {
    // CommonMark §6.6 angle-bracket destinations admit `\<` and `\>` so the
    // round-trip from `format_url_destination` (which emits `<a\<b\>c>` when
    // a URL contains `<` or `>`) is recovered on the next parse instead of
    // silently dropping the def out of `ctx.reference_definitions()`.
    let content = "[id]: <a\\<b\\>c>\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    assert_eq!(
        ctx.reference_definitions().len(),
        1,
        "escaped angle-bracket destination must round-trip through the regex"
    );
    assert_eq!(ctx.reference_definitions()[0].id, "id");
    assert_eq!(ctx.reference_definitions()[0].title, None);
}

#[test]
fn test_ref_def_label_with_escaped_closing_bracket() {
    // CommonMark ends a link label at the first right bracket that is *not*
    // backslash-escaped, so `ref1\[\]` and `ref2\]` are single labels. A label
    // scan that stops at any `]` drops these definitions entirely, which makes
    // MD034 lint the destination as prose and hides them from MD053.
    //
    // The stored id keeps its backslashes: label normalization case-folds and
    // collapses whitespace but does not unescape, and pulldown-cmark reports
    // the raw id, so both sides must agree for reference matching to work.
    let content = "[ref1\\[\\]]: https://example.com/ref1\n[ref2\\]]: https://example.com/ref2\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let ids: Vec<&str> = ctx.reference_definitions().iter().map(|d| d.id.as_str()).collect();
    assert_eq!(
        ids,
        vec!["ref1\\[\\]", "ref2\\]"],
        "an escaped `]` must not terminate the label scan"
    );
    assert_eq!(ctx.reference_definitions()[0].url, "https://example.com/ref1");
    assert_eq!(ctx.reference_definitions()[1].url, "https://example.com/ref2");
}

#[test]
fn test_ref_def_double_quoted_title_with_escaped_quote() {
    // Title delimiter `"` may appear inside the title only when backslash-escaped;
    // `format_title` produces this form whenever the unescaped title contains `"`,
    // so the regex must accept it or the freshly generated def disappears from
    // the next pass and MD053/MD057/dedup all break. The captured title is
    // unescaped (CommonMark §6.1) so it matches pulldown-cmark's parsed value.
    let content = "[id]: https://example.com \"he said \\\"hi\\\"\"\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    assert_eq!(ctx.reference_definitions().len(), 1);
    assert_eq!(ctx.reference_definitions()[0].url, "https://example.com");
    assert_eq!(
        ctx.reference_definitions()[0].title.as_deref(),
        Some("he said \"hi\""),
        "title must be unescaped to match pulldown-cmark's parsed value"
    );
}

#[test]
fn test_ref_def_single_quoted_title_with_escaped_quote() {
    let content = "[id]: https://example.com 'it\\'s fine'\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    assert_eq!(ctx.reference_definitions().len(), 1);
    assert_eq!(ctx.reference_definitions()[0].url, "https://example.com");
    assert_eq!(
        ctx.reference_definitions()[0].title.as_deref(),
        Some("it's fine"),
        "title must be unescaped to match pulldown-cmark's parsed value"
    );
}

#[test]
fn test_ref_def_url_unescapes_backslash_escapes() {
    // CommonMark §6.1: a backslash before any ASCII punctuation character
    // produces the literal character; the backslash itself is removed. The
    // rumdl regex fallback must apply this transform so `ctx.reference_definitions()[i].url`
    // matches what pulldown-cmark exposes via `Tag::Link`/`Tag::Image`. Without
    // this, MD053/MD054/MD057 would see `https://e.com/path\(1\)` while the
    // parser sees `https://e.com/path(1)`, and any rule that copies the value
    // back into the document would corrupt it.
    let content = "[id]: https://e.com/path\\(1\\)\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    assert_eq!(ctx.reference_definitions().len(), 1);
    assert_eq!(
        ctx.reference_definitions()[0].url,
        "https://e.com/path(1)",
        "URL must be unescaped per CommonMark §6.1"
    );
}

#[test]
fn test_ref_def_unescape_preserves_non_punctuation_backslash() {
    // CommonMark §6.1 explicitly limits the escape to ASCII punctuation. A
    // backslash followed by a letter, digit, or whitespace is preserved
    // verbatim (the backslash stays in the output). Verifying this guards
    // against an over-eager unescape that would silently drop backslashes
    // from URL paths and titles.
    let content = "[id]: https://e.com/p\\ath \"a\\b c\"\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    assert_eq!(ctx.reference_definitions().len(), 1);
    assert_eq!(
        ctx.reference_definitions()[0].url,
        "https://e.com/p\\ath",
        "backslash before non-punctuation must remain in URL"
    );
    assert_eq!(
        ctx.reference_definitions()[0].title.as_deref(),
        Some("a\\b c"),
        "backslash before non-punctuation must remain in title"
    );
}

#[test]
fn test_footnote_definitions_not_parsed_as_reference_defs() {
    // Footnote definitions use [^id]: syntax and should NOT be parsed as reference definitions
    let content = r#"# Title

A footnote[^1].

[^1]: This is the footnote content.

[^note]: Another footnote with [link](https://example.com).

[regular]: ./path.md "A real reference definition"
"#;
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);

    // Should only have one reference definition (the regular one)
    assert_eq!(
        ctx.reference_definitions().len(),
        1,
        "Footnotes should not be parsed as reference definitions"
    );

    // The only reference def should be the regular one
    assert_eq!(ctx.reference_definitions()[0].id, "regular");
    assert_eq!(ctx.reference_definitions()[0].url, "./path.md");
    assert_eq!(
        ctx.reference_definitions()[0].title,
        Some("A real reference definition".to_string())
    );
}

#[test]
fn test_footnote_with_inline_link_not_misidentified() {
    // Regression test for issue #286: footnote containing an inline link
    // was incorrectly parsed as a reference definition with URL "[link](url)"
    let content = r#"# Title

A footnote[^1].

[^1]: [link](https://www.google.com).
"#;
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);

    // Should have no reference definitions
    assert!(
        ctx.reference_definitions().is_empty(),
        "Footnote with inline link should not create a reference definition"
    );
}

#[test]
fn test_various_footnote_formats_excluded() {
    // Test various footnote ID formats are all excluded
    let content = r#"[^1]: Numeric footnote
[^note]: Named footnote
[^a]: Single char footnote
[^long-footnote-name]: Long named footnote
[^123abc]: Mixed alphanumeric

[ref1]: ./file1.md
[ref2]: ./file2.md
"#;
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);

    // Should only have the two regular reference definitions
    assert_eq!(
        ctx.reference_definitions().len(),
        2,
        "Only regular reference definitions should be parsed"
    );

    let ids: Vec<&str> = ctx.reference_definitions().iter().map(|r| r.id.as_str()).collect();
    assert!(ids.contains(&"ref1"));
    assert!(ids.contains(&"ref2"));
    assert!(!ids.iter().any(|id| id.starts_with('^')));
}

// ==================================================================
// Tests for has_char and char_count methods
// =========================================================================

#[test]
fn test_has_char_tracked_characters() {
    // Test all 12 tracked characters
    let content =
        "# Heading\n* list item\n_emphasis_ and -hyphen-\n+ plus\n> quote\n| table |\n[link]\n`code`\n<html>\n!image";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);

    // All tracked characters should be detected
    assert!(ctx.has_char('#'), "Should detect hash");
    assert!(ctx.has_char('*'), "Should detect asterisk");
    assert!(ctx.has_char('_'), "Should detect underscore");
    assert!(ctx.has_char('-'), "Should detect hyphen");
    assert!(ctx.has_char('+'), "Should detect plus");
    assert!(ctx.has_char('>'), "Should detect gt");
    assert!(ctx.has_char('|'), "Should detect pipe");
    assert!(ctx.has_char('['), "Should detect bracket");
    assert!(ctx.has_char('`'), "Should detect backtick");
    assert!(ctx.has_char('<'), "Should detect lt");
    assert!(ctx.has_char('!'), "Should detect exclamation");
    assert!(ctx.has_char('\n'), "Should detect newline");
}

#[test]
fn test_has_char_absent_characters() {
    let content = "Simple text without special chars";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);

    // None of the tracked characters should be present
    assert!(!ctx.has_char('#'), "Should not detect hash");
    assert!(!ctx.has_char('*'), "Should not detect asterisk");
    assert!(!ctx.has_char('_'), "Should not detect underscore");
    assert!(!ctx.has_char('-'), "Should not detect hyphen");
    assert!(!ctx.has_char('+'), "Should not detect plus");
    assert!(!ctx.has_char('>'), "Should not detect gt");
    assert!(!ctx.has_char('|'), "Should not detect pipe");
    assert!(!ctx.has_char('['), "Should not detect bracket");
    assert!(!ctx.has_char('`'), "Should not detect backtick");
    assert!(!ctx.has_char('<'), "Should not detect lt");
    assert!(!ctx.has_char('!'), "Should not detect exclamation");
    // Note: single line content has no newlines
    assert!(!ctx.has_char('\n'), "Should not detect newline in single line");
}

#[test]
fn test_has_char_fallback_for_untracked() {
    let content = "Text with @mention and $dollar and %percent";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);

    // Untracked characters should fall back to content.contains()
    assert!(ctx.has_char('@'), "Should detect @ via fallback");
    assert!(ctx.has_char('$'), "Should detect $ via fallback");
    assert!(ctx.has_char('%'), "Should detect % via fallback");
    assert!(!ctx.has_char('^'), "Should not detect absent ^ via fallback");
}

#[test]
fn test_char_count_tracked_characters() {
    let content =
        "## Heading ##\n***bold***\n__emphasis__\n---\n+++\n>> nested\n|| table ||\n[[link]]\n``code``\n<<html>>\n!!";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);

    // Count each tracked character
    assert_eq!(ctx.char_count('#'), 4, "Should count 4 hashes");
    assert_eq!(ctx.char_count('*'), 6, "Should count 6 asterisks");
    assert_eq!(ctx.char_count('_'), 4, "Should count 4 underscores");
    assert_eq!(ctx.char_count('-'), 3, "Should count 3 hyphens");
    assert_eq!(ctx.char_count('+'), 3, "Should count 3 pluses");
    assert_eq!(ctx.char_count('>'), 4, "Should count 4 gt (2 nested + 2 in <<html>>)");
    assert_eq!(ctx.char_count('|'), 4, "Should count 4 pipes");
    assert_eq!(ctx.char_count('['), 2, "Should count 2 brackets");
    assert_eq!(ctx.char_count('`'), 4, "Should count 4 backticks");
    assert_eq!(ctx.char_count('<'), 2, "Should count 2 lt");
    assert_eq!(ctx.char_count('!'), 2, "Should count 2 exclamations");
    assert_eq!(ctx.char_count('\n'), 10, "Should count 10 newlines");
}

#[test]
fn test_char_count_zero_for_absent() {
    let content = "Plain text";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);

    assert_eq!(ctx.char_count('#'), 0);
    assert_eq!(ctx.char_count('*'), 0);
    assert_eq!(ctx.char_count('_'), 0);
    assert_eq!(ctx.char_count('\n'), 0);
}

#[test]
fn test_char_count_fallback_for_untracked() {
    let content = "@@@ $$ %%%";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);

    assert_eq!(ctx.char_count('@'), 3, "Should count 3 @ via fallback");
    assert_eq!(ctx.char_count('$'), 2, "Should count 2 $ via fallback");
    assert_eq!(ctx.char_count('%'), 3, "Should count 3 % via fallback");
    assert_eq!(ctx.char_count('^'), 0, "Should count 0 for absent char");
}

#[test]
fn test_char_count_empty_content() {
    let ctx = LintContext::new("", MarkdownFlavor::Standard, None);

    assert_eq!(ctx.char_count('#'), 0);
    assert_eq!(ctx.char_count('*'), 0);
    assert_eq!(ctx.char_count('@'), 0);
    assert!(!ctx.has_char('#'));
    assert!(!ctx.has_char('@'));
}

// =========================================================================
// Tests for is_in_html_tag method
// =========================================================================

#[test]
fn test_is_in_html_tag_simple() {
    let content = "<div>content</div>";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);

    // Inside opening tag
    assert!(ctx.is_in_html_tag(0), "Position 0 (<) should be in tag");
    assert!(ctx.is_in_html_tag(1), "Position 1 (d) should be in tag");
    assert!(ctx.is_in_html_tag(4), "Position 4 (>) should be in tag");

    // Outside tag (in content)
    assert!(!ctx.is_in_html_tag(5), "Position 5 (c) should not be in tag");
    assert!(!ctx.is_in_html_tag(10), "Position 10 (t) should not be in tag");

    // Inside closing tag
    assert!(ctx.is_in_html_tag(12), "Position 12 (<) should be in tag");
    assert!(ctx.is_in_html_tag(17), "Position 17 (>) should be in tag");
}

#[test]
fn test_is_in_html_tag_self_closing() {
    let content = "Text <br/> more text";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);

    // Before tag
    assert!(!ctx.is_in_html_tag(0), "Position 0 should not be in tag");
    assert!(!ctx.is_in_html_tag(4), "Position 4 (space) should not be in tag");

    // Inside self-closing tag
    assert!(ctx.is_in_html_tag(5), "Position 5 (<) should be in tag");
    assert!(ctx.is_in_html_tag(8), "Position 8 (/) should be in tag");
    assert!(ctx.is_in_html_tag(9), "Position 9 (>) should be in tag");

    // After tag
    assert!(!ctx.is_in_html_tag(10), "Position 10 (space) should not be in tag");
}

#[test]
fn test_is_in_html_tag_with_attributes() {
    let content = r#"<a href="url" class="link">text</a>"#;
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);

    // All positions inside opening tag with attributes
    assert!(ctx.is_in_html_tag(0), "Start of tag");
    assert!(ctx.is_in_html_tag(10), "Inside href attribute");
    assert!(ctx.is_in_html_tag(20), "Inside class attribute");
    assert!(ctx.is_in_html_tag(26), "End of opening tag");

    // Content between tags
    assert!(!ctx.is_in_html_tag(27), "Start of content");
    assert!(!ctx.is_in_html_tag(30), "End of content");

    // Closing tag
    assert!(ctx.is_in_html_tag(31), "Start of closing tag");
}

#[test]
fn test_is_in_html_tag_multiline() {
    let content = "<div\n  class=\"test\"\n>\ncontent\n</div>";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);

    // Opening tag spans multiple lines
    assert!(ctx.is_in_html_tag(0), "Start of multiline tag");
    assert!(ctx.is_in_html_tag(5), "After first newline in tag");
    assert!(ctx.is_in_html_tag(15), "Inside attribute");

    // After closing > of opening tag
    let closing_bracket_pos = content.find(">\n").unwrap();
    assert!(!ctx.is_in_html_tag(closing_bracket_pos + 2), "Content after tag");
}

#[test]
fn test_is_in_html_tag_with_url_attributes() {
    // Tags with URLs in attributes contain '/' which must not be treated as self-closing
    let content = r#"<input name="fields[url]" value="https://www.example.com">"#;
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let tags = ctx.html_tags();

    assert_eq!(tags.len(), 1, "Should detect one HTML tag");
    assert_eq!(tags[0].tag_name, "input");
    assert!(!tags[0].is_self_closing);
    assert!(ctx.is_in_html_tag(35), "URL position should be inside HTML tag");
}

#[test]
fn test_is_in_html_tag_self_closing_with_slash() {
    let content = "<br />";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let tags = ctx.html_tags();

    assert_eq!(tags.len(), 1);
    assert_eq!(tags[0].tag_name, "br");
    assert!(tags[0].is_self_closing);
}

#[test]
fn test_html_tags_respect_backslash_escaped_openers() {
    // CommonMark §6.1: an odd number of backslashes escapes the `<`, while an
    // even number escapes in pairs and leaves it active as markup.
    for content in [r"\<x-keyboard>", r"\\\<x-keyboard>"] {
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        assert!(ctx.html_tags().is_empty(), "escaped opener in {content:?}");
    }

    for content in [r"<x-keyboard>", r"\\<x-keyboard>", r"\\\\<x-keyboard>"] {
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let tags = ctx.html_tags();
        assert_eq!(tags.len(), 1, "active opener in {content:?}");
        assert_eq!(tags[0].tag_name, "x-keyboard");
    }
}

#[test]
fn test_is_in_html_tag_nested_angle_brackets() {
    // Hugo shortcodes: <a href="{{< ref ... >}}"> contain nested '<'
    let content = r#"<a href="{{< ref "../common-parameters" >}}">"#;
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let tags = ctx.html_tags();

    // The regex handles nested '<' by matching the shortest valid tag
    assert!(!tags.is_empty(), "Should detect at least one tag fragment");
}

#[test]
fn test_html_tag_window_ends_inside_multibyte_char() {
    // Issue #757: an unterminated HTML-like tag (`<a...` with no closing `>`) whose
    // 4096-byte search window ends inside a multi-byte UTF-8 character must not panic.
    // `<a` (2 bytes) + 4093 * 'a' (4093 bytes) puts byte 4096 inside the following
    // '的' (bytes 4095..4098), which previously panicked when slicing the window.
    let content = format!("<a{}的", "a".repeat(4093));
    let ctx = LintContext::new(&content, MarkdownFlavor::Standard, None);
    let _ = ctx.html_tags(); // must not panic

    // A closing '>' beyond the window boundary, still landing inside a multi-byte char.
    let content2 = format!("<a {}的>", "b".repeat(5000));
    let ctx2 = LintContext::new(&content2, MarkdownFlavor::Standard, None);
    let _ = ctx2.html_tags(); // must not panic
}

#[test]
fn test_is_in_html_tag_no_tags() {
    let content = "Plain text without any HTML";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);

    // No position should be in an HTML tag
    for i in 0..content.len() {
        assert!(!ctx.is_in_html_tag(i), "Position {i} should not be in tag");
    }
}

// =========================================================================
// Tests for is_in_jinja_range method
// =========================================================================

#[test]
fn test_is_in_jinja_range_expression() {
    let content = "Hello {{ name }}!";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);

    // Before Jinja
    assert!(!ctx.is_in_jinja_range(0), "H should not be in Jinja");
    assert!(!ctx.is_in_jinja_range(5), "Space before Jinja should not be in Jinja");

    // Inside Jinja expression (positions 6-15 for "{{ name }}")
    assert!(ctx.is_in_jinja_range(6), "First brace should be in Jinja");
    assert!(ctx.is_in_jinja_range(7), "Second brace should be in Jinja");
    assert!(ctx.is_in_jinja_range(10), "name should be in Jinja");
    assert!(ctx.is_in_jinja_range(14), "Closing brace should be in Jinja");
    assert!(ctx.is_in_jinja_range(15), "Second closing brace should be in Jinja");

    // After Jinja
    assert!(!ctx.is_in_jinja_range(16), "! should not be in Jinja");
}

#[test]
fn test_is_in_jinja_range_statement() {
    let content = "{% if condition %}content{% endif %}";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);

    // Inside opening statement
    assert!(ctx.is_in_jinja_range(0), "Start of Jinja statement");
    assert!(ctx.is_in_jinja_range(5), "condition should be in Jinja");
    assert!(ctx.is_in_jinja_range(17), "End of opening statement");

    // Content between
    assert!(!ctx.is_in_jinja_range(18), "content should not be in Jinja");

    // Inside closing statement
    assert!(ctx.is_in_jinja_range(25), "Start of endif");
    assert!(ctx.is_in_jinja_range(32), "endif should be in Jinja");
}

#[test]
fn test_is_in_jinja_range_multiple() {
    let content = "{{ a }} and {{ b }}";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);

    // First Jinja expression
    assert!(ctx.is_in_jinja_range(0));
    assert!(ctx.is_in_jinja_range(3));
    assert!(ctx.is_in_jinja_range(6));

    // Between expressions
    assert!(!ctx.is_in_jinja_range(8));
    assert!(!ctx.is_in_jinja_range(11));

    // Second Jinja expression
    assert!(ctx.is_in_jinja_range(12));
    assert!(ctx.is_in_jinja_range(15));
    assert!(ctx.is_in_jinja_range(18));
}

#[test]
fn test_is_in_jinja_range_no_jinja() {
    let content = "Plain text with single braces but not Jinja";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);

    // No position should be in Jinja
    for i in 0..content.len() {
        assert!(!ctx.is_in_jinja_range(i), "Position {i} should not be in Jinja");
    }
}

// =========================================================================
// Tests for is_in_link_title method
// =========================================================================

#[test]
fn test_is_in_link_title_with_title() {
    let content = r#"[ref]: https://example.com "Title text"

Some content."#;
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);

    // Verify we have a reference def with title
    assert_eq!(ctx.reference_definitions().len(), 1);
    let def = &ctx.reference_definitions()[0];
    assert!(def.title_byte_start.is_some());
    assert!(def.title_byte_end.is_some());

    let title_start = def.title_byte_start.unwrap();
    let title_end = def.title_byte_end.unwrap();

    // Before title (in URL)
    assert!(!ctx.is_in_link_title(10), "URL should not be in title");

    // Inside title
    assert!(ctx.is_in_link_title(title_start), "Title start should be in title");
    assert!(
        ctx.is_in_link_title(title_start + 5),
        "Middle of title should be in title"
    );
    assert!(ctx.is_in_link_title(title_end - 1), "End of title should be in title");

    // After title
    assert!(
        !ctx.is_in_link_title(title_end),
        "After title end should not be in title"
    );
}

#[test]
fn test_is_in_link_title_without_title() {
    let content = "[ref]: https://example.com\n\nSome content.";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);

    // Reference def without title
    assert_eq!(ctx.reference_definitions().len(), 1);
    let def = &ctx.reference_definitions()[0];
    assert!(def.title_byte_start.is_none());
    assert!(def.title_byte_end.is_none());

    // No position should be in a title
    for i in 0..content.len() {
        assert!(!ctx.is_in_link_title(i), "Position {i} should not be in title");
    }
}

#[test]
fn test_is_in_link_title_multiple_refs() {
    let content = r#"[ref1]: /url1 "Title One"
[ref2]: /url2
[ref3]: /url3 "Title Three"
"#;
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);

    // Should have 3 reference defs
    assert_eq!(ctx.reference_definitions().len(), 3);

    // ref1 has title
    let ref1 = ctx.reference_definitions().iter().find(|r| r.id == "ref1").unwrap();
    assert!(ref1.title_byte_start.is_some());

    // ref2 has no title
    let ref2 = ctx.reference_definitions().iter().find(|r| r.id == "ref2").unwrap();
    assert!(ref2.title_byte_start.is_none());

    // ref3 has title
    let ref3 = ctx.reference_definitions().iter().find(|r| r.id == "ref3").unwrap();
    assert!(ref3.title_byte_start.is_some());

    // Check positions in ref1's title
    if let (Some(start), Some(end)) = (ref1.title_byte_start, ref1.title_byte_end) {
        assert!(ctx.is_in_link_title(start + 1));
        assert!(!ctx.is_in_link_title(end + 5));
    }

    // Check positions in ref3's title
    if let (Some(start), Some(_end)) = (ref3.title_byte_start, ref3.title_byte_end) {
        assert!(ctx.is_in_link_title(start + 1));
    }
}

#[test]
fn test_is_in_link_title_single_quotes() {
    let content = "[ref]: /url 'Single quoted title'\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);

    assert_eq!(ctx.reference_definitions().len(), 1);
    let def = &ctx.reference_definitions()[0];

    if let (Some(start), Some(end)) = (def.title_byte_start, def.title_byte_end) {
        assert!(ctx.is_in_link_title(start));
        assert!(ctx.is_in_link_title(start + 5));
        assert!(!ctx.is_in_link_title(end));
    }
}

#[test]
fn test_is_in_link_title_parentheses() {
    // Note: The reference def parser may not support parenthesized titles
    // This test verifies the is_in_link_title method works when titles exist
    let content = "[ref]: /url (Parenthesized title)\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);

    // Parser behavior: may or may not parse parenthesized titles
    // We test that is_in_link_title correctly reflects whatever was parsed
    if ctx.reference_definitions().is_empty() {
        // Parser didn't recognize this as a reference def
        for i in 0..content.len() {
            assert!(!ctx.is_in_link_title(i));
        }
    } else {
        let def = &ctx.reference_definitions()[0];
        if let (Some(start), Some(end)) = (def.title_byte_start, def.title_byte_end) {
            assert!(ctx.is_in_link_title(start));
            assert!(ctx.is_in_link_title(start + 5));
            assert!(!ctx.is_in_link_title(end));
        } else {
            // Title wasn't parsed, so no position should be in title
            for i in 0..content.len() {
                assert!(!ctx.is_in_link_title(i));
            }
        }
    }
}

#[test]
fn test_is_in_link_title_no_refs() {
    let content = "Just plain text without any reference definitions.";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);

    assert!(ctx.reference_definitions().is_empty());

    for i in 0..content.len() {
        assert!(!ctx.is_in_link_title(i));
    }
}

// =========================================================================
// Math span tests (Issue #289)
// =========================================================================

#[test]
fn test_math_spans_inline() {
    let content = "Text with inline math $[f](x)$ in it.";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);

    let math_spans = ctx.math_spans();
    assert_eq!(math_spans.len(), 1, "Should detect one inline math span");

    let span = &math_spans[0];
    assert!(!span.is_display, "Should be inline math, not display");
    assert_eq!(span.content, "[f](x)", "Content should be extracted correctly");
}

#[test]
fn test_math_spans_display_single_line() {
    let content = "$$X(\\zeta) = \\mathcal Z [x](\\zeta)$$";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);

    let math_spans = ctx.math_spans();
    assert_eq!(math_spans.len(), 1, "Should detect one display math span");

    let span = &math_spans[0];
    assert!(span.is_display, "Should be display math");
    assert!(
        span.content.contains("[x](\\zeta)"),
        "Content should contain the link-like pattern"
    );
}

#[test]
fn test_math_spans_display_multiline() {
    let content = "Before\n\n$$\n[x](\\zeta) = \\sum_k x(k)\n$$\n\nAfter";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);

    let math_spans = ctx.math_spans();
    assert_eq!(math_spans.len(), 1, "Should detect one display math span");

    let span = &math_spans[0];
    assert!(span.is_display, "Should be display math");
}

#[test]
fn test_is_in_math_span() {
    let content = "Text $[f](x)$ more text";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);

    // Position inside the math span
    let math_start = content.find('$').unwrap();
    let math_end = content.rfind('$').unwrap() + 1;

    assert!(
        ctx.is_in_math_span(math_start + 1),
        "Position inside math span should return true"
    );
    assert!(
        ctx.is_in_math_span(math_start + 3),
        "Position inside math span should return true"
    );

    // Position outside the math span
    assert!(!ctx.is_in_math_span(0), "Position before math span should return false");
    assert!(
        !ctx.is_in_math_span(math_end + 1),
        "Position after math span should return false"
    );
}

#[test]
fn test_math_spans_mixed_with_code() {
    let content = "Math $[f](x)$ and code `[g](y)` mixed";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);

    let math_spans = ctx.math_spans();
    let code_spans = ctx.code_spans();

    assert_eq!(math_spans.len(), 1, "Should have one math span");
    assert_eq!(code_spans.len(), 1, "Should have one code span");

    // Verify math span content
    assert_eq!(math_spans[0].content, "[f](x)");
    // Verify code span content
    assert_eq!(code_spans[0].content, "[g](y)");
}

#[test]
fn test_math_spans_no_math() {
    let content = "Regular text without any math at all.";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);

    let math_spans = ctx.math_spans();
    assert!(math_spans.is_empty(), "Should have no math spans");
}

#[test]
fn test_math_spans_multiple() {
    let content = "First $a$ and second $b$ and display $$c$$";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);

    let math_spans = ctx.math_spans();
    assert_eq!(math_spans.len(), 3, "Should detect three math spans");

    // Two inline, one display
    let inline_count = math_spans.iter().filter(|s| !s.is_display).count();
    let display_count = math_spans.iter().filter(|s| s.is_display).count();

    assert_eq!(inline_count, 2, "Should have two inline math spans");
    assert_eq!(display_count, 1, "Should have one display math span");
}

#[test]
fn test_is_in_math_span_boundary_positions() {
    // Test exact boundary positions: $[f](x)$
    // Byte positions:                0123456789
    let content = "$[f](x)$";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);

    let math_spans = ctx.math_spans();
    assert_eq!(math_spans.len(), 1, "Should have one math span");

    let span = &math_spans[0];

    // Position at opening $ should be in span (byte 0)
    assert!(
        ctx.is_in_math_span(span.byte_offset),
        "Start position should be in span"
    );

    // Position just inside should be in span
    assert!(
        ctx.is_in_math_span(span.byte_offset + 1),
        "Position after start should be in span"
    );

    // Position at closing $ should be in span (exclusive end means we check byte_end - 1)
    assert!(
        ctx.is_in_math_span(span.byte_end - 1),
        "Position at end-1 should be in span"
    );

    // Position at byte_end should NOT be in span (exclusive end)
    assert!(
        !ctx.is_in_math_span(span.byte_end),
        "Position at byte_end should NOT be in span (exclusive)"
    );
}

#[test]
fn test_math_spans_at_document_start() {
    let content = "$x$ text";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);

    let math_spans = ctx.math_spans();
    assert_eq!(math_spans.len(), 1);
    assert_eq!(math_spans[0].byte_offset, 0, "Math should start at byte 0");
}

#[test]
fn test_math_spans_at_document_end() {
    let content = "text $x$";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);

    let math_spans = ctx.math_spans();
    assert_eq!(math_spans.len(), 1);
    assert_eq!(math_spans[0].byte_end, content.len(), "Math should end at document end");
}

#[test]
fn test_math_spans_consecutive() {
    let content = "$a$$b$";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);

    let math_spans = ctx.math_spans();
    // pulldown-cmark should parse these as separate spans
    assert!(!math_spans.is_empty(), "Should detect at least one math span");

    // All positions should be in some math span
    for i in 0..content.len() {
        assert!(ctx.is_in_math_span(i), "Position {i} should be in a math span");
    }
}

#[test]
fn test_math_spans_currency_not_math() {
    // Unbalanced $ should not create math spans
    let content = "Price is $100";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);

    let math_spans = ctx.math_spans();
    // pulldown-cmark requires balanced delimiters for math
    // $100 alone is not math
    assert!(
        math_spans.is_empty() || !math_spans.iter().any(|s| s.content.contains("100")),
        "Unbalanced $ should not create math span containing 100"
    );
}

// =========================================================================
// Tests for O(1) reference definition lookups via HashMap
// =========================================================================

#[test]
fn test_reference_lookup_o1_basic() {
    let content = r#"[ref1]: /url1
[REF2]: /url2 "Title"
[Ref3]: /url3

Use [link][ref1] and [link][REF2]."#;
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);

    // Verify we have 3 reference defs
    assert_eq!(ctx.reference_definitions().len(), 3);

    // Test get_reference_url with various cases
    assert_eq!(ctx.get_reference_url("ref1"), Some("/url1"));
    assert_eq!(ctx.get_reference_url("REF1"), Some("/url1")); // case insensitive
    assert_eq!(ctx.get_reference_url("Ref1"), Some("/url1")); // case insensitive
    assert_eq!(ctx.get_reference_url("ref2"), Some("/url2"));
    assert_eq!(ctx.get_reference_url("REF2"), Some("/url2"));
    assert_eq!(ctx.get_reference_url("ref3"), Some("/url3"));
    assert_eq!(ctx.get_reference_url("nonexistent"), None);
}

#[test]
fn test_reference_lookup_o1_empty_content() {
    let content = "No references here.";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);

    assert!(ctx.reference_definitions().is_empty());
    assert_eq!(ctx.get_reference_url("anything"), None);
}

#[test]
fn test_reference_lookup_o1_special_characters_in_id() {
    let content = r#"[ref-with-dash]: /url1
[ref_with_underscore]: /url2
[ref.with.dots]: /url3
"#;
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);

    assert_eq!(ctx.get_reference_url("ref-with-dash"), Some("/url1"));
    assert_eq!(ctx.get_reference_url("ref_with_underscore"), Some("/url2"));
    assert_eq!(ctx.get_reference_url("ref.with.dots"), Some("/url3"));
}

#[test]
fn test_reference_lookup_o1_unicode_id() {
    let content = r#"[日本語]: /japanese
[émoji]: /emoji
"#;
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);

    assert_eq!(ctx.get_reference_url("日本語"), Some("/japanese"));
    assert_eq!(ctx.get_reference_url("émoji"), Some("/emoji"));
    assert_eq!(ctx.get_reference_url("ÉMOJI"), Some("/emoji")); // uppercase
}

#[test]
fn test_is_in_link_title_multiple_ranges_binary_search() {
    // Three reference defs with titles — verifies binary search works across all three
    let content = "[a]: /url1 \"Title A\"\n[b]: /url2 \"Title B\"\n[c]: /url3 \"Title C\"\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    assert_eq!(ctx.reference_definitions().len(), 3, "Should have 3 reference defs");

    // Position inside first title should return true
    if let (Some(start), Some(end)) = (
        ctx.reference_definitions()[0].title_byte_start,
        ctx.reference_definitions()[0].title_byte_end,
    ) {
        assert!(ctx.is_in_link_title(start + 1), "Inside first title should return true");
        // Position at exclusive end should return false
        assert!(!ctx.is_in_link_title(end), "At exclusive end should return false");
    }

    // Position between titles (in URL area of def B, before its title) should return false
    if let (Some(end_a), Some(start_b)) = (
        ctx.reference_definitions()[0].title_byte_end,
        ctx.reference_definitions()[1].title_byte_start,
    ) && end_a + 1 < start_b
    {
        assert!(!ctx.is_in_link_title(end_a + 1), "Between titles should return false");
    }

    // Position inside third title should return true
    if let Some(start) = ctx.reference_definitions()[2].title_byte_start {
        assert!(ctx.is_in_link_title(start + 1), "Inside third title should return true");
    }
}

#[test]
fn test_is_in_math_span_between_two_spans() {
    // Position in text between two math spans should return false
    let content = "$a$ text $b$";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let math_spans = ctx.math_spans();
    if math_spans.len() >= 2 {
        let between = math_spans[0].byte_end + 1;
        assert!(
            !ctx.is_in_math_span(between),
            "Position between math spans should return false"
        );
    }
}

// =========================================================================
// Tests for code span and HTML tag detection at boundaries
// =========================================================================

#[test]
fn test_code_span_at_line_start() {
    let content = "Line one\n`code` end\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let spans = ctx.code_spans();
    let line2_spans: Vec<_> = spans.iter().filter(|s| s.line == 2).collect();
    assert!(!line2_spans.is_empty(), "Should detect code span on line 2");
    assert_eq!(line2_spans[0].start_col, 0, "Code span should start at column 0");
}

#[test]
fn test_html_tag_at_byte_zero() {
    let content = "<br/> text";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let tags = ctx.html_tags();
    assert!(!tags.is_empty(), "Should detect HTML tag at byte 0");
    assert_eq!(tags[0].line, 1, "Tag at byte 0 should be on line 1");
}

// =========================================================================
// HTML block detection: CommonMark Type-1 blank-line handling
// =========================================================================
//
// Per CommonMark §4.6, Type-1 HTML blocks open with <pre, <script, <style,
// or <textarea and run through the first end tag of any of these elements.
// Blank lines end Type 6 and 7 blocks, such as <div> and <p>.

#[test]
fn test_html_block_pre_with_blank_line_marks_all_inner_lines() {
    // Reproduces issue #578: a <pre> containing a blank line.
    let content = "# Heading\n\n<pre>\n\nhello  world\n</pre>\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);

    assert!(ctx.is_in_html_block(3), "line 3 (`<pre>`) should be in html block");
    assert!(
        ctx.is_in_html_block(4),
        "line 4 (blank inside pre) should be in html block"
    );
    assert!(
        ctx.is_in_html_block(5),
        "line 5 (`hello  world`) should be in html block"
    );
    assert!(ctx.is_in_html_block(6), "line 6 (`</pre>`) should be in html block");
}

#[test]
fn test_html_block_textarea_with_blank_line_marks_all_inner_lines() {
    let content = "<textarea>\n\ninner  content\n</textarea>\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);

    assert!(ctx.is_in_html_block(1), "line 1 (`<textarea>`) should be in html block");
    assert!(ctx.is_in_html_block(2), "line 2 (blank) should be in html block");
    assert!(
        ctx.is_in_html_block(3),
        "line 3 (inner content) should be in html block"
    );
    assert!(
        ctx.is_in_html_block(4),
        "line 4 (`</textarea>`) should be in html block"
    );
}

#[test]
fn test_html_block_long_pre_exceeds_arbitrary_line_cap() {
    // A <pre> with 120 inner lines (no blanks) must mark every inner line,
    // regardless of any internal line cap.
    let mut content = String::from("<pre>\n");
    for i in 0..120 {
        content.push_str(&format!("inner line {i}\n"));
    }
    content.push_str("</pre>\n");

    let ctx = LintContext::new(&content, MarkdownFlavor::Standard, None);

    // 1-indexed: line 1 = <pre>, lines 2..=121 = inner, line 122 = </pre>.
    for line_num in 1..=122 {
        assert!(
            ctx.is_in_html_block(line_num),
            "line {line_num} of a 122-line <pre> block should be marked in_html_block",
        );
    }
}

#[test]
fn test_html_block_div_still_terminates_on_blank_line() {
    // Type-6 guardrail: <div> is not Type-1 and must terminate at blank line.
    let content = "<div>\ninner\n\nafter blank\n</div>\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);

    assert!(ctx.is_in_html_block(1), "line 1 (`<div>`) should be in html block");
    assert!(ctx.is_in_html_block(2), "line 2 (inner) should be in html block");
    assert!(
        !ctx.is_in_html_block(4),
        "line 4 (`after blank`) must NOT be in html block"
    );
}

#[test]
fn test_html_block_gt_line_is_html_text_outside_a_blockquote() {
    // A tag broken across lines leaves a line that starts with `>`. Outside a
    // blockquote that is HTML text: it neither ends the block nor opens a quote.
    let content = "<table>\n  <td>\n    <a\n      >a</a\n    >\n    text after\n  </td>\n</table>\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);

    for line in 1..=8 {
        let info = ctx.line_info(line).unwrap();
        assert!(info.in_html_block, "line {line} should be in the html block");
        assert!(info.blockquote.is_none(), "line {line} must not be a blockquote");
        assert!(!info.is_blank, "line {line} must not be blank");
    }
}

#[test]
fn test_html_block_gt_line_below_the_opener_column_is_still_a_blockquote() {
    // The `>` line is indented less than the item's HTML, so it leaves the list
    // item and the HTML block with it, and opens a blockquote.
    let content = "- item\n\n  <div>\n  inner\n> quote\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);

    assert!(ctx.is_in_html_block(4), "line 4 should be in the html block");
    assert!(ctx.line_info(5).unwrap().blockquote.is_some(), "line 5 is a blockquote");
}

#[test]
fn test_html_block_closed_on_its_opening_line_runs_to_a_blank_line() {
    // A Type-6 block ends only at a blank line, wherever its tag closes.
    let content = "<div>a</div>\ntext\n\nAfter\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    assert!(ctx.is_in_html_block(1));
    assert!(ctx.is_in_html_block(2), "the line under the opener is HTML text");
    assert!(!ctx.is_in_html_block(4), "the blank line ends the block");

    // A Type-1 block ends at the line holding its end tag.
    let ctx = LintContext::new("<pre>a</pre>\ntext\n", MarkdownFlavor::Standard, None);
    assert!(ctx.is_in_html_block(1));
    assert!(!ctx.is_in_html_block(2));
}

#[test]
fn test_html_block_pre_ends_at_the_line_holding_its_end_tag() {
    // A Type-1 block also ends at its end tag when that is on a later line: the
    // line under it is Markdown, not HTML text running on to a blank line.
    let ctx = LintContext::new("<pre>\na\n</pre>\n# Heading\n", MarkdownFlavor::Standard, None);
    assert!(
        ctx.is_in_html_block(3),
        "line 3 (`</pre>`) is the last line of the block"
    );
    assert!(!ctx.is_in_html_block(4), "line 4 is a heading below the block");

    // A <pre> right under the end tag opens its own block, which runs past its
    // blank line to its own end tag.
    let content = "<pre>\na\n</pre>\n<pre>\nb\n\n[c][d]\n</pre>\n\nAfter\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    for line in 1..=8 {
        assert!(ctx.is_in_html_block(line), "line {line} should be in an html block");
    }
    assert!(!ctx.is_in_html_block(10), "line 10 (`After`) is Markdown");
}

#[test]
fn test_html_block_type_1_ends_at_uppercase_end_tag() {
    // CommonMark's Type-1 end condition is case-insensitive, so an uppercase
    // tag name must still close its block.
    let content = "<PRE>\ninner\n</PRE>\ntext\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    for line in 1..=3 {
        assert!(ctx.is_in_html_block(line), "line {line} should be in the html block");
    }
    assert!(!ctx.is_in_html_block(4), "uppercase </PRE> must end the Type-1 block");

    let ctx = LintContext::new("<PRE>a</PRE>\ntext\n", MarkdownFlavor::Standard, None);
    assert!(ctx.is_in_html_block(1));
    assert!(
        !ctx.is_in_html_block(2),
        "uppercase </PRE> on the opening line must end the block"
    );

    for tag in ["SCRIPT", "STYLE", "TEXTAREA"] {
        let content = format!("<{tag}>\ninner\n</{tag}>\ntext\n");
        let ctx = LintContext::new(&content, MarkdownFlavor::Standard, None);
        assert!(!ctx.is_in_html_block(4), "uppercase </{tag}> must end the Type-1 block");
    }
}

#[test]
fn a_slash_touching_the_tag_name_does_not_open_a_type_1_block() {
    for opener in ["pre", "SCRIPT", "style", "Textarea"] {
        let source = format!("<{opener}/>\n\n# Markdown\n");
        let ctx = LintContext::new(&source, MarkdownFlavor::Standard, None);
        assert!(ctx.heading_on_line(3).is_some(), "{source}");
        let source = format!("<{opener} />\n\n# Raw text\n");
        let ctx = LintContext::new(&source, MarkdownFlavor::Standard, None);
        assert!(ctx.is_in_html_block(3), "{source}");
    }
}

#[test]
fn a_type_1_block_in_a_list_stops_at_the_end_of_the_item() {
    for tag in ["pre", "SCRIPT", "style", "Textarea"] {
        for prefix in ["- A\n\n    ", "- A\n  ", "10. A\n\n    "] {
            let content = format!("{prefix}<{tag}>\n\n    # Inside\n\n# Outside\n");
            let ctx = LintContext::new(&content, MarkdownFlavor::Standard, None);
            let last = content.lines().count();
            assert!(ctx.line_holds_html_block(last - 3), "{content}");
            assert!(ctx.is_in_html_block(last - 2), "{content}");
            assert!(!ctx.line_holds_html_block(last - 1), "{content}");
            assert!(!ctx.is_in_html_block(last), "{content}");
            assert!(ctx.heading_on_line(last).is_some(), "{content}");
        }
        let content = format!("  <{tag}>\n\n# Still HTML\n");
        let ctx = LintContext::new(&content, MarkdownFlavor::Standard, None);
        assert!(ctx.is_in_html_block(3), "{content}");
        assert!(ctx.heading_on_line(3).is_none(), "{content}");
    }
}

#[test]
fn any_type_1_end_tag_resumes_markdown_on_the_following_line() {
    for opener in ["pre", "SCRIPT", "style", "Textarea"] {
        for end in ["pRE", "sCrIpT", "StyLe", "textAREA"] {
            for body in ["", "\ninner\n\n"] {
                let content = format!("<{opener}>{body}abc</{end}>tail\n# Heading\n");
                let ctx = LintContext::new(&content, MarkdownFlavor::Standard, None);
                let heading = content.lines().count();
                assert!(ctx.is_in_html_block(heading - 1), "{content}");
                assert!(!ctx.is_in_html_block(heading), "{content}");
                assert!(ctx.heading_on_line(heading).is_some(), "{content}");
            }
        }
        for other in ["</div>", "</presto>", "</pre >", "</style", "</ſtyle>"] {
            let content = format!("<{opener}>{other}\n\n# Still HTML\n</PRE>\n# Markdown\n");
            let ctx = LintContext::new(&content, MarkdownFlavor::Standard, None);
            assert!(ctx.is_in_html_block(3), "{content}");
            assert!(ctx.heading_on_line(3).is_none(), "{content}");
            assert!(ctx.heading_on_line(5).is_some(), "{content}");
        }
    }
}

#[test]
fn test_html_block_opened_by_a_closing_tag_runs_to_a_blank_line() {
    // A closing tag starts a block like an opening one, which ends at a blank line.
    let content = "Intro\n</div>\n# text\n\nAfter\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    assert!(!ctx.is_in_html_block(1));
    assert!(ctx.is_in_html_block(2));
    assert!(ctx.is_in_html_block(3), "the line under the closing tag is HTML text");
    assert!(!ctx.is_in_html_block(5), "the blank line ends the block");

    // The closing tag of a Type-1 element opens no block running to its end tag.
    let ctx = LintContext::new("</pre>\ntext\n\nAfter\n", MarkdownFlavor::Standard, None);
    assert!(ctx.is_in_html_block(2));
    assert!(!ctx.is_in_html_block(4), "the blank line ends the block");
}

#[test]
fn test_html_block_complete_tag_alone_on_a_line_opens_a_block() {
    // CommonMark start condition 7: a tag alone on its line opens an HTML block
    // running to the next blank line, whatever element it names.
    let content = "Intro\n\n<math display=\"block\">\n  <mi>x</mi>\n</math>\n\nAfter\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    for line in 3..=5 {
        assert!(ctx.is_in_html_block(line), "line {line} should be in the html block");
    }
    assert!(!ctx.is_in_html_block(7), "the blank line ends the block");

    // Such a tag cannot interrupt a paragraph.
    let ctx = LintContext::new("Intro\n<span>\ntext\n", MarkdownFlavor::Standard, None);
    assert!(!ctx.is_in_html_block(2));

    // Front matter is not Markdown, so a tag in it opens no block.
    let ctx = LintContext::new("---\nx: 1\n\n<span>\n---\ntext\n", MarkdownFlavor::Standard, None);
    assert!(!ctx.is_in_html_block(4));
    assert!(!ctx.is_in_html_block(6));

    // A block opened after a list marker leaves the item's line to the list,
    // and the lines below it are raw HTML.
    let ctx = LintContext::new("- <span>\n  text\n", MarkdownFlavor::Standard, None);
    assert!(!ctx.is_in_html_block(1));
    assert!(ctx.line_info(1).unwrap().list_item.is_some());
    assert!(ctx.is_in_html_block(2));
    for content in ["1. <div>\n   # gamma\n   </div>\n", "- <div>\n  - x\n  </div>\n"] {
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        assert!(!ctx.is_in_html_block(1), "{content:?}");
        assert!(ctx.line_info(1).unwrap().list_item.is_some(), "{content:?}");
        assert!(ctx.is_in_html_block(2) && ctx.is_in_html_block(3), "{content:?}");
        assert!(
            ctx.lines[1].heading.is_none() && ctx.lines[1].list_item.is_none(),
            "{content:?}"
        );
    }

    // MDX reads the same line as JSX.
    let ctx = LintContext::new("<Card>\ntext\n", MarkdownFlavor::MDX, None);
    assert!(!ctx.is_in_html_block(2));
}

#[test]
fn test_html_block_unclosed_pre_extends_to_eof() {
    // Per CommonMark, an unclosed Type-1 block extends to end of document.
    let content = "<pre>\nline a\n\nline b\nline c\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);

    for line_num in 1..=5 {
        assert!(
            ctx.is_in_html_block(line_num),
            "line {line_num} of an unclosed <pre> should extend to EOF",
        );
    }
}

#[test]
fn test_html_block_nested_pre_with_split_closing_tag_ends_with_outer_block() {
    // Prettier wraps a long closing tag as `</pre\n>`, which no single-line
    // search for `</pre>` can match. Inside an already-open <table> block that
    // must not matter: the <pre> is block content, not a second block, so the
    // whole thing ends at the blank line that ends the <table>.
    let content = "<table>\n<tr><td>\n<pre>\nx</pre\n>\n</td></tr>\n</table>\n\nafter\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);

    assert!(
        ctx.is_in_html_block(3),
        "line 3 (`<pre>`) is content of the <table> block"
    );
    assert!(ctx.is_in_html_block(7), "line 7 (`</table>`) is still in the block");
    assert!(
        !ctx.is_in_html_block(9),
        "line 9 (`after`) must be ordinary markdown: the <table> block ended at the blank line"
    );
}

#[test]
fn test_html_block_top_level_pre_with_split_closing_tag_still_extends_to_eof() {
    // Guardrail for the case above. A Type-1 block that is NOT nested has
    // nothing else to close it, so CommonMark really does run it to EOF when
    // the end tag is split across lines. Narrowing that would be a regression.
    let content = "<pre>\nx</pre\n>\n\nafter\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);

    for line_num in 1..=5 {
        assert!(
            ctx.is_in_html_block(line_num),
            "line {line_num} of a top-level <pre> with a split end tag should reach EOF",
        );
    }
}

#[test]
fn test_html_block_nested_pre_does_not_outlive_a_type_6_parent() {
    // The same shape without a split tag: a <div> ends at its blank line even
    // though the <pre> it contains was never closed at all.
    let content = "<div>\n<pre>\nx\n</div>\n\nafter\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);

    assert!(
        ctx.is_in_html_block(2),
        "line 2 (`<pre>`) is content of the <div> block"
    );
    assert!(
        !ctx.is_in_html_block(6),
        "line 6 (`after`) must be ordinary markdown: the <div> block ended at the blank line"
    );
}

// ---------------------------------------------------------------------------
// Pulldown-cmark gives the same empty CowStr for both "no title" and "explicit
// empty title" (`""`/`''`/`()`). The link parser now rescans the source span
// to recover the distinction so MD054's auto-fix can't silently drop the
// delimiters when converting `[t](url "")` to autolink.
// ---------------------------------------------------------------------------

#[test]
fn test_link_no_title_yields_none() {
    let ctx = LintContext::new("[t](https://x.com)\n", MarkdownFlavor::Standard, None);
    assert_eq!(ctx.links().len(), 1);
    assert!(ctx.links()[0].title.is_none(), "no title delimiter must be None");
}

#[test]
fn test_link_explicit_empty_double_quote_title_yields_some_empty() {
    let ctx = LintContext::new(r#"[t](https://x.com "")"#, MarkdownFlavor::Standard, None);
    assert_eq!(ctx.links().len(), 1);
    assert_eq!(
        ctx.links()[0].title.as_deref(),
        Some(""),
        "`\"\"` must be preserved as Some(\"\"), not collapsed to None"
    );
}

#[test]
fn test_link_explicit_empty_single_quote_title_yields_some_empty() {
    let ctx = LintContext::new("[t](https://x.com '')\n", MarkdownFlavor::Standard, None);
    assert_eq!(ctx.links().len(), 1);
    assert_eq!(ctx.links()[0].title.as_deref(), Some(""));
}

#[test]
fn test_link_explicit_empty_paren_title_yields_some_empty() {
    let ctx = LintContext::new("[t](https://x.com ())\n", MarkdownFlavor::Standard, None);
    assert_eq!(ctx.links().len(), 1);
    assert_eq!(ctx.links()[0].title.as_deref(), Some(""));
}

#[test]
fn test_image_explicit_empty_title_yields_some_empty() {
    let ctx = LintContext::new(r#"![alt](https://x.com/img.png "")"#, MarkdownFlavor::Standard, None);
    assert_eq!(ctx.images().len(), 1);
    assert_eq!(ctx.images()[0].title.as_deref(), Some(""));
}

#[test]
fn test_link_non_empty_title_is_unaffected() {
    let ctx = LintContext::new(r#"[t](https://x.com "real")"#, MarkdownFlavor::Standard, None);
    assert_eq!(ctx.links().len(), 1);
    assert_eq!(ctx.links()[0].title.as_deref(), Some("real"));
}

#[test]
fn test_link_title_with_trailing_whitespace_inside_parens() {
    // CommonMark allows whitespace between the closing title delimiter and
    // the link's closing `)`. The detector must skip that whitespace so it
    // still recognizes the explicit-empty-title pair.
    let ctx = LintContext::new(r#"[t](https://x.com ""    )"#, MarkdownFlavor::Standard, None);
    assert_eq!(ctx.links().len(), 1);
    assert_eq!(ctx.links()[0].title.as_deref(), Some(""));
}

#[test]
fn test_reference_link_empty_title_in_definition() {
    // Reference links carry their title in the *definition*, parsed by the
    // REF_DEF_PATTERN regex (which already distinguishes `Some("")` from
    // `None` via `cap.get(...)`); make sure that path keeps working.
    let content = "[t][r]\n\n[r]: https://x.com \"\"\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    assert_eq!(ctx.reference_definitions().len(), 1);
    assert_eq!(ctx.reference_definitions()[0].title.as_deref(), Some(""));
}

// ---------------------------------------------------------------------------
// Markdown inside an HTML block is not markdown: CommonMark renders it as
// literal text. Pulldown-cmark reports no links there, but the regex fallback
// used to re-add reference links (and reference images) while dropping inline
// ones, so the same construct was visible or invisible depending on which
// syntax the author picked.
// ---------------------------------------------------------------------------

#[test]
fn test_reference_link_in_an_html_block_is_not_parsed() {
    let content = "<details>\n<summary>[link][ref]</summary>\n</details>\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    assert!(
        ctx.links().is_empty(),
        "a reference link inside an HTML block renders literally, so it is not a link: {:?}",
        ctx.links()
    );
}

#[test]
fn test_inline_link_in_an_html_block_is_not_parsed() {
    // The matched control for the test above: same position, same rendering,
    // and this half was already correct.
    let content = "<details>\n<summary>[link](https://example.com)</summary>\n</details>\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    assert!(ctx.links().is_empty(), "unexpected links: {:?}", ctx.links());
}

#[test]
fn test_reference_image_in_an_html_block_is_not_parsed() {
    let content = "<details>\n<summary>![alt][img]</summary>\n</details>\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    assert!(
        ctx.images().is_empty(),
        "a reference image inside an HTML block renders literally: {:?}",
        ctx.images()
    );
}

#[test]
fn test_reference_link_in_a_markdown_attribute_block_is_still_parsed() {
    // The `markdown` attribute is what MkDocs, kramdown and Jekyll use to say
    // the body IS markdown. Those lines carry `in_html_block` as well, so
    // suppressing on that flag alone would take real links with it.
    let content = "<div class=\"note\" markdown=\"1\">\n[link][ref]\n</div>\n\n[ref]: https://example.com\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    assert_eq!(
        ctx.links().len(),
        1,
        "the body of a markdown=\"1\" block holds real markdown: {:?}",
        ctx.links()
    );
    assert_eq!(ctx.links()[0].line, 2);
    assert!(ctx.links()[0].is_reference);
}

#[test]
fn test_reference_image_in_a_markdown_attribute_block_is_still_parsed() {
    let content = "<div class=\"note\" markdown=\"1\">\n![alt][img]\n</div>\n\n[img]: https://example.com/i.png\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    assert_eq!(
        ctx.images().len(),
        1,
        "the body of a markdown=\"1\" block holds real markdown: {:?}",
        ctx.images()
    );
    assert_eq!(ctx.images()[0].line, 2);
}

#[test]
fn test_reference_link_after_an_html_block_is_still_parsed() {
    // The suppression is per line, not "everything below the first tag".
    let content = "<details>\n<summary>[dead][ref]</summary>\n</details>\n\n[live][ref]\n\n[ref]: /x\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    assert_eq!(ctx.links().len(), 1, "unexpected links: {:?}", ctx.links());
    assert_eq!(ctx.links()[0].text, "live");
}

#[test]
fn test_pandoc_flavor_detects_div_blocks() {
    let content = "::: {.callout-note}\nA note.\n:::\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Pandoc, None);
    assert!(
        ctx.is_in_div_block(content.find(":::").unwrap()),
        "Pandoc flavor should detect div block ranges"
    );
}

#[test]
fn test_pandoc_flavor_detects_citations() {
    let content = "See [@smith2020] for details.\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Pandoc, None);
    let pos = content.find("[@smith2020]").unwrap() + 1;
    assert!(ctx.is_in_citation(pos), "Pandoc flavor should detect citation ranges");
}

#[test]
fn test_pandoc_flavor_detects_inline_footnotes() {
    let content = "Text ^[note here] more.\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Pandoc, None);
    let pos = content.find("^[").unwrap() + 1;
    assert!(
        ctx.is_in_inline_footnote(pos),
        "Pandoc flavor should detect inline footnote ranges"
    );
}

#[test]
fn test_standard_flavor_skips_inline_footnotes() {
    let content = "Text ^[note here] more.\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let pos = content.find("^[").unwrap() + 1;
    assert!(
        !ctx.is_in_inline_footnote(pos),
        "Standard flavor should not detect inline footnote ranges"
    );
}

#[test]
fn test_pandoc_flavor_resolves_implicit_header_reference() {
    let content = "# My Section\n\nSee [My Section] for details.\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Pandoc, None);
    assert!(ctx.matches_implicit_header_reference("My Section"));
    assert!(!ctx.matches_implicit_header_reference("Nonexistent"));
}

#[test]
fn test_standard_flavor_does_not_resolve_implicit_header_reference() {
    let content = "# My Section\n\nSee [My Section] for details.\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    assert!(!ctx.matches_implicit_header_reference("My Section"));
}

#[test]
fn test_pandoc_flavor_detects_example_list_markers() {
    use crate::config::MarkdownFlavor;
    let content = "(@) First item.\n(@good) Second item.\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Pandoc, None);
    let pos = content.find("(@)").unwrap();
    assert!(ctx.is_in_example_list_marker(pos));
    let pos2 = content.find("(@good)").unwrap();
    assert!(ctx.is_in_example_list_marker(pos2));
}

#[test]
fn test_pandoc_flavor_detects_example_references() {
    use crate::config::MarkdownFlavor;
    let content = "(@good) First.\n\nAs shown in (@good), it works.\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Pandoc, None);
    let ref_pos = content.rfind("(@good)").unwrap();
    assert!(ctx.is_in_example_reference(ref_pos));
    // The line-start marker is NOT a reference (filtered out).
    let marker_pos = content.find("(@good)").unwrap();
    assert!(!ctx.is_in_example_reference(marker_pos));
}

#[test]
fn test_standard_flavor_skips_example_lists() {
    use crate::config::MarkdownFlavor;
    let content = "(@) First.\nAs shown in (@good), it works.\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let pos = content.find("(@)").unwrap();
    assert!(!ctx.is_in_example_list_marker(pos));
    let ref_pos = content.find("(@good)").unwrap();
    assert!(!ctx.is_in_example_reference(ref_pos));
}

#[test]
fn test_pandoc_flavor_detects_subscript() {
    use crate::config::MarkdownFlavor;
    let content = "H~2~O is water.\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Pandoc, None);
    let pos = content.find("~2~").unwrap() + 1;
    assert!(ctx.is_in_subscript_or_superscript(pos));
}

#[test]
fn test_pandoc_flavor_detects_superscript() {
    use crate::config::MarkdownFlavor;
    let content = "2^10^ is 1024.\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Pandoc, None);
    let pos = content.find("^10^").unwrap() + 1;
    assert!(ctx.is_in_subscript_or_superscript(pos));
}

#[test]
fn test_pandoc_flavor_does_not_match_strikethrough() {
    use crate::config::MarkdownFlavor;
    let content = "This is ~~struck~~.\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Pandoc, None);
    let pos = content.find("~~struck~~").unwrap() + 2;
    assert!(!ctx.is_in_subscript_or_superscript(pos));
}

#[test]
fn test_standard_flavor_skips_sub_super() {
    use crate::config::MarkdownFlavor;
    let content = "H~2~O and 2^10^.\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let pos = content.find("~2~").unwrap() + 1;
    assert!(!ctx.is_in_subscript_or_superscript(pos));
}

#[test]
fn test_pandoc_flavor_detects_inline_code_attribute() {
    use crate::config::MarkdownFlavor;
    let content = "Use `print()`{.python} for output.\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Pandoc, None);
    let pos = content.find("{.python}").unwrap() + 1;
    assert!(ctx.is_in_inline_code_attr(pos));
}

#[test]
fn test_pandoc_flavor_skips_bare_brace_block() {
    use crate::config::MarkdownFlavor;
    // A `{...}` not preceded by `` `code` `` is not an inline-code attribute.
    let content = "Use {.example} for the class.\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Pandoc, None);
    let pos = content.find("{.example}").unwrap() + 1;
    assert!(!ctx.is_in_inline_code_attr(pos));
}

#[test]
fn test_standard_flavor_skips_inline_code_attribute() {
    use crate::config::MarkdownFlavor;
    let content = "Use `print()`{.python} for output.\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let pos = content.find("{.python}").unwrap() + 1;
    assert!(!ctx.is_in_inline_code_attr(pos));
}

#[test]
fn test_pandoc_flavor_detects_bracketed_span() {
    use crate::config::MarkdownFlavor;
    let content = "This is [some text]{.smallcaps} here.\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Pandoc, None);
    let pos = content.find("[some text]").unwrap();
    assert!(ctx.is_in_bracketed_span(pos));
}

#[test]
fn test_pandoc_flavor_skips_link() {
    use crate::config::MarkdownFlavor;
    let content = "A [link](http://example.com) here.\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Pandoc, None);
    let pos = content.find("[link]").unwrap();
    assert!(!ctx.is_in_bracketed_span(pos));
}

#[test]
fn test_standard_flavor_skips_bracketed_span() {
    use crate::config::MarkdownFlavor;
    let content = "This is [some text]{.smallcaps} here.\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let pos = content.find("[some text]").unwrap();
    assert!(!ctx.is_in_bracketed_span(pos));
}

#[test]
fn test_pandoc_flavor_detects_line_block() {
    use crate::config::MarkdownFlavor;
    let content = "| The Lord of the Rings\n| by J.R.R. Tolkien\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Pandoc, None);
    let pos = content.find("Lord").unwrap();
    assert!(ctx.is_in_line_block(pos));
}

#[test]
fn test_pandoc_flavor_line_block_does_not_match_pipe_table() {
    use crate::config::MarkdownFlavor;
    let content = "| col1 | col2 |\n|------|------|\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Pandoc, None);
    let pos = content.find("col1").unwrap();
    assert!(!ctx.is_in_line_block(pos));
}

#[test]
fn test_standard_flavor_skips_line_block() {
    use crate::config::MarkdownFlavor;
    let content = "| The Lord of the Rings\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let pos = content.find("Lord").unwrap();
    assert!(!ctx.is_in_line_block(pos));
}

#[test]
fn test_pandoc_flavor_line_block_continuation_is_in_block() {
    // The continuation line (whitespace-indented, no leading pipe) belongs
    // to the active block, so a position inside it must report true.
    use crate::config::MarkdownFlavor;
    let content = "| First line\n  continuation here\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Pandoc, None);
    let pos = content.find("continuation").unwrap();
    assert!(ctx.is_in_line_block(pos));
}

#[test]
fn test_pandoc_flavor_detects_pipe_table_caption_below() {
    use crate::config::MarkdownFlavor;
    let content = "\
| col1 | col2 |
|------|------|
| a    | b    |

: My caption
";
    let ctx = LintContext::new(content, MarkdownFlavor::Pandoc, None);
    let pos = content.find("My caption").unwrap();
    assert!(ctx.is_in_pipe_table_caption(pos));
}

#[test]
fn test_pandoc_flavor_definition_term_is_not_pipe_table_caption() {
    use crate::config::MarkdownFlavor;
    let content = "Term\n: definition\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Pandoc, None);
    let pos = content.find("definition").unwrap();
    assert!(!ctx.is_in_pipe_table_caption(pos));
}

#[test]
fn test_standard_flavor_skips_pipe_table_caption() {
    use crate::config::MarkdownFlavor;
    let content = "\
| col1 |
|------|
| a    |

: Caption
";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let pos = content.find("Caption").unwrap();
    assert!(!ctx.is_in_pipe_table_caption(pos));
}

#[test]
fn test_pandoc_flavor_detects_pipe_table_caption_above() {
    use crate::config::MarkdownFlavor;
    let content = "\
: Caption first

| col1 | col2 |
|------|------|
| a    | b    |
";
    let ctx = LintContext::new(content, MarkdownFlavor::Pandoc, None);
    let pos = content.find("Caption first").unwrap();
    assert!(ctx.is_in_pipe_table_caption(pos));
}

#[test]
fn test_pandoc_flavor_detects_metadata_block_at_start() {
    use crate::config::MarkdownFlavor;
    let content = "---\ntitle: Doc\n---\n\nBody.\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Pandoc, None);
    let pos = content.find("title").unwrap();
    assert!(ctx.is_in_pandoc_metadata(pos));
    let body_pos = content.find("Body").unwrap();
    assert!(!ctx.is_in_pandoc_metadata(body_pos));
}

#[test]
fn test_pandoc_flavor_detects_mid_document_metadata() {
    use crate::config::MarkdownFlavor;
    let content = "Intro.\n\n---\nauthor: X\n---\n\nBody.\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Pandoc, None);
    let pos = content.find("author").unwrap();
    assert!(ctx.is_in_pandoc_metadata(pos));
}

#[test]
fn test_standard_flavor_skips_pandoc_metadata() {
    use crate::config::MarkdownFlavor;
    let content = "---\ntitle: Doc\n---\n\nBody.\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let pos = content.find("title").unwrap();
    assert!(!ctx.is_in_pandoc_metadata(pos));
}

#[test]
fn test_pandoc_flavor_detects_grid_table() {
    use crate::config::MarkdownFlavor;
    let content = "\
+---+---+
| a | b |
+---+---+
| 1 | 2 |
+---+---+
";
    let ctx = LintContext::new(content, MarkdownFlavor::Pandoc, None);
    let pos = content.find('a').unwrap();
    assert!(ctx.is_in_grid_table(pos));
}

#[test]
fn test_pandoc_flavor_grid_table_excludes_surrounding_text() {
    use crate::config::MarkdownFlavor;
    let content = "Before.\n\n+---+---+\n| a | b |\n+---+---+\n\nAfter.\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Pandoc, None);
    let before_pos = content.find("Before").unwrap();
    let after_pos = content.find("After").unwrap();
    assert!(!ctx.is_in_grid_table(before_pos));
    assert!(!ctx.is_in_grid_table(after_pos));
}

#[test]
fn test_standard_flavor_skips_grid_table() {
    use crate::config::MarkdownFlavor;
    let content = "+---+---+\n| a | b |\n+---+---+\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let pos = content.find('a').unwrap();
    assert!(!ctx.is_in_grid_table(pos));
}

#[test]
fn test_pandoc_flavor_detects_multi_line_table() {
    use crate::config::MarkdownFlavor;
    let content = "\
-------------------------------------------------------------
 Centered   Default           Right Left
  Header    Aligned         Aligned Aligned
----------- ------- --------------- -------------------------
   First    row                12.0 Example of a row that
                                    spans multiple lines.

  Second    row                 5.0 Here's another one. Note
                                    the blank line between
                                    rows.
-------------------------------------------------------------
";
    let ctx = LintContext::new(content, MarkdownFlavor::Pandoc, None);
    // The entire content should be detected as a single multi-line table.
    let first_pos = content.find("First").unwrap();
    let second_pos = content.find("Second").unwrap();
    assert!(ctx.is_in_multi_line_table(first_pos));
    assert!(ctx.is_in_multi_line_table(second_pos));
    // The detection covers byte 0 (the top border) through content.len().
    assert!(ctx.is_in_multi_line_table(0));
}

#[test]
fn test_pandoc_flavor_multi_line_table_excludes_surrounding_text() {
    use crate::config::MarkdownFlavor;
    let content = "\
Before text.

-------------------------------------------------------------
 Centered   Default           Right Left
  Header    Aligned         Aligned Aligned
----------- ------- --------------- -------------------------
   First    row                12.0 Example.
-------------------------------------------------------------

After text.
";
    let ctx = LintContext::new(content, MarkdownFlavor::Pandoc, None);
    let before_pos = content.find("Before").unwrap();
    let after_pos = content.find("After").unwrap();
    let inside_pos = content.find("First").unwrap();
    assert!(!ctx.is_in_multi_line_table(before_pos));
    assert!(!ctx.is_in_multi_line_table(after_pos));
    assert!(ctx.is_in_multi_line_table(inside_pos));
}

#[test]
fn test_standard_flavor_skips_multi_line_table() {
    use crate::config::MarkdownFlavor;
    let content = "\
-------------------------------------------------------------
 Centered   Default           Right Left
  Header    Aligned         Aligned Aligned
----------- ------- --------------- -------------------------
   First    row                12.0 Example.
-------------------------------------------------------------
";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let pos = content.find("First").unwrap();
    assert!(!ctx.is_in_multi_line_table(pos));
}

#[test]
fn test_front_matter_is_not_scanned_for_html_comments() {
    // A `<!--` in a YAML value is data. Pairing it with a `-->` in the body
    // would mark the heading between them as commented out, hiding it from
    // every rule.
    let content = "---\nauthor: \"a <!-- b\"\n---\n\n# Title\n\nText --> text\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    assert!(
        ctx.html_comment_ranges().is_empty(),
        "got: {:?}",
        ctx.html_comment_ranges()
    );
    assert!(ctx.unterminated_html_comment().is_none());
}

#[test]
fn test_html_comment_in_the_body_is_found_after_front_matter() {
    let content = "---\nauthor: \"a <!-- b\"\n---\n\n<!-- a body comment -->\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let ranges = ctx.html_comment_ranges();
    assert_eq!(ranges.len(), 1);
    assert_eq!(ranges[0].start, content.find("<!-- a body").unwrap());
}

#[test]
fn test_unterminated_html_comment_offset() {
    let content = "# Title\n\n<!-- never closed\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let opener = content.find("<!--").unwrap();
    assert_eq!(ctx.unterminated_html_comment(), Some(opener));
    // The opener starts an HTML block, so it comments out the rest of it. The
    // range is what keeps the comment-aware rules agreeing with the parser,
    // which reports no headings or lists inside that block either.
    let ranges = ctx.html_comment_ranges();
    assert_eq!(ranges.len(), 1, "got: {ranges:?}");
    assert_eq!((ranges[0].start, ranges[0].end), (opener, content.len()));
}

#[test]
fn test_unterminated_inline_html_comment_has_no_range() {
    // Mid-paragraph there is no comment for `<!--` to open: CommonMark renders
    // it literally, so the text after it is published and stays visible to
    // every rule.
    let content = "# Title\n\nSome prose <!-- never closed\n\nMore text.\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    assert_eq!(ctx.unterminated_html_comment(), Some(content.find("<!--").unwrap()));
    assert!(
        ctx.html_comment_ranges().is_empty(),
        "an inline opener hides nothing, got: {:?}",
        ctx.html_comment_ranges()
    );
}

#[test]
fn test_unterminated_html_comment_range_stops_at_its_container() {
    // The block ends with the blockquote, not at the end of the document, so
    // the paragraph below it is ordinary content.
    let content = "> <!-- never closed\n> inside\n\nVisible text.\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let ranges = ctx.html_comment_ranges();
    assert_eq!(ranges.len(), 1, "got: {ranges:?}");
    assert_eq!(ranges[0].start, content.find("<!--").unwrap());
    assert!(
        ranges[0].end < content.find("Visible").unwrap(),
        "range {:?} should stop before the text after the quote",
        ranges[0]
    );
}

#[test]
fn obsidian_hidden_fences_preserve_visible_code_and_link_offsets() {
    let content = concat!(
        "---\r\ntitle: '%%'\r\n---\r\n",
        "~~~text\r\n%%\r\n~~~\r\n\r\n",
        "É %% hidden\r\n~~~\r\n%% visible\r\n\r\n",
        "```rust\r\n%%\r\n```\r\n\r\n",
        "%%\r\n```\r\n%%\r\n\r\n",
        "[Visible](page.md) and `code`.\r\n",
    );
    let ctx = LintContext::new(content, MarkdownFlavor::Obsidian, None);
    assert_eq!(ctx.unterminated_obsidian_comment(), None);
    assert_eq!(ctx.code_block_details.len(), 2);
    for (block, marker) in ctx.code_block_details.iter().zip(["~~~text", "```rust"]) {
        assert_eq!(block.start, content.find(marker).unwrap());
        assert!(block.closed);
        assert!(!ctx.is_in_obsidian_comment(block.start));
    }
    assert!(ctx.is_in_obsidian_comment(content.find("~~~\r\n%%").unwrap()));
    assert!(ctx.is_in_obsidian_comment(content.find("```\r\n%%").unwrap()));
    assert!(!ctx.is_in_obsidian_comment(content.find("visible").unwrap()));
    let link = ctx.link_starting_at(content.find("[Visible]").unwrap()).unwrap();
    assert_eq!(link.url, "page.md");
    assert!(ctx.is_in_code_span_byte(content.find("code").unwrap()));
}

#[test]
fn obsidian_closer_after_hidden_code_stays_outside_indented_code() {
    for comment in [
        "%%\n~~~\nhidden words %%",
        "%%\n~~~\n    %%",
        "%%\n~~~\n\t%%",
        "%%\n-   ~~~\n    %%",
        "> %%\n> ~~~\n> hidden %%",
        "%%\n~~~mermaid\n%% note\ngraph TD\n~~~\n%%",
        "%%\n~~~mermaid\n%% note\ngraph TD\n~~~\nHidden caption.\n%%",
        "%%\n~~~mermaid\n%% a\n~~~\n\n~~~mermaid\n%% b\n~~~\n%%",
    ] {
        let content = format!("{comment}\n\nVisible prose.\n\n~~~\nreal\n~~~\n");
        let ctx = LintContext::new(&content, MarkdownFlavor::Obsidian, None);
        assert_eq!(ctx.unterminated_obsidian_comment(), None, "{comment}");
        assert!(
            !ctx.is_in_obsidian_comment(content.find("Visible").unwrap()),
            "{comment}"
        );
        assert_eq!(ctx.code_block_details.len(), 1, "{comment}");
        assert_eq!(ctx.code_block_details[0].start, content.find("~~~\nreal").unwrap());
    }
}

#[test]
fn obsidian_repeated_hidden_fences_keep_the_enclosing_list() {
    let content =
        "- a\n  - %%\n    ~~~\n    %%\n\n    %%\n    ~~~\n    %%\n\n    ```js\n    code\n    ```\n\nVisible prose.\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Obsidian, None);
    assert_eq!(ctx.unterminated_obsidian_comment(), None);
    assert_eq!(ctx.code_block_details.len(), 1);
    let block = &ctx.code_block_details[0];
    assert_eq!(block.start, content.find("```js").unwrap());
    assert!(block.is_fenced && block.closed);
    assert_eq!(block.enclosing.len(), 2);
    assert!(!ctx.is_in_obsidian_comment(content.find("Visible").unwrap()));
}

#[test]
fn obsidian_balanced_examples_keep_inline_and_html_boundaries() {
    for (before, after) in [("stray `", ""), ("", "Use `%%` here.\n")] {
        let content =
            format!("%% {before}\n~~~html\n<!--\n~~~\n{after}%% visible `code`\n\nVisible prose.\n\n<!-- done -->\n");
        let ctx = LintContext::new(&content, MarkdownFlavor::Obsidian, None);
        assert_eq!(ctx.unterminated_obsidian_comment(), None);
        assert!(ctx.code_block_details.is_empty());
        assert!(!ctx.is_in_obsidian_comment(content.find("visible").unwrap()));
        assert!(ctx.is_in_code_span_byte(content.find("code").unwrap()));
        assert!(!ctx.is_in_html_comment(content.find("Visible").unwrap()));
    }
}

#[test]
fn obsidian_comment_ignores_a_delimiter_in_inline_code_before_a_visible_fence() {
    let content = "%% Use `%%` here %%\n\n~~~\nbody\n~~~\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Obsidian, None);
    assert!(ctx.is_in_obsidian_comment(content.find("here").unwrap()));
    assert_eq!(ctx.unterminated_obsidian_comment(), None);
    assert_eq!(ctx.code_block_details.len(), 1);
    assert_eq!(ctx.code_block_details[0].start, content.find("~~~").unwrap());
}

#[test]
fn test_html_opener_a_closed_obsidian_pair_hides_gets_no_range() {
    use crate::config::MarkdownFlavor;
    // The `<!--` sits between a pair of `%%`, so Obsidian removes it before
    // anything parses it as an opener. Giving it a block range would close the
    // Obsidian comment nowhere and hide the rest of the note from every rule.
    let content = "%% note\n<!-- hidden\n%%\n\nVisible text.\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Obsidian, None);
    assert_eq!(ctx.unterminated_html_comment(), None);
    assert_eq!(ctx.unterminated_obsidian_comment(), None);
    assert!(
        ctx.html_comment_ranges().is_empty(),
        "got: {:?}",
        ctx.html_comment_ranges()
    );
    let visible = content.find("Visible").unwrap();
    assert!(!ctx.is_in_html_comment(visible));
    assert!(!ctx.is_in_obsidian_comment(visible));
}

#[test]
fn test_obsidian_delimiters_inside_an_unclosed_html_block_are_comment_text() {
    use crate::config::MarkdownFlavor;
    // The block covers the `%%`, so it opens no Obsidian comment. Both scans
    // have to agree here, or the document reports a second unclosed comment
    // for a delimiter that renders as nothing.
    let content = "<!-- an aside\n\n%% a note\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Obsidian, None);
    assert_eq!(ctx.unterminated_html_comment(), Some(0));
    assert_eq!(ctx.unterminated_obsidian_comment(), None);
    assert!(ctx.is_in_html_comment(content.find("%%").unwrap()));
    assert!(!ctx.is_in_obsidian_comment(content.find("%%").unwrap()));
}

#[test]
fn test_the_comment_syntax_that_opens_first_hides_the_other() {
    use crate::config::MarkdownFlavor;
    // The HTML scan cannot see the `%%` delimiters, so it reports a comment
    // running from the hidden `<!--` to the `-->` below, over the closing `%%`.
    // The `%%` opens first, which makes the `<!--` comment text.
    let content = "%% note <!-- hidden %%\n\n<!-- closed -->\n\nVisible text.\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Obsidian, None);
    assert_eq!(ctx.unterminated_obsidian_comment(), None);
    assert!(ctx.is_in_obsidian_comment(content.find("hidden").unwrap()));
    let visible = content.find("Visible").unwrap();
    assert!(!ctx.is_in_obsidian_comment(visible));
}

#[test]
fn test_obsidian_delimiter_behind_a_comment_on_the_same_line_is_comment_text() {
    use crate::config::MarkdownFlavor;
    // A comment can start and end partway along a line, so whether a `%%` is
    // hidden is a question about bytes, not about whole lines.
    let content = "text <!-- %% --> tail\n\n%% a note\n\nBelow.\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Obsidian, None);
    let hidden = content.find("%%").unwrap();
    let opener = content.rfind("%%").unwrap();
    assert!(!ctx.is_in_obsidian_comment(hidden));
    assert_eq!(ctx.unterminated_obsidian_comment(), Some(opener));
    assert!(ctx.is_in_obsidian_comment(content.find("Below.").unwrap()));
}

#[test]
fn test_obsidian_comments_are_repaired_around_an_unclosed_html_block() {
    use crate::config::MarkdownFlavor;
    // The `%%` the block hides looks like the closer for the one below it. It
    // is comment text, so the one below opens a comment that nothing closes,
    // and everything after it is hidden.
    let content = "> <!-- an aside\n> %% hidden\n\n%% a note\n\nBelow.\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Obsidian, None);
    let opener = content.rfind("%%").unwrap();
    assert_eq!(ctx.unterminated_html_comment(), Some(content.find("<!--").unwrap()));
    assert_eq!(ctx.unterminated_obsidian_comment(), Some(opener));
    assert!(ctx.is_in_html_comment(content.find("%% hidden").unwrap()));
    assert!(ctx.is_in_obsidian_comment(content.find("Below.").unwrap()));
}

#[test]
fn test_unterminated_obsidian_comment_offset() {
    let content = "# Title\n\n%% never closed\n";
    let obsidian = LintContext::new(content, MarkdownFlavor::Obsidian, None);
    assert_eq!(
        obsidian.unterminated_obsidian_comment(),
        Some(content.find("%%").unwrap())
    );

    let standard = LintContext::new(content, MarkdownFlavor::Standard, None);
    assert_eq!(
        standard.unterminated_obsidian_comment(),
        None,
        "%% is ordinary text outside the Obsidian flavor"
    );
}

#[test]
fn test_front_matter_is_not_scanned_for_obsidian_comments() {
    // A `%%` in a YAML value is part of the value. Treating it as a delimiter
    // opened a comment that ran to the end of the note, hiding the body from
    // every rule.
    let content = "---\ntitle: \"50%% off\"\n---\n\n# Title\n\nText\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Obsidian, None);
    assert_eq!(ctx.unterminated_obsidian_comment(), None);
    assert!(!ctx.is_in_obsidian_comment(content.find("# Title").unwrap()));
    assert!(!ctx.is_in_obsidian_comment(content.find("Text").unwrap()));
}

#[test]
fn test_obsidian_comment_in_the_body_is_found_after_front_matter() {
    let content = "---\ntitle: \"50%% off\"\n---\n\nText %% a note %% more\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Obsidian, None);
    assert!(ctx.is_in_obsidian_comment(content.find("a note").unwrap()));
    assert!(!ctx.is_in_obsidian_comment(content.find("more").unwrap()));
}

#[test]
fn test_delimiters_in_an_indented_code_block_are_not_comment_delimiters() {
    // The parser reports a real indented code block here, so both delimiters are
    // sample text. Pairing them would hide the paragraph between them from every
    // rule while the page shows it.
    let content = "Intro text.\n\n    <!-- open\n\nMiddle text.\n\n    --> close\n\nEnd.\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    assert!(
        ctx.html_comment_ranges().is_empty(),
        "got: {:?}",
        ctx.html_comment_ranges()
    );
    assert!(!ctx.is_in_html_comment(content.find("Middle").unwrap()));
    assert_eq!(ctx.unterminated_html_comment(), None);
}

#[test]
fn test_unclosed_comment_in_an_admonition_hides_the_rest_of_its_body() {
    // The admonition body is markdown in its own right, so the `<!--` opens a
    // block there. The parser has no admonitions and reports none, which left
    // the line below the opener visible to every rule.
    let content = "!!! note\n    <!-- hidden\n    visit https://example.com\n";
    let ctx = LintContext::new(content, MarkdownFlavor::MkDocs, None);
    assert_eq!(ctx.unterminated_html_comment(), Some(content.find("<!--").unwrap()));
    assert!(ctx.is_in_html_comment(content.find("https://example.com").unwrap()));
}

#[test]
fn test_unclosed_comment_in_an_admonition_stops_at_the_next_admonition() {
    // A marker at the same indent opens a sibling container, so it is not part
    // of the body the comment hides.
    let content = "!!! note\n    <!-- hidden\n    hidden text\n\n!!! warning\n    visible text\n";
    let ctx = LintContext::new(content, MarkdownFlavor::MkDocs, None);
    assert!(ctx.is_in_html_comment(content.find("hidden text").unwrap()));
    assert!(!ctx.is_in_html_comment(content.find("visible text").unwrap()));
}

#[test]
fn test_unclosed_comment_in_a_nested_container_stops_where_that_container_does() {
    for content in [
        "!!! note\n\n    === \"A\"\n\n        <!-- open\n        hidden\n\n    shown\n",
        "=== \"A\"\n\n    !!! note\n\n        <!-- open\n        hidden\n\n    shown\n",
        "!!! note\n\n    === \"A\"\n\n        <!-- open\n        hidden\n\n    === \"B\"\n\n        shown\n",
        "!!! note\n\n    === \"A\"\n\n        <!-- open\n        hidden\n\n!!! note\n\n    shown\n",
        // The container that holds the comment holds the nested one too.
        "!!! note\n\n    <!-- open\n    === \"A\"\n\n        hidden\n\n    hidden\n\nshown\n",
        "=== \"A\"\n\n    <!-- open\n    !!! note\n\n        hidden\n\n    hidden\n\nshown\n",
    ] {
        let ctx = LintContext::new(content, MarkdownFlavor::MkDocs, None);
        for (index, line) in ctx.lines.iter().enumerate() {
            let text = line.content(content).trim();
            if matches!(text, "hidden" | "shown") {
                let in_comment = ctx.is_in_html_comment(line.byte_offset + line.indent);
                assert_eq!(in_comment, text == "hidden", "line {index}: {content}");
            }
        }
    }
}

#[test]
fn test_unclosed_comment_in_a_markdown_html_block_hides_the_rest_of_it() {
    // The `markdown` attribute makes the body markdown in every flavor, so the
    // opener behaves the same as it does in an admonition.
    let content = "<div markdown>\n\n    <!-- hidden\n    visit https://example.com\n\n</div>\n\nAfter.\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    assert!(ctx.is_in_html_comment(content.find("https://example.com").unwrap()));
    assert!(!ctx.is_in_html_comment(content.find("After.").unwrap()));
}

#[test]
fn test_an_admonition_comment_is_read_across_a_blank_line_after_the_marker() {
    // With a blank line after the marker the parser calls the body an indented
    // code block, which is the same container content by another misreading.
    let content = "!!! note\n\n    <!-- hidden\n    visit https://example.com\n";
    let ctx = LintContext::new(content, MarkdownFlavor::MkDocs, None);
    assert!(ctx.is_in_html_comment(content.find("https://example.com").unwrap()));
}

#[test]
fn test_a_comment_indented_inside_an_admonition_is_still_a_comment() {
    // The exemption the container gets is what keeps a closed comment written
    // at the body indent from being read as code.
    let content = "!!! note\n\n    <!-- a note -->\n    visit https://example.com\n";
    let ctx = LintContext::new(content, MarkdownFlavor::MkDocs, None);
    assert!(ctx.is_in_html_comment(content.find("a note").unwrap()));
    assert!(!ctx.is_in_html_comment(content.find("https://example.com").unwrap()));
}

#[test]
fn test_an_opener_partway_through_an_admonition_line_opens_nothing() {
    // Inline HTML renders literally, in a container as anywhere else, so the
    // text after it is published rather than hidden.
    let content = "!!! note\n    Some text <!-- never closed\n    visit https://example.com\n";
    let ctx = LintContext::new(content, MarkdownFlavor::MkDocs, None);
    assert_eq!(ctx.unterminated_html_comment(), Some(content.find("<!--").unwrap()));
    assert!(!ctx.is_in_html_comment(content.find("https://example.com").unwrap()));
}

#[test]
fn test_delimiters_in_a_fence_inside_an_admonition_are_not_comment_delimiters() {
    // The body is markdown, but a fence written in it is a real code block, so
    // the sample opener it holds neither opens a comment nor is left dangling.
    let content = "!!! note\n\n    ```\n    <!-- a sample opener\n    ```\n\n    visit https://example.com\n";
    let ctx = LintContext::new(content, MarkdownFlavor::MkDocs, None);
    assert_eq!(ctx.unterminated_html_comment(), None);
    assert!(!ctx.is_in_html_comment(content.find("https://example.com").unwrap()));
}

#[test]
fn test_an_unclosed_comment_in_an_admonition_hides_a_fence_below_it() {
    // Once the comment opens, the fence markers are raw HTML rather than a code
    // block, so the block runs on to the end of the body as it does at the top
    // level.
    let content = "!!! note\n    <!-- hidden\n    ```\n    code\n    ```\n    visit https://example.com\n";
    let ctx = LintContext::new(content, MarkdownFlavor::MkDocs, None);
    assert!(ctx.is_in_html_comment(content.find("code").unwrap()));
    assert!(ctx.is_in_html_comment(content.find("https://example.com").unwrap()));
}

/// Line number (1-indexed) of the only line carrying `is_horizontal_rule`, or
/// `None` when no line does.
fn horizontal_rule_line(ctx: &LintContext) -> Option<usize> {
    let marked: Vec<usize> = ctx
        .lines
        .iter()
        .enumerate()
        .filter(|(_, line)| line.is_horizontal_rule)
        .map(|(i, _)| i + 1)
        .collect();
    assert!(marked.len() <= 1, "expected at most one marked line, got {marked:?}");
    marked.first().copied()
}

#[test]
fn test_a_break_in_a_block_that_hides_its_content_is_not_a_horizontal_rule() {
    // The markers are computed from the line text, before the passes that know
    // which block the line belongs to have run.
    for (content, flavor) in [
        ("Text.\n\n<!--\n***\n-->\n\nMore.\n", MarkdownFlavor::Standard),
        ("Text.\n\n<div>\n***\n</div>\n\nMore.\n", MarkdownFlavor::Standard),
        ("Text.\n\n$$\n***\n$$\n\nMore.\n", MarkdownFlavor::Standard),
        ("Text.\n\n::: mermaid\n***\n:::\n\nMore.\n", MarkdownFlavor::AzureDevOps),
        ("Text.\n\n{/*\n***\n*/}\n\nMore.\n", MarkdownFlavor::MDX),
        ("Text.\n\n%%\n***\n%%\n\nMore.\n", MarkdownFlavor::Obsidian),
    ] {
        let ctx = LintContext::new(content, flavor, None);
        assert_eq!(
            horizontal_rule_line(&ctx),
            None,
            "line 4 was still a horizontal rule in {content:?} ({flavor:?})"
        );
    }
}

#[test]
fn test_a_break_in_a_container_whose_body_is_markdown_stays_a_horizontal_rule() {
    // These containers render their body as markdown, so a break written in one
    // is a real break and the sweep above must leave it alone.
    for (content, flavor) in [
        ("Text.\n\n***\n\nMore.\n", MarkdownFlavor::Standard),
        ("::: note\nText.\n***\nMore.\n:::\n", MarkdownFlavor::Pandoc),
        ("<Tabs>\nText.\n***\nMore.\n</Tabs>\n", MarkdownFlavor::MDX),
        ("/// note\nText.\n***\nMore.\n///\n", MarkdownFlavor::MkDocs),
        ("> Text.\n> ***\n> More.\n", MarkdownFlavor::Standard),
        // A `markdown` attribute takes effect for content a blank line separates
        // from the tag, which is also where rumdl starts linting the body.
        (
            "<div markdown>\n\nText.\n***\nMore.\n\n</div>\n",
            MarkdownFlavor::Standard,
        ),
        (
            "<div markdown>\n\nText.\n***\nMore.\n\n</div>\n",
            MarkdownFlavor::MkDocs,
        ),
    ] {
        let ctx = LintContext::new(content, flavor, None);
        assert!(
            horizontal_rule_line(&ctx).is_some(),
            "the break stopped being a horizontal rule in {content:?} ({flavor:?})"
        );
    }
}

#[test]
fn test_a_break_written_flush_against_an_html_tag_is_raw_html() {
    // Without the blank line the `markdown` attribute needs, the body is a plain
    // HTML block: no other rule reads it as markdown (a heading there draws no
    // MD022, mixed list markers no MD004), so a break there is not one either.
    for (content, flavor) in [
        ("<div markdown>\nText.\n***\nMore.\n</div>\n", MarkdownFlavor::Standard),
        (
            "<div markdown=\"1\">\nText.\n***\nMore.\n</div>\n",
            MarkdownFlavor::MkDocs,
        ),
    ] {
        let ctx = LintContext::new(content, flavor, None);
        assert_eq!(
            horizontal_rule_line(&ctx),
            None,
            "the raw HTML was still a horizontal rule in {content:?} ({flavor:?})"
        );
    }
}

#[test]
fn heading_slug_text_keeps_the_whitespace_an_anchor_element_leaves() {
    // `text` is what the heading displays, trimmed as CommonMark does.
    // `slug_text` is what a slug is generated from: the same text with every
    // space an anchor element left behind, which GitHub and kramdown turn into
    // a hyphen. All three heading kinds carry both.
    let content = "# Alpha <a id=\"x\"></a>\n\nBeta <a id=\"y\"></a>\n---\n\n> ## Foo <a id=\"z\"></a> Bar\n\n#### Plain {#custom}\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);

    let headings: Vec<_> = ctx
        .headings()
        .map(|parsed| {
            (
                parsed.heading.text.as_str(),
                parsed.heading.slug_text.as_str(),
                parsed.heading.custom_id.as_deref(),
            )
        })
        .collect();
    assert_eq!(
        headings,
        vec![
            ("Alpha", "Alpha ", None),
            ("Beta", "Beta ", None),
            ("Foo Bar", "Foo  Bar", None),
            ("Plain", "Plain", Some("custom")),
        ]
    );
}

fn definition_list_lines(ctx: &LintContext) -> Vec<bool> {
    (1..=ctx.lines.len())
        .map(|line| ctx.is_in_definition_list(line))
        .collect()
}

#[test]
fn a_definition_list_ends_with_its_last_definition() {
    // The parser's own range for the list runs on over the paragraph after
    // it; the list ends where its last definition does.
    let content = "Term\n:   Aliquam metus.\n\n    Duis mollis.\n\nAfter the list.\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);

    assert_eq!(definition_list_lines(&ctx), [true, true, true, true, false, false]);
    assert_eq!(
        (1..=6).map(|line| ctx.is_definition_term(line)).collect::<Vec<_>>(),
        [true, false, false, false, false, false]
    );
    assert_eq!(
        ctx.definition_text_at(2),
        Some(&DefinitionText {
            start_line: 2,
            end_line: 2,
            marker_prefix_len: Some(4),
        })
    );
    assert_eq!(ctx.definition_text_at(3), None);
    assert_eq!(
        ctx.definition_text_at(4),
        Some(&DefinitionText {
            start_line: 4,
            end_line: 4,
            marker_prefix_len: None,
        })
    );
}

#[test]
fn a_colon_touching_its_text_opens_no_definition() {
    // `:warning:` and a `:::` fence closing a div are definitions to
    // pulldown-cmark alone, so neither they nor the lines above them count.
    let content = "T\n:warning: x\n\n::: {.note}\nBody\n:::\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    assert_eq!(definition_list_lines(&ctx), [false; 6]);
    assert!((1..=6).all(|line| !ctx.is_definition_term(line) && ctx.definition_text_at(line).is_none()));

    // In a list holding both kinds, only the whitespace-marked definition and
    // its term count, and the list's extent starts at that term.
    let mixed = "A\n:x\n\nB\n:   y\n";
    let ctx = LintContext::new(mixed, MarkdownFlavor::Standard, None);
    assert_eq!(definition_list_lines(&ctx), [false, false, false, true, true]);
    assert!(!ctx.is_definition_term(1));
    assert!(ctx.is_definition_term(4));
    assert!(ctx.definition_text_at(2).is_none());
    assert_eq!(
        ctx.definition_text_at(5).map(|text| text.marker_prefix_len),
        Some(Some(4))
    );
}

#[test]
fn definition_texts_are_found_in_containers_and_after_a_tab() {
    // The marker prefix is everything before the text on the marker line,
    // container prefix included; a text starting on a later line has none.
    let content =
        "> Term\n> :\tQuoted.\n\n- Item\n\n  Term\n\n  :   Listed,\n  lazily continued.\n\nTerm\n:\n    Deferred.\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);

    assert!(ctx.is_definition_term(1));
    assert_eq!(
        ctx.definition_text_at(2),
        Some(&DefinitionText {
            start_line: 2,
            end_line: 2,
            marker_prefix_len: Some(4),
        })
    );
    assert!(ctx.is_definition_term(6));
    assert_eq!(
        ctx.definition_text_at(9),
        Some(&DefinitionText {
            start_line: 8,
            end_line: 9,
            marker_prefix_len: Some(6),
        })
    );
    assert!(ctx.is_definition_term(11));
    assert!(ctx.is_in_definition_list(12));
    assert_eq!(ctx.definition_text_at(12), None);
    assert_eq!(
        ctx.definition_text_at(13),
        Some(&DefinitionText {
            start_line: 13,
            end_line: 13,
            marker_prefix_len: None,
        })
    );
}

#[test]
fn a_list_nested_before_the_first_kept_term_still_counts() {
    // The list nested in the colon-touching definition is found before the
    // only item its enclosing list keeps.
    let content = "A\n:x\n\n    B\n    :   nested\n\nC\n:   kept\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    assert_eq!(
        definition_list_lines(&ctx),
        [false, false, false, true, true, false, true, true]
    );
    assert_eq!(
        ctx.definition_text_at(5).map(|text| text.marker_prefix_len),
        Some(Some(8))
    );
}

#[test]
fn a_term_whose_colon_touches_its_text_is_free_between_definition_items() {
    let content = "A\n: valid\n\nB is prose.\n\n:x\n\nC\n: valid\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    assert_eq!(
        definition_list_lines(&ctx),
        [true, true, false, false, false, false, false, true, true]
    );
    assert!(!ctx.is_definition_term(4));
}

#[test]
fn a_definition_continues_after_a_list_nested_in_it() {
    let content = "Term\n:   Outer.\n\n    Inner\n    :   nested\n\n    Back in the outer definition.\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    assert_eq!(definition_list_lines(&ctx), [true; 7]);
}

#[test]
fn a_code_span_only_a_reader_without_math_sees_is_in_a_code_span_under_either_reading() {
    // rumdl reads `$x `y$` as math, so the backtick in it opens no span; a
    // reader without math reads a span from it to the backtick after `z`.
    let content = "A $x `y$ and z` end.\n\nThen `w` code.\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let only_without_math = content.find("and").unwrap();
    let inside_rumdl_span = content.find('w').unwrap();
    let outside = content.find("end").unwrap();
    assert!(!ctx.is_in_code_span_byte(only_without_math));
    assert!(ctx.is_in_code_span_byte_with_or_without_math(only_without_math));
    assert!(ctx.is_in_code_span_byte_with_or_without_math(inside_rumdl_span));
    assert!(!ctx.is_in_code_span_byte_with_or_without_math(outside));
}

#[test]
fn is_code_span_text_byte_covers_every_reading_of_the_spans() {
    // A span the parser lists, and the text around it.
    let content = "pre `a\tb` post\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    assert!(ctx.is_code_span_text_byte(content.find('\t').unwrap()));
    assert!(!ctx.is_code_span_text_byte(content.find("pre").unwrap()));
    assert!(!ctx.is_code_span_text_byte(content.find("post").unwrap()));

    // A span only a reader without math sees.
    let content = "A $x `y$\tand z` end.\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    assert!(!ctx.is_in_code_span_byte(content.find('\t').unwrap()));
    assert!(ctx.is_code_span_text_byte(content.find('\t').unwrap()));
    assert!(!ctx.is_code_span_text_byte(content.find("end").unwrap()));

    // A span only the MkDocs container supplement lists: the admonition body is
    // indented code to the parser.
    let content = "!!! note\n\n    `a\tb`\n";
    let ctx = LintContext::new(content, MarkdownFlavor::MkDocs, None);
    let tab = content.find('\t').unwrap();
    assert!(!ctx.is_in_code_span_byte(tab));
    assert!(ctx.is_byte_offset_in_code_span(tab));
    assert!(ctx.is_code_span_text_byte(tab));
}

#[test]
fn mdx_inline_comments_do_not_hide_visible_heading_metadata() {
    for (source, raw, depth) in [
        ("# hello {/* c */} world\n", "hello {/* c */} world", 0),
        ("  # hello {/* c */} world\n", "hello {/* c */} world", 0),
        ("> # hello {/* c */} world\n", "hello {/* c */} world", 1),
        ("hello {/* c */} world\n===\n", "hello {/* c */} world", 0),
        ("{/* c */} hello world\n===\n", "{/* c */} hello world", 0),
        ("hello world {/* c */}\n===\n", "hello world {/* c */}", 0),
        ("> hello {/* c */} world\n> ===\n", "hello {/* c */} world", 1),
    ] {
        let ctx = LintContext::new(source, MarkdownFlavor::MDX, None);
        let headings: Vec<_> = ctx
            .headings()
            .map(|h| (h.line_num, h.heading.raw_text.as_str(), h.blockquote_depth))
            .collect();
        assert_eq!(headings, vec![(1, raw, depth)], "visible heading: {source}");
        // Other consumers still receive the complete comment flag and range.
        assert!(ctx.lines[0].in_mdx_comment);
        assert!(ctx.is_in_mdx_comment(source.find("{/*").unwrap()));
    }
}

#[test]
fn mdx_comment_bodies_and_flow_comments_keep_headings_hidden() {
    for source in [
        "{/*\n# literal\nvisible\n===\n*/}\n\n# real\n",
        "{/* c */}\n===\n\n# real\n",
        "> {/*\n> # literal\n> visible\n> ===\n> */}\n\n# real\n",
    ] {
        let ctx = LintContext::new(source, MarkdownFlavor::MDX, None);
        let headings: Vec<_> = ctx.headings().map(|h| h.heading.raw_text.as_str()).collect();
        assert_eq!(headings, vec!["real"], "comment contents stay literal: {source}");
    }
}

#[test]
fn shortcode_ranges_preserve_quoted_closing_markers() {
    for (open, close) in [("{{<", ">}}"), ("{{%", "%}}")] {
        for quote in ["`", "\""] {
            let tag = format!("{open} note title={quote}literal {close} left\tvalue{quote} {close}");
            let content = format!("Before {tag} after");
            let ctx = LintContext::new(&content, MarkdownFlavor::Hugo, None);
            assert!(ctx.is_in_shortcode(content.find("left").unwrap()), "{content}");
            assert!(!ctx.is_in_shortcode(content.find("after").unwrap()), "{content}");
        }
    }
}

#[test]
fn shortcode_ranges_keep_apostrophes_and_recover_malformed_quotes() {
    for tag in [
        "{{< note title=don't >}}",
        "{{< note title='word' >}}",
        "{{< note title=\"unterminated >}}",
    ] {
        let content = format!("{tag} after {{{{< note title=second >}}}}");
        let ctx = LintContext::new(&content, MarkdownFlavor::Hugo, None);
        assert!(ctx.is_in_shortcode(content.find("note").unwrap()), "{content}");
        assert!(!ctx.is_in_shortcode(content.find("after").unwrap()), "{content}");
        assert!(ctx.is_in_shortcode(content.find("second").unwrap()), "{content}");
    }
    let content = "{{< note title='literal >}} rest' >}} after";
    let ctx = LintContext::new(content, MarkdownFlavor::Hugo, None);
    assert!(!ctx.is_in_shortcode(content.find("rest").unwrap()));
}

#[test]
fn shortcode_ranges_keep_quotes_inside_bare_argument_values() {
    for value in ["foo\"bar", "foo=\"bar", "foo`bar", "foo=`bar"] {
        let content = format!("{{{{< note title={value} >}}}} after \" ` {{{{< note title=second >}}}}");
        let ctx = LintContext::new(&content, MarkdownFlavor::Hugo, None);
        assert!(!ctx.is_in_shortcode(content.find("after").unwrap()), "{content}");
        assert!(ctx.is_in_shortcode(content.find("second").unwrap()), "{content}");
    }
}

#[test]
fn shortcode_ranges_preserve_escaped_double_quote_arguments() {
    for tag in [
        r#"{{< note title=\"literal >}} left\" >}}"#,
        r#"{{< note title="literal \" >}} left" >}}"#,
    ] {
        let content = format!("{tag} after");
        let ctx = LintContext::new(&content, MarkdownFlavor::Hugo, None);
        assert!(ctx.is_in_shortcode(content.find("left").unwrap()), "{content}");
        assert!(!ctx.is_in_shortcode(content.find("after").unwrap()), "{content}");
    }
}

#[test]
fn html_tag_ranges_include_quoted_greater_than_signs() {
    for quote in ["\"", "'"] {
        for (name, flavor) in [
            ("span", MarkdownFlavor::Standard),
            ("span", MarkdownFlavor::MDX),
            ("Card", MarkdownFlavor::MDX),
        ] {
            let tag = format!("<{name} title={quote}literal > www.example.org\nvalue{quote} />");
            let content = format!("Before {tag} after");
            let ctx = LintContext::new(&content, flavor, None);
            let tags = if name == "Card" {
                ctx.jsx_component_tags()
            } else {
                ctx.html_tags()
            };
            assert_eq!(tags.len(), 1, "{content}");
            assert_eq!(tags[0].byte_end, content.find(" after").unwrap(), "{content}");
            assert!(tags[0].is_self_closing, "{content}");
        }
    }
}

#[test]
fn quoted_html_attributes_keep_literal_text_out_of_autofixes() {
    use crate::rule::Rule;
    use crate::rules::{
        MD009TrailingSpaces, MD010NoHardTabs, MD011NoReversedLinks, MD034NoBareUrls, MD037NoSpaceInEmphasis,
    };
    let rules: Vec<Box<dyn Rule>> = vec![
        Box::new(MD009TrailingSpaces::new(0, true)),
        Box::new(MD010NoHardTabs::new(4)),
        Box::new(MD011NoReversedLinks),
        Box::new(MD034NoBareUrls::default()),
        Box::new(MD037NoSpaceInEmphasis),
    ];
    for name in ["span", "Card"] {
        let content = format!(
            "Before <{name} title=\"literal > www.example.org left\tvalue   \nright * hi * (url)[text]\">text</{name}> after www.example.org left\tvalue * hi * (url)[text]   \n"
        );
        let ctx = LintContext::new(&content, MarkdownFlavor::MDX, None);
        for rule in &rules {
            let warnings = rule.check(&ctx).unwrap();
            assert_eq!(warnings.len(), 1, "{}: {content:?}: {warnings:?}", rule.name());
            assert_eq!(warnings[0].line, 2, "{}: {warnings:?}", rule.name());
        }
    }
}

#[test]
fn quoted_html_tag_ranges_can_span_long_unicode_attributes() {
    let tag = format!("<span title=\"literal > {}\">", "内容".repeat(1000));
    let content = format!("Before {tag} visible</span> after");
    let ctx = LintContext::new(&content, MarkdownFlavor::Standard, None);
    let tags = ctx.html_tags();
    assert_eq!(tags.len(), 2);
    assert_eq!(tags[0].byte_end, "Before ".len() + tag.len());
    assert!(!ctx.is_in_html_tag(content.find("visible").unwrap()));
}

#[test]
fn mdx_tag_ranges_preserve_expression_attributes_and_member_names() {
    for name in ["span", "Card", "ui.Card", "svg:path"] {
        for expression in [
            "() => null",
            "() => <span title='inside > value' />",
            "`literal > ${1}`",
        ] {
            let open = format!("<{name} onClick={{{expression}}} title=\"literal > value\">");
            let content = format!("内容 Before {open}child</{name}> after");
            let ctx = LintContext::new(&content, MarkdownFlavor::MDX, None);
            let mut tags: Vec<_> = ctx
                .html_tags()
                .iter()
                .cloned()
                .chain(ctx.jsx_component_tags().iter().cloned())
                .collect();
            tags.sort_by_key(|tag| tag.byte_offset);
            assert_eq!(tags.len(), 2, "{content}");
            assert_eq!(tags[0].byte_offset, "内容 Before ".len(), "{content}");
            assert_eq!(tags[0].start_col, "内容 Before ".chars().count(), "{content}");
            assert_eq!(tags[0].byte_end, "内容 Before ".len() + open.len(), "{content}");
            assert!(tags[1].is_closing, "{content}");
            let child = content.find("child").unwrap();
            assert!(
                !ctx.is_in_html_tag(child) && !ctx.is_in_jsx_component_tag(child),
                "{content}"
            );
        }
    }
}

#[test]
fn mdx_member_attributes_keep_literal_text_out_of_autofixes() {
    use crate::rule::Rule;
    use crate::rules::{
        MD009TrailingSpaces, MD010NoHardTabs, MD011NoReversedLinks, MD034NoBareUrls, MD037NoSpaceInEmphasis,
    };
    let rules: Vec<Box<dyn Rule>> = vec![
        Box::new(MD009TrailingSpaces::new(0, true)),
        Box::new(MD010NoHardTabs::new(4)),
        Box::new(MD011NoReversedLinks),
        Box::new(MD034NoBareUrls::default()),
        Box::new(MD037NoSpaceInEmphasis),
    ];
    let content = "Before <ui.Card onClick={() => null} title=\"www.example.org left\tvalue   \nright * hi * (url)[text]\">text</ui.Card> after www.example.org left\tvalue * hi * (url)[text]   \n";
    let ctx = LintContext::new(content, MarkdownFlavor::MDX, None);
    for rule in &rules {
        let warnings = rule.check(&ctx).unwrap();
        assert_eq!(warnings.len(), 1, "{}: {warnings:?}", rule.name());
        assert_eq!(warnings[0].line, 2, "{}: {warnings:?}", rule.name());
    }
}

#[test]
fn mdx_self_closing_tags_leave_following_prose_outside_their_range() {
    let content = "Before <ui.Card onClick={() => null} title='value > text' /> after";
    let ctx = LintContext::new(content, MarkdownFlavor::MDX, None);
    let tags = ctx.jsx_component_tags();
    assert_eq!(tags.len(), 1);
    assert!(tags[0].is_self_closing);
    assert_eq!(tags[0].byte_end, content.find(" after").unwrap());
    assert!(!ctx.is_in_jsx_component_tag(content.find("after").unwrap()));
}

#[test]
fn link_target_policy_declared_targets_join_files_and_directories_separately() {
    let base = std::env::current_dir().expect("test process should have a working directory");
    let root = base.join("workspace");
    let policy = LinkTargetPolicy::build(
        ["a.md"],
        [PathBuf::from("files/report.pdf")],
        [PathBuf::from("empty/inner"), PathBuf::from("guide")],
        false,
        [root.as_path()],
    );

    assert!(policy.contains(Path::new("files/report.pdf")));
    assert_eq!(
        policy.resolve_supplied(Path::new("files")),
        Some(PathBuf::from("files")),
        "a declared file implies its directory"
    );
    for dir in ["empty/inner", "empty", "guide"] {
        assert_eq!(
            policy.resolve_supplied(Path::new(dir)),
            Some(PathBuf::from(dir)),
            "{dir} is a declared or implied directory"
        );
    }
    assert!(
        !policy.contains(Path::new("empty/inner")) && !policy.contains(Path::new("guide")),
        "a declared directory is not a file"
    );
    assert_eq!(
        policy.resolve_supplied(&root.join("empty")),
        Some(root.join("empty")),
        "the root-joined spelling resolves too"
    );
    assert_eq!(policy.resolve_supplied(Path::new("nope")), None);
}

#[test]
fn link_target_policy_keeps_declared_directory_bounds_separate_from_documents() {
    let base = std::env::current_dir().unwrap();
    let root = base.join("workspace");
    for absolute in [false, true] {
        let path = |relative: &str| {
            if absolute {
                crate::workspace_index::normalize_relative_path(&root.join(relative))
            } else {
                PathBuf::from(relative)
            }
        };
        let policy = LinkTargetPolicy::build(
            [path("../outside/docs/a.md")],
            [path("../outside/assets/report.pdf")],
            [path("../outside/assets/empty")],
            false,
            [&root],
        );

        for relative in ["../outside", "../outside/docs"] {
            let target = path(relative);
            assert_eq!(policy.resolve_supplied(&target), Some(target.clone()));
            assert_eq!(
                policy.declared_target_for(&target),
                None,
                "documents may widen the combined root without widening the declared-only root"
            );
        }
        for relative in ["../outside/assets", "../outside/assets/empty"] {
            let target = path(relative);
            assert_eq!(policy.declared_target_for(&target), Some(target));
        }
        assert_eq!(policy.resolve_supplied(&path("..")), None);
    }
}

#[test]
fn link_target_policy_documents_override_declared_aliases() {
    let base = std::env::current_dir().unwrap();
    let roots = [base.join("workspace"), base.join("canonical-workspace")];
    let policy = LinkTargetPolicy::build(
        ["docs/known.md", "guide.md"],
        [roots[0].join("docs/known.md"), roots[1].join("docs/unknown.markdown")],
        [PathBuf::from("guide")],
        false,
        &roots,
    );

    for prefix in [PathBuf::new(), roots[0].clone(), roots[1].clone()] {
        assert!(policy.contains(&prefix.join("docs/known.md")));
        assert_eq!(policy.declared_target_for(&prefix.join("docs/known.md")), None);
        assert_eq!(policy.declared_target_for(&prefix.join("docs/known")), None);
        assert_eq!(
            policy.resolve_supplied(&prefix.join("guide")),
            Some(prefix.join("guide.md")),
            "the supplied document takes precedence over a declared directory"
        );
        assert_eq!(policy.declared_target_for(&prefix.join("guide")), None);
        assert_eq!(
            policy.declared_target_for(&prefix.join("docs/unknown")),
            Some(prefix.join("docs/unknown.markdown"))
        );
    }
}

#[test]
fn link_target_policy_collects_all_ancestors_of_shared_directory_branches() {
    let root = std::env::current_dir().unwrap().join("workspace");
    let policy = LinkTargetPolicy::build(
        ["docs/a/x.md", "docs/a/b/y.md"],
        [PathBuf::from("docs/c/z.pdf"), PathBuf::from("docs/c/d/w.pdf")],
        [PathBuf::from("docs/c/d/empty")],
        false,
        [&root],
    );
    let expected: std::collections::HashSet<PathBuf> =
        ["", "docs", "docs/a", "docs/a/b", "docs/c", "docs/c/d", "docs/c/d/empty"]
            .into_iter()
            .flat_map(|dir| [PathBuf::from(dir), root.join(dir)])
            .collect();

    assert_eq!(*policy.supplied_dirs, expected);
    assert_eq!(policy.declared_target_for(Path::new("docs/a")), None);
    assert_eq!(
        policy.declared_target_for(Path::new("docs/c/d/empty")),
        Some(PathBuf::from("docs/c/d/empty"))
    );
}

/// A marker with nothing after it, not even a space, opens an empty list item
/// just like `- ` does, so the next line cannot underline it. Each row's
/// expectation is pulldown-cmark's: an empty item and no heading.
#[test]
fn bare_list_marker_opens_an_empty_item() {
    for content in [
        "-\n-\n",
        "-\n-\n-\n",
        "-\n--\n",
        "-\n---\n",
        "-\n===\n",
        "+\n-\n",
        "1.\n-\n",
        "1.\n---\n",
        "1.\n=\n",
        "1)\n-\n",
        "Intro\n\n-\n-\n",
        "> -\n> -\n",
        "> 1.\n> -\n",
        "# T\n\nList three outcomes:\n\n-\n-\n-\n",
        // An item starting with a blank line has its content one column past
        // the marker, so a line indented one column is outside the item.
        "# T\n\n-\n foo\n    ===\n",
        "-  \n foo\n    ===\n",
    ] {
        assert!(
            setext_headings(content, MarkdownFlavor::Standard).is_empty(),
            "{content:?}: {:?}",
            setext_headings(content, MarkdownFlavor::Standard)
        );
    }
}

/// Prose followed by a lone `-` or an underline is still a heading: a bare
/// marker opens no item under a paragraph.
#[test]
fn bare_list_marker_controls_stay_headings() {
    for (content, line, text, level, depth) in [
        ("Title\n-\n", 1, "Title", 2, 0),
        ("Title\n---\n", 1, "Title", 2, 0),
        ("Title\n===\n", 1, "Title", 1, 0),
        ("Title\n  -\n", 1, "Title", 2, 0),
        ("foo\nbar\n-\n", 2, "foo bar", 2, 0),
        ("> Title\n> -\n", 1, "Title", 2, 1),
        ("- a\n-\n\nTitle\n-\n", 4, "Title", 2, 0),
    ] {
        let found = setext_headings(content, MarkdownFlavor::Standard);
        assert_eq!(found.len(), 1, "{content:?}: {found:?}");
        assert_eq!((found[0].0, found[0].1.as_str()), (line, text), "{content:?}");
        assert_eq!((found[0].2, found[0].3), (level, depth), "{content:?}");
    }
}

/// The setext headings pulldown-cmark finds, as (level, text) pairs.
fn parser_setext_headings(content: &str) -> Vec<(u8, String)> {
    use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
    let mut found = Vec::new();
    let mut current: Option<(u8, String)> = None;
    for (event, range) in Parser::new_ext(content, Options::empty()).into_offset_iter() {
        match event {
            Event::Start(Tag::Heading { level, .. }) => current = Some((level as u8, String::new())),
            Event::Text(text) | Event::Code(text) => {
                if let Some(heading) = current.as_mut() {
                    heading.1.push_str(&text);
                }
            }
            Event::SoftBreak => {
                if let Some(heading) = current.as_mut() {
                    heading.1.push(' ');
                }
            }
            Event::End(TagEnd::Heading(_)) => {
                let heading = current.take().expect("heading start precedes its end");
                if !content[range].starts_with('#') {
                    found.push(heading);
                }
            }
            _ => {}
        }
    }
    found
}

/// Heading detection agrees with the parser on empty list items and the lines
/// that follow them, whether the following line is an underline, a marker, or
/// text.
#[test]
fn setext_headings_match_the_parser_around_empty_list_items() {
    for content in [
        "-\n-\n",
        "-\n-\n-\n",
        "-\n--\n",
        "-\n---\n",
        "-\n===\n",
        "+\n-\n",
        "*\n-\n",
        "1.\n-\n",
        "1.\n---\n",
        "1)\n-\n",
        "- \n-\n",
        "-\n- \n",
        "-  \n-  \n",
        "# T\n\n-\n foo\n    ===\n",
        "-\n foo\n ---\n",
        "-\n  foo\n  ---\n",
        "-\n  foo\n  ===\n",
        "Title\n-\n",
        "Title\n---\n",
        "Title\n===\n",
        "foo\nbar\n-\n",
        "Title\n  -\n",
        "Title\n1.\n",
        "Title\n2.\n===\n",
        "- a\n-\n\nTitle\n-\n",
        "> -\n> -\n",
        "> Title\n> -\n",
        "> -\n>   foo\n>   ---\n",
        "- a\n  -\n  -\n",
    ] {
        let mut ours: Vec<(u8, String)> = setext_headings(content, MarkdownFlavor::Standard)
            .into_iter()
            .map(|(_, text, level, _)| (level, text))
            .collect();
        let mut theirs = parser_setext_headings(content);
        ours.sort();
        theirs.sort();
        assert_eq!(ours, theirs, "{content:?}");
    }
}

/// The container each heading sits in according to pulldown-cmark, keyed by the
/// line the heading starts on: `Outside` when no list item holds it, the
/// innermost item's content column otherwise, and `Unknown` when a blockquote or
/// a footnote definition is open around it.
fn parser_heading_containers(content: &str) -> Vec<(usize, HeadingContainer)> {
    use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
    let line_of = |offset: usize| content[..offset].matches('\n').count();
    // The absolute visual column the content of the item starting at `offset`
    // begins at. Five or more columns of whitespace after the marker, or none
    // before the end of the line, put it one column past the marker.
    let item_content_col = |offset: usize| {
        let line_start = content[..offset].rfind('\n').map_or(0, |at| at + 1);
        let line = content[line_start..].split('\n').next().unwrap_or("");
        let start = offset - line_start;
        let marker_len = line[start..]
            .find(|c: char| !c.is_ascii_digit())
            .map_or(1, |digits| digits + 1);
        let marker_end = start + marker_len;
        let marker_end_col = column_at(line, marker_end);
        let text = line[marker_end..].trim_start_matches([' ', '\t']);
        if text.is_empty() {
            return marker_end_col + 1;
        }
        let text_col = column_at(line, line.len() - text.len());
        if text_col - marker_end_col > 4 {
            marker_end_col + 1
        } else {
            text_col
        }
    };
    let mut stack: Vec<Option<usize>> = Vec::new();
    let mut found = Vec::new();
    for (event, range) in Parser::new_ext(content, Options::empty()).into_offset_iter() {
        match event {
            Event::Start(Tag::Item) => stack.push(Some(item_content_col(range.start))),
            Event::Start(Tag::BlockQuote(_) | Tag::FootnoteDefinition(_)) => stack.push(None),
            Event::End(TagEnd::Item | TagEnd::BlockQuote(_) | TagEnd::FootnoteDefinition) => {
                stack.pop();
            }
            Event::Start(Tag::Heading { .. }) => {
                let container = if stack.iter().any(Option::is_none) {
                    HeadingContainer::Unknown
                } else {
                    match stack.last() {
                        Some(Some(content_col)) => HeadingContainer::Item {
                            content_col: *content_col,
                        },
                        _ => HeadingContainer::Outside,
                    }
                };
                found.push((line_of(range.start), container));
            }
            _ => {}
        }
    }
    found
}

/// The container recorded for every line of each heading rumdl found, as
/// (first line, last line, container), 0-indexed.
fn recorded_heading_containers(ctx: &LintContext) -> Vec<(usize, usize, HeadingContainer)> {
    ctx.lines
        .iter()
        .enumerate()
        .filter_map(|(last, line)| {
            let heading = line.heading.as_deref()?;
            let first = last + 1 - heading.text_lines;
            let spans_underline = usize::from(heading.style != HeadingStyle::ATX);
            let container = ctx.heading_container(first + 1);
            for covered in first..=last + spans_underline {
                assert_eq!(
                    ctx.heading_container(covered + 1),
                    container,
                    "line {covered} of the heading on line {first} records another container"
                );
            }
            Some((first, last, container))
        })
        .collect()
}

/// Where the heading container pass may only decline: containers it does not
/// model.
const CONTAINER_ROWS_THE_PASS_MAY_DECLINE: &[&str] =
    &["> - x\n>\n>   ## a\n", "- x\n\n  > ## a\n", "[^a]: note\n\n    ## a\n"];

const CONTAINER_ROWS: &[&str] = &[
    // A marker written on the line of an empty item opens an item inside it.
    "- -\n    ## a\n",
    "- -\n    a\n    ---\n",
    // Indented four columns, a thematic break or a marker continues the paragraph.
    "text\n    ---\n    - z\n===\n",
    "- x\n\n  text\n      ---\n      - z\n  ===\n",
    "1. -\n     ## a\n",
    "- - x\n\n    ## a\n",
    // Four columns past a container's edge a marker is paragraph text.
    "- x\n      - y\n        ## a\n",
    "- x\n      > y\n      ## a\n",
    "- x\n      1. y\n         ## a\n",
    "> x\n      > y\n    ## a\n",
    // A line without the quote's `>` that is not a heading continues its paragraph.
    "> x\n    ## a\n",
    "> > x\n    ## a\n",
    "> - x\n    ## a\n",
    "- > x\n      ## a\n",
    "- > x\n  ## a\n",
    "para\n    ## a\n",
    "> x\n   ## a\n",
    "> x\n    a\n    ===\n",
    "- x\n      a\n      ===\n",
    "> - x\n>   y\n    ## a\n",
    // Four columns past the content column is paragraph text or code, not a heading.
    "- x\n      ## A\n",
    "- x\n\n      ## a\n",
    "-\n        ## a\n",
    "1. x\n\n       ## a\n",
    // The three shapes an earlier owner scan got wrong.
    "- x\n\n  a\nlazy\n  ---\n",
    "-\n  -\n\n    ## a\n",
    "- x\n  - y\n\n  paragraph\n\n    ## a\n",
    // Text, lazy lines and tabs between the item and the heading.
    "- x\n  text\n    ## a\n",
    "- x\nlazy\n  ## a\n",
    "- x\n  - y\n\n    ## a\n",
    "-\tx\n\n    ## a\n",
    "-     code\n\n  ## a\n",
    "- x\n\n\t## a\n\n\ttext\n",
    "1. x\n\n  ## a\n",
    // The corpus of headings an item holds, or does not.
    "-\n  ## a\n  text\n",
    "- x\n\n  ## a\n\n  text\n",
    "- x\n  ## a\n  text\n",
    "1. x\n\n   ## a\n\n   text\n",
    "- x\n  - y\n\n    ## a\n\n    text\n",
    "- x\n\n  ## a ##\n",
    "- x\n\n  ##  a\n",
    "# T\n\n- x\n\n  ### a\n",
    "- x\n\n  ---\n\n  ## a\n",
    "-\n  a\n  ---\n  text\n",
    "- x\n\n  a\n  ===\n",
    "1. x\n\n   a\n   ---\n",
    "- x\n  - y\n\n    a\n    ---\n\n    text\n",
    "-\n  a\n  b\n  ---\n  text\n",
    "10. x\n\n    ## a\n\n    text\n",
    "-\n\n  ## a\n",
    "-\n ## a\n",
    "-\n  -\n    ## a\n",
    "-\n  -\n    -\n\n      ## a\n",
    "1.\n   ## a\n",
    "-   \n  ## a\n",
    "- x\n\n    ## a\n",
    "- x\n  - y\n\n  ## a\n",
    "- x\n  - y\n\n## a\n",
    "- x\n- y\n\n  ## a\n",
    "- x\n\nplain\n\n  ## a\n",
    "* a\n\n  b\n\n  ## c\n\n* d\n\n  ## e\n",
    "- a\n  - b\n    - c\n\n      ## d\n",
    "- x\n  - y\n\n    a\nlazy\n    ---\n",
    "1. a\n   1. b\n\n      x\n      ---\n",
    "- x\n\n  a\n\n  b\n  ---\n",
    "- x\n \n  ## a\n",
    "-\n  \n  ## a\n",
    // Controls outside any item.
    "## a\n",
    "  ## a\n",
    "a\n---\n",
    "- x\n\n## a\n",
    "- x\n\n## a\n\n  text\n",
    "1. x\n\n## a\n",
];

fn assert_heading_containers_match_the_parser(content: &str, may_decline: bool) {
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let ours = recorded_heading_containers(&ctx);
    let theirs = parser_heading_containers(content);
    if may_decline {
        // Headings in a container the pass does not model are not recorded as
        // headings at all, and answer `Unknown` by default; any it does record
        // must agree or decline.
        for (first, _, ours) in &ours {
            let expected = theirs
                .iter()
                .find(|(line, _)| line == first)
                .map(|(_, container)| container);
            assert!(
                expected == Some(ours) || *ours == HeadingContainer::Unknown,
                "{content:?}: heading on line {first}: {ours:?}, the parser says {expected:?}"
            );
        }
        for (first, _) in &theirs {
            assert_eq!(
                ctx.heading_container(first + 1),
                HeadingContainer::Unknown,
                "{content:?}"
            );
        }
        return;
    }
    assert_eq!(
        ours.iter().map(|(first, ..)| *first).collect::<Vec<_>>(),
        theirs.iter().map(|(first, _)| *first).collect::<Vec<_>>(),
        "{content:?}: the headings found differ from the parser's"
    );
    for ((first, _, ours), (_, theirs)) in ours.iter().zip(&theirs) {
        assert_eq!(ours, theirs, "{content:?}: heading on line {first}");
    }
}

/// Every heading's recorded container is the parser's, for the whole span of the
/// heading.
#[test]
fn heading_containers_match_the_parser() {
    for content in CONTAINER_ROWS {
        assert_heading_containers_match_the_parser(content, false);
    }
}

/// Where the pass does not model the container it answers `Unknown`, never a
/// wrong column.
#[test]
fn heading_containers_decline_what_the_pass_does_not_model() {
    for content in CONTAINER_ROWS_THE_PASS_MAY_DECLINE {
        assert_heading_containers_match_the_parser(content, true);
    }
}

/// The helper reads the 1-indexed line and answers for every line of a setext
/// heading, lazy text and underline included; a line that is no heading is
/// `Unknown`.
#[test]
fn heading_container_covers_every_line_of_the_heading() {
    let item = HeadingContainer::Item { content_col: 2 };
    let ctx = LintContext::new("- x\n\n  a\nlazy\n  ---\n\n  text\n", MarkdownFlavor::Standard, None);
    for line_num in 3..=5 {
        assert_eq!(ctx.heading_container(line_num), item, "line {line_num}");
    }
    assert_eq!(ctx.heading_container(1), HeadingContainer::Unknown);
    assert_eq!(ctx.heading_container(7), HeadingContainer::Unknown);
    assert_eq!(ctx.heading_container(0), HeadingContainer::Unknown);
    assert_eq!(ctx.heading_container(99), HeadingContainer::Unknown);

    let ctx = LintContext::new("- x\n\n  ## a\n\n## b\n", MarkdownFlavor::Standard, None);
    assert_eq!(ctx.heading_container(3), item);
    assert_eq!(ctx.heading_container(5), HeadingContainer::Outside);
}

/// The list items the parser opens outside any blockquote, as
/// (line, marker column, content column, starts empty), 0-indexed lines and
/// visual columns, sorted by position.
fn parser_item_columns(content: &str) -> Vec<(usize, usize, usize, bool)> {
    use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
    let mut quote_depth = 0;
    let mut found = Vec::new();
    for (event, range) in Parser::new_ext(content, Options::empty()).into_offset_iter() {
        match event {
            Event::Start(Tag::BlockQuote(_)) => quote_depth += 1,
            Event::End(TagEnd::BlockQuote(_)) => quote_depth -= 1,
            Event::Start(Tag::Item) if quote_depth == 0 => {
                let line_start = content[..range.start].rfind('\n').map_or(0, |at| at + 1);
                let line = content[line_start..].split('\n').next().unwrap_or("");
                let start = range.start - line_start;
                let start = start + (line[start..].len() - line[start..].trim_start_matches([' ', '\t']).len());
                let marker_len = match line[start..].chars().next() {
                    Some(c) if c.is_ascii_digit() => line[start..].find(|c: char| !c.is_ascii_digit()).unwrap_or(1) + 1,
                    _ => 1,
                };
                let marker_end = start + marker_len;
                let after = &line[marker_end..];
                let text = after.trim_start_matches([' ', '\t']);
                let marker_end_col = column_at(line, marker_end);
                let text_col = column_at(line, line.len() - text.len());
                let empty = text.is_empty();
                let content_col = if empty || text_col - marker_end_col > 4 {
                    marker_end_col + 1
                } else {
                    text_col
                };
                found.push((
                    content[..range.start].matches('\n').count(),
                    column_at(line, start),
                    content_col,
                    empty,
                ));
            }
            _ => {}
        }
    }
    found.sort_unstable();
    found
}

/// The items the line computation records on each line, in the same shape.
fn recorded_item_columns(ctx: &LintContext) -> Vec<(usize, usize, usize, bool)> {
    let mut found = Vec::new();
    for (index, line) in ctx.lines.iter().enumerate() {
        if let Some(item) = line.list_item.as_deref() {
            for chain in &item.commonmark_items {
                found.push((index, chain.marker_column, chain.content_column, chain.is_empty));
            }
        }
    }
    found.sort_unstable();
    found
}

const ITEM_COLUMN_ROWS: &[&str] = &[
    "- a\n",
    "* a\n",
    "+ a\n",
    "1. a\n",
    "10. a\n",
    "999999999. a\n",
    "1) a\n",
    "-\n  a\n",
    "1.\n   a\n",
    "10.\n    a\n",
    "-   \n  a\n",
    "-\tx\n",
    "1.\tx\n",
    "- \tx\n",
    "-  \tx\n",
    "-     t\n",
    "1.     t\n",
    "-    t\n",
    "- 1. x\n",
    "1. - x\n",
    "- - a\n",
    "- -\n",
    "1. -\n",
    "- 1. -\n",
    "-\t1. x\n",
    "  - a\n",
    "   - a\n",
    "- a\n  - b\n    - c\n",
    "- a\n\n  - b\n",
    "1. a\n   1. b\n",
    "- a\n\n      code\n",
    "-\n  -\n    a\n",
    "- a\n- b\n",
    "text\n- a\n",
    "text\n2. a\n",
    "- ```\n  x\n  ```\n",
    "- - ```\n    x\n    ```\n",
    "- \u{661}\u{662}. x\n",
    "-\u{a0}x\n",
    "- \u{a0}\n  a\n",
    "-  \u{a0}\n  a\n",
    "1234567890. x\n",
];

/// Every item the parser opens outside a blockquote is recorded with the
/// parser's marker column, content column and emptiness, and nothing else is.
#[test]
fn recorded_item_columns_match_the_parser() {
    for content in ITEM_COLUMN_ROWS {
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        assert_eq!(recorded_item_columns(&ctx), parser_item_columns(content), "{content:?}");
    }
}

/// Where the pass does not model the container, no columns are recorded rather
/// than guessed.
#[test]
fn item_columns_are_not_recorded_inside_a_blockquote() {
    for content in ["> - a\n", "> - a\n>   b\n"] {
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        assert!(recorded_item_columns(&ctx).is_empty(), "{content:?}");
    }
}

/// Positive control: the comparison sees a difference when the columns differ,
/// and the parser's side is not empty for the rows above.
#[test]
fn the_item_column_comparison_can_fail() {
    let ctx = LintContext::new("-\n  a\n", MarkdownFlavor::Standard, None);
    assert_eq!(recorded_item_columns(&ctx), vec![(0, 0, 2, true)]);
    assert_ne!(recorded_item_columns(&ctx), vec![(0, 0, 1, true)]);
    assert_eq!(
        parser_item_columns("- 1. x\n"),
        vec![(0, 0, 2, false), (0, 2, 5, false)]
    );
    assert_eq!(parser_item_columns("text\n"), vec![]);
}

/// Every heading pulldown-cmark finds, as `(first line index, level, text)`.
fn parser_headings(content: &str) -> Vec<(usize, u8, String)> {
    use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
    let mut found = Vec::new();
    let mut current: Option<(usize, u8, String)> = None;
    for (event, range) in Parser::new_ext(content, Options::empty()).into_offset_iter() {
        match event {
            Event::Start(Tag::Heading { level, .. }) => {
                current = Some((content[..range.start].matches('\n').count(), level as u8, String::new()));
            }
            Event::Text(text) | Event::Code(text) => {
                if let Some(heading) = current.as_mut() {
                    heading.2.push_str(&text);
                }
            }
            Event::SoftBreak => {
                if let Some(heading) = current.as_mut() {
                    heading.2.push(' ');
                }
            }
            Event::End(TagEnd::Heading(_)) => found.push(current.take().expect("heading start precedes its end")),
            _ => {}
        }
    }
    found
}

/// Documents whose heading shares its first line with a list marker, and the
/// controls next to them that are not headings.
const MARKER_LINE_ROWS: &[&str] = &[
    "- a\n  ---\n",
    "- a\n  ===\n",
    "* a\n  ---\n",
    "+ a\n  ===\n",
    "1. a\n   ---\n",
    "1) a\n   ===\n",
    "10. a\n    ---\n",
    "- - a\n    ---\n",
    "- - a\n    ===\n",
    "- a\n  b\n  ---\n",
    "- a\n  b\n  c\n  ===\n",
    "- > a\n  > ---\n",
    "> - a\n>   ---\n",
    "> - a\n>   ===\n",
    "> > - a\n> >   ---\n",
    "> - > a\n>   > ---\n",
    "> - > a\n>   > b\n>   > ===\n",
    "> > - > a\n> >   > ---\n",
    "- a\n  ---\n- b\n  ---\n",
    "- a\n  ---\n\n  text\n",
    "text\n\n- a\n  ---\n",
    "- ## a\n",
    "1. # a\n",
    "1) ### a\n",
    "- - ## a\n",
    "* ## a\n",
    "+ # a\n",
    "- > ## a\n",
    "> - ## a\n",
    "> 1. # a\n",
    "- ## a ##\n",
    "-   ## a\n",
    "- ## a\n  text\n",
    "# T\n\n- ## a\n\n  - ### b\n",
    "- a\n  ---\n  - b\n    ===\n",
    "-   a\n    ---\n",
    "- ##\ta\n",
    "- #\ta\n",
    "- a\n   ---\n",
    // Not headings: the underline is not inside the item, the hashes are not
    // an opening sequence, or the text is indented code.
    "- a\n---\n",
    "- a\n===\n",
    "- ##a\n",
    "-     ## a\n",
    "- x\n  -      ## a\n",
    "1.      ## a\n",
    "- -     ## a\n",
    "> -     ## a\n",
    "- a\n\n  ---\n",
    "1. a\n  ---\n",
    "- a\n   ---\n    b\n",
    "-\n  ## a\n",
    "-\n  a\n  ---\n",
    // Indentation written before a repeated `>` is not indentation inside the
    // quote, so it does not carry the underline into the item.
    "> - a\n  > ---\n",
    "> - a\n   > ---\n",
    "> 1. a\n   > ---\n",
    "> - a\n  > ===\n",
    "> - a\n >   ---\n",
    "> - a\n  >   ---\n",
    "> - a\n>  ---\n",
    // A numeral outside ASCII is not an ordered list marker.
    "# T\n\n\u{661}. a\n    ---\n",
    "# T\n\n\u{661}. a\n    ===\n",
];

/// A heading whose first line opens a list item is found where the parser finds
/// it, with the same level, text and first line.
#[test]
fn marker_line_headings_match_the_parser() {
    for content in MARKER_LINE_ROWS {
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let mut ours: Vec<(usize, u8, String)> = ctx
            .headings()
            .map(|h| (h.first_line_num() - 1, h.heading.level, h.heading.text.clone()))
            .collect();
        let mut theirs = parser_headings(content);
        ours.sort();
        theirs.sort();
        assert_eq!(ours, theirs, "{content:?}");
    }
}

/// `first_line_prefix_len` is everything before the heading's own syntax on its
/// first line, and the text a rule reads excludes the marker.
#[test]
fn marker_line_headings_report_where_their_syntax_starts() {
    for (content, text, prefix) in [
        ("- a\n  ---\n", "a", 2),
        // The underline sits further in than the text, so the two columns differ.
        ("- a\n   ---\n", "a", 2),
        ("1. a\n   ===\n", "a", 3),
        ("> - > a\n>   > ---\n", "a", 6),
        ("- - a\n    ---\n", "a", 4),
        ("- a\n  b\n  ---\n", "a b", 2),
        ("- > a\n  > ---\n", "a", 4),
        ("> - a\n>   ---\n", "a", 4),
        ("- ## a\n", "a", 2),
        ("1. # a\n", "a", 3),
        ("- - ## a\n", "a", 4),
        ("> - ## a\n", "a", 4),
        // Whitespace other than a space or tab belongs to the text.
        ("- \u{3000}a\n  ---\n", "a", 2),
        ("- \u{a0}a\n   ===\n", "a", 2),
        ("- \u{3000}Title\n    ---\n", "Title", 2),
        // Controls: no marker.
        ("a\n---\n", "a", 0),
        ("## a\n", "a", 0),
        ("  ## a\n", "a", 2),
        ("> ## a\n", "a", 2),
    ] {
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let headings: Vec<_> = ctx.headings().collect();
        assert_eq!(headings.len(), 1, "{content:?}");
        assert_eq!(headings[0].heading.text, text, "{content:?}");
        assert_eq!(headings[0].heading.first_line_prefix_len(), prefix, "{content:?}");
    }
}

/// A heading below another still starts its text after the list marker only,
/// whatever whitespace the text begins with.
#[test]
fn marker_line_heading_prefix_excludes_unicode_whitespace() {
    let content = "# T\n\n- \u{3000}Title\n    ---\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let heading = &ctx.headings().last().unwrap().heading;
    assert_eq!(heading.first_line_prefix_len(), 2);
    assert_eq!(heading.raw_text, "\u{3000}Title");
}

/// The underline of a setext heading whose container interleaves quotes and
/// items (`> - > a`) is located after every container marker on its line.
#[test]
fn marker_line_setext_underline_column_follows_every_container_marker() {
    let content = "> - > a\n>   > ---\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let heading = ctx.heading_on_line(1).expect("a heading");
    assert_eq!(heading.heading.marker_column, 6, "the underline starts after `>   > `");
}

/// An ATX heading on a marker line is a top-level heading when no quote is
/// open, and a quoted heading otherwise, like `> ## a`.
#[test]
fn marker_line_atx_headings_are_recorded_by_quote_depth() {
    let ctx = LintContext::new("- ## a\n", MarkdownFlavor::Standard, None);
    let heading = ctx.lines[0].heading.as_ref().expect("a heading on the marker line");
    assert_eq!((heading.level, heading.marker_column), (2, 2));

    for content in ["> - ## a\n", "- > ## a\n"] {
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        assert!(ctx.lines[0].heading.is_none(), "{content:?}");
        let headings: Vec<_> = ctx.headings().collect();
        assert_eq!(headings.len(), 1, "{content:?}");
        assert_eq!(headings[0].blockquote_depth, 1, "{content:?}");
    }
}

/// A setext heading opened by a marker line is reported at its last text line
/// with its text starting after the marker.
#[test]
fn marker_line_setext_headings_locate_their_text() {
    let content = "- a\n  b\n  ---\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let heading = ctx.heading_on_line(2).expect("recorded on the last text line");
    assert_eq!((heading.first_line_num(), heading.heading.text_lines), (1, 2));
    assert_eq!(heading.heading.content_column, 2);
    assert_eq!(heading.heading.text, "a b");
    assert_eq!(&content[heading.text_byte_range(content)], "a\n  b");

    let content = "> - a\n>   ---\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    let heading = ctx.heading_on_line(1).expect("a quoted marker-line heading");
    assert_eq!((heading.blockquote_depth, heading.heading.content_column), (1, 4));
    assert_eq!(&content[heading.text_byte_range(content)], "a");
}

/// The text of the first heading the CommonMark reference parser finds in
/// `content`.
fn pulldown_heading_text(content: &str) -> Option<String> {
    use pulldown_cmark::{Event, Parser, Tag, TagEnd};
    let mut text: Option<String> = None;
    for event in Parser::new(content) {
        match event {
            Event::Start(Tag::Heading { .. }) => text = Some(String::new()),
            Event::Text(t) | Event::Code(t) => {
                if let Some(text) = text.as_mut() {
                    text.push_str(&t);
                }
            }
            Event::End(TagEnd::Heading(_)) => return text,
            _ => {}
        }
    }
    None
}

/// CommonMark 4.2 strips only spaces and tabs from the content of an ATX heading
/// and from around its closing sequence. Any other whitespace, such as an em
/// space or a no-break space, is heading text, and a `#` run set off by one is
/// not a closing sequence. Each row's expectation is pulldown-cmark's.
#[test]
fn atx_heading_text_is_stripped_of_spaces_and_tabs_only() {
    for (content, raw, closing) in [
        ("# a\u{2003}\n", "a\u{2003}", ""),
        ("# \u{2003}a\n", "\u{2003}a", ""),
        ("# \u{2003}\n", "\u{2003}", ""),
        ("# a\u{a0}\n", "a\u{a0}", ""),
        ("# a\u{3000}b\u{3000}\n", "a\u{3000}b\u{3000}", ""),
        // A `#` run behind other whitespace, or followed by it, is text.
        ("# a #\u{2003}\n", "a #\u{2003}", ""),
        ("# a\u{2003}#\n", "a\u{2003}#", ""),
        ("# a \u{2003}#\n", "a \u{2003}#", ""),
        ("# a\u{a0}##\n", "a\u{a0}##", ""),
        // Spaces and tabs around a real closing sequence are stripped, and other
        // whitespace inside the content stays.
        ("# a\u{2003} #\n", "a\u{2003}", "#"),
        ("# a\u{2003}\t##\t\n", "a\u{2003}", "##"),
        ("# a\t#\n", "a", "#"),
        ("# a #\t\n", "a", "#"),
        ("# a ####### \n", "a", "#######"),
        ("#\ta\n", "a", ""),
        ("# a  \n", "a", ""),
        // The same inside a blockquote and a list item.
        ("> # a\u{2003}\n", "a\u{2003}", ""),
        ("> # a\u{2003}#\n", "a\u{2003}#", ""),
        ("> # a\u{2003} #\n", "a\u{2003}", "#"),
        ("> # a #\u{2003}\n", "a #\u{2003}", ""),
        ("> # \u{2003}\n", "\u{2003}", ""),
        ("- # a\u{2003}\n", "a\u{2003}", ""),
        ("- # a\u{2003}#\n", "a\u{2003}#", ""),
        ("- # a\u{2003} #\n", "a\u{2003}", "#"),
    ] {
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let headings: Vec<_> = ctx.headings().collect();
        assert_eq!(headings.len(), 1, "{content:?}");
        let heading = headings[0].heading;
        assert_eq!(heading.raw_text, raw, "{content:?}: raw_text");
        assert_eq!(heading.closing_sequence, closing, "{content:?}: closing sequence");
        assert_eq!(heading.has_closing_sequence, !closing.is_empty(), "{content:?}");
        // pulldown-cmark reads a tab beside a closing sequence as text, against
        // CommonMark 4.2 and the C reference implementation, which both accept
        // it (the expectations of those rows were taken from cmark).
        if closing.is_empty() || !content.contains('\t') {
            assert_eq!(
                pulldown_heading_text(content).as_deref(),
                Some(heading.raw_text.as_str()),
                "{content:?}: the reference parser's heading text"
            );
        }
    }
}

#[test]
fn test_indented_lazy_line_in_a_blockquote_is_not_a_horizontal_rule() {
    // Four or more columns past the marker, a line after a paragraph is
    // continuation text.
    for content in [
        "> o\n>     ---\n",
        "> o\n>     ***\n",
        "> o\n>     ___\n",
        "> o\n>     - - -\n",
        ">o\n>     ***\n",
        "> o\n>\t\t***\n",
        "> > o\n> >     ***\n",
        "> - a\n>       ***\n",
        "- > o\n  >     ***\n",
        "> o\n>     |a|b|\n>     |-|-|\n>     ---\n",
        // A delimiter row indented that far opens no table, so the paragraph
        // holding the header row runs on through it.
        "> |a|b|\n>     |-|-|\n>     ---\n",
    ] {
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        assert_eq!(horizontal_rule_line(&ctx), None, "{content:?}");
    }
}

#[test]
fn test_horizontal_rule_in_a_blockquote_is_still_found() {
    for (content, line) in [
        ("> ---\n", 1),
        ("> o\n>\n> ---\n", 3),
        ("> o\n>\n>   ---\n", 3),
        ("> > o\n> >\n> > ***\n", 3),
        ("> o\n>\n> ***\n> b\n", 3),
        ("> - a\n>\n>   ***\n", 3),
        ("> o\n> ***\n", 2),
    ] {
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        assert_eq!(horizontal_rule_line(&ctx), Some(line), "{content:?}");
    }
    // Indented code in a quote is not a break either.
    let ctx = LintContext::new("> o\n>\n>     ---\n", MarkdownFlavor::Standard, None);
    assert_eq!(horizontal_rule_line(&ctx), None);
}

fn table_header_lines(content: &str) -> Vec<usize> {
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    ctx.table_blocks.iter().map(|b| b.header_line + 1).collect()
}

#[test]
fn test_indented_lazy_rows_in_a_blockquote_are_not_a_table() {
    for content in [
        "> o\n>     |a|b|\n>     |-|-|\n",
        "> o\n>     |a|b|\n>     |-|-|\n>     |1|2|\n",
        ">o\n>     |a|b|\n>     |-|-|\n",
        "> o\n>\t\t|a|b|\n>\t\t|-|-|\n",
        "> > o\n> >     |a|b|\n> >     |-|-|\n",
        "> - a\n>       |a|b|\n>       |-|-|\n",
        "- > o\n  >     |a|b|\n  >     |-|-|\n",
        // A delimiter row that is lazy text completes no header row.
        "> o\n> |a|b|\n>     |-|-|\n",
    ] {
        assert!(table_header_lines(content).is_empty(), "{content:?}");
    }
}

#[test]
fn test_tables_in_a_blockquote_are_still_found() {
    assert_eq!(table_header_lines("> |a|b|\n> |-|-|\n"), vec![1]);
    assert_eq!(table_header_lines("> intro\n> |a|b|\n> |-|-|\n> |1|2|\n"), vec![2]);
    assert_eq!(table_header_lines("> > |a|b|\n> > |-|-|\n"), vec![1]);
    assert_eq!(table_header_lines("> - |a|b|\n>   |-|-|\n"), vec![1]);
    // A real table after lazy rows that looked like one.
    assert_eq!(
        table_header_lines("> o\n>     |a|b|\n>     |-|-|\n> |c|d|\n> |-|-|\n"),
        vec![4]
    );
    // Written with a tab after the marker, the first row is two columns in.
    assert_eq!(table_header_lines("> o\n>\t|a|b|\n>\t|-|-|\n"), vec![2]);
}

#[test]
fn test_indented_header_row_after_a_link_definition_is_still_a_table() {
    // The definitions a paragraph opens with are not its text, so a row indented
    // after them starts the paragraph that follows and may head a table.
    assert_eq!(
        table_header_lines("> [a]: /url\n>     |a|b|\n> |-|-|\n> |x|y|\n"),
        vec![2]
    );
    assert_eq!(table_header_lines("[a]: /url\n    |a|b|\n|-|-|\n|x|y|\n"), vec![2]);
    assert_eq!(
        table_header_lines("> [a]: /url\n> [b]: /url\n>     |a|b|\n> |-|-|\n"),
        vec![3]
    );
    // Once a line of real text sits between, the row is that paragraph's text.
    assert!(table_header_lines("> [a]: /url\n> o\n>     |a|b|\n>     |-|-|\n").is_empty());
}

#[test]
fn test_indented_text_after_a_link_definition_is_still_text() {
    // Only a table's header row starts the paragraph after the definitions; any
    // other shape written that far in stays text the paragraph continues.
    for content in ["[a]: /url\n    # foo\ntext\n", "> [a]: /url\n>     # foo\n> text\n"] {
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        assert!(ctx.lines[1].heading.is_none(), "{content:?}");
    }
    for content in ["[a]: /url\n    ---\n", "> [a]: /url\n>     ---\n"] {
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        assert!(!ctx.lines[1].is_horizontal_rule, "{content:?}");
    }
}

#[test]
fn test_indented_row_after_pipe_definitions_is_still_a_table() {
    assert_eq!(
        table_header_lines("> [a]: /url\n>     [b]: /u|rl\n>     |a|b|\n> |-|-|\n"),
        vec![3]
    );
}

#[test]
fn test_indented_row_after_many_pipe_definitions_is_still_a_table() {
    let content = format!("> [a]: /url\n{}>     |a|b|\n> |-|-|\n", ">     [b]: /u|rl\n".repeat(40));
    assert_eq!(table_header_lines(&content), vec![42]);
}

#[test]
fn test_indented_row_after_a_definition_title_line_is_still_a_table() {
    for title in ["\"title|x\"", "'title|x'", "(title|x)"] {
        for (quote, indent) in [("> ", "    "), ("", "    ")] {
            let content =
                format!("{quote}[a]: /url\n{quote}{indent}{title}\n{quote}{indent}|a|b|\n{quote}|-|-|\n{quote}|x|y|\n");
            assert_eq!(table_header_lines(&content), vec![3], "{content:?}");
        }
    }
}

#[test]
fn test_mdx_indented_delimiter_row_still_opens_a_table() {
    // MDX has no indented code, so the delimiter row is a row however far in.
    let ctx = LintContext::new("# Heading\n\n|a|b|\n    |-|-|\n===\n", MarkdownFlavor::MDX, None);
    assert!(ctx.lines[2..].iter().all(|line| line.heading.is_none()));
}

#[test]
fn test_indented_row_after_a_multiline_definition_title_is_still_a_table() {
    for content in [
        "> [a]: /url\n>     \"title|x\n>     end|x\"\n>     |a|b|\n> |-|-|\n> |x|y|\n",
        "[a]: /url\n    'title|x\n    end|x'\n    |a|b|\n|-|-|\n|x|y|\n",
    ] {
        assert_eq!(table_header_lines(content), vec![4], "{content:?}");
    }
}

#[test]
fn test_mdx_indented_lines_open_the_blocks_they_read_as() {
    // MDX has no indented code, so indentation does not make the line text.
    let ctx = LintContext::new("> o\n>     ***\n> after\n", MarkdownFlavor::MDX, None);
    assert!(ctx.lines[1].is_horizontal_rule);
    let ctx = LintContext::new("> o\n>     |a|b|\n>     |-|-|\n", MarkdownFlavor::MDX, None);
    assert_eq!(ctx.table_blocks.len(), 1);
}

#[test]
fn test_mdg_pipe_rows_keep_their_gherkin_indentation() {
    // Gherkin tables sit under a step line at any indentation, which markdown
    // would take for the step's continuation text.
    let source = "Feature: Tables\n  Scenario: Values\n    Given rows\n      | A | B |\n      | --- | --- |\n";
    let ctx = LintContext::new(source, MarkdownFlavor::MDG, None);
    assert_eq!(
        ctx.table_blocks.iter().map(|b| b.header_line + 1).collect::<Vec<_>>(),
        vec![4]
    );
    // A blockquote is plain markdown in every flavor.
    let ctx = LintContext::new("> o\n>     |a|b|\n>     |-|-|\n", MarkdownFlavor::MDG, None);
    assert!(ctx.table_blocks.is_empty());
}

/// Writes the lines at top level, inside a blockquote and inside a list item,
/// each keeping its line number.
fn container_variants(lines: &[String]) -> Vec<(&'static str, String)> {
    let top = lines.join("\n") + "\n";
    let mut quote = String::new();
    let mut item = String::new();
    for (i, line) in lines.iter().enumerate() {
        quote.push_str(&format!("> {line}\n"));
        item.push_str(&format!("{}{line}\n", if i == 0 { "- " } else { "  " }));
    }
    vec![("top", top), ("quote", quote), ("item", item)]
}

fn definition_then_table(definition: Vec<String>) -> Vec<String> {
    let header = definition.len() + 1;
    let mut lines = definition;
    lines.extend(["    |a|b|", "|-|-|", "|x|y|"].map(String::from));
    assert_eq!(lines.len(), header + 2);
    lines
}

#[test]
fn test_definition_with_a_very_long_title_does_not_hide_the_table_below_it() {
    // The title runs over far more lines than any fixed read could cover, and
    // every one of them holds a pipe.
    for (open, close) in [("\"", "\""), ("'", "'"), ("(", ")")] {
        let mut definition = vec!["[a]: /url".to_string(), format!("    {open}t|0")];
        definition.extend((0..200).map(|i| format!("    x|{i}")));
        definition.push(format!("    end{close}"));
        let header = definition.len() + 1;
        for (place, content) in container_variants(&definition_then_table(definition)) {
            assert_eq!(
                table_header_lines(&content),
                vec![header],
                "{place} {open}: a title of 200 lines"
            );
        }
    }
}

/// `raw_text` keeps the whitespace around the content, but the display fields
/// every comparison and anchor reads stay trimmed of it.
#[test]
fn atx_display_text_ignores_the_unicode_whitespace_raw_text_keeps() {
    for content in [
        "# a\u{2003}\n",
        "# \u{2003}a\n",
        "> # a\u{2003}\n",
        "- # \u{2003}a\u{2003}\n",
    ] {
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let heading = ctx.headings().next().unwrap().heading;
        assert_eq!(heading.text, "a", "{content:?}");
        assert_eq!(heading.slug_text, "a", "{content:?}");
    }
    let ctx = LintContext::new("# a\u{a0}b\n", MarkdownFlavor::Standard, None);
    assert_eq!(ctx.headings().next().unwrap().heading.text, "a\u{a0}b");
}

#[test]
fn test_definition_title_on_its_own_line_does_not_hide_the_table_below_it() {
    for (open, close) in [("\"", "\""), ("'", "'"), ("(", ")")] {
        let definition = vec!["[a]: /url".to_string(), format!("    {open}title|x{close}")];
        let header = definition.len() + 1;
        for (place, content) in container_variants(&definition_then_table(definition)) {
            assert_eq!(
                table_header_lines(&content),
                vec![header],
                "{place} {open}: {content:?}"
            );
        }
    }
}

#[test]
fn test_indented_rows_after_a_definition_and_text_are_not_a_table() {
    // The text between them is paragraph text, so the indented rows continue it.
    let definition = ["[a]: /url", "    \"title|x\"", "foo", "    |a|b|", "    |-|-|"].map(String::from);
    for (place, content) in container_variants(&definition) {
        assert!(table_header_lines(&content).is_empty(), "{place}: {content:?}");
    }
    // A definition that has ended leaves the table below it a table.
    for (place, content) in container_variants(&["[a]: /url".to_string(), "|a|b|".into(), "|-|-|".into()]) {
        assert_eq!(table_header_lines(&content), vec![2], "{place}: {content:?}");
    }
}

#[test]
fn test_mdx_definition_extents_decide_indented_rows() {
    // MDX reads its own definitions, whose long title holds pipes.
    let mut definition = vec!["[a]: /url".to_string(), "    \"t|0".to_string()];
    definition.extend((0..200).map(|i| format!("    x|{i}")));
    definition.push("    end\"".to_string());
    let header = definition.len() + 1;
    for (place, content) in container_variants(&definition_then_table(definition)) {
        let ctx = LintContext::new(&content, MarkdownFlavor::MDX, None);
        let headers: Vec<usize> = ctx.table_blocks.iter().map(|b| b.header_line + 1).collect();
        assert_eq!(headers, vec![header], "{place}: {content:?}");
    }
    // MDX has no indented code, so an indented delimiter row still completes
    // the header row above it.
    for (place, content) in container_variants(&["|a|b|".to_string(), "    |-|-|".into(), "|x|y|".into()]) {
        let ctx = LintContext::new(&content, MarkdownFlavor::MDX, None);
        assert_eq!(ctx.table_blocks.len(), 1, "{place}: {content:?}");
    }
}

#[test]
fn test_definition_extents_linear_complexity() {
    fn document(definitions: usize) -> String {
        let mut content = String::new();
        for i in 0..definitions {
            content.push_str(&format!("[d{i}]: /u\n    \"t|a\n    b|c\n    d|e\"\n"));
        }
        content + "    |a|b|\n|-|-|\n|x|y|\n"
    }
    let time = |definitions: usize| {
        let content = document(definitions);
        let start = std::time::Instant::now();
        let ctx = LintContext::new(&content, MarkdownFlavor::Standard, None);
        assert_eq!(ctx.table_blocks.len(), 1);
        start.elapsed().as_secs_f64()
    };
    let small = (0..3).map(|_| time(1000)).fold(f64::MAX, f64::min);
    let large = (0..3).map(|_| time(4000)).fold(f64::MAX, f64::min);
    // Four times the input takes about four times as long; a quadratic read
    // would take sixteen.
    assert!(large < small * 10.0 + 0.05, "1000: {small:.3}s, 4000: {large:.3}s");
}

#[test]
fn test_definitions_sharing_a_label_all_count_as_definitions() {
    // Only the first definition of a label is kept as a reference, but every one
    // of them is read out of the paragraph, however long its title.
    let mut definition = vec![
        "[a]: /first".to_string(),
        "[a]: /url".to_string(),
        "    \"t|0".to_string(),
    ];
    definition.extend((0..100).map(|i| format!("    x|{i}")));
    definition.push("    end\"".to_string());
    let header = definition.len() + 1;
    for (place, content) in container_variants(&definition_then_table(definition)) {
        assert_eq!(table_header_lines(&content), vec![header], "{place}: a repeated label");
    }
}

#[test]
fn rendered_link_range_index_matches_exhaustive_containment() {
    let mut ctx = LintContext::new("[link](target.md)", MarkdownFlavor::Standard, None);
    let template = ctx.links()[0].clone();
    ctx.links = [(0, 40), (5, 20), (15, 50), (40, 60)]
        .into_iter()
        .map(|(start, end)| {
            let mut link = template.clone();
            link.byte_offset = start;
            link.byte_end = end;
            link
        })
        .collect();
    for start in 0..=65 {
        for end in start..=65 {
            let expected = ctx
                .links()
                .iter()
                .any(|link| start >= link.byte_offset && end <= link.byte_end);
            assert_eq!(ctx.is_range_in_rendered_link(&(start..end)), expected, "{start}..{end}");
        }
    }

    let ctx = LintContext::new("[undefined][reference]", MarkdownFlavor::Standard, None);
    assert!(!ctx.is_range_in_rendered_link(&(0..0)));
    assert!(!ctx.is_range_in_rendered_link(&(0..5)));
}

/// CommonMark 4.3: a setext underline may be indented up to three spaces and
/// followed by spaces or tabs, and nothing else. Any other whitespace character
/// makes the line paragraph text.
#[test]
fn setext_underline_content_trims_only_ascii_space_and_tab() {
    for ok in [
        "---", "--- ", "---\t", " ---", "   ---", "===  ", "=", "-", "---\r", "\t===",
    ] {
        assert!(is_setext_underline_content(ok), "{ok:?} is an underline");
    }
    for bad in [
        "---\u{2003}",
        "\u{2003}---",
        "===\u{a0}",
        "\u{a0}===",
        "---\u{3000}",
        "---\u{2009}",
        "---\u{c}",
        "---\u{85}",
        "\r---",
        "--- -",
        "= = =",
        "-=",
        "",
        " ",
    ] {
        assert!(!is_setext_underline_content(bad), "{bad:?} is not an underline");
    }
}

/// A Unicode-whitespace line under a paragraph does not turn it into a heading.
#[test]
fn unicode_whitespace_around_an_underline_makes_no_heading() {
    for ws in ['\u{2003}', '\u{a0}', '\u{3000}', '\u{2009}'] {
        for marker in ["---", "==="] {
            for underline in [format!("{marker}{ws}"), format!("{ws}{marker}")] {
                for prefix in ["", "- ", "> "] {
                    let pad = if prefix == "- " { "  " } else { prefix };
                    let content = format!("{prefix}Title\n{pad}{underline}\n");
                    let ctx = LintContext::new(&content, crate::config::MarkdownFlavor::Standard, None);
                    assert!(
                        ctx.lines
                            .iter()
                            .all(|l| l.heading.is_none() && !l.is_setext_heading_text),
                        "{content:?} must not contain a heading"
                    );
                }
            }
        }
    }
    // Controls: ASCII space and tab after the run keep the heading.
    for underline in ["---  ", "---\t", "===  ", "   ==="] {
        let content = format!("Title\n{underline}\n");
        let ctx = LintContext::new(&content, crate::config::MarkdownFlavor::Standard, None);
        assert!(ctx.lines[0].is_setext_heading_text, "{content:?} is a heading");
    }
}

#[test]
fn horizontal_rule_line_trims_only_ascii_space_tab_and_cr() {
    assert!(is_horizontal_rule_line("---"));
    assert!(is_horizontal_rule_line("--- \t\r"));
    assert!(is_horizontal_rule_line("  ---"));
    assert!(!is_horizontal_rule_line("---\u{2003}"));
    assert!(!is_horizontal_rule_line("\u{a0}---"));
    assert!(!is_horizontal_rule_line("***\u{3000}"));
}

/// The line of the only thematic break in `content`, read under the standard flavor.
fn rule_line_of(content: &str) -> Option<usize> {
    horizontal_rule_line(&LintContext::new(content, MarkdownFlavor::Standard, None))
}

#[test]
fn test_tag_alone_on_a_line_does_not_end_the_paragraph_above_it() {
    // A complete tag of an element outside CommonMark's type-6 list opens an HTML
    // block only where no paragraph runs into it, so under one it is a line of
    // that paragraph's text and the indented run below it is text as well.
    for content in [
        "> o\n> <audio>\n>     ***\n",
        "> o\n> <video src=\"x\">\n>     ***\n",
        "> o\n> </audio>\n>     ***\n",
        "> o\n> <audio/>\n>     ***\n",
        "> o\n> </pre>\n>     ***\n",
        "> o\n> </script>\n>     ***\n",
        "> o\n> </style>\n>     ***\n",
        "> o\n> </textarea>\n>     ***\n",
        "> o\n> <span>\n>     ***\n",
        "> > o\n> > <audio>\n> >     ***\n",
        "> - o\n>   <audio>\n>       ***\n",
        "- > o\n  > <audio>\n  >     ***\n",
        "- o\n  <audio>\n      ***\n",
        "o\n<audio>\n    ***\n",
    ] {
        assert_eq!(rule_line_of(content), None, "{content:?}");
    }
}

#[test]
fn test_tag_alone_on_a_line_opens_a_block_where_no_paragraph_runs_into_it() {
    // With no paragraph above it the same tag starts an HTML block, which holds
    // the run below it as raw HTML up to the next blank line.
    for content in [
        "> <audio>\n>     ***\n",
        "> <audio>\n> ***\n",
        "> <span>\n>     ***\n",
        "- <audio>\n  ***\n",
        "> <audio>\n>\n> o\n> <audio>\n>     ***\n",
    ] {
        assert_eq!(rule_line_of(content), None, "{content:?}");
    }
    // The block ends at the blank line, so a run after it is a break again.
    assert_eq!(rule_line_of("> <audio>\n>\n> ***\n"), Some(3));
}

#[test]
fn test_break_below_a_block_level_tag_in_a_container_is_raw_html() {
    // A type-6 tag interrupts the paragraph above it and starts a block whose
    // lines are raw HTML, whatever container the tag sits in.
    for content in [
        "> <div>\n>     ***\n",
        "> <div>\n> ***\n",
        "> o\n> <div>\n>     ***\n",
        "> o\n> <div>\n> ***\n",
        "- <div>\n  ***\n",
        "1. <div>\n   x\n   ***\n",
        "> - <div>\n>   ***\n",
        "> > <div>\n> > ***\n",
        "> <pre>\n> ***\n> </pre>\n",
        "> <pre>\n>\n> ***\n> </pre>\n",
        "> <script>\n> ***\n",
        "- o\n  <div>\n  ***\n",
    ] {
        assert_eq!(rule_line_of(content), None, "{content:?}");
    }
    // Controls: the block ends at a blank line, and a break after it is a break.
    assert_eq!(rule_line_of("> <div>\n>\n> ***\n"), Some(3));
    assert_eq!(rule_line_of("- <div>\n\n  ***\n"), Some(3));
    assert_eq!(rule_line_of("> <div>\n> x\n>\n> ***\n"), Some(4));
    // And so is a break that interrupts a paragraph holding a tag as inline text.
    assert_eq!(rule_line_of("> o\n> <audio>\n> ***\n"), Some(3));
    assert_eq!(rule_line_of("> o\n> <audio>\n>   ***\n"), Some(3));
}

#[test]
fn test_indented_run_in_a_quoted_footnote_continues_its_paragraph() {
    // The body of a footnote definition is indented four columns past its label,
    // so a run indented four more under the paragraph it opens is paragraph text.
    for content in [
        "> [^a]: o\n>         ***\n\nref[^a]\n",
        "> [^a]: o\n>          ***\n\nref[^a]\n",
        "> > [^a]: o\n> >         ***\n\nref[^a]\n",
        "> [^a]: o\n>         ---\n\nref[^a]\n",
    ] {
        assert_eq!(rule_line_of(content), None, "{content:?}");
    }
    // A marker that far in opens no item, so the run below it is still that paragraph.
    for content in [
        "> [^a]: o\n>         - x\n>           ***\n>           y\n\nref[^a]\n",
        "> > [^a]: o\n> >         - x\n> >           ***\n\nref[^a]\n",
    ] {
        assert_eq!(rule_line_of(content), None, "{content:?}");
    }
    // An item opened beside the label has its edge two columns past the body's, however
    // wide the label is, so text two columns further in is a continuation.
    assert_eq!(rule_line_of("> [^a]: - o\n>           ***\n\nref[^a]\n"), None);
    assert_eq!(rule_line_of("> [^a]:   - o\n>           ***\n\nref[^a]\n"), None);
    assert_eq!(rule_line_of("> [^a]: 1. o\n>            ***\n\nref[^a]\n"), None);
    assert_eq!(rule_line_of("> [^a]: - o\n>          ***\n\nref[^a]\n"), Some(2));
    assert_eq!(rule_line_of("> [^a]: 1. o\n>           ***\n\nref[^a]\n"), Some(2));
    // Leaving out the markers of the quotes around the footnote does not end its paragraph.
    assert_eq!(rule_line_of("> > [^a]: o\n>     ***\n\nref[^a]\n"), None);
    assert_eq!(rule_line_of("> [^a]:    > o\n>     >     ***\n\nref[^a]\n"), None);
    assert_eq!(rule_line_of("> [^a]:    > o\n>     > ***\n\nref[^a]\n"), Some(2));
    // Tab stops after the label count from the body's edge, not from the label's width.
    assert_eq!(
        rule_line_of("> [^abcd]: -\to\n>             ***\n>             tail\n\nref[^abcd]\n"),
        None
    );
    assert_eq!(rule_line_of("> [^a]: 1.\to\n>             ***\n\nref[^a]\n"), None);
    assert_eq!(
        rule_line_of("> [^a\\]b]: o\n>         ***\n>         tail\n\nref[^a\\]b]\n"),
        None
    );
    assert_eq!(rule_line_of("> [^a\\\\]: o\n>         ***\n\nref[^a\\\\]\n"), None);
    // A lazy line indented with a tab (four or more columns) is text however it reads.
    assert_eq!(rule_line_of("> [^a]: o\n \t***\n\nref[^a]\n"), None);
    assert_eq!(rule_line_of("> o\n \t***\n"), None);
    assert_eq!(rule_line_of("> o\n\n  ***\n"), Some(3));
    // Control: four columns in, the marker opens an item and the run under it is a break.
    assert_eq!(rule_line_of("> [^a]: o\n>     - x\n>       ***\n\nref[^a]\n"), Some(3));
    // Controls: indented four columns it is a break inside the footnote, and with
    // no paragraph above it, or a blank line, the indentation reads as code or a break.
    assert_eq!(rule_line_of("> [^a]: o\n>     ***\n\nref[^a]\n"), Some(2));
    assert_eq!(rule_line_of("> > [^a]: o\n> >     ***\n\nref[^a]\n"), Some(2));
    assert_eq!(rule_line_of("> [^a]: o\n>\n>     ***\n\nref[^a]\n"), Some(3));
    assert_eq!(rule_line_of("> [^a]: o\n> ***\n\nref[^a]\n"), Some(2));
}

#[test]
fn test_indented_code_in_a_quoted_footnote_holds_no_rule() {
    // After a blank line the footnote body goes on, and a run indented four
    // columns past its edge is indented code with the line below it.
    for content in [
        "> [^a]: o\n>\n>         ***\n>         y\n\nref[^a]\n",
        "> [^a]: o\n>\n>         ***\n\nref[^a]\n",
        "> > [^a]: o\n> >\n> >         ---\n> >         y\n\nref[^a]\n",
        "> [^a]: o\n>\n>         * * *\n\nref[^a]\n",
    ] {
        assert_eq!(rule_line_of(content), None, "{content:?}");
    }
    // Control: four columns past the label's edge is a break in the footnote.
    assert_eq!(rule_line_of("> [^a]: o\n>\n>     ***\n\nref[^a]\n"), Some(3));
}

/// The body of a footnote is indented four columns, so its text looks like code and
/// its indented code stands four columns further in. The MDX tree has no indented code.
#[test]
fn code_in_a_footnote_is_code_and_its_text_is_not() {
    let every = [
        MarkdownFlavor::Standard,
        MarkdownFlavor::MkDocs,
        MarkdownFlavor::MDX,
        MarkdownFlavor::Pandoc,
        MarkdownFlavor::Quarto,
        MarkdownFlavor::Obsidian,
        MarkdownFlavor::Kramdown,
        MarkdownFlavor::AzureDevOps,
        MarkdownFlavor::MyST,
        MarkdownFlavor::Hugo,
        MarkdownFlavor::MDG,
        MarkdownFlavor::GhAw,
    ];
    // Each case: the document, and its lines that are code, from 0.
    let cases: [(&str, &[usize]); 9] = [
        ("ref[^a]\n\n[^a]: o\n\n        code\n\n    text\n", &[4]),
        (
            "ref[^a]\n\n[^a]: o\n\n    text\n\n        code\n\n        code\n",
            &[6, 7, 8],
        ),
        ("ref[^a]\n\n[^a]: o\n\n\tcode or text\n\n\t\tcode\n\n\ttext\n", &[6]),
        // Code that opens the footnote, and code that ends the document.
        ("ref[^a]\n\n[^a]:\n\n        code", &[4]),
        ("> ref[^a]\n>\n> [^a]: o\n>\n>         code\n>\n>     text\n", &[4]),
        (
            "ref[^a]\n\n[^a]: o\n\n    > q\n    >\n    >     code\n    > text\n",
            &[6],
        ),
        ("ref[^a]\n\n[^a]: o\n\n    - i\n\n          code\n\n      text\n", &[6]),
        // A paragraph goes on over any indentation.
        ("ref[^a]\n\n[^a]: o\n        text\n", &[]),
        // After the footnote.
        ("ref[^a]\n\n[^a]: o\n\n        code\n\ntext\n\n    code\n", &[4, 8]),
    ];
    let code_lines = |content: &str, flavor| -> Vec<usize> {
        let ctx = LintContext::new(content, flavor, None);
        let marked: Vec<_> = (0..ctx.lines.len())
            .filter(|&line| ctx.lines[line].in_code_block)
            .collect();
        // The ranges say the same as the lines.
        for (line, info) in ctx.lines.iter().enumerate() {
            let text = info.content(content).trim_end();
            if text.trim_start_matches(['>', ' ']).is_empty() {
                continue;
            }
            let last = info.byte_offset + text.len() - 1;
            let in_range = ctx.code_blocks.iter().any(|&(start, end)| (start..end).contains(&last));
            assert_eq!(in_range, info.in_code_block, "{flavor:?} line {line}: {content:?}");
        }
        marked
    };
    for flavor in every {
        for (content, expected) in cases {
            let expected = if flavor == MarkdownFlavor::MDX { &[] } else { expected };
            assert_eq!(code_lines(content, flavor), expected, "{flavor:?}: {content:?}");
            let below_front_matter = format!("---\ntitle: A\n---\n{content}");
            let expected: Vec<_> = expected.iter().map(|line| line + 3).collect();
            assert_eq!(
                code_lines(&below_front_matter, flavor),
                expected,
                "{flavor:?}: {below_front_matter:?}"
            );
        }
        // A fence says that it is code in every flavor.
        let fenced = "ref[^a]\n\n[^a]: o\n\n    ```sh\n    code\n    ```\n\n    text\n";
        assert_eq!(code_lines(fenced, flavor), [4, 5, 6], "{flavor:?}");
    }
    // The text of an admonition in a footnote is as far in as the code of the footnote.
    let admonition = "ref[^a]\n\n[^a]: o\n\n    !!! note\n        text\n\n            code\n";
    assert_eq!(code_lines(admonition, MarkdownFlavor::MkDocs), [7]);
    // MDX has no indented code either where its own parser cannot read the document.
    let braces = "ref[^a]\n\n[^a]: o\n\n        text\n\ntext {#}\n";
    assert_eq!(code_lines(braces, MarkdownFlavor::MDX), [0; 0]);
}

/// A footnote whose first line holds code is defined on that line all the same, for the
/// rules that compare the definitions with the references.
#[test]
fn a_footnote_that_starts_with_code_is_defined() {
    use crate::rule::Rule;
    use crate::rules::{MD066FootnoteValidation, MD067FootnoteDefinitionOrder};

    for code in [">     code", "-     code", "```\n    code\n    ```"] {
        let content = format!("[^b] and [^a].\n\n[^a]: {code}\n\n[^b]: {code}\n");
        let ctx = LintContext::new(&content, MarkdownFlavor::Standard, None);
        assert!(ctx.lines[2].in_code_block, "{content}");
        let missing = MD066FootnoteValidation::new().check(&ctx).unwrap();
        assert!(missing.is_empty(), "{content}: {missing:?}");
        let order = MD067FootnoteDefinitionOrder::new().check(&ctx).unwrap();
        assert_eq!(order.len(), 1, "{content}: {order:?}");
    }
    // One that a sample shows is no definition, whatever the front matter holds.
    for (flavor, content) in [
        (MarkdownFlavor::Standard, "Text[^a].\n\n```\n[^a]: Note\n```\n"),
        (
            MarkdownFlavor::Standard,
            "---\nnotes: |\n  ~~~\n---\nText[^a].\n\n~~~\n[^a]: ```text\n    code\n    ```\n~~~\n",
        ),
        (
            MarkdownFlavor::AzureDevOps,
            "Text[^a].\n\n:::text\n\n[^a]: Note\n\n:::\n",
        ),
    ] {
        let ctx = LintContext::new(content, flavor, None);
        let missing = MD066FootnoteValidation::new().check(&ctx).unwrap();
        assert_eq!(missing.len(), 1, "{content}: {missing:?}");
    }
}

#[test]
fn indented_code_in_a_quote_opened_on_a_list_item_line_is_code() {
    // CommonMark: the quote holds the code, so the line is a code block line
    // and no heading, whatever the text reads as.
    for content in [
        "- >     ## Code\n",
        "- >     code\n",
        "-   >     code\n",
        "- - >     code\n",
        "* >     code\n",
        "+ >     code\n",
        "> - >     code\n",
    ] {
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let last = ctx.lines.len() - 1;
        assert!(ctx.lines[last].in_code_block, "{content:?}: not a code block line");
        assert_eq!(
            ctx.code_blocks.len(),
            1,
            "{content:?}: code blocks {:?}",
            ctx.code_blocks
        );
        assert_eq!(ctx.headings().count(), 0, "{content:?}: read as a heading");
    }
}

#[test]
fn text_in_a_quote_opened_on_a_list_item_line_is_not_code() {
    // Fewer than four columns past the quote's margin, or a continuation of the
    // paragraph above, is not code.
    for content in [
        "- >    text\n",
        "- > para\n  >     more\n",
        "- > para\n  >     ## notcode\n",
    ] {
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        assert!(
            ctx.code_blocks.is_empty(),
            "{content:?}: code blocks {:?}",
            ctx.code_blocks
        );
    }
}

#[test]
fn source_inline_facts_defer_owned_compatibility_views() {
    let source = "é `code` **bold** and _italic_\n\n`two\nlines`\n";
    let ctx = LintContext::new(source, MarkdownFlavor::Standard, None);
    assert!(ctx.code_spans_cache.get().is_none());
    assert!(ctx.emphasis_spans_cache.get().is_none());
    assert!(ctx.is_byte_offset_in_code_span(source.find("code").unwrap()));
    assert!(!ctx.is_byte_offset_in_code_span(source.find("bold").unwrap()));
    assert_eq!(ctx.source_emphasis_spans().len(), 2);
    assert!(ctx.code_spans_cache.get().is_none());
    assert!(ctx.emphasis_spans_cache.get().is_none());
    let code = ctx.code_spans();
    assert_eq!(code[0].content, "code");
    assert_eq!((code[0].line, code[0].start_col, code[0].end_col), (1, 2, 8));
    assert_eq!(code[1].content, "two\nlines");
    assert_eq!((code[1].line, code[1].end_line), (3, 4));
    let emphasis = ctx.emphasis_spans();
    assert_eq!(emphasis[0].content, "bold");
    assert_eq!(emphasis[1].content, "italic");
    assert!(std::sync::Arc::ptr_eq(&code, &ctx.code_spans()));
    assert!(std::sync::Arc::ptr_eq(&emphasis, &ctx.emphasis_spans()));
    for pos in 0..=source.len() {
        assert_eq!(
            ctx.is_byte_offset_in_code_span(pos),
            code.iter().any(|span| span.byte_offset <= pos && pos < span.byte_end)
        );
    }
}

#[test]
fn builtin_inline_rules_keep_owned_views_unmaterialized() {
    let source = "# A ` heading ` with *emphasis*\n\n中文`code` _other_ and https://example.com\n";
    let ctx = LintContext::new(source, MarkdownFlavor::Standard, None);
    let names = [
        "MD013", "MD034", "MD038", "MD044", "MD049", "MD052", "MD053", "MD064", "MD081", "MD087", "MD089", "MD093",
    ];
    let rules: Vec<_> = crate::rules::all_rules(&crate::config::Config::default())
        .into_iter()
        .filter(|rule| names.contains(&rule.name()))
        .collect();
    assert_eq!(rules.len(), names.len());
    for rule in rules {
        rule.check(&ctx).unwrap();
        assert!(ctx.code_spans_cache.get().is_none(), "{} copied code text", rule.name());
        assert!(
            ctx.emphasis_spans_cache.get().is_none(),
            "{} copied emphasis text",
            rule.name()
        );
    }
}

/// The body of a container is parsed for its inline code wherever the container stands,
/// and the text around the container is not part of it.
#[test]
fn inline_code_in_a_nested_container_is_found() {
    let cases = [
        (
            MarkdownFlavor::MkDocs,
            "!!! note\n\n    === \"A\"\n\n        A `code` span\n\n    Text\n",
        ),
        (
            MarkdownFlavor::MkDocs,
            "=== \"A\"\n\n    !!! note\n\n        A `code` span\n\n    Text\n",
        ),
        (
            MarkdownFlavor::MkDocs,
            "!!! note\n\n    Text\n\n    !!! tip\n\n        Text\n\n    A `code` span\n",
        ),
        // A span ends with the container that it is in.
        (
            MarkdownFlavor::MkDocs,
            "!!! note\n\n    !!! tip\n        One `` tick\n\n    A `code` span and `` ticks\n",
        ),
        (
            MarkdownFlavor::MkDocs,
            "!!! note\n\n    ===+ \"One `` tick\"\n        A `code` span and `` ticks\n",
        ),
        (
            MarkdownFlavor::MkDocs,
            "!!! note\n\n\t!!! tip\n\t\tOne `` tick\n     A `code` span and `` ticks\n",
        ),
        // An inline tag opens no block.
        (
            MarkdownFlavor::MkDocs,
            "!!! note\n    <span>\n    A `code` span\n    </span>\n",
        ),
        (
            MarkdownFlavor::MkDocs,
            "!!! note\n\n    !!! tip\n        <span class=\"a\">\n        A `code` span\n        </span>\n",
        ),
        (
            MarkdownFlavor::MkDocs,
            "!!! note\n    !!! tip\n        Text\n    <span>\n    A `code` span\n    </span>\n",
        ),
        (
            MarkdownFlavor::MkDocs,
            "!!! note\n    ~~~\n    sample\n    ~~~\n    <span>\n    A `code` span\n    </span>\n",
        ),
        (
            MarkdownFlavor::MkDocs,
            "!!! note\n\n    !!! tip\n        <div>\n        An `html` element\n        </div>\n\n        A `code` span\n",
        ),
        // A tab reaches the next multiple of four columns.
        (MarkdownFlavor::MkDocs, "!!! note\n\n\tText\n\n     A `code` span\n"),
        (MarkdownFlavor::MkDocs, "!!! note\n\n     Text\n\t\tA `code` span\n"),
        (
            MarkdownFlavor::MkDocs,
            "!!! note\n\n    !!! tip\n\n\t\tText\n\n            x = `y`\n\n        A `code` span\n",
        ),
        // Text behind a nested body goes on in the item that holds the body.
        (
            MarkdownFlavor::MkDocs,
            "!!! note\n\n    - Item\n\n        !!! tip\n\n            Text\n\n        Text\n    goes on\n\n        A `code` span\n",
        ),
        (
            MarkdownFlavor::MkDocs,
            "<div markdown>\n\n    A `code` span\n\n</div>\n",
        ),
        (MarkdownFlavor::MyST, "```{note}\nA `code` span\n```\n"),
        (MarkdownFlavor::MyST, "~~~{warning} Title\n\nA `code` span\n~~~\n"),
        // A code block in the body stays code.
        (
            MarkdownFlavor::MyST,
            "````{note}\n~~~python\nx = `y`\n~~~\nA `code` span\n````\n",
        ),
        (MarkdownFlavor::MyST, ":::{note}\n```{tip}\nA `code` span\n```\n:::\n"),
        (MarkdownFlavor::MyST, "- item\n\n  ```{note}\n  A `code` span\n  ```\n"),
    ];
    for (flavor, content) in cases {
        let ctx = LintContext::new(content, flavor, None);
        let spans = ctx.code_spans();
        let found: Vec<_> = spans
            .iter()
            .map(|span| &content[span.byte_offset..span.byte_end])
            .collect();
        assert_eq!(found, ["`code`"], "{flavor:?}: {content}");
        let start = content.find("`code`").unwrap();
        assert_eq!(spans[0].byte_offset, start, "{flavor:?}: {content}");
        assert_eq!(
            spans[0].line,
            content[..start].matches('\n').count() + 1,
            "{flavor:?}: {content}"
        );
    }
    // A directive that holds a sample has no inline code.
    let ctx = LintContext::new("```{code-block} md\nA `code` span\n```\n", MarkdownFlavor::MyST, None);
    assert!(ctx.code_spans().is_empty());
}

/// The body of a directive has indented code and samples in nested directives, as a
/// document has them, and inline code in the rest of it.
#[test]
fn code_in_a_directive_body_is_code_and_its_text_is_not() {
    // A line with a `sample` is code, and one with a `text` is not, nor is the marker of
    // a directive.
    for content in [
        "```{note}\n\n    a `sample`\n```\n",
        "```{note}\na `text`\n\n    a `sample`\n\n    a `sample`\n\na `text`\n```\n",
        "```{note}\n\n\ta `sample`\n```\n",
        "```{note}\n:class: tip\n\n    a `sample`\n\na `text`\n```\n",
        "```{note}\n\n    a `sample`\na `text`\n```\n",
        // A paragraph goes on over any indentation.
        "```{note}\na `text`\n    a `text`\n```\n",
        "```{note}\n- a `text`\n\n  a `text`\n\n      a `sample`\n```\n",
        // The columns count from the fence, or from the container that it is in.
        "   ```{note}\n   a `text`\n\n      a `text`\n\n       a `sample`\n   ```\n",
        "- item\n\n  ```{note}\n  a `text`\n\n     a `text`\n\n      a `sample`\n  ```\n",
        "- ```{note}\n  a `text`\n\n \ta `text`\n\n\t  a `sample`\n  ```\n",
        "> ```{note}\n> a `text`\n>\n>    a `text`\n>\n>     a `sample`\n> ```\n",
        "x[^a]\n\n[^a]: item\n\n    ```{note}\n    a `text`\n\n        a `sample`\n    ```\n",
        "x[^a]\n\n[^a]: item\n\n    ```{note}\n\n        a `sample`\n    ```\n",
        "x[^a]\n\n[^a]: ```{note}\n    a `text`\n\n        a `sample`\n    ```\n",
        "Term\n\n: item\n\n  ```{note}\n  a `text`\n\n      a `sample`\n  ```\n",
        "> Term\n>\n> :   item\n>\n>     ```{note}\n>     a `text`\n>\n>         a `sample`\n>     ```\n",
        "> Term\n>\n> :   ```{note}\n>     a `text`\n>\n>         a `sample`\n>     ```\n",
        "- x[^a]\n\n  [^a]: item\n\n      ```{note}\n      a `text`\n\n          a `sample`\n      ```\n",
        // Directives in the body.
        "````{note}\n```{code-block}\na `sample`\n```\na `text`\n````\n",
        "```{note}\n:::{code-block}\na `sample`\n:::\na `text`\n```\n",
        "```{note}\n:::{raw} html\na `sample`\n:::\na `text`\n```\n",
        "```{note}\n:::{tip}\na `text`\n:::\na `text`\n```\n",
        "> ```{note}\n> :::{code-block}\n> a `sample`\n> :::\n> a `text`\n> ```\n",
        "> ```{note}\n> :::{tip}\n> :class: a `sample`\n> a `text`\n> :::\n> ```\n",
        // A directive can close with more colons than it opens with, and does not open four
        // columns in.
        "```{note}\n:::{code-block}\na `sample`\n::::\na `text`\n```\n",
        "```{note}\na `text`\n    :::{code-block} `text`\n    a `text`\n```\n",
        // One opens in the item of a quote that it ends.
        "```{note}\n10. > a `text`\n    :::{code-block} sh\n    a `sample`\n    :::\n```\n",
        // What looks like a directive is part of the sample or the data around it.
        "```{note}\n::::{code-block} md\n:::{tip} `sample`\n::::\na `text`\n```\n",
        "```{note}\n::::{csv-table}\n:::{tip} `sample`\n::::\na `text`\n```\n",
        "```{note}\n::::{tip}\n:::{code-block}\na `sample`\n:::\na `text`\n::::\na `text`\n```\n",
        "```{note}\n:::::{tip}\n::::{code-block}\n:::{tip} `sample`\n::::\na `text`\n:::::\n```\n",
        // Options stay code behind the marker of a quote too.
        "```{note}\n---\nclass: a `sample`\n---\na `text`\n```\n",
        "> ```{note}\n> ---\n> class: a `sample`\n> ---\n> a `text`\n> ```\n",
        "> ```{note}\n> :class: a `sample`\n> a `text`\n> ```\n",
        "10. ```{note}\n    :::{code-block}\n    a `sample`\n    :::\n    a `text`\n    ```\n",
        // A backtick in one cell of a table does not open code in the next, nor does
        // one in a directive open code behind it.
        "```{note}\n| a | b |\n| - | - |\n| A ` | a `text` |\n```\n",
        "```{note}\n:::{tip}\na ` tick\n:::\na `text`\n```\n",
        "```{note}\n:::{code-block}\na ` tick\n:::\na `text`\n```\n",
        // What a sample opens ends with it.
        "```{note}\n:::{code-block} html\n<pre>\n:::\n\n~~~\na `sample`\n~~~\n\na `text`\n```\n",
        "```{note}\n:::{code-block} html\n<!--\n:::\n\na `text`\n```\n",
        "```{note}\n:::{code-block}\n~~~\n:::\na `text`\n\n~~~\na `sample`\n~~~\n```\n",
        "```{note}\n:::{code-block}\n<pre>\n:::\n:::{raw} html\n<pre>\n:::\n~~~\na `sample`\n~~~\n```\n",
        // A sample or a comment can show a directive, which opens nothing.
        "```{note}\n~~~\n:::{code-block} `sample`\n~~~\na `text`\n```\n",
        "```{note}\n:::{code-block}\n<pre>\n:::\n~~~\n:::{tip} `sample`\n~~~\na `text`\n```\n",
        "```{note}\n<!--\n:::{code-block}\n-->\n\na `text`\n```\n",
        "```{note}\nA <!-- comment\n:::{code-block}\n--> here\n\na `text`\n```\n",
        "```{note}\na `text`\n\n<!--\n:::{code-block}\n```\n",
        "```{note}\n<pre>\n:::{code-block}\n</pre>\n\na `text`\n```\n",
        "```{note}\n<div>\n:::{code-block}\n</div>\n\na `text`\n```\n",
        // Text in HTML can end a directive around it.
        "```{note}\n:::{code-block}\na `sample`\n<div>\n:::\n\na `text`\n```\n",
        // The text of an item goes on behind a sample that starts it.
        "```{note}\n-   ~~~\n    a `sample`\n    ~~~\n\n    a `text`\n```\n",
        // A footnote is read as in the document.
        "```{note}\nx[^a]\n\n[^a]: a `text`\n\n    a `text`\n\n        a `sample`\n```\n",
        // The body of a directive is not a page, so it has no front matter.
        "````{note}\n+++\n\n~~~\n+++\na `sample`\n~~~\n\na `text`\n````\n",
        // The options of a directive in the body can show another one, until they end, or
        // the directive does.
        "```{note}\n::::{figure} a.png\n---\nalt: |-\n  :::{code-block} `sample`\n---\n\na `text`\n::::\na `text`\n```\n",
        "```{note}\n:::{tip}\n---\nalt: a `sample`\n:::\na `text`\n:::{tip}\na `text`\n:::\n```\n",
        // The marker of a directive ends the text above it.
        "```{note}\n:::{tip}\n    a `sample`\n:::\na `text`\n```\n",
        "```{note}\na `text`\n:::{tip}\n    a `sample`\n\na `text`\n:::\n    a `sample`\n```\n",
        "```{note}\n:::{tip}\n2. item\n\n   a `text`\n\n       a `sample`\n:::\n```\n",
        // A directive takes its indentation off its body, and so does one in it. The text
        // behind it stands where it is.
        "```{note}\n  :::{tip}\n  a `text`\n    ~~~\n    a `sample`\n    ~~~\n\n    a `text`\n\n      a `sample`\n  :::\n\n    a `sample`\n```\n",
        "```{note}\n  ::::{tip}\n    :::{hint}\n    a `text`\n\n       a `text`\n\n        a `sample`\n    :::\n\n     a `text`\n\n      a `sample`\n  ::::\n```\n",
        "```{note}\n  :::{tip}\na `text`\n\n    a `text`\n\n      a `sample`\n  :::\n```\n",
        "```{note}\n- item\n\n  :::{tip}\n  a `text`\n\n     a `text`\n\n      a `sample`\n  :::\n\n    a `text`\n\n      a `sample`\n```\n",
        // A directive that closes ends the list in it, also when its marker is indented.
        "```{note}\n:::{tip}\n- item\n  :::\n\n  a `text`\n\n    a `sample`\n```\n",
        // Only some directives hold a sample.
        "```{note}\n:::{container} a\na `text`\n:::\n:::{my-own}\na `text`\n:::\n:::{raw:latex}\na `sample`\n:::\n```\n",
        // An indented line below an option is text.
        "```{note}\n:::{tip}\n:class: a `sample`\n  - a `text`\n  - a `text`\n:::\n```\n",
        "```{note}\n:class: a `sample`\n  - a `text`\n```\n",
        // A closed fence is a sample directly below HTML too, and the HTML goes on.
        "```{note}\n<hr>\n~~~\na `sample`\n~~~\n\na `text`\n```\n",
        "> ```{note}\n> <hr>\n> ~~~\n> a `sample`\n>\n> a `sample`\n> ~~~\n>\n> a `text`\n> ```\n",
        "```{note}\n<pre>\n~~~\na `sample`\n~~~\n</pre>\n\na `text`\n```\n",
        "```{note}\n- <hr>\n  ~~~\n  a `sample`\n  ~~~\n\n  a `text`\n```\n",
        "```{note}\n<hr>\n~~~\na `sample`\n~~~\n<hr>\n~~~\na `sample`\n~~~\n\na `text`\n```\n",
        "```{note}\n<hr>\n~~~\na `sample`\n\n<pre>\n~~~\n\na `text`\n```\n",
        "```{note}\n<hr>\n~~~\n:::{code-block} `sample`\n~~~\n\na `text`\n```\n",
        // Below a comment on one line it is a fence for the parser, which ends the list.
        "```{note}\n- <!-- comment -->\n~~~\na `sample`\n~~~\n\n    a `sample`\n```\n",
        // Below HTML, a fence of any kind starts with a header that the parser accepts.
        "```{note}\n<hr>\n~~~{code-block} sh `sample`\na `sample`\n~~~\n\na `text`\n```\n",
        "```{note}\n<hr>\n~~~ title `sample`\na `sample`\n~~~\n\na `text`\n```\n",
        // The end of a directive ends the HTML in it.
        "```{note}\n:::{tip}\n<hr>\n:::\n~~~{code-block} sh\na `sample`\n~~~\n```\n",
        "```{note}\n:::{tip}\n<hr>\n:::\n:::{code-block} sh\na `sample`\n:::\n\na `text`\n```\n",
        "```{note}\n:::{tip}\n<hr>\n:::\n    a `sample`\n\na `text`\n```\n",
        "```{note}\n::::{tip}\n:::{tip}\n<hr>\n:::\n<hr>\n::::\n    a `sample`\n```\n",
        // One that stands left of the HTML ends the list around it too.
        "```{note}\n:::{tip}\n- <hr>\n  :::\n\n  a `text`\n\n    a `sample`\n```\n",
        // In a list, a directive opens and closes up to three columns in from the text.
        "```{note}\n10. a\n\n    :::{code-block} sh\n    a `sample`\n    :::\n\n11. a `text`\n```\n",
        "```{note}\n10. a\n\n       :::{code-block} sh\n    a `sample`\n       :::\n\n11. a `text`\n```\n",
        "```{note}\n1. a\n\n   :::{code-block} sh\n   a `sample`\n      :::\n\n2. a `text`\n```\n",
        "```{note}\n- a\n  - b\n\n    :::{code-block} sh\n    a `sample`\n    :::\n\n- a `text`\n```\n",
        // A backtick behind the first ones makes a line text, also next to HTML.
        "````{note}\n<hr>\n\n```sh `text`\na `text`\n```\n````\n",
        "````{note}\n<hr>\n```sh `a`\n:::{tip}\n```\n````\n",
        // The end of a list item ends a directive that is open in it.
        "```{note}\n1. a\n\n    :::{code-block} sh\n    a `sample`\n\n2. a `text`\n```\n",
        "```{note}\n- a\n\n  :::{code-block} sh\n  a `sample`\n\na `text`\n```\n",
        "```{note}\n- a\n\n  :::{code-block} sh\n  a `sample`\n a `text`\n```\n",
        "```{note}\n- a\n\n  :::{code-block} sh\n  a `sample`\n:::\na `text`\n```\n",
        "```{note}\n- a\n\n  :::{code-block} sh\n  a `sample`\n:::\n    a `sample`\n```\n",
        "```{note}\n- a\n\n  :::{code-block} sh\n  a `sample`\n\n  a `sample`\n  :::\n\n  a `text`\n```\n",
        "```{note}\n- a\n\n  :::{code-block} sh\n  a `sample`\n\n:::{code-block} sh\na `sample`\n:::\na `text`\n```\n",
        "```{note}\n- a\n\n   :::{tip}\n   a `text`\n\n- a\n\n      a `sample`\n\n  a `text`\n```\n",
        "```{note}\n- a\n\n  :::{tip}\n  ---\n  alt: a `sample`\n\n- a `text`\n```\n",
        "```{note}\n- a\n\n   ::::{note}\n   b\n\n:::\n:::\n\n  :::{tip}\n> c\n  :::\n\n    a `sample`\n```\n",
        "```{note}\n:::{tip}\n- a\n\n  :::{code-block} sh\n  a `sample`\n\na `text`\n:::\n    a `sample`\n```\n",
        // What closes a fence below HTML can be longer than its opener, and farther in.
        "```{note}\n<hr>\n~~~\na `sample`\n~~~~\n\na `text`\n\n~~~\na `sample`\n~~~\n```\n",
        "```{note}\n<hr>\n~~~\na `sample`\n   ~~~\n\na `text`\n\n~~~\na `sample`\n~~~\n```\n",
        "```{note}\n<hr>\n~~~\n    ~~~\na `sample`\n~~~\n\na `text`\n```\n",
        "```{note}\n<hr>\n~~~~\n~~~\na `sample`\n~~~~\n\na `text`\n```\n",
        "```{note}\n<hr>\n~~~\n~~~ a `sample`\n~~~\n\na `text`\n```\n",
    ] {
        let ctx = LintContext::new(content, MarkdownFlavor::MyST, None);
        for (index, line) in ctx.lines.iter().enumerate() {
            let text = line.content(content);
            if text.contains("`sample`") || text.contains("`text`") || text.contains(":::") {
                let sample = text.contains("`sample`");
                assert_eq!(line.in_code_block, sample, "line {index} of {content:?}");
            }
        }
        let spans: Vec<_> = ctx.code_spans().iter().map(|span| span.byte_offset).collect();
        let texts: Vec<_> = content.match_indices("`text`").map(|(at, _)| at).collect();
        assert_eq!(spans, texts, "{content:?}");
    }
    // Colons that stand farther in than a marker can are part of the sample.
    let content = "```{note}\n1. a\n\n   :::{code-block} sh\n       :::\n   a\n   :::\n```\n";
    let ctx = LintContext::new(content, MarkdownFlavor::MyST, None);
    let code: Vec<_> = ctx.lines.iter().map(|line| line.in_code_block).collect();
    assert_eq!(code, [true, false, false, false, true, true, false, true]);
    // The closing fence is no text, whatever the body leaves open.
    let ctx = LintContext::new("```{note}\n<div>\nText\n```\n", MarkdownFlavor::MyST, None);
    let code: Vec<_> = ctx.lines.iter().map(|line| line.in_code_block).collect();
    assert_eq!(code, [true, false, false, true]);
    // At the top level, the body of a sample is read as text, so every directive in it
    // has its markers.
    let ctx = LintContext::new(
        "::::{code-block}\n:::{tip}\nText\n:::\n::::\n",
        MarkdownFlavor::MyST,
        None,
    );
    let markers: Vec<_> = ctx.lines.iter().map(|line| line.is_container_marker).collect();
    assert_eq!(markers, [true, true, false, true, true]);
    // Options show no directive there either.
    let ctx = LintContext::new(
        ":::{figure} a.png\n---\nalt: |-\n  :::{tip}\n---\n:::\n\n:::{tip}\nText\n:::\n",
        MarkdownFlavor::MyST,
        None,
    );
    let markers: Vec<_> = (0..ctx.lines.len())
        .filter(|&line| ctx.lines[line].is_container_marker)
        .collect();
    assert_eq!(markers, [0, 5, 7, 9]);
    assert!(!ctx.lines[6].in_myst_directive);
    // Options without an end stop with their directive.
    let ctx = LintContext::new(
        ":::{note}\n---\nalt: a\n:::\n\n:::{tip}\nText\n:::\n",
        MarkdownFlavor::MyST,
        None,
    );
    let markers: Vec<_> = (0..ctx.lines.len())
        .filter(|&line| ctx.lines[line].is_container_marker)
        .collect();
    assert_eq!(markers, [0, 3, 5, 7]);
}

/// The text of a container is in every container around it, and a fence is code in an
/// element with Markdown in it too.
#[test]
fn a_line_in_nested_containers_is_in_all_of_them() {
    for content in [
        "=== \"Tab\"\n\n    !!! note\n\n        Text\n",
        "!!! note\n\n    === \"Tab\"\n\n        Text\n",
    ] {
        let ctx = LintContext::new(content, MarkdownFlavor::MkDocs, None);
        let text = &ctx.lines[4];
        assert!(text.in_admonition && text.in_content_tab, "{content}");
        assert!(!text.in_code_block, "{content}");
    }
    for (content, sample) in [
        (
            "!!! note\n\n    <div markdown>\n\n    ```\n    #sample\n    ```\n\n    </div>\n",
            4..7,
        ),
        (
            "!!! note\n\n    <div markdown>\n\n    - Item\n\n        ~~~\n        #sample\n        ~~~\n\n    </div>\n",
            6..9,
        ),
    ] {
        let ctx = LintContext::new(content, MarkdownFlavor::MkDocs, None);
        let code: Vec<_> = (0..ctx.lines.len())
            .filter(|&index| ctx.lines[index].in_code_block)
            .collect();
        assert_eq!(code, sample.collect::<Vec<_>>(), "{content}");
    }
}

/// Inline code that goes on over a line is one span wherever it stands, and its second
/// line continues it.
#[test]
fn inline_code_over_two_lines_in_a_container_is_one_span() {
    for (flavor, content) in [
        (MarkdownFlavor::MkDocs, "!!! note\n    `first\n    last`\n"),
        (
            MarkdownFlavor::MkDocs,
            "!!! note\n\n    === \"Tab\"\n\n        `first\n        last`\n\n    Text\n",
        ),
        // An opener with more indentation than the text above it is part of the text.
        (MarkdownFlavor::MkDocs, "!!! note\n\n    `first\n      === \"last`\"\n"),
        // The margin of a container ends with it.
        (
            MarkdownFlavor::MkDocs,
            "!!! note\n\n    Text\n\n- Item\n\n    <div markdown>\n    `first\n   last`\n    </div>\n",
        ),
        // The text of a list item goes on behind what it holds, and may end with less
        // indentation than it began with.
        (
            MarkdownFlavor::MkDocs,
            "!!! note\n\n    -   Item\n\n        !!! tip\n\n            Text\n\n        `first\n        last`\n\n    Text\n",
        ),
        (
            MarkdownFlavor::MkDocs,
            "!!! note\n\n    -   Item\n\n        === \"Tab\"\n\n            Text\n\n        `first\n    last`\n\n        Text\n",
        ),
        (
            MarkdownFlavor::MkDocs,
            "!!! note\n\n    -   Item\n\n        ~~~\n        code\n        ~~~\n\n        `first\n        last`\n\n    Text\n",
        ),
        (MarkdownFlavor::MyST, "```{note}\n`first\nlast`\n```\n"),
        (MarkdownFlavor::MyST, "> - ```{note}\n>   `first\n>   last`\n>   ```\n"),
    ] {
        for ending in ["\n", "\r\n"] {
            let content = content.replace('\n', ending);
            let ctx = LintContext::new(&content, flavor, None);
            let start = content.find("`first").unwrap();
            let end = content.find("last`").unwrap() + "last`".len();
            let first = content[..start].matches('\n').count();
            assert_eq!(ctx.inline_code_ranges(), [(start, end)], "{content:?}");
            let continued: Vec<_> = (0..ctx.lines.len())
                .filter(|&index| ctx.lines[index].in_code_span_continuation)
                .collect();
            assert_eq!(continued, [first + 1], "{content:?}");
        }
    }
}

#[test]
fn source_code_ranges_preserve_continuation_and_supplement_metadata() {
    for source in [
        "`first\nlast`\n",
        "`first\n`tail\n",
        "é `first\nlast`\n",
        "!!! note\n    `first\n    last`\n",
        "=== \"Tab\"\n    `first\n    last`\n",
        "!!! note\n\n    === \"Tab\"\n\n        `first\n        last`\n\n    Text\n",
        "```{note}\n`first\nlast`\n```\n",
        "> - ```{note}\n>   `first\n>   last`\n>   ```\n",
        "<Panel>\n`first\nlast`\n</Panel>\n",
        "{::comment}\n*hidden*\n{:/comment}\n*shown*\n",
    ] {
        for ending in ["\n", "\r\n", "\r"] {
            let source = source.replace('\n', ending);
            for flavor in [
                MarkdownFlavor::Standard,
                MarkdownFlavor::MkDocs,
                MarkdownFlavor::MDX,
                MarkdownFlavor::Kramdown,
                MarkdownFlavor::MyST,
            ] {
                let ctx = LintContext::new(&source, flavor, None);
                let spans = ctx.code_spans();
                let ranges: Vec<_> = spans.iter().map(|span| (span.byte_offset, span.byte_end)).collect();
                assert_eq!(ctx.inline_code_ranges(), ranges);
                for pos in 0..=source.len() + 1 {
                    assert_eq!(
                        ctx.is_byte_offset_in_code_span(pos),
                        spans.iter().any(|span| span.byte_offset <= pos && pos < span.byte_end)
                    );
                }
                for (index, line) in ctx.lines.iter().enumerate() {
                    let expected = spans.iter().any(|span| span.line < index + 1 && index < span.end_line);
                    assert_eq!(
                        line.in_code_span_continuation, expected,
                        "{flavor:?}: {source:?}, line {index}"
                    );
                }
                for span in spans.iter() {
                    assert_eq!(span.content, source[span.byte_offset..span.byte_end].trim_matches('`'));
                }
            }
        }
    }
}

#[test]
fn untracked_heading_punctuation_keeps_has_char_fallback() {
    let source = "A heading with .,;:!?。！？—§ characters\n";
    let ctx = LintContext::new(source, MarkdownFlavor::Standard, None);
    for ch in ".,;:!?。！？—§x".chars() {
        assert_eq!(ctx.has_char(ch), source.contains(ch));
    }
}

#[test]
fn rendered_link_membership_preserves_unresolved_reference_and_image_boundaries() {
    let source =
        "[ * spaced * ](url) [ * spaced * ][known] [ * spaced * ][unknown] ![ * spaced * ](image)\n\n[known]: /url\n";
    for flavor in [
        MarkdownFlavor::Standard,
        MarkdownFlavor::MkDocs,
        MarkdownFlavor::MDX,
        MarkdownFlavor::Kramdown,
    ] {
        let ctx = LintContext::new(source, flavor, None);
        for pos in 0..=source.len() {
            let expected = ctx.links.iter().any(|link| {
                !(link.is_reference && link.url.is_empty()) && link.byte_offset <= pos && pos < link.byte_end
            });
            assert_eq!(
                ctx.is_range_in_rendered_link(&(pos..pos + 1)),
                expected,
                "{flavor:?}: {pos}"
            );
        }
    }
}

#[test]
fn html_block_byte_ranges_are_half_open_and_flavor_aware() {
    let content = "é before\n\n<div>\ninside\n</div>\n\n<em>\nsecond\n</em>\n";
    let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    assert_eq!(ctx.html_block_range_at(0), None);
    for needle in ["<div>", "<em>"] {
        let start = content.find(needle).unwrap();
        let (a, b) = ctx.html_block_range_at(start).unwrap();
        assert_eq!(a, start);
        assert_eq!(ctx.html_block_range_at(b - 1), Some((a, b)));
        assert_eq!(ctx.html_block_range_at(b), None);
    }
    assert_eq!(ctx.html_block_range_at(usize::MAX), None);
    for (content, flavor) in [
        ("---\nvalue: |\n  <div>\n---\n\ntext\n", MarkdownFlavor::Standard),
        ("<Component>\n<div>child</div>\n</Component>\n", MarkdownFlavor::MDX),
        ("```html\n<div>literal</div>\n```\n", MarkdownFlavor::Standard),
    ] {
        let ctx = LintContext::new(content, flavor, None);
        assert_eq!(ctx.html_block_range_at(content.find("<div>").unwrap()), None);
    }
}

mod unresolved_reference_candidates {
    use super::*;

    fn ctx(content: &str) -> LintContext<'_> {
        LintContext::new(content, MarkdownFlavor::Standard, None)
    }

    fn texts(links: &[ParsedLink<'_>]) -> Vec<String> {
        links.iter().map(|l| l.text.to_string()).collect()
    }

    #[test]
    fn undefined_forms_are_candidates_and_never_links() {
        let c = ctx("[a] [b][] [c][missing] ![d][nope]\n");
        assert_eq!(texts(c.links()), Vec::<String>::new());
        assert!(c.images().is_empty());
        assert_eq!(texts(c.unresolved_links()), ["a", "b", "c"]);
        assert_eq!(c.unresolved_images().len(), 1);
        assert_eq!(c.unresolved_images()[0].alt_text, "d");
        assert!(c.unresolved_link_starting_at(0).is_some());
        assert!(
            c.unresolved_image_starting_at(c.unresolved_images()[0].byte_offset)
                .is_some()
        );
    }

    #[test]
    fn defined_forms_are_links_and_never_candidates() {
        let c = ctx("[a] [b][] [c][r] ![d][r]\n\n[a]: /1\n[b]: /2\n[r]: /3\n");
        assert_eq!(texts(c.links()), ["a", "b", "c"]);
        assert_eq!(c.images().len(), 1);
        assert!(c.unresolved_links().is_empty());
        assert!(c.unresolved_images().is_empty());
    }

    #[test]
    fn empty_destination_definition_defines_the_label() {
        let c = ctx("[a][r]\n\n[r]: <>\n");
        assert_eq!(texts(c.links()), ["a"]);
        assert!(c.unresolved_links().is_empty());
    }

    #[test]
    fn labels_match_by_whitespace_collapse_and_unicode_fold_inside_containers() {
        for (reference, definition) in [("a  b", "a b"), ("STRASSE", "straße"), ("R", "r")] {
            let content = format!("<div markdown=\"1\">\n[t][{reference}]\n</div>\n\n[{definition}]: /x\n");
            for flavor in [MarkdownFlavor::Standard, MarkdownFlavor::MkDocs] {
                let c = LintContext::new(&content, flavor, None);
                assert_eq!(texts(c.links()), ["t"], "{flavor:?} {content}");
                assert!(c.unresolved_links().is_empty(), "{flavor:?} {content}");
            }
        }
    }

    #[test]
    fn labels_defined_inside_a_container_match_by_unicode_fold() {
        let content = "<div markdown=\"1\">\n[t][STRASSE]\n[u][a  b]\n[straße]: /x\n[a b]: /y\n</div>\n";
        let c = LintContext::new(content, MarkdownFlavor::MkDocs, None);
        assert_eq!(texts(c.links()), ["t", "u"], "{:?}", c.unresolved_links());
        assert!(c.unresolved_links().is_empty());
    }

    #[test]
    fn container_matches_without_a_definition_are_candidates() {
        let content = "<div markdown=\"1\">\n[t][missing]\n</div>\n\n[r]: /x\n";
        let c = LintContext::new(content, MarkdownFlavor::MkDocs, None);
        assert!(c.links().is_empty());
        assert_eq!(texts(c.unresolved_links()), ["t"]);
    }

    #[test]
    fn nested_real_link_survives_an_unresolved_outer_image() {
        let c = ctx("![[link](missing.md)][absent]\n");
        assert_eq!(texts(c.links()), ["link"]);
        assert_eq!(c.unresolved_images().len(), 1);
    }

    #[test]
    fn code_comments_escapes_and_footnotes_are_not_candidates() {
        let c = ctx(
            "`[a]` \\[b] <!-- [c] -->\n\n```\n[d]\n```\n\n- [ ] task\n\n> [!NOTE]\n> x\n\n[[wiki]] ![[embed.png]]\n\nnote[^1]\n\n[^1]: text\n",
        );
        assert_eq!(texts(c.unresolved_links()), Vec::<String>::new());
        assert!(c.unresolved_images().is_empty());
    }

    #[test]
    fn headings_keep_defined_links_and_demote_undefined_ones() {
        let c = ctx("# A [d] and [u]\n\nSetext [d] [u]\n===\n\n[go](#a-d-and-u)\n\n[d]: /x\n");
        assert_eq!(texts(c.links()), ["d", "d", "go"]);
        assert_eq!(texts(c.unresolved_links()), ["u", "u"]);
    }

    #[test]
    fn kramdown_filtering_applies_to_candidates() {
        let c = LintContext::new("{::comment}\n[u]\n{:/comment}\n\n[v]\n", MarkdownFlavor::Kramdown, None);
        assert_eq!(texts(c.unresolved_links()), ["v"]);
    }
}

mod reference_definitions {
    use super::*;
    use MarkdownFlavor::*;

    fn labels(content: &str, flavor: MarkdownFlavor) -> Vec<String> {
        LintContext::new(content, flavor, None)
            .reference_definitions()
            .iter()
            .map(|definition| definition.id.clone())
            .collect()
    }

    #[test]
    fn a_definition_shaped_line_continuing_a_block_is_text() {
        for content in [
            "Some text\n[r]: t.md\n",
            "- item\n  [r]: t.md\n",
            "- item\n[r]: t.md\n",
            "> quoted\n> [r]: t.md\n",
            "Term\n: definition\n[r]: t.md\n",
            "# Heading\n\n| a |\n|---|\n[r]: t.md\n",
        ] {
            for flavor in crate::format_proof::ALL_FLAVORS {
                assert_eq!(labels(content, flavor), Vec::<String>::new(), "{flavor:?} {content:?}");
            }
        }
        // MDX has no indented code blocks.
        for flavor in crate::format_proof::ALL_FLAVORS {
            let expected: &[&str] = if flavor == MDX { &["r"] } else { &[] };
            assert_eq!(labels("    [r]: t.md\n", flavor), expected, "{flavor:?}");
        }
    }

    #[test]
    fn a_definition_starting_a_block_is_one() {
        for content in [
            "[r]: t.md\n",
            "Some text\n\n[r]: t.md\n",
            "- item\n\n  [r]: t.md\n",
            "> quoted\n>\n> [r]: t.md\n",
            "> [r]: t.md\n",
            "# Heading\n[r]: t.md\n",
        ] {
            assert_eq!(labels(content, Standard), ["r"], "{content:?}");
        }
    }

    #[test]
    fn a_repeated_label_is_listed_and_resolves_to_its_first_definition() {
        let ctx = LintContext::new("[r]: first.md\n[r]: second.md\n", Standard, None);
        let urls: Vec<_> = ctx.reference_definitions().iter().map(|d| d.url.as_str()).collect();
        assert_eq!(urls, ["first.md", "second.md"]);
        assert_eq!(ctx.get_reference_url("R"), Some("first.md"));
    }

    #[test]
    fn the_destination_is_read_as_the_parser_decodes_it() {
        let ctx = LintContext::new("[r]: a&amp;b\\*c.md\n[s]: <x&#32;y.md>\n", Standard, None);
        let read: Vec<_> = ctx
            .reference_definitions()
            .iter()
            .map(|d| (d.url.as_str(), d.destination.as_str()))
            .collect();
        assert_eq!(read, [("a&amp;b*c.md", "a&b*c.md"), ("x&#32;y.md", "x y.md")]);
    }

    #[test]
    fn wrapped_definitions_preserve_destinations_titles_and_source_ranges() {
        for flavor in [Standard, MDX] {
            for prefix in ["", "> ", "> > "] {
                for ending in ["\n", "\r\n"] {
                    for (written, url, destination) in [
                        (
                            "https://example.com/a",
                            "https://example.com/a",
                            "https://example.com/a",
                        ),
                        ("<a b.md>", "a b.md", "a b.md"),
                        ("<a&amp;b\\*c.md>", "a&amp;b*c.md", "a&b*c.md"),
                    ] {
                        for title in [
                            "\"with \\\"quotes\\\"\"",
                            "'with title'",
                            "(with title)",
                            "\"with &amp; title\"",
                            "\"\"",
                        ] {
                            for separate_title in [false, true] {
                                let tail = if separate_title {
                                    format!("{written}{ending}{prefix}  {title}")
                                } else {
                                    format!("{written} {title}")
                                };
                                let content = format!("{prefix}[x]:{ending}{prefix}  {tail}{ending}");
                                let ctx = LintContext::new(&content, flavor, None);
                                let defs = ctx.reference_definitions();
                                assert_eq!(defs.len(), 1, "{flavor:?}: {content:?}");
                                let def = &defs[0];
                                assert_eq!(def.url, url, "{content:?}");
                                assert_eq!(def.destination, destination, "{content:?}");
                                let expected_title = if title == "\"\"" {
                                    ""
                                } else if title == "\"with &amp; title\"" {
                                    "with & title"
                                } else if title.starts_with('"') {
                                    "with \"quotes\""
                                } else {
                                    "with title"
                                };
                                assert_eq!(def.title.as_deref(), Some(expected_title), "{content:?}");
                                assert_eq!(
                                    &content[def.title_byte_start.unwrap()..def.title_byte_end.unwrap()],
                                    title,
                                    "{content:?}"
                                );
                                assert_eq!(
                                    def.byte_end,
                                    content.trim_end_matches(['\r', '\n']).len(),
                                    "{content:?}"
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn repeated_wrapped_definitions_keep_their_own_extents() {
        for flavor in [Standard, MDX] {
            for prefix in ["", "> "] {
                let content = format!(
                    "{prefix}[r]: first.md\n{prefix}[r]:\n{prefix}  <second path.md> \"second title\"\n{prefix}[other]: third.md\n{prefix}[R]:\n{prefix}  fourth.md\n{prefix}  'fourth title'\n"
                );
                let ctx = LintContext::new(&content, flavor, None);
                let defs = ctx.reference_definitions();
                let urls: Vec<_> = defs.iter().map(|d| d.url.as_str()).collect();
                assert_eq!(
                    urls,
                    ["first.md", "second path.md", "third.md", "fourth.md"],
                    "{content}"
                );
                assert_eq!(ctx.get_reference_url("R"), Some("first.md"));
                for (def, title) in [(&defs[1], "\"second title\""), (&defs[3], "'fourth title'")] {
                    assert_eq!(
                        &content[def.title_byte_start.unwrap()..def.title_byte_end.unwrap()],
                        title
                    );
                    assert_eq!(def.byte_end, def.title_byte_end.unwrap());
                }
            }
        }
    }

    #[test]
    fn wrapped_definition_titles_do_not_introduce_definitions() {
        let content = "[a]:\n  target.md \"title\n[b]:\n  hidden.md\n\"\n[b]:\n  real.md\n";
        let ctx = LintContext::new(content, Standard, None);
        let defs = ctx.reference_definitions();
        assert_eq!(defs.iter().map(|d| d.id.as_str()).collect::<Vec<_>>(), ["a", "b"]);
        assert_eq!(defs[0].title.as_deref(), Some("title\n[b]:\nhidden.md\n"));
        assert_eq!(defs[1].url, "real.md");
    }

    #[test]
    fn wrapped_title_with_a_backslash_before_a_line_ending_is_preserved() {
        let content = "[x]:\n  target.md \"first\\\n  second\"\n";
        let ctx = LintContext::new(content, Standard, None);
        let defs = ctx.reference_definitions();
        assert_eq!(defs.len(), 1);
        assert_eq!(defs[0].title.as_deref(), Some("first\\\nsecond"));
        assert_eq!(
            &content[defs[0].title_byte_start.unwrap()..defs[0].title_byte_end.unwrap()],
            "\"first\\\n  second\""
        );
    }

    #[test]
    fn duplicate_wrapped_title_offsets_ignore_relabeling_inside_the_title() {
        for prefix in ["", "> "] {
            for ending in ["\n", "\r\n"] {
                let content = format!(
                    "{prefix}[r]: first.md\n{prefix}[r]:\n{prefix}  second.md \"title\n{prefix}[hidden]:\n{prefix}  hidden.md\n{prefix}\"\n{prefix}[next]:\n{prefix}  next.md\n"
                ).replace('\n', ending);
                let ctx = LintContext::new(&content, Standard, None);
                let defs = ctx.reference_definitions();
                assert_eq!(
                    defs.iter().map(|d| d.id.as_str()).collect::<Vec<_>>(),
                    ["r", "r", "next"]
                );
                assert_eq!(defs[1].url, "second.md");
                assert_eq!(defs[1].title.as_deref(), Some("title\n[hidden]:\nhidden.md\n"));
                let expected_title =
                    format!("\"title{ending}{prefix}[hidden]:{ending}{prefix}  hidden.md{ending}{prefix}\"");
                assert_eq!(
                    &content[defs[1].title_byte_start.unwrap()..defs[1].title_byte_end.unwrap()],
                    expected_title
                );
                assert_eq!(defs[1].byte_end, defs[1].title_byte_end.unwrap());
                assert_eq!(defs[2].url, "next.md");
            }
        }
    }

    #[test]
    fn repeated_wrapped_labels_preserve_parser_length_validation() {
        for character in ['a', 'é'] {
            for count in [495, 499, 500, 995, 999, 1000] {
                let label = character.to_string().repeat(count);
                let validation = format!("[{label}]: first.md\n");
                let parser = pulldown_cmark::Parser::new(&validation);
                let valid = parser.reference_definitions().iter().next().is_some();
                let content = format!("[{label}]: first.md\n[{label}]:\n  second.md \"title\"\n");
                let ctx = LintContext::new(&content, Standard, None);
                let defs = ctx.reference_definitions();
                if valid {
                    assert_eq!(defs.len(), 2, "label length {count}");
                    assert_eq!(defs[1].url, "second.md");
                    assert_eq!(defs[1].title.as_deref(), Some("title"));
                    assert_eq!(
                        &content[defs[1].title_byte_start.unwrap()..defs[1].title_byte_end.unwrap()],
                        "\"title\""
                    );
                } else {
                    assert!(defs.is_empty(), "parser-rejected label must remain text");
                }
            }
        }
    }

    /// Flavors end a block at a line the CommonMark parse reads as paragraph
    /// text, so a definition directly after it is one in that flavor only.
    #[test]
    fn a_definition_after_a_flavor_block_boundary_is_one_in_that_flavor() {
        let cases: &[(&str, &[&str], &[MarkdownFlavor])] = &[
            ("::: {.note}\n[q]: t.md\n:::\n", &["q"], &[Quarto, Pandoc]),
            (
                "::: {.note}\n[q]: t.md\n[p]: u.md\n:::\n",
                &["q", "p"],
                &[Quarto, Pandoc],
            ),
            (
                ":::: {.outer}\n::: {.inner}\n[q]: t.md\n:::\n::::\n",
                &["q"],
                &[Quarto, Pandoc],
            ),
            (":::{note}\n[q]: t.md\n:::\n", &["q"], &[MyST, Quarto, Pandoc]),
            ("/// note\n[q]: t.md\n///\n", &["q"], &[MkDocs]),
            ("Text\n{: .c}\n[q]: t.md\n", &["q"], &[Kramdown]),
        ];
        for &(content, defined, reading) in cases {
            for flavor in crate::format_proof::ALL_FLAVORS {
                let expected: &[&str] = if reading.contains(&flavor) { defined } else { &[] };
                assert_eq!(labels(content, flavor), expected, "{flavor:?} {content:?}");
            }
        }
    }

    #[test]
    fn a_definition_before_a_closing_fence_is_one_in_every_flavor() {
        for flavor in crate::format_proof::ALL_FLAVORS {
            // Azure DevOps reads `:::` as a code fence.
            let expected: &[&str] = if flavor == AzureDevOps { &[] } else { &["q"] };
            assert_eq!(
                labels("::: {.note}\n\n[q]: t.md\n:::\n", flavor),
                expected,
                "{flavor:?}"
            );
        }
    }

    #[test]
    fn footnotes_and_abbreviations_are_not_link_definitions() {
        for flavor in crate::format_proof::ALL_FLAVORS {
            assert_eq!(
                labels("Text[^1].\n\n[^1]: note\n\n*[HTML]: markup\n", flavor),
                Vec::<String>::new(),
                "{flavor:?}"
            );
        }
    }

    /// The Markdown parser reads a definition's title up to its closing
    /// delimiter, across lines, and consumes blocks such as HTML whole, so a
    /// line shaped like a definition inside them is text: it is not listed,
    /// references do not resolve to it, MD053 does not call it unused and
    /// MD057 does not check its destination. The controls are definitions,
    /// a repeated label included, which the parser reads but does not list.
    #[test]
    fn a_definition_shaped_line_the_parser_reads_as_text_is_not_a_definition() {
        use crate::rule::Rule;
        const B: &str = "[b]: missing-b.md";
        let cases: Vec<(String, &[&str])> = vec![
            (format!("[a]: real.md \"t\n{B}\n\""), &[]),
            (format!("[a]: real.md 't\n{B}\n'"), &[]),
            (format!("[a]: real.md (t\n{B}\n)"), &[]),
            (format!("[a]: real.md \"t\nmore\n{B}\nmore\n\""), &[]),
            (format!("[a]: real.md\n\"t\n{B}\n\""), &[]),
            (format!("[a]: real.md \"t \\\"\n{B}\n\""), &[]),
            (format!("> [a]: real.md \"t\n> {B}\n> \""), &[]),
            (format!("> > [a]: real.md \"t\n> > {B}\n> > \""), &[]),
            (format!("> [a]: real.md \"t\n{B}\n> \""), &[]),
            (format!("- item\n\n  [a]: real.md \"t\n  {B}\n  \""), &[]),
            (format!("- [a]: real.md \"t\n  {B}\n  \""), &[]),
            (format!("- > [a]: real.md \"t\n  > {B}\n  > \""), &[]),
            (format!("[a]: real.md\n\n[a]: real.md \"t\n{B}\n\""), &[]),
            (format!("[a]: real.md\n[a]: real.md \"t\n{B}\n\""), &[]),
            (format!("[a]: real.md \"t\n{B}\n\nmore"), &[]),
            (format!("<!--\n{B}\n-->"), &[]),
            (format!("<div>\n{B}\n</div>"), &[]),
            (format!("<span class=\"x\">\n{B}"), &[]),
            (format!("| h |\n| - |\n{B}"), &[]),
            (format!("text\n{B}"), &[]),
            (format!("[a]: real.md \"t\"\n{B}"), &["missing-b.md"]),
            (format!("[a]: real.md \"t\nx\"\n{B}"), &["missing-b.md"]),
            (format!("[b]: first.md\n\n{B}"), &["first.md", "missing-b.md"]),
            (format!("> [b]: first.md\n> {B}"), &["first.md", "missing-b.md"]),
        ];
        let dir = tempfile::tempdir().unwrap();
        let mut wrong = Vec::new();
        for (case, defined) in &cases {
            let content = format!("# Real\n\n{case}\n\n[x][a]\n");
            let ctx = LintContext::new(&content, Standard, None);
            let listed: Vec<_> = ctx
                .reference_definitions()
                .iter()
                .filter(|d| d.id == "b")
                .map(|d| d.url.as_str())
                .collect();
            let resolved = ctx.get_reference_url("b");
            let unused = crate::rules::MD053LinkImageReferenceDefinitions::default()
                .check(&ctx)
                .unwrap()
                .iter()
                .any(|w| w.message.contains("[b]"));
            // MD057 checks the definition references resolve to.
            let checked = crate::rules::MD057ExistingRelativeLinks::default()
                .with_path(dir.path())
                .check(&ctx)
                .unwrap()
                .iter()
                .any(|w| w.message.contains("'missing-b.md'"));
            if listed != *defined
                || resolved != defined.first().copied()
                || unused == defined.is_empty()
                || checked != (defined.first() == Some(&"missing-b.md"))
            {
                wrong.push(format!(
                    "{content:?}: listed {listed:?}, resolved {resolved:?}, MD053 {unused}, MD057 {checked}"
                ));
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }
}

// ---------------------------------------------------------------------------
// A definition indented four or more columns inside a list item, or written
// on the list-marker line, is a definition the parser reads. Text that only
// looks like one is not listed.
mod container_definitions {
    use super::*;

    /// Each listed definition as (line, id, written text).
    fn listed(content: &str) -> Vec<(usize, String, String)> {
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        ctx.reference_definitions()
            .iter()
            .map(|def| {
                (
                    def.line,
                    def.id.clone(),
                    content[def.byte_offset..def.byte_end].to_string(),
                )
            })
            .collect()
    }

    fn definition(line: usize, id: &str, text: &str) -> (usize, String, String) {
        (line, id.to_string(), text.to_string())
    }

    #[test]
    fn list_shaped_text_in_front_matter_is_not_a_definition() {
        for content in [
            "---\nsummary: |\n  - [a]: /u\n---\n\n[look](/u)\n",
            "---\nsummary: |\n    [a]: /u\n---\n",
            "---\nnote: |\n  first\n\n  [a]: /u\n---\n\n[look](/u)\n",
            "+++\nnote = \"\"\"\n[a]: /u\n\"\"\"\n+++\n",
        ] {
            assert_eq!(listed(content), vec![], "{content:?}");
        }
        // Control: the same text in the body is a definition.
        assert_eq!(
            listed("---\ntitle: x\n---\n\n- [a]: /u\n"),
            vec![definition(5, "a", "[a]: /u")]
        );
    }

    #[test]
    fn deeply_indented_and_marker_line_definitions_are_listed() {
        for (content, expected) in [
            (
                "# T\n\n- a\n  - b\n\n    [u]: https://example.com\n",
                definition(6, "u", "[u]: https://example.com"),
            ),
            (
                "# T\n\n1. a\n   - b\n\n     [u]: https://example.com \"t\"\n",
                definition(6, "u", "[u]: https://example.com \"t\""),
            ),
            (
                "# T\n\n- a\n\n\t[u]: https://example.com\n",
                definition(5, "u", "[u]: https://example.com"),
            ),
            (
                "# T\n\n- a\n  - b\n\n    [u]:\n    https://example.com\n",
                definition(6, "u", "[u]:\n    https://example.com"),
            ),
            (
                "# T\n\n- [u]: https://example.com\n",
                definition(3, "u", "[u]: https://example.com"),
            ),
            (
                "# T\n\n> - [u]: https://example.com\n",
                definition(3, "u", "[u]: https://example.com"),
            ),
            (
                "# T\n\n- > [u]: https://example.com\n",
                definition(3, "u", "[u]: https://example.com"),
            ),
            (
                "# T\n\n- a\n  - b\n\n    [u]: https://example.com\n    \"t\"\n",
                definition(6, "u", "[u]: https://example.com\n    \"t\""),
            ),
        ] {
            assert_eq!(listed(content), vec![expected], "{content:?}");
        }
    }

    #[test]
    fn a_repeated_deep_label_is_listed_each_time() {
        let content = "# T\n\n- a\n  - b\n\n    [u]: /a\n\n    [u]: /b\n";
        assert_eq!(
            listed(content),
            vec![definition(6, "u", "[u]: /a"), definition(8, "u", "[u]: /b")]
        );
    }

    #[test]
    fn indented_text_the_parser_does_not_read_as_a_definition_is_not_listed() {
        for content in [
            // A paragraph continuation and an indented code block.
            "text\n    [u]: /a\n",
            "# T\n\n    [u]: /a\n",
            // A blank label is no definition, and must not turn a neighbour into one.
            "- a\n\n  [ ]: /a\n    [u]: /b\n",
            "[ ]: /a\n",
            // The parser reads nothing here until the Jinja control lines are masked.
            "- a\n  - b\n\n    {% if ok %}\n    [u]: /url\n    {% endif %}\n",
        ] {
            assert!(
                pulldown_cmark::Parser::new_ext(content, crate::utils::rumdl_parser_options_for(content))
                    .reference_definitions()
                    .iter()
                    .next()
                    .is_none(),
                "the parser reads no definition: {content:?}"
            );
            assert_eq!(listed(content), vec![], "{content:?}");
        }
    }
}

/// The line numbers (1-based) holding a list item and the thematic breaks the
/// context reads, for one flavor.
fn list_and_break_lines(content: &str, flavor: MarkdownFlavor) -> (Vec<usize>, Vec<usize>) {
    let ctx = LintContext::new(content, flavor, None);
    let items = ctx
        .lines
        .iter()
        .enumerate()
        .filter(|(_, line)| line.list_item.is_some())
        .map(|(i, _)| i + 1)
        .collect();
    let breaks = ctx
        .lines
        .iter()
        .enumerate()
        .filter(|(_, line)| line.is_horizontal_rule)
        .map(|(i, _)| i + 1)
        .collect();
    (items, breaks)
}

#[test]
fn test_mdx_list_indented_under_a_paragraph_is_a_list() {
    // MDX has no indented code, so a list indented four or more columns under
    // a paragraph line is a list (compiled with @mdx-js/mdx: paragraph + list).
    for (content, expected) in [
        ("Text:\n    - a\n    - b\n", vec![2, 3]),
        ("Text:\n    * a\n    * b\n", vec![2, 3]),
        ("Text:\n    + a\n    + b\n", vec![2, 3]),
        ("Text:\n        - a\n        - b\n", vec![2, 3]),
        ("Text:\n    - a\n    - b\n    - c\n", vec![2, 3, 4]),
        ("Text:\n    1. a\n    2. b\n", vec![2, 3]),
        ("Text:\n    1) a\n    2) b\n", vec![2, 3]),
        ("- Text:\n      - a\n      - b\n", vec![1, 2, 3]),
        ("1. Text:\n       - a\n       - b\n", vec![1, 2, 3]),
        ("> Text:\n>     - a\n>     - b\n", vec![2, 3]),
        ("<div />\nText:\n    - a\n    - b\n", vec![3, 4]),
    ] {
        let (items, _) = list_and_break_lines(content, MarkdownFlavor::MDX);
        assert_eq!(items, expected, "{content:?}");
    }
}

#[test]
fn test_mdx_list_indented_under_a_paragraph_keeps_its_controls() {
    // A marker an ordered list cannot interrupt a paragraph with stays text.
    assert!(
        list_and_break_lines("Text:\n    7. a\n    8. b\n", MarkdownFlavor::MDX)
            .0
            .is_empty()
    );
    // Three spaces and a blank line were lists before and still are.
    assert_eq!(
        list_and_break_lines("Text:\n   - a\n   - b\n", MarkdownFlavor::MDX).0,
        vec![2, 3]
    );
    assert_eq!(
        list_and_break_lines("Text:\n\n    - a\n    - b\n", MarkdownFlavor::MDX).0,
        vec![3, 4]
    );
    // Standard flavor reads the four-space lines as the paragraph's text.
    assert!(
        list_and_break_lines("Text:\n    - a\n    - b\n", MarkdownFlavor::Standard)
            .0
            .is_empty()
    );
    assert!(
        list_and_break_lines("Text:\n    1. a\n    2. b\n", MarkdownFlavor::Standard)
            .0
            .is_empty()
    );
}

#[test]
fn test_mdx_tab_indented_list_under_a_paragraph_keeps_the_commonmark_reading() {
    // The MDX tree nests the second item of `Text:\n\t- a\n\t- b` inside the
    // first, where @mdx-js/mdx makes them siblings, so the lines are not
    // placed from it: MD005 and MD007 would otherwise rewrite them into a list
    // that renders differently.
    for content in [
        "Text:\n\t- a\n\t- b\n",
        "Text:\n\t1. a\n\t2. b\n",
        "Text:\n  \t- a\n  \t- b\n",
    ] {
        let (items, _) = list_and_break_lines(content, MarkdownFlavor::MDX);
        assert!(items.is_empty(), "{content:?}: {items:?}");
    }
}

#[test]
fn test_mdx_list_in_a_jsx_element_keeps_the_commonmark_reading() {
    // The children of a JSX element are not lifted to a list by this reading.
    let (items, _) = list_and_break_lines("<div>\nText:\n    - a\n    - b\n</div>\n", MarkdownFlavor::MDX);
    assert!(items.is_empty(), "{items:?}");
}

#[test]
fn test_mdx_thematic_break_indented_under_a_paragraph() {
    // Compiled with @mdx-js/mdx: paragraph + <hr/>.
    for (content, line) in [
        ("Text:\n    ***\n", 2),
        ("Text:\n        ***\n", 2),
        ("Text:\n\t***\n", 2),
        ("- Text:\n\n      ***\n", 3),
        ("[^a]: o\n\n        ***\n\nref[^a]\n", 3),
        ("<div />\nText:\n    ***\n", 3),
    ] {
        let (_, breaks) = list_and_break_lines(content, MarkdownFlavor::MDX);
        assert_eq!(breaks, vec![line], "{content:?}");
    }
}

#[test]
fn test_mdx_indented_dashes_under_a_paragraph_underline_it() {
    // Compiled with @mdx-js/mdx: <h2>Text:</h2>, not a break.
    let (_, breaks) = list_and_break_lines("Text:\n    ---\n", MarkdownFlavor::MDX);
    assert!(breaks.is_empty(), "{breaks:?}");
}

#[test]
fn test_mdx_thematic_break_flag_stands_for_the_whole_line() {
    // A break sharing its line with a container marker is not a flagged line,
    // since a fix that deletes the line would delete the marker with it.
    for content in ["See [^a].\n\n[^a]: ***\n\n# Next\n", "- ***\n", "- a\n\n  - ***\n"] {
        let (_, breaks) = list_and_break_lines(content, MarkdownFlavor::MDX);
        assert!(breaks.is_empty(), "{content:?}: {breaks:?}");
    }
}

#[test]
fn test_thematic_break_indented_under_a_paragraph_is_text_outside_mdx() {
    for flavor in [MarkdownFlavor::Standard, MarkdownFlavor::MkDocs] {
        let (_, breaks) = list_and_break_lines("Text:\n    ***\n", flavor);
        assert!(breaks.is_empty(), "{flavor:?}");
    }
}

#[test]
fn test_mdx_footnote_text_is_not_a_list_item() {
    // @mdx-js/mdx has no footnotes, so `[^a]: *   foo` is paragraph text, while
    // the bundled tree reads an item in the definition.
    for content in ["[^a]: *   foo\n", "[^a]: 1. foo\n"] {
        let (items, _) = list_and_break_lines(content, MarkdownFlavor::MDX);
        assert!(items.is_empty(), "{content:?}: {items:?}");
    }
}

#[test]
fn test_mdx_break_inside_an_unplaced_tab_item_is_not_flagged() {
    // The break belongs to the tab-indented item, which is left unplaced, so
    // the break must not read as a top-level one.
    let (items, breaks) = list_and_break_lines("Text:\n\t- a\n\n      ***\n\n# Next\n", MarkdownFlavor::MDX);
    assert!(items.is_empty(), "{items:?}");
    assert!(breaks.is_empty(), "{breaks:?}");
}

#[test]
fn test_mdx_a_tab_in_one_item_keeps_the_commonmark_reading_of_the_whole_list() {
    // @mdx-js/mdx reads these as one list. The bundled tree nests the tab
    // item, so placing only the space-indented items would split the list.
    for content in [
        "Text:\n    * foo\n\t* b\n",
        "Text:\n\t* b\n    * foo\n",
        "Text:\n    * foo\n\t\t* b\n",
        "Text:\n    * foo\n    * c\n\t* b\n",
    ] {
        let (items, _) = list_and_break_lines(content, MarkdownFlavor::MDX);
        assert!(items.is_empty(), "{content:?}: {items:?}");
    }
    // Control: without a tab the same list is placed.
    let (items, _) = list_and_break_lines("Text:\n    * foo\n    * b\n", MarkdownFlavor::MDX);
    assert_eq!(items, vec![2, 3]);
    // A separate list in the same document is unaffected.
    let (items, _) = list_and_break_lines("Text:\n\t* b\n\nMore:\n\n    * x\n    * y\n", MarkdownFlavor::MDX);
    assert_eq!(items, vec![6, 7]);
}

#[test]
fn reference_definition_matches_labels_the_way_commonmark_does() {
    let content =
        "[a][My\n   Label] [b][STRASSE]\n\n[my label]: ./one.md\n[straße]: ./two.md\n[my  label]: ./later.md\n";
    let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);

    assert_eq!(ctx.reference_definition("MY   label").unwrap().url, "./one.md");
    assert_eq!(ctx.reference_definition("my\tlabel").unwrap().url, "./one.md");
    assert_eq!(ctx.reference_definition("STRASSE").unwrap().url, "./two.md");
    assert!(ctx.reference_definition("mylabel").is_none());
    assert!(ctx.reference_definition("my label two").is_none());
}

mod definition_reading {
    use super::*;

    fn defs(content: &str) -> Vec<ReferenceDef> {
        LintContext::new(content, MarkdownFlavor::Standard, None)
            .reference_definitions()
            .to_vec()
    }

    #[test]
    fn trailing_whitespace_after_the_destination_is_part_of_no_value() {
        for (content, end) in [
            ("[u]: /url  \n", "[u]: /url".len()),
            ("[u]: /url\t\n", "[u]: /url".len()),
            ("[u]: /url \t \n", "[u]: /url".len()),
            ("[u]: <a b>  \n", "[u]: <a b>".len()),
            ("[u]: /url \"t\"  \n", "[u]: /url \"t\"".len()),
            ("[u]: /url\x0b\n", "[u]: /url".len()),
        ] {
            let d = defs(content);
            assert_eq!(d.len(), 1, "{content:?} is a definition");
            assert_eq!(d[0].byte_end, end, "{content:?} extent excludes trailing whitespace");
        }
        assert_eq!(defs("[u]: /url  \n")[0].url, "/url");
        assert_eq!(defs("[u]: <a b>  \n")[0].destination, "a b");
        assert_eq!(defs("[u]: /url \"t\"  \n")[0].title.as_deref(), Some("t"));
    }

    #[test]
    fn trailing_whitespace_control_without_spaces_is_unchanged() {
        let d = defs("[u]: /url\n");
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].byte_end, "[u]: /url".len());
    }

    #[test]
    fn a_title_that_closes_on_a_later_line_is_read_whole() {
        let content = "[u]: /url \"title\nmore\"\n";
        let d = defs(content);
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].title.as_deref(), Some("title\nmore"));
        assert_eq!(d[0].byte_end, content.trim_end().len());
        assert_eq!(d[0].title_byte_start, Some(content.find('"').unwrap()));
        assert_eq!(d[0].title_byte_end, Some(content.trim_end().len()));
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        assert!(ctx.is_in_reference_def(content.find("more").unwrap()));
    }

    #[test]
    fn a_title_opened_on_the_next_line_closing_later_is_read_whole() {
        let content = "[u]: /url\n  \"title\n  more\"\n";
        let d = defs(content);
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].title.as_deref(), Some("title\nmore"));
        assert_eq!(d[0].byte_end, content.trim_end().len());
        assert_eq!(d[0].title_byte_start, Some(content.find('"').unwrap()));
        assert_eq!(d[0].title_byte_end, Some(content.trim_end().len()));
    }

    #[test]
    fn a_nonbreaking_space_after_a_title_is_not_a_title() {
        // The parser's whitespace set excludes U+00A0: on the destination line the
        // text after the destination is not a title, so no definition is read.
        assert!(defs("[u]: /url \"t\"\u{a0}\n").is_empty());
        // On the next line the definition stays `/url`, untitled.
        let d = defs("[u]: /url\n\"t\"\u{a0}\n");
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].title, None);
        assert_eq!(d[0].byte_end, "[u]: /url".len());
    }

    #[test]
    fn a_title_line_inside_a_nested_quote_is_not_a_title() {
        let d = defs("[u]: /url\n> \"t\n> b\"\n");
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].title, None);
        assert_eq!(d[0].byte_end, "[u]: /url".len());
    }

    #[test]
    fn a_literal_quote_marker_inside_a_quoted_title_is_kept() {
        let d = defs("> [u]: /url \"a\n>b\"\n");
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].title.as_deref(), Some("a\nb"));
    }

    #[test]
    fn character_references_in_a_one_line_title_are_decoded() {
        let d = defs("[u]: /url \"a&amp;b\"\n");
        assert_eq!(d[0].title.as_deref(), Some("a&b"));
    }

    #[test]
    fn an_indented_marker_run_on_the_destination_line_is_the_destination() {
        for (content, dest) in [("[u]:\n    >>\n", ">>"), ("[u]:\n    >\n", ">")] {
            let d = defs(content);
            assert_eq!(d.len(), 1, "{content:?}");
            assert_eq!(d[0].destination, dest, "{content:?}");
        }
    }

    #[test]
    fn an_unindented_marker_run_is_a_quote_not_a_destination() {
        assert!(defs("[u]:\n>>\n").is_empty());
        assert!(defs("[u]:\n >>\n").is_empty());
        assert!(defs("[u]:\n  >>\n").is_empty());
    }

    #[test]
    fn an_indented_marker_run_inside_containers() {
        let d = defs("- [u]:\n      >>\n");
        assert_eq!(d.len(), 1, "list item");
        assert_eq!(d[0].destination, ">>");
        let d = defs("> [u]:\n>     >>\n");
        assert_eq!(d.len(), 1, "blockquote");
        assert_eq!(d[0].destination, ">>");
        let d = defs("1. a\n\n   - b\n\n     [u]:\n         >>\n");
        assert_eq!(d.len(), 1, "nested list");
        assert_eq!(d[0].destination, ">>");
    }

    #[test]
    fn a_definition_the_baseline_reads_keeps_its_reading_in_mixed_stacks() {
        // The comment-reference exemption sees the written destination.
        let d = defs("1.  item\n\n    > [u]:\n    > &#35;\n");
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].url, "&#35;");
        assert_eq!(d[0].destination, "#");
        // A one-line title keeps its delimiters' range in a mixed stack.
        let content = "  > [u]:\n  > /url \"a   \n    >b\"\n";
        let d = defs(content);
        assert_eq!(d.len(), 1);
        assert!(d[0].title_byte_start.is_some());
        assert!(d[0].title_byte_end.is_some());
    }

    #[test]
    fn a_marker_indented_inside_a_quoted_title_is_literal_text() {
        let d = defs("> [u]: /url \"a\n>     >b\"\n");
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].title.as_deref(), Some("a\n>b"));
    }

    #[test]
    fn a_flavor_only_definition_decodes_character_references_as_the_parser_does() {
        let destination = |written: &str| {
            let content = format!("::: {{.note}}\n[u]: {written}\n:::\n");
            let ctx = LintContext::new(&content, MarkdownFlavor::Pandoc, None);
            let d = ctx.reference_definitions();
            assert_eq!(d.len(), 1, "{content:?} has one definition");
            d[0].destination.clone()
        };
        // More digits than the grammar allows stay literal.
        assert_eq!(destination("/p&#000000065;"), "/p&#000000065;");
        assert_eq!(destination("/p&#65;"), "/pA");
        assert_eq!(destination("/p&#128;"), "/p\u{80}");
        assert_eq!(destination("/p&#0;"), "/p\u{fffd}");
        // The escaped ampersand is literal and opens no reference.
        assert_eq!(destination("/p&a\\&amp;y"), "/p&a&amp;y");
    }

    #[test]
    fn a_fallback_link_keeps_its_written_destination() {
        let content = "!!! note\n\n    [t](/p&#32;q)\n";
        let ctx = LintContext::new(content, MarkdownFlavor::MkDocs, None);
        assert_eq!(ctx.links().len(), 1);
        assert_eq!(ctx.links()[0].url, "/p&#32;q");
    }

    #[test]
    fn a_marker_indented_in_a_title_outside_a_quote_is_literal_text() {
        let d = defs("[u]: /url \"a\n    >b\"\n");
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].title.as_deref(), Some("a\n>b"));
    }

    #[test]
    fn a_flavor_only_title_decodes_from_the_written_text() {
        let content = "::: {.note}\n[u]: /a( \"x\\&amp;y\"\n:::\n";
        let ctx = LintContext::new(content, MarkdownFlavor::Pandoc, None);
        let d = ctx.reference_definitions();
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].title.as_deref(), Some("x&amp;y"));
    }

    #[test]
    fn a_title_in_a_quote_nested_in_a_list_is_the_parsers_title() {
        for content in [
            "- a\n\n    > [u]: /url \"a\n    > b\"\n",
            "- a\n\n  > [u]: /url \"a\n  > b\"\n",
            "1. a\n\n   > [u]: /url \"a\n   > b\"\n",
            "- a\n\n    > [u]: /url \"a\n    >     >b\"\n",
        ] {
            let parser = pulldown_cmark::Parser::new_ext(content, crate::utils::rumdl_parser_options_for(content));
            let expected = parser
                .reference_definitions()
                .iter()
                .next()
                .map(|(_, definition)| definition.title.as_ref().map(ToString::to_string));
            let d = defs(content);
            assert_eq!(d.len(), 1, "{content:?}");
            assert_eq!(Some(d[0].title.clone()), expected, "{content:?}");
        }
    }

    #[test]
    fn a_destination_with_a_nonbreaking_space_is_prose_to_mkdocs() {
        let listed = |content: &str, flavor| LintContext::new(content, flavor, None).reference_definitions().len();
        for content in ["[u]: /one\u{a0}two\n", "[u]:\n  /one\u{a0}two\n", "[u]: <one two>\n"] {
            assert_eq!(listed(content, MarkdownFlavor::Standard), 1, "{content:?}");
            assert_eq!(listed(content, MarkdownFlavor::MkDocs), 0, "{content:?}");
        }
        assert_eq!(listed("[u]: /one-two\n", MarkdownFlavor::MkDocs), 1);
        assert_eq!(listed("[u]:\n  </one-two>\n", MarkdownFlavor::MkDocs), 1);
    }

    #[test]
    fn a_control_character_after_a_definition_is_prose_to_mkdocs() {
        let listed = |content: &str| {
            LintContext::new(content, MarkdownFlavor::MkDocs, None)
                .reference_definitions()
                .len()
        };
        for content in ["[u]: /url\u{b}\n", "[u]: /url \u{c}\n", "[u]: /url \"t\"\u{b}\n"] {
            assert_eq!(listed(content), 0, "{content:?}");
        }
        for content in ["[u]: /url\t\n", "[u]: /url  \r\n", "[u]: /url \"t\" \n", "[u]: /url"] {
            assert_eq!(listed(content), 1, "{content:?}");
        }
        // On a line of its own, the title alone becomes prose.
        for content in ["[u]: /url\n\"t\"\u{b}\n", "> [u]: /url\n> \"t\"\u{c}\n"] {
            let ctx = LintContext::new(content, MarkdownFlavor::MkDocs, None);
            let read = ctx
                .reference_definitions()
                .iter()
                .map(|d| (d.title.clone(), d.title_byte_start, &content[d.byte_offset..d.byte_end]))
                .collect::<Vec<_>>();
            assert_eq!(read, [(None, None, "[u]: /url")], "{content:?}");
        }
    }

    #[test]
    fn a_control_character_before_a_destination_or_title_is_prose_to_mkdocs() {
        let read = |content: &str| {
            let ctx = LintContext::new(content, MarkdownFlavor::MkDocs, None);
            ctx.reference_definitions()
                .iter()
                .map(|d| (d.title.clone(), content[d.byte_offset..d.byte_end].to_string()))
                .collect::<Vec<_>>()
        };
        for content in [
            "[u]: /url\u{b}\"t\"\n",
            "[u]:\u{b}/url\n",
            "[u]:\u{c}/url \"t\"\n",
            "[u]: /url \u{b} \"t\"\n",
        ] {
            assert_eq!(read(content), [], "{content:?}");
        }
        for (content, title, source) in [
            ("[u]: /url\t\"t\"\n", Some("t"), "[u]: /url\t\"t\""),
            ("[u]:\t/url\n", None, "[u]:\t/url"),
            ("[u]:\n  /url\n", None, "[u]:\n  /url"),
            // On a line of its own, the title alone becomes prose.
            ("[u]: /url\n\u{b}\"t\"\n", None, "[u]: /url"),
        ] {
            assert_eq!(
                read(content),
                [(title.map(str::to_string), source.to_string())],
                "{content:?}"
            );
        }
    }

    #[test]
    fn mkdocs_reads_a_title_on_the_next_line_greedily() {
        let read = |content: &str, flavor| {
            LintContext::new(content, flavor, None)
                .reference_definitions()
                .iter()
                .map(|d| (d.title.clone(), content[d.byte_offset..d.byte_end].to_string()))
                .collect::<Vec<_>>()
        };
        let one = |title: Option<&str>, source: &str| vec![(title.map(str::to_string), source.to_string())];
        for (content, title, source) in [
            (
                "[a]: /one\n\"A \"quoted\" title\"\n",
                "A \"quoted\" title",
                "[a]: /one\n\"A \"quoted\" title\"",
            ),
            ("[a]: /one\n  'x'\n", "x", "[a]: /one\n  'x'"),
            ("[a]: /one\n(a) (b)\n", "a) (b", "[a]: /one\n(a) (b)"),
            ("[a]: /one\n\t\"x\"  \r\n", "x", "[a]: /one\n\t\"x\""),
            (
                "> [a]: /one\n> \"x \"y\" z\"\n",
                "x \"y\" z",
                "[a]: /one\n> \"x \"y\" z\"",
            ),
            // A lazy line with fewer quote markers still continues the quote.
            ("> [a]: /one\n\"x\"\n", "x", "[a]: /one\n\"x\""),
            // The title is decoded like every other definition title.
            (
                "[a]: /one\n\"A &amp; \\* \"q\"\"\n",
                "A & * \"q\"",
                "[a]: /one\n\"A &amp; \\* \"q\"\"",
            ),
        ] {
            assert_eq!(
                read(content, MarkdownFlavor::MkDocs),
                one(Some(title), source),
                "{content:?}"
            );
        }
        // CommonMark reads no title where the greedy match spans an inner delimiter.
        for content in ["[a]: /one\n\"A \"quoted\" title\"\n", "[a]: /one\n(a) (b)\n"] {
            assert_eq!(
                read(content, MarkdownFlavor::Standard),
                one(None, "[a]: /one"),
                "{content:?}"
            );
        }
        for content in [
            "[a]: /one\n\"x\" more\n",
            "[a]: /one\n\"x'\n",
            "[a]: /one\n\"x)\n",
            "[a]: /one\n\u{a0}\"x\"\n",
            "[a]: /one\n\n\"x\"\n",
            "[a]: /one\n\"\n",
            // A quote marker the definition's line lacks opens a new quote.
            "[a]: /one\n> \"x\"\n",
            "- [a]: /one\n  > \"x\"\n",
        ] {
            assert_eq!(
                read(content, MarkdownFlavor::MkDocs),
                one(None, "[a]: /one"),
                "{content:?}"
            );
        }
        assert_eq!(
            read("> [a]: /one\n> > \"x\"\n", MarkdownFlavor::MkDocs),
            one(None, "[a]: /one")
        );
    }

    #[test]
    fn a_title_spanning_lines_is_prose_to_mkdocs() {
        let read = |content: &str, flavor| {
            LintContext::new(content, flavor, None)
                .reference_definitions()
                .iter()
                .map(|d| {
                    let title_range = d.title_byte_start.zip(d.title_byte_end);
                    (
                        d.title.clone(),
                        title_range,
                        content[d.byte_offset..d.byte_end].to_string(),
                    )
                })
                .collect::<Vec<_>>()
        };
        // Opened on the line of the destination, the title takes the definition with it.
        for content in [
            "[u]: /url \"title\nmore\"\n",
            "[u]:\n  /url \"title\n  more\"\n",
            "[u]: /url \"title\rmore\"\n",
        ] {
            assert_eq!(read(content, MarkdownFlavor::Standard).len(), 1, "{content:?}");
            assert_eq!(read(content, MarkdownFlavor::MkDocs), [], "{content:?}");
        }
        // Opened on a line of its own, it is prose after an untitled definition.
        for (content, definition) in [
            ("[u]: /url\n  \"title\n  more\"\n", "[u]: /url"),
            ("[u]: /url\r\n\"title\r\nmore\"\r\n", "[u]: /url"),
            ("> [u]: /url\n> \"title\n> more\"\n", "[u]: /url"),
        ] {
            let standard = read(content, MarkdownFlavor::Standard);
            assert_eq!(standard.len(), 1, "{content:?}");
            assert_eq!(
                standard[0].0.as_deref().map(|t| t.contains("more")),
                Some(true),
                "{content:?}"
            );
            assert!(standard[0].1.is_some(), "{content:?}");
            assert_eq!(
                read(content, MarkdownFlavor::MkDocs),
                [(None, None, definition.to_string())],
                "{content:?}"
            );
        }
        // A title on the line after the destination is one line.
        let one_line = read("[u]: /url\n    \"title\"\n", MarkdownFlavor::MkDocs);
        assert_eq!(one_line.len(), 1);
        assert_eq!(one_line[0].0.as_deref(), Some("title"));
    }

    #[test]
    fn kramdown_reads_a_definition_from_one_line() {
        let read = |content: &str, flavor| {
            LintContext::new(content, flavor, None)
                .reference_definitions()
                .iter()
                .map(|d| (d.title.clone(), content[d.byte_offset..d.byte_end].to_string()))
                .collect::<Vec<_>>()
        };
        // A title spanning lines, a destination after the label's line and a label
        // holding `]` make prose of the whole definition.
        for content in [
            "[u]: /url \"title\nmore\"\n",
            "[u]: /url 'title\nmore'\n",
            "[u]:\n  /url\n",
            "[u]:\n  /url \"title\"\n",
            "[u\\]v]: /url\n",
        ] {
            assert_eq!(read(content, MarkdownFlavor::Standard).len(), 1, "{content:?}");
            assert_eq!(read(content, MarkdownFlavor::Kramdown), [], "{content:?}");
        }
        // Opened on a line of its own, such a title is prose after an untitled definition.
        for content in ["[u]: /url\n  \"title\n  more\"\n", "> [u]: /url\n> \"title\n> more\"\n"] {
            assert_eq!(
                read(content, MarkdownFlavor::Kramdown),
                [(None, "[u]: /url".to_string())],
                "{content:?}"
            );
        }
        // A title on one line, also the line after the destination, is read.
        for (content, written) in [
            ("[u]: /url \"title\"\n", "[u]: /url \"title\""),
            ("[u]: /url\n  \"title\"\n", "[u]: /url\n  \"title\""),
            ("- [u]: /url \"title\"\n", "[u]: /url \"title\""),
        ] {
            assert_eq!(
                read(content, MarkdownFlavor::Kramdown),
                [(Some("title".to_string()), written.to_string())],
                "{content:?}"
            );
        }
    }
}

#[test]
fn test_mdx_list_in_jsx_reads_every_item_including_the_first() {
    // MDX has no indented code, so the items of a list inside a component are
    // items at any indentation; the first one must not depend on whether
    // CommonMark reads its line as code.
    let item_lines = |content: &str| list_and_break_lines(content, MarkdownFlavor::MDX).0;
    for indent in [2, 3, 4, 6, 8] {
        let pad = " ".repeat(indent);
        for (before, first) in [
            // Directly under a blank line after the tag, one paragraph, two paragraphs.
            ("<Note>\n\n", 3),
            ("<Note>\n  Choose one:\n\n", 4),
            ("<Note>\n  First.\n\n  Second.\n\n", 6),
        ] {
            for markers in [["-", "-", "-"], ["*", "*", "*"], ["1.", "2.", "3."]] {
                let mut items = String::new();
                for m in markers {
                    items.push_str(&format!("{pad}{m} item\n"));
                }
                let content = format!("{before}{items}</Note>\n");
                assert_eq!(
                    item_lines(&content),
                    vec![first, first + 1, first + 2],
                    "indent {indent}: {content:?}"
                );
            }
        }
    }
}

#[test]
fn test_jsx_list_root_reads_elements_open_at_the_line_start() {
    // `{unclosed` leaves no MDX parse, so the tag scan answers instead.
    for ending in ["", "\n{unclosed\n"] {
        for (content, expected) in [
            ("- <Pic />\n- <Pic />\n  - c\n", [None, None, None]),
            ("- <Pic>a</Pic>\n- <Pic>b</Pic>\n  - c\n", [None, None, None]),
            (
                "<A>\n\n  - <Pic />\n  - <Pic />\n  - c\n\n</A>\n",
                [Some(3), Some(3), Some(3)],
            ),
        ] {
            let content = format!("{content}{ending}");
            let ctx = LintContext::new(&content, MarkdownFlavor::MDX, None);
            let first = if expected[0].is_some() { 3 } else { 1 };
            let roots: Vec<_> = (first..first + 3).map(|line| ctx.jsx_list_root(line)).collect();
            assert_eq!(roots, expected, "{content:?}");
        }

        // The line that opens an element starts outside it, the closing line inside.
        let content = format!("- <A>\n  text\n  </A>\n- <Pic />\n{ending}");
        let ctx = LintContext::new(&content, MarkdownFlavor::MDX, None);
        let starts: Vec<_> = ctx.lines[..4].iter().map(|line| line.jsx_element.is_some()).collect();
        assert_eq!(starts, [false, true, true, false], "{content:?}");

        // Each line has the innermost element, and the outer one again after it.
        let content = format!("<A>\n\n<B>\n\n- x\n\n</B>\n<B>\n\n- y\n\n</B>\n\n- z\n\n</A>\n{ending}");
        let ctx = LintContext::new(&content, MarkdownFlavor::MDX, None);
        let [outer, first, second, after] = [3, 5, 10, 14].map(|line| ctx.lines[line - 1].jsx_element);
        assert!(outer.is_some() && first.is_some() && second.is_some(), "{content:?}");
        assert!(first != outer && second != outer && first != second, "{content:?}");
        assert_eq!(after, outer, "{content:?}");
    }
}

#[test]
fn test_mdx_list_in_jsx_controls() {
    let item_lines = |content: &str, flavor| list_and_break_lines(content, flavor).0;
    // The same text outside a component keeps its CommonMark reading: four
    // columns after a blank line is indented code, in a flavor with code.
    assert!(item_lines("Text.\n\n    - a\n    - b\n", MarkdownFlavor::Standard).is_empty());
    // Directly under the opening tag the lines belong to the HTML block
    // CommonMark opens, and stay unread (deliberate, unchanged).
    assert!(item_lines("<Note>\n    - a\n    - b\n</Note>\n", MarkdownFlavor::MDX).is_empty());
    // Nested components, and a list after a component's closing tag.
    assert_eq!(
        item_lines(
            "<A>\n  <B>\n\n    - a\n    - b\n  </B>\n</A>\n\n    - c\n",
            MarkdownFlavor::MDX
        ),
        vec![4, 5, 9]
    );
}

#[test]
fn test_mdx_indented_break_in_jsx_is_a_horizontal_rule() {
    // MDX has no indented code, so a break indented four or more columns inside
    // a component is a break, as it is outside one.
    for (content, line) in [
        ("<Note>\n\n    ***\n</Note>\n", 3),
        ("<Note>\n\n  Para.\n\n    ---\n</Note>\n", 5),
        ("<Note>\n\n        ___\n</Note>\n", 3),
        ("<Note>\n\n  ***\n</Note>\n", 3),
        ("Text.\n\n    ***\n", 3),
    ] {
        let ctx = LintContext::new(content, MarkdownFlavor::MDX, None);
        assert_eq!(horizontal_rule_line(&ctx), Some(line), "{content:?}");
    }
    // Controls: the same lines in Standard are code, and text is not a break.
    let ctx = LintContext::new("<Note>\n\n    ***\n</Note>\n", MarkdownFlavor::Standard, None);
    assert_eq!(horizontal_rule_line(&ctx), None);
    let ctx = LintContext::new("<Note>\n\n    ***x\n</Note>\n", MarkdownFlavor::MDX, None);
    assert_eq!(horizontal_rule_line(&ctx), None);
}

/// Every rule reads a document as if the body of a `highlight` shortcode were
/// plain words, whatever is written in it.
mod highlight_bodies {
    use super::*;

    const BODIES: [&str; 32] = [
        "```",
        "~~~md\n# a",
        "<!-- a",
        "<div>\n<pre>",
        "$$\na",
        "`a",
        "[^1]: a\n\n[^2]: b",
        "[ref]: https://example.com/a\n[other]: b",
        "- a\n  - b",
        "> a",
        "# a\n\n### b",
        "    a\n\n    b",
        "a\n===",
        "| a | b |\n| - | - |",
        "$`a",
        "[missing]: u",
        "{% raw %}",
        "text\n{% if a %}",
        "<!-- rumdl-disable -->",
        "%% a",
        ":::",
        "::: note",
        "/// note",
        "{::comment}",
        "<div markdown=\"1\">",
        "!!! note",
        "---\na: b",
        "+---+\n| a |",
        "$a",
        "<b title=\"",
        "[a](<b",
        "*a [b",
    ];

    const FLAVORS: [MarkdownFlavor; 12] = [
        MarkdownFlavor::Standard,
        MarkdownFlavor::Hugo,
        MarkdownFlavor::Kramdown,
        MarkdownFlavor::Obsidian,
        MarkdownFlavor::MkDocs,
        MarkdownFlavor::Pandoc,
        MarkdownFlavor::Quarto,
        MarkdownFlavor::MyST,
        MarkdownFlavor::AzureDevOps,
        MarkdownFlavor::MDX,
        MarkdownFlavor::MDG,
        MarkdownFlavor::GhAw,
    ];

    /// Text in one paragraph with the shortcode, on both sides of it.
    const TOUCHING_BEFORE: &str = "# Title\n\nA “b” `c  d` and [e][f]  g:\n";
    const TOUCHING_AFTER: &str = "\nThen `c  d`, $x  y$ and “b” $`c  d`$  [g][missing] in <b>h</b>, *i* and k* at https://example.com/x here… ](v)\n> quote [f]\n\n[^1]: a\n\n[f]: https://example.com/f\n";

    /// Text whose reading a body could change, on both sides of it.
    const BEFORE: &str = "# Title\n\nA [link][ref], a $x$ and a note[^2].\n\n";
    const AFTER: &str = "\n\n## Next  part ##\n\nA line\\\nand [another][other] with $y$ , a note[^1] and `code`.\n\n#### Deeper\n\n* one\nlazy\n* two\n\n> quote\nlazy\n\n$$\nz  =  1\n$$\n\n    indented  code\n\n```c\nx\n```\n\n~~~\ny\n~~~\nA “quoted” [ref] and https://example.com/x here…\n\n### Ends. <!-- c -->\n\nA [b][missing] and [missing], cost $`c  d`$ \"x\".\n\nText\n{% if a %}\n[ref]: https://example.com/again\n{% endif %}\n\n[^1]: First  note\n    # Heading in note\n[^2]: Second.\n\n[ref]: https://example.com/ref\n[other]: <https://example.com/оther>\n";

    /// One test for each flavor and configuration, so they run in parallel. The
    /// `match` fails to compile when a flavor is missing.
    macro_rules! a_body_changes_no_warning_outside_it {
        ($($name:ident: $flavor:ident,)*) => {
            const _: fn(MarkdownFlavor) = |flavor| match flavor {
                $(MarkdownFlavor::$flavor => (),)*
            };

            mod default_styles {
                use super::*;
                $(#[test]
                fn $name() {
                    assert_bodies_are_opaque_with_default_styles(MarkdownFlavor::$flavor);
                })*
            }

            mod explicit_styles {
                use super::*;
                $(#[test]
                fn $name() {
                    assert_bodies_are_opaque_with_explicit_styles(MarkdownFlavor::$flavor);
                })*
            }
        };
    }

    a_body_changes_no_warning_outside_it! {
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

    fn assert_bodies_are_opaque_with_default_styles(flavor: MarkdownFlavor) {
        assert_bodies_are_opaque(
            &crate::config::Config::default(),
            flavor,
            &[
                "MD001", "MD003", "MD022", "MD034", "MD046", "MD048", "MD052", "MD064", "MD067", "MD095",
            ],
        );
    }

    fn assert_bodies_are_opaque_with_explicit_styles(flavor: MarkdownFlavor) {
        let styled = toml::from_str(
            "[MD003]\nstyle = \"setext_with_atx\"\n[MD004]\nstyle = \"plus\"\n[MD035]\nstyle = \"***\"\n\
             [MD046]\nstyle = \"fenced\"\n[MD048]\nstyle = \"backtick\"\n[MD063]\nstyle = \"title_case\"\n\
             [MD013]\nreflow = true\nreflow-mode = \"normalize\"\n",
        )
        .unwrap();
        assert_bodies_are_opaque(&styled, flavor, &["MD003", "MD004", "MD013", "MD046", "MD048", "MD063"]);
    }

    /// Runs every rule on each body and on plain words of the same shape. The body
    /// stays as it is and the text around it gets the same warnings and fixes.
    /// `reporting` names rules that must have something to report, as evidence that
    /// the comparison covers them.
    fn assert_bodies_are_opaque(config: &crate::config::Config, flavor: MarkdownFlavor, reporting: &[&str]) {
        let rules = crate::rules::all_rules(config);
        let mut seen = std::collections::BTreeSet::new();
        let mut differ = Vec::new();
        let edited = std::cell::RefCell::new(Vec::new());
        for body in BODIES {
            let plain: String = body.chars().map(|c| if c.is_whitespace() { c } else { 'x' }).collect();
            for (before, after) in [(BEFORE, AFTER), (TOUCHING_BEFORE, TOUCHING_AFTER)] {
                let read = |body: &str| {
                    let source = format!("{before}{{{{< highlight c >}}}}\n{body}\n{{{{< /highlight >}}}}{after}");
                    let first = before.lines().count() + 2;
                    let last = first + body.lines().count() - 1;
                    let ctx = LintContext::new(&source, flavor, None);
                    rules
                        .iter()
                        .map(|rule| {
                            // A rule without a fix reports that as an error.
                            let fixed = rule.fix(&ctx).unwrap_or_else(|_| source.clone());
                            let highlight = |body: &str| format!("\n{body}\n{{{{< /highlight >}}}}");
                            if !fixed.contains(&highlight(body)) {
                                edited.borrow_mut().push(format!("{flavor:?} {body:?} {}", rule.name()));
                            }
                            let warnings = rule
                                .check(&ctx)
                                .unwrap()
                                .into_iter()
                                .filter(|warning| !(first..=last).contains(&warning.line))
                                .map(|warning| {
                                    let fix = warning.fix.map(|fix| (fix.range, fix.replacement));
                                    (rule.name(), warning.line, warning.column, warning.message, fix)
                                })
                                .collect::<Vec<_>>();
                            (warnings, fixed.replacen(&highlight(body), "", 1))
                        })
                        .collect::<Vec<_>>()
                };
                for ((actual, expected), rule) in read(body).into_iter().zip(read(&plain)).zip(&rules) {
                    seen.extend(expected.0.iter().map(|warning| warning.0));
                    if actual != expected {
                        let name = rule.name();
                        differ.push(format!(
                            "{name} {flavor:?} {body:?}\n  got  {actual:?}\n  want {expected:?}"
                        ));
                    }
                }
            }
        }
        let edited = edited.into_inner();
        assert!(differ.is_empty(), "{}\nedited: {edited:#?}", differ.join("\n"));
        assert!(edited.is_empty(), "{edited:#?}");
        // MDX has no indented code for MD046 to report.
        let exempt = (flavor == MarkdownFlavor::MDX).then_some("MD046");
        for rule in reporting.iter().filter(|rule| Some(**rule) != exempt) {
            assert!(seen.contains(rule), "{rule} reported nothing: {seen:?}");
        }
    }

    /// Documents where code touches the Markdown around it, or opens something
    /// that only a rule's own scan of the text would follow past the shortcode.
    const TIGHT: [&str; 39] = [
        "# T\n\n[a]: z\n\n| a |\n|---|\n{{< highlight c >}}1. a\n1. b\n{{< /highlight >}}\n",
        "# T\n\n[a]: z\n\ntext\n{{< highlight c >}}\n<!-- a\n{{< /highlight >}}\n\n[a]: v\n[^1]: note\n",
        "[^1]: d\n{{< highlight c >}}<A b={c}>\n{{< /highlight >}}\n",
        "---\nt: a\n---\n\n$$\na\n{{< highlight c >}}$${{< /highlight >}} <b>bold</b>\n",
        "<b title=\"{{< highlight c >}}{% raw %}{{< /highlight >}}\n\n{% if a %}\n[j]: http://e.com\n{% endif %}\n\n[j] and [t][j]\n",
        "# T\n\n> a\n> {{< highlight c >}}\n> a\n> \n> <div>\n> {{< /highlight >}} text \"quoted\" -- and... so\n\nsee [^1] and [^2]\n\n# T\n",
        "    code\n\n{{< highlight c >}}\n<?a\n{{< /highlight >}} para\n[x]: http://e.com\nand [x] or [t][x]\n",
        "# T\n\n$$\na\n{{< highlight c >}}\n<script>\n{{< /highlight >}}\n\n# First\n\n[p](http://p\u{430}ypal.com) and <http://p\u{430}ypal.com>\n\n***\n",
        "# T\n\na $b {{< highlight c >}}&eacute;{{< /highlight >}}\n-->\n",
        // Code in a footnote, after a list, in a table and in a heading.
        "# T\n\nsee [^1]\n\n[^1]: d\n\n    {{< highlight c >}}\n    # a\n\n\n    * b  c\n    #d e\n    {{< /highlight >}}\n",
        "# T\n\n1. a\n{{< highlight c >}}\n```\n{{< /highlight >}}\n",
        "# T\n\n- a {{< highlight c >}}\n#x\n{{< /highlight >}}\n- b\n",
        "# T\n\n- a\n- b {{< highlight c >}}\n\n#x\n{{< /highlight >}}\n",
        "# T\n\n| a | b |\n|---|---|\n| c | {{< highlight c >}}\n#x\n{{< /highlight >}} |\n| d | e |\n",
        "# T\n\n| a | b |\n|---|---|\n| c | {{< highlight c >}}\n\n(x\n{{< /highlight >}}\n",
        "# T\n\npara\n{{< highlight c >}}#x\n{{< /highlight >}} | a | b |\n|---|---|\n| c | d |\n",
        "# T\n\npara\n{{< highlight c >}}#x\n{{< /highlight >}} | b |\n|---|---|\n| c | d |\n",
        "# T {{< highlight c >}}\n#x\n{{< /highlight >}}\n\ntext\n",
        "# T\n\ntext\n\n## U {{< highlight c >}}\n\n#x\n{{< /highlight >}}\n",
        "# T\n\na {{< highlight c >}}\n#x\n{{< /highlight >}}\n---\n\ntext\n",
        "# T\n\n> a {{< highlight c >}}\n> #x\n> {{< /highlight >}} b\n> c\n> ===\n\ntext\n",
        // Code on the line of the text around it.
        "# T\n\na {{< highlight c >}}x[^1]{{< /highlight >}} b\n",
        "# T\n\na {{< highlight c >}}x[^1]{{< /highlight >}} b[^2]\n\n[^2]: c\n",
        // Code that opens a tab set or an admonition.
        "# T\n\n{{< highlight c >}}\n<!-- tabs-open -->\n{{< /highlight >}}\n\n### Tab\n",
        "# T\n\n{{< highlight c >}}\n> #### a {: .info}\n{{< /highlight >}}\n\n#### Deep\n",
        "[^a]: b\n\nx {{< highlight c >}}<!--{{< /highlight >}} &eacute; \u{2026} [^a] \"c\" -- d...\n",
        "# T\n\n{{< highlight c >}}\n\n<!-- tabs-open -->\n{{< /highlight >}}\n\n### Tab\n\n<!-- tabs-close -->\n\n### Deep\n",
        "# T\n\n| a | b |\n|---|---|\n| c | {{< highlight c >}}\n::: a\n{{< /highlight >}} <div>\nx\n</div>\n\n[[wiki page]]\n",
        "# T\n\n[^1]: d\n    {{< highlight c >}}<pre>{{< /highlight >}} one \\! two \\- three\\\\\n\n    code\n",
        "$$\na\n{{< highlight c >}}\n~~~\n{{< /highlight >}} -->\n\n{: .c}\n\npara\n[x]: http://e.com\nand [x] or [t][x]\n",
        "# T\n\n[^1]: d\n    {{< highlight c >}}\n    a\n    \n    <div markdown>\n    {{< /highlight >}}\n&eacute; and &copy; here\n\n1. x\n3. y\n",
        "<div>\n{{< highlight c >}}\n\n<?a\n\n{{< /highlight >}}\n\nline one\\\nline two  \nline three\n",
        "# T\n\n{{< highlight c >}}\n$\n{{< /highlight >}}\n\na $x and\n\n- a\nb $5\n",
        "- a\n\n{{< highlight c >}}\n- b\nc\n\n***\n{{< /highlight >}}\n\ntext\n",
        "# T\n\n{{< highlight c >}}\n\n[a]: http://e.com\n[b c]: <\n{{< /highlight >}}\n\n<!-- a -->![][a]\n",
        // Code on one line that holds pipes or directives.
        "# T\n\n|{{< highlight c >}}a||`b{{< /highlight >}}|b|\n|---|---|\n|c|2|\n|*d {{< highlight c >}}a|b{{< /highlight >}} e*|1|\n",
        "# T\n\n|a|b|\n|---|---|\n|c|3|\n|d|2 {{< highlight c >}}\n|x|1|\n{{< /highlight >}}|1|\n",
        "# T\n\nx {{< highlight c >}}`<!-- rumdl-disable MD018 -->`{{< /highlight >}}  y\n\n##After\n",
        "# T\n\nx {{< highlight c >}}<!-- rumdl-disable -->{{< /highlight >}} `<!-- rumdl-disable -->`\n\n##After\n",
    ];

    #[test]
    fn code_that_touches_markdown_changes_no_report() {
        let options: crate::config::Config = toml::from_str(
            "[MD001]\nexdoc-headings = true\n[MD009]\nhard-break-style = \"backslash\"\n[MD099]\nnumeric = true\n\
             [MD013]\nreflow = true\nreflow-mode = \"normalize\"\nline-length = 40\n\
             [MD060]\nenabled = true\nstyle = \"aligned\"\n[MD096]\ncolumn = \"b\"\n",
        )
        .unwrap();
        let mut rules = crate::rules::all_rules(&crate::config::Config::default());
        rules.extend(crate::rules::all_rules(&options));
        // A container can move with its indentation, so only the text counts.
        let code = |text: &str| -> Vec<String> {
            let start = text.find("{{< highlight c >}}").expect("an opening tag") + 19;
            let end = start + text[start..].find("{{< /highlight >}}").expect("a closing tag");
            text[start..end]
                .split('\n')
                .map(|line| line.trim_matches([' ', '>']).to_string())
                .collect()
        };
        let mut wrong = Vec::new();
        for source in TIGHT {
            for flavor in FLAVORS {
                let ctx = LintContext::new(source, flavor, None);
                let plain = ctx.parser_input();
                assert_ne!(plain, source, "{flavor:?} reads no code");
                let plain_ctx = LintContext::new(plain, flavor, None);
                for rule in &rules {
                    let reports = |ctx: &LintContext| -> Vec<(usize, usize, usize, String)> {
                        let warnings = rule.check(ctx).unwrap();
                        let mut places: Vec<_> = warnings
                            .iter()
                            .map(|w| (w.line, w.column, w.end_column, w.message.clone()))
                            .collect();
                        places.sort_unstable();
                        places
                    };
                    let (got, want) = (reports(&ctx), reports(&plain_ctx));
                    if got != want {
                        wrong.push(format!(
                            "{} {flavor:?} {source:?}\n  got  {got:?}\n  want {want:?}",
                            rule.name()
                        ));
                    }
                    for fix in rule.check(&ctx).unwrap().into_iter().filter_map(|w| w.fix) {
                        let mut text = source.to_string();
                        text.replace_range(fix.range, &fix.replacement);
                        if code(&text) != code(source) {
                            wrong.push(format!(
                                "{} {flavor:?} has a quick fix that edits the code of {source:?}\n  {text:?}",
                                rule.name()
                            ));
                        }
                    }
                    let fixed = rule.fix(&ctx).unwrap_or_else(|_| source.to_string());
                    if code(&fixed) != code(source) {
                        wrong.push(format!(
                            "{} {flavor:?} edits the code of {source:?}\n  {fixed:?}",
                            rule.name()
                        ));
                    }
                }
            }
        }
        assert!(wrong.is_empty(), "{} wrong\n{}", wrong.len(), wrong.join("\n"));
    }

    /// What the parser reads around the code is the same whatever the code is,
    /// and each line of code is known to be code.
    #[test]
    fn code_changes_no_fact_about_the_document() {
        for source in TIGHT {
            for flavor in FLAVORS {
                let ctx = LintContext::new(source, flavor, None);
                let plain_ctx = LintContext::new(ctx.parser_input(), flavor, None);
                let facts = |ctx: &LintContext| {
                    format!(
                        "{:?}\n{:?}\n{:?}\n{:?}\n{:?}\n{:?}",
                        ctx.math_byte_ranges(),
                        ctx.math_spans()
                            .iter()
                            .map(|m| (m.byte_offset, m.byte_end))
                            .collect::<Vec<_>>(),
                        ctx.lazy_continuation_lines(),
                        ctx.parser_blocks().events,
                        ctx.code_blocks,
                        ctx.lines.iter().map(|line| line.in_code_block).collect::<Vec<_>>(),
                    )
                };
                assert_eq!(facts(&ctx), facts(&plain_ctx), "{flavor:?} {source:?}");
                for &(start, end) in &ctx.highlight_breaks {
                    // The lines that hold nothing but code.
                    let first = ctx.line_offsets.partition_point(|&offset| offset <= start);
                    let last = ctx.line_offsets.partition_point(|&offset| offset <= end) - 1;
                    for line in first..last {
                        let at = ctx.line_offsets[line];
                        assert!(ctx.lines[line].in_code_block, "{flavor:?} line {line} of {source:?}");
                        assert!(
                            ctx.code_blocks.iter().any(|&(start, end)| start <= at && at < end),
                            "{flavor:?} line {line} of {source:?} is in no block"
                        );
                    }
                }
            }
        }
    }

    /// Only the paragraph the shortcode is part of loses its underline.
    #[test]
    fn an_underline_makes_a_heading_of_text_beside_a_shortcode() {
        let code = "{{< highlight c >}}\nx\n{{< /highlight >}}";
        for quote in ["", "> "] {
            let source = format!("One\n---\n\n{code}\n---\n\nTwo\n---\n\n{code}\n\nThree\n---\n")
                .split_inclusive('\n')
                .flat_map(|line| [quote, line])
                .collect::<String>();
            let ctx = LintContext::new(&source, MarkdownFlavor::Standard, None);
            let found: Vec<_> = ctx.headings().map(|heading| heading.heading.text.clone()).collect();
            assert_eq!(found, ["One", "Two", "Three"], "{source:?}");
        }
    }

    /// Code is as wide as its characters, so text after it is reported where it is.
    #[test]
    fn text_after_code_is_reported_at_its_own_column() {
        let rules = crate::rules::all_rules(&crate::config::Config::default());
        let mut seen = 0;
        for flavor in FLAVORS {
            for text in [
                "<b>foo</b> now.",
                "<Foo bar=\"b\">foo</Foo> now.",
                "$a$ [b]( c ) ![](d) http://e.com",
                "\"q\" -- and... &eacute; [^1] *a * ` b `",
            ] {
                let reports = |code: &str| {
                    let source = format!("# T\n\nExample {{{{< highlight c >}}}}{code}{{{{< /highlight >}}}} {text}\n");
                    let ctx = LintContext::new(&source, flavor, None);
                    let mut places = Vec::new();
                    for rule in &rules {
                        for w in rule.check(&ctx).unwrap() {
                            places.push(format!("{} {} {} {}", rule.name(), w.line, w.column, w.end_column));
                        }
                    }
                    places.sort_unstable();
                    places
                };
                let want = reports("a");
                seen += want.len();
                assert_eq!(reports("\u{732b}"), want, "{flavor:?} {text:?}");
            }
        }
        assert!(seen > 0);
    }

    #[test]
    fn text_with_code_on_its_line_is_reported_as_written() {
        let source = "# My {{< highlight c >}}foo{{< /highlight >}}\n\n$x {{< highlight c >}}y{{< /highlight >}} z$\n";
        let ctx = LintContext::new(source, MarkdownFlavor::Pandoc, None);
        assert_eq!(
            ctx.math_spans()[0].content,
            "x {{< highlight c >}}y{{< /highlight >}} z"
        );
        let slugs = |text: &str| crate::utils::pandoc::collect_pandoc_header_slugs(text);
        assert_ne!(slugs(source), slugs(&source.replace("foo", "xxx")));
        assert!(slugs(source).iter().all(|slug| ctx.has_pandoc_slug(slug)));
    }

    /// The text of a shortcode on one line belongs to the heading, link or cell
    /// around it, so a rule that rewrites one writes the code back as it was.
    #[test]
    fn a_body_on_one_line_is_kept_by_every_fix() {
        let styled = toml::from_str(
            "[MD003]\nstyle = \"setext\"\n[MD004]\nstyle = \"plus\"\n[MD026]\npunctuation = \"!\"\n\
             [MD054]\ninline = false\n[MD060]\nenabled = true\n[MD063]\nstyle = \"title_case\"\n\
             [MD013]\nreflow = true\nreflow-mode = \"normalize\"\nline-length = 60\n",
        )
        .unwrap();
        let mut rules = crate::rules::all_rules(&crate::config::Config::default());
        rules.extend(crate::rules::all_rules(&styled));
        let mut changed = Vec::new();
        for body in [
            "fmt.Println(\"hi\")",
            "a  b... -- c",
            "*a* _b_",
            "`a",
            "$a  $",
            "<!-- a",
            "https://example.com/x",
            "# a #",
            "[a] [b](c)",
        ] {
            let code = format!("{{{{< highlight go >}}}}{body}{{{{< /highlight >}}}}");
            let source = format!(
                "# my {code} title! ##\n\nthe {code} heading\n---\n\n##see {code}\n\n> # quoted {code} title #\n\n* # item {code} title #\n\n\
                 * one  {code}\n* two\n\nsee [the {code}](https://example.com/a)  and [the {code}][ref] and ** {code} ** for $x  {code}$ more, `see  {code} and *see {code} and [see {code} for <b {code} here.\n\n\
                 |a|b|\n|-|-|\n|x {code}|y|\n\n![the {code}](a.png) <b>{code}</b>\n\n[^n]: note  {code}\n\n[ref]: https://example.com/b \"the {code}\"\n"
            );
            let count = source.matches(&code).count();
            for flavor in FLAVORS {
                let ctx = LintContext::new(&source, flavor, None);
                for rule in &rules {
                    let fixed = rule.fix(&ctx).unwrap_or_else(|_| source.clone());
                    let kept = fixed.matches(&code).count();
                    if kept < count {
                        changed.push(format!("{} {flavor:?} {body:?} {kept}/{count}\n{fixed}", rule.name()));
                    }
                    for warning in rule.check(&ctx).unwrap() {
                        if warning.message.contains("xxx") {
                            changed.push(format!("{} {flavor:?} {body:?}: {}", rule.name(), warning.message));
                        }
                    }
                }
            }
        }
        assert!(changed.is_empty(), "{}", changed.join("\n"));
    }

    /// A parser reads code as a run of the letter `x`. The documents hold no such
    /// letter, so one in a fixed document or a message comes from there.
    #[test]
    fn the_stand_in_for_code_reaches_no_output() {
        let styled = [
            "[MD003]\nstyle = \"setext\"\n[MD054]\nfull = false\ncollapsed = false\nshortcut = false\n\
             [MD063]\nstyle = \"title_case\"\n[MD013]\nreflow = true\nline-length = 60\n",
            "[MD003]\nstyle = \"atx_closed\"\n[MD054]\ninline = false\ncollapsed = false\n\
             [MD013]\nreflow = true\nreflow-mode = \"sentence-per-line\"\n",
        ];
        let mut rules = crate::rules::all_rules(&crate::config::Config::default());
        for options in styled {
            rules.extend(crate::rules::all_rules(&toml::from_str(options).unwrap()));
        }
        let mut leaked = Vec::new();
        for body in [
            "foo",
            "a \"b\" \\c",
            "\u{732b}",
            "  ",
            "  \nfoo\n",
            "\nfoo\n\n  bar  \n",
        ] {
            let code = format!("{{{{< highlight c >}}}}{body}{{{{< /highlight >}}}}");
            let percent = format!(
                "{{{{% highlight c %}}}}{}{{{{% /highlight %}}}}",
                body.replace('\n', " ")
            );
            for source in [
                format!("# my title {code}\n\n##see {code}\n\n> # quoted  {code}\n\n- # item {code}\n"),
                format!("[a][r] and [r][] and [r] and ![b][r]\n\n[r]: http://e.com \"the {code}\"\n"),
                format!("[a][r] and [r][] and [r] and ![b][r]\n\n[r]: <{percent}> 'the {code}'\n"),
                format!("[a][r]\n\n> [r]: http://e.com\n>   \"the {code}\"\n"),
                format!("[the {code}]( <{percent}>  \"the {code}\" ) ![{code}]( a.png  'the {code}' )\n"),
                format!("[a][the {percent}] and [the {percent}]\n\n[the {percent}]: http://e.com\n"),
                format!("$$\na {code} b\n$$\n\nor $a {code} b$\n"),
            ] {
                assert!(!source.contains('x'));
                for flavor in FLAVORS {
                    let ctx = LintContext::new(&source, flavor, None);
                    for rule in &rules {
                        let fixed = rule.fix(&ctx).unwrap_or_default();
                        let messages = rule.check(&ctx).unwrap().into_iter().map(|warning| warning.message);
                        for text in messages.chain([fixed]) {
                            if text.contains("xx") || text.contains(">}}x") || text.contains("Xx") {
                                leaked.push(format!("{} {flavor:?} {source:?}\n  {text:?}", rule.name()));
                            }
                        }
                    }
                }
            }
        }
        assert!(leaked.is_empty(), "{} leaks\n{}", leaked.len(), leaked.join("\n"));
    }

    /// What a link and a definition point to is given as written, with each code in
    /// its own place when several have the same length.
    #[test]
    fn code_in_a_destination_or_title_is_kept() {
        let code = |text: &str| format!("{{{{% highlight c %}}}}{text}{{{{% /highlight %}}}}");
        let (dest, title) = (code("two"), format!("t {} {} \u{e9}", code("thr"), code("fou")));
        for (source, reference) in [
            (format!("[a {}](<{dest}> \"{title}\")\n", code("one")), false),
            (format!("![a {}](<{dest}> \"{title}\")\n", code("one")), false),
            (format!("[a {}][r]\n\n[r]: <{dest}> \"{title}\"\n", code("one")), true),
            (
                format!("[a {}][r]\n\n> [r]:\n> <{dest}>\n> \"{title}\"\n", code("one")),
                true,
            ),
            (format!("[a][{0}]\n\n[{0}]: <{dest}> \"{title}\"\n", code("one")), true),
        ] {
            let ctx = LintContext::new(&source, MarkdownFlavor::Standard, None);
            let (url, text) = match ctx.links.first() {
                Some(link) => (&link.url, &link.title),
                None => (&ctx.images[0].url, &ctx.images[0].title),
            };
            assert_eq!(
                (url.as_ref(), text.as_deref()),
                (dest.as_str(), Some(title.as_str())),
                "{source:?}"
            );
            assert_eq!(ctx.reference_defs.len(), usize::from(reference), "{source:?}");
            for def in &ctx.reference_defs {
                assert_eq!(
                    (def.destination.as_str(), def.title.as_deref()),
                    (dest.as_str(), Some(title.as_str())),
                    "{source:?}"
                );
            }
            for def in ctx.body_reference_definitions() {
                assert_eq!(
                    (def.url, def.verbatim_range().is_some()),
                    (dest.as_str(), true),
                    "{source:?}"
                );
            }
        }
    }

    #[test]
    fn a_footnote_with_code_keeps_its_id() {
        let id = |code: &str| format!("{{{{< highlight c >}}}}{code}{{{{< /highlight >}}}}");
        let (foo, bar) = (id("foo"), id("bar"));
        let source = format!("é[^{foo}] and [^{bar}] and [^1].\n\n[^{foo}]: A.\n[^{bar}]: B.\n[^1]: C.\n");
        let ctx = LintContext::new(&source, MarkdownFlavor::Standard, None);
        let ids: Vec<&str> = ctx
            .footnote_references()
            .iter()
            .map(|found| found.id.as_str())
            .collect();
        assert_eq!(ids, [foo.as_str(), &bar, "1"]);
    }

    #[test]
    fn labels_with_code_of_one_length_are_told_apart() {
        let label = |text: &str| format!("{{{{< highlight c >}}}}{text}{{{{< /highlight >}}}}");
        let (foo, bar) = (label("foo"), label("bar"));
        for bang in ["", "!"] {
            let text = format!("{bang}[a][{foo}] {bang}[b][{bar}] {bang}[{bar}][] {bang}[c][none]\n\n");
            let none = "none".to_string();
            for (definitions, resolved, unresolved) in [
                (
                    format!("[{foo}]: /foo 'f'\n[{bar}]: /bar 'b'\n"),
                    vec![(&foo, "/foo", "f"), (&bar, "/bar", "b"), (&bar, "/bar", "b")],
                    vec![&none],
                ),
                (
                    format!("[{foo}]: /foo 'f'\n"),
                    vec![(&foo, "/foo", "f")],
                    vec![&bar, &bar, &none],
                ),
                (String::new(), vec![], vec![&foo, &bar, &bar, &none]),
            ] {
                let source = format!("{text}{definitions}");
                let ctx = LintContext::new(&source, MarkdownFlavor::Standard, None);
                let fields = |url: &str, title: Option<&str>, id: Option<&str>| {
                    (
                        id.unwrap().to_string(),
                        url.to_string(),
                        title.unwrap_or_default().to_string(),
                    )
                };
                let (found, missing): (Vec<_>, Vec<_>) = if bang.is_empty() {
                    let read =
                        |link: &ParsedLink| fields(&link.url, link.title.as_deref(), link.reference_id.as_deref());
                    (
                        ctx.links().iter().map(read).collect(),
                        ctx.unresolved_links().iter().map(read).collect(),
                    )
                } else {
                    let read =
                        |image: &ParsedImage| fields(&image.url, image.title.as_deref(), image.reference_id.as_deref());
                    (
                        ctx.images().iter().map(read).collect(),
                        ctx.unresolved_images().iter().map(read).collect(),
                    )
                };
                let resolved: Vec<_> = resolved
                    .into_iter()
                    .map(|(id, url, title)| (id.clone(), url.to_string(), title.to_string()))
                    .collect();
                let unresolved: Vec<_> = unresolved
                    .into_iter()
                    .map(|id| (id.clone(), String::new(), String::new()))
                    .collect();
                assert_eq!((found, missing), (resolved, unresolved), "{source:?}");
            }
        }
    }

    #[test]
    fn code_after_an_argument_with_braces_is_kept() {
        for argument in ["\"a={{b}}\"", "\"{{< b\"", "\"{{< highlight c >}}\""] {
            let title = format!("{{{{< highlight c {argument} >}}}}foo{{{{< /highlight >}}}}");
            let source = format!("[a][r]\n\n[r]: /u '{title}'\n");
            let ctx = LintContext::new(&source, MarkdownFlavor::Standard, None);
            assert_eq!(ctx.links()[0].title.as_deref(), Some(title.as_str()));
        }
    }

    #[test]
    fn code_in_a_clipped_label_is_kept() {
        let dest = "{{% highlight c %}}two{{% /highlight %}}";
        let id = "{{% highlight c %}}one{{% /highlight %}}";
        for source in [
            format!("[[a ![b|c](<{dest}>)]]\n"),
            format!("[[a ![b|c][{id}]]]\n\n[{id}]: <{dest}>\n"),
        ] {
            let ctx = LintContext::new(&source, MarkdownFlavor::Standard, None);
            assert_eq!(ctx.clipped_labels.len(), 1, "{source:?}");
            let label = &ctx.clipped_labels[0];
            assert_eq!(label.image_url.as_deref(), Some(dest), "{source:?}");
            let reference = source.contains("]: ").then_some(id);
            assert_eq!(label.reference_id.as_deref(), reference, "{source:?}");
        }
    }

    #[test]
    fn math_around_code_is_read_from_the_source() {
        let source = "$a$ {{< highlight c >}}\u{732b}{{< /highlight >}} $b$\n\n\
                      > $$\n> {{< highlight c >}}one\n>   two{{< /highlight >}}\n> $$\n";
        let ctx = LintContext::new(source, MarkdownFlavor::Standard, None);
        let spans = ctx.math_spans();
        let code = "{{< highlight c >}}\u{732b}{{< /highlight >}}".chars().count();
        assert_eq!((spans[1].start_col, spans[1].end_col), (code + 5, code + 8));
        assert_eq!(spans[2].content, "\n{{< highlight c >}}one\n  two{{< /highlight >}}\n");
    }

    #[test]
    fn code_after_an_indented_body_is_a_block_of_its_own() {
        let source = "{{< highlight c >}}\n\n    a\n    {{< /highlight >}}\n\n    b\n";
        let ctx = LintContext::new(source, MarkdownFlavor::Standard, None);
        let blocks: Vec<_> = ctx
            .code_block_details
            .iter()
            .map(|block| &source[block.start..block.end])
            .collect();
        assert_eq!(blocks, ["    b\n"]);
    }

    #[test]
    fn code_on_one_line_holds_no_links_or_images() {
        for code in ["[a][ref]", "[ref][]", "[a][none]", "![a][ref]", "![a][none]", "[ref]"] {
            let source =
                format!("See {{{{< highlight md >}}}}{code}{{{{< /highlight >}}}} [b][ref] ![b][ref]\n\n[ref]: u\n");
            let ctx = LintContext::new(&source, MarkdownFlavor::Standard, None);
            assert_eq!(ctx.links().len(), 1, "{code}");
            assert_eq!(ctx.images().len(), 1, "{code}");
            assert!(ctx.unresolved_links().is_empty(), "{code}");
            assert!(ctx.unresolved_images().is_empty(), "{code}");
        }
    }

    #[test]
    fn an_admonition_below_front_matter_holding_html_is_found() {
        for value in ["<div>", "<!--", "<pre>", "```"] {
            let source = format!("---\ndescription: |\n  {value}\n---\n\n- Item.\n\n    !!! note\n\n        Body.\n");
            let ctx = LintContext::new(&source, MarkdownFlavor::MkDocs, None);
            let lines: Vec<_> = ctx.lines.iter().map(|line| line.in_admonition).collect();
            assert_eq!(
                lines,
                [false, false, false, false, false, false, false, true, true, true],
                "{value}"
            );
        }
    }

    #[test]
    fn html_in_front_matter_leaves_the_page_markdown() {
        let source = "---\ndescription: |\n  <div>\n---\n\nText.\n\n<div>\nraw\n</div>\n";
        let ctx = LintContext::new(source, MarkdownFlavor::MkDocs, None);
        let expected = [false, false, false, false, false, false, false, true, true, true];
        assert_eq!(ctx.python_markdown_raw_html_lines(), expected);
        assert_eq!(ctx.kramdown_raw_html_lines(), expected);
    }

    #[test]
    fn a_tag_in_a_colon_fence_opens_no_html() {
        for body in ["<div>", "```\n<div>\n```"] {
            let source = format!("::: m\n{body}\n:::\n\nText.\n");
            let ctx = LintContext::new(&source, MarkdownFlavor::AzureDevOps, None);
            assert!(!ctx.python_markdown_raw_html_lines().contains(&true), "{source:?}");
            assert!(!ctx.kramdown_raw_html_lines().contains(&true), "{source:?}");
        }
    }

    #[test]
    fn a_pymdown_block_below_front_matter_is_found() {
        for value in ["<div>", "/// details", "```"] {
            let source = format!(
                "---\ndescription: |\n  {value}\n---\n\n- Item.\n\n    /// details\n    Body.\n    ///\n\nEnd.\n"
            );
            let ctx = LintContext::new(&source, MarkdownFlavor::MkDocs, None);
            let lines: Vec<_> = ctx.lines.iter().map(|line| line.in_pymdown_block).collect();
            assert_eq!(
                lines,
                [
                    false, false, false, false, false, false, false, true, true, true, false, false
                ],
                "{value}"
            );
        }
    }

    #[test]
    fn literal_text_that_looks_like_a_pymdown_block_is_left_alone() {
        // Per line of the source: whether it is protected like a block.
        for (source, expected) in [
            // The list cannot interrupt the paragraph, so this is a code sample.
            (
                "Text\n- item\n\n    /// details\n    # Header\n\n    ///\n    # More\n\nEnd\n",
                [false, false, false, true, true, true, true, true, false, false].as_slice(),
            ),
            (
                "<div>\n\n/// details\n\n#Bad\n\n///\n\n</div>\n\nEnd\n",
                &[false, false, true, true, true, true, true, true, true, false, false],
            ),
            // Not a marker anywhere, but literal here all the same.
            (
                "<div>\n\n/// Doc. Two\n#Bad\n</div>\n",
                &[false, false, true, true, true],
            ),
            // Code and raw HTML without a marker are not looked at.
            (
                "Text\n- item\n\n    # Header\n\nEnd\n\n/// a\n///\n",
                &[false, false, false, false, false, false, false, true, true],
            ),
            // A marker line in a paragraph is prose.
            ("Text\n- item\n    /// details\n    prose\n", &[false; 4]),
        ] {
            let ctx = LintContext::new(source, MarkdownFlavor::MkDocs, None);
            let lines: Vec<_> = ctx.lines.iter().map(|line| line.in_pymdown_block).collect();
            assert_eq!(lines, expected, "{source}");
        }
        // A fence of SuperFences goes on below the CommonMark one, or ends with it.
        for (source, expected) in [
            (
                "~~~markdown\n~~~~\n/// details\nOne. Two.\n///\n~~~~\n~~~\n\nEnd\n",
                &[false, false, true, true, true, false, false, false, false][..],
            ),
            ("~~~markdown\n/// details\nOne. Two.\n///\n~~~\n\nEnd\n", &[false; 7]),
            // The prose between two of them is not a sample.
            (
                "~~~markdown\n/// details\n~~~\n\nProse\n\n~~~markdown\n/// details\n~~~\n",
                &[false; 9],
            ),
            (
                "!!! note\n\n    ~~~markdown\n    /// details\n    One. Two.\n    ///\n    ~~~\n\nEnd\n",
                &[false; 9],
            ),
        ] {
            let ctx = LintContext::new(source, MarkdownFlavor::MkDocs, None);
            let lines: Vec<_> = ctx.lines.iter().map(|line| line.in_pymdown_block).collect();
            assert_eq!(lines, expected, "{source}");
        }
        // Neither of the two is a block.
        for source in [
            "Text\n- item\n\n    /// details\n    ///\n",
            "<div>\n/// details\n///\n</div>\n",
        ] {
            let blocks = crate::utils::pymdown_blocks::detect_blocks(source);
            assert!(blocks.ranges.is_empty(), "{source}");
            assert_eq!(blocks.literal_ranges.len(), 1, "{source}");
        }
    }
}
