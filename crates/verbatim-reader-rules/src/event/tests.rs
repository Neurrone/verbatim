//! The check's tests: what each reads, and what it tells when a read fails.

use std::collections::BTreeMap;

use verbatim_log::LineKind;
use verbatim_model::class::Class;
use verbatim_model::objects::{Probe, ProviderAnswer};
use verbatim_model::window::ServingProcess;
use verbatim_model::{Pid, ThreadId, WindowHandle};
use verbatim_protocol::peer::{AppFailure, Cached, NoAnswer, PropertyReads, Time, UiaEvent};
use verbatim_test_log::{kinds, logged};
use verbatim_windows_calls::api::uia::{TreeStep, UiaPropertyId};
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
        UiaPropertyId(30020),
        verbatim_windows_calls::api::uia::ConditionValue::I4(0),
    )));
    let walk_to = (TreeStep::Normalize, &windowed, &[UiaPropertyId(30020)]);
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
        rules: std::sync::Arc::new(verbatim_protocol::peer::fixtures::rules()),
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
    use verbatim_model::class::Class;
    let facts = |class: &str| WindowNow {
        class: Class::of(class),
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
        rules: std::sync::Arc::new(verbatim_protocol::peer::fixtures::rules()),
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
            class: Class::of(format!("read {read}")),
            process: ServingProcess::Process(Pid::of::<8120>()),
            program: Pid::of::<8120>(),
            thread: ThreadId::new(7).unwrap(),
            visible: true,
            topmost: false,
            style: crate::platform::Style(0),
            control_id: 0,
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
                facts.window.class,
                facts.root.class,
                facts.root_owner.class,
                front.class
            ],
            [first.clone(), first.clone(), first.clone(), first]
        );
    }
}
