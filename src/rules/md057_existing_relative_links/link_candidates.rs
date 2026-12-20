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

/// A clipped image has a target and a diagnostic position, but no complete source.
pub(crate) struct ImageDestination<'a> {
    pub line: usize,
    pub start_col: usize,
    pub url: &'a str,
    pub is_reference: bool,
    pub source: Option<&'a ParsedImage<'a>>,
}

/// Where in the document a candidate is written, with the parse data that a
/// report on it needs.
pub(crate) enum CandidateKind<'c> {
    /// A link in the body.
    Body(BodyLinkDestination<'c>),
    /// An image in the body.
    Image(ImageDestination<'c>),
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
    /// The whole destination as the parser read it: Markdown escapes resolved,
    /// not percent-decoded, `?query` and `#fragment` attached.
    pub(crate) fn destination(&self) -> std::borrow::Cow<'_, str> {
        match &self.kind {
            CandidateKind::Body(destination) => destination.full_url(),
            CandidateKind::HtmlComment(link) => link.destination.full_url(),
            CandidateKind::Image(_) | CandidateKind::Reference(_) | CandidateKind::FrontMatter(_) => {
                std::borrow::Cow::Borrowed(self.url)
            }
        }
    }

    /// The byte offset in the document where a report on this candidate
    /// points: the destination, or the start of an image.
    pub(crate) fn offset(&self, ctx: &LintContext<'_>) -> usize {
        match &self.kind {
            CandidateKind::Body(destination) => destination.url_range.start,
            CandidateKind::Image(image) => {
                let column = image.start_col + 1;
                ctx.line_text_byte_range(image.line, column, column).start
            }
            CandidateKind::Reference(definition) => definition
                .destination
                .as_ref()
                .map_or(definition.start, |range| range.start),
            CandidateKind::HtmlComment(link) => link.destination.url_range.start,
            CandidateKind::FrontMatter(link) => ctx.line_start_byte(link.line).unwrap_or(0) + link.range.start,
        }
    }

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

/// Whether a destination is a documentation-tool reference wrapped in
/// backticks, such as ExDoc's `` `m:Mod#fun/1` `` or a rustdoc intra-doc
/// reference. It names an item the tool resolves, not a file.
///
/// `destination` is the whole decoded destination, fragment included: the
/// fragment of ``[t](`m:Mod#fun/1`)`` is part of the reference, so a path read
/// without its fragment would lack the closing backtick. A path wrapped in
/// backticks followed by a fragment also qualifies. A destination that only
/// contains a backtick is still a path.
fn is_backtick_reference(destination: &str) -> bool {
    fn wrapped(text: &str) -> bool {
        text.strip_prefix('`')
            .and_then(|inner| inner.strip_suffix('`'))
            .is_some_and(|inner| !inner.contains('`'))
    }
    let path = destination.split_once('#').map_or(destination, |(path, _)| path);
    wrapped(destination) || wrapped(path)
}

/// [`is_backtick_reference`] for an inline link, whose path and fragment the
/// parser keeps apart. The whole destination is only assembled when the path
/// opens with a backtick, the one case where it can qualify.
fn is_backtick_link(destination: &BodyLinkDestination<'_>) -> bool {
    destination.url.starts_with('`') && is_backtick_reference(&destination.full_url())
}

/// Every local link candidate of the document, in the order that MD057
/// reports them: body links, images, reference definitions, HTML-comment
/// links, frontmatter values.
///
/// The filter removes destinations that name no file: fragment-only and
/// external destinations, and empty destinations from the body and from HTML
/// comments. MD051 checks fragment-only destinations. Frontmatter values get
/// no empty test, because [`frontmatter_values::link_destinations`] gives no
/// empty value. The filter also removes backtick-wrapped references (see
/// [`is_backtick_reference`]) from body links, comment links, reference
/// definitions and images, and these images: images in frontmatter or in a
/// PyMdown block, wiki embeds (they name a vault entry, not a path relative to
/// the document), and images in a template shortcode tag (the template
/// resolves them).
pub(crate) fn link_candidates<'c>(ctx: &'c LintContext<'_>) -> Vec<LinkCandidate<'c>> {
    let flavor = ctx.flavor;
    let mut candidates = Vec::new();

    for destination in ctx.body_link_destinations() {
        let url = destination.url;
        if is_backtick_link(&destination) || !names_file(url, flavor) {
            continue;
        }
        candidates.push(LinkCandidate {
            url,
            kind: CandidateKind::Body(destination),
        });
    }

    let images = ctx
        .images()
        .iter()
        .filter(|image| !matches!(image.link_type, LinkType::WikiLink { .. }))
        .map(|image| {
            (
                image.byte_offset,
                ImageDestination {
                    line: image.line,
                    start_col: image.start_col,
                    url: &image.url,
                    is_reference: image.is_reference,
                    source: Some(image),
                },
            )
        });
    let clipped = ctx.clipped_labels.iter().filter_map(|label| {
        Some((
            label.span.start,
            ImageDestination {
                line: label.line,
                start_col: label.start_col,
                url: label.image_url.as_deref()?,
                is_reference: label.reference_id.is_some(),
                source: None,
            },
        ))
    });
    for (start, image) in images.chain(clipped) {
        if ctx
            .line_info(image.line)
            .is_some_and(|info| info.in_front_matter || info.in_pymdown_block)
            || ctx.is_in_shortcode(start)
        {
            continue;
        }
        if is_backtick_reference(image.url) || !names_file(image.url, flavor) {
            continue;
        }
        candidates.push(LinkCandidate {
            url: image.url,
            kind: CandidateKind::Image(image),
        });
    }

    for definition in ctx.body_reference_definitions() {
        let url = definition.url;
        if is_backtick_reference(url) || !names_file(url, flavor) {
            continue;
        }
        candidates.push(LinkCandidate {
            url,
            kind: CandidateKind::Reference(definition),
        });
    }

    for link in ctx.html_comment_link_destinations() {
        let url = link.destination.url;
        if is_backtick_link(&link.destination) || !names_file(url, flavor) {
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

#[cfg(test)]
mod tests {
    use super::is_backtick_reference;

    #[test]
    fn wrapped_destinations_are_references() {
        assert!(is_backtick_reference("`m:Mod`"));
        assert!(is_backtick_reference("`m:Mod#fun/1-values`"));
        assert!(is_backtick_reference("`Vec::push`"));
        assert!(is_backtick_reference("`m:Mod`#fragment"));
        assert!(is_backtick_reference("``"));
    }

    #[test]
    fn destinations_that_only_contain_a_backtick_are_paths() {
        assert!(!is_backtick_reference("`"));
        assert!(!is_backtick_reference("`m:Mod"));
        assert!(!is_backtick_reference("m:Mod`"));
        assert!(!is_backtick_reference("`a`.md"));
        assert!(!is_backtick_reference("docs/`a`"));
        assert!(!is_backtick_reference("`a`b"));
        assert!(!is_backtick_reference("guide.md#`frag`"));
        assert!(!is_backtick_reference(""));
    }
}
