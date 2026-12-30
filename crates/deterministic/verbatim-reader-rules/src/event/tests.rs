//! The check's tests: what each reads, and what it tells when a read fails.

use std::collections::{BTreeMap, BTreeSet};
use verbatim_protocol::peer::fixtures::raw_window;

use verbatim_log::LineKind;
use verbatim_model::class::Class;
use verbatim_model::objects::{Probe, ProviderAnswer};
use verbatim_model::window::ServingProcess;
use verbatim_model::{Pid, ThreadId, WindowHandle};
use verbatim_protocol::peer::{AppFailure, Cached, NoAnswer, PropertyReads, Time, UiaEvent};
use verbatim_test_log::{kinds, logged};
use verbatim_windows_calls::api::uia::TreeStep;
use verbatim_windows_calls::object::ObjectId;

use super::check::has_focus;
use super::{About, CheckedEvent, EventCheck, Said, acceptance};
use crate::arena::Names;
use crate::platform::{
    Access, Ancestor, CallError, Condition, GoneBy, PlainRead, ThreadWindows, UnopenedElement,
    Value, WindowNow, Windows,
};
use crate::scripted::{Apis, MayBlock, el, scripted};
use crate::values::uia;

/// The check of a focus on "sender", which is no window, whose walk up
/// to its nearest window answers `walk`; of a notification when
/// `notification`.
fn checked(
    notification: bool,
    walk: Result<Option<ObjectId>, CallError>,
) -> CheckedEvent<ObjectId> {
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
        Said::Uia(UiaEvent::Notification {
            kind: verbatim_model::NotificationKind::Other,
            processing: verbatim_model::NotificationProcessing::All,
            text: String::new(),
            activity: String::new(),
        })
    } else {
        Said::Focus
    };
    let check = EventCheck {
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
    };
    let found = check.run(&mut script, &Names::new(), &MayBlock);
    assert!(script.world().done(), "{script:?}");
    found
}

/// A walk to the event's window that failed is sent with why, logged
/// once where the check takes it: a failure as handled, and a refusal,
/// which an event's check never meets, as a defect. A notification's is
/// no window, as NVDA's handler takes it, logged the same.
#[test]
fn a_failed_walk_to_the_events_window_is_sent_with_why() {
    let timed_out = || Err(CallError::Failed(AppFailure::TimedOut));
    let (found, lines) = logged(|| checked(false, timed_out()));
    assert_eq!(format!("{:?}", found.window), "Err(Failed(TimedOut))");
    assert_eq!(kinds(&lines), [LineKind::DebugWarning]);
    let (found, lines) = logged(|| checked(false, Err(CallError::Refused)));
    assert_eq!(format!("{:?}", found.window), "Err(Defect)");
    assert_eq!(kinds(&lines), [LineKind::Defect]);
    let (found, lines) = logged(|| checked(true, timed_out()));
    assert_eq!(format!("{:?}", found.window), "Ok(None)");
    assert_eq!(kinds(&lines), [LineKind::DebugWarning]);
    let (found, lines) = logged(|| checked(false, Ok(None)));
    assert_eq!(format!("{:?}", found.window), "Ok(None)");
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
) -> CheckedEvent<ObjectId> {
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
) -> CheckedEvent<ObjectId> {
    use crate::platform::{Ancestor, WindowNow};
    use crate::scripted::window_now;
    use verbatim_model::WindowHandle;
    let facts = |class: &str| WindowNow {
        raw: raw_window(class),
        ..window_now()
    };
    let mut script = scripted();
    let world = script.world();
    world.caches("sender", uia::NATIVE_WINDOW, &Value::I4(31));
    world.window(WindowHandle::of::<31>(), Some(facts("RichEditD2DPT")));
    world.window(WindowHandle::of::<30>(), Some(facts("Notepad")));
    world.ancestor(
        WindowHandle::of::<31>(),
        Ancestor::Root,
        Some(WindowHandle::of::<30>()),
    );
    world.ancestor(
        WindowHandle::of::<31>(),
        Ancestor::RootOwner,
        Some(WindowHandle::of::<30>()),
    );
    world.ancestor(
        WindowHandle::of::<31>(),
        Ancestor::Parent,
        Some(WindowHandle::of::<30>()),
    );
    world.desktop(Some(WindowHandle::of::<10>()));
    world.foreground(Some(WindowHandle::of::<30>()));
    world.foreground_thread(None);
    world.ancestor(
        WindowHandle::of::<30>(),
        Ancestor::RootOwner,
        Some(WindowHandle::of::<30>()),
    );
    world.now(Time(0));
    // Its class does not decide its interface: its provider is asked,
    // unless a probe of its window stands.
    if !probes.contains_key(&WindowHandle::of::<31>()) {
        world.provider(
            WindowHandle::of::<31>(),
            Ok::<_, CallError>(verbatim_model::objects::ProviderAnswer::Provider),
        );
    }
    if reads_focus {
        world.current(
            el("sender"),
            uia::HAS_KEYBOARD_FOCUS,
            Access::DefaultIfLacking,
            Ok(Value::Bool(true)),
        );
    }
    more(world);
    let check = EventCheck {
        rules: crate::scripted::rules::listener_rules(),
        about: About {
            said: Said::Focus,
            process: Pid::of::<8120>(),
            program: None,
            at: Time(0),
            hung: None,
            cached: Cached::new(cached).unwrap(),
            trace: verbatim_protocol::peer::fixtures::TRACE,
        },
        element: UnopenedElement::of::<Apis>(el("sender")),
        runtime_id: verbatim_protocol::peer::fixtures::element_key(&[42, 1]),
        probes,
    };
    let found = check.run(&mut script, kept, &MayBlock);
    assert!(script.world().done(), "{script:?}");
    found
}

/// The check of a focus on Notepad's document in its own window: the
/// window's facts are read, the element is placed in it, and its own
/// keyboard focus is read, as NVDA's focus handler does.
#[test]
fn a_focus_in_its_window_is_placed_with_its_keyboard_focus() {
    let found = focus_checked(PropertyReads::default(), |_| {}, true);
    assert!(
        matches!(found.element, super::CheckedElement::Placed(_)),
        "{:?}",
        found.element
    );
    assert_eq!(found.keyboard_focus, Some(Ok(true)));
    assert!(matches!(found.window, Ok(Some(_))), "{:?}", found.window);
    assert!(found.probe.is_some(), "{:?}", found.probe);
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

/// A focus's check reads whether each kept element with its runtime id
/// still has the keyboard focus, each answered by its id.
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
    let lent =
        |name| crate::arena::Lent::new(UnopenedElement::of::<Apis>(el(name)), window.clone());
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
        },
        true,
        (&kept, BTreeMap::new()),
    );
    assert_eq!(
        found.kept,
        [(gone, Err(NoAnswer::Gone)), (focused, Ok(false))]
    );
    assert_eq!(found.keyboard_focus, Some(Ok(true)));
}

/// Windows whose answers change with every read, which counts the reads of
/// each window: `child`, a child of `top`, its own root owner and in front.
struct Changing {
    reads: BTreeMap<WindowHandle, usize>,
}

const TOP: WindowHandle = WindowHandle::of::<0x10>();
const CHILD: WindowHandle = WindowHandle::of::<0x20>();

impl Windows for Changing {
    type Miss = std::convert::Infallible;

    fn window(&mut self, window: WindowHandle) -> Result<Option<WindowNow>, Self::Miss> {
        let read = self.reads.entry(window).or_default();
        *read += 1;
        Ok(Some(WindowNow {
            raw: raw_window(&format!("read {read}")),
            process: ServingProcess::Process(Pid::of::<8120>()),
            program: Pid::of::<8120>(),
            thread: ThreadId::new(7).unwrap(),
            visible: true,
            topmost: false,
            style: crate::platform::Style(0),
        }))
    }

    fn ancestor(
        &mut self,
        window: WindowHandle,
        which: Ancestor,
    ) -> Result<Option<WindowHandle>, Self::Miss> {
        Ok(match which {
            Ancestor::Parent => (window == CHILD).then_some(TOP),
            Ancestor::Root | Ancestor::RootOwner => Some(TOP),
        })
    }

    fn desktop(&mut self) -> Result<Option<WindowHandle>, Self::Miss> {
        Ok(None)
    }

    fn foreground(&mut self) -> Result<Option<WindowHandle>, Self::Miss> {
        Ok(Some(TOP))
    }

    fn foreground_thread(&mut self) -> Result<Option<ThreadWindows>, Self::Miss> {
        Ok(None)
    }

    fn plain(&mut self, _: WindowHandle) -> Result<PlainRead, Self::Miss> {
        panic!("an acceptance reads no plain window")
    }
}

/// One acceptance reads each window once, so every place a window has in it
/// is of one moment: a top-level window in front, and a child of one.
#[test]
fn an_acceptance_reads_each_window_once() {
    for window in [TOP, CHILD] {
        let mut windows = Changing {
            reads: BTreeMap::new(),
        };
        let Ok(facts) = acceptance(&mut windows, window);
        let facts = facts.expect("a window that exists");
        assert!(
            windows.reads.values().all(|reads| *reads == 1),
            "{:?}",
            windows.reads
        );
        let first = Class::of("read 1");
        let front = facts.foreground.expect("a window in front");
        assert_eq!(
            [
                facts.window.raw.class,
                facts.root.raw.class,
                facts.root_owner.raw.class,
                front.class
            ],
            [first.clone(), first.clone(), first.clone(), first]
        );
    }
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
/// probe's, the acceptance's and the placing's, and its top-level window's the
/// acceptance's. UI Automation is called for the probe and for whether the element has
/// the focus, and a program is read by the four calls of one read.
#[test]
fn a_focus_is_checked_with_no_call_for_the_rules() {
    use crate::platform::{Ancestor, WindowNow};
    use crate::scripted::rules::{FOR_EVERY_PROGRAM, listener_rules_of};
    use crate::scripted::window_now;
    use verbatim_model::WindowHandle;
    use verbatim_model::objects::ProviderAnswer;
    use verbatim_protocol::peer::{AppName, ProcessKey, ProcessRun, Program};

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
        |modules: &[&str], class: &str, provider: Option<ProviderAnswer>, named: Option<&str>| {
            let program = if named.is_some() {
                Pid::of::<9000>()
            } else {
                own
            };
            let (window, top) = (WindowHandle::of::<31>(), WindowHandle::of::<30>());
            let mut script = scripted();
            let world = script.world();
            world.caches("sender", uia::NATIVE_WINDOW, &Value::I4(31));
            for (window, class) in [(window, class), (top, "Notepad")] {
                let facts = WindowNow {
                    raw: raw_window(class),
                    program,
                    ..window_now()
                };
                world.window(window, Some(facts));
                world.ancestor(window, Ancestor::RootOwner, Some(top));
            }
            world.ancestor(window, Ancestor::Root, Some(top));
            world.ancestor(window, Ancestor::Parent, Some(top));
            world.desktop(Some(WindowHandle::of::<10>()));
            world.foreground(Some(top));
            world.foreground_thread(None);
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
                world.provider(window, Ok::<_, CallError>(provider));
            }
            world.current(
                el("sender"),
                uia::HAS_KEYBOARD_FOCUS,
                Access::DefaultIfLacking,
                Ok(Value::Bool(true)),
            );
            let check = EventCheck {
                rules: listener_rules_of(modules),
                about: About {
                    said: Said::Focus,
                    process: own,
                    program: None,
                    at: Time(0),
                    hung: None,
                    cached: Cached::new(PropertyReads::default()).unwrap(),
                    trace: verbatim_protocol::peer::fixtures::TRACE,
                },
                element: UnopenedElement::of::<Apis>(el("sender")),
                runtime_id: verbatim_protocol::peer::fixtures::element_key(&[42, 1]),
                probes: BTreeMap::new(),
            };
            let found = check.run(&mut script, &Names::new(), &MayBlock);
            assert_eq!(found.probe.is_some(), provider.is_some(), "{class}");
            script.world().made().to_vec()
        };
    let uia = Some(ProviderAnswer::Provider);
    let none = Some(ProviderAnswer::NoProvider);
    let count = |made: &[String]| {
        let calls = [
            "windows class_name\",31",
            "windows class_name\",30",
            "uia ",
            "process ",
        ];
        calls.map(|call| {
            let call = format!("[\"{call}");
            made.iter().filter(|each| each.starts_with(&call)).count()
        })
    };
    let every = [FOR_EVERY_PROGRAM, OF_ANOTHER, REFUSALS];
    let on_window: &[&str] = &[FOR_EVERY_PROGRAM];
    for (class, provider, named, without, counts) in [
        ("Fruit", none, None, &[][..], [4, 1, 2, 0]),
        ("Fruit", none, Some("notepad"), &[], [4, 1, 2, 4]),
        ("TEdit", None, None, on_window, [3, 1, 1, 0]),
        ("RichEditD2DPT", uia, None, &[], [4, 1, 2, 0]),
    ] {
        let made = calls(&every, class, provider, named);
        let without = calls(without, class, provider, named);
        assert_eq!(made, without, "{class} {named:?}");
        assert_eq!(count(&made), counts, "{class} {named:?}: {made:?}");
    }
    let mut made = calls(&every, "Fruit", none, Some("explorer"));
    assert_eq!(count(&made), [4, 2, 2, 4], "{made:?}");
    for call in calls(&[], "Fruit", none, Some("explorer")) {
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
    let check = EventCheck {
        rules: listener_rules_of(rules),
        about: About {
            said: Said::Uia(UiaEvent::Notification {
                text: String::new(),
                kind: verbatim_model::NotificationKind::Other,
                processing: verbatim_model::NotificationProcessing::All,
                activity: String::new(),
            }),
            process,
            program,
            at: Time(0),
            hung: None,
            cached: Cached::new(cached).unwrap(),
            trace: verbatim_protocol::peer::fixtures::TRACE,
        },
        element: UnopenedElement::of::<Apis>(el("sender")),
        runtime_id: verbatim_protocol::peer::fixtures::element_key(&[42, 1]),
        probes: BTreeMap::new(),
    };
    let (found, log) = logged(|| check.run(&mut script, &Names::new(), &MayBlock));
    assert!(script.world().done(), "{script:?}");
    let mut lines = log
        .iter()
        .filter(|line| line.message.starts_with("a rule refuses"));
    let line = lines.next().map(|line| format!("{line:?}"));
    assert_eq!(lines.next(), None);
    let is_refused = matches!(found.element, super::CheckedElement::Refused(_));
    assert_eq!(is_refused, line.is_some(), "{log:?}");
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
