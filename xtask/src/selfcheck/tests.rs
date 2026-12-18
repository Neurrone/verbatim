//! Each pattern, on a line that has it and one that does not.

use std::collections::BTreeMap;

use super::*;

/// A corpus holding `files`, the identifiers `known`, the captures
/// `captures` and the test numbers `numbers`.
fn corpus(files: &[&str], known: &[&str], captures: &str, numbers: &[&str]) -> Corpus {
    Corpus {
        files: files.iter().map(|file| (*file).to_owned()).collect(),
        identifiers: known.iter().map(|name| (*name).to_owned()).collect(),
        captures: captures.to_owned(),
        experiments: captures.to_owned(),
        test_numbers: numbers.iter().map(|number| (*number).to_owned()).collect(),
        doomed: vec!["verbatim-gone".to_owned(), "verbatim-gone-logic".to_owned()],
        denied: vec![
            "unsafe_code".to_owned(),
            "clippy::panic".to_owned(),
            "clippy::unwrap_used".to_owned(),
        ],
    }
}

/// The patterns of every line of `text`, as a changed file `file`.
fn patterns(file: &str, text: &str, corpus: &Corpus) -> Vec<(usize, Pattern)> {
    file_hits(file, text, &|_| true, corpus)
        .into_iter()
        .map(|hit| (hit.line, hit.pattern))
        .collect()
}

/// Seven of `mark`, written so this file holds no marker itself.
fn seven(mark: char) -> String {
    std::iter::repeat_n(mark, 7).collect()
}

#[test]
fn a_diff3_conflict_is_found_by_its_base_marker() {
    let conflicted = format!(
        "{} HEAD\nours\n{} parent of 1234567 (a commit)\nbase\n{}\ntheirs\n{} branch\n",
        seven('<'),
        seven('|'),
        seven('='),
        seven('>')
    );
    let lines: Vec<usize> = merge_markers("docs/roadmap.md", conflicted.as_bytes())
        .into_iter()
        .map(|hit| hit.line)
        .collect();
    assert_eq!(lines, [1, 3, 7, 5]);
    // The base marker alone, as a rebase left it on main.
    let base_only = format!("row\n{} parent of 1234567 (a commit)\nrow\n", seven('|'));
    assert_eq!(
        merge_markers("docs/roadmap.md", base_only.as_bytes()).len(),
        1
    );
}

#[test]
fn merge_markers_are_found_in_any_file_and_a_lone_rule_of_equals_signs_is_not() {
    let conflicted = format!(
        "a\n{} HEAD\nours\n{}\ntheirs\n{} branch\n",
        seven('<'),
        seven('='),
        seven('>')
    );
    let lines: Vec<usize> = merge_markers("any.toml", conflicted.as_bytes())
        .into_iter()
        .map(|hit| hit.line)
        .collect();
    assert_eq!(lines, [2, 6, 4]);
    let heading = format!("Title\n{}\n", seven('='));
    assert_eq!(merge_markers("doc.md", heading.as_bytes()), []);
    let crlf = format!("{}\r\n", seven('>'));
    assert_eq!(merge_markers("crlf.txt", crlf.as_bytes()).len(), 1);
}

#[test]
fn a_catch_all_error_arm_is_exact_in_code_and_ignored_in_comments_and_strings() {
    let corpus = corpus(&[], &[], "", &[]);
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
    let corpus = corpus(&[], &[], "", &[]);
    let source = "fn f() { let p = read.pid().unwrap_or(0); }\n#[cfg(test)]\nmod tests {\n    fn g() { let q = r.unwrap_or_default(); }\n}\n";
    let found = patterns("crates/a/src/lib.rs", source, &corpus);
    assert_eq!(found, [(1, Pattern::Default)]);
    assert!(!Pattern::Default.exact());
}

#[test]
fn a_missing_backticked_path_is_exact_unless_planned_and_a_folder_exists_through_its_files() {
    let corpus = corpus(&["crates/a/src/lib.rs"], &[], "", &[]);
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
    let corpus = corpus(&[], &["known_function", "Speaker"], "", &[]);
    let document = "Calls `known_function`, `Core::Speaker`, `say` and `lib.rs`.\nCalls `gone_function()`.\nCalls `speech.speakText`.\n";
    assert_eq!(
        patterns("docs/x.md", document, &corpus),
        [(2, Pattern::UnknownSymbol), (3, Pattern::UnknownSymbol)]
    );
    assert_eq!(patterns("docs/design/x.md", document, &corpus), []);
}

#[test]
fn a_dated_amendment_note_is_exact_and_a_decision_stamp_is_not() {
    let corpus = corpus(&[], &[], "", &[]);
    let document = "The model (Dickson, 2026-12-07).\nIts trust model revised on 2026-11-06.\n**Update (2026-12-01):** more.\nAmended: 2026-12-02.\nThe date `updated 2026-12-03` in code.\n";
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
    let corpus = corpus(&[], &[], "", &[]);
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
fn a_figure_is_a_prompt_unless_a_test_or_an_experiment_holds_it() {
    let corpus = corpus(&[], &[], "measured 7.5 ms there", &["220", "10000"]);
    let document = "It takes 0.22 s.\nUnder 10,000 instructions.\nAbout 7.5 ms.\nAbout 41 ms.\nOn 2026-12-07, 3 sections.\n";
    assert_eq!(
        patterns("docs/x.md", document, &corpus),
        [(4, Pattern::UntestedFigure)]
    );
}

#[test]
fn a_citation_of_a_crate_to_be_deleted_is_a_prompt_outside_its_own_files() {
    let corpus = corpus(&["crates/verbatim-gone/src/lib.rs"], &[], "", &[]);
    let document = "As `crates/verbatim-gone` does.\nAs verbatim-gone-logic does.\nAs verbatim-gone-rewrite does.\n";
    assert_eq!(
        patterns("docs/x.md", document, &corpus),
        [(1, Pattern::DoomedCrate), (2, Pattern::DoomedCrate)]
    );
    let source = "use verbatim_gone::Thing;\n";
    assert_eq!(
        patterns("crates/new/src/lib.rs", source, &corpus),
        [(1, Pattern::DoomedCrate)]
    );
    assert_eq!(
        patterns("crates/verbatim-gone/src/lib.rs", source, &corpus),
        []
    );
    assert_eq!(patterns("docs/roadmap/skeleton.md", document, &corpus), []);
    assert_eq!(patterns("docs/design/x.md", document, &corpus), []);
}

#[test]
fn expected_speech_is_a_prompt_unless_a_capture_holds_it() {
    let corpus = corpus(&[], &[], "say alpha 2 of 4\n", &[]);
    let snapshot = "step 1: press downarrow\nsay alpha 2 of 4\nsay gamma 9 of 9\n";
    assert_eq!(
        patterns(
            "crates/c/src/features/f/scenarios/s/snapshot.txt",
            snapshot,
            &corpus
        ),
        [(3, Pattern::UncapturedSpeech)]
    );
    let scenario = "fn s() {\n    scenario.speech().expect(&[\"alpha 2 of 4\"]);\n    scenario.speech().expect(&[&format!(\"{title} window gone\")]);\n    scenario.speech().expect(&[\n        \"zebra on its own line\",\n    ]);\n    keys.send(&[\"tab\"]).expect(\"opens the second text box\");\n}\n";
    assert_eq!(
        patterns("crates/verbatim-e2e/src/scenarios/x.rs", scenario, &corpus),
        [
            (3, Pattern::UncapturedSpeech),
            (5, Pattern::UncapturedSpeech)
        ]
    );
}

#[test]
fn only_added_lines_are_read() {
    let corpus = corpus(&[], &[], "", &[]);
    let document = "a -> b\nc -> d\n";
    let hits = file_hits("docs/x.md", document, &|line| line == 2, &corpus);
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].line, 2);
}

#[test]
fn the_added_lines_are_read_from_a_diff_without_context() {
    let diff = "diff --git a/x.md b/x.md\n--- a/x.md\n+++ b/x.md\n@@ -1,0 +2,3 @@\n+a\n+b\n+c\n@@ -9 +12 @@\n-old\n+new\n@@ -20,2 +22,0 @@\n-gone\n-gone\ndiff --git a/y.rs b/y.rs\n--- a/y.rs\n+++ /dev/null\n@@ -1 +0,0 @@\n-x\n";
    let added = added_lines(diff);
    assert_eq!(
        added,
        BTreeMap::from([("x.md".to_owned(), BTreeSet::from([2, 3, 4, 12]))])
    );
    // A removed line reading `-- x` and an added one reading `++ y`
    // are changed lines, not a header.
    let lookalike = "diff --git a/z.md b/z.md\n--- a/z.md\n+++ b/z.md\n@@ -1 +1,2 @@\n--- x\n+++ y\n+z\n@@ -5 +6 @@\n-o\n+n\n";
    assert_eq!(
        added_lines(lookalike),
        BTreeMap::from([("z.md".to_owned(), BTreeSet::from([1, 2, 6]))])
    );
}

#[test]
fn the_crates_to_be_deleted_are_read_from_the_roadmaps_list() {
    let roadmap = "## Phase\n\n### Replaced and removed\n\nIntro.\n\n- [ ] `crates/verbatim-old` (today's): replaced by the new one; deleted in order.\n- [ ] `crates/verbatim-a` and `crates/verbatim-a-logic`: replaced; deleted.\n- [ ] `crates/verbatim-kept`'s part (`crates/verbatim-kept/src/x.rs`): rewritten with the shells.\n- [ ] The registry (`crates/verbatim-e2e/src/registry.rs`): deleted when `crates/verbatim-e2e`'s scenarios move.\n- [ ] `crates/verbatim-ext`: replaced whole by the new design.\n\n### Next\n\n- [ ] `crates/verbatim-later`: deleted.\n";
    assert_eq!(
        doomed_crates(roadmap).expect("the list is there"),
        [
            "verbatim-old",
            "verbatim-a",
            "verbatim-a-logic",
            "verbatim-ext"
        ]
    );
    assert!(doomed_crates("## Nothing here\n").is_err());
}

/// The added lines are found whatever prefixes the user's git
/// configuration gives a diff.
#[test]
fn the_added_lines_are_found_with_diff_prefixes_configured_away() {
    let temp = verbatim_test_temp::TempFolder::new("xtask-selfcheck-prefix");
    let root = temp.path();
    let run =
        |git_args: &[&str]| check::git(root, git_args).unwrap_or_else(|error| panic!("{error}"));
    run(&["init", "--quiet", "--initial-branch=main"]);
    run(&["config", "user.email", "selfcheck@example.invalid"]);
    run(&["config", "user.name", "selfcheck"]);
    run(&["config", "commit.gpgsign", "false"]);
    fs::write(root.join("a.md"), "one\n").expect("write");
    run(&["add", "."]);
    run(&["commit", "--quiet", "-m", "base"]);
    let base = run(&["rev-parse", "HEAD"]);
    fs::write(root.join("a.md"), "one\ntwo -> three\n").expect("write");
    let expected = BTreeMap::from([("a.md".to_owned(), BTreeSet::from([2]))]);
    for (key, value) in [("diff.noprefix", "true"), ("diff.mnemonicPrefix", "true")] {
        run(&["config", key, value]);
        let diff = run(&diff_arguments(base.trim()));
        assert_eq!(added_lines(&diff), expected, "{key}");
        run(&["config", "--unset", key]);
    }
}

#[test]
fn a_defect_log_is_a_prompt_outside_tests_and_imports() {
    let corpus = corpus(&[], &[], "", &[]);
    let source = "use verbatim_log::defect;\nfn f() {\n    log::defect!(Category::Events, \"Core found a defect\");\n    defect!(Category::Speech, \"gone\");\n    log::warning!(Category::Audio, \"defect!(reopened\");\n    // defect!( in a comment\n    self.log(Decision::Defect(Defect::LateReply));\n    return defect(\"the window has no process\");\n    let r = text::defect(span);\n    has_defect(x);\n    let d = Defect::LateReply;\n    defect_holding(unsent, \"a job for an ended worker\");\n    let defects = 2;\n}\n#[cfg(test)]\nmod tests {\n    fn g() { log::defect!(Category::Events, \"x\"); }\n}\n";
    assert_eq!(
        patterns("crates/a/src/lib.rs", source, &corpus),
        [
            (3, Pattern::DefectLog),
            (4, Pattern::DefectLog),
            (7, Pattern::DefectLog),
            (8, Pattern::DefectLog),
            (9, Pattern::DefectLog),
            (12, Pattern::DefectLog)
        ]
    );
    assert!(!Pattern::DefectLog.exact());
}

#[test]
fn a_bare_return_is_a_prompt_outside_tests() {
    let corpus = corpus(&[], &[], "", &[]);
    let source = "fn f(x: Option<u8>) {\n    let Some(y) = x else { return; };\n    let Some(z) = x else { return };\n    if y == z {\n        return;\n    }\n    return_to(y);\n    let r = \"return;\";\n}\nfn g() -> u8 {\n    return 1;\n}\n#[cfg(test)]\nmod tests {\n    fn h() { return; }\n}\n";
    assert_eq!(
        patterns("crates/a/src/lib.rs", source, &corpus),
        [
            (2, Pattern::BareReturn),
            (3, Pattern::BareReturn),
            (5, Pattern::BareReturn)
        ]
    );
    assert!(!Pattern::BareReturn.exact());
}

#[test]
fn a_hand_written_unsafe_impl_of_send_or_sync_is_a_prompt() {
    let corpus = corpus(&[], &[], "", &[]);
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

#[test]
fn an_allow_or_expect_of_a_denied_lint_is_a_prompt() {
    let corpus = corpus(&[], &[], "", &[]);
    let source = "#![cfg_attr(not(test), allow(clippy::panic, clippy::doc_markdown))]\n#![allow(\n    unsafe_code,\n    clippy::too_many_lines\n)]\n#[expect(clippy::unwrap_used, reason = \"a test's own value\")]\nfn f() {\n    let v = x.expect(\"unsafe_code\");\n    let w = clippy::panic;\n}\n#[allow(clippy::too_many_lines, clippy::panics)]\nfn g() {}\n#![cfg_attr(\n    windows,\n    allow(\n        clippy::panic,\n        clippy::unwrap_used\n    )\n)]\n#![cfg_attr(\n    test,\n    allow(\n        clippy::panic,\n        clippy::unwrap_used\n    )\n)]\n#![cfg_attr(test, allow(clippy::panic))]\n#[derive(Debug)]\nfn h() { let u = clippy::panic; }\n";
    assert_eq!(
        patterns("crates/a/src/lib.rs", source, &corpus),
        [
            (1, Pattern::AllowedDeniedLint),
            (3, Pattern::AllowedDeniedLint),
            (6, Pattern::AllowedDeniedLint),
            (16, Pattern::AllowedDeniedLint),
            (17, Pattern::AllowedDeniedLint)
        ]
    );
    assert!(!Pattern::AllowedDeniedLint.exact());
}

#[test]
fn the_denied_lints_are_read_from_the_workspace_lint_tables() {
    let manifest = "[package]\nname = \"x\"\n\n[workspace.lints.rust]\nmissing_docs = \"warn\"\nunsafe_code = \"deny\"\n# panic = \"deny\"\n\n[workspace.lints.clippy]\npedantic = { level = \"warn\", priority = -1 }\nunwrap_used = \"deny\"\nexit = { level = \"forbid\" }\n\n[profile.dev]\nopt-level = \"deny\"\n";
    assert_eq!(
        denied_lints(manifest).expect("the tables are there"),
        ["unsafe_code", "clippy::unwrap_used", "clippy::exit"]
    );
    assert!(denied_lints("[package]\nname = \"x\"\n").is_err());
    let real = fs::read_to_string(crate::workspace_root().join(MANIFEST)).expect("the manifest");
    let denied = denied_lints(&real).expect("the tables are there");
    for lint in [
        "unsafe_code",
        "clippy::wildcard_enum_match_arm",
        "clippy::unwrap_used",
    ] {
        assert!(
            denied.iter().any(|known| known == lint),
            "{lint} in {denied:?}"
        );
    }
}

/// The roadmap's own list reads, and every crate it still deletes
/// exists, so the list has not gone stale.
#[test]
fn the_roadmaps_list_names_only_crates_that_exist() {
    let root = crate::workspace_root();
    let roadmap = fs::read_to_string(root.join(ROADMAP)).expect("the roadmap");
    let doomed = doomed_crates(&roadmap).expect("the list is there");
    for name in &doomed {
        assert!(
            root.join("crates").join(name).is_dir(),
            "{name} is listed for deletion but is gone"
        );
    }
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
