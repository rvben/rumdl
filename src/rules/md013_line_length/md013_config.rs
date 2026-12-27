use crate::rule_config_serde::RuleConfig;
use crate::types::LineLength;
use serde::{Deserialize, Serialize};

pub use crate::utils::text_reflow::{CjkSoftBreak, LinkTextPunctuation};

/// Reflow mode for MD013
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Default, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum ReflowMode {
    /// Only reflow lines that exceed the line length limit (default behavior)
    #[default]
    Default,
    /// Normalize all paragraphs to use the full line length
    Normalize,
    /// One sentence per line - break at sentence boundaries
    #[serde(alias = "sentence_per_line")]
    SentencePerLine,
    /// Pack complete sentences within a soft line-length budget
    #[serde(alias = "sentence_pack")]
    SentencePack,
    /// Semantic line breaks - cascading strategy:
    /// 1. Sentence boundaries (always)
    /// 2. Clause punctuation (when line > line-length)
    /// 3. Built-in and configured break words (when line still > line-length)
    /// 4. Word wrap (fallback)
    #[serde(alias = "semantic_line_breaks")]
    SemanticLineBreaks,
}

/// Length calculation mode for MD013
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Default, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum LengthMode {
    /// Count Unicode characters (grapheme clusters)
    /// Use this only if you need backward compatibility with character-based counting
    #[serde(alias = "chars", alias = "characters")]
    Chars,
    /// Count visual display width (CJK characters = 2 columns, emoji = 2, etc.) - default
    /// This is semantically correct: line-length = 80 means "80 columns on screen"
    #[default]
    #[serde(alias = "display", alias = "visual_width")]
    Visual,
    /// Count raw bytes (legacy mode, not recommended for Unicode text)
    Bytes,
}

/// Configuration for MD013 (Line length)
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct MD013Config {
    /// Maximum line length (default: 80, 0 means no limit)
    #[serde(default = "default_line_length", alias = "line_length")]
    pub line_length: LineLength,

    /// Check code blocks for line length (default: true)
    #[serde(default = "default_code_blocks", alias = "code_blocks")]
    pub code_blocks: bool,

    /// Check lines whose length comes from an inline code span (default: true).
    ///
    /// Inline code spans (`` `like this` ``) cannot be wrapped, so reflow cannot
    /// shorten a line whose excess length is one of them. When `false`, a line is
    /// not reported if it would fit within the limit once its inline code spans are
    /// excluded - useful with `reflow` so an otherwise-clean file is not failed by
    /// an unbreakable code incantation.
    #[serde(default = "default_code_spans", alias = "code_spans")]
    pub code_spans: bool,

    /// Check tables for line length (default: false)
    ///
    /// Note: markdownlint defaults to true, but rumdl defaults to false to avoid
    /// conflicts with MD060 (table formatting). Tables often require specific widths
    /// for alignment, which can conflict with line length limits.
    #[serde(default = "default_tables")]
    pub tables: bool,

    /// Check headings for line length (default: true)
    #[serde(default = "default_headings")]
    pub headings: bool,

    /// Check display-math blocks for line length (default: true)
    ///
    /// A `$$ ... $$` block is unbreakable in the same way a code block or a table
    /// row is: LaTeX cannot be wrapped without changing the equation. When
    /// `false`, lines that hold nothing but display math are not reported. This
    /// covers both a multi-line block and a whole line that is one complete
    /// `$$...$$` span, delimiter lines included, matching how `code-blocks =
    /// false` also exempts the surrounding fences.
    ///
    /// Inline `$...$` math is not covered, for the same reason `code-spans` is a
    /// separate key from `code-blocks`.
    #[serde(default = "default_math_blocks")]
    pub math_blocks: bool,

    /// Treat standalone TeX `\[ ... \]` blocks as display math. Off by default
    /// because escaped brackets are ordinary Markdown in CommonMark.
    #[serde(default, alias = "bracket_display_math")]
    pub bracket_display_math: bool,

    /// Check YAML and TOML front matter for line length (default: false).
    ///
    /// Front matter is not Markdown, so it is skipped unless this is set. When
    /// `true`, lines in a `---` delimited YAML or `+++` delimited TOML block are
    /// measured against `line-length`. With `reflow`, long single-line YAML
    /// scalars, TOML basic strings and TOML arrays are also wrapped where that
    /// leaves the data unchanged; anything else is only reported. JSON front
    /// matter is not checked. `reflow-mode` does not apply to front matter:
    /// values are always wrapped greedily to `line-length`.
    #[serde(default, rename = "frontmatter", alias = "front-matter", alias = "front_matter")]
    pub front_matter: bool,

    /// Check paragraph/text line length (default: true)
    /// When false, line length violations in regular text are not reported,
    /// but reflow can still be used to format paragraphs.
    #[serde(default = "default_paragraphs")]
    pub paragraphs: bool,

    /// Check blockquote content for line length (default: true)
    /// When false, blockquote lines are not checked for line length.
    /// When paragraphs = false, blockquote content is also skipped
    /// since blockquote content is paragraph text.
    #[serde(default = "default_blockquotes")]
    pub blockquotes: bool,

    /// Strict mode - disables exceptions for URLs, etc. (default: false)
    #[serde(default)]
    pub strict: bool,

    /// Stern mode - like strict, but lines that consist of a single
    /// non-whitespace token (optionally prefixed by heading/blockquote
    /// markers) are still permitted. Mirrors markdownlint's `stern` option.
    /// Default: false.
    #[serde(default)]
    pub stern: bool,

    /// Whether to ignore inline link/image URLs when measuring line length
    /// (default: true).
    ///
    /// In non-strict mode, a line that exceeds the limit only because of the URL
    /// portion of an inline `[text](url)` / `![alt](url)` is forgiven (the URL
    /// cannot be shortened). Set to `false` to count those URLs toward the line
    /// length so the line is flagged. Combine with `stern` to flag a link line
    /// that has wrappable text around it while still exempting a line that is a
    /// single unbreakable token (a bare URL or a standalone link). Has no effect
    /// in `strict` mode, which already disables all forgiveness.
    ///
    /// Accepts the former `semantic-link-understanding` key as an alias.
    #[serde(
        default = "default_ignore_link_urls",
        alias = "ignore_link_urls",
        alias = "semantic-link-understanding",
        alias = "semantic_link_understanding"
    )]
    pub ignore_link_urls: bool,

    /// Per-context maximum line length for headings.
    ///
    /// `None` (unset) falls back to `line_length`. `Some(0)` means "no limit
    /// for headings". Mirrors markdownlint's `heading_line_length`.
    #[serde(default, alias = "heading_line_length")]
    pub heading_line_length: Option<LineLength>,

    /// Per-context maximum line length for code blocks (fenced or indented).
    ///
    /// `None` (unset) falls back to `line_length`. `Some(0)` means "no limit
    /// for code blocks". Mirrors markdownlint's `code_block_line_length`.
    #[serde(default, alias = "code_block_line_length")]
    pub code_block_line_length: Option<LineLength>,

    /// Enable text reflow to wrap long lines (default: false)
    #[serde(default, alias = "enable_reflow", alias = "enable-reflow")]
    pub reflow: bool,

    /// Reflow mode - how to handle reflowing (default: "default")
    #[serde(default, alias = "reflow_mode")]
    pub reflow_mode: ReflowMode,

    /// Length calculation mode (default: "visual")
    /// - "chars": Count Unicode characters (emoji = 1, CJK = 1)
    /// - "visual": Count visual display width (emoji = 2, CJK = 2)
    /// - "bytes": Count raw bytes (not recommended for Unicode)
    #[serde(default, alias = "length_mode")]
    pub length_mode: LengthMode,

    /// Custom abbreviations for sentence-per-line mode
    /// Periods are optional - both "Dr" and "Dr." work the same
    /// Inherited from global config, can be overridden per-rule
    /// Custom abbreviations are always added to the built-in defaults
    #[serde(default)]
    pub abbreviations: Vec<String>,

    /// Consider terminal link-label/image-alt punctuation as a sentence end.
    #[serde(default, alias = "link_text_punctuation")]
    pub link_text_punctuation: LinkTextPunctuation,

    /// Additional semantic break words, matched case-insensitively as whole words.
    /// These extend the built-in English list in semantic-line-breaks mode.
    #[serde(default, alias = "break_words")]
    pub break_words: Vec<String>,

    /// Whether to require uppercase after periods for sentence detection (default: true).
    /// When true, "word. Capital" and "word. 2nd" are sentence boundaries and
    /// "word. lowercase" is not: a digit opens a sentence, a lowercase letter continues one.
    /// When false, "word. lowercase" is also treated as a sentence boundary.
    /// A bare ! or ? always ends a sentence; inside a quotation ("Is this a test?" guide)
    /// it follows the same rule as a period.
    #[serde(
        default = "default_require_sentence_capital",
        alias = "require_sentence_capital",
        alias = "strict_sentences",
        alias = "strict-sentences"
    )]
    pub require_sentence_capital: bool,

    /// Whether to hold emphasis/strong/strikethrough and code spans atomic during reflow.
    /// When true (default), these spans are treated as atomic units.
    /// When false, they can be wrapped word-by-word like normal text.
    #[serde(default = "default_atomic_spans", alias = "atomic_spans")]
    pub atomic_spans: bool,

    /// Whether reflow may wrap long lines within the text of a link or image
    /// (default: false).
    ///
    /// Off, every link and image is one atomic token: reflow moves it whole or
    /// leaves the line long (a standalone link line is exempt from the check).
    /// On, the bracketed text of `[text](url)` and its reference, shortcut and
    /// image forms wraps at whitespace under the same rules `atomic-spans`
    /// applies to emphasis spans: only when the construct alone can never fit
    /// a line (or freely, when `atomic-spans` is off). The `](...)` tail is
    /// never split, and a link stays whole when splitting it would leave a
    /// line the check reports but reflow cannot fix (an oversized destination
    /// or a title pushed past the limit).
    #[serde(default, alias = "reflow_break_link_text")]
    pub reflow_break_link_text: bool,

    /// Whether reflow keeps two spaces after the end of a sentence
    /// (default: false).
    ///
    /// On, two or more spaces after sentence-ending punctuation, as MD064's
    /// `allow-sentence-double-space` recognizes it, stay two spaces where the
    /// words share a line after reflow, and a line break that ends a sentence
    /// with `.`, `!` or `?` becomes two spaces where reflow joins the lines.
    /// Any other run of spaces still becomes one. Off, every gap becomes one
    /// space.
    #[serde(default, alias = "reflow_sentence_double_space")]
    pub reflow_sentence_double_space: bool,

    /// Whether reflow may wrap inside inline code spans when `atomic-spans` is
    /// `false` (default: true).
    ///
    /// Set to `false` to keep code spans whole while emphasis, strong and
    /// strikethrough still wrap word by word. It has no effect while
    /// `atomic-spans` is `true`, which holds code whole already. Code spans
    /// whose whitespace cannot be rewrapped losslessly, and code spans in
    /// containers or indented paragraphs, stay whole whatever this says.
    #[serde(default = "default_reflow_break_code_spans", alias = "reflow_break_code_spans")]
    pub reflow_break_code_spans: bool,

    /// Whether reflow measures a line with the same length exemptions the check
    /// applies (default: false).
    ///
    /// Off, reflow measures the markdown as written, so a paragraph whose only
    /// excess is an inline link destination is wrapped even though the check
    /// forgives it. On, reflow consults `ignore_link_urls` (an inline
    /// `[text](url)` costs `[text]`, `![alt](url)` costs `![alt]`) and
    /// `code_spans` (a code span costs nothing), and leaves such a paragraph
    /// alone. Reading the same options both sides read is what keeps the
    /// formatter from producing a line the check then reports.
    #[serde(default)]
    pub reflow_length_exemptions: bool,

    /// Inline `$...$` math rule, taken from `[global] dollar-math`. Not an MD013
    /// option: `from_document_config` copies it in so the rule has one place to
    /// read it. `None` means unset, and the flavor default applies.
    #[serde(skip)]
    #[schemars(skip)]
    pub dollar_math: Option<crate::config::flavor::DollarMath>,

    /// How reflow joins a soft line break between CJK characters (default:
    /// "space").
    ///
    /// "space" joins every soft break with a space. "join" leaves the space
    /// out when the characters on both sides of the break are Han, kana or CJK
    /// punctuation, for renderers that show nothing at such a break. Korean,
    /// mixed-script breaks and breaks next to markup keep the space, and spaces
    /// the author wrote are never removed.
    #[serde(default, alias = "cjk_soft_break")]
    pub cjk_soft_break: CjkSoftBreak,
}

fn default_line_length() -> LineLength {
    LineLength::from_const(80)
}

fn default_code_blocks() -> bool {
    true
}

fn default_code_spans() -> bool {
    true
}

fn default_tables() -> bool {
    false
}

fn default_headings() -> bool {
    true
}

fn default_math_blocks() -> bool {
    true
}

fn default_paragraphs() -> bool {
    true
}

fn default_blockquotes() -> bool {
    true
}

fn default_require_sentence_capital() -> bool {
    true
}

fn default_ignore_link_urls() -> bool {
    true
}

fn default_atomic_spans() -> bool {
    true
}

fn default_reflow_break_code_spans() -> bool {
    true
}

impl Default for MD013Config {
    fn default() -> Self {
        Self {
            line_length: default_line_length(),
            code_blocks: default_code_blocks(),
            code_spans: default_code_spans(),
            tables: default_tables(),
            headings: default_headings(),
            math_blocks: default_math_blocks(),
            bracket_display_math: false,
            front_matter: false,
            paragraphs: default_paragraphs(),
            blockquotes: default_blockquotes(),
            strict: false,
            stern: false,
            ignore_link_urls: default_ignore_link_urls(),
            heading_line_length: None,
            code_block_line_length: None,
            reflow: false,
            reflow_mode: ReflowMode::default(),
            length_mode: LengthMode::default(),
            abbreviations: Vec::new(),
            link_text_punctuation: LinkTextPunctuation::default(),
            break_words: Vec::new(),
            require_sentence_capital: default_require_sentence_capital(),
            atomic_spans: default_atomic_spans(),
            reflow_break_link_text: false,
            reflow_sentence_double_space: false,
            reflow_break_code_spans: default_reflow_break_code_spans(),
            reflow_length_exemptions: false,
            dollar_math: None,
            cjk_soft_break: CjkSoftBreak::default(),
        }
    }
}

impl MD013Config {
    pub(super) fn sentence_syntax(
        &self,
        flavor: crate::config::MarkdownFlavor,
    ) -> crate::utils::text_reflow::SentenceSyntax {
        let dollar_math = self.dollar_math.unwrap_or_else(|| flavor.default_dollar_math());
        crate::utils::text_reflow::SentenceSyntax::new(
            self.link_text_punctuation,
            dollar_math,
            flavor.supports_attr_lists(),
        )
    }

    /// The attribute dialect sentence reflow must guard, if any. Under a
    /// strict dollar rule a sentence may end beside an attribute list, so a
    /// reflow can move the line an attribute list relies on.
    pub(super) fn sentence_attr_guard(
        &self,
        flavor: crate::config::MarkdownFlavor,
    ) -> Option<super::attr_guard::Dialect> {
        let sentences = matches!(
            self.reflow_mode,
            ReflowMode::SentencePerLine | ReflowMode::SemanticLineBreaks | ReflowMode::SentencePack
        );
        let dollar_math = self.sentence_syntax(flavor).dollar_math;
        let strict = dollar_math != crate::config::flavor::DollarMath::AnyPairOfDollarSigns;
        (sentences && strict)
            .then(|| super::attr_guard::Dialect::of(flavor, dollar_math))
            .flatten()
    }

    /// MD013's configuration for a document, with `[global] line-length` applied.
    ///
    /// `line-length` is spelled twice - once in `[global]`, once as an MD013
    /// option - and MD013 measures against the global setting when its own option
    /// is unset. Every reader of MD013's limit has to apply that or two parts of
    /// one run measure lines differently: MD060 and MD075 size tables against
    /// MD013's limit, the LSP's reflow action wraps to it, and `rumdl config`
    /// reports it. Each of those loaded the raw option and three of them then
    /// skipped the fallback, so a global `line-length = 100` wrapped paragraphs at
    /// 100 while tables were rebuilt for 80 and `rumdl config` answered 80.
    ///
    /// Loading through this function rather than through
    /// [`load_rule_config`](crate::rule_config_serde::load_rule_config) is what
    /// keeps them equal.
    pub fn from_document_config(config: &crate::config::Config) -> Self {
        let mut loaded = crate::rule_config_serde::load_rule_config::<Self>(config);
        if loaded.line_length_is_default() {
            loaded.line_length = config.global.line_length;
        }
        loaded.dollar_math = config.global.dollar_math;
        loaded
    }

    /// Whether `line-length` still holds the option's own default, which is what
    /// makes MD013 take the global setting instead.
    ///
    /// The test is on the value rather than on whether the key was written: an
    /// option set to the same number as the option's default is indistinguishable
    /// from an unset one, and the global then wins. That is long-standing
    /// behavior and is kept as it is; the point of naming it here is that every
    /// caller decides it the same way.
    pub fn line_length_is_default(&self) -> bool {
        self.line_length == default_line_length()
    }

    /// Effective line-length budget for heading lines.
    /// Falls back to `line_length` when `heading_line_length` is unset.
    pub fn effective_heading_line_length(&self) -> LineLength {
        self.heading_line_length.unwrap_or(self.line_length)
    }

    /// Effective line-length budget for fenced or indented code-block lines.
    /// Falls back to `line_length` when `code_block_line_length` is unset.
    pub fn effective_code_block_line_length(&self) -> LineLength {
        self.code_block_line_length.unwrap_or(self.line_length)
    }

    /// Smallest applicable line-length budget across all contexts. Used to
    /// pre-filter candidate lines: any line shorter than this can never
    /// violate, regardless of which context it falls under.
    pub fn min_effective_line_length(&self) -> LineLength {
        [
            Some(self.line_length),
            self.heading_line_length,
            self.code_block_line_length,
        ]
        .into_iter()
        .flatten()
        .filter(|l| !l.is_unlimited())
        .min_by_key(|l| l.get())
        .unwrap_or(LineLength::from_const(0))
    }

    /// Convert abbreviations Vec to Option for ReflowOptions
    /// Empty Vec means "use defaults only" so it maps to None
    pub fn abbreviations_for_reflow(&self) -> Option<Vec<String>> {
        if self.abbreviations.is_empty() {
            None
        } else {
            Some(self.abbreviations.clone())
        }
    }

    /// The checker's length exemptions, in the form reflow mirrors them.
    ///
    /// Empty unless `reflow_length_exemptions` opts in, and then derived from the
    /// very options the check path reads, so the two measures cannot drift.
    pub(crate) fn length_exemptions_for_reflow(&self) -> crate::utils::text_reflow::LengthExemptions {
        if !self.reflow_length_exemptions {
            return crate::utils::text_reflow::LengthExemptions::default();
        }
        crate::utils::text_reflow::LengthExemptions {
            link_urls: !self.strict && self.ignore_link_urls,
            code_spans: !self.code_spans,
        }
    }

    /// Map the configured length mode to the reflow engine's length mode.
    pub(crate) fn reflow_length_mode(&self) -> crate::utils::text_reflow::ReflowLengthMode {
        match self.length_mode {
            LengthMode::Chars => crate::utils::text_reflow::ReflowLengthMode::Chars,
            LengthMode::Visual => crate::utils::text_reflow::ReflowLengthMode::Visual,
            LengthMode::Bytes => crate::utils::text_reflow::ReflowLengthMode::Bytes,
        }
    }

    /// Build a `ReflowOptions` from this configuration.
    ///
    /// Converts reflow modes, widths, abbreviations and additional break words
    /// into the unified `ReflowOptions` type used by the reflow engine.
    pub fn to_reflow_options(&self) -> crate::utils::text_reflow::ReflowOptions {
        crate::utils::text_reflow::ReflowOptions {
            line_length: self.line_length.get(),
            break_on_sentences: true,
            preserve_breaks: false,
            sentence_per_line: self.reflow_mode == ReflowMode::SentencePerLine,
            sentence_pack: self.reflow_mode == ReflowMode::SentencePack,
            first_line_length: None,
            semantic_line_breaks: self.reflow_mode == ReflowMode::SemanticLineBreaks,
            abbreviations: self.abbreviations_for_reflow(),
            break_words: self.break_words.clone(),
            length_mode: self.reflow_length_mode(),
            attr_lists: false,
            myst_roles: false,
            require_sentence_capital: self.require_sentence_capital,
            link_text_punctuation: self.link_text_punctuation,
            max_list_continuation_indent: None,
            // No document context here (config-only), so shortcut references
            // stay atomic. The rule's fix path supplies the defined labels.
            defined_references: None,
            atomic_spans: self.atomic_spans,
            wrap_code_spans: self.reflow_break_code_spans,
            break_link_text: self.reflow_break_link_text,
            sentence_double_space: self.reflow_sentence_double_space,
            length_exemptions: self.length_exemptions_for_reflow(),
            cjk_soft_break: self.cjk_soft_break,
            dollar_math: self.dollar_math.unwrap_or_default(),
        }
    }
}

impl RuleConfig for MD013Config {
    const RULE_NAME: &'static str = "MD013";
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sentence_pack_config_round_trip_and_reflow_options() {
        for mode in ["sentence-pack", "sentence_pack"] {
            let config: MD013Config = toml::from_str(&format!(
                "reflow = true\nreflow-mode = \"{mode}\"\nline-length = 42\nabbreviations = [\"Acme\"]"
            ))
            .unwrap();
            assert_eq!(config.reflow_mode, ReflowMode::SentencePack);
            let serialized = toml::to_string(&config).unwrap();
            assert!(serialized.contains("reflow-mode = \"sentence-pack\""));
            assert_eq!(toml::from_str::<MD013Config>(&serialized).unwrap(), config);
            let options = config.to_reflow_options();
            assert!(options.sentence_pack);
            assert!(!options.sentence_per_line);
            assert!(!options.semantic_line_breaks);
            assert_eq!(options.line_length, 42);
            assert_eq!(options.abbreviations, Some(vec!["Acme".to_string()]));
        }
        assert!(!MD013Config::default().to_reflow_options().sentence_pack);
    }

    #[test]
    fn test_reflow_mode_deserialization_kebab_case() {
        // Test that kebab-case (official format) works
        // Note: field name is reflow-mode (kebab) due to struct-level rename_all
        let toml_str = r#"
            reflow-mode = "sentence-per-line"
        "#;
        let config: MD013Config = toml::from_str(toml_str).unwrap();
        assert_eq!(config.reflow_mode, ReflowMode::SentencePerLine);

        let toml_str = r#"
            reflow-mode = "default"
        "#;
        let config: MD013Config = toml::from_str(toml_str).unwrap();
        assert_eq!(config.reflow_mode, ReflowMode::Default);

        let toml_str = r#"
            reflow-mode = "normalize"
        "#;
        let config: MD013Config = toml::from_str(toml_str).unwrap();
        assert_eq!(config.reflow_mode, ReflowMode::Normalize);

        let toml_str = r#"
            reflow-mode = "semantic-line-breaks"
        "#;
        let config: MD013Config = toml::from_str(toml_str).unwrap();
        assert_eq!(config.reflow_mode, ReflowMode::SemanticLineBreaks);
    }

    #[test]
    fn test_reflow_mode_deserialization_snake_case_alias() {
        // Test that snake_case (alias for backwards compatibility) works
        // Both for the enum value AND potentially for the field name
        let toml_str = r#"
            reflow-mode = "sentence_per_line"
        "#;
        let config: MD013Config = toml::from_str(toml_str).unwrap();
        assert_eq!(config.reflow_mode, ReflowMode::SentencePerLine);

        let toml_str = r#"
            reflow-mode = "semantic_line_breaks"
        "#;
        let config: MD013Config = toml::from_str(toml_str).unwrap();
        assert_eq!(config.reflow_mode, ReflowMode::SemanticLineBreaks);
    }

    #[test]
    fn test_field_name_backwards_compatibility() {
        // Test that snake_case field names work (for backwards compatibility)
        // even though docs show kebab-case (like Ruff)
        let toml_str = r#"
            line_length = 100
            code_blocks = false
            reflow_mode = "sentence_per_line"
        "#;
        let config: MD013Config = toml::from_str(toml_str).unwrap();
        assert_eq!(config.line_length.get(), 100);
        assert!(!config.code_blocks);
        assert_eq!(config.reflow_mode, ReflowMode::SentencePerLine);

        // Also test mixed format (should work)
        let toml_str = r#"
            line-length = 100
            code_blocks = false
            reflow-mode = "normalize"
        "#;
        let config: MD013Config = toml::from_str(toml_str).unwrap();
        assert_eq!(config.line_length.get(), 100);
        assert!(!config.code_blocks);
        assert_eq!(config.reflow_mode, ReflowMode::Normalize);
    }

    #[test]
    fn test_reflow_mode_serialization() {
        // Test that serialization always uses kebab-case (primary format)
        let config = MD013Config {
            line_length: LineLength::from_const(80),
            code_blocks: true,
            code_spans: true,
            tables: true,
            headings: true,
            paragraphs: true,
            blockquotes: true,
            strict: false,
            stern: false,
            heading_line_length: None,
            code_block_line_length: None,
            reflow: true,
            reflow_mode: ReflowMode::SentencePerLine,
            length_mode: LengthMode::default(),
            abbreviations: Vec::new(),
            require_sentence_capital: true,
            ignore_link_urls: true,
            atomic_spans: true,
            ..Default::default()
        };

        let toml_str = toml::to_string(&config).unwrap();
        assert!(toml_str.contains("sentence-per-line"));
        assert!(!toml_str.contains("sentence_per_line"));

        // Test serialization of SemanticLineBreaks
        let config = MD013Config {
            reflow_mode: ReflowMode::SemanticLineBreaks,
            ..config
        };
        let toml_str = toml::to_string(&config).unwrap();
        assert!(toml_str.contains("semantic-line-breaks"));
        assert!(!toml_str.contains("semantic_line_breaks"));
    }

    #[test]
    fn test_reflow_mode_invalid_value() {
        // Test that invalid values fail deserialization
        let toml_str = r#"
            reflow-mode = "invalid_mode"
        "#;
        let result = toml::from_str::<MD013Config>(toml_str);
        assert!(result.is_err());
    }

    #[test]
    fn test_full_config_with_reflow_mode() {
        let toml_str = r#"
            line-length = 100
            code-blocks = false
            tables = false
            headings = true
            strict = true
            reflow = true
            reflow-mode = "sentence-per-line"
        "#;
        let config: MD013Config = toml::from_str(toml_str).unwrap();
        assert_eq!(config.line_length.get(), 100);
        assert!(!config.code_blocks);
        assert!(!config.tables);
        assert!(config.headings);
        assert!(config.strict);
        assert!(config.reflow);
        assert_eq!(config.reflow_mode, ReflowMode::SentencePerLine);
    }

    #[test]
    fn test_code_spans_default_true_and_parses() {
        assert!(MD013Config::default().code_spans, "code-spans defaults to true");

        let config: MD013Config = toml::from_str("code-spans = false").unwrap();
        assert!(!config.code_spans);
        // snake_case alias also works.
        let config: MD013Config = toml::from_str("code_spans = false").unwrap();
        assert!(!config.code_spans);
    }

    #[test]
    fn test_reflow_break_link_text_default_false_and_parses() {
        assert!(
            !MD013Config::default().reflow_break_link_text,
            "reflow-break-link-text defaults to false"
        );

        let config: MD013Config = toml::from_str("reflow-break-link-text = true").unwrap();
        assert!(config.reflow_break_link_text);
        // snake_case alias also works.
        let config: MD013Config = toml::from_str("reflow_break_link_text = true").unwrap();
        assert!(config.reflow_break_link_text);
    }

    #[test]
    fn test_reflow_sentence_double_space_default_false_and_parses() {
        assert!(
            !MD013Config::default().reflow_sentence_double_space,
            "reflow-sentence-double-space defaults to false"
        );
        assert!(!MD013Config::default().to_reflow_options().sentence_double_space);

        let config: MD013Config = toml::from_str("reflow-sentence-double-space = true").unwrap();
        assert!(config.reflow_sentence_double_space);
        assert!(config.to_reflow_options().sentence_double_space);
        // snake_case alias also works.
        let config: MD013Config = toml::from_str("reflow_sentence_double_space = true").unwrap();
        assert!(config.reflow_sentence_double_space);
    }

    #[test]
    fn test_reflow_break_code_spans_default_true_and_parses() {
        let default = MD013Config::default();
        assert!(
            default.reflow_break_code_spans,
            "reflow-break-code-spans defaults to true"
        );
        assert!(default.to_reflow_options().wrap_code_spans);

        let config: MD013Config = toml::from_str("reflow-break-code-spans = false").unwrap();
        assert!(!config.reflow_break_code_spans);
        assert!(!config.to_reflow_options().wrap_code_spans);
        // snake_case alias also works.
        let config: MD013Config = toml::from_str("reflow_break_code_spans = false").unwrap();
        assert!(!config.reflow_break_code_spans);

        // An omitted key keeps the default when other keys are present.
        let config: MD013Config = toml::from_str("atomic-spans = false").unwrap();
        assert!(config.reflow_break_code_spans);
    }

    #[test]
    fn test_paragraphs_default_true() {
        // Test that paragraphs defaults to true
        let config = MD013Config::default();
        assert!(config.paragraphs, "paragraphs should default to true");
    }

    #[test]
    fn test_paragraphs_deserialization_kebab_case() {
        // Test kebab-case (canonical format)
        let toml_str = r#"
            paragraphs = false
        "#;
        let config: MD013Config = toml::from_str(toml_str).unwrap();
        assert!(!config.paragraphs);
    }

    #[test]
    fn test_paragraphs_full_config() {
        // Test paragraphs in a full configuration with issue #121 use case
        let toml_str = r#"
            line-length = 80
            code-blocks = true
            tables = true
            headings = false
            paragraphs = false
            reflow = true
            reflow-mode = "sentence-per-line"
        "#;
        let config: MD013Config = toml::from_str(toml_str).unwrap();
        assert_eq!(config.line_length.get(), 80);
        assert!(config.code_blocks, "code-blocks should be true");
        assert!(config.tables, "tables should be true");
        assert!(!config.headings, "headings should be false");
        assert!(!config.paragraphs, "paragraphs should be false");
        assert!(config.reflow, "reflow should be true");
        assert_eq!(config.reflow_mode, ReflowMode::SentencePerLine);
    }

    /// Build a document configuration holding a `[global] line-length` and,
    /// optionally, an MD013 section that sets its own.
    fn document_config(global: usize, md013: Option<usize>) -> crate::config::Config {
        let mut config = crate::config::Config::default();
        config.global.line_length = LineLength::new(global);
        if let Some(value) = md013 {
            let rule = config.rules.entry("MD013".to_string()).or_default();
            rule.values
                .insert("line-length".to_string(), toml::Value::Integer(value as i64));
        }
        config
    }

    #[test]
    fn test_from_document_config_takes_the_global_line_length_when_md013_sets_none() {
        assert_eq!(
            MD013Config::from_document_config(&document_config(100, None))
                .line_length
                .get(),
            100
        );
    }

    #[test]
    fn test_from_document_config_keeps_md013s_own_line_length() {
        assert_eq!(
            MD013Config::from_document_config(&document_config(100, Some(120)))
                .line_length
                .get(),
            120
        );
    }

    /// An option written with the option's own default is indistinguishable from
    /// an unset one, so the global still wins. Long-standing behavior; pinned so
    /// a caller that reports the limit reports this case the same way the rule
    /// enforces it.
    #[test]
    fn test_from_document_config_treats_md013s_default_value_as_unset() {
        assert_eq!(
            MD013Config::from_document_config(&document_config(100, Some(80)))
                .line_length
                .get(),
            100
        );
    }

    #[test]
    fn test_abbreviations_for_reflow_empty_vec() {
        // Empty vec means "use defaults only" -> returns None
        let config = MD013Config {
            abbreviations: Vec::new(),
            ..Default::default()
        };
        assert!(
            config.abbreviations_for_reflow().is_none(),
            "Empty abbreviations should return None for reflow"
        );
    }

    #[test]
    fn test_abbreviations_for_reflow_with_custom() {
        // Non-empty vec means "use these custom abbreviations" -> returns Some
        let config = MD013Config {
            abbreviations: vec!["Corp".to_string(), "Inc".to_string()],
            ..Default::default()
        };
        let result = config.abbreviations_for_reflow();
        assert!(result.is_some(), "Custom abbreviations should return Some");
        let abbrevs = result.unwrap();
        assert_eq!(abbrevs.len(), 2);
        assert!(abbrevs.contains(&"Corp".to_string()));
        assert!(abbrevs.contains(&"Inc".to_string()));
    }

    #[test]
    fn cjk_soft_break_defaults_to_space_and_reaches_reflow_options() {
        let config: MD013Config = toml::from_str("").unwrap();
        assert_eq!(config.cjk_soft_break, CjkSoftBreak::Space);

        for toml_str in [r#"cjk-soft-break = "join""#, r#"cjk_soft_break = "join""#] {
            let config: MD013Config = toml::from_str(toml_str).unwrap();
            assert_eq!(config.cjk_soft_break, CjkSoftBreak::Join, "{toml_str}");
            // The LSP reflow action builds its options through this function.
            assert_eq!(config.to_reflow_options().cjk_soft_break, CjkSoftBreak::Join);
        }

        let config: MD013Config = toml::from_str(r#"cjk-soft-break = "space""#).unwrap();
        assert_eq!(config.cjk_soft_break, CjkSoftBreak::Space);
        assert!(toml::from_str::<MD013Config>(r#"cjk-soft-break = "remove""#).is_err());
    }

    #[test]
    fn frontmatter_spellings_round_trip_to_the_canonical_name() {
        assert!(!MD013Config::default().front_matter);
        for key in ["frontmatter", "front-matter", "front_matter"] {
            for enabled in [false, true] {
                let config: MD013Config = toml::from_str(&format!("{key} = {enabled}")).unwrap();
                assert_eq!(config.front_matter, enabled, "{key}");
                let serialized = toml::to_string(&config).unwrap();
                let table: toml::Table = toml::from_str(&serialized).unwrap();
                assert_eq!(table["frontmatter"].as_bool(), Some(enabled));
                assert!(!table.contains_key("front-matter"));
                assert!(!table.contains_key("front_matter"));
                assert_eq!(toml::from_str::<MD013Config>(&serialized).unwrap(), config);
            }
        }
    }
}
