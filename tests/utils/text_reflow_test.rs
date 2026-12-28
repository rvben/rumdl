use rumdl_lib::utils::text_reflow::*;
use std::time::Instant;

#[test]
fn sentence_pack_reflow_uses_whole_sentences_with_or_without_a_limit() {
    for (width, expected) in [
        (0, vec!["First one. Second one. Last one."]),
        (22, vec!["First one. Second one.", "Last one."]),
        (1, vec!["First one.", "Second one.", "Last one."]),
    ] {
        let options = ReflowOptions {
            sentence_pack: true,
            line_length: width,
            ..Default::default()
        };
        let input = "First one. Second one. Last one.";
        let actual = reflow_line(input, &options);
        assert_eq!(actual, expected);
        assert_eq!(reflow_markdown(&actual.join("\n"), &options), actual.join("\n"));
    }
}

#[test]
fn sentence_pack_reflow_markdown_uses_lazy_blockquote_width() {
    let options = ReflowOptions {
        sentence_pack: true,
        line_length: 30,
        ..Default::default()
    };
    let input = "> First sentence.\nSecond sentence.\nTiny phrase.";
    let expected = "> First sentence.\nSecond sentence. Tiny phrase.";
    assert_eq!(reflow_markdown(input, &options), expected);
    assert_eq!(reflow_markdown(expected, &options), expected);
}

proptest::proptest! {
    #[test]
    fn sentence_pack_preserves_sentences_and_is_idempotent(
        word_counts in proptest::collection::vec(1usize..20, 1..20),
        width in 0usize..120,
    ) {
        let sentences: Vec<String> = word_counts.iter().enumerate().map(|(idx, &count)| {
            format!("Sentence number {idx} has {}tokens.", "many ".repeat(count))
        }).collect();
        let input = sentences.join(" ");
        let options = ReflowOptions {
            sentence_pack: true,
            line_length: width,
            ..Default::default()
        };
        let lines = reflow_line(&input, &options);
        proptest::prop_assert_eq!(lines.join(" "), input);
        for sentence in &sentences {
            proptest::prop_assert!(lines.iter().any(|line| line.contains(sentence)));
        }
        for line in &lines {
            proptest::prop_assert!(
                width == 0 || line.len() <= width || sentences.contains(line),
                "over-budget line holds more than one sentence: {:?}", line
            );
        }
        let formatted = lines.join("\n");
        proptest::prop_assert_eq!(reflow_markdown(&formatted, &options), formatted);
    }
}

/// Assert that reflow only moved line breaks: the joined output must hold the
/// same non-whitespace characters, in the same order, as the input.
///
/// Reflow decides where a paragraph breaks, never which characters it contains,
/// so any difference here is content loss or invented markup.
fn assert_whitespace_only(input: &str, result: &[String]) {
    let visible = |s: &str| s.chars().filter(|c| !c.is_whitespace()).collect::<String>();
    assert_eq!(
        visible(input),
        visible(&result.join("\n")),
        "reflow changed content, not just line breaks: {result:?}"
    );
}

#[test]
fn test_list_item_trailing_whitespace_removal() {
    // Test for issue #76 - hard breaks (2 trailing spaces) should be preserved
    // and prevent reflowing
    let input = "1. First line with trailing spaces   \n    Second line with trailing spaces  \n    Third line\n";

    let options = ReflowOptions {
        line_length: 999999,
        break_on_sentences: true, // MD013 uses true by default
        preserve_breaks: false,
        sentence_per_line: false,
        sentence_pack: false,
        first_line_length: None,
        semantic_line_breaks: false,
        abbreviations: None,
        break_words: Vec::new(),
        length_mode: ReflowLengthMode::default(),
        attr_lists: false,
        myst_roles: false,
        require_sentence_capital: true,
        link_text_punctuation: Default::default(),
        max_list_continuation_indent: None,
        defined_references: None,
        dollar_math: Default::default(),
        atomic_spans: true,
        wrap_code_spans: true,
        break_link_text: false,
        sentence_double_space: false,
        length_exemptions: Default::default(),
        cjk_soft_break: Default::default(),
    };

    let result = reflow_markdown(input, &options);

    // Should not contain 3+ consecutive spaces (which would indicate
    // trailing whitespace became mid-line whitespace)
    assert!(
        !result.contains("   "),
        "Result should not contain 3+ consecutive spaces: {result:?}"
    );

    // Hard breaks should be preserved (exactly 2 trailing spaces)
    assert!(result.contains("  \n"), "Hard breaks should be preserved: {result:?}");

    // Should NOT be reflowed into a single line because hard breaks are present
    // The content should maintain its line structure
    assert!(
        result.lines().count() >= 2,
        "Should have multiple lines (not reflowed due to hard breaks), got: {}",
        result.lines().count()
    );
}

#[test]
fn test_reflow_simple_text() {
    let options = ReflowOptions {
        line_length: 20,
        ..Default::default()
    };

    let input = "This is a very long line that needs to be wrapped";
    let result = reflow_line(input, &options);

    assert_eq!(result.len(), 3);
    assert!(result[0].chars().count() <= 20);
}

#[test]
fn test_preserve_inline_code() {
    let options = ReflowOptions {
        line_length: 20,
        ..Default::default()
    };

    let input = "This line contains `some code` that should not be broken";
    let result = reflow_line(input, &options);

    // Code spans should not be broken
    assert!(result.iter().any(|line| line.contains("`some code`")));
}

#[test]
fn test_preserve_links() {
    let options = ReflowOptions {
        line_length: 30,
        ..Default::default()
    };

    let input = "Check out [this link](https://example.com) for more information on the topic";
    let result = reflow_line(input, &options);

    // Links should not be broken
    assert!(
        result
            .iter()
            .any(|line| line.contains("[this link](https://example.com)"))
    );
}

#[test]
fn test_preserve_complex_links() {
    let options = ReflowOptions {
        line_length: 30,
        ..Default::default()
    };

    let input = "Check [link `code` text](url) for details.";
    let result = reflow_line(input, &options);
    assert!(
        result.iter().any(|line| line.contains("[link `code` text](url)")),
        "Link with code span should not be broken. Got: {result:?}"
    );

    let input2 = "Check [link `code [with brackets]` text](url) for details.";
    let result2 = reflow_line(input2, &options);
    assert!(
        result2
            .iter()
            .any(|line| line.contains("[link `code [with brackets]` text](url)")),
        "Link with code span containing brackets should not be broken. Got: {result2:?}"
    );

    let input3 = "Check [link `code [` text](url) for details.";
    let result3 = reflow_line(input3, &options);
    assert!(
        result3.iter().any(|line| line.contains("[link `code [` text](url)")),
        "Link with code span containing unbalanced bracket should not be broken. Got: {result3:?}"
    );
}

#[test]
fn test_reflow_keeps_closing_quote_with_parenthetical_placeholder() {
    let options = ReflowOptions {
        line_length: 80,
        semantic_line_breaks: true,
        ..Default::default()
    };

    let input = "The toolbar surfaces the action with a hint of the form \"Retry (may still fail — check: <provider-specific remediation hint>)\" for delayed failures.";
    let result = reflow_markdown(input, &options);

    assert!(
        result.contains("<provider-specific remediation hint>)\""),
        "closing quote should stay attached to the parenthetical placeholder:\n{result}"
    );
    assert!(
        !result.contains("\n\" for delayed"),
        "reflow should not move the closing quote to its own continuation line:\n{result}"
    );
}

#[test]
fn test_reflow_preserves_literal_wildcard_asterisks() {
    let options = ReflowOptions {
        line_length: 80,
        semantic_line_breaks: true,
        ..Default::default()
    };

    let input = "- **Catalog layout.** Reference files live under `docs/items/<name>/` (`README.md`, `notes.md`, `checks.md`) and `examples/items/<name>.md`. IDs (TICKET-*, TASK-*, CASE-*) stay in the shared namespace: TICKET-17 is still called TICKET-17 inside the nested catalog.";
    let result = reflow_markdown(input, &options);

    assert!(
        result.contains("TICKET-*"),
        "literal wildcard ID should be preserved during reflow:\n{result}"
    );
    assert!(
        !result.contains("TICKET- *"),
        "reflow should not insert whitespace before a literal wildcard asterisk:\n{result}"
    );
}

#[test]
fn test_reference_link_patterns_fixed() {
    let options = ReflowOptions {
        line_length: 80,
        ..Default::default()
    };

    // Test various reference link patterns
    let test_cases = vec![
        (
            "See [link][ref] for details",
            vec!["[link][ref]"],
            "reference link with label",
        ),
        (
            "Check [this][1] and [that][2] out",
            vec!["[this][1]", "[that][2]"],
            "multiple reference links",
        ),
        (
            "Visit [example.com][] today",
            vec!["[example.com][]"],
            "shortcut reference link",
        ),
        (
            "See [link] for more info [here][ref]",
            vec!["[link]", "[here][ref]"],
            "mixed reference styles",
        ),
    ];

    for (input, expected_patterns, description) in test_cases {
        let result = reflow_markdown(input, &options);

        for pattern in expected_patterns {
            assert!(
                result.contains(pattern),
                "Pattern '{pattern}' should be preserved in result for test: {description}\nInput: {input}\nResult: {result}"
            );
        }
    }
}

/// Regression coverage for issue #704: reference-style links must stay atomic
/// during reflow even when the line exceeds `line_length`. Reflow parses each
/// paragraph in isolation (without the document's reference definitions), so a
/// parser that only recognizes resolved links would treat the link text as
/// wrappable prose and split it mid-link.
///
/// Each case is a single line longer than `line_length`, so reflow must wrap.
/// The assertion is twofold: the output actually wrapped (contains a newline),
/// and the full link syntax survives intact on one line (no soft break inside
/// the link text).
fn assert_link_kept_atomic(input: &str, link: &str) {
    let options = ReflowOptions {
        line_length: 80,
        ..Default::default()
    };
    let result = reflow_markdown(input, &options);
    assert!(
        result.contains('\n'),
        "input did not wrap, so the test is vacuous\nInput: {input}\nResult: {result}"
    );
    assert!(
        result.contains(link),
        "link must stay atomic (not split across lines)\nExpected intact: {link}\nInput: {input}\nResult: {result}"
    );
}

#[test]
fn test_long_full_reference_link_kept_atomic() {
    assert_link_kept_atomic(
        "I have set the mode to normalize, and [this is a lot of text for a simple link to github.com][github] indeed.",
        "[this is a lot of text for a simple link to github.com][github]",
    );
}

#[test]
fn test_long_collapsed_reference_link_kept_atomic() {
    assert_link_kept_atomic(
        "I have set the mode to normalize, and [this is a lot of text for a simple link to github.com][] indeed.",
        "[this is a lot of text for a simple link to github.com][]",
    );
}

#[test]
fn test_long_shortcut_reference_link_kept_atomic() {
    assert_link_kept_atomic(
        "I have set the mode to normalize, and [this is a lot of text for a simple shortcut link here] indeed.",
        "[this is a lot of text for a simple shortcut link here]",
    );
}

#[test]
fn test_long_reference_image_kept_atomic() {
    assert_link_kept_atomic(
        "I have set the mode to normalize, and ![this is a lot of alt text for a simple image description][github] now.",
        "![this is a lot of alt text for a simple image description][github]",
    );
}

#[test]
fn test_reference_link_with_bracketed_code_span_kept_atomic() {
    // Motivating case from #702: a link whose text contains a code span with
    // brackets must remain atomic across wraps.
    assert_link_kept_atomic(
        "Please refer to [click `arr[0]` for the first element of the array here][github] right now.",
        "[click `arr[0]` for the first element of the array here][github]",
    );
}

#[test]
fn test_reference_link_reflow_is_idempotent() {
    let options = ReflowOptions {
        line_length: 80,
        ..Default::default()
    };
    let input =
        "I have set the mode to normalize, and [this is a lot of text for a simple link to github.com][github] indeed.";
    let once = reflow_markdown(input, &options);
    let twice = reflow_markdown(&once, &options);
    assert_eq!(once, twice, "reflow of a reference link must be idempotent");
}

/// `break_link_text` lets an overlong link's text wrap in every form alike:
/// inline, full, collapsed and shortcut references, and reference images.
/// The `](...)` / `][ref]` tail always survives intact on the closing line.
#[test]
fn test_break_link_text_wraps_every_link_form() {
    let options = ReflowOptions {
        line_length: 40,
        break_link_text: true,
        ..Default::default()
    };
    let cases = [
        (
            "Prefix [a quite long link description with several words](https://example.com/path) end.",
            "[a quite long link description with several words](https://example.com/path)",
            "](https://example.com/path)",
        ),
        (
            "Prefix [a quite long link description with several words][github] end.",
            "[a quite long link description with several words][github]",
            "][github]",
        ),
        (
            "Prefix [a quite long link description with several words][] end.",
            "[a quite long link description with several words][]",
            "][]",
        ),
        (
            "Prefix [a quite long link description with several words] end.",
            "[a quite long link description with several words]",
            "words]",
        ),
        (
            "Prefix ![a quite long image alt description with words][github] end.",
            "![a quite long image alt description with words][github]",
            "][github]",
        ),
    ];
    for (input, whole, tail) in cases {
        let result = reflow_markdown(input, &options);
        assert!(result.contains('\n'), "input did not wrap: {result:?}");
        assert!(
            !result.contains(whole),
            "link text should have wrapped, but the construct stayed whole: {result:?}"
        );
        assert!(result.contains(tail), "tail must survive intact: {result:?}");
    }
}

#[test]
fn test_break_link_text_keeps_fitting_link_whole() {
    // A link that fits on a line of its own is still atomic under the default
    // atomic-spans, exactly like an emphasis span: it moves whole.
    let options = ReflowOptions {
        line_length: 40,
        break_link_text: true,
        ..Default::default()
    };
    let input = "Some leading words then [a short link](https://e.com) after.";
    let result = reflow_markdown(input, &options);
    assert!(
        result.contains("[a short link](https://e.com)"),
        "a link that fits alone must not be split: {result:?}"
    );
}

#[test]
fn test_break_link_text_keeps_overlong_spaced_tail_whole() {
    // The `](url "title")` tail exceeds the budget while the bracketed text
    // fits, so splitting could only trade an exempt whole-link line for
    // fragments the checker reports: the link stays whole.
    let options = ReflowOptions {
        line_length: 40,
        break_link_text: true,
        ..Default::default()
    };
    let input = "Prefix [a long link text with words](https://example.com/path \"A Long Title Here\") end.";
    let result = reflow_markdown(input, &options);
    assert!(
        result.contains("[a long link text with words](https://example.com/path \"A Long Title Here\")"),
        "an overlong titled tail must keep the link whole: {result:?}"
    );
}

/// Definition-aware shortcut handling: a bare `[text]` shortcut is a real link
/// (atomic) only when its label is actually defined in the document. When the
/// caller supplies `Some(defined_labels)`, an undefined bracketed run is literal
/// prose and must wrap; a defined one stays atomic. Full/collapsed/image
/// references are unaffected (always atomic) and covered above.
fn defined_set(labels: &[&str]) -> std::collections::HashSet<String> {
    labels.iter().map(|s| s.to_string()).collect()
}

#[test]
fn test_long_defined_shortcut_reference_kept_atomic() {
    let options = ReflowOptions {
        line_length: 80,
        defined_references: Some(defined_set(&[
            "my project documentation and the related developer resources",
        ])),
        ..Default::default()
    };
    let input = "Please go ahead and read [my project documentation and the related developer resources] now.";
    let result = reflow_markdown(input, &options);
    assert!(result.contains('\n'), "input did not wrap: {result}");
    assert!(
        result.contains("[my project documentation and the related developer resources]"),
        "a defined shortcut reference must stay atomic: {result}"
    );
}

#[test]
fn test_long_undefined_shortcut_wraps_as_prose() {
    let options = ReflowOptions {
        line_length: 80,
        // Reference info IS available, and this label is not among the defined
        // ones, so the bracketed run is literal prose and should wrap.
        defined_references: Some(defined_set(&["something else entirely"])),
        ..Default::default()
    };
    let input = "Please go ahead and read [this is a long undefined bracketed editorial aside that keeps going] now.";
    let result = reflow_markdown(input, &options);
    assert!(result.contains('\n'), "input did not wrap: {result}");
    assert!(
        !result.contains("[this is a long undefined bracketed editorial aside that keeps going]"),
        "an undefined shortcut should wrap as prose, not stay atomic: {result}"
    );
}

#[test]
fn test_defined_shortcut_matching_is_case_and_whitespace_insensitive() {
    // Definition matching biases toward atomic so a real link is never split by
    // a mere case or whitespace difference between the use and the definition.
    let options = ReflowOptions {
        line_length: 80,
        defined_references: Some(defined_set(&[
            "my project documentation and the related developer resources",
        ])),
        ..Default::default()
    };
    let input = "Please go ahead and read [My  Project  Documentation  and  the  Related  Developer  Resources] now.";
    let result = reflow_markdown(input, &options);
    assert!(
        result.contains("[My  Project  Documentation  and  the  Related  Developer  Resources]"),
        "a case/whitespace variant of a defined label must still be atomic: {result}"
    );
}

#[test]
fn test_sentence_detection_basic() {
    let text = "First sentence. Second sentence. Third sentence.";
    let sentences = split_into_sentences(text, None, true, CjkSoftBreak::Space);

    assert_eq!(sentences.len(), 3);
    assert_eq!(sentences[0], "First sentence.");
    assert_eq!(sentences[1], "Second sentence.");
    assert_eq!(sentences[2], "Third sentence.");
}

#[test]
fn test_sentence_detection_abbreviations() {
    // Test that common abbreviations don't create false sentence boundaries
    let text = "Talk to Dr. Smith. He is helpful.";
    let sentences = split_into_sentences(text, None, true, CjkSoftBreak::Space);

    assert_eq!(sentences.len(), 2);
    assert!(sentences[0].contains("Dr. Smith"));
}

#[test]
fn test_split_into_sentences() {
    let text = "This is the first sentence. And this is the second! Is this the third?";
    let sentences = split_into_sentences(text, None, true, CjkSoftBreak::Space);

    assert_eq!(sentences.len(), 3);
    assert_eq!(sentences[0], "This is the first sentence.");
    assert_eq!(sentences[1], "And this is the second!");
    assert_eq!(sentences[2], "Is this the third?");

    // Test with no punctuation at end
    let text_no_punct = "This is a single sentence";
    let sentences = split_into_sentences(text_no_punct, None, true, CjkSoftBreak::Space);
    assert_eq!(sentences.len(), 1);
    assert_eq!(sentences[0], "This is a single sentence");

    // Test empty string
    let sentences = split_into_sentences("", None, true, CjkSoftBreak::Space);
    assert_eq!(sentences.len(), 0);
}

#[test]
fn test_sentence_per_line_reflow() {
    let options = ReflowOptions {
        line_length: 0, // Unlimited
        break_on_sentences: true,
        preserve_breaks: false,
        sentence_per_line: true,
        sentence_pack: false,
        first_line_length: None,
        semantic_line_breaks: false,
        abbreviations: None,
        break_words: Vec::new(),
        length_mode: ReflowLengthMode::default(),
        attr_lists: false,
        myst_roles: false,
        require_sentence_capital: true,
        link_text_punctuation: Default::default(),
        max_list_continuation_indent: None,
        defined_references: None,
        dollar_math: Default::default(),
        atomic_spans: true,
        wrap_code_spans: true,
        break_link_text: false,
        sentence_double_space: false,
        length_exemptions: Default::default(),
        cjk_soft_break: Default::default(),
    };

    let input = "First sentence. Second sentence. Third sentence.";
    let result = reflow_line(input, &options);

    assert_eq!(result.len(), 3);
    assert_eq!(result[0], "First sentence.");
    assert_eq!(result[1], "Second sentence.");
    assert_eq!(result[2], "Third sentence.");

    // Test with markdown
    let input_with_md = "This is `code`. And this is **bold**.";
    let result = reflow_line(input_with_md, &options);
    assert_eq!(result.len(), 2);
}

#[test]
fn test_sentence_per_line_with_backticks() {
    let options = ReflowOptions {
        line_length: 0,
        sentence_per_line: true,
        semantic_line_breaks: false,
        abbreviations: None,
        ..Default::default()
    };

    let input = "First sentence with `code`. Second sentence here.";
    let result = reflow_line(input, &options);

    assert_eq!(result.len(), 2);
    assert_eq!(result[0], "First sentence with `code`.");
    assert_eq!(result[1], "Second sentence here.");
}

/// Options for the sentence-per-line cases below: no width limit, so the only
/// thing deciding where a line ends is the sentence boundary.
fn sentence_per_line_options() -> ReflowOptions {
    ReflowOptions {
        line_length: 0,
        sentence_per_line: true,
        semantic_line_breaks: false,
        abbreviations: None,
        ..Default::default()
    }
}

/// Issue #811, the half that opens on a code span. A code span starts on a
/// backtick, so `require-sentence-capital` had nothing to read and held the
/// sentence open — the following sentence was glued onto it, and the joined line
/// then reported as too long with no fix attached.
#[test]
fn test_sentence_per_line_code_span_opens_a_sentence() {
    let options = sentence_per_line_options();

    let cases: &[(&str, &str, &str)] = &[
        ("**Bold lead.** `Code` follows.", "**Bold lead.**", "`Code` follows."),
        ("*Ital lead.* `Code` follows.", "*Ital lead.*", "`Code` follows."),
        (
            "~~Struck lead.~~ `Code` follows.",
            "~~Struck lead.~~",
            "`Code` follows.",
        ),
        ("__Bold lead.__ `Code` follows.", "__Bold lead.__", "`Code` follows."),
        ("Plain lead.  `Code` follows.", "Plain lead.", "`Code` follows."),
        ("**Bold lead?** `Code` follows.", "**Bold lead?**", "`Code` follows."),
        ("**Bold lead!** `Code` follows.", "**Bold lead!**", "`Code` follows."),
        ("**Bold lead.** Plain follows.", "**Bold lead.**", "Plain follows."),
    ];

    for (input, first, second) in cases {
        let result = reflow_line(input, &options);
        assert_whitespace_only(input, &result);
        assert_eq!(result, vec![first.to_string(), second.to_string()], "input: {input}");
    }
}

/// The guards the code-span rule sits behind, and the one it needed of its own.
///
/// The abbreviation, decimal and initial guards all run first, so a code span
/// after `e.g.` or after an initial is still part of the sentence in front of it.
/// The decimal guard only fires when a digit follows the period too, so the rule
/// reads the form of the period itself. One mark of an elision never ends a
/// sentence. A period closing a digit run ends one only where a span's markers
/// stand between it and the space: bare it is an enumerator or a version, while
/// inside a span it belongs to a label, and a label ends what it labels.
#[test]
fn test_code_span_sentence_start_stays_behind_the_period_guards() {
    let one_sentence: &[&str] = &[
        "Reads them, e.g. `.npmrc` holds them.",
        "**Reads them, e.g.** `.npmrc` holds them.",
        "Credited to J. `Doe` and others.",
        "Steps: 1. `init` the repo, 2. `build` it.",
        "Pinned at 0.2.43. `rumdl` reads it.",
        "Choose File... `Open Folder` appears in the menu.",
    ];

    for text in one_sentence {
        assert_eq!(
            split_into_sentences(text, None, true, CjkSoftBreak::Space),
            vec![text.to_string()],
            "input: {text}"
        );
    }

    assert_eq!(
        split_into_sentences(
            "Reads the file. `config.toml` holds the rest.",
            None,
            true,
            CjkSoftBreak::Space
        ),
        vec![
            "Reads the file.".to_string(),
            "`config.toml` holds the rest.".to_string()
        ]
    );

    // An unmatched backtick opens no code span, so the sentence carries on
    // through it. Only the parse can say which of the two a backtick is.
    assert_eq!(
        split_into_sentences(
            "First phrase. `literal backtick continues the same sentence.",
            None,
            true,
            CjkSoftBreak::Space
        ),
        vec!["First phrase. `literal backtick continues the same sentence.".to_string()]
    );

    // A label's digit is not an enumerator's. `**A2.**` and its siblings are the
    // shape #811 was reported against, and a bare `1. ` above is not.
    assert_eq!(
        split_into_sentences(
            "**A2.** `UserProvider` re-mints the token.",
            None,
            true,
            CjkSoftBreak::Space
        ),
        vec!["**A2.**".to_string(), "`UserProvider` re-mints the token.".to_string()]
    );

    // Nothing vouches for a lowercase follower, so the same label keeps it.
    assert_eq!(
        split_into_sentences("**A2.** the thing works fine.", None, true, CjkSoftBreak::Space),
        vec!["**A2.** the thing works fine.".to_string()]
    );
}

/// A bracket after a CJK ender opens a footnote reference only when the parse
/// reads one there. `[^1](url)` is an inline link whose text happens to read
/// like a label, and a link opens the next sentence whole, so the cut lands in
/// front of it. A footnote reference stays glued to the sentence it follows.
/// Glued to the closer, the link stays in the sentence before it, since a break
/// in front of `[` would render as a space.
#[test]
fn a_link_after_a_cjk_ender_opens_the_next_sentence() {
    assert_eq!(
        split_into_sentences("（完成。） [^1](url)继续。", None, true, CjkSoftBreak::Space),
        vec!["（完成。）".to_string(), "[^1](url)继续。".to_string()]
    );
    assert_eq!(
        split_into_sentences("（完成。）[^1](url)继续。", None, true, CjkSoftBreak::Space),
        vec!["（完成。）[^1](url)继续。".to_string()]
    );
    assert_eq!(
        split_into_sentences("（完成。）[^1] 继续。", None, true, CjkSoftBreak::Space),
        vec!["（完成。）[^1]".to_string(), "继续。".to_string()]
    );
}

/// A span whose closing markers sit at a sentence terminator is not thereby a
/// sentence. The bolded-command idiom closes one mid-sentence; a label opens the
/// line and closes its own markers exactly as a one-sentence span does. Nothing
/// in the marker runs separates either from a span that is a whole sentence, so
/// `require-sentence-capital` decides, and the case of the following word is
/// what holds all of these together.
#[test]
fn test_sentence_per_line_span_closing_mid_sentence_is_not_a_boundary() {
    let options = sentence_per_line_options();

    let unchanged: &[&str] = &[
        "Click **Save.** then restart.",
        "Select the Explorer view in the Activity Bar, and select the **New File...** button to create a file.",
        "The **code .** command opened VS Code in the current working folder.",
        // A lead-in pairs its own opening markers with a later span's closing
        // ones unless the marker is barred from appearing in between.
        "**Tip:** Start with **Dev Containers: Add Dev Container Configuration Files...** in the Command Palette.",
        // Nested emphasis closes on a shorter run than the sentence opened with.
        "**Bold with *ital.* inside** and more.",
        // A label opens a line and closes its own markers on a terminator
        // exactly as a one-sentence span does, whatever its last character.
        "**Figure 1.** shows the architecture.",
        "**1.** first step initializes the repository.",
        "*New File...* button creates a file.",
        "**A.** first step initializes the repository.",
        "**Example.** shows the architecture.",
        // The converse: a whole sentence can end on a digit, and reading the
        // markers would have to call this one a label.
        "**The process returned 0.** npm retries it.",
    ];

    for input in unchanged {
        let result = reflow_line(input, &options);
        assert_whitespace_only(input, &result);
        assert_eq!(result, vec![input.to_string()], "input: {input}");
    }
}

/// A code span, link or autolink is appended without the splitter reading it, on
/// the understanding that a later text element re-splits the line. A trailing one
/// has no later element, so the boundary in front of it is taken at the final
/// flush or lost — and a lost one leaves `check` counting a sentence that `fmt`
/// will not break, so the finding never clears.
#[test]
fn test_sentence_per_line_trailing_atomic_element_still_splits() {
    let options = sentence_per_line_options();

    let cases: &[(&str, &str, &str)] = &[
        ("**Bold lead.** `tail code`", "**Bold lead.**", "`tail code`"),
        ("Plain lead. `tail code`", "Plain lead.", "`tail code`"),
        // A link's own text is what opens the sentence after the span, so this
        // one reaches the flush with a boundary in front of it to take.
        (
            "**Bold lead.** [Tail link](https://example.com)",
            "**Bold lead.**",
            "[Tail link](https://example.com)",
        ),
    ];

    for (input, first, second) in cases {
        let result = reflow_line(input, &options);
        assert_whitespace_only(input, &result);
        assert_eq!(result, vec![first.to_string(), second.to_string()], "input: {input}");
    }

    // A non-breaking space is a character the reader sees, and the splitter trims
    // one away, so a tail carrying one keeps the whole-line path.
    let nbsp = "**Bold lead.**\u{a0}`tail code`";
    assert_eq!(reflow_line(nbsp, &options), vec![nbsp.to_string()]);
}

/// The flush is the one path that reaches the splitter with raw Markdown rather
/// than with elements, so a link, an image, a title or an angle-bracket
/// destination arrives there carrying prose punctuation of its own. The
/// splitter's atomic ranges are what keep a boundary from falling inside one.
#[test]
fn test_sentence_per_line_trailing_link_is_never_split_inside() {
    let options = sentence_per_line_options();

    let cases: &[(&str, &[&str])] = &[
        (
            "Opening sentence. [First. Second](https://example.com)",
            &["Opening sentence.", "[First. Second](https://example.com)"],
        ),
        (
            "Opening sentence. ![First. Second](img.png)",
            &["Opening sentence.", "![First. Second](img.png)"],
        ),
        // The link text opens in lowercase, so it holds the sentence in front of
        // it open and the whole line survives as one.
        (
            "Opening sentence. [target](https://example.com \"Title. More\")",
            &["Opening sentence. [target](https://example.com \"Title. More\")"],
        ),
        (
            "Opening sentence. [target](<https://example.com/First. Second>)",
            &["Opening sentence. [target](<https://example.com/First. Second>)"],
        ),
    ];

    for (input, expected) in cases {
        let result = reflow_line(input, &options);
        assert_whitespace_only(input, &result);
        let expected: Vec<String> = expected.iter().map(|s| (*s).to_string()).collect();
        assert_eq!(result, expected, "input: {input}");
    }
}

/// A boundary *inside* a span still breaks in place, without closing and
/// reopening the markers, which is what #767 and #768 asked for.
#[test]
fn test_sentence_per_line_span_internal_boundary_unchanged() {
    let options = sentence_per_line_options();

    let result = reflow_line("**First. Second.**", &options);
    assert_whitespace_only("**First. Second.**", &result);
    assert_eq!(result, vec!["**First.".to_string(), "Second.**".to_string()]);
}

#[test]
fn test_sentence_per_line_with_backticks_in_parens() {
    let options = ReflowOptions {
        line_length: 0,
        sentence_per_line: true,
        semantic_line_breaks: false,
        abbreviations: None,
        ..Default::default()
    };

    let input = "First sentence (with `code`). Second sentence here.";
    let result = reflow_line(input, &options);

    assert_eq!(result.len(), 2);
    assert_eq!(result[0], "First sentence (with `code`).");
    assert_eq!(result[1], "Second sentence here.");
}

#[test]
fn test_sentence_per_line_with_questions_exclamations() {
    let options = ReflowOptions {
        line_length: 0,
        sentence_per_line: true,
        semantic_line_breaks: false,
        abbreviations: None,
        ..Default::default()
    };

    let input = "Is this working? Yes it is! And a statement.";
    let result = reflow_line(input, &options);

    assert_eq!(result.len(), 3);
    let lines = result;
    assert_eq!(lines[0], "Is this working?");
    assert_eq!(lines[1], "Yes it is!");
    assert_eq!(lines[2], "And a statement.");
}

#[test]
fn test_split_sentences_issue_124() {
    // Test for issue #124 - Pydantic example
    let text = "If you are sure ... on a `PyModule` instance. For example:";

    let sentences = split_into_sentences(text, None, true, CjkSoftBreak::Space);

    // This should detect 2 sentences:
    // 1. "If you are sure ... on a `PyModule` instance."
    // 2. "For example:"
    assert_eq!(sentences.len(), 2, "Should detect 2 sentences");
}

#[test]
fn test_reference_link_edge_cases() {
    let options = ReflowOptions {
        line_length: 80,
        ..Default::default()
    };

    // Test edge cases for reference link handling

    // 1. Reference link at start of line
    let input1 = "[link][ref] at the beginning of a line";
    let result1 = reflow_markdown(input1, &options);
    assert!(
        result1.contains("[link][ref]"),
        "Reference link at start should be preserved"
    );

    // 2. Reference link at end of line
    let input2 = "This is a reference to [link][ref]";
    let result2 = reflow_markdown(input2, &options);
    assert!(
        result2.contains("[link][ref]"),
        "Reference link at end should be preserved"
    );

    // 3. Multiple reference links on same line
    let input3 = "See [first][1] and [second][2] and [third][3] for details";
    let result3 = reflow_markdown(input3, &options);
    assert!(
        result3.contains("[first][1]"),
        "First reference link should be preserved"
    );
    assert!(
        result3.contains("[second][2]"),
        "Second reference link should be preserved"
    );
    assert!(
        result3.contains("[third][3]"),
        "Third reference link should be preserved"
    );

    // 4. Shortcut reference link (empty second brackets)
    let input4 = "Check out [example.com][] for more info";
    let result4 = reflow_markdown(input4, &options);
    assert!(
        result4.contains("[example.com][]"),
        "Shortcut reference link should be preserved"
    );

    // 5. Nested brackets (should not break the link)
    let input5 = "See [link with [nested] brackets][ref] here";
    let result5 = reflow_markdown(input5, &options);
    assert!(
        result5.contains("[link with [nested] brackets][ref]"),
        "Reference link with nested brackets should be preserved"
    );
}

#[test]
fn test_reflow_with_emphasis() {
    let options = ReflowOptions {
        line_length: 30,
        ..Default::default()
    };

    let input = "This line contains **bold text** and *italic text* that should be preserved";
    let result = reflow_markdown(input, &options);

    assert!(result.contains("**bold text**"));
    assert!(result.contains("*italic text*"));
}

#[test]
fn test_image_patterns_preserved() {
    let options = ReflowOptions {
        line_length: 50,
        ..Default::default()
    };

    // Test various image patterns
    let test_cases = vec![
        ("![alt text](image.png)", "![alt text](image.png)", "basic image"),
        (
            "![alt text](https://example.com/image.png)",
            "![alt text](https://example.com/image.png)",
            "image with URL",
        ),
        (
            "![alt text](image.png \"title\")",
            "![alt text](image.png \"title\")",
            "image with title",
        ),
        ("![](image.png)", "![](image.png)", "image without alt text"),
        ("![alt][ref]", "![alt][ref]", "reference-style image"),
    ];

    for (input, expected_pattern, description) in test_cases {
        let result = reflow_markdown(input, &options);
        assert!(
            result.contains(expected_pattern),
            "Image pattern should be preserved for test: {description}\nInput: {input}\nResult: {result}"
        );
    }
}

#[test]
fn test_extended_markdown_patterns() {
    let options = ReflowOptions {
        line_length: 80,
        ..Default::default()
    };

    // Strikethrough
    let input_strike = "This text has ~~strikethrough~~ formatting";
    let result_strike = reflow_markdown(input_strike, &options);
    assert!(result_strike.contains("~~strikethrough~~"));

    // Subscript
    let input_sub = "H~2~O is water";
    let result_sub = reflow_markdown(input_sub, &options);
    assert!(result_sub.contains("H~2~O"));

    // Superscript
    let input_sup = "E = mc^2^";
    let result_sup = reflow_markdown(input_sup, &options);
    assert!(result_sup.contains("mc^2^"));

    // Highlight
    let input_mark = "This is ==highlighted== text";
    let result_mark = reflow_markdown(input_mark, &options);
    assert!(result_mark.contains("==highlighted=="));
}

#[test]
fn test_complex_mixed_patterns() {
    let options = ReflowOptions {
        line_length: 100,
        ..Default::default()
    };

    let input = "This is a **bold link [example](https://example.com)** with `code` and an ![image](img.png).";
    let result = reflow_markdown(input, &options);

    // All patterns should be preserved
    assert!(result.contains("**bold link [example](https://example.com)**"));
    assert!(result.contains("`code`"));
    assert!(result.contains("![image](img.png)"));
}

#[test]
fn test_footnote_patterns_preserved() {
    let options = ReflowOptions {
        line_length: 80,
        ..Default::default()
    };

    // Inline footnote
    let input_inline = "This is a sentence with a footnote^[This is the footnote text] in it.";
    let result_inline = reflow_markdown(input_inline, &options);
    assert!(result_inline.contains("^[This is the footnote text]"));

    // Reference footnote
    let input_ref = "This is a sentence with a reference footnote[^1] in it.";
    let result_ref = reflow_markdown(input_ref, &options);
    assert!(result_ref.contains("[^1]"));

    // Named footnote
    let input_named = "This is a sentence with a named footnote[^note] in it.";
    let result_named = reflow_markdown(input_named, &options);
    assert!(result_named.contains("[^note]"));
}

#[test]
fn test_reflow_markdown_numbered_lists() {
    // Use shorter line length to force wrapping
    let options = ReflowOptions {
        line_length: 40,
        ..Default::default()
    };

    let input = "1. This is the first item in a numbered list\n2. This is the second item with a continuation that spans multiple lines\n3. Third item";
    let result = reflow_markdown(input, &options);

    // Lists should preserve their markers
    assert!(result.contains("1. "), "Should have first list marker");
    assert!(result.contains("2. "), "Should have second list marker");
    assert!(result.contains("3. "), "Should have third list marker");

    // Continuations should be indented with 3 spaces (marker + space = 3 chars)
    let lines: Vec<&str> = result.lines().collect();
    let continuation_lines: Vec<&&str> = lines
        .iter()
        .filter(|l| l.starts_with("   ") && !l.starts_with("   that"))
        .collect();

    // Should have at least one continuation line (wrapped content)
    assert!(
        !continuation_lines.is_empty(),
        "Numbered list continuations should be indented with 3 spaces. Got:\n{result}"
    );
}

#[test]
fn test_reflow_markdown_bullet_lists() {
    // Use shorter line length to force wrapping
    let options = ReflowOptions {
        line_length: 40,
        ..Default::default()
    };

    let input = "- This is the first bullet item\n- This is the second bullet with a continuation that spans multiple lines\n- Third item";
    let result = reflow_markdown(input, &options);

    // Bullet lists should preserve their markers
    assert!(result.contains("- This"), "Should have bullet markers");

    // Continuations should be indented with 2 spaces (marker + space = 2 chars)
    let lines: Vec<&str> = result.lines().collect();
    // Look for lines that start with 2 spaces but not a list marker
    let continuation_lines: Vec<&&str> = lines
        .iter()
        .filter(|l| l.starts_with("  ") && !l.starts_with("- ") && !l.starts_with("  that"))
        .collect();

    // Should have continuation lines (wrapped content)
    assert!(
        !continuation_lines.is_empty(),
        "Bullet lists should preserve markers and indent continuations with 2 spaces. Got:\n{result}"
    );
}

#[test]
fn test_ie_abbreviation_preserves_sentence() {
    let input = "This results in extracting directly from the input object, i.e. `obj.extract()`, rather than trying to access an item or attribute.";

    let options = ReflowOptions {
        line_length: 80,
        break_on_sentences: true,
        preserve_breaks: false,
        sentence_per_line: true,
        sentence_pack: false,
        first_line_length: None,
        semantic_line_breaks: false,
        abbreviations: None,
        break_words: Vec::new(),
        length_mode: ReflowLengthMode::default(),
        attr_lists: false,
        myst_roles: false,
        require_sentence_capital: true,
        link_text_punctuation: Default::default(),
        max_list_continuation_indent: None,
        defined_references: None,
        dollar_math: Default::default(),
        atomic_spans: true,
        wrap_code_spans: true,
        break_link_text: false,
        sentence_double_space: false,
        length_exemptions: Default::default(),
        cjk_soft_break: Default::default(),
    };

    let result = reflow_line(input, &options);

    // Should be 1 sentence, not split after "i.e."
    assert_eq!(
        result,
        vec![input.to_string()],
        "The complete sentence must be preserved"
    );
}

#[test]
fn test_ie_abbreviation_paragraph() {
    // Test the full paragraph from the file that's causing the issue
    let input = "The `pyo3(transparent)` attribute can be used on structs with exactly one field.\nThis results in extracting directly from the input object, i.e. `obj.extract()`, rather than trying to access an item or attribute.\nThis behaviour is enabled per default for newtype structs and tuple-variants with a single field.";

    let options = ReflowOptions {
        line_length: 80,
        break_on_sentences: true,
        preserve_breaks: false,
        sentence_per_line: true,
        sentence_pack: false,
        first_line_length: None,
        semantic_line_breaks: false,
        abbreviations: None,
        break_words: Vec::new(),
        length_mode: ReflowLengthMode::default(),
        attr_lists: false,
        myst_roles: false,
        require_sentence_capital: true,
        link_text_punctuation: Default::default(),
        max_list_continuation_indent: None,
        defined_references: None,
        dollar_math: Default::default(),
        atomic_spans: true,
        wrap_code_spans: true,
        break_link_text: false,
        sentence_double_space: false,
        length_exemptions: Default::default(),
        cjk_soft_break: Default::default(),
    };

    let result = reflow_markdown(input, &options);

    // The "i.e." should NOT cause a line break
    assert!(
        !result.contains("i.e.\n"),
        "Should not break after i.e. abbreviation:\n{result}"
    );
}

#[test]
fn test_definition_list_preservation() {
    let options = ReflowOptions {
        line_length: 80,
        sentence_per_line: true,
        semantic_line_breaks: false,
        abbreviations: None,
        ..Default::default()
    };

    let content = "Term\n: Definition here";
    let result = reflow_markdown(content, &options);

    // Definition list format should be preserved
    assert!(
        result.contains(": Definition"),
        "Definition list marker should be preserved"
    );
}

#[test]
fn test_definition_list_multiline() {
    let options = ReflowOptions {
        line_length: 80,
        sentence_per_line: true,
        semantic_line_breaks: false,
        abbreviations: None,
        ..Default::default()
    };

    let content = "Term\n: First sentence of definition. Second sentence.";
    let result = reflow_markdown(content, &options);

    // Definition list should NOT be reflowed into sentence-per-line
    // We don't split sentences within definition list items
    assert!(result.contains("\n: First sentence of definition. Second sentence."));
}

#[test]
fn test_definition_list_multiple() {
    let options = ReflowOptions {
        line_length: 80,
        sentence_per_line: true,
        semantic_line_breaks: false,
        abbreviations: None,
        ..Default::default()
    };

    let content = "Term 1\n: Definition 1\n: Another definition for term 1\n\nTerm 2\n: Definition 2";
    let result = reflow_markdown(content, &options);

    // All definition lines should preserve ": " at start
    assert!(result.lines().filter(|l| l.trim_start().starts_with(": ")).count() >= 3);
}

#[test]
fn test_definition_list_with_paragraphs() {
    let options = ReflowOptions {
        line_length: 0, // No line length constraint
        break_on_sentences: true,
        preserve_breaks: false,
        sentence_per_line: true,
        sentence_pack: false,
        first_line_length: None,
        semantic_line_breaks: false,
        abbreviations: None,
        break_words: Vec::new(),
        length_mode: ReflowLengthMode::default(),
        attr_lists: false,
        myst_roles: false,
        require_sentence_capital: true,
        link_text_punctuation: Default::default(),
        max_list_continuation_indent: None,
        defined_references: None,
        dollar_math: Default::default(),
        atomic_spans: true,
        wrap_code_spans: true,
        break_link_text: false,
        sentence_double_space: false,
        length_exemptions: Default::default(),
        cjk_soft_break: Default::default(),
    };

    let content = "Regular paragraph. With multiple sentences.\n\nTerm\n: Definition.\n\nAnother paragraph.";
    let result = reflow_markdown(content, &options);

    // Paragraph should be reflowed (sentences on separate lines)
    assert!(result.contains("Regular paragraph."));
    assert!(result.contains("\nWith multiple sentences."));
    // Definition list should be preserved
    assert!(result.contains("Term\n: Definition."));
    // Another paragraph should be preserved (single sentence, stays as is)
    assert!(result.contains("Another paragraph."));
}

#[test]
fn test_definition_list_edge_cases() {
    let options = ReflowOptions::default();

    // Indented definition
    let content1 = "Term\n  : Indented definition";
    let result1 = reflow_markdown(content1, &options);
    assert!(result1.contains("\n  : Indented definition"));

    // Multiple spaces after colon
    let content2 = "Term\n:   Definition";
    let result2 = reflow_markdown(content2, &options);
    assert!(result2.contains("\n:   Definition"));

    // Tab after colon
    let content3 = "Term\n:\tDefinition";
    let result3 = reflow_markdown(content3, &options);
    assert!(result3.contains("\n:\tDefinition"));
}

// Tests for issue #150: Abbreviation detection bug
// https://github.com/rvben/rumdl/issues/150

#[test]
fn test_abbreviation_false_positives_word_boundary() {
    // Issue #150: Words ending in abbreviation letter sequences
    // should NOT be detected as abbreviations
    let options = ReflowOptions {
        line_length: 80,
        sentence_per_line: true,
        semantic_line_breaks: false,
        abbreviations: None,
        ..Default::default()
    };

    // False positives to prevent (word endings that look like abbreviations)
    let false_positive_cases = vec![
        ("Why doesn't `rumdl` like the word paradigms?", 1),
        ("There are many programs?", 1),
        ("We have multiple items?", 1),
        ("The systems?", 1),
        ("Complex regex?", 1),
        ("These teams!", 1),
        ("Multiple schemes.", 1), // ends with period but "schemes" != "Ms"
    ];

    for (input, expected_sentences) in false_positive_cases {
        let result = reflow_line(input, &options);
        assert_eq!(
            result.len(),
            expected_sentences,
            "Input '{input}' should be {expected_sentences} sentence(s), got {}: {:?}",
            result.len(),
            result
        );
    }
}

#[test]
fn test_abbreviation_period_vs_other_punctuation() {
    let options = ReflowOptions {
        line_length: 80,
        sentence_per_line: true,
        semantic_line_breaks: false,
        abbreviations: None,
        ..Default::default()
    };

    // Questions and exclamations are NOT abbreviations (only periods count)
    let not_abbreviations = vec![
        "Who is Dr?",  // ? means not abbreviation
        "See Mr!",     // ! means not abbreviation
        "What is Ms?", // ? means not abbreviation
    ];

    for input in not_abbreviations {
        let result = reflow_line(input, &options);
        assert_eq!(
            result.len(),
            1,
            "'{input}' should be 1 complete sentence (punctuation is not period)"
        );
    }

    // Only periods after abbreviations count
    let actual_abbreviations = vec![
        "See Dr. Smith today",   // Dr. is abbreviation
        "Use e.g. this example", // e.g. is abbreviation
        "Call Mr. Jones",        // Mr. is abbreviation
    ];

    for input in actual_abbreviations {
        let sentences = split_into_sentences(input, None, true, CjkSoftBreak::Space);
        assert_eq!(
            sentences.len(),
            1,
            "'{input}' should be 1 sentence (contains abbreviation with period)"
        );
    }
}

#[test]
fn test_abbreviation_true_positives() {
    // Actual abbreviations should still be detected correctly
    let text = "Talk to Dr. Smith. He is helpful. See also Mr. Jones.";
    let sentences = split_into_sentences(text, None, true, CjkSoftBreak::Space);

    // Should NOT split at "Dr." or "Mr."
    assert_eq!(sentences.len(), 3);
    assert!(sentences[0].contains("Dr. Smith"));
    assert!(sentences[2].contains("Mr. Jones"));
}

#[test]
fn test_issue_150_paradigms_with_question_mark() {
    // The actual issue: "paradigms?" should be a complete sentence
    let text = "Why doesn't `rumdl` like the word paradigms? Next sentence.";
    let sentences = split_into_sentences(text, None, true, CjkSoftBreak::Space);

    assert_eq!(sentences.len(), 2, "Should split at '?' (not an abbreviation)");
    assert!(sentences[0].ends_with("paradigms?"));
    assert_eq!(sentences[1], "Next sentence.");
}

#[test]
fn test_issue_150_exact_reproduction() {
    // Exact test case from issue #150
    let options = ReflowOptions {
        line_length: 0, // unlimited
        sentence_per_line: true,
        semantic_line_breaks: false,
        abbreviations: None,
        ..Default::default()
    };

    let input = "Why doesn't `rumdl` like the word paradigms?\nIf I remove the \"s\" from \"paradigms\", or if I replace \"paradigms\" with another word that ends in \"s\", this passes!";

    // This should complete without hanging (use reflow_markdown for multi-line input)
    let result = reflow_markdown(input, &options);

    // Should have 2 lines (one sentence per line)
    let lines: Vec<&str> = result.lines().collect();
    assert_eq!(lines.len(), 2, "Should have 2 sentences on separate lines");
    assert!(
        lines[0].contains("paradigms?"),
        "First line should contain 'paradigms?'"
    );
    assert!(lines[1].contains("passes!"), "Second line should contain 'passes!'");
}

#[test]
fn test_all_abbreviations_comprehensive() {
    // Property-based test: ALL built-in abbreviations should be detected
    // Built-in list: titles (Mr, Mrs, Ms, Dr, Prof, Sr, Jr) and Latin (i.e, e.g)
    let all_abbreviations = ["i.e", "e.g", "Mr", "Mrs", "Dr", "Ms", "Prof", "Sr", "Jr"];

    for abbr in all_abbreviations {
        // Test standalone abbreviation with period - should be 1 sentence
        let with_period = format!("{abbr}.");
        let sentences = split_into_sentences(&with_period, None, true, CjkSoftBreak::Space);
        assert_eq!(
            sentences.len(),
            1,
            "Should detect '{with_period}' as complete (ends with abbreviation)"
        );

        // Test abbreviation NOT splitting inline usage - should be 1 sentence
        // "word i.e. next" is ONE sentence because i.e. is an inline abbreviation
        let inline = format!("word {abbr}. next word");
        let sentences = split_into_sentences(&inline, None, true, CjkSoftBreak::Space);
        assert_eq!(
            sentences.len(),
            1,
            "'{inline}' should be 1 sentence (abbreviation doesn't end sentence)"
        );

        // Test abbreviation with content AFTER it that ends the sentence
        // "See Dr. Smith. He" should be 2 sentences - split happens after "Smith."
        let with_content = format!("See {abbr}. Name here. Next sentence.");
        let sentences = split_into_sentences(&with_content, None, true, CjkSoftBreak::Space);
        assert!(sentences.len() >= 2, "'{with_content}' should have multiple sentences");
    }
}

#[test]
fn test_abbreviation_case_forms() {
    // Mixed-case and lowercase forms are the abbreviation.
    for input in [
        "Talk to dr. Smith. Next sentence.",
        "Talk to Dr. Smith. Next sentence.",
        "Talk to dR. Smith. Next sentence.",
    ] {
        let sentences = split_into_sentences(input, None, true, CjkSoftBreak::Space);
        assert_eq!(sentences.len(), 2, "Case variation '{input}' should work correctly");
        assert!(sentences[0].contains("Smith"), "First sentence should include 'Smith'");
    }

    // A word in all capitals is an acronym, not the built-in abbreviation, so
    // the sentence ends there.
    let input = "Talk to DR. Smith. Next sentence.";
    let sentences = split_into_sentences(input, None, true, CjkSoftBreak::Space);
    assert_eq!(sentences.len(), 3, "{sentences:?}");
}

#[test]
fn test_abbreviation_at_eof() {
    // Sentences ending with abbreviation at end of file (no following sentence)
    // Single sentence ending with abbreviation
    let inputs = vec!["Talk to Dr.", "Use e.g.", "See Mr. Smith", "Prof. Jones", "It's vs."];

    for input in inputs {
        let sentences = split_into_sentences(input, None, true, CjkSoftBreak::Space);
        assert_eq!(
            sentences.len(),
            1,
            "'{input}' should be 1 sentence (ends with abbreviation at EOF)"
        );
    }
}

#[test]
fn test_abbreviation_followed_by_sentence() {
    // Abbreviation immediately followed by another sentence
    let text = "See Dr. Smith went home. Another sentence here.";
    let sentences = split_into_sentences(text, None, true, CjkSoftBreak::Space);

    assert_eq!(sentences.len(), 2, "Should detect 2 sentences");
    assert!(
        sentences[0].contains("Dr. Smith went home"),
        "First sentence should include 'Dr. Smith went home'"
    );
    assert_eq!(sentences[1], "Another sentence here.");
}

#[test]
fn test_multiple_consecutive_spaces_with_abbreviations() {
    // Multiple spaces shouldn't break abbreviation detection
    let text = "Talk  to  Dr.  Smith went home.";
    let sentences = split_into_sentences(text, None, true, CjkSoftBreak::Space);

    assert_eq!(sentences.len(), 1, "Should be 1 sentence despite multiple spaces");
}

#[test]
fn test_all_false_positive_word_endings() {
    // Property-based test: Common word endings that look like abbreviations
    // should NOT be detected as abbreviations
    let false_positive_words = vec![
        // Words ending in "ms"
        ("paradigms.", "ms"),
        ("programs.", "ms"),
        ("items.", "ms"),
        ("systems.", "ms"),
        ("teams.", "ms"),
        ("schemes.", "ms"),
        ("problems.", "ms"),
        ("algorithms.", "ms"),
        // Words ending in "vs"
        ("obviouslyvs.", "vs"), // contrived but tests the pattern
        // Words ending in "ex"
        ("complex.", "ex"),
        ("index.", "ex"),
        ("regex.", "ex"),
        ("vertex.", "ex"),
        ("cortex.", "ex"),
        // Words ending in "ie"
        ("cookie.", "ie"),
        ("movie.", "ie"),
        ("zombie.", "ie"),
        // Words ending in "eg"
        ("nutmeg.", "eg"),
        ("peg.", "eg"),
        // Words ending in "sr"
        ("usr.", "sr"), // like /usr/ directory
        // Words ending in "jr"
        ("mjr.", "jr"), // like major abbreviated differently
    ];

    for (word, _pattern) in false_positive_words {
        let text = format!("{word} Next sentence.");
        let sentences = split_into_sentences(&text, None, true, CjkSoftBreak::Space);
        assert_eq!(
            sentences.len(),
            2,
            "'{word}' should NOT be detected as abbreviation (should split into 2 sentences)"
        );
    }
}

#[test]
fn test_abbreviations_in_sentence_per_line_integration() {
    // Integration test: Test all abbreviations in sentence-per-line mode
    // This verifies the complete flow works correctly
    let options = ReflowOptions {
        line_length: 0, // unlimited
        sentence_per_line: true,
        semantic_line_breaks: false,
        abbreviations: None,
        ..Default::default()
    };

    // Test with multiple abbreviations in different contexts
    let content = r#"Talk to Dr. Smith about the research. The experiment uses e.g. neural networks. Meet Prof. Jones and Mr. Wilson tomorrow. This is important, i.e. very critical. Compare apples vs. oranges in the study. See also Sr. Developer position. Contact Jr. Analyst for details. Use etc. for additional items. Check ex. references in appendix. Define ie. for clarity. Consider eg. alternative approaches."#;

    // Should complete without hanging
    let result = reflow_markdown(content, &options);

    // Verify each sentence is on its own line
    let lines: Vec<&str> = result.lines().collect();

    // Should have 11 sentences (one per line)
    assert_eq!(lines.len(), 11, "Should have 11 sentences on separate lines");

    // Verify abbreviations are preserved in output
    assert!(result.contains("Dr. Smith"));
    assert!(result.contains("e.g. neural"));
    assert!(result.contains("Prof. Jones"));
    assert!(result.contains("Mr. Wilson"));
    assert!(result.contains("i.e. very"));
    assert!(result.contains("vs. oranges"));
    assert!(result.contains("Sr. Developer"));
    assert!(result.contains("Jr. Analyst"));
    assert!(result.contains("etc. for"));
    assert!(result.contains("ex. references"));
}

#[test]
fn test_abbreviations_inside_parentheses() {
    let options = ReflowOptions {
        line_length: 0,
        sentence_per_line: true,
        semantic_line_breaks: false,
        abbreviations: None,
        ..Default::default()
    };

    let input = "In addition, not all platforms (e.g. Wasm) are supported by `inventory`, which is used in the implementation of the feature.";
    let result = reflow_line(input, &options);
    assert_eq!(
        result.len(),
        1,
        "e.g. inside parentheses should not split sentence: {result:?}"
    );

    let input = "This marks code for the unlimited Python API (i.e. PyO3's `abi3` feature is not enabled).";
    let result = reflow_line(input, &options);
    assert_eq!(
        result.len(),
        1,
        "i.e. inside parentheses should not split sentence: {result:?}"
    );

    let input = "See the documentation [e.g. Chapter 5] for more details about this feature.";
    let result = reflow_line(input, &options);
    assert_eq!(
        result.len(),
        1,
        "e.g. inside brackets should not split sentence: {result:?}"
    );

    let input = "The doctor (Dr. Smith) performed the surgery successfully.";
    let result = reflow_line(input, &options);
    assert_eq!(
        result.len(),
        1,
        "Dr. inside parentheses should not split sentence: {result:?}"
    );

    let text = "Not all platforms (e.g. Wasm) are supported.";
    let sentences = split_into_sentences(text, None, true, CjkSoftBreak::Space);
    assert_eq!(
        sentences.len(),
        1,
        "split_into_sentences should not split at (e.g.: {sentences:?}"
    );
}

#[test]
fn test_issue_150_all_reported_variations() {
    // Test all variations mentioned in issue #150
    let options = ReflowOptions {
        line_length: 0,
        sentence_per_line: true,
        semantic_line_breaks: false,
        abbreviations: None,
        ..Default::default()
    };

    // Original case: "paradigms"
    let paradigms = "Why doesn't `rumdl` like the word paradigms?\nNext sentence.";
    let result = reflow_markdown(paradigms, &options);
    assert!(result.contains("paradigms?"), "Should handle 'paradigms'");

    // Mentioned variation: removing "s" from "paradigms" = "paradigm"
    let paradigm = "Why doesn't `rumdl` like the word paradigm?\nNext sentence.";
    let result = reflow_markdown(paradigm, &options);
    assert!(result.contains("paradigm?"), "Should handle 'paradigm'");

    // Mentioned variation: "another word that ends in 's'"
    let programs = "Why doesn't `rumdl` like programs?\nNext sentence.";
    let result = reflow_markdown(programs, &options);
    assert!(result.contains("programs?"), "Should handle 'programs'");

    let items = "Why doesn't `rumdl` like items?\nNext sentence.";
    let result = reflow_markdown(items, &options);
    assert!(result.contains("items?"), "Should handle 'items'");
}

#[test]
fn test_performance_no_hang_on_false_positives() {
    // Performance regression test: Ensure processing completes quickly
    // Previously these would hang indefinitely
    let options = ReflowOptions {
        line_length: 0,
        sentence_per_line: true,
        semantic_line_breaks: false,
        abbreviations: None,
        ..Default::default()
    };

    let test_cases = vec![
        "paradigms?",
        "programs!",
        "items.",
        "systems?",
        "teams!",
        "complex.",
        "regex?",
        "cookie.",
        "vertex!",
    ];

    for case in test_cases {
        let start = Instant::now();
        let _result = reflow_line(case, &options);
        let elapsed = start.elapsed();

        assert!(
            elapsed.as_millis() < 100,
            "'{case}' took {elapsed:?} (should be <100ms)"
        );
    }
}

// Tests for spacing preservation during reflow
// These test cases verify that punctuation stays attached to adjacent elements

#[test]
fn test_reflow_preserves_colon_after_code() {
    // Bug: `code`: was becoming `code` : (spurious space before colon)
    let options = ReflowOptions {
        line_length: 20,
        ..Default::default()
    };

    let input = "This has `code`: followed by text";
    let result = reflow_line(input, &options);
    let joined = result.join("\n");

    // Colon should stay attached to backtick
    assert!(
        joined.contains("`code`:"),
        "Colon should stay attached to code span, got: {joined:?}"
    );
    assert!(
        !joined.contains("`code` :"),
        "Should not have space before colon, got: {joined:?}"
    );
}

#[test]
fn test_reflow_preserves_comma_after_code() {
    // Bug: `a`, was becoming `a` , (spurious space before comma)
    let options = ReflowOptions {
        line_length: 30,
        ..Default::default()
    };

    let input = "List: `a`, `b`, `c`.";
    let result = reflow_line(input, &options);
    let joined = result.join("\n");

    // Commas should stay attached
    assert!(
        joined.contains("`a`,"),
        "Comma should stay attached to code span, got: {joined:?}"
    );
    assert!(
        !joined.contains("`a` ,"),
        "Should not have space before comma, got: {joined:?}"
    );
}

#[test]
fn test_reflow_preserves_closing_paren_after_code() {
    // Bug: `parens`) was becoming `parens` ) (spurious space before paren)
    let options = ReflowOptions {
        line_length: 40,
        ..Default::default()
    };

    let input = "And (`parens`) here";
    let result = reflow_line(input, &options);
    let joined = result.join("\n");

    // Closing paren should stay attached
    assert!(
        joined.contains("`parens`)"),
        "Closing paren should stay attached, got: {joined:?}"
    );
    assert!(
        !joined.contains("`parens` )"),
        "Should not have space before closing paren, got: {joined:?}"
    );
}

#[test]
fn test_reflow_no_space_after_opening_paren() {
    // Bug: (`Mr` was becoming ( `Mr` (spurious space after open paren)
    let options = ReflowOptions {
        line_length: 80,
        ..Default::default()
    };

    let input = "titles (`Mr`, `Mrs`, `Ms`)";
    let result = reflow_line(input, &options);
    let joined = result.join("\n");

    // No space after opening paren
    assert!(
        joined.contains("(`Mr`"),
        "No space after opening paren, got: {joined:?}"
    );
    assert!(
        !joined.contains("( `Mr`"),
        "Should not have space after opening paren, got: {joined:?}"
    );
}

#[test]
fn test_reflow_punctuation_never_starts_line() {
    // Bug: punctuation like comma could end up at start of new line
    let options = ReflowOptions {
        line_length: 10,
        ..Default::default()
    };

    let input = "List: `a`, `b`, `c`.";
    let result = reflow_line(input, &options);

    // No line should start with punctuation
    for line in &result {
        let trimmed = line.trim_start();
        assert!(!trimmed.starts_with(','), "Line should not start with comma: {line:?}");
        assert!(!trimmed.starts_with('.'), "Line should not start with period: {line:?}");
        assert!(
            !trimmed.starts_with(')'),
            "Line should not start with closing paren: {line:?}"
        );
    }
}

#[test]
fn test_reflow_complex_punctuation_case() {
    // Combined test case from original bug report
    let options = ReflowOptions {
        line_length: 200,
        ..Default::default()
    };

    let input = "- `abbreviations`: Custom abbreviations for sentence-per-line mode (optional). Periods are optional - both `\"Dr\"` and `\"Dr.\"` work the same. Custom abbreviations are added to the built-in defaults: titles (`Mr`, `Mrs`, `Ms`, `Dr`, `Prof`, `Sr`, `Jr`) and Latin (`i.e`, `e.g`).";
    let result = reflow_markdown(input, &options);

    // Verify no spurious spaces around punctuation
    assert!(
        !result.contains("` :"),
        "No space before colon after backtick: {result:?}"
    );
    assert!(
        !result.contains("` ,"),
        "No space before comma after backtick: {result:?}"
    );
    assert!(
        !result.contains("` )"),
        "No space before paren after backtick: {result:?}"
    );
    assert!(
        !result.contains("( `"),
        "No space after opening paren before backtick: {result:?}"
    );
}

/// Issue #170: Comprehensive tests for all 4 linked image variants
/// These patterns represent clickable image badges that must be treated as atomic units.
/// Breaking between `]` and `(` or `]` and `[` produces invalid markdown.
mod issue_170_nested_link_image {
    use super::*;

    // ============================================================
    // Pattern 1: Inline image in inline link - [![alt](img)](link)
    // ============================================================

    #[test]
    fn test_pattern1_inline_inline_simple() {
        let options = ReflowOptions {
            line_length: 80,
            ..Default::default()
        };

        let input = "[![Badge](https://img.shields.io/badge)](https://example.com) some text here";
        let result = reflow_markdown(input, &options);

        assert!(
            !result.contains("]\n(") && !result.contains("]\n["),
            "Linked image should not be broken: {result:?}"
        );
        assert!(
            result.contains("[![Badge](https://img.shields.io/badge)](https://example.com)"),
            "Full structure should be preserved: {result:?}"
        );
    }

    #[test]
    fn test_pattern1_inline_inline_long_url() {
        let options = ReflowOptions {
            line_length: 80,
            ..Default::default()
        };

        let input = "[![GitHub Actions](https://img.shields.io/github/actions/workflow/status/user/repo/release.yaml)](https://github.com/user/repo/actions) text";
        let result = reflow_markdown(input, &options);

        assert!(
            !result.contains("]\n(") && !result.contains("]\n["),
            "Long linked image should not be broken: {result:?}"
        );
    }

    #[test]
    fn test_pattern1_inline_inline_with_text() {
        let options = ReflowOptions {
            line_length: 80,
            ..Default::default()
        };

        let input = "prefix: [![Crates.io](https://img.shields.io/crates/v/mypackage)](https://crates.io/crates/mypackage) This is descriptive text that continues after";
        let result = reflow_markdown(input, &options);

        assert!(!result.contains("]\n("), "Badge should not be broken: {result:?}");
        assert!(
            result.contains(
                "[![Crates.io](https://img.shields.io/crates/v/mypackage)](https://crates.io/crates/mypackage)"
            ),
            "Full badge structure should be preserved: {result:?}"
        );
    }

    #[test]
    fn test_pattern1_multiple_badges() {
        let options = ReflowOptions {
            line_length: 80,
            ..Default::default()
        };

        let input = "[![B1](https://img1.io)](https://l1.com) [![B2](https://img2.io)](https://l2.com) [![B3](https://img3.io)](https://l3.com)";
        let result = reflow_markdown(input, &options);

        assert!(
            !result.contains("]\n("),
            "Badge structures should not be broken: {result:?}"
        );
    }

    // ============================================================
    // Pattern 2: Reference image in inline link - [![alt][ref]](link)
    // ============================================================

    #[test]
    fn test_pattern2_ref_inline_simple() {
        let options = ReflowOptions {
            line_length: 80,
            ..Default::default()
        };

        let input = "[![Badge][badge-img]](https://example.com) some text here that might wrap";
        let result = reflow_markdown(input, &options);

        assert!(
            !result.contains("]\n(") && !result.contains("]\n["),
            "Linked image with ref should not be broken: {result:?}"
        );
        assert!(
            result.contains("[![Badge][badge-img]](https://example.com)"),
            "Full structure should be preserved: {result:?}"
        );
    }

    #[test]
    fn test_pattern2_ref_inline_long() {
        let options = ReflowOptions {
            line_length: 80,
            ..Default::default()
        };

        let input = "[![GitHub Actions Status][github-actions-badge]](https://github.com/user/repo/actions/workflows/ci.yml) text after";
        let result = reflow_markdown(input, &options);

        assert!(
            !result.contains("]\n(") && !result.contains("]\n["),
            "Long ref-inline linked image should not be broken: {result:?}"
        );
    }

    // ============================================================
    // Pattern 3: Inline image in reference link - [![alt](img)][ref]
    // ============================================================

    #[test]
    fn test_pattern3_inline_ref_simple() {
        let options = ReflowOptions {
            line_length: 80,
            ..Default::default()
        };

        let input = "[![Badge](https://img.shields.io/badge)][link-ref] some text here to wrap";
        let result = reflow_markdown(input, &options);

        assert!(
            !result.contains("]\n(") && !result.contains("]\n["),
            "Linked image with ref link should not be broken: {result:?}"
        );
        assert!(
            result.contains("[![Badge](https://img.shields.io/badge)][link-ref]"),
            "Full structure should be preserved: {result:?}"
        );
    }

    #[test]
    fn test_pattern3_inline_ref_long() {
        let options = ReflowOptions {
            line_length: 80,
            ..Default::default()
        };

        let input = "[![Build Status](https://github.com/user/repo/actions/workflows/ci.yml/badge.svg)][ci-link] text";
        let result = reflow_markdown(input, &options);

        assert!(
            !result.contains("]\n(") && !result.contains("]\n["),
            "Long inline-ref linked image should not be broken: {result:?}"
        );
    }

    // ============================================================
    // Pattern 4: Reference image in reference link - [![alt][ref]][ref]
    // ============================================================

    #[test]
    fn test_pattern4_ref_ref_simple() {
        let options = ReflowOptions {
            line_length: 80,
            ..Default::default()
        };

        let input = "[![Badge][badge-img]][badge-link] some text here that might need to wrap";
        let result = reflow_markdown(input, &options);

        assert!(
            !result.contains("]\n(") && !result.contains("]\n["),
            "Double-ref linked image should not be broken: {result:?}"
        );
        assert!(
            result.contains("[![Badge][badge-img]][badge-link]"),
            "Full structure should be preserved: {result:?}"
        );
    }

    #[test]
    fn test_pattern4_ref_ref_long() {
        let options = ReflowOptions {
            line_length: 80,
            ..Default::default()
        };

        let input = "[![GitHub Actions Badge][github-actions-img]][github-actions-link] text after the badge";
        let result = reflow_markdown(input, &options);

        assert!(
            !result.contains("]\n(") && !result.contains("]\n["),
            "Long double-ref linked image should not be broken: {result:?}"
        );
    }

    // ============================================================
    // Edge cases
    // ============================================================

    #[test]
    fn test_url_with_parentheses() {
        let options = ReflowOptions {
            line_length: 80,
            ..Default::default()
        };

        let input = "[![Wiki](https://img.io/badge)](https://en.wikipedia.org/wiki/Rust_(language)) text";
        let result = reflow_markdown(input, &options);

        assert!(
            !result.contains("]\n("),
            "URL with parentheses should not break badge: {result:?}"
        );
    }

    #[test]
    fn test_empty_alt_text() {
        let options = ReflowOptions {
            line_length: 80,
            ..Default::default()
        };

        let input = "[![](https://img.shields.io/badge)](https://example.com) text after";
        let result = reflow_markdown(input, &options);

        assert!(
            !result.contains("]\n("),
            "Empty alt text badge should not be broken: {result:?}"
        );
    }

    #[test]
    fn test_special_chars_in_alt() {
        let options = ReflowOptions {
            line_length: 80,
            ..Default::default()
        };

        let input = "[![Build: passing!](https://img.io/badge)](https://example.com) text";
        let result = reflow_markdown(input, &options);

        assert!(
            !result.contains("]\n("),
            "Special chars in alt should not break badge: {result:?}"
        );
    }

    #[test]
    fn test_mixed_patterns_on_line() {
        let options = ReflowOptions {
            line_length: 120,
            ..Default::default()
        };

        // Mix of pattern 1 and pattern 3
        let input = "[![A](https://img1.io)](https://l1.com) [![B](https://img2.io)][ref] more text here";
        let result = reflow_markdown(input, &options);

        assert!(
            !result.contains("]\n(") && !result.contains("]\n["),
            "Mixed patterns should all be preserved: {result:?}"
        );
    }

    // Issue #249: Hugo shortcodes should be preserved as atomic elements
    #[test]
    fn test_hugo_shortcode_preserved() {
        let options = ReflowOptions {
            line_length: 80,
            sentence_per_line: true,
            ..Default::default()
        };

        // Simple Hugo shortcode with periods in attributes
        let input = r#"{{< figure src="image.png" alt="Description. More text." >}}"#;
        let result = reflow_markdown(input, &options);

        // Shortcode should not be broken at the period
        assert!(
            result.contains(r#"{{< figure src="image.png" alt="Description. More text." >}}"#),
            "Hugo shortcode should be preserved as atomic unit: {result:?}"
        );
    }

    #[test]
    fn test_hugo_percent_shortcode_preserved() {
        let options = ReflowOptions {
            line_length: 80,
            sentence_per_line: true,
            ..Default::default()
        };

        // Hugo template shortcode with {{% %}} delimiters
        let input = r#"{{% notice tip %}}This is a tip. It has periods.{{% /notice %}}"#;
        let result = reflow_markdown(input, &options);

        // Content should be preserved without splitting on periods
        assert!(
            result.contains(r#"{{% notice tip %}}"#),
            "Hugo template shortcode should be preserved: {result:?}"
        );
    }

    #[test]
    fn test_hugo_shortcode_no_duplication() {
        // Issue #249: Content was doubling each time rumdl was run
        let options = ReflowOptions {
            line_length: 80,
            sentence_per_line: true,
            ..Default::default()
        };

        let input = r#"{{< figure src="images/test.png" alt="Grid of three rows. Each comparing." >}}"#;

        // Run reflow twice
        let result1 = reflow_markdown(input, &options);
        let result2 = reflow_markdown(&result1, &options);

        // Content should be idempotent (same size after multiple runs)
        assert_eq!(
            result1.len(),
            result2.len(),
            "Hugo shortcode reflow should be idempotent. Got: first={}, second={}",
            result1.len(),
            result2.len()
        );

        // Content should not duplicate
        let original_shortcode_count = input.matches("{{<").count();
        let result_shortcode_count = result2.matches("{{<").count();
        assert_eq!(
            original_shortcode_count, result_shortcode_count,
            "Number of shortcodes should not change: original={original_shortcode_count}, result={result_shortcode_count}"
        );
    }

    #[test]
    fn test_hugo_shortcode_multiline() {
        let options = ReflowOptions {
            line_length: 80,
            sentence_per_line: true,
            ..Default::default()
        };

        // Multi-line Hugo shortcode content (collapsed to single line for testing)
        let input =
            r#"{{< figure src="test.png" alt="Line one. Line two. Line three." caption="A caption. With periods." >}}"#;
        let result = reflow_markdown(input, &options);

        // The shortcode should remain intact
        assert!(
            result.contains("{{<") && result.contains(">}}"),
            "Hugo shortcode delimiters should be preserved: {result:?}"
        );

        // Should not duplicate content
        assert_eq!(
            result.matches("test.png").count(),
            1,
            "Image path should appear exactly once: {result:?}"
        );
    }

    #[test]
    fn test_hugo_shortcode_with_text_before_after() {
        let options = ReflowOptions {
            line_length: 80,
            sentence_per_line: true,
            ..Default::default()
        };

        let input = r#"Some text before. {{< shortcode param="value. with period." >}} And text after."#;
        let result = reflow_markdown(input, &options);

        // The shortcode should be preserved
        assert!(
            result.contains(r#"{{< shortcode param="value. with period." >}}"#),
            "Shortcode should be preserved: {result:?}"
        );
    }
}

/// Sentence reflow inside emphasis (bold, italic, strikethrough).
///
/// A multi-sentence emphasized span splits at its sentence boundaries like any
/// other text. The span itself is left alone: a line break inside emphasis is
/// whitespace, so the markers stay where the author put them and the rendered
/// output is unchanged. Reflow moves line breaks and nothing else.
mod issue_251_emphasis_continuation {
    use super::*;

    // ============================================================
    // Part 1: Underscore emphasis parsing
    // ============================================================

    #[test]
    fn test_underscore_italic_parsing() {
        let options = ReflowOptions {
            line_length: 80,
            ..Default::default()
        };

        let input = "This has _italic text_ in it";
        let result = reflow_markdown(input, &options);

        // Underscore italic should be preserved
        assert!(
            result.contains("_italic text_"),
            "Underscore italic should be preserved: {result:?}"
        );
    }

    #[test]
    fn test_underscore_bold_parsing() {
        let options = ReflowOptions {
            line_length: 80,
            ..Default::default()
        };

        let input = "This has __bold text__ in it";
        let result = reflow_markdown(input, &options);

        // Underscore bold should be preserved
        assert!(
            result.contains("__bold text__"),
            "Underscore bold should be preserved: {result:?}"
        );
    }

    #[test]
    fn test_mixed_emphasis_markers() {
        let options = ReflowOptions {
            line_length: 80,
            ..Default::default()
        };

        let input = "Text with *asterisk italic* and _underscore italic_ mixed";
        let result = reflow_markdown(input, &options);

        assert!(
            result.contains("*asterisk italic*"),
            "Asterisk italic preserved: {result:?}"
        );
        assert!(
            result.contains("_underscore italic_"),
            "Underscore italic preserved: {result:?}"
        );
    }

    // ============================================================
    // Part 2: Emphasis continuation across sentence splits
    // ============================================================

    #[test]
    fn test_asterisk_italic_sentence_continuation() {
        let options = ReflowOptions {
            line_length: 0,
            sentence_per_line: true,
            ..Default::default()
        };

        let input = "*Sentence one. Sentence two. Sentence three.*";
        let result = reflow_line(input, &options);

        assert_eq!(
            result,
            vec!["*Sentence one.", "Sentence two.", "Sentence three.*"],
            "Should split at sentence boundaries and leave the span intact"
        );
        assert_whitespace_only(input, &result);
    }

    #[test]
    fn test_underscore_italic_sentence_continuation() {
        let options = ReflowOptions {
            line_length: 0,
            sentence_per_line: true,
            ..Default::default()
        };

        let input = "_Sentence one. Sentence two. Sentence three._";
        let result = reflow_line(input, &options);

        assert_eq!(
            result,
            vec!["_Sentence one.", "Sentence two.", "Sentence three._"],
            "Should split at sentence boundaries and leave the span intact"
        );
        assert_whitespace_only(input, &result);
    }

    #[test]
    fn test_bold_sentence_continuation() {
        let options = ReflowOptions {
            line_length: 0,
            sentence_per_line: true,
            ..Default::default()
        };

        let input = "**Sentence one. Sentence two.**";
        let result = reflow_line(input, &options);

        assert_eq!(
            result,
            vec!["**Sentence one.", "Sentence two.**"],
            "Should split at the sentence boundary and leave the span intact"
        );
        assert_whitespace_only(input, &result);
    }

    #[test]
    fn test_underscore_bold_sentence_continuation() {
        let options = ReflowOptions {
            line_length: 0,
            sentence_per_line: true,
            ..Default::default()
        };

        let input = "__Sentence one. Sentence two.__";
        let result = reflow_line(input, &options);

        assert_eq!(
            result,
            vec!["__Sentence one.", "Sentence two.__"],
            "Should split at the sentence boundary and leave the span intact"
        );
        assert_whitespace_only(input, &result);
    }

    // ============================================================
    // Part 3: Issue #251 exact reproduction - quoted citations
    // ============================================================

    #[test]
    fn test_issue_251_quoted_citation() {
        let options = ReflowOptions {
            line_length: 0,
            sentence_per_line: true,
            ..Default::default()
        };

        // A quoted, emphasized citation spanning three sentences
        let input = r#"He said, _"There is this whole spectrum of crazy futures. But the one that I feel we're almost guaranteed to get. It's the same either way"_ [^ref]."#;
        let result = reflow_markdown(input, &options);

        let lines: Vec<String> = result.lines().map(str::to_string).collect();

        assert_eq!(
            lines,
            vec![
                r#"He said, _"There is this whole spectrum of crazy futures."#,
                "But the one that I feel we're almost guaranteed to get.",
                r#"It's the same either way"_ [^ref]."#,
            ],
            "Each sentence gets its own line; the emphasis opens once and closes once"
        );
        assert_whitespace_only(input, &lines);
    }

    #[test]
    fn test_issue_251_simplified() {
        let options = ReflowOptions {
            line_length: 0,
            sentence_per_line: true,
            ..Default::default()
        };

        // A quoted, emphasized pair of sentences
        let input = r#"_"First sentence. Second sentence."_"#;
        let result = reflow_line(input, &options);

        assert_eq!(
            result,
            vec![r#"_"First sentence."#, r#"Second sentence."_"#],
            "The quote and the emphasis each open once and close once"
        );
        assert_whitespace_only(input, &result);
    }

    // ============================================================
    // Part 4: Edge cases
    // ============================================================

    #[test]
    fn test_emphasis_with_trailing_text() {
        let options = ReflowOptions {
            line_length: 0,
            sentence_per_line: true,
            ..Default::default()
        };

        // Emphasis followed by non-emphasized text
        let input = "Intro: *Sentence one. Sentence two.* And then more text.";
        let result = reflow_markdown(input, &options);

        let lines: Vec<&str> = result.lines().collect();

        // The non-emphasized text should be on its own line
        assert!(
            lines.iter().any(|l| l.contains("And then more text")),
            "Non-emphasized text should be preserved: {result:?}"
        );
    }

    #[test]
    fn test_emphasis_single_sentence_no_change() {
        let options = ReflowOptions {
            line_length: 0,
            sentence_per_line: true,
            ..Default::default()
        };

        // Single sentence - should not be modified
        let input = "*Just one sentence here.*";
        let result = reflow_line(input, &options);

        assert_eq!(result.len(), 1, "Single sentence should stay one line");
        assert_eq!(result[0], "*Just one sentence here.*");
    }

    #[test]
    fn test_emphasis_with_abbreviations() {
        let options = ReflowOptions {
            line_length: 0,
            sentence_per_line: true,
            ..Default::default()
        };

        // Abbreviations should not trigger false sentence splits
        let input = "*Talk to Dr. Smith about the results. Then report back.*";
        let result = reflow_line(input, &options);

        // Should be 2 sentences (split after "results." not after "Dr.")
        assert_eq!(result.len(), 2, "Should have 2 lines: {result:?}");
        assert!(
            result[0].contains("Dr. Smith"),
            "First sentence should contain Dr. Smith"
        );
    }

    #[test]
    fn test_nested_emphasis_sentence_split() {
        let options = ReflowOptions {
            line_length: 0,
            sentence_per_line: true,
            ..Default::default()
        };

        // Bold text containing two sentences
        let input = "**First bold sentence. Second bold sentence.**";
        let result = reflow_line(input, &options);

        assert_eq!(result, vec!["**First bold sentence.", "Second bold sentence.**"]);
        assert_whitespace_only(input, &result);
    }

    #[test]
    fn test_emphasis_idempotence() {
        let options = ReflowOptions {
            line_length: 0,
            sentence_per_line: true,
            ..Default::default()
        };

        // Running reflow twice should produce the same result
        let input = "*Sentence one. Sentence two.*";

        let result1 = reflow_markdown(input, &options);
        let result2 = reflow_markdown(&result1, &options);

        assert_eq!(
            result1, result2,
            "Reflow should be idempotent.\nFirst: {result1:?}\nSecond: {result2:?}"
        );
    }

    #[test]
    fn test_multiple_emphasis_spans_on_line() {
        let options = ReflowOptions {
            line_length: 0,
            sentence_per_line: true,
            ..Default::default()
        };

        // Multiple separate emphasis spans
        let input = "*First italic.* Normal text. *Second italic.*";
        let result = reflow_markdown(input, &options);

        let lines: Vec<&str> = result.lines().collect();

        // Should have 3 sentences on 3 lines
        assert_eq!(lines.len(), 3, "Should have 3 lines: {result:?}");
        assert!(lines[0].contains("*First italic.*"));
        assert!(lines[1].contains("Normal text."));
        assert!(lines[2].contains("*Second italic.*"));
    }

    // ============================================================
    // Part 5: Marker type preservation
    // ============================================================

    #[test]
    fn test_marker_type_preserved_asterisk() {
        let options = ReflowOptions {
            line_length: 0,
            sentence_per_line: true,
            ..Default::default()
        };

        let input = "*Sentence one. Sentence two.*";
        let result = reflow_line(input, &options);

        // The author's asterisks survive verbatim; none are rewritten or added
        assert_eq!(result, vec!["*Sentence one.", "Sentence two.*"]);
        assert_whitespace_only(input, &result);
        for line in &result {
            assert!(
                !line.contains('_'),
                "Asterisk emphasis should not become underscore: {line:?}"
            );
        }
    }

    #[test]
    fn test_marker_type_preserved_underscore() {
        let options = ReflowOptions {
            line_length: 0,
            sentence_per_line: true,
            ..Default::default()
        };

        let input = "_Sentence one. Sentence two._";
        let result = reflow_line(input, &options);

        // The author's underscores survive verbatim; none are rewritten or added
        assert_eq!(result, vec!["_Sentence one.", "Sentence two._"]);
        assert_whitespace_only(input, &result);
        for line in &result {
            assert!(
                !line.contains('*'),
                "Underscore emphasis should not become asterisk: {line:?}"
            );
        }
    }

    // ============================================================
    // Part 6: Nested emphasis parsing
    // ============================================================

    #[test]
    fn test_nested_italic_containing_bold_asterisk() {
        let options = ReflowOptions {
            line_length: 0,
            sentence_per_line: true,
            ..Default::default()
        };

        // Italic with bold inside: *text **bold** more*
        let input = "*Sentence one. **Bold sentence.** Sentence three.*";
        let result = reflow_line(input, &options);

        // Should parse as a single italic element containing "Sentence one. **Bold sentence.** Sentence three."
        // Each sentence should get italic markers
        assert!(
            result.len() >= 2,
            "Should have at least 2 lines (bold is inside italic): {result:?}"
        );

        // First sentence should have italic marker
        assert!(result[0].starts_with('*'), "First line should start with *: {result:?}");

        // The bold content should be preserved somewhere in the output
        let all_text = result.join("\n");
        assert!(
            all_text.contains("**Bold sentence.**") || all_text.contains("**"),
            "Bold markers should be preserved: {result:?}"
        );
    }

    #[test]
    fn test_nested_italic_containing_bold_underscore() {
        let options = ReflowOptions {
            line_length: 0,
            sentence_per_line: true,
            ..Default::default()
        };

        // Underscore italic with underscore bold inside
        let input = "_Sentence one. __Bold sentence.__ Sentence three._";
        let result = reflow_line(input, &options);

        assert!(result.len() >= 2, "Should have at least 2 lines: {result:?}");

        // First line should use underscore markers
        assert!(result[0].starts_with('_'), "First line should start with _: {result:?}");
    }

    #[test]
    fn test_mixed_nested_emphasis() {
        let options = ReflowOptions {
            line_length: 0,
            sentence_per_line: true,
            ..Default::default()
        };

        // Asterisk italic with underscore bold inside (valid but unusual)
        let input = "*Text with __bold__ inside.*";
        let result = reflow_line(input, &options);

        assert_eq!(result.len(), 1, "Single sentence should be one line: {result:?}");
        assert!(
            result[0].contains("__bold__"),
            "Nested bold should be preserved: {result:?}"
        );
    }

    #[test]
    fn test_double_asterisk_not_confused_with_single() {
        let options = ReflowOptions {
            line_length: 0,
            sentence_per_line: false,
            ..Default::default()
        };

        // **bold** should be parsed as bold, not italic + something
        let input = "Text with **bold** content.";
        let result = reflow_line(input, &options);

        assert_eq!(result.len(), 1, "Should be single line");
        assert!(result[0].contains("**bold**"), "Bold should be preserved: {result:?}");
    }

    #[test]
    fn test_adjacent_emphasis_markers() {
        let options = ReflowOptions {
            line_length: 0,
            sentence_per_line: false,
            ..Default::default()
        };

        // Multiple adjacent emphasis: *italic* followed by **bold**
        let input = "Here is *italic* and **bold** text.";
        let result = reflow_line(input, &options);

        assert_eq!(result.len(), 1);
        assert!(
            result[0].contains("*italic*") && result[0].contains("**bold**"),
            "Both emphasis should be preserved: {result:?}"
        );
    }

    // ============================================================
    // Part 7: Sentence boundary detection with emphasis
    // ============================================================

    #[test]
    fn test_sentence_boundary_after_emphasis() {
        let options = ReflowOptions {
            line_length: 0,
            sentence_per_line: true,
            ..Default::default()
        };

        // Sentence ends inside emphasis, next sentence is plain text
        let input = "Normal text. *Italic sentence.* Another sentence.";
        let result = reflow_line(input, &options);

        assert_eq!(result.len(), 3, "Should have 3 sentences: {result:?}");
        assert_eq!(result[0], "Normal text.");
        assert_eq!(result[1], "*Italic sentence.*");
        assert_eq!(result[2], "Another sentence.");
    }

    #[test]
    fn test_sentence_boundary_before_emphasis() {
        let options = ReflowOptions {
            line_length: 0,
            sentence_per_line: true,
            ..Default::default()
        };

        // Sentence ends in plain text, next sentence starts with emphasis
        let input = "Plain sentence. *Italic sentence.* More text.";
        let result = reflow_line(input, &options);

        assert_eq!(result.len(), 3, "Should have 3 sentences: {result:?}");
        assert_eq!(result[0], "Plain sentence.");
        assert_eq!(result[1], "*Italic sentence.*");
        assert_eq!(result[2], "More text.");
    }

    #[test]
    fn test_sentence_boundary_bold_emphasis() {
        let options = ReflowOptions {
            line_length: 0,
            sentence_per_line: true,
            ..Default::default()
        };

        // Sentence with bold emphasis
        let input = "Before. **Bold sentence.** After.";
        let result = reflow_line(input, &options);

        assert_eq!(result.len(), 3, "Should have 3 sentences: {result:?}");
        assert_eq!(result[0], "Before.");
        assert_eq!(result[1], "**Bold sentence.**");
        assert_eq!(result[2], "After.");
    }

    #[test]
    fn test_sentence_boundary_underscore_emphasis() {
        let options = ReflowOptions {
            line_length: 0,
            sentence_per_line: true,
            ..Default::default()
        };

        // Sentence with underscore emphasis
        let input = "Before. _Underscore sentence._ After.";
        let result = reflow_line(input, &options);

        assert_eq!(result.len(), 3, "Should have 3 sentences: {result:?}");
        assert_eq!(result[0], "Before.");
        assert_eq!(result[1], "_Underscore sentence._");
        assert_eq!(result[2], "After.");
    }

    #[test]
    fn test_sentence_boundary_underscore_bold() {
        let options = ReflowOptions {
            line_length: 0,
            sentence_per_line: true,
            ..Default::default()
        };

        // Sentence with underscore bold
        let input = "Before. __Bold sentence.__ After.";
        let result = reflow_line(input, &options);

        assert_eq!(result.len(), 3, "Should have 3 sentences: {result:?}");
        assert_eq!(result[0], "Before.");
        assert_eq!(result[1], "__Bold sentence.__");
        assert_eq!(result[2], "After.");
    }

    #[test]
    fn test_sentence_boundary_exclamation() {
        let options = ReflowOptions {
            line_length: 0,
            sentence_per_line: true,
            ..Default::default()
        };

        // Sentences ending with exclamation inside emphasis
        let input = "Normal! *Excited!* More.";
        let result = reflow_line(input, &options);

        assert_eq!(result.len(), 3, "Should have 3 sentences: {result:?}");
        assert_eq!(result[0], "Normal!");
        assert_eq!(result[1], "*Excited!*");
        assert_eq!(result[2], "More.");
    }

    #[test]
    fn test_sentence_boundary_question() {
        let options = ReflowOptions {
            line_length: 0,
            sentence_per_line: true,
            ..Default::default()
        };

        // Sentences ending with question mark inside emphasis
        let input = "Really? *Is it?* Yes.";
        let result = reflow_line(input, &options);

        assert_eq!(result.len(), 3, "Should have 3 sentences: {result:?}");
        assert_eq!(result[0], "Really?");
        assert_eq!(result[1], "*Is it?*");
        assert_eq!(result[2], "Yes.");
    }

    // ============================================================
    // Part 8: CJK (Chinese/Japanese/Korean) punctuation
    // ============================================================

    #[test]
    fn test_cjk_chinese_ideographic_full_stop() {
        let options = ReflowOptions {
            line_length: 0,
            sentence_per_line: true,
            cjk_soft_break: CjkSoftBreak::Join,
            ..Default::default()
        };

        // Chinese text with ideographic full stop (。)
        let input = "这是第一句。这是第二句。";
        let result = reflow_line(input, &options);

        assert_eq!(result.len(), 2, "Should have 2 sentences: {result:?}");
        assert_eq!(result[0], "这是第一句。");
        assert_eq!(result[1], "这是第二句。");
    }

    #[test]
    fn semantic_merge_of_a_short_line_adds_no_space_between_cjk_characters() {
        let options = |cjk_soft_break| ReflowOptions {
            line_length: 40,
            semantic_line_breaks: true,
            cjk_soft_break,
            ..Default::default()
        };
        let address = "https://example.com/docs/available-options";
        for (start, cjk, expected) in [
            (
                "Available choices of options 甲、乙",
                CjkSoftBreak::Join,
                "Available choices of options 甲、乙",
            ),
            (
                "Available choices (v1 only) 甲、乙",
                CjkSoftBreak::Join,
                "Available choices (v1 only) 甲、乙",
            ),
            // The author's own space stays.
            (
                "Available choices of options 甲、 乙",
                CjkSoftBreak::Join,
                "Available choices of options 甲、 乙",
            ),
            (
                "Available choices of options 甲, b",
                CjkSoftBreak::Join,
                "Available choices of options 甲, b",
            ),
            (
                "Available choices of options 甲、 乙",
                CjkSoftBreak::Space,
                "Available choices of options 甲、 乙",
            ),
        ] {
            let lines = reflow_line(&format!("{start} {address}"), &options(cjk));
            assert_eq!(
                join_as_rendered(&lines, cjk),
                format!("{expected} {address}"),
                "{lines:?}"
            );
        }
    }

    #[test]
    fn semantic_merge_keeps_the_space_between_cjk_characters_in_a_code_span() {
        let options = ReflowOptions {
            line_length: 20,
            semantic_line_breaks: true,
            atomic_spans: false,
            cjk_soft_break: CjkSoftBreak::Join,
            ..Default::default()
        };
        assert_eq!(
            reflow_line("Use `abcdefghijklmn甲 乙`", &options),
            // With its space, the span is one column too wide to join again.
            ["Use", "`abcdefghijklmn甲", "乙`"]
        );
    }

    /// The text the lines render as, given how the renderer treats a soft break.
    fn join_as_rendered(lines: &[String], cjk: CjkSoftBreak) -> String {
        let is_cjk = |c: char| "甲乙、".contains(c);
        lines.iter().fold(String::new(), |mut text, line| {
            let joins = cjk == CjkSoftBreak::Join && text.ends_with(is_cjk) && line.starts_with(is_cjk);
            if !text.is_empty() && !joins {
                text.push(' ');
            }
            text + line
        })
    }

    #[test]
    fn test_cjk_fullwidth_exclamation() {
        let options = ReflowOptions {
            line_length: 0,
            sentence_per_line: true,
            cjk_soft_break: CjkSoftBreak::Join,
            ..Default::default()
        };

        // Chinese text with fullwidth exclamation mark (！)
        let input = "太棒了！继续努力！";
        let result = reflow_line(input, &options);

        assert_eq!(result.len(), 2, "Should have 2 sentences: {result:?}");
        assert_eq!(result[0], "太棒了！");
        assert_eq!(result[1], "继续努力！");
    }

    #[test]
    fn test_cjk_fullwidth_question() {
        let options = ReflowOptions {
            line_length: 0,
            sentence_per_line: true,
            cjk_soft_break: CjkSoftBreak::Join,
            ..Default::default()
        };

        // Chinese text with fullwidth question mark (？)
        let input = "你好吗？我很好。";
        let result = reflow_line(input, &options);

        assert_eq!(result.len(), 2, "Should have 2 sentences: {result:?}");
        assert_eq!(result[0], "你好吗？");
        assert_eq!(result[1], "我很好。");
    }

    #[test]
    fn test_cjk_japanese_mixed() {
        let options = ReflowOptions {
            line_length: 0,
            sentence_per_line: true,
            cjk_soft_break: CjkSoftBreak::Join,
            ..Default::default()
        };

        // Japanese text with hiragana and kanji
        let input = "これは日本語です。もう一文。";
        let result = reflow_line(input, &options);

        assert_eq!(result.len(), 2, "Should have 2 sentences: {result:?}");
        assert_eq!(result[0], "これは日本語です。");
        assert_eq!(result[1], "もう一文。");
    }

    #[test]
    fn test_mixed_cjk_and_english() {
        let options = ReflowOptions {
            line_length: 0,
            sentence_per_line: true,
            ..Default::default()
        };

        // Mixed Chinese and English. A break written in next to a Latin letter
        // renders as a space under either setting, so only the one between the
        // two CJK sentences is taken, and only where it is dropped.
        let input = "Hello。你好。World.";
        assert_eq!(reflow_line(input, &options), vec![input]);

        let joined = ReflowOptions {
            cjk_soft_break: CjkSoftBreak::Join,
            ..options
        };
        assert_eq!(reflow_line(input, &joined), vec!["Hello。", "你好。World."]);
    }

    #[test]
    fn test_cjk_with_emphasis() {
        let options = ReflowOptions {
            line_length: 0,
            sentence_per_line: true,
            ..Default::default()
        };

        // Chinese text with emphasis markers. The typed space is where the
        // first break goes; with none, a break in front of `*` would render as
        // a space, so the first two sentences share a line.
        let result = reflow_line("普通文字。 *强调文字。* 更多文字。", &options);
        assert_eq!(result, vec!["普通文字。", "*强调文字。*", "更多文字。"]);

        let result = reflow_line("普通文字。*强调文字。* 更多文字。", &options);
        assert_eq!(result, vec!["普通文字。*强调文字。*", "更多文字。"]);
    }

    // ============================================================
    // Part 9: Edge cases and stress tests
    // ============================================================

    #[test]
    fn test_url_inside_emphasis() {
        let options = ReflowOptions {
            line_length: 0,
            sentence_per_line: true,
            ..Default::default()
        };

        // URL inside emphasis should be preserved
        let input = "Check *https://example.com* for details. More text.";
        let result = reflow_line(input, &options);

        // URL should stay intact
        assert!(
            result[0].contains("https://example.com"),
            "URL should be preserved: {result:?}"
        );
    }

    #[test]
    fn test_code_span_inside_emphasis() {
        let options = ReflowOptions {
            line_length: 0,
            sentence_per_line: false,
            ..Default::default()
        };

        // Code span inside emphasis
        let input = "Use *the `code` function* to process.";
        let result = reflow_line(input, &options);

        assert_eq!(result.len(), 1);
        assert!(
            result[0].contains("`code`"),
            "Code span should be preserved: {result:?}"
        );
    }

    #[test]
    fn test_link_inside_emphasis() {
        let options = ReflowOptions {
            line_length: 0,
            sentence_per_line: false,
            ..Default::default()
        };

        // Link inside emphasis
        let input = "See *[the link](https://example.com)* for info.";
        let result = reflow_line(input, &options);

        assert_eq!(result.len(), 1);
        assert!(result[0].contains("[the link]"), "Link should be preserved: {result:?}");
    }

    #[test]
    fn test_very_long_emphasis_text() {
        let options = ReflowOptions {
            line_length: 0,
            sentence_per_line: true,
            ..Default::default()
        };

        // Very long emphasized text with multiple sentences
        // Note: Must NOT have trailing space before closing *, or CommonMark won't
        // recognize it as a right-flanking delimiter
        let long_sentence = "This is a sentence. ".repeat(49) + "This is a sentence.";
        let input = format!("*{long_sentence}*");
        let result = reflow_line(&input, &options);

        // Should split into 50 sentences, with the single span still opening on
        // the first line and closing on the last
        assert_eq!(result.len(), 50, "Should have 50 sentences");
        assert_eq!(result[0], "*This is a sentence.");
        assert_eq!(result[49], "This is a sentence.*");
        for line in &result[1..49] {
            assert_eq!(line, "This is a sentence.", "Interior lines carry no markers");
        }
        assert_whitespace_only(&input, &result);
    }

    #[test]
    fn test_consecutive_emphasis_markers() {
        let options = ReflowOptions {
            line_length: 0,
            sentence_per_line: false,
            ..Default::default()
        };

        // Multiple consecutive emphasis elements
        let input = "*italic* **bold** *more italic*";
        let result = reflow_line(input, &options);

        assert_eq!(result.len(), 1);
        assert!(
            result[0].contains("*italic*") && result[0].contains("**bold**") && result[0].contains("*more italic*"),
            "All emphasis should be preserved: {result:?}"
        );
    }

    #[test]
    fn test_emphasis_at_line_boundaries() {
        let options = ReflowOptions {
            line_length: 0,
            sentence_per_line: true,
            ..Default::default()
        };

        // Emphasis at start and end of content
        let input = "*Start sentence.* Middle. *End sentence.*";
        let result = reflow_line(input, &options);

        assert_eq!(result.len(), 3, "Should have 3 sentences: {result:?}");
        assert_eq!(result[0], "*Start sentence.*");
        assert_eq!(result[1], "Middle.");
        assert_eq!(result[2], "*End sentence.*");
    }

    #[test]
    fn test_single_character_emphasis() {
        let options = ReflowOptions {
            line_length: 0,
            sentence_per_line: false,
            ..Default::default()
        };

        // Single character in emphasis
        let input = "Press *x* to continue.";
        let result = reflow_line(input, &options);

        assert_eq!(result.len(), 1);
        assert!(
            result[0].contains("*x*"),
            "Single char emphasis should be preserved: {result:?}"
        );
    }

    #[test]
    fn test_empty_emphasis_handled() {
        let options = ReflowOptions {
            line_length: 0,
            sentence_per_line: false,
            ..Default::default()
        };

        // Empty emphasis (edge case)
        let input = "Text ** more text";
        let result = reflow_line(input, &options);

        // Should not crash, empty emphasis treated as text
        assert_eq!(result.len(), 1);
    }

    // ============================================================
    // Part 10: Known limitations (documented behavior)
    // ============================================================

    #[test]
    fn test_limitation_lowercase_after_period() {
        let options = ReflowOptions {
            line_length: 0,
            sentence_per_line: true,
            ..Default::default()
        };

        // Limitation: lowercase after period is not treated as sentence boundary
        // This is intentional to avoid false positives with abbreviations
        let input = "Use e.g. this method. And this.";
        let result = reflow_line(input, &options);

        // Should only split at "method. And" (uppercase A)
        // The "e.g. this" should not split because 't' is lowercase
        assert!(!result.is_empty(), "Should have at least 1 line: {result:?}");
    }

    #[test]
    fn test_limitation_triple_emphasis() {
        let options = ReflowOptions {
            line_length: 0,
            sentence_per_line: false,
            ..Default::default()
        };

        // Triple emphasis (bold + italic)
        // Current implementation treats this as separate elements
        let input = "This is ***bold italic*** text.";
        let result = reflow_line(input, &options);

        // Should preserve the content even if parsing isn't perfect
        assert_eq!(result.len(), 1);
        assert!(
            result[0].contains("bold italic"),
            "Content should be preserved: {result:?}"
        );
    }
}

// =============================================================================
// UTF-8 / Multi-byte Character Tests
// =============================================================================
// These tests verify that text reflow correctly handles multi-byte UTF-8
// characters without panicking due to byte/character index mismatches.

#[test]
fn test_utf8_numbered_list_with_chinese_characters() {
    // Regression test: numbered lists with multi-byte chars before content
    // Previously caused panic due to byte/char index mismatch
    let options = ReflowOptions {
        line_length: 80,
        ..Default::default()
    };

    let input = "1. 你好世界 - Hello World in Chinese\n2. 日本語 - Japanese text\n";
    let result = reflow_markdown(input, &options);

    // Should not panic and should preserve the content
    assert!(result.contains("你好世界"), "Chinese characters should be preserved");
    assert!(result.contains("日本語"), "Japanese characters should be preserved");
    assert!(result.contains("1."), "List numbering should be preserved");
    assert!(result.contains("2."), "List numbering should be preserved");
}

#[test]
fn test_utf8_bullet_list_with_emoji() {
    // Test bullet lists with emoji (multi-byte UTF-8)
    let options = ReflowOptions {
        line_length: 80,
        ..Default::default()
    };

    let input = "- 🎉 Party time!\n- 🚀 Rocket launch\n- 🌟 Starry night\n";
    let result = reflow_markdown(input, &options);

    assert!(result.contains("🎉"), "Emoji should be preserved");
    assert!(result.contains("🚀"), "Emoji should be preserved");
    assert!(result.contains("🌟"), "Emoji should be preserved");
}

#[test]
fn test_utf8_indented_list_with_cyrillic() {
    // Test indented lists with Cyrillic characters
    let options = ReflowOptions {
        line_length: 80,
        ..Default::default()
    };

    let input = "   - Привет мир (Hello World in Russian)\n   - Добрый день (Good day)\n";
    let result = reflow_markdown(input, &options);

    assert!(result.contains("Привет"), "Cyrillic should be preserved");
    assert!(result.contains("Добрый"), "Cyrillic should be preserved");
}

#[test]
fn test_utf8_blockquote_with_arabic() {
    // Test blockquotes with Arabic text (RTL, multi-byte)
    let options = ReflowOptions {
        line_length: 80,
        ..Default::default()
    };

    let input = "> مرحبا بالعالم - Hello World in Arabic\n";
    let result = reflow_markdown(input, &options);

    assert!(result.contains("مرحبا"), "Arabic text should be preserved");
    assert!(result.starts_with('>'), "Blockquote marker should be preserved");
}

#[test]
fn test_utf8_blockquote_with_leading_spaces_and_unicode() {
    // Test blockquotes with leading whitespace and unicode
    let options = ReflowOptions {
        line_length: 80,
        ..Default::default()
    };

    let input = "   > 日本語テキスト with some English\n";
    let result = reflow_markdown(input, &options);

    assert!(result.contains("日本語"), "Japanese should be preserved");
    assert!(result.contains('>'), "Blockquote marker should be preserved");
}

#[test]
fn test_utf8_mixed_scripts_in_numbered_list() {
    // Test numbered list with mixed scripts (Latin, Chinese, emoji)
    let options = ReflowOptions {
        line_length: 80,
        ..Default::default()
    };

    let input = "1. Hello 你好 🌍 World\n2. مرحبا Привет 🎉 Mixed\n3. Normal ASCII text\n";
    let result = reflow_markdown(input, &options);

    // All content should be preserved without panic
    assert!(result.contains("Hello"), "Latin preserved");
    assert!(result.contains("你好"), "Chinese preserved");
    assert!(result.contains("🌍"), "Emoji preserved");
    assert!(result.contains("مرحبا"), "Arabic preserved");
    assert!(result.contains("Привет"), "Cyrillic preserved");
}

#[test]
fn test_utf8_list_marker_after_multibyte_indent() {
    // Edge case: what if the indent itself somehow contains multi-byte chars?
    // This tests the boundary conditions of our byte-based space skipping
    let options = ReflowOptions {
        line_length: 80,
        ..Default::default()
    };

    // Standard indentation with multi-byte content
    let input = "    1. 日本語 text after marker\n";
    let result = reflow_markdown(input, &options);

    assert!(result.contains("日本語"), "Content after marker preserved");
    assert!(result.contains("1."), "List marker preserved");
}

#[test]
fn test_utf8_multiple_spaces_after_marker_with_unicode() {
    // Test that multiple spaces after list marker are handled correctly
    // even when followed by multi-byte characters
    let options = ReflowOptions {
        line_length: 80,
        ..Default::default()
    };

    // Multiple spaces after the marker
    let input = "-   🎉 Extra spaces before emoji\n1.   日本語 Extra spaces before Japanese\n";
    let result = reflow_markdown(input, &options);

    assert!(result.contains("🎉"), "Emoji preserved after extra spaces");
    assert!(result.contains("日本語"), "Japanese preserved after extra spaces");
}

#[test]
fn test_utf8_very_long_unicode_line_reflow() {
    // Test that long lines with unicode characters reflow correctly
    let options = ReflowOptions {
        line_length: 40,
        ..Default::default()
    };

    let input = "这是一个很长的中文句子，包含了很多汉字，需要被正确地换行处理。";
    let result = reflow_line(input, &options);

    // Should reflow without panic
    assert!(!result.is_empty(), "Should produce output");
    // All characters should be preserved across lines
    let joined = result.join("");
    assert!(joined.contains("中文"), "Chinese text preserved after reflow");
}

#[test]
fn test_utf8_combining_characters() {
    // Test with combining characters (e.g., accents that combine with base chars)
    let options = ReflowOptions {
        line_length: 80,
        ..Default::default()
    };

    // é can be represented as e + combining acute accent
    let input = "- Café résumé naïve\n";
    let result = reflow_markdown(input, &options);

    assert!(
        result.contains("Café") || result.contains("Cafe"),
        "Accented text preserved"
    );
}

#[test]
fn test_utf8_zero_width_characters() {
    // Test with zero-width characters (joiners, non-joiners)
    let options = ReflowOptions {
        line_length: 80,
        ..Default::default()
    };

    // Zero-width space (U+200B) and zero-width joiner (U+200D)
    let input = "1. Text\u{200B}with\u{200D}invisible\n";
    let result = reflow_markdown(input, &options);

    // Should not panic, content should be mostly preserved
    assert!(result.contains("Text"), "Base text preserved");
    assert!(result.contains("invisible"), "Text after zero-width preserved");
}

// ============================================================
// Sentence reflow with quotes
// ============================================================

#[test]
fn test_sentence_split_when_next_sentence_starts_with_quote() {
    // Sentence ends with period, next sentence starts with opening quote
    let options = ReflowOptions {
        line_length: 0,
        sentence_per_line: true,
        ..Default::default()
    };

    let input = r#"Builders create significant business value. "AI native" workers set the AI vision."#;
    let result = reflow_markdown(input, &options);

    let lines: Vec<&str> = result.lines().collect();
    assert_eq!(lines.len(), 2, "Should split into 2 sentences: {result:?}");
    assert!(lines[0].ends_with("value."), "First sentence ends with 'value.'");
    assert!(
        lines[1].starts_with("\"AI"),
        "Second sentence starts with opening quote"
    );
}

#[test]
fn test_sentence_split_when_period_inside_closing_quote() {
    // Sentence ends with period inside quote, next sentence follows
    let options = ReflowOptions {
        line_length: 0,
        sentence_per_line: true,
        ..Default::default()
    };

    let input = r#"Users electable "to make Gemini helpful." Personal context is provided."#;
    let result = reflow_markdown(input, &options);

    let lines: Vec<&str> = result.lines().collect();
    assert_eq!(lines.len(), 2, "Should split into 2 sentences: {result:?}");
    assert!(
        lines[0].ends_with("helpful.\""),
        "First sentence ends with closing quote after period: {:?}",
        lines[0]
    );
    assert!(
        lines[1].starts_with("Personal"),
        "Second sentence starts with 'Personal'"
    );
}

#[test]
fn test_curly_quotes_sentence_boundary() {
    // Curly/smart quotes should also be recognized
    let options = ReflowOptions {
        line_length: 0,
        sentence_per_line: true,
        ..Default::default()
    };

    // Using Unicode escape sequences for curly quotes
    // \u{201C} = left double quotation mark "
    // \u{201D} = right double quotation mark "
    let input = "First sentence.\u{201C}Second sentence.\u{201D} Third sentence.";
    let result = reflow_markdown(input, &options);

    // Note: The left curly quote after period is trickier because there's no space
    // But the right curly quote followed by space should work
    let lines: Vec<&str> = result.lines().collect();
    assert!(lines.len() >= 2, "Should split at sentence boundaries: {result:?}");
}

#[test]
fn test_exclamation_with_quotes() {
    let options = ReflowOptions {
        line_length: 0,
        sentence_per_line: true,
        ..Default::default()
    };

    let input = r#"She said "Amazing!" He replied "Incredible!""#;
    let result = reflow_markdown(input, &options);

    let lines: Vec<&str> = result.lines().collect();
    assert_eq!(lines.len(), 2, "Should split at exclamation: {result:?}");
    assert!(
        lines[0].ends_with("Amazing!\""),
        "First sentence should end with exclamation and quote"
    );
}

#[test]
fn test_question_with_quotes() {
    let options = ReflowOptions {
        line_length: 0,
        sentence_per_line: true,
        ..Default::default()
    };

    let input = r#"He asked "Really?" She answered yes."#;
    let result = reflow_markdown(input, &options);

    let lines: Vec<&str> = result.lines().collect();
    assert_eq!(lines.len(), 2, "Should split at question mark: {result:?}");
    assert!(
        lines[0].ends_with("Really?\""),
        "First sentence should end with question and quote"
    );
}

#[test]
fn test_single_quote_sentence_boundary() {
    let options = ReflowOptions {
        line_length: 0,
        sentence_per_line: true,
        ..Default::default()
    };

    let input = "The character said 'Done.' Next line follows.";
    let result = reflow_markdown(input, &options);

    let lines: Vec<&str> = result.lines().collect();
    assert_eq!(lines.len(), 2, "Should split at period with single quote: {result:?}");
    assert!(lines[0].ends_with("Done.'"), "First sentence ends with single quote");
}

#[test]
fn test_mixed_quotes_and_emphasis() {
    let options = ReflowOptions {
        line_length: 0,
        sentence_per_line: true,
        ..Default::default()
    };

    let input = r#"He wrote *"Important text."* Then continued."#;
    let result = reflow_markdown(input, &options);

    let lines: Vec<&str> = result.lines().collect();
    assert_eq!(
        lines.len(),
        2,
        "Should split with mixed emphasis and quotes: {result:?}"
    );
}

// =============================================================================
// Email autolink tests
// Regression tests for issue #339 where email autolinks caused infinite loops
// =============================================================================

#[test]
fn test_email_autolink_not_treated_as_html_tag() {
    // Issue #339: Email autolinks like <user@example.com> were being treated as HTML tags,
    // causing content duplication and infinite loops in sentence-per-line reflow
    let options = ReflowOptions {
        line_length: 0,
        sentence_per_line: true,
        ..Default::default()
    };

    let input = "First sentence here. Reach me at <test@example.com>.";
    let result = reflow_markdown(input, &options);

    let lines: Vec<&str> = result.lines().collect();
    assert_eq!(lines.len(), 2, "Should split into 2 sentences: {result:?}");
    assert_eq!(lines[0], "First sentence here.");
    assert_eq!(lines[1], "Reach me at <test@example.com>.");
}

#[test]
fn test_email_autolink_at_end_of_sentence() {
    let options = ReflowOptions {
        line_length: 0,
        sentence_per_line: true,
        ..Default::default()
    };

    let input = "Contact us at <support@company.com>. We respond within 24 hours.";
    let result = reflow_markdown(input, &options);

    let lines: Vec<&str> = result.lines().collect();
    assert_eq!(lines.len(), 2, "Should split into 2 sentences: {result:?}");
    assert_eq!(lines[0], "Contact us at <support@company.com>.");
    assert_eq!(lines[1], "We respond within 24 hours.");
}

#[test]
fn test_email_autolink_mid_sentence() {
    let options = ReflowOptions {
        line_length: 0,
        sentence_per_line: true,
        ..Default::default()
    };

    let input = "Email <admin@test.org> for more info. Thank you.";
    let result = reflow_markdown(input, &options);

    let lines: Vec<&str> = result.lines().collect();
    assert_eq!(lines.len(), 2, "Should split into 2 sentences: {result:?}");
    assert_eq!(lines[0], "Email <admin@test.org> for more info.");
    assert_eq!(lines[1], "Thank you.");
}

#[test]
fn test_email_autolink_complex_domain() {
    let options = ReflowOptions {
        line_length: 0,
        sentence_per_line: true,
        ..Default::default()
    };

    let input = "Reach me at <user.name+tag@sub.domain.example.com>. Thanks!";
    let result = reflow_markdown(input, &options);

    let lines: Vec<&str> = result.lines().collect();
    assert_eq!(lines.len(), 2, "Should split into 2 sentences: {result:?}");
    assert!(lines[0].contains("<user.name+tag@sub.domain.example.com>"));
}

#[test]
fn test_url_autolinks_still_work() {
    // Make sure URL autolinks still work correctly after the email autolink fix
    let options = ReflowOptions {
        line_length: 0,
        sentence_per_line: true,
        ..Default::default()
    };

    let input = "Visit <https://example.com> for details. See you there.";
    let result = reflow_markdown(input, &options);

    let lines: Vec<&str> = result.lines().collect();
    assert_eq!(lines.len(), 2, "Should split into 2 sentences: {result:?}");
    assert_eq!(lines[0], "Visit <https://example.com> for details.");
    assert_eq!(lines[1], "See you there.");
}

#[test]
fn test_html_tag_vs_email_autolink_distinction() {
    // Test that real HTML tags are still processed correctly
    let options = ReflowOptions {
        line_length: 0,
        sentence_per_line: true,
        ..Default::default()
    };

    // HTML tags should be kept as-is
    let input = "Use the <code>command</code> here. It's simple.";
    let result = reflow_markdown(input, &options);

    let lines: Vec<&str> = result.lines().collect();
    assert_eq!(lines.len(), 2, "Should split into 2 sentences: {result:?}");
    assert!(lines[0].contains("<code>"));
    assert!(lines[0].contains("</code>"));
}

#[test]
fn test_email_autolink_no_content_duplication() {
    // Regression test for the content extraction bug in issue #339
    // The bug caused text BEFORE the email to be duplicated in the HtmlTag element
    // e.g., "Reach me at <test@example.com>" would create:
    //   HtmlTag("Reach me at <test@example.com>") instead of just the email
    let options = ReflowOptions {
        line_length: 0,
        sentence_per_line: true,
        ..Default::default()
    };

    let input = "Prefix text <test@example.com> suffix text.";
    let result = reflow_markdown(input, &options);

    // Should NOT contain duplicated prefix
    assert_eq!(
        result.matches("Prefix text").count(),
        1,
        "Prefix should appear exactly once: {result:?}"
    );
    // Email should appear exactly once
    assert_eq!(
        result.matches("<test@example.com>").count(),
        1,
        "Email should appear exactly once: {result:?}"
    );
}

#[test]
fn test_multiple_emails_in_sentence() {
    let options = ReflowOptions {
        line_length: 0,
        sentence_per_line: true,
        ..Default::default()
    };

    let input = "Contact <sales@example.com> or <support@example.com> for help. Thanks!";
    let result = reflow_markdown(input, &options);

    let lines: Vec<&str> = result.lines().collect();
    assert_eq!(lines.len(), 2, "Should split into 2 sentences: {result:?}");
    assert!(lines[0].contains("<sales@example.com>"));
    assert!(lines[0].contains("<support@example.com>"));
}

#[test]
fn test_email_and_html_tags_mixed() {
    let options = ReflowOptions {
        line_length: 0,
        sentence_per_line: true,
        ..Default::default()
    };

    let input = "Use <code>git</code> or email <dev@example.com> for help. Done.";
    let result = reflow_markdown(input, &options);

    let lines: Vec<&str> = result.lines().collect();
    assert_eq!(lines.len(), 2, "Should split into 2 sentences: {result:?}");
    // Verify email is preserved correctly (the main focus of issue #339)
    assert!(lines[0].contains("<dev@example.com>"));
    // Verify HTML tags are present (opening and closing)
    assert!(lines[0].contains("<code>"));
    assert!(lines[0].contains("</code>"));
}

#[test]
fn test_email_and_url_autolinks_mixed() {
    let options = ReflowOptions {
        line_length: 0,
        sentence_per_line: true,
        ..Default::default()
    };

    let input = "Visit <https://example.com> or email <info@example.com> for details. Bye.";
    let result = reflow_markdown(input, &options);

    let lines: Vec<&str> = result.lines().collect();
    assert_eq!(lines.len(), 2, "Should split into 2 sentences: {result:?}");
    assert!(lines[0].contains("<https://example.com>"));
    assert!(lines[0].contains("<info@example.com>"));
}

#[test]
fn test_email_with_long_tld() {
    // TLDs like .museum, .photography exist
    let options = ReflowOptions {
        line_length: 0,
        sentence_per_line: true,
        ..Default::default()
    };

    let input = "Contact <curator@art.museum> for exhibitions. Welcome!";
    let result = reflow_markdown(input, &options);

    let lines: Vec<&str> = result.lines().collect();
    assert_eq!(lines.len(), 2, "Should split into 2 sentences: {result:?}");
    assert!(lines[0].contains("<curator@art.museum>"));
}

#[test]
fn test_email_with_numbers_in_local_part() {
    let options = ReflowOptions {
        line_length: 0,
        sentence_per_line: true,
        ..Default::default()
    };

    let input = "Email <user123@test99.example.com> for access. Thanks!";
    let result = reflow_markdown(input, &options);

    let lines: Vec<&str> = result.lines().collect();
    assert_eq!(lines.len(), 2, "Should split into 2 sentences: {result:?}");
    assert!(lines[0].contains("<user123@test99.example.com>"));
}

#[test]
fn test_email_with_percent_encoding_chars() {
    // EMAIL_PATTERN allows % in local part for percent-encoded chars
    let options = ReflowOptions {
        line_length: 0,
        sentence_per_line: true,
        ..Default::default()
    };

    let input = "Email <user%40special@example.com> if needed. Done!";
    let result = reflow_markdown(input, &options);

    let lines: Vec<&str> = result.lines().collect();
    assert_eq!(lines.len(), 2, "Should split into 2 sentences: {result:?}");
    assert!(lines[0].contains("<user%40special@example.com>"));
}

#[test]
fn test_invalid_email_single_char_tld_treated_as_html() {
    // <a@b.c> has single-char TLD which doesn't exist - treated as HTML tag
    // This should still work (preserved as-is) without causing issues
    let options = ReflowOptions {
        line_length: 0,
        sentence_per_line: true,
        ..Default::default()
    };

    let input = "Check <a@b.c> for testing. Done!";
    let result = reflow_markdown(input, &options);

    let lines: Vec<&str> = result.lines().collect();
    assert_eq!(lines.len(), 2, "Should split into 2 sentences: {result:?}");
    // Should be preserved regardless of classification
    assert!(lines[0].contains("<a@b.c>"));
}

#[test]
fn test_invalid_email_no_tld_treated_as_html() {
    // <user@localhost> has no TLD - treated as HTML tag
    let options = ReflowOptions {
        line_length: 0,
        sentence_per_line: true,
        ..Default::default()
    };

    let input = "Use <user@localhost> locally. Done!";
    let result = reflow_markdown(input, &options);

    let lines: Vec<&str> = result.lines().collect();
    assert_eq!(lines.len(), 2, "Should split into 2 sentences: {result:?}");
    assert!(lines[0].contains("<user@localhost>"));
}

#[test]
fn test_email_at_very_start_of_text() {
    let options = ReflowOptions {
        line_length: 0,
        sentence_per_line: true,
        ..Default::default()
    };

    let input = "<start@example.com> is the contact. Use it.";
    let result = reflow_markdown(input, &options);

    let lines: Vec<&str> = result.lines().collect();
    assert_eq!(lines.len(), 2, "Should split into 2 sentences: {result:?}");
    assert!(lines[0].starts_with("<start@example.com>"));
}

#[test]
fn test_email_as_only_content() {
    let options = ReflowOptions {
        line_length: 0,
        sentence_per_line: true,
        ..Default::default()
    };

    let input = "<only@example.com>";
    let result = reflow_markdown(input, &options);

    assert_eq!(result, "<only@example.com>");
}

#[test]
fn test_consecutive_emails() {
    let options = ReflowOptions {
        line_length: 0,
        sentence_per_line: true,
        ..Default::default()
    };

    let input = "<first@example.com><second@example.com> are contacts. Done.";
    let result = reflow_markdown(input, &options);

    let lines: Vec<&str> = result.lines().collect();
    assert_eq!(lines.len(), 2, "Should split into 2 sentences: {result:?}");
    assert!(lines[0].contains("<first@example.com>"));
    assert!(lines[0].contains("<second@example.com>"));
}

#[test]
fn test_email_idempotency() {
    // Applying reflow twice should produce the same result
    let options = ReflowOptions {
        line_length: 0,
        sentence_per_line: true,
        ..Default::default()
    };

    let input = "Contact <test@example.com> for help. Thank you for reading.";
    let first_pass = reflow_markdown(input, &options);
    let second_pass = reflow_markdown(&first_pass, &options);

    assert_eq!(first_pass, second_pass, "Reflow should be idempotent");
}

#[test]
fn test_email_with_hyphen_in_domain() {
    let options = ReflowOptions {
        line_length: 0,
        sentence_per_line: true,
        ..Default::default()
    };

    let input = "Email <contact@my-company.example.com> for info. Thanks!";
    let result = reflow_markdown(input, &options);

    let lines: Vec<&str> = result.lines().collect();
    assert_eq!(lines.len(), 2, "Should split into 2 sentences: {result:?}");
    assert!(lines[0].contains("<contact@my-company.example.com>"));
}

#[test]
fn test_html_entity_extraction_no_duplication() {
    // Regression test: html_entity extraction had the same bug
    let options = ReflowOptions {
        line_length: 0,
        sentence_per_line: true,
        ..Default::default()
    };

    let input = "Use &nbsp; for spacing. Done!";
    let result = reflow_markdown(input, &options);

    assert_eq!(
        result.matches("Use").count(),
        1,
        "Prefix should appear exactly once: {result:?}"
    );
    assert_eq!(
        result.matches("&nbsp;").count(),
        1,
        "Entity should appear exactly once: {result:?}"
    );
}

#[test]
fn test_hugo_shortcode_extraction_no_duplication() {
    // Regression test: hugo_shortcode extraction had the same bug
    let options = ReflowOptions {
        line_length: 0,
        sentence_per_line: true,
        ..Default::default()
    };

    let input = "Include {{< figure src=\"test.png\" >}} here. Done!";
    let result = reflow_markdown(input, &options);

    assert_eq!(
        result.matches("Include").count(),
        1,
        "Prefix should appear exactly once: {result:?}"
    );
    assert_eq!(
        result.matches("{{< figure").count(),
        1,
        "Shortcode should appear exactly once: {result:?}"
    );
}

#[test]
fn test_emphasis_multiple_sentences_idempotent() {
    // Regression test for issue #360: sentence-per-line reflow should be idempotent
    // when emphasis spans multiple sentences
    let options = ReflowOptions {
        line_length: 0,
        sentence_per_line: true,
        ..Default::default()
    };

    // Original input: bold text with two sentences
    let input = "**First sentence. Second sentence.**";
    let result = reflow_line(input, &options);

    // Should split at the sentence boundary, leaving the single span intact
    assert_eq!(result, vec!["**First sentence.", "Second sentence.**"]);
    assert_whitespace_only(input, &result);

    // Idempotency check: reflowing the result again should produce the same output
    // This was the bug - the second reflow would add a leading space
    let joined = result.join("\n");
    let second_result = reflow_markdown(&joined, &options);

    // Join and compare
    let second_joined = second_result.trim_end();
    assert_eq!(
        joined, second_joined,
        "Reflow should be idempotent. First: {joined:?}, Second: {second_joined:?}"
    );

    // Specifically check that no leading spaces are introduced
    for line in second_result.lines() {
        assert!(!line.starts_with(' '), "Line should not start with space: {line:?}");
    }
}

#[test]
fn test_emphasis_idempotent_all_types() {
    // Test idempotency for all emphasis types: bold, italic, strikethrough
    let options = ReflowOptions {
        line_length: 0,
        sentence_per_line: true,
        ..Default::default()
    };

    let test_cases = vec![
        // (input, expected_first_line, expected_second_line)
        ("**Bold one. Bold two.**", "**Bold one.", "Bold two.**"),
        ("*Italic one. Italic two.*", "*Italic one.", "Italic two.*"),
        ("~~Strike one. Strike two.~~", "~~Strike one.", "Strike two.~~"),
        ("__Bold underscore. Second.__", "__Bold underscore.", "Second.__"),
        ("_Italic underscore. Second._", "_Italic underscore.", "Second._"),
    ];

    for (input, expected_first, expected_second) in test_cases {
        let result = reflow_line(input, &options);
        assert_eq!(result.len(), 2, "Input {input:?} should produce 2 lines: {result:?}");
        assert_eq!(result[0], expected_first, "First line mismatch for {input:?}");
        assert_eq!(result[1], expected_second, "Second line mismatch for {input:?}");
        assert_whitespace_only(input, &result);

        // Idempotency: reflow the result and verify it's unchanged
        let joined = result.join("\n");
        let second_result = reflow_markdown(&joined, &options);
        let second_joined = second_result.trim_end();

        assert_eq!(
            joined, second_joined,
            "Reflow should be idempotent for {input:?}. First: {joined:?}, Second: {second_joined:?}"
        );

        // No leading spaces on any line
        for (i, line) in second_result.lines().enumerate() {
            assert!(
                !line.starts_with(' '),
                "Line {i} should not start with space for {input:?}: {line:?}"
            );
        }
    }
}

#[test]
fn test_emphasis_idempotent_convergence_stress() {
    // Stress test: verify that reflow converges within a few iterations
    // This mirrors the fix coordinator's 100-iteration limit
    let options = ReflowOptions {
        line_length: 0,
        sentence_per_line: true,
        ..Default::default()
    };

    let input = "**First. Second. Third.**";
    let mut current = input.to_string();

    for iteration in 0..10 {
        let result = reflow_markdown(&current, &options);
        let next = result.trim_end().to_string();

        if next == current {
            // Converged - success!
            assert!(iteration <= 2, "Should converge within 2 iterations, took {iteration}");
            return;
        }
        current = next;
    }

    panic!("Reflow did not converge after 10 iterations. Final state: {current:?}");
}

#[test]
fn test_whitespace_only_text_not_accumulated() {
    // Test that whitespace-only text elements don't pollute the output
    let options = ReflowOptions {
        line_length: 0,
        sentence_per_line: true,
        ..Default::default()
    };

    // Simulates what happens when already-formatted lines are joined with space
    // The space between emphasis elements should not cause leading spaces
    let already_formatted = "**First.**\n**Second.**";
    let result = reflow_markdown(already_formatted, &options);

    for line in result.lines() {
        assert!(!line.starts_with(' '), "Line should not start with space: {line:?}");
        assert!(
            !line.starts_with(" **"),
            "Emphasis should not have leading space: {line:?}"
        );
    }
}

// ============================================================
// Semantic Line Breaks Tests
// ============================================================

#[test]
fn test_semantic_basic_sentence_splitting() {
    // Two sentences should be split onto separate lines
    let options = ReflowOptions {
        line_length: 80,
        semantic_line_breaks: true,
        ..Default::default()
    };

    let input = "First sentence here. Second sentence there.";
    let result = reflow_line(input, &options);
    assert_eq!(result, vec!["First sentence here.", "Second sentence there."]);
}

#[test]
fn test_semantic_short_lines_no_cascade() {
    // When each sentence fits within line_length, only sentence splits occur
    let options = ReflowOptions {
        line_length: 80,
        semantic_line_breaks: true,
        ..Default::default()
    };

    let input = "Short one. Short two. Short three.";
    let result = reflow_line(input, &options);
    assert_eq!(result, vec!["Short one.", "Short two.", "Short three."]);
}

#[test]
fn test_semantic_clause_punctuation_cascade() {
    // A single long sentence with commas should split at clause punctuation.
    // The comma at position 24 fits within the 50-char limit.
    let options = ReflowOptions {
        line_length: 50,
        semantic_line_breaks: true,
        ..Default::default()
    };

    let input = "The quick brown fox dog, and the lazy cow jumped over the shining moon tonight.";
    let result = reflow_line(input, &options);
    // Should split at the comma since the full sentence exceeds 50 chars
    assert!(result.len() >= 2, "Should split long sentence: {result:?}");
    assert!(
        result[0].ends_with(','),
        "First part should end at clause punctuation: {:?}",
        result[0]
    );
}

#[test]
fn test_semantic_break_word_cascade() {
    // A long sentence without clause punctuation but with break-words
    let options = ReflowOptions {
        line_length: 40,
        semantic_line_breaks: true,
        ..Default::default()
    };

    let input = "The implementation handles errors and provides meaningful feedback to users.";
    let result = reflow_line(input, &options);
    // Should split at "and" since it's a break-word
    assert!(result.len() >= 2, "Should split at break-word: {result:?}");
    let joined = result.join(" ");
    // Verify no content is lost
    assert!(
        joined.contains("errors") && joined.contains("provides"),
        "Content should be preserved: {result:?}"
    );
}

#[test]
fn test_semantic_full_cascade_all_levels() {
    // Test that all four cascade levels work together
    let options = ReflowOptions {
        line_length: 50,
        semantic_line_breaks: true,
        ..Default::default()
    };

    let input = "First sentence is short. The second sentence is quite long with a comma, \
                 and it also has break-words which make it even longer than the limit allows.";
    let result = reflow_line(input, &options);

    // First sentence should be on its own line
    assert_eq!(result[0], "First sentence is short.");
    // The rest should be split further via cascade
    assert!(
        result.len() >= 3,
        "Long second sentence should be split further: {result:?}"
    );
}

#[test]
fn test_semantic_markdown_link_preservation() {
    // Links should not be broken across lines
    let options = ReflowOptions {
        line_length: 50,
        semantic_line_breaks: true,
        ..Default::default()
    };

    let input = "See the [documentation link](https://example.com/very/long/path) for details.";
    let result = reflow_line(input, &options);

    // The link should remain intact on one line
    let joined = result.join("\n");
    assert!(
        joined.contains("[documentation link](https://example.com/very/long/path)"),
        "Link should not be broken: {result:?}"
    );
}

#[test]
fn test_semantic_code_span_preservation() {
    // Code spans should not be broken
    let options = ReflowOptions {
        line_length: 50,
        semantic_line_breaks: true,
        ..Default::default()
    };

    let input = "Use the `very_long_function_name_here()` method, and then call `another_function()` after.";
    let result = reflow_line(input, &options);

    let joined = result.join("\n");
    assert!(
        joined.contains("`very_long_function_name_here()`"),
        "Code span should not be broken: {result:?}"
    );
    assert!(
        joined.contains("`another_function()`"),
        "Second code span should not be broken: {result:?}"
    );
}

#[test]
fn test_semantic_em_dash_splitting() {
    // Em dashes should be valid clause punctuation split points
    let options = ReflowOptions {
        line_length: 40,
        semantic_line_breaks: true,
        ..Default::default()
    };

    let input = "The feature\u{2014}which was requested by many users\u{2014}is now available.";
    let result = reflow_line(input, &options);
    // Should split at em dash
    assert!(result.len() >= 2, "Should split at em dash: {result:?}");
}

#[test]
fn test_semantic_line_length_zero_sentence_only() {
    // line_length = 0 means sentence-only splitting, no cascading
    let options = ReflowOptions {
        line_length: 0,
        semantic_line_breaks: true,
        ..Default::default()
    };

    let input = "First sentence with a very long clause, and another clause, and even more text that goes on and on. Second sentence.";
    let result = reflow_line(input, &options);
    // Should only split at sentence boundaries
    assert_eq!(result.len(), 2, "Should only have sentence splits: {result:?}");
    assert!(result[0].ends_with('.'), "First line should end at sentence boundary");
    assert_eq!(result[1], "Second sentence.");
}

#[test]
fn test_semantic_abbreviations_respected() {
    // Abbreviations like "Dr." should not cause sentence splits
    let options = ReflowOptions {
        line_length: 80,
        semantic_line_breaks: true,
        ..Default::default()
    };

    let input = "Dr. Smith went to the store. He bought milk.";
    let result = reflow_line(input, &options);
    assert_eq!(result, vec!["Dr. Smith went to the store.", "He bought milk."]);
}

#[test]
fn test_semantic_idempotency() {
    // Reflowing already-reflowed text should produce the same output
    let options = ReflowOptions {
        line_length: 60,
        semantic_line_breaks: true,
        ..Default::default()
    };

    let input = "All human beings are born free and equal in dignity and rights. They are endowed with reason and conscience and should act towards one another in a spirit of brotherhood.";

    let first_pass = reflow_line(input, &options);
    let first_result = first_pass.join(" ");

    let second_pass = reflow_line(&first_result, &options);

    assert_eq!(
        first_pass, second_pass,
        "Second reflow pass should produce same result.\nFirst: {first_pass:?}\nSecond: {second_pass:?}"
    );
}

#[test]
fn test_semantic_single_sentence_no_split() {
    // A single short sentence should not be split
    let options = ReflowOptions {
        line_length: 80,
        semantic_line_breaks: true,
        ..Default::default()
    };

    let input = "Just a single short sentence.";
    let result = reflow_line(input, &options);
    assert_eq!(result, vec!["Just a single short sentence."]);
}

#[test]
fn test_semantic_semicolon_split() {
    // Semicolons should be valid split points
    let options = ReflowOptions {
        line_length: 40,
        semantic_line_breaks: true,
        ..Default::default()
    };

    let input = "The first clause is here; the second clause follows after the semicolon.";
    let result = reflow_line(input, &options);
    assert!(result.len() >= 2, "Should split at semicolon: {result:?}");
    assert!(
        result[0].ends_with(';'),
        "First part should end at semicolon: {:?}",
        result[0]
    );
}

#[test]
fn test_semantic_word_wrap_fallback() {
    // When no clause punct or break-words fit, should fall back to word wrap
    let options = ReflowOptions {
        line_length: 30,
        semantic_line_breaks: true,
        ..Default::default()
    };

    let input = "Supercalifragilisticexpialidocious documentation reference manual.";
    let result = reflow_line(input, &options);
    // The word itself exceeds the limit, so word wrap should handle it
    assert!(result.len() >= 2, "Should use word wrap fallback: {result:?}");
}

#[test]
fn test_semantic_multiple_sentences_with_cascade() {
    // Multiple sentences where some need cascade splitting
    let options = ReflowOptions {
        line_length: 50,
        semantic_line_breaks: true,
        ..Default::default()
    };

    let input = "Short sentence. A longer sentence that contains a comma, \
                 and additional clauses that push it beyond the limit. Another short one.";
    let result = reflow_line(input, &options);

    // First and last sentences should be on their own lines
    assert_eq!(result[0], "Short sentence.");
    assert_eq!(result.last().unwrap().trim(), "Another short one.");
    // Middle sentence should be split further
    assert!(result.len() >= 4, "Middle sentence should be cascade-split: {result:?}");
}

#[test]
fn test_semantic_break_word_which() {
    // "which" is a break-word
    let options = ReflowOptions {
        line_length: 50,
        semantic_line_breaks: true,
        ..Default::default()
    };

    let input = "The new feature which was requested by many users improves the overall experience.";
    let result = reflow_line(input, &options);
    // Should try to split at "which"
    assert!(result.len() >= 2, "Should split at break-word: {result:?}");
}

#[test]
fn test_semantic_break_word_because() {
    // "because" is a break-word
    let options = ReflowOptions {
        line_length: 50,
        semantic_line_breaks: true,
        ..Default::default()
    };

    let input = "This approach is preferred because it provides better performance and maintainability.";
    let result = reflow_line(input, &options);
    assert!(result.len() >= 2, "Should split at 'because': {result:?}");
}

#[test]
fn test_semantic_break_word_not_inside_words() {
    // Break-words like "or", "and", "for" must not match inside larger words
    // "author" contains "or", "format" contains "or", "information" contains "for"
    let options = ReflowOptions {
        line_length: 80,
        semantic_line_breaks: true,
        ..Default::default()
    };

    let input = "The author organized the information for the editor.";
    let result = reflow_line(input, &options);
    // Line is under 80 chars — should not be split
    assert_eq!(result.len(), 1, "Short line should not be split: {result:?}");
    assert_eq!(result[0], input);
}

#[test]
fn test_semantic_break_word_boundary_check() {
    // Ensure break-words only match at word boundaries (space before and after)
    let options = ReflowOptions {
        line_length: 60,
        semantic_line_breaks: true,
        ..Default::default()
    };

    // "normalized" contains "or", "format" contains "for" — these must NOT trigger
    let input = "The normalized format works because the authors organized all information for distribution purposes.";
    let result = reflow_line(input, &options);
    // Should split at "because" or "for" (the standalone words), not inside "normalized"/"format"/"authors"
    assert!(result.len() >= 2, "Should split: {result:?}");
    // Verify none of the lines break mid-word
    for line in &result {
        assert!(
            !line.ends_with("auth") && !line.ends_with('f') && !line.ends_with("inf"),
            "Should not break inside words: {result:?}"
        );
    }
}

#[test]
fn test_semantic_em_dash_no_spaces() {
    // Em dash without surrounding spaces should still be a valid split point
    let options = ReflowOptions {
        line_length: 40,
        semantic_line_breaks: true,
        ..Default::default()
    };

    let input = "The implementation\u{2014}which was carefully designed\u{2014}handles all the edge cases properly.";
    let result = reflow_line(input, &options);
    assert!(result.len() >= 2, "Should split at em dash: {result:?}");
}

#[test]
fn test_semantic_break_word_inside_link() {
    // Break-words inside link text should not trigger a split
    let options = ReflowOptions {
        line_length: 60,
        semantic_line_breaks: true,
        ..Default::default()
    };

    let input = "See the [documentation for beginners](https://example.com) and the [guide for experts](https://example.com/experts) today.";
    let result = reflow_line(input, &options);
    // The links should not be broken apart
    for line in &result {
        // If a line contains "[documentation", it must also contain the closing ")"
        if line.contains("[documentation") {
            assert!(line.contains("example.com)"), "Link should not be split: {result:?}");
        }
        if line.contains("[guide") {
            assert!(line.contains("experts)"), "Link should not be split: {result:?}");
        }
    }
}

#[test]
fn test_semantic_multiple_break_words_prefers_latest() {
    // When multiple break-words are valid, prefer the latest (rightmost) one
    let options = ReflowOptions {
        line_length: 70,
        semantic_line_breaks: true,
        ..Default::default()
    };

    let input = "The system handles errors and warnings and notifications and alerts when processing large batches.";
    let result = reflow_line(input, &options);
    assert!(result.len() >= 2, "Should split: {result:?}");
    // The first line should be as long as possible (latest break-word within limit)
    assert!(
        result[0].chars().count() > 30,
        "Should prefer latest break-word for longer first line: {result:?}"
    );
}

#[test]
fn test_semantic_break_word_at_start_of_text() {
    // A break-word at the very start of text should not create an empty first line
    let options = ReflowOptions {
        line_length: 40,
        semantic_line_breaks: true,
        ..Default::default()
    };

    let input = "and then the rest of the very long sentence continues beyond the line length limit here.";
    let result = reflow_line(input, &options);
    // First line should not be empty
    assert!(!result[0].is_empty(), "First line should not be empty: {result:?}");
}

#[test]
fn test_semantic_short_clause_punct_skipped() {
    // Early clause punctuation that would create an unreasonably short first line
    // should be skipped in favor of break-words or word wrap
    let options = ReflowOptions {
        line_length: 80,
        semantic_line_breaks: true,
        ..Default::default()
    };

    // "A," is only 2 chars — less than 20% of 80 (= 16). Should skip comma, use break-words.
    let input = "A, this is a very long sentence that goes on and on with many words but no more commas in the rest.";
    let result = reflow_line(input, &options);
    assert!(result.len() >= 2, "Should split: {result:?}");
    // First line should NOT be just "A,"
    assert!(
        result[0].chars().count() >= 16,
        "First line should not be unreasonably short (min 20% of line_length): got '{}' ({} chars)",
        result[0],
        result[0].chars().count()
    );
}

#[test]
fn test_semantic_short_colon_skipped() {
    // "Note:" is only 5 chars — less than 20% of 80. Should skip to break-words.
    let options = ReflowOptions {
        line_length: 80,
        semantic_line_breaks: true,
        ..Default::default()
    };

    let input = "Note: the configuration system provides multiple options for customizing behavior and the settings persist across sessions.";
    let result = reflow_line(input, &options);
    assert!(result.len() >= 2, "Should split: {result:?}");
    assert!(
        result[0].chars().count() >= 16,
        "First line should not be unreasonably short: got '{}' ({} chars)",
        result[0],
        result[0].chars().count()
    );
}

#[test]
fn test_semantic_valid_clause_punct_still_works() {
    // Clause punctuation that creates a reasonable first line should still work
    let options = ReflowOptions {
        line_length: 80,
        semantic_line_breaks: true,
        ..Default::default()
    };

    let input = "The author organized the information for the editor, and the format worked well because it was properly normalized for distribution.";
    let result = reflow_line(input, &options);
    assert!(result.len() >= 2, "Should split: {result:?}");
    // The comma after "editor" is at ~50 chars, well above the 16-char minimum
    assert!(result[0].ends_with(','), "Should split at comma: {result:?}");
}

#[test]
fn test_semantic_nested_elements_bold_in_link() {
    // Nested markdown elements should be preserved
    let options = ReflowOptions {
        line_length: 50,
        semantic_line_breaks: true,
        ..Default::default()
    };

    let input = "Check the **[important guide](https://example.com/guide)** for more details and information.";
    let result = reflow_line(input, &options);
    let joined = result.join("\n");
    // The bold+link should remain intact
    assert!(
        joined.contains("**[important guide](https://example.com/guide)**"),
        "Nested bold+link should not be split: {result:?}"
    );
}

#[test]
fn test_semantic_shortcode_adjacent_to_text() {
    // Hugo shortcode directly adjacent to text (no space between) must stay together
    // Real-world pattern: v{{< skew currentVersion >}},
    let options = ReflowOptions {
        line_length: 80,
        semantic_line_breaks: true,
        ..Default::default()
    };

    let input = "If you are running a version of Kubernetes other than v{{< skew currentVersion >}}, check the documentation for that version.";
    let result = reflow_line(input, &options);
    let joined = result.join("\n");

    // "v" must stay attached to the shortcode
    assert!(
        joined.contains("v{{< skew currentVersion >}}"),
        "v must not be separated from adjacent shortcode: {result:?}"
    );
    // The comma must stay attached to the shortcode too
    assert!(
        joined.contains("v{{< skew currentVersion >}},"),
        "comma must stay attached to shortcode: {result:?}"
    );
    // Must not contain "v" alone on a line
    for line in &result {
        assert!(
            line.trim() != "v",
            "\"v\" should not appear alone on a line: {result:?}"
        );
    }
}

#[test]
fn test_semantic_shortcode_with_surrounding_text() {
    // Shortcode preceded by space — should allow break before shortcode
    let options = ReflowOptions {
        line_length: 60,
        semantic_line_breaks: true,
        ..Default::default()
    };

    let input =
        "Kubernetes {{< skew currentVersion >}} requires that you use a runtime that conforms with the specification.";
    let result = reflow_line(input, &options);
    let joined = result.join("\n");

    // Shortcode should remain intact
    assert!(
        joined.contains("{{< skew currentVersion >}}"),
        "Shortcode should not be split: {result:?}"
    );
}

#[test]
fn test_word_wrap_adjacent_element_no_break() {
    // Even in default word-wrap mode, adjacent elements should not be separated
    let options = ReflowOptions {
        line_length: 60,
        break_on_sentences: false,
        ..Default::default()
    };

    let input = "If you are running a version other than v{{< skew currentVersion >}}, check docs.";
    let result = reflow_line(input, &options);
    let joined = result.join("\n");

    // "v" must stay attached to the shortcode
    assert!(
        joined.contains("v{{< skew currentVersion >}}"),
        "v must not be separated from adjacent shortcode in word-wrap mode: {result:?}"
    );
}

#[test]
fn test_word_wrap_code_adjacent_to_text() {
    // Code span directly adjacent to text: word`code` should not be broken
    let options = ReflowOptions {
        line_length: 40,
        break_on_sentences: false,
        ..Default::default()
    };

    let input = "The configuration uses myconfig`value` for all operations in the system.";
    let result = reflow_line(input, &options);
    let joined = result.join("\n");

    // "myconfig" must stay attached to `value`
    assert!(
        joined.contains("myconfig`value`"),
        "Text must stay attached to adjacent code span: {result:?}"
    );
}

// =============================================================================
// Regression tests for GitHub issues #412, #413, #414, #416, #417
// =============================================================================

#[test]
fn test_autolink_not_broken_at_colon_issue_416() {
    // Autolinks like <https://example.com> must not be split at the colon
    let options = ReflowOptions {
        line_length: 40,
        semantic_line_breaks: true,
        ..Default::default()
    };

    let input = "Visit <https://example.com/long/path/to/resource> for more info.";
    let result = reflow_markdown(input, &options);

    assert!(
        result.contains("<https://example.com/long/path/to/resource>"),
        "Autolink must remain intact, not split at colon. Got: {result:?}"
    );
}

#[test]
fn test_autolink_email_not_broken_issue_417() {
    // Email autolinks like <user@example.com> must not be split at the @
    let options = ReflowOptions {
        line_length: 30,
        semantic_line_breaks: true,
        ..Default::default()
    };

    let input = "Contact <user@example.com> for help with the project.";
    let result = reflow_markdown(input, &options);

    assert!(
        result.contains("<user@example.com>"),
        "Email autolink must remain intact. Got: {result:?}"
    );
}

#[test]
fn test_autolink_preserved_in_default_reflow() {
    let options = ReflowOptions {
        line_length: 40,
        ..Default::default()
    };

    let input = "See <https://example.com/path> for details about this topic.";
    let result = reflow_markdown(input, &options);

    assert!(
        result.contains("<https://example.com/path>"),
        "Autolink must remain intact in default reflow mode. Got: {result:?}"
    );
}

#[test]
fn test_link_text_spaces_not_used_for_split_issue_412() {
    // Spaces inside markdown link text must not be used as split points
    let options = ReflowOptions {
        line_length: 40,
        ..Default::default()
    };

    let input = "Text with [a link that has many words](https://example.com) and more.";
    let result = reflow_markdown(input, &options);

    assert!(
        result.contains("[a link that has many words](https://example.com)"),
        "Link must not be broken at spaces in link text. Got: {result:?}"
    );
}

#[test]
fn test_long_link_text_not_split_at_space_issue_412() {
    // Even very long link text should stay as one unit
    let options = ReflowOptions {
        line_length: 60,
        ..Default::default()
    };

    let input = "See [very long link text with many words inside it that should not be split](https://example.com/path) for details.";
    let result = reflow_markdown(input, &options);

    assert!(
        result.contains(
            "[very long link text with many words inside it that should not be split](https://example.com/path)"
        ),
        "Link must remain intact regardless of length. Got: {result:?}"
    );
}

#[test]
fn test_inline_html_tag_not_split_issue_413() {
    // HTML tags with attributes must not be split
    let options = ReflowOptions {
        line_length: 50,
        ..Default::default()
    };

    let input = "Click <a href=\"https://example.com\" target=\"_blank\">here</a> for info.";
    let result = reflow_markdown(input, &options);

    assert!(
        result.contains("<a href=\"https://example.com\" target=\"_blank\">"),
        "HTML tag must remain intact. Got: {result:?}"
    );
    assert!(
        result.contains("</a>"),
        "Closing HTML tag must be present. Got: {result:?}"
    );
}

#[test]
fn test_visual_width_cjk_reflow_issue_414() {
    // CJK characters take 2 columns of visual width each
    let options = ReflowOptions {
        line_length: 20,
        length_mode: ReflowLengthMode::Visual,
        ..Default::default()
    };

    // 10 CJK chars = 20 visual columns, should fit exactly in line_length=20
    let input = "测试十个中文字符号呢 additional text here.";
    let result = reflow_markdown(input, &options);
    let lines: Vec<&str> = result.trim().lines().collect();

    // With visual width mode, CJK chars should cause earlier wrapping
    assert!(
        lines.len() > 1,
        "CJK text should be wrapped based on visual width. Got: {result:?}"
    );
}

#[test]
fn test_visual_width_vs_char_count_issue_414() {
    // Compare visual vs chars mode: CJK text should wrap differently
    let visual_options = ReflowOptions {
        line_length: 40,
        length_mode: ReflowLengthMode::Visual,
        ..Default::default()
    };
    let char_options = ReflowOptions {
        line_length: 40,
        length_mode: ReflowLengthMode::Chars,
        ..Default::default()
    };

    // 20 CJK chars = 40 visual columns but only 20 char columns
    let input = "开始测试这段文字的视觉宽度和字符宽度之间的差异 end.";
    let visual_result = reflow_markdown(input, &visual_options);
    let char_result = reflow_markdown(input, &char_options);

    let visual_lines: Vec<&str> = visual_result.trim().lines().collect();
    let char_lines: Vec<&str> = char_result.trim().lines().collect();

    // Visual mode should produce more lines because CJK chars are 2 columns wide
    assert!(
        visual_lines.len() >= char_lines.len(),
        "Visual mode should wrap CJK text earlier than char mode. Visual: {visual_lines:?}, Char: {char_lines:?}"
    );
}

#[test]
fn test_autolink_clause_punctuation_not_triggered() {
    // The colon in https: must not be treated as clause punctuation
    let options = ReflowOptions {
        line_length: 30,
        semantic_line_breaks: true,
        ..Default::default()
    };

    let input = "See <https://example.com> for info.";
    let result = reflow_markdown(input, &options);

    // Verify no line starts with "//example.com>" (which would mean split at colon)
    for line in result.lines() {
        assert!(
            !line.trim_start().starts_with("//"),
            "Autolink was broken at colon in URL scheme. Got: {result:?}"
        );
    }
}

#[test]
fn test_multiple_autolinks_preserved() {
    let options = ReflowOptions {
        line_length: 60,
        semantic_line_breaks: true,
        ..Default::default()
    };

    let input = "First link <https://example.com/a> and second link <https://example.com/b> in the same paragraph.";
    let result = reflow_markdown(input, &options);

    assert!(
        result.contains("<https://example.com/a>"),
        "First autolink must be preserved. Got: {result:?}"
    );
    assert!(
        result.contains("<https://example.com/b>"),
        "Second autolink must be preserved. Got: {result:?}"
    );
}

#[test]
fn test_image_link_not_broken_at_alt_text_spaces() {
    let options = ReflowOptions {
        line_length: 40,
        ..Default::default()
    };

    let input = "See ![an image with alt text](https://example.com/img.png) for reference.";
    let result = reflow_markdown(input, &options);

    assert!(
        result.contains("![an image with alt text](https://example.com/img.png)"),
        "Image link must remain intact. Got: {result:?}"
    );
}

#[test]
fn paragraph_reflow_byte_range_covers_the_original_lines() {
    for ending in ["\n", "\r\n"] {
        for prefix in ["", "> "] {
            for trailing in ["", ending] {
                let intro = format!("# 🎉{ending}{ending}");
                let paragraph =
                    format!("{prefix}One two three four five{ending}{prefix}six seven eight nine.{trailing}");
                let suffix = if trailing.is_empty() { "" } else { "\nNext paragraph" };
                let content = format!("{intro}{paragraph}{suffix}");
                let result = reflow_paragraph_at_line(&content, 4, 18).unwrap();
                assert_eq!(result.start_byte, intro.len());
                assert_eq!(result.end_byte, intro.len() + paragraph.len());
                assert_eq!(result.reflowed_text.ends_with('\n'), !trailing.is_empty());
            }
        }
    }
}

#[test]
fn test_reflow_paragraph_at_line_uses_visual_width() {
    let content = "Hello 你好世界测试文本在这里显示出来 world.\n";
    let result = reflow_paragraph_at_line(content, 1, 30);

    // The function should succeed and produce a reflow
    assert!(result.is_some(), "Should reflow the paragraph");
}

#[test]
fn manual_reflow_skips_front_matter_before_parsing_markdown() {
    let prose = "One two three four five six.";
    for metadata in [
        "---\nexample: |\n  ~~~\n---",
        "---\nexample: |\n  <!--\n---",
        "+++\nexample = '''\n~~~\n'''\n+++",
    ] {
        let prefix = format!("\u{feff}{}\r\n\r\n", metadata.replace('\n', "\r\n"));
        let text = format!("{prefix}{prose}\r\n~~~\r\n{prose}\r\n~~~");
        let line = prefix.lines().count() + 1;
        let result = reflow_paragraph_at_line(&text, line, 16).unwrap();
        assert_eq!(result.start_byte, prefix.len());
        assert_eq!(result.end_byte, prefix.len() + prose.len() + 2);
        assert!(reflow_paragraph_at_line(&text, line + 2, 16).is_none());
    }
}

#[test]
fn manual_reflow_cannot_edit_or_include_metadata() {
    let text = "+++\ndescription = \"A long description of this page.\"\n+++\nOne two three four five six.";
    assert!(reflow_paragraph_at_line(text, 2, 16).is_none());
    assert!(reflow_paragraph_at_line(text, 4, 16).is_none());
}

#[test]
fn manual_reflow_preserves_a_leading_byte_order_mark() {
    let text = "\u{feff}One two three four five six.\r\n~~~text\r\ncode\r\n~~~";
    let result = reflow_paragraph_at_line(text, 1, 16).unwrap();
    assert_eq!(result.start_byte, '\u{feff}'.len_utf8());
    assert_eq!(result.end_byte, text.find("~~~").unwrap());
    assert_eq!(result.reflowed_text, "One two three\nfour five six.\n");
}

#[test]
fn manual_reflow_stops_at_both_sides_of_protected_blocks() {
    let prose = "One two three four five six.";
    for ending in ["\n", "\r\n"] {
        for block in [
            "Heading on\ntwo lines\n===",
            "Heading on\ntwo lines\n---",
            "<pre>\nkeep    spacing\n</pre>",
            "```text\nprose inside a fence\n```",
        ] {
            let before = if block.starts_with("Heading") {
                // A setext heading includes every preceding paragraph line.
                format!("{prose}{ending}{ending}")
            } else {
                format!("{prose}{ending}")
            };
            let prefix = format!("{before}{}{ending}", block.replace('\n', ending));
            let content = format!("{prefix}{prose}");
            for line in before.lines().count() + 1..=prefix.lines().count() {
                assert!(
                    reflow_paragraph_at_line(&content, line, 16).is_none(),
                    "{content:?} at {line}"
                );
            }
            let first = reflow_paragraph_at_line(&content, 1, 16).unwrap();
            assert_eq!(&content[first.start_byte..first.end_byte], format!("{prose}{ending}"));
            let last = reflow_paragraph_at_line(&content, prefix.lines().count() + 1, 16).unwrap();
            assert_eq!(&content[last.start_byte..last.end_byte], prose, "{content:?}");
            assert_eq!(last.reflowed_text, "One two three\nfour five six.");
        }
    }
}

#[test]
fn manual_reflow_skips_unclosed_and_nested_fences() {
    for open in ["```rust", "~~~", "  ~~~~text", "- ```", "\u{feff}```text"] {
        let content = format!("{open}\n  one two three four five six\n  another line");
        for line in 2..=3 {
            assert!(
                reflow_paragraph_at_line(&content, line, 12).is_none(),
                "{open:?} at {line}"
            );
        }
    }
}

#[test]
fn quoted_code_span_whitespace_does_not_split_manual_reflow() {
    for ending in ["   ", "\\", " "] {
        let before = "> Previous segment.  \r\n";
        let quote = format!("> Code `a{ending}\r\n> b` here.\r\n");
        let text = format!("{before}{quote}\r\nAfter");
        for line in [2, 3] {
            let result = reflow_paragraph_at_line(&text, line, 40).expect("one quoted segment");
            assert_eq!(result.start_byte, before.len());
            assert_eq!(result.end_byte, before.len() + quote.len());
            assert_eq!(result.reflowed_text, format!("> Code `a{ending} b` here.\n"));
        }
    }
}

#[test]
fn manual_quote_reflow_leaves_code_spans_crossing_into_indentation_alone() {
    for next in [">   b` here.", "  b` here."] {
        let text = format!("> Code `a   \n{next}\n");
        for line in [1, 2] {
            assert!(
                reflow_paragraph_at_line(&text, line, 40).is_none(),
                "{text:?} at {line}"
            );
        }
    }
}

#[test]
fn manual_quote_reflow_never_starts_partway_through_code() {
    let fence = "> ~~~python\n> x = 1  \n> print(\"one two three four five six\")\n> ~~~\n";
    let lazy = "> First.  \nLazy `a\n> b \n> c` ends here.\n";
    for text in [fence, lazy] {
        assert!(reflow_paragraph_at_line(text, 3, 20).is_none(), "{text:?}");
    }
}

#[test]
fn manual_quote_reflow_preserves_setext_headings() {
    let heading = "> Intro  \n> Heading\n> ===\n> Body\n";
    assert!(reflow_paragraph_at_line(heading, 2, 80).is_none());
    let literal = "> Intro  \n>     ===\n";
    assert!(reflow_paragraph_at_line(literal, 2, 80).is_none());
}

#[test]
fn manual_quote_reflow_keeps_nonbreaking_spaces_on_lazy_lines() {
    let text = "> Code `a  \n\u{a0}b` here.\n";
    let result = reflow_paragraph_at_line(text, 1, 40).expect("a lazy continuation inside code");
    assert_eq!(result.reflowed_text, "> Code `a   \u{a0}b` here.\n");
    let text = "> First  \n> Next\n\u{a0}word\n";
    let result = reflow_paragraph_at_line(text, 2, 40).expect("a lazy continuation after a hard break");
    assert_eq!(result.reflowed_text, "> Next \u{a0}word\n");
}

#[test]
fn test_reflow_paragraph_at_line_blockquote_explicit_target() {
    let content = "> This is a long quoted line that should be wrapped by manual paragraph reflow for blockquotes.\n";
    let result = reflow_paragraph_at_line(content, 1, 40).expect("Expected blockquote reflow");
    let lines: Vec<&str> = result.reflowed_text.lines().collect();

    assert!(!lines.is_empty(), "Expected reflowed output");
    assert!(
        lines.iter().all(|line| line.starts_with("> ")),
        "Expected explicit quote prefix on all lines: {lines:?}",
    );
}

#[test]
fn test_reflow_paragraph_at_line_blockquote_lazy_target() {
    let content = "> This quoted paragraph begins explicitly and should still be detected when selecting a lazy continuation line.\nlazy continuation should be part of the same quoted paragraph for manual reflow.\n";
    let result = reflow_paragraph_at_line(content, 2, 44).expect("Expected lazy continuation reflow");
    let lines: Vec<&str> = result.reflowed_text.lines().collect();

    assert!(!lines.is_empty(), "Expected reflowed output");
    assert!(lines[0].starts_with("> "));
    assert!(
        lines.iter().skip(1).any(|line| !line.starts_with('>')),
        "Expected at least one lazy continuation line: {lines:?}",
    );
}

// =============================================================================
// Defensive tests for #409: semantic-line-breaks with list items
// =============================================================================

#[test]
fn test_semantic_line_breaks_sibling_list_items_preserved() {
    // Sibling list items must not be indented/merged during reflow
    let options = ReflowOptions {
        line_length: 60,
        semantic_line_breaks: true,
        ..Default::default()
    };

    let input = "- [AlphaTool](https://example.com/alpha) - This is a long description that definitely exceeds the line length limit and needs wrapping.\n- [BetaTool](https://example.com/beta) - Short description.\n- [GammaTool](https://example.com/gamma) - Short description.\n";
    let result = reflow_markdown(input, &options);

    // BetaTool must remain a top-level list item, not indented
    assert!(
        result.contains("\n- [BetaTool]"),
        "BetaTool must remain a top-level sibling list item, not indented. Got:\n{result}"
    );
    assert!(
        result.contains("\n- [GammaTool]"),
        "GammaTool must remain a top-level sibling list item. Got:\n{result}"
    );
}

#[test]
fn test_semantic_line_breaks_numbered_list_sibling_preserved() {
    let options = ReflowOptions {
        line_length: 60,
        semantic_line_breaks: true,
        ..Default::default()
    };

    let input = "1. First item with a very long description that exceeds the line length and requires proper semantic line breaking.\n2. Second item should stay as its own list item.\n3. Third item should also stay independent.\n";
    let result = reflow_markdown(input, &options);

    assert!(
        result.contains("\n2. Second item"),
        "Second numbered item must remain a sibling. Got:\n{result}"
    );
    assert!(
        result.contains("\n3. Third item"),
        "Third numbered item must remain a sibling. Got:\n{result}"
    );
}

#[test]
fn test_semantic_line_breaks_list_continuation_indented() {
    let options = ReflowOptions {
        line_length: 50,
        semantic_line_breaks: true,
        ..Default::default()
    };

    let input =
        "- This is a list item with a very long sentence that should be wrapped with continuation indentation.\n";
    let result = reflow_markdown(input, &options);
    let lines: Vec<&str> = result.trim().lines().collect();

    // Should produce more than one line
    assert!(lines.len() > 1, "Long list item should be wrapped. Got:\n{result}");

    // Continuation lines must be indented to align with content after marker
    for line in &lines[1..] {
        assert!(
            line.starts_with("  "),
            "Continuation line must be indented: {line:?}. Full:\n{result}"
        );
    }
}

#[test]
fn test_semantic_line_breaks_adjacent_long_list_items() {
    // Two adjacent list items that both exceed line length
    let options = ReflowOptions {
        line_length: 50,
        semantic_line_breaks: true,
        ..Default::default()
    };

    let input = "- First list item with text that is long enough to exceed the configured line length limit.\n- Second list item also with text long enough to exceed the configured line length limit.\n";
    let result = reflow_markdown(input, &options);

    // Count top-level list markers: must still be exactly 2
    let top_markers: Vec<&str> = result.lines().filter(|l| l.starts_with("- ")).collect();
    assert_eq!(
        top_markers.len(),
        2,
        "Must have exactly 2 top-level list items. Got {}: {top_markers:?}\nFull:\n{result}",
        top_markers.len()
    );
}

#[test]
fn test_semantic_line_breaks_nested_list_structure_preserved() {
    let options = ReflowOptions {
        line_length: 60,
        semantic_line_breaks: true,
        ..Default::default()
    };

    let input = "- Parent item with some text that may be long enough to require wrapping.\n  - Child item one.\n  - Child item two.\n- Another parent item.\n";
    let result = reflow_markdown(input, &options);

    // Nested list markers must be preserved at correct indentation
    assert!(
        result.contains("\n  - Child item one."),
        "Child items must remain nested. Got:\n{result}"
    );
    assert!(
        result.contains("\n  - Child item two."),
        "Child items must remain nested. Got:\n{result}"
    );
    assert!(
        result.contains("\n- Another parent"),
        "Second parent must remain top-level. Got:\n{result}"
    );
}

#[test]
fn test_default_reflow_sibling_list_items_preserved() {
    // Same test but with default reflow mode (not semantic)
    let options = ReflowOptions {
        line_length: 60,
        ..Default::default()
    };

    let input = "- First long item that exceeds the line length and needs to be wrapped properly by the reflow engine.\n- Second item should stay as sibling.\n";
    let result = reflow_markdown(input, &options);

    assert!(
        result.contains("\n- Second item"),
        "Second item must remain a sibling in default reflow. Got:\n{result}"
    );
}

// =============================================================================
// Edge case tests for autolink and element span tracking
// =============================================================================

#[test]
fn test_autolink_with_query_params() {
    let options = ReflowOptions {
        line_length: 40,
        semantic_line_breaks: true,
        ..Default::default()
    };

    let input = "See <https://example.com/api?key=value&format=json> for the API.";
    let result = reflow_markdown(input, &options);

    assert!(
        result.contains("<https://example.com/api?key=value&format=json>"),
        "Autolink with query params must be preserved. Got: {result:?}"
    );
}

#[test]
fn test_autolink_with_fragment() {
    let options = ReflowOptions {
        line_length: 40,
        semantic_line_breaks: true,
        ..Default::default()
    };

    let input = "See <https://example.com/page#section-heading> for details.";
    let result = reflow_markdown(input, &options);

    assert!(
        result.contains("<https://example.com/page#section-heading>"),
        "Autolink with fragment must be preserved. Got: {result:?}"
    );
}

#[test]
fn test_multiple_adjacent_autolinks() {
    let options = ReflowOptions {
        line_length: 80,
        semantic_line_breaks: true,
        ..Default::default()
    };

    let input = "Links: <https://example.com/first><https://example.com/second> are both here.";
    let result = reflow_markdown(input, &options);

    assert!(
        result.contains("<https://example.com/first>"),
        "First adjacent autolink must be preserved. Got: {result:?}"
    );
    assert!(
        result.contains("<https://example.com/second>"),
        "Second adjacent autolink must be preserved. Got: {result:?}"
    );
}

#[test]
fn test_autolink_mixed_with_markdown_link() {
    let options = ReflowOptions {
        line_length: 50,
        semantic_line_breaks: true,
        ..Default::default()
    };

    let input = "See [the docs](https://example.com/docs) or <https://example.com/api> for info.";
    let result = reflow_markdown(input, &options);

    assert!(
        result.contains("[the docs](https://example.com/docs)"),
        "Markdown link must be preserved. Got: {result:?}"
    );
    assert!(
        result.contains("<https://example.com/api>"),
        "Autolink must be preserved. Got: {result:?}"
    );
}

#[test]
fn test_autolink_in_sentence_per_line_mode() {
    let options = ReflowOptions {
        line_length: 0,
        sentence_per_line: true,
        ..Default::default()
    };

    let input = "First sentence about <https://example.com/path>. Second sentence here.";
    let result = reflow_markdown(input, &options);

    assert!(
        result.contains("<https://example.com/path>"),
        "Autolink must be preserved in sentence-per-line mode. Got: {result:?}"
    );
}

#[test]
fn test_autolink_ftp_and_mailto_schemes() {
    let options = ReflowOptions {
        line_length: 40,
        semantic_line_breaks: true,
        ..Default::default()
    };

    let input = "Download from <ftp://files.example.com/package.tar.gz> or email <mailto:admin@example.com> for help.";
    let result = reflow_markdown(input, &options);

    assert!(
        result.contains("<ftp://files.example.com/package.tar.gz>"),
        "FTP autolink must be preserved. Got: {result:?}"
    );
    assert!(
        result.contains("<mailto:admin@example.com>"),
        "Mailto autolink must be preserved. Got: {result:?}"
    );
}

#[test]
fn test_html_tag_with_many_attributes_not_split() {
    let options = ReflowOptions {
        line_length: 40,
        ..Default::default()
    };

    let input = r#"Click <a href="https://example.com" target="_blank" rel="noopener noreferrer" class="link">here</a> for details."#;
    let result = reflow_markdown(input, &options);

    assert!(
        result.contains(r#"<a href="https://example.com" target="_blank" rel="noopener noreferrer" class="link">"#),
        "HTML tag with many attributes must not be split. Got: {result:?}"
    );
}

#[test]
fn test_code_span_with_spaces_not_split() {
    let options = ReflowOptions {
        line_length: 30,
        ..Default::default()
    };

    let input = "Use `some command with args` to run the task.";
    let result = reflow_markdown(input, &options);

    assert!(
        result.contains("`some command with args`"),
        "Code span with spaces must not be split. Got: {result:?}"
    );
}

#[test]
fn test_reflow_idempotent_with_autolinks() {
    // Running reflow twice should produce identical output
    let options = ReflowOptions {
        line_length: 60,
        semantic_line_breaks: true,
        ..Default::default()
    };

    let input = "See the documentation at <https://example.com/very/long/path/to/documentation> for more details about the configuration.";
    let first = reflow_markdown(input, &options);
    let second = reflow_markdown(&first, &options);

    assert_eq!(
        first, second,
        "Reflow must be idempotent.\nFirst:  {first:?}\nSecond: {second:?}"
    );
}

#[test]
fn test_reflow_idempotent_with_links() {
    let options = ReflowOptions {
        line_length: 60,
        semantic_line_breaks: true,
        ..Default::default()
    };

    let input = "Reference: [Widget Entrypoint Location](https://example.com/docs/widget-entrypoint-location) for the configuration guide.";
    let first = reflow_markdown(input, &options);
    let second = reflow_markdown(&first, &options);

    assert_eq!(
        first, second,
        "Reflow with links must be idempotent.\nFirst:  {first:?}\nSecond: {second:?}"
    );
}

#[test]
fn test_visual_width_reflow_idempotent() {
    let options = ReflowOptions {
        line_length: 40,
        length_mode: ReflowLengthMode::Visual,
        ..Default::default()
    };

    let input = "Test with CJK 这是一个测试句子 and more English text after.";
    let first = reflow_markdown(input, &options);
    let second = reflow_markdown(&first, &options);

    assert_eq!(
        first, second,
        "Visual width reflow must be idempotent.\nFirst:  {first:?}\nSecond: {second:?}"
    );
}

#[test]
fn test_bytes_length_mode_reflow() {
    let options = ReflowOptions {
        line_length: 40,
        length_mode: ReflowLengthMode::Bytes,
        ..Default::default()
    };

    // UTF-8 multibyte: each CJK char is 3 bytes, so "你好" = 6 bytes
    let input = "Hello 你好世界 this is a test line that should wrap.";
    let result = reflow_markdown(input, &options);
    let lines: Vec<&str> = result.trim().lines().collect();

    // Bytes mode should wrap earlier than chars for multibyte content
    assert!(
        lines.len() > 1,
        "Bytes mode should wrap multibyte content. Got:\n{result}"
    );
}

#[test]
fn test_rfind_safe_space_empty_spans() {
    // When there are no element spans, should behave like normal rfind
    let options = ReflowOptions {
        line_length: 20,
        ..Default::default()
    };

    let input = "Simple text without any special elements here.";
    let result = reflow_markdown(input, &options);

    // Should still wrap properly
    assert!(
        result.trim().lines().count() > 1,
        "Should wrap long plain text. Got: {result:?}"
    );
}

#[test]
fn test_link_at_end_with_trailing_punctuation() {
    // Trailing punctuation after a link should not cause the link to be split
    let options = ReflowOptions {
        line_length: 50,
        ..Default::default()
    };

    for punct in ['.', ',', ';', '!', '?', ')'] {
        let input = format!("See [the documentation page](https://example.com/docs){punct} More text follows here.");
        let result = reflow_markdown(&input, &options);

        assert!(
            result.contains("[the documentation page](https://example.com/docs)"),
            "Link must be preserved with trailing '{punct}'. Got: {result:?}"
        );
    }
}

#[test]
fn test_autolink_exceeding_line_length_preserved() {
    // An autolink that is longer than line_length must still be preserved intact
    let options = ReflowOptions {
        line_length: 30,
        semantic_line_breaks: true,
        ..Default::default()
    };

    let input = "See <https://example.com/very/long/path/that/exceeds/the/line/length/limit> for details.";
    let result = reflow_markdown(input, &options);

    assert!(
        result.contains("<https://example.com/very/long/path/that/exceeds/the/line/length/limit>"),
        "Autolink exceeding line length must remain intact. Got: {result:?}"
    );
}

// Issue #414: Semantic line breaks merge must not produce overlength lines
#[test]
fn test_semantic_merge_does_not_exceed_line_length() {
    let options = ReflowOptions {
        line_length: 80,
        semantic_line_breaks: true,
        ..Default::default()
    };

    // Two sentences that individually fit in 80 chars but combined would exceed 80
    // "First sentence here." = 20 chars, "And this is another sentence that fills up space." = 49 chars
    // Combined with space = 70, which fits. But let's create one that would overflow at 110% but not at 100%.
    let short = "Short sentence here.";
    let long = "This is a somewhat longer sentence that pushes close to the limit of eighty chars.";
    // short (20) + " " + long (82) = 103, which exceeds 80 but is within 88 (110%)
    // With the fix, these should NOT be merged.
    let input = format!("{short}\n{long}");
    let result = reflow_markdown(&input, &options);

    for line in result.lines() {
        let len = line.len();
        assert!(
            len <= 80,
            "Reflow produced line exceeding line_length (80): {len} chars: {line:?}"
        );
    }
}

#[test]
fn test_semantic_merge_short_trailing_at_exact_limit() {
    let options = ReflowOptions {
        line_length: 80,
        semantic_line_breaks: true,
        ..Default::default()
    };

    // The merge step only applies to short trailing lines (< 30% of line_length = 24 chars).
    // A long non-sentence-ending line + a short trailing fragment that together fit at limit.
    let line1 = "This is a long line that fills up most of the available space and";
    let line2 = "then merges";
    assert!(line2.len() < 24, "Second line must be short enough to trigger merge");
    assert!(line1.len() + 1 + line2.len() <= 80, "Combined must fit within limit");
    let input = format!("{line1}\n{line2}");
    let result = reflow_markdown(&input, &options);

    // Should be merged into one line since trailing line is short and combined fits
    let line_count = result.lines().count();
    assert_eq!(
        line_count, 1,
        "Short trailing line at exact limit should be merged. Got {line_count} lines: {result:?}"
    );
}

// --------------------------------------------------------------------------
// Tests for shared blockquote reflow utilities
// --------------------------------------------------------------------------

#[test]
fn test_blockquote_continuation_style_all_explicit() {
    let lines = vec![
        BlockquoteLineData::explicit("First line.".to_string(), "> ".to_string()),
        BlockquoteLineData::explicit("Second line.".to_string(), "> ".to_string()),
        BlockquoteLineData::explicit("Third line.".to_string(), "> ".to_string()),
    ];
    assert_eq!(
        blockquote_continuation_style(&lines),
        BlockquoteContinuationStyle::Explicit
    );
}

#[test]
fn test_blockquote_continuation_style_all_lazy() {
    let lines = vec![
        BlockquoteLineData::explicit("First line.".to_string(), "> ".to_string()),
        BlockquoteLineData::lazy("Second line.".to_string()),
        BlockquoteLineData::lazy("Third line.".to_string()),
    ];
    assert_eq!(blockquote_continuation_style(&lines), BlockquoteContinuationStyle::Lazy);
}

#[test]
fn test_blockquote_continuation_style_tie_resolves_to_explicit() {
    // One explicit continuation, one lazy continuation → tie → Explicit
    let lines = vec![
        BlockquoteLineData::explicit("First.".to_string(), "> ".to_string()),
        BlockquoteLineData::explicit("Second.".to_string(), "> ".to_string()),
        BlockquoteLineData::lazy("Third.".to_string()),
    ];
    assert_eq!(
        blockquote_continuation_style(&lines),
        BlockquoteContinuationStyle::Explicit
    );
}

#[test]
fn test_blockquote_continuation_style_single_element() {
    // Single-element slice: both counts are zero, tie-breaking returns Explicit
    let lines = vec![BlockquoteLineData::explicit("Only line.".to_string(), "> ".to_string())];
    assert_eq!(
        blockquote_continuation_style(&lines),
        BlockquoteContinuationStyle::Explicit
    );
}

#[test]
fn test_dominant_blockquote_prefix_single_variant() {
    let lines = vec![
        BlockquoteLineData::explicit("a".to_string(), "> ".to_string()),
        BlockquoteLineData::explicit("b".to_string(), "> ".to_string()),
        BlockquoteLineData::lazy("c".to_string()),
    ];
    assert_eq!(dominant_blockquote_prefix(&lines, ">> "), "> ");
}

#[test]
fn test_dominant_blockquote_prefix_majority_wins() {
    let lines = vec![
        BlockquoteLineData::explicit("a".to_string(), "> ".to_string()),
        BlockquoteLineData::explicit("b".to_string(), ">> ".to_string()),
        BlockquoteLineData::explicit("c".to_string(), ">> ".to_string()),
    ];
    assert_eq!(dominant_blockquote_prefix(&lines, "> "), ">> ");
}

#[test]
fn test_dominant_blockquote_prefix_tie_chooses_earliest() {
    // Both prefixes appear once; the one with the smaller index wins.
    let lines = vec![
        BlockquoteLineData::explicit("a".to_string(), "> ".to_string()), // idx 0
        BlockquoteLineData::explicit("b".to_string(), ">> ".to_string()), // idx 1
    ];
    assert_eq!(dominant_blockquote_prefix(&lines, ">>> "), "> ");
}

#[test]
fn test_dominant_blockquote_prefix_no_explicit_uses_fallback() {
    let lines = vec![
        BlockquoteLineData::lazy("a".to_string()),
        BlockquoteLineData::lazy("b".to_string()),
    ];
    assert_eq!(dominant_blockquote_prefix(&lines, "> "), "> ");
}

#[test]
fn test_reflow_blockquote_content_explicit_style() {
    let lines = vec![BlockquoteLineData::explicit(
        "This is a long blockquote line that exceeds the limit.".to_string(),
        "> ".to_string(),
    )];
    let options = ReflowOptions {
        line_length: 30,
        ..Default::default()
    };
    let result = reflow_blockquote_content(&lines, "> ", BlockquoteContinuationStyle::Explicit, &options);
    // All output lines must start with "> "
    assert!(
        result.iter().all(|l| l.starts_with("> ")),
        "All lines must carry explicit prefix: {result:?}"
    );
    // No line may exceed the original line_length
    assert!(
        result.iter().all(|l| l.len() <= 36), // 30 + some slack for prefix
        "Lines must be wrapped: {result:?}"
    );
}

#[test]
fn test_reflow_blockquote_content_lazy_style() {
    let lines = vec![
        BlockquoteLineData::explicit("First line.".to_string(), "> ".to_string()),
        BlockquoteLineData::lazy("Second line.".to_string()),
    ];
    let options = ReflowOptions {
        line_length: 80,
        ..Default::default()
    };
    let result = reflow_blockquote_content(&lines, "> ", BlockquoteContinuationStyle::Lazy, &options);
    // First output line must have explicit prefix.
    assert!(result[0].starts_with("> "), "First line must be explicit: {result:?}");
    // If there are continuation lines, they should not have "> " prefix.
    if result.len() > 1 {
        assert!(
            !result[1].starts_with("> "),
            "Lazy continuation must not carry prefix: {result:?}"
        );
    }
}

#[test]
fn test_reflow_blockquote_content_hard_break_preserved() {
    // Content ending with backslash: the marker must appear on the last wrapped line.
    let lines = vec![BlockquoteLineData::explicit(
        "Short line with hard break.\\".to_string(),
        "> ".to_string(),
    )];
    let options = ReflowOptions {
        line_length: 80,
        ..Default::default()
    };
    let result = reflow_blockquote_content(&lines, "> ", BlockquoteContinuationStyle::Explicit, &options);
    assert!(
        result.last().is_some_and(|l| l.ends_with('\\')),
        "Hard break marker must be on the last output line: {result:?}"
    );
}

#[test]
fn test_reflow_blockquote_content_force_explicit_for_structural_lines() {
    // A segment that begins with "#" must always get an explicit prefix, even
    // when lazy style is requested, because lazy syntax would make the renderer
    // treat it as a heading rather than blockquote content. A hard break ends
    // the first segment, so "# Heading" starts the next segment and lands at
    // line start legitimately (wrapping itself never places a marker there).
    let lines = vec![
        BlockquoteLineData::explicit("First segment.\\".to_string(), "> ".to_string()),
        BlockquoteLineData::explicit("# Heading".to_string(), "> ".to_string()),
    ];
    let options = ReflowOptions {
        line_length: 80,
        ..Default::default()
    };
    let result = reflow_blockquote_content(&lines, "> ", BlockquoteContinuationStyle::Lazy, &options);
    // The line carrying "# Heading" must have an explicit ">" prefix.
    assert!(
        result.iter().any(|l| l.starts_with("> # ")),
        "Heading content must carry explicit prefix even in lazy mode: {result:?}"
    );
}

#[test]
fn test_reflow_blockquote_wrap_never_emits_bare_marker_lines() {
    // Prose containing a "#" word wrapped at a width that would once have
    // pushed the "#" to line start: the wrapper must now keep the marker
    // mid-line (issue #728), so no lazy continuation line can begin with a
    // block marker in the first place.
    let lines = vec![
        BlockquoteLineData::explicit("Normal line.".to_string(), "> ".to_string()),
        BlockquoteLineData::explicit("# Heading".to_string(), "> ".to_string()),
    ];
    let options = ReflowOptions {
        line_length: 13,
        ..Default::default()
    };
    let result = reflow_blockquote_content(&lines, "> ", BlockquoteContinuationStyle::Lazy, &options);
    for line in &result {
        let content = line.strip_prefix("> ").unwrap_or(line);
        assert!(
            !content.starts_with('#'),
            "Wrapped blockquote content must not start with a bare marker: {result:?}"
        );
    }
}

// ============================================================
// require_sentence_capital = false (relaxed sentence detection)
// ============================================================

#[test]
fn test_relaxed_sentences_lowercase_after_period() {
    let options = ReflowOptions {
        line_length: 0,
        sentence_per_line: true,
        require_sentence_capital: false,
        ..Default::default()
    };

    // Issue #514: periods followed by lowercase should be treated as sentence boundaries
    let input = "lets add some periods. like this we can see if it works. and another sentence here.";
    let result = reflow_line(input, &options);

    assert_eq!(result.len(), 3, "Should split into 3 sentences: {result:?}");
    assert_eq!(result[0], "lets add some periods.");
    assert_eq!(result[1], "like this we can see if it works.");
    assert_eq!(result[2], "and another sentence here.");
}

#[test]
fn test_relaxed_sentences_mixed_case() {
    let options = ReflowOptions {
        line_length: 0,
        sentence_per_line: true,
        require_sentence_capital: false,
        ..Default::default()
    };

    // Mix of uppercase and lowercase sentence starts
    let input = "first sentence. Second sentence. third sentence. Fourth sentence.";
    let result = reflow_line(input, &options);

    assert_eq!(result.len(), 4, "Should split into 4 sentences: {result:?}");
    assert_eq!(result[0], "first sentence.");
    assert_eq!(result[1], "Second sentence.");
    assert_eq!(result[2], "third sentence.");
    assert_eq!(result[3], "Fourth sentence.");
}

#[test]
fn test_relaxed_sentences_abbreviations_still_work() {
    let options = ReflowOptions {
        line_length: 0,
        sentence_per_line: true,
        require_sentence_capital: false,
        ..Default::default()
    };

    // Abbreviations should still NOT be treated as sentence boundaries
    let input = "Use e.g. this method and i.e. that one. then continue.";
    let result = reflow_line(input, &options);

    assert_eq!(
        result.len(),
        2,
        "Should split into 2 sentences (e.g. and i.e. are not boundaries): {result:?}"
    );
    assert_eq!(result[0], "Use e.g. this method and i.e. that one.");
    assert_eq!(result[1], "then continue.");
}

#[test]
fn test_relaxed_sentences_vs_abbreviation() {
    let options = ReflowOptions {
        line_length: 0,
        sentence_per_line: true,
        require_sentence_capital: false,
        ..Default::default()
    };

    // "vs." should NOT split — it's in the abbreviation list
    let input = "Python vs. ruby is a common comparison. try both.";
    let result = reflow_line(input, &options);

    assert_eq!(result.len(), 2, "vs. should not split: {result:?}");
    assert_eq!(result[0], "Python vs. ruby is a common comparison.");
    assert_eq!(result[1], "try both.");
}

#[test]
fn test_relaxed_sentences_exclamation_and_question() {
    let options = ReflowOptions {
        line_length: 0,
        sentence_per_line: true,
        require_sentence_capital: true, // Even in strict mode, ! and ? should split
        ..Default::default()
    };

    // ! and ? are always sentence boundaries regardless of case
    let input = "does this work? yes it does! and another.";
    let result = reflow_line(input, &options);

    assert_eq!(result.len(), 3, "! and ? should always split: {result:?}");
    assert_eq!(result[0], "does this work?");
    assert_eq!(result[1], "yes it does!");
    assert_eq!(result[2], "and another.");
}

/// Inside a quotation, a question mark can belong to the quoted phrase rather
/// than to the sentence carrying it. `A "Is this a test?" guide` is one
/// sentence, and breaking at the quote splits a phrase in half.
#[test]
fn test_question_inside_quotation_is_not_a_sentence_boundary() {
    let options = ReflowOptions {
        line_length: 0,
        sentence_per_line: true,
        require_sentence_capital: true,
        ..Default::default()
    };

    let quoted = reflow_line(r#"A "Is this a test?" guide and more. Second here."#, &options);
    assert_eq!(
        quoted.len(),
        2,
        "the quoted question continues the sentence: {quoted:?}"
    );
    assert_eq!(quoted[0], r#"A "Is this a test?" guide and more."#);
    assert_eq!(quoted[1], "Second here.");

    // A capital after the closing quote still starts a new sentence.
    let capital = reflow_line(r#"She said "Stop!" Then he left."#, &options);
    assert_eq!(capital.len(), 2, "a capital after the quote still splits: {capital:?}");
    assert_eq!(capital[0], r#"She said "Stop!""#);
    assert_eq!(capital[1], "Then he left.");

    // Without the quotation the terminator is unambiguous, so case is irrelevant.
    let unquoted = reflow_line("does this work? yes it does!", &options);
    assert_eq!(unquoted.len(), 2, "an unquoted question still splits: {unquoted:?}");
}

#[test]
fn test_relaxed_sentences_initials_not_split() {
    let options = ReflowOptions {
        line_length: 0,
        sentence_per_line: true,
        require_sentence_capital: false,
        ..Default::default()
    };

    // Single-letter initials should NOT be treated as sentence boundaries
    let input = "Written by J. K. Rowling in the nineties.";
    let result = reflow_line(input, &options);

    assert_eq!(result.len(), 1, "Initials should not split: {result:?}");
}

#[test]
fn single_letter_labels_end_sentences() {
    for require_sentence_capital in [true, false] {
        let options = ReflowOptions {
            line_length: 0,
            sentence_per_line: true,
            require_sentence_capital,
            ..Default::default()
        };
        for (first, second) in [
            ("Service B keeps a copy for service A.", "It is updated by events."),
            ("We fall back to plan B.", "Then we try again."),
            ("Choose option C.", "Continue here."),
            ("We assume Y.", "This follows."),
            ("Une lettre après émilie A.", "La suite arrive."),
            ("We choose **option C.**", "Continue here."),
            ("We choose _option_ C.", "Continue here."),
            ("We choose option C.", "2nd attempt follows."),
            ("We choose option C.", "再試行します。"),
            ("We fall back to plan B.", "\"Then\" we retry."),
        ] {
            for separator in [" ", "\n"] {
                let input = format!("{first}{separator}{second}");
                let actual = reflow_line(&input, &options);
                assert_eq!(actual, [first, second], "{input:?}");
                assert_whitespace_only(&input, &actual);
            }
        }
    }
}

#[test]
fn single_letter_initials_keep_their_name_context() {
    for input in [
        "The book by Robert C. Martin is a classic.",
        "J. K. Rowling wrote it.",
        "Written by J. K. Rowling in the nineties.",
        "A. Smith wrote it.",
        "Ask J. Smith for help.",
        "Ask Łukasz C. Martin for help.",
        "Plan B. Then we try again.",
        "World War I. The war ended.",
        "Smith, J. and Doe, K. (2020)",
        "Written by J. van der Berg.",
        "Uses type A. batteries.",
        "& B. Jones wrote it.",
        "3 A. Smith wrote it.",
        "版本 A. It follows.",
        "Ask **Robert** C. Martin for help.",
        "Ask [Robert](url) C. Martin for help.",
        "Ask <em>Robert</em> C. Martin for help.",
        "Ask &nbsp;Robert C. Martin for help.",
        "Ask Robert\u{a0}C. Martin for help.",
        "For example, J. Smith showed that it works.",
        "Thanks to our contributors: A. Smith and Robert B. Jones.",
        "We asked the editor; A. Smith replied.",
        "We asked the **editor,** J. Smith, to reply.",
        "Edit config.toml B. Then retry.",
    ] {
        for require_sentence_capital in [true, false] {
            let options = ReflowOptions {
                line_length: 0,
                sentence_per_line: true,
                require_sentence_capital,
                ..Default::default()
            };
            assert_eq!(reflow_line(input, &options), [input], "{input:?}");
        }
    }
    for require_sentence_capital in [true, false] {
        let options = ReflowOptions {
            require_sentence_capital,
            ..sentence_per_line_options()
        };
        // Test the sentence detector across source breaks. Document joining is
        // covered by the CLI and MD013 rule tests, whose paragraph collector
        // differs from the low-level reflow_markdown wrapper.
        for input in [
            "The book by Robert C.\nMartin is a classic.",
            "Uses type A.\nbatteries.",
            "Written by J.\nvan der Berg.",
            "Written by J.\nK. Rowling.",
            // Code spans have no cased first character for this heuristic.
            "We choose option C. `rumdl` runs.",
        ] {
            assert_eq!(
                split_into_sentences(input, None, require_sentence_capital, CjkSoftBreak::Space),
                [input],
                "{input:?}"
            );
        }
        for first in ["It ended.", "It ended.\"", "It **ended.**", "It ended.[^1]"] {
            let input = format!("{first} A. Smith wrote it.");
            assert_eq!(
                reflow_line(&input, &options),
                [first, "A. Smith wrote it."],
                "{input:?}"
            );
        }
    }
}

#[test]
fn single_letter_context_retains_explicit_abbreviations_and_documents_ambiguity() {
    let options = ReflowOptions {
        abbreviations: Some(vec!["B".to_string()]),
        ..sentence_per_line_options()
    };
    let input = "We choose plan B. Then we retry.";
    assert_eq!(reflow_line(input, &options), [input]);

    // Lowercase words before names and technical labels have the same local shape.
    // Without a surname dictionary, the lowercase context wins in both cases.
    assert_eq!(
        reflow_line("The book was edited by A. Smith in 2020.", &sentence_per_line_options()),
        ["The book was edited by A.", "Smith in 2020."]
    );
    assert_eq!(
        reflow_line("Visit the J. Paul Getty Museum.", &sentence_per_line_options()),
        ["Visit the J.", "Paul Getty Museum."]
    );
}

#[test]
fn test_relaxed_sentences_decimal_not_split() {
    let options = ReflowOptions {
        line_length: 0,
        sentence_per_line: true,
        require_sentence_capital: false,
        ..Default::default()
    };

    // Decimal numbers should NOT be treated as sentence boundaries
    let input = "The value is 3.14 and it matters. check it.";
    let result = reflow_line(input, &options);

    // "3.14" has no space after the period so it won't trigger
    assert_eq!(result.len(), 2, "Decimals should not split: {result:?}");
    assert_eq!(result[0], "The value is 3.14 and it matters.");
    assert_eq!(result[1], "check it.");
}

#[test]
fn test_relaxed_sentences_issue_514_exact_case() {
    let options = ReflowOptions {
        line_length: 0,
        sentence_per_line: true,
        require_sentence_capital: false,
        ..Default::default()
    };

    // Exact reproduction case from issue #514
    let input = "lets write a whole bunch of words to make a sentence and then lets add some periods some places without capitalization after them. like this we can see if it works or not. we can also test it again and again and then try another one with capitalization. Like this one probably will work correctly, based on my understanding";
    let result = reflow_line(input, &options);

    assert_eq!(result.len(), 4, "Should split into 4 sentences: {result:?}");
    assert!(result[0].ends_with("after them."), "First sentence: {}", result[0]);
    assert!(result[1].ends_with("works or not."), "Second sentence: {}", result[1]);
    assert!(result[2].ends_with("capitalization."), "Third sentence: {}", result[2]);
    assert!(result[3].starts_with("Like this"), "Fourth sentence: {}", result[3]);
}

#[test]
fn test_require_sentence_capital_preserves_old_behavior() {
    let options = ReflowOptions {
        line_length: 0,
        sentence_per_line: true,
        require_sentence_capital: true,
        ..Default::default()
    };

    // In strict mode, lowercase after period should NOT split
    let input = "first sentence. second sentence. Third sentence.";
    let result = reflow_line(input, &options);

    // Only "sentence. Third" should split (uppercase T)
    assert_eq!(
        result.len(),
        2,
        "Strict mode should only split at uppercase: {result:?}"
    );
    assert!(
        result[1].starts_with("Third"),
        "Second line should start with Third: {result:?}"
    );
}

#[test]
fn test_relaxed_sentences_fig_no_abbreviations() {
    let options = ReflowOptions {
        line_length: 0,
        sentence_per_line: true,
        require_sentence_capital: false,
        ..Default::default()
    };

    // "fig." and "no." should NOT split — they're in the abbreviation list
    let input = "See fig. 3 for details and no. 5 for more. then continue reading.";
    let result = reflow_line(input, &options);

    assert_eq!(result.len(), 2, "fig. and no. should not split: {result:?}");
    assert!(result[0].contains("fig. 3"), "fig. should stay: {result:?}");
    assert!(result[0].contains("no. 5"), "no. should stay: {result:?}");
}

#[test]
fn test_relaxed_sentences_semantic_line_breaks() {
    let options = ReflowOptions {
        line_length: 80,
        sentence_per_line: false,
        semantic_line_breaks: true,
        require_sentence_capital: false,
        ..Default::default()
    };

    // Semantic line breaks should also respect relaxed sentence detection
    let input = "first sentence is here. second sentence follows it. Third sentence too.";
    let result = reflow_line(input, &options);

    assert!(
        result.len() >= 3,
        "Semantic should split at all sentence boundaries: {result:?}"
    );
}

// =============================================================================
// Checkbox / task list item reflow tests (issue #529)
// =============================================================================

/// Helper to create options that force wrapping at a given line length.
fn reflow_options_at(line_length: usize) -> ReflowOptions {
    ReflowOptions {
        line_length,
        ..Default::default()
    }
}

/// Helper to create semantic-line-break options at a given line length.
fn semantic_options_at(line_length: usize) -> ReflowOptions {
    ReflowOptions {
        line_length,
        break_on_sentences: true,
        semantic_line_breaks: true,
        require_sentence_capital: true,
        ..Default::default()
    }
}

#[test]
fn test_checkbox_list_continuation_indent_unchecked() {
    // Core bug: `- [ ] long text` should produce continuation lines indented
    // to align under the text content (6 spaces for `- [ ] `).
    let options = reflow_options_at(40);
    let input = "- [ ] This is a checkbox item that is long enough to require wrapping\n";
    let result = reflow_markdown(input, &options);

    let lines: Vec<&str> = result.lines().collect();
    assert!(lines.len() >= 2, "Should wrap into multiple lines. Got: {result:?}");

    // First line must start with the checkbox marker
    assert!(
        lines[0].starts_with("- [ ] "),
        "First line must start with '- [ ] '. Got: {:?}",
        lines[0]
    );

    // Continuation lines must be indented 6 spaces (width of `- [ ] `)
    for line in &lines[1..] {
        assert!(
            line.starts_with("      "),
            "Continuation line must be indented 6 spaces to align under checkbox content. Got: {line:?}"
        );
        // Must not be indented more than 6 spaces
        let trimmed = line.trim_start();
        let indent = line.len() - trimmed.len();
        assert_eq!(
            indent, 6,
            "Continuation indent should be exactly 6 spaces. Got {indent} in: {line:?}"
        );
    }
}

#[test]
fn test_checkbox_list_continuation_indent_checked() {
    // Same test but with `[x]` (checked state)
    let options = reflow_options_at(40);
    let input = "- [x] This is a completed checkbox item that is long enough to require wrapping\n";
    let result = reflow_markdown(input, &options);

    let lines: Vec<&str> = result.lines().collect();
    assert!(lines.len() >= 2, "Should wrap. Got: {result:?}");

    assert!(
        lines[0].starts_with("- [x] "),
        "First line must preserve checked state. Got: {:?}",
        lines[0]
    );

    for line in &lines[1..] {
        let indent = line.len() - line.trim_start().len();
        assert_eq!(
            indent, 6,
            "Continuation indent should be 6 for '- [x] '. Got {indent} in: {line:?}"
        );
    }
}

#[test]
fn test_checkbox_list_continuation_indent_uppercase_x() {
    // `[X]` (uppercase) must also be handled
    let options = reflow_options_at(40);
    let input = "- [X] This is a completed checkbox item that is long enough to require wrapping\n";
    let result = reflow_markdown(input, &options);

    let lines: Vec<&str> = result.lines().collect();
    assert!(lines.len() >= 2, "Should wrap. Got: {result:?}");

    assert!(
        lines[0].starts_with("- [X] "),
        "First line must preserve uppercase X. Got: {:?}",
        lines[0]
    );

    for line in &lines[1..] {
        let indent = line.len() - line.trim_start().len();
        assert_eq!(
            indent, 6,
            "Continuation indent should be 6 for '- [X] '. Got {indent} in: {line:?}"
        );
    }
}

#[test]
fn test_checkbox_list_with_star_marker() {
    // Checkbox with `*` marker instead of `-`
    let options = reflow_options_at(40);
    let input = "* [ ] This is a checkbox item that is long enough to require wrapping\n";
    let result = reflow_markdown(input, &options);

    let lines: Vec<&str> = result.lines().collect();
    assert!(lines.len() >= 2, "Should wrap. Got: {result:?}");

    assert!(
        lines[0].starts_with("* [ ] "),
        "First line must preserve '* [ ]' marker. Got: {:?}",
        lines[0]
    );

    for line in &lines[1..] {
        let indent = line.len() - line.trim_start().len();
        assert_eq!(
            indent, 6,
            "Continuation indent should be 6 for '* [ ] '. Got {indent} in: {line:?}"
        );
    }
}

#[test]
fn test_checkbox_list_with_plus_marker() {
    // Checkbox with `+` marker
    let options = reflow_options_at(40);
    let input = "+ [ ] This is a checkbox item that is long enough to require wrapping\n";
    let result = reflow_markdown(input, &options);

    let lines: Vec<&str> = result.lines().collect();
    assert!(lines.len() >= 2, "Should wrap. Got: {result:?}");

    assert!(
        lines[0].starts_with("+ [ ] "),
        "First line must preserve '+ [ ]' marker. Got: {:?}",
        lines[0]
    );

    for line in &lines[1..] {
        let indent = line.len() - line.trim_start().len();
        assert_eq!(
            indent, 6,
            "Continuation indent should be 6 for '+ [ ] '. Got {indent} in: {line:?}"
        );
    }
}

#[test]
fn test_checkbox_list_indented_nested() {
    // Nested checkbox list: `  - [ ] text` (2-space indent)
    // Content starts at position 8 (2 + 6)
    let options = reflow_options_at(40);
    let input = "  - [ ] This nested checkbox item is long enough to need wrapping here\n";
    let result = reflow_markdown(input, &options);

    let lines: Vec<&str> = result.lines().collect();
    assert!(lines.len() >= 2, "Should wrap. Got: {result:?}");

    assert!(
        lines[0].starts_with("  - [ ] "),
        "First line must preserve indent + checkbox. Got: {:?}",
        lines[0]
    );

    for line in &lines[1..] {
        let indent = line.len() - line.trim_start().len();
        assert_eq!(
            indent, 8,
            "Continuation indent should be 8 for '  - [ ] '. Got {indent} in: {line:?}"
        );
    }
}

#[test]
fn test_checkbox_list_existing_continuation_collected() {
    // A checkbox item with an existing continuation line should be collected
    // and reflowed together, then re-indented correctly.
    let options = reflow_options_at(60);
    let input = "- [ ] First part of the text.\n      Second part continues here and goes on.\n";
    let result = reflow_markdown(input, &options);

    let lines: Vec<&str> = result.lines().collect();

    // First line must start with checkbox
    assert!(
        lines[0].starts_with("- [ ] "),
        "First line must start with checkbox. Got: {:?}",
        lines[0]
    );

    // Any continuation lines must have 6-space indent
    for line in &lines[1..] {
        if !line.trim().is_empty() {
            let indent = line.len() - line.trim_start().len();
            assert_eq!(
                indent, 6,
                "Continuation must be indented 6 spaces. Got {indent} in: {line:?}"
            );
        }
    }
}

#[test]
fn test_checkbox_list_does_not_strip_to_zero_indent() {
    // The exact bug from issue #529: continuation should NOT have zero indent
    let options = reflow_options_at(80);
    let input = "- [ ] whatever long line which goes on and on and on and on and on and on and on and on and on and on.\n      A continuation line which should get formatted with proper indentation.\n";
    let result = reflow_markdown(input, &options);

    let lines: Vec<&str> = result.lines().collect();

    for (i, line) in lines.iter().enumerate() {
        if i == 0 {
            continue;
        }
        if line.trim().is_empty() {
            continue;
        }
        // The bug produced 0-indent continuation lines
        assert!(
            !line.starts_with(|c: char| c.is_alphabetic()),
            "Continuation line must NOT start at column 0. Got: {line:?}"
        );
        let indent = line.len() - line.trim_start().len();
        assert_eq!(indent, 6, "Continuation must be indented 6. Got {indent} in: {line:?}");
    }
}

#[test]
fn test_checkbox_list_line_length_accounts_for_checkbox() {
    // When calculating effective line length for reflow, the full prefix
    // `- [ ] ` (6 chars) must be subtracted, not just `- ` (2 chars).
    // With line_length=30, effective content width should be 24 chars (30-6).
    let options = reflow_options_at(30);
    let input = "- [ ] Word word word word word word word word\n";
    let result = reflow_markdown(input, &options);

    let lines: Vec<&str> = result.lines().collect();

    for line in &lines {
        assert!(
            line.len() <= 32, // small tolerance for word boundaries
            "Line exceeds target length (accounting for checkbox prefix). Line len={}, line: {line:?}",
            line.len()
        );
    }
}

#[test]
fn test_checkbox_short_content_no_wrap() {
    // A checkbox item that fits on one line should not be wrapped
    let options = reflow_options_at(80);
    let input = "- [ ] Short task\n";
    let result = reflow_markdown(input, &options);

    assert_eq!(
        result.trim(),
        "- [ ] Short task",
        "Short checkbox should remain single line. Got: {result:?}"
    );
}

#[test]
fn test_checkbox_preserves_check_state_after_reflow() {
    // After reflowing, the checkbox state must not be altered
    let options = reflow_options_at(40);

    for marker in &["[ ]", "[x]", "[X]"] {
        let input = format!("- {marker} This is a long task item that needs to be wrapped across lines\n");
        let result = reflow_markdown(&input, &options);

        assert!(
            result.starts_with(&format!("- {marker} ")),
            "Checkbox state '{marker}' must be preserved. Got: {result:?}"
        );
    }
}

#[test]
fn test_checkbox_multiple_items_each_indented_correctly() {
    // Multiple checkbox items in sequence: each one should get independent
    // correct continuation indentation.
    let options = reflow_options_at(40);
    let input = "\
- [ ] First task which is long enough to require wrapping across lines
- [x] Second task which is also long enough to require wrapping across lines
- [ ] Third short task
";
    let result = reflow_markdown(input, &options);

    let mut current_marker: Option<&str> = None;
    for line in result.lines() {
        if line.starts_with("- [") {
            current_marker = Some(if line.starts_with("- [ ]") { "- [ ] " } else { "- [x] " });
        } else if !line.trim().is_empty() {
            let indent = line.len() - line.trim_start().len();
            assert_eq!(
                indent, 6,
                "Continuation of {current_marker:?} must be indented 6. Got {indent} in: {line:?}",
            );
        }
    }
}

#[test]
fn test_checkbox_semantic_line_breaks() {
    // Semantic line breaks mode should also respect checkbox continuation indent
    let options = semantic_options_at(120);
    let input =
        "- [ ] First sentence of the task. Second sentence continues the description. Third sentence wraps up.\n";
    let result = reflow_markdown(input, &options);

    let lines: Vec<&str> = result.lines().collect();

    assert!(
        lines[0].starts_with("- [ ] "),
        "First line must have checkbox. Got: {:?}",
        lines[0]
    );

    for line in &lines[1..] {
        if !line.trim().is_empty() {
            let indent = line.len() - line.trim_start().len();
            assert_eq!(
                indent, 6,
                "Semantic continuation must be indented 6. Got {indent} in: {line:?}"
            );
        }
    }
}

#[test]
fn test_checkbox_mixed_with_regular_list_items() {
    // Regular list items should still use 2-space indent, checkbox items 6-space
    let options = reflow_options_at(40);
    let input = "\
- Regular item that is long enough to need wrapping across multiple lines
- [ ] Checkbox item that is also long enough to need wrapping across lines
- Another regular item that is long enough to wrap
";
    let result = reflow_markdown(input, &options);

    let mut expect_checkbox_continuation = false;
    for line in result.lines() {
        if line.starts_with("- [ ]") || line.starts_with("- [x]") {
            expect_checkbox_continuation = true;
        } else if line.starts_with("- ") {
            expect_checkbox_continuation = false;
        } else if !line.trim().is_empty() {
            let indent = line.len() - line.trim_start().len();
            if expect_checkbox_continuation {
                assert_eq!(
                    indent, 6,
                    "Checkbox continuation should be 6 spaces. Got {indent} in: {line:?}"
                );
            } else {
                assert_eq!(
                    indent, 2,
                    "Regular list continuation should be 2 spaces. Got {indent} in: {line:?}"
                );
            }
        }
    }
}

#[test]
fn test_checkbox_not_confused_with_link_reference() {
    // `[x]` at start of content (not after a list marker) should not be
    // treated as a checkbox. Only `- [ ]` / `- [x]` / `* [ ]` etc.
    let options = reflow_options_at(40);
    let input = "- Start with bracket [x] in the middle of a long list item text\n";
    let result = reflow_markdown(input, &options);

    let lines: Vec<&str> = result.lines().collect();

    // This is a regular list item, continuation should be 2 spaces
    for line in &lines[1..] {
        if !line.trim().is_empty() {
            let indent = line.len() - line.trim_start().len();
            assert_eq!(
                indent, 2,
                "Non-checkbox list continuation should be 2 spaces. Got {indent} in: {line:?}"
            );
        }
    }
}

#[test]
fn test_checkbox_ordered_list_continuation_indent() {
    // GFM task lists work with ordered lists too: `1. [ ] task`
    // Content starts at position 7 (after `1. [ ] `), so continuation should be 7.
    let options = reflow_options_at(40);
    let input = "1. [ ] This is an ordered checkbox item that is long enough to need wrapping\n";
    let result = reflow_markdown(input, &options);

    let lines: Vec<&str> = result.lines().collect();
    assert!(lines.len() >= 2, "Should wrap. Got: {result:?}");

    assert!(
        lines[0].starts_with("1. [ ] "),
        "First line must start with '1. [ ] '. Got: {:?}",
        lines[0]
    );

    for line in &lines[1..] {
        if !line.trim().is_empty() {
            let indent = line.len() - line.trim_start().len();
            assert_eq!(
                indent, 7,
                "Ordered checkbox continuation should be 7 spaces (for '1. [ ] '). Got {indent} in: {line:?}"
            );
        }
    }
}

#[test]
fn test_ordered_list_without_checkbox_unchanged() {
    // Regular ordered list (no checkbox) should still use normal indent
    let options = reflow_options_at(40);
    let input = "1. This is an ordered list item that is long enough to need wrapping\n";
    let result = reflow_markdown(input, &options);

    let lines: Vec<&str> = result.lines().collect();

    for line in &lines[1..] {
        if !line.trim().is_empty() {
            let indent = line.len() - line.trim_start().len();
            assert_eq!(
                indent, 3,
                "Regular ordered list continuation should be 3 spaces. Got {indent} in: {line:?}"
            );
        }
    }
}

#[test]
fn test_checkbox_multi_digit_ordered_list() {
    // `10. [ ] task` — multi-digit number, content at position 9 (after `10. [ ] `)
    let options = reflow_options_at(40);
    let input = "10. [ ] This is a multi-digit ordered checkbox item long enough to wrap\n";
    let result = reflow_markdown(input, &options);

    let lines: Vec<&str> = result.lines().collect();
    assert!(lines.len() >= 2, "Should wrap. Got: {result:?}");

    assert!(
        lines[0].starts_with("10. [ ] "),
        "First line must start with '10. [ ] '. Got: {:?}",
        lines[0]
    );

    for line in &lines[1..] {
        if !line.trim().is_empty() {
            let indent = line.len() - line.trim_start().len();
            assert_eq!(
                indent, 8,
                "Multi-digit ordered checkbox continuation should be 8 spaces (for '10. [ ] '). Got {indent} in: {line:?}"
            );
        }
    }
}

#[test]
fn test_checkbox_idempotent_reflow() {
    // Reflowing an already-correctly-formatted checkbox should produce identical output
    let options = reflow_options_at(50);
    let input = "- [ ] First part of the task\n      continues on this line\n";
    let result1 = reflow_markdown(input, &options);
    let result2 = reflow_markdown(&result1, &options);

    assert_eq!(
        result1, result2,
        "Reflow should be idempotent.\nFirst:  {result1:?}\nSecond: {result2:?}"
    );
}

#[test]
fn test_checkbox_with_inline_code() {
    // Checkbox items with inline code should still get correct indent
    let options = reflow_options_at(40);
    let input = "- [ ] Run `cargo test` and verify that all tests pass successfully\n";
    let result = reflow_markdown(input, &options);

    let lines: Vec<&str> = result.lines().collect();
    if lines.len() >= 2 {
        for line in &lines[1..] {
            if !line.trim().is_empty() {
                let indent = line.len() - line.trim_start().len();
                assert_eq!(
                    indent, 6,
                    "Checkbox + code continuation should be 6 spaces. Got {indent} in: {line:?}"
                );
            }
        }
    }
}

#[test]
fn test_checkbox_no_content_after_marker() {
    // `- [ ]` with no text after — should not panic or produce garbage
    let options = reflow_options_at(80);
    let input = "- [ ]\n";
    let result = reflow_markdown(input, &options);

    assert_eq!(
        result.trim(),
        "- [ ]",
        "Empty checkbox should pass through unchanged. Got: {result:?}"
    );
}

#[test]
fn test_checkbox_lazy_continuation_with_low_indent() {
    // The exact scenario from issue #529: continuation line has only 3 spaces,
    // which is less than the checkbox content start (6). The reflow must still
    // collect it as a continuation (lazy continuation) and output with correct indent.
    let options = reflow_options_at(80);
    let input = "- [ ] whatever long line which goes on and on and on and on and on and on and on.\n   A continuation line which should get formatted with proper indentation.\n";
    let result = reflow_markdown(input, &options);

    // The continuation must NOT appear at column 0 (the original bug)
    assert!(
        !result.contains("\nA "),
        "Continuation must not appear at column 0. Got:\n{result}"
    );

    for (i, line) in result.lines().enumerate() {
        if i > 0 && !line.trim().is_empty() {
            let indent = line.len() - line.trim_start().len();
            assert_eq!(
                indent, 6,
                "Lazy continuation must be re-indented to 6 spaces. Got {indent} in: {line:?}"
            );
        }
    }
}

#[test]
fn test_checkbox_lazy_continuation_two_space_indent() {
    // Continuation with only 2 spaces (minimum for bullet list continuation)
    let options = reflow_options_at(40);
    let input = "- [ ] A checkbox item with long text here.\n  Continuation indented only two spaces.\n";
    let result = reflow_markdown(input, &options);

    // Must be collected and reflowed with proper 6-space indent
    for (i, line) in result.lines().enumerate() {
        if i > 0 && !line.trim().is_empty() {
            let indent = line.len() - line.trim_start().len();
            assert_eq!(
                indent, 6,
                "2-space lazy continuation must be re-indented to 6. Got {indent} in: {line:?}"
            );
        }
    }
}

#[test]
fn test_checkbox_lazy_continuation_idempotent() {
    // After fixing a lazily-indented continuation (2 spaces → 6 spaces),
    // a second reflow must produce identical output
    let options = reflow_options_at(50);
    let input = "- [ ] A checkbox item with long enough text to wrap.\n  Lazily indented continuation line.\n";
    let result1 = reflow_markdown(input, &options);
    let result2 = reflow_markdown(&result1, &options);

    assert_eq!(
        result1, result2,
        "Lazy continuation reflow must be idempotent.\nFirst:  {result1:?}\nSecond: {result2:?}"
    );

    // Verify the result actually has 6-space indent (not 2)
    for (i, line) in result1.lines().enumerate() {
        if i > 0 && !line.trim().is_empty() {
            let indent = line.len() - line.trim_start().len();
            assert_eq!(indent, 6, "Should have 6-space indent. Got {indent} in: {line:?}");
        }
    }
}

#[test]
fn test_checkbox_no_trailing_space_after_brackets() {
    // `- [ ]text` (no space after brackets) is NOT a valid GFM task list item
    // It should be treated as regular content after bullet marker
    let options = reflow_options_at(40);
    let input = "- [ ]text that is long enough to need to be wrapped across multiple lines here\n";
    let result = reflow_markdown(input, &options);

    let lines: Vec<&str> = result.lines().collect();

    // Should be treated as regular bullet item with 2-space continuation
    for line in &lines[1..] {
        if !line.trim().is_empty() {
            let indent = line.len() - line.trim_start().len();
            assert_eq!(
                indent, 2,
                "Invalid checkbox (no space) should use regular 2-space indent. Got {indent} in: {line:?}"
            );
        }
    }
}

#[test]
fn test_checkbox_invalid_marker_content() {
    // `- [X]` without space is not a checkbox — but `- [X] ` with space is.
    // Also test `- [y] ` — only space, x, X are valid checkbox states
    let options = reflow_options_at(40);
    let input = "- [y] This has an invalid checkbox state that is long enough to wrap across lines\n";
    let result = reflow_markdown(input, &options);

    let lines: Vec<&str> = result.lines().collect();

    // `[y]` is not a valid checkbox, should be treated as regular content
    for line in &lines[1..] {
        if !line.trim().is_empty() {
            let indent = line.len() - line.trim_start().len();
            assert_eq!(
                indent, 2,
                "Invalid checkbox char should use regular 2-space indent. Got {indent} in: {line:?}"
            );
        }
    }
}

#[test]
fn test_checkbox_idempotent_reflow_with_ordered_list() {
    // Idempotency for ordered list checkboxes
    let options = reflow_options_at(50);
    let input = "1. [ ] First part of this task\n       continues on this line here\n";
    let result1 = reflow_markdown(input, &options);
    let result2 = reflow_markdown(&result1, &options);

    assert_eq!(
        result1, result2,
        "Ordered checkbox reflow should be idempotent.\nFirst:  {result1:?}\nSecond: {result2:?}"
    );
}

#[test]
fn test_reflow_markdown_checkbox_with_max_list_indent() {
    // When max_list_continuation_indent is set (mkdocs), checkbox items should
    // cap continuation indent at the specified value
    let options = ReflowOptions {
        line_length: 60,
        max_list_continuation_indent: Some(4),
        ..ReflowOptions::default()
    };

    let input = "- [ ] This checkbox item has a long description that needs wrapping to multiple lines.\n";
    let result = reflow_markdown(input, &options);

    // Continuation should be 4-space, not 6-space (content-aligned)
    for line in result.lines().skip(1) {
        if !line.is_empty() {
            let indent = line.len() - line.trim_start().len();
            assert_eq!(
                indent, 4,
                "Checkbox with max_list_indent=4 should use 4-space continuation, got {indent} in: {line:?}"
            );
        }
    }
}

#[test]
fn test_reflow_markdown_nested_checkbox_with_max_list_indent() {
    // Nested checkbox items should apply max_list_indent relative to nesting level
    let options = ReflowOptions {
        line_length: 60,
        max_list_continuation_indent: Some(4),
        ..ReflowOptions::default()
    };

    let input = "- Parent\n    - [ ] Nested checkbox with a long description that needs wrapping to multiple lines.\n";
    let result = reflow_markdown(input, &options);

    for line in result.lines() {
        // Find continuation lines of the nested checkbox (indented, not a list marker)
        if line.starts_with("        ") && !line.trim_start().starts_with('-') {
            let indent = line.len() - line.trim_start().len();
            assert_eq!(
                indent, 8,
                "Nested checkbox with max_list_indent=4 should use 8-space (4 nesting + 4), got {indent} in: {line:?}"
            );
        }
    }
}

// =============================================================================
// Parenthetical boundary splitting in semantic line breaks (issue #549)
// =============================================================================

/// Options for semantic line breaks at the given line length, matching a
/// typical user configuration.
fn semantic_slb(line_length: usize) -> ReflowOptions {
    ReflowOptions {
        line_length,
        semantic_line_breaks: true,
        require_sentence_capital: true,
        ..Default::default()
    }
}

#[test]
fn test_slb_parenthetical_exact_example_from_issue() {
    // The example from issue #549.  The second sentence is 175 chars; with
    // line_length=120 the critical requirement is that the split happens at the
    // parenthetical boundary (before the `(`), not at the comma inside
    // "(traefik, ...)".  At line_length=120 the rest "(traefik, see
    // `docker-compose.yml`) and the app…deployed:" is 119 chars and fits on
    // one line, so no further split is needed — but the parenthetical must be
    // intact, not broken at its internal comma.
    let options = semantic_slb(120);
    let input = "You can also run the whole stack in docker-compose. \
                 This has the advantage that the app runs behind a proxy \
                 (traefik, see `docker-compose.yml`) and the app will be \
                 available under a host and path prefix, similar as if deployed:";
    let result = reflow_line(input, &options);

    // First sentence on its own line.
    assert!(
        result[0].contains("docker-compose."),
        "First sentence must be first line. Got:\n{result:#?}"
    );
    // No line must contain a mid-paren split (e.g. ending at "proxy (traefik,").
    for line in &result {
        assert!(
            !line.ends_with("(traefik,"),
            "Must not split inside the parenthetical at the comma. Got line: {line:?}"
        );
    }
    // The full parenthetical group must appear on one line somewhere.
    assert!(
        result.iter().any(|l| l.contains("(traefik, see `docker-compose.yml`)")),
        "The parenthetical must be intact on a single line. Got:\n{result:#?}"
    );
}

#[test]
fn test_slb_parenthetical_full_isolation_shorter_limit() {
    // At line_length=90 the continuation after the closing ')' also exceeds
    // the limit, so Strategy 1 fires and isolates the parenthetical on its own
    // line, yielding the four-line output the issue author described.
    let options = semantic_slb(90);
    let input = "You can also run the whole stack in docker-compose. \
                 This has the advantage that the app runs behind a proxy \
                 (traefik, see `docker-compose.yml`) and the app will be \
                 available under a host and path prefix, similar as if deployed:";
    let result = reflow_line(input, &options);

    // The parenthetical must be its own line.
    assert!(
        result.iter().any(|l| l.trim() == "(traefik, see `docker-compose.yml`)"),
        "Parenthetical must be isolated when continuation also exceeds limit. Got:\n{result:#?}"
    );
    // The line immediately before the parenthetical must end with "proxy".
    let paren_idx = result
        .iter()
        .position(|l| l.trim() == "(traefik, see `docker-compose.yml`)")
        .unwrap();
    assert!(
        paren_idx > 0 && result[paren_idx - 1].trim().ends_with("proxy"),
        "The line before the parenthetical must end with 'proxy'. Got:\n{result:#?}"
    );
}

#[test]
fn test_slb_single_word_paren_not_split() {
    // A single-word parenthetical like "(optional)" must never trigger a
    // parenthetical split — it is too short to be meaningful as its own line.
    let options = semantic_slb(60);
    let input = "This configures the feature (optional) and enables the extended functionality for your project.";
    let result = reflow_line(input, &options);

    // "(optional)" must not appear as a standalone line.
    assert!(
        !result.iter().any(|l| l.trim() == "(optional)"),
        "Single-word parens must not be isolated. Got:\n{result:#?}"
    );
}

#[test]
fn test_slb_multi_word_paren_split_before_open() {
    // A multi-word parenthetical in the middle of a long line should cause a
    // break just before the '('.
    let options = semantic_slb(50);
    let input = "The system supports multiple backends (Redis, Memcached) for caching purposes.";
    let result = reflow_line(input, &options);

    // Some line must end just before the parenthetical.
    assert!(
        result.iter().any(|l| l.trim().ends_with("backends")),
        "Line must break before '('. Got:\n{result:#?}"
    );
    // The parenthetical must start its own line.
    assert!(
        result.iter().any(|l| l.trim().starts_with("(Redis,")),
        "Parenthetical must start a new line. Got:\n{result:#?}"
    );
}

#[test]
fn test_slb_leading_parenthetical_split_after_close() {
    // When a line produced by a prior split begins with '(', the whole group
    // must be isolated and the continuation placed on the next line.
    let options = semantic_slb(80);
    // Craft a line that starts with a multi-word paren group followed by more text.
    let input = "(traefik, see `docker-compose.yml`) and the app will be available \
                 under a host and path prefix, similar as if deployed:";
    let result = reflow_line(input, &options);

    // First line must be the parenthetical itself.
    assert_eq!(
        result[0].trim(),
        "(traefik, see `docker-compose.yml`)",
        "Leading parenthetical must be first line. Got:\n{result:#?}"
    );
    // Must have at least two lines total.
    assert!(result.len() >= 2, "Must produce at least 2 lines. Got:\n{result:#?}");
}

#[test]
fn test_slb_comma_inside_parens_not_clause_split() {
    // Commas inside a parenthetical must not be used as clause split points.
    // The split should happen at the paren boundary, not at the comma.
    let options = semantic_slb(60);
    let input = "The cluster supports several storage drivers (overlay2, devicemapper, btrfs) \
                 and each has different performance characteristics.";
    let result = reflow_line(input, &options);

    // No line must end with a comma that is inside the paren group, like "overlay2,"
    for line in &result {
        let trimmed = line.trim();
        assert!(
            !(trimmed.ends_with("(overlay2,") || trimmed.ends_with("overlay2,")),
            "Must not split inside parenthetical at comma. Got line: {line:?}\nFull:\n{result:#?}"
        );
    }
    // The complete parenthetical group must appear intact on one line.
    assert!(
        result.iter().any(|l| l.contains("(overlay2, devicemapper, btrfs)")),
        "Parenthetical group must remain on one line. Got:\n{result:#?}"
    );
}

#[test]
fn test_slb_comma_outside_parens_still_clause_splits() {
    // Commas OUTSIDE parentheticals must still be valid clause split points.
    let options = semantic_slb(50);
    let input = "First clause, second clause that is long enough to require wrapping here.";
    let result = reflow_line(input, &options);

    // Must split somewhere — the comma outside parens is a valid break.
    assert!(
        result.len() > 1,
        "Comma outside parens must still be a split point. Got:\n{result:#?}"
    );
}

#[test]
fn test_slb_nested_parens_treated_as_unit() {
    // A parenthetical containing nested parens must be kept as a single unit.
    let options = semantic_slb(50);
    let input = "See the function signature (foo(bar, baz) returns nothing) for the details.";
    let result = reflow_line(input, &options);

    // The outer parenthetical must not be split mid-group.
    let paren_lines: Vec<&String> = result.iter().filter(|l| l.contains("foo(bar")).collect();
    assert!(
        !paren_lines.is_empty(),
        "Parenthetical must appear in output. Got:\n{result:#?}"
    );
    // Every line that contains the start of the paren group must also contain its end.
    for line in paren_lines {
        let open_count = line.chars().filter(|&c| c == '(').count();
        let close_count = line.chars().filter(|&c| c == ')').count();
        assert_eq!(
            open_count, close_count,
            "Nested parens must be balanced on the same line. Got line: {line:?}"
        );
    }
}

#[test]
fn test_slb_paren_inside_link_not_split_point() {
    // Parentheses that are part of markdown link syntax must not be treated as
    // parenthetical split points.
    let options = semantic_slb(60);
    let input = "Visit [the documentation](https://example.com/docs) for more details \
                 and comprehensive usage examples.";
    let result = reflow_line(input, &options);

    // The link must be preserved intact on a single line.
    assert!(
        result
            .iter()
            .any(|l| l.contains("[the documentation](https://example.com/docs)")),
        "Link parens must not trigger a split. Got:\n{result:#?}"
    );
}

#[test]
fn test_slb_paren_inside_code_span_not_split_point() {
    // Parentheses inside inline code must not be treated as split points.
    let options = semantic_slb(60);
    let input = "Call the function with `connect(host, port)` to establish a connection \
                 to the remote server endpoint.";
    let result = reflow_line(input, &options);

    // The code span must be preserved intact.
    assert!(
        result.iter().any(|l| l.contains("`connect(host, port)`")),
        "Code-span parens must not trigger a split. Got:\n{result:#?}"
    );
}

#[test]
fn test_slb_short_paren_abbreviations_not_split() {
    // Zero-or-one-word parentheticals have no space inside and must never
    // trigger a parenthetical split (the ≥2-word threshold is not met).
    let options = semantic_slb(50);
    for abbr in &["(e.g.)", "(i.e.)", "(2024)", "(optional)"] {
        let input = format!("This feature is useful {abbr} for processing large amounts of data efficiently.");
        let result = reflow_line(&input, &options);
        assert!(
            !result.iter().any(|l| l.trim() == *abbr),
            "Single-word paren {abbr:?} must not be isolated. Got:\n{result:#?}"
        );
    }
}

#[test]
fn test_slb_two_word_paren_stays_with_the_text_before_it() {
    let options = semantic_slb(50);
    let input = "This feature is useful (see above) for processing large amounts of data efficiently.";
    assert_eq!(
        reflow_line(input, &options),
        [
            "This feature is useful (see above)",
            "for processing large amounts of data efficiently.",
        ]
    );
}

#[test]
fn test_slb_parenthetical_with_code_span_inside() {
    // A multi-word parenthetical that contains an inline code span should be
    // isolated on its own line — the inner code parens must not interfere.
    let options = semantic_slb(80);
    let input = "The proxy is configurable (see `traefik.toml` for details) \
                 and supports multiple backends in production environments.";
    let result = reflow_line(input, &options);

    // The parenthetical must be on its own line.
    assert!(
        result.iter().any(|l| l.trim().starts_with("(see `traefik.toml`")),
        "Parenthetical with code span must be isolated. Got:\n{result:#?}"
    );
}

#[test]
fn test_slb_trailing_comma_stays_with_paren() {
    // When ')' is immediately followed by ',' (or other clause punctuation),
    // the punctuation must stay on the same line as the closing ')' so that
    // the continuation line does not start with a bare comma.
    let options = semantic_slb(60);
    let input = "rumdl loads configuration from config files \
                 (with per-directory resolution when available), \
                 then applies CLI overrides on top.";
    let result = reflow_line(input, &options);

    for line in &result {
        assert!(
            !line.trim().starts_with(','),
            "No line must start with a bare comma. Got line: {line:?}\nFull:\n{result:#?}"
        );
    }
    // The line containing ')' must also carry the trailing comma.
    assert!(
        result.iter().any(|l| l.contains("),")),
        "Trailing comma must sit on the same line as the closing ')'. Got:\n{result:#?}"
    );
}

#[test]
fn test_slb_multiple_parentheticals_last_valid_used() {
    // When a line contains two multi-word parentheticals, the rightmost one
    // that fits within line_length should be the split point.
    let options = semantic_slb(80);
    let input = "First group (alpha, beta) and second group (gamma, delta, epsilon) continue here \
                 with more text.";
    let result = reflow_line(input, &options);

    // The result must have more than one line.
    assert!(result.len() > 1, "Should produce multiple lines. Got:\n{result:#?}");
    // No line should contain all the text.
    assert!(
        result.iter().all(|l| l.len() < input.len()),
        "Must actually split. Got:\n{result:#?}"
    );
}

#[test]
fn test_slb_break_word_inside_paren_not_split_point() {
    // Conjunctions like "and" inside a parenthetical must not trigger a
    // break-word split even when the parenthetical itself exceeds line_length
    // and falls through to that cascade stage.
    let options = semantic_slb(40);
    // The parenthetical "(foo and bar and baz)" spans 21 chars and the full
    // line exceeds 40.  split_at_parenthetical will split before '(' (the
    // preceding "Text with" is 9 chars, too short for MIN_SPLIT_RATIO=0.3*40=12).
    // The cascade falls to split_at_break_word, which must skip the "and"
    // inside the parens and only use the "and" OUTSIDE if it fits.
    let input = "Text with a clause (foo and bar and baz) then more text here.";
    let result = reflow_line(input, &options);

    // The parenthetical group must never be broken mid-way — all three
    // occurrences of its content must appear on the same line.
    let lines_with_foo: Vec<&String> = result.iter().filter(|l| l.contains("foo")).collect();
    assert!(
        !lines_with_foo.is_empty(),
        "Parenthetical content must appear in output. Got:\n{result:#?}"
    );
    for line in lines_with_foo {
        assert!(
            line.contains("foo") && line.contains("baz"),
            "foo and baz must be on the same line (paren not split). Got line: {line:?}\nFull:\n{result:#?}"
        );
    }
}

#[test]
fn test_slb_short_paren_stays_in_its_sentence() {
    let options = semantic_slb(80);
    for (input, expected) in [
        // A later clause break wins over the aside.
        (
            "The value is written as a number in the configuration file (e.g., `1`), and the tool reads it again on every run.",
            vec![
                "The value is written as a number in the configuration file (e.g., `1`),",
                "and the tool reads it again on every run.",
            ],
        ),
        // So does a break-word.
        (
            "The value is written as a number in the file (e.g., `1`) because the tool reads it again on every run.",
            vec![
                "The value is written as a number in the file (e.g., `1`)",
                "because the tool reads it again on every run.",
            ],
        ),
        // Before a plain word wrap, the aside is still the better break.
        (
            "The configured value is always written down in plain decimal notation (e.g., `1`) inside this file.",
            vec![
                "The configured value is always written down in plain decimal notation",
                "(e.g., `1`) inside this file.",
            ],
        ),
        // An earlier clause break is found past an aside that crosses the limit.
        (
            "When the value is a decimal number, it is always written down plainly here (e.g., `1`) inside this file.",
            vec![
                "When the value is a decimal number,",
                "it is always written down plainly here (e.g., `1`) inside this file.",
            ],
        ),
        // 24 columns is 30% of the limit, so this aside can stand alone.
        (
            "The value is written as a number in the file (see the section on types) because the tool reads it on every run.",
            vec![
                "The value is written as a number in the file",
                "(see the section on types) because the tool reads it on every run.",
            ],
        ),
    ] {
        let result = reflow_line(input, &options);
        assert_eq!(result, expected);
        assert_eq!(reflow_line(&result.join(" "), &options), expected);
    }
}

#[test]
fn test_slb_short_paren_after_a_leading_one_is_a_break_point() {
    let input = "(In short) the parser reads every configured input file from disk (hidden, nested ones) before linting starts.";
    assert_eq!(
        reflow_line(input, &semantic_slb(80)),
        [
            "(In short) the parser reads every configured input file from disk",
            "(hidden, nested ones) before linting starts.",
        ]
    );
}

#[test]
fn test_slb_break_that_would_be_folded_away_yields_to_the_next_choice() {
    // Breaking at the colon would start a list with `+`.
    let input = "Use the following shortcuts (see below): + to zoom in.";
    assert_eq!(
        reflow_line(input, &semantic_slb(50)),
        ["Use the following shortcuts", "(see below): + to zoom in."]
    );
    // Breaking after the backslash would make it a hard line break.
    let input = r"The shared files are always stored on drive C:\ (first choice) there.";
    assert_eq!(
        reflow_line(input, &semantic_slb(50)),
        [
            "The shared files are always stored on drive",
            r"C:\ (first choice) there.",
        ]
    );
    // An earlier break of the same kind is the next choice.
    for (input, expected) in [
        (
            "When editing your document, use these keys (see here): + to zoom in.",
            [
                "When editing your document,",
                "use these keys (see here): + to zoom in.",
            ],
        ),
        (
            r"Always keep the shared files because they live on drive C:\ because it is big.",
            [
                "Always keep the shared files",
                r"because they live on drive C:\ because it is big.",
            ],
        ),
    ] {
        assert_eq!(reflow_line(input, &semantic_slb(60)), expected);
    }
}

#[test]
fn test_slb_short_leading_paren_keeps_later_breaks() {
    let input = "(In short) The client loads the shared settings from every project directory (including hidden ones) by default.";
    assert_eq!(
        reflow_line(input, &semantic_slb(50)),
        [
            "(In short) The client loads the shared settings",
            "from every project directory",
            "(including hidden ones) by default.",
        ]
    );
}

#[test]
fn test_slb_word_wrap_keeps_fitting_parens_whole() {
    for (input, expected) in [
        // Too little text precedes the aside for a semantic break there.
        (
            "(In short) we (the three administrators of this server) agree.",
            vec!["(In short) we", "(the three administrators of this server) agree."],
        ),
        (
            "Yes we (the three, administrators of this small server) agree.",
            vec!["Yes we", "(the three, administrators of this small server)", "agree."],
        ),
        // The aside lies beyond the first wrapped line.
        (
            "The client loads the shared settings again from every project directory we have (including hidden ones) by default.",
            vec![
                "The client loads the shared settings again from",
                "every project directory we have",
                "(including hidden ones) by default.",
            ],
        ),
    ] {
        assert_eq!(reflow_line(input, &semantic_slb(50)), expected);
    }
}

#[test]
fn test_slb_word_wrap_keeps_a_fitting_paren_nested_in_an_oversized_one_whole() {
    for (input, expected) in [
        (
            "(In v2) use render(value (see docs) plus any other options) here.",
            vec![
                "(In v2) use render(value",
                "(see docs)",
                "plus any other options) here.",
            ],
        ),
        (
            "Now use render(value (one more, two) plus any other options) here.",
            vec![
                "Now use render(value",
                "(one more, two)",
                "plus any other options) here.",
            ],
        ),
    ] {
        assert_eq!(reflow_line(input, &semantic_slb(32)), expected);
    }
}

#[test]
fn test_slb_word_wrap_with_a_paren_never_isolates_a_dash_run() {
    for dashes in ["---", "--"] {
        let input = format!("Some existing text {dashes} internationalization (see here).");
        assert_eq!(
            reflow_line(&input, &semantic_slb(20)),
            [
                "Some existing",
                &format!("text {dashes}"),
                "internationalization",
                "(see here)."
            ]
        );
    }
}

#[test]
fn test_slb_escaped_parens_are_not_an_aside() {
    assert_eq!(
        reflow_line(r"The test \(item one, item two\) continues.", &semantic_slb(24)),
        [r"The test \(item one,", r"item two\) continues."]
    );
    // An escaped backslash leaves the parenthesis a delimiter.
    assert_eq!(
        reflow_line(r"The test x \\(item one, item two) goes on.", &semantic_slb(24)),
        ["The test x", r"\\(item one, item two)", "goes on."]
    );
    // An escaped parenthesis inside an aside does not close it.
    assert_eq!(
        reflow_line(
            r"When choosing an operator (e.g. \) or x) we should use caution in code.",
            &semantic_slb(50)
        ),
        [
            "When choosing an operator",
            r"(e.g. \) or x) we should use caution in code."
        ]
    );
    assert_eq!(
        reflow_line(
            r"When choosing an operator (e.g. \), x) we should use caution in code.",
            &semantic_slb(50)
        ),
        [
            "When choosing an operator",
            r"(e.g. \), x) we should use caution in code."
        ]
    );
}

#[test]
fn test_slb_word_wrap_with_a_paren_keeps_lone_punctuation_attached() {
    let input = "Voici le texte original ; les autres exemples (voir ici) seront fournis.";
    assert_eq!(
        reflow_line(input, &semantic_slb(23)),
        [
            "Voici le texte",
            "original ;",
            "les autres exemples",
            "(voir ici)",
            "seront fournis.",
        ]
    );
}

#[test]
fn test_slb_paren_that_fits_only_without_its_period_is_split() {
    assert_eq!(
        reflow_line("See (choose, then apply).", &semantic_slb(20)),
        ["See (choose,", "then apply)."]
    );
    assert_eq!(
        reflow_line("See (choose, then apply).", &semantic_slb(21)),
        ["See", "(choose, then apply)."]
    );
    // The name of a call counts as well.
    assert_eq!(
        reflow_line("Always use run(first, second) here.", &semantic_slb(20)),
        ["Always use", "run(first, second)", "here."]
    );
    assert_eq!(
        reflow_line("run(one, two three four) here.", &semantic_slb(22)),
        ["run(one,", "two three four) here."]
    );
}

#[test]
fn test_slb_parenthetical_sentence_is_not_merged_back() {
    let options = ReflowOptions {
        require_sentence_capital: false,
        ..semantic_slb(80)
    };
    assert_eq!(
        reflow_line("**This is text.** (See above.)", &options),
        ["**This is text.**", "(See above.)"]
    );
}

#[test]
fn test_slb_unmatched_paren_does_not_expose_an_aside() {
    // The call's closing parenthesis lies beyond the limit.
    let input = "The system stores the settings (one, two) using function(aLongSingleWordHere) as needed.";
    assert_eq!(
        reflow_line(input, &semantic_slb(60)),
        [
            "The system stores the settings",
            "(one, two) using function(aLongSingleWordHere) as needed.",
        ]
    );
    // The first closing parenthesis has no opener.
    let input = "Choose option a) when the cache of the current project (fast because warm) works fine here.";
    assert_eq!(
        reflow_line(input, &semantic_slb(80)),
        [
            "Choose option a) when the cache of the current project",
            "(fast because warm) works fine here.",
        ]
    );
}

#[test]
fn test_slb_paren_just_below_the_share_of_the_limit_is_short() {
    // 30% of 72 is 21.6 columns: the first aside has 21, the second 22.
    let options = semantic_slb(72);
    assert_eq!(
        reflow_line(
            "The user may specify a value (see the table above) because this setting is always required to proceed.",
            &options
        ),
        [
            "The user may specify a value (see the table above)",
            "because this setting is always required to proceed.",
        ]
    );
    assert_eq!(
        reflow_line(
            "The user may specify a value (see the tables above) because this setting is always required to proceed.",
            &options
        )[0],
        "The user may specify a value"
    );
}

#[test]
fn test_slb_standalone_paren_not_merged_back() {
    // A multi-word parenthetical placed on its own line by split_at_parenthetical
    // must not be collapsed back into the previous line by the Step 3 merge
    // even when the combined length would fit.
    //
    // At line_length=80 the merge threshold is 24 chars.  A 30-char
    // parenthetical like "(see Section 5.2 for details)" is below the
    // threshold but must stay isolated.
    let options = semantic_slb(80);
    let input = "Configuration is described elsewhere \
                 (see Section 5.2 for details) and applies globally.";
    let result = reflow_line(input, &options);

    // The parenthetical must be on its own line (not merged back).
    assert!(
        result.iter().any(|l| l.trim().starts_with("(see Section")),
        "Multi-word parenthetical must not be merged back into prior line. Got:\n{result:#?}"
    );
    // No line must contain both the text before and the full parenthetical
    // merged together (which would indicate the merge happened).
    assert!(
        !result
            .iter()
            .any(|l| l.contains("elsewhere") && l.contains("(see Section")),
        "Parenthetical must be on its own line, not merged with 'elsewhere'. Got:\n{result:#?}"
    );
}

#[test]
fn test_reflow_preserves_space_after_code_span_before_punctuation() {
    // Regression: a punctuation / closing-bracket word that follows an inline code
    // span with a space in the source must keep that space. Reflow used to classify
    // such a word as "trailing punctuation" and attach it, deleting the real space
    // after the code span (e.g. a literal "`code` }" became "`code`}").
    let options = ReflowOptions {
        line_length: 60,
        ..Default::default()
    };

    // A closing brace used as a literal symbol after a code span (the reported case).
    let input = "Closing brace as a word: `code` } and then a long tail of words to wrap.";
    let result = reflow_markdown(input, &options);
    assert!(
        result.contains("`code` }"),
        "space after the code span must be preserved, got:\n{result}"
    );
    assert!(
        !result.contains("`code`}"),
        "the space after the code span must not be deleted, got:\n{result}"
    );

    // Braces inside code spans round-trip untouched too.
    let input2 = "A set notation example `{` 1 2 3 `}` and then some more trailing words here.";
    let result2 = reflow_markdown(input2, &options);
    assert!(
        result2.contains("`{` 1 2 3 `}`"),
        "code-span braces must be preserved verbatim, got:\n{result2}"
    );

    // No regression: punctuation directly after a code span (no source space) still
    // attaches without a space.
    let input3 = "Use the `foo`, then `bar`. Plus more words that are long enough to wrap here now.";
    let result3 = reflow_markdown(input3, &options);
    assert!(
        result3.contains("`foo`,"),
        "no-space comma must stay attached, got:\n{result3}"
    );
    assert!(
        result3.contains("`bar`."),
        "no-space period must stay attached, got:\n{result3}"
    );
    assert!(
        !result3.contains("`foo` ,"),
        "a space must not be introduced before attached punctuation, got:\n{result3}"
    );
}

// Collapse all runs of whitespace (including the line breaks reflow inserts)
// into single spaces so an assertion can compare reflowed content against its
// one-line form regardless of where wrapping landed.
fn collapse_ws(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[test]
fn test_reflow_single_tilde_strikethrough_preserves_content() {
    // Regression for #701: reflow ate the first and last character of a
    // single-tilde strikethrough span (and rewrote ~text~ as ~~text~~), because
    // the marker width was hard-coded to 2 even though GFM allows one tilde.
    let options = ReflowOptions {
        line_length: 79,
        ..Default::default()
    };

    // Wide enough to need wrapping, so the span passes through the reflow path.
    let input = "Plain text here. ~strikethrough span that is long enough to need to wrap across the line length here.~ More plain text.";
    let result = reflow_markdown(input, &options);

    // No content is lost: every boundary character of the span survives and the
    // single-tilde marker style is preserved (not promoted to ~~).
    assert_eq!(
        collapse_ws(&result),
        collapse_ws(input),
        "single-tilde span content/marker must round-trip through reflow; got:\n{result}"
    );
    assert!(
        !result.contains("~~"),
        "single-tilde strikethrough must not be rewritten to double-tilde; got:\n{result}"
    );
}

#[test]
fn test_reflow_strikethrough_marker_width_roundtrips() {
    // Both ~single~ and ~~double~~ strikethrough must round-trip their marker
    // width and full content. A short line_length forces the spans through the
    // wrapping/decomposition path where the marker-width bug lived.
    let options = ReflowOptions {
        line_length: 30,
        ..Default::default()
    };

    // Single-tilde span that must wrap: content and both boundary chars survive,
    // and the marker is not promoted to double-tilde.
    let single_input = "lead ~Crossed out content spanning well past the wrap boundary here.~ tail";
    let single = reflow_markdown(single_input, &options);
    assert_eq!(
        collapse_ws(&single),
        collapse_ws(single_input),
        "single-tilde span content/marker corrupted by wrapping; got:\n{single}"
    );
    assert!(
        !single.contains("~~"),
        "single-tilde must not become double-tilde; got:\n{single}"
    );

    // Double-tilde span that must wrap keeps its double marker and content.
    let double_input = "lead ~~Crossed out content spanning well past the wrap boundary here.~~ tail";
    let double = reflow_markdown(double_input, &options);
    assert_eq!(
        collapse_ws(&double),
        collapse_ws(double_input),
        "double-tilde span content/marker corrupted by wrapping; got:\n{double}"
    );
}

// ============================================================
// Issue #728: reflow must never start a continuation line with
// text that re-parses as a block construct
// ============================================================

/// Independent oracle (deliberately not the production guard): does this
/// line, as a paragraph continuation, open a block construct per CommonMark?
fn oracle_opens_block_construct(line: &str) -> bool {
    let t = line.trim_start();
    let bytes = t.as_bytes();
    let Some(&first) = bytes.first() else {
        return false;
    };
    let boundary = |i: usize| bytes.len() == i || bytes[i] == b' ' || bytes[i] == b'\t';
    let only_of = |chars: &[u8], min: usize| {
        let mut n = 0;
        for &b in bytes {
            if chars.contains(&b) {
                n += 1;
            } else if b != b' ' && b != b'\t' {
                return false;
            }
        }
        n >= min
    };
    match first {
        b'>' => true,
        b'-' => boundary(1) || only_of(b"-", 1),
        b'*' => boundary(1) || only_of(b"*", 3),
        b'+' => boundary(1),
        b'_' => only_of(b"_", 3),
        b'=' => bytes.iter().all(|&b| b == b'='),
        b'#' => {
            let n = bytes.iter().take_while(|&&b| b == b'#').count();
            n <= 6 && boundary(n)
        }
        b'`' => bytes.iter().take_while(|&&b| b == b'`').count() >= 3,
        b'~' => bytes.iter().take_while(|&&b| b == b'~').count() >= 3,
        // An ordered list interrupts a paragraph only when it is numbered 1
        // (leading zeros allowed) and its first item has content, so `12) x`
        // and a bare `1.` leave the paragraph alone.
        b'0'..=b'9' => {
            let n = bytes.iter().take_while(|b| b.is_ascii_digit()).count();
            n <= 9
                && t[..n].trim_start_matches('0') == "1"
                && bytes.len() > n + 1
                && (bytes[n] == b'.' || bytes[n] == b')')
                && (bytes[n + 1] == b' ' || bytes[n + 1] == b'\t')
        }
        // Footnote / link-reference definition: the label's own closing
        // bracket must be immediately followed by a colon
        b'[' => t[1..].find(']').is_some_and(|i| bytes[1..].get(i + 1) == Some(&b':')),
        // Block-level HTML tags (subset of CommonMark type-1/6 sufficient to
        // cover the generated corpus; production recognizes a superset)
        b'<' => {
            let rest = t.strip_prefix('<').unwrap_or(t);
            let rest = rest.strip_prefix('/').unwrap_or(rest);
            ["div", "p>", "p ", "pre", "table", "li", "h1", "section", "blockquote"]
                .iter()
                .any(|tag| rest.to_lowercase().starts_with(tag))
        }
        _ => false,
    }
}

proptest::proptest! {
    #[test]
    fn reflow_continuation_lines_never_open_block_constructs(
        words in proptest::collection::vec(
            proptest::prop_oneof![
                proptest::prelude::Just("-".to_string()),
                proptest::prelude::Just("*".to_string()),
                proptest::prelude::Just("+".to_string()),
                proptest::prelude::Just(">".to_string()),
                proptest::prelude::Just("#".to_string()),
                proptest::prelude::Just("##".to_string()),
                proptest::prelude::Just("1.".to_string()),
                proptest::prelude::Just("12)".to_string()),
                proptest::prelude::Just("```".to_string()),
                proptest::prelude::Just("---".to_string()),
                proptest::prelude::Just("===".to_string()),
                proptest::prelude::Just("[^1]:".to_string()),
                proptest::prelude::Just("[ref]:".to_string()),
                proptest::prelude::Just("<div>".to_string()),
                proptest::prelude::Just("</div>".to_string()),
                proptest::prelude::Just("<p>tag".to_string()),
                proptest::prelude::Just("<span>ok</span>".to_string()),
                proptest::prelude::Just("`code`".to_string()),
                proptest::prelude::Just("*em*".to_string()),
                proptest::prelude::Just("[a](b)".to_string()),
                proptest::prelude::Just("done.".to_string()),
                proptest::prelude::Just("Sure?".to_string()),
                proptest::prelude::Just("(so".to_string()),
                proptest::prelude::Just("far)".to_string()),
                "[a-zA-Z]{1,10}",
            ],
            1..25,
        ),
        width in 4usize..50,
        mode in 0u8..3,
    ) {
        let input = words.join(" ");
        let options = ReflowOptions {
            line_length: width,
            sentence_per_line: mode == 1,
            semantic_line_breaks: mode == 2,
            ..Default::default()
        };
        let lines = reflow_line(&input, &options);
        for line in lines.iter().skip(1) {
            proptest::prop_assert!(
                !oracle_opens_block_construct(line),
                "continuation line opens a block construct\ninput: {:?}\nwidth: {} mode: {}\nlines: {:#?}",
                input, width, mode, lines,
            );
        }
    }
}
// ---------------------------------------------------------------------------
// Issue #740: reflow must not delete the space before French double
// punctuation (: ; ! ?) and must preserve non-breaking spaces byte-for-byte.
//
// French typography requires a space before each of these marks (ideally a
// narrow no-break space U+202F or U+00A0). Reflow only decides where line
// breaks fall; it must never rewrite the characters themselves.
// ---------------------------------------------------------------------------

/// The exact sentence from the issue #740 report (143 chars, wraps at 80).
const FRENCH_SENTENCE: &str = "Voici une phrase en français assez longue pour forcer un retour à la ligne : la ponctuation double doit garder son espace avant le deux-points.";

fn wrap_80() -> ReflowOptions {
    ReflowOptions {
        line_length: 80,
        ..Default::default()
    }
}

/// Reflow preserves content: rejoining the wrapped lines with single spaces
/// must reproduce the input exactly (inputs here contain only single spaces).
fn assert_reflow_preserves(input: &str, options: &ReflowOptions) -> Vec<String> {
    let result = reflow_line(input, options);
    assert_eq!(
        result.join(" "),
        input,
        "reflow must only move line breaks, never alter characters. lines: {result:#?}"
    );
    result
}

#[test]
fn test_space_before_french_colon_preserved() {
    let result = assert_reflow_preserves(FRENCH_SENTENCE, &wrap_80());
    let joined = result.join("\n");
    assert!(
        joined.contains("ligne :"),
        "the French orthographic space before ':' must survive. got:\n{joined}"
    );
    assert!(result.len() > 1, "the 143-char sentence must actually wrap at 80");
    for line in &result {
        assert!(line.chars().count() <= 80, "wrapped lines must fit 80 cols: {line:?}");
    }
}

#[test]
fn test_space_before_semicolon_exclamation_question_preserved() {
    for mark in [";", "!", "?"] {
        let input = format!(
            "Court début {mark} puis une suite assez longue pour forcer un retour à la ligne quelque part ici même."
        );
        let result = reflow_line(&input, &wrap_80());
        assert_eq!(
            result.join(" "),
            input,
            "space before '{mark}' must be preserved. lines: {result:#?}"
        );
    }
}

#[test]
fn test_space_deletion_is_position_independent() {
    // The colon sits far from the wrap column; the space must survive there too.
    let input = "Court début : puis une suite assez longue pour forcer un retour à la ligne quelque part par ici.";
    assert_reflow_preserves(input, &wrap_80());
}

#[test]
fn test_nbsp_before_colon_survives() {
    let input = "Voici une phrase en français assez longue pour forcer un retour à la ligne\u{00A0}: la ponctuation double garde son espace insécable.";
    let result = reflow_line(input, &wrap_80());
    let joined = result.join("\n");
    assert!(
        joined.contains("ligne\u{00A0}:"),
        "U+00A0 before ':' must survive reflow. got:\n{joined}"
    );
}

#[test]
fn test_narrow_nbsp_before_colon_survives() {
    let input = "Voici une phrase en français assez longue pour forcer un retour à la ligne\u{202F}: la ponctuation double garde son espace insécable.";
    let result = reflow_line(input, &wrap_80());
    let joined = result.join("\n");
    assert!(
        joined.contains("ligne\u{202F}:"),
        "U+202F before ':' must survive reflow. got:\n{joined}"
    );
}

#[test]
fn test_nbsp_thousands_separator_survives_and_never_splits() {
    // "10\u{00A0}000" straddles the wrap point: a tokenizer that treats NBSP
    // as ordinary whitespace would break between "10" and "000".
    let input =
        "Le prix est de 10\u{00A0}000 euros environ, une somme assez longue pour forcer un retour à la ligne ici.";
    let result = reflow_line(input, &wrap_80());
    let joined = result.join("\n");
    assert!(
        joined.contains("10\u{00A0}000"),
        "the non-breaking thousands separator must survive intact. got:\n{joined}"
    );
    for line in &result {
        assert!(
            !line.ends_with("10"),
            "a line must never break at a non-breaking space. lines: {result:#?}"
        );
    }
}

#[test]
fn test_nbsp_at_wrap_boundary_stays_unbroken() {
    // Pad so the NBSP pair lands exactly where the 30-col wrap would break.
    let options = ReflowOptions {
        line_length: 30,
        ..Default::default()
    };
    let input = "mot mot mot mot mot mot 10\u{00A0}000 fin de la phrase ici";
    let result = reflow_line(input, &options);
    let joined = result.join("\n");
    assert!(
        joined.contains("10\u{00A0}000"),
        "NBSP pair must stay together across any wrap width. got:\n{joined}"
    );
}

#[test]
fn test_nbsp_after_code_span_not_replaced() {
    let input =
        "Utilisez la commande `rumdl`\u{00A0}: elle est assez documentée pour dépasser la limite de colonnes ici.";
    let result = reflow_line(input, &wrap_80());
    let joined = result.join("\n");
    assert!(
        joined.contains("`rumdl`\u{00A0}:"),
        "NBSP between an inline element and ':' must survive. got:\n{joined}"
    );
}

#[test]
fn test_nbsp_survives_in_emphasis_span_wrap() {
    let options = ReflowOptions {
        line_length: 40,
        atomic_spans: false,
        ..Default::default()
    };
    let input = "Il y a **dix\u{00A0}mille raisons de vérifier que les espaces insécables survivent** au reflow.";
    let result = reflow_line(input, &options);
    let joined = result.join("\n");
    assert!(
        joined.contains("dix\u{00A0}mille"),
        "NBSP inside a wrapped emphasis span must survive. got:\n{joined}"
    );
}

#[test]
fn test_double_ascii_space_still_collapses() {
    // Ordinary breakable whitespace normalization is expected reflow behavior
    // and must not regress: only NON-breaking spaces are preserved.
    let input = "Un mot  suivi d'un double espace ordinaire dans une phrase assez longue pour forcer un retour ici.";
    let result = reflow_line(input, &wrap_80());
    let joined = result.join("\n");
    assert!(
        !joined.contains("  "),
        "double ASCII spaces still collapse to one. got:\n{joined}"
    );
}

#[test]
fn test_no_wrapped_line_starts_with_bare_double_punctuation() {
    // Preserving the space must not allow a break BEFORE the mark: a line
    // starting with a lone ':' (or ; ! ?) is worse than an overlong line.
    for filler in 1..25 {
        let head = vec!["mot"; filler].join(" ");
        let input = format!("{head} : la suite de la phrase continue encore un peu plus loin ici même");
        let options = ReflowOptions {
            line_length: 30,
            ..Default::default()
        };
        let result = reflow_line(&input, &options);
        for line in &result {
            for mark in [":", ";", "!", "?"] {
                assert!(
                    line != mark && !line.starts_with(&format!("{mark} ")),
                    "no line may start with a bare '{mark}' (filler={filler}). lines: {result:#?}"
                );
            }
        }
    }
}

#[test]
fn test_french_punctuation_reflow_is_idempotent() {
    let options = wrap_80();
    let once = reflow_line(FRENCH_SENTENCE, &options);
    let twice = reflow_line(&once.join("\n").replace('\n', " "), &options);
    assert_eq!(once, twice, "re-reflowing the wrapped output must be a no-op");
}

// The sentence-per-line and semantic-line-breaks modes share a separate join
// path (`reflow_elements_sentence_per_line`); non-breaking spaces must survive
// there too.

#[test]
fn test_sentence_per_line_nbsp_before_code_span_not_spaced() {
    let options = ReflowOptions {
        line_length: 80,
        sentence_per_line: true,
        ..Default::default()
    };
    let input = "La commande\u{00A0}`rumdl` est utile. Une deuxième phrase suit ici pour la découpe.";
    let result = reflow_line(input, &options);
    let joined = result.join("\n");
    assert!(
        joined.contains("commande\u{00A0}`rumdl`"),
        "no space may be inserted between an NBSP and an inline element. got:\n{joined}"
    );
}

#[test]
fn test_semantic_line_breaks_nbsp_before_code_span_not_spaced() {
    let options = ReflowOptions {
        line_length: 80,
        semantic_line_breaks: true,
        ..Default::default()
    };
    let input = "La commande\u{00A0}`rumdl` est utile. Une deuxième phrase suit ici pour la découpe.";
    let result = reflow_line(input, &options);
    let joined = result.join("\n");
    assert!(
        joined.contains("commande\u{00A0}`rumdl`"),
        "no space may be inserted between an NBSP and an inline element. got:\n{joined}"
    );
}

#[test]
fn test_sentence_per_line_trailing_nbsp_preserved() {
    let options = ReflowOptions {
        line_length: 80,
        sentence_per_line: true,
        ..Default::default()
    };
    // No terminal punctuation, so the text reaches the final accumulated-line
    // push, whose trim must not delete the trailing NBSP.
    let input = "Une phrase sans ponctuation finale\u{00A0}";
    let result = reflow_line(input, &options);
    let joined = result.join("\n");
    assert!(
        joined.ends_with('\u{00A0}'),
        "a trailing NBSP must survive the sentence-mode final push. got: {joined:?}"
    );
}

#[test]
fn test_nested_code_span_in_emphasis_wrapping_safety() {
    let options = ReflowOptions {
        line_length: 12,
        atomic_spans: false,
        ..Default::default()
    };
    // Padded double-backtick code span inside emphasis
    let input = "hello *a `` `b` `` c*";
    let result = reflow_line(input, &options);

    // Check that we don't split the double-backticks from the code content
    // If it wraps, it should keep the code span intact.
    assert!(
        result.iter().any(|line| line.contains("`` `b` ``")),
        "Double-backtick code span was split: {result:?}"
    );
}

#[test]
fn test_block_construct_trigger_in_wrapped_emphasis() {
    let options = ReflowOptions {
        line_length: 12,
        atomic_spans: false,
        ..Default::default()
    };
    let input = "hello *word1 - word2*";
    let result = reflow_line(input, &options);

    // Line 2 should not start with a bullet marker "- "
    assert_eq!(result, vec!["hello *word1 -", "word2*"]);
}

#[test]
fn test_codespan_internal_whitespace_preserved_when_wrapping() {
    let options = ReflowOptions {
        line_length: 80,
        atomic_spans: false,
        ..Default::default()
    };
    // Interior whitespace in inline code is significant (CommonMark keeps it).
    // The paragraph is long enough that reflow actually runs.
    let input = "This paragraph is intentionally quite long so that the reflow pass runs, and it has a code span like `a    b` with four internal spaces in it.";
    let result = reflow_line(input, &options);
    let joined = result.join("\n");
    assert!(
        joined.contains("`a    b`"),
        "code span internal whitespace was collapsed: {joined:?}"
    );
}

#[test]
fn test_pseudo_list_bug_case1_split_link() {
    let options = ReflowOptions {
        line_length: 80,
        atomic_spans: true,
        ..Default::default()
    };
    let input = "-   Chapter 16 \"Version Control and Branch Management\" in the SWE book (_[Software Engineering at Google](https://www.amazon.com/Software-Engineering-Google-Lessons-Programming/dp/1492082791)_)";
    let result = reflow_line(input, &options);

    // The link should not be split.
    // So the result should contain the full link on one line.
    let joined = result.join("\n");
    assert!(
         joined.contains("[Software Engineering at Google](https://www.amazon.com/Software-Engineering-Google-Lessons-Programming/dp/1492082791)"),
         "Link was split: {joined:?}"
     );
}

/// A source line that is one whole `$$ ... $$` expression is its own paragraph
/// part: `reflow_markdown` closes the part before it, emits it unchanged, and
/// opens a new part after it. A renderer that reads `$$` shows a whole-line
/// expression as a centred block and one sharing a line with prose inline, so
/// joining the line to its neighbours changes the rendering.
#[test]
fn whole_line_display_math_is_its_own_paragraph_part() {
    for (label, options) in [
        (
            "sentence-per-line",
            ReflowOptions {
                line_length: usize::MAX,
                sentence_per_line: true,
                ..Default::default()
            },
        ),
        (
            "normalize at 40",
            ReflowOptions {
                line_length: 40,
                ..Default::default()
            },
        ),
        (
            "semantic-line-breaks",
            ReflowOptions {
                line_length: usize::MAX,
                semantic_line_breaks: true,
                ..Default::default()
            },
        ),
    ] {
        let input = "Before.\n$$ x = 1 $$\nAfter.\n";
        assert_eq!(reflow_markdown(input, &options), input, "{label}");
    }
}

/// A `$$ ... $$` line that sits inside a code span opened on an earlier line
/// is code, whatever it looks like, so it is no display block: the part runs
/// through it and its lines join, and the span is never cut. The same holds
/// when the `$$` line is the one that opens the span, or when the span holds
/// an unclosed backtick inside the expression itself. The last input is the
/// control: a span closed before the `$$` line leaves the line a part of its
/// own.
#[test]
fn a_math_line_inside_a_code_span_stays_in_its_paragraph_part() {
    for (label, options) in [
        (
            "sentence-per-line",
            ReflowOptions {
                line_length: usize::MAX,
                sentence_per_line: true,
                ..Default::default()
            },
        ),
        (
            "normalize at 40",
            ReflowOptions {
                line_length: 40,
                ..Default::default()
            },
        ),
    ] {
        assert_eq!(
            reflow_markdown("Use `第一句。第二句。\n$$ x $$\nend`.\n", &options),
            "Use `第一句。第二句。 $$ x $$ end`.\n",
            "{label}, CJK sentences inside the span"
        );
        assert_eq!(
            reflow_markdown("Use `first one. second one.\n$$ x $$\nend`.\n", &options),
            if options.sentence_per_line {
                "Use `first one. second one. $$ x $$ end`.\n"
            } else {
                "Use\n`first one. second one. $$ x $$ end`.\n"
            },
            "{label}, ASCII sentences inside the span"
        );
        assert_eq!(
            reflow_markdown("Use `code`.\n$$ x $$\n第一句。 第二句。\n", &options),
            if options.sentence_per_line {
                "Use `code`.\n$$ x $$\n第一句。\n第二句。\n"
            } else {
                "Use `code`.\n$$ x $$\n第一句。 第二句。\n"
            },
            "{label}, span closed before the line, the control"
        );
        assert_eq!(
            reflow_markdown("$$ `a $$\n第一句。第二句。 more` end.\n", &options),
            "$$ `a $$ 第一句。第二句。 more` end.\n",
            "{label}, the $$ line opens the span"
        );
        assert_eq!(
            reflow_markdown(
                "Intro one. Intro two.\n$$ \\text{see `code} $$\nmore` here. Another one.\n",
                &options
            ),
            if options.sentence_per_line {
                "Intro one.\nIntro two.\n$$ \\text{see `code} $$ more` here.\nAnother one.\n"
            } else {
                "Intro one. Intro two.\n$$ \\text{see `code} $$ more` here.\nAnother one.\n"
            },
            "{label}, the $$ line's own expression holds the unclosed backtick"
        );
    }
}

/// An expression sharing its line with prose is not a display block, so the
/// line reflows as ordinary prose and stays one part, wherever on the line
/// the expression sits: a line that opens with one expression and closes with
/// another holds prose between them and is prose too. This is the positive
/// control for the case above: here the lines do join.
#[test]
fn display_math_sharing_a_line_with_prose_stays_one_part() {
    let options = ReflowOptions {
        line_length: 200,
        ..Default::default()
    };
    for (label, input, expected) in [
        (
            "expression embedded in a sentence",
            "Before.\nAnd $$ x = 1 $$ after.\nEnd.\n",
            "Before. And $$ x = 1 $$ after. End.\n",
        ),
        (
            "prose between two expressions",
            "Before.\n$$x$$ First sentence. Second sentence. $$y$$\nEnd.\n",
            "Before. $$x$$ First sentence. Second sentence. $$y$$ End.\n",
        ),
        (
            "two expressions joined by prose",
            "Before.\n$$ x $$ and $$ y $$\nEnd.\n",
            "Before. $$ x $$ and $$ y $$ End.\n",
        ),
        (
            "a run of three delimiters before prose",
            "Before.\n$$x$$y$$ First one. Second one.\nEnd.\n",
            "Before. $$x$$y$$ First one. Second one. End.\n",
        ),
    ] {
        assert_eq!(reflow_markdown(input, &options), expected, "{label}");
    }
}

/// A single trailing space at the end of a source line is a soft break: the
/// renderer shows one space there, so the join that replaces the break writes
/// one space too, whatever follows it. Inside a code span the renderer keeps
/// the trailing space and shows the break as a second one, and a no-break
/// space is content wherever it sits, so both stay in the joined line.
///
/// A hard break closes the part it ends, so it reaches no join. What MD013
/// writes for one, and for CRLF input, is asserted where MD013 restores it.
#[test]
fn a_soft_break_after_a_trailing_space_joins_with_one_space() {
    let options = ReflowOptions {
        line_length: usize::MAX,
        sentence_per_line: true,
        ..Default::default()
    };
    for (label, input, expected) in [
        (
            "a plain word after the break",
            "First done. Matches \nare possible here.\n",
            "First done.\nMatches are possible here.\n",
        ),
        (
            "an emphasis span after the break",
            "First done. Matches \n_are possible_ here.\n",
            "First done.\nMatches _are possible_ here.\n",
        ),
        (
            "a code span after the break",
            "First done. Matches \n`are` possible here.\n",
            "First done.\nMatches `are` possible here.\n",
        ),
        (
            "a trailing space inside a code span",
            "Use `a \nb` here. Another sentence.\n",
            "Use `a  b` here.\nAnother sentence.\n",
        ),
        (
            "a no-break space before the break",
            "Use a\u{00A0}\nb here. Second one.\n",
            "Use a\u{00A0} b here.\nSecond one.\n",
        ),
        (
            "a no-break space inside a code span",
            "Use `a\u{00A0}\nb` here. Second one.\n",
            "Use `a\u{00A0} b` here.\nSecond one.\n",
        ),
    ] {
        assert_eq!(reflow_markdown(input, &options), expected, "{label}: {input:?}");
    }
}

#[test]
fn reflow_markdown_keeps_blank_lines_at_the_end() {
    let options = ReflowOptions {
        line_length: 20,
        ..Default::default()
    };
    for (input, expected) in [
        ("one two three four five six\n\n", "one two three four\nfive six\n\n"),
        (
            "one two three four five six\n\n\n",
            "one two three four\nfive six\n\n\n",
        ),
        ("one two three four five six\n", "one two three four\nfive six\n"),
        ("one two three four five six", "one two three four\nfive six"),
    ] {
        assert_eq!(reflow_markdown(input, &options), expected, "{input:?}");
    }
}

#[test]
fn reflow_markdown_wrap_code_spans_false_keeps_code_whole_while_emphasis_wraps() {
    let input = "Alpha **bold words that go on and on** `one two three four five` omega.";
    let options = |wrap_code_spans: bool| ReflowOptions {
        line_length: 30,
        atomic_spans: false,
        wrap_code_spans,
        ..Default::default()
    };
    assert_eq!(
        reflow_markdown(input, &options(true)),
        "Alpha **bold words that go on\nand on** `one two three four\nfive` omega."
    );
    assert_eq!(
        reflow_markdown(input, &options(false)),
        "Alpha **bold words that go on\nand on**\n`one two three four five`\nomega."
    );
}

#[test]
fn first_line_length_narrows_only_the_first_line_when_wrapping_greedily() {
    let text = "alpha beta gamma delta epsilon zeta eta theta iota kappa lambda";
    let plain = ReflowOptions {
        line_length: 20,
        ..Default::default()
    };
    let narrowed = ReflowOptions {
        line_length: 20,
        first_line_length: Some(12),
        ..Default::default()
    };
    let plain_lines = reflow_line(text, &plain);
    let narrowed_lines = reflow_line(text, &narrowed);
    assert_eq!(plain_lines[0], "alpha beta gamma");
    assert_eq!(narrowed_lines[0], "alpha beta");
    assert_eq!(
        narrowed_lines[1..],
        ["gamma delta epsilon", "zeta eta theta iota", "kappa lambda"]
    );
}

#[test]
fn first_line_length_keeps_a_word_wider_than_it_on_the_first_line() {
    let options = ReflowOptions {
        line_length: 20,
        first_line_length: Some(5),
        ..Default::default()
    };
    let lines = reflow_line("unbreakable-word and more words here to fill", &options);
    // The word cannot be broken, so it stays on the first line and the rest
    // wraps at the line length.
    assert_eq!(lines, ["unbreakable-word and", "more words here to", "fill"]);
}

#[test]
fn first_line_length_leaves_text_that_fits_on_one_line_alone() {
    let options = ReflowOptions {
        line_length: 20,
        first_line_length: Some(12),
        ..Default::default()
    };
    assert_eq!(reflow_line("short text", &options), ["short text"]);
}

#[test]
fn first_line_length_boundary_is_inclusive_and_one_more_column_wraps() {
    let options = ReflowOptions {
        line_length: 20,
        first_line_length: Some(13),
        ..Default::default()
    };
    // The first line is exactly 13 columns and stays.
    let lines = reflow_line("aaaaa bbbbb c dddd eeee", &options);
    assert_eq!(
        lines,
        ["aaaaa bbbbb c", "dddd eeee"],
        "13 columns must fit the first line"
    );
    // One column more does not fit.
    let lines = reflow_line("aaaaa bbbbb cc dddd eeee", &options);
    assert_eq!(
        lines,
        ["aaaaa bbbbb", "cc dddd eeee"],
        "14 columns must not fit the first line"
    );
    // The lines after the first keep the full width, up to exactly 20.
    let lines = reflow_line("aaaaa bbbbb c dddddddddd eeeeeeeee f", &options);
    assert_eq!(lines, ["aaaaa bbbbb c", "dddddddddd eeeeeeeee", "f"]);
}
