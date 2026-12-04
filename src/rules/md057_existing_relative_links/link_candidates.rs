//! The local link candidates of a document, as MD057 reads them.
//!
//! MD057 `check` and the dependency-target contribution read the same
//! candidates from [`link_candidates`]. That filter keeps each destination that
//! names a file. The configuration toggles (`html-comments`,
//! `check-frontmatter`, `ignore-frontmatter-fields`) are a separate step,
//! [`MD057Config::admits`], because the dependency contribution must not apply
//! them.

use super::MD057Config;
use super::link_resolver::is_non_file_destination;
use crate::config::MarkdownFlavor;
use crate::lint_context::{BodyDefinition, BodyLinkDestination, CommentLinkDestination, LintContext, ParsedImage};
use crate::utils::frontmatter_values::{self, FrontMatterLink};
use crate::workspace_index::{FileIndex, LinkOrigin, Md057LinkTarget};
use pulldown_cmark::LinkType;

/// Where in the document a candidate is written, with the parse data that a
/// report on it needs.
pub(crate) enum CandidateKind<'c> {
    /// A link in the body.
    Body(BodyLinkDestination<'c>),
    /// An image in the body.
    Image(&'c ParsedImage<'c>),
    /// A reference definition in the body.
    Reference(BodyDefinition<'c>),
    /// An inline link in an HTML comment.
    HtmlComment(CommentLinkDestination<'c>),
    /// A frontmatter value that reads as a path.
    FrontMatter(FrontMatterLink),
}

/// One destination that names a file relative to the document.
pub(crate) struct LinkCandidate<'c> {
    /// The destination as the resolver reads it.
    pub(crate) url: &'c str,
    /// Where the destination is written.
    pub(crate) kind: CandidateKind<'c>,
}

impl LinkCandidate<'_> {
    /// The origin that the workspace index records for this candidate.
    pub(crate) fn origin(&self) -> LinkOrigin {
        match &self.kind {
            CandidateKind::Body(_) | CandidateKind::Image(_) | CandidateKind::Reference(_) => LinkOrigin::Body,
            CandidateKind::HtmlComment(_) => LinkOrigin::HtmlComment,
            CandidateKind::FrontMatter(link) => LinkOrigin::FrontMatter {
                field: link.field.clone(),
            },
        }
    }
}

/// Whether a destination names a file: it is not empty, not fragment-only and
/// not external.
pub(super) fn names_file(url: &str, flavor: MarkdownFlavor) -> bool {
    !url.is_empty() && !url.starts_with('#') && !is_non_file_destination(url, flavor)
}

/// Whether a destination is a rustdoc intra-doc reference, such as
/// ``[`Vec::push`]``. It names a Rust item, not a file.
fn is_rustdoc_reference(url: &str) -> bool {
    url.starts_with('`') && url.ends_with('`')
}

/// Every local link candidate of the document, in the order that MD057
/// reports them: body links, images, reference definitions, HTML-comment
/// links, frontmatter values.
///
/// The filter removes destinations that name no file: fragment-only and
/// external destinations, and empty destinations from the body and from HTML
/// comments. MD051 checks fragment-only destinations. Frontmatter values get
/// no empty test, because [`frontmatter_values::link_destinations`] gives no
/// empty value. The filter also removes rustdoc intra-doc references from body
/// links and comment links, and these images: images in frontmatter or in a
/// PyMdown block, wiki embeds (they name a vault entry, not a path relative to
/// the document), and images in a template shortcode tag (the template
/// resolves them).
pub(crate) fn link_candidates<'c>(ctx: &'c LintContext<'_>) -> Vec<LinkCandidate<'c>> {
    let flavor = ctx.flavor;
    let mut candidates = Vec::new();

    for destination in ctx.body_link_destinations() {
        let url = destination.url;
        if is_rustdoc_reference(url) || !names_file(url, flavor) {
            continue;
        }
        candidates.push(LinkCandidate {
            url,
            kind: CandidateKind::Body(destination),
        });
    }

    for image in ctx.images() {
        if ctx
            .line_info(image.line)
            .is_some_and(|info| info.in_front_matter || info.in_pymdown_block)
            || matches!(image.link_type, LinkType::WikiLink { .. })
            || ctx.is_in_shortcode(image.byte_offset)
        {
            continue;
        }
        let url = image.url.as_ref();
        if !names_file(url, flavor) {
            continue;
        }
        candidates.push(LinkCandidate {
            url,
            kind: CandidateKind::Image(image),
        });
    }

    for definition in ctx.body_reference_definitions() {
        let url = definition.url;
        if !names_file(url, flavor) {
            continue;
        }
        candidates.push(LinkCandidate {
            url,
            kind: CandidateKind::Reference(definition),
        });
    }

    for link in ctx.html_comment_link_destinations() {
        let url = link.destination.url;
        if is_rustdoc_reference(url) || !names_file(url, flavor) {
            continue;
        }
        candidates.push(LinkCandidate {
            url,
            kind: CandidateKind::HtmlComment(link),
        });
    }

    for link in frontmatter_values::link_destinations(ctx) {
        let line = ctx.lines[link.line - 1].content(ctx.content);
        let url = &line[link.range.clone()];
        if url.starts_with('#') || is_non_file_destination(url, flavor) {
            continue;
        }
        candidates.push(LinkCandidate {
            url,
            kind: CandidateKind::FrontMatter(link),
        });
    }

    candidates
}

/// Put every local link candidate of the document into `index`, in place of
/// the targets that it holds.
///
/// The configuration toggles do not apply. Another config group can use a
/// content-matched index entry again, so the index keeps the frontmatter and
/// HTML-comment targets whatever the current configuration is.
pub(crate) fn contribute_link_targets(ctx: &LintContext<'_>, index: &mut FileIndex) {
    index.md057_link_targets = link_candidates(ctx)
        .iter()
        .map(|candidate| Md057LinkTarget {
            target: candidate.url.to_string(),
            origin: candidate.origin(),
        })
        .collect();
}

impl MD057Config {
    /// Whether the configuration toggles let a rule check `candidate`.
    pub(crate) fn admits(&self, candidate: &LinkCandidate<'_>) -> bool {
        match &candidate.kind {
            CandidateKind::Body(_) | CandidateKind::Image(_) | CandidateKind::Reference(_) => true,
            CandidateKind::HtmlComment(_) => self.html_comments,
            CandidateKind::FrontMatter(link) => self.admits_frontmatter_field(link.field.as_deref()),
        }
    }

    /// Whether the configuration toggles let a rule check a frontmatter value
    /// in `field`, the lowercased top-level key that holds the value. `None`
    /// is a value with no known key.
    pub(super) fn admits_frontmatter_field(&self, field: Option<&str>) -> bool {
        self.check_frontmatter
            && !field.is_some_and(|field| {
                self.ignore_frontmatter_fields
                    .iter()
                    .any(|ignored| ignored.to_lowercase() == field)
            })
    }
}
