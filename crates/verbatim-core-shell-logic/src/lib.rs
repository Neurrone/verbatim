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

pub mod start;

use verbatim_core_rewrite::{
    Asked, Blocking, FocusWindowRead, InUse, Input, Integrity, Relation, Unopened, WindowRead,
    Work, WorkAnswer, WorkAnswered,
};
use verbatim_model::WindowHandle;
use verbatim_model::peer::window::ServingProcess;
use verbatim_model::peer::{PeerGeneration, ProcessRun, RequestNumber};
use verbatim_raw::api::Missed;
use verbatim_raw::raw::Raw;
use verbatim_raw::utf16::Utf16;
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

impl<R: RawWindows<Miss: Into<Missed>> + Clone> Composing<R> {
    /// The raw reads, for one composed read.
    fn reads(&self) -> R {
        self.0.clone()
    }

    /// `window`, or the hung window it stands for when it is a ghost.
    fn judged(reads: &mut R, window: WindowHandle) -> WindowHandle {
        found(compose::hung_of_ghost(reads, window)).unwrap_or(window)
    }
}

/// A miss of the raw reads, which only the replay's untyped reads give and
/// it lists, is answered as `Platform` answers a typed one
/// (`docs/design/recording.md`, "The replay build's amendment"): as no
/// window, a window gone, or one not hung.
impl<R: RawWindows<Miss: Into<Missed>> + Clone> Windows for Composing<R> {
    fn hung(&self, window: WindowHandle) -> bool {
        let reads = &mut self.reads();
        let judged = Self::judged(reads, window);
        compose::readability(reads, judged).is_ok_and(Readability::is_hung)
    }

    fn in_use(&self) -> Option<InUse> {
        let mut composed = Composed(self.reads());
        let front = composed.foreground()?;
        let front = Self::judged(&mut composed.0, front);
        // A window gone between the reads leaves nothing in front.
        let root_owner = composed.ancestor(front, Ancestor::RootOwner)?;
        let own = found(compose::window_thread(&mut composed.0, front))?;
        // The thread of the window with the keyboard focus, else, with no
        // focus window or one gone, the window in front's own.
        let focus = found(compose::thread_focus(&mut composed.0, Some(own)))
            .and_then(|focus| found(compose::window_thread(&mut composed.0, focus)));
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
        let desktop = match composed.0.desktop() {
            Ok(desktop) => desktop,
            Err(miss) => {
                let Missed = miss.into();
                return FocusWindowRead::Gone;
            }
        };
        let desktop = WindowHandle::from(desktop);
        let front = composed.foreground().unwrap_or(desktop);
        let focus = match relation {
            // NVDA reads the focus of the front window's thread, whose id is
            // 0 for a window gone since, which Windows reads as the
            // foreground thread's.
            Relation::Focus => {
                let thread = match compose::window_thread(&mut composed.0, front) {
                    Ok(thread) => thread,
                    Err(miss) => {
                        let Missed = miss.into();
                        return FocusWindowRead::Gone;
                    }
                };
                found(compose::thread_focus(&mut composed.0, thread)).unwrap_or(front)
            }
            Relation::Foreground => front,
        };
        if focus == desktop {
            return FocusWindowRead::Desktop(focus);
        }
        if let Some(hung) = found(compose::hung_of_ghost(&mut composed.0, focus)) {
            return FocusWindowRead::Ghost {
                window: focus,
                stands_for: hung,
            };
        }
        match compose::readability(&mut composed.0, focus) {
            Err(miss) => {
                let Missed = miss.into();
                return FocusWindowRead::Gone;
            }
            Ok(Readability::Gone) => return FocusWindowRead::Gone,
            Ok(Readability::Ghosted | Readability::Hung) => return FocusWindowRead::Hung(focus),
            Ok(Readability::Readable) => {}
        }
        let WindowRead::Found(facts) = self.acceptance(focus) else {
            return FocusWindowRead::Gone;
        };
        let pid = match facts.window.process {
            ServingProcess::Process(pid) => pid,
            ServingProcess::UnreadConsole => return FocusWindowRead::ConsoleHostUnread(focus),
        };
        let Some(program) = found(compose::program(&mut composed.0, pid)) else {
            return FocusWindowRead::Gone;
        };
        FocusWindowRead::Program {
            facts,
            program: program.key,
        }
    }
}

/// What a read found; none for a miss, which only the replay's untyped
/// reads give and it lists.
fn found<T>(read: Result<Option<T>, impl Into<Missed>>) -> Option<T> {
    read.unwrap_or_else(|miss| {
        let Missed = miss.into();
        None
    })
}

/// What Core's shell found of a program's run it was asked to open for an
/// outpost (`docs/design/protocol.md`, change 1, `Open`): written raw as the
/// answer of the shell's `open run` call, so that the replay reads the same
/// answer back into the same input (`docs/design/recording.md`, section 4).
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
}

impl RunOpened {
    /// Its raw form, the answer of the `open run` call.
    #[must_use]
    pub fn raw(self) -> Raw {
        let word = |word: &str| Raw::Str(Utf16::from(word));
        match self {
            Self::Ignored => word("ignored"),
            Self::Running(integrity) => Raw::List(vec![
                word("running"),
                integrity.map_or(Raw::Null, |level| Raw::Uint(u64::from(level))),
            ]),
            Self::Gone => word("gone"),
            Self::Refused => word("refused"),
            Self::Failed(code) => Raw::Hresult(code),
        }
    }

    /// The answer `raw` writes, `None` for a shape no answer has.
    #[must_use]
    pub fn parse(raw: &Raw) -> Option<Self> {
        let word = |raw: &Raw| {
            if let Raw::Str(text) = raw {
                Some(text.lossy())
            } else {
                None
            }
        };
        if let Raw::Hresult(code) = raw {
            return Some(Self::Failed(*code));
        }
        if let Raw::List(parts) = raw
            && let [running, integrity] = parts.as_slice()
            && word(running).as_deref() == Some("running")
        {
            if matches!(integrity, Raw::Null) {
                return Some(Self::Running(None));
            }
            if let Raw::Uint(level) = integrity {
                return u32::try_from(*level)
                    .ok()
                    .map(|level| Self::Running(Some(level)));
            }
            return None;
        }
        match word(raw)?.as_str() {
            "ignored" => Some(Self::Ignored),
            "gone" => Some(Self::Gone),
            "refused" => Some(Self::Refused),
            _ => None,
        }
    }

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
            Self::Failed(_) => Input::Unopened(generation, Unopened::Failed),
        }
    }
}

/// Does `work` inline, as a check's reads are: calls to Windows on window
/// handles alone, which send no application a message. Each kind is named,
/// so that a new kind fails to compile until the shell answers it; a kind
/// the shell does not do yet is answered so, after `unbuilt` is told it.
pub fn work<W: Windows>(
    windows: &W,
    work: Work,
    unbuilt: impl FnOnce(&'static str),
) -> WorkAnswered {
    match work.ask() {
        Asked::Acceptance(asked, answer) => {
            let read = |window| (window, windows.acceptance(window));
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
pub fn check<W: Windows>(windows: &W, asked: Vec<(RequestNumber, WindowHandle)>) -> Input {
    let hung = asked.into_iter();
    let hung = hung.filter(|(_, window)| windows.hung(*window));
    let hung = hung.map(|(number, _)| number).collect();
    Input::Checked(hung, windows.in_use())
}
