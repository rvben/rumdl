//! The editor treats a lone CR as a line break. Give the lint engine LF
//! lines in that case, and for mixed endings that Fix All would otherwise
//! flatten. Line numbers and UTF-16 columns survive normalization.

use super::position::{lines_inclusive, utf16_len, utf16_to_byte_offset};
use crate::utils::NormalizedLineEndingMap;
use std::borrow::Cow;
use tower_lsp::lsp_types::{CodeAction, Position, TextEdit, Url};

/// Navigation, symbols and completions only need the editor's line layout.
/// The stored buffer keeps its original bytes for formatting and changes.
pub(super) fn analysis_text(source: String) -> String {
    match EditorText::new(&source).text {
        Cow::Borrowed(_) => source,
        Cow::Owned(text) => text,
    }
}

pub(super) struct EditorText<'a> {
    pub(super) text: Cow<'a, str>,
    source: &'a str,
    // Byte offsets of normalized newlines and their original spellings.
    endings: Vec<(usize, &'static str)>,
}

impl<'a> EditorText<'a> {
    pub(super) fn new(source: &'a str) -> Self {
        // Uniform LF and CRLF are already handled by the engine.
        if !source.contains('\r')
            || lines_inclusive(source).all(|line| line.ends_with("\r\n") || !line.ends_with(['\r', '\n']))
        {
            return Self {
                source,
                text: Cow::Borrowed(source),
                endings: Vec::new(),
            };
        }

        let mut text = String::with_capacity(source.len());
        let mut endings = Vec::new();
        for line in lines_inclusive(source) {
            let body = line.trim_end_matches(['\r', '\n']);
            text.push_str(body);
            let ending = match &line[body.len()..] {
                "\r\n" => "\r\n",
                "\r" => "\r",
                "\n" => "\n",
                _ => continue,
            };
            endings.push((text.len(), ending));
            text.push('\n');
        }
        Self {
            source,
            text: Cow::Owned(text),
            endings,
        }
    }

    /// A whole-buffer edit preserves existing endings, even in a mixed file.
    pub(super) fn restore(&self, fixed: String) -> String {
        if self.endings.is_empty() {
            return fixed;
        }
        if fixed == self.text {
            return self.source.to_owned();
        }
        if self.endings.iter().all(|&(_, ending)| ending == "\r") {
            return fixed.replace('\n', "\r");
        }
        NormalizedLineEndingMap::restore_mixed(&self.text, &fixed, false, |offset| self.ending_before(offset))
    }

    fn ending_before(&self, offset: usize) -> &'static str {
        let i = self.endings.partition_point(|&(at, _)| at < offset.saturating_sub(1));
        self.endings[i.min(self.endings.len() - 1)].1
    }

    /// Each recorded break occupies one byte in the normalized buffer.
    fn line_start(&self, line: usize) -> usize {
        if line == 0 { 0 } else { self.endings[line - 1].0 + 1 }
    }

    /// Locate the line by index so only the UTF-16 column needs a scan.
    fn byte_offset(&self, position: Position) -> usize {
        let line = position.line as usize;
        let start = self.line_start(line);
        let end = self.endings.get(line).map_or(self.text.len(), |&(at, _)| at);
        let body = &self.text[start..end];
        start + utf16_to_byte_offset(body, position.character as usize).unwrap_or(body.len())
    }

    pub(super) fn restore_actions(&self, uri: &Url, actions: &mut [CodeAction]) {
        if self.endings.is_empty() {
            return;
        }
        for action in actions {
            if let Some(changes) = action.edit.as_mut().and_then(|edit| edit.changes.as_mut())
                && let Some(edits) = changes.get_mut(uri)
            {
                // Only the outside edges of adjacent edits touch surviving
                // text. A newline between two deletions disappears with them.
                edits.sort_by_key(|edit| (edit.range.start, edit.range.end));
                edits.dedup_by(|next, previous| {
                    if previous.range.end != next.range.start {
                        return false;
                    }
                    previous.range.end = next.range.end;
                    previous.new_text.push_str(&next.new_text);
                    true
                });
                for edit in edits {
                    self.restore_edit(edit);
                }
            }
        }
    }

    /// Match the quick-fix policy of NormalizedLineEndingMap::original_text_at.
    /// An insertion at column zero follows the preceding line's ending.
    fn restore_edit(&self, edit: &mut TextEdit) {
        let start = edit.range.start;
        let line = (start.line as usize).saturating_sub(usize::from(start.character == 0));
        let ending = self.endings[line.min(self.endings.len() - 1)].1;
        let follows_cr = start.character == 0 && start.line > 0 && ending == "\r";
        if edit.new_text.contains('\n') {
            edit.new_text = if start.line == edit.range.end.line {
                edit.new_text.replace('\n', ending)
            } else {
                // A fix can replace the entire document to change just a
                // heading. Align surviving breaks within the replaced span.
                let begin = self.byte_offset(start);
                let end = self.byte_offset(edit.range.end);
                NormalizedLineEndingMap::restore_mixed(&self.text[begin..end], &edit.new_text, follows_cr, |at| {
                    self.ending_before(begin + at)
                })
            };
        }

        // A deletion can bring a CR and LF together across the edit boundary.
        // Spell the following LF as CRLF so both breaks still count.
        if edit.new_text.ends_with('\r') || (edit.new_text.is_empty() && follows_cr) {
            let end = edit.range.end;
            let line = end.line as usize;
            if let Some(&(at, "\n")) = self.endings.get(line)
                && end.character == utf16_len(&self.text[self.line_start(line)..at])
            {
                edit.new_text.push('\r');
            }
        }
    }
}
