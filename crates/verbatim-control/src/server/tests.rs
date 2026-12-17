//! The server's sessions, over real pipes and without one.

use std::time::Duration;

use verbatim_model::NodeId;

use super::*;
use crate::protocol::{PROTOCOL_VERSION, ReplyPayload, Request, RequestEnvelope, read_message};

/// Handlers with fixed, predictable answers for dispatch tests.
fn test_handlers() -> ServerHandlers {
    ServerHandlers {
        status: Box::new(|| StatusInfo {
            pid: Pid::of::<4242>(),
            version: "test".to_owned(),
            active_synth: None,
            outposts: Vec::new(),
            ready: true,
        }),
        open_menu: Box::new(|| Err("the GUI is not up".to_owned())),
        latency: Box::new(|_last_n| Vec::new()),
        dump_tree: Box::new(|_| Err("dump_tree not exercised by this test".to_owned())),
        dump_recorder: Box::new(|| Err("dump_recorder not exercised by this test".to_owned())),
        quit: Box::new(|| {}),
        await_idle: Box::new(|_, _| Ok(())),
        dump_focus: Box::new(|| Err("dump_focus not exercised by this test".to_owned())),
    }
}

/// Reads the next frame with a generous timeout, so a stuck dispatch
/// fails the test instead of hanging the suite.
fn recv_frame(outbound_rx: &Receiver<Frame>) -> Frame {
    outbound_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("a frame within the timeout")
}

// Exercises `run_session` directly (no real pipe): the reader half of
// `std::io::pipe` stands in for the client-to-server direction, kept
// open across several requests so the session stays live while we
// interleave a direct broadcast against the registry it populated —
// exactly what `ControlServer::broadcast_event` does over a real
// connection.
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "a single connected session exercising several request kinds in sequence"
)]
fn session_dispatches_requests_and_delivers_a_broadcast_to_a_subscriber() {
    let (reader, mut writer) = io::pipe().expect("creates an in-process pipe pair");
    let registry: Registry = Arc::new(Mutex::new(HashMap::new()));
    let handlers = test_handlers();
    let (outbound_tx, outbound_rx) = bounded::<Frame>(OUTBOUND_QUEUE_DEPTH);

    let session_registry = Arc::clone(&registry);
    let session = thread::spawn(move || {
        run_session(
            io::BufReader::new(reader),
            1,
            &handlers,
            (&session_registry, &Arc::new(Mutex::new(None))),
            &outbound_tx,
        );
    });

    write_message(
        &mut writer,
        &RequestEnvelope {
            id: 1,
            request: Request::Hello {
                protocol_version: 0,
            },
        },
    )
    .expect("writes Hello");
    assert_eq!(
        recv_frame(&outbound_rx),
        Frame::Reply {
            to: 1,
            payload: ReplyPayload::Hello {
                protocol_version: 0
            },
        }
    );

    write_message(
        &mut writer,
        &RequestEnvelope {
            id: 2,
            request: Request::Status,
        },
    )
    .expect("writes Status");
    match recv_frame(&outbound_rx) {
        Frame::Reply {
            to: 2,
            payload: ReplyPayload::Status(status),
        } => assert_eq!(status.pid, Pid::of::<4242>()),
        other @ (Frame::Reply { .. }
        | Frame::Error { .. }
        | Frame::Event { .. }
        | Frame::Speech { .. }
        | Frame::SpeechStarted { .. }
        | Frame::SpeechEnded { .. }
        | Frame::OutpostEnded { .. }
        | Frame::Sound { .. }
        | Frame::SpeechPaused { .. }) => panic!("unexpected reply to Status: {other:?}"),
    }

    write_message(
        &mut writer,
        &RequestEnvelope {
            id: 3,
            request: Request::SubscribeEvents,
        },
    )
    .expect("writes SubscribeEvents");
    assert_eq!(
        recv_frame(&outbound_rx),
        Frame::Reply {
            to: 3,
            payload: ReplyPayload::Ok,
        }
    );
    assert!(any_subscribed(&registry, |entry| entry
        .events_subscribed
        .load(Ordering::Relaxed)));
    assert!(!any_subscribed(&registry, |entry| entry
        .speech_subscribed
        .load(Ordering::Relaxed)));

    // The session registered itself under connection id 1; broadcast
    // against the registry directly, the same call
    // `ControlServer::broadcast_event` makes.
    let trace_id: TraceId = "core-1:1".parse().expect("a trace id");
    {
        let registry = registry.lock().unwrap_or_else(PoisonError::into_inner);
        let entry = registry.get(&1).expect("connection is registered");
        assert!(entry.events_subscribed.load(Ordering::Relaxed));
        entry
            .outbound
            .try_send(Frame::Event {
                trace_id,
                source: Pid::of::<999>(),
                backend: Backend::Uia,
                window: None,
                event: NormalizedEvent::ValueChanged {
                    node_id: NodeId::new(1),
                    value: Some("hello".to_owned()),
                },
            })
            .expect("queues onto the connection's outbound channel");
    }
    match recv_frame(&outbound_rx) {
        Frame::Event { trace_id: got, .. } => assert_eq!(got, trace_id),
        other @ (Frame::Reply { .. }
        | Frame::Error { .. }
        | Frame::Speech { .. }
        | Frame::SpeechStarted { .. }
        | Frame::SpeechEnded { .. }
        | Frame::OutpostEnded { .. }
        | Frame::Sound { .. }
        | Frame::SpeechPaused { .. }) => panic!("unexpected frame: {other:?}"),
    }

    write_message(
        &mut writer,
        &RequestEnvelope {
            id: 4,
            request: Request::OpenMenu,
        },
    )
    .expect("writes OpenMenu");
    match recv_frame(&outbound_rx) {
        Frame::Error { to: 4, message } => assert_eq!(message, "the GUI is not up"),
        other @ (Frame::Reply { .. }
        | Frame::Error { .. }
        | Frame::Event { .. }
        | Frame::Speech { .. }
        | Frame::SpeechStarted { .. }
        | Frame::SpeechEnded { .. }
        | Frame::OutpostEnded { .. }
        | Frame::Sound { .. }
        | Frame::SpeechPaused { .. }) => {
            panic!("expected the handler's error for OpenMenu: {other:?}")
        }
    }

    drop(writer);
    session.join().expect("session thread does not panic");
    assert!(
        registry
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_empty(),
        "the connection entry is removed once the session ends"
    );
}

#[test]
fn first_request_must_be_hello() {
    let (reader, mut writer) = io::pipe().expect("creates an in-process pipe pair");
    let registry: Registry = Arc::new(Mutex::new(HashMap::new()));
    let handlers = test_handlers();
    let (outbound_tx, outbound_rx) = bounded::<Frame>(OUTBOUND_QUEUE_DEPTH);

    let session = thread::spawn(move || {
        run_session(
            io::BufReader::new(reader),
            1,
            &handlers,
            (&registry, &Arc::new(Mutex::new(None))),
            &outbound_tx,
        );
    });

    write_message(
        &mut writer,
        &RequestEnvelope {
            id: 1,
            request: Request::Status,
        },
    )
    .expect("writes Status");
    match recv_frame(&outbound_rx) {
        Frame::Error { to: 1, .. } => {}
        other @ (Frame::Reply { .. }
        | Frame::Error { .. }
        | Frame::Event { .. }
        | Frame::Speech { .. }
        | Frame::SpeechStarted { .. }
        | Frame::SpeechEnded { .. }
        | Frame::OutpostEnded { .. }
        | Frame::Sound { .. }
        | Frame::SpeechPaused { .. }) => {
            panic!("expected an error for a non-Hello first request: {other:?}")
        }
    }

    drop(writer);
    session.join().expect("session thread does not panic");
}

/// A pipe name of this test process's own, so tests running at once,
/// in this process or another, never contend for one pipe, nor with a
/// running Verbatim.
fn test_pipe_name(test: &str) -> String {
    format!(
        r"\\.\pipe\verbatim-control-test-{test}-{}",
        std::process::id()
    )
}

/// Connects to the server just started on `pipe_name`: the pipe exists
/// once `ControlServer::start_on` returns, so the first attempt must
/// succeed.
fn connect(pipe_name: &str) -> (std::fs::File, io::BufReader<std::fs::File>) {
    let client = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(pipe_name)
        .expect("connects to the test pipe");
    let reader = io::BufReader::new(client.try_clone().expect("duplicates the pipe handle"));
    (client, reader)
}

/// Sends request `id` and returns the next frame, which must be there.
fn ask(
    (client, reader): &mut (std::fs::File, io::BufReader<std::fs::File>),
    id: u64,
    request: Request,
) -> Frame {
    write_message(client, &RequestEnvelope { id, request }).expect("writes the request");
    read_message(reader).expect("reads").expect("not EOF")
}

/// With no subscriber, the history closes once it holds its limit,
/// so no utterance after it is copied for the control plane.
#[test]
fn the_startup_history_closes_once_full_with_no_subscriber() {
    let pipe_name = test_pipe_name("history-full");
    let server = ControlServer::start_on(&pipe_name, test_handlers()).expect("starts");
    for _ in 1..STARTUP_HISTORY_LIMIT {
        server.broadcast_speech_ended(UtteranceId(1), UtteranceEnding::Completed);
    }
    assert!(server.has_speech_subscribers());
    server.broadcast_speech_ended(UtteranceId(1), UtteranceEnding::Completed);
    assert!(!server.has_speech_subscribers());
}

// Exercises the real named-pipe transport end to end.
#[test]
fn integration_hello_status_subscribe_and_broadcast_over_a_real_pipe() {
    let pipe_name = test_pipe_name("ws-e");
    let server = ControlServer::start_on(&pipe_name, test_handlers()).expect("starts");
    let mut connection = connect(&pipe_name);

    assert_eq!(
        ask(
            &mut connection,
            1,
            Request::Hello {
                protocol_version: PROTOCOL_VERSION,
            },
        ),
        Frame::Reply {
            to: 1,
            payload: ReplyPayload::Hello {
                protocol_version: PROTOCOL_VERSION,
            },
        }
    );
    assert_eq!(
        ask(&mut connection, 2, Request::Status),
        Frame::Reply {
            to: 2,
            payload: ReplyPayload::Status(StatusInfo {
                pid: Pid::of::<4242>(),
                version: "test".to_owned(),
                active_synth: None,
                outposts: Vec::new(),
                ready: true,
            }),
        }
    );
    assert_eq!(
        ask(&mut connection, 3, Request::SubscribeEvents),
        Frame::Reply {
            to: 3,
            payload: ReplyPayload::Ok,
        }
    );

    let trace_id: TraceId = "core-1:1".parse().expect("a trace id");
    let event = NormalizedEvent::ValueChanged {
        node_id: NodeId::new(1),
        value: Some("hi".to_owned()),
    };
    server.broadcast_event(
        trace_id,
        Pid::of::<999>(),
        Backend::Msaa,
        None,
        event.clone(),
    );
    let event_frame: Frame = read_message(&mut connection.1)
        .expect("reads")
        .expect("not EOF");
    assert_eq!(
        event_frame,
        Frame::Event {
            trace_id,
            source: Pid::of::<999>(),
            backend: Backend::Msaa,
            window: None,
            event,
        }
    );

    drop(connection);
    drop(server);
}

// A speech subscriber that stops reading must be disconnected, not left
// connected and silently missing frames: a test waiting for an
// utterance's ending would otherwise wait for a frame that was dropped.
#[test]
fn a_subscriber_that_falls_behind_is_disconnected_not_skipped() {
    const SENT: u64 = 20_000;
    let pipe_name = test_pipe_name("slow-subscriber");
    let server = ControlServer::start_on(&pipe_name, test_handlers()).expect("starts");
    let mut connection = connect(&pipe_name);
    assert_eq!(
        ask(
            &mut connection,
            1,
            Request::Hello {
                protocol_version: PROTOCOL_VERSION,
            },
        ),
        Frame::Reply {
            to: 1,
            payload: ReplyPayload::Hello {
                protocol_version: PROTOCOL_VERSION,
            },
        }
    );
    assert_eq!(
        ask(&mut connection, 2, Request::SubscribeSpeech),
        Frame::Reply {
            to: 2,
            payload: ReplyPayload::Ok,
        }
    );

    // Far more frames than the connection's queue and the pipe's buffer
    // hold, with nobody reading.
    for index in 0..SENT {
        server.broadcast_speech_ended(UtteranceId(index), UtteranceEnding::Completed);
    }

    // Reading now finds every frame in order, from the first, with none
    // skipped, until the connection ends: what the pipe still held when
    // the server disconnected it is gone with it, so the read fails as
    // a pipe with no server does.
    let mut received = 0;
    let ended = loop {
        match read_message::<_, Frame>(&mut connection.1) {
            Ok(Some(frame)) => {
                assert_eq!(
                    frame,
                    Frame::SpeechEnded {
                        utterance: UtteranceId(received),
                        ending: UtteranceEnding::Completed,
                    },
                    "frames arrive in order, none skipped"
                );
                received += 1;
            }
            ended => break ended,
        }
    };
    assert!(
        received < SENT,
        "the subscriber was cut off, after {received} frames"
    );
    let error = ended.expect_err("the connection ends by being cut off");
    assert_eq!(
        error.raw_os_error(),
        Some(i32::try_from(windows::Win32::Foundation::ERROR_PIPE_NOT_CONNECTED.0).expect("small")),
        "the server disconnected the pipe: {error}"
    );
    drop(server);
}

// Dropping the server while a client is connected ends the accept
// thread's pending connect (the drop returns only once that thread has
// been joined) and disconnects the client.
#[test]
fn dropping_the_server_with_a_client_connected_stops_it_and_disconnects_the_client() {
    let pipe_name = test_pipe_name("drop-connected");
    let server = ControlServer::start_on(&pipe_name, test_handlers()).expect("starts");
    let mut connection = connect(&pipe_name);
    assert_eq!(
        ask(
            &mut connection,
            1,
            Request::Hello {
                protocol_version: PROTOCOL_VERSION,
            },
        ),
        Frame::Reply {
            to: 1,
            payload: ReplyPayload::Hello {
                protocol_version: PROTOCOL_VERSION,
            },
        }
    );

    drop(server);

    let error = read_message::<_, Frame>(&mut connection.1)
        .expect_err("the connection ends when the server is dropped");
    assert_eq!(
        error.raw_os_error(),
        Some(i32::try_from(windows::Win32::Foundation::ERROR_PIPE_NOT_CONNECTED.0).expect("small")),
        "the server disconnected the pipe: {error}"
    );
}
