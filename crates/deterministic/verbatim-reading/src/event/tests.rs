//! The check's tests: what each reads, and what it tells when a read fails.

use std::collections::{BTreeMap, BTreeSet};
use verbatim_protocol::peer::fixtures::raw_window;

use verbatim_log::LineKind;
use verbatim_model::objects::{Probe, ProviderAnswer};
use verbatim_model::{Pid, ThreadId, WindowHandle};
use verbatim_protocol::peer::{
    AppFailure, Cached, DesktopEvent, NoAnswer, NoWindow, PropertyReads, Time,
};
use verbatim_test_log::{kinds, logged};
use verbatim_windows_calls::api::uia::TreeStep;
use verbatim_windows_calls::object::ObjectId;

use super::check::has_focus;
use super::{About, CheckedEvent, DesktopSaid, EventCheck, FoundEvent};
use crate::arena::Names;
use crate::platform::{Access, Ancestor, CallError, Condition, GoneBy, UnopenedElement, Value};
use crate::scripted::{Apis, MayBlock, el, scripted};
use crate::values::uia;
use verbatim_rule_types::RuleId;
use verbatim_window_facts::WindowNow;

/// The check of an event of "sender", in process 8120, that says `said`: with
/// the rules of no module, nothing cached and no probe.
fn event(said: DesktopSaid) -> EventCheck<ObjectId> {
    EventCheck {
        rules: crate::scripted::rules::listener_rules(),
        about: About {
            said,
            process: Pid::of::<8120>(),
            program: None,
            at: Time(0),
            hung: None,
            cached: Cached::default(),
            trace: verbatim_protocol::peer::fixtures::TRACE,
        },
        element: UnopenedElement::of::<Apis>(el("sender")),
        runtime_id: verbatim_protocol::peer::fixtures::element_key(&[42, 1]),
        probes: BTreeMap::new(),
    }
}

/// A notification of no text.
fn notification() -> DesktopSaid {
    DesktopSaid::Uia(DesktopEvent::Notification {
        kind: verbatim_model::NotificationKind::Other,
        processing: verbatim_model::NotificationProcessing::All,
        text: String::new(),
        activity: String::new(),
    })
}

/// Puts "sender" in window 31, of class `class`, whose top-level window is
/// Notepad's window 30, the foreground; both of the process `program`.
fn in_notepad(world: &mut crate::scripted::Script, class: &str, program: Pid) {
    let (window, top) = (WindowHandle::of::<31>(), WindowHandle::of::<30>());
    world.caches("sender", uia::NATIVE_WINDOW, &Value::I4(31));
    for (window, class) in [(window, class), (top, "Notepad")] {
        let facts = WindowNow {
            raw: raw_window(class),
            program,
            ..crate::scripted::window_now()
        };
        world.window(window, Some(facts));
        world.ancestor(window, Ancestor::RootOwner, Some(top));
    }
    world.ancestor(window, Ancestor::Root, Some(top));
    world.ancestor(window, Ancestor::Parent, Some(top));
    world.desktop(Some(WindowHandle::of::<10>()));
    world.foreground(Some(top));
    world.foreground_thread(None);
}

/// "sender" answers that it has the keyboard focus.
fn has_the_focus(world: &mut crate::scripted::Script) {
    world.current(
        el("sender"),
        uia::HAS_KEYBOARD_FOCUS,
        Access::DefaultIfLacking,
        Ok(Value::Bool(true)),
    );
}

/// The check of a focus on "sender", which is no window, whose walk up
/// to its nearest window answers `walk`; of a notification when
/// `notification`.
fn checked(notification: bool, walk: Result<Option<ObjectId>, CallError>) -> NoWindow {
    let mut script = scripted();
    script
        .world()
        .caches("sender", uia::NATIVE_WINDOW, &Value::Absent);
    let windowed = Condition::Not(Box::new(Condition::Property(
        uia::NATIVE_WINDOW,
        verbatim_windows_calls::api::uia::ConditionValue::I4(0),
    )));
    let walk_to = (TreeStep::Normalize, &windowed, &[uia::NATIVE_WINDOW]);
    if walk == Err(CallError::Refused) {
        // The walk is the check's first counted call.
        script.world().refuse_from(0);
    } else {
        script
            .world()
            .walk(el("sender"), walk_to.0, walk_to.1, walk_to.2, walk);
    }
    let said = if notification {
        self::notification()
    } else {
        DesktopSaid::Focus
    };
    let check = event(said);
    let found = check.run(&mut script, &Names::new(), &MayBlock);
    assert!(script.world().done(), "{script:?}");
    let CheckedEvent::InNoWindow(unplaced) = found else {
        panic!("{found:?}");
    };
    unplaced.why
}

/// What a check found of an event's element, which it found in a window.
#[track_caller]
fn in_its_window(found: CheckedEvent<ObjectId>) -> FoundEvent<ObjectId> {
    match found {
        CheckedEvent::Found(found) => found,
        CheckedEvent::Refused { .. } | CheckedEvent::InNoWindow(_) => panic!("{found:?}"),
    }
}

/// A walk to the event's window that failed is sent with why, logged
/// once where the check takes it: a failure as handled, and a refusal,
/// which an event's check never meets, as a defect. A notification's is
/// no window, as NVDA's handler takes it, logged the same.
#[test]
fn a_failed_walk_to_the_events_window_is_sent_with_why() {
    let timed_out = || Err(CallError::Failed(AppFailure::TimedOut));
    let (why, lines) = logged(|| checked(false, timed_out()));
    assert_eq!(
        why,
        NoWindow::Unread(NoAnswer::Failed(AppFailure::TimedOut))
    );
    assert_eq!(kinds(&lines), [LineKind::DebugWarning]);
    let (why, lines) = logged(|| checked(false, Err(CallError::Refused)));
    assert_eq!(why, NoWindow::Unread(NoAnswer::Defect));
    assert_eq!(kinds(&lines), [LineKind::Defect]);
    let (why, lines) = logged(|| checked(true, timed_out()));
    assert_eq!(why, NoWindow::InNone);
    assert_eq!(kinds(&lines), [LineKind::DebugWarning]);
    let (why, lines) = logged(|| checked(false, Ok(None)));
    assert_eq!(why, NoWindow::InNone);
    assert_eq!(kinds(&lines), []);
}

/// The check of a focus on "sender", cached with `cached`, in Notepad's
/// document window, every call it makes scripted, the further reads
/// its cached values ask scripted by `more`, its own keyboard focus
/// read when `reads_focus`.
fn focus_checked(
    cached: PropertyReads,
    more: impl FnOnce(&mut crate::scripted::Script),
    reads_focus: bool,
) -> FoundEvent<ObjectId> {
    focus_checked_with(cached, more, reads_focus, (&Names::new(), BTreeMap::new()))
}

/// [`focus_checked`] with the kept elements `kept` lent, and the
/// application's probes `probes` of the last half second, the probe of
/// window 31 among them standing in for the provider's read.
fn focus_checked_with(
    cached: PropertyReads,
    more: impl FnOnce(&mut crate::scripted::Script),
    reads_focus: bool,
    (kept, probes): (
        &Names<ObjectId>,
        BTreeMap<verbatim_model::WindowHandle, Probe>,
    ),
) -> FoundEvent<ObjectId> {
    let mut script = scripted();
    let world = script.world();
    in_notepad(world, "RichEditD2DPT", Pid::of::<8120>());
    world.now(Time(0));
    // Its class does not decide its interface: its provider is asked,
    // unless a probe of its window stands.
    if !probes.contains_key(&WindowHandle::of::<31>()) {
        world.provider(
            WindowHandle::of::<31>(),
            Ok::<_, CallError>(verbatim_window_facts::answers::AskedProvider::Provider),
        );
    }
    if reads_focus {
        has_the_focus(world);
    }
    more(world);
    let mut check = event(DesktopSaid::Focus);
    check.about.cached = Cached::new(cached).unwrap();
    check.probes = probes;
    let found = check.run(&mut script, kept, &MayBlock);
    assert!(script.world().done(), "{script:?}");
    in_its_window(found)
}

/// The check of a focus on Notepad's document in its own window: the
/// window's facts are read, the element is placed in it, and its own
/// keyboard focus is read, as NVDA's focus handler does.
#[test]
fn a_focus_in_its_window_is_placed_with_its_keyboard_focus() {
    let found = focus_checked(PropertyReads::default(), |_| {}, true);
    assert_eq!(found.element.window().window.handle.get(), 31);
    assert_eq!(found.keyboard_focus, Some(Ok(true)));
    assert!(found.probe.is_some(), "{:?}", found.probe);
}

/// A window that ends before its facts are read leaves the event in no window, and
/// nothing more is asked of its element.
#[test]
fn a_window_that_ends_before_its_facts_are_read_is_no_window() {
    let mut script = scripted();
    let world = script.world();
    world.caches("sender", uia::NATIVE_WINDOW, &Value::I4(31));
    world.window(WindowHandle::of::<31>(), None);
    let found = event(DesktopSaid::Focus).run(&mut script, &Names::new(), &MayBlock);
    assert!(script.world().done(), "{script:?}");
    let CheckedEvent::InNoWindow(unplaced) = found else {
        panic!("{found:?}");
    };
    assert_eq!(unplaced.why, NoWindow::InNone);
}

/// What a check found is read back from a recording as it was written, each kind of it.
#[test]
fn what_a_check_found_reads_back_as_it_was_written() {
    use crate::saved::{restore, saving};
    use serde::{Deserialize, Serialize};
    use verbatim_rule_types::ModuleName;
    let element = || UnopenedElement::of::<Apis>(el("sender"));
    let found = focus_checked(PropertyReads::default(), |_| {}, true);
    let unplaced = super::UnplacedEvent {
        rules: found.rules,
        about: found.about.clone(),
        runtime_id: found.runtime_id.clone(),
        element: element(),
        why: NoWindow::Unread(NoAnswer::Gone),
    };
    let refused = CheckedEvent::Refused {
        trace: found.about.trace,
        by: super::RefusedBy {
            module: ModuleName::new("Test").unwrap(),
            rule: serde_json::from_value(serde_json::json!("a")).unwrap(),
        },
        element: element(),
    };
    for checked in [found.into(), CheckedEvent::InNoWindow(unplaced), refused] {
        let save = |checked: &CheckedEvent<ObjectId>| saving(|to| checked.serialize(to)).unwrap();
        let saved = save(&checked);
        let read = restore::<ObjectId, _>(&saved, |_| {}, |from| CheckedEvent::deserialize(from));
        assert_eq!(save(&read.unwrap()), saved);
    }
}

/// The place made from a window's facts is the one that [`place`] reads of it: of a
/// console window, whose server and owner are two, and of the desktop, which no
/// program serves.
///
/// [`place`]: crate::node::place
#[test]
fn a_checked_element_is_placed_where_a_read_of_its_window_places_it() {
    use verbatim_model::window::ServingProcess;
    use verbatim_protocol::peer::{AppName, ProcessKey, ProcessRun, Program, ServedBy};
    let (window, desktop) = (WindowHandle::of::<31>(), WindowHandle::of::<10>());
    let (client, host) = (Pid::of::<9000>(), Pid::of::<9001>());
    let run = |pid| ProcessKey::Run(ProcessRun { pid, created: 1 });
    for (at, serves) in [
        (desktop, ServedBy::Process(run(host))),
        (window, ServedBy::Plain),
    ] {
        let of_world = |checks| {
            let mut script = scripted();
            let world = script.world();
            world.caches("sender", uia::NATIVE_WINDOW, &Value::I4(31));
            let console = WindowNow {
                raw: raw_window("ConsoleWindowClass"),
                program: client,
                process: ServingProcess::Process(host),
                ..crate::scripted::window_now()
            };
            world.window(window, Some(console));
            world.ancestor(window, Ancestor::Root, Some(window));
            world.ancestor(window, Ancestor::RootOwner, Some(window));
            world.desktop(Some(at));
            if checks {
                world.ancestor(window, Ancestor::Parent, None);
                world.foreground(None);
                world.foreground_thread(None);
            }
            for (pid, name) in [(client, "client"), (host, "host")] {
                let key = run(pid);
                let name = AppName::of(name);
                world.program(pid, Some(Program { key, name }));
            }
            script
        };
        let check = event(notification());
        let found = check.run(&mut of_world(true), &Names::new(), &MayBlock);
        let (lent, ..) = in_its_window(found).element.into_kept();
        let (read, _) = crate::node::place(&mut of_world(false), window).expect("a place");
        assert_eq!(format!("{:?}", lent.window().window()), format!("{read:?}"));
        assert_eq!(format!("{:?}", read.process), format!("{serves:?}"));
    }
}

/// A focused item of a list view, as the task switcher's are, costs no call
/// of its parent, which this world would refuse: Core has the parent from the
/// focus's ancestry.
#[test]
fn a_list_view_items_focus_asks_nothing_of_its_parent() {
    use verbatim_model::Role;
    use verbatim_model::property::{PropertyId, PropertyValue};
    use verbatim_protocol::peer::PropertyRead;
    let cached = PropertyReads(vec![
        PropertyRead {
            id: PropertyId::Role,
            value: Ok(Some(PropertyValue::Role(Role::ListItem))),
        },
        PropertyRead {
            id: PropertyId::ClassName,
            value: Ok(Some(PropertyValue::Text("ListViewItem".to_owned()))),
        },
    ]);
    let found = focus_checked(cached, |_| {}, true);
    assert_eq!(found.keyboard_focus, Some(Ok(true)));
}

/// An unnamed Office menu item with no item before it is NVDA's
/// placeholder, whose focus is allowed with no read of its own keyboard
/// focus; with an item before it, its keyboard focus is read.
#[test]
fn an_office_menu_placeholders_focus_reads_no_keyboard_focus() {
    use verbatim_model::Role;
    use verbatim_model::property::{PropertyId, PropertyValue};
    use verbatim_protocol::peer::PropertyRead;
    let cached = |name: Result<Option<PropertyValue>, AppFailure>| {
        PropertyReads(vec![
            PropertyRead {
                id: PropertyId::Name,
                value: name,
            },
            PropertyRead {
                id: PropertyId::Role,
                value: Ok(Some(PropertyValue::Role(Role::MenuItem))),
            },
            PropertyRead {
                id: PropertyId::ClassName,
                value: Ok(Some(PropertyValue::Text("NetUITWMenuItem".to_owned()))),
            },
        ])
    };
    let named = |name: &str| Ok(Some(PropertyValue::Text(name.to_owned())));
    // An empty name is no name, and one that could not be read none either.
    let unnamed = [Ok(None), named(""), Err(AppFailure::TimedOut)];
    let cases = unnamed.into_iter().flat_map(|name| {
        [
            (name.clone(), Some(None), None),
            (name, Some(Some(el("before"))), Some(Ok(true))),
        ]
    });
    let cases = cases.chain([(named("Save"), None, Some(Ok(true)))]);
    for (name, before, focus) in cases {
        let found = focus_checked(
            cached(name.clone()),
            |world| {
                if let Some(before) = before {
                    world.walk(
                        el("sender"),
                        TreeStep::Previous,
                        &Condition::Raw,
                        &[],
                        Ok::<_, CallError>(before),
                    );
                }
            },
            focus.is_some(),
        );
        assert_eq!(found.keyboard_focus, focus, "{name:?} {before:?}");
    }
}

/// A keyboard focus read that answers no Boolean is unreadable; one that
/// failed keeps its kind; a refusal is a defect. Each is logged once.
#[test]
fn a_keyboard_focus_read_with_no_answer_says_why() {
    let debug = vec![LineKind::DebugWarning];
    let cases = [
        (Ok(Value::Bool(true)), Ok(true), Vec::new()),
        (
            Ok(Value::I4(1)),
            Err(NoAnswer::Failed(AppFailure::Unreadable)),
            debug.clone(),
        ),
        (
            Err(CallError::Failed(AppFailure::TimedOut)),
            Err(NoAnswer::Failed(AppFailure::TimedOut)),
            debug,
        ),
        (
            Err(CallError::Gone(GoneBy::Check)),
            Err(NoAnswer::Gone),
            Vec::new(),
        ),
        (
            Err(CallError::Refused),
            Err(NoAnswer::Defect),
            vec![LineKind::Defect],
        ),
    ];
    for (answer, expected, expected_lines) in cases {
        let mut script = scripted();
        let focus = uia::HAS_KEYBOARD_FOCUS;
        if answer == Err(CallError::Refused) {
            // The read is the only counted call.
            script.world().refuse_from(0);
        } else {
            script
                .world()
                .current(el("sender"), focus, Access::DefaultIfLacking, answer);
        }
        let (focused, lines) = logged(|| has_focus(&mut script, &el("sender")));
        assert_eq!(focused, expected);
        assert_eq!(kinds(&lines), expected_lines, "{expected:?}");
        assert!(script.world().done(), "{script:?}");
    }
}

/// A probe of the event's window begun within the last half second
/// stands, as NVDA's `isUIAWindow` keeps its answers, so the window's
/// provider is not asked again.
#[test]
fn a_standing_probe_of_the_events_window_is_not_made_again() {
    let window = verbatim_model::WindowHandle::of::<31>();
    let standing = Probe {
        window,
        thread: verbatim_model::ThreadId::new(8124).expect("a thread"),
        answer: ProviderAnswer::NoProvider,
        began_us: 0,
    };
    let found = focus_checked_with(
        PropertyReads::default(),
        |_| {},
        true,
        (&Names::new(), BTreeMap::from([(window, standing)])),
    );
    assert_eq!(found.probe, Some(standing));
}

/// A probe older than half a second does not stand: the provider is asked
/// again, and its new answer is what the check tells.
#[test]
fn a_probe_older_than_half_a_second_is_made_again() {
    let window = WindowHandle::of::<31>();
    let old = Probe {
        window,
        thread: ThreadId::new(8124).expect("a thread"),
        answer: ProviderAnswer::NoProvider,
        began_us: 0,
    };
    let probed_at = |now, asked: bool| {
        let mut script = scripted();
        let world = script.world();
        in_notepad(world, "RichEditD2DPT", Pid::of::<8120>());
        world.now(Time(now));
        if asked {
            let provider = verbatim_window_facts::answers::AskedProvider::Provider;
            world.provider(window, Ok::<_, CallError>(provider));
        }
        has_the_focus(world);
        let mut check = event(DesktopSaid::Focus);
        check.probes = BTreeMap::from([(window, old)]);
        let found = check.run(&mut script, &Names::new(), &MayBlock);
        assert!(script.world().done(), "{script:?}");
        in_its_window(found)
            .probe
            .map(|probe| (probe.answer, probe.began_us))
    };
    let made = (ProviderAnswer::Provider, 500_001);
    assert_eq!(probed_at(500_000, false), Some((old.answer, 0)));
    assert_eq!(probed_at(500_001, true), Some(made));
}

/// An application that changes its window while it answers the probe has its event
/// judged by the window as it is after the probe, though no kept element was asked.
#[test]
fn a_window_changed_during_its_probe_is_judged_as_it_is_after_it() {
    let window = WindowHandle::of::<31>();
    let changed = |world: &mut crate::scripted::Script| {
        let mut now = crate::scripted::window_now();
        now.raw.control_id = 2;
        world.window(window, Some(now));
    };
    let found = focus_checked(PropertyReads::default(), changed, true);
    assert_eq!(found.element.window().window.raw.control_id, 2);
}

/// A menu's opening reads the element's keyboard focus as a focus does, and a
/// window's opening does not; both probe its window. An active text position's
/// change does neither, as NVDA's handler does not.
#[test]
fn what_a_check_asks_is_by_its_kind() {
    for (said, probes, reads_focus) in [
        (DesktopEvent::MenuOpened, true, true),
        (DesktopEvent::WindowOpened, true, false),
        (DesktopEvent::ActiveTextPosition, false, false),
    ] {
        let mut script = scripted();
        let world = script.world();
        in_notepad(world, "RichEditD2DPT", Pid::of::<8120>());
        if probes {
            world.now(Time(0));
            let provider = verbatim_window_facts::answers::AskedProvider::Provider;
            world.provider(WindowHandle::of::<31>(), Ok::<_, CallError>(provider));
        }
        if reads_focus {
            has_the_focus(world);
        }
        let check = event(DesktopSaid::Uia(said.clone()));
        let found = check.run(&mut script, &Names::new(), &MayBlock);
        assert!(script.world().done(), "{said:?}: {script:?}");
        let found = in_its_window(found);
        assert_eq!(found.probe.is_some(), probes, "{said:?}");
        let focused = reads_focus.then_some(Ok(true));
        assert_eq!(found.keyboard_focus, focused, "{said:?}");
    }
}

/// A focus's check reads whether each kept element with its runtime id
/// still has the keyboard focus, each answered by its id. The application was asked
/// then, so the window is read anew for its facts, not taken as it was after the probe.
#[test]
fn a_focus_check_reads_each_kept_elements_keyboard_focus() {
    use verbatim_model::{ThreadId, WindowHandle};
    use verbatim_protocol::peer::{Id, Keeper, NodeWindow, ProgramOf, ServedBy};
    let window = NodeWindow {
        handle: WindowHandle::of::<31>(),
        top_level: WindowHandle::of::<30>(),
        root_owner: WindowHandle::of::<30>(),
        process: ServedBy::Unreadable,
        program: ProgramOf::Unreadable,
        thread: ThreadId::new(8124).expect("a thread"),
    };
    let (gone, focused) = (Id::mint(Keeper::Root, 1), Id::mint(Keeper::Root, 2));
    let lent = |name| {
        crate::arena::Lent::of_kept(
            UnopenedElement::of::<Apis>(el(name)),
            &crate::arena::ReadIn::of_test(window.clone()),
        )
    };
    let kept = Names::from([(gone, lent("gone")), (focused, lent("kept"))]);
    let found = focus_checked_with(
        PropertyReads::default(),
        |world| {
            world.current(
                el("gone"),
                uia::HAS_KEYBOARD_FOCUS,
                Access::DefaultIfLacking,
                Err(CallError::Gone(GoneBy::Check)),
            );
            world.current(
                el("kept"),
                uia::HAS_KEYBOARD_FOCUS,
                Access::DefaultIfLacking,
                Ok(Value::Bool(false)),
            );
            // As it is after the probe, and once the kept elements were asked.
            for control_id in [1, 2] {
                let mut now = crate::scripted::window_now();
                now.raw.control_id = control_id;
                world.window(WindowHandle::of::<31>(), Some(now));
            }
        },
        true,
        (&kept, BTreeMap::new()),
    );
    assert_eq!(found.element.window().window.raw.control_id, 2);
    assert_eq!(
        found.kept,
        [(gone, Err(NoAnswer::Gone)), (focused, Ok(false))]
    );
    assert_eq!(found.keyboard_focus, Some(Ok(true)));
}

/// A focus's check makes the same calls with rules as with none, though those of one
/// program are among them: the program's name came with the event, or is what
/// the check reads to place the element. The refusals ask for a window's class, its
/// parent's and its program, but none is possible, by the event's kind or by what it
/// brought. Only a window of Explorer, for whose rule it is asked, has its top-level
/// window read as well; and a window that a rule says how to read has no probe, so it
/// is compared with that rule alone.
///
/// The class is worked out once, so the window's reads are the judging's, the
/// probe's and the acceptance's, from which the element is placed.
#[test]
fn a_focus_is_checked_with_no_call_for_the_rules() {
    use crate::scripted::rules::{FOR_EVERY_PROGRAM, listener_rules_of};
    use verbatim_protocol::peer::{AppName, ProcessKey, ProcessRun, Program};
    use verbatim_window_facts::answers::AskedProvider;

    const OF_ANOTHER: &str = r#"
applications = ["explorer"]
[[window-rules]]
id = "taskbar"
[window-rules.match]
top-level-window-class = "Shell_TrayWnd"
[window-rules.action]
read-with = "uia"
"#;
    const REFUSALS: &str = r#"
applications = ["explorer", "notepad"]
[[event-rules]]
id = "of another kind"
backend = "uia"
[event-rules.match]
kind = "notification"
parent-window-class = "Notepad"
[event-rules.action]
event = "refuse"
[[event-rules]]
id = "of another element"
backend = "uia"
[event-rules.match]
kind = "focus"
uia-class-name = "Pear"
parent-window-class = "Notepad"
[event-rules.action]
event = "refuse"
"#;
    let own = Pid::of::<8120>();
    // The event's own program, whose name came with it, or another's window.
    let calls =
        |modules: &[&str], class: &str, provider: Option<AskedProvider>, named: Option<&str>| {
            let program = if named.is_some() {
                Pid::of::<9000>()
            } else {
                own
            };
            let mut script = scripted();
            let world = script.world();
            in_notepad(world, class, program);
            if let Some(name) = named {
                let run = ProcessRun {
                    pid: program,
                    created: 1,
                };
                let read = Program {
                    key: ProcessKey::Run(run),
                    name: AppName::of(name),
                };
                world.program(program, Some(read));
            }
            if let Some(provider) = provider {
                world.now(Time(0));
                world.provider(WindowHandle::of::<31>(), Ok::<_, CallError>(provider));
            }
            has_the_focus(world);
            let mut check = event(DesktopSaid::Focus);
            check.rules = listener_rules_of(modules);
            let found = check.run(&mut script, &Names::new(), &MayBlock);
            let probe = in_its_window(found).probe;
            assert_eq!(probe.is_some(), provider.is_some(), "{class}");
            let world = script.world();
            (
                world.made().to_vec(),
                world.whole_reads(WindowHandle::of::<31>()),
            )
        };
    let uia = Some(AskedProvider::Provider);
    let none = Some(AskedProvider::NoProvider);
    let every = [FOR_EVERY_PROGRAM, OF_ANOTHER, REFUSALS];
    let on_window: &[&str] = &[FOR_EVERY_PROGRAM];
    for (class, provider, named, without) in [
        ("Fruit", none, None, &[][..]),
        ("Fruit", none, Some("notepad"), &[]),
        ("TEdit", None, None, on_window),
        ("RichEditD2DPT", uia, None, &[]),
    ] {
        let (made, whole_reads) = calls(&every, class, provider, named);
        let (without, _) = calls(without, class, provider, named);
        assert_eq!(made, without, "{class} {named:?}");
        // One for the judging and one after a probe, the last of them the acceptance's
        // too.
        let expected = 1 + usize::from(provider.is_some());
        assert_eq!(whole_reads, expected, "{class} {named:?}: {made:?}");
    }
    let (mut made, _) = calls(&every, "Fruit", none, Some("explorer"));
    for call in calls(&[], "Fruit", none, Some("explorer")).0 {
        let at = made.iter().position(|each| *each == call);
        made.remove(at.unwrap_or_else(|| panic!("{call} is not made")));
    }
    // One read of the top-level window, once it is found.
    let of_top = |call: &String| call.ends_with(",30]") || call.ends_with(",31,\"root\"]");
    assert!(made.iter().all(of_top), "{made:?}");
    let once: BTreeSet<_> = made.iter().collect();
    assert!(!once.is_empty() && once.len() == made.len(), "{made:?}");
}

/// What a notification of the element "sender" brings.
struct Notified<'a> {
    /// The name of the program whose process sent it, where that was read.
    program: Option<&'a str>,
    automation_id: &'a str,
    class_name: &'a str,
}

/// Where the element is.
#[derive(Clone, Copy)]
enum In {
    /// The check is over before it asks.
    NotAsked,
    /// No window.
    NoWindow,
    /// A window of this class, of a program of this name.
    Window(&'static str, &'static str),
    /// The same, in a parent of this class and the same program.
    Inside(&'static str, &'static str, &'static str),
    /// The same as `Window`, where the check goes on to place the element, as no rule
    /// refuses the event.
    Placed(&'static str, &'static str),
}

/// Whether the check refuses the notification, by the modules `rules`, making
/// just the calls that `within` answers.
fn refused(rules: &[&str], brought: &Notified<'_>, within: In) -> bool {
    refused_by(rules, brought, within).is_some()
}

/// The same, with the one line that names the rule, which a refusal alone logs.
fn refused_by(rules: &[&str], brought: &Notified<'_>, within: In) -> Option<String> {
    use crate::scripted::rules::listener_rules_of;
    use verbatim_model::property::{PropertyId, PropertyValue};
    use verbatim_protocol::peer::{AppName, ProcessKey, ProcessRun, Program, PropertyRead};
    let mut script = scripted();
    let world = script.world();
    match within {
        In::NotAsked => {}
        In::NoWindow => {
            world.caches("sender", uia::NATIVE_WINDOW, &Value::Absent);
            let windowed = Condition::Not(Box::new(Condition::Property(
                uia::NATIVE_WINDOW,
                verbatim_windows_calls::api::uia::ConditionValue::I4(0),
            )));
            let read = [uia::NATIVE_WINDOW];
            world.walk(
                el("sender"),
                TreeStep::Normalize,
                &windowed,
                &read,
                Ok(None),
            );
        }
        In::Window(class, program) | In::Placed(class, program) | In::Inside(class, program, _) => {
            world.caches("sender", uia::NATIVE_WINDOW, &Value::I4(31));
            let pid = Pid::of::<9000>();
            let now = WindowNow {
                raw: raw_window(class),
                program: pid,
                ..crate::scripted::window_now()
            };
            world.window(WindowHandle::of::<31>(), Some(now));
            let key = ProcessKey::Run(ProcessRun { pid, created: 1 });
            let name = AppName::of(program);
            world.program(pid, Some(Program { key, name }));
            let (window, above) = (WindowHandle::of::<31>(), WindowHandle::of::<30>());
            if let In::Inside(_, _, parent) = within {
                let parent = WindowNow {
                    raw: raw_window(parent),
                    program: pid,
                    ..crate::scripted::window_now()
                };
                world.ancestor(window, Ancestor::Parent, Some(above));
                world.window(above, Some(parent));
            }
            if matches!(within, In::Placed(..)) {
                world.ancestor(window, Ancestor::Root, Some(window));
                world.ancestor(window, Ancestor::RootOwner, Some(window));
                world.ancestor(window, Ancestor::Parent, None);
                world.desktop(None);
                world.foreground(Some(window));
                world.foreground_thread(None);
            }
        }
    }
    let read = |id, text: &str| PropertyRead {
        id,
        value: Ok(Some(PropertyValue::Text(text.to_owned()))),
    };
    let cached = PropertyReads(vec![
        read(PropertyId::AutomationId, brought.automation_id),
        read(PropertyId::ClassName, brought.class_name),
    ]);
    let process = Pid::of::<8120>();
    let program = brought.program.map(|name| Program {
        key: ProcessKey::Run(ProcessRun {
            pid: process,
            created: 1,
        }),
        name: AppName::of(name),
    });
    let mut check = event(notification());
    check.rules = listener_rules_of(rules);
    check.about.program = program;
    check.about.cached = Cached::new(cached).unwrap();
    let (found, log) = logged(|| check.run(&mut script, &Names::new(), &MayBlock));
    assert!(script.world().done(), "{script:?}");
    let mut lines = log
        .iter()
        .filter(|line| line.message.starts_with("a rule refuses"));
    let line = lines.next().map(|line| format!("{line:?}"));
    assert_eq!(lines.next(), None);
    let by = match found {
        CheckedEvent::Refused { by, .. } => Some(by.rule),
        CheckedEvent::InNoWindow(_) | CheckedEvent::Found(_) => None,
    };
    let of_line = |by: &RuleId| {
        let line = line.as_ref();
        line.is_some_and(|line| line.contains(&format!("\\\"{}\\\"", by.as_str())))
    };
    assert_eq!(by.is_some(), line.is_some(), "{log:?}");
    assert!(by.as_ref().is_none_or(of_line), "{by:?} {line:?}");
    line
}

/// A refusal by what an event brought alone stops the check before it makes any
/// call; one by the window's class, after the walk to it and the read of its
/// program, whose rules say what class it is seen as.
#[test]
fn a_refused_event_has_no_call_made_that_its_rule_does_not_need() {
    const RULES: &str = r#"
applications = "any"
[[event-rules]]
id = "a"
backend = "uia"
[event-rules.match]
kind = "notification"
uia-class-name = "Pear"
[event-rules.action]
event = "refuse"
[[event-rules]]
id = "b"
backend = "uia"
[event-rules.match]
kind = "notification"
automation-id = "Text"
window-class = "Basket"
[event-rules.action]
event = "refuse"
"#;
    let pear = Notified {
        program: None,
        automation_id: "",
        class_name: "Pear",
    };
    let by = refused_by(&[RULES], &pear, In::NotAsked).expect("refused");
    for part in [
        "\\\"a\\\"",
        "UiaNotification",
        "Pear",
        "(\"class\", \"None\")",
    ] {
        assert!(by.contains(part), "{part} in {by}");
    }
    let text = Notified {
        program: None,
        automation_id: "Text",
        class_name: "Plum",
    };
    let by = refused_by(&[RULES], &text, In::Window("Basket", "notepad")).expect("refused");
    for part in ["\\\"b\\\"", "Text", "WindowHandle(31)", "Basket"] {
        assert!(by.contains(part), "{part} in {by}");
    }
}

/// A refusal of one program's waits for the window, whose program is judged,
/// and not the program of the process that sent the event, which only an event
/// in no window is judged by.
#[test]
fn a_refusal_for_one_program_leaves_the_events_of_another() {
    const RULES: &str = r#"
applications = ["word"]
[[event-rules]]
id = "a"
backend = "uia"
[event-rules.match]
kind = "notification"
uia-class-name = "Pear"
[event-rules.action]
event = "refuse"
"#;
    let pear = Notified {
        program: None,
        automation_id: "",
        class_name: "Pear",
    };
    let of_words = Notified {
        program: Some("word"),
        ..pear
    };
    let refused = |brought, within| refused(&[RULES], brought, within);
    assert!(refused(&pear, In::Window("Basket", "word")));
    assert!(!refused(&of_words, In::Placed("Basket", "notepad")));
    assert!(refused(&of_words, In::NoWindow));
    assert!(!refused(&pear, In::NoWindow), "its program is not known");
}

/// A refusal for every program sees the windows about the event's as the rules
/// for the program that owns them do, its renames among them.
#[test]
fn a_refusal_sees_a_parent_by_the_renames_of_its_program() {
    const RENAME: &str = r#"
applications = ["notepad"]
[[window-rules]]
id = "bar"
[window-rules.match]
raw-window-class = "TBar"
[window-rules.action]
read-class-as = "Bar"
"#;
    const REFUSAL: &str = r#"
applications = "any"
[[event-rules]]
id = "a"
backend = "uia"
[event-rules.match]
kind = "notification"
parent-window-class = "Bar"
[event-rules.action]
event = "refuse"
"#;
    let brought = Notified {
        program: None,
        automation_id: "",
        class_name: "",
    };
    let within = In::Inside("Basket", "notepad", "TBar");
    assert!(refused(&[RENAME, REFUSAL], &brought, within));
}

/// The name told with an event's program is the one read of the run that is told:
/// none for one that had ended, nor another run's of its id.
#[test]
fn an_event_is_told_of_its_program_by_that_runs_name_alone() {
    use verbatim_protocol::peer::{AppName, ProcessKey, ProcessRun, Program};
    let pid = Pid::of::<40>();
    let named = |created, name| Program {
        key: ProcessKey::Run(ProcessRun { pid, created }),
        name,
    };
    let (key, read) = (named(1, AppName::NotRead).key, AppName::of("notepad"));
    for (program, name) in [
        (Some(named(1, read.clone())), read.clone()),
        (Some(named(2, read)), AppName::NotRead),
        (None, AppName::NotRead),
    ] {
        let about = About {
            said: DesktopSaid::Focus,
            process: pid,
            program,
            at: Time(0),
            hung: None,
            cached: Cached::default(),
            trace: verbatim_protocol::peer::fixtures::TRACE,
        };
        assert_eq!(about.told_program(key), named(1, name));
    }
}

/// An event in no window has no class and no parent, and is refused only by a
/// rule that says so or asks neither.
#[test]
fn an_event_in_no_window_is_refused_by_what_it_brought() {
    let rules = |window: &str| {
        format!(
            r#"
applications = "any"
[[event-rules]]
id = "a"
backend = "uia"
[event-rules.match]
kind = "notification"
automation-id = "Text"
{window}
[event-rules.action]
event = "refuse"
"#
        )
    };
    let text = Notified {
        program: None,
        automation_id: "Text",
        class_name: "",
    };
    for (window, is) in [
        ("window-class = \"Basket\"", false),
        ("not.window-class = \"Basket\"", true),
        ("parent-window-class.missing = true", true),
        ("not.parent-window-class.missing = true", false),
    ] {
        assert_eq!(
            refused(&[&rules(window)], &text, In::NoWindow),
            is,
            "{window}"
        );
    }
}
