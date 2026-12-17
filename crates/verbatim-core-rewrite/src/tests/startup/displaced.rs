//! A UI Automation focus told around a read of the focus Core makes itself,
//! the startup focus's or the fake focus's (`docs/design/live-focus.md`,
//! section 6.9): one told before it or during it is the only one said, and
//! one told after it joined is said after it.

use std::time::Duration;

use verbatim_model::WindowHandle;
use verbatim_protocol::peer::batch::Done;
use verbatim_protocol::peer::fixtures;
use verbatim_protocol::peer::walk_answers::ReaderCrossingWalkEnd;

use super::super::rig::{Did, Rig};
use super::super::{drain, inputs, msaa};
use super::{FAKE, FOCUS_READ, READS, answered, menu_ended, program, started};
use crate::Input;
use crate::machinery::queue::last_focus::{CaretTarget, LastQueuedFocus, QueuedFocus};
use crate::machinery::reducer::Refusal;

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

/// A focus told while the startup job reads the object with the focus: that
/// object is dropped, and the focus told is the one said.
#[test]
fn a_focus_told_during_the_startup_read_is_said_alone() {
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
            "say c7"
        ]
    );
    assert_eq!(rig.decided(), ["refused FocusTold"]);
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

/// A focus told while the fake focus reads the object with the focus: that
/// object is dropped, and the focus told is the one said.
#[test]
fn a_focus_told_during_the_fake_focuss_read_is_said_alone() {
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
            "say c7"
        ]
    );
    assert_eq!(rig.decided(), ["refused FocusTold"]);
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

/// The fake focus is refused behind a focus committed since its job began,
/// as behind one that waits, and leaves the last queued focus as it was.
#[test]
fn the_fake_focus_is_refused_behind_a_focus_committed_since() {
    let mut rig = menu_ended();
    let queued = || QueuedFocus::Object {
        identity: None,
        root: WindowHandle::of::<9>(),
        role: None,
        caret: CaretTarget::Takes,
    };
    rig.change(move |core| {
        let since = core.focus.this_commit();
        core.commit_focus_fixture(None, fixtures::window(WINDOW));
        let last = core.queue.last_focus().shown();
        let refused = LastQueuedFocus::join_fake(core, queued(), since);
        assert_eq!(refused, Err(Refusal::FocusTold));
        assert_eq!(core.queue.last_focus().shown(), last);
        let since = core.focus.this_commit();
        assert_eq!(LastQueuedFocus::join_fake(core, queued(), since), Ok(()));
    })
    .nothing();
}
