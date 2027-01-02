//! One client's connection: accepted, its hello checked, its requests read in
//! order and answered.

use std::io::{self, BufReader};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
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
use crate::{process, scenario_windows, session, tunnel};

/// How long a process that runs on may take to take in that it lost the
/// foreground: a bound only, since it reads that with its first messages.
const FOREGROUND_LOSS_TIMEOUT: Duration = Duration::from_secs(5);

/// Gives the program of the Verbatim that runs in the session, if one does:
/// [`session::running_verbatim`], but in a test, which must not depend on
/// whether its machine's user runs one.
pub(super) type Running = fn() -> io::Result<Option<PathBuf>>;

/// One connection's own state, owned by its thread: its number, by which
/// a scenario's recorded windows belong to it ([`scenario_windows`]), and
/// the keys it holds down ([`Request::PressKey`]), with each key's name, in
/// the order they were pressed. Dropped as the connection ends, however it
/// ends, it releases those keys, the last pressed first, so a test or
/// capture that failed with a modifier held never leaves it down, and ends
/// the watch of its scenario's windows
/// ([`scenario_windows::connection_ended`]). First of all it resumes the
/// processes it held still, so that a program never stays frozen after the
/// test that froze it. Its holds of the scenario's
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
    pub(super) still: Vec<process::Suspended>,
    /// Asked which Verbatim runs.
    pub(super) running: Running,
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
        Ok(match process::suspend(pid)? {
            Some(suspended) => {
                self.still.push(suspended);
                KillOutcome::Terminated
            }
            None => KillOutcome::AlreadyExited,
        })
    }

    /// Resumes process `pid`, which this connection suspended, and returns once it has taken in what became of
    /// the foreground meanwhile.
    pub(super) fn let_run(&mut self, pid: u32) -> io::Result<KillOutcome> {
        let held = self.still.iter().position(|still| still.pid() == pid);
        let held = held.ok_or_else(|| {
            io::Error::other(format!("this connection did not suspend process {pid}"))
        })?;
        let outcome = self.still.remove(held).resume()?;
        await_lost_foreground(pid, FOREGROUND_LOSS_TIMEOUT)?;
        Ok(outcome)
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        for still in self.still.drain(..) {
            let pid = still.pid();
            match still.resume() {
                Ok(KillOutcome::Terminated) => {
                    warn!(
                        pid,
                        "a process the connection held still was resumed as it ended"
                    );
                }
                Ok(KillOutcome::AlreadyExited) => {}
                Err(error) => {
                    warn!(pid, %error, "a process the connection held still could not be resumed");
                }
            }
        }
        for (name, key) in self.held.drain(..).rev() {
            match super::input::inject_transition(key, true, None) {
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
    serve_beside(listener, pipe_name, session::running_verbatim);
}

/// [`serve`], which Verbatim runs being what `running` says.
pub(super) fn serve_beside(listener: &TcpListener, pipe_name: &str, running: Running) {
    for incoming in listener.incoming() {
        match incoming {
            Ok(stream) => {
                let pipe_name = pipe_name.to_owned();
                thread::spawn(move || handle_connection(&stream, &pipe_name, running));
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
fn handle_connection(stream: &TcpStream, pipe_name: &str, running: Running) {
    let mut connection = Connection {
        id: NEXT_CONNECTION.fetch_add(1, Ordering::Relaxed),
        held: Vec::new(),
        holds: None,
        follower: None,
        still: Vec::new(),
        running,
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
            let answer = hello(&envelope.request);
            hello_seen = answer.is_ok();
            let written = write_message(&mut writer, &answered(envelope.id, answer));
            if written.is_err() || !hello_seen {
                return;
            }
            continue;
        }

        let frame = match dispatch(&mut connection, envelope.request) {
            Dispatched::Answer(answer) => answered(envelope.id, answer),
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

/// The answer to a connection's first request, which must be a
/// [`Request::Hello`] of this version: after an error the connection closes.
fn hello(request: &Request) -> io::Result<ReplyPayload> {
    let Request::Hello { protocol_version } = request else {
        return Err(io::Error::other(
            "first request on a connection must be Hello",
        ));
    };
    if *protocol_version != AGENT_PROTOCOL_VERSION {
        return Err(io::Error::other(format!(
            "agent speaks protocol version {AGENT_PROTOCOL_VERSION}, client offered {protocol_version}"
        )));
    }
    Ok(ReplyPayload::Hello {
        protocol_version: AGENT_PROTOCOL_VERSION,
    })
}

/// The frame that answers request `id`.
fn answered(id: u64, answer: io::Result<ReplyPayload>) -> Frame {
    match answer {
        Ok(payload) => Frame::Reply { to: id, payload },
        Err(error) => Frame::Error {
            to: id,
            message: error.to_string(),
        },
    }
}

/// What a request made on a connection comes to.
pub(super) enum Dispatched {
    /// What the request asked for, or why not.
    Answer(io::Result<ReplyPayload>),
    /// [`Request::OpenControlTunnel`], which the connection's loop opens,
    /// since the tunnel takes the connection over.
    Tunnel,
}
