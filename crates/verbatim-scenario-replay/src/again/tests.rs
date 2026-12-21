//! What is delivered again is what shows, or nothing.

use std::num::{NonZeroU32, NonZeroU64};
use verbatim_windows_calls::api::route::Route;

use serde_json::{Value, json};
use verbatim_recording::ids::{Dir, LogId, PipeId, PipePlace, ReaderRole};
use verbatim_recording::line::{Apartment, Kind};
use verbatim_recording::memory::Memory;
use verbatim_recording::recorder::Recorder;
use verbatim_recording::recorder::testing::TestLines as _;
use verbatim_recording::threads;

use super::Again;
use crate::recording::Process;

const CORE: LogId = LogId::Core {
    pid: NonZeroU32::MIN,
    generation: NonZeroU32::MIN,
};

const READER: LogId = LogId::Reader {
    role: ReaderRole::Listener,
    pid: NonZeroU32::MIN,
    generation: NonZeroU32::MIN,
    peer: NonZeroU64::MIN,
};

/// The place `at` of the reader's pipe of direction `dir`.
fn place(dir: Dir, at: u32) -> PipePlace {
    PipePlace {
        pipe: PipeId { child: READER, dir },
        place: NonZeroU32::new(at).unwrap(),
    }
}

/// The log `id` whose thread named `name` wrote what `write` writes.
fn log(id: LogId, name: &'static str, write: impl FnOnce(&Recorder) + Send) -> Process {
    let memory = Memory::start(id).unwrap();
    std::thread::scope(|scope| {
        scope.spawn(|| {
            let _ = memory.recorder.thread(name, "main", Apartment::None);
            write(memory.recorder);
        });
    });
    Process::of(memory.log().unwrap())
}

/// The places of the lines of `log` that `is` picks.
fn places(log: &Process, is: fn(&Kind) -> bool) -> Vec<usize> {
    let lines = 0..log.lines.len();
    lines.filter(|place| is(&log.lines[*place].kind)).collect()
}

fn took(recorder: &Recorder, item: &Value) {
    recorder.take(recorder.send(Route::CoreInbox, item));
}

fn ask(number: u64, what: &str) -> Value {
    json!({"Ask": {"number": number, "ask": what}})
}

fn idle(number: u64) -> Value {
    json!({"Answer": {"number": number, "outcome": {"Result": "Idle"}}})
}

/// A dump asked for after an `AwaitIdle` is passed over for it; with no
/// `AwaitIdle` before the start point, or no `Ask` of Core's read after it,
/// nothing is delivered again.
#[test]
fn a_hand_off_that_shows_nothing_twice_is_never_delivered_again() {
    let await_idle = json!({"Control": {
        "AwaitIdle": {"after": null, "within": {"secs": 5, "nanos": 0}}
    }});
    let dump = json!({"Control": "DumpRecorder"});
    let core = |first: &Value| {
        log(CORE, threads::CORE, |recorder| {
            took(recorder, first);
            took(recorder, &dump);
            recorder.pipe_send(place(Dir::ToChild, 1));
        })
    };
    let reads = |at, message: Value| {
        let read = log(READER, threads::MAIN, |recorder| {
            recorder.take(recorder.receive(place(Dir::ToChild, at), &message));
        });
        [(read, 0)]
    };
    let is_take = |kind: &Kind| matches!(kind, Kind::Take(_));

    let awaited = core(&await_idle);
    let takes = places(&awaited, is_take);
    let root = takes[1] + 1;
    let asked = reads(1, ask(7, "Ping"));
    let found =
        |readers: &[(Process, usize)]| Again::of_core(&awaited, root, readers).map(Again::place);
    assert_eq!(found(&asked), Some(takes[0]));
    assert_eq!(found(&[]), None, "nothing read it");
    assert_eq!(found(&reads(1, json!({"HeldView": {}}))), None, "no ask");
    assert_eq!(found(&reads(2, ask(7, "Ping"))), None, "sent before");
    let [(read, _)] = reads(1, ask(7, "Ping"));
    let past = read.lines.len();
    assert_eq!(found(&[(read, past)]), None, "before the reader's start");

    assert_eq!(Again::of_core(&awaited, takes[0], &asked), None);
    assert_eq!(Again::of_core(&core(&dump), root, &asked), None);
}

/// A reader is asked again the last `Barrier` it answered before its start
/// point, not a later request, and only where it answered one after it.
#[test]
fn a_reader_is_asked_again_only_what_its_later_answer_shows() {
    let reader = log(READER, threads::MAIN, |recorder| {
        for (at, what) in [(1, "Barrier"), (2, "Ping"), (3, "Barrier")] {
            recorder.take(recorder.receive(place(Dir::ToChild, at), ask(at.into(), what)));
            recorder.pipe_send(place(Dir::ToCore, at));
        }
    });
    let core = |last: Value| {
        log(CORE, threads::CORE, |recorder| {
            for (at, message) in [(1, idle(1)), (2, json!("Pong")), (3, last)] {
                recorder.take(recorder.receive(place(Dir::ToCore, at), message));
            }
        })
    };
    let receives = places(&reader, |kind| matches!(kind, Kind::Receive(_)));
    let root = receives[2];
    let found = |core: &Process, root| Again::of_reader(&reader, core, root).map(Again::place);
    assert_eq!(found(&core(idle(3)), root), Some(receives[0]));
    assert_eq!(
        found(&core(json!("Pong")), root),
        None,
        "none answered after"
    );
    assert_eq!(found(&core(idle(3)), receives[0]), None, "none read before");
    assert_eq!(
        found(&core(idle(3)), receives[0] + 1),
        None,
        "it was not answered yet"
    );
}
