//! The requests that read what a process, a window or a control is.

use std::io;
use std::time::Duration;

use super::connection::Connection;
use super::error_frame;
use crate::protocol::{Frame, ReplyPayload, Request};
use crate::{evidence, keys, session};

/// Answers the requests that read state a test fixes its expectations
/// from or a step ends on, independently of the screen reader under test, such
/// as a lock key's state, whether NVDA runs, and where the caret is.
pub(super) fn state_request(connection: &mut Connection, id: u64, request: Request) -> Frame {
    match request {
        Request::KeyToggled { key } => match keys::toggled(&key) {
            Ok(on) => Frame::Reply {
                to: id,
                payload: ReplyPayload::KeyToggled { on },
            },
            Err(error) => error_frame(id, &error),
        },
        Request::ReadCounter => Frame::Reply {
            to: id,
            payload: ReplyPayload::Counter {
                count: verbatim_process::clock::counter(),
            },
        },
        Request::NvdaRunning => Frame::Reply {
            to: id,
            payload: ReplyPayload::NvdaRunning {
                running: session::nvda_running(),
            },
        },
        Request::WaitForLastShownLine { line, timeout_us } => {
            let shown = connection.follower().and_then(|follower| {
                let timeout = Duration::from_micros(timeout_us);
                evidence::wait_for_last_shown_line(follower, &line, timeout)
            });
            evidence_reply(
                id,
                shown.map(|(met, last, element)| ReplyPayload::LastShownLine {
                    met,
                    last,
                    element,
                }),
            )
        }
        Request::CaretOffset { want, timeout_us } => {
            let offset = connection.follower().and_then(|follower| {
                evidence::caret_offset(follower, want, Duration::from_micros(timeout_us))
            });
            evidence_reply(
                id,
                offset.map(|(offset, element)| ReplyPayload::CaretOffset { offset, element }),
            )
        }
        Request::FocusNamed { name, timeout_us } => {
            let still = connection.still.clone();
            let name = connection.follower().and_then(|follower| {
                evidence::focus_named(follower, &name, &still, Duration::from_micros(timeout_us))
            });
            evidence_reply(
                id,
                name.map(|(name, element)| ReplyPayload::FocusNamed { name, element }),
            )
        }
        other @ (Request::Hello { .. }
        | Request::LaunchProcess { .. }
        | Request::LaunchVerbatim { .. }
        | Request::KillProcess { .. }
        | Request::CrashProcess { .. }
        | Request::SuspendProcess { .. }
        | Request::ResumeProcess { .. }
        | Request::EndLaunched { .. }
        | Request::EndLaunch { .. }
        | Request::EndLaunchedProcess { .. }
        | Request::ChildProcesses { .. }
        | Request::SetForeground { .. }
        | Request::WaitForWindow { .. }
        | Request::MinimizeAll { .. }
        | Request::WaitForJobProcess { .. }
        | Request::CloseEmptyUntitledTabs { .. }
        | Request::JobExits { .. }
        | Request::WaitForJobEmpty { .. }
        | Request::TakeForeignTerminalWindows
        | Request::WaitForExit { .. }
        | Request::WaitForFile { .. }
        | Request::WaitForOtherContents { .. }
        | Request::CreateEvent { .. }
        | Request::WaitForEvent { .. }
        | Request::ForegroundInfo
        | Request::WaitChains { .. }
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
        | Request::RepeatKey { .. }
        | Request::OpenControlTunnel) => Frame::Error {
            to: id,
            message: format!("not a state request: {other:?}"),
        },
    }
}

/// Answers a scenario step's evidence.
pub(super) fn evidence_reply(id: u64, evidence: io::Result<ReplyPayload>) -> Frame {
    match evidence {
        Ok(payload) => Frame::Reply { to: id, payload },
        Err(error) => error_frame(id, &error),
    }
}

/// Answers [`Request::ListFiles`] or [`Request::ListFolders`] with the names
/// listed, or the error listing them.
pub(super) fn list_reply(id: u64, names: io::Result<Vec<String>>) -> Frame {
    match names {
        Ok(names) => Frame::Reply {
            to: id,
            payload: ReplyPayload::FileNames { names },
        },
        Err(error) => error_frame(id, &error),
    }
}
