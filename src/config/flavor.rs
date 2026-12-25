use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

/// Canonical values shown in user-facing configuration diagnostics, wherever a
/// flavor name was rejected: a config file's `[per-file-flavor]` and the
/// command line's own overrides answer with the same list.
pub const CANONICAL_MARKDOWN_FLAVORS: &str =
    "standard, mkdocs, mdx, pandoc, quarto, obsidian, kramdown, azure_devops, myst, hugo, mdg, gh-aw";

// ============================================================================
// Typestate markers for configuration pipeline
// ============================================================================

/// Marker type for configuration that has been loaded but not yet validated.
/// This is the initial state after `load_with_discovery()`.
#[derive(Debug, Clone, Copy, Default)]
pub struct ConfigLoaded;

/// Marker type for configuration that has been validated.
/// Only validated configs can be converted to `Config`.
#[derive(Debug, Clone, Copy, Default)]
pub struct ConfigValidated;

/// Markdown flavor/dialect enumeration
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum MarkdownFlavor {
    /// Standard Markdown without flavor-specific adjustments
    #[serde(
        rename = "standard",
        alias = "none",
        alias = "",
        alias = "gfm",
        alias = "github",
        alias = "commonmark"
    )]
    #[default]
    Standard,
    /// MkDocs flavor with auto-reference support
    #[serde(rename = "mkdocs")]
    MkDocs,
    /// MDX flavor with JSX and ESM support (.mdx files)
    #[serde(rename = "mdx")]
    MDX,
    /// Pandoc Markdown — fenced divs, attribute lists, citations, definition
    /// lists, math, and other Pandoc-specific syntax.
    #[serde(rename = "pandoc")]
    Pandoc,
    /// Quarto/RMarkdown flavor for scientific publishing (.qmd, .Rmd files)
    #[serde(rename = "quarto", alias = "qmd", alias = "rmd", alias = "rmarkdown")]
    Quarto,
    /// Obsidian flavor with tag syntax support (#tagname as tags, not headings)
    #[serde(rename = "obsidian")]
    Obsidian,
    /// Kramdown flavor for Jekyll sites with IAL, ALD, and extension block support
    #[serde(rename = "kramdown", alias = "jekyll")]
    Kramdown,
    /// Azure DevOps flavor — treats `:::lang` blocks as opaque code fences
    #[serde(rename = "azure_devops", alias = "azure-devops", alias = "azure", alias = "ado")]
    AzureDevOps,
    /// MyST (Markedly Structured Text) flavor — directives, roles, dollar math, % comments
    #[serde(rename = "myst", alias = "mystmd")]
    MyST,
    /// Hugo flavor — GFM plus Goldmark block attribute lists (`{class="a" id="b"}`)
    #[serde(rename = "hugo", alias = "goldmark")]
    Hugo,
    /// Markdown with Gherkin (MDG) flavor for executable specifications (`.feature.md` files)
    #[serde(rename = "mdg", alias = "markdown_with_gherkin")]
    MDG,
    /// GitHub Agentic Workflows — YAML frontmatter and Handlebars-style control directives
    #[serde(rename = "gh-aw")]
    GhAw,
}

/// Custom JSON schema for MarkdownFlavor: the names and aliases worth suggesting.
/// `config::schema_gen` adds the other spellings that load.
fn markdown_flavor_schema(_gen: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({
        "description": "Markdown flavor/dialect. Accepts: standard, gfm, mkdocs, mdx, pandoc, quarto, obsidian, kramdown, azure_devops, myst, hugo, mdg, gh-aw (preview). Aliases: commonmark/github map to standard, qmd/rmd/rmarkdown map to quarto, jekyll maps to kramdown, azure-devops/azure/ado map to azure_devops, mystmd maps to myst, goldmark maps to hugo, markdown_with_gherkin maps to mdg. Names match in any case.",
        "type": "string",
        "enum": ["standard", "gfm", "github", "commonmark", "mkdocs", "mdx", "pandoc", "quarto", "qmd", "rmd", "rmarkdown", "obsidian", "kramdown", "jekyll", "azure_devops", "azure-devops", "azure", "ado", "myst", "mystmd", "hugo", "goldmark", "mdg", "markdown_with_gherkin", "gh-aw"]
    })
}

impl schemars::JsonSchema for MarkdownFlavor {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        std::borrow::Cow::Borrowed("MarkdownFlavor")
    }

    fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        markdown_flavor_schema(generator)
    }
}

impl schemars::JsonSchema for DollarMath {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        std::borrow::Cow::Borrowed("DollarMath")
    }

    fn json_schema(_generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "type": "string",
            "enum": ["any-pair-of-dollar-signs", "pandoc", "arithmatex"]
        })
    }
}

impl fmt::Display for MarkdownFlavor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MarkdownFlavor::Standard => write!(f, "standard"),
            MarkdownFlavor::MkDocs => write!(f, "mkdocs"),
            MarkdownFlavor::MDX => write!(f, "mdx"),
            MarkdownFlavor::Pandoc => write!(f, "pandoc"),
            MarkdownFlavor::Quarto => write!(f, "quarto"),
            MarkdownFlavor::Obsidian => write!(f, "obsidian"),
            MarkdownFlavor::Kramdown => write!(f, "kramdown"),
            MarkdownFlavor::AzureDevOps => write!(f, "azure_devops"),
            MarkdownFlavor::MyST => write!(f, "myst"),
            MarkdownFlavor::Hugo => write!(f, "hugo"),
            MarkdownFlavor::MDG => write!(f, "mdg"),
            MarkdownFlavor::GhAw => write!(f, "gh-aw"),
        }
    }
}

impl FromStr for MarkdownFlavor {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.to_lowercase().as_str() {
            "standard" | "" | "none" => Ok(MarkdownFlavor::Standard),
            "mkdocs" => Ok(MarkdownFlavor::MkDocs),
            "mdx" => Ok(MarkdownFlavor::MDX),
            "pandoc" => Ok(MarkdownFlavor::Pandoc),
            "quarto" | "qmd" | "rmd" | "rmarkdown" => Ok(MarkdownFlavor::Quarto),
            "obsidian" => Ok(MarkdownFlavor::Obsidian),
            "kramdown" | "jekyll" => Ok(MarkdownFlavor::Kramdown),
            "azure_devops" | "azure-devops" | "azure" | "ado" => Ok(MarkdownFlavor::AzureDevOps),
            "myst" | "mystmd" => Ok(MarkdownFlavor::MyST),
            "hugo" | "goldmark" => Ok(MarkdownFlavor::Hugo),
            // GFM and CommonMark are aliases for Standard since the base parser
            // (pulldown-cmark) already supports GFM extensions (tables, task lists,
            // strikethrough, autolinks, etc.) which are a superset of CommonMark
            "gfm" | "github" | "commonmark" => Ok(MarkdownFlavor::Standard),
            "mdg" | "markdown_with_gherkin" => Ok(MarkdownFlavor::MDG),
            "gh-aw" => Ok(MarkdownFlavor::GhAw),
            _ => Err(format!("Unknown markdown flavor: {s}")),
        }
    }
}

/// Rule for deciding when a pair of `$` delimiters is an inline-math span.
///
/// CommonMark has no math syntax, so dialects disagree on whether prose such as
/// "costs $5 to $10" contains a math span. This only affects code that must keep
/// a math span unbroken (for example MD013 reflow).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum DollarMath {
    /// Any `$...$` pair is math, as long as neither `$` touches another `$`.
    /// This is the long-standing behavior and the default for every flavor.
    #[default]
    AnyPairOfDollarSigns,
    /// Pandoc `tex_math_dollars`: the opening `$` is followed by a non-space,
    /// the closing `$` is preceded by a non-space and not followed by a digit.
    Pandoc,
    /// Python-Markdown `pymdownx.arithmatex` with `smart_dollar`: the opening `$`
    /// is followed by a non-space and the closing `$` is preceded by a non-space.
    Arithmatex,
}

impl FromStr for DollarMath {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.to_lowercase().as_str() {
            "any-pair-of-dollar-signs" => Ok(Self::AnyPairOfDollarSigns),
            "pandoc" => Ok(Self::Pandoc),
            "arithmatex" => Ok(Self::Arithmatex),
            _ => Err(format!(
                "Unknown dollar-math value: {s} (expected any-pair-of-dollar-signs, pandoc or arithmatex)"
            )),
        }
    }
}

impl fmt::Display for DollarMath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::AnyPairOfDollarSigns => "any-pair-of-dollar-signs",
            Self::Pandoc => "pandoc",
            Self::Arithmatex => "arithmatex",
        })
    }
}

impl DollarMath {
    /// Regex matching one inline-math span under this rule. Display math (`$$`)
    /// is never matched.
    pub fn inline_math_regex(self) -> &'static fancy_regex::Regex {
        use std::sync::LazyLock;
        static ANY: LazyLock<fancy_regex::Regex> =
            LazyLock::new(|| fancy_regex::Regex::new(r"(?<!\$)\$(?!\$)([^\$]+)\$(?!\$)").unwrap());
        static PANDOC: LazyLock<fancy_regex::Regex> =
            LazyLock::new(|| fancy_regex::Regex::new(r"(?<!\$)\$(?![\$\s])([^\$]+)(?<!\s)\$(?![\$0-9])").unwrap());
        static ARITH: LazyLock<fancy_regex::Regex> =
            LazyLock::new(|| fancy_regex::Regex::new(r"(?<!\$)\$(?![\$\s])([^\$]+)(?<!\s)\$(?!\$)").unwrap());
        match self {
            Self::AnyPairOfDollarSigns => &ANY,
            Self::Pandoc => &PANDOC,
            Self::Arithmatex => &ARITH,
        }
    }
}

impl MarkdownFlavor {
    /// Rule for `$...$` inline math when `[global] dollar-math` is unset.
    ///
    /// Every flavor maps to the current behavior, so adding the option changes
    /// nothing. A flavor can be switched here later without touching callers.
    pub fn default_dollar_math(self) -> DollarMath {
        DollarMath::AnyPairOfDollarSigns
    }

    /// Detect flavor from file extension
    pub fn from_extension(ext: &str) -> Self {
        match ext.to_lowercase().as_str() {
            "mdx" => Self::MDX,
            "qmd" => Self::Quarto,
            "rmd" => Self::Quarto,
            "kramdown" => Self::Kramdown,
            _ => Self::Standard,
        }
    }

    /// Detect flavor from file path
    pub fn from_path(path: &std::path::Path) -> Self {
        if path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.to_ascii_lowercase().ends_with(".feature.md"))
        {
            return Self::MDG;
        }

        path.extension()
            .and_then(|e| e.to_str())
            .map_or(Self::Standard, Self::from_extension)
    }

    /// Check if this flavor supports ESM imports/exports (MDX-specific)
    pub fn supports_esm_blocks(self) -> bool {
        matches!(self, Self::MDX)
    }

    /// Check if this flavor supports JSX components (MDX-specific)
    pub fn supports_jsx(self) -> bool {
        matches!(self, Self::MDX)
    }

    /// Check if this flavor supports kramdown syntax (IALs, ALDs, extension blocks)
    pub fn supports_kramdown_syntax(self) -> bool {
        matches!(self, Self::Kramdown)
    }

    /// Check if this flavor supports attribute lists ({#id .class key="value"})
    pub fn supports_attr_lists(self) -> bool {
        matches!(self, Self::MkDocs | Self::Kramdown | Self::Hugo)
    }

    /// Check if this flavor requires strict (≥4-space) list continuation indent.
    ///
    /// Python-Markdown (used by MkDocs) requires 4-space indentation for ordered
    /// list continuation content, regardless of marker width.
    pub fn requires_strict_list_indent(self) -> bool {
        matches!(self, Self::MkDocs)
    }

    /// True for any flavor that includes Pandoc-style syntax — fenced divs,
    /// attribute lists, citations, definition lists, math, raw blocks.
    /// Use this to gate behavior shared by both Pandoc and Quarto users.
    pub fn is_pandoc_compatible(self) -> bool {
        matches!(self, Self::Pandoc | Self::Quarto)
    }

    /// Get a human-readable name for this flavor
    pub fn name(self) -> &'static str {
        match self {
            Self::Standard => "Standard",
            Self::MkDocs => "MkDocs",
            Self::MDX => "MDX",
            Self::Pandoc => "Pandoc",
            Self::Quarto => "Quarto",
            Self::Obsidian => "Obsidian",
            Self::Kramdown => "Kramdown",
            Self::AzureDevOps => "AzureDevOps",
            Self::MyST => "MyST",
            Self::Hugo => "Hugo",
            Self::MDG => "Markdown with Gherkin",
            Self::GhAw => "GitHub Agentic Workflows",
        }
    }

    /// True only for Azure DevOps flavor, which uses `:::lang` as a code fence.
    pub fn supports_colon_code_fences(self) -> bool {
        matches!(self, Self::AzureDevOps)
    }

    /// True for MyST flavor — supports directive syntax (backtick and colon fences with `{name}`)
    pub fn supports_myst_directives(self) -> bool {
        matches!(self, Self::MyST)
    }

    /// True for MyST flavor — supports role syntax (`{role}`content``)
    pub fn supports_myst_roles(self) -> bool {
        matches!(self, Self::MyST)
    }

    /// True for MyST flavor — supports `%` line comments
    pub fn supports_myst_comments(self) -> bool {
        matches!(self, Self::MyST)
    }

    /// True for MyST flavor - supports `(label)=` targets and `+++` block breaks
    pub fn supports_myst_targets(self) -> bool {
        matches!(self, Self::MyST)
    }
}

/// Normalizes configuration keys (rule names, option names) to lowercase kebab-case.
pub fn normalize_key(key: &str) -> String {
    // If the key looks like a rule name (e.g., MD013), uppercase it
    if key.len() == 5 && key.to_ascii_lowercase().starts_with("md") && key[2..].chars().all(|c| c.is_ascii_digit()) {
        key.to_ascii_uppercase()
    } else {
        key.replace('_', "-").to_ascii_lowercase()
    }
}

/// The warning for a per-file-ignores pattern that contains a comma but no braces.
/// This is a common mistake where users expect "A.md,B.md" to match both files,
/// but glob syntax requires "{A.md,B.md}" for brace expansion.
///
/// The pattern is a key out of the config file, so for one reached through
/// `extends` it is named rather than shown, and the suggestion that would have
/// rewritten it becomes a description of the rewrite.
pub(super) fn comma_without_brace_warning(pattern: &str, config_file: super::types::ConfigRef<'_>) -> Option<String> {
    if !pattern.contains(',') || pattern.contains('{') {
        return None;
    }
    Some(if config_file.may_quote_contents() {
        format!(
            "Pattern \"{pattern}\" in {config_file} contains a comma but no braces. To match multiple files, \
             use brace expansion: \"{{{pattern}}}\", or use separate entries for each file."
        )
    } else {
        format!(
            "A pattern in {config_file} contains a comma but no braces. To match multiple files, wrap the \
             pattern in braces for brace expansion, or use separate entries for each file."
        )
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_flavor_defaults_to_any_pair_of_dollar_signs() {
        // Regression pin: adding the dollar-math option must not change any flavor's behavior.
        for f in [
            MarkdownFlavor::Standard,
            MarkdownFlavor::MkDocs,
            MarkdownFlavor::MDX,
            MarkdownFlavor::Pandoc,
            MarkdownFlavor::Quarto,
            MarkdownFlavor::Obsidian,
            MarkdownFlavor::Kramdown,
            MarkdownFlavor::AzureDevOps,
            MarkdownFlavor::MyST,
            MarkdownFlavor::Hugo,
            MarkdownFlavor::MDG,
            MarkdownFlavor::GhAw,
        ] {
            assert_eq!(f.default_dollar_math(), DollarMath::AnyPairOfDollarSigns, "{f:?}");
        }
    }

    #[test]
    fn dollar_math_parses_kebab_case_values() {
        assert_eq!(
            "any-pair-of-dollar-signs".parse::<DollarMath>().unwrap(),
            DollarMath::AnyPairOfDollarSigns
        );
        assert_eq!("pandoc".parse::<DollarMath>().unwrap(), DollarMath::Pandoc);
        assert_eq!("arithmatex".parse::<DollarMath>().unwrap(), DollarMath::Arithmatex);
        assert!("lenient".parse::<DollarMath>().is_err());
    }

    use super::*;

    /// Every MarkdownFlavor variant must produce a lowercase, unquoted string via Display.
    /// This guards against new variants being added without a matching Display arm,
    /// and against the Display impl regressing to Debug-style output (e.g. "Standard").
    #[test]
    fn test_display_all_variants_are_lowercase() {
        let cases = [
            (MarkdownFlavor::Standard, "standard"),
            (MarkdownFlavor::MkDocs, "mkdocs"),
            (MarkdownFlavor::MDX, "mdx"),
            (MarkdownFlavor::Pandoc, "pandoc"),
            (MarkdownFlavor::Quarto, "quarto"),
            (MarkdownFlavor::Obsidian, "obsidian"),
            (MarkdownFlavor::Kramdown, "kramdown"),
            (MarkdownFlavor::AzureDevOps, "azure_devops"),
            (MarkdownFlavor::MyST, "myst"),
            (MarkdownFlavor::Hugo, "hugo"),
            (MarkdownFlavor::MDG, "mdg"),
            (MarkdownFlavor::GhAw, "gh-aw"),
        ];
        assert_eq!(
            cases.iter().map(|(_, name)| *name).collect::<Vec<_>>().join(", "),
            CANONICAL_MARKDOWN_FLAVORS,
            "user-facing canonical flavor diagnostics drifted from the enum matrix"
        );
        for (variant, expected) in cases {
            let displayed = variant.to_string();
            assert_eq!(
                displayed, expected,
                "MarkdownFlavor::{variant:?} Display should produce \"{expected}\", got \"{displayed}\""
            );
            // Must be lowercase — no uppercase letters anywhere
            assert!(
                displayed.chars().all(|c| !c.is_ascii_uppercase()),
                "MarkdownFlavor::{variant:?} Display must be entirely lowercase, got \"{displayed}\""
            );
        }
    }

    /// Display output must round-trip through FromStr — every variant's Display string
    /// must parse back to the same variant.
    #[test]
    fn test_display_round_trips_through_from_str() {
        let variants = [
            MarkdownFlavor::Standard,
            MarkdownFlavor::MkDocs,
            MarkdownFlavor::MDX,
            MarkdownFlavor::Pandoc,
            MarkdownFlavor::Quarto,
            MarkdownFlavor::Obsidian,
            MarkdownFlavor::Kramdown,
            MarkdownFlavor::AzureDevOps,
            MarkdownFlavor::MyST,
            MarkdownFlavor::Hugo,
            MarkdownFlavor::MDG,
            MarkdownFlavor::GhAw,
        ];
        for variant in variants {
            let displayed = variant.to_string();
            let parsed: MarkdownFlavor = displayed
                .parse()
                .unwrap_or_else(|e| panic!("Display string \"{displayed}\" for {variant:?} failed to parse back: {e}"));
            assert_eq!(
                parsed, variant,
                "Display(\"{displayed}\") for {variant:?} round-trips to a different variant: {parsed:?}"
            );
        }
    }

    #[test]
    fn test_pandoc_from_str() {
        assert_eq!("pandoc".parse::<MarkdownFlavor>().unwrap(), MarkdownFlavor::Pandoc);
        assert_eq!("PANDOC".parse::<MarkdownFlavor>().unwrap(), MarkdownFlavor::Pandoc);
    }

    #[test]
    fn test_pandoc_name_and_display() {
        assert_eq!(MarkdownFlavor::Pandoc.name(), "Pandoc");
        assert_eq!(MarkdownFlavor::Pandoc.to_string(), "pandoc");
    }

    #[test]
    fn test_from_extension_does_not_auto_detect_pandoc() {
        // Pandoc files use .md — must NOT auto-detect to Pandoc.
        assert_eq!(MarkdownFlavor::from_extension("md"), MarkdownFlavor::Standard);
        assert_eq!(MarkdownFlavor::from_extension("markdown"), MarkdownFlavor::Standard);
    }

    #[test]
    fn test_from_path_does_not_auto_detect_gh_aw() {
        use std::path::Path;

        assert_eq!(
            MarkdownFlavor::from_path(Path::new(".github/workflows/triage.md")),
            MarkdownFlavor::Standard
        );
    }

    #[test]
    fn test_gh_aw_name_and_serde() {
        assert_eq!("GH-AW".parse::<MarkdownFlavor>().unwrap(), MarkdownFlavor::GhAw);
        assert_eq!(MarkdownFlavor::GhAw.name(), "GitHub Agentic Workflows");
        assert_eq!(
            toml::Value::try_from(MarkdownFlavor::GhAw).unwrap().as_str(),
            Some("gh-aw")
        );
    }

    #[test]
    fn test_mdg_aliases_and_name() {
        assert_eq!("MDG".parse::<MarkdownFlavor>().unwrap(), MarkdownFlavor::MDG);
        assert_eq!(
            "markdown_with_gherkin".parse::<MarkdownFlavor>().unwrap(),
            MarkdownFlavor::MDG
        );
        assert_eq!(MarkdownFlavor::MDG.name(), "Markdown with Gherkin");
    }

    #[test]
    fn documented_flavor_aliases_deserialize() {
        assert_eq!(
            MarkdownFlavor::deserialize(toml::Value::String("gfm".to_string())).ok(),
            Some(MarkdownFlavor::Standard)
        );
        assert_eq!(
            MarkdownFlavor::deserialize(toml::Value::String("qmd".to_string())).ok(),
            Some(MarkdownFlavor::Quarto)
        );
        assert_eq!(
            MarkdownFlavor::deserialize(toml::Value::String("jekyll".to_string())).ok(),
            Some(MarkdownFlavor::Kramdown)
        );
    }

    #[test]
    fn test_mdg_serde_names() {
        assert_eq!(
            MarkdownFlavor::deserialize(toml::Value::String("markdown_with_gherkin".to_string())).unwrap(),
            MarkdownFlavor::MDG
        );
        assert_eq!(
            toml::Value::try_from(MarkdownFlavor::MDG).unwrap().as_str(),
            Some("mdg")
        );
    }

    #[test]
    fn test_from_path_detects_feature_md_compound_suffix() {
        use std::path::Path;

        assert_eq!(
            MarkdownFlavor::from_path(Path::new("features/login.feature.md")),
            MarkdownFlavor::MDG
        );
        assert_eq!(
            MarkdownFlavor::from_path(Path::new("features/login.FEATURE.MD")),
            MarkdownFlavor::MDG
        );
        assert_eq!(
            MarkdownFlavor::from_path(Path::new("README.md")),
            MarkdownFlavor::Standard
        );
        assert_eq!(
            MarkdownFlavor::from_path(Path::new("features/login.feature.markdown")),
            MarkdownFlavor::Standard
        );
    }

    #[test]
    fn test_is_pandoc_compatible() {
        assert!(MarkdownFlavor::Pandoc.is_pandoc_compatible());
        assert!(MarkdownFlavor::Quarto.is_pandoc_compatible());

        assert!(!MarkdownFlavor::Standard.is_pandoc_compatible());
        assert!(!MarkdownFlavor::MkDocs.is_pandoc_compatible());
        assert!(!MarkdownFlavor::MDX.is_pandoc_compatible());
        assert!(!MarkdownFlavor::Obsidian.is_pandoc_compatible());
        assert!(!MarkdownFlavor::Kramdown.is_pandoc_compatible());
    }

    #[test]
    fn test_azure_devops_from_str() {
        assert_eq!(
            "azure_devops".parse::<MarkdownFlavor>().unwrap(),
            MarkdownFlavor::AzureDevOps
        );
        assert_eq!("azure".parse::<MarkdownFlavor>().unwrap(), MarkdownFlavor::AzureDevOps);
        assert_eq!("ado".parse::<MarkdownFlavor>().unwrap(), MarkdownFlavor::AzureDevOps);
        assert_eq!(
            "AZURE_DEVOPS".parse::<MarkdownFlavor>().unwrap(),
            MarkdownFlavor::AzureDevOps
        );
    }

    #[test]
    fn test_azure_devops_display_and_round_trip() {
        assert_eq!(MarkdownFlavor::AzureDevOps.to_string(), "azure_devops");
        let parsed: MarkdownFlavor = "azure_devops".parse().unwrap();
        assert_eq!(parsed, MarkdownFlavor::AzureDevOps);
    }

    #[test]
    fn test_supports_colon_code_fences() {
        assert!(MarkdownFlavor::AzureDevOps.supports_colon_code_fences());
        assert!(!MarkdownFlavor::Standard.supports_colon_code_fences());
        assert!(!MarkdownFlavor::MkDocs.supports_colon_code_fences());
        assert!(!MarkdownFlavor::MDX.supports_colon_code_fences());
        assert!(!MarkdownFlavor::Pandoc.supports_colon_code_fences());
        assert!(!MarkdownFlavor::Quarto.supports_colon_code_fences());
        assert!(!MarkdownFlavor::Obsidian.supports_colon_code_fences());
        assert!(!MarkdownFlavor::Kramdown.supports_colon_code_fences());
        assert!(!MarkdownFlavor::MyST.supports_colon_code_fences());
    }

    #[test]
    fn test_azure_devops_not_pandoc_compatible() {
        assert!(!MarkdownFlavor::AzureDevOps.is_pandoc_compatible());
    }

    #[test]
    fn test_display_all_variants_covers_azure_devops() {
        let displayed = MarkdownFlavor::AzureDevOps.to_string();
        assert!(displayed.chars().all(|c| !c.is_ascii_uppercase()));
    }

    #[test]
    fn test_myst_from_str() {
        assert_eq!("myst".parse::<MarkdownFlavor>().unwrap(), MarkdownFlavor::MyST);
        assert_eq!("MYST".parse::<MarkdownFlavor>().unwrap(), MarkdownFlavor::MyST);
        assert_eq!("mystmd".parse::<MarkdownFlavor>().unwrap(), MarkdownFlavor::MyST);
    }

    #[test]
    fn test_myst_display_and_round_trip() {
        assert_eq!(MarkdownFlavor::MyST.to_string(), "myst");
        let parsed: MarkdownFlavor = "myst".parse().unwrap();
        assert_eq!(parsed, MarkdownFlavor::MyST);
    }

    #[test]
    fn test_myst_capabilities() {
        assert!(MarkdownFlavor::MyST.supports_myst_directives());
        assert!(MarkdownFlavor::MyST.supports_myst_roles());
        assert!(MarkdownFlavor::MyST.supports_myst_comments());
        assert!(MarkdownFlavor::MyST.supports_myst_targets());
        assert!(!MarkdownFlavor::MyST.is_pandoc_compatible());
        assert!(!MarkdownFlavor::MyST.supports_colon_code_fences());
        assert!(!MarkdownFlavor::MyST.supports_jsx());

        assert!(!MarkdownFlavor::Standard.supports_myst_directives());
        assert!(!MarkdownFlavor::Standard.supports_myst_roles());
        assert!(!MarkdownFlavor::Standard.supports_myst_comments());
    }

    #[test]
    fn test_myst_name() {
        assert_eq!(MarkdownFlavor::MyST.name(), "MyST");
    }

    #[test]
    fn test_hugo_from_str() {
        assert_eq!("hugo".parse::<MarkdownFlavor>().unwrap(), MarkdownFlavor::Hugo);
        assert_eq!("HUGO".parse::<MarkdownFlavor>().unwrap(), MarkdownFlavor::Hugo);
        assert_eq!("goldmark".parse::<MarkdownFlavor>().unwrap(), MarkdownFlavor::Hugo);
    }

    #[test]
    fn test_hugo_display_name_and_round_trip() {
        assert_eq!(MarkdownFlavor::Hugo.to_string(), "hugo");
        assert_eq!(MarkdownFlavor::Hugo.name(), "Hugo");
        let parsed: MarkdownFlavor = "hugo".parse().unwrap();
        assert_eq!(parsed, MarkdownFlavor::Hugo);
    }

    #[test]
    fn test_hugo_supports_attr_lists() {
        // Hugo/Goldmark supports block attribute lists like MkDocs and Kramdown.
        assert!(MarkdownFlavor::Hugo.supports_attr_lists());
        assert!(MarkdownFlavor::MkDocs.supports_attr_lists());
        assert!(MarkdownFlavor::Kramdown.supports_attr_lists());

        // Standard Markdown does not: there, `{class="a"}` is literal text.
        assert!(!MarkdownFlavor::Standard.supports_attr_lists());
        assert!(!MarkdownFlavor::Pandoc.supports_attr_lists());

        // Hugo is otherwise plain GFM.
        assert!(!MarkdownFlavor::Hugo.is_pandoc_compatible());
        assert!(!MarkdownFlavor::Hugo.supports_myst_directives());
        assert!(!MarkdownFlavor::Hugo.supports_colon_code_fences());
    }
}
