use std::{
    fs,
    hash::{DefaultHasher, Hash, Hasher},
    path::{Path, PathBuf},
    process::Command,
};

/// The compiled fixture, shared by every process of this test executable.
///
/// It lives beside that executable in Cargo's target directory, so nothing
/// outlives `cargo clean`. The name carries a hash of the source: an edited
/// fixture is compiled again.
fn compiled_tool() -> PathBuf {
    const SOURCE: &str = include_str!("../fixtures/code_block_tool.rs");
    let mut hasher = DefaultHasher::new();
    SOURCE.hash(&mut hasher);
    let cache = std::env::current_exe().unwrap().parent().unwrap().join("native-tool");
    let name = format!("tool-{:016x}", hasher.finish());
    let binary = cache.join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
    if binary.exists() {
        return binary;
    }

    fs::create_dir_all(&cache).unwrap();
    let lock = fs::File::create(cache.join(format!("{name}.lock"))).unwrap();
    lock.lock().unwrap();
    // Another process may have finished it while this one waited.
    if binary.exists() {
        return binary;
    }
    // Compile aside and rename, so the final name never holds a partial binary.
    let build = tempfile::tempdir_in(&cache).unwrap();
    let source = build.path().join("tool.rs");
    fs::write(&source, SOURCE).unwrap();
    let staged = build.path().join(format!("tool{}", std::env::consts::EXE_SUFFIX));
    let output = Command::new("rustc")
        .args(["--edition=2024", "--crate-name=rumdl_test_tool"])
        .arg(&source)
        .arg("-o")
        .arg(&staged)
        .output()
        .unwrap();
    assert!(output.status.success(), "native fixture compilation failed: {output:?}");
    fs::rename(&staged, &binary).unwrap();
    binary
}

pub(super) fn install(root: &Path, mode: &str) -> PathBuf {
    let tool = root
        .join(if cfg!(windows) { ".venv/Scripts" } else { ".venv/bin" })
        .join(format!("rumdl-policy-test{}", std::env::consts::EXE_SUFFIX));
    fs::create_dir_all(tool.parent().unwrap()).unwrap();
    copy_executable(&compiled_tool(), &tool);
    fs::write(tool.with_extension("mode"), mode).unwrap();
    tool
}

/// Replace the directory entry instead of overwriting an executable that the
/// OS may still have mapped or cached from an earlier fixture invocation.
pub(super) fn copy_executable(source: &Path, destination: &Path) {
    let staged = tempfile::NamedTempFile::new_in(destination.parent().unwrap()).unwrap();
    fs::copy(source, staged.path()).unwrap();
    staged.persist(destination).unwrap();
}
