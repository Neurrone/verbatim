//! The requests about the desktop's windows, and those a scenario leaves.

use std::io;
use std::time::Duration;

use super::error_frame;
use crate::protocol::{Frame, ReplyPayload, Request};
use crate::{desktop, files, scenario_windows, terminals};

/// Answers the requests that read or change the desktop and its files for a
/// test: the foreground report, closing windows, writing and deleting a
/// file, and deleting a folder.
pub(super) fn desktop_request(id: u64, request: Request) -> Frame {
    match request {
        Request::TakeForeignTerminalWindows => match terminals::take_foreign() {
            Ok(windows) => Frame::Reply {
                to: id,
                payload: ReplyPayload::TerminalWindows { windows },
            },
            Err(error) => error_frame(id, &error),
        },
        Request::ForegroundInfo => Frame::Reply {
            to: id,
            payload: ReplyPayload::ForegroundInfo(desktop::foreground_info()),
        },
        Request::CloseWindows {
            title_contains,
            timeout_us,
        } => Frame::Reply {
            to: id,
            payload: ReplyPayload::WindowsClosed {
                remaining: desktop::close_windows(
                    &title_contains,
                    Duration::from_micros(timeout_us),
                ),
            },
        },
        Request::SetForeground { window } => Frame::Reply {
            to: id,
            payload: ReplyPayload::Foreground(desktop::set_foreground(window)),
        },
        Request::WaitForUiaAnswer { window, timeout_us } => Frame::Reply {
            to: id,
            payload: ReplyPayload::UiaRoot(desktop::uia_root_answer(
                window,
                Duration::from_micros(timeout_us),
            )),
        },
        Request::WaitForWindow {
            condition,
            timeout_us,
        } => {
            let (met, desktop) = desktop::wait_for(&condition, Duration::from_micros(timeout_us));
            Frame::Reply {
                to: id,
                payload: ReplyPayload::WindowState { met, desktop },
            }
        }
        Request::MinimizeAll { timeout_us } => {
            let (taskbar, outcome, desktop) =
                desktop::minimize_all(Duration::from_micros(timeout_us));
            Frame::Reply {
                to: id,
                payload: ReplyPayload::Minimized {
                    taskbar,
                    outcome,
                    desktop,
                },
            }
        }
        Request::WriteFile { path, data_base64 } => {
            match files::write_base64(&path, &data_base64) {
                Ok(()) => Frame::Reply {
                    to: id,
                    payload: ReplyPayload::FileWritten,
                },
                Err(error) => error_frame(id, &error),
            }
        }
        Request::AppendFile { path, data_base64 } => {
            match files::append_base64(&path, &data_base64) {
                Ok(()) => Frame::Reply {
                    to: id,
                    payload: ReplyPayload::FileWritten,
                },
                Err(error) => error_frame(id, &error),
            }
        }
        Request::DeleteFile { path } => match files::delete(&path) {
            Ok(()) => Frame::Reply {
                to: id,
                payload: ReplyPayload::FileDeleted,
            },
            Err(error) => error_frame(id, &error),
        },
        Request::DeleteFolder { path } => match files::delete_folder(&path) {
            Ok(()) => Frame::Reply {
                to: id,
                payload: ReplyPayload::FolderDeleted,
            },
            Err(error) => error_frame(id, &error),
        },
        other @ (Request::Hello { .. }
        | Request::LaunchProcess { .. }
        | Request::WriteStdin { .. }
        | Request::KillProcess { .. }
        | Request::CrashProcess { .. }
        | Request::SuspendProcess { .. }
        | Request::EndLaunched { .. }
        | Request::EndLaunch { .. }
        | Request::EndLaunchedProcess { .. }
        | Request::ChildProcesses { .. }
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
        | Request::WaitForExit { .. }
        | Request::WaitForFile { .. }
        | Request::CreateEvent { .. }
        | Request::WaitForEvent { .. }
        | Request::WaitChains { .. }
        | Request::CloseProcessWindows { .. }
        | Request::ProcessDiagnostics { .. }
        | Request::RunnerLoad { .. }
        | Request::CloseWindow { .. }
        | Request::RecordWindows
        | Request::WaitForNewWindowsGone { .. }
        | Request::CloseAbandonedWindows { .. }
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
            message: format!("not a desktop request: {other:?}"),
        },
    }
}

/// Answers the requests that prove a scenario left no window open, made on
/// `connection`: recording its starting windows, closing one window it
/// opened by handle, waiting at its cleanup for
/// the windows it opened to be gone, and closing what an abandoned scenario
/// left.
pub(super) fn scenario_windows_request(connection: u64, id: u64, request: Request) -> Frame {
    let payload = match request {
        Request::RecordWindows => scenario_windows::record(connection)
            .map(|count| ReplyPayload::WindowsRecorded { count }),
        Request::CloseWindow {
            window,
            pid,
            class,
            timeout_us,
        } => scenario_windows::close_window(
            connection,
            window,
            pid,
            &class,
            Duration::from_micros(timeout_us),
        )
        .map(|left| ReplyPayload::WindowsClosed {
            remaining: left.into_iter().collect(),
        }),
        Request::WaitForNewWindowsGone { timeout_us } => {
            scenario_windows::wait_for_new_gone(connection, Duration::from_micros(timeout_us))
                .map(|remaining| ReplyPayload::NewWindows { remaining })
        }
        Request::CloseAbandonedWindows { timeout_us } => {
            scenario_windows::close_abandoned(connection, Duration::from_micros(timeout_us))
                .map(|(found, remaining)| ReplyPayload::AbandonedWindows { found, remaining })
        }
        other @ (Request::Hello { .. }
        | Request::LaunchProcess { .. }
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
        | Request::OpenControlTunnel) => Err(io::Error::other(format!(
            "not a scenario windows request: {other:?}"
        ))),
    };
    match payload {
        Ok(payload) => Frame::Reply { to: id, payload },
        Err(error) => error_frame(id, &error),
    }
}
