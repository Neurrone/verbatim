//! Core's shell's platform-neutral half: what Core's thread reads of Windows' windows for the reducer, inline, at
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
use verbatim_model::peer::window::ServingProcess;
use verbatim_reader_rules_rewrite::answers::windows::{
    self as compose, Composed, RawWindows, Readability,
};
use verbatim_reader_rules_rewrite::platform::{Ancestor, Windows as _};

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

/// The reads composed over Windows' raw answers, each made by `R`: Windows'
/// own, recorded, live, and a recording's in the replay
/// (`docs/design/recording.md`, section 3.1).
#[derive(Clone, Copy, Debug, Default)]
pub struct Composing<R>(R);

impl<R> Composing<R> {
    /// The reads composed over `raw`.
    #[must_use]
    pub const fn new(raw: R) -> Self {
        Self(raw)
    }
}

impl<R: RawWindows + Clone> Composing<R> {
    /// The raw reads, for one composed read.
    fn reads(&self) -> R {
        self.0.clone()
    }

    /// `window`, or the hung window it stands for when it is a ghost.
    fn judged(reads: &mut R, window: WindowHandle) -> WindowHandle {
        compose::hung_of_ghost(reads, window).unwrap_or(window)
    }
}

impl<R: RawWindows + Clone> Windows for Composing<R> {
    fn hung(&self, window: WindowHandle) -> bool {
        let reads = &mut self.reads();
        let judged = Self::judged(reads, window);
        compose::readability(reads, judged).is_hung()
    }

    fn in_use(&self) -> Option<InUse> {
        let mut composed = Composed(self.reads());
        let front = composed.foreground()?;
        let front = Self::judged(&mut composed.0, front);
        // A window gone between the reads leaves nothing in front.
        let root_owner = composed.ancestor(front, Ancestor::RootOwner)?;
        let own = compose::window_thread(&mut composed.0, front)?;
        // The thread of the window with the keyboard focus, else, with no
        // focus window or one gone, the window in front's own.
        let focus = compose::thread_focus(&mut composed.0, Some(own))
            .and_then(|focus| compose::window_thread(&mut composed.0, focus));
        Some(InUse::new(root_owner, focus.unwrap_or(own)))
    }

    fn acceptance(&self, window: WindowHandle) -> WindowRead {
        let mut reads = Composed(self.reads());
        match verbatim_reader_rules_rewrite::event::acceptance(&mut reads, window) {
            Some(facts) => WindowRead::Found(facts),
            None => WindowRead::Gone,
        }
    }

    fn foreground_window(&self) -> Option<WindowHandle> {
        Composed(self.reads()).foreground()
    }

    /// NVDA's `kwargsFromSuper` for the focus (`NVDAObjects/window/__init__.py`
    /// 165 to 173), then its plain arms (84 to 98): the desktop window, a
    /// window a ghost stands in for, and a hung window. A ghost in front is
    /// ADR 0003's plain window ("A frozen window").
    fn focus_window(&self, relation: Relation) -> FocusWindowRead {
        let mut composed = Composed(self.reads());
        let desktop = WindowHandle::from(composed.0.desktop());
        let front = composed.foreground().unwrap_or(desktop);
        let focus = match relation {
            // NVDA reads the focus of the front window's thread, whose id is
            // 0 for a window gone since, which Windows reads as the
            // foreground thread's.
            Relation::Focus => {
                let thread = compose::window_thread(&mut composed.0, front);
                compose::thread_focus(&mut composed.0, thread).unwrap_or(front)
            }
            Relation::Foreground => front,
        };
        if focus == desktop {
            return FocusWindowRead::Desktop(focus);
        }
        if let Some(hung) = compose::hung_of_ghost(&mut composed.0, focus) {
            return FocusWindowRead::Ghost {
                window: focus,
                stands_for: hung,
            };
        }
        match compose::readability(&mut composed.0, focus) {
            Readability::Gone => return FocusWindowRead::Gone,
            Readability::Ghosted | Readability::Hung => return FocusWindowRead::Hung(focus),
            Readability::Readable => {}
        }
        let WindowRead::Found(facts) = self.acceptance(focus) else {
            return FocusWindowRead::Gone;
        };
        let pid = match facts.window.process {
            ServingProcess::Process(pid) => pid,
            ServingProcess::UnreadConsole => return FocusWindowRead::ConsoleHostUnread(focus),
        };
        let Some(program) = compose::program(&mut composed.0, pid) else {
            return FocusWindowRead::Gone;
        };
        FocusWindowRead::Program {
            facts,
            program: program.key,
        }
    }
}

