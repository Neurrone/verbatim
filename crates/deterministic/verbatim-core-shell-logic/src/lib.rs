//! Core's shell's platform-neutral half: its loop ([`serve`]), which the live
//! shell and the replay both run, and what Core's thread reads of Windows'
//! windows for the reducer, inline, at the moment the reducer asks
//! (ADR 0007, "The rewrite", "How a feature's control flow is written"): whether a request's
//! window is hung, before it is sent, what is in use, at a check, and the facts
//! acceptance judges a window by, and the
//! window NVDA's `objectWithFocus` starts from. Every read is a
//! local call that sends no application a message, so a hung application cannot
//! hold Core's thread. A ghost window, which Windows shows in place of a hung
//! one and which belongs to another process, is judged as the hung window it
//! stands for. Tests run the same rules over a scripted desktop
//! (`verbatim_windows_calls::api::desk`).
//!
//! Tier: logic: it depends on no Windows crate, so the replay (`verbatim-scenario-replay`) runs the same rules over a recording's answers that Core's shell runs over Windows'. It runs on Core's thread. Start reading at `serve`.
//!
//! - `act` writes the line of what Core does outside its thread that only its own `send` line holds: an act Core declares whole (`verbatim_core::ShellAct`), whose route is said here and which is otherwise only passed on, but for the end of a strayed child, which `items` makes itself, and those with methods of their own (`OwnAct`): a close of a child's pipe, the end of a watch as its exit is taken, which Core's reducer cannot make, and what the keyboard hook is told, its view only as it changes. A sound's line is `verbatim_speech::Renderer`'s, by `effects::report`, the one way an event is reported, Core's exit among them. The shared bodies write each before it is done, and the replay holds its own against them.
//! - `checkpoint` is Core's root part's state, Core's saved form and the shell's facts, which the live shell writes at a quiet turn and the replay reads back; `serve` asks the reducer for its saved form only through the live shell's `Waits::between`, so the replay decides no checkpoint.
//! - `inbox` items are one type for the form Core writes and the form the replay reads, generic over `Parts`: the shell fills them with live parts, the replay with what a line holds of them.
//! - `child` names what crosses a child's pipe and the child's log, once for both sides.
//! - `items` is the one body that turns what Core's thread takes into inputs, and `effects` the one that applies what the reducer gives. What they reach is `outside::Outside`, which has no default method: the live shell implements it over Windows, the replay over a recording. A call the recording lacks ends the replayed Core there.
//! - `modules` is what Core's shell read of the built-in modules' folder, `extensions/builtin` beside the program, written as it came from the disk and parsed by the one body that live and replay share.
//! - `not_ended` is the line of a child Windows would not end, for debugging alone.
//! - `recording` is whether Core records, one value for the live shell and the replay, and what each request, answer and saved rest about it comes to. What it is told is one type, `ToRecording`, and what it has done another, `RecordingAct`.
//! - `serve::Shell`, which the loop runs, is sealed and has one implementation, over `Outside`, so neither side can take an item or apply an effect by rules of its own.
//! - `serve` steps `Input::Time` at the start and, for each wait, when the reducer's due has passed; after each step it hands the reducer's view for the keyboard hook to the shell, which publishes one the hook does not have, then applies the step's effects in order, so a key sent or released by an effect is decided by the view of the step that made it. An effect's inline result is stepped after the whole list.
//! - `speech` is what speech's thread does with each input, by the same split: one step of the speech reducer, then what it gives, each written before `speech::Outside` carries it out. The replay's carries out nothing.
//! - `table` is each launched child's lifecycle, its pipe open, closed or its exit taken, kept by one type live and replayed, so that an exit is taken only of a closing child on both sides.
//! - `watch` opens a program whose exit Core is to be told of and says whether it is waited for, so that the replay runs the opening too and holds what it posts for one already gone against its line.
//! - `Windows` is the reads Core's thread makes of windows inline, at the moment the reducer asks; each is a local call that sends no application a message. Its `Miss` is `Infallible` for the live shell and the replay's `Missed`, which stops the replayed Core there, never a default that looks valid.
//! - `work` names each kind of inline work, so a new kind fails to compile until the shell answers it.
//! - `RunOpened` and `ExitRead` give what opening a run, with its integrity level, and reading a child's exit code came to, over the recorded process calls by the one rule for "ended", live and in the replay alike.

// Unit tests may panic, index, cast and compute freely.
#![cfg_attr(
    test,
    allow(
        clippy::arithmetic_side_effects,
        clippy::expect_used,
        clippy::indexing_slicing,
        clippy::panic,
        clippy::panic_in_result_fn,
        clippy::unwrap_used,
        clippy::wildcard_enum_match_arm
    )
)]

pub mod act;
pub mod checkpoint;
pub mod child;
pub mod effects;
pub mod held;
pub mod inbox;
pub mod items;
pub mod modules;
pub mod not_ended;
pub mod outside;
pub mod recording;
pub mod serve;
pub mod speech;
pub mod start;
pub mod table;
pub mod watch;

use std::convert::Infallible;
use std::fmt::Debug;

use verbatim_core::{
    Asked, FocusWindowRead, InUse, Input, Integrity, StartWindow, Unopened, WindowRead, Work,
    WorkAnswered,
};
use verbatim_model::window::ServingProcess;
use verbatim_model::{Pid, WindowHandle};
use verbatim_protocol::peer::end::ChildEnd;
use verbatim_protocol::peer::window::WindowFacts;
use verbatim_protocol::peer::{PeerGeneration, ProcessRun, Program, ProgramOf, RequestNumber};
use verbatim_reader_rules::answers::windows::{self as compose, Readability};
use verbatim_reader_rules::event::owned_acceptance;
use verbatim_reader_rules::platform::{Ancestor, PlainRead, ThreadWindows, WindowNow};
use verbatim_windows_calls::api::{Missed, ProcessApi, WindowsApi, Witnessed};
use verbatim_windows_calls::ended::{RunState, run_state};

/// The reads, each failing only with its miss ([`Self::Miss`]).
pub trait Windows {
    /// What a read the recording does not answer gives: nothing a live
    /// read can ([`std::convert::Infallible`]), so live code proves by its
    /// type that it never meets one, and the replay's [`Missed`].
    type Miss: Into<Missed> + Debug;

    /// Whether Windows reports `window` hung, a ghost taken as the window it
    /// stands for; a window that is gone is never hung.
    ///
    /// # Errors
    ///
    /// Its miss.
    fn hung(&mut self, window: WindowHandle) -> Result<bool, Self::Miss>;

    /// What is in use: the root owner of the window in front, a ghost taken
    /// as the hung window it stands for, and the thread with the keyboard
    /// focus, or that window's own when no window has it; `None` with no
    /// window in front.
    ///
    /// # Errors
    ///
    /// Its miss.
    fn in_use(&mut self) -> Result<Option<InUse>, Self::Miss>;

    /// A `WinEvent`'s window for the drain: the facts acceptance judges it
    /// by, with how it stands to the window in front and the active window,
    /// and the program that serves it, by NVDA's two reads of a hung window
    /// (`IAccessibleHandler/__init__.py` 545 to 575); or that it has gone,
    /// is served by, or under a top-level window of, a process `ignored`
    /// holds, or is served by no program that can be named.
    ///
    /// # Errors
    ///
    /// Its miss.
    fn event_window(
        &mut self,
        window: WindowHandle,
        ignored: &dyn Fn(Pid) -> bool,
    ) -> Result<WindowRead, Self::Miss>;

    /// The window NVDA's `objectWithFocus` starts from, and what it is.
    ///
    /// # Errors
    ///
    /// Its miss.
    fn focus_window(&mut self, relation: StartWindow) -> Result<FocusWindowRead, Self::Miss>;

    /// The facts of the window with the keyboard focus, if it is inside `within` and the
    /// program that owns `within` answers for it, whose outpost then reads both.
    ///
    /// # Errors
    ///
    /// Its miss.
    fn focus_inside(
        &mut self,
        within: WindowHandle,
    ) -> Result<Option<Box<WindowFacts>>, Self::Miss>;

    /// The foreground window, `GetForegroundWindow`'s, or none when no
    /// window is in front.
    ///
    /// # Errors
    ///
    /// Its miss.
    fn foreground_window(&mut self) -> Result<Option<WindowHandle>, Self::Miss>;

    /// Opens a program's run for its outpost: by the one rule for "ended", then its integrity
    /// level read on the same process.
    ///
    /// # Errors
    ///
    /// Its miss.
    fn open_run(&mut self, run: ProcessRun) -> Result<RunOpened, Self::Miss>;

    /// Reads the exit code of Core's child `pid`, whose exit Core's wait
    /// saw and whose handle Core still holds, so that its id names no
    /// other process: opened by its id, its creation time read, which
    /// with the id keys the code in the recording, then its code read.
    ///
    /// # Errors
    ///
    /// Its miss.
    fn exit_code(&mut self, pid: Pid) -> Result<ExitRead, Self::Miss>;
}

/// The reads composed over Windows' raw answers, each made by `A`:
/// Windows' own, recorded, live, and a recording's in the replay. An API whose
/// calls no line holds does not compile here.
#[derive(Debug)]
pub struct Composing<A>(A);

impl<A: Witnessed> Composing<A> {
    /// The reads composed over `api`.
    #[must_use]
    pub const fn new(api: A) -> Self {
        Self(api)
    }
}

impl<A: ProcessApi + Witnessed> Composing<A> {
    /// The program of the process `owner`, which owns a window that the program
    /// `serving` of the process `pid` serves. It is read only where the two
    /// differ, as for a console's window.
    fn owner(&mut self, owner: Pid, (pid, serving): (Pid, &Program)) -> Result<ProgramOf, A::Miss> {
        if owner == pid {
            return Ok(ProgramOf::Owner(serving.clone()));
        }
        let program = compose::program(&mut self.0, owner)?;
        Ok(program.map_or(ProgramOf::Unreadable, ProgramOf::Owner))
    }
}

impl<A: WindowsApi + Witnessed> Composing<A> {
    /// `window`, or the hung window it stands for when it is a ghost.
    fn judged(&mut self, window: WindowHandle) -> Result<WindowHandle, A::Miss> {
        Ok(compose::hung_of_ghost(&mut self.0, window)?.unwrap_or(window))
    }

    /// Whether `window` is below `within`, by its parents.
    fn is_inside(&mut self, window: WindowHandle, within: WindowHandle) -> Result<bool, A::Miss> {
        let mut at = window;
        while let Some(parent) = compose::ancestor(&mut self.0, at, Ancestor::Parent)? {
            if parent == within {
                return Ok(true);
            }
            at = parent;
        }
        Ok(false)
    }

    /// The focus of the front window's thread, as NVDA reads it. The thread's id is 0
    /// for a window gone since, which Windows reads as the foreground thread's.
    fn focus_behind(&mut self, front: WindowHandle) -> Result<Option<WindowHandle>, A::Miss> {
        let thread = compose::window_thread(&mut self.0, front)?;
        compose::thread_focus(&mut self.0, thread)
    }
}

/// Each miss, which only the replay gives and it lists, is passed on as
/// `A`'s ([`Windows::Miss`]).
impl<A: WindowsApi + ProcessApi + Witnessed> Windows for Composing<A> {
    type Miss = A::Miss;

    fn hung(&mut self, window: WindowHandle) -> Result<bool, A::Miss> {
        let judged = self.judged(window)?;
        Ok(compose::readability(&mut self.0, judged)?.is_hung())
    }

    fn in_use(&mut self) -> Result<Option<InUse>, A::Miss> {
        let Some(front) = self.foreground_window()? else {
            return Ok(None);
        };
        let front = self.judged(front)?;
        // A window gone between the reads leaves nothing in front.
        let Some(root_owner) = compose::ancestor(&mut self.0, front, Ancestor::RootOwner)? else {
            return Ok(None);
        };
        let Some(own) = compose::window_thread(&mut self.0, front)? else {
            return Ok(None);
        };
        // The thread of the window with the keyboard focus, else, with no
        // focus window or one gone, the window in front's own.
        let focus = match compose::thread_focus(&mut self.0, Some(own))? {
            Some(focus) => compose::window_thread(&mut self.0, focus)?,
            None => None,
        };
        Ok(Some(InUse::new(root_owner, focus.unwrap_or(own))))
    }

    fn event_window(
        &mut self,
        window: WindowHandle,
        ignored: &dyn Fn(Pid) -> bool,
    ) -> Result<WindowRead, A::Miss> {
        let Some((facts, owner)) = owned_acceptance(self, window)? else {
            return Ok(WindowRead::Gone);
        };
        let served = |process| match process {
            ServingProcess::Process(pid) => Some(pid),
            ServingProcess::UnreadConsole => None,
        };
        let (Some(pid), root) = (served(facts.window.process), served(facts.root.process)) else {
            return Ok(WindowRead::Unserved);
        };
        if ignored(pid) || root.is_some_and(ignored) {
            return Ok(WindowRead::Ignored);
        }
        let hung = compose::hang_state(&mut self.0, window)?.is_hung();
        let Some(program) = compose::program(&mut self.0, pid)? else {
            return Ok(WindowRead::Unserved);
        };
        if hung {
            return Ok(WindowRead::Hung { facts, program });
        }
        Ok(WindowRead::Found {
            facts,
            owner: self.owner(owner, (pid, &program))?,
            program,
        })
    }

    fn foreground_window(&mut self) -> Result<Option<WindowHandle>, A::Miss> {
        self.0.foreground()
    }

    fn open_run(&mut self, run: ProcessRun) -> Result<RunOpened, A::Miss> {
        Ok(match run_state(&mut self.0, run.pid, run.created)? {
            RunState::Runs(process) => RunOpened::Running {
                integrity: self.0.integrity(&process)?,
            },
            RunState::Ended => RunOpened::Gone,
            RunState::Refused => RunOpened::Refused,
            RunState::Failed(code) => RunOpened::Failed(code),
        })
    }

    fn exit_code(&mut self, pid: Pid) -> Result<ExitRead, A::Miss> {
        let process = match self.0.open(&pid)? {
            Ok(process) => process,
            Err(code) => return Ok(ExitRead::Unopened(code)),
        };
        // Read for the recording alone: the finalizer keys this child's
        // code by its id and this creation time, from these calls' lines,
        // to the child's own log.
        // Core needs no check of it, since its held handle keeps the id
        // from reuse; a failed read leaves the child's end unknown there.
        let _created = self.0.created(&process)?;
        Ok(match self.0.exit_code(&process)? {
            Ok(code) => ExitRead::Code(code),
            Err(code) => ExitRead::Unread(code),
        })
    }

    /// NVDA's `kwargsFromSuper` for the focus (`NVDAObjects/window/__init__.py`
    /// 165 to 173), then its plain arms (84 to 98): the desktop window, a
    /// window a ghost stands in for, and a hung window. A ghost in front is
    /// ADR 0003's plain window ("A frozen window").
    fn focus_window(&mut self, relation: StartWindow) -> Result<FocusWindowRead, A::Miss> {
        // Windows always has a desktop window; one it does not name is
        // read as gone.
        let Some(desktop) = self.0.desktop()? else {
            return Ok(FocusWindowRead::Gone);
        };
        let front = self.foreground_window()?.unwrap_or(desktop);
        let focus = match relation {
            StartWindow::Focus => self.focus_behind(front)?.unwrap_or(front),
            StartWindow::Foreground => front,
        };
        if focus == desktop {
            return Ok(FocusWindowRead::Desktop(focus));
        }
        self.start_of(focus)
    }

    fn focus_inside(&mut self, within: WindowHandle) -> Result<Option<Box<WindowFacts>>, A::Miss> {
        let Some(front) = self.foreground_window()? else {
            return Ok(None);
        };
        let Some(focus) = self.focus_behind(front)? else {
            return Ok(None);
        };
        if !self.is_inside(focus, within)? {
            return Ok(None);
        }
        let owner =
            |api: &mut A, window| Ok::<_, A::Miss>(api.owner(window)?.map(|owner| owner.process));
        let outer = owner(&mut self.0, &within)?;
        if outer.is_none() || owner(&mut self.0, &focus)? != outer {
            return Ok(None);
        }
        Ok(match self.start_of(focus)? {
            FocusWindowRead::Program { facts, .. } => Some(facts),
            FocusWindowRead::Desktop(_)
            | FocusWindowRead::Ghost { .. }
            | FocusWindowRead::Hung(_)
            | FocusWindowRead::Gone
            | FocusWindowRead::ConsoleHostUnread(_) => None,
        })
    }
}

impl<A: WindowsApi + ProcessApi + Witnessed> Composing<A> {
    /// What the window `focus`, which is not the desktop, is read as.
    fn start_of(&mut self, focus: WindowHandle) -> Result<FocusWindowRead, A::Miss> {
        if let Some(hung) = compose::hung_of_ghost(&mut self.0, focus)? {
            return Ok(FocusWindowRead::Ghost {
                window: focus,
                stands_for: hung,
            });
        }
        match compose::readability(&mut self.0, focus)? {
            Readability::Gone => return Ok(FocusWindowRead::Gone),
            Readability::Ghosted | Readability::Hung => return Ok(FocusWindowRead::Hung(focus)),
            Readability::Readable => {}
        }
        let Some((facts, owner)) = owned_acceptance(self, focus)? else {
            return Ok(FocusWindowRead::Gone);
        };
        let pid = match facts.window.process {
            ServingProcess::Process(pid) => pid,
            ServingProcess::UnreadConsole => {
                return Ok(FocusWindowRead::ConsoleHostUnread(focus));
            }
        };
        let Some(program) = compose::program(&mut self.0, pid)? else {
            return Ok(FocusWindowRead::Gone);
        };
        Ok(FocusWindowRead::Program {
            facts,
            owner: self.owner(owner, (pid, &program))?,
            program,
        })
    }
}

/// The readers' window facts over the same reads, for acceptance's rule,
/// each miss passed on as `A`'s.
impl<A: WindowsApi + Witnessed> verbatim_reader_rules::platform::Windows for Composing<A> {
    type Miss = A::Miss;

    fn window(&mut self, window: WindowHandle) -> Result<Option<WindowNow>, A::Miss> {
        compose::window_facts(&mut self.0, window)
    }

    fn plain(&mut self, window: WindowHandle) -> Result<PlainRead, A::Miss> {
        compose::plain(&mut self.0, window)
    }

    fn ancestor(
        &mut self,
        window: WindowHandle,
        which: Ancestor,
    ) -> Result<Option<WindowHandle>, A::Miss> {
        compose::ancestor(&mut self.0, window, which)
    }

    fn desktop(&mut self) -> Result<Option<WindowHandle>, A::Miss> {
        self.0.desktop()
    }

    fn foreground(&mut self) -> Result<Option<WindowHandle>, A::Miss> {
        self.0.foreground()
    }

    fn foreground_thread(&mut self) -> Result<Option<ThreadWindows>, A::Miss> {
        compose::foreground_thread(&mut self.0)
    }
}

/// What Core's shell found of a program's run it was asked to open for an
/// outpost.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RunOpened {
    /// The harness names its process to be ignored, and it was not opened.
    Ignored,
    /// It is the run asked for and runs.
    Running {
        /// Its integrity level: `None` when its token cannot be read.
        integrity: Option<u32>,
    },
    /// Its run has ended, or its process is another run.
    Gone,
    /// Windows refused the opening.
    Refused,
    /// A call failed, with its `HRESULT`.
    Failed(i32),
}

impl RunOpened {
    /// The reducer's input for an opening of `run`, of the outpost of
    /// `generation`.
    #[must_use]
    pub fn input(self, generation: PeerGeneration, run: ProcessRun) -> Input {
        match self {
            Self::Ignored => Input::Unopened(generation, Unopened::Ignored),
            Self::Running { integrity } => Input::Opened(
                generation,
                run,
                match integrity {
                    Some(level) => Integrity::Level(level),
                    None => Integrity::Unreadable,
                },
            ),
            Self::Gone => Input::Unopened(generation, Unopened::Gone),
            Self::Refused => Input::Unopened(generation, Unopened::Refused),
            Self::Failed(_) => Input::Unopened(generation, Unopened::Failed),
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
}

impl ExitRead {
    /// The child's end the read says: an end whose code was not read is
    /// [`ChildEnd::Unread`].
    #[must_use]
    pub const fn end(self) -> ChildEnd {
        match self {
            Self::Code(code) => ChildEnd::parse(code),
            Self::Unopened(_) | Self::Unread(_) => ChildEnd::Unread,
        }
    }
}

/// Does `work` inline, as a check's reads are: calls to Windows on window
/// handles and processes alone, which send no application a message; a
/// window of a process `ignored` holds is read as ignored. Each kind is named,
/// so that a new kind fails to compile until the shell answers it.
///
/// # Errors
///
/// A read's miss, a replay's alone, which leaves the work unanswered.
pub fn work<W: Windows>(
    windows: &mut W,
    ignored: &dyn Fn(Pid) -> bool,
    work: Work,
) -> Result<WorkAnswered, W::Miss> {
    Ok(match work.ask() {
        Asked::Acceptance(asked, answer) => {
            let mut reads = Vec::new();
            for window in asked.0 {
                reads.push((window, windows.event_window(window, ignored)?));
            }
            answer.done(reads)
        }
        Asked::ForegroundWindow(_, answer) => answer.done(windows.foreground_window()?),
        Asked::FocusWindow(from, answer) => answer.done(windows.focus_window(from.0)?),
        Asked::FocusInside(within, answer) => answer.done(windows.focus_inside(within.0)?),
    })
}

/// A live read's answer: a live read's miss is [`Infallible`], so it has
/// none, which this proves by its type.
pub fn live<T>(read: Result<T, Infallible>) -> T {
    match read {
        Ok(answer) => answer,
        Err(never) => match never {},
    }
}

/// A check's answer: which of `asked`'s windows are hung, and what is in
/// use.
///
/// # Errors
///
/// A read's miss, a replay's alone.
pub fn check<W: Windows>(
    windows: &mut W,
    asked: Vec<(RequestNumber, WindowHandle)>,
) -> Result<Input, W::Miss> {
    let mut hung = Vec::new();
    for (number, window) in asked {
        if windows.hung(window)? {
            hung.push(number);
        }
    }
    Ok(Input::Checked(hung, windows.in_use()?))
}

#[cfg(test)]
#[path = "lib_tests.rs"]
mod tests;
