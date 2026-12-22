//! The cursor over one small log: a clock read, a process opened and a clock
//! read.

use std::num::NonZeroU32;

use verbatim_model::Pid;
use verbatim_recording::ids::LogId;
use verbatim_recording::memory::Memory;
use verbatim_recording::recorder::testing::TestLines as _;
use verbatim_recording::threads;
use verbatim_windows_calls::api::{ProcessApi as _, ProcessCall, Recorded};

use super::*;
use crate::world::tests::Fake;

/// What a replay asks for of the log's cursor.
#[derive(Clone, Copy, Debug)]
enum Asks {
    Clock,
    /// This process opened, and its answer.
    Opens(Pid),
}

const SEVEN: Asks = Asks::Opens(Pid::of::<7>());

/// How much a replay that asks for `asked` in turn is given before it is
/// stopped, and how many misses and notes that lists once it ends.
fn found(asked: &[Asks]) -> (usize, usize, usize) {
    let core = LogId::Core {
        pid: NonZeroU32::MIN,
        generation: NonZeroU32::MIN,
    };
    let memory = Memory::start(core).unwrap();
    let recorder = memory.recorder;
    let thread = std::thread::Builder::new().name(threads::CORE.to_owned());
    let writes = move || {
        recorder.clock(1);
        // Its `release` line is one the cursor passes over.
        let opened = Recorded::new(Fake::default(), recorder).open(&Pid::of::<7>());
        drop(opened.unwrap());
        recorder.clock(2);
    };
    thread.spawn(writes).unwrap().join().unwrap();
    let process = Rc::new(Process::of(memory.log().unwrap()));
    let judge = Rc::new(RefCell::new(Judge::default()));
    let thread = process.named(threads::CORE).unwrap();
    let start = ThreadStart::At(0);
    let mut cursor = Cursor::new((&process, &judge), thread, start).unwrap();
    let given = asked.iter().filter(|asks| match asks {
        Asks::Clock => cursor.clock().is_some(),
        Asks::Opens(pid) => {
            let call = Call::Process(ProcessCall::Open { pid: *pid });
            let number = cursor.call(&call);
            number.is_some_and(|number| cursor.within(number, &call).is_some())
        }
    });
    let given = given.count();
    cursor.finish();
    let judge = judge.borrow();
    assert!(judge.departures.is_empty(), "{judge:?}");
    (given, judge.misses.len(), judge.notes.len())
}

/// Each line asked for as the kind it is, in order, is given, and nothing is
/// listed.
#[test]
fn each_line_is_given_as_the_kind_asked_for() {
    assert_eq!(found(&[Asks::Clock, SEVEN, Asks::Clock]), (3, 0, 0));
}

/// A next line of another kind is a miss at once, and nothing after it is given
/// or listed.
#[test]
fn a_next_line_of_another_kind_is_a_miss() {
    assert_eq!(found(&[SEVEN, Asks::Clock]), (0, 1, 0));
}

/// So is one of the kind with other content.
#[test]
fn a_next_line_with_other_content_is_a_miss() {
    let eight = Asks::Opens(Pid::of::<8>());
    assert_eq!(found(&[Asks::Clock, eight, SEVEN]), (1, 1, 0));
}

/// A line the replay does not make is a miss where it asks for the one after, or
/// where it ends.
#[test]
fn a_line_too_many_is_a_miss() {
    assert_eq!(found(&[Asks::Clock, Asks::Clock]), (1, 1, 0));
    assert_eq!(found(&[Asks::Clock, SEVEN]), (2, 1, 0));
}

/// A line the replay makes and the log lacks is a miss where another line is
/// next, and past the last a note, given nothing.
#[test]
fn a_missing_line_is_a_miss_and_a_note_at_the_logs_end() {
    let (clock, twice) = (Asks::Clock, [Asks::Clock, SEVEN, SEVEN]);
    assert_eq!(found(&twice), (2, 1, 0));
    assert_eq!(found(&[clock, SEVEN, clock, clock, SEVEN]), (3, 0, 1));
}
