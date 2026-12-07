//! The reader shell, run as the real listener executable over real pipes
//! from a test's end of Core's: its start, a ping its root answers, a watched
//! run's exit, its
//! clean end at the end of Core's pipe, and its end at a frame it cannot
//! decode, each told by its exit code
//! (`books/dev/src/reference/crates/verbatim-reader-windows.md`, "The shell
//! and the executables").

// Test code may panic, index, cast and compute freely
// (`docs/design/lints-and-unsafe.md`, section 1).
#![allow(
    clippy::arithmetic_side_effects,
    clippy::as_conversions,
    clippy::exit,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::panic_in_result_fn,
    clippy::string_slice,
    clippy::unreachable,
    clippy::unwrap_in_result,
    clippy::unwrap_used
)]

use std::collections::BTreeSet;
use std::io::{BufReader, Write};
use std::path::Path;
use std::time::Duration;

use verbatim_model::Pid;
use verbatim_model::peer::batch::{Batch, Done, Filters, StepOutcome};
use verbatim_model::peer::end::{ChildEnd, ReaderEnd};
use verbatim_model::peer::message::{Answer, Ask, Asked, Handled, HeldView, Item, Part, ToPeer};
use verbatim_model::peer::{NonEmpty, Outcome, ProcessRun, RequestNumber};
use verbatim_process::arguments::{ListenerArguments, Pipes};
use verbatim_process::link::{decode, encode};
use verbatim_process::overlapped::{End, Flow, pipe};
use verbatim_process::transport::{BlockingReader, BlockingWriter, put_frame, read_frame};
use verbatim_process::{ChildEnds, ChildSpec, Contained, launch_with_ends};
use verbatim_win32::process::{ProcessRead, read_process};

/// How long the test waits for what it is owed before it fails.
const BOUND: Duration = Duration::from_secs(20);

/// The listener, started over pipes whose other ends the test holds.
struct Started {
    listener: Contained,
    commands: BlockingWriter,
    messages: BufReader<BlockingReader>,
}

fn start(log_stem: &str) -> Started {
    let (commands, theirs_in) = pipe(Flow::Outbound, 0, End::Overlapped).expect("a pipe");
    let (messages, theirs_out) = pipe(Flow::Inbound, 0, End::Overlapped).expect("a pipe");
    let arguments = |pipe_in, pipe_out| {
        let arguments = ListenerArguments {
            generation: 1,
            ignored: Vec::new(),
        };
        arguments.command_line(Pipes { pipe_in, pipe_out })
    };
    let spec = ChildSpec {
        exe: Path::new(env!("CARGO_BIN_EXE_verbatim-listener-rewrite")),
        arguments: &arguments,
        log_stem,
        memory_cap: None,
    };
    let ends = ChildEnds {
        commands: theirs_in,
        messages: theirs_out,
    };
    let listener = launch_with_ends(&spec, ends).expect("the listener starts");
    Started {
        listener,
        commands: BlockingWriter::new(commands).expect("a writer"),
        messages: BufReader::new(BlockingReader::new(messages).expect("a reader")),
    }
}

fn request(number: u64) -> RequestNumber {
    RequestNumber(std::num::NonZeroU64::new(number).expect("not zero"))
}

fn ask(number: u64, batch: Batch) -> ToPeer {
    ToPeer::Ask(Ask {
        number: request(number),
        deadline: None,
        held: HeldView {
            handled: Handled::NoneYet,
            ids: BTreeSet::new(),
        },
        ask: Asked::Batch(batch),
    })
}

impl Started {
    fn send(&mut self, message: &ToPeer) {
        let frame = encode(message).expect("encoded");
        self.commands.write_all(&frame).expect("written");
    }

    fn answer(&mut self) -> Answer {
        let frame = read_frame(&mut self.messages)
            .expect("read")
            .expect("a frame before the pipe's end");
        decode(frame.parts()).expect("an answer")
    }

    /// Why the listener ended, once it has, as Core parses its exit code.
    fn ended(self) -> ChildEnd {
        drop(self.commands);
        assert!(
            self.listener.wait_for_exit(BOUND),
            "the listener ends within {BOUND:?}"
        );
        ChildEnd::parse(self.listener.exit_code().expect("an exit code"))
    }
}

/// The only step of a batch's result.
fn only_step(answer: Answer) -> StepOutcome {
    let Part::Final(Outcome::Result(results)) = answer.part else {
        panic!("{answer:?}");
    };
    let [step] = <[StepOutcome; 1]>::try_from(results.steps).expect("one step");
    step
}

/// The listener starts, answers a ping from its root, and ends cleanly at
/// the end of Core's pipe. What the root answers, and in what order, is
/// the listener's logic's (`verbatim-listener-logic-rewrite`'s protocol
/// tests), and a frame that does not decode ends the shell's in-process
/// test (`an_undecodable_frame_ends_the_reader`).
#[test]
fn a_ping_is_answered_and_the_pipes_end_ends_the_listener() {
    let mut started = start("shell-test-ping");
    started.send(&ask(1, Batch::ping()));
    let ping = started.answer();
    assert_eq!(ping.number, request(1));
    let ping = only_step(ping);
    assert!(matches!(ping, StepOutcome::Done(Done::Ping(_))), "{ping:?}");
    assert_eq!(started.ended(), ChildEnd::Deliberate(ReaderEnd::PipeClosed));
}

/// A run the listener is told to watch is told exited once its process
/// exits, through the shell's wait on it: the child, Windows' `sort`, runs
/// until the test closes its input.
#[test]
fn a_watched_runs_exit_is_told() {
    let mut sort = std::process::Command::new("sort.exe")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .spawn()
        .expect("a child");
    let ProcessRead::Running { created, .. } = read_process(sort.id()) else {
        panic!("the child does not run");
    };
    let run = ProcessRun {
        pid: Pid(sort.id()),
        created,
    };
    let mut started = start("shell-test-watch");
    started.send(&ask(1, Batch::desktop(Filters::default())));
    let runs = NonEmpty::new(vec![run]).expect("one run");
    started.send(&ToPeer::Watch(runs));
    drop(sort.stdin.take());
    sort.wait().expect("the child ends");
    // Read on a thread of its own, so that an exit never told fails the
    // test at the bound rather than holding it.
    let (read, frame) = std::sync::mpsc::channel();
    let mut messages = started.messages;
    std::thread::spawn(move || {
        let answer = read_frame(&mut messages)
            .expect("read")
            .map(|frame| decode::<Answer>(frame.parts()).expect("an answer"));
        let _ = read.send((answer, messages));
    });
    let (told, messages) = frame.recv_timeout(BOUND).expect("the exit is told in time");
    started.messages = messages;
    let told = told.expect("a frame before the pipe's end");
    let Part::Item { item, .. } = told.part else {
        panic!("{told:?}");
    };
    assert!(
        matches!(item, Item::ProcessExited(exited) if exited == run),
        "{item:?}"
    );
    assert_eq!(started.ended(), ChildEnd::Deliberate(ReaderEnd::PipeClosed));
}

/// A frame of Core's that does not decode ends the listener with its one end
/// report, its exit code, which Core parses as `Malformed`
/// (`docs/design/protocol.md`, change 6).
#[test]
fn an_undecodable_frame_ends_the_listener_as_malformed() {
    let mut started = start("shell-test-malformed");
    let mut frame = Vec::new();
    put_frame(&mut frame, |body| {
        body.extend_from_slice(b"not a message");
        Ok(())
    })
    .expect("framed");
    started.commands.write_all(&frame).expect("written");
    assert_eq!(started.ended(), ChildEnd::Deliberate(ReaderEnd::Malformed));
}
