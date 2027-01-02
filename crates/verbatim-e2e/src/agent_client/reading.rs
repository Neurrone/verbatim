//! What is read of the desktop without a key: a lock key, a terminal's last
//! line, a caret, a focus's name, and the machine's state.

use std::io;
use std::path::PathBuf;
use std::time::Duration;

use verbatim_agent::protocol::{
    Frame, ProcessDiagnostics, ReplyPayload, Request, RunnerLoad, SessionInfo, WaitChain,
};

use super::{AgentClient, micros, unexpected};

impl AgentClient {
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

    /// Whether NVDA runs in the agent's session, found as NVDA finds a
    /// running copy of itself ([`Request::NvdaRunning`]).
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails.
    pub fn nvda_running(&mut self) -> io::Result<bool> {
        match self.request(Request::NvdaRunning)? {
            Frame::Reply {
                payload: ReplyPayload::NvdaRunning { running },
                ..
            } => Ok(running),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("NvdaRunning", &other))
            }
        }
    }

    /// The program of the Verbatim that runs in the agent's session, if one
    /// does ([`Request::RunningVerbatim`]).
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails, as when one runs whose program
    /// cannot be read.
    pub fn running_verbatim(&mut self) -> io::Result<Option<PathBuf>> {
        match self.request(Request::RunningVerbatim)? {
            Frame::Reply {
                payload: ReplyPayload::RunningVerbatim { program },
                ..
            } => Ok(program.map(PathBuf::from)),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("RunningVerbatim", &other))
            }
        }
    }

    /// Waits up to `timeout` for the last line the focused UI Automation
    /// element shows to be `line` ([`Request::WaitForLastShownLine`]), and
    /// returns whether it was, the last line read, and the text's facts
    /// when it was not.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails.
    pub fn wait_for_last_shown_line(
        &mut self,
        line: &str,
        timeout: Duration,
    ) -> io::Result<(bool, String, Option<String>)> {
        match self.request_waiting(
            Request::WaitForLastShownLine {
                line: line.to_owned(),
                timeout_us: micros(timeout),
            },
            timeout,
        )? {
            Frame::Reply {
                payload: ReplyPayload::LastShownLine { met, last, element },
                ..
            } => Ok((met, last, element)),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("WaitForLastShownLine", &other))
            }
        }
    }

    /// Where the caret is in the focused element's text
    /// ([`Request::CaretOffset`]), once it is `want` or `timeout` has
    /// passed, with the text's facts when it is not `want`.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails.
    pub fn caret_offset(
        &mut self,
        want: u32,
        timeout: Duration,
    ) -> io::Result<(u32, Option<String>)> {
        let request = Request::CaretOffset {
            want,
            timeout_us: micros(timeout),
        };
        match self.request_waiting(request, timeout)? {
            Frame::Reply {
                payload: ReplyPayload::CaretOffset { offset, element },
                ..
            } => Ok((offset, element)),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("CaretOffset", &other))
            }
        }
    }

    /// The name of the element with the focus, once it is `name` or
    /// `timeout` has passed ([`Request::FocusNamed`]), with its facts when
    /// it is not `name`.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails.
    pub fn focus_named(
        &mut self,
        name: &str,
        timeout: Duration,
    ) -> io::Result<(String, Option<String>)> {
        let request = Request::FocusNamed {
            name: name.to_owned(),
            timeout_us: micros(timeout),
        };
        match self.request_waiting(request, timeout)? {
            Frame::Reply {
                payload: ReplyPayload::FocusNamed { name, element },
                ..
            } => Ok((name, element)),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("FocusNamed", &other))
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
                timeout_us: micros(timeout),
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
        match self.request_waiting(
            Request::RunnerLoad {
                interval_us: micros(interval),
                timeout_us: micros(timeout),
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
}
