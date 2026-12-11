//! The replay's matching of a typed call to its recorded answer
//! (`docs/design/recording.md`, section 5.1), over a log a recorded API
//! wrote.

#![expect(clippy::unwrap_used, reason = "a test fails by panicking")]

use std::cell::RefCell;
use std::convert::Infallible;
use std::num::NonZeroU32;
use std::rc::Rc;

use verbatim_recording::api::{Objects, ProcessApi, Recorded, Replayed};
use verbatim_recording::ids::LogId;
use verbatim_recording::memory::Memory;
use verbatim_recording::utf16::Utf16;

use super::{Turns, World};
use crate::judge::Judge;
use crate::recording::Process;

/// Processes whose image names their id, and which a second open finds
/// created later, as a process id reused.
#[derive(Debug, Default)]
struct Fake {
    opened: u64,
}

impl Objects for Fake {
    type Element = u32;
    type Range = u32;
    type Object = u32;
    type Process = u32;
    type Request = u32;
    type Walker = u32;
    type Condition = u32;
    type Pattern = u32;
    type Miss = Infallible;
}

impl ProcessApi for Fake {
    fn open(&mut self, pid: &u32) -> Result<Result<u32, i32>, Infallible> {
        self.opened += 1;
        Ok(if *pid == 0 { Err(-1) } else { Ok(*pid) })
    }

    fn exit_code(&mut self, _: &u32) -> Result<Result<u32, i32>, Infallible> {
        Ok(Ok(259))
    }

    fn created(&mut self, _: &u32) -> Result<Result<u64, i32>, Infallible> {
        Ok(Ok(self.opened))
    }

    fn image(&mut self, pid: &u32) -> Result<Result<Utf16, i32>, Infallible> {
        Ok(Ok(Utf16::from(format!("{pid}.exe").as_str())))
    }
}

/// What a session reads: process 7 opened twice, each with its creation
/// time, and a process that cannot be opened.
fn session<A: ProcessApi>(api: &mut A) -> Result<(u64, u64, i32), A::Miss> {
    let first = api.open(&7)?.unwrap();
    let created = api.created(&first)?.unwrap();
    drop(first);
    let again = api.open(&7)?.unwrap();
    let later = api.created(&again)?.unwrap();
    let refused = api.open(&0)?.unwrap_err();
    Ok((created, later, refused))
}

/// The world over what `record` wrote through a recorded API, with its
/// judge, in a turn of the writing thread that holds every line.
fn replaying(record: impl FnOnce(&mut Recorded<Fake>)) -> (Turns, Rc<RefCell<Judge>>) {
    let memory = Memory::start(LogId::Core {
        pid: NonZeroU32::MIN,
        generation: NonZeroU32::MIN,
    })
    .unwrap();
    record(&mut Recorded::new(Fake::default(), memory.recorder));
    let process = Process::of(memory.log().unwrap());
    let thread = *process.threads.keys().next().unwrap();
    let judge = Rc::new(RefCell::new(Judge::default()));
    let mut world = World::new(Rc::new(process), Rc::clone(&judge));
    world.resume(thread, 0);
    (Turns(Rc::new(RefCell::new(world))), judge)
}

/// Each call takes the next unused recorded call equal to it, so the
/// second of two equal opens takes the second's answer, and the session
/// replays as it ran, with no miss and no departure.
#[test]
fn each_call_takes_the_next_unused_equal_call() {
    let mut recorded = None;
    let (turns, judge) = replaying(|api| recorded = Some(session(api).unwrap()));
    let replayed = session(&mut Replayed::new(turns)).unwrap();
    assert_eq!(Some(replayed), recorded);
    assert_eq!(replayed.0 + 1, replayed.1, "the second open's own answer");
    let judge = judge.borrow();
    assert!(judge.misses.is_empty(), "{:?}", judge.misses);
    assert!(judge.departures.is_empty(), "{:?}", judge.departures);
}

/// A call the recording lacks, or one past the recorded count, is a miss,
/// listed, never a default.
#[test]
fn a_call_past_the_recorded_ones_is_a_miss() {
    let (turns, judge) = replaying(|api| {
        api.open(&7).unwrap().unwrap();
    });
    let mut replayed = Replayed::new(turns);
    assert!(replayed.open(&7).unwrap().is_ok());
    assert!(
        replayed.open(&7).is_err(),
        "a second open was never recorded"
    );
    assert!(replayed.open(&8).is_err(), "process 8 was never opened");
    assert_eq!(
        judge.borrow().misses.len(),
        2,
        "{:?}",
        judge.borrow().misses
    );
}
