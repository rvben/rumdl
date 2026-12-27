//! Rule MD102: links must not cross a configured boundary.
//!
//! A boundary names `source` files and `deny` targets. A local link from a
//! source file to a denied target is reported. The links and their targets are
//! the ones MD057 finds. The rule reads MD057's link candidates, its toggles
//! and its resolver, also when MD057 is disabled.

use crate::config::{Config, WITHHELD};
use crate::lint_context::{LinkTargetPolicy, LintContext};
use crate::rule::{CrossFileScope, FixCapability, LintError, LintResult, LintWarning, Rule, RuleCategory, Severity};
use crate::rule_config_serde::RuleConfig;
use crate::rules::md057_existing_relative_links::{begin_resolution_scope, contribute_link_targets, link_candidates};
use crate::rules::{LinkResolution, LinkResolver, MD057Config, TargetOrigin};
use crate::workspace_index::FileIndex;
use globset::GlobMatcher;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// One boundary: the files in `source` must not link to the targets in `deny`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default, schemars::JsonSchema)]
#[serde(default, rename_all = "kebab-case")]
#[schemars(transform = require_source_and_deny)]
pub struct BoundaryConfig {
    /// Globs for the files whose links the boundary checks, relative to the
    /// project root. The same dialect as `per-file-flavor`.
    #[schemars(length(min = 1))]
    pub source: Vec<String>,
    /// Globs for the link targets that the source files must not link to,
    /// relative to the project root. A link to a directory matches the
    /// directory and the files below it.
    #[schemars(length(min = 1))]
    pub deny: Vec<String>,
    /// Why the boundary exists. The warning shows it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// `serde` fills a missing `source` or `deny` with an empty list, and a boundary with an
/// empty list is not applied. The schema asks for both and offers no default.
fn require_source_and_deny(schema: &mut schemars::Schema) {
    let required = ["source", "deny"];
    schema.insert("required".to_string(), serde_json::json!(required));
    if let Some(properties) = schema.get_mut("properties").and_then(serde_json::Value::as_object_mut) {
        for key in required {
            if let Some(property) = properties.get_mut(key).and_then(serde_json::Value::as_object_mut) {
                property.remove("default");
            }
        }
    }
}

/// Configuration for MD102.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default, schemars::JsonSchema)]
#[serde(default, rename_all = "kebab-case")]
pub struct MD102Config {
    /// The boundaries. A link gets one warning, from the first boundary in
    /// this order that it crosses.
    pub boundaries: Vec<BoundaryConfig>,
}

impl RuleConfig for MD102Config {
    const RULE_NAME: &'static str = "MD102";

    fn for_query(config: &Config, _field: Option<&str>) -> Option<Self> {
        let parsed = crate::rule_config_serde::try_load_rule_config::<Self>(config)?;
        let mut valid = true;
        for (index, boundary) in parsed.boundaries.iter().enumerate() {
            if let Err(errors) = Boundary::compile(boundary, true) {
                eprintln!("MD102 boundary {} is not applied: {}", index + 1, errors.join(", "));
                valid = false;
            }
        }
        valid.then_some(parsed)
    }
}

/// A deny pattern as written, with its matcher.
#[derive(Debug, Clone)]
struct DenyPattern {
    pattern: String,
    matcher: GlobMatcher,
    /// Whether the pattern is `**`, the only pattern that matches the
    /// project root itself.
    matches_root: bool,
}

/// A boundary with its globs compiled.
#[derive(Debug, Clone)]
struct Boundary {
    source: Vec<GlobMatcher>,
    deny: Vec<DenyPattern>,
    reason: Option<String>,
    /// Whether the boundary comes from a config reached through `extends`.
    /// A message then does not quote its patterns or its reason.
    values_withheld: bool,
}

impl Boundary {
    /// The boundary that `config` describes, or the problems that stop it
    /// from being applied. With `values_withheld`, the problems do not quote
    /// the patterns.
    fn compile(config: &BoundaryConfig, values_withheld: bool) -> Result<Self, Vec<String>> {
        let mut errors = Vec::new();
        if config.source.is_empty() {
            errors.push("'source' is empty".to_string());
        }
        if config.deny.is_empty() {
            errors.push("'deny' is empty".to_string());
        }
        let mut compile_all = |patterns: &[String]| {
            patterns
                .iter()
                .filter_map(|pattern| match compile_glob(pattern, values_withheld) {
                    Ok(matcher) => Some((pattern.clone(), matcher)),
                    Err(error) => {
                        errors.push(error);
                        None
                    }
                })
                .collect::<Vec<_>>()
        };
        let source = compile_all(&config.source);
        let deny = compile_all(&config.deny);
        if !errors.is_empty() {
            return Err(errors);
        }
        Ok(Self {
            source: source.into_iter().map(|(_, matcher)| matcher).collect(),
            deny: deny
                .into_iter()
                .map(|(pattern, matcher)| DenyPattern {
                    matches_root: crate::discovery::prepare_pattern(&pattern) == "**",
                    pattern,
                    matcher,
                })
                .collect(),
            reason: config.reason.clone(),
            values_withheld,
        })
    }

    /// The warning for a link to `target` that crosses the deny pattern
    /// `pattern` of this boundary.
    fn crossing_message(&self, target: &str, pattern: &str) -> String {
        if self.values_withheld {
            return format!("Link to '{target}' crosses boundary {WITHHELD}");
        }
        let mut message = format!("Link to '{target}' crosses boundary '{pattern}'");
        if let Some(reason) = &self.reason {
            message.push_str(": ");
            message.push_str(reason);
        }
        message
    }

    fn applies_to(&self, source: &Path) -> bool {
        self.source.iter().any(|matcher| matcher.is_match(source))
    }

    /// The deny pattern that `target` matches. A directory matches as `dir`
    /// and as `dir/`, so that `dir/**` matches it. The project root (the
    /// empty path) has zero segments, so only `**` matches it.
    fn denied_by(&self, target: &str, is_dir: bool) -> Option<&str> {
        if target.is_empty() {
            return self
                .deny
                .iter()
                .find(|deny| deny.matches_root)
                .map(|deny| deny.pattern.as_str());
        }
        let dir_spelling = is_dir.then(|| format!("{target}/"));
        self.deny
            .iter()
            .find(|deny| {
                deny.matcher.is_match(target) || dir_spelling.as_ref().is_some_and(|dir| deny.matcher.is_match(dir))
            })
            .map(|deny| deny.pattern.as_str())
    }
}

/// Compiles a pattern the way `per-file-flavor` compiles it. An absolute
/// pattern is an error. With `values_withheld`, the error does not quote the
/// pattern. The glob error is left out too, because it can quote characters
/// of the pattern.
fn compile_glob(pattern: &str, values_withheld: bool) -> Result<GlobMatcher, String> {
    let prepared = crate::discovery::prepare_pattern(pattern);
    if crate::discovery::has_absolute_spelling(&prepared) {
        let shown = if values_withheld {
            WITHHELD.to_string()
        } else {
            format!("'{pattern}'")
        };
        return Err(format!(
            "absolute pattern {shown} (patterns are relative to the project root)"
        ));
    }
    crate::discovery::path_glob(&prepared, true)
        .map(|glob| glob.compile_matcher())
        .map_err(|error| {
            if values_withheld {
                format!("invalid glob {WITHHELD}")
            } else {
                format!("invalid glob '{pattern}': {error}")
            }
        })
}

/// A relative path, spelled with `/` on every platform.
fn slash_path(path: &Path) -> String {
    path.components()
        .map(|component| component.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

/// Why the rule cannot evaluate the boundaries for a document.
enum NoRoot {
    /// Stdin without `--stdin-filename`, or an untitled editor buffer.
    NoPath,
    /// No project config applies: a user config alone, or an editor that
    /// reads no config file.
    NoProjectRoot,
    /// The source file is outside the project root of its config.
    OutsideRoot(PathBuf),
}

impl NoRoot {
    fn message(&self) -> String {
        let how = match self {
            Self::NoPath => "the document has no file path, so no project config applies to it. \
                Give the path with --stdin-filename, or save the document in its project"
                .to_string(),
            // One text for every mode the rule cannot tell apart: a user
            // config alone, `editorOnly` without `configPath`, and
            // `rumdl server --no-config`.
            Self::NoProjectRoot => "no project config file gives them a project root. \
                Put the boundaries in a .rumdl.toml, pyproject.toml or markdownlint config in the project. \
                Do not use --no-config. Under editorOnly, set configPath to that file"
                .to_string(),
            Self::OutsideRoot(root) => format!(
                "the file is outside the project root '{}'. \
                 Lint it with a .rumdl.toml, pyproject.toml or markdownlint config in its own project",
                root.display()
            ),
        };
        format!("Link boundaries were not evaluated: {how}")
    }
}

/// Rule MD102: links must not cross a configured boundary.
#[derive(Debug, Clone)]
pub struct MD102LinkBoundaries {
    boundaries: Vec<Boundary>,
    /// One message for each boundary that is not applied.
    config_errors: Vec<String>,
    md057: MD057Config,
    resolver: LinkResolver,
    /// The root that the globs anchor at: the markdownlint root of the config,
    /// else its project root.
    glob_root: Option<PathBuf>,
    /// `glob_root` in canonical form. `None` when it cannot be canonicalized.
    canonical_glob_root: Option<PathBuf>,
}

impl MD102LinkBoundaries {
    fn new(config: &Config) -> Self {
        let rule_config = crate::rule_config_serde::load_rule_config::<MD102Config>(config);
        let values_withheld = config.withholds_rule_value(MD102Config::RULE_NAME, "boundaries");
        let mut boundaries = Vec::new();
        let mut config_errors = Vec::new();
        for (index, boundary) in rule_config.boundaries.iter().enumerate() {
            match Boundary::compile(boundary, values_withheld) {
                Ok(boundary) => boundaries.push(boundary),
                Err(errors) => {
                    config_errors.push(format!("boundary {} is not applied: {}", index + 1, errors.join("; ")))
                }
            }
        }
        let glob_root = config.markdownlint_root.clone().or_else(|| config.project_root.clone());
        let canonical_glob_root = glob_root
            .as_deref()
            .and_then(crate::discovery::canonicalize_for_matching);
        let md057 = crate::rule_config_serde::load_rule_config::<MD057Config>(config);
        Self {
            boundaries,
            config_errors,
            resolver: LinkResolver::new(md057.clone(), Some(Arc::new(config.clone()))),
            md057,
            glob_root,
            canonical_glob_root,
        }
    }

    /// `path` relative to the glob root, resolved as `per-file-*` resolves
    /// it. `None` when there is no glob root or the path is outside it.
    fn root_relative_path(&self, path: &Path) -> Option<PathBuf> {
        let root = self.canonical_glob_root.as_deref()?;
        crate::discovery::resolve_for_matching(path)
            .strip_prefix(root)
            .ok()
            .map(Path::to_path_buf)
    }

    /// The source file with its path relative to the glob root, or why there
    /// is none. In a closed world the disk does not count, so the source is
    /// matched by its supplied path, as a target is.
    fn source_path<'p>(
        &self,
        source_file: Option<&'p Path>,
        policy: Option<&LinkTargetPolicy>,
    ) -> Result<(&'p Path, PathBuf), NoRoot> {
        let source_file = source_file.ok_or(NoRoot::NoPath)?;
        let root = self.glob_root.as_ref().ok_or(NoRoot::NoProjectRoot)?;
        let source = match policy {
            Some(policy) if !policy.allow_disk_fallback() => self.supplied_root_relative_path(source_file),
            _ => self.root_relative_path(source_file),
        }
        .ok_or_else(|| NoRoot::OutsideRoot(root.clone()))?;
        Ok((source_file, source))
    }

    /// The boundaries whose `source` matches `source`.
    fn boundaries_for(&self, source: &Path) -> Vec<&Boundary> {
        self.boundaries
            .iter()
            .filter(|boundary| boundary.applies_to(source))
            .collect()
    }

    /// A resolved target as the globs match it. That is its path relative to
    /// the glob root, spelled with `/`, and whether it is a directory.
    /// `None` when the target is outside the glob root.
    ///
    /// A target is matched by its path resolved through its deepest existing
    /// ancestor, as a disk run matches it. In a closed world the disk does
    /// not count, so a target from the supplied set of `policy` is matched by
    /// its supplied path there. A directory that the supplied set implies is
    /// a directory in both.
    fn matched_target(
        &self,
        target: &Path,
        origin: TargetOrigin,
        policy: Option<&LinkTargetPolicy>,
    ) -> Option<(String, bool)> {
        let supplied_by = policy.filter(|_| origin == TargetOrigin::Supplied);
        let (path, is_dir) = match supplied_by {
            Some(policy) if !policy.allow_disk_fallback() => (
                self.supplied_root_relative_path(target)?,
                policy.is_supplied_directory(target),
            ),
            _ => (
                self.root_relative_path(target)?,
                target.is_dir() || supplied_by.is_some_and(|policy| policy.is_supplied_directory(target)),
            ),
        };
        Some((slash_path(&path), is_dir))
    }

    /// A supplied `path` relative to the glob root, without filesystem
    /// canonicalization below the root. A relative path is relative to the
    /// working directory. `None` when the path is outside the glob root.
    fn supplied_root_relative_path(&self, path: &Path) -> Option<PathBuf> {
        let absolute = crate::workspace_index::normalize_relative_path(&std::path::absolute(path).ok()?);
        let lexical = [self.glob_root.as_deref(), self.canonical_glob_root.as_deref()]
            .into_iter()
            .flatten()
            .find_map(|root| absolute.strip_prefix(root).ok());
        if let Some(relative) = lexical {
            return Some(relative.to_path_buf());
        }
        // The path can reach the root through a symlinked ancestor of the
        // root (`/var` for `/private/var`). Then the outermost ancestor of the
        // path that canonicalizes to the root is the root. A deeper one is a
        // symlink below the root, which stays as supplied.
        let root = self.canonical_glob_root.as_deref()?;
        let ancestors: Vec<&Path> = absolute.ancestors().collect();
        ancestors
            .into_iter()
            .rev()
            .find(|ancestor| crate::discovery::canonicalize_for_matching(ancestor).as_deref() == Some(root))
            .and_then(|ancestor| absolute.strip_prefix(ancestor).ok())
            .map(Path::to_path_buf)
    }

    fn warning(
        &self,
        line: usize,
        column: usize,
        end_column: usize,
        message: String,
        severity: Severity,
    ) -> LintWarning {
        LintWarning {
            rule_name: Some(self.name().to_string()),
            line,
            column,
            end_line: line,
            end_column,
            message,
            severity,
            fix: None,
        }
    }
}

impl Rule for MD102LinkBoundaries {
    fn name(&self) -> &'static str {
        "MD102"
    }

    fn description(&self) -> &'static str {
        "Links should not cross a configured boundary"
    }

    fn category(&self) -> RuleCategory {
        RuleCategory::Link
    }

    fn skippable_by_category(&self) -> bool {
        // A config error is reported on every file, and a frontmatter path is
        // a link in a document with no link syntax.
        false
    }

    fn check(&self, ctx: &LintContext) -> LintResult {
        let mut warnings: Vec<LintWarning> = self
            .config_errors
            .iter()
            .map(|error| self.warning(1, 1, 1, format!("[config error] {error}"), Severity::Error))
            .collect();

        if self.boundaries.is_empty() {
            return Ok(warnings);
        }
        let candidates: Vec<_> = link_candidates(ctx)
            .into_iter()
            .filter(|candidate| self.md057.admits(candidate))
            .collect();
        if candidates.is_empty() {
            return Ok(warnings);
        }
        let (source_file, source) = match self.source_path(ctx.source_file(), ctx.link_target_policy()) {
            Ok(found) => found,
            Err(no_root) => {
                warnings.push(self.warning(1, 1, 1, no_root.message(), Severity::Warning));
                return Ok(warnings);
            }
        };
        let boundaries = self.boundaries_for(&source);
        if boundaries.is_empty() {
            return Ok(warnings);
        }

        let _resolution_scope = begin_resolution_scope();
        let document = self.resolver.for_document(source_file);
        for candidate in candidates {
            let LinkResolution::Target(target, origin) = document.resolve(candidate.url, ctx.link_target_policy())
            else {
                continue;
            };
            let Some((target_path, is_dir)) = self.matched_target(&target, origin, ctx.link_target_policy()) else {
                continue;
            };
            let Some((boundary, pattern)) = boundaries
                .iter()
                .find_map(|boundary| Some((*boundary, boundary.denied_by(&target_path, is_dir)?)))
            else {
                continue;
            };
            // The project root itself has the empty relative path.
            let shown = if target_path.is_empty() { "." } else { &target_path };
            let message = boundary.crossing_message(shown, pattern);
            let (line, column) = ctx.offset_to_line_col(candidate.offset(ctx));
            let end_column = column + candidate.url.chars().count();
            warnings.push(self.warning(line, column, end_column, message, Severity::Warning));
        }
        Ok(warnings)
    }

    fn fix_capability(&self) -> FixCapability {
        FixCapability::Unfixable
    }

    fn fix(&self, ctx: &LintContext) -> Result<String, LintError> {
        Ok(ctx.content.to_string())
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    crate::impl_rule_config_sections!(MD102Config);

    fn from_config(config: &Config) -> Box<dyn Rule>
    where
        Self: Sized,
    {
        Box::new(Self::new(config))
    }

    fn cross_file_scope(&self) -> CrossFileScope {
        CrossFileScope::Workspace
    }

    /// Puts the link candidates into the index, so that the fingerprint can
    /// hash their targets also when MD057 is disabled. The index comes from
    /// the configured rule, but the fingerprint can come from the rule that an
    /// inline `rumdl-configure-file` comment rebuilds. Thus the candidates go
    /// into the index also when the configured rule has no boundaries.
    fn contribute_to_index(&self, ctx: &LintContext, index: &mut FileIndex) {
        contribute_link_targets(ctx, index);
    }

    /// The result depends on the source path and on the target that each link
    /// candidate selects. The fingerprint hashes the source path relative to
    /// the glob root. When a boundary applies to the source, it also
    /// hashes each target as the globs match it.
    #[cfg(feature = "blake3")]
    fn cache_dependency_fingerprint(
        &self,
        source_file: &Path,
        _flavor: crate::config::MarkdownFlavor,
        file_index: Option<&FileIndex>,
    ) -> crate::rule::CacheDependency {
        if self.boundaries.is_empty() {
            return crate::rule::CacheDependency::NotRequired;
        }
        let Some(file_index) = file_index else {
            return crate::rule::CacheDependency::Unavailable;
        };
        let mut hasher = blake3::Hasher::new();
        let mut hash = |part: &[u8]| {
            hasher.update(&(part.len() as u64).to_le_bytes());
            hasher.update(part);
        };
        hash(b"rumdl-md102-dependencies-v1");
        // The lint cache does not run with a supplied set.
        let policy = None;
        let source = match self.source_path(Some(source_file), policy) {
            Ok((_, source)) => source,
            Err(no_root) => {
                hash(no_root.message().as_bytes());
                return crate::rule::CacheDependency::Fingerprint(hasher.finalize().to_hex().to_string());
            }
        };
        hash(slash_path(&source).as_bytes());
        if !self.boundaries_for(&source).is_empty() {
            let _resolution_scope = begin_resolution_scope();
            let document = self.resolver.for_document(source_file);
            for dependency in &file_index.md057_link_targets {
                hash(dependency.target.as_bytes());
                match document.resolve(&dependency.target, policy) {
                    LinkResolution::Target(target, origin) => match self.matched_target(&target, origin, policy) {
                        Some((path, is_dir)) => {
                            hash(if is_dir { b"directory" } else { b"file" });
                            hash(path.as_bytes());
                        }
                        None => hash(b"outside"),
                    },
                    LinkResolution::Missing => hash(b"missing"),
                    LinkResolution::Unchecked => hash(b"unchecked"),
                }
            }
        }
        crate::rule::CacheDependency::Fingerprint(hasher.finalize().to_hex().to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{MarkdownFlavor, RuleConfig as RuleSection};
    use std::fs;
    use std::path::PathBuf;

    /// A project with `.git` at its root and the given files in it.
    struct Project {
        _temp: tempfile::TempDir,
        root: PathBuf,
    }

    impl Project {
        fn new(files: &[&str]) -> Self {
            let temp = tempfile::tempdir().unwrap();
            let root = temp.path().canonicalize().unwrap();
            fs::create_dir(root.join(".git")).unwrap();
            for file in files {
                let path = root.join(file);
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                fs::write(path, "# Title\n").unwrap();
            }
            Self { _temp: temp, root }
        }

        /// A config rooted at the project, with these rule sections in TOML.
        fn config(&self, sections: &str) -> Config {
            let mut config = Config::default();
            config.project_root = Some(self.root.clone());
            let table: toml::Table = toml::from_str(sections).unwrap();
            for (rule, values) in table {
                let values = values.as_table().unwrap().clone().into_iter().collect();
                config.rules.insert(rule, RuleSection { severity: None, values });
            }
            config
        }

        /// The warnings of the rule built from `config` for `content` at `source`.
        fn check(&self, config: &Config, source: &str, content: &str) -> Vec<LintWarning> {
            let path = self.root.join(source);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, content).unwrap();
            let ctx = LintContext::new(content, MarkdownFlavor::Standard, Some(path));
            MD102LinkBoundaries::from_config(config).check(&ctx).unwrap()
        }

        /// The messages of [`Self::check`].
        fn messages(&self, config: &Config, source: &str, content: &str) -> Vec<String> {
            self.check(config, source, content)
                .into_iter()
                .map(|warning| warning.message)
                .collect()
        }
    }

    const USER_DOCS_TO_SPECS: &str = r#"
        [[MD102.boundaries]]
        source = ["docs/user/**"]
        deny = ["specs/**"]
        reason = "user docs must not reference specs"
    "#;

    #[test]
    fn reports_a_link_from_a_source_file_to_a_denied_target() {
        let project = Project::new(&["specs/sync/spec.md"]);
        let config = project.config(USER_DOCS_TO_SPECS);

        let warnings = project.check(
            &config,
            "docs/user/install.md",
            "See [spec](../../specs/sync/spec.md).\n",
        );

        assert_eq!(warnings.len(), 1);
        let warning = &warnings[0];
        assert_eq!(
            warning.message,
            "Link to 'specs/sync/spec.md' crosses boundary 'specs/**': user docs must not reference specs"
        );
        assert_eq!((warning.line, warning.column), (1, 12));
        assert_eq!(warning.severity, Severity::Warning);
        assert_eq!(warning.rule_name.as_deref(), Some("MD102"));
        assert!(warning.fix.is_none());
    }

    #[test]
    fn a_boundary_without_a_reason_reports_the_crossing_only() {
        let project = Project::new(&["specs/s.md"]);
        let config = project.config(
            r#"
            [[MD102.boundaries]]
            source = ["docs/**"]
            deny = ["specs/**"]
            "#,
        );

        assert_eq!(
            project.messages(&config, "docs/a.md", "[s](../specs/s.md)\n"),
            ["Link to 'specs/s.md' crosses boundary 'specs/**'"]
        );
    }

    #[test]
    fn is_quiet_without_boundaries() {
        let project = Project::new(&["specs/s.md"]);
        let content = "[s](../specs/s.md)\n";

        for sections in ["", "[MD102]\nboundaries = []\n"] {
            let config = project.config(sections);
            assert!(project.check(&config, "docs/a.md", content).is_empty(), "{sections:?}");
        }
    }

    #[test]
    fn checks_only_the_files_that_source_matches() {
        let project = Project::new(&["specs/s.md"]);
        let config = project.config(USER_DOCS_TO_SPECS);

        assert!(
            project
                .check(&config, "docs/dev/a.md", "[s](../../specs/s.md)\n")
                .is_empty()
        );
        assert!(project.check(&config, "a.md", "[s](specs/s.md)\n").is_empty());
    }

    #[test]
    fn globs_use_the_per_file_flavor_dialect() {
        let project = Project::new(&["README.md", "docs/README.md", "specs/sub/x.md"]);
        let deny = |pattern: &str| {
            project.config(&format!(
                "[[MD102.boundaries]]\nsource = [\"src/**\"]\ndeny = [\"{pattern}\"]\n"
            ))
        };
        let crosses = |pattern: &str, link: &str| !project.check(&deny(pattern), "src/a.md", link).is_empty();

        assert!(crosses("README.md", "[r](../README.md)"));
        assert!(!crosses("README.md", "[r](../docs/README.md)"));
        assert!(crosses("**/README.md", "[r](../docs/README.md)"));
        assert!(crosses("**/README.md", "[r](../README.md)"));
        assert!(!crosses("specs/*", "[x](../specs/sub/x.md)"));
        assert!(crosses("specs/*/x.md", "[x](../specs/sub/x.md)"));
        assert!(crosses("specs/**", "[x](../specs/sub/x.md)"));
        assert!(!crosses("SPECS/**", "[x](../specs/sub/x.md)"));
    }

    #[test]
    fn matches_the_target_that_mdzerofiveseven_selects() {
        let project = Project::new(&["specs/spec.md"]);
        let config = project.config(
            r#"
            [[MD102.boundaries]]
            source = ["docs/**"]
            deny = ["specs/spec.md"]
            "#,
        );

        for link in [
            "[s](../specs/spec)",
            "[s](../specs/spec.md#section)",
            "[s](../specs/spec.md?raw=1)",
            "[s](../specs/../specs/./spec.md)",
            "[s](<../specs/spec.md>)",
        ] {
            assert_eq!(
                project.messages(&config, "docs/a.md", link),
                ["Link to 'specs/spec.md' crosses boundary 'specs/spec.md'"],
                "{link}"
            );
        }
    }

    #[test]
    fn a_directory_target_matches_as_the_directory_and_as_its_contents() {
        let project = Project::new(&["specs/sub/x.md"]);
        for pattern in ["specs/sub", "specs/sub/**", "specs/**", "{specs,other}/sub/**"] {
            let config = project.config(&format!(
                "[[MD102.boundaries]]\nsource = [\"docs/**\"]\ndeny = [\"{pattern}\"]\n"
            ));
            for link in ["[d](../specs/sub)", "[d](../specs/sub/)"] {
                assert_eq!(
                    project.messages(&config, "docs/a.md", link),
                    [format!("Link to 'specs/sub' crosses boundary '{pattern}'")],
                    "{pattern} {link}"
                );
            }
        }
    }

    #[test]
    fn a_link_to_the_project_root_names_the_root_as_dot() {
        let project = Project::new(&[]);
        for pattern in ["**", "./**"] {
            let config = project.config(&format!(
                "[[MD102.boundaries]]\nsource = [\"docs/**\"]\ndeny = [\"{pattern}\"]\n"
            ));

            assert_eq!(
                project.messages(&config, "docs/a.md", "[root](../)"),
                [format!("Link to '.' crosses boundary '{pattern}'")]
            );
        }
    }

    #[test]
    fn a_link_to_the_project_root_matches_only_the_globstar() {
        let project = Project::new(&[]);
        for pattern in ["*", "./*", "{,docs}", "*/**"] {
            let config = project.config(&format!(
                "[[MD102.boundaries]]\nsource = [\"docs/**\"]\ndeny = [\"{pattern}\"]\n"
            ));

            assert!(
                project.check(&config, "docs/a.md", "[root](../)").is_empty(),
                "deny = {pattern}"
            );
        }
    }

    #[test]
    fn a_file_target_does_not_match_as_a_directory() {
        let project = Project::new(&["specs/sub"]);
        let config = project.config(
            r#"
            [[MD102.boundaries]]
            source = ["docs/**"]
            deny = ["specs/sub/**"]
            "#,
        );

        assert!(project.check(&config, "docs/a.md", "[f](../specs/sub)").is_empty());
    }

    #[test]
    fn checks_images_and_reference_definitions() {
        let project = Project::new(&["specs/s.md", "specs/diagram.png"]);
        let config = project.config(USER_DOCS_TO_SPECS);
        let content = "![d](../../specs/diagram.png)\n\n[ref]: ../../specs/s.md\n";

        let warnings = project.check(&config, "docs/user/a.md", content);

        let found: Vec<_> = warnings
            .iter()
            .map(|warning| (warning.line, warning.column, warning.message.as_str()))
            .collect();
        assert_eq!(
            found,
            [
                (
                    1,
                    1,
                    "Link to 'specs/diagram.png' crosses boundary 'specs/**': user docs must not reference specs"
                ),
                (
                    3,
                    8,
                    "Link to 'specs/s.md' crosses boundary 'specs/**': user docs must not reference specs"
                ),
            ]
        );
    }

    #[test]
    fn checks_html_comment_links_by_the_mdzerofiveseven_toggle() {
        let project = Project::new(&["specs/s.md"]);
        let content = "<!-- [s](../../specs/s.md) -->\n";

        let default = project.config(USER_DOCS_TO_SPECS);
        assert!(project.check(&default, "docs/user/a.md", content).is_empty());

        let on = project.config(&format!("{USER_DOCS_TO_SPECS}\n[MD057]\nhtml-comments = true\n"));
        let warnings = project.check(&on, "docs/user/a.md", content);
        assert_eq!(warnings.len(), 1);
        assert_eq!((warnings[0].line, warnings[0].column), (1, 10));
    }

    #[test]
    fn checks_frontmatter_paths_by_the_mdzerofiveseven_toggles() {
        let project = Project::new(&["specs/s.md"]);
        let content = "---\nrelated: ../../specs/s.md\n---\n\n# Title\n";

        let default = project.config(USER_DOCS_TO_SPECS);
        assert!(project.check(&default, "docs/user/a.md", content).is_empty());

        let on = project.config(&format!("{USER_DOCS_TO_SPECS}\n[MD057]\ncheck-frontmatter = true\n"));
        let warnings = project.check(&on, "docs/user/a.md", content);
        assert_eq!(warnings.len(), 1);
        assert_eq!((warnings[0].line, warnings[0].column), (2, 10));

        let ignored = project.config(&format!(
            "{USER_DOCS_TO_SPECS}\n[MD057]\ncheck-frontmatter = true\nignore-frontmatter-fields = [\"related\"]\n"
        ));
        assert!(project.check(&ignored, "docs/user/a.md", content).is_empty());
    }

    #[test]
    fn skips_missing_targets_unchecked_links_and_targets_outside_the_root() {
        let project = Project::new(&["specs/s.md"]);
        let config = project.config(
            r#"
            [[MD102.boundaries]]
            source = ["docs/**"]
            deny = ["**"]
            "#,
        );
        let outside = project.root.parent().unwrap().join("outside.md");
        fs::write(&outside, "# Outside\n").unwrap();

        for link in [
            "[m](../specs/missing.md)",
            "[e](https://example.com/specs/s.md)",
            "[r](/specs/s.md)",
            "[f](#heading)",
            "[o](../../outside.md)",
        ] {
            assert!(project.check(&config, "docs/a.md", link).is_empty(), "{link}");
        }
        fs::remove_file(outside).unwrap();
    }

    #[test]
    fn checks_a_root_relative_link_that_mdzerofiveseven_resolves() {
        let project = Project::new(&["specs/s.md"]);
        let config = project.config(&format!(
            "{USER_DOCS_TO_SPECS}\n[MD057]\nabsolute-links = \"relative-to-roots\"\nroots = [{}]\n",
            toml::Value::String(project.root.display().to_string())
        ));

        assert_eq!(project.check(&config, "docs/user/a.md", "[s](/specs/s.md)").len(), 1);
    }

    #[test]
    fn matches_a_target_in_a_search_path_by_its_canonical_path() {
        let project = Project::new(&["specs/s.md"]);
        let config = project.config(&format!(
            "{USER_DOCS_TO_SPECS}\n[MD057]\nsearch-paths = [{}]\n",
            toml::Value::String(project.root.join("specs").display().to_string())
        ));

        assert_eq!(
            project.messages(&config, "docs/user/a.md", "[s](s.md)"),
            ["Link to 'specs/s.md' crosses boundary 'specs/**': user docs must not reference specs"]
        );
    }

    #[test]
    fn reports_a_link_once_from_the_first_boundary_that_it_crosses() {
        let project = Project::new(&["specs/s.md"]);
        let config = project.config(
            r#"
            [[MD102.boundaries]]
            source = ["docs/**"]
            deny = ["other/**"]
            reason = "first"

            [[MD102.boundaries]]
            source = ["docs/user/**"]
            deny = ["specs/s.md", "specs/**"]
            reason = "second"

            [[MD102.boundaries]]
            source = ["docs/**"]
            deny = ["specs/**"]
            reason = "third"
            "#,
        );

        assert_eq!(
            project.messages(&config, "docs/user/a.md", "[s](../../specs/s.md)"),
            ["Link to 'specs/s.md' crosses boundary 'specs/s.md': second"]
        );
    }

    #[test]
    fn a_boundary_with_a_config_error_is_not_applied_and_the_others_are() {
        let project = Project::new(&["specs/s.md", "internal/i.md"]);
        let config = project.config(
            r#"
            [[MD102.boundaries]]
            source = ["docs/**"]
            deny = ["internal/**"]

            [[MD102.boundaries]]
            source = ["docs/[**"]
            deny = ["specs/**"]

            [[MD102.boundaries]]
            source = ["docs/**"]
            deny = ["/abs/specs/**"]

            [[MD102.boundaries]]
            source = []
            deny = ["specs/**"]

            [[MD102.boundaries]]
            source = ["docs/**"]
            deny = []
            "#,
        );

        let warnings = project.check(&config, "docs/a.md", "[s](../specs/s.md) [i](../internal/i.md)\n");

        let errors: Vec<_> = warnings
            .iter()
            .filter(|warning| warning.severity == Severity::Error)
            .collect();
        assert_eq!(errors.len(), 4);
        for (error, (number, text)) in errors.iter().zip([
            (2, "invalid glob 'docs/[**'"),
            (3, "absolute pattern '/abs/specs/**'"),
            (4, "'source' is empty"),
            (5, "'deny' is empty"),
        ]) {
            assert_eq!((error.line, error.column), (1, 1));
            assert!(
                error
                    .message
                    .starts_with(&format!("[config error] boundary {number} is not applied: ")),
                "{}",
                error.message
            );
            assert!(error.message.contains(text), "{}", error.message);
        }
        let crossings: Vec<_> = warnings
            .iter()
            .filter(|warning| warning.severity == Severity::Warning)
            .map(|warning| warning.message.as_str())
            .collect();
        assert_eq!(crossings, ["Link to 'internal/i.md' crosses boundary 'internal/**'"]);
    }

    #[test]
    fn a_config_error_from_extends_names_the_boundary_without_its_patterns() {
        let project = Project::new(&[]);
        let mut config = project.config(
            r#"
            [[MD102.boundaries]]
            source = ["docs/**"]
            deny = ["/secret/abs/**"]
            "#,
        );
        config.withheld_rule_values.insert(
            "MD102".to_string(),
            std::collections::BTreeSet::from(["boundaries".to_string()]),
        );

        assert_eq!(
            project.messages(&config, "docs/a.md", "No links.\n"),
            [
                "[config error] boundary 1 is not applied: absolute pattern <withheld> (patterns are relative to the project root)"
            ]
        );
    }

    #[test]
    fn a_config_error_is_reported_in_a_file_outside_every_source() {
        let project = Project::new(&[]);
        let config = project.config("[[MD102.boundaries]]\nsource = [\"docs/**\"]\ndeny = []\n");

        let warnings = project.check(&config, "other/a.md", "No links.\n");

        assert_eq!(warnings.len(), 1);
        assert_eq!(warnings[0].severity, Severity::Error);
    }

    /// The no-root warnings of the rule built from `config` for `content` at
    /// `source`, which can be `None` (stdin without `--stdin-filename`, an
    /// untitled editor buffer).
    fn not_evaluated(config: &Config, source: Option<PathBuf>, content: &str) -> Vec<String> {
        let ctx = LintContext::new(content, MarkdownFlavor::Standard, source);
        MD102LinkBoundaries::from_config(config)
            .check(&ctx)
            .unwrap()
            .into_iter()
            .filter(|warning| warning.message.starts_with("Link boundaries were not evaluated"))
            .map(|warning| {
                assert_eq!((warning.line, warning.column), (1, 1));
                assert_eq!(warning.severity, Severity::Warning);
                warning.message
            })
            .collect()
    }

    #[test]
    fn a_document_without_a_path_gives_one_not_evaluated_warning() {
        let project = Project::new(&["specs/s.md"]);
        let config = project.config(USER_DOCS_TO_SPECS);

        assert_eq!(
            not_evaluated(&config, None, "[a](specs/s.md) [b](other.md)\n\n![c](c.png)\n"),
            [
                "Link boundaries were not evaluated: the document has no file path, so no project config applies to it. \
                 Give the path with --stdin-filename, or save the document in its project"
            ]
        );
    }

    #[test]
    fn a_document_without_local_links_gives_no_not_evaluated_warning() {
        let project = Project::new(&[]);
        let config = project.config(USER_DOCS_TO_SPECS);

        for content in [
            "No links.\n",
            "[e](https://example.com/specs/s.md) [f](#heading)\n",
            "<!-- [c](specs/s.md) -->\n",
        ] {
            assert!(not_evaluated(&config, None, content).is_empty(), "{content}");
        }
    }

    #[test]
    fn a_document_without_a_path_and_without_boundaries_gives_no_warning() {
        let project = Project::new(&[]);

        for sections in ["", "[[MD102.boundaries]]\nsource = [\"docs/**\"]\ndeny = []\n"] {
            let config = project.config(sections);
            assert!(
                not_evaluated(&config, None, "[s](specs/s.md)\n").is_empty(),
                "{sections}"
            );
        }
    }

    #[test]
    fn a_config_without_a_project_root_gives_one_not_evaluated_warning() {
        let project = Project::new(&["specs/s.md"]);
        let mut config = project.config(USER_DOCS_TO_SPECS);
        config.project_root = None;

        assert_eq!(
            not_evaluated(
                &config,
                Some(project.root.join("docs/user/a.md")),
                "[s](../../specs/s.md)\n"
            ),
            [
                "Link boundaries were not evaluated: no project config file gives them a project root. \
                 Put the boundaries in a .rumdl.toml, pyproject.toml or markdownlint config in the project. \
                 Do not use --no-config. Under editorOnly, set configPath to that file"
            ]
        );
    }

    #[test]
    fn a_source_outside_the_project_root_gives_one_not_evaluated_warning() {
        let project = Project::new(&["specs/s.md"]);
        let config = project.config(
            r#"
            [[MD102.boundaries]]
            source = ["**"]
            deny = ["**"]
            "#,
        );
        let elsewhere = tempfile::tempdir().unwrap();
        let source = elsewhere.path().join("a.md");
        let content = format!("[s]({})\n", project.root.join("specs/s.md").display());
        fs::write(&source, &content).unwrap();

        assert_eq!(
            not_evaluated(&config, Some(source), &content),
            [format!(
                "Link boundaries were not evaluated: the file is outside the project root '{}'. \
                 Lint it with a .rumdl.toml, pyproject.toml or markdownlint config in its own project",
                project.root.display()
            )]
        );
    }

    /// MD057 reads `..` after a symlinked directory as written, the way a
    /// browser reads the link, and finds no target there. The rule skips the
    /// missing target, and MD057 reports it.
    #[cfg(unix)]
    #[test]
    fn skips_dot_dot_after_a_symlinked_directory_as_mdzerofiveseven_does() {
        let project = Project::new(&["specs/s.md", "specs/sub/x.md", "docs/user/a.md"]);
        std::os::unix::fs::symlink(project.root.join("specs/sub"), project.root.join("docs/user/sub")).unwrap();
        let config = project.config(USER_DOCS_TO_SPECS);
        let content = "[s](sub/../s.md)\n";

        assert!(project.check(&config, "docs/user/a.md", content).is_empty());
        let ctx = LintContext::new(
            content,
            MarkdownFlavor::Standard,
            Some(project.root.join("docs/user/a.md")),
        );
        let md057 = crate::rules::MD057ExistingRelativeLinks::from_config(&config)
            .check(&ctx)
            .unwrap();
        assert_eq!(md057.len(), 1, "{md057:?}");
        assert!(md057[0].message.contains("does not exist"), "{}", md057[0].message);
    }

    #[cfg(unix)]
    #[test]
    fn matches_a_symlinked_target_by_its_canonical_path() {
        let project = Project::new(&["specs/s.md", "docs/user/a.md"]);
        std::os::unix::fs::symlink(project.root.join("specs"), project.root.join("docs/user/alias")).unwrap();
        let config = project.config(USER_DOCS_TO_SPECS);

        assert_eq!(
            project.messages(&config, "docs/user/a.md", "[s](alias/s.md)"),
            ["Link to 'specs/s.md' crosses boundary 'specs/**': user docs must not reference specs"]
        );
    }

    #[cfg(unix)]
    #[test]
    fn skips_a_symlink_out_of_the_project_root() {
        let project = Project::new(&[]);
        let elsewhere = tempfile::tempdir().unwrap();
        fs::write(elsewhere.path().join("s.md"), "# S\n").unwrap();
        fs::create_dir_all(project.root.join("specs")).unwrap();
        std::os::unix::fs::symlink(elsewhere.path().join("s.md"), project.root.join("specs/s.md")).unwrap();
        let config = project.config(USER_DOCS_TO_SPECS);

        assert!(
            project
                .check(&config, "docs/user/a.md", "[s](../../specs/s.md)")
                .is_empty()
        );
    }

    /// The rule built from a config whose project root is `root`.
    fn rule_with_root(root: &Path) -> MD102LinkBoundaries {
        let mut config = Config::default();
        config.project_root = Some(root.to_path_buf());
        MD102LinkBoundaries::new(&config)
    }

    #[test]
    fn a_path_is_relative_to_the_glob_root_as_per_file_patterns_see_it() {
        let project = Project::new(&["docs/guide.md"]);
        let rule = rule_with_root(&project.root);

        for (path, relative) in [
            ("docs/guide.md", "docs/guide.md"),
            ("docs/new/ghost.md", "docs/new/ghost.md"),
            ("docs/../docs/guide.md", "docs/guide.md"),
        ] {
            assert_eq!(
                rule.root_relative_path(&project.root.join(path)),
                Some(PathBuf::from(relative)),
                "{path}"
            );
        }
    }

    #[test]
    fn a_path_outside_the_glob_root_has_no_working_directory_fallback() {
        let project = Project::new(&[]);
        let elsewhere = tempfile::tempdir().unwrap();
        let file = elsewhere.path().join("guide.md");
        fs::write(&file, "# Guide\n").unwrap();

        assert_eq!(rule_with_root(&project.root).root_relative_path(&file), None);
        assert_eq!(
            MD102LinkBoundaries::new(&Config::default()).root_relative_path(&file),
            None
        );
    }

    #[test]
    #[serial_test::serial]
    fn a_relative_path_is_read_from_the_working_directory() {
        let project = Project::new(&["docs/guide.md"]);
        let rule = rule_with_root(&project.root);

        let prev_cwd = std::env::current_dir().unwrap();
        std::env::set_current_dir(project.root.join("docs")).unwrap();
        let result = std::panic::catch_unwind(|| rule.root_relative_path(Path::new("guide.md")));
        std::env::set_current_dir(&prev_cwd).unwrap();

        assert_eq!(result.unwrap(), Some(PathBuf::from("docs/guide.md")));
    }

    /// Discovery leaves `project_root` unset for a markdownlint config. When
    /// both roots are set, the globs anchor at the markdownlint root.
    #[test]
    fn the_globs_anchor_at_the_markdownlint_root_before_the_project_root() {
        let project = Project::new(&["ws/specs/s.md"]);
        let mut config = project.config("[[MD102.boundaries]]\nsource = [\"ws/docs/**\"]\ndeny = [\"ws/specs/**\"]\n");
        config.project_root = Some(project.root.join("ws"));
        config.markdownlint_root = Some(project.root.clone());

        assert_eq!(
            project.messages(&config, "ws/docs/a.md", "[s](../specs/s.md)"),
            ["Link to 'ws/specs/s.md' crosses boundary 'ws/specs/**'"]
        );
    }
}
