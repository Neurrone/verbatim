//! Each pattern, on a line that has it and one that does not.

use std::collections::BTreeMap;

use crate::git_tests::GitRepository;

use super::*;

/// A corpus holding `files`, the identifiers `known` and the captures
/// `captures`.
fn corpus(files: &[&str], known: &[&str], captures: &str) -> Corpus {
    Corpus {
        files: files.iter().map(|file| (*file).to_owned()).collect(),
        identifiers: known.iter().map(|name| (*name).to_owned()).collect(),
        captures: captures.to_owned(),
    }
}

/// The patterns of every line of `text`, as a changed file `file`.
fn patterns(file: &str, text: &str, corpus: &Corpus) -> Vec<(usize, Pattern)> {
    file_hits(file, text, &|_| true, &BTreeSet::new(), corpus)
        .into_iter()
        .map(|hit| (hit.line, hit.pattern))
        .collect()
}

/// Seven of `mark`, written so this file holds no marker itself.
fn seven(mark: char) -> String {
    std::iter::repeat_n(mark, 7).collect()
}

#[test]
fn merge_markers_are_found_in_any_file_and_a_lone_rule_of_equals_signs_is_not() {
    let [ours, base, middle, theirs] = ['<', '|', '=', '>'].map(seven);
    for (file, text, lines) in [
        (
            "any.toml",
            format!("a\n{ours} HEAD\nours\n{middle}\ntheirs\n{theirs} branch\n"),
            &[2, 6, 4][..],
        ),
        (
            "docs/roadmap.md",
            format!(
                "{ours} HEAD\nours\n{base} parent of 1234567 (a commit)\nbase\n{middle}\ntheirs\n{theirs} branch\n"
            ),
            &[1, 3, 7, 5],
        ),
        // The base marker alone, as a rebase left it on main.
        (
            "docs/roadmap.md",
            format!("row\n{base} parent of 1234567 (a commit)\nrow\n"),
            &[2],
        ),
        ("doc.md", format!("Title\n{middle}\n"), &[]),
        ("crlf.txt", format!("{theirs}\r\n"), &[1]),
    ] {
        let found = merge_markers(file, text.as_bytes());
        let found: Vec<usize> = found.into_iter().map(|hit| hit.line).collect();
        assert_eq!(found, lines, "{text}");
    }
}

#[test]
fn a_catch_all_error_arm_is_exact_in_code_and_ignored_in_comments_and_strings() {
    let corpus = corpus(&[], &[], "");
    let source = "fn f() {\n    match x { Ok(v) => v, Err(_) => 0 }\n    if let Err(..) = y {}\n    let Err(_e) = z else { return };\n    match w { Err(error) => return Err(error) }\n    // Err(_) => in a comment\n    let s = \"Err(_)\";\n    MyErr(_);\n}\n";
    let found = patterns("crates/a/src/lib.rs", source, &corpus);
    let arms: Vec<usize> = found
        .iter()
        .filter(|(_, pattern)| *pattern == Pattern::CatchAllErrorArm)
        .map(|(line, _)| *line)
        .collect();
    assert_eq!(arms, [2, 3, 4]);
    let guarded = "fn f() { match r { Err(_) if gone(h) => {} Err(e) => return Err(e) } }\n";
    assert_eq!(patterns("crates/a/src/lib.rs", guarded, &corpus), []);
    assert!(Pattern::CatchAllErrorArm.exact());
}

#[test]
fn a_default_is_a_prompt_outside_tests_only() {
    let corpus = corpus(&[], &[], "");
    let source = "fn f() { let p = read.pid().unwrap_or(0); }\n#[cfg(test)]\nmod tests {\n    fn g() { let q = r.unwrap_or_default(); }\n}\nfn h() { let l = m.lock().unwrap_or_else(PoisonError::into_inner); }\nfn i() { let l = m.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get().unwrap_or(0); }\n";
    let found = patterns("crates/a/src/lib.rs", source, &corpus);
    assert_eq!(found, [(1, Pattern::Default), (7, Pattern::Default)]);
    assert!(!Pattern::Default.exact());
}

/// A line the change removed elsewhere gives no prompt of the two kinds that
/// leave moved lines out, whatever its indentation, once for each time it was
/// removed, and still fails by an exact pattern.
#[test]
fn a_moved_line_gives_no_default_or_symbol_prompt() {
    let corpus = corpus(&[], &[], "");
    let line = "let p = r.unwrap_or(0); // `gone_name` -> p";
    let source = format!("fn f() {{\n    {line}\n    {line}\n}}\n");
    let mut removed = HashMap::from([(line.to_owned(), 1)]);
    let moved = moved_lines(&source, &|_| true, &mut removed);
    assert_eq!(moved, BTreeSet::from([2]));
    let found: Vec<(usize, Pattern)> =
        file_hits("crates/a/src/lib.rs", &source, &|_| true, &moved, &corpus)
            .into_iter()
            .map(|hit| (hit.line, hit.pattern))
            .collect();
    assert_eq!(
        found,
        [
            (2, Pattern::Arrow),
            (3, Pattern::Default),
            (3, Pattern::UnknownSymbol),
            (3, Pattern::Arrow)
        ]
    );
}

/// A call that goes on with a line of its own moved only with the line before
/// it: a default taken away in one place does not hide a new one in another.
#[test]
fn a_line_that_goes_on_with_another_moved_only_with_it() {
    let removed = ["let a = read()", ".ok()", ".unwrap_or_default();"];
    let mut removed: HashMap<String, usize> = removed
        .map(|line| (line.to_owned(), 1))
        .into_iter()
        .collect();
    let new = "let b = other()\n    .unwrap_or_default();\n";
    let moved = moved_lines(new, &|_| true, &mut removed);
    assert_eq!(moved, BTreeSet::new());
    let whole = "let a = read()\n    .ok()\n    .unwrap_or_default();\n";
    let moved = moved_lines(whole, &|_| true, &mut removed);
    assert_eq!(moved, BTreeSet::from([1, 2, 3]));
}

#[test]
fn a_missing_backticked_path_is_exact_unless_planned_and_a_folder_exists_through_its_files() {
    let corpus = corpus(&["crates/a/src/lib.rs"], &[], "");
    let document = "See `crates/a/src/lib.rs` and `crates/a`.\nSee `crates/a/src/gone.rs`.\nSee `crates/b` (planned).\n";
    assert_eq!(
        patterns("docs/x.md", document, &corpus),
        [(2, Pattern::MissingPath)]
    );
    let source = "// Read by `crates/a/src/old.rs:12`.\nfn f() {}\n";
    assert_eq!(
        patterns("crates/a/src/lib.rs", source, &corpus),
        [(1, Pattern::MissingPath)]
    );
}

#[test]
fn an_unknown_symbol_is_a_prompt_and_a_known_one_or_a_plain_word_is_not() {
    let corpus = corpus(&[], &["known_function", "Speaker"], "");
    let document = "Calls `known_function`, `Core::Speaker`, `say` and `lib.rs`.\nCalls `gone_function()`.\nCalls `speech.speakText`.\n";
    assert_eq!(
        patterns("docs/x.md", document, &corpus),
        [(2, Pattern::UnknownSymbol), (3, Pattern::UnknownSymbol)]
    );
    assert_eq!(patterns("docs/design/x.md", document, &corpus), []);
}

#[test]
fn a_dated_amendment_note_is_exact_and_a_decision_stamp_is_not() {
    let corpus = corpus(&[], &[], "");
    let document = "The model.\nIts trust model revised on 2026-11-06.\n**Update (2026-12-01):** more.\nAmended: 2026-12-02.\nThe date `updated 2026-12-03` in code.\n";
    assert_eq!(
        patterns("docs/x.md", document, &corpus),
        [
            (2, Pattern::DatedAmendment),
            (3, Pattern::DatedAmendment),
            (4, Pattern::DatedAmendment)
        ]
    );
}

#[test]
fn an_arrow_in_prose_is_exact_and_one_in_code_is_not() {
    let corpus = corpus(&[], &[], "");
    let document = "Key, then focus, then speech.\nKey -> focus -> speech.\nKey \u{2192} focus.\nThe signature `fn f() -> T`.\n<!-- a comment -->\n```\nfn g() -> T {}\n```\n";
    assert_eq!(
        patterns("docs/x.md", document, &corpus),
        [(2, Pattern::Arrow), (3, Pattern::Arrow)]
    );
    let source = "// queue => reducer\nfn f() -> u8 { 0 }\n";
    assert_eq!(
        patterns("crates/a/src/lib.rs", source, &corpus),
        [(1, Pattern::Arrow)]
    );
    let example = "//! A job:\n//!\n//! ```\n//! async fn job(cx: Cx) -> Result<(), GaveUp> {\n//! }\n//! ```\n//! Then a -> b.\nfn f() {}\n";
    assert_eq!(
        patterns("crates/a/src/lib.rs", example, &corpus),
        [(7, Pattern::Arrow)]
    );
}

#[test]
fn expected_speech_is_a_prompt_unless_a_capture_holds_it() {
    let corpus = corpus(&[], &[], "say alpha 2 of 4\n");
    let snapshot = "step 1: press downarrow\nsay alpha 2 of 4\nsay gamma 9 of 9\n";
    assert_eq!(
        patterns(
            "crates/c/src/features/f/scenarios/s/snapshot.txt",
            snapshot,
            &corpus
        ),
        [(3, Pattern::UncapturedSpeech)]
    );
}

#[test]
fn only_added_lines_are_read() {
    let corpus = corpus(&[], &[], "");
    let document = "a -> b\nc -> d\n";
    let hits = file_hits(
        "docs/x.md",
        document,
        &|line| line == 2,
        &BTreeSet::new(),
        &corpus,
    );
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].line, 2);
}

#[test]
fn the_changed_lines_are_read_from_a_diff_without_context() {
    let diff = "diff --git a/x.md b/x.md\n--- a/x.md\n+++ b/x.md\n@@ -1,0 +2,3 @@\n+a\n+b\n+c\n@@ -9 +12 @@\n-old\n+new\n@@ -20,2 +22,0 @@\n-gone\n-gone\ndiff --git a/y.rs b/y.rs\n--- a/y.rs\n+++ /dev/null\n@@ -1 +0,0 @@\n-x\n";
    let changed = changed_lines(diff);
    assert_eq!(
        changed.added,
        BTreeMap::from([("x.md".to_owned(), BTreeSet::from([2, 3, 4, 12]))])
    );
    assert_eq!(
        changed.removed,
        HashMap::from([
            ("old".to_owned(), 1),
            ("gone".to_owned(), 2),
            ("x".to_owned(), 1)
        ])
    );
    // A removed line reading `-- x` and an added one reading `++ y`
    // are changed lines, not a header.
    let lookalike = "diff --git a/z.md b/z.md\n--- a/z.md\n+++ b/z.md\n@@ -1 +1,2 @@\n--- x\n+++ y\n+z\n@@ -5 +6 @@\n-o\n+n\n";
    assert_eq!(
        changed_lines(lookalike).added,
        BTreeMap::from([("z.md".to_owned(), BTreeSet::from([1, 2, 6]))])
    );
}

/// The added lines are found whatever prefixes the user's git
/// configuration gives a diff.
#[test]
fn the_added_lines_are_found_with_diff_prefixes_configured_away() {
    let temp = verbatim_test_temp::TempFolder::new("xtask-selfcheck-prefix");
    let repository = GitRepository::new(&temp, "main");
    temp.write("a.md", "one\n");
    repository.commit("base");
    let base = repository.git(&["rev-parse", "HEAD"]);
    temp.write("a.md", "one\ntwo -> three\n");
    let expected = BTreeMap::from([("a.md".to_owned(), BTreeSet::from([2]))]);
    for key in ["diff.noprefix", "diff.mnemonicPrefix"] {
        repository.git(&["config", key, "true"]);
        let diff = repository.git(&diff_arguments(base.trim()));
        assert_eq!(changed_lines(&diff).added, expected, "{key}");
        repository.git(&["config", "--unset", key]);
    }
}

#[test]
fn a_hand_written_unsafe_impl_of_send_or_sync_is_a_prompt() {
    let corpus = corpus(&[], &[], "");
    let source = "unsafe impl Send for Handle {}\nunsafe impl<T: Copy> Sync for Slot<T> {}\nunsafe impl std::marker::Send for Raw {}\nunsafe impl GlobalAlloc for Arena {}\nimpl Send for Nothing {}\n// unsafe impl Send for Comment {}\n";
    assert_eq!(
        patterns("crates/a/src/lib.rs", source, &corpus),
        [
            (1, Pattern::UnsafeSendSync),
            (2, Pattern::UnsafeSendSync),
            (3, Pattern::UnsafeSendSync)
        ]
    );
    assert!(!Pattern::UnsafeSendSync.exact());
}

/// A `matches!` over a type that later phases add cases to is a prompt in product code,
/// and one over a role, a name that only ends as such a type's or a full match is none.
#[test]
fn a_matches_over_a_type_that_grows_is_a_prompt() {
    let source = "let a = matches!(kind, EventKind::Show | EventKind::Hide);\n\
        let a = matches!(api, Some((Api::Of(Backend::Msaa), _)));\n\
        let a = matches!(role, Role::Menu);\n\
        let a = matches!(why, LastEvent::Gone);\n\
        let a = matches!(role, Role::Menu) && kind == EventKind::Show;\n\
        let a = match kind { EventKind::Show => true, EventKind::Hide => false };\n\
        // matches!(kind, EventKind::Show)\n";
    let corpus = corpus(&[], &[], "");
    assert_eq!(
        patterns("crates/a/src/a.rs", source, &corpus),
        [1, 2].map(|line| (line, Pattern::SilentNewCase))
    );
    assert_eq!(patterns("crates/a/tests/a.rs", source, &corpus), []);
    assert!(!Pattern::SilentNewCase.exact());
}

/// A `matches!` split over lines is asked about once, where it begins, if the change
/// adds any of its lines, and ends at its own closing bracket.
#[test]
fn a_split_matches_is_a_prompt_when_any_of_its_lines_is_added() {
    let source = "let a = matches!(\n\
            (kind, character),\n\
            (EventKind::Show, '(') // (never\n\
                | (EventKind::Hide, _)\n\
        );\n\
        let b = EventKind::Show;\n";
    let corpus = corpus(&[], &[], "");
    let asked = |added: &[usize], moved: &[usize]| -> Vec<(usize, Pattern)> {
        let moved = moved.iter().copied().collect();
        let is_added = |line: usize| added.contains(&line);
        file_hits("crates/a/src/a.rs", source, &is_added, &moved, &corpus)
            .into_iter()
            .map(|hit| (hit.line, hit.pattern))
            .collect()
    };
    let prompt = [(1, Pattern::SilentNewCase)];
    assert_eq!(asked(&[1, 2, 3, 4, 5, 6], &[]), prompt);
    assert_eq!(asked(&[4], &[]), prompt);
    assert_eq!(asked(&[4], &[4]), []);
    assert_eq!(asked(&[6], &[]), []);
}

#[test]
fn an_ignored_test_is_a_prompt_outside_the_matrix() {
    let corpus = corpus(&[], &[], "");
    let source = "#[ignore]\n#[ignore = \"flaky\"]\n#[cfg_attr(miri, ignore)]\n#[cfg_attr(test, allow(dead_code))]\n// #[ignore]\nlet s = \"#[ignore]\";\n";
    assert_eq!(
        patterns("crates/a/tests/a.rs", source, &corpus),
        [1, 2, 3].map(|line| (line, Pattern::IgnoredTest))
    );
    assert!(!Pattern::IgnoredTest.exact());
    assert_eq!(
        patterns("crates/verbatim-api-matrix/src/plain.rs", source, &corpus),
        []
    );
}

/// An `ignore` on a line of its own in a split `cfg_attr(` is one too, until that
/// closes.
#[test]
fn an_ignore_in_a_split_cfg_attr_is_a_prompt() {
    let source = "#[cfg_attr(\n    any(coverage, miri),\n    ignore = \"it (never\"\n)]\n#[cfg_attr(\n    coverage,\n    allow(x), ignore\n)]\nfn a() {\n    b(c,\n    ignore);\n}\n";
    assert_eq!(
        patterns("crates/a/tests/a.rs", source, &corpus(&[], &[], "")),
        [3, 7].map(|line| (line, Pattern::IgnoredTest))
    );
}

/// The checklist is printed after the hits and the count, every item of
/// it, whether there are hits or not.
#[test]
fn the_checklist_is_printed_after_the_hits() {
    let hit = Hit {
        file: "a.rs".to_owned(),
        line: 1,
        pattern: Pattern::Arrow,
        detail: "->".to_owned(),
    };
    for hits in [vec![], vec![hit]] {
        let text = output(&hits, 0.0);
        let count = text.find("xtask selfcheck: ").expect("the count");
        assert!(
            hits.iter()
                .all(|hit| text.find(&hit.to_string()).is_some_and(|at| at < count))
        );
        for item in CHECKLIST {
            let at = text.find(item).expect("each item is printed");
            assert!(at > count, "{item} after the count");
        }
    }
}
