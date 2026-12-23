//! Every request and answer crosses the wire unchanged.

use verbatim_control::protocol::{read_message, write_message};

use super::*;

#[test]
fn requests_and_frames_round_trip() {
    let request = RequestEnvelope {
        id: 7,
        request: Request::LaunchProcess {
            command: "notepad.exe".to_owned(),
            args: vec![],
            working_dir: None,
            env: vec![("VERBATIM_TEST_AUDIO".to_owned(), "null".to_owned())],
            stderr_to: Some(r"C:\Verbatim\stderr-e2e.log".to_owned()),
            console_title: Some("A console".to_owned()),
            minimized: true,
            withhold_foreground: false,
            stdin_piped: true,
        },
    };
    let frame = Frame::Reply {
        to: 7,
        payload: ReplyPayload::Launched {
            pid: 4242,
            foreground_allowed: true,
            ignored: vec![29864, 31000],
        },
    };

    let launch_verbatim = RequestEnvelope {
        id: 8,
        request: Request::LaunchVerbatim {
            command: r"C:\Verbatim\verbatim.exe".to_owned(),
            args: vec!["--record".to_owned(), r"C:\Verbatim\recording".to_owned()],
            working_dir: Some(r"C:\Verbatim".to_owned()),
            env: vec![("RUST_LOG".to_owned(), "info".to_owned())],
            stderr_to: Some(r"C:\Verbatim\stderr-e2e.log".to_owned()),
        },
    };
    let nvda_running = RequestEnvelope {
        id: 9,
        request: Request::NvdaRunning,
    };
    let nvda_answer = Frame::Reply {
        to: 9,
        payload: ReplyPayload::NvdaRunning { running: true },
    };

    let mut buffer = Vec::new();
    for request in [&request, &launch_verbatim, &nvda_running] {
        write_message(&mut buffer, request).expect("writes");
    }
    for frame in [&frame, &nvda_answer] {
        write_message(&mut buffer, frame).expect("writes");
    }

    let mut reader = buffer.as_slice();
    for request in [&request, &launch_verbatim, &nvda_running] {
        let read_request: RequestEnvelope = read_message(&mut reader)
            .expect("reads")
            .expect("not end of stream");
        assert_eq!(&read_request, request);
    }
    for frame in [&frame, &nvda_answer] {
        let read_frame: Frame = read_message(&mut reader)
            .expect("reads")
            .expect("not end of stream");
        assert_eq!(&read_frame, frame);
    }
}

/// A `LaunchProcess` request written by an older client that predates
/// `stderr_to` — the field must be optional on the wire so such a
/// client stays compatible with a newer agent.
#[test]
fn launch_process_without_stderr_to_deserializes_as_none() {
    let json = r#"{"id":1,"request":{"LaunchProcess":{"command":"notepad.exe","args":[],"working_dir":null,"env":[]}}}"#;
    let mut buffer = json.as_bytes().to_vec();
    buffer.push(b'\n');
    let mut reader = buffer.as_slice();
    let envelope: RequestEnvelope = read_message(&mut reader)
        .expect("reads")
        .expect("not end of stream");
    match envelope.request {
        Request::LaunchProcess { stderr_to, .. } => {
            assert_eq!(stderr_to, None);
        }
        other @ (Request::Hello { .. }
        | Request::WriteStdin { .. }
        | Request::KillProcess { .. }
        | Request::CrashProcess { .. }
        | Request::SuspendProcess { .. }
        | Request::EndLaunched { .. }
        | Request::EndLaunch { .. }
        | Request::EndLaunchedProcess { .. }
        | Request::ChildProcesses { .. }
        | Request::SetForeground { .. }
        | Request::WaitForUiaAnswer { .. }
        | Request::WaitForWindow { .. }
        | Request::MinimizeAll { .. }
        | Request::FocusedElement
        | Request::FocusByAutomationId { .. }
        | Request::ControlledItems { .. }
        | Request::NameByAutomationId { .. }
        | Request::KeyToggled { .. }
        | Request::ScreenReaderFlag
        | Request::NvdaRunning
        | Request::LaunchVerbatim { .. }
        | Request::LocalClock { .. }
        | Request::ReadCounter
        | Request::WaitForJobProcess { .. }
        | Request::EditCharacterPosition { .. }
        | Request::UiaCharacterPosition { .. }
        | Request::SwitcherItems { .. }
        | Request::WaitForLastShownLine { .. }
        | Request::CaretOffset { .. }
        | Request::FocusNamed { .. }
        | Request::CloseEmptyUntitledTabs { .. }
        | Request::JobExits { .. }
        | Request::WaitForJobEmpty { .. }
        | Request::TakeForeignTerminalWindows
        | Request::WaitForExit { .. }
        | Request::WaitForFile { .. }
        | Request::CreateEvent { .. }
        | Request::WaitForEvent { .. }
        | Request::ForegroundInfo
        | Request::WaitChains { .. }
        | Request::CloseWindows { .. }
        | Request::CloseProcessWindows { .. }
        | Request::ProcessDiagnostics { .. }
        | Request::RunnerLoad { .. }
        | Request::CloseWindow { .. }
        | Request::RecordWindows
        | Request::WaitForNewWindowsGone { .. }
        | Request::CloseAbandonedWindows { .. }
        | Request::WriteFile { .. }
        | Request::AppendFile { .. }
        | Request::DeleteFile { .. }
        | Request::DeleteFolder { .. }
        | Request::SessionInfo
        | Request::ReadFile { .. }
        | Request::ReadFileChunk { .. }
        | Request::ListFiles { .. }
        | Request::ListFolders { .. }
        | Request::SendKeys { .. }
        | Request::PressKey { .. }
        | Request::ReleaseKey { .. }
        | Request::TypeText { .. }
        | Request::SendKeysPaced { .. }
        | Request::RepeatKey { .. }
        | Request::TypeTextPaced { .. }
        | Request::OpenControlTunnel) => panic!("expected LaunchProcess, got {other:?}"),
    }
}

#[test]
fn kill_and_status_and_session_info_round_trip() {
    let messages = [
        Frame::Reply {
            to: 1,
            payload: ReplyPayload::Killed(KillOutcome::AlreadyExited),
        },
        Frame::Reply {
            to: 2,
            payload: ReplyPayload::ProcessStatus(ProcessState::Exited { exit_code: Some(0) }),
        },
        Frame::Reply {
            to: 3,
            payload: ReplyPayload::SessionInfo(SessionInfo {
                session_id: 1,
                interactive_window_station: true,
                input_desktop_name: Some("Default".to_owned()),
            }),
        },
    ];

    let mut buffer = Vec::new();
    for message in &messages {
        write_message(&mut buffer, message).expect("writes");
    }
    let mut reader = buffer.as_slice();
    for expected in &messages {
        let read: Frame = read_message(&mut reader)
            .expect("reads")
            .expect("not end of stream");
        assert_eq!(&read, expected);
    }
}

#[test]
fn type_text_round_trips() {
    let request = RequestEnvelope {
        id: 11,
        request: Request::TypeText {
            text: "echo hello".to_owned(),
        },
    };
    let frame = Frame::Reply {
        to: 11,
        payload: ReplyPayload::TextTyped { input: 4 },
    };

    let mut buffer = Vec::new();
    write_message(&mut buffer, &request).expect("writes");
    write_message(&mut buffer, &frame).expect("writes");

    let mut reader = buffer.as_slice();
    let read_request: RequestEnvelope = read_message(&mut reader)
        .expect("reads")
        .expect("not end of stream");
    let read_frame: Frame = read_message(&mut reader)
        .expect("reads")
        .expect("not end of stream");
    assert_eq!(read_request, request);
    assert_eq!(read_frame, frame);
}

#[test]
fn the_paced_input_requests_round_trip() {
    let requests = [
        RequestEnvelope {
            id: 12,
            request: Request::SendKeysPaced {
                keys: vec!["backspace".to_owned(), "shift+tab".to_owned()],
                interval_us: 33_000,
            },
        },
        RequestEnvelope {
            id: 13,
            request: Request::TypeTextPaced {
                text: "echo hello".to_owned(),
                interval_us: 150_000,
            },
        },
    ];

    let mut buffer = Vec::new();
    for request in &requests {
        write_message(&mut buffer, request).expect("writes");
    }

    let mut reader = buffer.as_slice();
    for expected in &requests {
        let read: RequestEnvelope = read_message(&mut reader)
            .expect("reads")
            .expect("not end of stream");
        assert_eq!(&read, expected);
    }
}

#[test]
fn the_scenario_window_checks_round_trip() {
    let left = WindowInfo {
        window: 0x0004_0a2e,
        pid: 5120,
        title: "e2e-stage".to_owned(),
        class: "CabinetWClass".to_owned(),
        image: "explorer.exe".to_owned(),
        cloaked: false,
        minimized: false,
        hung: false,
        no_activate: false,
        hidden: false,
        root_owner: 0x0004_0a2e,
    };
    let messages = [
        Frame::Reply {
            to: 1,
            payload: ReplyPayload::WindowsRecorded { count: 312 },
        },
        Frame::Reply {
            to: 2,
            payload: ReplyPayload::NewWindows {
                remaining: vec![left.clone()],
            },
        },
        Frame::Reply {
            to: 3,
            payload: ReplyPayload::AbandonedWindows {
                found: vec![left],
                remaining: Vec::new(),
            },
        },
    ];
    let requests = [
        RequestEnvelope {
            id: 1,
            request: Request::RecordWindows,
        },
        RequestEnvelope {
            id: 2,
            request: Request::WaitForNewWindowsGone {
                timeout_us: 15_000_000,
            },
        },
        RequestEnvelope {
            id: 3,
            request: Request::CloseAbandonedWindows {
                timeout_us: 15_000_000,
            },
        },
    ];

    let mut buffer = Vec::new();
    for (request, frame) in requests.iter().zip(&messages) {
        write_message(&mut buffer, request).expect("writes");
        write_message(&mut buffer, frame).expect("writes");
    }
    let mut reader = buffer.as_slice();
    for (request, frame) in requests.iter().zip(&messages) {
        let read_request: RequestEnvelope = read_message(&mut reader)
            .expect("reads")
            .expect("not end of stream");
        let read_frame: Frame = read_message(&mut reader)
            .expect("reads")
            .expect("not end of stream");
        assert_eq!(&read_request, request);
        assert_eq!(&read_frame, frame);
    }
}

#[test]
fn a_wait_chain_request_round_trips() {
    let request = RequestEnvelope {
        id: 14,
        request: Request::WaitChains {
            windows: vec![0x0004_0a2e],
            pids: vec![14224],
        },
    };
    let frame = Frame::Reply {
        to: 14,
        payload: ReplyPayload::WaitChains {
            chains: vec![
                WaitChain {
                    window: Some(0x0004_0a2e),
                    pid: 14224,
                    thread: 5016,
                    nodes: vec![
                        WaitNode {
                            kind: WaitNodeKind::Thread,
                            status: WaitNodeStatus::Blocked,
                            thread: Some(WaitThread {
                                pid: 9120,
                                thread: 5016,
                                image: "conhost.exe".to_owned(),
                            }),
                        },
                        WaitNode {
                            kind: WaitNodeKind::SendMessage,
                            status: WaitNodeStatus::Blocked,
                            thread: None,
                        },
                        WaitNode {
                            kind: WaitNodeKind::Other(42),
                            status: WaitNodeStatus::Other(17),
                            thread: None,
                        },
                    ],
                    cycle: true,
                    error: None,
                },
                WaitChain {
                    window: None,
                    pid: 14224,
                    thread: 7000,
                    nodes: Vec::new(),
                    cycle: false,
                    error: Some("Access is denied.".to_owned()),
                },
            ],
        },
    };

    let mut buffer = Vec::new();
    write_message(&mut buffer, &request).expect("writes");
    write_message(&mut buffer, &frame).expect("writes");

    let mut reader = buffer.as_slice();
    let read_request: RequestEnvelope = read_message(&mut reader)
        .expect("reads")
        .expect("not end of stream");
    let read_frame: Frame = read_message(&mut reader)
        .expect("reads")
        .expect("not end of stream");
    assert_eq!(read_request, request);
    assert_eq!(read_frame, frame);
}

#[test]
fn a_process_diagnostics_request_round_trips() {
    let request = RequestEnvelope {
        id: 15,
        request: Request::ProcessDiagnostics {
            pid: 14224,
            dump_path: r"C:\stage\launched-14224.dmp".to_owned(),
            timeout_us: 60_000_000,
        },
    };
    let frame = Frame::Reply {
        to: 15,
        payload: ReplyPayload::ProcessDiagnostics(ProcessDiagnostics {
            state: ProcessState::Running,
            user_us: Some(31_250_000),
            kernel_us: None,
            modules: vec![
                r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe".to_owned(),
                r"C:\Windows\assembly\NativeImages_v4.0.30319_64\System.Windows.Forms\0f8d\System.Windows.Forms.ni.dll".to_owned(),
            ],
            modules_error: None,
            dump_error: Some("Access is denied.".to_owned()),
            elapsed_us: 12_480_000,
        }),
    };

    let mut buffer = Vec::new();
    write_message(&mut buffer, &request).expect("writes");
    write_message(&mut buffer, &frame).expect("writes");

    let mut reader = buffer.as_slice();
    let read_request: RequestEnvelope = read_message(&mut reader)
        .expect("reads")
        .expect("not end of stream");
    let read_frame: Frame = read_message(&mut reader)
        .expect("reads")
        .expect("not end of stream");
    assert_eq!(read_request, request);
    assert_eq!(read_frame, frame);
}

/// A load request and its answer, one part read and two not, round
/// trip.
#[test]
fn a_runner_load_request_round_trips() {
    let request = RequestEnvelope {
        id: 16,
        request: Request::RunnerLoad {
            interval_us: 1_000_000,
            timeout_us: 5_000_000,
        },
    };
    let dwm = ProcessLoad {
        name: "dwm.exe".to_owned(),
        pid: 1180,
        processor_tenths: 123,
        processor_us: 48_200_000,
        working_set_kb: 91_340,
        threads: 22,
    };
    let frame = Frame::Reply {
        to: 16,
        payload: ReplyPayload::RunnerLoad(RunnerLoad {
            memory: Err("memory was not read within 5s".to_owned()),
            processor: Ok(ProcessorLoad {
                interval_us: 1_003_000,
                busy_tenths: 974,
                processes: 141,
                top: vec![dwm.clone()],
                dwm: vec![dwm],
            }),
            disk: Err("PdhAddEnglishCounterW failed: 0xC0000BB8".to_owned()),
            services: Ok(vec![RunningService {
                name: "wuauserv".to_owned(),
                pid: 4496,
            }]),
            elapsed_us: 5_002_000,
        }),
    };

    let mut buffer = Vec::new();
    write_message(&mut buffer, &request).expect("writes");
    write_message(&mut buffer, &frame).expect("writes");

    let mut reader = buffer.as_slice();
    let read_request: RequestEnvelope = read_message(&mut reader)
        .expect("reads")
        .expect("not end of stream");
    let read_frame: Frame = read_message(&mut reader)
        .expect("reads")
        .expect("not end of stream");
    assert_eq!(read_request, request);
    assert_eq!(read_frame, frame);
}

#[test]
fn a_window_wait_round_trips() {
    let request = RequestEnvelope {
        id: 9,
        request: Request::WaitForWindow {
            condition: WindowCondition::Foreground {
                title_contains: "verbatim-e2e-notes".to_owned(),
                unsaved: Some(false),
            },
            timeout_us: 15_000_000,
        },
    };
    let frame = Frame::Reply {
        to: 9,
        payload: ReplyPayload::WindowState {
            met: true,
            desktop: ForegroundInfo {
                foreground: None,
                windows: Vec::new(),
            },
        },
    };

    let mut buffer = Vec::new();
    write_message(&mut buffer, &request).expect("writes");
    write_message(&mut buffer, &frame).expect("writes");

    let mut reader = buffer.as_slice();
    let read_request: RequestEnvelope = read_message(&mut reader)
        .expect("reads")
        .expect("not end of stream");
    let read_frame: Frame = read_message(&mut reader)
        .expect("reads")
        .expect("not end of stream");
    assert_eq!(read_request, request);
    assert_eq!(read_frame, frame);
}

/// Every length of time on the wire is in microseconds, named `_us`, and
/// a failure message shows one in milliseconds to a tenth.
#[test]
fn lengths_of_time_are_sent_in_microseconds() {
    let diagnostics = serde_json::to_string(&ProcessDiagnostics {
        state: ProcessState::Running,
        user_us: Some(31_250_125),
        kernel_us: Some(1_500),
        modules: Vec::new(),
        modules_error: None,
        dump_error: None,
        elapsed_us: 12_480_250,
    })
    .expect("serializes");
    for field in [
        r#""user_us":31250125"#,
        r#""kernel_us":1500"#,
        r#""elapsed_us":12480250"#,
    ] {
        assert!(diagnostics.contains(field), "{field} in {diagnostics}");
    }
    let process = ProcessLoad {
        name: "dwm.exe".to_owned(),
        pid: 1180,
        processor_tenths: 123,
        processor_us: 48_200_350,
        working_set_kb: 91_340,
        threads: 22,
    };
    let load = serde_json::to_string(&RunnerLoad {
        memory: Err("not read".to_owned()),
        processor: Ok(ProcessorLoad {
            interval_us: 1_003_250,
            busy_tenths: 974,
            processes: 141,
            top: vec![process.clone()],
            dwm: vec![process],
        }),
        disk: Err("not read".to_owned()),
        services: Ok(Vec::new()),
        elapsed_us: 5_002_125,
    })
    .expect("serializes");
    for field in [
        r#""processor_us":48200350"#,
        r#""interval_us":1003250"#,
        r#""elapsed_us":5002125"#,
    ] {
        assert!(load.contains(field), "{field} in {load}");
    }
    let repeat = serde_json::to_string(&Request::RepeatKey {
        key: "downArrow".to_owned(),
        delay_us: 500_000,
        interval_us: 33_000,
        repeats: 3,
    })
    .expect("serializes");
    for field in [r#""delay_us":500000"#, r#""interval_us":33000"#] {
        assert!(repeat.contains(field), "{field} in {repeat}");
    }
    assert_eq!(
        ForegroundOutcome::NotInFront {
            limit_us: 5_000_050
        }
        .describe(),
        "SetForegroundWindow accepted it, but it was not in front within 5000.1 ms"
    );
}
