//! Where the configuration of a document came from, for the `rumdl/configInfo`
//! request.
//!
//! An editor can lint a project that never chose rumdl differently from one
//! that did, for instance by showing its warnings less prominently. Deciding
//! that needs the answer discovery gave for the document, not a guess from the
//! files the editor can see: discovery walks above the workspace, reads user
//! configs and honours `--config`, none of which the editor knows about.

use std::path::Path;

use serde::{Deserialize, Serialize};
use tower_lsp::lsp_types::TextDocumentIdentifier;

use crate::config::MARKDOWNLINT_CONFIG_FILES;
use crate::config::discovery_trace::{DiscoveryTrace, SearchStage};

/// The request an editor sends to ask where a document's configuration came from.
pub const CONFIG_INFO_REQUEST: &str = "rumdl/configInfo";

/// The notification sent, to a client that asked for it, when the answer to
/// [`CONFIG_INFO_REQUEST`] may have changed for any document.
pub const CONFIG_CHANGED_NOTIFICATION: &str = "rumdl/configChanged";

/// The `experimental` capability key, on both sides, under which this
/// extension is advertised.
pub const EXPERIMENTAL_KEY: &str = "rumdl";

/// Parameters of [`CONFIG_INFO_REQUEST`].
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigInfoParams {
    pub text_document: TextDocumentIdentifier,
}

/// What kind of configuration file a document is linted under.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ConfigKind {
    /// A config named with `rumdl server --config` or the client's `configPath`.
    Explicit,
    /// A rumdl config file (`.rumdl.toml`, `rumdl.toml`, `.config/rumdl.toml`,
    /// or a `pyproject.toml` with a rumdl section) found for the document.
    Project,
    /// A markdownlint config file found for the document.
    Markdownlint,
    /// Only a user-level config: no project chose any setting.
    User,
    /// No config file: the built-in defaults, under `--no-config`, the
    /// `editorOnly` preference, or because none exists.
    None,
    /// The configuration that applies could not be resolved (a config the
    /// server cannot read), so the document is linted with the defaults until
    /// it is fixed. Not the same as [`ConfigKind::None`]: a config may well exist.
    Unknown,
}

/// The answer to [`CONFIG_INFO_REQUEST`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigInfo {
    pub kind: ConfigKind,
    /// The config file the kind names; absent for `none` and `unknown`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
}

impl ConfigInfo {
    pub(crate) const fn none() -> Self {
        Self {
            kind: ConfigKind::None,
            path: None,
        }
    }

    pub(crate) const fn unknown() -> Self {
        Self {
            kind: ConfigKind::Unknown,
            path: None,
        }
    }

    /// The source of a configuration loaded by discovery, read from the files
    /// that discovery selected. A markdownlint config is loaded over the user
    /// config, so both are selected; the most specific selection names the source.
    pub(crate) fn from_trace(trace: &DiscoveryTrace) -> Self {
        let rank = |stage: &SearchStage| match stage {
            SearchStage::Explicit => 0,
            SearchStage::Project => 1,
            SearchStage::Markdownlint => 2,
            SearchStage::User => 3,
        };
        trace
            .selected()
            .min_by_key(|(stage, _)| rank(stage))
            .map_or_else(Self::none, |(stage, path)| Self {
                kind: match stage {
                    SearchStage::Explicit => ConfigKind::Explicit,
                    SearchStage::Project => ConfigKind::Project,
                    SearchStage::Markdownlint => ConfigKind::Markdownlint,
                    SearchStage::User => ConfigKind::User,
                },
                path: Some(path.to_string()),
            })
    }

    /// The source of a config file found by the server's own per-document walk,
    /// which looks for rumdl and markdownlint files alike.
    pub(crate) fn discovered(path: &Path) -> Self {
        let is_markdownlint = path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| MARKDOWNLINT_CONFIG_FILES.contains(&name));
        Self {
            kind: if is_markdownlint {
                ConfigKind::Markdownlint
            } else {
                ConfigKind::Project
            },
            path: Some(path.to_string_lossy().into_owned()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::discovery_trace::TraceEvent;

    fn selected(stage: SearchStage, path: &str) -> TraceEvent {
        TraceEvent::Selected {
            stage,
            path: path.to_string(),
            shadows: Vec::new(),
            profile_fallback: false,
        }
    }

    fn trace(events: Vec<TraceEvent>) -> DiscoveryTrace {
        let mut trace = DiscoveryTrace::default();
        for event in events {
            trace.record(event);
        }
        trace
    }

    #[test]
    fn nothing_selected_is_none() {
        assert_eq!(ConfigInfo::from_trace(&trace(vec![])), ConfigInfo::none());
    }

    #[test]
    fn a_markdownlint_config_over_the_user_config_is_markdownlint() {
        let info = ConfigInfo::from_trace(&trace(vec![
            selected(SearchStage::User, "/home/u/.config/rumdl/rumdl.toml"),
            selected(SearchStage::Markdownlint, "/p/.markdownlint.yaml"),
        ]));
        assert_eq!(info.kind, ConfigKind::Markdownlint);
        assert_eq!(info.path.as_deref(), Some("/p/.markdownlint.yaml"));
    }

    #[test]
    fn a_user_config_alone_is_user() {
        let info = ConfigInfo::from_trace(&trace(vec![selected(SearchStage::User, "/home/u/.rumdl.toml")]));
        assert_eq!(info.kind, ConfigKind::User);
    }

    #[test]
    fn discovered_files_are_classified_by_name() {
        for name in MARKDOWNLINT_CONFIG_FILES {
            let path = Path::new("/p").join(name);
            assert_eq!(ConfigInfo::discovered(&path).kind, ConfigKind::Markdownlint, "{name}");
        }
        for name in crate::config::RUMDL_CONFIG_FILES {
            let path = Path::new("/p").join(name);
            assert_eq!(ConfigInfo::discovered(&path).kind, ConfigKind::Project, "{name}");
        }
    }

    #[test]
    fn serializes_as_the_wire_shape() {
        let info = ConfigInfo::discovered(Path::new("/p/.rumdl.toml"));
        assert_eq!(
            serde_json::to_value(&info).unwrap(),
            serde_json::json!({"kind": "project", "path": "/p/.rumdl.toml"})
        );
        assert_eq!(
            serde_json::to_value(ConfigInfo::none()).unwrap(),
            serde_json::json!({"kind": "none"})
        );
    }
}

#[cfg(test)]
#[path = "config_info_tests.rs"]
mod server_tests;
