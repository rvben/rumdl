pub mod types;

pub(crate) use heading_detection::atx_display_text_for_proof;
pub(crate) use heading_detection::is_paragraph_text_line;
pub(crate) use link_parser::{image_pattern, link_pattern, reference_label_start};
pub(crate) use list_blocks::{column_after, column_at};
pub use types::*;

mod anchors;
mod bracket_math;
mod candidates;
pub(crate) use candidates::LineCandidateKind;
pub(crate) mod document_parser;
mod element_parsers;
mod emphasis;
pub(crate) use emphasis::EmphasisLine;
mod flavor_detection;
mod heading_detection;
mod highlight_neighbors;
use highlight_neighbors::HighlightNeighbors;
mod line_computation;
mod line_facts;
pub(crate) use line_facts::LineContextMask;
mod comment_links;
pub(crate) use comment_links::CommentLinkDestination;
mod link_destinations;
pub(crate) use link_destinations::{BodyDefinition, BodyLinkDestination, character_reference};
mod link_parser;
pub(crate) use link_parser::fold_label as fold_reference_label;
mod list_blocks;
mod mdx;
mod native_structure;
pub(crate) use native_structure::{NativeListSource, NativePreparedStructure};
mod scratch;
mod source_positions;
pub(crate) use mdx::{image_label as image_label_from_suffix, structure_signature as mdx_structure_signature};
pub(crate) use source_positions::SourcePositions;
mod table_confirm;
#[cfg(test)]
mod tests;

use crate::config::MarkdownFlavor;
use crate::inline_config::InlineConfig;
use crate::utils::code_block_utils::{CodeBlockDetail, CodeBlockUtils};
use crate::utils::range_utils::{byte_to_char_count, visual_column_at_byte};
use crate::utils::shortcode_utils::MaskedBodies;
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};

/// Run-scoped document paths that filesystem-aware link rules should treat as
/// present even when their content did not come from disk.
#[derive(Debug, Clone)]
pub struct LinkTargetPolicy {
    supplied_paths: Arc<std::collections::HashSet<PathBuf>>,
    /// Every directory that holds a supplied path, at any depth. A supplied
    /// set implies its directories the way a git index does, so a link to one
    /// resolves without consulting disk.
    supplied_dirs: Arc<std::collections::HashSet<PathBuf>>,
    /// The paths and directories that came from declared targets alone, the
    /// part of the set whose content is unknown.
    declared_paths: Arc<std::collections::HashSet<PathBuf>>,
    declared_dirs: Arc<std::collections::HashSet<PathBuf>>,
    allow_disk_fallback: bool,
}

impl LinkTargetPolicy {
    /// Supplied documents override disk, while targets outside the supplied set
    /// continue to use normal filesystem resolution.
    pub fn open_world<I, P>(paths: I) -> Self
    where
        I: IntoIterator<Item = P>,
        P: AsRef<Path>,
    {
        Self::from_paths(paths, true)
    }

    /// Only supplied documents are valid relative link targets.
    pub fn closed_world<I, P>(paths: I) -> Self
    where
        I: IntoIterator<Item = P>,
        P: AsRef<Path>,
    {
        Self::from_paths(paths, false)
    }

    /// A supplied set that also holds paths declared to exist without being
    /// documents: `files` join the supplied paths, and `directories` (possibly
    /// empty ones) join the implied directories only, so a directory never
    /// answers for an extensionless link meant as a document.
    pub fn with_declared_targets<I, P, F, D>(paths: I, files: F, directories: D, allow_disk_fallback: bool) -> Self
    where
        I: IntoIterator<Item = P>,
        P: AsRef<Path>,
        F: IntoIterator<Item = PathBuf>,
        D: IntoIterator<Item = PathBuf>,
    {
        Self::build(paths, files, directories, allow_disk_fallback, Self::working_roots())
    }

    fn working_roots() -> Vec<PathBuf> {
        let mut roots = Vec::new();
        if let Ok(cwd) = std::env::current_dir() {
            if let Ok(canonical_cwd) = cwd.canonicalize()
                && canonical_cwd != cwd
            {
                roots.push(canonical_cwd);
            }
            roots.push(cwd);
        }
        roots
    }

    fn from_paths<I, P>(paths: I, allow_disk_fallback: bool) -> Self
    where
        I: IntoIterator<Item = P>,
        P: AsRef<Path>,
    {
        Self::from_paths_with_roots(paths, allow_disk_fallback, Self::working_roots())
    }

    fn from_paths_with_roots<I, P, R, Q>(paths: I, allow_disk_fallback: bool, roots: R) -> Self
    where
        I: IntoIterator<Item = P>,
        P: AsRef<Path>,
        R: IntoIterator<Item = Q>,
        Q: AsRef<Path>,
    {
        Self::build(paths, Vec::new(), Vec::new(), allow_disk_fallback, roots)
    }

    fn build<I, P, F, D, R, Q>(paths: I, files: F, directories: D, allow_disk_fallback: bool, roots: R) -> Self
    where
        I: IntoIterator<Item = P>,
        P: AsRef<Path>,
        F: IntoIterator<Item = PathBuf>,
        D: IntoIterator<Item = PathBuf>,
        R: IntoIterator<Item = Q>,
        Q: AsRef<Path>,
    {
        let roots: Vec<PathBuf> = roots
            .into_iter()
            .map(|root| crate::workspace_index::normalize_relative_path(root.as_ref()))
            .collect();
        let mut supplied_paths = std::collections::HashSet::new();
        // Every spelling of `path` a link can resolve to, added to `set`.
        let add_spellings = |set: &mut std::collections::HashSet<PathBuf>, path: &Path| {
            set.insert(crate::workspace_index::normalize_relative_path(path));

            if path.is_relative() {
                for root in &roots {
                    set.insert(crate::workspace_index::normalize_relative_path(&root.join(path)));
                }
            } else {
                // An absolute path inside a working root is also that root's
                // relative path, the spelling a link from a relatively
                // supplied document resolves to. It can reach the root through
                // a symlinked ancestor (`/var` for `/private/var`), so it is
                // also read through its deepest existing ancestor.
                let resolved = crate::discovery::resolve_for_matching(path);
                let relative = [path, resolved.as_path()].into_iter().find_map(|spelling| {
                    roots
                        .iter()
                        .find_map(|source_root| spelling.strip_prefix(source_root).ok())
                });
                if let Some(relative) = relative {
                    set.insert(crate::workspace_index::normalize_relative_path(relative));
                    for root in &roots {
                        set.insert(crate::workspace_index::normalize_relative_path(&root.join(relative)));
                    }
                }
            }
        };
        for path in paths {
            add_spellings(&mut supplied_paths, path.as_ref());
        }
        let mut declared_paths = std::collections::HashSet::new();
        for path in files {
            add_spellings(&mut declared_paths, &path);
        }
        let mut declared_dirs = std::collections::HashSet::new();
        for path in directories {
            add_spellings(&mut declared_dirs, &path);
        }
        // Supplied documents have known content, even when also declared.
        let declared_only = declared_paths.difference(&supplied_paths).cloned().collect();
        let content_unknown_dirs = Self::implied_dirs(&declared_paths, &declared_dirs, &roots);
        supplied_paths.extend(declared_paths);
        let supplied_dirs = Self::implied_dirs(&supplied_paths, &declared_dirs, &roots);
        Self {
            supplied_paths: Arc::new(supplied_paths),
            supplied_dirs: Arc::new(supplied_dirs),
            declared_paths: Arc::new(declared_only),
            declared_dirs: Arc::new(content_unknown_dirs),
            allow_disk_fallback,
        }
    }

    fn implied_dirs(
        supplied_paths: &std::collections::HashSet<PathBuf>,
        declared_dirs: &std::collections::HashSet<PathBuf>,
        roots: &[PathBuf],
    ) -> std::collections::HashSet<PathBuf> {
        // Collected from the normalized paths, so directories are compared
        // component by component: `doc` never matches a supplied `docs/b.md`.
        // A relative path's last ancestor is the empty path, which is how the
        // working root itself normalizes (`./`, or `../` from one level down).
        // Nothing above a working root is implied: a root's own parents hold
        // the batch but are not part of it. Paths that escape every working
        // root share one root of their own, the deepest directory that holds
        // them all, computed separately for absolute and relative spellings.
        let escapes_roots = |path: &Path| {
            if path.is_absolute() {
                !roots.iter().any(|root| path.starts_with(root))
            } else {
                path.starts_with("..")
            }
        };
        let outside_root = |absolute: bool| {
            // A declared directory is itself the deepest directory it implies.
            let file_parents = supplied_paths
                .iter()
                .filter(|path| path.is_absolute() == absolute && escapes_roots(path))
                .filter_map(|path| path.parent());
            let declared = declared_dirs
                .iter()
                .filter(|dir| dir.is_absolute() == absolute && escapes_roots(dir))
                .map(PathBuf::as_path);
            file_parents.chain(declared).fold(None::<&Path>, |common, dir| {
                Some(common.map_or(dir, |common| {
                    common
                        .ancestors()
                        .find(|ancestor| dir.starts_with(ancestor))
                        .unwrap_or(common)
                }))
            })
        };
        let outside_roots = [outside_root(true), outside_root(false)];
        let mut supplied_dirs = std::collections::HashSet::new();
        for seed in supplied_paths
            .iter()
            .filter_map(|path| path.parent())
            .chain(declared_dirs.iter().map(PathBuf::as_path))
        {
            for dir in seed.ancestors() {
                if !escapes_roots(dir) || outside_roots.iter().flatten().any(|root| dir.starts_with(root)) {
                    // A previously visited directory already contributed every
                    // eligible ancestor under these same bounds.
                    if supplied_dirs.contains(dir) {
                        break;
                    }
                    supplied_dirs.insert(dir.to_path_buf());
                }
            }
        }
        supplied_dirs
    }

    /// The path the set resolves `path` to, when that answer is a declared
    /// target rather than a supplied document: a link there names a file or
    /// directory whose content the run does not have. Resolved as
    /// `resolve_supplied` resolves it, so a link written without a
    /// root follows the same precedence as one written with it.
    pub fn declared_target_for(&self, path: &Path) -> Option<PathBuf> {
        self.resolve_supplied(path)
            .filter(|named| self.declared_paths.contains(named) || self.declared_dirs.contains(named))
    }

    pub fn contains(&self, path: &Path) -> bool {
        self.supplied_paths
            .contains(&crate::workspace_index::normalize_relative_path(path))
    }

    pub(crate) fn resolve_supplied(&self, path: &Path) -> Option<PathBuf> {
        let normalized = crate::workspace_index::normalize_relative_path(path);
        if self.supplied_paths.contains(&normalized) {
            return Some(normalized);
        }

        if path.extension().is_none() {
            for extension in ["md", "markdown", "mdx", "mkd", "mkdn", "mdown", "mdwn", "qmd", "rmd"] {
                let candidate = crate::workspace_index::normalize_relative_path(&path.with_extension(extension));
                if self.supplied_paths.contains(&candidate) {
                    return Some(candidate);
                }
            }
        }

        // Tried last, so `docs` names a supplied `docs.md` before the
        // directory. A directory gets no extension fallback.
        if self.supplied_dirs.contains(&normalized) {
            return Some(normalized);
        }

        None
    }

    /// Whether `path` is a directory that the supplied set implies or
    /// declares, and not a supplied file.
    pub(crate) fn is_supplied_directory(&self, path: &Path) -> bool {
        let normalized = crate::workspace_index::normalize_relative_path(path);
        self.supplied_dirs.contains(&normalized) && !self.supplied_paths.contains(&normalized)
    }

    pub fn contains_with_markdown_extension(&self, path: &Path) -> bool {
        self.resolve_supplied(path).is_some()
    }

    pub fn allow_disk_fallback(&self) -> bool {
        self.allow_disk_fallback
    }
}

/// Macro for profiling sections - only active in non-WASM builds
#[cfg(not(target_arch = "wasm32"))]
macro_rules! profile_section {
    ($name:expr, $profile:expr, $code:expr) => {{
        let start = $profile.then(std::time::Instant::now);
        let result = $code;
        if let Some(start) = start {
            eprintln!("[PROFILE] {}: {:?}", $name, start.elapsed());
        }
        result
    }};
}

#[cfg(target_arch = "wasm32")]
macro_rules! profile_section {
    ($name:expr, $profile:expr, $code:expr) => {{ $code }};
}

/// Grouped byte ranges for skip context detection
/// Used to reduce parameter count in internal functions
pub(super) struct SkipByteRanges<'a> {
    pub(super) front_matter_end: usize,
    pub(super) html_comment_ranges: &'a [crate::utils::skip_context::ByteRange],
    pub(super) autodoc_ranges: &'a [crate::utils::skip_context::ByteRange],
    pub(super) pandoc_div_ranges: &'a [crate::utils::skip_context::ByteRange],
    pub(super) pymdown_block_ranges: &'a [crate::utils::skip_context::ByteRange],
}

use std::sync::{Arc, OnceLock};

/// List markers in parser order, paired with their zero-based line index.
pub(super) type ListItems = Vec<(usize, ListItemInfo)>;

/// Type alias for byte ranges used in JSX expression and MDX comment detection
pub(super) type ByteRanges = Vec<(usize, usize)>;

/// MD032's native decisions for default configuration and this source revision.
pub(crate) struct NativeListSpacingPlan {
    pub warnings: Vec<crate::rule::LintWarning>,
    pub withheld: std::collections::HashSet<(usize, bool)>,
    pub blocks: Vec<(usize, usize, String)>,
    pub fallback: Vec<crate::rule::LintWarning>,
}

/// Parsed facts for one immutable source revision. Public metadata is exposed
/// for inspection; derived caches assume it remains consistent with `content`.
pub struct LintContext<'a> {
    pub content: &'a str,

    native_list_spacing_plan: OnceLock<NativeListSpacingPlan>,

    mdx_guard_sources: [OnceLock<Option<mdx::MdxGuardSource>>; 2],
    list_guard_parse: OnceLock<crate::utils::list_fix_guard::Parsed<'static>>,
    parser_blocks: OnceLock<document_parser::blocks::BlockFacts>,

    parse_handoff: std::sync::Mutex<Option<document_parser::handoff::OwnedParsedDocument>>,
    merge_conflicts: OnceLock<Vec<crate::merge_conflict::Marker>>,
    content_lines: Vec<&'a str>, // Pre-split lines from content (avoids repeated allocations)
    line_candidates: candidates::LineCandidates,
    lexical_emphasis: OnceLock<emphasis::LexicalEmphasis>,
    document_lines: OnceLock<line_facts::DocumentLines>,
    pub line_offsets: Vec<usize>,
    pub code_blocks: Vec<(usize, usize)>, // Cached code block ranges (not including inline code spans)
    pub code_block_details: Vec<CodeBlockDetail>, // Per-block metadata (fenced/indented, info string)
    pub strong_spans: Vec<crate::utils::code_block_utils::StrongSpanDetail>, // Pre-computed strong emphasis spans
    list_start_values: crate::utils::code_block_utils::ListStartValues, // Private CommonMark start-value input
    definition_lists: DefinitionListLines, // Parser-detected definition lists, in lines
    colon_definition_lines: Vec<(usize, usize)>, // See `in_colon_definition`
    mdx_ordered_lists: Option<Vec<CommonMarkOrderedListInfo>>,
    commonmark_ordered_lists_cache: OnceLock<Vec<CommonMarkOrderedListInfo>>, // Lazy source-ordered view
    pub lines: Vec<LineInfo>,                                                 // Pre-computed line information
    blockquote_headings: Vec<Option<Box<HeadingInfo>>>,                       // Container headings, parallel to `lines`
    document_anchors_cache: OnceLock<anchors::DocumentAnchors>,
    link_destinations_cache: OnceLock<link_destinations::LinkDestinations>,
    html_comment_links_cache: OnceLock<Vec<comment_links::CommentLink>>,
    links: Vec<ParsedLink<'a>>,                         // Pre-parsed links
    rendered_link_ends_cache: OnceLock<Vec<usize>>,     // Prefix maxima for containment queries
    parsed_link_ranges: Vec<(usize, usize)>,            // Native links, without undefined-reference fallbacks
    images: Vec<ParsedImage<'a>>,                       // Pre-parsed images
    pub(crate) clipped_labels: Box<[ClippedLabel<'a>]>, // Resolved targets without a full source span
    unresolved_links: Vec<ParsedLink<'a>>,              // Reference candidates with no definition (literal text)
    unresolved_images: Vec<ParsedImage<'a>>,            // Image reference candidates with no definition (literal text)
    broken_links: Vec<BrokenLinkInfo>,                  // Broken/undefined references
    footnote_definition_labels: Vec<String>,
    /// The zero-based line that each definition in `footnote_definition_labels` starts on.
    footnote_definition_starts: Vec<usize>,
    /// Disjoint outer definitions, in zero-based line coordinates.
    pub(crate) footnote_lines: Vec<std::ops::Range<usize>>,
    resolved_footnote_labels: OnceLock<HashSet<String>>,
    footnote_refs: Vec<FootnoteRef>,   // Pre-parsed footnote references
    reference_defs: Vec<ReferenceDef>, // Reference definitions
    reference_defs_map: OnceLock<HashMap<String, usize>>, // Lowercase ID -> index in reference_defs of the definition links resolve to
    definition_candidates: Vec<link_parser::DefinitionCandidate>, // Definitions links may resolve to, in source order
    body_definitions: OnceLock<Vec<usize>>, // Indices into definition_candidates of the body definitions, first per label
    mkdocs_body_columns: Vec<usize>,
    inline_code_ranges: Vec<(usize, usize)>,
    code_spans_cache: OnceLock<Arc<Vec<CodeSpan>>>,
    source_code_spans: OnceLock<Vec<SourceCodeSpan>>, // Lazy-loaded inline code spans
    math_spans_cache: OnceLock<Arc<Vec<MathSpan>>>,   // Lazy-loaded math spans ($...$ and $$...$$)
    bracket_math_cache: OnceLock<bracket_math::BracketDisplayMathLines>,
    math_byte_ranges_cache: OnceLock<Vec<(usize, usize)>>, // Lazy-loaded math byte ranges for is_in_math_context

    parser_has_math: bool,
    /// Whether a trailing space could be enclosed by a link, title, raw markup or math.
    pub(crate) trailing_space_may_be_literal: bool,
    /// See [`Self::parser_input`]. `None` when it is the content itself.
    highlight_mask: Option<String>,
    /// The byte range between the tags of each `highlight` shortcode whose body
    /// spans lines, sorted and without those inside another.
    highlight_breaks: Vec<(usize, usize)>,
    highlight_neighbors: OnceLock<HighlightNeighbors>,
    /// The byte range between the tags of each other `highlight` shortcode, sorted
    /// and without those inside another.
    highlight_spans: Vec<(usize, usize)>,
    /// The template literals in the JavaScript of an MDX document, sorted.
    template_literals: Vec<(usize, usize)>,
    code_spans_without_math_cache: OnceLock<Vec<(usize, usize)>>, // Lazy-loaded, empty unless the readings can differ
    pub list_blocks: Vec<ListBlock>,                              // Pre-parsed list blocks
    pub char_frequency: CharFrequency,                            // Character frequency analysis
    html_tags_cache: OnceLock<Arc<Vec<HtmlTag>>>,                 // Lazy-loaded HTML tags
    jsx_component_tags_cache: OnceLock<Arc<Vec<HtmlTag>>>, // Lazy-loaded JSX component tags (shares the html_tags parse)
    source_emphasis: Vec<SourceEmphasisSpan>,
    mdx_sentence_delimiters: Option<Vec<(usize, usize, usize)>>,
    emphasis_spans_cache: OnceLock<Arc<Vec<EmphasisSpan>>>, // Lazy-loaded emphasis spans
    emphasis_by_end_cache: OnceLock<Vec<usize>>,            // Lazy-loaded indices of source_emphasis, by end offset
    bare_urls_cache: OnceLock<Arc<Vec<BareUrl>>>,           // Lazy-loaded bare URLs
    jsx_list_items: OnceLock<Vec<JsxListItem>>,             // Lazy-loaded list items in JSX elements, by line
    has_mixed_list_nesting_cache: OnceLock<bool>, // Cached result for mixed ordered/unordered list nesting detection
    html_comment_ranges: Vec<crate::utils::skip_context::ByteRange>, // Pre-computed HTML comment ranges
    html_block_ranges: Vec<(usize, usize)>,       // Parser HTML blocks excluding opaque flavor regions
    html_block_lines: Vec<std::ops::Range<usize>>, // Line runs of the parser's HTML blocks, in any container
    pub table_blocks: Vec<crate::utils::table_utils::TableBlock>, // Pre-computed table blocks
    parser_table_ranges: Vec<(usize, usize)>,     // Complete native table spans, including pipe-less body rows
    jinja_ranges: Vec<(usize, usize)>,            // Pre-computed Jinja template ranges ({{ }}, {% %})
    jinja_string_ranges_cache: OnceLock<Vec<(usize, usize)>>,
    pub flavor: MarkdownFlavor,                                  // Markdown flavor being used
    source_file: Option<PathBuf>, // Source file path (capability exposed through `source_file()`)
    link_target_policy: Option<LinkTargetPolicy>, // Run-scoped virtual link targets
    invalid_utf8: Option<&'a [crate::encoding::InvalidSeq]>, // Set only for lossily decoded input
    jsx_expression_ranges: Vec<(usize, usize)>, // Pre-computed JSX expression ranges (MDX: {expression})
    mdx_esm_ranges: Vec<(usize, usize)>, // Native MDX module source, retained for literal-safe edits
    mdx_parsed: bool,             // Whether the MDX parser read the document
    mdx_comment_ranges: Vec<(usize, usize)>, // Pre-computed MDX comment ranges ({/* ... */})
    citation_ranges: Vec<crate::utils::skip_context::ByteRange>, // Pre-computed Pandoc/Quarto citation ranges (@key, [@key])
    pandoc_div_ranges: Vec<crate::utils::skip_context::ByteRange>, // Pre-computed Pandoc/Quarto div block ranges (::: ... :::)
    colon_fence_details: Vec<CodeBlockDetail>, // Pre-computed Azure DevOps colon code fences (:::lang ... :::)
    colon_fence_body_details: Vec<CodeBlockDetail>, // Blocks the parser found inside those fences
    inline_footnote_ranges: Vec<crate::utils::skip_context::ByteRange>, // Pre-computed Pandoc inline footnote ranges (^[...])
    pandoc_header_slugs: std::collections::HashSet<String>, // Pre-computed Pandoc implicit header reference slugs
    example_list_marker_ranges: Vec<crate::utils::skip_context::ByteRange>, // Pre-computed Pandoc example-list marker ranges (@) / (@label)
    example_reference_ranges: Vec<crate::utils::skip_context::ByteRange>, // Pre-computed Pandoc example reference ranges (@label) inline
    sub_super_ranges: Vec<crate::utils::skip_context::ByteRange>, // Pre-computed Pandoc subscript (~x~) and superscript (^x^) ranges
    inline_code_attr_ranges: Vec<crate::utils::skip_context::ByteRange>, // Pre-computed Pandoc inline code attribute ranges (`code`{.lang})
    bracketed_span_ranges: Vec<crate::utils::skip_context::ByteRange>, // Pre-computed Pandoc bracketed span ranges ([text]{attrs})
    line_block_ranges: Vec<crate::utils::skip_context::ByteRange>,     // Pre-computed Pandoc line block ranges (| text)
    pipe_table_caption_ranges: Vec<crate::utils::skip_context::ByteRange>, // Pre-computed Pandoc pipe-table caption ranges (: caption)
    pandoc_metadata_ranges: Vec<crate::utils::skip_context::ByteRange>, // Pre-computed Pandoc YAML metadata block ranges (--- ... --- or ...)
    grid_table_ranges: Vec<crate::utils::skip_context::ByteRange>, // Pre-computed Pandoc grid-table ranges (+---+---+)
    multi_line_table_ranges: Vec<crate::utils::skip_context::ByteRange>, // Pre-computed Pandoc multi-line table ranges
    shortcode_ranges: Vec<(usize, usize)>, // Pre-computed Hugo/Quarto shortcode ranges ({{< ... >}} and {{% ... %}})
    link_title_ranges: Vec<(usize, usize)>, // Pre-computed sorted link title byte ranges
    code_span_byte_ranges: Vec<(usize, usize)>, // Pre-computed code span byte ranges from pulldown-cmark
    inline_config: InlineConfig,           // Parsed inline configuration comments for rule disabling
    obsidian_comment_ranges: Vec<(usize, usize)>, // Pre-computed Obsidian comment ranges (%%...%%)
    unterminated_html_comment: Option<usize>, // Byte offset of a `<!--` with no `-->`
    unterminated_obsidian_comment: Option<usize>, // Byte offset of a `%%` with no closing `%%`
    lazy_cont_lines_cache: OnceLock<Arc<Vec<LazyContLine>>>, // Lazy-loaded lazy continuation lines
    myst_directive_ranges: Vec<(usize, usize)>, // Pre-computed MyST colon directive byte ranges (:::{name} ... :::)
    myst_comment_ranges: Vec<(usize, usize)>, // Pre-computed MyST comment byte ranges (% comment)
    myst_role_ranges: Vec<(usize, usize)>, // Pre-computed MyST role byte ranges ({role}`content`)
    front_matter_end: usize,               // 1-indexed line where front matter ends, 0 if none
}

/// The two kinds of byte range a document holds as code.
pub struct CodeRanges {
    /// Fenced and indented code block ranges
    pub blocks: Vec<(usize, usize)>,
    /// Inline code span ranges, backticks included
    pub spans: Vec<(usize, usize)>,
}

/// The byte ranges this document's flavor really holds as code.
///
/// An inline directive written inside one of these configures nothing, so there
/// is nothing to report about it. The answer is read off a full context rather
/// than scanned out of the text, which is what keeps it identical to the one
/// `InlineConfig` was built from: a MkDocs admonition body is indented but is
/// structure, and a scan of the text alone reads it as an indented code block.
///
/// Building a context costs a parse, so callers filter with it only once they
/// hold something to filter, and both kinds come back from the one parse.
pub fn code_ranges(content: &str, flavor: MarkdownFlavor) -> CodeRanges {
    LintContext::new(content, flavor, None).into_code_ranges()
}

// Check each directive's opening byte. A visible directive can share a
// line with a hidden one, so a comment acts like a span, not a block.
fn directive_spans<'s>(
    spans: &'s [(usize, usize)],
    comments: &'s [(usize, usize)],
    highlights: &'s [(usize, usize)],
    template_literals: &'s [(usize, usize)],
) -> std::borrow::Cow<'s, [(usize, usize)]> {
    if comments.is_empty() && highlights.is_empty() && template_literals.is_empty() {
        std::borrow::Cow::Borrowed(spans)
    } else {
        std::borrow::Cow::Owned([spans, comments, highlights, template_literals].concat())
    }
}

/// A document whose directives may need a structural parse before linting.
/// A cache hit can discard the unfinished parse. A miss completes it once.
pub struct InlineDocument<'a> {
    pub(crate) content: &'a str,
    pub(crate) flavor: MarkdownFlavor,
    prepared: std::cell::OnceCell<Box<InlinePreparation<'a>>>,
}

struct InlinePreparation<'a> {
    structure: NativePreparedStructure<'a>,
    finish: Box<dyn FnOnce(NativePreparedStructure<'a>) -> LintContext<'a> + 'a>,
}

impl<'a> InlineDocument<'a> {
    /// Supply the analysis text, with the file's leading BOM already removed.
    pub fn new(content: &'a str, flavor: MarkdownFlavor) -> Self {
        Self {
            content,
            flavor,
            prepared: std::cell::OnceCell::new(),
        }
    }

    pub(crate) fn structure(&self) -> &NativePreparedStructure<'a> {
        &self
            .prepared
            .get_or_init(|| {
                let (structure, finish) =
                    LintContext::prepare_native_structure(self.content, self.flavor, None, None, None);
                Box::new(InlinePreparation {
                    structure,
                    finish: Box::new(finish),
                })
            })
            .structure
    }

    pub(crate) fn into_context(
        self,
        content: &str,
        flavor: MarkdownFlavor,
        path: Option<&Path>,
    ) -> Option<LintContext<'a>> {
        // Only the exact slice used for validation can supply the lint pass.
        let InlinePreparation { structure, finish } = *self.prepared.into_inner()?;
        if structure.flavor != flavor || !std::ptr::eq(structure.content, content) {
            return None;
        }
        let mut ctx = finish(structure);
        ctx.source_file = path.map(Path::to_path_buf);
        Some(ctx)
    }
}

impl NativePreparedStructure<'_> {
    pub(crate) fn directive_spans(&self) -> Cow<'_, [(usize, usize)]> {
        directive_spans(
            &self.inline_code_ranges,
            &self.obsidian.comments,
            &self.highlight_spans,
            &self.template_literals,
        )
    }
}

/// Code block tools need the parser's exact input to recover container
/// prefixes and the resolved comments to skip complete hidden examples.
#[derive(Default)]
pub(crate) struct ObsidianFenceInput {
    pub masked: Option<String>,
    pub comments: Vec<(usize, usize)>,
}

impl ObsidianFenceInput {
    pub(crate) fn new(content: &str) -> Self {
        let (structure, _) = LintContext::prepare_native_structure(content, MarkdownFlavor::Obsidian, None, None, None);
        structure.obsidian
    }

    pub(crate) fn hidden(&self, start: usize) -> bool {
        LintContext::binary_search_ranges(&self.comments, start)
    }
}

/// The byte ranges of parsed code spans, as the plain pairs inline config works in.
pub fn code_span_byte_ranges(code_spans: &[CodeSpan]) -> Vec<(usize, usize)> {
    code_spans
        .iter()
        .map(|span| (span.byte_offset, span.byte_end))
        .collect()
}

impl<'a> LintContext<'a> {
    pub(crate) fn into_code_ranges(self) -> CodeRanges {
        CodeRanges {
            spans: self.inline_code_ranges,
            blocks: self.code_blocks,
        }
    }

    pub(crate) fn native_list_spacing_plan(
        &self,
        prepare: impl FnOnce() -> NativeListSpacingPlan,
    ) -> &NativeListSpacingPlan {
        self.native_list_spacing_plan.get_or_init(prepare)
    }

    pub(crate) fn list_guard_parse(&self) -> &crate::utils::list_fix_guard::Parsed<'_> {
        self.list_guard_parse
            .get_or_init(|| crate::utils::list_fix_guard::Parsed::new(self.content).into_owned())
    }

    pub(crate) fn mdx_guard_source(&self, allow_list_start: bool) -> Option<&mdx::MdxGuardSource> {
        self.mdx_guard_sources[usize::from(allow_list_start)]
            .get_or_init(|| {
                let start = self
                    .line_start_byte(self.front_matter_end_line() + 1)
                    .unwrap_or(self.content.len());
                mdx::guard_source(&self.content[start..], start, allow_list_start)
            })
            .as_ref()
    }

    /// The document as a Markdown parser has to read it: the content, with the
    /// body of each Hugo `highlight` shortcode masked, since that is code. Every
    /// byte offset is the content's own.
    pub(crate) fn parser_input(&self) -> &str {
        self.highlight_mask.as_deref().unwrap_or(self.content)
    }

    /// Whether the line at `index` (0-based) ends inside the body of a Hugo
    /// `highlight` shortcode. Text added at that line's end, or a line added
    /// after it, would become part of the code.
    pub(crate) fn line_ends_in_highlight(&self, index: usize) -> bool {
        self.lines.get(index).is_some_and(|line| {
            let end = line.byte_offset + line.byte_len;
            let next = self.highlight_breaks.partition_point(|&(start, _)| start <= end);
            next.checked_sub(1).is_some_and(|at| end < self.highlight_breaks[at].1)
        })
    }

    /// What the lines that hold both text and the code of a `highlight` shortcode
    /// spanning lines say to the rest of the document.
    pub(crate) fn highlight_neighbors(&self) -> &HighlightNeighbors {
        self.highlight_neighbors.get_or_init(|| HighlightNeighbors::read(self))
    }

    /// Whether `reference` is on a line of code, and not beside the code.
    pub(crate) fn is_footnote_reference_in_code(&self, reference: &FootnoteRef) -> bool {
        self.lines[reference.line - 1].in_code_block
            && !self.highlight_neighbors().has_footnote_reference(reference.byte_offset)
    }

    /// Whether the line at `index` is code, and no footnote definition starts on it. A
    /// definition can hold code from its first line on.
    pub(crate) fn is_code_without_footnote_definition(&self, index: usize) -> bool {
        self.lines[index].in_code_block && self.footnote_definition_starts.binary_search(&index).is_err()
    }

    /// Whether a row of `table` holds a `highlight` shortcode whose body spans
    /// lines, or the end of one. Hugo reads the shortcode as part of one cell, so the lines are not
    /// the table's rows.
    pub(crate) fn highlight_breaks_table(&self, table: &crate::utils::table_utils::TableBlock) -> bool {
        !self.highlight_breaks.is_empty()
            && (table.start_line.saturating_sub(1)..=table.end_line).any(|index| self.line_ends_in_highlight(index))
    }

    pub(crate) fn parser_blocks(&self) -> &document_parser::blocks::BlockFacts {
        self.parser_blocks.get_or_init(|| {
            let body = crate::utils::parser_options::MarkdownBody::new(
                self.parser_input(),
                &self.line_offsets,
                self.front_matter_end,
            );
            document_parser::blocks::BlockFacts::parse(body)
        })
    }

    pub(crate) fn with_merge_conflicts(mut self, markers: &[crate::merge_conflict::Marker]) -> Self {
        self.merge_conflicts = OnceLock::from(markers.to_vec());
        self
    }

    pub(crate) fn merge_conflicts(&self) -> &[crate::merge_conflict::Marker] {
        self.merge_conflicts
            .get_or_init(|| crate::merge_conflict::scan_markers(self.content).collect())
    }

    /// The native source path available to filesystem-aware rules.
    ///
    /// Virtual adapters intentionally leave this unset even when they provide a
    /// logical path for configuration matching.
    pub fn source_file(&self) -> Option<&Path> {
        self.source_file.as_deref()
    }

    pub fn link_target_policy(&self) -> Option<&LinkTargetPolicy> {
        self.link_target_policy.as_ref()
    }

    pub fn with_link_target_policy(mut self, policy: LinkTargetPolicy) -> Self {
        self.link_target_policy = Some(policy);
        self
    }

    /// The invalid UTF-8 sequences this content was lossily decoded from, if any.
    pub fn invalid_utf8(&self) -> Option<&'a [crate::encoding::InvalidSeq]> {
        self.invalid_utf8
    }

    pub fn with_invalid_utf8(mut self, invalid: &'a [crate::encoding::InvalidSeq]) -> Self {
        self.invalid_utf8 = Some(invalid);
        self
    }

    pub fn new(content: &'a str, flavor: MarkdownFlavor, source_file: Option<PathBuf>) -> Self {
        Self::new_inner(content, flavor, source_file, None, None)
    }

    #[cfg(test)]
    pub(crate) fn new_with_handoff(
        content: &'a str,
        flavor: MarkdownFlavor,
        source_file: Option<PathBuf>,
        handoff: Option<document_parser::handoff::OwnedParsedDocument>,
    ) -> Self {
        // Even an internal caller must supply facts for these exact bytes.
        Self::new_inner(
            content,
            flavor,
            source_file,
            handoff.filter(|parsed| parsed.matches(content)),
            None,
        )
    }

    pub(crate) fn store_parse_handoff(&self, parsed: document_parser::handoff::OwnedParsedDocument) {
        if let Ok(mut slot) = self.parse_handoff.lock() {
            *slot = Some(parsed);
        }
    }

    pub(crate) fn certifies_list_guard(&self, content: &str, allowed: crate::utils::list_fix_guard::Allowed) -> bool {
        self.parse_handoff
            .lock()
            .ok()
            .and_then(|slot| {
                slot.as_ref()
                    .map(|parsed| parsed.certifies_list_guard(content, allowed))
            })
            .unwrap_or(false)
    }

    pub(crate) fn take_parse_handoff(&self, content: &str) -> Option<document_parser::handoff::OwnedParsedDocument> {
        self.parse_handoff
            .lock()
            .ok()?
            .take()
            .filter(|parsed| parsed.matches(content))
    }

    pub(crate) fn new_with_proof(
        content: &'a str,
        flavor: MarkdownFlavor,
        source_file: Option<PathBuf>,
        parsed: Option<document_parser::ParsedDocument<'a>>,
        handoff: Option<document_parser::handoff::OwnedParsedDocument>,
    ) -> Self {
        Self::new_inner(content, flavor, source_file, handoff, parsed)
    }

    fn new_inner(
        content: &'a str,
        flavor: MarkdownFlavor,
        source_file: Option<PathBuf>,
        handoff: Option<document_parser::handoff::OwnedParsedDocument>,
        proof_parsed: Option<document_parser::ParsedDocument<'a>>,
    ) -> Self {
        let (structure, finish) = Self::prepare_native_structure(content, flavor, source_file, handoff, proof_parsed);
        finish(structure)
    }

    /// A fence in an extension can hide the next opener, making its
    /// closer look like an opener through EOF. Resolve the whole body
    /// together so code ranges, inline spans and line flags agree.
    pub(crate) fn kramdown_reflow_context(&self) -> Option<Self> {
        if !self.flavor.supports_kramdown_syntax() || !self.lines.iter().any(|line| line.in_kramdown_extension_block) {
            return None;
        }
        let extensions: Vec<_> = self.lines.iter().map(|line| line.in_kramdown_extension_block).collect();
        let masked = line_computation::mask_kramdown_extension_lines(self.content, &self.line_offsets, &extensions);
        Some(self.masked_reflow_context(&masked))
    }

    /// The block parser and the footnote pass must agree about which
    /// delimiters are active. All line slices still refer to the source.
    pub(crate) fn masked_reflow_context(&self, masked: &str) -> Self {
        let parsed = document_parser::ParsedDocument::parse_masked(
            self.content,
            masked,
            &self.line_offsets,
            self.front_matter_end,
        );
        let (structure, finish) = Self::prepare_with_footnotes(
            self.content,
            self.flavor,
            self.source_file.clone(),
            None,
            Some(parsed),
            masked,
        );
        finish(structure)
    }

    /// Mask Kramdown extensions for paragraph selection. Use the resolved
    /// line flags so example tags in code and HTML comments stay literal.
    pub(crate) fn kramdown_reflow_input(content: &'a str) -> (String, Vec<bool>) {
        let (structure, _) = Self::prepare_native_structure(content, MarkdownFlavor::Kramdown, None, None, None);
        let extensions: Vec<_> = structure
            .lines
            .iter()
            .map(|line| line.in_kramdown_extension_block)
            .collect();
        let masked = line_computation::mask_kramdown_extension_lines(content, &structure.line_offsets, &extensions);
        (masked, extensions)
    }

    pub(crate) fn prepare_native_structure(
        content: &'a str,
        flavor: MarkdownFlavor,
        source_file: Option<PathBuf>,
        handoff: Option<document_parser::handoff::OwnedParsedDocument>,
        proof_parsed: Option<document_parser::ParsedDocument<'a>>,
    ) -> (
        NativePreparedStructure<'a>,
        impl FnOnce(NativePreparedStructure<'a>) -> Self,
    ) {
        Self::prepare_with_footnotes(content, flavor, source_file, handoff, proof_parsed, content)
    }

    fn prepare_with_footnotes(
        content: &'a str,
        flavor: MarkdownFlavor,
        source_file: Option<PathBuf>,
        handoff: Option<document_parser::handoff::OwnedParsedDocument>,
        proof_parsed: Option<document_parser::ParsedDocument<'a>>,
        footnote_input: &str,
    ) -> (
        NativePreparedStructure<'a>,
        impl FnOnce(NativePreparedStructure<'a>) -> Self,
    ) {
        #[cfg(not(target_arch = "wasm32"))]
        let profile = std::env::var("RUMDL_PROFILE_QUADRATIC").is_ok();

        let line_computation::SourceLayout {
            offsets: line_offsets,
            lines: content_lines,
            frequency: char_frequency,
            candidates: line_candidates,
        } = profile_section!(
            "Source lines & markers",
            profile,
            line_computation::source_layout(content)
        );

        // Complete proof facts take precedence over a guard handoff. Both
        // must address these exact bytes, even for internal release callers.
        let proof_parsed = proof_parsed.filter(|parsed| parsed.matches_source(content));
        let handoff = handoff.filter(|document| document.matches(content));

        // Code structure, links and compatible line facts share one parse.
        // Links are resolved against line classifications later in construction.
        let (parsed, obsidian_fence_input) = profile_section!("Shared Markdown parse", profile, {
            let parsed = proof_parsed.unwrap_or_else(|| {
                handoff.map_or_else(
                    || document_parser::ParsedDocument::parse(content, &line_offsets),
                    |document| document.into_document(content),
                )
            });
            if flavor == MarkdownFlavor::Obsidian {
                parsed.resolve_obsidian_fences(content, &line_offsets)
            } else {
                (parsed, None)
            }
        });
        // The body of a Hugo `highlight` shortcode is code, whatever the parser
        // read in it, so the facts come from a reading that has the bodies masked.
        let (parsed, highlights) = profile_section!(
            "Highlight shortcodes",
            profile,
            parsed.resolve_highlights(
                content,
                obsidian_fence_input.as_deref().unwrap_or(footnote_input),
                &line_offsets
            )
        );
        let highlight_bodies = crate::utils::shortcode_utils::highlight_body_lines(content, &highlights);
        let footnote_input = if highlights.is_empty() {
            Cow::Borrowed(footnote_input)
        } else {
            Cow::Owned(crate::utils::shortcode_utils::mask_highlight_bodies(
                footnote_input,
                &highlights,
            ))
        };
        let (highlight_breaks, highlight_spans) =
            crate::utils::shortcode_utils::split_highlight_bodies(content, &highlights);
        let mut highlight_ends: Vec<usize> = highlight_breaks.iter().map(|&(_, end)| end).collect();
        highlight_ends.sort_unstable();
        let highlight_mask = (!highlights.is_empty())
            .then(|| crate::utils::shortcode_utils::mask_highlight_bodies(content, &highlights));
        // Every pass that looks for syntax reads these, so that a delimiter in a
        // highlighted body opens and closes nothing outside it.
        let scanned = highlight_mask.as_deref().unwrap_or(content);
        let scanned_lines = highlight_mask.as_deref().map_or(Cow::Borrowed(&content_lines), |mask| {
            Cow::Owned(lines_at(mask, &line_offsets, &content_lines))
        });
        // A pass that keeps the text it finds reads this one. A shortcode on one line
        // is part of the heading around it, and a rule rewrites that heading from the
        // kept text. A body over several lines is code lines only, which nothing keeps.
        let text_mask = (!highlight_bodies.is_empty())
            .then(|| crate::utils::shortcode_utils::mask_multiline_highlight_bodies(content, &highlights));
        let text_lines = text_mask.as_deref().map_or(Cow::Borrowed(&content_lines), |mask| {
            Cow::Owned(lines_at(mask, &line_offsets, &content_lines))
        });
        let document_parser::ParsedDocument {
            front_matter_end,
            structure: parse_result,

            has_math: parser_has_math,

            parser_blocks,
            pending_links,
            pending_lines,
            text_start_lines,
            definitions: parser_definitions,
        } = parsed;
        let body_start = line_offsets.get(front_matter_end).copied().unwrap_or(content.len());
        let mut code_blocks = parse_result.code_blocks;
        let parser_code_blocks = code_blocks.clone();
        let mut table_ranges = parse_result.table_ranges;
        let top_level_blocks = parse_result.top_level_blocks;
        let rejected_definition_ranges = parse_result.rejected_definition_ranges;
        let mut list_items = parse_result.list_items;
        let mut code_span_ranges = parse_result.code_spans;
        let mut mdx_context = if flavor == MarkdownFlavor::MDX {
            mdx::MdxContext::parse(content, body_start)
        } else {
            None
        };
        // Native MDX sees fenced code in JSX children where CommonMark sees
        // raw HTML. Establish code ownership before classifying comments and
        // containers, so all of the byte ranges and per-fence metadata agree.
        let mut code_block_details = if let Some(mdx) = &mut mdx_context {
            code_blocks.clone_from(&mdx.code_blocks);
            code_span_ranges.clone_from(&mdx.code_spans);
            mdx.take_code_block_details(content, parse_result.code_block_details)
        } else {
            parse_result.code_block_details
        };
        if !highlight_bodies.is_empty() {
            crate::utils::shortcode_utils::own_code_ranges(&mut code_blocks, &highlight_bodies);
            code_block_details.retain_mut(|detail| {
                let body = highlight_bodies.partition_point(|&(_, end)| end <= detail.start);
                if let Some(&(start, end)) = highlight_bodies.get(body)
                    && start <= detail.start
                {
                    detail.start = crate::utils::shortcode_utils::code_start_after_highlight(content, end, detail.end);
                }
                detail.start < detail.end
            });
        }
        let strong_spans = parse_result.strong_spans;
        let list_start_values = parse_result.list_start_values;
        let html_blocks = parse_result.html_blocks;
        let definition_lists = DefinitionListLines::new(
            &line_offsets,
            &parse_result.definition_items,
            &parse_result.definition_terms,
            &parse_result.definition_texts,
        );

        // Container structure the parser cannot see. Computed from the line text
        // and the fenced code blocks, which a container never turns into
        // anything else, so it is available here, before the line info it
        // corrects.
        let mut in_fenced_code = scratch::LineFlags::new(content_lines.len());
        for detail in code_block_details.iter().filter(|detail| detail.is_fenced) {
            let start_line = line_offsets
                .partition_point(|&offset| offset <= detail.start)
                .saturating_sub(1);
            let end_line = line_offsets.partition_point(|&offset| offset < detail.end);
            for flag in in_fenced_code.iter_mut().take(end_line).skip(start_line) {
                *flag = true;
            }
        }
        // Where a tag cannot open or close a `markdown` element. Comments are scanned
        // without the container exemption here (the containers are what is being
        // computed), so a comment written in a container's indented body is not
        // seen as one; its tags are read as tags, as they always were.
        let tag_hiding = if crate::utils::mkdocs_html_markdown::mentions_markdown(scanned) {
            let comment_code_ranges: Vec<(usize, usize)> = code_block_details
                .iter()
                .map(|detail| (detail.start, detail.end))
                .chain(mdx_context.iter().flat_map(mdx::MdxContext::javascript_ranges))
                .collect();
            let comments = crate::utils::skip_context::scan_html_comments(
                scanned,
                &code_span_ranges,
                &comment_code_ranges,
                body_start,
            )
            .ranges;
            let comments: Vec<(usize, usize)> = comments.iter().map(|range| (range.start, range.end)).collect();
            let indented: Vec<(usize, usize)> = code_block_details
                .iter()
                .filter(|detail| !detail.is_fenced)
                .map(|detail| (detail.start, detail.end))
                .collect();
            // The range holding `at`, found by binary search over sorted ranges.
            let containing = |ranges: &[(usize, usize)], at: usize| {
                let idx = ranges.partition_point(|&(start, _)| start <= at);
                idx.checked_sub(1).map(|i| ranges[i]).filter(|&(_, end)| at < end)
            };
            let mut text_resume: Vec<Option<usize>> = vec![None; content_lines.len()];
            let mut outside_elements = vec![false; content_lines.len()];
            for (i, line) in scanned_lines.iter().enumerate() {
                // Front matter is metadata: a tag written in it opens nothing.
                if i < front_matter_end {
                    text_resume[i] = Some(line.len());
                    continue;
                }
                let at = line_offsets[i] + (line.len() - line.trim_start().len());
                if let Some((_, text_end)) = containing(&comments, at) {
                    text_resume[i] = Some(text_end.min(line_offsets[i] + line.len()) - line_offsets[i]);
                } else if let Some((_, text_end)) = containing(&code_span_ranges, at) {
                    // What follows a code span's end is inline text of the same
                    // paragraph, where an opening tag is inline HTML and not a block
                    // start. A closing tag still ends the element it closes.
                    let column = text_end.min(line_offsets[i] + line.len()) - line_offsets[i];
                    let closes = line
                        .get(column..)
                        .is_some_and(|rest| rest.trim_start().starts_with("</"));
                    text_resume[i] = Some(if closes { column } else { line.len() });
                }
                outside_elements[i] = containing(&indented, at).is_some();
            }
            flavor_detection::TagHiding {
                text_resume,
                outside_elements,
            }
        } else {
            flavor_detection::TagHiding {
                text_resume: Vec::new(),
                outside_elements: Vec::new(),
            }
        };
        let containers = profile_section!(
            "Container lines",
            profile,
            flavor_detection::detect_container_lines(
                &without_front_matter(&scanned_lines, front_matter_end),
                &in_fenced_code,
                &tag_hiding,
                flavor
            )
        );

        // Pre-compute HTML comment ranges ONCE for all operations.
        // Code-span and code-block ranges are passed so `<!--`/`-->` inside code
        // are treated as literal text, not comment delimiters that could pair
        // across code regions on different lines. An indented block over
        // container content is the parser reading a MkDocs admonition or a
        // `<div markdown>` body as code, and a comment written there is a real
        // comment, so only the parts of such a block that a fence really does
        // hold as code are kept.
        let comment_code_block_ranges: Vec<(usize, usize)> = code_block_details
            .iter()
            .flat_map(|detail| {
                if detail.is_fenced {
                    return vec![(detail.start, detail.end)];
                }
                let start_line = line_offsets
                    .partition_point(|&offset| offset <= detail.start)
                    .saturating_sub(1);
                let end_line = line_offsets.partition_point(|&offset| offset < detail.end);
                containers
                    .code_line_spans_in(start_line..end_line)
                    .into_iter()
                    .map(|span| {
                        let start = line_offsets[span.start].max(detail.start);
                        let end = line_offsets
                            .get(span.end)
                            .copied()
                            .unwrap_or(content.len())
                            .min(detail.end);
                        (start, end)
                    })
                    .collect()
            })
            .chain(mdx_context.iter().flat_map(mdx::MdxContext::javascript_ranges))
            .collect();
        // Literal examples in Obsidian comments can contain HTML delimiters
        // even when the comment cuts a fence short.
        let comment_code_block_ranges = if flavor == MarkdownFlavor::Obsidian {
            parser_code_blocks.as_slice()
        } else {
            comment_code_block_ranges.as_slice()
        };
        // Start after front matter so a comment-shaped YAML value cannot pair
        // with a delimiter in the Markdown body.
        let html_comment_scan = profile_section!(
            "HTML comment ranges",
            profile,
            crate::utils::skip_context::scan_html_comments(
                scanned,
                &code_span_ranges,
                comment_code_block_ranges,
                body_start
            )
        );
        let mut html_comment_ranges = html_comment_scan.ranges;
        let unterminated_html_comment = html_comment_scan.unterminated;

        // Pre-compute autodoc block ranges (avoids O(n^2) scaling)
        // Detected for all flavors except AzureDevOps, where `:::` denotes code fences
        // rather than autodoc directives.
        let autodoc_ranges = profile_section!("Autodoc block ranges", profile, {
            if flavor.supports_colon_code_fences() || flavor.supports_myst_directives() || !scanned.contains(":::") {
                Vec::new()
            } else {
                crate::utils::mkdocstrings_refs::autodoc_block_ranges_in_lines(&scanned_lines, flavor)
            }
        });

        // Pre-compute Pandoc/Quarto div block ranges for Pandoc-compatible flavors
        let pandoc_div_ranges = profile_section!("Pandoc div ranges", profile, {
            if flavor.is_pandoc_compatible() {
                crate::utils::pandoc::detect_div_block_ranges(scanned)
            } else {
                Vec::new()
            }
        });

        // Pre-compute PyMdown Blocks ranges for MkDocs flavor (/// ... ///)
        let (pymdown_block_ranges, pymdown_fenced_ranges) = profile_section!("PyMdown block ranges", profile, {
            if flavor == MarkdownFlavor::MkDocs {
                // Front matter is metadata: neither a marker nor a tag in it
                // reaches the renderer.
                let blocks = crate::utils::pymdown_blocks::detect_blocks(&scanned[body_start..]);
                // Literal text that looks like a block is left alone like one.
                let mut ranges = blocks.protected_ranges();
                let mut fenced_ranges = blocks.fenced_ranges;
                for range in ranges.iter_mut().chain(&mut fenced_ranges) {
                    range.start += body_start;
                    range.end += body_start;
                }
                (ranges, fenced_ranges)
            } else {
                (Vec::new(), Vec::new())
            }
        });

        // Pre-compute line information AND emphasis spans (without headings/blockquotes yet)
        // Emphasis spans share the same analysis as list detection.
        let skip_ranges = SkipByteRanges {
            front_matter_end,
            html_comment_ranges: &html_comment_ranges,
            autodoc_ranges: &autodoc_ranges,
            pandoc_div_ranges: &pandoc_div_ranges,
            pymdown_block_ranges: &pymdown_block_ranges,
        };
        let (mut lines, emphasis_spans) = profile_section!(
            "Basic line info",
            profile,
            line_computation::compute_basic_line_info(
                content,
                scanned,
                &scanned_lines,
                &line_offsets,
                &code_blocks,
                flavor,
                &skip_ranges,
                pending_lines,
            )
        );

        // Detect HTML blocks BEFORE heading detection
        profile_section!(
            "HTML blocks",
            profile,
            heading_detection::detect_html_blocks(scanned, &mut lines, &html_blocks)
        );

        // Detect ESM import/export blocks in MDX files BEFORE heading detection
        profile_section!(
            "ESM blocks",
            profile,
            flavor_detection::detect_esm_blocks(scanned, &mut lines, flavor)
        );

        // Detect JSX component blocks in MDX files (e.g. <Tabs>...</Tabs>)
        profile_section!(
            "JSX block detection",
            profile,
            flavor_detection::detect_jsx_blocks(scanned, &mut lines, flavor, &code_span_ranges)
        );

        // Detect JSX expressions and MDX comments in MDX files
        let (jsx_expression_ranges, mdx_comment_ranges) = profile_section!(
            "JSX/MDX detection",
            profile,
            flavor_detection::detect_jsx_and_mdx_comments(scanned, &mut lines, flavor, &code_blocks, body_start)
        );

        // Detect `<div markdown>`-style HTML blocks (grid cards, etc.) regardless of flavor.
        // The `markdown` attribute is an explicit, author-supplied signal; recognizing it
        // in all flavors keeps `rumdl fmt` from mangling Material grid cards when the
        // MkDocs flavor isn't active.
        profile_section!(
            "Markdown-in-HTML blocks",
            profile,
            flavor_detection::detect_markdown_html_blocks(&mut lines, &containers)
        );

        let mdx_esm_ranges = mdx_context.as_ref().map_or_else(Vec::new, |mdx| mdx.esm.clone());
        let mdx_parsed = mdx_context.is_some();
        let (jsx_expression_ranges, mdx_comment_ranges) = if let Some(mdx) = &mdx_context {
            mdx.apply_lines(content, &mut lines, &parser_code_blocks);
            (mdx.expressions.clone(), mdx.comments.clone())
        } else {
            (jsx_expression_ranges, mdx_comment_ranges)
        };

        // Outside Pandoc and Quarto a `:::` line is paragraph text, and a code
        // span running across its line break proves the line is part of the
        // paragraph that span is in, not a fence of its own. A span never runs
        // into one from the line before, since the parser reads a `:::` line
        // after paragraph text as a definition. In Pandoc and Quarto the fence
        // ends the paragraph, so a code span the CommonMark parser runs across
        // it does not exist there and the line stays a fence.
        if !flavor.is_pandoc_compatible() {
            // Code spans are non-overlapping and source-ordered, as are the
            // marker lines. Each span therefore needs to be visited only once.
            let mut spans = code_span_ranges.iter().peekable();
            for (line, &offset) in lines.iter_mut().zip(&line_offsets) {
                if line.is_div_marker {
                    let end = offset + content[offset..].find('\n').unwrap_or(content.len() - offset);
                    while spans.peek().is_some_and(|&&(_, stop)| stop <= end) {
                        spans.next();
                    }
                    line.is_div_marker = spans.peek().is_none_or(|&&(start, _)| start >= end);
                }
            }
        }

        // Lines whose inline structure rumdl and its parse disagree on (see
        // `in_colon_definition`). In Pandoc and Quarto a `:::` line is a
        // fence, which ends the paragraph before it just as the parser's
        // definition does, so the two agree there.
        let mut colon_definition_lines: Vec<(usize, usize)> = Vec::new();
        let line_of = |byte: usize| line_offsets.partition_point(|&offset| offset <= byte).max(1);
        for detail in &parse_result.colon_definitions {
            let definition_line = line_of(detail.definition_start);
            if flavor.is_pandoc_compatible() && lines[definition_line - 1].is_div_marker {
                continue;
            }
            let (start_line, end_line) = (
                line_of(detail.start),
                line_of(detail.end.saturating_sub(1).max(detail.start)),
            );
            match colon_definition_lines.last_mut() {
                Some(last) if start_line <= last.1 => last.1 = last.1.max(end_line),
                _ => colon_definition_lines.push((start_line, end_line)),
            }
        }

        // Detect MkDocs-specific constructs (admonitions, tabs, definition lists)
        profile_section!(
            "MkDocs constructs",
            profile,
            flavor_detection::detect_mkdocs_line_info(&scanned_lines, &mut lines, flavor, &containers)
        );

        // Detect footnote definitions and correct false code block detection.
        // With ENABLE_FOOTNOTES, pulldown-cmark correctly parses multi-line
        // footnotes, but the code block detector may still mark 4-space-indented
        // footnote continuation lines as indented code blocks.

        let mut footnote_definition_labels = Vec::new();
        let mut footnote_definition_starts = Vec::new();
        let mut footnote_lines = Vec::new();
        // A literal footnote example can contain the marker without defining
        // anything. Obsidian fence repair can give the block parser a different
        // view of the body, so its absence check cannot be shared in that case.
        if obsidian_fence_input.is_some()
            || parser_blocks
                .as_ref()
                .is_none_or(|blocks| blocks.has_footnote_definition)
        {
            profile_section!(
                "Footnote definitions",
                profile,
                detect_footnote_definitions(
                    crate::utils::parser_options::MarkdownBody::new(&footnote_input, &line_offsets, front_matter_end),
                    flavor,
                    &mut lines,
                    &line_offsets,
                    &mut footnote_definition_labels,
                    &mut footnote_definition_starts,
                    &mut footnote_lines
                )
            );
        }

        // The passes above take indented text in a container for prose. What a
        // `highlight` shortcode holds there is still code.
        mark_code_lines(&mut lines, &line_offsets, &highlight_bodies);

        // Where a fence of SuperFences goes on below the CommonMark one, what looks
        // like a PyMdown block is a sample. It is left alone like a block.
        for range in &pymdown_fenced_ranges {
            let first = line_offsets.partition_point(|&offset| offset < range.start);
            let last = line_offsets.partition_point(|&offset| offset < range.end);
            for line in lines.iter_mut().take(last).skip(first) {
                line.in_pymdown_block |= !line.in_code_block;
            }
        }

        // Filter code_blocks to remove false positives from footnote continuation content.
        // Same pattern as MkDocs/JSX corrections below.
        {
            let mut new_code_blocks = Vec::with_capacity(code_blocks.len());
            for &(start, end) in &code_blocks {
                let start_line = line_offsets
                    .partition_point(|&offset| offset <= start)
                    .saturating_sub(1);
                let end_line = line_offsets.partition_point(|&offset| offset < end).min(lines.len());

                let mut sub_start: Option<usize> = None;
                for (i, &offset) in line_offsets[start_line..end_line]
                    .iter()
                    .enumerate()
                    .map(|(j, o)| (j + start_line, o))
                {
                    let is_real_code = lines.get(i).is_some_and(|info| info.in_code_block);
                    if is_real_code && sub_start.is_none() {
                        let byte_start = if i == start_line { start } else { offset };
                        sub_start = Some(byte_start);
                    } else if !is_real_code && sub_start.is_some() {
                        new_code_blocks.push((sub_start.unwrap(), offset));
                        sub_start = None;
                    }
                }
                if let Some(s) = sub_start {
                    new_code_blocks.push((s, end));
                }
            }
            code_blocks = new_code_blocks;
        }

        // Filter code_blocks to remove false positives from MkDocs admonition/tab content
        // and `<div markdown>` HTML blocks (grid cards).
        // pulldown-cmark treats 4-space-indented content as indented code blocks, but inside
        // these containers this is regular markdown content. detect_mkdocs_line_info and
        // detect_markdown_html_blocks already corrected LineInfo.in_code_block for these lines,
        // but the code_blocks byte ranges are still stale. We split ranges rather than using
        // all-or-nothing removal, so fenced code blocks within the containers are preserved.
        let has_markdown_html = lines.iter().any(|l| l.in_mkdocs_html_markdown);
        if flavor == MarkdownFlavor::MkDocs || has_markdown_html {
            let mut new_code_blocks = Vec::with_capacity(code_blocks.len());
            for &(start, end) in &code_blocks {
                let start_line = line_offsets
                    .partition_point(|&offset| offset <= start)
                    .saturating_sub(1);
                let end_line = line_offsets.partition_point(|&offset| offset < end).min(lines.len());

                // Walk lines in this range, collecting sub-ranges where in_code_block is true
                let mut sub_start: Option<usize> = None;
                for (i, &offset) in line_offsets[start_line..end_line]
                    .iter()
                    .enumerate()
                    .map(|(j, o)| (j + start_line, o))
                {
                    let is_real_code = lines.get(i).is_some_and(|info| info.in_code_block);
                    if is_real_code && sub_start.is_none() {
                        let byte_start = if i == start_line { start } else { offset };
                        sub_start = Some(byte_start);
                    } else if !is_real_code && sub_start.is_some() {
                        new_code_blocks.push((sub_start.unwrap(), offset));
                        sub_start = None;
                    }
                }
                if let Some(s) = sub_start {
                    new_code_blocks.push((s, end));
                }
            }
            code_blocks = new_code_blocks;
        }

        // JSX recovery also needs to reflect its line corrections in the code
        // ranges. The native parse already has the exact ranges.
        if flavor.supports_jsx() && mdx_context.is_none() {
            let mut new_code_blocks = Vec::with_capacity(code_blocks.len());
            for &(start, end) in &code_blocks {
                let start_line = line_offsets
                    .partition_point(|&offset| offset <= start)
                    .saturating_sub(1);
                let end_line = line_offsets.partition_point(|&offset| offset < end).min(lines.len());

                let mut sub_start: Option<usize> = None;
                for (i, &offset) in line_offsets[start_line..end_line]
                    .iter()
                    .enumerate()
                    .map(|(j, o)| (j + start_line, o))
                {
                    let is_real_code = lines.get(i).is_some_and(|info| info.in_code_block);
                    if is_real_code && sub_start.is_none() {
                        let byte_start = if i == start_line { start } else { offset };
                        sub_start = Some(byte_start);
                    } else if !is_real_code && sub_start.is_some() {
                        new_code_blocks.push((sub_start.unwrap(), offset));
                        sub_start = None;
                    }
                }
                if let Some(s) = sub_start {
                    new_code_blocks.push((s, end));
                }
            }
            code_blocks = new_code_blocks;

            // Add byte ranges for fenced code blocks nested inside a JSX component.
            // pulldown-cmark classifies the whole component as one HTML block and
            // emits no code-block range for the fence, so the split loop above
            // (which can only narrow existing ranges) never adds it. Derive the
            // ranges from the per-line in_code_block flags detect_jsx_blocks set,
            // so byte-range consumers (e.g. MD011, MD044) skip the fence content.
            let mut jsx_fence_ranges: Vec<(usize, usize)> = Vec::new();
            let mut run: Option<(usize, usize)> = None;
            for line in &lines {
                if line.in_jsx_block && line.in_code_block {
                    let line_end = line.byte_offset + line.byte_len;
                    match &mut run {
                        Some((_, end)) => *end = line_end,
                        None => run = Some((line.byte_offset, line_end)),
                    }
                } else if let Some(r) = run.take() {
                    jsx_fence_ranges.push(r);
                }
            }
            if let Some(r) = run.take() {
                jsx_fence_ranges.push(r);
            }
            if !jsx_fence_ranges.is_empty() {
                code_blocks.extend(jsx_fence_ranges);
                code_blocks.sort_by_key(|&(start, _)| start);
            }
        }

        // Detect Azure DevOps colon code fences and extend code_blocks so that
        // all byte-range consumers correctly skip their content.
        let colon_fence_details = profile_section!(
            "Azure colon fence detection",
            profile,
            flavor_detection::detect_azure_colon_fences(scanned, &mut lines, flavor)
        );
        let mut colon_fence_body_details = Vec::new();
        if !colon_fence_details.is_empty() {
            code_blocks.extend(colon_fence_details.iter().map(|fence| (fence.start, fence.end)));
            code_blocks.sort_by_key(|&(start, _)| start);
            // The parser reads the body as Markdown. A block it found there is text
            // of the colon fence, not a block that a rule can report or rewrite.
            footnote_definition_starts.retain(|&index| !in_details(&colon_fence_details, line_offsets[index]));
            (colon_fence_body_details, code_block_details) = code_block_details
                .into_iter()
                .partition(|block| in_details(&colon_fence_details, block.start));
        }

        // Detect MyST colon directives (:::{name} ... :::) — these are structural
        // containers, NOT code blocks. Content inside is linted as markdown.
        let mut myst_target_exclusions = Vec::new();
        let myst_directive_ranges = profile_section!(
            "MyST colon directives",
            profile,
            flavor_detection::detect_myst_colon_directives(scanned, &mut lines, flavor, &mut myst_target_exclusions)
        );
        // A sample in one of these directives defines no footnote.
        if !footnote_definition_starts.is_empty() && !myst_target_exclusions.is_empty() {
            let mut opaque = myst_target_exclusions.clone();
            opaque.sort_unstable();
            let mut opaque = opaque.into_iter().peekable();
            let mut opaque_end = 0;
            footnote_definition_starts.retain(|&index| {
                let offset = line_offsets[index];
                while let Some((_, end)) = opaque.next_if(|&(start, _)| start <= offset) {
                    opaque_end = opaque_end.max(end);
                }
                offset >= opaque_end
            });
        }

        // Detect MyST % comments
        let myst_comment_ranges = profile_section!(
            "MyST comments",
            profile,
            flavor_detection::detect_myst_comments(scanned, &mut lines, flavor)
        );

        // Detect MyST backtick directives (```{name}) and clear in_code_block for
        // content-bearing directives so their body is linted as markdown.
        let myst_bodies = profile_section!(
            "MyST backtick directives",
            profile,
            flavor_detection::detect_myst_backtick_directives(
                scanned,
                &mut lines,
                flavor,
                &code_block_details,
                &line_offsets,
                &mut myst_target_exclusions,
                &mut footnote_definition_starts
            )
        );
        footnote_definition_starts.sort_unstable();

        // Filter code_blocks to remove false positives from MyST content-bearing directives.
        // Same pattern as MkDocs admonition filtering.
        if flavor.supports_myst_directives() {
            let mut new_code_blocks = Vec::with_capacity(code_blocks.len());
            for &(start, end) in &code_blocks {
                let start_line = line_offsets
                    .partition_point(|&offset| offset <= start)
                    .saturating_sub(1);
                let end_line = line_offsets.partition_point(|&offset| offset < end).min(lines.len());

                let mut sub_start: Option<usize> = None;
                for (i, &offset) in line_offsets[start_line..end_line]
                    .iter()
                    .enumerate()
                    .map(|(j, o)| (j + start_line, o))
                {
                    let is_real_code = lines.get(i).is_some_and(|info| info.in_code_block);
                    if is_real_code && sub_start.is_none() {
                        let byte_start = if i == start_line { start } else { offset };
                        sub_start = Some(byte_start);
                    } else if !is_real_code && sub_start.is_some() {
                        new_code_blocks.push((sub_start.unwrap(), offset));
                        sub_start = None;
                    }
                }
                if let Some(s) = sub_start {
                    new_code_blocks.push((s, end));
                }
            }
            code_blocks = new_code_blocks;
        }

        // Detect kramdown constructs (extension blocks, IALs, ALDs) in kramdown flavor
        profile_section!(
            "Kramdown constructs",
            profile,
            flavor_detection::detect_kramdown_line_info(scanned, &mut lines, flavor)
        );

        // Layer 1: Sanitize content-derived fields inside kramdown extension blocks
        // so downstream heading detection and collection builders never see them.
        // This must run BEFORE detect_headings_and_blockquotes to prevent headings
        // from being populated inside extension blocks.
        for line in &mut lines {
            if line.in_kramdown_extension_block {
                line.list_item = None;
                line.is_horizontal_rule = false;
                line.blockquote = None;
                line.is_kramdown_block_ial = false;
            }
        }

        // Detect Obsidian comments (%%...%%) in Obsidian flavor
        let obsidian_comment_scan = profile_section!(
            "Obsidian comments",
            profile,
            flavor_detection::detect_obsidian_comments(
                scanned,
                &mut lines,
                flavor,
                &code_span_ranges,
                &html_comment_ranges,
                body_start
            )
        );
        let mut obsidian_comment_ranges = obsidian_comment_scan.ranges;
        let mut unterminated_obsidian_comment = obsidian_comment_scan.unterminated;

        // An Obsidian comment hides the text it wraps, so a `<!--` inside one is
        // not a comment opener. The HTML scan cannot know that yet - detecting
        // Obsidian comments needs its ranges - so the opener it reported is
        // re-resolved here, now that the comments that hide it are known.
        let unterminated_html_comment = crate::utils::skip_context::unterminated_html_comment_outside(
            unterminated_html_comment,
            &obsidian_comment_ranges,
            scanned,
            &code_span_ranges,
            comment_code_block_ranges,
            body_start,
        );

        // An unclosed `<!--` that opens an HTML block comments out the rest of
        // that block, so the text below it is not content any rule should judge.
        // Without this the block-structure rules and the comment-aware rules
        // disagree about the same lines: the parser reports no list inside the
        // block, while a bare URL there is still flagged.
        //
        // The opener stays reported either way. This governs what the rest of
        // the linter sees, not whether the missing closer is raised.
        //
        // It waits for the re-resolution above because an opener a `%%` pair
        // hides is not an opener, and giving that one a range would hide the
        // rest of the note from every rule.
        if let Some(range) = unterminated_html_comment.and_then(|opener| {
            crate::utils::skip_context::unterminated_comment_range(opener, &html_blocks)
                .or_else(|| container_comment_range(opener, &containers, &lines, scanned))
        }) {
            // Every complete comment starts before the unclosed opener, so this
            // keeps the ranges sorted for the binary searches over them.
            html_comment_ranges.push(range);

            // The line flags are computed before the Obsidian comments are
            // known, so they predate this range. Recomputing them through the
            // same helper keeps `is_in_html_comment` and the per-line flag
            // answering alike, which is the agreement this range exists to
            // create.
            for line in &mut lines {
                let text = line.content(content);
                let content_start = line.byte_offset + line.indent;
                let content_end = line.byte_offset + text.trim_end().len();
                line.in_html_comment = crate::utils::skip_context::is_line_entirely_in_sorted_html_comment(
                    &html_comment_ranges,
                    content_start,
                    content_end,
                );
                line.in_obsidian_comment = false;
            }

            // The `%%` delimiters the block covers are comment text, so a
            // delimiter below the block opens a comment rather than closing the
            // one those appeared to open. Only a rescan pairs them correctly;
            // dropping the ranges that start inside the block would leave the
            // delimiter below it paired with nothing and unreported.
            //
            // This is the mirror of the re-resolution above, and it needs no
            // second round: the block starts at or after the opener, so the
            // pairing before the opener is what it already was, and the opener
            // resolved against it cannot change.
            let obsidian_rescan = flavor_detection::detect_obsidian_comments(
                scanned,
                &mut lines,
                flavor,
                &code_span_ranges,
                &html_comment_ranges,
                body_start,
            );
            obsidian_comment_ranges = obsidian_rescan.ranges;
            unterminated_obsidian_comment = obsidian_rescan.unterminated;
        }

        // Keep literal examples protected from prose rules without
        // exposing their markers as editable Markdown.
        if !obsidian_comment_ranges.is_empty() {
            code_block_details.retain(|block| !Self::binary_search_ranges(&obsidian_comment_ranges, block.start));
            // A visible header may begin with an inline comment in its first cell.
            table_ranges.retain(|&(start, _)| {
                let header = line_offsets.partition_point(|&offset| offset <= start) - 1;
                !lines[header].in_obsidian_comment
            });

            // A marker can be hidden even when the comment ends mid-line.
            // Remove it before grouping lists or choosing a marker style.
            list_items.retain(|&(start, _, _)| !Self::binary_search_ranges(&obsidian_comment_ranges, start));
            for line in &mut lines {
                if let Some(item) = &line.list_item
                    && Self::binary_search_ranges(&obsidian_comment_ranges, line.byte_offset + item.marker_column)
                {
                    line.list_item = None;
                }
            }
        }

        // Detect MyST role syntax ({role}`content`)
        let myst_role_ranges = profile_section!(
            "MyST roles",
            profile,
            flavor_detection::detect_myst_role_ranges(scanned, &lines, flavor, &code_blocks)
        );

        // A single-line link ends at its closing delimiter, before any
        // trailing whitespace. Keep the independent reading for other views,
        // definitions, and syntax whose interpretation can change with math.
        let trailing_space_may_be_literal = line_candidates.has_signal(candidates::TRAILING_SPACE)
            && (char_frequency.lt_count != 0
                || line_candidates.has_signal(candidates::DOLLAR)
                || (char_frequency.bracket_count != 0
                    && (flavor != MarkdownFlavor::Standard
                        || highlight_mask.is_some()
                        || !parser_definitions.is_empty()
                        || pending_links.has_multiline_link())));

        // Read links, images, and link byte ranges from the shared parse.
        // Link byte ranges are needed for heading detection; links/images are finalized later
        // after code_spans are available.
        let mut pulldown_result = profile_section!(
            "Links, images & link ranges",
            profile,
            if let Some(mdx) = &mdx_context {
                pending_links.finish_mdx(mdx, &lines)
            } else {
                pending_links.finish(&lines, &code_blocks, flavor, &html_comment_ranges)
            }
        );

        heading_detection::mark_parser_html_blocks(scanned, &mut lines, &html_blocks, flavor);
        let (html_block_ranges, html_block_lines) = heading_detection::parser_html_blocks(&lines, &html_blocks, flavor);

        // MyST targets and block breaks. The HTML blocks are known only now, and a
        // line in one is raw HTML, whatever it looks like.
        profile_section!(
            "MyST targets",
            profile,
            flavor_detection::detect_myst_targets(
                scanned,
                &mut lines,
                flavor,
                &html_block_lines,
                myst_target_exclusions
            )
        );

        // Now detect headings and blockquotes
        let mdx_flow_lines = mdx_context.as_ref().map(|mdx| mdx.flow_lines(&lines));
        if let Some(flow_lines) = &mdx_flow_lines {
            debug_assert_eq!(lines.len(), flow_lines.len());
            for (line, &is_flow) in lines.iter_mut().zip(flow_lines) {
                line.is_mdx_flow = is_flow;
            }
        }
        let heading_detection::HeadingAnalysis {
            mut blockquote_headings,
            lazy_table_text,
        } = profile_section!(
            "Headings & blockquotes",
            profile,
            heading_detection::detect_headings_and_blockquotes(
                &text_lines,
                &mut lines,
                flavor,
                &html_comment_ranges,
                &html_blocks,
                &code_blocks,
                &code_span_ranges,
                &pulldown_result.link_byte_ranges,
                front_matter_end,
                mdx_flow_lines.as_deref(),
                mdx_context
                    .as_ref()
                    .map(|_| [jsx_expression_ranges.as_slice(), mdx_comment_ranges.as_slice()]),
                &highlight_ends,
            )
        );

        // Clear headings that were detected inside kramdown extension blocks
        for line in &mut lines {
            if line.in_kramdown_extension_block {
                line.heading = None;
            }
        }
        for (line, heading) in lines.iter().zip(&mut blockquote_headings) {
            if line.in_kramdown_extension_block {
                *heading = None;
            }
        }

        // A run of `-`, `*` or `_` is a thematic break only because of the block it
        // sits in, and that block is known only now: the passes above are what mark
        // an HTML comment, an HTML block, a math block, an MDX or Obsidian comment,
        // and the colon fences a flavor reads as code. The flag was computed from the
        // line text before any of them ran, so it is settled here against the answers
        // they produced, the way the kramdown sanitization above settles its own.
        //
        // Left alone deliberately: containers whose body IS markdown (Pandoc divs,
        // MkDocs admonitions and tabs, PyMdown blocks, MyST directives) render a
        // thematic break written in them.
        //
        // The parser's HTML blocks are raw HTML wherever they sit. One opened after a
        // container marker (`> <div>`, `- <div>`) is not marked `in_html_block`, so
        // that the marker's line stays visible to the rules, and its lines are
        // cleared here.
        for range in &html_block_lines {
            for line in &mut lines[range.clone()] {
                if !line.in_mkdocs_html_markdown {
                    line.is_horizontal_rule = false;
                }
            }
        }
        // The MDX tree has no indented code, so a break it reads stands wherever
        // the CommonMark reading above cleared it.
        if let Some(mdx) = &mdx_context {
            mdx.apply_thematic_breaks(content, &mut lines, &parser_code_blocks);
        }
        for line in &mut lines {
            if line.is_horizontal_rule
                && (line.in_code_block
                    || line.in_html_block
                    || line.in_html_comment
                    || line.in_math_block
                    || line.in_mdx_comment
                    || line.in_obsidian_comment)
            {
                line.is_horizontal_rule = false;
            }
        }

        // Preserve source ranges through construction. Text and character columns
        // are only materialized if a caller requests the public CodeSpan view.
        let mut inline_code_ranges = code_span_ranges.clone();

        // The document parser sees indented MkDocs bodies and the bodies of fenced
        // MyST directives as code blocks, and Markdown-enabled HTML or JSX
        // components as raw HTML.
        let mut container_targets = Vec::new();
        if flavor == MarkdownFlavor::MkDocs
            || (flavor == MarkdownFlavor::MDX && mdx_context.is_none())
            || !myst_bodies.is_empty()
        {
            let extra = profile_section!(
                "Container inline syntax",
                profile,
                element_parsers::container_inlines(flavor, scanned, &lines, &myst_bodies, &code_span_ranges)
            );
            container_targets = extra.link_targets;
            if !extra.code_spans.is_empty() {
                inline_code_ranges.extend(extra.code_spans);
                inline_code_ranges.sort_by_key(|span| span.0);
            }
        }

        // Match the previous CodeSpan end-line boundary, including an end
        // exactly at the next line's start.
        for &(start, end) in &inline_code_ranges {
            let first = lines.partition_point(|line| line.byte_offset <= start);
            let last = lines.partition_point(|line| line.byte_offset <= end);
            for line in &mut lines[first..last] {
                line.in_code_span_continuation = true;
            }
        }

        // Retain native link identity before undefined-reference fallbacks are
        // added. An empty resolved destination is still an actual link.
        let mut parsed_link_ranges = std::mem::take(&mut pulldown_result.link_byte_ranges);
        parsed_link_ranges.sort_unstable();

        let list_blocks = profile_section!("List blocks", profile, list_blocks::parse_list_blocks(content, &lines));
        let list_blocks: Vec<_> = list_blocks
            .into_iter()
            .filter(|block| {
                !lines
                    .get(block.start_line - 1)
                    .is_some_and(|line| line.in_kramdown_extension_block)
            })
            .collect();
        let template_literals = mdx_context
            .as_ref()
            .map_or_else(Vec::new, |mdx| mdx.template_literals(content));
        let inline_config = InlineConfig::from_content_with_code_blocks(
            content,
            &code_blocks,
            &directive_spans(
                &inline_code_ranges,
                &obsidian_comment_ranges,
                &highlight_spans,
                &template_literals,
            ),
        );
        let code_spans_without_math_cache = OnceLock::new();
        let structure = NativePreparedStructure {
            content,
            flavor,
            line_offsets,
            code_blocks,
            code_block_details,
            colon_fence_details,
            lines,
            list_blocks,
            html_block_lines,
            inline_code_ranges,
            code_span_ranges,
            inline_config,
            highlight_spans,
            template_literals,
            obsidian: ObsidianFenceInput {
                masked: obsidian_fence_input,
                comments: obsidian_comment_ranges,
            },
            front_matter_end,
            code_spans_without_math_cache,

            parser_has_math,
        };
        // The native source/line/list preparation has one implementation. A
        // structural reader may use it now; completing it consumes these same
        // facts, without repeating their parse or source passes.
        let finish = move |structure: NativePreparedStructure<'a>| {
            let NativePreparedStructure {
                content,
                flavor,
                line_offsets,
                code_blocks,
                code_block_details,
                colon_fence_details,
                mut lines,
                list_blocks,
                html_block_lines,
                inline_code_ranges,
                code_span_ranges,
                inline_config,
                highlight_spans,
                template_literals,
                obsidian:
                    ObsidianFenceInput {
                        comments: obsidian_comment_ranges,
                        ..
                    },
                front_matter_end,
                code_spans_without_math_cache,

                parser_has_math,
            } = structure;
            let scanned = highlight_mask.as_deref().unwrap_or(content);
            let scanned_lines = highlight_mask.as_deref().map_or(Cow::Borrowed(&content_lines), |mask| {
                Cow::Owned(lines_at(mask, &line_offsets, &content_lines))
            });
            // Finalize links and images: filter by code_spans and run regex fallbacks
            let mut parsed = profile_section!(
                "Links & images finalize",
                profile,
                link_parser::finalize_links_and_images(
                    content,
                    &lines,
                    flavor,
                    &link_parser::LinkExclusions {
                        parser_input: scanned,
                        has_link_target: line_candidates.has_signal(candidates::LINK_TARGET),
                        code_blocks: &code_blocks,
                        code_spans: &inline_code_ranges,
                        container_targets: &container_targets,
                        html_comment_ranges: &html_comment_ranges,
                        mdx: mdx_context.as_ref(),
                    },
                    pulldown_result,
                )
            );

            let mut reference_defs = profile_section!("Reference defs", profile, {
                if let Some(mdx) = &mdx_context {
                    mdx.reference_defs(content)
                } else if line_candidates.has_signal(candidates::REFERENCE_DEFINITION) {
                    link_parser::parse_reference_defs(content, scanned, &lines, flavor, &parser_definitions)
                } else {
                    Vec::new()
                }
            });

            // Both the parser and the fallback scanners can see examples in
            // comments. Filter by opener so a comment in a visible label
            // does not hide the link itself.
            if !obsidian_comment_ranges.is_empty() {
                let visible = |pos| !Self::binary_search_ranges(&obsidian_comment_ranges, pos);
                parsed.links.retain(|link| visible(link.byte_offset));
                parsed.images.retain(|image| visible(image.byte_offset));
                parsed.unresolved_links.retain(|link| visible(link.byte_offset));
                parsed.unresolved_images.retain(|image| visible(image.byte_offset));
                parsed.clipped_labels.retain(|label| visible(label.span.start));
                parsed.broken_links.retain(|link| visible(link.span.start));
                parsed.footnote_refs.retain(|reference| visible(reference.byte_offset));
                reference_defs.retain(|def| visible(def.byte_offset));
            }
            let link_parser::FinalizedLinks {
                mut clipped_labels,
                links,
                images,
                unresolved_links,
                unresolved_images,
                broken_links,
                footnote_refs,
            } = parsed;

            // A row indented four or more columns past its container's edge, under a
            // running paragraph, is text and not a table row. Only a line with a pipe
            // written that far in can be one, and most documents hold none.
            let mut lazy_text = if lines.iter().zip(scanned_lines.iter()).any(|(line, text)| {
                text.contains('|')
                    && (line.visual_indent >= 4
                        || line
                            .blockquote
                            .as_deref()
                            .is_some_and(|quote| heading_detection::prefix_may_hide_block(&quote.prefix)))
            }) {
                // MDX reads its definitions itself; the other flavors have the lines
                // where the parser found the text that follows them.
                let mut definition_lines = vec![false; if mdx_context.is_some() { lines.len() } else { 0 }];
                let definitions = if mdx_context.is_some() {
                    for definition in &reference_defs {
                        let first = line_offsets.partition_point(|&offset| offset <= definition.byte_offset);
                        let end = line_offsets
                            .partition_point(|&offset| offset < definition.byte_end.max(definition.byte_offset + 1));
                        for flag in
                            &mut definition_lines[first.saturating_sub(1).min(lines.len())..end.min(lines.len())]
                        {
                            *flag = true;
                        }
                    }
                    Some(heading_detection::Definitions::Lines(&definition_lines))
                } else {
                    text_start_lines
                        .as_deref()
                        .map(heading_detection::Definitions::TextStarts)
                };
                // The heading pass reads these same containers. Definitions can
                // change where a table's first text starts, so only that reading
                // requires its own state. Keep the pass lazy when headings did not
                // need it either.
                if reference_defs.is_empty()
                    && text_start_lines.is_none()
                    && let Some(lazy_text) = lazy_table_text
                {
                    lazy_text
                } else {
                    heading_detection::indented_text_lines(
                        &scanned_lines,
                        &lines,
                        flavor,
                        &html_blocks,
                        &code_blocks,
                        &code_span_ranges,
                        mdx_flow_lines.as_deref(),
                        mdx_context
                            .as_ref()
                            .map(|_| [jsx_expression_ranges.as_slice(), mdx_comment_ranges.as_slice()]),
                        definitions,
                    )
                }
            } else {
                Vec::new()
            };
            if flavor == MarkdownFlavor::MDG {
                // Gherkin reads a pipe row by its own indentation, which markdown would
                // take for text, so only the rows of a blockquote follow markdown.
                for (flag, line) in lazy_text.iter_mut().zip(&lines) {
                    *flag &= line.blockquote.is_some();
                }
            }

            // The parser reads the body of a MkDocs container as a paragraph's lazy
            // lines or as indented code, and a Gherkin row as paragraph text, so
            // the code spans there come from a reading without the flavor's tables.
            let flavor_row_lines: Vec<bool> = match flavor {
                _ if char_frequency.pipe_count == 0 => Vec::new(),
                MarkdownFlavor::MkDocs => lines.iter().map(LineInfo::in_mkdocs_container).collect(),
                MarkdownFlavor::MDG => scanned_lines
                    .iter()
                    .map(|line| crate::utils::mdg::is_table_row(line))
                    .collect(),
                _ => Vec::new(),
            };

            // Pre-compute table blocks for rules that need them (MD013, MD055, MD056, MD058, MD060)
            let table_blocks = profile_section!(
                "Table blocks",
                profile,
                if char_frequency.pipe_count == 0 {
                    Vec::new()
                } else {
                    let mdx_table_lines = if flavor == MarkdownFlavor::MDX {
                        crate::utils::table_utils::TableUtils::mdx_table_lines(
                            content,
                            &scanned_lines,
                            &lines,
                            &line_offsets,
                            &list_items,
                            &mdx_comment_ranges,
                            mdx_context.is_none().then_some(jsx_expression_ranges.as_slice()),
                        )
                    } else {
                        Vec::new()
                    };
                    crate::utils::table_utils::TableUtils::find_table_blocks_with_layout(
                        &scanned_lines,
                        &line_offsets,
                        &code_blocks,
                        &inline_code_ranges,
                        &html_comment_ranges,
                        &mdx_table_lines,
                        flavor,
                        &lazy_text,
                        &list_items,
                        &flavor_row_lines,
                    )
                }
            );
            let list_item_parent: Vec<Option<usize>> = {
                let mut open: Vec<usize> = Vec::new();
                list_items
                    .iter()
                    .enumerate()
                    .map(|(index, &(start, _, _))| {
                        while open.last().is_some_and(|&top| list_items[top].1 <= start) {
                            open.pop();
                        }
                        let parent = open.last().copied();
                        open.push(index);
                        parent
                    })
                    .collect()
            };
            // A `markdown="span"` element holds inline Markdown only, so pipe rows in it
            // are text, whatever a table rule would make of them. In MDX the attribute is an
            // ordinary JSX prop, so the element's content keeps its native table evidence.
            let table_blocks: Vec<_> = table_blocks
                .into_iter()
                .filter(|block| flavor == MarkdownFlavor::MDX || !lines[block.header_line].in_markdown_span)
                .filter(|block| {
                    !lines[block.header_line].in_obsidian_comment && !lines[block.delimiter_line].in_obsidian_comment
                })
                .collect();
            let table_blocks = table_confirm::confirm_table_blocks(
                table_blocks,
                &table_confirm::Evidence {
                    content,
                    lines: &lines,
                    line_offsets: &line_offsets,
                    flavor,
                    table_ranges: &table_ranges,
                    top_level_blocks: &top_level_blocks,
                    rejected_definitions: &rejected_definition_ranges,
                    list_items: &list_items,
                    list_item_parent: &list_item_parent,
                    parser_code_blocks: &parser_code_blocks,
                    native_tables: mdx_context.as_ref().map_or(&[][..], |mdx| &mdx.tables[..]),
                    html_above: std::cell::OnceCell::new(),
                    opener_body: std::cell::OnceCell::new(),
                    rejected_definition_reach: std::cell::OnceCell::new(),
                },
            );

            // Layer 2: Filter pre-computed collections to exclude items inside kramdown extension blocks.
            // Rules that iterate these collections automatically skip kramdown content.
            let mut links = links
                .into_iter()
                .filter(|link| !lines.get(link.line - 1).is_some_and(|l| l.in_kramdown_extension_block))
                .collect::<Vec<_>>();
            let mut images = images
                .into_iter()
                .filter(|img| !lines.get(img.line - 1).is_some_and(|l| l.in_kramdown_extension_block))
                .collect::<Vec<_>>();
            let mut unresolved_links = unresolved_links
                .into_iter()
                .filter(|link| !lines.get(link.line - 1).is_some_and(|l| l.in_kramdown_extension_block))
                .collect::<Vec<_>>();
            let mut unresolved_images = unresolved_images
                .into_iter()
                .filter(|img| !lines.get(img.line - 1).is_some_and(|l| l.in_kramdown_extension_block))
                .collect::<Vec<_>>();
            let broken_links = broken_links
                .into_iter()
                .filter(|bl| {
                    // BrokenLinkInfo has span but no line field; find line from byte offset
                    let line_idx = line_offsets
                        .partition_point(|&offset| offset <= bl.span.start)
                        .saturating_sub(1);
                    !lines.get(line_idx).is_some_and(|l| l.in_kramdown_extension_block)
                })
                .collect::<Vec<_>>();
            let mut footnote_refs = footnote_refs
                .into_iter()
                .filter(|fr| !lines.get(fr.line - 1).is_some_and(|l| l.in_kramdown_extension_block))
                .collect::<Vec<_>>();
            let mut reference_defs = reference_defs
                .into_iter()
                .filter(|def| !lines.get(def.line - 1).is_some_and(|l| l.in_kramdown_extension_block))
                .collect::<Vec<_>>();
            let table_blocks = table_blocks
                .into_iter()
                .filter(|block| {
                    // TableBlock.start_line is 0-indexed
                    !lines
                        .get(block.start_line)
                        .is_some_and(|l| l.in_kramdown_extension_block)
                })
                .collect::<Vec<_>>();
            let emphasis_spans = emphasis_spans
                .into_iter()
                .filter(|span| !lines.get(span.line - 1).is_some_and(|l| l.in_kramdown_extension_block))
                .collect::<Vec<_>>();

            // Mark lines covered by a list or table block so is_in_list_block /
            // is_in_table_block are O(1) reads (mirrors in_html_block) instead of
            // scanning the whole block vector on every call.
            for block in &list_blocks {
                // ListBlock line numbers are 1-indexed.
                for line_num in block.start_line..=block.end_line {
                    if let Some(li) = lines.get_mut(line_num - 1) {
                        li.in_list_block = true;
                    }
                }
            }
            for block in &table_blocks {
                // TableBlock line numbers are 0-indexed.
                for idx in block.start_line..=block.end_line {
                    if let Some(li) = lines.get_mut(idx) {
                        li.in_table_block = true;
                    }
                }
            }

            let masked_links = highlight_mask.as_deref().map(|mask| {
                let bodies = highlight_breaks.iter().chain(&highlight_spans).copied();
                link_parser::MaskedLinks::new(MaskedBodies::new(content, mask, bodies))
            });
            let mut parser_definitions = parser_definitions;
            if let Some(masked_links) = &masked_links {
                masked_links.restore_definitions(&mut parser_definitions, &mut reference_defs);
                masked_links.restore_footnotes(&mut footnote_refs);
            }

            // The definitions links may resolve to. MDX documents are read by
            // the MDX parser alone, whose definitions are all in
            // `reference_defs`.
            let definition_candidates = link_parser::definition_candidates(
                content,
                if mdx_context.is_some() {
                    Vec::new()
                } else {
                    parser_definitions
                },
                &reference_defs,
            );
            if let Some(masked_links) = &masked_links {
                masked_links.restore_links(
                    &definition_candidates,
                    &mut links,
                    &mut unresolved_links,
                    &mut images,
                    &mut unresolved_images,
                    &mut clipped_labels,
                );
            }

            // Pre-compute sorted link title byte ranges for binary search
            let link_title_ranges: Vec<(usize, usize)> = reference_defs
                .iter()
                .filter_map(|def| match (def.title_byte_start, def.title_byte_end) {
                    (Some(start), Some(end)) => Some((start, end)),
                    _ => None,
                })
                .collect();

            // Pre-compute Jinja template ranges once for all rules (eliminates O(n*m) in MD011)
            let jinja_ranges = profile_section!(
                "Jinja ranges",
                profile,
                crate::utils::jinja_utils::find_jinja_ranges(scanned)
            );

            // Pre-compute Pandoc/Quarto citation ranges for Pandoc-compatible flavors
            let citation_ranges = profile_section!("Citation ranges", profile, {
                if flavor.is_pandoc_compatible() {
                    crate::utils::pandoc::find_citation_ranges(scanned)
                } else {
                    Vec::new()
                }
            });

            // Pre-compute Pandoc inline footnote ranges for Pandoc-compatible flavors
            let inline_footnote_ranges = profile_section!("Inline footnote ranges", profile, {
                if flavor.is_pandoc_compatible() {
                    crate::utils::pandoc::detect_inline_footnote_ranges(scanned)
                } else {
                    Vec::new()
                }
            });

            // Pre-compute Pandoc implicit header reference slugs for Pandoc-compatible flavors
            let pandoc_header_slugs = profile_section!("Pandoc header slugs", profile, {
                if flavor.is_pandoc_compatible() {
                    crate::utils::pandoc::collect_pandoc_header_slugs(text_mask.as_deref().unwrap_or(content))
                } else {
                    std::collections::HashSet::new()
                }
            });

            // Pre-compute Pandoc example-list marker ranges for Pandoc-compatible flavors
            let example_list_marker_ranges = profile_section!("Example list markers", profile, {
                if flavor.is_pandoc_compatible() {
                    crate::utils::pandoc::detect_example_list_marker_ranges(scanned)
                } else {
                    Vec::new()
                }
            });

            // Pre-compute Pandoc example reference ranges for Pandoc-compatible flavors
            let example_reference_ranges = profile_section!("Example references", profile, {
                if flavor.is_pandoc_compatible() {
                    crate::utils::pandoc::detect_example_reference_ranges(scanned, &example_list_marker_ranges)
                } else {
                    Vec::new()
                }
            });

            // Pre-compute Pandoc subscript (~x~) and superscript (^x^) ranges
            let sub_super_ranges = profile_section!("Subscript/superscript ranges", profile, {
                if flavor.is_pandoc_compatible() {
                    crate::utils::pandoc::detect_subscript_superscript_ranges(scanned)
                } else {
                    Vec::new()
                }
            });

            // Pre-compute Pandoc inline code attribute ranges (`code`{.lang}) for Pandoc-compatible flavors
            let inline_code_attr_ranges = profile_section!("Inline code attribute ranges", profile, {
                if flavor.is_pandoc_compatible() {
                    crate::utils::pandoc::detect_inline_code_attr_ranges(scanned)
                } else {
                    Vec::new()
                }
            });

            // Pre-compute Pandoc bracketed span ranges ([text]{attrs}) for Pandoc-compatible flavors
            let bracketed_span_ranges = profile_section!("Bracketed span ranges", profile, {
                if flavor.is_pandoc_compatible() {
                    crate::utils::pandoc::detect_bracketed_span_ranges(scanned)
                } else {
                    Vec::new()
                }
            });

            // Pre-compute Pandoc line block ranges (| text) for Pandoc-compatible flavors
            let line_block_ranges = profile_section!("Line block ranges", profile, {
                if flavor.is_pandoc_compatible() {
                    crate::utils::pandoc::detect_line_block_ranges(scanned)
                } else {
                    Vec::new()
                }
            });

            // Pre-compute Pandoc pipe-table caption ranges (: caption) for Pandoc-compatible flavors
            let pipe_table_caption_ranges = profile_section!("Pipe-table caption ranges", profile, {
                if flavor.is_pandoc_compatible() {
                    crate::utils::pandoc::detect_pipe_table_caption_ranges(scanned)
                } else {
                    Vec::new()
                }
            });

            // Pre-compute Pandoc YAML metadata block ranges (--- ... --- or ...) for Pandoc-compatible flavors
            let pandoc_metadata_ranges = profile_section!("Pandoc metadata ranges", profile, {
                if flavor.is_pandoc_compatible() {
                    crate::utils::pandoc::detect_yaml_metadata_block_ranges(scanned)
                } else {
                    Vec::new()
                }
            });

            // Pre-compute Pandoc grid-table ranges (+---+---+) for Pandoc-compatible flavors
            let grid_table_ranges = profile_section!("Grid table ranges", profile, {
                if flavor.is_pandoc_compatible() {
                    crate::utils::pandoc::detect_grid_table_ranges(scanned)
                } else {
                    Vec::new()
                }
            });

            // Pre-compute Pandoc multi-line table ranges for Pandoc-compatible flavors
            let multi_line_table_ranges = profile_section!("Multi-line table ranges", profile, {
                if flavor.is_pandoc_compatible() {
                    crate::utils::pandoc::detect_multi_line_table_ranges(scanned)
                } else {
                    Vec::new()
                }
            });

            // Pre-compute Hugo/Quarto shortcode ranges ({{< ... >}} and {{% ... %}}).
            // They are template code, like the body of a one-line `highlight`.
            let shortcode_ranges = profile_section!("Shortcode ranges", profile, {
                crate::utils::shortcode_utils::template_ranges(content, &highlights)
            });

            let ctx = Self {
                content,

                highlight_mask,
                highlight_breaks,
                highlight_neighbors: OnceLock::new(),
                highlight_spans,
                template_literals,
                native_list_spacing_plan: OnceLock::new(),

                list_guard_parse: OnceLock::new(),
                mdx_guard_sources: Default::default(),

                parser_blocks: parser_blocks.map_or_else(OnceLock::new, OnceLock::from),

                parse_handoff: std::sync::Mutex::new(None),
                merge_conflicts: OnceLock::new(),
                content_lines,
                line_candidates,
                lexical_emphasis: OnceLock::new(),
                document_lines: OnceLock::new(),
                line_offsets,
                code_blocks,
                code_block_details,
                strong_spans,
                list_start_values,
                definition_lists,
                colon_definition_lines,
                jsx_list_items: mdx_context
                    .as_ref()
                    .map_or_else(OnceLock::new, |mdx| mdx.jsx_list_items(content, &lines).into()),
                mdx_ordered_lists: mdx_context.as_ref().map(|mdx| mdx.ordered_lists(content, &lines)),
                commonmark_ordered_lists_cache: OnceLock::new(),
                lines,
                blockquote_headings,
                document_anchors_cache: OnceLock::new(),
                link_destinations_cache: OnceLock::new(),
                html_comment_links_cache: OnceLock::new(),
                links,
                rendered_link_ends_cache: OnceLock::new(),
                parsed_link_ranges,
                images,
                clipped_labels: clipped_labels.into_boxed_slice(),
                unresolved_links,
                unresolved_images,
                broken_links,
                footnote_refs,
                reference_defs,
                footnote_definition_labels,
                footnote_definition_starts,
                footnote_lines,
                resolved_footnote_labels: OnceLock::new(),
                reference_defs_map: OnceLock::new(),
                definition_candidates,
                body_definitions: OnceLock::new(),
                mkdocs_body_columns: if flavor == MarkdownFlavor::MkDocs {
                    containers.into_mkdocs_body_columns()
                } else {
                    Vec::new()
                },
                inline_code_ranges,
                code_spans_cache: OnceLock::new(),
                source_code_spans: OnceLock::new(),
                math_spans_cache: OnceLock::new(), // Lazy-loaded on first access
                bracket_math_cache: OnceLock::new(),
                math_byte_ranges_cache: OnceLock::new(), // Lazy-loaded on first access

                parser_has_math,
                trailing_space_may_be_literal,
                code_spans_without_math_cache,
                list_blocks,
                char_frequency,
                html_tags_cache: OnceLock::new(),
                jsx_component_tags_cache: OnceLock::new(),
                source_emphasis: emphasis_spans,
                mdx_sentence_delimiters: mdx_context
                    .as_mut()
                    .map(|mdx| std::mem::take(&mut mdx.sentence_delimiters)),
                emphasis_spans_cache: OnceLock::new(),
                emphasis_by_end_cache: OnceLock::new(),
                bare_urls_cache: OnceLock::new(),
                has_mixed_list_nesting_cache: OnceLock::new(),
                html_comment_ranges,
                html_block_lines,
                html_block_ranges,
                table_blocks,
                parser_table_ranges: table_ranges,
                jinja_ranges,
                jinja_string_ranges_cache: OnceLock::new(),
                flavor,
                source_file,
                link_target_policy: None,
                invalid_utf8: None,
                jsx_expression_ranges,
                mdx_esm_ranges,
                mdx_parsed,
                mdx_comment_ranges,
                citation_ranges,
                pandoc_div_ranges,
                colon_fence_details,
                colon_fence_body_details,
                inline_footnote_ranges,
                pandoc_header_slugs,
                example_list_marker_ranges,
                example_reference_ranges,
                sub_super_ranges,
                inline_code_attr_ranges,
                bracketed_span_ranges,
                line_block_ranges,
                pipe_table_caption_ranges,
                pandoc_metadata_ranges,
                grid_table_ranges,
                multi_line_table_ranges,
                shortcode_ranges,
                link_title_ranges,
                code_span_byte_ranges: code_span_ranges,
                inline_config,
                obsidian_comment_ranges,
                unterminated_html_comment,
                unterminated_obsidian_comment,
                lazy_cont_lines_cache: OnceLock::new(),
                myst_directive_ranges,
                myst_comment_ranges,
                myst_role_ranges,
                front_matter_end,
            };
            if let Some(mdx) = mdx_context {
                let (html_tags, jsx_component_tags) = mdx.html_tags(content, &ctx.lines);
                let _ = ctx.html_tags_cache.set(Arc::new(ctx.filter_kramdown_tags(html_tags)));
                let _ = ctx
                    .jsx_component_tags_cache
                    .set(Arc::new(ctx.filter_kramdown_tags(jsx_component_tags)));
            }
            ctx
        };
        (structure, finish)
    }

    /// The 1-indexed line number where front matter ends (the closing
    /// delimiter line), or 0 when the document has no front matter.
    /// Computed once in `new()`; rules must use this instead of re-scanning
    /// the content with `FrontMatterUtils`.
    pub fn front_matter_end_line(&self) -> usize {
        self.front_matter_end
    }

    /// Binary search for whether `pos` falls inside any range in a sorted, non-overlapping
    /// slice of `(start, end)` byte ranges. O(log n) instead of O(n).
    #[inline]
    fn binary_search_ranges(ranges: &[(usize, usize)], pos: usize) -> bool {
        // Find the rightmost range whose start <= pos
        let idx = ranges.partition_point(|&(start, _)| start <= pos);
        // If idx == 0, no range starts at or before pos
        idx > 0 && pos < ranges[idx - 1].1
    }

    /// Check if a byte position is within a code span. O(log n).
    pub fn is_in_code_span_byte(&self, pos: usize) -> bool {
        Self::binary_search_ranges(&self.code_span_byte_ranges, pos)
    }

    /// Whether a byte position is within a code span as rumdl reads the
    /// document or as a reader without math does (see
    /// [`crate::utils::parser_options::code_span_ranges_without_math`]). A
    /// rewrite that keeps a code span's text as written keeps it under either
    /// reading. Without a `$` the readings agree and only rumdl's is read.
    pub fn is_in_code_span_byte_with_or_without_math(&self, pos: usize) -> bool {
        self.native_list_source().is_in_code_span_byte_with_or_without_math(pos)
    }

    /// Whether `line` begins inside a code span opened on an earlier line, under
    /// rumdl's reading of the primary spans or a reader's without math. A span
    /// opening at the first byte of the line does not count. Ask this, not
    /// [`Self::is_in_code_span_byte_with_or_without_math`] with the line's
    /// offset, which also answers yes for a line that opens its own span.
    pub fn line_starts_inside_code_span_with_or_without_math(&self, line: &LineInfo) -> bool {
        self.native_list_source()
            .line_starts_inside_code_span_with_or_without_math(line)
    }

    /// Whether the byte at `pos` is part of a code span's text under any reading
    /// of the document: the spans [`Self::code_spans`] lists (parser spans plus
    /// the MkDocs-container and MDX-JSX supplements) or the spans a reader
    /// without math finds. A rewrite that keeps a code span's text as written
    /// must leave every such byte alone.
    pub fn is_code_span_text_byte(&self, pos: usize) -> bool {
        self.is_byte_offset_in_code_span(pos) || self.is_in_code_span_byte_with_or_without_math(pos)
    }

    /// Whether the line ends with the backslash of a hard line break: the last
    /// of an odd run of backslashes written outside a code span. `line_number`
    /// is 1-indexed. A paragraph's last line ends with no break whatever it
    /// ends with; that is the caller's to know.
    pub fn line_ends_with_hard_break(&self, line_number: usize) -> bool {
        let line = &self.lines[line_number - 1];
        heading_detection::ends_with_hard_break(
            line.content(self.content),
            line.byte_offset,
            &self.code_span_byte_ranges,
        )
    }

    /// Check if `pos` is inside any link byte range. O(log n).
    pub fn is_in_link(&self, pos: usize) -> bool {
        self.link_containing(pos).is_some() || self.image_containing(pos).is_some() || self.is_in_reference_def(pos)
    }

    /// Check if `pos`` is within a bare URL
    pub fn is_in_bare_url(&self, pos: usize) -> bool {
        let bare_urls = self.bare_urls();
        // Binary search (sorted by byte_offset) for the candidate containing byte_pos
        let idx = bare_urls.partition_point(|url| url.byte_offset <= pos);
        idx > 0 && pos < bare_urls[idx - 1].byte_end
    }

    /// Get parsed inline configuration state.
    pub fn inline_config(&self) -> &InlineConfig {
        &self.inline_config
    }

    /// The code of each Hugo `highlight` shortcode on one line, sorted and disjoint.
    pub(crate) fn highlight_spans(&self) -> &[(usize, usize)] {
        &self.highlight_spans
    }

    pub(crate) fn directive_spans(&self) -> std::borrow::Cow<'_, [(usize, usize)]> {
        directive_spans(
            self.inline_code_ranges(),
            &self.obsidian_comment_ranges,
            &self.highlight_spans,
            &self.template_literals,
        )
    }

    /// Azure DevOps colon code fences (`:::lang … :::`), each with its byte range
    /// and the opener's info string. These are detected outside the CommonMark
    /// parse, so they never appear in `code_block_details`. Empty for all other
    /// flavors.
    pub fn colon_fence_details(&self) -> &[CodeBlockDetail] {
        &self.colon_fence_details
    }

    /// Code blocks the CommonMark parser found inside an Azure DevOps colon code
    /// fence. They are text of that fence, so `code_block_details` leaves them out.
    /// For a reader that needs them anyway: their info strings name the language of
    /// the lines they cover, and an editor renders them as code blocks.
    pub(crate) fn colon_fence_body_details(&self) -> &[CodeBlockDetail] {
        &self.colon_fence_body_details
    }

    /// Whether a byte position is on a line of an Azure DevOps colon code fence,
    /// its `:::` lines included.
    pub(crate) fn is_in_colon_fence(&self, pos: usize) -> bool {
        in_details(&self.colon_fence_details, pos)
    }

    /// Get pre-split content lines, avoiding repeated `content.lines().collect()` allocations.
    ///
    /// Lines are 0-indexed (line 0 corresponds to line number 1 in the document).
    pub fn raw_lines(&self) -> &[&'a str] {
        &self.content_lines
    }

    /// [`Self::raw_lines`] of [`Self::parser_input`], for a rule that finds block
    /// structure in the line text itself.
    pub(crate) fn parser_lines(&self) -> Cow<'_, [&str]> {
        self.highlight_mask
            .as_deref()
            .map_or(Cow::Borrowed(self.content_lines.as_slice()), |mask| {
                Cow::Owned(lines_at(mask, &self.line_offsets, &self.content_lines))
            })
    }

    /// Per zero-indexed line, whether Python-Markdown's HTML preprocessor keeps the
    /// line as raw HTML. This differs from CommonMark's HTML blocks: an element
    /// stays raw across blank lines until its closing tag.
    pub(crate) fn python_markdown_raw_html_lines(&self) -> Vec<bool> {
        self.raw_html_lines(crate::utils::mkdocs_html_markdown::HtmlBlockReader::PythonMarkdown)
    }

    /// Per zero-indexed line, whether kramdown's block HTML parser keeps the line
    /// raw: any element but a span-level one stays raw across blank lines until
    /// its closing tag.
    pub(crate) fn kramdown_raw_html_lines(&self) -> Vec<bool> {
        self.raw_html_lines(crate::utils::mkdocs_html_markdown::HtmlBlockReader::Kramdown)
    }

    fn raw_html_lines(&self, reader: crate::utils::mkdocs_html_markdown::HtmlBlockReader) -> Vec<bool> {
        if !self.content_lines.iter().any(|line| line.trim_start().starts_with('<')) {
            return vec![false; self.content_lines.len()];
        }
        // The lines after each fence opener, which hold no tags.
        let fenced = self
            .code_block_details
            .iter()
            .chain(&self.colon_fence_details)
            .filter(|block| block.is_fenced)
            .flat_map(|block| {
                self.line_number_at_offset(block.start)..self.line_number_at_offset(block.end.saturating_sub(1))
            })
            .collect();
        let lines = self.parser_lines();
        crate::utils::mkdocs_html_markdown::raw_block_lines(
            &without_front_matter(&lines, self.front_matter_end),
            &fenced,
            reader,
        )
    }

    /// Zero-indexed source lines that can contain the requested syntax. The
    /// index includes malformed constructs and follows `raw_lines()` exactly.
    pub(crate) fn candidate_line_indices(&self, kind: LineCandidateKind) -> &[usize] {
        self.line_candidates.lines(kind)
    }

    /// Common lexical input for emphasis rules. Span pairing and context
    /// eligibility beyond the shared block filters remain rule-specific.
    pub(crate) fn lexical_emphasis(&self) -> impl Iterator<Item = EmphasisLine<'_>> {
        self.lexical_emphasis
            .get_or_init(|| emphasis::collect(self))
            .lines(self.content)
    }

    fn document_lines(&self) -> &line_facts::DocumentLines {
        self.document_lines
            .get_or_init(|| line_facts::DocumentLines::new(&self.lines, &self.blockquote_headings))
    }

    pub(crate) fn line_context_masks(&self) -> &[LineContextMask] {
        &self.document_lines().contexts
    }

    /// Check if a rule is disabled at a specific line number (1-indexed)
    ///
    /// This method checks both persistent disable comments (<!-- rumdl-disable -->)
    /// and line-specific comments (<!-- rumdl-disable-line -->, <!-- rumdl-disable-next-line -->).
    pub fn is_rule_disabled(&self, rule_name: &str, line_number: usize) -> bool {
        self.inline_config.is_rule_disabled(rule_name, line_number)
    }

    /// Source byte ranges, including flavor-specific container code spans.
    pub(crate) fn inline_code_ranges(&self) -> &[(usize, usize)] {
        &self.inline_code_ranges
    }

    pub(crate) fn source_code_spans(&self) -> &[SourceCodeSpan] {
        self.source_code_spans.get_or_init(|| {
            element_parsers::build_code_spans_from_ranges(self.content, &self.lines, &self.inline_code_ranges)
        })
    }

    /// Materialize the public owned compatibility view on first access.
    pub fn code_spans(&self) -> Arc<Vec<CodeSpan>> {
        Arc::clone(self.code_spans_cache.get_or_init(|| {
            Arc::new(
                self.source_code_spans()
                    .iter()
                    .map(|span| span.materialize(self.content))
                    .collect(),
            )
        }))
    }

    /// Math byte ranges (`$...$` inline and `$$...$$` display), computed once and
    /// cached. Used by `is_in_math_context`; without the cache that helper
    /// rescanned the whole document on every call.
    pub fn math_byte_ranges(&self) -> &[(usize, usize)] {
        self.math_byte_ranges_cache
            .get_or_init(|| crate::utils::skip_context::math_byte_ranges(self.parser_input()))
    }

    /// Get math spans - computed lazily on first access
    pub fn math_spans(&self) -> Arc<Vec<MathSpan>> {
        Arc::clone(self.cached_math_spans())
    }

    fn cached_math_spans(&self) -> &Arc<Vec<MathSpan>> {
        self.math_spans_cache.get_or_init(|| {
            let mut spans = element_parsers::parse_math_spans(self.content, self.parser_input(), &self.lines);
            if let Some(mask) = &self.highlight_mask {
                let bodies = self.highlight_breaks.iter().chain(&self.highlight_spans).copied();
                let bodies = MaskedBodies::new(self.content, mask, bodies);
                for span in &mut spans {
                    if let Some([content]) = bodies.restore(span.byte_offset..span.byte_end, [&span.content]) {
                        span.content = content;
                    }
                }
            }
            Arc::new(spans)
        })
    }

    /// Math events are disjoint and ordered, so both endpoints are
    /// monotone. Include spans that start or end on the requested line.
    pub(crate) fn math_spans_on_line(&self, line: usize) -> &[MathSpan] {
        let spans = self.cached_math_spans();
        let first = spans.partition_point(|span| span.end_line < line);
        let count = spans[first..].partition_point(|span| span.line <= line);
        &spans[first..first + count]
    }

    /// Standalone TeX bracket display math, read only by MD013 when opted in.
    pub(crate) fn bracket_display_math_lines(&self) -> &bracket_math::BracketDisplayMathLines {
        self.bracket_math_cache.get_or_init(|| {
            bracket_math::parse(
                self.parser_input(),
                &self.lines,
                self.source_code_spans(),
                &self.list_blocks,
            )
        })
    }

    /// Check if a byte position is within a math span (inline $...$ or display $$...$$)
    pub fn is_in_math_span(&self, byte_pos: usize) -> bool {
        self.math_span_at(byte_pos).is_some()
    }

    pub(crate) fn math_span_at(&self, byte_pos: usize) -> Option<&MathSpan> {
        let spans = self.cached_math_spans();
        let idx = spans.partition_point(|span| span.byte_offset <= byte_pos);
        let span = &spans[idx.checked_sub(1)?];
        (byte_pos < span.byte_end).then_some(span)
    }

    /// Get HTML comment ranges - pre-computed during LintContext construction
    pub fn html_comment_ranges(&self) -> &[crate::utils::skip_context::ByteRange] {
        &self.html_comment_ranges
    }

    /// Byte offset of a `<!--` that no `-->` closes, if the document has one.
    ///
    /// Everything after it is inside the comment as far as the parser is
    /// concerned, so no rule sees that text.
    pub fn unterminated_html_comment(&self) -> Option<usize> {
        self.unterminated_html_comment
    }

    /// Byte offset of a `%%` that no second `%%` closes, if the document has
    /// one. Always `None` outside the Obsidian flavor, where `%%` is ordinary
    /// text rather than a comment delimiter.
    pub fn unterminated_obsidian_comment(&self) -> Option<usize> {
        self.unterminated_obsidian_comment
    }

    /// Check if a byte position is inside an Obsidian comment
    ///
    /// Returns false for non-Obsidian flavors.
    pub fn is_in_obsidian_comment(&self, byte_pos: usize) -> bool {
        Self::binary_search_ranges(&self.obsidian_comment_ranges, byte_pos)
    }

    pub(crate) fn obsidian_comment_ranges(&self) -> &[(usize, usize)] {
        &self.obsidian_comment_ranges
    }

    pub(crate) fn line_overlaps_obsidian_comment(&self, line: &LineInfo) -> bool {
        self.overlaps_obsidian_comment(line.byte_offset, line.byte_offset + line.byte_len)
    }

    /// An insertion at a delimiter boundary can still edit visible Markdown.
    pub(crate) fn overlaps_obsidian_comment(&self, start: usize, end: usize) -> bool {
        let idx = self.obsidian_comment_ranges.partition_point(|&(open, _)| open < end);
        idx > 0 && self.obsidian_comment_ranges[idx - 1].1 > start
    }

    /// Check if a line/column position is inside an Obsidian comment
    ///
    /// Line number is 1-indexed, column is 1-indexed.
    /// Returns false for non-Obsidian flavors.
    pub fn is_position_in_obsidian_comment(&self, line_num: usize, col: usize) -> bool {
        if self.obsidian_comment_ranges.is_empty() {
            return false;
        }

        // Convert line/column (1-indexed, char-based) to byte position
        let byte_pos = self.line_index().line_col_to_byte_range(line_num, col).start;
        self.is_in_obsidian_comment(byte_pos)
    }

    /// Get byte ranges of MyST colon directive blocks
    pub fn myst_directive_ranges(&self) -> &[(usize, usize)] {
        &self.myst_directive_ranges
    }

    /// Check if a byte position is inside a MyST role (`{role}`content``)
    pub fn is_in_myst_role(&self, byte_pos: usize) -> bool {
        Self::binary_search_ranges(&self.myst_role_ranges, byte_pos)
    }

    /// Check if a byte position is inside a MyST comment (`% comment`)
    pub fn is_in_myst_comment(&self, byte_pos: usize) -> bool {
        Self::binary_search_ranges(&self.myst_comment_ranges, byte_pos)
    }

    /// Check if a line (1-indexed) is a MyST colon-fence directive opener (`:::{name} ...`).
    ///
    /// The text after `{name}` on an opener is the directive's argument (an opaque
    /// path, URL, or label), not markdown prose. Rules that reformat prose should
    /// skip these lines. Returns false for non-MyST flavors and for directive body
    /// or closer lines.
    pub fn is_myst_colon_directive_opener_line(&self, line_num: usize) -> bool {
        if !self.flavor.supports_myst_directives() {
            return false;
        }
        self.lines.get(line_num.wrapping_sub(1)).is_some_and(|info| {
            info.in_myst_directive
                && flavor_detection::myst_colon_directive_opener(info.content(self.content)).is_some()
        })
    }

    /// Drop tags that live inside kramdown extension blocks, preserving order.
    fn filter_kramdown_tags(&self, tags: Vec<HtmlTag>) -> Vec<HtmlTag> {
        tags.into_iter()
            .filter(|tag| {
                !self
                    .lines
                    .get(tag.line - 1)
                    .is_some_and(|l| l.in_kramdown_extension_block)
            })
            .collect()
    }

    /// Get HTML tags, derived from native MDX syntax when available and
    /// computed lazily on first access for other documents.
    ///
    /// JSX component tags (e.g. `<Card .../>`) are excluded so HTML-specific rules
    /// keep ignoring them; use [`Self::jsx_component_tags`] to access those. The
    /// single underlying parse populates both caches at once.
    pub fn html_tags(&self) -> Arc<Vec<HtmlTag>> {
        Arc::clone(self.html_tags_shared())
    }

    fn html_tags_shared(&self) -> &Arc<Vec<HtmlTag>> {
        self.html_tags_cache.get_or_init(|| {
            let (html_tags, jsx_component_tags) = element_parsers::parse_html_tags(
                self.content,
                self.parser_input(),
                &self.lines,
                &self.code_blocks,
                self.flavor,
            );
            // Populate the JSX-component cache from the same parse so it is built once.
            let _ = self
                .jsx_component_tags_cache
                .set(Arc::new(self.filter_kramdown_tags(jsx_component_tags)));
            Arc::new(self.filter_kramdown_tags(html_tags))
        })
    }

    /// Get JSX component tags (e.g. `<Card .../>`) - computed lazily, sharing the
    /// HTML-tag parse. Always empty for flavors without JSX support.
    pub fn jsx_component_tags(&self) -> Arc<Vec<HtmlTag>> {
        Arc::clone(self.jsx_component_tags_shared())
    }

    fn jsx_component_tags_shared(&self) -> &Arc<Vec<HtmlTag>> {
        if let Some(cached) = self.jsx_component_tags_cache.get() {
            return cached;
        }
        // Trigger the shared parse, which also fills jsx_component_tags_cache.
        let _ = self.html_tags_shared();
        self.jsx_component_tags_cache
            .get()
            .expect("HTML parse populates jsx_component_tags_cache")
    }

    pub(crate) fn sentence_emphasis(&self) -> crate::utils::sentence_utils::SentenceEmphasis {
        if let Some(spans) = &self.mdx_sentence_delimiters {
            // JSX children can span tag lines and soft breaks. The native MDX
            // tree gives their exact delimiter positions in the source.
            let mut index = crate::utils::sentence_utils::SentenceEmphasis::default();
            for &(start, end, width) in spans {
                index.add_span(start, end, width);
            }
            return index;
        }
        element_parsers::sentence_emphasis(
            self.flavor,
            self.content,
            &self.lines,
            self.source_emphasis_spans(),
            self.reference_definitions(),
            &self.footnote_definition_labels,
        )
    }

    pub(crate) fn source_emphasis_spans(&self) -> &[SourceEmphasisSpan] {
        &self.source_emphasis
    }

    /// Emphasis whose opening delimiter starts at an offset in `offsets`.
    pub(crate) fn emphasis_starting_in(&self, offsets: std::ops::Range<usize>) -> &[SourceEmphasisSpan] {
        // The parser reports emphasis in the order it opens.
        let first = self
            .source_emphasis
            .partition_point(|span| span.byte_offset < offsets.start);
        let rest = &self.source_emphasis[first..];
        &rest[..rest.partition_point(|span| span.byte_offset < offsets.end)]
    }

    /// Emphasis whose closing delimiter ends at an offset in `offsets`.
    pub(crate) fn emphasis_ending_in(
        &self,
        offsets: std::ops::Range<usize>,
    ) -> impl Iterator<Item = &SourceEmphasisSpan> {
        let spans = &self.source_emphasis;
        let by_end = self.emphasis_by_end_cache.get_or_init(|| {
            let mut indices: Vec<usize> = (0..spans.len()).collect();
            indices.sort_by_key(|&index| spans[index].byte_end);
            indices
        });
        let first = by_end.partition_point(|&index| spans[index].byte_end < offsets.start);
        by_end[first..]
            .iter()
            .map(|&index| &spans[index])
            .take_while(move |span| span.byte_end < offsets.end)
    }

    /// Materialize owned emphasis spans from the shared source records on first access.
    pub fn emphasis_spans(&self) -> Arc<Vec<EmphasisSpan>> {
        Arc::clone(self.emphasis_spans_cache.get_or_init(|| {
            Arc::new(
                self.source_emphasis
                    .iter()
                    .map(|span| span.materialize(self.content))
                    .collect(),
            )
        }))
    }

    /// Get bare URLs - computed lazily on first access
    pub fn bare_urls(&self) -> Arc<Vec<BareUrl>> {
        Arc::clone(self.bare_urls_cache.get_or_init(|| {
            Arc::new(element_parsers::parse_bare_urls(
                self.content,
                &self.lines,
                &self.code_blocks,
            ))
        }))
    }

    /// Get lazy continuation lines - computed lazily on first access
    pub fn lazy_continuation_lines(&self) -> Arc<Vec<LazyContLine>> {
        Arc::clone(self.lazy_cont_lines_cache.get_or_init(|| {
            Arc::new(element_parsers::detect_lazy_continuation_lines(
                self.parser_input(),
                &self.lines,
                &self.line_offsets,
            ))
        }))
    }

    /// Check if document has mixed ordered/unordered list nesting.
    /// Result is cached after first computation (document-level invariant).
    /// This is used by MD007 for smart style auto-detection.
    pub fn has_mixed_list_nesting(&self) -> bool {
        *self
            .has_mixed_list_nesting_cache
            .get_or_init(|| self.compute_mixed_list_nesting())
    }

    /// Internal computation for mixed list nesting (only called once per LintContext).
    fn compute_mixed_list_nesting(&self) -> bool {
        // Track parent list items by their marker position and type
        // Using marker_column instead of indent because it works correctly
        // for blockquoted content where indent doesn't account for the prefix
        // Stack stores: (marker_column, is_ordered)
        let mut stack: Vec<(usize, bool)> = Vec::new();
        let mut last_was_blank = false;

        for line_info in &self.lines {
            // Skip non-content lines (code blocks, frontmatter, HTML comments, etc.)
            if line_info.in_code_block
                || line_info.in_front_matter
                || line_info.in_mkdocstrings
                || line_info.in_html_comment
                || line_info.in_mdx_comment
                || line_info.in_esm_block
            {
                continue;
            }

            // OPTIMIZATION: Use pre-computed is_blank instead of content().trim()
            if line_info.is_blank {
                last_was_blank = true;
                continue;
            }

            if let Some(list_item) = &line_info.list_item {
                // Normalize column 1 to column 0 (consistent with MD007 check function)
                let current_pos = if list_item.marker_column == 1 {
                    0
                } else {
                    list_item.marker_column
                };

                // If there was a blank line and this item is at root level, reset stack
                if last_was_blank && current_pos == 0 {
                    stack.clear();
                }
                last_was_blank = false;

                // Pop items at same or greater position (they're siblings or deeper, not parents)
                while let Some(&(pos, _)) = stack.last() {
                    if pos >= current_pos {
                        stack.pop();
                    } else {
                        break;
                    }
                }

                // Check if immediate parent has different type - this is mixed nesting
                if let Some(&(_, parent_is_ordered)) = stack.last()
                    && parent_is_ordered != list_item.is_ordered
                {
                    return true; // Found mixed nesting - early exit
                }

                stack.push((current_pos, list_item.is_ordered));
            } else {
                // Non-list line (but not blank) - could be paragraph or other content
                last_was_blank = false;
            }
        }

        false
    }

    /// Map a byte offset to (line, column).
    ///
    /// The column is a 1-indexed *character* offset within the line (rumdl's
    /// diagnostic convention), not a byte offset, so it is correct on lines
    /// containing multi-byte UTF-8 characters.
    pub fn offset_to_line_col(&self, offset: usize) -> (usize, usize) {
        native_structure::offset_to_line_col(self.content, &self.line_offsets, offset)
    }

    /// The line component of `offset_to_line_col`, without counting a character
    /// column. This also preserves its empty-input and trailing-newline behavior.
    pub(crate) fn line_number_at_offset(&self, offset: usize) -> usize {
        self.line_offsets.partition_point(|&start| start <= offset)
    }

    /// Return the half-open parser HTML block containing a source byte offset.
    /// Opaque flavor regions are excluded using the same policy as HTML block lines.
    pub fn html_block_range_at(&self, byte_offset: usize) -> Option<(usize, usize)> {
        let index = self
            .html_block_ranges
            .partition_point(|&(start, _)| start <= byte_offset);
        self.html_block_ranges
            .get(index.checked_sub(1)?)
            .copied()
            .filter(|&(_, end)| byte_offset < end)
    }

    /// Position conversions borrow the context's existing source table. Building
    /// a full index here would clone every offset and hash all code-block lines,
    /// even though membership is already available from this context.
    fn line_index(&self) -> crate::utils::range_utils::LineIndex<'_> {
        crate::utils::range_utils::LineIndex::for_positions(self.content, &self.line_offsets)
    }

    /// Return the byte offset at which a 1-indexed source line starts.
    ///
    /// This is the inverse-facing half of [`Self::offset_to_line_col`]. Keeping
    /// both conversions on the document prevents rules from depending on the
    /// line-index representation or reconstructing it independently.
    pub fn line_start_byte(&self, line_number: usize) -> Option<usize> {
        line_number
            .checked_sub(1)
            .and_then(|index| self.line_offsets.get(index).copied())
    }

    /// Return an empty byte range at a 1-indexed line and character column.
    ///
    /// Columns are character offsets, not UTF-8 byte offsets. Positions past
    /// the end of a line clamp to the end of its content; missing lines clamp to
    /// the end of the document.
    pub fn line_column_byte_range(&self, line_number: usize, column: usize) -> Range<usize> {
        self.line_index().line_col_to_byte_range(line_number, column)
    }

    /// Return a byte range beginning at a 1-indexed line and character column.
    ///
    /// `length` is measured in characters. The result never crosses the line's
    /// content boundary and excludes its line ending.
    pub fn line_column_byte_range_with_length(&self, line_number: usize, column: usize, length: usize) -> Range<usize> {
        self.line_index()
            .line_col_to_byte_range_with_length(line_number, column, length)
    }

    /// Return the byte range of a complete 1-indexed line, including its line
    /// ending when one is present.
    pub fn whole_line_byte_range(&self, line_number: usize) -> Range<usize> {
        self.line_index().whole_line_range(line_number)
    }

    /// Return the byte range between two 1-indexed character columns on a line.
    ///
    /// The range excludes the line ending and clamps both columns to valid
    /// character boundaries in the line content.
    pub fn line_text_byte_range(&self, line_number: usize, start_column: usize, end_column: usize) -> Range<usize> {
        self.line_index().line_text_range(line_number, start_column, end_column)
    }

    /// Return the byte range of a 1-indexed line's content, excluding its line
    /// ending.
    pub fn line_content_byte_range(&self, line_number: usize) -> Range<usize> {
        self.line_index().line_content_range(line_number)
    }

    /// Return the byte range spanning complete 1-indexed lines, inclusive.
    pub fn line_span_byte_range(&self, start_line: usize, end_line: usize) -> Range<usize> {
        self.line_index().multi_line_range(start_line, end_line)
    }

    /// Source lines on which the native Markdown parser opens a pipe table.
    pub(crate) fn pipe_table_header_lines(&self) -> impl Iterator<Item = usize> + '_ {
        self.parser_table_ranges.iter().filter_map(|&(start, _)| {
            let line = self.line_number_at_offset(start);
            let info = self.line_info(line)?;
            (!info.in_front_matter && !info.in_code_block && !info.in_markdown_span).then_some(line)
        })
    }

    /// Native parser span for a table opening on this 1-indexed source line.
    /// The scanner may own fewer rows than the parser (for example a final
    /// pipe-less GFM row). Reordering rules must not rewrite just that subset.
    pub(crate) fn parsed_table_range_at_line(&self, line: usize) -> Option<(usize, usize)> {
        let span = self.line_content_byte_range(line);
        let index = self
            .parser_table_ranges
            .partition_point(|&(start, _)| start < span.start);
        self.parser_table_ranges
            .get(index)
            .copied()
            .filter(|&(start, _)| start < span.end)
    }

    /// Whether the native Markdown parser reads `offset` as part of a pipe table,
    /// rows without a pipe included. O(log n).
    pub(crate) fn is_in_parsed_table(&self, offset: usize) -> bool {
        let after = self.parser_table_ranges.partition_point(|&(start, _)| start <= offset);
        after > 0 && offset < self.parser_table_ranges[after - 1].1
    }

    /// Check if a position is within a code block or code span. O(log n).
    pub fn is_in_code_block_or_span(&self, pos: usize) -> bool {
        // Check code blocks first (already uses binary search internally)
        if CodeBlockUtils::is_in_code_block_or_span(&self.code_blocks, pos) {
            return true;
        }

        // Check inline code spans via binary search
        self.is_byte_offset_in_code_span(pos)
    }

    /// Get line information by line number (1-indexed)
    pub fn line_info(&self, line_num: usize) -> Option<&LineInfo> {
        if line_num > 0 {
            self.lines.get(line_num - 1)
        } else {
            None
        }
    }

    /// Source anchor targets shared by fragment checking and indexing. Each
    /// requested renderer style generates its heading slugs once per document.
    pub(crate) fn document_anchors(&self) -> &anchors::DocumentAnchors {
        self.document_anchors_cache
            .get_or_init(|| anchors::DocumentAnchors::new(self))
    }

    /// Rendered links in document order. A reference whose label has no
    /// definition is literal text in CommonMark and is not listed here; see
    /// [`Self::unresolved_links`].
    pub fn links(&self) -> &[ParsedLink<'a>] {
        &self.links
    }

    /// Reference-link candidates (`[t]`, `[t][]`, `[t][label]`) whose label has
    /// no definition, in document order. They render as literal text, so only a
    /// reader that must know where such brackets are (the undefined-reference
    /// rule, line wrapping, fix-safety guards) should use this.
    pub fn unresolved_links(&self) -> &[ParsedLink<'a>] {
        &self.unresolved_links
    }

    /// The unresolved link candidate that opens at `byte_offset`, if any.
    pub fn unresolved_link_starting_at(&self, byte_offset: usize) -> Option<&ParsedLink<'a>> {
        self.unresolved_links
            .binary_search_by_key(&byte_offset, |link| link.byte_offset)
            .ok()
            .map(|index| &self.unresolved_links[index])
    }

    /// Whether a byte belongs to a native link, excluding undefined-reference
    /// and regex fallbacks. Native links cannot nest, so these ranges do not overlap.
    #[inline]
    pub(crate) fn is_in_parsed_link(&self, pos: usize) -> bool {
        Self::binary_search_ranges(&self.parsed_link_ranges, pos)
    }

    /// Whether a native link opens in the half-open byte range. Undefined
    /// reference fallbacks are excluded; resolved empty destinations are kept.
    pub(crate) fn has_parsed_link_start_in(&self, start: usize, end: usize) -> bool {
        let index = self.parsed_link_ranges.partition_point(|&(open, _)| open < start);
        self.parsed_link_ranges.get(index).is_some_and(|&(open, _)| open < end)
    }

    /// Rendered images in document order. Unresolved image references are
    /// literal text and are listed by [`Self::unresolved_images`] instead.
    pub fn images(&self) -> &[ParsedImage<'a>] {
        &self.images
    }

    /// Image reference candidates whose label has no definition, in document order.
    pub fn unresolved_images(&self) -> &[ParsedImage<'a>] {
        &self.unresolved_images
    }

    /// The unresolved image candidate that opens at `byte_offset`, if any.
    pub fn unresolved_image_starting_at(&self, byte_offset: usize) -> Option<&ParsedImage<'a>> {
        self.unresolved_images
            .binary_search_by_key(&byte_offset, |image| image.byte_offset)
            .ok()
            .map(|index| &self.unresolved_images[index])
    }

    /// Broken or undefined reference links in document order.
    pub fn broken_links(&self) -> &[BrokenLinkInfo] {
        &self.broken_links
    }

    /// Parsed footnote references in document order.
    pub fn footnote_references(&self) -> &[FootnoteRef] {
        &self.footnote_refs
    }

    /// Case-folded labels of footnotes the document parser resolved. Its event
    /// labels already have Markdown whitespace normalized.
    pub(crate) fn spacing_footnote_labels(&self, sentence_double_space: bool) -> Option<&HashSet<String>> {
        (sentence_double_space && !self.footnote_definition_labels.is_empty()).then(|| {
            self.resolved_footnote_labels.get_or_init(|| {
                self.footnote_definition_labels
                    .iter()
                    .map(|id| unicase::UniCase::new(id).to_folded_case())
                    .collect()
            })
        })
    }

    /// Parsed reference definitions in document order.
    pub fn reference_definitions(&self) -> &[ReferenceDef] {
        &self.reference_defs
    }

    /// Links whose opening delimiter starts on `line_number` (1-indexed).
    pub fn links_on_line(&self, line_number: usize) -> &[ParsedLink<'a>] {
        let start = self.links.partition_point(|link| link.line < line_number);
        let end = self.links.partition_point(|link| link.line <= line_number);
        &self.links[start..end]
    }

    /// Images whose opening delimiter starts on `line_number` (1-indexed).
    pub fn images_on_line(&self, line_number: usize) -> &[ParsedImage<'a>] {
        let start = self.images.partition_point(|image| image.line < line_number);
        let end = self.images.partition_point(|image| image.line <= line_number);
        &self.images[start..end]
    }

    /// Find the link that starts at an exact byte offset. O(log n).
    pub fn link_starting_at(&self, byte_offset: usize) -> Option<&ParsedLink<'a>> {
        self.links
            .binary_search_by_key(&byte_offset, |link| link.byte_offset)
            .ok()
            .map(|index| &self.links[index])
    }

    /// Find the image that starts at an exact byte offset. O(log n).
    pub fn image_starting_at(&self, byte_offset: usize) -> Option<&ParsedImage<'a>> {
        self.images
            .binary_search_by_key(&byte_offset, |image| image.byte_offset)
            .ok()
            .map(|index| &self.images[index])
    }

    /// Find the parsed link containing `byte_offset`. O(log n).
    pub fn link_containing(&self, byte_offset: usize) -> Option<&ParsedLink<'a>> {
        let index = self.links.partition_point(|link| link.byte_offset <= byte_offset);
        self.links
            .get(index.checked_sub(1)?)
            .filter(|link| byte_offset < link.byte_end)
    }

    /// A wiki separator can cut through a link or image. Its reported span
    /// covers the destination, but lacks a reliable boundary for prose edits.
    pub(crate) fn clipped_label_containing(&self, byte_offset: usize) -> Option<&ClippedLabel<'a>> {
        let index = self
            .clipped_labels
            .partition_point(|image| image.span.start <= byte_offset);
        self.clipped_labels
            .get(index.checked_sub(1)?)
            .filter(|image| byte_offset < image.span.end)
    }

    /// Find the parsed image containing `byte_offset`. O(log n).
    pub fn image_containing(&self, byte_offset: usize) -> Option<&ParsedImage<'a>> {
        let index = self.images.partition_point(|image| image.byte_offset <= byte_offset);
        self.images
            .get(index.checked_sub(1)?)
            .filter(|image| byte_offset < image.byte_end)
    }

    /// Links that start at or before `byte_offset`, in document order. O(log n).
    pub fn links_starting_before_or_at(&self, byte_offset: usize) -> &[ParsedLink<'a>] {
        let end = self.links.partition_point(|link| link.byte_offset <= byte_offset);
        &self.links[..end]
    }

    /// Whether a byte position is inside a MkDocs autoref identifier: the
    /// `[label]` of an unresolved full reference (`[text][label]`) or the
    /// bracketed text of an unresolved collapsed one (`[label][]`). The
    /// identifier is case-sensitive and names a target in another document, so
    /// rules that rewrite prose must leave it alone. Always false outside MkDocs,
    /// where those brackets are plain text.
    pub(crate) fn is_in_unresolved_autoref_identifier(&self, byte_pos: usize) -> bool {
        use pulldown_cmark::LinkType;
        if self.flavor != MarkdownFlavor::MkDocs {
            return false;
        }
        let links = &self.unresolved_links;
        let end = links.partition_point(|link| link.byte_offset <= byte_pos);
        links[..end].iter().rev().take(8).any(|link| {
            if byte_pos >= link.byte_end {
                return false;
            }
            match link.link_type {
                LinkType::Reference | LinkType::ReferenceUnknown => {
                    let source = &self.content[link.byte_offset..link.byte_end];
                    // The markdown-container fallback records a collapsed reference as a
                    // full one with an empty label; its identifier is the text.
                    if source.ends_with("[]") {
                        return byte_pos < link.byte_end.saturating_sub(2);
                    }
                    link_parser::reference_label_start(source).is_some_and(|open| byte_pos > link.byte_offset + open)
                }
                LinkType::Collapsed | LinkType::CollapsedUnknown => byte_pos < link.byte_end.saturating_sub(2),
                _ => false,
            }
        })
    }

    /// Whether one rendered link contains the whole byte range. Undefined
    /// references are not in `links`, so they remain prose. Prefix maxima also
    /// handle overlapping fallback records without scanning all preceding links
    /// for every candidate.
    pub(crate) fn is_range_in_rendered_link(&self, range: &Range<usize>) -> bool {
        let count = self.links.partition_point(|link| link.byte_offset <= range.start);
        if count == 0 {
            return false;
        }
        let ends = self.rendered_link_ends_cache.get_or_init(|| {
            let mut end = 0;
            self.links
                .iter()
                .map(|link| {
                    end = end.max(link.byte_end);
                    end
                })
                .collect()
        });
        ends[count - 1] != 0 && ends[count - 1] >= range.end
    }

    /// Find a reference definition by its label, matched the way CommonMark
    /// matches labels: case folded, with runs of whitespace collapsed.
    ///
    /// A link resolves to the first definition of its label in the document
    /// body; a later one defines nothing. Text shaped like a definition in
    /// front matter or another region outside the body never shadows a body
    /// definition, and is used only when the body defines no such label.
    pub fn reference_definition(&self, ref_id: &str) -> Option<&ReferenceDef> {
        let normalized_id = crate::utils::text_reflow::normalize_reference_label(ref_id);
        self.reference_defs_map
            .get_or_init(|| {
                let mut chosen: HashMap<String, (usize, bool)> = HashMap::with_capacity(self.reference_defs.len());
                for (idx, def) in self.reference_defs.iter().enumerate() {
                    let in_body =
                        self.is_body_markdown(def.line, link_parser::definition_label_start(self.content, def));
                    match chosen.entry(crate::utils::text_reflow::normalize_reference_label(&def.id)) {
                        std::collections::hash_map::Entry::Vacant(entry) => {
                            entry.insert((idx, in_body));
                        }
                        std::collections::hash_map::Entry::Occupied(mut entry) => {
                            if in_body && !entry.get().1 {
                                entry.insert((idx, true));
                            }
                        }
                    }
                }
                chosen.into_iter().map(|(id, (idx, _))| (id, idx)).collect()
            })
            .get(&normalized_id)
            .map(|&index| &self.reference_defs[index])
    }

    /// Get URL for a reference link/image by its ID (O(1) lookup via HashMap)
    pub fn get_reference_url(&self, ref_id: &str) -> Option<&str> {
        self.reference_definition(ref_id)
            .map(|definition| definition.url.as_str())
    }

    /// The container the heading on a 1-indexed line is written in.
    ///
    /// Defined for every line of a heading: an ATX line, and the text lines and
    /// underline of a setext heading, lazy continuation lines included. Any
    /// other line, and a heading in a blockquote, answers
    /// [`HeadingContainer::Unknown`], so a caller that only acts on a resolved
    /// answer declines instead of guessing.
    pub fn heading_container(&self, line_num: usize) -> HeadingContainer {
        self.line_info(line_num)
            .and_then(|line| line.heading_container)
            .unwrap_or(HeadingContainer::Unknown)
    }

    /// MyST blocks can interrupt a list paragraph where CommonMark sees
    /// lazy text. Only a line reaching the item's content column belongs
    /// to the item. With at most three spaces, only the outer item can fit.
    fn myst_item_at(&self, line: &LineInfo) -> Option<usize> {
        let start = line.byte_offset + line.indent;
        let item = self.parser_blocks().outer_item_overlapping(start..start + 1)?;
        let marker = self.line_offsets.partition_point(|&offset| offset <= item.start) - 1;
        let column = self.lines[marker].list_item.as_deref()?.content_column;
        (line.visual_indent >= column).then_some(item.start)
    }

    /// First line of a table or fence together with any MyST targets attached to it.
    /// A target in a list cannot label a block outside that item, or vice versa.
    pub(crate) fn myst_block_start(&self, opening: usize) -> usize {
        let lines = &self.lines;
        if opening == 0 || !lines[opening - 1].is_myst_target {
            return opening;
        }
        let block = &lines[opening];
        if block.blockquote.is_some() || block.list_item.is_some() {
            return opening;
        }
        let container = self.myst_item_at(block);
        let mut anchor = opening;
        while anchor > 0 && lines[anchor - 1].is_myst_target && self.myst_item_at(&lines[anchor - 1]) == container {
            anchor -= 1;
        }
        anchor
    }

    /// Check if a line is part of a list block
    pub fn is_in_list_block(&self, line_num: usize) -> bool {
        if line_num == 0 || line_num > self.lines.len() {
            return false;
        }
        self.lines[line_num - 1].in_list_block
    }

    /// Check if a line is inside a definition list, as the parser reads it
    ///
    /// Terms count, and so does everything nested in a definition, but the blank
    /// lines between items do not. A colon touching its text (`:warning:`) opens
    /// no definition here, though pulldown-cmark reads one, so its term is free
    /// text even between two items that do count. This is the parser's answer for every flavor,
    /// unlike `LineInfo::in_definition_list`, which only MkDocs populates.
    pub fn is_in_definition_list(&self, line_num: usize) -> bool {
        let lists = &self.definition_lists.outer;
        let idx = lists.partition_point(|&(start, _)| start <= line_num);
        idx > 0 && line_num <= lists[idx - 1].1
    }

    /// Check if a line is part of a definition list term
    pub fn is_definition_term(&self, line_num: usize) -> bool {
        let terms = &self.definition_lists.terms;
        let idx = terms.partition_point(|&(_, end)| end < line_num);
        terms.get(idx).is_some_and(|&(start, _)| start <= line_num)
    }

    /// Whether a line belongs to a definition pulldown-cmark opens on a colon
    /// touching its text (`:::`, `:warning:`), or to the terms before it,
    /// where rumdl's reading of the lines as paragraph text holds other inline
    /// constructs than the parse does: a code span crossing into the
    /// definition exists for rumdl and is missing from every span the context
    /// reports. A `:::` fence in Pandoc and Quarto is not one, since both
    /// readings end the paragraph there.
    pub fn in_colon_definition(&self, line_num: usize) -> bool {
        let ranges = &self.colon_definition_lines;
        let idx = ranges.partition_point(|&(_, end)| end < line_num);
        ranges.get(idx).is_some_and(|&(start, _)| start <= line_num)
    }

    /// The definition text containing a line, if any
    pub fn definition_text_at(&self, line_num: usize) -> Option<&DefinitionText> {
        let texts = &self.definition_lists.texts;
        let idx = texts.partition_point(|text| text.end_line < line_num);
        texts.get(idx).filter(|text| text.start_line <= line_num)
    }

    /// Whether the 0-indexed line belongs to an HTML block, which makes it HTML
    /// rather than paragraph text. Unlike [`LineInfo::in_html_block`], this
    /// holds for comments and for the opening line of a block opened after a
    /// list marker, such as `- <div>`, as well as the lines continuing it.
    pub fn line_holds_html_block(&self, line_idx: usize) -> bool {
        self.native_list_source().line_holds_html_block(line_idx)
    }

    /// Check if a line is within an HTML block
    pub fn is_in_html_block(&self, line_num: usize) -> bool {
        if line_num == 0 || line_num > self.lines.len() {
            return false;
        }
        self.lines[line_num - 1].in_html_block
    }

    /// Check if a 1-indexed line number is inside a GFM table block.
    ///
    /// Returns `true` for the header line, delimiter line, and all body rows.
    /// `TableBlock` spans are stored 0-indexed; this helper accepts the
    /// 1-indexed line numbers used elsewhere in the rule API.
    pub fn is_in_table_block(&self, line_num: usize) -> bool {
        if line_num == 0 || line_num > self.lines.len() {
            return false;
        }
        self.lines[line_num - 1].in_table_block
    }

    /// Check if a line and column is within a code span
    pub fn is_in_code_span(&self, line_num: usize, col: usize) -> bool {
        if line_num == 0 || line_num > self.lines.len() {
            return false;
        }

        // Use the code spans cache to check
        // Note: col is 1-indexed from caller, but span.start_col and span.end_col are 0-indexed
        // Convert col to 0-indexed for comparison
        let col_0indexed = if col > 0 { col - 1 } else { 0 };
        let code_spans = self.source_code_spans();
        code_spans.iter().any(|span| {
            // Check if line is within the span's line range
            if line_num < span.line || line_num > span.end_line {
                return false;
            }

            if span.line == span.end_line {
                // Single-line span: check column bounds
                col_0indexed >= span.start_col && col_0indexed < span.end_col
            } else if line_num == span.line {
                // First line of multi-line span: anything after start_col is in span
                col_0indexed >= span.start_col
            } else if line_num == span.end_line {
                // Last line of multi-line span: anything before end_col is in span
                col_0indexed < span.end_col
            } else {
                // Middle line of multi-line span: entire line is in span
                true
            }
        })
    }

    /// Check if a byte offset is within a code span, or the code of a Hugo
    /// `highlight` shortcode on one line. O(log n).
    #[inline]
    pub fn is_byte_offset_in_code_span(&self, byte_offset: usize) -> bool {
        Self::binary_search_ranges(&self.inline_code_ranges, byte_offset)
            || Self::binary_search_ranges(&self.highlight_spans, byte_offset)
    }

    /// Check if a byte position is within a reference definition. O(log n).
    #[inline]
    pub fn is_in_reference_def(&self, byte_pos: usize) -> bool {
        let idx = self.reference_defs.partition_point(|rd| rd.byte_offset <= byte_pos);
        idx > 0 && byte_pos < self.reference_defs[idx - 1].byte_end
    }

    /// Check if a byte position is within an HTML comment. O(log n).
    #[inline]
    pub fn is_in_html_comment(&self, byte_pos: usize) -> bool {
        let idx = self.html_comment_ranges.partition_point(|r| r.start <= byte_pos);
        idx > 0 && byte_pos < self.html_comment_ranges[idx - 1].end
    }

    /// Check if a byte position is within an HTML tag (including multiline tags).
    /// Uses the pre-parsed html_tags which correctly handles tags spanning multiple lines. O(log n).
    #[inline]
    pub fn is_in_html_tag(&self, byte_pos: usize) -> bool {
        let tags = self.html_tags_shared();

        let idx = tags.partition_point(|tag| tag.byte_offset <= byte_pos);
        idx > 0 && byte_pos < tags[idx - 1].byte_end
    }

    /// Check if a byte position is within a JSX component tag (e.g. `<Card .../>`),
    /// including its attribute values and multiline tags. Always false for flavors
    /// without JSX support. O(log n).
    #[inline]
    pub fn is_in_jsx_component_tag(&self, byte_pos: usize) -> bool {
        if !self.flavor.supports_jsx() {
            return false;
        }

        let tags = self.jsx_component_tags_shared();

        let idx = tags.partition_point(|tag| tag.byte_offset <= byte_pos);
        idx > 0 && byte_pos < tags[idx - 1].byte_end
    }

    /// Complete template expressions and statements in source order.
    pub(crate) fn jinja_ranges(&self) -> &[(usize, usize)] {
        &self.jinja_ranges
    }

    /// Check if a byte position is within a Jinja template ({{ }} or {% %}). O(log n).
    pub fn is_in_jinja_range(&self, byte_pos: usize) -> bool {
        Self::binary_search_ranges(&self.jinja_ranges, byte_pos)
    }

    /// Whether a source span overlaps cached Jinja or shortcode code.
    /// Whole-span checks also protect template expressions in link destinations.
    #[inline]
    pub(crate) fn overlaps_template_code(&self, start: usize, end: usize) -> bool {
        if start >= end {
            return false;
        }
        [&self.jinja_ranges, &self.shortcode_ranges].into_iter().any(|ranges| {
            let idx = ranges.partition_point(|&(range_start, _)| range_start < end);
            idx > 0 && ranges[idx - 1].1 > start
        })
    }

    /// Whether an insertion point is strictly inside cached template code.
    /// Delimiter boundaries remain available for surrounding Markdown edits.
    #[inline]
    pub(crate) fn is_inside_template_code(&self, pos: usize) -> bool {
        [&self.jinja_ranges, &self.shortcode_ranges].into_iter().any(|ranges| {
            let idx = ranges.partition_point(|&(start, _)| start < pos);
            idx > 0 && ranges[idx - 1].1 > pos
        })
    }

    /// Check a quoted Jinja value without hiding unquoted directive lookalikes.
    #[inline]
    pub(crate) fn is_in_jinja_string(&self, byte_pos: usize) -> bool {
        let ranges = self
            .jinja_string_ranges_cache
            .get_or_init(|| crate::utils::jinja_utils::find_jinja_string_ranges(self.content, &self.jinja_ranges));
        Self::binary_search_ranges(ranges, byte_pos)
    }

    /// Check if a byte position is within a JSX expression (MDX: {expression}). O(log n).
    #[inline]
    pub fn is_in_jsx_expression(&self, byte_pos: usize) -> bool {
        Self::binary_search_ranges(&self.jsx_expression_ranges, byte_pos)
    }

    /// Whether the MDX parser read the document, so that tag, expression and module
    /// ranges are exact. False for other flavors and for MDX it rejects.
    #[inline]
    pub(crate) fn has_mdx_parse(&self) -> bool {
        self.mdx_parsed
    }

    /// Check if a byte position is within an MDX comment ({/* ... */}). O(log n).
    #[inline]
    pub fn is_in_mdx_comment(&self, byte_pos: usize) -> bool {
        Self::binary_search_ranges(&self.mdx_comment_ranges, byte_pos)
    }

    /// Cached, ordered MDX comment ranges for consumers of visible prose.
    pub(crate) fn mdx_comment_ranges(&self) -> &[(usize, usize)] {
        &self.mdx_comment_ranges
    }

    /// MDX module, expression, comment and tag ranges grouped by kind.
    /// Masking these leaves the Markdown children of JSX elements visible.
    pub(crate) fn mdx_code_ranges(&self) -> impl Iterator<Item = (usize, usize)> + '_ {
        self.mdx_esm_ranges
            .iter()
            .copied()
            .chain(self.mdx_inline_code_ranges(0, self.content.len()))
            .chain(
                self.html_tags_shared()
                    .iter()
                    .chain(self.jsx_component_tags_shared().iter())
                    .map(|tag| (tag.byte_offset, tag.byte_end)),
            )
    }

    /// Cached MDX expression and comment ranges intersecting a nonempty span.
    pub(crate) fn mdx_inline_code_ranges(&self, start: usize, end: usize) -> impl Iterator<Item = (usize, usize)> + '_ {
        [&self.jsx_expression_ranges, &self.mdx_comment_ranges]
            .into_iter()
            .flat_map(move |ranges| {
                let first = ranges.partition_point(|&(_, range_end)| range_end <= start);
                ranges[first..]
                    .iter()
                    .copied()
                    .take_while(move |&(range_start, _)| start < end && range_start < end)
            })
    }

    /// Whether a nonempty byte range overlaps an MDX expression or comment.
    /// Unlike a point check, this also protects URLs containing `{expression}`.
    #[inline]
    pub(crate) fn overlaps_mdx_inline_code(&self, start: usize, end: usize) -> bool {
        if start >= end {
            return false;
        }
        [&self.jsx_expression_ranges, &self.mdx_comment_ranges]
            .into_iter()
            .any(|ranges| {
                let idx = ranges.partition_point(|&(range_start, _)| range_start < end);
                idx > 0 && ranges[idx - 1].1 > start
            })
    }

    /// Whether an insertion point is strictly inside native MDX code or tag syntax.
    /// The boundaries remain available for the surrounding Markdown's spacing.
    pub(crate) fn is_inside_mdx_code(&self, pos: usize) -> bool {
        if self.flavor != MarkdownFlavor::MDX {
            return false;
        }
        if [
            &self.mdx_esm_ranges,
            &self.jsx_expression_ranges,
            &self.mdx_comment_ranges,
        ]
        .into_iter()
        .any(|ranges| {
            let idx = ranges.partition_point(|&(start, _)| start < pos);
            idx > 0 && ranges[idx - 1].1 > pos
        }) {
            return true;
        }

        let tags = [self.html_tags_shared(), self.jsx_component_tags_shared()];

        tags.into_iter().any(|tags| {
            let idx = tags.partition_point(|tag| tag.byte_offset < pos);
            idx > 0 && tags[idx - 1].byte_end > pos
        })
    }

    /// Whether a nonempty source edit intersects native MDX code or tag syntax.
    pub(crate) fn overlaps_mdx_code(&self, start: usize, end: usize) -> bool {
        if start >= end || self.flavor != MarkdownFlavor::MDX {
            return false;
        }
        if [
            &self.mdx_esm_ranges,
            &self.jsx_expression_ranges,
            &self.mdx_comment_ranges,
        ]
        .into_iter()
        .any(|ranges| {
            let idx = ranges.partition_point(|&(range_start, _)| range_start < end);
            idx > 0 && ranges[idx - 1].1 > start
        }) {
            return true;
        }

        let tags = [self.html_tags_shared(), self.jsx_component_tags_shared()];

        tags.into_iter().any(|tags| {
            let idx = tags.partition_point(|tag| tag.byte_offset < end);
            idx > 0 && tags[idx - 1].byte_end > start
        })
    }

    /// Check if a byte position is within a Pandoc/Quarto citation (`@key` or `[@key]`).
    /// Active for Pandoc-compatible flavors. O(log n).
    #[inline]
    pub fn is_in_citation(&self, byte_pos: usize) -> bool {
        let idx = self.citation_ranges.partition_point(|r| r.start <= byte_pos);
        idx > 0 && byte_pos < self.citation_ranges[idx - 1].end
    }

    /// Pre-computed Pandoc/Quarto citation ranges.
    #[inline]
    pub fn citation_ranges(&self) -> &[crate::utils::skip_context::ByteRange] {
        &self.citation_ranges
    }

    /// Check if a byte position is within a Pandoc/Quarto div block (`::: ... :::`).
    /// Active for Pandoc-compatible flavors. O(log n) via binary search over sorted ranges.
    #[inline]
    pub fn is_in_div_block(&self, byte_pos: usize) -> bool {
        let idx = self.pandoc_div_ranges.partition_point(|r| r.start <= byte_pos);
        idx > 0 && byte_pos < self.pandoc_div_ranges[idx - 1].end
    }

    /// Check if a byte position is within a Pandoc inline footnote (`^[note text]`).
    /// Active for Pandoc-compatible flavors. O(log n).
    #[inline]
    pub fn is_in_inline_footnote(&self, byte_pos: usize) -> bool {
        let idx = self.inline_footnote_ranges.partition_point(|r| r.start <= byte_pos);
        idx > 0 && byte_pos < self.inline_footnote_ranges[idx - 1].end
    }

    /// Check if a byte position is within a Pandoc example-list marker (`(@)` /
    /// `(@label)` at line start). Active for Pandoc-compatible flavors. O(log n).
    #[inline]
    pub fn is_in_example_list_marker(&self, byte_pos: usize) -> bool {
        let idx = self.example_list_marker_ranges.partition_point(|r| r.start <= byte_pos);
        idx > 0 && byte_pos < self.example_list_marker_ranges[idx - 1].end
    }

    /// Check if a byte position is within a Pandoc example reference (`(@label)`
    /// inline). Active for Pandoc-compatible flavors. O(log n).
    #[inline]
    pub fn is_in_example_reference(&self, byte_pos: usize) -> bool {
        let idx = self.example_reference_ranges.partition_point(|r| r.start <= byte_pos);
        idx > 0 && byte_pos < self.example_reference_ranges[idx - 1].end
    }

    /// Check if a byte position is within a Pandoc subscript (`~x~`) or
    /// superscript (`^x^`) span. Active for Pandoc-compatible flavors. O(log n).
    #[inline]
    pub fn is_in_subscript_or_superscript(&self, byte_pos: usize) -> bool {
        let idx = self.sub_super_ranges.partition_point(|r| r.start <= byte_pos);
        idx > 0 && byte_pos < self.sub_super_ranges[idx - 1].end
    }

    /// Check if a byte position is within a Pandoc inline-code attribute block
    /// (`{.lang}` immediately following `` `code` ``). Active for Pandoc-compatible
    /// flavors. O(log n).
    #[inline]
    pub fn is_in_inline_code_attr(&self, byte_pos: usize) -> bool {
        let idx = self.inline_code_attr_ranges.partition_point(|r| r.start <= byte_pos);
        idx > 0 && byte_pos < self.inline_code_attr_ranges[idx - 1].end
    }

    /// Check if a byte position is within a Pandoc bracketed span (`[text]{attrs}`).
    /// Active for Pandoc-compatible flavors. O(log n).
    #[inline]
    pub fn is_in_bracketed_span(&self, byte_pos: usize) -> bool {
        let idx = self.bracketed_span_ranges.partition_point(|r| r.start <= byte_pos);
        idx > 0 && byte_pos < self.bracketed_span_ranges[idx - 1].end
    }

    /// Returns true if `byte_pos` falls inside a Pandoc line block (`| text`).
    /// Active for Pandoc-compatible flavors. O(log n).
    #[inline]
    pub fn is_in_line_block(&self, byte_pos: usize) -> bool {
        let idx = self.line_block_ranges.partition_point(|r| r.start <= byte_pos);
        idx > 0 && byte_pos < self.line_block_ranges[idx - 1].end
    }

    /// Returns true if `byte_pos` falls inside a Pandoc pipe-table caption
    /// (`: caption` adjacent to a pipe table). Active for Pandoc-compatible
    /// flavors. O(log n).
    #[inline]
    pub fn is_in_pipe_table_caption(&self, byte_pos: usize) -> bool {
        let idx = self.pipe_table_caption_ranges.partition_point(|r| r.start <= byte_pos);
        idx > 0 && byte_pos < self.pipe_table_caption_ranges[idx - 1].end
    }

    /// Returns true if `byte_pos` falls inside a Pandoc YAML metadata block.
    /// Active for Pandoc-compatible flavors. O(log n).
    #[inline]
    pub fn is_in_pandoc_metadata(&self, byte_pos: usize) -> bool {
        let idx = self.pandoc_metadata_ranges.partition_point(|r| r.start <= byte_pos);
        idx > 0 && byte_pos < self.pandoc_metadata_ranges[idx - 1].end
    }

    /// Returns true if `byte_pos` falls inside a Pandoc grid table.
    /// Active for Pandoc-compatible flavors. O(log n).
    #[inline]
    pub fn is_in_grid_table(&self, byte_pos: usize) -> bool {
        let idx = self.grid_table_ranges.partition_point(|r| r.start <= byte_pos);
        idx > 0 && byte_pos < self.grid_table_ranges[idx - 1].end
    }

    /// Returns true if `byte_pos` falls inside a Pandoc multi-line table.
    /// Active for Pandoc-compatible flavors. O(log n).
    #[inline]
    pub fn is_in_multi_line_table(&self, byte_pos: usize) -> bool {
        let idx = self.multi_line_table_ranges.partition_point(|r| r.start <= byte_pos);
        idx > 0 && byte_pos < self.multi_line_table_ranges[idx - 1].end
    }

    /// Returns true if `link_text`, after Pandoc slugification, matches a heading
    /// in the document. Returns false for non-Pandoc-compatible flavors because
    /// the `pandoc_header_slugs` set is empty when the pre-pass detector is gated
    /// off. Use this when the caller has raw bracketed text (`[Section name]`).
    pub fn matches_implicit_header_reference(&self, link_text: &str) -> bool {
        let slug = crate::utils::pandoc::pandoc_header_slug(link_text);
        self.pandoc_header_slugs.contains(&slug)
    }

    /// Returns true if `slug` (already in Pandoc-slug form) matches a heading
    /// in the document. Returns false for non-Pandoc-compatible flavors because
    /// the `pandoc_header_slugs` set is empty when the pre-pass detector is gated
    /// off. Use this when the caller already has a slug (e.g. the fragment of a
    /// URL after `#`). O(1).
    #[inline]
    pub fn has_pandoc_slug(&self, slug: &str) -> bool {
        self.pandoc_header_slugs.contains(slug)
    }

    /// Check if a byte position is within a Hugo/Quarto shortcode ({{< ... >}} or {{% ... %}}). O(log n).
    #[inline]
    pub fn is_in_shortcode(&self, byte_pos: usize) -> bool {
        Self::binary_search_ranges(&self.shortcode_ranges, byte_pos)
    }

    /// Pre-computed Hugo/Quarto shortcode ranges.
    #[inline]
    pub fn shortcode_ranges(&self) -> &[(usize, usize)] {
        &self.shortcode_ranges
    }

    /// Check if a byte position is within a link reference definition title. O(log n).
    pub fn is_in_link_title(&self, byte_pos: usize) -> bool {
        Self::binary_search_ranges(&self.link_title_ranges, byte_pos)
    }

    pub(crate) fn has_trailing_space(&self) -> bool {
        self.line_candidates.has_signal(candidates::TRAILING_SPACE)
    }

    /// Check if content has any instances of a specific character (fast)
    pub fn has_char(&self, ch: char) -> bool {
        match ch {
            '#' => self.char_frequency.hash_count > 0,
            '*' => self.char_frequency.asterisk_count > 0,
            '_' => self.char_frequency.underscore_count > 0,
            '-' => self.char_frequency.hyphen_count > 0,
            '+' => self.char_frequency.plus_count > 0,
            '>' => self.char_frequency.gt_count > 0,
            '|' => self.char_frequency.pipe_count > 0,
            '[' => self.char_frequency.bracket_count > 0,
            '`' => self.char_frequency.backtick_count > 0,
            '<' => self.char_frequency.lt_count > 0,
            '!' => self.char_frequency.exclamation_count > 0,
            '\n' => self.char_frequency.newline_count > 0,
            '$' => self.line_candidates.has_signal(candidates::DOLLAR),
            '=' => self.line_candidates.has_signal(candidates::EQUALS),
            _ => self.content.contains(ch), // Fallback for other characters
        }
    }

    /// Get count of a specific character (fast)
    pub fn char_count(&self, ch: char) -> usize {
        match ch {
            '#' => self.char_frequency.hash_count,
            '*' => self.char_frequency.asterisk_count,
            '_' => self.char_frequency.underscore_count,
            '-' => self.char_frequency.hyphen_count,
            '+' => self.char_frequency.plus_count,
            '>' => self.char_frequency.gt_count,
            '|' => self.char_frequency.pipe_count,
            '[' => self.char_frequency.bracket_count,
            '`' => self.char_frequency.backtick_count,
            '<' => self.char_frequency.lt_count,
            '!' => self.char_frequency.exclamation_count,
            '\n' => self.char_frequency.newline_count,
            _ => self.content.matches(ch).count(), // Fallback for other characters
        }
    }

    /// Check if content likely contains headings (fast). A setext underline can
    /// be a single `-` or `=`, so one of either may make a heading.
    pub fn likely_has_headings(&self) -> bool {
        self.char_frequency.hash_count > 0 || self.char_frequency.hyphen_count > 0 || self.has_char('=')
    }

    /// Check if content likely contains unordered lists (fast). Only bullet
    /// characters are counted, so an ordered-only document answers false;
    /// rules about ordered lists read `commonmark_ordered_lists` instead.
    pub fn likely_has_lists(&self) -> bool {
        self.char_frequency.asterisk_count > 0
            || self.char_frequency.hyphen_count > 0
            || self.char_frequency.plus_count > 0
    }

    /// Check if content likely contains emphasis (fast)
    pub fn likely_has_emphasis(&self) -> bool {
        self.char_frequency.asterisk_count > 1 || self.char_frequency.underscore_count > 1
    }

    /// Check if content likely contains tables (fast)
    pub fn likely_has_tables(&self) -> bool {
        self.char_frequency.pipe_count > 2
    }

    /// Check if content likely contains blockquotes (fast)
    pub fn likely_has_blockquotes(&self) -> bool {
        self.char_frequency.gt_count > 0
    }

    /// Check if content likely contains code (fast)
    pub fn likely_has_code(&self) -> bool {
        self.char_frequency.backtick_count > 0
    }

    /// Check if content likely contains links or images (fast)
    pub fn likely_has_links_or_images(&self) -> bool {
        self.char_frequency.bracket_count > 0 || self.char_frequency.exclamation_count > 0
    }

    /// Check if content likely contains HTML (fast)
    pub fn likely_has_html(&self) -> bool {
        self.char_frequency.lt_count > 0
    }

    /// Get the blockquote prefix for inserting a blank line at the given line index.
    /// Returns the prefix without trailing content (e.g., ">" or ">>").
    /// This is needed because blank lines inside blockquotes must preserve the blockquote structure.
    /// Returns an empty string if the line is not inside a blockquote.
    pub fn blockquote_prefix_for_blank_line(&self, line_idx: usize) -> String {
        if let Some(line_info) = self.lines.get(line_idx)
            && let Some(ref bq) = line_info.blockquote
        {
            bq.prefix.trim_end().to_string()
        } else {
            String::new()
        }
    }

    /// Find the line index for a given byte offset using binary search.
    /// Returns (line_index, line_number, column) where:
    /// - line_index is the 0-based index in the lines array
    /// - line_number is the 1-based line number
    /// - column is the 0-based *character* offset within that line
    ///
    /// The column is a character offset rather than a byte offset so that the
    /// `start_col`/`end_col` it feeds into match rumdl's diagnostic convention
    /// (columns are character positions). On lines with multi-byte UTF-8
    /// characters the two differ; reporting bytes would mis-position highlights.
    #[cfg(test)]
    #[inline]
    fn find_line_for_offset(lines: &[LineInfo], content: &str, byte_offset: usize) -> (usize, usize, usize) {
        let idx = source_positions::line_index(lines, byte_offset);

        let line = &lines[idx];
        let line_num = idx + 1;
        let byte_col = byte_offset.saturating_sub(line.byte_offset);
        // Convert the byte offset within the line to a 0-based character column.
        // `byte_to_char_count` returns a 1-based value, so subtract 1.
        let col = byte_to_char_count(line.content(content), byte_col) - 1;

        (idx, line_num, col)
    }

    /// Get an iterator over valid headings (skipping invalid ones like `#NoSpace`)
    ///
    /// Valid headings have proper spacing after the `#` markers (or are level > 1).
    /// This is the standard iterator for rules that need to process headings.
    ///
    /// # Examples
    ///
    /// ```
    /// use rumdl_lib::lint_context::LintContext;
    /// use rumdl_lib::config::MarkdownFlavor;
    ///
    /// let content = "# Valid Heading\n#NoSpace\n## Another Valid";
    /// let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
    ///
    /// for heading in ctx.valid_headings() {
    ///     println!("Line {}: {} (level {})", heading.line_num, heading.heading.text, heading.heading.level);
    /// }
    /// // Only prints valid headings, skips `#NoSpace`
    /// ```
    #[must_use]
    pub fn valid_headings(&self) -> ValidHeadingsIter<'_> {
        ValidHeadingsIter::new(&self.lines, &self.document_lines().headings)
    }

    /// Check if the document contains any CommonMark headings
    ///
    /// A line like `#NoSpace` is paragraph text and does not count.
    #[must_use]
    pub fn has_valid_headings(&self) -> bool {
        !self.document_lines().headings.is_empty()
    }

    /// Iterate over every parsed list item in source order.
    #[must_use]
    pub fn list_items(&self) -> ParsedListItemsIter<'_> {
        ParsedListItemsIter::new(&self.lines, &self.document_lines().list_items)
    }

    /// Return the parsed list item on a 1-indexed source line, if any.
    #[must_use]
    pub fn list_item_on_line(&self, line_num: usize) -> Option<ParsedListItem<'_>> {
        let line_info = self.lines.get(line_num.checked_sub(1)?)?;
        Some(ParsedListItem::new(
            line_num,
            line_info.list_item.as_deref()?,
            line_info,
        ))
    }

    /// The line (1-indexed) of the first item of the list that holds the item on
    /// `line_num`, when that list is written inside a JSX element.
    ///
    /// A component's content starts at whatever column its author chose, and
    /// MDX has no indented code to make that column significant, so a list
    /// inside one is measured from where its first item stands rather than from
    /// the margin. `None` for an item outside JSX, in a quote, in a flavor
    /// without JSX, or one whose list starts outside the element.
    #[must_use]
    pub fn jsx_list_root(&self, line_num: usize) -> Option<usize> {
        self.jsx_list_item(line_num).map(|item| item.root)
    }

    /// The list item on `line_num` (1-indexed) in the content of a JSX element.
    pub(crate) fn jsx_list_item(&self, line_num: usize) -> Option<&JsxListItem> {
        let items = self.jsx_list_items.get_or_init(|| self.compute_jsx_list_items());
        let at = items.binary_search_by_key(&line_num, |item| item.line).ok()?;
        Some(&items[at])
    }

    /// Whether the line at `line_idx` (0-indexed) holds JSX tags or an expression
    /// that stand apart from text. Without an MDX parse, only a tag that opens an
    /// element is known, from the line below it.
    pub(crate) fn is_jsx_flow_line(&self, line_idx: usize) -> bool {
        let depth = |info: &LineInfo| info.jsx_element.map_or(0, |element| element.depth);
        self.lines.get(line_idx).is_some_and(|line| {
            line.is_mdx_flow
                || self
                    .lines
                    .get(line_idx + 1)
                    .is_some_and(|next| depth(next) > depth(line))
        })
    }

    /// The items of [`Self::jsx_list_item`] without an MDX parse: which items form
    /// a list is read from the list blocks and the columns of the lines between them.
    fn compute_jsx_list_items(&self) -> Vec<JsxListItem> {
        if !self.flavor.supports_jsx() {
            return Vec::new();
        }
        let mut items = Vec::new();
        for block in &self.list_blocks {
            // Each element holds lists of its own: the first item of the list open
            // in it, and the column where the content of its last item starts.
            let mut open_lists: HashMap<types::JsxElement, (usize, usize)> = HashMap::new();
            let mut next_line = block.start_line;
            for &line in &block.item_lines {
                let Some(info) = self.lines.get(line.wrapping_sub(1)) else {
                    continue;
                };
                // A tag or a line after a blank one that stands left of that column is
                // not in the item, so it ends the list.
                for between_idx in next_line.wrapping_sub(1)..line - 1 {
                    let Some(between) = self.lines.get(between_idx) else {
                        continue;
                    };
                    let starts_block =
                        (between_idx > 0 && self.lines[between_idx - 1].is_blank) || self.is_jsx_flow_line(between_idx);
                    if starts_block
                        && !between.is_blank
                        && let Some(element) = between.jsx_element
                        && let Some(&(_, content_column)) = open_lists.get(&element)
                    {
                        let text = between.content(self.content);
                        let block = text.trim_start_matches([' ', '\t', '>']);
                        if visual_column_at_byte(text, text.len() - block.len()) < content_column {
                            open_lists.remove(&element);
                        }
                    }
                }
                next_line = line + 1;
                if let (Some(element), Some(item)) = (info.list_element(), &info.list_item) {
                    let column = |at| visual_column_at_byte(info.content(self.content), at);
                    let content = column(item.content_column);
                    let list = open_lists.entry(element).or_insert((line, content));
                    // An item that is not nested in the last one is its sibling.
                    let nested = column(item.marker_column) >= list.1;
                    if !nested {
                        list.1 = content;
                    }
                    items.push(JsxListItem {
                        line,
                        root: list.0,
                        nested,
                    });
                }
            }
        }
        items.sort_unstable_by_key(|item| item.line);
        items
    }

    /// The width of the quote prefix (`> `) that a list item line carries when
    /// the quote wraps its JSX component; list columns are measured after it.
    #[must_use]
    pub fn jsx_list_quote_prefix_width(&self, line_num: usize) -> usize {
        let Some(info) = self.lines.get(line_num.wrapping_sub(1)) else {
            return 0;
        };
        let Some(quote) = info.blockquote.as_ref() else {
            return 0;
        };
        // Each quote level is a `>` and at most one space or tab after it.
        let mut width = quote.marker_column;
        let mut chars = info.content(self.content).chars().skip(width).peekable();
        for _ in 0..quote.nesting_level {
            if chars.next() != Some('>') {
                break;
            }
            width += 1;
            if chars.next_if(|c| matches!(c, ' ' | '\t')).is_some() {
                width += 1;
            }
        }
        width
    }

    /// Borrow the document's parsed list blocks and their item iterators.
    #[must_use]
    pub fn parsed_list_blocks(&self) -> ParsedListBlocks<'_> {
        ParsedListBlocks::new(&self.list_blocks, &self.lines)
    }

    /// The item lines of `block` grouped into the lists they form, one group
    /// per list as CommonMark nests them, in source order, so siblings can be
    /// compared without the nested items that sit between them.
    #[must_use]
    pub fn list_block_item_groups(&self, block: &ListBlock) -> Vec<Vec<usize>> {
        list_blocks::item_lines_by_list(self.content, &self.lines, block)
    }

    /// The list depth of every list item line in the document as `(line,
    /// depth)`: how many lists enclose the list the item sits in, as
    /// CommonMark nests containers (an item nests in the item whose content
    /// column it reaches, whatever width that is written with). Ordered lists
    /// count. The whole document is walked at once, because the block tracker
    /// may end a block before a list that is nested in its last item.
    #[must_use]
    pub fn list_item_depths(&self) -> Vec<(usize, usize)> {
        list_blocks::item_depths(self.content, &self.lines, &self.list_blocks)
    }

    /// Whether the document contains any parsed list items.
    #[must_use]
    pub fn has_list_items(&self) -> bool {
        !self.document_lines().list_items.is_empty()
    }

    /// Whether the document contains any parsed unordered-list items.
    #[must_use]
    pub fn has_unordered_list_items(&self) -> bool {
        self.document_lines().has_unordered_items
    }

    pub(crate) fn ordered_lists_for_lint(&self) -> CommonMarkOrderedLists<'_> {
        match &self.mdx_ordered_lists {
            Some(lists) => CommonMarkOrderedLists::new(lists, &self.lines),
            None => self.commonmark_ordered_lists(),
        }
    }

    /// Borrow ordered lists using the membership and start values determined by CommonMark.
    #[must_use]
    pub fn commonmark_ordered_lists(&self) -> CommonMarkOrderedLists<'_> {
        let lists = self.commonmark_ordered_lists_cache.get_or_init(|| {
            use document_parser::blocks::BlockKind;
            let mut lists = Vec::new();
            if self.list_start_values.is_empty() {
                return lists;
            }
            // List IDs are assigned in opening-event order. Each item event
            // belongs to the innermost open list, even on a shared source line.
            let mut next_list_id = 0;
            let mut stack = Vec::new();
            for (kind, range) in &self.parser_blocks().events {
                match kind {
                    BlockKind::ListStart => {
                        stack.push(self.list_start_values.get(&next_list_id).map(|&start_value| {
                            let index = lists.len();
                            lists.push(CommonMarkOrderedListInfo {
                                start_value,
                                items: Vec::new(),
                            });
                            index
                        }));
                        next_list_id += 1;
                    }
                    BlockKind::ListEnd => {
                        stack.pop();
                    }
                    BlockKind::ItemStart => {
                        if let Some(&Some(index)) = stack.last()
                            && let Some(item) = OrderedItemSource::at(self.content, &self.lines, range.start)
                            && self.lines[item.line_num - 1].list_item.is_some()
                        {
                            lists[index].items.push(item);
                        }
                    }
                    _ => {}
                }
            }
            lists.retain(|list| !list.items.is_empty());
            lists
        });
        CommonMarkOrderedLists::new(lists, &self.lines)
    }

    /// Iterate over every heading recognized in the rendered document.
    ///
    /// This includes top-level ATX and Setext headings, ATX headings nested in
    /// blockquotes, and malformed top-level ATX headings retained for
    /// diagnostics. Code blocks, front matter, raw HTML blocks, and
    /// flavor-specific non-Markdown regions are excluded during parsing;
    /// explicitly Markdown-enabled HTML containers remain eligible.
    #[must_use]
    pub fn headings(&self) -> ParsedHeadingsIter<'_> {
        ParsedHeadingsIter::new(
            &self.lines,
            &self.blockquote_headings,
            &self.document_lines().parsed_headings,
        )
    }

    /// Return the parsed heading on a 1-indexed source line, if any.
    #[must_use]
    pub fn heading_on_line(&self, line_num: usize) -> Option<ParsedHeading<'_>> {
        let idx = line_num.checked_sub(1)?;
        let line_info = self.lines.get(idx)?;
        let (heading, blockquote_depth) = match line_info.heading.as_deref() {
            Some(heading) => (heading, 0),
            None => (
                self.blockquote_headings.get(idx)?.as_deref()?,
                line_info.blockquote.as_ref().map_or(1, |bq| bq.nesting_level),
            ),
        };
        Some(ParsedHeading {
            line_num,
            heading,
            line_info,
            text_line_infos: &self.lines[idx + 1 - heading.text_lines..=idx],
            blockquote_depth,
        })
    }
}

/// The lines of `text`, which has the line layout `lines` and `offsets` give.
fn lines_at<'t>(text: &'t str, offsets: &[usize], lines: &[&str]) -> Vec<&'t str> {
    lines
        .iter()
        .zip(offsets)
        .map(|(line, &offset)| &text[offset..offset + line.len()])
        .collect()
}

/// `lines` with the first `front_matter_end` of them empty. Front matter is
/// metadata, so markup written in it opens and closes nothing on the page.
fn without_front_matter<'a, 't>(lines: &'a [&'t str], front_matter_end: usize) -> Cow<'a, [&'t str]> {
    if front_matter_end == 0 {
        return Cow::Borrowed(lines);
    }
    let mut lines = lines.to_vec();
    let end = front_matter_end.min(lines.len());
    lines[..end].fill("");
    Cow::Owned(lines)
}

/// The range an unclosed `<!--` hides when it opens a block the parser missed.
///
/// A MkDocs admonition or a `<div markdown>` body is rendered as markdown in its
/// own right, so a `<!--` starting one of its lines opens an HTML block there
/// just as it would at the top level. The parser has no notion of either
/// container, reads the body as indented code or as a lazy paragraph
/// continuation, and so reports no block for the opener to run to the end of.
///
/// The block ends where the container's body ends, which is what CommonMark
/// gives an unclosed comment in any other container. An opener that is not the
/// first thing on its line is inline HTML and opens nothing, here as anywhere.
fn container_comment_range(
    opener: usize,
    containers: &flavor_detection::ContainerLines,
    lines: &[types::LineInfo],
    content: &str,
) -> Option<crate::utils::skip_context::ByteRange> {
    let line_index = lines
        .partition_point(|line| line.byte_offset <= opener)
        .checked_sub(1)?;
    let line = lines.get(line_index)?;
    if line.byte_offset + line.indent != opener {
        return None;
    }
    if !containers.is_container_body(line_index) {
        return None;
    }
    let end_line = lines.get(containers.body_end_line(line_index)?)?;
    Some(crate::utils::skip_context::ByteRange {
        start: opener,
        end: (end_line.byte_offset + end_line.byte_len).min(content.len()),
    })
}

/// Parser-detected definition lists, converted from byte ranges to lines
#[derive(Debug)]
struct DefinitionListLines {
    /// Items of outermost lists as inclusive 1-indexed line ranges, sorted and
    /// disjoint, nested items merged into the item holding them
    outer: Vec<(usize, usize)>,
    /// Terms as inclusive 1-indexed line ranges, sorted and disjoint
    terms: Vec<(usize, usize)>,
    /// Definition texts, sorted and disjoint
    texts: Vec<DefinitionText>,
}

impl DefinitionListLines {
    fn new(
        line_offsets: &[usize],
        items: &[(usize, usize)],
        terms: &[(usize, usize)],
        texts: &[crate::utils::code_block_utils::DefinitionTextDetail],
    ) -> Self {
        // A range's end is exclusive and can sit just past the newline ending
        // its last line, so the last line is the one holding the byte before it.
        let line_of = |byte: usize| line_offsets.partition_point(|&offset| offset <= byte).max(1);
        let last_line_of = |start: usize, end: usize| line_of(end.saturating_sub(1).max(start));

        // Items arrive in document order, a nested item after the item holding
        // it, so each merges into the last range when it starts inside it.
        let mut outer: Vec<(usize, usize)> = Vec::new();
        for &(start, end) in items {
            let (start_line, end_line) = (line_of(start), last_line_of(start, end));
            match outer.last_mut() {
                Some(last) if start_line <= last.1 => last.1 = last.1.max(end_line),
                _ => outer.push((start_line, end_line)),
            }
        }
        let terms = terms
            .iter()
            .map(|&(start, end)| (line_of(start), last_line_of(start, end)))
            .collect();

        let texts = texts
            .iter()
            .map(|text| {
                let start_line = line_of(text.start);
                let line_start = line_offsets[start_line - 1];
                let on_marker_line = line_of(text.definition_start) == start_line;
                DefinitionText {
                    start_line,
                    end_line: last_line_of(text.start, text.end),
                    marker_prefix_len: on_marker_line.then(|| text.start - line_start),
                }
            })
            .collect();

        Self { outer, terms, texts }
    }
}

/// Whether `pos` lies in one of `details`, which are sorted and disjoint.
fn in_details(details: &[CodeBlockDetail], pos: usize) -> bool {
    let next = details.partition_point(|detail| detail.start <= pos);
    next > 0 && pos < details[next - 1].end
}

/// Mark each line that starts in one of `ranges`, which are whole lines, as code.
fn mark_code_lines(lines: &mut [LineInfo], line_offsets: &[usize], ranges: &[(usize, usize)]) {
    for &(start, end) in ranges {
        let first = line_offsets.partition_point(|&offset| offset < start);
        let last = line_offsets.partition_point(|&offset| offset < end);
        for line in lines.iter_mut().take(last).skip(first) {
            line.in_code_block = true;
        }
    }
}

/// Detect footnote definitions and mark their continuation lines.
///
/// Uses pulldown-cmark to find footnote definition ranges and the code blocks
/// within them, then sets `in_footnote_definition` on all lines of a definition
/// and leaves `in_code_block` only on those of its code blocks. A parse that knows
/// no footnotes takes every indented continuation line for code.
///
/// An indented line that is not marked as code before this is the text of another
/// container, such as an admonition of MkDocs, and stays that. MDX has no indented code.
fn detect_footnote_definitions(
    body: crate::utils::parser_options::MarkdownBody<'_>,
    flavor: MarkdownFlavor,
    lines: &mut [types::LineInfo],
    line_offsets: &[usize],
    labels: &mut Vec<String>,
    starts: &mut Vec<usize>,
    definitions: &mut Vec<std::ops::Range<usize>>,
) {
    use pulldown_cmark::{CodeBlockKind, Event, Tag, TagEnd};

    // A footnote definition must begin with this literal prefix.
    if !body.text().contains("[^") {
        return;
    }

    let options = crate::utils::parser_options::rumdl_parser_options_for(body.text());
    let parser = body.events(options);

    // Collect footnote ranges and the ranges of the code blocks within them
    let mut footnote_ranges: Vec<(usize, usize)> = Vec::new();
    let mut fenced_code_ranges: Vec<(usize, usize)> = Vec::new();
    let mut indented_code_ranges: Vec<(usize, usize)> = Vec::new();
    let mut in_footnote = false;

    for (event, range) in parser {
        match event {
            Event::Start(Tag::FootnoteDefinition(id)) => {
                labels.push(id.into_string());
                in_footnote = true;
                footnote_ranges.push((range.start, range.end));
            }
            Event::End(TagEnd::FootnoteDefinition) => {
                in_footnote = false;
            }
            Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(_))) if in_footnote => {
                fenced_code_ranges.push((range.start, range.end));
            }
            Event::Start(Tag::CodeBlock(CodeBlockKind::Indented)) if in_footnote && !flavor.supports_jsx() => {
                indented_code_ranges.push((range.start, range.end));
            }
            _ => {}
        }
    }

    let byte_to_line = |byte_offset: usize| -> usize {
        line_offsets
            .partition_point(|&offset| offset <= byte_offset)
            .saturating_sub(1)
    };

    let line_count = lines.len();
    let lines_of = |&(start, end): &(usize, usize)| {
        byte_to_line(start)..line_offsets.partition_point(|&offset| offset < end).min(line_count)
    };
    let mut code_lines: Vec<usize> = indented_code_ranges.iter().flat_map(lines_of).collect();
    code_lines.retain(|&line| lines[line].in_code_block);
    code_lines.extend(fenced_code_ranges.iter().flat_map(lines_of));

    // Mark footnote definition lines
    for range in &footnote_ranges {
        let std::ops::Range {
            start: start_line,
            end: end_line,
        } = lines_of(range);
        starts.push(start_line);

        // The end of a parsed definition can include the indentation
        // before the next marker. Keep both parts of a shared line in
        // one scan, leaving definitions on distinct lines independent.
        if let Some(outer) = definitions.last_mut()
            && start_line < outer.end
        {
            outer.end = outer.end.max(end_line);
        } else if start_line < end_line {
            definitions.push(start_line..end_line);
        }
        for line in &mut lines[start_line..end_line] {
            line.in_footnote_definition = true;
            line.in_code_block = false;
        }
    }

    for line in code_lines {
        lines[line].in_code_block = true;
    }
}
