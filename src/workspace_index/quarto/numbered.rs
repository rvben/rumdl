//! Pandoc assigns IDs in the order headings appear after expanding includes.

use super::super::FileIndex;
use crate::utils::parser_options::{document_events, inline_code_span_ranges, rumdl_parser_options_for};
use crate::utils::shortcode_utils::shortcode_ranges;
use pulldown_cmark::{Event, Tag};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::Path;
use std::sync::LazyLock;

type Counts = HashMap<String, usize>;

/// The unsuffixed Pandoc name, before other files can affect it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum HeadingId {
    Explicit(String),
    Automatic(String),
    Dynamic,
}

impl HeadingId {
    /// Read the heading itself. A standalone attribute on the next line
    /// can name a heading in other flavors, but not in Quarto.
    pub(super) fn from_source(text: &str) -> Self {
        if !text.contains(['[', '<', '&', '*', '_', '`', '{', '\\', '~'])
            && !text.contains("--")
            && !text.contains("...")
        {
            return Self::Automatic(automatic_id(text));
        }

        let line = heading_line(text);
        let mut plain = String::new();
        for (event, _) in document_events(&line, rumdl_parser_options_for(&line)) {
            match event {
                Event::Start(Tag::Heading { id: Some(id), .. }) => return Self::Explicit(id.to_string()),
                Event::Text(s) | Event::Code(s) | Event::InlineMath(s) => plain.push_str(&s),
                _ => {}
            }
        }
        // Quarto substitutes opaque placeholders for shortcodes before
        // numbering. Only a user-supplied ID is predictable in that case.
        if text.contains("{{<") && shortcode_ranges(text).any(|(start, _)| text[start..].starts_with("{{<")) {
            return Self::Dynamic;
        }
        Self::Automatic(automatic_id(&plain))
    }
}

/// Discard inline notes and the attribute lists attached to spans, links,
/// images and code. Keep literal examples of those constructs inside code.
fn heading_line(text: &str) -> String {
    static OMIT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?:\]|\)|`)(\{[^{}]+\})|(\^\[[^\]]*\])").unwrap());
    let mut line = String::with_capacity(text.len() + 2);
    line.push_str("# ");
    let mut start = 0;
    if text.contains('{') || text.contains("^[") {
        let spans = inline_code_span_ranges(text);
        for captures in OMIT.captures_iter(text) {
            let skip = captures.get(1).or_else(|| captures.get(2)).unwrap();
            let i = spans.partition_point(|&(a, _)| a <= skip.start());
            if i > 0 && skip.start() < spans[i - 1].1 {
                continue;
            }
            line.push_str(&text[start..skip.start()]);
            start = skip.end();
        }
    }
    line.push_str(&text[start..]);
    line
}

/// The highest assigned suffix also answers every smaller positive suffix:
/// Pandoc only skips a number when that ID already exists.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct DocumentIds {
    names: Counts,
    // Only explicit IDs can need a separate case-insensitive spelling.
    folded: HashSet<String>,
}

fn split_suffix(id: &str) -> Option<(&str, usize)> {
    let (base, suffix) = id.rsplit_once('-')?;
    if !matches!(suffix.as_bytes().first(), Some(b'1'..=b'9')) {
        return None;
    }
    Some((base, suffix.parse().ok()?))
}

impl DocumentIds {
    pub(super) fn matches(&self, id: &str, ignore_case: bool) -> bool {
        if !ignore_case {
            return self.contains(id);
        }
        let lower = id.to_lowercase();
        self.contains(&lower) || self.folded.contains(&lower)
    }

    pub(super) fn contains(&self, id: &str) -> bool {
        self.names.contains_key(id)
            || split_suffix(id).is_some_and(|(base, n)| self.names.get(base).is_some_and(|&last| n <= last))
    }
}

#[derive(Default)]
struct Headings {
    ids: DocumentIds,
    // An explicit ID or a natural name like "chapter-2" can occupy a
    // suffix before another heading needs it.
    reserved: HashMap<String, BTreeSet<usize>>,
}

impl Headings {
    fn reserve(&mut self, id: &str) -> bool {
        if self.ids.contains(id) {
            return false;
        }
        if let Some((base, n)) = split_suffix(id) {
            self.reserved.entry(base.to_owned()).or_default().insert(n);
        }
        self.ids.names.insert(id.to_owned(), 0);
        true
    }

    fn add(&mut self, base: &str, count: usize) {
        let count = count - usize::from(self.reserve(base));
        let last = self.ids.names.entry(base.to_owned()).or_default();
        *last = last.saturating_add(count);
        if let Some(taken) = self.reserved.get_mut(base) {
            while taken.first().is_some_and(|n| n <= last) {
                taken.pop_first();
                *last = last.saturating_add(1);
            }
        }
    }
}

/// Pandoc starts at the first letter, then joins words with a hyphen.
/// A literal hyphen is its own word in "Before - After".
fn automatic_id(text: &str) -> String {
    let mut id = String::with_capacity(text.len());
    let mut space = false;
    for c in text.trim_start_matches(|c: char| !c.is_alphabetic()).chars() {
        if c.is_whitespace() {
            space = true;
        } else if c.is_alphanumeric() || matches!(c, '-' | '_' | '.') {
            if space {
                id.push('-');
                space = false;
            }
            id.extend(c.to_lowercase());
        }
    }
    if id.is_empty() {
        id.push_str("section");
    }
    id
}

fn count(counts: &mut Counts, base: &str, n: usize) {
    let total = counts.entry(base.to_owned()).or_default();
    *total = total.saturating_add(n);
}

/// Visit files once. On a second inclusion all explicit IDs and bare
/// names in the subtree have already been reserved, so only the counts of
/// automatic headings matter. This keeps a chain of doubled includes from
/// expanding into an exponentially large document.
pub(super) fn assign<'a>(
    main: &'a Path,
    file_at: impl Fn(&Path) -> &'a FileIndex,
    edges: &HashMap<&'a Path, Vec<(usize, &'a Path)>>,
) -> DocumentIds {
    enum Step<'a> {
        Enter(&'a Path),
        Heading(Cow<'a, HeadingId>),
        Finish(&'a Path),
    }

    let mut seen = HashSet::new();
    let repeated: HashSet<_> = edges
        .values()
        .flatten()
        .filter_map(|&(_, target)| (!seen.insert(target)).then_some(target))
        .collect();
    seen.clear();
    let mut headings = Headings::default();
    let mut totals = Vec::<Counts>::new();
    let mut cache = HashMap::<&Path, Counts>::new();
    let mut stack = vec![Step::Enter(main)];
    while let Some(step) = stack.pop() {
        match step {
            Step::Enter(path) => {
                if !seen.insert(path) {
                    // A file still on the stack is a cycle, not a repetition.
                    if let Some(counts) = cache.get(path) {
                        for (base, &n) in counts {
                            headings.add(base, n);
                            if let Some(parent) = totals.last_mut() {
                                count(parent, base, n);
                            }
                        }
                    }
                    continue;
                }
                if repeated.contains(path) {
                    totals.push(Counts::new());
                    stack.push(Step::Finish(path));
                }
                // Merge the two sorted lists in reverse for the LIFO stack.
                let mut includes = edges[path].iter().rev().peekable();
                let file = file_at(path);
                if let Some(source) = &file.quarto {
                    for (slot, id) in source.headings.iter().enumerate().rev() {
                        while let Some(&(_, target)) = includes.next_if(|(pos, _)| *pos > slot) {
                            stack.push(Step::Enter(target));
                        }
                        stack.push(Step::Heading(Cow::Borrowed(id)));
                    }
                } else {
                    // Only an ID on the heading itself is explicit in Quarto.
                    let heading = |text: &str| Step::Heading(Cow::Owned(HeadingId::from_source(text)));
                    if let Some(titles) = file.quarto_partial.as_ref().and_then(|p| p.headings.as_ref()) {
                        stack.extend(titles.iter().rev().map(|text| heading(text)));
                    } else {
                        stack.extend(file.headings.iter().rev().map(|h| heading(&h.text)));
                    }
                }
                stack.extend(includes.map(|&(_, target)| Step::Enter(target)));
            }
            Step::Heading(heading) => match heading.as_ref() {
                HeadingId::Dynamic => {}
                HeadingId::Explicit(id) => {
                    headings.reserve(id);
                }
                HeadingId::Automatic(base) => {
                    headings.add(base, 1);
                    if let Some(parent) = totals.last_mut() {
                        count(parent, base, 1);
                    }
                }
            },
            Step::Finish(path) => {
                let counts = totals.pop().expect("every repeated file starts a count");
                if let Some(parent) = totals.last_mut() {
                    for (base, &n) in &counts {
                        count(parent, base, n);
                    }
                }
                cache.insert(path, counts);
            }
        }
    }
    // HTML and attribute targets resolve links, but do not participate in
    // Pandoc's heading counter. Add them only after assigning all headings.
    let mut ids = headings.ids;
    for path in edges.keys() {
        let file = file_at(path);
        for id in file.html_anchors_exact.iter().chain(file.quarto_attributes()) {
            ids.names.entry(id.clone()).or_default();
        }
    }
    ids.folded.extend(
        ids.names
            .keys()
            .filter(|id| id.chars().any(char::is_uppercase))
            .map(|id| id.to_lowercase()),
    );
    ids
}
