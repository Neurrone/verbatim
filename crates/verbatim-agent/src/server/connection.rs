//! One client's connection: accepted, its hello checked, its requests read in
//! order and answered.

use std::io::{self, BufReader};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::Ordering;
use std::thread;
use std::time::Duration;

use tracing::warn;
use verbatim_control::protocol::{read_message, write_message};
use verbatim_input::keys::KeyName;

use super::holds::Holds;
use super::{NEXT_CONNECTION, dispatch};
use crate::evidence::Follower;
use crate::focus::await_lost_foreground;
use crate::protocol::{
    AGENT_PROTOCOL_VERSION, Frame, KillOutcome, ReplyPayload, Request, RequestEnvelope,
};
use crate::{process, scenario_windows, tunnel};

/// How long a process that runs on may take to take in that it lost the
/// foreground: a bound only, since it reads that with its first messages.
const FOREGROUND_LOSS_TIMEOUT: Duration = Duration::from_secs(5);

/// One connection's own state, owned by its thread: its number, by which
/// a scenario's recorded windows belong to it ([`scenario_windows`]), and
/// the keys it holds down ([`Request::PressKey`]), with each key's name, in
/// the order they were pressed. Dropped as the connection ends, however it
/// ends, it releases those keys, the last pressed first, so a test or
/// capture that failed with a modifier held never leaves it down, and ends
/// the watch of its scenario's windows
/// ([`scenario_windows::connection_ended`]). Its holds of the scenario's
/// windows ([`Holds`]), taken at its first Verbatim launch, drop after
/// that, on the connection's thread, which may block.
pub(super) struct Connection {
    pub(super) id: u64,
    pub(super) held: Vec<(String, KeyName)>,
    pub(super) holds: Option<Holds>,
    /// The focus and texts its scenario's steps wait on, from the scenario's
    /// start.
    pub(super) follower: Option<Follower>,
    /// The processes it suspended and has not resumed.
    pub(super) still: Vec<u32>,
}

impl Connection {
    /// The focus it follows, from now on if no request began it.
    pub(super) fn follower(&mut self) -> io::Result<&mut Follower> {
        if self.follower.is_none() {
            self.follower = Some(Follower::new()?);
        }
        self.follower
            .as_mut()
            .ok_or_else(|| io::Error::other("no focus is followed"))
    }

    /// Suspends process `pid` until [`Self::let_run`].
    pub(super) fn hold_still(&mut self, pid: u32) -> io::Result<KillOutcome> {
        self.still.push(pid);
        process::suspend(pid)
    }

    /// Resumes process `pid`, and returns once it has taken in what became of
    /// the foreground meanwhile.
    pub(super) fn let_run(&mut self, pid: u32) -> io::Result<KillOutcome> {
        self.still.retain(|still| *still != pid);
        let outcome = process::resume_all(pid)?;
        await_lost_foreground(pid, FOREGROUND_LOSS_TIMEOUT)?;
        Ok(outcome)
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        for (name, key) in self.held.drain(..).rev() {
            match verbatim_control::send_keys::inject_transition(key, true, None) {
                Ok(()) => warn!(
                    key = name,
                    "a key the connection held was released as it ended"
                ),
                Err(error) => {
                    warn!(key = name, %error, "a key the connection held could not be released");
                }
            }
        }
        scenario_windows::connection_ended(self.id);
    }
}

/// Accepts connections on `listener` until it errors, spawning a thread
/// per connection. Each connection is pointed at `pipe_name` for
/// [`Request::OpenControlTunnel`].
///
/// Blocks the calling thread; callers that need to keep doing other work
/// (tests, in particular) run this on a background thread.
pub fn serve(listener: &TcpListener, pipe_name: &str) {
    for incoming in listener.incoming() {
        match incoming {
            Ok(stream) => {
                let pipe_name = pipe_name.to_owned();
                thread::spawn(move || handle_connection(&stream, &pipe_name));
            }
            Err(error) => {
                warn!(%error, "accept failed; agent TCP listener stopping");
                break;
            }
        }
    }
}

/// Answers a message that failed to parse with a best-effort
/// [`Frame::Error`] naming the failure, correlated to id 0 since the
/// envelope's own id could not be read. An earlier version closed the
/// connection silently instead, which a live debugging session experienced
/// as an empty reply with the only diagnosis in the agent's own log on
/// the agent's machine.
fn reject_malformed(writer: &mut TcpStream, error: &io::Error) {
    warn!(%error, "malformed agent request; closing connection");
    let _ = write_message(
        writer,
        &Frame::Error {
            to: 0,
            message: format!("malformed request: {error}"),
        },
    );
}

/// Runs the request loop for one connection until the peer closes it, a
/// malformed message arrives (answered by [`reject_malformed`]), the first
/// request is not [`Request::Hello`], or [`Request::OpenControlTunnel`]
/// hands the connection off to [`tunnel::run`].
fn handle_connection(stream: &TcpStream, pipe_name: &str) {
    let mut connection = Connection {
        id: NEXT_CONNECTION.fetch_add(1, Ordering::Relaxed),
        held: Vec::new(),
        holds: None,
        follower: None,
        still: Vec::new(),
    };
    let mut writer = match stream.try_clone() {
        Ok(writer) => writer,
        Err(error) => {
            warn!(%error, "failed to clone an accepted agent connection");
            return;
        }
    };
    let reader_stream = match stream.try_clone() {
        Ok(stream) => stream,
        Err(error) => {
            warn!(%error, "failed to clone an accepted agent connection");
            return;
        }
    };
    let mut reader = BufReader::new(reader_stream);

    let mut hello_seen = false;
    loop {
        let envelope: RequestEnvelope = match read_message(&mut reader) {
            Ok(Some(envelope)) => envelope,
            Ok(None) => return,
            Err(error) => {
                reject_malformed(&mut writer, &error);
                return;
            }
        };

        if !hello_seen {
            match envelope.request {
                Request::Hello { protocol_version }
                    if protocol_version == AGENT_PROTOCOL_VERSION =>
                {
                    hello_seen = true;
                    let reply = Frame::Reply {
                        to: envelope.id,
                        payload: ReplyPayload::Hello {
                            protocol_version: AGENT_PROTOCOL_VERSION,
                        },
                    };
                    if write_message(&mut writer, &reply).is_err() {
                        return;
                    }
                    continue;
                }
                Request::Hello { protocol_version } => {
                    let _ = write_message(
                        &mut writer,
                        &Frame::Error {
                            to: envelope.id,
                            message: format!(
                                "agent speaks protocol version {AGENT_PROTOCOL_VERSION}, client offered {protocol_version}"
                            ),
                        },
                    );
                    return;
                }
                Request::LaunchProcess { .. }
                | Request::WriteStdin { .. }
                | Request::KillProcess { .. }
                | Request::CrashProcess { .. }
                | Request::SuspendProcess { .. }
                | Request::ResumeProcess { .. }
                | Request::EndLaunched { .. }
                | Request::EndLaunch { .. }
                | Request::EndLaunchedProcess { .. }
                | Request::ChildProcesses { .. }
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
                | Request::SendKeysPaced { .. }
                | Request::RepeatKey { .. }
                | Request::TypeTextPaced { .. }
                | Request::OpenControlTunnel => {
                    let _ = write_message(
                        &mut writer,
                        &Frame::Error {
                            to: envelope.id,
                            message: "first request on a connection must be Hello".to_owned(),
                        },
                    );
                    return;
                }
            }
        }

        let frame = match dispatch(&mut connection, envelope.id, envelope.request) {
            Dispatched::Answer(frame) => frame,
            Dispatched::Tunnel => match tunnel::open(pipe_name) {
                Ok(pipe) => {
                    let reply = Frame::Reply {
                        to: envelope.id,
                        payload: ReplyPayload::TunnelReady,
                    };
                    if write_message(&mut writer, &reply).is_err() {
                        return;
                    }
                    tunnel::run(pipe, reader, writer);
                    return;
                }
                Err(error) => {
                    let _ = write_message(
                        &mut writer,
                        &Frame::Error {
                            to: envelope.id,
                            message: format!("failed to open the control-plane pipe: {error}"),
                        },
                    );
                    continue;
                }
            },
        };
        if write_message(&mut writer, &frame).is_err() {
            return;
        }
    }
}

/// What a request made on a connection comes to.
pub(super) enum Dispatched {
    /// A [`Frame`] reply or error.
    Answer(Frame),
    /// [`Request::OpenControlTunnel`], which the connection's loop opens,
    /// since the tunnel takes the connection over.
    Tunnel,
}
