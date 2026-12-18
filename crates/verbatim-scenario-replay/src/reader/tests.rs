//! A reader's failed writes to Core in the replay: each stops the replayed
//! reader where its log says the live one stopped, over the lines the live
//! shell writes (`verbatim-live`'s shell tests show it writes them).

use std::cell::RefCell;
use std::io;
use std::num::{NonZeroU32, NonZeroU64};
use std::rc::Rc;

use verbatim_model::Pid;
use verbatim_protocol::peer::fixtures::TRACE;
use verbatim_protocol::peer::{
    FromListener, PeerGeneration, ProcessKey, ProcessRun, RequestNumber,
};
use verbatim_reader_rules_rewrite::bench::{Bench, Did, Element};
use verbatim_reader_rules_rewrite::crew::WorkerId;
use verbatim_reader_rules_rewrite::event::EventTraces;
use verbatim_reader_rules_rewrite::platform::Runs;
use verbatim_reader_rules_rewrite::reader::Effect;
use verbatim_reader_rules_rewrite::shell::{self, Left, Stopped};
use verbatim_recording::ids::{Dir, LogId, PipeId, PipePlace, ReaderRole, ThreadNo};
use verbatim_recording::line::{IoFailure, Kind, Unwritten};
use verbatim_recording::memory::Memory;
use verbatim_recording::start::Start;

use super::Reader;
use crate::judge::Judge;
use crate::recording::Process;
use crate::world::{Turns, World};

/// The listener's log.
const LISTENER: LogId = LogId::Reader {
    role: ReaderRole::Listener,
    pid: NonZeroU32::MIN,
    generation: NonZeroU32::MIN,
    peer: NonZeroU64::MIN,
};

/// The listener's first message's place on its pipe to Core.
const FIRST: PipePlace = PipePlace {
    pipe: PipeId {
        child: LISTENER,
        dir: Dir::ToCore,
    },
    place: NonZeroU32::MIN,
};

/// The error std gives for Windows' "The pipe is being closed".
fn closed() -> io::Error {
    io::Error::from(io::ErrorKind::BrokenPipe)
}

/// A world over the listener's log, in a turn of its main thread from its
/// first line, with its judge, the thread and the places of its lines.
struct Logged {
    world: Rc<RefCell<World>>,
    judge: Rc<RefCell<Judge>>,
    thread: ThreadNo,
    lines: Vec<usize>,
}

/// The world over the listener's log, its main thread's lines written by
/// `record`.
fn world_of(record: impl FnOnce(&Memory)) -> Logged {
    let memory = Memory::start(LISTENER).unwrap();
    record(&memory);
    let process = Process::of(memory.log().unwrap());
    let (thread, lines) = process.threads.iter().next().unwrap();
    let (thread, lines) = (*thread, lines.lines.clone());
    let judge = Rc::new(RefCell::new(Judge::default()));
    let mut world = World::new(Rc::new(process), Rc::clone(&judge));
    world.resume(thread, 0);
    Logged {
        world: Rc::new(RefCell::new(world)),
        judge,
        thread,
        lines,
    }
}

/// The listener's bench over `world`.
fn bench(world: &Rc<RefCell<World>>) -> Bench<FromListener, Turns> {
    Bench::over(
        Turns(Rc::clone(world)),
        Runs::Listener,
        Rc::new(EventTraces::new(TRACE.origin())),
    )
}

/// What the listener tells Core of a program.
fn told() -> FromListener {
    FromListener::Process(ProcessKey::Run(ProcessRun {
        pid: Pid::of::<7>(),
        created: 1,
    }))
}

/// A step's effects: a message to Core, then a worker started.
fn send_then_start() -> Vec<Effect<Element, FromListener>> {
    vec![Effect::Send(told()), Effect::Start(WorkerId::mint(1))]
}

/// A write the log holds failing as it was made, Core having closed the
/// pipe, fails in the replay at the same send: the replayed reader stops
/// there, as the live one did, and the worker its step starts after the
/// send is not started.
#[test]
fn a_write_that_failed_as_it_was_made_stops_the_reader_there() {
    let Logged { world, judge, .. } = world_of(|memory| {
        memory.recorder.pipe_send(FIRST);
        memory.recorder.unwritten(Unwritten::Sending {
            at: FIRST,
            error: IoFailure::of(&closed()),
        });
    });
    let mut bench = bench(&world);
    let mut left = Left::default();
    let made = shell::make(&mut bench, send_then_start(), &mut left);
    assert!(matches!(made, Err(Stopped::PipeClosed)), "{made:?}");
    assert_eq!(bench.did(), [], "neither the message nor the worker");
    assert_eq!(left.effects.len(), 1, "the worker's start, left unmade");
    world.borrow().unreached_failures();
    let judge = judge.borrow();
    assert!(judge.misses.is_empty(), "{:?}", judge.misses);
    assert!(judge.departures.is_empty(), "{:?}", judge.departures);
}

/// A write the log holds made is made in the replay, and the step goes on.
#[test]
fn a_write_that_was_made_is_made_in_the_replay() {
    let Logged { world, judge, .. } = world_of(|memory| memory.recorder.pipe_send(FIRST));
    let mut bench = bench(&world);
    let mut left = Left::default();
    let made = shell::make(&mut bench, send_then_start(), &mut left);
    assert!(made.is_ok(), "{made:?}");
    assert_eq!(bench.did(), [Did::Sent(told()), Did::Started(1)]);
    assert!(
        judge.borrow().misses.is_empty(),
        "{:?}",
        judge.borrow().misses
    );
}

/// A write in flight that failed as it completed, a wake of the live main
/// thread, is a turn of the replay's: its main thread's turn at that line
/// gives the reader the failure, not a take, and the replayed reader stops
/// as the live one did, with no miss.
#[test]
fn a_write_that_failed_as_it_completed_stops_the_reader() {
    let Logged {
        world,
        judge,
        thread,
        lines,
    } = world_of(|memory| {
        memory.recorder.unwritten(Unwritten::Completing {
            error: IoFailure::of(&closed()),
        });
    });
    let generation = PeerGeneration(RequestNumber(NonZeroU64::MIN));
    let (mut reader, _) = Reader::start(
        &Start::Listener {
            ignored: Vec::new(),
        },
        (generation, TRACE.origin()),
        &world,
        (thread, lines[0]),
    )
    .unwrap();
    assert!(!reader.ended());
    let completing = Kind::Unwritten(Unwritten::Completing {
        error: IoFailure::of(&closed()),
    });
    let written = reader.main((thread, *lines.last().unwrap()), &completing);
    assert!(written.is_empty(), "{written:?}");
    assert!(reader.ended(), "stopped at the failure");
    let judge = judge.borrow();
    assert!(judge.misses.is_empty(), "{:?}", judge.misses);
    assert!(judge.departures.is_empty(), "{:?}", judge.departures);
}

/// A write that failed as it completed woke the live main thread, so its
/// line begins a turn; one that failed as it was made is part of the turn
/// that made it.
#[test]
fn only_a_write_failed_as_it_completed_begins_a_turn() {
    let error = IoFailure::of(&closed());
    let completing = Kind::Unwritten(Unwritten::Completing {
        error: error.clone(),
    });
    let sending = Kind::Unwritten(Unwritten::Sending { at: FIRST, error });
    assert!(crate::recording::begins_turn(&completing));
    assert!(!crate::recording::begins_turn(&sending));
}

/// A write the log holds failing as it was made, which the replay never
/// makes, is a miss at the replay's end: the live reader stopped there.
#[test]
fn a_failed_write_the_replay_never_made_is_a_miss() {
    let Logged { world, judge, .. } = world_of(|memory| {
        memory.recorder.pipe_send(FIRST);
        memory.recorder.unwritten(Unwritten::Sending {
            at: FIRST,
            error: IoFailure::of(&closed()),
        });
    });
    world.borrow().unreached_failures();
    let misses = judge.borrow().misses.clone();
    assert_eq!(misses.len(), 1, "{misses:?}");
    assert!(
        misses[0].contains("a recorded failed write the replay never made")
            && misses[0].contains("BrokenPipe"),
        "{misses:?}"
    );
}
