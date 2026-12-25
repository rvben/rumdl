//! A run-level hint for an overlength finding that opting into wrapping would clear.

use std::collections::HashSet;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use pulldown_cmark::{Event, Tag};
use rumdl_lib::config::{Config, MarkdownFlavor, default_registry};
use rumdl_lib::inline_config::InlineConfig;
use rumdl_lib::output::{OutputFormat, OutputWriter};
use rumdl_lib::rule::{LintWarning, Rule};
use rumdl_lib::rules::MD013Config;
use rumdl_lib::rules::front_matter_utils::FrontMatterUtils;
use rumdl_lib::rules::md013_line_length::md013_config::ReflowMode;
use rumdl_lib::utils::{
    bom::strip_bom,
    parser_options::{document_events, rumdl_parser_options_for},
};

#[derive(Default)]
pub struct ReflowHint(AtomicBool);

impl ReflowHint {
    pub fn for_run(args: &crate::CheckArgs, quiet: bool, format: &OutputFormat) -> Option<Self> {
        (args.fix_mode != crate::FixMode::Check
            && !args.diff
            && !quiet
            && !args.silent
            && !format.is_machine_readable())
        .then(Self::default)
    }

    pub fn observe(
        &self,
        content: &str,
        warnings: &[LintWarning],
        rules: &[Box<dyn Rule>],
        config: &Config,
        config_path: Option<&Path>,
    ) {
        if self.0.load(Ordering::Relaxed)
            || !warnings.iter().any(is_md013)
            || config_path.is_some_and(rumdl_lib::doc_comment_lint::is_rust_source)
            || !rumdl_lib::fix_coordinator::config_allows_fix(config, "MD013")
        {
            return;
        }
        let flavor = config_path.map_or_else(|| config.markdown_flavor(), |p| config.get_flavor_for_file(p));
        // A root CommonMark paragraph can be executable source in another
        // flavor, including a one-line import or export in MDX.
        if flavor != MarkdownFlavor::Standard {
            return;
        }
        let content = strip_bom(content);
        if !rules.iter().any(|r| r.name() == "MD013") {
            return;
        }
        let inline = InlineConfig::from_content(content);
        let merged;
        let settings = if inline.get_rule_config("MD013").is_some() {
            merged = config.merge_with_inline_config(&inline);
            &merged
        } else {
            config
        };
        if settings.rules.get("MD013").is_some_and(|rule| {
            rule.values
                .keys()
                .any(|key| default_registry().canonical_config_key("MD013", key) == Some("reflow"))
        }) {
            return;
        }
        let options = MD013Config::from_document_config(settings);
        if !options.paragraphs || options.reflow_mode != ReflowMode::Default {
            return;
        }
        if has_wrappable_paragraph(content, warnings, options.line_length.get(), &inline) {
            self.0.store(true, Ordering::Relaxed);
        }
    }

    pub fn report(&self, writer: &OutputWriter) {
        if self.0.load(Ordering::Relaxed) {
            writer
                .writeln("Hint: To wrap long lines, rerun with --config 'MD013.reflow=true'.")
                .unwrap_or_else(|e| eprintln!("Error writing output: {e}"));
        }
    }
}

fn is_md013(warning: &LintWarning) -> bool {
    warning.rule_name.as_deref() == Some("MD013")
}

/// A cached diagnostic has a line number but no parser context. Match it
/// against the source range of a top-level paragraph in the final document.
fn has_wrappable_paragraph(content: &str, warnings: &[LintWarning], width: usize, inline: &InlineConfig) -> bool {
    // Front matter can contain prose-looking data. Start with the Markdown
    // body. The parser does not recognize all the delimiters rumdl supports.
    #[allow(clippy::disallowed_methods)] // A cached report has no LintContext.
    let metadata_lines = FrontMatterUtils::get_front_matter_end_line(content);
    let body_start: usize = content.split_inclusive('\n').take(metadata_lines).map(str::len).sum();
    let content = &content[body_start..];
    let first_line = metadata_lines + 1;
    let reported: HashSet<_> = warnings.iter().filter(|w| is_md013(w)).map(|w| w.line).collect();
    let can_wrap = |paragraph: &str, start: usize| {
        paragraph
            .lines()
            .enumerate()
            .any(|(i, text)| text.len() > width && reported.contains(&(start + i)))
            && paragraph.lines().enumerate().all(|(i, text)| {
                let line = start + i;
                !inline.has_line_scoped_disable(line)
                    && !inline.is_rule_disabled("MD013", line)
                    && plain_words_fit(text, width)
            })
    };
    let body = content.trim_end_matches('\n');
    if !body.contains('\n') {
        return can_wrap(body, first_line);
    }
    // Display math can span multiple CommonMark paragraphs.
    if content.contains("$$") || content.contains("\\[") {
        return false;
    }
    let mut depth = 0;
    let mut line = first_line;
    let mut previous = 0;
    for (event, range) in document_events(content, rumdl_parser_options_for(content)) {
        match event {
            Event::Start(tag) => {
                if depth == 0 && tag == Tag::Paragraph {
                    line += memchr::memchr_iter(b'\n', &content.as_bytes()[previous..range.start]).count();
                    previous = range.start;
                    if (range.start == 0 || content.as_bytes()[range.start - 1] == b'\n')
                        && can_wrap(&content[range], line)
                    {
                        return true;
                    }
                }
                depth += 1;
            }
            Event::End(_) => depth -= 1,
            _ => {}
        }
    }
    false
}

fn plain_words_fit(line: &str, width: usize) -> bool {
    // A word's UTF-8 byte length bounds its width under each MD013 length
    // mode. Only ordinary words can move freely to the start of a new line.
    line.split(' ').all(|word| {
        word.len() <= width
            && word.starts_with(char::is_alphanumeric)
            && word.chars().all(|c| c.is_alphanumeric() || ".,!?'-’".contains(c))
            && !word
                .strip_suffix('.')
                .is_some_and(|n| n.bytes().all(|b| b.is_ascii_digit()))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_paragraph_after_a_closing_fence_with_a_tab_can_wrap() {
        let long = "word ".repeat(20);
        let content = format!("```\n{long}\n```\t\n\n{}\n", long.trim_end());
        let wrappable = |line| {
            let warning = LintWarning {
                rule_name: Some("MD013".to_string()),
                line,
                column: 81,
                end_line: line,
                end_column: 100,
                message: String::new(),
                severity: rumdl_lib::rule::Severity::Warning,
                fix: None,
            };
            has_wrappable_paragraph(&content, &[warning], 80, &InlineConfig::from_content(&content))
        };
        assert!(wrappable(5));
        // The long line of the code itself does not wrap.
        assert!(!wrappable(2));
    }
}
