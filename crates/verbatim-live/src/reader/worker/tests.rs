use std::sync::mpsc;

use verbatim_model::WindowHandle;
use verbatim_model::objects::MsaaIds;
use verbatim_model::property::PropertyId;
use verbatim_process::clock;
use verbatim_protocol::peer::MsaaNodeRef;
use verbatim_protocol::peer::batch::{Batch, Op, Read, ReadSet, Redirect, StepOutcome, Subject};
use verbatim_protocol::peer::fixtures::request;
use verbatim_protocol::peer::{FromListener, Worked};
use verbatim_reader_rules_rewrite::arena::Names;
use verbatim_reader_rules_rewrite::crew::WorkerId;
use verbatim_reader_rules_rewrite::run::Run;
use verbatim_reader_rules_rewrite::worker::{Job, Outcome};

use super::{Done, Posted, ToWorker, run, spawn};
use crate::Lease;
use verbatim_reader_rules_rewrite::platform::Runs;
use verbatim_win32::threads::MayBlock;

/// Two reads of the desktop window's client object's name.
fn reads() -> Job<crate::reader::platform::Element, FromListener> {
    use verbatim_model::objects::objid::CLIENT as OBJID_CLIENT;
    let ids = MsaaIds {
        window: verbatim_win32::window::desktop_window()
            .and_then(WindowHandle::new)
            .expect("the desktop"),
        object: OBJID_CLIENT,
        child: 0,
    };
    let read = || {
        Op::from(Read {
            subject: Subject::<MsaaNodeRef>::event(ids, Redirect::No).into(),
            set: ReadSet::of(&[PropertyId::Name]),
        })
    };
    let batch = Batch::new(vec![read(), read()], Vec::new()).expect("a batch");
    Job::Steps(Run::new(
        request(1),
        None,
        batch,
        verbatim_protocol::peer::fixtures::TRACE,
    ))
}

/// What worker 7 answers for the reads, with its lease held or let go
/// before they run, and the job's figures.
fn ran(
    held: bool,
) -> (
    Outcome<crate::reader::platform::Element, FromListener>,
    Worked,
) {
    let (lease, leased) = Lease::new();
    let (to, jobs) = mpsc::channel();
    let (answers, answered) = mpsc::channel();
    let send = move |id: WorkerId, outcome| answers.send((id, outcome)).expect("the test waits");
    let thread = spawn(
        WorkerId::mint(7),
        Runs::Listener,
        leased,
        jobs,
        send,
        verbatim_recording::recorder::unrecorded(),
    )
    .expect("a thread");
    let lease = held.then_some(lease);
    let before = clock::now_us();
    to.send(Posted::Stamped(Box::new(
        verbatim_recording::recorder::unrecorded().send(ToWorker::Job(reads(), Names::new())),
    )))
    .expect("the worker waits");
    let (id, done) = answered.recv().expect("an answer");
    let after = clock::now_us();
    assert_eq!(id, WorkerId::mint(7));
    let Done::Ran(outcome, worked) = done else {
        panic!("{done:?}");
    };
    // The job is timed on the run's clock, inside the test's own reads.
    assert!(worked.began().0 >= before, "{worked:?} before {before}");
    assert!(worked.ended().0 <= after, "{worked:?} after {after}");
    to.send(Posted::Stamped(Box::new(
        verbatim_recording::recorder::unrecorded().send(ToWorker::End(Outcome::Done)),
    )))
    .expect("the worker waits");
    thread.join().expect("the worker ends");
    drop(lease);
    (outcome, worked)
}

/// A worker whose lease the root let go of makes none of its job's calls:
/// its run stops at its first step's first call, which no step answers,
/// and the same job with the lease held reads the desktop's client object.
#[test]
fn an_abandoned_worker_makes_no_further_call() {
    let (refused, worked) = ran(false);
    assert_eq!(worked.calls(), 0, "a refused call is not made");
    let Outcome::Abandoned(run) = refused else {
        panic!("{refused:?}");
    };
    assert_eq!(run.place(), 0, "no step is answered");
    let (held, worked) = ran(true);
    assert!(worked.calls() >= 2, "each read makes its calls: {worked:?}");
    let Outcome::Ran(run) = held else {
        panic!("{held:?}");
    };
    let held = run.finish();
    assert!(
        held.iter().all(|step| matches!(step, StepOutcome::Done(_))),
        "{held:?}"
    );
}

/// What a worker writes as it runs a job shows the trace the job was asked
/// for.
#[test]
fn a_jobs_lines_show_the_trace_that_asked() {
    let lines = MayBlock::spawn("working".to_owned(), |may_block| {
        let (_lease, leased) = Lease::new();
        let (to, jobs) = mpsc::channel();
        let recorder = verbatim_recording::recorder::unrecorded();
        for message in [
            ToWorker::Job(reads(), Names::new()),
            ToWorker::End(Outcome::Done),
        ] {
            to.send(Posted::Stamped(Box::new(recorder.send(message))))
                .expect("the test holds its end");
        }
        let worker = (Runs::Listener, leased);
        let ((), lines) = verbatim_test_log::logged(|| {
            run(
                WorkerId::mint(7),
                worker,
                &jobs,
                &|_, _| {},
                may_block,
                recorder,
            );
        });
        lines
    })
    .expect("a thread")
    .join()
    .expect("the worker's thread");
    let trace = verbatim_protocol::peer::fixtures::TRACE;
    assert!(
        lines.iter().all(|line| line.trace == Some(trace)),
        "{lines:?}"
    );
    let last = lines.last().map(|line| line.message.as_str());
    assert_eq!(last, Some("a job ran"));
}

/// A job that panics is answered `Panicked`, its worker's one word for it;
/// the worker then lets go of a job sent after, which only a defect sends,
/// and ends at its end, its thread joined.
#[test]
fn a_panicking_job_is_answered_panicked_and_its_worker_awaits_its_end() {
    let panics = verbatim_faults::arm(
        verbatim_faults::Fault::ReaderJobPanics,
        |worker: &u64| *worker == 9,
        1,
    );
    let (_lease, leased) = Lease::new();
    let (to, jobs) = mpsc::channel();
    let (answers, answered) = mpsc::channel();
    let send = move |id: WorkerId, done| answers.send((id, done)).expect("the test waits");
    let recorder = verbatim_recording::recorder::unrecorded();
    let thread = spawn(
        WorkerId::mint(9),
        Runs::Listener,
        leased,
        jobs,
        send,
        recorder,
    )
    .expect("a thread");
    for message in [
        ToWorker::Job(reads(), Names::new()),
        ToWorker::Job(reads(), Names::new()),
        ToWorker::End(Outcome::Done),
    ] {
        to.send(Posted::Stamped(Box::new(recorder.send(message))))
            .expect("the worker waits");
    }
    thread.join().expect("the worker ends, not unwound");
    let words: Vec<_> = answered.try_iter().collect();
    let [(id, Done::Panicked)] = words.as_slice() else {
        panic!("{words:?}");
    };
    assert_eq!(*id, WorkerId::mint(9));
    drop(panics);
}

/// A worker writes its part at its `Checkpoint` item, between jobs, with no
/// `send` or `take` line of the item's own; one queued behind its end is
/// dropped with its channel at its thread's end, its part unwritten.
#[test]
fn a_worker_writes_its_part_at_its_item_and_none_queued_behind_its_end() {
    use verbatim_recording::ids::{LogId, ReaderRole};
    use verbatim_recording::line::{Checkpoint, Kind, Part, Sent, Take};
    let memory = verbatim_recording::memory::Memory::start(LogId::Reader {
        role: ReaderRole::Listener,
        pid: std::num::NonZeroU32::MIN,
        generation: std::num::NonZeroU32::MIN,
        peer: std::num::NonZeroU64::MIN,
    })
    .expect("the test's recorder");
    let memory: &'static verbatim_recording::memory::Memory = Box::leak(Box::new(memory));
    let recorder = memory.recorder;
    let (lease, leased) = Lease::new();
    let (to, jobs) = mpsc::channel();
    let thread = spawn(
        WorkerId::mint(5),
        Runs::Listener,
        leased,
        jobs,
        |_, _| {},
        recorder,
    )
    .expect("a thread");
    for posted in [
        Posted::Stamped(Box::new(
            recorder.send(ToWorker::Job(reads(), Names::new())),
        )),
        Posted::Checkpoint,
        Posted::Stamped(Box::new(recorder.send(ToWorker::End(Outcome::Done)))),
        Posted::Checkpoint,
    ] {
        to.send(posted).expect("the worker waits");
    }
    thread.join().expect("the worker ends");
    assert!(
        to.send(Posted::Checkpoint).is_err(),
        "the channel holds no item past its thread's end"
    );
    drop(lease);
    let log = memory.log().expect("the log loads");
    let kinds: Vec<&Kind> = log.lines.iter().map(|line| &line.line.kind).collect();
    let parts: Vec<&Part> = kinds
        .iter()
        .filter_map(|kind| {
            if let Kind::Checkpoint(Checkpoint { part, .. }) = kind {
                Some(part)
            } else {
                None
            }
        })
        .collect();
    let [Part::Worker { worker: 5, .. }] = parts.as_slice() else {
        panic!("one part of worker 5's: {parts:?}");
    };
    let sends = kinds
        .iter()
        .filter(|kind| matches!(kind, Kind::Send(Sent::Hand(_))))
        .count();
    let takes = kinds
        .iter()
        .filter(|kind| matches!(kind, Kind::Take(Take::Line(_))))
        .count();
    assert_eq!((sends, takes), (2, 2), "the job's and the end's alone");
}
