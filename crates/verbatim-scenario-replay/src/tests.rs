//! The replay's whole-recording checks.

use std::num::{NonZeroU32, NonZeroU64};
use std::rc::Rc;
use verbatim_recording::recorder::testing::TestLines as _;
use verbatim_recording::recorder::{Carrier, Parts as _, carrier};

use verbatim_recording::ids::{Dir, LogId, PipeId, PipePlace, ReaderRole};
use verbatim_recording::line::{Gap, Kind, Line};
use verbatim_recording::memory::Memory;

use super::lost;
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

/// The place `place` on the pipe from the listener to Core.
fn from_listener(place: u32) -> PipePlace {
    let one = NonZeroU32::MIN;
    PipePlace {
        pipe: PipeId {
            child: LogId::Reader {
                role: ReaderRole::Listener,
                pid: one,
                generation: one,
                peer: NonZeroU64::MIN,
            },
            dir: Dir::ToCore,
        },
        place: NonZeroU32::new(place).unwrap(),
    }
}

/// What is found of a Core whose pipe thread read the messages at places 5
/// and 6 of the listener's, and whose own thread took those `taken` says, in
/// that order.
fn found_of_taking(taken: &[u32]) -> Vec<String> {
    let core = Memory::start(LogId::Core {
        pid: NonZeroU32::MIN,
        generation: NonZeroU32::MIN,
    })
    .unwrap();
    let mut read = std::collections::BTreeMap::new();
    for place in [5, 6] {
        read.insert(place, core.recorder.receive(from_listener(place), ()));
    }
    for place in taken {
        core.recorder.take(read.remove(place).unwrap());
    }
    let mut judge = Judge::default();
    lost(&[Rc::new(Process::of(core.log().unwrap()))], &mut judge);
    judge.misses
}

/// A message Core's pipe thread read and its own thread passed over, as it
/// took the next, was lost in Core's inbox, which is a miss; one read after the
/// last it took was still waiting as the log ended.
#[test]
fn a_message_cores_thread_passed_over_is_a_miss() {
    assert_eq!(found_of_taking(&[5, 6]), Vec::<String>::new());
    assert_eq!(found_of_taking(&[5]), Vec::<String>::new());
    assert_eq!(found_of_taking(&[]), Vec::<String>::new());
    let found = found_of_taking(&[6]);
    assert_eq!(found.len(), 1, "{found:?}");
}

/// A reader's root takes a message as it reads it, so one place it never read
/// is passed over; past lost lines, which may have held it, none is.
#[test]
fn a_message_a_readers_root_never_read_is_a_miss_unless_lines_were_lost() {
    let mut at = from_listener(5);
    at.pipe.dir = Dir::ToChild;
    let read = |place| PipePlace {
        place: NonZeroU32::new(place).unwrap(),
        ..at
    };
    let found = |places: &[u32], lost: bool| {
        let memory = Memory::start(at.pipe.child).unwrap();
        for place in places {
            let _ = memory.recorder.receive(read(*place), ());
        }
        let mut process = Process::of(memory.log().unwrap());
        if lost {
            let last = process.lines.pop().unwrap();
            let gap = Kind::Gap(Gap {
                lost: NonZeroU64::MIN,
            });
            process.lines.push(Line {
                kind: gap,
                ..last.clone()
            });
            process.lines.push(last);
        }
        super::passed_over(&process)
    };
    assert_eq!(found(&[5, 6, 7], false), Vec::<String>::new());
    let passed = found(&[5, 7], false);
    assert_eq!(passed.len(), 1, "{passed:?}");
    assert_eq!(found(&[5, 7], true), Vec::<String>::new());
}
