//! Source anchor targets shared by local fragment checks and workspace indexing.

use super::{LineInfo, LintContext};
use crate::config::MarkdownFlavor;
use crate::utils::anchor_styles::{AnchorStyle, forgejo};
use crate::utils::header_id_utils::{HTML_BLOCK_OPEN_TAG, HTML_OPEN_TAG, html_tag_attribute, is_backslash_escaped};
use regex::Regex;
use std::cell::LazyCell;
use std::collections::HashMap;
use std::ops::Range;
use std::sync::{LazyLock, OnceLock};

static ATTR_ANCHOR_PATTERN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"\{\s*#([a-zA-Z0-9_][a-zA-Z0-9_-]*)[^}]*\}"#).unwrap());
static MD_SETTING_PATTERN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"<!--\s*md:setting\s+([^\s]+)\s*-->").unwrap());

/// Case-preserving source targets. Configuration is applied by each consumer.
#[derive(Default)]
pub(crate) struct DocumentAnchors {
    pub html: Vec<Range<usize>>,
    pub attributes: Vec<Range<usize>>,
    /// Material setting anchors are indexed, but are not local HTML targets.
    pub settings: Vec<Range<usize>>,
    heading_lines: Vec<usize>,
    styles: [OnceLock<Vec<HeadingAnchor>>; 5],
}

pub(crate) struct HeadingAnchor {
    pub line: usize,
    /// Empty slugs are omitted except under Python-Markdown's `_N` convention.
    pub primary: Option<String>,
    pub alias: Option<String>,
}

impl DocumentAnchors {
    pub(super) fn new(ctx: &LintContext<'_>) -> Self {
        let mut targets = Self::default();
        let directive_lines = LazyCell::new(|| {
            use crate::utils::python_markdown_lists::{Source, directive_lines};
            let lines: Vec<_> = ctx.content.split('\n').collect();
            let (mut openers, mut inside) = ctx.native_list_source().fence_lines(lines.len());
            crate::utils::pymdown_blocks::add_nested_fences(&lines, &mut openers, &mut inside);
            directive_lines(&Source {
                lines: &lines,
                fence_openers: &openers,
                fence_inside: &inside,
            })
        });
        for (line_idx, info) in ctx.lines.iter().enumerate() {
            if info.in_front_matter {
                continue;
            }
            let content = info.content(ctx.content);
            if ctx.flavor == MarkdownFlavor::MkDocs
                && content.contains('#')
                && let Some(id) = pymdown_html_anchor(ctx, line_idx, info, || {
                    directive_lines.as_ref().map(|lines| lines[line_idx])
                })
            {
                targets.html.push(id);
            }
            if info.in_code_block {
                continue;
            }
            for_each_html_anchor_target(ctx, info, |id| targets.html.push(id));
            let heading = ctx.heading_on_line(line_idx + 1);
            if heading.is_some() {
                targets.heading_lines.push(line_idx + 1);
                if ctx.flavor == MarkdownFlavor::MkDocs
                    && content.contains("<!--")
                    && let Some(caps) = MD_SETTING_PATTERN.captures(content)
                    && let Some(name) = caps.get(1)
                {
                    targets
                        .settings
                        .push(info.byte_offset + name.start()..info.byte_offset + name.end());
                }
            } else if !info.is_setext_heading_text && content.contains('{') && content.contains('#') {
                for caps in ATTR_ANCHOR_PATTERN.captures_iter(content) {
                    if let Some(id) = caps.get(1) {
                        targets
                            .attributes
                            .push(info.byte_offset + id.start()..info.byte_offset + id.end());
                    }
                }
            }
        }
        targets
    }

    pub(crate) fn headings(&self, ctx: &LintContext<'_>, style: AnchorStyle) -> &[HeadingAnchor] {
        let slot = match style {
            AnchorStyle::GitHub => 0,
            AnchorStyle::KramdownGfm => 1,
            AnchorStyle::Kramdown => 2,
            AnchorStyle::PythonMarkdown => 3,
            AnchorStyle::Forgejo => 4,
        };
        self.styles[slot].get_or_init(|| {
            let python = style == AnchorStyle::PythonMarkdown;
            let mut counts: HashMap<String, usize> = HashMap::new();
            self.heading_lines
                .iter()
                .map(|&line| {
                    let parsed = ctx.heading_on_line(line).expect("recorded heading");
                    let fragment = style.heading_fragment(&parsed, ctx.content);
                    let (primary, alias) = if style == AnchorStyle::Forgejo {
                        let primary = forgejo::unique_fragment(fragment, &mut counts);
                        let alias = format!("user-content-{primary}");
                        (Some(primary), Some(alias))
                    } else if fragment.is_empty() {
                        if python {
                            let count = counts.entry(fragment).or_insert(0);
                            *count += 1;
                            (Some(format!("_{count}")), None)
                        } else {
                            (None, None)
                        }
                    } else if let Some(count) = counts.get_mut(&fragment) {
                        let suffix = *count;
                        *count += 1;
                        if python {
                            (
                                Some(format!("{fragment}_{suffix}")),
                                Some(format!("{fragment}-{suffix}")),
                            )
                        } else {
                            (Some(format!("{fragment}-{suffix}")), None)
                        }
                    } else {
                        counts.insert(fragment.clone(), 1);
                        (Some(fragment), None)
                    };
                    HeadingAnchor { line, primary, alias }
                })
                .collect()
        })
    }
}

/// Resolve a plain HTML block selector in its Markdown container. An immediate
/// indented option block can override the ID or invalidate the entire block.
fn pymdown_html_anchor(
    ctx: &LintContext<'_>,
    line_idx: usize,
    info: &LineInfo,
    is_directive_line: impl FnOnce() -> Option<bool>,
) -> Option<Range<usize>> {
    use crate::utils::blockquote::strip_blockquote_prefix;
    use crate::utils::pymdown_blocks::{get_block_indent, html_shorthand_id};

    if info.in_html_block || info.in_markdown_span {
        return None;
    }
    let raw = info.content(ctx.content);
    let line = strip_blockquote_prefix(raw);
    let indent = get_block_indent(line);
    let body_column = ctx.mkdocs_body_columns[line_idx];
    let selector = line.trim_start_matches([' ', '\t']);
    let id = html_shorthand_id(selector)?;
    // Resolve indentation within the renderer's actual container. The source
    // offset below still refers to the original line, including its margins.
    if indent >= 4 || raw != line {
        // Keep the native reading if the renderer model reaches its work limit.
        let native = !info.in_code_block && (indent < body_column + 4 || (body_column == 0 && info.in_list_block));
        if !is_directive_line().unwrap_or(native) {
            return None;
        }
    } else if info.in_code_block {
        return None;
    }
    if ctx.lines.get(line_idx + 1).is_some_and(|next| {
        let text = strip_blockquote_prefix(next.content(ctx.content));
        !text.trim().is_empty() && get_block_indent(text) / 4 > indent / 4
    }) {
        return None;
    }
    let offset = info.byte_offset + raw.len() - selector.len();
    let start = offset + id.start;
    (!ctx.is_in_code_span_byte(start) && !ctx.is_in_html_comment(start)).then_some(start..offset + id.end)
}

/// The renderer's HTML targets, excluding literal markup in comments, code,
/// image descriptions and backslash escapes. HTML blocks do not apply escapes.
fn for_each_html_anchor_target(ctx: &LintContext<'_>, info: &LineInfo, mut record: impl FnMut(Range<usize>)) {
    let content = info.content(ctx.content);
    if !content.contains('<') {
        return;
    }
    let escapes_apply = !info.in_html_block;
    let open_tags: &Regex = if info.in_html_block {
        &HTML_BLOCK_OPEN_TAG
    } else {
        &HTML_OPEN_TAG
    };
    let mut pos = 0;
    while let Some(tag) = open_tags.captures_at(content, pos) {
        let whole = tag.get(0).unwrap();
        let byte_pos = info.byte_offset + whole.start();
        if ctx.is_in_code_span_byte(byte_pos)
            || ctx.is_in_html_comment(byte_pos)
            || ctx.image_containing(byte_pos).is_some()
            || (escapes_apply && is_backslash_escaped(content, whole.start()))
        {
            pos = whole.start() + 1;
            continue;
        }
        pos = whole.end();
        if let Some(id) = html_tag_attribute(whole.as_str(), "id") {
            // The attribute borrows an unchanged slice of the original source.
            let start = id.as_ptr() as usize - ctx.content.as_ptr() as usize;
            record(start..start + id.len());
        }
        if tag[1].eq_ignore_ascii_case("a")
            && let Some(name) = html_tag_attribute(whole.as_str(), "name")
        {
            let start = name.as_ptr() as usize - ctx.content.as_ptr() as usize;
            record(start..start + name.len());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rule::Rule;
    use crate::rules::MD051LinkFragments;
    use crate::rules::md051_link_fragments::MD051Config;
    use crate::workspace_index::FileIndex;

    #[test]
    fn pymdown_selectors_follow_rendered_container_boundaries() {
        for (source, rendered) in [
            ("- Results\n\n    /// html | figure#ID\n    Plot.\n    ///", true),
            ("Intro.\n/// html | div#ID\nPlot.\n///", true),
            (
                "- item\n\n    Intro.\n      /// html | div#ID\n    Plot.\n    ///",
                true,
            ),
            ("- item\n      /// html | div#ID\n      Body.\n      ///", false),
            (
                "- item\n    - nested\n\n           /// html | div#ID\n           Body.\n           ///",
                true,
            ),
            (
                "- item\n    - nested\n\n            /// html | div#ID\n            Body.\n            ///",
                false,
            ),
            (
                "- item\n\n    ```md\n      /// html | div#ID\n      ///\n    ```",
                false,
            ),
            (
                "- item\n\nparagraph\n\n      /// html | div#ID\n      Body.\n      ///",
                false,
            ),
            ("!!! note\n    /// html | figure#ID\n    Plot.\n    ///", true),
            ("> /// html | figure#ID\n> Plot.\n> ///", true),
            ("   ////HTML|figure.plot#ID.wide\nPlot.\n////", true),
            ("    /// html | figure#ID\n    Plot.\n    ///", false),
            (
                "!!! note\n        /// html | figure#ID\n        Plot.\n        ///",
                false,
            ),
            (
                "- item\n\n    !!! note\n            /// html | div#ID\n            Plot.\n            ///",
                false,
            ),
            (
                "- item\n\n    !!! note\n        /// html | div#ID\n        Plot.\n        ///",
                true,
            ),
            ("<!--\n/// html | figure#ID\n///\n-->", false),
            ("/// html | figure#ID#second\nPlot.\n///", false),
            ("/// html | figure#ID\n    attrs: {id: override}\n\nPlot.\n///", false),
        ] {
            let ctx = LintContext::new(source, MarkdownFlavor::MkDocs, None);
            let targets = DocumentAnchors::new(&ctx);
            assert_eq!(
                targets.html.iter().any(|r| &source[r.clone()] == "ID"),
                rendered,
                "{source}"
            );
        }
    }

    #[test]
    fn pymdown_list_figures_preserve_container_boundaries() {
        for (source, rendered) in [
            ("> - item\n\n>       /// html | div#ID\n>       ///", true),
            (
                "> - item\n>\n>     ```md\n>     example\n>     ```\n>\n>       /// html | div#ID\n>       ///",
                true,
            ),
            (
                "> - item\n>     ```md\n>     example\n>     ```\n>       /// html | div#ID\n>       ///",
                false,
            ),
            ("> /// html | div#ID\n> ///", true),
            ("!!! note\n\n    /// html | div#ID\n    ///", true),
            ("???+ note\n    /// html | div#ID\n    ///", true),
            ("=== \"Tab\"\n    /// html | div#ID\n    ///", true),
            (
                "!!! note\n    - item\n\n        ```two words\n\n          /// html | div#ID\n          ///\n\n        ```",
                true,
            ),
            (
                "!!! note\n    - item\n\n          ```md\n        \tcode\n        \t```\n\n          /// html | div#ID\n          ///\n\n          ```",
                false,
            ),
            ("- outside\n\n>       /// html | div#ID\n>       ///", false),
            (
                "!!! note\n    - item\n\n!!! tip\n          /// html | div#ID\n          ///",
                false,
            ),
            (
                "    > - fake\n    >\n    >       /// html | div#ID\n    >       ///",
                false,
            ),
            (
                "!!! note\n    - item\n\n        ```md\n        > quoted example\n          /// html | div#ID\n\n          ///\n        ```",
                false,
            ),
            (
                "> - item\n>\n>     ~~~md\n>       /// html | div#ID\n>       ///\n>     ~~~",
                false,
            ),
            (
                "- outer\n\n    !!! note\n        - inner\n\n              /// html | div#ID\n              ///",
                true,
            ),
            (
                "> !!! note\n>     - item\n>\n>           /// html | div#ID\n>           ///",
                true,
            ),
        ] {
            let ctx = LintContext::new(source, MarkdownFlavor::MkDocs, None);
            let targets = DocumentAnchors::new(&ctx);
            assert_eq!(
                targets.html.iter().any(|r| &source[r.clone()] == "ID"),
                rendered,
                "{source}"
            );
        }
    }

    #[test]
    fn unmodeled_list_keeps_native_anchor_and_code_boundaries() {
        let source = format!(
            "- item\n\n    /// html | div#Figure\n    Body.\n    ///\n\nParagraph.\n\n    /// html | div#Code\n    ///\n\n{}literal",
            " ".repeat(21_000),
        );
        let ctx = LintContext::new(&source, MarkdownFlavor::MkDocs, None);
        let anchors = DocumentAnchors::new(&ctx);
        assert_eq!(
            anchors.html.into_iter().map(|range| &source[range]).collect::<Vec<_>>(),
            ["Figure"]
        );
    }

    #[test]
    fn renderer_styles_remain_independent_on_one_context() {
        let content = "# Repeat\n\n# Repeat\n\n# 日本語\n\n# 日本語\n";
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        // Alternate styles to exercise an already populated document cache.
        for style in [
            AnchorStyle::PythonMarkdown,
            AnchorStyle::GitHub,
            AnchorStyle::Forgejo,
            AnchorStyle::Kramdown,
            AnchorStyle::KramdownGfm,
            AnchorStyle::PythonMarkdown,
            AnchorStyle::GitHub,
        ] {
            let rule = MD051LinkFragments::with_anchor_style(style);
            let mut index = FileIndex::new();
            rule.contribute_to_index(&ctx, &mut index);
            assert!(index.has_anchor_with_case("repeat", false));
            assert!(index.has_anchor_with_case("repeat-1", false));
            if style == AnchorStyle::PythonMarkdown {
                assert!(index.has_anchor_with_case("repeat_1", false));
                assert!(index.has_anchor_with_case("_1", false));
                assert!(index.has_anchor_with_case("_2", false));
            } else {
                assert!(!index.has_anchor_with_case("repeat_1", false));
                assert!(!index.has_anchor_with_case("_1", false));
            }
        }
    }

    #[test]
    fn forgejo_headings_use_numeric_suffixes_and_heading_fallback() {
        let content = "# Repeat\n\n# Repeat\n\n# Repeat\n\n# !!!\n\n# 日本語\n\n# 日本語\n";
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let anchors = DocumentAnchors::new(&ctx);
        let headings: Vec<_> = anchors
            .headings(&ctx, AnchorStyle::Forgejo)
            .iter()
            .map(|anchor| (anchor.line, anchor.primary.as_deref(), anchor.alias.as_deref()))
            .collect();
        assert_eq!(
            headings,
            [
                (1, Some("repeat"), Some("user-content-repeat")),
                (3, Some("repeat-1"), Some("user-content-repeat-1")),
                (5, Some("repeat-2"), Some("user-content-repeat-2")),
                (7, Some("heading"), Some("user-content-heading")),
                (9, Some("日本語"), Some("user-content-日本語")),
                (11, Some("日本語-1"), Some("user-content-日本語-1")),
            ]
        );
    }

    #[test]
    fn case_sensitive_checks_and_indexing_share_case_preserving_targets() {
        let content = "# Title {#CustomCase}\n\n<a id=\"HtmlCase\" name=\"NamedCase\"></a>\n\nText {#AttrCase}\n\n\
            [custom](#CustomCase) [custom lower](#customcase)\n\
            [html](#HtmlCase) [html lower](#htmlcase)\n\
            [name](#NamedCase) [name lower](#namedcase)\n\
            [attr](#AttrCase) [attr lower](#attrcase)\n";
        let ctx = LintContext::new(content, MarkdownFlavor::Kramdown, None);
        for ignore_case in [true, false, true, false] {
            let rule = MD051LinkFragments::from_config_struct(MD051Config {
                ignore_case,
                ..Default::default()
            });
            assert_eq!(rule.check(&ctx).unwrap().len(), if ignore_case { 0 } else { 4 });
            let mut index = FileIndex::new();
            rule.contribute_to_index(&ctx, &mut index);
            for target in ["CustomCase", "HtmlCase", "NamedCase", "AttrCase"] {
                assert!(index.has_anchor_with_case(target, ignore_case));
                assert_eq!(
                    index.has_anchor_with_case(&target.to_lowercase(), ignore_case),
                    ignore_case
                );
            }
            assert_eq!(rule.check(&ctx).unwrap().len(), if ignore_case { 0 } else { 4 });
        }
    }

    #[test]
    fn non_heading_attributes_and_material_settings_keep_their_scope() {
        let content = "Paragraph {#Paragraph}\n\ncontinued {#NotAnAttribute}\nheading\n---\n\n\
            ## Setting <!-- md:setting option.path -->\n\n\
            [setting](#option.path)\n";
        let ctx = LintContext::new(content, MarkdownFlavor::MkDocs, None);
        let rule = MD051LinkFragments::new();
        let mut index = FileIndex::new();
        rule.contribute_to_index(&ctx, &mut index);
        assert!(index.has_anchor_with_case("Paragraph", false));
        assert!(!index.has_anchor_with_case("NotAnAttribute", false));
        assert!(index.has_anchor_with_case("option.path", false));
        // Material setting comments are indexed for other documents, while
        // local checks retain the existing runtime-anchor exemption policy.
        assert_eq!(rule.check(&ctx).unwrap().len(), 1);
    }
}
