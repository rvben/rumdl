//! Sentence detection utilities
//!
//! This module provides shared functionality for detecting sentence boundaries
//! in markdown text. Used by both text reflow (MD013) and the multiple spaces
//! rule (MD064).
//!
//! Features:
//! - Common abbreviation detection (Mr., Dr., Prof., etc.)
//! - CJK punctuation support (。, ！, ？)
//! - Closing quote detection (straight and curly)
//! - Both forward-looking (reflow) and backward-looking (MD064) sentence detection

use crate::utils::header_id_utils::is_backslash_escaped;
use pulldown_cmark::{Event, Parser, TagEnd};
use std::collections::{HashMap, HashSet};

/// Default abbreviations that should NOT be treated as sentence endings.
///
/// Only includes abbreviations that:
/// 1. Conventionally ALWAYS have a period in standard writing
/// 2. Are almost always followed by something, not sentence-final
///
/// Does NOT include:
/// - Abbreviations that commonly end sentences (etc., Inc., Ph.D., U.S.)
const DEFAULT_ABBREVIATIONS: &[&str] = &[
    // Titles - always have period, always followed by a name
    "mr", "mrs", "ms", "dr", "prof", "sr", "jr", "st", "capt", "col", "gov", "lt", "sgt", "rev",
    // Latin - always written with periods, introduce examples/references
    "i.e", "e.g", "cf", "viz", // Reference abbreviations - followed by what they refer to
    "vs", "fig", "no", "vol", "ch", "sec", "al", "esp", "incl", "approx",
];

/// Default abbreviations that name a numbered thing (`No. 5`, `Fig. 3`). Written
/// in capitals they are read as acronyms (`NO.` as a refusal), unless a number
/// follows, as in patent and legal text.
const NUMBERED_REFERENCE_ABBREVIATIONS: &[&str] = &["no", "fig", "sec", "vol", "ch", "approx"];

/// Page, equation, part, and approximate-date references need a following
/// number. Without that context, `p.` can be a variable, `pt.` a font-size
/// unit, and `CA.` a state abbreviation at the end of a sentence. The same
/// evidence keeps the all-caps form of a numbered-reference default
/// (`FIG. 3`, `NO. 5`) from ending a sentence.
pub fn text_ends_with_numbered_abbreviation(text: &str, following: &str) -> bool {
    let Some(before_period) = text.strip_suffix('.') else {
        return false;
    };
    let word = before_period
        .split_whitespace()
        .next_back()
        .unwrap_or("")
        .trim_start_matches(|c: char| !c.is_alphanumeric());
    let lower = word.to_ascii_lowercase();
    let needs_number = matches!(lower.as_str(), "p" | "pp" | "eq" | "pt" | "ca")
        || (NUMBERED_REFERENCE_ABBREVIATIONS.contains(&lower.as_str()) && is_acronym_form(word));
    if !needs_number {
        return false;
    }
    following
        .trim_start_matches(|c: char| c.is_whitespace() || matches!(c, '*' | '_' | '[' | '(' | '`' | '>' | '\"' | '\''))
        .starts_with(|c: char| c.is_ascii_digit())
}

/// The abbreviations that keep a period from ending a sentence.
///
/// Built-in entries are read as abbreviations unless the word is written as an
/// acronym: two or more letters, all uppercase, optionally with a trailing
/// lowercase `s` for a plural (`MR`, `MRS`, `NO`, `MRs`). `Mr.` and `mr.` are the
/// title, `MR.` is a merge request. Entries a user configures keep matching
/// without regard to case, so adding `MR` makes `MR.` an abbreviation.
#[derive(Debug, Clone, Default)]
pub struct Abbreviations {
    builtin: HashSet<String>,
    custom: HashSet<String>,
}

impl Abbreviations {
    /// A set whose entries all match without regard to case.
    pub fn from_words<'a>(words: impl IntoIterator<Item = &'a str>) -> Self {
        Self {
            builtin: HashSet::new(),
            custom: words.into_iter().map(str::to_lowercase).collect(),
        }
    }

    /// Whether `word` (without its trailing period) is one of the abbreviations.
    pub fn matches(&self, word: &str) -> bool {
        let lower = word.to_lowercase();
        self.custom.contains(&lower) || (self.builtin.contains(&lower) && !is_acronym_form(word))
    }
}

/// Whether `word` is written as an acronym: two or more letters, all uppercase,
/// with at most one trailing lowercase `s` for the plural.
fn is_acronym_form(word: &str) -> bool {
    let letters = match word.strip_suffix('s') {
        Some(stem) if stem.chars().next_back().is_some_and(char::is_uppercase) => stem,
        _ => word,
    };
    letters.chars().count() >= 2 && letters.chars().all(char::is_uppercase)
}

/// Get the effective abbreviations based on custom additions.
/// Custom abbreviations are always merged with the built-in defaults and
/// normalized to lowercase for case-insensitive matching.
pub fn get_abbreviations(custom: &Option<Vec<String>>) -> Abbreviations {
    let mut abbreviations = Abbreviations {
        builtin: DEFAULT_ABBREVIATIONS.iter().map(|s| s.to_lowercase()).collect(),
        custom: HashSet::new(),
    };

    // Strip any trailing periods so `Dr` and `Dr.` are the same entry
    if let Some(custom_list) = custom {
        for abbr in custom_list {
            let normalized = abbr.trim_end_matches('.').to_lowercase();
            if !normalized.is_empty() {
                abbreviations.custom.insert(normalized);
            }
        }
    }

    abbreviations
}

/// Check if text ends with a common abbreviation followed by a period
///
/// Abbreviations only count when followed by a period, not ! or ?.
/// This prevents false positives where words ending in abbreviation-like
/// letter sequences (e.g., "paradigms" ending in "ms") are incorrectly
/// detected as abbreviations.
///
/// Examples:
///   - "Dr." -> true (abbreviation)
///   - "Dr?" -> false (question, not abbreviation)
///   - "paradigms." -> false (not in abbreviation list)
///   - "paradigms?" -> false (question mark, not abbreviation)
pub fn text_ends_with_abbreviation(text: &str, abbreviations: &Abbreviations) -> bool {
    // Only check if text ends with a period (abbreviations require periods)
    if !text.ends_with('.') {
        return false;
    }

    // Remove the trailing period
    let without_period = text.trim_end_matches('.');

    // Get the last word by splitting on whitespace
    let last_word = without_period.split_whitespace().next_back().unwrap_or("");

    if last_word.is_empty() {
        return false;
    }

    // Strip leading punctuation (parentheses, brackets, quotes, emphasis markers)
    // that may precede the abbreviation, e.g. "(e.g." or "[i.e."
    let stripped = last_word.trim_start_matches(|c: char| !c.is_alphanumeric() && c != '.');

    // Check the full stripped word first (covers simple cases like "Dr.", "Prof.")
    if abbreviations.matches(stripped) {
        return true;
    }

    // Also check the last hyphen-separated component so that hyphenated place names
    // like "Wrangell-St." are recognized via the "st" abbreviation entry.
    if let Some(after_hyphen) = stripped.rsplit('-').next()
        && !after_hyphen.is_empty()
        && after_hyphen != stripped
    {
        return abbreviations.matches(after_hyphen);
    }

    false
}

/// Check if a character is CJK sentence-ending punctuation
/// These include: 。(ideographic full stop), ！(fullwidth exclamation), ？(fullwidth question)
pub fn is_cjk_sentence_ending(c: char) -> bool {
    matches!(c, '。' | '！' | '？')
}

/// Check if a character is a closing quote mark
/// Includes straight quotes and curly/smart quotes
pub fn is_closing_quote(c: char) -> bool {
    // " (straight double), ' (straight single), " (U+201D right double), ' (U+2019 right single)
    // » (right guillemet), › (single right guillemet)
    matches!(c, '"' | '\'' | '\u{201D}' | '\u{2019}' | '»' | '›')
}

/// Check if a character is an ASCII closing bracket
pub fn is_ascii_closing_bracket(c: char) -> bool {
    matches!(c, ')' | ']' | '}')
}

/// Check if a character is a fullwidth or CJK closing bracket
///
/// Covers the fullwidth forms of the ASCII brackets and the corner, lenticular,
/// tortoise-shell and angle brackets CJK text encloses an aside in, together
/// with their halfwidth and vertical presentation forms.
pub fn is_cjk_closing_bracket(c: char) -> bool {
    matches!(
        c,
        '）' | '］'
            | '｝'
            | '」'
            | '』'
            | '】'
            | '〕'
            | '》'
            | '〉'
            | '〙'
            | '〛'
            | '\u{FF63}'
            | '\u{FE42}'
            | '\u{FE44}'
    )
}

/// Check if a character closes a bracketed aside
///
/// The two sets stay separate above so a caller can stay with ASCII brackets
/// alone where widening the set would change English prose.
pub fn is_closing_bracket(c: char) -> bool {
    is_ascii_closing_bracket(c) || is_cjk_closing_bracket(c)
}

/// Check if a character is an opening quote mark
/// Includes straight quotes and curly/smart quotes
pub fn is_opening_quote(c: char) -> bool {
    // " (straight double), ' (straight single), " (U+201C left double), ' (U+2018 left single)
    // « (left guillemet), ‹ (single left guillemet)
    matches!(c, '"' | '\'' | '\u{201C}' | '\u{2018}' | '«' | '‹')
}

/// Check if a character is a CJK character (Chinese, Japanese, Korean)
pub fn is_cjk_char(c: char) -> bool {
    // CJK Unified Ideographs and common extensions
    matches!(c,
        '\u{4E00}'..='\u{9FFF}' |   // CJK Unified Ideographs
        '\u{3400}'..='\u{4DBF}' |   // CJK Unified Ideographs Extension A
        '\u{3040}'..='\u{309F}' |   // Hiragana
        '\u{30A0}'..='\u{30FF}' |   // Katakana
        '\u{AC00}'..='\u{D7AF}'     // Hangul Syllables
    )
}

/// Whether the visible end of a sentence can take two spaces after Latin punctuation.
pub(crate) fn ends_with_latin_sentence_punctuation(text: &str) -> bool {
    if text.ends_with(['!', '?']) || text.ends_with("...") {
        return true;
    }
    let Some(word) = text.strip_suffix('.') else {
        return false;
    };
    if word.ends_with('\\') {
        return !is_backslash_escaped(text, word.len());
    }
    word.chars().next_back().is_some_and(|c| !c.is_whitespace() && c != '.')
}

/// Whether a character can appear in an emphasis or strikethrough delimiter.
pub fn is_closing_emphasis(c: char) -> bool {
    matches!(c, '*' | '_' | '~')
}

/// Markdown delimiter runs indexed by their exclusive end byte, in source coordinates.
#[derive(Default)]
pub(crate) struct SentenceEmphasis {
    openers: HashMap<usize, usize>,
    closers: HashMap<usize, usize>,
}

impl SentenceEmphasis {
    /// Most gaps follow ordinary text. Only a delimiter after the punctuation,
    /// or directly before a capital initial, can change their classification.
    pub(crate) fn needs_index(prefix: &str) -> bool {
        let bare = prefix.trim_end_matches(|c| is_closing_quote(c) || is_closing_bracket(c));
        bare.ends_with(is_closing_emphasis)
            || bare.strip_suffix('.').is_some_and(|word| {
                word.as_bytes().last().is_some_and(u8::is_ascii_uppercase)
                    && word[..word.len() - 1].ends_with(is_closing_emphasis)
            })
    }

    pub(crate) fn for_prefix<'a>(prefix: &str, load: impl FnOnce() -> &'a Self) -> &'a Self {
        static EMPTY: std::sync::LazyLock<SentenceEmphasis> = std::sync::LazyLock::new(SentenceEmphasis::default);
        if Self::needs_index(prefix) { load() } else { &EMPTY }
    }

    pub(crate) fn add_span(&mut self, start: usize, end: usize, width: usize) {
        self.openers.insert(start + width, start);
        self.closers.insert(end, end - width);
    }

    pub(crate) fn parse(text: &str) -> Self {
        let mut index = Self::default();
        index.add_source(text, |i| i, |_, _| true);
        index
    }

    pub(crate) fn add_source(
        &mut self,
        text: &str,
        original: impl Fn(usize) -> usize,
        accept: impl Fn(usize, usize) -> bool,
    ) {
        if text.contains(is_closing_emphasis) {
            let options = crate::utils::parser_options::rumdl_parser_options_for(text);
            let view = crate::utils::parser_options::closing_fence_view(text, options);
            self.add_parsed_source(&view, Parser::new_ext(&view, options), original, accept);
        }
    }

    pub(crate) fn add_parsed_source<'a>(
        &mut self,
        text: &'a str,
        parser: Parser<'a, impl pulldown_cmark::BrokenLinkCallback<'a>>,
        original: impl Fn(usize) -> usize,
        accept: impl Fn(usize, usize) -> bool,
    ) {
        for (event, range) in parser.into_offset_iter() {
            let width = match event {
                Event::End(TagEnd::Emphasis) => 1,
                Event::End(TagEnd::Strong) => 2,
                Event::End(TagEnd::Strikethrough) if text[range.clone()].starts_with("~~") => 2,
                // With the subscript extension enabled, a matched single tilde is a subscript.
                Event::End(TagEnd::Strikethrough | TagEnd::Subscript) => 1,
                _ => continue,
            };
            let (start, end) = (original(range.start), original(range.end));
            if accept(start, end) {
                self.add_span(start, end, width);
            }
        }
    }

    /// Return the prefix ending at the visible punctuation and whether a parsed
    /// emphasis closer was consumed. Stacked closers can interleave with quotes.
    fn trim_closers<'a>(&self, mut prefix: &'a str, bracket: fn(char) -> bool) -> (&'a str, bool) {
        let mut emphasis = false;
        loop {
            prefix = prefix.trim_end_matches(|c| is_closing_quote(c) || bracket(c));
            let Some(&start) = self.closers.get(&prefix.len()) else {
                return (prefix, emphasis);
            };
            emphasis = true;
            prefix = &prefix[..start];
        }
    }

    /// Ordinary Latin joins already come from the sentence splitter. When
    /// punctuation is inside markup, also check its visible token for an initial
    /// or abbreviation before adding a second space.
    pub(crate) fn latin_join(&self, source: &str, gap: usize, abbreviations: &Abbreviations) -> bool {
        let (bare, marked) = self.trim_closers(&source[..gap], is_closing_bracket);
        ends_with_latin_sentence_punctuation(bare)
            && (!marked || !self.ends_in_short_form(bare, &source[gap..], abbreviations))
    }

    pub(crate) fn allows_double_space(&self, source: &str, gap: usize, abbreviations: &Abbreviations) -> bool {
        let Some(prefix) = source.get(..gap) else { return false };
        let (bare, _) = self.trim_closers(prefix, is_ascii_closing_bracket);
        self.is_sentence_end(bare, &source[gap..], abbreviations)
    }

    fn is_sentence_end(&self, bare: &str, following: &str, abbreviations: &Abbreviations) -> bool {
        bare.ends_with(is_cjk_sentence_ending)
            || (ends_with_latin_sentence_punctuation(bare) && !self.ends_in_short_form(bare, following, abbreviations))
    }

    fn ends_in_short_form(&self, bare: &str, following: &str, abbreviations: &Abbreviations) -> bool {
        let Some(word) = bare.strip_suffix('.') else {
            return false;
        };
        if bare.ends_with("...") {
            return false;
        }
        if text_ends_with_abbreviation(bare, abbreviations) || text_ends_with_numbered_abbreviation(bare, following) {
            return true;
        }
        if !word.as_bytes().last().is_some_and(u8::is_ascii_uppercase) {
            return false;
        }
        let mut preceding = &word[..word.len() - 1];
        while let Some(&start) = self.openers.get(&preceding.len()) {
            preceding = &preceding[..start];
        }
        preceding.is_empty() || preceding.ends_with(char::is_whitespace)
    }
}

/// Check if multiple spaces occur immediately after sentence-ending punctuation.
/// This is a backward-looking check used by MD064.
///
/// Returns true if the character(s) immediately before `match_start` constitute
/// a sentence ending, supporting the traditional two-space-after-sentence convention.
///
/// Recognized sentence-ending patterns:
/// - Direct punctuation: `.`, `!`, `?`, `。`, `！`, `？`
/// - With closing quotes: `."`, `!"`, `?"`, `.'`, `!'`, `?'`, `."`, `?"`, `!"`
/// - With closing parenthesis: `.)`, `!)`, `?)`
/// - With closing bracket: `.]`, `!]`, `?]`
/// - With closing emphasis: `.*`, `.**`, `!_`, `?__`, `.~~`
/// - Ellipsis: `...`
/// - Combinations: `.")`  (quote then paren), `?')`, `."**`
///
/// Does NOT treat as sentence ending:
/// - Abbreviations: `Dr.`, `Mr.`, `Prof.`, etc. (when detectable)
/// - Single letters followed by period: `A.` (likely initials or list markers)
pub fn is_after_sentence_ending(text: &str, match_start: usize) -> bool {
    let Some(prefix) = text.get(..match_start) else {
        return false;
    };
    let index = std::cell::OnceCell::new();
    SentenceEmphasis::for_prefix(prefix, || index.get_or_init(|| SentenceEmphasis::parse(text))).allows_double_space(
        text,
        match_start,
        &get_abbreviations(&None),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    // === Abbreviation tests ===

    #[test]
    fn test_get_abbreviations_default() {
        let abbrevs = get_abbreviations(&None);
        assert!(abbrevs.matches("dr"));
        assert!(abbrevs.matches("mr"));
        assert!(abbrevs.matches("prof"));
        assert!(abbrevs.matches("i.e"));
        assert!(abbrevs.matches("e.g"));
        assert!(abbrevs.matches("st"));
    }

    #[test]
    fn test_st_abbreviation_not_sentence_boundary() {
        let abbrevs = get_abbreviations(&None);

        // Plain "St." is recognized as an abbreviation
        assert!(text_ends_with_abbreviation("St.", &abbrevs));

        // Hyphenated prefix form: "Wrangell-St." matches via the "st" component
        assert!(text_ends_with_abbreviation("Wrangell-St.", &abbrevs));

        // Non-abbreviation words are not affected
        assert!(!text_ends_with_abbreviation("paradigms.", &abbrevs));
        assert!(!text_ends_with_abbreviation("starts.", &abbrevs));

        // Hyphenated word where suffix is NOT an abbreviation must NOT match
        assert!(!text_ends_with_abbreviation("word-foo.", &abbrevs));
        assert!(!text_ends_with_abbreviation("end-street.", &abbrevs));

        // Other known abbreviations still work
        assert!(text_ends_with_abbreviation("Dr.", &abbrevs));
        assert!(text_ends_with_abbreviation("Mr.", &abbrevs));
    }

    #[test]
    fn test_all_caps_words_are_not_default_abbreviations() {
        let abbrevs = get_abbreviations(&None);
        for text in [
            "MR.",
            "MRS.",
            "MRs.",
            "DR.",
            "DRs.",
            "NO.",
            "VS.",
            "ST.",
            "AL.",
            "FIG.",
            "Open an MR.",
            "Wrangell-ST.",
            "(MR.",
        ] {
            assert!(!text_ends_with_abbreviation(text, &abbrevs), "{text}");
        }
        for text in [
            "Mr.",
            "mr.",
            "Mrs.",
            "mrs.",
            "Dr.",
            "dR.",
            "Fig.",
            "Vs.",
            "St.",
            "e.g.",
            "E.G.",
            "I.E.",
            "i.e.",
            "(e.g.",
            "Wrangell-St.",
            "Open an Mr.",
        ] {
            assert!(text_ends_with_abbreviation(text, &abbrevs), "{text}");
        }
    }

    #[test]
    fn test_custom_abbreviations_match_without_regard_to_case() {
        let abbrevs = get_abbreviations(&Some(vec!["MR".to_string(), "Corp.".to_string()]));
        for text in ["MR.", "Mr.", "mr.", "CORP.", "Corp.", "corp."] {
            assert!(text_ends_with_abbreviation(text, &abbrevs), "{text}");
        }
        // `MRs` is the plural of `MR`, not the entry `mr`.
        assert!(!text_ends_with_abbreviation("MRs.", &abbrevs));
        // A user entry for a built-in word restores the all-caps form.
        let abbrevs = get_abbreviations(&Some(vec!["no".to_string()]));
        assert!(text_ends_with_abbreviation("NO.", &abbrevs));
        assert!(!text_ends_with_abbreviation("DR.", &abbrevs));
    }

    #[test]
    fn test_all_caps_numbered_references_need_a_following_number() {
        for (text, following, expected) in [
            ("See FIG.", " 3 shows", true),
            ("See FIG.", "\n3 shows", true),
            ("Case NO.", " 5 was", true),
            ("SEC.", " 230", true),
            ("VOL.", " *2*", true),
            ("I said NO.", " Then left.", false),
            ("See FIG.", " Three shows", false),
            ("DR.", " 5", false),
            ("ST.", " 5", false),
            ("MR.", " 5", false),
            // Mixed case is already a plain abbreviation.
            ("See Fig.", " Three", false),
        ] {
            assert_eq!(
                text_ends_with_numbered_abbreviation(text, following),
                expected,
                "{text}{following}"
            );
        }
    }

    #[test]
    fn test_acronym_form() {
        for word in ["MR", "MRS", "MRs", "NO", "ÉC", "ÉCs"] {
            assert!(is_acronym_form(word), "{word}");
        }
        for word in [
            "Mr", "mr", "Mrs", "mrs", "M", "Ms", "s", "i.e", "E.G", "MR2", "MrS", "Drs", "",
        ] {
            assert!(!is_acronym_form(word), "{word}");
        }
    }

    #[test]
    fn test_get_abbreviations_custom() {
        let custom = Some(vec!["Corp".to_string(), "Ltd.".to_string()]);
        let abbrevs = get_abbreviations(&custom);
        // Should include defaults
        assert!(abbrevs.matches("dr"));
        // Should include custom (normalized)
        assert!(abbrevs.matches("corp"));
        assert!(abbrevs.matches("ltd"));
    }

    #[test]
    fn test_text_ends_with_abbreviation() {
        let abbrevs = get_abbreviations(&None);
        assert!(text_ends_with_abbreviation("Dr.", &abbrevs));
        assert!(text_ends_with_abbreviation("Hello Dr.", &abbrevs));
        assert!(text_ends_with_abbreviation("Prof.", &abbrevs));
        assert!(!text_ends_with_abbreviation("Doctor.", &abbrevs));
        assert!(!text_ends_with_abbreviation("Dr?", &abbrevs)); // Not a period
        assert!(!text_ends_with_abbreviation("paradigms.", &abbrevs));
    }

    #[test]
    fn test_text_ends_with_abbreviation_after_punctuation() {
        let abbrevs = get_abbreviations(&None);
        // Abbreviations preceded by opening parenthesis
        assert!(text_ends_with_abbreviation("(e.g.", &abbrevs));
        assert!(text_ends_with_abbreviation("(i.e.", &abbrevs));
        assert!(text_ends_with_abbreviation("word (e.g.", &abbrevs));
        assert!(text_ends_with_abbreviation("word (i.e.", &abbrevs));
        // Abbreviations preceded by opening bracket
        assert!(text_ends_with_abbreviation("[e.g.", &abbrevs));
        assert!(text_ends_with_abbreviation("[Dr.", &abbrevs));
        // Abbreviations preceded by quotes
        assert!(text_ends_with_abbreviation("\"Dr.", &abbrevs));
        // Abbreviations preceded by emphasis markers
        assert!(text_ends_with_abbreviation("*e.g.", &abbrevs));
        assert!(text_ends_with_abbreviation("**e.g.", &abbrevs));
        // Nested punctuation (quote + paren)
        assert!(text_ends_with_abbreviation("(\"e.g.", &abbrevs));
        assert!(text_ends_with_abbreviation("([Dr.", &abbrevs));
        // Non-abbreviations with leading punctuation should still not match
        assert!(!text_ends_with_abbreviation("(paradigms.", &abbrevs));
        assert!(!text_ends_with_abbreviation("[Doctor.", &abbrevs));
    }

    // === Punctuation helper tests ===

    #[test]
    fn test_is_closing_quote() {
        assert!(is_closing_quote('"'));
        assert!(is_closing_quote('\''));
        assert!(is_closing_quote('\u{201D}')); // "
        assert!(is_closing_quote('\u{2019}')); // '
        assert!(is_closing_quote('»'));
        assert!(is_closing_quote('›'));
        assert!(!is_closing_quote('a'));
        assert!(!is_closing_quote('.'));
    }

    #[test]
    fn test_is_closing_bracket() {
        for c in [')', ']', '}'] {
            assert!(is_ascii_closing_bracket(c));
            assert!(is_closing_bracket(c));
            assert!(!is_cjk_closing_bracket(c));
        }
        for c in [
            '）', '］', '｝', '」', '』', '】', '〕', '》', '〉', '〙', '〛',
            // Halfwidth right corner bracket, and the vertical presentation
            // forms of the corner and white corner brackets.
            '\u{FF63}', '\u{FE42}', '\u{FE44}',
        ] {
            assert!(is_cjk_closing_bracket(c), "{c:?}");
            assert!(is_closing_bracket(c), "{c:?}");
            assert!(!is_ascii_closing_bracket(c), "{c:?}");
        }
        // Openers and ordinary characters are not closers.
        for c in ['(', '[', '{', '（', '「', '【', '〈', 'a', '。', '，'] {
            assert!(!is_closing_bracket(c));
        }
    }

    #[test]
    fn test_is_cjk_sentence_ending() {
        assert!(is_cjk_sentence_ending('。'));
        assert!(is_cjk_sentence_ending('！'));
        assert!(is_cjk_sentence_ending('？'));
        assert!(!is_cjk_sentence_ending('.'));
        assert!(!is_cjk_sentence_ending('!'));
    }

    #[test]
    fn test_is_cjk_char() {
        assert!(is_cjk_char('中'));
        assert!(is_cjk_char('あ')); // Hiragana
        assert!(is_cjk_char('ア')); // Katakana
        assert!(is_cjk_char('한')); // Hangul
        assert!(!is_cjk_char('a'));
        assert!(!is_cjk_char('A'));
    }

    // === is_after_sentence_ending tests ===

    #[test]
    fn test_after_period() {
        assert!(is_after_sentence_ending("Hello.  ", 6));
        assert!(is_after_sentence_ending("End of sentence.  Next", 16));
    }

    #[test]
    fn test_after_exclamation() {
        assert!(is_after_sentence_ending("Wow!  ", 4));
        assert!(is_after_sentence_ending("Great!  Next", 6));
    }

    #[test]
    fn test_after_question() {
        assert!(is_after_sentence_ending("Really?  ", 7));
        assert!(is_after_sentence_ending("What?  Next", 5));
    }

    #[test]
    fn test_after_closing_quote() {
        assert!(is_after_sentence_ending("He said \"Hello.\"  Next", 16));
        assert!(is_after_sentence_ending("She said 'Hi.'  Next", 14));
    }

    #[test]
    fn test_after_curly_quotes() {
        let content = format!("He said {}Hello.{}  Next", '\u{201C}', '\u{201D}');
        // Find the position after the closing quote
        let pos = content.find("  ").unwrap();
        assert!(is_after_sentence_ending(&content, pos));
    }

    #[test]
    fn test_after_closing_paren() {
        assert!(is_after_sentence_ending("(See note.)  Next", 11));
        assert!(is_after_sentence_ending("(Really!)  Next", 9));
    }

    #[test]
    fn test_after_closing_bracket() {
        assert!(is_after_sentence_ending("[Citation.]  Next", 11));
    }

    #[test]
    fn test_after_ellipsis() {
        assert!(is_after_sentence_ending("And so...  Next", 9));
        assert!(is_after_sentence_ending("Hmm...  Let me think", 6));
    }

    #[test]
    fn test_not_after_abbreviation() {
        // Dr. should NOT be treated as sentence ending
        assert!(!is_after_sentence_ending("Dr.  Smith", 3));
        assert!(!is_after_sentence_ending("Mr.  Jones", 3));
        assert!(!is_after_sentence_ending("Prof.  Williams", 5));
    }

    #[test]
    fn test_not_after_single_initial() {
        // Single capital letter + period is likely an initial, not sentence end
        assert!(!is_after_sentence_ending("John A.  Smith", 7));
        // But lowercase should work (end of sentence)
        assert!(is_after_sentence_ending("letter a.  Next", 9));
    }

    #[test]
    fn test_mid_sentence_not_detected() {
        // Spaces not after sentence punctuation
        assert!(!is_after_sentence_ending("word  word", 4));
        assert!(!is_after_sentence_ending("multiple  spaces", 8));
    }

    #[test]
    fn test_cjk_sentence_ending() {
        // CJK chars are 3 bytes each in UTF-8
        // 日(3)+本(3)+語(3)+。(3) = 12 bytes before the spaces
        assert!(is_after_sentence_ending("日本語。  Next", 12)); // After 。
        // 中(3)+文(3)+！(3) = 9 bytes before the spaces
        assert!(is_after_sentence_ending("中文！  Next", 9)); // After ！
        // 한(3)+국(3)+어(3)+？(3) = 12 bytes before the spaces
        assert!(is_after_sentence_ending("한국어？  Next", 12)); // After ？
    }

    #[test]
    fn test_complex_endings() {
        // Multiple closing punctuation
        assert!(is_after_sentence_ending("(He said \"Yes.\")  Next", 16));
        // Quote then paren
        assert!(is_after_sentence_ending("\"End.\")  Next", 7));
    }

    #[test]
    fn test_guillemets() {
        assert!(is_after_sentence_ending("Il dit «Oui.»  Next", 13));
    }

    #[test]
    fn test_empty_and_edge_cases() {
        assert!(!is_after_sentence_ending("", 0));
        assert!(!is_after_sentence_ending(".", 0));
        assert!(!is_after_sentence_ending("a", 0));
    }

    #[test]
    fn test_latin_abbreviations() {
        // i.e. and e.g. should not be sentence endings
        assert!(!is_after_sentence_ending("i.e.  example", 4));
        assert!(!is_after_sentence_ending("e.g.  example", 4));
    }

    #[test]
    fn test_abbreviations_after_opening_punctuation() {
        // Abbreviations preceded by parentheses, brackets, quotes
        assert!(!is_after_sentence_ending("(e.g.  Wasm)", 5));
        assert!(!is_after_sentence_ending("(i.e.  PyO3)", 5));
        assert!(!is_after_sentence_ending("[e.g.  Chapter]", 5));
        assert!(!is_after_sentence_ending("(Dr.  Smith)", 4));
        // Nested punctuation: quote + paren
        assert!(!is_after_sentence_ending("(\"e.g.  something\")", 6));
    }

    #[test]
    fn test_after_inline_code() {
        // Issue #345: Sentence ending with inline code should be recognized
        // "Hello from `backticks`.  How's it going?"
        // Position 23 is after the period following the closing backtick
        assert!(is_after_sentence_ending("Hello from `backticks`.  Next", 23));

        // Simple case: just code and period
        assert!(is_after_sentence_ending("`code`.  Next", 7));

        // Multiple inline code spans
        assert!(is_after_sentence_ending("Use `foo` and `bar`.  Next", 20));

        // With exclamation mark
        assert!(is_after_sentence_ending("`important`!  Next", 12));

        // With question mark
        assert!(is_after_sentence_ending("Is it `true`?  Next", 13));

        // Inline code in the middle shouldn't affect sentence detection
        assert!(is_after_sentence_ending("The `code` works.  Next", 17));
    }

    #[test]
    fn test_after_inline_code_with_quotes() {
        // Inline code before closing quote before period
        assert!(is_after_sentence_ending("He said \"use `code`\".  Next", 21));

        // Inline code in parentheses
        assert!(is_after_sentence_ending("(see `example`).  Next", 16));
    }

    #[test]
    fn test_after_emphasis() {
        // Asterisk emphasis
        assert!(is_after_sentence_ending("The word is *important*.  Next", 24));

        // Underscore emphasis
        assert!(is_after_sentence_ending("The word is _important_.  Next", 24));

        // With exclamation
        assert!(is_after_sentence_ending("This is *urgent*!  Next", 17));

        // With question
        assert!(is_after_sentence_ending("Is it _true_?  Next", 13));
    }

    #[test]
    fn test_after_bold() {
        // Asterisk bold
        assert!(is_after_sentence_ending("The word is **critical**.  Next", 25));

        // Underscore bold
        assert!(is_after_sentence_ending("The word is __critical__.  Next", 25));
    }

    #[test]
    fn test_after_sentence_ending_inside_emphasis() {
        let ends_sentence = |text: &str| is_after_sentence_ending(text, text.find("  ").unwrap());
        assert!(ends_sentence("**Built to last.**  Next"));
        assert!(ends_sentence("__Built to last.__  Next"));
        assert!(ends_sentence("*Built to last.*  Next"));
        assert!(ends_sentence("_Really?_  Next"));
        assert!(ends_sentence("~~Wrong!~~  Next"));
        assert!(ends_sentence("***Both.***  Next"));
        assert!(ends_sentence("**He said \"Yes.\"**  Next"));
        assert!(ends_sentence("(**See below.**)  Next"));

        // No sentence ends inside these spans
        assert!(!ends_sentence("**Note:**  Next"));
        assert!(!ends_sentence("**bold**  word"));
        assert!(!ends_sentence("Ask **Dr.**  Smith"));
        assert!(!ends_sentence("**  Next"));
    }

    #[test]
    fn sentence_spacing_formatting_and_literal_controls() {
        for (text, expected) in [
            ("Use log.*  to match", false),
            ("Ask John **A.**  Smith", false),
            ("Ask John _A._  Smith", false),
            ("Built **to last.**  Next", true),
            ("Built **to\nlast.**  Next", true),
            ("***Done.***  Next", true),
            ("~~Wrong!~~  Next", true),
            ("~Wrong!~  Next", true),
            ("**日本語。**  次", true),
            ("Ask **Dr.**  Smith", false),
        ] {
            assert_eq!(
                is_after_sentence_ending(text, text.find("  ").unwrap()),
                expected,
                "{text}"
            );
        }
    }

    #[test]
    fn test_after_strikethrough() {
        // GFM strikethrough
        assert!(is_after_sentence_ending("This is ~~wrong~~.  Next", 18));

        // With exclamation
        assert!(is_after_sentence_ending("That was ~~bad~~!  Next", 17));
    }

    #[test]
    fn test_after_extended_markdown() {
        // Highlight syntax (some flavors)
        assert!(is_after_sentence_ending("This is ==highlighted==.  Next", 24));

        // Superscript syntax (some flavors)
        assert!(is_after_sentence_ending("E equals mc^2^.  Next", 15));
    }
}
