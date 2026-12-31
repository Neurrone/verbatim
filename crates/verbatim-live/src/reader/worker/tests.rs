use std::sync::mpsc;
use verbatim_recording::recorder::route::Route;

use verbatim_model::WindowHandle;
use verbatim_model::objects::MsaaIds;
use verbatim_model::property::PropertyId;
use verbatim_process::clock;
use verbatim_protocol::peer::MsaaNodeRef;
use verbatim_protocol::peer::batch::{Batch, Op, Read, ReadSet, Redirect, StepOutcome, Subject};
use verbatim_protocol::peer::{FromListener, Worked};
use verbatim_reader_rules::arena::Names;
use verbatim_reader_rules::crew::WorkerId;
use verbatim_reader_rules::run::Run;
use verbatim_reader_rules::shell::Item;
use verbatim_reader_rules::worker::{Job, Outcome};
use verbatim_recording::recorder::testing::TestLines as _;
use verbatim_recording::recorder::{Carrier, carrier};

use super::jobs::{Inbox, channel};
use super::{InTurn, Posted, ToWorker, run, spawn};
use crate::Lease;
use verbatim_reader_rules::platform::Runs;
use verbatim_win32::threads::MayBlock;
use verbatim_windows_calls::api::LiveTurns;

/// What a worker that could not start tells: the test fails.
#[expect(clippy::needless_pass_by_value, reason = "the shape `spawn` takes")]
fn unstarted(_: WorkerId, error: String, _: Inbox<FromListener>, _: &Carrier<carrier::Start>) {
    panic!("the worker did not start: {error}");
}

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
    Job::Steps(Run::of_test(1, batch))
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
    let (answers, answered) = mpsc::channel();
    let send = move |item, _: &InTurn<'_>| {
        answers.send(item).expect("the test waits");
    };
    let (to, thread) = spawn(
        WorkerId::mint(7),
        Runs::Listener,
        leased,
        (send, unstarted),
        verbatim_recording::recorder::unrecorded(),
    )
    .expect("a thread");
    let lease = held.then_some(lease);
    let before = clock::now_us();
    to.post(Posted::Stamped(Box::new(
        verbatim_recording::recorder::unrecorded().send(
            verbatim_recording::recorder::route::Route::RootToWorker(1),
            ToWorker::job(WorkerId::mint(1), reads(), Names::new()),
        ),
    )))
    .expect("the worker waits");
    let told = answered.recv().expect("an answer");
    let after = clock::now_us();
    let Item::Completed(id, outcome, worked) = told else {
        panic!("{told:?}");
    };
    assert_eq!(id, WorkerId::mint(7));
    // The job is timed on the run's clock, inside the test's own reads.
    assert!(worked.began().0 >= before, "{worked:?} before {before}");
    assert!(worked.ended().0 <= after, "{worked:?} after {after}");
    drop(to);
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
        let (to, jobs) = channel().expect("a channel");
        let recorder = verbatim_recording::recorder::unrecorded();
        for message in [
            ToWorker::job(WorkerId::mint(1), reads(), Names::new()),
            ToWorker::end(WorkerId::mint(1), Outcome::Done),
        ] {
            to.post(Posted::Stamped(Box::new(
                recorder.send(Route::RootToWorker(1), message),
            )))
            .expect("the test holds its end");
        }
        let worker = (Runs::Listener, leased);
        let ((), lines) = verbatim_test_log::logged(|| {
            run(
                WorkerId::mint(7),
                worker,
                jobs,
                (&|_, _: &InTurn<'_>| {}, unstarted),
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
    let (answers, answered) = mpsc::channel();
    let recorder = verbatim_recording::recorder::unrecorded();
    let send = move |item, _: &InTurn<'_>| {
        let held = LiveTurns::of_thread(crate::System, Carrier::of(recorder)).is_err();
        assert!(held, "the worker's thread holds its own turns");
        answers.send(item).expect("the test waits");
    };
    let (to, thread) = spawn(
        WorkerId::mint(9),
        Runs::Listener,
        leased,
        (send, unstarted),
        recorder,
    )
    .expect("a thread");
    for message in [
        ToWorker::job(WorkerId::mint(1), reads(), Names::new()),
        ToWorker::job(WorkerId::mint(1), reads(), Names::new()),
        ToWorker::end(WorkerId::mint(1), Outcome::Done),
    ] {
        to.post(Posted::Stamped(Box::new(
            recorder.send(Route::RootToWorker(1), message),
        )))
        .expect("the worker waits");
    }
    thread.join().expect("the worker ends, not unwound");
    let words: Vec<_> = answered.try_iter().collect();
    let [Item::Panicked(id)] = words.as_slice() else {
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
    use verbatim_recording::line::{Apartment, Checkpoint, Kind, Part, PartName, Sent, Take};
    let memory = verbatim_recording::memory::Memory::start(LogId::Reader {
        role: ReaderRole::Listener,
        pid: std::num::NonZeroU32::MIN,
        generation: std::num::NonZeroU32::MIN,
        peer: std::num::NonZeroU64::MIN,
    })
    .expect("the test's recorder");
    let memory: &'static verbatim_recording::memory::Memory = Box::leak(Box::new(memory));
    let recorder = memory.recorder;
    let root = recorder
        .root_part(vec![PartName::Worker { worker: 5 }])
        .expect("written");
    let (lease, leased) = Lease::new();
    let (to, thread) = spawn(
        WorkerId::mint(5),
        Runs::Listener,
        leased,
        (|_, _: &InTurn<'_>| {}, unstarted),
        recorder,
    )
    .expect("a thread");
    for posted in [
        Posted::Stamped(Box::new(recorder.send(
            Route::RootToWorker(1),
            ToWorker::job(WorkerId::mint(1), reads(), Names::new()),
        ))),
        Posted::Checkpoint(root),
        Posted::Stamped(Box::new(recorder.send(
            Route::RootToWorker(1),
            ToWorker::end(WorkerId::mint(1), Outcome::Done),
        ))),
        Posted::Checkpoint(root),
    ] {
        to.post(posted).expect("the worker waits");
    }
    thread.join().expect("the worker ends");
    assert!(
        to.post(Posted::Checkpoint(root)).is_err(),
        "the channel holds no item past its thread's end"
    );
    drop(lease);
    let log = memory.log().expect("the log loads");
    let kinds: Vec<&Kind> = log.lines.iter().map(|line| &line.line.kind).collect();
    let starts: Vec<_> = (kinds.iter())
        .filter_map(|kind| {
            if let Kind::Thread(start) = kind {
                Some((start.name.as_deref(), start.apartment))
            } else {
                None
            }
        })
        .collect();
    let started = (Some("verbatim-worker-5"), Apartment::Sta);
    assert!(starts.contains(&started), "{starts:?}");
    let calls: Vec<String> = (kinds.iter())
        .filter_map(|kind| match kind {
            Kind::Typed(typed) if typed.0.is_outside() => Some(typed.0.kind()),
            Kind::Over(_) => Some("over".to_owned()),
            _ => None,
        })
        .collect();
    let at = |line: &str| calls.iter().position(|call| call == line);
    let order = [
        at("outside apartment join_sta"),
        at("outside client make"),
        at("over"),
        at("outside client end"),
        at("outside apartment leave"),
    ];
    assert!(
        order.is_sorted_by(|before, after| before.is_some() && before < after),
        "the thread's start and end, around its loop: {calls:?}"
    );
    let parts: Vec<&Part> = kinds
        .iter()
        .filter_map(|kind| {
            if let Kind::Checkpoint(Checkpoint { part, .. }) = kind {
                part.root().is_some().then_some(part)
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
        .filter(|kind| matches!(kind, Kind::Send(Sent::Hand { .. })))
        .count();
    let takes = kinds
        .iter()
        .filter(|kind| matches!(kind, Kind::Take(Take::Line(_))))
        .count();
    assert_eq!((sends, takes), (2, 2), "the job's and the end's alone");
}

/// A worker's cached read after its part is written replays with no miss
/// from the reader's start, which makes no checkpoint item: the part holds
/// the call caches and the worker keeps them, so the live worker reuses
/// the cache request the replayed one reuses
/// (`books/dev/src/explanation/design/dumps.md`, "What is saved"). A worker
/// restored from the part makes the read alike: the live cache holds a clone of
/// the request, which the part names, as the live read after it does, by the
/// request's own id.
#[test]
fn a_cached_read_after_a_workers_part_replays_with_no_miss() {
    use std::cell::RefCell;
    use std::num::{NonZeroU32, NonZeroU64};
    use std::rc::Rc;

    use verbatim_reader_rules::platform::{Platform, ReadsBy, ReplayMayBlock};
    use verbatim_reader_rules::saved::Saved;
    use verbatim_reader_rules::worker::Worker;
    use verbatim_recording::ids::{LogId, ReaderRole};
    use verbatim_recording::line::{Checkpoint, Kind, Part, PartName};
    use verbatim_recording::memory::Memory;
    use verbatim_recording::recorder::route::Route;
    use verbatim_scenario_replay::judge::Judge;
    use verbatim_scenario_replay::recording::Process;
    use verbatim_scenario_replay::world::{Turns, World};
    use verbatim_windows_calls::api::Replayed;
    use verbatim_windows_calls::api::uia::UiaPropertyId;

    const NAME: [UiaPropertyId; 1] = [verbatim_windows_calls::api::uia::numbers::property::NAME];
    let runs = Runs::Outpost(ReadsBy::Calls);
    let desktop = verbatim_win32::window::desktop_window()
        .and_then(WindowHandle::new)
        .expect("the desktop");
    let memory = Memory::start(LogId::Reader {
        role: ReaderRole::Outpost,
        pid: NonZeroU32::MIN,
        generation: NonZeroU32::MIN,
        peer: NonZeroU64::MIN,
    })
    .expect("a memory recorder");
    let recorder = memory.recorder;
    let root = recorder
        .root_part(vec![PartName::Worker { worker: 1 }])
        .expect("written");
    let next = recorder.send(Route::RootToWorker(1), "Next");
    MayBlock::spawn("cached".to_owned(), move |may_block| {
        let sta = verbatim_win32::threads::Sta::join().expect("the apartment");
        let (lease, leased) = Lease::new();
        let platform =
            crate::reader::platform::worker(sta, runs, leased, recorder).expect("a platform");
        let mut worker = Worker::new(WorkerId::mint(1), platform, may_block.clone());
        drop(
            worker
                .platform
                .connecting()
                .expect("an outpost\'s")
                .window_element(desktop, &NAME),
        );
        super::checkpoint(WorkerId::mint(1), root, Some(worker.checkpoint()), recorder);
        // A part is written between two jobs, so the read is the next one's.
        recorder.take(next);
        drop(
            worker
                .platform
                .connecting()
                .expect("an outpost\'s")
                .window_element(desktop, &NAME),
        );
        crate::reader::platform::end(worker.end()).leave();
        drop(lease);
    })
    .expect("a thread")
    .join()
    .expect("the worker's thread");
    let process = Rc::new(Process::of(memory.log().expect("the log loads")));
    let thread = *process.threads.keys().last().expect("the worker's thread");
    let judge = Rc::new(RefCell::new(Judge::default()));
    let world = || {
        let mut world = World::new(Rc::clone(&process), Rc::clone(&judge));
        world.from_start(thread);
        world
    };
    let next = process
        .lines
        .iter()
        .position(|line| matches!(line.kind, Kind::Take(_)));
    let next = next.expect("the next job's take");
    let turns = |world: &Rc<RefCell<World>>| Replayed::new(Turns(Rc::clone(world)));
    let started = Rc::new(RefCell::new(world()));
    let mut replayed = Platform::new(turns(&started), runs);
    // The replay makes no checkpoint item, so it writes no part between them.
    let _read = replayed
        .connecting()
        .expect("an outpost\'s")
        .window_element(desktop, &NAME);
    assert!(started.borrow_mut().enter(thread, next));
    let _read = replayed
        .connecting()
        .expect("an outpost\'s")
        .window_element(desktop, &NAME);
    assert_eq!(judge.borrow().misses, Vec::<String>::new());

    let part = process
        .lines
        .iter()
        .find_map(|line| {
            if let Kind::Checkpoint(Checkpoint {
                part: Part::Worker { state, .. },
                ..
            }) = &line.kind
            {
                Some(Saved::from_text(state.text().to_owned()))
            } else {
                None
            }
        })
        .expect("the worker's part");
    let world = Rc::new(RefCell::new(World::new(
        Rc::clone(&process),
        Rc::clone(&judge),
    )));
    let cloned = process
        .lines
        .iter()
        .find_map(|line| {
            if let Kind::Copy(copied) = &line.kind {
                Some(copied.object)
            } else {
                None
            }
        })
        .expect("the request's clone, which the cache keeps");
    assert!(
        part.as_str().contains(&format!("\"{cloned}\"")),
        "the part names the request: {part:?}"
    );
    let mut restored = Worker::restore(
        WorkerId::mint(1),
        turns(&world),
        runs,
        ReplayMayBlock,
        &part,
    )
    .expect("a worker's part");
    world.borrow_mut().start_at(next);
    assert!(world.borrow_mut().enter(thread, next));
    let _read = restored
        .platform
        .connecting()
        .expect("an outpost\'s")
        .window_element(desktop, &NAME);
    assert_eq!(judge.borrow().misses, Vec::<String>::new());
}
