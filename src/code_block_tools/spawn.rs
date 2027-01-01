//! Starting tool processes whose pipes no other tool inherits.

use super::run_state::ToolPermission;
use crate::discovery::strip_verbatim_prefix;
use std::io;
use std::process::{Child, Command};
use std::sync::{Mutex, PoisonError};

/// Starts `command`, one process at a time on Apple platforms.
///
/// On Apple platforms the standard library creates a pipe and only then marks it
/// close-on-exec, since `pipe2` is missing before macOS 27. A process started between those two steps inherits
/// the pipe. A tool that reads its input to the end then waits for that other
/// process to exit, however long it runs. Linux creates the pipe already marked, and
/// the standard library takes a lock of its own on Windows.
///
/// Only starts that go through this function are kept apart, so everything here that
/// can run at the same time as a tool has to use it.
pub(super) fn spawn(permission: &ToolPermission, command: &mut Command) -> io::Result<Child> {
    static STARTING: Mutex<()> = Mutex::new(());
    let _starting = cfg!(target_vendor = "apple").then(|| STARTING.lock().unwrap_or_else(PoisonError::into_inner));
    permission.check()?;
    if let Some(root) = permission.workspace() {
        // The approved folder is canonical, which on Windows means `\\?\C:\...`. `cmd.exe`
        // cannot start there: it runs the command in the Windows folder instead.
        match root.to_str() {
            Some(path) => command.current_dir(strip_verbatim_prefix(path).as_ref()),
            None => command.current_dir(root),
        };
    }
    command.spawn()
}
