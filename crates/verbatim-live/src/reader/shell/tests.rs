//! The live link over real pipes and the main thread's port: a passed due
//! stepped before input queued behind it, an undecodable frame read after a
//! good one, and a write that finds Core's pipe closed.

use std::io::Write as _;
use std::num::{NonZeroU32, NonZeroU64};

use verbatim_process::link::WriterState;
use verbatim_process::overlapped::{End, Flow, pipe};
use verbatim_process::transport::{BlockingWriter, put_frame};
use verbatim_protocol::peer::end::ReaderEnd;
use verbatim_protocol::peer::{FromListener, Time};
use verbatim_reader_rules_rewrite::platform::Runs;
use verbatim_reader_rules_rewrite::reader::Effect;
use verbatim_reader_rules_rewrite::role::ListenerAnswer;
use verbatim_reader_rules_rewrite::shell::{
    Ending, Item, Left, Link, Root, ShellInput, Stop, Stopped, Undecoded, Waits, Woke, exit_code,
    serve, woken,
};

use super::{Shell, Started};
use crate::reader::platform::Element;
use verbatim_recording::ids::{Dir, LogId, PipeId, PipePlace, ReaderRole};
use verbatim_recording::line::{Kind, Sent, Unwritten};
use verbatim_recording::memory::Memory;
use verbatim_recording::recorder::unrecorded;

/// A root whose due has passed until it is stepped with `Due`, which takes
/// only the frames `ok` and `send`, the second sending Core a program's
/// record, and writes down each input's kind.
#[derive(Default)]
struct Overdue {
    stepped: Vec<&'static str>,
}

impl Root<Element> for Overdue {
    type Sent = FromListener;

    fn start(&mut self) -> Vec<Effect<Element, FromListener>> {
        Vec::new()
    }

    fn message(
        &mut self,
        body: &[u8],
        _: Time,
    ) -> Result<Vec<Effect<Element, FromListener>>, Stop> {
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

    fn step(
        &mut self,
        input: ShellInput<Element, FromListener>,
        _: Time,
    ) -> Result<Vec<Effect<Element, FromListener>>, ReaderEnd> {
        self.stepped.push(match input {
            ShellInput::Due => "due",
            ShellInput::Answered(ListenerAnswer::Registered(_)) => "registered",
            ShellInput::Completed(..) | ShellInput::Delivered(_) => "other",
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
            },
            Runs::Listener,
        )
        .expect("a shell");
        shell
            .process
            .inbox
            .send(Item::Answered(ListenerAnswer::Registered(Ok(()))))
            .expect("queued");
        let mut root = Overdue::default();
        let mut left = Left::default();
        while !root.stepped.contains(&"registered") {
            let woke = shell.wait(root.next_due()).expect("a wake");
            woken(&mut root, &mut shell, woke, &mut left).expect("a turn");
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
            },
            Runs::Listener,
        )
        .expect("a shell");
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
        let (ending, _) = serve(&mut root, &mut shell);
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
            },
            Runs::Listener,
        )
        .expect("a shell");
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
        let (ending, _) = serve(&mut root, &mut shell);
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
            },
            Runs::Listener,
        )
        .expect("a shell");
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
        let (ending, _) = serve(&mut root, &mut shell);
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

/// A focus tell whose cached name is 200,000 characters: a frame the pipe,
/// which holds none, cannot take until Core reads, so its write waits in
/// flight, as `verbatim-process`'s writer tests make one.
fn too_large_to_take() -> FromListener {
    use verbatim_model::property::{PropertyId, PropertyValue};
    use verbatim_protocol::peer::{Cached, ListenerTell, PropertyRead, PropertyReads};
    let mut tell = verbatim_protocol::peer::fixtures::focus(3);
    tell.cached = Cached::new(PropertyReads(vec![PropertyRead {
        id: PropertyId::Name,
        value: Ok(Some(PropertyValue::Text("x".repeat(200_000)))),
    }]))
    .expect("a name's text");
    FromListener::Event(Box::new(ListenerTell::UiaFocus(tell)))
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
            },
            Runs::Listener,
        )
        .expect("a shell");
        shell.send(too_large_to_take()).expect("in flight");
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
            let woke = shell.wait(Some(bound)).expect("a wake");
            assert!(!matches!(woke, Woke::Due), "no failure within the bound");
            if let Err(stopped) = woken(&mut root, &mut shell, woke, &mut left) {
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
