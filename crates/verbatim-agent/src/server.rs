//! The agent's TCP listener: accepts connections, enforces the `Hello`
//! handshake, dispatches every request except
//! [`Request::OpenControlTunnel`] to the matching module, and hands that
//! one off to [`tunnel`](crate::tunnel) once its pre-tunnel reply is sent.
//!
//! One thread per connection: there is no shared registry or broadcast to
//! synchronize, so each connection's handling is entirely self-contained.

mod connection;
mod holds;
mod input;

use std::io;
use std::os::windows::io::OwnedHandle;
use std::path::Path;
use std::sync::atomic::AtomicU64;
use std::time::Duration;

use verbatim_model::pids::IGNORE_PIDS_ENV;

use crate::protocol::{AGENT_PROTOCOL_VERSION, ReplyPayload, Request};
use crate::{
    desktop, diagnostics, events, evidence, files, jobs, keys, notepad, process, runner_load,
    scenario_windows, session, terminals, typing, wait_chain,
};
pub use connection::serve;
use connection::{Connection, Dispatched};
use input::{press_key, release_key, repeat_key, send_keys, type_text};

/// The number the next key stroke or typed character the agent injects
/// carries for the end-to-end harness (`verbatim_input::harness`), shared by
/// every connection so numbers never repeat while the agent runs.
static NEXT_INPUT: AtomicU64 = AtomicU64::new(1);

/// The number the next connection is known by, so a scenario's recorded
/// windows belong to the connection that recorded them
/// ([`scenario_windows`](crate::scenario_windows)).
static NEXT_CONNECTION: AtomicU64 = AtomicU64::new(1);

/// Answers one request made on `connection` after its `Hello`. The one match
/// on every request: a new one is an arm here and a function of its own.
fn dispatch(connection: &mut Connection, request: Request) -> Dispatched {
    Dispatched::Answer(match request {
        Request::Hello { .. } => Ok(ReplyPayload::Hello {
            protocol_version: AGENT_PROTOCOL_VERSION,
        }),
        Request::LaunchProcess {
            command,
            args,
            working_dir,
            env,
            stderr_to,
            console_title,
            minimized,
            withhold_foreground,
            stdin_piped,
        } => {
            let launch = process::launch(
                &command,
                &args,
                working_dir.as_deref(),
                &env,
                stderr_to.as_deref(),
                console_title.as_deref(),
                (minimized, withhold_foreground, stdin_piped),
            );
            launched(launch, Vec::new())
        }
        Request::LaunchVerbatim {
            command,
            args,
            working_dir,
            env,
            stderr_to,
        } => hold_windows(connection)
            .and_then(|()| process::foreign_terminal_processes())
            .and_then(|terminals| {
                // Last of all, since its user may have started one since the
                // client asked.
                let launched_in = Path::new(&command).parent().unwrap_or(Path::new(""));
                session::refuse_beside_verbatim(launched_in, connection.running)?;
                launch_ignoring(
                    &command,
                    &args,
                    working_dir.as_deref(),
                    env,
                    stderr_to.as_deref(),
                    terminals,
                )
            }),
        Request::KillProcess { pid, reach } => process::kill(pid, reach).map(ReplyPayload::Killed),
        Request::CrashProcess { pid } => process::crash(pid).map(ReplyPayload::Killed),
        Request::SuspendProcess { pid } => connection.hold_still(pid).map(ReplyPayload::Killed),
        Request::ResumeProcess { pid } => connection.let_run(pid).map(ReplyPayload::Killed),
        Request::EndLaunched { timeout_us } => {
            process::end_launched(Duration::from_micros(timeout_us))
                .map(|ended| ReplyPayload::EndedLaunched { ended })
        }
        Request::EndLaunch {
            pid,
            wait_us,
            ended_wait_us,
        } => process::end_launch(
            pid,
            Duration::from_micros(wait_us),
            Duration::from_micros(ended_wait_us),
        )
        .map(ReplyPayload::LaunchEnd),
        Request::EndLaunchedProcess { pid, timeout_us } => {
            process::end_launched_process(pid, Duration::from_micros(timeout_us))
                .map(ReplyPayload::LaunchedProcessEnd)
        }
        Request::ChildProcesses { pid } => {
            process::child_processes(pid).map(|processes| ReplyPayload::Processes { processes })
        }
        Request::SetForeground {
            window,
            from_minimized,
        } => if from_minimized {
            connection.follower().and_then(|follower| {
                let left = |limit| evidence::focus_left(follower, window, limit);
                desktop::switch_away_and_back(window, left)
            })
        } else {
            Ok(desktop::set_foreground(window))
        }
        .map(ReplyPayload::Foreground),
        Request::WaitForWindow {
            condition,
            timeout_us,
        } => {
            let (met, desktop) = desktop::wait_for(&condition, Duration::from_micros(timeout_us));
            Ok(ReplyPayload::WindowState { met, desktop })
        }
        Request::MinimizeAll { timeout_us } => {
            let (taskbar, outcome, desktop) =
                desktop::minimize_all(Duration::from_micros(timeout_us));
            Ok(ReplyPayload::Minimized {
                taskbar,
                outcome,
                desktop,
            })
        }
        Request::KeyToggled { key } => {
            keys::toggled(&key).map(|on| ReplyPayload::KeyToggled { on })
        }
        Request::NvdaRunning => Ok(ReplyPayload::NvdaRunning {
            running: session::nvda_running(),
        }),
        Request::RunningVerbatim => (connection.running)().and_then(|program| {
            let program = program.map(|program| program.into_os_string().into_string());
            let program = program.transpose().map_err(|program| {
                std::io::Error::other(format!(
                    "the running Verbatim's path is no text: {}",
                    program.display()
                ))
            })?;
            Ok(ReplyPayload::RunningVerbatim { program })
        }),
        Request::ReadCounter => Ok(ReplyPayload::Counter {
            count: verbatim_win32::clock::counter(),
        }),
        Request::WaitForJobProcess {
            pid,
            image,
            known,
            timeout_us,
        } => jobs::wait_for_joined(pid, &image, &known, Duration::from_micros(timeout_us)).map(
            |(joined, before)| ReplyPayload::Joined {
                pid: joined,
                before,
            },
        ),
        Request::WaitForLastShownLine { line, timeout_us } => connection
            .follower()
            .and_then(|follower| {
                let timeout = Duration::from_micros(timeout_us);
                evidence::wait_for_last_shown_line(follower, &line, timeout)
            })
            .map(|(met, last, element)| ReplyPayload::LastShownLine { met, last, element }),
        Request::CaretOffset { want, timeout_us } => connection
            .follower()
            .and_then(|follower| {
                evidence::caret_offset(follower, want, Duration::from_micros(timeout_us))
            })
            .map(|(offset, element)| ReplyPayload::CaretOffset { offset, element }),
        Request::FocusNamed { name, timeout_us } => {
            let still: Vec<u32> = connection
                .still
                .iter()
                .map(process::Suspended::pid)
                .collect();
            connection
                .follower()
                .and_then(|follower| {
                    let timeout = Duration::from_micros(timeout_us);
                    evidence::focus_named(follower, &name, &still, timeout)
                })
                .map(|(name, element)| ReplyPayload::FocusNamed { name, element })
        }
        Request::CloseEmptyUntitledTabs {
            window,
            pid,
            class,
            timeout_us,
        } => {
            let timeout = Duration::from_micros(timeout_us);
            of_a_launch(pid)
                .and_then(|()| notepad::close_empty_untitled_tabs(window, pid, &class, timeout))
                .map(|closed| ReplyPayload::TabsClosed { closed })
        }
        Request::JobExits { pid } => jobs::exits(pid).map(|exits| ReplyPayload::Exits { exits }),
        Request::WaitForJobEmpty { pid, timeout_us } => {
            process::wait_until_job_empty(pid, Duration::from_micros(timeout_us))
                .map(|exits| ReplyPayload::Exits { exits })
        }
        Request::TakeForeignTerminalWindows => {
            terminals::take_foreign().map(|windows| ReplyPayload::TerminalWindows { windows })
        }
        Request::WaitForExit { pid, timeout_us } => {
            process::wait_for_exit(pid, Duration::from_micros(timeout_us))
                .map(ReplyPayload::ProcessStatus)
        }
        Request::WaitForFile { path, timeout_us } => {
            files::wait_for(&path, Duration::from_micros(timeout_us))
                .map(|exists| ReplyPayload::FileExists { exists })
        }
        Request::WaitForOtherContents {
            path,
            than_base64,
            timeout_us,
        } => {
            let timeout = Duration::from_micros(timeout_us);
            files::wait_for_other(&path, than_base64.as_deref(), timeout)
                .map(|data_base64| ReplyPayload::ContentsNow { data_base64 })
        }
        Request::CreateEvent { name } => events::create(&name).map(|()| ReplyPayload::Done),
        Request::WaitForEvent {
            name,
            pid,
            timeout_us,
        } => {
            events::wait(&name, pid, Duration::from_micros(timeout_us)).map(ReplyPayload::EventWait)
        }
        Request::ForegroundInfo => Ok(ReplyPayload::ForegroundInfo(desktop::foreground_info())),
        Request::WaitChains { windows, pids } => {
            wait_chain::wait_chains_within(windows, pids, wait_chain::WAIT_CHAINS_TIMEOUT)
                .map(|chains| ReplyPayload::WaitChains { chains })
                .map_err(io::Error::other)
        }
        Request::CloseProcessWindows { pid, timeout_us } => {
            close_process_windows(pid, Duration::from_micros(timeout_us))
        }
        Request::ProcessDiagnostics {
            pid,
            dump_path,
            timeout_us,
        } => diagnostics::diagnostics_within(pid, dump_path, Duration::from_micros(timeout_us))
            .map(ReplyPayload::ProcessDiagnostics)
            .map_err(io::Error::other),
        Request::RunnerLoad {
            interval_us,
            timeout_us,
        } => Ok(ReplyPayload::RunnerLoad(runner_load::runner_load(
            Duration::from_micros(interval_us),
            Duration::from_micros(timeout_us),
        ))),
        Request::CloseWindow {
            window,
            pid,
            class,
            timeout_us,
        } => {
            let timeout = Duration::from_micros(timeout_us);
            scenario_windows::close_window(connection.id, window, pid, &class, timeout).map(
                |left| ReplyPayload::WindowsClosed {
                    remaining: left.into_iter().collect(),
                },
            )
        }
        Request::NameWindow { window, pid, class } => {
            scenario_windows::name(connection.id, window, pid, &class).map(|()| ReplyPayload::Done)
        }
        Request::RecordWindows => record_windows(connection),
        Request::WaitForNewWindowsGone { timeout_us } => {
            scenario_windows::wait_for_new_gone(connection.id, Duration::from_micros(timeout_us))
                .map(|(remaining, others)| ReplyPayload::NewWindows { remaining, others })
        }
        Request::CloseAbandonedWindows { timeout_us } => {
            scenario_windows::close_abandoned(connection.id, Duration::from_micros(timeout_us))
                .map(ReplyPayload::AbandonedWindows)
        }
        Request::WriteFile { path, data_base64 } => {
            files::write_base64(&path, &data_base64).map(|()| ReplyPayload::Done)
        }
        Request::AppendFile { path, data_base64 } => {
            files::append_base64(&path, &data_base64).map(|()| ReplyPayload::Done)
        }
        Request::DeleteFile { path } => files::delete(&path).map(|()| ReplyPayload::Done),
        Request::DeleteFolder { path } => files::delete_folder(&path).map(|()| ReplyPayload::Done),
        Request::SessionInfo => session::current()
            .map(ReplyPayload::SessionInfo)
            .map_err(io::Error::other),
        Request::ReadFile { path } => {
            files::read_base64(&path).map(|data_base64| ReplyPayload::FileContents { data_base64 })
        }
        Request::ReadFileChunk { path, offset } => files::read_chunk_base64(&path, offset)
            .map(|data_base64| ReplyPayload::FileContents { data_base64 }),
        Request::ListFiles { path } => {
            files::list(&path).map(|names| ReplyPayload::FileNames { names })
        }
        Request::ListFolders { path } => {
            files::list_folders(&path).map(|names| ReplyPayload::FileNames { names })
        }
        Request::SendKeys { keys, to } => send_keys(&keys, to),
        Request::PressKey { key, to } => press_key(&mut connection.held, &key, to),
        Request::ReleaseKey { key } => release_key(&mut connection.held, &key),
        Request::CanType { text } => typing::can_type(&text).map(|()| ReplyPayload::Done),
        Request::TypeText { text, to } => type_text(&text, to),
        Request::RepeatKey {
            key,
            delay_us,
            interval_us,
            repeats,
            to,
        } => repeat_key(
            &mut connection.held,
            &key,
            (delay_us, interval_us),
            repeats,
            to,
        ),
        Request::OpenControlTunnel => return Dispatched::Tunnel,
    })
}

/// Holds the scenario's windows on the connection's first Verbatim launch
/// ([`holds`]).
fn hold_windows(connection: &mut Connection) -> io::Result<()> {
    if connection.holds.is_none() {
        let holds = holds::Holds::take(connection.id)
            .map_err(|error| io::Error::other(format!("Verbatim was not launched: {error}")))?;
        connection.holds = Some(holds);
    }
    Ok(())
}

/// Launches Verbatim, telling it to ignore the processes `held`, those of the
/// terminals the agent did not launch, which are held open with the launch: an
/// empty list when there are none.
fn launch_ignoring(
    command: &str,
    args: &[String],
    working_dir: Option<&str>,
    mut env: Vec<(String, String)>,
    stderr_to: Option<&str>,
    held: Vec<(u32, OwnedHandle)>,
) -> io::Result<ReplyPayload> {
    let pids: Vec<String> = held.iter().map(|(pid, _)| pid.to_string()).collect();
    env.push((IGNORE_PIDS_ENV.to_owned(), pids.join(",")));
    let launch = process::launch(
        command,
        args,
        working_dir,
        &env,
        stderr_to,
        None,
        (false, false, false),
    );
    launched(launch, held)
}

/// Answers a launch with the process and the pids it was told to ignore,
/// whose `held` handles are kept with it.
fn launched(
    launch: io::Result<(u32, bool)>,
    held: Vec<(u32, OwnedHandle)>,
) -> io::Result<ReplyPayload> {
    let (pid, foreground_allowed) = launch?;
    let ignored = held.iter().map(|(pid, _)| *pid).collect();
    process::keep_with_launch(pid, held.into_iter().map(|(_, handle)| handle));
    Ok(ReplyPayload::Launched {
        pid,
        foreground_allowed,
        ignored,
    })
}

/// Closes the windows of a process the agent launched, and of no other.
fn close_process_windows(pid: u32, timeout: Duration) -> io::Result<ReplyPayload> {
    of_a_launch(pid)?;
    Ok(ReplyPayload::WindowsClosed {
        remaining: desktop::close_process_windows(pid, timeout),
    })
}

/// Refuses what would close the windows or tabs of process `pid`, unless it is
/// in the job of a program the agent launched.
fn of_a_launch(pid: u32) -> io::Result<()> {
    if process::in_launched_job(pid) {
        return Ok(());
    }
    Err(io::Error::other(format!(
        "process {pid} is not in the job of a program the agent launched, so nothing of it is closed by its process"
    )))
}

/// Begins a scenario: its focus is followed before its reader starts,
/// whichever reader that is, and its starting windows are recorded.
fn record_windows(connection: &mut Connection) -> io::Result<ReplyPayload> {
    connection.follower()?;
    scenario_windows::record(connection.id).map(|count| ReplyPayload::WindowsRecorded { count })
}

#[cfg(test)]
mod tests;
