//! The rig fails a test that leaves an effect, a job or an answer untaken.

use verbatim_protocol::peer::EventKind;
use verbatim_reader_rules_rewrite::rig::{Given, stepping, unopened};

use crate::protocol::rig::Listening;
use crate::protocol::{Did, KEY, READING, first_event, focused, read, root, token};

/// The harness's own check: an effect never taken fails the test at its
/// end.
#[test]
#[should_panic(
    expected = "effects never taken: [Sent(Answer(Answer { number: RequestNumber(10), outcome: Result(Idle), spent: NoWorker }))]"
)]
fn an_effect_never_taken_fails_the_test() {
    let mut listening = Listening::new(&[]);
    listening.barrier(10);
    listening.registered(Ok(()));
}

/// The same for a job given and never taken.
#[test]
#[should_panic(expected = "jobs never answered: 1 never taken, and those of []")]
fn a_job_never_answered_fails_the_test() {
    let mut listening = Listening::started(&[]);
    listening.uia(EventKind::UiaFocus, "focus");
    assert_eq!(listening.did(), first_event(KEY));
}

/// The same for a job the test took, as its worker would, and never
/// answered.
#[test]
#[should_panic(expected = "jobs never answered: 0 never taken, and those of [WorkerId(2)]")]
fn a_job_taken_and_never_answered_fails_the_test() {
    let mut listening = focused();
    listening.steps(3, vec![read(&token(0))]);
    assert_eq!(listening.did(), [Did::Gave(READING, Given::Steps(3))]);
    drop(listening.steps_job(READING, 3, &[root(0)]));
}

/// The same for an ask of the registration thread never answered.
#[test]
#[should_panic(expected = "asks never answered: [RegisterDesktop]")]
fn an_ask_never_answered_fails_the_test() {
    drop(Listening::new(&[]));
}

/// An element dropped on its way strays, and fails the step that dropped
/// it.
#[test]
#[should_panic(expected = "unopened elements were dropped on their way")]
fn an_element_dropped_on_its_way_fails_its_step() {
    stepping(|| drop(unopened("dropped")));
}
