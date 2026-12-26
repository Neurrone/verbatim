//! A reader's failed writes to Core in the replay: each stops the replayed
//! reader where its log says the live one stopped, over the lines the live
//! shell writes (`verbatim-live`'s shell tests show it writes them).

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::io;
use std::num::{NonZeroU32, NonZeroU64};
use std::rc::Rc;
use verbatim_recording::recorder::testing::TestLines as _;
use verbatim_windows_calls::api::route::Route;

use verbatim_core_rewrite::ToChild;
use verbatim_model::objects::MsaaIds;
use verbatim_model::{Pid, TraceId, WindowHandle};
use verbatim_protocol::peer::fixtures::{self, TRACE};
use verbatim_protocol::peer::message::{
    Ask, Handled, HeldView, ListenerAsk, ToListener, ToUnassignedOutpost,
};
use verbatim_protocol::peer::{
    Assignment, FromListener, Id, Keeper, ProcessKey, ProcessRun, RequestNumber, WinEvent,
    WinEventTell,
};
use verbatim_reader_rules_rewrite::bench::{Bench, Did, Element};
use verbatim_reader_rules_rewrite::crew::WorkerId;
use verbatim_reader_rules_rewrite::event::{EventTraces, Listened};
use verbatim_reader_rules_rewrite::platform::Runs;
use verbatim_reader_rules_rewrite::reader::Effect;
use verbatim_reader_rules_rewrite::shell::{self, Item, Left, Stopped};
use verbatim_reader_rules_rewrite::win_event::set_hooks;
use verbatim_recording::ids::{Dir, LogId, PipeId, PipePlace, ReaderRole, ThreadNo};
use verbatim_recording::line::{IoFailure, Kind, Over, Take, Unwritten};
use verbatim_recording::memory::Memory;
use verbatim_recording::recorder::Recorder;
use verbatim_recording::start::Start;
use verbatim_windows_calls::api::{ProcessApi, Recorded, WinEventSink};

use super::Reader;
use crate::judge::{Judge, Lack, Note, StoppedAt};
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

/// A world over the listener's log, with its judge, its main thread and the
/// places of that thread's lines from the first that opens a span.
struct Logged {
    world: Rc<RefCell<World>>,
    judge: Rc<RefCell<Judge>>,
    thread: ThreadNo,
    lines: Vec<usize>,
}

/// Writes what the listener's event thread does as it starts: its hooks set, and
/// held past the log's end.
fn sets_hooks(recorder: &'static Recorder) {
    let sets = move || {
        let mut api = Recorded::new(crate::world::tests::Fake::default(), recorder);
        let sink = || WinEventSink::new(std::sync::Arc::default(), |_, _| Ok(()));
        std::mem::forget(set_hooks(&mut api, sink).unwrap());
    };
    let thread = std::thread::Builder::new().name(verbatim_recording::threads::EVENTS.to_owned());
    thread.spawn(sets).unwrap().join().unwrap();
}

/// The world over the listener's log, its event thread started and its main
/// thread's lines written by `record` after what its root's start hands on.
fn world_of(record: impl FnOnce(&Memory)) -> Logged {
    world_started(|memory| {
        sets_hooks(memory.recorder);
        let register = serde_json::json!({ "Register": null });
        let _ = memory.recorder.send(Route::RootToRegistration, register);
        record(memory);
    })
}

/// The world over the listener's log, its main thread's lines written by
/// `record`.
fn world_started(record: impl FnOnce(&Memory)) -> Logged {
    let memory = Memory::start(LISTENER).unwrap();
    record(&memory);
    let process = Process::of(memory.log().unwrap());
    let (thread, lines) = process.threads.iter().next().unwrap();
    let (thread, mut lines) = (*thread, lines.lines.clone());
    lines.retain(|place| *place >= opens(&process, thread).1);
    let judge = Rc::new(RefCell::new(Judge::default()));
    let world = World::new(Rc::new(process), Rc::clone(&judge));
    Logged {
        world: Rc::new(RefCell::new(world)),
        judge,
        thread,
        lines,
    }
}

/// `thread`'s first line of `process` that opens a span.
fn opens(process: &Process, thread: ThreadNo) -> (ThreadNo, usize) {
    let mut lines = process.threads[&thread].lines.iter().copied();
    let first = lines.find(|place| process.begins_span(*place));
    (thread, first.unwrap())
}

/// The listener's bench over `world`, its main thread started.
fn bench(world: &Rc<RefCell<World>>) -> Bench<FromListener, Turns> {
    let main = *world.borrow().process().threads.keys().next().unwrap();
    world.borrow_mut().from_start(main);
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
    let Logged { world, judge, .. } = world_started(|memory| {
        memory.recorder.pipe_send(FIRST);
        memory.recorder.unwritten(Unwritten::Sending {
            at: FIRST,
            error: Box::new(IoFailure::of(&closed())),
        });
    });
    let mut bench = bench(&world);
    let mut left = Left::default();
    let start = bench.before();
    let made = shell::make(&mut bench, send_then_start(), &start, &mut left);
    assert!(matches!(made, Err(Stopped::PipeClosed)), "{made:?}");
    assert_eq!(bench.did(), [], "neither the message nor the worker");
    assert_eq!(left.effects.len(), 1, "the worker's start, left unmade");
    world.borrow_mut().every_line_used();
    let judge = judge.borrow();
    assert!(judge.misses.is_empty(), "{:?}", judge.misses);
    assert!(judge.departures.is_empty(), "{:?}", judge.departures);
}

/// A write the log holds made is made in the replay, and the step goes on.
#[test]
fn a_write_that_was_made_is_made_in_the_replay() {
    let Logged { world, judge, .. } = world_started(|memory| memory.recorder.pipe_send(FIRST));
    let mut bench = bench(&world);
    let mut left = Left::default();
    let start = bench.before();
    let made = shell::make(&mut bench, send_then_start(), &start, &mut left);
    assert!(made.is_ok(), "{made:?}");
    assert_eq!(bench.did(), [Did::Sent(told()), Did::Started(1)]);
    assert!(
        judge.borrow().misses.is_empty(),
        "{:?}",
        judge.borrow().misses
    );
}

/// A replay that writes Core one message more than the live reader did in a
/// turn misses there, once, and its later turns are not run.
#[test]
fn a_message_more_ends_the_replay_of_its_thread() {
    let second = PipePlace {
        place: NonZeroU32::new(2).unwrap(),
        ..FIRST
    };
    let Logged {
        world,
        judge,
        thread,
        ..
    } = world_started(|memory| {
        memory.recorder.pipe_send(FIRST);
        let _received = memory.recorder.receive(to_child(1), "Core's message");
        memory.recorder.pipe_send(second);
    });
    let mut bench = bench(&world);
    let mut left = Left::default();
    let start = bench.before();
    let twice = vec![Effect::Send(told()), Effect::Send(told())];
    let made = shell::make(&mut bench, twice, &start, &mut left);
    assert!(made.is_ok(), "{made:?}");
    let received = received_at(&world);
    assert!(!world.borrow_mut().enter(thread, received));
    let places = world.borrow_mut().wrote();
    assert_eq!(places, [Some(NonZeroU32::MIN), None]);
    let judge = judge.borrow();
    assert_eq!(judge.misses.len(), 1, "{:?}", judge.misses);
    assert!(judge.departures.is_empty(), "{:?}", judge.departures);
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
            error: Box::new(IoFailure::of(&closed())),
        });
    });
    let (mut reader, _) = Reader::start(
        &Start::Listener {
            windows_crash_dumps: false,
            ignored: Vec::new(),
        },
        TRACE.origin(),
        (&world, false),
        (thread, lines[0]),
    )
    .unwrap();
    assert!(!reader.ended());
    let completing = Kind::Unwritten(Unwritten::Completing {
        error: Box::new(IoFailure::of(&closed())),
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
    let error = Box::new(IoFailure::of(&closed()));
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
    let Logged { world, judge, .. } = world_started(|memory| {
        let recorder = memory.recorder;
        let writes = move || {
            recorder.pipe_send(FIRST);
            recorder.unwritten(Unwritten::Sending {
                at: FIRST,
                error: Box::new(IoFailure::of(&closed())),
            });
        };
        let main = std::thread::Builder::new().name(verbatim_recording::threads::MAIN.to_owned());
        main.spawn(writes).unwrap().join().unwrap();
    });
    world.borrow_mut().every_line_used();
    let misses = judge.borrow().misses.clone();
    assert_eq!(misses.len(), 1, "{misses:?}");
    assert!(
        misses[0].contains("a recorded line the replay never used") && misses[0].contains("Pipe("),
        "{misses:?}"
    );
}

/// The listener's hand-off of a focus `WinEvent`, its event the
/// listener's trace `number`.
fn heard_focus(number: u64) -> Item<Element, FromListener> {
    let ids = MsaaIds {
        window: WindowHandle::try_from(0x10_u64).unwrap(),
        object: 0,
        child: 0,
    };
    Item::Delivered(Listened::WinEvent(WinEventTell {
        trace: TraceId::new(TRACE.origin(), NonZeroU64::new(number).unwrap()),
        ..fixtures::win(WinEvent::Focus, ids)
    }))
}

/// A hand-off is held against its recorded one whole, its trace id among
/// it: an event the replay numbers as the live reader did matches, and
/// one numbered otherwise, as after an event skipped or handled twice, is
/// a departure.
#[test]
fn a_hand_off_matches_only_with_its_recorded_trace_id() {
    for (replayed, departs) in [(2, false), (1, true)] {
        let Logged {
            world,
            judge,
            thread,
            lines,
        } = world_of(|memory| {
            let _ = memory.recorder.send(Route::CallbackToRoot, heard_focus(2));
        });
        let (mut reader, _) = Reader::start(
            &Start::Listener {
                windows_crash_dumps: false,
                ignored: Vec::new(),
            },
            TRACE.origin(),
            (&world, false),
            (thread, lines[0]),
        )
        .unwrap();
        let Reader::Listener(reading, _) = &mut reader else {
            unreachable!("a listener");
        };
        reading.hand(heard_focus(replayed));
        let judge = judge.borrow();
        assert!(judge.misses.is_empty(), "{:?}", judge.misses);
        assert_eq!(
            !judge.departures.is_empty(),
            departs,
            "replayed trace {replayed}: {:?}",
            judge.departures
        );
    }
}

/// A job holding a clone, as a live root hands one on, names the object by
/// the id it was first received as, the id the replay's references keep, so
/// the take's recorded `send` reads as the replayed job does. A text of the
/// job that looks like another object's id is read as it was written.
#[test]
fn a_taken_job_naming_a_clone_reads_as_its_object() {
    let mut ids = None;
    let Logged {
        world,
        judge,
        thread,
        lines,
    } = world_of(|memory| {
        let mut api = Recorded::new(crate::world::tests::Fake::default(), memory.recorder);
        let opened = api.open(&Pid::of::<7>()).unwrap().unwrap();
        let cloned = opened.clone();
        let sent = memory.recorder.send(
            Route::RootToWorker(1),
            serde_json::json!({ "Job": [&cloned, "o1.2"] }),
        );
        let _ = memory.recorder.take(sent);
        ids = Some((opened.id().unwrap(), cloned.id().unwrap()));
    });
    let (object, cloned) = ids.unwrap();
    assert_eq!(cloned, object, "the clone keeps its object's id");
    let (reader, _) = Reader::start(
        &Start::Listener {
            windows_crash_dumps: false,
            ignored: Vec::new(),
        },
        TRACE.origin(),
        (&world, false),
        (thread, lines[0]),
    )
    .unwrap();
    let Reader::Listener(reading, _) = &reader else {
        unreachable!("a listener");
    };
    let take = world
        .borrow()
        .process()
        .lines
        .iter()
        .position(|line| matches!(line.kind, Kind::Take(_)))
        .unwrap();
    assert_eq!(
        reading.recorded_send(take),
        Some(serde_json::json!({ "Job": [object, "o1.2"] }).to_string())
    );
    let judge = judge.borrow();
    assert!(judge.misses.is_empty(), "{:?}", judge.misses);
}

/// A root's own end in its thread's last turn is a note where the log ends
/// there, with no `over` line, and a miss where the turn holds a `send` still
/// ahead of it, or another turn comes after: here a message that does not decode,
/// which the live reader answered, or read another after.
#[test]
fn a_roots_own_end_is_a_note_only_past_its_threads_last_line() {
    for (answered, went_on) in [(false, false), (true, false), (false, true)] {
        let Logged {
            world,
            judge,
            thread,
            lines,
        } = world_of(|memory| {
            let _received = memory.recorder.receive(to_child(1), "Core's message");
            if answered {
                memory.recorder.pipe_send(FIRST);
            }
            if went_on {
                let _received = memory.recorder.receive(to_child(2), "another");
            }
        });
        let (mut reader, _) = Reader::start(
            &Start::Listener {
                windows_crash_dumps: false,
                ignored: Vec::new(),
            },
            TRACE.origin(),
            (&world, false),
            (thread, lines[0]),
        )
        .unwrap();
        let received = received_at(&world);
        let written = reader.read((thread, received), b"\"no message\"");
        assert!(written.is_empty(), "{written:?}");
        let judge = judge.borrow();
        assert_eq!(judge.departures, Vec::<String>::new());
        let end = |found: &[String]| matches!(found, [end] if end.contains("the listener ended") && end.contains("Undecoded("));
        let listed = answered || went_on;
        assert_eq!(end(&judge.misses), listed, "{:?}", *judge);
        let noted = matches!(judge.notes.as_slice(), [Note::Stopped(StoppedAt {
            lack: Lack::Over("the listener", Over::Reader { why, .. }),
            ..
        })] if why.starts_with("Undecoded("));
        assert_eq!(noted, !listed, "{:?}", *judge);
    }
}

/// The place `place` on Core's pipe to the listener.
fn to_child(place: u32) -> PipePlace {
    PipePlace {
        pipe: PipeId {
            child: LISTENER,
            dir: Dir::ToChild,
        },
        place: NonZeroU32::new(place).unwrap(),
    }
}

/// The place of the first `receive` of `world`'s log.
fn received_at(world: &Rc<RefCell<World>>) -> usize {
    let world = world.borrow();
    let mut lines = world.process().lines.iter();
    let received = lines.position(|line| matches!(line.kind, Kind::Receive(_)));
    received.unwrap()
}

mod halts;
mod registration;
mod starts;
mod workers;

/// A reader started from `start`, whose log ends at Core's first message, or
/// where it `went_on`, holds another after, `answered` where the log holds a
/// message it wrote Core in the first one's turn; given `message` as the
/// first: how many it wrote, whether it ended, and what was found.
fn given_the_first_message(
    (went_on, answered): (bool, bool),
    start: &Start,
    message: &ToChild,
) -> (usize, bool, Judge) {
    let Logged {
        world,
        judge,
        thread,
        lines,
    } = world_started(|memory| {
        if matches!(start, Start::Listener { .. }) {
            sets_hooks(memory.recorder);
            let register = serde_json::json!({ "Register": null });
            let _ = memory.recorder.send(Route::RootToRegistration, register);
        }
        let _received = memory.recorder.receive(to_child(1), "Core's message");
        if answered {
            memory.recorder.pipe_send(FIRST);
        }
        if went_on {
            let _received = memory.recorder.receive(to_child(2), "another");
        }
    });
    let (mut reader, _) =
        Reader::start(start, TRACE.origin(), (&world, false), (thread, lines[0])).unwrap();
    let written = reader.message((thread, received_at(&world)), message);
    let judge = judge.borrow().clone();
    (written.len(), reader.ended(), judge)
}

/// An outpost whose log ends between Core's `Assign` and the process calls of
/// its step stops there, the call a note, since its live thread may have
/// ended there; where it read another message after, the call is the one miss,
/// and no end is made up beside it.
#[test]
fn a_message_whose_calls_the_log_lacks_is_judged_once() {
    let assign = ToChild::Unassigned(ToUnassignedOutpost::Assign(Assignment {
        program: fixtures::RUN,
    }));
    let start = Start::Outpost {
        windows_crash_dumps: true,
        remote_operations: false,
    };
    let call =
        |found: &[String]| matches!(found, [call] if call.contains("where the recording holds"));
    let (written, ended, judge) = given_the_first_message((false, false), &start, &assign);
    assert_eq!((written, ended), (0, true));
    let noted = judge.notes.as_slice();
    assert!(
        matches!(
            noted,
            [Note::Stopped(StoppedAt {
                lack: Lack::Call(_),
                ..
            })]
        ),
        "{judge:?}"
    );
    assert!(
        judge.misses.is_empty() && judge.departures.is_empty(),
        "{judge:?}"
    );
    let (written, ended, judge) = given_the_first_message((true, false), &start, &assign);
    assert_eq!((written, ended), (0, true));
    assert!(call(&judge.misses), "{judge:?}");
    assert!(
        judge.notes.is_empty() && judge.departures.is_empty(),
        "{judge:?}"
    );
}

/// A message's step is made at the time of its own line, so a log with no
/// `clock` line after it replays with nothing listed. A message the root
/// writes Core that the log holds no `send` of is written to nobody: a note
/// where the log ends, and a miss where it goes on.
#[test]
fn a_message_is_stepped_at_its_lines_time() {
    let ping = ToChild::Listener(ToListener::Ask(Ask {
        number: RequestNumber(NonZeroU64::MIN),
        deadline: None,
        held: HeldView {
            handled: Handled::NoneYet,
            ids: std::collections::BTreeSet::new(),
        },
        trace: TRACE,
        ask: ListenerAsk::Ping,
    }));
    let start = Start::Listener {
        windows_crash_dumps: false,
        ignored: Vec::new(),
    };
    assert_eq!(
        given_the_first_message((true, true), &start, &ping),
        (1, false, Judge::default())
    );
    let (written, ended, judge) = given_the_first_message((false, false), &start, &ping);
    assert_eq!(
        (written, ended, judge.notes.len()),
        (0, false, 1),
        "{judge:?}"
    );
    assert!(
        judge.misses.is_empty() && judge.departures.is_empty(),
        "{judge:?}"
    );
    let (written, ended, judge) = given_the_first_message((true, false), &start, &ping);
    assert_eq!(
        (written, ended, judge.misses.len()),
        (0, false, 1),
        "{judge:?}"
    );
    assert!(
        judge.departures.is_empty() && judge.notes.is_empty(),
        "{judge:?}"
    );
}

/// A recorded step of a timer that the replayed root has not set is a miss,
/// and steps nothing.
#[test]
fn a_timers_step_the_root_never_set_is_a_miss() {
    let Logged {
        world,
        judge,
        thread,
        lines,
    } = world_of(|memory| memory.recorder.input());
    let (mut reader, _) = Reader::start(
        &Start::Listener {
            windows_crash_dumps: false,
            ignored: Vec::new(),
        },
        TRACE.origin(),
        (&world, false),
        (thread, lines[0]),
    )
    .unwrap();
    let written = reader.main(
        (thread, *lines.last().unwrap()),
        &Kind::Take(Take::Timer { due: 1 }),
    );
    assert!(written.is_empty() && !reader.ended(), "{written:?}");
    let judge = judge.borrow();
    assert!(
        matches!(judge.misses.as_slice(), [step] if step.contains("the listener's timer")),
        "{:?}",
        judge.misses
    );
}

/// Told that Core holds an object it never had, the replayed reader has none
/// such: a miss, with the line of the message.
#[test]
fn an_object_core_holds_and_the_reader_does_not_is_a_miss() {
    let (mut reader, logged) = registration::started(|memory| {
        memory.recorder.input();
        memory.recorder.quits();
    });
    let input = {
        let world = logged.world.borrow();
        let mut lines = world.process().lines.iter();
        let input = lines.rposition(|line| matches!(line.kind, Kind::Take(_)));
        input.unwrap()
    };
    logged.world.borrow_mut().enter(logged.thread, input);
    let object = Id::mint(Keeper::Root, 7);
    let held = ToListener::HeldView(HeldView {
        handled: Handled::NoneYet,
        ids: BTreeSet::from([object]),
    });
    let _ = reader.read_again(&serde_json::to_vec(&held).unwrap());
    let judge = logged.judge.borrow();
    let line = format!("at line {}, the reader has no {object:?}", input + 1);
    assert!(
        matches!(judge.misses.as_slice(), [miss] if miss.contains(&line)),
        "{:?}",
        judge.misses
    );
}
