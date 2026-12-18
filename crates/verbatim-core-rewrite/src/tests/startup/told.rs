//! A UI Automation focus told around a read of the focus Core makes itself,
//! the startup focus's or the fake focus's (`docs/design/live-focus.md`,
//! section 6.9): one told before the read is the only one said, one told
//! during it is said before the object read, and one told after that joined is
//! said after it.

use std::time::Duration;

use verbatim_model::Role;
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_protocol::peer::batch::Done;
use verbatim_protocol::peer::fixtures;
use verbatim_protocol::peer::walk_answers::ReaderCrossingWalkEnd;

use super::super::rig::{Did, Rig};
use super::super::{drain, inputs, msaa};
use super::{FAKE, FOCUS_READ, READS, answered, menu_ended, program, started};
use crate::Input;

/// The focus job's read by the listener.
const LISTENER_READ: &str = "ask Listener Read Ancestors";

/// The control whose focus is told, in window [`WINDOW`].
const TOLD: u64 = 7;
const WINDOW: u64 = 1;

/// The readers answer the read of [`TOLD`]'s focus job: what Core then did.
#[track_caller]
fn reads_told(rig: &mut Rig) -> Did {
    let end = ReaderCrossingWalkEnd::Exhausted;
    assert_eq!(inputs::hears(rig, TOLD, WINDOW, &[], end), ["ask 40 Read"]);
    inputs::finds(rig, TOLD, WINDOW)
}

/// The application answers the read of the object with the focus, which is
/// node `number`, the object 5 of window 9: what Core then did.
#[track_caller]
fn object_read(rig: &mut Rig, number: u64) -> Did {
    rig.read.take().expect("a read was asked");
    let other = msaa::candidate(number, drain::ids(9, -4, 5), true);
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
            "ask 40 Read Read Ancestors"
        ]
    );
    assert_eq!(
        drain::answers_object(&mut rig, 20, drain::ids(9, -4, 5)),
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

/// A focus told before the startup job's turn leaves it nothing to read.
#[test]
fn a_focus_told_before_the_startup_read_is_said_with_no_read_of_the_focus() {
    let mut rig = Rig::pooled();
    rig.listening();
    let asked = inputs::focuses(&mut rig, TOLD, WINDOW);
    assert_eq!(asked, [LISTENER_READ]);
    rig.step(Input::Hooked).nothing();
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
            "say c7"
        ]
    );
    assert!(rig.idle());
}

/// A focus told once the startup focus has joined is said after it.
#[test]
fn a_focus_told_after_the_startup_focus_joined_is_said_after_it() {
    let (mut rig, did) = started();
    assert_eq!(did, [READS]);
    assert_eq!(answered(&mut rig, program("RAIL_WINDOW")), FOCUS_READ);
    let ids = drain::ids(9, -4, 5);
    assert_eq!(object_read(&mut rig, 20), ["ask 40 Read Read Ancestors"]);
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
            "ask 40 Read Read Ancestors"
        ]
    );
    assert_eq!(
        drain::answers_object(&mut rig, 21, drain::ids(9, -4, 5)),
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
    let ids = drain::ids(9, -4, 5);
    assert_eq!(object_read(&mut rig, 21), ["ask 40 Read Read Ancestors"]);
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
fn told_read(rig: &mut Rig) -> Did {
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
fn told_object(rig: &mut Rig) -> Did {
    let read = || inputs::identified(TOLD, WINDOW, inputs::control_of(TOLD, []));
    let walk = inputs::walk(Vec::new(), ReaderCrossingWalkEnd::Exhausted);
    let text = inputs::no_text_of(read());
    msaa::answers(rig, vec![Done::Read(read()), text, walk])
}

/// [`TOLD`] told as the focus once the object read, the same element, is the
/// last queued focus, is said again, then told once more is a repeat.
#[track_caller]
fn said_once_more(rig: &mut Rig) {
    assert_eq!(inputs::focuses(rig, TOLD, WINDOW), [LISTENER_READ]);
    assert_eq!(
        reads_told(rig),
        [
            "ask 40 Follow",
            "work FocusWindow(Foreground)",
            "cancel 40 Withdrawn",
            "stop all speech",
            "say c7"
        ]
    );
    assert_eq!(rig.decided(), [""; 0]);
    let mut checked = inputs::checked(None);
    let token = fixtures::sent(TOLD, WINDOW);
    checked.kept = std::iter::once((token, Ok(true))).collect();
    let again = inputs::focus_tell(TOLD, WINDOW, Some(checked));
    rig.heard(again).nothing();
    assert_eq!(rig.decided(), ["refused Repeat"]);
}

/// The element the startup job reads, told as the focus during the read and
/// again after it, is said three times. NVDA says it twice: its last queued
/// focus is then the object it read, whose element it compares with the
/// sender and reads for its keyboard focus (`UIAHandler/__init__.py` 902 to
/// 922). The listener holds no element of the object Core read, so nothing
/// answers whether that one still has the keyboard focus, and the focus is
/// taken as new (`docs/parity/focus-events.md`, "A focus told again on the
/// object Core read itself").
#[test]
fn a_focus_told_again_on_the_element_read_at_startup_is_said_a_third_time() {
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
            "ask 40 Read Read Ancestors"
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
    said_once_more(&mut rig);
}

/// The element the startup job read, first told as the focus after it joined,
/// is said twice where NVDA says it once, for the same reason.
#[test]
fn a_focus_first_told_after_its_element_was_read_at_startup_is_said_twice() {
    let (mut rig, did) = started();
    assert_eq!(did, [READS]);
    assert_eq!(answered(&mut rig, program("RAIL_WINDOW")), FOCUS_READ);
    assert_eq!(told_read(&mut rig), ["ask 40 Read Read Ancestors"]);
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
    said_once_more(&mut rig);
}
