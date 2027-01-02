//! Startup approvals are independent of editor settings and workspace notifications.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::code_block_tools::{CodeBlockToolsConfig, run_state::RunState};
use crate::config::Config;

#[derive(Clone, Default)]
pub(super) struct ToolRoots(Arc<BTreeMap<PathBuf, Option<CodeBlockToolsConfig>>>);

impl ToolRoots {
    /// Capture settings before accepting a client, once even for a TCP listener.
    pub(super) fn load(roots: &[PathBuf], config_path: Option<&str>, no_config: bool) -> super::Result<Self> {
        let mut approved = BTreeMap::new();
        for path in roots {
            if !path.is_absolute() || !path.is_dir() {
                return Err("--allow-code-block-tools requires an absolute path to an existing directory".into());
            }
            if no_config {
                continue;
            }
            let root = path.canonicalize()?;
            // Normal LSP discovery reports config errors. Keep an invalid child
            // in the map so it cannot inherit a parent's permission on reload.
            let settings = match super::RumdlLanguageServer::load_config_for_lsp(config_path, Some(&root), None, None) {
                Ok(sourced) => {
                    let config: Config = sourced.into_validated_unchecked().into();
                    Some(config.code_block_tools)
                }
                Err(_) => None,
            };
            approved.insert(root, settings);
        }
        Ok(Self(Arc::new(approved)))
    }

    /// The nearest approved folder owns the document. Never fall back to a
    /// parent's approval if a nested folder's settings have changed.
    pub(super) fn for_document(&self, path: Option<&Path>, settings: &CodeBlockToolsConfig) -> Option<RunState> {
        if self.0.is_empty() {
            return None;
        }
        let path = path?;
        let directory = path.parent()?.canonicalize().ok()?;
        let (root, approved) = directory.ancestors().find_map(|dir| self.0.get_key_value(dir))?;
        if !settings.matches_approved_settings(approved.as_ref()?) {
            return None;
        }
        RunState::for_editor_document(root, &directory.join(path.file_name()?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn no_config_does_not_load_or_approve_folder_settings() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(".rumdl.toml"), "[invalid").unwrap();
        let roots = ToolRoots::load(&[dir.path().to_owned()], None, true).unwrap();
        assert!(roots.0.is_empty());
        assert!(!CodeBlockToolsConfig::default().enabled);
    }

    #[test]
    fn an_invalid_folder_cannot_borrow_its_parents_permission_after_repair() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let child = root.join("docs");
        fs::create_dir(&child).unwrap();
        let config = "[code-block-tools]\nenabled = true\n";
        fs::write(root.join(".rumdl.toml"), config).unwrap();
        fs::write(child.join(".rumdl.toml"), "[invalid").unwrap();
        let folders = [root.clone(), child.clone()];
        let roots = ToolRoots::load(&folders, None, false).unwrap();
        let settings = roots.0[&root].as_ref().unwrap();
        fs::write(root.join("a.md"), "# A").unwrap();
        fs::write(child.join("b.md"), "# B").unwrap();
        fs::write(child.join(".rumdl.toml"), config).unwrap();
        assert!(roots.for_document(Some(&root.join("a.md")), settings).is_some());
        assert!(roots.for_document(Some(&child.join("b.md")), settings).is_none());
        let refreshed = ToolRoots::load(&folders, None, false).unwrap();
        assert!(refreshed.for_document(Some(&child.join("b.md")), settings).is_some());
    }

    #[cfg(unix)]
    #[test]
    fn a_document_must_stay_inside_the_approved_folder_until_launch() {
        use crate::code_block_tools::{ToolDefinition, ToolExecutor};
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("workspace");
        fs::create_dir(&root).unwrap();
        fs::write(root.join(".rumdl.toml"), "[code-block-tools]\nenabled = true\n").unwrap();
        let path = root.join("doc.md");
        let outside = dir.path().join("outside.md");
        fs::write(&outside, "# Outside").unwrap();
        fs::write(&path, "# Inside").unwrap();
        let roots = ToolRoots::load(&[root], None, false).unwrap();
        let settings = roots.0.values().next().unwrap().as_ref().unwrap();
        let state = Arc::new(roots.for_document(Some(&path), settings).unwrap());
        let executor = ToolExecutor::new(5000).with_run_state(state.clone());
        let tool = ToolDefinition {
            command: ["/bin/sh", "-c", "pwd -P"].map(String::from).to_vec(),
            stdin: false,
            ..Default::default()
        };
        fs::remove_file(&path).unwrap();
        std::os::unix::fs::symlink(&outside, &path).unwrap();
        assert!(roots.for_document(Some(&path), settings).is_none());
        let error = executor.lint(&tool, "", None).unwrap_err();
        assert!(error.to_string().contains("outside approved folder"), "{error}");
        assert!(!state.checked_anything());
        fs::remove_file(&path).unwrap();
        fs::write(&path, "# Inside").unwrap();
        let output = executor.lint(&tool, "", None).unwrap();
        assert_eq!(
            Path::new(output.stdout.trim()),
            path.parent().unwrap().canonicalize().unwrap()
        );
        assert!(state.checked_anything());
    }

    /// `cmd.exe` cannot start in a verbatim `\\?\C:\` folder. It warns on stderr, runs
    /// the command in the Windows folder instead, and still exits 0.
    #[cfg(windows)]
    #[test]
    fn a_shell_wrapper_runs_in_the_approved_folder() {
        use crate::code_block_tools::{ToolDefinition, ToolExecutor};
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(".rumdl.toml"), "[code-block-tools]\nenabled = true\n").unwrap();
        let path = dir.path().join("doc.md");
        fs::write(&path, "# Inside").unwrap();
        let roots = ToolRoots::load(&[dir.path().to_owned()], None, false).unwrap();
        let settings = roots.0.values().next().unwrap().as_ref().unwrap();
        let state = Arc::new(roots.for_document(Some(&path), settings).unwrap());
        let tool = ToolDefinition {
            command: ["cmd", "/d", "/c", "cd"].map(String::from).to_vec(),
            stdin: false,
            ..Default::default()
        };
        let output = ToolExecutor::new(5000)
            .with_run_state(state)
            .lint(&tool, "", None)
            .unwrap();
        let root = dir.path().canonicalize().unwrap();
        let expected = crate::discovery::strip_verbatim_prefix(root.to_str().unwrap());
        assert_eq!(output.stdout.trim(), expected, "stderr: {}", output.stderr);
    }
}
