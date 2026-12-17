//! The live link over real pipes and the main thread's port: a passed due
//! stepped before input queued behind it, and an undecodable frame read
//! after a good one.

use std::io::Write as _;

use verbatim_process::overlapped::{End, Flow, pipe};
use verbatim_process::transport::{BlockingWriter, put_frame};
use verbatim_protocol::peer::end::ReaderEnd;
use verbatim_protocol::peer::{FromListener, Time};
use verbatim_reader_rules_rewrite::platform::Runs;
use verbatim_reader_rules_rewrite::reader::Effect;
use verbatim_reader_rules_rewrite::role::ListenerAnswer;
use verbatim_reader_rules_rewrite::shell::{
    Ending, Item, Left, Link, Root, ShellInput, Stop, Undecoded, Waits, exit_code, woken,
};

use super::{Shell, Started};
use crate::reader::platform::Element;
use verbatim_recording::recorder::unrecorded;

/// A root whose due has passed until it is stepped with `Due`, which takes
/// only the frame `ok` and writes down each input's kind.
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
        if body != b"ok" {
            return Err(Stop::Undecoded(Undecoded("not ok".to_owned())));
        }
        self.stepped.push("message");
        Ok(Vec::new())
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
        let mut left = Left::default();
        let ending = loop {
            let woke = shell.wait(root.next_due()).expect("a wake");
            if let Err(ending) = woken(&mut root, &mut shell, woke, &mut left) {
                break ending;
            }
        };
        (ending, root.stepped)
    })
    .join()
    .expect("the shell's thread");
    assert!(matches!(ending, Ending::Undecoded(_)), "{ending:?}");
    assert_eq!(stepped, ["due", "message"]);
    assert_eq!(exit_code(&ending), ReaderEnd::Malformed);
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
