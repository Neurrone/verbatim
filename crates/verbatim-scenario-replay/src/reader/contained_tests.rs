//! A worker's panic the live reader contained, in the replay: a recording
//! whose worker's job panicked and whose reader went on replays past the
//! panic, and a panic the recording does not hold still fails the replay.
//!
//! The listener's log is written through the recorder's own calls, on a
//! main thread and a worker's thread, in the order and with the contents
//! the live shell writes them (`verbatim-live`'s shell and worker tests
//! show it writes them): Core's messages as their `receive` lines, each
//! step's clock read, the job's `send` with the content the real root gave
//! its worker on a bench, the worker's `take`, the `panic` line of a real
//! panic at the job's fault point, the worker's `send` of `Panicked`, the
//! main thread's `take` of it, and each write to Core.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::num::{NonZeroU32, NonZeroU64};
use std::rc::Rc;

use verbatim_core_rewrite::ToChild;
use verbatim_model::WindowHandle;
use verbatim_protocol::peer::batch::{Batch, BatchStep, ListenerBatch, Op, Read, ReadSet, Subject};
use verbatim_protocol::peer::fixtures::{TRACE, request};
use verbatim_protocol::peer::{
    Addressed, Answer, Ask, FromListener, Handled, HeldView, ListenerAsk, ListenerResult, Outcome,
    PeerGeneration, RequestNumber, ToListener,
};
use verbatim_reader_rules_rewrite::bench::Element;
use verbatim_reader_rules_rewrite::crew::WorkerId;
use verbatim_reader_rules_rewrite::shell::Item;
use verbatim_recording::ids::{Dir, LogId, PipeId, PipePlace, ReaderRole, ThreadNo};
use verbatim_recording::line::{Apartment, Backtrace, Kind};
use verbatim_recording::memory::Memory;
use verbatim_recording::start::Start;

use super::Reader;
use crate::caught::catching;
use crate::judge::Judge;
use crate::recording::Process;
use crate::world::World;

/// The listener's log.
const LISTENER: LogId = LogId::Reader {
    role: ReaderRole::Listener,
    pid: NonZeroU32::MIN,
    generation: NonZeroU32::MIN,
    peer: NonZeroU64::MIN,
};

/// The place `place` on the listener's pipe `dir`.
fn on_pipe(dir: Dir, place: u32) -> PipePlace {
    PipePlace {
        pipe: PipeId {
            child: LISTENER,
            dir,
        },
        place: NonZeroU32::new(place).unwrap(),
    }
}

/// What Core holds, as it tells the listener.
fn held() -> HeldView {
    HeldView {
        handled: Handled::NoneYet,
        ids: BTreeSet::new(),
    }
}

/// Core's request `number`: a read of window 10 as NVDA's plain `Window`,
/// which the plain worker runs.
fn plain_read(number: u64) -> ToListener {
    let read =
        Op::Read(BatchStep::boxed(Read {
            subject: Subject::<
                verbatim_protocol::peer::CoreRef<verbatim_protocol::peer::PlainWindow>,
            >::plain(WindowHandle::of::<10>())
            .into(),
            set: ReadSet::new(),
        }));
    ToListener::Ask(Ask {
        number: request(number),
        deadline: None,
        held: held(),
        ask: ListenerAsk::Steps(ListenerBatch::from(Addressed::fixture(
            Batch::new(vec![read], Vec::new()).unwrap(),
        ))),
        trace: TRACE,
    })
}

/// Core's `Ping`, request `number`.
fn ping(number: u64) -> ToListener {
    ToListener::Ask(Ask {
        number: request(number),
        deadline: None,
        held: held(),
        ask: ListenerAsk::Ping,
        trace: TRACE,
    })
}

/// The listener's generation and its events' origin.
fn ids() -> (PeerGeneration, verbatim_model::Origin) {
    (
        PeerGeneration(RequestNumber(NonZeroU64::MIN)),
        TRACE.origin(),
    )
}

/// The worker the real root gives Core's first request to, and the job's
/// content as the live root's `send` writes it, from the root on a bench
/// over a log that holds only its start.
fn given() -> (u64, serde_json::Value) {
    let memory = Memory::start(LISTENER).unwrap();
    let process = Process::of(memory.log().unwrap());
    let (thread, lines) = process.threads.iter().next().unwrap();
    let at = (*thread, lines.lines[0]);
    let world = Rc::new(RefCell::new(World::new(
        Rc::new(process),
        Rc::new(RefCell::new(Judge::default())),
    )));
    let start = Start::Listener {
        ignored: Vec::new(),
    };
    let (mut reader, _) = Reader::start(&start, ids(), &world, at).unwrap();
    let _ = reader.message(at, &ToChild::Listener(plain_read(2)));
    let Reader::Listener(reading, _) = &mut reader else {
        unreachable!("a listener");
    };
    // The replay's reader takes the bench's effects as it writes Core, so
    // the job is found where it waits: at the first worker the root
    // started, its plain worker.
    let (worker, content) = (0..4)
        .find_map(|worker| Some((worker, reading.bench.given_to(WorkerId::mint(worker))?)))
        .expect("the read is given to a worker");
    (worker, serde_json::from_str(&content).unwrap())
}

/// The places of the lines the replay steps the listener at.
struct Places {
    main: ThreadNo,
    worker: ThreadNo,
    start: usize,
    read: usize,
    job: usize,
    panicked: Option<usize>,
    ping: usize,
}

/// The listener's log of a run whose worker's job panicked at its fault
/// point, written as the live shell writes it, the worker's `send` of
/// `Panicked` and the main thread's `take` of it only when `contained`,
/// with the places of its lines.
fn recorded(contained: bool) -> (Process, Places) {
    let (worker, job) = given();
    let memory = Memory::start(LISTENER).unwrap();
    let recorder = memory.recorder;
    drop(recorder.receive(on_pipe(Dir::ToChild, 1), plain_read(2)));
    recorder.now(|| 10);
    let job = recorder.send(job);
    let panicked = std::thread::spawn(move || {
        let _ = recorder.thread(
            &format!("verbatim-worker-{worker}"),
            "worker",
            Apartment::Mta,
        );
        let _ = recorder.take(job);
        let caught = catching(|| super::job_fault_point(worker)).unwrap_err();
        let location = caught.location.clone().unwrap();
        recorder.panic(
            caught.message().unwrap(),
            &location,
            Backtrace::NotCaptured,
            verbatim_recording::recorder::Waits::ForTheLock,
        );
        contained.then(|| {
            let item = Item::<Element, FromListener>::Panicked(WorkerId::mint(worker));
            recorder.send(item)
        })
    })
    .join()
    .unwrap();
    if let Some(panicked) = panicked {
        let _ = recorder.take(panicked);
        recorder.now(|| 20);
        recorder.pipe_send(on_pipe(Dir::ToCore, 1));
    }
    drop(recorder.receive(on_pipe(Dir::ToChild, 2), ping(3)));
    recorder.now(|| 30);
    recorder.pipe_send(on_pipe(Dir::ToCore, 2));
    let process = Process::of(memory.log().unwrap());
    let named = |name: &str| {
        let mut threads = process.threads.iter();
        let found = threads.find(|(_, thread)| thread.name.as_deref() == Some(name));
        found.map(|(number, thread)| (*number, thread.lines.clone()))
    };
    let (worker, worker_lines) = named(&format!("verbatim-worker-{worker}")).unwrap();
    let mut threads = process.threads.iter();
    let (main, main_lines) = threads
        .find(|(number, _)| **number != worker)
        .map(|(number, thread)| (*number, thread.lines.clone()))
        .unwrap();
    let of_kind = |lines: &[usize], kind: fn(&Kind) -> bool| -> Vec<usize> {
        let lines = lines.iter().copied();
        lines
            .filter(|place| kind(&process.lines[*place].kind))
            .collect()
    };
    let received = of_kind(&main_lines, |kind| matches!(kind, Kind::Receive(_)));
    let taken = of_kind(&main_lines, |kind| matches!(kind, Kind::Take(_)));
    let job = of_kind(&worker_lines, |kind| matches!(kind, Kind::Take(_)));
    let places = Places {
        main,
        worker,
        start: main_lines[0],
        read: received[0],
        job: job[0],
        panicked: taken.first().copied(),
        ping: received[1],
    };
    (process, places)
}

/// The world over `process`, with its judge.
fn world_of(process: Process) -> (Rc<RefCell<World>>, Rc<RefCell<Judge>>) {
    let judge = Rc::new(RefCell::new(Judge::default()));
    let world = World::new(Rc::new(process), Rc::clone(&judge));
    (Rc::new(RefCell::new(world)), judge)
}

/// The listener's answer to request `number`, `outcome`, spent on no
/// worker.
fn answered(number: u64, outcome: Outcome<ListenerResult>) -> serde_json::Value {
    serde_json::to_value(FromListener::Answer(Answer {
        number: request(number),
        outcome,
        spent: verbatim_protocol::peer::Spent::NoWorker,
    }))
    .unwrap()
}

/// A worker's job that panicked, contained live, replays past the panic:
/// the replay catches it where the live worker did, hands the root the
/// same `Panicked`, the root answers the request `Ended`, and the reader
/// goes on to answer the next request, with no miss and no departure. A
/// job's panic the recording does not hold, with no `send` of `Panicked`,
/// unwinds on and fails the replay.
#[test]
fn a_contained_worker_panic_replays_past_it_and_an_unrecorded_one_fails() {
    let fault = verbatim_faults::arm(
        verbatim_faults::Fault::ReaderJobPanics,
        |worker: &u64| *worker == 0,
        4,
    );
    let (process, places) = recorded(true);
    let (world, judge) = world_of(process);
    let start = Start::Listener {
        ignored: Vec::new(),
    };
    let (mut reader, _) =
        Reader::start(&start, ids(), &world, (places.main, places.start)).unwrap();
    let _ = reader.message(
        (places.main, places.read),
        &ToChild::Listener(plain_read(2)),
    );
    reader.work((places.worker, places.job), 0);
    let at = places.panicked.unwrap();
    let kind = world.borrow().process().lines[at].kind.clone();
    let written = reader.main((places.main, at), &kind);
    let written: Vec<_> = written.into_iter().map(|(_, content, _)| content).collect();
    assert_eq!(
        written,
        [answered(2, Outcome::Ended)],
        "{:?}",
        judge.borrow()
    );
    assert!(!reader.ended());
    let written = reader.message((places.main, places.ping), &ToChild::Listener(ping(3)));
    assert_eq!(written.len(), 1, "{written:?}");
    assert!(
        written[0].1.to_string().contains("Pong"),
        "{:?}",
        written[0].1
    );
    {
        let judge = judge.borrow();
        assert!(judge.misses.is_empty(), "{:?}", judge.misses);
        assert!(judge.departures.is_empty(), "{:?}", judge.departures);
    }

    let (process, places) = recorded(false);
    let (world, _) = world_of(process);
    let (mut reader, _) =
        Reader::start(&start, ids(), &world, (places.main, places.start)).unwrap();
    let _ = reader.message(
        (places.main, places.read),
        &ToChild::Listener(plain_read(2)),
    );
    let unwound = catching(|| reader.work((places.worker, places.job), 0)).unwrap_err();
    assert_eq!(
        unwound.message(),
        Some("a replayed worker's job panics at its fault point")
    );
    drop(fault);
}
