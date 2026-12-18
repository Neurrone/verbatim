//! Which worker runs a call, and how many are given up.

use verbatim_model::WindowHandle;
use verbatim_protocol::peer::batch::{BatchStep, Op, Read, ReadSet, Subject};
use verbatim_protocol::peer::fixtures::request;
use verbatim_protocol::peer::{Answer, CancelReason, FromListener, Outcome, Spent};
use verbatim_reader_rules_rewrite::rig::Given;

use crate::rig::Listening;
use crate::{
    Did, NEXT, PLAIN, READING, focused, job_worked, pong, read, read_by, results, root, token,
};

/// An application's reading workers are abandoned to calls that never return
/// at most twice: a third foreground stop leaves its worker to finish, and
/// the request after waits for it.
#[test]
fn two_workers_of_an_application_are_abandoned_at_most() {
    let mut listening = focused();
    for number in 2..5 {
        listening.steps(number, vec![read(&token(0))]);
        listening.cancel(number, CancelReason::ForegroundStop);
    }
    listening.steps(5, vec![read(&token(0))]);
    assert_eq!(
        listening.did(),
        [
            Did::Gave(READING, Given::Steps(2)),
            Did::Started(NEXT),
            Did::Abandoned(READING),
            Did::Gave(NEXT, Given::Steps(3)),
            Did::Started(NEXT + 1),
            Did::Abandoned(NEXT),
            Did::Gave(NEXT + 1, Given::Steps(4)),
        ]
    );
    listening.ping(6);
    assert_eq!(listening.did(), [pong(6, 2)]);
    listening.hang(READING, 2);
    listening.hang(NEXT, 3);
    let late = listening.steps_job(NEXT + 1, 4, &[root(0)]);
    listening.ran(NEXT + 1, late);
    assert_eq!(listening.did(), [Did::Gave(NEXT + 1, Given::Steps(5))]);
    let mut run = listening.steps_job(NEXT + 1, 5, &[root(0)]);
    let done = read_by(&mut run, NEXT + 1, 0);
    listening.ran(NEXT + 1, run);
    assert_eq!(listening.did(), [results(5, vec![done])]);
}

/// A read of a window as NVDA's plain `Window` names no application's object,
/// so the plain slot's worker, opened at the start and tied to no application,
/// runs it; a hung application's workers cannot hold it
/// (`books/dev/src/explanation/design/focus-in-core.md`, "Objects no
/// application serves").
#[test]
fn a_plain_read_runs_on_the_plain_worker() {
    let mut listening = Listening::started(&[]);
    let plain =
        Op::Read(BatchStep::boxed(Read {
            subject: Subject::<
                verbatim_protocol::peer::CoreRef<verbatim_protocol::peer::PlainWindow>,
            >::plain(WindowHandle::of::<10>())
            .into(),
            set: ReadSet::new(),
        }));
    listening.steps(2, vec![plain]);
    assert_eq!(listening.did(), [Did::Gave(PLAIN, Given::Steps(2))]);
    let run = listening.steps_job(PLAIN, 2, &[]);
    // The test runs none of its steps, so the run is answered refused, by
    // the plain worker.
    listening.ran(PLAIN, run);
    let refused = Did::Sent(FromListener::Answer(Answer {
        number: request(2),
        outcome: Outcome::Refused,
        spent: Spent::Worker(job_worked()),
    }));
    assert_eq!(listening.did(), [refused]);
}

/// A plain read made while an application's worker is stuck in a call goes to
/// the plain worker and is answered, the stuck worker's request still open
/// (`books/dev/src/explanation/design/focus-in-core.md`, "Objects no
/// application serves").
#[test]
fn a_plain_read_is_answered_while_an_applications_worker_is_stuck() {
    let mut listening = focused();
    listening.steps(2, vec![read(&token(0))]);
    assert_eq!(listening.did(), [Did::Gave(READING, Given::Steps(2))]);
    let mut stuck = listening.steps_job(READING, 2, &[root(0)]);
    let plain =
        Op::Read(BatchStep::boxed(Read {
            subject: Subject::<
                verbatim_protocol::peer::CoreRef<verbatim_protocol::peer::PlainWindow>,
            >::plain(WindowHandle::of::<10>())
            .into(),
            set: ReadSet::new(),
        }));
    listening.steps(3, vec![plain]);
    assert_eq!(listening.did(), [Did::Gave(PLAIN, Given::Steps(3))]);
    let run = listening.steps_job(PLAIN, 3, &[]);
    listening.ran(PLAIN, run);
    let refused = Did::Sent(FromListener::Answer(Answer {
        number: request(3),
        outcome: Outcome::Refused,
        spent: Spent::Worker(job_worked()),
    }));
    assert_eq!(listening.did(), [refused]);
    // The stuck call returns at last, and its request is answered.
    let outcome = read_by(&mut stuck, READING, 0);
    listening.ran(READING, stuck);
    assert_eq!(listening.did(), [results(2, vec![outcome])]);
}
