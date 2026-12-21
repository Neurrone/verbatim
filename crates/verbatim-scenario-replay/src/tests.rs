//! The replay's whole-recording checks.

use std::num::{NonZeroU32, NonZeroU64};
use std::rc::Rc;
use verbatim_recording::recorder::testing::TestLines as _;
use verbatim_recording::recorder::{Carrier, Parts as _, carrier};

use verbatim_recording::ids::{Dir, LogId, PipeId, PipePlace, ReaderRole};
use verbatim_recording::line::{Gap, Kind, Line};
use verbatim_recording::memory::Memory;

use super::{lost, read_past};
use crate::judge::Judge;
use crate::recording::Process;

/// A process whose log a recorder wrote one clock read into.
fn written() -> Process {
    let memory = Memory::start(LogId::Core {
        pid: NonZeroU32::MIN,
        generation: NonZeroU32::MIN,
    })
    .unwrap();
    memory.recorder.clock(5);
    Process::of(memory.log().unwrap())
}

/// A log that lost lines in a `gap` fails the scenario, and one that lost
/// none does not.
#[test]
fn a_gap_is_a_miss() {
    let whole = written();
    let mut judge = Judge::default();
    lost(&[Rc::new(whole)], &mut judge);
    assert!(judge.misses.is_empty(), "{:?}", judge.misses);

    let mut gapped = written();
    let last = gapped.lines.last().unwrap().clone();
    gapped.lines.push(Line {
        kind: Kind::Gap(Gap {
            lost: NonZeroU64::new(3).unwrap(),
        }),
        ..last
    });
    lost(&[Rc::new(gapped)], &mut judge);
    assert_eq!(judge.misses.len(), 1, "{:?}", judge.misses);
    assert!(
        judge.misses[0].contains("lost 3 lines"),
        "{:?}",
        judge.misses
    );
}

/// The place `place` on the pipe to Core of the reader of process id `pid`.
fn at(pid: u32, place: u32) -> PipePlace {
    PipePlace {
        pipe: PipeId {
            child: LogId::Reader {
                role: ReaderRole::Listener,
                pid: NonZeroU32::new(pid).unwrap(),
                generation: NonZeroU32::MIN,
                peer: NonZeroU64::MIN,
            },
            dir: Dir::ToCore,
        },
        place: NonZeroU32::new(place).unwrap(),
    }
}

/// Core's log `core` with a `receive` of the message at `at`.
fn received(mut core: Process, at: PipePlace) -> Process {
    use verbatim_recording::line::{Json, Receive};
    let last = core.lines.last().unwrap().clone();
    core.lines.push(Line {
        kind: Kind::Receive(Receive {
            at,
            item: Json::of(&serde_json::json!({})).unwrap(),
        }),
        ..last
    });
    core
}

/// Core read past a message where its log holds a later one of the same
/// pipe's, which it reads in order; one it read none after was in flight as
/// either process ended, or dropped with its pipe.
#[test]
fn core_read_past_a_message_only_where_it_read_a_later_one_of_its_pipes() {
    let core = received(received(written(), at(7, 1)), at(8, 3));
    assert!(!read_past(&core, at(7, 2)), "in flight");
    let past = received(written(), at(7, 3));
    assert!(read_past(&past, at(7, 2)), "read past");
}

/// A thread whose `thread` line a dump's window lost is named by the root
/// part's thread table, which holds every thread numbered before it.
#[test]
fn a_thread_whose_thread_line_was_lost_is_named_by_the_root_parts_table() {
    use verbatim_recording::line::{Apartment, Json, Origin};
    use verbatim_recording::recorder::{Checkpoints, Window};
    let id = LogId::Core {
        pid: NonZeroU32::MIN,
        generation: NonZeroU32::MIN,
    };
    let memory = Memory::windowed(id, Window::Bytes(NonZeroU64::new(400).unwrap())).unwrap();
    let recorder = memory.recorder;
    std::thread::scope(|scope| {
        scope.spawn(|| {
            let _ = recorder.thread("worker", "worker", Apartment::None);
            recorder.clock(1);
        });
    });
    loop {
        match Carrier::<carrier::Part>::of(recorder).due() {
            Checkpoints::Counting(_) => recorder.clock(7),
            Checkpoints::Due(due) => {
                let state = Json::of(&serde_json::json!({})).unwrap();
                assert!(due.write(state, Vec::new()).is_some());
                break;
            }
            Checkpoints::Never => panic!("no checkpoint will be due"),
        }
    }
    let mut log = memory.log().unwrap();
    let lost = log
        .lines
        .iter()
        .position(|line| {
            matches!(&line.line.kind, Kind::Thread(start) if start.name.as_deref() == Some("worker"))
        })
        .unwrap();
    let Origin::Thread(worker) = log.lines[lost].line.th else {
        panic!("a thread's line");
    };
    log.lines.remove(lost);
    let process = Process::of(log);
    assert_eq!(process.threads[&worker].name.as_deref(), Some("worker"));
}
