use crate::lint_context::{LintContext, SourcePositions};
use crate::rule::{CrossFileScope, FixCapability, LintError, LintResult, LintWarning, Rule, RuleCategory, Severity};
use crate::rule_config_serde::RuleConfig;
use crate::rules::{LinkResolution, LinkResolver, begin_resolution_scope};
use crate::utils::anchor_styles::AnchorStyle;
use crate::utils::anchor_suggestions::AnchorSuggester;
use crate::utils::frontmatter_values;
use crate::utils::range_utils::byte_to_char_count;
use crate::workspace_index::{CrossFileLinkIndex, FileIndex, HeadingIndex, LinkOrigin, QuartoFile};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::cell::OnceCell;
use std::collections::{HashMap, HashSet};
use std::path::Path;

/// Configuration for MD051 (Link fragments)
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct MD051Config {
    /// Anchor generation style to match the target platform
    #[serde(default, alias = "anchor_style")]
    pub anchor_style: AnchorStyle,

    /// Match link fragments against headings case-insensitively.
    ///
    /// rumdl defaults to `true` (permissive matching), which deviates from
    /// markdownlint's default of `false`. Set this to `false` for strict
    /// markdownlint parity.
    #[serde(default = "default_ignore_case", alias = "ignore_case")]
    pub ignore_case: bool,

    /// Optional regex applied to the fragment text (without the leading `#`).
    /// Fragments that match are skipped — useful for runtime-generated anchors
    /// (e.g., footnote IDs) that aren't visible to the linter.
    #[serde(default, alias = "ignored_pattern")]
    pub ignored_pattern: Option<String>,

    /// Also check fragments in path-shaped frontmatter values.
    ///
    /// Off by default, because frontmatter has no syntax marking a value as a
    /// link: a path-shaped value is only a guess at one. Static-site generators
    /// also resolve frontmatter paths from the site root rather than the
    /// document's own directory, so checking them like body links reports
    /// working paths as broken.
    ///
    /// Enable it for projects whose frontmatter links really are relative to
    /// the document, and use `ignore-frontmatter-fields` for the keys that are
    /// not.
    ///
    /// Example:
    /// ```toml
    /// [MD051]
    /// check-frontmatter = true
    /// ignore-frontmatter-fields = ["image", "cover"]
    /// ```
    #[serde(default)]
    pub check_frontmatter: bool,

    /// Top-level frontmatter keys whose values are not checked. Matched
    /// case-insensitively. A parent key excludes its whole subtree. Applies
    /// only when `check-frontmatter` is enabled.
    #[serde(default)]
    pub ignore_frontmatter_fields: Vec<String>,

    /// Also check the fragments of inline links written inside HTML comments.
    ///
    /// Off by default: a comment is not rendered, so a link in one is not a
    /// link the reader can follow. A `#heading` link resolves against this
    /// document's headings and a `file.md#heading` link against the other
    /// file's, as a link in the text does. A heading written inside a comment
    /// is never an anchor. Only inline links are read; images, autolinks,
    /// reference links and linter directive comments are not, and nothing
    /// inside a comment is ever rewritten.
    ///
    /// Example:
    /// ```toml
    /// [MD051]
    /// html-comments = true
    /// ```
    #[serde(default, alias = "html_comments")]
    pub html_comments: bool,
}

fn default_ignore_case() -> bool {
    true
}

impl Default for MD051Config {
    fn default() -> Self {
        Self {
            anchor_style: AnchorStyle::default(),
            ignore_case: true,
            ignored_pattern: None,
            check_frontmatter: false,
            ignore_frontmatter_fields: Vec::new(),
            html_comments: false,
        }
    }
}

impl RuleConfig for MD051Config {
    const RULE_NAME: &'static str = "MD051";

    fn patterns(&self) -> Vec<(&'static str, &str)> {
        self.ignored_pattern
            .iter()
            .map(|pattern| ("ignored-pattern", pattern.as_str()))
            .collect()
    }
}

/// Rule MD051: Link fragments
///
/// See [docs/md051.md](../../docs/md051.md) for full documentation, configuration, and examples.
///
/// This rule validates that link anchors (the part after #) point to existing headings.
/// Supports both same-document anchors and cross-file fragment links when linting a workspace.
#[derive(Clone)]
pub struct MD051LinkFragments {
    config: MD051Config,
    /// Pre-compiled `ignored_pattern` regex. `None` if the user did not set the
    /// option, or if the pattern does not compile (which
    /// [`RuleConfig::config_problems`] reports).
    ignored_pattern_regex: Option<Regex>,
    /// `ignore_frontmatter_fields` lowercased for case-insensitive matching.
    ignored_front_matter_fields: HashSet<String>,
    /// Whether `config.anchor_style` was chosen rather than derived from a
    /// flavor. Unpinned, the style follows the flavor of the file being
    /// checked; see [`MD051LinkFragments::anchor_style`].
    anchor_style_pinned: bool,
    /// Where a cross-file link leads, answered as MD057 answers it, so a
    /// fragment is checked in the file MD057 says the link lands on.
    link_resolver: LinkResolver,
}

/// Anchor sets extracted from a single document, with parallel lowercase and
/// case-preserving storage. The `*_exact` sets are empty unless
/// `ignore_case = false` so the default permissive path costs no extra
/// allocations.
struct AnchorSets {
    markdown_headings: HashSet<String>,
    markdown_headings_exact: HashSet<String>,
    html_anchors: HashSet<String>,
    html_anchors_exact: HashSet<String>,
}

impl AnchorSets {
    /// Every anchor name the same-document lookup can match, in the case the
    /// lookup compares: lowercase under `ignore_case`, as written otherwise.
    fn names(&self, ignore_case: bool) -> impl Iterator<Item = &str> {
        let (markdown, html) = if ignore_case {
            (&self.markdown_headings, &self.html_anchors)
        } else {
            (&self.markdown_headings_exact, &self.html_anchors_exact)
        };
        markdown.iter().chain(html.iter()).map(String::as_str)
    }
}

impl Default for MD051LinkFragments {
    fn default() -> Self {
        Self::new()
    }
}

impl MD051LinkFragments {
    pub fn new() -> Self {
        Self::from_config_struct(MD051Config::default())
    }

    /// Create with specific anchor style (other options use defaults)
    pub fn with_anchor_style(style: AnchorStyle) -> Self {
        Self::from_config_struct(MD051Config {
            anchor_style: style,
            ..MD051Config::default()
        })
    }

    /// Create from a fully-populated config struct.
    ///
    /// Compiles `ignored_pattern` once. With an invalid regex the rule falls
    /// back to "no filter", so linting still works rather than silently
    /// swallowing every fragment.
    pub fn from_config_struct(config: MD051Config) -> Self {
        Self::build(config, true)
    }

    /// The shared constructor. `anchor_style_pinned` is false only when the
    /// style in `config` was derived from a flavor rather than chosen by the
    /// user, which is what lets [`Self::anchor_style`] re-derive it per file.
    fn build(config: MD051Config, anchor_style_pinned: bool) -> Self {
        let ignored_pattern_regex = config
            .ignored_pattern
            .as_deref()
            .and_then(|pattern| Regex::new(pattern).ok());
        let ignored_front_matter_fields = config
            .ignore_frontmatter_fields
            .iter()
            .map(|field| field.to_lowercase())
            .collect();
        Self {
            config,
            ignored_pattern_regex,
            ignored_front_matter_fields,
            anchor_style_pinned,
            link_resolver: LinkResolver::default(),
        }
    }

    /// The anchor style to generate fragments with for the file in `ctx`.
    ///
    /// A style the user pinned applies to every file. Otherwise it follows the
    /// flavor the file is parsed with, which `per-file-flavor` can make
    /// different from the global flavor the rule was constructed with, so it
    /// cannot be settled until a file is in hand.
    fn anchor_style(&self, ctx: &crate::lint_context::LintContext) -> AnchorStyle {
        if self.anchor_style_pinned {
            self.config.anchor_style
        } else {
            AnchorStyle::for_flavor(ctx.flavor)
        }
    }

    /// Extract all valid heading anchors from the document.
    ///
    /// Returns parallel lowercase + case-preserving sets so the same-document
    /// check can honor `ignore_case` consistently with cross-file lookups.
    /// The `*_exact` sets are only populated when `ignore_case = false` to
    /// avoid unnecessary allocations on the default permissive path.
    fn extract_headings_from_context(&self, ctx: &crate::lint_context::LintContext) -> AnchorSets {
        let track_exact = !self.config.ignore_case;
        let mut markdown_headings = HashSet::with_capacity(32);
        let mut markdown_headings_exact = if track_exact {
            HashSet::with_capacity(32)
        } else {
            HashSet::new()
        };
        let mut html_anchors = HashSet::with_capacity(16);
        let mut html_anchors_exact = if track_exact {
            HashSet::with_capacity(16)
        } else {
            HashSet::new()
        };
        let targets = ctx.document_anchors();
        for range in &targets.html {
            let id = &ctx.content[range.clone()];
            html_anchors.insert(id.to_lowercase());
            if track_exact {
                html_anchors_exact.insert(id.to_string());
            }
        }
        for range in &targets.attributes {
            let id = &ctx.content[range.clone()];
            markdown_headings.insert(id.to_lowercase());
            if track_exact {
                markdown_headings_exact.insert(id.to_string());
            }
        }
        for anchor in targets.headings(ctx, self.anchor_style(ctx)) {
            let heading = ctx.heading_on_line(anchor.line).expect("recorded heading").heading;
            if let Some(id) = &heading.custom_id {
                markdown_headings.insert(id.to_lowercase());
                if track_exact {
                    markdown_headings_exact.insert(id.clone());
                }
            }
            for fragment in anchor.primary.iter().chain(anchor.alias.iter()) {
                markdown_headings.insert(fragment.clone());
                if track_exact {
                    markdown_headings_exact.insert(fragment.clone());
                }
            }
        }

        AnchorSets {
            markdown_headings,
            markdown_headings_exact,
            html_anchors,
            html_anchors_exact,
        }
    }

    /// Fast check if URL is external (doesn't need to be validated)
    #[inline]
    fn is_external_url_fast(url: &str) -> bool {
        // Quick prefix checks for common protocols
        url.starts_with("http://")
            || url.starts_with("https://")
            || url.starts_with("ftp://")
            || url.starts_with("mailto:")
            || url.starts_with("tel:")
            || url.starts_with("//")
    }

    /// Split a destination that points into another document into the path
    /// as written and the fragment.
    ///
    /// A destination with anything before its query or fragment names a file,
    /// whatever that text looks like; which file, and whether it exists, is
    /// settled by the resolver MD057 uses. A destination only guessed to be
    /// something else, such as `file@name.md` read as an email address, is
    /// kept: the resolver leaves it unchecked, and its fragment is then
    /// checked only when the file it spells is in the index. `None` for a
    /// same-document fragment, a destination without one, and a URL.
    fn cross_file_parts(url: &str) -> Option<(&str, &str)> {
        let fragment_pos = url.find('#')?;
        if crate::workspace_index::strip_query_and_fragment(url).is_empty() || Self::is_external_url_fast(url) {
            return None;
        }
        Some((&url[..fragment_pos], &url[fragment_pos + 1..]))
    }

    /// The fragment of a destination that names an anchor in this document,
    /// for a destination this rule checks locally.
    ///
    /// `None` for a destination without a fragment or with an empty one, a URL,
    /// a fragment on another document (`cross_file_check` resolves those), and
    /// template or cross-reference syntax that only resembles a fragment.
    fn same_document_fragment(url: &str) -> Option<&str> {
        if !url.contains('#') || Self::is_external_url_fast(url) {
            return None;
        }

        // mdbook template placeholders ({{#VARIABLE}}): the `#` is part of the
        // template, not a fragment.
        if url.contains("{{#") && url.contains("}}") {
            return None;
        }

        // Quarto/RMarkdown cross-references (@fig-, @tbl-, @sec-, @eq-, or a
        // bare @identifier) are not HTML anchors.
        if url.starts_with('@') {
            return None;
        }

        if !crate::workspace_index::strip_query_and_fragment(url).is_empty() {
            return None;
        }

        let fragment = &url[url.find('#')? + 1..];

        // Liquid template variables and filters.
        if (url.contains("{{") && fragment.contains('|')) || fragment.ends_with("}}") || fragment.ends_with("%}") {
            return None;
        }

        (!fragment.is_empty()).then_some(fragment)
    }

    /// Associate a local finding with its fragment without encoding the
    /// fragment in a file link or relying on the spelling of the message.
    fn index_local_fragment(index: &mut FileIndex, url: &str, position: impl FnOnce() -> (usize, usize)) {
        if let Some(quarto) = &mut index.quarto
            && let Some(fragment) = Self::same_document_fragment(url)
        {
            quarto.fragments.insert(position(), fragment.to_owned());
        }
    }

    /// Whether this document has frontmatter the rule is configured to check.
    ///
    /// Gates the body-link early exits, which would otherwise skip a document
    /// whose only links sit in its frontmatter.
    fn checks_front_matter_of(&self, ctx: &crate::lint_context::LintContext) -> bool {
        self.config.check_frontmatter && ctx.front_matter_end_line() > 0
    }

    /// Frontmatter values that read as link destinations, or nothing when the
    /// rule is not configured to check frontmatter.
    fn front_matter_links(&self, ctx: &crate::lint_context::LintContext) -> Vec<frontmatter_values::FrontMatterLink> {
        if !self.checks_front_matter_of(ctx) {
            return Vec::new();
        }
        frontmatter_values::link_destinations(ctx)
            .into_iter()
            .filter(|link| !link.field_is_in(&self.ignored_front_matter_fields))
            .collect()
    }

    /// Whether the option reads comment links and this document has some.
    fn reads_comment_links(&self, ctx: &crate::lint_context::LintContext) -> bool {
        self.config.html_comments && ctx.html_comment_link_destinations().next().is_some()
    }

    /// Whether this rule's configuration reports a link written at `origin`.
    ///
    /// Applied when reading the workspace index rather than when building it:
    /// the index holds one entry per file while `check_frontmatter` and
    /// `ignore_front_matter_fields` resolve per file, so a link is indexed
    /// wherever it was written and every reader answers for itself.
    fn reports_link_from(&self, origin: &LinkOrigin) -> bool {
        match origin {
            LinkOrigin::Body => true,
            LinkOrigin::FrontMatter { field } => {
                self.config.check_frontmatter
                    && !field
                        .as_ref()
                        .is_some_and(|field| self.ignored_front_matter_fields.contains(field))
            }
            LinkOrigin::HtmlComment => self.config.html_comments,
        }
    }

    /// Whether a fragment is one the flavor or the configuration resolves
    /// outside the document's own anchors.
    fn fragment_is_exempt(&self, ctx: &crate::lint_context::LintContext, fragment: &str) -> bool {
        // MkDocs runtime-generated anchors:
        // - #fn:NAME, #fnref:NAME from the footnotes extension
        // - #+key.path or #+key:value from Material for MkDocs option references
        //   (e.g., #+type:abstract, #+toc.slugify, #+pymdownx.highlight.anchor_linenums)
        if ctx.flavor == crate::config::MarkdownFlavor::MkDocs
            && (fragment.starts_with("fn:")
                || fragment.starts_with("fnref:")
                || (fragment.starts_with('+') && (fragment.contains('.') || fragment.contains(':'))))
        {
            return true;
        }

        // Fragments matching the user-configured ignored_pattern
        self.ignored_pattern_regex
            .as_ref()
            .is_some_and(|re| re.is_match(fragment))
    }

    /// Whether a fragment names an anchor this document defines. Both HTML and
    /// markdown anchors honor the `ignore_case` option, mirroring markdownlint
    /// and the cross-file path.
    ///
    /// The fragment is tried as written first, then percent-decoded once, the
    /// order browsers use. An id that literally contains `%` therefore still
    /// resolves, and an escaped `%25` is never decoded a second time.
    fn fragment_resolves(&self, ctx: &LintContext, fragment: &str, anchors: &OnceCell<AnchorSets>) -> bool {
        let anchors = anchors.get_or_init(|| self.extract_headings_from_context(ctx));
        let names_anchor = |candidate: &str| {
            // Pandoc and Quarto slugs diverge from GitHub style for headings
            // that contain punctuation.
            if ctx.flavor.is_pandoc_compatible() && ctx.has_pandoc_slug(candidate) {
                return true;
            }
            if self.config.ignore_case {
                let lower = candidate.to_lowercase();
                anchors.html_anchors.contains(&lower) || anchors.markdown_headings.contains(&lower)
            } else {
                anchors.html_anchors_exact.contains(candidate) || anchors.markdown_headings_exact.contains(candidate)
            }
        };

        crate::workspace_index::fragment_matches(fragment, names_anchor)
    }

    /// The suggestion text for a same-document fragment that resolved to nothing.
    fn anchor_hint(
        &self,
        ctx: &LintContext,
        fragment: &str,
        anchors: &OnceCell<AnchorSets>,
        suggester: &OnceCell<AnchorSuggester>,
    ) -> String {
        suggester
            .get_or_init(|| {
                let anchors = anchors.get_or_init(|| self.extract_headings_from_context(ctx));
                AnchorSuggester::new(anchors.names(self.config.ignore_case))
            })
            .hint(fragment)
    }

    /// Report frontmatter fragments that name no anchor in this document.
    ///
    /// Only a fragment-only value is resolved here. A value that carries a path
    /// (`page.md#section`) is a cross-file link: `contribute_to_index` hands it
    /// to the workspace index and `cross_file_check` resolves it against the
    /// target file's anchors.
    fn check_front_matter(
        &self,
        ctx: &crate::lint_context::LintContext,
        links: &[frontmatter_values::FrontMatterLink],
        anchors: &OnceCell<AnchorSets>,
        suggester: &OnceCell<AnchorSuggester>,
        warnings: &mut Vec<LintWarning>,
    ) {
        for link in links {
            let line = ctx.lines[link.line - 1].content(ctx.content);
            let Some(fragment) = line[link.range.clone()].strip_prefix('#') else {
                continue;
            };
            if fragment.is_empty() {
                continue;
            }

            if self.fragment_is_exempt(ctx, fragment) || self.fragment_resolves(ctx, fragment, anchors) {
                continue;
            }

            let column = byte_to_char_count(line, link.range.start);
            warnings.push(LintWarning {
                rule_name: Some(self.name().to_string()),
                message: format!(
                    "Link anchor '#{fragment}' does not exist in document headings{}",
                    self.anchor_hint(ctx, fragment, anchors, suggester)
                ),
                line: link.line,
                column,
                end_line: link.line,
                end_column: column + 1 + fragment.chars().count(),
                severity: Severity::Error,
                fix: None,
            });
        }
    }
}

/// Whether `config` has MD051 read the links written in HTML comments. Run
/// modes that follow indexed links to the files they name use it to skip the
/// links no rule reads.
pub fn reads_comment_links(config: &crate::config::Config) -> bool {
    crate::rule_config_serde::load_rule_config::<MD051Config>(config).html_comments
}

impl Rule for MD051LinkFragments {
    fn name(&self) -> &'static str {
        "MD051"
    }

    fn description(&self) -> &'static str {
        "Link fragments should reference valid headings"
    }

    fn fix_capability(&self) -> FixCapability {
        FixCapability::Unfixable
    }

    fn should_skip(&self, ctx: &crate::lint_context::LintContext) -> bool {
        // Skip if no link fragments present. A document whose only links sit in
        // its frontmatter has no link syntax to find, so that shortcut only
        // applies when frontmatter is not being checked.
        if !ctx.likely_has_links_or_images() && !self.checks_front_matter_of(ctx) {
            return true;
        }
        // Check for # character (fragments)
        !ctx.has_char('#')
    }

    fn check(&self, ctx: &crate::lint_context::LintContext) -> LintResult {
        let mut warnings = Vec::new();

        if ctx.content.is_empty() || self.should_skip(ctx) {
            return Ok(warnings);
        }

        let front_matter_links = self.front_matter_links(ctx);
        if ctx.links().is_empty()
            && ctx.body_reference_definitions().next().is_none()
            && front_matter_links.is_empty()
            && !self.reads_comment_links(ctx)
        {
            return Ok(warnings);
        }

        // External, cross-file and exempt fragments do not need local anchors.
        // Share one extraction between body and frontmatter lookups that do.
        let anchors = OnceCell::new();
        let suggester = OnceCell::new();

        // Inline links of the document body. Reference links are checked once,
        // at their definition, below; wiki-links name files, not fragments.
        for link in ctx.body_links() {
            // Skip Pandoc/Quarto citations ([@citation], @citation)
            // Citations are bibliography references, not link fragments
            if ctx.flavor.is_pandoc_compatible() && ctx.is_in_citation(link.byte_offset) {
                continue;
            }

            let Some(fragment) = Self::same_document_fragment(&link.url) else {
                continue;
            };

            if self.fragment_is_exempt(ctx, fragment) {
                continue;
            }

            if !self.fragment_resolves(ctx, fragment, &anchors) {
                warnings.push(LintWarning {
                    rule_name: Some(self.name().to_string()),
                    message: format!(
                        "Link anchor '#{fragment}' does not exist in document headings{}",
                        self.anchor_hint(ctx, fragment, &anchors, &suggester)
                    ),
                    line: link.line,
                    column: link.start_col + 1,
                    end_line: link.end_line,
                    end_column: link.end_col + 1,
                    severity: Severity::Error,
                    fix: None,
                });
            }
        }

        // Inline links written in HTML comments, when the option reads them.
        // The report spans the written destination.
        if self.config.html_comments {
            let mut positions = SourcePositions::new(ctx.content, &ctx.lines);
            for link in ctx.html_comment_link_destinations() {
                if ctx.flavor.is_pandoc_compatible() && ctx.is_in_citation(link.destination.link_start) {
                    continue;
                }
                let full_url = link.destination.full_url();
                let Some(fragment) = Self::same_document_fragment(&full_url) else {
                    continue;
                };
                // A fragment with template syntax is not an anchor, as for the
                // links to other files.
                if fragment.contains("{{") || fragment.contains("{%") {
                    continue;
                }
                if self.fragment_is_exempt(ctx, fragment) || self.fragment_resolves(ctx, fragment, &anchors) {
                    continue;
                }
                let (_, line, column) = positions.position(link.full_range.start);
                let (_, end_line, end_column) = positions.position(link.full_range.end);
                warnings.push(LintWarning {
                    rule_name: Some(self.name().to_string()),
                    message: format!(
                        "Link anchor '#{fragment}' does not exist in document headings{}",
                        self.anchor_hint(ctx, fragment, &anchors, &suggester)
                    ),
                    line,
                    column: column + 1,
                    end_line,
                    end_column: end_column + 1,
                    severity: Severity::Error,
                    fix: None,
                });
            }
        }

        // A reference definition is checked whether or not anything uses it,
        // and reported once, on its destination, however many links use it.
        // A definition is the parser's, read as the parser decoded it; one whose
        // destination cannot be located is reported at its label.
        let mut positions = SourcePositions::new(ctx.content, &ctx.lines);
        for definition in ctx.body_reference_definitions() {
            let Some(fragment) = Self::same_document_fragment(definition.url) else {
                continue;
            };
            if self.fragment_is_exempt(ctx, fragment) || self.fragment_resolves(ctx, fragment, &anchors) {
                continue;
            }
            let range = definition
                .destination
                .clone()
                .unwrap_or(definition.start..definition.start);
            let (_, line, column) = positions.position(range.start);
            let (_, end_line, end_column) = positions.position(range.end);
            let (line, column, end_line, end_column) = (line, column + 1, end_line, end_column + 1);
            warnings.push(LintWarning {
                rule_name: Some(self.name().to_string()),
                message: format!(
                    "Link anchor '#{fragment}' does not exist in document headings{}",
                    self.anchor_hint(ctx, fragment, &anchors, &suggester)
                ),
                line,
                column,
                end_line,
                end_column,
                severity: Severity::Error,
                fix: None,
            });
        }

        self.check_front_matter(ctx, &front_matter_links, &anchors, &suggester, &mut warnings);

        Ok(warnings)
    }

    fn fix(&self, ctx: &crate::lint_context::LintContext) -> Result<String, LintError> {
        // MD051 does not provide auto-fix
        // Link fragment corrections require human judgment to avoid incorrect fixes
        Ok(ctx.content.to_string())
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn from_config(config: &crate::config::Config) -> Box<dyn Rule>
    where
        Self: Sized,
    {
        let mut rule_config = crate::rule_config_serde::load_rule_config::<MD051Config>(config);

        // When no explicit anchor style is configured (the user didn't override the default),
        // the style follows the flavor's native anchor generation. The global flavor settles
        // it here for `rumdl config`; a file `per-file-flavor` gives another flavor re-derives
        // it in `anchor_style()`.
        let explicit_style_present = config
            .rules
            .get("MD051")
            .is_some_and(|rc| rc.values.contains_key("anchor-style") || rc.values.contains_key("anchor_style"));
        if !explicit_style_present {
            rule_config.anchor_style = AnchorStyle::for_flavor(config.global.flavor);
        }

        let mut rule = MD051LinkFragments::build(rule_config, explicit_style_present);
        rule.link_resolver = LinkResolver::from_config(config);
        Box::new(rule)
    }

    fn category(&self) -> RuleCategory {
        RuleCategory::Link
    }

    fn skippable_by_category(&self) -> bool {
        // A frontmatter fragment is a link this rule resolves, and the document
        // holding it needs no link syntax anywhere else.
        !self.config.check_frontmatter
    }

    fn cross_file_scope(&self) -> CrossFileScope {
        CrossFileScope::Workspace
    }

    fn contribute_to_index(&self, ctx: &crate::lint_context::LintContext, file_index: &mut FileIndex) {
        let targets = ctx.document_anchors();
        for range in &targets.html {
            let id = &ctx.content[range.clone()];
            file_index.add_html_anchor(id);
        }
        for range in &targets.attributes {
            let id = &ctx.content[range.clone()];
            file_index.add_attribute_anchor(id);
        }
        for range in &targets.settings {
            let id = &ctx.content[range.clone()];
            file_index.add_html_anchor(id);
        }
        for anchor in targets.headings(ctx, self.anchor_style(ctx)) {
            let Some(fragment) = &anchor.primary else { continue };
            let parsed = ctx.heading_on_line(anchor.line).expect("recorded heading");
            let heading = parsed.heading;
            file_index.add_heading(HeadingIndex {
                text: heading.text.clone(),
                auto_anchor: fragment.clone(),
                custom_anchor: heading.custom_id.clone(),
                line: anchor.line,
                text_lines: heading.text_lines,
                is_setext: parsed.is_setext(),
            });
            if let Some(alias) = &anchor.alias {
                file_index.add_anchor_alias(alias, file_index.headings.len() - 1);
            }
        }

        if ctx.flavor == crate::config::MarkdownFlavor::Quarto {
            let ignore_case = ctx
                .inline_config()
                .get_rule_config(self.name())
                .and_then(|cfg| cfg.get("ignore-case").or_else(|| cfg.get("ignore_case")))
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(self.config.ignore_case);
            file_index.quarto = Some(Box::new(QuartoFile::new(ctx, ignore_case)));
        } else {
            file_index.index_quarto_partial(ctx);
        }

        let mut links = crate::workspace_index::ExtractedCrossFileLinks::default();
        // Extract cross-file links (for validation against other files). Only
        // links the document renders as hyperlinks are recorded: a link written
        // inside an image description is alt text, as is anything in code,
        // math or a PyMdown block.
        for link in ctx.body_links() {
            if let Some((path_part, fragment)) = Self::cross_file_parts(&link.url) {
                // Skip empty fragments or template syntax
                if fragment.is_empty() || fragment.contains("{{") || fragment.contains("{%") {
                    continue;
                }

                links.relative.push(CrossFileLinkIndex {
                    target_path: path_part.to_string(),
                    fragment: fragment.to_string(),
                    line: link.line,
                    column: link.start_col + 1,
                    origin: LinkOrigin::Body,
                });
            } else {
                Self::index_local_fragment(file_index, &link.url, || (link.line, link.start_col + 1));
            }
        }

        // Inline links written in HTML comments, recorded whatever this rule
        // is configured to read, like frontmatter values: the index is shared
        // by every configuration of the workspace and `cross_file_check`
        // applies this file's own `html-comments`.
        let mut positions = SourcePositions::new(ctx.content, &ctx.lines);
        for link in ctx.html_comment_link_destinations() {
            let full_url = link.destination.full_url();
            let Some((path_part, fragment)) = Self::cross_file_parts(&full_url) else {
                Self::index_local_fragment(file_index, &full_url, || {
                    let (_, line, column) = positions.position(link.full_range.start);
                    (line, column + 1)
                });
                continue;
            };
            if fragment.is_empty() || fragment.contains("{{") || fragment.contains("{%") {
                continue;
            }
            let (_, line, column) = positions.position(link.full_range.start);
            links.relative.push(CrossFileLinkIndex {
                target_path: path_part.to_string(),
                fragment: fragment.to_string(),
                line,
                column: column + 1,
                origin: LinkOrigin::HtmlComment,
            });
        }

        // Reference definitions, used or not, positioned at their destination.
        for definition in ctx.body_reference_definitions() {
            let at = definition
                .destination
                .as_ref()
                .map_or(definition.start, |range| range.start);
            let Some((path_part, fragment)) = Self::cross_file_parts(definition.url) else {
                Self::index_local_fragment(file_index, definition.url, || {
                    let (_, line, column) = positions.position(at);
                    (line, column + 1)
                });
                continue;
            };
            if fragment.is_empty() || fragment.contains("{{") || fragment.contains("{%") {
                continue;
            }
            let (_, line, column) = positions.position(at);
            let column = column + 1;
            links.relative.push(CrossFileLinkIndex {
                target_path: path_part.to_string(),
                fragment: fragment.to_string(),
                line,
                column,
                origin: LinkOrigin::Body,
            });
        }

        // Extract cross-file links from frontmatter values that carry a
        // fragment. Deliberately not filtered by `check_frontmatter` or
        // `ignore_front_matter_fields`: the index is shared by a whole
        // workspace whose files can resolve different configurations, so each
        // link is recorded with where it was written and `cross_file_check`
        // decides what to report.
        for link in frontmatter_values::link_destinations(ctx) {
            let line = ctx.lines[link.line - 1].content(ctx.content);
            let value = &line[link.range.clone()];

            let Some((path_part, fragment)) = Self::cross_file_parts(value) else {
                Self::index_local_fragment(file_index, value, || {
                    (link.line, byte_to_char_count(line, link.range.start))
                });
                continue;
            };

            // Skip empty fragments or template syntax
            if fragment.is_empty() || fragment.contains("{{") || fragment.contains("{%") {
                continue;
            }

            links.relative.push(CrossFileLinkIndex {
                target_path: path_part.to_string(),
                fragment: fragment.to_string(),
                line: link.line,
                column: byte_to_char_count(line, link.range.start),
                origin: LinkOrigin::FrontMatter { field: link.field },
            });
        }
        file_index.add_links(links);
    }

    fn cross_file_check(
        &self,
        file_path: &Path,
        file_index: &FileIndex,
        workspace_index: &crate::workspace_index::WorkspaceIndex,
    ) -> LintResult {
        let mut warnings = Vec::new();

        let ignored_pattern = self.ignored_pattern_regex.as_ref();
        let ignore_case = self.config.ignore_case;
        // Settled on the first link that needs resolving: settling it reads
        // the document's path from disk, and most documents have no link
        // with a fragment to check.
        let mut document_links = None;
        let policy = workspace_index.link_target_policy();
        // One suggester per target file: it is built from that file's anchors
        // on the first broken link into it and shared by the rest.
        let mut suggesters: HashMap<*const FileIndex, AnchorSuggester> = HashMap::new();

        // Check each cross-file link in this file
        for cross_link in &file_index.cross_file_links {
            // Skip cross-file links without fragments - nothing to validate
            if cross_link.fragment.is_empty() {
                continue;
            }

            // The index records every link; this file's own configuration
            // decides which of them it reports.
            if !self.reports_link_from(&cross_link.origin) {
                continue;
            }

            // Honor `ignored-pattern`: skip fragments matching the configured regex.
            if ignored_pattern.is_some_and(|re| re.is_match(&cross_link.fragment)) {
                continue;
            }

            // The message keeps the destination as written; the lookup uses the
            // file MD057 resolves the link to.
            let (_, document_links) = document_links
                .get_or_insert_with(|| (begin_resolution_scope(), self.link_resolver.for_document(file_path)));
            let target_file_index = match document_links.resolve(&cross_link.target_path, policy) {
                // The resolver spells the target canonically. An index keyed
                // by the source's own spelling of its directory holds it under
                // that spelling instead, so a path written from the source is
                // accepted when it is the same file.
                LinkResolution::Target(target, _) => workspace_index.get_resolved_file(&target).or_else(|| {
                    let identity = target.canonicalize().ok()?;
                    crate::workspace_index::link_target_candidates(file_path, &cross_link.target_path)
                        .iter()
                        .filter(|candidate| candidate.canonicalize().is_ok_and(|path| path == identity))
                        .find_map(|candidate| workspace_index.get_resolved_file(candidate))
                }),
                // Nothing on disk answers the link, which MD057 reports. An
                // editor still indexes a document it has open before it is
                // saved, under the path the link spells, and only a path with
                // no file behind it can be one: a file that exists under the
                // path, such as one spelled in another case, is not the
                // document the link names.
                LinkResolution::Missing => {
                    crate::workspace_index::link_target_candidates(file_path, &cross_link.target_path)
                        .iter()
                        .filter_map(|candidate| Some((candidate, workspace_index.get_file(candidate)?)))
                        .find(|(candidate, _)| matches!(candidate.try_exists(), Ok(false)))
                        .map(|(_, index)| index)
                }
                // The configured handling does not say where the link leads;
                // the path as written is looked up among the indexed files.
                // When the supplied set resolves it to a declared target, the
                // link names that file or directory, whose headings are known
                // only when the same file was indexed under another name.
                LinkResolution::Unchecked => {
                    let candidates = crate::workspace_index::link_target_candidates(file_path, &cross_link.target_path);
                    match candidates
                        .first()
                        .and_then(|base| policy.and_then(|policy| policy.declared_target_for(base)))
                    {
                        Some(declared) => workspace_index.get_resolved_file(&declared),
                        None => candidates.iter().find_map(|target| workspace_index.get_file(target)),
                    }
                }
            };

            if let Some(target_file_index) = target_file_index {
                // Check if the fragment matches any heading in the target file (O(1) lookup)
                if !target_file_index.has_anchor_with_case(&cross_link.fragment, ignore_case) {
                    warnings.push(LintWarning {
                        rule_name: Some(self.name().to_string()),
                        line: cross_link.line,
                        column: cross_link.column,
                        end_line: cross_link.line,
                        end_column: cross_link.column
                            + cross_link.target_path.chars().count()
                            + 1
                            + cross_link.fragment.chars().count(),
                        message: format!(
                            "Link fragment '{}' not found in '{}'{}",
                            cross_link.fragment,
                            cross_link.target_path,
                            suggesters
                                .entry(std::ptr::from_ref(target_file_index))
                                .or_insert_with(|| AnchorSuggester::new(target_file_index.anchor_names(ignore_case)))
                                .hint(&cross_link.fragment)
                        ),
                        severity: Severity::Error,
                        fix: None,
                    });
                }
            }
            // A destination that resolves to no indexed file is left alone, on
            // purpose. This rule answers whether a fragment exists in a file,
            // which it cannot do for a file the run never read; whether the file
            // itself exists is MD057's question, and answering it here would
            // report every link into a directory outside the run twice.
        }

        Ok(warnings)
    }

    crate::impl_rule_config_sections!(MD051Config);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lint_context::LintContext;
    use std::path::PathBuf;

    #[test]
    fn html_comments_is_off_by_default_and_reads_both_spellings() {
        assert!(!MD051Config::default().html_comments);
        let kebab: MD051Config = toml::from_str("html-comments = true").unwrap();
        let snake: MD051Config = toml::from_str("html_comments = true").unwrap();
        assert!(kebab.html_comments && snake.html_comments);
        let unrelated: MD051Config = toml::from_str("anchor-style = \"github\"").unwrap();
        assert!(!unrelated.html_comments);
    }

    #[test]
    fn local_fragments_after_skipped_links_keep_duplicate_and_html_targets() {
        let content = "---\nanchor: '#missing-frontmatter'\n---\n\n\
            # Title\n\n# Title\n\n<a id=\"Custom\"></a>\n\n\
            [external](https://example.com/#missing)\n\
            [cross-file](other.md#missing)\n\
            [duplicate](#title-1)\n\
            [html](#Custom)\n\
            [missing](#missing-body)\n";
        for ignore_case in [false, true] {
            let rule = MD051LinkFragments::from_config_struct(MD051Config {
                check_frontmatter: true,
                ignore_case,
                ..MD051Config::default()
            });
            let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
            let warnings = rule.check(&ctx).unwrap();
            assert_eq!(warnings.len(), 2, "{warnings:?}");
            assert!(warnings[0].message.contains("#missing-body"));
            assert!(warnings[1].message.contains("#missing-frontmatter"));
        }
    }

    #[test]
    fn mdx_escaped_custom_header_id_is_recognized() {
        let content = "## Config \\{#config\\}\n\n[link](#config)\n\n## Pipe ||pipe||\n\n[link](#pipe)\n";
        let rule = MD051LinkFragments::new();
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::MDX, None);
        let warnings = rule.check(&ctx).unwrap();
        assert_eq!(warnings.len(), 0, "{warnings:?}");
    }

    #[test]
    fn escaped_and_pipe_custom_ids_stay_literal_in_standard_flavor() {
        let content = "## Config \\{#config\\}\n\n[link](#config)\n\n## Pipe ||pipe||\n\n[link](#pipe)\n";
        let rule = MD051LinkFragments::new();
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let warnings = rule.check(&ctx).unwrap();
        assert_eq!(warnings.len(), 2, "{warnings:?}");
        assert!(warnings[0].message.contains("#config"));
        assert!(warnings[1].message.contains("#pipe"));
    }

    /// A directory holding `files`, spelled canonically as a lint run keys
    /// the workspace index. A fragment is checked only in a file the link
    /// resolves to, so a target has to exist on disk, not only in the index.
    fn files_on_disk(files: &[&str]) -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        for file in files {
            let path = root.join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, "").unwrap();
        }
        (dir, root)
    }

    /// An em dash collapses to one hyphen under Python-Markdown and to nothing
    /// (leaving both surrounding spaces as hyphens) under GitHub, so exactly one
    /// of these two links is invalid and which one names the style in force.
    const ANCHOR_STYLE_PROBE: &str = "### Getting Started — Advanced\n\n\
        [python-markdown slug](#getting-started-advanced)\n\
        [github slug](#getting-started--advanced)\n";

    fn flagged_fragment(rule: &dyn Rule, flavor: crate::config::MarkdownFlavor) -> String {
        let ctx = LintContext::new(ANCHOR_STYLE_PROBE, flavor, None);
        let warnings = rule.check(&ctx).unwrap();
        assert_eq!(
            warnings.len(),
            1,
            "exactly one of the two links must be invalid under any style: {warnings:?}"
        );
        warnings[0].message.clone()
    }

    /// An unpinned anchor style follows the flavor of the file being checked,
    /// not the global flavor the rule was constructed with. `per-file-flavor`
    /// makes those differ, and the style is decided per file.
    #[test]
    fn test_unpinned_anchor_style_follows_the_file_flavor() {
        let rule_from_global = |flavor| {
            let mut config = crate::config::Config::default();
            config.global.flavor = flavor;
            MD051LinkFragments::from_config(&config)
        };

        // Global standard: construction settles on GitHub anchors.
        let standard_global = rule_from_global(crate::config::MarkdownFlavor::Standard);
        // A file the global flavor applies to keeps them, so the Python-Markdown
        // slug is the one that does not exist.
        assert!(
            flagged_fragment(standard_global.as_ref(), crate::config::MarkdownFlavor::Standard)
                .contains("#getting-started-advanced'"),
            "a standard file must be checked against GitHub anchors"
        );
        // A file `per-file-flavor` parses as MkDocs is checked against
        // Python-Markdown anchors, so the GitHub slug is the missing one.
        assert!(
            flagged_fragment(standard_global.as_ref(), crate::config::MarkdownFlavor::MkDocs)
                .contains("#getting-started--advanced'"),
            "a mkdocs file must be checked against Python-Markdown anchors even under a standard global flavor"
        );

        // The same in reverse: a standard file under a MkDocs global flavor.
        let mkdocs_global = rule_from_global(crate::config::MarkdownFlavor::MkDocs);
        assert!(
            flagged_fragment(mkdocs_global.as_ref(), crate::config::MarkdownFlavor::MkDocs)
                .contains("#getting-started--advanced'"),
            "a mkdocs file must be checked against Python-Markdown anchors"
        );
        assert!(
            flagged_fragment(mkdocs_global.as_ref(), crate::config::MarkdownFlavor::Standard)
                .contains("#getting-started-advanced'"),
            "a standard file must be checked against GitHub anchors even under a mkdocs global flavor"
        );
    }

    /// Control for the above: a style the user pinned is theirs, and applies to
    /// every file whatever flavor it is parsed with.
    #[test]
    fn test_pinned_anchor_style_ignores_the_file_flavor() {
        let mut config = crate::config::Config::default();
        config.global.flavor = crate::config::MarkdownFlavor::Standard;
        let mut rule_config = crate::config::RuleConfig::default();
        rule_config
            .values
            .insert("anchor-style".to_string(), toml::Value::String("github".to_string()));
        config.rules.insert("MD051".to_string(), rule_config);
        let rule = MD051LinkFragments::from_config(&config);

        for flavor in [
            crate::config::MarkdownFlavor::Standard,
            crate::config::MarkdownFlavor::MkDocs,
            crate::config::MarkdownFlavor::Kramdown,
        ] {
            assert!(
                flagged_fragment(rule.as_ref(), flavor).contains("#getting-started-advanced'"),
                "pinned github anchors must survive a {flavor:?} file"
            );
        }
    }

    /// Directly constructed rules are pinned: nothing derived their style from a
    /// flavor, so there is nothing to re-derive.
    #[test]
    fn test_directly_constructed_rule_keeps_its_anchor_style() {
        let rule = MD051LinkFragments::from_config_struct(MD051Config {
            anchor_style: AnchorStyle::PythonMarkdown,
            ..Default::default()
        });
        assert!(
            flagged_fragment(&rule, crate::config::MarkdownFlavor::Standard).contains("#getting-started--advanced'"),
            "an explicitly constructed Python-Markdown rule must not follow the file flavor"
        );
    }

    #[test]
    fn test_quarto_cross_references() {
        let rule = MD051LinkFragments::new();

        // Test that Quarto cross-references are skipped
        let content = r#"# Test Document

## Figures

See [@fig-plot] for the visualization.

More details in [@tbl-results] and [@sec-methods].

The equation [@eq-regression] shows the relationship.

Reference to [@lst-code] for implementation."#;
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Quarto, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "Quarto cross-references (@fig-, @tbl-, @sec-, @eq-) should not trigger MD051 warnings. Got {} warnings",
            result.len()
        );

        // Test that normal anchors still work
        let content_with_anchor = r#"# Test

See [link](#test) for details."#;
        let ctx_anchor = LintContext::new(content_with_anchor, crate::config::MarkdownFlavor::Quarto, None);
        let result_anchor = rule.check(&ctx_anchor).unwrap();
        assert!(result_anchor.is_empty(), "Valid anchor should not trigger warning");

        // Test that invalid anchors are still flagged
        let content_invalid = r#"# Test

See [link](#nonexistent) for details."#;
        let ctx_invalid = LintContext::new(content_invalid, crate::config::MarkdownFlavor::Quarto, None);
        let result_invalid = rule.check(&ctx_invalid).unwrap();
        assert_eq!(result_invalid.len(), 1, "Invalid anchor should still trigger warning");
    }

    #[test]
    fn test_jsx_in_heading_anchor() {
        // Issue #510: JSX/HTML tags in headings should be stripped for anchor generation
        let rule = MD051LinkFragments::new();

        // Self-closing JSX tag
        let content = "# Test\n\n### `retentionPolicy`<Component />\n\n[link](#retentionpolicy)\n";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "JSX self-closing tag should be stripped from anchor: got {result:?}"
        );

        // JSX with attributes
        let content2 =
            "### retentionPolicy<HeaderTag type=\"danger\" text=\"required\" />\n\n[link](#retentionpolicy)\n";
        let ctx2 = LintContext::new(content2, crate::config::MarkdownFlavor::Standard, None);
        let result2 = rule.check(&ctx2).unwrap();
        assert!(
            result2.is_empty(),
            "JSX tag with attributes should be stripped from anchor: got {result2:?}"
        );

        // HTML tags with inner text preserved
        let content3 = "### Test <span>extra</span>\n\n[link](#test-extra)\n";
        let ctx3 = LintContext::new(content3, crate::config::MarkdownFlavor::Standard, None);
        let result3 = rule.check(&ctx3).unwrap();
        assert!(
            result3.is_empty(),
            "HTML tag content should be preserved in anchor: got {result3:?}"
        );
    }

    // Cross-file validation tests
    #[test]
    fn test_cross_file_scope() {
        let rule = MD051LinkFragments::new();
        assert_eq!(rule.cross_file_scope(), CrossFileScope::Workspace);
    }

    #[test]
    fn test_contribute_to_index_extracts_headings() {
        let rule = MD051LinkFragments::new();
        let content = "# First Heading\n\n# Second { #custom }\n\n## Third";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);

        let mut file_index = FileIndex::new();
        rule.contribute_to_index(&ctx, &mut file_index);

        assert_eq!(file_index.headings.len(), 3);
        assert_eq!(file_index.headings[0].text, "First Heading");
        assert_eq!(file_index.headings[0].auto_anchor, "first-heading");
        assert!(file_index.headings[0].custom_anchor.is_none());

        assert_eq!(file_index.headings[1].text, "Second");
        assert_eq!(file_index.headings[1].custom_anchor, Some("custom".to_string()));

        assert_eq!(file_index.headings[2].text, "Third");
    }

    #[test]
    fn test_contribute_to_index_extracts_cross_file_links() {
        let rule = MD051LinkFragments::new();
        let content = "See [docs](other.md#installation) and [more](../guide.md#getting-started)";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);

        let mut file_index = FileIndex::new();
        rule.contribute_to_index(&ctx, &mut file_index);

        assert_eq!(file_index.cross_file_links.len(), 2);
        assert_eq!(file_index.cross_file_links[0].target_path, "other.md");
        assert_eq!(file_index.cross_file_links[0].fragment, "installation");
        assert_eq!(file_index.cross_file_links[1].target_path, "../guide.md");
        assert_eq!(file_index.cross_file_links[1].fragment, "getting-started");
    }

    /// The LSP locates a heading's text from `is_setext`, since a Setext heading
    /// has no `#` markers to skip past. Reporting every heading as ATX puts rename
    /// and prepare-rename on the wrong span.
    #[test]
    fn test_contribute_to_index_records_setext_headings() {
        let rule = MD051LinkFragments::new();
        let content = "Setext One\n==========\n\nSetext Two\n----------\n\n### Atx Three\n";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);

        let mut file_index = FileIndex::new();
        rule.contribute_to_index(&ctx, &mut file_index);

        let styles: Vec<(&str, bool)> = file_index
            .headings
            .iter()
            .map(|h| (h.text.as_str(), h.is_setext))
            .collect();
        assert_eq!(
            styles,
            vec![("Setext One", true), ("Setext Two", true), ("Atx Three", false)]
        );
    }

    /// The workspace index holds one entry per file while `check-frontmatter`
    /// resolves per file, so a frontmatter link is indexed however the indexing
    /// file was configured and the reading file's own settings decide whether
    /// to report it. Indexing it conditionally instead makes the answer depend
    /// on which configuration happened to build the index: with the rule
    /// disabled it hides a real broken link, and with it enabled it reports one
    /// in a file configured not to check frontmatter.
    #[test]
    fn test_a_frontmatter_link_is_indexed_regardless_of_the_indexing_config() {
        let content = "---\nlink: 'other.md#nope'\n---\n\n# Real\n";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);

        for check_frontmatter in [true, false] {
            let rule = MD051LinkFragments::from_config_struct(MD051Config {
                check_frontmatter,
                ..Default::default()
            });
            let mut file_index = FileIndex::new();
            rule.contribute_to_index(&ctx, &mut file_index);

            assert_eq!(
                file_index.cross_file_links.len(),
                1,
                "check_frontmatter = {check_frontmatter} changed what was indexed"
            );
            assert_eq!(
                file_index.cross_file_links[0].origin,
                LinkOrigin::FrontMatter {
                    field: Some("link".to_string())
                },
            );
        }
    }

    /// The other half of the same seam: a frontmatter link the index always
    /// carries is reported only by a file configured to check frontmatter, and
    /// `ignore-frontmatter-fields` excludes it by the field recorded with it.
    #[test]
    fn test_cross_file_check_applies_this_files_frontmatter_config() {
        use crate::workspace_index::WorkspaceIndex;

        let mut workspace_index = WorkspaceIndex::new();
        let mut target = FileIndex::new();
        target.add_heading(HeadingIndex {
            text: "Real".to_string(),
            auto_anchor: "real".to_string(),
            custom_anchor: None,
            line: 1,
            text_lines: 1,
            is_setext: false,
        });
        let (_dir, root) = files_on_disk(&["docs/readme.md", "docs/other.md"]);
        workspace_index.insert_file(root.join("docs/other.md"), target);

        let mut file_index = FileIndex::new();
        file_index.add_cross_file_link(CrossFileLinkIndex {
            target_path: "other.md".to_string(),
            fragment: "nope".to_string(),
            line: 2,
            column: 7,
            origin: LinkOrigin::FrontMatter {
                field: Some("link".to_string()),
            },
        });
        // The positive control: a body link to the same missing anchor is
        // reported under every configuration below, so a zero above is the
        // frontmatter filter and not an index or path-resolution failure.
        file_index.add_cross_file_link(CrossFileLinkIndex {
            target_path: "other.md".to_string(),
            fragment: "nope".to_string(),
            line: 6,
            column: 5,
            origin: LinkOrigin::Body,
        });

        let count = |config: MD051Config| {
            MD051LinkFragments::from_config_struct(config)
                .cross_file_check(&root.join("docs/readme.md"), &file_index, &workspace_index)
                .unwrap()
                .len()
        };

        assert_eq!(
            count(MD051Config {
                check_frontmatter: true,
                ..Default::default()
            }),
            2,
            "checking frontmatter should report both the frontmatter and body links"
        );
        assert_eq!(
            count(MD051Config {
                check_frontmatter: false,
                ..Default::default()
            }),
            1,
            "not checking frontmatter should leave only the body link"
        );
        assert_eq!(
            count(MD051Config {
                check_frontmatter: true,
                ignore_frontmatter_fields: vec!["LINK".to_string()],
                ..Default::default()
            }),
            1,
            "an ignored field should be matched case-insensitively"
        );
    }

    #[test]
    fn test_cross_file_check_valid_fragment() {
        use crate::workspace_index::WorkspaceIndex;

        let rule = MD051LinkFragments::new();

        // Build workspace index with target file
        let mut workspace_index = WorkspaceIndex::new();
        let mut target_file_index = FileIndex::new();
        target_file_index.add_heading(HeadingIndex {
            text: "Installation Guide".to_string(),
            auto_anchor: "installation-guide".to_string(),
            custom_anchor: None,
            line: 1,
            text_lines: 1,
            is_setext: false,
        });
        let (_dir, root) = files_on_disk(&["docs/readme.md", "docs/install.md"]);
        workspace_index.insert_file(root.join("docs/install.md"), target_file_index);

        // Create a FileIndex for the file being checked
        let mut current_file_index = FileIndex::new();
        current_file_index.add_cross_file_link(CrossFileLinkIndex {
            target_path: "install.md".to_string(),
            fragment: "installation-guide".to_string(),
            line: 3,
            column: 5,
            origin: LinkOrigin::Body,
        });

        let warnings = rule
            .cross_file_check(&root.join("docs/readme.md"), &current_file_index, &workspace_index)
            .unwrap();

        // Should find no warnings since fragment exists
        assert!(warnings.is_empty());
    }

    #[test]
    fn test_cross_file_check_invalid_fragment() {
        use crate::workspace_index::WorkspaceIndex;

        let rule = MD051LinkFragments::new();

        // Build workspace index with target file
        let mut workspace_index = WorkspaceIndex::new();
        let mut target_file_index = FileIndex::new();
        target_file_index.add_heading(HeadingIndex {
            text: "Installation Guide".to_string(),
            auto_anchor: "installation-guide".to_string(),
            custom_anchor: None,
            line: 1,
            text_lines: 1,
            is_setext: false,
        });
        let (_dir, root) = files_on_disk(&["docs/readme.md", "docs/install.md"]);
        workspace_index.insert_file(root.join("docs/install.md"), target_file_index);

        // Create a FileIndex with a cross-file link pointing to non-existent fragment
        let mut current_file_index = FileIndex::new();
        current_file_index.add_cross_file_link(CrossFileLinkIndex {
            target_path: "install.md".to_string(),
            fragment: "nonexistent".to_string(),
            line: 3,
            column: 5,
            origin: LinkOrigin::Body,
        });

        let warnings = rule
            .cross_file_check(&root.join("docs/readme.md"), &current_file_index, &workspace_index)
            .unwrap();

        // Should find one warning since fragment doesn't exist
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].message.contains("nonexistent"));
        assert!(warnings[0].message.contains("install.md"));
    }

    #[test]
    fn test_cross_file_check_names_a_close_anchor_of_the_target() {
        use crate::workspace_index::WorkspaceIndex;

        let rule = MD051LinkFragments::new();
        let mut workspace_index = WorkspaceIndex::new();
        let mut target_file_index = FileIndex::new();
        target_file_index.add_heading(HeadingIndex {
            text: "Purpose".to_string(),
            auto_anchor: "purpose-".to_string(),
            custom_anchor: None,
            line: 1,
            text_lines: 1,
            is_setext: false,
        });
        let (_dir, root) = files_on_disk(&["docs/readme.md", "docs/install.md"]);
        workspace_index.insert_file(root.join("docs/install.md"), target_file_index);

        let mut current_file_index = FileIndex::new();
        for (fragment, line) in [("purpose", 3), ("unrelated-thing", 4)] {
            current_file_index.add_cross_file_link(CrossFileLinkIndex {
                target_path: "install.md".to_string(),
                fragment: fragment.to_string(),
                line,
                column: 5,
                origin: LinkOrigin::Body,
            });
        }

        let messages: Vec<String> = rule
            .cross_file_check(&root.join("docs/readme.md"), &current_file_index, &workspace_index)
            .unwrap()
            .into_iter()
            .map(|w| w.message)
            .collect();
        assert_eq!(
            messages,
            [
                "Link fragment 'purpose' not found in 'install.md' (did you mean '#purpose-'?)",
                "Link fragment 'unrelated-thing' not found in 'install.md'",
            ]
        );
    }

    #[test]
    fn test_cross_file_check_custom_anchor_match() {
        use crate::workspace_index::WorkspaceIndex;

        let rule = MD051LinkFragments::new();

        // Build workspace index with target file that has custom anchor
        let mut workspace_index = WorkspaceIndex::new();
        let mut target_file_index = FileIndex::new();
        target_file_index.add_heading(HeadingIndex {
            text: "Installation Guide".to_string(),
            auto_anchor: "installation-guide".to_string(),
            custom_anchor: Some("install".to_string()),
            line: 1,
            text_lines: 1,
            is_setext: false,
        });
        let (_dir, root) = files_on_disk(&["docs/readme.md", "docs/install.md"]);
        workspace_index.insert_file(root.join("docs/install.md"), target_file_index);

        // Link uses custom anchor
        let mut current_file_index = FileIndex::new();
        current_file_index.add_cross_file_link(CrossFileLinkIndex {
            target_path: "install.md".to_string(),
            fragment: "install".to_string(),
            line: 3,
            column: 5,
            origin: LinkOrigin::Body,
        });

        let warnings = rule
            .cross_file_check(&root.join("docs/readme.md"), &current_file_index, &workspace_index)
            .unwrap();

        // Should find no warnings since custom anchor matches
        assert!(warnings.is_empty());
    }

    #[test]
    fn test_cross_file_check_target_not_in_workspace() {
        use crate::workspace_index::WorkspaceIndex;

        let rule = MD051LinkFragments::new();

        // The target exists, but the workspace index does not hold it
        let (_dir, root) = files_on_disk(&["docs/readme.md", "docs/external.md"]);
        let workspace_index = WorkspaceIndex::new();

        // Link to file not in workspace
        let mut current_file_index = FileIndex::new();
        current_file_index.add_cross_file_link(CrossFileLinkIndex {
            target_path: "external.md".to_string(),
            fragment: "heading".to_string(),
            line: 3,
            column: 5,
            origin: LinkOrigin::Body,
        });

        let warnings = rule
            .cross_file_check(&root.join("docs/readme.md"), &current_file_index, &workspace_index)
            .unwrap();

        // Should not warn about files not in workspace
        assert!(warnings.is_empty());
    }

    fn heading_index(anchor: &str) -> FileIndex {
        let mut index = FileIndex::new();
        index.add_heading(HeadingIndex {
            text: anchor.to_string(),
            auto_anchor: anchor.to_string(),
            custom_anchor: None,
            line: 1,
            text_lines: 1,
            is_setext: false,
        });
        index
    }

    fn body_link(target_path: &str, fragment: &str) -> FileIndex {
        let mut index = FileIndex::new();
        index.add_cross_file_link(CrossFileLinkIndex {
            target_path: target_path.to_string(),
            fragment: fragment.to_string(),
            line: 1,
            column: 1,
            origin: LinkOrigin::Body,
        });
        index
    }

    /// An index keyed by the caller's spelling of a directory, here through a
    /// symlink, still answers for the file the link resolves to.
    #[cfg(unix)]
    #[test]
    fn a_target_indexed_under_a_symlinked_spelling_is_checked() {
        use crate::workspace_index::WorkspaceIndex;

        let (_dir, root) = files_on_disk(&["real/readme.md", "real/install.md"]);
        let alias = root.join("alias");
        std::os::unix::fs::symlink(root.join("real"), &alias).unwrap();

        let mut workspace_index = WorkspaceIndex::new();
        workspace_index.insert_file(alias.join("install.md"), heading_index("setup"));

        let rule = MD051LinkFragments::new();
        let check = |fragment: &str| {
            rule.cross_file_check(
                &alias.join("readme.md"),
                &body_link("install.md", fragment),
                &workspace_index,
            )
            .unwrap()
        };
        assert!(check("setup").is_empty());
        assert_eq!(check("absent").len(), 1);
    }

    /// A symlinked document resolves its links where its content lives, so a
    /// file of the same name beside the symlink does not answer for them.
    #[cfg(unix)]
    #[test]
    fn a_symlinked_source_is_not_answered_by_a_namesake_beside_the_link() {
        use crate::workspace_index::WorkspaceIndex;

        let (_dir, root) = files_on_disk(&["real/readme.md", "real/install.md", "links/install.md"]);
        std::os::unix::fs::symlink(root.join("real/readme.md"), root.join("links/readme.md")).unwrap();

        let mut workspace_index = WorkspaceIndex::new();
        workspace_index.insert_file(root.join("real/install.md"), heading_index("setup"));
        workspace_index.insert_file(root.join("links/install.md"), heading_index("other"));

        let warnings = MD051LinkFragments::new()
            .cross_file_check(
                &root.join("links/readme.md"),
                &body_link("install.md", "other"),
                &workspace_index,
            )
            .unwrap();
        assert_eq!(
            warnings.len(),
            1,
            "#other is only in the namesake beside the link, got {warnings:?}"
        );
    }

    /// An editor indexes a document it has open before it is ever saved, so
    /// the link's target is in the index with nothing on disk to resolve to.
    /// Its headings are the only ones the link can mean.
    #[test]
    fn a_target_open_only_in_the_editor_is_checked() {
        use crate::workspace_index::WorkspaceIndex;

        let (_dir, root) = files_on_disk(&["readme.md"]);
        let mut workspace_index = WorkspaceIndex::new();
        workspace_index.insert_file(root.join("unsaved.md"), heading_index("setup"));

        let rule = MD051LinkFragments::new();
        let source = root.join("readme.md");
        let broken = rule
            .cross_file_check(&source, &body_link("unsaved.md", "missing"), &workspace_index)
            .unwrap();
        assert_eq!(broken.len(), 1, "#missing is not in the open document, got {broken:?}");
        let valid = rule
            .cross_file_check(&source, &body_link("unsaved.md", "setup"), &workspace_index)
            .unwrap();
        assert!(valid.is_empty(), "#setup is in the open document, got {valid:?}");
    }

    #[test]
    fn an_index_entry_behind_a_file_in_another_case_is_not_checked() {
        use crate::workspace_index::WorkspaceIndex;

        let (_dir, root) = files_on_disk(&["readme.md", "Guide.md"]);
        let mut workspace_index = WorkspaceIndex::new();
        workspace_index.insert_file(root.join("guide.md"), heading_index("setup"));

        let rule = MD051LinkFragments::new();
        let warnings = rule
            .cross_file_check(
                &root.join("readme.md"),
                &body_link("guide.md", "missing"),
                &workspace_index,
            )
            .unwrap();
        // On a case-insensitive filesystem `guide.md` opens Guide.md, a file on disk the link does not
        // name exactly, so the entry is not an unsaved document. On a case-sensitive one nothing is
        // behind the spelling and the entry is an open document like any other.
        if root.join("guide.md").exists() {
            assert!(warnings.is_empty(), "Guide.md answers the spelling, got {warnings:?}");
        } else {
            assert_eq!(
                warnings.len(),
                1,
                "#missing is not in the open document, got {warnings:?}"
            );
        }
    }

    #[test]
    fn test_wikilinks_skipped_in_check() {
        // Wikilinks should not trigger MD051 warnings for missing fragments
        let rule = MD051LinkFragments::new();

        let content = r#"# Test Document

## Valid Heading

[[Microsoft#Windows OS]]
[[SomePage#section]]
[[page|Display Text]]
[[path/to/page#section]]
"#;
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        assert!(
            result.is_empty(),
            "Wikilinks should not trigger MD051 warnings. Got: {result:?}"
        );
    }

    #[test]
    fn test_wikilinks_not_added_to_cross_file_index() {
        // Wikilinks should not be added to the cross-file link index
        let rule = MD051LinkFragments::new();

        let content = r#"# Test Document

[[Microsoft#Windows OS]]
[[SomePage#section]]
[Regular Link](other.md#section)
"#;
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);

        let mut file_index = FileIndex::new();
        rule.contribute_to_index(&ctx, &mut file_index);

        // Should only have one cross-file link (the regular markdown link)
        // Wikilinks should not be added
        let cross_file_links = &file_index.cross_file_links;
        assert_eq!(
            cross_file_links.len(),
            1,
            "Only regular markdown links should be indexed, not wikilinks. Got: {cross_file_links:?}"
        );
        assert_eq!(file_index.cross_file_links[0].target_path, "other.md");
        assert_eq!(file_index.cross_file_links[0].fragment, "section");
    }

    #[test]
    fn test_pandoc_flavor_skips_citations() {
        // Pandoc citations ([@key]) are bibliography references, not link fragments.
        // MD051 should skip them under Pandoc flavor, mirroring the Quarto skip behavior
        // tested in test_quarto_cross_references.
        let rule = MD051LinkFragments::new();
        let content = "# Test Document\n\nSee [@smith2020] for details.\n";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Pandoc, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "MD051 should skip Pandoc citations under Pandoc flavor: {result:?}"
        );
    }

    #[test]
    fn md051_pandoc_resolves_pandoc_slug_diverging_from_github() {
        // The Pandoc heading slug for `# 5. Five Things` is `5.-five-things` (the
        // dot is preserved per Pandoc's rule of keeping `.`/`_`/`-`), whereas the
        // GitHub anchor for the same heading is `5-five-things` (the dot is
        // stripped). A link to `#5.-five-things` would be flagged under the
        // GitHub default but must be accepted under Pandoc-compatible flavors via
        // the `has_pandoc_slug` short-circuit.
        use crate::config::MarkdownFlavor;
        let rule = MD051LinkFragments::new();
        let content = "# 5. Five Things\n\nSee [details](#5.-five-things).\n";

        // Sanity check: under Standard flavor (GitHub anchor style), the
        // divergent fragment is reported as an unknown anchor.
        let ctx_std = LintContext::new(content, MarkdownFlavor::Standard, None);
        let std_result = rule.check(&ctx_std).unwrap();
        assert_eq!(
            std_result.len(),
            1,
            "Standard flavor should flag the Pandoc-style fragment: {std_result:?}"
        );

        // Under Pandoc flavor, the Pandoc slug guard should resolve it.
        let ctx_pandoc = LintContext::new(content, MarkdownFlavor::Pandoc, None);
        let pandoc_result = rule.check(&ctx_pandoc).unwrap();
        assert!(
            pandoc_result.is_empty(),
            "Pandoc flavor should resolve `#5.-five-things` against the heading slug: {pandoc_result:?}"
        );
    }

    /// A link whose text contains an email address must still be checked under
    /// Pandoc — the `@` embedded in a word is not a citation marker, so the
    /// citation guard must not silence MD051 on a missing fragment.
    #[test]
    fn md051_pandoc_flags_missing_fragment_with_email_in_link_text() {
        use crate::config::MarkdownFlavor;
        let rule = MD051LinkFragments::new();
        let content = "# Title\n\n[contact user@example.com](#missing)\n";

        let ctx_std = LintContext::new(content, MarkdownFlavor::Standard, None);
        let std_result = rule.check(&ctx_std).unwrap();
        assert_eq!(
            std_result.len(),
            1,
            "Standard flavor must flag the missing fragment: {std_result:?}"
        );

        let ctx_pandoc = LintContext::new(content, MarkdownFlavor::Pandoc, None);
        let pandoc_result = rule.check(&ctx_pandoc).unwrap();
        assert_eq!(
            pandoc_result.len(),
            1,
            "Pandoc flavor must also flag the missing fragment — link text with embedded email is not a citation: {pandoc_result:?}"
        );
    }

    /// `[see @smith2020](#missing)` is a Markdown link, not a citation —
    /// Pandoc prefers the link interpretation when `[...]` is immediately
    /// followed by `(...)`. MD051 must still flag the missing fragment.
    #[test]
    fn md051_pandoc_flags_missing_fragment_with_citation_in_link_text() {
        use crate::config::MarkdownFlavor;
        let rule = MD051LinkFragments::new();
        let content = "# Title\n\n[see @smith2020](#missing)\n";

        let ctx_std = LintContext::new(content, MarkdownFlavor::Standard, None);
        let std_result = rule.check(&ctx_std).unwrap();
        assert_eq!(
            std_result.len(),
            1,
            "Standard flavor must flag the missing fragment: {std_result:?}"
        );

        let ctx_pandoc = LintContext::new(content, MarkdownFlavor::Pandoc, None);
        let pandoc_result = rule.check(&ctx_pandoc).unwrap();
        assert_eq!(
            pandoc_result.len(),
            1,
            "Pandoc flavor must flag the missing fragment — `[label](url)` is a link, not a citation: {pandoc_result:?}"
        );
    }

    /// Pandoc's auto_identifiers extension disambiguates duplicate headings by
    /// appending `-1`, `-2`, etc. A link to `#a.-1` must resolve against the
    /// second `# A.` heading.
    #[test]
    fn md051_pandoc_resolves_duplicate_heading_suffix_slug() {
        use crate::config::MarkdownFlavor;
        let rule = MD051LinkFragments::new();
        let content = "# A.\n\nfirst\n\n# A.\n\nsecond\n\n[first](#a.) and [second](#a.-1).\n";

        let ctx_pandoc = LintContext::new(content, MarkdownFlavor::Pandoc, None);
        let pandoc_result = rule.check(&ctx_pandoc).unwrap();
        assert!(
            pandoc_result.is_empty(),
            "Pandoc flavor should resolve `#a.` and `#a.-1` against duplicate headings: {pandoc_result:?}"
        );

        let ctx_quarto = LintContext::new(content, MarkdownFlavor::Quarto, None);
        let quarto_result = rule.check(&ctx_quarto).unwrap();
        assert!(
            quarto_result.is_empty(),
            "Quarto flavor should also resolve duplicate-heading suffix slugs: {quarto_result:?}"
        );
    }

    /// A link to `#a.-2` with only two `# A.` headings must still be flagged —
    /// only `-1` exists when there are two duplicates.
    #[test]
    fn md051_pandoc_flags_overshoot_duplicate_suffix() {
        use crate::config::MarkdownFlavor;
        let rule = MD051LinkFragments::new();
        let content = "# A.\n\n# A.\n\n[overshoot](#a.-2)\n";

        let ctx_pandoc = LintContext::new(content, MarkdownFlavor::Pandoc, None);
        let pandoc_result = rule.check(&ctx_pandoc).unwrap();
        assert_eq!(
            pandoc_result.len(),
            1,
            "Pandoc must flag `#a.-2` when only `-1` exists (two duplicates): {pandoc_result:?}"
        );
    }

    fn front_matter_checked() -> MD051Config {
        MD051Config {
            check_frontmatter: true,
            ..MD051Config::default()
        }
    }

    fn check_front_matter(content: &str, config: MD051Config) -> Vec<LintWarning> {
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        MD051LinkFragments::from_config_struct(config).check(&ctx).unwrap()
    }

    #[test]
    fn a_broken_frontmatter_fragment_is_reported_when_enabled() {
        let content = "---\nanchor: '#missing'\nvalid: '#title'\n---\n\n# Title\n";
        let result = check_front_matter(content, front_matter_checked());

        assert_eq!(
            result.len(),
            1,
            "Only the unresolved fragment is reported. Got: {result:?}"
        );
        assert_eq!(
            result[0].message,
            "Link anchor '#missing' does not exist in document headings"
        );
        assert_eq!(result[0].line, 2);
        assert_eq!(result[0].column, 10, "The warning points at the value, not the key");
        assert_eq!(result[0].end_column, 18);
    }

    #[test]
    fn frontmatter_fragments_are_not_checked_by_default() {
        let content = "---\nanchor: '#missing'\n---\n\n# Title\n";
        let result = check_front_matter(content, MD051Config::default());

        assert!(
            result.is_empty(),
            "Frontmatter is only checked on request. Got: {result:?}"
        );
    }

    #[test]
    fn an_ignored_frontmatter_field_is_not_checked() {
        let content = "---\nhero: '#missing'\nanchor: '#other'\n---\n\n# Title\n";
        let config = MD051Config {
            check_frontmatter: true,
            ignore_frontmatter_fields: vec!["Hero".to_string()],
            ..MD051Config::default()
        };
        let result = check_front_matter(content, config);

        assert_eq!(
            result.len(),
            1,
            "The ignored field is skipped and the other is not. Got: {result:?}"
        );
        assert_eq!(result[0].line, 3);
    }

    #[test]
    fn the_ignored_pattern_applies_to_frontmatter_fragments() {
        let content = "---\nnote: '#fn:1'\nanchor: '#missing'\n---\n\n# Title\n";
        let config = MD051Config {
            check_frontmatter: true,
            ignored_pattern: Some("^fn:".to_string()),
            ..MD051Config::default()
        };
        let result = check_front_matter(content, config);

        assert_eq!(
            result.len(),
            1,
            "The matching fragment is skipped and the other is not. Got: {result:?}"
        );
        assert_eq!(result[0].line, 3);
    }

    #[test]
    fn a_frontmatter_fragment_honors_ignore_case() {
        let content = "---\nanchor: '#Title'\n---\n\n# Title\n";

        let permissive = check_front_matter(content, front_matter_checked());
        assert!(
            permissive.is_empty(),
            "The default resolves a case mismatch. Got: {permissive:?}"
        );

        let strict = check_front_matter(
            content,
            MD051Config {
                check_frontmatter: true,
                ignore_case: false,
                ..MD051Config::default()
            },
        );
        assert_eq!(strict.len(), 1, "Strict matching reports it. Got: {strict:?}");
    }

    #[test]
    fn prose_in_frontmatter_is_not_read_as_a_fragment() {
        let content = "---\ntitle: Node.js\ntags: ci/cd\n---\n\n# Title\n";
        let result = check_front_matter(content, front_matter_checked());

        assert!(
            result.is_empty(),
            "Only path-shaped values are destinations. Got: {result:?}"
        );
    }

    #[test]
    fn a_frontmatter_path_with_a_fragment_is_validated_across_files() {
        let rule = MD051LinkFragments::from_config_struct(front_matter_checked());
        let source = "---\ntemplate: other.md#missing\nvalid: other.md#target\n---\n\n# Source\n";

        let source_ctx = LintContext::new(source, crate::config::MarkdownFlavor::Standard, None);
        let mut source_index = FileIndex::default();
        rule.contribute_to_index(&source_ctx, &mut source_index);

        let target_ctx = LintContext::new("# Target\n", crate::config::MarkdownFlavor::Standard, None);
        let mut target_index = FileIndex::default();
        rule.contribute_to_index(&target_ctx, &mut target_index);

        let (_dir, root) = files_on_disk(&["docs/source.md", "docs/other.md"]);
        let source_path = root.join("docs/source.md");
        let mut workspace = crate::workspace_index::WorkspaceIndex::new();
        workspace.insert_file(source_path.clone(), source_index.clone());
        workspace.insert_file(root.join("docs/other.md"), target_index);

        let warnings = rule.cross_file_check(&source_path, &source_index, &workspace).unwrap();

        assert_eq!(
            warnings.len(),
            1,
            "Only the unresolved fragment is reported. Got: {warnings:?}"
        );
        assert_eq!(warnings[0].message, "Link fragment 'missing' not found in 'other.md'");
        assert_eq!(warnings[0].line, 2);
        assert_eq!(warnings[0].column, 11);
    }

    #[test]
    fn a_query_string_does_not_hide_the_target_file() {
        let rule = MD051LinkFragments::new();
        let source = "# Source\n\n- [a](other.md?raw=true#missing)\n- [b](other.md?raw=true#target)\n";

        let source_ctx = LintContext::new(source, crate::config::MarkdownFlavor::Standard, None);
        let mut source_index = FileIndex::default();
        rule.contribute_to_index(&source_ctx, &mut source_index);

        let target_ctx = LintContext::new("# Target\n", crate::config::MarkdownFlavor::Standard, None);
        let mut target_index = FileIndex::default();
        rule.contribute_to_index(&target_ctx, &mut target_index);

        let (_dir, root) = files_on_disk(&["docs/source.md", "docs/other.md"]);
        let source_path = root.join("docs/source.md");
        let mut workspace = crate::workspace_index::WorkspaceIndex::new();
        workspace.insert_file(source_path.clone(), source_index.clone());
        workspace.insert_file(root.join("docs/other.md"), target_index);

        let warnings = rule.cross_file_check(&source_path, &source_index, &workspace).unwrap();

        assert_eq!(
            warnings.len(),
            1,
            "The query is stripped to find the file, so both fragments resolve against it. Got: {warnings:?}"
        );
        assert_eq!(
            warnings[0].message,
            "Link fragment 'missing' not found in 'other.md?raw=true'"
        );
        assert_eq!(warnings[0].line, 3);
    }

    #[test]
    fn a_query_string_does_not_hide_an_extensionless_target_file() {
        let rule = MD051LinkFragments::new();
        let source = "# Source\n\n- [a](other?raw=true#target)\n- [b](other#target)\n- [c](other?raw=true#absent)\n";

        let source_ctx = LintContext::new(source, crate::config::MarkdownFlavor::Standard, None);
        let same_document = rule.check(&source_ctx).unwrap();
        assert!(
            same_document.is_empty(),
            "Every fragment here belongs to another file, so none is a missing anchor of this one. Got: {same_document:?}"
        );

        let mut source_index = FileIndex::default();
        rule.contribute_to_index(&source_ctx, &mut source_index);

        let target_ctx = LintContext::new("# Other\n\n## Target\n", crate::config::MarkdownFlavor::Standard, None);
        let mut target_index = FileIndex::default();
        rule.contribute_to_index(&target_ctx, &mut target_index);

        let (_dir, root) = files_on_disk(&["docs/source.md", "docs/other.md"]);
        let source_path = root.join("docs/source.md");
        let mut workspace = crate::workspace_index::WorkspaceIndex::new();
        workspace.insert_file(source_path.clone(), source_index.clone());
        workspace.insert_file(root.join("docs/other.md"), target_index);

        let warnings = rule.cross_file_check(&source_path, &source_index, &workspace).unwrap();

        assert_eq!(
            warnings.len(),
            1,
            "The query is stripped before the markdown extension is added. Got: {warnings:?}"
        );
        assert_eq!(
            warnings[0].message,
            "Link fragment 'absent' not found in 'other?raw=true'"
        );
        assert_eq!(warnings[0].line, 5);
    }

    #[test]
    fn a_destination_that_is_only_a_query_stays_on_this_page() {
        let rule = MD051LinkFragments::new();
        let source = "# Source\n\n## Here\n\n- [a](?raw=true#here)\n- [b](?raw=true#nowhere)\n";

        let source_ctx = LintContext::new(source, crate::config::MarkdownFlavor::Standard, None);
        let warnings = rule.check(&source_ctx).unwrap();

        assert_eq!(
            warnings.len(),
            1,
            "Only the absent anchor is reported. Got: {warnings:?}"
        );
        assert_eq!(
            warnings[0].message,
            "Link anchor '#nowhere' does not exist in document headings"
        );
        assert_eq!(warnings[0].line, 6);

        let mut source_index = FileIndex::default();
        rule.contribute_to_index(&source_ctx, &mut source_index);
        assert!(
            source_index.cross_file_links.is_empty(),
            "A query with no path names no other file. Got: {:?}",
            source_index.cross_file_links
        );
    }

    #[test]
    fn blockquote_syntax_inside_raw_html_does_not_create_an_anchor() {
        let rule = MD051LinkFragments::new();
        let source = "<div>\n> ## Hidden\n</div>\n\n[link](#hidden)\n";
        let ctx = LintContext::new(source, crate::config::MarkdownFlavor::Standard, None);

        let warnings = rule.check(&ctx).unwrap();
        assert_eq!(
            warnings.len(),
            1,
            "raw HTML must not satisfy the fragment: {warnings:?}"
        );

        let mut file_index = FileIndex::default();
        rule.contribute_to_index(&ctx, &mut file_index);
        assert!(
            file_index.headings.is_empty(),
            "raw HTML must not enter the workspace index"
        );
    }

    #[test]
    fn a_frontmatter_path_carrying_a_query_is_indexed() {
        let rule = MD051LinkFragments::from_config_struct(front_matter_checked());
        let source = "---\ntemplate: docs/other.md?raw=true#missing\n---\n\n# Source\n";

        let source_ctx = LintContext::new(source, crate::config::MarkdownFlavor::Standard, None);
        let mut source_index = FileIndex::default();
        rule.contribute_to_index(&source_ctx, &mut source_index);

        assert_eq!(source_index.cross_file_links.len(), 1);
        assert_eq!(source_index.cross_file_links[0].target_path, "docs/other.md?raw=true");
        assert_eq!(source_index.cross_file_links[0].fragment, "missing");
    }

    /// Frontmatter is only checked on request. The link is still indexed, so a
    /// file that does request it can resolve the same target, but a rule left
    /// at its defaults reports nothing.
    #[test]
    fn frontmatter_cross_file_paths_are_not_reported_by_default() {
        use crate::workspace_index::WorkspaceIndex;

        let rule = MD051LinkFragments::new();
        let source = "---\ntemplate: other.md#missing\n---\n\n# Source\n";

        let source_ctx = LintContext::new(source, crate::config::MarkdownFlavor::Standard, None);
        let mut source_index = FileIndex::default();
        rule.contribute_to_index(&source_ctx, &mut source_index);
        assert_eq!(source_index.cross_file_links.len(), 1);

        let mut workspace_index = WorkspaceIndex::new();
        let mut target = FileIndex::new();
        target.add_heading(HeadingIndex {
            text: "Present".to_string(),
            auto_anchor: "present".to_string(),
            custom_anchor: None,
            line: 1,
            text_lines: 1,
            is_setext: false,
        });
        let (_dir, root) = files_on_disk(&["source.md", "other.md"]);
        workspace_index.insert_file(root.join("other.md"), target);

        let warnings = rule
            .cross_file_check(&root.join("source.md"), &source_index, &workspace_index)
            .unwrap();
        assert!(
            warnings.is_empty(),
            "Frontmatter is only checked on request. Got: {warnings:?}"
        );

        // The target and the missing anchor are both real, so requesting the
        // check does report it. Without this the empty result above would also
        // pass on an unresolvable path.
        let checking = MD051LinkFragments::from_config_struct(MD051Config {
            check_frontmatter: true,
            ..Default::default()
        });
        assert_eq!(
            checking
                .cross_file_check(&root.join("source.md"), &source_index, &workspace_index)
                .unwrap()
                .len(),
            1
        );
    }
}
