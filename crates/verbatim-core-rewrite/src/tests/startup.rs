//! The startup focus job and the return to the user's desktop, each reading
//! the focus as NVDA's `objectWithFocus` (`docs/design/live-focus.md`,
//! sections 6.6 and 6.9).

use std::time::Duration;

use verbatim_model::event_kind::EventKind;
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_model::{Role, WindowHandle};
use verbatim_protocol::peer::batch::{Done, Results, StepOutcome, WalkEnd};
use verbatim_protocol::peer::{Outcome, Payload, ProcessKey, PropertyRead, Tell, Told, fixtures};

use super::drain::{SWITCHED, answers_object, under_top};
use super::{APP, Did, Rig};
use crate::machinery::work::{FocusWindowRead, WorkDone};
use crate::{Input, Peer};

/// The work that reads the window NVDA's `objectWithFocus` starts from.
const READS: &str = "work FocusWindow(Focus)";

/// The application's outpost taken from the pool, asked for the focus
/// alone, and the pool filled again.
const FOCUS_READ: [&str; 4] = ["open 40", "assign 40", "ask 40 Read", "launch Outpost"];

/// The application answers the read of the object with the focus with
/// the object of `ids`, focused, as node `number`: its job then reads that
/// node and its line, answered with no ancestors walked: what Core did then.
#[track_caller]
fn draws(rig: &mut Rig, number: u64, ids: verbatim_model::objects::MsaaIds) -> Did {
    let candidate = vec![Done::Read(super::msaa::candidate(number, ids, true))];
    assert_eq!(
        super::msaa::answers(rig, candidate),
        ["ask 40 Read Ancestors"]
    );
    answers_object(rig, number, ids)
}

/// How long after a return to the user's desktop its job runs: NVDA's 200
/// ms, then the delayed pump that `callLater`'s queued function asks for.
const RETURN: Duration = Duration::from_millis(210);

/// A millisecond short of [`RETURN`].
const SHORT: Duration = Duration::from_millis(209);

/// The shell answers the focus window's work with `read`: what Core did.
#[track_caller]
fn answered(rig: &mut Rig, read: FocusWindowRead) -> Did {
    let number = rig.work.take().expect("the work was begun");
    rig.step(Input::worked(number, Some(WorkDone::FocusWindow(read))))
}

/// The startup job's read of the window, begun, finds it gone: it ends
/// with nothing queued, and the queue is free.
#[track_caller]
pub(super) fn finds_none(rig: &mut Rig) {
    answered(rig, FocusWindowRead::Gone).nothing();
    assert_eq!(rig.decided(), ["no object Gone"]);
}

/// A console window whose host cannot be read gives no object, logged as
/// such, not as a window gone or one no program serves.
#[test]
fn a_console_whose_host_is_unread_gives_no_object() {
    let (mut rig, did) = started();
    assert_eq!(did, [READS]);
    let unread = FocusWindowRead::ConsoleHostUnread(WindowHandle(9));
    answered(&mut rig, unread).nothing();
    assert_eq!(rig.decided(), ["no object ConsoleHostUnread"]);
}

/// The application's window 9, of class `class`, served by the
/// application's run.
fn program(class: &str) -> FocusWindowRead {
    let mut facts = under_top(9);
    facts.window.class = verbatim_model::class::Class::of(class);
    FocusWindowRead::Program {
        facts,
        program: ProcessKey::Run(fixtures::RUN),
    }
}

/// Core with its children up, its listener's filters set and its hook
/// installed, the startup focus job begun: what Core did.
fn started() -> (Rig, Did) {
    let mut rig = Rig::pooled();
    rig.listening();
    let did = rig.step(Input::Hooked);
    (rig, did)
}

/// The startup job reads the window, and a window gone gives no object,
/// logged: Core stays unready until a focus is committed.
#[test]
fn the_startup_reads_the_focus_window_once_readiness_but_the_focus_holds() {
    let (mut rig, did) = started();
    assert_eq!(did, [READS]);
    answered(&mut rig, FocusWindowRead::Gone).nothing();
    assert_eq!(rig.decided(), ["no object Gone"]);
    assert!(!rig.reducer.status().ready());
    rig.step(Input::Hooked).nothing();
}

/// A focus queued before the startup job's turn leaves it nothing to do, as
/// `_setInitialFocus` returns when `lastQueuedFocusObject` is set.
#[test]
fn a_focus_queued_first_leaves_the_startup_job_nothing_to_read() {
    let mut rig = Rig::pooled();
    rig.listening();
    rig.change(|core| {
        let after = core.focus.this_commit();
        core.queue.last_focus_mut().queue(
            crate::machinery::queue::last_focus::QueuedFocus::Object {
                identity: None,
                root: crate::machinery::queue::last_focus::RootWindow::Unknown,
                role: None,
                caret: crate::machinery::queue::last_focus::CaretTarget::Takes,
            },
            after,
        );
    })
    .nothing();
    rig.step(Input::Hooked).nothing();
}

/// A program's UI Automation window: its outpost is asked for its focused
/// element with the ancestors, which joins as the last queued focus and is
/// committed, after which Core says it is ready.
#[test]
fn a_ui_automation_window_has_its_programs_focus_read_and_committed() {
    let (mut rig, did) = started();
    assert_eq!(did, [READS]);
    let did = answered(&mut rig, program("RAIL_WINDOW"));
    assert_eq!(did, FOCUS_READ);
    let asked = rig.read.take().expect("a read was asked");
    assert!(asked.contains("Focus"), "{asked}");
    let ids = super::drain::ids(9, -4, 0);
    let did = draws(&mut rig, 20, ids);
    assert_eq!(
        did,
        [
            "ask 40 Follow",
            "work FocusWindow(Foreground)",
            "ready",
            "stop all speech",
            "say c20"
        ]
    );
    assert!(rig.read(|core| core.queue.last_focus().is_set()));
}

/// A recorded run's announcement is owed to the first focus: said after
/// that focus's cancel and before its speech, so nothing cuts it, and
/// owed no more (`docs/design/recording.md`, section 7.6).
#[test]
fn the_recordings_announcement_is_said_after_the_first_focus_cancel_and_before_its_speech() {
    let mut rig = Rig::pooled();
    rig.reducer
        .announce_recording(verbatim_model::Message::RecordingVideoEnabled);
    rig.listening();
    let did = rig.step(Input::Hooked);
    assert_eq!(did, [READS]);
    let did = answered(&mut rig, program("RAIL_WINDOW"));
    assert_eq!(did, FOCUS_READ);
    rig.read.take().expect("a read was asked");
    let ids = super::drain::ids(9, -4, 0);
    let did = draws(&mut rig, 20, ids);
    assert_eq!(
        did,
        [
            "ask 40 Follow",
            "work FocusWindow(Foreground)",
            "ready",
            "stop all speech",
            "say RecordingVideoEnabled",
            "say c20"
        ]
    );
}

/// A Word document with the focus at startup is judged a Word document by
/// its own class name, read with it, as NVDA chooses `WordDocument` for
/// the element (`NVDAObjects/UIA/__init__.py` 1264 to 1273): an input
/// method's MSAA caret events on it are then dropped (#12855).
#[test]
fn a_word_document_with_the_focus_at_startup_ignores_msaa_caret_events() {
    use crate::machinery::queue::last_focus::CaretTarget;
    let (mut rig, did) = started();
    assert_eq!(did, [READS]);
    assert_eq!(answered(&mut rig, program("RAIL_WINDOW")), FOCUS_READ);
    rig.read.take().expect("a read was asked");
    let given = [
        (PropertyId::Role, PropertyValue::Role(Role::Document)),
        (PropertyId::HasTextPattern, PropertyValue::Flag(true)),
        (
            PropertyId::ClassName,
            PropertyValue::Text("_WwG".to_owned()),
        ),
    ];
    let given = given.map(|(id, value)| super::has(id, value));
    let candidate = super::answers::<crate::features::CandidateRead>(given.clone());
    let candidate = super::identified(20, 9, candidate);
    let asked = super::msaa::answers(&mut rig, vec![Done::Read(candidate)]);
    assert_eq!(asked, ["ask 40 Read Ancestors"]);
    let read = super::identified(20, 9, super::control_of(20, given));
    let walk = super::walk(Vec::new(), WalkEnd::Top);
    let did = super::msaa::answers(&mut rig, vec![Done::Read(read), walk]);
    assert_eq!(
        did,
        [
            "ask 40 Follow",
            "work FocusWindow(Foreground)",
            "ready",
            "stop all speech",
            "say c20 Document"
        ]
    );
    let caret = rig.read(|core| {
        core.queue
            .last_focus()
            .caret_target()
            .map(|(caret, _)| caret)
    });
    assert_eq!(caret, Some(CaretTarget::IgnoresWordDocument));
}

/// A program's MSAA window: its client object is read with its `accFocus`
/// chain followed, by its event ids.
#[test]
fn an_msaa_window_has_its_client_objects_focus_chain_read() {
    let (mut rig, did) = started();
    assert_eq!(did, [READS]);
    assert_eq!(answered(&mut rig, program("Edit")), FOCUS_READ);
    let asked = rig.read.take().expect("a read was asked");
    let ids = super::drain::ids(9, -4, 0);
    assert!(asked.contains(&format!("{ids:?}")), "{asked}");
    assert!(asked.contains("FocusChain"), "{asked}");
    // The client object, focused, is committed and said at its turn.
    let did = draws(&mut rig, 20, ids);
    assert_eq!(
        did,
        [
            "ask 40 Follow",
            "work FocusWindow(Foreground)",
            "ready",
            "stop all speech",
            "say c20"
        ]
    );
}

/// The desktop's third icon of five with the focus at startup: its read
/// answered with the desktop's list above it, the list is entered and said,
/// then the item with its place, as NVDA says "Desktop list" then "Recycle
/// Bin 3 of 5" (`speech/speech.py` 2180 to 2192 for the place).
#[test]
fn the_desktops_item_at_startup_says_the_desktop_list_then_the_item_and_its_place() {
    use verbatim_model::objects::ProviderAnswer;
    use verbatim_model::{State, StateSet};
    use verbatim_protocol::peer::PropertyReads;

    use crate::features::ControlRead;
    let (mut rig, did) = started();
    assert_eq!(did, [READS]);
    assert_eq!(answered(&mut rig, program("SysListView32")), FOCUS_READ);
    // The list view's window has no provider of its own: it is read
    // through MSAA, from its client object's focus.
    let has = |id, value| PropertyRead {
        id,
        value: Ok(Some(value)),
    };
    rig.read.take().expect("the probe was asked");
    let probe = super::probe(9, ProviderAnswer::NoProvider, rig.now.0);
    let probe = has(PropertyId::UiaProvider, PropertyValue::Probe(probe));
    let probe = fixtures::node_read(50, 9, PropertyReads(vec![probe]));
    let did = super::msaa::answers(&mut rig, vec![Done::Read(probe)]);
    assert_eq!(did, ["ask 40 Read"]);
    let asked = rig.read.take().expect("a read was asked");
    assert!(asked.contains("FocusChain"), "{asked}");
    let ids = super::drain::ids(9, -4, 3);
    let candidate = vec![Done::Read(super::msaa::candidate(20, ids, true))];
    assert_eq!(
        super::msaa::answers(&mut rig, candidate),
        ["ask 40 Read Ancestors"]
    );
    let text = |text: &str| PropertyValue::Text(text.to_owned());
    let focused = StateSet::new()
        .with(State::Focusable)
        .with(State::Focused)
        .with(State::Selectable)
        .with(State::Selected);
    let item = super::answers::<ControlRead>([
        has(PropertyId::Name, text("Recycle Bin")),
        has(PropertyId::Role, PropertyValue::Role(Role::ListItem)),
        has(PropertyId::States, PropertyValue::States(focused)),
        has(PropertyId::PositionInSet, PropertyValue::Count(3)),
        has(PropertyId::SetSize, PropertyValue::Count(5)),
    ]);
    let item = super::addressed(fixtures::node_read(20, 9, item), ids);
    let list = super::answers::<ControlRead>([
        has(PropertyId::Name, text("Desktop")),
        has(PropertyId::Role, PropertyValue::Role(Role::List)),
    ]);
    let list = super::addressed(
        fixtures::node_read(21, 9, list),
        super::drain::ids(9, -4, 0),
    );
    let line = vec![Done::Read(item), super::walk(vec![list], WalkEnd::Top)];
    assert_eq!(
        super::msaa::answers(&mut rig, line),
        [
            "ask 40 Follow",
            "work FocusWindow(Foreground)",
            "ready",
            "stop all speech",
            "say Desktop List",
            "say Recycle Bin 3 of 5"
        ]
    );
}

/// A hung window in front is not asked (ADR 0003, "A frozen window").
#[test]
fn a_hung_window_gives_no_object() {
    let (mut rig, did) = started();
    assert_eq!(did, [READS]);
    answered(&mut rig, FocusWindowRead::Hung(WindowHandle(9))).nothing();
    assert_eq!(rig.decided(), ["no object Hung"]);
}

/// Window `handle` read plain by the listener as the object with the focus,
/// of class `class`: its role and class, as the plain node it is.
fn plain_candidate(handle: u64, class: &str) -> Outcome<Results> {
    let values = vec![
        PropertyRead {
            id: PropertyId::Role,
            value: Ok(Some(PropertyValue::Role(Role::Window))),
        },
        PropertyRead {
            id: PropertyId::WindowClass,
            value: Ok(Some(PropertyValue::Text(class.to_owned()))),
        },
    ];
    let values = super::answers::<crate::features::CandidateRead>(values);
    let read = super::plain(fixtures::node_read(1, handle, values));
    super::answered(vec![StepOutcome::Done(Done::Read(read))])
}

/// Window `handle` read plain by the listener, of class `class` and with
/// the text `text`, with no ancestors: as the plain node it is, whose name
/// is the window's text and whose role is the window's.
fn plain_read(handle: u64, class: &str, text: &str) -> Outcome<Results> {
    let values = vec![
        PropertyRead {
            id: PropertyId::Name,
            value: Ok(Some(PropertyValue::Text(text.to_owned()))),
        },
        PropertyRead {
            id: PropertyId::Role,
            value: Ok(Some(PropertyValue::Role(Role::Window))),
        },
        PropertyRead {
            id: PropertyId::WindowClass,
            value: Ok(Some(PropertyValue::Text(class.to_owned()))),
        },
    ];
    let values = super::answers::<crate::features::ControlRead>(values);
    let read = super::plain(fixtures::node_read(1, handle, values));
    let steps = vec![
        StepOutcome::Done(Done::Read(read)),
        StepOutcome::Done(super::walk(Vec::new(), WalkEnd::Top)),
    ];
    super::answered(steps)
}

/// The desktop window and a ghost in front are read plain by the focus
/// listener, no program asked, and committed as NVDA's plain `Window`: the
/// desktop as its `Desktop`, "Desktop window", a ghost by its text; then
/// Core is ready (`docs/design/live-focus.md`, section 8.5).
#[test]
fn the_desktop_window_and_a_ghost_in_front_are_read_plain_and_said() {
    let ghost = FocusWindowRead::Ghost {
        window: WindowHandle(2),
        stands_for: WindowHandle(9),
    };
    for (read, class, text, said) in [
        (
            FocusWindowRead::Desktop(WindowHandle(1)),
            "#32769",
            "",
            "say Desktop Window",
        ),
        (
            ghost,
            "Ghost",
            "Notepad (Not Responding)",
            "say Notepad (Not Responding) Window",
        ),
    ] {
        let (mut rig, did) = started();
        assert_eq!(did, [READS]);
        assert_eq!(answered(&mut rig, read), ["ask Listener Read"]);
        let handle = if class == "Ghost" { 2 } else { 1 };
        let did = rig.answer(Peer::Listener, plain_candidate(handle, class));
        assert_eq!(did, ["ask Listener Read Ancestors"], "{class}");
        let did = rig.answer(Peer::Listener, plain_read(handle, class, text));
        let committed = [
            "work FocusWindow(Foreground)",
            "ready",
            "stop all speech",
            said,
        ];
        assert_eq!(did, committed, "{class}");
        assert_eq!(rig.decided(), [""; 0], "{class}");
    }
}

/// The listener's tell of a switch to the user's desktop.
fn back() -> Tell {
    Tell {
        object: Told::Msaa(super::drain::ids(9, 0, 0)),
        window: Ok(Some(under_top(9))),
        payload: Payload::DesktopSwitch {
            input_desktop_open: true,
        },
        ..fixtures::tell(EventKind::DesktopSwitch, 2)
    }
}

/// Core, listening, with the return's switch drained: what Core did.
fn returned() -> Rig {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(rig.heard_pumped(back()), [super::drain::reads(&[9])]);
    super::drain::accepts(&mut rig, &[9]).nothing();
    rig
}

/// The return to the user's desktop reads the focus 200 ms later, as
/// NVDA's `callLater(200, _handleUserDesktop)`, and not before.
#[test]
fn the_return_reads_the_focus_200_ms_later() {
    let mut rig = returned();
    rig.pass(SHORT).nothing();
    assert_eq!(rig.pass(Duration::from_millis(1)), [READS]);
    let read = answered(&mut rig, program("RAIL_WINDOW"));
    assert_eq!(read, ["ask 40 Read"]);
    rig.read.take().expect("a read was asked");
    let ids = super::drain::ids(9, -4, 0);
    assert_eq!(draws(&mut rig, 20, ids), super::msaa::committed("c20"));
    assert!(rig.read(|core| core.queue.last_focus().is_set()));
}

/// A focus committed within the 200 ms leaves the due, which reads the
/// focus again, as NVDA's `_handleUserDesktop` queues it with no test.
#[test]
fn a_focus_committed_within_the_200_ms_leaves_the_due() {
    let mut rig = returned();
    let commit = |core: &mut crate::Core| core.commit_focus_fixture(None, fixtures::window(1));
    rig.change(commit).nothing();
    assert_eq!(rig.pass(RETURN), [READS]);
}

/// A second return within the 200 ms replaces the first's due: the focus is
/// read once, 200 ms after the second.
#[test]
fn a_second_return_replaces_the_first_due() {
    let mut rig = returned();
    rig.pass(Duration::from_millis(100)).nothing();
    assert_eq!(rig.heard_pumped(back()), [super::drain::reads(&[9])]);
    super::drain::accepts(&mut rig, &[9]).nothing();
    rig.pass(SHORT).nothing();
    assert_eq!(rig.pass(Duration::from_millis(1)), [READS]);
    finds_none(&mut rig);
    rig.pass(Duration::from_secs(1)).nothing();
}

/// The switch away cuts speech and says "Secure Desktop", NVDA's
/// `_handleSecureDesktopChange`.
#[test]
fn the_switch_away_cuts_speech_and_says_secure_desktop() {
    let mut rig = Rig::listening_with(&[APP]);
    let away = super::drain::switch();
    assert_eq!(rig.heard_pumped(away), [super::drain::reads(&[9])]);
    assert_eq!(super::drain::accepts(&mut rig, &[9]), SWITCHED);
}

/// How long after a menu or switch end with no valid focus the fake focus
/// runs: NVDA's 50 ms.
const FAKE: Duration = Duration::from_millis(50);

/// Core with the application's client object committed as the focus, then
/// a menu end alone drained: what Core did at the drain.
fn menu_ended() -> Rig {
    let mut rig = Rig::listening_with(&[APP]);
    let focus = super::drain::ids(9, -4, 0);
    let tell = Tell {
        object: Told::Msaa(focus),
        window: Ok(Some(under_top(9))),
        ..fixtures::tell(EventKind::MsaaFocus, 1)
    };
    assert_eq!(rig.heard(tell), [super::drain::reads(&[9])]);
    assert_eq!(super::drain::accepts(&mut rig, &[9]), ["ask 40 Read"]);
    rig.read.take().expect("the focus was read");
    assert_eq!(draws(&mut rig, 20, focus), super::msaa::committed("c20"));
    let end = Tell {
        object: Told::Msaa(super::drain::ids(9, -4, 0)),
        window: Ok(Some(under_top(9))),
        ..fixtures::tell(EventKind::MenuEnd, 2)
    };
    assert_eq!(rig.heard_pumped(end), [super::drain::reads(&[9])]);
    super::drain::accepts(&mut rig, &[9]).nothing();
    assert_eq!(rig.decided(), ["faked"]);
    rig
}

/// A menu end with no valid focus has the object with the focus read 50 ms
/// later, NVDA's fake focus, and queued as a focus when it is another
/// object, focused.
#[test]
fn a_menu_end_with_no_valid_focus_reads_the_focus_50_ms_later() {
    let mut rig = menu_ended();
    rig.pass(Duration::from_millis(49)).nothing();
    assert_eq!(rig.pass(Duration::from_millis(1)), [READS]);
    let read = answered(&mut rig, program("Edit"));
    assert_eq!(read, ["ask 40 Read"]);
    rig.read.take().expect("a read was asked");
    let other = super::drain::ids(9, -4, 5);
    let did = draws(&mut rig, 21, other);
    assert_eq!(
        did,
        [
            "ask 40 Follow",
            "work FocusWindow(Foreground)",
            "cancel 40 Withdrawn",
            "stop all speech",
            "say c21"
        ]
    );
}

/// The fake focus tests the object with the focus as an MSAA focus with no
/// force: the focus already queued is a repeat, and nothing is queued.
#[test]
fn the_fake_focus_of_the_focus_already_queued_is_a_repeat() {
    let mut rig = menu_ended();
    assert_eq!(rig.pass(FAKE), [READS]);
    assert_eq!(answered(&mut rig, program("Edit")), ["ask 40 Read"]);
    rig.read.take().expect("a read was asked");
    let again = super::msaa::candidate(21, super::drain::ids(9, -4, 0), true);
    super::msaa::answers(&mut rig, vec![Done::Read(again)]).nothing();
    assert_eq!(rig.decided(), ["repeat"]);
}

/// A commit of another control within the 50 ms makes the fake focus
/// needless, as `_fakeFocus` returns when the focus object changed.
#[test]
fn a_commit_within_the_50_ms_drops_the_fake_focus() {
    let mut rig = menu_ended();
    let commit = |core: &mut crate::Core| core.commit_focus_fixture(None, fixtures::window(1));
    assert_eq!(rig.change(commit), ["cancel 40 Withdrawn"]);
    rig.pass(Duration::from_secs(1)).nothing();
}

/// With no focus committed whose node is found, nothing compares and no
/// fake focus is read; that is logged.
#[test]
fn a_menu_end_with_no_focus_committed_reads_no_fake_focus() {
    let mut rig = Rig::listening_with(&[APP]);
    let end = Tell {
        object: Told::Msaa(super::drain::ids(9, -4, 0)),
        window: Ok(Some(under_top(9))),
        ..fixtures::tell(EventKind::MenuEnd, 2)
    };
    assert_eq!(rig.heard_pumped(end), [super::drain::reads(&[9])]);
    super::drain::accepts(&mut rig, &[9]).nothing();
    assert_eq!(rig.decided(), ["faked", "not focused Late(FakeFocus)"]);
    rig.pass(Duration::from_secs(1)).nothing();
}

/// The fake focus finding a ghost in front reads it plain and queues it
/// with no MSAA test, since NVDA's `processFocusNVDAEvent` tests only an
/// `IAccessible` (`docs/design/live-focus.md`, section 8.5).
#[test]
fn the_fake_focus_on_a_plain_object_runs_no_msaa_test() {
    let mut rig = menu_ended();
    assert_eq!(rig.pass(FAKE), [READS]);
    let ghost = FocusWindowRead::Ghost {
        window: WindowHandle(2),
        stands_for: WindowHandle(9),
    };
    assert_eq!(answered(&mut rig, ghost), ["ask Listener Read"]);
    let did = rig.answer(Peer::Listener, plain_candidate(2, "Ghost"));
    assert_eq!(did, ["ask Listener Read Ancestors"]);
    let did = rig.answer(
        Peer::Listener,
        plain_read(2, "Ghost", "Notepad (Not Responding)"),
    );
    let said = [
        "work FocusWindow(Foreground)",
        "cancel 40 Withdrawn",
        "stop all speech",
        "say Notepad (Not Responding) Window",
    ];
    assert_eq!(did, said);
    assert_eq!(rig.decided(), [""; 0]);
}
