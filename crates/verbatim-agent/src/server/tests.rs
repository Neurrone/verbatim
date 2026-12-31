//! The server over a real connection.

use std::io::BufReader;
use std::net::{TcpListener, TcpStream};
use std::thread;

use base64::Engine as _;
use verbatim_control::client::{Client as ControlClient, ok_or_error};
use verbatim_control::plane::{Answer, ControlPlane, CoreStatus, Forwarded};
use verbatim_control::protocol::{
    Asked, Frame as ControlFrame, Read, ReplyPayload as ControlReplyPayload,
    Request as ControlRequest, read_message, write_message,
};
use verbatim_model::Pid;

use super::*;
use crate::process::test_child::{self, Role};
use crate::protocol::{Frame, KillOutcome, KillReach, ProcessState, RequestEnvelope};

/// Starts an agent listening on an ephemeral loopback port, pointed at
/// `pipe_name`, and returns its address. The accept loop runs on a
/// background thread for the life of the test process (there is no
/// shutdown hook, matching the other in-process server tests in this
/// workspace, which rely on process exit to reclaim the thread).
fn start_agent(pipe_name: &str) -> std::net::SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").expect("binds an ephemeral port");
    let addr = listener.local_addr().expect("has a local address");
    let pipe_name = pipe_name.to_owned();
    thread::spawn(move || serve(&listener, &pipe_name));
    addr
}

/// A minimal agent-protocol client for tests: writes a `RequestEnvelope`
/// and reads back one `Frame`, tracking correlation ids itself.
struct TestClient {
    stream: TcpStream,
    reader: BufReader<TcpStream>,
    next_id: u64,
}

impl TestClient {
    fn connect(addr: std::net::SocketAddr) -> Self {
        let stream = TcpStream::connect(addr).expect("connects to the agent");
        let reader = BufReader::new(stream.try_clone().expect("clones the stream"));
        Self {
            stream,
            reader,
            next_id: 1,
        }
    }

    fn request(&mut self, request: Request) -> Frame {
        let id = self.next_id;
        self.next_id += 1;
        write_message(&mut self.stream, &RequestEnvelope { id, request })
            .expect("writes a request");
        read_message(&mut self.reader)
            .expect("reads a reply")
            .expect("connection stays open")
    }

    /// Asserts that the agent closed the connection: the next read
    /// finds its end.
    fn assert_closed(&mut self) {
        let next: Option<Frame> = read_message(&mut self.reader).expect("reads to the end");
        assert_eq!(next, None, "the agent closes the connection");
    }

    fn hello(&mut self) {
        let frame = self.request(Request::Hello {
            protocol_version: AGENT_PROTOCOL_VERSION,
        });
        assert_eq!(frame, hello_reply());
    }
}

/// The agent's answer to a connection's first request, a Hello.
fn hello_reply() -> Frame {
    Frame::Reply {
        to: 1,
        payload: ReplyPayload::Hello {
            protocol_version: AGENT_PROTOCOL_VERSION,
        },
    }
}

#[test]
fn first_request_must_be_hello() {
    let addr = start_agent(r"\\.\pipe\verbatim-agent-test-unused-a");
    let mut client = TestClient::connect(addr);
    let frame = client.request(Request::SessionInfo);
    assert_eq!(
        frame,
        Frame::Error {
            to: 1,
            message: "first request on a connection must be Hello".to_owned(),
        }
    );
    client.assert_closed();
}

#[test]
fn malformed_request_gets_an_error_frame_before_the_close() {
    use std::io::Write as _;

    let addr = start_agent(r"\\.\pipe\verbatim-agent-test-unused-f");
    let mut client = TestClient::connect(addr);
    client.hello();

    client
        .stream
        .write_all(b"this is not json\n")
        .expect("writes the malformed line");
    let frame: Frame = read_message(&mut client.reader)
        .expect("reads a frame")
        .expect("an error frame arrives before the connection closes");
    match frame {
        Frame::Error { to, message } => {
            assert_eq!(to, 0, "an unparseable envelope has no id to correlate to");
            assert_eq!(
                message,
                "malformed request: expected ident at line 1 column 2"
            );
        }
        other @ Frame::Reply { .. } => panic!("expected an error frame, got {other:?}"),
    }
}

/// The machine's load is read over the wire, sampled over the
/// interval asked for.
#[test]
fn the_runner_s_load_is_read_over_the_wire() {
    let addr = start_agent(r"\\.\pipe\verbatim-agent-test-unused-load");
    let mut client = TestClient::connect(addr);
    client.hello();
    let frame = client.request(Request::RunnerLoad {
        interval_us: 200_000,
        timeout_us: 10_000_000,
    });
    let Frame::Reply {
        to: 2,
        payload: ReplyPayload::RunnerLoad(load),
    } = frame
    else {
        panic!("expected the load, got {frame:?}");
    };
    let processor = load.processor.expect("the processor use is read");
    assert!(processor.interval_us >= 200_000, "{processor:?}");
    load.memory.expect("the memory is read");
    load.disk.expect("the disks' queue is read");
}

#[test]
fn hello_version_mismatch_is_refused() {
    let addr = start_agent(r"\\.\pipe\verbatim-agent-test-unused-b");
    for offered in [AGENT_PROTOCOL_VERSION - 1, AGENT_PROTOCOL_VERSION + 1] {
        let mut client = TestClient::connect(addr);
        let frame = client.request(Request::Hello {
            protocol_version: offered,
        });
        assert_eq!(
            frame,
            Frame::Error {
                to: 1,
                message: format!(
                    "agent speaks protocol version {AGENT_PROTOCOL_VERSION}, \
                     client offered {offered}"
                ),
            }
        );
        client.assert_closed();
    }
}

#[test]
fn launch_kill_wait_lifecycle_over_the_wire() {
    let _launching = crate::process::LAUNCHING
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let addr = start_agent(r"\\.\pipe\verbatim-agent-test-unused-c");
    let mut client = TestClient::connect(addr);
    client.hello();

    let launch_reply = client.request(Request::LaunchProcess {
        command: "powershell".to_owned(),
        args: vec![
            "-NoProfile".to_owned(),
            "-Command".to_owned(),
            "Wait-Event".to_owned(),
        ],
        working_dir: None,
        env: vec![],
        stderr_to: None,
        console_title: None,
        minimized: false,
        withhold_foreground: false,
        stdin_piped: false,
    });
    let Frame::Reply {
        payload: ReplyPayload::Launched { pid, .. },
        ..
    } = launch_reply
    else {
        panic!("expected a Launched reply, got {launch_reply:?}");
    };

    let kill_reply = client.request(Request::KillProcess {
        pid,
        reach: KillReach::Job,
    });
    assert_eq!(
        kill_reply,
        Frame::Reply {
            to: 3,
            payload: ReplyPayload::Killed(KillOutcome::Terminated),
        }
    );

    let wait_reply = client.request(Request::WaitForExit {
        pid,
        timeout_us: 10_000_000,
    });
    assert_eq!(
        wait_reply,
        Frame::Reply {
            to: 4,
            payload: ReplyPayload::ProcessStatus(ProcessState::Exited { exit_code: Some(1) }),
        }
    );
}

/// A launch, as Verbatim's, of a child that writes the pids it is told to
/// ignore to `stderr` and exits.
fn launch_writing_pids(stderr: &std::path::Path) -> Request {
    let exe = test_child::exe();
    Request::LaunchVerbatim {
        command: exe.to_str().expect("a UTF-8 path").to_owned(),
        args: test_child::arguments(),
        working_dir: None,
        env: test_child::environment(Role::WritesIgnoredPids),
        stderr_to: Some(stderr.to_string_lossy().into_owned()),
    }
}

/// What the child of [`launch_writing_pids`] writes when told of `ignored`.
fn written_for(ignored: &[u32]) -> String {
    let pids: Vec<String> = ignored.iter().map(u32::to_string).collect();
    test_child::pids_written(Some(&pids.join(",")))
}

/// Verbatim is told of each process it is to ignore, and of none by a
/// variable that is set and empty, whatever terminals this machine has open.
#[test]
fn a_launch_names_the_processes_to_ignore_or_none() {
    let _launching = crate::process::LAUNCHING
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let folder = verbatim_test_temp::TempFolder::new("agent-launch-ignoring");
    for (name, pids) in [
        ("none", &[][..]),
        ("one", &[4_000][..]),
        ("two", &[4_000, 5_000][..]),
    ] {
        let stderr = folder.path().join(name);
        // The launch only keeps the handles, so any will do.
        let handle = || std::fs::File::open("NUL").expect("NUL opens").into();
        let held = pids.iter().map(|pid| (*pid, handle())).collect();
        let Request::LaunchVerbatim {
            command,
            args,
            env,
            stderr_to,
            ..
        } = launch_writing_pids(&stderr)
        else {
            panic!("a launch of Verbatim's");
        };
        let launched = launch_ignoring(&command, &args, None, env, stderr_to.as_deref(), held);
        let Ok(ReplyPayload::Launched { pid, ignored, .. }) = launched else {
            panic!("expected a Launched reply, got {launched:?}");
        };
        assert_eq!(ignored, pids);
        assert_eq!(
            process::wait_for_exit(pid, Duration::from_secs(10)).expect("waits"),
            ProcessState::Exited { exit_code: Some(0) }
        );
        let named = std::fs::read_to_string(&stderr).expect("the child's standard error");
        assert_eq!(
            test_child::pids_lines(&named),
            [written_for(pids)],
            "{name}"
        );
    }
}

/// A Verbatim launch is refused on a connection that recorded no windows,
/// and once it has, launches the program, telling it the pids it answers
/// as ignored.
#[test]
fn launch_verbatim_over_the_wire() {
    let _launching = crate::process::LAUNCHING
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let folder = verbatim_test_temp::TempFolder::new("agent-launch-verbatim");
    let stderr = folder.path().join("stderr.log");
    let addr = start_agent(r"\\.\pipe\verbatim-agent-test-unused-v");
    let mut client = TestClient::connect(addr);
    client.hello();
    let launch = || launch_writing_pids(&stderr);

    let refused = client.request(launch());
    let Frame::Error { to: 2, message } = &refused else {
        panic!("expected the launch refused, got {refused:?}");
    };
    assert!(
        message.starts_with("Verbatim was not launched:"),
        "{message}"
    );

    let recorded = client.request(Request::RecordWindows);
    assert!(
        matches!(
            recorded,
            Frame::Reply {
                payload: ReplyPayload::WindowsRecorded { .. },
                ..
            }
        ),
        "{recorded:?}"
    );
    let launched = client.request(launch());
    let Frame::Reply {
        to: 4,
        payload: ReplyPayload::Launched { pid, ignored, .. },
    } = launched
    else {
        panic!("expected a Launched reply, got {launched:?}");
    };
    let exited = client.request(Request::WaitForExit {
        pid,
        timeout_us: 10_000_000,
    });
    assert_eq!(
        exited,
        Frame::Reply {
            to: 5,
            payload: ReplyPayload::ProcessStatus(ProcessState::Exited { exit_code: Some(0) }),
        }
    );
    let named = std::fs::read_to_string(&stderr).expect("the child wrote its ignored pids");
    assert_eq!(test_child::pids_lines(&named), [written_for(&ignored)]);
}

#[test]
fn session_info_over_the_wire() {
    let addr = start_agent(r"\\.\pipe\verbatim-agent-test-unused-d");
    let mut client = TestClient::connect(addr);
    client.hello();
    let frame = client.request(Request::SessionInfo);
    // The agent runs in this process, so its session is this process's,
    // read here for the expected reply.
    assert_eq!(
        frame,
        Frame::Reply {
            to: 2,
            payload: ReplyPayload::SessionInfo(
                crate::session::current().expect("reads this process's session")
            ),
        }
    );
}

/// A line break is a named key, never typed text, so the request fails
/// before any key is sent, asked first or not; nothing reaches the desktop the test
/// runs on.
#[test]
fn type_text_refuses_text_it_cannot_type_over_the_wire() {
    let addr = start_agent(r"\\.\pipe\verbatim-agent-test-unused-h");
    let mut client = TestClient::connect(addr);
    client.hello();
    let text = "echo\n".to_owned();
    let can = client.request(Request::CanType { text: text.clone() });
    let typed = client.request(Request::TypeText { text });
    let message = "'\\n' is a control character; send named keys with SendKeys";
    for (to, frame) in [(2, can), (3, typed)] {
        let message = message.to_owned();
        assert_eq!(frame, Frame::Error { to, message });
    }
}

#[test]
fn read_file_over_the_wire() {
    let addr = start_agent(r"\\.\pipe\verbatim-agent-test-unused-e");
    let folder = verbatim_test_temp::TempFolder::new("agent-server");
    let path = folder.join("file.txt");
    std::fs::write(&path, b"over the wire").expect("writes the temp file");

    let mut client = TestClient::connect(addr);
    client.hello();
    let frame = client.request(Request::ReadFile {
        path: path.to_str().expect("utf8 path").to_owned(),
    });
    let Frame::Reply {
        payload: ReplyPayload::FileContents { data_base64 },
        ..
    } = frame
    else {
        panic!("expected a FileContents reply, got {frame:?}");
    };
    let decoded = base64::engine::general_purpose::STANDARD
        .decode(data_base64)
        .expect("valid base64");
    assert_eq!(decoded, b"over the wire");
}

/// End to end: an agent tunnels a real control-plane connection to a
/// `ControlPlane`. Exercises the full handoff — the agent
/// protocol's `Hello`/`OpenControlTunnel` on a raw `TcpStream`, then
/// the same stream handed to `verbatim_control::client::Client` to
/// complete the control protocol's own `Hello` and a `Status` request
/// answered in Core's place.
#[test]
fn tunnel_reaches_a_real_control_plane() {
    let pipe_name = r"\\.\pipe\verbatim-agent-test-tunnel";
    let control_plane = ControlPlane::start(
        pipe_name,
        verbatim_control::plane::Keyboard::Hooked,
        Box::new(|forwarded| {
            let Forwarded::Asked(Asked::Read(Read::Status(reply))) = forwarded else {
                panic!("only a status is asked for, not {forwarded:?}");
            };
            reply.answer(Answer::Status(CoreStatus {
                pid: Pid::of::<4242>(),
                version: "test".to_owned(),
                outposts: Vec::new(),
                ready: true,
            }));
        }),
        verbatim_recording::recorder::unrecorded(),
    )
    .expect("starts the control plane");

    let addr = start_agent(pipe_name);

    // Raw TcpStream first: complete the agent protocol's Hello and
    // OpenControlTunnel by hand, exactly as a real E2E client would,
    // since `verbatim_control::client::Client` speaks a different
    // protocol and must not be used for this half of the handshake.
    let mut stream = TcpStream::connect(addr).expect("connects to the agent");
    {
        let mut reader = BufReader::new(stream.try_clone().expect("clones the stream"));
        write_message(
            &mut stream,
            &RequestEnvelope {
                id: 1,
                request: Request::Hello {
                    protocol_version: AGENT_PROTOCOL_VERSION,
                },
            },
        )
        .expect("writes agent Hello");
        let hello: Frame = read_message(&mut reader).expect("reads").expect("not EOF");
        assert_eq!(hello, hello_reply());

        write_message(
            &mut stream,
            &RequestEnvelope {
                id: 2,
                request: Request::OpenControlTunnel,
            },
        )
        .expect("writes OpenControlTunnel");
        let tunnel_reply: Frame = read_message(&mut reader).expect("reads").expect("not EOF");
        assert_eq!(
            tunnel_reply,
            Frame::Reply {
                to: 2,
                payload: ReplyPayload::TunnelReady,
            }
        );
        // `reader`'s BufReader is dropped here having consumed exactly
        // the two reply lines; the underlying socket has no buffered
        // bytes left unread, so handing the bare `stream` to `Client`
        // next is safe.
    }

    let mut control_client =
        ControlClient::from_tcp_stream(stream).expect("completes the control Hello");
    let status_reply = ok_or_error(
        control_client
            .request(ControlRequest::Status)
            .expect("sends Status through the tunnel"),
    )
    .expect("not an error");
    match status_reply {
        ControlFrame::Reply {
            payload: ControlReplyPayload::Status(status),
            ..
        } => assert_eq!(status.pid, Pid::of::<4242>()),
        other @ (ControlFrame::Reply { .. }
        | ControlFrame::Error { .. }
        | ControlFrame::JobStarted { .. }
        | ControlFrame::SpeechQueued { .. }
        | ControlFrame::SpeechStarted { .. }
        | ControlFrame::SpeechEnded { .. }
        | ControlFrame::OutpostEnded { .. }
        | ControlFrame::Sound { .. }
        | ControlFrame::SpeechPaused { .. }) => {
            panic!("unexpected reply to Status: {other:?}")
        }
    }

    drop(control_client);
    drop(control_plane);
}
