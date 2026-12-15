//! The requests that read what a process, a window or a control is.

use std::io;
use std::time::Duration;

use super::error_frame;
use crate::protocol::{Frame, ReplyPayload, Request};
use crate::{clock, evidence, focus, keys};

/// Answers the requests that read state a test fixes its expectations
/// from, independently of the screen reader under test: the focused
/// element, an element focused by its identifier, what the focused element
/// controls, an element's name, and a lock key's state.
pub(super) fn state_request(id: u64, request: Request) -> Frame {
    match request {
        Request::FocusedElement => match focus::focused_element() {
            Ok(element) => Frame::Reply {
                to: id,
                payload: ReplyPayload::Focused(element),
            },
            Err(error) => error_frame(id, &error),
        },
        Request::FocusByAutomationId { automation_id } => {
            match focus::focus_by_automation_id(&automation_id) {
                Ok(count) => Frame::Reply {
                    to: id,
                    payload: ReplyPayload::Children { count },
                },
                Err(error) => error_frame(id, &error),
            }
        }
        Request::ControlledItems { names } => match focus::controlled_items(names) {
            Ok((count, names)) => Frame::Reply {
                to: id,
                payload: ReplyPayload::ControlledItems { count, names },
            },
            Err(error) => error_frame(id, &error),
        },
        Request::NameByAutomationId { automation_id } => {
            match focus::name_by_automation_id(&automation_id) {
                Ok(name) => Frame::Reply {
                    to: id,
                    payload: ReplyPayload::Name { name },
                },
                Err(error) => error_frame(id, &error),
            }
        }
        Request::KeyToggled { key } => match keys::toggled(&key) {
            Ok(on) => Frame::Reply {
                to: id,
                payload: ReplyPayload::KeyToggled { on },
            },
            Err(error) => error_frame(id, &error),
        },
        Request::LocalClock { turn_within_ms } => {
            match clock::local_clock(Duration::from_millis(turn_within_ms)) {
                Ok((time, date)) => Frame::Reply {
                    to: id,
                    payload: ReplyPayload::LocalClock { time, date },
                },
                Err(error) => error_frame(id, &error),
            }
        }
        Request::ScreenReaderFlag => match keys::screen_reader_flag() {
            Ok(on) => Frame::Reply {
                to: id,
                payload: ReplyPayload::ScreenReaderFlag { on },
            },
            Err(error) => error_frame(id, &error),
        },
        Request::EditCharacterPosition { line, column } => {
            position_reply(id, focus::edit_character_position(line, column))
        }
        Request::UiaCharacterPosition { line, column } => {
            position_reply(id, focus::uia_character_position(line, column))
        }
        Request::SwitcherItems { timeout_ms } => {
            match focus::switcher_items(Duration::from_millis(timeout_ms)) {
                Ok(items) => Frame::Reply {
                    to: id,
                    payload: ReplyPayload::SwitcherItems { items },
                },
                Err(error) => error_frame(id, &error),
            }
        }
        Request::WaitForLastShownLine { line, timeout_ms } => {
            match focus::wait_for_last_shown_line(&line, Duration::from_millis(timeout_ms)) {
                Ok((met, last)) => Frame::Reply {
                    to: id,
                    payload: ReplyPayload::LastShownLine { met, last },
                },
                Err(error) => error_frame(id, &error),
            }
        }
        Request::CaretOffset { want, timeout_ms } => {
            let offset = evidence::caret_offset(want, Duration::from_millis(timeout_ms));
            evidence_reply(
                id,
                offset.map(|offset| ReplyPayload::CaretOffset { offset }),
            )
        }
        Request::FocusNamed { name, timeout_ms } => {
            let name = evidence::focus_named(&name, Duration::from_millis(timeout_ms));
            evidence_reply(id, name.map(|name| ReplyPayload::FocusNamed { name }))
        }
        other @ (Request::Hello { .. }
        | Request::LaunchProcess { .. }
        | Request::WriteStdin { .. }
        | Request::KillProcess { .. }
        | Request::EndLaunched { .. }
        | Request::EndLaunch { .. }
        | Request::EndLaunchedProcess { .. }
        | Request::ChildProcesses { .. }
        | Request::SetForeground { .. }
        | Request::WaitForUiaAnswer { .. }
        | Request::WaitForWindow { .. }
        | Request::MinimizeAll { .. }
        | Request::WaitForJobProcess { .. }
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

/// Answers [`Request::EditCharacterPosition`] or
/// [`Request::UiaCharacterPosition`] with the point read, or the error
/// reading it.
fn position_reply(id: u64, point: io::Result<(i32, i32)>) -> Frame {
    match point {
        Ok((x, y)) => Frame::Reply {
            to: id,
            payload: ReplyPayload::Position { x, y },
        },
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
