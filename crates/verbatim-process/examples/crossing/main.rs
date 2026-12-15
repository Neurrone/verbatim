//! The latency of one crossing between two processes over Verbatim's pipes,
//! with nothing else of Verbatim's on the way.
//!
//! The parent plays Core and launches a copy of itself as a contained child
//! that plays a reader (the listener or an outpost), over the pipes the
//! supervisor makes: unnamed, overlapped at both ends, 64 KiB each way. One
//! round is what ADR 0003 makes of an event: the child's producer thread
//! tells Core, Core asks the child at once, and the child's I/O thread
//! answers. The child's producer waits for the round to end, then sleeps a
//! jittered interval, so every round starts from idle threads.
//!
//! Shapes, chosen with `--shape`:
//!
//! - `floor`: the platform alone. Overlapped pipes and completion ports
//!   read and written with `PipeIo`, fixed-size messages, no framing, no
//!   sender and no relay.
//! - `direct`: the transport as the children use it today (`ChildIo` and a
//!   `Sender` in the child, the producer writing inline), and Core's thread
//!   reading the child's pipe itself with a `PortReader` and writing its
//!   requests inline.
//! - `relay`: today's path into Core: a relay thread at the highest
//!   priority reads the child's pipe and posts each frame to Core's
//!   `port_queue`, as verbatim.exe's relay posts outpost frames to the
//!   reducer; Core writes its requests inline on a sender whose pended
//!   writes the relay finishes.
//!
//! Thread priorities are the ones the product uses: the child's I/O and
//! producer threads and the relay at `Highest`, Core at normal unless
//! `--core-highest`.
//!
//! Every stamp is the performance counter, which is the same in every
//! process, so each leg is timed one way. A write's stamp is taken just
//! before the send; a read's when the frame is in the reading thread's
//! hands.
//!
//! Run: `cargo run -p verbatim-process --example crossing [--release] --
//! --shape relay`. Options: `--rounds N` (2000), `--warmup N` (100),
//! `--interval-us N` (5000; each gap is that plus up to half of it again),
//! `--bytes N` (512, each message's body), `--core-highest`, `--csv PATH`
//! (every round's stamps, in microseconds from the round's start),
//! `--slow-us N` (1000: every crossing slower than this is listed with its
//! start and end as UTC times of day, as `verbatim-trace-waits` takes them).
//! The threads are named for a trace: `crossing-core`, `crossing-relay`,
//! `crossing-producer` and `crossing-io`.

// The measurement calls Windows directly and paces its producer.
// An example is a developer's tool, never shipped, held to the test
// code's rules (`docs/design/lints-and-unsafe.md`, section 1).
#![allow(
    unsafe_code,
    clippy::arithmetic_side_effects,
    clippy::as_conversions,
    clippy::disallowed_methods,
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

mod child;
mod floor;
mod parent;
mod report;

use std::collections::VecDeque;
use std::convert::Infallible;
use std::io;
use std::thread;

use verbatim_process::transport::{Backlog, put_frame};
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};

use child::child;
use parent::parent;

/// The performance counter's ticks: the same clock in every process.
fn ticks() -> i64 {
    let mut count = 0;
    // SAFETY: a valid out-pointer; the call does not fail on Windows 10.
    unsafe {
        let _ = QueryPerformanceCounter(&raw mut count);
    }
    count
}

/// Ticks per second.
fn frequency() -> i64 {
    let mut frequency = 0;
    // SAFETY: a valid out-pointer; the call does not fail on Windows 10.
    unsafe {
        let _ = QueryPerformanceFrequency(&raw mut frequency);
    }
    frequency
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shape {
    Floor,
    Direct,
    Relay,
}

impl Shape {
    fn parse(text: &str) -> Self {
        match text {
            "floor" => Self::Floor,
            "direct" => Self::Direct,
            "relay" => Self::Relay,
            other => fail(&format!("unknown shape {other}: floor, direct or relay")),
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Floor => "floor",
            Self::Direct => "direct",
            Self::Relay => "relay",
        }
    }
}

/// The run's settings, given to the parent and handed to the child.
#[derive(Clone, Debug)]
struct Settings {
    shape: Shape,
    /// Rounds measured, after the warm-up.
    rounds: usize,
    warmup: usize,
    interval_us: u64,
    /// Each message's body, in bytes.
    bytes: usize,
    core_highest: bool,
    csv: Option<String>,
    /// Crossings slower than this, in microseconds, are listed.
    slow_us: u64,
    /// The child's two inherited pipe handles: commands, then messages.
    child_pipes: Option<(usize, usize)>,
}

/// Room for a message's fields: its kind, its round and two stamps.
const MESSAGE_FIELDS: usize = 1 + 8 + 8 + 8;

fn fail(message: &str) -> ! {
    eprintln!("crossing: {message}");
    std::process::exit(2);
}

fn parse_settings(arguments: &[String]) -> Settings {
    let mut settings = Settings {
        shape: Shape::Relay,
        rounds: 2000,
        warmup: 100,
        interval_us: 5000,
        bytes: 512,
        core_highest: false,
        csv: None,
        slow_us: 1000,
        child_pipes: None,
    };
    let mut pipes = (None, None);
    let mut at = 0;
    let value = |at: usize| -> &str {
        arguments.get(at + 1).map_or_else(
            || fail(&format!("{} needs a value", arguments[at])),
            String::as_str,
        )
    };
    let number = |at: usize| -> u64 {
        value(at)
            .parse()
            .unwrap_or_else(|_| fail(&format!("{} needs a number", arguments[at])))
    };
    while at < arguments.len() {
        match arguments[at].as_str() {
            "--shape" => settings.shape = Shape::parse(value(at)),
            "--rounds" => settings.rounds = to_usize(number(at)),
            "--warmup" => settings.warmup = to_usize(number(at)),
            "--interval-us" => settings.interval_us = number(at),
            "--bytes" => settings.bytes = to_usize(number(at)),
            "--csv" => settings.csv = Some(value(at).to_owned()),
            "--slow-us" => settings.slow_us = number(at),
            "--pipe-in" => pipes.0 = Some(to_usize(number(at))),
            "--pipe-out" => pipes.1 = Some(to_usize(number(at))),
            "--core-highest" => {
                settings.core_highest = true;
                at += 1;
                continue;
            }
            other => fail(&format!("unknown option {other}")),
        }
        at += 2;
    }
    if settings.bytes < MESSAGE_FIELDS {
        fail(&format!("--bytes must be at least {MESSAGE_FIELDS}"));
    }
    if settings.rounds == 0 {
        fail("--rounds must be at least 1");
    }
    settings.child_pipes = match pipes {
        (Some(pipe_in), Some(pipe_out)) => Some((pipe_in, pipe_out)),
        (None, None) => None,
        _ => fail("--pipe-in and --pipe-out go together"),
    };
    settings
}

fn to_usize(value: u64) -> usize {
    usize::try_from(value).unwrap_or_else(|_| fail("a number too large"))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// The child tells Core of an event: its stamp is the write's.
    Tell,
    /// Core asks the child.
    Request,
    /// The child answers: its stamps are the request's read and the
    /// answer's write.
    Answer,
}

#[derive(Clone, Copy, Debug)]
struct Message {
    kind: Kind,
    round: u64,
    stamps: [i64; 2],
}

impl Message {
    /// Appends the message's body, `bytes` long, padded with spaces.
    fn put(&self, buffer: &mut Vec<u8>, bytes: usize) {
        let start = buffer.len();
        buffer.push(match self.kind {
            Kind::Tell => 0,
            Kind::Request => 1,
            Kind::Answer => 2,
        });
        buffer.extend_from_slice(&self.round.to_le_bytes());
        buffer.extend_from_slice(&self.stamps[0].to_le_bytes());
        buffer.extend_from_slice(&self.stamps[1].to_le_bytes());
        buffer.resize(start + bytes, b' ');
    }

    fn parse(body: &[u8], bytes: usize) -> Self {
        assert_eq!(body.len(), bytes, "a message of the run's size");
        let kind = match body[0] {
            0 => Kind::Tell,
            1 => Kind::Request,
            2 => Kind::Answer,
            other => panic!("a message of unknown kind {other}"),
        };
        let field = |at: usize| -> [u8; 8] { body[at..at + 8].try_into().expect("eight bytes") };
        Self {
            kind,
            round: u64::from_le_bytes(field(1)),
            stamps: [i64::from_le_bytes(field(9)), i64::from_le_bytes(field(17))],
        }
    }
}

/// A sender's backlog: every message in order, framed as the transport
/// frames every message.
struct Queue {
    waiting: VecDeque<Message>,
    bytes: usize,
}

impl Queue {
    fn new(bytes: usize) -> Self {
        Self {
            waiting: VecDeque::new(),
            bytes,
        }
    }
}

impl Backlog for Queue {
    type Item = Message;
    type Refused = Infallible;

    fn push(&mut self, item: Message) -> Result<(), Infallible> {
        self.waiting.push_back(item);
        Ok(())
    }

    fn pop(&mut self) -> Option<Message> {
        self.waiting.pop_front()
    }

    fn is_empty(&self) -> bool {
        self.waiting.is_empty()
    }

    fn encode(&mut self, item: Message, buffer: &mut Vec<u8>) -> io::Result<()> {
        let bytes = self.bytes;
        put_frame(buffer, |body| {
            item.put(body, bytes);
            Ok(())
        })
    }
}

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let is_child = arguments.first().map(String::as_str) == Some("--child");
    let (name, run): (&str, fn(&Settings)) = if is_child {
        ("crossing-io", child)
    } else {
        ("crossing-core", parent)
    };
    let settings = parse_settings(&arguments[usize::from(is_child)..]);
    // Core's work and the child's I/O run on a named thread, so a trace
    // names them.
    let worker = thread::Builder::new()
        .name(name.to_owned())
        .spawn(move || run(&settings))
        .unwrap_or_else(|error| fail(&format!("a thread: {error}")));
    if worker.join().is_err() {
        fail("the main work panicked");
    }
}
