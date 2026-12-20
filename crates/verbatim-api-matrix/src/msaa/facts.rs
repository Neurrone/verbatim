//! How a worker's MSAA call held in the application ends when it is
//! cancelled through COM (`verbatim_live::reader::worker::cancel`): at its
//! abandonment, again every 50 ms after, and at the reader's clean end;
//! and what enabling cancellation costs each call.

use std::sync::mpsc;
use std::time::{Duration, Instant};

use verbatim_live::reader::worker::cancel::{Cancelling, WorkerThread, end_all};
use verbatim_live::reader::worker::{Done, Lease, ToWorker, spawn};
use verbatim_model::property::PropertyId;
use verbatim_protocol::peer::fixtures::{TRACE, request};
use verbatim_protocol::peer::{FromOutpost, Time};
use verbatim_reader_rules_rewrite::arena::Names;
use verbatim_reader_rules_rewrite::crew::WorkerId;
use verbatim_reader_rules_rewrite::platform::{ReadsBy, Runs};
use verbatim_reader_rules_rewrite::run::Run;
use verbatim_recording::recorder::{Stamped, unrecorded};

use crate::common::{Api, CLIENT, Child, Job, MockApp, Outcome, WAIT, batch, msaa_child, read};
use crate::messages::object;

/// How soon a cancelled call's job answers: a cancel ends a call through
/// a proxy within a millisecond, and a call needing a second cancel within
/// one interval of re-cancels more (`RECANCEL`).
const ENDS_WITHIN: Duration = Duration::from_millis(100);

/// How long a test waits for a call no cancel has ended, which shows it is
/// still held: four times [`ENDS_WITHIN`].
const STILL_HELD: Duration = Duration::from_millis(400);

/// A product worker on a thread of its own whose job's call mockapp holds:
/// the job reads the name of mockapp's text field, an object the worker
/// kept from a job before.
struct HeldCall {
    app: MockApp,
    thread: WorkerThread,
    lease: Lease,
    jobs: mpsc::Sender<Stamped<ToWorker<FromOutpost>>>,
    /// Each job's outcome, and when it was answered.
    answered: mpsc::Receiver<(Instant, Outcome)>,
    /// The provider method held.
    method: String,
}

impl HeldCall {
    /// The worker, its job's call held. The job before reads the text
    /// field's `set`: with none, the object's proxy is still unused when
    /// the held call is made.
    fn start(set: &[PropertyId]) -> Self {
        let mut app = MockApp::start(Api::Msaa);
        let (lease, leased) = Lease::new();
        let (jobs, taken) = mpsc::channel();
        let (answers, answered) = mpsc::channel();
        let done = move |_: WorkerId, done: Done<FromOutpost>| match done {
            Done::Ran(outcome, _) => {
                let _ = answers.send((Instant::now(), outcome));
            }
            Done::Unstarted(error) => panic!("the worker did not start: {error}"),
            // Logged as a defect; no answer comes, which fails the wait.
            Done::Panicked => {}
        };
        let runs = Runs::Outpost(ReadsBy::Calls);
        let thread = spawn(WorkerId::mint(2), runs, leased, taken, done, unrecorded())
            .expect("a worker thread");
        let notes = msaa_child(app.window(), Child::Notes.place().0);
        let send = |job: Job| {
            jobs.send(unrecorded().send(ToWorker::Job(job, Names::new())))
                .expect("the worker waits");
        };
        send(Job::Steps(Run::new(
            request(1),
            None,
            batch(vec![read(notes, set)]),
            TRACE,
        )));
        let (_, Outcome::Ran(first)) = answered.recv_timeout(WAIT).expect("the worker answers")
        else {
            panic!("the text field was not read");
        };
        let kept = object(first.finish().first().expect("the read's outcome"));
        app.hold();
        let name = read(&kept, &[PropertyId::Name]);
        send(Job::Steps(Run::new(
            request(2),
            None,
            batch(vec![name]),
            TRACE,
        )));
        let method = app.held();
        Self {
            app,
            thread,
            lease,
            jobs,
            answered,
            method,
        }
    }

    /// The root abandons the worker: its lease dropped and its call
    /// cancelled at once, then, when `again`, every `RECANCEL` after, as
    /// the reader's main thread cancels it. Gives how long after the first
    /// cancel the job answered, or none within [`STILL_HELD`].
    fn abandoned(&mut self, again: bool) -> Option<Duration> {
        let origin = Instant::now();
        let now = || Time(u64::try_from(origin.elapsed().as_micros()).expect("a short test"));
        drop(std::mem::replace(&mut self.lease, Lease::new().0));
        let mut cancelling = Cancelling::begin(&self.thread, now());
        loop {
            let left = STILL_HELD.checked_sub(origin.elapsed())?;
            let wait = if again {
                let due = cancelling.at(&self.thread, now());
                Duration::from_micros(due.0.saturating_sub(now().0)).min(left)
            } else {
                left
            };
            match self.answered.recv_timeout(wait) {
                Ok((at, _)) => return Some(at.duration_since(origin)),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => panic!("the worker ended unanswered"),
            }
        }
    }

    /// Lets mockapp's held call go, and ends the worker.
    fn end(self) {
        let Self {
            mut app,
            thread,
            lease,
            jobs,
            answered,
            ..
        } = self;
        app.release();
        drop(lease);
        // Its job answers once its call returns, if it has not already.
        let _ = answered.recv_timeout(WAIT);
        jobs.send(unrecorded().send(ToWorker::End(
            verbatim_reader_rules_rewrite::worker::Outcome::Done,
        )))
        .expect("the worker waits");
        thread.join().expect("the worker ends, not unwound");
    }
}

/// An abandoned worker's call through a proxy already used is ended by
/// the cancel made at its abandonment, and its job answers within
/// [`ENDS_WITHIN`]; with no cancel it is still held after [`STILL_HELD`].
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn an_abandoned_workers_call_ends_at_its_cancel() {
    let mut held = HeldCall::start(&[PropertyId::Name]);
    // A read's first call is the role, which every read makes.
    assert_eq!(held.method, "AccRole");
    let ended = held.abandoned(false);
    held.end();
    let ended = ended.expect("the job answered");
    println!("RESULT answered {ended:?} after the cancel");
    assert!(ended < ENDS_WITHIN, "answered {ended:?} after the cancel");
}

/// A proxy's first call is two COM calls, `accParent` then the one asked
/// for, and the first cancel ends only the first: with no cancel after it
/// the call is still held after [`STILL_HELD`], and cancelled again every
/// `RECANCEL` it ends within [`ENDS_WITHIN`].
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn a_call_the_first_cancel_does_not_end_ends_at_the_next() {
    let mut once = HeldCall::start(&[]);
    assert_eq!(once.method, "AccParent");
    let after_one = once.abandoned(false);
    once.end();
    assert_eq!(after_one, None, "one cancel ended the call");
    let mut again = HeldCall::start(&[]);
    assert_eq!(again.method, "AccParent");
    let ended = again.abandoned(true);
    again.end();
    let ended = ended.expect("the job answered");
    println!("RESULT answered {ended:?} after the first of the cancels");
    assert!(
        ended < ENDS_WITHIN,
        "answered {ended:?} after the first cancel"
    );
}

/// At the reader's clean end every worker's lease is dropped and its end
/// sent, and its call cancelled until its thread ends: the held call's job
/// answers within [`ENDS_WITHIN`], and the thread ends too, though the
/// release of the object it kept is a call the held application answers
/// only once cancelled.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn at_the_clean_end_a_workers_held_call_ends() {
    for set in [&[PropertyId::Name][..], &[]] {
        let held = HeldCall::start(set);
        let HeldCall {
            mut app,
            thread,
            lease,
            jobs,
            answered,
            method,
        } = held;
        drop(lease);
        jobs.send(unrecorded().send(ToWorker::End(
            verbatim_reader_rules_rewrite::worker::Outcome::Done,
        )))
        .expect("the worker waits");
        let origin = Instant::now();
        // On a thread of its own, so that a call no cancel ends fails the
        // test within a bound rather than holding it.
        let (ending, ended) = mpsc::channel();
        let _ending = std::thread::spawn(move || {
            end_all(vec![thread]);
            let _ = ending.send(origin.elapsed());
        });
        let joined = ended.recv_timeout(STILL_HELD);
        app.release();
        let joined = joined.unwrap_or_else(|_| panic!("{method}: the thread was still running"));
        let (at, _) = answered
            .try_recv()
            .expect("the job answered before the end");
        let ended = at.duration_since(origin);
        println!("RESULT {method}: answered {ended:?}, the thread ended {joined:?}");
        assert!(
            ended < ENDS_WITHIN,
            "{method}: answered {ended:?} after the end began"
        );
        assert!(
            joined < ENDS_WITHIN * 2,
            "{method}: the thread ended {joined:?} after"
        );
    }
}

/// What enabling cancellation costs each MSAA call through a proxy: 1,000
/// `accName` reads of mockapp's window's client object on a thread that
/// enabled it and on one that did not, in turn, six rounds each. Each
/// thread reads through its own proxy. Run in a release build:
/// `cargo test --release -p verbatim-api-matrix -- --ignored msaa::facts::enabling`.
/// Measured on the x64 development machine in three release runs (Claude,
/// 2026-12-20): medians of 99 to 106 ms without and 117 to 128 ms with,
/// 18 to 26 microseconds a call, about a fifth; pinned below half again.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn enabling_cancellation_costs_each_call_little() {
    let app = MockApp::start(Api::Msaa);
    let window = isize::from(app.window());
    let reads = |enabled: bool| {
        std::thread::spawn(move || {
            let mta = verbatim_win32::threads::Mta::join().expect("the apartment");
            if enabled {
                verbatim_win32::cancel::enable_call_cancellation().expect("enabled");
            }
            let object = verbatim_ia2::Accessible::of_event(window, CLIENT, 0).expect("the object");
            let name = || {
                object
                    .text_field(verbatim_ia2::TextField::Name)
                    .expect("its name")
            };
            let _ = name();
            let begun = Instant::now();
            for _ in 0..1_000 {
                let _ = name();
            }
            let took = begun.elapsed();
            drop(object);
            mta.leave();
            took
        })
        .join()
        .expect("the reads")
    };
    let mut disabled = Vec::new();
    let mut enabled = Vec::new();
    for _ in 0..6 {
        disabled.push(reads(false));
        enabled.push(reads(true));
    }
    disabled.sort();
    enabled.sort();
    let median = |taken: &[Duration]| (taken[2] + taken[3]) / 2;
    let (without, with) = (median(&disabled), median(&enabled));
    println!(
        "RESULT 1,000 accName: without {disabled:?}, median {without:?}; with {enabled:?}, median {with:?}"
    );
    let per_call = with.saturating_sub(without) / 1_000;
    println!("RESULT the cost per call: {per_call:?}");
    drop(app);
    assert!(
        with < without * 3 / 2,
        "enabled cancellation took {with:?} against {without:?}"
    );
}
