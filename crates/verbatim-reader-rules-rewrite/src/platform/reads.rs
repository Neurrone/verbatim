//! The reads of windows, processes and the clock alone, none of them a call
//! into an application: the [`Platform`](super::Platform)'s, and the hook
//! thread's, which must stay responsive and so is given no API that could
//! make a counted call (`docs/design/recording.md`, "The call gate and the
//! call counts").

use verbatim_model::{Pid, WindowHandle};
use verbatim_protocol::peer::{AppName, ProcessKey, Program, Time};
use verbatim_windows_calls::api::{ClockApi, Missed, ProcessApi, WindowsApi};

use super::{Ancestor, PlainRead, ThreadWindows, WindowFacts, Windows};
use crate::answers::windows as facts;

/// The window, process and clock reads over `A`, each miss, which only the
/// replay gives and it lists, answered as the read says.
#[derive(Debug)]
pub struct WindowReads<'a, A>(pub &'a mut A);

impl<A: WindowsApi + ProcessApi + ClockApi> WindowReads<'_, A> {
    /// The time now.
    pub fn now(&mut self) -> Time {
        Time(self.0.now())
    }

    /// The program process `process` runs, `None` for one that has ended.
    /// A miss answers one whose facts are not read, as a process that
    /// cannot be opened is told.
    pub fn program(&mut self, process: Pid) -> Option<Program> {
        facts::program(self.0, process).unwrap_or_else(|miss| {
            let Missed = miss.into();
            Some(Program {
                key: ProcessKey::Unopenable(process),
                name: AppName::NotRead,
            })
        })
    }

    /// Whether a window counts as hung. A miss answers that it does not.
    pub fn hung(&mut self, window: WindowHandle) -> bool {
        facts::hang_state(self.0, window).map_or_else(
            |miss| {
                let Missed = miss.into();
                false
            },
            facts::Readability::is_hung,
        )
    }
}

impl<A: WindowsApi> WindowReads<'_, A> {
    /// The window before `window` among its siblings. A miss answers none.
    pub fn previous_window(&mut self, window: WindowHandle) -> Option<WindowHandle> {
        self.0.previous_window(&window).unwrap_or_else(none)
    }

    /// Whether `window` may be a group box ([`facts::may_be_group_box`]). A
    /// miss answers that it may not.
    pub fn may_be_group_box(&mut self, window: WindowHandle) -> bool {
        facts::may_be_group_box(self.0, window).unwrap_or_else(|miss| {
            let Missed = miss.into();
            false
        })
    }
}

impl<A: WindowsApi> Windows for WindowReads<'_, A> {
    /// A miss answers no window.
    fn window(&mut self, window: WindowHandle) -> Option<WindowFacts> {
        facts::window_facts(self.0, window).unwrap_or_else(none)
    }

    /// A miss answers no ancestor.
    fn ancestor(&mut self, window: WindowHandle, which: Ancestor) -> Option<WindowHandle> {
        facts::ancestor(self.0, window, which).unwrap_or_else(none)
    }

    /// A miss answers none.
    fn desktop(&mut self) -> Option<WindowHandle> {
        self.0.desktop().unwrap_or_else(none)
    }

    /// A miss answers none.
    fn foreground(&mut self) -> Option<WindowHandle> {
        self.0.foreground().unwrap_or_else(none)
    }

    /// A miss answers none.
    fn foreground_thread(&mut self) -> Option<ThreadWindows> {
        facts::foreground_thread(self.0).unwrap_or_else(none)
    }

    /// A miss answers a window gone.
    fn plain(&mut self, window: WindowHandle) -> PlainRead {
        facts::plain(self.0, window).unwrap_or_else(|miss| {
            let Missed = miss.into();
            PlainRead::Gone
        })
    }
}

/// A read with no failure answers none on a miss.
fn none<T>(miss: impl Into<Missed>) -> Option<T> {
    let Missed = miss.into();
    None
}
