use pulldown_cmark::LinkType;
use std::borrow::Cow;
use std::ops::Range;

/// A JSX element that holds blocks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct JsxElement {
    /// Unique in the document.
    pub(crate) id: usize,
    /// From 1, and larger than that of the elements around it.
    pub(crate) depth: usize,
}

/// A list item in the content of a JSX element. Lines are 1-indexed.
#[derive(Debug, Clone, Copy)]
pub(crate) struct JsxListItem {
    pub(crate) line: usize,
    /// The first item of the outermost list around it in that element.
    pub(crate) root: usize,
    /// Whether it is in an item of that list rather than in the list itself.
    pub(crate) nested: bool,
}

/// Pre-computed information about a line
#[derive(Debug, Clone)]
pub struct LineInfo {
    /// Byte offset where this line starts in the document
    pub byte_offset: usize,
    /// Length of the line in bytes (without newline)
    pub byte_len: usize,
    /// Number of bytes of leading spaces and tabs (for substring extraction)
    pub indent: usize,
    /// Visual column width of leading whitespace (with proper tab expansion)
    /// Per CommonMark, tabs expand to the next column that is a multiple of 4.
    /// Use this for numeric comparisons like checking for indented code blocks (>= 4).
    pub visual_indent: usize,
    /// Whether the line is blank (empty or only whitespace)
    pub is_blank: bool,
    /// Whether this line is inside a code block
    pub in_code_block: bool,
    /// Whether this line is inside front matter
    pub in_front_matter: bool,
    /// Whether this line is inside an HTML block
    pub in_html_block: bool,
    /// Whether this line is part of a list block (precomputed for O(1) lookup)
    pub in_list_block: bool,
    /// Whether this line is part of a table block (precomputed for O(1) lookup)
    pub in_table_block: bool,
    /// Whether this line is inside an HTML comment
    pub in_html_comment: bool,
    /// List item information if this line starts a list item
    /// Boxed to reduce LineInfo size: most lines are not list items
    pub list_item: Option<Box<ListItemInfo>>,
    /// Heading information if this line is a heading: an ATX heading line, or
    /// the last text line of a setext heading, whose underline is the line after
    /// Boxed to reduce LineInfo size: most lines are not headings
    ///
    /// Only CommonMark headings are recorded. A line like `#Heading`, with no
    /// space after its `#`s, renders as paragraph text and is recorded in
    /// `atx_missing_space` instead.
    pub heading: Option<Box<HeadingInfo>>,
    /// Set when the line is shaped like an ATX heading but has no space after
    /// its `#`s (`#Heading`, `##x`, `#tag`). CommonMark reads it as paragraph
    /// text, and so does every rule except the ones reporting the missing
    /// space. Unset on a line that is text of a setext heading, where the `#`
    /// is part of the heading text.
    pub atx_missing_space: Option<AtxMissingSpace>,
    /// Whether the line holds text of a setext heading: one of the lines of the
    /// paragraph the underline below them makes a heading of. The heading is
    /// recorded in `heading` on the last of those lines, with `text_lines`
    /// counting them. A setext heading inside a blockquote is reported through
    /// `headings()` and leaves this unset, as it leaves `heading` unset.
    pub is_setext_heading_text: bool,
    /// The container a heading sits in, recorded on every line of the heading
    /// (an ATX line, or the text lines and underline of a setext heading) and
    /// `None` on every other line. Read it through
    /// [`LintContext::heading_container`](super::LintContext::heading_container).
    pub heading_container: Option<HeadingContainer>,
    /// Blockquote information if this line is a blockquote
    /// Boxed to reduce LineInfo size: most lines are not blockquotes
    pub blockquote: Option<Box<BlockquoteInfo>>,
    /// Whether this line is inside a mkdocstrings autodoc block
    pub in_mkdocstrings: bool,
    /// Whether this line is part of an ESM import/export block (MDX only)
    pub in_esm_block: bool,
    /// Whether this line is a continuation of a multi-line code span from a previous line
    pub in_code_span_continuation: bool,
    /// Whether this line is a horizontal rule (---, ***, ___, etc.)
    /// Pre-computed for consistent detection across all rules
    pub is_horizontal_rule: bool,
    /// Whether this line is inside a math block ($$ ... $$)
    pub in_math_block: bool,
    /// Whether this line is inside a Pandoc/Quarto div block (::: ... :::)
    pub in_pandoc_div: bool,
    /// Whether this line is a Quarto/Pandoc div marker (opening ::: {.class} or closing :::)
    /// Analogous to `is_horizontal_rule` — marks structural delimiters that are not paragraph text
    pub is_div_marker: bool,
    /// Whether the line is the marker of a container whose body is Markdown: a
    /// MkDocs admonition or content tab opener, a PyMdown block fence, or a MyST
    /// colon fence. Like `is_div_marker`, a structural delimiter rather than
    /// paragraph text: the body below the marker is the container's own content,
    /// not a continuation of the marker line.
    pub is_container_marker: bool,
    /// Whether this line contains or is inside a JSX expression (MDX only)
    pub in_jsx_expression: bool,
    /// Whether this line is inside an MDX comment {/* ... */} (MDX only)
    pub in_mdx_comment: bool,
    /// Whether this line is inside an MkDocs admonition block (!!! or ???)
    pub in_admonition: bool,
    /// Whether this line is inside an MkDocs content tab block (===)
    pub in_content_tab: bool,
    /// Whether this line is inside an HTML block with markdown attribute (MkDocs grid cards, etc.)
    pub in_mkdocs_html_markdown: bool,
    /// Whether this line is inside an HTML element whose `markdown="span"` attribute
    /// reads its content as inline Markdown only, so the line is not a table row,
    /// list item or heading
    pub in_markdown_span: bool,
    /// Whether this line is the closing tag that ends an open `markdown` element
    pub closes_markdown_element: bool,
    /// Whether this line is a definition list item (: definition)
    pub in_definition_list: bool,
    /// Whether this line is inside an Obsidian comment (%%...%% syntax, Obsidian flavor only)
    pub in_obsidian_comment: bool,
    /// Whether this line is inside a PyMdown Blocks region (/// ... ///, MkDocs flavor only),
    /// or in a code sample or raw HTML that looks like one
    pub in_pymdown_block: bool,
    /// Whether this line is inside a kramdown extension block ({::comment}...{:/comment}, {::nomarkdown}...{:/nomarkdown})
    pub in_kramdown_extension_block: bool,
    /// Whether this line is a kramdown block IAL ({:.class #id}) or ALD ({:ref: .class})
    pub is_kramdown_block_ial: bool,
    /// Whether this line is inside a JSX component block (MDX only, e.g. `<Tabs>...</Tabs>`)
    pub in_jsx_block: bool,
    /// The innermost JSX element that opened on an earlier line and is still open
    /// where this line starts. Unlike `in_jsx_block`, elements that open on this
    /// line do not count, and neither do elements in a line of text.
    pub(crate) jsx_element: Option<JsxElement>,
    /// Whether a line holds JSX flow tags or a flow expression.
    pub(crate) is_mdx_flow: bool,
    /// Whether this line is inside a footnote definition body (continuation lines)
    pub in_footnote_definition: bool,
    /// Whether this line is inside a MyST directive block (colon or backtick fence with `{name}`)
    pub in_myst_directive: bool,
    /// Whether this line is a MyST comment (`% comment`)
    pub is_myst_comment: bool,
    /// Whether this line is a MyST target (`(label)=`), the anchor of the block below it
    pub is_myst_target: bool,
    /// Whether this line is a MyST block break (`+++`, optionally followed by JSON metadata)
    pub is_myst_block_break: bool,
}

impl LineInfo {
    /// The JSX element that a list item on this line is measured in. A quote that
    /// starts in the first column wraps the component, so its items are measured
    /// after the `> ` prefix like any other; a quote indented with the component is
    /// content of the component instead.
    pub(crate) fn list_element(&self) -> Option<JsxElement> {
        self.jsx_element
            .filter(|_| self.blockquote.as_ref().is_none_or(|quote| quote.marker_column == 0))
    }

    /// Whether this line is MyST block-level syntax that holds no prose: a `%`
    /// comment, a `(label)=` target or a `+++` block break. Each ends the
    /// paragraph above it, and what it holds is a label, metadata or a note
    /// rather than text for a proofreading or reflow rule to read.
    pub fn is_myst_structural_line(&self) -> bool {
        self.is_myst_comment || self.is_myst_target || self.is_myst_block_break
    }

    /// Get the line content as a string slice from the source document
    pub fn content<'a>(&self, source: &'a str) -> &'a str {
        &source[self.byte_offset..self.byte_offset + self.byte_len]
    }

    /// Check if this line is inside MkDocs-specific indented content (admonitions, tabs, or markdown HTML).
    /// This content uses 4-space indentation which pulldown-cmark would interpret as code blocks,
    /// but in MkDocs flavor it's actually container content that should be preserved.
    #[inline]
    pub fn in_mkdocs_container(&self) -> bool {
        self.in_admonition || self.in_content_tab || self.in_mkdocs_html_markdown
    }

    /// Whether this line could be part of a paragraph block (CommonMark `paragraph` token).
    ///
    /// Returns true for ordinary prose lines, including those inside blockquotes and list items.
    /// Returns false for lines that belong to non-paragraph blocks: headings, code blocks,
    /// HTML blocks, math blocks, horizontal rules, front matter, structural div markers, and
    /// flavor-specific extension blocks. This is the per-line view; cross-line constructs like
    /// setext underlines aren't visible here and need additional context to detect.
    ///
    /// Used by rules (e.g. MD009 strict mode) that need to distinguish "trailing whitespace
    /// could produce a meaningful `<br>`" from "trailing whitespace is on a structural boundary."
    #[inline]
    pub fn is_paragraph_context(&self) -> bool {
        !self.in_code_block
            && !self.in_front_matter
            && !self.in_html_block
            && !self.in_html_comment
            && !self.in_math_block
            && !self.is_horizontal_rule
            && !self.is_div_marker
            && !self.in_pymdown_block
            && !self.in_kramdown_extension_block
            && !self.is_kramdown_block_ial
            && !self.is_myst_structural_line()
            && self.heading.is_none()
    }

    /// Whether the line sits in a flavor container whose body is ordinary
    /// Markdown: a fenced div, a MyST directive, a MkDocs admonition or
    /// content tab, an mkdocstrings block, a PyMdown block, a kramdown
    /// extension block, or an HTML block opted in with `markdown="1"`.
    ///
    /// Each flag is populated by the flavor's own detection, so a marker
    /// written in a flavor that gives it no meaning sets none of them and the
    /// line stays ordinary paragraph text. A container's opening line carries
    /// its own container's flag, so this is true on the opener as well as on
    /// the body, at every nesting depth.
    #[inline]
    pub fn in_flavor_container(&self) -> bool {
        self.in_pandoc_div
            || self.in_myst_directive
            || self.in_admonition
            || self.in_content_tab
            || self.in_mkdocstrings
            || self.in_pymdown_block
            || self.in_kramdown_extension_block
            || self.in_mkdocs_html_markdown
    }
}

/// Information about a list item
/// Text a definition-list definition holds directly, in lines
///
/// One of the definition's paragraphs, or the text of a tight definition.
/// Terms, and blocks nested in the definition, are not definition text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DefinitionText {
    /// First line of the text (1-indexed)
    pub start_line: usize,
    /// Last line of the text (1-indexed, inclusive)
    pub end_line: usize,
    /// Byte length of what precedes the text on its first line when that line
    /// is the definition's marker line: 4 for `:   text`, counting any
    /// indentation before the colon. `None` when the text starts on a later
    /// line, as a definition's second paragraph does.
    pub marker_prefix_len: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListItemInfo {
    /// The marker used (*, -, +, or number with . or ))
    pub marker: String,
    /// Whether it's ordered (true) or unordered (false)
    pub is_ordered: bool,
    /// The number for ordered lists
    pub number: Option<usize>,
    /// Column where the marker starts (0-based)
    pub marker_column: usize,
    /// Column where content after marker starts
    pub content_column: usize,
    /// The list items CommonMark opens on this line, outermost first: the item
    /// itself, then each item written on the same line inside it (`- 1. x`).
    /// Empty when the container pass did not read the line as opening an item,
    /// in which case no consumer may guess the item's columns.
    pub commonmark_items: Vec<CommonMarkItem>,
}

/// One list item as CommonMark places it, measured in visual columns (a tab
/// reaches the next multiple of four), which is how a continuation line is
/// measured against it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CommonMarkItem {
    /// Number of enclosing list items in the CommonMark container stack.
    pub nesting_depth: usize,
    /// The column the marker starts on.
    pub marker_column: usize,
    /// The column a continuation of the item's content has to reach: the start
    /// of the text after the marker, or one column past the marker when the item
    /// starts with a blank line or with five or more columns of whitespace.
    pub content_column: usize,
    /// Nothing but whitespace follows the marker on its line, so the item
    /// starts with a blank line and can hold at most one.
    pub is_empty: bool,
}

/// Heading style type
#[derive(Debug, Clone, PartialEq, schemars::JsonSchema)]
pub enum HeadingStyle {
    /// ATX style heading (# Heading)
    ATX,
    /// Setext style heading with = underline
    Setext1,
    /// Setext style heading with - underline
    Setext2,
}

/// Parsed link information
#[derive(Debug, Clone)]
pub struct ParsedLink<'a> {
    /// Line number (1-indexed)
    pub line: usize,
    /// Line the link ends on (1-indexed). A link can span lines, so `end_col` is
    /// a column of *this* line, not of `line`.
    pub end_line: usize,
    /// Start column (0-indexed) in the line
    pub start_col: usize,
    /// End column (0-indexed) in `end_line`
    pub end_col: usize,
    /// Byte offset in document
    pub byte_offset: usize,
    /// End byte offset in document
    pub byte_end: usize,
    /// Link text
    pub text: Cow<'a, str>,
    /// Link URL or reference
    pub url: Cow<'a, str>,
    /// Inline title (without surrounding delimiters), as produced by pulldown-cmark
    /// after backslash-escape handling. `None` when the link has no title or is a
    /// reference style without a matched definition.
    pub title: Option<Cow<'a, str>>,
    /// Whether this is a reference link `[text][ref]` vs inline `[text](url)`
    pub is_reference: bool,
    /// Reference ID for reference links
    pub reference_id: Option<Cow<'a, str>>,
    /// Link type from pulldown-cmark
    pub link_type: LinkType,
}

/// Information about a broken link reported by pulldown-cmark
#[derive(Debug, Clone)]
pub struct BrokenLinkInfo {
    /// The reference text that couldn't be resolved
    pub reference: String,
    /// Byte span in the source document
    pub span: std::ops::Range<usize>,
    /// The type of the broken link
    pub link_type: LinkType,
}

/// Parsed footnote reference (e.g., `[^1]`, `[^note]`)
#[derive(Debug, Clone)]
pub struct FootnoteRef {
    /// The footnote ID (without the ^ prefix)
    pub id: String,
    /// Line number (1-indexed)
    pub line: usize,
    /// Start byte offset in document
    pub byte_offset: usize,
}

/// A wiki separator cuts through a link or image. Keep the resolved
/// reference and any image path for validation, without an editable label.
pub(crate) struct ClippedLabel<'a> {
    pub line: usize,
    pub start_col: usize,
    pub span: Range<usize>,
    pub image_url: Option<Cow<'a, str>>,
    pub reference_id: Option<String>,
}

/// Parsed image information
#[derive(Debug, Clone)]
pub struct ParsedImage<'a> {
    /// Line number (1-indexed)
    pub line: usize,
    /// Line the image ends on (1-indexed). An image can span lines, so `end_col`
    /// is a column of *this* line, not of `line`.
    pub end_line: usize,
    /// Start column (0-indexed) in the line
    pub start_col: usize,
    /// End column (0-indexed) in `end_line`
    pub end_col: usize,
    /// Byte offset in document
    pub byte_offset: usize,
    /// End byte offset in document
    pub byte_end: usize,
    /// Alt text
    pub alt_text: Cow<'a, str>,
    /// Image URL or reference
    pub url: Cow<'a, str>,
    /// Inline title (without surrounding delimiters), as produced by pulldown-cmark
    /// after backslash-escape handling. `None` when the image has no title or is a
    /// reference style without a matched definition.
    pub title: Option<Cow<'a, str>>,
    /// Whether this is a reference image ![alt][ref] vs inline ![alt](url)
    pub is_reference: bool,
    /// Reference ID for reference images
    pub reference_id: Option<Cow<'a, str>>,
    /// Link type from pulldown-cmark
    pub link_type: LinkType,
}

/// Reference definition `[ref]: url "title"`
#[derive(Debug, Clone)]
pub struct ReferenceDef {
    /// Line number (1-indexed)
    pub line: usize,
    /// Reference ID (normalized to lowercase)
    pub id: String,
    /// The destination as written, with backslash escapes removed and
    /// without angle brackets
    pub url: String,
    /// The destination as the Markdown parser reads it: backslash escapes
    /// and character references resolved, without angle brackets
    pub destination: String,
    /// Optional title
    pub title: Option<String>,
    /// Byte offset where the reference definition starts
    pub byte_offset: usize,
    /// Byte offset where the reference definition ends
    pub byte_end: usize,
    /// Byte offset where the title starts (if present, includes quote)
    pub title_byte_start: Option<usize>,
    /// Byte offset where the title ends (if present, includes quote)
    pub title_byte_end: Option<usize>,
}

/// Parsed code span information
#[derive(Debug, Clone)]
pub struct CodeSpan {
    /// Line number where the code span starts (1-indexed)
    pub line: usize,
    /// Line number where the code span ends (1-indexed)
    pub end_line: usize,
    /// Start column (0-indexed) in the line
    pub start_col: usize,
    /// End column (0-indexed) in the line
    pub end_col: usize,
    /// Byte offset in document
    pub byte_offset: usize,
    /// End byte offset in document
    pub byte_end: usize,
    /// Number of backticks used (1, 2, 3, etc.)
    pub backtick_count: usize,
    /// Content inside the code span (without backticks)
    pub content: String,
}

/// Parsed code span information
#[derive(Debug, Clone)]
pub(crate) struct SourceCodeSpan {
    /// Line number where the code span starts (1-indexed)
    pub line: usize,
    /// Line number where the code span ends (1-indexed)
    pub end_line: usize,
    /// Start column (0-indexed) in the line
    pub start_col: usize,
    /// End column (0-indexed) in the line
    pub end_col: usize,
    /// Byte offset in document
    pub byte_offset: usize,
    /// End byte offset in document
    pub byte_end: usize,
    /// Number of backticks used (1, 2, 3, etc.)
    pub backtick_count: usize,
    /// Content inside the code span (without backticks)
    pub(super) content: std::ops::Range<usize>,
}

impl SourceCodeSpan {
    pub(crate) fn content<'a>(&self, source: &'a str) -> &'a str {
        &source[self.content.clone()]
    }

    pub(super) fn materialize(&self, source: &str) -> CodeSpan {
        CodeSpan {
            line: self.line,
            end_line: self.end_line,
            start_col: self.start_col,
            end_col: self.end_col,
            byte_offset: self.byte_offset,
            byte_end: self.byte_end,
            backtick_count: self.backtick_count,
            content: self.content(source).to_owned(),
        }
    }
}

/// Parsed math span information (inline $...$ or display $$...$$)
#[derive(Debug, Clone)]
pub struct MathSpan {
    /// Line number where the math span starts (1-indexed)
    pub line: usize,
    /// Line number where the math span ends (1-indexed)
    pub end_line: usize,
    /// Start column (0-indexed) in the line
    pub start_col: usize,
    /// End column (0-indexed) in the line
    pub end_col: usize,
    /// Byte offset in document
    pub byte_offset: usize,
    /// End byte offset in document
    pub byte_end: usize,
    /// Whether this is display math ($$...$$) vs inline ($...$)
    pub is_display: bool,
    /// Content inside the math delimiters
    pub content: String,
}

/// The container a heading is written in, as the CommonMark container pass of
/// heading detection settles it for the heading's whole span.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeadingContainer {
    /// No list item holds the heading: it is at the top level of the document.
    Outside,
    /// The innermost open list item holds the heading. `content_col` is the
    /// absolute visual column its content starts at (a tab reaches the next
    /// multiple of four), which a line has to be indented to for the item to
    /// keep it.
    Item { content_col: usize },
    /// A container the pass does not model (a blockquote, a footnote definition,
    /// a flavor's indented block) holds the heading, so no column can be
    /// trusted. Callers that rewrite the heading's indentation must decline.
    Unknown,
}

/// Information about a heading
#[derive(Debug, Clone)]
pub struct HeadingInfo {
    /// Heading level (1-6 for ATX, 1-2 for Setext)
    pub level: u8,
    /// Style of heading
    pub style: HeadingStyle,
    /// The heading marker (# characters or underline)
    pub marker: String,
    /// Column where the marker starts (0-based)
    pub marker_column: usize,
    /// Column where heading text starts
    pub content_column: usize,
    /// The heading text (without markers and without custom ID syntax)
    pub text: String,
    /// The text a slug is generated from: `text` with every space an anchor
    /// element left behind, for the anchor styles that slug it
    /// (`## Alpha <a id="x"></a>` is `#alpha-` on GitHub, and
    /// `## Foo <a id="x"></a> Bar` is `#foo--bar`). See
    /// `header_id_utils::HeadingText`.
    pub slug_text: String,
    /// Custom header ID if present (e.g., from {#custom-id} syntax)
    pub custom_id: Option<String>,
    /// Original heading text including custom ID syntax, exactly as CommonMark
    /// reads the heading's content: stripped of the spaces and tabs around it
    /// and of an ATX closing sequence, with any other whitespace (a no-break
    /// space, an em space) kept. `text` is the display form of the same
    /// content, without that invisible whitespace. A setext heading's is
    /// the whole paragraph its underline ends, on one line: each soft line break
    /// is the space it renders as, and a hard line break's backslash goes with
    /// its line ending.
    pub raw_text: String,
    /// How many source lines hold the heading text: one for an ATX heading, and
    /// every line of the paragraph a setext underline makes a heading of. The
    /// heading is recorded on the last of them, so the first is `text_lines - 1`
    /// lines above it.
    pub text_lines: usize,
    /// Whether it has a closing sequence (for ATX)
    pub has_closing_sequence: bool,
    /// The closing sequence if present
    pub closing_sequence: String,
}

impl HeadingInfo {
    /// Byte length of everything on the heading's first line that comes before
    /// the heading's own syntax: indentation, and the list marker when the
    /// heading opens a list item (`- ## a`, `1. a` over a `---` underline).
    /// A rewrite of the heading keeps `line[..prefix_len]` so the heading stays
    /// in the container it was written in.
    pub fn first_line_prefix_len(&self) -> usize {
        match self.style {
            HeadingStyle::ATX => self.marker_column,
            HeadingStyle::Setext1 | HeadingStyle::Setext2 => self.content_column,
        }
    }
}

/// An ATX-shaped line with no space after its opening `#`s. See
/// [`LineInfo::atx_missing_space`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AtxMissingSpace {
    /// Number of opening `#`s (1-6)
    pub level: u8,
}

/// A heading recognized in the rendered Markdown document.
///
/// Unlike [`ValidHeading`], this view includes headings inside blockquotes and
/// malformed ATX headings retained for diagnostics such as MD018. Consumers
/// can select the semantics they need without reparsing source lines.
#[derive(Debug, Clone, Copy)]
pub struct ParsedHeading<'a> {
    /// The 1-indexed number of the line the heading is recorded on: the ATX
    /// line, or the last text line of a setext heading, whose underline is the
    /// line after it.
    pub line_num: usize,
    /// Parsed heading metadata.
    pub heading: &'a HeadingInfo,
    /// Full source-line metadata of the line the heading is recorded on.
    pub line_info: &'a LineInfo,
    /// Metadata of every line holding the heading text, first to last:
    /// `line_info` alone, unless the heading is a setext heading whose
    /// paragraph spans lines.
    pub text_line_infos: &'a [LineInfo],
    /// Blockquote nesting depth, or zero for a top-level heading. A heading
    /// whose line opens a list item holding the blockquote (`- > text`) carries
    /// no `>` of its own to count, so it reports one.
    pub blockquote_depth: usize,
}

impl<'a> ParsedHeading<'a> {
    /// Whether this heading is inside a blockquote.
    #[inline]
    pub fn is_blockquote(&self) -> bool {
        self.blockquote_depth > 0
    }

    /// Whether this is a Setext-style heading.
    #[inline]
    pub fn is_setext(&self) -> bool {
        matches!(self.heading.style, HeadingStyle::Setext1 | HeadingStyle::Setext2)
    }

    /// The 1-indexed number of the first line holding the heading text.
    #[inline]
    pub fn first_line_num(&self) -> usize {
        self.line_num + 1 - self.heading.text_lines
    }

    /// Metadata of the first line holding the heading text.
    #[inline]
    pub fn first_line_info(&self) -> &'a LineInfo {
        &self.text_line_infos[0]
    }

    /// Byte range of the heading text in the document.
    ///
    /// Markers, closing ATX sequences and custom-ID syntax are excluded. The
    /// text of a setext heading is the whole paragraph its underline ends, so
    /// the range runs from the text on the paragraph's first line to the text
    /// on its last, across the line breaks and container prefixes between them.
    #[must_use]
    pub fn text_byte_range(&self, source: &str) -> Range<usize> {
        self.text_byte_range_with_flavor(source, crate::config::MarkdownFlavor::Standard)
    }

    /// Byte range of the heading text, recognizing flavor-specific marker forms.
    #[must_use]
    pub fn text_byte_range_with_flavor(&self, source: &str, flavor: crate::config::MarkdownFlavor) -> Range<usize> {
        text_byte_range(self.heading, self.text_line_infos, source, flavor)
    }

    /// Position of the heading text as `(line, column, end_line, end_column)`,
    /// 1-indexed with character columns and an exclusive end.
    ///
    /// A warning about a heading spans this range, which covers every text line
    /// of a setext heading whose paragraph spans more than one.
    #[must_use]
    pub fn text_position_range(&self, ctx: &super::LintContext) -> (usize, usize, usize, usize) {
        let range = self.text_byte_range_with_flavor(ctx.content, ctx.flavor);
        let (line, column) = ctx.offset_to_line_col(range.start);
        let (end_line, end_column) = ctx.offset_to_line_col(range.end);
        (line, column, end_line, end_column)
    }
}

/// See [`ParsedHeading::text_byte_range`].
fn text_byte_range(
    heading: &HeadingInfo,
    text_lines: &[LineInfo],
    source: &str,
    flavor: crate::config::MarkdownFlavor,
) -> Range<usize> {
    let first_line = &text_lines[0];
    let first = first_line.content(source);
    let content_start = heading.content_column.min(first.len());
    // The parser removes closing hashes and joins Setext lines before
    // recognizing one ID. A second pass over a shorter suffix can mistake
    // visible text for another ID.
    let mdx_boundary = if flavor == crate::config::MarkdownFlavor::MDX {
        crate::utils::header_id_utils::mdx_heading_id_source_start(&heading.raw_text)
    } else {
        None
    };
    // An ATX heading's text is written on its line after the marker and ends
    // before its closing sequence, the attribute list a custom ID sits in and
    // an anchor element, each of which the source is walked back over. The
    // display text locates the start when it is written as one piece; markup
    // inside it keeps the range on the whole source, which ends on a character
    // boundary whatever that markup holds.
    if matches!(heading.style, HeadingStyle::ATX) {
        let region = &first[content_start..];
        let end = if let Some(end) = mdx_boundary.filter(|&end| region.starts_with(&heading.raw_text[..end])) {
            end
        } else {
            let mut end = crate::utils::header_id_utils::heading_text_end(region);
            if heading.has_closing_sequence
                && let Some(text) = region[..end].trim_end().strip_suffix(heading.closing_sequence.as_str())
            {
                end = crate::utils::header_id_utils::heading_text_end(text);
            }
            end
        };
        let start = region[..end].find(&heading.text).unwrap_or(0);
        let offset = first_line.byte_offset + content_start;
        return offset + start..offset + end;
    }
    // A setext heading's text ends where the display text of the last line
    // holding any ends: past that line's container prefix and before the
    // attribute list a custom ID sits in or an anchor element. A line holding
    // only those is not text, so the end moves up past it, never above the
    // first line.
    let start = first_line.byte_offset + content_start;
    if let Some(boundary) = mdx_boundary {
        let mut visible = &heading.raw_text[..boundary];
        for (index, line) in text_lines.iter().enumerate() {
            let content = line.content(source);
            let prefix = if index == 0 {
                content_start
            } else if line.is_setext_heading_text {
                // In an unquoted paragraph an indented '>' is literal text.
                line.indent
            } else {
                line.blockquote.as_ref().map_or(line.indent, |quote| quote.prefix.len())
            };
            let body = &content[prefix.min(content.len())..];
            let text = body.trim_matches([' ', '\t']);
            if text.starts_with(visible) {
                let indent = body.len() - body.trim_start_matches([' ', '\t']).len();
                return start..line.byte_offset + prefix + indent + visible.len();
            }
            // A line break contributes one space to the paragraph. A hard
            // break consumes its final backslash as well.
            let Some(rest) = visible
                .strip_prefix(text)
                .or_else(|| visible.strip_prefix(text.strip_suffix('\\')?))
                .and_then(|rest| rest.strip_prefix(' '))
            else {
                break;
            };
            visible = rest;
        }
    }
    let end = text_lines
        .iter()
        .rev()
        .find_map(|line| {
            let content = line.content(source);
            let (text_start, text) = match line.blockquote.as_deref() {
                Some(quote) => (quote.prefix.len().min(content.len()), quote.content.as_str()),
                None => (line.indent, &content[line.indent..]),
            };
            let text_end = if mdx_boundary.is_some() {
                crate::utils::header_id_utils::heading_text_end_with_flavor(text, flavor)
            } else {
                crate::utils::header_id_utils::heading_text_end(text)
            };
            (text_end > 0).then(|| line.byte_offset + text_start + text_end)
        })
        .unwrap_or(start);
    start..end.max(start)
}

/// Iterator over all headings recognized in the rendered document.
pub struct ParsedHeadingsIter<'a> {
    lines: &'a [LineInfo],
    blockquote_headings: &'a [Option<Box<HeadingInfo>>],
    indices: std::slice::Iter<'a, usize>,
}

impl<'a> ParsedHeadingsIter<'a> {
    pub(super) fn new(
        lines: &'a [LineInfo],
        blockquote_headings: &'a [Option<Box<HeadingInfo>>],
        indices: &'a [usize],
    ) -> Self {
        debug_assert_eq!(lines.len(), blockquote_headings.len());
        Self {
            lines,
            blockquote_headings,
            indices: indices.iter(),
        }
    }
}

impl<'a> Iterator for ParsedHeadingsIter<'a> {
    type Item = ParsedHeading<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        for &idx in self.indices.by_ref() {
            let line_info = &self.lines[idx];
            let (heading, blockquote_depth) = if let Some(heading) = line_info.heading.as_deref() {
                (heading, 0)
            } else if let Some(heading) = self.blockquote_headings[idx].as_deref() {
                (heading, line_info.blockquote.as_ref().map_or(1, |bq| bq.nesting_level))
            } else {
                continue;
            };
            return Some(ParsedHeading {
                line_num: idx + 1,
                heading,
                line_info,
                text_line_infos: &self.lines[idx + 1 - heading.text_lines..=idx],
                blockquote_depth,
            });
        }
        None
    }
}

/// A valid heading from a filtered iteration
///
/// Every recorded heading is CommonMark-compliant; paragraph text such as
/// `#tag` or `#123` is never recorded as one.
#[derive(Debug, Clone)]
pub struct ValidHeading<'a> {
    /// The 1-indexed number of the line the heading is recorded on: the ATX
    /// line, or the last text line of a setext heading, whose underline is the
    /// line after it
    pub line_num: usize,
    /// Reference to the heading information
    pub heading: &'a HeadingInfo,
    /// Reference to the full line info of the line the heading is recorded on
    /// (for rules that need additional context)
    pub line_info: &'a LineInfo,
    /// Metadata of every line holding the heading text, first to last:
    /// `line_info` alone, unless the heading is a setext heading whose
    /// paragraph spans lines.
    pub text_line_infos: &'a [LineInfo],
}

impl<'a> ValidHeading<'a> {
    /// The 1-indexed number of the first line holding the heading text.
    #[inline]
    pub fn first_line_num(&self) -> usize {
        self.line_num + 1 - self.heading.text_lines
    }

    /// Metadata of the first line holding the heading text.
    #[inline]
    pub fn first_line_info(&self) -> &'a LineInfo {
        &self.text_line_infos[0]
    }
}

/// Iterator over the headings recorded on a document's lines, in order.
///
/// Every recorded heading is a CommonMark heading; a line like `#NoSpace` is
/// paragraph text and never appears here (MD018 reads it from
/// [`LineInfo::atx_missing_space`]).
pub struct ValidHeadingsIter<'a> {
    lines: &'a [LineInfo],
    indices: std::slice::Iter<'a, usize>,
}

impl<'a> ValidHeadingsIter<'a> {
    pub(super) fn new(lines: &'a [LineInfo], indices: &'a [usize]) -> Self {
        Self {
            lines,
            indices: indices.iter(),
        }
    }
}

impl<'a> Iterator for ValidHeadingsIter<'a> {
    type Item = ValidHeading<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        for &idx in self.indices.by_ref() {
            let line_info = &self.lines[idx];
            if let Some(heading) = line_info.heading.as_deref() {
                return Some(ValidHeading {
                    line_num: idx + 1, // Convert 0-indexed to 1-indexed
                    heading,
                    line_info,
                    text_line_infos: &self.lines[idx + 1 - heading.text_lines..=idx],
                });
            }
        }
        None
    }
}

/// Information about a blockquote line
#[derive(Debug, Clone)]
pub struct BlockquoteInfo {
    /// Nesting level (1 for >, 2 for >>, etc.)
    pub nesting_level: usize,
    /// Column where the first > starts (0-based)
    pub marker_column: usize,
    /// The blockquote prefix (e.g., "> ", ">> ", etc.)
    pub prefix: String,
    /// Content after the blockquote marker(s)
    pub content: String,
    /// Whether the line has multiple spaces after the marker
    pub has_multiple_spaces_after_marker: bool,
}

/// Information about a list block
#[derive(Debug, Clone)]
pub struct ListBlock {
    /// Line number where the list starts (1-indexed)
    pub start_line: usize,
    /// Line number where the list ends (1-indexed)
    pub end_line: usize,
    /// Whether it's ordered or unordered
    pub is_ordered: bool,
    /// The consistent marker for unordered lists (if any)
    pub marker: Option<String>,
    /// Blockquote prefix for this list (empty if not in blockquote)
    pub blockquote_prefix: String,
    /// Lines that are list items within this block
    pub item_lines: Vec<usize>,
    /// Nesting level (0 for top-level lists)
    pub nesting_level: usize,
    /// Maximum marker width seen in this block (e.g., 3 for "1. ", 4 for "10. ")
    pub max_marker_width: usize,
}

/// A borrowed list item recognized in the parsed document.
///
/// This view gives rules stable access to list syntax and its source line
/// without exposing how list items are stored inside [`LineInfo`]. Columns are
/// the parser's existing source columns; rules that need visual columns must
/// continue to apply their established tab and container policy.
#[derive(Debug, Clone, Copy)]
pub struct ParsedListItem<'a> {
    line_num: usize,
    item: &'a ListItemInfo,
    line_info: &'a LineInfo,
}

impl<'a> ParsedListItem<'a> {
    pub(super) fn new(line_num: usize, item: &'a ListItemInfo, line_info: &'a LineInfo) -> Self {
        Self {
            line_num,
            item,
            line_info,
        }
    }

    /// The 1-indexed source line containing this item.
    #[inline]
    pub fn line_num(self) -> usize {
        self.line_num
    }

    /// Full metadata for the source line containing this item.
    #[inline]
    pub fn line_info(self) -> &'a LineInfo {
        self.line_info
    }

    /// The marker as parsed (`*`, `-`, `+`, or an ordered-list marker).
    #[inline]
    pub fn marker(self) -> &'a str {
        &self.item.marker
    }

    /// The first character of the marker, if present.
    #[inline]
    pub fn marker_char(self) -> Option<char> {
        self.item.marker.chars().next()
    }

    /// Whether this is an ordered-list item.
    #[inline]
    pub fn is_ordered(self) -> bool {
        self.item.is_ordered
    }

    /// The parsed ordered-list number, when applicable.
    #[inline]
    pub fn number(self) -> Option<usize> {
        self.item.number
    }

    /// Source column where the marker starts.
    #[inline]
    pub fn marker_column(self) -> usize {
        self.item.marker_column
    }

    /// Source column where content after the marker starts.
    #[inline]
    pub fn content_column(self) -> usize {
        self.item.content_column
    }

    /// Absolute byte offset where the marker starts.
    #[inline]
    pub fn marker_byte_offset(self) -> usize {
        self.line_info.byte_offset + self.item.marker_column
    }

    /// Blockquote nesting depth, or zero outside a blockquote.
    #[inline]
    pub fn blockquote_depth(self) -> usize {
        self.line_info.blockquote.as_ref().map_or(0, |bq| bq.nesting_level)
    }

    /// Length in bytes of the normalized blockquote prefix, or zero outside a blockquote.
    #[inline]
    pub fn blockquote_prefix_len(self) -> usize {
        self.line_info.blockquote.as_ref().map_or(0, |bq| bq.prefix.len())
    }
}

/// A borrowed parsed list block and its items.
#[derive(Debug, Clone, Copy)]
pub struct ParsedListBlock<'a> {
    block: &'a ListBlock,
    lines: &'a [LineInfo],
}

impl<'a> ParsedListBlock<'a> {
    pub(super) fn new(block: &'a ListBlock, lines: &'a [LineInfo]) -> Self {
        Self { block, lines }
    }

    /// First source line in the block (1-indexed).
    #[inline]
    pub fn start_line(self) -> usize {
        self.block.start_line
    }

    /// Last source line in the block (1-indexed, inclusive).
    #[inline]
    pub fn end_line(self) -> usize {
        self.block.end_line
    }

    /// Whether the block's primary list type is ordered.
    #[inline]
    pub fn is_ordered(self) -> bool {
        self.block.is_ordered
    }

    /// Consistent unordered marker for the block, when one exists.
    #[inline]
    pub fn marker(self) -> Option<&'a str> {
        self.block.marker.as_deref()
    }

    /// Blockquote prefix shared by the block.
    #[inline]
    pub fn blockquote_prefix(self) -> &'a str {
        &self.block.blockquote_prefix
    }

    /// Parser-computed nesting level for the block.
    #[inline]
    pub fn nesting_level(self) -> usize {
        self.block.nesting_level
    }

    /// Maximum marker width in the block.
    #[inline]
    pub fn max_marker_width(self) -> usize {
        self.block.max_marker_width
    }

    /// Iterate over parsed items belonging to this block, in source order.
    pub fn items(self) -> ParsedListBlockItemsIter<'a> {
        ParsedListBlockItemsIter {
            item_lines: &self.block.item_lines,
            lines: self.lines,
            current_index: 0,
        }
    }
}

/// Borrowed collection of parsed list blocks.
#[derive(Debug, Clone, Copy)]
pub struct ParsedListBlocks<'a> {
    blocks: &'a [ListBlock],
    lines: &'a [LineInfo],
}

impl<'a> ParsedListBlocks<'a> {
    pub(super) fn new(blocks: &'a [ListBlock], lines: &'a [LineInfo]) -> Self {
        Self { blocks, lines }
    }

    #[inline]
    pub fn is_empty(self) -> bool {
        self.blocks.is_empty()
    }

    #[inline]
    pub fn len(self) -> usize {
        self.blocks.len()
    }

    pub fn get(self, index: usize) -> Option<ParsedListBlock<'a>> {
        self.blocks
            .get(index)
            .map(|block| ParsedListBlock::new(block, self.lines))
    }

    pub fn iter(self) -> ParsedListBlocksIter<'a> {
        ParsedListBlocksIter {
            blocks: self.blocks.iter(),
            lines: self.lines,
        }
    }
}

impl<'a> IntoIterator for ParsedListBlocks<'a> {
    type Item = ParsedListBlock<'a>;
    type IntoIter = ParsedListBlocksIter<'a>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

pub struct ParsedListBlocksIter<'a> {
    blocks: std::slice::Iter<'a, ListBlock>,
    lines: &'a [LineInfo],
}

impl<'a> Iterator for ParsedListBlocksIter<'a> {
    type Item = ParsedListBlock<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        self.blocks.next().map(|block| ParsedListBlock::new(block, self.lines))
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        self.blocks.size_hint()
    }
}

impl ExactSizeIterator for ParsedListBlocksIter<'_> {}

pub struct ParsedListBlockItemsIter<'a> {
    item_lines: &'a [usize],
    lines: &'a [LineInfo],
    current_index: usize,
}

impl<'a> Iterator for ParsedListBlockItemsIter<'a> {
    type Item = ParsedListItem<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        while let Some(&line_num) = self.item_lines.get(self.current_index) {
            self.current_index += 1;
            let Some(line_index) = line_num.checked_sub(1) else {
                continue;
            };
            let Some(line_info) = self.lines.get(line_index) else {
                continue;
            };
            if let Some(item) = line_info.list_item.as_deref() {
                return Some(ParsedListItem::new(line_num, item, line_info));
            }
        }
        None
    }
}

pub struct ParsedListItemsIter<'a> {
    lines: &'a [LineInfo],
    indices: std::slice::Iter<'a, usize>,
}

impl<'a> ParsedListItemsIter<'a> {
    pub(super) fn new(lines: &'a [LineInfo], indices: &'a [usize]) -> Self {
        Self {
            lines,
            indices: indices.iter(),
        }
    }
}

impl<'a> Iterator for ParsedListItemsIter<'a> {
    type Item = ParsedListItem<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        for &idx in self.indices.by_ref() {
            let line_info = &self.lines[idx];
            if let Some(item) = line_info.list_item.as_deref() {
                return Some(ParsedListItem::new(idx + 1, item, line_info));
            }
        }
        None
    }
}

/// Cached CommonMark membership for one ordered list.
#[derive(Debug, Clone)]
pub(super) struct CommonMarkOrderedListInfo {
    pub(super) start_value: u64,
    pub(super) items: Vec<OrderedItemSource>,
}

#[derive(Debug, Clone)]
pub(super) struct OrderedItemSource {
    pub(super) line_num: usize,
    // Most markers already live on their line. A second marker on the same
    // line, or one only recognized by MDX, needs its own source columns.
    marker: Option<Box<ListItemInfo>>,
}

impl OrderedItemSource {
    pub(super) fn at(content: &str, lines: &[LineInfo], start: usize) -> Option<Self> {
        let line_num = lines.partition_point(|line| line.byte_offset <= start);
        let line = lines.get(line_num.checked_sub(1)?)?;
        let col = start - line.byte_offset;
        let marker = if line
            .list_item
            .as_deref()
            .is_some_and(|item| item.is_ordered && item.marker_column == col)
        {
            None
        } else {
            Some(Box::new(super::line_computation::list_item_info(
                line.content(content).get(col..)?,
                col,
                true,
            )?))
        };
        Some(Self { line_num, marker })
    }
}

/// A borrowed ordered list as grouped by the document parser.
///
/// This grouping is independent of visual list blocks: nested ordered lists
/// have their own membership and start value even when their source lines are
/// interleaved with the parent list.
#[derive(Debug, Clone, Copy)]
pub struct CommonMarkOrderedList<'a> {
    list: &'a CommonMarkOrderedListInfo,
    lines: &'a [LineInfo],
}

impl<'a> CommonMarkOrderedList<'a> {
    pub(super) fn new(list: &'a CommonMarkOrderedListInfo, lines: &'a [LineInfo]) -> Self {
        Self { list, lines }
    }

    /// The starting number recorded by the parser.
    #[inline]
    pub fn start_value(self) -> u64 {
        self.list.start_value
    }

    /// Iterate over this list's ordered items in source order.
    pub fn items(self) -> CommonMarkOrderedListItemsIter<'a> {
        CommonMarkOrderedListItemsIter {
            items: self.list.items.iter(),
            lines: self.lines,
        }
    }
}

/// Borrowed collection of CommonMark-grouped ordered lists in source order.
#[derive(Debug, Clone, Copy)]
pub struct CommonMarkOrderedLists<'a> {
    lists: &'a [CommonMarkOrderedListInfo],
    lines: &'a [LineInfo],
}

impl<'a> CommonMarkOrderedLists<'a> {
    pub(super) fn new(lists: &'a [CommonMarkOrderedListInfo], lines: &'a [LineInfo]) -> Self {
        Self { lists, lines }
    }

    /// Whether the document has no CommonMark-grouped ordered lists.
    #[inline]
    pub fn is_empty(self) -> bool {
        self.lists.is_empty()
    }

    /// Number of CommonMark-grouped ordered lists in the document.
    #[inline]
    pub fn len(self) -> usize {
        self.lists.len()
    }

    /// Return a list by source-order index.
    pub fn get(self, index: usize) -> Option<CommonMarkOrderedList<'a>> {
        self.lists
            .get(index)
            .map(|list| CommonMarkOrderedList::new(list, self.lines))
    }

    /// Iterate over ordered lists in the order of their first source item.
    pub fn iter(self) -> CommonMarkOrderedListsIter<'a> {
        CommonMarkOrderedListsIter {
            lists: self.lists.iter(),
            lines: self.lines,
        }
    }
}

impl<'a> IntoIterator for CommonMarkOrderedLists<'a> {
    type Item = CommonMarkOrderedList<'a>;
    type IntoIter = CommonMarkOrderedListsIter<'a>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

/// Iterator over CommonMark-grouped ordered lists.
pub struct CommonMarkOrderedListsIter<'a> {
    lists: std::slice::Iter<'a, CommonMarkOrderedListInfo>,
    lines: &'a [LineInfo],
}

impl<'a> Iterator for CommonMarkOrderedListsIter<'a> {
    type Item = CommonMarkOrderedList<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        self.lists
            .next()
            .map(|list| CommonMarkOrderedList::new(list, self.lines))
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        self.lists.size_hint()
    }
}

impl ExactSizeIterator for CommonMarkOrderedListsIter<'_> {}

/// Iterator over the parsed items in one CommonMark ordered list.
pub struct CommonMarkOrderedListItemsIter<'a> {
    items: std::slice::Iter<'a, OrderedItemSource>,
    lines: &'a [LineInfo],
}

impl<'a> Iterator for CommonMarkOrderedListItemsIter<'a> {
    type Item = ParsedListItem<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        self.items.find_map(|source| {
            let line = &self.lines[source.line_num - 1];
            let item = source.marker.as_deref().or(line.list_item.as_deref())?;
            Some(ParsedListItem::new(source.line_num, item, line))
        })
    }
}

/// Character frequency data for fast content analysis
#[derive(Debug, Clone, Default)]
pub struct CharFrequency {
    /// Count of # characters (headings)
    pub hash_count: usize,
    /// Count of * characters (emphasis, lists, horizontal rules)
    pub asterisk_count: usize,
    /// Count of _ characters (emphasis, horizontal rules)
    pub underscore_count: usize,
    /// Count of - characters (lists, horizontal rules, setext headings)
    pub hyphen_count: usize,
    /// Count of + characters (lists)
    pub plus_count: usize,
    /// Count of > characters (blockquotes)
    pub gt_count: usize,
    /// Count of | characters (tables)
    pub pipe_count: usize,
    /// Count of [ characters (links, images)
    pub bracket_count: usize,
    /// Count of ` characters (code spans, code blocks)
    pub backtick_count: usize,
    /// Count of < characters (HTML tags, autolinks)
    pub lt_count: usize,
    /// Count of ! characters (images)
    pub exclamation_count: usize,
    /// Count of newline characters
    pub newline_count: usize,
}

/// Pre-parsed HTML tag information
#[derive(Debug, Clone)]
pub struct HtmlTag {
    /// Line number (1-indexed)
    pub line: usize,
    /// Start column (0-indexed) in the line
    pub start_col: usize,
    /// End column (0-indexed) in the line
    pub end_col: usize,
    /// Byte offset in document
    pub byte_offset: usize,
    /// End byte offset in document
    pub byte_end: usize,
    /// Tag name (e.g., "div", "img", "br")
    pub tag_name: String,
    /// Whether it's a closing tag (`</tag>`)
    pub is_closing: bool,
    /// Whether it's self-closing (`<tag />`)
    pub is_self_closing: bool,
}

/// Pre-parsed emphasis span information
#[derive(Debug, Clone)]
pub struct EmphasisSpan {
    /// Line number (1-indexed)
    pub line: usize,
    /// Start column (0-indexed) in the line
    pub start_col: usize,
    /// End column (0-indexed) in the line
    pub end_col: usize,
    /// Byte offset in document
    pub byte_offset: usize,
    /// End byte offset in document
    pub byte_end: usize,
    /// Type of emphasis ('*' or '_')
    pub marker: char,
    /// Whether this span is strong emphasis (`**`/`__`) rather than ordinary emphasis (`*`/`_`)
    pub is_strong: bool,
    /// Content inside the emphasis
    pub content: String,
}

/// Pre-parsed emphasis span information
#[derive(Debug, Clone)]
pub(crate) struct SourceEmphasisSpan {
    /// Line number (1-indexed)
    pub line: usize,
    /// Start column (0-indexed) in the line
    pub start_col: usize,
    /// End column (0-indexed) in the line
    pub end_col: usize,
    /// Byte offset in document
    pub byte_offset: usize,
    /// End byte offset in document
    pub byte_end: usize,
    /// Type of emphasis ('*' or '_')
    pub marker: char,
    /// Whether this span is strong emphasis (`**`/`__`) rather than ordinary emphasis (`*`/`_`)
    pub is_strong: bool,
}

impl SourceEmphasisSpan {
    pub(super) fn materialize(&self, source: &str) -> EmphasisSpan {
        let width = if self.is_strong { 2 } else { 1 };
        let start = self.byte_offset + width;
        let end = self.byte_end.saturating_sub(width);
        EmphasisSpan {
            line: self.line,
            start_col: self.start_col,
            end_col: self.end_col,
            byte_offset: self.byte_offset,
            byte_end: self.byte_end,
            marker: self.marker,
            is_strong: self.is_strong,
            content: source.get(start..end).unwrap_or("").to_owned(),
        }
    }
}

/// Pre-parsed bare URL information (not in links)
#[derive(Debug, Clone)]
pub struct BareUrl {
    /// Line number (1-indexed)
    pub line: usize,
    /// Start column (0-indexed) in the line
    pub start_col: usize,
    /// End column (0-indexed) in the line
    pub end_col: usize,
    /// Byte offset in document
    pub byte_offset: usize,
    /// End byte offset in document
    pub byte_end: usize,
    /// The URL string
    pub url: String,
}

/// A lazy continuation line detected by pulldown-cmark.
///
/// Lazy continuation occurs when text continues a list item paragraph but with less
/// indentation than expected.
#[derive(Debug, Clone)]
pub struct LazyContLine {
    /// 1-indexed line number
    pub line_num: usize,
    /// Expected indentation
    pub expected_indent: usize,
    /// Current indentation
    pub current_indent: usize,
    /// Blockquote nesting level
    pub blockquote_level: usize,
}

/// Check if a line is a horizontal rule (---, ***, ___) per CommonMark spec.
/// CommonMark rules for thematic breaks (horizontal rules):
/// - May have 0-3 spaces of leading indentation (but NOT tabs)
/// - Must have 3+ of the same character (-, *, or _)
/// - May have spaces between characters
/// - No other characters allowed
pub fn is_horizontal_rule_line(line: &str) -> bool {
    if !matches!(line.as_bytes().first(), Some(b'-' | b'*' | b'_' | b' ' | b'\r')) {
        return false;
    }
    // CommonMark: HRs can have 0-3 spaces of leading indentation. A tab among the
    // leading whitespace reaches the next multiple of four, so it is four or more.
    let leading = &line[..line.len() - line.trim_start_matches([' ', '\t']).len()];
    if leading.len() > 3 || leading.contains('\t') {
        return false;
    }

    // Only spaces, tabs and a CR may surround the marker run; other Unicode
    // whitespace makes the line paragraph text.
    is_horizontal_rule_content(line.trim_matches([' ', '\t', '\r']))
}

/// Check if trimmed content matches horizontal rule pattern.
/// Use `is_horizontal_rule_line` for full CommonMark compliance including indentation check.
pub fn is_horizontal_rule_content(trimmed: &str) -> bool {
    if trimmed.len() < 3 {
        return false;
    }

    let mut chars = trimmed.chars();
    let Some(first_char @ ('-' | '*' | '_')) = chars.next() else {
        return false;
    };

    // Count occurrences of the rule character, rejecting non-whitespace interlopers
    let mut count = 1; // Already matched the first character
    for ch in chars {
        if ch == first_char {
            count += 1;
        } else if ch != ' ' && ch != '\t' {
            return false;
        }
    }
    count >= 3
}

/// Trim the leading spaces and tabs of a setext underline. CommonMark 4.3 allows
/// only those two characters there; any other whitespace makes the line text.
pub(crate) fn trim_setext_underline_start(content: &str) -> &str {
    content.trim_start_matches([' ', '\t'])
}

/// Trim the trailing spaces and tabs of a setext underline, plus the carriage
/// return a CRLF line ending leaves on a slice.
pub(crate) fn trim_setext_underline_end(content: &str) -> &str {
    content.trim_end_matches([' ', '\t', '\r'])
}

/// Check if content is a setext underline: a run of `=` or of `-`, with spaces
/// and tabs allowed around it (CommonMark 4.3: no other whitespace), no internal
/// spaces and no mixing of the two markers. `= = =` is paragraph text, not an
/// underline.
///
/// Callers working inside a container pass the content with the container's
/// prefix already stripped, so a blockquoted underline is recognized too.
pub fn is_setext_underline_content(content: &str) -> bool {
    let trimmed = trim_setext_underline_end(trim_setext_underline_start(content));
    let mut chars = trimmed.chars();
    let Some(marker @ ('=' | '-')) = chars.next() else {
        return false;
    };
    chars.all(|c| c == marker)
}
