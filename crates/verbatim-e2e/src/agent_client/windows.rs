//! The windows of the agent's desktop: waited for, brought to the front and
//! closed.

use std::io;
use std::time::Duration;

use verbatim_agent::protocol::{
    ForegroundInfo, ForegroundOutcome, Frame, MinimizeOutcome, ReplyPayload, Request,
    TaskbarCommand, UiaRootAnswer, WindowCondition, WindowInfo, minimize_all_limit,
};

use super::{AgentClient, millis, unexpected};

impl AgentClient {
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
}
