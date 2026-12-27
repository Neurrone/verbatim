//! A replayed Core's stop at a miss.

use std::cell::RefCell;
use std::num::NonZeroU32;
use std::rc::Rc;
use verbatim_recording::recorder::testing::TestLines as _;
use verbatim_recording::recorder::testing::by;
use verbatim_windows_calls::api::route::Route;

use verbatim_config::Settings;
use verbatim_core_rewrite::{Effect, Input, Integrity, Open, Reducer, ToChild};
use verbatim_core_shell_logic::child::{Carried, FromChild};
use verbatim_core_shell_logic::outside::Outside as _;
use verbatim_core_shell_logic::serve::Shell;
use verbatim_model::Pid;
use verbatim_protocol::peer::message::{Handled, ToUnassignedOutpost};
use verbatim_protocol::peer::{
    FromListener, PeerGeneration, ProcessKey, ProcessRun, RequestNumber, Time, UndecodedFrame,
};
use verbatim_recording::ids::{Dir, LogId, PipeId, PipePlace, Places, ReaderRole};
use verbatim_recording::line::{Apartment, Kind, Sent};
use verbatim_recording::memory::Memory;
use verbatim_recording::recorder::Registered;
use verbatim_recording::threads;
use verbatim_windows_calls::json::Body;

use super::read_back::Waking;
use super::stop_tests::first_table;
use super::{Core, Started, State, Stopped};
use crate::judge::Judge;
use crate::recording::Process;
use crate::world::World;

/// A Core whose ignored processes the recording does not hold stops at
/// that miss, which its replay listed: it never starts, and the take that
/// would have started it steps nothing and lists nothing more.
#[test]
fn a_core_whose_ignored_processes_the_recording_lacks_never_starts() {
    let memory = Memory::start(LogId::Core {
        pid: NonZeroU32::MIN,
        generation: NonZeroU32::MIN,
    })
    .unwrap();
    // Core's main thread, which holds the ignored processes at its start.
    std::thread::scope(|scope| {
        scope.spawn(|| {
            let registered = memory
                .recorder
                .thread(threads::MAIN, "main", Apartment::None);
            assert!(matches!(registered, Registered::Now), "{registered:?}");
            let sent = memory.recorder.send(Route::CoreInbox, "not Core's start");
            memory.recorder.take(sent);
        });
    });
    let process = Process::of(memory.log().unwrap());
    let thread = *process
        .threads
        .iter()
        .find(|(_, thread)| thread.name.as_deref() == Some(threads::MAIN))
        .unwrap()
        .0;
    let take = process
        .lines
        .iter()
        .position(|line| matches!(line.kind, Kind::Take(_)))
        .unwrap();
    let judge = Rc::new(RefCell::new(Judge::default()));
    let world = Rc::new(RefCell::new(World::new(
        Rc::new(process),
        Rc::clone(&judge),
    )));
    let started = Started {
        folder: std::path::PathBuf::new(),
        settings: Settings::default(),
        ignored: vec![Pid::of::<7>()],
        ready: None,
        frequency: std::num::NonZeroU64::MIN,
        profile: verbatim_recording::line::Profile::Debug,
    };
    let log = LogId::Core {
        pid: NonZeroU32::MIN,
        generation: NonZeroU32::MIN,
    };
    let from = (super::From::Start, false);
    let mut core = Core::new((log, thread), world, started, from);
    assert!(matches!(core.state, State::Missed(_)), "{:?}", core.state);
    let misses = judge.borrow().misses.clone();
    assert!(
        matches!(misses.as_slice(), [open] if open.contains("Open")),
        "{misses:?}"
    );
    let (mut received, mut told) = Default::default();
    core.woken(take, &mut received, &mut told);
    assert!(matches!(core.state, State::Missed(_)), "{:?}", core.state);
    assert!(core.reducer().is_none());
    let judge = judge.borrow();
    assert_eq!(judge.misses.len(), 1, "{:?}", judge.misses);
    assert!(judge.departures.is_empty(), "{:?}", judge.departures);
}

/// Two messages Core meant to send to a child whose pipe had broken, each
/// with its `send` line as Core's shell writes them, replay with no miss:
/// the replayed Core writes both, at the recording's places, and nothing
/// says the pipe took neither.
#[test]
fn messages_to_a_broken_pipe_replay_with_no_miss() {
    let one = NonZeroU32::MIN;
    let id = LogId::Core {
        pid: one,
        generation: one,
    };
    let child = LogId::Reader {
        role: ReaderRole::Outpost,
        pid: one,
        generation: one,
        peer: std::num::NonZeroU64::MIN,
    };
    let memory = Memory::start(id).unwrap();
    first_table(memory.recorder);
    let mut places = Places::new(PipeId {
        child,
        dir: Dir::ToChild,
    });
    for _ in 0..2 {
        memory.recorder.pipe_send(places.next_place());
    }
    let process = Process::of(memory.log().unwrap());
    let thread = *process.threads.keys().next().unwrap();
    let recorded: Vec<PipePlace> = process
        .lines
        .iter()
        .filter_map(|line| {
            if let Kind::Send(Sent::Pipe(at)) = &line.kind {
                Some(*at)
            } else {
                None
            }
        })
        .collect();
    let judge = Rc::new(RefCell::new(Judge::default()));
    let world = Rc::new(RefCell::new(World::new(
        Rc::new(process),
        Rc::clone(&judge),
    )));
    let started = Started {
        folder: std::path::PathBuf::new(),
        settings: Settings::default(),
        ignored: Vec::new(),
        ready: None,
        frequency: std::num::NonZeroU64::MIN,
        profile: verbatim_recording::line::Profile::Debug,
    };
    let from = (super::From::Start, false);
    let mut core = Core::holding(
        (id, thread),
        world,
        started,
        from,
        Ok(super::Held::nothing()),
    );
    let generation = PeerGeneration(RequestNumber(std::num::NonZeroU64::MIN));
    core.shell.launched(generation, child);
    let asked = |number| {
        ToChild::Unassigned(ToUnassignedOutpost::Ping {
            number: RequestNumber(number),
            deadline: None,
            handled: Handled::NoneYet,
            trace: "core-1:1".parse().unwrap(),
        })
    };
    for number in [std::num::NonZeroU64::MIN, std::num::NonZeroU64::MAX] {
        let message = asked(number);
        let body = Body::of(&Carried(&message)).unwrap();
        core.shell.write(generation, message, &body, &by()).unwrap();
    }
    let written: Vec<PipePlace> = core.written().map(|(at, _)| at).collect();
    assert_eq!(written, recorded);
    let judge = judge.borrow();
    assert!(judge.misses.is_empty(), "{:?}", judge.misses);
    assert!(judge.departures.is_empty(), "{:?}", judge.departures);
}

/// A frame that did not decode, its `receive` line the one Core's port
/// writes for such a frame on a real pipe (`verbatim-process`'s link
/// tests), and which no replayed reader wrote, is taken as recorded: Core
/// steps the undecoded frame of that reader, whatever a replayed
/// reader wrote.
#[test]
fn a_frame_that_did_not_decode_is_taken_as_recorded() {
    let one = NonZeroU32::MIN;
    let id = LogId::Core {
        pid: one,
        generation: one,
    };
    let generation = PeerGeneration(RequestNumber(std::num::NonZeroU64::new(5).unwrap()));
    let child = LogId::Reader {
        role: ReaderRole::Outpost,
        pid: one,
        generation: one,
        peer: generation.0.0,
    };
    let at = PipePlace {
        pipe: PipeId {
            child,
            dir: Dir::ToCore,
        },
        place: one,
    };
    let memory = Memory::start(id).unwrap();
    first_table(memory.recorder);
    let received = memory.recorder.receive(
        at,
        UndecodedFrame {
            generation,
            undecoded: "\"not a note\"".to_owned(),
        },
    );
    memory.recorder.take(received);
    let process = Process::of(memory.log().unwrap());
    let line = |found: fn(&Kind) -> bool| process.lines.iter().position(|line| found(&line.kind));
    let received = line(|kind| matches!(kind, Kind::Receive(_))).unwrap();
    let Kind::Receive(receive) = &process.lines[received].kind else {
        unreachable!("a receive");
    };
    assert_eq!(
        receive.item.text(),
        r#"{"generation":5,"undecoded":"\"not a note\""}"#
    );
    let place = line(|kind| matches!(kind, Kind::Take(_))).unwrap();
    let Kind::Take(take) = process.lines[place].kind.clone() else {
        unreachable!("a take");
    };
    let thread = *process.threads.keys().next().unwrap();
    let process = Rc::new(process);
    let message = || {
        FromChild::from(FromListener::Process(ProcessKey::Run(ProcessRun {
            pid: Pid::of::<7>(),
            created: 1,
        })))
    };
    for written in [None, Some(message())] {
        let judge = Rc::new(RefCell::new(Judge::default()));
        let world = Rc::new(RefCell::new(World::new(
            Rc::clone(&process),
            Rc::clone(&judge),
        )));
        let started = Started {
            folder: std::path::PathBuf::new(),
            settings: Settings::default(),
            ignored: Vec::new(),
            ready: None,
            frequency: std::num::NonZeroU64::MIN,
            profile: verbatim_recording::line::Profile::Debug,
        };
        let from = (super::From::Start, false);
        let mut core = Core::holding(
            (id, thread),
            world,
            started,
            from,
            Ok(super::Held::nothing()),
        );
        let taken = core.shell.read_back(&take, written);
        assert!(
            matches!(&taken, Some(Waking::Undecoded(frame)) if frame.generation == generation),
            "{taken:?}"
        );
        let judge = judge.borrow();
        assert_eq!(judge.misses, Vec::<String>::new());
        assert_eq!(judge.departures, Vec::<String>::new());
    }
}

/// Core takes a reader's message as its replayed reader wrote it, though it was
/// recorded otherwise, so that a changed reader's words reach Core's speech;
/// and as it was recorded where no replayed reader wrote it.
#[test]
fn a_replayed_readers_message_is_taken_in_place_of_the_recorded_one() {
    let one = NonZeroU32::MIN;
    let id = LogId::Core {
        pid: one,
        generation: one,
    };
    let generation = PeerGeneration(RequestNumber(std::num::NonZeroU64::MIN));
    let child = LogId::Reader {
        role: ReaderRole::Listener,
        pid: one,
        generation: one,
        peer: generation.0.0,
    };
    let at = PipePlace {
        pipe: PipeId {
            child,
            dir: Dir::ToCore,
        },
        place: one,
    };
    let message = |created| {
        FromChild::from(FromListener::Process(ProcessKey::Run(ProcessRun {
            pid: Pid::of::<7>(),
            created,
        })))
    };
    let memory = Memory::start(id).unwrap();
    first_table(memory.recorder);
    let received = memory.recorder.receive(at, message(1));
    memory.recorder.take(received);
    let process = Rc::new(Process::of(memory.log().unwrap()));
    let thread = *process.threads.keys().next().unwrap();
    let take = process
        .lines
        .iter()
        .find_map(|line| crate::recording::taken(&line.kind));
    let take = take.unwrap().clone();
    for (written, expected) in [(None, 1), (Some(message(2)), 2)] {
        let judge = Rc::new(RefCell::new(Judge::default()));
        let world = Rc::new(RefCell::new(World::new(
            Rc::clone(&process),
            Rc::clone(&judge),
        )));
        let started = Started {
            folder: std::path::PathBuf::new(),
            settings: Settings::default(),
            ignored: Vec::new(),
            ready: None,
            frequency: std::num::NonZeroU64::MIN,
            profile: verbatim_recording::line::Profile::Debug,
        };
        let from = (super::From::Start, false);
        let mut core = Core::holding(
            (id, thread),
            world,
            started,
            from,
            Ok(super::Held::nothing()),
        );
        core.shell.launched(generation, child);
        let taken = core.shell.read_back(&take, written);
        let Some(Waking::Message(of, taken)) = taken else {
            panic!("a message: {taken:?}");
        };
        assert_eq!(of, generation);
        let content = |message: &FromChild| serde_json::to_value(message).unwrap();
        assert_eq!(content(&taken), content(&message(expected)));
        assert_eq!(*judge.borrow(), Judge::default());
    }
}

/// The open pipe of a new Core's listener, which tells `core` of its drop.
fn listener_pipe(core: &Core) -> Open {
    let own = ProcessRun {
        pid: Pid::of::<7>(),
        created: 1,
    };
    let mut reducer = Reducer::new(
        Time(0),
        verbatim_config::Settings::default(),
        own,
        NonZeroU32::MIN,
        Integrity::Unreadable,
        None,
    );
    let effects = reducer.step(Input::Time, Time(0)).into_effects();
    let ticket = effects.into_iter().find_map(|effect| {
        if let Effect::Launch(ticket, _) = effect {
            Some(ticket)
        } else {
            None
        }
    });
    let stray = core.shell.finished.stray();
    ticket.expect("the listener's launch").launched(stray)
}

/// A pipe a step dropped is listed though the step's first effect stops at
/// a miss, since the step finished; one the stop itself drops is not.
#[test]
fn a_pipe_dropped_by_a_step_whose_first_effect_misses_is_listed_alone() {
    let one = NonZeroU32::MIN;
    let id = LogId::Core {
        pid: one,
        generation: one,
    };
    let memory = Memory::start(id).unwrap();
    first_table(memory.recorder);
    let process = Process::of(memory.log().unwrap());
    let thread = *process.threads.keys().next().unwrap();
    let judge = Rc::new(RefCell::new(Judge::default()));
    let world = Rc::new(RefCell::new(World::new(
        Rc::new(process),
        Rc::clone(&judge),
    )));
    let started = Started {
        folder: std::path::PathBuf::new(),
        settings: Settings::default(),
        ignored: Vec::new(),
        ready: None,
        frequency: std::num::NonZeroU64::MIN,
        profile: verbatim_recording::line::Profile::Debug,
    };
    let from = (super::From::Start, false);
    let mut core = Core::holding(
        (id, thread),
        world,
        started,
        from,
        Ok(super::Held::nothing()),
    );
    let (stepped, unfinished) = (listener_pipe(&core), listener_pipe(&core));

    // As `serve::steps` makes a step: its view is published, then its
    // effects are applied.
    drop(stepped);
    Shell::publish(&mut core.shell, None, &by());
    let ran = core.shell.apply(
        Effect::Check(Vec::new()),
        Time(0),
        None,
        &by(),
        &mut Vec::new(),
    );
    assert!(matches!(ran, Err(Stopped::Missed(_))), "{ran:?}");
    drop(unfinished);
    core.ended(&ran);

    let judge = judge.borrow();
    let strays = judge.misses.iter();
    let strays = strays.filter(|miss| miss.contains("open pipe undischarged"));
    assert_eq!(strays.count(), 1, "{:?}", judge.misses);
}
