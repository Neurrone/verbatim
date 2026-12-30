//! A UI Automation focus told around a read of the focus Core makes itself, the
//! startup focus's or the fake focus's:
//! one told before the read is the only one said, one told during it is said
//! before the object read, and one told after that joined is said after it.

use std::time::Duration;

use verbatim_model::objects::objid;
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_model::synth::ids;
use verbatim_model::{Role, WindowHandle};
use verbatim_protocol::peer::batch::Done;
use verbatim_protocol::peer::walk_answers::ReaderCrossingWalkEnd;
use verbatim_protocol::peer::{AppFailure, ListenerTell, Outcome, ReaderChecked, fixtures};

use super::super::APP;
use super::super::events::{property_now, property_read};
use super::super::rig::{Did, Rig};
use super::super::{drain, effects, inputs, msaa};
use super::replaced::GAVE_UP;
use super::{
    FAKE, FELL_BACK, FOCUS_READ, READS, answered, draws, menu_ended, program, started,
    unanswered_announcing,
};
use crate::machinery::work::FocusWindowRead;
use crate::{Input, Peer, Posted};

/// The focus job's read by the listener.
pub(super) const LISTENER_READ: &str = "ask Listener Read Ancestors";

/// The control whose focus is told, in window [`WINDOW`].
const TOLD: u64 = 7;
const WINDOW: u64 = 1;

/// The readers answer the read of [`TOLD`]'s focus job: what Core then did.
#[track_caller]
pub(super) fn reads_told(rig: &mut Rig) -> Did {
    let end = ReaderCrossingWalkEnd::Exhausted;
    assert_eq!(inputs::hears(rig, TOLD, WINDOW, &[], end), ["ask 40 Read"]);
    inputs::finds(rig, TOLD, WINDOW)
}

/// The application answers the read of the object with the focus, which is
/// node `number`, the object 5 of window 9: what Core then did.
#[track_caller]
fn object_read(rig: &mut Rig, number: u64) -> Did {
    rig.read.take().expect("a read was asked");
    let other = msaa::candidate(number, drain::ids(9, objid::CLIENT, 5), true);
    msaa::answers(rig, vec![Done::Read(other)])
}

/// A focus told while the startup job reads the object with the focus is said
/// first and that object after it. `_setInitialFocus` tests
/// `lastQueuedFocusObject` once (`core.py` 427), reads the object (431) and
/// queues it (433), so it runs after the focus that NVDA's UI Automation
/// thread queued in between (`UIAHandler/__init__.py` 958).
#[test]
fn a_focus_told_during_the_startup_read_is_said_then_the_object_read() {
    let (mut rig, did) = started();
    assert_eq!(did, [READS]);
    assert_eq!(answered(&mut rig, program("RAIL_WINDOW")), FOCUS_READ);
    inputs::focuses(&mut rig, TOLD, WINDOW).nothing();
    assert_eq!(object_read(&mut rig, 20), [LISTENER_READ]);
    assert_eq!(
        reads_told(&mut rig),
        [
            "ask 40 Follow",
            "work FocusWindow(Foreground)",
            "ready",
            "stop all speech",
            "say c7",
            "ask 40 Read Ancestors"
        ]
    );
    assert_eq!(
        drain::answers_object(&mut rig, 20, drain::ids(9, objid::CLIENT, 5)),
        [
            "work FocusWindow(Foreground)",
            "cancel 40 Withdrawn",
            "stop all speech",
            "say c20"
        ]
    );
    assert_eq!(rig.decided(), [""; 0]);
    assert!(rig.idle());
}

/// A focus told while the startup job reads a window that then proves gone is
/// said once, whichever read finds the window gone: the read made once more is
/// compared with it.
#[test]
fn a_focus_told_before_the_startups_window_proves_gone_is_said_once() {
    let said = [
        "ask 40 Follow",
        "work FocusWindow(Foreground)",
        "ready",
        "stop all speech",
        "say c7",
        READS,
    ];

    // The shell's read finds it gone.
    let (mut rig, did) = started();
    rig.knows(APP);
    assert_eq!(did, [READS]);
    inputs::focuses(&mut rig, TOLD, WINDOW).nothing();
    assert_eq!(answered(&mut rig, FocusWindowRead::Gone), [LISTENER_READ]);
    assert_eq!(rig.decided(), ["no object Gone"]);
    let end = ReaderCrossingWalkEnd::Exhausted;
    assert_eq!(
        inputs::hears(&mut rig, TOLD, WINDOW, &[], end),
        ["open 40", "assign 40", "ask 40 Read", "launch Outpost"]
    );
    assert_eq!(inputs::finds(&mut rig, TOLD, WINDOW), said);
    start_finds_hung(&mut rig);
    assert!(rig.idle());

    // The application's read finds it gone.
    let (mut rig, did) = started();
    assert_eq!(did, [READS]);
    assert_eq!(answered(&mut rig, program("RAIL_WINDOW")), FOCUS_READ);
    inputs::focuses(&mut rig, TOLD, WINDOW).nothing();
    assert_eq!(rig.answer(APP, Outcome::NotThere), [LISTENER_READ]);
    assert_eq!(rig.decided(), ["no object Unread(Unanswered(NotThere))"]);
    assert_eq!(reads_told(&mut rig), said);
    start_finds_hung(&mut rig);
    assert!(rig.idle());
}

/// A focus told before the startup job's turn is said before its read, which does not
/// make the same control a new one when the program tells it again.
#[test]
fn a_focus_told_before_the_startup_read_is_said_once() {
    let mut rig = Rig::pooled();
    rig.knows(APP);
    rig.listening();
    let asked = inputs::focuses(&mut rig, TOLD, WINDOW);
    assert_eq!(asked, [LISTENER_READ]);
    rig.step(Input::Posted(Posted::Hooked)).nothing();
    let end = ReaderCrossingWalkEnd::Exhausted;
    assert_eq!(
        inputs::hears(&mut rig, TOLD, WINDOW, &[], end),
        ["open 40", "assign 40", "ask 40 Read", "launch Outpost"]
    );
    assert_eq!(
        inputs::finds(&mut rig, TOLD, WINDOW),
        [
            "ask 40 Follow",
            "work FocusWindow(Foreground)",
            "ready",
            "stop all speech",
            "say c7",
            READS
        ]
    );
    start_finds_hung(&mut rig);
    let repeated = ReaderChecked {
        worked: fixtures::worked(0, 0, 0),
        probe: None,
        keyboard_focus: None,
        kept: [(fixtures::sent(TOLD, 1), Ok(true))].into_iter().collect(),
    };
    let again = inputs::focus_tell(TOLD, WINDOW, Some(repeated));
    rig.heard(again).nothing();
    assert_eq!(rig.decided(), ["refused Repeat"]);
    assert!(rig.idle());
}

/// A focus told during that read may be older than the registration too, so the start
/// reads the focus again behind it.
#[test]
fn a_focus_told_during_the_startups_comparison_has_the_focus_read_behind_it() {
    let mut rig = said_during_the_start();
    let hooked = rig.step(Input::Posted(Posted::Hooked));
    assert_eq!(hooked, [READS, "ready"]);
    rig.heard(focused(8, WINDOW, "c8")).nothing();
    rig.decided();
    let hung = FocusWindowRead::Hung(WindowHandle::of::<9>());
    assert_eq!(answered(&mut rig, hung), [LISTENER_READ]);
    assert_eq!(rig.decided(), ["skipped"]);
    let end = ReaderCrossingWalkEnd::Exhausted;
    inputs::hears(&mut rig, 8, WINDOW, &[], end).all();
    let did = inputs::finds(&mut rig, 8, WINDOW).all();
    assert_eq!(did[did.len() - 2..], ["say c8", READS]);
    start_finds_hung(&mut rig);
    assert!(rig.idle());
}

/// A focus told during the start whose read fails leaves the start its own, by
/// which what is owed to the first focus is said and Core is ready, whether the
/// failure comes before the start's job is queued or after.
#[test]
fn a_focus_told_during_the_start_that_gives_up_leaves_the_startups_read() {
    for hooked_first in [false, true] {
        let mut rig = unanswered_announcing(Some(verbatim_model::Message::RecordingEnabled));
        rig.listening();
        rig.step(effects::runs(fixtures::request(1), ids::ESPEAK))
            .nothing();
        assert_eq!(inputs::focuses(&mut rig, TOLD, WINDOW), [LISTENER_READ]);
        if hooked_first {
            rig.step(Input::Posted(Posted::Hooked)).nothing();
            assert_eq!(rig.answer(Peer::Listener, Outcome::Ended), [READS]);
        } else {
            rig.answer(Peer::Listener, Outcome::Ended).nothing();
            assert_eq!(rig.step(Input::Posted(Posted::Hooked)), [READS]);
        }
        assert_eq!(rig.decided(), [GAVE_UP]);
        assert_eq!(answered(&mut rig, program("RAIL_WINDOW")), FOCUS_READ);
        rig.read.take().expect("a read was asked");
        let said = [
            "work FocusWindow(Foreground)",
            "ready",
            "stop all speech",
            "say RecordingEnabled",
            FELL_BACK,
            "say c20",
        ];
        assert_eq!(draws(&mut rig, 20, drain::ids(9, objid::CLIENT, 5)), said);
        assert!(rig.read(|core| core.reducer.owes_nothing()));
        assert!(rig.idle());
    }
}

/// The start's own read of the focus, begun where one is committed, finds a hung window,
/// so the focus committed stays, in silence.
#[track_caller]
pub(super) fn start_finds_hung(rig: &mut Rig) {
    rig.decided();
    answered(rig, FocusWindowRead::Hung(WindowHandle::of::<9>())).nothing();
    assert_eq!(rig.decided(), ["no object Hung"]);
}

/// Core still starting, for its hooks are not in, with the element told
/// committed and said.
#[track_caller]
pub(super) fn said_during_the_start() -> Rig {
    let mut rig = Rig::pooled();
    rig.knows(APP);
    rig.listening();
    let asked = inputs::focuses(&mut rig, TOLD, WINDOW);
    assert_eq!(asked, [LISTENER_READ]);
    let end = ReaderCrossingWalkEnd::Exhausted;
    assert_eq!(
        inputs::hears(&mut rig, TOLD, WINDOW, &[], end),
        ["open 40", "assign 40", "ask 40 Read", "launch Outpost"]
    );
    let said = [
        "ask 40 Follow",
        "work FocusWindow(Foreground)",
        "stop all speech",
        "say c7",
    ];
    assert_eq!(inputs::finds(&mut rig, TOLD, WINDOW), said);
    rig
}

/// A focus told once the startup focus has joined is said after it.
#[test]
fn a_focus_told_after_the_startup_focus_joined_is_said_after_it() {
    let (mut rig, did) = started();
    assert_eq!(did, [READS]);
    assert_eq!(answered(&mut rig, program("RAIL_WINDOW")), FOCUS_READ);
    let ids = drain::ids(9, objid::CLIENT, 5);
    assert_eq!(object_read(&mut rig, 20), ["ask 40 Read Ancestors"]);
    inputs::focuses(&mut rig, TOLD, WINDOW).nothing();
    assert_eq!(
        drain::answers_object(&mut rig, 20, ids),
        [
            "work FocusWindow(Foreground)",
            "ready",
            "stop all speech",
            "say c20",
            LISTENER_READ
        ]
    );
    assert_eq!(
        reads_told(&mut rig),
        [
            "ask 40 Follow",
            "work FocusWindow(Foreground)",
            "stop all speech",
            "say c7"
        ]
    );
    assert_eq!(rig.decided(), [""; 0]);
}

/// A focus told while the fake focus reads the object with the focus is said
/// first and that object after it. `_fakeFocus` tests that the focus object is
/// the same once (`IAccessibleHandler/__init__.py` 992), reads the object
/// (995) and queues it (1002, 782).
#[test]
fn a_focus_told_during_the_fake_focuss_read_is_said_then_the_object_read() {
    let mut rig = menu_ended();
    assert_eq!(rig.pass(FAKE), [READS]);
    assert_eq!(answered(&mut rig, program("Edit")), ["ask 40 Read"]);
    inputs::focuses(&mut rig, TOLD, WINDOW).nothing();
    assert_eq!(object_read(&mut rig, 21), [LISTENER_READ]);
    assert_eq!(
        reads_told(&mut rig),
        [
            "ask 40 Follow",
            "work FocusWindow(Foreground)",
            "stop all speech",
            "say c7",
            "ask 40 Read Ancestors"
        ]
    );
    assert_eq!(
        drain::answers_object(&mut rig, 21, drain::ids(9, objid::CLIENT, 5)),
        [
            "drop stale 1",
            "work FocusWindow(Foreground)",
            "cancel 40 Withdrawn",
            "stop all speech",
            "say c21"
        ]
    );
    assert_eq!(rig.decided(), [""; 0]);
    assert!(rig.idle());
}

/// A focus told within the 50 ms and committed drops the fake focus, which
/// reads nothing.
#[test]
fn a_focus_told_before_the_fake_focuss_read_is_said_with_no_read_of_the_focus() {
    let mut rig = menu_ended();
    rig.pass(Duration::from_millis(49)).nothing();
    let asked = inputs::focuses(&mut rig, TOLD, WINDOW);
    assert_eq!(asked, [LISTENER_READ]);
    // The fake focus comes due behind the focus being read.
    rig.pass(Duration::from_millis(1)).nothing();
    assert_eq!(
        reads_told(&mut rig),
        [
            "ask 40 Follow",
            "work FocusWindow(Foreground)",
            "stop all speech",
            "say c7"
        ]
    );
    rig.pass(Duration::from_secs(1)).nothing();
    assert!(rig.idle());
}

/// A focus told once the fake focus has joined is said after it.
#[test]
fn a_focus_told_after_the_fake_focus_joined_is_said_after_it() {
    let mut rig = menu_ended();
    assert_eq!(rig.pass(FAKE), [READS]);
    assert_eq!(answered(&mut rig, program("Edit")), ["ask 40 Read"]);
    let ids = drain::ids(9, objid::CLIENT, 5);
    assert_eq!(object_read(&mut rig, 21), ["ask 40 Read Ancestors"]);
    inputs::focuses(&mut rig, TOLD, WINDOW).nothing();
    assert_eq!(
        drain::answers_object(&mut rig, 21, ids),
        [
            "work FocusWindow(Foreground)",
            "stop all speech",
            "say c21",
            LISTENER_READ
        ]
    );
    assert_eq!(
        reads_told(&mut rig),
        [
            "ask 40 Follow",
            "drop stale 1",
            "work FocusWindow(Foreground)",
            "stop all speech",
            "say c7"
        ]
    );
    assert_eq!(rig.decided(), [""; 0]);
}

/// The application answers the read of the object with the focus, the UI
/// Automation element [`TOLD`]: what Core then did.
#[track_caller]
pub(super) fn told_read(rig: &mut Rig) -> Did {
    rig.read.take().expect("a read was asked");
    let role = PropertyValue::Role(Role::Button);
    let given = [inputs::has(PropertyId::Role, role)];
    let read = inputs::answers::<crate::features::CandidateRead>(given);
    let read = inputs::identified(TOLD, WINDOW, read);
    msaa::answers(rig, vec![Done::Read(read)])
}

/// The application answers the job of the object read, the element
/// [`TOLD`], with no ancestors walked: what Core then did.
#[track_caller]
pub(super) fn told_object(rig: &mut Rig) -> Did {
    let read = inputs::identified(TOLD, WINDOW, inputs::control_of(TOLD, []));
    let walk = inputs::walk(Vec::new(), ReaderCrossingWalkEnd::Exhausted);
    msaa::answers(rig, vec![inputs::committed_read(read), walk])
}

/// The tell of a UI Automation focus on control `number` of window `window`,
/// named `name`, which has the keyboard focus.
pub(super) fn focused(number: u64, window: u64, name: &str) -> ListenerTell {
    let mut checked = inputs::checked(None);
    checked.keyboard_focus = Some(Ok(true));
    let ListenerTell::UiaFocus(mut tell) = inputs::focus_tell(number, window, Some(checked)) else {
        panic!("a UI Automation focus is told");
    };
    let name = Ok(Some(PropertyValue::Text(name.to_owned())));
    tell.cached = fixtures::recached(&tell.cached, PropertyId::Name, name);
    ListenerTell::UiaFocus(tell)
}

/// The element the startup job reads, told as the focus during the read, is
/// said twice, and told once more it is a repeat, as in NVDA: its last queued
/// focus is then the object it read, whose element it compares with the sender
/// and reads for its keyboard focus (`UIAHandler/__init__.py` 902 to 922).
#[test]
fn a_focus_told_again_on_the_element_read_at_startup_is_a_repeat() {
    let (mut rig, did) = started();
    assert_eq!(did, [READS]);
    assert_eq!(answered(&mut rig, program("RAIL_WINDOW")), FOCUS_READ);
    inputs::focuses(&mut rig, TOLD, WINDOW).nothing();
    assert_eq!(told_read(&mut rig), [LISTENER_READ]);
    assert_eq!(
        reads_told(&mut rig),
        [
            "ask 40 Follow",
            "work FocusWindow(Foreground)",
            "ready",
            "stop all speech",
            "say c7",
            "ask 40 Read Ancestors"
        ]
    );
    assert_eq!(
        told_object(&mut rig),
        [
            "ask 40 Follow",
            "work FocusWindow(Foreground)",
            "cancel 40 Withdrawn",
            "stop all speech",
            "say c7"
        ]
    );
    rig.heard(focused(TOLD, WINDOW, "c7")).nothing();
    assert_eq!(rig.decided(), ["refused Repeat"]);
}

/// [`TOLD`] read at startup and said.
pub(super) fn read_at_startup() -> Rig {
    let (mut rig, did) = started();
    assert_eq!(did, [READS]);
    assert_eq!(answered(&mut rig, program("RAIL_WINDOW")), FOCUS_READ);
    assert_eq!(told_read(&mut rig), ["ask 40 Read Ancestors"]);
    assert_eq!(
        told_object(&mut rig),
        [
            "ask 40 Follow",
            "work FocusWindow(Foreground)",
            "ready",
            "stop all speech",
            "say c7"
        ]
    );
    rig
}

/// The element read is renamed, which is said, and its program then tells the
/// focus on it again: a repeat, as in NVDA, which compares the element alone. It
/// is so of the element read at startup and of the one read after a menu's end.
#[test]
fn a_focus_told_again_on_an_element_renamed_since_it_was_read_is_a_repeat() {
    for mut rig in [read_at_startup(), read_after_a_menu()] {
        let watch = rig.last(APP);
        let renamed = PropertyValue::Text("Pause".to_owned());
        let did = property_now(&mut rig, watch, PropertyId::Name, renamed);
        assert_eq!(did, ["say Pause"]);
        rig.heard(focused(TOLD, WINDOW, "Pause")).nothing();
        assert_eq!(rig.decided(), ["refused Repeat"]);
    }
}

/// The element read has a change of its name whose read fails, and its program
/// tells the focus on it again: a repeat, as in NVDA, which reads no name for
/// it (`UIAHandler/__init__.py` 902 to 922).
#[test]
fn a_focus_told_again_after_a_read_of_its_name_failed_is_a_repeat() {
    let mut rig = read_at_startup();
    let watch = rig.last(APP);
    let failed = Err(AppFailure::TimedOut);
    property_read(&mut rig, watch, PropertyId::Name, failed).nothing();
    rig.heard(focused(TOLD, WINDOW, "c7")).nothing();
    assert_eq!(rig.decided(), ["refused Repeat"]);
}

/// [`TOLD`] read as the object with the focus after a menu's end, and said.
fn read_after_a_menu() -> Rig {
    let mut rig = menu_ended();
    assert_eq!(rig.pass(FAKE), [READS]);
    let read = answered(&mut rig, program("RAIL_WINDOW"));
    assert_eq!(read, ["ask 40 Read"]);
    assert_eq!(told_read(&mut rig), ["ask 40 Read Ancestors"]);
    assert_eq!(told_object(&mut rig).said(), ["say c7"]);
    rig
}

/// A new element with the runtime id of the one read, which File Explorer
/// destroyed, is said, known by its name. NVDA says it since a read of the
/// destroyed element's keyboard focus fails.
#[test]
fn another_element_with_the_runtime_id_of_the_one_read_is_said() {
    let mut rig = read_at_startup();
    let did = rig.heard(focused(TOLD, WINDOW, "another"));
    assert_eq!(did, [LISTENER_READ]);
}

/// A focus told on the element read before that is said is said again, where
/// NVDA says it once (`docs/parity/focus-events.md`, "A focus told again on the
/// object Core read itself").
#[test]
fn a_focus_told_before_the_element_read_is_said_is_said_again() {
    let (mut rig, did) = started();
    assert_eq!(did, [READS]);
    assert_eq!(answered(&mut rig, program("RAIL_WINDOW")), FOCUS_READ);
    assert_eq!(told_read(&mut rig), ["ask 40 Read Ancestors"]);
    rig.heard(focused(TOLD, WINDOW, "c7")).nothing();
    let did = told_object(&mut rig);
    assert_eq!(
        did,
        [
            "ask 40 Follow",
            "work FocusWindow(Foreground)",
            "ready",
            "stop all speech",
            "say c7",
            LISTENER_READ
        ]
    );
}
