//! What Core's thread reads of Windows' windows for the reducer, inline, at
//! the moment the reducer asks (`docs/design/rewrite/design.md`, "The front
//! window"): whether a request's window is hung, before it is sent, what
//! is in use, at a check, and the facts acceptance judges a window by
//! (`docs/design/live-focus.md`, section 6.1), and the window NVDA's
//! `objectWithFocus` starts from (section 6.9). Every read is a local call that sends no
//! application a message, so a hung application cannot hold Core's thread.
//! A ghost window, which Windows shows in place of a hung one and which
//! belongs to another process, is judged as the hung window it stands for.
//! Tests replace the reads, as a reader's tests replace its judge of a hung
//! window.

use verbatim_core_rewrite::{FocusWindowRead, InUse, Relation, WindowRead};
use verbatim_model::WindowHandle;
use verbatim_model::peer::{ProcessKey, ProcessRun, ThreadId};
use verbatim_win32::process::ProcessRead;
use verbatim_win32::window::{self, Readability};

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

    /// The facts acceptance judges `window` by, with how it stands to the
    /// window in front and the active window, or that it has gone.
    fn acceptance(&self, window: WindowHandle) -> WindowRead;

    /// The window NVDA's `objectWithFocus` starts from, and what it is.
    fn focus_window(&self, relation: Relation) -> FocusWindowRead;

    /// The foreground window, `GetForegroundWindow`'s, or none when no
    /// window is in front.
    fn foreground_window(&self) -> Option<WindowHandle>;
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

    fn acceptance(&self, window: WindowHandle) -> WindowRead {
        let mut reads = verbatim_win32::system_windows::SystemWindows;
        match verbatim_reader_rules_rewrite::event::acceptance(&mut reads, window) {
            Some(facts) => WindowRead::Found(facts),
            None => WindowRead::Gone,
        }
    }

    /// NVDA's `kwargsFromSuper` for the focus (`NVDAObjects/window/__init__.py`
    /// 165 to 173), then its plain arms (84 to 98): the desktop window, a
    /// window a ghost stands in for, and a hung window. A ghost in front is
    /// ADR 0003's plain window ("A frozen window").
    fn foreground_window(&self) -> Option<WindowHandle> {
        match window::foreground_window_handle() {
            0 => None,
            front => Some(window_handle(front)),
        }
    }

    fn focus_window(&self, relation: Relation) -> FocusWindowRead {
        let front = match window::foreground_window_handle() {
            0 => window::desktop_window(),
            front => front,
        };
        let focus = match relation {
            Relation::Focus => {
                window::thread_focus_window(window::window_thread(front)).unwrap_or(front)
            }
            Relation::Foreground => front,
        };
        let of = |handle: isize| WindowHandle(u64::from_ne_bytes(handle.to_ne_bytes()));
        if focus == window::desktop_window() {
            return FocusWindowRead::Desktop(of(focus));
        }
        if let Some(hung) = window::hung_window_from_ghost(focus) {
            return FocusWindowRead::Ghost {
                window: of(focus),
                stands_for: of(hung),
            };
        }
        match window::readability(focus) {
            Readability::Gone => return FocusWindowRead::Gone,
            Readability::Ghosted | Readability::Hung => return FocusWindowRead::Hung(of(focus)),
            Readability::Readable => {}
        }
        let WindowRead::Found(facts) = self.acceptance(of(focus)) else {
            return FocusWindowRead::Gone;
        };
        // A window with no owner thread has no facts, so the one window
        // whose facts name no serving process is a console window whose
        // host could not be read (`verbatim_win32::window_facts`,
        // `Owner::serving_process`).
        let Some(pid) = facts.window.process else {
            return FocusWindowRead::ConsoleHostUnread(of(focus));
        };
        let program = match verbatim_win32::process::read_process(pid.0) {
            ProcessRead::Running { created, .. } => ProcessKey::Run(ProcessRun { pid, created }),
            ProcessRead::Refused | ProcessRead::Failed(_) => ProcessKey::Unopenable(pid),
            ProcessRead::Ended => return FocusWindowRead::Gone,
        };
        FocusWindowRead::Program { facts, program }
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

#[cfg(test)]
mod tests {
    use verbatim_core_rewrite::WindowRead;
    use verbatim_model::peer::window::{Class, Topmost};
    use verbatim_model::{Pid, WindowHandle};
    use verbatim_test_console::Console;

    use super::{System, Windows, window_handle};

    /// The facts acceptance judges a window by are read from Windows alone:
    /// a console's window is read with its class, the console host that
    /// serves it, itself as its root and root owner, and no topmost style;
    /// a window that does not exist is gone (`docs/design/live-focus.md`,
    /// section 6.1).
    #[test]
    fn a_windows_acceptance_facts_are_read_and_a_missing_one_is_gone() {
        let (window, host, read) = Console::with(|console| {
            let window = window_handle(console.window);
            (window, console.host, System.acceptance(window))
        });
        let WindowRead::Found(facts) = read else {
            panic!("the console's window is gone: {read:?}");
        };
        assert_eq!(facts.window.handle, window);
        assert_eq!(facts.window.class, Class::of("ConsoleWindowClass"));
        assert_eq!(facts.window.process, Some(Pid(host)));
        // A top-level window's parent, as `GA_PARENT` gives it, is the desktop.
        assert_eq!(facts.parent_class, Some(Class::of("#32769")));
        assert_eq!(facts.root.handle, window);
        assert_eq!(facts.root_owner.handle, window);
        assert_eq!(facts.topmost, Topmost::Neither);
        assert!(!facts.desktop);
        assert_eq!(System.acceptance(WindowHandle(0)), WindowRead::Gone);

        let desktop = window_handle(verbatim_win32::window::desktop_window());
        let WindowRead::Found(facts) = System.acceptance(desktop) else {
            panic!("the desktop is gone");
        };
        assert!(facts.desktop);
        assert_eq!(facts.root.handle, desktop);
    }
}
