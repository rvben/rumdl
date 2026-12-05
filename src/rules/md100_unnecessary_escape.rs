//! Detect a deliberately small set of likely unintended punctuation escapes.
use super::prose_guard;
use crate::config::MarkdownFlavor;
use crate::filtered_lines::FilteredLinesExt;
use crate::lint_context::LintContext;
use crate::rule::{FixCapability, LintError, LintResult, LintWarning, Rule, RuleCategory, Severity};

#[derive(Debug, Clone, Default)]
pub struct MD100UnnecessaryEscape;

/// Recognize punctuation within an ordinary token, and a dot following the
/// drive prefix of a Windows path. Other punctuation has too many syntactic
/// roles to classify from its local spelling.
fn candidate(token: &str, at: usize, punctuation: u8) -> bool {
    if !matches!(punctuation, b'.' | b'/' | b'-') {
        return false;
    }
    let before = token[..at].chars().next_back();
    let after = token[at + 2..].chars().next();
    if before.is_some_and(char::is_alphanumeric) && after.is_some_and(char::is_alphanumeric) {
        // A number followed by dot can be a list marker. Inside a token it
        // still has a non-space continuation, so it cannot open a list.
        return true;
    }
    punctuation == b'.'
        && at == 2
        && token.as_bytes()[0].is_ascii_alphabetic()
        && token.as_bytes()[1] == b':'
        && after.is_some()
}

impl Rule for MD100UnnecessaryEscape {
    fn name(&self) -> &'static str {
        "MD100"
    }

    fn description(&self) -> &'static str {
        "Avoid likely unnecessary punctuation escapes in prose"
    }

    fn category(&self) -> RuleCategory {
        RuleCategory::Other
    }

    fn should_skip(&self, ctx: &LintContext) -> bool {
        ctx.flavor != MarkdownFlavor::Standard || !ctx.content.contains('\\')
    }

    fn check(&self, ctx: &LintContext) -> LintResult {
        if self.should_skip(ctx) {
            return Ok(Vec::new());
        }
        let mut warnings = Vec::new();
        let protected = prose_guard::reference_ranges(ctx);
        for line in ctx
            .filtered_lines()
            .skip_front_matter()
            .skip_code_blocks()
            .skip_html_blocks()
            .skip_math_blocks()
        {
            let text = line.content;
            // Each token is visited once. Paired backslashes are consumed
            // together, so a literal backslash never becomes an escape finding.
            let mut offset = 0;
            for token in text.split_whitespace() {
                let start = offset + text[offset..].find(token).expect("token belongs to the line");
                offset = start + token.len();
                // A token that resembles a URL or email address is not ordinary prose.
                if prose_guard::url_like(token) || token.as_bytes().windows(3).any(|w| w.eq_ignore_ascii_case(b"www")) {
                    continue;
                }
                let bytes = token.as_bytes();
                let mut at = 0;
                while at + 1 < bytes.len() {
                    if bytes[at] != b'\\' {
                        at += 1;
                        continue;
                    }
                    let punctuation = bytes[at + 1];
                    if punctuation.is_ascii_punctuation() {
                        if candidate(token, at, punctuation) {
                            let source = line.line_info.byte_offset + start + at;
                            if !prose_guard::in_ranges(&protected, source)
                                && !ctx.is_in_link(source)
                                && !ctx.is_in_bare_url(source)
                                && !ctx.is_in_html_tag(source)
                                && !ctx.is_in_html_comment(source)
                                && !ctx.is_in_math_span(source)
                                && !ctx.is_byte_offset_in_code_span(source)
                                && !ctx.is_in_code_span_byte_with_or_without_math(source)
                            {
                                let (line_num, column) = ctx.offset_to_line_col(source);
                                warnings.push(LintWarning {
                                    rule_name: Some(self.name().to_owned()),
                                    severity: Severity::Warning,
                                    line: line_num,
                                    column,
                                    end_line: line_num,
                                    end_column: column + 2,
                                    message: format!(
                                        "Backslash before '{}' is consumed by Markdown; remove it if redundant or write literal backslash as code or \\\\",
                                        punctuation as char
                                    ),
                                    fix: None,
                                });
                            }
                        }
                        at += 2;
                    } else {
                        at += 1;
                    }
                }
            }
        }
        Ok(warnings)
    }

    fn fix_capability(&self) -> FixCapability {
        FixCapability::Unfixable
    }

    fn fix(&self, ctx: &LintContext) -> Result<String, LintError> {
        Ok(ctx.content.to_owned())
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn from_config(_config: &crate::config::Config) -> Box<dyn Rule> {
        Box::new(Self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(content: &str) -> Vec<LintWarning> {
        MD100UnnecessaryEscape
            .check(&LintContext::new(content, MarkdownFlavor::Standard, None))
            .unwrap()
    }

    #[test]
    fn detects_only_interior_punctuation_and_drive_paths() {
        let content = r"foo\.bar and a\/b and foo\-bar; C:\.env D:\...";
        let warnings = check(content);
        assert_eq!(warnings.len(), 5, "{warnings:?}");
        assert!(warnings.iter().all(|w| w.fix.is_none()));
    }

    #[test]
    fn leaves_meaningful_escapes_and_literal_backslashes_alone() {
        let input = r"1\. not a list
\*word\*
\[not a link](https://example.com)
foo\\.bar
foo\\-bar
www\.example.com
";
        assert!(check(input).is_empty());
    }

    #[test]
    fn reference_and_footnote_labels_are_not_prose() {
        let source = "See [v1\\.2] and [^note\\.1].\n\n[v1\\.2]: /url\n\n[^note\\.1]: A note.\n\nOutside foo\\.bar.\n";
        let warnings = check(source);
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert_eq!(warnings[0].line, 7);
    }

    #[test]
    fn full_reference_labels_and_multiline_html_are_not_prose() {
        let source =
            "See [x][v1\\.2].\n\n[v1\\.2]: /u\n\nHello <span\ntitle=\"foo\\.bar\"> hi </span>\n\nOutside foo\\.bar.\n";
        let warnings = check(source);
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert_eq!(warnings[0].line, 8);
    }

    #[test]
    fn positions_include_container_prefixes() {
        let warnings = check("> foo\\.bar\n\n  - foo\\.bar\n");
        assert_eq!(
            warnings.iter().map(|w| (w.line, w.column)).collect::<Vec<_>>(),
            [(1, 6), (3, 8)]
        );
    }

    #[test]
    fn ignores_non_prose() {
        let input = r#"`foo\.bar`

```
foo\.bar
```

[foo\.bar](https://example.com)

https://example.com/foo\.bar

<!-- foo\.bar -->

<span title="foo\.bar"></span>

$foo\.bar$
"#;
        assert!(check(input).is_empty(), "{:?}", check(input));
    }
}
