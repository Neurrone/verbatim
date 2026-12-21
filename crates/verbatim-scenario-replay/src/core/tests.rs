//! A replayed Core's stop at a miss.

use std::cell::RefCell;
use std::num::NonZeroU32;
use std::rc::Rc;

use verbatim_config::Settings;
use verbatim_core_rewrite::ToChild;
use verbatim_model::Pid;
use verbatim_protocol::peer::message::{Handled, ToUnassignedOutpost};
use verbatim_protocol::peer::{PeerGeneration, RequestNumber};
use verbatim_recording::ids::{Dir, LogId, PipeId, PipePlace, Places, ReaderRole};
use verbatim_recording::line::{Apartment, Kind, Sent};
use verbatim_recording::memory::Memory;
use verbatim_recording::recorder::Registered;

use super::{Core, Started, State};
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
            let registered = memory.recorder.thread("main", "main", Apartment::None);
            assert!(matches!(registered, Registered::Now), "{registered:?}");
            let sent = memory.recorder.send("not Core's start");
            memory.recorder.take(sent);
        });
    });
    let process = Process::of(memory.log().unwrap());
    let thread = *process
        .threads
        .iter()
        .find(|(_, thread)| thread.name.as_deref() == Some("main"))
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
        settings: Settings::default(),
        ignored: vec![Pid::of::<7>()],
        ready: None,
        frequency: std::num::NonZeroU64::MIN,
    };
    let log = LogId::Core {
        pid: NonZeroU32::MIN,
        generation: NonZeroU32::MIN,
    };
    let from = (super::From::Start, false, std::collections::BTreeMap::new());
    let mut core = Core::new((log, thread), world, started, from).unwrap();
    assert!(matches!(core.state, State::Missed(_)), "{:?}", core.state);
    let misses = judge.borrow().misses.clone();
    assert!(
        matches!(misses.as_slice(), [open] if open.contains("Open")),
        "{misses:?}"
    );
    core.woken(take, &mut std::collections::BTreeMap::new());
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
        settings: Settings::default(),
        ignored: Vec::new(),
        ready: None,
        frequency: std::num::NonZeroU64::MIN,
    };
    let from = (super::From::Start, false, std::collections::BTreeMap::new());
    let mut core = Core::new((id, thread), world, started, from).unwrap();
    let generation = PeerGeneration(RequestNumber(std::num::NonZeroU64::MIN));
    core.shell.children.insert(generation, child);
    let asked = |number| {
        ToChild::Unassigned(ToUnassignedOutpost::Ping {
            number: RequestNumber(number),
            deadline: None,
            handled: Handled::NoneYet,
            trace: "core-1:1".parse().unwrap(),
        })
    };
    core.shell
        .write(generation, asked(std::num::NonZeroU64::MIN));
    core.shell
        .write(generation, asked(std::num::NonZeroU64::MAX));
    let written: Vec<PipePlace> = core.written().map(|(at, _)| at).collect();
    assert_eq!(written, recorded);
    let judge = judge.borrow();
    assert!(judge.misses.is_empty(), "{:?}", judge.misses);
    assert!(judge.departures.is_empty(), "{:?}", judge.departures);
}
