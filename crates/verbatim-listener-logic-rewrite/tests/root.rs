//! The listener's root as its shell steps it: what it does at its start,
//! taken once, each frame decoded as Core's message and stepped as the
//! listener steps it, each of the shell's inputs stepped as the listener's,
//! a failed start ending it, and a due as the shell's defect.

// Test code may panic, index, cast and compute freely
// (`docs/design/lints-and-unsafe.md`, section 1).
#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

use std::collections::BTreeSet;

use serde::Serialize;
use verbatim_listener_logic_rewrite::root::ListenerRoot;
use verbatim_listener_logic_rewrite::{Input, Listener};
use verbatim_model::Pid;
use verbatim_protocol::peer::end::ReaderEnd;
use verbatim_protocol::peer::fixtures::{RUN, request, text};
use verbatim_protocol::peer::{
    AppFailure, Ask, Handled, HeldView, ListenerAsk, NonEmpty, Time, ToListener,
};
use verbatim_reader_rules_rewrite::platform::CallError;
use verbatim_reader_rules_rewrite::rig::Element;
use verbatim_reader_rules_rewrite::role::ListenerAnswer;
use verbatim_reader_rules_rewrite::shell::{Root, ShellInput, Stop};

const NOW: Time = Time(1_000);

fn frame<M: Serialize>(message: &M) -> Vec<u8> {
    serde_json::to_vec(message).unwrap()
}

fn ping(number: u64) -> ToListener {
    ToListener::Ask(Ask {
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
    BTreeSet::from([Pid(77)])
}

/// The root and, beside it, the listener it wraps, each just made the
/// same way, so that each step of the root is compared with the
/// listener's own.
fn pair() -> (ListenerRoot<Element>, Listener<Element>) {
    let (listener, _) = Listener::new(ignored());
    (ListenerRoot::new(ignored()), listener)
}

/// The listener's start is handed out once, as it made it.
#[test]
fn the_start_is_taken_once() {
    let mut root = ListenerRoot::<Element>::new(ignored());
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
    let stepped = root.message(&frame(&ping(3)), NOW).unwrap();
    let expected = listener.step(Input::Core(ping(3)), NOW).unwrap();
    assert_eq!(text(&stepped), text(&expected));
    let garbled = root.message(b"{\"Ask\":", NOW);
    assert!(matches!(garbled, Err(Stop::Undecoded(_))), "{garbled:?}");
}

/// A watched run's exit and a watched run that cannot be opened are
/// stepped as the listener's inputs, each told Core its own way.
#[test]
fn a_runs_end_is_stepped_as_the_listeners() {
    let watch = || ToListener::Watch(NonEmpty::new(vec![RUN]).unwrap());
    let mut told = Vec::new();
    for (answer, input) in [
        (ListenerAnswer::Exited(RUN), Input::Exited(RUN)),
        (ListenerAnswer::Unopenable(RUN), Input::Unopenable(RUN)),
    ] {
        let (mut root, mut listener) = pair();
        root.message(&frame(&watch()), NOW).unwrap();
        listener.step(Input::Core(watch()), NOW).unwrap();
        let stepped = root.step(ShellInput::Answered(answer), NOW).unwrap();
        let expected = listener.step(input, NOW).unwrap();
        assert_eq!(text(&stepped), text(&expected));
        told.push(text(&stepped));
    }
    assert_ne!(
        told[0], told[1],
        "an exit and an unopenable run are told apart"
    );
}

/// A desktop registration that failed ends the listener as a failed start;
/// a made one goes on.
#[test]
fn a_failed_registration_ends_the_listener() {
    let mut root = ListenerRoot::<Element>::new(ignored());
    root.start();
    let failed = CallError::Failed(AppFailure::TimedOut);
    let ended = root.step(
        ShellInput::Answered(ListenerAnswer::Registered(Err(failed))),
        NOW,
    );
    assert_eq!(
        ended.map(|effects| text(&effects)),
        Err(ReaderEnd::StartFailed)
    );
    let (mut root, mut listener) = pair();
    let made = root.step(
        ShellInput::Answered(ListenerAnswer::Registered(Ok(()))),
        NOW,
    );
    let expected = listener.step(Input::Registered(Ok(())), NOW).unwrap();
    assert_eq!(made.map(|effects| text(&effects)), Ok(text(&expected)));
}

/// The listener asks for no due, so a due its shell steps is the shell's
/// defect.
#[test]
fn a_due_is_the_shells_defect() {
    let mut root = ListenerRoot::<Element>::new(ignored());
    root.start();
    let due = root.step(ShellInput::Due, NOW);
    assert_eq!(due.map(|effects| text(&effects)), Err(ReaderEnd::Defect));
}
