use crate::lint_context::{HeadingContainer, fold_reference_label};
use crate::rule::{FixCapability, LintError, LintResult, LintWarning, Rule, RuleCategory, Severity};
use crate::utils::mkdocs_patterns::is_mkdocs_auto_reference;
use crate::utils::range_utils::calculate_match_range;
use crate::utils::regex_cache::SHORTCUT_REF_REGEX;
use crate::utils::skip_context::is_in_math_context;
use pulldown_cmark::LinkType;
use regex::Regex;
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

mod md052_config;
use md052_config::MD052Config;

// Only the checkbox itself is task-list syntax; references elsewhere in the item still count.
static TASK_MARKER_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\s*(?:(?:>\s*)|(?:[-*+]|[0-9]{1,9}[.)])\s+)*(?:[-*+]|[0-9]{1,9}[.)])\s+(\[[xX ]\])(?:\s|$)").unwrap()
});

// Repository-qualified issue references can look like paths in bare brackets.
static REPOSITORY_ISSUE_LABEL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[A-Za-z0-9-]+/[A-Za-z0-9_.-]+#[0-9]+$").unwrap());

// Heading titles that open an example section
const OUTPUT_EXAMPLE_TITLES: [&str; 4] = ["Output", "Example", "Output Style", "Output Format"];

// Pattern for GitHub alerts/callouts in blockquotes (e.g., > [!NOTE], > [!TIP], etc.)
// Extended to include additional common alert types
static GITHUB_ALERT_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\s*>\s*\[!(NOTE|TIP|IMPORTANT|WARNING|CAUTION|INFO|SUCCESS|FAILURE|DANGER|BUG|EXAMPLE|QUOTE)\]")
        .unwrap()
});

// Pattern to detect URLs that may contain brackets (IPv6, API endpoints, etc.)
// This pattern specifically looks for:
// - IPv6 addresses: https://[::1] or https://[2001:db8::1]
// - IPv6 with zone IDs: https://[fe80::1%eth0]
// - IPv6 mixed notation: https://[::ffff:192.0.2.1]
// - API paths with array notation: https://api.example.com/users[0]
// But NOT markdown reference links that happen to follow URLs
static URL_WITH_BRACKETS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"https?://(?:\[[0-9a-fA-F:.%]+\]|[^\s\[\]]+/[^\s]*\[\d+\])").unwrap());

/// Rule MD052: Reference links and images should use reference style
///
/// See [docs/md052.md](../../docs/md052.md) for full documentation, configuration, and examples.
///
/// This rule is triggered when a reference link or image uses a reference that isn't defined.
///
/// ## Configuration
///
/// - `shortcut-syntax`: Whether to check shortcut reference syntax `[text]` (default: false)
///
/// By default, only full (`[text][ref]`) and collapsed (`[text][]`) reference syntax is checked.
/// Shortcut syntax is ambiguous because `[text]` could be a reference link OR just text in brackets.
#[derive(Clone, Default)]
pub struct MD052ReferenceLinkImages {
    config: MD052Config,
}

impl MD052ReferenceLinkImages {
    pub fn new() -> Self {
        Self {
            config: MD052Config::default(),
        }
    }

    pub fn from_config_struct(config: MD052Config) -> Self {
        Self { config }
    }

    fn is_task_marker(line: &str, byte_offset: usize) -> bool {
        TASK_MARKER_REGEX
            .captures(line)
            .and_then(|captures| captures.get(1))
            .is_some_and(|marker| marker.start() == byte_offset)
    }

    /// Strip surrounding backticks from a string
    /// Used for MkDocs auto-reference detection where `module.Class` should be treated as module.Class
    fn strip_backticks(s: &str) -> &str {
        s.trim_start_matches('`').trim_end_matches('`')
    }

    /// Check if a string is a valid Python identifier
    /// Used for MkDocs auto-reference detection where single-word backtick-wrapped identifiers
    /// like `str`, `int`, etc. should be accepted as valid auto-references
    fn is_valid_python_identifier(s: &str) -> bool {
        if s.is_empty() {
            return false;
        }
        let first_char = s.chars().next().unwrap();
        if !first_char.is_ascii_alphabetic() && first_char != '_' {
            return false;
        }
        s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    }

    /// Check if text matches a known non-reference pattern that should be skipped.
    ///
    /// This accounts for Markdown extensions and common examples of literal brackets:
    /// - User-configured names via `ignore` config option
    /// - Markdown extensions: `[^footnote]`, `[@citation]`, `[!alert]`, `[TOC]`
    /// - Programming syntax: `[T]`, `[null]`, `[i32]`, `["string"]`
    /// - Descriptive text: `[default: value]`, `[0-9]`
    fn is_known_non_reference_pattern(&self, text: &str, shortcut: bool) -> bool {
        // Check user-configured ignore list first (case-insensitive match)
        // Reference IDs are normalized to lowercase during parsing,
        // so we use case-insensitive comparison for user convenience
        if self.config.ignore.iter().any(|p| p.eq_ignore_ascii_case(text)) {
            return true;
        }
        // A reference label must contain at least one non-whitespace character.
        if text.trim().is_empty() {
            return true;
        }

        // Skip numeric ranges like [1:3], [0:10], etc.
        if text.contains(':') && text.chars().all(|c| c.is_ascii_digit() || c == ':') {
            return true;
        }

        // Bare brackets can be literal config sections or paths.
        if shortcut && !text.contains(' ') {
            let dotted_name = text.contains('.') && !text.contains(['-', '_', '`']);
            let path = text.contains('/') && !text.starts_with("http");
            if (dotted_name || path) && !REPOSITORY_ISSUE_LABEL.is_match(text) {
                return true;
            }
        }

        // Skip glob/wildcard patterns like [*], [...], [**]
        if text == "*" || text == "..." || text == "**" {
            return true;
        }

        // Skip programming type annotations like [int, str], [Dict[str, Any]]
        // These typically have commas and/or nested brackets
        if text.contains(',') || text.contains('[') || text.contains(']') {
            // Check if it looks like a type annotation pattern
            return true;
        }

        // Note: We don't filter based on word count anymore because legitimate references
        // can have many words, like "python language reference for import statements"
        // Word count filtering was causing false positives where valid references were
        // being incorrectly flagged as unused

        // Skip patterns that are just punctuation or operators
        if text.chars().all(|c| !c.is_alphanumeric() && c != ' ') {
            return true;
        }

        // Skip quoted patterns like ["E501"], ["ALL"], ["E", "F"]
        if (text.starts_with('"') && text.ends_with('"'))
            || (text.starts_with('\'') && text.ends_with('\''))
            || text.contains('"')
            || text.contains('\'')
        {
            return true;
        }

        // Skip descriptive patterns with colon like [default: the project root]
        // But allow simple numeric ranges which are handled above
        if text.contains(':') && text.contains(' ') {
            return true;
        }

        // Skip alert/admonition patterns like [!WARN], [!NOTE], etc.
        if text.starts_with('!') {
            return true;
        }

        // Skip footnote syntax like [^1], [^note], etc.
        // Footnotes start with ^ and are a common markdown extension
        if text.starts_with('^') {
            return true;
        }

        // Skip Pandoc/RMarkdown/Quarto citation syntax like [@citation-key]
        // Citations in these formats start with @ inside brackets
        if text.starts_with('@') {
            return true;
        }

        // Skip table of contents markers like [TOC]
        // Used by Python-Markdown and other processors
        if text == "TOC" {
            return true;
        }

        // Skip single uppercase letters (likely type parameters) like [T], [U], [K], [V]
        if text.len() == 1 && text.chars().all(|c| c.is_ascii_uppercase()) {
            return true;
        }

        // Skip common programming type names, literals, and short identifiers
        // that are likely not markdown references
        let common_non_refs = [
            // Programming types
            "object",
            "Object",
            "any",
            "Any",
            "inv",
            "void",
            "bool",
            "int",
            "float",
            "str",
            "char",
            "i8",
            "i16",
            "i32",
            "i64",
            "i128",
            "isize",
            "u8",
            "u16",
            "u32",
            "u64",
            "u128",
            "usize",
            "f32",
            "f64",
            // JavaScript/JSON literals (excluding "undefined" which is too ambiguous)
            "null",
            "true",
            "false",
            "NaN",
            "Infinity",
            // Common JavaScript output patterns
            "object Object",
        ];

        common_non_refs.contains(&text)
    }

    /// Check if a byte position is within an HTML tag. O(log n) via binary search.
    fn is_in_html_tag(html_tags: &[crate::lint_context::HtmlTag], byte_pos: usize) -> bool {
        let idx = html_tags.partition_point(|tag| tag.byte_offset <= byte_pos);
        idx > 0 && byte_pos < html_tags[idx - 1].byte_end
    }

    /// Lines (1-indexed) inside an example section.
    ///
    /// A section starts at a top-level heading titled `Output`, `Example`,
    /// `Output Style` or `Output Format`, and runs up to the next top-level
    /// heading of any level. Headings come from the parser, so `#` lines in code
    /// blocks, HTML blocks and front matter, `#hashtag` paragraphs and headings
    /// held by a list item or blockquote neither start nor end a section; setext
    /// headings count like ATX ones.
    fn compute_example_sections(ctx: &crate::lint_context::LintContext) -> HashSet<usize> {
        let mut sections = HashSet::new();
        // First line of the open section, closed by the next top-level heading.
        let mut open_from: Option<usize> = None;
        for parsed in ctx.headings() {
            if ctx.heading_container(parsed.line_num) != HeadingContainer::Outside {
                continue;
            }
            let first_line = parsed.first_line_num();
            if let Some(from) = open_from.take() {
                sections.extend(from..first_line);
            }
            if OUTPUT_EXAMPLE_TITLES.contains(&parsed.heading.text.as_str()) {
                open_from = Some(first_line);
            }
        }
        if let Some(from) = open_from {
            sections.extend(from..=ctx.lines.len());
        }
        sections
    }

    fn find_undefined_references(
        &self,
        references: &HashSet<Cow<'_, str>>,
        ctx: &crate::lint_context::LintContext,
        mkdocs_mode: bool,
    ) -> Vec<(usize, usize, usize, String)> {
        let mut undefined = Vec::new();
        let mut reported_refs = HashSet::new();

        let example_sections = Self::compute_example_sections(ctx);

        // Get code spans and HTML tags once for the entire function
        let html_tags = ctx.html_tags();

        // Reference candidates without a definition are not rendered links, so they
        // live in the unresolved collections; merge them back in document order.
        let mut all_links: Vec<&crate::lint_context::ParsedLink> =
            ctx.links().iter().chain(ctx.unresolved_links()).collect();
        all_links.sort_by_key(|link| link.byte_offset);
        let mut all_images: Vec<&crate::lint_context::ParsedImage> =
            ctx.images().iter().chain(ctx.unresolved_images()).collect();
        all_images.sort_by_key(|image| image.byte_offset);

        // Use cached data for reference links and images
        for link in all_links {
            if !link.is_reference {
                continue; // Skip inline links
            }

            // Skip shortcut links if shortcut_syntax is disabled
            let shortcut = matches!(link.link_type, LinkType::Shortcut | LinkType::ShortcutUnknown);
            if !self.config.shortcut_syntax && shortcut {
                continue;
            }

            // A task checkbox is not a shortcut reference, but links in its item are.
            if shortcut
                && ctx.line_info(link.line).is_some_and(|info| {
                    Self::is_task_marker(info.content(ctx.content), link.byte_offset - info.byte_offset)
                })
            {
                continue;
            }

            // Skip Pandoc/RMarkdown inline footnotes: ^[text]
            if link.byte_offset > 0 && ctx.content.as_bytes().get(link.byte_offset - 1) == Some(&b'^') {
                continue;
            }

            // Skip links inside Jinja templates
            if ctx.is_in_jinja_range(link.byte_offset) {
                continue;
            }

            // Skip links inside code spans
            if ctx.is_byte_offset_in_code_span(link.byte_offset) {
                continue;
            }

            // Skip links inside HTML comments (uses pre-computed ranges)
            if ctx.is_in_html_comment(link.byte_offset) || ctx.is_in_mdx_comment(link.byte_offset) {
                continue;
            }

            // Skip links inside HTML tags
            if Self::is_in_html_tag(&html_tags, link.byte_offset) {
                continue;
            }

            // Skip links inside math contexts
            if is_in_math_context(ctx, link.byte_offset) {
                continue;
            }

            // Skip links inside frontmatter
            if ctx.line_info(link.line).is_some_and(|info| info.in_front_matter) {
                continue;
            }

            // Skip Pandoc/Quarto citations ([@citation], @citation)
            // Citations look like reference links but are bibliography references
            if ctx.flavor.is_pandoc_compatible() && ctx.is_in_citation(link.byte_offset) {
                continue;
            }

            // Skip links inside shortcodes ({{< ... >}} or {{% ... %}})
            // Shortcodes may contain template syntax that looks like reference links
            if ctx.is_in_shortcode(link.byte_offset) {
                continue;
            }

            if let Some(ref_id) = &link.reference_id {
                // Skip Pandoc implicit header references
                if ctx.flavor.is_pandoc_compatible() && ctx.matches_implicit_header_reference(ref_id) {
                    continue;
                }

                // Skip known non-reference patterns (markdown extensions, code examples)
                if self.is_known_non_reference_pattern(ref_id, shortcut) {
                    continue;
                }

                // Skip MkDocs auto-references if in MkDocs mode
                // Check both the reference_id and the link text for shorthand references
                // Strip backticks since MkDocs resolves `module.Class` as module.Class
                let stripped_ref = Self::strip_backticks(ref_id);
                let stripped_text = Self::strip_backticks(&link.text);
                if mkdocs_mode
                    && (is_mkdocs_auto_reference(stripped_ref)
                        || is_mkdocs_auto_reference(stripped_text)
                        || (ref_id != stripped_ref && Self::is_valid_python_identifier(stripped_ref))
                        || (link.text.as_ref() != stripped_text && Self::is_valid_python_identifier(stripped_text)))
                {
                    continue;
                }

                let reference_key = fold_reference_label(ref_id);
                if !references.contains(reference_key.as_str()) && !reported_refs.contains(&reference_key) {
                    if example_sections.contains(&link.line) {
                        continue;
                    }

                    if let Some(line_info) = ctx.line_info(link.line) {
                        // Skip lines that are HTML content
                        let trimmed = line_info.content(ctx.content).trim_start();
                        if trimmed.starts_with('<') {
                            continue;
                        }
                    }

                    let match_len = link.byte_end - link.byte_offset;
                    // calculate_match_range expects a byte offset within the line;
                    // start_col is a character column, so derive the byte offset.
                    let line_start = ctx.line_start_byte(link.line).unwrap_or(0);
                    undefined.push((
                        link.line - 1,
                        link.byte_offset - line_start,
                        match_len,
                        original_case_label(&link.text, &ref_id.to_lowercase()),
                    ));
                    reported_refs.insert(reference_key);
                }
            }
        }

        // Use cached data for reference images
        for image in all_images {
            if !image.is_reference {
                continue; // Skip inline images
            }

            // Skip shortcut images if shortcut_syntax is disabled
            let shortcut = matches!(image.link_type, LinkType::Shortcut | LinkType::ShortcutUnknown);
            if !self.config.shortcut_syntax && shortcut {
                continue;
            }

            // Skip images inside Jinja templates
            if ctx.is_in_jinja_range(image.byte_offset) {
                continue;
            }

            // Skip images inside code spans
            if ctx.is_byte_offset_in_code_span(image.byte_offset) {
                continue;
            }

            // Skip images inside HTML comments (uses pre-computed ranges)
            if ctx.is_in_html_comment(image.byte_offset) || ctx.is_in_mdx_comment(image.byte_offset) {
                continue;
            }

            // Skip images inside HTML tags
            if Self::is_in_html_tag(&html_tags, image.byte_offset) {
                continue;
            }

            // Skip images inside math contexts
            if is_in_math_context(ctx, image.byte_offset) {
                continue;
            }

            // Skip images inside frontmatter
            if ctx.line_info(image.line).is_some_and(|info| info.in_front_matter) {
                continue;
            }

            if let Some(ref_id) = &image.reference_id {
                // Skip known non-reference patterns (markdown extensions, code examples)
                if self.is_known_non_reference_pattern(ref_id, shortcut) {
                    continue;
                }

                // Skip MkDocs auto-references if in MkDocs mode
                // Check both the reference_id and the alt text for shorthand references
                // Strip backticks since MkDocs resolves `module.Class` as module.Class
                let stripped_ref = Self::strip_backticks(ref_id);
                let stripped_alt = Self::strip_backticks(&image.alt_text);
                if mkdocs_mode
                    && (is_mkdocs_auto_reference(stripped_ref)
                        || is_mkdocs_auto_reference(stripped_alt)
                        || (ref_id != stripped_ref && Self::is_valid_python_identifier(stripped_ref))
                        || (image.alt_text.as_ref() != stripped_alt && Self::is_valid_python_identifier(stripped_alt)))
                {
                    continue;
                }

                let reference_key = fold_reference_label(ref_id);
                if !references.contains(reference_key.as_str()) && !reported_refs.contains(&reference_key) {
                    if example_sections.contains(&image.line) {
                        continue;
                    }

                    if let Some(line_info) = ctx.line_info(image.line) {
                        // Skip lines that are HTML content
                        let trimmed = line_info.content(ctx.content).trim_start();
                        if trimmed.starts_with('<') {
                            continue;
                        }
                    }

                    let match_len = image.byte_end - image.byte_offset;
                    // calculate_match_range expects a byte offset within the line;
                    // start_col is a character column, so derive the byte offset.
                    let line_start = ctx.line_start_byte(image.line).unwrap_or(0);
                    undefined.push((
                        image.line - 1,
                        image.byte_offset - line_start,
                        match_len,
                        original_case_label(&image.alt_text, &ref_id.to_lowercase()),
                    ));
                    reported_refs.insert(reference_key);
                }
            }
        }

        // Build a set of byte ranges that are already covered by parsed links/images
        let mut covered_ranges: Vec<(usize, usize)> = Vec::new();

        // Add ranges from parsed links, including unresolved candidates
        for link in ctx.links().iter().chain(ctx.unresolved_links()) {
            covered_ranges.push((link.byte_offset, link.byte_end));
        }

        // Add ranges from parsed images, including unresolved candidates
        for image in ctx.images().iter().chain(ctx.unresolved_images()) {
            covered_ranges.push((image.byte_offset, image.byte_end));
        }

        // Sort ranges by start position
        covered_ranges.sort_by_key(|&(start, _)| start);

        // Handle shortcut references [text] which aren't captured in ctx.links()
        // Only check these if shortcut_syntax is enabled (default: false)
        // Shortcut syntax is ambiguous because [text] could be a reference link
        // OR just text in brackets (like spec notation in quotes)
        if !self.config.shortcut_syntax {
            undefined.sort_by_key(|&(line, col, _, _)| (line, col));
            return undefined;
        }

        // Need to use regex for shortcut references
        let lines = ctx.raw_lines();
        for (line_num, line) in lines.iter().enumerate() {
            // Skip lines in frontmatter or code blocks using LintContext's pre-computed info
            if let Some(line_info) = ctx.line_info(line_num + 1)
                && (line_info.in_front_matter || line_info.in_code_block)
            {
                continue;
            }

            if example_sections.contains(&(line_num + 1)) {
                continue;
            }

            // Skip lines that are HTML content
            let trimmed_line = line.trim_start();
            if trimmed_line.starts_with('<') {
                continue;
            }

            // Skip GitHub alerts/callouts (e.g., > [!TIP])
            if GITHUB_ALERT_REGEX.is_match(line) {
                continue;
            }

            // Skip abbreviation definitions (*[ABBR]: Definition)
            // These are not reference links and should not be checked
            if trimmed_line.starts_with("*[") {
                continue;
            }

            // Collect positions of brackets that are part of URLs (IPv6, etc.)
            // so we can exclude them from reference checking
            let mut url_bracket_ranges: Vec<(usize, usize)> = Vec::new();
            for mat in URL_WITH_BRACKETS.find_iter(line) {
                // Find all bracket pairs within this URL match
                let url_str = mat.as_str();
                let url_start = mat.start();

                // Find brackets within the URL (e.g., in https://[::1]:8080)
                let mut idx = 0;
                while idx < url_str.len() {
                    if let Some(bracket_start) = url_str[idx..].find('[') {
                        let bracket_start_abs = url_start + idx + bracket_start;
                        if let Some(bracket_end) = url_str[idx + bracket_start + 1..].find(']') {
                            let bracket_end_abs = url_start + idx + bracket_start + 1 + bracket_end + 1;
                            url_bracket_ranges.push((bracket_start_abs, bracket_end_abs));
                            idx += bracket_start + bracket_end + 2;
                        } else {
                            break;
                        }
                    } else {
                        break;
                    }
                }
            }

            // Check shortcut references: [reference]
            if let Ok(captures) = SHORTCUT_REF_REGEX.captures_iter(line).collect::<Result<Vec<_>, _>>() {
                for cap in captures {
                    if let Some(ref_match) = cap.get(1) {
                        // Check if this bracket is part of a URL (IPv6, etc.)
                        let bracket_start = cap.get(0).unwrap().start();
                        let bracket_end = cap.get(0).unwrap().end();

                        if Self::is_task_marker(line, bracket_start) {
                            continue;
                        }

                        // Skip if this bracket pair is within any URL bracket range
                        let is_in_url = url_bracket_ranges
                            .iter()
                            .any(|&(url_start, url_end)| bracket_start >= url_start && bracket_end <= url_end);

                        if is_in_url {
                            continue;
                        }

                        // Skip Pandoc/RMarkdown inline footnotes: ^[text]
                        // Check if there's a ^ immediately before the opening bracket
                        if bracket_start > 0 {
                            // bracket_start is a byte offset, so we need to check the byte before
                            if let Some(byte) = line.as_bytes().get(bracket_start.saturating_sub(1))
                                && *byte == b'^'
                            {
                                continue; // This is an inline footnote, skip it
                            }
                        }

                        let reference = ref_match.as_str();

                        // Skip known non-reference patterns (markdown extensions, code examples)
                        if self.is_known_non_reference_pattern(reference, true) {
                            continue;
                        }

                        // Skip GitHub alerts (including extended types)
                        if let Some(alert_type) = reference.strip_prefix('!')
                            && matches!(
                                alert_type,
                                "NOTE"
                                    | "TIP"
                                    | "WARNING"
                                    | "IMPORTANT"
                                    | "CAUTION"
                                    | "INFO"
                                    | "SUCCESS"
                                    | "FAILURE"
                                    | "DANGER"
                                    | "BUG"
                                    | "EXAMPLE"
                                    | "QUOTE"
                            )
                        {
                            continue;
                        }

                        // Skip MkDocs snippet section markers like [start:section] or [end:section]
                        // when they appear as part of snippet syntax (e.g., # -8<- [start:section])
                        if mkdocs_mode
                            && (reference.starts_with("start:") || reference.starts_with("end:"))
                            && (crate::utils::mkdocs_snippets::is_snippet_section_start(line)
                                || crate::utils::mkdocs_snippets::is_snippet_section_end(line))
                        {
                            continue;
                        }

                        // Skip MkDocs auto-references if in MkDocs mode
                        // Strip backticks since MkDocs resolves `module.Class` as module.Class
                        let stripped_ref = Self::strip_backticks(reference);
                        if mkdocs_mode
                            && (is_mkdocs_auto_reference(stripped_ref)
                                || (reference != stripped_ref && Self::is_valid_python_identifier(stripped_ref)))
                        {
                            continue;
                        }

                        // Pandoc-flavor implicit header references: `[Section name]` resolves
                        // to a heading whose Pandoc slug matches the bracketed text. These are
                        // not undefined references — Pandoc renders them as anchor links.
                        if ctx.flavor.is_pandoc_compatible() && ctx.matches_implicit_header_reference(reference) {
                            continue;
                        }

                        let reference_key = fold_reference_label(reference);
                        if !references.contains(reference_key.as_str()) && !reported_refs.contains(&reference_key) {
                            let full_match = cap.get(0).unwrap();
                            let col = full_match.start();
                            let line_start_byte = ctx.line_offsets[line_num];
                            let byte_pos = line_start_byte + col;

                            // Skip if inside code span
                            if ctx.is_byte_offset_in_code_span(byte_pos) {
                                continue;
                            }

                            // Skip if inside Jinja template
                            if ctx.is_in_jinja_range(byte_pos) {
                                continue;
                            }

                            // Skip if inside code block
                            if crate::utils::code_block_utils::CodeBlockUtils::is_in_code_block(
                                &ctx.code_blocks,
                                byte_pos,
                            ) {
                                continue;
                            }

                            // Skip if inside HTML comment (uses pre-computed ranges)
                            if ctx.is_in_html_comment(byte_pos)
                                || ctx.is_in_mdx_comment(byte_pos)
                                || ctx.is_in_obsidian_comment(byte_pos)
                            {
                                continue;
                            }

                            // Skip if inside HTML tag
                            if Self::is_in_html_tag(&html_tags, byte_pos) {
                                continue;
                            }

                            // Skip if inside math context
                            if is_in_math_context(ctx, byte_pos) {
                                continue;
                            }

                            let byte_end = byte_pos + (full_match.end() - full_match.start());

                            // Check if this shortcut ref overlaps with any parsed link/image
                            let mut is_covered = false;
                            for &(range_start, range_end) in &covered_ranges {
                                if range_start <= byte_pos && byte_end <= range_end {
                                    // This shortcut ref is completely within a parsed link/image
                                    is_covered = true;
                                    break;
                                }
                                if range_start > byte_end {
                                    // No need to check further (ranges are sorted)
                                    break;
                                }
                            }

                            if is_covered {
                                continue;
                            }

                            // More sophisticated checks to avoid false positives

                            // Check 1: If preceded by ], this might be part of [text][ref]
                            // Look for the pattern ...][ref] and check if there's a matching [ before
                            let line_chars: Vec<char> = line.chars().collect();
                            if col > 0 && col <= line_chars.len() && line_chars.get(col - 1) == Some(&']') {
                                // Look backwards for a [ that would make this [text][ref]
                                let mut bracket_count = 1; // We already saw one ]
                                let mut check_pos = col.saturating_sub(2);
                                let mut found_opening = false;

                                while check_pos > 0 && check_pos < line_chars.len() {
                                    match line_chars.get(check_pos) {
                                        Some(&']') => bracket_count += 1,
                                        Some(&'[') => {
                                            bracket_count -= 1;
                                            if bracket_count == 0 {
                                                // Check if this [ is escaped
                                                if check_pos == 0 || line_chars.get(check_pos - 1) != Some(&'\\') {
                                                    found_opening = true;
                                                }
                                                break;
                                            }
                                        }
                                        _ => {}
                                    }
                                    if check_pos == 0 {
                                        break;
                                    }
                                    check_pos = check_pos.saturating_sub(1);
                                }

                                if found_opening {
                                    // This is part of [text][ref], skip it
                                    continue;
                                }
                            }

                            // Check 2: If there's an escaped bracket pattern before this
                            // e.g., \[text\][ref], the [ref] shouldn't be treated as a shortcut
                            let before_text = &line[..col];
                            if before_text.contains("\\]") {
                                // Check if there's a \[ before the \]
                                if let Some(escaped_close_pos) = before_text.rfind("\\]") {
                                    let search_text = &before_text[..escaped_close_pos];
                                    if search_text.contains("\\[") {
                                        // This looks like \[...\][ref], skip it
                                        continue;
                                    }
                                }
                            }

                            let match_len = full_match.end() - full_match.start();
                            undefined.push((line_num, col, match_len, reference.to_string()));
                            reported_refs.insert(reference_key);
                        }
                    }
                }
            }
        }

        // Links, images and the raw-text scan each contribute in their own pass,
        // so emit in document order rather than in pass order.
        undefined.sort_by_key(|&(line, col, _, _)| (line, col));
        undefined
    }
}

/// Choose the casing to display for an undefined reference. The matching key
/// (`reference_id`) is lowercased, but for shortcut and collapsed references the
/// link text (or image alt text) is itself the label, so its original casing is
/// what the author wrote. Prefer that; fall back to the normalized key for full
/// reference links (where the text is not the label) or when the text is empty.
fn original_case_label(text: &str, reference_lower: &str) -> String {
    if !text.is_empty() && text.to_lowercase() == reference_lower {
        text.to_string()
    } else {
        reference_lower.to_string()
    }
}

/// Lines written as a definition of one of the `missing` folded labels that
/// the parser reads as text because they continue a top-level paragraph.
///
/// A line qualifies only when a blank line inserted before it is enough to
/// make it that definition: it is a continuation line of a paragraph outside
/// any container, its opening `[` is body Markdown, and the parser reads the
/// line on its own as a complete definition of the label (which also rules
/// out an indentation that would make it code), and no right-trimming
/// template tag ends the line above. A label
/// written this way more than once maps to `None`, as no single line can be
/// named.
fn continued_paragraph_definitions(
    ctx: &crate::lint_context::LintContext,
    missing: &HashSet<String>,
) -> HashMap<String, Option<usize>> {
    use crate::utils::parser_options::{document_events, rumdl_parser_options_for};
    use pulldown_cmark::{Event, Parser, Tag};

    let content = ctx.content;
    let mut found = HashMap::new();
    let mut depth = 0usize;
    for (event, span) in document_events(ctx.parser_input(), rumdl_parser_options_for(content)) {
        match event {
            Event::Start(tag) => {
                if depth == 0 && matches!(tag, Tag::Paragraph) {
                    let first = ctx.line_number_at_offset(span.start);
                    let last = ctx.line_number_at_offset(span.end.saturating_sub(1));
                    for line in first + 1..=last {
                        let Some(info) = ctx.line_info(line) else { continue };
                        let text = info.content(content).trim_end_matches('\r');
                        let indent = text.len() - text.trim_start_matches(' ').len();
                        if !text[indent..].starts_with('[') || !ctx.is_body_markdown(line, info.byte_offset + indent) {
                            continue;
                        }
                        // A right-trimming template tag on the line above strips
                        // the blank line again when the template renders.
                        let above = ctx
                            .line_info(line - 1)
                            .map_or("", |above| above.content(content).trim_end());
                        if ["-%}", "-}}", "-#}"].iter().any(|marker| above.ends_with(marker)) {
                            continue;
                        }
                        let parser = Parser::new_ext(text, rumdl_parser_options_for(text));
                        let Some((label, _)) = parser.reference_definitions().iter().next() else {
                            continue;
                        };
                        let label = fold_reference_label(label);
                        if missing.contains(&label) {
                            found
                                .entry(label)
                                .and_modify(|seen: &mut Option<usize>| *seen = None)
                                .or_insert(Some(line));
                        }
                    }
                }
                depth += 1;
            }
            Event::End(_) => depth -= 1,
            _ => {}
        }
    }
    found
}

impl Rule for MD052ReferenceLinkImages {
    fn name(&self) -> &'static str {
        "MD052"
    }

    fn description(&self) -> &'static str {
        "Reference links and images should use a reference that exists"
    }

    fn category(&self) -> RuleCategory {
        RuleCategory::Link
    }

    fn fix_capability(&self) -> FixCapability {
        FixCapability::Unfixable
    }

    fn check(&self, ctx: &crate::lint_context::LintContext) -> LintResult {
        let mut warnings = Vec::new();

        // OPTIMIZATION: Early exit if no brackets at all
        if !ctx.has_char('[') {
            return Ok(warnings);
        }

        // Check if we're in MkDocs mode from the context
        let mkdocs_mode = ctx.flavor == crate::config::MarkdownFlavor::MkDocs;

        let mut references: HashSet<_> = ctx.body_reference_labels().map(Cow::Borrowed).collect();
        if mkdocs_mode {
            references.extend(ctx.mkdocs_reference_labels().map(Cow::Owned));
        }

        // Use optimized detection method with cached link/image data
        let lines = ctx.raw_lines();
        let undefined = self.find_undefined_references(&references, ctx, mkdocs_mode);
        let continued_definitions = if undefined.is_empty() {
            HashMap::new()
        } else {
            let missing = undefined
                .iter()
                .map(|(_, _, _, reference)| fold_reference_label(reference))
                .collect();
            continued_paragraph_definitions(ctx, &missing)
        };
        for (line_num, col, match_len, reference) in undefined {
            let line_content = lines.get(line_num).unwrap_or(&"");

            // Calculate precise character range for the entire undefined reference
            let (start_line, start_col, end_line, end_col) =
                calculate_match_range(line_num + 1, line_content, col, match_len);

            let message = match continued_definitions.get(&fold_reference_label(&reference)) {
                Some(Some(line)) => format!(
                    "Reference '{reference}' not found: line {line} is part of the paragraph above it, \
                     not a definition; add a blank line before line {line}"
                ),
                _ => format!("Reference '{reference}' not found"),
            };

            warnings.push(LintWarning {
                rule_name: Some(self.name().to_string()),
                line: start_line,
                column: start_col,
                end_line,
                end_column: end_col,
                message,
                severity: Severity::Warning,
                fix: None,
            });
        }

        Ok(warnings)
    }

    /// Check if this rule should be skipped for performance
    fn should_skip(&self, ctx: &crate::lint_context::LintContext) -> bool {
        // Skip if content is empty or has no links/images
        ctx.content.is_empty() || !ctx.likely_has_links_or_images()
    }

    fn fix(&self, ctx: &crate::lint_context::LintContext) -> Result<String, LintError> {
        let content = ctx.content;
        // No automatic fix available for undefined references
        Ok(content.to_string())
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    crate::impl_rule_config_methods!(MD052Config);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lint_context::LintContext;

    #[test]
    fn test_valid_reference_link() {
        let rule = MD052ReferenceLinkImages::new();
        let content = "[text][ref]\n\n[ref]: https://example.com";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        assert_eq!(result.len(), 0);
    }

    #[test]
    fn test_undefined_reference_link() {
        let rule = MD052ReferenceLinkImages::new();
        let content = "[text][undefined]";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        assert_eq!(result.len(), 1);
        assert!(result[0].message.contains("Reference 'undefined' not found"));
    }

    #[test]
    fn test_undefined_reference_column_non_ascii_prefix() {
        // Issue #670: columns are character offsets. A multi-byte prefix must not
        // shift the reported column (the reference span is located via a char-based
        // start_col fed into a byte-expecting range helper).
        let rule = MD052ReferenceLinkImages::new();
        // Character columns: 1:你 2:好 3:[ ...  The reference link starts at column 3.
        let content = "你好[text][undefined]";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        assert_eq!(result.len(), 1);
        assert_eq!(
            result[0].column, 3,
            "Column must be a character offset, not a byte offset"
        );
    }

    #[test]
    fn test_valid_reference_image() {
        let rule = MD052ReferenceLinkImages::new();
        let content = "![alt][img]\n\n[img]: image.jpg";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        assert_eq!(result.len(), 0);
    }

    #[test]
    fn test_undefined_reference_image() {
        let rule = MD052ReferenceLinkImages::new();
        let content = "![alt][missing]";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        assert_eq!(result.len(), 1);
        assert!(result[0].message.contains("Reference 'missing' not found"));
    }

    #[test]
    fn test_case_insensitive_references() {
        let rule = MD052ReferenceLinkImages::new();
        let content = "[Text][REF]\n\n[ref]: https://example.com";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        assert_eq!(result.len(), 0);
    }

    #[test]
    fn test_shortcut_reference_valid() {
        let rule = MD052ReferenceLinkImages::new();
        let content = "[ref]\n\n[ref]: https://example.com";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        assert_eq!(result.len(), 0);
    }

    #[test]
    fn test_shortcut_reference_undefined_with_shortcut_syntax_enabled() {
        // Shortcut syntax checking is disabled by default
        // Enable it to test undefined shortcut references
        let rule = MD052ReferenceLinkImages::from_config_struct(MD052Config {
            shortcut_syntax: true,
            ..Default::default()
        });
        let content = "[undefined]";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        assert_eq!(result.len(), 1);
        assert!(result[0].message.contains("Reference 'undefined' not found"));
    }

    #[test]
    fn test_shortcut_image_reference_checked_with_shortcut_syntax_enabled() {
        let rule = MD052ReferenceLinkImages::from_config_struct(MD052Config {
            shortcut_syntax: true,
            ..Default::default()
        });
        let content = "![alt]\n\n![alt2](foo bar/a.gif)";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        assert_eq!(result.len(), 2, "got {result:?}");
        assert!(result[0].message.contains("Reference 'alt' not found"));
        assert!(result[1].message.contains("Reference 'alt2' not found"));
    }

    #[test]
    fn test_shortcut_reference_in_table_cell_with_shortcut_syntax_enabled() {
        // A table cell is an ordinary inline context, so a shortcut reference in
        // one is checked like any other once shortcut_syntax is on.
        let rule = MD052ReferenceLinkImages::from_config_struct(MD052Config {
            shortcut_syntax: true,
            ..Default::default()
        });
        let content = "| A | B |\n| --- | --- |\n| [undefined] | [defined] |\n\n[defined]: https://example.com\n";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        assert_eq!(result.len(), 1, "{result:?}");
        assert_eq!(result[0].line, 3);
        assert!(result[0].message.contains("Reference 'undefined' not found"));
    }

    #[test]
    fn test_shortcut_reference_not_checked_by_default() {
        // By default, shortcut references are NOT checked (matches markdownlint behavior)
        let rule = MD052ReferenceLinkImages::new();
        let content = "[undefined]";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        // Should be 0 because shortcut_syntax is false by default
        assert_eq!(result.len(), 0);
    }

    #[test]
    fn test_inline_links_ignored() {
        let rule = MD052ReferenceLinkImages::new();
        let content = "[text](https://example.com)";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        assert_eq!(result.len(), 0);
    }

    #[test]
    fn test_inline_images_ignored() {
        let rule = MD052ReferenceLinkImages::new();
        let content = "![alt](image.jpg)";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        assert_eq!(result.len(), 0);
    }

    #[test]
    fn test_references_in_code_blocks_ignored() {
        let rule = MD052ReferenceLinkImages::new();
        let content = "```\n[undefined]\n```\n\n[ref]: https://example.com";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        assert_eq!(result.len(), 0);
    }

    #[test]
    fn test_references_in_inline_code_ignored() {
        let rule = MD052ReferenceLinkImages::new();
        let content = "`[undefined]`";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        // References inside inline code spans should be ignored
        assert_eq!(result.len(), 0);
    }

    #[test]
    fn test_comprehensive_inline_code_detection() {
        // Enable shortcut_syntax to test comprehensive detection
        let rule = MD052ReferenceLinkImages::from_config_struct(MD052Config {
            shortcut_syntax: true,
            ..Default::default()
        });
        let content = r#"# Test

This `[inside]` should be ignored.
This [outside] should be flagged.
Reference links `[text][ref]` in code are ignored.
Regular reference [text][missing] should be flagged.
Images `![alt][img]` in code are ignored.
Regular image ![alt][badimg] should be flagged.

Multiple `[one]` and `[two]` in code ignored, but [three] is not.

```
[code block content] should be ignored
```

`Multiple [refs] in [same] code span` ignored."#;

        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        // Should only flag: outside, missing, badimg, three (4 total)
        assert_eq!(result.len(), 4);

        let messages: Vec<&str> = result.iter().map(|w| &*w.message).collect();
        assert!(messages.iter().any(|m| m.contains("outside")));
        assert!(messages.iter().any(|m| m.contains("missing")));
        assert!(messages.iter().any(|m| m.contains("badimg")));
        assert!(messages.iter().any(|m| m.contains("three")));

        // Should NOT flag any references inside code spans
        assert!(!messages.iter().any(|m| m.contains("inside")));
        assert!(!messages.iter().any(|m| m.contains("one")));
        assert!(!messages.iter().any(|m| m.contains("two")));
        assert!(!messages.iter().any(|m| m.contains("refs")));
        assert!(!messages.iter().any(|m| m.contains("same")));
    }

    #[test]
    fn test_multiple_undefined_references() {
        let rule = MD052ReferenceLinkImages::new();
        let content = "[link1][ref1] [link2][ref2] [link3][ref3]";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        assert_eq!(result.len(), 3);
        assert!(result[0].message.contains("ref1"));
        assert!(result[1].message.contains("ref2"));
        assert!(result[2].message.contains("ref3"));
    }

    #[test]
    fn test_mixed_valid_and_undefined() {
        let rule = MD052ReferenceLinkImages::new();
        let content = "[valid][ref] [invalid][missing]\n\n[ref]: https://example.com";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        assert_eq!(result.len(), 1);
        assert!(result[0].message.contains("missing"));
    }

    #[test]
    fn test_empty_reference() {
        let rule = MD052ReferenceLinkImages::new();
        let content = "[text][]\n\n[ref]: https://example.com";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        // Empty reference should use the link text as reference
        assert_eq!(result.len(), 1);
    }

    #[test]
    fn test_escaped_brackets_ignored() {
        let rule = MD052ReferenceLinkImages::new();
        let content = "\\[not a link\\]";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        assert_eq!(result.len(), 0);
    }

    #[test]
    fn test_list_shortcuts_disabled_by_default() {
        let rule = MD052ReferenceLinkImages::new();
        let content = "- [undefined]\n* [another]\n+ [third]";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        // Shortcut syntax is disabled by default, including in list items
        assert_eq!(result.len(), 0);
    }

    #[test]
    fn test_undefined_references_in_unordered_lists() {
        for marker in ["-", "*", "+"] {
            for shortcut_syntax in [false, true] {
                let rule = MD052ReferenceLinkImages::from_config_struct(MD052Config {
                    shortcut_syntax,
                    ..Default::default()
                });
                let content = format!(
                    "{marker} Full [text][missing1].\n{marker} Collapsed [missing2][].\n{marker} Shortcut [missing3].\n{marker} Image ![alt][missing4].\n{marker} Image ![missing5][]."
                );
                let ctx = LintContext::new(&content, crate::config::MarkdownFlavor::Standard, None);
                let result = rule.check(&ctx).unwrap();
                let lines: Vec<_> = result.iter().map(|warning| warning.line).collect();
                assert_eq!(
                    lines,
                    if shortcut_syntax {
                        vec![1, 2, 3, 4, 5]
                    } else {
                        vec![1, 2, 4, 5]
                    },
                    "{content}"
                );
            }
        }
    }

    #[test]
    fn test_issue_990_list_and_paragraph_reference_locations() {
        let rule = MD052ReferenceLinkImages::from_config_struct(MD052Config {
            shortcut_syntax: true,
            ..Default::default()
        });
        let content = "# Title\n\n- Full [text][missing1].\n- Collapsed [missing2][].\n- Shortcut [missing3].\n\n1. Ordered [text][missing4].\n\nParagraph [text][missing5].\n";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        let positions: Vec<_> = result.iter().map(|warning| (warning.line, warning.column)).collect();
        assert_eq!(positions, [(3, 8), (4, 13), (5, 12), (7, 12), (9, 11)]);
    }

    #[test]
    fn test_task_checkboxes_do_not_hide_references() {
        let rule = MD052ReferenceLinkImages::from_config_struct(MD052Config {
            shortcut_syntax: true,
            ..Default::default()
        });
        for prefix in ["-", "*", "+", "1.", "2)", "> -", "  -", "- -", "- > -", "> 1. > -"] {
            for marker in ["[x]", "[X]", "[ ]"] {
                let content = format!(
                    "{prefix} {marker} Full [text][missing1], collapsed [missing2][], shortcut [missing3] and ![alt][missing4]."
                );
                assert!(
                    pulldown_cmark::Parser::new_ext(&content, pulldown_cmark::Options::ENABLE_TASKLISTS)
                        .any(|event| matches!(event, pulldown_cmark::Event::TaskListMarker(_))),
                    "Expected an actual task checkbox: {content}"
                );
                let ctx = LintContext::new(&content, crate::config::MarkdownFlavor::Standard, None);
                let result = rule.check(&ctx).unwrap();
                let messages: Vec<_> = result.iter().map(|warning| warning.message.as_str()).collect();
                assert_eq!(
                    messages,
                    [
                        "Reference 'missing1' not found",
                        "Reference 'missing2' not found",
                        "Reference 'missing3' not found",
                        "Reference 'missing4' not found"
                    ],
                    "{content}"
                );
            }
        }
        // An x elsewhere in a list item remains a reference candidate.
        let ctx = LintContext::new("- See [x].", crate::config::MarkdownFlavor::Standard, None);
        assert_eq!(rule.check(&ctx).unwrap()[0].message, "Reference 'x' not found");
    }

    #[test]
    fn dotted_and_slashed_labels_are_checked_in_explicit_references() {
        let rule = MD052ReferenceLinkImages::new();
        let content =
            "Full [text][a.b].\n\nCollapsed [owner/repo#3][].\n\nImage ![alt][icons/logo.svg].\n\nControl [text][a-b].";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let warnings = rule.check(&ctx).unwrap();
        let messages: Vec<_> = warnings.iter().map(|warning| warning.message.as_str()).collect();
        assert_eq!(
            messages,
            [
                "Reference 'a.b' not found",
                "Reference 'owner/repo#3' not found",
                "Reference 'icons/logo.svg' not found",
                "Reference 'a-b' not found",
            ]
        );

        let content = format!(
            "{content}\n\n[a.b]: /docs\n[owner/repo#3]: /issues/3\n[icons/logo.svg]: /logo.svg\n[a-b]: /control"
        );
        let ctx = LintContext::new(&content, crate::config::MarkdownFlavor::Standard, None);
        assert!(rule.check(&ctx).unwrap().is_empty());
    }

    #[test]
    fn repo_issue_shortcuts_are_checked_when_enabled() {
        let content = "See [owner/repo#1], [org/my.repo#2], [org/ignored#3], [src/utils], and [tool.rumdl].";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        assert!(MD052ReferenceLinkImages::new().check(&ctx).unwrap().is_empty());

        let rule = MD052ReferenceLinkImages::from_config_struct(MD052Config {
            shortcut_syntax: true,
            ignore: vec!["org/ignored#3".to_string()],
        });
        let warnings = rule.check(&ctx).unwrap();
        let messages: Vec<_> = warnings.iter().map(|warning| warning.message.as_str()).collect();
        assert_eq!(
            messages,
            [
                "Reference 'owner/repo#1' not found",
                "Reference 'org/my.repo#2' not found"
            ]
        );

        let content = format!("{content}\n\n[owner/repo#1]: /issues/1\n[org/my.repo#2]: /issues/2");
        let ctx = LintContext::new(&content, crate::config::MarkdownFlavor::Standard, None);
        assert!(rule.check(&ctx).unwrap().is_empty());
    }

    #[test]
    fn only_parsed_definitions_satisfy_references() {
        let rule = MD052ReferenceLinkImages::from_config_struct(MD052Config {
            shortcut_syntax: true,
            ..Default::default()
        });
        for malformed in [
            "[#7]:",
            "Running paragraph\n[#7]: /the",
            "[#7]: the writer sends a request with no field",
            "[#7]: /the \"title\" junk",
            "- Intro\n\n  [#7]: the writer sends a request with no field",
        ] {
            let content = format!("# Title\n\nSee [#7] here.\n\n{malformed}\n");
            let ctx = LintContext::new(&content, crate::config::MarkdownFlavor::Standard, None);
            let warnings = rule.check(&ctx).unwrap();
            let findings: Vec<_> = warnings
                .iter()
                .map(|warning| (warning.line, warning.message.as_str()))
                .collect();
            let message = if malformed.starts_with("Running") {
                "Reference '#7' not found: line 6 is part of the paragraph above it, \
                 not a definition; add a blank line before line 6"
            } else {
                "Reference '#7' not found"
            };
            assert_eq!(findings, [(3, message)], "{content}");
        }

        for definition in [
            "[#7]: /the \"title\"",
            "> [#7]:\n>   /the \"title\"",
            "- [#7]: /the",
            "[#7]: <>",
        ] {
            let content = format!("# Title\n\nSee [#7] here.\n\n{definition}\n");
            let ctx = LintContext::new(&content, crate::config::MarkdownFlavor::Standard, None);
            assert!(rule.check(&ctx).unwrap().is_empty(), "{content}");
        }
    }

    #[test]
    fn mkdocs_definitions_satisfy_references_after_prose_and_inside_admonitions() {
        let rule = MD052ReferenceLinkImages::from_config_struct(MD052Config {
            shortcut_syntax: true,
            ..Default::default()
        });
        let after_prose = "See [the docs][x].\nIntro line\n[x]: /docs\n";
        let standard = LintContext::new(after_prose, crate::config::MarkdownFlavor::Standard, None);
        assert_eq!(
            rule.check(&standard).unwrap()[0].message,
            "Reference 'x' not found: line 3 is part of the paragraph above it, \
             not a definition; add a blank line before line 3"
        );

        for content in [
            after_prose,
            "See [the docs][x].\n\nIntro\n[x]: /docs\n---\n",
            "See [the docs][x].\n\nIntro\n[x]: /docs\n===\n",
            "See [the docs][x].\n\nIntro\n[x]:\n===\n",
            "See [the docs][x].\n\nIntro\n[x]:\n/docs\n---\n",
            "See [the docs][x].\n\nIntro\n[x]:\n/docs\n===\n",
            "See [the docs][x].\n\n- Item\n\n    Intro\n    [x]:\n    /docs\n    ---\n",
            "See [the docs][x].\n\n- Item\n  [x]:\n  /docs\n  ---\n",
            "See [the docs][x].\n\nIntro\n[x]: /docs 'Bob's page'\n",
            "See [the docs][x].\n\nIntro\n[x]: <angle>trailing\n",
            "See [the docs][x].\n\nIntro\n[x]: /docs (My (nested) title)\n",
            "See [the docs][x].\n\nIntro\n[x]: /docs\n| a | b |\n|---|---|\n",
            "See [the docs][x].\n\n1. Item\n\n    [x]: /docs\n",
            "See [the docs][x].\nIntro line\n[x]:\n    #anchor\n",
            "!!! note\n    See [x].\n\n    [x]: /docs\n\nBody uses [y][x].\n",
            "!!! note\n    See [x].\n\n    [x]:\n        /docs\n\nBody uses [y][x].\n",
            "!!! note\r\n    See [x].\r\n\r\n    [x]: /docs \"Title\"   \r\n",
            "See [the docs][x].\n\n!!! note\n    - Item\n\n        [x]: /docs\n",
            "See [the docs][x].\n\n- Item\n\n    Intro\n    [x]: /docs\n",
            "See [the docs][x].\n\n!!! note\n    - Item\n\n        Intro\n        [x]: /docs\n",
            "See [the docs][x].\r\nIntro\r\n[x]:\r\n    /docs\r\n",
        ] {
            let ctx = LintContext::new(content, crate::config::MarkdownFlavor::MkDocs, None);
            assert!(rule.check(&ctx).unwrap().is_empty(), "{content}");
        }
    }

    #[test]
    fn definition_continuing_a_paragraph_is_named_in_the_warning() {
        let rule = MD052ReferenceLinkImages::new();
        let hint = |label: &str, line: usize| {
            format!(
                "Reference '{label}' not found: line {line} is part of the paragraph above it, \
                 not a definition; add a blank line before line {line}"
            )
        };
        for (source, label, line) in [
            ("See [the docs][uv].\n\nSome text\n[uv]: /docs\n", "uv", 4),
            ("See [the docs][uv].\r\n\r\nSome text\r\n[uv]: /docs\r\n", "uv", 4),
            (
                "See [the docs][uv].\n\nSome text\n   [uv]: <https://docs.astral.sh/uv/> \"uv\"\n",
                "uv",
                4,
            ),
            ("![Logo][logo]\n\nSome text\n[logo]: /logo.png\n", "Logo", 4),
            (
                "See [the docs][Straße  Ref].\n\nSome text\n[STRASSE ref]: /docs\n",
                "straße ref",
                4,
            ),
            (
                "See [the docs][uv].\n\n{%- if value %}\n[uv]: /docs\n{% endif %}\n",
                "uv",
                4,
            ),
        ] {
            let ctx = LintContext::new(source, crate::config::MarkdownFlavor::Standard, None);
            let result = rule.check(&ctx).unwrap();
            assert_eq!(result.len(), 1, "{source:?}: {result:?}");
            assert_eq!(result[0].message, hint(label, line), "{source:?}");
            let column = if source.starts_with('!') { 1 } else { 5 };
            assert_eq!((result[0].line, result[0].column), (1, column), "{source:?}");
            assert!(result[0].fix.is_none());

            // Following the advice resolves the reference.
            let mut lines: Vec<&str> = source.split_inclusive('\n').collect();
            let blank = if source.contains("\r\n") { "\r\n" } else { "\n" };
            lines.insert(line - 1, blank);
            let fixed = lines.concat();
            let ctx = LintContext::new(&fixed, crate::config::MarkdownFlavor::Standard, None);
            assert!(rule.check(&ctx).unwrap().is_empty(), "{fixed:?}");
        }
    }

    #[test]
    fn definition_like_lines_the_advice_would_not_fix_keep_the_plain_warning() {
        let rule = MD052ReferenceLinkImages::new();
        for source in [
            // Genuinely absent.
            "See [the docs][uv].\n\nSome text\n",
            // A different label.
            "See [the docs][uv].\n\nSome text\n[pip]: /pip\n",
            // A right-trimming tag above strips the blank line when rendered.
            "See [the docs][uv].\n\nSome text\n{% if value -%}\n[uv]: /docs\n{% endif %}\n",
            "See [the docs][uv].\n\nSome text {{ value -}}\n[uv]: /docs\n",
            // Not a definition even on its own line.
            "See [the docs][uv].\n\nSome text\n[uv]: /docs trailing prose\n",
            "See [the docs][uv].\n\nSome text\n[uv]:\n",
            // Two candidates: the advice would be ambiguous.
            "See [the docs][uv].\n\nSome text\n[uv]: /a\n\nMore text\n[uv]: /b\n",
            // Containers, where a blank line changes more than the definition.
            "See [the docs][uv].\n\n> Some text\n> [uv]: /docs\n",
            "See [the docs][uv].\n\n> Some text\n[uv]: /docs\n",
            "See [the docs][uv].\n\n- Some text\n  [uv]: /docs\n",
            // Indented four spaces: a blank line would make it code.
            "See [the docs][uv].\n\nSome text\n    [uv]: /docs\n",
            "See [the docs][uv].\n\nSome text\n\t[uv]: /docs\n",
            // A setext heading, not a paragraph.
            "See [the docs][uv].\n\nSome text\n[uv]: /docs\n---\n",
            // Inside a code span, comment or template region.
            "See [the docs][uv].\n\nSome `text\n[uv]: /docs` here\n",
            "See [the docs][uv].\n\nSome <!-- text\n[uv]: /docs --> here\n",
            "See [the docs][uv].\n\nSome {% set text\n[uv]: /docs %} here\n",
            "See [the docs][uv].\n\nSome `text\n[uv]: /docs\n` here\n",
            "See [the docs][uv].\n\nSome <!-- text\n[uv]: /docs\n--> here\n",
            "See [the docs][uv].\n\nSome {% set text = 1\n[uv]: /docs\n%} here\n",
        ] {
            let ctx = LintContext::new(source, crate::config::MarkdownFlavor::Standard, None);
            let result = rule.check(&ctx).unwrap();
            assert_eq!(result.len(), 1, "{source:?}: {result:?}");
            assert_eq!(result[0].message, "Reference 'uv' not found", "{source:?}");
        }

        // Python-Markdown reads a definition inside a paragraph, so MkDocs has nothing to report.
        let source = "See [the docs][uv].\n\nSome text\n[uv]: /docs\n";
        let ctx = LintContext::new(source, crate::config::MarkdownFlavor::MkDocs, None);
        assert!(rule.check(&ctx).unwrap().is_empty());
    }

    #[test]
    fn standalone_jinja_control_tags_do_not_hide_definitions() {
        let rule = MD052ReferenceLinkImages::new();
        for source in [
            "See [the docs][uv].\n\n{% if include_pip -%}\n[pip]: <https://pip.pypa.io/>\n{% endif -%}\n[uv]: <https://docs.astral.sh/uv/>\n",
            "See [the docs][uv].\r\n\r\n{% if value %}\r\n[uv]:\r\n  /docs\r\n{% endif %}\r\n",
            "See [the docs][uv].\n\n{% if value %}\n[uv]: /docs\n{% endif %}\n",
        ] {
            let ctx = LintContext::new(source, crate::config::MarkdownFlavor::Standard, None);
            assert!(rule.check(&ctx).unwrap().is_empty(), "{source}");
            assert!(ctx.reference_definition("uv").is_some());
        }
        for source in [
            "See [the docs][uv].\n\n{% if value %}\n[other]: /docs\n{% endif %}\n",
            "See [the docs][uv].\n\nText {% if value %}\n[uv]: /docs\n",
            "See [the docs][uv].\n\n{{ value }}\n[uv]: /docs\n",
            "See [the docs][uv].\n\n{% if value %}\n[uv]: /docs trailing prose\n{% endif %}\n",
            "See [the docs][uv].\n\n```markdown\n{% if value %}\n[uv]: /docs\n```\n",
            "See [the docs][uv].\n\n{% raw %}\n{% if value %}\n[uv]: /docs\n{% endraw %}\n",
            "See [the docs][uv].\n\n{%- raw %}\n{% if value %}\n[uv]: /docs\n{% endraw %}\n",
            "See [the docs][uv].\n\n[title]: /docs \"First\n{% if value %}\n[uv]: /bad\nlast\"\n",
            "See [the docs][uv].\n\n[title]: /docs\n[title]: /other \"First\n{% if value %}\n[uv]: /bad\nlast\"\n",
            "See [the docs][uv].\n{% if value -%}\n[uv]: /docs\n{% endif %}\n",
            "See [the docs][uv].\n\n{%- if value %}\n[uv]: /docs\n{% endif %}\n",
            "See [the docs][uv].\n\n{%}\n[uv]: /docs\n",
            "See [the docs][uv].\n{% if a %}\n\n{% else -%}\n[uv]: /docs\n{% endif %}\n",
            "See [the docs][uv]. {% if a -%}\n\n{% endif %}\n[uv]: /docs\n",
        ] {
            let ctx = LintContext::new(source, crate::config::MarkdownFlavor::Standard, None);
            assert_eq!(rule.check(&ctx).unwrap().len(), 1, "{source}");
            assert!(ctx.reference_definition("uv").is_none(), "{source}");
        }
    }

    #[test]
    fn mkdocs_reference_definitions_ignore_prose_and_literal_regions() {
        let rule = MD052ReferenceLinkImages::new();
        for content in [
            "See [the docs][x].\nIntro line\n[x]: /docs trailing prose\n",
            "See [the docs][x].\n\nIntro\n[x]: /docs 'Bob's page' trailing prose\n",
            "See [the docs][x].\n\nIntro\n[x]: /docs (My title) trailing prose\n",
            "See [the docs][x].\n\n[x]:\n===\n",
            "See [the docs][x].\n\n<!--\n[x]: /docs\n-->\n",
            "See [the docs][x].\n\n!!! note\n\n    ~~~markdown\n    [x]: /docs\n    ~~~\n",
            "See [the docs][x].\n\n!!! note\n    Note body.\n\n        [x]: /docs\n",
            "See [the docs][x].\n\n!!! note\n    Note body.\n        [x]: /docs\n",
            "See [the docs][x].\n\n!!! note\n    - Item\n        [x]: /docs\n",
            "See [the docs][x].\n\n- Item\n    Intro\n    [x]: /docs\n",
            "See [the docs][x].\n\n!!! note\n    Intro\n    [x]:\n    ***\n",
            "See [the docs][x].\nIntro line\n[x]:\n***\n",
            "See [the docs][x].\nIntro line\n[x]:\n#anchor\n",
        ] {
            let ctx = LintContext::new(content, crate::config::MarkdownFlavor::MkDocs, None);
            let warnings = rule.check(&ctx).unwrap();
            assert_eq!(warnings.len(), 1, "{content}");
            assert_eq!(warnings[0].message, "Reference 'x' not found", "{content}");
        }
    }

    #[test]
    fn test_numeric_and_short_reference_labels() {
        for label in ["x", "ab", "missing", "#44", "#4", "4", "44", "x4", "#a"] {
            for shortcut_syntax in [false, true] {
                let rule = MD052ReferenceLinkImages::from_config_struct(MD052Config {
                    shortcut_syntax,
                    ..Default::default()
                });
                for syntax in [
                    format!("[{label}]"),
                    format!("[text][{label}]"),
                    format!("[{label}][]"),
                    format!("![alt][{label}]"),
                ] {
                    let content = format!("See {syntax} here.");
                    let ctx = LintContext::new(&content, crate::config::MarkdownFlavor::Standard, None);
                    let result = rule.check(&ctx).unwrap();
                    let expected = usize::from(shortcut_syntax || syntax != format!("[{label}]"));
                    assert_eq!(result.len(), expected, "{content}, shortcut_syntax={shortcut_syntax}");
                    if expected == 1 {
                        assert_eq!(result[0].message, format!("Reference '{label}' not found"));
                        assert_eq!(result[0].column, 5);
                    }
                    let defined = format!("{content}\n\n[{label}]: https://example.com");
                    let ctx = LintContext::new(&defined, crate::config::MarkdownFlavor::Standard, None);
                    assert!(rule.check(&ctx).unwrap().is_empty(), "{defined}");
                }
            }
        }
    }

    #[test]
    fn test_numeric_shortcuts_respect_ignore_and_code_contexts() {
        let rule = MD052ReferenceLinkImages::from_config_struct(MD052Config {
            shortcut_syntax: true,
            ignore: vec!["#4".to_string(), "44".to_string()],
        });
        let content = "See [#4], [44], `[4]`, \\[x4], and [#a].";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].message, "Reference '#a' not found");
    }

    #[test]
    fn test_empty_and_whitespace_brackets_are_not_reference_labels() {
        let rule = MD052ReferenceLinkImages::from_config_struct(MD052Config {
            shortcut_syntax: true,
            ..Default::default()
        });
        for content in [
            "Empty [] and whitespace [ ] or [  ] or [\t] are not labels.",
            "| Empty | Space | Tab |\n| --- | --- | --- |\n| [] | [ ] | [\t] |",
        ] {
            let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
            assert!(rule.check(&ctx).unwrap().is_empty(), "{content}");
        }
    }

    #[test]
    fn test_mkdocs_auto_references_in_paragraphs_and_list_items() {
        let rule = MD052ReferenceLinkImages::new();
        for prefix in ["See ", "- ", "* ", "+ "] {
            let content = format!("{prefix}[OtherClass][], [mypackage.core.OtherClass][], and [`OtherClass`][].");
            let ctx = LintContext::new(&content, crate::config::MarkdownFlavor::MkDocs, None);
            let result = rule.check(&ctx).unwrap();
            // Qualified paths and backtick-wrapped identifiers are MkDocs
            // auto-references; an unresolved bare name is checked everywhere.
            assert_eq!(result.len(), 1, "{content}: {result:?}");
            assert_eq!(result[0].message, "Reference 'OtherClass' not found");
        }
    }

    #[test]
    fn test_output_example_section_ignored() {
        // Enable shortcut_syntax to test example section handling
        let rule = MD052ReferenceLinkImages::from_config_struct(MD052Config {
            shortcut_syntax: true,
            ..Default::default()
        });
        let content = "## Output\n\n[undefined]\n\n## Normal Section\n\n[missing]";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        // Only the reference outside the Output section should be flagged
        assert_eq!(result.len(), 1);
        assert!(result[0].message.contains("missing"));
    }

    fn example_section_lines(content: &str) -> Vec<usize> {
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let mut lines: Vec<usize> = MD052ReferenceLinkImages::compute_example_sections(&ctx)
            .into_iter()
            .collect();
        lines.sort_unstable();
        lines
    }

    #[test]
    fn test_example_section_spans_to_next_heading() {
        assert_eq!(
            example_section_lines("# T\n\n## Example\n\ntext\n\n## Next\n\nmore\n"),
            [3, 4, 5, 6]
        );
        // The last section runs to the end of the document.
        assert_eq!(example_section_lines("# T\n\n## Output\n\ntext\n"), [3, 4, 5]);
    }

    #[test]
    fn test_example_section_ignores_hash_lines_that_are_not_headings() {
        // A shell comment in a fence does not end the section.
        assert_eq!(
            example_section_lines("## Example\n\n```sh\n# a comment\n```\n\ntail\n"),
            [1, 2, 3, 4, 5, 6, 7]
        );
        // A `## Output` line in a fence does not start one.
        assert!(example_section_lines("# T\n\n```\n## Output\n```\n").is_empty());
        // Nor does a hashtag paragraph end one.
        assert_eq!(example_section_lines("## Example\n\n#tag\n\ntail\n"), [1, 2, 3, 4, 5]);
    }

    #[test]
    fn test_example_section_setext_and_closing_hashes() {
        assert_eq!(example_section_lines("Example\n-------\n\ntail\n"), [1, 2, 3, 4]);
        assert_eq!(example_section_lines("## Example ##\n\ntail\n"), [1, 2, 3]);
        assert_eq!(
            example_section_lines("## Example\n\ntail\n\nOther\n-----\n\nafter\n"),
            [1, 2, 3, 4]
        );
    }

    #[test]
    fn test_example_section_ignores_headings_in_containers() {
        assert!(example_section_lines("- ## Example\n\n  text\n").is_empty());
        assert!(example_section_lines("> ## Example\n\ntext\n").is_empty());
        assert_eq!(
            example_section_lines("## Example\n\n- # x\n\n> # y\n\ntail\n"),
            [1, 2, 3, 4, 5, 6, 7]
        );
    }

    #[test]
    fn test_reference_definitions_in_code_blocks_ignored() {
        let rule = MD052ReferenceLinkImages::new();
        let content = "[link][ref]\n\n```\n[ref]: https://example.com\n```";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        // Reference defined in code block should not count
        assert_eq!(result.len(), 1);
        assert!(result[0].message.contains("ref"));
    }

    #[test]
    fn test_multiple_references_to_same_undefined() {
        let rule = MD052ReferenceLinkImages::new();
        let content = "[first][missing] [second][missing] [third][missing]";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        // Should only report once per unique reference
        assert_eq!(result.len(), 1);
        assert!(result[0].message.contains("missing"));
    }

    #[test]
    fn test_reference_with_special_characters() {
        let rule = MD052ReferenceLinkImages::new();
        let content = "[text][ref-with-hyphens]\n\n[ref-with-hyphens]: https://example.com";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        assert_eq!(result.len(), 0);
    }

    #[test]
    fn test_issue_51_html_attribute_not_reference() {
        // Test for issue #51 - HTML attributes with square brackets shouldn't be treated as references
        let rule = MD052ReferenceLinkImages::new();
        let content = r#"# Example

## Test

Want to fill out this form?

<form method="post">
    <input type="email" name="fields[email]" id="drip-email" placeholder="email@domain.com">
</form>"#;
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        assert_eq!(
            result.len(),
            0,
            "HTML attributes with square brackets should not be flagged as undefined references"
        );
    }

    #[test]
    fn test_inline_code_not_flagged() {
        // Enable shortcut_syntax to test inline code detection
        let rule = MD052ReferenceLinkImages::from_config_struct(MD052Config {
            shortcut_syntax: true,
            ..Default::default()
        });

        // Test that arrays in inline code are not flagged as references
        let content = r#"# Test

Configure with `["JavaScript", "GitHub", "Node.js"]` in your settings.

Also, `[todo]` is not a reference link.

But this [reference] should be flagged.

And this `[inline code]` should not be flagged.
"#;

        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let warnings = rule.check(&ctx).unwrap();

        // Should only flag [reference], not the ones in backticks
        assert_eq!(warnings.len(), 1, "Should only flag one undefined reference");
        assert!(warnings[0].message.contains("'reference'"));
    }

    #[test]
    fn test_code_block_references_ignored() {
        // Enable shortcut_syntax to test code block handling
        let rule = MD052ReferenceLinkImages::from_config_struct(MD052Config {
            shortcut_syntax: true,
            ..Default::default()
        });

        let content = r#"# Test

```markdown
[undefined] reference in code block
![undefined] image in code block
```

[real-undefined] reference outside
"#;

        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let warnings = rule.check(&ctx).unwrap();

        // Should only flag [real-undefined], not the ones in code block
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].message.contains("'real-undefined'"));
    }

    #[test]
    fn test_html_comments_ignored() {
        // Test for issue #20 - MD052 should not flag content inside HTML comments
        let rule = MD052ReferenceLinkImages::new();

        // Test the exact case from issue #20
        let content = r#"<!--- write fake_editor.py 'import sys\nopen(*sys.argv[1:], mode="wt").write("2 3 4 4 2 3 2")' -->
<!--- set_env EDITOR 'python3 fake_editor.py' -->

```bash
$ python3 vote.py
3 votes for: 2
2 votes for: 3, 4
```"#;
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert_eq!(result.len(), 0, "Should not flag [1:] inside HTML comments");

        // Test various reference patterns inside HTML comments
        let content = r#"<!-- This is [ref1] and [ref2][ref3] -->
Normal [text][undefined]
<!-- Another [comment][with] references -->"#;
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert_eq!(
            result.len(),
            1,
            "Should only flag the undefined reference outside comments"
        );
        assert!(result[0].message.contains("undefined"));

        // Test multi-line HTML comments
        let content = r#"<!--
[ref1]
[ref2][ref3]
-->
[actual][undefined]"#;
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert_eq!(
            result.len(),
            1,
            "Should not flag references in multi-line HTML comments"
        );
        assert!(result[0].message.contains("undefined"));

        // Test mixed scenarios
        let content = r#"<!-- Comment with [1:] pattern -->
Valid [link][ref]
<!-- More [refs][in][comments] -->
![image][missing]

[ref]: https://example.com"#;
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert_eq!(result.len(), 1, "Should only flag missing image reference");
        assert!(result[0].message.contains("missing"));
    }

    #[test]
    fn test_frontmatter_ignored() {
        // Test for issue #24 - MD052 should not flag content inside frontmatter
        // Enable shortcut_syntax to test frontmatter handling
        let rule = MD052ReferenceLinkImages::from_config_struct(MD052Config {
            shortcut_syntax: true,
            ..Default::default()
        });

        // Test YAML frontmatter with arrays and references
        let content = r#"---
layout: post
title: "My Jekyll Post"
date: 2023-01-01
categories: blog
tags: ["test", "example"]
author: John Doe
---

# My Blog Post

This is the actual markdown content that should be linted.

[undefined] reference should be flagged.

## Section 1

Some content here."#;
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        // Should only flag [undefined] in the content, not the ["test", "example"] array in frontmatter
        assert_eq!(
            result.len(),
            1,
            "Should only flag the undefined reference outside frontmatter"
        );
        assert!(result[0].message.contains("undefined"));

        // Test TOML frontmatter
        let content = r#"+++
title = "My Post"
tags = ["example", "test"]
+++

# Content

[missing] reference should be flagged."#;
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert_eq!(
            result.len(),
            1,
            "Should only flag the undefined reference outside TOML frontmatter"
        );
        assert!(result[0].message.contains("missing"));
    }

    #[test]
    fn test_mkdocs_snippet_markers_not_flagged() {
        // Test for issue #68 - MkDocs snippet selection markers should not be flagged as undefined references
        // Enable shortcut_syntax to test snippet marker handling
        let rule = MD052ReferenceLinkImages::from_config_struct(MD052Config {
            shortcut_syntax: true,
            ..Default::default()
        });

        // Test snippet section markers
        let content = r#"# Document with MkDocs Snippets

Some content here.

# -8<- [start:remote-content]

This is the remote content section.

# -8<- [end:remote-content]

More content here.

<!-- --8<-- [start:another-section] -->
Content in another section
<!-- --8<-- [end:another-section] -->"#;
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::MkDocs, None);
        let result = rule.check(&ctx).unwrap();

        // Should not flag any snippet markers as undefined references
        assert_eq!(
            result.len(),
            0,
            "Should not flag MkDocs snippet markers as undefined references"
        );

        // Test that the snippet marker lines are properly skipped
        // but regular undefined references on other lines are still caught
        let content = r#"# Document

# -8<- [start:section]
Content with [reference] inside snippet section
# -8<- [end:section]

Regular [undefined] reference outside snippet markers."#;
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::MkDocs, None);
        let result = rule.check(&ctx).unwrap();

        assert_eq!(
            result.len(),
            2,
            "Should flag undefined references but skip snippet marker lines"
        );
        // The references inside the content should be flagged, but not start: and end:
        assert!(result[0].message.contains("reference"));
        assert!(result[1].message.contains("undefined"));

        // Test in standard mode - should flag the markers as undefined
        let content = r#"# Document

# -8<- [start:section]
# -8<- [end:section]"#;
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        assert_eq!(
            result.len(),
            2,
            "In standard mode, snippet markers should be flagged as undefined references"
        );
    }

    #[test]
    fn test_pandoc_citations_not_flagged() {
        // Test that Pandoc/RMarkdown/Quarto citation syntax is not flagged
        // Enable shortcut_syntax to test citation handling
        let rule = MD052ReferenceLinkImages::from_config_struct(MD052Config {
            shortcut_syntax: true,
            ..Default::default()
        });

        let content = r#"# Research Paper

We are using the **bookdown** package [@R-bookdown] in this sample book.
This was built on top of R Markdown and **knitr** [@xie2015].

Multiple citations [@citation1; @citation2; @citation3] are also supported.

Regular [undefined] reference should still be flagged.
"#;
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        // Should only flag the undefined reference, not the citations
        assert_eq!(
            result.len(),
            1,
            "Should only flag the undefined reference, not Pandoc citations"
        );
        assert!(result[0].message.contains("undefined"));
    }

    #[test]
    fn test_pandoc_inline_footnotes_not_flagged() {
        // Test that Pandoc inline footnote syntax is not flagged
        // Enable shortcut_syntax to test inline footnote handling
        let rule = MD052ReferenceLinkImages::from_config_struct(MD052Config {
            shortcut_syntax: true,
            ..Default::default()
        });

        let content = r#"# Math Document

You can use math in footnotes like this^[where we mention $p = \frac{a}{b}$].

Another footnote^[with some text and a [link](https://example.com)].

But this [reference] without ^ should be flagged.
"#;
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        // Should only flag the reference without ^
        assert_eq!(
            result.len(),
            1,
            "Should only flag the regular reference, not inline footnotes"
        );
        assert!(result[0].message.contains("reference"));
    }

    #[test]
    fn test_github_alerts_not_flagged() {
        // Test for issue #60 - GitHub alerts should not be flagged as undefined references
        // Enable shortcut_syntax to test GitHub alert handling
        let rule = MD052ReferenceLinkImages::from_config_struct(MD052Config {
            shortcut_syntax: true,
            ..Default::default()
        });

        // Test various GitHub alert types
        let content = r#"# Document with GitHub Alerts

> [!NOTE]
> This is a note alert.

> [!TIP]
> This is a tip alert.

> [!IMPORTANT]
> This is an important alert.

> [!WARNING]
> This is a warning alert.

> [!CAUTION]
> This is a caution alert.

Regular content with [undefined] reference."#;
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        // Should only flag the undefined reference, not the GitHub alerts
        assert_eq!(
            result.len(),
            1,
            "Should only flag the undefined reference, not GitHub alerts"
        );
        assert!(result[0].message.contains("undefined"));
        assert_eq!(result[0].line, 18); // Line with [undefined]

        // Test GitHub alerts with additional content
        let content = r#"> [!TIP]
> Here's a useful tip about [something].
> Multiple lines are allowed.

[something] is mentioned but not defined."#;
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        // Should flag only the [something] outside blockquotes
        // The test shows we're only catching one, which might be correct behavior
        // matching markdownlint's approach
        assert_eq!(result.len(), 1, "Should flag undefined reference");
        assert!(result[0].message.contains("something"));

        // Test GitHub alerts with proper references
        let content = r#"> [!NOTE]
> See [reference] for more details.

[reference]: https://example.com"#;
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        // Should not flag anything - [!NOTE] is GitHub alert and [reference] is defined
        assert_eq!(result.len(), 0, "Should not flag GitHub alerts or defined references");
    }

    #[test]
    fn test_ignore_config() {
        // Test that user-configured ignore list is respected
        let config = MD052Config {
            shortcut_syntax: true,
            ignore: vec!["Vec".to_string(), "HashMap".to_string(), "Option".to_string()],
        };
        let rule = MD052ReferenceLinkImages::from_config_struct(config);

        let content = r#"# Document with Custom Types

Use [Vec] for dynamic arrays.
Use [HashMap] for key-value storage.
Use [Option] for nullable values.
Use [Result] for error handling.
"#;
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        // Should only flag [Result] because it's not in ignore
        assert_eq!(result.len(), 1, "Should only flag names not in ignore");
        // The message preserves the author's original casing for shortcut references.
        assert!(result[0].message.contains("Result"));
    }

    #[test]
    fn test_ignore_case_insensitive() {
        // Test that ignore list is case-insensitive
        let config = MD052Config {
            shortcut_syntax: true,
            ignore: vec!["Vec".to_string()],
        };
        let rule = MD052ReferenceLinkImages::from_config_struct(config);

        let content = r#"# Case Insensitivity Test

[Vec] should be ignored.
[vec] should also be ignored (different case, same match).
[VEC] should also be ignored (different case, same match).
[undefined] should be flagged (not in ignore list).
"#;
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        // Should only flag [undefined] because ignore is case-insensitive
        assert_eq!(result.len(), 1, "Should only flag non-ignored reference");
        assert!(result[0].message.contains("undefined"));
    }

    #[test]
    fn test_ignore_empty_by_default() {
        // Test that empty ignore list doesn't affect existing behavior
        let rule = MD052ReferenceLinkImages::new();

        let content = "[text][undefined]";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        // Should still flag undefined references
        assert_eq!(result.len(), 1);
        assert!(result[0].message.contains("undefined"));
    }

    #[test]
    fn test_ignore_with_reference_links() {
        // Test ignore list with full reference link syntax [text][ref]
        let config = MD052Config {
            shortcut_syntax: false,
            ignore: vec!["CustomType".to_string()],
        };
        let rule = MD052ReferenceLinkImages::from_config_struct(config);

        let content = r#"# Test

See [documentation][CustomType] for details.
See [other docs][MissingRef] for more.
"#;
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        // Debug: print warnings if test fails
        for (i, w) in result.iter().enumerate() {
            eprintln!("Warning {}: {}", i, w.message);
        }

        // Should flag [MissingRef] but not [CustomType]
        // Note: reference IDs are lowercased in the message
        assert_eq!(result.len(), 1, "Expected 1 warning, got {}", result.len());
        assert!(
            result[0].message.contains("missingref"),
            "Expected 'missingref' in message: {}",
            result[0].message
        );
    }

    #[test]
    fn test_ignore_multiple() {
        // Test multiple ignored names work correctly
        let config = MD052Config {
            shortcut_syntax: true,
            ignore: vec![
                "i32".to_string(),
                "u64".to_string(),
                "String".to_string(),
                "Arc".to_string(),
                "Mutex".to_string(),
            ],
        };
        let rule = MD052ReferenceLinkImages::from_config_struct(config);

        let content = r#"# Types

[i32] [u64] [String] [Arc] [Mutex] [Box]
"#;
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        // Note: i32 and u64 are already in the hardcoded list, so they'd be skipped anyway
        // String is NOT in the hardcoded list, so we test that the user config works
        // [Box] should be flagged (not in ignore)
        assert_eq!(result.len(), 1);
        // The message preserves the author's original casing for shortcut references.
        assert!(result[0].message.contains("Box"));
    }

    #[test]
    fn test_nested_code_fences_reference_extraction() {
        // A 4-backtick fence wrapping a 3-backtick fence should treat the inner
        // ``` as content, not a code block boundary.
        let rule = MD052ReferenceLinkImages::new();

        let content = "````\n```\n[ref-inside]: https://example.com\n```\n````\n\n[Use this link][ref-inside]";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();

        // The reference definition is inside a code block (the outer ````),
        // so it should NOT be recognized as a definition.
        // Therefore [ref-inside] should be flagged as undefined.
        assert_eq!(
            result.len(),
            1,
            "Reference defined inside nested code fence should not count as a definition"
        );
        assert!(result[0].message.contains("ref-inside"));
    }

    #[test]
    fn test_pandoc_flavor_skips_citations() {
        // Pandoc citations ([@key]) are bibliography references, not undefined reference
        // links. MD052 should skip them under Pandoc flavor, mirroring the Quarto skip.
        let rule = MD052ReferenceLinkImages::new();
        let content = "See [@smith2020] for details.\n";
        let ctx = LintContext::new(content, crate::config::MarkdownFlavor::Pandoc, None);
        let result = rule.check(&ctx).unwrap();
        assert!(
            result.is_empty(),
            "MD052 should skip Pandoc citations under Pandoc flavor: {result:?}"
        );
    }

    #[test]
    fn md052_pandoc_skips_implicit_header_refs_with_shortcut_syntax() {
        // Implicit header references (`[Section name]` resolving to a heading
        // whose Pandoc slug matches the bracketed text) only flow through
        // MD052's shortcut-syntax regex path — pulldown-cmark drops them as
        // broken links before they reach `ctx.links()`. Enabling
        // `shortcut_syntax = true` exercises the SHORTCUT_REF_REGEX scan where
        // the Pandoc implicit-header-ref guard lives.
        use crate::config::MarkdownFlavor;
        let rule = MD052ReferenceLinkImages::from_config_struct(MD052Config {
            shortcut_syntax: true,
            ..Default::default()
        });
        let content = "# My Section\n\nSee [My Section] for details.\n";

        // Under Standard flavor (no implicit-header-ref resolution), shortcut
        // checking flags the bracketed text as undefined.
        let ctx_std = LintContext::new(content, MarkdownFlavor::Standard, None);
        let std_result = rule.check(&ctx_std).unwrap();
        assert_eq!(
            std_result.len(),
            1,
            "Standard flavor with shortcut_syntax should flag [My Section]: {std_result:?}"
        );

        // Under Pandoc flavor, the implicit-header-ref guard resolves it.
        let ctx_pandoc = LintContext::new(content, MarkdownFlavor::Pandoc, None);
        let pandoc_result = rule.check(&ctx_pandoc).unwrap();
        assert!(
            pandoc_result.is_empty(),
            "Pandoc flavor should accept [My Section] as an implicit header ref: {pandoc_result:?}"
        );
    }

    #[test]
    fn test_md052_complex_undefined_reference() {
        let rule = MD052ReferenceLinkImages::from_config(&crate::config::Config::default());
        // Undefined reference with complex text containing brackets in code span
        let content = "Check [link `code [with brackets]` text][undefined_ref] for details.\n";
        let ctx = crate::lint_context::LintContext::new(content, crate::config::MarkdownFlavor::Standard, None);
        let result = rule.check(&ctx).unwrap();
        assert_eq!(
            result.len(),
            1,
            "Undefined reference in complex link must be flagged: {result:?}"
        );
        assert_eq!(result[0].message, "Reference 'undefined_ref' not found");
    }
}
