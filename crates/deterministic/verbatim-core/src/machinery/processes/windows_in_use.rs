//! What Core judges of hung windows and of those in use, which Windows says as
//! Core's shell answers a check: which requests a check asks about, and which
//! are in the way of a newer one.

use std::time::Duration;

use verbatim_model::{ThreadId, TraceId, WindowHandle};
use verbatim_protocol::peer::{
    EventThread, NodeWindow, PeerGeneration, RequestNumber, Time, WinEventTell,
};

use super::links::Links;

/// Which windows are in use, as Windows says when the shell answers a check.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InUse {
    root_owner: WindowHandle,
    thread: ThreadId,
}

impl InUse {
    /// What is in use with `root_owner` the root owner of the window in front,
    /// a ghost taken as the hung window it stands for, and `thread` the thread
    /// with the keyboard focus, or that window's own when no window has it.
    #[must_use]
    pub const fn new(root_owner: WindowHandle, thread: ThreadId) -> Self {
        Self { root_owner, thread }
    }

    /// Whether `window` is in use.
    pub(in crate::machinery) fn holds(&self, window: &NodeWindow) -> bool {
        window.root_owner == self.root_owner || window.thread == self.thread
    }

    /// Whether the window that `tell` names is in use, by what the event says of
    /// it, before anything is read: a window that another owns, or a child, by its
    /// thread alone.
    pub(in crate::machinery) fn holds_event(&self, tell: &WinEventTell) -> bool {
        tell.ids.window == self.root_owner || tell.thread == EventThread::Known(self.thread)
    }
}

impl Links {
    /// The requests a check judges, with their windows.
    pub(in crate::machinery) fn judged(&self) -> Vec<(RequestNumber, NodeWindow)> {
        self.requests()
            .filter_map(|each| Some((each.number, each.window?.clone())))
            .collect()
    }

    /// The awaited requests in the way of one that waited for `waited` at
    /// `now`, each with its trace, by what is `in_use`; those of the reader
    /// `spared` are left.
    pub(in crate::machinery) fn in_the_way(
        &mut self,
        in_use: InUse,
        spared: Option<PeerGeneration>,
        waited: Duration,
        now: Time,
    ) -> Vec<(RequestNumber, TraceId)> {
        self.all_up()
            .filter(|(reader, _)| Some(*reader) != spared)
            .flat_map(|(_, up)| up.in_the_way(|window| in_use.holds(window), waited, now))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use verbatim_model::ThreadId;
    use verbatim_model::WindowHandle;
    use verbatim_protocol::peer::fixtures::window;

    use super::InUse;

    /// A window is in use by its root owner or its thread, which Windows
    /// always names: two windows whose threads it did not name were once
    /// taken for one thread's.
    #[test]
    fn a_window_is_in_use_by_its_root_owner_or_its_named_thread() {
        let thread = |id| ThreadId::new(id).expect("a thread");
        let mut other = window(7);
        other.thread = thread(3);
        assert!(!InUse::new(WindowHandle::of::<9>(), thread(4)).holds(&other));
        assert!(InUse::new(WindowHandle::of::<9>(), thread(3)).holds(&other));
        assert!(InUse::new(WindowHandle::of::<7>(), thread(4)).holds(&other));
    }
}
