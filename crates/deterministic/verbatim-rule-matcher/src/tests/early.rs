//! The refusals that the listener judges.

use verbatim_model::class::Class as Name;
use verbatim_model::objects::objid;
use verbatim_rule_types::{
    EarlyRefusal, EarlyText, ModuleName, MsaaKind, Named, UiaPlainKind, WindowRule,
};

use super::*;

/// A refusal for each backend and match.
fn refusals(written: &[(&str, &str)]) -> Vec<Named<EarlyRefusal>> {
    let each = written.iter().map(|(backend, matched)| {
        let backend = if backend.is_empty() {
            String::new()
        } else {
            format!("backend = \"{backend}\"")
        };
        let module = module("event-rules", &backend, matched, "event = \"refuse\"");
        let (held, _) = module.held(Origin::BuiltIn);
        let rule = held.refusals.first().unwrap().clone();
        Named {
            module: ModuleName::new("Test").unwrap(),
            id: rule.id,
            rule: rule.rule,
        }
    });
    each.collect()
}

/// Whether one of `refusals` refuses the event, no window rule given.
fn refused(refusals: &[Named<EarlyRefusal>], event: EarlyEvent<'_>) -> WindowOutcome<bool> {
    let judge = WindowJudge {
        rules: std::iter::empty::<&WindowRule>(),
        windows_build: Answer::Unreadable,
        version: None,
    };
    match judge.refusal(event, refusals.iter()) {
        WindowOutcome::Judged(refusal) => WindowOutcome::Judged(refusal.is_some()),
        WindowOutcome::Open(open) => WindowOutcome::Open(open),
    }
}

const fn msaa(kind: MsaaKind, object_id: i32, child_id: i32) -> Happened {
    Happened::Msaa {
        kind,
        object_id,
        child_id,
    }
}

const IS: WindowOutcome<bool> = WindowOutcome::Judged(true);
const NOT: WindowOutcome<bool> = WindowOutcome::Judged(false);

const fn asks_for(window: bool, parent: bool) -> WindowOutcome<bool> {
    WindowOutcome::Open(OpenWindow {
        window,
        parent,
        top_level: false,
        version: false,
    })
}

/// Each refuses only the events of its interface and kind, and by the ids and
/// the real class that came with them.
#[test]
fn an_msaa_refusal_is_judged_by_the_events_kind_ids_and_class() {
    let grid = Name::of("Grid");
    let judged = |matched: &str, happened: &Happened| {
        let event = EarlyEvent {
            happened,
            window: EarlyWindow::Raw(&grid),
            texts: &[],
        };
        refused(&refusals(&[("msaa", matched)]), event)
    };
    let numbered = "kind = \"any\"\nraw-window-class = \"Grid\"\nobject-id.at-least = 1";
    assert_eq!(judged(numbered, &msaa(MsaaKind::Focus, 1, 0)), IS);
    assert_eq!(judged(numbered, &msaa(MsaaKind::Hide, 3, 0)), IS);
    assert_eq!(
        judged(numbered, &msaa(MsaaKind::Focus, objid::CLIENT, 0)),
        NOT
    );
    assert_eq!(judged(numbered, &Happened::Uia(UiaPlainKind::Focus)), NOT);

    let of_a_menu = "kind = [\"menu-start\", \"menu-end\"]\nraw-window-class = \"Grid\"";
    assert_eq!(
        judged(of_a_menu, &msaa(MsaaKind::MenuEnd, objid::CLIENT, 0)),
        IS
    );
    assert_eq!(
        judged(of_a_menu, &msaa(MsaaKind::Focus, objid::CLIENT, 0)),
        NOT
    );
    let of_another = "kind = \"any\"\nraw-window-class = \"List\"";
    assert_eq!(judged(of_another, &msaa(MsaaKind::Focus, 1, 0)), NOT);

    let child = "kind = \"focus\"\nchild-id = 2";
    assert_eq!(judged(child, &msaa(MsaaKind::Focus, objid::CLIENT, 2)), IS);
    assert_eq!(judged(child, &msaa(MsaaKind::Focus, 2, 0)), NOT);
    let whole = "kind = \"focus\"\nis-window-content = true";
    assert_eq!(judged(whole, &msaa(MsaaKind::Focus, objid::CLIENT, 0)), IS);
    assert_eq!(judged(whole, &msaa(MsaaKind::Focus, objid::CLIENT, 1)), NOT);
    assert_eq!(judged(whole, &msaa(MsaaKind::Focus, objid::WINDOW, 0)), NOT);
}

/// What a refusal needs of the window is asked for only where the event leaves
/// it possible, and not where another refuses the event anyway.
#[test]
fn a_refusal_asks_for_a_window_only_where_the_event_leaves_it_possible() {
    let by_parent = (
        "msaa",
        "kind = \"focus\"\nobject-id = 1\nparent-window-class = \"Bar\"",
    );
    let by_class = (
        "msaa",
        "kind = \"focus\"\nchild-id = 5\nraw-window-class = \"Grid\"",
    );
    let refusals = refusals(&[by_parent, by_class]);
    let grid = Name::of("Grid");
    let judged = |happened: Happened, window: EarlyWindow<'_>| {
        let event = EarlyEvent {
            happened: &happened,
            window,
            texts: &[],
        };
        refused(&refusals, event)
    };
    let focus = |object, child| msaa(MsaaKind::Focus, object, child);
    assert_eq!(judged(focus(2, 0), EarlyWindow::NotAsked), NOT);
    assert_eq!(
        judged(focus(2, 5), EarlyWindow::NotAsked),
        asks_for(true, false)
    );
    assert_eq!(
        judged(focus(1, 0), EarlyWindow::Raw(&grid)),
        asks_for(false, true)
    );
    assert_eq!(judged(focus(1, 5), EarlyWindow::Raw(&grid)), IS);
}

/// A window that is seen gives its classes. One there is none of has no parent
/// and no class; of one that was not found not even that is known.
#[test]
fn a_refusal_is_judged_by_the_window_as_it_was_found() {
    let (grid, bar) = (Name::of("Grid"), Name::of("Bar"));
    let judge = WindowJudge {
        rules: std::iter::empty::<&WindowRule>(),
        windows_build: Answer::Unreadable,
        version: None,
    };
    let WindowOutcome::Judged(class) = judge.seen(KnownWindow::OfClass(&grid)) else {
        panic!("no rule asks for more");
    };
    let seen = EarlyWindow::Seen {
        window: KnownWindow::OfClass(&grid),
        class: &class,
        parent: Near::Is(KnownWindow::OfClass(&bar)),
        top_level: Near::NotAsked,
    };
    let happened = msaa(MsaaKind::Focus, objid::CLIENT, 0);
    let judged = |matched: &str, window| {
        let matched = format!("kind = \"focus\"\n{matched}");
        let event = EarlyEvent {
            happened: &happened,
            window,
            texts: &[],
        };
        refused(&refusals(&[("", &matched)]), event)
    };
    for (matched, of_seen, of_none, of_unread) in [
        ("window-class = \"Grid\"", IS, NOT, NOT),
        ("parent-window-class = \"Bar\"", IS, NOT, NOT),
        ("not.window-class = \"Grid\"", NOT, IS, IS),
        ("parent-window-class.missing = true", NOT, IS, NOT),
    ] {
        assert_eq!(judged(matched, seen), of_seen, "{matched}");
        assert_eq!(judged(matched, EarlyWindow::None), of_none, "{matched}");
        assert_eq!(
            judged(matched, EarlyWindow::Unreadable),
            of_unread,
            "{matched}"
        );
    }
    // One that tests nothing but the kind.
    assert_eq!(judged("", EarlyWindow::NotAsked), IS);
}

/// A UI Automation event's refusal is judged by the texts its element came with.
/// One that could not be read is neither a text nor blank.
#[test]
fn a_ui_automation_refusal_is_judged_by_the_texts_that_came() {
    let happened = Happened::UiaNotification {
        activity: String::new(),
    };
    let text = |text: &str| Answer::Is(Some(text.to_owned()));
    let judged = |matched: &str, id: Answer<Option<String>>| {
        let matched = format!("kind = \"notification\"\n{matched}");
        let texts = [
            (EarlyText::AutomationId, id),
            (EarlyText::UiaClassName, text("Pear")),
        ];
        let event = EarlyEvent {
            happened: &happened,
            window: EarlyWindow::NotAsked,
            texts: &texts,
        };
        refused(&refusals(&[("uia", &matched)]), event)
    };
    let both = "automation-id = \"Text\"\nuia-class-name = \"Pear\"";
    assert_eq!(judged(both, text("Text")), IS);
    assert_eq!(judged(both, text("Other")), NOT);
    assert_eq!(judged(both, Answer::Unreadable), NOT);
    let blank = "automation-id.blank = true";
    assert_eq!(judged(blank, text(" ")), IS);
    assert_eq!(judged(blank, Answer::Is(None)), IS);
    assert_eq!(judged(blank, text("Text")), NOT);
    assert_eq!(judged(blank, Answer::Unreadable), NOT);
}
