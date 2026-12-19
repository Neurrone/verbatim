//! What is read of the desktop without a key: the focused element, a control's
//! name and value, a caret, and the machine's state.

use std::io;
use std::time::Duration;

use verbatim_agent::protocol::{
    FocusedElement, Frame, ProcessDiagnostics, ReplyPayload, Request, RunnerLoad, SessionInfo,
    SwitcherItem, WaitChain,
};

use super::{AgentClient, micros, unexpected};

impl AgentClient {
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
                turn_within_us: micros(turn_within),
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
                timeout_us: micros(timeout),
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
