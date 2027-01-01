use super::document_parser::{LineEvent, PendingLineEvents};
use super::scratch::LineFlags;
use crate::config::MarkdownFlavor;
use crate::utils::blockquote::parse_blockquote_prefix;
use crate::utils::calculate_indentation_width_default;
use crate::utils::code_block_utils::CodeBlockUtils;
use pulldown_cmark::Options;

use super::types::*;
use super::{ListItems, SkipByteRanges};

/// The indices of the lines a byte range touches.
pub(super) fn spanned_lines(lines: &[LineInfo], start: usize, end: usize) -> std::ops::Range<usize> {
    let first = lines
        .partition_point(|line| line.byte_offset <= start)
        .saturating_sub(1);
    let touched = lines[first..].iter().take_while(|line| line.byte_offset < end).count();
    first..first + touched
}

/// Pre-compute basic line information (without headings/blockquotes)
/// Also returns emphasis spans from the shared analysis or a separate dialect reading.
/// `parser_input` is what the parser reads: the content with code it cannot see masked.
#[allow(clippy::too_many_arguments)]
pub(super) fn compute_basic_line_info(
    content: &str,
    parser_input: &str,
    content_lines: &[&str],
    line_offsets: &[usize],
    code_blocks: &[(usize, usize)],
    flavor: MarkdownFlavor,
    skip_ranges: &SkipByteRanges<'_>,
    pending_lines: PendingLineEvents,
) -> (Vec<LineInfo>, Vec<SourceEmphasisSpan>) {
    let front_matter_end = skip_ranges.front_matter_end;
    let mut lines = Vec::with_capacity(content_lines.len());

    let extension_line_map = if flavor.supports_kramdown_syntax() {
        Some(compute_kramdown_extension_line_map(content_lines))
    } else {
        None
    };

    // Pre-compute which lines are in code blocks.
    //
    // Kramdown extension blocks are non-markdown regions. Fences inside them may cause
    // pulldown-cmark to report a code block that leaks past {:/...} when the fence is
    // unclosed inside the extension block. Filter out code blocks that start inside
    // extension blocks so post-block lines are not incorrectly marked as code.
    let filtered_code_blocks;
    let code_blocks_for_map = if let Some(extension_line_map) = &extension_line_map {
        filtered_code_blocks =
            filter_code_blocks_starting_in_extension_blocks(content, line_offsets, code_blocks, extension_line_map);
        filtered_code_blocks.as_slice()
    } else {
        code_blocks
    };

    let code_block_map = compute_code_block_line_map(content, line_offsets, code_blocks_for_map);

    // Pre-compute which lines are in math blocks ($$ ... $$)
    let math_block_map = if content.contains("$$") {
        compute_math_block_line_map(content_lines, &code_block_map)
    } else {
        LineFlags::new(0)
    };

    // Run pulldown on a masked view of kramdown extension-block lines so parser state
    // from non-Markdown regions (like unclosed fences) can't leak into real Markdown.
    // The masked content preserves byte length and newline positions for offset stability.
    let pulldown_content;
    let pulldown_input = match extension_line_map.as_deref() {
        // Only build the masked copy when there is actually an extension block
        // to mask; otherwise the mask would clone the whole document for nothing.
        Some(map) if map.iter().any(|&in_ext| in_ext) => {
            pulldown_content = mask_kramdown_extension_lines(parser_input, line_offsets, map);
            pulldown_content.as_str()
        }
        _ => parser_input,
    };

    // Consume shared list/emphasis facts when the input has the same reading.
    let (list_items, emphasis_spans) = pending_lines.finish(
        pulldown_input,
        line_offsets,
        front_matter_end,
        code_blocks_for_map,
        flavor,
        std::ptr::eq(pulldown_input.as_ptr(), parser_input.as_ptr()),
    );

    for (i, line) in content_lines.iter().enumerate() {
        let byte_offset = line_offsets.get(i).copied().unwrap_or(0);
        // A space takes one byte and one column. Only tabs need expansion.
        let indent = line
            .as_bytes()
            .iter()
            .position(|&b| !matches!(b, b' ' | b'\t'))
            .unwrap_or(line.len());
        let visual_indent = if line.as_bytes()[..indent].contains(&b'\t') {
            calculate_indentation_width_default(line)
        } else {
            indent
        };

        // A quote with no text is blank. Unicode spaces remain paragraph text.
        let text = &line[indent..];
        let text = parse_blockquote_prefix(text).map_or(text, |quote| quote.content);
        let is_blank = text.bytes().all(|b| matches!(b, b' ' | b'\t' | b'\r'));

        // Use pre-computed map for O(1) lookup instead of O(m) iteration
        let in_code_block = code_block_map.get(i).copied().unwrap_or(false);

        // Detect list items (skip if in frontmatter, in mkdocstrings block, or in HTML comment)
        let in_mkdocstrings =
            crate::utils::mkdocstrings_refs::is_within_autodoc_block_ranges(skip_ranges.autodoc_ranges, byte_offset);
        // Use the line's content bounds (indent and trailing whitespace trimmed) so an
        // indented HTML comment, whose `<!--` begins after the leading whitespace, is
        // still recognised as being inside the comment range.
        let in_html_comment = !skip_ranges.html_comment_ranges.is_empty()
            && crate::utils::skip_context::is_line_entirely_in_sorted_html_comment(
                skip_ranges.html_comment_ranges,
                byte_offset + indent,
                byte_offset + line.trim_end().len(),
            );

        let in_front_matter = front_matter_end > 0 && i < front_matter_end;

        // Compute in_math_block before list detection so lines inside $$ ... $$ blocks
        // are not misidentified as list items due to leading +/- operators.
        let in_math_block = math_block_map.get(i).copied().unwrap_or(false);

        let is_hr = !in_code_block && !in_front_matter && is_horizontal_rule_line(line);

        let in_pandoc_div = flavor.is_pandoc_compatible()
            && crate::utils::pandoc::is_within_div_block_ranges(skip_ranges.pandoc_div_ranges, byte_offset);

        // Detect div marker lines (::: opening/closing) outside code blocks and front matter
        let is_div_marker = !in_code_block && !in_front_matter && line.trim_start().starts_with(":::");

        let in_pymdown_block = flavor == MarkdownFlavor::MkDocs
            && crate::utils::pymdown_blocks::is_within_block_ranges(skip_ranges.pymdown_block_ranges, byte_offset);
        // A block's fences are its structure: `/// note` opens the block and
        // `///` closes it, and neither is text of the body between them. The
        // flavor passes add the markers of the containers they detect.
        let is_container_marker = in_pymdown_block
            && !in_code_block
            && (crate::utils::pymdown_blocks::is_block_open(line)
                || crate::utils::pymdown_blocks::is_block_close(line));

        lines.push(LineInfo {
            byte_offset,
            byte_len: line.len(),
            indent,
            visual_indent,
            is_blank,
            in_code_block,
            in_front_matter,
            in_html_block: false,
            in_list_block: false,
            in_table_block: false,
            in_html_comment,
            list_item: None,
            heading: None,
            atx_missing_space: None,
            is_setext_heading_text: false,
            heading_container: None,
            blockquote: None,
            in_mkdocstrings,
            in_esm_block: false,
            in_code_span_continuation: false,
            is_horizontal_rule: is_hr,
            in_math_block,
            in_pandoc_div,
            is_div_marker,
            is_container_marker,
            in_jsx_expression: false,
            in_mdx_comment: false,
            in_admonition: false,
            in_content_tab: false,
            in_mkdocs_html_markdown: false,
            in_markdown_span: false,
            closes_markdown_element: false,
            in_definition_list: false,
            in_obsidian_comment: false,
            in_pymdown_block,
            in_kramdown_extension_block: false,
            is_kramdown_block_ial: false,
            in_jsx_block: false,
            jsx_element: None,
            is_mdx_flow: false,
            in_footnote_definition: false,
            in_myst_directive: false,
            is_myst_comment: false,
            is_myst_target: false,
            is_myst_block_break: false,
        });
    }

    // A line like `- 1. item` opens two items. Keep its outermost marker.
    for (index, item) in list_items {
        if let Some(line) = lines.get_mut(index)
            && line.list_item.is_none()
            && !line.in_math_block
            && !line.in_front_matter
            && !line.in_html_comment
            && !line.in_mkdocstrings
        {
            line.list_item = Some(Box::new(item));
        }
    }

    (lines, emphasis_spans)
}

/// Build a per-line map of kramdown extension-block membership.
fn compute_kramdown_extension_line_map(content_lines: &[&str]) -> Vec<bool> {
    use crate::utils::kramdown_utils;

    let mut in_extension_block = false;
    let mut extension_lines = vec![false; content_lines.len()];

    for (i, line) in content_lines.iter().enumerate() {
        let trimmed = line.trim();

        if in_extension_block {
            extension_lines[i] = true;
            if kramdown_utils::is_kramdown_extension_close(trimmed) {
                in_extension_block = false;
            }
            continue;
        }

        if kramdown_utils::is_kramdown_extension_self_closing(trimmed) {
            extension_lines[i] = true;
            continue;
        }

        if kramdown_utils::is_kramdown_extension_open(trimmed) {
            extension_lines[i] = true;
            in_extension_block = true;
        }
    }

    extension_lines
}

/// Replace every non-newline byte on kramdown extension-block lines with spaces.
///
/// This preserves byte length and line offsets while preventing pulldown-cmark from
/// interpreting extension-block contents as real Markdown.
pub(super) fn mask_kramdown_extension_lines(
    content: &str,
    line_offsets: &[usize],
    extension_line_map: &[bool],
) -> String {
    let mut masked = content.as_bytes().to_vec();

    for (line_idx, in_extension) in extension_line_map.iter().enumerate() {
        if !in_extension {
            continue;
        }

        let Some(start) = line_offsets.get(line_idx).copied() else {
            continue;
        };
        let end = line_offsets
            .get(line_idx + 1)
            .copied()
            .unwrap_or(content.len())
            .min(content.len());
        if start >= end || start >= masked.len() {
            continue;
        }
        let end = end.min(masked.len());

        for b in &mut masked[start..end] {
            if *b != b'\n' && *b != b'\r' {
                *b = b' ';
            }
        }
    }

    // Replacing bytes with ASCII space preserves UTF-8 validity.
    String::from_utf8(masked).expect("masked kramdown content should remain valid UTF-8")
}

/// Remove parser-reported code blocks that begin inside kramdown extension blocks.
fn filter_code_blocks_starting_in_extension_blocks(
    content: &str,
    line_offsets: &[usize],
    code_blocks: &[(usize, usize)],
    extension_line_map: &[bool],
) -> Vec<(usize, usize)> {
    code_blocks
        .iter()
        .copied()
        .filter(|(start, _end)| {
            let safe_start = if *start > 0 && !content.is_char_boundary(*start) {
                let mut boundary = *start;
                while boundary > 0 && !content.is_char_boundary(boundary) {
                    boundary -= 1;
                }
                boundary
            } else {
                *start
            };

            let first_line_after = line_offsets.partition_point(|&offset| offset <= safe_start);
            let first_line = first_line_after.saturating_sub(1);

            !extension_line_map.get(first_line).copied().unwrap_or(false)
        })
        .collect()
}

/// Pre-compute which lines are in code blocks - O(m*n) where m=code_blocks, n=lines
/// Returns a `Vec<bool>` where index i indicates if line i is in a code block
pub(super) fn compute_code_block_line_map(
    content: &str,
    line_offsets: &[usize],
    code_blocks: &[(usize, usize)],
) -> LineFlags {
    let num_lines = line_offsets.len();
    let mut in_code_block = LineFlags::new(num_lines);

    for &(start, end) in code_blocks {
        let safe_start = if start > 0 && !content.is_char_boundary(start) {
            let mut boundary = start;
            while boundary > 0 && !content.is_char_boundary(boundary) {
                boundary -= 1;
            }
            boundary
        } else {
            start
        };

        let safe_end = if end < content.len() && !content.is_char_boundary(end) {
            let mut boundary = end;
            while boundary < content.len() && !content.is_char_boundary(boundary) {
                boundary += 1;
            }
            boundary
        } else {
            end.min(content.len())
        };

        let first_line_after = line_offsets.partition_point(|&offset| offset <= safe_start);
        let first_line = first_line_after.saturating_sub(1);
        let last_line = line_offsets.partition_point(|&offset| offset < safe_end);

        for flag in in_code_block.iter_mut().take(last_line).skip(first_line) {
            *flag = true;
        }
    }

    in_code_block
}

/// Pre-compute which lines are entirely inside `$$ ... $$` math blocks.
///
/// This is a coarse, blockquote-aware optimization: a line is flagged only
/// when it contains no Markdown that should be linted (interior lines and
/// bare/LaTeX-only fence lines). Lines that mix a fence with trailing prose
/// (`$$ and __x__`) are left unflagged so the byte-level math filter can
/// distinguish the math span from the prose. A line is flagged only when its
/// single line-start `$$...$$` span covers the whole line (nothing but
/// whitespace after the first closing `$$`). A multi-line block opens only on
/// a line whose (blockquote-stripped) content starts with `$$`, has no close
/// on the same line, and has a closing `$$` on some later line; it closes on
/// the first subsequent line containing `$$`. An opener with no closer
/// anywhere is dropped, not allowed to swallow the rest of the document. This
/// mirrors the byte-level `math_block_ranges` model - only a line-start `$$`
/// opens a span, and an unmatched opener is a literal - so line- and
/// byte-level rules agree.
pub(super) fn compute_math_block_line_map(content_lines: &[&str], code_block_map: &[bool]) -> LineFlags {
    let num_lines = content_lines.len();
    let mut in_math_block = LineFlags::new(num_lines);

    // Precompute the highest-index non-code line that carries a `$$` marker
    // (after blockquote stripping). An opener with no inline closer opens a
    // multi-line block iff some later line carries `$$`; comparing against this
    // single value makes that check O(1) instead of a full forward scan per
    // unclosed opener.
    let last_marker_line: Option<usize> = content_lines.iter().enumerate().rev().find_map(|(j, l)| {
        if code_block_map.get(j).copied().unwrap_or(false) {
            return None;
        }
        let t = l.trim();
        let icj = crate::utils::blockquote::parse_blockquote_prefix(t).map_or(t, |p| p.content.trim());
        icj.contains("$$").then_some(j)
    });

    let mut inside_math = false;

    for (i, line) in content_lines.iter().enumerate() {
        if code_block_map.get(i).copied().unwrap_or(false) {
            continue;
        }

        let trimmed = line.trim();
        // Strip blockquote prefix so that `> $$` is recognized as a math delimiter
        let ic = crate::utils::blockquote::parse_blockquote_prefix(trimmed).map_or(trimmed, |p| p.content.trim());

        if inside_math {
            in_math_block[i] = true;
            if let Some(close) = ic.find("$$") {
                let after = ic[close + 2..].trim();
                // A non-empty remainder after the closing `$$` is Markdown
                // prose; defer to the byte-level filter rather than skipping
                // the whole line.
                if !after.is_empty() {
                    in_math_block[i] = false;
                }
                // The block closes here. Any further `$$` in the trailing
                // prose is mid-line and cannot open a new multi-line block
                // (openers must begin a line), so the block stays closed -
                // matching the byte-level `math_block_ranges` model.
                inside_math = false;
            }
            // No `$$` on this line: still interior, stay inside.
        } else if let Some(after_open) = ic.strip_prefix("$$") {
            // Mirror the byte-level `math_block_ranges` model exactly: only a
            // `$$` that begins the line opens a span, and it closes at the
            // very next `$$`. Any later `$$` is mid-line and opens nothing.
            //
            // - No closing `$$` on the line: the line-start delimiter opens a
            //   multi-line block ONLY if a closing `$$` appears on a later
            //   line. An opener with no closer anywhere is a literal and is
            //   dropped, exactly as `math_block_ranges` drops an unmatched
            //   opener instead of swallowing the rest of the document.
            // - A closing `$$` with only whitespace after it: the whole line
            //   is that one display span and has nothing lintable, so flag it
            //   as a cheap whole-line skip.
            // - Anything else after the closing `$$` (prose, or further
            //   non-opening `$$` spans like `$$x$$ $$ _y_ $$`): leave the
            //   line unflagged so trailing prose stays lintable. Rules that
            //   need per-span precision on such mixed lines (MD049) also
            //   apply the byte-level math filter, so the leading span is
            //   still exempted while the trailing prose is checked.
            match after_open.find("$$") {
                None => {
                    // The opener has no inline closer; it opens a multi-line
                    // block iff some later non-code line carries `$$`. That is
                    // exactly `last_marker_line > i` (the precomputed scan uses
                    // the same blockquote/code-block treatment as the close
                    // loop, so the decision is identical).
                    let has_closer = last_marker_line.is_some_and(|last| last > i);
                    if has_closer {
                        in_math_block[i] = true;
                        inside_math = true;
                    }
                }
                Some(close_rel) => {
                    if after_open[close_rel + 2..].trim().is_empty() {
                        in_math_block[i] = true;
                    }
                }
            }
        }
    }

    in_math_block
}

/// Detect list items and emphasis spans in a single pulldown-cmark pass.
/// Returns both list items (for LineInfo) and emphasis spans (for MD030).
pub(super) fn detect_list_items_and_emphasis_with_pulldown(
    content: &str,
    line_offsets: &[usize],
    flavor: MarkdownFlavor,
    front_matter_end: usize,
    code_blocks: &[(usize, usize)],
) -> (ListItems, Vec<SourceEmphasisSpan>) {
    let mut options = Options::empty();
    options.insert(Options::ENABLE_TABLES);
    options.insert(Options::ENABLE_FOOTNOTES);
    options.insert(Options::ENABLE_STRIKETHROUGH);
    options.insert(Options::ENABLE_TASKLISTS);
    options.insert(Options::ENABLE_GFM);

    // Suppress unused variable warning
    let _ = flavor;

    let body = crate::utils::parser_options::MarkdownBody::new(content, line_offsets, front_matter_end);
    let parser = body.metadata_events().chain(body.events(options));
    collect_list_items_and_emphasis(
        content,
        line_offsets,
        front_matter_end,
        code_blocks,
        parser.filter_map(|(event, range)| LineEvent::from_event(&event, &range)),
    )
}

pub(super) fn collect_list_items_and_emphasis(
    content: &str,
    line_offsets: &[usize],
    front_matter_end: usize,
    code_blocks: &[(usize, usize)],
    events: impl Iterator<Item = LineEvent>,
) -> (ListItems, Vec<SourceEmphasisSpan>) {
    let mut list_items = ListItems::new();
    let mut emphasis_spans = Vec::new();
    let mut list_depth: usize = 0;
    let mut list_stack: Vec<bool> = Vec::new();

    for event in events {
        match event {
            // Capture emphasis spans (for MD030's emphasis detection)
            LineEvent::Emphasis {
                start: match_start,
                end: match_end,
                strong,
            } => {
                let marker_count = if strong { 2 } else { 1 };

                if !CodeBlockUtils::is_in_code_block_or_span(code_blocks, match_start) {
                    let marker = content[match_start..].chars().next().unwrap_or('*');
                    if marker == '*' || marker == '_' {
                        let line_idx = match line_offsets.binary_search(&match_start) {
                            Ok(idx) => idx,
                            Err(idx) => idx.saturating_sub(1),
                        };
                        let line_num = line_idx + 1;
                        let line_start = line_offsets.get(line_idx).copied().unwrap_or(0);
                        let col_start = match_start - line_start;
                        let col_end = match_end - line_start;

                        emphasis_spans.push(SourceEmphasisSpan {
                            line: line_num,
                            start_col: col_start,
                            end_col: col_end,
                            byte_offset: match_start,
                            byte_end: match_end,
                            marker,
                            is_strong: marker_count == 2,
                        });
                    }
                }
            }
            LineEvent::ListStart(is_ordered) => {
                list_depth += 1;
                list_stack.push(is_ordered);
            }
            LineEvent::ListEnd => {
                list_depth = list_depth.saturating_sub(1);
                list_stack.pop();
            }
            LineEvent::ItemStart(item_start) if list_depth > 0 => {
                let current_list_is_ordered = list_stack.last().copied().unwrap_or(false);

                let mut line_idx = match line_offsets.binary_search(&item_start) {
                    Ok(idx) => idx,
                    Err(idx) => idx.saturating_sub(1),
                };

                if item_start < content.len() && content.as_bytes()[item_start] == b'\n' {
                    line_idx += 1;
                }

                if front_matter_end > 0 && line_idx < front_matter_end {
                    continue;
                }

                // Nested items on the same line share its outer marker.
                if list_items.last().is_some_and(|(index, _)| *index == line_idx) {
                    continue;
                }
                if line_idx < line_offsets.len() {
                    let line_start_byte = line_offsets[line_idx];
                    let line_end = line_offsets.get(line_idx + 1).copied().unwrap_or(content.len());
                    let line = &content[line_start_byte..line_end.min(content.len())];

                    let line = line
                        .strip_suffix('\n')
                        .or_else(|| line.strip_suffix("\r\n"))
                        .unwrap_or(line);

                    let blockquote_parse = parse_blockquote_prefix(line);
                    let (blockquote_prefix_len, line_to_parse) = if let Some(parsed) = blockquote_parse {
                        (parsed.prefix.len(), parsed.content)
                    } else {
                        (0, line)
                    };

                    if let Some(item) = list_item_info(line_to_parse, blockquote_prefix_len, current_list_is_ordered) {
                        list_items.push((line_idx, item));
                    }
                }
            }
            LineEvent::ItemStart(_) => {}
        }
    }

    (list_items, emphasis_spans)
}

/// Read the marker and padding of an item the document parser has identified.
pub(super) fn list_item_info(line: &str, prefix_len: usize, ordered: bool) -> Option<ListItemInfo> {
    let (leading, marker, spacing, number) = if ordered {
        let (leading, digits, delimiter, spacing, _) = parse_ordered_list(line)?;
        (leading, format!("{digits}{delimiter}"), spacing, digits.parse().ok())
    } else {
        let (leading, marker, spacing, _) = parse_unordered_list(line)?;
        (leading, marker.to_string(), spacing, None)
    };
    let marker_column = prefix_len + leading.len();
    Some(ListItemInfo {
        content_column: marker_column + marker.len() + spacing.len(),
        marker_column,
        marker,
        is_ordered: ordered,
        number,
        commonmark_items: Vec::new(),
    })
}

// Most prose bytes need no action. Filter them with one indexed load
// before dispatching to the marker-specific branches in source_layout.
const SOURCE_MARKERS: [bool; 256] = {
    let markers = b"#*_-+>|[]`<!$=:@w\n";
    let mut found = [false; 256];
    let mut i = 0;
    while i < markers.len() {
        found[markers[i] as usize] = true;
        i += 1;
    }
    found
};

/// Source locations and ASCII marker counts from one reading of the bytes.
/// Line slices follow `str::lines`, while offsets also include the empty line
/// after a final newline, as position conversions require.
pub(super) struct SourceLayout<'a> {
    pub(super) offsets: Vec<usize>,
    pub(super) lines: Vec<&'a str>,
    pub(super) frequency: CharFrequency,
    pub(super) candidates: super::candidates::LineCandidates,
}

pub(super) fn source_layout(content: &str) -> SourceLayout<'_> {
    let mut layout = SourceLayout {
        offsets: vec![0],
        lines: Vec::new(),
        frequency: CharFrequency::default(),
        candidates: super::candidates::LineCandidates::default(),
    };
    let bytes = content.as_bytes();
    let mut start = 0;
    let mut signals = 0;
    // All counted markers are ASCII, so UTF-8 continuation bytes cannot match.
    // A newline is also a character boundary for the borrowed line slices.
    for (index, &byte) in bytes.iter().enumerate() {
        if !SOURCE_MARKERS[byte as usize] {
            continue;
        }
        match byte {
            b'#' => {
                layout.frequency.hash_count += 1;

                signals |= super::candidates::HASH;
            }
            b'*' => {
                layout.frequency.asterisk_count += 1;
                signals |= super::candidates::EMPHASIS;
            }
            b'_' => {
                layout.frequency.underscore_count += 1;
                signals |= super::candidates::EMPHASIS;
            }
            b'-' => layout.frequency.hyphen_count += 1,
            b'+' => layout.frequency.plus_count += 1,
            b'>' => layout.frequency.gt_count += 1,
            b'|' => layout.frequency.pipe_count += 1,
            b'[' => layout.frequency.bracket_count += 1,
            b']' => match bytes.get(index + 1) {
                Some(b':') => signals |= super::candidates::REFERENCE_DEFINITION,
                Some(b'(' | b'[') => signals |= super::candidates::LINK_TARGET,
                _ => {}
            },
            b'`' => layout.frequency.backtick_count += 1,
            b'<' => layout.frequency.lt_count += 1,
            b'!' => layout.frequency.exclamation_count += 1,
            b'$' => signals |= super::candidates::DOLLAR,
            b'=' => signals |= super::candidates::EQUALS,
            b':' | b'@' => signals |= super::candidates::URL,
            b'w' if bytes[index..].starts_with(b"www.") => signals |= super::candidates::URL,
            b'\n' => {
                layout.frequency.newline_count += 1;
                let end = if index > start && bytes[index - 1] == b'\r' {
                    index - 1
                } else {
                    index
                };
                if end > start && bytes[end - 1] == b' ' {
                    signals |= super::candidates::TRAILING_SPACE;
                }
                layout.candidates.record(layout.lines.len(), signals);
                signals = 0;
                layout.lines.push(&content[start..end]);
                start = index + 1;
                layout.offsets.push(start);
            }
            _ => {}
        }
    }
    if start < content.len() {
        if bytes.last() == Some(&b' ') {
            signals |= super::candidates::TRAILING_SPACE;
        }
        layout.candidates.record(layout.lines.len(), signals);
        layout.lines.push(&content[start..]);
    }
    layout
}

/// Fast unordered list parser - replaces regex for 5-10x speedup
/// Matches: ^(\s*)([-*+])([ \t]*)(.*)
/// Returns: Some((leading_ws, marker, spacing, content)) or None
#[inline]
pub(super) fn parse_unordered_list(line: &str) -> Option<(&str, char, &str, &str)> {
    let bytes = line.as_bytes();
    let mut i = 0;

    while i < bytes.len() && (bytes[i] == b' ' || bytes[i] == b'\t') {
        i += 1;
    }

    if i >= bytes.len() {
        return None;
    }
    let marker = bytes[i] as char;
    if marker != '-' && marker != '*' && marker != '+' {
        return None;
    }
    let marker_pos = i;
    i += 1;

    let spacing_start = i;
    while i < bytes.len() && (bytes[i] == b' ' || bytes[i] == b'\t') {
        i += 1;
    }

    Some((&line[..marker_pos], marker, &line[spacing_start..i], &line[i..]))
}

/// Fast ordered list parser - replaces regex for 5-10x speedup
/// Matches: ^(\s*)(\d+)([.)])([ \t]*)(.*)
/// Returns: Some((leading_ws, number_str, delimiter, spacing, content)) or None
#[inline]
pub(super) fn parse_ordered_list(line: &str) -> Option<(&str, &str, char, &str, &str)> {
    let bytes = line.as_bytes();
    let mut i = 0;

    while i < bytes.len() && (bytes[i] == b' ' || bytes[i] == b'\t') {
        i += 1;
    }

    let number_start = i;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
    }
    if i == number_start {
        return None;
    }

    if i >= bytes.len() {
        return None;
    }
    let delimiter = bytes[i] as char;
    if delimiter != '.' && delimiter != ')' {
        return None;
    }
    let delimiter_pos = i;
    i += 1;

    let spacing_start = i;
    while i < bytes.len() && (bytes[i] == b' ' || bytes[i] == b'\t') {
        i += 1;
    }

    Some((
        &line[..number_start],
        &line[number_start..delimiter_pos],
        delimiter,
        &line[spacing_start..i],
        &line[i..],
    ))
}

#[cfg(test)]
mod source_layout_tests {
    use super::*;

    #[test]
    fn shared_layout_matches_unicode_lines_and_character_counts() {
        let fragments = ["", "a", "\n", "\r", "\r\n", "é🦀#*_-+>|[`<!", "\u{0085}\u{2028}"];
        for first in fragments {
            for second in fragments {
                for third in fragments {
                    let content = format!("{first}{second}{third}");
                    let layout = source_layout(&content);
                    assert_eq!(layout.lines, content.lines().collect::<Vec<_>>(), "{content:?}");
                    let offsets: Vec<_> = std::iter::once(0)
                        .chain(
                            content
                                .char_indices()
                                .filter_map(|(offset, ch)| (ch == '\n').then_some(offset + 1)),
                        )
                        .collect();
                    assert_eq!(layout.offsets, offsets, "{content:?}");
                    let frequency = layout.frequency;
                    for (marker, count) in [
                        ('#', frequency.hash_count),
                        ('*', frequency.asterisk_count),
                        ('_', frequency.underscore_count),
                        ('-', frequency.hyphen_count),
                        ('+', frequency.plus_count),
                        ('>', frequency.gt_count),
                        ('|', frequency.pipe_count),
                        ('[', frequency.bracket_count),
                        ('`', frequency.backtick_count),
                        ('<', frequency.lt_count),
                        ('!', frequency.exclamation_count),
                        ('\n', frequency.newline_count),
                    ] {
                        assert_eq!(count, content.chars().filter(|&ch| ch == marker).count(), "{content:?}");
                    }
                }
            }
        }
    }
}
