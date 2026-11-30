use super::exdoc_support::{Mode, format, line_of, rule_lines};

const PIPE_ROWS: &str = include_str!("../fixtures/exdoc/pipe_rows.md");

#[test]
fn md075_preserves_the_headerless_table_and_reattaches_the_detached_row() {
    // ExDoc parses consecutive headerless rows as a table and the detached row as a paragraph.
    let source = PIPE_ROWS.replace("\r\n", "\n");
    let (table, detached) = source.trim_end().rsplit_once("\n\n").unwrap();
    assert!(table.contains("\n\n| Oak | Tree |\n| Elm | Tree |\n\n"));
    assert_eq!(detached, "| Elm  | Tree |");
    let expected = format!("{table}\n{detached}\n");
    let headerless_line = line_of(PIPE_ROWS, "| Oak | Tree |");
    assert_eq!(
        rule_lines(PIPE_ROWS, Mode::Default, "MD075"),
        [headerless_line, line_of(PIPE_ROWS, detached)]
    );
    let args = ["--enable", "MD075"];
    for eol in ["\n", "\r\n"] {
        let input = source.replace('\n', eol);
        let formatted = format(&input, Mode::Default, &args);
        assert_eq!(formatted, expected.replace('\n', eol));
        assert_eq!(rule_lines(&formatted, Mode::Default, "MD075"), [headerless_line]);
        assert_eq!(format(&formatted, Mode::Default, &args), formatted);
    }
}
