//! What ends a reader's root with no message and no item, live and then
//! replayed from the lines that wrote, and a message that does not encode:
//! both by the shell's one neutral half, so that the live root and the
//! replayed one end alike.

use std::collections::BTreeSet;
use std::convert::Infallible;

use verbatim_listener_logic_rewrite::root::ListenerRoot;
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_protocol::peer::{Cached, ListenerTell, PropertyRead, PropertyReads};
use verbatim_reader_rules_rewrite::shell::{Ending, Reading as PipeReading, Woke};
use verbatim_recording::line::{Halt, Line};
use verbatim_recording::recorder::{Carrier, carrier};
use verbatim_windows_calls::api::{ClockApi, Frames, LiveTurns};
use verbatim_windows_calls::json::MAX_BODY_BYTES;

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

/// A focus tell whose cached name alone is as long as a frame may be.
fn too_long_for_a_frame() -> FromListener {
    let mut tell = fixtures::focus(3);
    tell.cached = Cached::new(PropertyReads(vec![PropertyRead {
        id: PropertyId::Name,
        value: Ok(Some(PropertyValue::Text("x".repeat(MAX_BODY_BYTES)))),
    }]))
    .expect("a name's text");
    FromListener::Event(Box::new(ListenerTell::UiaFocus(tell)))
}

/// A message to Core that does not encode ends the replayed reader where it
/// ended the live one (`verbatim-live`'s shell tests), before what its step
/// made after it, with no line of the log's asked for and none listed.
#[test]
fn a_message_that_does_not_encode_ends_the_reader_with_no_line() {
    let Logged { world, judge, .. } = world_of(|_| ());
    let mut bench = bench(&world);
    let mut left = Left::default();
    let start = bench.before();
    let effects = vec![
        Effect::Send(too_long_for_a_frame()),
        Effect::Start(WorkerId::mint(1)),
    ];
    let made = shell::make(&mut bench, effects, &start, &mut left);
    let Err(Stopped::Ends(Ending::WriteFailed(error))) = made else {
        panic!("{made:?}");
    };
    assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
    assert_eq!(bench.did(), [], "neither the message nor the worker");
    assert_eq!(*judge.borrow(), Judge::default());
}
