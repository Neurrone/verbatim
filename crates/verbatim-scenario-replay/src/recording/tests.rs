//! Where a turn of a thread's ends, and how its process ended, by its own log
//! alone.

use std::num::{NonZeroU32, NonZeroU64};

use verbatim_recording::ids::{LogId, ReaderRole};
use verbatim_recording::line::{
    Backtrace, End, Exit, Kind, Line, Origin, PanicCatch, StopWhy, Stopped,
};
use verbatim_recording::memory::Memory;
use verbatim_recording::recorder::testing::TestLines as _;
use verbatim_recording::recorder::{Recorder, Waits};
use verbatim_recording::threads::{MAIN, worker};

use super::Process;

/// A listener's log, written by its thread `name` as `write` says.
fn log(name: &str, write: impl FnOnce(&'static Recorder) + Send + 'static) -> Process {
    let memory = Memory::start(LogId::Reader {
        role: ReaderRole::Listener,
        pid: NonZeroU32::MIN,
        generation: NonZeroU32::MIN,
        peer: NonZeroU64::MIN,
    })
    .unwrap();
    let recorder = memory.recorder;
    let thread = std::thread::Builder::new().name(name.to_owned());
    thread
        .spawn(move || write(recorder))
        .unwrap()
        .join()
        .unwrap();
    Process::of(memory.log().unwrap())
}

/// A turn ends at its thread's `panic` line, which on a reader's main thread
/// only a caught panic's is: one outside its catch is its clean end's.
#[test]
fn a_turn_ends_at_its_panic_unless_it_is_a_readers_clean_ends() {
    let worker = &*worker(1);
    for (name, caught, panics) in [
        (worker, true, true),
        (worker, false, true),
        (MAIN, true, true),
        (MAIN, false, false),
    ] {
        let process = log(name, move |recorder| {
            recorder.input();
            let catch = if caught {
                let edge = "a turn".to_owned();
                PanicCatch::Caught { edge }
            } else {
                PanicCatch::Uncaught
            };
            let what = ("a defect", "a.rs:1:1");
            recorder.panic(what, catch, || Backtrace::NotCaptured, Waits::ForTheLock);
        });
        let thread = process.named(name).unwrap();
        let lines = &process.threads[&thread].lines;
        let take = |place: &usize| matches!(process.lines[*place].kind, Kind::Take(_));
        let at = lines.iter().position(take).unwrap();
        let panicked = process.panicked(thread, (at, lines.len()));
        assert_eq!(panicked.is_some(), panics, "{name}, caught {caught}");
    }
}

/// A process ended cleanly where its log holds its quit or its exit with code
/// zero, not where its log failed or it ended with another code.
#[test]
fn a_process_ended_cleanly_where_its_log_says_so() {
    let quit = || Kind::Stopped(Stopped { why: StopWhy::Quit });
    let failed = || {
        let why = StopWhy::Failed("the disk is full".to_owned());
        Kind::Stopped(Stopped { why })
    };
    let exit = |code| {
        Kind::End(End {
            exit: Exit::Code(code),
        })
    };
    for (kinds, clean) in [
        (vec![], false),
        (vec![quit()], true),
        (vec![quit(), exit(3)], true),
        (vec![failed()], false),
        (vec![exit(0)], true),
        (vec![exit(0xC000_0005)], false),
    ] {
        let mut process = log(MAIN, |recorder| recorder.clock(1));
        let last = process.lines.last().unwrap().clone();
        let lines = kinds.iter().cloned().map(|kind| Line {
            th: Origin::Finalizer,
            kind,
            ..last.clone()
        });
        process.lines.extend(lines);
        assert_eq!(process.quit(), clean, "{kinds:?}");
    }
}
