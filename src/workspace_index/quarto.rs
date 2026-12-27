//! Quarto expands every include in the context of the main document.
//! A shared partial can therefore belong to several different documents.

mod numbered;

use super::{FileIndex, WorkspaceIndex};
use crate::lint_context::LintContext;
use crate::rule::LintWarning;
use crate::utils::upward_walk::UpwardWalk;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Source facts only. Which documents include this file depends on the set
/// of files in this run, even when all of them came from the cache.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct QuartoFile {
    // Store the number of preceding headings, so moving both down by
    // a line does not invalidate the assembled documents.
    includes: Vec<(usize, String)>,
    pub(crate) fragments: HashMap<(usize, usize), String>,
    // The general index omits headings with no GitHub slug. Pandoc can
    // still name those headings "section", "section-1", etc.
    headings: Vec<numbered::HeadingId>,
    attributes: HashSet<String>,
    ignore_case: bool,
}

/// A non-Quarto file can supply anchors, but cannot resolve its own links
/// through includes. Keep only the data the ordinary index cannot recover.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct PartialSource {
    headings: Option<Vec<String>>,
    attributes: Option<HashSet<String>>,
}

impl QuartoFile {
    fn titles<'a>(ctx: &'a LintContext<'_>) -> impl Iterator<Item = (usize, &'a str)> {
        ctx.document_anchors()
            .heading_lines
            .iter()
            .map(|&line| ctx.heading_on_line(line).expect("recorded heading"))
            .filter(move |h| {
                // Pandoc's blank_before_header prevents an ATX heading from
                // interrupting prose. An adjacent heading is still valid.
                if h.is_setext() {
                    return h.heading.text_lines == 1;
                }
                if h.line_num == 1 {
                    return true;
                }
                let prev = &ctx.lines[h.line_num - 2];
                prev.is_blank
                    || !prev.is_paragraph_context()
                    || prev.in_table_block
                    || ctx.is_in_reference_def(prev.byte_offset + prev.indent)
                    || ctx
                        .heading_on_line(h.line_num - 2)
                        .is_some_and(|earlier| earlier.is_setext())
                    || !crate::lint_context::is_paragraph_text_line(prev.content(ctx.content))
            })
            .map(|h| (h.line_num, h.heading.raw_text.as_str()))
    }

    // A standalone kramdown attribute list is text in Quarto.
    fn standalone_attribute(ctx: &LintContext, offset: usize) -> bool {
        let line = &ctx.lines[ctx.line_number_at_offset(offset) - 1];
        let content = line
            .blockquote
            .as_ref()
            .map_or(line.content(ctx.content), |quote| quote.content.as_str());
        crate::utils::header_id_utils::is_standalone_attr_list(content)
    }

    fn attributes(ctx: &LintContext) -> HashSet<String> {
        ctx.document_anchors()
            .attributes
            .iter()
            .filter(|range| !Self::standalone_attribute(ctx, range.start))
            .map(|range| ctx.content[range.clone()].to_owned())
            .collect()
    }

    pub(crate) fn new(ctx: &LintContext, ignore_case: bool) -> Self {
        let mut includes = includes(ctx);
        let mut titles = Self::titles(ctx).peekable();
        let mut headings = Vec::new();
        for (position, _) in &mut includes {
            while let Some((_, text)) = titles.next_if(|(line, _)| *line < *position) {
                headings.push(numbered::HeadingId::from_source(text));
            }
            *position = headings.len();
        }
        headings.extend(titles.map(|(_, text)| numbered::HeadingId::from_source(text)));
        Self {
            includes,
            headings,
            attributes: Self::attributes(ctx),
            fragments: HashMap::new(),
            ignore_case,
        }
    }
}

/// A literal path, optionally quoted to allow spaces.
fn include_path(argument: &str) -> Option<&str> {
    let argument = argument.trim();
    let path = if let Some(quote @ ('"' | '\'')) = argument.chars().next() {
        let path = argument[1..].strip_suffix(quote)?;
        (!path.contains(quote)).then_some(path)?
    } else {
        (!argument.contains(char::is_whitespace)).then_some(argument)?
    };
    (!path.is_empty() && !path.contains("{{")).then_some(path)
}

fn includes(ctx: &LintContext) -> Vec<(usize, String)> {
    if ctx.shortcode_ranges().is_empty() || !ctx.content.contains("include") {
        return Vec::new();
    }

    let mut candidates = Vec::new();
    // A shortcode can stand alone or enclose other tags. Only a matching
    // closer makes the intervening text the body of another shortcode.
    let mut open: HashMap<_, Vec<usize>> = HashMap::new();
    for &(start, end) in ctx.shortcode_ranges() {
        let line = ctx.line_number_at_offset(start) - 1;
        let info = &ctx.lines[line];
        if info.in_front_matter
            || info.in_math_block
            || ctx.is_in_code_block_or_span(start)
            || ctx.is_in_html_comment(start)
        {
            continue;
        }
        let tag = &ctx.content[start..end];
        let marker = tag.as_bytes()[2];
        let Some(tag_body) = tag.strip_suffix(if marker == b'<' { ">}}" } else { "%}}" }) else {
            continue;
        };
        let body = tag_body[3..].trim();
        if let Some(name) = body.strip_prefix('/') {
            if let Some(count) = open.get_mut(&(marker, name.trim())).and_then(Vec::pop) {
                candidates.truncate(count);
            }
            continue;
        }
        let (name, argument) = body.split_once(char::is_whitespace).unwrap_or((body, ""));
        if name != "include" {
            if !body.ends_with('/') {
                open.entry((marker, name)).or_default().push(candidates.len());
            }
        } else if marker == b'<'
            && info.content(ctx.content).trim() == tag
            && !info.in_list_block
            && let Some(path) = include_path(argument)
        {
            candidates.push((line, path));
        }
    }

    // Consecutive includes form one block, as in a slide deck assembled
    // from one partial per line. Prose cannot share the block.
    let mut paths = Vec::new();
    for block in candidates.chunk_by(|a, b| a.0 + 1 == b.0) {
        let first = block[0].0;
        let after = block[block.len() - 1].0 + 1;
        if (first == 0 || ctx.lines[first - 1].is_blank) && ctx.lines.get(after).is_none_or(|line| line.is_blank) {
            paths.extend(block.iter().map(|&(line, path)| (line + 1, path.to_owned())));
        }
    }
    paths
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Document {
    members: HashSet<PathBuf>,
    ids: numbered::DocumentIds,
}

/// Store each document once, with a membership list for each source. Joining
/// connected components would leak anchors between two mains sharing a partial.
#[derive(Debug, Default, Clone)]
pub struct QuartoDocuments {
    // A graph with unresolved includes is also empty, but adding a file
    // can give those includes a target.
    pub(super) has_includes: bool,
    documents: HashMap<PathBuf, Document>,
    mains: HashMap<PathBuf, Vec<PathBuf>>,
}

impl QuartoDocuments {
    fn build(index: &WorkspaceIndex, edits: &HashMap<&Path, &FileIndex>) -> Self {
        let file_at = |path: &Path| edits.get(path).copied().unwrap_or_else(|| &index.files[path]);
        let mut sources: BTreeSet<_> = index
            .files()
            .filter_map(|(path, _)| (!file_at(path).quarto_includes().is_empty()).then_some(path))
            .collect();
        let mut roots = HashMap::new();
        let mut resolve = |base: &Path, raw: &str| {
            let target = if let Some(path) = raw.strip_prefix('/') {
                let root = roots
                    .entry(base.to_owned())
                    .or_insert_with(|| UpwardWalk::new(base).find(|dir| dir.join("_quarto.yml").is_file()));
                root.as_ref()?.join(path.trim_start_matches('/'))
            } else {
                base.join(raw)
            };
            index.resolved_entry(&target).map(|(key, _)| key.as_path())
        };

        let mut graph = Self {
            has_includes: !sources.is_empty(),
            ..Self::default()
        };
        while !sources.is_empty() {
            // Direct targets are provisional: a nested path can point to a
            // different file once the main document's directory is known.
            let mut direct = HashSet::new();
            for &source in &sources {
                let base = source.parent().unwrap_or(Path::new(""));
                for (_, raw) in file_at(source).quarto_includes() {
                    if let Some(target) = resolve(base, raw)
                        && target != source
                    {
                        direct.insert(target);
                    }
                }
            }

            // With no outside parent (a cycle), start in path order. A
            // source reached during this pass cannot start another walk.
            let cycle = sources.iter().all(|path| direct.contains(path));
            let mut included = HashSet::new();
            let mut documents = Vec::new();
            for &main in &sources {
                if (!cycle && direct.contains(main)) || included.contains(main) {
                    continue;
                }
                let base = main.parent().unwrap_or(Path::new(""));
                let mut edges = HashMap::new();
                let mut pending = vec![main];
                while let Some(source) = pending.pop() {
                    if edges.contains_key(source) {
                        continue;
                    }
                    let mut children = Vec::new();
                    for (position, raw) in file_at(source).quarto_includes() {
                        if let Some(target) = resolve(base, raw)
                            && target != main
                        {
                            included.insert(target);
                            pending.push(target);
                            children.push((*position, target));
                        }
                    }
                    edges.insert(source, children);
                }
                documents.push((main, edges));
            }

            // Only confirmed mains claim their members. A file covered just
            // by a discarded walk is still eligible to be a main next pass.
            // At least the last walk survives, even for a rootless cycle.
            for (main, edges) in documents {
                if included.contains(main) {
                    continue;
                }
                for member in edges.keys() {
                    sources.remove(member);
                }
                if edges.len() > 1 {
                    for member in edges.keys() {
                        graph
                            .mains
                            .entry(member.to_path_buf())
                            .or_default()
                            .push(main.to_owned());
                    }
                    graph.documents.insert(
                        main.to_owned(),
                        Document {
                            ids: numbered::assign(main, file_at, &edges),
                            members: edges.into_keys().map(Path::to_owned).collect(),
                        },
                    );
                }
            }
        }
        graph
    }

    fn documents_for(&self, path: &Path) -> impl Iterator<Item = &Document> {
        self.mains
            .get(path)
            .into_iter()
            .flatten()
            .map(|main| &self.documents[main])
    }

    /// The local check has already applied exemptions, inline directives and
    /// severity. Use the indexed positions rather than the diagnostic text.
    pub fn resolve_fragments(&self, path: &Path, source: &FileIndex, warnings: &mut Vec<LintWarning>) {
        let Some(quarto) = &source.quarto else { return };
        warnings.retain(|warning| {
            if warning.rule_name.as_deref() != Some("MD051") {
                return true;
            }
            let Some(fragment) = quarto.fragments.get(&(warning.line, warning.column)) else {
                return true;
            };
            !super::fragment_matches(fragment, |candidate| {
                self.documents_for(path)
                    .any(|doc| doc.ids.matches(candidate, quarto.ignore_case))
            })
        });
    }

    pub(super) fn peers<'a>(&'a self, path: &'a Path) -> impl Iterator<Item = &'a Path> {
        self.documents_for(path)
            .flat_map(|doc| doc.members.iter().map(PathBuf::as_path))
            .filter(move |&member| member != path)
    }

    /// A new main can rebase a nested include. Its old target is in
    /// neither the old nor the new document of the file that was edited.
    #[cfg(feature = "native")]
    fn changed_members(&self, other: &Self) -> HashSet<PathBuf> {
        let mut affected = HashSet::new();
        for (before, after) in [(self, other), (other, self)] {
            for (main, document) in &before.documents {
                if after.documents.get(main) != Some(document) {
                    affected.extend(document.members.iter().cloned());
                }
            }
        }
        affected
    }
}

impl FileIndex {
    pub(crate) fn index_quarto_partial(&mut self, ctx: &LintContext) {
        // The generic index can strip an inline ID, borrow one from the
        // following line or omit a heading with an empty slug. Defer parsing
        // the raw titles until a Quarto document actually includes this file.
        let titles = || QuartoFile::titles(ctx).map(|(_, text)| text);
        let different_titles = !titles().eq(self.headings.iter().map(|h| h.text.as_str()));
        let has_standalone = ctx
            .document_anchors()
            .attributes
            .iter()
            .any(|range| QuartoFile::standalone_attribute(ctx, range.start));
        if different_titles || has_standalone {
            self.quarto_partial = Some(Box::new(PartialSource {
                headings: different_titles.then(|| titles().map(str::to_owned).collect()),
                attributes: has_standalone.then(|| QuartoFile::attributes(ctx)),
            }));
        }
    }

    /// Only local links in the outer Quarto document can gain anchors.
    pub fn is_quarto_fragment(&self, warning: &LintWarning) -> bool {
        self.quarto.as_ref().is_some_and(|q| {
            warning.rule_name.as_deref() == Some("MD051") && q.fragments.contains_key(&(warning.line, warning.column))
        })
    }

    fn quarto_attributes(&self) -> &HashSet<String> {
        self.quarto
            .as_ref()
            .map(|q| &q.attributes)
            .or_else(|| self.quarto_partial.as_ref()?.attributes.as_ref())
            .unwrap_or(&self.attribute_anchors_exact)
    }

    /// Whether another member of an assembled document could gain or lose an anchor.
    pub fn quarto_inputs_changed(&self, other: &Self) -> bool {
        if self.html_anchors_exact != other.html_anchors_exact || self.quarto_attributes() != other.quarto_attributes()
        {
            return true;
        }
        match (&self.quarto, &other.quarto) {
            (Some(a), Some(b)) => a.includes != b.includes || a.headings != b.headings,
            (None, None) => self.headings != other.headings || self.quarto_partial != other.quarto_partial,
            _ => true,
        }
    }

    pub(super) fn quarto_includes(&self) -> &[(usize, String)] {
        self.quarto.as_ref().map_or(&[], |q| &q.includes)
    }
}

impl WorkspaceIndex {
    fn quarto_graph(&self) -> &Arc<QuartoDocuments> {
        self.quarto_documents
            .get_or_init(|| Arc::new(QuartoDocuments::build(self, &HashMap::new())))
    }

    pub(super) fn quarto_peers<'a>(&'a self, path: &'a Path) -> impl Iterator<Item = &'a Path> {
        self.quarto_graph().peers(path)
    }

    /// Re-evaluate project-relative paths when a project marker appears or disappears.
    #[cfg(feature = "native")]
    pub(crate) fn quarto_root_changed(&mut self) -> HashSet<PathBuf> {
        self.quarto_documents
            .take()
            .map_or_default(|old| old.changed_members(self.quarto_graph()))
    }

    /// An editor update needs both the dependents of the edited file and
    /// the members of any documents that formed or dissolved as a result.
    #[cfg(feature = "native")]
    pub(crate) fn update_with_dependents(&mut self, path: &Path, file: Option<FileIndex>) -> HashSet<PathBuf> {
        let before = self.quarto_graph().clone();
        let mut affected: HashSet<_> = self.get_dependents(path).into_iter().collect();
        if let Some(file) = file {
            self.update_file(path, file);
            affected.extend(self.get_dependents(path));
        } else {
            self.remove_file(path);
        }
        let after = self.quarto_graph();
        if !Arc::ptr_eq(&before, after) {
            affected.extend(before.changed_members(after));
        }
        affected
    }

    /// Build the other side of a fix pass once for all its files. The on-disk
    /// index stays intact. Edits to prose alone can reuse its graph.
    pub fn quarto_documents_with_edits<'a>(
        &self,
        edits: impl IntoIterator<Item = (&'a Path, &'a FileIndex)>,
    ) -> Option<QuartoDocuments> {
        let edits: HashMap<_, _> = edits
            .into_iter()
            .filter(|&(path, source)| {
                self.files
                    .get(path)
                    .is_some_and(|file| !std::ptr::eq(file, source) && file.quarto_inputs_changed(source))
            })
            .collect();
        (!edits.is_empty()).then(|| QuartoDocuments::build(self, &edits))
    }

    /// A single unsaved editor buffer can supply a different set of anchors.
    pub fn resolve_quarto_fragments(&self, path: &Path, source: &FileIndex, warnings: &mut Vec<LintWarning>) {
        if warnings.iter().any(|w| source.is_quarto_fragment(w)) {
            self.quarto_documents_with_edits([(path, source)])
                .as_ref()
                .unwrap_or_else(|| self.quarto_graph())
                .resolve_fragments(path, source, warnings);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::MarkdownFlavor;
    use crate::rule::Rule;
    use crate::rules::MD051LinkFragments;

    fn entry(content: &str) -> FileIndex {
        crate::build_file_index_only(
            content,
            &[Box::new(MD051LinkFragments::new())],
            MarkdownFlavor::Quarto,
            None,
        )
    }

    fn unresolved(index: &WorkspaceIndex, path: &Path, content: &str) -> Vec<LintWarning> {
        let ctx = LintContext::new(content, MarkdownFlavor::Quarto, None);
        let mut warnings = MD051LinkFragments::new().check(&ctx).unwrap();
        index.resolve_quarto_fragments(path, index.get_file(path).unwrap(), &mut warnings);
        warnings
    }

    #[test]
    fn only_standalone_includes_expand_as_markdown() {
        for text in [
            "---\ntitle: |\n\n  {{< include _a.qmd >}}\n\n---",
            "~~~r\n\n{{< include _a.qmd >}}\n\n~~~",
            "    {{< include _a.qmd >}}",
            "<!--\n\n{{< include _a.qmd >}}\n\n-->",
            "{{< example >}}\n\n{{< include _a.qmd >}}\n\n{{< /example >}}",
            "{{< outer \"{{< include _a.qmd >}}\" >}}",
            "{{{< include _a.qmd >}}}",
            "{{% include _a.qmd %}}",
            "{{< include _a.qmd %}}",
            "- {{< include _a.qmd >}}",
            "text {{< include _a.qmd >}}",
            "{{< include _a.qmd >}} text",
            "paragraph\n{{< include _a.qmd >}}",
            "{{< include _a.qmd >}}\nparagraph",
            "{{< include _a.qmd >}}\n{{< include _b.qmd >}}\nparagraph",
            "{{< include _a.qmd extra >}}",
        ] {
            assert!(entry(text).quarto_includes().is_empty(), "{text:?}");
        }
        let source = "{{< include \"one file.qmd\" >}}\r\n\r\n{{< include _b.qmd >}}\r\n{{< include _c.qmd >}}";
        assert_eq!(
            includes(&LintContext::new(source, MarkdownFlavor::Quarto, None)),
            [(1, "one file.qmd".into()), (3, "_b.qmd".into()), (4, "_c.qmd".into())]
        );
    }

    #[test]
    fn a_shared_partial_sees_both_documents_without_joining_them() {
        let mut index = WorkspaceIndex::new();
        let shared = Path::new("shared.qmd");
        let left = Path::new("left/main.qmd");
        let right = Path::new("right/main.qmd");
        index.update_file(left, entry("# Left\n\n{{< include ../shared.qmd >}}\n"));
        index.update_file(right, entry("# Right\n\n{{< include ../shared.qmd >}}\n"));
        index.update_file(shared, entry("{{< include _local.qmd >}}\n"));
        index.update_file(Path::new("left/_local.qmd"), entry("# A\n"));
        index.update_file(Path::new("right/_local.qmd"), entry("# B\n"));

        let peers = |path: &'static Path| index.quarto_peers(path).collect::<HashSet<_>>();
        let a = Path::new("left/_local.qmd");
        let b = Path::new("right/_local.qmd");
        assert_eq!(peers(shared), HashSet::from([left, right, a, b]));
        assert_eq!(peers(left), HashSet::from([shared, a]));
        assert_eq!(peers(b), HashSet::from([shared, right]));
    }

    #[test]
    fn a_provisional_nested_path_does_not_hide_an_independent_document() {
        let mut index = WorkspaceIndex::new();
        for (path, content) in [
            ("talk/main.qmd", "{{< include parts/one.qmd >}}"),
            ("talk/parts/one.qmd", "{{< include ../shared/two.qmd >}}"),
            ("shared/two.qmd", "{{< include next.qmd >}}"),
            ("talk/next.qmd", "# Included"),
            ("shared/next.qmd", "{{< include last.qmd >}}"),
            ("shared/last.qmd", "# Independent"),
        ] {
            index.update_file(Path::new(path), entry(content));
        }
        let last = Path::new("shared/last.qmd");
        assert_eq!(index.get_dependents(last), [Path::new("shared/next.qmd")]);
        assert_eq!(index.get_dependents(Path::new("talk/next.qmd")).len(), 3);
    }

    #[test]
    fn cycles_terminate_and_membership_tracks_inserts_edits_and_removals() {
        let mut index = WorkspaceIndex::new();
        let a = Path::new("a.qmd");
        let b = Path::new("b.qmd");
        let c = Path::new("c.qmd");
        let from_a = entry("{{< include b.qmd >}}\n");
        let from_b = entry("{{< include a.qmd >}}\n\n{{< include c.qmd >}}\n");
        assert!(from_a.extracted_data_differs(&from_b));
        index.update_file(a, from_a);
        index.update_file(b, from_b);
        assert_eq!(index.get_dependents(a), [b]);
        index.update_file(c, entry("# Target\n"));
        assert_eq!(index.quarto_peers(c).collect::<HashSet<_>>(), HashSet::from([a, b]));
        index.update_file(b, entry("{{< include a.qmd >}}\n"));
        assert!(index.get_dependents(c).is_empty());
        index.remove_file(a);
        assert!(index.get_dependents(b).is_empty());
    }

    #[test]
    fn duplicate_ids_respect_explicit_ids_in_document_order() {
        let mut index = WorkspaceIndex::new();
        let path = Path::new("main.qmd");
        let main = r#"# Start {#alpha}

## Reserved {#beta-1}

{{< include _part.qmd >}}

## Late {#gamma}

## Title

## API 1.0

[A](#alpha-1) [B](#beta-2) [C](#gamma-1) [D](#title-1) [API](#api-1%2E0-1) [Bad](#beta-3)
"#;
        let part = "## Alpha\n\n## Beta\n\n## Beta\n\n## Gamma\n\n## Title {#custom}\n\n## API 1.0\n";
        index.update_file(path, entry(main));
        index.update_file(Path::new("_part.qmd"), entry(part));
        let warnings = unresolved(&index, path, main);
        let missing: Vec<_> = warnings.iter().map(|w| w.message.as_str()).collect();
        assert_eq!(missing.len(), 3, "{missing:?}");
        assert!(missing[0].contains("'#gamma-1'"));
        assert!(missing[1].contains("'#title-1'"));
        assert!(missing[2].contains("'#beta-3'"));
    }

    #[test]
    fn duplicate_ids_include_formatted_headings_and_pandoc_fallbacks() {
        let mut index = WorkspaceIndex::new();
        let path = Path::new("main.qmd");
        let main = "{{< include a.qmd >}}\n\n{{< include b.qmd >}}\n\n[Notes](#notes-1) [API](#api-1.0-1) [Text](#text-1) [Third](#section-2) [Fourth](#section-3) [Missing](#section-4)\n";
        index.update_file(path, entry(main));
        index.update_file(
            Path::new("a.qmd"),
            entry("## 2024 Notes\n\n## API 1.0\n\n## [Text](https://example.org)\n\n## !!!\n\n## 2026\n"),
        );
        index.update_file(
            Path::new("b.qmd"),
            entry("## **Notes**\n\nAPI 1.0\n-------\n\n## Text\n\n## ???\n\n## 2027\n"),
        );
        let warnings = unresolved(&index, path, main);
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert!(warnings[0].message.contains("'#section-4'"));
    }

    #[test]
    fn duplicate_ids_use_the_current_buffer_even_before_the_editor_reindexes_it() {
        let mut index = WorkspaceIndex::new();
        let part = Path::new("_part.qmd");
        let main = Path::new("slides.qmd");
        let saved = "# Results\n\n[See](#results-1)\n";
        let edited = "# Changed\n\n[See](#results-1)\n";
        index.update_file(main, entry("# Results\n\n{{< include _part.qmd >}}\n"));
        index.update_file(part, entry(saved));
        for (content, expected) in [(edited, 1), (saved, 0)] {
            let ctx = LintContext::new(content, MarkdownFlavor::Quarto, None);
            let mut warnings = MD051LinkFragments::new().check(&ctx).unwrap();
            index.resolve_quarto_fragments(part, &entry(content), &mut warnings);
            assert_eq!(warnings.len(), expected, "{warnings:?}");
        }
    }

    #[test]
    fn duplicate_ids_do_not_count_two_explicit_headings_in_a_peer() {
        let mut index = WorkspaceIndex::new();
        let path = Path::new("main.qmd");
        let main = "{{< include _part.qmd >}}\n\n[A](#one) [B](#two) [Missing](#results-1) [HTML](#item-1)\n";
        index.update_file(path, entry(main));
        index.update_file(
            Path::new("_part.qmd"),
            entry("## Results {#one}\n\n## Results {#two}\n\n<a id=\"item-1\"></a>\n"),
        );
        let warnings = unresolved(&index, path, main);
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert!(warnings[0].message.contains("'#results-1'"));
    }

    #[test]
    fn duplicate_ids_use_quarto_heading_text_and_inline_ids() {
        let mut index = WorkspaceIndex::new();
        let path = Path::new("slides.qmd");
        let main = r#"{{< include a.qmd >}}

{{< include b.qmd >}}

[Part](#results---part-2) [Dash](#before---after-1) [Smart](#a-b-1) [Dots](#wait-1)
[Span](#new-api-1) [ID](#seção) [Dot](#sec.one) [Intro](#intro-1)
[Wrong](#before--after-1) [Explicit](#named-1) [Prose](#prose-1)
"#;
        index.update_file(path, entry(main));
        index.update_file(
            Path::new("a.qmd"),
            entry("## Results - Part 2\n\n## Before - After\n\n## A -- B\n\n## Wait...\n\n## [New]{.mark} API\n\n## Named {#seção}\n\n## Named {#sec.one}\n\n## Intro\n{#other}\n\nText\n## Prose\n"),
        );
        index.update_file(
            Path::new("b.qmd"),
            entry("## Before - After\n\n## A -- B\n\n## Wait...\n\n## New API\n\n## Intro\n\n## Prose\n"),
        );
        let warnings = unresolved(&index, path, main);
        let missing: Vec<_> = warnings.iter().map(|w| w.message.as_str()).collect();
        assert_eq!(missing.len(), 3, "{missing:?}");
        assert!(missing[0].contains("'#before--after-1'"));
        assert!(missing[1].contains("'#named-1'"));
        assert!(missing[2].contains("'#prose-1'"));
    }

    #[test]
    fn duplicate_ids_follow_quarto_paragraph_boundaries() {
        let mut index = WorkspaceIndex::new();
        let path = Path::new("slides.qmd");
        let main = r#"{{< include _part.qmd >}}

## After setext

## After table

## After definition

## Earlier Words

[Title](#after-setext-1) [Table](#after-table-1) [Ref](#after-definition-1) [Prose](#earlier-words-1)
"#;
        index.update_file(path, entry(main));
        index.update_file(
            Path::new("_part.qmd"),
            entry(
                r#"Setext
======
## After setext

| A | B |
|---|---|
| 1 | 2 |
## After table

[ref]: https://example.org
## After definition

Earlier
Words
---
"#,
            ),
        );
        let warnings = unresolved(&index, path, main);
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert!(warnings[0].message.contains("'#earlier-words-1'"));
    }

    #[test]
    fn duplicate_ids_ignore_inline_attributes_and_notes_but_preserve_code() {
        let mut index = WorkspaceIndex::new();
        let path = Path::new("slides.qmd");
        let main = r#"{{< include _part.qmd >}}

## Results

## x Usage

## Click Here

## A text.class Code

[Image](#results-1) [Note](#results-2) [Code](#x-usage-1) [Link](#click-here-1)
[Literal](#a-text.class-code-1) [Named](#sec-named) [No ID](#meta-title-format)
"#;
        index.update_file(path, entry(main));
        index.update_file(
            Path::new("_part.qmd"),
            entry(
                r#"## ![](logo.png){width=50px} Results

## Results^[A note]

## `x`{.r} Usage

## [Click](https://example.org){.button} Here

## A `[text]{.class}` Code

## {{< meta title >}} Format

## {{< meta title >}} Named {#sec-named}
"#,
            ),
        );
        let warnings = unresolved(&index, path, main);
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert!(warnings[0].message.contains("'#meta-title-format'"));
    }

    #[test]
    fn a_standalone_attribute_does_not_name_a_quarto_heading() {
        let mut index = WorkspaceIndex::new();
        let path = Path::new("slides.qmd");
        let main = "{{< include _part.qmd >}}\n\n[Intro](#intro-1) [Name](#seção.1) [Other](#other) \
                    [Quote](#quote) [Missing](#specific) [Missing](#quoted-id)\n";
        index.update_file(path, entry(main));
        index.update_file(
            Path::new("_part.qmd"),
            entry(
                "## Intro\n{#specific}\n\n## Intro\n\n## Named {#Seção.1}\n\n\
                 > > ## Quote\n> > {#quoted-id}\n\n> > [Span]{#other}\n",
            ),
        );
        let warnings = unresolved(&index, path, main);
        assert_eq!(warnings.len(), 2, "{warnings:?}");
        assert!(warnings[0].message.contains("'#specific'"));
        assert!(warnings[1].message.contains("'#quoted-id'"));
    }

    #[test]
    fn moving_an_id_off_a_plain_heading_changes_only_the_assembled_anchors() {
        let main = Path::new("main.qmd");
        let part = Path::new("_part.md");
        let source = "{{< include _part.md >}}\n\n[Intro](#intro) [Span](#specific)\n";
        let plain = |text: &str| {
            crate::build_file_index_only(
                text,
                &[Box::new(MD051LinkFragments::new())],
                MarkdownFlavor::Standard,
                None,
            )
        };
        // The span keeps the same attribute in the generic index on both sides of the edit.
        let inline = plain("## Intro {#specific}\n\n[Label]{#specific}\n");
        let separate = plain("## Intro\n{#specific}\n\n[Label]{#specific}\n");
        assert_eq!(inline.headings, separate.headings);
        assert!(inline.extracted_data_differs(&separate));

        let mut index = WorkspaceIndex::new();
        index.update_file(main, entry(source));
        index.update_file(part, inline);
        let warnings = unresolved(&index, main, source);
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert!(warnings[0].message.contains("'#intro'"));

        index.update_file(part, separate);
        assert!(unresolved(&index, main, source).is_empty());
    }

    #[test]
    fn moving_headings_and_includes_together_does_not_rebuild_the_graph() {
        let mut index = WorkspaceIndex::new();
        let path = Path::new("slides.qmd");
        let source = "# Results\n\n{{< include _part.qmd >}}\n";
        index.update_file(path, entry(source));
        index.update_file(Path::new("_part.qmd"), entry("## Results\n"));
        let before = index.quarto_graph().clone();
        index.update_file(path, entry(&format!("Some prose.\n\n{source}")));
        assert!(Arc::ptr_eq(&before, index.quarto_graph()));
    }

    #[test]
    fn duplicate_ids_count_repeated_subtrees_without_expanding_them() {
        let mut index = WorkspaceIndex::new();
        let main = Path::new("0.qmd");
        for i in 0..70 {
            let tag = format!("{{{{< include {}.qmd >}}}}", i + 1);
            index.update_file(Path::new(&format!("{i}.qmd")), entry(&format!("{tag}\n\n{tag}\n")));
        }
        index.update_file(Path::new("70.qmd"), entry("# Echo\n"));
        let graph = index.quarto_graph();
        let doc = graph.documents_for(main).next().unwrap();
        assert!(doc.ids.contains("echo-1000"));
        assert!(!doc.ids.contains("echo-01"));
        assert!(!doc.ids.contains("echo-0"));
    }

    #[test]
    fn duplicate_ids_count_nested_occurrences_without_leaking_to_another_main() {
        let mut index = WorkspaceIndex::new();
        let left = Path::new("left.qmd");
        let right = Path::new("right.qmd");
        let shared = Path::new("_common.qmd");
        let links = "[Second](#echo-1) [Third](#echo-2) [Missing](#echo-3)\n";
        let twice = format!("{{{{< include _twice.qmd >}}}}\n\n{{{{< include _common.qmd >}}}}\n\n{links}");
        let once = format!("{{{{< include _common.qmd >}}}}\n\n{links}");
        let common = format!("# Echo\n\n{links}");
        index.update_file(left, entry(&twice));
        index.update_file(right, entry(&once));
        index.update_file(shared, entry(&common));
        index.update_file(
            Path::new("_twice.qmd"),
            entry("{{< include _common.qmd >}}\n\n{{< include _common.qmd >}}\n"),
        );
        for (path, text, count) in [(left, twice, 1), (right, once, 3), (shared, common, 1)] {
            let warnings = unresolved(&index, path, &text);
            assert_eq!(warnings.len(), count, "{path:?}: {warnings:?}");
            assert!(warnings.last().unwrap().message.contains("'#echo-3'"));
        }
    }

    #[test]
    fn a_quarto_fragment_keeps_its_own_case_policy_range_and_hint() {
        let mut index = WorkspaceIndex::new();
        let source = Path::new("part.qmd");
        index.update_file(
            Path::new("main.qmd"),
            entry("# Title {#Case}\n\n## API 1.0\n\n<a id=\"HTML\"></a>\n\nText {#attr}\n\n{{< include part.qmd >}}\n"),
        );
        let text = "---\nanchor: '#Case'\n---\n\n# Summary\n\n[ok](#%43ase) [wrong](#case) [html](#HTML) [missing](#sumary)\n\n[API](#api-1%2E0)\n\n[ref]: #attr\n\n<!-- [help](#HTML) -->\n";
        let rule = MD051LinkFragments::from_config_struct(crate::rules::md051_link_fragments::MD051Config {
            ignore_case: false,
            html_comments: true,
            check_frontmatter: true,
            ..Default::default()
        });
        let ctx = LintContext::new(text, MarkdownFlavor::Quarto, None);
        let mut file = FileIndex::new();
        rule.contribute_to_index(&ctx, &mut file);
        index.update_file(source, file);
        let mut warnings = rule.check(&ctx).unwrap();
        assert_eq!(warnings.len(), 8, "each local fragment starts unresolved");
        let expected: Vec<_> = warnings
            .iter()
            .filter(|w| w.message.contains("'#case'") || w.message.contains("'#sumary'"))
            .cloned()
            .collect();
        assert_eq!(expected.len(), 2);
        index.resolve_quarto_fragments(source, index.get_file(source).unwrap(), &mut warnings);
        assert_eq!(warnings, expected);
    }
}
