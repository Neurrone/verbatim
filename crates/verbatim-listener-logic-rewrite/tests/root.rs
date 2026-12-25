//! The listener's root as its shell steps it: what it does at its start,
//! taken once, each frame decoded as Core's message and stepped as the
//! listener steps it, each of the shell's inputs stepped as the listener's,
//! a failed start ending it, and a due as the shell's defect.

// Test code may panic, index, cast and compute freely.
#![allow(
    clippy::expect_used,
    clippy::panic,
    clippy::unwrap_used,
    clippy::wildcard_enum_match_arm
)]

use std::collections::BTreeSet;

use serde::Serialize;
use verbatim_listener_logic_rewrite::root::ListenerRoot;
use verbatim_listener_logic_rewrite::{Input, Listener};
use verbatim_model::Pid;
use verbatim_protocol::peer::end::ReaderEnd;
use verbatim_protocol::peer::fixtures::{request, text};
use verbatim_protocol::peer::{AppFailure, Ask, Handled, HeldView, ListenerAsk, Time, ToListener};
use verbatim_reader_rules_rewrite::platform::CallError;
use verbatim_reader_rules_rewrite::rig::Element;
use verbatim_reader_rules_rewrite::role::ListenerAnswer;
use verbatim_reader_rules_rewrite::shell::{Root, ShellInput, Stop, Unstepped};
use verbatim_windows_calls::api::At;

const NOW: Time = Time(1_000);

fn frame<M: Serialize>(message: &M) -> Vec<u8> {
    serde_json::to_vec(message).unwrap()
}

fn ping(number: u64) -> ToListener {
    ToListener::Ask(Ask {
        trace: verbatim_protocol::peer::fixtures::TRACE,
        number: request(number),
        deadline: None,
        held: HeldView {
            handled: Handled::NoneYet,
            ids: BTreeSet::new(),
        },
        ask: ListenerAsk::Ping,
    })
}

fn ignored() -> BTreeSet<Pid> {
    BTreeSet::from([Pid::of::<77>()])
}

/// The root and, beside it, the listener it wraps, each just made the
/// same way, so that each step of the root is compared with the
/// listener's own.
fn pair() -> (ListenerRoot<Element>, Listener<Element>) {
    let (listener, _) = Listener::new(ignored());
    (ListenerRoot::new(ignored(), Vec::new()), listener)
}

/// The listener's start is handed out once, as it made it.
#[test]
fn the_start_is_taken_once() {
    let mut root = ListenerRoot::<Element>::new(ignored(), Vec::new());
    let (_, started) = Listener::<Element>::new(ignored());
    assert_eq!(text(&root.start()), text(&started));
    assert_eq!(text(&root.start()), "[]");
    assert_eq!(root.next_due(), None);
    assert_eq!(root.listener().dump().ids, []);
}

/// A frame is Core's message, stepped as the listener steps it; one that is
/// no message is undecoded.
#[test]
fn a_frame_is_stepped_as_cores_message() {
    let (mut root, mut listener) = pair();
    let stepped = root
        .message(&frame(&ping(3)), &mut At(NOW.0).turn())
        .unwrap();
    let expected = listener.step(Input::Core(ping(3)), NOW).unwrap();
    assert_eq!(text(&stepped), text(&expected));
    let garbled = root.message(b"{\"Ask\":", &mut At(NOW.0).turn());
    assert!(matches!(garbled, Err(Stop::Undecoded(_))), "{garbled:?}");
}

/// A desktop registration that failed ends the listener as a failed start;
/// a made one goes on.
#[test]
fn a_failed_registration_ends_the_listener() {
    let mut root = ListenerRoot::<Element>::new(ignored(), Vec::new());
    root.start();
    let failed = CallError::Failed(AppFailure::TimedOut);
    let ended = root.step(
        ShellInput::Answered(ListenerAnswer::Registered(Err(failed))),
        &mut At(NOW.0).turn(),
    );
    assert!(
        matches!(ended, Err(Unstepped::Ends(ReaderEnd::StartFailed))),
        "{ended:?}"
    );
    let (mut root, mut listener) = pair();
    let made = root.step(
        ShellInput::Answered(ListenerAnswer::Registered(Ok(()))),
        &mut At(NOW.0).turn(),
    );
    let expected = listener.step(Input::Registered(Ok(())), NOW).unwrap();
    assert_eq!(text(&made.expect("its step")), text(&expected));
}

/// The listener asks for no due, so a due its shell steps is the shell's
/// defect.
#[test]
fn a_due_is_the_shells_defect() {
    let mut root = ListenerRoot::<Element>::new(ignored(), Vec::new());
    root.start();
    let due = root.step(ShellInput::Due, &mut At(NOW.0).turn());
    assert!(
        matches!(due, Err(Unstepped::Ends(ReaderEnd::Defect))),
        "{due:?}"
    );
}
