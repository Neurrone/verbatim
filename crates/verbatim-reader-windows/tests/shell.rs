//! The reader shell, run as the real listener executable over real pipes
//! from a test's end of Core's: what its root answers with no call into an
//! application, and its clean end at the end of Core's pipe or at a frame
//! that does not decode (`books/dev/src/reference/crates/verbatim-reader-windows.md`,
//! "The shell and the executables").

use std::collections::BTreeSet;
use std::io::{BufReader, Write};
use std::path::Path;
use std::time::Duration;

use verbatim_model::peer::batch::{Barrier, Batch, BatchStep, Done, StepOutcome};
use verbatim_model::peer::message::{Answer, Ask, Asked, Bound, Handled, HeldView, Part, ToPeer};
use verbatim_model::peer::{Outcome, RequestNumber};
use verbatim_process::arguments::{ListenerArguments, Pipes};
use verbatim_process::link::{decode, encode};
use verbatim_process::overlapped::{End, Flow, pipe};
use verbatim_process::transport::{BlockingReader, BlockingWriter, put_frame, read_frame};
use verbatim_process::{ChildEnds, ChildSpec, Contained, launch_with_ends};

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
        due: Bound::Open,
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

    /// The exit code, once the listener has ended.
    fn ended(self) -> u32 {
        drop(self.commands);
        assert!(
            self.listener.wait_for_exit(BOUND),
            "the listener ends within {BOUND:?}"
        );
        self.listener.exit_code().expect("an exit code")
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

/// A ping and a barrier are answered by the root, in the order asked, and
/// the end of Core's pipe ends the listener cleanly.
#[test]
fn a_ping_and_a_barrier_are_answered_and_the_pipes_end_ends_the_listener() {
    let mut started = start("shell-test-ping");
    started.send(&ask(1, Batch::ping()));
    let barrier = BatchStep {
        op: Barrier {}.into(),
        when: None,
    };
    started.send(&ask(2, Batch::new(vec![barrier]).expect("a batch")));
    let ping = started.answer();
    assert_eq!(ping.number, request(1));
    let ping = only_step(ping);
    assert!(matches!(ping, StepOutcome::Done(Done::Ping(_))), "{ping:?}");
    let barrier = started.answer();
    assert_eq!(barrier.number, request(2));
    let barrier = only_step(barrier);
    assert!(
        matches!(barrier, StepOutcome::Done(Done::Barrier(()))),
        "{barrier:?}"
    );
    assert_eq!(started.ended(), 0);
}

/// A frame that does not decode as Core's message ends the listener: it
/// cannot tell which request it was.
#[test]
fn an_undecodable_frame_ends_the_listener() {
    let mut started = start("shell-test-undecodable");
    let mut frame = Vec::new();
    put_frame(&mut frame, |body| {
        body.extend_from_slice(b"not a message");
        Ok(())
    })
    .expect("framed");
    started.commands.write_all(&frame).expect("written");
    assert!(
        started.listener.wait_for_exit(BOUND),
        "the listener ends within {BOUND:?}"
    );
    assert_eq!(started.listener.exit_code(), Some(1));
}
