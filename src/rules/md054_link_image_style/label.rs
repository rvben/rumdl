//! Label generation and CommonMark normalization for MD054 reference-style fixes.
//!
//! Reference-link labels in CommonMark are matched case-insensitively after collapsing
//! internal whitespace runs to a single space and trimming leading/trailing whitespace
//! (see CommonMark §4.7). When MD054 converts an inline link to a reference-style link,
//! it must:
//!
//! 1. Derive a candidate label slug from the link text (or URL when text is empty).
//! 2. Reuse an existing definition only when both URL and title match.
//! 3. Avoid colliding with another label generated earlier in the same fix pass.
//! 4. Leave unresolved references as literal text.
//!
//! The slug rule used here is the human-readable form documented in the MD054 issue:
//! lowercase, runs of non-alphanumeric characters replaced by `-`, leading and trailing
//! `-` trimmed. CJK and other Unicode letters are kept as alphanumeric so non-ASCII
//! text produces sensible labels rather than empty strings.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

use crate::config::MarkdownFlavor;
use crate::lint_context::{LineInfo, LintContext, fold_reference_label};

/// A label trimmed, with internal whitespace runs collapsed to a single space.
fn collapse_whitespace(label: &str) -> String {
    label.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A label's key under Python-Markdown and kramdown matching together: two labels
/// have the same key exactly when both readers match them.
///
/// - Whitespace trimmed and internal runs collapsed to a single space.
/// - Lowercased one character at a time, as kramdown lowercases, followed, where it
///   differs, by the whole label lowercased, as Python-Markdown lowercases (a
///   capital sigma at the end of a word becomes a final sigma there).
///
/// CommonMark folds case further, see `fold_reference_label`.
pub(super) fn normalize_label(label: &str) -> String {
    let collapsed = collapse_whitespace(label);
    let per_char: String = collapsed.chars().flat_map(char::to_lowercase).collect();
    let whole = collapsed.to_lowercase();
    if per_char == whole {
        per_char
    } else {
        format!("{per_char}\0{whole}")
    }
}

/// A label's key under Python-Markdown or kramdown matching: two labels that either
/// reader matches have the same key. It is the label lowercased one character at a
/// time with the final sigma read as a sigma, whitespace collapsed as in
/// `normalize_label`.
pub(super) fn label_collision_key(label: &str) -> String {
    collapse_whitespace(label)
        .chars()
        .flat_map(char::to_lowercase)
        .map(|c| if c == '\u{3C2}' { '\u{3C3}' } else { c })
        .collect()
}

/// Build a slug suitable for use as a reference label.
///
/// `text` is typically a link's display text. The result is lowercased, with runs
/// of non-alphanumeric characters collapsed to a single `-`, and trimmed of `-`.
/// Returns an empty string when the input collapses to nothing — callers should
/// treat that as a signal to fall back to a different source (e.g. the URL).
pub(super) fn slugify(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut prev_dash = true; // skip leading dashes
    for ch in text.chars() {
        if ch.is_alphanumeric() {
            for lower in ch.to_lowercase() {
                out.push(lower);
            }
            prev_dash = false;
        } else if !prev_dash {
            out.push('-');
            prev_dash = true;
        }
    }
    if out.ends_with('-') {
        out.pop();
    }
    out
}

/// Outcome of a label lookup: either a fresh label that the caller must define,
/// or an existing one that already has a reference definition.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct LabelChoice {
    pub label: String,
    /// True iff the label belongs to a definition that doesn't yet exist —
    /// the caller must emit `[label]: url ...` for it.
    pub is_new: bool,
}

/// Composite key for label reuse: a `(url, title)` pair. Two links to the same
/// URL but with *different* titles must produce distinct reference definitions
/// — one shared ref def could only carry one title, silently dropping the
/// other. Treating the title as part of the identity preserves both.
type DefKey = (String, Option<String>);

/// Resolved-target metadata for an existing label, kept on `by_label` so we can
/// distinguish "same URL, same title" (safe reuse) from "same label, different
/// destination" (collision).
#[derive(Debug, Clone)]
struct ExistingTarget {
    url: String,
    title: Option<String>,
    /// The label lowercased, which must match too for a reuse unless the flavor
    /// folds case fully: Python-Markdown and kramdown tell apart labels that fold
    /// to the same CommonMark key.
    lowercased: String,
    /// A ref def for this label was emitted earlier in this fix pass, as
    /// opposed to coming from a definition already in the document. CommonMark
    /// §4.7 matches labels case-insensitively, so a later caller whose label
    /// text differs only by case already resolves to that def.
    def_emitted: bool,
}

impl ExistingTarget {
    fn resolves_to(&self, label: &str, url: &str, title: Option<&str>, folds_case: bool) -> bool {
        self.url == url && self.title.as_deref() == title && (folds_case || self.lowercased == normalize_label(label))
    }
}

/// Tracks already-used reference labels and assigns new ones, sharing labels for
/// duplicate `(url, title)` destinations and disambiguating slug collisions
/// with `-2`, `-3`, ... suffixes.
pub(super) struct LabelGenerator {
    /// Map from a label's CommonMark key, case folded, to its resolved
    /// destination. A collision under any flavor's matching is one here.
    /// A reserved label with no reusable destination maps to `None`.
    by_label: HashMap<String, Option<ExistingTarget>>,
    /// Only conversions that can emit a definition need the unresolved labels.
    unresolved_reserved: bool,
    /// Map from `(url, title)` to the label assigned to it. Two distinct
    /// destinations always get distinct labels, even when the URL matches.
    by_def: HashMap<DefKey, String>,
    /// `(url, title)` pairs that came from existing reference definitions in
    /// the document. Reuses of these do NOT need a new ref def emitted.
    existing_defs: HashSet<DefKey>,
    /// The entries inserted since `begin`, which `roll_back` removes.
    inserted: Vec<Inserted>,
    /// Whether the flavor folds the case of a label fully, as CommonMark does.
    folds_case: bool,
}

/// An entry a conversion added to a `LabelGenerator`.
enum Inserted {
    Label(String),
    Def(DefKey),
}

impl LabelGenerator {
    /// Seed the generator with the document's existing reference definitions.
    ///
    /// Each item is `(label, url, title, can_reuse)`. Template definitions reserve
    /// their label but cannot supply a rendered Markdown destination.
    /// CommonMark says the first definition
    /// for a label wins; later definitions with the same normalized label are
    /// shadowed and won't actually resolve, so they're skipped here too — adding
    /// them to `by_def` would cause us to reuse a label that doesn't actually
    /// resolve to the requested destination.
    pub(super) fn from_existing<I, L, U, T>(existing: I) -> Self
    where
        I: IntoIterator<Item = (L, U, Option<T>, bool)>,
        L: AsRef<str>,
        U: AsRef<str>,
        T: AsRef<str>,
    {
        let mut by_label = HashMap::new();
        let mut by_def: HashMap<DefKey, String> = HashMap::new();
        let mut existing_defs: HashSet<DefKey> = HashSet::new();
        for (label, url, title, can_reuse) in existing {
            let label = label.as_ref();
            let normalized = fold_reference_label(label);
            // CommonMark §4.7: first definition wins. Skip shadowed ones —
            // their label doesn't actually resolve, so we must NOT add them
            // to `by_def` either, otherwise we'd suggest reusing a label
            // that points elsewhere.
            by_label.entry(normalized).or_insert_with(|| {
                if !can_reuse {
                    return None;
                }
                let url = url.as_ref().to_string();
                let title = title.as_ref().map(|t| t.as_ref().to_string());
                let key: DefKey = (url.clone(), title.clone());
                by_def.entry(key.clone()).or_insert_with(|| label.to_string());
                existing_defs.insert(key);
                Some(ExistingTarget {
                    url,
                    title,
                    lowercased: normalize_label(label),
                    def_emitted: false,
                })
            });
        }
        Self {
            by_label,
            unresolved_reserved: false,
            by_def,
            existing_defs,
            inserted: Vec::new(),
            folds_case: false,
        }
    }

    /// Keep a new definition from making literal brackets resolve. An existing
    /// definition still owns its label and can be reused without adding one.
    pub(super) fn reserve_unresolved(&mut self, ctx: &LintContext) {
        use pulldown_cmark::{BrokenLink, Options, Parser};

        if self.unresolved_reserved {
            return;
        }
        self.unresolved_reserved = true;
        let mut reserve = |label: &str| {
            self.by_label.entry(fold_reference_label(label)).or_insert(None);
        };
        let Some(start) = ctx.line_start_byte(ctx.front_matter_end_line() + 1) else {
            return;
        };
        // Use the parser's candidates. The regex fallback can also find
        // reference-shaped strings inside destinations and titles.
        for link in ctx.broken_links() {
            if link.span.start >= start {
                reserve(&link.reference);
            }
        }

        // Plain CommonMark can see a shortcut inside math or a wiki link.
        // Returning None keeps the original parse intact while collecting labels.
        let body = reference_body(ctx, start);
        let body = crate::utils::parser_options::closing_fence_view(&body, Options::empty());
        let parser = Parser::new_with_broken_link_callback(
            &body,
            Options::empty(),
            Some(|link: BrokenLink<'_>| {
                if !ctx.is_inside_mdx_code(start + link.span.start) {
                    reserve(&link.reference);
                }
                None
            }),
        );
        for _ in parser {}
    }

    /// Match labels as CommonMark does, folding case fully, rather than as both
    /// Python-Markdown and kramdown do.
    pub(super) fn folding_case(mut self, folds_case: bool) -> Self {
        self.folds_case = folds_case;
        self
    }

    /// Whether the flavor's reader matches the two labels.
    pub(super) fn labels_match(&self, a: &str, b: &str) -> bool {
        if self.folds_case {
            fold_reference_label(a) == fold_reference_label(b)
        } else {
            normalize_label(a) == normalize_label(b)
        }
    }

    /// Start a conversion attempt that `roll_back` can undo.
    pub(super) fn begin(&mut self) {
        self.inserted.clear();
    }

    /// Undo the labels and destinations taken since `begin`, for a conversion
    /// that is not written after all. Entries an earlier conversion or an
    /// existing definition made stay, as the attempt only reused them.
    pub(super) fn roll_back(&mut self) {
        for entry in self.inserted.drain(..) {
            match entry {
                Inserted::Label(key) => {
                    self.by_label.remove(&key);
                }
                Inserted::Def(key) => {
                    self.by_def.remove(&key);
                }
            }
        }
    }

    fn insert_label(&mut self, normalized: String, target: ExistingTarget) {
        self.inserted.push(Inserted::Label(normalized.clone()));
        self.by_label.insert(normalized, Some(target));
    }

    fn insert_def(&mut self, key: DefKey, label: &str) {
        if let std::collections::hash_map::Entry::Vacant(entry) = self.by_def.entry(key) {
            self.inserted.push(Inserted::Def(entry.key().clone()));
            entry.insert(label.to_string());
        }
    }

    /// Reserve `label` *exactly* (no `-N` suffixing) for `(url, title)`.
    ///
    /// Returns `None` when the normalized label is reserved by literal text, template code or
    /// already taken by a *different* destination. The caller cannot safely use
    /// this label, since
    /// collapsed/shortcut references can't be disambiguated with a suffix
    /// without changing the link's visible text.
    ///
    /// Returns `Some(LabelChoice)` when the label is free or already maps to the
    /// same destination. `is_new` is `true` when the caller must emit a fresh
    /// ref def.
    pub(super) fn reserve_exact(&mut self, label: &str, url: &str, title: Option<&str>) -> Option<LabelChoice> {
        let normalized = fold_reference_label(label);
        let key: DefKey = (url.to_string(), title.map(str::to_string));
        match self.by_label.get(&normalized) {
            Some(Some(existing)) if existing.resolves_to(label, url, title, self.folds_case) => {
                // Only CommonMark-style readers fold the by_label key exactly as
                // they match labels; others can tell apart differently written
                // labels that share the key, so keep emitting a def there.
                let is_new = !self.existing_defs.contains(&key) && !(self.folds_case && existing.def_emitted);
                self.insert_def(key, label);
                Some(LabelChoice {
                    label: label.to_string(),
                    is_new,
                })
            }
            Some(_) => None,
            None => {
                self.insert_label(
                    normalized,
                    ExistingTarget {
                        url: url.to_string(),
                        title: title.map(str::to_string),
                        lowercased: normalize_label(label),
                        def_emitted: true,
                    },
                );
                self.insert_def(key, label);
                Some(LabelChoice {
                    label: label.to_string(),
                    is_new: true,
                })
            }
        }
    }

    /// Get the label to use for `(text, url, title)`.
    ///
    /// - If a label is already assigned to this `(url, title)` pair (from
    ///   existing refs or earlier in this pass), reuse it. `is_new` is `false`
    ///   when that label came from a pre-existing reference definition in the
    ///   document.
    /// - Otherwise, slugify `text` (falling back to `url` if the slug is empty),
    ///   then suffix `-2`, `-3`, ... until the candidate doesn't collide with a
    ///   different destination. `is_new` is `true` for the freshly-assigned
    ///   label.
    pub(super) fn label_for(&mut self, text: &str, url: &str, title: Option<&str>) -> LabelChoice {
        let key: DefKey = (url.to_string(), title.map(str::to_string));
        if let Some(existing) = self.by_def.get(&key) {
            let is_new = !self.existing_defs.contains(&key);
            return LabelChoice {
                label: existing.clone(),
                is_new,
            };
        }

        let mut base = slugify(text);
        if base.is_empty() {
            base = slugify(url);
        }
        if base.is_empty() {
            base = "ref".to_string();
        }

        let mut candidate = base.clone();
        let mut suffix = 2u32;
        loop {
            let normalized = fold_reference_label(&candidate);
            match self.by_label.get(&normalized) {
                Some(Some(existing)) if existing.resolves_to(&candidate, url, title, self.folds_case) => {
                    // Same destination — collapse onto the existing label. If
                    // the label came from a pre-existing definition, no new ref
                    // def is needed.
                    let is_new = !self.existing_defs.contains(&key);
                    self.insert_def(key, &candidate);
                    return LabelChoice {
                        label: candidate,
                        is_new,
                    };
                }
                Some(_) => {
                    candidate = format!("{base}-{suffix}");
                    suffix += 1;
                }
                None => {
                    self.insert_label(
                        normalized,
                        ExistingTarget {
                            url: url.to_string(),
                            title: title.map(str::to_string),
                            lowercased: normalize_label(&candidate),
                            def_emitted: true,
                        },
                    );
                    self.insert_def(key, &candidate);
                    return LabelChoice {
                        label: candidate,
                        is_new: true,
                    };
                }
            }
        }
    }
}

/// Expose Markdown that CommonMark would treat as raw HTML or indented code.
fn reference_body<'a>(ctx: &LintContext<'a>, start: usize) -> Cow<'a, str> {
    let body = &ctx.content[start..];
    if ctx.flavor == MarkdownFlavor::MkDocs && ctx.lines.iter().any(LineInfo::in_mkdocs_container) {
        let mut source = String::with_capacity(body.len());
        for line in &ctx.lines[ctx.front_matter_end_line()..] {
            let mut text = line.content(ctx.content);
            if line.in_mkdocs_container() && !line.in_code_block {
                text = text.trim_start();
                // Keep the tag inline so its children remain visible.
                if line.in_mkdocs_html_markdown && text.starts_with('<') {
                    source.push('X');
                }
            }
            source.push_str(text);
            source.push('\n');
        }
        return Cow::Owned(source);
    }
    if !ctx.has_mdx_parse() {
        return Cow::Borrowed(body);
    }
    // Hide JSX tags and expressions, preserving offsets for MDX code checks.
    let mut bytes = body.as_bytes().to_vec();
    // MDX has no indented code blocks. Mask the first space or tab so
    // CommonMark reads even deeply indented child text as prose.
    let indents = ctx
        .lines
        .iter()
        .filter(|line| line.visual_indent >= 4 && !line.is_blank && !line.in_code_block)
        .map(|line| (line.byte_offset, line.byte_offset + 1));
    for (from, to) in ctx.mdx_code_ranges().chain(indents) {
        for byte in &mut bytes[from.saturating_sub(start)..to.saturating_sub(start)] {
            if !matches!(*byte, b'\n' | b'\r') {
                *byte = b'X';
            }
        }
    }
    Cow::Owned(String::from_utf8(bytes).expect("ASCII masking preserves UTF-8"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slugify_basic() {
        assert_eq!(slugify("Hello World"), "hello-world");
        assert_eq!(slugify("documentation"), "documentation");
        assert_eq!(slugify("API Reference Guide"), "api-reference-guide");
    }

    #[test]
    fn slugify_punctuation_collapses_to_dash() {
        assert_eq!(slugify("foo!bar"), "foo-bar");
        assert_eq!(slugify("a.b.c"), "a-b-c");
        assert_eq!(slugify("!!!hello!!!"), "hello");
    }

    #[test]
    fn slugify_unicode_kept_as_alphanumeric() {
        assert_eq!(slugify("café"), "café");
        assert_eq!(slugify("日本語"), "日本語");
        assert_eq!(slugify("hello 日本"), "hello-日本");
    }

    #[test]
    fn slugify_empty_for_punctuation_only() {
        assert_eq!(slugify(""), "");
        assert_eq!(slugify("!!!"), "");
        assert_eq!(slugify("---"), "");
    }

    #[test]
    fn normalize_label_case_and_whitespace() {
        assert_eq!(normalize_label("Hello   World"), "hello world");
        assert_eq!(normalize_label("\tfoo\nbar  "), "foo bar");
        assert_eq!(normalize_label("ALREADY-LOW"), "already-low");
    }

    #[test]
    fn labels_match_only_when_both_readers_match_them() {
        // kramdown lowercases `ΟΣ` to `οσ`, Python-Markdown to `ος`.
        assert_eq!(normalize_label("\u{3BF}\u{3C3}"), normalize_label("\u{3BF}\u{3C3}"));
        assert_ne!(normalize_label("\u{39F}\u{3A3}"), normalize_label("\u{3BF}\u{3C3}"));
        assert_ne!(normalize_label("\u{39F}\u{3A3}"), normalize_label("\u{3BF}\u{3C2}"));
        assert_eq!(
            normalize_label("  \u{39F}\u{3A3}\n x"),
            normalize_label("\u{39F}\u{3A3} X")
        );
        // Either reader matching them is a collision.
        for label in ["\u{39F}\u{3A3}", "\u{3BF}\u{3C2}", "\u{3BF}\u{3C3}"] {
            assert_eq!(label_collision_key(label), "\u{3BF}\u{3C3}", "{label:?}");
        }
        assert_eq!(label_collision_key("  A\t B "), "a b");
    }

    fn no_existing() -> LabelGenerator {
        LabelGenerator::from_existing(std::iter::empty::<(&str, &str, Option<&str>, bool)>())
    }

    fn with_existing(defs: Vec<(&str, &str, Option<&str>)>) -> LabelGenerator {
        LabelGenerator::from_existing(defs.into_iter().map(|(label, url, title)| (label, url, title, true)))
    }

    #[test]
    fn generator_matches_labels_by_case_folding_and_reuses_only_a_lowercase_match() {
        // CommonMark folds `STRASSE` and `straße` to one label, Python-Markdown
        // and kramdown tell them apart: the label is taken but not reused.
        let mut generator = with_existing(vec![("stra\u{df}e", "/p", None)]);
        assert_eq!(generator.reserve_exact("STRASSE", "/p", None), None);
        assert_eq!(generator.label_for("strasse", "/q", None).label, "strasse-2");
        assert_eq!(
            generator.reserve_exact("STRA\u{1e9e}E", "/p", None),
            Some(LabelChoice {
                label: "STRA\u{1e9e}E".to_string(),
                is_new: false
            })
        );
        let mut generator = with_existing(vec![("STRASSE", "/p", None)]);
        assert_eq!(generator.label_for("stra\u{df}e", "/q", None).label, "stra\u{df}e-2");
        // A label rolled back is free again under the key it was taken by.
        let mut generator = no_existing();
        generator.begin();
        assert_eq!(generator.label_for("stra\u{df}e", "/a", None).label, "stra\u{df}e");
        generator.roll_back();
        assert!(
            generator
                .reserve_exact("stra\u{df}e", "/b", None)
                .is_some_and(|choice| choice.is_new)
        );
    }

    #[test]
    fn generator_reuses_label_for_same_url_and_title() {
        let mut g = no_existing();
        let l1 = g.label_for("docs", "https://example.com/x", None);
        let l2 = g.label_for("documentation", "https://example.com/x", None);
        assert_eq!(l1.label, l2.label);
        // First call assigns a new label; second call reuses an in-pass label,
        // which is still considered "new" because no pre-existing ref def covers it.
        assert!(l1.is_new);
        assert!(l2.is_new);
    }

    #[test]
    fn generator_disambiguates_same_url_different_titles() {
        // Same URL but different titles must produce distinct labels and
        // distinct ref defs — sharing a single def would silently drop one
        // of the titles.
        let mut g = no_existing();
        let a = g.label_for("first", "https://example.com", Some("Title A"));
        let b = g.label_for("second", "https://example.com", Some("Title B"));
        assert_ne!(a.label, b.label, "different titles must get different labels");
        assert!(a.is_new);
        assert!(b.is_new);
        // A third call with a third title gets yet another label.
        let c = g.label_for("third", "https://example.com", Some("Title C"));
        assert_ne!(c.label, a.label);
        assert_ne!(c.label, b.label);
    }

    #[test]
    fn generator_treats_no_title_distinctly_from_empty_or_present_title() {
        let mut g = no_existing();
        let with_title = g.label_for("a", "https://example.com", Some("T"));
        let without_title = g.label_for("a", "https://example.com", None);
        assert_ne!(
            with_title.label, without_title.label,
            "presence vs absence of title must produce distinct labels"
        );
    }

    #[test]
    fn generator_disambiguates_collision() {
        let mut g = no_existing();
        let a = g.label_for("docs", "https://a.example.com", None);
        let b = g.label_for("docs", "https://b.example.com", None);
        assert_eq!(a.label, "docs");
        assert_eq!(b.label, "docs-2");
        let c = g.label_for("docs", "https://c.example.com", None);
        assert_eq!(c.label, "docs-3");
    }

    #[test]
    fn generator_respects_existing_labels() {
        let mut g = with_existing(vec![("docs", "https://existing.com/docs", None)]);
        // Same URL/title → reuse existing label, and signal that no new ref def is needed.
        let same = g.label_for("documentation", "https://existing.com/docs", None);
        assert_eq!(same.label, "docs");
        assert!(!same.is_new, "reusing pre-existing ref def must report is_new=false");
        // Different URL → must avoid the slug "docs"; this one IS new.
        let diff = g.label_for("docs", "https://other.com/docs", None);
        assert_eq!(diff.label, "docs-2");
        assert!(diff.is_new);
    }

    #[test]
    fn generator_falls_back_to_url_when_text_empty() {
        let mut g = no_existing();
        let choice = g.label_for("", "https://example.com/page", None);
        assert_eq!(choice.label, "https-example-com-page");
        assert!(choice.is_new);
    }

    #[test]
    fn generator_falls_back_to_ref_when_both_empty() {
        let mut g = no_existing();
        let first = g.label_for("", "", None);
        assert_eq!(first.label, "ref");
        assert!(first.is_new);
        let again = g.label_for("", "", None);
        assert_eq!(again.label, "ref");
        assert!(again.is_new);
    }

    #[test]
    fn generator_normalizes_when_checking_collision() {
        // Existing definition uses different case/whitespace.
        let mut g = with_existing(vec![("Hello   World", "https://existing.com", None)]);
        // Different URL with text that slugifies to "hello-world" — must disambiguate.
        let choice = g.label_for("Hello World", "https://other.com", None);
        // "hello-world" normalized differs from "hello world", so no collision.
        // (Slug uses dashes, normalize_label uses spaces — they're distinct keys.)
        assert_eq!(choice.label, "hello-world");
        assert!(choice.is_new);
        // But a slug that *exactly* matches the existing label must be disambiguated.
        let mut g2 = with_existing(vec![("hello-world", "https://existing.com", None)]);
        let choice2 = g2.label_for("Hello World", "https://other.com", None);
        assert_eq!(choice2.label, "hello-world-2");
        assert!(choice2.is_new);
    }

    #[test]
    fn generator_marks_existing_url_match_as_not_new() {
        // Existing ref def for the URL — even when the inline link's text would
        // normally produce a different slug, the planner reuses the existing
        // label and must NOT emit a duplicate definition.
        let mut g = with_existing(vec![("site", "https://example.com", None)]);
        let choice = g.label_for("docs", "https://example.com", None);
        assert_eq!(choice.label, "site");
        assert!(!choice.is_new);
    }

    #[test]
    fn generator_skips_shadowed_existing_defs() {
        // CommonMark §4.7: when two ref defs share a normalized label, only
        // the first resolves. The second is shadowed and its URL doesn't
        // actually map to any label in the parsed document. The generator
        // must NOT seed `by_def` with the shadowed entry — otherwise a
        // future `label_for` call for that URL would propose the shadowed
        // label, which doesn't resolve there.
        let mut g = with_existing(vec![
            ("docs", "https://first.com", None),
            ("DOCS", "https://second.com", None),
        ]);
        // Looking up the *shadowed* URL must not return the shadowed label;
        // the generator should produce a fresh, non-colliding slug instead.
        let choice = g.label_for("anchor", "https://second.com", None);
        assert_ne!(choice.label, "docs");
        assert_ne!(choice.label, "DOCS");
        assert!(choice.is_new);
    }

    #[test]
    fn reserve_exact_does_not_report_an_in_pass_def_as_new() {
        // Standard and MDX fold case as CommonMark does, so both labels share
        // one definition and only the first call may emit it.
        let mut g = no_existing().folding_case(true);
        let a = g.reserve_exact("Foo", "https://x.com", None).unwrap();
        assert!(a.is_new);
        let b = g.reserve_exact("foo", "https://x.com", None).unwrap();
        assert_eq!(b.label, "foo");
        assert!(!b.is_new, "normalized-equivalent def was already emitted this pass");
    }

    #[test]
    fn reserve_exact_treats_title_as_part_of_identity() {
        // Pre-existing def carries title T1 — that's its identity.
        let mut g = with_existing(vec![("anchor", "https://example.com", Some("T1"))]);
        // Same label, same URL, *different* title → unsafe (label already
        // resolved to a different destination).
        assert!(g.reserve_exact("anchor", "https://example.com", Some("T2")).is_none());
        // Same label, same URL, same title → safe reuse against an existing
        // def, so `is_new` is false (no new ref def needed).
        let reuse = g
            .reserve_exact("anchor", "https://example.com", Some("T1"))
            .expect("same destination must reuse");
        assert_eq!(reuse.label, "anchor");
        assert!(!reuse.is_new);
    }
}
