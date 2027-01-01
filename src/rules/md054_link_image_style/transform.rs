//! Conversion planner and applier for MD054 auto-fix.
//!
//! Given a `LintContext` and the `MD054Config`, this module rewrites disallowed
//! links and images into an allowed style. The supported direction matrix is
//! intentionally narrow — every conversion is well-defined, lossless, and can
//! round-trip through the linter without re-triggering the rule.
//!
//! Supported conversions
//! ---------------------
//!
//! Source `inline` (or `url-inline`):
//! - → `full`: rewrite to `[text][label]` and append `[label]: url "title"`.
//! - → `autolink`: only when text equals url and url is autolinkable.
//!
//! Source `autolink`:
//! - → `inline` / `url-inline`: rewrite to `[url](url)` (lossless).
//! - → `full`: rewrite to `[url][label]` and append `[label]: url`.
//!
//! Source `full` / `collapsed` / `shortcut`:
//! - → `inline`: splice the URL/title from the matching reference definition.
//! - → trivial reference re-arrangements (collapsed↔shortcut, expand to full).
//!
//! Anything outside this matrix returns `None` from `plan_conversion`, and the
//! warning is left without an auto-fix.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::LazyLock;

use pulldown_cmark::LinkType;
use regex::Regex;

use crate::lint_context::LintContext;
use crate::lint_context::types::{LineInfo, ParsedImage, ParsedLink};
use crate::utils::python_markdown_lists::expand_tabs;
use crate::utils::shortcode_utils::has_highlight_tag;
use crate::utils::text_reflow::starts_block_construct;

use super::label::{LabelChoice, LabelGenerator, label_collision_key, normalize_label};
use super::md054_config::{MD054Config, PreferredStyle};

/// One in-place edit applied to the document.
#[derive(Debug, Clone)]
pub(super) struct SpanEdit {
    pub range: Range<usize>,
    pub replacement: String,
}

/// One reference definition to insert at end-of-file.
#[derive(Debug, Clone)]
pub(super) struct RefDefInsert {
    pub label: String,
    pub url: String,
    pub title: Option<String>,
}

/// One fully-resolved planned change for a single link/image: the in-place
/// edit and, if the target style requires a new reference definition, the
/// definition to append. Pairing them in one struct keeps the link between an
/// edit and its ref-def visible to consumers (e.g. per-warning fix builders
/// that need both halves to emit an atomic LSP fix).
#[derive(Debug, Clone)]
pub(super) struct PlannedEdit {
    pub edit: SpanEdit,
    pub new_ref: Option<RefDefInsert>,
}

/// The set of edits required to fix all disallowed links/images in a document.
#[derive(Debug, Default)]
pub(super) struct FixPlan {
    pub entries: Vec<PlannedEdit>,
}

impl FixPlan {
    pub(super) fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// Tag for the six MD054 link/image styles.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Style {
    Autolink,
    Inline,
    UrlInline,
    Full,
    Collapsed,
    Shortcut,
}

impl Style {
    fn from_link_type(link_type: LinkType, text_equals_url: bool) -> Option<Self> {
        match link_type {
            LinkType::Autolink | LinkType::Email => Some(Self::Autolink),
            LinkType::Inline if text_equals_url => Some(Self::UrlInline),
            LinkType::Inline => Some(Self::Inline),
            LinkType::Reference => Some(Self::Full),
            LinkType::Collapsed => Some(Self::Collapsed),
            LinkType::Shortcut => Some(Self::Shortcut),
            _ => None,
        }
    }

    fn is_reference(self) -> bool {
        matches!(self, Self::Full | Self::Collapsed | Self::Shortcut)
    }

    fn allowed(self, cfg: &MD054Config) -> bool {
        match self {
            Self::Autolink => cfg.autolink,
            Self::Inline => cfg.inline,
            Self::UrlInline => cfg.url_inline,
            Self::Full => cfg.full,
            Self::Collapsed => cfg.collapsed,
            Self::Shortcut => cfg.shortcut,
        }
    }
}

/// The default candidate ordering for `Auto` (and the wildcard in list form).
///
/// Reference-style sources collapse toward inline (most readable). Inline
/// sources expand to full (the common reason users disable inline). When the
/// source is `url-inline` (text == url), autolink is preferred over reference
/// styles because `<url>` is the tightest, most readable form for that case.
fn auto_candidates(source: Style) -> &'static [Style] {
    match source {
        Style::Inline => &[Style::Full, Style::Collapsed, Style::Shortcut, Style::UrlInline],
        // text == url, so autolink is reachable when the URL is autolinkable —
        // try it first because `<url>` beats the reference forms in readability.
        Style::UrlInline => &[
            Style::Autolink,
            Style::Full,
            Style::Collapsed,
            Style::Shortcut,
            Style::Inline,
        ],
        // Autolinks always have text == url, so any inline target round-trips
        // as `url-inline` (not generic `inline`); try it first. Generic `inline`
        // is kept as a candidate so a config allowing both (the common default)
        // still finds a target.
        Style::Autolink => &[Style::UrlInline, Style::Inline, Style::Full],
        Style::Full | Style::Collapsed | Style::Shortcut => {
            &[Style::Inline, Style::Full, Style::Collapsed, Style::Shortcut]
        }
    }
}

/// Map one `PreferredStyle` entry to its concrete candidate slice for `source`.
fn entry_candidates(entry: PreferredStyle, source: Style) -> &'static [Style] {
    match entry {
        PreferredStyle::Auto => auto_candidates(source),
        PreferredStyle::Full => &[Style::Full],
        PreferredStyle::Collapsed => &[Style::Collapsed],
        PreferredStyle::Shortcut => &[Style::Shortcut],
        PreferredStyle::Inline => &[Style::Inline],
        PreferredStyle::Autolink => &[Style::Autolink],
        PreferredStyle::UrlInline => &[Style::UrlInline],
    }
}

/// Runtime context for reachability checks: properties of the specific link
/// that affect which conversions can actually produce a valid result.
#[derive(Clone, Copy)]
struct LinkFacts {
    /// Whether the link's display text equals its URL. Determines whether
    /// `Autolink`/`UrlInline` (require equality) or `Inline` (requires
    /// inequality) targets can produce a result that round-trips.
    text_eq_url: bool,
    /// Whether the URL satisfies the URI autolink syntax. Required for
    /// `Autolink` targets; ignored otherwise. Bare emails are intentionally
    /// excluded — wrapping them in `<...>` adds an implicit `mailto:` prefix
    /// that changes the destination, so they're never safe targets.
    autolink_safe: bool,
    /// Whether this is an image. Images can never become autolinks.
    is_image: bool,
    /// Whether the link carries a title. Autolinks have no syntax for titles,
    /// so any conversion to `Autolink` would silently drop user-authored
    /// title text — disallowed.
    has_title: bool,
    /// Whether the title has a line break and the link is in a heading or table row,
    /// which end with their line. An inline form would write the break into it.
    title_leaves_its_line: bool,
    /// Whether the flavor reads the definition a reference resolves to as
    /// CommonMark does, so that a form written from CommonMark's reading of it
    /// keeps the destination and title. Always true for a form that writes its
    /// own destination.
    definition_reads_alike: bool,
}

/// The target styles for a given source, in order of preference.
///
/// `cfg.preferred_style` is an ordered list of `PreferredStyle` entries. Each
/// entry expands to one or more concrete styles (a single style for explicit
/// values, the source-aware default ordering for `Auto`). The styles allowed by
/// the config *and* reachable from the source are the candidates.
fn target_styles(source: Style, facts: LinkFacts, cfg: &MD054Config) -> impl Iterator<Item = Style> + '_ {
    cfg.preferred_style
        .as_slice()
        .iter()
        .flat_map(move |entry| entry_candidates(*entry, source).iter().copied())
        .filter(move |t| *t != source && t.allowed(cfg) && reachable(source, *t, facts))
}

/// Convert a link or image to the first target style of `target_styles` that
/// it can take and the flavor reads back as written. A target `convert` cannot
/// build gives way to the next, and so does one that needs a definition the flavor
/// cannot read, or in MkDocs and kramdown one that writes a destination or title
/// with escapes, or in MkDocs one that writes a label with other whitespace than
/// single spaces between words.
fn convert_to_first_readable(
    ctx: &LintContext,
    source: Style,
    facts: LinkFacts,
    cfg: &MD054Config,
    (url, title, written): (&str, Option<&str>, &str),
    labels: &mut LabelGenerator,
    mut convert: impl FnMut(Style, &mut LabelGenerator) -> Option<(SpanEdit, Option<RefDefInsert>)>,
) -> Option<(SpanEdit, Option<RefDefInsert>)> {
    // Both pulldown-cmark and the MDX reader count bytes, including any suffix.
    const MAX_LABEL_BYTES: usize = 999;

    // The parser drops the indentation of a title's lines, which can be part of
    // the code of a `highlight` shortcode.
    let title_has_code_lines = title.is_some_and(|t| t.contains('\n') && has_highlight_tag(t));
    // Tab expansion depends on the column of the value. A tab between the
    // URL and title is just a separator and belongs to neither value.
    let mkdocs_reads_differently = ctx.flavor == crate::config::MarkdownFlavor::MkDocs
        && (url.contains('\t')
            || title.is_some_and(|t| t.contains('\t'))
            || if !source.is_reference() && written.contains('\\') {
                // Only the source spelling distinguishes escaped brackets.
                mkdocs_inline_markup(ctx, after_link_text(written), facts.is_image)
            } else {
                mkdocs_inline_markup(ctx, url, facts.is_image)
                    || title.is_some_and(|t| mkdocs_inline_markup(ctx, t, facts.is_image))
            });
    let preserve_target = title_has_code_lines || mkdocs_reads_differently;
    for target in target_styles(source, facts, cfg) {
        if preserve_target && source.is_reference() != target.is_reference() {
            continue;
        }
        if !source.is_reference() && target.is_reference() {
            if unreadable_as_definition(ctx, url, title) {
                continue;
            }
            labels.reserve_unresolved(ctx);
        }
        if matches!(target, Style::Inline | Style::UrlInline)
            && (facts.title_leaves_its_line || writes_kept_escape(ctx, url, title) || title_line_opens_a_block(title))
        {
            continue;
        }
        // A target this link cannot take, such as a collapsed form whose label is
        // already another destination's, leaves the next one to try.
        labels.begin();
        let Some((edit, new_ref)) = convert(target, labels) else {
            continue;
        };
        if joins_a_neighbouring_bracket(ctx, target, &edit) {
            labels.roll_back();
            continue;
        }
        // A new definition that needs escapes, or whose title would open a block, is
        // withheld, and so is the label it took.
        // So is one Python-Markdown would not match: it finds a label written with
        // other whitespace than single spaces between words under no reference.
        if let Some(def) = &new_ref
            && (def.label.len() > MAX_LABEL_BYTES
                || writes_kept_escape(ctx, &def.url, def.title.as_deref())
                || title_line_opens_a_block(def.title.as_deref())
                || (ctx.flavor == crate::config::MarkdownFlavor::MkDocs
                    && !label_written_plainly(&format!("[{}]", def.label))))
        {
            labels.roll_back();
            continue;
        }
        return Some((edit, new_ref));
    }
    None
}

/// Whether the reference form `edit` writes would join a bracket beside it into
/// another reference: after a `]` its first label becomes the label of the
/// reference that bracket closes, unless that bracket already closed a full or
/// collapsed reference, and a shortcut followed by `[` takes that bracket as its
/// own label. MkDocs and kramdown also read the two brackets as one reference
/// across whitespace (in MkDocs Python's, non-breaking spaces included) and one
/// line break, with the container markers of the next line. An image starts with
/// `!`, which no bracket joins.
fn joins_a_neighbouring_bracket(ctx: &LintContext, target: Style, edit: &SpanEdit) -> bool {
    use crate::config::MarkdownFlavor::{Kramdown, MkDocs};
    if !matches!(target, Style::Full | Style::Collapsed | Style::Shortcut) {
        return false;
    }
    let spaced = matches!(ctx.flavor, MkDocs | Kramdown);
    // Ruby's `\s` and Python's, which also matches U+001C to U+001F, without the
    // line feed.
    const RUBY_SPACE: [char; 5] = [' ', '\t', '\u{b}', '\u{c}', '\r'];
    let space = |c: char| {
        c != '\n'
            && if ctx.flavor == Kramdown {
                RUBY_SPACE.contains(&c)
            } else {
                c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c)
            }
    };
    let span = &edit.range;
    let before = &ctx.content[..span.start];
    let before = if spaced {
        let rest = before.trim_end_matches(|c| space(c) || c == '>');
        rest.strip_suffix('\n')
            .map_or(rest, |line| line.trim_end_matches(space))
    } else {
        before
    };
    // In the other flavors a bracket joins only right before the form, so it is
    // spent when it closes the last link or image that starts before the form, as
    // a full or collapsed reference.
    let closes_a_reference = || {
        let ends_here = |end: usize, link_type: LinkType| {
            end == span.start && matches!(link_type, LinkType::Reference | LinkType::Collapsed)
        };
        let links = ctx.links();
        let images = ctx.images();
        let link = links[..links.partition_point(|link| link.byte_offset < span.start)].last();
        let image = images[..images.partition_point(|image| image.byte_offset < span.start)].last();
        !spaced
            && (link.is_some_and(|link| ends_here(link.byte_end, link.link_type))
                || image.is_some_and(|image| ends_here(image.byte_end, image.link_type)))
    };
    if edit.replacement.starts_with('[') && before.ends_with(']') && !closes_a_reference() {
        return true;
    }
    if target != Style::Shortcut || !spaced {
        return false;
    }
    let after = ctx.content[span.end..].trim_start_matches(space);
    let after = after
        .strip_prefix('\n')
        .map_or(after, |line| line.trim_start_matches(|c| space(c) || c == '>'));
    after.starts_with('[')
}

/// Whether a (source → target) conversion is implemented, well-defined, and
/// can produce a result that classifies as `target`.
///
/// Three layers:
///
/// 1. **Style-classification runtime check** — `Autolink`/`UrlInline` require
///    `text == url`; `Inline` requires `text != url`. A link that doesn't
///    satisfy the target's classification rule cannot become that style
///    without changing the displayed text or URL, which is out of scope.
/// 2. **Autolink syntax check** — `Autolink` additionally requires the URL to
///    match CommonMark autolink syntax.
/// 3. **Implemented matrix** — even when the runtime checks pass, we only
///    perform conversions that are well-defined and don't require renaming
///    existing reference definitions.
fn reachable(source: Style, target: Style, facts: LinkFacts) -> bool {
    use Style::{Autolink, Collapsed, Full, Inline, Shortcut, UrlInline};

    // Style-classification runtime requirements.
    let target_ok = match target {
        // Images can never become autolinks (no `<...>` image syntax exists);
        // a non-empty title can't survive the conversion either.
        Autolink => !facts.is_image && facts.text_eq_url && facts.autolink_safe && !facts.has_title,
        UrlInline => facts.text_eq_url,
        Inline => !facts.text_eq_url,
        Full | Collapsed | Shortcut => true,
    };
    if !target_ok {
        return false;
    }
    // A reference keeps its definition only while it stays a reference.
    if source.is_reference() && !target.is_reference() && !facts.definition_reads_alike {
        return false;
    }

    matches!(
        (source, target),
        (
            Inline | UrlInline,
            Full | Collapsed | Shortcut | Autolink | Inline | UrlInline
        ) | (Autolink, Inline | UrlInline | Full)
            | (Full | Collapsed | Shortcut, Inline | Full | Collapsed | Shortcut)
    )
}

/// Labels written in definition form inside template code that the Markdown
/// parse reads as text, with the byte offset of their line. The template may
/// emit them as definitions, so a generated label must not take them.
fn template_definition_labels<'c>(ctx: &'c LintContext) -> impl Iterator<Item = (usize, &'c str)> + 'c {
    static TEMPLATE_DEFINITION: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^[ ]{0,3}\[((?:[^\]\\]|\\.)+)\]:").unwrap());
    let defined: HashSet<usize> = ctx.reference_definitions().iter().map(|d| d.byte_offset).collect();
    ctx.lines.iter().filter_map(move |line| {
        let start = line.byte_offset;
        let text = line.content(ctx.content);
        let label = TEMPLATE_DEFINITION.captures(text)?.get(1)?;
        if label.as_str().starts_with('^')
            || defined.contains(&start)
            || !ctx.overlaps_template_code(start, start + text.len())
        {
            return None;
        }
        Some((start, label.as_str()))
    })
}

/// Build the full fix plan for a document.
pub(super) fn plan(ctx: &LintContext, cfg: &MD054Config) -> FixPlan {
    // Seed label generator with existing reference definitions so we never
    // emit a label that collides with one already in the document. Title is
    // part of the destination identity — two defs with the same URL but
    // different titles are *different* destinations and must keep distinct
    // labels. Template definitions reserve labels for collision avoidance but
    // cannot be reused: the template engine may consume their contents. Nor can
    // a definition its label does not resolve to in CommonMark, which takes the
    // first one, also when that one's label spans lines, or a kramdown definition
    // written with a backslash, which kramdown keeps, or with a title in
    // parentheses, which kramdown reads as part of the destination, or one of
    // several for a label, where kramdown resolves to the last, also when
    // CommonMark reads only one of them, or one with an attribute list on the
    // next line, which kramdown adds to the link, or a kramdown one after a list
    // or quote marker, which may not open a list or quote there, or in an element
    // kramdown keeps raw across blank lines, or a MkDocs one written with
    // a backslash, which Python-Markdown keeps in the destination where an inline
    // link drops it, or one of several for a
    // label, where Python-Markdown resolves to the last,
    // or one whose label holds more than single spaces between words, which
    // Python-Markdown stores as written and looks up with whitespace collapsed,
    // or one on a line Python-Markdown does not read a definition from, or one
    // after a list or quote marker, which may not open a list or quote there, or
    // one in an element Python-Markdown keeps raw across blank lines. Nor can a
    // destination or title holding a C1 control character, which CommonMark
    // decodes from a numeric reference such as `&#128;` where Python-Markdown and
    // kramdown leave the reference for the browser to remap, to `€` for that one.
    // Nor can a definition right above a setext underline, which Python-Markdown,
    // kramdown and Pandoc read as a heading where CommonMark reads the definition,
    // or one without a title above a line written like one, which they may read
    // as its title where CommonMark reads paragraph text. Nor can a Pandoc one
    // with attributes on the next line, which Pandoc adds to the link.
    let line_labels = definition_line_labels(ctx);
    let python_markdown_raw = std::cell::LazyCell::new(|| ctx.python_markdown_raw_html_lines());
    let kramdown_raw = std::cell::LazyCell::new(|| ctx.kramdown_raw_html_lines());
    let on_raw_line = |raw: &[bool], d: &crate::lint_context::types::ReferenceDef| {
        raw.get(ctx.line_number_at_offset(d.byte_offset) - 1)
            .copied()
            .unwrap_or(false)
    };
    let reads_differently = |d: &crate::lint_context::types::ReferenceDef| {
        let written = &ctx.content[d.byte_offset..d.byte_end];
        let c1 = |text: &str| text.chars().any(|c| ('\u{80}'..='\u{9F}').contains(&c));
        if c1(&d.destination) || d.title.as_deref().is_some_and(c1) {
            return true;
        }
        let setext_reader = ctx.flavor.is_pandoc_compatible()
            || matches!(
                ctx.flavor,
                crate::config::MarkdownFlavor::MkDocs | crate::config::MarkdownFlavor::Kramdown
            );
        if setext_reader && setext_underline_follows(ctx, d.byte_end) {
            return true;
        }
        if setext_reader && d.title.is_none() && title_line_follows(ctx, d.byte_end) {
            return true;
        }
        if ctx.flavor.is_pandoc_compatible() && attribute_list_follows(ctx, d.byte_end, "{") {
            return true;
        }
        match ctx.flavor {
            crate::config::MarkdownFlavor::Kramdown => {
                written.contains('\\')
                    || on_raw_line(&kramdown_raw, d)
                    || !opens_its_line(ctx.content, d.byte_offset)
                    || line_labels
                        .get(&label_collision_key(&d.id))
                        .is_none_or(|offsets| offsets.len() > 1)
                    || (d.title.is_some() && written.trim_end().ends_with(')'))
                    || attribute_list_follows(ctx, d.byte_end, "{:")
            }
            crate::config::MarkdownFlavor::MkDocs => {
                written.contains('\\')
                    || on_raw_line(&python_markdown_raw, d)
                    || !label_written_plainly(written)
                    || !opens_its_line(ctx.content, d.byte_offset)
                    || line_labels.get(&label_collision_key(&d.id)).is_none_or(|offsets| {
                        offsets.len() > 1
                            || !offsets
                                .iter()
                                .any(|offset| (d.byte_offset..d.byte_end).contains(offset))
                    })
            }
            // Pandoc resolves a label to its last definition.
            _ if ctx.flavor.is_pandoc_compatible() => line_labels
                .get(&label_collision_key(&d.id))
                .is_none_or(|offsets| offsets.len() > 1),
            _ => false,
        }
    };
    // Whether a form that writes its own destination would repeat, as `url` and
    // `title`, the definition a reference resolves to as the flavor reads it.
    // CommonMark reads its own definitions alike, and a definition the lookup
    // misses counts as one read differently.
    let resolves_alike = |reference_id: Option<&str>, text: &str, url: &str, title: Option<&str>| {
        let reader = ctx.flavor.is_pandoc_compatible()
            || matches!(
                ctx.flavor,
                crate::config::MarkdownFlavor::MkDocs | crate::config::MarkdownFlavor::Kramdown
            );
        !reader
            || ctx
                .reference_definition(reference_id.filter(|id| !id.is_empty()).unwrap_or(text))
                .is_some_and(|d| d.destination == url && d.title.as_deref() == title && !reads_differently(d))
    };
    // CommonMark and MDX fold the case of a label fully, so the lowercased label
    // written into a reference matches its definition; another reader may
    // lowercase the label differently.
    let folds_case = matches!(
        ctx.flavor,
        crate::config::MarkdownFlavor::Standard | crate::config::MarkdownFlavor::MDX
    );
    let mut existing: Vec<(usize, &str, &str, Option<&str>, bool)> = ctx
        .reference_definitions()
        .iter()
        .map(|d| {
            (
                d.byte_offset,
                d.id.as_str(),
                d.destination.as_str(),
                d.title.as_deref(),
                !ctx.overlaps_template_code(d.byte_offset, d.byte_end)
                    && !reads_differently(d)
                    && (folds_case
                        || written_label(&ctx.content[d.byte_offset..d.byte_end])
                            .is_some_and(|label| normalize_label(label) == normalize_label(&d.id))),
            )
        })
        .collect();
    // A definition the parser resolves a label to but the line reading misses,
    // one whose label spans lines, takes its label, and being earlier in the
    // document it shadows a later definition of that label.
    let read_definitions = ctx.reference_definitions();
    existing.extend(
        ctx.body_reference_labels()
            .zip(ctx.body_reference_definitions())
            .filter(|(_, definition)| {
                // The read definitions are in source order and do not overlap.
                let after = read_definitions.partition_point(|d| d.byte_offset <= definition.start);
                after == 0 || read_definitions[after - 1].byte_end <= definition.start
            })
            .map(|(label, definition)| (definition.start, label, "", None, false)),
    );
    existing.extend(template_definition_labels(ctx).map(|(offset, label)| (offset, label, "", None, false)));
    // Python-Markdown and kramdown also read definitions the parser takes for
    // paragraph text; their labels are taken.
    let read_labels: HashSet<String> = ctx
        .reference_definitions()
        .iter()
        .map(|d| label_collision_key(&d.id))
        .collect();
    for (normalized, offsets) in &line_labels {
        if !read_labels.contains(normalized) {
            existing.extend(
                offsets
                    .iter()
                    .map(|&offset| (offset, normalized.as_str(), "", None, false)),
            );
        }
    }
    existing.sort_by_key(|&(offset, ..)| offset);
    let mut labels = LabelGenerator::from_existing(
        existing
            .into_iter()
            .map(|(_, label, url, title, can_reuse)| (label, url, title, can_reuse)),
    )
    .folding_case(folds_case);

    let content = ctx.content;

    // Collect candidate edits with their (optional) new ref-def in pairs so we
    // can drop both halves together when an edit overlaps another (nested
    // image-in-link, etc.). Splitting them first and pruning later would lose
    // the link between an edit and the ref def it requires.
    let mut pending: Vec<(SpanEdit, Option<RefDefInsert>)> = Vec::new();

    // Many links can share a line, so its text is looked at once. For a row without a
    // pipe, the table index covers directives and JSX, the parser's tables footnotes.
    let last_line = std::cell::Cell::new((0, false));
    let ends_with_its_line = |line: usize, offset: usize| {
        if last_line.get().0 != line {
            let text = &content[ctx.line_content_byte_range(line)];
            let ends = may_be_heading_or_table_row(text) || ctx.is_in_table_block(line);
            last_line.set((line, ends));
        }
        last_line.get().1 || ctx.is_in_parsed_table(offset)
    };

    for link in ctx.links() {
        let text_eq_url = super::link_text_matches_url(&link.text, &link.url);
        let Some(source) = Style::from_link_type(link.link_type, text_eq_url) else {
            continue;
        };
        let written = &content[link.byte_offset..link.byte_end];
        if source.allowed(cfg)
            || skip_link(ctx, link.line, link.byte_offset..link.byte_end, &link.text)
            || unreadable_fallback_link(ctx, link.line, written, &link.url, link.title.as_deref())
            || keeps_backslash(ctx, written)
            || reads_paren_title_as_destination(ctx, written, link.title.is_some())
        {
            continue;
        }
        // Empty-destination references cannot be rewritten losslessly — same guard as check().
        if matches!(source, Style::Full | Style::Collapsed | Style::Shortcut) && link.url.is_empty() {
            continue;
        }
        // For autolinks, the displayed text equals the URL only for URI-form
        // autolinks. Email autolinks display the bare email but resolve to
        // `mailto:`-prefixed URLs, so text != url for the purposes of style
        // classification (UrlInline reachability, etc.).
        let displays_url = match source {
            Style::Autolink => link.link_type == LinkType::Autolink,
            _ => text_eq_url,
        };
        let facts = LinkFacts {
            text_eq_url: displays_url,
            autolink_safe: is_autolink_safe(&link.url) && flavor_links_autolink(ctx.flavor, &link.url),
            is_image: false,
            has_title: link.title.is_some(),
            title_leaves_its_line: link.title.as_deref().is_some_and(|t| t.contains(['\n', '\r']))
                && ends_with_its_line(link.line, link.byte_offset),
            definition_reads_alike: !link.is_reference
                || resolves_alike(
                    link.reference_id.as_deref(),
                    &link.text,
                    &link.url,
                    link.title.as_deref(),
                ),
        };
        pending.extend(convert_to_first_readable(
            ctx,
            source,
            facts,
            cfg,
            (&link.url, link.title.as_deref(), written),
            &mut labels,
            |target, labels| convert_link(content, link, source, target, labels),
        ));
    }

    for image in ctx.images() {
        let text_eq_url = image.alt_text == image.url;
        let Some(source) = Style::from_link_type(image.link_type, text_eq_url) else {
            continue;
        };
        let written = &content[image.byte_offset..image.byte_end];
        if source.allowed(cfg)
            || skip_link(ctx, image.line, image.byte_offset..image.byte_end, &image.alt_text)
            || unreadable_fallback_link(ctx, image.line, written, &image.url, image.title.as_deref())
            || keeps_backslash(ctx, written)
            || reads_paren_title_as_destination(ctx, written, image.title.is_some())
        {
            continue;
        }
        if matches!(source, Style::Full | Style::Collapsed | Style::Shortcut) && image.url.is_empty() {
            continue;
        }
        // `is_image: true` causes the planner to filter out Autolink as a
        // target (images can't be autolinks), so the candidate list rolls
        // through to the next reachable style instead of bailing.
        let facts = LinkFacts {
            text_eq_url,
            autolink_safe: is_autolink_safe(&image.url),
            is_image: true,
            has_title: image.title.is_some(),
            title_leaves_its_line: image.title.as_deref().is_some_and(|t| t.contains(['\n', '\r']))
                && ends_with_its_line(image.line, image.byte_offset),
            definition_reads_alike: !image.is_reference
                || resolves_alike(
                    image.reference_id.as_deref(),
                    &image.alt_text,
                    &image.url,
                    image.title.as_deref(),
                ),
        };
        pending.extend(convert_to_first_readable(
            ctx,
            source,
            facts,
            cfg,
            (&image.url, image.title.as_deref(), written),
            &mut labels,
            |target, labels| convert_image(content, image, source, target, labels),
        ));
    }

    finalize_plan(pending)
}

/// Drop overlapping edits before applying. Two edits overlap when their byte
/// ranges intersect; this happens for nested constructs like
/// `[![alt](img)](url)`, where the outer link and inner image span overlap.
/// Applying both would corrupt the document (the outer's range would address
/// already-rewritten bytes), so we drop both — the warnings persist and the
/// user resolves the nesting manually.
///
/// Each pruned edit takes its paired `new_ref` with it: a ref-def with no
/// referencing link is just dead weight and would re-trigger MD053 noise.
fn finalize_plan(pending: Vec<(SpanEdit, Option<RefDefInsert>)>) -> FixPlan {
    let mut keep = vec![true; pending.len()];
    if pending.len() > 1 {
        // Sweep indices while keeping flags in original order. Sorting equal
        // starts by end also preserves the predicate for empty ranges.
        // The furthest-reaching prior interval detects every conflict; other
        // overlapping prior intervals are already marked.
        let mut order: Vec<_> = (0..pending.len()).collect();
        order.sort_unstable_by_key(|&i| {
            let range = &pending[i].0.range;
            (range.start, range.end)
        });
        let mut furthest = order[0];
        for &i in &order[1..] {
            let a = &pending[furthest].0.range;
            let b = &pending[i].0.range;
            if a.start < b.end && b.start < a.end {
                keep[furthest] = false;
                keep[i] = false;
            }
            if b.end > a.end {
                furthest = i;
            }
        }
    }
    let mut plan = FixPlan::default();
    for (idx, (edit, new_ref)) in pending.into_iter().enumerate() {
        if !keep[idx] {
            continue;
        }
        plan.entries.push(PlannedEdit { edit, new_ref });
    }
    plan
}

/// Share source exclusions without changing framework diagnostic filtering.
pub(super) fn skip_non_prose(ctx: &LintContext, line: usize, span: Range<usize>, text: &str) -> bool {
    ctx.line_info(line)
        .is_some_and(|info| info.in_front_matter || info.in_code_block || info.is_myst_structural_line())
        || ctx.overlaps_template_code(span.start, span.end)
        || syntax_in_literal(ctx, span, text)
}

/// A reader without math can see a code span across the link syntax.
/// Code spans and Obsidian comments are safe inside unchanged display text.
fn syntax_in_literal(ctx: &LintContext, span: Range<usize>, text: &str) -> bool {
    let source = ctx.native_list_source();
    let protected = |range: &Range<usize>| {
        source.overlaps_code_span(range) || ctx.overlaps_obsidian_comment(range.start, range.end)
    };
    if !protected(&span) {
        return false;
    }

    // Use the parsed text, which can itself contain brackets. Autolinks
    // and labels that do not match the source have no exempt region.
    let raw = &ctx.content[span.clone()];
    let Some(body) = raw.strip_prefix("![").or_else(|| raw.strip_prefix('[')) else {
        return true;
    };
    if !body.strip_prefix(text).is_some_and(|suffix| suffix.starts_with(']')) {
        return true;
    }
    let start = span.end - body.len();
    protected(&(span.start..start)) || protected(&(start + text.len()..span.end))
}

/// The planner runs before framework warning filtering, so it must honor
/// disabled rules independently of the source exclusions used by `check()`.
fn skip_link(ctx: &LintContext, line: usize, span: Range<usize>, text: &str) -> bool {
    ctx.is_rule_disabled("MD054", line) || skip_non_prose(ctx, line, span, text)
}

/// The container fallback keeps character references as written, while
/// parsing a parenthesized URL decodes them. Check the source too because
/// Python-Markdown can decode the same number differently.
fn unreadable_fallback_link(ctx: &LintContext, line: usize, written: &str, url: &str, title: Option<&str>) -> bool {
    ctx.line_info(line).is_some_and(LineInfo::in_mkdocs_container)
        && (has_character_reference(url)
            || title.is_some_and(has_character_reference)
            || (written.contains('&') && has_character_reference(after_link_text(written))))
}

/// Whether an inline link or image written as `source` holds a backslash in its
/// destination or title that its flavor keeps and CommonMark drops. Python-Markdown
/// drops a backslash only before its own escapable characters, so `\&` and `\"`
/// stay, and kramdown keeps every one. No other form of the link carries such a
/// backslash both parsers read alike. The text is copied as written, so a
/// backslash there changes nothing.
fn keeps_backslash(ctx: &LintContext, source: &str) -> bool {
    const PYTHON_MARKDOWN_ESCAPABLE: &[u8] = b"\\`*_{}[]()>#+-.!";
    let kept: fn(u8) -> bool = match ctx.flavor {
        crate::config::MarkdownFlavor::MkDocs => {
            |next| next.is_ascii_punctuation() && !PYTHON_MARKDOWN_ESCAPABLE.contains(&next)
        }
        crate::config::MarkdownFlavor::Kramdown => |_| true,
        _ => return false,
    };
    let mut bytes = after_link_text(source).bytes();
    while let Some(b) = bytes.next() {
        if b == b'\\' && bytes.next().is_some_and(kept) {
            return true;
        }
    }
    false
}

/// Whether an inline link or image written as `source` has a title in parentheses,
/// which Python-Markdown, kramdown and Pandoc read as part of the destination.
fn reads_paren_title_as_destination(ctx: &LintContext, source: &str, has_title: bool) -> bool {
    let reader = ctx.flavor.is_pandoc_compatible()
        || matches!(
            ctx.flavor,
            crate::config::MarkdownFlavor::MkDocs | crate::config::MarkdownFlavor::Kramdown
        );
    let destination_and_title = after_link_text(source);
    reader
        && has_title
        && destination_and_title.starts_with('(')
        && destination_and_title
            .strip_suffix(')')
            .is_some_and(|inside| inside.trim_end().ends_with(')'))
}

/// The part of an inline link or image written as `source` that follows its text:
/// the destination and title. Brackets nest, a backslash escapes the byte after it,
/// and a bracket inside a code span is code, so the part returned holds at least
/// the destination and title.
fn after_link_text(source: &str) -> &str {
    let bytes = source.as_bytes();
    let mut depth = 0usize;
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 1,
            b'`' => {
                let run = bytes[i..].iter().take_while(|&&b| b == b'`').count();
                i += run;
                // A code span ends at the next run of as many backticks.
                let mut j = i;
                while j < bytes.len() {
                    let close = bytes[j..].iter().take_while(|&&b| b == b'`').count();
                    if close == run {
                        i = j + close;
                        break;
                    }
                    j += close.max(1);
                }
                continue;
            }
            b'[' => depth += 1,
            b']' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return &source[i + 1..];
                }
            }
            _ => {}
        }
        i += 1;
    }
    source
}

/// Python-Markdown processes code spans and reference links before inline
/// links, then inline links before images. Definitions bypass those passes.
/// Keep a potential match in its original context in either direction.
fn mkdocs_inline_markup(ctx: &LintContext, value: &str, image: bool) -> bool {
    if value.split_once('`').is_some_and(|(_, rest)| rest.contains('`')) {
        return true;
    }
    // Adjacent bracket pairs can also be literal query parameters.
    let mut opens = Vec::new();
    for (at, bracket) in value.match_indices(['[', ']']) {
        if value.as_bytes()[..at].iter().rev().take_while(|&&b| b == b'\\').count() % 2 == 1 {
            continue;
        }
        if bracket == "[" {
            opens.push(at);
            continue;
        }
        let Some(open) = opens.pop() else { continue };
        if value[..open].ends_with('!') {
            continue;
        }
        let next = &value[at + 1..];
        if image && next.starts_with('(') {
            return true;
        }
        let next = next.strip_prefix(char::is_whitespace).unwrap_or(next);
        if let Some((label, _)) = next.strip_prefix('[').and_then(|s| s.split_once(']'))
            && ctx
                .reference_definition(if label.is_empty() { &value[open + 1..at] } else { label })
                .is_some()
        {
            return true;
        }
    }
    false
}

/// Whether no definition can carry this destination and title in the flavor.
/// Python-Markdown reads a definition only when its destination holds no whitespace,
/// also between angle brackets, and its title sits on one line. It strips a `>` from
/// the end of the destination. kramdown too reads only a title on one line.
fn unreadable_as_definition(ctx: &LintContext, url: &str, title: Option<&str>) -> bool {
    let title_spans_lines = title.is_some_and(|title| title.contains(['\n', '\r']));
    match ctx.flavor {
        crate::config::MarkdownFlavor::MkDocs => {
            url.chars().any(char::is_whitespace) || url.ends_with('>') || title_spans_lines
        }
        crate::config::MarkdownFlavor::Kramdown => title_spans_lines,
        _ => false,
    }
}

/// Whether `line` can be an ATX heading or a table row, which end with their line. The
/// text decides, in the containers of every flavor, so a paragraph line with a `|` or a
/// lone `#` counts too. A quote marker and a footnote label need no space after them.
fn may_be_heading_or_table_row(line: &str) -> bool {
    line.contains('|')
        || line
            .split(|c: char| c.is_whitespace() || matches!(c, '>' | ':'))
            .any(|word| !word.is_empty() && word.bytes().all(|b| b == b'#'))
}

/// Whether a line of `title` can end the paragraph or start a block when written anew.
/// Its indentation, which can be all that made it paragraph text, is not part of the
/// title. Inside a list, an ordered marker with any number starts an item.
fn title_line_opens_a_block(title: Option<&str>) -> bool {
    let is_ordered_item = |line: &str| {
        let rest = line.trim_start_matches(|c: char| c.is_ascii_digit());
        rest.len() < line.len()
            && rest
                .strip_prefix(['.', ')'])
                .is_some_and(|text| text.is_empty() || text.starts_with([' ', '\t']))
    };
    // The parser also takes delimiter rows outside the GFM grammar, such as `--- : | ---`.
    let may_be_delimiter_row =
        |line: &str| line.contains('|') && line.bytes().all(|b| matches!(b, b'|' | b':' | b'-' | b' ' | b'\t'));
    // As written, so that the last line has the quote that closes the title.
    let written = format_title(title).replace("\r\n", "\n");
    written.split(['\n', '\r']).skip(1).any(|line| {
        let line = line.trim_matches([' ', '\t']);
        line.is_empty() || is_ordered_item(line) || may_be_delimiter_row(line) || starts_block_construct(line)
    })
}

/// Whether writing this destination and title anew, in an inline link or a
/// definition, needs a backslash escape its reader keeps: Python-Markdown and
/// kramdown keep `\&` in both, where CommonMark and Pandoc drop it, and Hugo keeps
/// it in the code of a `highlight` shortcode.
fn writes_kept_escape(ctx: &LintContext, url: &str, title: Option<&str>) -> bool {
    (matches!(
        ctx.flavor,
        crate::config::MarkdownFlavor::MkDocs | crate::config::MarkdownFlavor::Kramdown
    ) || has_highlight_tag(url)
        || title.is_some_and(has_highlight_tag))
        && (format_url_destination(url).is_some_and(|dest| dest.contains('\\')) || format_title(title).contains('\\'))
}

/// The label of the definition written in `source`, between its brackets.
///
/// A reused definition's label is written into the link lowercased, which every
/// reader matches to the label as written unless they lowercase it differently
/// (`ΟΣ` is `ος` to Python-Markdown and `οσ` to kramdown).
fn written_label(source: &str) -> Option<&str> {
    let (_, rest) = source.split_once('[')?;
    let mut escaped = false;
    let end = rest.char_indices().find_map(|(index, c)| {
        let closes = c == ']' && !escaped;
        escaped = c == '\\' && !escaped;
        closes.then_some(index)
    })?;
    Some(&rest[..end])
}

/// Whether the label of the definition written in `source` holds no whitespace
/// but single spaces between words.
fn label_written_plainly(source: &str) -> bool {
    source
        .split_once('[')
        .and_then(|(_, rest)| rest.split_once(']'))
        .is_some_and(|(label, _)| {
            label.trim() == label && !label.contains("  ") && !label.contains(|c: char| c.is_whitespace() && c != ' ')
        })
}

/// Whether the definition at `offset` opens its line, after at most three spaces.
fn opens_its_line(content: &str, offset: usize) -> bool {
    let line_start = content[..offset].rfind('\n').map_or(0, |newline| newline + 1);
    let label = content[offset..].find('[').map_or(offset, |bracket| offset + bracket);
    let indent = &content[line_start..label];
    indent.len() <= 3 && indent.bytes().all(|b| b == b' ')
}

/// Whether the line after the one ending at byte `end` is a setext underline, a
/// run of `=` or `-` with nothing but trailing blanks after it, read past any
/// quote markers and indentation.
fn setext_underline_follows(ctx: &LintContext, end: usize) -> bool {
    let line = ctx.line_number_at_offset(end.saturating_sub(1));
    ctx.lines.get(line).is_some_and(|next| {
        let text = next
            .content(ctx.content)
            .trim_start_matches(['>', ' ', '\t'])
            .trim_end();
        !text.is_empty() && (text.bytes().all(|b| b == b'=') || text.bytes().all(|b| b == b'-'))
    })
}

/// Whether the line after the one ending at byte `end` is written like a link
/// title, opening with `"`, `'` or `(` and ending with the matching close, read
/// past its indentation, and past its quote markers when the definition is quoted.
fn title_line_follows(ctx: &LintContext, end: usize) -> bool {
    let line = ctx.line_number_at_offset(end.saturating_sub(1));
    let quoted = ctx.lines[line - 1].blockquote.is_some();
    ctx.lines.get(line).is_some_and(|next| {
        let text = next.content(ctx.content);
        let text = if quoted {
            text.trim_start_matches(['>', ' ', '\t'])
        } else {
            text.trim_start_matches([' ', '\t'])
        }
        .trim_end();
        let close = match text.chars().next() {
            Some('(') => ')',
            Some(quote @ ('"' | '\'')) => quote,
            _ => return false,
        };
        text.len() > 1 && text.ends_with(close)
    })
}

/// Whether the line after the definition ending at `end` opens an attribute list
/// with `opener` after any quote markers: `{:` in kramdown, `{` in Pandoc.
fn attribute_list_follows(ctx: &LintContext, end: usize, opener: &str) -> bool {
    let line = ctx.line_number_at_offset(end.saturating_sub(1));
    ctx.lines.get(line).is_some_and(|next| {
        next.content(ctx.content)
            .trim_start_matches(['>', ' ', '\t'])
            .starts_with(opener)
    })
}

/// Whether Python-Markdown's attribute list scanner reads `attrs`, the text between
/// the outer braces of a fence opener, without a `}` left over. It reads tokens
/// (`key="value"`, `key='value'`, `key=value`, a word, a space) from the start and
/// stops at the first character none of them matches; a `}` in the rest means the
/// braces do not pair up, and `fenced_code` then reads no fence there.
fn python_markdown_attrs_pair_up(attrs: &str) -> bool {
    let bytes = attrs.as_bytes();
    let last_double = attrs.rfind('"');
    let last_single = attrs.rfind('\'');
    let run_end = |from: usize| {
        bytes[from..]
            .iter()
            .position(|&b| matches!(b, b' ' | b'=' | b'}'))
            .map_or(bytes.len(), |offset| from + offset)
    };
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] == b' ' {
            at += 1;
            continue;
        }
        let key_end = run_end(at);
        if key_end == at {
            break;
        }
        at = key_end;
        if bytes.get(key_end) != Some(&b'=') {
            continue;
        }
        let value = key_end + 1;
        let last_quote = match bytes.get(value) {
            Some(b'"') => last_double,
            Some(b'\'') => last_single,
            _ => None,
        };
        if last_quote.is_some_and(|last| last > value) {
            let quote = bytes[value];
            at = value
                + 1
                + bytes[value + 1..]
                    .iter()
                    .position(|&b| b == quote)
                    .expect("a later quote exists")
                + 1;
        } else if run_end(value) > value {
            at = run_end(value);
        }
    }
    !attrs[at..].contains('}')
}

/// The line ranges, as indices into `ctx.lines`, of the fences Python-Markdown's
/// `fenced_code` reads, opening and closing lines included. A fence opens at the
/// start of a line with three or more backticks or tildes, then either `{...}` whose
/// braces pair up or an optional language and `hl_lines="..."`, and closes at the
/// next line of the same fence alone.
fn python_markdown_fences(ctx: &LintContext) -> Vec<std::ops::Range<usize>> {
    static OPENER: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"^(`{3,}|~{3,}) *(?:\{([^\n]*)\}|\.?[\w#.+-]* *(?:hl_lines=(?:"[^\n]*"|'[^\n]*') *)?)$"#).unwrap()
    });
    static CLOSER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(`{3,}|~{3,}) *$").unwrap());
    // Python-Markdown expands tabs before it reads fences.
    let lines: Vec<String> = ctx
        .lines
        .iter()
        .map(|line| expand_tabs(line.content(ctx.content).trim_end_matches('\r')))
        .collect();
    let text = |index: usize| lines[index].as_str();
    // The lines each fence closes on, in order, so an opener finds its close in one lookup.
    let mut closers: HashMap<&str, Vec<usize>> = HashMap::new();
    for index in 0..ctx.lines.len() {
        if let Some(caps) = CLOSER.captures(text(index)) {
            closers
                .entry(caps.get(1).expect("the fence group always matches").as_str())
                .or_default()
                .push(index);
        }
    }
    let mut fences = Vec::new();
    let mut index = 0;
    while index < ctx.lines.len() {
        let closed = OPENER
            .captures(text(index))
            .filter(|caps| {
                caps.get(2)
                    .is_none_or(|attrs| python_markdown_attrs_pair_up(attrs.as_str()))
            })
            .and_then(|caps| closers.get(caps.get(1).expect("the fence group always matches").as_str()))
            .and_then(|lines| lines.get(lines.partition_point(|&line| line <= index)).copied());
        match closed {
            Some(close) => {
                fences.push(index..close + 1);
                index = close + 1;
            }
            None => index += 1,
        }
    }
    fences
}

/// Labels of the lines a MkDocs, kramdown or Pandoc document may define a
/// reference on, after any quote markers and the list markers Python-Markdown
/// knows, keyed by `label_collision_key`, with the byte offset of each label.
/// Each also reads a definition CommonMark does not: Python-Markdown directly
/// after a paragraph line, where CommonMark sees paragraph text, and inside HTML
/// or a fence that CommonMark keeps raw but Python-Markdown does not (`<span>` on
/// its own line, an indented `~~~`), kramdown one whose destination holds spaces,
/// and Pandoc one inside an HTML element, so every line outside front matter
/// counts, except in MkDocs the inside of a fence `fenced_code` reads. A MkDocs
/// label may close on a later line of its block, read past the quote markers of
/// that line; a kramdown or Pandoc label ends on its line.
fn definition_line_labels(ctx: &LintContext) -> HashMap<String, Vec<usize>> {
    static DEFINITION_LINE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^(?:[ \t]*(?:>|(?:[-*+]|\d+\.)[ \t]))*[ \t]*\[([^\[\]]*)(\][ \t]*:)?").unwrap());
    static LABEL_END: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^([^\[\]]*)\][ \t]*:").unwrap());
    let mut labels: HashMap<String, Vec<usize>> = HashMap::new();
    let mkdocs = ctx.flavor == crate::config::MarkdownFlavor::MkDocs;
    if !mkdocs && ctx.flavor != crate::config::MarkdownFlavor::Kramdown && !ctx.flavor.is_pandoc_compatible() {
        return labels;
    }
    let fences = if mkdocs {
        python_markdown_fences(ctx)
    } else {
        Vec::new()
    };
    let in_fence = |index: usize| {
        let after = fences.partition_point(|fence| fence.start <= index);
        after > 0 && fences[after - 1].contains(&index)
    };
    let mut add = |label: &str, offset| {
        let normalized = label_collision_key(label);
        if !normalized.is_empty() {
            labels.entry(normalized).or_default().push(offset);
        }
    };
    for (index, line) in ctx
        .lines
        .iter()
        .enumerate()
        .filter(|&(index, line)| !line.in_front_matter && !in_fence(index))
    {
        let text = line.content(ctx.content);
        let Some(caps) = DEFINITION_LINE.captures(text) else {
            continue;
        };
        let label = caps.get(1).expect("the label group always matches");
        let offset = line.byte_offset + label.start();
        if caps.get(2).is_some() {
            add(label.as_str(), offset);
            continue;
        }
        if !mkdocs || label.end() < text.trim_end().len() {
            continue;
        }
        let mut written = label.as_str().to_string();
        for next in ctx.lines[index + 1..].iter().take_while(|next| !next.is_blank) {
            let text = next
                .blockquote
                .as_deref()
                .map_or_else(|| next.content(ctx.content), |bq| bq.content.as_str());
            written.push('\n');
            if let Some(end) = LABEL_END.captures(text).and_then(|caps| caps.get(1)) {
                written.push_str(end.as_str());
                add(&written, offset);
                break;
            }
            // A bracket that does not close the label with `:` ends it unread.
            if text.contains(['[', ']']) {
                break;
            }
            written.push_str(text);
        }
    }
    labels
}

fn has_character_reference(text: &str) -> bool {
    text.match_indices('&').any(|(i, _)| {
        let rest = &text[i + 1..];
        rest.bytes()
            .take(33)
            .position(|c| c == b';')
            .is_some_and(|end| end > 0 && rest[..end].bytes().all(|c| c.is_ascii_alphanumeric() || c == b'#'))
    })
}

/// Convert a single link.
fn convert_link(
    content: &str,
    link: &ParsedLink<'_>,
    source: Style,
    target: Style,
    labels: &mut LabelGenerator,
) -> Option<(SpanEdit, Option<RefDefInsert>)> {
    let span = link.byte_offset..link.byte_end;
    let original = &content[span.clone()];

    // Pulldown-cmark resolves reference-style links to their definition's
    // destination and title, with CommonMark backslash-unescaping and
    // angle-bracket unwrapping already applied. Reading from `link.url` /
    // `link.title` (rather than looking up rumdl's regex-parsed ReferenceDef)
    // avoids parser limitations like ` " ` inside a title or `<...>` URL forms.
    // Pulldown-cmark only emits link events for *resolved* references (its
    // broken-link callback returns `None` here), so an empty URL would mean
    // the link parser is upstream-broken — we don't need to second-guess it.
    //
    // Email autolinks (`<me@x.com>`) need special handling: pulldown-cmark
    // exposes the bare email as `link.url`, but per CommonMark §6.5 the
    // resolved destination is `mailto:` + that email. To convert to any
    // non-autolink form losslessly we prepend `mailto:` to recover the real
    // destination URL while keeping the bare email as the display text.
    let is_email_autolink_source = matches!(source, Style::Autolink) && link.link_type == LinkType::Email;
    let (url, title): (String, Option<String>) = match source {
        Style::Autolink if is_email_autolink_source => (format!("mailto:{}", link.url), None),
        Style::Autolink => (link.url.to_string(), None),
        _ => (link.url.to_string(), link.title.as_deref().map(str::to_string)),
    };

    // Autolinks store their visible text in `url`; `text` is empty.
    // For `<url>` → `[url](url)` (or any reference style), the display text is
    // the bare URL (URI autolink) or bare email (email autolink) — *never* the
    // mailto:-prefixed form, which is the resolved destination, not what the
    // user wrote.
    let text: &str = if matches!(source, Style::Autolink) && link.text.is_empty() {
        link.url.as_ref()
    } else {
        link.text.as_ref()
    };
    // Autolink display text is literal source, while bracket labels parse
    // Markdown. Escape syntax characters only for this literal source form.
    let literal_text;
    let text = if matches!(source, Style::Autolink) {
        literal_text = escape_autolink_text(text);
        literal_text.as_str()
    } else {
        text
    };
    let follower = content.as_bytes().get(span.end).copied();
    build_replacement(
        ReplacementInput {
            text,
            url: &url,
            title: title.as_deref(),
            original,
            source,
            target,
            is_image: false,
            follower,
        },
        labels,
    )
    .map(|(replacement, new_ref)| {
        (
            SpanEdit {
                range: span,
                replacement,
            },
            new_ref,
        )
    })
}

/// Convert a single image.
fn convert_image(
    content: &str,
    image: &ParsedImage<'_>,
    source: Style,
    target: Style,
    labels: &mut LabelGenerator,
) -> Option<(SpanEdit, Option<RefDefInsert>)> {
    let span = image.byte_offset..image.byte_end;
    let original = &content[span.clone()];

    // Same rationale as convert_link: pulldown-cmark's resolved `url`/`title`
    // beat rumdl's regex-based ref-def parsing for accuracy.
    let (url, title): (String, Option<String>) = match source {
        Style::Autolink => return None, // Images can't be autolinks.
        _ => (image.url.to_string(), image.title.as_deref().map(str::to_string)),
    };

    let alt = image.alt_text.as_ref();
    let follower = content.as_bytes().get(span.end).copied();
    build_replacement(
        ReplacementInput {
            text: alt,
            url: &url,
            title: title.as_deref(),
            original,
            source,
            target,
            is_image: true,
            follower,
        },
        labels,
    )
    .map(|(replacement, new_ref)| {
        (
            SpanEdit {
                range: span,
                replacement,
            },
            new_ref,
        )
    })
}

/// Inputs to `build_replacement`. Bundled into a struct so the function stays
/// under clippy's argument-count threshold while keeping call sites readable.
#[derive(Clone, Copy)]
struct ReplacementInput<'a> {
    text: &'a str,
    url: &'a str,
    title: Option<&'a str>,
    original: &'a str,
    source: Style,
    target: Style,
    is_image: bool,
    /// Byte immediately following the source span. The Shortcut target's
    /// `[text]` form is not self-terminating: when the next byte is `[` or
    /// `(`, CommonMark reparses the result as a full reference (`[text][...]`)
    /// or inline link (`[text](...)`), silently retargeting the link. Other
    /// targets are self-terminating and ignore this field.
    follower: Option<u8>,
}

/// Build the replacement string and (optionally) a new reference definition.
fn build_replacement(
    input: ReplacementInput<'_>,
    labels: &mut LabelGenerator,
) -> Option<(String, Option<RefDefInsert>)> {
    let ReplacementInput {
        text,
        url,
        title,
        original,
        source,
        target,
        is_image,
        follower,
    } = input;
    let prefix = if is_image { "!" } else { "" };

    match target {
        Style::Inline | Style::UrlInline => {
            // Splice URL/title back inline. URLs with spaces, controls,
            // unbalanced parens, or `<`/`>` need the angle-bracket destination
            // form to round-trip — bare destinations can't carry them.
            let dest = format_url_destination(url)?;
            let title_segment = format_title(title);
            Some((format!("{prefix}[{text}]({dest}{title_segment})"), None))
        }
        Style::Autolink => {
            // Only valid when text equals url *and* the URL is autolinkable.
            if !super::link_text_matches_url(text, url) || !is_autolink_safe(url) {
                return None;
            }
            // Images can't be autolinks.
            if is_image {
                return None;
            }
            Some((format!("<{url}>"), None))
        }
        Style::Full => {
            // For sources that need a fresh ref def (inline/url-inline/autolink),
            // make sure the URL can be serialized as a destination at all —
            // otherwise the appended `[label]: url` would be malformed and the
            // link wouldn't resolve.
            if !matches!(source, Style::Full | Style::Collapsed | Style::Shortcut)
                && format_url_destination(url).is_none()
            {
                return None;
            }
            // The label of a collapsed or shortcut reference is its text, and its
            // definition is the one it already resolves to.
            if matches!(source, Style::Collapsed | Style::Shortcut) {
                return Some((format!("{prefix}[{text}][{text}]"), None));
            }
            // Source coming *from* a reference style already has its own ref def;
            // never emit another one. For inline/url-inline/autolink sources, only
            // emit a fresh definition when the label generator says it's new
            // (i.e. it didn't reuse an existing definition's label for this URL).
            let LabelChoice { label, is_new } = labels.label_for(text, url, title);
            let need_def = !matches!(source, Style::Full | Style::Collapsed | Style::Shortcut) && is_new;
            let new_ref = need_def.then(|| RefDefInsert {
                label: label.clone(),
                url: url.to_string(),
                title: title.map(ToString::to_string),
            });
            Some((format!("{prefix}[{text}][{label}]"), new_ref))
        }
        Style::Collapsed => {
            // Collapsed `[text][]`: `text` is both the display and the label.
            // Reject when `text` can't form a valid label (empty, whitespace-only,
            // or contains an unescaped `]`/`[` that breaks the bracket form).
            if !is_valid_label_text(text) {
                return None;
            }
            // Collapsed requires the label to equal the text (after CommonMark
            // normalization). Only safe when the source's reference id already
            // matches the text — otherwise we'd need to rename a ref def, which
            // is intentionally out of scope.
            if !label_matches_text(text, source, original, labels) {
                return None;
            }
            // If we'd be emitting a fresh ref def, the URL must be expressible
            // as a CommonMark destination.
            if !matches!(source, Style::Full | Style::Collapsed | Style::Shortcut)
                && format_url_destination(url).is_none()
            {
                return None;
            }
            let new_ref = match prepare_collapsed_or_shortcut_def(text, url, title, source, labels) {
                RefPrep::Reuse => None,
                RefPrep::Emit(def) => Some(def),
                RefPrep::Unsafe => return None,
            };
            Some((format!("{prefix}[{text}][]"), new_ref))
        }
        Style::Shortcut => {
            if !is_valid_label_text(text) {
                return None;
            }
            if !label_matches_text(text, source, original, labels) {
                return None;
            }
            if !matches!(source, Style::Full | Style::Collapsed | Style::Shortcut)
                && format_url_destination(url).is_none()
            {
                return None;
            }
            // Shortcut is `[text]` with no trailing brackets. CommonMark §6.6
            // requires the label to be followed neither by `(` (inline-link
            // syntax) nor by `[` (full or collapsed reference syntax) — those
            // make the parser reinterpret `[text]<follower>` as a different
            // link, silently retargeting the destination. Reject the
            // conversion when the source span's immediate next byte would
            // trigger that reparse.
            if matches!(follower, Some(b'(' | b'[')) {
                return None;
            }
            let new_ref = match prepare_collapsed_or_shortcut_def(text, url, title, source, labels) {
                RefPrep::Reuse => None,
                RefPrep::Emit(def) => Some(def),
                RefPrep::Unsafe => return None,
            };
            Some((format!("{prefix}[{text}]"), new_ref))
        }
    }
}

/// Outcome of preparing a reference definition for a collapsed/shortcut target.
enum RefPrep {
    /// The conversion is safe and an existing definition already covers the URL.
    Reuse,
    /// The conversion is safe and a fresh definition needs to be appended.
    Emit(RefDefInsert),
    /// The conversion is unsafe (label collides with a different URL); abort.
    Unsafe,
}

/// For collapsed/shortcut targets, ensure a reference definition with id == text
/// exists for the given URL.
///
/// - Reference-style sources (full/collapsed/shortcut) already have a matching def
///   (we wouldn't be here if it didn't match the text), so return `Reuse`.
/// - Inline-style sources (inline/url-inline/autolink) need a fresh def. Reserve
///   `text` as the exact label; if it collides with a different URL the conversion
///   isn't safe and we return `Unsafe`.
fn prepare_collapsed_or_shortcut_def(
    text: &str,
    url: &str,
    title: Option<&str>,
    source: Style,
    labels: &mut LabelGenerator,
) -> RefPrep {
    match source {
        Style::Full | Style::Collapsed | Style::Shortcut => RefPrep::Reuse,
        Style::Inline | Style::UrlInline | Style::Autolink => match labels.reserve_exact(text, url, title) {
            None => RefPrep::Unsafe,
            Some(LabelChoice { is_new: false, .. }) => RefPrep::Reuse,
            Some(LabelChoice { label, is_new: true }) => RefPrep::Emit(RefDefInsert {
                label,
                url: url.to_string(),
                title: title.map(ToString::to_string),
            }),
        },
    }
}

/// Keep literal autolink punctuation from becoming label markup or entities.
fn escape_autolink_text(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for ch in text.chars() {
        if matches!(
            ch,
            '\\' | '`' | '*' | '_' | '[' | ']' | '&' | '<' | '>' | '~' | '!' | '$' | '^' | '=' | '{' | '}' | '|'
        ) {
            escaped.push('\\');
        }
        escaped.push(ch);
    }
    escaped
}

/// True iff `text` (already unescaped by pulldown-cmark) can be spliced into
/// `[text]` or `[text][]` and still parse as a single CommonMark link.
///
/// Rejects:
/// - Empty / whitespace-only text — CommonMark §6.3 requires at least one
///   non-whitespace character in a link label.
/// - Text containing literal `[` or `]` — re-escaping them isn't supported,
///   and emitting them raw would terminate the label early or introduce
///   ambiguous nesting.
fn is_valid_label_text(text: &str) -> bool {
    if text.chars().all(char::is_whitespace) {
        return false;
    }
    !text.contains(['[', ']'])
}

/// True iff the existing reference id (from the source span) matches the link
/// text as the flavor's reader matches labels. For non-reference sources we'd be
/// creating a new ref def with `id == text`, which always satisfies the
/// constraint — return true so collapsed/shortcut targets are reachable.
fn label_matches_text(text: &str, source: Style, original: &str, labels: &LabelGenerator) -> bool {
    match source {
        Style::Full => {
            // `[text][ref]` — extract ref portion and compare.
            extract_full_ref(original).is_some_and(|r| labels.labels_match(&r, text))
        }
        Style::Collapsed | Style::Shortcut => true, // already matches by construction
        Style::Inline | Style::UrlInline | Style::Autolink => {
            // A new ref def will be created with the text as id; trivially matches.
            true
        }
    }
}

/// Extract the `ref` portion of `[text][ref]`, accounting for nested brackets in text.
fn extract_full_ref(span: &str) -> Option<String> {
    // Scan from the end backwards through balanced brackets.
    let bytes = span.as_bytes();
    if bytes.last() != Some(&b']') {
        return None;
    }
    let mut depth = 0i32;
    for (i, &b) in bytes.iter().enumerate().rev() {
        match b {
            b']' => depth += 1,
            b'[' => {
                depth -= 1;
                if depth == 0 {
                    let inner = &span[i + 1..bytes.len() - 1];
                    return Some(inner.to_string());
                }
            }
            _ => {}
        }
    }
    None
}

/// Format a title with its leading space, choosing a delimiter that won't
/// conflict with the title content. Used for both inline destinations
/// (`[t](url "title")`) and reference definitions (`[id]: url "title"`); the
/// CommonMark grammar for the title segment is identical in both contexts.
///
/// The input title is the *unescaped* form (as produced by pulldown-cmark), so
/// every literal backslash must be re-escaped on the way out — otherwise the
/// next character would be reinterpreted as an escape sequence by the parser.
fn format_title(title: Option<&str>) -> String {
    let Some(t) = title else {
        return String::new();
    };
    let has_backslash = t.contains('\\');
    let has_ampersand = t.contains('&');
    let has_dq = t.contains('"');
    let has_sq = t.contains('\'');
    let has_paren = t.contains('(') || t.contains(')');

    // Fast path: title contains nothing that needs escaping for the chosen delim.
    if !has_backslash && !has_ampersand {
        if !has_dq {
            return format!(" \"{t}\"");
        }
        if !has_sq {
            return format!(" '{t}'");
        }
        if !has_paren {
            return format!(" ({t})");
        }
    }

    // Slow path: escape backslashes plus the chosen delimiter. Pick the
    // delimiter that's not already in the title (so we only re-escape `\`),
    // falling back to double-quote when every delimiter conflicts.
    if !has_dq {
        format!(" \"{}\"", escape_in_title(t, &['"']))
    } else if !has_sq {
        format!(" '{}'", escape_in_title(t, &['\'']))
    } else if !has_paren {
        format!(" ({})", escape_in_title(t, &['(', ')']))
    } else {
        format!(" \"{}\"", escape_in_title(t, &['"']))
    }
}

/// Escape backslashes, entity markers, and delimiters so the title round-trips through
/// CommonMark parsing.
fn escape_in_title(title: &str, delims: &[char]) -> String {
    let mut out = String::with_capacity(title.len() + 4);
    for ch in title.chars() {
        if ch == '\\' || ch == '&' || delims.contains(&ch) {
            out.push('\\');
        }
        out.push(ch);
    }
    out
}

/// Serialize a URL as a CommonMark link destination — bare or angle-bracketed.
///
/// CommonMark §6.6 has two link-destination forms:
/// - **Bare**: a non-empty run of non-control, non-space characters that
///   doesn't start with `<` and includes parentheses only as balanced pairs.
/// - **Angle**: any characters between `<` and `>`, except for ASCII line
///   breaks and unescaped `<` / `>`.
///
/// Returns `None` for URLs that can't be expressed in either form (currently
/// any URL containing a line break or other ASCII control character).
fn format_url_destination(url: &str) -> Option<String> {
    // Neither destination form admits line breaks; ASCII control characters
    // are similarly disallowed.
    if url.chars().any(|c| c == '\r' || c == '\n' || c.is_ascii_control()) {
        return None;
    }

    // The bare form forbids spaces/tabs and unbalanced parens. CommonMark
    // technically allows `<` and `>` in the bare form (as long as the URL
    // doesn't *start* with `<`), but real-world parsers tokenize `<...>`
    // mid-URL as an HTML tag, breaking the round-trip — so we conservatively
    // route any URL containing `<` or `>` through the angle form.
    let needs_angle = url.is_empty()
        || url.starts_with('<')
        || url.contains(' ')
        || url.contains('\t')
        || url.contains(['<', '>', '\\'])
        || (url.contains('&') && url.contains(';'))
        || !parens_balanced(url);

    if !needs_angle {
        return Some(url.to_string());
    }

    // Angle-bracketed: escape literal `<`, `>`, and `\` so the round-trip
    // through CommonMark recovers the original characters.
    let mut out = String::with_capacity(url.len() + 4);
    out.push('<');
    for ch in url.chars() {
        if matches!(ch, '\\' | '<' | '>' | '&') {
            out.push('\\');
        }
        out.push(ch);
    }
    out.push('>');
    Some(out)
}

/// True iff every `(` in `url` has a matching `)` later, and they nest. Used
/// to decide whether the bare link-destination form can carry the URL.
/// Backslash-escaped parens don't count toward the balance.
fn parens_balanced(url: &str) -> bool {
    let bytes = url.as_bytes();
    let mut depth = 0i32;
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' if i + 1 < bytes.len() => i += 2,
            b'(' => {
                depth += 1;
                i += 1;
            }
            b')' => {
                depth -= 1;
                if depth < 0 {
                    return false;
                }
                i += 1;
            }
            _ => i += 1,
        }
    }
    depth == 0
}

/// Validate that a URL is safe to wrap in an autolink (`<url>`) **without
/// changing the resulting destination**.
///
/// CommonMark §6.5 has two autolink forms:
/// - **URI autolink** (`<scheme:rest>`) preserves the URL: `<https://x>`
///   resolves to URL `https://x`.
/// - **Email autolink** (`<addr>`) implicitly adds a `mailto:` prefix:
///   `<me@example.com>` resolves to URL `mailto:me@example.com`.
///
/// For MD054's auto-fix to be lossless, we only treat URI-form URLs as
/// autolink-safe targets. Bare emails are deliberately rejected: wrapping a
/// bare-email URL in `<...>` would silently retarget the link to a
/// `mailto:`-prefixed destination. Email-typed source autolinks are handled
/// separately in the conversion path, where their resolved URL is recovered
/// by adding the `mailto:` prefix explicitly.
fn is_autolink_safe(url: &str) -> bool {
    if url.is_empty() {
        return false;
    }
    // CommonMark forbids ASCII controls (incl. tab/newline/CR), space, `<`,
    // and `>` in the autolink body.
    if url
        .chars()
        .any(|c| c.is_ascii_control() || c == ' ' || c == '<' || c == '>')
    {
        return false;
    }
    is_uri_autolink(url)
}

/// Whether the flavor's reader links `<url>` and shows the same text the
/// inline link `[url](url)` shows.
///
/// CommonMark links every scheme. Python-Markdown links http, https, ftp and
/// ftps in any case, kramdown only their lowercase forms, and `mailto:`
/// autolinks drop the scheme from the text in both. Pandoc links the schemes
/// it knows, the registered ones, in any case; ftps is not one of them. The
/// Pandoc list here is the common part of its list.
fn flavor_links_autolink(flavor: crate::config::MarkdownFlavor, url: &str) -> bool {
    use crate::config::MarkdownFlavor;
    const PANDOC_SCHEMES: &[&str] = &[
        "doi", "file", "ftp", "geo", "git", "gopher", "http", "https", "irc", "ircs", "ldap", "magnet", "mailto",
        "news", "nntp", "sftp", "sms", "ssh", "svn", "tel", "telnet", "urn", "webcal", "ws", "wss", "xmpp",
    ];
    let scheme = url.split_once(':').map_or("", |(scheme, _)| scheme);
    let web = url[scheme.len()..].starts_with("://")
        && ["http", "https", "ftp", "ftps"].contains(&scheme.to_ascii_lowercase().as_str());
    match flavor {
        MarkdownFlavor::MkDocs => web,
        MarkdownFlavor::Kramdown => web && scheme.bytes().all(|b| b.is_ascii_lowercase()),
        _ if flavor.is_pandoc_compatible() => PANDOC_SCHEMES.contains(&scheme.to_ascii_lowercase().as_str()),
        _ => true,
    }
}

/// CommonMark §6.5 URI autolink scheme check: ASCII letter, then 1..=31 of
/// `[A-Za-z0-9+.-]`, terminated by `:`.
fn is_uri_autolink(url: &str) -> bool {
    let bytes = url.as_bytes();
    if !bytes.first().is_some_and(u8::is_ascii_alphabetic) {
        return false;
    }
    let mut i = 1;
    while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || matches!(bytes[i], b'+' | b'-' | b'.')) {
        i += 1;
    }
    if !(2..=32).contains(&i) {
        return false;
    }
    i < bytes.len() && bytes[i] == b':'
}

/// Document-wide formatting for per-warning EOF reference insertions.
///
/// Inserted at byte offset `content.len()` (a zero-width range), this prepends
/// the line-ending separator(s) needed to detach the new ref-def from any
/// trailing text on the previous line. The whole-document `apply()` path
/// trims and re-adds trailing newlines deterministically; the per-warning
/// path can't rearrange the document's tail, so we count existing trailing
/// EOL sequences and pad up to exactly two so the ref-def is preceded by a
/// blank line, matching CommonMark §4.7's block-context requirement.
pub(super) struct RefDefAppender {
    eol: &'static str,
    padding: usize,
}

impl RefDefAppender {
    pub(super) fn new(content: &str) -> Self {
        Self {
            eol: crate::utils::line_ending::detect_line_ending(content),
            padding: if content.is_empty() {
                0
            } else {
                2_usize.saturating_sub(count_trailing_eol_sequences(content))
            },
        }
    }

    /// Render a complete insertion for an individual quick fix, or return
    /// `None` if the URL cannot be expressed as a CommonMark destination.
    pub(super) fn render(&self, def: &RefDefInsert) -> Option<String> {
        let dest = format_url_destination(&def.url)?;
        let mut out = String::with_capacity(def.label.len() + dest.len() + 8);
        for _ in 0..self.padding {
            out.push_str(self.eol);
        }
        out.push('[');
        out.push_str(&def.label);
        out.push_str("]: ");
        out.push_str(&dest);
        out.push_str(&format_title(def.title.as_deref()));
        out.push_str(self.eol);
        Some(out)
    }
}

/// Count the number of trailing line-ending sequences in `s`, where each of
/// `\r\n`, `\n`, and `\r` counts as exactly one sequence. Mixed-style tails
/// (e.g. `\r\n\n`) are counted exactly — `\r\n\n` is two sequences, not 1.5.
///
/// Used by `RefDefAppender` to decide how many EOLs to prepend so the
/// inserted ref-def lands after exactly one blank line, regardless of the
/// document's line-ending style or any inconsistencies in its tail.
fn count_trailing_eol_sequences(s: &str) -> usize {
    let bytes = s.as_bytes();
    let mut count = 0;
    let mut i = bytes.len();
    while i > 0 {
        match bytes[i - 1] {
            b'\n' => {
                count += 1;
                i -= 1;
                // A preceding `\r` belongs to this `\n` as a single CRLF
                // sequence — consume it as part of the same EOL.
                if i > 0 && bytes[i - 1] == b'\r' {
                    i -= 1;
                }
            }
            b'\r' => {
                count += 1;
                i -= 1;
            }
            _ => break,
        }
    }
    count
}

/// Apply a fix plan to the document and return the new content.
pub(super) fn apply(content: &str, plan: FixPlan) -> String {
    if plan.is_empty() {
        return content.to_string();
    }

    // Split paired entries into the two streams `apply()` consumes.
    let mut edits: Vec<SpanEdit> = Vec::with_capacity(plan.entries.len());
    let mut new_refs: Vec<RefDefInsert> = Vec::new();
    for entry in plan.entries {
        edits.push(entry.edit);
        if let Some(r) = entry.new_ref {
            new_refs.push(r);
        }
    }

    // Apply span edits in reverse order of start offset so earlier offsets
    // remain valid as we mutate.
    edits.sort_by_key(|e| std::cmp::Reverse(e.range.start));

    let mut out = content.to_string();
    for edit in edits {
        out.replace_range(edit.range, &edit.replacement);
    }

    if !new_refs.is_empty() {
        // Match the source document's line-ending style so a CRLF file doesn't
        // come back with mixed `\r\n` (existing) and `\n` (appended) endings.
        let eol = crate::utils::line_ending::detect_line_ending(content);

        // Dedupe by label, URL, *and* title: identical entries can be produced
        // when two links share a destination and the planner attached new_ref
        // to both. Title is part of the destination identity so two defs that
        // differ only in title must NOT be merged.
        let mut seen: HashSet<(String, String, Option<String>)> = HashSet::new();
        let mut block = String::new();
        for r in &new_refs {
            let key = (r.label.clone(), r.url.clone(), r.title.clone());
            if !seen.insert(key) {
                continue;
            }
            // URLs that can't be rendered (line breaks etc.) are dropped — the
            // corresponding link wouldn't have produced a viable replacement
            // either, so emitting an unmatched ref def would be worse.
            let Some(dest) = format_url_destination(&r.url) else {
                continue;
            };
            block.push('[');
            block.push_str(&r.label);
            block.push_str("]: ");
            block.push_str(&dest);
            block.push_str(&format_title(r.title.as_deref()));
            block.push_str(eol);
        }
        if !block.is_empty() {
            // Strip any trailing run of newlines/carriage returns from the
            // current document, then re-add exactly one blank line in the
            // detected style before the appended block. Trimming both `\n`
            // and `\r` is important on CRLF docs — a plain `\n` trim would
            // leave a stray `\r` behind.
            let trimmed_end = out.trim_end_matches(['\n', '\r']).len();
            out.truncate(trimmed_end);
            if !out.is_empty() {
                out.push_str(eol);
                out.push_str(eol);
            }
            out.push_str(&block);
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_plan_matches_pairwise(ranges: &[Range<usize>]) {
        let expected: Vec<_> = (0..ranges.len())
            .filter(|&i| {
                !(0..ranges.len()).any(|j| i != j && ranges[i].start < ranges[j].end && ranges[j].start < ranges[i].end)
            })
            .collect();
        let pending = ranges
            .iter()
            .enumerate()
            .map(|(i, range)| {
                (
                    SpanEdit {
                        range: range.clone(),
                        replacement: i.to_string(),
                    },
                    Some(RefDefInsert {
                        label: format!("ref-{i}"),
                        url: format!("https://example.com/{i}"),
                        title: Some(format!("title-{i}")),
                    }),
                )
            })
            .collect();
        let plan = finalize_plan(pending);
        let actual: Vec<usize> = plan
            .entries
            .iter()
            .map(|entry| entry.edit.replacement.parse().unwrap())
            .collect();
        assert_eq!(actual, expected, "{ranges:?}");
        for (entry, i) in plan.entries.iter().zip(expected) {
            assert_eq!(entry.edit.range, ranges[i]);
            let definition = entry.new_ref.as_ref().unwrap();
            assert_eq!(definition.label, format!("ref-{i}"));
            assert_eq!(definition.url, format!("https://example.com/{i}"));
            assert_eq!(definition.title, Some(format!("title-{i}")));
        }
    }

    #[test]
    fn finalize_plan_preserves_conflicts_order_and_definitions() {
        for ranges in [
            vec![],
            vec![20..30, 0..10, 10..20, 5..15],
            vec![0..4, 0..4, 8..10],
            vec![0..100, 5..6, 7..8, 100..110],
            vec![0..4, 3..7, 6..10, 20..21],
            vec![2..2, 2..4, 0..3, 4..4, 4..5],
            vec![0..usize::MAX, 10..11, usize::MAX..usize::MAX],
        ] {
            assert_plan_matches_pairwise(&ranges);
        }
    }

    proptest::proptest! {
        #![proptest_config(proptest::test_runner::Config::with_cases(256))]
        #[test]
        fn finalize_plan_matches_pairwise_conflicts(
            endpoints in proptest::collection::vec((0_usize..400, 0_usize..400), 0..64)
        ) {
            assert_plan_matches_pairwise(
                &endpoints.into_iter().map(|(a, b)| a.min(b)..a.max(b)).collect::<Vec<_>>()
            );
        }
    }

    #[test]
    fn extract_full_ref_simple() {
        assert_eq!(extract_full_ref("[text][ref]"), Some("ref".into()));
        assert_eq!(extract_full_ref("[a b c][some ref]"), Some("some ref".into()));
    }

    #[test]
    fn extract_full_ref_with_brackets_in_text() {
        assert_eq!(extract_full_ref("[`a[0]`][ref]"), Some("ref".into()));
    }

    #[test]
    fn count_trailing_eol_sequences_handles_all_styles() {
        assert_eq!(count_trailing_eol_sequences(""), 0);
        assert_eq!(count_trailing_eol_sequences("abc"), 0);

        // LF
        assert_eq!(count_trailing_eol_sequences("abc\n"), 1);
        assert_eq!(count_trailing_eol_sequences("abc\n\n"), 2);
        assert_eq!(count_trailing_eol_sequences("abc\n\n\n"), 3);

        // CRLF — each `\r\n` is one sequence.
        assert_eq!(count_trailing_eol_sequences("abc\r\n"), 1);
        assert_eq!(count_trailing_eol_sequences("abc\r\n\r\n"), 2);

        // CR alone
        assert_eq!(count_trailing_eol_sequences("abc\r"), 1);
        assert_eq!(count_trailing_eol_sequences("abc\r\r"), 2);

        // Mixed tails — `\r\n\n` is exactly two sequences (CRLF + LF), not
        // 1.5 like the previous byte-based heuristic produced.
        assert_eq!(count_trailing_eol_sequences("abc\r\n\n"), 2);
        assert_eq!(count_trailing_eol_sequences("abc\n\r\n"), 2);
    }

    #[test]
    fn render_ref_def_append_pads_exactly_one_blank_line() {
        let def = RefDefInsert {
            label: "x".to_string(),
            url: "https://example.com".to_string(),
            title: None,
        };

        // No trailing EOL → prepend two so we end up with `\n\n[x]: …\n`.
        let appended = RefDefAppender::new("body").render(&def).unwrap();
        assert_eq!(appended, "\n\n[x]: https://example.com\n");

        // Exactly one trailing EOL → prepend one to make a blank line.
        let appended = RefDefAppender::new("body\n").render(&def).unwrap();
        assert_eq!(appended, "\n[x]: https://example.com\n");

        // Already a blank line (two EOLs) → no padding needed.
        let appended = RefDefAppender::new("body\n\n").render(&def).unwrap();
        assert_eq!(appended, "[x]: https://example.com\n");

        // CRLF, exactly one trailing CRLF → prepend one CRLF.
        let appended = RefDefAppender::new("body\r\n").render(&def).unwrap();
        assert_eq!(appended, "\r\n[x]: https://example.com\r\n");

        // CRLF + bare LF mixed tail (3 bytes, 2 sequences) — must be
        // recognized as already having a blank line, no padding added.
        // The previous byte-count heuristic over-padded this case.
        // `detect_line_ending` resolves a tied LF/CRLF count to LF.
        let appended = RefDefAppender::new("body\r\n\n").render(&def).unwrap();
        assert_eq!(appended, "[x]: https://example.com\n");
    }

    #[test]
    fn ref_appender_reuses_document_endings_for_individual_fixes() {
        for (content, prefix, eol) in [
            ("", "", "\n"),
            ("body", "\n\n", "\n"),
            ("body\r", "\n", "\n"),
            ("body\n\n\n", "", "\n"),
            ("a\r\nb\n", "\n", "\n"),
            ("a\r\nb\r\nc\n", "\r\n", "\r\n"),
            ("a\r\nb\r\nc", "\r\n\r\n", "\r\n"),
            ("body\r\n\r\n\n", "", "\r\n"),
        ] {
            let appender = RefDefAppender::new(content);
            for label in ["first", "second"] {
                let mut definition = RefDefInsert {
                    label: label.to_string(),
                    url: "https://example.com".to_string(),
                    title: Some("日本🙂".to_string()),
                };
                assert_eq!(
                    appender.render(&definition).unwrap(),
                    format!("{prefix}[{label}]: https://example.com \"日本🙂\"{eol}"),
                    "{content:?}"
                );
                definition.url.push('\n');
                assert!(appender.render(&definition).is_none());
            }
        }
    }

    #[test]
    fn format_title_picks_non_conflicting_delimiter() {
        assert_eq!(format_title(Some("plain")), r#" "plain""#);
        assert_eq!(format_title(Some(r#"has "double""#)), r#" 'has "double"'"#);
        assert_eq!(format_title(Some("has 'single'")), r#" "has 'single'""#);
        // Both quote types present, no parens — fall back to parens.
        assert_eq!(format_title(Some(r#""and 'both'"#)), r#" ("and 'both')"#);
        // All three delimiters present — escape double-quotes.
        assert_eq!(
            format_title(Some(r#""both' (and parens)"#)),
            r#" "\"both' (and parens)""#
        );
        assert_eq!(format_title(None), "");
    }

    #[test]
    fn format_title_escapes_backslashes_to_round_trip() {
        // A single literal backslash must be doubled — otherwise CommonMark
        // would re-parse the next character as an escape sequence.
        assert_eq!(format_title(Some(r"\")), r#" "\\""#);
        // Backslash followed by the chosen delimiter: both must be escaped so
        // they decode back to the same characters.
        assert_eq!(format_title(Some("\\\"")), r#" '\\"'"#); // has " → uses '
        assert_eq!(format_title(Some("\\'")), r#" "\\'""#); // has ' → uses "
        // All quote types present: fall back to double-quote with full escaping.
        assert_eq!(format_title(Some("\\\"'(")), r#" "\\\"'(""#);
    }

    #[test]
    fn format_title_round_trips_through_pulldown() {
        use pulldown_cmark::{Event, Tag};
        // For each non-empty title we emit, parse the resulting reference def
        // back through pulldown-cmark and assert the recovered title matches.
        let cases = [
            "plain",
            r#"has "double""#,
            "has 'single'",
            r#""and 'both'"#,
            r#""both' (and parens)"#,
            r"\",
            "\\\"",
            "\\'",
            "\\\"'(",
            "ends with backslash\\",
            "interior \\backslash inside",
        ];
        for original in cases {
            let formatted = format_title(Some(original));
            // Build a reference definition: `[id]: url<formatted-title>\n[id]\n`
            let doc = format!("[id]: https://example.com{formatted}\n\n[id]\n");
            let parser = pulldown_cmark::Parser::new(&doc);
            let mut recovered: Option<String> = None;
            for event in parser {
                if let Event::Start(Tag::Link { title, .. }) = event {
                    recovered = Some(title.to_string());
                    break;
                }
            }
            assert_eq!(
                recovered.as_deref(),
                Some(original),
                "format_title({original:?}) did not round-trip; emitted={formatted:?}"
            );
        }
    }

    #[test]
    fn is_autolink_safe_basic() {
        assert!(is_autolink_safe("https://example.com"));
        assert!(is_autolink_safe("ftp://x.org/a"));
        assert!(!is_autolink_safe(""));
        assert!(!is_autolink_safe("/relative"));
        assert!(!is_autolink_safe("has space.com"));
        assert!(!is_autolink_safe("<https://x>"));
    }

    #[test]
    fn is_autolink_safe_rejects_control_characters() {
        // Tab, newline, CR, and other control chars are not valid in autolink bodies.
        assert!(!is_autolink_safe("https://x.com/\t"));
        assert!(!is_autolink_safe("https://x.com/\npath"));
        assert!(!is_autolink_safe("https://x.com/\r"));
        assert!(!is_autolink_safe("https://x.com/\u{7f}")); // DEL
        assert!(!is_autolink_safe("https://x.com/\u{0}"));
    }

    #[test]
    fn is_autolink_safe_scheme_validation() {
        // Single-letter "scheme" (only one char before colon) — invalid.
        assert!(!is_autolink_safe("a:b"));
        // Scheme cannot start with digit.
        assert!(!is_autolink_safe("1ftp://x"));
        // Scheme cannot start with `+`/`-`/`.`.
        assert!(!is_autolink_safe("-bad:rest"));
        // Custom schemes with valid chars are fine.
        assert!(is_autolink_safe("git+ssh://example.com/repo"));
        assert!(is_autolink_safe("x-custom.scheme:rest"));
    }

    #[test]
    fn is_autolink_safe_rejects_bare_emails() {
        // Bare emails would be valid CommonMark autolinks but the implicit
        // `mailto:` prefix changes the destination, so MD054 must not treat
        // them as safe targets. The conversion path uses the source link's
        // `LinkType::Email` classification to handle email autolinks
        // explicitly with the `mailto:` prefix.
        assert!(!is_autolink_safe("me@example.com"));
        assert!(!is_autolink_safe("first.last@sub.example.co.uk"));
        assert!(!is_autolink_safe("a+b@example.com"));
        // The `mailto:`-prefixed forms ARE safe — they're URI autolinks.
        assert!(is_autolink_safe("mailto:me@example.com"));
        assert!(is_autolink_safe("mailto:first.last@sub.example.co.uk"));
    }

    #[test]
    fn parens_balanced_basic() {
        assert!(parens_balanced("plain"));
        assert!(parens_balanced("a(b)c"));
        assert!(parens_balanced("a(b(c)d)e"));
        assert!(!parens_balanced("a(b"));
        assert!(!parens_balanced("a)b"));
        assert!(!parens_balanced("a)b("));
        // Backslash-escaped parens don't count.
        assert!(parens_balanced(r"a\(b"));
        assert!(parens_balanced(r"a\)b"));
    }

    #[test]
    fn format_url_destination_uses_bare_when_safe() {
        assert_eq!(
            format_url_destination("https://example.com").as_deref(),
            Some("https://example.com")
        );
        // Balanced parens are fine in the bare form.
        assert_eq!(
            format_url_destination("https://x.com/a(b)c").as_deref(),
            Some("https://x.com/a(b)c")
        );
    }

    #[test]
    fn format_url_destination_uses_angle_for_spaces_and_unbalanced_parens() {
        assert_eq!(
            format_url_destination("./has space.md").as_deref(),
            Some("<./has space.md>")
        );
        assert_eq!(
            format_url_destination("https://x.com/a)b").as_deref(),
            Some("<https://x.com/a)b>")
        );
        assert_eq!(
            format_url_destination("https://x.com/a(b").as_deref(),
            Some("<https://x.com/a(b>")
        );
    }

    #[test]
    fn format_url_destination_escapes_brackets_inside_angles() {
        // `<` inside the angle-bracket destination must be backslash-escaped.
        assert_eq!(format_url_destination("a<b>c").as_deref(), Some(r"<a\<b\>c>"));
    }

    #[test]
    fn format_url_destination_rejects_line_breaks() {
        assert_eq!(format_url_destination("a\nb"), None);
        assert_eq!(format_url_destination("a\rb"), None);
    }

    #[test]
    fn format_url_destination_round_trips_through_pulldown() {
        use pulldown_cmark::{Event, Tag};
        let cases = [
            "https://example.com",
            "./relative/path.md",
            "./has space.md",
            "https://x.com/a(b)c",
            "https://x.com/a)b",
            "https://x.com/a(b",
            "a<b>c",
        ];
        for url in cases {
            let dest = format_url_destination(url).expect("expected serializable URL");
            let doc = format!("[t]({dest})\n");
            let parser = pulldown_cmark::Parser::new(&doc);
            let mut recovered: Option<String> = None;
            for event in parser {
                if let Event::Start(Tag::Link { dest_url, .. }) = event {
                    recovered = Some(dest_url.to_string());
                    break;
                }
            }
            assert_eq!(
                recovered.as_deref(),
                Some(url),
                "format_url_destination({url:?}) did not round-trip; emitted={dest:?}"
            );
        }
    }

    #[test]
    fn is_autolink_safe_rejects_non_uri_strings() {
        // Strings without a CommonMark URI scheme are never safe targets.
        assert!(!is_autolink_safe(""));
        assert!(!is_autolink_safe("plain text"));
        assert!(!is_autolink_safe("./relative/path.md"));
        // Schemes shorter than 2 chars or longer than 32 are rejected.
        assert!(!is_autolink_safe("a:short-scheme"));
        let long_scheme = "a".repeat(33);
        assert!(!is_autolink_safe(&format!("{long_scheme}:rest")));
    }
}

#[cfg(test)]
mod literal_title_tests {
    use super::*;
    use crate::rule::Rule;
    fn rendered(source: &str) -> String {
        let mut html = String::new();
        pulldown_cmark::html::push_html(&mut html, pulldown_cmark::Parser::new(source));
        html
    }
    #[test]
    fn md054_title_serialization_preserves_literal_entity_text() {
        for title in [
            "literal &copy;",
            "literal &#65;",
            "literal &#x41;",
            "literal &amp;",
            "内容 &copy;",
            "literal &copy; with \\\"quote",
            "literal &copy; with 'quote' (parentheses)",
        ] {
            let formatted = format_title(Some(title));
            let source = format!("[text](https://example.org{formatted})\n");
            let recovered = pulldown_cmark::Parser::new(&source).find_map(|event| match event {
                pulldown_cmark::Event::Start(pulldown_cmark::Tag::Link { title, .. }) => Some(title.into_string()),
                _ => None,
            });
            assert_eq!(recovered.as_deref(), Some(title), "{source}");
        }
    }
    #[test]
    fn md054_link_and_image_style_changes_preserve_native_title_values() {
        for full_target in [true, false] {
            let rule =
                super::super::MD054LinkImageStyle::new(false, false, full_target, !full_target, false, !full_target);
            for prefix in ["", "!"] {
                for title in [
                    "literal &amp;copy;",
                    "literal &#38;#65;",
                    "literal &#38;#x41;",
                    "literal \\&copy;",
                    "内容 &amp;amp;",
                ] {
                    for ending in ["\n", "\r\n"] {
                        let source = if full_target {
                            format!("{prefix}[text](https://example.org \"{title}\"){ending}")
                        } else {
                            format!("{prefix}[text][id]{ending}{ending}[id]: https://example.org \"{title}\"{ending}")
                        };
                        let ctx = crate::lint_context::LintContext::new(
                            &source,
                            crate::config::MarkdownFlavor::Standard,
                            None,
                        );
                        let fixed = rule.fix(&ctx).unwrap();
                        assert_ne!(fixed, source);
                        assert_eq!(rendered(&fixed), rendered(&source), "{source} -> {fixed}");
                        let ctx = crate::lint_context::LintContext::new(
                            &fixed,
                            crate::config::MarkdownFlavor::Standard,
                            None,
                        );
                        assert!(rule.check(&ctx).unwrap().is_empty(), "{fixed}");
                        assert_eq!(rule.fix(&ctx).unwrap(), fixed);
                    }
                }
            }
        }
    }

    #[test]
    fn shortcut_conversion_emits_one_def_for_normalized_equivalent_labels() {
        let cfg =
            toml::from_str::<super::super::md054_config::MD054Config>("inline = false\npreferred-style = \"shortcut\"")
                .unwrap();
        let rule = super::super::MD054LinkImageStyle::from_config_struct(cfg);
        let content = "[Foo](https://x.com) and [foo](https://x.com)\n";
        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let fixed = rule.fix(&ctx).unwrap();
        assert_eq!(fixed.matches(": https://x.com").count(), 1, "{fixed}");
    }
}
