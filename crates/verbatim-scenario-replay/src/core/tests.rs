//! A replayed Core's stop at a miss, and which of its turns check its timer.

use std::cell::RefCell;
use std::num::NonZeroU32;
use std::rc::Rc;

use verbatim_config::Settings;
use verbatim_model::Pid;
use verbatim_recording::ids::{Dir, LogId, PipeId, Places, ReaderRole};
use verbatim_recording::line::{Apartment, Kind};
use verbatim_recording::memory::Memory;
use verbatim_recording::recorder::Registered;

use super::timer::Check;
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
    core.woken(&[take], &mut std::collections::BTreeMap::new());
    assert!(matches!(core.state, State::Missed(_)), "{:?}", core.state);
    assert!(core.reducer().is_none());
    let judge = judge.borrow();
    assert_eq!(judge.misses.len(), 1, "{:?}", judge.misses);
    assert!(judge.departures.is_empty(), "{:?}", judge.departures);
}

/// A message that came as Core's timer fell due is taken by the wake whose
/// check its `due` line made, so its turn makes no other; a later message's
/// turn makes its own. The lines are in the order a dump of a real Core
/// held them: a check's clock read, the `due` line, its step's clock read,
/// the `take`, its step's clock read.
#[test]
fn a_message_that_came_as_the_timer_fell_due_is_checked_once() {
    let id = LogId::Core {
        pid: NonZeroU32::MIN,
        generation: NonZeroU32::MIN,
    };
    let memory = Memory::start(id).unwrap();
    std::thread::scope(|scope| {
        scope.spawn(|| {
            let recorder = memory.recorder;
            let registered = recorder.thread("main", "main", Apartment::None);
            assert!(matches!(registered, Registered::Now), "{registered:?}");
            let mut places = Places::new(PipeId {
                child: LogId::Reader {
                    role: ReaderRole::Outpost,
                    pid: NonZeroU32::MIN,
                    generation: NonZeroU32::MIN,
                    peer: std::num::NonZeroU64::MIN,
                },
                dir: Dir::ToCore,
            });
            let first = recorder.receive(places.next_place(), "a message");
            recorder.clock(10);
            recorder.due();
            recorder.clock(11);
            recorder.take(first);
            recorder.clock(12);
            let second = recorder.receive(places.next_place(), "a message");
            recorder.clock(13);
            recorder.take(second);
            recorder.clock(14);
        });
    });
    let process = Process::of(memory.log().unwrap());
    let thread = *process
        .threads
        .iter()
        .find(|(_, thread)| thread.name.as_deref() == Some("main"))
        .unwrap()
        .0;
    let place = |of: fn(&Kind) -> bool| -> Vec<usize> {
        let lines = process.lines.iter().enumerate();
        lines
            .filter(|(_, line)| of(&line.kind))
            .map(|(place, _)| place)
            .collect()
    };
    let due = place(|kind| matches!(kind, Kind::Due(_)));
    let takes = place(|kind| matches!(kind, Kind::Take(_)));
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
    let core = Core::new((id, thread), Rc::clone(&world), started, from).unwrap();
    let check_at = |place: usize| {
        let Some(Kind::Take(take)) = core.shell.line(place) else {
            panic!("a take at {place}");
        };
        core.check_of(&take, place)
    };
    world.borrow_mut().enter(thread, due[0]);
    assert_eq!(world.borrow_mut().now(), 10, "the timer's check");
    assert_eq!(world.borrow_mut().now(), 11, "the timer's step");
    assert!(matches!(check_at(takes[0]), Check::Made));
    world.borrow_mut().enter(thread, takes[0]);
    assert_eq!(world.borrow_mut().now(), 12, "the first message's step");
    world.borrow_mut().enter(thread, takes[1]);
    assert!(matches!(check_at(takes[1]), Check::Own));
    assert_eq!(judge.borrow().departures, Vec::<String>::new());
}
