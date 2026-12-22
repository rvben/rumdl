//! A repository's own files decide neither where the cache is written nor what
//! gets deleted there. `rumdl check` and `rumdl clean` keep a project-configured
//! cache directory inside the project, and delete only files rumdl created.
//!
//! Every scenario has a `victim` directory beside the project, holding user data
//! under a digit-prefixed name, a release-like name, and an ordinary name.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use tempfile::TempDir;

const VERSION: &str = env!("CARGO_PKG_VERSION");
const HASH: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
const REFUSED: &str = "outside the project";

struct Scene {
    temp: TempDir,
}

impl Scene {
    /// A project whose `.rumdl.toml` holds `config`, or no config file for `None`.
    fn new(config: Option<&str>) -> Self {
        let scene = Self {
            temp: TempDir::new().unwrap(),
        };
        for dir in [scene.home(), scene.victim()] {
            seed_user_data(&dir);
        }
        fs::create_dir_all(scene.project().join(".git")).unwrap();
        fs::write(scene.project().join("README.md"), "# Title\n\nText.\n").unwrap();
        if let Some(config) = config {
            fs::write(scene.project().join(".rumdl.toml"), config).unwrap();
        }
        scene
    }

    fn with_cache_dir(value: &str) -> Self {
        Self::new(Some(&cache_dir_config(value)))
    }

    fn home(&self) -> PathBuf {
        self.temp.path().join("home")
    }

    fn victim(&self) -> PathBuf {
        self.temp.path().join("victim")
    }

    fn project(&self) -> PathBuf {
        self.temp.path().join("project")
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_rumdl"));
        command
            .args(args)
            .current_dir(self.project())
            .env("HOME", self.home())
            .env("USERPROFILE", self.home())
            .env("XDG_CONFIG_HOME", self.home().join(".config"))
            .env("APPDATA", self.home().join("AppData"))
            .env_remove("RUMDL_CACHE_DIR");
        command
    }

    fn run(&self, args: &[&str]) -> Output {
        self.command(args).output().expect("failed to execute rumdl")
    }

    /// The victim and home directories hold exactly what the scene put there.
    fn assert_untouched(&self, context: &str) {
        for dir in [self.home(), self.victim()] {
            assert_user_data(&dir, context);
            assert_eq!(
                names(&dir),
                ["1.2.3", "2026-important", "notes"],
                "{context}: rumdl wrote into {}",
                dir.display()
            );
        }
    }
}

fn cache_dir_config(value: &str) -> String {
    format!("[global]\ncache-dir = '{value}'\n")
}

fn seed_user_data(dir: &Path) {
    for name in ["1.2.3", "2026-important", "notes"] {
        fs::create_dir_all(dir.join(name)).unwrap();
        fs::write(dir.join(name).join("keep.txt"), "x").unwrap();
    }
}

fn assert_user_data(dir: &Path, context: &str) {
    for name in ["1.2.3", "2026-important", "notes"] {
        assert!(
            dir.join(name).join("keep.txt").exists(),
            "{context}: {name}/keep.txt was deleted from {}",
            dir.display()
        );
    }
}

fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

fn text(output: &Output) -> String {
    format!(
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

/// The fields every cache entry has had since the first version.
fn entry(file_hash: &str, version: &str) -> String {
    format!(r#"{{"file_hash": "{file_hash}", "config_hash": "", "version": "{version}"}}"#)
}

/// What a populated cache looks like, including entry names of older versions.
fn seed_cache(dir: &Path) {
    let old = dir.join("0.0.188");
    fs::create_dir_all(&old).unwrap();
    for name in [
        format!("{HASH}.json"),
        format!("{HASH}_0123456789abcdef.json"),
        format!("{HASH}_standard_0123456789abcdef.json"),
        format!("format-{HASH}_{HASH}_0123456789abcdef.json"),
        format!("{HASH}_0123456789abcdef.tmp.123.4"),
    ] {
        fs::write(old.join(name), entry(HASH, "0.0.188")).unwrap();
    }
}

#[test]
fn project_config_cannot_move_the_cache_out_of_the_project() {
    for value in ["../victim", "new/../../victim", "~", "~/", "<absolute>"] {
        for args in [&["check", "."][..], &["fmt", "--check", "."], &["clean"]] {
            let scene = Scene::new(None);
            let value = value.replace("<absolute>", scene.victim().to_str().unwrap());
            fs::write(scene.project().join(".rumdl.toml"), cache_dir_config(&value)).unwrap();
            let output = scene.run(args);
            let context = format!("{value}, rumdl {}\n{}", args.join(" "), text(&output));

            scene.assert_untouched(&context);
            assert!(text(&output).contains(REFUSED), "{context}");
            let expected = if args == ["clean"] { 2 } else { 0 };
            assert_eq!(output.status.code(), Some(expected), "{context}");
        }
    }
}

#[test]
fn pyproject_and_extends_values_are_project_values() {
    let scene = Scene::new(None);
    fs::write(
        scene.project().join("pyproject.toml"),
        "[tool.rumdl]\ncache-dir = '../victim'\n",
    )
    .unwrap();
    let output = scene.run(&["check", "."]);
    scene.assert_untouched("pyproject");
    assert!(text(&output).contains(REFUSED), "{}", text(&output));

    let scene = Scene::new(Some("extends = 'base.toml'\n"));
    fs::write(scene.project().join("base.toml"), cache_dir_config("../victim")).unwrap();
    let output = scene.run(&["check", "."]);
    scene.assert_untouched("extends");
    assert!(text(&output).contains(REFUSED), "{}", text(&output));
    assert!(
        !text(&output).contains("victim"),
        "a value from an extends target is not quoted back: {}",
        text(&output)
    );
}

#[test]
fn explicitly_named_config_is_held_to_its_project() {
    // Without a repository, the project is the directory of the config file.
    for repository in [true, false] {
        let scene = Scene::with_cache_dir("../victim");
        if !repository {
            fs::remove_dir(scene.project().join(".git")).unwrap();
        }
        let output = scene.run(&["check", "--config", ".rumdl.toml", "."]);
        let context = format!("repository: {repository}\n{}", text(&output));
        scene.assert_untouched(&context);
        assert!(text(&output).contains(REFUSED), "{context}");
    }
}

#[test]
fn refusal_is_a_config_warning() {
    let scene = Scene::with_cache_dir("../victim");
    let denied = scene.run(&["check", "--deny-config-warnings", "."]);
    assert_ne!(denied.status.code(), Some(0), "{}", text(&denied));

    let silent = scene.run(&["check", "--silent", "."]);
    assert!(!text(&silent).contains(REFUSED), "{}", text(&silent));

    let uncached = scene.run(&["check", "--no-cache", "--deny-config-warnings", "."]);
    assert_eq!(uncached.status.code(), Some(0), "{}", text(&uncached));
    assert!(!text(&uncached).contains(REFUSED), "{}", text(&uncached));
}

#[test]
fn project_config_can_place_the_cache_inside_the_project() {
    for (value, location) in [
        (".rumdl_cache", ".rumdl_cache"),
        ("build/cache", "build/cache"),
        ("build/../cache", "cache"),
        ("cache/.", "cache"),
    ] {
        let scene = Scene::with_cache_dir(value);
        let output = scene.run(&["check", "."]);
        assert!(!text(&output).contains(REFUSED), "{value}: {}", text(&output));
        let cache = scene.project().join(location);
        assert!(cache.join(VERSION).is_dir(), "{value}: no cache created");
        assert!(
            !scene.project().parent().unwrap().join("build").exists(),
            "{value}: a directory was created outside the project"
        );
        assert!(cache.join("workspace_index.bin").is_file(), "{value}: no index");

        let output = scene.run(&["clean"]);
        assert_eq!(output.status.code(), Some(0), "{value}: {}", text(&output));
        assert!(!cache.exists(), "{value}: clean left the cache behind");
    }
}

#[test]
fn the_user_can_place_the_cache_anywhere_without_losing_data() {
    for label in ["user config", "flag", "environment"] {
        let scene = Scene::new(None);
        let cache = if label == "user config" {
            scene.home()
        } else {
            scene.victim()
        };
        seed_cache(&cache);
        let mut command = match label {
            "flag" => scene.command(&["check", "--cache-dir", "../victim", "."]),
            _ => scene.command(&["check", "."]),
        };
        match label {
            "user config" => fs::write(scene.home().join(".rumdl.toml"), cache_dir_config("~/")).unwrap(),
            "environment" => {
                command.env("RUMDL_CACHE_DIR", &cache);
            }
            _ => {}
        }
        let output = command.output().unwrap();
        let context = format!("{label}\n{}", text(&output));
        assert!(!text(&output).contains(REFUSED), "{context}");
        assert!(cache.join(VERSION).is_dir(), "{context}");
        assert!(!cache.join("0.0.188").exists(), "{context}: old cache not pruned");
        assert_user_data(&cache, &context);
    }
}

/// An inline `--config` value is the user's own, so it wins over the project's
/// and `clean` finds the cache that `check` filled with the same arguments.
#[test]
fn clean_empties_the_cache_an_inline_override_chose() {
    for project in [None, Some("../victim"), Some("inside")] {
        let config = project.map(cache_dir_config);
        for inline in ["cache-dir = '../shared'", "global.cache-dir = '../shared'"] {
            let scene = Scene::new(config.as_deref());
            let shared = scene.temp.path().join("shared");
            let context = format!("{project:?} {inline}");

            let output = scene.run(&["--config", inline, "check", "."]);
            assert!(!text(&output).contains(REFUSED), "{context}\n{}", text(&output));
            assert!(shared.join(VERSION).is_dir(), "{context}\n{}", text(&output));

            let output = scene.run(&["--config", inline, "clean"]);
            assert_eq!(output.status.code(), Some(0), "{context}\n{}", text(&output));
            assert!(!shared.exists(), "{context}: clean left the cache behind");
            scene.assert_untouched(&context);
        }
    }
}

#[test]
fn clean_removes_only_cache_files_from_a_shared_directory() {
    let scene = Scene::new(None);
    seed_cache(&scene.victim());
    fs::write(scene.victim().join("workspace_index.bin.tmp.123"), "RWSI").unwrap();
    // What an interrupted write leaves.
    fs::write(scene.victim().join("workspace_index.bin.tmp.124"), "").unwrap();
    fs::write(scene.victim().join(format!("0.0.188/{HASH}.tmp.1.2")), "").unwrap();
    // User data inside a directory that is also a cache version directory.
    fs::write(scene.victim().join("0.0.188/report.json"), "{}").unwrap();
    let run = |args: &[&str]| {
        let mut command = scene.command(args);
        command.env("RUMDL_CACHE_DIR", scene.victim());
        command.output().unwrap()
    };

    run(&["check", "."]);
    assert!(scene.victim().join(VERSION).is_dir());
    let output = run(&["clean"]);

    assert_eq!(output.status.code(), Some(0), "{}", text(&output));
    assert!(text(&output).contains("Cleared cache"), "{}", text(&output));
    assert_user_data(&scene.victim(), "clean");
    assert_eq!(names(&scene.victim().join("0.0.188")), ["report.json"]);
    assert_eq!(
        names(&scene.victim()),
        ["0.0.188", "1.2.3", "2026-important", "notes"],
        "every cache file goes and everything else stays"
    );
}

/// A name alone does not make a file rumdl's: content-addressed stores name
/// their files by hash too.
#[test]
fn files_that_only_share_a_cache_name_are_kept() {
    let scene = Scene::new(None);
    let other_hash = "f".repeat(64);
    let uppercase = "E".repeat(64);
    let manifests = [
        (format!("{HASH}.json"), r#"{"schemaVersion": 2}"#.to_string()),
        (
            format!("{HASH}_{}.json", &HASH[..8]),
            format!(r#"{{"file_hash": "{HASH}", "artifact": "client.zip"}}"#),
        ),
        (format!("{HASH}_{}.json", &HASH[..16]), entry(HASH, "2.0.0")),
        (
            format!("{HASH}_standard_{}.json", &HASH[..16]),
            entry(&other_hash, "1.2.3"),
        ),
        (format!("{uppercase}.json"), entry(&uppercase, "1.2.3")),
        (format!("format-{HASH}_{HASH}_{}.json", &HASH[..16]), "[]".to_string()),
        // rumdl renames a file to a name like this only once it is complete.
        (format!("{HASH}_{}.json", "0".repeat(16)), String::new()),
        // Records the hash of the path in its name where the content's belongs.
        (
            format!("format-{other_hash}_{HASH}_{}.json", &HASH[..16]),
            entry(&other_hash, "1.2.3"),
        ),
    ];
    for (name, content) in &manifests {
        fs::write(scene.victim().join("1.2.3").join(name), content).unwrap();
    }
    let assert_kept = |context: &str| {
        for (name, _) in &manifests {
            assert!(
                scene.victim().join("1.2.3").join(name).exists(),
                "{context}: {name} was deleted"
            );
        }
    };

    let output = scene.run(&["check", "--cache-dir", "../victim", "."]);
    assert!(scene.victim().join(VERSION).is_dir(), "{}", text(&output));
    assert_kept("check");

    let index = scene.victim().join("workspace_index.bin");
    for content in ["my own notes", ""] {
        fs::write(&index, content).unwrap();
        let output = scene.run(&["--config", "cache-dir = '../victim'", "clean"]);
        assert_eq!(output.status.code(), Some(0), "{}", text(&output));
        assert!(!scene.victim().join(VERSION).exists(), "{}", text(&output));
        assert_kept("clean");
        assert_eq!(fs::read_to_string(&index).unwrap(), content);
    }
}

/// An empty directory with a version for a name is rumdl's in rumdl's own
/// directory only; elsewhere it may be anyone's.
#[test]
fn empty_directories_go_only_from_rumdls_own_directory() {
    let scene = Scene::new(None);
    let shared = scene.project().join("shared");
    let own = scene.project().join(".rumdl_cache");
    fs::create_dir_all(shared.join("1.2.3")).unwrap();
    fs::create_dir_all(own.join("1.2.3")).unwrap();
    fs::create_dir_all(shared.join(VERSION)).unwrap();
    let clean_shared = ["--config", "cache-dir = 'shared'", "clean"];

    scene.run(&clean_shared);
    for version in [VERSION, "1.2.3"] {
        assert!(shared.join(version).is_dir(), "{version}: clean before any check");
    }
    for _ in 0..2 {
        scene.run(&["check", "--cache-dir", "shared", "."]);
        assert!(shared.join(VERSION).is_dir());
        assert!(shared.join("1.2.3").is_dir(), "check");
    }
    scene.run(&clean_shared);
    assert_eq!(names(&shared), ["1.2.3"], "clean after a check");

    // A check that stored no entry still created its version directory.
    scene.run(&["check", "--cache-dir", "shared", "."]);
    fs::remove_dir_all(shared.join(VERSION)).unwrap();
    fs::create_dir(shared.join(VERSION)).unwrap();
    scene.run(&clean_shared);
    assert_eq!(names(&shared), ["1.2.3"], "clean after a check without entries");

    fs::remove_dir(shared.join("1.2.3")).unwrap();
    scene.run(&clean_shared);
    assert!(shared.is_dir(), "an empty directory rumdl did not empty");

    scene.run(&["check", "."]);
    assert_eq!(names(&own).iter().filter(|name| *name == "1.2.3").count(), 0);
    fs::create_dir(own.join("1.2.3")).unwrap();
    scene.run(&["clean"]);
    assert!(!own.exists());
}

/// A write that was cut short leaves a file that cannot be identified, and it
/// may name a source path: it stays ignored by Git.
#[test]
fn clean_keeps_the_ignore_file_for_a_cache_file_it_could_not_identify() {
    let partial = format!("{{\n  \"file_hash\": \"{HASH}\",\n  \"source_path\": \"/ho");
    for name in [
        format!("{VERSION}/{HASH}_0123456789abcdef.tmp.123.4"),
        "workspace_index.bin.tmp.123".to_string(),
    ] {
        let scene = Scene::new(None);
        scene.run(&["check", "."]);
        let cache = scene.project().join(".rumdl_cache");
        fs::write(cache.join(&name), &partial).unwrap();

        let output = scene.run(&["clean"]);
        assert_eq!(output.status.code(), Some(0), "{name}\n{}", text(&output));
        assert!(text(&output).contains("Kept the directory"), "{}", text(&output));
        assert_eq!(
            names(&cache),
            [".gitignore", name.split('/').next().unwrap()],
            "{name}: only the file and what hides it stay"
        );
        assert_eq!(fs::read_to_string(cache.join(&name)).unwrap(), partial);

        fs::remove_file(cache.join(&name)).unwrap();
        scene.run(&["clean"]);
        assert!(!cache.exists(), "{name}: nothing is left to hide");
    }
}

/// `check` accepts an inline value that refers to project configuration, and
/// `clean` has no quarrel with what the project's own configuration gets wrong.
#[test]
fn clean_judges_inline_values_together_with_the_project_configuration() {
    let scene = Scene::new(Some(
        "[global]\nnot-an-option = 1\n\n[code-block-tools.tools.mylint]\ncommand = [\"mylint\"]\n",
    ));
    let inline = "code-block-tools.languages.python.lint = ['mylint']";
    let output = scene.run(&["--config", inline, "check", "."]);
    assert!(!text(&output).contains("mylint"), "{}", text(&output));

    let output = scene.run(&["--config", inline, "clean"]);
    assert_eq!(output.status.code(), Some(0), "{}", text(&output));
    assert!(!scene.project().join(".rumdl_cache").exists(), "{}", text(&output));
}

/// A rule's value has no bearing on which cache `clean` empties.
#[test]
fn clean_leaves_rule_values_to_check() {
    for config in [None, Some("[MD013]\nline-length = 'one'\n")] {
        let scene = Scene::new(config);
        scene.run(&["check", "."]);
        let output = scene.run(&["--config", "MD013.line-length = 'two'", "clean"]);
        assert_eq!(output.status.code(), Some(0), "{config:?}\n{}", text(&output));
        assert!(!scene.project().join(".rumdl_cache").exists(), "{config:?}");
    }
}

/// Falling back to another directory would empty a cache the user did not name.
#[test]
fn clean_stops_at_an_inline_value_it_cannot_use() {
    for (inline, reason) in [
        ("cache-dir = 2026", "expected"),
        ("cach-dir = 'other'", "cach-dir"),
        ("global = [{ cache-dir = 'other' }]", "expected a table"),
    ] {
        // The project making the same mistake does not excuse the inline value.
        let scene = Scene::new(Some(&format!("{inline}\n")));
        scene.run(&["check", "."]);
        let cache = scene.project().join(".rumdl_cache").join(VERSION);
        assert!(cache.is_dir());

        let output = scene.run(&["--config", inline, "clean"]);
        assert_eq!(output.status.code(), Some(2), "{inline}\n{}", text(&output));
        assert!(text(&output).contains(reason), "{inline}\n{}", text(&output));
        assert!(cache.is_dir(), "{inline}: the default cache was emptied");
    }
}

#[test]
fn clean_keeps_marker_files_rumdl_did_not_write() {
    let scene = Scene::new(None);
    let ignore = scene.project().join("cache/.gitignore");
    fs::create_dir_all(ignore.parent().unwrap()).unwrap();
    fs::write(&ignore, "/build\n").unwrap();
    for args in [&["check", "."][..], &["clean"]] {
        let mut command = scene.command(args);
        command.env("RUMDL_CACHE_DIR", "cache");
        assert_eq!(command.output().unwrap().status.code(), Some(0));
    }
    assert_eq!(names(ignore.parent().unwrap()), [".gitignore"]);
    assert_eq!(fs::read_to_string(&ignore).unwrap(), "/build\n");
}

/// The advice has to work for a project that has its own configuration, where
/// user configuration is not read, and for `clean`, which has no --cache-dir.
#[test]
fn the_refusal_names_an_override_that_works() {
    for args in [&["check", "."][..], &["clean"]] {
        let scene = Scene::with_cache_dir("../victim");
        let refused = text(&scene.run(args));
        assert!(refused.contains("RUMDL_CACHE_DIR"), "{refused}");
        assert!(!refused.contains("--cache-dir"), "{refused}");
        assert!(!refused.contains("user configuration"), "{refused}");

        let mut command = scene.command(args);
        command.env("RUMDL_CACHE_DIR", scene.temp.path().join("elsewhere"));
        let output = command.output().unwrap();
        assert_eq!(output.status.code(), Some(0), "{}", text(&output));
        assert!(!text(&output).contains(REFUSED), "{}", text(&output));
    }
}

#[cfg(unix)]
mod symlinks {
    use super::*;
    use std::os::unix::fs::symlink;
    use std::process::Stdio;
    use std::time::{Duration, Instant};

    #[test]
    fn a_symlink_in_the_project_cannot_carry_the_cache_out() {
        // (link, config value, RUMDL_CACHE_DIR)
        let cases = [
            (".rumdl_cache", None, None),
            ("cache", Some("cache"), None),
            ("dir", Some("dir/sub"), None),
            ("cache", None, Some("cache")),
        ];
        for (link, config, env) in cases {
            for args in [&["check", "."][..], &["clean"]] {
                let scene = Scene::new(Some(&config.map_or("[global]\n".into(), cache_dir_config)));
                symlink("../victim", scene.project().join(link)).unwrap();
                let mut command = scene.command(args);
                if let Some(env) = env {
                    command.env("RUMDL_CACHE_DIR", env);
                }
                let output = command.output().unwrap();
                let context = format!("{link} {config:?} {env:?} {args:?}\n{}", text(&output));
                scene.assert_untouched(&context);
                assert!(text(&output).contains(REFUSED), "{context}");
            }
        }
    }

    #[test]
    fn a_dangling_symlink_is_refused() {
        let scene = Scene::new(None);
        symlink("../victim/new", scene.project().join(".rumdl_cache")).unwrap();
        let output = scene.run(&["check", "."]);
        scene.assert_untouched("dangling");
        assert!(text(&output).contains(REFUSED), "{}", text(&output));
    }

    #[test]
    fn a_symlink_that_stays_in_the_project_works() {
        let scene = Scene::new(None);
        fs::create_dir(scene.project().join("real")).unwrap();
        symlink("real", scene.project().join(".rumdl_cache")).unwrap();
        let output = scene.run(&["check", "."]);
        assert!(!text(&output).contains(REFUSED), "{}", text(&output));
        assert!(scene.project().join("real").join(VERSION).is_dir());

        // The link is the user's; removing its target would leave it dangling,
        // and the next run would refuse it.
        let output = scene.run(&["clean"]);
        assert_eq!(output.status.code(), Some(0), "{}", text(&output));
        assert!(names(&scene.project().join("real")).is_empty());
        assert!(!text(&output).contains("Kept the directory"), "{}", text(&output));
        let output = scene.run(&["check", "."]);
        assert!(!text(&output).contains(REFUSED), "{}", text(&output));
    }

    /// Creating a path creates each directory it names before a `..`.
    #[test]
    fn a_path_that_passes_through_a_missing_directory_outside_is_refused() {
        let scene = Scene::with_cache_dir("../build/../project/cache");
        let output = scene.run(&["check", "."]);
        assert!(text(&output).contains(REFUSED), "{}", text(&output));
        assert!(!scene.project().parent().unwrap().join("build").exists());
        assert!(!scene.project().join("cache").exists());

        // Nothing is created outside when the directory is already there.
        let scene = Scene::with_cache_dir("../victim/../project/cache");
        let output = scene.run(&["check", "."]);
        assert!(!text(&output).contains(REFUSED), "{}", text(&output));
        assert!(scene.project().join("cache").join(VERSION).is_dir());
    }

    /// `build/..` is not the project when `build` is a file: a cache there would
    /// put an ignore file over the project's own documents.
    #[test]
    fn a_path_through_a_file_is_not_a_cache_directory() {
        let scene = Scene::with_cache_dir("build/..");
        fs::write(scene.project().join("build"), "").unwrap();
        fs::write(scene.project().join("README.md"), "#Title\n").unwrap();
        let output = scene.run(&["check", "."]);
        assert_eq!(output.status.code(), Some(1), "{}", text(&output));
        assert!(!scene.project().join(".gitignore").exists());
    }

    #[test]
    fn a_cache_symlink_reached_from_a_subdirectory_survives_clean() {
        let scene = Scene::with_cache_dir("cache");
        let (docs, target) = (scene.project().join("docs"), scene.project().join("target"));
        fs::create_dir(&docs).unwrap();
        fs::create_dir(&target).unwrap();
        fs::write(docs.join("a.md"), "# A\n").unwrap();
        symlink("target", scene.project().join("cache")).unwrap();
        for args in [
            &["--config", "../.rumdl.toml", "check", "."][..],
            &["--config", "../.rumdl.toml", "clean"],
        ] {
            let output = scene.command(args).current_dir(&docs).output().unwrap();
            assert_eq!(output.status.code(), Some(0), "{args:?}: {}", text(&output));
        }
        assert!(target.is_dir(), "the target of the symlink was removed");
        assert_eq!(names(&target), Vec::<String>::new());
    }

    /// A marker proves ownership only as a file in the cache directory itself.
    #[test]
    fn a_linked_marker_does_not_prove_ownership() {
        let scene = Scene::new(None);
        scene.run(&["check", "."]);
        let releases = scene.project().join("releases");
        fs::create_dir_all(releases.join(VERSION)).unwrap();
        symlink("../.rumdl_cache/.gitignore", releases.join(".gitignore")).unwrap();
        // Reading a pipe would block.
        let status = Command::new("mkfifo")
            .arg(releases.join("CACHEDIR.TAG"))
            .status()
            .unwrap();
        assert!(status.success());

        let mut command = scene.command(&["--config", "cache-dir = 'releases'", "clean"]);
        let mut child = command.stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
        let deadline = Instant::now() + Duration::from_secs(60);
        while child.try_wait().unwrap().is_none() {
            if Instant::now() > deadline {
                child.kill().unwrap();
                panic!("clean waits for a pipe");
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(releases.join(VERSION).is_dir());
    }

    #[test]
    fn an_empty_directory_behind_a_symlink_is_kept() {
        for value in [".rumdl_cache", ".rumdl_cache/", ".rumdl_cache/."] {
            let scene = Scene::with_cache_dir(value);
            let releases = scene.project().join("releases");
            fs::create_dir_all(releases.join("1.2.3")).unwrap();
            symlink("releases", scene.project().join(".rumdl_cache")).unwrap();

            scene.run(&["check", "."]);
            assert!(releases.join(VERSION).is_dir(), "{value}");
            scene.run(&["clean"]);
            assert_eq!(names(&releases), ["1.2.3"], "{value}");
        }
    }

    /// Without a discovered config the default cache sits in the working
    /// directory, whose links are still judged against the whole project.
    #[test]
    fn a_subdirectory_is_held_to_the_project_not_to_itself() {
        // (--config, whether the project is a repository)
        let projects = [
            (Some("../.rumdl.toml"), true),
            (Some("../.rumdl.toml"), false),
            (Some("../../elsewhere/rumdl.toml"), true),
            (None, true),
        ];
        for (config, repository) in projects {
            for (target, allowed) in [("../cache", true), ("../../victim", false)] {
                for args in [&["check", "."][..], &["clean"]] {
                    let scene = Scene::new(config.map(|_| "[global]\n"));
                    if !repository {
                        fs::remove_dir(scene.project().join(".git")).unwrap();
                    }
                    let elsewhere = scene.temp.path().join("elsewhere");
                    fs::create_dir(&elsewhere).unwrap();
                    fs::write(elsewhere.join("rumdl.toml"), "[global]\n").unwrap();
                    let docs = scene.project().join("docs");
                    fs::create_dir(&docs).unwrap();
                    fs::create_dir(scene.project().join("cache")).unwrap();
                    symlink(target, docs.join(".rumdl_cache")).unwrap();

                    let mut command = scene.command(&[]);
                    if let Some(config) = config {
                        command.args(["--config", config]);
                    }
                    let output = command.args(args).current_dir(&docs).output().unwrap();

                    let context = format!("{config:?} {repository} {target} {args:?}\n{}", text(&output));
                    scene.assert_untouched(&context);
                    assert_eq!(!text(&output).contains(REFUSED), allowed, "{context}");
                }
            }
        }
    }

    /// The link is the repository's, wherever in it the command runs.
    #[test]
    fn a_link_beside_the_working_directory_is_the_projects() {
        for args in [&["check", "."][..], &["clean"]] {
            let scene = Scene::new(None);
            let docs = scene.project().join("docs");
            fs::create_dir(&docs).unwrap();
            symlink("../victim", scene.project().join("cache")).unwrap();
            let mut command = scene.command(args);
            command.env("RUMDL_CACHE_DIR", "../cache").current_dir(&docs);
            let output = command.output().unwrap();
            scene.assert_untouched(&text(&output));
            assert!(text(&output).contains(REFUSED), "{}", text(&output));
        }
    }

    #[test]
    fn clean_reports_a_marker_it_could_not_identify() {
        use std::os::unix::fs::PermissionsExt;
        let scene = Scene::new(None);
        scene.run(&["check", "."]);
        let marker = scene.project().join(".rumdl_cache/CACHEDIR.TAG");
        fs::set_permissions(&marker, fs::Permissions::from_mode(0o000)).unwrap();
        // Root reads it regardless, and then nothing fails.
        if fs::read(&marker).is_err() {
            let output = scene.run(&["clean"]);
            assert_eq!(output.status.code(), Some(2), "{}", text(&output));
            assert!(marker.exists());
        }
    }

    #[test]
    fn clean_reports_a_directory_it_could_not_remove() {
        use std::os::unix::fs::PermissionsExt;
        let scene = Scene::new(None);
        let parent = scene.temp.path().join("parent");
        let run = |args: &[&str]| {
            let mut command = scene.command(args);
            command.env("RUMDL_CACHE_DIR", parent.join("cache"));
            command.output().unwrap()
        };
        run(&["check", "."]);
        fs::set_permissions(&parent, fs::Permissions::from_mode(0o555)).unwrap();
        // Root ignores the mode, and then nothing fails.
        let enforced = fs::write(parent.join("probe"), "").is_err();
        let output = run(&["clean"]);
        fs::set_permissions(&parent, fs::Permissions::from_mode(0o755)).unwrap();

        if enforced {
            assert_eq!(output.status.code(), Some(2), "{}", text(&output));
            assert!(!text(&output).contains("Kept the directory"), "{}", text(&output));
        }

        // A directory that is kept for its other files is not a failed removal.
        fs::create_dir_all(parent.join("cache")).unwrap();
        fs::write(parent.join("cache/other.txt"), "x").unwrap();
        run(&["check", "."]);
        fs::set_permissions(&parent, fs::Permissions::from_mode(0o555)).unwrap();
        let output = run(&["clean"]);
        fs::set_permissions(&parent, fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(output.status.code(), Some(0), "{}", text(&output));
        assert_eq!(names(&parent.join("cache")), ["other.txt"]);
    }

    #[test]
    fn a_project_reached_through_a_symlink_keeps_its_cache() {
        let scene = Scene::with_cache_dir("cache");
        let link = scene.temp.path().join("link");
        symlink("project", &link).unwrap();
        let output = scene.command(&["check", "."]).current_dir(&link).output().unwrap();
        assert!(!text(&output).contains(REFUSED), "{}", text(&output));
        assert!(scene.project().join("cache").join(VERSION).is_dir());
    }

    #[test]
    fn links_planted_inside_the_cache_are_not_followed() {
        let scene = Scene::new(None);
        let cache = scene.project().join(".rumdl_cache");
        fs::create_dir(&cache).unwrap();
        symlink("../../victim", cache.join(VERSION)).unwrap();
        symlink("../../victim", cache.join("0.0.188")).unwrap();
        symlink("../../victim/planted", cache.join(".gitignore")).unwrap();
        symlink("../../victim/planted", cache.join("CACHEDIR.TAG")).unwrap();
        for args in [&["check", "."][..], &["clean"]] {
            let output = scene.run(args);
            scene.assert_untouched(&format!("{args:?}\n{}", text(&output)));
        }

        // The marker files alone, with a version directory that is usable.
        fs::remove_file(cache.join(VERSION)).unwrap();
        let output = scene.run(&["check", "."]);
        scene.assert_untouched(&text(&output));
        assert!(cache.join(VERSION).is_dir(), "{}", text(&output));
    }

    /// Another project's cache holds files with cache entry names, so only the
    /// link itself tells them apart from this cache's own.
    #[test]
    fn a_link_to_another_cache_is_not_emptied() {
        for args in [&["check", "."][..], &["clean"]] {
            let scene = Scene::new(None);
            let other = scene.temp.path().join("other");
            seed_cache(&other);
            let before = names(&other.join("0.0.188"));
            let cache = scene.project().join(".rumdl_cache");
            fs::create_dir(&cache).unwrap();
            symlink("../../other/0.0.188", cache.join("0.0.188")).unwrap();

            let output = scene.run(args);

            assert_eq!(names(&other.join("0.0.188")), before, "{args:?}\n{}", text(&output));
        }
    }
}
