//! A page of an MkDocs or Zensical site is linted with the mkdocs flavor.
//!
//! When no rumdl config chooses a flavor, the site config decides: the
//! Markdown files under the `docs_dir` of a `mkdocs.yml` or `zensical.toml`
//! are built with Python-Markdown, and rumdl lints them the way it is built.
//! Anything that chooses a flavor explicitly turns detection off.

use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};

/// A nested list indented four spaces and a list continuation indented four
/// spaces: what Python-Markdown requires, and MD007 and MD077 warnings in
/// standard Markdown.
const PAGE: &str = "# Title\n\n- item\n    - nested\n\n- other\n\n    continuation\n";

/// Run rumdl in `dir` with its cache and the user config pinned inside `dir`.
fn rumdl(dir: &Path, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_rumdl"));
    command
        .current_dir(dir)
        .env("RUMDL_CACHE_DIR", dir.join(".rumdl_cache"))
        .env("HOME", dir.join(".home"))
        .env("XDG_CONFIG_HOME", dir.join(".home/.config"))
        .env("NO_COLOR", "1")
        .args(args);
    command
}

fn run(dir: &Path, args: &[&str]) -> Output {
    rumdl(dir, args).output().expect("failed to execute rumdl")
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// The warnings `file` gets, by rule name. The run must have completed its
/// lint: one that failed before linting would pass for "no warnings".
fn warnings_for(output: &Output, file: &str) -> Vec<String> {
    assert!(
        matches!(output.status.code(), Some(0 | 1)),
        "rumdl did not complete its lint: {output:?}"
    );
    stdout(output)
        .lines()
        .filter(|line| line.starts_with(&format!("{file}:")))
        .filter_map(|line| line.split('[').nth(1)?.split(']').next().map(str::to_string))
        .collect()
}

/// A site with `docs/index.md` and, outside the docs directory, `README.md`,
/// both holding [`PAGE`]. `site_config` is written as `mkdocs.yml` when given.
fn site(site_config: Option<&str>) -> tempfile::TempDir {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::create_dir_all(dir.join(".home/.config")).unwrap();
    fs::create_dir(dir.join("docs")).unwrap();
    fs::write(dir.join("docs/index.md"), PAGE).unwrap();
    fs::write(dir.join("README.md"), PAGE).unwrap();
    if let Some(content) = site_config {
        fs::write(dir.join("mkdocs.yml"), content).unwrap();
    }
    temp
}

#[test]
fn a_page_of_an_mkdocs_site_is_linted_as_mkdocs_and_the_rest_as_standard() {
    let temp = site(Some("site_name: x\n"));
    let output = run(temp.path(), &["check", "--no-cache", "."]);

    assert_eq!(
        warnings_for(&output, "docs/index.md"),
        Vec::<String>::new(),
        "{output:?}"
    );
    let readme = warnings_for(&output, "README.md");
    assert!(readme.contains(&"MD007".to_string()), "{readme:?}");
    assert!(readme.contains(&"MD077".to_string()), "{readme:?}");
}

/// A `docs/index.md` that links to the `README.md` beside the site config
/// makes the README a page: rumdl lints it under its own name, and MkDocs
/// builds it.
#[cfg(unix)]
#[test]
fn a_readme_the_docs_directory_links_to_is_a_page() {
    let temp = site(Some("site_name: x\n"));
    let dir = temp.path();
    fs::remove_file(dir.join("docs/index.md")).unwrap();
    std::os::unix::fs::symlink("../README.md", dir.join("docs/index.md")).unwrap();
    fs::write(dir.join("CONTRIBUTING.md"), PAGE).unwrap();

    for args in [
        &["check", "--no-cache", "."][..],
        &["check", "--no-cache", "docs/index.md"],
    ] {
        let output = run(dir, args);
        assert_eq!(
            warnings_for(&output, "README.md"),
            Vec::<String>::new(),
            "{args:?} {output:?}"
        );
    }
    let output = run(dir, &["check", "--no-cache", "CONTRIBUTING.md"]);
    assert!(
        warnings_for(&output, "CONTRIBUTING.md").contains(&"MD007".to_string()),
        "the control: a file no symlink leads to stays standard {output:?}"
    );
}

/// A page named through a symlink in the docs directory is a page also when
/// the symlink leads outside the site tree: MkDocs builds it under that name,
/// though rumdl reads the file by its resolved path. Named by both paths, it
/// is a page also when a rumdl config in the site puts the two names in
/// different config groups.
#[cfg(unix)]
#[test]
fn a_page_named_through_a_symlink_out_of_the_site_tree_is_a_page() {
    for split_groups in [false, true] {
        let temp = site(None);
        let root = temp.path();
        let dir = root.join("site");
        fs::create_dir_all(dir.join("docs")).unwrap();
        fs::write(dir.join("mkdocs.yml"), "site_name: x\n").unwrap();
        if split_groups {
            fs::write(dir.join(".rumdl.toml"), "[global]\nline-length = 200\n").unwrap();
        }
        fs::create_dir(root.join("shared")).unwrap();
        let shared = root.join("shared/external.md");
        fs::write(&shared, PAGE).unwrap();
        std::os::unix::fs::symlink("../../shared/external.md", dir.join("docs/external.md")).unwrap();

        for args in [
            &["fmt", "--no-cache", "docs/external.md"][..],
            &["fmt", "--no-cache", "docs/external.md", "../shared/external.md"],
            &["fmt", "--no-cache", "../shared/external.md", "docs/external.md"],
        ] {
            let output = run(&dir, args);
            assert!(output.status.success(), "{split_groups} {args:?} {output:?}");
            assert_eq!(
                fs::read_to_string(&shared).unwrap(),
                PAGE,
                "{split_groups} {args:?} {output:?}"
            );
        }
        let output = run(&dir, &["fmt", "--no-cache", "../shared/external.md"]);
        assert!(output.status.success(), "{output:?}");
        assert_ne!(
            fs::read_to_string(&shared).unwrap(),
            PAGE,
            "the control: named by its own path, the file is no page"
        );
    }
}

/// A page name in the docs directory makes a page of a symlink target with
/// any name: MkDocs builds `docs/index.md` though it leads to `source.txt`.
#[cfg(unix)]
#[test]
fn a_page_name_leading_to_a_file_of_another_name_is_a_page() {
    let temp = site(Some("site_name: x\n"));
    let dir = temp.path();
    let source = dir.join("source.txt");
    fs::write(&source, PAGE).unwrap();
    fs::remove_file(dir.join("docs/index.md")).unwrap();
    std::os::unix::fs::symlink("../source.txt", dir.join("docs/index.md")).unwrap();

    let output = run(dir, &["fmt", "--no-cache", "docs/index.md"]);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(fs::read_to_string(&source).unwrap(), PAGE, "{output:?}");
}

/// A site config that cannot be read is reported for a page named through a
/// symlink out of the site tree, as it is for any other page of the site.
#[cfg(unix)]
#[test]
fn an_unreadable_site_config_is_reported_for_a_page_named_through_a_symlink() {
    let temp = site(None);
    let root = temp.path();
    let dir = root.join("site");
    fs::create_dir_all(dir.join("docs")).unwrap();
    fs::write(dir.join("mkdocs.yml"), "site_name: [x\n").unwrap();
    fs::write(dir.join("docs/index.md"), PAGE).unwrap();
    fs::create_dir(root.join("shared")).unwrap();
    fs::write(root.join("shared/external.md"), PAGE).unwrap();
    std::os::unix::fs::symlink("../../shared/external.md", dir.join("docs/external.md")).unwrap();

    for page in ["docs/index.md", "docs/external.md"] {
        let output = run(&dir, &["check", "--no-cache", "--deny-config-warnings", page]);
        assert_eq!(output.status.code(), Some(2), "{page}: {output:?}");
        assert!(
            stderr(&output).contains("mkdocs.yml cannot be parsed"),
            "{page}: {output:?}"
        );
    }
}

/// The search for a site that reaches a file through a symlink stops at the
/// root of the outermost repository, as the search for the nearest site does:
/// a site above a repository does not decide the flavor of its file, whether
/// or not the repository has a site config of its own. A repository nested
/// in the site's repository is part of the site.
#[cfg(unix)]
#[test]
fn a_site_outside_the_repository_does_not_make_its_file_a_page() {
    for (site_in_repository, nested_site) in [(false, false), (false, true), (true, false), (true, true)] {
        let temp = site(Some("site_name: outer\n"));
        let dir = temp.path();
        if site_in_repository {
            fs::create_dir(dir.join(".git")).unwrap();
        }
        let inner = dir.join("inner");
        fs::create_dir_all(inner.join(".git")).unwrap();
        fs::write(inner.join("README.md"), PAGE).unwrap();
        if nested_site {
            fs::write(inner.join("mkdocs.yml"), "site_name: inner\n").unwrap();
            fs::create_dir(inner.join("docs")).unwrap();
        }
        std::os::unix::fs::symlink("../inner/README.md", dir.join("docs/inner.md")).unwrap();

        let output = run(&inner, &["check", "--no-cache", "README.md"]);
        assert_eq!(
            warnings_for(&output, "README.md").contains(&"MD007".to_string()),
            !site_in_repository,
            "site in repository {site_in_repository}, nested site {nested_site}: {output:?}"
        );
    }
}

/// MkDocs builds a submodule (a `.git` file) or a nested checkout (a `.git`
/// directory) inside the docs directory as part of the site.
#[test]
fn a_repository_nested_in_the_docs_directory_holds_pages() {
    for nested_as_file in [false, true] {
        let temp = site(Some("site_name: x\n"));
        let dir = temp.path();
        fs::create_dir(dir.join(".git")).unwrap();
        let sub = dir.join("docs/sub");
        fs::create_dir(&sub).unwrap();
        fs::write(sub.join("page.md"), PAGE).unwrap();
        if nested_as_file {
            fs::write(sub.join(".git"), "gitdir: ../../.git/modules/sub\n").unwrap();
        } else {
            fs::create_dir(sub.join(".git")).unwrap();
        }

        fs::write(sub.join("second.md"), PAGE).unwrap();
        let output = run(dir, &["check", "--no-cache", "docs/sub", "README.md"]);
        assert!(
            warnings_for(&output, "README.md").contains(&"MD007".to_string()),
            "{output:?}"
        );
        assert!(warnings_for(&output, "docs/sub/second.md").is_empty(), "{output:?}");
        assert_eq!(
            warnings_for(&output, "docs/sub/page.md"),
            Vec::<String>::new(),
            "nested as file {nested_as_file}: {output:?}"
        );
        let output = run(&sub, &["check", "--no-cache", "page.md"]);
        assert_eq!(
            warnings_for(&output, "page.md"),
            Vec::<String>::new(),
            "from inside, nested as file {nested_as_file}: {output:?}"
        );
    }
}

#[test]
fn without_a_site_config_the_page_is_standard() {
    let temp = site(None);
    let output = run(temp.path(), &["check", "--no-cache", "docs/index.md"]);

    assert!(
        warnings_for(&output, "docs/index.md").contains(&"MD007".to_string()),
        "{output:?}"
    );
}

#[test]
fn fmt_leaves_a_page_of_the_site_as_mkdocs_needs_it() {
    let temp = site(Some("site_name: x\n"));
    let dir = temp.path();
    let output = run(dir, &["fmt", "--no-cache", "."]);
    assert!(output.status.success(), "{output:?}");

    assert_eq!(fs::read_to_string(dir.join("docs/index.md")).unwrap(), PAGE);
    assert_ne!(
        fs::read_to_string(dir.join("README.md")).unwrap(),
        PAGE,
        "the control: standard Markdown reindents the same lists"
    );
}

#[test]
fn a_zensical_site_follows_its_docs_dir() {
    let temp = site(None);
    let dir = temp.path();
    fs::create_dir(dir.join("content")).unwrap();
    fs::write(dir.join("content/index.md"), PAGE).unwrap();
    fs::write(
        dir.join("zensical.toml"),
        "[project]\nsite_name = \"x\"\ndocs_dir = \"content\"\n",
    )
    .unwrap();

    let output = run(dir, &["check", "--no-cache", "."]);

    assert_eq!(
        warnings_for(&output, "content/index.md"),
        Vec::<String>::new(),
        "{output:?}"
    );
    assert!(
        warnings_for(&output, "docs/index.md").contains(&"MD007".to_string()),
        "docs/ is not the docs directory of this site: {output:?}"
    );
}

#[test]
fn a_flavor_chosen_explicitly_turns_detection_off() {
    let flagged = |dir: &Path, args: &[&str]| {
        let mut full = vec!["check", "--no-cache"];
        full.extend_from_slice(args);
        full.push("docs/index.md");
        warnings_for(&run(dir, &full), "docs/index.md").contains(&"MD007".to_string())
    };

    let temp = site(Some("site_name: x\n"));
    let dir = temp.path();
    assert!(!flagged(dir, &[]), "the control: detection makes the page mkdocs");
    assert!(flagged(dir, &["--flavor", "standard"]), "--flavor standard");
    assert!(flagged(dir, &["--no-config"]), "--no-config");
    assert!(flagged(dir, &["--isolated"]), "--isolated");

    fs::write(dir.join(".rumdl.toml"), "[global]\nflavor = \"standard\"\n").unwrap();
    assert!(flagged(dir, &[]), "flavor = \"standard\" in the rumdl config");
}

/// The cache keys a report by the flavor it was linted with, so adding or
/// removing the site config re-lints instead of replaying the other flavor.
#[test]
fn the_cache_follows_the_site_config_appearing_and_disappearing() {
    let temp = site(None);
    let dir = temp.path();
    let md007 = |dir: &Path| {
        warnings_for(&run(dir, &["check", "docs/index.md"]), "docs/index.md")
            .iter()
            .filter(|rule| *rule == "MD007")
            .count()
    };

    assert_eq!(md007(dir), 1, "cold, standard");
    fs::write(dir.join("mkdocs.yml"), "site_name: x\n").unwrap();
    assert_eq!(md007(dir), 0, "warm cache, now a page of the site");
    fs::remove_file(dir.join("mkdocs.yml")).unwrap();
    assert_eq!(md007(dir), 1, "warm cache, the site config is gone");
}

#[test]
fn an_unreadable_site_config_is_a_config_warning() {
    let temp = site(Some("site_name: [unclosed\n"));
    let dir = temp.path();

    let output = run(dir, &["check", "--no-cache", "docs/index.md"]);
    let err = stderr(&output);
    assert!(err.contains("config warning"), "{err}");
    assert!(err.contains("mkdocs.yml"), "{err}");
    assert!(err.contains("standard Markdown"), "{err}");
    assert_eq!(err.matches("config warning").count(), 1, "reported once: {err}");
    assert!(
        warnings_for(&output, "docs/index.md").contains(&"MD007".to_string()),
        "an unreadable site config leaves the page standard: {output:?}"
    );

    let denied = run(dir, &["check", "--no-cache", "--deny-config-warnings", "docs/index.md"]);
    assert_eq!(denied.status.code(), Some(2), "{denied:?}");

    let silent = run(
        dir,
        &[
            "check",
            "--no-cache",
            "--silent",
            "--deny-config-warnings",
            "docs/index.md",
        ],
    );
    assert!(!stderr(&silent).contains("config warning"), "{silent:?}");
    assert_eq!(
        silent.status.code(),
        Some(2),
        "--silent hides the warning, not the failure"
    );
}

/// A file the site never builds, such as a Quarto document under `docs/`,
/// does not depend on the site config, so a broken one is not its problem.
#[test]
fn an_unreadable_site_config_is_no_warning_for_a_file_no_site_builds() {
    let temp = site(Some("site_name: [unclosed\n"));
    let dir = temp.path();
    fs::write(dir.join("docs/tutorial.qmd"), "# Tutorial\n").unwrap();

    let output = run(
        dir,
        &["check", "--no-cache", "--deny-config-warnings", "docs/tutorial.qmd"],
    );
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(!stderr(&output).contains("config warning"), "{output:?}");

    let page = run(dir, &["check", "--no-cache", "--deny-config-warnings", "docs/index.md"]);
    assert_eq!(page.status.code(), Some(2), "the control: {page:?}");
}

#[test]
fn a_readable_site_config_is_no_config_warning() {
    let temp = site(Some("site_name: x\n"));
    let output = run(
        temp.path(),
        &["check", "--no-cache", "--deny-config-warnings", "docs/index.md"],
    );

    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(!stderr(&output).contains("config warning"), "{output:?}");
}

fn pipe(dir: &Path, args: &[&str], input: &str) -> Output {
    let mut child = rumdl(dir, args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("failed to execute rumdl");
    child.stdin.take().unwrap().write_all(input.as_bytes()).unwrap();
    child.wait_with_output().unwrap()
}

fn check_stdin(dir: &Path, args: &[&str]) -> Output {
    pipe(dir, args, PAGE)
}

/// Piped text named as a page through a symlink out of the site tree is a
/// page, as the file is when named by that path on the command line: by
/// `--stdin-filename` and by a `--stdin-batch` document path.
#[cfg(unix)]
#[test]
fn stdin_named_through_a_symlink_out_of_the_site_tree_is_a_page() {
    let temp = site(None);
    let root = temp.path();
    let dir = root.join("site");
    fs::create_dir_all(dir.join("docs")).unwrap();
    fs::write(dir.join("mkdocs.yml"), "site_name: x\n").unwrap();
    fs::create_dir(root.join("shared")).unwrap();
    fs::write(root.join("shared/external.md"), PAGE).unwrap();
    std::os::unix::fs::symlink("../../shared/external.md", dir.join("docs/external.md")).unwrap();

    for (name, page) in [("docs/external.md", true), ("../shared/external.md", false)] {
        let formatted = pipe(&dir, &["fmt", "--no-cache", "--stdin-filename", name, "-"], PAGE);
        assert!(formatted.status.success(), "{name}: {formatted:?}");
        assert_eq!(stdout(&formatted) == PAGE, page, "{name}: {formatted:?}");

        let batch = pipe(
            &dir,
            &["check", "--no-cache", "--stdin-batch"],
            &format!("{name}\0{PAGE}\0"),
        );
        assert_eq!(batch.status.code(), Some(if page { 0 } else { 1 }), "{name}: {batch:?}");
    }
}

/// A site config that cannot be read is reported for piped text only when it
/// would decide the flavor the text is linted with, as for the file on disk:
/// not when a `per-file-flavor` pattern matches the file a symlink in the
/// docs directory leads to.
#[cfg(unix)]
#[test]
fn stdin_reports_a_site_config_only_where_it_decides_the_flavor() {
    let temp = site(None);
    let root = temp.path();
    fs::create_dir(root.join(".git")).unwrap();
    fs::write(
        root.join(".rumdl.toml"),
        "[per-file-flavor]\n\"shared/**\" = \"mkdocs\"\n",
    )
    .unwrap();
    let dir = root.join("site");
    fs::create_dir_all(dir.join("docs")).unwrap();
    fs::write(dir.join("mkdocs.yml"), "site_name: [x\n").unwrap();
    fs::create_dir(root.join("shared")).unwrap();
    fs::write(root.join("shared/external.md"), PAGE).unwrap();
    std::os::unix::fs::symlink("../../shared/external.md", dir.join("docs/external.md")).unwrap();
    let name = "site/docs/external.md";
    let deny = "--deny-config-warnings";

    let disk = run(root, &["check", "--no-cache", deny, name]);
    let stdin = pipe(
        root,
        &["check", "--no-cache", deny, "--stdin", "--stdin-filename", name],
        PAGE,
    );
    let batch = pipe(
        root,
        &["check", "--no-cache", deny, "--stdin-batch"],
        &format!("{name}\0{PAGE}\0"),
    );
    for (mode, output) in [("disk", disk), ("stdin", stdin), ("batch", batch)] {
        assert_eq!(output.status.code(), Some(0), "{mode}: {output:?}");
        assert!(!stderr(&output).contains("config warning"), "{mode}: {output:?}");
    }

    fs::write(dir.join("docs/index.md"), PAGE).unwrap();
    let control = run(root, &["check", "--no-cache", deny, "site/docs/index.md"]);
    assert_eq!(
        control.status.code(),
        Some(2),
        "the control: the site config decides a page of its own {control:?}"
    );
}

#[test]
fn stdin_named_as_a_page_of_the_site_is_linted_as_mkdocs() {
    let args = ["check", "--stdin", "--stdin-filename", "docs/index.md"];

    let temp = site(Some("site_name: x\n"));
    let page = check_stdin(temp.path(), &args);
    assert_eq!(page.status.code(), Some(0), "{page:?}");

    let outside = check_stdin(temp.path(), &["check", "--stdin", "--stdin-filename", "README.md"]);
    assert_eq!(outside.status.code(), Some(1), "the control: {outside:?}");

    let broken = site(Some("site_name: [unclosed\n"));
    let mut denied = args.to_vec();
    denied.push("--deny-config-warnings");
    let output = check_stdin(broken.path(), &denied);
    assert!(stderr(&output).contains("config warning"), "{output:?}");
    assert_eq!(output.status.code(), Some(2), "{output:?}");
}

#[test]
fn verbose_names_the_site_config_that_chose_the_flavor() {
    let temp = site(Some("site_name: x\n"));
    let output = run(temp.path(), &["check", "--no-cache", "--verbose", "docs/index.md"]);

    assert!(
        stdout(&output).contains("Flavor: mkdocs (page of the site configured by mkdocs.yml)"),
        "{output:?}"
    );

    let readme = run(temp.path(), &["check", "--no-cache", "--verbose", "README.md"]);
    assert!(
        !stdout(&readme).contains("Flavor:"),
        "a default flavor is not announced: {readme:?}"
    );
}

/// A `docs_dir` from the environment stays out of the debug log too, as it
/// stays out of config warnings.
#[test]
fn the_debug_log_withholds_a_docs_dir_from_the_environment() {
    let temp = site(Some("site_name: x\ndocs_dir: !ENV RUMDL_TEST_PRIVATE_DOCS_DIR\n"));
    let output = rumdl(temp.path(), &["check", "--no-cache", "docs/index.md"])
        .env("RUMDL_TEST_PRIVATE_DOCS_DIR", "private-docs-value")
        .env("RUST_LOG", "rumdl=debug")
        .output()
        .expect("failed to execute rumdl");
    let all = format!("{}{}", stdout(&output), stderr(&output));
    assert!(
        all.contains("[docs-project]") && all.contains("does not exist"),
        "the control: the missing directory is logged: {all}"
    );
    assert!(!all.contains("private-docs-value"), "{all}");
}

/// Files are processed in parallel, so the flavor line has to arrive with the
/// header of its own file rather than under whichever file printed last.
#[test]
fn verbose_prints_the_flavor_under_its_own_file() {
    let temp = site(Some("site_name: x\n"));
    let dir = temp.path();
    fs::create_dir(dir.join("notes")).unwrap();
    for i in 0..200 {
        fs::write(dir.join(format!("docs/page{i}.md")), PAGE).unwrap();
        fs::write(dir.join(format!("notes/note{i}.md")), PAGE).unwrap();
    }
    let output = run(dir, &["check", "--no-cache", "--verbose", "docs", "notes"]);
    let stdout = stdout(&output);

    let lines: Vec<&str> = stdout.lines().collect();
    let headers = lines
        .iter()
        .filter(|line| line.starts_with("Processing file: "))
        .count();
    assert_eq!(headers, 401, "{stdout}");
    let mut flavors = 0;
    for (i, line) in lines.iter().enumerate() {
        if line.starts_with("  Flavor: ") {
            flavors += 1;
            let header = i.checked_sub(1).map(|previous| lines[previous]).unwrap_or_default();
            assert!(
                header.starts_with("Processing file: docs/"),
                "{line:?} follows {header:?}"
            );
        }
    }
    assert_eq!(flavors, 201, "{stdout}");
}

/// The cross-file index is flavor dependent: a heading inside an admonition
/// exists only in MkDocs. With a warm cache, adding or removing the site
/// config has to rebuild the index entry of an unchanged file, or MD051
/// answers with the anchors of the other flavor.
#[test]
fn the_cross_file_index_follows_the_site_config() {
    let temp = site(None);
    let dir = temp.path();
    fs::write(dir.join("docs/a.md"), "# A\n\nSee [inner](b.md#inner).\n").unwrap();
    fs::write(dir.join("docs/b.md"), "# B\n\n!!! note\n\n    ## Inner\n\n    Text.\n").unwrap();
    let md051 = |dir: &Path| {
        warnings_for(&run(dir, &["check", "docs/a.md", "docs/b.md"]), "docs/a.md")
            .iter()
            .filter(|rule| *rule == "MD051")
            .count()
    };

    assert_eq!(md051(dir), 1, "cold, standard: the admonition is a code block");
    fs::write(dir.join("mkdocs.yml"), "site_name: x\n").unwrap();
    assert_eq!(md051(dir), 0, "warm cache, now pages of the site");
    fs::remove_file(dir.join("mkdocs.yml")).unwrap();
    assert_eq!(md051(dir), 1, "warm cache, the site config is gone");
}

/// `check --watch .` re-lints when the docs directory symlink is pointed at
/// the pages: from a link to nothing, which made no site, to one that makes
/// them pages of the site. The watch root is given relative, as it is by
/// default, so the events have to name the link the way its site lookup
/// recorded it.
#[cfg(unix)]
#[test]
fn watch_follows_the_docs_directory_symlink_from_nothing_to_the_pages() {
    use std::io::{BufRead, BufReader};
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::create_dir_all(dir.join(".home/.config")).unwrap();
    fs::create_dir(dir.join("pages")).unwrap();
    fs::write(dir.join("pages/index.md"), PAGE).unwrap();
    fs::write(dir.join("mkdocs.yml"), "site_name: x\n").unwrap();
    std::os::unix::fs::symlink("missing", dir.join("docs")).unwrap();

    let mut child = rumdl(dir, &["check", "--watch", "--no-cache", "."])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("failed to start rumdl");
    let (lines, received) = mpsc::channel();
    let stdout = child.stdout.take().unwrap();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if lines.send(line).is_err() {
                break;
            }
        }
    });
    // The output of each run, up to the line that says it is watching again.
    let deadline = Instant::now() + Duration::from_secs(30);
    let next_run = |on_wait: &mut dyn FnMut()| -> Option<Vec<String>> {
        let mut run = Vec::new();
        while Instant::now() < deadline {
            match received.recv_timeout(Duration::from_secs(2)) {
                Ok(line) if line.contains("Watching for file changes") => return Some(run),
                Ok(line) => run.push(line),
                Err(mpsc::RecvTimeoutError::Timeout) => on_wait(),
                Err(mpsc::RecvTimeoutError::Disconnected) => return None,
            }
        }
        None
    };
    let md007 = |run: &[String]| {
        run.iter()
            .any(|line| line.contains("pages/index.md") && line.contains("[MD007]"))
    };

    let first = next_run(&mut || {});
    let second = first.as_ref().and_then(|_| {
        // Pointed again while no run follows: a change made before the watcher
        // is fully listening can go unreported, and pointing it at the pages
        // once more changes nothing else.
        let mut point_at_pages = || {
            let staged = dir.join("docs.new");
            let _ = fs::remove_file(&staged);
            std::os::unix::fs::symlink("pages", &staged).unwrap();
            fs::rename(&staged, dir.join("docs")).unwrap();
        };
        point_at_pages();
        next_run(&mut point_at_pages)
    });
    let _ = child.kill();
    let _ = child.wait();

    let first = first.expect("the first run did not finish");
    assert!(md007(&first), "the control: no site yet, so standard: {first:?}");
    let second = second.expect("pointing the docs directory symlink at the pages started no run");
    assert!(!md007(&second), "now a page of the site: {second:?}");
}
