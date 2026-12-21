//! How a thread's last turn ended, by what its log holds alone.

use std::num::{NonZeroU32, NonZeroU64};

use verbatim_recording::ids::{LogId, ReaderRole};
use verbatim_recording::ids::{ObjectId, ThreadNo};
use verbatim_recording::line::{Delivered, Kind, PanicCatch};
use verbatim_recording::memory::Memory;
use verbatim_recording::recorder::testing::TestLines as _;
use verbatim_recording::recorder::{Recorder, Waits};
use verbatim_recording::threads::{EVENTS, MAIN, REGISTRATIONS, worker};
use verbatim_windows_calls::api::{Callback, MsaaCallback};

use super::{Process, TurnEnd};

/// What a turn's thread does in it.
type Does = fn(&'static Recorder);

fn nothing(_: &'static Recorder) {}

fn reads_the_clock(recorder: &'static Recorder) {
    recorder.clock(1);
}

fn hands_on(recorder: &'static Recorder) {
    drop(recorder.send(serde_json::json!({ "Completed": null })));
}

fn panics(recorder: &'static Recorder, catch: PanicCatch) {
    let backtrace = || verbatim_recording::line::Backtrace::NotCaptured;
    recorder.panic(
        ("a defect", "a.rs:1:1"),
        catch,
        backtrace,
        Waits::ForTheLock,
    );
}

fn panics_caught(recorder: &'static Recorder) {
    let edge = "a turn".to_owned();
    panics(recorder, PanicCatch::Caught { edge });
}

fn panics_uncaught(recorder: &'static Recorder) {
    panics(recorder, PanicCatch::Uncaught);
}

/// How the last turn of a listener's thread `name` ended that took `item` and
/// then did as `does` says, its main thread having gone on where `root_did`.
fn ended(name: &str, item: serde_json::Value, does: Does, root_did: bool) -> TurnEnd {
    let id = LogId::Reader {
        role: ReaderRole::Listener,
        pid: NonZeroU32::MIN,
        generation: NonZeroU32::MIN,
        peer: NonZeroU64::MIN,
    };
    let memory = Memory::start(id).unwrap();
    let recorder = memory.recorder;
    let on = |name: &str, run: Box<dyn FnOnce() + Send>| {
        let thread = std::thread::Builder::new().name(name.to_owned());
        thread.spawn(run).unwrap().join().unwrap();
    };
    if root_did {
        on(MAIN, Box::new(move || hands_on(recorder)));
    }
    let sent = recorder.send(item);
    let run = move || {
        let _ = recorder.take(sent);
        does(recorder);
    };
    on(name, Box::new(run));
    let process = Process::of(memory.log().unwrap());
    let thread = process.named(name).unwrap();
    let lines = &process.threads[&thread].lines;
    let take = |place: &usize| matches!(process.lines[*place].kind, Kind::Take(_));
    let at = lines.iter().position(take).unwrap();
    process.turn_end(thread, (at, lines.len()))
}

/// A last turn is open unless its log proves its end, and panicked at the
/// `panic` line it holds, which on a main thread only a caught panic's is.
#[test]
fn a_last_turn_is_open_unless_its_log_proves_its_end() {
    let job = || serde_json::json!({ "Job": null });
    let open = TurnEnd::Open { in_call: None };
    let worker = &*worker(1);
    for (name, item, does, root_did, end) in [
        (worker, job(), nothing as Does, true, open),
        (worker, job(), reads_the_clock, true, open),
        (worker, job(), hands_on, true, TurnEnd::Finished),
        (
            worker,
            serde_json::json!({ "End": "Done" }),
            nothing,
            true,
            TurnEnd::Finished,
        ),
        (REGISTRATIONS, job(), nothing, true, open),
        (REGISTRATIONS, job(), hands_on, true, TurnEnd::Finished),
        (EVENTS, job(), nothing, false, open),
        (EVENTS, job(), nothing, true, TurnEnd::Finished),
        // What a root or a hook's callback handed on proves nothing.
        (MAIN, job(), hands_on, false, open),
        (EVENTS, job(), hands_on, false, open),
        (MAIN, job(), panics_uncaught, false, open),
    ] {
        assert_eq!(ended(name, item, does, root_did), end, "{name}");
    }
    for (name, does) in [
        (worker, panics_caught as Does),
        (worker, panics_uncaught),
        (MAIN, panics_caught),
    ] {
        let end = ended(name, job(), does, false);
        assert!(matches!(end, TurnEnd::Panicked { .. }), "{name}: {end:?}");
    }
}

/// That the main thread went on proves that the hooks were set, and nothing
/// of a hook's callback after them: a last turn that is one's is open, in the
/// call it was in.
#[test]
fn a_hooks_last_callback_is_open_though_the_root_went_on() {
    let id = LogId::Reader {
        role: ReaderRole::Listener,
        pid: NonZeroU32::MIN,
        generation: NonZeroU32::MIN,
        peer: NonZeroU64::MIN,
    };
    let memory = Memory::start(id).unwrap();
    let recorder = memory.recorder;
    let on = |name: &str, run: Box<dyn FnOnce() + Send>| {
        let thread = std::thread::Builder::new().name(name.to_owned());
        thread.spawn(run).unwrap().join().unwrap();
    };
    on(MAIN, Box::new(move || hands_on(recorder)));
    on(
        EVENTS,
        Box::new(move || {
            // The clock's lines stand in for the hooks' and the callback's.
            recorder.clock(1);
            recorder.clock(2);
        }),
    );
    let mut log = memory.log().unwrap();
    let callback = log
        .lines
        .iter_mut()
        .rev()
        .find(|line| matches!(line.line.kind, Kind::Clock(_)));
    callback.unwrap().line.kind = Kind::Delivered(Delivered {
        to: ObjectId {
            thread: ThreadNo(NonZeroU32::MIN),
            n: NonZeroU32::MIN,
        },
        callback: Callback::Msaa(MsaaCallback::WinEvent {
            event: 0x8005,
            window: 1,
            object: -4,
            child: 0,
            thread: 1,
            time: 1,
        }),
        trace: NonZeroU64::MIN,
    });
    let process = Process::of(log);
    let thread = process.named(EVENTS).unwrap();
    let lines = &process.threads[&thread].lines;
    let at = |callback: bool| {
        let begins =
            |place: &usize| matches!(process.lines[*place].kind, Kind::Delivered(_)) == callback;
        lines.iter().position(begins).unwrap()
    };
    let last = lines.len();
    assert_eq!(
        process.turn_end(thread, (at(true), last)),
        TurnEnd::Open { in_call: None }
    );
    assert_eq!(
        process.turn_end(thread, (at(false), at(true))),
        TurnEnd::Finished
    );
}
