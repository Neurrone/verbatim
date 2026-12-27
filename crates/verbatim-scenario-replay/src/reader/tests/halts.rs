//! What ends a reader's root with no message and no item, live and then
//! replayed from the lines that wrote: both by the shell's one neutral half,
//! so that the live root and the replayed one end alike.

use std::collections::BTreeSet;
use std::convert::Infallible;

use verbatim_listener_logic_rewrite::root::ListenerRoot;
use verbatim_reader_rules_rewrite::shell::{Reading as PipeReading, Woke};
use verbatim_recording::line::{Halt, Line};
use verbatim_recording::recorder::{Carrier, carrier};
use verbatim_windows_calls::api::{ClockApi, Frames, LiveTurns};

use super::*;

/// A clock that stands still.
struct Still;

impl ClockApi for Still {
    type Unread = Infallible;

    fn now(&mut self) -> Result<u64, Infallible> {
        Ok(1)
    }
}

/// How a live turn of a root's ended, by its text, and the kinds of the lines
/// it wrote.
fn ended_live(memory: &Memory, woke: Woke<Element, FromListener>) -> (String, Vec<Kind>) {
    let other = world_of(|_| ());
    let mut root = ListenerRoot::<Element>::new(BTreeSet::new(), Vec::new());
    let before = memory.log().unwrap().lines.len();
    let start = Carrier::<carrier::Start>::of(memory.recorder);
    let mut turns = LiveTurns::of_thread(Still, start).unwrap();
    let mut left = Left::default();
    let ran = shell::turn(
        &mut root,
        &mut bench(&other.world),
        &mut turns,
        woke,
        &mut left,
    );
    let Err(Stopped::Ends(ending)) = ran else {
        panic!("it goes on: {ran:?}");
    };
    let _after = turns.over(&shell::over(&ending, shell::exit_code(&ending)));
    let mut lines = memory.log().unwrap().lines;
    let wrote = lines.split_off(before);
    let kinds = wrote.into_iter().map(|line| line.line.kind);
    (format!("{ending:?}"), kinds.collect())
}

/// A wake that ends a root, with the `halt` line it writes.
type Case = fn() -> (Woke<Element, FromListener>, Halt);

/// A read of Core's pipe with no frame, which stands so.
fn read(then: PipeReading) -> Woke<Element, FromListener> {
    let frames = Frames::read(&mut NonZeroU32::MIN.clone(), Vec::new());
    Woke::Read { frames, then }
}

/// Windows' failure of a handle that is none.
fn failed() -> io::Error {
    io::Error::from_raw_os_error(6)
}

/// A pipe that ended or failed, bytes that are no frame, a frame that is not
/// JSON and a failed wait.
const CASES: [Case; 5] = [
    || (read(PipeReading::Ended(Ok(()))), Halt::PipeEnded),
    || {
        let halt = Halt::PipeFailed(IoFailure::of(&failed()));
        (read(PipeReading::Ended(Err(failed()))), halt)
    },
    || {
        let why = "too long".to_owned();
        (
            read(PipeReading::Undecoded(why.clone())),
            Halt::Unframed(why),
        )
    },
    || {
        let (mut next, body) = (NonZeroU32::MIN, vec![b'{', 0xff]);
        let frames = Frames::read(&mut next, vec![body.clone()]);
        let place = NonZeroU32::MIN;
        let then = PipeReading::Going;
        (Woke::Read { frames, then }, Halt::NotJson { place, body })
    },
    || {
        let halt = Halt::Wait(IoFailure::of(&failed()));
        (Woke::Unwaited(failed()), halt)
    },
];

/// Each ends the live root by its own `halt` line, with the loop's `over`
/// next, and the replayed one from those lines, with nothing listed.
#[test]
fn what_ends_a_root_with_no_input_ends_it_in_the_replay_too() {
    for case in CASES {
        // On a thread of its own, since a loop that is over opens no other.
        std::thread::spawn(move || ends_alike(case)).join().unwrap();
    }
}

fn ends_alike(case: Case) {
    let (woke, halt) = case();
    let mut live = String::new();
    let (mut reader, logged) = super::registration::started(|memory| {
        let (ending, kinds) = ended_live(memory, woke);
        let [first, Kind::Over(_)] = kinds.as_slice() else {
            panic!("{ending}: {kinds:?}");
        };
        assert_eq!(*first, Kind::Halt(halt.clone()));
        memory.recorder.quits();
        live = ending;
    });
    let halts = |line: &Line| matches!(line.kind, Kind::Halt(_));
    let place = {
        let world = logged.world.borrow();
        world.process().lines.iter().position(halts).unwrap()
    };
    let written = reader.turn(
        (crate::recording::ReaderThread::Root, &Kind::Halt(halt)),
        (logged.thread, place),
    );
    assert!(written.is_empty() && reader.ended(), "{live}");
    assert_eq!(*logged.judge.borrow(), Judge::default(), "{live}");
}
