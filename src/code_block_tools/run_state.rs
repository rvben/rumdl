//! Invocation-scoped accounting, shared by files and tool phases.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

/// Only the runtime can issue this permission. Every tool process, including
/// a version probe, must present it at launch.
#[derive(Debug)]
pub(super) struct ToolPermission {
    document: Option<(PathBuf, PathBuf)>,
}

impl ToolPermission {
    pub(super) fn workspace(&self) -> Option<&Path> {
        self.document.as_ref().map(|(root, _)| root.as_path())
    }

    pub(super) fn check(&self) -> std::io::Result<()> {
        if let Some((root, file)) = &self.document
            && (!file.is_file() || !file.starts_with(root) || !file.canonicalize()?.starts_with(root))
        {
            return Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "Document outside approved folder",
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Default)]
pub struct RunState {
    permission: Option<ToolPermission>,
    executions: AtomicUsize,
    aborted: AtomicBool,
    cached_checks: AtomicUsize,
    warnings: Mutex<BTreeMap<String, String>>,
    pub(super) versions: super::versions::VersionState,
}

// Operational state is excluded from configuration serialization and identity.
impl PartialEq for RunState {
    fn eq(&self, _other: &Self) -> bool {
        true
    }
}
impl Eq for RunState {}

impl RunState {
    /// Grant permission for this invocation to run configured external commands.
    /// Only the caller can grant it. Configuration files never supply run state.
    pub fn with_external_tools() -> Self {
        Self {
            permission: Some(ToolPermission { document: None }),
            ..Self::default()
        }
    }

    #[cfg(feature = "native")]
    pub(crate) fn for_editor_document(root: &Path, file: &Path) -> Option<Self> {
        let permission = ToolPermission {
            document: Some((root.to_owned(), file.to_owned())),
        };
        permission.check().ok()?;
        Some(Self {
            permission: Some(permission),
            ..Self::default()
        })
    }

    pub(super) fn permission(&self) -> Option<&ToolPermission> {
        self.permission.as_ref()
    }

    pub fn abort(&self) {
        self.aborted.store(true, Ordering::Relaxed);
    }
    pub fn aborted(&self) -> bool {
        self.aborted.load(Ordering::Relaxed)
    }
    pub fn record_execution(&self) {
        self.executions.fetch_add(1, Ordering::Relaxed);
    }
    pub fn record_cached_check(&self) {
        self.cached_checks.fetch_add(1, Ordering::Relaxed);
    }
    pub fn checked_anything(&self) -> bool {
        self.executions.load(Ordering::Relaxed) > 0 || self.cached_checks.load(Ordering::Relaxed) > 0
    }
    pub fn warn(&self, key: String, message: String) {
        self.warnings
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .entry(key)
            .or_insert(message);
    }
    pub fn warnings(&self) -> Vec<String> {
        self.warnings
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .values()
            .cloned()
            .collect()
    }
}
