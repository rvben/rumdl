//! Quarto expands every include in the context of the main document.
//! A shared partial can therefore belong to several different documents.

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
    pub(super) includes: Vec<String>,
    pub(crate) fragments: HashMap<(usize, usize), String>,
    // Additional names recognized by the local Pandoc/Quarto check.
    pandoc_slugs: HashSet<String>,
    ignore_case: bool,
}

impl QuartoFile {
    pub(crate) fn new(ctx: &LintContext, file: &FileIndex, ignore_case: bool) -> Self {
        Self {
            includes: includes(ctx),
            pandoc_slugs: ctx
                .pandoc_slugs()
                .filter(|slug| !file.lookup_anchor(slug, false))
                .map(str::to_owned)
                .collect(),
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

fn includes(ctx: &LintContext) -> Vec<String> {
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
            paths.extend(block.iter().map(|(_, path)| (*path).to_owned()));
        }
    }
    paths
}

/// Store each document once, with a membership list for each source. Joining
/// connected components would leak anchors between two mains sharing a partial.
#[derive(Debug, Default, Clone)]
pub(super) struct IncludeGraph {
    // A graph with unresolved includes is also empty, but adding a file
    // can give those includes a target.
    pub(super) has_includes: bool,
    documents: HashMap<PathBuf, HashSet<PathBuf>>,
    mains: HashMap<PathBuf, Vec<PathBuf>>,
}

impl IncludeGraph {
    pub(super) fn build(index: &WorkspaceIndex) -> Self {
        let mut sources: BTreeSet<_> = index
            .files()
            .filter_map(|(path, file)| (!file.quarto_includes().is_empty()).then_some(path))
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
                for raw in index.files[source].quarto_includes() {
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
                let mut members = HashSet::from([main]);
                let mut pending = vec![main];
                while let Some(source) = pending.pop() {
                    for raw in index.files[source].quarto_includes() {
                        if let Some(target) = resolve(base, raw)
                            && members.insert(target)
                        {
                            included.insert(target);
                            pending.push(target);
                        }
                    }
                }
                documents.push((main, members));
            }

            // Only confirmed mains claim their members. A file covered just
            // by a discarded walk is still eligible to be a main next pass.
            // At least the last walk survives, even for a rootless cycle.
            for (main, members) in documents {
                if included.contains(main) {
                    continue;
                }
                for member in &members {
                    sources.remove(member);
                }
                if members.len() > 1 {
                    for member in &members {
                        graph
                            .mains
                            .entry(member.to_path_buf())
                            .or_default()
                            .push(main.to_owned());
                    }
                    graph
                        .documents
                        .insert(main.to_owned(), members.into_iter().map(Path::to_owned).collect());
                }
            }
        }
        graph
    }

    pub(super) fn peers<'a>(&'a self, path: &'a Path) -> impl Iterator<Item = &'a Path> {
        self.mains
            .get(path)
            .into_iter()
            .flatten()
            .flat_map(|main| self.documents[main].iter().map(PathBuf::as_path))
            .filter(move |&member| member != path)
    }

    /// A new main can rebase a nested include. Its old target is in
    /// neither the old nor the new document of the file that was edited.
    #[cfg(feature = "native")]
    fn changed_members(&self, other: &Self) -> HashSet<PathBuf> {
        let mut affected = HashSet::new();
        for (before, after) in [(self, other), (other, self)] {
            for (main, members) in &before.documents {
                if after.documents.get(main) != Some(members) {
                    affected.extend(members.iter().cloned());
                }
            }
        }
        affected
    }
}

impl FileIndex {
    /// Only local links in the outer Quarto document can gain anchors.
    pub fn is_quarto_fragment(&self, warning: &LintWarning) -> bool {
        self.quarto.as_ref().is_some_and(|q| {
            warning.rule_name.as_deref() == Some("MD051") && q.fragments.contains_key(&(warning.line, warning.column))
        })
    }

    pub(crate) fn quarto_includes(&self) -> &[String] {
        self.quarto.as_ref().map_or(&[], |q| &q.includes)
    }
}

impl WorkspaceIndex {
    fn quarto_graph(&self) -> &Arc<IncludeGraph> {
        self.quarto_documents
            .get_or_init(|| Arc::new(IncludeGraph::build(self)))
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

    /// The local check has already applied exemptions, inline directives and
    /// severity. Resolve only its fragment findings, using the indexed source
    /// positions rather than interpreting the diagnostic text.
    pub fn resolve_quarto_fragments(&self, path: &Path, source: &FileIndex, warnings: &mut Vec<LintWarning>) {
        let Some(quarto) = &source.quarto else { return };
        warnings.retain(|warning| {
            if warning.rule_name.as_deref() != Some("MD051") {
                return true;
            }
            let Some(fragment) = quarto.fragments.get(&(warning.line, warning.column)) else {
                return true;
            };
            !super::fragment_matches(fragment, |candidate| {
                self.quarto_peers(path).any(|peer| {
                    let file = &self.files[peer];
                    file.lookup_anchor(candidate, quarto.ignore_case)
                        || file.quarto.as_ref().is_some_and(|q| q.pandoc_slugs.contains(candidate))
                })
            })
        });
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
        assert_eq!(entry(source).quarto_includes(), ["one file.qmd", "_b.qmd", "_c.qmd"]);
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
