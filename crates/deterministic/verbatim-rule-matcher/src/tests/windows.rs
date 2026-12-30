//! The class a window is seen as, and its interface.

use verbatim_model::class::Class as Name;
use verbatim_model::window::RawWindow;
use verbatim_rule_types::WindowRule;

use super::*;

/// A window rule for each match and action.
fn rules(written: &[(&str, &str)]) -> Vec<WindowRule> {
    let each = written.iter().map(|(matched, action)| {
        let module = module("window-rules", "", matched, action);
        module.window_rules.first().unwrap().rule.clone()
    });
    each.collect()
}

const WRAPPED: [(&str, &str); 4] = [
    (
        "raw-window-class.prefix = \"Forms\"",
        "read-class-as = { after = \".\", before = \".app.\" }",
    ),
    (
        "raw-window-class.prefix = \"T:\"",
        "read-class-as = { after = \":\" }",
    ),
    (
        "unwrapped-window-class = [\"EDIT\", \"TEdit\"]",
        "read-class-as = \"Edit\"",
    ),
    ("raw-window-class = \"T:Raw\"", "read-class-as = \"Whole\""),
];

fn judge<'a>(
    rules: &'a [WindowRule],
    version: Option<&'a Answer<Option<ProgramVersion>>>,
) -> WindowJudge<'a, std::slice::Iter<'a, WindowRule>> {
    WindowJudge {
        rules: rules.iter(),
        windows_build: Answer::Is(22_631),
        version,
    }
}

fn raw(class: &str, control_id: i32) -> RawWindow {
    RawWindow {
        class: Name::of(class),
        control_id,
    }
}

fn seen(rules: &[WindowRule], class: &str) -> Option<String> {
    match judge(rules, None).seen(KnownWindow::Read(&raw(class, 0))) {
        WindowOutcome::Judged(seen) => seen.name().map(str::to_owned),
        WindowOutcome::Open(open) => panic!("{open:?}"),
    }
}

/// The interface of a window whose class is judged first, as a caller judges it.
fn judged_backend(
    judge: &WindowJudge<'_, std::slice::Iter<'_, WindowRule>>,
    window: &RawWindow,
    parent: Near<'_>,
    top_level: Near<'_>,
) -> WindowOutcome<Option<Backend>> {
    let window = KnownWindow::Read(window);
    match judge.seen(window) {
        WindowOutcome::Judged(seen) => judge.backend(window, &seen, parent, top_level),
        WindowOutcome::Open(open) => WindowOutcome::Open(open),
    }
}

/// The real name's own renaming, or else a part of it renamed once.
#[test]
fn a_class_is_unwrapped_once_and_then_renamed_once() {
    let rules = rules(&WRAPPED);
    for (class, is) in [
        ("EDIT", "Edit"),
        ("Edit", "Edit"),
        ("Forms10.EDIT.app.0.1", "Edit"),
        ("Forms10.A.app.B.app.0", "A.app.B"),
        ("T:TEdit", "Edit"),
        ("T:T:TEdit", "T:TEdit"),
        ("T:Raw", "Whole"),
        // A mark that is not there, or nothing between them.
        ("Forms10.EDIT", "Forms10.EDIT"),
        ("Forms10..app.0", "Forms10..app.0"),
        ("T:", "T:"),
        ("Other", "Other"),
    ] {
        assert_eq!(seen(&rules, class).as_deref(), Some(is), "{class}");
    }
    assert_eq!(seen(&rules, ""), None);
    assert_eq!(seen(&[], "EDIT").as_deref(), Some("EDIT"));
}

/// Of two rules on one window at one step, the later decides: which fixed name, and which
/// part. One still open leaves the class open where it comes last, and only there.
#[test]
fn the_later_of_two_rules_at_one_step_names_the_class() {
    let raw_name = "raw-window-class = \"T:EDIT\"";
    let unwrapped = "unwrapped-window-class = \"T:EDIT\"";
    for matched in [raw_name, unwrapped] {
        let (list, edit) = (
            (matched, "read-class-as = \"List\""),
            (matched, "read-class-as = \"Edit\""),
        );
        for (written, is) in [([list, edit], "Edit"), ([edit, list], "List")] {
            assert_eq!(seen(&rules(&written), "T:EDIT").as_deref(), Some(is));
        }
        let of_version = format!("{matched}\napplication-version.at-least = \"2\"");
        let waits = (of_version.as_str(), "read-class-as = \"Edit\"");
        assert_eq!(
            seen(&rules(&[waits, list]), "T:EDIT").as_deref(),
            Some("List")
        );
        let last = rules(&[list, waits]);
        let window = raw("T:EDIT", 0);
        let version = OpenWindow {
            version: true,
            ..OpenWindow::default()
        };
        assert_eq!(
            judge(&last, None).seen(KnownWindow::Read(&window)),
            WindowOutcome::Open(version)
        );
    }
    let of_wrapped = "raw-window-class.prefix = \"T:\"";
    let (after, before) = (
        (of_wrapped, "read-class-as = { after = \":\" }"),
        (of_wrapped, "read-class-as = { before = \":\" }"),
    );
    for (written, is) in [([after, before], "T"), ([before, after], "EDIT")] {
        assert_eq!(seen(&rules(&written), "T:EDIT").as_deref(), Some(is));
    }
}

#[test]
fn ui_automation_is_chosen_before_msaa_whichever_rule_is_first() {
    let mut written = WRAPPED.to_vec();
    written.extend([
        ("window-class = \"Edit\"", "read-with = \"msaa\""),
        ("raw-window-class = \"TEdit\"", "read-with = \"uia\""),
    ]);
    let rules = rules(&written);
    for (class, backend) in [
        ("EDIT", Some(Backend::Msaa)),
        ("T:TEdit", Some(Backend::Msaa)),
        ("TEdit", Some(Backend::Uia)),
        ("Other", None),
        ("", None),
    ] {
        let chosen = judged_backend(
            &judge(&rules, None),
            &raw(class, 0),
            Near::NotAsked,
            Near::NotAsked,
        );
        assert_eq!(chosen, WindowOutcome::Judged(backend), "{class}");
    }
}

/// A class renamed for a control id is renamed where the window has it, and in no
/// window whose control id was not read, whichever id the rule names.
#[test]
fn a_rename_by_control_id_holds_only_where_the_id_was_read() {
    for named in [0, 7] {
        let matched = format!("raw-window-class = \"Host\"\nwindow-control-id = {named}");
        let rules = rules(&[(&matched, "read-class-as = \"Pane\"")]);
        for (window, is) in [
            (KnownWindow::Read(&raw("Host", named)), "Pane"),
            (KnownWindow::Read(&raw("Host", 3)), "Host"),
            (KnownWindow::OfClass(&Name::of("Host")), "Host"),
        ] {
            let WindowOutcome::Judged(seen) = judge(&rules, None).seen(window) else {
                panic!("no rule asks for more");
            };
            assert_eq!(seen.name(), Some(is), "{named} of {window:?}");
        }
    }
}

/// Another window is asked for only by a rule that is still possible, and its
/// class is seen by its own control id.
#[test]
fn a_window_near_is_asked_for_only_where_a_rule_needs_it() {
    let rules = rules(&[
        (
            "raw-window-class = \"Host\"\nwindow-control-id = 7",
            "read-class-as = \"Pane\"",
        ),
        (
            "window-class = \"List\"\nparent-window-class = \"Pane\"",
            "read-with = \"uia\"",
        ),
        (
            "top-level-window-class = \"Bar\"\nnot.raw-window-class = \"Start\"",
            "read-with = \"msaa\"",
        ),
    ]);
    let judge = judge(&rules, None);
    let bar = raw("Bar", 0);
    let asked = |parent, top_level| {
        WindowOutcome::Open(OpenWindow {
            window: false,
            parent,
            top_level,
            version: false,
        })
    };
    let ask = |class, parent, top| judged_backend(&judge, &raw(class, 0), parent, top);
    assert_eq!(
        ask("Start", Near::NotAsked, Near::NotAsked),
        WindowOutcome::Judged(None)
    );
    assert_eq!(
        ask("Bar", Near::NotAsked, Near::NotAsked),
        asked(false, true)
    );
    assert_eq!(
        ask("List", Near::NotAsked, Near::NotAsked),
        asked(true, false)
    );
    let (host, other_host) = (raw("Host", 7), raw("Host", 8));
    let is = |window| Near::Is(KnownWindow::Read(window));
    assert_eq!(
        ask("List", is(&host), Near::NotAsked),
        WindowOutcome::Judged(Some(Backend::Uia))
    );
    assert_eq!(
        ask("List", is(&other_host), Near::NotAsked),
        asked(false, true)
    );
    assert_eq!(
        ask("List", Near::None, is(&bar)),
        WindowOutcome::Judged(Some(Backend::Msaa))
    );
    assert_eq!(
        ask("List", Near::None, Near::None),
        WindowOutcome::Judged(None)
    );
    // A class without a name is no `Start`.
    assert_eq!(
        ask("", Near::NotAsked, is(&bar)),
        WindowOutcome::Judged(Some(Backend::Msaa))
    );
}

#[test]
fn the_version_is_asked_for_only_where_the_rest_of_a_rule_holds() {
    let rules = rules(&[
        (
            "raw-window-class = \"Host\"\napplication-version.at-least = \"16\"",
            "read-class-as = \"Pane\"",
        ),
        ("window-class = \"Pane\"", "read-with = \"uia\""),
    ]);
    let ask = |class, version| {
        judged_backend(
            &judge(&rules, version),
            &raw(class, 0),
            Near::NotAsked,
            Near::NotAsked,
        )
    };
    assert_eq!(ask("Other", None), WindowOutcome::Judged(None));
    let version = OpenWindow {
        version: true,
        ..OpenWindow::default()
    };
    assert_eq!(ask("Host", None), WindowOutcome::Open(version));
    let unmet = [Answer::Is(None), Answer::Unreadable];
    for unmet in &unmet {
        assert_eq!(ask("Host", Some(unmet)), WindowOutcome::Judged(None));
    }
}

/// No test of Windows' build holds while it is unreadable, one that a low
/// number would pass included.
#[test]
fn no_test_of_an_unreadable_build_holds() {
    let rules = rules(&[(
        "window-class = \"List\"\nwindows-build.below = 30000",
        "read-with = \"uia\"",
    )]);
    for (windows_build, backend) in [
        (Answer::Is(22_631), Some(Backend::Uia)),
        (Answer::Unreadable, None),
    ] {
        let judge = WindowJudge {
            windows_build,
            ..judge(&rules, None)
        };
        let chosen = judged_backend(&judge, &raw("List", 0), Near::NotAsked, Near::NotAsked);
        assert_eq!(chosen, WindowOutcome::Judged(backend), "{windows_build:?}");
    }
}
