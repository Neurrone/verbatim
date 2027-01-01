//! The reads of windows, processes and the clock alone, none of them a call
//! into an application: the readers' platform's, and those of the hook thread
//! and of Core's shell, which must stay responsive and so are given no API that
//! could make a counted call.

use verbatim_model::{Pid, WindowHandle};
use verbatim_protocol::peer::{Program, Time};
use verbatim_windows_calls::api::{
    Ancestor, ClockApi, Misses, ProcessApi, ThreadWindows, WindowsApi, Witnessed,
};

use crate::answers;
use crate::window::{PlainRead, WindowNow, Windows};

/// The window, process and clock reads over `A`, each miss, which only the
/// replay gives and it lists, passed on as `A`'s miss.
#[derive(Debug)]
pub struct WindowReads<'a, A>(&'a mut A);

impl<'a, A: Witnessed> WindowReads<'a, A> {
    /// The reads over `api`.
    pub const fn new(api: &'a mut A) -> Self {
        Self(api)
    }
}

impl<A: WindowsApi + ProcessApi + ClockApi<Unread = <A as Misses>::Miss> + Witnessed>
    WindowReads<'_, A>
{
    /// The time now.
    ///
    /// # Errors
    ///
    /// Only a replayed read, when its turn holds no `clock` line for it.
    pub fn now(&mut self) -> Result<Time, A::Miss> {
        self.0.now().map(Time)
    }

    /// The program process `process` runs, `None` for one that has ended.
    ///
    /// # Errors
    ///
    /// The miss of `A`, a replay's alone.
    pub fn program(&mut self, process: Pid) -> Result<Option<Program>, A::Miss> {
        answers::program(self.0, process)
    }

    /// Whether a window is one NVDA steps to among windows, its
    /// `isUsableWindow` (`nvda/source/NVDAObjects/window/__init__.py` 29 to
    /// 42): visible, with no ghost standing in for it, and not hung.
    ///
    /// # Errors
    ///
    /// The miss of `A`, a replay's alone.
    pub fn usable(&mut self, window: WindowHandle) -> Result<bool, A::Miss> {
        Ok(self.0.visible(&window)? && !self.hung(window)?)
    }

    /// Whether a window counts as hung.
    ///
    /// # Errors
    ///
    /// The miss of `A`, a replay's alone.
    pub fn hung(&mut self, window: WindowHandle) -> Result<bool, A::Miss> {
        answers::hang_state(self.0, window).map(answers::Readability::is_hung)
    }
}

impl<A: WindowsApi + Witnessed> WindowReads<'_, A> {
    /// The window before `window` among its siblings.
    ///
    /// # Errors
    ///
    /// The miss of `A`, a replay's alone.
    pub fn previous_window(
        &mut self,
        window: WindowHandle,
    ) -> Result<Option<WindowHandle>, A::Miss> {
        self.0.previous_window(&window)
    }

    /// The window after `window` among its siblings.
    ///
    /// # Errors
    ///
    /// The miss of `A`, a replay's alone.
    pub fn next_window(&mut self, window: WindowHandle) -> Result<Option<WindowHandle>, A::Miss> {
        self.0.next_window(&window)
    }

    /// The first of `window`'s child windows.
    ///
    /// # Errors
    ///
    /// The miss of `A`, a replay's alone.
    pub fn top_child(&mut self, window: WindowHandle) -> Result<Option<WindowHandle>, A::Miss> {
        self.0.top_child(&window)
    }

    /// Whether `window` may be a group box by its class, its style and its
    /// visibility.
    ///
    /// # Errors
    ///
    /// The miss of `A`, a replay's alone.
    pub fn may_be_group_box(&mut self, window: WindowHandle) -> Result<bool, A::Miss> {
        answers::may_be_group_box(self.0, window)
    }
}

impl<A: WindowsApi + Witnessed> Windows for WindowReads<'_, A> {
    type Miss = A::Miss;

    fn window(&mut self, window: WindowHandle) -> Result<Option<WindowNow>, A::Miss> {
        answers::window_facts(self.0, window)
    }

    fn ancestor(
        &mut self,
        window: WindowHandle,
        which: Ancestor,
    ) -> Result<Option<WindowHandle>, A::Miss> {
        answers::ancestor(self.0, window, which)
    }

    fn desktop(&mut self) -> Result<Option<WindowHandle>, A::Miss> {
        self.0.desktop()
    }

    fn foreground(&mut self) -> Result<Option<WindowHandle>, A::Miss> {
        self.0.foreground()
    }

    fn foreground_thread(&mut self) -> Result<Option<ThreadWindows>, A::Miss> {
        answers::foreground_thread(self.0)
    }

    fn plain(&mut self, window: WindowHandle) -> Result<PlainRead, A::Miss> {
        answers::plain(self.0, window)
    }
}
