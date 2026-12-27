use crate::lint_context::LintContext;
use pulldown_cmark::{Event, Tag, TagEnd};
use std::collections::HashSet;

#[derive(Default)]
pub(super) struct Headings {
    pub(super) admonitions: HashSet<usize>,
    pub(super) tab_headings: HashSet<usize>,
    boundaries: Vec<(usize, bool)>,
}

#[derive(Default)]
struct Container {
    first_in_quote: bool,
    first_heading: Option<usize>,
    tab: Option<(usize, Vec<usize>)>,
}

fn admonition_class(line: &str) -> bool {
    let Some((_, attrs)) = line.trim_end().strip_suffix('}').and_then(|s| s.rsplit_once("{:")) else {
        return false;
    };
    static ATTRIBUTES: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r#"([^\s=]+)=(?:"([^"]*)"|'([^']*)'|(\S+))|(\S+)"#).unwrap());
    let recognized = |class: &str| matches!(class, "warning" | "error" | "info" | "tip" | "neutral");
    ATTRIBUTES.captures_iter(attrs).any(|token| {
        if let Some(word) = token.get(5) {
            return word.as_str().strip_prefix('.').is_some_and(recognized);
        }
        token.get(1).is_some_and(|key| key.as_str() == "class")
            && (2..=4)
                .find_map(|i| token.get(i))
                .is_some_and(|value| value.as_str().split_ascii_whitespace().any(recognized))
    })
}

impl Headings {
    pub(super) fn parse(ctx: &LintContext) -> Self {
        let mut roles = Self::default();
        let mut stack = vec![Container::default()];
        let parser = crate::utils::parser_options::document_events(
            ctx.parser_input(),
            crate::utils::parser_options::rumdl_parser_options_for(ctx.content),
        );
        for (event, span) in parser {
            let parent = stack.last_mut().expect("document container");
            match event {
                Event::Start(Tag::HtmlBlock) | Event::End(TagEnd::HtmlBlock) => {}
                Event::Html(comment) => {
                    parent.first_in_quote = false;
                    parent.first_heading = None;
                    match comment
                        .trim()
                        .strip_prefix("<!--")
                        .and_then(|s| s.strip_suffix("-->"))
                        .map(str::trim)
                    {
                        Some("tabs-open") => parent.tab = Some((span.start, Vec::new())),
                        Some("tabs-close") => {
                            if let Some((start, headings)) = parent.tab.take() {
                                roles.tab_headings.extend(headings);
                                roles.boundaries.extend([(start, true), (span.end, false)]);
                            }
                        }
                        _ => {}
                    }
                }
                Event::Start(tag) => {
                    if let Some(heading) = parent.first_heading.take()
                        && matches!(tag, Tag::Paragraph)
                        && let Some(first) = ctx.content[span.clone()].lines().next()
                        && first.starts_with("{:")
                        && admonition_class(first)
                    {
                        roles.admonitions.insert(heading);
                    }
                    if let Tag::Heading { .. } = tag {
                        let (line, _) = ctx.offset_to_line_col(span.start);
                        if let Some((_, tabs)) = &mut parent.tab {
                            tabs.push(line);
                        }
                        if parent.first_in_quote {
                            parent.first_heading = Some(line);
                            if admonition_class(ctx.lines[line - 1].content(ctx.content)) {
                                roles.admonitions.insert(line);
                            }
                        }
                    }
                    parent.first_in_quote = false;
                    stack.push(Container {
                        first_in_quote: matches!(tag, Tag::BlockQuote(_)),
                        ..Container::default()
                    });
                }
                Event::End(_) => {
                    stack.pop();
                }
                _ => {}
            }
        }
        roles.boundaries.sort_unstable_by(|a, b| b.cmp(a));
        roles
    }

    /// Each tabset inherits the enclosing outline and restores it at its closing marker.
    pub(super) fn enter_heading(
        &mut self,
        offset: usize,
        previous: &mut Option<usize>,
        enclosing: &mut Vec<Option<usize>>,
    ) {
        while self.boundaries.last().is_some_and(|(at, _)| *at <= offset) {
            let (_, open) = self.boundaries.pop().unwrap();
            if open {
                enclosing.push(*previous);
            } else {
                *previous = enclosing.pop().expect("matched tab markers");
            }
        }
    }
}
