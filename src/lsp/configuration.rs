//! LSP configuration management
//!
//! Handles LSP settings merging, config loading, file-level config resolution,
//! and rule enable/disable overrides from editor settings.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use tower_lsp::lsp_types::*;

use crate::config::editorconfig::{self, EditorConfigWarning};
use crate::config::{
    Config, ConfigLoaded, ConfigValidated, DiscoveredConfigError, GlobalConfig, MARKDOWNLINT_CONFIG_FILES,
    RULE_ALIAS_MAP, RUMDL_CONFIG_FILES, SourcedConfig, is_valid_rule_name, normalize_key, resolve_rule_name_alias,
    suggest_similar_key, toml_type_name, unknown_table_array_keys,
};
use crate::inline_config::normalize_rule_name;
use crate::rule_config_serde::json_to_toml_value;

use super::config_info::{CONFIG_CHANGED_NOTIFICATION, ConfigInfo, ConfigInfoParams};
use super::server::{ConfigCacheEntry, ConfigResolver, RumdlLanguageServer};
use super::types::{ConfigurationPreference, LspRuleSettings, RumdlLspConfig};

/// The configuration that the files of one directory share.
#[derive(Clone, Debug)]
pub(crate) struct ResolvedConfig {
    pub(super) config: Config,
    /// The same configuration with provenance intact, kept only when it opts
    /// into `.editorconfig` reading: layering that in needs to know which
    /// settings a rumdl config set, and does so per file, because a section glob
    /// can match one file in a directory and not its neighbour. Every other
    /// server drops it rather than hold a second copy for its whole session.
    pub(super) sourced: Option<Arc<SourcedConfig<ConfigValidated>>>,
    /// Where `config` came from, answered by `rumdl/configInfo`.
    pub(super) info: ConfigInfo,
}

impl ResolvedConfig {
    fn new(sourced: SourcedConfig<ConfigLoaded>, info: ConfigInfo) -> Self {
        let sourced = sourced.into_validated_unchecked();
        let config: Config = sourced.clone().into();
        Self {
            sourced: config.global.editorconfig.then(|| Arc::new(sourced)),
            config,
            info,
        }
    }

    /// The built-in defaults, for a file that no config file governs.
    fn defaults(info: ConfigInfo) -> Self {
        Self {
            config: Config::default(),
            sourced: None,
            info,
        }
    }

    /// The configuration of `file_path`, with the `.editorconfig` properties that
    /// apply to it layered in, and what those properties ask for in vain. An
    /// indent among them is checked with [`editorconfig::indent_problems`], once
    /// the editor's settings are known.
    fn for_file(self, file_path: &Path) -> (Config, Vec<EditorConfigWarning>) {
        let Self { config, sourced, .. } = self;
        let Some(sourced) = sourced else {
            return (config, Vec::new());
        };
        let resolution = editorconfig::resolve(file_path);
        if resolution.settings.is_empty() {
            return (config, resolution.warnings);
        }
        let mut sourced = Arc::unwrap_or_clone(sourced);
        editorconfig::apply(&mut sourced, &resolution.settings, resolution.origin.as_deref());
        let mut layered: Config = sourced.into();
        layered.share_site_detection(&config);
        (layered, resolution.warnings)
    }
}

/// The configuration of one document, before the editor's settings.
pub(super) struct DocumentConfig {
    /// The path the server identifies the document by, when it names a file.
    pub(super) path: Option<PathBuf>,
    pub(super) config: Config,
    /// `config` without what `.editorconfig` supplied.
    pub(super) base: Config,
    /// What `.editorconfig` asks for in vain, apart from an unsuitable indent.
    pub(super) warnings: Vec<EditorConfigWarning>,
}

/// A project config that loaded, and where it came from.
struct LoadedProjectConfig {
    resolved: ResolvedConfig,
    path: PathBuf,
}

/// Outcome of walking a file's project-config candidates.
enum ResolvedProjectConfig {
    /// A candidate loaded. Boxed so the variant does not dominate the enum's size.
    Loaded(Box<LoadedProjectConfig>),
    /// No candidate applies to this file, so the config loaded at startup governs it.
    NotFound,
    /// A candidate applies but cannot be loaded, because the user config it merges
    /// onto is broken. `rumdl check` exits with a config error here. The server
    /// cannot exit, and any substitute - a config from further up the tree, or the
    /// one discovery found at startup - would lint against a ruleset that exists
    /// nowhere on disk, so the answer is defaults.
    Unresolvable,
}

/// Merge editor settings with a file's resolved filesystem configuration.
///
/// This is intentionally independent of the language-server transport so both
/// request handling and workspace indexing apply the same precedence policy.
///
/// `editorOnly` ignores the discovered configuration, also when the editor
/// sends no settings: editor settings then apply over the defaults, as with
/// `--no-config`. A config the server was given (`rumdl server --config`, or the
/// client's `configPath`, which is an editor setting itself) is no discovered
/// one: `file_config` is that config, and editor settings apply over it.
/// `explicit_config` says whether one was given.
pub(super) fn merge_lsp_settings(file_config: Config, lsp_config: &RumdlLspConfig, explicit_config: bool) -> Config {
    let preference = lsp_config.configuration_preference;
    let mut config = if preference == ConfigurationPreference::EditorOnly && !explicit_config {
        Config::default()
    } else {
        file_config
    };
    let mut editor = editor_config(lsp_config);
    let config_first = preference == ConfigurationPreference::FilesystemFirst;
    if config_first {
        // What the config says about a rule stands.
        for (rule, section) in &mut editor.rules {
            if let Some(own) = config.rules.get(rule) {
                if own.severity.is_some() {
                    section.severity = None;
                }
                if !own.values.is_empty() {
                    section.values.clear();
                }
            }
        }
    }
    editor.apply_per_rule_enabled();
    apply_rule_lists(&mut config, editor.global);

    let line_length = lsp_config.settings.as_ref().and_then(|settings| settings.line_length);
    if let Some(line_length) = line_length.filter(|_| !config_first || config.global.line_length.get() == 80) {
        config.global.line_length = crate::types::LineLength::new(line_length);
    }
    for (rule, section) in editor.rules {
        let severity = &mut config.rules.entry(rule.clone()).or_default().severity;
        *severity = section.severity.or(*severity);
        config.set_own_options(&rule, section.values);
    }
    config.canonicalize_rule_lists();
    config
}

/// The rules that the editor selects and the options that it gives them, as a config of
/// their own. It can send the lists of rules as `enableRules` and `disableRules` and
/// inside `settings`.
fn editor_config(lsp_config: &RumdlLspConfig) -> Config {
    let joined =
        |lists: [Option<&Vec<String>>; 2]| -> Vec<String> { lists.into_iter().flatten().flatten().cloned().collect() };
    let settings = lsp_config.settings.as_ref();
    let mut editor = Config::default();
    editor.global.enable = joined([
        lsp_config.enable_rules.as_ref(),
        settings.and_then(|settings| settings.enable.as_ref()),
    ]);
    editor.global.disable = joined([
        lsp_config.disable_rules.as_ref(),
        settings.and_then(|settings| settings.disable.as_ref()),
    ]);
    for (rule_name, rule_config) in settings.into_iter().flat_map(rule_settings) {
        // "all" stands for every rule in a list, but it has no options.
        if resolve_rule_name_alias(rule_name).is_some() {
            apply_rule_config(&mut editor, rule_name, rule_config);
        }
    }
    editor.canonicalize_rule_lists();
    editor
}

/// Select rules by the lists of the editor. They count under every
/// `configurationPreference`.
///
/// An `enable` list replaces what the config selects, and an empty list counts as
/// none. `extend_enable` holds the rules that the editor turns on in their own options,
/// and adds them. A rule that the config or the editor disables by name does not run.
/// "all" in a `disable` list spares the rules that an `enable` list names, as it does in
/// a config file.
fn apply_rule_lists(config: &mut Config, editor: GlobalConfig) {
    if !editor.enable.is_empty() {
        config.global.enable = editor.enable;
        config.global.extend_enable.clear();
    }
    config.global.extend_enable.extend(editor.extend_enable);
    let is_all = |name: &String| name == "all";
    let (all, named): (Vec<_>, Vec<_>) = editor.disable.into_iter().partition(is_all);
    config.global.extend_disable.extend(named);
    if !all.is_empty() && !config.global.disable.iter().any(is_all) {
        // Next to "all", the names in `disable` have no effect. Those of the config
        // move to the list where they keep it.
        config.global.extend_disable.append(&mut config.global.disable);
        config.global.disable = all;
    }
}

/// The editor's settings for rules, each before those that overrule it. A setting
/// under the ID of a rule overrules one under an alias.
fn rule_settings(settings: &LspRuleSettings) -> Vec<(&String, &serde_json::Value)> {
    let mut rules: Vec<_> = settings.rules.iter().collect();
    rules.sort_by_key(|(name, _)| (normalize_rule_name(name).eq_ignore_ascii_case(name), *name));
    rules
}

pub(super) fn apply_rule_config(config: &mut Config, rule_name: &str, rule_config: &serde_json::Value) {
    let Some(options) = rule_config.as_object() else {
        return;
    };
    let rule_key = normalize_rule_name(rule_name);
    let mut severity = None;
    config.set_own_options(
        &rule_key,
        options.iter().filter_map(|(key, value)| {
            let config_key = camel_to_snake(key);
            if config_key == "severity" {
                severity = editor_severity(value);
                return None;
            }
            Some((config_key, json_to_toml_value(value)?))
        }),
    );
    if severity.is_some() {
        config.rules.entry(rule_key).or_default().severity = severity;
    }
}

/// The severity an editor setting names. [`setting_problems`] reports a value
/// that names none.
fn editor_severity(value: &serde_json::Value) -> Option<crate::rule::Severity> {
    serde::Deserialize::deserialize(value).ok()
}

/// The rules that the editor's settings name and that do not exist. In a list, "all"
/// stands for every rule. As a key it stands for none, and one that is `null` counts
/// as not set.
fn unknown_rules(lsp_config: &RumdlLspConfig) -> Vec<String> {
    let settings = lsp_config.settings.as_ref();
    let lists = [
        ("enableRules", lsp_config.enable_rules.as_ref()),
        ("disableRules", lsp_config.disable_rules.as_ref()),
        ("enable", settings.and_then(|settings| settings.enable.as_ref())),
        ("disable", settings.and_then(|settings| settings.disable.as_ref())),
    ];
    let listed = lists.into_iter().flat_map(|(key, names)| {
        let unknown = names.into_iter().flatten().filter(|name| !is_valid_rule_name(name));
        unknown.map(move |name| (format!("'{key}' of the editor settings"), name))
    });
    let configured = settings
        .into_iter()
        .flat_map(rule_settings)
        .filter(|(name, value)| !value.is_null() && resolve_rule_name_alias(name).is_none())
        .map(|(name, _)| ("the editor settings".to_string(), name));

    let known: Vec<String> = RULE_ALIAS_MAP.keys().map(ToString::to_string).collect();
    listed
        .chain(configured)
        .map(|(place, name)| {
            let suggestion = match suggest_similar_key(name, &known) {
                Some(id) if id.starts_with("MD") => format!(" (did you mean: {id}?)"),
                Some(alias) => format!(" (did you mean: {}?)", alias.to_lowercase()),
                None => String::new(),
            };
            format!("Unknown rule in {place}: {name}{suggestion}")
        })
        .collect()
}

/// What the editor's settings ask of a rule in vain. `merged` is `base` with those
/// settings. Anything in them that is `null` counts as not set.
fn setting_problems(lsp_config: &RumdlLspConfig, base: &Config, merged: &Config) -> Vec<String> {
    let registry = crate::config::validation_registry();
    let mut problems = Vec::new();
    let mut rules = std::collections::BTreeSet::new();
    for (name, value) in lsp_config.settings.iter().flat_map(rule_settings) {
        if value.is_null() || resolve_rule_name_alias(name).is_none() {
            continue;
        }
        let rule = normalize_rule_name(name);
        let Some(options) = value.as_object() else {
            problems.push(format!(
                "Expected a table of options for rule {rule} in the editor settings, found {}. It is ignored",
                crate::markdownlint_config::describe(value)
            ));
            continue;
        };
        for (_, severity) in options
            .iter()
            .filter(|(key, value)| camel_to_snake(key) == "severity" && !value.is_null())
            .filter(|(_, value)| editor_severity(value).is_none())
        {
            problems.push(format!(
                "Invalid severity {severity} for rule {rule}. Valid values: error, warning, info"
            ));
        }
        for (_, enabled) in options.iter().filter(|(key, _)| camel_to_snake(key) == "enabled") {
            if let Some(enabled) = json_to_toml_value(enabled).filter(|enabled| !enabled.is_bool()) {
                problems.push(format!(
                    "Type mismatch for {rule}.enabled: expected boolean, got {}",
                    toml_type_name(&enabled)
                ));
            }
        }
        let known: Vec<String> = registry.config_keys_for(&rule).into_iter().flatten().collect();
        for (key, value) in options.iter().filter(|(_, value)| !value.is_null()) {
            let option = camel_to_snake(key);
            if known.contains(&normalize_key(&option)) {
                let nested = json_to_toml_value(value)
                    .map(|value| unknown_table_array_keys(&rule, &normalize_key(&option), &value, registry));
                problems.extend(nested.into_iter().flatten().map(|warning| warning.message));
            } else {
                let suggestion = suggest_similar_key(&option, &known)
                    .map_or_else(String::new, |known| format!(" (did you mean: {known}?)"));
                problems.push(format!("Unknown option for rule {rule}: {key}{suggestion}"));
            }
        }
        rules.insert(rule);
    }

    for rule in rules {
        // The config can overrule the options in the settings, which then do nothing.
        let before = base.rules.get(&rule).map(|section| &section.values);
        let after = merged.rules.get(&rule).map(|section| &section.values);
        if before != after {
            problems.extend(registry.added_problems(&rule, base, merged, |alone| {
                *alone = merge_lsp_settings(std::mem::take(alone), lsp_config, true);
            }));
        }
    }
    problems
}

fn camel_to_snake(s: &str) -> String {
    let mut result = String::new();
    for (i, c) in s.chars().enumerate() {
        if c.is_uppercase() && i > 0 {
            result.push('_');
        }
        result.push(c.to_lowercase().next().unwrap_or(c));
    }
    result
}

impl RumdlLanguageServer {
    /// Merge LSP settings into a Config based on configuration preference
    ///
    /// This follows Ruff's pattern where editors can pass per-rule configuration
    /// via LSP initialization options. The `configuration_preference` controls
    /// whether editor settings override filesystem configs or vice versa.
    pub(super) fn merge_lsp_settings(&self, file_config: Config, lsp_config: &RumdlLspConfig) -> Config {
        let explicit_config = self.cli_config_path.is_some() || lsp_config.config_path.is_some();
        merge_lsp_settings(file_config, lsp_config, explicit_config)
    }

    /// Tell the client what was found wrong with the configuration since the last call.
    ///
    /// A message is only sent once the client has room for it, and neither linting
    /// nor starting up has to wait for its log, so a task of its own sends them.
    pub(super) fn send_config_problems(&self) {
        let problems = self.config_resolver.problems.take_unsent();
        if problems.is_empty() {
            return;
        }
        let client = self.client.clone();
        tokio::spawn(async move {
            for problem in problems {
                client.log_message(MessageType::WARNING, problem).await;
            }
        });
    }

    /// Load or reload rumdl configuration from files.
    ///
    /// A server that reads no config file (`--no-config`, or `editorOnly`
    /// without a given config) loads the defaults. Otherwise it resolves the explicit config path with this precedence:
    /// 1. `cli_config_path` -- supplied via `rumdl server --config`. Highest priority
    ///    so users distributing a canonical ruleset (e.g. a Claude Code plugin)
    ///    cannot have it overridden by editor settings.
    /// 2. `self.config.config_path` -- supplied by the client via initialization
    ///    options or `workspace/didChangeConfiguration`.
    /// 3. None -- fall through to auto-discovery in `load_config_for_lsp`, which
    ///    walks up from the workspace root rather than the process working
    ///    directory: the editor chooses where to launch the server, so that
    ///    directory can sit in a project the user is not editing.
    pub(super) async fn load_configuration(&self, notify_client: bool) {
        self.load_configuration_impl(notify_client, None, None).await
    }

    /// Internal implementation that accepts the user-config directory and the home
    /// directory for testing, mirroring `resolve_config_for_file_impl`.
    pub(crate) async fn load_configuration_impl(
        &self,
        notify_client: bool,
        user_config_dir: Option<&Path>,
        home_dir: Option<&Path>,
    ) {
        let problems = &self.config_resolver.problems;
        problems.clear();
        for problem in unknown_rules(&*self.config.read().await) {
            problems.add(problem);
        }
        if self.config_resolver.reads_no_config_file().await {
            log::info!("Using the built-in defaults (--no-config or editorOnly): no config file is read");
            self.set_server_config(ResolvedConfig::defaults(ConfigInfo::none()))
                .await;
            self.config_resolver.invalidate_cache().await;
            return;
        }
        let explicit_config_path = match self.cli_config_path.as_deref() {
            Some(path) => Some(path.to_string()),
            None => self.config.read().await.config_path.clone(),
        };

        // A multi-root workspace has no single answer here, and per-file resolution
        // already covers files in every root; the first root is the one the rest of
        // the server treats as primary.
        let workspace_root = self.workspace_roots.read().await.first().cloned();

        // Use the same discovery logic as CLI but with LSP-specific error handling
        match Self::load_config_for_lsp(
            explicit_config_path.as_deref(),
            workspace_root.as_deref(),
            user_config_dir,
            home_dir,
        ) {
            Ok(sourced_config) => {
                let info = ConfigInfo::from_trace(&sourced_config.discovery_trace);
                let loaded_files = sourced_config.loaded_files.clone();
                // They go to the client's log, not into the diagnostics of a document.
                for warning in config_warnings(&sourced_config) {
                    problems.add(warning);
                }
                self.set_server_config(ResolvedConfig::new(sourced_config, info)).await;

                if !loaded_files.is_empty() {
                    let message = format!("Loaded rumdl config from: {}", loaded_files.join(", "));
                    log::info!("{message}");
                    if notify_client {
                        self.client.log_message(MessageType::INFO, &message).await;
                    }
                } else {
                    log::info!("Using default rumdl configuration (no config files found)");
                }
            }
            Err(e) => {
                problems.add(format!("Failed to load rumdl config: {e}"));
                // Use default configuration
                self.set_server_config(ResolvedConfig::defaults(ConfigInfo::unknown()))
                    .await;
            }
        }
        // Entries resolved while the old configuration was in place can hold
        // it (a fallback copies it), so none of them may outlive the reload.
        self.config_resolver.invalidate_cache().await;
        if notify_client {
            self.send_config_problems();
        }
    }

    async fn set_server_config(&self, ResolvedConfig { config, sourced, info }: ResolvedConfig) {
        *self.rumdl_sourced.write().await = sourced;
        *self.rumdl_config.write().await = config;
        *self.rumdl_config_info.write().await = info;
    }

    /// Reload rumdl configuration from files (with client notification)
    pub(super) async fn reload_configuration(&self) {
        self.load_configuration(true).await;
    }

    /// Whether any config this server resolved reads `.editorconfig` files.
    ///
    /// The opt-in can come from a directory config, which only per-file
    /// resolution knows about, so the cache answers alongside the fallback: an
    /// entry keeps its sourced form exactly when its config opted in.
    pub(crate) async fn reads_editorconfig(&self) -> bool {
        if self.rumdl_config.read().await.global.editorconfig {
            return true;
        }
        self.config_cache
            .read()
            .await
            .values()
            .any(|entry| entry.resolved.sourced.is_some())
    }

    /// Whether `path`, resolved, is a MkDocs/Zensical config file some
    /// configuration read to decide a flavor, or a directory holding one.
    /// Covers the `INHERIT` parents, whose names say nothing (site configs
    /// themselves are known by name), and a client that reports only the
    /// directory when one is removed or renamed.
    pub(crate) async fn reads_site_config(&self, path: &Path) -> bool {
        let holds =
            |sources: std::collections::BTreeSet<PathBuf>| sources.iter().any(|source| source.starts_with(path));
        if holds(self.rumdl_config.read().await.site_config_sources()) {
            return true;
        }
        self.config_cache
            .read()
            .await
            .values()
            .any(|entry| holds(entry.resolved.config.site_config_sources()))
    }

    /// Load the workspace-level configuration, the way the CLI would inside `start_dir`.
    ///
    /// `start_dir` is the workspace root. Without one the walk falls back to the
    /// process working directory, which is right only when nothing better exists:
    /// a client that sends neither `workspaceFolders` nor `rootUri`, or a server
    /// started by hand in a terminal, where that directory is the user's own
    /// choice exactly as it is for `rumdl check`.
    ///
    /// `user_config_dir` and `home_dir` override the platform user-config directory
    /// and the home-directory walk boundary, which tests set to keep discovery
    /// inside a temporary tree.
    pub(crate) fn load_config_for_lsp(
        config_path: Option<&str>,
        start_dir: Option<&Path>,
        user_config_dir: Option<&Path>,
        home_dir: Option<&Path>,
    ) -> Result<crate::config::SourcedConfig, crate::config::ConfigError> {
        match start_dir {
            Some(dir) => crate::config::SourcedConfig::load_for_workspace(dir, config_path, user_config_dir, home_dir),
            None => crate::config::SourcedConfig::load_with_discovery_impl(
                config_path,
                None,
                false,
                user_config_dir,
                home_dir,
            ),
        }
    }

    pub(crate) async fn resolve_config_for_file(&self, file_path: &Path) -> Config {
        self.resolve_config_for_file_impl(file_path, None, None).await
    }

    pub(crate) async fn resolve_config_for_file_impl(
        &self,
        file_path: &Path,
        user_config_dir: Option<&Path>,
        home_dir_override: Option<&Path>,
    ) -> Config {
        self.config_resolver
            .resolve_config_for_file_impl(file_path, user_config_dir, home_dir_override)
            .await
    }

    /// The path the server identifies the document `uri` by, and the
    /// configuration discovered for it; the server's own configuration when
    /// the document names no file.
    ///
    /// The identifying path has its directory resolved, which loses a docs
    /// directory a directory symlink leads through. Site detection is told the
    /// path the editor named, so the page is still a page of that site.
    pub(crate) async fn document_config(&self, uri: &Url) -> (Option<PathBuf>, Config) {
        let DocumentConfig { path, config, .. } = self.document_config_with_warnings(uri).await;
        (path, config)
    }

    /// [`Self::document_config`] together with what [`Self::note_document_problems`]
    /// needs to know about it.
    pub(super) async fn document_config_with_warnings(&self, uri: &Url) -> DocumentConfig {
        let Some(path) = super::resolve_uri(uri) else {
            let config = self.rumdl_config.read().await.clone();
            return DocumentConfig {
                path: None,
                base: config.clone(),
                config,
                warnings: Vec::new(),
            };
        };
        let resolved = self.config_resolver.resolve_directory_config(&path, None, None).await;
        let base = resolved.config.clone();
        let (mut config, warnings) = resolved.for_file(&path);
        if let Ok(named) = uri.to_file_path() {
            config.name_file(&path, &named);
        }
        DocumentConfig {
            path: Some(path),
            config,
            base,
            warnings,
        }
    }

    /// Record what the editor's settings and `.editorconfig` ask of a document in
    /// vain. `config` is what `document` becomes with the editor's settings, and
    /// `runs` whether a rule runs for the document, without which no property can
    /// contradict it.
    pub(super) fn note_document_problems(
        &self,
        document: DocumentConfig,
        config: &Config,
        lsp_config: &RumdlLspConfig,
        runs: impl Fn(&str) -> bool,
    ) {
        let DocumentConfig {
            path,
            base,
            mut warnings,
            ..
        } = document;
        let without_editorconfig = self.merge_lsp_settings(base.clone(), lsp_config);

        for problem in setting_problems(lsp_config, &base, &without_editorconfig) {
            self.config_resolver.problems.add(problem);
        }

        if let Some(path) = path.filter(|_| config.global.editorconfig) {
            let mkdocs = editorconfig::is_mkdocs(config, &path);
            warnings.extend(editorconfig::indent_problems(&without_editorconfig, config, mkdocs));
        }
        for warning in warnings {
            if warning.rule.is_none_or(&runs) {
                self.config_resolver.problems.add(warning.message);
            }
        }
    }

    /// Answer `rumdl/configInfo`: where the configuration the document is
    /// linted under came from. A document that names no file is linted under
    /// the server's own configuration, so that is the one described.
    pub(crate) async fn config_info(&self, params: ConfigInfoParams) -> tower_lsp::jsonrpc::Result<ConfigInfo> {
        Ok(match super::resolve_uri(&params.text_document.uri) {
            Some(path) => self.config_resolver.resolve_config_info_for_file(&path).await,
            None => self.rumdl_config_info.read().await.clone(),
        })
    }

    /// Tell a client that asked for it that `rumdl/configInfo` may now answer
    /// differently, after the configuration was reloaded or its cache cleared.
    pub(super) async fn notify_config_changed(&self) {
        if *self.client_wants_config_changed.read().await {
            self.client
                .send_notification::<ConfigChanged>(ConfigChangedParams {})
                .await;
        }
    }
}

/// The `rumdl/configChanged` notification, which carries nothing: the client
/// asks again for the documents it cares about.
enum ConfigChanged {}

/// Empty parameters, sent as `{}`: JSON-RPC allows only an object or an
/// array, and tower-lsp always sends the parameters it is given.
#[derive(serde::Serialize, serde::Deserialize)]
struct ConfigChangedParams {}

impl tower_lsp::lsp_types::notification::Notification for ConfigChanged {
    type Params = ConfigChangedParams;
    const METHOD: &'static str = CONFIG_CHANGED_NOTIFICATION;
}

impl ConfigResolver {
    /// Drop every cached per-file configuration. A resolve that began before
    /// this does not store its answer afterwards: it may hold what was cleared.
    pub(crate) async fn invalidate_cache(&self) {
        let mut cache = self.config_cache.write().await;
        self.config_cache_epoch
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        cache.clear();
    }

    /// The config file named with `--config` or the client's `configPath`, as
    /// the server identifies paths (see [`super::resolve_document_path`]), when
    /// one applies. A relative path is read from the server's working
    /// directory, so it is resolved against that.
    pub(crate) async fn explicit_config_file(&self) -> Option<PathBuf> {
        if self.no_config {
            return None;
        }
        let path = match &self.cli_config_path {
            Some(path) => path.clone(),
            None => self.config.read().await.config_path.clone()?,
        };
        std::path::absolute(path)
            .ok()
            .map(|path| super::resolve_document_path(&path))
    }

    /// Whether the server reads no config file: under `rumdl server
    /// --no-config`, and under the `editorOnly` preference unless the server was
    /// given a config (`--config` or the client's `configPath`), which
    /// `editorOnly` keeps. No discovered config then selects, excludes or
    /// interprets a file; documents get the defaults and the editor's settings.
    pub(crate) async fn reads_no_config_file(&self) -> bool {
        if self.no_config {
            return true;
        }
        let lsp_config = self.config.read().await;
        lsp_config.configuration_preference == ConfigurationPreference::EditorOnly
            && self.cli_config_path.is_none()
            && lsp_config.config_path.is_none()
    }

    /// The root configuration used to select files during a workspace scan.
    pub(crate) async fn workspace_config(&self) -> Config {
        self.rumdl_config.read().await.clone()
    }

    /// Resolve the complete configuration used to interpret one document.
    ///
    /// Project and `.editorconfig` settings are resolved for the path first;
    /// editor settings are then layered according to `configurationPreference`.
    pub(crate) async fn resolve_effective_config_for_file(&self, file_path: &Path) -> Config {
        let file_config = self.resolve_config_for_file(file_path).await;
        let lsp_config = self.config.read().await.clone();
        let explicit_config = self.cli_config_path.is_some() || lsp_config.config_path.is_some();
        merge_lsp_settings(file_config, &lsp_config, explicit_config)
    }

    /// Resolve configuration for a specific file
    ///
    /// This method searches for a configuration file starting from the file's directory
    /// and walking up the directory tree until a workspace root is hit or a config is found.
    ///
    /// Results are cached to avoid repeated filesystem access.
    ///
    /// When an explicit config path is set -- either via `rumdl server --config`
    /// (`cli_config_path`) or by the client (`self.config.config_path`) -- per-file
    /// discovery is skipped entirely and the already-loaded `rumdl_config` is returned.
    /// This mirrors the CLI's "explicit config is standalone" rule (see
    /// `src/config/loading.rs::load_with_discovery_impl`) and ensures that a distributed
    /// ruleset is not silently overridden by `.rumdl.toml` files in the user's project.
    /// When no config file is read (see `reads_no_config_file`), every file
    /// resolves to the defaults.
    pub(crate) async fn resolve_config_for_file(&self, file_path: &std::path::Path) -> Config {
        self.resolve_config_for_file_impl(file_path, None, None).await
    }

    /// Internal implementation that accepts the user-config directory and the home
    /// directory for testing, mirroring `SourcedConfig::load_with_discovery_impl`.
    /// Both are resolved from the platform when not given.
    pub(crate) async fn resolve_config_for_file_impl(
        &self,
        file_path: &std::path::Path,
        user_config_dir: Option<&std::path::Path>,
        home_dir_override: Option<&std::path::Path>,
    ) -> Config {
        self.resolve_with_info_impl(file_path, user_config_dir, home_dir_override)
            .await
            .0
    }

    /// Where the configuration of `file_path` came from, resolved (and cached)
    /// exactly as the configuration itself is.
    pub(crate) async fn resolve_config_info_for_file(&self, file_path: &Path) -> ConfigInfo {
        self.resolve_with_info_impl(file_path, None, None).await.1
    }

    /// [`Self::resolve_config_for_file_impl`] together with where the
    /// configuration came from.
    pub(crate) async fn resolve_with_info_impl(
        &self,
        file_path: &std::path::Path,
        user_config_dir: Option<&std::path::Path>,
        home_dir_override: Option<&std::path::Path>,
    ) -> (Config, ConfigInfo) {
        let resolved = self
            .resolve_directory_config(file_path, user_config_dir, home_dir_override)
            .await;
        let info = resolved.info.clone();
        (resolved.for_file(file_path).0, info)
    }

    /// The configuration for every file in the directory of `file_path`, before
    /// `.editorconfig`, which can tell those files apart.
    async fn resolve_directory_config(
        &self,
        file_path: &std::path::Path,
        user_config_dir: Option<&std::path::Path>,
        home_dir_override: Option<&std::path::Path>,
    ) -> ResolvedConfig {
        let epoch = self.config_cache_epoch.load(std::sync::atomic::Ordering::SeqCst);
        if self.reads_no_config_file().await {
            return ResolvedConfig::defaults(ConfigInfo::none());
        }
        if self.cli_config_path.is_some() || self.config.read().await.config_path.is_some() {
            log::debug!(
                "Explicit config path set; bypassing per-file discovery for {}",
                file_path.display()
            );
            return self.server_config().await;
        }

        // Get the directory to start searching from
        let search_dir = file_path.parent().unwrap_or(file_path).to_path_buf();

        // Check cache first
        {
            let cache = self.config_cache.read().await;
            if let Some(entry) = cache.get(&search_dir) {
                // If the cached entry is a global fallback, check whether a config file
                // has since been created in the directory. If so, treat as a cache miss
                // so we pick up the new config file.
                if entry.from_global_fallback {
                    let config_now_exists = RUMDL_CONFIG_FILES
                        .iter()
                        .chain(MARKDOWNLINT_CONFIG_FILES.iter())
                        .any(|name| search_dir.join(name).exists());
                    if config_now_exists {
                        log::debug!(
                            "Config cache fallback entry for {} is stale: config file now exists, re-resolving",
                            search_dir.display()
                        );
                        // Drop the read lock and fall through to cache miss path
                    } else {
                        log::debug!(
                            "Config cache hit for directory: {} (loaded from: global/user fallback)",
                            search_dir.display(),
                        );
                        return entry.resolved.clone();
                    }
                } else {
                    let source_owned: String;
                    let source: &str = if let Some(path) = &entry.config_file {
                        source_owned = path.to_string_lossy().to_string();
                        &source_owned
                    } else {
                        "<unknown>"
                    };
                    log::debug!(
                        "Config cache hit for directory: {} (loaded from: {})",
                        search_dir.display(),
                        source
                    );
                    return entry.resolved.clone();
                }
            }
        }

        // Cache miss - need to search for config
        log::debug!(
            "Config cache miss for directory: {}, searching for config...",
            search_dir.display()
        );

        // Try to find workspace root for this file, and note whether it is the root
        // the server loaded its own configuration from.
        let (workspace_root, in_primary_root) = {
            let workspace_roots = self.workspace_roots.read().await;
            let root = workspace_roots
                .iter()
                .find(|root| search_dir.starts_with(root))
                .cloned();
            let is_primary = match (&root, workspace_roots.first()) {
                (Some(root), Some(primary)) => root == primary,
                _ => false,
            };
            (root, is_primary)
        };

        // Resolve the home-directory boundary so a user-level `~/.rumdl.toml` is not
        // mistaken for a project config; it stays a user-config fallback instead,
        // preserving the platform user-config directory's precedence over the dotfile.
        let home_dir = home_dir_override
            .map(std::path::Path::to_path_buf)
            .or_else(crate::config::user_paths::process_home_path);

        // Walk upward from the file's directory, bounded by the workspace root and the
        // home directory. Candidates are nearest-first; load the first that parses so a
        // malformed nearer config falls through to the next one up, mirroring the CLI.
        let candidates = crate::config::collect_project_config_candidates(
            &search_dir,
            workspace_root.as_deref(),
            home_dir.as_deref(),
        );

        // These candidates were discovered, not named by the user, so they load through
        // the discovery loader: it keeps the user config as a base under a markdownlint
        // project config, which is what `rumdl check` resolves for the same file. The
        // explicit-config loader is standalone and belongs to the `--config` path above.
        let mut resolution = ResolvedProjectConfig::NotFound;
        for config_path in candidates {
            match crate::config::SourcedConfig::load_discovered_within(
                &config_path,
                user_config_dir,
                home_dir.as_deref(),
                workspace_root.as_deref(),
            ) {
                Ok(sourced) => {
                    log::debug!("Found config file: {}", config_path.display());
                    for warning in config_warnings(&sourced) {
                        self.problems.add(warning);
                    }
                    let info = ConfigInfo::discovered(&config_path);
                    resolution = ResolvedProjectConfig::Loaded(Box::new(LoadedProjectConfig {
                        resolved: ResolvedConfig::new(sourced, info),
                        path: config_path,
                    }));
                    break;
                }
                Err(DiscoveredConfigError::ProjectConfig(e)) => {
                    self.problems.add(format!("Failed to load rumdl config: {e}"));
                }
                Err(DiscoveredConfigError::UserConfig(e)) => {
                    self.problems.add(format!(
                        "Cannot resolve {}: {e}. Using default rules until the user config is fixed.",
                        config_path.display()
                    ));
                    resolution = ResolvedProjectConfig::Unresolvable;
                    break;
                }
            }
        }

        // The user config lives outside the workspace, so nothing this server watches
        // changes when it is repaired. Answering with defaults and skipping the cache
        // keeps the file linting on the next resolution instead of for the session.
        if matches!(resolution, ResolvedProjectConfig::Unresolvable) {
            return ResolvedConfig::defaults(ConfigInfo::unknown());
        }

        // Use found config or fall back to global/user config loaded at initialization
        let (resolved, config_file) = match resolution {
            ResolvedProjectConfig::Loaded(loaded) => (loaded.resolved, Some(loaded.path)),
            _ => {
                let fallback = self
                    .fallback_config_for(
                        workspace_root.as_deref(),
                        in_primary_root,
                        user_config_dir,
                        home_dir.as_deref(),
                    )
                    .await;
                // The config this root cannot resolve lies outside it, so nothing this
                // server watches changes when it is repaired. Answering with defaults
                // and skipping the cache keeps the file resolving on the next request.
                let Some(fallback) = fallback else {
                    return ResolvedConfig::defaults(ConfigInfo::unknown());
                };
                (fallback, None)
            }
        };

        // Cache the result
        let from_global = config_file.is_none();
        let entry = ConfigCacheEntry {
            resolved: resolved.clone(),
            config_file,
            from_global_fallback: from_global,
        };

        let mut cache = self.config_cache.write().await;
        if self.config_cache_epoch.load(std::sync::atomic::Ordering::SeqCst) == epoch {
            cache.insert(search_dir, entry);
        }
        drop(cache);

        resolved
    }

    /// The configuration the server loaded for itself.
    async fn server_config(&self) -> ResolvedConfig {
        ResolvedConfig {
            config: self.rumdl_config.read().await.clone(),
            sourced: self.rumdl_sourced.read().await.clone(),
            info: self.rumdl_config_info.read().await.clone(),
        }
    }

    /// The configuration for a file whose own scope holds no config file.
    ///
    /// The per-file walk stops at the workspace root, so a config living above the
    /// root is still the one `rumdl check` would resolve there. That is what the
    /// server loaded at startup, but only for the root it treats as primary: every
    /// other root is a separate project, and answering with the primary root's
    /// config would lint one project under another's settings. Those roots resolve
    /// their own scope instead. A file in no root at all keeps the startup config,
    /// which is the only scope the server has for it.
    ///
    /// `None` means that root's scope could not be resolved. Answering with the
    /// startup config would put the project straight back under another project's
    /// settings, so the caller answers with defaults, the same way it does for a
    /// user config it cannot read.
    async fn fallback_config_for(
        &self,
        workspace_root: Option<&Path>,
        in_primary_root: bool,
        user_config_dir: Option<&Path>,
        home_dir: Option<&Path>,
    ) -> Option<ResolvedConfig> {
        if let Some(root) = workspace_root.filter(|_| !in_primary_root) {
            match crate::config::SourcedConfig::load_for_workspace(root, None, user_config_dir, home_dir) {
                Ok(sourced) => {
                    log::debug!(
                        "No project config found; using the scope of workspace root {}",
                        root.display()
                    );
                    for warning in config_warnings(&sourced) {
                        self.problems.add(warning);
                    }
                    let info = ConfigInfo::from_trace(&sourced.discovery_trace);
                    return Some(ResolvedConfig::new(sourced, info));
                }
                Err(e) => {
                    self.problems.add(format!(
                        "Cannot resolve the configuration of workspace root {}: {e}. Using default rules until it is fixed.",
                        root.display()
                    ));
                    return None;
                }
            }
        }

        log::debug!("No project config found; using global/user fallback config");
        Some(self.server_config().await)
    }
}

/// What a loaded config has to tell its author: the settings that do not validate,
/// then the values and files that loading left out.
pub(super) fn config_warnings(sourced: &SourcedConfig<crate::config::ConfigLoaded>) -> Vec<String> {
    crate::config::validate_builtin_config(sourced)
        .into_iter()
        .map(|warning| warning.message)
        .chain(sourced.discovery_warnings.iter().cloned())
        .collect()
}

#[cfg(test)]
mod preference_tests {
    use super::*;

    /// A filesystem configuration that differs from the defaults.
    fn file_config() -> Config {
        let mut config = Config::default();
        config.global.line_length = crate::types::LineLength::new(40);
        config.global.disable.push("MD013".to_string());
        config
    }

    #[test]
    fn editor_only_ignores_the_filesystem_config_without_editor_settings() {
        let lsp_config = RumdlLspConfig {
            configuration_preference: ConfigurationPreference::EditorOnly,
            settings: None,
            ..Default::default()
        };
        let merged = merge_lsp_settings(file_config(), &lsp_config, false);
        assert_eq!(
            merged.global.line_length.get(),
            Config::default().global.line_length.get()
        );
        assert!(merged.global.disable.is_empty(), "{:?}", merged.global.disable);
    }

    #[test]
    fn editor_only_applies_editor_settings_over_the_defaults() {
        let lsp_config = RumdlLspConfig {
            configuration_preference: ConfigurationPreference::EditorOnly,
            settings: Some(LspRuleSettings {
                line_length: Some(100),
                ..Default::default()
            }),
            ..Default::default()
        };
        let merged = merge_lsp_settings(file_config(), &lsp_config, false);
        assert_eq!(merged.global.line_length.get(), 100);
        assert!(merged.global.disable.is_empty(), "{:?}", merged.global.disable);
    }

    /// The consumers of a `Config` compare the names in it with rule IDs.
    #[test]
    fn aliases_in_the_rule_lists_become_ids() {
        for preference in [
            ConfigurationPreference::EditorFirst,
            ConfigurationPreference::FilesystemFirst,
            ConfigurationPreference::EditorOnly,
        ] {
            let lsp_config = RumdlLspConfig {
                configuration_preference: preference,
                enable_rules: Some(vec!["ul-style".to_string()]),
                disable_rules: Some(vec!["hr-style".to_string()]),
                settings: Some(LspRuleSettings {
                    enable: Some(vec!["Table-Format".to_string()]),
                    disable: Some(vec!["no-bare-urls".to_string()]),
                    ..Default::default()
                }),
                ..Default::default()
            };
            let global = merge_lsp_settings(Config::default(), &lsp_config, false).global;
            assert_eq!(global.enable, ["MD004", "MD060"], "{preference:?}");
            assert_eq!(global.extend_disable, ["MD035", "MD034"], "{preference:?}");
        }
    }

    /// An option is known in every spelling that sets it, and in no other.
    #[test]
    fn only_unknown_options_are_reported() {
        let problems = |rule: &str, option: &str| {
            let rules = [(rule.to_string(), serde_json::json!({ option: 1 }))].into();
            let lsp_config = RumdlLspConfig {
                settings: Some(LspRuleSettings {
                    rules,
                    ..Default::default()
                }),
                ..Default::default()
            };
            let mut problems = setting_problems(&lsp_config, &Config::default(), &Config::default());
            problems.retain(|problem| problem.starts_with("Unknown option"));
            problems
        };
        let mut options = 0;
        for (rule, schema) in &crate::config::validation_registry().rule_schemas {
            for option in schema.keys() {
                let snake = option.replace('-', "_");
                let mut words = snake.split('_');
                let mut camel = words.next().unwrap().to_string();
                for word in words {
                    camel.push_str(&word[..1].to_uppercase());
                    camel.push_str(&word[1..]);
                }
                for spelling in [&snake.replace('_', "-"), &snake, &camel] {
                    assert_eq!(problems(rule, spelling), [""; 0], "{rule}");
                }
                options += 1;
            }
            let unknown = format!("Unknown option for rule {rule}: asdfqwerAsdfqwer");
            assert_eq!(problems(rule, "asdfqwerAsdfqwer"), [unknown]);
        }
        assert!(options > 100, "{options}");
    }

    #[test]
    fn the_other_preferences_keep_the_filesystem_config_without_editor_settings() {
        for preference in [
            ConfigurationPreference::EditorFirst,
            ConfigurationPreference::FilesystemFirst,
        ] {
            let lsp_config = RumdlLspConfig {
                configuration_preference: preference,
                settings: None,
                ..Default::default()
            };
            let merged = merge_lsp_settings(file_config(), &lsp_config, false);
            assert_eq!(merged.global.line_length.get(), 40, "{preference:?}");
        }
    }

    /// A rule can be named by its ID and by an alias at once. The settings are kept
    /// in no particular order, so this looks at several copies.
    #[test]
    fn settings_under_a_rule_id_overrule_those_under_an_alias() {
        for preference in [
            ConfigurationPreference::EditorFirst,
            ConfigurationPreference::FilesystemFirst,
            ConfigurationPreference::EditorOnly,
        ] {
            for (id, alias) in [("MD034", "NO-BARE-URLS"), ("md034", "no-bare-urls")] {
                for _ in 0..32 {
                    let settings = serde_json::json!({
                        id: {"first": 1, "severity": "error"},
                        alias: {"first": 2, "second": 2, "severity": "info"},
                    });
                    let lsp_config = RumdlLspConfig {
                        configuration_preference: preference,
                        settings: Some(serde_json::from_value(settings).unwrap()),
                        ..Default::default()
                    };
                    let merged = merge_lsp_settings(file_config(), &lsp_config, false);
                    let rule = &merged.rules["MD034"];
                    let options = serde_json::to_value(&rule.values).unwrap();
                    assert_eq!(
                        options,
                        serde_json::json!({"first": 1, "second": 2}),
                        "{preference:?} {id}"
                    );
                    assert_eq!(rule.severity, Some(crate::rule::Severity::Error), "{preference:?} {id}");
                }
            }
        }
    }
}

#[cfg(test)]
mod frontmatter_alias_tests {
    use super::*;
    use crate::rules::md013_line_length::MD013Config;

    #[test]
    fn editor_frontmatter_settings_replace_equivalent_file_options() {
        for file_key in ["frontmatter", "front-matter", "front_matter", "Front-Matter"] {
            for editor_key in ["frontmatter", "front-matter", "front_matter", "frontMatter"] {
                for enabled in [false, true] {
                    let mut config = Config::default();
                    let rule = config.rules.entry("MD013".into()).or_default();
                    rule.values.insert(file_key.into(), toml::Value::Boolean(!enabled));
                    rule.values.insert("line-length".into(), toml::Value::Integer(40));
                    apply_rule_config(&mut config, "MD013", &serde_json::json!({editor_key: enabled}));
                    let actual: MD013Config = crate::rule_config_serde::load_rule_config(&config);
                    assert_eq!(actual.front_matter, enabled, "{file_key} -> {editor_key}");
                    assert_eq!(actual.line_length.get(), 40);
                    assert_eq!(config.rules["MD013"].values.len(), 2);
                }
            }
        }
    }
}
