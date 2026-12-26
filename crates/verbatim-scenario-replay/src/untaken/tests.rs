//! Which messages were never taken, by the lines of Core's log and a reader's.

use std::collections::BTreeMap;
use std::num::{NonZeroU32, NonZeroU64};
use std::rc::Rc;

use verbatim_recording::ids::{Dir, LogId, PipeId, PipePlace, ReaderRole};
use verbatim_recording::load::Lacks;
use verbatim_recording::memory::Memory;
use verbatim_recording::recorder::testing::TestLines as _;

use super::untaken;
use crate::recording::Process;

const CORE: LogId = LogId::Core {
    pid: NonZeroU32::MIN,
    generation: NonZeroU32::MIN,
};

const READER: LogId = LogId::Reader {
    role: ReaderRole::Outpost,
    pid: NonZeroU32::MIN,
    generation: NonZeroU32::MIN,
    peer: NonZeroU64::MIN,
};

/// The message at `place` of the reader's pipe, that way.
fn at(dir: Dir, place: u32) -> PipePlace {
    PipePlace {
        pipe: PipeId { child: READER, dir },
        place: NonZeroU32::new(place).unwrap(),
    }
}

/// `id`'s log as `write` wrote it, which `lacks` a line at its start.
fn log(id: LogId, lacks: bool, write: impl FnOnce(&Memory)) -> Rc<Process> {
    let memory = Memory::start(id).unwrap();
    write(&memory);
    let mut log = memory.log().unwrap();
    let first = log.lines.first().unwrap().n;
    log.lacks = lacks.then_some(Lacks { first, count: 1 });
    Rc::new(Process::of(log))
}

/// What Core's log and a reader's say was not taken, by receiver.
fn found(core: &Rc<Process>, reader: &Rc<Process>) -> Vec<(LogId, String)> {
    let made = BTreeMap::from([(at(Dir::ToChild, 2), "the second".to_owned())]);
    untaken(&[Rc::clone(core), Rc::clone(reader)], |_, _| true, &made)
}

/// A message past the last one its receiver read, and one Core read and never
/// took, are listed, the first with what the replay wrote of it.
#[test]
fn a_message_past_the_last_one_taken_is_listed() {
    let core = log(CORE, false, |memory| {
        let recorder = memory.recorder;
        recorder.pipe_send(at(Dir::ToChild, 1));
        recorder.pipe_send(at(Dir::ToChild, 2));
        recorder.take(recorder.receive(at(Dir::ToCore, 1), "taken"));
        let _ = recorder.receive(at(Dir::ToCore, 2), "read alone");
    });
    let reader = log(READER, false, |memory| {
        let recorder = memory.recorder;
        let _ = recorder.receive(at(Dir::ToChild, 1), "the first");
        for place in 1..=3 {
            recorder.pipe_send(at(Dir::ToCore, place));
        }
    });
    let found = found(&core, &reader);
    let expected = [
        (READER, "Core's message at place 2 on", "the second"),
        (CORE, "a message to Core at place 2 on", "\"read alone\""),
        (CORE, "a message to Core at place 3 on", "content unknown"),
    ];
    assert_eq!(found.len(), expected.len(), "{found:?}");
    for ((of, what), (receiver, named, content)) in found.iter().zip(expected) {
        assert_eq!(*of, receiver, "{what}");
        assert!(what.starts_with(named) && what.contains(content), "{what}");
    }
}

/// A receiver whose log lacks lines, and holds no read of the pipe, may have taken
/// the message in one of those.
#[test]
fn a_message_that_lost_lines_may_have_taken_is_not_listed() {
    let core = log(CORE, false, |memory| {
        memory.recorder.pipe_send(at(Dir::ToChild, 1));
    });
    for (lacks, listed) in [(false, 1), (true, 0)] {
        let reader = log(READER, lacks, |memory| memory.recorder.clock(1));
        assert_eq!(found(&core, &reader).len(), listed, "lacks {lacks}");
    }
}
