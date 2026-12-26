//! What a barrier waits for, and when it is not answered.

use verbatim_listener_logic_rewrite::{Input, StartFailed};
use verbatim_protocol::peer::{AppFailure, CancelReason, EventKind};
use verbatim_reader_rules_rewrite::platform::CallError;
use verbatim_reader_rules_rewrite::rig::Given;
use verbatim_reader_rules_rewrite::role::ListenerAsks;

use crate::protocol::rig::Listening;
use crate::protocol::{
    CHECK, Did, KEY, NEXT, READING, event, first_event, focus_found, focus_told, focused, idle,
    none_kept, pong, read, read_by, results, root, token,
};

/// A `Barrier` waits for the start's registration, as for any work left.
#[test]
fn a_barrier_waits_for_the_desktop_registration() {
    let mut listening = Listening::new(&[]);
    listening.barrier(2);
    assert_eq!(listening.did(), []);
    listening.registered(Ok(()));
    assert_eq!(listening.did(), [idle(2)]);
}

/// A `Barrier` Core cancelled while the registration is made is not
/// answered.
#[test]
fn a_cancelled_barrier_is_not_answered() {
    let mut listening = Listening::new(&[]);
    listening.barrier(2);
    listening.barrier(3);
    listening.cancel(3, CancelReason::Withdrawn);
    assert_eq!(listening.did(), []);
    listening.registered(Ok(()));
    assert_eq!(listening.did(), [idle(2)]);
}

/// The start's registration failed: the listener cannot hear, and its step
/// says so, for the shell to end it `StartFailed`. The `Barrier` waiting
/// is answered by the pipe's end alone.
#[test]
fn a_failed_desktop_registration_fails_the_start() {
    let mut listening = Listening::new(&[]);
    listening.barrier(2);
    assert_eq!(listening.did(), []);
    let asked = listening.asks.pop_front();
    assert!(
        matches!(asked, Some(ListenerAsks::RegisterDesktop)),
        "{asked:?}"
    );
    let failed = CallError::Failed(AppFailure::TimedOut);
    let failed = listening.step(Input::Registered(Err(failed)));
    assert_eq!(failed, Err(StartFailed));
}

#[test]
fn a_barrier_waits_for_a_registration_and_a_check_and_a_ping_for_nothing() {
    let mut listening = Listening::new(&[]);
    listening.barrier(2);
    listening.ping(3);
    assert_eq!(listening.did(), [pong(3, 0)]);
    listening.registered(Ok(()));
    assert_eq!(listening.did(), [idle(2)]);
    let about = listening.uia(EventKind::UiaFocus, "focus");
    assert_eq!(listening.did(), first_event(KEY));
    listening.barrier(4);
    listening.ping(5);
    assert_eq!(listening.did(), [pong(5, 0)]);
    listening.check(CHECK, (&about, "focus"), &[], &[]);
    listening.checked(CHECK, focus_found(&about, "focus"));
    let told = focus_told(&about, KEY, 0, none_kept());
    assert_eq!(listening.did(), [event(told), idle(4)]);
}

/// A `Barrier` waits for no call Core has cancelled. The late answer of a
/// worker still in use frees what it read; one abandoned ends.
#[test]
fn a_barrier_waits_for_no_call_core_has_cancelled() {
    for reason in [CancelReason::Withdrawn, CancelReason::ForegroundStop] {
        let mut listening = focused();
        listening.steps(2, vec![read(&token(0))]);
        assert_eq!(listening.did(), [Did::Gave(READING, Given::Steps(2))]);
        let mut late = listening.steps_job(READING, 2, &[root(0)]);
        listening.barrier(3);
        assert_eq!(listening.did(), [], "{reason:?}");
        listening.cancel(2, reason);
        let did = match reason {
            CancelReason::Withdrawn => vec![idle(3)],
            CancelReason::ForegroundStop => {
                vec![Did::Started(NEXT), Did::Abandoned(READING), idle(3)]
            }
        };
        assert_eq!(listening.did(), did, "{reason:?}");
        read_by(&mut late, READING, 0);
        listening.ran(READING, late);
        match reason {
            CancelReason::Withdrawn => {
                let release = Did::Gave(READING, Given::Release(1, 0));
                assert_eq!(listening.did(), [release]);
                listening.release(READING, (1, 0));
                assert_eq!(listening.did(), []);
            }
            CancelReason::ForegroundStop => {
                let ended = [
                    Did::Ended(READING),
                    Did::Logged("an abandoned worker's answer"),
                ];
                assert_eq!(listening.did(), ended);
            }
        }
    }
}

/// A `Barrier` Core cancelled while a read runs is never answered; the read
/// still is.
#[test]
fn a_cancelled_barrier_is_never_answered() {
    let mut listening = focused();
    listening.steps(3, vec![read(&token(0))]);
    listening.barrier(4);
    assert_eq!(listening.did(), [Did::Gave(READING, Given::Steps(3))]);
    listening.cancel(4, CancelReason::Withdrawn);
    assert_eq!(listening.did(), []);
    let mut run = listening.steps_job(READING, 3, &[root(0)]);
    let done = read_by(&mut run, READING, 0);
    listening.ran(READING, run);
    assert_eq!(listening.did(), [results(3, vec![done])]);
}
