//! Core's shell's platform-neutral half: its loop ([`serve`]), which the
//! live shell and the replay both run, and what Core's thread reads of
//! Windows' windows for the reducer, inline, at the moment the reducer asks (`docs/design/rewrite/design.md`, "The front
//! window"): whether a request's window is hung, before it is sent, what
//! is in use, at a check, and the facts acceptance judges a window by
//! (`docs/design/live-focus.md`, section 6.1), and the window NVDA's
//! `objectWithFocus` starts from (section 6.9). Every read is a local call that sends no
//! application a message, so a hung application cannot hold Core's thread.
//! A ghost window, which Windows shows in place of a hung one and which
//! belongs to another process, is judged as the hung window it stands for.
//! Tests replace the reads, as a reader's tests replace its judge of a hung
//! window.

// Unit tests may panic, index, cast and compute freely
// (`docs/design/lints-and-unsafe.md`, section 1).
#![cfg_attr(
    test,
    allow(
        clippy::arithmetic_side_effects,
        clippy::expect_used,
        clippy::indexing_slicing,
        clippy::panic,
        clippy::unwrap_used
    )
)]

pub mod inbox;
pub mod serve;
pub mod start;

use verbatim_core_rewrite::{
    Asked, Blocking, FocusWindowRead, InUse, Input, Integrity, StartWindow, Unopened, WindowRead,
    Work, WorkAnswer, WorkAnswered,
};
use verbatim_model::window::ServingProcess;
use verbatim_model::{Pid, WindowHandle};
use verbatim_protocol::peer::end::ChildEnd;
use verbatim_protocol::peer::{PeerGeneration, ProcessRun, RequestNumber};
use verbatim_reader_rules_rewrite::answers::windows::{self as compose, Readability, RunState};
use verbatim_reader_rules_rewrite::platform::{Ancestor, PlainRead, ThreadWindows, WindowFacts};
use verbatim_windows_calls::api::{Missed, ProcessApi, WindowsApi};

/// The reads.
pub trait Windows {
    /// Whether Windows reports `window` hung, a ghost taken as the window it
    /// stands for; a window that is gone is never hung.
    fn hung(&mut self, window: WindowHandle) -> bool;

    /// What is in use: the root owner of the window in front, a ghost taken
    /// as the hung window it stands for, and the thread with the keyboard
    /// focus, or that window's own when no window has it; `None` with no
    /// window in front.
    fn in_use(&mut self) -> Option<InUse>;

    /// A `WinEvent`'s window for the drain: the facts acceptance judges it
    /// by, with how it stands to the window in front and the active window,
    /// and the program that serves it, by NVDA's two reads of a hung window
    /// (`IAccessibleHandler/__init__.py` 545 to 575); or that it has gone,
    /// is served by, or under a top-level window of, a process `ignored`
    /// holds, or is served by no program that can be named.
    fn event_window(&mut self, window: WindowHandle, ignored: &dyn Fn(Pid) -> bool) -> WindowRead;

    /// The window NVDA's `objectWithFocus` starts from, and what it is.
    fn focus_window(&mut self, relation: StartWindow) -> FocusWindowRead;

    /// The foreground window, `GetForegroundWindow`'s, or none when no
    /// window is in front.
    fn foreground_window(&mut self) -> Option<WindowHandle>;

    /// Opens a program's run for its outpost (`docs/design/protocol.md`,
    /// change 1, `Open`): by the one rule for "ended", then its integrity
    /// level read on the same process.
    fn open_run(&mut self, run: ProcessRun) -> RunOpened;

    /// Reads the exit code of Core's child `pid`, whose exit Core's wait
    /// saw and whose handle Core still holds, so that its id names no
    /// other process: opened by its id, its creation time read, which
    /// with the id keys the code in the recording, then its code read
    /// (`docs/design/recording.md`, "The replay build's amendment").
    fn exit_code(&mut self, pid: Pid) -> ExitRead;
}

/// The reads composed over Windows' raw answers, each made by `A`:
/// Windows' own, recorded, live, and a recording's in the replay
/// (`docs/design/recording.md`, "The replay build's amendment").
#[derive(Debug)]
pub struct Composing<A>(A);

impl<A> Composing<A> {
    /// The reads composed over `api`.
    #[must_use]
    pub const fn new(api: A) -> Self {
        Self(api)
    }
}

impl<A: WindowsApi> Composing<A> {
    /// `window`, or the hung window it stands for when it is a ghost.
    fn judged(&mut self, window: WindowHandle) -> WindowHandle {
        found(compose::hung_of_ghost(&mut self.0, window)).unwrap_or(window)
    }
}

/// A miss, which only the replay gives and it lists, is answered as
/// `Platform` answers one (`docs/design/recording.md`, "The replay build's
/// amendment"): as no window, a window gone, or one not hung.
impl<A: WindowsApi + ProcessApi> Windows for Composing<A> {
    fn hung(&mut self, window: WindowHandle) -> bool {
        let judged = self.judged(window);
        compose::readability(&mut self.0, judged).is_ok_and(Readability::is_hung)
    }

    fn in_use(&mut self) -> Option<InUse> {
        let front = self.foreground_window()?;
        let front = self.judged(front);
        // A window gone between the reads leaves nothing in front.
        let root_owner = found(compose::ancestor(&mut self.0, front, Ancestor::RootOwner))?;
        let own = found(compose::window_thread(&mut self.0, front))?;
        // The thread of the window with the keyboard focus, else, with no
        // focus window or one gone, the window in front's own.
        let focus = found(compose::thread_focus(&mut self.0, Some(own)))
            .and_then(|focus| found(compose::window_thread(&mut self.0, focus)));
        Some(InUse::new(root_owner, focus.unwrap_or(own)))
    }

    fn event_window(&mut self, window: WindowHandle, ignored: &dyn Fn(Pid) -> bool) -> WindowRead {
        let Some(facts) = verbatim_reader_rules_rewrite::event::acceptance(self, window) else {
            return WindowRead::Gone;
        };
        let served = |process| match process {
            ServingProcess::Process(pid) => Some(pid),
            ServingProcess::UnreadConsole => None,
        };
        let (Some(pid), root) = (served(facts.window.process), served(facts.root.process)) else {
            return WindowRead::Unserved;
        };
        if ignored(pid) || root.is_some_and(ignored) {
            return WindowRead::Ignored;
        }
        let hung = match compose::hang_state(&mut self.0, window) {
            Ok(readability) => readability.is_hung(),
            Err(miss) => {
                let Missed = miss.into();
                return WindowRead::Gone;
            }
        };
        let Some(program) = found(compose::program(&mut self.0, pid)) else {
            return WindowRead::Unserved;
        };
        let program = program.key;
        if hung {
            WindowRead::Hung { facts, program }
        } else {
            WindowRead::Found { facts, program }
        }
    }

    fn foreground_window(&mut self) -> Option<WindowHandle> {
        self.0.foreground().unwrap_or_else(none)
    }

    fn open_run(&mut self, run: ProcessRun) -> RunOpened {
        let state = match compose::run_state(&mut self.0, run) {
            Ok(state) => state,
            Err(miss) => {
                let Missed = miss.into();
                return RunOpened::Missed;
            }
        };
        match state {
            RunState::Runs(process) => match self.0.integrity(&process) {
                Ok(level) => RunOpened::Running(level),
                Err(miss) => {
                    let Missed = miss.into();
                    RunOpened::Missed
                }
            },
            RunState::Ended => RunOpened::Gone,
            RunState::Refused => RunOpened::Refused,
            RunState::Failed(code) => RunOpened::Failed(code),
        }
    }

    fn exit_code(&mut self, pid: Pid) -> ExitRead {
        let process = match self.0.open(&pid) {
            Ok(Ok(process)) => process,
            Ok(Err(code)) => return ExitRead::Unopened(code),
            Err(miss) => {
                let Missed = miss.into();
                return ExitRead::Missed;
            }
        };
        // Read for the recording alone: the finalizer keys this child's
        // code by its id and this creation time, from these calls' lines,
        // to the child's own log (`docs/design/recording.md`, section 7.3).
        // Core needs no check of it, since its held handle keeps the id
        // from reuse; a failed read leaves the child's end unknown there.
        if let Err(miss) = self.0.created(&process) {
            let Missed = miss.into();
            return ExitRead::Missed;
        }
        match self.0.exit_code(&process) {
            Ok(Ok(code)) => ExitRead::Code(code),
            Ok(Err(code)) => ExitRead::Unread(code),
            Err(miss) => {
                let Missed = miss.into();
                ExitRead::Missed
            }
        }
    }

    /// NVDA's `kwargsFromSuper` for the focus (`NVDAObjects/window/__init__.py`
    /// 165 to 173), then its plain arms (84 to 98): the desktop window, a
    /// window a ghost stands in for, and a hung window. A ghost in front is
    /// ADR 0003's plain window ("A frozen window").
    fn focus_window(&mut self, relation: StartWindow) -> FocusWindowRead {
        // Windows always has a desktop window; one it does not name is
        // read as a miss is.
        let desktop = match self.0.desktop() {
            Ok(Some(desktop)) => desktop,
            Ok(None) => return FocusWindowRead::Gone,
            Err(miss) => {
                let Missed = miss.into();
                return FocusWindowRead::Gone;
            }
        };
        let front = self.foreground_window().unwrap_or(desktop);
        let focus = match relation {
            // NVDA reads the focus of the front window's thread, whose id is
            // 0 for a window gone since, which Windows reads as the
            // foreground thread's.
            StartWindow::Focus => {
                let thread = match compose::window_thread(&mut self.0, front) {
                    Ok(thread) => thread,
                    Err(miss) => {
                        let Missed = miss.into();
                        return FocusWindowRead::Gone;
                    }
                };
                found(compose::thread_focus(&mut self.0, thread)).unwrap_or(front)
            }
            StartWindow::Foreground => front,
        };
        if focus == desktop {
            return FocusWindowRead::Desktop(focus);
        }
        if let Some(hung) = found(compose::hung_of_ghost(&mut self.0, focus)) {
            return FocusWindowRead::Ghost {
                window: focus,
                stands_for: hung,
            };
        }
        match compose::readability(&mut self.0, focus) {
            Err(miss) => {
                let Missed = miss.into();
                return FocusWindowRead::Gone;
            }
            Ok(Readability::Gone) => return FocusWindowRead::Gone,
            Ok(Readability::Ghosted | Readability::Hung) => return FocusWindowRead::Hung(focus),
            Ok(Readability::Readable) => {}
        }
        let Some(facts) = verbatim_reader_rules_rewrite::event::acceptance(self, focus) else {
            return FocusWindowRead::Gone;
        };
        let pid = match facts.window.process {
            ServingProcess::Process(pid) => pid,
            ServingProcess::UnreadConsole => return FocusWindowRead::ConsoleHostUnread(focus),
        };
        let Some(program) = found(compose::program(&mut self.0, pid)) else {
            return FocusWindowRead::Gone;
        };
        FocusWindowRead::Program {
            facts,
            program: program.key,
        }
    }
}

/// The readers' window facts over the same reads, for acceptance's rule.
impl<A: WindowsApi> verbatim_reader_rules_rewrite::platform::Windows for Composing<A> {
    /// A miss answers no window.
    fn window(&mut self, window: WindowHandle) -> Option<WindowFacts> {
        compose::window_facts(&mut self.0, window).unwrap_or_else(none)
    }

    /// A miss answers a window gone.
    fn plain(&mut self, window: WindowHandle) -> PlainRead {
        compose::plain(&mut self.0, window).unwrap_or_else(|miss| {
            let Missed = miss.into();
            PlainRead::Gone
        })
    }

    /// A miss answers no ancestor.
    fn ancestor(&mut self, window: WindowHandle, which: Ancestor) -> Option<WindowHandle> {
        found(compose::ancestor(&mut self.0, window, which))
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
        found(compose::foreground_thread(&mut self.0))
    }
}

/// A read with no failure answers none on a miss.
fn none<T>(miss: impl Into<Missed>) -> Option<T> {
    let Missed = miss.into();
    None
}

/// What a read found; none for a miss, which only the replay gives and it
/// lists.
fn found<T>(read: Result<Option<T>, impl Into<Missed>>) -> Option<T> {
    read.unwrap_or_else(|miss| {
        let Missed = miss.into();
        None
    })
}

/// What Core's shell found of a program's run it was asked to open for an
/// outpost (`docs/design/protocol.md`, change 1, `Open`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunOpened {
    /// The harness names its process to be ignored, and it was not opened.
    Ignored,
    /// It is the run asked for and runs, with its integrity level: `None`
    /// when its token cannot be read.
    Running(Option<u32>),
    /// Its run has ended, or its process is another run.
    Gone,
    /// Windows refused the opening.
    Refused,
    /// A call failed, with its `HRESULT`.
    Failed(i32),
    /// A read the recording does not answer, which only the replay gives
    /// and it lists: a failed opening.
    Missed,
}

impl RunOpened {
    /// The reducer's input for an opening of `run`, of the outpost of
    /// `generation`.
    #[must_use]
    pub const fn input(self, generation: PeerGeneration, run: ProcessRun) -> Input {
        match self {
            Self::Ignored => Input::Unopened(generation, Unopened::Ignored),
            Self::Running(integrity) => Input::Opened(
                generation,
                run,
                match integrity {
                    Some(level) => Integrity::Level(level),
                    None => Integrity::Unreadable,
                },
            ),
            Self::Gone => Input::Unopened(generation, Unopened::Gone),
            Self::Refused => Input::Unopened(generation, Unopened::Refused),
            Self::Failed(_) | Self::Missed => Input::Unopened(generation, Unopened::Failed),
        }
    }
}

/// What Core's shell read of a closing child's exit code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExitRead {
    /// The code it exited with.
    Code(u32),
    /// Its process could not be opened, with the Win32 error code.
    Unopened(i32),
    /// Its code could not be read, with the Win32 error code.
    Unread(i32),
    /// A read the recording does not answer, which only the replay gives
    /// and it lists: a code not read.
    Missed,
}

impl ExitRead {
    /// The child's end the read says: an end whose code was not read is
    /// [`ChildEnd::Unread`].
    #[must_use]
    pub const fn end(self) -> ChildEnd {
        match self {
            Self::Code(code) => ChildEnd::parse(code),
            Self::Unopened(_) | Self::Unread(_) | Self::Missed => ChildEnd::Unread,
        }
    }
}

/// Does `work` inline, as a check's reads are: calls to Windows on window
/// handles and processes alone, which send no application a message; a
/// window of a process `ignored` holds is read as ignored. Each kind is named,
/// so that a new kind fails to compile until the shell answers it; a kind
/// the shell does not do yet is answered so, after `unbuilt` is told it.
pub fn work<W: Windows>(
    windows: &mut W,
    ignored: &dyn Fn(Pid) -> bool,
    work: Work,
    unbuilt: impl FnOnce(&'static str),
) -> WorkAnswered {
    match work.ask() {
        Asked::Acceptance(asked, answer) => {
            let read = |window| (window, windows.event_window(window, ignored));
            answer.done(asked.into_iter().map(read).collect())
        }
        Asked::ForegroundWindow(answer) => answer.done(windows.foreground_window()),
        Asked::FocusWindow(relation, answer) => answer.done(windows.focus_window(relation)),
        Asked::ReadClipboard(answer) => not_built("read the clipboard", answer, unbuilt),
        Asked::WriteClipboard(_, answer) => not_built("write the clipboard", answer, unbuilt),
        Asked::Open(_, answer) => not_built("open", answer, unbuilt),
        Asked::KeyState(_, answer) => not_built("read a key's state", answer, unbuilt),
        Asked::Hung(_, answer) => not_built("find hung windows", answer, unbuilt),
        Asked::MovePointer(_, answer) => not_built("move the pointer", answer, unbuilt),
    }
}

/// Answers a kind of work the shell does not do yet.
fn not_built<B: Blocking>(
    work: &'static str,
    answer: WorkAnswer<B>,
    unbuilt: impl FnOnce(&'static str),
) -> WorkAnswered {
    unbuilt(work);
    answer.not_built()
}

/// A check's answer: which of `asked`'s windows are hung, and what is in
/// use.
pub fn check<W: Windows>(windows: &mut W, asked: Vec<(RequestNumber, WindowHandle)>) -> Input {
    let hung = asked.into_iter();
    let hung = hung.filter(|(_, window)| windows.hung(*window));
    let hung = hung.map(|(number, _)| number).collect();
    Input::Checked(hung, windows.in_use())
}

#[cfg(test)]
#[path = "lib_tests.rs"]
mod tests;
