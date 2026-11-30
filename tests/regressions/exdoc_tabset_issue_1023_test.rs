//! Fixtures for issue #1023: ExDoc tabsets.
//!
//! ExDoc builds tabs in the browser, not in its Markdown pipeline. Its page
//! script starts at each `<!-- tabs-open -->` comment, walks the sibling nodes
//! that follow, starts a tab at every `H3` (the heading text is the tab label)
//! and stops at `<!-- tabs-close -->`. A tabset survives formatting when the two
//! comments and the H3 headings keep their text and their level. Blank lines
//! and everything inside a tab are free to change.
//!
//! Most tests compare the lines of the document that are not blank, so a rule
//! that only adds blank lines around headings and fences is not a failure.
//!
//! Findings recorded here, from running every default rule over the fixtures:
//!
//! - `tabs.md`, a tabset under an H2, changes only by gaining blank lines.
//! - `tabs_under_title.md`, a tabset straight after the H1, is changed by MD001
//!   alone. By default it rewrites the first `### Elixir` to H2 and that tab
//!   disappears. With `MD001.exdoc-headings = true` both tab labels stay H3.
//!
//! `scripts/exdoc_render_check.sh` prints the HTML ExDoc produces before the
//! page script runs, where the lost tab shows as `<h3>` becoming `<h2>`.

use super::exdoc_support::{MODES, Mode, format, format_md001, md001_lines, non_blank_lines};

const TABS: &str = include_str!("../fixtures/exdoc/tabs.md");
const TABS_UNDER_TITLE: &str = include_str!("../fixtures/exdoc/tabs_under_title.md");

/// Every default rule, with MD001 configured by `mode`.
const ALL_RULES: &[&str] = &[];

#[test]
fn a_tabset_under_an_h2_only_gains_blank_lines_in_every_mode() {
    for mode in MODES {
        assert_eq!(md001_lines(TABS, mode), Vec::<usize>::new(), "{mode:?}");
        let after = format(TABS, mode, ALL_RULES);
        assert_eq!(non_blank_lines(&after), non_blank_lines(TABS), "{mode:?}");
    }
}

#[test]
fn md001_is_the_only_rule_that_changes_tabs_under_the_title() {
    for mode in MODES {
        let after = format(TABS_UNDER_TITLE, mode, &["--disable", "MD001"]);
        assert_eq!(non_blank_lines(&after), non_blank_lines(TABS_UNDER_TITLE), "{mode:?}");
    }
}

#[test]
fn default_mode_rewrites_the_first_tab_under_the_title() {
    let source = TABS_UNDER_TITLE.replace("\r\n", "\n");
    for input in [source.clone(), source.replace('\n', "\r\n")] {
        let after = format_md001(&input, Mode::Default);
        assert!(after.lines().any(|line| line == "## Elixir"), "{after}");
        assert!(after.lines().any(|line| line == "### Erlang"), "{after}");
    }
}

#[test]
fn exdoc_mode_keeps_both_tab_headings_under_the_title() {
    assert_eq!(md001_lines(TABS_UNDER_TITLE, Mode::ExDoc), Vec::<usize>::new());
    let after = format(TABS_UNDER_TITLE, Mode::ExDoc, ALL_RULES);
    assert_eq!(non_blank_lines(&after), non_blank_lines(TABS_UNDER_TITLE));
}
