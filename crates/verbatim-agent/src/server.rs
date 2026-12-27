//! The agent's TCP listener: accepts connections, enforces the `Hello`
//! handshake, dispatches every request except
//! [`Request::OpenControlTunnel`] to the matching module, and hands that
//! one off to [`tunnel`](crate::tunnel) once its pre-tunnel reply is sent.
//!
//! One thread per connection: there is no shared registry or broadcast to
//! synchronize, so each connection's handling is entirely self-contained.

mod connection;
mod desktop_requests;
mod holds;
mod input;
mod state;

use std::io;
use std::sync::atomic::AtomicU64;
use std::time::Duration;

use verbatim_model::pids::IGNORE_PIDS_ENV;

use crate::protocol::{
    AGENT_PROTOCOL_VERSION, AGENT_SELF, Frame, KillOutcome, ReplyPayload, Request,
};
use crate::{desktop, diagnostics, events, files, jobs, process, runner_load, session, wait_chain};
pub use connection::serve;
use connection::{Connection, Dispatched};
use desktop_requests::{desktop_request, scenario_windows_request};
use input::{key_transition, repeat_key, send_keys, send_keys_paced, type_text, type_text_paced};
use state::{evidence_reply, list_reply, state_request};

/// The number the next key stroke or typed character the agent injects
/// carries for the end-to-end harness (`verbatim_input::harness`), shared by
/// every connection so numbers never repeat while the agent runs.
static NEXT_INPUT: AtomicU64 = AtomicU64::new(1);

/// The number the next connection is known by, so a scenario's recorded
/// windows belong to the connection that recorded them
/// ([`scenario_windows`](crate::scenario_windows)).
static NEXT_CONNECTION: AtomicU64 = AtomicU64::new(1);

/// Dispatches one already-validated (post-`Hello`) request, made on
/// `connection`.
fn dispatch(connection: &mut Connection, id: u64, request: Request) -> Dispatched {
    Dispatched::Answer(match request {
        Request::Hello { .. } => Frame::Reply {
            to: id,
            payload: ReplyPayload::Hello {
                protocol_version: AGENT_PROTOCOL_VERSION,
            },
        },
        request @ Request::LaunchProcess { .. } => launch(id, request),
        request @ Request::LaunchVerbatim { .. } => launch_verbatim(connection, id, request),
        Request::KillProcess { pid, reach } => killed(id, process::kill(pid, reach)),
        Request::CrashProcess { pid } => killed(id, process::crash(pid)),
        Request::SuspendProcess { pid } => killed(id, connection.hold_still(pid)),
        Request::ResumeProcess { pid } => killed(id, connection.let_run(pid)),
        request @ (Request::EndLaunched { .. }
        | Request::WriteStdin { .. }
        | Request::EndLaunch { .. }
        | Request::EndLaunchedProcess { .. }
        | Request::ChildProcesses { .. }
        | Request::JobExits { .. }
        | Request::WaitForJobEmpty { .. }
        | Request::WaitForExit { .. }
        | Request::WaitForFile { .. }
        | Request::WaitForOtherContents { .. }
        | Request::CreateEvent { .. }
        | Request::WaitForEvent { .. }
        | Request::WaitForJobProcess { .. }) => process_request(id, request),
        Request::SessionInfo => match session::current() {
            Ok(info) => Frame::Reply {
                to: id,
                payload: ReplyPayload::SessionInfo(info),
            },
            Err(error) => error_frame(id, &io::Error::other(error)),
        },
        Request::ReadFile { path } => match files::read_base64(&path) {
            Ok(data_base64) => Frame::Reply {
                to: id,
                payload: ReplyPayload::FileContents { data_base64 },
            },
            Err(error) => error_frame(id, &error),
        },
        Request::ReadFileChunk { path, offset } => match files::read_chunk_base64(&path, offset) {
            Ok(data_base64) => Frame::Reply {
                to: id,
                payload: ReplyPayload::FileContents { data_base64 },
            },
            Err(error) => error_frame(id, &error),
        },
        Request::ProcessDiagnostics {
            pid,
            dump_path,
            timeout_us,
        } => {
            match diagnostics::diagnostics_within(pid, dump_path, Duration::from_micros(timeout_us))
            {
                Ok(read) => Frame::Reply {
                    to: id,
                    payload: ReplyPayload::ProcessDiagnostics(read),
                },
                Err(message) => Frame::Error { to: id, message },
            }
        }
        Request::CloseProcessWindows { pid, timeout_us } => {
            if process::in_launched_job(pid) {
                Frame::Reply {
                    to: id,
                    payload: ReplyPayload::WindowsClosed {
                        remaining: desktop::close_process_windows(
                            pid,
                            Duration::from_micros(timeout_us),
                        ),
                    },
                }
            } else {
                Frame::Error {
                    to: id,
                    message: format!(
                        "process {pid} is not in the job of a program the agent launched, so its windows are not closed by its process"
                    ),
                }
            }
        }
        Request::RunnerLoad {
            interval_us,
            timeout_us,
        } => Frame::Reply {
            to: id,
            payload: ReplyPayload::RunnerLoad(runner_load::runner_load(
                Duration::from_micros(interval_us),
                Duration::from_micros(timeout_us),
            )),
        },
        Request::WaitChains { windows, pids } => {
            match wait_chain::wait_chains_within(windows, pids, wait_chain::WAIT_CHAINS_TIMEOUT) {
                Ok(chains) => Frame::Reply {
                    to: id,
                    payload: ReplyPayload::WaitChains { chains },
                },
                Err(message) => Frame::Error { to: id, message },
            }
        }
        request @ (Request::ForegroundInfo
        | Request::SetForeground { .. }
        | Request::WaitForUiaAnswer { .. }
        | Request::WaitForWindow { .. }
        | Request::MinimizeAll { .. }
        | Request::TakeForeignTerminalWindows
        | Request::WriteFile { .. }
        | Request::AppendFile { .. }
        | Request::DeleteFile { .. }
        | Request::DeleteFolder { .. }) => desktop_request(id, request),
        request @ (Request::RecordWindows
        | Request::CloseWindow { .. }
        | Request::WaitForNewWindowsGone { .. }
        | Request::CloseAbandonedWindows { .. }) => {
            // A scenario begins: its focus is followed before its reader
            // starts, whichever reader that is.
            if matches!(request, Request::RecordWindows)
                && let Err(error) = connection.follower()
            {
                return Dispatched::Answer(error_frame(id, &error));
            }
            scenario_windows_request(connection.id, id, request)
        }
        request @ (Request::FocusByAutomationId { .. }
        | Request::ControlledItems { .. }
        | Request::NameByAutomationId { .. }
        | Request::KeyToggled { .. }
        | Request::ScreenReaderFlag
        | Request::NvdaRunning
        | Request::EditCharacterPosition { .. }
        | Request::UiaCharacterPosition { .. }
        | Request::SwitcherItems { .. }
        | Request::WaitForLastShownLine { .. }
        | Request::CaretOffset { .. }
        | Request::FocusNamed { .. }
        | Request::LocalClock { .. }
        | Request::ReadCounter) => state_request(connection, id, request),
        Request::CloseEmptyUntitledTabs {
            window,
            pid,
            class,
            timeout_us,
        } => {
            let closed = crate::notepad::close_empty_untitled_tabs(
                window,
                pid,
                &class,
                Duration::from_micros(timeout_us),
            );
            evidence_reply(id, closed.map(|closed| ReplyPayload::TabsClosed { closed }))
        }
        Request::ListFiles { path } => list_reply(id, files::list(&path)),
        Request::ListFolders { path } => list_reply(id, files::list_folders(&path)),
        Request::SendKeys { keys } => send_keys(id, &keys),
        Request::PressKey { key } => key_transition(&mut connection.held, id, &key, false),
        Request::ReleaseKey { key } => key_transition(&mut connection.held, id, &key, true),
        Request::TypeText { text } => type_text(id, &text),
        Request::SendKeysPaced { keys, interval_us } => send_keys_paced(id, &keys, interval_us),
        Request::TypeTextPaced { text, interval_us } => type_text_paced(id, &text, interval_us),
        Request::RepeatKey {
            key,
            delay_us,
            interval_us,
            repeats,
        } => repeat_key(
            &mut connection.held,
            id,
            &key,
            (delay_us, interval_us),
            repeats,
        ),
        Request::OpenControlTunnel => return Dispatched::Tunnel,
    })
}

/// Answers [`Request::LaunchProcess`].
fn launch(id: u64, request: Request) -> Frame {
    let Request::LaunchProcess {
        command,
        args,
        working_dir,
        env,
        stderr_to,
        console_title,
        minimized,
        withhold_foreground,
        stdin_piped,
    } = request
    else {
        return error_frame(id, &io::Error::other("not a launch request"));
    };
    let command = if command == AGENT_SELF {
        match std::env::current_exe() {
            Ok(path) => path.to_string_lossy().into_owned(),
            Err(error) => return error_frame(id, &error),
        }
    } else {
        command
    };
    let launched = process::launch(
        &command,
        &args,
        working_dir.as_deref(),
        &env,
        stderr_to.as_deref(),
        console_title.as_deref(),
        (minimized, withhold_foreground, stdin_piped),
    );
    launched_reply(id, launched, Vec::new())
}

/// Answers [`Request::LaunchVerbatim`]: holds the scenario's windows on
/// the connection's first Verbatim launch ([`holds`]), then launches
/// Verbatim, to ignore the terminals the agent did not launch
/// ([`launch_ignoring`]).
fn launch_verbatim(connection: &mut Connection, id: u64, request: Request) -> Frame {
    if connection.holds.is_none() {
        match holds::Holds::take(connection.id) {
            Ok(holds) => connection.holds = Some(holds),
            Err(error) => {
                return error_frame(
                    id,
                    &io::Error::other(format!("Verbatim was not launched: {error}")),
                );
            }
        }
    }
    match process::foreign_terminal_processes() {
        Ok(terminals) => launch_ignoring(id, request, terminals),
        Err(error) => error_frame(id, &error),
    }
}

/// Launches the Verbatim `request` names, telling it to ignore the
/// processes `held`, which are held open with the launch: an empty list
/// when there are none.
fn launch_ignoring(
    id: u64,
    request: Request,
    held: Vec<(u32, std::os::windows::io::OwnedHandle)>,
) -> Frame {
    let Request::LaunchVerbatim {
        command,
        args,
        working_dir,
        mut env,
        stderr_to,
    } = request
    else {
        return error_frame(id, &io::Error::other("not a Verbatim launch request"));
    };
    let pids: Vec<String> = held.iter().map(|(pid, _)| pid.to_string()).collect();
    env.push((IGNORE_PIDS_ENV.to_owned(), pids.join(",")));
    let launched = process::launch(
        &command,
        &args,
        working_dir.as_deref(),
        &env,
        stderr_to.as_deref(),
        None,
        (false, false, false),
    );
    launched_reply(id, launched, held)
}

/// Answers a launch with the process and the pids it was told to ignore,
/// whose `held` handles are kept with it.
fn launched_reply(
    id: u64,
    launched: io::Result<(u32, bool)>,
    held: Vec<(u32, std::os::windows::io::OwnedHandle)>,
) -> Frame {
    match launched {
        Ok((pid, foreground_allowed)) => {
            let ignored: Vec<u32> = held.iter().map(|(pid, _)| *pid).collect();
            process::keep_with_launch(pid, held.into_iter().map(|(_, handle)| handle));
            Frame::Reply {
                to: id,
                payload: ReplyPayload::Launched {
                    pid,
                    foreground_allowed,
                    ignored,
                },
            }
        }
        Err(error) => error_frame(id, &error),
    }
}

/// Answers [`Request::EndLaunch`].
fn end_launch(id: u64, pid: u32, wait_us: u64, ended_wait_us: u64) -> Frame {
    match process::end_launch(
        pid,
        Duration::from_micros(wait_us),
        Duration::from_micros(ended_wait_us),
    ) {
        Ok(end) => Frame::Reply {
            to: id,
            payload: ReplyPayload::LaunchEnd(end),
        },
        Err(error) => error_frame(id, &error),
    }
}

/// Answers the requests about processes and the evidence they leave:
/// writing to a launched child's standard input, ending the launched
/// children, listing a process's children or a job's exits, and waiting
/// for a process to exit, a file to appear, or an event to be set.
fn process_request(id: u64, request: Request) -> Frame {
    match request {
        Request::WriteStdin { pid, text } => match process::write_stdin(pid, &text) {
            Ok(()) => Frame::Reply {
                to: id,
                payload: ReplyPayload::StdinWritten,
            },
            Err(error) => error_frame(id, &error),
        },
        Request::EndLaunched { timeout_us } => {
            match process::end_launched(Duration::from_micros(timeout_us)) {
                Ok(ended) => Frame::Reply {
                    to: id,
                    payload: ReplyPayload::EndedLaunched { ended },
                },
                Err(error) => error_frame(id, &error),
            }
        }
        Request::ChildProcesses { pid } => match process::child_processes(pid) {
            Ok(processes) => Frame::Reply {
                to: id,
                payload: ReplyPayload::Processes { processes },
            },
            Err(error) => error_frame(id, &error),
        },
        Request::JobExits { pid } => match jobs::exits(pid) {
            Ok(exits) => Frame::Reply {
                to: id,
                payload: ReplyPayload::Exits { exits },
            },
            Err(error) => error_frame(id, &error),
        },
        Request::WaitForJobProcess {
            pid,
            image,
            known,
            timeout_us,
        } => match jobs::wait_for_joined(pid, &image, &known, Duration::from_micros(timeout_us)) {
            Ok((joined, before)) => Frame::Reply {
                to: id,
                payload: ReplyPayload::Joined {
                    pid: joined,
                    before,
                },
            },
            Err(error) => error_frame(id, &error),
        },
        Request::WaitForJobEmpty { pid, timeout_us } => {
            match process::wait_until_job_empty(pid, Duration::from_micros(timeout_us)) {
                Ok(exits) => Frame::Reply {
                    to: id,
                    payload: ReplyPayload::Exits { exits },
                },
                Err(error) => error_frame(id, &error),
            }
        }
        Request::EndLaunch {
            pid,
            wait_us,
            ended_wait_us,
        } => end_launch(id, pid, wait_us, ended_wait_us),
        Request::EndLaunchedProcess { pid, timeout_us } => {
            match process::end_launched_process(pid, Duration::from_micros(timeout_us)) {
                Ok(end) => Frame::Reply {
                    to: id,
                    payload: ReplyPayload::LaunchedProcessEnd(end),
                },
                Err(error) => error_frame(id, &error),
            }
        }
        Request::WaitForExit { pid, timeout_us } => {
            match process::wait_for_exit(pid, Duration::from_micros(timeout_us)) {
                Ok(state) => Frame::Reply {
                    to: id,
                    payload: ReplyPayload::ProcessStatus(state),
                },
                Err(error) => error_frame(id, &error),
            }
        }
        Request::WaitForFile { path, timeout_us } => {
            match files::wait_for(&path, Duration::from_micros(timeout_us)) {
                Ok(exists) => Frame::Reply {
                    to: id,
                    payload: ReplyPayload::FileExists { exists },
                },
                Err(error) => error_frame(id, &error),
            }
        }
        Request::WaitForOtherContents {
            path,
            than_base64,
            timeout_us,
        } => {
            let timeout = Duration::from_micros(timeout_us);
            match files::wait_for_other(&path, than_base64.as_deref(), timeout) {
                Ok(data_base64) => Frame::Reply {
                    to: id,
                    payload: ReplyPayload::ContentsNow { data_base64 },
                },
                Err(error) => error_frame(id, &error),
            }
        }
        Request::CreateEvent { name } => match events::create(&name) {
            Ok(()) => Frame::Reply {
                to: id,
                payload: ReplyPayload::EventCreated,
            },
            Err(error) => error_frame(id, &error),
        },
        Request::WaitForEvent {
            name,
            pid,
            timeout_us,
        } => match events::wait(&name, pid, Duration::from_micros(timeout_us)) {
            Ok(outcome) => Frame::Reply {
                to: id,
                payload: ReplyPayload::EventWait(outcome),
            },
            Err(error) => error_frame(id, &error),
        },
        other @ (Request::Hello { .. }
        | Request::LaunchProcess { .. }
        | Request::KillProcess { .. }
        | Request::CrashProcess { .. }
        | Request::SuspendProcess { .. }
        | Request::ResumeProcess { .. }
        | Request::SetForeground { .. }
        | Request::WaitForUiaAnswer { .. }
        | Request::WaitForWindow { .. }
        | Request::MinimizeAll { .. }
        | Request::FocusByAutomationId { .. }
        | Request::ControlledItems { .. }
        | Request::NameByAutomationId { .. }
        | Request::KeyToggled { .. }
        | Request::ScreenReaderFlag
        | Request::NvdaRunning
        | Request::LaunchVerbatim { .. }
        | Request::LocalClock { .. }
        | Request::ReadCounter
        | Request::EditCharacterPosition { .. }
        | Request::UiaCharacterPosition { .. }
        | Request::SwitcherItems { .. }
        | Request::WaitForLastShownLine { .. }
        | Request::CaretOffset { .. }
        | Request::FocusNamed { .. }
        | Request::CloseEmptyUntitledTabs { .. }
        | Request::TakeForeignTerminalWindows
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
        | Request::SendKeysPaced { .. }
        | Request::RepeatKey { .. }
        | Request::TypeTextPaced { .. }
        | Request::OpenControlTunnel) => Frame::Error {
            to: id,
            message: format!("not a process request: {other:?}"),
        },
    }
}

/// The answer to a request that ends a process, `KillProcess` or
/// `CrashProcess`.
fn killed(id: u64, outcome: io::Result<KillOutcome>) -> Frame {
    match outcome {
        Ok(outcome) => Frame::Reply {
            to: id,
            payload: ReplyPayload::Killed(outcome),
        },
        Err(error) => error_frame(id, &error),
    }
}

fn error_frame(id: u64, error: &io::Error) -> Frame {
    Frame::Error {
        to: id,
        message: error.to_string(),
    }
}

#[cfg(test)]
mod tests;
