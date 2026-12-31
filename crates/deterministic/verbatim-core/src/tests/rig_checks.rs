//! The rig fails a test that leaves a step, a decision or an end unread.

use std::time::Duration;

use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_protocol::peer::end::{ChildEnd, ReaderEnd};
use verbatim_protocol::peer::{Outcome, PropertySet, Time};

use super::APP;
use super::inputs::{ask, control_of, has, says};
use super::rig::Rig;
use crate::features::FocusedRead;
use crate::probe::Job;
use crate::{Cx, Defect, Input, Peer};

/// The rig's own check: a step whose effects no assertion read fails the
/// test when the rig ends.
#[test]
#[should_panic(expected = "steps whose effects no assertion read")]
fn a_step_whose_effects_went_unasserted_fails_at_the_rigs_end() {
    let mut rig = Rig::with(&[APP]);
    drop(rig.probe(|cx| ask(cx, APP, 1)));
}

/// The rig's own check: a decision no assertion read fails the test when
/// the rig ends.
#[test]
#[should_panic(expected = "decisions, outpost endings and expected defects no test read")]
fn a_decision_no_test_read_fails_at_the_rigs_end() {
    let mut rig = Rig::listening_with(&[]);
    let listener = rig.generation(Peer::Listener);
    assert_eq!(rig.step(Input::PipeEnded(listener)), ["close gone"]);
    assert_eq!(rig.ended(), [""; 0]);
}

/// And an outpost's ending no assertion read.
#[test]
#[should_panic(expected = "decisions, outpost endings and expected defects no test read")]
fn an_outpost_ending_no_test_read_fails_at_the_rigs_end() {
    let mut rig = Rig::with(&[APP]);
    let outpost = rig.generation(APP);
    rig.lingering.insert(outpost);
    assert_eq!(rig.step(Input::PipeEnded(outpost)), ["close gone"]);
    let closed = ChildEnd::Deliberate(ReaderEnd::PipeClosed);
    rig.step(Input::Exited(outpost, closed)).nothing();
    assert_eq!(
        rig.decided(),
        ["ended 40.1", "exited 40.1 Deliberate(PipeClosed)"]
    );
}

/// And a defect a test expected that never came.
#[test]
#[should_panic(expected = "decisions, outpost endings and expected defects no test read")]
fn an_expected_defect_that_never_came_fails_at_the_rigs_end() {
    let mut rig = Rig::with(&[APP]);
    rig.defects
        .push(Defect::WroteMalformed(rig.generation(APP)));
    assert_eq!(rig.decided(), [""; 0]);
    assert_eq!(rig.ended(), [""; 0]);
}

/// And a report a test expected, of a fact carried across a commit, that never
/// came.
#[test]
#[should_panic(expected = "reports of facts carried across a commit")]
fn an_expected_report_of_a_carried_fact_that_never_came_fails_at_the_rigs_end() {
    let mut rig = Rig::new();
    rig.carried = 1;
}

/// A step that drops a launched child's open pipe with nothing done to it fails.
#[test]
#[should_panic(expected = "Core dropped a launched child's open pipe undischarged")]
fn a_step_that_drops_an_open_pipe_fails() {
    let mut rig = Rig::with(&[APP]);
    let outpost = rig.generation(APP);
    rig.does(move |_cx| super::rig::stray(outpost)).nothing();
}

/// A wake Core asked for at a time already past fails.
#[test]
#[should_panic(expected = "a wake in the past")]
fn a_wake_in_the_past_fails() {
    const SOON: Duration = Duration::from_micros(10);
    let mut rig = Rig::new();
    rig.does(|cx| cx.run_ahead_after(SOON, || says("late")))
        .nothing();
    rig.now = Time(rig.now.0 + 20);
    assert_eq!(rig.pass(Duration::ZERO), ["say late"]);
}

/// And a wake that leaves another at its own time fails, but for the first at a
/// time: a job that has itself run again at once wakes Core for ever.
#[test]
#[should_panic(expected = "a needless wake")]
fn a_wake_that_leaves_another_at_its_time_fails() {
    /// Runs `next` at its own time.
    fn before(next: fn() -> Job) -> Job {
        Job::new("before", move |mut cx: Cx| async move {
            cx.run_ahead_after(Duration::ZERO, next);
            Ok(())
        })
    }
    let mut rig = Rig::new();
    let first = || before(|| before(|| says("last")));
    rig.does(move |cx| cx.run_ahead_after(Duration::ZERO, first))
        .nothing();
    assert_eq!(rig.pass(Duration::ZERO), ["say last"]);
}

/// A message of a request no longer open fails unless the test calls it
/// late.
#[test]
#[should_panic(expected = "a message of a request open only when the test does not call it late")]
fn a_late_message_the_test_did_not_call_late_fails() {
    let mut rig = Rig::with(&[APP]);
    assert_eq!(rig.probe(|cx| ask(cx, APP, 1)), ["ask 40 Activate"]);
    assert_eq!(rig.answer(APP, Outcome::NotThere), ["say NotThere"]);
    drop(rig.answer(APP, Outcome::NotThere));
}

/// And a message the test calls late fails when its request is open.
#[test]
#[should_panic(expected = "a message of a request open only when the test does not call it late")]
fn an_open_message_the_test_called_late_fails() {
    let mut rig = Rig::with(&[APP]);
    assert_eq!(rig.probe(|cx| ask(cx, APP, 1)), ["ask 40 Activate"]);
    drop(rig.late().answer(APP, Outcome::NotThere));
}

/// A test's control read answers every property of the set, and parses.
#[test]
fn a_control_read_is_one_its_set_parses() {
    let values = control_of(
        1,
        [has(
            PropertyId::States,
            PropertyValue::States(verbatim_model::StateSet::new()),
        )],
    );
    assert_eq!(values.0.len(), FocusedRead::PROPERTIES.len());
    assert!(FocusedRead::parse(values).is_ok());
}

/// And a value the set does not read fails the test that gives it.
#[test]
#[should_panic(expected = "values the set does not read")]
fn a_control_read_given_a_value_its_set_does_not_read_fails() {
    drop(control_of(
        1,
        [has(PropertyId::ChildCount, PropertyValue::Count(3))],
    ));
}

/// A step earlier than the last fails, which no clock gives.
#[test]
#[should_panic = "a step earlier than the last"]
fn the_rig_refuses_a_step_back_in_time() {
    let mut rig = Rig::new();
    rig.pass(Duration::from_micros(10)).nothing();
    rig.step(Input::Time).nothing();
    rig.now = Time(rig.now.0 - 5);
    drop(rig.step(Input::Time));
}

/// A step that did nothing needs no assertion.
#[test]
fn a_step_that_did_nothing_needs_no_assertion() {
    let mut rig = Rig::new();
    drop(rig.pass(Duration::ZERO));
}
