//! Atomic file writes for the `--fix` / `fmt` path.
//!
//! Overwriting a user's Markdown file in place with `std::fs::write` opens it
//! with `O_TRUNC`: the moment the call starts, the original bytes are gone, and
//! if the process is killed, the disk fills, or the write errors partway
//! through, the file is left truncated with no way to recover the original.
//! For a linter that edits source files this is data loss.
//!
//! `write_atomically` instead writes the new content to a sibling temp file on
//! the same filesystem and renames it over the target. `rename(2)` is atomic, so
//! a concurrent reader (or a crash) sees either the complete old file or the
//! complete new file, never a partial one, and a failed write leaves the
//! original untouched.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// Disambiguates concurrent temp files written to the same directory.
static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Check whether the current user may edit an existing file. A rename can
/// succeed with just directory access, even if opening the file would fail.
pub fn check_writable(path: &Path, metadata: &fs::Metadata) -> io::Result<()> {
    if !metadata.is_file() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "expected a regular file"));
    }
    // WASI cannot read or restore host mode bits. A replacement could
    // make a private document readable by other users.
    if cfg!(target_os = "wasi") {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "WASI cannot preserve file permissions during replacement. Use stdin or --diff.",
        ));
    }
    // Honor an explicit read-only flag even for privileged callers.
    if metadata.permissions().readonly() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "cannot replace a read-only file",
        ));
    }
    fs::OpenOptions::new().write(true).open(path)?;
    Ok(())
}

/// Write `content` to `path` atomically, following existing symlinks.
///
/// Refuse read-only targets and dangling symlinks. On platforms with file
/// modes, preserve the original permissions before publishing the replacement.
pub fn write_atomically(path: &Path, content: &[u8]) -> io::Result<()> {
    // Only an absent directory entry allows creating a new file. A dangling
    // link also fails to canonicalize, but replacing the link would lose it.
    let target = match fs::canonicalize(path) {
        Ok(target) => target,
        Err(err)
            if err.kind() == io::ErrorKind::NotFound
                && fs::symlink_metadata(path).is_err_and(|e| e.kind() == io::ErrorKind::NotFound) =>
        {
            return replace_file(path, content, None);
        }
        Err(err) => return Err(err),
    };
    let metadata = fs::metadata(&target)?;
    check_writable(&target, &metadata)?;
    replace_file(&target, content, Some(metadata.permissions()))
}

fn replace_file(target: &Path, content: &[u8], permissions: Option<fs::Permissions>) -> io::Result<()> {
    let (tmp_path, mut file) = create_temp(target, permissions.as_ref(), &TEMP_COUNTER)?;
    let result = (|| {
        file.write_all(content)?;
        if let Some(permissions) = permissions {
            file.set_permissions(permissions)?;
        }
        drop(file);
        fs::rename(&tmp_path, target)
    })();

    if result.is_err() {
        let _ = fs::remove_file(&tmp_path);
    }
    result
}

/// Keep the name short even for a maximum-length destination. A distinct
/// first character keeps a new destination invisible until the rename.
fn temp_path(target: &Path, counter: u64) -> PathBuf {
    #[cfg(windows)]
    let prefix = b'-';
    #[cfg(not(windows))]
    let prefix = b'.';
    let prefix = if target
        .file_name()
        .is_some_and(|name| name.as_encoded_bytes().starts_with(&[prefix]))
    {
        '_'
    } else {
        char::from(prefix)
    };
    // Fit the Windows 8.3 format so a generated short alias cannot name the target.
    #[cfg(windows)]
    let name = format!(
        "{prefix}{:07x}.tmp",
        (u64::from(std::process::id()) ^ counter) & 0x0fff_ffff
    );
    #[cfg(all(not(windows), not(target_arch = "wasm32")))]
    let name = format!("{prefix}rumdl-tmp.{}.{counter}", std::process::id());
    #[cfg(target_arch = "wasm32")]
    let name = format!("{prefix}rumdl-tmp.{counter}");
    target.with_file_name(name)
}

fn create_temp(
    target: &Path,
    permissions: Option<&fs::Permissions>,
    counter: &AtomicU64,
) -> io::Result<(PathBuf, fs::File)> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    // Keep private content private while writing. Restore the exact mode
    // after the write, since the umask can narrow the creation mode.
    #[cfg(unix)]
    if permissions.is_some() {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    #[cfg(not(unix))]
    let _ = permissions;

    for _ in 0..128 {
        let path = temp_path(target, counter.fetch_add(1, Ordering::Relaxed));
        match options.open(&path) {
            Ok(file) => return Ok((path, file)),
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(err),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "no unused temporary filename",
    ))
}

/// Create the file at `path` for writing, never through a symlink found there.
///
/// Whatever holds the name is removed first (the link itself, not its target)
/// and the file is then created exclusively. For temporary files with
/// predictable names in a directory whose contents may come from someone else.
pub fn create_unlinked(path: &Path) -> io::Result<fs::File> {
    match fs::remove_file(path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    fs::OpenOptions::new().write(true).create_new(true).open(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use tempfile::tempdir;

    #[test]
    fn temp_creation_skips_occupied_names_and_never_opens_the_destination() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("doc.md");
        let occupied = temp_path(&path, 0);
        fs::write(&occupied, "unrelated").unwrap();

        let (temp, file) = create_temp(&path, None, &AtomicU64::new(0)).unwrap();
        assert_ne!(temp, occupied);
        assert_eq!(fs::read(&occupied).unwrap(), b"unrelated");
        drop(file);
        fs::remove_file(&temp).unwrap();

        let (other, _file) = create_temp(&temp, None, &AtomicU64::new(1)).unwrap();
        assert_ne!(other, temp);
        assert!(!temp.exists());
    }

    #[test]
    fn failed_rename_removes_only_the_temporary_file() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("directory");
        fs::create_dir(&path).unwrap();
        assert!(replace_file(&path, b"new", None).is_err());
        assert!(path.is_dir());
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn writes_new_content() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("doc.md");
        fs::write(&path, "old").unwrap();
        write_atomically(&path, b"new content").unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "new content");
    }

    #[test]
    fn creates_a_new_file_when_target_absent() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("fresh.md");
        write_atomically(&path, b"hello").unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "hello");
    }

    #[cfg(unix)]
    #[test]
    fn temporary_content_is_private_before_permissions_are_restored() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempdir().unwrap();
        let path = dir.path().join("doc.md");
        let mode = fs::Permissions::from_mode(0o600);
        let (_, file) = create_temp(&path, Some(&mode), &AtomicU64::new(0)).unwrap();
        assert_eq!(file.metadata().unwrap().permissions().mode() & 0o077, 0);
    }

    #[cfg(unix)]
    #[test]
    fn preserves_unix_permissions() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempdir().unwrap();
        let path = dir.path().join("doc.md");
        fs::write(&path, "old").unwrap();
        for expected in [0o600, 0o750] {
            fs::set_permissions(&path, fs::Permissions::from_mode(expected)).unwrap();
            write_atomically(&path, b"new").unwrap();
            let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, expected, "preserve executable bits and restricted access");
        }
    }

    #[cfg(unix)]
    #[test]
    fn refuses_a_readonly_symlink_target() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let dir = tempdir().unwrap();
        let real = dir.path().join("real.md");
        let link = dir.path().join("link.md");
        fs::write(&real, "old").unwrap();
        fs::set_permissions(&real, fs::Permissions::from_mode(0o444)).unwrap();
        symlink(&real, &link).unwrap();

        let result = write_atomically(&link, b"new");
        assert_eq!(fs::read(&real).unwrap(), b"old");
        assert!(link.is_symlink());
        let error = result.unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(error.to_string(), "cannot replace a read-only file");
    }

    #[cfg(unix)]
    #[test]
    fn leaves_a_dangling_symlink_intact() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("link.md");
        std::os::unix::fs::symlink("missing.md", &path).unwrap();

        assert!(write_atomically(&path, b"new").is_err());
        assert_eq!(fs::read_link(path).unwrap(), Path::new("missing.md"));
    }

    #[cfg(unix)]
    #[test]
    fn temp_name_fits_beside_a_long_filename() {
        let dir = tempdir().unwrap();
        let path = dir.path().join(format!("{}.md", "a".repeat(242)));
        fs::write(&path, "old").unwrap();
        write_atomically(&path, b"new").unwrap();
        assert_eq!(fs::read(path).unwrap(), b"new");
    }

    #[cfg(unix)]
    #[test]
    fn writes_through_a_symlink_and_keeps_the_link() {
        use std::os::unix::fs::symlink;
        let dir = tempdir().unwrap();
        let real = dir.path().join("real.md");
        let link = dir.path().join("link.md");
        fs::write(&real, "old").unwrap();
        symlink(&real, &link).unwrap();

        write_atomically(&link, b"updated").unwrap();

        // The link is still a symlink, and the real file received the content.
        assert!(fs::symlink_metadata(&link).unwrap().file_type().is_symlink());
        assert_eq!(fs::read_to_string(&real).unwrap(), "updated");
    }

    #[test]
    fn failed_write_leaves_original_intact() {
        // Target's parent directory does not exist, so the temp write fails.
        // The original path never existed, and no partial file is created.
        let dir = tempdir().unwrap();
        let path = dir.path().join("missing-subdir").join("doc.md");
        assert!(write_atomically(&path, b"content").is_err());
        assert!(!path.exists(), "no partial file should be left behind");
    }

    #[test]
    fn concurrent_reader_never_sees_a_partial_file() {
        // A plain truncating write can expose an empty/partial file to a
        // concurrent reader. The atomic write must not: every read observes a
        // complete document. Mirrors cache.rs's atomicity test.
        let dir = tempdir().unwrap();
        let path = dir.path().join("doc.md");
        let a = "A".repeat(200_000);
        let b = "B".repeat(200_000);
        fs::write(&path, &a).unwrap();

        let stop = Arc::new(AtomicBool::new(false));
        let reader_path = path.clone();
        let reader_stop = Arc::clone(&stop);
        let reader = std::thread::spawn(move || {
            let mut saw_partial = false;
            while !reader_stop.load(Ordering::Relaxed) {
                let mut buf = String::new();
                if let Ok(mut f) = fs::File::open(&reader_path)
                    && f.read_to_string(&mut buf).is_ok()
                {
                    let len = buf.len();
                    if len != 0 && len != 200_000 {
                        saw_partial = true;
                        break;
                    }
                }
            }
            saw_partial
        });

        for i in 0..200 {
            let content = if i % 2 == 0 { &b } else { &a };
            write_atomically(&path, content.as_bytes()).unwrap();
        }
        stop.store(true, Ordering::Relaxed);
        assert!(!reader.join().unwrap(), "reader observed a partial file");
    }
}
