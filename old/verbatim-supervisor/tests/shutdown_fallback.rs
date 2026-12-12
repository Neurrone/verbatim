//! The supervisor's fallback: a child that does not exit within its time
//! limit after the shutdown message is killed through its job, and the
//! kill is reported in the shutdown's summary as one made because the
//! limit passed, not because the wait for its exit failed (and logged,
//! with the reason).
//!
//! The child is this test binary run again as a stand-in for the outpost
//! binary, which the supervisor launches as its focus listener: it says it
//! is ready, as the listener does, and then never reads its command pipe
//! and never exits, as a child stuck in a call into an application that
//! never answers would. It makes no UI Automation or `WinEvent` calls, so
//! the test touches nothing on the desktop. Its own `main` recognizes the
//! command line the supervisor gives it.

// These tests call Windows directly to drive and observe the program under
// test.
// Test code may panic, index, cast and compute freely
// (`docs/design/lints-and-unsafe.md`, section 1).
#![allow(
    unsafe_code,
    clippy::arithmetic_side_effects,
    clippy::as_conversions,
    clippy::exit,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::map_err_ignore,
    clippy::panic,
    clippy::panic_in_result_fn,
    clippy::string_slice,
    clippy::unreachable,
    clippy::unwrap_in_result,
    clippy::unwrap_used
)]

use std::io::Write as _;
use std::time::Duration;
use verbatim_process::transport::{BlockingReader, BlockingWriter};

use crossbeam_channel::unbounded;
use verbatim_model::Pid;
use verbatim_model::protocol::ListenerToCore;
use verbatim_process::arguments::OutpostOptions;
use verbatim_process::message::write_message;
use verbatim_supervisor::{Executables, OutpostMessage, ShutdownSummary, Supervisor};

/// How long the stand-in has to exit after the shutdown message: short, as
/// it never will.
const LIMIT: Duration = Duration::from_millis(500);

/// The longest the test waits for the stand-in to say it is ready.
const READY_TIMEOUT: Duration = Duration::from_secs(30);

/// The stand-in: the pipe handle values from the command line the
/// supervisor built (`--listener --pipe-in <handle> --pipe-out <handle>`),
/// `Ready` written, and then nothing, for ever.
fn stuck_child(args: &[String]) -> ! {
    let value = |name: &str| -> usize {
        args.iter()
            .position(|arg| arg == name)
            .and_then(|index| args.get(index + 1))
            .and_then(|value| value.parse().ok())
            .unwrap_or_else(|| panic!("the command line names {name}: {args:?}"))
    };
    // SAFETY: the supervisor passes the values of the pipe ends it created
    // for this process, which inherited them and uses them nowhere else.
    let (commands, messages) = unsafe {
        verbatim_process::inherited_pipe_handles(value("--pipe-in"), value("--pipe-out"))
    }
    .expect("the inherited pipes");
    // The supervisor makes both ends overlapped; this stand-in blocks on
    // each read and write.
    let (_commands, mut messages) = (
        BlockingReader::new(commands).expect("a reader"),
        BlockingWriter::new(messages).expect("a writer"),
    );
    write_message(
        &mut messages,
        &ListenerToCore::Ready {
            outpost_pid: Pid(std::process::id()),
        },
    )
    .expect("Ready is written");
    let _ = messages.flush();
    loop {
        std::thread::park();
    }
}

fn a_child_that_does_not_exit_in_time_is_killed_and_the_kill_is_reported() {
    let (events_tx, events) = unbounded();
    let exe = std::env::current_exe().expect("this test binary's path");
    let supervisor = Supervisor::with_executables(
        events_tx,
        OutpostOptions::default(),
        Executables::both(exe),
        LIMIT,
        std::sync::Arc::default(),
    )
    .expect("the supervisor starts");
    // The listener's start, which Core's generation record takes, comes
    // first.
    assert!(matches!(
        events.recv_timeout(READY_TIMEOUT),
        Ok(OutpostMessage::ListenerStarted { .. })
    ));
    match events.recv_timeout(READY_TIMEOUT) {
        Ok(OutpostMessage::ListenerReady { .. }) => {}
        Ok(other) => panic!("the supervisor said {other:?} before the listener was ready"),
        Err(error) => panic!("the stand-in did not say it was ready: {error}"),
    }
    let summary = supervisor.shutdown();
    assert_eq!(
        summary,
        ShutdownSummary {
            clean: 0,
            exited: 0,
            killed: 1,
            killed_on_failure: 0,
        },
        "the stand-in was killed because its time limit passed, and the kill reported"
    );
}

fn main() -> std::process::ExitCode {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|arg| arg == "--listener") {
        stuck_child(&args);
    }
    // The tests run with libtest's command line (`libtest-mimic`), so
    // cargo-nextest can list them and run each in a process of its own;
    // under `cargo test` they run one after another on the main thread,
    // since each test's children inherit this process's environment.
    let mut arguments = libtest_mimic::Arguments::from_args();
    arguments.test_threads = Some(1);
    let tests: [(&str, fn()); 1] = [(
        "a_child_that_does_not_exit_in_time_is_killed_and_the_kill_is_reported",
        a_child_that_does_not_exit_in_time_is_killed_and_the_kill_is_reported,
    )];
    let trials = tests
        .into_iter()
        .map(|(name, test)| {
            libtest_mimic::Trial::test(name, move || {
                test();
                Ok(())
            })
        })
        .collect();
    libtest_mimic::run(&arguments, trials).exit_code()
}
