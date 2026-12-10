//! A typed host-side client for the test agent's protocol
//! (`verbatim_agent::protocol`).
//!
//! Connects over TCP, completes the agent's `Hello` handshake, and exposes
//! the request vocabulary as plain methods.
//! [`AgentClient::open_control_tunnel`] is the seam into Verbatim's own
//! control plane: it hands the same TCP connection to
//! [`verbatim_control::client::Client`] via the tunnel handoff the agent
//! protocol defines, so from that point on the connection speaks the
//! control protocol instead.
//!
//! Every request that waits on the agent's side (for a window, a process,
//! a file, or an event) is read with a timeout longer than the wait it
//! asks for, so a wait that runs out is answered as such on a live
//! connection, and only an agent that stops answering altogether ends the
//! request with a read timeout.

use std::io::{self, BufReader};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use verbatim_agent::protocol::{
    AGENT_PROTOCOL_VERSION, EventOutcome, FocusedElement, ForegroundInfo, ForegroundOutcome, Frame,
    KillOutcome, KillReach, LaunchEnd, LaunchedProcessEnd, MinimizeOutcome, ProcessDiagnostics,
    ProcessExit, ProcessInfo, ProcessState, ReplyPayload, Request, RequestEnvelope, RunnerLoad,
    SessionInfo, SwitcherItem, TaskbarCommand, UiaRootAnswer, WaitChain, WindowCondition,
    WindowInfo, minimize_all_limit,
};
use verbatim_control::client::Client as ControlClient;
use verbatim_control::protocol::{MessageReader, write_message};

/// Read timeout of a control-plane tunnel that is waiting for the reply
/// to a request, such as `Status`, `DumpFocus` or `DumpRecorder`: every
/// tunnel reads with it from when it opens, and the primary connection
/// always does. It exists only to detect a Verbatim that has hung, so a
/// failure is a named timeout rather than a suite that never ends, and it
/// is the same bound [`AGENT_REPLY_TIMEOUT`] puts on the agent's replies,
/// far above how long any reply takes. A tighter bound would fail a
/// scenario over a reply that is merely slow on a loaded machine, as
/// writing out the flight recorder once was at over two seconds.
pub const CONTROL_REPLY_TIMEOUT: Duration = Duration::from_secs(30);

/// Read timeout of a control-plane tunnel once it is subscribed to frames:
/// how often a reader waiting for speech or events gets the chance to
/// check its own deadline for what it waits for. A read that times out is
/// not a failure by itself. Set by `Scenario::subscribe_events` after its
/// subscribe request, whose reply is read with [`CONTROL_REPLY_TIMEOUT`].
/// The speech collector sets none: its reader thread's read ends when a
/// frame arrives or the collector shuts the connection down.
pub const CONTROL_POLL_INTERVAL: Duration = Duration::from_secs(2);

/// Bounds every reply and write on the agent's own protocol for a request
/// that does not wait, so an agent that stops answering fails the caller's
/// request instead of hanging the suite.
const AGENT_REPLY_TIMEOUT: Duration = Duration::from_secs(30);

/// How much longer than the wait it asked for a waiting request's reply
/// may take: the agent answers when its wait ends, so this only covers
/// the round trip.
const WAIT_REPLY_MARGIN: Duration = Duration::from_secs(10);

/// Cap on establishing the TCP connection itself.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(3);

/// A process the agent launched.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Launched {
    /// Its OS process id.
    pub pid: u32,
    /// Whether Windows let the agent allow it to take the foreground with
    /// its first window, as a program a user starts may.
    pub foreground_allowed: bool,
}

/// A connection to the M2 agent, past its `Hello` handshake.
pub struct AgentClient {
    stream: TcpStream,
    reader: MessageReader<BufReader<TcpStream>>,
    next_id: u64,
}

impl AgentClient {
    /// Connects to the agent at `addr` and completes its `Hello` handshake.
    ///
    /// # Errors
    ///
    /// Returns an error if the connection cannot be established, or the
    /// handshake fails or is refused (a protocol-version mismatch).
    pub fn connect<A: ToSocketAddrs>(addr: A) -> io::Result<Self> {
        let socket_addr = addr
            .to_socket_addrs()?
            .next()
            .ok_or_else(|| io::Error::other("the agent address resolved to no socket address"))?;
        let stream = TcpStream::connect_timeout(&socket_addr, CONNECT_TIMEOUT)?;
        stream.set_read_timeout(Some(AGENT_REPLY_TIMEOUT))?;
        stream.set_write_timeout(Some(AGENT_REPLY_TIMEOUT))?;
        let reader = MessageReader::new(BufReader::new(stream.try_clone()?));
        let mut client = Self {
            stream,
            reader,
            next_id: 1,
        };
        match client.request(Request::Hello {
            protocol_version: AGENT_PROTOCOL_VERSION,
        })? {
            Frame::Reply {
                payload: ReplyPayload::Hello { .. },
                ..
            } => Ok(client),
            Frame::Error { message, .. } => Err(io::Error::other(format!(
                "agent Hello was refused: {message}"
            ))),
            other @ Frame::Reply { .. } => Err(unexpected("Hello", &other)),
        }
    }

    /// Sends one request and waits for its matching reply or error. A
    /// failure to send it or read its answer, a read that times out or a
    /// connection the agent closed, names the request, its id, and the
    /// read timeout, keeping the error's kind.
    fn request(&mut self, request: Request) -> io::Result<Frame> {
        let id = self.next_id;
        self.next_id += 1;
        let envelope = RequestEnvelope { id, request };
        if let Err(error) = write_message(&mut self.stream, &envelope) {
            return Err(io::Error::new(
                error.kind(),
                format!(
                    "could not send {} (request {id}) to the agent: {error}",
                    request_name(&envelope.request)
                ),
            ));
        }
        loop {
            let read: io::Result<Option<Frame>> = self.reader.read();
            let frame = match read {
                Ok(Some(frame)) => frame,
                Ok(None) => {
                    return Err(io::Error::new(
                        io::ErrorKind::UnexpectedEof,
                        format!(
                            "the agent closed the connection before answering {} (request {id})",
                            request_name(&envelope.request)
                        ),
                    ));
                }
                Err(error) => {
                    let timeout = self
                        .reader
                        .get_ref()
                        .get_ref()
                        .read_timeout()
                        .ok()
                        .flatten()
                        .map_or_else(String::new, |timeout| {
                            format!(" within the read timeout of {timeout:?}")
                        });
                    return Err(io::Error::new(
                        error.kind(),
                        format!(
                            "no answer to {} (request {id}) was read from the agent{timeout}: {error}",
                            request_name(&envelope.request)
                        ),
                    ));
                }
            };
            match &frame {
                Frame::Reply { to, .. } | Frame::Error { to, .. } if *to == id => return Ok(frame),
                Frame::Reply { .. } | Frame::Error { .. } => {}
            }
        }
    }

    /// Sends a request that waits on the agent's side for up to `wait`, and
    /// reads its reply with a timeout [`WAIT_REPLY_MARGIN`] longer.
    fn request_waiting(&mut self, request: Request, wait: Duration) -> io::Result<Frame> {
        self.set_read_timeout(wait + WAIT_REPLY_MARGIN)?;
        let frame = self.request(request);
        self.set_read_timeout(AGENT_REPLY_TIMEOUT)?;
        frame
    }

    /// Sets the read timeout of the socket replies are read from: the
    /// reader's own duplicate of the connection's handle, whose timeout is
    /// its own.
    fn set_read_timeout(&self, timeout: Duration) -> io::Result<()> {
        self.reader
            .get_ref()
            .get_ref()
            .set_read_timeout(Some(timeout))
    }

    /// Spawns `command` on the agent's machine, inheriting its interactive
    /// session. `env` is added to, not replacing, the agent's own
    /// environment. `stderr_to`, when set, asks the agent to capture the
    /// child's stdout and stderr into that path (truncated first).
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails or the agent could not spawn
    /// the process.
    pub fn launch_process(
        &mut self,
        command: &str,
        args: &[String],
        working_dir: Option<&str>,
        env: &[(String, String)],
        stderr_to: Option<&str>,
    ) -> io::Result<Launched> {
        self.launch(Request::LaunchProcess {
            command: command.to_owned(),
            args: args.to_vec(),
            working_dir: working_dir.map(str::to_owned),
            env: env.to_vec(),
            stderr_to: stderr_to.map(str::to_owned),
            console_title: None,
            minimized: false,
            withhold_foreground: false,
            ignore_foreign_terminals: false,
            stdin_piped: false,
        })
    }

    /// Launches `command` with `args`, as [`AgentClient::launch_process`]
    /// does with no working directory or environment, its stdout and stderr
    /// captured into `stderr_to` and its standard input a pipe the agent
    /// holds, for [`AgentClient::write_stdin`].
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails or the agent could not spawn
    /// the process.
    pub fn launch_with_stdin(
        &mut self,
        command: &str,
        args: &[String],
        stderr_to: &str,
    ) -> io::Result<Launched> {
        self.launch(Request::LaunchProcess {
            command: command.to_owned(),
            args: args.to_vec(),
            working_dir: None,
            env: Vec::new(),
            stderr_to: Some(stderr_to.to_owned()),
            console_title: None,
            minimized: false,
            withhold_foreground: false,
            ignore_foreign_terminals: false,
            stdin_piped: true,
        })
    }

    /// Launches `command` with `args`, as [`AgentClient::launch_minimized`]
    /// does, its stdout and stderr captured into `output_to` and its
    /// standard input a pipe the agent holds, for
    /// [`AgentClient::write_stdin`]: a program the caller drives by its
    /// standard input, such as `mockapp`.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails or the agent could not spawn
    /// the process.
    pub fn launch_minimized_with_stdin(
        &mut self,
        command: &str,
        args: &[String],
        output_to: &str,
    ) -> io::Result<Launched> {
        self.launch(Request::LaunchProcess {
            command: command.to_owned(),
            args: args.to_vec(),
            working_dir: None,
            env: Vec::new(),
            stderr_to: Some(output_to.to_owned()),
            console_title: None,
            minimized: true,
            withhold_foreground: false,
            ignore_foreign_terminals: false,
            stdin_piped: true,
        })
    }

    /// Writes `text` to the standard input of `pid`, launched with
    /// [`AgentClient::launch_with_stdin`] or
    /// [`AgentClient::launch_minimized_with_stdin`].
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails, including when the process
    /// has no stdin pipe or has exited.
    pub fn write_stdin(&mut self, pid: u32, text: &str) -> io::Result<()> {
        match self.request(Request::WriteStdin {
            pid,
            text: text.to_owned(),
        })? {
            Frame::Reply {
                payload: ReplyPayload::StdinWritten,
                ..
            } => Ok(()),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("WriteStdin", &other))
            }
        }
    }

    /// Launches Verbatim, as [`AgentClient::launch_process`] launches any
    /// program, telling it to ignore entirely every Windows Terminal the
    /// agent did not launch, with the console hosts it runs: the owner's
    /// own, which a Verbatim under test must never read
    /// (`VERBATIM_IGNORE_PIDS`). Answers the launch and the pids of the
    /// processes Verbatim was told to ignore.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails or the agent could not spawn
    /// the process.
    pub fn launch_verbatim(
        &mut self,
        command: &str,
        args: &[String],
        working_dir: &str,
        env: &[(String, String)],
        stderr_to: &str,
    ) -> io::Result<(Launched, Vec<u32>)> {
        self.launch_answer(Request::LaunchProcess {
            command: command.to_owned(),
            args: args.to_vec(),
            working_dir: Some(working_dir.to_owned()),
            env: env.to_vec(),
            stderr_to: Some(stderr_to.to_owned()),
            console_title: None,
            minimized: false,
            withhold_foreground: false,
            ignore_foreign_terminals: true,
            stdin_piped: false,
        })
    }

    /// Launches `command` with `args`, as [`AgentClient::launch_process`]
    /// does, its first window opening minimized and inactive, for the
    /// caller to bring forward once it is ready.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails or the agent could not spawn
    /// the process.
    pub fn launch_minimized(&mut self, command: &str, args: &[String]) -> io::Result<Launched> {
        self.launch(Request::LaunchProcess {
            command: command.to_owned(),
            args: args.to_vec(),
            working_dir: None,
            env: Vec::new(),
            stderr_to: None,
            console_title: None,
            minimized: true,
            withhold_foreground: false,
            ignore_foreign_terminals: false,
            stdin_piped: false,
        })
    }

    /// Launches `command` with `args`, as [`AgentClient::launch_process`]
    /// does, its first window opening as the program opens it, without the
    /// agent's right to take the foreground: for a program the caller
    /// brings forward itself, which takes the foreground by another's right
    /// or not at all.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails or the agent could not spawn
    /// the process.
    pub fn launch_without_foreground_right(
        &mut self,
        command: &str,
        args: &[String],
    ) -> io::Result<Launched> {
        self.launch(Request::LaunchProcess {
            command: command.to_owned(),
            args: args.to_vec(),
            working_dir: None,
            env: Vec::new(),
            stderr_to: None,
            console_title: None,
            minimized: false,
            withhold_foreground: true,
            ignore_foreign_terminals: false,
            stdin_piped: false,
        })
    }

    /// Launches the console program `command` with `args`, as
    /// [`AgentClient::launch_process`] does, its console window titled
    /// `title` from its first frame and opening minimized and inactive, for
    /// the caller to bring forward once it is ready. The console host is
    /// not allowed the foreground: given the agent's right, it took the
    /// foreground by itself before its shell had started, while its title
    /// still had the "Administrator: " prefix on an elevated runner, and the
    /// caller's bring-forward was then a repeat Verbatim did not announce.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails or the agent could not spawn
    /// the process.
    pub fn launch_console(
        &mut self,
        command: &str,
        args: &[String],
        title: &str,
    ) -> io::Result<Launched> {
        self.launch(Request::LaunchProcess {
            command: command.to_owned(),
            args: args.to_vec(),
            working_dir: None,
            env: Vec::new(),
            stderr_to: None,
            console_title: Some(title.to_owned()),
            minimized: true,
            withhold_foreground: true,
            ignore_foreign_terminals: false,
            stdin_piped: false,
        })
    }

    /// Sends a launch request and reads its reply.
    fn launch(&mut self, request: Request) -> io::Result<Launched> {
        self.launch_answer(request).map(|(launched, _)| launched)
    }

    /// Sends a launch request and reads its reply, with the pids of the
    /// processes the launched program was told to ignore.
    fn launch_answer(&mut self, request: Request) -> io::Result<(Launched, Vec<u32>)> {
        match self.request(request)? {
            Frame::Reply {
                payload:
                    ReplyPayload::Launched {
                        pid,
                        foreground_allowed,
                        ignored,
                    },
                ..
            } => Ok((
                Launched {
                    pid,
                    foreground_allowed,
                },
                ignored,
            )),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("LaunchProcess", &other))
            }
        }
    }

    /// Terminates `pid` on the agent's machine, with everything in its job when the
    /// agent launched it.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails.
    pub fn kill_process(&mut self, pid: u32) -> io::Result<KillOutcome> {
        self.kill(pid, KillReach::Job)
    }

    /// Ends process `pid` alone: a launch's job is left running, for the
    /// harness to wait on what the process's end lets finish.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails.
    pub fn kill_process_alone(&mut self, pid: u32) -> io::Result<KillOutcome> {
        self.kill(pid, KillReach::ProcessAlone)
    }

    fn kill(&mut self, pid: u32, reach: KillReach) -> io::Result<KillOutcome> {
        match self.request(Request::KillProcess { pid, reach })? {
            Frame::Reply {
                payload: ReplyPayload::Killed(outcome),
                ..
            } => Ok(outcome),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("KillProcess", &other))
            }
        }
    }

    /// Ends launch `pid` at cleanup through the agent's own handles: waits
    /// up to `wait` for it to exit, and if it still runs, ends its job and
    /// waits up to `ended_wait` for it to go. A pid the agent no longer holds a
    /// launch for is reported exited, never opened afresh, so a reused pid
    /// is never ended.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails.
    pub fn end_launch(
        &mut self,
        pid: u32,
        wait: Duration,
        ended_wait: Duration,
    ) -> io::Result<LaunchEnd> {
        match self.request_waiting(
            Request::EndLaunch {
                pid,
                wait_ms: millis(wait),
                ended_wait_ms: millis(ended_wait),
            },
            wait.saturating_add(ended_wait),
        )? {
            Frame::Reply {
                payload: ReplyPayload::LaunchEnd(end),
                ..
            } => Ok(end),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("EndLaunch", &other))
            }
        }
    }

    /// Ends process `pid` alone, and waits up to `timeout` for it to go,
    /// only when it is in the job of a program the agent launched, so the
    /// run started it; any other process is left running
    /// ([`Request::EndLaunchedProcess`]).
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails.
    pub fn end_launched_process(
        &mut self,
        pid: u32,
        timeout: Duration,
    ) -> io::Result<LaunchedProcessEnd> {
        match self.request_waiting(
            Request::EndLaunchedProcess {
                pid,
                timeout_ms: millis(timeout),
            },
            timeout,
        )? {
            Frame::Reply {
                payload: ReplyPayload::LaunchedProcessEnd(end),
                ..
            } => Ok(end),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("EndLaunchedProcess", &other))
            }
        }
    }

    /// Ends every process the agent launched that is still running, by its
    /// own handle, waits up to `timeout` for every process of the jobs it
    /// ended to have exited, and returns how many were running.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails, including when processes it
    /// ended are still running once the wait runs out.
    pub fn end_launched(&mut self, timeout: Duration) -> io::Result<u32> {
        match self.request_waiting(
            Request::EndLaunched {
                timeout_ms: millis(timeout),
            },
            timeout,
        )? {
            Frame::Reply {
                payload: ReplyPayload::EndedLaunched { ended },
                ..
            } => Ok(ended),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("EndLaunched", &other))
            }
        }
    }

    /// The processes whose parent is `pid`.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails.
    pub fn child_processes(&mut self, pid: u32) -> io::Result<Vec<ProcessInfo>> {
        match self.request(Request::ChildProcesses { pid })? {
            Frame::Reply {
                payload: ReplyPayload::Processes { processes },
                ..
            } => Ok(processes),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("ChildProcesses", &other))
            }
        }
    }

    /// The processes that have exited in the job of `pid`, which the agent
    /// launched, oldest first.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails.
    pub fn job_exits(&mut self, pid: u32) -> io::Result<Vec<ProcessExit>> {
        match self.request(Request::JobExits { pid })? {
            Frame::Reply {
                payload: ReplyPayload::Exits { exits },
                ..
            } => Ok(exits),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("JobExits", &other))
            }
        }
    }

    /// Brings `window` to the foreground without injecting input, and
    /// returns the window in front or the step that failed.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails.
    pub fn set_foreground(&mut self, window: u64) -> io::Result<ForegroundOutcome> {
        match self.request(Request::SetForeground { window })? {
            Frame::Reply {
                payload: ReplyPayload::Foreground(outcome),
                ..
            } => Ok(outcome),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("SetForeground", &other))
            }
        }
    }

    /// Asks `window` UI Automation's first question, `WM_GETOBJECT` for
    /// `UiaRootObjectId`, and waits up to `timeout` for its thread to
    /// answer; returns the answer or why there was none.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails.
    pub fn wait_for_uia_answer(
        &mut self,
        window: u64,
        timeout: Duration,
    ) -> io::Result<UiaRootAnswer> {
        match self.request_waiting(
            Request::WaitForUiaAnswer {
                window,
                timeout_ms: millis(timeout),
            },
            timeout,
        )? {
            Frame::Reply {
                payload: ReplyPayload::UiaRoot(answer),
                ..
            } => Ok(answer),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("WaitForUiaAnswer", &other))
            }
        }
    }

    /// Waits up to `timeout`, on window events, for `condition`, and
    /// returns whether it held and the desktop then.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails.
    pub fn wait_for_window(
        &mut self,
        condition: WindowCondition,
        timeout: Duration,
    ) -> io::Result<(bool, ForegroundInfo)> {
        match self.request_waiting(
            Request::WaitForWindow {
                condition,
                timeout_ms: millis(timeout),
            },
            timeout,
        )? {
            Frame::Reply {
                payload: ReplyPayload::WindowState { met, desktop },
                ..
            } => Ok((met, desktop)),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("WaitForWindow", &other))
            }
        }
    }

    /// Minimizes every window, as Show Desktop does, waits up to `timeout`
    /// for every window that can be minimized to be, then up to `timeout`
    /// again for the desktop to hold the foreground; returns what became
    /// of the taskbar's command, the desktop in front or the step that
    /// failed, and the desktop. The reply is read with a timeout derived
    /// from the agent's longest answer ([`minimize_all_limit`]).
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails.
    pub fn minimize_all(
        &mut self,
        timeout: Duration,
    ) -> io::Result<(TaskbarCommand, MinimizeOutcome, ForegroundInfo)> {
        match self.request_waiting(
            Request::MinimizeAll {
                timeout_ms: millis(timeout),
            },
            minimize_all_limit(timeout),
        )? {
            Frame::Reply {
                payload:
                    ReplyPayload::Minimized {
                        taskbar,
                        outcome,
                        desktop,
                    },
                ..
            } => Ok((taskbar, outcome, desktop)),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("MinimizeAll", &other))
            }
        }
    }

    /// Waits up to `timeout` for `pid` to exit, and reports whether it is
    /// still running.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails.
    pub fn wait_for_exit(&mut self, pid: u32, timeout: Duration) -> io::Result<ProcessState> {
        match self.request_waiting(
            Request::WaitForExit {
                pid,
                timeout_ms: millis(timeout),
            },
            timeout,
        )? {
            Frame::Reply {
                payload: ReplyPayload::ProcessStatus(state),
                ..
            } => Ok(state),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("WaitForExit", &other))
            }
        }
    }

    /// Waits up to `timeout` for every process in the job of `pid`, which
    /// the agent launched, to have exited, and returns every exit in the
    /// job, oldest first.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails, naming the processes still
    /// running when the wait ran out.
    pub fn wait_for_job_empty(
        &mut self,
        pid: u32,
        timeout: Duration,
    ) -> io::Result<Vec<ProcessExit>> {
        match self.request_waiting(
            Request::WaitForJobEmpty {
                pid,
                timeout_ms: millis(timeout),
            },
            timeout,
        )? {
            Frame::Reply {
                payload: ReplyPayload::Exits { exits },
                ..
            } => Ok(exits),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("WaitForJobEmpty", &other))
            }
        }
    }

    /// Takes the Windows Terminal windows shown since the last call by
    /// processes the agent did not launch; the first call starts the watch
    /// and returns none.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails.
    pub fn take_foreign_terminal_windows(&mut self) -> io::Result<Vec<WindowInfo>> {
        match self.request(Request::TakeForeignTerminalWindows)? {
            Frame::Reply {
                payload: ReplyPayload::TerminalWindows { windows },
                ..
            } => Ok(windows),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("TakeForeignTerminalWindows", &other))
            }
        }
    }

    /// Waits up to `timeout`, on changes in its folder, for `path` to exist.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails.
    pub fn wait_for_file(&mut self, path: &str, timeout: Duration) -> io::Result<bool> {
        match self.request_waiting(
            Request::WaitForFile {
                path: path.to_owned(),
                timeout_ms: millis(timeout),
            },
            timeout,
        )? {
            Frame::Reply {
                payload: ReplyPayload::FileExists { exists },
                ..
            } => Ok(exists),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("WaitForFile", &other))
            }
        }
    }

    /// Creates the named event `name`, not yet set, for a process launched
    /// later to set.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails.
    pub fn create_event(&mut self, name: &str) -> io::Result<()> {
        match self.request(Request::CreateEvent {
            name: name.to_owned(),
        })? {
            Frame::Reply {
                payload: ReplyPayload::EventCreated,
                ..
            } => Ok(()),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("CreateEvent", &other))
            }
        }
    }

    /// Waits up to `timeout` for the event `name` to be set, or `pid` to
    /// exit first.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails.
    pub fn wait_for_event(
        &mut self,
        name: &str,
        pid: u32,
        timeout: Duration,
    ) -> io::Result<EventOutcome> {
        match self.request_waiting(
            Request::WaitForEvent {
                name: name.to_owned(),
                pid,
                timeout_ms: millis(timeout),
            },
            timeout,
        )? {
            Frame::Reply {
                payload: ReplyPayload::EventWait(outcome),
                ..
            } => Ok(outcome),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("WaitForEvent", &other))
            }
        }
    }

    /// The focused element as UI Automation reports it to the agent, read
    /// independently of Verbatim.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails.
    pub fn focused_element(&mut self) -> io::Result<FocusedElement> {
        match self.request(Request::FocusedElement)? {
            Frame::Reply {
                payload: ReplyPayload::Focused(element),
                ..
            } => Ok(element),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("FocusedElement", &other))
            }
        }
    }

    /// Focuses the foreground window's element whose UI Automation
    /// identifier is `automation_id`, injecting no input, and returns how
    /// many children it has.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails.
    pub fn focus_by_automation_id(&mut self, automation_id: &str) -> io::Result<u32> {
        match self.request(Request::FocusByAutomationId {
            automation_id: automation_id.to_owned(),
        })? {
            Frame::Reply {
                payload: ReplyPayload::Children { count },
                ..
            } => Ok(count),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("FocusByAutomationId", &other))
            }
        }
    }

    /// The name of the foreground window's element whose UI Automation
    /// identifier is `automation_id`, as the agent reads it through UI
    /// Automation, independently of Verbatim, without focusing it.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails.
    pub fn name_by_automation_id(&mut self, automation_id: &str) -> io::Result<String> {
        match self.request(Request::NameByAutomationId {
            automation_id: automation_id.to_owned(),
        })? {
            Frame::Reply {
                payload: ReplyPayload::Name { name },
                ..
            } => Ok(name),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("NameByAutomationId", &other))
            }
        }
    }

    /// Of the first element the focused element controls (its UI
    /// Automation `ControllerFor` relation), the set size its first child
    /// reports (`SizeOfSet`) and the names of its first `names` children, as the agent reads them through UI
    /// Automation, independently of Verbatim.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails.
    pub fn controlled_items(&mut self, names: u32) -> io::Result<(u32, Vec<String>)> {
        match self.request(Request::ControlledItems { names })? {
            Frame::Reply {
                payload: ReplyPayload::ControlledItems { count, names },
                ..
            } => Ok((count, names)),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("ControlledItems", &other))
            }
        }
    }

    /// Whether the lock key `key` (such as `scrolllock`) is on, as the
    /// agent reads it, independently of Verbatim.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails.
    pub fn key_toggled(&mut self, key: &str) -> io::Result<bool> {
        match self.request(Request::KeyToggled {
            key: key.to_owned(),
        })? {
            Frame::Reply {
                payload: ReplyPayload::KeyToggled { on },
                ..
            } => Ok(on),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("KeyToggled", &other))
            }
        }
    }

    /// Whether Windows' screen reader flag is set, as the agent reads it,
    /// independently of Verbatim.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails.
    pub fn screen_reader_flag(&mut self) -> io::Result<bool> {
        match self.request(Request::ScreenReaderFlag)? {
            Frame::Reply {
                payload: ReplyPayload::ScreenReaderFlag { on },
                ..
            } => Ok(on),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("ScreenReaderFlag", &other))
            }
        }
    }

    /// The local time, without seconds, and date, in the long format, each
    /// in the user's locale formats, read once the minute has turned when
    /// the next minute is due within `turn_within`.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails.
    pub fn local_clock(&mut self, turn_within: Duration) -> io::Result<(String, String)> {
        match self.request_waiting(
            Request::LocalClock {
                turn_within_ms: millis(turn_within),
            },
            turn_within,
        )? {
            Frame::Reply {
                payload: ReplyPayload::LocalClock { time, date },
                ..
            } => Ok((time, date)),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("LocalClock", &other))
            }
        }
    }

    /// Waits up to `timeout` for a process of `image`, not one of `known`,
    /// to be running in the job of `pid`, which the agent launched, and
    /// returns its pid.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails, including when none joined.
    pub fn wait_for_job_process(
        &mut self,
        pid: u32,
        image: &str,
        known: &[u32],
        timeout: Duration,
    ) -> io::Result<u32> {
        match self.request_waiting(
            Request::WaitForJobProcess {
                pid,
                image: image.to_owned(),
                known: known.to_vec(),
                timeout_ms: millis(timeout),
            },
            timeout,
        )? {
            Frame::Reply {
                payload: ReplyPayload::Joined { pid },
                ..
            } => Ok(pid),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("WaitForJobProcess", &other))
            }
        }
    }

    /// The screen position of the character on `line` at `column`, both
    /// from zero, of the focused Win32 edit control, as the control gives
    /// it.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails.
    pub fn edit_character_position(&mut self, line: u32, column: u32) -> io::Result<(i32, i32)> {
        match self.request(Request::EditCharacterPosition { line, column })? {
            Frame::Reply {
                payload: ReplyPayload::Position { x, y },
                ..
            } => Ok((x, y)),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("EditCharacterPosition", &other))
            }
        }
    }

    /// The screen position of the character on `line` at `column`, both
    /// from zero, of the focused UI Automation element's text.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails.
    pub fn uia_character_position(&mut self, line: u32, column: u32) -> io::Result<(i32, i32)> {
        match self.request(Request::UiaCharacterPosition { line, column })? {
            Frame::Reply {
                payload: ReplyPayload::Position { x, y },
                ..
            } => Ok((x, y)),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("UiaCharacterPosition", &other))
            }
        }
    }

    /// Every item of the open Alt+Tab switcher's list, in the list's
    /// order ([`Request::SwitcherItems`]), once an item of it has the
    /// focus, waited for up to `timeout`.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails.
    pub fn switcher_items(&mut self, timeout: Duration) -> io::Result<Vec<SwitcherItem>> {
        match self.request_waiting(
            Request::SwitcherItems {
                timeout_ms: millis(timeout),
            },
            timeout,
        )? {
            Frame::Reply {
                payload: ReplyPayload::SwitcherItems { items },
                ..
            } => Ok(items),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("SwitcherItems", &other))
            }
        }
    }

    /// Waits up to `timeout` for the last line the focused UI Automation
    /// element shows to be `line` ([`Request::WaitForLastShownLine`]), and
    /// returns whether it was and the last line read.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails.
    pub fn wait_for_last_shown_line(
        &mut self,
        line: &str,
        timeout: Duration,
    ) -> io::Result<(bool, String)> {
        match self.request_waiting(
            Request::WaitForLastShownLine {
                line: line.to_owned(),
                timeout_ms: millis(timeout),
            },
            timeout,
        )? {
            Frame::Reply {
                payload: ReplyPayload::LastShownLine { met, last },
                ..
            } => Ok((met, last)),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("WaitForLastShownLine", &other))
            }
        }
    }

    /// Where the caret is in the focused element's text
    /// ([`Request::CaretOffset`]), once it is `want` or `timeout` has
    /// passed.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails.
    pub fn caret_offset(&mut self, want: u32, timeout: Duration) -> io::Result<u32> {
        let request = Request::CaretOffset {
            want,
            timeout_ms: millis(timeout),
        };
        match self.request_waiting(request, timeout)? {
            Frame::Reply {
                payload: ReplyPayload::CaretOffset { offset },
                ..
            } => Ok(offset),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("CaretOffset", &other))
            }
        }
    }

    /// The name of the element with the focus, once it is `name` or
    /// `timeout` has passed ([`Request::FocusNamed`]).
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails.
    pub fn focus_named(&mut self, name: &str, timeout: Duration) -> io::Result<String> {
        let request = Request::FocusNamed {
            name: name.to_owned(),
            timeout_ms: millis(timeout),
        };
        match self.request_waiting(request, timeout)? {
            Frame::Reply {
                payload: ReplyPayload::FocusNamed { name },
                ..
            } => Ok(name),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("FocusNamed", &other))
            }
        }
    }

    /// Closes, through each tab's own close button, every tab of the Notepad
    /// window `window`, while it is still the window found, that has no
    /// file, no unsaved change and no text, waiting up to `timeout` for
    /// each to go, and returns how many it closed
    /// ([`Request::CloseEmptyUntitledTabs`]).
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails, or a tab did not go.
    pub fn close_empty_untitled_tabs(
        &mut self,
        window: &WindowInfo,
        timeout: Duration,
    ) -> io::Result<u32> {
        let request = Request::CloseEmptyUntitledTabs {
            window: window.window,
            pid: window.pid,
            class: window.class.clone(),
            timeout_ms: millis(timeout),
        };
        match self.request_waiting(request, timeout)? {
            Frame::Reply {
                payload: ReplyPayload::TabsClosed { closed },
                ..
            } => Ok(closed),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("CloseEmptyUntitledTabs", &other))
            }
        }
    }

    /// The agent's machine's foreground window and visible top-level windows.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails.
    pub fn foreground_info(&mut self) -> io::Result<ForegroundInfo> {
        match self.request(Request::ForegroundInfo)? {
            Frame::Reply {
                payload: ReplyPayload::ForegroundInfo(info),
                ..
            } => Ok(info),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("ForegroundInfo", &other))
            }
        }
    }

    /// The wait chains of the threads owning `windows`, and of the threads
    /// of `pids` ([`Request::WaitChains`]).
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails.
    pub fn wait_chains(&mut self, windows: Vec<u64>, pids: Vec<u32>) -> io::Result<Vec<WaitChain>> {
        match self.request(Request::WaitChains { windows, pids })? {
            Frame::Reply {
                payload: ReplyPayload::WaitChains { chains },
                ..
            } => Ok(chains),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("WaitChains", &other))
            }
        }
    }

    /// The processor time, modules and a minidump, written to `dump_path`
    /// on the agent's machine, of process `pid`, read within `timeout`
    /// ([`Request::ProcessDiagnostics`]).
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails, or the agent does not read
    /// them in time.
    pub fn process_diagnostics(
        &mut self,
        pid: u32,
        dump_path: &str,
        timeout: Duration,
    ) -> io::Result<ProcessDiagnostics> {
        match self.request_waiting(
            Request::ProcessDiagnostics {
                pid,
                dump_path: dump_path.to_owned(),
                timeout_ms: u64::try_from(timeout.as_millis()).unwrap_or(u64::MAX),
            },
            timeout,
        )? {
            Frame::Reply {
                payload: ReplyPayload::ProcessDiagnostics(read),
                ..
            } => Ok(read),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("ProcessDiagnostics", &other))
            }
        }
    }

    /// The machine's load, its processor and disk figures sampled over
    /// `interval`, answered within `timeout` with each part not read by
    /// then saying so ([`Request::RunnerLoad`]).
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails.
    pub fn runner_load(&mut self, interval: Duration, timeout: Duration) -> io::Result<RunnerLoad> {
        let milliseconds =
            |duration: Duration| u64::try_from(duration.as_millis()).unwrap_or(u64::MAX);
        match self.request_waiting(
            Request::RunnerLoad {
                interval_ms: milliseconds(interval),
                timeout_ms: milliseconds(timeout),
            },
            timeout,
        )? {
            Frame::Reply {
                payload: ReplyPayload::RunnerLoad(load),
                ..
            } => Ok(load),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("RunnerLoad", &other))
            }
        }
    }

    /// Asks every shown top-level window of process `pid`, which must be
    /// in the job of a program the agent launched, to close, waiting up to
    /// `timeout`, on window events, for them to go, whatever their titles
    /// ([`Request::CloseProcessWindows`]). Returns those still open, as
    /// they were when the wait ended.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails or is refused.
    pub fn close_process_windows(
        &mut self,
        pid: u32,
        timeout: Duration,
    ) -> io::Result<Vec<WindowInfo>> {
        match self.request_waiting(
            Request::CloseProcessWindows {
                pid,
                timeout_ms: millis(timeout),
            },
            timeout,
        )? {
            Frame::Reply {
                payload: ReplyPayload::WindowsClosed { remaining },
                ..
            } => Ok(remaining),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("CloseProcessWindows", &other))
            }
        }
    }

    /// Asks every visible top-level window whose title contains
    /// `title_contains` to close, waiting up to `timeout`, on window events,
    /// for them to go. Returns those still open, as they were when the
    /// wait ended.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails.
    pub fn close_windows(
        &mut self,
        title_contains: &str,
        timeout: Duration,
    ) -> io::Result<Vec<WindowInfo>> {
        match self.request_waiting(
            Request::CloseWindows {
                title_contains: title_contains.to_owned(),
                timeout_ms: millis(timeout),
            },
            timeout,
        )? {
            Frame::Reply {
                payload: ReplyPayload::WindowsClosed { remaining },
                ..
            } => Ok(remaining),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("CloseWindows", &other))
            }
        }
    }

    /// Asks `window` to close by its handle, while it is still shown and
    /// owned by the process and class it was found with, whatever its title
    /// has become, waiting up to `timeout`, on window events, for it to go.
    /// Returns the window, as it was when the wait ended, when it has not
    /// gone.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails.
    pub fn close_window(
        &mut self,
        window: &WindowInfo,
        timeout: Duration,
    ) -> io::Result<Option<WindowInfo>> {
        match self.request_waiting(
            Request::CloseWindow {
                window: window.window,
                pid: window.pid,
                class: window.class.clone(),
                timeout_ms: millis(timeout),
            },
            timeout,
        )? {
            Frame::Reply {
                payload: ReplyPayload::WindowsClosed { remaining },
                ..
            } => Ok(remaining.into_iter().next()),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("CloseWindow", &other))
            }
        }
    }

    /// Records every top-level window on the agent's machine as the baseline of the
    /// scenario about to start, on this connection, and returns how many
    /// there are.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails, including while another
    /// scenario's baseline is held or an abandoned scenario's windows are
    /// not yet closed.
    pub fn record_windows(&mut self) -> io::Result<u32> {
        match self.request(Request::RecordWindows)? {
            Frame::Reply {
                payload: ReplyPayload::WindowsRecorded { count },
                ..
            } => Ok(count),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("RecordWindows", &other))
            }
        }
    }

    /// Waits up to `timeout`, on window events, for every shown window not
    /// in this connection's baseline to be gone, and returns those still
    /// shown; the agent closes none.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails, including when this
    /// connection recorded no baseline.
    pub fn wait_for_new_windows_gone(&mut self, timeout: Duration) -> io::Result<Vec<WindowInfo>> {
        match self.request_waiting(
            Request::WaitForNewWindowsGone {
                timeout_ms: millis(timeout),
            },
            timeout,
        )? {
            Frame::Reply {
                payload: ReplyPayload::NewWindows { remaining },
                ..
            } => Ok(remaining),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("WaitForNewWindowsGone", &other))
            }
        }
    }

    /// Closes, by handle, the windows an abandoned scenario left, waiting up
    /// to `timeout` for a scenario still watched on another connection to
    /// end and then up to `timeout` for the windows to go. Returns the
    /// windows found and asked to close, and those still shown.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails, including when another
    /// connection's scenario is still watched after `timeout`.
    pub fn close_abandoned_windows(
        &mut self,
        timeout: Duration,
    ) -> io::Result<(Vec<WindowInfo>, Vec<WindowInfo>)> {
        match self.request_waiting(
            Request::CloseAbandonedWindows {
                timeout_ms: millis(timeout),
            },
            timeout * 2,
        )? {
            Frame::Reply {
                payload: ReplyPayload::AbandonedWindows { found, remaining },
                ..
            } => Ok((found, remaining)),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("CloseAbandonedWindows", &other))
            }
        }
    }

    /// Writes a small file on the agent's machine, creating or replacing it.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails.
    pub fn write_file(&mut self, path: &str, contents: &[u8]) -> io::Result<()> {
        match self.request(Request::WriteFile {
            path: path.to_owned(),
            data_base64: STANDARD.encode(contents),
        })? {
            Frame::Reply {
                payload: ReplyPayload::FileWritten,
                ..
            } => Ok(()),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("WriteFile", &other))
            }
        }
    }

    /// Deletes a file on the agent's machine; one already gone is not an error.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails.
    pub fn delete_file(&mut self, path: &str) -> io::Result<()> {
        match self.request(Request::DeleteFile {
            path: path.to_owned(),
        })? {
            Frame::Reply {
                payload: ReplyPayload::FileDeleted,
                ..
            } => Ok(()),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("DeleteFile", &other))
            }
        }
    }

    /// Injects real OS key strokes on the agent's machine, each a plus-joined
    /// combination such as `shift+tab`, each numbered for the harness's
    /// barrier. Returns the last stroke's number.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails, including when a key name is
    /// unknown, in which case nothing was sent.
    pub fn send_keys(&mut self, keys: &[String]) -> io::Result<u64> {
        match self.request(Request::SendKeys {
            keys: keys.to_vec(),
        })? {
            Frame::Reply {
                payload: ReplyPayload::KeysSent { input },
                ..
            } => Ok(input),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("SendKeys", &other))
            }
        }
    }

    /// Presses `key`, one key such as `control`, down on the agent's machine and
    /// leaves it down until [`AgentClient::release_key`] releases it, or
    /// the connection ends, when the agent releases it. Numbered for the
    /// harness's barrier; returns its number.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails, including when the key name
    /// is unknown or the key is already held on this connection.
    pub fn press_key(&mut self, key: &str) -> io::Result<u64> {
        match self.request(Request::PressKey {
            key: key.to_owned(),
        })? {
            Frame::Reply {
                payload: ReplyPayload::KeysSent { input },
                ..
            } => Ok(input),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("PressKey", &other))
            }
        }
    }

    /// Releases `key`, which [`AgentClient::press_key`] pressed on this
    /// connection. Numbered for the harness's barrier; returns its number.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails, including when the key is not
    /// held on this connection.
    pub fn release_key(&mut self, key: &str) -> io::Result<u64> {
        match self.request(Request::ReleaseKey {
            key: key.to_owned(),
        })? {
            Frame::Reply {
                payload: ReplyPayload::KeysSent { input },
                ..
            } => Ok(input),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("ReleaseKey", &other))
            }
        }
    }

    /// Types `text` on the agent's machine as real key presses, each character mapped
    /// to its key and shift state in the foreground window's keyboard
    /// layout and numbered for the harness's barrier. Returns the last
    /// character's number.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails, including when a character
    /// cannot be typed in that layout, in which case nothing was typed.
    pub fn type_text(&mut self, text: &str) -> io::Result<u64> {
        match self.request(Request::TypeText {
            text: text.to_owned(),
        })? {
            Frame::Reply {
                payload: ReplyPayload::TextTyped { input },
                ..
            } => Ok(input),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("TypeText", &other))
            }
        }
    }

    /// Injects `keys` as [`AgentClient::send_keys`] does, one stroke every
    /// `interval_ms` (`Request::SendKeysPaced`), for a measurement
    /// workload's rate of key presses. Returns the last stroke's number.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails, including when a key name is
    /// unknown, in which case nothing was sent.
    pub fn send_keys_paced(&mut self, keys: &[String], interval_ms: u32) -> io::Result<u64> {
        let wait = Duration::from_millis(u64::from(interval_ms) * keys.len() as u64);
        match self.request_waiting(
            Request::SendKeysPaced {
                keys: keys.to_vec(),
                interval_ms,
            },
            wait,
        )? {
            Frame::Reply {
                payload: ReplyPayload::KeysSent { input },
                ..
            } => Ok(input),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("SendKeysPaced", &other))
            }
        }
    }

    /// Holds `key` down with auto-repeat (`Request::RepeatKey`): its press,
    /// `repeats` more presses, the first `delay_ms` after it and then
    /// `interval_ms` apart, and its release `interval_ms` after the last.
    /// Returns the release's number.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails, including when the key name
    /// is unknown, in which case nothing was sent.
    pub fn repeat_key(
        &mut self,
        key: &str,
        delay_ms: u32,
        interval_ms: u32,
        repeats: u32,
    ) -> io::Result<u64> {
        let wait = Duration::from_millis(u64::from(delay_ms + interval_ms * repeats));
        match self.request_waiting(
            Request::RepeatKey {
                key: key.to_owned(),
                delay_ms,
                interval_ms,
                repeats,
            },
            wait,
        )? {
            Frame::Reply {
                payload: ReplyPayload::KeysSent { input },
                ..
            } => Ok(input),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("RepeatKey", &other))
            }
        }
    }

    /// Types `text` as [`AgentClient::type_text`] does, one character
    /// every `interval_ms` (`Request::TypeTextPaced`), for a measurement
    /// workload's typing rate. Returns the last character's number.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails, including when a character
    /// cannot be typed in that layout, in which case nothing was typed.
    pub fn type_text_paced(&mut self, text: &str, interval_ms: u32) -> io::Result<u64> {
        let wait = Duration::from_millis(u64::from(interval_ms) * text.chars().count() as u64);
        match self.request_waiting(
            Request::TypeTextPaced {
                text: text.to_owned(),
                interval_ms,
            },
            wait,
        )? {
            Frame::Reply {
                payload: ReplyPayload::TextTyped { input },
                ..
            } => Ok(input),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("TypeTextPaced", &other))
            }
        }
    }

    /// Asks the agent for its own session diagnostics — whether it is
    /// running in an interactive window station, the classic "session 0"
    /// check.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails.
    pub fn session_info(&mut self) -> io::Result<SessionInfo> {
        match self.request(Request::SessionInfo)? {
            Frame::Reply {
                payload: ReplyPayload::SessionInfo(info),
                ..
            } => Ok(info),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("SessionInfo", &other))
            }
        }
    }

    /// Reads a small file's contents from the agent's machine.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails or the reply is not valid
    /// base64.
    pub fn read_file(&mut self, path: &str) -> io::Result<Vec<u8>> {
        match self.request(Request::ReadFile {
            path: path.to_owned(),
        })? {
            Frame::Reply {
                payload: ReplyPayload::FileContents { data_base64 },
                ..
            } => STANDARD.decode(data_base64).map_err(io::Error::other),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("ReadFile", &other))
            }
        }
    }

    /// Reads a file on the agent's machine of any size, in chunks, into `to` on this machine;
    /// `to` appears only once the whole file has been copied.
    ///
    /// # Errors
    ///
    /// Returns an error if a request fails, a reply is not valid base64, or
    /// `to` cannot be written.
    pub fn copy_file(&mut self, path: &str, to: &std::path::Path) -> io::Result<()> {
        // Written beside `to` and renamed once complete, so a failed copy
        // never leaves a partial file under the final name.
        let mut partial = to.as_os_str().to_owned();
        partial.push(".part");
        let partial = std::path::PathBuf::from(partial);
        self.copy_into(path, &mut std::fs::File::create(&partial)?)?;
        std::fs::rename(&partial, to)
    }

    /// The whole of a file on the agent's machine, of any size, read in
    /// chunks as [`AgentClient::copy_file`] reads it.
    ///
    /// # Errors
    ///
    /// Returns an error if a request fails or the file cannot be read.
    pub fn read_whole_file(&mut self, path: &str) -> io::Result<Vec<u8>> {
        let mut contents = Vec::new();
        self.copy_into(path, &mut contents)?;
        Ok(contents)
    }

    fn copy_into(&mut self, path: &str, out: &mut impl io::Write) -> io::Result<()> {
        let mut offset = 0u64;
        loop {
            let chunk = match self.request(Request::ReadFileChunk {
                path: path.to_owned(),
                offset,
            })? {
                Frame::Reply {
                    payload: ReplyPayload::FileContents { data_base64 },
                    ..
                } => STANDARD.decode(data_base64).map_err(io::Error::other)?,
                other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                    return Err(unexpected("ReadFileChunk", &other));
                }
            };
            if chunk.is_empty() {
                return Ok(());
            }
            out.write_all(&chunk)?;
            offset += chunk.len() as u64;
        }
    }

    /// Lists the names of the files directly inside a directory on the agent's machine.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails or the directory cannot be
    /// read.
    pub fn list_files(&mut self, path: &str) -> io::Result<Vec<String>> {
        match self.request(Request::ListFiles {
            path: path.to_owned(),
        })? {
            Frame::Reply {
                payload: ReplyPayload::FileNames { names },
                ..
            } => Ok(names),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("ListFiles", &other))
            }
        }
    }

    /// Lists the names of the folders directly inside `path` on the agent's machine.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails.
    pub fn list_folders(&mut self, path: &str) -> io::Result<Vec<String>> {
        match self.request(Request::ListFolders {
            path: path.to_owned(),
        })? {
            Frame::Reply {
                payload: ReplyPayload::FileNames { names },
                ..
            } => Ok(names),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("ListFolders", &other))
            }
        }
    }

    /// Deletes a folder and everything in it on the agent's machine; one already gone
    /// is not an error.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails, for example because a process
    /// still has the folder open.
    pub fn delete_folder(&mut self, path: &str) -> io::Result<()> {
        match self.request(Request::DeleteFolder {
            path: path.to_owned(),
        })? {
            Frame::Reply {
                payload: ReplyPayload::FolderDeleted,
                ..
            } => Ok(()),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("DeleteFolder", &other))
            }
        }
    }

    /// Asks the agent to stop speaking its own protocol on this connection
    /// and relay Verbatim's control-plane pipe instead, then completes the
    /// control protocol's own `Hello` on the same socket and returns a
    /// ready [`ControlClient`], reading with [`CONTROL_REPLY_TIMEOUT`].
    ///
    /// # Errors
    ///
    /// Returns an error if the agent cannot open Verbatim's control pipe,
    /// or if the control protocol's own handshake fails.
    pub fn open_control_tunnel(mut self) -> io::Result<ControlClient> {
        match self.request(Request::OpenControlTunnel)? {
            Frame::Reply {
                payload: ReplyPayload::TunnelReady,
                ..
            } => {}
            Frame::Error { message, .. } => {
                return Err(io::Error::other(format!(
                    "OpenControlTunnel refused: {message}"
                )));
            }
            other @ Frame::Reply { .. } => return Err(unexpected("OpenControlTunnel", &other)),
        }
        // No more agent-protocol reads happen on this connection: drop the
        // reader before handing the plain stream to the control client, so
        // nothing it wrote is left stranded in this reader's own buffer.
        drop(self.reader);
        self.stream.set_read_timeout(Some(CONTROL_REPLY_TIMEOUT))?;
        ControlClient::from_tcp_stream(self.stream)
    }
}

/// `duration` in whole milliseconds, for the protocol.
fn millis(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

/// The error for `frame`, an answer to `request_name` that is not the
/// reply it expects: the agent's own error, as the agent gives it, or a
/// reply of another kind.
fn unexpected(request_name: &str, frame: &Frame) -> io::Error {
    match frame {
        Frame::Error { message, .. } => io::Error::other(format!(
            "the agent could not carry out {request_name}: {message}"
        )),
        Frame::Reply { .. } => {
            io::Error::other(format!("unexpected reply to {request_name}: {frame:?}"))
        }
    }
}

/// The name of `request`'s kind, such as `MinimizeAll`, for an error.
fn request_name(request: &Request) -> String {
    let described = format!("{request:?}");
    described
        .split(|character: char| !character.is_alphanumeric())
        .next()
        .unwrap_or_default()
        .to_owned()
}
