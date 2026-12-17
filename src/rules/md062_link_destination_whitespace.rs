use crate::lint_context::LintContext;
use crate::rule::{Fix, LintError, LintResult, LintWarning, Rule, RuleCategory, Severity};
use crate::utils::header_id_utils::is_backslash_escaped;
use pulldown_cmark::{CowStr, Event, LinkType, Parser, Tag};
use std::ops::Range;

/// Whether `c` is whitespace between a link's parentheses and its destination.
///
/// CommonMark allows spaces, tabs and line endings there. Every other Unicode
/// space (U+00A0, U+2003, ...) is part of the destination, so it is neither
/// reported nor stripped.
fn is_destination_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r')
}

/// Describes what type of whitespace issue was found
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WhitespaceIssue {
    Leading,
    Trailing,
    Both,
}

impl WhitespaceIssue {
    fn message(self, is_image: bool) -> String {
        let element = if is_image { "Image" } else { "Link" };
        match self {
            WhitespaceIssue::Leading => {
                format!("{element} destination has leading whitespace")
            }
            WhitespaceIssue::Trailing => {
                format!("{element} destination has trailing whitespace")
            }
            WhitespaceIssue::Both => {
                format!("{element} destination has leading and trailing whitespace")
            }
        }
    }
}

/// Rule MD062: No whitespace in link destinations
///
/// See [docs/md062.md](../../docs/md062.md) for full documentation, configuration, and examples.
///
/// This rule is triggered when link destinations have leading or trailing whitespace
/// inside the parentheses, which is a common copy-paste error.
///
/// Examples that trigger this rule:
/// - `[text]( url)` - leading space
/// - `[text](url )` - trailing space
/// - `[text]( url )` - both
///
/// The fix trims the whitespace: `[text](url)`
#[derive(Debug, Default, Clone)]
pub struct MD062LinkDestinationWhitespace;

impl MD062LinkDestinationWhitespace {
    pub fn new() -> Self {
        Self
    }

    /// The link source with the blockquote markers of its continuation lines removed.
    ///
    /// The raw text of a link spanning lines carries the `>` markers of the lines
    /// after the first. They belong to the container, not to the destination, so
    /// they are dropped before the destination is read. Lines outside a blockquote
    /// (list item indentation, lazy continuation) are kept as they are; that
    /// indentation is whitespace and is trimmed with the rest.
    fn without_quote_markers<'a>(ctx: &LintContext, line: usize, raw: &'a str) -> std::borrow::Cow<'a, str> {
        use crate::utils::blockquote::parse_blockquote_prefix;
        use std::borrow::Cow;

        if !raw.contains('\n') {
            return Cow::Borrowed(raw);
        }
        let mut stripped = String::with_capacity(raw.len());
        let mut changed = false;
        for (index, segment) in raw.split_inclusive('\n').enumerate() {
            let in_quote = index > 0
                && ctx
                    .lines
                    .get(line - 1 + index)
                    .is_some_and(|info| info.blockquote.is_some());
            match parse_blockquote_prefix(segment).filter(|_| in_quote) {
                Some(parsed) => {
                    stripped.push_str(parsed.content);
                    changed = true;
                }
                None => stripped.push_str(segment),
            }
        }
        if changed {
            Cow::Owned(stripped)
        } else {
            Cow::Borrowed(raw)
        }
    }

    /// Edit only the destination interior. An image in a link label (or a link
    /// in an image description) can have its own, independent destination edit.
    fn fix_for(
        &self,
        ctx: &LintContext,
        span: Range<usize>,
        close: usize,
        target: (&str, Option<&str>),
    ) -> Option<(WhitespaceIssue, Fix)> {
        if ctx.is_in_obsidian_comment(span.start) {
            return None;
        }
        // MDX records the last label child's end. A continuation prefix
        // can precede the closing bracket on an otherwise empty line.
        let suffix = ctx.content.get(close..span.end)?;
        let suffix = if ctx.flavor == crate::config::MarkdownFlavor::MDX {
            suffix.trim_start_matches([' ', '\t', '\n', '\r', '>'])
        } else {
            suffix
        };
        let raw = suffix.strip_prefix("](")?.strip_suffix(')')?;
        let end = span.end - 1;
        let range = end - raw.len()..end;
        if raw.is_empty() || is_backslash_escaped(raw, raw.len()) {
            return None;
        }

        let dest = Self::without_quote_markers(ctx, ctx.line_number_at_offset(range.start), raw);
        let issue = self.check_destination_whitespace(&dest)?;
        let fixed = Self::create_fix(&dest)?;
        // Trimming after an odd backslash would escape the closing parenthesis.
        if fixed == dest
            || is_backslash_escaped(&fixed, fixed.len())
            || ctx.overlaps_obsidian_comment(range.start, range.end)
            || ctx.native_list_source().overlaps_code_span(&range)
        {
            return None;
        }

        let markers_dropped = matches!(dest, std::borrow::Cow::Owned(_));
        if markers_dropped && fixed.contains(['\n', '\r']) {
            return None;
        }
        // Fallback images can lack parser events. Check competing ]( boundaries
        // against the destination and title before editing.
        // A lone CR can also hide a blockquote marker from the line index.
        let original = &ctx.content[span.clone()];
        let ambiguous_image =
            !ctx.has_mdx_parse() && original.starts_with("![") && original.matches("](").nth(1).is_some();
        let lone_cr = raw.contains('\r') && raw.lines().any(|line| line.contains('\r'));
        if markers_dropped || lone_cr || ambiguous_image {
            let candidate = format!("[x]({fixed})");
            let (url, title) = Self::inline_target(&candidate)?;
            // A multiline label can depend on its surrounding blockquote.
            // Tables, MDX and fallback links can decode escapes and entities
            // differently. Compare both spellings under the same parser if
            // the document target differs, unless a quote prefix could be lost.
            let same_target = url.as_ref() == target.0 && title.as_ref() == target.1.unwrap_or("");
            if !same_target {
                if markers_dropped || lone_cr {
                    return None;
                }
                let source = Self::without_quote_markers(ctx, ctx.line_number_at_offset(span.start), original);
                if Self::inline_target(&source)? != (url, title) {
                    return None;
                }
            }
        }
        Some((issue, Fix::new(range, fixed)))
    }

    fn inline_target(source: &str) -> Option<(CowStr<'_>, CowStr<'_>)> {
        Parser::new(source)
            .into_offset_iter()
            .find_map(|(event, range)| match event {
                Event::Start(
                    Tag::Link {
                        link_type: LinkType::Inline,
                        dest_url,
                        title,
                        ..
                    }
                    | Tag::Image {
                        link_type: LinkType::Inline,
                        dest_url,
                        title,
                        ..
                    },
                ) if range == (0..source.len()) => Some((dest_url, title)),
                _ => None,
            })
    }

    fn create_fix(dest: &str) -> Option<String> {
        let (url, title) = Self::split_url_and_title(dest);
        // Keep an unmatched angle bracket untouched.
        let mut in_angle_brackets = false;
        let mut escaped = false;
        for c in url.chars() {
            if escaped {
                escaped = false;
                continue;
            }
            match c {
                '\\' => escaped = true,
                '<' if !in_angle_brackets => in_angle_brackets = true,
                '>' if in_angle_brackets => in_angle_brackets = false,
                _ => {}
            }
        }
        if in_angle_brackets {
            return None;
        }

        let url = url.trim_matches(is_destination_space);
        Some(match title {
            Some(title) => format!("{url} {title}"),
            None => url.to_owned(),
        })
    }

    /// Split destination content into (url, optional title).
    ///
    /// A title is recognized only when it is a *balanced* quoted string
    /// (`"..."` or `'...'`) that forms the trailing token of the destination
    /// (only whitespace may follow the closing quote). A lone or unbalanced quote
    /// is treated as part of the URL. This prevents the fix from turning a stray
    /// quote into an unterminated title that, when the document is re-parsed,
    /// swallows the following line - which would make the fix non-idempotent and
    /// drop content.
    fn split_url_and_title(dest: &str) -> (&str, Option<&str>) {
        // Quote characters are ASCII, so byte and char indices coincide here.
        if let Some(q_start) = dest.find(['"', '\'']) {
            // A title is separated from the destination by whitespace, and a destination
            // has to come first. A quote glued to the URL (`x"t"`, or after a U+00A0 that
            // is not whitespace to CommonMark) is part of the URL.
            let before = &dest[..q_start];
            if !before.ends_with(is_destination_space) || before.trim_matches(is_destination_space).is_empty() {
                return (dest, None);
            }
            let quote = dest.as_bytes()[q_start] as char;
            if let Some(rel_close) = dest[q_start + 1..].find(quote) {
                let close = q_start + 1 + rel_close;
                if dest[close + 1..].trim_matches(is_destination_space).is_empty() {
                    return (&dest[..q_start], Some(&dest[q_start..=close]));
                }
            }
        }
        (dest, None)
    }

    /// Check if destination has leading/trailing whitespace
    /// Returns the type of whitespace issue found, if any
    fn check_destination_whitespace(&self, full_dest: &str) -> Option<WhitespaceIssue> {
        if full_dest.is_empty() {
            return None;
        }

        let first_char = full_dest.chars().next();
        let last_char = full_dest.chars().last();

        let has_leading = first_char.is_some_and(is_destination_space);

        // Check for trailing whitespace - either at the end or before a title
        let has_trailing = if last_char.is_some_and(is_destination_space) {
            true
        } else {
            let (url_portion, title) = Self::split_url_and_title(full_dest);
            title.is_some() && url_portion.ends_with(is_destination_space)
        };

        match (has_leading, has_trailing) {
            (true, true) => Some(WhitespaceIssue::Both),
            (true, false) => Some(WhitespaceIssue::Leading),
            (false, true) => Some(WhitespaceIssue::Trailing),
            (false, false) => None,
        }
    }
}

impl Rule for MD062LinkDestinationWhitespace {
    fn native_format_policy(&self) -> Option<crate::format_proof::NativeFormatPolicy> {
        Some(crate::format_proof::NativeFormatPolicy::for_rule::<Self>(62))
    }

    fn name(&self) -> &'static str {
        "MD062"
    }

    fn description(&self) -> &'static str {
        "Link destination should not have leading or trailing whitespace"
    }

    fn category(&self) -> RuleCategory {
        RuleCategory::Link
    }

    fn should_skip(&self, ctx: &LintContext) -> bool {
        ctx.content.is_empty() || !ctx.likely_has_links_or_images()
    }

    fn check(&self, ctx: &LintContext) -> LintResult {
        let mut warnings = Vec::new();

        for link in ctx.links() {
            // Only check inline links, not reference links
            if link.is_reference || !matches!(link.link_type, LinkType::Inline) {
                continue;
            }

            // Skip links inside Jinja templates
            if ctx.is_in_jinja_range(link.byte_offset) {
                continue;
            }

            let close = link.byte_offset + 1 + link.text.len();
            let span = link.byte_offset..link.byte_end;
            if let Some((issue, fix)) = self.fix_for(ctx, span, close, (&link.url, link.title.as_deref())) {
                warnings.push(LintWarning {
                    rule_name: Some(self.name().to_string()),
                    line: link.line,
                    column: link.start_col + 1,
                    end_line: link.end_line,
                    end_column: link.end_col + 1,
                    message: issue.message(false),
                    severity: Severity::Warning,
                    fix: Some(fix),
                });
            }
        }

        // Process images
        for image in ctx.images() {
            // Only check inline images, not reference images
            if image.is_reference || !matches!(image.link_type, LinkType::Inline) {
                continue;
            }

            // Skip images inside Jinja templates
            if ctx.is_in_jinja_range(image.byte_offset) {
                continue;
            }

            let close = image.byte_offset + 2 + image.alt_text.len();
            let span = image.byte_offset..image.byte_end;
            if let Some((issue, fix)) = self.fix_for(ctx, span, close, (&image.url, image.title.as_deref())) {
                warnings.push(LintWarning {
                    rule_name: Some(self.name().to_string()),
                    line: image.line,
                    column: image.start_col + 1,
                    end_line: image.end_line,
                    end_column: image.end_col + 1,
                    message: issue.message(true),
                    severity: Severity::Warning,
                    fix: Some(fix),
                });
            }
        }

        Ok(warnings)
    }

    fn fix(&self, ctx: &LintContext) -> Result<String, LintError> {
        let warnings = self.check(ctx)?;
        let warnings =
            crate::utils::fix_utils::filter_warnings_by_inline_config(warnings, ctx.inline_config(), self.name());

        let mut fixes: Vec<_> = warnings.into_iter().filter_map(|warning| warning.fix).collect();
        fixes.sort_unstable_by_key(|fix| fix.range.start);

        // Copy untouched bytes verbatim, including mixed line endings. All
        // offsets refer to the original source, even when earlier edits shrink it.
        let mut content = String::with_capacity(ctx.content.len());
        let mut copied = 0;
        for fix in fixes {
            if fix.range.start < copied {
                continue;
            }
            content.push_str(&ctx.content[copied..fix.range.start]);
            content.push_str(&fix.replacement);
            copied = fix.range.end;
        }
        content.push_str(&ctx.content[copied..]);
        Ok(content)
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn from_config(_config: &crate::config::Config) -> Box<dyn Rule>
    where
        Self: Sized,
    {
        Box::new(Self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::MarkdownFlavor;

    #[test]
    fn test_no_whitespace() {
        let rule = MD062LinkDestinationWhitespace::new();
        let content = "[link](https://example.com)";
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let warnings = rule.check(&ctx).unwrap();
        assert!(warnings.is_empty());
    }

    #[test]
    fn test_leading_whitespace() {
        let rule = MD062LinkDestinationWhitespace::new();
        let content = "[link]( https://example.com)";
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let warnings = rule.check(&ctx).unwrap();
        assert_eq!(warnings.len(), 1);
        assert_eq!(rule.fix(&ctx).unwrap(), "[link](https://example.com)");
    }

    #[test]
    fn test_trailing_whitespace() {
        let rule = MD062LinkDestinationWhitespace::new();
        let content = "[link](https://example.com )";
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let warnings = rule.check(&ctx).unwrap();
        assert_eq!(warnings.len(), 1);
        assert_eq!(rule.fix(&ctx).unwrap(), "[link](https://example.com)");
    }

    #[test]
    fn test_both_whitespace() {
        let rule = MD062LinkDestinationWhitespace::new();
        let content = "[link]( https://example.com )";
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let warnings = rule.check(&ctx).unwrap();
        assert_eq!(warnings.len(), 1);
        assert_eq!(rule.fix(&ctx).unwrap(), "[link](https://example.com)");
    }

    #[test]
    fn test_multiple_spaces() {
        let rule = MD062LinkDestinationWhitespace::new();
        let content = "[link](   https://example.com   )";
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let warnings = rule.check(&ctx).unwrap();
        assert_eq!(warnings.len(), 1);
        assert_eq!(rule.fix(&ctx).unwrap(), "[link](https://example.com)");
    }

    #[test]
    fn test_with_title() {
        let rule = MD062LinkDestinationWhitespace::new();
        let content = "[link]( https://example.com \"title\")";
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let warnings = rule.check(&ctx).unwrap();
        assert_eq!(warnings.len(), 1);
        assert_eq!(rule.fix(&ctx).unwrap(), "[link](https://example.com \"title\")");
    }

    #[test]
    fn test_image_leading_whitespace() {
        let rule = MD062LinkDestinationWhitespace::new();
        let content = "![alt]( https://example.com/image.png)";
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let warnings = rule.check(&ctx).unwrap();
        assert_eq!(warnings.len(), 1);
        assert_eq!(rule.fix(&ctx).unwrap(), "![alt](https://example.com/image.png)");
    }

    #[test]
    fn test_multiple_links() {
        let rule = MD062LinkDestinationWhitespace::new();
        let content = "[a]( url1) and [b](url2 ) here";
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let warnings = rule.check(&ctx).unwrap();
        assert_eq!(warnings.len(), 2);
    }

    #[test]
    fn test_fix() {
        let rule = MD062LinkDestinationWhitespace::new();
        let content = "[link]( https://example.com ) and ![img]( /path/to/img.png )";
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let fixed = rule.fix(&ctx).unwrap();
        assert_eq!(fixed, "[link](https://example.com) and ![img](/path/to/img.png)");
    }

    #[test]
    fn test_fix_preserves_parentheses_inside_destination_and_title() {
        let rule = MD062LinkDestinationWhitespace::new();
        let cases = [
            (r"[link]( path\)suffix )", r"[link](path\)suffix)"),
            (r"[link]( path\(suffix )", r"[link](path\(suffix)"),
            (r#"[link]( path "title) rest" )"#, r#"[link](path "title) rest")"#),
            (r"[link]( path 'title) rest' )", r"[link](path 'title) rest')"),
            (r"![alt]( path\)suffix )", r"![alt](path\)suffix)"),
            (r"[a \] b]( path )", r"[a \] b](path)"),
        ];

        for (content, expected) in cases {
            let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
            let fixed = rule.fix(&ctx).unwrap();
            assert_eq!(fixed, expected, "unexpected fix for {content:?}");

            let fixed_ctx = LintContext::new(&fixed, MarkdownFlavor::Standard, None);
            assert_eq!(rule.fix(&fixed_ctx).unwrap(), fixed, "second fix changed {content:?}");
        }
    }

    #[test]
    fn test_fix_idempotent_with_unbalanced_quote() {
        // Regression: a lone quote inside a destination must not be treated as a
        // title. Previously the fix inserted a space before the stray quote
        // (`![](X" )` -> `![](X ")`), which re-parsed as an unterminated title
        // that swallowed the following line, making the fix non-idempotent and
        // dropping content. The character is U+2A700 (4 bytes in UTF-8) to also
        // guard the byte/char offset handling.
        let rule = MD062LinkDestinationWhitespace::new();
        let content = "![](\u{2a700}\" )\n![](\")";

        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let once = rule.fix(&ctx).unwrap();

        let ctx2 = LintContext::new(&once, MarkdownFlavor::Standard, None);
        let twice = rule.fix(&ctx2).unwrap();

        assert_eq!(once, twice, "MD062 fix must be idempotent for unbalanced quotes");
        assert_eq!(
            once.lines().count(),
            2,
            "fix must not drop the second image line, got: {once:?}"
        );
    }

    #[test]
    fn test_reference_links_skipped() {
        let rule = MD062LinkDestinationWhitespace::new();
        let content = "[link][ref]\n\n[ref]: https://example.com";
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let warnings = rule.check(&ctx).unwrap();
        assert!(warnings.is_empty());
    }

    #[test]
    fn test_nested_brackets() {
        let rule = MD062LinkDestinationWhitespace::new();
        let content = "[text [nested]]( https://example.com)";
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let warnings = rule.check(&ctx).unwrap();
        assert_eq!(warnings.len(), 1);
    }

    #[test]
    fn test_empty_destination() {
        let rule = MD062LinkDestinationWhitespace::new();
        let content = "[link]()";
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let warnings = rule.check(&ctx).unwrap();
        assert!(warnings.is_empty());
    }

    #[test]
    fn test_tabs_and_newlines() {
        let rule = MD062LinkDestinationWhitespace::new();
        let content = "[link](\thttps://example.com\t)";
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let warnings = rule.check(&ctx).unwrap();
        assert_eq!(warnings.len(), 1);
        assert_eq!(rule.fix(&ctx).unwrap(), "[link](https://example.com)");
    }

    // Edge case tests for comprehensive coverage

    #[test]
    fn test_trailing_whitespace_after_title() {
        let rule = MD062LinkDestinationWhitespace::new();
        let content = "[link](https://example.com \"title\" )";
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let warnings = rule.check(&ctx).unwrap();
        assert_eq!(warnings.len(), 1);
        assert_eq!(rule.fix(&ctx).unwrap(), "[link](https://example.com \"title\")");
    }

    #[test]
    fn test_leading_and_trailing_with_title() {
        let rule = MD062LinkDestinationWhitespace::new();
        let content = "[link]( https://example.com \"title\" )";
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let warnings = rule.check(&ctx).unwrap();
        assert_eq!(warnings.len(), 1);
        assert_eq!(rule.fix(&ctx).unwrap(), "[link](https://example.com \"title\")");
    }

    #[test]
    fn test_multiple_spaces_before_title() {
        let rule = MD062LinkDestinationWhitespace::new();
        let content = "[link](https://example.com  \"title\")";
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let warnings = rule.check(&ctx).unwrap();
        assert_eq!(warnings.len(), 1);
        assert_eq!(rule.fix(&ctx).unwrap(), "[link](https://example.com \"title\")");
    }

    #[test]
    fn test_single_quote_title() {
        let rule = MD062LinkDestinationWhitespace::new();
        let content = "[link]( https://example.com 'title')";
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let warnings = rule.check(&ctx).unwrap();
        assert_eq!(warnings.len(), 1);
        assert_eq!(rule.fix(&ctx).unwrap(), "[link](https://example.com 'title')");
    }

    #[test]
    fn test_single_quote_title_trailing_space() {
        let rule = MD062LinkDestinationWhitespace::new();
        let content = "[link](https://example.com 'title' )";
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let warnings = rule.check(&ctx).unwrap();
        assert_eq!(warnings.len(), 1);
        assert_eq!(rule.fix(&ctx).unwrap(), "[link](https://example.com 'title')");
    }

    #[test]
    fn test_wikipedia_style_url() {
        // Wikipedia URLs with parentheses should work correctly
        let rule = MD062LinkDestinationWhitespace::new();
        let content = "[wiki]( https://en.wikipedia.org/wiki/Rust_(programming_language) )";
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let warnings = rule.check(&ctx).unwrap();
        assert_eq!(warnings.len(), 1);
        assert_eq!(
            rule.fix(&ctx).unwrap(),
            "[wiki](https://en.wikipedia.org/wiki/Rust_(programming_language))"
        );
    }

    #[test]
    fn test_angle_bracket_url_no_warning() {
        // Angle bracket URLs can contain spaces per CommonMark, so we should skip them
        let rule = MD062LinkDestinationWhitespace::new();
        let content = "[link](<https://example.com/path with spaces>)";
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let warnings = rule.check(&ctx).unwrap();
        // Angle bracket URLs are allowed to have spaces, no warning expected
        assert!(warnings.is_empty());
    }

    #[test]
    fn test_image_with_title() {
        let rule = MD062LinkDestinationWhitespace::new();
        let content = "![alt]( https://example.com/img.png \"Image title\" )";
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let warnings = rule.check(&ctx).unwrap();
        assert_eq!(warnings.len(), 1);
        assert_eq!(
            rule.fix(&ctx).unwrap(),
            "![alt](https://example.com/img.png \"Image title\")"
        );
    }

    #[test]
    fn test_only_whitespace_in_destination() {
        let rule = MD062LinkDestinationWhitespace::new();
        let content = "[link](   )";
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let warnings = rule.check(&ctx).unwrap();
        assert_eq!(warnings.len(), 1);
        assert_eq!(rule.fix(&ctx).unwrap(), "[link]()");
    }

    #[test]
    fn test_code_block_skipped() {
        let rule = MD062LinkDestinationWhitespace::new();
        let content = "```\n[link]( https://example.com )\n```";
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let warnings = rule.check(&ctx).unwrap();
        assert!(warnings.is_empty());
    }

    #[test]
    fn destinations_in_literal_code_are_left_alone() {
        for prefix in ["", "!"] {
            for example in [
                format!("$x`a$ {prefix}[a]( u )`"),
                format!("text `{prefix}[a]( u )` more text"),
                format!("$x`a$ {prefix}[a]( u` )"),
                format!("> $x`a$ {prefix}[a](\r\n> u )`"),
            ] {
                let input = format!("{example}\r\n\r\né {prefix}[`ok`]( v )\r\n");
                let ctx = LintContext::new(&input, MarkdownFlavor::Standard, None);
                let warnings = MD062LinkDestinationWhitespace.check(&ctx).unwrap();
                assert_eq!(warnings.len(), 1, "{input:?}");
                let fix = warnings[0].fix.as_ref().unwrap();
                assert_eq!(&input[fix.range.clone()], " v ");
                assert_eq!(fix.replacement, "v");
                assert_eq!(
                    MD062LinkDestinationWhitespace.fix(&ctx).unwrap(),
                    input.replace("( v )", "(v)")
                );
            }
        }
    }

    #[test]
    fn nested_destinations_preserve_the_suffix_and_fix_in_one_pass() {
        for suffix in ["Tail", "", "中文"] {
            for (input, expected) in [
                ("[outer ![img]( i )]( u )", "[outer ![img](i)](u)"),
                ("![o [a]( i )]( u )", "![o [a](i)](u)"),
                ("> [o ![i](\n> i )](\n> u )", "> [o ![i](i)](u)"),
            ] {
                let input = format!("{input}{suffix}");
                let expected = format!("{expected}{suffix}");
                assert_eq!(md062_fix(&input), (2, expected.clone()));
                assert_eq!(md062_fix(&expected), (0, expected.clone()));
            }
        }
    }

    #[test]
    fn keep_whitespace_that_prevents_escaping_the_closing_parenthesis() {
        for prefix in ["", "!"] {
            let input = format!(r"{prefix}[a]( url\ )Tail");
            assert_eq!(md062_fix(&input), (0, input.clone()));
            let even = format!(r"{prefix}[a]( url\\ )Tail");
            assert_eq!(md062_fix(&even), (1, format!(r"{prefix}[a](url\\)Tail")));
        }
    }

    #[test]
    fn ambiguous_image_destination_preserves_nested_title() {
        let input = r#"![a [b](i "]( <x") c](u>)"#;
        assert_eq!(md062_fix(input), (0, input.to_owned()));
    }

    #[test]
    fn image_destination_can_contain_an_apparent_label_boundary() {
        let input = "![a `[` b](<keep ]( this>)";
        assert_eq!(md062_fix(input), (0, input.to_owned()));
        assert_eq!(
            md062_fix("![a]( <keep ]( this> )"),
            (1, "![a](<keep ]( this>)".to_owned())
        );
    }

    #[test]
    fn a_code_span_in_image_alt_text_does_not_hide_a_nested_link() {
        let input = "!!! note\n    ![a `](` [real]( i )](u)\n";
        let ctx = LintContext::new(input, MarkdownFlavor::MkDocs, None);
        assert_eq!(
            MD062LinkDestinationWhitespace.fix(&ctx).unwrap(),
            input.replace("( i )", "(i)")
        );
    }

    #[test]
    fn mdx_image_title_after_quote_marker_stays_literal() {
        let lone_cr = "> ![a](u\r>\"see ]( text\")";
        let ctx = LintContext::new(lone_cr, MarkdownFlavor::MDX, None);
        assert_eq!(MD062LinkDestinationWhitespace.fix(&ctx).unwrap(), lone_cr);
        for newline in ["\n", "\r\n"] {
            for gap in ["", " "] {
                let input = format!("> ![a](u{newline}>{gap}\"see ]( text\")");
                let ctx = LintContext::new(&input, MarkdownFlavor::MDX, None);
                let expected = "> ![a](u \"see ]( text\")";
                assert_eq!(MD062LinkDestinationWhitespace.fix(&ctx).unwrap(), expected);
                let fixed = LintContext::new(expected, MarkdownFlavor::MDX, None);
                assert!(MD062LinkDestinationWhitespace.check(&fixed).unwrap().is_empty());
            }
        }
    }

    #[test]
    fn mdx_image_expression_is_never_part_of_the_destination() {
        let expected = r#"![{"[x]( <foo)"}](url>)"#;
        for input in [expected, r#"![{"[x]( <foo)"}]( url> )"#] {
            let ctx = LintContext::new(input, MarkdownFlavor::MDX, None);
            assert_eq!(MD062LinkDestinationWhitespace.fix(&ctx).unwrap(), expected);
        }
    }

    #[test]
    fn mdx_links_keep_quote_prefixes_and_entity_spelling() {
        for sample in [
            "> [a\n> ]( u )",
            "> [a ![i](i)\n>    ]( u )",
            "> [a ![i](i)\n> b]( x&#128;y )",
            "> [a ![i](i)\n> ]( a&#128;b )",
            "[![i](i)]( a&#128;b )",
            r#"[{"[foo](bar)"}]( a&#128;b )"#,
            r#"![{"`[`](x)"}]( a&#128;b )"#,
            "![a [i](i)]( a&#128;b )",
        ] {
            for input in [sample.to_owned(), sample.replace('\n', "\r\n")] {
                let expected = input.replace("( ", "(").replace(" )", ")");
                let ctx = LintContext::new(&input, MarkdownFlavor::MDX, None);
                assert_eq!(MD062LinkDestinationWhitespace.fix(&ctx).unwrap(), expected, "{input:?}");
            }
        }
    }

    #[test]
    fn a_linked_image_in_a_table_preserves_escaped_pipes() {
        for count in 1..=4 {
            let url = format!("a{}|b", "\\".repeat(count));
            let input = format!("| A | B |\n|---|---|\n| [![i](i)]( {url} ) | z |\n");
            let expected = input.replace(&format!("( {url} )"), &format!("({url})"));
            assert_eq!(md062_fix(&input), (1, expected));
        }
    }

    #[test]
    fn a_quoted_multiline_label_keeps_its_container_and_nested_image() {
        let sample = "<div markdown=\"1\">\n\n> [a ![i](i)\n> b]( u )\n\n</div>\n";
        for input in [sample.to_owned(), sample.replace('\n', "\r\n")] {
            let ctx = LintContext::new(&input, MarkdownFlavor::MkDocs, None);
            assert_eq!(
                MD062LinkDestinationWhitespace.fix(&ctx).unwrap(),
                input.replace("( u )", "(u)")
            );
        }
    }

    #[test]
    fn container_target_verification_keeps_multiline_titles() {
        for input in [
            "<div markdown=\"span\">\n[x](a  \"see ![y](v)\nmore\")\n</div>\n",
            "!!! note\n\n    [x](a  \"see ![y](v)\n    more\")\n",
        ] {
            let ctx = LintContext::new(input, MarkdownFlavor::MkDocs, None);
            assert_eq!(
                MD062LinkDestinationWhitespace.fix(&ctx).unwrap(),
                input.replace("(a  ", "(a ")
            );
        }
    }

    #[test]
    fn container_markup_does_not_hide_adjacent_links() {
        for sample in [
            "!!! note\n\n    [a](u 'see\n\n    ![x](v  \"t\")')",
            "!!! note\n\n    # [a](u 'see\n    ![x](v  \"t\")')",
            "!!! note\n\n    | A | B |\n    |---|---|\n    | [a](u 'see | ![x](v  \"t\")') |",
            "!!! note\n\n    | `a|b` | B |\n    |---|---|\n    | [a](u 'see | ![x](v  \"t\")') |",
            "<div markdown=\"1\">\n<!-- note --> [x](v  \"t\")\n</div>",
            "!!! note\n\n    <br>\n    [x](v  \"t\")",
            "!!! note\n\n    [^n]: First paragraph.\n\n        [x](v  \"t\")",
            "<p markdown=\"span\">    [x](v  \"t\")</p>",
            "!!! note\n\n    [a](u '![y](<') [x](v  \"t\") >)",
        ] {
            for input in [sample.to_owned(), sample.replace('\n', "\r\n")] {
                let expected = input.replace("[x](v  ", "[x](v ");
                let ctx = LintContext::new(&input, MarkdownFlavor::MkDocs, None);
                assert_eq!(
                    MD062LinkDestinationWhitespace.check(&ctx).unwrap().len(),
                    1,
                    "{input:?}"
                );
                assert_eq!(MD062LinkDestinationWhitespace.fix(&ctx).unwrap(), expected, "{input:?}");
                let fixed = LintContext::new(&expected, MarkdownFlavor::MkDocs, None);
                assert!(
                    MD062LinkDestinationWhitespace.check(&fixed).unwrap().is_empty(),
                    "{input:?}"
                );
            }
        }
    }

    #[test]
    fn container_checks_preserve_multiline_labels_and_encoded_targets() {
        for (input, url) in [
            ("<div markdown=\"span\">![a\nb](v  \"t\")</div>", "v"),
            ("<p markdown=\"1\">[x](v  \"t\")</p>", "v"),
            ("<div markdown=\"span\">\n<!-- note --> [x](v  \"t\")\n</div>", "v"),
            ("<div markdown=\"span\">\n<p>raw</p> [x](v  \"t\")\n</div>", "v"),
            ("<div markdown=\"span\">![a\n<!-- note -->\nb](v  \"t\")</div>", "v"),
            (
                "<details markdown=\"1\">\n<summary>More</summary>\n![ok](v  \"t\")\n</details>",
                "v",
            ),
            (
                "<div markdown=\"1\">\n\n!!! note\n\n    Text\n\n    !!! tip\n\n        [x](a  \"t\")\n\n</div>",
                "a",
            ),
            ("!!! note\n\n    [x](a&amp;b  'see ![y](v)')", "a&amp;b"),
        ] {
            let ctx = LintContext::new(input, MarkdownFlavor::MkDocs, None);
            assert_eq!(
                MD062LinkDestinationWhitespace.check(&ctx).unwrap().len(),
                1,
                "{input:?}"
            );
            let expected = input.replace(&format!("({url}  "), &format!("({url} "));
            assert_eq!(MD062LinkDestinationWhitespace.fix(&ctx).unwrap(), expected);
        }
    }

    #[test]
    fn genuine_images_in_nested_and_adjacent_containers_are_fixed() {
        for input in [
            "!!! note\n\n    Outer text\n\n    !!! warning\n\n        ![ok](v  \"t\")\n",
            "<div markdown=\"1\">\nText\n</div>\n<div markdown=\"span\">\n![ok](v  \"t\")\n</div>\n",
            "<section markdown=\"1\">\n<div markdown=\"1\">\nText\n</div>\n![ok](v  \"t\")\n</section>\n",
            "<section markdown=\"1\"><div markdown=\"1\">\n![ok](v  \"t\")\n</div></section>\n",
            "<section markdown=\"1\">\n<div markdown=\"1\"></div>\n![ok](v  \"t\")\n</section>\n",
            "<section markdown=\"1\">\n<div markdown=\"1\">\nText\n</div><div markdown=\"1\">\n![ok](v  \"t\")\n</div>\n</section>\n",
        ] {
            let ctx = LintContext::new(input, MarkdownFlavor::MkDocs, None);
            assert_eq!(
                MD062LinkDestinationWhitespace.fix(&ctx).unwrap(),
                input.replace("v  ", "v ")
            );
        }
    }

    #[test]
    fn lone_cr_cannot_turn_a_quote_marker_into_destination_text() {
        let input = "> [k](\r>url)";
        assert_eq!(md062_fix(input), (0, input.to_owned()));
        assert_eq!(md062_fix("> [k](\r\n>url)"), (1, "> [k](url)".to_owned()));
    }

    #[test]
    fn destination_edit_preserves_mixed_line_endings() {
        assert_eq!(md062_fix("[a]( u )\n`x\r\ny`"), (1, "[a](u)\n`x\r\ny`".to_owned()));
    }

    #[test]
    fn label_content_cannot_start_a_destination() {
        for label in ["a `x ]( y ` b", "a <i title=\"]( u \"> b"] {
            let link = format!("[{label}]( u )");
            assert_eq!(md062_fix(&link), (1, format!("[{label}](u)")));
            let image = format!("!{link}");
            assert_eq!(md062_fix(&image), (1, format!("![{label}](u)")));
        }
    }

    #[test]
    fn test_valid_link_with_title_no_warning() {
        let rule = MD062LinkDestinationWhitespace::new();
        let content = "[link](https://example.com \"Title\")";
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let warnings = rule.check(&ctx).unwrap();
        assert!(warnings.is_empty());
    }

    #[test]
    fn test_mixed_links_on_same_line() {
        let rule = MD062LinkDestinationWhitespace::new();
        let content = "[good](https://example.com) and [bad]( https://example.com ) here";
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let warnings = rule.check(&ctx).unwrap();
        assert_eq!(warnings.len(), 1);
        assert_eq!(
            rule.fix(&ctx).unwrap(),
            "[good](https://example.com) and [bad](https://example.com) here"
        );
    }

    #[test]
    fn test_fix_multiple_on_same_line() {
        let rule = MD062LinkDestinationWhitespace::new();
        let content = "[a]( url1 ) and [b]( url2 )";
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let fixed = rule.fix(&ctx).unwrap();
        assert_eq!(fixed, "[a](url1) and [b](url2)");
    }

    #[test]
    fn test_complex_nested_brackets() {
        let rule = MD062LinkDestinationWhitespace::new();
        let content = "[text [with [deeply] nested] brackets]( https://example.com )";
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let warnings = rule.check(&ctx).unwrap();
        assert_eq!(warnings.len(), 1);
    }

    #[test]
    fn test_url_with_query_params() {
        let rule = MD062LinkDestinationWhitespace::new();
        let content = "[link]( https://example.com?foo=bar&baz=qux )";
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let warnings = rule.check(&ctx).unwrap();
        assert_eq!(warnings.len(), 1);
        assert_eq!(rule.fix(&ctx).unwrap(), "[link](https://example.com?foo=bar&baz=qux)");
    }

    #[test]
    fn test_url_with_fragment() {
        let rule = MD062LinkDestinationWhitespace::new();
        let content = "[link]( https://example.com#section )";
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let warnings = rule.check(&ctx).unwrap();
        assert_eq!(warnings.len(), 1);
        assert_eq!(rule.fix(&ctx).unwrap(), "[link](https://example.com#section)");
    }

    #[test]
    fn test_relative_path() {
        let rule = MD062LinkDestinationWhitespace::new();
        let content = "[link]( ./path/to/file.md )";
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let warnings = rule.check(&ctx).unwrap();
        assert_eq!(warnings.len(), 1);
        assert_eq!(rule.fix(&ctx).unwrap(), "[link](./path/to/file.md)");
    }

    #[test]
    fn test_unmatched_angle_bracket_in_destination() {
        // When `<` inside the destination masks the closing `)`, the rule
        // should not produce a warning or fix, since it cannot reliably
        // determine the destination boundaries.
        let rule = MD062LinkDestinationWhitespace::new();
        let content = "[](  \"<)";
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let warnings = rule.check(&ctx).unwrap();
        assert!(
            warnings.is_empty(),
            "Should not warn when closing paren is masked by angle bracket"
        );

        // Verify idempotency: fix should not modify unparseable links
        let fixed = rule.fix(&ctx).unwrap();
        assert_eq!(fixed, content);
    }

    #[test]
    fn test_unicode_whitespace_in_destination() {
        // Unicode whitespace (EN QUAD U+2000) in link destination
        let rule = MD062LinkDestinationWhitespace::new();
        let content = "[](\u{2000}\"<)";
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let warnings = rule.check(&ctx).unwrap();
        assert!(
            warnings.is_empty(),
            "Should not warn when angle bracket masks closing paren"
        );

        let fixed = rule.fix(&ctx).unwrap();
        assert_eq!(fixed, content, "Fix must be idempotent for unparseable links");
    }

    #[test]
    fn test_autolink_not_affected() {
        // Autolinks use <> syntax and are different from inline links
        let rule = MD062LinkDestinationWhitespace::new();
        let content = "<https://example.com>";
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        let warnings = rule.check(&ctx).unwrap();
        assert!(warnings.is_empty());
    }

    fn md062_fix(content: &str) -> (usize, String) {
        let rule = MD062LinkDestinationWhitespace::new();
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, None);
        (rule.check(&ctx).unwrap().len(), rule.fix(&ctx).unwrap())
    }

    #[test]
    fn test_non_commonmark_whitespace_is_destination_content() {
        // NBSP, EM SPACE and IDEOGRAPHIC SPACE are not CommonMark whitespace, so
        // each is part of the destination and must neither warn nor be stripped.
        for ws in ['\u{a0}', '\u{2003}', '\u{3000}'] {
            for source in [
                format!("[a]({ws}x)\n"),
                format!("[a](x{ws})\n"),
                format!("[a]({ws}x{ws})\n"),
                format!("[a](x{ws}\"t\")\n"),
                format!("![a]({ws}x)\n"),
            ] {
                let (warnings, fixed) = md062_fix(&source);
                assert_eq!(warnings, 0, "{source:?} must not warn");
                assert_eq!(fixed, source, "{source:?} must be unchanged");
            }
        }
    }

    #[test]
    fn test_ascii_whitespace_around_non_commonmark_whitespace() {
        // Only the ASCII space and tab are stripped, the NBSP inside the
        // destination stays.
        let (warnings, fixed) = md062_fix("[a]( \u{a0}x\t)\n");
        assert_eq!(warnings, 1);
        assert_eq!(fixed, "[a](\u{a0}x)\n");
    }

    #[test]
    fn test_blockquote_multiline_destination_is_fixed_without_the_marker() {
        // The `>` on a continuation line belongs to the blockquote. The fix joins the
        // destination onto one line and the marker never becomes the destination.
        for (source, expected) in [
            ("> [k](\n> )\n", "> [k]()\n"),
            ("> [k](\n> url)\n", "> [k](url)\n"),
            ("> [k](url\n> )\n", "> [k](url)\n"),
            ("> [k](\n> x\n> )\n", "> [k](x)\n"),
            ("> [k](\n> x\n> \"t\")\n", "> [k](x \"t\")\n"),
            (">> [k](\n>> )\n", ">> [k]()\n"),
            ("> > [k](\n> > url\n> > )\n", "> > [k](url)\n"),
            ("> - [k](\n>   )\n", "> - [k]()\n"),
            ("- > [k](\n  > )\n", "- > [k]()\n"),
            ("> ![k](\n> )\n", "> ![k]()\n"),
            ("> [k](\n)\n", "> [k]()\n"),
        ] {
            let (warnings, fixed) = md062_fix(source);
            assert_eq!(warnings, 1, "{source:?} must warn");
            assert_eq!(fixed, expected, "{source:?}");
            assert_eq!(md062_fix(expected).0, 0, "{expected:?} must be clean");
        }
    }

    #[test]
    fn test_blockquote_multiline_label_keeps_its_markers() {
        // Only the destination is rewritten: the label's line break and marker stay.
        for (source, expected) in [
            ("> [multi\n> line]( url )\n", "> [multi\n> line](url)\n"),
            ("> ![multi\n> line]( url )\n", "> ![multi\n> line](url)\n"),
            (
                "> > [multi\n> > line](\n> > url\n> > )\n",
                "> > [multi\n> > line](url)\n",
            ),
            ("- > [multi\n  > line]( url )\n", "- > [multi\n  > line](url)\n"),
        ] {
            let (warnings, fixed) = md062_fix(source);
            assert_eq!(warnings, 1, "{source:?} must warn");
            assert_eq!(fixed, expected, "{source:?}");
            assert_eq!(md062_fix(expected).0, 0, "{expected:?} must be clean");
        }
    }

    #[test]
    fn test_blockquote_title_spanning_lines_is_left_alone() {
        // Joining the title would need its continuation line's marker re-inserted, so
        // there is no warning the fix could resolve.
        let source = "> [k](x \"a\n> b\" )\n";
        let (warnings, fixed) = md062_fix(source);
        assert_eq!(warnings, 0);
        assert_eq!(fixed, source);
    }

    #[test]
    fn test_blockquote_single_line_destination_is_still_fixed() {
        let (warnings, fixed) = md062_fix("> [a]( x )\n>\n> [b](  y  \"t\" )\n");
        assert_eq!(warnings, 2);
        assert_eq!(fixed, "> [a](x)\n>\n> [b](y \"t\")\n");
    }

    #[test]
    fn test_list_item_multiline_destination_is_still_fixed() {
        // Indentation-only containers have no marker to leak into the destination.
        let (warnings, fixed) = md062_fix("- [k](\n  )\n");
        assert_eq!(warnings, 1);
        assert_eq!(fixed, "- [k]()\n");
        let (warnings, fixed) = md062_fix("- [k](\n  url\n  )\n");
        assert_eq!(warnings, 1);
        assert_eq!(fixed, "- [k](url)\n");
    }

    #[test]
    fn test_quote_glued_to_the_destination_is_not_a_title() {
        // A title needs whitespace before it. `x"t"` and `x<NBSP>"t"` are URLs, so
        // splitting a title off would change the destination.
        for source in ["[a](x\"t\" )\n", "[a](x\u{a0}\"t\" )\n", "[a]( x'a' )\n"] {
            let (_, fixed) = md062_fix(source);
            assert!(
                !fixed.contains(" \"t\")") && !fixed.contains(" 'a')"),
                "{source:?} gained a title: {fixed:?}"
            );
        }
        assert_eq!(md062_fix("[a](x\"t\" )\n").1, "[a](x\"t\")\n");
        // Positive control: a separated title is still a title.
        assert_eq!(md062_fix("[a](x  \"t\" )\n").1, "[a](x \"t\")\n");
    }

    #[test]
    fn test_indented_angle_bracket_is_destination_text_not_a_quote_marker() {
        // Four spaces of indentation keep `>` from opening a quote, so it is part of
        // the destination and must survive any fix.
        for source in ["[a](\n    >url)\n", "![a](\n    >url)\n", "[a](\n    >url\n    )\n"] {
            let (_, fixed) = md062_fix(source);
            assert!(
                fixed.contains(">url") || fixed == source,
                "{source:?} lost the > of its destination: {fixed:?}"
            );
        }
        // Positive control: a real marker is still dropped.
        assert_eq!(md062_fix("> [a](\n> url)\n").1, "> [a](url)\n");
    }
}
