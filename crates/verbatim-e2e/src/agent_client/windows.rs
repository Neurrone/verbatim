//! The windows of the agent's desktop: waited for, brought to the front and
//! closed.

use std::io;
use std::time::Duration;

use verbatim_agent::protocol::{
    AbandonedWindows, ForegroundInfo, ForegroundOutcome, Frame, MinimizeOutcome, ReplyPayload,
    Request, TaskbarCommand, WindowCondition, WindowInfo, minimize_all_limit, set_foreground_limit,
};

use super::{AgentClient, micros, unexpected};

impl AgentClient {
    /// Brings `window` to the foreground without injecting input,
    /// minimizing it first even when it is in front if `from_minimized`, and
    /// returns the window in front or the step that failed. The reply is read
    /// with a timeout derived from the agent's longest answer
    /// ([`set_foreground_limit`]).
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails.
    pub fn set_foreground(
        &mut self,
        window: u64,
        from_minimized: bool,
    ) -> io::Result<ForegroundOutcome> {
        match self.request_waiting(
            Request::SetForeground {
                window,
                from_minimized,
            },
            set_foreground_limit(from_minimized),
        )? {
            Frame::Reply {
                payload: ReplyPayload::Foreground(outcome),
                ..
            } => Ok(outcome),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("SetForeground", &other))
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
                timeout_us: micros(timeout),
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

    /// Waits up to `timeout` for a window to be in front, shown or not yet shown,
    /// whose title holds `title`, and returns it if it is one that `is` takes. The
    /// foreground's change ends the wait, never a poll, and the one read of
    /// the window in front as it ends both names the window and verifies it.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails, or, naming the window in front, if no
    /// such window came to be.
    pub fn await_front(
        &mut self,
        title: &str,
        timeout: Duration,
        is: impl FnOnce(&WindowInfo) -> bool,
    ) -> io::Result<WindowInfo> {
        let condition = WindowCondition::Foreground {
            title_contains: title.to_owned(),
        };
        let (met, desktop) = self.wait_for_window(condition, timeout)?;
        match desktop.foreground {
            Some(window) if met && is(&window) => Ok(window),
            front => Err(io::Error::other(format!(
                "the window titled {title:?} did not come to the front within {timeout:?}: {front:?} is"
            ))),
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
                timeout_us: micros(timeout),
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
            timeout_us: micros(timeout),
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
                timeout_us: micros(timeout),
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

    /// Asks `window` to close by its handle, while it is still shown and
    /// owned by the process and class it was found with, whatever its title
    /// has become, waiting up to `timeout`, on window events, for it to go.
    /// Returns the window, as it was when the wait ended, when it has not
    /// gone.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails, including when the window is
    /// not the run's: its process is in the job of no launch, and
    /// [`Self::name_window`] did not name it.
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
                timeout_us: micros(timeout),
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

    /// Names `window`, which the harness opened in a process the agent did not
    /// launch, such as File Explorer's, as the scenario's own, so that the
    /// agent may close it ([`Request::NameWindow`]).
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails, including when the window was
    /// open before the scenario started.
    pub fn name_window(&mut self, window: &WindowInfo) -> io::Result<()> {
        match self.request(Request::NameWindow {
            window: window.window,
            pid: window.pid,
            class: window.class.clone(),
        })? {
            Frame::Reply {
                payload: ReplyPayload::Done,
                ..
            } => Ok(()),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("NameWindow", &other))
            }
        }
    }

    /// Waits up to `timeout`, on window events, for every window the scenario
    /// opened to be gone, and returns those still shown, and then the windows
    /// somebody else opened meanwhile; the agent closes none.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails, including when this
    /// connection recorded no baseline.
    pub fn wait_for_new_windows_gone(
        &mut self,
        timeout: Duration,
    ) -> io::Result<(Vec<WindowInfo>, Vec<WindowInfo>)> {
        match self.request_waiting(
            Request::WaitForNewWindowsGone {
                timeout_us: micros(timeout),
            },
            timeout,
        )? {
            Frame::Reply {
                payload: ReplyPayload::NewWindows { remaining, others },
                ..
            } => Ok((remaining, others)),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("WaitForNewWindowsGone", &other))
            }
        }
    }

    /// Closes, by handle, the windows an abandoned scenario opened, waiting up
    /// to `timeout` for a scenario still watched on another connection to
    /// end and then up to `timeout` for the windows to go.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails, including when another
    /// connection's scenario is still watched after `timeout`.
    pub fn close_abandoned_windows(&mut self, timeout: Duration) -> io::Result<AbandonedWindows> {
        match self.request_waiting(
            Request::CloseAbandonedWindows {
                timeout_us: micros(timeout),
            },
            timeout * 2,
        )? {
            Frame::Reply {
                payload: ReplyPayload::AbandonedWindows(windows),
                ..
            } => Ok(windows),
            other @ (Frame::Reply { .. } | Frame::Error { .. }) => {
                Err(unexpected("CloseAbandonedWindows", &other))
            }
        }
    }
}
