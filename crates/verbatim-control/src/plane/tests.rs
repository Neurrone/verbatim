//! The plane over a real named pipe of each test's own, with a stand-in
//! for Core that hands each forwarded request to the test to answer or
//! drop.

use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError};

use verbatim_model::{Pid, UtteranceEnding, UtteranceId};
use verbatim_protocol::peer::end::{ChildEnd, ReaderEnd};
use verbatim_protocol::peer::{ProcessKey, ProcessRun, Time};

use super::serving::EVENTS_ENCODED;
use super::*;
use crate::protocol::Frame;
use crate::protocol::JobPlace;
use crate::protocol::ReplyPayload;
use crate::protocol::Request;
use crate::protocol::RequestEnvelope;
use crate::protocol::StatusInfo;
use crate::protocol::{LatencyStage, LatencyStageKind};
use crate::protocol::{PROTOCOL_VERSION, read_message, write_message};

/// How long a test waits for what it is owed before it fails.
const BOUND: Duration = Duration::from_secs(10);

/// A pipe name no other test or Verbatim uses.
fn pipe_name() -> String {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    format!(
        r"\\.\pipe\verbatim-plane-test-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    )
}

/// A plane, and what it forwards to Core.
struct Rig {
    name: String,
    plane: ControlPlane,
    forwarded: Receiver<Forwarded>,
}

impl Rig {
    fn new() -> Self {
        Self::of(Keyboard::Hooked)
    }

    /// A plane of a Core whose hook is as `keyboard` says.
    fn of(keyboard: Keyboard) -> Self {
        let name = pipe_name();
        let (sink, forwarded) = mpsc::channel();
        let core: CoreSink = Box::new(move |item| {
            let _ = sink.send(item);
        });
        let plane = ControlPlane::start_on(&name, keyboard, core).expect("the plane starts");
        Self {
            name,
            plane,
            forwarded,
        }
    }

    /// A client that has said `Hello`.
    fn client(&self) -> Client {
        let mut client = Client::open(&self.name);
        client.send(
            1,
            Request::Hello {
                protocol_version: PROTOCOL_VERSION,
            },
        );
        assert_eq!(
            client.frame(),
            Frame::Reply {
                to: 1,
                payload: ReplyPayload::Hello {
                    protocol_version: PROTOCOL_VERSION
                }
            }
        );
        client
    }

    fn forwarded(&self) -> Forwarded {
        self.forwarded
            .recv_timeout(BOUND)
            .expect("a request is forwarded")
    }

    /// Shows that nothing was forwarded before a `Status` that `client`
    /// sends now as request `id`: the plane forwards in the order it
    /// reads, so anything forwarded earlier would come first.
    fn nothing_forwarded_before(&self, client: &mut Client, id: u64) {
        client.send(id, Request::Status);
        let Forwarded::Status(status) = self.forwarded() else {
            panic!("the status is forwarded next");
        };
        status.answer(Answer::Error("probe".into()));
        assert_eq!(
            client.frame(),
            Frame::Error {
                to: id,
                message: "probe".into()
            }
        );
    }

    fn post(&self, broadcast: Broadcast) {
        self.plane.inbox().post(broadcast).expect("posted");
    }
}

/// A synchronous client: each test writes, then reads, never both at once.
struct Client {
    writer: File,
    reader: BufReader<File>,
}

impl Client {
    fn open(name: &str) -> Self {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .open(name)
            .expect("the pipe opens");
        Self {
            reader: BufReader::new(file.try_clone().expect("cloned")),
            writer: file,
        }
    }

    fn send(&mut self, id: u64, request: Request) {
        write_message(&mut self.writer, &RequestEnvelope { id, request }).expect("written");
    }

    fn line(&mut self, line: &[u8]) {
        self.writer.write_all(line).expect("written");
    }

    fn frame(&mut self) -> Frame {
        read_message(&mut self.reader)
            .expect("read")
            .expect("a frame, not the end")
    }

    /// Reads to the connection's end, which must come next.
    fn end(&mut self) {
        let mut rest = String::new();
        let read = self.reader.read_line(&mut rest);
        assert!(
            matches!(read, Ok(0)) || read.is_err(),
            "the connection ends, but read {read:?}: {rest}"
        );
    }
}

fn speech_ended(utterance: u64) -> Broadcast {
    Broadcast::speech_ended(UtteranceId(utterance), UtteranceEnding::Completed)
}

fn outpost_ended() -> Broadcast {
    let program = ProcessRun {
        pid: Pid::of::<5>(),
        created: 9,
    };
    Broadcast::outpost_ended(program, ChildEnd::Deliberate(ReaderEnd::ProgramGone))
}

/// An event frame of the job `job`.
fn event(job: &str) -> Broadcast {
    let program = ProcessRun {
        pid: Pid::of::<40>(),
        created: 2,
    };
    Broadcast::job_started(
        "listener-1.1:7".parse().expect("a trace id"),
        Time(5),
        job.to_owned(),
        None,
        JobPlace::Program(ProcessKey::Run(program)),
    )
}

/// A speech frame of `text` for utterance `index`.
fn speech(index: u64, text: &str) -> Broadcast {
    Broadcast::speech_queued(
        UtteranceId(index),
        "core-1:1".parse().expect("a trace id"),
        text.to_owned(),
        None,
        Time(0),
    )
}

#[test]
fn a_first_request_not_hello_is_answered_with_an_error_and_the_end() {
    let rig = Rig::new();
    let mut client = Client::open(&rig.name);
    client.send(4, Request::Status);
    assert_eq!(
        client.frame(),
        Frame::Error {
            to: 4,
            message: "first request on a connection must be Hello".into()
        }
    );
    client.end();
    let mut next = rig.client();
    rig.nothing_forwarded_before(&mut next, 2);
}

/// `Hello` is answered with the plane's version when the client names it,
/// and any other is refused with the connection's end, first or later on
/// the connection, so that no client reads a vocabulary it does not speak.
#[test]
fn a_hello_of_another_version_is_refused_and_ends_the_connection() {
    let rig = Rig::new();
    let refusal = |offered| Frame::Error {
        to: 1,
        message: format!(
            "this plane speaks control protocol version {PROTOCOL_VERSION}, not {offered}"
        ),
    };
    for offered in [0, PROTOCOL_VERSION - 1, PROTOCOL_VERSION + 1] {
        let mut client = Client::open(&rig.name);
        client.send(
            1,
            Request::Hello {
                protocol_version: offered,
            },
        );
        assert_eq!(client.frame(), refusal(offered));
        client.end();
    }
    let mut client = Client::open(&rig.name);
    client.send(
        1,
        Request::Hello {
            protocol_version: PROTOCOL_VERSION,
        },
    );
    assert_eq!(
        client.frame(),
        Frame::Reply {
            to: 1,
            payload: ReplyPayload::Hello {
                protocol_version: PROTOCOL_VERSION
            }
        }
    );
    client.send(
        1,
        Request::Hello {
            protocol_version: PROTOCOL_VERSION - 1,
        },
    );
    assert_eq!(client.frame(), refusal(PROTOCOL_VERSION - 1));
    client.end();
    let mut next = rig.client();
    rig.nothing_forwarded_before(&mut next, 2);
}

#[test]
fn a_malformed_line_ends_the_connection_and_the_next_client_connects() {
    let rig = Rig::new();
    let mut client = rig.client();
    client.line(b"not json\n");
    client.end();
    drop(client);
    let mut next = rig.client();
    next.send(2, Request::Status);
    assert!(matches!(rig.forwarded(), Forwarded::Status(_)));
}

/// A connection's second request waits in its bytes until the first is
/// answered, and is then forwarded.
#[test]
fn a_second_request_is_forwarded_only_once_the_first_is_answered() {
    let rig = Rig::new();
    let mut client = rig.client();
    client.send(2, Request::Status);
    client.send(3, Request::DumpTree { locations: true });
    let Forwarded::Status(first) = rig.forwarded() else {
        panic!("the status is forwarded first");
    };
    let mut other = rig.client();
    rig.nothing_forwarded_before(&mut other, 2);
    first.answer(Answer::Error("first".into()));
    assert_eq!(
        client.frame(),
        Frame::Error {
            to: 2,
            message: "first".into()
        }
    );
    let Forwarded::DumpTree { locations, reply } = rig.forwarded() else {
        panic!("the dump is forwarded second");
    };
    assert!(locations);
    reply.answer(Answer::Reply(ReplyPayload::Idle));
    assert_eq!(
        client.frame(),
        Frame::Reply {
            to: 3,
            payload: ReplyPayload::Idle
        }
    );
    client.send(4, Request::DumpFocus);
    let Forwarded::DumpFocus(reply) = rig.forwarded() else {
        panic!("the focus dump is forwarded");
    };
    drop(reply);
    assert_eq!(
        client.frame(),
        Frame::Error {
            to: 4,
            message: ABANDONED.into()
        }
    );
}

/// `DumpQueue` is forwarded to Core and its report reaches the client, and
/// a tree dump with no tree is answered with why, as a reply.
#[test]
fn a_queue_dump_and_a_failed_tree_dump_are_answered_as_replies() {
    use crate::protocol::{QueueReport, TreeNotDumped};
    let rig = Rig::new();
    let mut client = rig.client();
    client.send(2, Request::DumpQueue);
    let Forwarded::DumpQueue(reply) = rig.forwarded() else {
        panic!("the queue dump is forwarded");
    };
    let queue = QueueReport {
        pending: Vec::new(),
        asked: None,
        held: Vec::new(),
    };
    reply.answer(Answer::Reply(ReplyPayload::Queue(queue.clone())));
    assert_eq!(
        client.frame(),
        Frame::Reply {
            to: 2,
            payload: ReplyPayload::Queue(queue)
        }
    );
    client.send(3, Request::DumpTree { locations: false });
    let Forwarded::DumpTree { locations, reply } = rig.forwarded() else {
        panic!("the tree dump is forwarded");
    };
    assert!(!locations);
    let failed = TreeNotDumped::NoFocus;
    reply.answer(Answer::Reply(ReplyPayload::TreeNotDumped(failed)));
    assert_eq!(
        client.frame(),
        Frame::Reply {
            to: 3,
            payload: ReplyPayload::TreeNotDumped(failed)
        }
    );
}

/// Two connections' requests are out to Core at once, and each answer
/// goes to its own connection.
#[test]
fn requests_of_two_connections_are_out_at_once() {
    let rig = Rig::new();
    let (mut first, mut second) = (rig.client(), rig.client());
    first.send(
        2,
        Request::AwaitIdle {
            after_input: Some(3),
            timeout_us: 1_500_000,
        },
    );
    let Forwarded::AwaitIdle {
        after,
        within,
        reply: first_reply,
    } = rig.forwarded()
    else {
        panic!("the first connection's request");
    };
    assert_eq!((after, within), (Some(3), Duration::from_millis(1500)));
    second.send(7, Request::Status);
    let Forwarded::Status(second_reply) = rig.forwarded() else {
        panic!("the second connection's request");
    };
    second_reply.answer(Answer::Error("second".into()));
    first_reply.answer(Answer::Error("first".into()));
    assert_eq!(
        second.frame(),
        Frame::Error {
            to: 7,
            message: "second".into()
        }
    );
    assert_eq!(
        first.frame(),
        Frame::Error {
            to: 2,
            message: "first".into()
        }
    );
}

#[test]
fn a_request_dropped_unanswered_is_answered_abandoned_once() {
    let rig = Rig::new();
    let mut client = rig.client();
    client.send(2, Request::Status);
    drop(rig.forwarded());
    assert_eq!(
        client.frame(),
        Frame::Error {
            to: 2,
            message: ABANDONED.into()
        }
    );
    client.send(3, Request::SubscribeEvents);
    assert_eq!(
        client.frame(),
        Frame::Reply {
            to: 3,
            payload: ReplyPayload::Ok
        },
        "nothing came between: the abandon is answered once"
    );
}

/// An answer for a connection that has ended is dropped, and the plane
/// serves on.
#[test]
fn an_answer_for_an_ended_connection_is_dropped() {
    let rig = Rig::new();
    let mut gone = rig.client();
    gone.send(2, Request::Status);
    let Forwarded::Status(reply) = rig.forwarded() else {
        panic!("the status is forwarded");
    };
    drop(gone);
    let mut client = rig.client();
    reply.answer(Answer::Error("late".into()));
    client.send(5, Request::Status);
    let Forwarded::Status(reply) = rig.forwarded() else {
        panic!("the next status is forwarded");
    };
    reply.answer(Answer::Error("current".into()));
    assert_eq!(
        client.frame(),
        Frame::Error {
            to: 5,
            message: "current".into()
        }
    );
}

/// A status reply names no synthesizer before speech has started, and the
/// active one, read on the plane's thread as the reply is written, after.
#[test]
fn a_status_reply_carries_the_active_synthesizer_once_speech_has_started() {
    let rig = Rig::new();
    let mut client = rig.client();
    let core_status = || CoreStatus {
        pid: Pid::of::<1>(),
        version: "v".into(),
        outposts: Vec::new(),
        ready: true,
    };
    let status = |active_synth: Option<&str>| StatusInfo {
        pid: Pid::of::<1>(),
        version: "v".into(),
        active_synth: active_synth.map(str::to_owned),
        outposts: Vec::new(),
        ready: true,
    };
    for (id, synth) in [(2, None), (3, Some("espeak"))] {
        if synth.is_some() {
            let name = SynthName::new(|| "espeak".to_owned());
            let latency = LatencyReader::new(|_| Vec::new());
            let inbox = rig.plane.inbox();
            inbox.speech_ready(name, latency).expect("posted");
        }
        client.send(id, Request::Status);
        let Forwarded::Status(reply) = rig.forwarded() else {
            panic!("the status is forwarded");
        };
        reply.answer(Answer::Status(core_status()));
        assert_eq!(
            client.frame(),
            Frame::Reply {
                to: id,
                payload: ReplyPayload::Status(status(synth)),
            }
        );
    }
}

/// What the plane answers a dump of the trace of inputs, until the trace
/// is rebuilt: an error that says so, so it does not read as a fault.
#[test]
fn a_request_not_built_is_answered_with_its_error() {
    let rig = Rig::new();
    let mut client = rig.client();
    client.send(2, Request::DumpRecorder);
    let message = "the trace of inputs is not yet rebuilt; it returns with the trace";
    assert_eq!(
        client.frame(),
        Frame::Error {
            to: 2,
            message: message.into()
        }
    );
    rig.nothing_forwarded_before(&mut client, 100);
}

/// The latency records are read on the plane's own thread, as many as the
/// client asks for, and nothing is forwarded to Core; before speech has
/// started there are none.
#[test]
fn latency_is_answered_on_the_planes_thread() {
    let rig = Rig::new();
    let mut client = rig.client();
    let record = LatencyRecord {
        trace_id: "listener-1.1:7".parse().expect("a trace id"),
        began_at: Time(1),
        speech_queued_at: Time(5),
        audio_started_at: Time(9),
        waited_us: Some(2),
        stages: vec![LatencyStage {
            kind: LatencyStageKind::Reads { calls: 3 },
            duration_us: 4,
        }],
    };
    let reply = |to, records| Frame::Reply {
        to,
        payload: ReplyPayload::Latency(records),
    };
    client.send(2, Request::Latency { last_n: 3 });
    assert_eq!(client.frame(), reply(2, Vec::new()));
    let (read, reads) = mpsc::channel();
    let given = record.clone();
    let reader = LatencyReader::new(move |last_n| {
        let _ = read.send((last_n, thread::current().name().map(str::to_owned)));
        vec![given.clone()]
    });
    let name = SynthName::new(|| "espeak".to_owned());
    let inbox = rig.plane.inbox();
    inbox.speech_ready(name, reader).expect("posted");
    client.send(3, Request::Latency { last_n: 3 });
    assert_eq!(client.frame(), reply(3, vec![record]));
    let on = Some("verbatim-control-plane".to_owned());
    assert_eq!(reads.recv_timeout(BOUND), Ok((3, on)));
    rig.nothing_forwarded_before(&mut client, 100);
}

/// A request to open the menu is forwarded to Core, and its answer, `Ok`
/// or an error, is the client's reply.
#[test]
fn an_open_menu_is_forwarded_and_answered_by_core() {
    let rig = Rig::new();
    let mut client = rig.client();
    client.send(2, Request::OpenMenu);
    let Forwarded::OpenMenu(reply) = rig.forwarded() else {
        panic!("the request to open the menu is forwarded");
    };
    reply.answer(Answer::Reply(ReplyPayload::Ok));
    assert_eq!(
        client.frame(),
        Frame::Reply {
            to: 2,
            payload: ReplyPayload::Ok,
        }
    );
    client.send(3, Request::OpenMenu);
    let Forwarded::OpenMenu(reply) = rig.forwarded() else {
        panic!("the request to open the menu is forwarded");
    };
    reply.answer(Answer::Error("ended".into()));
    assert_eq!(
        client.frame(),
        Frame::Error {
            to: 3,
            message: "ended".into()
        }
    );
}

/// A quit, and a debug build's fault for Core, is forwarded with no reply,
/// and no later line is read.
#[test]
fn a_quit_or_a_fault_is_forwarded_with_no_reply_and_nothing_after_it_is_read() {
    let fault = crate::protocol::InjectedFault::Hang;
    for (request, expected) in [
        (Request::Quit, Forwarded::Quit),
        (
            Request::InjectFault { fault },
            Forwarded::InjectFault(CoreFault::Hang),
        ),
    ] {
        quit_or_fault(request, &expected);
    }
}

/// The hook's panic of a Core with no hook is answered an error within
/// [`BOUND`], sends no key and forwards nothing, and the connection serves
/// the next request.
#[test]
fn the_hooks_panic_of_a_core_with_no_hook_is_an_error() {
    let rig = Rig::of(Keyboard::Unhooked);
    let mut client = rig.client();
    let fault = crate::protocol::InjectedFault::PanicHook;
    client.send(2, Request::InjectFault { fault });
    let (answer, answered) = mpsc::channel();
    let reading = thread::spawn(move || answer.send(client.frame()).ok().map(|()| client));
    let answer = answered
        .recv_timeout(BOUND)
        .expect("answered within the bound");
    let refused = matches!(&answer, Frame::Error { to: 2, message } if message == NO_HOOK);
    assert!(refused, "{answer:?}");
    let mut client = reading.join().unwrap().expect("the frame was taken");
    client.send(3, Request::Status);
    assert!(matches!(rig.forwarded(), Forwarded::Status(_)));
}

/// `request` is forwarded as `expected`, and the `Status` after it is not.
fn quit_or_fault(request: Request, expected: &Forwarded) {
    let rig = Rig::new();
    let mut client = rig.client();
    client.send(2, request);
    client.send(3, Request::Status);
    let forwarded = rig.forwarded();
    assert_eq!(format!("{forwarded:?}"), format!("{expected:?}"));
    assert_eq!(rig.plane.finish(BOUND), Finished::Done);
    // The plane's thread has ended, so it forwards nothing more.
    match rig.forwarded.recv_timeout(BOUND) {
        Err(RecvTimeoutError::Disconnected) => {}
        other => panic!("nothing after {expected:?} is forwarded, but {other:?}"),
    }
    client.end();
}

/// The first speech subscriber gets the speech posted before it, then
/// each frame posted after, none twice and none missed; an event
/// subscriber gets only events.
#[test]
fn a_speech_subscriber_gets_the_history_then_live_frames() {
    let rig = Rig::new();
    let mut events = rig.client();
    events.send(2, Request::SubscribeEvents);
    assert_eq!(
        events.frame(),
        Frame::Reply {
            to: 2,
            payload: ReplyPayload::Ok
        }
    );
    rig.post(speech_ended(1));
    rig.post(speech_ended(2));
    let mut speech = rig.client();
    speech.send(2, Request::SubscribeSpeech);
    rig.post(speech_ended(3));
    rig.post(outpost_ended());
    assert_eq!(
        speech.frame(),
        Frame::Reply {
            to: 2,
            payload: ReplyPayload::Ok
        }
    );
    for utterance in 1..=3 {
        assert_eq!(speech.frame(), *speech_ended(utterance).frame());
    }
    assert_eq!(events.frame(), *outpost_ended().frame());
    // A second subscriber gets no history, only what follows.
    let mut later = rig.client();
    later.send(2, Request::SubscribeSpeech);
    assert_eq!(
        later.frame(),
        Frame::Reply {
            to: 2,
            payload: ReplyPayload::Ok
        }
    );
    rig.post(speech_ended(4));
    assert_eq!(later.frame(), *speech_ended(4).frame());
    assert_eq!(speech.frame(), *speech_ended(4).frame());
}

/// An event goes to event subscribers alone, and is not encoded while there
/// is none, a speech subscriber being none.
#[test]
fn an_event_is_encoded_only_for_an_event_subscriber() {
    let rig = Rig::new();
    let mut listener = rig.client();
    listener.send(2, Request::SubscribeSpeech);
    listener.frame();
    rig.post(event("unwatched"));
    let mut watcher = rig.client();
    watcher.send(2, Request::SubscribeEvents);
    watcher.frame();
    rig.post(event("watched"));
    rig.post(speech_ended(1));
    assert_eq!(watcher.frame(), *event("watched").frame());
    assert_eq!(listener.frame(), *speech_ended(1).frame());
    let encoded = EVENTS_ENCODED.lock().expect("held");
    assert!(encoded.iter().any(|job| job == "watched"));
    assert!(!encoded.iter().any(|job| job == "unwatched"));
}

/// With no subscriber the history is kept below its limit and dropped at
/// it, so speech is not copied without end for a plane no one uses; a
/// subscriber after that gets only what follows.
#[test]
fn the_speech_history_is_dropped_once_full_with_no_subscriber() {
    let limit = STARTUP_HISTORY_LIMIT as u64;
    for (posted, replayed) in [(limit - 1, limit - 1), (limit, 0)] {
        let rig = Rig::new();
        for utterance in 0..posted {
            rig.post(speech_ended(utterance));
        }
        let mut client = rig.client();
        client.send(2, Request::SubscribeSpeech);
        assert_eq!(
            client.frame(),
            Frame::Reply {
                to: 2,
                payload: ReplyPayload::Ok
            }
        );
        for utterance in 0..replayed {
            assert_eq!(client.frame(), *speech_ended(utterance).frame());
        }
        rig.post(speech_ended(posted));
        assert_eq!(client.frame(), *speech_ended(posted).frame());
    }
}

/// Frames posted from two threads reach a subscriber in the inbox's
/// order, and an answer posted after a frame by one thread is written
/// after it.
#[test]
fn frames_and_answers_are_written_in_the_order_posted() {
    let rig = Rig::new();
    let mut client = rig.client();
    client.send(2, Request::SubscribeSpeech);
    assert_eq!(
        client.frame(),
        Frame::Reply {
            to: 2,
            payload: ReplyPayload::Ok
        }
    );
    client.send(
        3,
        Request::AwaitIdle {
            after_input: None,
            timeout_us: 10_000,
        },
    );
    let Forwarded::AwaitIdle { reply, .. } = rig.forwarded() else {
        panic!("the wait is forwarded");
    };
    let inbox = rig.plane.inbox();
    let other = thread::spawn(move || {
        for utterance in 100..200 {
            inbox.post(speech_ended(utterance)).expect("posted");
        }
    });
    for utterance in 0..100 {
        rig.post(speech_ended(utterance));
    }
    rig.post(speech_ended(1000));
    other.join().expect("the other thread posts");
    reply.answer(Answer::Reply(ReplyPayload::Idle));
    let mut ours = Vec::new();
    let mut theirs = Vec::new();
    loop {
        match client.frame() {
            Frame::SpeechEnded { utterance, .. } if utterance.0 >= 100 && utterance.0 < 200 => {
                theirs.push(utterance.0);
            }
            Frame::SpeechEnded { utterance, .. } => ours.push(utterance.0),
            Frame::Reply {
                to: 3,
                payload: ReplyPayload::Idle,
            } => break,
            other @ (Frame::Reply { .. }
            | Frame::Error { .. }
            | Frame::JobStarted { .. }
            | Frame::SpeechQueued { .. }
            | Frame::SpeechStarted { .. }
            | Frame::OutpostEnded { .. }
            | Frame::Sound { .. }
            | Frame::SpeechPaused { .. }) => panic!("unexpected {other:?}"),
        }
    }
    let mut expected: Vec<u64> = (0..100).collect();
    expected.push(1000);
    assert_eq!(
        ours, expected,
        "this thread's frames, all, in order, before its answer"
    );
    // The other thread posted all of its frames before this one answered.
    let expected: Vec<u64> = (100..200).collect();
    assert_eq!(
        theirs, expected,
        "the other thread's frames, all, in its order, before the answer"
    );
}

/// A subscriber that reads nothing is dropped once its queue is full, and
/// the others go on.
#[test]
fn a_subscriber_that_reads_nothing_is_dropped_and_the_others_go_on() {
    let rig = Rig::new();
    let mut stalled = rig.client();
    stalled.send(2, Request::SubscribeSpeech);
    let mut reading = rig.client();
    reading.send(2, Request::SubscribeSpeech);
    assert_eq!(
        reading.frame(),
        Frame::Reply {
            to: 2,
            payload: ReplyPayload::Ok
        }
    );
    // Large frames, so the pipe's own buffer holds few of them.
    let text = "x".repeat(8 * 1024);
    let frames = OUTBOUND_QUEUE_DEPTH + 40;
    let mut taken = 0;
    for index in 0..frames {
        rig.post(speech(index as u64, &text));
        // The reader keeps up, and reads every frame, in order.
        if index % 8 == 7 {
            while taken <= index {
                read_speech(&mut reading, taken);
                taken += 1;
            }
        }
    }
    while taken < frames {
        read_speech(&mut reading, taken);
        taken += 1;
    }
    // The stalled one was dropped: it reads its reply, then the frames
    // from the first, in order, and its connection ends before the last.
    let mut lines = Vec::new();
    loop {
        let mut line = String::new();
        match stalled.reader.read_line(&mut line) {
            Ok(0) => break,
            Err(error) if error.kind() == std::io::ErrorKind::BrokenPipe => break,
            Err(error) => panic!("reading the stalled connection: {error}"),
            Ok(_) => lines.push(line),
        }
    }
    let mut lines = lines
        .iter()
        .map(|line| serde_json::from_str::<Frame>(line).expect("each line a frame"));
    assert_eq!(
        lines.next(),
        Some(Frame::Reply {
            to: 2,
            payload: ReplyPayload::Ok
        })
    );
    let utterances: Vec<u64> = lines
        .map(|frame| {
            let Frame::SpeechQueued { utterance, .. } = frame else {
                panic!("speech, not {frame:?}");
            };
            utterance.0
        })
        .collect();
    let expected: Vec<u64> = (0..utterances.len() as u64).collect();
    assert_eq!(utterances, expected);
    assert!(
        utterances.len() < frames,
        "the stalled subscriber was dropped, after {} frames",
        utterances.len()
    );
}

/// Reads speech frame `index` from `client`.
fn read_speech(client: &mut Client, index: usize) {
    let Frame::SpeechQueued { utterance, .. } = client.frame() else {
        panic!("speech");
    };
    assert_eq!(utterance.0, index as u64);
}

/// `finish` writes every frame posted before it, queued behind a client
/// that has not read them yet, and then the connection ends; nothing
/// posted once it has finished is written.
#[test]
fn finish_writes_what_was_posted_before_it_and_nothing_after() {
    let rig = Rig::new();
    let mut client = rig.client();
    client.send(2, Request::SubscribeSpeech);
    let text = "x".repeat(64 * 1024);
    let frames: Vec<Broadcast> = (0..20).map(|index| speech(index, &text)).collect();
    for frame in &frames {
        rig.post(frame.clone());
    }
    let inbox = rig.plane.inbox();
    let finishing = thread::spawn(move || rig.plane.finish(BOUND));
    assert_eq!(
        client.frame(),
        Frame::Reply {
            to: 2,
            payload: ReplyPayload::Ok
        }
    );
    for frame in frames {
        assert_eq!(client.frame(), *frame.frame());
    }
    client.end();
    assert_eq!(finishing.join().expect("finished"), Finished::Done);
    assert_eq!(inbox.post(speech_ended(1)), Err(PlaneGone));
}

/// `finish` returns at its bound for a client that reads nothing.
#[test]
fn finish_returns_at_its_bound_for_a_client_that_reads_nothing() {
    let rig = Rig::new();
    let mut client = rig.client();
    client.send(2, Request::SubscribeSpeech);
    let text = "x".repeat(64 * 1024);
    for index in 0..8 {
        rig.post(speech(index, &text));
    }
    let started = std::time::Instant::now();
    assert_eq!(
        rig.plane.finish(Duration::from_millis(300)),
        Finished::TimedOut
    );
    let waited = started.elapsed();
    assert!(
        waited >= Duration::from_millis(300) && waited < BOUND,
        "it waited its bound, {waited:?}"
    );
    drop(client);
}

/// A second plane on a pipe one already holds fails to start.
#[test]
fn a_held_pipe_fails_the_start() {
    let rig = Rig::new();
    let error = ControlPlane::start_on(&rig.name, Keyboard::Hooked, Box::new(|_| {}))
        .expect_err("the pipe is held");
    assert_eq!(error.kind(), io::ErrorKind::PermissionDenied, "{error}");
}

/// A dropped plane's thread has ended and its pipe is released: a client
/// connected to it reads its end, and a new plane starts on its name.
#[test]
fn a_dropped_plane_ends_and_releases_its_pipe() {
    let Rig {
        name,
        plane,
        forwarded,
    } = Rig::new();
    let mut client = Client::open(&name);
    drop(plane);
    match forwarded.recv_timeout(BOUND) {
        Err(RecvTimeoutError::Disconnected) => {}
        other => panic!("the plane's thread has ended, but {other:?}"),
    }
    let again = ControlPlane::start_on(&name, Keyboard::Hooked, Box::new(|_| {}));
    assert!(again.is_ok(), "the pipe is released: {:?}", again.err());
    client.end();
}

/// Clients that connect at once all connect: each that finds every
/// instance busy waits for the plane's next one, rather than failing with
/// "All pipe instances are busy".
#[test]
fn clients_connecting_at_once_all_connect() {
    let rig = Rig::new();
    let start = std::sync::Arc::new(std::sync::Barrier::new(8));
    let clients: Vec<_> = (0..8)
        .map(|_| {
            let (name, start) = (rig.name.clone(), std::sync::Arc::clone(&start));
            std::thread::spawn(move || {
                start.wait();
                crate::client::Client::connect_pipe_named(&name).map(drop)
            })
        })
        .collect();
    for client in clients {
        client
            .join()
            .expect("the client's thread")
            .expect("the client connects");
    }
}
