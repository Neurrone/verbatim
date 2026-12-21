//! The reader shell, run as the real listener executable over real pipes
//! from a test's end of Core's: its start, a ping its root answers, a watched
//! run's exit, its
//! clean end at the end of Core's pipe, and its end at a frame it cannot
//! decode, each told by its exit code.

// Test code may panic, index, cast and compute freely.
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

use std::num::{NonZeroU32, NonZeroU64};
use verbatim_model::{Pid, ReaderGeneration};
use verbatim_protocol::peer::end::{ChildEnd, ReaderEnd};
use verbatim_protocol::peer::fixtures::TRACE;
use verbatim_protocol::peer::message::{
    Answer, Ask, FromListener, FromOutpost, Handled, HeldView, ListenerAsk, ListenerResult,
    OutpostAsk, OutpostResult, ToAssignedOutpost, ToListener, ToUnassignedOutpost,
};
use verbatim_protocol::peer::{Outcome, ProcessRun, RequestNumber, Spent};

use verbatim_process::arguments::rewrite::{ListenerLine, OutpostLine};
use verbatim_process::arguments::{OutpostOptions, Pipes};
use verbatim_process::link::{decode, encode};
use verbatim_process::log::ProcessName;
use verbatim_process::overlapped::{End, Flow, pipe};
use verbatim_process::recording::args::Recording;
use verbatim_process::recording::trace::SectionValue;
use verbatim_process::run::{ProcessRead, read_process};
use verbatim_process::transport::{BlockingReader, BlockingWriter, put_frame, read_frame};
use verbatim_process::{ChildEnds, ChildSpec, Contained, launch_with_ends};
use verbatim_recording::line::Kind;
use verbatim_recording::load::load_folder;
use verbatim_test_temp::TempFolder;

/// How long the test waits for what it is owed before it fails.
const BOUND: Duration = Duration::from_secs(10);

/// A reader, started over pipes whose other ends the test holds.
struct Started {
    reader: Contained,
    commands: BlockingWriter,
    messages: BufReader<BlockingReader>,
}

/// Which reader to start.
#[derive(Clone, Copy)]
enum Reader {
    Listener,
    Outpost,
}

/// The reader's generation on its line.
const GENERATION: ReaderGeneration = ReaderGeneration {
    core: NonZeroU32::MIN,
    peer: NonZeroU64::MIN,
};

fn start(reader: Reader) -> Started {
    start_recording(reader, Recording::Off)
}

/// A reader started as [`start`] does, recording as `recording` says.
fn start_recording(reader: Reader, recording: Recording<SectionValue>) -> Started {
    start_as(reader, GENERATION, None, recording)
}

/// The reader of `generation`, its line naming `crash` as its crash link's
/// argument.
fn start_as(
    reader: Reader,
    generation: ReaderGeneration,
    crash: Option<&'static str>,
    recording: Recording<SectionValue>,
) -> Started {
    let (commands, theirs_in) = pipe(Flow::Outbound, 0, End::Overlapped).expect("a pipe");
    let (messages, theirs_out) = pipe(Flow::Inbound, 0, End::Overlapped).expect("a pipe");
    let log_name = match reader {
        Reader::Listener => ProcessName::listener(),
        Reader::Outpost => ProcessName::outpost(generation.peer),
    };
    let arguments = move |pipe_in, pipe_out| {
        let pipes = Pipes { pipe_in, pipe_out };
        match reader {
            Reader::Listener => ListenerLine {
                generation,
                windows_crash_dumps: false,
                ignored: Vec::new(),
            }
            .command_line(pipes, crash, &recording),
            Reader::Outpost => OutpostLine {
                generation,
                windows_crash_dumps: false,
                options: OutpostOptions::default(),
            }
            .command_line(pipes, crash, &recording),
        }
    };
    let exe = match reader {
        Reader::Listener => env!("CARGO_BIN_EXE_verbatim-listener-rewrite"),
        Reader::Outpost => env!("CARGO_BIN_EXE_verbatim-outpost-rewrite"),
    };
    let spec = ChildSpec {
        exe: Path::new(exe),
        arguments: &arguments,
        log_name: &log_name,
    };
    let ends = ChildEnds {
        commands: theirs_in,
        messages: theirs_out,
    };
    let reader = launch_with_ends(&spec, ends).expect("the reader starts");
    Started {
        reader,
        commands: BlockingWriter::new(commands).expect("a writer"),
        messages: BufReader::new(BlockingReader::new(messages).expect("a reader")),
    }
}

fn request(number: u64) -> RequestNumber {
    RequestNumber(std::num::NonZeroU64::new(number).expect("not zero"))
}

fn ask<A>(number: u64, ask: A) -> Ask<A> {
    Ask {
        number: request(number),
        deadline: None,
        held: HeldView {
            handled: Handled::NoneYet,
            ids: BTreeSet::new(),
        },
        ask,
        trace: TRACE,
    }
}

/// The listener's next message that is not a tell, `None` at its pipe's
/// end: the listener listens from its start, so it may tell of the desktop's
/// programs and events before and between its answers, and what it tells
/// is its logic's to test. Read on a thread of its own, so that a message
/// never written fails the test at the bound rather than holding it.
fn listeners_next(started: Started, waited_for: &str) -> (Option<FromListener>, Started) {
    let Started {
        reader,
        commands,
        mut messages,
    } = started;
    let (read, frame) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let next = loop {
            let told = read_frame(&mut messages)
                .expect("read")
                .map(|frame| decode::<FromListener>(frame.parts()).expect("a message"));
            match told {
                Some(FromListener::Process(_) | FromListener::Event(_)) => {}
                told => break told,
            }
        };
        let _ = read.send((next, messages));
    });
    let (next, messages) = frame
        .recv_timeout(BOUND)
        .unwrap_or_else(|_| panic!("{waited_for} within {BOUND:?}"));
    let started = Started {
        reader,
        commands,
        messages,
    };
    (next, started)
}

impl Started {
    fn send(&mut self, message: &impl serde::Serialize) {
        let frame = encode(message).expect("encoded");
        self.commands.write_all(&frame).expect("written");
    }

    fn read<M: serde::de::DeserializeOwned>(&mut self) -> M {
        let frame = read_frame(&mut self.messages)
            .expect("read")
            .expect("a frame before the pipe's end");
        decode(frame.parts()).expect("a message")
    }

    /// Why the reader ended, once it has, as Core parses its exit code.
    fn ended(self) -> ChildEnd {
        drop(self.commands);
        assert!(
            self.reader.wait_for_exit(BOUND),
            "the reader ends within {BOUND:?}"
        );
        ChildEnd::parse(exit_code(&self.reader))
    }

    /// How the outpost ended, once Core's pipe is closed, with every
    /// message it wrote first.
    fn outpost_ended(mut self) -> (Vec<FromOutpost>, ChildEnd) {
        drop(self.commands);
        assert!(
            self.reader.wait_for_exit(BOUND),
            "the reader ends within {BOUND:?}"
        );
        let mut written = Vec::new();
        while let Some(frame) = read_frame(&mut self.messages).expect("read") {
            written.push(decode::<FromOutpost>(frame.parts()).expect("a message"));
        }
        let end = ChildEnd::parse(exit_code(&self.reader));
        (written, end)
    }
}

/// The listener starts, answers a ping from its root, and ends cleanly at
/// the end of Core's pipe. What the root answers, and in what order, is
/// the listener's logic's (`verbatim-listener-logic-rewrite`'s protocol
/// tests), and a frame that does not decode ends the shell's in-process
/// test (`an_undecodable_frame_ends_the_reader`).
#[test]
fn a_ping_is_answered_and_the_pipes_end_ends_the_listener() {
    let mut started = start(Reader::Listener);
    started.send(&ToListener::Ask(ask(1, ListenerAsk::Ping)));
    let (ping, started) = listeners_next(started, "the ping is answered");
    let ping = ping.expect("an answer before the pipe's end");
    assert!(
        matches!(&ping, FromListener::Answer(Answer { number, outcome: Outcome::Result(ListenerResult::Pong(_)), spent: Spent::NoWorker }) if *number == request(1)),
        "{ping:?}"
    );
    assert_eq!(started.ended(), ChildEnd::Deliberate(ReaderEnd::PipeClosed));
}

/// An outpost with no program answers a `Ping`, takes its program, and then
/// answers a `Ping` asked of an outpost with one.
#[test]
fn an_outpost_answers_pings_before_and_after_its_program() {
    let mut started = start(Reader::Outpost);
    let ping = ToUnassignedOutpost::Ping {
        number: request(1),
        deadline: None,
        handled: Handled::NoneYet,
        trace: TRACE,
    };
    started.send(&ping);
    let answered = |started: &mut Started, of| {
        let reply = started.read::<FromOutpost>();
        assert!(
            matches!(&reply, FromOutpost::Answer(Answer { number, outcome: Outcome::Result(OutpostResult::Pong(_)), spent: Spent::NoWorker }) if *number == request(of)),
            "{reply:?}"
        );
    };
    answered(&mut started, 1);
    started.send(&assign(own_run()));
    started.send(&ToAssignedOutpost::Ask(ask(2, OutpostAsk::Ping)));
    answered(&mut started, 2);
    assert_eq!(started.ended(), ChildEnd::Deliberate(ReaderEnd::PipeClosed));
}

/// An outpost whose crash link is malformed, or names handles that are not
/// open, warns of it in its log and runs without one.
#[test]
fn an_outpost_with_a_bad_crash_link_warns_and_runs() {
    let exe = Path::new(env!("CARGO_BIN_EXE_verbatim-outpost-rewrite"));
    let logs = verbatim_process::launch_log_dir(exe.parent().expect("its folder"));
    // Each of a generation, and so a log, of its own.
    for (peer, crash, why) in [
        (41, "--crash 1,2,3", "a malformed --crash argument"),
        (
            42,
            "--crash 999992,999996,1000000,1000004",
            "the handle 999992 is not open",
        ),
    ] {
        let generation = ReaderGeneration {
            core: NonZeroU32::MIN,
            peer: NonZeroU64::new(peer).expect("not zero"),
        };
        let name = ProcessName::outpost(generation.peer);
        let log = logs.join(format!("{}.log", name.as_str()));
        // One an earlier process of this id left would be appended to.
        let _ = std::fs::remove_file(&log);
        let mut started = start_as(Reader::Outpost, generation, Some(crash), Recording::Off);
        started.send(&ToUnassignedOutpost::Ping {
            number: request(1),
            deadline: None,
            handled: Handled::NoneYet,
            trace: TRACE,
        });
        let reply = started.read::<FromOutpost>();
        assert!(
            matches!(&reply, FromOutpost::Answer(Answer { number, .. }) if *number == request(1)),
            "{reply:?}"
        );
        assert_eq!(started.ended(), ChildEnd::Deliberate(ReaderEnd::PipeClosed));
        let log = std::fs::read_to_string(&log).expect("its log");
        let warned = log
            .lines()
            .any(|line| line.contains("the crash link cannot be taken") && line.contains(why));
        assert!(warned, "{log}");
    }
}

/// An outpost assigned a run whose id now names a process created at
/// another time, as when its program exits and the id is given to another
/// process while the outpost starts, ends `ProgramGone` before it answers
/// anything.
#[test]
fn an_outpost_whose_programs_id_names_another_run_ends_program_gone() {
    let mut started = start(Reader::Outpost);
    let another = ProcessRun {
        created: own_run().created.wrapping_sub(1),
        ..own_run()
    };
    started.send(&assign(another));
    started.send(&ToAssignedOutpost::Ask(ask(1, OutpostAsk::Ping)));
    let (written, end) = started.outpost_ended();
    assert_eq!(end, ChildEnd::Deliberate(ReaderEnd::ProgramGone));
    assert!(written.is_empty(), "{written:?}");
}

/// An outpost assigned a run that has exited ends `ProgramGone`:
/// the child, Windows' `sort`, ends
/// as the test closes its input, and the test holds no handle to it.
#[test]
fn an_outpost_whose_program_has_exited_ends_program_gone() {
    let mut sort = std::process::Command::new("sort.exe")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .spawn()
        .expect("a child");
    let pid = Pid::known(sort.id()).expect("a child");
    let ProcessRead::Running { created, .. } = read_process(pid) else {
        panic!("the child does not run");
    };
    let run = ProcessRun { pid, created };
    drop(sort.stdin.take());
    sort.wait().expect("the child ends");
    drop(sort);
    let mut started = start(Reader::Outpost);
    started.send(&assign(run));
    started.send(&ToAssignedOutpost::Ask(ask(1, OutpostAsk::Ping)));
    let (written, end) = started.outpost_ended();
    assert_eq!(end, ChildEnd::Deliberate(ReaderEnd::ProgramGone));
    assert!(written.is_empty(), "{written:?}");
}

/// The test's own run, which an outpost can be assigned since it runs.
fn own_run() -> ProcessRun {
    let pid = Pid::known(std::process::id()).expect("this process");
    let ProcessRead::Running { created, .. } = read_process(pid) else {
        panic!("the test's own process cannot be read");
    };
    ProcessRun { pid, created }
}

/// The assignment of `program` to an outpost.
fn assign(program: ProcessRun) -> ToUnassignedOutpost {
    ToUnassignedOutpost::Assign(verbatim_protocol::peer::Assignment { program })
}

/// A request written to an outpost before its program, which its state
/// cannot take, ends it `Malformed`.
#[test]
fn a_request_before_an_outposts_program_ends_it_as_malformed() {
    let mut started = start(Reader::Outpost);
    started.send(&ToAssignedOutpost::Ask(ask(1, OutpostAsk::Barrier)));
    assert_eq!(started.ended(), ChildEnd::Deliberate(ReaderEnd::Malformed));
}

/// A frame of Core's that does not decode ends the listener with its one end
/// report, its exit code, which Core parses as `Malformed`.
#[test]
fn an_undecodable_frame_ends_the_listener_as_malformed() {
    let mut started = start(Reader::Listener);
    let mut frame = Vec::new();
    put_frame(&mut frame, |body| {
        body.extend_from_slice(b"not a message");
        Ok(())
    })
    .expect("framed");
    started.commands.write_all(&frame).expect("written");
    assert_eq!(started.ended(), ChildEnd::Deliberate(ReaderEnd::Malformed));
}

/// A recording reader's log begins with its process line and then its
/// starting thread's, the main thread's, before any other thread's line;
/// its header comes first.
#[test]
fn a_recording_readers_log_begins_with_its_process_and_its_main_thread() {
    let folder = TempFolder::new("reader-start-order");
    let recording = Recording::Recorded {
        folder: folder.path().to_owned(),
    };
    let mut started = start_recording(Reader::Listener, recording);
    started.send(&ToListener::Ask(ask(1, ListenerAsk::Ping)));
    let (ping, started) = listeners_next(started, "the ping is answered");
    assert!(ping.is_some(), "an answer before the pipe's end");
    assert_eq!(started.ended(), ChildEnd::Deliberate(ReaderEnd::PipeClosed));
    let loaded = load_folder(folder.path()).expect("the folder loads");
    let [log] = loaded.logs.as_slice() else {
        panic!(
            "one log: {:?}",
            loaded.logs.iter().map(|log| log.id).collect::<Vec<_>>()
        );
    };
    let first: Vec<_> = log
        .lines
        .iter()
        .take(2)
        .map(|numbered| &numbered.line)
        .collect();
    let [process, thread] = first.as_slice() else {
        panic!("two lines at least: {:#?}", log.lines);
    };
    assert!(matches!(process.kind, Kind::Process(_)), "{process:?}");
    let Kind::Thread(start) = &thread.kind else {
        panic!("the starting thread's line second: {thread:?}");
    };
    assert_eq!(
        start.name.as_deref(),
        Some(verbatim_recording::threads::MAIN),
        "{start:?}"
    );
    assert_eq!(
        process.th, thread.th,
        "the process line is the starting thread's"
    );
    let threads: Vec<_> = log
        .lines
        .iter()
        .filter(|numbered| matches!(numbered.line.kind, Kind::Thread(_)))
        .map(|numbered| numbered.line.th)
        .collect();
    assert!(threads.len() > 1, "other threads record: {threads:?}");
    assert!(
        log.lines
            .iter()
            .position(|numbered| numbered.line.th != thread.th)
            .is_some_and(|other| other > 1),
        "no other thread writes before the starting thread's line"
    );
}

/// The exit code of `reader`, which has exited.
fn exit_code(reader: &verbatim_process::Contained) -> u32 {
    match reader.exit() {
        verbatim_process::ExitRead::Exited(code) => code,
        exit @ (verbatim_process::ExitRead::Running
        | verbatim_process::ExitRead::Unread(_)
        | verbatim_process::ExitRead::WaitFailed(_)) => {
            panic!("the reader exited with a code: {exit:?}")
        }
    }
}
