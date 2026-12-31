//! What Core does to an event by the rules it judges as the event arrives.

use super::super::{APP, drain, msaa};
use super::*;

/// What the rig's last event came to, told by `tell` as judged by `module`'s rule:
/// whether that refused it, when both lines are on its trace and the last queued
/// focus is what it was.
fn is_refused(module: Module, tell: ListenerTell) -> bool {
    let mut rig = Rig::listening_with(&[APP]);
    drain::msaa_focus_committed(&mut rig);
    let rules = begin_module(&mut rig, module);
    rig.decided();
    rig.logged.clear();
    let queued = |rig: &mut Rig| rig.read(|core| format!("{:?}", core.queue.last_focus()));
    let before = queued(&mut rig);
    let tell = Box::new(tell);
    let did = rig.tells(FromListener::Event { rules, tell });
    let mut did = rig.pumped(did).all();
    if did == [drain::reads(&[9])] {
        let mut facts = drain::under_top(9);
        facts.window.raw = RawWindow {
            control_id: 7,
            ..fixtures::raw_window("Grid")
        };
        facts.parent = Some(fixtures::raw_window("Bar"));
        facts.root.raw = fixtures::raw_window("Top");
        did = rig.accepts([facts]).all();
    }
    let decided = rig.decided();
    if !decided.iter().any(|line| line.starts_with("by ")) {
        return false;
    }
    assert_eq!(decided, ["by test refused: refused by its event"]);
    assert_eq!(did, [""; 0]);
    let told = rig.told.last().copied();
    assert!(rig.logged.iter().all(|(trace, _)| *trace == told));
    assert_eq!(queued(&mut rig), before);
    true
}

/// Core judges a refusal by each fact that an MSAA event brings: of a focus, which
/// joins at once, and of a change, which waits. One that names another kind or
/// another program refuses nothing.
#[test]
fn an_msaa_event_is_refused_by_what_it_brought() {
    let judged = |of: (EventKind, &str), ids, applications: &str, matched: &str| {
        let matched = format!(
            "backend = \"msaa\"\n[event-rules.match]\nkind = \"{}\"\n{matched}",
            of.1
        );
        let module = refusal(applications, &matched, Origin::Installed);
        is_refused(module, win(of.0, ids))
    };
    let app = "[\"app40\"]";
    let numbered = verbatim_model::objects::MsaaIds {
        object: 3,
        child: 2,
        ..msaa::client(0)
    };
    let kinds = [
        (EventKind::MsaaFocus, "focus"),
        (EventKind::ValueChange, "value-change"),
    ];
    for of in kinds {
        for (matched, wanted) in [
            ("raw-window-class = \"Grid\"", true),
            ("raw-window-class = \"List\"", false),
            ("window-class = \"Grid\"", true),
            ("parent-window-class = \"Bar\"", true),
            ("parent-window-class.missing = true", false),
            ("top-level-window-class = \"Top\"", true),
            ("window-control-id = 7", true),
            ("window-control-id = 8", false),
            ("object-id = 3\nchild-id = 2", true),
            ("object-id = 3\nchild-id = 0", false),
        ] {
            assert_eq!(
                judged(of, numbered, app, matched),
                wanted,
                "{of:?} {matched}"
            );
        }
        let content = "is-window-content = true";
        assert!(judged(of, msaa::client(0), app, content), "{of:?}");
        for (applications, wanted) in [("\"any\"", true), ("[\"app50\"]", false)] {
            let matched = "raw-window-class = \"Grid\"";
            assert_eq!(
                judged(of, numbered, applications, matched),
                wanted,
                "{of:?}"
            );
        }
    }
    assert!(!judged((EventKind::MsaaFocus, "alert"), numbered, app, ""));
}

/// The same of a UI Automation event, which brings its element's facts too.
#[test]
fn a_ui_automation_event_is_refused_by_what_it_brought() {
    let text = |text: &str| PropertyValue::Text(text.to_owned());
    let brought = [
        (PropertyId::Name, text("Pear")),
        (PropertyId::AutomationId, text("Id")),
        (PropertyId::ClassName, text("Class")),
        (PropertyId::FrameworkId, text("XAML")),
        (PropertyId::ProviderDescription, text("Provider")),
        (PropertyId::Role, PropertyValue::Role(Role::EditableText)),
        (PropertyId::ControlType, PropertyValue::Integer(50_004)),
        (PropertyId::HasTextPattern, PropertyValue::Flag(true)),
        (
            PropertyId::NativeWindow,
            PropertyValue::Window(verbatim_model::WindowHandle::of::<9>()),
        ),
    ];
    let bringing = |cached: &verbatim_protocol::peer::Cached| {
        brought.iter().fold(cached.clone(), |cached, (id, value)| {
            fixtures::recached(&cached, *id, Ok(Some(value.clone())))
        })
    };
    let element = || {
        let window = NodeWindow {
            program: ProgramOf::Owner(named(ProcessKey::Run(APP.run()))),
            ..fixtures::window(1)
        };
        fixtures::told_in(7, window)
    };
    let focus = || {
        let tell = fixtures::focus(7);
        let cached = bringing(&tell.cached);
        ListenerTell::UiaFocus(ReaderUiaFocusTell {
            cached,
            element: element(),
            ..tell
        })
    };
    let notified = |window| {
        let event = UiaEvent::Notification {
            text: "Saved".to_owned(),
            kind: NotificationKind::ActionCompleted,
            processing: NotificationProcessing::ImportantAll,
            activity: "save".to_owned(),
        };
        let mut tell = fixtures::uia(event, 7);
        tell.cached = bringing(&tell.cached);
        tell.window = window;
        tell.element = element();
        let checked = fixtures::checked();
        ListenerTell::Uia { tell, checked }
    };
    let judged = |kind: &str, matched: &str, tell: ListenerTell| {
        let matched =
            format!("backend = \"uia\"\n[event-rules.match]\nkind = \"{kind}\"\n{matched}");
        is_refused(refusal("[\"app40\"]", &matched, Origin::Installed), tell)
    };
    let in_window = || notified(Ok(Some(fixtures::window_of_class(1, "RAIL_WINDOW"))));
    for (matched, wanted) in [
        ("name = \"Pear\"", true),
        ("name = \"Apple\"", false),
        ("automation-id = \"Id\"", true),
        ("uia-class-name = \"Class\"", true),
        ("framework = \"XAML\"", true),
        ("provider-description = \"Provider\"", true),
        ("role = \"editable-text\"", true),
        ("role = \"list\"", false),
        ("control-type = \"Edit\"", true),
        ("control-type = \"ComboBox\"", false),
        ("supports = \"text\"", true),
        ("is-window-content = true", true),
        ("window-class = \"RAIL_WINDOW\"", true),
        ("window-class = \"Grid\"", false),
    ] {
        assert_eq!(judged("focus", matched, focus()), wanted, "{matched}");
        let told = judged("notification", matched, in_window());
        assert_eq!(told, wanted, "{matched}");
    }
    let activity = |is| format!("activity = \"{is}\"");
    assert!(judged("notification", &activity("save"), in_window()));
    assert!(!judged("notification", &activity("open"), in_window()));
    // Of an event in no window that is known; of one whose window closed as the
    // listener looked for it, not even that it has no parent.
    let missing = "parent-window-class.missing = true";
    assert!(judged("notification", missing, notified(Ok(None))));
    let closed = || notified(Err(NoAnswer::Gone));
    assert!(!judged("notification", missing, closed()));
    // A rule on its window leaves it, so it is queued as any other.
    let mut rig = Rig::listening_with(&[]);
    let rules = begin_with(
        &mut rig,
        "backend = \"uia\"\n[event-rules.match]\nkind = \"notification\"\nwindow-class = \"Grid\"",
    );
    let tell = Box::new(closed());
    drop(rig.tells(FromListener::Event { rules, tell }));
    drop(rig.pass(PUMP_MAX_DELAY));
    assert_eq!(events(&mut rig), 1);
}

/// What the listener has of an event, by who judges a refusal of Verbatim's own
/// that names it: of an MSAA event neither the program nor more of its window than
/// the real class.
#[test]
fn the_listener_judges_a_refusal_by_what_it_has_of_the_event() {
    let is_cores = |applications: &str, backend: &str, matched: &str| {
        let matched = format!("{backend}\n[event-rules.match]\n{matched}");
        let module = refusal(applications, &matched, Origin::BuiltIn);
        assert_eq!(module.refusals.len() + module.event_rules.len(), 1);
        module.refusals.is_empty()
    };
    let (any, one) = ("\"any\"", "[\"app40\"]");
    let (msaa, uia) = ("backend = \"msaa\"", "backend = \"uia\"");
    let raw = "raw-window-class = \"Grid\"";
    let numbered = &format!("kind = \"any\"\n{raw}\nobject-id.at-least = 1");
    let in_front = &format!("kind = \"foreground\"\n{raw}");
    let every = "kind = \"any\"\nwindow-class = \"Grid\"";
    let notified = "kind = \"notification\"\nwindow-class = \"Grid\"\nautomation-id = \"Id\"";
    for (applications, backend, matched, wanted) in [
        (any, msaa, numbered.as_str(), false),
        (any, "", in_front, false),
        (any, uia, notified, false),
        (one, uia, notified, false),
        (one, msaa, numbered, true),
        (one, "", in_front, true),
        (any, uia, every, false),
        (any, msaa, "kind = \"focus\"\nwindow-class = \"Grid\"", true),
        (
            any,
            msaa,
            "kind = \"focus\"\nparent-window-class = \"Bar\"",
            true,
        ),
        (
            any,
            uia,
            "kind = \"notification\"\nautomation-id = \"Id\"\nname = \"Pear\"",
            true,
        ),
    ] {
        let is = is_cores(applications, backend, matched);
        assert_eq!(is, wanted, "{applications} {backend} {matched}");
    }
}

/// A rule takes an event of a window behind the one in front, of either interface,
/// and a show, which is taken from no window without one. It takes no event that it
/// does not match, and none that another rule refuses, and it is no reason of one that is
/// taken without it.
#[test]
fn a_rule_takes_an_event_from_any_source() {
    const ALLOW: &str = "allow-any-source";
    let behind = || {
        let mut facts = drain::under_top(9);
        let front = facts.foreground.as_mut().expect("a window in front");
        front.window_is = WindowRelation::Outside;
        front.root_owner_is = WindowRelation::Outside;
        front.same_root_owner = false;
        facts.window.raw = fixtures::raw_window("Grid");
        facts.parent = Some(fixtures::raw_window("Bar"));
        facts
    };
    let decided_from = |facts, module: Module, tell: ListenerTell| {
        let mut rig = Rig::listening_with(&[APP]);
        drain::msaa_focus_committed(&mut rig);
        let rules = begin_module(&mut rig, module);
        rig.decided();
        let tell = Box::new(tell);
        let did = rig.tells(FromListener::Event { rules, tell });
        if rig.pumped(did).all() == [drain::reads(&[9])] {
            drop(rig.accepts([facts]).all());
        }
        rig.decided()
    };
    let decided = |module, tell| decided_from(behind(), module, tell);
    let focus = || win(EventKind::MsaaFocus, msaa::client(1));
    let show = || win(EventKind::Show, msaa::client(0));
    let alert = || win(EventKind::Alert, msaa::client(0));
    let selected = || {
        let mut tell = fixtures::uia(UiaEvent::ElementSelected, 7);
        tell.window = Ok(Some(behind()));
        let checked = fixtures::checked();
        ListenerTell::Uia { tell, checked }
    };
    let (unrelated, never) = ("refused Acceptance(Unrelated)", "refused Acceptance(Never)");
    let raw = "raw-window-class = \"Grid\"";
    let in_front = || {
        let mut facts = behind();
        let front = facts.foreground.as_mut().expect("a window in front");
        front.window_is = WindowRelation::Under;
        facts
    };
    let any = "backend = \"msaa\"\n[event-rules.match]\nkind = \"focus\"\nwindow-class = \"Grid\"";
    let module = ruled("\"any\"", &[(ALLOW, any)], Origin::Installed);
    let no_reason = decided_from(in_front(), module, focus());
    assert_eq!(no_reason, [""; 0]);
    let cases: [(&dyn Fn() -> ListenerTell, _, _, _, _); 4] = [
        (&focus, "msaa", "focus", raw, unrelated),
        (&show, "msaa", "show", raw, never),
        (
            &alert,
            "msaa",
            "alert",
            "parent-window-class = \"Bar\"",
            unrelated,
        ),
        (
            &selected,
            "uia",
            "selection",
            "window-class = \"Grid\"",
            unrelated,
        ),
    ];
    for (tell, backend, kind, matched, without) in cases {
        let on = |kind: &str, matched: &str| {
            format!("backend = \"{backend}\"\n[event-rules.match]\nkind = \"{kind}\"\n{matched}")
        };
        let allowed = on(kind, matched);
        let ruled = |rules: &[(&str, &str)], applications: &str| {
            decided(ruled(applications, rules, Origin::Installed), tell())
        };
        let taken = ["by test allow-any-sourced: taken from any source"];
        assert_eq!(ruled(&[(ALLOW, &allowed)], "\"any\""), taken, "{kind}");
        for other in [
            on(kind, "window-class = \"List\""),
            on("live-region-change", matched),
        ] {
            assert_eq!(ruled(&[(ALLOW, &other)], "\"any\""), [without], "{other}");
        }
        assert_eq!(
            ruled(&[(ALLOW, &allowed)], "[\"app50\"]"),
            [without],
            "{kind}"
        );
        let both = [(ALLOW, allowed.as_str()), ("refuse", allowed.as_str())];
        let refused = ["by test refused: refused by its event"];
        assert_eq!(ruled(&both, "\"any\""), refused, "{kind}");
    }
}

/// Of the shows a rule takes, only a client's and a custom object's, whose id is
/// above 0, go on (`processShowWinEvent`, `IAccessibleHandler/__init__.py` 897 to
/// 907).
#[test]
fn a_show_of_a_windows_own_part_is_refused_though_a_rule_takes_it() {
    use verbatim_model::objects::objid;
    let taken = "by test allow-any-sourced: taken from any source";
    let refused = "refused ShowObject";
    for (object, fate) in [
        (objid::WINDOW, &[taken, refused][..]),
        (objid::CLIENT, &[taken]),
        (5, &[taken]),
    ] {
        let mut rig = Rig::listening_with(&[APP]);
        let shows =
            "backend = \"msaa\"\n[event-rules.match]\nkind = \"show\"\nraw-window-class = \"Edit\"";
        let module = ruled("\"any\"", &[("allow-any-source", shows)], Origin::Installed);
        let rules = begin_module(&mut rig, module);
        rig.decided();
        let tell = Box::new(win(EventKind::Show, drain::ids(9, object, 0)));
        let did = rig.tells(FromListener::Event { rules, tell });
        assert_eq!(rig.pumped(did), [drain::reads(&[9])]);
        drop(drain::accepts(&mut rig, &[9]).all());
        assert_eq!(rig.decided(), fate, "{object}");
    }
}
