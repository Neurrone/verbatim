//! What Core's thread reads of Windows' windows for the reducer, inline, at
//! the moment the reducer asks (`docs/design/rewrite/design.md`, "The front
//! window"): whether a request's window is hung, before it is sent, and
//! what is in use, at a check. Every read is a local call that sends no
//! application a message, so a hung application cannot hold Core's thread.
//! A ghost window, which Windows shows in place of a hung one and which
//! belongs to another process, is judged as the hung window it stands for.
//! Tests replace the reads, as a reader's tests replace its judge of a hung
//! window.

use verbatim_core_rewrite::InUse;
use verbatim_model::WindowHandle;
use verbatim_model::peer::ThreadId;
use verbatim_win32::window;

/// The reads.
pub trait Windows {
    /// Whether Windows reports `window` hung, a ghost taken as the window it
    /// stands for; a window that is gone is never hung.
    fn hung(&self, window: WindowHandle) -> bool;

    /// What is in use: the root owner of the window in front, a ghost taken
    /// as the hung window it stands for, and the thread with the keyboard
    /// focus, or that window's own when no window has it; `None` with no
    /// window in front.
    fn in_use(&self) -> Option<InUse>;
}

/// Windows' own answers.
#[derive(Clone, Copy, Debug, Default)]
pub struct System;

impl Windows for System {
    fn hung(&self, window: WindowHandle) -> bool {
        let handle = handle(window);
        let judged = window::hung_window_from_ghost(handle).unwrap_or(handle);
        window::readability(judged).is_hung()
    }

    fn in_use(&self) -> Option<InUse> {
        let front = window::foreground_window_handle();
        if front == 0 {
            return None;
        }
        let front = window::hung_window_from_ghost(front).unwrap_or(front);
        // A window gone between the reads leaves nothing in front.
        let root_owner = match window::root_owner_of(front) {
            0 => return None,
            root_owner => root_owner,
        };
        let own = ThreadId::new(window::window_thread(front))?;
        let focus = window::thread_focus_window(own.get()).map(window::window_thread);
        let thread = focus.and_then(ThreadId::new).unwrap_or(own);
        Some(InUse::new(window_handle(root_owner), thread))
    }
}

/// `window` as Windows' handle.
fn handle(window: WindowHandle) -> isize {
    isize::from_ne_bytes(window.0.to_ne_bytes())
}

/// Windows' `handle` as a window.
fn window_handle(handle: isize) -> WindowHandle {
    WindowHandle(u64::from_ne_bytes(handle.to_ne_bytes()))
}
