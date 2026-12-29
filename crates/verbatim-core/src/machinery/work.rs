//! The blocking work a job may wait for on Core's own side, a closed list
//! (ADR 0007, "The rewrite", "How a feature's control flow is written").
//! Core's shell runs it on a worker.

use std::marker::PhantomData;

#[cfg(test)]
use verbatim_model::act::Act;
use verbatim_model::{TraceId, WindowHandle};
use verbatim_protocol::peer::window::WindowFacts;
use verbatim_protocol::peer::{Program, ProgramOf, RequestNumber, Time};

/// Work a job waits for with [`Cx::blocking`](crate::Cx::blocking).
pub trait Blocking: Send + 'static {
    /// What it answers.
    type Done: Send + 'static;

    /// The work as the shell takes it.
    fn work(self) -> ShellWork;

    /// Its answer; `None` when `done` is another work's.
    fn done(done: WorkDone) -> Option<Self::Done>;

    /// Its answer as the shell gives it.
    fn answer(done: Self::Done) -> WorkDone;
}

/// Blocking work Core asks of its shell: its number, the work, and the time
/// after which it is not to start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Work {
    number: RequestNumber,
    asked: ShellWork,
    not_after: Time,
    trace: TraceId,
}

impl Work {
    /// The work `work` of number `number`, which the job of trace `trace`
    /// waits for.
    pub(crate) const fn new(
        (number, trace): (RequestNumber, TraceId),
        work: ShellWork,
        not_after: Time,
    ) -> Self {
        Self {
            number,
            asked: work,
            not_after,
            trace,
        }
    }

    /// Its number, by which [`Effect::AbandonWork`](crate::Effect::AbandonWork)
    /// names it.
    #[must_use]
    pub const fn number(&self) -> RequestNumber {
        self.number
    }

    /// The trace of the job that waits for it.
    #[must_use]
    pub const fn trace(&self) -> TraceId {
        self.trace
    }

    /// The work.
    #[must_use]
    pub const fn work(&self) -> &ShellWork {
        &self.asked
    }

    /// The time after which it is not to start.
    #[must_use]
    pub const fn not_after(&self) -> Time {
        self.not_after
    }

    /// The work as the shell does it, each kind with the one answer it
    /// takes, so that no work is answered with another's.
    #[must_use]
    pub fn ask(self) -> Asked {
        let number = self.number;
        match self.asked {
            ShellWork::ReadClipboard => Asked::ReadClipboard(WorkAnswer::new(number)),
            ShellWork::WriteClipboard(text) => Asked::WriteClipboard(text, WorkAnswer::new(number)),
            ShellWork::Open(target) => Asked::Open(target, WorkAnswer::new(number)),
            ShellWork::ForegroundWindow => Asked::ForegroundWindow(WorkAnswer::new(number)),
            ShellWork::KeyState(key) => Asked::KeyState(key, WorkAnswer::new(number)),
            ShellWork::Hung(windows) => Asked::Hung(windows, WorkAnswer::new(number)),
            ShellWork::MovePointer(to) => Asked::MovePointer(to, WorkAnswer::new(number)),
            ShellWork::Acceptance(windows) => Asked::Acceptance(windows, WorkAnswer::new(number)),
            ShellWork::FocusWindow(relation) => {
                Asked::FocusWindow(relation, WorkAnswer::new(number))
            }
        }
    }
}

/// A work as the shell does it, with the one answer its kind takes.
#[derive(Debug)]
pub enum Asked {
    /// Read the clipboard's text.
    ReadClipboard(WorkAnswer<ReadClipboard>),
    /// Put text on the clipboard.
    WriteClipboard(String, WorkAnswer<WriteClipboard>),
    /// Open a file, folder or address.
    Open(String, WorkAnswer<Open>),
    /// Find the foreground window.
    ForegroundWindow(WorkAnswer<ForegroundWindow>),
    /// Read whether a toggle key is on.
    KeyState(u16, WorkAnswer<KeyState>),
    /// Find which of these windows are hung.
    Hung(Vec<WindowHandle>, WorkAnswer<Hung>),
    /// Move the mouse pointer.
    MovePointer(PointerMove, WorkAnswer<MovePointer>),
    /// Read the acceptance facts of these windows.
    Acceptance(Vec<WindowHandle>, WorkAnswer<Acceptance>),
    /// Find the window NVDA's `objectWithFocus` or `objectInForeground`
    /// starts from.
    FocusWindow(StartWindow, WorkAnswer<FocusWindow>),
}

/// The one answer of a work of kind `W`: only Core makes it, from the
/// work, so the shell answers each work with its own kind's answer and its
/// own number.
pub struct WorkAnswer<W> {
    number: RequestNumber,
    kind: PhantomData<fn() -> W>,
}

impl<W> std::fmt::Debug for WorkAnswer<W> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("WorkAnswer").field(&self.number).finish()
    }
}

impl<W: Blocking> WorkAnswer<W> {
    const fn new(number: RequestNumber) -> Self {
        Self {
            number,
            kind: PhantomData,
        }
    }

    /// The work was done, giving `done`.
    #[must_use]
    pub fn done(self, done: W::Done) -> WorkAnswered {
        self.answered(Some(W::answer(done)))
    }

    /// The work failed.
    #[must_use]
    pub fn failed(self) -> WorkAnswered {
        self.answered(Some(WorkDone::Failed))
    }

    /// The shell does no such work yet.
    #[must_use]
    pub fn not_built(self) -> WorkAnswered {
        self.answered(Some(WorkDone::NotBuilt))
    }

    /// The work had not started in time.
    #[must_use]
    pub fn not_started(self) -> WorkAnswered {
        self.answered(None)
    }

    const fn answered(self, done: Option<WorkDone>) -> WorkAnswered {
        WorkAnswered::new(self.number, done)
    }
}

/// A work's answer, as [`WorkAnswer`] made it: its number, and what it gave,
/// `None` when it had not started in time.
#[derive(Clone, Debug)]
pub struct WorkAnswered {
    number: RequestNumber,
    done: Option<WorkDone>,
}

impl WorkAnswered {
    /// The answer as it was made: by [`WorkAnswer`], or in a test by hand.
    pub(crate) const fn new(number: RequestNumber, done: Option<WorkDone>) -> Self {
        Self { number, done }
    }

    /// Its work's number, and what the work gave.
    pub(crate) fn into_parts(self) -> (RequestNumber, Option<WorkDone>) {
        (self.number, self.done)
    }
}

/// The work as the shell takes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ShellWork {
    /// Read the clipboard's text.
    ReadClipboard,
    /// Put text on the clipboard.
    WriteClipboard(String),
    /// Open a file, folder or address.
    Open(String),
    /// Find the foreground window.
    ForegroundWindow,
    /// Read whether a toggle key is on.
    KeyState(u16),
    /// Find which of these windows are hung.
    Hung(Vec<WindowHandle>),
    /// Move the mouse pointer.
    MovePointer(PointerMove),
    /// Read the acceptance facts of these windows.
    Acceptance(Vec<WindowHandle>),
    /// Find the window NVDA's `objectWithFocus` starts from, or its
    /// `objectInForeground`.
    FocusWindow(StartWindow),
}

#[cfg(test)]
impl ShellWork {
    /// The act it makes on Windows outside the batch, a row of the real-API
    /// matrix, none for a read: a new work decides its row here (Claude,
    /// 2026-12-07).
    #[must_use]
    pub(crate) const fn act(&self) -> Option<Act> {
        match self {
            Self::WriteClipboard(_) => Some(Act::WriteClipboard),
            Self::Open(_) => Some(Act::Open),
            Self::MovePointer(_) => Some(Act::MovePointer),
            Self::ReadClipboard
            | Self::ForegroundWindow
            | Self::KeyState(_)
            | Self::Hung(_)
            | Self::Acceptance(_)
            | Self::FocusWindow(_) => None,
        }
    }
}

/// Which window NVDA's `kwargsFromSuper` finds (`NVDAObjects/window/__init__.py`
/// 165 to 181).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartWindow {
    /// The foreground thread's focus window, else the foreground window.
    Focus,
    /// The foreground window alone.
    Foreground,
}

/// The window NVDA's `objectWithFocus` or `objectInForeground` starts
/// from, as Core's shell read it by calls to Windows alone
/// (`NVDAObjects/window/__init__.py` 165 to 181): the foreground window,
/// or the desktop window when there is none; then, for the focus, its
/// thread's focus window when that names one. What it is decides
/// which API reads it (84 to 98): the desktop window, a ghost and a hung
/// window are plain.
#[derive(Clone, Debug)]
pub enum FocusWindowRead {
    /// The desktop window.
    Desktop(WindowHandle),
    /// A ghost window, which stands for the hung window `stands_for`.
    Ghost {
        /// The ghost.
        window: WindowHandle,
        /// The hung window it stands for.
        stands_for: WindowHandle,
    },
    /// A window Windows reports hung, or one a ghost stands for.
    Hung(WindowHandle),
    /// A window of a program, with its facts and the program that serves
    /// it.
    Program {
        /// Its facts.
        facts: Box<WindowFacts>,
        /// The program serving it.
        program: Program,
        /// The program it is of.
        owner: ProgramOf,
    },
    /// The window found went before its facts were read.
    Gone,
    /// A console window whose console host, the process serving its UI
    /// Automation, could not be read from its client, so no outpost takes
    /// it as its application's: the one window whose facts name no serving
    /// process, as a window with no owner thread has no facts at all.
    ConsoleHostUnread(WindowHandle),
}

/// A `WinEvent`'s window as Core's shell read it for the drain: its facts,
/// with how it stands to the foreground window and the foreground thread's
/// active window, and the program that serves it; or why it has none.
#[derive(Clone, Debug)]
pub enum WindowRead {
    /// A window of a program.
    Found {
        /// Its facts.
        facts: Box<WindowFacts>,
        /// The program that serves it.
        program: Program,
        /// The program it is of, by which the rules on it are chosen.
        owner: ProgramOf,
    },
    /// A window Windows reports hung, or that a ghost stands in for, whose
    /// events NVDA drops as it makes their objects
    /// (`IAccessibleHandler/__init__.py` 545 to 575).
    Hung {
        /// Its facts.
        facts: Box<WindowFacts>,
        /// The program that serves it.
        program: Program,
    },
    /// A window served by a process Core ignores, or under a top-level
    /// window of one.
    Ignored,
    /// A window no program Core can name serves: a console whose host
    /// could not be read, or a program that had ended as it was read.
    Unserved,
    /// It no longer exists.
    Gone,
}

impl WorkDone {
    /// The programs it names, which Core learns as it arrives.
    pub(crate) fn programs(&self) -> Vec<&Program> {
        match self {
            Self::Acceptance(windows) => {
                let named = windows.iter().filter_map(|(_, read)| match read {
                    WindowRead::Found { program, .. } | WindowRead::Hung { program, .. } => {
                        Some(program)
                    }
                    WindowRead::Ignored | WindowRead::Unserved | WindowRead::Gone => None,
                });
                named.collect()
            }
            Self::FocusWindow(FocusWindowRead::Program { program, .. }) => vec![program],
            Self::FocusWindow(_)
            | Self::Failed
            | Self::NotBuilt
            | Self::Read(_)
            | Self::Written(())
            | Self::Opened(())
            | Self::Foreground(_)
            | Self::KeyState(_)
            | Self::Hung(_)
            | Self::Pointer(_) => Vec::new(),
        }
    }
}

/// A move of the mouse pointer, as NVDA's Explorer module moves it off the
/// notification area (`appModules/explorer.py` 80 to 95).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PointerMove {
    /// Where to, in screen coordinates.
    to: ScreenPoint,
    /// Moves it only if it is in this rectangle now, which the shell judges
    /// as it reads the pointer, a fact no record of Core's holds.
    only_within: Option<ScreenRect>,
}

impl PointerMove {
    /// A move to `to`, only if the pointer is now within `only_within`,
    /// when one is given.
    #[must_use]
    pub const fn new(to: ScreenPoint, only_within: Option<ScreenRect>) -> Self {
        Self { to, only_within }
    }

    /// Where to.
    #[must_use]
    pub const fn to(&self) -> ScreenPoint {
        self.to
    }

    /// The rectangle the pointer must be in now, if any.
    #[must_use]
    pub const fn only_within(&self) -> Option<ScreenRect> {
        self.only_within
    }
}

/// A point on the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScreenPoint {
    /// From the left.
    x: i32,
    /// From the top.
    y: i32,
}

impl ScreenPoint {
    /// The point `x` from the left and `y` from the top.
    #[must_use]
    pub const fn new(x: i32, y: i32) -> Self {
        Self { x, y }
    }

    /// From the left.
    #[must_use]
    pub const fn x(self) -> i32 {
        self.x
    }

    /// From the top.
    #[must_use]
    pub const fn y(self) -> i32 {
        self.y
    }
}

/// A rectangle on the screen, its right and bottom edges outside it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScreenRect {
    /// The left edge.
    left: i32,
    /// The top edge.
    top: i32,
    /// The right edge.
    right: i32,
    /// The bottom edge.
    bottom: i32,
}

impl ScreenRect {
    /// The rectangle of these edges, the right and bottom ones outside it as
    /// Windows gives them; `None` when the right edge is not right of the
    /// left or the bottom not below the top, which holds no point.
    #[must_use]
    pub const fn new(left: i32, top: i32, right: i32, bottom: i32) -> Option<Self> {
        if right <= left || bottom <= top {
            return None;
        }
        Some(Self {
            left,
            top,
            right,
            bottom,
        })
    }

    /// Whether `point` is inside it, its right and bottom edges outside.
    #[must_use]
    pub const fn holds(self, point: ScreenPoint) -> bool {
        point.x >= self.left && point.x < self.right && point.y >= self.top && point.y < self.bottom
    }
}

/// What became of a move of the pointer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointerMoved {
    /// It moved.
    Moved,
    /// It was outside the rectangle, so it stayed.
    Outside,
}

/// What the shell answers, made only through a [`WorkAnswer`].
#[derive(Clone, Debug)]
pub enum WorkDone {
    /// The work failed.
    Failed,
    /// The shell does no such work yet.
    NotBuilt,
    /// The clipboard's text, `None` when it holds none.
    Read(Option<String>),
    /// The text was put on the clipboard.
    Written(()),
    /// The target was opened.
    Opened(()),
    /// The foreground window, `None` when there is none.
    Foreground(Option<WindowHandle>),
    /// Whether the toggle key is on.
    KeyState(bool),
    /// The windows that are hung.
    Hung(Vec<WindowHandle>),
    /// What became of a move of the pointer.
    Pointer(PointerMoved),
    /// Each window's acceptance facts, in the order asked.
    Acceptance(Vec<(WindowHandle, WindowRead)>),
    /// The window NVDA's `objectWithFocus` starts from.
    FocusWindow(FocusWindowRead),
}

/// The clipboard's work.
#[derive(Debug)]
pub enum Clipboard {}

/// The shell's work.
#[derive(Debug)]
pub enum Shell {}

macro_rules! works {
    ($(
        $(#[$doc:meta])*
        $owner:ident $make:ident $(($input:ty))? => $work:ident, $answer:ident, $done:ty;
    )+) => {
        $(
            $(#[$doc])*
            #[derive(Debug)]
            pub struct $work $((pub(crate) $input))?;

            impl $owner {
                works!(@make $(#[$doc])* $make, $work $(, $input)?);
            }

            impl Blocking for $work {
                type Done = $done;

                fn work(self) -> ShellWork {
                    works!(@work self, $work $(, $input)?)
                }

                fn done(done: WorkDone) -> Option<$done> {
                    match done {
                        WorkDone::$answer(answer) => Some(answer),
                        _ => None,
                    }
                }

                fn answer(done: $done) -> WorkDone {
                    WorkDone::$answer(done)
                }
            }
        )+
    };
    (@make $(#[$doc:meta])* $make:ident, $work:ident) => {
        $(#[$doc])*
        #[must_use]
        pub const fn $make() -> $work {
            $work
        }
    };
    (@make $(#[$doc:meta])* $make:ident, $work:ident, $input:ty) => {
        $(#[$doc])*
        #[must_use]
        pub const fn $make(input: $input) -> $work {
            $work(input)
        }
    };
    (@work $self:ident, $work:ident) => {
        ShellWork::$work
    };
    (@work $self:ident, $work:ident, $input:ty) => {
        ShellWork::$work($self.0)
    };
}

works! {
    /// Reads the clipboard's text.
    Clipboard read => ReadClipboard, Read, Option<String>;
    /// Puts text on the clipboard.
    Clipboard write(String) => WriteClipboard, Written, ();
    /// Opens a file, folder or address.
    Shell open(String) => Open, Opened, ();
    /// Finds the foreground window.
    Shell foreground_window => ForegroundWindow, Foreground, Option<WindowHandle>;
    /// Reads whether a toggle key is on.
    Shell key_state(u16) => KeyState, KeyState, bool;
    /// Finds which of these windows are hung.
    Shell hung(Vec<WindowHandle>) => Hung, Hung, Vec<WindowHandle>;
    /// Moves the mouse pointer.
    Shell move_pointer(PointerMove) => MovePointer, Pointer, PointerMoved;
    /// Reads the acceptance facts of these windows, each found or gone.
    Shell acceptance(Vec<WindowHandle>) => Acceptance, Acceptance, Vec<(WindowHandle, WindowRead)>;
    /// Finds the window NVDA's `objectWithFocus` or `objectInForeground`
    /// starts from.
    Shell focus_window(StartWindow) => FocusWindow, FocusWindow, FocusWindowRead;
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU64;

    use verbatim_protocol::peer::{RequestNumber, Time, fixtures};

    use super::{Asked, ScreenPoint, ScreenRect, ShellWork, Work, WorkAnswered, WorkDone};

    /// The number of the tests' work.
    const NUMBER: RequestNumber = RequestNumber(NonZeroU64::MIN.saturating_add(6));

    /// The work `asked`, numbered [`NUMBER`], not to start after 90 µs.
    fn work(asked: ShellWork) -> Work {
        Work::new((NUMBER, fixtures::TRACE), asked, Time(90))
    }

    /// A work that failed, that the shell does not do, or that had not
    /// started in time is answered so, under its number.
    #[test]
    fn a_work_fails_is_not_built_or_did_not_start() {
        let answer = |end: fn(super::WorkAnswer<super::ForegroundWindow>) -> WorkAnswered| {
            let Asked::ForegroundWindow(answer) = work(ShellWork::ForegroundWindow).ask() else {
                panic!("asked as the foreground window's work");
            };
            let (number, done) = end(answer).into_parts();
            (number, format!("{done:?}"))
        };
        assert_eq!(
            [
                answer(super::WorkAnswer::failed),
                answer(super::WorkAnswer::not_built),
                answer(super::WorkAnswer::not_started),
            ],
            [
                (NUMBER, format!("{:?}", Some(WorkDone::Failed))),
                (NUMBER, format!("{:?}", Some(WorkDone::NotBuilt))),
                (NUMBER, "None".to_owned()),
            ]
        );
    }

    /// A rectangle whose edges are reversed or equal holds no point, so it
    /// is not made; one with edges in order is, and holds its top left
    /// corner.
    #[test]
    fn a_rectangle_is_made_only_with_its_edges_in_order() {
        assert_eq!(ScreenRect::new(10, 0, 0, 40), None);
        assert_eq!(ScreenRect::new(0, 40, 100, 0), None);
        assert_eq!(ScreenRect::new(5, 0, 5, 40), None);
        assert_eq!(ScreenRect::new(0, 7, 100, 7), None);
        let rect = ScreenRect::new(0, 0, 100, 40).expect("edges in order");
        assert!(rect.holds(ScreenPoint::new(0, 0)));
    }
}
