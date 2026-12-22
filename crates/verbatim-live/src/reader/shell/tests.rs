//! The live link over real pipes and the main thread's port: a passed due
//! stepped before input queued behind it, an undecodable frame read after a
//! good one, and a write that finds Core's pipe closed.

use std::io::Write as _;
use std::num::{NonZeroU32, NonZeroU64};
use verbatim_recording::recorder::testing::by;
use verbatim_recording::recorder::{Carrier, carrier};

use verbatim_process::link::WriterState;
use verbatim_process::overlapped::{End, Flow, pipe};
use verbatim_process::transport::{BlockingWriter, put_frame};
use verbatim_protocol::peer::end::ReaderEnd;
use verbatim_protocol::peer::message::{Ask, Handled, HeldView, ListenerAsk, ToListener};
use verbatim_protocol::peer::{FromListener, RequestNumber, Time};
use verbatim_reader_rules_rewrite::platform::Runs;
use verbatim_reader_rules_rewrite::reader::Effect;
use verbatim_reader_rules_rewrite::role::ListenerAnswer;
use verbatim_reader_rules_rewrite::shell::{
    Ending, Item, Left, Link, Reading, Root, ShellInput, Stepped, Stop, Stopped, Undecoded, Waits,
    Woke, exit_code, message_time, serve, timed, turn,
};
use verbatim_windows_calls::api::{LiveTurns, Turn, Turns};

use super::{Shell, Started};
use crate::reader::platform::Element;
use verbatim_reader_rules_rewrite::saved::{NotQuiet, Saved, Saves, Unsaved};
use verbatim_recording::ids::{Dir, LogId, PipeId, PipePlace, ReaderRole};
use verbatim_recording::line::{Kind, Sent, Unwritten};
use verbatim_recording::memory::Memory;
use verbatim_recording::recorder::unrecorded;
use verbatim_windows_calls::json::Body;

/// Serves `root` over `shell` and the turns its thread has already made.
fn served<R: Root<Element, Sent = FromListener> + Saves>(
    root: &mut R,
    shell: &mut Shell<FromListener>,
    turns: LiveTurns<crate::System>,
) -> Ending {
    serve(
        root,
        shell,
        (by(), |_| Ok(turns)),
        (&mut None, &mut Left::default()),
    )
}

/// A root whose due has passed until it is stepped with `Due`, which takes
/// only the frames `ok` and `send`, the second sending Core a program's
/// record, and writes down each input's kind.
#[derive(Default)]
struct Overdue {
    stepped: Vec<&'static str>,
}

/// It holds no part: these tests write no checkpoint.
impl Saves for Overdue {
    fn saved(&self) -> Result<Result<Saved, Unsaved>, NotQuiet> {
        Err(NotQuiet::Job)
    }
}

impl Root<Element> for Overdue {
    type Sent = FromListener;

    fn start(&mut self) -> Vec<Effect<Element, FromListener>> {
        Vec::new()
    }

    fn message<T: Turns>(
        &mut self,
        body: &[u8],
        turn: &mut Turn<'_, T>,
    ) -> Result<Vec<Effect<Element, FromListener>>, Stop> {
        message_time(turn)?;
        let effects = match body {
            b"ok" => Vec::new(),
            b"send" => vec![Effect::Send(FromListener::Process(
                verbatim_protocol::peer::ProcessKey::Run(verbatim_protocol::peer::ProcessRun {
                    pid: verbatim_model::Pid::of::<7>(),
                    created: 1,
                }),
            ))],
            _ => return Err(Stop::Undecoded(Undecoded("not ok".to_owned()))),
        };
        self.stepped.push("message");
        Ok(effects)
    }

    fn step<T: Turns>(
        &mut self,
        input: ShellInput<Element, FromListener>,
        turn: &mut Turn<'_, T>,
    ) -> Stepped<Element, FromListener> {
        let (input, _) = timed(input, turn)?;
        self.stepped.push(match input {
            ShellInput::Due => "due",
            ShellInput::Answered(ListenerAnswer::Registered(_)) => "registered",
            ShellInput::Completed(..) | ShellInput::Panicked(_) | ShellInput::Delivered(_) => {
                "other"
            }
        });
        Ok(Vec::new())
    }

    fn next_due(&self) -> Option<Time> {
        (!self.stepped.contains(&"due")).then_some(Time(0))
    }
}

/// A due that has passed is stepped before input queued behind it, though
/// the port's wait returns that input first.
#[test]
fn a_passed_due_is_stepped_before_queued_input() {
    let stepped = std::thread::spawn(|| {
        let (_core_writes, commands) = pipe(Flow::Outbound, 0, End::Overlapped).expect("a pipe");
        let (_core_reads, messages) = pipe(Flow::Inbound, 0, End::Overlapped).expect("a pipe");
        let mut shell = Shell::<FromListener>::new(
            Started {
                pipes: (commands, messages),
                recorder: unrecorded(),
                origin: verbatim_protocol::peer::fixtures::TRACE.origin(),
                fault: crate::reader::begin::StartFault::None,
            },
            Runs::Listener,
        )
        .expect("a shell");
        let mut turns = LiveTurns::of_thread(crate::System, Carrier::of(shell.recorder))
            .expect("the thread's turns");
        shell
            .process
            .inbox
            .send(Item::Answered(ListenerAnswer::Registered(Ok(()))), &by())
            .expect("queued");
        let mut root = Overdue::default();
        let mut left = Left::default();
        while !root.stepped.contains(&"registered") {
            let woke = shell.wait(root.next_due());
            turn(&mut root, &mut shell, &mut turns, woke, &mut left).expect("a turn");
        }
        root.stepped
    })
    .join()
    .expect("the shell's thread");
    assert_eq!(stepped, ["due", "registered"]);
}

/// A frame of Core's that does not decode ends the reader as `Malformed`,
/// its root never stepped with it. The frame before it, read with it, is
/// stepped.
#[test]
fn an_undecodable_frame_ends_the_reader() {
    let (ending, stepped) = std::thread::spawn(|| {
        let (core_writes, commands) = pipe(Flow::Outbound, 0, End::Overlapped).expect("a pipe");
        let (_core_reads, messages) = pipe(Flow::Inbound, 0, End::Overlapped).expect("a pipe");
        let mut shell = Shell::<FromListener>::new(
            Started {
                pipes: (commands, messages),
                recorder: unrecorded(),
                origin: verbatim_protocol::peer::fixtures::TRACE.origin(),
                fault: crate::reader::begin::StartFault::None,
            },
            Runs::Listener,
        )
        .expect("a shell");
        let turns = LiveTurns::of_thread(crate::System, Carrier::of(shell.recorder))
            .expect("the thread's turns");
        let mut frame = Vec::new();
        for message in [&b"ok"[..], b"not a message"] {
            put_frame(&mut frame, |body| {
                body.extend_from_slice(message);
                Ok(())
            })
            .expect("framed");
        }
        let mut core = BlockingWriter::new(core_writes).expect("a writer");
        core.write_all(&frame).expect("written");
        // Core's end closes, so a shell that read past the frame would end
        // at the pipe's end, with another ending, rather than wait.
        drop(core);
        let mut root = Overdue {
            stepped: vec!["due"],
        };
        let ending = served(&mut root, &mut shell, turns);
        (ending, root.stepped)
    })
    .join()
    .expect("the shell's thread");
    assert!(matches!(ending, Ending::Undecoded(_)), "{ending:?}");
    assert_eq!(stepped, ["due", "message"]);
    assert_eq!(exit_code(&ending), ReaderEnd::Malformed);
}

/// A write to Core's pipe after Core closed it, which Windows fails as
/// "The pipe is being closed", ends the reader cleanly at the read's end,
/// as Core's close makes it: Core's frame before its close is stepped.
#[test]
fn a_write_after_cores_close_ends_the_reader_cleanly() {
    let (ending, stepped) = std::thread::spawn(|| {
        let (core_writes, commands) = pipe(Flow::Outbound, 0, End::Overlapped).expect("a pipe");
        let (core_reads, messages) = pipe(Flow::Inbound, 0, End::Overlapped).expect("a pipe");
        let mut shell = Shell::<FromListener>::new(
            Started {
                pipes: (commands, messages),
                recorder: unrecorded(),
                origin: verbatim_protocol::peer::fixtures::TRACE.origin(),
                fault: crate::reader::begin::StartFault::None,
            },
            Runs::Listener,
        )
        .expect("a shell");
        let turns = LiveTurns::of_thread(crate::System, Carrier::of(shell.recorder))
            .expect("the thread's turns");
        let mut frame = Vec::new();
        put_frame(&mut frame, |body| {
            body.extend_from_slice(b"send");
            Ok(())
        })
        .expect("framed");
        drop(core_reads);
        let mut core = BlockingWriter::new(core_writes).expect("a writer");
        core.write_all(&frame).expect("written");
        drop(core);
        let mut root = Overdue {
            stepped: vec!["due"],
        };
        let ending = served(&mut root, &mut shell, turns);
        (ending, root.stepped)
    })
    .join()
    .expect("the shell's thread");
    assert!(matches!(ending, Ending::PipeEnded), "{ending:?}");
    assert_eq!(stepped, ["due", "message"]);
    assert_eq!(exit_code(&ending), ReaderEnd::PipeClosed);
}

/// The write that found Core's pipe closed is recorded where it failed: its
/// `send` line, then its `unwritten` line with std's `BrokenPipe`, so the
/// replay fails the same write and stops the reader there.
#[test]
fn a_write_after_cores_close_is_recorded_as_failed() {
    let (lines, at) = std::thread::spawn(|| {
        let listener = LogId::Reader {
            role: ReaderRole::Listener,
            pid: NonZeroU32::MIN,
            generation: NonZeroU32::MIN,
            peer: NonZeroU64::MIN,
        };
        let memory = Memory::start(listener).expect("a recorder");
        let (core_writes, commands) = pipe(Flow::Outbound, 0, End::Overlapped).expect("a pipe");
        let (core_reads, messages) = pipe(Flow::Inbound, 0, End::Overlapped).expect("a pipe");
        let mut shell = Shell::<FromListener>::new(
            Started {
                pipes: (commands, messages),
                recorder: memory.recorder,
                origin: verbatim_protocol::peer::fixtures::TRACE.origin(),
                fault: crate::reader::begin::StartFault::None,
            },
            Runs::Listener,
        )
        .expect("a shell");
        let turns = LiveTurns::of_thread(crate::System, Carrier::of(shell.recorder))
            .expect("the thread's turns");
        let mut frame = Vec::new();
        put_frame(&mut frame, |body| {
            body.extend_from_slice(b"send");
            Ok(())
        })
        .expect("framed");
        drop(core_reads);
        let mut core = BlockingWriter::new(core_writes).expect("a writer");
        core.write_all(&frame).expect("written");
        drop(core);
        let mut root = Overdue {
            stepped: vec!["due"],
        };
        let ending = served(&mut root, &mut shell, turns);
        assert!(matches!(ending, Ending::PipeEnded), "{ending:?}");
        let at = PipePlace {
            pipe: PipeId {
                child: listener,
                dir: Dir::ToCore,
            },
            place: NonZeroU32::MIN,
        };
        let log = memory.log().expect("the log loads");
        (
            log.lines
                .into_iter()
                .map(|numbered| numbered.line.kind)
                .collect::<Vec<_>>(),
            at,
        )
    })
    .join()
    .expect("the shell's thread");
    let sent = lines
        .iter()
        .position(|kind| *kind == Kind::Send(Sent::Pipe(at)))
        .expect("the write's send line");
    let Some(Kind::Unwritten(Unwritten::Sending { at: failed, error })) = lines.get(sent + 1)
    else {
        panic!("no unwritten line after the send: {lines:?}");
    };
    assert_eq!(*failed, at);
    assert_eq!(error.kind, "BrokenPipe", "{error:?}");
    assert_eq!(error.error().kind(), std::io::ErrorKind::BrokenPipe);
}

/// A frame Core writes, by Core's own encoder, is read by the live reader and
/// recorded in its `receive` line as the same bytes: the text from which the
/// replay reads a message it delivers from its recorded content is the body
/// the live read gave, and the body the replay makes of its own Core's
/// message, `serde_json`'s writing of it, is that too.
#[test]
fn a_frame_core_writes_is_recorded_as_its_body() {
    let message = ToListener::Ask(Ask {
        number: RequestNumber(NonZeroU64::MIN),
        deadline: None,
        held: HeldView {
            handled: Handled::NoneYet,
            ids: std::collections::BTreeSet::new(),
        },
        trace: verbatim_protocol::peer::fixtures::TRACE,
        ask: ListenerAsk::Ping,
    });
    let replayed = serde_json::to_vec(&message).expect("written");
    let frame = verbatim_process::link::encode(&message).expect("framed");
    let (body, recorded) = std::thread::spawn(move || {
        let listener = LogId::Reader {
            role: ReaderRole::Listener,
            pid: NonZeroU32::MIN,
            generation: NonZeroU32::MIN,
            peer: NonZeroU64::MIN,
        };
        let memory = Memory::start(listener).expect("a recorder");
        let (core_writes, commands) = pipe(Flow::Outbound, 0, End::Overlapped).expect("a pipe");
        let (_core_reads, messages) = pipe(Flow::Inbound, 0, End::Overlapped).expect("a pipe");
        let mut shell = Shell::<FromListener>::new(
            Started {
                pipes: (commands, messages),
                recorder: memory.recorder,
                origin: verbatim_protocol::peer::fixtures::TRACE.origin(),
                fault: crate::reader::begin::StartFault::None,
            },
            Runs::Listener,
        )
        .expect("a shell");
        let mut turns = LiveTurns::of_thread(crate::System, Carrier::of(shell.recorder))
            .expect("the thread's turns");
        let mut core = BlockingWriter::new(core_writes).expect("a writer");
        core.write_all(&frame).expect("written");
        // The posted wake that starts the first read, then the read's own:
        // the frame comes by the second wake at the latest.
        let mut body = None;
        for _ in 0..2 {
            if let Woke::Read { mut frames, .. } = shell.wait(None)
                && let Some((read, _turn)) = frames.open(&mut turns).expect("live")
            {
                body = Some(read);
                break;
            }
        }
        drop(core);
        let log = memory.log().expect("the log loads");
        let recorded = log.lines.into_iter().find_map(|numbered| {
            if let Kind::Receive(receive) = numbered.line.kind {
                Some(receive.item.text().to_owned())
            } else {
                None
            }
        });
        (
            body.expect("the frame read"),
            recorded.expect("its receive line"),
        )
    })
    .join()
    .expect("the shell's thread");
    assert_eq!(body, replayed);
    assert_eq!(recorded.as_bytes(), body.as_slice());
}

/// A completion for no pipe of the reader's ends nothing: the message Core
/// writes after it is read, and the reader ends only at its pipe's end.
#[test]
fn a_completion_for_no_pipe_of_the_readers_ends_nothing() {
    let (ending, stepped) = std::thread::spawn(|| {
        let (core_writes, commands) = pipe(Flow::Outbound, 0, End::Overlapped).expect("a pipe");
        let (_core_reads, messages) = pipe(Flow::Inbound, 0, End::Overlapped).expect("a pipe");
        let mut shell = Shell::<FromListener>::new(
            Started {
                pipes: (commands, messages),
                recorder: unrecorded(),
                origin: verbatim_protocol::peer::fixtures::TRACE.origin(),
                fault: crate::reader::begin::StartFault::None,
            },
            Runs::Listener,
        )
        .expect("a shell");
        let mut turns = LiveTurns::of_thread(crate::System, Carrier::of(shell.recorder))
            .expect("the thread's turns");
        // The read is under way before Core writes, so that what Core writes
        // and the pipe's end come behind the stray completion.
        let woke = shell.wait(None);
        let mut root = Overdue {
            stepped: vec!["due"],
        };
        turn(
            &mut root,
            &mut shell,
            &mut turns,
            woke,
            &mut Left::default(),
        )
        .expect("the read goes on");
        shell.port.port().post(usize::MAX).expect("posted");
        let mut frame = Vec::new();
        put_frame(&mut frame, |body| {
            body.extend_from_slice(b"ok");
            Ok(())
        })
        .expect("framed");
        let mut core = BlockingWriter::new(core_writes).expect("a writer");
        core.write_all(&frame).expect("written");
        drop(core);
        let ending = served(&mut root, &mut shell, turns);
        (ending, root.stepped)
    })
    .join()
    .expect("the shell's thread");
    assert!(matches!(ending, Ending::PipeEnded), "{ending:?}");
    assert_eq!(stepped, ["due", "message"]);
}

/// A focus tell whose cached name is `length` characters.
fn named(length: usize) -> FromListener {
    use verbatim_model::property::{PropertyId, PropertyValue};
    use verbatim_protocol::peer::{Cached, ListenerTell, PropertyRead, PropertyReads};
    let mut tell = verbatim_protocol::peer::fixtures::focus(3);
    tell.cached = Cached::new(PropertyReads(vec![PropertyRead {
        id: PropertyId::Name,
        value: Ok(Some(PropertyValue::Text("x".repeat(length)))),
    }]))
    .expect("a name's text");
    FromListener::Event(Box::new(ListenerTell::UiaFocus(tell)))
}

/// A focus tell of 200,000 characters: a frame the pipe, which holds none,
/// cannot take until Core reads, so its write waits in flight, as
/// `verbatim-process`'s writer tests make one.
fn too_large_to_take() -> FromListener {
    named(200_000)
}

/// A message that does not encode, being longer than a frame may be, ends the
/// reader as a failed write does, and has no line, nor what its step made after
/// it. The replay's (`verbatim-scenario-replay`'s reader tests) ends so too.
#[test]
fn a_message_that_does_not_encode_ends_the_reader_unwritten() {
    use verbatim_protocol::peer::WorkerId;
    use verbatim_reader_rules_rewrite::shell::make;
    std::thread::spawn(|| {
        let listener = LogId::Reader {
            role: ReaderRole::Listener,
            pid: NonZeroU32::MIN,
            generation: NonZeroU32::MIN,
            peer: NonZeroU64::MIN,
        };
        let memory = Memory::start(listener).expect("a recorder");
        let (_core_writes, commands) = pipe(Flow::Outbound, 0, End::Overlapped).expect("a pipe");
        let (_core_reads, messages) = pipe(Flow::Inbound, 0, End::Overlapped).expect("a pipe");
        let mut shell = Shell::<FromListener>::new(
            Started {
                pipes: (commands, messages),
                recorder: memory.recorder,
                origin: verbatim_protocol::peer::fixtures::TRACE.origin(),
                fault: crate::reader::begin::StartFault::None,
            },
            Runs::Listener,
        )
        .expect("a shell");
        let before = memory.log().expect("the log loads").lines.len();
        let effects = vec![
            Effect::Send(named(verbatim_windows_calls::json::MAX_BODY_BYTES)),
            Effect::Start(WorkerId::mint(1)),
        ];
        let by = Carrier::<carrier::Start>::of(memory.recorder);
        let made = make(&mut shell, effects, &by, &mut Left::default());
        let Err(Stopped::Ends(Ending::WriteFailed(error))) = made else {
            panic!("{made:?}");
        };
        assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput);
        assert_eq!(shell.writer.state(), WriterState::Idle);
        let log = memory.log().expect("the log loads");
        assert_eq!(log.lines.len(), before, "{:?}", log.lines);
    })
    .join()
    .expect("the shell's thread");
}

/// A write in flight when Core closes its pipe, which Windows fails as it
/// completes, is recorded as its `unwritten` line of that wake, with std's
/// `BrokenPipe`, and no write is recorded failing as it was made: the shell
/// stops stepping there. The frame is too large to be taken by a pipe no
/// one reads, so its write cannot succeed, and Core's close of its reading
/// end fails it. The shell is woken by hand rather than served, since a
/// served shell then waits for its read's end.
#[test]
fn a_write_failing_in_flight_is_recorded_as_completing() {
    let lines = std::thread::spawn(|| {
        let listener = LogId::Reader {
            role: ReaderRole::Listener,
            pid: NonZeroU32::MIN,
            generation: NonZeroU32::MIN,
            peer: NonZeroU64::MIN,
        };
        let memory = Memory::start(listener).expect("a recorder");
        let (_core_writes, commands) = pipe(Flow::Outbound, 0, End::Overlapped).expect("a pipe");
        let (core_reads, messages) = pipe(Flow::Inbound, 0, End::Overlapped).expect("a pipe");
        let mut shell = Shell::<FromListener>::new(
            Started {
                pipes: (commands, messages),
                recorder: memory.recorder,
                origin: verbatim_protocol::peer::fixtures::TRACE.origin(),
                fault: crate::reader::begin::StartFault::None,
            },
            Runs::Listener,
        )
        .expect("a shell");
        let mut turns = LiveTurns::of_thread(crate::System, Carrier::of(shell.recorder))
            .expect("the thread's turns");
        shell
            .send(
                too_large_to_take(),
                &Body::of(&too_large_to_take()).expect("it is JSON"),
                NonZeroU32::MIN,
                &Carrier::<carrier::Start>::of(memory.recorder),
            )
            .expect("in flight");
        assert_eq!(shell.writer.state(), WriterState::InFlight);
        drop(core_reads);
        // The write's failure is owed once Core's reading end is closed;
        // a wait past the bound fails the test rather than hang it.
        let bound = Time(verbatim_process::clock::now_us() + 10_000_000);
        let mut root = Overdue {
            stepped: vec!["due"],
        };
        let mut left = Left::default();
        let stopped = loop {
            let woke = shell.wait(Some(bound));
            assert!(!matches!(woke, Woke::Own(_)), "no failure within the bound");
            if let Err(stopped) = turn(&mut root, &mut shell, &mut turns, woke, &mut left) {
                break stopped;
            }
        };
        assert!(matches!(stopped, Stopped::PipeClosed), "{stopped:?}");
        let log = memory.log().expect("the log loads");
        log.lines
            .into_iter()
            .map(|numbered| numbered.line.kind)
            .collect::<Vec<_>>()
    })
    .join()
    .expect("the shell's thread");
    let failed: Vec<_> = lines
        .iter()
        .filter_map(|kind| {
            if let Kind::Unwritten(unwritten) = kind {
                Some(unwritten)
            } else {
                None
            }
        })
        .collect();
    let [Unwritten::Completing { error }] = failed[..] else {
        panic!("not one completing failure: {failed:?}");
    };
    assert_eq!(error.kind, "BrokenPipe", "{error:?}");
    assert_eq!(error.error().kind(), std::io::ErrorKind::BrokenPipe);
}

/// What the root says of work it dropped, such as an outpost's opening that
/// failed, shows that work's trace, and shows none where it names none.
#[test]
fn a_roots_lines_show_the_trace_it_names() {
    let trace = verbatim_protocol::peer::fixtures::TRACE;
    let lines = std::thread::spawn(move || {
        let (_core_writes, commands) = pipe(Flow::Outbound, 0, End::Overlapped).expect("a pipe");
        let (_core_reads, messages) = pipe(Flow::Inbound, 0, End::Overlapped).expect("a pipe");
        let mut shell = Shell::<FromListener>::new(
            Started {
                pipes: (commands, messages),
                recorder: unrecorded(),
                origin: trace.origin(),
                fault: crate::reader::begin::StartFault::None,
            },
            Runs::Listener,
        )
        .expect("a shell");
        let ((), lines) = verbatim_test_log::logged(|| {
            shell.logged(Some(trace), "an opening failed");
            shell.defect(Some(trace), "an opening failed");
            shell.logged(None, "an answer to nothing");
        });
        lines
    })
    .join()
    .expect("the shell's thread");
    let traces: Vec<_> = lines.iter().map(|line| line.trace).collect();
    assert_eq!(traces, [Some(trace), Some(trace), None]);
}

/// Set in the child of the test below, which runs the case instead of
/// judging it.
const PANICKING_CHILD: &str = "VERBATIM_TEST_READER_ROOT_PANICS";

/// What the child's recorder writes before each line on standard error.
const RECORDED: &str = "recorded: ";

/// A recorder's sink writing each line to standard error after
/// [`RECORDED`], so the parent reads what the child recorded.
struct Stderr;

impl verbatim_recording::recorder::Sink for Stderr {
    fn append(
        &mut self,
        line: verbatim_recording::recorder::Offered<'_>,
    ) -> verbatim_recording::recorder::Appended {
        let mut stderr = std::io::stderr().lock();
        let _ = stderr.write_all(RECORDED.as_bytes());
        let _ = stderr.write_all(line.text());
        verbatim_recording::recorder::Appended::Written {
            at: verbatim_recording::recorder::Placed::NotInRing,
            took: 0,
        }
    }

    fn append_last(
        &mut self,
        lines: &[verbatim_recording::recorder::NumberedLine<'_>],
    ) -> verbatim_recording::recorder::Appended {
        for line in lines {
            self.append(verbatim_recording::recorder::Offered::Line(*line));
        }
        verbatim_recording::recorder::Appended::Written {
            at: verbatim_recording::recorder::Placed::NotInRing,
            took: 0,
        }
    }

    fn abandon(&mut self) {}

    fn window(&self) -> verbatim_recording::recorder::Window {
        verbatim_recording::recorder::Window::Whole
    }

    fn losses(&self) -> verbatim_recording::recorder::Losses {
        verbatim_recording::recorder::Losses::Counted
    }
}

/// A store that keeps nothing: the child writes no blob.
struct NoStore;

impl verbatim_recording::recorder::Store for NoStore {
    fn put(&self, _: verbatim_recording::blob::Hash, _: &str, _: &[u8]) -> Result<u64, String> {
        Ok(0)
    }
}

/// A recorder of a listener's log writing to [`Stderr`], kept for the
/// process's life.
fn stderr_recorder() -> &'static verbatim_recording::recorder::Recorder {
    use verbatim_recording::line::{
        Apartment, Header, ProcessStart, Profile, ThreadRole, ThreadStart, VERSION, VideoStart,
        Windows,
    };
    use verbatim_recording::utf16::Utf16;
    let header = Header {
        version: VERSION,
        commit: "test".to_owned(),
        profile: Profile::Debug,
        windows: Windows {
            build: 1,
            revision: 0,
            display_version: Utf16::from("test"),
            uia_core: Utf16::from("test"),
        },
        frequency: NonZeroU64::MIN,
        offset: 0,
        video: VideoStart::None,
    };
    let started = verbatim_recording::recorder::Recorder::start(
        Box::new(Stderr),
        Box::new(NoStore),
        LogId::Reader {
            role: ReaderRole::Listener,
            pid: NonZeroU32::MIN,
            generation: NonZeroU32::MIN,
            peer: NonZeroU64::MIN,
        },
        &header,
        ProcessStart {
            pid: NonZeroU32::MIN,
            image: Utf16::from("test.exe"),
            created: 1,
            start: verbatim_recording::start::Start::Unreplayed,
        },
        ThreadStart {
            name: Some("test".to_owned()),
            role: ThreadRole::Named("test".to_owned()),
            apartment: Apartment::None,
        },
        Box::new(|| 1),
    )
    .expect("the child's recorder starts");
    Box::leak(Box::new(started))
}

/// A root whose due is far off, which steps nothing.
struct Waiting;

impl Saves for Waiting {
    fn saved(&self) -> Result<Result<Saved, Unsaved>, NotQuiet> {
        Err(NotQuiet::Job)
    }
}

impl Root<Element> for Waiting {
    type Sent = FromListener;

    fn start(&mut self) -> Vec<Effect<Element, FromListener>> {
        Vec::new()
    }

    fn message<T: Turns>(
        &mut self,
        _: &[u8],
        _: &mut Turn<'_, T>,
    ) -> Result<Vec<Effect<Element, FromListener>>, Stop> {
        panic!("Core sends no message");
    }

    fn step<T: Turns>(
        &mut self,
        _: ShellInput<Element, FromListener>,
        _: &mut Turn<'_, T>,
    ) -> Stepped<Element, FromListener> {
        panic!("its due is far off and nothing is posted");
    }

    fn next_due(&self) -> Option<Time> {
        Some(Time(u64::MAX))
    }
}

/// A write that completed is settled in the wait: though the root has a
/// due, it is no input, so it writes no line and reads no clock. Core closes
/// its pipe only once it read the write whole, so the write's
/// completion comes before the pipe's end.
#[test]
fn a_completed_write_writes_no_line() {
    let kinds = std::thread::spawn(|| {
        let memory = Memory::start(LogId::Reader {
            role: ReaderRole::Listener,
            pid: NonZeroU32::MIN,
            generation: NonZeroU32::MIN,
            peer: NonZeroU64::MIN,
        })
        .expect("a recorder");
        let (core_writes, commands) = pipe(Flow::Outbound, 0, End::Overlapped).expect("a pipe");
        let (core_reads, messages) = pipe(Flow::Inbound, 0, End::Overlapped).expect("a pipe");
        let mut shell = Shell::<FromListener>::new(
            Started {
                pipes: (commands, messages),
                recorder: memory.recorder,
                origin: verbatim_protocol::peer::fixtures::TRACE.origin(),
                fault: crate::reader::begin::StartFault::None,
            },
            Runs::Listener,
        )
        .expect("a shell");
        let mut turns = LiveTurns::of_thread(crate::System, Carrier::of(shell.recorder))
            .expect("the thread's turns");
        // Too large to finish as it is made, so its completion comes to the
        // wait, once Core reads.
        shell
            .send(
                too_large_to_take(),
                &Body::of(&too_large_to_take()).expect("it is JSON"),
                NonZeroU32::MIN,
                &Carrier::<carrier::Start>::of(memory.recorder),
            )
            .expect("in flight");
        assert_eq!(shell.writer.state(), WriterState::InFlight);
        // The posted wake that starts the first read is taken before Core
        // reads, so that the pipe's end comes behind the write's completion.
        let woke = shell.wait(None);
        let then = if let Woke::Read { then, .. } = &woke {
            Some(then)
        } else {
            None
        };
        assert!(matches!(then, Some(Reading::Going)), "{woke:?}");
        turn(
            &mut Waiting,
            &mut shell,
            &mut turns,
            woke,
            &mut Left::default(),
        )
        .expect("the read goes on");
        let core = std::thread::spawn(move || {
            let reads = verbatim_process::transport::BlockingReader::new(core_reads);
            let mut reads = std::io::BufReader::new(reads.expect("a reader"));
            let read = verbatim_process::transport::read_frame(&mut reads);
            assert!(read.expect("a frame").is_some(), "the reader's message");
            drop(core_writes);
        });
        let ending = served(&mut Waiting, &mut shell, turns);
        assert!(matches!(ending, Ending::PipeEnded), "{ending:?}");
        core.join().expect("Core's side");
        // Its completion was taken, not left in the port.
        assert_eq!(shell.writer.state(), WriterState::Idle);
        let log = memory.log().expect("the log loads");
        let own = log.lines.first().expect("a line").line.th;
        let lines = log.lines.iter().filter(|line| line.line.th == own);
        let kinds = lines.map(|line| line.line.kind.name());
        kinds.collect::<Vec<_>>()
    })
    .join()
    .expect("the shell's thread");
    // The last is the pipe's end.
    assert_eq!(kinds, ["process", "thread", "send", "halt"]);
}

/// A root that panics at its start, holding an element on its way to a
/// worker, as a root's unwind may drop one.
struct Panicking(Option<verbatim_reader_rules_rewrite::platform::UnopenedElement<Element>>);

/// It holds no part: these tests write no checkpoint.
impl Saves for Panicking {
    fn saved(&self) -> Result<Result<Saved, Unsaved>, NotQuiet> {
        Err(NotQuiet::Job)
    }
}

impl Root<Element> for Panicking {
    type Sent = FromListener;

    fn start(&mut self) -> Vec<Effect<Element, FromListener>> {
        let _in_flight = self.0.take();
        panic!("a test root panics, on purpose, with an element in flight");
    }

    fn message<T: Turns>(
        &mut self,
        _: &[u8],
        _: &mut Turn<'_, T>,
    ) -> Result<Vec<Effect<Element, FromListener>>, Stop> {
        panic!("a root that panicked at its start is stepped again");
    }

    fn step<T: Turns>(
        &mut self,
        _: ShellInput<Element, FromListener>,
        _: &mut Turn<'_, T>,
    ) -> Stepped<Element, FromListener> {
        panic!("a root that panicked at its start is stepped again");
    }

    fn next_due(&self) -> Option<Time> {
        None
    }
}

/// A panic in a turn of the main thread, with an element on its way
/// dropped by the unwind, ends the reader cleanly with `Panicked`'s code:
/// the element is released on the registration thread, never the main
/// thread, which a debug build would end at once, and before the process
/// ends. The test runs itself as its child, which serves the root.
#[test]
fn a_main_thread_panic_releases_its_element_in_flight_and_ends_the_reader_panicked() {
    if std::env::var_os(PANICKING_CHILD).is_some() {
        use verbatim_reader_rules_rewrite::platform::{UnopenedElement, Windows as _};
        verbatim_process::panics::install(verbatim_process::panics::Policy::Ends);
        let recorder = stderr_recorder();
        let mta = verbatim_win32::threads::Mta::join().expect("the apartment");
        let (lease, leased) = crate::Lease::new();
        let mut platform = crate::reader::platform::worker(mta, Runs::Listener, leased, recorder)
            .expect("a client");
        let desktop = platform
            .desktop()
            .expect("a live read misses nothing")
            .expect("the desktop's window");
        let element = platform
            .window_element(desktop, &[])
            .expect("the desktop's element");
        let in_flight = UnopenedElement::of::<crate::reader::platform::WinApis>(element);
        // The thread stays in the apartment, as the shell's does.
        let _in_apartment = crate::reader::platform::end(platform);
        std::mem::forget(lease);
        let (core_writes, commands) = pipe(Flow::Outbound, 0, End::Overlapped).expect("a pipe");
        let (core_reads, messages) = pipe(Flow::Inbound, 0, End::Overlapped).expect("a pipe");
        // Core's ends stay open, so the reader ends by its panic alone.
        std::mem::forget((core_writes, core_reads));
        let shell = Shell::<FromListener>::new(
            Started {
                pipes: (commands, messages),
                recorder,
                origin: verbatim_protocol::peer::fixtures::TRACE.origin(),
                fault: crate::reader::begin::StartFault::None,
            },
            Runs::Listener,
        )
        .expect("a shell");
        eprintln!("the shell serves");
        shell.serve(Panicking(Some(in_flight)), None);
    }
    let output = std::process::Command::new(std::env::current_exe().expect("this test binary"))
        .args([
            "--exact",
            "reader::shell::tests::a_main_thread_panic_releases_its_element_in_flight_and_ends_the_reader_panicked",
            "--nocapture",
            "--test-threads=1",
        ])
        .env(PANICKING_CHILD, "1")
        .output()
        .expect("the child ran");
    let stderr = String::from_utf8_lossy(&output.stderr);
    let code = output.status.code().map(i32::cast_unsigned);
    assert_eq!(code, Some(ReaderEnd::Panicked.code()), "{stderr}");
    let serves = stderr.find("the shell serves").expect("the shell served");
    let released: Vec<_> = stderr
        .match_indices(RECORDED)
        .filter_map(|(at, _)| Some((at, stderr.get(at..)?.lines().next()?)))
        .filter(|(at, line)| *at > serves && line.contains("\"rl\":"))
        .collect();
    assert_eq!(released.len(), 1, "the element's one release: {stderr}");
}
