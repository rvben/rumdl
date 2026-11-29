//! Inline Markdown formatting checks shared by heading and table-header rules.

use crate::lint_context::{LintContext, SourcePositions};
use crate::rule::{LintWarning, Severity};
use std::collections::HashSet;

#[derive(Debug, Clone, Copy)]
pub(super) struct InlineFormatting {
    pub(super) code: bool,
    pub(super) strong: bool,
    pub(super) emphasis: bool,
}

/// Longest excerpt of the offending span shown in a message.
const MAX_EXCERPT_CHARS: usize = 40;

/// What was found, for the message.
#[derive(Clone, Copy)]
enum Construct {
    Code,
    Strong,
    Emphasis,
}

impl Construct {
    fn noun(self) -> &'static str {
        match self {
            Construct::Code => "Inline code",
            Construct::Strong => "Strong emphasis",
            Construct::Emphasis => "Emphasis",
        }
    }
}

impl InlineFormatting {
    pub(crate) fn disabled(&self) -> bool {
        !self.code && !self.strong && !self.emphasis
    }

    pub(crate) fn check(
        &self,
        ctx: &LintContext,
        lines: impl Iterator<Item = usize>,
        rule: &str,
        context: &str,
    ) -> Vec<LintWarning> {
        let lines: HashSet<_> = lines.collect();
        if lines.is_empty() {
            return Vec::new();
        }

        let mut warnings = Vec::new();
        let mut positions = SourcePositions::new(ctx.content, &ctx.lines);

        if self.code {
            for span in ctx.source_code_spans() {
                if lines.contains(&span.line) {
                    warnings.push(Self::warning(
                        rule,
                        context,
                        ctx,
                        &mut positions,
                        (span.byte_offset, span.byte_end),
                        Construct::Code,
                    ));
                }
            }
        }

        if self.strong || self.emphasis {
            for span in ctx.source_emphasis_spans() {
                let construct = if span.is_strong {
                    Construct::Strong
                } else {
                    Construct::Emphasis
                };
                let wanted = if span.is_strong { self.strong } else { self.emphasis };
                if wanted && lines.contains(&span.line) {
                    warnings.push(Self::warning(
                        rule,
                        context,
                        ctx,
                        &mut positions,
                        (span.byte_offset, span.byte_end),
                        construct,
                    ));
                }
            }
        }
        warnings.sort_by_key(|warning| (warning.line, warning.column));
        warnings
    }

    fn warning(
        rule: &str,
        context: &str,
        ctx: &LintContext,
        positions: &mut SourcePositions<'_>,
        span: (usize, usize),
        construct: Construct,
    ) -> LintWarning {
        let (line_idx, line, column) = positions.position(span.0);
        let column = column + 1;
        let source = &ctx.content[span.0..span.1];
        // Cache both endpoints so nested spans do not repeatedly count their
        // contents. Preserve the existing single-line range for multiline spans.
        let source_line = &ctx.lines[line_idx];
        let end_column = if span.1 <= source_line.byte_offset + source_line.byte_len {
            positions.column_on_line(line_idx, span.1) + 1
        } else {
            column + source.chars().count()
        };
        LintWarning {
            rule_name: Some(rule.to_string()),
            severity: Severity::Warning,
            line,
            column,
            end_line: line,
            end_column,
            message: format!("{} in {context}: {}", construct.noun(), excerpt(source)),
            fix: None,
        }
    }
}

/// One line of source, shortened for a message.
fn excerpt(source: &str) -> String {
    match source.char_indices().nth(MAX_EXCERPT_CHARS) {
        Some((cut, _)) => format!("{}...", &source[..cut]),
        None => source.to_string(),
    }
}

#[cfg(test)]
mod tests {
    /// Code spans are visited before emphasis, so cached queries must support going
    /// backwards across checkpoints and preserve Unicode and line-ending columns.
    #[test]
    fn cached_warning_ranges_match_scalar_positions() {
        use super::*;
        use crate::config::MarkdownFlavor;
        use crate::lint_context::SourcePositions;
        use crate::rule::Rule;
        use crate::rules::md093_no_formatting_in_headings::MD093NoFormattingInHeadings;

        for newline in ["\n", "\r\n"] {
            let text = format!("{}**日本🙂** `écode`", "é日本🙂 ".repeat(150));
            for content in [format!("# {text}{newline}"), format!("{text}{newline}===")] {
                let ctx = LintContext::new(&content, MarkdownFlavor::Standard, None);
                let warnings = MD093NoFormattingInHeadings::default().check(&ctx).unwrap();
                assert_eq!(warnings.len(), 2);
                let mut positions = SourcePositions::new(&content, &ctx.lines);
                let spans = ctx
                    .source_code_spans()
                    .iter()
                    .map(|s| (s.byte_offset, s.byte_end, Construct::Code))
                    .chain(
                        ctx.source_emphasis_spans()
                            .iter()
                            .map(|s| (s.byte_offset, s.byte_end, Construct::Strong)),
                    );
                for (start, end, construct) in spans {
                    let warning =
                        InlineFormatting::warning("MD093", "heading", &ctx, &mut positions, (start, end), construct);
                    let (line, column) = ctx.offset_to_line_col(start);
                    assert_eq!(
                        (warning.line, warning.column, warning.end_line, warning.end_column),
                        (line, column, line, column + content[start..end].chars().count())
                    );
                }
                // Pin the helper's existing multiline end-column convention too.
                let start = content.find("**").unwrap();
                let warning = InlineFormatting::warning(
                    "MD093",
                    "heading",
                    &ctx,
                    &mut positions,
                    (start, content.len()),
                    Construct::Strong,
                );
                let (line, column) = ctx.offset_to_line_col(start);
                assert_eq!(
                    (warning.end_line, warning.end_column),
                    (line, column + content[start..].chars().count())
                );
            }
        }
    }
}
